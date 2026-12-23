//! ext4 for Phai's own kernel (milestone ค5, docs/kernel-blueprint.md 5.4): the file system Phai OS is
//! installed on, read and written by this kernel, so one disk serves both kernels and Linux's `e2fsck` is
//! the independent checker. Written from the ext4 on-disk format as the ext4 documentation publishes it
//! ("ext4 Data Structures and Algorithms") and the jbd2 journal format described there; no other file
//! system's code was read.
//!
//! # What it holds
//!
//! - **The formats** (`layout`, `inode`, `extent`, `dir`): the superblock with its crc32c, group
//!   descriptors of 32 or 64 bytes (crc16 `gdt_csum` or crc32c `metadata_csum`), bitmaps with their
//!   checksums (and `BLOCK_UNINIT` / `INODE_UNINIT` groups, whose bitmaps are computed), inodes with their
//!   checksums and nanosecond times, extent trees of any depth up to 5 (index and leaf blocks with their
//!   tails), directories (linear blocks with checksum tails, and hashed `htree` directories read and kept
//!   hashed on write: legacy, half-MD4 and TEA hashes, signed and unsigned), fast and slow symbolic links,
//!   devices. The orphan list (`s_last_orphan`) is finished at a read-write mount; a file unlinked while
//!   open ([`Fs::open_ref`], [`Fs::close_ref`]) lives on it until its last close. Root's reserved blocks
//!   are kept from other callers ([`Fs::set_caller`]).
//! - **Features**: a mount refuses an incompat feature it does not implement (the list is
//!   [`SUPPORTED_INCOMPAT`]) and mounts read-only when a ro_compat feature is not one it keeps right
//!   ([`WRITABLE_RO_COMPAT`]), when the journal is missing, when the disk or its
//!   journal is marked as having errors (a repair clears it), or when the orphan file is not one (see [`Fs::read_only_reason`]).
//! - **The journal** (`journal`): every metadata change goes through a jbd2 transaction: descriptor
//!   blocks with checksum-v3 tags (or plain tags on a journal without checksums), revoke blocks for blocks
//!   freed after being journaled, a commit block with its checksum; the log is flushed before the commit
//!   block and the commit before the blocks are written home. A mount replays a journal that holds
//!   transactions (scan, revoke, replay); a read-only mount reads the replayed blocks from the log in
//!   place of their homes and writes nothing. The replay holds where each copy lies, never its bytes, and
//!   at most [`MountOptions::replay_limit`] log blocks tracked: a journal needing more is refused with
//!   [`Error::ReplayLimit`] (not `Corrupt`: it may be valid, and a larger limit mounts it). Each copy and
//!   revoke block is checked on its first read and keeps a SHA-256 of the bytes then read (a crc32c
//!   would not do: a block ending in its own crc32c has the same crc32c whatever it holds): every later
//!   read (the overlay, the superblock check, the write home) is compared with it, so a device that
//!   answers differently the second time is refused, never written home.
//!   File data is written in place before the commit of the metadata that names it (ordered mode), and a
//!   block freed in a transaction is not given out again until that transaction is committed, so a power
//!   cut never shows one file's old blocks inside another.
//! - **Operations are atomic in memory**: each change (create, write, mkdir, rename...) works on a cache of
//!   blocks; if it fails halfway (no space, a corrupt block found) every block it touched is put back, so a
//!   transaction only ever holds whole operations.
//!
//! # Distrusting the disk
//!
//! A disk may be hostile (a USB stick): every offset, count and length read from it is checked against the
//! block and the file system before use; extent trees must have strictly falling depths (at most 5) and
//! keys in order, a full walk refuses a block met twice; directory records must tile their block; hash
//! index levels are bounded; journals are scanned at most once around; `..` chains are walked at most
//! [`MAX_DEPTH`] steps. Errors come back as [`Error::Corrupt`], never a panic (`tests/fuzz.rs`).
//!
//! # Cost
//!
//! Nothing grows as the square of a count: directories keep a name index in memory once read (a
//! directory of 100,000 names: inserts and lookups O(log n)), blocks with room are kept in a set, extent
//! trees are changed along one path (splits and growth as a B-tree), allocation looks for runs from a goal,
//! the block cache is bounded and evicts in order.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod bytes;
mod cache;
mod check;
pub mod crc;
mod device;
mod dir;
mod extent;
mod fs;
mod hash;
mod htree;
mod inode;
mod journal;
mod layout;
pub mod mkfs;
mod pieces;
mod repair;
mod table;
mod write;
mod xattr;

pub use check::{Pass, Progress, Report, Round};
pub use device::{BlockDevice, IoError, MemDevice};
pub use fs::{Counts, DirEntry, FileType, Fs, MEMORY_LEAST, MountOptions, SetAttr, Stat, Time};
pub use journal::DEFAULT_REPLAY_LIMIT;
pub use repair::{CHECK_MEMORY_LEAST, Repaired};
pub use layout::{SUPPORTED_INCOMPAT, WRITABLE_RO_COMPAT};
pub use write::{NewInode, Xattr};
pub use xattr::{XATTR_ACL_ACCESS, XATTR_ACL_DEFAULT};

/// The root directory's inode.
pub const ROOT_INO: u32 = 2;
/// The longest name in a directory.
pub const NAME_MAX: usize = 255;
/// How many `..` steps a rename's check walks before it calls the tree a loop.
pub const MAX_DEPTH: usize = 4096;

/// What went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The device failed to read, write or flush.
    Io,
    /// The disk holds something the format does not allow (what, in a few words).
    Corrupt(&'static str),
    /// The disk uses something this crate does not implement.
    Unsupported(&'static str),
    /// No such name.
    NotFound,
    /// The name is there already.
    Exists,
    /// A directory was wanted.
    NotDir,
    /// Not allowed on a directory.
    IsDir,
    /// The directory is not empty.
    NotEmpty,
    /// No free blocks or inodes.
    NoSpace,
    /// Mounted read-only.
    ReadOnly,
    /// A name longer than [`NAME_MAX`].
    NameTooLong,
    /// An argument that cannot be (an empty name, a `/` in a name, renaming into itself...).
    Invalid,
    /// Past the largest file, or more than one transaction can hold.
    TooBig,
    /// A `..` chain that does not reach the root.
    Loop,
    /// Too many links.
    TooManyLinks,
    /// The journal to replay at mount needs more log blocks tracked than
    /// [`MountOptions::replay_limit`] allows. The journal may be valid: mounting again with a larger
    /// limit replays it (nothing was written).
    ReplayLimit,
    /// No memory for a list the disk makes long. Nothing changed: a change under way is undone, a mount is not made.
    NoMemory,
}

impl Error {
    /// The Linux errno for this error.
    pub fn errno(self) -> i32 {
        match self {
            Error::Io => 5,
            Error::Corrupt(_) => 117, // EUCLEAN, as Linux's ext4 says
            Error::Unsupported(_) => 95,
            Error::NotFound => 2,
            Error::Exists => 17,
            Error::NotDir => 20,
            Error::IsDir => 21,
            Error::NotEmpty => 39,
            Error::NoSpace => 28,
            Error::ReadOnly => 30,
            Error::NameTooLong => 36,
            Error::Invalid => 22,
            Error::TooBig => 27,
            Error::Loop => 40,
            Error::TooManyLinks => 31,
            Error::NoMemory => 12,
            Error::ReplayLimit => 12, // ENOMEM: the limit is memory, the disk is not blamed
        }
    }
}

pub type Result<T> = core::result::Result<T, Error>;
