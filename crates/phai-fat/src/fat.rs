//! The FAT (the specification's section 4): entries of 12, 16 or 28 bits, chains kept as runs of contiguous
//! clusters, free clusters found from a moving hint.

use alloc::vec::Vec;

use crate::{BlockDevice, CHAIN_CACHE, Error, FatType, Fs, Result, given};

/// What a FAT entry says comes after a cluster.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    Free,
    End,
    Bad,
    Link(u32),
    /// 1, or a cluster past the volume.
    Outside,
}

#[derive(Debug, Clone, Copy)]
struct Run {
    /// The index in the chain of its first cluster.
    at: u32,
    start: u32,
    len: u32,
}

/// Runs in a piece of a [`Chain`]: 16 KiB, and 18 KiB for the list of the pieces of the longest. The kernel's heap gives no
/// large piece when memory is short, and a list that cannot be told no would stop the kernel.
const PIECE: usize = 16384 / size_of::<Run>();

/// A chain as runs of contiguous clusters, in pieces: every one but the last is full, none is empty.
#[derive(Debug, Clone, Default)]
pub(crate) struct Chain {
    pieces: Vec<Vec<Run>>,
    pub len: u32,
}

impl Chain {
    /// Puts cluster `c` last; on an error ([`Error::NoMemory`]) nothing changed.
    pub fn push(&mut self, c: u32) -> Result<()> {
        if let Some(r) = self.pieces.last_mut().and_then(|p| p.last_mut()) {
            if r.start.checked_add(r.len) == Some(c) {
                r.len += 1;
                self.len += 1;
                return Ok(());
            }
        }
        if self.runs() >= CHAIN_RUNS {
            return Err(Error::NoMemory);
        }
        let run = Run { at: self.len, start: c, len: 1 };
        match self.pieces.last_mut().filter(|p| p.len() < PIECE) {
            Some(p) => {
                if p.len() == p.capacity() {
                    p.try_reserve_exact(p.len().min(PIECE - p.len())).map_err(|_| Error::NoMemory)?;
                }
                p.push(run);
            }
            None => {
                self.pieces.try_reserve(1).map_err(|_| Error::NoMemory)?;
                let mut p = Vec::new();
                p.try_reserve_exact(1).map_err(|_| Error::NoMemory)?;
                p.push(run);
                self.pieces.push(p);
            }
        }
        self.len += 1;
        Ok(())
    }

    /// The cluster at index `i` and how many contiguous clusters start there (itself included).
    pub fn run(&self, i: u32) -> Option<(u32, u32)> {
        if i >= self.len {
            return None;
        }
        let p = self.pieces.get(self.pieces.partition_point(|p| p.last().is_some_and(|r| r.at + r.len <= i)))?;
        let r = p.get(p.partition_point(|r| r.at + r.len <= i))?;
        let off = i - r.at;
        Some((r.start + off, r.len - off))
    }

    pub fn last(&self) -> Option<u32> {
        let r = self.pieces.last()?.last()?;
        Some(r.start + r.len - 1)
    }

    pub fn runs(&self) -> usize {
        self.pieces.last().map_or(0, |l| (self.pieces.len() - 1) * PIECE + l.len())
    }

    /// What it takes of the memory: every piece but the last whole, the lists, and its place among the chains kept.
    pub fn bytes(&self) -> usize {
        let last = self.pieces.last().map_or(0, |l| given(l.capacity() * size_of::<Run>()));
        self.pieces.len().saturating_sub(1) * 16384 + last + given(self.pieces.capacity() * size_of::<Vec<Run>>()) + 128
    }

    /// Keeps the first `need` clusters.
    fn cut(&mut self, need: u32) {
        while let Some(p) = self.pieces.last_mut() {
            p.truncate(p.partition_point(|r| r.at < need));
            if let Some(r) = p.last_mut() {
                r.len = r.len.min(need - r.at);
                break;
            }
            self.pieces.pop();
        }
        self.len = self.len.min(need);
    }
}

/// How many runs one chain may have, whatever memory there is: 12 MB. A file of 4 GiB in clusters of 4 KiB has no more, however
/// scattered.
const CHAIN_RUNS: usize = 1 << 20;
/// The most bytes all chains kept may take: that one, and what its lists take.
pub(crate) const CHAINS_MOST: usize = 13 << 20;

impl<D: BlockDevice> Fs<D> {
    /// FAT sector `key` (within one FAT), through the cache; a FAT that changed on the device between two
    /// reads makes the volume read-only at once, and nothing more is written.
    pub(crate) fn fat_slot(&mut self, key: u64) -> Result<&mut crate::cache::Slot> {
        if let Err(e) = self.fat.load(&mut self.dev, key) {
            if self.fat.changed {
                self.distrust("the FAT changed on the device between two reads");
            }
            return Err(e);
        }
        self.fat.get(key)
    }

    /// The unit and the index in it of byte `off` of the FAT (refused past the FAT's end).
    fn fat_at(&self, off: u64) -> Result<(u64, usize)> {
        if off >= u64::from(self.g.fat_sectors) * u64::from(self.g.bytes_per_sector) {
            return Err(Error::Corrupt("FAT entry past the end of the FAT"));
        }
        let unit = self.fat.unit();
        Ok((off / unit, (off % unit) as usize))
    }

    fn fat_byte(&mut self, off: u64) -> Result<u8> {
        let (key, i) = self.fat_at(off)?;
        let s = self.fat_slot(key)?;
        Ok(s.data[i])
    }

    fn fat_byte_set(&mut self, off: u64, v: u8) -> Result<()> {
        let (key, i) = self.fat_at(off)?;
        let s = self.fat_slot(key)?;
        s.data[i] = v;
        s.dirty = true;
        Ok(())
    }

    /// The FAT entry of cluster `c` (FAT32's top four bits dropped).
    pub(crate) fn fat_get(&mut self, c: u32) -> Result<u32> {
        let c64 = u64::from(c);
        match self.g.fat_type {
            FatType::Fat12 => {
                let off = c64 + c64 / 2;
                let w = u32::from(self.fat_byte(off)?) | u32::from(self.fat_byte(off + 1)?) << 8;
                Ok(if c & 1 == 1 { w >> 4 } else { w & 0xFFF })
            }
            FatType::Fat16 => {
                let off = c64 * 2;
                Ok(u32::from(self.fat_byte(off)?) | u32::from(self.fat_byte(off + 1)?) << 8)
            }
            FatType::Fat32 => {
                let off = c64 * 4;
                let (key, i) = self.fat_at(off + 3)?;
                let i = i - 3;
                let s = self.fat_slot(key)?;
                let d = &s.data;
                Ok(u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) & 0x0FFF_FFFF)
            }
        }
    }

    /// Set the FAT entry of cluster `c` (FAT32's top four bits kept), keeping the free count.
    pub(crate) fn fat_set(&mut self, c: u32, v: u32) -> Result<()> {
        let old = self.fat_get(c)?;
        let c64 = u64::from(c);
        match self.g.fat_type {
            FatType::Fat12 => {
                let off = c64 + c64 / 2;
                let lo = self.fat_byte(off)?;
                let hi = self.fat_byte(off + 1)?;
                let v = v & 0xFFF;
                let (lo, hi) = if c & 1 == 1 {
                    ((lo & 0x0F) | ((v << 4) as u8), (v >> 4) as u8)
                } else {
                    (v as u8, (hi & 0xF0) | ((v >> 8) as u8 & 0x0F))
                };
                self.fat_byte_set(off, lo)?;
                self.fat_byte_set(off + 1, hi)?;
            }
            FatType::Fat16 => {
                let off = c64 * 2;
                self.fat_byte_set(off, v as u8)?;
                self.fat_byte_set(off + 1, (v >> 8) as u8)?;
            }
            FatType::Fat32 => {
                let off = c64 * 4;
                let (key, i) = self.fat_at(off + 3)?;
                let i = i - 3;
                let s = self.fat_slot(key)?;
                let top = s.data[i + 3] & 0xF0;
                let b = (v & 0x0FFF_FFFF).to_le_bytes();
                s.data[i..i + 3].copy_from_slice(&b[..3]);
                s.data[i + 3] = top | b[3];
                s.dirty = true;
            }
        }
        if c >= 2 {
            if let Some(f) = self.free.as_mut() {
                if old == 0 && v != 0 {
                    *f = f.saturating_sub(1);
                } else if old != 0 && v == 0 {
                    *f += 1;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn next_of(&self, v: u32) -> Next {
        if v == 0 {
            Next::Free
        } else if v >= self.g.eoc() - 7 {
            Next::End
        } else if v == self.g.bad_mark() {
            Next::Bad
        } else if v >= 2 && v <= self.g.max_cluster() {
            Next::Link(v)
        } else {
            Next::Outside
        }
    }

    /// Take a free cluster, mark it the end of a chain, and forget any cached sector of it.
    pub(crate) fn alloc(&mut self) -> Result<u32> {
        if self.free == Some(0) {
            return Err(Error::NoSpace);
        }
        let max = self.g.max_cluster();
        let start = self.next_free.clamp(2, max);
        let mut c = start;
        loop {
            if self.fat_get(c)? == 0 {
                if self.is_owned(c) {
                    // The mount saw this cluster in use and nothing here freed it: the device changed it.
                    self.distrust("a cluster in use reads as free: the device changed the FAT");
                    return Err(Error::Corrupt("a cluster in use reads as free: the device changed the FAT"));
                }
                let eoc = self.g.eoc();
                self.fat_set(c, eoc)?;
                self.own(c, true);
                self.next_free = if c == max { 2 } else { c + 1 };
                let s = self.g.cluster_sector(c);
                self.meta.forget(s, s + u64::from(self.g.sectors_per_cluster));
                return Ok(c);
            }
            c = if c == max { 2 } else { c + 1 };
            if c == start {
                self.free = Some(0);
                return Err(Error::NoSpace);
            }
        }
    }

    /// Give back a cluster just taken by [`Fs::alloc`] and not linked anywhere (its bits cleared too, so it can
    /// be taken again).
    pub(crate) fn unalloc(&mut self, c: u32) -> Result<()> {
        self.fat_set(c, 0)?;
        self.own(c, false);
        self.clear_dir(c);
        Ok(())
    }

    /// Free the chain from `c` on, as far as it goes (a broken link ends it; never more steps than clusters).
    pub(crate) fn free_chain(&mut self, mut c: u32) -> Result<()> {
        let max = self.g.max_cluster();
        let mut steps = 0u32;
        self.drop_chain(c);
        while c >= 2 && c <= max && steps <= self.g.clusters {
            let v = self.fat_get(c)?;
            if v == 0 {
                break;
            }
            if !self.in_use.is_empty() && !self.is_owned(c) {
                // In use now, free when mounted and never taken here: the device changed the FAT.
                self.distrust("a free cluster reads as in use: the device changed the FAT");
                return Err(Error::Corrupt("a free cluster reads as in use: the device changed the FAT"));
            }
            self.fat_set(c, 0)?;
            self.own(c, false);
            self.clear_dir(c);
            let s = self.g.cluster_sector(c);
            self.meta.forget(s, s + u64::from(self.g.sectors_per_cluster));
            match self.next_of(v) {
                Next::Link(n) => c = n,
                _ => break,
            }
            steps += 1;
        }
        Ok(())
    }

    pub(crate) fn drop_chain(&mut self, first: u32) {
        if let Some(ch) = self.chains.remove(&first) {
            self.chain_bytes = self.chain_bytes.saturating_sub(ch.bytes());
        }
    }

    fn drop_chains(&mut self) {
        self.chains.clear();
        self.chain_bytes = 0;
    }

    /// Walk the chain from `first`, at most `min(limit, self.g.clusters)` clusters, without caching it.
    /// Uses Brent's cycle detector (O(1) extra memory) so a small loop on a huge file stops immediately.
    pub(crate) fn walk(&mut self, first: u32, limit: u32) -> Result<Chain> {
        if first < 2 || first > self.g.max_cluster() {
            return Err(Error::Corrupt("first cluster outside the volume"));
        }
        let hard_limit = limit.min(self.g.clusters);
        let mut ch = Chain::default();
        let mut c = first;
        // Brent's cycle detection state (O(1) memory).
        let mut power = 1u32;
        let mut lam = 1u32;
        let mut tortoise = first;
        loop {
            if ch.len >= hard_limit {
                return Err(Error::Corrupt("cluster chain longer than its file or directory"));
            }
            ch.push(c)?;
            // The ones kept go first; one that alone is more than its share is refused.
            if ch.len % 256 == 0 && ch.bytes() + self.chain_bytes > self.chains_most {
                self.drop_chains();
                if ch.bytes() > self.chains_most {
                    return Err(Error::NoMemory);
                }
            }
            let v = self.fat_get(c)?;
            match self.next_of(v) {
                Next::End => return Ok(ch),
                Next::Link(n) => {
                    if n == tortoise {
                        return Err(Error::Corrupt("cluster chain loops"));
                    }
                    if lam == power {
                        tortoise = n;
                        power = power.saturating_mul(2);
                        lam = 0;
                    }
                    lam += 1;
                    c = n;
                }
                Next::Free => return Err(Error::Corrupt("cluster chain runs into a free cluster")),
                Next::Bad => return Err(Error::Corrupt("cluster chain runs into a bad cluster")),
                Next::Outside => return Err(Error::Corrupt("cluster chain points outside the volume")),
            }
        }
    }

    /// The chain from `first` (at most `limit` clusters), from the cache or walked and cached.
    pub(crate) fn chain(&mut self, first: u32, limit: u32) -> Result<&mut Chain> {
        if !self.chains.contains_key(&first) {
            let ch = self.walk(first, limit)?;
            if self.chains.len() >= CHAIN_CACHE || self.chain_bytes + ch.bytes() > self.chains_most {
                self.drop_chains();
            }
            self.chain_bytes += ch.bytes();
            self.chains.insert(first, ch);
        }
        self.chains.get_mut(&first).ok_or(Error::Io)
    }

    /// Note that cluster `c` was added to the cached chain `first` (if it is cached). When it cannot be kept
    /// ([`Error::NoMemory`]) the chain is not cached any more.
    pub(crate) fn chain_push(&mut self, first: u32, c: u32) -> Result<()> {
        let Some(ch) = self.chains.get_mut(&first) else { return Ok(()) };
        let before = ch.bytes();
        let r = ch.push(c);
        let (now, alone) = (self.chain_bytes + ch.bytes() - before, ch.bytes() > self.chains_most);
        self.chain_bytes = now;
        if r.is_err() || alone {
            self.drop_chain(first);
            return r.and(Err(Error::NoMemory));
        }
        if now > self.chains_most {
            // The others go; this one is still wanted.
            let ch = self.chains.remove(&first);
            self.drop_chains();
            if let Some(ch) = ch {
                self.chain_bytes = ch.bytes();
                self.chains.insert(first, ch);
            }
        }
        Ok(())
    }

    /// Truncates cached chain `first` to `need` clusters.
    pub(crate) fn chain_cut(&mut self, first: u32, need: u32) {
        if let Some(ch) = self.chains.get_mut(&first) {
            let before = ch.bytes();
            ch.cut(need);
            self.chain_bytes = self.chain_bytes.saturating_sub(before.saturating_sub(ch.bytes()));
        }
    }
}
