//! What the tests share: a sparse device in memory (blocks never written, or written as zeros, hold nothing),
//! with failures on demand; a deterministic xorshift generator; and volumes of each kind made by phai-fat's mkfs.

#![allow(dead_code)]

use std::collections::BTreeMap;

use phai_fat::*;

pub const T0: Timestamp = Timestamp::new(2026, 12, 20, 10, 30, 0);

#[derive(Clone, Default)]
pub struct MemDev {
    pub blocks: BTreeMap<u64, Box<[u8; 512]>>,
    pub count: u64,
    /// Fail every read or write after this many more (None: never).
    pub fail_after: Option<u64>,
}

impl MemDev {
    pub fn new(count: u64) -> MemDev {
        MemDev { blocks: BTreeMap::new(), count, fail_after: None }
    }
    fn tick(&mut self) -> std::result::Result<(), IoError> {
        if let Some(n) = self.fail_after.as_mut() {
            if *n == 0 {
                return Err(IoError);
            }
            *n -= 1;
        }
        Ok(())
    }
    pub fn byte(&self, at: u64) -> u8 {
        self.blocks.get(&(at / 512)).map_or(0, |b| b[(at % 512) as usize])
    }
    pub fn set_byte(&mut self, at: u64, v: u8) {
        let b = self.blocks.entry(at / 512).or_insert_with(|| Box::new([0; 512]));
        b[(at % 512) as usize] = v;
    }
}

impl BlockDevice for MemDev {
    fn blocks(&self) -> u64 {
        self.count
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        self.tick()?;
        let n = (buf.len() / 512) as u64;
        if lba.checked_add(n).is_none_or(|e| e > self.count) {
            return Err(IoError);
        }
        for (i, chunk) in buf.chunks_mut(512).enumerate() {
            match self.blocks.get(&(lba + i as u64)) {
                Some(b) => chunk.copy_from_slice(&b[..]),
                None => chunk.fill(0),
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        self.tick()?;
        let n = (buf.len() / 512) as u64;
        if lba.checked_add(n).is_none_or(|e| e > self.count) {
            return Err(IoError);
        }
        for (i, chunk) in buf.chunks(512).enumerate() {
            let k = lba + i as u64;
            if chunk.iter().all(|&b| b == 0) {
                self.blocks.remove(&k);
            } else {
                let mut b = Box::new([0u8; 512]);
                b.copy_from_slice(chunk);
                self.blocks.insert(k, b);
            }
        }
        Ok(())
    }
    fn write_zeros(&mut self, lba: u64, count: u64) -> std::result::Result<(), IoError> {
        self.tick()?;
        if lba.checked_add(count).is_none_or(|e| e > self.count) {
            return Err(IoError);
        }
        let keys: Vec<u64> = self.blocks.range(lba..lba + count).map(|(&k, _)| k).collect();
        for k in keys {
            self.blocks.remove(&k);
        }
        Ok(())
    }
}

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    pub fn chance(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

pub fn rounds(default: usize) -> usize {
    std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(default)
}

/// A fresh volume of `kind` on a device of `blocks` blocks.
pub fn volume(kind: FatType, blocks: u64, spc: Option<u8>) -> MemDev {
    let mut d = MemDev::new(blocks);
    let g = mkfs(&mut d, &MkfsOptions { fat_type: Some(kind), sectors_per_cluster: spc, ..MkfsOptions::default() })
        .expect("mkfs");
    assert_eq!(g.fat_type, kind);
    d
}

/// The three kinds, small: FAT12 (1 MiB), FAT16 (16 MiB, 2 KiB clusters... 4 sectors), FAT32 (40 MiB, 512-byte clusters).
pub fn kinds() -> Vec<(FatType, MemDev)> {
    vec![
        (FatType::Fat12, volume(FatType::Fat12, 2048, Some(1))),
        (FatType::Fat16, volume(FatType::Fat16, 32768, Some(4))),
        (FatType::Fat32, volume(FatType::Fat32, 70000, Some(1))),
    ]
}

pub fn mount(d: MemDev) -> Fs<MemDev> {
    Fs::mount(d, Options::default()).expect("mount")
}

pub fn clean(fs: &mut Fs<MemDev>) {
    let r = fs.check().expect("check");
    assert!(r.is_clean(), "{r:#?}");
}
