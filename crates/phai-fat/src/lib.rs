//! FAT32, and FAT12 and FAT16, for Phai's own kernel (milestone ค5, docs/kernel-blueprint.md 5.4): the EFI
//! system partition the kernel reads its own files from, and USB sticks (read by a program in user mode, with
//! this same crate). Written from Microsoft's "FAT32 File System Specification" 1.03 and the UEFI
//! specification's notes on FAT only; no other FAT implementation was read.
//!
//! # What it is
//!
//! Plain logic over a [`BlockDevice`] of 512-byte blocks: no clock (every time is given by the caller as a
//! [`Timestamp`]), no locks (one `&mut Fs` at a time; the kernel's VFS serializes), no unsafe.
//!
//! - **The boot sector** ([`Geometry::parse`]): every field bounded and checked against the others; the FAT
//!   type is decided by the count of clusters, as the specification says (fewer than 4085 is FAT12, fewer
//!   than 65525 FAT16, else FAT32), and a layout that disagrees with its count is refused.
//! - **FSInfo** is a hint and never trusted: its free count is shown ([`Fs::fsinfo_free_hint`]) but the free
//!   count used is counted from the FAT; its next-free is used only as where to start looking.
//! - **Chains**: a chain that loops, leaves the volume, runs into a free or bad cluster, or is longer (or
//!   shorter) than its file is refused with [`Error::Corrupt`]. Every walk is bounded by the file's size or by
//!   the largest directory (65,536 entries), so a loop is found, never followed forever.
//! - **Names**: 8.3 names with Windows NT's case bits (`readme.txt` is kept as an 8.3 entry with the
//!   lower-case bits, no long name), long names (VFAT: UTF-16, up to 255 units, the checksum of the short name
//!   checked; a long name whose pieces are out of order or whose checksum is wrong is skipped and the short
//!   name is shown). Lookups are case-insensitive, as FAT is: Unicode's simple upper case.
//! - **Writing**: create, write, extend, truncate, unlink, mkdir, rmdir, rename. Every FAT copy is written the
//!   same (unless the volume turned mirroring off, then only the active FAT). The volume is marked dirty
//!   (the clean bit of FAT entry 1) at the first change and clean again by [`Fs::unmount`] if it was clean when
//!   mounted. Bytes a file has never written read as zeros: a file grown by truncate or by a write past its end
//!   has the new bytes zeroed on disk ([`BlockDevice::write_zeros`]), so no old data of a deleted file shows.
//!
//! # What it must bear
//!
//! Nothing grows as the square of a count: directories are indexed in memory once (a map of names, the free
//! slots), so a directory of 65,000 entries is filled in linear time; chains are kept as runs of contiguous
//! clusters, so a 4 GiB file is reached at any offset without walking its FAT again; the free cluster is
//! looked for from where the last one was found. Caches are bounded ([`SECTOR_CACHE`], [`CHAIN_CACHE`],
//! [`DIR_CACHE`]) and written back or dropped when full.
//!
//! # What a hostile disk can do
//!
//! Nothing that panics or hangs (tests/fuzz.rs mutates images and runs every call on them): it gets
//! [`Error::NotFat`] at mount or [`Error::Corrupt`] when a broken structure is reached. A read-write mount
//! first reads the FAT once, in order, and every directory: a cluster with two owners (crossed or looping
//! chains, two entries on one cluster, a chain into a free cluster, a file with bytes and no cluster) or a
//! directory it cannot read makes the mount read-only. The mount keeps a bitset of the clusters in use for the
//! volume's life (`alloc` never hands one out), a seal of each 4 KiB of the FAT, a seal of each directory
//! cluster it reads (the fixed root of FAT12/16 read whole) and a bitset of the clusters that are directories':
//! a device that changes the FAT or a directory between two reads is caught at the next read, and the volume
//! turns read-only with nothing more written. A directory cluster first read later is past that directory's
//! end mark (entries at and after 0x00 are free, whatever they hold); any other unit first read as a
//! directory (a stale handle into a cluster taken since) must name no cluster. The seals are SHA-256
//! (phai-crypto), which a device built to attack cannot make collide. All of it lives within a memory budget
//! ([`Options::memory_budget`], 64 MiB by default): a volume that needs more mounts read-only (still readable)
//! and the scan stops there; one that reaches it in use writes what it holds and turns read-only. The scan reads
//! [`Options::scan_limit`] bytes at most, so a disk full of directories does not hold a mount for hours. A directory's
//! `.` and `..` must be right: a rename finds by them what lies in what. [`Fs::read_only_reason`] says which it was. Memory: two
//! bits per cluster kept (three while mounting), 32 bytes per 4 KiB of FAT, about 96 bytes per directory
//! cluster read and about 1 MB of caches; beside the budget at most 12 MB for the runs of the chains in use
//! (a file in more pieces is refused, [`Error::NoMemory`]) and 8 MB for the names of directories (measured: 300 directories of 4,096 clusters 1.1 MB, 90 ms; 200,000
//! directories 13 MB; the largest FAT32, 268 million clusters, needs 109 MB of bitsets and seals, so it mounts
//! read-only under the default budget).
//!
//! # What FAT cannot promise
//!
//! FAT has no journal: a power cut between steps leaves lost clusters or a size that disagrees with its
//! chain, which the dirty bit tells the next mount about and [`Fs::check`] finds. Steps are ordered so that a
//! cut loses space rather than crosses chains: a cluster is zeroed before it is linked, a name is removed
//! before its clusters are freed, a rename writes the new name before removing the old (a cut between leaves
//! two names for one file, which `check` reports as crossed chains). Changes sit in the caches until
//! [`Fs::sync`] or [`Fs::unmount`]; dropping an `Fs` without either loses them.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod bpb;
mod cache;
mod check;
mod dir;
mod fat;
mod file;
pub mod mkfs;
mod name;
mod ops;

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

pub use bpb::{FatType, Geometry};
pub use check::Report;
pub use mkfs::{MkfsOptions, mkfs};
pub use ops::SETTABLE_ATTRIBUTES;

/// The size of the blocks a [`BlockDevice`] reads and writes.
pub const BLOCK_SIZE: usize = 512;
/// How many sectors each of the two sector caches (FAT sectors, directory sectors) holds before it writes
/// back what changed and starts again.
pub const SECTOR_CACHE: usize = 1024;
/// How many files' and directories' chains are kept as runs in memory.
pub const CHAIN_CACHE: usize = 64;
/// How many directories have their names indexed in memory.
pub const DIR_CACHE: usize = 16;
/// The most bytes the indexes take together, whatever memory the mount has: a directory of 65,536 names of some 30 letters.
/// One whose names take more is looked through for each name.
pub const DIR_CACHE_BYTES: usize = 32 << 20;
/// The largest file FAT holds: 4 GiB less one byte (the size is 32 bits).
pub const MAX_FILE_SIZE: u64 = 0xFFFF_FFFF;
/// The most entries (32-byte slots) one directory may have, by the specification.
pub const MAX_DIR_ENTRIES: u32 = 65536;
/// The longest long name, in UTF-16 units.
pub const MAX_NAME: usize = 255;

/// Attribute bits of a directory entry.
pub const ATTR_READ_ONLY: u8 = 0x01;
pub const ATTR_HIDDEN: u8 = 0x02;
pub const ATTR_SYSTEM: u8 = 0x04;
pub const ATTR_VOLUME_ID: u8 = 0x08;
pub const ATTR_DIRECTORY: u8 = 0x10;
pub const ATTR_ARCHIVE: u8 = 0x20;

/// A device failed to read or write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IoError;

/// A disk, a partition or an image, in blocks of [`BLOCK_SIZE`] bytes. The buffers given are always a whole
/// number of blocks long.
pub trait BlockDevice {
    /// How many blocks it holds.
    fn blocks(&self) -> u64;
    /// Read `buf.len() / 512` blocks starting at `lba`.
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> core::result::Result<(), IoError>;
    /// Write `buf.len() / 512` blocks starting at `lba`.
    fn write(&mut self, lba: u64, buf: &[u8]) -> core::result::Result<(), IoError>;
    /// Make `count` blocks starting at `lba` read as zeros (a device with WRITE ZEROES or a sparse image does it
    /// without moving the bytes).
    fn write_zeros(&mut self, lba: u64, count: u64) -> core::result::Result<(), IoError> {
        // Not on the stack: the kernel's is 16 KiB.
        static ZERO: [u8; 8 * BLOCK_SIZE] = [0; 8 * BLOCK_SIZE];
        let mut done = 0;
        while done < count {
            let n = (count - done).min(8);
            self.write(lba + done, &ZERO[..n as usize * BLOCK_SIZE])?;
            done += n;
        }
        Ok(())
    }
    /// Make what was written stay through a power cut.
    fn flush(&mut self) -> core::result::Result<(), IoError> {
        Ok(())
    }
    /// Whether a write it took before could not be put on the disk since: a cache above the disk writes back later, on its
    /// own, and may have given a block up. Once true it stays so. The next flush must fail too.
    fn write_failed(&self) -> bool {
        false
    }
}

/// What went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The device failed.
    Io,
    /// The boot sector is not a FAT volume this crate accepts; the reason.
    NotFat(&'static str),
    /// A structure on the disk is broken; what was found.
    Corrupt(&'static str),
    NotFound,
    Exists,
    NotDir,
    IsDir,
    NotEmpty,
    /// A name FAT cannot hold (empty, `.` or `..`, a control character or one of `"*/:<>?\|`, ending in a dot
    /// or a space).
    InvalidName,
    /// A name longer than 255 UTF-16 units.
    NameTooLong,
    NoSpace,
    /// The directory holds 65,536 entries, or is the fixed root of FAT12/16 and is full.
    DirFull,
    /// Past 4 GiB less one byte.
    FileTooLarge,
    /// The memory for a file's chain is not there, or the chain is in more pieces than are kept (1,048,576, 12 MB).
    NoMemory,
    /// Mounted read-only.
    ReadOnly,
    /// The entry was renamed or removed since it was looked up.
    Stale,
    /// A call that makes no sense: renaming a directory into itself, looking up `..` (the caller keeps the
    /// path it walked).
    Invalid,
}

pub type Result<T> = core::result::Result<T, Error>;

impl From<IoError> for Error {
    fn from(_: IoError) -> Error {
        Error::Io
    }
}

/// A time as FAT keeps it: local time, 1980 to 2107, seconds in steps of two for the modification time, in
/// hundredths for the creation time. Times outside are clamped to the nearest FAT can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Timestamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// Hundredths of a second, 0 to 99.
    pub centis: u8,
}

impl Timestamp {
    pub const fn new(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Timestamp {
        Timestamp { year, month, day, hour, minute, second, centis: 0 }
    }

    fn clamped(&self) -> Timestamp {
        if self.year < 1980 {
            return Timestamp::new(1980, 1, 1, 0, 0, 0);
        }
        if self.year > 2107 {
            return Timestamp { centis: 99, ..Timestamp::new(2107, 12, 31, 23, 59, 59) };
        }
        Timestamp {
            year: self.year,
            month: self.month.clamp(1, 12),
            day: self.day.clamp(1, 31),
            hour: self.hour.min(23),
            minute: self.minute.min(59),
            second: self.second.min(59),
            centis: self.centis.min(99),
        }
    }

    pub(crate) fn date(&self) -> u16 {
        let t = self.clamped();
        ((t.year - 1980) << 9) | (u16::from(t.month) << 5) | u16::from(t.day)
    }

    pub(crate) fn time(&self) -> u16 {
        let t = self.clamped();
        (u16::from(t.hour) << 11) | (u16::from(t.minute) << 5) | u16::from(t.second / 2)
    }

    /// The creation time's tenth field: hundredths of a second within the two-second step, 0 to 199.
    pub(crate) fn tenth(&self) -> u8 {
        let t = self.clamped();
        (t.second % 2) * 100 + t.centis
    }

    /// As it is on the disk, unchecked: a broken date shows as it is.
    pub(crate) fn from_disk(date: u16, time: u16, tenth: u8) -> Timestamp {
        let extra = if tenth < 200 { tenth } else { 0 };
        Timestamp {
            year: 1980 + (date >> 9),
            month: ((date >> 5) & 0xF) as u8,
            day: (date & 0x1F) as u8,
            hour: (time >> 11) as u8,
            minute: ((time >> 5) & 0x3F) as u8,
            second: ((time & 0x1F) * 2) as u8 + extra / 100,
            centis: extra % 100,
        }
    }
}

/// Where an entry's slots are: the directory (its first cluster, 0 for the fixed root of FAT12/16), the first
/// slot (the first long-name piece, or the short entry) and the short entry's slot, with its 8.3 name to tell
/// whether it is still the same entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Loc {
    pub dir: u32,
    pub first: u32,
    pub slot: u32,
    pub short: [u8; 11],
}

/// A file or a directory as its directory entry says. Got from [`Fs::lookup`], [`Fs::open`], [`Fs::read_dir`]
/// or a create; calls that change it take it by `&mut` and keep it up to date. A copy kept across a rename or
/// an unlink of the same entry gives [`Error::Stale`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The long name, or the 8.3 name with its case bits.
    pub name: String,
    /// The 8.3 name as stored (upper case), `NAME.EXT`.
    pub short_name: String,
    pub attributes: u8,
    pub size: u32,
    /// The first cluster (0: none yet).
    pub cluster: u32,
    pub created: Timestamp,
    pub modified: Timestamp,
    /// The date only (FAT keeps no time of access).
    pub accessed: Timestamp,
    pub(crate) loc: Option<Loc>,
    /// Its name was taken away and its clusters are still its own ([`Fs::unlink_open`]).
    pub(crate) nameless: bool,
}

impl Entry {
    /// Where its short entry is: the directory's first cluster (0: the fixed root of FAT12/16) and the slot in it; `None`
    /// for the root and for one without a name. It stays while the entry keeps its name ([`Fs::entry_in`]).
    pub fn place(&self) -> Option<(u32, u32)> {
        self.loc.map(|l| (l.dir, l.slot))
    }
    pub fn is_dir(&self) -> bool {
        self.attributes & ATTR_DIRECTORY != 0
    }
    /// The root directory (which has no entry of its own).
    pub fn is_root(&self) -> bool {
        self.loc.is_none() && !self.nameless
    }
}

/// How to mount.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Options {
    /// The most bytes the mount holds, for as long as it stands and while it begins: the sectors kept, the runs of chains, the
    /// names of directories, the checks below, and what a call needs while it runs; 0 means [`MEMORY`]. Not in it is what a
    /// call gives back. Less than [`MEMORY_LEAST`] is refused ([`Error::NoMemory`]); where the checks do not fit in what the
    /// rest leaves, the volume mounts read-only. A directory whose names do not fit is read for each name; a file in more
    /// pieces than fit is refused ([`Error::NoMemory`]) and can still be removed.
    pub memory: usize,
    /// Refuse every change ([`Error::ReadOnly`]) and write nothing, not even the dirty bit.
    pub read_only: bool,
    /// Update a file's last-access date when reading via [`Fs::read_at`] (off by default).
    pub update_atime: bool,
    /// The most of that memory a read-write mount may keep for its checks (the bitsets, the FAT's and the directories'
    /// seals), in bytes; 0 means [`MEMORY_BUDGET`]. A volume that needs more mounts read-only (still readable),
    /// and a read-write volume that reaches it while in use turns read-only after writing what it holds.
    pub memory_budget: usize,
    /// The most a read-write mount reads for its checks (the FAT, the directories), in bytes; 0 means [`SCAN_LIMIT`]. A
    /// volume with more mounts read-only: nobody waits longer than this many bytes take, whatever the disk says it holds.
    pub scan_limit: u64,
}

/// The default [`Options::memory_budget`]: 64 MiB.
pub const MEMORY_BUDGET: usize = 64 << 20;
/// [`Options::memory`] when it is 0: the checks' most, and the most of each other part.
pub const MEMORY: usize = 128 << 20;
/// The least [`Options::memory`] that mounts a volume, of any cluster size; written to, one of some 100,000 clusters.
pub const MEMORY_LEAST: usize = 1 << 20;

/// What a piece of `n` bytes takes of the kernel's heap: whole pages, a power of two of them, when it is large.
pub(crate) const fn given(n: usize) -> usize {
    if n > 2048 { let p = n.next_power_of_two(); if p < 4096 { 4096 } else { p } } else { n.next_multiple_of(16) + n / 2 }
}

/// The default [`Options::scan_limit`]: 4 GiB (131,072 directories in clusters of 32 KiB).
pub const SCAN_LIMIT: u64 = 4 << 30;

/// Bytes a directory unit's seal takes, with its share of the map: a leaf of 452 bytes, given 512, for 7 seals (a map filled
/// in order leaves its nodes half full), and the nodes above. tests/f1_hostile.rs counts it.
const SEAL_BYTES: usize = 120;

/// Why a mount is read-only.
const NO_MEMORY: &str = "its checks need more memory than the mount may keep";
const TOO_MUCH: &str = "its checks read more than the mount may";
/// Why [`Fs::mount`] only reads a volume whose FAT[1] says a disk error was met.
pub const DISK_ERROR: &str = "the volume is marked as having met a disk error";
const UNREAD: &str = "the FAT or a directory could not be read";
const CROSSED: &str = "two owners of one cluster, or a chain into a free one";

/// A mounted FAT volume.
pub struct Fs<D: BlockDevice> {
    pub(crate) dev: D,
    pub(crate) g: Geometry,
    pub(crate) read_only: bool,
    pub(crate) update_atime: bool,
    pub(crate) used_backup_boot: bool,
    /// Directory sectors and the FSInfo sector, by sector number.
    pub(crate) meta: cache::Cache,
    /// FAT sectors, by sector number within one FAT; written to every copy.
    pub(crate) fat: cache::Cache,
    pub(crate) chains: BTreeMap<u32, fat::Chain>,
    /// What the kept chains take, and the most they may.
    pub(crate) chain_bytes: usize,
    pub(crate) chains_most: usize,
    /// The most the kept names of directories take, and directories whose names alone are more.
    pub(crate) names_most: usize,
    pub(crate) unindexed: [u32; 8],
    pub(crate) dirs: BTreeMap<u32, dir::DirIndex>,
    pub(crate) next_free: u32,
    /// The free clusters, once counted from the FAT (never from FSInfo).
    pub(crate) free: Option<u32>,
    pub(crate) was_dirty: bool,
    pub(crate) hard_error: bool,
    pub(crate) marked: bool,
    pub(crate) fsinfo_ok: bool,
    pub(crate) fsinfo_free: Option<u32>,
    /// On a read-write mount: one bit per cluster, set while it is in use (seen in use by the mount, or
    /// taken since), kept for the volume's life. [`Fs::alloc`] never hands out a set cluster.
    pub(crate) in_use: Vec<u64>,
    /// On a read-write mount: one bit per cluster of a directory the mount saw (cleared when freed). A directory unit first read after the mount outside these must name no cluster.
    pub(crate) dir_bits: Vec<u64>,
    /// After a read-write mount's scan: units first read from now on are checked.
    pub(crate) strict: bool,
    /// The most directory seals this mount may keep (from the memory budget).
    pub(crate) seal_limit: usize,
    /// The most bytes of directories its scan may read.
    pub(crate) scan_limit: u64,
    /// Why it is read-only, once it is.
    pub(crate) ro_reason: Option<&'static str>,
    /// The most the read-write mount's scan held at once (its bitsets, the caches, the directory stack).
    pub(crate) mount_peak: usize,
}

impl<D: BlockDevice> Fs<D> {
    /// Read the boot sector (falling back to the backup at sector 6 if the primary is damaged),
    /// verify FAT[0]'s media byte against BPB_Media, and get ready. Nothing is written.
    pub fn mount(mut dev: D, options: Options) -> Result<Fs<D>> {
        let blocks = dev.blocks();
        if blocks == 0 {
            return Err(Error::NotFat("the device is empty"));
        }
        let mut b = [0u8; BLOCK_SIZE];
        let mut used_backup_boot = false;
        let g = match dev.read(0, &mut b).map_err(Error::from).and_then(|()| Geometry::parse(&b, blocks)) {
            Ok(g) => g,
            Err(primary_err) => {
                // The backup is at sector 6 of the volume's own sectors, of whatever size it says they are.
                let mut bk = [0u8; BLOCK_SIZE];
                let found = [1, 2, 4, 8].into_iter().filter(|s| s * 6 < blocks).find_map(|s| {
                    dev.read(s * 6, &mut bk).ok()?;
                    Geometry::parse(&bk, blocks).ok().filter(|g| u64::from(g.bytes_per_sector) == s * BLOCK_SIZE as u64)
                });
                let Some(g) = found else { return Err(primary_err) };
                b = bk;
                used_backup_boot = true;
                g
            }
        };
        let bpb_media = b[21];
        let bps = g.bytes_per_sector as usize;
        let fat_place = cache::FatPlace {
            first: u64::from(g.reserved_sectors),
            size: u64::from(g.fat_sectors),
            read: u64::from(g.active_fat.unwrap_or(0)),
            write: match g.active_fat {
                Some(a) => alloc::vec![u64::from(a)],
                None => (0..u64::from(g.fats)).collect(),
            },
        };
        let mut fs = Fs {
            dev,
            meta: cache::Cache::new(SECTOR_CACHE, bps, None),
            fat: cache::Cache::new(SECTOR_CACHE, bps, Some(fat_place)),
            g,
            read_only: options.read_only,
            update_atime: options.update_atime,
            used_backup_boot,
            chains: BTreeMap::new(),
            chain_bytes: 0,
            chains_most: 0,
            names_most: 0,
            // No directory begins at cluster 1.
            unindexed: [1; 8],
            dirs: BTreeMap::new(),
            next_free: 2,
            free: None,
            was_dirty: false,
            hard_error: false,
            marked: false,
            fsinfo_ok: false,
            fsinfo_free: None,
            in_use: Vec::new(),
            dir_bits: Vec::new(),
            strict: false,
            seal_limit: 0,
            scan_limit: 0,
            ro_reason: options.read_only.then_some("mounted read-only"),
            mount_peak: 0,
        };
        fs.meta.clusters(u64::from(fs.g.first_data_sector), u64::from(fs.g.sectors_per_cluster));
        // The memory budget: three bitsets while mounting (two kept) and the FAT's seals; what is left is for
        // the directories' seals. A volume that does not fit mounts read-only.
        let budget = if options.memory_budget == 0 { MEMORY_BUDGET } else { options.memory_budget };
        let budget = budget.min(fs.share_out(if options.memory == 0 { MEMORY } else { options.memory })?);
        let bits = given((fs.g.max_cluster() as usize / 64 + 1) * 8);
        let fat_units = (u64::from(fs.g.fat_sectors) * u64::from(fs.g.bytes_per_sector)).div_ceil(fs.fat.unit());
        let fixed = (3 * bits).saturating_add(given(fat_units as usize * 32));
        fs.seal_limit = budget.saturating_sub(fixed) / SEAL_BYTES;
        let scan_limit = if options.scan_limit == 0 { SCAN_LIMIT } else { options.scan_limit };
        let fat_bytes = u64::from(fs.g.fat_sectors) * u64::from(fs.g.bytes_per_sector);
        fs.scan_limit = scan_limit.saturating_sub(fat_bytes);
        if fs.seal_limit < 64 {
            fs.only_read(NO_MEMORY);
        } else if fat_bytes > scan_limit {
            fs.only_read(TOO_MUCH);
        }
        if !fs.read_only {
            if fs.fat.seal_on() {
                fs.meta.seal_sectors();
            } else {
                fs.only_read(NO_MEMORY);
            }
        }
        let fat0 = fs.fat_get(0)?;
        if (fat0 & 0xFF) as u8 != bpb_media {
            return Err(Error::Corrupt("FAT[0] media byte does not match BPB_Media"));
        }
        let mask = fs.clean_mask();
        if mask != 0 {
            let v = fs.fat_get(1)?;
            fs.was_dirty = v & mask == 0;
            fs.hard_error = v & (mask >> 1) == 0;
            if fs.hard_error {
                // What the disk could not read or write then may lie anywhere: nothing more is put on it until it was checked.
                // A volume only not taken out cleanly is written on ([`Fs::was_dirty`]), and stays marked so.
                fs.only_read(DISK_ERROR);
            }
        }
        if let Some(s) = fs.g.fsinfo_sector {
            let (sec, at) = fs.meta_slot(u64::from(s))?;
            let d = &sec.data[at..];
            let le = |o: usize| u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
            if le(0) == 0x4161_5252 && le(484) == 0x6141_7272 && le(508) == 0xAA55_0000 {
                let free = le(488);
                let next = le(492);
                fs.fsinfo_ok = true;
                if free <= fs.g.clusters {
                    fs.fsinfo_free = Some(free);
                }
                if next >= 2 && next <= fs.g.max_cluster() {
                    fs.next_free = next;
                }
            }
        }
        if !fs.read_only {
            fs.scan_ownership();
        }
        Ok(fs)
    }

    /// Whether cluster `c` is marked in use (always false on a read-only mount).
    pub(crate) fn is_owned(&self, c: u32) -> bool {
        self.in_use.get((c / 64) as usize).is_some_and(|w| w & (1u64 << (c % 64)) != 0)
    }

    pub(crate) fn own(&mut self, c: u32, on: bool) {
        if let Some(w) = self.in_use.get_mut((c / 64) as usize) {
            if on {
                *w |= 1u64 << (c % 64);
            } else {
                *w &= !(1u64 << (c % 64));
            }
        }
    }

    /// Gives each part its share of `memory`; what is left, for the checks. A twelfth each for the FAT's sectors and the
    /// directories', about a sixth for chains and a fifth for names, as far as each has a use for it.
    fn share_out(&mut self, memory: usize) -> Result<usize> {
        let cluster = self.g.cluster_bytes() as usize;
        // A call holds a cluster while another is taken in, and the names it was given.
        let rest = memory.saturating_sub((48 << 10) + 2 * given(cluster));
        let (fat, meta) = (cache::slot_bytes(self.fat.unit() as usize), cache::slot_bytes(self.meta.unit() as usize));
        let most = SECTOR_CACHE * BLOCK_SIZE * 5 / 4;
        let (fat, meta) = ((rest / 12).min(most).max(fat), (rest / 12).min(most).max(meta));
        let rest = rest.saturating_sub(fat + meta);
        let (chains, names) = ((rest / 5).min(fat::CHAINS_MOST), (rest / 4).min(DIR_CACHE_BYTES));
        if memory < MEMORY_LEAST {
            return Err(Error::NoMemory);
        }
        self.fat.limit(fat);
        self.meta.limit(meta);
        (self.chains_most, self.names_most) = (chains, names);
        Ok(rest - chains - names)
    }

    /// Read-only from now on; the first reason is the one kept.
    fn only_read(&mut self, why: &'static str) {
        self.read_only = true;
        self.ro_reason.get_or_insert(why);
    }

    /// Why nothing can be written, or `None` when it can.
    pub fn read_only_reason(&self) -> Option<&'static str> {
        if self.read_only { self.ro_reason.or(Some("mounted read-only")) } else { None }
    }

    /// A change that had begun to be written stopped on an error: what is on the disk and in the caches may give a cluster
    /// two names, or a name to a cluster that is given back next, so nothing is written on top of it.
    pub(crate) fn begun<T>(&mut self, r: Result<T>) -> Result<T> {
        match &r {
            Err(Error::NoMemory) => self.distrust("a change stopped halfway for want of memory"),
            Err(_) => self.distrust("a change stopped halfway on an error of the disk"),
            Ok(_) => {}
        }
        r
    }

    /// The device can no longer be trusted: read-only from now on, and nothing still in the caches is written.
    pub(crate) fn distrust(&mut self, why: &'static str) {
        self.only_read(why);
        self.fat.frozen = true;
        self.meta.frozen = true;
    }

    /// Before a read-write mount is allowed: every cluster has one owner at most. Falls back to read-only
    /// (and keeps nothing) when it cannot say so.
    fn scan_ownership(&mut self) {
        if let Err(why) = self.owners_ok() {
            self.only_read(why);
            self.in_use = Vec::new();
            self.fat.seal_off();
            self.meta.seal_off();
            self.dir_bits = Vec::new();
        } else {
            // From now on a directory unit first read outside the directories must name no cluster.
            self.strict = true;
        }
    }

    /// One pass over the FAT, sector by sector (about one read per FAT sector, whatever the chains look like),
    /// gives two bitsets: in use (entry not 0) and has a predecessor (some entry links to it). A second link
    /// to a cluster is a shared cluster. Every link must lead to a cluster in use. Then each directory
    /// entry's first cluster (and the root's) must be in use, have no predecessor and be no other entry's
    /// first cluster: so no chain is shared, none runs into another or loops back into itself (a loop
    /// reached from a first cluster either contains it, which gives it a predecessor, or is entered from
    /// outside, which gives a cluster two). Chain lengths against file sizes are checked when a file is used
    /// ([`Fs::file_chain`]); a directory's length by its capacity. Memory: two bits per cluster while
    /// mounting, one kept (plus the FAT's seal, 8 bytes per FAT sector).
    fn owners_ok(&mut self) -> core::result::Result<(), &'static str> {
        let max = self.g.max_cluster();
        let words = max as usize / 64 + 1;
        let mut in_use: Vec<u64> = Vec::new();
        let mut pred: Vec<u64> = Vec::new();
        if in_use.try_reserve_exact(words).is_err() || pred.try_reserve_exact(words).is_err() {
            return Err(NO_MEMORY);
        }
        let mut dir_bits: Vec<u64> = Vec::new();
        if dir_bits.try_reserve_exact(words).is_err() {
            return Err(NO_MEMORY);
        }
        in_use.resize(words, 0);
        pred.resize(words, 0);
        dir_bits.resize(words, 0);
        let bit = |c: u32| ((c / 64) as usize, 1u64 << (c % 64));
        let eoc_from = self.g.eoc() - 7;
        let bad = self.g.bad_mark();
        let link = |v: u32| -> Option<u32> {
            if v == 0 || v >= eoc_from || v == bad || v < 2 || v > max { None } else { Some(v) }
        };
        // Records entry `v` of cluster `c`; false on a second link to one cluster.
        let mut note = |c: u32, v: u32, in_use: &mut [u64]| -> bool {
            if v == 0 {
                return true;
            }
            let (w, b) = bit(c);
            in_use[w] |= b;
            if let Some(n) = link(v) {
                let (w, b) = bit(n);
                if pred[w] & b != 0 {
                    return false;
                }
                pred[w] |= b;
            }
            true
        };
        match self.g.fat_type {
            FatType::Fat12 => {
                for c in 2..=max {
                    let Ok(v) = self.fat_get(c) else { return Err(UNREAD) };
                    if !note(c, v, &mut in_use) {
                        return Err(CROSSED);
                    }
                }
            }
            FatType::Fat16 | FatType::Fat32 => {
                let size = if self.g.fat_type == FatType::Fat16 { 2usize } else { 4 };
                // A unit of the FAT's cache (4 KiB) at a time: one read each.
                let unit = self.fat.unit() as usize;
                if unit < size {
                    return Err(UNREAD);
                }
                let per = (unit / size) as u64;
                let fat_bytes = u64::from(self.g.fat_sectors) * u64::from(self.g.bytes_per_sector);
                for key in 0..fat_bytes.div_ceil(unit as u64) {
                    let first = key * per;
                    if first > u64::from(max) {
                        break;
                    }
                    // A unit that cannot be read is never skipped: its clusters would look free.
                    let Ok(s) = self.fat_slot(key) else { return Err(UNREAD) };
                    for (i, e) in s.data.chunks_exact(size).enumerate() {
                        let c = first + i as u64;
                        if c > u64::from(max) {
                            break;
                        }
                        if c < 2 {
                            continue;
                        }
                        let v = if size == 2 {
                            u32::from(u16::from_le_bytes([e[0], e[1]]))
                        } else {
                            u32::from_le_bytes([e[0], e[1], e[2], e[3]]) & 0x0FFF_FFFF
                        };
                        if !note(c as u32, v, &mut in_use) {
                            return Err(CROSSED);
                        }
                    }
                }
            }
        }
        let bits = (in_use.capacity() + pred.capacity()) * 8;
        self.mount_peak = self.mount_peak.max(bits + self.held_by_caches());
        // Every link leads to a cluster in use (else the free cluster could be given to another file).
        if pred.iter().zip(&in_use).any(|(p, u)| p & !u != 0) {
            return Err(CROSSED);
        }
        // A first cluster: in use, no predecessor, no other entry's; marked as having one from now on.
        let mut head = |c: u32| -> bool {
            if c < 2 || c > max {
                return false;
            }
            let (w, b) = bit(c);
            if in_use[w] & b == 0 || pred[w] & b != 0 {
                return false;
            }
            pred[w] |= b;
            true
        };
        let root = self.root_id();
        if root != 0 && !head(root) {
            return Err(CROSSED);
        }
        // Directories still to look into, each with the one that names it.
        let mut todo: Vec<(u32, u32)> = Vec::new();
        if todo.try_reserve(1).is_err() {
            return Err(NO_MEMORY);
        }
        todo.push((root, root));
        while let Some((dir, parent)) = todo.pop() {
            // The directory's clusters marked as a directory's (the fixed root read and sealed whole): a unit of
            // them first read later is past its end mark, free whatever it holds.
            if !self.mark_dir(dir, &mut dir_bits) {
                return Err(UNREAD);
            }
            let mut at = 0;
            let mut dots = 0;
            loop {
                match self.scan(dir, at) {
                    Ok(dir::Scan::End(_)) => break,
                    Ok(dir::Scan::Item(raw)) => {
                        at = raw.slot + 1;
                        if name::is_dot(&raw.e) {
                            // The first two slots say what it is and where it hangs; no other is looked at.
                            let c = self.cluster_of(&raw.e);
                            dots += u32::from(match (raw.slot, raw.e[1]) {
                                (0, b' ') => c == dir,
                                (1, b'.') => c == parent || (parent == root && c == 0),
                                _ => false,
                            });
                            continue;
                        }
                        let e = self.to_entry(dir, &raw);
                        if e.is_dir() {
                            // A directory is never cluster 0 (the root) and is scanned once (its first cluster is
                            // no other entry's), so the walk ends.
                            if !head(e.cluster) {
                                return Err(CROSSED);
                            }
                            if todo.try_reserve(1).is_err() {
                                return Err(NO_MEMORY);
                            }
                            todo.push((e.cluster, dir));
                        } else if e.cluster == 0 {
                            if e.size != 0 {
                                return Err("a file with bytes and no cluster");
                            }
                        } else if !head(e.cluster) {
                            return Err(CROSSED);
                        }
                    }
                    Err(_) => return Err(UNREAD),
                }
                self.within_limits(&todo)?;
            }
            // Asked of one without a name in it too: its clusters were read all the same.
            self.within_limits(&todo)?;
            if dir != root && dots != 2 {
                // A `..` that lies would let a directory be moved into itself, and lost.
                return Err("a directory whose '.' or '..' is wrong");
            }
            self.mount_peak = self.mount_peak.max(bits + self.held_by_caches() + todo.capacity() * 8);
        }
        drop(pred);
        self.in_use = in_use;
        self.dir_bits = dir_bits;
        Ok(())
    }

    /// Whether the mount's scan is still within its memory and its reading; past either it stops there.
    fn within_limits(&self, todo: &Vec<(u32, u32)>) -> core::result::Result<(), &'static str> {
        let seals = self.meta.seals();
        if seals + todo.capacity() * 16 / SEAL_BYTES > self.seal_limit {
            return Err(NO_MEMORY);
        }
        if seals as u64 * self.meta.unit() > self.scan_limit {
            return Err(TOO_MUCH);
        }
        Ok(())
    }

    /// Directory (or FSInfo) sector `key`, through the cache; a sector that changed on the device, or one first
    /// read after the mount that names a cluster, makes the volume read-only at once, and nothing more is written.
    pub(crate) fn meta_slot(&mut self, sector: u64) -> Result<(&mut cache::Slot, usize)> {
        let (key, at) = self.meta.unit_of(sector);
        if let Err(e) = self.meta.load(&mut self.dev, key) {
            if self.meta.changed {
                self.distrust("a directory changed on the device between two reads");
            }
            return Err(e);
        }
        if self.strict && self.meta.fresh {
            // First read after the mount: past a directory's end (free, whatever it holds) if the cluster is a
            // directory's; otherwise (a stale handle into a cluster taken since) it must name no cluster.
            let fds = u64::from(self.g.first_data_sector);
            let spc = u64::from(self.g.sectors_per_cluster);
            let theirs = key >= fds && {
                let c = ((key - fds) / spc + 2) as u32;
                self.dir_bits.get((c / 64) as usize).is_some_and(|w| w & (1u64 << (c % 64)) != 0)
            };
            let fat32 = self.g.fat_type == FatType::Fat32;
            if !theirs && self.meta.get(key).is_ok_and(|s| cache::names_a_cluster(&s.data, fat32)) {
                self.distrust("a directory unit the mount did not see names a cluster");
                return Err(Error::Corrupt("a directory unit the mount did not see names a cluster"));
            }
        }
        Ok((self.meta.get(key)?, at))
    }

    /// Mark directory `dir`'s clusters in `bits` (at most 65,536 entries' worth); the fixed root (0) is read
    /// and sealed whole instead.
    fn mark_dir(&mut self, dir: u32, bits: &mut [u64]) -> bool {
        if dir == 0 {
            let first = u64::from(self.g.first_root_sector);
            let n = (u64::from(self.g.root_entries) * 32).div_ceil(u64::from(self.g.bytes_per_sector));
            return (first..first + n).all(|s| self.meta_slot(s).is_ok());
        }
        let lim = self.g.max_dir_clusters();
        let mut i = 0;
        loop {
            let run = match self.chain(dir, lim) {
                Ok(ch) => ch.run(i),
                Err(_) => return false,
            };
            let Some((c, n)) = run else { return true };
            for k in c..c + n {
                if let Some(w) = bits.get_mut((k / 64) as usize) {
                    *w |= 1u64 << (k % 64);
                }
            }
            i += n;
        }
    }

    /// Cluster `c` is no longer a directory's (freed or given back). A cluster taken for a directory is not
    /// marked: it goes into the cache zeroed and sealed ([`Fs::zero_dir_cluster`]), so it is never read first.
    pub(crate) fn clear_dir(&mut self, c: u32) {
        if let Some(w) = self.dir_bits.get_mut((c / 64) as usize) {
            *w &= !(1u64 << (c % 64));
        }
    }

    fn held_by_caches(&self) -> usize {
        self.fat.bytes() + self.meta.bytes() + self.chain_bytes + self.dir_bits.capacity() * 8
    }

    /// For tests only: the bytes this mount holds now (the in-use bitset, the sector caches with the FAT's seals,
    /// the cached chains' runs) and the most its read-write scan held at once.
    #[doc(hidden)]
    pub fn test_only_memory(&self) -> (usize, usize) {
        (self.in_use.capacity() * 8 + self.held_by_caches(), self.mount_peak)
    }

    /// For tests only: the memory budget's limit on directory seals, and how many are kept.
    #[doc(hidden)]
    pub fn test_only_seals(&self) -> (usize, usize) {
        (self.seal_limit, self.meta.seals())
    }

    /// For tests only: stop checking FAT sectors against their seal, so the in-use bitset alone stands
    /// between a device that changes the FAT and another file's clusters.
    #[doc(hidden)]
    pub fn test_only_unseal_fat(&mut self) {
        self.fat.seal_off();
    }

    /// The volume's layout, as its boot sector gives it.
    /// Whether mounting fell back to the backup boot sector (sector 6).
    pub fn used_backup_boot(&self) -> bool {
        self.used_backup_boot
    }

    pub fn geometry(&self) -> &Geometry {
        &self.g
    }

    /// Whether the volume was marked dirty (not cleanly unmounted) when mounted, as every stick pulled out early is: it is
    /// written on, a person is told, and it stays marked when it is unmounted, so that whoever checks volumes still offers to.
    pub fn was_dirty(&self) -> bool {
        self.was_dirty
    }

    /// Whether the volume said a disk error was met when it was last used: it is then only read ([`DISK_ERROR`]).
    pub fn had_disk_error(&self) -> bool {
        self.hard_error
    }

    /// FSInfo's free count, as it says: a hint, maybe wrong.
    pub fn fsinfo_free_hint(&self) -> Option<u32> {
        self.fsinfo_free
    }

    /// The free clusters, counted from the FAT the first time it is asked (and kept up to date after).
    pub fn free_clusters(&mut self) -> Result<u32> {
        if let Some(f) = self.free {
            return Ok(f);
        }
        let mut n = 0;
        for c in 2..=self.g.max_cluster() {
            if self.fat_get(c)? == 0 {
                n += 1;
            }
        }
        self.free = Some(n);
        Ok(n)
    }

    /// The root directory.
    pub fn root(&self) -> Entry {
        Entry {
            name: String::from("/"),
            short_name: String::new(),
            attributes: ATTR_DIRECTORY,
            size: 0,
            cluster: self.root_id(),
            created: Timestamp::default(),
            modified: Timestamp::default(),
            accessed: Timestamp::default(),
            loc: None,
            nameless: false,
        }
    }

    /// Whether nothing can be written: mounted so, or a structure of the disk was found broken since.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// The root directory's first cluster (0: the fixed root of FAT12/16).
    pub fn root_cluster(&self) -> u32 {
        self.root_id()
    }

    pub(crate) fn root_id(&self) -> u32 {
        if self.g.fat_type == FatType::Fat32 { self.g.root_cluster } else { 0 }
    }

    pub(crate) fn clean_mask(&self) -> u32 {
        match self.g.fat_type {
            FatType::Fat12 => 0,
            FatType::Fat16 => 0x8000,
            FatType::Fat32 => 0x0800_0000,
        }
    }

    /// Before every change: refuse on a read-only mount, and mark the volume dirty the first time.
    pub(crate) fn modify(&mut self) -> Result<()> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        // Near the memory budget (a change seals a few units more at most): write what is held, then read-only.
        if self.strict && self.meta.seals() + 64 > self.seal_limit {
            self.sync()?;
            self.only_read(NO_MEMORY);
            return Err(Error::ReadOnly);
        }
        if !self.marked {
            let mask = self.clean_mask();
            if mask != 0 {
                let v = self.fat_get(1)?;
                self.fat_set(1, v & !mask)?;
                // The dirty bit goes to the disk at once: a cut after this point is then known.
                self.fat.flush(&mut self.dev)?;
                self.dev.flush()?;
            }
            self.marked = true;
        }
        Ok(())
    }

    /// What the disk says of the writes it took ([`BlockDevice::write_failed`]).
    pub fn write_failed(&self) -> bool {
        self.dev.write_failed()
    }

    /// Write every change to the device (FAT first, then directories, then FSInfo) and flush it. The volume
    /// stays marked dirty while mounted.
    pub fn sync(&mut self) -> Result<()> {
        if self.read_only {
            return Ok(());
        }
        self.fat.flush(&mut self.dev)?;
        self.meta.flush(&mut self.dev)?;
        if self.marked && self.fsinfo_ok {
            if let Some(s) = self.g.fsinfo_sector {
                let free = self.free.unwrap_or(0xFFFF_FFFF);
                let next = self.next_free;
                let (sec, _) = self.meta_slot(u64::from(s))?;
                sec.data[488..492].copy_from_slice(&free.to_le_bytes());
                sec.data[492..496].copy_from_slice(&next.to_le_bytes());
                sec.dirty = true;
                self.meta.flush(&mut self.dev)?;
            }
        }
        self.dev.flush()?;
        Ok(())
    }

    /// Write everything, mark the volume clean again (if it was clean when mounted) and give the device back.
    pub fn unmount(mut self) -> Result<D> {
        // FSInfo's free count left right at a clean unmount, counted once if it never was: 0xFFFFFFFF ("unknown")
        // is allowed, but fsck.fat calls it "Free cluster summary uninitialized" and others count again (ค5.7)
        if self.marked && self.fsinfo_ok && !self.read_only && self.free.is_none() {
            self.free_clusters()?;
        }
        self.sync()?;
        // A volume found changing under us (read-only since) stays marked dirty: nothing more is written. So does one whose disk
        // took a write and lost it.
        if self.marked && !self.was_dirty && !self.read_only && !self.dev.write_failed() {
            let mask = self.clean_mask();
            if mask != 0 {
                let v = self.fat_get(1)?;
                self.fat_set(1, v | mask)?;
                self.fat.flush(&mut self.dev)?;
                self.dev.flush()?;
            }
        }
        Ok(self.dev)
    }
}
