//! The memory of the checker and of the repair is what the caller gives, whatever the disk is; more rounds make up for it.
use crate::common::*;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;
use std::alloc::Layout;
use std::cell::Cell;

thread_local! {
    static HELD: Cell<usize> = const { Cell::new(0) };
    static PEAK: Cell<usize> = const { Cell::new(0) };
    static LARGE: Cell<bool> = const { Cell::new(true) };
}

pub fn ask(l: Layout, wanted: bool) -> bool {
    if wanted && l.size() > 8192 && !LARGE.try_with(Cell::get).unwrap_or(true) {
        return false;
    }
    let _ = HELD.try_with(|h| {
        h.set(if wanted { h.get() + l.size() } else { h.get().saturating_sub(l.size()) });
        let _ = PEAK.try_with(|p| p.set(p.get().max(h.get())));
    });
    true
}
/// What `f` held at its most, above what was held before it, given no piece of more than 8 KiB.
fn peak<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = HELD.get();
    PEAK.set(before);
    LARGE.set(false);
    let r = f();
    LARGE.set(true);
    (r, PEAK.get() - before)
}
fn small() -> MountOptions {
    MountOptions { time: T0, cache_blocks: 16, ..MountOptions::default() }
}
/// How often a pass began again.
fn rounds_of(seen: &[Progress], pass: Pass) -> usize {
    seen.iter().filter(|p| p.pass == pass && p.done == 0).count()
}

/// 3 GiB in 375 groups, its files' blocks at both ends; 60,000 inodes, a sixth with an attribute block of its own.
fn large() -> MemDevice {
    let o = MkfsOptions { inode_ratio: 32768, journal_blocks: Some(4096), ..opts1k() };
    let mut fs = mount(fresh(3 << 30, &o));
    for d in 0..60u32 {
        let dir = fs.mkdir(ROOT_INO, format!("d{d}").as_bytes(), 0o755, 0, 0).unwrap();
        for k in 0..1000u32 {
            let value: Vec<u8> = (0..100).flat_map(|n| (d * 1000 + k + n * 77_777).to_le_bytes()).collect();
            let xattrs: &[Xattr] = if k % 6 == 0 { &[Xattr { index: 1, name: b"a", value: &value }] } else { &[] };
            let i = fs.make(dir, format!("{k}").as_bytes(), NewInode { xattrs, ..NewInode::of(FileType::Regular) }).unwrap();
            if k % 10 == 0 {
                fs.write(i, 0, &[1; 3000]).unwrap();
            }
        }
    }
    fs.unmount().unwrap()
}

#[test]
fn a_large_disk_takes_more_rounds_and_not_more_memory() {
    let mut d = large();
    let mut last = 0;
    for (memory, files, names) in [(CHECK_MEMORY_LEAST, 2..99, 2..99), (16 << 20, 1..2, 1..2)] {
        let mut seen = Vec::with_capacity(100_000);
        let mut fs = Fs::mount(&mut d, MountOptions { read_only: true, ..small() }).unwrap();
        let (r, held) = peak(|| fs.check_within(memory, &mut |p| seen.push(p)).unwrap());
        assert!(r.is_clean(), "{:#?}", r.problems);
        assert_eq!((r.dirs, r.files), (62, 60_000));
        let n = (rounds_of(&seen, Pass::Files), rounds_of(&seen, Pass::Names));
        println!("{memory} bytes given: {held} held, rounds {n:?}");
        assert!(files.contains(&n.0) && names.contains(&n.1), "{n:?}");
        assert!(held <= memory + (64 << 10), "{held} of {memory}");
        assert!(last == 0 || r.used_blocks == last);
        last = r.used_blocks;
    }
    // Wrong in the last group, in an inode of a later round and in a block of attributes: all are found and mended.
    let mut sb = [0; 1024];
    d.read_at(1024, &mut sb).unwrap();
    pl32(&mut sb, 0xC, 1);
    pl16(&mut sb, 0x3A, 2);
    d.write_at(1024, &sb).unwrap();
    let f = mount_ro(&mut d).lookup(ROOT_INO, b"d59").unwrap();
    let ipg = l32(&sb, 0x28);
    let mut it = [0; 4];
    d.read_at(2048 + ((f - 1) / ipg * 32) as u64 + 8, &mut it).unwrap();
    let at = l32(&it, 0) as u64 * 1024 + ((f - 1) % ipg) as u64 * 256;
    d.write_at(at + 0x1A, &[77, 0]).unwrap();
    let (r, held) = peak(|| Fs::repair(&mut d, small(), CHECK_MEMORY_LEAST, &mut |_| {}).unwrap());
    assert!(r.is_whole(), "{r:#?}");
    assert_eq!(r.found.mendable, 2);
    println!("the repair held {held}");
    // With what the mount itself has for as long as it stands: its tables and the cache.
    assert!(held <= CHECK_MEMORY_LEAST + (256 << 10), "{held}");
    assert_eq!(mount(&mut d).read_only_reason(), None);
}

/// Counts what is read.
struct Reads<'a>(&'a mut MemDevice, u64);
impl BlockDevice for Reads<'_> {
    fn size(&self) -> u64 {
        self.0.size()
    }
    fn read_at(&mut self, off: u64, b: &mut [u8]) -> std::result::Result<(), IoError> {
        self.1 += b.len() as u64;
        self.0.read_at(off, b)
    }
    fn write_at(&mut self, off: u64, b: &[u8]) -> std::result::Result<(), IoError> {
        self.0.write_at(off, b)
    }
    fn flush(&mut self) -> std::result::Result<(), IoError> {
        self.0.flush()
    }
}

/// Every inode says it has the same tree of many blocks, and the tree's blocks name each other: a look that followed all of
/// that would read the disk thousands of times.
#[test]
fn a_disk_that_names_its_blocks_again_and_again_ends_the_look() {
    let mut fs = mount(fresh(64 << 20, &MkfsOptions { inode_ratio: 4096, ..opts1k() }));
    let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
    for k in 0..5000u64 {
        fs.write(f, k * 2048, b"x").unwrap();
    }
    for k in 0..1900 {
        fs.create(ROOT_INO, format!("{k}").as_bytes(), 0o644, 0, 0).unwrap();
    }
    assert_eq!(fs.extent_depth(f), Ok(2));
    let mut img = img_bytes(&mut fs.unmount().unwrap());
    let g = geo(&img);
    let isz = 256;
    let at = g.jino_off - 7 * isz + (f as usize - 1) * isz;
    let inode = img[at..at + isz].to_vec();
    // The first index node names its first leaf in every entry.
    let top = l32(&inode, 0x28 + 16) as usize * 1024;
    let leaf = l32(&img, top + 16);
    for e in 0..l16(&img, top + 2) as usize {
        pl32(&mut img, top + 16 + 12 * e, leaf);
    }
    let whole = img.clone();
    for k in 1..1900 {
        img[at + k * isz..at + (k + 1) * isz].copy_from_slice(&inode);
    }
    for (what, img) in [("one tree", whole), ("all inodes", img)] {
        let mut d = mem_from(&img);
        let mut dev = Reads(&mut d, 0);
        let r = Fs::repair(&mut dev, small(), CHECK_MEMORY_LEAST, &mut |_| {}).unwrap();
        let read = dev.1 >> 20;
        println!("{what}: {} beyond, {read} MiB read, {:?}", r.found.beyond, r.found.problems.last());
        assert!(r.found.beyond > 0 && r.left.is_none());
        assert!(read < 128, "{read} MiB of a disk of 64");
        assert!(img_bytes(&mut d) == img);
    }
}

/// Directories in each other as deep as the disk has room for.
#[test]
fn a_deep_tree_is_walked_with_little_memory() {
    let mut fs = mount(fresh(64 << 20, &MkfsOptions { inode_ratio: 4096, ..opts1k() }));
    let mut d = ROOT_INO;
    for _ in 0..6000 {
        d = fs.mkdir(d, b"d", 0o755, 0, 0).unwrap();
    }
    fs.sync().unwrap();
    // 256 KiB hold a path of 2,048: more is refused, not begun.
    assert_eq!(fs.check_within(CHECK_MEMORY_LEAST, &mut |_| {}).map(|_| ()), Err(Error::NoMemory));
    let r = fs.check_within(1 << 20, &mut |_| {}).unwrap();
    assert!(r.is_clean() && r.dirs == 6002, "{:#?}", r.problems);
}
