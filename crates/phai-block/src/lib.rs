//! The block layer of Phai's own kernel (milestone ค5, docs/kernel-blueprint.md 5.4): what sits between a disk's
//! driver (virtio-blk, later NVMe and AHCI) and the file systems (FAT32, ext4 with its journal).
//!
//! - [`BlockDevice`]: what a disk's driver gives: its block size, its number of blocks, reads and writes of whole
//!   blocks, and `flush`, after which everything written before it is on the medium (a disk's volatile cache
//!   emptied: virtio-blk's `VIRTIO_BLK_T_FLUSH`, NVMe's Flush, ATA's FLUSH CACHE).
//! - [`Cache`]: blocks kept in memory, written back later. A bounded number of blocks (the memory never grows
//!   past what it was given), eviction in O(1) from a clean list, dirty blocks grouped in **epochs** that
//!   [`Cache::barrier`] separates: nothing of an epoch reaches the device before every earlier epoch is written
//!   and flushed. That is what a journal needs (the journal's blocks, a barrier, its commit block, a barrier,
//!   then the blocks in place). Read-ahead grows while reads are sequential.
//! - [`gpt`]: the GUID Partition Table read from a device, both headers and their CRC32s checked, the backup
//!   used when the primary is broken. Its layout, CRC32 and writer are lifted from phai-install's `gpt.rs` (the
//!   installer's table writer), made no_std, so the family has one GPT.
//! - [`table`]: which of the two a disk's partitions are taken from.
//! - [`mbr`]: the older table of USB sticks and disks, with logical partitions; read only.
//!
//! A device is distrusted (blueprint 4.2): its errors come back as [`Error`], never a panic; every range is
//! checked before it reaches the device.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod cache;
mod due;
mod fault;
mod room;
pub mod gpt;
pub mod mbr;
pub mod table;

pub use cache::{Cache, Stats, RUN_BYTES, TRIES};
pub use due::Due;
pub use fault::{Faults, Mark};
pub use room::make_room;

use alloc::vec;
use alloc::vec::Vec;

/// What can go wrong under the block layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// A block number (or a run of blocks) past the device's end.
    OutOfRange,
    /// A buffer that is not a whole number of blocks, or an offset and length past a block.
    BadLength,
    /// The device said its read, write or flush failed.
    Io,
    /// The device is read-only.
    ReadOnly,
    /// The device stopped answering (a driver's timeout).
    Timeout,
    /// The device answered with something the specification does not allow (a broken or fake device).
    Device,
    /// The cache was given no room (a capacity of zero blocks).
    NoRoom,
}

/// A disk as its driver gives it. Blocks are numbered from 0; `read` and `write` take whole blocks.
pub trait BlockDevice {
    /// Bytes in a block: 512 or 4096 for the disks met today (a power of two, at least 512).
    fn block_size(&self) -> usize;
    /// How many blocks the device has.
    fn blocks(&self) -> u64;
    /// Reads `buf.len() / block_size` blocks starting at `lba`.
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error>;
    /// Writes them. Until [`BlockDevice::flush`], a write may sit in the device's volatile cache, and a power
    /// cut may keep any of those writes or none, in any order.
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error>;
    /// Returns once every write that completed before it is on the medium.
    fn flush(&mut self) -> Result<(), Error>;
}

/// Checks that `len` bytes from `lba` are whole blocks inside a device of `blocks` blocks of `bs` bytes.
pub fn check_range(bs: usize, blocks: u64, lba: u64, len: usize) -> Result<u64, Error> {
    if bs == 0 || len % bs != 0 {
        return Err(Error::BadLength);
    }
    let n = (len / bs) as u64;
    match lba.checked_add(n) {
        Some(end) if end <= blocks => Ok(n),
        _ => Err(Error::OutOfRange),
    }
}

/// A disk in memory: a RAM disk, and the reference device of the tests. Writes are durable at once.
#[derive(Debug, Clone)]
pub struct MemDisk {
    bs: usize,
    data: Vec<u8>,
    read_only: bool,
}

impl MemDisk {
    /// `blocks` blocks of `bs` bytes, all zero.
    pub fn new(bs: usize, blocks: u64) -> MemDisk {
        MemDisk { bs, data: vec![0; bs * blocks as usize], read_only: false }
    }

    /// A disk holding `data` (its length rounded down to whole blocks).
    pub fn from_bytes(bs: usize, mut data: Vec<u8>) -> MemDisk {
        data.truncate(data.len() / bs * bs);
        MemDisk { bs, data, read_only: false }
    }

    pub fn set_read_only(&mut self, ro: bool) {
        self.read_only = ro;
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }
}

impl BlockDevice for MemDisk {
    fn block_size(&self) -> usize {
        self.bs
    }

    fn blocks(&self) -> u64 {
        (self.data.len() / self.bs) as u64
    }

    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        check_range(self.bs, self.blocks(), lba, buf.len())?;
        let at = lba as usize * self.bs;
        buf.copy_from_slice(&self.data[at..at + buf.len()]);
        Ok(())
    }

    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        check_range(self.bs, self.blocks(), lba, buf.len())?;
        let at = lba as usize * self.bs;
        self.data[at..at + buf.len()].copy_from_slice(buf);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}
