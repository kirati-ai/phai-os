//! A power cut, modelled: the device keeps writes in a volatile cache until it is flushed, and a cut keeps any
//! subset of those writes, applied in any order (what a disk with a write cache may do). After every few
//! steps of a journal-like workload through the cache, many cuts are tried, and each must keep:
//!
//! 1. **What was flushed survives**: every block is at least as new as it was at the last `Cache::flush`.
//! 2. **Barriers hold**: if the disk shows anything written after barrier k, every block is at least as new as
//!    its last write before barrier k.
//! 3. **Nothing invented or torn**: every block holds a whole version that was written to it.
//!
//! A deterministic xorshift; PHAI_FUZZ_ROUNDS gives the steps (default 20,000).

use phai_block::{BlockDevice, Cache, Error};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

const BS: usize = 512;

/// A disk with a volatile write cache.
struct CutDisk {
    durable: Vec<u8>,
    volatile: Vec<(u64, Vec<u8>)>,
    blocks: u64,
    flushes: u64,
}

impl CutDisk {
    fn new(blocks: u64) -> CutDisk {
        CutDisk { durable: vec![0; BS * blocks as usize], volatile: Vec::new(), blocks, flushes: 0 }
    }

    /// The disk after a power cut now: some of the volatile writes, in some order.
    fn cut(&self, r: &mut Rng) -> Vec<u8> {
        let mut d = self.durable.clone();
        let mut kept: Vec<&(u64, Vec<u8>)> = self.volatile.iter().filter(|_| r.below(2) == 0).collect();
        for i in (1..kept.len()).rev() {
            kept.swap(i, r.below(i as u64 + 1) as usize);
        }
        for (lba, b) in kept {
            let at = *lba as usize * BS;
            d[at..at + b.len()].copy_from_slice(b);
        }
        d
    }
}

impl BlockDevice for CutDisk {
    fn block_size(&self) -> usize {
        BS
    }
    fn blocks(&self) -> u64 {
        self.blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        phai_block::check_range(BS, self.blocks, lba, buf.len())?;
        let at = lba as usize * BS;
        buf.copy_from_slice(&self.durable[at..at + buf.len()]);
        for (l, b) in &self.volatile {
            for k in 0..b.len() / BS {
                let bl = l + k as u64;
                if bl >= lba && bl < lba + (buf.len() / BS) as u64 {
                    let o = (bl - lba) as usize * BS;
                    buf[o..o + BS].copy_from_slice(&b[k * BS..(k + 1) * BS]);
                }
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
        phai_block::check_range(BS, self.blocks, lba, buf.len())?;
        // Each block of a run is its own write to the medium (a run is not atomic either).
        for k in 0..buf.len() / BS {
            self.volatile.push((lba + k as u64, buf[k * BS..(k + 1) * BS].to_vec()));
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Error> {
        for (lba, b) in self.volatile.drain(..) {
            let at = lba as usize * BS;
            self.durable[at..at + b.len()].copy_from_slice(&b);
        }
        self.flushes += 1;
        Ok(())
    }
}

/// A block's contents for version `seq` of block `lba`: the number, then a pattern from both.
fn content(lba: u64, seq: u64) -> Vec<u8> {
    let mut b = vec![0u8; BS];
    b[0..8].copy_from_slice(&seq.to_le_bytes());
    for (i, x) in b[8..].iter_mut().enumerate() {
        *x = (seq.wrapping_mul(31).wrapping_add(lba * 7).wrapping_add(i as u64) & 0xff) as u8;
    }
    b
}

fn seq_of(lba: u64, b: &[u8]) -> u64 {
    let s = u64::from_le_bytes(b[0..8].try_into().unwrap());
    if s == 0 {
        assert!(b.iter().all(|x| *x == 0), "block {lba}: torn or invented (zero seq, not zero)");
    } else {
        assert_eq!(b, content(lba, s).as_slice(), "block {lba}: torn or invented");
    }
    s
}

fn rounds() -> usize {
    std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(20_000)
}

#[test]
fn power_cuts_keep_flushes_and_barriers() {
    const BLOCKS: u64 = 48;
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let mut c = Cache::new(CutDisk::new(BLOCKS), 8).unwrap();
    c.set_read_ahead(1, 4);
    // Per block: its writes as (seq, barrier count when written).
    let mut history: Vec<Vec<(u64, u64)>> = vec![Vec::new(); BLOCKS as usize];
    let mut flushed = vec![0u64; BLOCKS as usize];
    let mut seq = 0u64;
    let mut barriers = 0u64;
    let mut cuts = 0;
    for step in 0..rounds() {
        match r.below(20) {
            0 => {
                c.barrier();
                barriers += 1;
            }
            1 => {
                c.flush().unwrap();
                for (b, h) in history.iter().enumerate() {
                    flushed[b] = h.last().map_or(0, |x| x.0);
                }
            }
            2..=4 => {
                let lba = r.below(BLOCKS);
                let mut b = vec![0u8; BS];
                c.read(lba, 0, &mut b).unwrap();
                assert_eq!(seq_of(lba, &b), history[lba as usize].last().map_or(0, |x| x.0), "the cache reads what was written");
            }
            _ => {
                // A journal's shape now and then: a run of blocks, a barrier, one block, a barrier.
                let lba = r.below(BLOCKS);
                seq += 1;
                c.write(lba, 0, &content(lba, seq)).unwrap();
                history[lba as usize].push((seq, barriers));
            }
        }
        c.check().unwrap();
        if step % 7 == 0 {
            for _ in 0..4 {
                cuts += 1;
                let disk = c.device().cut(&mut r);
                let seqs: Vec<u64> = (0..BLOCKS).map(|b| seq_of(b, &disk[b as usize * BS..][..BS])).collect();
                for b in 0..BLOCKS as usize {
                    assert!(seqs[b] >= flushed[b], "step {step}: block {b} older than at the last flush");
                    assert!(seqs[b] == 0 || history[b].iter().any(|x| x.0 == seqs[b]), "a version never written to block {b}");
                }
                // The latest barrier count any visible block was written in.
                let k = (0..BLOCKS as usize)
                    .filter_map(|b| history[b].iter().find(|x| x.0 == seqs[b]).map(|x| x.1))
                    .max()
                    .unwrap_or(0);
                for b in 0..BLOCKS as usize {
                    let need = history[b].iter().filter(|x| x.1 < k).map(|x| x.0).max().unwrap_or(0);
                    assert!(seqs[b] >= need, "step {step}: block {b} shows {} but needs {need} (barrier {k} crossed)", seqs[b]);
                }
            }
        }
    }
    c.flush().unwrap();
    let disk = c.device().cut(&mut r);
    for b in 0..BLOCKS {
        assert_eq!(seq_of(b, &disk[b as usize * BS..][..BS]), history[b as usize].last().map_or(0, |x| x.0), "after the last flush all is there");
    }
    assert!(cuts > 1000);
    assert!(c.device().flushes > 10);
}

/// Without a barrier, nothing is promised about order, and the cache adds no flushes of its own: a run of
/// writes that fits in the cache costs no device flush until `flush`.
#[test]
fn no_barrier_no_flush() {
    let mut c = Cache::new(CutDisk::new(64), 128).unwrap();
    for lba in 0..64 {
        c.write(lba, 0, &content(lba, lba + 1)).unwrap();
    }
    assert_eq!(c.device().flushes, 0);
    assert_eq!(c.device().volatile.len(), 0, "nothing reaches the device before it must");
    c.flush().unwrap();
    assert_eq!(c.device().flushes, 1);
    assert_eq!(c.stats().device_writes, 1, "64 neighbouring blocks in one write");
}

/// A block written in an older epoch and written again after a barrier: the older version reaches the medium
/// before anything of the later epoch.
#[test]
fn rewritten_after_a_barrier() {
    let mut c = Cache::new(CutDisk::new(8), 8).unwrap();
    c.write(0, 0, &content(0, 1)).unwrap(); // the journal's block
    c.barrier();
    c.write(1, 0, &content(1, 2)).unwrap(); // its commit block
    c.barrier();
    c.write(0, 0, &content(0, 3)).unwrap(); // the journal's block reused
    // Epoch 0 is written back and, before its block is overwritten in the cache, flushed (item 185: a flush that
    // failed later would otherwise lose the older version while epoch 1 reached the medium).
    let d = c.device();
    assert_eq!(d.flushes, 1, "epoch 0 written back and flushed before its block is overwritten");
    assert_eq!(d.volatile.len(), 0);
    assert_eq!(seq_of(0, &d.durable[..BS]), 1, "the older version went out first");
    c.flush().unwrap();
    assert_eq!(c.device().flushes, 3, "epoch 0 is on the disk before epoch 1 is written, and the last");
    assert_eq!(seq_of(0, &c.device().durable[..BS]), 3);
    assert_eq!(seq_of(1, &c.device().durable[BS..2 * BS]), 2);
}
