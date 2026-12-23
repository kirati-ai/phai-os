//! Review L32: what a disk from outside, or anyone with a file on it, could still ask of phai-ext4 (the journal's part is
//! `c183_03`).
use crate::common::*;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;

fn opts() -> MkfsOptions {
    MkfsOptions { orphan_file: true, ..opts1k() }
}
/// Where inode `ino` of the first group lies.
fn inode_at(img: &[u8], ino: u32) -> usize {
    let isz = l16(img, 1024 + 0x58) as usize;
    geo(img).jino_off - 7 * isz + (ino as usize - 1) * isz
}
/// A disk with the file `f` and the directories `d` and `e`; the numbers of `f` and `d`.
fn disk() -> (Vec<u8>, u32, u32) {
    let mut fs = mount(fresh(16 << 20, &opts()));
    let f = fs.create(ROOT_INO, b"f", 0o666, 1000, 1000).unwrap();
    fs.write(f, 0, &data(1, 5000)).unwrap();
    let d = fs.mkdir(ROOT_INO, b"d", 0o755, 0, 0).unwrap();
    fs.mkdir(ROOT_INO, b"e", 0o755, 0, 0).unwrap();
    (img_bytes(&mut fs.unmount().unwrap()), f, d)
}

/// utimensat(2) takes any number: the nearest time an inode can hold is kept.
#[test]
fn any_time_may_be_asked_for() {
    let (img, f, _) = disk();
    let mut fs = mount(mem_from(&img));
    let (first, last) = (-(1i64 << 31), (3i64 << 32) + (1 << 31) - 1);
    for (sec, kept) in [(i64::MAX, last), (last + 1, last), (last, last), (0, 0), (-1, -1), (first, first), (first - 1, first), (i64::MIN, first)] {
        let t = Some(Time::new(sec, 5));
        fs.setattr(f, SetAttr { atime: t, mtime: t, ..SetAttr::default() }).unwrap();
        let s = fs.stat(f).unwrap();
        assert_eq!((s.atime.sec, s.mtime.sec), (kept, kept), "{sec}");
    }
}

#[test]
fn a_file_larger_than_any_can_be_is_refused() {
    let (img, f, _) = disk();
    for (size, ok) in [(i64::MAX as u64, true), (1 << 63, false), (u64::MAX, false)] {
        let mut img = img.clone();
        let at = inode_at(&img, f);
        pl32(&mut img, at + 4, size as u32);
        pl32(&mut img, at + 0x6C, (size >> 32) as u32);
        let mut fs = mount(mem_from(&img));
        assert_eq!(fs.stat(f).is_ok(), ok, "{size}");
        assert_eq!(fs.read(f, 0, &mut [0; 8]).is_ok(), ok, "{size}");
    }
}

#[test]
fn the_orphan_file_s_inode_is_given_to_nobody() {
    let (mut img, _, _) = disk();
    let bitmap = l32(&img, 2 * 1024 + 4) as usize * 1024;
    assert_eq!(img[bitmap + 1] & 8, 8);
    img[bitmap + 1] &= !8; // inode 12
    let mut fs = mount(mem_from(&img));
    assert_eq!(fs.create(ROOT_INO, b"g", 0o644, 0, 0), Err(Error::Corrupt("the inode bitmap marks the orphan file free")));
    let after = img_bytes(&mut fs.unmount().unwrap());
    let at = inode_at(&img, 12);
    assert!(after[at..at + 128] == img[at..at + 128]);
}

/// Four times the same run of blocks: a small disk's orphan file, larger than the disk's journal ever needs.
#[test]
fn an_orphan_file_has_an_end() {
    let (mut img, _, _) = disk();
    let run = 2100;
    let p = 10_000;
    for b in p..p + run {
        img[b * 1024..(b + 1) * 1024].fill(0);
        pl32(&mut img, b * 1024 + 1016, 0x0B10_CA04);
    }
    let at = inode_at(&img, 12);
    let tree = at + 0x28;
    pl16(&mut img, tree + 2, 4);
    for k in 0..4 {
        let e = tree + 12 + 12 * k;
        pl32(&mut img, e, (k * run) as u32);
        pl16(&mut img, e + 4, run as u16);
        pl16(&mut img, e + 6, 0);
        pl32(&mut img, e + 8, p as u32);
    }
    for (blocks, why) in [(8192, None), (8193, Some("the orphan file is corrupt"))] {
        pl32(&mut img, at + 4, blocks * 1024);
        assert_eq!(mount(mem_from(&img)).read_only_reason(), why, "{blocks}");
    }
}

/// A file of ext2's or ext3's: its blocks are not read here, so they are not lost here either.
#[test]
fn a_file_without_extents_is_not_dropped() {
    let (mut img, f, _) = disk();
    let at = inode_at(&img, f);
    let flags = l32(&img, at + 0x20);
    pl32(&mut img, at + 0x20, flags & !0x8_0000);
    let mut fs = mount(mem_from(&img));
    let no = Error::Unsupported("a block-mapped file (no extents)");
    let free = fs.free_counts().unwrap();
    assert_eq!(fs.unlink(ROOT_INO, b"f"), Err(no));
    assert_eq!(fs.truncate(f, 0), Err(no));
    let g = fs.create(ROOT_INO, b"g", 0o644, 0, 0).unwrap();
    assert_eq!(fs.rename(ROOT_INO, b"g", ROOT_INO, b"f"), Err(no));
    fs.unlink(ROOT_INO, b"g").unwrap();
    fs.sync().unwrap();
    assert_eq!((fs.lookup(ROOT_INO, b"f"), fs.stat(f).unwrap().size, fs.free_counts().unwrap()), (Ok(f), 5000, free));
    assert_ne!(g, f);
    // An empty one has none to lose.
    img[at + 0x28..at + 0x28 + 60].fill(0);
    pl32(&mut img, at + 4, 0);
    let mut fs = mount(mem_from(&img));
    fs.unlink(ROOT_INO, b"f").unwrap();
    // A device and a short link have no blocks at all.
    fs.mknod(ROOT_INO, b"null", FileType::CharDevice, 0o666, (1, 3), 0, 0).unwrap();
    fs.symlink(ROOT_INO, b"to", b"there", 0, 0).unwrap();
    fs.unlink(ROOT_INO, b"null").unwrap();
    fs.unlink(ROOT_INO, b"to").unwrap();
}

#[test]
fn the_root_is_not_moved_into_another() {
    let (mut img, _, d) = disk();
    let root = l32(&img, inode_at(&img, ROOT_INO) + 0x28 + 20) as usize * 1024;
    let rec = (root..root + 1024).step_by(4).find(|&o| l32(&img, o) == d && img[o + 6] == 1 && img[o + 8] == b'd').unwrap();
    pl32(&mut img, rec, ROOT_INO);
    let mut fs = mount(mem_from(&img));
    let e = fs.lookup(ROOT_INO, b"e").unwrap();
    assert_eq!(fs.rename(ROOT_INO, b"d", e, b"x"), Err(Error::Corrupt("a name for the root")));
    assert_eq!(fs.parent(ROOT_INO), Ok(ROOT_INO));
}
