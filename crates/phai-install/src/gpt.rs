//! GUID Partition Table (UEFI 2.10 chapter 5), delegated to the shared writer in `phai_block::gpt`.

pub use phai_block::gpt::{
    ENTRY_SIZE, ENTRIES, Guid, LEGACY_BIOS_BOOTABLE, Partition, Written, crc32, types,
};

/// The size of a logical block this writer uses: 512 bytes.
pub const BLOCK: u64 = 512;
/// Blocks the entry array takes: 128 x 128 / 512.
pub const ENTRY_BLOCKS: u64 = (ENTRIES as u64 * ENTRY_SIZE as u64) / BLOCK;
/// Partitions start on 1 MiB boundaries (2048 blocks), as every tool since 2010 does.
pub const ALIGN: u64 = 2048;

/// Why a table cannot be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    TooSmall,
    Overlap(usize),
    OutsideUsable(usize),
    NameTooLong(usize),
    TooMany,
}

impl From<phai_block::gpt::WriteError> for Error {
    fn from(e: phai_block::gpt::WriteError) -> Self {
        match e {
            phai_block::gpt::WriteError::TooSmall => Error::TooSmall,
            phai_block::gpt::WriteError::Overlap(i) => Error::Overlap(i),
            phai_block::gpt::WriteError::OutsideUsable(i) => Error::OutsideUsable(i),
            phai_block::gpt::WriteError::NameTooLong(i) => Error::NameTooLong(i),
            phai_block::gpt::WriteError::TooMany => Error::TooMany,
            phai_block::gpt::WriteError::BadBlockSize => Error::TooSmall,
        }
    }
}

/// The first and last block a partition may use on a disk of `blocks` 512-byte blocks.
pub fn usable(blocks: u64) -> Option<(u64, u64)> {
    phai_block::gpt::usable(BLOCK, blocks)
}

/// Rounds `lba` up to the next 1 MiB boundary.
pub fn align_up(lba: u64) -> u64 {
    lba.div_ceil(ALIGN) * ALIGN
}

/// Builds the protective MBR, primary GPT and backup GPT for a disk of `blocks` 512-byte blocks.
pub fn write(blocks: u64, disk: Guid, parts: &[Partition], boot_code: &[u8]) -> Result<Written, Error> {
    phai_block::gpt::write(BLOCK, blocks, disk, parts, boot_code).map_err(Error::from)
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

    #[test]
    fn crc32_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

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

    #[test]
    fn a_table_as_the_spec_lays_it_out() {
        let blocks = 16 * 1024 * 2048; // 16 GiB
        let disk = Guid::from_random([9; 16]);
        let parts = plan(blocks);
        let w = write(blocks, disk, &parts, &[]).unwrap();
        assert_eq!(w.start.len() as u64, (2 + ENTRY_BLOCKS) * BLOCK, "LBA 0 to 33");
        assert_eq!(w.end.len() as u64, (1 + ENTRY_BLOCKS) * BLOCK, "the last 33 blocks");
        assert_eq!(w.end_lba + 1 + ENTRY_BLOCKS, blocks);
        let mbr = &w.start[..512];
        assert_eq!(mbr[446 + 4], 0xEE);
        assert_eq!(le32(mbr, 446 + 8), 1);
        assert_eq!(le32(mbr, 446 + 12), u32::try_from(blocks - 1).unwrap());
        assert_eq!(&mbr[510..512], &[0x55, 0xAA]);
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
        assert_eq!(&entries[0..16], &Guid::parse(types::EFI_SYSTEM).unwrap().0);
        assert_eq!(le64(entries, 32), 2048, "the first partition on the 1 MiB boundary");
        assert_eq!(le64(entries, 40), 2048 + 256 * 2048 - 1);
        assert_eq!(le64(entries, 48), LEGACY_BIOS_BOOTABLE);
        assert_eq!(&entries[56..74], "phai-boot".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>().as_slice());
        assert_eq!(le64(entries, 128 + 40), blocks - 34, "the root partition to the last usable block");
        assert!(entries[256..].iter().all(|b| *b == 0), "unused entries are zero");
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
