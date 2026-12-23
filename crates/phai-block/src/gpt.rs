//! A GUID Partition Table, from the UEFI Specification 2.10, chapter 5 ("GUID Partition Table (GPT) Disk
//! Layout"): the protective MBR (5.2.3), the GPT header (5.3.2, table 5.5), the partition entries (5.3.3,
//! table 5.6) and the backup copy at the disk's end (5.3.1). CRC32 is the one the spec names (IEEE 802.3,
//! reflected).
//!
//! **Lifted from phai-install** (`crates/phai-install/src/gpt.rs`, the installer's table writer): [`Guid`] and
//! its text form, [`types`], [`LEGACY_BIOS_BOOTABLE`], [`crc32`], [`usable`], the entry and header layout and
//! [`write`], made no_std (the GUID's text parsed without a `String`) and given the block size as a value
//! instead of 512 alone, so a 4096-byte disk is written and read too. The reader ([`read`]) is new: phai-install
//! only writes tables.
//!
//! # What the reader distrusts
//!
//! Every field of a header is checked before it is used (5.3.2's validity rules): the signature, the header's
//! size (92 up to a block) and its CRC32 with its own field zero, `MyLBA` (1 for the primary, the last block for
//! the backup), the usable range inside the disk and outside both copies, the entry array's place (inside the
//! disk, outside the usable range), its entry size (128 x 2^n) and count, at most [`MAX_ARRAY_BYTES`] bytes of
//! entries in all, and the array's CRC32. A partition outside the usable range, ending before it starts, or
//! overlapping another, makes the table broken. When the primary is broken the backup is read; when both are,
//! the disk has no table the kernel will use.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::{BlockDevice, Error};

/// Entries a written table holds (the spec's minimum array is 16 KiB: 128 entries of 128 bytes).
pub const ENTRIES: u32 = 128;
pub const ENTRY_SIZE: u32 = 128;
/// Partitions start on 1 MiB boundaries, as every tool since 2010 does (in bytes, for any block size).
pub const ALIGN_BYTES: u64 = 1 << 20;
/// The largest entry array the reader takes: 1 MiB (8,192 entries of 128 bytes), far past any real disk's
/// 128, small enough that a header lying about its count costs at most that much memory.
pub const MAX_ARRAY_BYTES: u64 = 1 << 20;

/// A GUID in the order it is written (mixed-endian, appendix A of the spec).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Guid(pub [u8; 16]);

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

impl Guid {
    /// The unused entry's type.
    pub const ZERO: Guid = Guid([0; 16]);

    /// From its text form `C12A7328-F81F-11D2-BA4B-00A0C93EC93B`: the first three groups are stored
    /// little-endian, the last two as they read.
    pub fn parse(text: &str) -> Option<Guid> {
        let t = text.as_bytes();
        if t.len() != 36 || [8, 13, 18, 23].iter().any(|&i| t[i] != b'-') {
            return None;
        }
        let digits: Vec<u8> = t.iter().copied().filter(|c| *c != b'-').collect();
        if digits.len() != 32 {
            return None;
        }
        let mut b = [0u8; 16];
        for (i, byte) in b.iter_mut().enumerate() {
            *byte = hex(digits[i * 2])? << 4 | hex(digits[i * 2 + 1])?;
        }
        b[0..4].reverse();
        b[4..6].reverse();
        b[6..8].reverse();
        Some(Guid(b))
    }

    /// A random GUID (version 4, RFC 9562) from 16 random bytes.
    pub fn from_random(mut r: [u8; 16]) -> Guid {
        r[7] = (r[7] & 0x0f) | 0x40;
        r[8] = (r[8] & 0x3f) | 0x80;
        Guid(r)
    }

    pub fn to_text(&self) -> String {
        let b = self.0;
        alloc::format!(
            "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
            b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
        )
    }
}

/// Partition types (spec table 5.7, and the Linux types from the Discoverable Partitions Specification).
pub mod types {
    pub const EFI_SYSTEM: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
    pub const BIOS_BOOT: &str = "21686148-6449-6E6F-744E-656564454649";
    pub const LINUX_FS: &str = "0FC63DAF-8483-4772-8E79-3D69D8477DE4";
    pub const LINUX_SWAP: &str = "0657FD6D-A4AB-43C4-84E5-0933C84B4F4F";
}

/// Attribute bit 2: "Legacy BIOS Bootable" (table 5.8).
pub const LEGACY_BIOS_BOOTABLE: u64 = 1 << 2;

/// One partition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partition {
    pub type_guid: Guid,
    pub unique_guid: Guid,
    pub first_lba: u64,
    /// Inclusive, as the spec counts.
    pub last_lba: u64,
    pub attributes: u64,
    /// At most 36 UTF-16 code units; read with U+FFFD for broken surrogates, up to the first NUL.
    pub name: String,
}

/// CRC32 as the spec uses it (5.3.2: the same as IEEE 802.3), from `phai_crypto::crc`.
pub use phai_crypto::crc::crc32;

/// Why a table cannot be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteError {
    TooSmall,
    Overlap(usize),
    OutsideUsable(usize),
    NameTooLong(usize),
    TooMany,
    BadBlockSize,
}

/// A written table's bytes: what goes at the start of the disk (LBA 0 to the end of the primary entries) and
/// what goes at its end (the backup entries and header).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub start: Vec<u8>,
    pub end: Vec<u8>,
    /// The block where `end` begins.
    pub end_lba: u64,
}

/// Blocks the written entry array takes on a disk of `block`-byte blocks.
pub fn entry_blocks(block: u64) -> u64 {
    (u64::from(ENTRIES) * u64::from(ENTRY_SIZE)).div_ceil(block)
}

/// The first and last block a partition may use on a disk of `blocks` blocks (5.3.2: after the primary
/// entries, before the backup ones).
pub fn usable(block: u64, blocks: u64) -> Option<(u64, u64)> {
    let first = 2 + entry_blocks(block);
    let last = blocks.checked_sub(2 + entry_blocks(block))?;
    (last > first).then_some((first, last))
}

/// Rounds `lba` up to the next 1 MiB boundary.
pub fn align_up(block: u64, lba: u64) -> u64 {
    let a = (ALIGN_BYTES / block).max(1);
    lba.div_ceil(a) * a
}

fn entry_bytes(p: &Partition) -> Vec<u8> {
    let mut e = vec![0u8; ENTRY_SIZE as usize];
    e[0..16].copy_from_slice(&p.type_guid.0);
    e[16..32].copy_from_slice(&p.unique_guid.0);
    e[32..40].copy_from_slice(&p.first_lba.to_le_bytes());
    e[40..48].copy_from_slice(&p.last_lba.to_le_bytes());
    e[48..56].copy_from_slice(&p.attributes.to_le_bytes());
    for (i, unit) in p.name.encode_utf16().enumerate() {
        e[56 + i * 2..58 + i * 2].copy_from_slice(&unit.to_le_bytes());
    }
    e
}

#[allow(clippy::too_many_arguments)]
fn header(block: u64, disk: Guid, first: u64, last: u64, my_lba: u64, alternate_lba: u64, entries_lba: u64, entries_crc: u32) -> Vec<u8> {
    let mut h = vec![0u8; block as usize];
    h[0..8].copy_from_slice(b"EFI PART");
    h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    h[12..16].copy_from_slice(&92u32.to_le_bytes());
    h[24..32].copy_from_slice(&my_lba.to_le_bytes());
    h[32..40].copy_from_slice(&alternate_lba.to_le_bytes());
    h[40..48].copy_from_slice(&first.to_le_bytes());
    h[48..56].copy_from_slice(&last.to_le_bytes());
    h[56..72].copy_from_slice(&disk.0);
    h[72..80].copy_from_slice(&entries_lba.to_le_bytes());
    h[80..84].copy_from_slice(&ENTRIES.to_le_bytes());
    h[84..88].copy_from_slice(&ENTRY_SIZE.to_le_bytes());
    h[88..92].copy_from_slice(&entries_crc.to_le_bytes());
    let crc = crc32(&h[0..92]);
    h[16..20].copy_from_slice(&crc.to_le_bytes());
    h
}

/// The protective MBR (5.2.3, table 5.4): one partition of type 0xEE from LBA 1 to the disk's end (or
/// 0xFFFFFFFF past 2^32 blocks), signature 0x55AA; `boot_code` (up to 440 bytes) first when given.
fn protective_mbr(block: u64, blocks: u64, boot_code: &[u8]) -> Vec<u8> {
    let mut m = vec![0u8; block as usize];
    let n = boot_code.len().min(440);
    m[..n].copy_from_slice(&boot_code[..n]);
    let p = &mut m[446..462];
    p[1..4].copy_from_slice(&[0x00, 0x02, 0x00]);
    p[4] = 0xEE;
    p[5..8].copy_from_slice(&[0xFF, 0xFF, 0xFF]);
    p[8..12].copy_from_slice(&1u32.to_le_bytes());
    let size = u32::try_from(blocks - 1).unwrap_or(u32::MAX);
    p[12..16].copy_from_slice(&size.to_le_bytes());
    m[510] = 0x55;
    m[511] = 0xAA;
    m
}

/// The whole table for a disk of `blocks` blocks of `block` bytes.
pub fn write(block: u64, blocks: u64, disk: Guid, parts: &[Partition], boot_code: &[u8]) -> Result<Written, WriteError> {
    if block < 512 || !block.is_power_of_two() {
        return Err(WriteError::BadBlockSize);
    }
    let (first, last) = usable(block, blocks).ok_or(WriteError::TooSmall)?;
    if parts.len() > ENTRIES as usize {
        return Err(WriteError::TooMany);
    }
    for (i, p) in parts.iter().enumerate() {
        if p.first_lba < first || p.last_lba > last || p.last_lba < p.first_lba {
            return Err(WriteError::OutsideUsable(i));
        }
        if p.name.encode_utf16().count() > 36 {
            return Err(WriteError::NameTooLong(i));
        }
        if parts[..i].iter().any(|q| p.first_lba <= q.last_lba && q.first_lba <= p.last_lba) {
            return Err(WriteError::Overlap(i));
        }
    }
    let eb = entry_blocks(block);
    let mut entries = vec![0u8; (eb * block) as usize];
    for (i, p) in parts.iter().enumerate() {
        let at = i * ENTRY_SIZE as usize;
        entries[at..at + ENTRY_SIZE as usize].copy_from_slice(&entry_bytes(p));
    }
    let entries_crc = crc32(&entries[..(ENTRIES * ENTRY_SIZE) as usize]);
    let backup_lba = blocks - 1;
    let backup_entries_lba = blocks - 1 - eb;
    let mut start = protective_mbr(block, blocks, boot_code);
    start.extend(header(block, disk, first, last, 1, backup_lba, 2, entries_crc));
    start.extend(&entries);
    let mut end = entries;
    end.extend(header(block, disk, first, last, backup_lba, 1, backup_entries_lba, entries_crc));
    Ok(Written { start, end, end_lba: backup_entries_lba })
}

// ---- reading ----

/// Which copy a table was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Primary,
    Backup,
}

/// Why a copy of the table is not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    /// No "EFI PART" where the header should be.
    NoSignature,
    HeaderSize,
    HeaderCrc,
    /// `MyLBA` is not where the header was read.
    MyLba,
    /// The usable range is empty, past the disk or over a header.
    UsableRange,
    /// The entry array's size, count or place is not allowed.
    EntryArray,
    EntriesCrc,
    /// A partition outside the usable range, ending before it starts, or overlapping another (its index).
    Partition(u32),
    /// The device failed to read the copy.
    Read(Error),
}

/// Why the disk has no table the kernel will use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// The device's block size or size cannot hold a GPT.
    Device,
    /// Both copies are broken: how the primary was, then the backup.
    Broken { primary: Broken, backup: Broken },
}

/// A partition table as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub disk_guid: Guid,
    pub first_usable: u64,
    pub last_usable: u64,
    /// Used entries, by their index in the array, in the array's order.
    pub partitions: Vec<(u32, Partition)>,
    /// The copy the table came from.
    pub source: Source,
    /// What was wrong with the copy not used (`None` when both are whole). A broken copy is the installer's or
    /// the repair tool's to write again, never the kernel's on its own.
    pub other: Option<Broken>,
    /// True when both primary and backup are individually valid but disagree on their contents.
    pub mismatch: bool,
    /// Whether LBA 0 holds a protective MBR (5.2.3): an 0xEE partition and the 0x55AA signature.
    pub protective_mbr: bool,
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn le64(b: &[u8], at: usize) -> u64 {
    let mut x = [0u8; 8];
    x.copy_from_slice(&b[at..at + 8]);
    u64::from_le_bytes(x)
}

/// One copy: its header at `my_lba`, checked, then its entries.
fn read_copy<D: BlockDevice>(dev: &mut D, my_lba: u64) -> Result<Table, Broken> {
    let bs = dev.block_size();
    let blocks = dev.blocks();
    let mut h = vec![0u8; bs];
    dev.read(my_lba, &mut h).map_err(Broken::Read)?;
    if &h[0..8] != b"EFI PART" {
        return Err(Broken::NoSignature);
    }
    let size = le32(&h, 12) as usize;
    if size < 92 || size > bs {
        return Err(Broken::HeaderSize);
    }
    let stored = le32(&h, 16);
    let mut z = h[..size].to_vec();
    z[16..20].fill(0);
    if crc32(&z) != stored {
        return Err(Broken::HeaderCrc);
    }
    if le64(&h, 24) != my_lba {
        return Err(Broken::MyLba);
    }
    let (first, last) = (le64(&h, 40), le64(&h, 48));
    // Past both headers (LBA 0, 1 and the last block), first <= last, inside the disk.
    if first < 2 || last < first || last >= blocks - 1 {
        return Err(Broken::UsableRange);
    }
    let entries_lba = le64(&h, 72);
    let count = le32(&h, 80);
    let esize = le32(&h, 84);
    if esize < 128 || !esize.is_power_of_two() {
        return Err(Broken::EntryArray);
    }
    let array = u64::from(count) * u64::from(esize);
    if array > MAX_ARRAY_BYTES {
        return Err(Broken::EntryArray);
    }
    let array_blocks = array.div_ceil(bs as u64);
    let Some(array_end) = entries_lba.checked_add(array_blocks) else { return Err(Broken::EntryArray) };
    // Between the primary header and the backup one, not over the usable range nor this copy's header.
    if entries_lba < 2 || array_end > blocks - 1 || (entries_lba <= last && first < array_end) || (entries_lba <= my_lba && my_lba < array_end) {
        return Err(Broken::EntryArray);
    }
    let mut arr = vec![0u8; (array_blocks as usize) * bs];
    if !arr.is_empty() {
        dev.read(entries_lba, &mut arr).map_err(Broken::Read)?;
    }
    if crc32(&arr[..array as usize]) != le32(&h, 88) {
        return Err(Broken::EntriesCrc);
    }
    let mut partitions = Vec::new();
    for i in 0..count {
        let e = &arr[(i as usize) * esize as usize..][..128];
        let mut t = [0u8; 16];
        t.copy_from_slice(&e[0..16]);
        if t == [0; 16] {
            continue;
        }
        let mut u = [0u8; 16];
        u.copy_from_slice(&e[16..32]);
        let (pf, pl) = (le64(e, 32), le64(e, 40));
        if pf < first || pl > last || pl < pf {
            return Err(Broken::Partition(i));
        }
        let units = (0..36).map(|k| u16::from_le_bytes([e[56 + 2 * k], e[57 + 2 * k]])).take_while(|&c| c != 0);
        let name: String = char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')).collect();
        partitions.push((i, Partition { type_guid: Guid(t), unique_guid: Guid(u), first_lba: pf, last_lba: pl, attributes: le64(e, 48), name }));
    }
    // Overlaps: sorted by start, each must end before the next starts (O(n log n), never n^2).
    let mut order: Vec<usize> = (0..partitions.len()).collect();
    phai_slots::sort_in_place(&mut order, |&a, &b| partitions[a].1.first_lba < partitions[b].1.first_lba);
    for w in order.windows(2) {
        if partitions[w[1]].1.first_lba <= partitions[w[0]].1.last_lba {
            return Err(Broken::Partition(partitions[w[1]].0));
        }
    }
    let mut g = [0u8; 16];
    g.copy_from_slice(&h[56..72]);
    Ok(Table {
        disk_guid: Guid(g),
        first_usable: first,
        last_usable: last,
        partitions,
        source: if my_lba == 1 { Source::Primary } else { Source::Backup },
        other: None,
        mismatch: false,
        protective_mbr: false,
    })
}

/// Reads the disk's GPT: the primary header at LBA 1, the backup at the last block. Both are checked; the
/// primary is used when whole, else the backup; [`Table::other`] says what was wrong with the one not used.
pub fn read<D: BlockDevice>(dev: &mut D) -> Result<Table, ReadError> {
    let bs = dev.block_size();
    let blocks = dev.blocks();
    if bs < 512 || !bs.is_power_of_two() || blocks < 6 {
        return Err(ReadError::Device);
    }
    let primary = read_copy(dev, 1);
    let backup = read_copy(dev, blocks - 1);
    let mut mbr = vec![0u8; bs];
    let protective = dev.read(0, &mut mbr).is_ok() && mbr[510] == 0x55 && mbr[511] == 0xAA && (0..4).any(|k| mbr[446 + 16 * k + 4] == 0xEE);
    let mut t = match (primary, backup) {
        (Ok(mut p), Ok(b)) => {
            p.other = None;
            p.mismatch = p.disk_guid != b.disk_guid
                || p.first_usable != b.first_usable
                || p.last_usable != b.last_usable
                || p.partitions != b.partitions;
            p
        }
        (Ok(mut p), Err(b)) => {
            p.other = Some(b);
            p
        }
        (Err(pe), Ok(mut b)) => {
            b.other = Some(pe);
            b
        }
        (Err(primary), Err(backup)) => return Err(ReadError::Broken { primary, backup }),
    };
    t.protective_mbr = protective;
    Ok(t)
}

/// Repairs a broken or mismatched GPT copy on `dev` when `allow_write` is true (off by default: callers
/// must opt in). **Not for a disk with a hole in its entries**: the used entries are written together, so with entry 2 empty
/// partition 3 becomes 2. Nothing calls it yet; whoever does keeps each entry's index first. Returns `Ok(true)` if a copy was rewritten, `Ok(false)` if no write was needed or allowed.
pub fn repair<D: BlockDevice>(dev: &mut D, prefer_backup: bool, allow_write: bool) -> Result<bool, ReadError> {
    if !allow_write {
        return Ok(false);
    }
    let bs = dev.block_size();
    let blocks = dev.blocks();
    if bs < 512 || !bs.is_power_of_two() || blocks < 6 {
        return Err(ReadError::Device);
    }
    let primary = read_copy(dev, 1);
    let backup = read_copy(dev, blocks - 1);
    let (src_table, write_backup) = match (&primary, &backup) {
        (Ok(p), Err(_)) => (p, true),
        (Err(_), Ok(b)) => (b, false),
        (Ok(p), Ok(b)) => {
            let differs = p.disk_guid != b.disk_guid
                || p.first_usable != b.first_usable
                || p.last_usable != b.last_usable
                || p.partitions != b.partitions;
            if !differs {
                return Ok(false);
            }
            if prefer_backup { (b, false) } else { (p, true) }
        }
        (Err(primary), Err(backup)) => {
            return Err(ReadError::Broken { primary: *primary, backup: *backup });
        }
    };
    let parts: Vec<Partition> = src_table.partitions.iter().map(|(_, p)| p.clone()).collect();
    let w = write(bs as u64, blocks, src_table.disk_guid, &parts, &[]).map_err(|_| ReadError::Device)?;
    if write_backup {
        for (i, chunk) in w.end.chunks(bs).enumerate() {
            dev.write(w.end_lba + i as u64, chunk).map_err(|_| ReadError::Device)?;
        }
    } else {
        for (i, chunk) in w.start[bs..].chunks(bs).enumerate() {
            dev.write(1 + i as u64, chunk).map_err(|_| ReadError::Device)?;
        }
    }
    dev.flush().map_err(|_| ReadError::Device)?;
    Ok(true)
}
