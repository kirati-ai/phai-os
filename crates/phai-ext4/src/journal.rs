//! The jbd2 journal (ext4 documentation, "Journal (jbd2)"), kept in an inode of the file system.
//!
//! Writing: a transaction is descriptor blocks (each naming the home blocks of the copies after it, with
//! a checksum-v3 tag per copy when the journal has checksums), the copies, revoke blocks (home blocks
//! freed since they were journaled, so a replay never writes an old copy over what reused them), a flush,
//! the commit block (with its checksum), a flush, then the blocks written home and flushed. The log
//! starts again at its first block when the next transaction would not fit: the superblock of the
//! journal is rewritten first (`s_start`, `s_sequence`), after everything before it was written home.
//!
//! Replay (at mount, when `s_start` is not 0): a scan from `s_start` for transactions whose commit block
//! is there and checks; for each home block the last copy whose tag checksum holds and that no revoke
//! record of its own transaction or a later one cancels. The scan streams: it keeps where each copy lies
//! in the log (never its bytes) and re-reads a transaction's revoke blocks at its commit (never a table
//! of the records), so what it holds is bounded by the log blocks it tracks, and that by a limit
//! (`MountOptions::replay_limit`). It goes at most once around the log; every block number and count is
//! checked. The mount then checks what the replay would leave (superblock, descriptors, layout, the
//! journal's own inode and blocks) before it writes any copy home.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use crate::bytes::*;
use crate::cache::Cache;
use crate::crc::crc32c;
use crate::device::BlockDevice;
use crate::extent::Ext;
use crate::fs::Time;
use crate::layout::Super;
use crate::pieces::List;
use crate::{Error, Result};

pub(crate) const MAGIC: u32 = 0xC03B_3998;
const DESCRIPTOR: u32 = 1;
const COMMIT: u32 = 2;
const SB_V1: u32 = 3;
const SB_V2: u32 = 4;
const REVOKE: u32 = 5;

const INCOMPAT_REVOKE: u32 = 0x1;
const INCOMPAT_64BIT: u32 = 0x2;
const INCOMPAT_ASYNC_COMMIT: u32 = 0x4;
const INCOMPAT_CSUM_V2: u32 = 0x8;
const INCOMPAT_CSUM_V3: u32 = 0x10;
const INCOMPAT_FAST_COMMIT: u32 = 0x20;

const FLAG_ESCAPE: u32 = 1;
const FLAG_SAME_UUID: u32 = 2;
const FLAG_LAST_TAG: u32 = 8;

const JS_BLOCKSIZE: usize = 0xC;
const JS_MAXLEN: usize = 0x10;
const JS_FIRST: usize = 0x14;
const JS_SEQUENCE: usize = 0x18;
const JS_START: usize = 0x1C;
const JS_ERRNO: usize = 0x20;
const JS_INCOMPAT: usize = 0x28;
const JS_UUID: usize = 0x30;
const JS_CHECKSUM_TYPE: usize = 0x50;
const JS_CHECKSUM: usize = 0xFC;

pub(crate) struct Journal {
    pub map: List<Ext>,
    bs: usize,
    maxlen: u32,
    first: u32,
    pub seq: u32,
    head: u32,
    csum: bool,
    is64: bool,
    seed: u32,
    uuid: [u8; 16],
    start: u32,
    incompat: u32,
    sb_raw: Vec<u8>,
    /// Home blocks journaled since the log last started again (a freed one needs a revoke record).
    pub journaled: BTreeSet<u64>,
    /// The most of them kept: the log starts again before there are more.
    pub homes_most: usize,
}

impl Journal {
    /// Reads the journal superblock from the journal inode's extents (`size` is the inode's size).
    pub fn load<D: BlockDevice>(dev: &mut D, sb: &Super, exts: List<Ext>, size: u64) -> Result<Journal> {
        let bs = sb.bs as usize;
        let mut j = Journal {
            map: exts,
            bs,
            maxlen: 0,
            first: 0,
            seq: 0,
            head: 0,
            csum: false,
            is64: false,
            seed: 0,
            uuid: [0; 16],
            start: 0,
            incompat: 0,
            sb_raw: alloc::vec![0u8; bs],
            journaled: BTreeSet::new(),
            homes_most: usize::MAX,
        };
        if j.map.iter().any(|e| e.unwritten) {
            return Err(Error::Corrupt("journal with unwritten blocks"));
        }
        let p = j.phys(0)?;
        let mut raw = alloc::vec![0u8; bs];
        dev.read_at(p * bs as u64, &mut raw).map_err(|_| Error::Io)?;
        if b32(&raw, 0) != MAGIC {
            return Err(Error::Corrupt("journal superblock magic"));
        }
        let ty = b32(&raw, 4);
        if ty != SB_V1 && ty != SB_V2 {
            return Err(Error::Corrupt("journal superblock type"));
        }
        if b32(&raw, JS_BLOCKSIZE) as usize != bs {
            return Err(Error::Corrupt("journal block size"));
        }
        j.maxlen = b32(&raw, JS_MAXLEN);
        j.first = b32(&raw, JS_FIRST);
        j.seq = b32(&raw, JS_SEQUENCE);
        j.start = b32(&raw, JS_START);
        let blocks_in_inode = size / bs as u64;
        if j.maxlen as u64 > blocks_in_inode || j.first == 0 || j.first as u64 + 8 > j.maxlen as u64 {
            return Err(Error::Corrupt("journal length"));
        }
        if j.start != 0 && (j.start < j.first || j.start >= j.maxlen) {
            return Err(Error::Corrupt("journal start"));
        }
        if ty == SB_V2 {
            j.incompat = b32(&raw, JS_INCOMPAT);
        }
        j.is64 = j.incompat & INCOMPAT_64BIT != 0;
        j.csum = j.incompat & (INCOMPAT_CSUM_V3 | INCOMPAT_CSUM_V2) != 0;
        j.uuid.copy_from_slice(&raw[JS_UUID..JS_UUID + 16]);
        if j.csum {
            if g8(&raw, JS_CHECKSUM_TYPE) != 4 {
                return Err(Error::Unsupported("a journal checksum other than crc32c"));
            }
            let mut c = raw[..1024].to_vec();
            pb32(&mut c, JS_CHECKSUM, 0);
            if crc32c(!0, &c) != b32(&raw, JS_CHECKSUM) {
                return Err(Error::Corrupt("journal superblock checksum"));
            }
            j.seed = crc32c(!0, &j.uuid);
        }
        if j.start != 0 && j.incompat & (INCOMPAT_CSUM_V2 | INCOMPAT_FAST_COMMIT) != 0 {
            return Err(Error::Unsupported("replaying a checksum-v2 or fast-commit journal"));
        }
        // Every log block must map to the file system.
        let mut covered = 0u64;
        for e in j.map.iter() {
            if e.l as u64 != covered {
                return Err(Error::Corrupt("journal with holes"));
            }
            covered = e.end();
        }
        if covered < j.maxlen as u64 {
            return Err(Error::Corrupt("journal shorter than it says"));
        }
        j.sb_raw = raw;
        j.head = j.first;
        Ok(j)
    }

    /// Why this journal cannot be written by this crate, if it cannot.
    pub fn writable_reason(&self) -> Option<&'static str> {
        if self.errors() {
            // Whoever wrote it last gave it up over an error, maybe before the super block could be marked.
            return Some("the journal is marked as having errors");
        }
        self.unwritable()
    }

    pub fn errors(&self) -> bool {
        b32(&self.sb_raw, JS_ERRNO) != 0
    }

    #[cfg(test)]
    pub fn give_up(&mut self) {
        pb32(&mut self.sb_raw, JS_ERRNO, -5i32 as u32);
    }

    /// Takes the mark off, on the disk when the log is closed ([`Journal::stop`]).
    pub fn clear_errors(&mut self) {
        pb32(&mut self.sb_raw, JS_ERRNO, 0);
    }

    /// As [`Journal::writable_reason`], the mark aside, which a repair clears.
    pub fn unwritable(&self) -> Option<&'static str> {
        if self.incompat & !(INCOMPAT_REVOKE | INCOMPAT_64BIT | INCOMPAT_ASYNC_COMMIT | INCOMPAT_CSUM_V3) != 0 {
            return Some("a journal feature this kernel does not write");
        }
        None
    }

    pub fn needs_recovery(&self) -> bool {
        self.start != 0
    }

    /// How many log blocks a transaction may use.
    pub fn capacity(&self) -> usize {
        (self.maxlen - self.first) as usize
    }

    pub(crate) fn phys(&self, l: u32) -> Result<u64> {
        let k = self.map.partition_point(|e| e.end() <= l as u64);
        match self.map.get(k) {
            Some(e) if e.l <= l && (l as u64) < e.end() => Ok(e.p + (l - e.l) as u64),
            _ => Err(Error::Corrupt("journal block not mapped")),
        }
    }

    fn tag_size(&self) -> usize {
        if self.incompat & INCOMPAT_CSUM_V3 != 0 {
            16
        } else if self.is64 {
            12
        } else {
            8
        }
    }

    fn tail(&self) -> usize {
        if self.csum { 4 } else { 0 }
    }

    fn write_sb<D: BlockDevice>(&mut self, dev: &mut D) -> Result<()> {
        if self.csum {
            pb32(&mut self.sb_raw, JS_CHECKSUM, 0);
            let c = crc32c(!0, &self.sb_raw[..1024]);
            pb32(&mut self.sb_raw, JS_CHECKSUM, c);
        }
        let p = self.phys(0)?;
        dev.write_at(p * self.bs as u64, &self.sb_raw).map_err(|_| Error::Io)?;
        dev.flush().map_err(|_| Error::Io)
    }

    /// After a replay was written home: the journal is empty, its next transaction `next`.
    pub fn set_clean<D: BlockDevice>(&mut self, dev: &mut D, next: u32) -> Result<()> {
        self.seq = next;
        self.start = 0;
        pb32(&mut self.sb_raw, JS_SEQUENCE, next);
        pb32(&mut self.sb_raw, JS_START, 0);
        self.write_sb(dev)
    }

    /// Opens the log at its first block (a read-write mount, or the log starting again). What it held is written home, and is on
    /// the medium before the log is let go: a commit does not wait for that.
    pub fn start<D: BlockDevice>(&mut self, dev: &mut D) -> Result<()> {
        dev.flush().map_err(|_| Error::Io)?;
        self.head = self.first;
        self.start = self.first;
        self.journaled.clear();
        pb32(&mut self.sb_raw, JS_SEQUENCE, self.seq);
        pb32(&mut self.sb_raw, JS_START, self.first);
        self.write_sb(dev)
    }

    /// Closes the log: nothing in it needs replaying (everything was written home).
    pub fn stop<D: BlockDevice>(&mut self, dev: &mut D) -> Result<()> {
        dev.flush().map_err(|_| Error::Io)?;
        self.start = 0;
        pb32(&mut self.sb_raw, JS_SEQUENCE, self.seq);
        pb32(&mut self.sb_raw, JS_START, 0);
        self.write_sb(dev)
    }

    fn header(&self, b: &mut [u8], ty: u32) {
        pb32(b, 0, MAGIC);
        pb32(b, 4, ty);
        pb32(b, 8, self.seq);
    }

    fn seal(&self, b: &mut [u8]) {
        if self.csum {
            let n = b.len() - 4;
            pb32(b, n, 0);
            let c = crc32c(self.seed, b);
            pb32(b, n, c);
        }
    }

    /// The journaled blocks among those freed: each needs a revoke record.
    fn revoked<'a>(&'a self, frees: &'a List<(u64, u64)>) -> impl Iterator<Item = u64> + 'a {
        frees.iter().flat_map(move |&(s, l)| self.journaled.range(s..s + l).copied())
    }

    /// How many log blocks a transaction of `copies` blocks and `revokes` revoked ones takes.
    pub fn takes(&self, copies: usize, revokes: usize) -> usize {
        let space = self.bs - 12 - self.tail();
        let rsz = if self.is64 { 8 } else { 4 };
        let per_revoke = (self.bs - 16 - self.tail()) / rsz;
        copies.div_ceil((space - 16) / self.tag_size()) + copies + revokes.div_ceil(per_revoke) + 1
    }

    /// Writes one transaction holding `cache`'s dirty blocks and the revokes of what `frees` names, then writes the blocks
    /// home. It holds two blocks in memory and no list, so nothing here is large enough to be refused.
    pub fn commit<D: BlockDevice>(&mut self, dev: &mut D, cache: &Cache, frees: &List<(u64, u64)>, now: Time) -> Result<()> {
        let bs = self.bs;
        let ts = self.tag_size();
        let space = bs - 12 - self.tail();
        // Copies a descriptor names: its first tag carries the 16-byte UUID.
        let per = (space - 16) / ts;
        let count = cache.dirty().count();
        let rsz = if self.is64 { 8 } else { 4 };
        let per_revoke = (bs - 16 - self.tail()) / rsz;
        let total = self.takes(count, self.revoked(frees).count());
        if total > self.capacity() {
            return Err(Error::TooBig);
        }
        if self.head as usize + total > self.maxlen as usize || self.journaled.len() + count > self.homes_most {
            self.start(dev)?;
        }
        let wr = |j: &Journal, dev: &mut D, l: u32, data: &[u8]| -> Result<()> {
            let p = j.phys(l)?;
            dev.write_at(p * bs as u64, data).map_err(|_| Error::Io)
        };
        let mut l = self.head;
        let mut left = cache.dirty();
        let mut d = alloc::vec![0u8; bs];
        let mut copy = alloc::vec![0u8; bs];
        for first in (0..count).step_by(per) {
            let n = per.min(count - first);
            d.fill(0);
            self.header(&mut d, DESCRIPTOR);
            let mut o = 12;
            for (k, (home, data)) in left.clone().take(n).enumerate() {
                copy.copy_from_slice(data);
                let mut flags = 0;
                if b32(&copy, 0) == MAGIC {
                    pb32(&mut copy, 0, 0);
                    flags |= FLAG_ESCAPE;
                }
                if k != 0 {
                    flags |= FLAG_SAME_UUID;
                }
                if k + 1 == n {
                    flags |= FLAG_LAST_TAG;
                }
                if ts == 16 {
                    pb32(&mut d, o, home as u32);
                    pb32(&mut d, o + 4, flags);
                    pb32(&mut d, o + 8, (home >> 32) as u32);
                    let c = crc32c(crc32c(self.seed, &self.seq.to_be_bytes()), &copy);
                    pb32(&mut d, o + 12, c);
                } else {
                    pb32(&mut d, o, home as u32);
                    p8(&mut d, o + 6, (flags >> 8) as u8);
                    p8(&mut d, o + 7, flags as u8);
                    if ts == 12 {
                        pb32(&mut d, o + 8, (home >> 32) as u32);
                    }
                }
                o += ts;
                if k == 0 {
                    d[o..o + 16].copy_from_slice(&self.uuid);
                    o += 16;
                }
            }
            self.seal(&mut d);
            wr(self, dev, l, &d)?;
            l += 1;
            for (_, data) in left.by_ref().take(n) {
                if b32(data, 0) == MAGIC {
                    copy.copy_from_slice(data);
                    pb32(&mut copy, 0, 0);
                    wr(self, dev, l, &copy)?;
                } else {
                    wr(self, dev, l, data)?;
                }
                l += 1;
            }
        }
        // None when the log has just started again: what it held before is home, and is never replayed.
        {
            let mut revoked = self.revoked(frees).peekable();
            while revoked.peek().is_some() {
                d.fill(0);
                self.header(&mut d, REVOKE);
                let mut o = 16;
                for r in revoked.by_ref().take(per_revoke) {
                    if self.is64 {
                        pb64(&mut d, o, r);
                    } else {
                        pb32(&mut d, o, r as u32);
                    }
                    o += rsz;
                }
                pb32(&mut d, 12, o as u32);
                self.seal(&mut d);
                wr(self, dev, l, &d)?;
                l += 1;
            }
        }
        dev.flush().map_err(|_| Error::Io)?;
        let mut c = alloc::vec![0u8; bs];
        self.header(&mut c, COMMIT);
        pb64(&mut c, 0x30, now.sec as u64);
        pb32(&mut c, 0x38, now.nsec);
        if self.csum {
            let v = crc32c(self.seed, &c);
            pb32(&mut c, 0x10, v);
        }
        wr(self, dev, l, &c)?;
        l += 1;
        dev.flush().map_err(|_| Error::Io)?;
        for (home, data) in cache.dirty() {
            dev.write_at(home * bs as u64, data).map_err(|_| Error::Io)?;
            self.journaled.insert(home);
        }
        for &(s, l) in frees.iter() {
            while let Some(&b) = self.journaled.range(s..s + l).next() {
                self.journaled.remove(&b);
            }
        }
        // Not flushed here: until the log starts again a replay puts them home (`start`, `stop`).
        self.head = l;
        self.seq = self.seq.wrapping_add(1);
        Ok(())
    }
}

/// A copy found by the replay: where it lies on the device (a block number), and whether its first
/// four bytes were escaped (they are the journal's magic).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LogCopy {
    pub phys: u64,
    pub escaped: bool,
    /// SHA-256 of the log block's bytes when the replay first read (and checked) it. Not a crc: a block
    /// ending in its own crc32c (a superblock, any block with a checksum tail) has the same crc32c
    /// whatever its contents, so a device could swap one valid block for another under it.
    pub digest: [u8; 32],
}

impl LogCopy {
    /// Reads the copy (its escape put back) into `buf`, refusing bytes other than those first read.
    pub fn read<D: BlockDevice>(&self, dev: &mut D, buf: &mut [u8]) -> Result<()> {
        let off = self.phys.checked_mul(buf.len() as u64).ok_or(Error::Corrupt("block number"))?;
        dev.read_at(off, buf).map_err(|_| Error::Io)?;
        if phai_crypto::Sha256::digest(buf) != self.digest {
            return Err(Error::Corrupt("journal block changed between reads"));
        }
        if self.escaped {
            pb32(buf, 0, MAGIC);
        }
        Ok(())
    }
}

/// What a replay found: for each home block, the copy to put there; the next transaction number; and whether every copy
/// of a committed transaction was as its tag says.
/// Nothing of the copies is held in memory: they are read from the log when they are needed.
pub(crate) type Replay = (BTreeMap<u64, LogCopy>, u32, bool);

/// What each of them takes: its place in a map whose pieces are half full, with its SHA-256.
pub(crate) const REPLAY_BYTES: usize = 224;
/// The most log blocks a replay keeps track of when [`crate::MountOptions::replay_limit`] is not set
/// otherwise and the memory is enough for them: 4 GiB of 4 KiB copies, far beyond a journal mke2fs makes.
pub const DEFAULT_REPLAY_LIMIT: usize = 1 << 20;

/// RFC-1982-style wrap-around comparison for JBD2 transaction IDs.
fn tid_geq(a: u32, b: u32) -> bool {
    a.wrapping_sub(b) < 0x8000_0000
}

/// Reads one log block's bytes (`l` is its place in the log).
fn read_log<D: BlockDevice>(dev: &mut D, j: &Journal, l: u32, buf: &mut [u8]) -> Result<()> {
    let p = j.phys(l)?;
    dev.read_at(p * j.bs as u64, buf).map_err(|_| Error::Io)
}

/// The block numbers a revoke block names (its count checked).
fn revoke_records(j: &Journal, buf: &[u8], mut each: impl FnMut(u64)) -> Result<()> {
    let rsz = if j.is64 { 8 } else { 4 };
    let count = b32(buf, 12) as usize;
    if count < 16 || count > j.bs - j.tail() {
        return Err(Error::Corrupt("journal revoke count"));
    }
    let mut o = 16;
    while o + rsz <= count {
        each(if j.is64 { b64(buf, o) } else { b32(buf, o) as u64 });
        o += rsz;
    }
    Ok(())
}

/// Scans the journal from `s_start` and finds, for each home block, its last committed copy that is
/// not revoked and whose tag checksum holds; and the next transaction number.
///
/// It streams: a transaction's tags (log block, home) and the places of its revoke blocks are kept
/// until its commit block is read, then its copies are read once (checksums) and its revoke blocks
/// again (records applied to what is kept). So memory grows with the log blocks tracked, never with
/// the revoke records (a log of revokes holds 1020 per 4 KiB block) nor with the copies' bytes; and
/// `limit` caps the log blocks tracked: a journal needing more is refused, it does not take the heap.
pub(crate) fn replay<D: BlockDevice>(dev: &mut D, j: &Journal, sb: &Super, limit: usize) -> Result<Replay> {
    let bs = j.bs;
    let ts = j.tag_size();
    // home -> (copy, its transaction)
    let mut index: BTreeMap<u64, (LogCopy, u32)> = BTreeMap::new();
    let mut l = j.start;
    let mut seq = j.seq;
    let mut steps = 0u32;
    let mut whole = true;
    let span = j.maxlen - j.first;
    let mut buf = alloc::vec![0u8; bs];
    let mut copy = alloc::vec![0u8; bs];
    let next = |l: u32| if l + 1 >= j.maxlen { j.first } else { l + 1 };
    // The transaction being read: (log block of the copy, home, escaped, tag checksum), and the log
    // blocks holding its revoke records.
    let mut tags: List<(u32, u64, bool, Option<u32>)> = List::new();
    let mut revs: List<(u32, [u8; 32])> = List::new();
    let over = |index: &BTreeMap<u64, (LogCopy, u32)>, tags: &List<(u32, u64, bool, Option<u32>)>, revs: &List<(u32, [u8; 32])>| {
        index.len().saturating_add(tags.len()).saturating_add(revs.len()) >= limit
    };
    let csum_ok = |b: &[u8]| -> bool {
        if !j.csum {
            return true;
        }
        let n = b.len() - 4;
        let mut c = b.to_vec();
        pb32(&mut c, n, 0);
        crc32c(j.seed, &c) == b32(b, n)
    };
    'scan: while steps < span {
        read_log(dev, j, l, &mut buf)?;
        if b32(&buf, 0) != MAGIC || b32(&buf, 8) != seq {
            break;
        }
        match b32(&buf, 4) {
            DESCRIPTOR => {
                if !csum_ok(&buf) {
                    break;
                }
                let end = bs - j.tail();
                let mut o = 12;
                let mut dl = l;
                loop {
                    if o + ts > end {
                        break;
                    }
                    let home_lo = b32(&buf, o) as u64;
                    let (flags, home_hi, tcs) = if ts == 16 {
                        (b32(&buf, o + 4), b32(&buf, o + 8) as u64, Some(b32(&buf, o + 12)))
                    } else {
                        let f = (g8(&buf, o + 6) as u32) << 8 | g8(&buf, o + 7) as u32;
                        (f, if ts == 12 { b32(&buf, o + 8) as u64 } else { 0 }, None)
                    };
                    let home = home_lo | if j.is64 { home_hi << 32 } else { 0 };
                    o += ts;
                    if flags & FLAG_SAME_UUID == 0 {
                        o += 16;
                    }
                    if o > end {
                        return Err(Error::Corrupt("journal descriptor tag truncated"));
                    }
                    dl = next(dl);
                    steps += 1;
                    if steps >= span {
                        break 'scan;
                    }
                    if home >= sb.blocks {
                        return Err(Error::Corrupt("journal names a block outside the file system"));
                    }
                    if over(&index, &tags, &revs) {
                        return Err(Error::ReplayLimit);
                    }
                    tags.push((dl, home, flags & FLAG_ESCAPE != 0, tcs))?;
                    if flags & FLAG_LAST_TAG != 0 {
                        break;
                    }
                }
                l = dl;
            }
            REVOKE => {
                if !csum_ok(&buf) {
                    break;
                }
                revoke_records(j, &buf, |_| {})?;
                if over(&index, &tags, &revs) {
                    return Err(Error::ReplayLimit);
                }
                revs.push((l, phai_crypto::Sha256::digest(&buf)))?;
            }
            COMMIT => {
                if j.csum {
                    let mut c = buf.clone();
                    pb32(&mut c, 0x10, 0);
                    if crc32c(j.seed, &c) != b32(&buf, 0x10) {
                        break;
                    }
                }
                // The transaction is whole: its copies (checksums read now), then its revokes, which
                // also cancel its own copies and every earlier one of the same home.
                for &(dl, home, escaped, tcs) in tags.iter() {
                    // The first read of the copy: its checksum, and the digest every later read must match.
                    read_log(dev, j, dl, &mut copy)?;
                    if let Some(c) = tcs {
                        if crc32c(crc32c(j.seed, &seq.to_be_bytes()), &copy) != c {
                            whole = false;
                            continue;
                        }
                    }
                    let digest = phai_crypto::Sha256::digest(&copy);
                    index.insert(home, (LogCopy { phys: j.phys(dl)?, escaped, digest }, seq));
                }
                tags.clear();
                for &(rl, digest) in revs.iter() {
                    read_log(dev, j, rl, &mut buf)?;
                    if phai_crypto::Sha256::digest(&buf) != digest {
                        return Err(Error::Corrupt("journal block changed between reads"));
                    }
                    revoke_records(j, &buf, |r| {
                        if index.get(&r).is_some_and(|&(_, s)| tid_geq(seq, s)) {
                            index.remove(&r);
                        }
                    })?;
                }
                revs.clear();
                seq = seq.wrapping_add(1);
            }
            _ => break,
        }
        l = next(l);
        steps += 1;
    }
    // One at a time: a map collected makes a list of all of them first (review L24).
    let mut out = BTreeMap::new();
    while let Some((h, (c, _))) = index.pop_first() {
        out.insert(h, c);
    }
    // Never let a replayed journal block overwrite the primary superblock with garbage.
    if let Some(c) = out.get(&(sb.first_data as u64)) {
        c.read(dev, &mut copy)?;
        let sb_off = if sb.bs == 1024 { 0 } else { 1024 };
        if copy.len() >= sb_off + 0x3A && g16(&copy, sb_off + 0x38) != 0xEF53 {
            return Err(Error::Corrupt("journal would corrupt superblock"));
        }
    }
    Ok((out, seq, whole))
}
