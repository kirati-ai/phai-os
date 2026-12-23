//! Directories (ext4 documentation, "Directory Entries" and "Hash Tree Directories"): blocks of records
//! that tile the block, a checksum tail under `metadata_csum`, and hashed directories read through their
//! index. A directory outgrowing its first block becomes hashed, and hashed directories stay hashed as
//! they change (`htree`). Only one whose hash this crate does not know, or whose index is full (two
//! levels), is turned linear: its index blocks become empty record blocks and its flag is cleared, which
//! the format allows. Linear directories up to 1 MiB keep an in-memory index of names, so lookups and
//! inserts stay O(log n); larger ones are looked through block by block, and a hashed one is not turned
//! into such a one when its index is full (`NoSpace`, as Linux).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use crate::bytes::*;
use crate::crc::crc32c;
use crate::device::BlockDevice;
use crate::extent::{EXTENTS_MAX, Ext, Map, Step, Steps};
use crate::fs::{DirEntry, FileType, Fs};
use crate::hash;
use crate::inode::{FL_INDEX, Inode};
use crate::pieces::lay;
use crate::{Error, NAME_MAX, Result};

const TAIL: usize = 12;
/// A record can hold any name when its block has this much room.
const ROOMY: usize = 8 + 256;
/// The most bytes all directory indexes take, whatever memory the mount has.
pub(crate) const NAMES_MOST: usize = 24 << 20;
/// What a name in an index takes beside its bytes, in a map whose pieces are half full.
const NAME_MORE: usize = 128;
/// The most runs of a directory that are asked whether one lies over another.
const RUNS_ASKED: usize = 1024;

/// What the index takes for a name.
fn name_bytes(len: usize) -> usize {
    NAME_MORE + len.next_multiple_of(16)
}
/// The largest linear directory whose names are all kept, in bytes: at the least 12 bytes a name. A larger one (Linux makes
/// them hashed) is looked through for each name, which takes one block of memory whatever the disk says.
pub(crate) const INDEXED_MAX: u64 = 1 << 20;
/// The largest one that is looked through: about 5,000,000 short names. Every lookup in it reads it again while others wait,
/// and only a disk without `dir_index`, or a broken one, has it; past this a name is not looked for (`TooBig`), though the
/// directory is still listed, a part at a time.
const LOOKED_THROUGH_MAX: u64 = 64 << 20;

pub(crate) fn rec_size(name_len: usize) -> usize {
    (8 + name_len + 3) & !3
}

/// One record of a directory block.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rec {
    pub off: usize,
    pub ino: u32,
    pub rec_len: usize,
    pub name_len: usize,
    pub ft: u8,
}

/// The records of a block, up to `limit`, every one checked to lie inside it.
pub(crate) fn records(b: &[u8], limit: usize, filetype: bool, inodes: u32) -> Result<Vec<Rec>> {
    let mut v = Vec::new();
    let mut off = 0usize;
    while off < limit {
        if off + 8 > limit {
            return Err(Error::Corrupt("directory record past its block"));
        }
        let ino = g32(b, off);
        let rec_len = g16(b, off + 4) as usize;
        let name_len = if filetype { g8(b, off + 6) as usize } else { g16(b, off + 6) as usize & 0xff };
        let ft = if filetype { g8(b, off + 7) } else { 0 };
        if rec_len < 8 || rec_len % 4 != 0 || off + rec_len > limit {
            return Err(Error::Corrupt("directory record length"));
        }
        if ino != 0 && (name_len == 0 || rec_size(name_len) > rec_len || ino > inodes) {
            return Err(Error::Corrupt("directory record name"));
        }
        // A program that joins such a name to its directory's would be led out of it.
        if ino != 0 && b[off + 8..off + 8 + name_len].iter().any(|&c| c == b'/' || c == 0) {
            return Err(Error::Corrupt("directory record name"));
        }
        if ino == 0 && 8 + name_len > rec_len {
            return Err(Error::Corrupt("directory record name"));
        }
        v.push(Rec { off, ino, rec_len, name_len, ft });
        off += rec_len;
    }
    Ok(v)
}

fn has_tail(b: &[u8]) -> bool {
    let o = b.len() - TAIL;
    g32(b, o) == 0 && g16(b, o + 4) == 12 && g8(b, o + 6) == 0 && g8(b, o + 7) == 0xDE
}

fn put_rec(b: &mut [u8], off: usize, ino: u32, rec_len: usize, name: &[u8], ft: u8) {
    p32(b, off, ino);
    p16(b, off + 4, rec_len as u16);
    p8(b, off + 6, name.len() as u8);
    p8(b, off + 7, ft);
    b[off + 8..off + 8 + name.len()].copy_from_slice(name);
}

/// A new directory block: `recs` (inode, name, type) then the rest as one record, and the tail when the
/// disk has checksums.
pub(crate) fn dir_block(b: &mut [u8], recs: &[(u32, &[u8], u8)], tail: bool) {
    b.fill(0);
    let limit = b.len() - if tail { TAIL } else { 0 };
    let mut off = 0;
    for (k, &(ino, name, ft)) in recs.iter().enumerate() {
        let len = if k + 1 == recs.len() { limit - off } else { rec_size(name.len()) };
        put_rec(b, off, ino, len, name, ft);
        off += len;
    }
    if recs.is_empty() {
        put_rec(b, 0, 0, limit, &[], 0);
    }
    if tail {
        let o = b.len() - TAIL;
        put_rec(b, o, 0, 12, &[], 0xDE);
    }
}

/// Sets a block's tail checksum.
pub(crate) fn seal_block(b: &mut [u8], seed: u32) {
    let o = b.len() - TAIL;
    let c = crc32c(seed, &b[..o]);
    p32(b, o + 8, c);
}

/// The names of one directory, kept while it is used.
pub(crate) struct DirIndex {
    names: BTreeMap<Vec<u8>, (u32, u32, u8)>,
    roomy: BTreeSet<u32>,
    nblocks: u32,
    /// What its names take.
    bytes: usize,
}

pub(crate) struct DirCaches {
    map: BTreeMap<u32, DirIndex>,
    /// What the names of all of them take, and may.
    total: usize,
    pub most: usize,
}

impl DirCaches {
    pub fn new() -> DirCaches {
        DirCaches { map: BTreeMap::new(), total: 0, most: NAMES_MOST }
    }
    pub fn clear(&mut self) {
        self.map.clear();
        self.total = 0;
    }
    /// Puts a name in directory `ino`'s index, or in place of the one it had. An index that outgrows the memory there is goes:
    /// the directory is looked through from then on.
    fn named(&mut self, ino: u32, name: &[u8], at: (u32, u32, u8)) {
        let Some(ix) = self.map.get_mut(&ino) else { return };
        if ix.names.insert(name.to_vec(), at).is_none() {
            ix.bytes += name_bytes(name.len());
            self.total += name_bytes(name.len());
        }
        if self.total > self.most {
            self.clear();
        }
    }
    pub fn drop_dir(&mut self, ino: u32) {
        if let Some(d) = self.map.remove(&ino) {
            self.total -= d.bytes;
        }
    }
}

/// Whether a name may be created.
pub(crate) fn check_name(name: &[u8]) -> Result<()> {
    if name.is_empty() || name.contains(&b'/') || name.contains(&0) {
        return Err(Error::Invalid);
    }
    if name.len() > NAME_MAX {
        return Err(Error::NameTooLong);
    }
    if name == b"." || name == b".." {
        return Err(Error::Exists);
    }
    Ok(())
}

impl<D: BlockDevice> Fs<D> {
    /// How much of directory block `lblk` (bytes `b`) holds records, or `None` for an index block.
    pub(crate) fn dir_limit(&self, d: &Inode, lblk: u32, b: &[u8]) -> Result<Option<usize>> {
        let bs = b.len();
        if !self.sb.meta_csum() {
            // An index node and an emptied leaf look alike here (one empty record over the block): both
            // read as records, which holds nothing either way; the index says which is which.
            let _ = lblk;
            return Ok(Some(bs));
        }
        if has_tail(b) {
            let seed = d.csum_seed(self.sb.seed);
            if crc32c(seed, &b[..bs - TAIL]) != g32(b, bs - TAIL + 8) {
                return Err(Error::Corrupt("directory block checksum"));
            }
            return Ok(Some(bs - TAIL));
        }
        if d.flags() & FL_INDEX != 0 {
            if lblk == 0 {
                return Ok(Some(bs));
            }
            if g32(b, 0) == 0 && g16(b, 4) as usize == bs {
                return Ok(None);
            }
        }
        Err(Error::Corrupt("directory block without its checksum"))
    }

    pub(crate) fn dir_nblocks(&self, d: &Inode) -> Result<u32> {
        let bs = self.sb.bs as u64;
        let size = d.size();
        // It has no holes and no block twice.
        if size % bs != 0 || size / bs > self.sb.blocks.min(u32::MAX as u64) || size == 0 {
            return Err(Error::Corrupt("directory size"));
        }
        Ok((size / bs) as u32)
    }

    pub(crate) fn dir_pblk(&mut self, d: &Inode, lblk: u32) -> Result<u64> {
        match self.ext_map(d, lblk)? {
            Map::Mapped { p, unwritten: false, .. } => Ok(p),
            _ => Err(Error::Corrupt("hole in a directory")),
        }
    }

    pub(crate) fn dir_inode(&mut self, ino: u32) -> Result<Inode> {
        let d = self.live_inode(ino)?;
        if !d.is_dir() {
            return Err(Error::NotDir);
        }
        Ok(d)
    }

    /// Asked of a directory about to be read whole: it goes from its first block to its last with none missing, and none is
    /// another, for a small disk may say one of its blocks is billions of a directory's. No list of its runs is made; of one in
    /// more than `RUNS_ASKED` the last are not compared, and it has no more blocks than the disk.
    fn dir_extents(&mut self, d: &Inode) -> Result<()> {
        let nblocks = self.dir_nblocks(d)? as u64;
        if nblocks > self.sb.blocks {
            return Err(Error::Corrupt("a directory's block twice in it"));
        }
        let (mut expect, mut nodes) = (0u64, 0);
        let mut on_disk = BTreeMap::new();
        let mut walk = self.ext_steps(d)?;
        while let Some(s) = self.ext_next(d, &mut walk)? {
            let Step::Run(e) = s else {
                nodes += 1;
                if nodes > EXTENTS_MAX / 8 {
                    return Err(Error::TooBig);
                }
                continue;
            };
            if e.unwritten || e.l as u64 != expect || e.end() > nblocks {
                return Err(Error::Corrupt("directory blocks not contiguous"));
            }
            expect = e.end();
            if on_disk.len() < RUNS_ASKED && !lay(&mut on_disk, e.p, e.len as u64) {
                return Err(Error::Corrupt("a directory's block twice in it"));
            }
        }
        if expect != nblocks {
            return Err(Error::Corrupt("directory blocks not contiguous"));
        }
        Ok(())
    }

    /// The next run of a directory that [`Fs::dir_extents`] found whole.
    fn dir_run(&mut self, d: &Inode, walk: &mut Steps) -> Result<Option<Ext>> {
        while let Some(s) = self.ext_next(d, walk)? {
            if let Step::Run(e) = s {
                return Ok(Some(e));
            }
        }
        Ok(None)
    }

    /// Looks through the blocks of a linear directory for a name; gives where it is, and a block with room for `need` bytes.
    fn dir_scan(&mut self, d: &Inode, name: &[u8], need: usize) -> Result<(Option<(u32, u32, u8)>, Option<u32>)> {
        if d.size() > LOOKED_THROUGH_MAX {
            return Err(Error::TooBig);
        }
        let (filetype, inodes) = (self.sb.filetype(), self.sb.inodes);
        let mut room = None;
        self.dir_extents(d)?;
        let mut walk = self.ext_steps(d)?;
        while let Some(e) = self.dir_run(d, &mut walk)? {
            for k in 0..e.len {
                let lblk = e.l + k;
                let b = self.meta(e.p + k as u64)?.to_vec();
                let Some(limit) = self.dir_limit(d, lblk, &b)? else { continue };
                for r in records(&b, limit, filetype, inodes)? {
                    if r.ino != 0 && &b[r.off + 8..r.off + 8 + r.name_len] == name {
                        return Ok((Some((r.ino, lblk, r.ft)), room));
                    }
                    let used = if r.ino == 0 { 0 } else { rec_size(r.name_len) };
                    if room.is_none() && r.rec_len - used >= need {
                        room = Some(lblk);
                    }
                }
            }
        }
        Ok((None, room))
    }

    /// Where a name is in a linear directory.
    fn linear_find(&mut self, d: &Inode, name: &[u8]) -> Result<Option<(u32, u32, u8)>> {
        if !self.build_index(d)? {
            return Ok(self.dir_scan(d, name, usize::MAX)?.0);
        }
        Ok(self.dirs.map.get(&d.ino).and_then(|ix| ix.names.get(name)).copied())
    }

    /// Reads every block of a directory into its name index; false when it is too large for one, or its names for the memory
    /// there is for them: it is then looked through, block by block.
    fn build_index(&mut self, d: &Inode) -> Result<bool> {
        if self.dirs.map.contains_key(&d.ino) {
            return Ok(true);
        }
        if d.size() > INDEXED_MAX {
            return Ok(false);
        }
        let nblocks = self.dir_nblocks(d)?;
        self.dir_extents(d)?;
        let filetype = self.sb.filetype();
        let inodes = self.sb.inodes;
        let bs = self.sb.bs as usize;
        let mut idx = DirIndex { names: BTreeMap::new(), roomy: BTreeSet::new(), nblocks, bytes: 0 };
        let mut walk = self.ext_steps(d)?;
        while let Some(e) = self.dir_run(d, &mut walk)? {
            for k in 0..e.len {
                let lblk = e.l + k;
                let b = self.meta(e.p + k as u64)?.to_vec();
                let Some(limit) = self.dir_limit(d, lblk, &b)? else { continue };
                let recs = records(&b, limit, filetype, inodes)?;
                let mut gap = 0usize;
                for r in &recs {
                    if r.ino == 0 {
                        gap = gap.max(r.rec_len);
                        continue;
                    }
                    gap = gap.max(r.rec_len - rec_size(r.name_len));
                    idx.bytes += name_bytes(r.name_len);
                    if idx.bytes > self.dirs.most {
                        return Ok(false);
                    }
                    if self.dirs.total + idx.bytes > self.dirs.most {
                        self.dirs.clear();
                    }
                    let name = b[r.off + 8..r.off + 8 + r.name_len].to_vec();
                    if idx.names.insert(name, (r.ino, lblk, r.ft)).is_some() {
                        return Err(Error::Corrupt("a name twice in a directory"));
                    }
                }
                if gap >= ROOMY && limit == bs - if self.sb.meta_csum() { TAIL } else { 0 } {
                    idx.roomy.insert(lblk);
                }
            }
        }
        self.dirs.total += idx.bytes;
        self.dirs.map.insert(d.ino, idx);
        Ok(true)
    }

    /// Looks a name up in directory `dir`; gives its inode.
    pub fn lookup(&mut self, dir: u32, name: &[u8]) -> Result<u32> {
        if name.is_empty() || name.len() > NAME_MAX {
            return Err(if name.is_empty() { Error::NotFound } else { Error::NameTooLong });
        }
        let d = self.dir_inode(dir)?;
        Ok(self.dir_find(&d, name)?.ok_or(Error::NotFound)?.0)
    }

    pub(crate) fn dir_find(&mut self, d: &Inode, name: &[u8]) -> Result<Option<(u32, u8)>> {
        if let Some(ix) = self.dirs.map.get(&d.ino) {
            return Ok(ix.names.get(name).map(|&(i, _, t)| (i, t)));
        }
        if d.flags() & FL_INDEX != 0 {
            if name == b"." || name == b".." {
                return self.dx_dots(d, name);
            }
            if let Some(r) = self.dx_find(d, name)? {
                return Ok(r.map(|(_, i, t)| (i, t)));
            }
        }
        Ok(self.linear_find(d, name)?.map(|(i, _, t)| (i, t)))
    }

    /// Lists a directory from position `pos` (0 at the start): at most `max` entries, and the position
    /// to go on from (`None` at the end). Positions stay valid while names are added or removed.
    pub fn readdir(&mut self, dir: u32, pos: u64, max: usize) -> Result<(Vec<DirEntry>, Option<u64>)> {
        let mut all = u32::MAX;
        self.readdir_within(dir, pos, max, &mut all)
    }

    /// As [`Fs::readdir`], reading at most `blocks` blocks, which it counts down: at 0 it stops with a position to go on from,
    /// maybe with no name found yet.
    pub fn readdir_within(&mut self, dir: u32, pos: u64, max: usize, blocks: &mut u32) -> Result<(Vec<DirEntry>, Option<u64>)> {
        let d = self.dir_inode(dir)?;
        let nblocks = self.dir_nblocks(&d)?;
        let bs = self.sb.bs as u64;
        let filetype = self.sb.filetype();
        let inodes = self.sb.inodes;
        let mut out = Vec::new();
        let mut lblk = pos / bs;
        let mut from = (pos % bs) as usize;
        while lblk < nblocks as u64 {
            let Some(left) = blocks.checked_sub(1) else { return Ok((out, Some(lblk * bs + from as u64))) };
            *blocks = left;
            let p = self.dir_pblk(&d, lblk as u32)?;
            let b = self.meta(p)?.to_vec();
            if let Some(limit) = self.dir_limit(&d, lblk as u32, &b)? {
                for r in records(&b, limit, filetype, inodes)? {
                    if r.off < from || r.ino == 0 {
                        continue;
                    }
                    if out.len() == max {
                        return Ok((out, Some(lblk * bs + r.off as u64)));
                    }
                    out.push(DirEntry {
                        ino: r.ino,
                        kind: FileType::from_dirent(r.ft),
                        name: b[r.off + 8..r.off + 8 + r.name_len].to_vec(),
                        next: lblk * bs + (r.off + r.rec_len) as u64,
                    });
                }
            }
            lblk += 1;
            from = 0;
        }
        Ok((out, None))
    }

    /// Turns a hashed directory back into a linear one (see the module's words).
    pub(crate) fn deindex(&mut self, d: &mut Inode) -> Result<()> {
        if d.flags() & FL_INDEX == 0 {
            return Ok(());
        }
        self.dirs.drop_dir(d.ino);
        self.dir_extents(d)?;
        let nblocks = self.dir_nblocks(d)?;
        let bs = self.sb.bs as usize;
        let csum = self.sb.meta_csum();
        let seed = d.csum_seed(self.sb.seed);
        let parent = {
            let p = self.dir_pblk(d, 0)?;
            let b = self.meta(p)?;
            if g16(b, 4) != 12 || g32(b, 12) == 0 {
                return Err(Error::Corrupt("hash index root"));
            }
            g32(b, 12)
        };
        for lblk in 0..nblocks {
            let p = self.dir_pblk(d, lblk)?;
            let b = self.meta(p)?.to_vec();
            let is_node = lblk > 0 && !(csum && has_tail(&b)) && g32(&b, 0) == 0 && g16(&b, 4) as usize == bs;
            if lblk == 0 {
                let self_ino = d.ino;
                let nb = self.meta_mut(p)?;
                dir_block(nb, &[(self_ino, b".", 2), (parent, b"..", 2)], csum);
                if csum {
                    seal_block(nb, seed);
                }
            } else if is_node {
                let nb = self.meta_mut(p)?;
                dir_block(nb, &[], csum);
                if csum {
                    seal_block(nb, seed);
                }
            }
        }
        d.set_flags(d.flags() & !FL_INDEX);
        Ok(())
    }

    /// The directory's name index, made linear and read first if need be (for a change); false: it is too large for one.
    fn index_rw(&mut self, d: &mut Inode) -> Result<bool> {
        self.deindex(d)?;
        self.build_index(d)
    }

    /// Adds a name. The caller writes `d` afterwards.
    pub(crate) fn dir_add(&mut self, d: &mut Inode, name: &[u8], ino: u32, ft: u8) -> Result<()> {
        // Removed while open: it lives without a name until its last close, and nothing is made in it.
        if d.links() == 0 {
            return Err(Error::NotFound);
        }
        if d.flags() & FL_INDEX != 0 {
            self.dirs.drop_dir(d.ino);
            match self.dx_find(d, name)? {
                Some(Some(_)) => return Err(Error::Exists),
                Some(None) => {
                    if self.dx_add(d, name, ino, ft)? {
                        return Ok(());
                    }
                    if d.size() > INDEXED_MAX {
                        return Err(Error::NoSpace);
                    }
                }
                None => {}
            }
        }
        let need = rec_size(name.len());
        let mut tries: Vec<u32> = Vec::new();
        let nb = if self.index_rw(d)? {
            let ix = self.dirs.map.get(&d.ino).ok_or(Error::Invalid)?;
            if ix.names.contains_key(name) {
                return Err(Error::Exists);
            }
            if let Some(&r) = ix.roomy.iter().next() {
                tries.push(r);
            }
            if ix.nblocks > 0 && tries.first() != Some(&(ix.nblocks - 1)) {
                tries.push(ix.nblocks - 1);
            }
            ix.nblocks
        } else {
            let (there, room) = self.dir_scan(d, name, need)?;
            if there.is_some() {
                return Err(Error::Exists);
            }
            tries.extend(room);
            self.dir_nblocks(d)?
        };
        for lblk in tries {
            if self.block_insert(d, lblk, name, ino, ft, need)? {
                return Ok(());
            }
        }
        // A new block at the end; a directory outgrowing its first block becomes hashed, as Linux's do.
        if nb == 1 && self.can_index() {
            self.make_hashed_in(d)?;
            if self.dx_add(d, name, ino, ft)? {
                return Ok(());
            }
            return Err(Error::Invalid);
        }
        if nb as u64 + 1 > self.sb.max_lblocks() || (nb as u64 + 1) * self.sb.bs as u64 >= 1 << 31 {
            return Err(Error::NoSpace);
        }
        let goal = if nb > 0 { self.dir_pblk(d, nb - 1)? + 1 } else { 0 };
        let (p, _) = self.alloc_blocks(goal, 1)?;
        self.ext_insert(d, nb, 1, p)?;
        let bs = self.sb.bs;
        d.add_blocks(1, bs);
        d.set_size(d.size() + bs as u64);
        let csum = self.sb.meta_csum();
        let seed = d.csum_seed(self.sb.seed);
        let b = self.cache.zeroed(p)?;
        dir_block(b, &[(ino, name, ft)], csum);
        if csum {
            seal_block(b, seed);
        }
        if d.size() > INDEXED_MAX {
            self.dirs.drop_dir(d.ino);
        }
        if let Some(ix) = self.dirs.map.get_mut(&d.ino) {
            ix.nblocks = nb + 1;
            if bs as usize - TAIL - need >= ROOMY {
                ix.roomy.insert(nb);
            }
        }
        self.dirs.named(d.ino, name, (ino, nb, ft));
        Ok(())
    }

    pub(crate) fn block_insert(&mut self, d: &Inode, lblk: u32, name: &[u8], ino: u32, ft: u8, need: usize) -> Result<bool> {
        let p = self.dir_pblk(d, lblk)?;
        let b = self.meta(p)?.to_vec();
        let Some(limit) = self.dir_limit(d, lblk, &b)? else { return Ok(false) };
        let recs = records(&b, limit, self.sb.filetype(), self.sb.inodes)?;
        let csum = self.sb.meta_csum();
        let seed = d.csum_seed(self.sb.seed);
        let mut done = false;
        for r in &recs {
            let used = if r.ino == 0 { 0 } else { rec_size(r.name_len) };
            if r.rec_len - used >= need {
                let nbk = self.meta_mut(p)?;
                if r.ino == 0 {
                    put_rec(nbk, r.off, ino, r.rec_len, name, ft);
                } else {
                    p16(nbk, r.off + 4, used as u16);
                    put_rec(nbk, r.off + used, ino, r.rec_len - used, name, ft);
                }
                if csum {
                    seal_block(nbk, seed);
                }
                done = true;
                break;
            }
        }
        if done {
            self.refresh_room(d, lblk, p)?;
            self.dirs.named(d.ino, name, (ino, lblk, ft));
        } else if let Some(ix) = self.dirs.map.get_mut(&d.ino) {
            ix.roomy.remove(&lblk);
        }
        Ok(done)
    }

    fn refresh_room(&mut self, d: &Inode, lblk: u32, p: u64) -> Result<()> {
        let b = self.meta(p)?.to_vec();
        let Some(limit) = self.dir_limit(d, lblk, &b)? else { return Ok(()) };
        let mut gap = 0;
        for r in records(&b, limit, self.sb.filetype(), self.sb.inodes)? {
            gap = gap.max(if r.ino == 0 { r.rec_len } else { r.rec_len - rec_size(r.name_len) });
        }
        if let Some(ix) = self.dirs.map.get_mut(&d.ino) {
            if gap >= ROOMY {
                ix.roomy.insert(lblk);
            } else {
                ix.roomy.remove(&lblk);
            }
        }
        Ok(())
    }

    /// Removes a name; gives its inode and type byte.
    pub(crate) fn dir_remove(&mut self, d: &mut Inode, name: &[u8]) -> Result<(u32, u8)> {
        let (ino, lblk, ft) = match self.hashed_find(d, name)? {
            Some(x) => x,
            None => {
                self.deindex(d)?;
                self.linear_find(d, name)?.ok_or(Error::NotFound)?
            }
        };
        let p = self.dir_pblk(d, lblk)?;
        let b = self.meta(p)?.to_vec();
        let limit = self.dir_limit(d, lblk, &b)?.ok_or(Error::Invalid)?;
        let recs = records(&b, limit, self.sb.filetype(), self.sb.inodes)?;
        let k = recs
            .iter()
            .position(|r| r.ino != 0 && &b[r.off + 8..r.off + 8 + r.name_len] == name)
            .ok_or(Error::Corrupt("directory index out of step"))?;
        let csum = self.sb.meta_csum();
        let seed = d.csum_seed(self.sb.seed);
        let nb = self.meta_mut(p)?;
        if k == 0 {
            p32(nb, recs[0].off, 0);
            p8(nb, recs[0].off + 6, 0);
            p8(nb, recs[0].off + 7, 0);
        } else {
            let pr = recs[k - 1];
            p16(nb, pr.off + 4, (pr.rec_len + recs[k].rec_len) as u16);
        }
        if csum {
            seal_block(nb, seed);
        }
        self.refresh_room(d, lblk, p)?;
        if let Some(ix) = self.dirs.map.get_mut(&d.ino) {
            if ix.names.remove(name).is_some() {
                ix.bytes -= name_bytes(name.len());
                self.dirs.total -= name_bytes(name.len());
            }
        }
        Ok((ino, ft))
    }

    /// Points an existing name at another inode.
    pub(crate) fn dir_set(&mut self, d: &mut Inode, name: &[u8], ino: u32, ft: u8) -> Result<()> {
        if d.flags() & FL_INDEX != 0 && name == b".." {
            // In the root block, outside the index; the index's checksum covers it.
            let p = self.dir_pblk(d, 0)?;
            let filetype = self.sb.filetype();
            let b = self.meta_mut(p)?;
            p32(b, 12, ino);
            if filetype {
                p8(b, 19, ft);
            }
            return self.dx_reseal_root(d);
        }
        let lblk = match self.hashed_find(d, name)? {
            Some(x) => x.1,
            None => {
                self.deindex(d)?;
                self.linear_find(d, name)?.ok_or(Error::NotFound)?.1
            }
        };
        let p = self.dir_pblk(d, lblk)?;
        let b = self.meta(p)?.to_vec();
        let limit = self.dir_limit(d, lblk, &b)?.ok_or(Error::Invalid)?;
        let recs = records(&b, limit, self.sb.filetype(), self.sb.inodes)?;
        let r = *recs
            .iter()
            .find(|r| r.ino != 0 && &b[r.off + 8..r.off + 8 + r.name_len] == name)
            .ok_or(Error::Corrupt("directory index out of step"))?;
        let csum = self.sb.meta_csum();
        let seed = d.csum_seed(self.sb.seed);
        let filetype = self.sb.filetype();
        let nb = self.meta_mut(p)?;
        p32(nb, r.off, ino);
        if filetype {
            p8(nb, r.off + 7, ft);
        }
        if csum {
            seal_block(nb, seed);
        }
        self.dirs.named(d.ino, name, (ino, lblk, ft));
        Ok(())
    }

    /// Finds a name in a hashed directory through its index: `Some((ino, leaf, type))`, `NotFound`, or
    /// `None` when the directory is linear or its hash unknown (the caller turns it linear).
    fn hashed_find(&mut self, d: &Inode, name: &[u8]) -> Result<Option<(u32, u32, u8)>> {
        if d.flags() & FL_INDEX == 0 {
            return Ok(None);
        }
        self.dirs.drop_dir(d.ino);
        match self.dx_find(d, name)? {
            Some(Some((lblk, ino, ft))) => Ok(Some((ino, lblk, ft))),
            Some(None) => Err(Error::NotFound),
            None => Ok(None),
        }
    }

    /// Whether a directory holds only `.` and `..`.
    pub(crate) fn dir_empty(&mut self, d: &mut Inode) -> Result<bool> {
        if d.flags() & FL_INDEX != 0 || !self.build_index(d)? {
            self.dir_extents(d)?;
            let mut pos = 0;
            loop {
                let (v, next) = self.readdir(d.ino, pos, 32)?;
                if v.iter().any(|e| e.name != b"." && e.name != b"..") {
                    return Ok(false);
                }
                match next {
                    Some(p) => pos = p,
                    None => return Ok(true),
                }
            }
        }
        let ix = self.dirs.map.get(&d.ino).ok_or(Error::Invalid)?;
        Ok(ix.names.keys().all(|n| n == b"." || n == b".."))
    }

    /// Whether a directory is hashed (has an htree index).
    pub fn is_hashed(&mut self, dir: u32) -> Result<bool> {
        Ok(self.dir_inode(dir)?.flags() & FL_INDEX != 0)
    }

    /// Rewrites directory `dir` as a hashed directory (one or two index levels) with the disk's default
    /// hash, at once. A directory also becomes hashed by itself when it outgrows its first block, and
    /// stays hashed as names are added and removed.
    pub fn make_hashed(&mut self, dir: u32) -> Result<()> {
        self.op(|fs| {
            let mut d = fs.dir_inode(dir)?;
            fs.make_hashed_in(&mut d)?;
            fs.write_inode(&mut d)
        })
    }

    /// Rewrites `d` as a hashed directory (the caller writes the inode).
    pub(crate) fn make_hashed_in(&mut self, d: &mut Inode) -> Result<()> {
        if !self.index_rw(d)? {
            return Err(Error::TooBig);
        }
        let ix = self.dirs.map.get(&d.ino).ok_or(Error::Invalid)?;
        // Its names are held twice more while the blocks are made. A directory of one block always is.
        if ix.nblocks > 1 && ix.bytes > self.dirs.most / 3 {
            return Err(Error::NoMemory);
        }
        let parent = ix.names.get(&b".."[..]).map(|x| x.0).ok_or(Error::Corrupt("no .."))?;
        let mut version = self.sb.def_hash;
        if version > hash::TEA {
            return Err(Error::Unsupported("hash version"));
        }
        if self.sb.unsigned_hash {
            version += 3;
        }
        let seed_h = self.sb.hash_seed;
        let mut ents: Vec<(u32, Vec<u8>, u32, u8)> = Vec::new();
        ents.try_reserve_exact(ix.names.len()).map_err(|_| Error::NoMemory)?;
        for (n, &(ino, _, ft)) in &ix.names {
            if n == b"." || n == b".." {
                continue;
            }
            ents.push((hash::name_hash(n, version, &seed_h).ok_or(Error::Invalid)?, n.clone(), ino, ft));
        }
        phai_slots::sort_in_place(&mut ents, |a, b| a < b);
        let bs = self.sb.bs as usize;
        let csum = self.sb.meta_csum();
        let limit = bs - if csum { TAIL } else { 0 };
        // Leaves: (first hash with the continuation bit, records).
        let mut leaves: Vec<(u32, Vec<(u32, Vec<u8>, u8)>)> = Vec::new();
        let mut used = limit;
        let mut last_hash = None;
        for (h, n, ino, ft) in ents {
            let need = rec_size(n.len());
            if used + need > limit {
                let cont = if last_hash == Some(h) { 1 } else { 0 };
                leaves.push((h | cont, Vec::new()));
                used = 0;
            }
            used += need;
            last_hash = Some(h);
            if let Some(l) = leaves.last_mut() {
                l.1.push((ino, n, ft));
            }
        }
        if leaves.is_empty() {
            leaves.push((0, Vec::new()));
        }
        let tailsz = if csum { 8 } else { 0 };
        let root_limit = (bs - 0x20 - tailsz) / 8;
        let node_limit = (bs - 8 - tailsz) / 8;
        let nodes: Vec<&[(u32, Vec<(u32, Vec<u8>, u8)>)]> =
            if leaves.len() <= root_limit { Vec::new() } else { leaves.chunks(node_limit).collect() };
        if nodes.len() > root_limit {
            return Err(Error::TooBig);
        }
        // Build every block's bytes: root, nodes, leaves.
        let seed = d.csum_seed(self.sb.seed);
        let nleaf0 = 1 + nodes.len() as u32;
        let mut blocks: Vec<Vec<u8>> = Vec::new();
        let mut root = alloc::vec![0u8; bs];
        put_rec(&mut root, 0, d.ino, 12, b".", 2);
        put_rec(&mut root, 12, parent, bs - 12, b"..", 2);
        p8(&mut root, 0x1C, self.sb.def_hash);
        p8(&mut root, 0x1D, 8);
        p8(&mut root, 0x1E, if nodes.is_empty() { 0 } else { 1 });
        let root_entries: Vec<(u32, u32)> = if nodes.is_empty() {
            leaves.iter().enumerate().map(|(k, l)| (l.0, nleaf0 + k as u32)).collect()
        } else {
            let mut v = Vec::new();
            let mut li = 0usize;
            for (k, ch) in nodes.iter().enumerate() {
                v.push((ch[0].0, 1 + k as u32));
                li += ch.len();
            }
            let _ = li;
            v
        };
        put_dx(&mut root, 0x20, root_limit, &root_entries, csum, seed);
        blocks.push(root);
        let mut li = 0u32;
        for ch in &nodes {
            let mut nb = alloc::vec![0u8; bs];
            put_rec(&mut nb, 0, 0, bs, &[], 0);
            let ents: Vec<(u32, u32)> = ch.iter().enumerate().map(|(k, l)| (l.0, nleaf0 + li + k as u32)).collect();
            li += ch.len() as u32;
            put_dx(&mut nb, 8, node_limit, &ents, csum, seed);
            blocks.push(nb);
        }
        for (_, recs) in &leaves {
            let mut lb = alloc::vec![0u8; bs];
            let r: Vec<(u32, &[u8], u8)> = recs.iter().map(|(i, n, t)| (*i, n.as_slice(), *t)).collect();
            dir_block(&mut lb, &r, csum);
            if csum {
                seal_block(&mut lb, seed);
            }
            blocks.push(lb);
        }
        // Replace the directory's blocks.
        self.dirs.drop_dir(d.ino);
        self.ext_truncate(d, 0)?;
        let mut goal = 0u64;
        for (k, data) in blocks.iter().enumerate() {
            let (p, _) = self.alloc_blocks(goal, 1)?;
            goal = p + 1;
            self.ext_insert(d, k as u32, 1, p)?;
            self.cache.zeroed(p)?.copy_from_slice(data);
            d.add_blocks(1, bs as u32);
        }
        d.set_size(blocks.len() as u64 * bs as u64);
        d.set_flags(d.flags() | FL_INDEX);
        Ok(())
    }
}

/// The (hash, block) entries of an index block whose count/limit header is at `at`. The first entry's
/// hash is taken as 0.
pub(crate) fn dx_entries(b: &[u8], at: usize, bs: usize) -> Result<Vec<(u32, u32)>> {
    let limit = g16(b, at) as usize;
    let count = g16(b, at + 2) as usize;
    if count == 0 || count > limit || at + 8 * limit > bs {
        return Err(Error::Corrupt("hash index counts"));
    }
    let mut v = Vec::with_capacity(count);
    for k in 0..count {
        let o = at + 8 * k;
        let h = if k == 0 { 0 } else { g32(b, o) };
        if k > 0 && h < v.last().map(|x: &(u32, u32)| x.0).unwrap_or(0) {
            return Err(Error::Corrupt("hash index out of order"));
        }
        v.push((h, g32(b, o + 4)));
    }
    Ok(v)
}

pub(crate) fn put_dx(b: &mut [u8], at: usize, limit: usize, ents: &[(u32, u32)], csum: bool, seed: u32) {
    p16(b, at, limit as u16);
    p16(b, at + 2, ents.len() as u16);
    for (k, &(h, blk)) in ents.iter().enumerate() {
        let o = at + 8 * k;
        if k > 0 {
            p32(b, o, h);
        }
        p32(b, o + 4, blk);
    }
    if csum {
        // The index tail after `limit` entries: reserved, then the checksum over the header and the
        // entries in use and the tail with its checksum field zero (untried against Linux).
        let t = at + 8 * limit;
        let n = at + 8 * ents.len();
        let mut c = crc32c(seed, &b[..n]);
        c = crc32c(c, &[0u8; 8]);
        p32(b, t, 0);
        p32(b, t + 4, c);
    }
}
