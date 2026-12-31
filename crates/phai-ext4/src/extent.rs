//! Extent trees (ext4 documentation, "Extent Tree"): the root in the inode's 60 bytes, index and leaf
//! blocks below it with a checksum tail. Lookups walk one path; inserts change one path and split or
//! grow as a B-tree; truncation rebuilds the tree from what is kept, reusing its own blocks.

use alloc::collections::BTreeSet;
use alloc::vec::Vec;

use crate::bytes::*;
use crate::crc::crc32c;
use crate::device::BlockDevice;
use crate::fs::Fs;
use crate::inode::{FL_EXTENTS, Inode};
use crate::pieces::List;
use crate::{Error, Result};

const MAGIC: u16 = 0xF30A;
/// The most extents of a directory or a journal: 1.5 MiB of them. A directory of 64 MiB in blocks of 1 KiB has no more.
pub(crate) const EXTENTS_MAX: usize = 1 << 16;
const MAX_DEPTH: u16 = 5;
/// The longest initialized extent.
pub(crate) const MAX_LEN: u32 = 32768;
const ROOT_CAP: usize = 4;

/// One extent: logical blocks `l..l+len` at physical `p..p+len`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ext {
    pub l: u32,
    pub len: u32,
    pub p: u64,
    pub unwritten: bool,
}

impl Ext {
    pub fn end(&self) -> u64 {
        self.l as u64 + self.len as u64
    }
}

/// What a logical block is.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Map {
    /// Mapped at `p`; `len` blocks from here are mapped the same way.
    Mapped { p: u64, len: u64, unwritten: bool },
    /// Not mapped; `len` blocks from here are not.
    Hole { len: u64 },
}

/// One step of a walk through a tree ([`Fs::ext_next`]).
#[derive(Clone, Copy, Debug)]
pub(crate) enum Step {
    /// A block of the tree.
    Node(u64),
    Run(Ext),
}

pub(crate) struct Steps {
    /// Blocks still to read, their depth and their range: each is read when its turn comes, so one block of each level is
    /// held, not all their children.
    stack: Vec<(u64, u16, u64, u64)>,
    next: Option<(u64, u16, u64, u64)>,
    leaf: Vec<Ext>,
    at: usize,
    range: (u64, u64),
    prev_end: u64,
}

impl Steps {
    fn enter(&mut self, n: Node, lo: u64, hi: u64) -> Result<()> {
        let first = self.stack.len();
        self.stack.try_reserve(n.idx.len()).map_err(|_| Error::NoMemory)?;
        for (k, &(key, child)) in n.idx.iter().enumerate() {
            let klo = key as u64;
            let khi = n.idx.get(k + 1).map(|x| x.0 as u64).unwrap_or(hi);
            if klo < lo || klo >= hi {
                return Err(Error::Corrupt("extent index outside its range"));
            }
            self.stack.push((child, n.depth - 1, klo, khi));
        }
        // The last first, so they are taken in key order.
        self.stack[first..].reverse();
        (self.leaf, self.at, self.range) = (n.ext, 0, (lo, hi));
        Ok(())
    }
}

#[derive(Clone, Debug)]
struct Node {
    depth: u16,
    max: u16,
    ext: Vec<Ext>,
    idx: Vec<(u32, u64)>,
}

impl Node {
    fn count(&self) -> usize {
        if self.depth == 0 { self.ext.len() } else { self.idx.len() }
    }
    fn first_key(&self) -> Option<u32> {
        if self.depth == 0 { self.ext.first().map(|e| e.l) } else { self.idx.first().map(|i| i.0) }
    }
}

/// A tree block's header: how many entries it has, may have, and how deep it is.
fn head(b: &[u8], cap: usize) -> Result<(usize, u16, u16)> {
    if g16(b, 0) != MAGIC {
        return Err(Error::Corrupt("extent header magic"));
    }
    let n = g16(b, 2) as usize;
    let max = g16(b, 4);
    let depth = g16(b, 6);
    if max as usize > cap || n > max as usize || depth > MAX_DEPTH || 12 + 12 * max as usize > b.len() {
        return Err(Error::Corrupt("extent header counts"));
    }
    Ok((n, max, depth))
}

/// The first logical block of entry `i`, of a leaf or of an index block.
fn key_at(b: &[u8], i: usize) -> u32 {
    g32(b, 12 + 12 * i)
}

/// Entry `i` of a leaf, inside the file system.
fn ext_at(b: &[u8], i: usize, blocks: u64) -> Result<Ext> {
    let o = 12 + 12 * i;
    let raw = g16(b, o + 4) as u32;
    let (len, unwritten) = if raw > MAX_LEN { (raw - MAX_LEN, true) } else { (raw, false) };
    let p = (g16(b, o + 6) as u64) << 32 | g32(b, o + 8) as u64;
    let e = Ext { l: g32(b, o), len, p, unwritten };
    if len == 0 || p == 0 || p.checked_add(len as u64).is_none_or(|x| x > blocks) || e.end() > 1u64 << 32 {
        return Err(Error::Corrupt("extent points outside the file system"));
    }
    Ok(e)
}

/// The block entry `i` of an index block leads to, inside the file system.
fn child_at(b: &[u8], i: usize, blocks: u64) -> Result<u64> {
    let o = 12 + 12 * i;
    let child = g32(b, o + 4) as u64 | (g16(b, o + 8) as u64) << 32;
    if child == 0 || child >= blocks {
        return Err(Error::Corrupt("extent index points outside the file system"));
    }
    Ok(child)
}

/// Every one of the `n` entries, each checked and in order: a leaf's to `ext`, an index block's to `idx`.
fn entries(b: &[u8], n: usize, depth: u16, blocks: u64, mut ext: impl FnMut(Ext), mut idx: impl FnMut(u32, u64)) -> Result<()> {
    let mut prev_end = 0u64;
    for i in 0..n {
        let l = key_at(b, i);
        if depth == 0 {
            let e = ext_at(b, i, blocks)?;
            if (l as u64) < prev_end {
                return Err(Error::Corrupt("extents out of order"));
            }
            prev_end = e.end();
            ext(e);
        } else {
            let child = child_at(b, i, blocks)?;
            if i > 0 && (l as u64) < prev_end {
                return Err(Error::Corrupt("extent index out of order"));
            }
            prev_end = l as u64 + 1;
            idx(l, child);
        }
    }
    Ok(())
}

fn parse(b: &[u8], cap: usize, blocks: u64) -> Result<Node> {
    let (n, max, depth) = head(b, cap)?;
    let (mut ext, mut idx) = (Vec::new(), Vec::new());
    entries(b, n, depth, blocks, |e| ext.push(e), |l, child| idx.push((l, child)))?;
    Ok(Node { depth, max, ext, idx })
}

/// What one block of a tree says of a logical block.
enum Found {
    Run(Ext),
    /// Not mapped before this logical block.
    Before(u32),
    /// Not mapped to the end of what this block is asked for.
    End,
    /// In this block of the tree; its next neighbour begins at `next`.
    Below { child: u64, next: Option<u32> },
}

/// Logical block `l` among the `n` entries of a tree block ([`entries`] found them in order), nothing copied out of it.
fn find(b: &[u8], n: usize, depth: u16, blocks: u64, l: u32) -> Result<Found> {
    // How many begin at `l` or before it.
    let (mut k, mut end) = (0, n);
    while k < end {
        let mid = (k + end) / 2;
        if key_at(b, mid) <= l { k = mid + 1 } else { end = mid }
    }
    let next = (k < n).then(|| key_at(b, k));
    if k > 0 {
        if depth > 0 {
            return Ok(Found::Below { child: child_at(b, k - 1, blocks)?, next });
        }
        let e = ext_at(b, k - 1, blocks)?;
        if (l as u64) < e.end() {
            return Ok(Found::Run(e));
        }
    }
    Ok(next.map_or(Found::End, Found::Before))
}

fn encode(node: &Node, b: &mut [u8]) {
    p16(b, 0, MAGIC);
    p16(b, 2, node.count() as u16);
    p16(b, 4, node.max);
    p16(b, 6, node.depth);
    p32(b, 8, 0);
    let end = core::cmp::min(b.len(), 12 + 12 * node.max as usize);
    if end > 12 {
        b[12..end].fill(0);
    }
    if node.depth == 0 {
        for (i, e) in node.ext.iter().enumerate() {
            let o = 12 + 12 * i;
            p32(b, o, e.l);
            p16(b, o + 4, if e.unwritten { (e.len + MAX_LEN) as u16 } else { e.len as u16 });
            p16(b, o + 6, (e.p >> 32) as u16);
            p32(b, o + 8, e.p as u32);
        }
    } else {
        for (i, &(l, c)) in node.idx.iter().enumerate() {
            let o = 12 + 12 * i;
            p32(b, o, l);
            p32(b, o + 4, c as u32);
            p16(b, o + 8, (c >> 32) as u16);
            p16(b, o + 10, 0);
        }
    }
}

/// An empty root (a new file's i_block), or one holding `exts` (at most 4).
pub(crate) fn root_bytes(b: &mut [u8], exts: &[Ext]) {
    b.fill(0);
    encode(&Node { depth: 0, max: ROOT_CAP as u16, ext: exts.to_vec(), idx: Vec::new() }, b);
}

impl<D: BlockDevice> Fs<D> {
    fn block_cap(&self) -> usize {
        (self.sb.bs as usize - 12) / 12
    }

    fn root(&self, i: &Inode) -> Result<Node> {
        if i.flags() & FL_EXTENTS == 0 {
            return Err(BLOCK_MAPPED);
        }
        parse(i.i_block(), ROOT_CAP, self.sb.blocks)
    }

    /// Refuses blocks that no file has, unless `i` is the journal, whose blocks are among them.
    fn may_have(&self, i: &Inode, s: u64, len: u64) -> Result<()> {
        if i.ino == self.sb.journal_ino { Ok(()) } else { self.not_ours(s, len) }
    }

    fn node_read(&mut self, i: &Inode, blk: u64, depth: u16) -> Result<Node> {
        let cap = self.block_cap();
        let blocks = self.sb.blocks;
        let meta = self.sb.meta_csum();
        let seed = i.csum_seed(self.sb.seed);
        self.may_have(i, blk, 1)?;
        let b = self.meta(blk)?;
        let n = parse(b, cap, blocks)?;
        if n.depth != depth {
            return Err(Error::Corrupt("extent tree depth"));
        }
        if meta {
            let t = 12 + 12 * n.max as usize;
            if t + 4 > b.len() || crc32c(seed, &b[..t]) != g32(b, t) {
                return Err(Error::Corrupt("extent block checksum"));
            }
        }
        Ok(n)
    }

    /// Logical block `l` in the tree block `blk` of the inode. Its checksum and its entries are looked at once for the bytes
    /// held (the cache's mark, which a change of them takes off), not at every read of the file.
    fn node_find(&mut self, i: &Inode, blk: u64, depth: u16, l: u32) -> Result<Found> {
        let (cap, blocks, meta) = (self.block_cap(), self.sb.blocks, self.sb.meta_csum());
        self.may_have(i, blk, 1)?;
        if blk >= blocks {
            return Err(Error::Corrupt("block number outside the file system"));
        }
        // The seed is this inode's of this generation: another's tree that names the block is looked at itself. The journal's
        // may lead anywhere, to an inode table too, whose marks mean something else.
        let seed = i.csum_seed(self.sb.seed);
        let mark = (i.ino != self.sb.journal_ino).then_some(1 << 63 | u64::from(seed));
        let (b, good) = self.cache.get_marked(&mut self.dev, blk)?;
        let (n, max, deep) = head(b, cap)?;
        let known = mark == Some(*good);
        if !known {
            entries(b, n, deep, blocks, |_| (), |_, _| ())?;
        }
        if deep != depth {
            return Err(Error::Corrupt("extent tree depth"));
        }
        if !known {
            let t = 12 + 12 * max as usize;
            if meta && (t + 4 > b.len() || crc32c(seed, &b[..t]) != g32(b, t)) {
                return Err(Error::Corrupt("extent block checksum"));
            }
            if let Some(m) = mark {
                *good = m;
            }
        }
        find(b, n, depth, blocks, l)
    }

    fn node_write(&mut self, i: &mut Inode, blk: Option<u64>, n: &Node) -> Result<()> {
        match blk {
            None => encode(n, i.i_block_mut()),
            Some(blk) => {
                let meta = self.sb.meta_csum();
                let seed = i.csum_seed(self.sb.seed);
                let b = self.meta_mut(blk)?;
                encode(n, b);
                if meta {
                    let t = 12 + 12 * n.max as usize;
                    let c = crc32c(seed, &b[..t]);
                    p32(b, t, c);
                }
            }
        }
        Ok(())
    }

    /// What logical block `l` of the inode is.
    pub(crate) fn ext_map(&mut self, i: &Inode, l: u32) -> Result<Map> {
        if i.flags() & FL_EXTENTS == 0 {
            if i.size() == 0 {
                return Ok(Map::Hole { len: u64::MAX });
            }
            return Err(BLOCK_MAPPED);
        }
        let (b, blocks) = (i.i_block(), self.sb.blocks);
        let (n, _, mut depth) = head(b, ROOT_CAP)?;
        entries(b, n, depth, blocks, |_| (), |_, _| ())?;
        let mut found = find(b, n, depth, blocks, l)?;
        let (mut upper, l64) = (1u64 << 32, l as u64);
        // Each block below is one less deep than the one above it, so this ends.
        loop {
            found = match found {
                Found::Run(e) => {
                    self.may_have(i, e.p, e.len as u64)?;
                    return Ok(Map::Mapped { p: e.p + (l - e.l) as u64, len: e.end() - l64, unwritten: e.unwritten });
                }
                Found::Before(next) => return Ok(Map::Hole { len: next as u64 - l64 }),
                Found::End => return Ok(Map::Hole { len: upper.saturating_sub(l64).max(1) }),
                Found::Below { child, next } => {
                    upper = next.map_or(upper, |x| upper.min(x as u64));
                    depth -= 1;
                    self.node_find(i, child, depth, l)?
                }
            };
        }
    }

    /// Every extent of the inode in order, and every tree block. A block met twice, keys outside their
    /// parent's range or out of order are corrupt. More than `most` extents, or tree blocks past an eighth of that, are
    /// `TooBig` before memory is taken for them; `NoMemory` when there is none.
    pub(crate) fn ext_walk(&mut self, i: &Inode, most: usize) -> Result<(List<Ext>, List<u64>)> {
        let mut exts = List::new();
        let mut nodes = List::new();
        let mut seen = BTreeSet::new();
        let mut walk = self.ext_steps(i)?;
        while let Some(s) = self.ext_next(i, &mut walk)? {
            match s {
                Step::Node(b) => {
                    if !seen.insert(b) {
                        return Err(Error::Corrupt("extent block used twice"));
                    }
                    if nodes.len() >= most / 8 {
                        return Err(Error::TooBig);
                    }
                    nodes.push(b)?;
                }
                Step::Run(e) => {
                    if exts.len() >= most {
                        return Err(Error::TooBig);
                    }
                    exts.push(e)?;
                }
            }
        }
        Ok((exts, nodes))
    }

    /// Begins a walk through the extents of `i`, which holds one block of each level and no list of what it met: a tree that
    /// names one of its blocks many times is walked that many times, and the caller counts.
    pub(crate) fn ext_steps(&self, i: &Inode) -> Result<Steps> {
        let mut w = Steps { stack: Vec::new(), next: None, leaf: Vec::new(), at: 0, range: (0, 1 << 32), prev_end: 0 };
        if i.flags() & FL_EXTENTS == 0 {
            if i.size() == 0 || i.is_lnk() || !(i.is_reg() || i.is_dir()) {
                return Ok(w);
            }
            return Err(BLOCK_MAPPED);
        }
        w.enter(self.root(i)?, 0, 1 << 32)?;
        Ok(w)
    }

    /// The next step: a tree block before it is read, then what it holds.
    pub(crate) fn ext_next(&mut self, i: &Inode, w: &mut Steps) -> Result<Option<Step>> {
        loop {
            if let Some(e) = w.leaf.get(w.at) {
                w.at += 1;
                if (e.l as u64) < w.range.0.max(w.prev_end) || e.end() > w.range.1 {
                    return Err(Error::Corrupt("extent outside its index range"));
                }
                w.prev_end = e.end();
                self.may_have(i, e.p, e.len as u64)?;
                return Ok(Some(Step::Run(*e)));
            }
            if let Some((child, depth, lo, hi)) = w.next.take() {
                w.enter(self.node_read(i, child, depth)?, lo, hi)?;
                continue;
            }
            w.next = w.stack.pop();
            return Ok(w.next.map(|c| Step::Node(c.0)));
        }
    }

    /// Finds the leaf for `key`, lets `edit` change its extents, then splits and grows the tree as needed
    /// and writes what changed. `goal` is where new tree blocks are looked for.
    fn leaf_edit(&mut self, i: &mut Inode, key: u32, goal: u64, edit: impl FnOnce(&mut Vec<Ext>) -> Result<()>) -> Result<()> {
        let mut path: Vec<(Option<u64>, Node, usize)> = Vec::new();
        let root = self.root(i)?;
        path.push((None, root, 0));
        for _ in 0..MAX_DEPTH {
            let n = &path[path.len() - 1].1;
            if n.depth == 0 {
                break;
            }
            if n.idx.is_empty() {
                return Err(Error::Corrupt("empty extent index"));
            }
            let k = n.idx.partition_point(|x| x.0 <= key).saturating_sub(1);
            let child = n.idx[k].1;
            let d = n.depth - 1;
            let last = path.len() - 1;
            path[last].2 = k;
            let c = self.node_read(i, child, d)?;
            path.push((Some(child), c, 0));
        }
        if path[path.len() - 1].1.depth != 0 {
            return Err(Error::Corrupt("extent tree too deep"));
        }
        let leaf = path.len() - 1;
        edit(&mut path[leaf].1.ext)?;
        for w in path[leaf].1.ext.windows(2) {
            if w[0].end() > w[1].l as u64 {
                return Err(Error::Invalid);
            }
        }
        let cap = self.block_cap();
        let bs = self.sb.bs;
        let at_end = path[leaf].1.ext.last().is_some_and(|e| e.l <= key);
        let mut level = leaf;
        loop {
            let (loc, node, _) = path[level].clone();
            if level > 0 {
                if let Some(k) = node.first_key() {
                    let parent = &mut path[level - 1];
                    let ch = parent.2;
                    if k < parent.1.idx[ch].0 {
                        parent.1.idx[ch].0 = k;
                    }
                }
            }
            if node.count() <= node.max as usize {
                self.node_write(i, loc, &node)?;
            } else if level == 0 {
                // The root is full: its entries move down into a new block and the tree grows a level.
                if node.depth + 1 > MAX_DEPTH {
                    return Err(Error::TooBig);
                }
                let (nb, _) = self.alloc_blocks(goal, 1)?;
                i.add_blocks(1, bs);
                let mut child = node.clone();
                child.max = cap as u16;
                self.cache.zeroed(nb)?;
                self.node_write(i, Some(nb), &child)?;
                let first = child.first_key().unwrap_or(0);
                let newroot = Node { depth: node.depth + 1, max: ROOT_CAP as u16, ext: Vec::new(), idx: alloc::vec![(first, nb)] };
                self.node_write(i, None, &newroot)?;
            } else {
                let count = node.count();
                let at = if at_end && level == leaf { count - 1 } else { count / 2 };
                let mut left = node.clone();
                let mut right = Node { depth: node.depth, max: cap as u16, ext: Vec::new(), idx: Vec::new() };
                if node.depth == 0 {
                    right.ext = left.ext.split_off(at);
                } else {
                    right.idx = left.idx.split_off(at);
                }
                let (nb, _) = self.alloc_blocks(goal, 1)?;
                i.add_blocks(1, bs);
                self.cache.zeroed(nb)?;
                self.node_write(i, loc, &left)?;
                self.node_write(i, Some(nb), &right)?;
                let rk = right.first_key().unwrap_or(0);
                let parent = &mut path[level - 1];
                let pos = parent.2 + 1;
                parent.1.idx.insert(pos, (rk, nb));
            }
            if level == 0 {
                break;
            }
            level -= 1;
        }
        Ok(())
    }

    /// Maps logical `l..l+len` (a hole) to physical `p..`, joining the extent before when they touch.
    pub(crate) fn ext_insert(&mut self, i: &mut Inode, l: u32, len: u32, p: u64) -> Result<()> {
        let (mut l, mut p, mut left) = (l, p, len);
        while left > 0 {
            let n = left.min(MAX_LEN);
            let e = Ext { l, len: n, p, unwritten: false };
            self.leaf_edit(i, l, p, |v| {
                let pos = v.partition_point(|x| x.l < e.l);
                if pos > 0 {
                    let pr = &mut v[pos - 1];
                    if pr.end() > e.l as u64 {
                        return Err(Error::Invalid);
                    }
                    if !pr.unwritten && pr.end() == e.l as u64 && pr.p + pr.len as u64 == e.p && pr.len + e.len <= MAX_LEN {
                        pr.len += e.len;
                        return Ok(());
                    }
                }
                if let Some(nx) = v.get(pos) {
                    if e.end() > nx.l as u64 {
                        return Err(Error::Invalid);
                    }
                }
                v.insert(pos, e);
                Ok(())
            })?;
            l += n;
            p += n as u64;
            left -= n;
        }
        Ok(())
    }

    /// Marks `l..l+len`, which lies inside one unwritten extent, as written.
    pub(crate) fn ext_mark_written(&mut self, i: &mut Inode, l: u32, len: u32) -> Result<()> {
        self.leaf_edit(i, l, 0, |v| {
            let end = l as u64 + len as u64;
            let pos = v.iter().position(|x| x.l <= l && end <= x.end()).ok_or(Error::Invalid)?;
            let e = v[pos];
            if !e.unwritten {
                return Ok(());
            }
            let mut parts = Vec::new();
            if e.l < l {
                parts.push(Ext { l: e.l, len: l - e.l, p: e.p, unwritten: true });
            }
            parts.push(Ext { l, len, p: e.p + (l - e.l) as u64, unwritten: false });
            if end < e.end() {
                parts.push(Ext { l: end as u32, len: (e.end() - end) as u32, p: e.p + (end - e.l as u64), unwritten: true });
            }
            v.splice(pos..pos + 1, parts);
            Ok(())
        })
    }

    /// Drops every block from logical `keep` on, working in from the right end of the tree: data blocks
    /// and tree blocks left empty are freed (at commit) and the inode's block count lowered. The cost is
    /// the extents removed and the depth, not the size of the file; nothing is allocated, so a truncation
    /// works on a full disk.
    pub(crate) fn ext_truncate(&mut self, i: &mut Inode, keep: u32) -> Result<()> {
        self.ext_truncate_some(i, keep, usize::MAX).map(|_| ())
    }

    /// As [`Fs::ext_truncate`], but stops once `most` runs were freed: true when all is dropped. Stopped,
    /// the inode is whole and shorter at its end, for the caller to write and to go on with in another transaction.
    pub(crate) fn ext_truncate_some(&mut self, i: &mut Inode, keep: u32, most: usize) -> Result<bool> {
        if i.flags() & FL_EXTENTS == 0 {
            return may_drop(i).map(|()| true);
        }
        let before = self.pending_free.len();
        let bs = self.sb.bs;
        // Each round empties a leaf or ends; a tree has at most `blocks` leaves.
        let left = |fs: &Self| most.saturating_sub(fs.pending_free.len() - before);
        for _ in 0..=self.sb.blocks {
            let mut path: Vec<(Option<u64>, Node)> = Vec::new();
            path.push((None, self.root(i)?));
            for _ in 0..MAX_DEPTH {
                let n = &path[path.len() - 1].1;
                if n.depth == 0 {
                    break;
                }
                let Some(&(_, child)) = n.idx.last() else { break };
                let d = n.depth - 1;
                let c = self.node_read(i, child, d)?;
                path.push((Some(child), c));
            }
            let li = path.len() - 1;
            if path[li].1.depth != 0 {
                if path[li].1.idx.is_empty() && li == 0 {
                    // An index root with nothing under it: an empty leaf root.
                    root_bytes(i.i_block_mut(), &[]);
                    return Ok(true);
                }
                return Err(Error::Corrupt("extent tree too deep"));
            }
            let mut freed = 0u64;
            let mut done = false;
            {
                let leaf = &mut path[li].1.ext;
                let mut frees = Vec::new();
                loop {
                    let Some(e) = leaf.last_mut() else { break };
                    if e.end() <= keep as u64 {
                        done = true;
                        break;
                    }
                    if frees.len() >= left(self).max(1) {
                        break;
                    }
                    if e.l >= keep {
                        frees.push((e.p, e.len as u64));
                        leaf.pop();
                    } else {
                        let k = keep - e.l;
                        frees.push((e.p + k as u64, (e.len - k) as u64));
                        e.len = k;
                        done = true;
                        break;
                    }
                }
                if leaf.is_empty() && li == 0 {
                    done = true;
                }
                for (p, l) in frees {
                    self.free_blocks(p, l)?;
                    freed += l;
                }
            }
            i.sub_blocks(freed, bs);
            // Empty nodes below the root go, and their entries in the parents.
            let mut level = li;
            while level > 0 && path[level].1.count() == 0 {
                if let Some(b) = path[level].0 {
                    self.free_blocks(b, 1)?;
                    i.sub_blocks(1, bs);
                }
                path[level - 1].1.idx.pop();
                level -= 1;
            }
            if level == 0 && path[0].1.depth > 0 && path[0].1.idx.is_empty() {
                root_bytes(i.i_block_mut(), &[]);
                return Ok(true);
            }
            for (loc, n) in path[..=level].iter() {
                self.node_write(i, *loc, n)?;
            }
            if done || self.pending_free.len() - before >= most {
                return Ok(done);
            }
        }
        Err(Error::Corrupt("extent tree does not end"))
    }

    /// The depth of an inode's extent tree (0: the extents are in the inode).
    pub fn extent_depth(&mut self, ino: u32) -> Result<u16> {
        let i = self.live_inode(ino)?;
        Ok(self.root(&i)?.depth)
    }
}

/// Whether the blocks of `i` can be given back. A file from before extents has them in a map this crate does not read:
/// dropped, they would stay taken with no file to have them. Asked before its last name goes, open or not (review L33).
pub(crate) fn may_drop(i: &Inode) -> Result<()> {
    let maps = i.is_reg() || i.is_dir() || (i.is_lnk() && i.size() >= 60);
    if i.flags() & FL_EXTENTS == 0 && maps && i.i_block().iter().any(|&b| b != 0) {
        return Err(BLOCK_MAPPED);
    }
    Ok(())
}

/// What is said of a file from before extents.
pub(crate) const BLOCK_MAPPED: Error = Error::Unsupported("a block-mapped file (no extents)");

#[cfg(test)]
mod tests {
    use super::*;

    /// `find` says of every logical block what going through the list of entries one by one says.
    #[test]
    fn a_block_is_found_as_by_going_through_them_all() {
        let mut seed = 7u32;
        let mut below = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        let blocks = 1 << 40;
        for n in [0usize, 1, 2, 3, 4, 5, 17, 84, 340] {
            let mut b = alloc::vec![0u8; 12 + 12 * 340];
            let (mut ext, mut idx, mut at) = (Vec::new(), Vec::new(), below(3));
            for _ in 0..n {
                let len = 1 + below(4);
                ext.push(Ext { l: at, len, p: 1 + below(1 << 15) as u64 * 77, unwritten: below(2) == 0 });
                idx.push((at, 1 + below(1 << 15) as u64));
                at += len + below(3);
            }
            for depth in [0, 2] {
                encode(&Node { depth, max: 340, ext: ext.clone(), idx: idx.clone() }, &mut b);
                let (m, _, d) = head(&b, 340).unwrap();
                assert_eq!((m, d), (n, depth));
                entries(&b, n, depth, blocks, |_| (), |_, _| ()).unwrap();
                for l in (0..at + 5).chain([u32::MAX]) {
                    let next = ext.iter().map(|e| e.l).find(|&x| x > l);
                    let said = match find(&b, n, depth, blocks, l).unwrap() {
                        Found::Run(e) => (Some(e), None, None),
                        Found::Before(x) => (None, None, Some(x)),
                        Found::End => (None, None, None),
                        Found::Below { child, next } => (None, Some(child), next),
                    };
                    let run = ext.iter().copied().find(|e| e.l <= l && (l as u64) < e.end());
                    let child = idx.iter().rev().find(|x| x.0 <= l).map(|x| x.1);
                    let want = if depth == 0 { (run, None, if run.is_some() { None } else { next }) } else { (None, child, next) };
                    assert_eq!(said, want, "{n} entries, depth {depth}, block {l}");
                }
            }
        }
    }
}
