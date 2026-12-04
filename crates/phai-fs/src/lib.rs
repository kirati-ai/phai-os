//! `phai-fs`: making file systems (docs/blueprint.md 2.8, ร5, in place of mkfs.vfat and mkfs.ext4).
//!
//! - [`fat32`]: FAT32 from Microsoft's "FAT32 File System Specification" (FAT: General Overview
//!   of On-Disk Format, version 1.03): BPB, FSInfo, the backup boot sector, two FATs, the root
//!   directory with its volume label. For the boot partition a UEFI firmware reads.
//! - [`ext4`]: ext4 from the Linux kernel's documentation (Documentation/filesystems/ext4/:
//!   the super block, group descriptors, bitmaps, inode table, extent tree, directory entries)
//!   and the jbd2 journal's super block (Documentation/filesystems/ext4/journal.rst).
//!
//! Both write to anything that reads, writes and seeks ([`Device`]): a partition on Linux, a
//! `Vec` in the tests. `e2fsck` and `fsck.vfat` are the reference programs they are checked with.

pub mod ext4;
pub mod fat32;

use std::io::{self, Read, Seek, SeekFrom, Write};

/// Where a file system is made.
pub trait Device: Read + Write + Seek {}
impl<T: Read + Write + Seek> Device for T {}

/// The device's size in bytes (a block device's too: seeking to its end gives it).
pub fn size(d: &mut dyn Device) -> io::Result<u64> {
    let n = d.seek(SeekFrom::End(0))?;
    d.seek(SeekFrom::Start(0))?;
    Ok(n)
}

pub(crate) fn write_at(d: &mut dyn Device, at: u64, bytes: &[u8]) -> io::Result<()> {
    d.seek(SeekFrom::Start(at))?;
    d.write_all(bytes)
}

/// Zeros from `at` for `len` bytes, a megabyte at a time.
pub(crate) fn zero(d: &mut dyn Device, at: u64, len: u64) -> io::Result<()> {
    let buf = vec![0u8; 1 << 20];
    d.seek(SeekFrom::Start(at))?;
    let mut left = len;
    while left > 0 {
        let n = left.min(buf.len() as u64) as usize;
        d.write_all(&buf[..n])?;
        left -= n as u64;
    }
    Ok(())
}

pub(crate) fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}
pub(crate) fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
#[allow(dead_code)]
pub(crate) fn get16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
#[allow(dead_code)]
pub(crate) fn get32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// 16 random bytes from the kernel (volume ids, UUIDs, hash seeds); on another system the
/// clock's bits, mixed.
pub fn random16() -> [u8; 16] {
    let mut b = [0u8; 16];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_ok() {
        return b;
    }
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
    let mut x = t ^ 0x9e37_79b9_7f4a_7c15;
    for c in b.chunks_mut(8) {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        c.copy_from_slice(&x.to_le_bytes());
    }
    b
}

/// Seconds since 1970, for the file systems' times.
pub fn now() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as u32).unwrap_or(0)
}

#[cfg(test)]
mod tests;
