//! The block device under the file system, and a sparse device in memory for tests.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;

/// The device failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IoError;

/// A disk: bytes read and written at offsets that are multiples of 512, and a flush that returns only
/// when every write before it is durable (the journal's order rests on it).
pub trait BlockDevice {
    /// The size in bytes.
    fn size(&self) -> u64;
    /// Reads `buf.len()` bytes at `off`.
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> Result<(), IoError>;
    /// Writes `data` at `off`.
    fn write_at(&mut self, off: u64, data: &[u8]) -> Result<(), IoError>;
    /// Makes every earlier write durable.
    fn flush(&mut self) -> Result<(), IoError>;
    /// Whether a write it took before could not be put on the disk since: a cache above the disk writes back later, on its
    /// own, and may have given a block up. Once true it stays so. The next flush must fail too.
    fn write_failed(&self) -> bool {
        false
    }
}

impl<T: BlockDevice + ?Sized> BlockDevice for &mut T {
    fn size(&self) -> u64 {
        (**self).size()
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> Result<(), IoError> {
        (**self).read_at(off, buf)
    }
    fn write_at(&mut self, off: u64, data: &[u8]) -> Result<(), IoError> {
        (**self).write_at(off, data)
    }
    fn flush(&mut self) -> Result<(), IoError> {
        (**self).flush()
    }
    fn write_failed(&self) -> bool {
        (**self).write_failed()
    }
}

const CHUNK: u64 = 4096;

/// A sparse disk in memory: 4 KiB chunks in a map, a chunk never written reads as zeros and holds
/// nothing (a 1 TiB device costs only what was written). Writing zeros to an absent chunk stores nothing.
#[derive(Clone, Default)]
pub struct MemDevice {
    size: u64,
    chunks: BTreeMap<u64, Box<[u8]>>,
}

impl MemDevice {
    /// A device of `size` bytes, all zeros.
    pub fn new(size: u64) -> Self {
        MemDevice { size, chunks: BTreeMap::new() }
    }
    /// How many bytes it holds in memory.
    pub fn stored(&self) -> u64 {
        self.chunks.len() as u64 * CHUNK
    }
}

impl BlockDevice for MemDevice {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> Result<(), IoError> {
        let end = off.checked_add(buf.len() as u64).ok_or(IoError)?;
        if end > self.size {
            return Err(IoError);
        }
        let mut done = 0usize;
        while done < buf.len() {
            let pos = off + done as u64;
            let c = pos / CHUNK;
            let co = (pos % CHUNK) as usize;
            let n = core::cmp::min(buf.len() - done, CHUNK as usize - co);
            match self.chunks.get(&c) {
                Some(ch) => buf[done..done + n].copy_from_slice(&ch[co..co + n]),
                None => buf[done..done + n].fill(0),
            }
            done += n;
        }
        Ok(())
    }
    fn write_at(&mut self, off: u64, data: &[u8]) -> Result<(), IoError> {
        let end = off.checked_add(data.len() as u64).ok_or(IoError)?;
        if end > self.size {
            return Err(IoError);
        }
        let mut done = 0usize;
        while done < data.len() {
            let pos = off + done as u64;
            let c = pos / CHUNK;
            let co = (pos % CHUNK) as usize;
            let n = core::cmp::min(data.len() - done, CHUNK as usize - co);
            let part = &data[done..done + n];
            match self.chunks.get_mut(&c) {
                Some(ch) => ch[co..co + n].copy_from_slice(part),
                None => {
                    if part.iter().any(|&b| b != 0) {
                        let mut ch = alloc::vec![0u8; CHUNK as usize].into_boxed_slice();
                        ch[co..co + n].copy_from_slice(part);
                        self.chunks.insert(c, ch);
                    }
                }
            }
            done += n;
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), IoError> {
        Ok(())
    }
}
