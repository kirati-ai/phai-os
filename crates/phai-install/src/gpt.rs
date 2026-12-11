//! A GUID Partition Table, written from the UEFI Specification 2.10, chapter 5 ("GUID Partition
//! Table (GPT) Disk Layout"): the protective MBR (5.2.3), the GPT header (5.3.2, table 5.5), the
//! partition entries (5.3.3, table 5.6) and the backup copy at the disk's end (5.3.1). CRC32 is
//! the one the spec names (the IEEE 802.3 polynomial, reflected).

/// The size of a logical block this writer uses: 512 bytes, as every disk the installer meets
/// reports (a 4096-byte native disk is refused by the plan, not written wrongly).
pub const BLOCK: u64 = 512;
/// Entries in the array (the spec's minimum array is 16 KiB: 128 entries of 128 bytes).
pub const ENTRIES: u32 = 128;
pub const ENTRY_SIZE: u32 = 128;
/// Blocks the entry array takes: 128 x 128 / 512.
pub const ENTRY_BLOCKS: u64 = (ENTRIES as u64 * ENTRY_SIZE as u64) / BLOCK;
/// Partitions start on 1 MiB boundaries (2048 blocks), as every tool since 2010 does.
pub const ALIGN: u64 = 2048;

/// A GUID in the order it is written (mixed-endian, appendix A of the spec).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guid(pub [u8; 16]);

impl Guid {
    /// From its text form `C12A7328-F81F-11D2-BA4B-00A0C93EC93B`: the first three groups are
    /// stored little-endian, the last two as they read.
    pub fn parse(text: &str) -> Option<Guid> {
        let hex: String = text.chars().filter(|c| *c != '-').collect();
        if hex.len() != 32 || text.len() != 36 {
            return None;
        }
        let mut b = [0u8; 16];
        for (i, byte) in b.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
        }
        b[0..4].reverse();
        b[4..6].reverse();
        b[6..8].reverse();
        Some(Guid(b))
    }

    /// A random GUID (version 4, RFC 9562) from 16 random bytes.
    pub fn from_random(mut r: [u8; 16]) -> Guid {
        // The version and variant bits sit in the text form's groups 3 and 4; group 3 is stored
        // little-endian, so its high byte is byte 7.
        r[7] = (r[7] & 0x0f) | 0x40;
        r[8] = (r[8] & 0x3f) | 0x80;
        Guid(r)
    }

    pub fn to_text(&self) -> String {
        let b = self.0;
        format!(
            "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
            b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
        )
    }
}

/// Partition types the installer uses (spec table 5.7, and the Linux type from the
/// Discoverable Partitions Specification).
pub mod types {
    pub const EFI_SYSTEM: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
    pub const BIOS_BOOT: &str = "21686148-6449-6E6F-744E-656564454649";
    pub const LINUX_FS: &str = "0FC63DAF-8483-4772-8E79-3D69D8477DE4";
    /// "Linux swap" (the Discoverable Partitions Specification).
    pub const LINUX_SWAP: &str = "0657FD6D-A4AB-43C4-84E5-0933C84B4F4F";
}

/// Attribute bit 2: "Legacy BIOS Bootable" (table 5.8), which a BIOS's GPT-aware MBR code looks for.
pub const LEGACY_BIOS_BOOTABLE: u64 = 1 << 2;

/// One partition as planned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partition {
    pub type_guid: Guid,
    pub unique_guid: Guid,
    pub first_lba: u64,
    /// Inclusive, as the spec counts.
    pub last_lba: u64,
    pub attributes: u64,
    /// At most 36 UTF-16 code units.
    pub name: String,
}

/// CRC32 as the spec uses it (5.3.2: "CRC32 ... the same as ... in IEEE 802.3"), reflected
/// polynomial 0xEDB88320, starting at all ones and inverted at the end.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// Why a table cannot be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    TooSmall,
    Overlap(usize),
    OutsideUsable(usize),
    NameTooLong(usize),
    TooMany,
}

/// The table's bytes: what goes at the start of the disk (LBA 0 .. 33) and what goes at its end
/// (the backup entries and header, the last 33 blocks).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub start: Vec<u8>,
    pub end: Vec<u8>,
    /// The block where `end` begins.
    pub end_lba: u64,
}

/// The first and last block a partition may use on a disk of `blocks` blocks (5.3.2: after the
/// primary entries, before the backup ones).
pub fn usable(blocks: u64) -> Option<(u64, u64)> {
    let first = 2 + ENTRY_BLOCKS;
    let last = blocks.checked_sub(2 + ENTRY_BLOCKS)?;
    (last > first).then_some((first, last))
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

/// A GPT header (table 5.5) for the copy at `my_lba`, whose entries start at `entries_lba`.
fn header(disk: Guid, blocks: u64, my_lba: u64, alternate_lba: u64, entries_lba: u64, entries_crc: u32) -> Vec<u8> {
    let (first, last) = usable(blocks).expect("checked by write");
    let mut h = vec![0u8; BLOCK as usize];
    h[0..8].copy_from_slice(b"EFI PART");
    h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes()); // revision 1.0
    h[12..16].copy_from_slice(&92u32.to_le_bytes()); // header size
    // 16..20: the header's CRC32, computed with this field zero (below)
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

/// The protective MBR (5.2.3, table 5.4): one partition of type 0xEE from LBA 1 to the disk's
/// end (or 0xFFFFFFFF when the disk is larger than 2 TiB), signature 0x55AA. `boot_code` (up to
/// 440 bytes, for example syslinux's gptmbr.bin) goes first when given.
fn protective_mbr(blocks: u64, boot_code: &[u8]) -> Vec<u8> {
    let mut m = vec![0u8; BLOCK as usize];
    let n = boot_code.len().min(440);
    m[..n].copy_from_slice(&boot_code[..n]);
    let p = &mut m[446..462];
    p[0] = 0x00; // not bootable
    p[1..4].copy_from_slice(&[0x00, 0x02, 0x00]); // starting CHS 0/0/2
    p[4] = 0xEE;
    p[5..8].copy_from_slice(&[0xFF, 0xFF, 0xFF]); // ending CHS: as far as CHS reaches
    p[8..12].copy_from_slice(&1u32.to_le_bytes());
    let size = u32::try_from(blocks - 1).unwrap_or(u32::MAX);
    p[12..16].copy_from_slice(&size.to_le_bytes());
    m[510] = 0x55;
    m[511] = 0xAA;
    m
}

/// The whole table for a disk of `blocks` blocks of 512 bytes.
pub fn write(blocks: u64, disk: Guid, parts: &[Partition], boot_code: &[u8]) -> Result<Written, Error> {
    let (first, last) = usable(blocks).ok_or(Error::TooSmall)?;
    if parts.len() > ENTRIES as usize {
        return Err(Error::TooMany);
    }
    for (i, p) in parts.iter().enumerate() {
        if p.first_lba < first || p.last_lba > last || p.last_lba < p.first_lba {
            return Err(Error::OutsideUsable(i));
        }
        if p.name.encode_utf16().count() > 36 {
            return Err(Error::NameTooLong(i));
        }
        if parts[..i].iter().any(|q| p.first_lba <= q.last_lba && q.first_lba <= p.last_lba) {
            return Err(Error::Overlap(i));
        }
    }
    let mut entries = vec![0u8; (ENTRIES * ENTRY_SIZE) as usize];
    for (i, p) in parts.iter().enumerate() {
        let at = i * ENTRY_SIZE as usize;
        entries[at..at + ENTRY_SIZE as usize].copy_from_slice(&entry_bytes(p));
    }
    let entries_crc = crc32(&entries);
    let backup_lba = blocks - 1;
    let backup_entries_lba = blocks - 1 - ENTRY_BLOCKS;
    let mut start = protective_mbr(blocks, boot_code);
    start.extend(header(disk, blocks, 1, backup_lba, 2, entries_crc));
    start.extend(&entries);
    let mut end = entries;
    end.extend(header(disk, blocks, backup_lba, 1, backup_entries_lba, entries_crc));
    Ok(Written { start, end, end_lba: backup_entries_lba })
}

/// Rounds `lba` up to the next 1 MiB boundary.
pub fn align_up(lba: u64) -> u64 {
    lba.div_ceil(ALIGN) * ALIGN
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le32(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    fn le64(b: &[u8], at: usize) -> u64 {
        u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
    }

    /// CRC32's check value: "123456789" gives 0xCBF43926 (the IEEE 802.3 CRC's catalogued check).
    #[test]
    fn crc32_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    /// The EFI System Partition's GUID, as the spec prints it and as it is stored (appendix A).
    #[test]
    fn guids_are_mixed_endian() {
        let g = Guid::parse(types::EFI_SYSTEM).unwrap();
        assert_eq!(g.0, [0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B]);
        assert_eq!(g.to_text(), types::EFI_SYSTEM);
        assert!(Guid::parse("not-a-guid").is_none());
        let r = Guid::from_random([0xAB; 16]);
        let t = r.to_text();
        assert_eq!(&t[14..15], "4", "version 4: {t}");
        assert!(matches!(&t[19..20], "8" | "9" | "A" | "B"), "variant 10xx: {t}");
        assert_eq!(Guid::parse(&t), Some(r));
    }

    fn plan(blocks: u64) -> Vec<Partition> {
        let (first, last) = usable(blocks).unwrap();
        let esp_start = align_up(first);
        let esp_end = esp_start + 256 * 2048 - 1;
        vec![
            Partition { type_guid: Guid::parse(types::EFI_SYSTEM).unwrap(), unique_guid: Guid::from_random([1; 16]), first_lba: esp_start, last_lba: esp_end, attributes: LEGACY_BIOS_BOOTABLE, name: "phai-boot".into() },
            Partition { type_guid: Guid::parse(types::LINUX_FS).unwrap(), unique_guid: Guid::from_random([2; 16]), first_lba: align_up(esp_end + 1), last_lba: last, attributes: 0, name: "phai-root".into() },
        ]
    }

    /// The layout of 5.3.1 and the fields of tables 5.4, 5.5 and 5.6, read back from the bytes.
    #[test]
    fn a_table_as_the_spec_lays_it_out() {
        let blocks = 16 * 1024 * 2048; // 16 GiB
        let disk = Guid::from_random([9; 16]);
        let parts = plan(blocks);
        let w = write(blocks, disk, &parts, &[]).unwrap();
        assert_eq!(w.start.len() as u64, (2 + ENTRY_BLOCKS) * BLOCK, "LBA 0 to 33");
        assert_eq!(w.end.len() as u64, (1 + ENTRY_BLOCKS) * BLOCK, "the last 33 blocks");
        assert_eq!(w.end_lba + 1 + ENTRY_BLOCKS, blocks);
        // Protective MBR
        let mbr = &w.start[..512];
        assert_eq!(mbr[446 + 4], 0xEE);
        assert_eq!(le32(mbr, 446 + 8), 1);
        assert_eq!(le32(mbr, 446 + 12), u32::try_from(blocks - 1).unwrap());
        assert_eq!(&mbr[510..512], &[0x55, 0xAA]);
        // Primary header
        let h = &w.start[512..1024];
        assert_eq!(&h[0..8], b"EFI PART");
        assert_eq!(le32(h, 8), 0x0001_0000);
        assert_eq!(le32(h, 12), 92);
        let mut zeroed = h[0..92].to_vec();
        zeroed[16..20].fill(0);
        assert_eq!(le32(h, 16), crc32(&zeroed), "the header's CRC with its own field zero");
        assert_eq!((le64(h, 24), le64(h, 32)), (1, blocks - 1), "my LBA, alternate LBA");
        assert_eq!((le64(h, 40), le64(h, 48)), (34, blocks - 34), "first and last usable");
        assert_eq!(&h[56..72], &disk.0);
        assert_eq!(le64(h, 72), 2);
        assert_eq!((le32(h, 80), le32(h, 84)), (128, 128));
        let entries = &w.start[1024..];
        assert_eq!(le32(h, 88), crc32(entries));
        assert!(h[92..].iter().all(|b| *b == 0), "the rest of the block is zero");
        // Entries
        assert_eq!(&entries[0..16], &Guid::parse(types::EFI_SYSTEM).unwrap().0);
        assert_eq!(le64(entries, 32), 2048, "the first partition on the 1 MiB boundary");
        assert_eq!(le64(entries, 40), 2048 + 256 * 2048 - 1);
        assert_eq!(le64(entries, 48), LEGACY_BIOS_BOOTABLE);
        assert_eq!(&entries[56..74], "phai-boot".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>().as_slice());
        assert_eq!(le64(entries, 128 + 40), blocks - 34, "the root partition to the last usable block");
        assert!(entries[256..].iter().all(|b| *b == 0), "unused entries are zero");
        // Backup: the same entries, then a header that points back at the primary
        assert_eq!(&w.end[..entries.len()], entries);
        let b = &w.end[entries.len()..];
        assert_eq!((le64(b, 24), le64(b, 32), le64(b, 72)), (blocks - 1, 1, blocks - 33));
        let mut zb = b[0..92].to_vec();
        zb[16..20].fill(0);
        assert_eq!(le32(b, 16), crc32(&zb));
    }

    #[test]
    fn plans_that_cannot_be_written() {
        let blocks = 1024 * 2048;
        let mut p = plan(blocks);
        assert_eq!(write(60, Guid([0; 16]), &[], &[]), Err(Error::TooSmall));
        p[1].first_lba = p[0].last_lba;
        assert_eq!(write(blocks, Guid([0; 16]), &p, &[]), Err(Error::Overlap(1)));
        let mut p = plan(blocks);
        p[1].last_lba = blocks - 1;
        assert_eq!(write(blocks, Guid([0; 16]), &p, &[]), Err(Error::OutsideUsable(1)), "into the backup's blocks");
        let mut p = plan(blocks);
        p[0].name = "x".repeat(37);
        assert_eq!(write(blocks, Guid([0; 16]), &p, &[]), Err(Error::NameTooLong(0)));
    }

    #[test]
    fn a_disk_past_2_tib_and_boot_code() {
        let blocks = 3 * 1024 * 1024 * 1024 * 2; // 3 TiB
        let w = write(blocks, Guid([0; 16]), &[], &[0x33; 500]).unwrap();
        assert_eq!(le32(&w.start, 446 + 12), u32::MAX, "the protective partition stops at 2 TiB");
        assert!(w.start[..440].iter().all(|b| *b == 0x33), "boot code up to 440 bytes");
        assert_eq!(w.start[440], 0, "and not past it");
    }
}
