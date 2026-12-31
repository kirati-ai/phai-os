//! The block cache: a bounded number of blocks in memory, written back later, in the order barriers give.
//!
//! # How it holds blocks
//!
//! Every cached block has a **slot**, its bytes in a box of their own (never one buffer that grows: a kernel's heap has
//! no run of memory that long), at most the capacity it was given. A slot is free, clean or dirty. A free one holds no
//! memory: [`Cache::shrink`] gives clean blocks' memory back when the machine runs short, and a cache that cannot get
//! memory for one more block takes the least recently used one's, as at its capacity.
//!
//! - **Clean** slots are on a doubly linked list by index, least recently used first: eviction takes the
//!   head (O(1)), a hit moves the slot to the tail (O(1)). Finding a block is a `BTreeMap` from block number to
//!   slot (O(log n)); nothing walks all the blocks except a flush, which writes each dirty block once.
//! - **Dirty** slots are never evicted. Each belongs to an **epoch**: the epoch that was current when it was
//!   last written. [`Cache::barrier`] closes the current epoch when it holds anything. Dirty slots are on a list of their
//!   own in the order of their epochs, so an epoch takes no memory. Epochs are written back oldest first, each whole, in block order with neighbouring blocks in one device write; before the first
//!   write of a later epoch the device is flushed, so no block of epoch `e + 1` can reach the medium before
//!   every block of epoch `e` is on it. The flush is put off until it is needed (a run of writes in one epoch
//!   costs one flush at the end, not one per write-back).
//! - A block dirty in an **older** epoch that is written again: its older contents belong to an epoch that a
//!   later epoch may depend on (a journal's block rewritten after its commit), so the epochs up to its own are
//!   written back first and flushed, then the new contents join the current epoch. Nothing is reordered, nothing
//!   lost: if that flush fails, the older contents (still in the slot) go back to their own epoch and the write is
//!   refused.
//! - A failed `dev.flush()` trusts nothing written since the last good one: those blocks go back to the front of
//!   the queue, in their epochs, and are written again.
//!
//! # A block the disk will not take
//!
//! - **It keeps no other from the disk.** A run of neighbours that fails (`Io`) is written again block by block, the epoch's
//!   other blocks go on, and the error is given at the end. An error of the whole device (`Timeout`, `Device`) stops at once.
//! - **It is not held for ever.** Until it is written, no later epoch may be: a journal's commit would be on the disk without
//!   what it commits. A passing fault is over in a try or two, but a bad place on a disk never is, and would keep
//!   every later write off the disk and in memory. So after [`TRIES`] write-backs it is **given up**: it leaves the
//!   cache, what is read there is what the disk has, and the later epochs go on. The write-back that gives it up fails too,
//!   and [`Stats::lost`] counts it. One given up while room was made for another is told by the next [`Cache::flush`]: `Io`,
//!   once, though all that flush wrote went well. Whoever needs an order must therefore stop at the first flush that fails,
//!   as a journal does (its commit block is not written after a failed flush). An order kept by [`Cache::barrier`] alone does
//!   not outlive a lost block: the later epochs are written in that same failing flush.
//! - The answer is one for the whole cache, and whoever flushes first takes it. With several who flush (a write-back task and a
//!   file system), each asks with a mark of its own ([`crate::Faults`]), never by `flush`'s answer alone.
//! - A block the disk took each time but whose flush failed [`TRIES`] times over is given up the same way, but stays, clean:
//!   the disk's last word on it was that it has it.
//! - A failure met while making room for another block is counted ([`Stats::write_errors`]) and refuses that block only when
//!   no room could be made: the caller watches the two counts, not only what `flush` answers.
//!
//! # Memory
//!
//! Nothing here asks for memory in a way that cannot fail, but the small nodes of the map, for which a page is asked first
//! ([`Error::NoRoom`] when there is none; another processor may take it between the two). The tables of slots grow only when they
//! can (else a block in use is given up for the new one), and with them what a write-back needs, so a write-back asks for
//! nothing but the buffer that joins neighbours: [`RUN_BYTES`] at most, less when there is less, and none for a block alone.
//!
//! When every slot is dirty and a new block needs one, the oldest epoch is written back to make clean slots.
//!
//! # Read-ahead
//!
//! A miss reads the block and up to `window - 1` blocks after it in one device read, or as many as the caller's read goes on for
//! ([`Cache::read_bytes`]) when that is more (never past the disk's end, never a block already cached, never more than half the
//! capacity). The window doubles while misses follow
//! each other (each one where the last read-ahead ended), up to its maximum, and falls back to its minimum on a
//! jump. The asked block is put in last, so its own read-ahead can never evict it.
//! Once the window is at its maximum, the device is told of the run after it too ([`BlockDevice::read_soon`]): it is on its
//! way while the caller works on this one, in the device's own memory, and takes none of the cache's room.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::{BlockDevice, Error};

const NIL: u32 = u32::MAX;
/// The most bytes one device read or write joins (a block larger than this goes alone).
pub const RUN_BYTES: usize = 1 << 20;
/// The runs of neighbours given to the device together.
const AT_ONCE: usize = 16;
/// Write-backs a block may fail before it is given up.
pub const TRIES: u8 = 4;
/// What the map may ask for at one insert: a new node on each of its few levels.
const MAP_ROOM: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Free,
    Clean,
    Dirty(u64),
}

#[derive(Debug, Clone)]
struct Slot {
    lba: u64,
    state: State,
    prev: u32,
    next: u32,
    /// Write-backs that failed since it was last on the disk.
    tries: u8,
    /// Written back and waiting for `dev.flush()` (its entry is in `unflushed_slots`): O(1) for `mark_dirty`.
    unflushed: bool,
}

/// Memory for one block, zeroed; `None` when there is none.
fn block_of(bs: usize) -> Option<Box<[u8]>> {
    let mut v = Vec::new();
    v.try_reserve_exact(bs).ok()?;
    v.resize(bs, 0);
    Some(v.into_boxed_slice())
}

/// Memory holding `data`; `None` when there is none.
fn copy_of(data: &[u8]) -> Option<Box<[u8]>> {
    let mut v = Vec::new();
    v.try_reserve_exact(data.len()).ok()?;
    v.extend_from_slice(data);
    Some(v.into_boxed_slice())
}

/// Whether there is memory for what `n` inserts may ask of the map: nodes of 11 entries of 16 bytes at the most, at least
/// five in each but the last, on each of its few levels.
fn map_room(n: usize) -> bool {
    Vec::<u8>::new().try_reserve_exact(MAP_ROOM + (n - 1) * 64).is_ok()
}

/// A buffer of `n` blocks, or of half as many while there is no memory for it; none for one block.
fn run_of(mut n: usize, bs: usize) -> Vec<u8> {
    let mut v = Vec::new();
    while n > 1 && v.try_reserve_exact(n * bs).is_err() {
        n /= 2;
    }
    v
}

#[derive(Debug, Clone, Copy)]
struct List {
    head: u32,
    tail: u32,
}

const EMPTY: List = List { head: NIL, tail: NIL };

/// What the cache did, for tests and for the kernel's statistics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub hits: u64,
    pub misses: u64,
    /// Device read calls, and the blocks they brought beyond the one asked for.
    pub device_reads: u64,
    pub read_ahead_blocks: u64,
    /// Device write calls and the blocks they carried.
    pub device_writes: u64,
    pub blocks_written: u64,
    pub device_flushes: u64,
    pub evictions: u64,
    /// Device writes that failed (a run that failed and was written block by block counts each that failed).
    pub write_errors: u64,
    /// Blocks given up after [`TRIES`] write-backs.
    pub lost: u64,
}

/// A write-back cache over a [`BlockDevice`].
pub struct Cache<D: BlockDevice> {
    dev: D,
    bs: usize,
    blocks: u64,
    capacity: usize,
    /// Each slot's block (empty: a free slot, no memory).
    data: Vec<Box<[u8]>>,
    /// Slots with memory.
    held: usize,
    slots: Vec<Slot>,
    map: BTreeMap<u64, u32>,
    free: Vec<u32>,
    /// Clean slots, least recently used first.
    clean: List,
    /// Dirty slots still to be written, by epoch, oldest first.
    waiting: List,
    /// An epoch's slots while it is written, in block order. Its room, as that of `free` and `unflushed_slots`, is taken with
    /// the slots' own.
    order: Vec<u32>,
    /// The slots a device read fills, and their blocks while it does.
    taken: Vec<u32>,
    blocks_read: Vec<Box<[u8]>>,
    epoch: u64,
    /// Whether a block was made dirty in the current epoch (still dirty, or already written back: either way a
    /// barrier must start a new epoch, or a later write would share the earlier ones' epoch and need no flush).
    epoch_used: bool,
    dirty: usize,
    /// An epoch written to the device and not flushed since.
    unflushed: Option<u64>,
    /// Slots written back to the device but not yet confirmed durable by `dev.flush()`.
    unflushed_slots: Vec<u32>,
    ra_min: u64,
    ra_max: u64,
    ra_window: u64,
    ra_next: u64,
    /// The last run a read of which failed, from and to: its blocks are read one by one.
    spoiled: (u64, u64),
    stats: Stats,
    /// A block was given up since a flush last answered: the next one says so.
    untold: bool,
}

impl<D: BlockDevice> Cache<D> {
    /// A cache of at most `capacity` blocks over `dev`. The device's block size must be a power of two of at
    /// least 512 bytes (a device that says otherwise is broken: [`Error::Device`]).
    pub fn new(dev: D, capacity: usize) -> Result<Cache<D>, Error> {
        let bs = dev.block_size();
        if bs < 512 || !bs.is_power_of_two() || bs > 1 << 20 {
            return Err(Error::Device);
        }
        if capacity == 0 || capacity >= NIL as usize {
            return Err(Error::NoRoom);
        }
        let blocks = dev.blocks();
        Ok(Cache {
            dev,
            bs,
            blocks,
            capacity,
            data: Vec::new(),
            held: 0,
            slots: Vec::new(),
            map: BTreeMap::new(),
            free: Vec::new(),
            clean: EMPTY,
            waiting: EMPTY,
            order: Vec::new(),
            taken: Vec::new(),
            blocks_read: Vec::new(),
            epoch: 0,
            epoch_used: false,
            dirty: 0,
            unflushed: None,
            unflushed_slots: Vec::new(),
            ra_min: 1,
            ra_max: 32,
            ra_window: 1,
            ra_next: u64::MAX,
            spoiled: (0, 0),
            stats: Stats::default(),
            untold: false,
        })
    }

    pub fn block_size(&self) -> usize {
        self.bs
    }

    pub fn blocks(&self) -> u64 {
        self.blocks
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Blocks held now (never more than the capacity).
    pub fn cached(&self) -> usize {
        self.map.len()
    }

    /// Dirty blocks not yet written back.
    pub fn dirty(&self) -> usize {
        self.dirty
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// The read-ahead window, in blocks: `min` for a jump, growing to `max` while reads are sequential.
    /// `1, 1` turns read-ahead off.
    pub fn set_read_ahead(&mut self, min: u64, max: u64) {
        self.ra_min = min.max(1);
        self.ra_max = max.max(self.ra_min);
        self.ra_window = self.ra_min;
    }

    pub fn device(&self) -> &D {
        &self.dev
    }

    /// The device, for what the cache does not do (its own queries). Writing behind the cache's back makes
    /// the cache stale; that is the caller's to avoid.
    pub fn device_mut(&mut self) -> &mut D {
        &mut self.dev
    }

    /// The device back, after [`Cache::flush`]; dirty blocks not flushed are dropped with the cache.
    pub fn into_device(self) -> D {
        self.dev
    }

    // ---- the two lists: a slot is on `clean` or on `waiting`, or on neither ----

    fn list(&mut self, dirty: bool) -> &mut List {
        if dirty { &mut self.waiting } else { &mut self.clean }
    }

    fn unlink(&mut self, dirty: bool, s: u32) {
        let (p, n) = (self.slots[s as usize].prev, self.slots[s as usize].next);
        if p == NIL {
            self.list(dirty).head = n;
        } else {
            self.slots[p as usize].next = n;
        }
        if n == NIL {
            self.list(dirty).tail = p;
        } else {
            self.slots[n as usize].prev = p;
        }
        self.slots[s as usize].prev = NIL;
        self.slots[s as usize].next = NIL;
    }

    fn push_tail(&mut self, dirty: bool, s: u32) {
        let tail = core::mem::replace(&mut self.list(dirty).tail, s);
        self.slots[s as usize].prev = tail;
        self.slots[s as usize].next = NIL;
        if tail == NIL {
            self.list(dirty).head = s;
        } else {
            self.slots[tail as usize].next = s;
        }
    }

    /// Back at the front of those waiting: its epoch is no later than any there.
    fn push_waiting_head(&mut self, s: u32) {
        let head = core::mem::replace(&mut self.waiting.head, s);
        self.slots[s as usize].prev = NIL;
        self.slots[s as usize].next = head;
        if head == NIL {
            self.waiting.tail = s;
        } else {
            self.slots[head as usize].prev = s;
        }
    }

    /// The epoch the oldest waiting block belongs to.
    fn oldest(&self) -> Option<u64> {
        match self.slots.get(self.waiting.head as usize)?.state {
            State::Dirty(e) => Some(e),
            _ => None,
        }
    }

    fn bytes(&self, s: u32) -> &[u8] {
        &self.data[s as usize]
    }

    fn bytes_mut(&mut self, s: u32) -> &mut [u8] {
        &mut self.data[s as usize]
    }

    /// Room for one slot more in every table, those a write-back fills among them; false when there is none.
    fn grow(&mut self) -> bool {
        fn to<T>(v: &mut Vec<T>, n: usize) -> bool {
            v.try_reserve(n - v.len()).is_ok()
        }
        let n = self.slots.len() + 1;
        to(&mut self.slots, n) && to(&mut self.data, n) && to(&mut self.free, n) && to(&mut self.order, n) && to(&mut self.unflushed_slots, n)
    }

    /// Memory for one more block, and its slot; `None` at the capacity or when there is none.
    fn new_slot(&mut self, holds: &[u8]) -> Option<u32> {
        if self.held >= self.capacity || self.free.is_empty() && !self.grow() {
            return None;
        }
        let block = if holds.is_empty() { block_of(self.bs)? } else { copy_of(holds)? };
        let s = match self.free.pop() {
            Some(s) => {
                self.data[s as usize] = block;
                s
            }
            None => {
                self.slots.push(Slot { lba: 0, state: State::Free, prev: NIL, next: NIL, tries: 0, unflushed: false });
                self.data.push(block);
                self.slots.len() as u32 - 1
            }
        };
        self.held += 1;
        Some(s)
    }

    /// The slot's memory given back; it is on no list and out of the map.
    fn free_slot(&mut self, s: u32) {
        self.slots[s as usize].state = State::Free;
        self.data[s as usize] = Box::default();
        self.free.push(s);
        self.held -= 1;
    }

    /// A slot for a new block, out of the map and every list: a free one, a new one while under the capacity,
    /// the least recently used clean one, or one made clean by writing back the oldest epoch.
    /// It holds `holds`, a whole block; or, when that is empty, bytes the caller writes over.
    fn take_slot(&mut self, holds: &[u8]) -> Result<u32, Error> {
        if map_room(1) { self.take_one(holds) } else { Err(Error::NoRoom) }
    }

    /// The same, when the map's room was asked for already.
    fn take_one(&mut self, holds: &[u8]) -> Result<u32, Error> {
        if let Some(s) = self.new_slot(holds) {
            return Ok(s);
        }
        if self.clean.head == NIL {
            // A block that could not be written is another's trouble (counted), unless nothing else gives room.
            let r = self.write_back_oldest();
            if self.clean.head == NIL && self.unflushed.is_some() {
                self.flush_device()?;
            }
            if self.clean.head == NIL {
                // One given up left its room.
                if let Some(s) = self.new_slot(holds) {
                    return Ok(s);
                }
                return Err(r.err().unwrap_or(Error::NoRoom));
            }
        }
        let s = self.clean.head;
        self.unlink(false, s);
        let lba = self.slots[s as usize].lba;
        self.map.remove(&lba);
        self.slots[s as usize].state = State::Free;
        self.stats.evictions += 1;
        if !holds.is_empty() {
            self.bytes_mut(s).copy_from_slice(holds);
        }
        Ok(s)
    }

    /// Gives the memory of up to `n` clean blocks back, the least recently used first; how many. Dirty ones stay: write
    /// them back first ([`Cache::flush`]).
    pub fn shrink(&mut self, n: usize) -> usize {
        let mut done = 0;
        while done < n && self.clean.head != NIL {
            let s = self.clean.head;
            self.unlink(false, s);
            self.map.remove(&self.slots[s as usize].lba);
            self.free_slot(s);
            self.stats.evictions += 1;
            done += 1;
        }
        done
    }

    /// Every block's memory given back, dirty ones too: their device is gone, and what was not written will never be. How
    /// many were dirty. The caller says so to everyone who thinks them written ([`crate::Faults`]).
    pub fn forget(&mut self) -> usize {
        let lost = self.dirty;
        self.map.clear();
        self.slots = Vec::new();
        self.data = Vec::new();
        self.free = Vec::new();
        self.order = Vec::new();
        self.unflushed_slots = Vec::new();
        self.unflushed = None;
        (self.held, self.dirty, self.clean, self.waiting) = (0, 0, EMPTY, EMPTY);
        self.barrier();
        lost
    }

    fn insert_clean(&mut self, s: u32, lba: u64) {
        let slot = &mut self.slots[s as usize];
        (slot.lba, slot.state, slot.tries) = (lba, State::Clean, 0);
        self.map.insert(lba, s);
        self.push_tail(false, s);
    }

    /// The slot's contents are about to change: it joins the current epoch, unless it waits already. (One written back and not
    /// flushed is flushed first, by `write`: never seen here.)
    fn mark_dirty(&mut self, s: u32) {
        if self.slots[s as usize].state != State::Clean {
            return;
        }
        self.unlink(false, s);
        self.slots[s as usize].state = State::Dirty(self.epoch);
        self.push_tail(true, s);
        self.dirty += 1;
        self.epoch_used = true;
    }

    /// Writes the oldest epoch's blocks, in block order, neighbours together, after flushing the device when an earlier epoch
    /// was written and not flushed since. Those that could not be written still wait, or are given up; the first error
    /// is answered once every other was tried.
    fn write_back_oldest(&mut self) -> Result<(), Error> {
        if let (Some(p), Some(e)) = (self.unflushed, self.oldest())
            && p < e
        {
            self.flush_device()?;
        }
        let Some(e) = self.oldest() else { return Ok(()) };
        // Its room was taken with the slots'.
        let mut order = core::mem::take(&mut self.order);
        order.clear();
        let mut s = self.waiting.head;
        while s != NIL && self.slots[s as usize].state == State::Dirty(e) {
            order.push(s);
            s = self.slots[s as usize].next;
        }
        phai_slots::sort_in_place(&mut order, |&a, &b| self.slots[a as usize].lba < self.slots[b as usize].lba);
        let r = self.write_epoch(e, &order);
        self.order = order;
        r
    }

    fn write_epoch(&mut self, e: u64, order: &[u32]) -> Result<(), Error> {
        // All of it in one stream, by a device that can. When that fails, what follows writes them again (the same bytes, in
        // the same epoch), and tells the bad blocks from the good.
        if order.len() > 1 {
            let (slots, data) = (&self.slots, &self.data);
            let all = self.dev.write_gathered(order.len(), &|k| (slots[order[k] as usize].lba, &data[order[k] as usize][..]));
            if all == Some(Ok(())) {
                self.stats.device_writes += 1;
                for &s in order {
                    self.written(e, s);
                }
                return Ok(());
            }
        }
        let lba = |c: &Self, i: usize| c.slots[order[i] as usize].lba;
        // The blocks that have a neighbour go through a buffer that joins them, those alone straight from their slots.
        let beside = |c: &Self, i: usize| i > 0 && lba(c, i) == lba(c, i - 1) + 1;
        let joined = (0..order.len()).filter(|&i| beside(self, i) || i + 1 < order.len() && beside(self, i + 1)).count();
        let mut run = run_of(joined.min(RUN_BYTES / self.bs), self.bs);
        let most = (run.capacity() / self.bs).max(1);
        let mut bad = None;
        let mut i = 0;
        while i < order.len() {
            // Up to AT_ONCE runs go to the device together: (first, one past the last) of `order`.
            let mut runs = [(0, 0); AT_ONCE];
            let (mut count, mut held, mut j) = (0, 0, i);
            run.clear();
            while j < order.len() && count < AT_ONCE {
                let from = j;
                j += 1;
                while j < order.len() && held + (j - from) < most && beside(self, j) {
                    j += 1;
                }
                if j - from > 1 {
                    for &s in &order[from..j] {
                        run.extend_from_slice(self.bytes(s));
                    }
                    held += j - from;
                }
                runs[count] = (from, j);
                count += 1;
            }
            let mut pieces: [(u64, &[u8]); AT_ONCE] = [(0, &[]); AT_ONCE];
            let mut at = 0;
            for (p, &(from, to)) in pieces.iter_mut().zip(&runs[..count]) {
                let s = order[from] as usize;
                let bytes = if to - from > 1 {
                    let b = &run[at..at + (to - from) * self.bs];
                    at += b.len();
                    b
                } else {
                    &self.data[s][..]
                };
                *p = (self.slots[s].lba, bytes);
            }
            let mut done = [false; AT_ONCE];
            let all = self.dev.write_pieces(&pieces[..count], &mut done[..count]);
            self.stats.device_writes += count as u64;
            // Those it took, before an error of the device's own ends this.
            for (&(from, to), _) in runs[..count].iter().zip(&done).filter(|(_, done)| all.is_ok() || **done) {
                for &s in &order[from..to] {
                    self.written(e, s);
                }
            }
            for (&(from, to), _) in runs[..count].iter().zip(&done).filter(|(_, done)| all.is_err() && !**done) {
                for &s in &order[from..to] {
                    // One block that was all there was has had its try; else only each by itself tells which it was.
                    let r = if j - i == 1 || matches!(all, Err(Error::Timeout | Error::Device)) {
                        all
                    } else {
                        self.stats.device_writes += 1;
                        self.dev.write(self.slots[s as usize].lba, &self.data[s as usize])
                    };
                    match r {
                        Ok(()) => self.written(e, s),
                        // The device, not a block of it: nothing more is asked of it, and nothing is held against the blocks.
                        Err(x @ (Error::Timeout | Error::Device)) => {
                            self.stats.write_errors += 1;
                            return Err(x);
                        }
                        Err(x) => {
                            self.stats.write_errors += 1;
                            bad = bad.or(Some(x));
                            self.refused(s);
                        }
                    }
                }
            }
            i = j;
        }
        bad.map_or(Ok(()), Err)
    }

    /// The device took it: it waits for the flush.
    fn written(&mut self, e: u64, s: u32) {
        self.unlink(true, s);
        self.slots[s as usize].unflushed = true;
        self.unflushed_slots.push(s);
        self.unflushed = Some(e);
        self.stats.blocks_written += 1;
    }

    /// The device did not take it: it waits for another try, or is given up.
    fn refused(&mut self, s: u32) {
        let slot = &mut self.slots[s as usize];
        slot.tries += 1;
        if slot.tries < TRIES {
            return;
        }
        let lba = slot.lba;
        self.unlink(true, s);
        self.map.remove(&lba);
        self.free_slot(s);
        self.dirty -= 1;
        self.stats.lost += 1;
        self.untold = true;
    }

    /// `dev.flush()`. On Ok the blocks written back become clean. On an error nothing written since the last good
    /// flush is trusted: a device may drop its volatile cache when a flush fails, so those blocks go back to the
    /// front of the queue, in their own epoch, and are written again before anything later (or are given up).
    fn flush_device(&mut self) -> Result<(), Error> {
        let r = self.dev.flush();
        self.stats.device_flushes += 1;
        self.unflushed = None;
        // They were written in the order of their epochs, so the last goes to the front first.
        let whole = matches!(r, Err(Error::Timeout | Error::Device));
        while let Some(s) = self.unflushed_slots.pop() {
            let slot = &mut self.slots[s as usize];
            slot.unflushed = false;
            if r.is_err() && !whole {
                slot.tries += 1;
            }
            if r.is_err() && slot.tries < TRIES {
                self.push_waiting_head(s);
                continue;
            }
            slot.tries = 0;
            slot.state = State::Clean;
            self.push_tail(false, s);
            self.dirty -= 1;
            self.stats.lost += u64::from(r.is_err());
            self.untold |= r.is_err();
        }
        r
    }

    /// Closes the current epoch: nothing written after this reaches the device before everything written
    /// before it is on the medium. A barrier with nothing dirty since the last one does nothing.
    pub fn barrier(&mut self) {
        if self.epoch_used {
            self.epoch += 1;
            self.epoch_used = false;
        }
    }

    /// Writes every dirty block back, epoch by epoch, and flushes the device: when it returns Ok, everything
    /// written to the cache is on the medium. When it fails, every block that can be written of the oldest epoch that has
    /// a bad one is, and no later epoch, until the bad one is given up. A block given up since the last flush makes it `Io`.
    pub fn flush(&mut self) -> Result<(), Error> {
        let r = self.write_all();
        let lost = core::mem::take(&mut self.untold);
        r.and(if lost { Err(Error::Io) } else { Ok(()) })
    }

    fn write_all(&mut self) -> Result<(), Error> {
        let mut bad = None;
        while let Some(e) = self.oldest() {
            if let Err(x) = self.write_back_oldest() {
                bad = bad.or(Some(x));
                if self.oldest().is_some_and(|f| f <= e) || matches!(x, Error::Timeout | Error::Device) {
                    // The good ones on the medium all the same.
                    if self.unflushed.is_some() && !matches!(x, Error::Timeout | Error::Device) {
                        let _ = self.flush_device();
                    }
                    return Err(x);
                }
            }
        }
        if self.unflushed.is_some() {
            self.flush_device()?;
        }
        self.barrier();
        bad.map_or(Ok(()), Err)
    }

    /// What a read of `want` blocks brings: a long one as much again, within the window's most, for whoever reads much at a place
    /// mostly reads on, and a disk answers for twice as much in nearly the same time.
    fn long(&self, want: u64) -> u64 {
        if want > 1 { want.max((want * 2).min(self.ra_max)) } else { want }
    }

    /// How many blocks a device read from `lba` takes, `window` at most: those not cached, the disk's end not passed. 0 past it.
    fn run_from(&self, lba: u64, window: u64) -> u64 {
        let limit = window.min((self.capacity / 2).min(RUN_BYTES / self.bs).max(1) as u64);
        let mut n = u64::from(lba < self.blocks);
        while n > 0 && n < limit && lba + n < self.blocks && !self.map.contains_key(&(lba + n)) {
            n += 1;
        }
        n
    }

    /// The slot of `lba`, read from the device when it is not cached: with the `want` blocks from it on that the caller is about
    /// to read (one at least) and, with `read_ahead`, what the window holds.
    fn load(&mut self, lba: u64, want: u64, read_ahead: bool) -> Result<u32, Error> {
        if lba >= self.blocks {
            return Err(Error::OutOfRange);
        }
        if let Some(&s) = self.map.get(&lba) {
            self.stats.hits += 1;
            if self.slots[s as usize].state == State::Clean {
                self.unlink(false, s);
                self.push_tail(false, s);
            }
            return Ok(s);
        }
        self.stats.misses += 1;
        let follows = read_ahead && lba == self.ra_next;
        let window = if !read_ahead {
            1
        } else if follows {
            self.ra_window = (self.ra_window.saturating_mul(2)).min(self.ra_max);
            self.ra_window
        } else {
            self.ra_window = self.ra_min;
            self.ra_min
        };
        // A run with a bad block in it is read block by block from then on: else each of its good ones would try it again.
        let alone = lba >= self.spoiled.0 && lba < self.spoiled.1;
        let mut n = self.run_from(lba, if alone { 1 } else { window.max(self.long(want)) });
        if n > 1 && (self.taken.try_reserve(n as usize).is_err() || self.blocks_read.try_reserve(n as usize).is_err()) {
            n = 1;
        }
        // The asked one first: only it must have room, those after it are a guess. Out of the map and every list, none of them
        // makes way for another.
        if n > 1 && !map_room(n as usize) {
            n = 1;
        }
        let first = self.take_slot(&[])?;
        self.taken.clear();
        self.taken.push(first);
        while (self.taken.len() as u64) < n && let Ok(s) = self.take_one(&[]) {
            self.taken.push(s);
        }
        n = self.taken.len() as u64;
        self.blocks_read.clear();
        for &s in &self.taken {
            self.blocks_read.push(core::mem::take(&mut self.data[s as usize]));
        }
        let mut r = if n > 1 { self.dev.read_blocks(lba, &mut self.blocks_read) } else { self.dev.read(lba, &mut self.blocks_read[0]) };
        for (&s, b) in self.taken.iter().zip(self.blocks_read.drain(..)) {
            self.data[s as usize] = b;
        }
        if n > 1 && r == Err(Error::Io) {
            // One of those after it cannot be read, perhaps: the asked one by itself.
            self.spoiled = (lba, lba + n);
            (n, self.ra_window) = (1, self.ra_min);
            r = self.dev.read(lba, &mut self.data[first as usize]);
        }
        let good = if r.is_ok() { n as usize } else { 0 };
        while self.taken.len() > good && let Some(s) = self.taken.pop() {
            self.free_slot(s);
        }
        r?;
        self.stats.device_reads += 1;
        self.stats.read_ahead_blocks += n - 1;
        if read_ahead {
            self.ra_next = lba + n;
        }
        // The asked one last, as the most recently used.
        for k in (1..n).chain(core::iter::once(0)) {
            self.insert_clean(self.taken[k as usize], lba + k);
        }
        // Only where reads were seen to follow each other: a guess that is wrong costs the disk's time.
        if n > 1 && follows && window == self.ra_max && n >= window {
            let next = lba + n;
            let blocks = self.run_from(next, window.max(want));
            if blocks > 1 && !self.map.contains_key(&next) {
                self.dev.read_soon(next, blocks);
            }
        }
        Ok(self.map[&lba])
    }

    /// Reads `buf.len()` bytes of block `lba` from `offset`.
    pub fn read(&mut self, lba: u64, offset: usize, buf: &mut [u8]) -> Result<(), Error> {
        self.read_first_of(lba, 1, offset, buf)
    }

    /// The same, the caller going on to the `want - 1` blocks after it: they are brought by the same device read.
    fn read_first_of(&mut self, lba: u64, want: u64, offset: usize, buf: &mut [u8]) -> Result<(), Error> {
        if offset.checked_add(buf.len()).is_none_or(|end| end > self.bs) {
            return Err(Error::BadLength);
        }
        let s = self.load(lba, want, true)?;
        buf.copy_from_slice(&self.bytes(s)[offset..offset + buf.len()]);
        Ok(())
    }

    /// Writes `data` into block `lba` at `offset`. The block is read first unless the write covers it whole.
    pub fn write(&mut self, lba: u64, offset: usize, data: &[u8]) -> Result<(), Error> {
        if offset.checked_add(data.len()).is_none_or(|end| end > self.bs) {
            return Err(Error::BadLength);
        }
        if lba >= self.blocks {
            return Err(Error::OutOfRange);
        }
        let s = match self.map.get(&lba) {
            Some(&s) => {
                self.stats.hits += 1;
                if let State::Dirty(e) = self.slots[s as usize].state
                    && e < self.epoch
                {
                    while self.oldest().is_some_and(|f| f <= e) {
                        self.write_back_oldest()?;
                    }
                }
                // Written back and not flushed yet: its old contents are on the device's volatile cache only. Flush
                // before they are overwritten here; if the flush fails, the old contents (still in the slot) go back
                // to their own epoch and the write is refused, so no later epoch can reach the medium before them.
                if self.slots[s as usize].unflushed {
                    self.flush_device()?;
                }
                s
            }
            None if offset == 0 && data.len() == self.bs => {
                self.stats.misses += 1;
                let s = self.take_slot(data)?;
                self.insert_clean(s, lba);
                self.mark_dirty(s);
                return Ok(());
            }
            None => self.load(lba, 1, false)?,
        };
        self.mark_dirty(s);
        self.bytes_mut(s)[offset..offset + data.len()].copy_from_slice(data);
        Ok(())
    }

    /// Reads bytes from anywhere on the device, across blocks.
    pub fn read_bytes(&mut self, pos: u64, buf: &mut [u8]) -> Result<(), Error> {
        let bs = self.bs as u64;
        let end = pos.checked_add(buf.len() as u64).ok_or(Error::OutOfRange)?;
        if end > self.blocks.saturating_mul(bs) {
            return Err(Error::OutOfRange);
        }
        let mut done = 0;
        while done < buf.len() {
            let p = pos + done as u64;
            let off = (p % bs) as usize;
            let n = (self.bs - off).min(buf.len() - done);
            self.read_first_of(p / bs, (off + buf.len() - done).div_ceil(self.bs) as u64, off, &mut buf[done..done + n])?;
            done += n;
        }
        Ok(())
    }

    /// Writes bytes anywhere on the device, across blocks.
    pub fn write_bytes(&mut self, pos: u64, data: &[u8]) -> Result<(), Error> {
        let bs = self.bs as u64;
        let end = pos.checked_add(data.len() as u64).ok_or(Error::OutOfRange)?;
        if end > self.blocks.saturating_mul(bs) {
            return Err(Error::OutOfRange);
        }
        let mut done = 0;
        while done < data.len() {
            let p = pos + done as u64;
            let off = (p % bs) as usize;
            let n = (self.bs - off).min(data.len() - done);
            self.write(p / bs, off, &data[done..done + n])?;
            done += n;
        }
        Ok(())
    }

    /// Checks the cache agrees with itself: the map, the lists, the counts and the memory bound. For tests and
    /// the fuzz; O(n).
    pub fn check(&self) -> Result<(), &'static str> {
        let held = self.data.iter().filter(|d| !d.is_empty()).count();
        if self.held > self.capacity || held != self.held || self.data.len() != self.slots.len() {
            return Err("memory past the capacity");
        }
        if self.slots.iter().zip(&self.data).any(|(s, d)| d.len() != if s.state == State::Free { 0 } else { self.bs }) {
            return Err("a free slot with memory, or a block without");
        }
        for (&lba, &s) in &self.map {
            let slot = self.slots.get(s as usize).ok_or("map to no slot")?;
            if slot.lba != lba || slot.state == State::Free {
                return Err("map and slot disagree");
            }
        }
        let mut counts = [0; 2];
        for dirty in [false, true] {
            let list = if dirty { self.waiting } else { self.clean };
            let (mut s, mut prev, mut n) = (list.head, NIL, 0);
            let mut last = 0;
            while s != NIL {
                let slot = &self.slots[s as usize];
                n += 1;
                if slot.prev != prev || slot.unflushed || n > self.slots.len() {
                    return Err("a list broken, or it loops");
                }
                match slot.state {
                    State::Clean if !dirty => {}
                    State::Dirty(e) if dirty && e >= last && e <= self.epoch && slot.tries < TRIES => last = e,
                    _ => return Err("a slot on the wrong list, or epochs out of order"),
                }
                (prev, s) = (s, slot.next);
            }
            if prev != list.tail {
                return Err("a list's tail");
            }
            counts[usize::from(dirty)] = n;
        }
        let [clean, mut dirty] = counts;
        for &s in &self.unflushed_slots {
            let slot = &self.slots[s as usize];
            if !slot.unflushed || !matches!(slot.state, State::Dirty(_)) {
                return Err("a block waits for the flush that was not written");
            }
            dirty += 1;
        }
        if self.unflushed_slots.len() != self.slots.iter().filter(|x| x.unflushed).count() {
            return Err("unflushed flags disagree");
        }
        if dirty != self.dirty || clean + dirty != self.map.len() || self.map.len() + self.free.len() != self.slots.len() {
            return Err("counts disagree");
        }
        Ok(())
    }
}
