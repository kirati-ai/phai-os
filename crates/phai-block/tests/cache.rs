//! The cache's behaviour: reads and writes through it, eviction least recently used first, the memory bound,
//! read-ahead, a failing device, and thousands of blocks without work that grows as the square of the count.

use std::collections::HashMap;
use std::time::Instant;

use phai_block::{BlockDevice, Cache, Error, MemDisk};

/// A large disk that stores only what was written; other blocks read as a pattern of their number.
struct Synth {
    blocks: u64,
    written: HashMap<u64, Vec<u8>>,
    fail_reads: bool,
    fail_writes: bool,
    fail_flush: bool,
    reads: u64,
}

impl Synth {
    fn new(blocks: u64) -> Synth {
        Synth { blocks, written: HashMap::new(), fail_reads: false, fail_writes: false, fail_flush: false, reads: 0 }
    }
}

fn pattern(lba: u64) -> Vec<u8> {
    (0..512).map(|i| (lba.wrapping_mul(131).wrapping_add(i) & 0xff) as u8).collect()
}

impl BlockDevice for Synth {
    fn block_size(&self) -> usize {
        512
    }
    fn blocks(&self) -> u64 {
        self.blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        phai_block::check_range(512, self.blocks, lba, buf.len())?;
        if self.fail_reads {
            return Err(Error::Io);
        }
        self.reads += 1;
        for (k, chunk) in buf.chunks_mut(512).enumerate() {
            let l = lba + k as u64;
            chunk.copy_from_slice(self.written.get(&l).map_or(pattern(l), |b| b.clone()).as_slice());
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
        phai_block::check_range(512, self.blocks, lba, buf.len())?;
        if self.fail_writes {
            return Err(Error::Io);
        }
        for (k, chunk) in buf.chunks(512).enumerate() {
            self.written.insert(lba + k as u64, chunk.to_vec());
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Error> {
        if self.fail_flush { Err(Error::Timeout) } else { Ok(()) }
    }
}

#[test]
fn reads_and_writes_through_the_cache() {
    let mut c = Cache::new(MemDisk::new(512, 100), 16).unwrap();
    c.write_bytes(1010, b"hello, block layer").unwrap();
    let mut b = [0u8; 18];
    c.read_bytes(1010, &mut b).unwrap();
    assert_eq!(&b, b"hello, block layer", "across the boundary of blocks 1 and 2");
    assert_eq!(&c.device().bytes()[1010..1028], &[0; 18], "not on the device before a flush");
    assert_eq!(c.dirty(), 2);
    c.flush().unwrap();
    assert_eq!(&c.device().bytes()[1010..1028], b"hello, block layer");
    assert_eq!(c.dirty(), 0);
    c.check().unwrap();
}

#[test]
fn ranges_are_checked() {
    let mut c = Cache::new(MemDisk::new(512, 10), 4).unwrap();
    let mut b = [0u8; 4];
    assert_eq!(c.read(10, 0, &mut b), Err(Error::OutOfRange));
    assert_eq!(c.read(9, 510, &mut b), Err(Error::BadLength));
    assert_eq!(c.read(9, usize::MAX, &mut b), Err(Error::BadLength));
    assert_eq!(c.write(u64::MAX, 0, &b), Err(Error::OutOfRange));
    assert_eq!(c.read_bytes(5118, &mut b), Err(Error::OutOfRange));
    assert_eq!(c.write_bytes(u64::MAX - 1, &b), Err(Error::OutOfRange));
    assert_eq!(c.read_bytes(5116, &mut b), Ok(()));
    struct Odd;
    impl BlockDevice for Odd {
        fn block_size(&self) -> usize {
            700
        }
        fn blocks(&self) -> u64 {
            1
        }
        fn read(&mut self, _: u64, _: &mut [u8]) -> Result<(), Error> {
            Ok(())
        }
        fn write(&mut self, _: u64, _: &[u8]) -> Result<(), Error> {
            Ok(())
        }
        fn flush(&mut self) -> Result<(), Error> {
            Ok(())
        }
    }
    assert!(matches!(Cache::new(Odd, 4), Err(Error::Device)), "a block size that is not a power of two");
    assert!(matches!(Cache::new(MemDisk::new(512, 1), 0), Err(Error::NoRoom)));
}

#[test]
fn eviction_takes_the_least_recently_used() {
    let mut c = Cache::new(Synth::new(1000), 4).unwrap();
    c.set_read_ahead(1, 1);
    let mut b = [0u8; 1];
    for lba in [1, 2, 3, 4] {
        c.read(lba, 0, &mut b).unwrap();
    }
    c.read(1, 0, &mut b).unwrap(); // 1 is used again: 2 is now the oldest
    c.read(5, 0, &mut b).unwrap();
    let reads = c.device().reads;
    c.read(1, 0, &mut b).unwrap();
    assert_eq!(c.device().reads, reads, "1 stayed");
    c.read(2, 0, &mut b).unwrap();
    assert_eq!(c.device().reads, reads + 1, "2 was evicted");
    assert_eq!(c.cached(), 4);
    c.check().unwrap();
}

#[test]
fn dirty_blocks_are_written_back_when_the_cache_is_full() {
    let mut c = Cache::new(Synth::new(1000), 8).unwrap();
    for lba in 0..100u64 {
        c.write(lba * 3, 0, &[lba as u8; 512]).unwrap();
        assert!(c.cached() <= 8);
        c.check().unwrap();
    }
    c.flush().unwrap();
    for lba in 0..100u64 {
        assert_eq!(c.device().written[&(lba * 3)], vec![lba as u8; 512]);
    }
}

#[test]
fn read_ahead_grows_on_sequential_reads_only() {
    let mut c = Cache::new(Synth::new(100_000), 1024).unwrap();
    c.set_read_ahead(1, 64);
    let mut b = [0u8; 512];
    for lba in 0..4000 {
        c.read(lba, 0, &mut b).unwrap();
        assert_eq!(b.as_slice(), pattern(lba).as_slice());
    }
    let seq = c.stats().device_reads;
    assert!(seq < 4000 / 64 + 10, "sequential: {seq} device reads for 4000 blocks");
    let mut c = Cache::new(Synth::new(100_000), 1024).unwrap();
    c.set_read_ahead(1, 64);
    let mut x = 12345u64;
    for _ in 0..2000 {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        c.read((x >> 20) % 100_000, 0, &mut b).unwrap();
    }
    assert!(c.stats().read_ahead_blocks < 100, "random reads read ahead little: {}", c.stats().read_ahead_blocks);
    // Never past the disk's end, never over a cached block.
    let mut c = Cache::new(Synth::new(10), 64).unwrap();
    c.set_read_ahead(64, 64);
    c.read(5, 0, &mut b).unwrap();
    c.read(9, 0, &mut b).unwrap();
    assert_eq!(c.stats().device_reads, 1);
    c.read(0, 0, &mut b).unwrap();
    assert_eq!(c.stats().read_ahead_blocks, 4 + 4, "0..5 stops at the cached 5");
    c.check().unwrap();
}

#[test]
fn a_failing_device_is_an_error_and_loses_nothing() {
    let mut c = Cache::new(Synth::new(100), 4).unwrap();
    let mut b = [0u8; 8];
    c.device_mut().fail_reads = true;
    assert_eq!(c.read(1, 0, &mut b), Err(Error::Io));
    assert_eq!(c.write(2, 0, &b), Err(Error::Io), "a partial write needs a read");
    assert_eq!(c.cached(), 0);
    c.device_mut().fail_reads = false;
    for lba in 0..4 {
        c.write(lba, 0, &[7; 512]).unwrap();
    }
    c.device_mut().fail_writes = true;
    assert_eq!(c.write(10, 0, &[8; 512]), Err(Error::Io), "no room without writing back");
    assert_eq!(c.flush(), Err(Error::Io));
    assert_eq!(c.dirty(), 4, "still dirty");
    c.check().unwrap();
    c.device_mut().fail_writes = false;
    c.device_mut().fail_flush = true;
    assert_eq!(c.flush(), Err(Error::Timeout));
    c.device_mut().fail_flush = false;
    c.flush().unwrap();
    for lba in 0..4 {
        assert_eq!(c.device().written[&lba], vec![7; 512]);
    }
    c.check().unwrap();
}

/// Thousands of blocks: a cache of 8,192 over a million-block disk, 200,000 mixed operations. The time is
/// written down; work that grew as the square of the count would take minutes.
#[test]
fn thousands_of_blocks() {
    let t = Instant::now();
    let mut c = Cache::new(Synth::new(1_000_000), 8192).unwrap();
    let mut x = 99u64;
    let mut b = [0u8; 64];
    for i in 0..200_000u64 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let lba = if x % 3 == 0 { x % 1_000_000 } else { (x >> 8) % 20_000 };
        if x % 5 == 0 {
            c.write(lba, (x % 448) as usize, &b).unwrap();
        } else {
            c.read(lba, 0, &mut b).unwrap();
        }
        if i % 10_000 == 0 {
            c.barrier();
        }
        assert!(c.cached() <= 8192);
    }
    c.flush().unwrap();
    c.check().unwrap();
    let ms = t.elapsed().as_millis();
    println!("200,000 operations over 8,192 cached blocks: {ms} ms, {:?}", c.stats());
    assert!(ms < 20_000, "{ms} ms");
}

/// ค5.10: the machine is short of memory: clean blocks give theirs back, the oldest first, dirty ones stay, and what was
/// written is still there after; the cache fills again to its capacity and no further.
#[test]
fn shrink_gives_clean_blocks_back_and_keeps_the_dirty() {
    let mut c = Cache::new(Synth::new(1000), 16).unwrap();
    c.set_read_ahead(1, 1);
    let mut b = [0u8; 512];
    for l in 0..12 {
        c.read(l, 0, &mut b).unwrap();
    }
    for l in 100..104 {
        c.write(l, 0, &[7; 512]).unwrap();
    }
    assert_eq!((c.cached(), c.dirty()), (16, 4));
    assert_eq!(c.shrink(5), 5);
    c.check().unwrap();
    let before = c.device().reads;
    c.read(5, 0, &mut b).unwrap(); // kept: 0 to 4 were the oldest
    assert_eq!(c.device().reads, before);
    c.read(4, 0, &mut b).unwrap();
    assert_eq!((c.device().reads, &b[..]), (before + 1, &pattern(4)[..]));
    assert_eq!(c.shrink(usize::MAX), 8);
    assert_eq!((c.cached(), c.dirty()), (4, 4));
    c.check().unwrap();
    c.flush().unwrap();
    assert_eq!(c.shrink(usize::MAX), 4);
    c.check().unwrap();
    for l in 100..104 {
        c.read(l, 0, &mut b).unwrap();
        assert_eq!(b, [7; 512]);
    }
    for l in 200..300 {
        c.read(l, 0, &mut b).unwrap();
        c.check().unwrap();
    }
    assert_eq!(c.cached(), 16);
}

/// A read of many blocks at a place no read was before: one device read, not one for each block (2026-12-27: 16 for 64 KiB), and as much again.
#[test]
fn a_long_read_after_a_jump_is_one_device_read() {
    let mut c = Cache::new(Synth::new(100_000), 1024).unwrap();
    c.set_read_ahead(1, 128);
    let mut b = [0u8; 16 * 512];
    for (k, at) in [5_000u64, 90_000, 200, 41_000].into_iter().enumerate() {
        c.read_bytes(at * 512, &mut b).unwrap();
        assert!((0..16).all(|n| b[n * 512..][..512] == pattern(at + n as u64)[..]));
        assert_eq!((c.stats().device_reads, c.stats().read_ahead_blocks), (k as u64 + 1, 31 * (k as u64 + 1)));
    }
    // From the middle of one block to the middle of another; the disk's end; more than half the cache.
    c.read_bytes(60_000 * 512 + 100, &mut b[..1000]).unwrap();
    assert_eq!(c.stats().device_reads, 5);
    assert_eq!((c.cached(), &b[..412]), (4 * 32 + 6, &pattern(60_000)[100..]));
    c.read_bytes((100_000 - 16) * 512, &mut b).unwrap();
    assert_eq!((c.stats().device_reads, c.read_bytes((100_000 - 15) * 512, &mut b)), (6, Err(Error::OutOfRange)));
    let mut few = Cache::new(Synth::new(1000), 3).unwrap();
    few.read_bytes(0, &mut b).unwrap();
    assert!((0..16).all(|n| b[n * 512..][..512] == pattern(n as u64)[..]) && few.cached() <= 3);
    c.check().unwrap();
    few.check().unwrap();
}
