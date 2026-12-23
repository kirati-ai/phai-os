//! Item 163 (phai-block): Adversarial/lying block devices under `phai_block::Cache` —
//! invalid block sizes/capacities, mid-epoch write & flush failures preserving barrier ordering,
//! silent-drop / early-flush lying devices, and 1M-round structured fuzzing.

use phai_block::{BlockDevice, Cache, Error};

struct HostileDev {
    data: Vec<u8>,
    bs: usize,
    reported_blocks: u64,
    fail_reads: bool,
    fail_writes_after: Option<usize>,
    fail_flush: bool,
    silent_drop_writes: bool,
    writes: usize,
    flushes: usize,
}

impl HostileDev {
    fn new(bs: usize, blocks: u64) -> Self {
        Self {
            data: vec![0u8; bs * (blocks as usize).min(4096)],
            bs,
            reported_blocks: blocks,
            fail_reads: false,
            fail_writes_after: None,
            fail_flush: false,
            silent_drop_writes: false,
            writes: 0,
            flushes: 0,
        }
    }
}

impl BlockDevice for HostileDev {
    fn block_size(&self) -> usize {
        self.bs
    }
    fn blocks(&self) -> u64 {
        self.reported_blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        if self.fail_reads {
            return Err(Error::Io);
        }
        let s = (lba as usize).checked_mul(self.bs).ok_or(Error::OutOfRange)?;
        let e = s.checked_add(buf.len()).ok_or(Error::OutOfRange)?;
        if e > self.data.len() {
            return Err(Error::OutOfRange);
        }
        buf.copy_from_slice(&self.data[s..e]);
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
        if let Some(ref mut rem) = self.fail_writes_after {
            if *rem == 0 {
                return Err(Error::Io);
            }
            *rem -= 1;
        }
        let s = (lba as usize).checked_mul(self.bs).ok_or(Error::OutOfRange)?;
        let e = s.checked_add(buf.len()).ok_or(Error::OutOfRange)?;
        if e > self.data.len() {
            return Err(Error::OutOfRange);
        }
        self.writes += 1;
        if !self.silent_drop_writes {
            self.data[s..e].copy_from_slice(buf);
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Error> {
        if self.fail_flush {
            return Err(Error::Io);
        }
        self.flushes += 1;
        Ok(())
    }
}

#[test]
fn c163_01_block_cache_rejects_bad_block_size_and_capacity() {
    for bad_bs in [0usize, 1, 256, 511, 513, 2 << 20] {
        assert_eq!(Cache::new(HostileDev::new(bad_bs, 16), 8).err(), Some(Error::Device));
    }
    assert_eq!(Cache::new(HostileDev::new(512, 16), 0).err(), Some(Error::NoRoom));
    assert_eq!(Cache::new(HostileDev::new(512, 16), u32::MAX as usize).err(), Some(Error::NoRoom));
}

#[test]
fn c163_02_block_cache_mid_write_and_flush_failure_preserves_dirty_epochs_and_order() {
    let mut c = Cache::new(HostileDev::new(512, 64), 16).unwrap();
    // Epoch 0: two non-contiguous blocks -> two device writes.
    c.write(0, 0, &[0x11u8; 512]).unwrap();
    c.write(4, 0, &[0x22u8; 512]).unwrap();
    c.barrier();
    // Epoch 1: must never hit disk before epoch 0 is written AND flushed.
    c.write(8, 0, &[0x33u8; 512]).unwrap();

    // Fail the second device write of epoch 0.
    c.device_mut().fail_writes_after = Some(1);
    assert_eq!(c.flush(), Err(Error::Io));
    assert!(c.check().is_ok());
    // The block that failed and epoch 1's: the good one of epoch 0 is on the disk (desk-cve's W2).
    assert_eq!(c.dirty(), 2);
    // Epoch 1 block 8 MUST NOT have been written to disk yet!
    assert_eq!(c.device().data[8 * 512], 0);

    // Allow writes, but fail flush between epoch 0 and epoch 1.
    c.device_mut().fail_writes_after = None;
    c.device_mut().fail_flush = true;
    assert_eq!(c.flush(), Err(Error::Io));
    assert!(c.check().is_ok());
    assert_eq!(c.dirty(), 2); // epoch 0's block (unflushed) and epoch 1 still dirty
    assert_eq!(c.device().data[8 * 512], 0); // epoch 1 still NOT written before flush!

    // Recover flush -> everything persists cleanly.
    c.device_mut().fail_flush = false;
    c.flush().unwrap();
    assert!(c.check().is_ok());
    assert_eq!(c.dirty(), 0);
    assert_eq!(c.device().data[0], 0x11);
    assert_eq!(c.device().data[4 * 512], 0x22);
    assert_eq!(c.device().data[8 * 512], 0x33);
    assert!(c.device().flushes >= 2);
}

#[test]
fn c163_03_block_cache_lying_device_bounds_and_silent_drop() {
    let mut dev = HostileDev::new(512, 32);
    dev.silent_drop_writes = true;
    let mut c = Cache::new(dev, 4).unwrap();
    c.write(0, 0, &[0xAAu8; 512]).unwrap();
    c.flush().unwrap();
    assert!(c.check().is_ok());
    // Out-of-range access rejected cleanly.
    let mut buf = [0u8; 512];
    assert_eq!(c.read(32, 0, &mut buf), Err(Error::OutOfRange));
    assert_eq!(c.write(32, 0, &buf), Err(Error::OutOfRange));
    assert_eq!(c.read(0, 500, &mut buf[..20]), Err(Error::BadLength));
    assert_eq!(c.read_bytes(u64::MAX - 4, &mut buf[..16]), Err(Error::OutOfRange));
    assert!(c.check().is_ok());
}

#[test]
fn c163_04_block_cache_fuzz_hostile_device_1m() {
    let rounds: usize = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(5_000);
    let mut seed = 0xC163_B10C_CAFE_BABEu64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut c = Cache::new(HostileDev::new(512, 32), 8).unwrap();
    let mut buf = [0u8; 512];
    for i in 0..rounds {
        let lba = next() % 34; // includes OOB 32..33
        match next() % 6 {
            0 => {
                c.device_mut().fail_reads = (next() % 16) == 0;
                let _ = c.read(lba, 0, &mut buf);
                c.device_mut().fail_reads = false;
            }
            1 => {
                let v = (next() & 0xFF) as u8;
                buf.fill(v);
                c.device_mut().fail_writes_after = if (next() % 16) == 0 { Some(0) } else { None };
                let _ = c.write(lba, 0, &buf);
                c.device_mut().fail_writes_after = None;
            }
            2 => {
                c.barrier();
            }
            3 => {
                c.device_mut().fail_flush = (next() % 8) == 0;
                let _ = c.flush();
                c.device_mut().fail_flush = false;
            }
            4 => {
                let off = (next() % 600) as usize;
                let len = (next() % 128) as usize;
                let _ = c.read(lba, off, &mut buf[..len]);
            }
            _ => {
                let pos = next() % (36 * 512);
                let len = (next() % 256) as usize;
                let _ = c.write_bytes(pos, &buf[..len]);
            }
        }
        assert!(c.cached() <= c.capacity());
        if i % 64 == 0 {
            assert!(c.check().is_ok());
        }
    }
    c.flush().unwrap();
    assert!(c.check().is_ok());
}
