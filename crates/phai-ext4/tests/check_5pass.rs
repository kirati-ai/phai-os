use crate::common::*;
use phai_ext4::*;
use std::time::Instant;

fn read_u16(dev: &mut MemDevice, off: u64) -> u16 {
    let mut b = [0u8; 2];
    dev.read_at(off, &mut b).unwrap();
    u16::from_le_bytes(b)
}

fn write_u16(dev: &mut MemDevice, off: u64, v: u16) {
    dev.write_at(off, &v.to_le_bytes()).unwrap();
}

fn read_u32(dev: &mut MemDevice, off: u64) -> u32 {
    let mut b = [0u8; 4];
    dev.read_at(off, &mut b).unwrap();
    u32::from_le_bytes(b)
}

fn build_clean_disk(files: usize) -> MemDevice {
    let opts = opts4k();
    let mut fs = mount(fresh(16 << 20, &opts));
    for i in 0..files {
        let name = format!("f{i}.txt");
        let ino = fs.create(ROOT_INO, name.as_bytes(), 0o644, 0, 0).unwrap();
        fs.write(ino, 0, b"data").unwrap();
    }
    let d = fs.mkdir(ROOT_INO, b"sub", 0o755, 0, 0).unwrap();
    let _ = fs.create(d, b"inner.txt", 0o644, 0, 0).unwrap();
    fs.unmount().unwrap()
}

#[test]
fn clean_mkfs_disk_passes_all_five_passes() {
    let mut fs = mount(build_clean_disk(10));
    let report = fs.check().unwrap();
    assert!(report.is_clean(), "unexpected problems: {:?}", report.problems);
    assert!(report.files >= 11);
    assert!(report.dirs >= 2);
}

#[test]
fn detects_wrong_link_count_and_bitmap_mismatch() {
    let base = build_clean_disk(4);

    // 1. Corrupt root inode i_links_count (offset 0x1A in inode).
    let mut bad_link = base.clone();
    let it_blk = read_u32(&mut bad_link, 4096 + 8) as u64;
    let inode_size = read_u16(&mut bad_link, 1024 + 88) as u64;
    let root_off = it_blk * 4096 + inode_size;
    let old_links = read_u16(&mut bad_link, root_off + 0x1A);
    write_u16(&mut bad_link, root_off + 0x1A, old_links + 5);

    let mut fs = mount_ro(bad_link);
    let r = fs.check().unwrap();
    assert!(!r.is_clean());
    assert!(r.problems.iter().any(|p| p.contains("link") || p.contains("checksum")));

    // 2. Flip a free bit in group 0 block bitmap so bitmap disagrees with actual block usage.
    let mut bad_bm = base;
    let bb_blk = read_u32(&mut bad_bm, 4096) as u64;
    let mut byte = [0u8; 1];
    bad_bm.read_at(bb_blk * 4096 + 400, &mut byte).unwrap();
    byte[0] ^= 0x01;
    bad_bm.write_at(bb_blk * 4096 + 400, &byte).unwrap();

    let mut fs2 = mount_ro(bad_bm);
    let r2 = fs2.check().unwrap();
    assert!(!r2.is_clean());
    assert!(r2.problems.iter().any(|p| p.contains("bitmap") || p.contains("block")));
}

#[test]
fn detects_directory_loop_via_bad_dotdot() {
    let mut dev = build_clean_disk(1);
    let it_blk = read_u32(&mut dev, 4096 + 8) as u64;
    let inode_size = read_u16(&mut dev, 1024 + 88) as u64;
    // Locate root directory's first data block and rewrite `..` entry inode from ROOT_INO to 999.
    let root_off = it_blk * 4096 + inode_size;
    let dir_pblk = read_u32(&mut dev, root_off + 0x28 + 12 + 8) as u64;
    let dot_rec_len = read_u16(&mut dev, dir_pblk * 4096 + 4) as u64;
    dev.write_at(dir_pblk * 4096 + dot_rec_len, &999u32.to_le_bytes()).unwrap();

    let mut fs = mount_ro(dev);
    let r = fs.check().unwrap();
    assert!(!r.is_clean());
    assert!(r.problems.iter().any(|p| p.contains("..") || p.contains("checksum") || p.contains("directory")));
}

#[test]
fn check_scales_linearly_with_file_count() {
    let time_check = |n: usize| {
        let mut fs = mount(build_clean_disk(n));
        let t0 = Instant::now();
        let r = fs.check().unwrap();
        assert!(r.is_clean());
        t0.elapsed()
    };
    let d1 = time_check(50);
    let d4 = time_check(200);
    assert!(d4.as_nanos() < d1.as_nanos().max(2_000_000) * 12, "d1={d1:?}, d4={d4:?}");
}
