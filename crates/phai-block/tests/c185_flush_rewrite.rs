//! Item 185 (review row 163, after fabebe5c): a device that drops what it has not flushed when a flush fails.
//!
//! - c185_01: a failed `dev.flush()` puts the blocks written since the last good flush back in the queue; the next
//!   flush writes them again, so "flush Ok" means on the medium.
//! - c185_02: the same when the failing flush is the one between two epochs (inside write-back).
//! - c185_03: the same when the failing flush is the one that makes room for a new block.
//! - c185_04: rewriting a block that is written back and not flushed is O(1) (a flag per slot, not a walk of the
//!   unflushed list): the time per block grows by far less than the count does.
//! - c185_05: 200,000 calls (PHAI_FUZZ_ROUNDS for more) against that device failing reads, writes and flushes at
//!   random, with an oracle: 0 "flush Ok but not on disk", 0 stale reads, 0 writes at the wrong block, and the
//!   medium after every good device flush a prefix of the caller's epochs.
//! - c185_06: a block written back, not flushed, then written again: a flush comes first (its failure puts the old
//!   contents back in their own epoch), so a later epoch never reaches the medium before them.

use phai_block::{BlockDevice, Cache, Error};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A disk with a volatile cache: writes sit in `vol` until a flush; a failed flush empties `vol` (the writes are
/// gone) and says so. Every block carries its own lba in bytes 0..8, so a write at the wrong place is seen.
#[derive(Default)]
struct St {
    durable: Vec<u8>,
    vol: BTreeMap<u64, Vec<u8>>,
    rng: u64,
    p_read: u64,
    p_write: u64,
    p_flush: u64,
    fail_flush: u32,
    bad_lba: Option<String>,
    /// The tag of every block on the medium after each good flush.
    snaps: Vec<Vec<u64>>,
}

#[derive(Clone)]
struct Dev(Rc<RefCell<St>>);

fn rnd(s: &mut u64) -> u64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    *s
}

impl Dev {
    fn new(blocks: usize, seed: u64) -> Dev {
        Dev(Rc::new(RefCell::new(St { durable: vec![0; blocks * 512], rng: seed | 1, ..Default::default() })))
    }
    fn tag(&self, lba: u64) -> u64 {
        let s = self.0.borrow();
        let at = lba as usize * 512;
        u64::from_le_bytes(s.durable[at + 8..at + 16].try_into().unwrap())
    }
    fn fail_flushes(&self, n: u32) {
        self.0.borrow_mut().fail_flush = n;
    }
}

impl BlockDevice for Dev {
    fn block_size(&self) -> usize {
        512
    }
    fn blocks(&self) -> u64 {
        (self.0.borrow().durable.len() / 512) as u64
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        let mut s = self.0.borrow_mut();
        let p = s.p_read;
        if p > 0 && rnd(&mut s.rng) % 1000 < p {
            return Err(Error::Io);
        }
        for (i, ch) in buf.chunks_mut(512).enumerate() {
            let l = lba + i as u64;
            match s.vol.get(&l) {
                Some(v) => ch.copy_from_slice(v),
                None => ch.copy_from_slice(&s.durable[l as usize * 512..l as usize * 512 + 512]),
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
        let mut s = self.0.borrow_mut();
        let p = s.p_write;
        if p > 0 && rnd(&mut s.rng) % 1000 < p {
            return Err(Error::Io);
        }
        for (i, ch) in buf.chunks(512).enumerate() {
            let l = lba + i as u64;
            let hdr = u64::from_le_bytes(ch[0..8].try_into().unwrap());
            if hdr != 0 && hdr != l && s.bad_lba.is_none() {
                s.bad_lba = Some(format!("block for {hdr} written at {l}"));
            }
            s.vol.insert(l, ch.to_vec());
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Error> {
        let mut s = self.0.borrow_mut();
        let p = s.p_flush;
        let forced = s.fail_flush > 0;
        if forced || (p > 0 && rnd(&mut s.rng) % 1000 < p) {
            if forced {
                s.fail_flush -= 1;
            }
            s.vol.clear();
            return Err(Error::Device);
        }
        for (l, v) in std::mem::take(&mut s.vol) {
            s.durable[l as usize * 512..l as usize * 512 + 512].copy_from_slice(&v);
        }
        let snap = s.durable.chunks(512).map(|b| u64::from_le_bytes(b[8..16].try_into().unwrap())).collect();
        s.snaps.push(snap);
        Ok(())
    }
}

/// What was written, for the epoch-order oracle: per block its writes (tag, epoch), tags rising, and each tag's
/// epoch. Epochs are those the caller makes: `barrier` (and a good `flush`) closes one when it holds a write.
#[derive(Default)]
struct Order {
    hist: BTreeMap<u64, Vec<(u64, u64)>>,
    epoch_of: BTreeMap<u64, u64>,
    epoch: u64,
    used: bool,
}

impl Order {
    fn wrote(&mut self, lba: u64, tag: u64) {
        self.hist.entry(lba).or_default().push((tag, self.epoch));
        self.epoch_of.insert(tag, self.epoch);
        self.used = true;
    }
    fn barrier(&mut self) {
        if self.used {
            self.epoch += 1;
            self.used = false;
        }
    }
    /// A medium is a prefix of the epochs: when a block holds contents of epoch E, every block holds its last
    /// contents of every epoch before E, or newer ones.
    fn check(&self, snap: &[u64]) -> Result<(), String> {
        let Some(top) = snap.iter().filter(|&&t| t != 0).map(|t| self.epoch_of[t]).max() else { return Ok(()) };
        for (&lba, h) in &self.hist {
            if let Some(&(want, e)) = h.iter().rev().find(|x| x.1 < top) {
                if snap[lba as usize] < want {
                    return Err(format!("epoch {top} on the medium, block {lba} lacks its epoch-{e} contents"));
                }
            }
        }
        Ok(())
    }
}

fn blk(lba: u64, tag: u64) -> [u8; 512] {
    let mut b = [0u8; 512];
    b[0..8].copy_from_slice(&lba.to_le_bytes());
    b[8..16].copy_from_slice(&tag.to_le_bytes());
    b
}

#[test]
fn c185_01_failed_flush_writes_the_blocks_again() {
    let dev = Dev::new(64, 1);
    let mut c = Cache::new(dev.clone(), 8).unwrap();
    for l in 1..6 {
        c.write(l, 0, &blk(l, 70 + l)).unwrap();
    }
    dev.fail_flushes(1);
    assert!(c.flush().is_err());
    assert_eq!(c.dirty(), 5, "nothing is clean after a failed flush");
    c.check().unwrap();
    c.flush().unwrap();
    c.check().unwrap();
    assert_eq!(c.dirty(), 0);
    for l in 1..6 {
        assert_eq!(dev.tag(l), 70 + l, "flush Ok, block {l} not on the medium");
    }
}

#[test]
fn c185_02_failed_flush_between_epochs() {
    let dev = Dev::new(64, 1);
    let mut c = Cache::new(dev.clone(), 16).unwrap();
    c.write(1, 0, &blk(1, 11)).unwrap();
    c.write(2, 0, &blk(2, 12)).unwrap();
    c.barrier();
    c.write(3, 0, &blk(3, 13)).unwrap();
    // Write the first epoch back without a flush: rewriting block 1 in a later epoch forces it.
    c.write(1, 0, &blk(1, 21)).unwrap();
    c.check().unwrap();
    // The flush before epoch 2's write fails: epoch 1's blocks go back to the queue.
    dev.fail_flushes(1);
    assert!(c.flush().is_err());
    c.check().unwrap();
    c.flush().unwrap();
    c.check().unwrap();
    assert_eq!((dev.tag(1), dev.tag(2), dev.tag(3)), (21, 12, 13));
    let mut b = [0u8; 512];
    for (l, t) in [(1, 21), (2, 12), (3, 13)] {
        c.read(l, 0, &mut b).unwrap();
        assert_eq!(u64::from_le_bytes(b[8..16].try_into().unwrap()), t);
    }
}

#[test]
fn c185_03_failed_flush_while_making_room() {
    let dev = Dev::new(64, 1);
    let mut c = Cache::new(dev.clone(), 4).unwrap();
    for l in 1..5 {
        c.write(l, 0, &blk(l, 40 + l)).unwrap();
    }
    // Every slot dirty: a new block writes the epoch back and flushes to make a clean slot; that flush fails.
    dev.fail_flushes(1);
    assert!(c.write(9, 0, &blk(9, 49)).is_err());
    c.check().unwrap();
    assert_eq!(c.dirty(), 4);
    c.write(9, 0, &blk(9, 49)).unwrap();
    c.flush().unwrap();
    for l in [1, 2, 3, 4, 9] {
        assert_eq!(dev.tag(l), 40 + l, "block {l}");
    }
}

/// The review's sequence: A and C in epoch 0, B in epoch 1, A written again in epoch 2 after epoch 0 was written
/// back and not flushed, then a failed flush. B must never reach the medium before A's epoch-0 contents.
fn rewritten_before_flush(fail_before_rewrite: bool) {
    let dev = Dev::new(16, 1);
    let mut c = Cache::new(dev.clone(), 8).unwrap();
    let mut o = Order::default();
    let w = |c: &mut Cache<Dev>, o: &mut Order, l: u64, t: u64| {
        let r = c.write(l, 0, &blk(l, t));
        if r.is_ok() {
            o.wrote(l, t);
        }
        r
    };
    w(&mut c, &mut o, 1, 1).unwrap();
    w(&mut c, &mut o, 3, 3).unwrap();
    c.barrier();
    o.barrier();
    w(&mut c, &mut o, 2, 2).unwrap();
    c.barrier();
    o.barrier();
    if fail_before_rewrite {
        dev.fail_flushes(1);
    }
    let _ = w(&mut c, &mut o, 1, 4);
    dev.fail_flushes(1);
    let _ = c.flush();
    c.check().unwrap();
    for _ in 0..3 {
        if c.flush().is_ok() {
            o.barrier();
        }
        c.check().unwrap();
    }
    let _ = w(&mut c, &mut o, 1, 4);
    c.flush().unwrap();
    for snap in &dev.0.borrow().snaps {
        if let Err(e) = o.check(snap) {
            panic!("medium {snap:?}: {e}");
        }
    }
    assert_eq!((dev.tag(1), dev.tag(2), dev.tag(3)), (4, 2, 3));
}

#[test]
fn c185_06_block_rewritten_before_its_flush_keeps_epoch_order() {
    rewritten_before_flush(false);
    rewritten_before_flush(true);
}

fn rewrite_time(n: u64) -> Duration {
    let dev = Dev::new(n as usize + 8, 1);
    let mut c = Cache::new(dev.clone(), n as usize).unwrap();
    for l in 0..n {
        c.write(l, 0, &blk(l, 1)).unwrap();
    }
    c.barrier();
    let t = Instant::now();
    for l in 0..n {
        c.write(l, 0, &blk(l, 2)).unwrap();
    }
    let el = t.elapsed();
    c.flush().unwrap();
    assert_eq!(dev.tag(n - 1), 2);
    el
}

#[test]
fn c185_04_rewrite_of_unflushed_blocks_is_linear() {
    let (small, big) = (1_000u64, 20_000u64);
    let best = |n| (0..3).map(|_| rewrite_time(n)).min().unwrap();
    // Up to five measurements: a machine busy with other work slows one of them; a walk per block grows about x20 in all five.
    let mut ratio = f64::MAX;
    for _ in 0..5 {
        let (ts, tb) = (best(small), best(big));
        let per_small = ts.as_secs_f64() / small as f64;
        let per_big = tb.as_secs_f64() / big as f64;
        ratio = ratio.min(per_big / per_small.max(1e-12));
        println!("c185_04: {small} blocks {ts:?}, {big} blocks {tb:?}, per-block growth x{ratio:.2} at best");
        if ratio < 4.0 {
            break;
        }
    }
    assert!(ratio < 4.0, "time per rewritten block grew x{ratio:.2} for x20 blocks (a walk per block)");
}

#[test]
fn c185_05_fuzz_hostile_device_with_oracle() {
    let rounds: u64 = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(200_000);
    let mut viol: BTreeMap<&'static str, (u64, String)> = BTreeMap::new();
    let (mut done, mut seed) = (0u64, 0x2545_F491_4F6C_DD1Du64);
    let (mut flush_ok, mut flush_err, mut snaps) = (0u64, 0u64, 0u64);
    let t = Instant::now();
    while done < rounds {
        let cap = 1 + (rnd(&mut seed) % 16) as usize;
        let dev = Dev::new(64, rnd(&mut seed));
        {
            let mut s = dev.0.borrow_mut();
            s.p_read = 30;
            s.p_write = 30;
            s.p_flush = 50;
        }
        let mut c = Cache::new(dev.clone(), cap).unwrap();
        c.set_read_ahead(1, 8);
        let mut latest: BTreeMap<u64, u64> = BTreeMap::new();
        let mut order = Order::default();
        let mut tag = 1;
        for _ in 0..200 {
            done += 1;
            let l = 1 + rnd(&mut seed) % 40;
            match rnd(&mut seed) % 10 {
                0..=3 => {
                    tag += 1;
                    if c.write(l, 0, &blk(l, tag)).is_ok() {
                        latest.insert(l, tag);
                        order.wrote(l, tag);
                    }
                }
                4..=6 => {
                    let mut b = [0u8; 512];
                    if c.read(l, 0, &mut b).is_ok() {
                        let got = u64::from_le_bytes(b[8..16].try_into().unwrap());
                        let want = latest.get(&l).copied().unwrap_or(0);
                        if got != want {
                            viol.entry("read stale").or_insert((0, format!("lba {l} want {want} got {got} cap {cap}"))).0 += 1;
                        }
                    }
                }
                7 => {
                    c.barrier();
                    order.barrier();
                }
                _ => {
                    if c.flush().is_ok() {
                        order.barrier();
                        flush_ok += 1;
                        for (&ll, &t) in &latest {
                            if dev.tag(ll) != t {
                                viol.entry("flush Ok but not on disk").or_insert((0, format!("lba {ll} cap {cap}"))).0 += 1;
                            }
                        }
                    } else {
                        flush_err += 1;
                    }
                }
            }
            if let Err(e) = c.check() {
                viol.entry("check").or_insert((0, e.to_string())).0 += 1;
            }
            if let Some(b) = dev.0.borrow().bad_lba.clone() {
                viol.entry("wrong LBA").or_insert((0, b)).0 += 1;
            }
            for snap in std::mem::take(&mut dev.0.borrow_mut().snaps) {
                snaps += 1;
                if let Err(e) = order.check(&snap) {
                    viol.entry("medium not a prefix of epochs").or_insert((0, format!("{e} cap {cap}"))).0 += 1;
                }
            }
        }
    }
    println!("c185_05: {done} calls in {:?}, flush Ok {flush_ok}, Err {flush_err}, media checked {snaps}, violations {viol:?}", t.elapsed());
    assert!(flush_ok > 0 && flush_err > 0, "the fuzz must see both");
    assert!(viol.is_empty(), "{viol:?}");
}
