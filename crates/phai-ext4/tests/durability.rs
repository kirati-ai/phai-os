use crate::common::*;
use phai_ext4::*;

fn make_sample_device() -> MemDevice {
    let opts = opts4k();
    let mut fs = mount(fresh(16 << 20, &opts));
    let ino = fs.create(ROOT_INO, b"hello.txt", 0o644, 0, 0).unwrap();
    fs.write(ino, 0, b"ext4 durability checksum test").unwrap();
    fs.unmount().unwrap()
}

fn flip_byte(dev: &mut MemDevice, off: u64) {
    let mut b = [0u8; 1];
    dev.read_at(off, &mut b).unwrap();
    b[0] ^= 0xA5;
    dev.write_at(off, &b).unwrap();
}

fn read_u16(dev: &mut MemDevice, off: u64) -> u16 {
    let mut b = [0u8; 2];
    dev.read_at(off, &mut b).unwrap();
    u16::from_le_bytes(b)
}

fn read_u32(dev: &mut MemDevice, off: u64) -> u32 {
    let mut b = [0u8; 4];
    dev.read_at(off, &mut b).unwrap();
    u32::from_le_bytes(b)
}

#[test]
fn corrupt_group_desc_checksum_mounts_read_only_with_reason() {
    let mut dev = make_sample_device();
    // For 4 KiB blocks, block 1 starts the group descriptor table (offset 4096); BG_CHECKSUM is at +0x1E.
    flip_byte(&mut dev, 4096 + 0x1E);

    let mut fs = Fs::mount(dev, MountOptions::default()).unwrap();
    assert_eq!(fs.read_only_reason(), Some("group descriptor checksum"));
    assert_eq!(fs.create(ROOT_INO, b"nope.txt", 0o644, 0, 0), Err(Error::ReadOnly));
}

#[test]
fn corrupt_block_bitmap_checksum_mounts_read_only_with_reason() {
    let mut dev = make_sample_device();
    let bb_blk = read_u32(&mut dev, 4096) as u64;
    flip_byte(&mut dev, bb_blk * 4096);

    let mut fs = Fs::mount(dev, MountOptions::default()).unwrap();
    assert_eq!(fs.read_only_reason(), Some("block bitmap checksum"));
    assert_eq!(fs.create(ROOT_INO, b"nope.txt", 0o644, 0, 0), Err(Error::ReadOnly));
}

#[test]
fn corrupt_inode_bitmap_checksum_mounts_read_only_with_reason() {
    let mut dev = make_sample_device();
    let ib_blk = read_u32(&mut dev, 4096 + 4) as u64;
    flip_byte(&mut dev, ib_blk * 4096);

    let mut fs = Fs::mount(dev, MountOptions::default()).unwrap();
    assert_eq!(fs.read_only_reason(), Some("inode bitmap checksum"));
    assert_eq!(fs.create(ROOT_INO, b"nope.txt", 0o644, 0, 0), Err(Error::ReadOnly));
}

#[test]
fn corrupt_inode_and_dir_leaf_checksums_are_detected() {
    let base = make_sample_device();
    let mut tmp = base.clone();
    let it_blk = read_u32(&mut tmp, 4096 + 8) as u64;
    let inode_size = read_u16(&mut tmp, 1024 + 88) as u64;
    let root_off = it_blk * 4096 + inode_size;

    // 1. Corrupt root inode (inode #2 -> slot 1).
    let mut bad_ino = base.clone();
    flip_byte(&mut bad_ino, root_off + 0x20);
    let mut fs = Fs::mount(bad_ino, MountOptions::default()).unwrap();
    assert!(matches!(fs.lookup(ROOT_INO, b"hello.txt"), Err(Error::Corrupt("inode checksum"))));

    // 2. Corrupt directory leaf block of root inode (first extent physical block in inode #2 i_block at 0x28).
    let dir_pblk = read_u32(&mut tmp, root_off + 0x28 + 12 + 8) as u64;
    let mut bad_dir = base;
    flip_byte(&mut bad_dir, dir_pblk * 4096 + 12);
    let mut fs = Fs::mount(bad_dir, MountOptions::default()).unwrap();
    let err = fs.lookup(ROOT_INO, b"hello.txt").unwrap_err();
    assert!(matches!(err, Error::Corrupt(_)));
}

#[test]
fn corrupt_extent_header_tail_checksum_is_detected() {
    let mut dev = make_sample_device();
    let it_blk = read_u32(&mut dev, 4096 + 8) as u64;
    let inode_size = read_u16(&mut dev, 1024 + 88) as u64;
    let root_off = it_blk * 4096 + inode_size;
    // Flip extent magic at i_block + 0.
    flip_byte(&mut dev, root_off + 0x28);
    let mut fs = Fs::mount(dev, MountOptions::default()).unwrap();
    assert!(fs.lookup(ROOT_INO, b"hello.txt").is_err());
}

#[test]
fn fuzz_corrupted_images_never_panic() {
    let rounds: usize = std::env::var("PHAI_FUZZ_ROUNDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(200);
    let base = make_sample_device();
    let size = base.size();
    let mut state: u64 = 0x5EED_CAFE_1234_5678;
    let mut next = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        state
    };
    for _ in 0..rounds {
        let mut dev = base.clone();
        let flips = 1 + (next() as usize % 8);
        for _ in 0..flips {
            let idx = next() % size;
            flip_byte(&mut dev, idx);
        }
        if let Ok(mut fs) = Fs::mount(dev, MountOptions { read_only: true, ..Default::default() }) {
            let _ = fs.lookup(ROOT_INO, b"hello.txt");
            let _ = fs.readdir(ROOT_INO, 0, 64);
        }
    }
}
