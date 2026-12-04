use super::*;
use std::io::Cursor;

fn disk(mib: usize) -> Cursor<Vec<u8>> {
    Cursor::new(vec![0u8; mib << 20])
}

#[test]
fn crc16_is_the_kernels() {
    // CRC-16 with polynomial 0x8005 taken bit-reversed (0xA001): the catalogue's check value for
    // "123456789" is 0xBB3D from 0 (CRC-16/ARC) and 0x4B37 from 0xFFFF (CRC-16/MODBUS).
    assert_eq!(ext4::crc16(0, b"123456789"), 0xBB3D);
    assert_eq!(ext4::crc16(0xFFFF, b"123456789"), 0x4B37);
}

#[test]
fn backups_of_the_super_block_are_where_sparse_super_puts_them() {
    let with: Vec<u64> = (0..130).filter(|&g| ext4::has_super(g)).collect();
    assert_eq!(with, vec![0, 1, 3, 5, 7, 9, 25, 27, 49, 81, 125]);
}

#[test]
fn a_one_gib_plan() {
    let l = ext4::Layout::plan(1 << 30).unwrap();
    assert_eq!((l.blocks, l.groups, l.inodes_per_group, l.gdt_blocks, l.itable_blocks), (262144, 8, 8192, 1, 512));
    assert_eq!(l.journal_blocks, 8192);
    // Group 0: super block, 1 GDT block, bitmaps at 2 and 3, inode table 4..516, root at 516.
    assert_eq!(l.group_meta(0), (2, 3, 4));
    assert_eq!(l.root_block, 516);
    // The journal in group 4 (no super block copy there): right after its metadata.
    assert_eq!(l.journal_start, 4 * 32768 + 2 + 512);
    assert_eq!(l.group_meta(3), (3 * 32768 + 2, 3 * 32768 + 3, 3 * 32768 + 4));
}

#[test]
fn a_last_group_too_small_is_left_off() {
    // 1 GiB plus 100 blocks: a ninth group of 100 blocks cannot hold its inode table.
    let l = ext4::Layout::plan((1 << 30) + 100 * 4096).unwrap();
    assert_eq!((l.blocks, l.groups), (262144, 8));
}

#[test]
fn ext4_made_in_memory_reads_back_consistent() {
    let mut d = disk(64);
    let uuid = [7u8; 16];
    let l = ext4::make(&mut d, &ext4::Options { label: "phai-root".into(), uuid }).unwrap();
    let b = d.into_inner();
    let sb = &b[1024..2048];
    assert_eq!(get16(sb, 0x38), 0xEF53);
    assert_eq!(&sb[0x68..0x78], &uuid);
    assert_eq!(&sb[0x78..0x81], b"phai-root");
    assert_eq!(get32(sb, 0x4) as u64, l.blocks);
    // Free blocks in the super block = the zeros of every group's bitmap within the group.
    let mut free = 0u64;
    for g in 0..l.groups {
        let gd = &b[4096 + (g * 32) as usize..4096 + (g * 32 + 32) as usize];
        let bb = get32(gd, 0) as usize * 4096;
        let n = l.group_blocks(g) as usize;
        let zeros = (0..n).filter(|k| b[bb + k / 8] & (1 << (k % 8)) == 0).count() as u64;
        assert_eq!(zeros, get16(gd, 12) as u64, "group {g}");
        free += zeros;
        // Its checksum, recomputed the kernel's way.
        let mut c = ext4::crc16(0xFFFF, &uuid);
        c = ext4::crc16(c, &(g as u32).to_le_bytes());
        c = ext4::crc16(c, &gd[..30]);
        assert_eq!(get16(gd, 30), c);
    }
    assert_eq!(get32(sb, 0xC) as u64, free);
    // The root directory's entries.
    let root = &b[(l.root_block * 4096) as usize..];
    assert_eq!((get32(root, 0), root[8]), (2, b'.'));
    assert_eq!(&root[24 + 8..24 + 18], b"lost+found");
    assert_eq!(get16(root, 24 + 4) as usize, 4096 - 24);
    // The journal super block, big-endian.
    let js = &b[(l.journal_start * 4096) as usize..];
    assert_eq!(&js[0..4], &[0xC0, 0x3B, 0x39, 0x98]);
    assert_eq!(u32::from_be_bytes(js[0x10..0x14].try_into().unwrap()) as u64, l.journal_blocks);
    // The root inode: a directory with one extent at the root block.
    let it = get32(&b[4096..], 8) as usize * 4096;
    let ri = &b[it + 256..it + 512];
    assert_eq!(get16(ri, 0), 0o040755);
    assert_eq!(get16(ri, 40), 0xF30A);
    assert_eq!(get32(ri, 60) as u64, l.root_block);
}

#[test]
fn fat32_made_in_memory() {
    let mut d = disk(64);
    let m = fat32::make(&mut d, &fat32::Options { label: "phai-boot".into(), hidden: 2048, volume_id: 0x1234_5678 }).unwrap();
    // 64 MiB = 131072 sectors: 512-byte clusters (3.5's table), FAT size by 3.5's sum.
    assert_eq!(m.sectors_per_cluster, 1);
    assert_eq!(m.fat_sectors, (131072 - 32u32).div_ceil(129));
    assert!(m.clusters as u64 >= fat32::MIN_CLUSTERS);
    let b = d.into_inner();
    assert_eq!(&b[510..512], &[0x55, 0xAA]);
    assert_eq!(&b[82..90], b"FAT32   ");
    assert_eq!(&b[71..82], b"PHAI-BOOT  ");
    assert_eq!(get32(&b, 28), 2048);
    // The backup boot sector at 6 is the same as sector 0; FSInfo's signatures.
    assert_eq!(&b[0..512], &b[6 * 512..7 * 512]);
    assert_eq!(get32(&b, 512), 0x4161_5252);
    assert_eq!(get32(&b, 512 + 484), 0x6141_7272);
    assert_eq!(get32(&b, 512 + 488), m.clusters - 1);
    // Both FATs start with media, end-of-chain, the root's end-of-chain.
    for f in 0..2usize {
        let at = (32 + f * m.fat_sectors as usize) * 512;
        assert_eq!((get32(&b, at), get32(&b, at + 4), get32(&b, at + 8)), (0x0FFF_FFF8, 0x0FFF_FFFF, 0x0FFF_FFFF));
    }
    // The root directory's first entry is the label.
    let root = (32 + 2 * m.fat_sectors as usize) * 512;
    assert_eq!(&b[root..root + 11], b"PHAI-BOOT  ");
    assert_eq!(b[root + 11], 0x08);
}

#[test]
fn too_small_is_said_so() {
    assert!(fat32::make(&mut disk(16), &fat32::Options { label: "x".into(), hidden: 0, volume_id: 1 }).is_err());
    assert!(ext4::make(&mut disk(8), &ext4::Options::default()).is_err());
}
