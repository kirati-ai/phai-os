//! What the disk will not take, memory that is not there, and a table that is not the disk's own (docs/kernel-desk-review.md,
//! 69549ba4's W1 to W3, and X1 and X2; the first of them by desk-cve).

use phai_block::{BlockDevice, Cache, Error, MemDisk, RUN_BYTES, TRIES, check_range, gpt, mbr, table};
use std::alloc::Layout;
use std::cell::Cell;

#[path = "../../phai-watched/src/scarce.rs"]
mod scarce;

// Memory as a kernel's when it is short: on the thread that says so, no piece above `MOST` bytes is given.
thread_local!(static MOST: Cell<usize> = const { Cell::new(usize::MAX) });

#[global_allocator]
static A: scarce::Scarce = scarce::Scarce(|l: Layout, wanted| !wanted || MOST.try_with(|m| l.size() <= m.get()).unwrap_or(true));

fn with_at_most<R>(bytes: usize, f: impl FnOnce() -> R) -> R {
    MOST.with(|m| m.set(bytes));
    let r = f();
    MOST.with(|m| m.set(usize::MAX));
    r
}

struct Dev {
    d: MemDisk,
    most: usize,
    bad: Vec<u64>,
    bad_read: Option<u64>,
    /// Writes (flushes) still to fail, whatever they are.
    fail: usize,
    fail_flush: usize,
    why: Error,
    writes: usize,
    /// It takes an epoch in one stream; how many it took.
    streams: Option<usize>,
}

fn dev(bs: usize, blocks: u64) -> Dev {
    Dev { d: MemDisk::new(bs, blocks), most: 0, bad: vec![], bad_read: None, fail: 0, fail_flush: 0, why: Error::Io, writes: 0, streams: None }
}

impl BlockDevice for Dev {
    fn block_size(&self) -> usize {
        self.d.block_size()
    }
    fn blocks(&self) -> u64 {
        self.d.blocks()
    }
    fn read(&mut self, lba: u64, b: &mut [u8]) -> Result<(), Error> {
        self.most = self.most.max(b.len());
        let n = check_range(self.block_size(), self.blocks(), lba, b.len())?;
        if self.bad_read.is_some_and(|x| (lba..lba + n).contains(&x)) {
            return Err(Error::Io);
        }
        self.d.read(lba, b)
    }
    fn write(&mut self, lba: u64, b: &[u8]) -> Result<(), Error> {
        self.most = self.most.max(b.len());
        self.writes += 1;
        let n = check_range(self.block_size(), self.blocks(), lba, b.len())?;
        if self.fail > 0 || self.bad.iter().any(|x| (lba..lba + n).contains(x)) {
            self.fail = self.fail.saturating_sub(1);
            return Err(self.why);
        }
        self.d.write(lba, b)
    }
    fn write_gathered<'a>(&mut self, n: usize, piece: &dyn Fn(usize) -> (u64, &'a [u8])) -> Option<Result<(), Error>> {
        *self.streams.as_mut()? += 1;
        assert!((1..n).all(|k| piece(k - 1).0 < piece(k).0), "in rising order");
        // Those after a bad one are written all the same, as by a disk that has many under way.
        Some((0..n).fold(Ok(()), |r, k| r.and(self.write(piece(k).0, piece(k).1))))
    }
    fn flush(&mut self) -> Result<(), Error> {
        if self.fail_flush > 0 {
            self.fail_flush -= 1;
            return Err(self.why);
        }
        Ok(())
    }
}

fn on(c: &Cache<Dev>, n: usize) -> u8 {
    c.device().d.bytes()[n * c.block_size()]
}

#[test]
fn w1_one_run_is_bounded_by_bytes() {
    for bs in [512, 4096, 65536, 1 << 20] {
        let mut c = Cache::new(dev(bs, 256), 256).unwrap();
        for n in 0..256 {
            c.write(n, 0, &vec![1; bs]).unwrap();
        }
        c.flush().unwrap();
        assert!(c.device().most <= RUN_BYTES, "{bs}: one buffer of {} bytes", c.device().most);
        while c.shrink(1000) > 0 {}
        let mut b = [0];
        for n in 0..256 {
            c.read(n, 0, &mut b).unwrap();
            assert_eq!(b, [1]);
        }
        assert!(c.device().most <= RUN_BYTES);
        c.check().unwrap();
    }
}

/// Only small pieces are left when the write-back and the reads come: they go on, block by block.
#[test]
fn w1_no_memory_for_a_run_is_no_end() {
    for most in [40_000, 5_000] {
        let mut c = Cache::new(dev(4096, 4096), 2048).unwrap();
        for n in 0..1024 {
            c.write(n, 0, &[n as u8; 4096]).unwrap();
        }
        with_at_most(most, || c.flush()).unwrap();
        assert!(c.device().most <= most);
        while c.shrink(1000) > 0 {}
        with_at_most(most, || {
            let mut b = [0; 4096];
            for n in 0..1024 {
                c.read(n, 0, &mut b).unwrap();
                assert_eq!(b, [n as u8; 4096]);
            }
        });
        c.check().unwrap();
    }
}

/// The table of slots cannot grow, or there is no block at all: the blocks held serve in turn, and with none, an error.
#[test]
fn w1_a_table_that_cannot_grow_is_no_end() {
    let mut c = Cache::new(dev(4096, 4096), 4096).unwrap();
    with_at_most(20_000, || {
        for n in 0..4096 {
            c.write(n, 0, &[n as u8; 4096]).unwrap();
        }
        c.flush().unwrap();
    });
    assert!(c.cached() < 4096);
    c.check().unwrap();
    assert!((0..4096).all(|n| on(&c, n) == n as u8));
    let mut c = Cache::new(dev(4096, 16), 4).unwrap();
    assert_eq!(with_at_most(4095, || c.write(0, 0, &[1; 4096])), Err(Error::NoRoom));
    assert_eq!(with_at_most(4095, || c.read(0, 0, &mut [0])), Err(Error::NoRoom));
    c.write(0, 0, &[1; 4096]).unwrap();
    c.check().unwrap();
}

#[test]
fn w2_one_bad_block_keeps_no_other_off_the_disk() {
    let mut c = Cache::new(Dev { bad: vec![10], ..dev(4096, 512) }, 256).unwrap();
    // Neighbours of the bad one too, in one run with it.
    for n in 0..100 {
        c.write(n, 0, &[7; 4096]).unwrap();
    }
    c.barrier();
    c.write(201, 0, &[7; 4096]).unwrap();
    for t in 1..=u64::from(TRIES) {
        assert_eq!(c.flush(), Err(Error::Io));
        assert!((0..100).all(|n| (on(&c, n) == 7) == (n != 10)), "try {t}");
        let last = t == u64::from(TRIES);
        assert_eq!((c.dirty(), c.stats().lost, on(&c, 201)), if last { (0, 1, 7) } else { (2, 0, 0) }, "try {t}");
        c.check().unwrap();
    }
    assert_eq!(c.flush(), Ok(()));
    // What is read there is what the disk has.
    let mut b = [1];
    c.read(10, 0, &mut b).unwrap();
    assert_eq!(b, [0]);
}

/// A fault that passes loses nothing and keeps the order.
#[test]
fn w2_a_passing_fault_loses_nothing() {
    for (fail, fail_flush) in [(2, 0), (0, 2), (1, 1)] {
        let mut c = Cache::new(Dev { fail, fail_flush, ..dev(4096, 64) }, 32).unwrap();
        c.write(1, 0, &[1; 4096]).unwrap();
        c.barrier();
        c.write(2, 0, &[2; 4096]).unwrap();
        let mut n = 0;
        while c.flush().is_err() {
            n += 1;
            c.check().unwrap();
            assert!(on(&c, 2) == 0 || on(&c, 1) == 1);
        }
        assert!((1..4).contains(&n));
        assert_eq!((on(&c, 1), on(&c, 2), c.stats().lost, c.dirty()), (1, 2, 0, 0));
    }
}

/// A disk whose flushes always fail holds nothing for ever either; what it took stays, clean.
#[test]
fn w2_flushes_that_always_fail_end_too() {
    let mut c = Cache::new(Dev { fail_flush: usize::MAX, ..dev(4096, 64) }, 32).unwrap();
    for n in 0..20 {
        c.write(n, 0, &[9; 4096]).unwrap();
    }
    let mut n = 0;
    while c.dirty() > 0 {
        assert!(c.flush().is_err());
        c.check().unwrap();
        n += 1;
        assert!(n <= TRIES);
    }
    assert_eq!((c.stats().lost, c.cached()), (20, 20));
}

/// The device's own end is told at once: not one request more for each block, and nothing given up by the cache.
#[test]
fn w2_a_dead_device_is_asked_once() {
    for why in [Error::Timeout, Error::Device] {
        let mut c = Cache::new(Dev { fail: usize::MAX, why, ..dev(4096, 512) }, 256).unwrap();
        for n in 0..200 {
            c.write(n, 0, &[7; 4096]).unwrap();
        }
        for _ in 0..10 {
            assert_eq!(c.flush(), Err(why));
        }
        assert_eq!((c.device().writes, c.dirty(), c.stats().lost), (10, 200, 0));
        c.check().unwrap();
        assert_eq!(c.forget(), 200);
    }
}

/// A cache full of dirty blocks, one of them bad: another's write still finds room, and the loss is counted.
#[test]
fn w2_a_bad_block_does_not_refuse_the_others_writes() {
    let mut c = Cache::new(Dev { bad: vec![3], ..dev(4096, 512) }, 8).unwrap();
    for n in 0..500 {
        c.write(n, 0, &[5; 4096]).unwrap();
        c.check().unwrap();
    }
    // Given up long before, and no write said so: the flush does, once.
    assert_eq!((c.stats().lost, c.flush(), c.flush()), (1, Err(Error::Io), Ok(())));
    assert!((0..500).all(|n| (on(&c, n) == 5) == (n != 3)));
    assert!(c.stats().lost == 1 && c.stats().write_errors >= u64::from(TRIES));
}

/// One place that cannot be read keeps none of the good ones before it from being read (desk-cve's X2).
#[test]
fn a_bad_block_read_ahead_does_not_fail_the_good_one() {
    let mut c = Cache::new(Dev { bad_read: Some(100), ..dev(4096, 512) }, 256).unwrap();
    let mut b = [0; 4096];
    let failed: Vec<u64> = (0..512).filter(|&n| c.read(n, 0, &mut b).is_err()).collect();
    assert_eq!(failed, [100]);
    c.check().unwrap();
}

/// Random writes, barriers, reads and shrinks on a disk with bad places and passing faults: every block that can be written
/// holds its last contents at the end, what is read is what was written, and the cache agrees with itself.
#[test]
fn w2_fuzz() {
    let rounds = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|x| x.parse().ok()).unwrap_or(60u64);
    for seed in 1..=rounds {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut r = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % n
        };
        let bad: Vec<u64> = (0..r(4)).map(|_| r(64)).collect();
        let streams = (seed % 2 == 0).then_some(0);
        let mut c = Cache::new(Dev { bad: bad.clone(), streams, ..dev(512, 64) }, 2 + r(30) as usize).unwrap();
        let mut want = [0u8; 64];
        // Written with an answer of Ok, and not refused since: what the cache must give back.
        for step in 0..600 {
            let n = r(64);
            match r(12) {
                0 => c.barrier(),
                1 => {
                    let _ = c.flush();
                }
                2 => c.device_mut().fail = r(3) as usize,
                3 => c.device_mut().fail_flush = r(2) as usize,
                4 => {
                    c.shrink(r(5) as usize);
                }
                5..8 => {
                    let mut b = [0];
                    if c.read(n, 0, &mut b).is_ok() && !bad.contains(&n) {
                        assert_eq!(b[0], want[n as usize], "seed {seed} step {step} block {n}");
                    }
                }
                _ => {
                    let v = r(255) as u8 + 1;
                    if c.write(n, 0, &[v; 512]).is_ok() {
                        want[n as usize] = v;
                    }
                }
            }
            c.check().unwrap_or_else(|e| panic!("seed {seed} step {step}: {e}"));
            if c.stats().lost > 0 {
                // Given up: the disk's contents count from here.
                for k in 0..64 {
                    let mut b = [0];
                    if c.read(k, 0, &mut b).is_ok() {
                        want[k as usize] = b[0];
                    }
                }
            }
        }
        (c.device_mut().fail, c.device_mut().fail_flush) = (0, 0);
        let mut n = 0;
        while c.flush().is_err() {
            n += 1;
            assert!(n <= 64 * u32::from(TRIES), "seed {seed}: never written");
        }
        for k in (0..64).filter(|k| !bad.contains(k)) {
            assert_eq!(on(&c, k as usize), want[k as usize], "seed {seed}: block {k}");
        }
    }
}

fn part(name: &str, first: u64, last: u64, id: u8) -> gpt::Partition {
    gpt::Partition { type_guid: gpt::Guid([1; 16]), unique_guid: gpt::Guid([id; 16]), first_lba: first, last_lba: last, attributes: 0, name: name.into() }
}

/// A disk partitioned again with an MBR by a tool that left the old GPT in place: the old table is not offered.
#[test]
fn w3_a_gpt_counts_only_behind_its_protective_mbr() {
    let mut d = MemDisk::new(512, 65536);
    let w = gpt::write(512, 65536, gpt::Guid([9; 16]), &[part("old", 2048, 40000, 2)], &[]).unwrap();
    d.write(0, &w.start).unwrap();
    d.write(w.end_lba, &w.end).unwrap();
    let (kind, p) = table::read(&mut d);
    assert_eq!((kind, p.len(), p[0].number, p[0].first, p[0].blocks, p[0].name.as_str()), ("GPT, both copies whole", 1, 1, 2048, 37953, "old"));
    let mut s = vec![0u8; 512];
    s[446 + 4] = 0x83;
    s[446 + 8..446 + 12].copy_from_slice(&4096u32.to_le_bytes());
    s[446 + 12..446 + 16].copy_from_slice(&50000u32.to_le_bytes());
    s[510] = 0x55;
    s[511] = 0xAA;
    d.write(0, &s).unwrap();
    assert_eq!(mbr::read(&mut d).unwrap().partitions[0].first, 4096);
    let (kind, p) = table::read(&mut d);
    assert!(kind.starts_with("MBR"), "{kind}");
    assert_eq!((p.len(), p[0].first, p[0].blocks), (1, 4096, 50000));
    // Block 0 wiped: neither table.
    d.write(0, &[0; 512]).unwrap();
    assert_eq!(table::read(&mut d).1, []);
}

/// A long read over a place that cannot be read fails, and costs the disk a read for each block at the most and one for the run,
/// not a run again for each.
#[test]
fn a_long_read_over_a_bad_block_asks_no_more_than_once_for_each() {
    let mut c = Cache::new(Dev { bad_read: Some(100), ..dev(512, 512) }, 512).unwrap();
    let mut b = vec![0; 128 * 512];
    assert_eq!(c.read_bytes(0, &mut b), Err(Error::Io));
    assert_eq!((c.stats().device_reads, c.cached()), (100, 100));
    c.read_bytes(0, &mut b[..100 * 512]).unwrap();
    c.read_bytes(101 * 512, &mut b[..27 * 512]).unwrap();
    assert!(c.stats().device_reads <= 127);
    c.check().unwrap();
}

/// A device that takes an epoch in one stream: every epoch by itself, a bad place in the middle told from its neighbours,
/// a device that ends keeps every block for later, and a flush that is refused brings all of them back.
#[test]
fn an_epoch_goes_in_one_stream() {
    let mut c = Cache::new(Dev { streams: Some(0), bad: vec![700], ..dev(512, 1024) }, 1024).unwrap();
    let fill = |c: &mut Cache<Dev>, v: u8| {
        for n in 0..500 {
            c.write(n, 0, &[v; 512]).unwrap();
        }
    };
    fill(&mut c, 1);
    c.barrier();
    fill(&mut c, 2);
    c.write(900, 0, &[2; 512]).unwrap();
    c.flush().unwrap();
    assert_eq!(c.device().streams, Some(2), "the older epoch leaves whole before it is written over, then the newer: a stream each");
    assert!((0..500).all(|n| on(&c, n) == 2) && on(&c, 900) == 2);
    for n in 690..710 {
        c.write(n, 0, &[3; 512]).unwrap();
    }
    while c.flush().is_err() {}
    assert!((690..710).all(|n| (on(&c, n) == 3) == (n != 700)) && c.stats().lost == 1);
    for (fail, fail_flush, why) in [(1, 0, Error::Timeout), (0, 1, Error::Io), (1, 1, Error::Io)] {
        fill(&mut c, 4);
        (c.device_mut().fail, c.device_mut().fail_flush, c.device_mut().why) = (fail, fail_flush, why);
        while c.flush().is_err() {}
        c.check().unwrap();
        assert!((0..500).all(|n| on(&c, n) == 4) && c.dirty() == 0 && c.stats().lost == 1);
        fill(&mut c, 5);
        c.flush().unwrap();
    }
}
