//! Reads in order: what the device is told of beforehand (`read_soon`), what it reads into the cache's own blocks
//! (`read_blocks`), and that neither ever gives a block older than its last write, or loses the block asked for.

use phai_block::{BlockDevice, Cache, Error, MemDisk};

/// Begins a read at `read_soon` as the trait allows: takes the bytes then, serves a later read from the same block with them, and
/// forgets them when one of them is written.
struct Early {
    disk: MemDisk,
    held: Option<(u64, Vec<u8>)>,
    told: Vec<(u64, u64)>,
    served: u64,
    /// Blocks no read may touch.
    bad: Option<u64>,
}

impl Early {
    fn new(blocks: u64) -> Early {
        let mut d = Early { disk: MemDisk::new(512, blocks), held: None, told: Vec::new(), served: 0, bad: None };
        for n in 0..blocks {
            d.disk.write(n, &[n as u8; 512]).unwrap();
        }
        d
    }
}

impl BlockDevice for Early {
    fn block_size(&self) -> usize {
        512
    }
    fn blocks(&self) -> u64 {
        self.disk.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        let n = (buf.len() / 512) as u64;
        if self.bad.is_some_and(|b| (lba..lba + n).contains(&b)) {
            return Err(Error::Io);
        }
        if let Some((at, b)) = self.held.take_if(|(at, b)| *at == lba && b.len() >= buf.len()) {
            assert_eq!(at, lba);
            self.served += 1;
            buf.copy_from_slice(&b[..buf.len()]);
            return Ok(());
        }
        self.disk.read(lba, buf)
    }
    fn read_soon(&mut self, lba: u64, blocks: u64) {
        assert!(blocks > 0 && lba + blocks <= self.blocks(), "{blocks} from {lba}");
        self.told.push((lba, blocks));
        let mut b = vec![0; blocks as usize * 512];
        self.disk.read(lba, &mut b).unwrap();
        self.held = Some((lba, b));
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
        let n = (buf.len() / 512) as u64;
        self.held.take_if(|(at, b)| lba < *at + (b.len() / 512) as u64 && *at < lba + n);
        self.disk.write(lba, buf)
    }
    fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}

fn whole(c: &mut Cache<Early>, from: u64, to: u64) {
    let mut b = [0u8; 512];
    for n in from..to {
        c.read(n, 0, &mut b).unwrap();
        assert_eq!(b, [n as u8; 512], "block {n}");
    }
    c.check().unwrap();
}

#[test]
fn the_run_after_is_told_only_when_reads_follow_each_other() {
    let mut c = Cache::new(Early::new(200), 64).unwrap();
    c.set_read_ahead(1, 8);
    for n in [50, 10, 90, 30] {
        whole(&mut c, n, n + 1);
    }
    assert!(c.device().told.is_empty(), "jumps: {:?}", c.device().told);
    whole(&mut c, 100, 200);
    let told = c.device().told.clone();
    // 1, 2, 4, 8 and then by eights, the last run as long as the disk still is.
    assert_eq!(told[0], (115, 8));
    assert!(told.windows(2).all(|w| w[1].0 == w[0].0 + w[0].1), "{told:?}");
    assert_eq!(told.last().map(|t| t.0 + t.1), Some(200), "never past the end");
    assert_eq!(c.device().served, told.len() as u64, "each was read from there");
}

#[test]
fn no_block_held_already_is_told_of() {
    let mut c = Cache::new(Early::new(100), 64).unwrap();
    c.set_read_ahead(1, 8);
    whole(&mut c, 20, 21);
    whole(&mut c, 0, 40);
    assert!(c.device().told.iter().all(|&(at, n)| !(at..at + n).contains(&20)), "{:?}", c.device().told);
}

/// Blocks told of and then written, by the cache's own write-back, are read as written.
#[test]
fn what_is_written_after_the_telling_is_what_is_read() {
    let mut c = Cache::new(Early::new(200), 32).unwrap();
    c.set_read_ahead(1, 8);
    whole(&mut c, 0, 8);
    let &(at, n) = c.device().told.last().expect("told of a run");
    c.write(at + 3, 0, &[0xEE; 512]).unwrap();
    c.flush().unwrap();
    while c.shrink(32) > 0 {}
    let mut b = [0u8; 512];
    for k in at..at + n {
        c.read(k, 0, &mut b).unwrap();
        assert_eq!(b, [if k == at + 3 { 0xEE } else { k as u8 }; 512], "block {k}");
    }
}

/// A block of the run ahead cannot be read: the asked one is given, and those before the bad one.
#[test]
fn a_bad_block_ahead_costs_only_itself() {
    let mut d = Early::new(100);
    d.bad = Some(30);
    let mut c = Cache::new(d, 64).unwrap();
    c.set_read_ahead(1, 8);
    whole(&mut c, 0, 30);
    let mut b = [0u8; 512];
    assert_eq!(c.read(30, 0, &mut b), Err(Error::Io));
    c.check().unwrap();
    whole(&mut c, 31, 100);
}

/// A device that reads the cache's blocks one by one, and stops in the middle: nothing half read stays.
#[test]
fn blocks_half_read_are_not_kept() {
    struct Half(MemDisk, u32);
    impl BlockDevice for Half {
        fn block_size(&self) -> usize {
            512
        }
        fn blocks(&self) -> u64 {
            self.0.blocks()
        }
        fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
            self.0.read(lba, buf)
        }
        fn read_blocks(&mut self, lba: u64, into: &mut [Box<[u8]>]) -> Result<(), Error> {
            let half = into.len() / 2;
            for (n, b) in into.iter_mut().enumerate().take(half) {
                self.0.read(lba + n as u64, b)?;
            }
            self.1 += 1;
            Err(if self.1 % 2 == 0 { Error::Io } else { Error::Timeout })
        }
        fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
            self.0.write(lba, buf)
        }
        fn flush(&mut self) -> Result<(), Error> {
            Ok(())
        }
    }
    let mut d = MemDisk::new(512, 64);
    (0..64).for_each(|n| d.write(n, &[n as u8 + 1; 512]).unwrap());
    let mut c = Cache::new(Half(d, 0), 16).unwrap();
    c.set_read_ahead(4, 4);
    let mut b = [0u8; 512];
    for n in 0..64 {
        // The whole device's trouble is told; the next try finds one block of the run bad, and reads the asked one alone.
        while c.read(n, 0, &mut b).is_err() {
            assert_eq!(c.cached(), c.stats().device_reads as usize - c.stats().evictions as usize);
        }
        assert_eq!(b, [n as u8 + 1; 512], "block {n}");
        c.check().unwrap();
    }
}
