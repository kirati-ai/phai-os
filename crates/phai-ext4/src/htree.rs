//! Hashed directories kept hashed on write (ext4 documentation, "Hash Tree Directories"): a name goes
//! into the leaf its hash points at; a full leaf splits by hash into a new block whose first hash enters
//! the index (with the low bit set when a run of equal hashes is cut); a full root grows a level of index
//! nodes; a full node splits under the root. Two levels (root and nodes) is all a disk without `largedir`
//! may have: past that, the directory is turned linear, which the format allows. Also the checker's look
//! at a hashed directory's tree.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::bytes::*;
use crate::crc::crc32c;
use crate::device::BlockDevice;
use crate::dir::{dir_block, dx_entries, put_dx, records, rec_size, seal_block};
use crate::fs::Fs;
use crate::hash;
use crate::inode::Inode;
use crate::layout::feat;
use crate::table::Table;
use crate::{Error, Result};

const ROOT_AT: usize = 0x20;
const NODE_AT: usize = 8;

/// One index block on the way to a leaf: its logical block, entries and the entry taken.
#[derive(Clone)]
pub(crate) struct DxLevel {
    pub lblk: u32,
    pub at: usize,
    pub limit: usize,
    pub ents: Vec<(u32, u32)>,
    pub k: usize,
}

pub(crate) struct DxPath {
    pub levels: Vec<DxLevel>,
    pub h: u32,
}

impl<D: BlockDevice> Fs<D> {
    fn dx_tail(&self) -> usize {
        if self.sb.meta_csum() { 8 } else { 0 }
    }
    pub(crate) fn dx_root_limit(&self) -> usize {
        (self.sb.bs as usize - ROOT_AT - self.dx_tail()) / 8
    }
    pub(crate) fn dx_node_limit(&self) -> usize {
        (self.sb.bs as usize - NODE_AT - self.dx_tail()) / 8
    }

    /// Maximum htree indirect levels: 2 (3-level index) with `largedir`, else 1 (2-level index).
    pub(crate) fn dx_max_depth(&self) -> usize {
        if self.sb.incompat & feat::INCOMPAT_LARGEDIR != 0 { 2 } else { 1 }
    }

    /// The hash version a hashed directory's root names, made unsigned when the disk says so; `None`
    /// for one this crate does not know.
    fn dx_version(&self, root: &[u8]) -> Option<u8> {
        let mut v = g8(root, 0x1C);
        if v > hash::TEA {
            return None;
        }
        if self.sb.unsigned_hash {
            v += 3;
        }
        Some(v)
    }

    pub(crate) fn name_hash_for(&self, root: &[u8], name: &[u8]) -> Option<u32> {
        let v = self.dx_version(root)?;
        hash::name_hash(name, v, &self.sb.hash_seed)
    }

    /// Whether this disk's new hashed directories can be made (dir_index and a known default hash).
    pub(crate) fn can_index(&self) -> bool {
        self.sb.compat & feat::COMPAT_DIR_INDEX != 0 && self.sb.def_hash <= hash::TEA
    }

    fn read_dir_block(&mut self, d: &Inode, lblk: u32) -> Result<(u64, Vec<u8>)> {
        let p = self.dir_pblk(d, lblk)?;
        Ok((p, self.meta(p)?.to_vec()))
    }

    /// The path from the root to the leaf for `name`'s hash; `None` when the hash is unknown.
    pub(crate) fn dx_path(&mut self, d: &Inode, name: &[u8]) -> Result<Option<DxPath>> {
        let nblocks = self.dir_nblocks(d)?;
        let bs = self.sb.bs as usize;
        let (_, root) = self.read_dir_block(d, 0)?;
        if g32(&root, 0x18) != 0 || g8(&root, 0x1D) != 8 || g16(&root, 4) != 12 {
            return Err(Error::Corrupt("hash index root"));
        }
        let depth = g8(&root, 0x1E) as usize;
        if depth > self.dx_max_depth() {
            return Err(Error::Corrupt("hash index depth"));
        }
        let Some(h) = self.name_hash_for(&root, name) else { return Ok(None) };
        let mut levels = Vec::new();
        let ents = dx_entries(&root, ROOT_AT, bs)?;
        let limit = (g16(&root, ROOT_AT) as usize).min(self.dx_root_limit());
        if ents.len() > limit {
            return Err(Error::Corrupt("hash index counts"));
        }
        let k = ents.partition_point(|e| e.0 <= h).saturating_sub(1);
        levels.push(DxLevel { lblk: 0, at: ROOT_AT, limit, ents, k });
        let mut seen = alloc::collections::BTreeSet::new();
        seen.insert(0u32);
        for _ in 0..depth {
            let last = &levels[levels.len() - 1];
            let lblk = last.ents[last.k].1;
            if lblk == 0 || lblk >= nblocks || !seen.insert(lblk) {
                return Err(Error::Corrupt("hash index block"));
            }
            let (_, nb) = self.read_dir_block(d, lblk)?;
            if g32(&nb, 0) != 0 || g16(&nb, 4) as usize != bs {
                return Err(Error::Corrupt("hash index node"));
            }
            let ents = dx_entries(&nb, NODE_AT, bs)?;
            let limit = (g16(&nb, NODE_AT) as usize).min(self.dx_node_limit());
            if ents.len() > limit {
                return Err(Error::Corrupt("hash index counts"));
            }
            let k = ents.partition_point(|e| e.0 <= h).saturating_sub(1);
            levels.push(DxLevel { lblk, at: NODE_AT, limit, ents, k });
        }
        let last = &levels[levels.len() - 1];
        let leaf = last.ents[last.k].1;
        if leaf == 0 || leaf >= nblocks {
            return Err(Error::Corrupt("hash index block"));
        }
        Ok(Some(DxPath { levels, h }))
    }

    /// Finds `name` through the index: `None` when the hash is unknown, else the leaf, inode and type.
    pub(crate) fn dx_find(&mut self, d: &Inode, name: &[u8]) -> Result<Option<Option<(u32, u32, u8)>>> {
        let Some(path) = self.dx_path(d, name)? else { return Ok(None) };
        let nblocks = self.dir_nblocks(d)?;
        let (filetype, inodes) = (self.sb.filetype(), self.sb.inodes);
        let last = &path.levels[path.levels.len() - 1];
        let ents = last.ents.clone();
        let mut k = last.k;
        loop {
            let lblk = ents[k].1;
            if lblk == 0 || lblk >= nblocks {
                return Err(Error::Corrupt("hash index block"));
            }
            let (_, b) = self.read_dir_block(d, lblk)?;
            let limit = self.dir_limit(d, lblk, &b)?.ok_or(Error::Corrupt("hash index leaf"))?;
            for r in records(&b, limit, filetype, inodes)? {
                if r.ino != 0 && &b[r.off + 8..r.off + 8 + r.name_len] == name {
                    return Ok(Some(Some((lblk, r.ino, r.ft))));
                }
            }
            // A run of equal hashes may go on in the next leaf (its hash has the low bit set).
            match ents.get(k + 1) {
                Some(n) if n.0 & 1 == 1 && n.0 & !1 == path.h => k += 1,
                _ => return Ok(Some(None)),
            }
        }
    }

    /// `.` or `..` of a hashed directory (they live in the root block, outside the index).
    pub(crate) fn dx_dots(&mut self, d: &Inode, name: &[u8]) -> Result<Option<(u32, u8)>> {
        let (_, root) = self.read_dir_block(d, 0)?;
        let at = if name == b"." { 0 } else { 12 };
        let ino = g32(&root, at);
        if ino == 0 || ino > self.sb.inodes || g8(&root, at + 6) as usize != name.len() {
            return Err(Error::Corrupt("hash index root"));
        }
        Ok(Some((ino, 2)))
    }

    /// Writes an index block's entries (and its checksum tail).
    fn dx_write(&mut self, d: &Inode, lv: &DxLevel) -> Result<()> {
        let csum = self.sb.meta_csum();
        let seed = d.csum_seed(self.sb.seed);
        let p = self.dir_pblk(d, lv.lblk)?;
        let b = self.meta_mut(p)?;
        put_dx(b, lv.at, lv.limit, &lv.ents, csum, seed);
        Ok(())
    }

    /// A new block at the end of the directory, all zeros; gives its logical number and place.
    fn dir_grow(&mut self, d: &mut Inode, goal: u64) -> Result<(u32, u64)> {
        let nb = self.dir_nblocks(d)?;
        if (nb as u64 + 1) * self.sb.bs as u64 >= 1 << 31 {
            return Err(Error::NoSpace);
        }
        let (p, _) = self.alloc_blocks(goal, 1)?;
        self.ext_insert(d, nb, 1, p)?;
        let bs = self.sb.bs;
        d.add_blocks(1, bs);
        d.set_size(d.size() + bs as u64);
        self.cache.zeroed(p)?;
        Ok((nb, p))
    }

    /// Adds a name to a hashed directory; `false` when it cannot stay hashed (an unknown hash, or the
    /// index is full), and nothing was changed.
    pub(crate) fn dx_add(&mut self, d: &mut Inode, name: &[u8], ino: u32, ft: u8) -> Result<bool> {
        let Some(path) = self.dx_path(d, name)? else { return Ok(false) };
        let need = rec_size(name.len());
        let leaf = {
            let l = &path.levels[path.levels.len() - 1];
            l.ents[l.k].1
        };
        if self.block_insert(d, leaf, name, ino, ft, need)? {
            return Ok(true);
        }
        // The leaf is full: is there room in the index for one more leaf?
        let depth = path.levels.len() - 1;
        let max_depth = self.dx_max_depth();
        if path.levels.iter().all(|lv| lv.ents.len() >= lv.limit) && depth >= max_depth {
            return Ok(false);
        }
        // Split the leaf by hash.
        let (filetype, inodes) = (self.sb.filetype(), self.sb.inodes);
        let (lp, b) = self.read_dir_block(d, leaf)?;
        let limit = self.dir_limit(d, leaf, &b)?.ok_or(Error::Corrupt("hash index leaf"))?;
        let (_, root) = self.read_dir_block(d, 0)?;
        let mut ents: Vec<(u32, Vec<u8>, u32, u8)> = Vec::new();
        for r in records(&b, limit, filetype, inodes)? {
            if r.ino == 0 {
                continue;
            }
            let n = b[r.off + 8..r.off + 8 + r.name_len].to_vec();
            let h = self.name_hash_for(&root, &n).ok_or(Error::Invalid)?;
            ents.push((h, n, r.ino, r.ft));
        }
        ents.push((path.h, name.to_vec(), ino, ft));
        phai_slots::sort_in_place(&mut ents, |a, b| a < b);
        let len = ents.len();
        // The cut nearest the middle where the hash changes; else the middle, as a continued run.
        let mut m = len / 2;
        let mut cont = 0;
        if m > 0 && ents[m].0 == ents[m - 1].0 {
            let fwd = (m..len).find(|&x| ents[x].0 != ents[x - 1].0);
            let back = (1..m).rev().find(|&x| ents[x].0 != ents[x - 1].0);
            match (fwd, back) {
                (Some(f), Some(bk)) => m = if f - len / 2 <= len / 2 - bk { f } else { bk },
                (Some(f), None) => m = f,
                (None, Some(bk)) => m = bk,
                (None, None) => cont = 1,
            }
        }
        let m = m.clamp(1, len - 1);
        let split_hash = ents[m].0 | cont;
        let csum = self.sb.meta_csum();
        let seed = d.csum_seed(self.sb.seed);
        let (new_lblk, np) = self.dir_grow(d, lp + 1)?;
        let left: Vec<(u32, &[u8], u8)> = ents[..m].iter().map(|e| (e.2, e.1.as_slice(), e.3)).collect();
        let right: Vec<(u32, &[u8], u8)> = ents[m..].iter().map(|e| (e.2, e.1.as_slice(), e.3)).collect();
        let fits = |v: &[(u32, &[u8], u8)]| v.iter().map(|e| rec_size(e.1.len())).sum::<usize>() <= limit;
        if !fits(&left) || !fits(&right) {
            return Err(Error::Invalid);
        }
        {
            let lb = self.meta_mut(lp)?;
            dir_block(lb, &left, csum);
            if csum {
                seal_block(lb, seed);
            }
        }
        {
            let rb = self.meta_mut(np)?;
            dir_block(rb, &right, csum);
            if csum {
                seal_block(rb, seed);
            }
        }
        // Into the index, propagating splits upward up to max_depth (2 with `largedir`, else 1).
        let mut insert_hash = split_hash;
        let mut insert_blk = new_lblk;
        for lv_idx in (0..=depth).rev() {
            let mut lv = path.levels[lv_idx].clone();
            lv.ents.insert(lv.k + 1, (insert_hash, insert_blk));
            if lv.ents.len() <= lv.limit {
                return self.dx_write(d, &lv).map(|_| true);
            }
            if lv_idx == 0 {
                // Root is full and depth < max_depth: push root's entries into a new child node.
                let (node_lblk, node_p) = self.dir_grow(d, np + 1)?;
                let node = DxLevel { lblk: node_lblk, at: NODE_AT, limit: self.dx_node_limit(), ents: lv.ents, k: 0 };
                {
                    let bs = self.sb.bs as usize;
                    let nb = self.meta_mut(node_p)?;
                    nb.fill(0);
                    p16(nb, 4, bs as u16);
                }
                self.dx_write(d, &node)?;
                {
                    let rp = self.dir_pblk(d, 0)?;
                    p8(self.meta_mut(rp)?, 0x1E, (depth + 1) as u8);
                }
                let root = DxLevel {
                    lblk: 0,
                    at: ROOT_AT,
                    limit: lv.limit,
                    ents: alloc::vec![(0, node_lblk)],
                    k: 0,
                };
                self.dx_write(d, &root)?;
                return Ok(true);
            }
            // Internal node is full: split it in two and propagate the new right node upward.
            let right_ents = lv.ents.split_off(lv.ents.len() / 2);
            let first = right_ents[0].0;
            let (rn_lblk, rn_p) = self.dir_grow(d, np + 1)?;
            {
                let bs = self.sb.bs as usize;
                let nb = self.meta_mut(rn_p)?;
                nb.fill(0);
                p16(nb, 4, bs as u16);
            }
            let rnode = DxLevel { lblk: rn_lblk, at: NODE_AT, limit: self.dx_node_limit(), ents: right_ents, k: 0 };
            self.dx_write(d, &lv)?;
            self.dx_write(d, &rnode)?;
            insert_hash = first;
            insert_blk = rn_lblk;
        }
        Ok(true)
    }

    /// Re-seals a hashed directory's root after its `..` changed.
    pub(crate) fn dx_reseal_root(&mut self, d: &Inode) -> Result<()> {
        let bs = self.sb.bs as usize;
        let (_, root) = self.read_dir_block(d, 0)?;
        let ents = dx_entries(&root, ROOT_AT, bs)?;
        let limit = g16(&root, ROOT_AT) as usize;
        let lv = DxLevel { lblk: 0, at: ROOT_AT, limit, ents, k: 0 };
        self.dx_write(d, &lv)
    }

    /// The checker's look at a hashed directory: limits, order, every leaf named once and its names'
    /// hashes inside the range its entry gives, every block of the directory accounted for, checksums. It ends with the first
    /// thing wrong, and holds a bit for each block of the directory.
    pub(crate) fn dx_verify(&mut self, d: &Inode) -> Result<Vec<String>> {
        let mut bad = Vec::new();
        let nblocks = self.dir_nblocks(d)?;
        let bs = self.sb.bs as usize;
        let csum = self.sb.meta_csum();
        let seed = d.csum_seed(self.sb.seed);
        let (_, root) = self.read_dir_block(d, 0)?;
        let depth = g8(&root, 0x1E) as usize;
        if g32(&root, 0x18) != 0 || g8(&root, 0x1D) != 8 || depth > self.dx_max_depth() || self.dx_version(&root).is_none() {
            bad.push(format!("dir {}: hash index root", d.ino));
            return Ok(bad);
        }
        let check_block = |b: &[u8], at: usize, want_limit: usize, bad: &mut Vec<String>, what: &str| -> Option<Vec<(u32, u32)>> {
            let ents = match dx_entries(b, at, bs) {
                Ok(e) => e,
                Err(_) => {
                    bad.push(format!("dir {}: {what} entries", d.ino));
                    return None;
                }
            };
            if g16(b, at) as usize != want_limit {
                bad.push(format!("dir {}: {what} limit {} not {want_limit}", d.ino, g16(b, at)));
            }
            if ents.windows(2).any(|w| w[1].0 <= w[0].0 && w[1].0 & 1 == 0) {
                bad.push(format!("dir {}: {what} hashes out of order", d.ino));
            }
            if csum {
                let n = at + 8 * ents.len();
                let t = at + 8 * want_limit;
                let c = crc32c(crc32c(crc32c(seed, &b[..n]), &b[t..t + 4]), &[0u8; 4]);
                if c != g32(b, t + 4) {
                    bad.push(format!("dir {}: {what} checksum", d.ino));
                }
            }
            Some(ents)
        };
        let Some(rents) = check_block(&root, ROOT_AT, self.dx_root_limit(), &mut bad, "root") else { return Ok(bad) };
        if !bad.is_empty() {
            return Ok(bad);
        }
        let mut used = Table::bits(0, nblocks as u64, usize::MAX);
        used.set(0)?;
        let mut count = 1;
        // Walk iteratively from depth 0 down to leaves (supports depth 0, 1, and 2 for `largedir`).
        let mut stack: Vec<(u32, u32, Option<u32>, usize)> = Vec::new();
        for (k, &(h, blk)) in rents.iter().enumerate() {
            let hi = rents.get(k + 1).map(|x| x.0);
            stack.push((blk, h, hi, depth));
        }
        while let Some((blk, lo_bound, hi_bound, rem)) = stack.pop() {
            if !bad.is_empty() {
                return Ok(bad);
            }
            if blk >= nblocks || used.set(blk as u64)? {
                bad.push(format!("dir {}: index names block {blk} wrongly", d.ino));
                continue;
            }
            count += 1;
            if used.hi() < nblocks as u64 {
                return Err(Error::NoMemory);
            }
            if rem == 0 {
                self.dx_verify_leaf(d, &root, (blk, lo_bound, hi_bound), &mut bad)?;
                continue;
            }
            let (_, nb) = self.read_dir_block(d, blk)?;
            if g32(&nb, 0) != 0 || g16(&nb, 4) as usize != bs {
                bad.push(format!("dir {}: node {blk} header", d.ino));
                continue;
            }
            let Some(nents) = check_block(&nb, NODE_AT, self.dx_node_limit(), &mut bad, "node") else { continue };
            for (j, &(nh, child)) in nents.iter().enumerate().rev() {
                let lo = if j == 0 { lo_bound } else { nh };
                let nhi = nents.get(j + 1).map(|x| x.0).or(hi_bound);
                stack.push((child, lo, nhi, rem - 1));
            }
        }
        if bad.is_empty() && count != nblocks {
            bad.push(format!("dir {}: {} blocks not in the index", d.ino, nblocks - count));
        }
        Ok(bad)
    }

    /// Whether the names in a leaf hash inside the range (from, and to or None for the end) the index gives it.
    fn dx_verify_leaf(&mut self, d: &Inode, root: &[u8], (lblk, lo, hi): (u32, u32, Option<u32>), bad: &mut Vec<String>) -> Result<()> {
        let (_, b) = self.read_dir_block(d, lblk)?;
        let Some(limit) = self.dir_limit(d, lblk, &b)? else {
            bad.push(format!("dir {}: leaf {lblk} is not a leaf", d.ino));
            return Ok(());
        };
        for r in records(&b, limit, self.sb.filetype(), self.sb.inodes)? {
            if r.ino == 0 {
                continue;
            }
            let h = self.name_hash_for(root, &b[r.off + 8..r.off + 8 + r.name_len]).unwrap_or(0);
            let below = match hi {
                None => true,
                Some(x) => h < x & !1 || (h == x & !1 && x & 1 == 1),
            };
            if h < lo & !1 || !below {
                bad.push(format!("dir {}: a name in leaf {lblk} hashes outside its range", d.ino));
                break;
            }
        }
        Ok(())
    }
}
