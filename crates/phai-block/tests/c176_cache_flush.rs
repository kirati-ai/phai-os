//! Item 176 (part 2): `phai-block` `Cache::flush` must NOT mark slots clean before `dev.flush()` succeeds.

use phai_block::{BlockDevice, Cache, Error};
use std::cell::Cell;
use std::rc::Rc;

struct FlakyFlushDev {
    data: Vec<u8>,
    fail_flush: Rc<Cell<bool>>,
}

impl BlockDevice for FlakyFlushDev {
    fn block_size(&self) -> usize {
        512
    }
    fn blocks(&self) -> u64 {
        (self.data.len() / 512) as u64
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        let off = lba as usize * 512;
        buf.copy_from_slice(&self.data[off..off + buf.len()]);
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
        let off = lba as usize * 512;
        self.data[off..off + buf.len()].copy_from_slice(buf);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Error> {
        if self.fail_flush.get() {
            Err(Error::Device)
        } else {
            Ok(())
        }
    }
}

#[test]
fn c176_05_block_cache_flush_keeps_dirty_on_flush_error() {
    let fail = Rc::new(Cell::new(true));
    let dev = FlakyFlushDev { data: vec![0u8; 64 * 512], fail_flush: fail.clone() };
    let mut cache = Cache::new(dev, 8).unwrap();
    cache.write(0, 0, &[0xABu8; 512]).unwrap();
    assert_eq!(cache.dirty(), 1);
    assert!(cache.flush().is_err(), "flush must propagate dev.flush error");
    assert_eq!(cache.dirty(), 1, "block must stay dirty when dev.flush fails");
    fail.set(false);
    cache.flush().unwrap();
    assert_eq!(cache.dirty(), 0, "block becomes clean only after dev.flush succeeds");
}
