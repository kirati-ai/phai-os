//! Numbers a disk image chooses, taken to their ends: each of these stopped the kernel (a sum or product past
//! its type, with overflow checks on) until it was refused at mount.

use crate::common::*;
use phai_ext4::crc::crc32c;
use phai_ext4::*;

fn seal_super(img: &mut [u8]) {
    let c = crc32c(!0, &img[1024..1024 + 0x3FC]);
    pl32(img, 1024 + 0x3FC, c);
}

/// 64 KiB blocks, 524,288 inodes a group of 8 KiB each: the inode table is 2^32 bytes, 0 in 32 bits. A checked
/// product panicked; a wrapping one made a table of no blocks, which every bound then let through. Blocks above 4 KiB are
/// refused now, after the counts were taken.
#[test]
fn an_inode_table_of_4_gib_is_no_empty_table() {
    let mut img = img_bytes(&mut fresh(8 << 20, &opts4k()));
    img.resize(64 << 20, 0);
    for (at, v) in [(0x0, 1 << 19), (0x4, 1000), (0x18, 6), (0x1C, 6), (0x20, 1 << 19), (0x24, 1 << 19), (0x28, 1 << 19)] {
        pl32(&mut img, 1024 + at, v);
    }
    pl32(&mut img, 1024 + 0x150, 0);
    pl16(&mut img, 1024 + 0x58, 1 << 13);
    pl16(&mut img, 1024 + 0xCE, 0);
    seal_super(&mut img);
    for read_only in [true, false] {
        let r = Fs::mount(mem_from(&img), MountOptions { time: T0, read_only, ..MountOptions::default() }).map(|_| ());
        assert!(matches!(r, Err(Error::Corrupt(_) | Error::Unsupported(_))), "{r:?}");
    }
}

/// A group that says it holds 2^32 - 1 directories, its checksum right: the next mkdir added one to it.
#[test]
fn a_group_with_more_directories_than_inodes_is_refused() {
    let mut img = img_bytes(&mut fresh(8 << 20, &opts4k()));
    assert_eq!(l16(&img, 1024 + 0xFE), 64);
    let seed = crc32c(!0, &img[1024 + 0x68..1024 + 0x78]);
    let d = 4096;
    pl16(&mut img, d + 0x10, 0xFFFF);
    pl16(&mut img, d + 0x30, 0xFFFF);
    pl16(&mut img, d + 0x1E, 0);
    let c = crc32c(crc32c(seed, &0u32.to_le_bytes()), &img[d..d + 64]) as u16;
    pl16(&mut img, d + 0x1E, c);
    let r = Fs::mount(mem_from(&img), MountOptions { time: T0, ..MountOptions::default() })
        .and_then(|mut fs| fs.mkdir(2, b"one", 0o755, 0, 0).map(|_| ()));
    assert_eq!(r, Err(Error::Corrupt("group descriptor counts")));
}

/// The superblock's totals of what is free are behind after another kernel's power cut (Linux keeps them out of its journal and
/// adds the groups' up at mount): the next writable mount adds them up too, or a disk ended clean would still ask for a repair.
#[test]
fn totals_behind_the_groups_are_added_up_at_mount() {
    for (blocks, inodes) in [(-36i64, -1i64), (13, 1), (-100_000, -100_000), (1 << 20, 1 << 20)] {
        let mut img = img_bytes(&mut fresh(8 << 20, &opts4k()));
        let right = (l32(&img, 1024 + 0xC), l32(&img, 1024 + 0x10));
        pl32(&mut img, 1024 + 0xC, (i64::from(right.0) + blocks).max(0) as u32);
        pl32(&mut img, 1024 + 0x10, (i64::from(right.1) + inodes).max(0) as u32);
        seal_super(&mut img);
        let opts = || MountOptions { time: T0, ..MountOptions::default() };
        let mut fs = Fs::mount(mem_from(&img), opts()).unwrap();
        assert_eq!(fs.free_counts(), Ok((u64::from(right.0), right.1)), "{blocks} {inodes}");
        fs.mkdir(2, b"one", 0o755, 0, 0).unwrap();
        let img = img_bytes(&mut fs.unmount().unwrap());
        assert_eq!((l32(&img, 1024 + 0xC), l32(&img, 1024 + 0x10)), (right.0 - 1, right.1 - 1), "{blocks} {inodes}");
    }
}

/// Only read, the disk is not mended, and what it says is free is the groups' sum all the same; its bytes stay as they were.
#[test]
fn totals_behind_the_groups_are_not_believed_when_only_read() {
    for (blocks, inodes) in [(0u32, 0u32), (u32::MAX, u32::MAX), (7, 9)] {
        let mut img = img_bytes(&mut fresh(8 << 20, &opts4k()));
        let right = (l32(&img, 1024 + 0xC), l32(&img, 1024 + 0x10));
        pl32(&mut img, 1024 + 0xC, blocks);
        pl32(&mut img, 1024 + 0x10, inodes);
        seal_super(&mut img);
        let mut fs = Fs::mount(mem_from(&img), MountOptions { time: T0, read_only: true, ..MountOptions::default() }).unwrap();
        assert_eq!(fs.free_counts(), Ok((u64::from(right.0), right.1)), "{blocks} {inodes}");
        let c = fs.counts().unwrap();
        assert_eq!((c.free, c.free_inodes), (u64::from(right.0), right.1));
        assert!(img_bytes(&mut fs.unmount().unwrap()) == img, "written to");
    }
}
