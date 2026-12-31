//! Extended attributes (the ext4 documentation, "Extended Attributes"): in the inode after its fields, and in the one block an
//! inode may have for them (shared by inodes with the same ones, which it counts). Both hold a table of entries growing up and
//! their values growing down from the end; a value in an inode of its own is not kept.
//!
//! Reading takes the entry it looks for and minds only that. Changing writes the whole table again, so all of it must make
//! sense first: values that overlap would grow as they are written apart.

use crate::bytes::{g16, g32, p16, p32};
use crate::device::BlockDevice;
use crate::fs::Fs;
use crate::inode::{I_EXTRA_ISIZE, I_GENERATION, I_LINKS, I_MODE, Inode, S_IFMT};
use crate::layout::{S_FEATURE_COMPAT, feat};
use crate::{Error, Result};
use alloc::vec::Vec;

const MAGIC: u32 = 0xEA02_0000;
/// Where a block's entries begin: after its header.
const HEADER: usize = 32;
/// Inodes one block is shared by at most, as Linux has it.
const SHARED_MAX: u32 = 1024;
/// Name indexes of the two ACLs (acl(5)); the rest of their names is empty.
pub const XATTR_ACL_ACCESS: u8 = 2;
pub const XATTR_ACL_DEFAULT: u8 = 3;

/// An attribute taken out of its table.
struct Attr {
    index: u8,
    name: Vec<u8>,
    value: Vec<u8>,
}

impl Attr {
    /// A block's entries are in this order: Linux stops looking at the first one past the one it wants.
    fn key(&self) -> (u8, usize, &[u8]) {
        (self.index, self.name.len(), &self.name)
    }
    fn is(&self, index: u8, name: &[u8]) -> bool {
        self.index == index && self.name == name
    }
    fn room(&self) -> usize {
        entry_len(self.name.len()) + self.value.len().next_multiple_of(4)
    }
}

fn entry_len(name: usize) -> usize {
    (16 + name).next_multiple_of(4)
}

/// `e_hash`. Kernels where a char has a sign took a name's bytes as signed ones.
fn entry_hash(name: &[u8], value: &[u8], signed: bool) -> u32 {
    let h = name.iter().fold(0u32, |h, &c| h.rotate_left(5) ^ if signed { c as i8 as u32 } else { c.into() });
    value.chunks(4).fold(h, |h, w| {
        let mut b = [0; 4];
        b[..w.len()].copy_from_slice(w);
        h.rotate_left(16) ^ u32::from_le_bytes(b)
    })
}

/// Finds (`index`, `name`) among the entries of `b` that begin at `first`; a value's place counts from the start of `b`.
fn find(b: &[u8], first: usize, index: u8, name: &[u8]) -> Result<Option<Vec<u8>>> {
    let bad = Error::Corrupt("extended attribute entry");
    let mut at = first;
    // Each entry moves on by 16 bytes at least, so the walk ends with the bytes.
    loop {
        let Some(end) = b.get(at..at + 4) else { return if at >= b.len() { Ok(None) } else { Err(bad) } };
        if end == [0; 4] {
            return Ok(None);
        }
        let e = b.get(at..at + 16).ok_or(bad)?;
        let len = e[0] as usize;
        let n = b.get(at + 16..at + 16 + len).ok_or(bad)?;
        if e[1] == index && n == name {
            if g32(e, 4) != 0 {
                return Err(Error::Unsupported("an extended attribute in an inode of its own"));
            }
            let (from, size) = (g16(e, 2) as usize, g32(e, 8) as usize);
            if size == 0 {
                return Ok(Some(Vec::new()));
            }
            let v = from.checked_add(size).and_then(|to| b.get(from..to)).ok_or(bad)?;
            return Ok(Some(v.to_vec()));
        }
        at += entry_len(len);
    }
}

/// Every entry of the table that begins at `first` in `b`, when all of it makes sense: the table ends, each value lies between
/// its end and the end of `b`, none on another, no name is there twice, each hash is right (0: none was kept).
fn parse(b: &[u8], first: usize) -> Result<Vec<Attr>> {
    let bad = Error::Corrupt("extended attribute table");
    let mut out: Vec<Attr> = Vec::new();
    // Of each value: where from, where to.
    let mut values: Vec<(usize, usize)> = Vec::new();
    let mut at = first;
    loop {
        if b.get(at..at + 4).ok_or(bad)? == [0; 4] {
            break;
        }
        let e = b.get(at..at + 16).ok_or(bad)?;
        let name = b.get(at + 16..at + 16 + e[0] as usize).ok_or(bad)?;
        if g32(e, 4) != 0 {
            return Err(Error::Unsupported("an extended attribute in an inode of its own"));
        }
        let (from, size) = (g16(e, 2) as usize, g32(e, 8) as usize);
        let value = if size == 0 {
            &[][..]
        } else {
            let to = from.checked_add(size).filter(|&to| to <= b.len()).ok_or(bad)?;
            values.push((from, to));
            &b[from..to]
        };
        // Copied when none overlaps: what is copied is then no more than `b`.
        out.push(Attr { index: e[1], name: name.to_vec(), value: Vec::new() });
        let hash = g32(e, 12);
        if hash != 0 && hash != entry_hash(name, value, false) && hash != entry_hash(name, value, true) {
            return Err(Error::Corrupt("extended attribute hash"));
        }
        at += entry_len(name.len());
    }
    let mut order = values.clone();
    phai_slots::sort_in_place(&mut order, |a, b| a < b);
    if order.first().is_some_and(|v| v.0 < at + 4) || order.windows(2).any(|w| w[0].1 > w[1].0) {
        return Err(bad);
    }
    let mut at = first;
    let mut values = values.iter();
    for a in &mut out {
        if g32(b, at + 8) != 0
            && let Some(&(from, to)) = values.next()
        {
            a.value = b[from..to].to_vec();
        }
        at += entry_len(a.name.len());
    }
    phai_slots::sort_in_place(&mut out, |a, b| a.key() < b.key());
    if out.windows(2).any(|w| w[0].key() == w[1].key()) {
        return Err(bad);
    }
    Ok(out)
}

fn fits(list: &[Attr], room: usize) -> bool {
    list.iter().map(Attr::room).sum::<usize>() + 4 <= room
}

/// Writes the table of `list` (which fits) into `b` from `first` on, all else there zero; gives the block's hash of it.
fn write(b: &mut [u8], first: usize, list: &[Attr]) -> u32 {
    b[first..].fill(0);
    let (mut at, mut end, mut all) = (first, b.len() & !3, Some(0u32));
    for a in list {
        end -= a.value.len().next_multiple_of(4);
        let hash = entry_hash(&a.name, &a.value, false);
        b[at] = a.name.len() as u8;
        b[at + 1] = a.index;
        p16(b, at + 2, if a.value.is_empty() { 0 } else { end as u16 });
        p32(b, at + 8, a.value.len() as u32);
        p32(b, at + 12, hash);
        b[at + 16..at + 16 + a.name.len()].copy_from_slice(&a.name);
        b[end..end + a.value.len()].copy_from_slice(&a.value);
        at += entry_len(a.name.len());
        // A block with an entry of hash 0 has none itself: it is shared with nobody.
        all = all.filter(|_| hash != 0).map(|h| h.rotate_left(16) ^ hash);
    }
    all.unwrap_or(0)
}

/// Where the table in the inode begins (its magic), when it has room for one.
fn body<B: AsRef<[u8]>>(i: &Inode<B>) -> Option<usize> {
    let raw = i.raw.as_ref();
    let extra = if raw.len() > 128 { g16(raw, I_EXTRA_ISIZE) as usize } else { 0 };
    let at = 128 + extra;
    (extra != 0 && extra % 4 == 0 && at + 8 <= raw.len()).then_some(at)
}

/// The bytes after the magic, from which its values' places count; None when there is no table.
fn body_table<B: AsRef<[u8]>>(i: &Inode<B>) -> Option<&[u8]> {
    let at = body(i)?;
    let raw = i.raw.as_ref();
    (g32(raw, at) == MAGIC).then(|| &raw[at + 4..])
}

impl<D: BlockDevice> Fs<D> {
    /// The value of the extended attribute `name` of name index `index`; None when the inode has none.
    pub fn xattr(&mut self, ino: u32, index: u8, name: &[u8]) -> Result<Option<Vec<u8>>> {
        let i = self.live_view(ino)?;
        if let Some(b) = body_table(&i)
            && let Some(v) = find(b, 0, index, name)?
        {
            return Ok(Some(v));
        }
        match i.file_acl() {
            0 => Ok(None),
            blk => find(&self.xattr_block(blk)?, HEADER, index, name),
        }
    }

    /// An inode's block of attributes, its header and checksum right.
    pub(crate) fn xattr_block(&mut self, blk: u64) -> Result<Vec<u8>> {
        self.check_blk(blk)?;
        let ours = self.meta.range(..=blk).next_back().is_some_and(|(&s, &l)| blk - s < l);
        if self.in_journal(blk) || ours {
            return Err(Error::Corrupt("extended attribute block among the file system's own"));
        }
        let (csum, seed) = (self.sb.meta_csum(), self.sb.seed);
        let mut b = self.meta(blk)?.to_vec();
        if g32(&b, 0) != MAGIC {
            return Err(Error::Corrupt("extended attribute block magic"));
        }
        if g32(&b, 4) == 0 || g32(&b, 8) != 1 {
            return Err(Error::Corrupt("extended attribute block header"));
        }
        if csum {
            let want = g32(&b, 0x10);
            seal(&mut b, blk, seed);
            if g32(&b, 0x10) != want {
                return Err(Error::Corrupt("extended attribute block checksum"));
            }
        }
        Ok(b)
    }

    /// `b` is what block `blk` holds from now on.
    pub(crate) fn xattr_block_set(&mut self, blk: u64, mut b: Vec<u8>) -> Result<()> {
        if self.sb.meta_csum() {
            seal(&mut b, blk, self.sb.seed);
        }
        self.cache.zeroed(blk)?.copy_from_slice(&b);
        Ok(())
    }

    /// One reference less on an extended attribute block; freed at the last.
    pub(crate) fn release_xattr_block(&mut self, blk: u64) -> Result<()> {
        let mut b = self.xattr_block(blk)?;
        let refs = g32(&b, 4);
        if refs == 1 {
            return self.free_blocks(blk, 1);
        }
        p32(&mut b, 4, refs - 1);
        self.xattr_block_set(blk, b)?;
        Ok(())
    }

    /// Sets attributes of `i` (index, name, value), or takes them away (None); whether any was there. The caller writes the
    /// inode. Each goes in the inode when it fits there and else in the block, moving no other. `like`: the block of an inode
    /// that may have the same ones (the directory a file is made in), or 0; `i` then takes a share in it.
    pub(crate) fn xattr_put(&mut self, i: &mut Inode, set: &[(u8, &[u8], Option<&[u8]>)], like: u64) -> Result<bool> {
        let mut inside = body_table(i).map_or(Ok(Vec::new()), |b| parse(b, 0))?;
        let mut outside = match i.file_acl() {
            0 => Vec::new(),
            blk => parse(&self.xattr_block(blk)?, HEADER)?,
        };
        let in_room = body(i).map_or(0, |at| i.raw.len() - at - 4);
        let (mut in_changed, mut out_changed, mut had, mut adds) = (false, false, false, false);
        for &(index, name, value) in set {
            let (n, m) = (inside.len(), outside.len());
            inside.retain(|a| !a.is(index, name));
            outside.retain(|a| !a.is(index, name));
            in_changed |= inside.len() != n;
            out_changed |= outside.len() != m;
            had |= inside.len() != n || outside.len() != m;
            let Some(v) = value else { continue };
            adds = true;
            let new = Attr { index, name: name.to_vec(), value: v.to_vec() };
            let (list, room, changed) = if fits(&inside, in_room.saturating_sub(new.room())) {
                (&mut inside, in_room, &mut in_changed)
            } else {
                (&mut outside, self.sb.bs as usize - HEADER, &mut out_changed)
            };
            let at = list.partition_point(|a| a.key() < new.key());
            list.insert(at, new);
            *changed = true;
            if !fits(list, room) {
                return Err(Error::NoSpace);
            }
        }
        if in_changed && let Some(at) = body(i) {
            p32(&mut i.raw, at, if inside.is_empty() { 0 } else { MAGIC });
            write(&mut i.raw[at + 4..], 0, &inside);
        }
        if out_changed {
            self.xattr_block_of(i, &outside, like)?;
        }
        if adds && self.sb.compat & feat::COMPAT_EXT_ATTR == 0 {
            // A disk made without: Linux and e2fsck look for attributes only where this is said.
            let compat = self.sb.compat | feat::COMPAT_EXT_ATTR;
            p32(self.sb_mut()?, S_FEATURE_COMPAT, compat);
        }
        Ok(had)
    }

    /// Makes `list` what the block of `i` holds: in it, or when others share it in another.
    fn xattr_block_of(&mut self, i: &mut Inode, list: &[Attr], like: u64) -> Result<()> {
        let (old, bs) = (i.file_acl(), self.sb.bs);
        if list.is_empty() {
            if old != 0 {
                self.release_xattr_block(old)?;
                i.sub_blocks(1, bs);
                i.set_file_acl(0);
            }
            return Ok(());
        }
        let mut b = alloc::vec![0u8; bs as usize];
        let hash = write(&mut b, HEADER, list);
        p32(&mut b, 0, MAGIC);
        p32(&mut b, 4, 1);
        p32(&mut b, 8, 1);
        p32(&mut b, 12, hash);
        if old != 0 && g32(&self.xattr_block(old)?, 4) == 1 {
            self.xattr_block_set(old, b)?;
            return Ok(());
        }
        let mut new = 0;
        if like != 0 && like != old && hash != 0 {
            let mut same = self.xattr_block(like)?;
            let refs = g32(&same, 4);
            if refs < SHARED_MAX && g32(&same, 12) == hash && same[HEADER..] == b[HEADER..] {
                p32(&mut same, 4, refs + 1);
                self.xattr_block_set(like, same)?;
                new = like;
            }
        }
        if new == 0 {
            let goal = self.gd((i.ino - 1) / self.sb.ipg)?.it;
            (new, _) = self.alloc_blocks(goal, 1)?;
            self.xattr_block_set(new, b)?;
        }
        match old {
            0 => i.add_blocks(1, bs),
            _ => self.release_xattr_block(old)?,
        }
        i.set_file_acl(new);
        Ok(())
    }

    /// For the checker: whether the attributes of `i` make sense, those of its block only when asked (`block`).
    pub(crate) fn xattrs_sound(&mut self, i: &Inode, block: bool) -> Result<()> {
        if let Some(b) = body_table(i) {
            parse(b, 0)?;
        }
        if i.file_acl() != 0 && block {
            let b = self.xattr_block(i.file_acl())?;
            let list = parse(&b, HEADER)?;
            // Linux gives up looking where a key is past the one it wants.
            let mut at = HEADER;
            for a in &list {
                let len = b[at] as usize;
                if (b[at + 1], len, &b[at + 16..at + 16 + len]) != a.key() {
                    return Err(Error::Corrupt("extended attributes out of order"));
                }
                at += entry_len(len);
            }
        }
        Ok(())
    }

    /// The generation of inode `ino`, or None when it is free, nameless with nobody in it, or no inode: what a number kept from
    /// before is asked, where [`Fs::stat`] of a free inode means a broken disk.
    pub fn generation(&mut self, ino: u32) -> Result<Option<u32>> {
        if ino == 0 || ino > self.sb.inodes || self.own_inode(ino) {
            return Ok(None);
        }
        // Asked before each thing a file's number is used for: from the bytes held, no copy of them.
        let raw = self.inode_raw(ino)?;
        let (mode, links, generation) = (g16(raw, I_MODE), g16(raw, I_LINKS), g32(raw, I_GENERATION));
        let free = mode & S_IFMT == 0 || (links == 0 && !self.open.contains_key(&ino));
        Ok((!free).then_some(generation))
    }
}

fn seal(b: &mut [u8], blk: u64, seed: u32) {
    p32(b, 0x10, 0);
    let c = crate::crc::crc32c(crate::crc::crc32c(seed, &blk.to_le_bytes()), b);
    p32(b, 0x10, c);
}
