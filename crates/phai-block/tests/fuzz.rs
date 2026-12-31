//! The cache under random calls and a device that fails at random (reads, writes, flushes): nothing panics,
//! the cache agrees with itself after every call (`Cache::check`), every read gives what the last successful
//! write put there (but for a block given up), and once the device is well again one flush puts all of it on the disk. A deterministic
//! xorshift; PHAI_FUZZ_ROUNDS gives the calls (default 20,000).

use std::collections::HashMap;

use phai_block::{BlockDevice, Cache, Error, MemDisk};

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

struct Flaky {
    disk: MemDisk,
    odds: u64,
    seed: u64,
    /// Read when the cache said it is likely to ask, until it is written.
    early: Option<(u64, Vec<u8>)>,
}

impl Flaky {
    fn fails(&mut self) -> bool {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.odds != 0 && self.seed % self.odds == 0
    }
}

impl BlockDevice for Flaky {
    fn block_size(&self) -> usize {
        self.disk.block_size()
    }
    fn blocks(&self) -> u64 {
        self.disk.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        if self.fails() {
            return Err(Error::Io);
        }
        match self.early.take() {
            Some((at, b)) if at == lba && b.len() == buf.len() => {
                buf.copy_from_slice(&b);
                Ok(())
            }
            _ => self.disk.read(lba, buf),
        }
    }
    fn read_soon(&mut self, lba: u64, blocks: u64) {
        let mut b = vec![0; blocks as usize * self.block_size()];
        self.disk.read(lba, &mut b).unwrap();
        self.early = Some((lba, b));
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
        if self.fails() {
            return Err(Error::Io);
        }
        let bs = self.block_size();
        self.early.take_if(|(at, b)| lba < *at + (b.len() / bs) as u64 && *at < lba + (buf.len() / bs) as u64);
        self.disk.write(lba, buf)
    }
    fn flush(&mut self) -> Result<(), Error> {
        if self.fails() {
            return Err(Error::Timeout);
        }
        Ok(())
    }
}

#[test]
fn random_calls_on_a_flaky_device() {
    let rounds: usize = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(20_000);
    let mut r = Rng(0xDEAD_BEEF_1234_5678);
    for bs in [512usize, 4096] {
        let blocks = 200u64;
        let size = blocks * bs as u64;
        let mut c = Cache::new(Flaky { disk: MemDisk::new(bs, blocks), odds: 7, seed: 77, early: None }, 1 + r.below(24) as usize).unwrap();
        c.set_read_ahead(1, 1 + r.below(16));
        let mut model: HashMap<u64, u8> = HashMap::new();
        let mut lost = 0;
        for _ in 0..rounds {
            let pos = if r.below(20) == 0 { r.next() } else { r.below(size + 10) };
            let cap = if r.below(10) == 0 { 3 * bs as u64 } else { 64 };
            let len = r.below(cap) as usize;
            match r.below(10) {
                0 => c.barrier(),
                1 if r.below(3) == 0 => {
                    let (n, had) = (r.below(9) as usize, c.cached());
                    let gone = c.shrink(n);
                    assert!(gone <= n && c.cached() == had - gone);
                }
                1 => {
                    let _ = c.flush();
                }
                2..=5 => {
                    let byte = r.next() as u8;
                    let data = vec![byte; len];
                    // A call across blocks may stop after some of them: the model takes each block's part alone.
                    let bsu = bs as u64;
                    let mut p = pos;
                    let end = pos.checked_add(len as u64);
                    if end.is_none_or(|e| e > size) {
                        assert_eq!(c.write_bytes(pos, &data), Err(Error::OutOfRange));
                        continue;
                    }
                    let end = end.unwrap();
                    while p < end {
                        let n = (bsu - p % bsu).min(end - p);
                        match c.write(p / bsu, (p % bsu) as usize, &data[..n as usize]) {
                            Ok(()) => (p..p + n).for_each(|q| {
                                model.insert(q, byte);
                            }),
                            Err(e) => assert!(matches!(e, Error::Io | Error::Timeout), "{e:?}"),
                        }
                        p += n;
                    }
                }
                _ => {
                    let mut buf = vec![0u8; len];
                    match c.read_bytes(pos, &mut buf) {
                        Ok(()) => {
                            for (i, b) in buf.iter().enumerate() {
                                assert_eq!(*b, *model.get(&(pos + i as u64)).unwrap_or(&0));
                            }
                        }
                        Err(e) => assert!(matches!(e, Error::Io | Error::Timeout | Error::OutOfRange), "{e:?}"),
                    }
                }
            }
            c.check().unwrap();
            // A block the device refused four times over is given up: what the disk has there counts from here.
            if c.stats().lost != lost {
                let most = c.stats().lost - lost;
                lost = c.stats().lost;
                c.device_mut().odds = 0;
                let mut now = vec![0u8; size as usize];
                c.read_bytes(0, &mut now).unwrap();
                let differ: std::collections::BTreeSet<u64> = (0..size).filter(|i| now[*i as usize] != *model.get(i).unwrap_or(&0)).map(|i| i / bs as u64).collect();
                assert!(differ.len() as u64 <= most, "{differ:?} changed, {most} given up");
                model = (0..size).zip(now).collect();
                c.device_mut().odds = 7;
            }
            assert!(c.cached() <= c.capacity());
        }
        c.device_mut().odds = 0;
        // The first may still have to tell of one given up before.
        let first = c.flush();
        println!("{lost} given up; first flush {first:?}");
        assert!(first.is_ok() || lost > 0, "{first:?}, and nothing was given up");
        assert_eq!(c.stats().lost, lost);
        c.flush().unwrap();
        assert!(lost < rounds as u64 / 100, "{lost} given up");
        let disk = c.device().disk.bytes();
        for (i, b) in disk.iter().enumerate() {
            assert_eq!(*b, *model.get(&(i as u64)).unwrap_or(&0), "byte {i} after the last flush");
        }
    }
}
