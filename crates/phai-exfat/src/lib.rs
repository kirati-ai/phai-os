//! exFAT, the file system most USB sticks of 64 GB and more come with: read and written by paths, for the program that shows a stick
//! (phai-kernel's `phai-stickfs`). Written from Microsoft's "exFAT file system specification" (the section numbers below are its) alone; no
//! other implementation was read.
//!
//! Plain logic over a [`BlockDevice`]: no clock (times are given), no locks, no unsafe.
//!
//! What if:
//! - **the disk lies:** the boot region is checked field by field and by its checksum (the backup one is used, for reading only, when the
//!   main one is broken); every cluster number is bounded; a chain is never followed further than its file's size; a set of entries whose
//!   checksum is wrong is not shown, and the volume is only read from then on; a folder found in two places is refused, so no walk goes round;
//! - **it is pulled out while written:** a cluster is marked as used before an entry names it, and as free only after no entry does
//!   ([`Fs::sync`]'s steps); a file's chain is cut only after its entry says that it is shorter. What is left at worst is clusters nobody owns, and the mark that a repair is due (VolumeDirty);
//! - **a file was made longer and never written there:** its bytes read as zeros, whatever the clusters hold (ValidDataLength);
//! - **it has what this crate does not know:** a vendor's entries beside a file are kept as they are; an unknown entry that matters
//!   (critical), and TexFAT's second FAT, make the volume only read;
//! - **a folder of many thousands of files:** it is read once into a map, and kept in step by each change; nothing grows as the square;
//! - **more than memory is for:** a bitmap over [`BITMAP_MOST`] or a folder over [`NAMES_MOST`] names is refused.

#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod boot;
mod entry;
mod fs;
mod mkfs;
mod space;
mod upcase;

pub use boot::Geometry;
pub use entry::{ARCHIVE, DIRECTORY, HIDDEN, READ_ONLY, SYSTEM, Time};
pub use fs::{Found, Fs, Name, Options, Usage};
pub use mkfs::{MkfsOptions, mkfs};

/// The largest allocation bitmap kept in memory: 134 million clusters.
pub const BITMAP_MOST: u64 = 16 << 20;
/// The most names of one folder.
pub const NAMES_MOST: usize = 400_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IoError;

/// The stick. Offsets and lengths are always whole sectors of the volume's own size.
pub trait BlockDevice {
    fn size(&self) -> u64;
    fn read(&mut self, at: u64, buf: &mut [u8]) -> core::result::Result<(), IoError>;
    fn write(&mut self, at: u64, data: &[u8]) -> core::result::Result<(), IoError>;
    /// What was written before is on the stick when it answers.
    fn flush(&mut self) -> core::result::Result<(), IoError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Io,
    /// Not an exFAT volume, or one with a part that cannot be.
    NotExfat(&'static str),
    /// Something met later that cannot be.
    Corrupt(&'static str),
    TooLarge,
    ReadOnly,
    NoSpace,
    Exists,
    NotFound,
    NotADirectory,
    IsADirectory,
    NotEmpty,
    /// A name exFAT cannot hold.
    BadName,
    /// A folder put into itself.
    Invalid,
}

pub type Result<T> = core::result::Result<T, Error>;

impl From<IoError> for Error {
    fn from(_: IoError) -> Error {
        Error::Io
    }
}

pub(crate) fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
pub(crate) fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
pub(crate) fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from(u32_at(b, at)) | u64::from(u32_at(b, at + 4)) << 32
}
