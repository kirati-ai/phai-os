//! Metadata blocks in memory: the clean ones read from the disk (bounded, evicted in the order they came),
//! the dirty ones a transaction changed (kept until it commits), an undo record for the operation under
//! way (so a failed operation puts every block back), and an overlay of journal blocks replayed on a
//! read-only mount (read in place of the disk, never written): it names where each copy lies in the
//! log, so no copy's bytes are held for it.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::device::BlockDevice;
use crate::journal::LogCopy;
use crate::{Error, Result};

/// The most blocks one transaction changes: 16 MiB of 4 KiB blocks, whatever journal the disk brings (review L25) and whatever
/// memory the mount has.
pub(crate) const CHANGED_MOST: usize = 4096;
/// The fewest it may change: more than any one change of a name, an inode or a run of data takes.
pub(crate) const CHANGED_LEAST: usize = 48;
/// The fewest clean blocks kept beside them.
pub(crate) const CLEAN_LEAST: usize = 16;
/// What a held block takes beside its bytes: its place in two maps, in the undo record, and among the journal's homes.
pub(crate) const BLOCK_MORE: usize = 256;

/// The blocks held for a transaction that changes `most`: its commit changes bitmaps and descriptors too.
pub(crate) const fn pool_for(most: usize) -> usize {
    most + most / 4 + CLEAN_LEAST
}

struct Entry {
    data: Vec<u8>,
    dirty: bool,
    /// The inodes of these very bytes whose checksum was found right, a bit each; for a block of an extent tree, whose it was
    /// found right for (extent.rs `node_find`): none once the bytes may have changed.
    good: u64,
}

pub(crate) struct Cache {
    bs: usize,
    map: BTreeMap<u64, Entry>,
    /// The clean blocks by the order they came. A map, whose pieces are small, not a ring of up to 128 KiB (review L24).
    fifo: BTreeMap<u64, u64>,
    /// The next number in that order.
    turn: u64,
    clean: usize,
    cap: usize,
    /// The most blocks held in all, the undo record's copies among them.
    pool: usize,
    /// The most an operation may leave changed, those copies among them.
    pub most: usize,
    /// What was there before the operation: the bytes of a block changed before it, which are nowhere else; None for one
    /// that was not held or was clean, for it is on the disk.
    undo: Option<BTreeMap<u64, Option<Vec<u8>>>>,
    copies: usize,
    /// Something was changed since every block was clean. A change of a file's times alone takes it back ([`crate::Fs::write`]):
    /// fdatasync(2) need not write those.
    pub more: bool,
    pub overlay: BTreeMap<u64, LogCopy>,
}

impl Cache {
    pub fn new(bs: usize, cap: usize) -> Cache {
        Cache {
            bs,
            map: BTreeMap::new(),
            fifo: BTreeMap::new(),
            turn: 0,
            clean: 0,
            cap: cap.max(CLEAN_LEAST),
            pool: usize::MAX,
            most: CHANGED_MOST,
            undo: None,
            copies: 0,
            more: true,
            overlay: BTreeMap::new(),
        }
    }

    /// Holds `pool` blocks at the most from now on, of which `cap` clean and `most` changed by operations.
    pub fn limit(&mut self, pool: usize, cap: usize, most: usize) {
        (self.pool, self.cap, self.most) = (pool, cap.max(CLEAN_LEAST), most);
        self.evict();
    }

    fn load<D: BlockDevice>(&mut self, dev: &mut D, blk: u64) -> Result<()> {
        if self.map.contains_key(&blk) {
            return Ok(());
        }
        let mut data = alloc::vec![0u8; self.bs];
        if let Some(c) = self.overlay.get(&blk) {
            c.read(dev, &mut data)?;
        } else {
            let off = blk.checked_mul(self.bs as u64).ok_or(Error::Corrupt("block number"))?;
            dev.read_at(off, &mut data).map_err(|_| Error::Io)?;
        }
        // Room is made before the new block goes in, so the block asked for is always there after.
        self.clean += 1;
        self.evict();
        self.map.insert(blk, Entry { data, dirty: false, good: 0 });
        self.queue(blk);
        Ok(())
    }

    fn queue(&mut self, blk: u64) {
        self.fifo.insert(self.turn, blk);
        self.turn += 1;
    }

    /// Queues again every clean block there is, by number.
    fn queue_all(&mut self) {
        self.fifo.clear();
        for (&k, _) in self.map.iter().filter(|(_, e)| !e.dirty) {
            self.fifo.insert(self.turn, k);
            self.turn += 1;
        }
    }

    fn evict(&mut self) {
        // Each queued key is looked at once at most per call, so the loop ends.
        let mut budget = self.fifo.len();
        while (self.clean > self.cap || self.clean + self.dirty_held() > self.pool) && budget > 0 {
            budget -= 1;
            let Some((_, k)) = self.fifo.pop_first() else { break };
            if matches!(self.map.get(&k), Some(e) if !e.dirty) {
                self.map.remove(&k);
                self.clean -= 1;
            }
        }
        if self.fifo.len() > 2 * self.cap.min(self.pool) + 64 {
            self.queue_all();
        }
    }

    /// A block's bytes (read from the disk when not held).
    pub fn get<D: BlockDevice>(&mut self, dev: &mut D, blk: u64) -> Result<&[u8]> {
        self.load(dev, blk)?;
        Ok(&self.map.get(&blk).ok_or(Error::Io)?.data)
    }

    /// The same, with the marks of its inodes found right since these bytes came: what holds them may add to them.
    pub fn get_marked<D: BlockDevice>(&mut self, dev: &mut D, blk: u64) -> Result<(&[u8], &mut u64)> {
        self.load(dev, blk)?;
        let e = self.map.get_mut(&blk).ok_or(Error::Io)?;
        Ok((&e.data, &mut e.good))
    }

    fn note_undo(&mut self, blk: u64) {
        if let Some(u) = self.undo.as_mut() {
            if !u.contains_key(&blk) {
                let prev = self.map.get(&blk).filter(|e| e.dirty).map(|e| e.data.clone());
                self.copies += prev.is_some() as usize;
                u.insert(blk, prev);
            }
        }
    }

    /// Whether an operation is under way (`begin`), so that it may be undone.
    pub fn changing(&self) -> bool {
        self.undo.is_some()
    }

    /// Whether an operation may change `blk` too. Past the most, `NoSpace`: the operation is undone, and tried again in a
    /// transaction of its own. A commit is not an operation, and has its room.
    fn room(&self, blk: u64) -> Result<()> {
        let Some(u) = &self.undo else { return Ok(()) };
        let more = !u.contains_key(&blk) || !self.map.get(&blk).is_some_and(|e| e.dirty);
        if more && self.dirty_held() >= self.most { Err(Error::NoSpace) } else { Ok(()) }
    }

    /// The changed blocks and the copies of what they were.
    fn dirty_held(&self) -> usize {
        self.dirty_count() + self.copies
    }

    /// A block's bytes to change: it becomes dirty until the transaction commits.
    pub fn get_mut<D: BlockDevice>(&mut self, dev: &mut D, blk: u64) -> Result<&mut [u8]> {
        self.room(blk)?;
        self.load(dev, blk)?;
        self.note_undo(blk);
        let e = self.map.get_mut(&blk).ok_or(Error::Io)?;
        if !e.dirty {
            e.dirty = true;
            self.clean -= 1;
        }
        e.good = 0;
        self.more = true;
        Ok(&mut e.data)
    }

    /// A new block, all zeros, dirty (its old contents are never read).
    pub fn zeroed(&mut self, blk: u64) -> Result<&mut [u8]> {
        self.room(blk)?;
        self.note_undo(blk);
        self.more = true;
        let bs = self.bs;
        match self.map.get_mut(&blk) {
            Some(e) => {
                if !e.dirty {
                    e.dirty = true;
                    self.clean -= 1;
                }
                e.good = 0;
                e.data.fill(0);
            }
            None => {
                self.map.insert(blk, Entry { data: alloc::vec![0u8; bs], dirty: true, good: 0 });
                self.evict();
            }
        }
        Ok(&mut self.map.get_mut(&blk).ok_or(Error::Io)?.data)
    }

    /// Forgets a clean block (its place on the disk was written as file data). A dirty block is kept.
    pub fn forget(&mut self, blk: u64) {
        if matches!(self.map.get(&blk), Some(e) if !e.dirty) {
            self.note_undo(blk);
            self.map.remove(&blk);
            self.clean -= 1;
        }
    }

    /// Drops every block in `[start, start+len)`, dirty or not (they were freed in this transaction).
    pub fn discard_range(&mut self, start: u64, len: u64) {
        while let Some((&k, _)) = self.map.range(start..start.saturating_add(len)).next() {
            if let Some(e) = self.map.remove(&k) {
                if !e.dirty {
                    self.clean -= 1;
                }
            }
        }
    }

    pub fn dirty_count(&self) -> usize {
        self.map.len().saturating_sub(self.clean)
    }

    /// The dirty blocks, in block order. No list of them is made: a commit must not need one.
    pub fn dirty(&self) -> impl Iterator<Item = (u64, &[u8])> + Clone {
        self.map.iter().filter(|(_, e)| e.dirty).map(|(k, e)| (*k, e.data.as_slice()))
    }

    /// After a commit: every block is clean.
    pub fn mark_clean(&mut self) {
        self.more = false;
        for (k, e) in self.map.iter_mut() {
            if e.dirty {
                e.dirty = false;
                self.clean += 1;
                self.fifo.insert(self.turn, *k);
                self.turn += 1;
            }
        }
        self.evict();
    }

    /// Drops everything held (after an I/O failure the disk's state is unknown).
    pub fn clear(&mut self) {
        self.map.clear();
        self.fifo.clear();
        self.clean = 0;
        self.undo = None;
        self.copies = 0;
    }

    pub fn begin(&mut self) {
        self.undo = Some(BTreeMap::new());
    }
    pub fn end(&mut self) {
        self.undo = None;
        self.copies = 0;
        self.evict();
    }
    pub fn rollback(&mut self) {
        if let Some(u) = self.undo.take() {
            self.copies = 0;
            for (k, prev) in u {
                match prev {
                    Some(data) => {
                        self.map.insert(k, Entry { data, dirty: true, good: 0 });
                    }
                    None => {
                        self.map.remove(&k);
                    }
                }
            }
            self.clean = self.map.values().filter(|e| !e.dirty).count();
            self.queue_all();
        }
    }
}
