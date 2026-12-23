//! Review L25: how much a mount holds is bounded by the machine, not by the disk, and a mount always gets further than the
//! one before it.
use crate::common::*;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;
use std::alloc::Layout;
use std::cell::Cell;

thread_local! {
    static HELD: Cell<usize> = const { Cell::new(0) };
    static PEAK: Cell<usize> = const { Cell::new(0) };
}

/// What the kernel's heap gives for a piece: phai-kmem's SIZE_CLASSES, then whole pages, a power of two of them.
fn given(size: usize) -> usize {
    let class = [16, 32, 48, 64, 96, 128, 192, 256, 384, 512, 1024, 2048].into_iter().find(|&c| c >= size);
    class.unwrap_or_else(|| size.next_power_of_two().max(4096))
}
pub fn ask(l: Layout, wanted: bool) -> bool {
    let n = given(l.size());
    let _ = HELD.try_with(|h| {
        // A piece may come from another thread: never below nothing.
        h.set(if wanted { h.get() + n } else { h.get().saturating_sub(n) });
        let _ = PEAK.try_with(|p| p.set(p.get().max(h.get())));
    });
    true
}
fn held() -> usize {
    HELD.get()
}
/// What `f` held at its most, above what was held before it.
fn peak<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = held();
    PEAK.set(before);
    let r = f();
    (r, PEAK.get() - before)
}

fn small() -> MountOptions {
    MountOptions { time: T0, cache_blocks: 16, ..MountOptions::default() }
}

/// A disk with `n` files unlinked while open: orphans, as the machine that stopped left them.
fn with_orphans(size: u64, o: &MkfsOptions, n: usize) -> MemDevice {
    let mut fs = mount(fresh(size, o));
    let d = fs.mkdir(ROOT_INO, b"d", 0o755, 0, 0).unwrap();
    for k in 0..n {
        let name = format!("f{k}");
        let f = fs.create(d, name.as_bytes(), 0o644, 0, 0).unwrap();
        if k % 8 == 0 {
            fs.write(f, 0, b"held").unwrap();
        }
        fs.open_ref(f).unwrap();
        fs.unlink(d, name.as_bytes()).unwrap();
    }
    fs.unmount().unwrap()
}
fn few_inodes_a_block(orphan_file: bool) -> MkfsOptions {
    MkfsOptions { inode_ratio: 2048, orphan_file, journal_blocks: Some(1024), ..opts1k() }
}

/// Twelve thousand orphans in three thousand blocks of inodes: they were all changed, and kept as they were, in one operation.
#[test]
fn many_orphans_take_the_memory_of_a_few() {
    let mut d = with_orphans(64 << 20, &few_inodes_a_block(false), 12_000);
    let (n, most) = peak(|| {
        let fs = Fs::mount(&mut d, small()).unwrap();
        assert_eq!(fs.read_only_reason(), None);
        fs.orphans_processed()
    });
    eprintln!("{n} orphans, {most} bytes at the most");
    assert_eq!(n, 12_000);
    assert!(most < 2 << 20, "{most}");
    assert_clean(&mut mount(d));
}

/// The power goes after each write of the cleanup: the disk mounts, and only what was left is finished.
#[test]
fn a_power_cut_between_two_transactions_of_the_cleanup() {
    let pieces = || {
        // One orphan, of 6,000 pieces: more than one transaction takes.
        let mut fs = mount(fresh(128 << 20, &opts4k()));
        let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
        for k in 0..6000 {
            fs.write(f, 2 * k * 4096, b"x").unwrap();
        }
        fs.open_ref(f).unwrap();
        fs.unlink(ROOT_INO, b"f").unwrap();
        fs.unmount().unwrap()
    };
    let list = with_orphans(16 << 20, &few_inodes_a_block(false), 1500);
    let file = with_orphans(16 << 20, &few_inodes_a_block(true), 200);
    for (what, base, n) in [("list", list, 1500), ("file", file, 200), ("pieces", pieces(), 1)] {
        let mut rec = Rec { inner: base.clone(), log: Vec::new() };
        let fs = Fs::mount(&mut rec, MountOptions { commit_every: 40, ..small() }).unwrap();
        assert_eq!((fs.read_only_reason(), fs.orphans_processed()), (None, n), "{what}");
        drop(fs);
        let writes: Vec<usize> = (0..rec.log.len()).filter(|&i| matches!(rec.log[i], Ev::W(..))).collect();
        let step = (writes.len() / 60).max(1);
        let mut left = Vec::new();
        for &upto in writes.iter().step_by(step).chain(writes.last()) {
            let mut d = base.clone();
            for e in &rec.log[..=upto] {
                if let Ev::W(off, b) = e {
                    d.write_at(*off, b).unwrap();
                }
            }
            let mut fs = Fs::mount(&mut d, small()).unwrap();
            assert_eq!(fs.read_only_reason(), None, "{what}, cut after {upto}");
            left.push(fs.orphans_processed());
            assert_clean(&mut fs);
        }
        eprintln!("{what}: {} writes, left after each cut {left:?}", writes.len());
        assert!(left.is_sorted_by(|a, b| a >= b) && left[0] == n && left[left.len() - 1] == 0, "{what}: {left:?}");
        assert!(n == 1 || left.iter().any(|&l| l > 0 && l < n), "{what}: all in one transaction");
    }
}

/// The list goes wrong after its first hundred: those are finished, the rest is left alone, and the mount after says the same.
#[test]
fn orphans_before_a_broken_one_are_finished() {
    let mut d = with_orphans(16 << 20, &few_inodes_a_block(false), 200);
    let mut img = img_bytes(&mut d);
    // The head is the last unlinked; a hundred on, the next is an inode that is free.
    let isz = l16(&img, 1024 + 0x58) as usize;
    let table = geo(&img).jino_off - 7 * isz;
    let ipg = l32(&img, 1024 + 0x28);
    let mut ino = l32(&img, 1024 + 0xE8);
    assert!(ino < ipg, "all in the first group");
    for _ in 0..99 {
        ino = l32(&img, table + (ino as usize - 1) * isz + 0x14);
    }
    pl32(&mut img, table + (ino as usize - 1) * isz + 0x14, ipg - 1);
    let mut d = mem_from(&img);
    for n in [100, 0] {
        let fs = Fs::mount(&mut d, small()).unwrap();
        assert_eq!((fs.read_only_reason(), fs.orphans_processed()), (Some("the orphan list is corrupt"), n));
    }
}

/// The least `tables_limit` a disk is mounted with. Each refusal leaves the disk and the heap as they were.
fn least_tables(d: &mut MemDevice) -> usize {
    let before = img_bytes(&mut d.clone());
    let (mut no, mut yes) = (0, 16 << 20);
    let mut first = true;
    while no + 1 < yes {
        let limit = if first { 0 } else { (no + yes) / 2 };
        first = false;
        let had = held();
        let r = Fs::mount(&mut *d, MountOptions { tables_limit: limit, ..small() }).map(|_| ());
        match r {
            Ok(()) => yes = limit,
            Err(e) => {
                assert_eq!(e, Error::NoMemory, "{limit}");
                assert_eq!(held(), had, "{limit}: memory not given back");
                no = limit;
            }
        }
        if r.is_err() {
            assert!(img_bytes(d) == before, "{limit}: the disk was written");
        } else {
            *d = mem_from(&before);
        }
    }
    yes
}

/// What is reckoned for the tables covers what the heap gives for them, and not twice as much is asked as it takes.
#[test]
fn the_tables_are_reckoned_as_the_heap_gives_them() {
    // 3,000 groups of 8 MiB, sparse: the image is too large to compare whole, so only the count.
    let o = MkfsOptions { inode_ratio: 1 << 20, journal_blocks: Some(4096), ..opts1k() };
    let mut d = fresh(3000 << 23, &o);
    let ro = |limit| MountOptions { read_only: true, tables_limit: limit, ..small() };
    let (mut no, mut yes) = (0, 16 << 20);
    while no + 1 < yes {
        let had = held();
        let at = (no + yes) / 2;
        match Fs::mount(&mut d, ro(at)).map(|_| ()) {
            Ok(()) => yes = at,
            Err(e) => {
                assert_eq!((e, held()), (Error::NoMemory, had));
                no = at;
            }
        }
    }
    let had = held();
    let fs = Fs::mount(&mut d, ro(yes)).unwrap();
    let takes = held() - had;
    drop(fs);
    eprintln!("3,000 groups: {yes} bytes reckoned, {takes} given");
    // Beside the tables: 16 blocks of cache and their node, the super block.
    assert!(takes <= yes + 24 * 1024 && takes >= yes / 2, "{takes} for {yes}");
}

/// Past the limit nothing is made for the groups: a disk of 17,000 is refused in the memory of its super block.
#[test]
fn a_disk_of_too_many_groups_is_refused_before_its_tables() {
    let o = MkfsOptions { inode_ratio: 1 << 20, journal_blocks: Some(4096), ..opts1k() };
    let mut d = fresh(17_000 << 23, &o);
    for limit in [0, 1, 1 << 20] {
        let (r, most) = peak(|| Fs::mount(&mut d, MountOptions { tables_limit: limit, ..small() }).map(|_| ()));
        assert_eq!(r, Err(Error::NoMemory), "{limit}");
        assert!(most < 32 * 1024, "{limit}: {most}");
    }
    assert_eq!(Fs::mount(&mut d, small()).unwrap().read_only_reason(), None);
}

/// A journal in 4,200 pieces: the hostile image of l24.rs, its pieces counted in both tables and the journal's list.
#[test]
fn a_journal_in_pieces_is_counted_too() {
    let mut fs = mount(fresh(8 << 20, &MkfsOptions { journal_blocks: Some(4200), ..opts1k() }));
    let f = fs.create(ROOT_INO, b"tree", 0o644, 0, 0).unwrap();
    fs.write(f, 0, &vec![1; 60 * 1024]).unwrap();
    let mut img = img_bytes(&mut fs.unmount().unwrap());
    let g = geo(&img);
    let isz = l16(&img, 1024 + 0x58) as usize;
    let at = g.jino_off - 7 * isz + (f as usize - 1) * isz;
    let tree = l32(&img, at + 0x28 + 20) as usize;
    assert!(l16(&img, at + 0x28 + 16) >= 60 && g.jlen == 4200);
    // 50 leaves of 84 under one index block.
    let head = |img: &mut [u8], o: usize, n: u16, max: u16, depth: u16| {
        img[o..o + 12].fill(0);
        for (k, v) in [0xF30A, n, max, depth].into_iter().enumerate() {
            pl16(img, o + 2 * k, v);
        }
    };
    for leaf in 0..50 {
        let o = (tree + 1 + leaf) * 1024;
        head(&mut img, o, 84, 84, 0);
        for k in 0..84 {
            let l = (leaf * 84 + k) as u32;
            for (x, v) in [l, 1, g.jstart as u32 + l].into_iter().enumerate() {
                pl32(&mut img, o + 12 + 12 * k + 4 * x, v);
            }
        }
        for (x, v) in [(leaf * 84) as u32, (tree + 1 + leaf) as u32, 0].into_iter().enumerate() {
            pl32(&mut img, tree * 1024 + 12 + 12 * leaf + 4 * x, v);
        }
    }
    head(&mut img, tree * 1024, 50, 84, 1);
    head(&mut img, g.jino_off + 0x28, 1, 4, 2);
    for (x, v) in [0, tree as u32, 0].into_iter().enumerate() {
        pl32(&mut img, g.jino_off + 0x34 + 4 * x, v);
    }
    let mut d = mem_from(&img);
    let least = least_tables(&mut d);
    let had = held();
    let fs = Fs::mount(&mut d, MountOptions { read_only: true, tables_limit: least, ..small() }).unwrap();
    let takes = held() - had;
    drop(fs);
    eprintln!("4,200 pieces: {least} bytes reckoned, {takes} given");
    assert!(takes <= least + 24 * 1024 && takes >= least / 2, "{takes} for {least}");
}

// ---- L28: a file that names blocks it cannot have ----------------------------------------------------

/// A device that stops the test, not the machine, when a mount goes round without end.
struct Bound<'a>(&'a mut MemDevice, usize);
impl BlockDevice for Bound<'_> {
    fn size(&self) -> u64 {
        self.0.size()
    }
    fn read_at(&mut self, off: u64, b: &mut [u8]) -> std::result::Result<(), IoError> {
        self.0.read_at(off, b)
    }
    fn write_at(&mut self, off: u64, b: &[u8]) -> std::result::Result<(), IoError> {
        self.1 = self.1.checked_sub(1).expect("a mount that does not end");
        self.0.write_at(off, b)
    }
    fn flush(&mut self) -> std::result::Result<(), IoError> {
        self.0.flush()
    }
}

/// A disk of 1 KiB blocks with file `f`, 60 leaves of 84 extents of one block under one index block, each naming block
/// `name(index block, geometry, inode table)`; the head of the orphan list when `orphan`.
fn file_of_one_block(orphan: bool, name: impl Fn(u64, &Geo, u64) -> u64) -> (Vec<u8>, u32) {
    let mut fs = mount(fresh(16 << 20, &MkfsOptions { metadata_csum: false, bit64: false, ..few_inodes_a_block(false) }));
    let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
    fs.write(f, 0, &vec![1; 70 * 1024]).unwrap();
    let mut img = img_bytes(&mut fs.unmount().unwrap());
    let g = geo(&img);
    let isz = l16(&img, 1024 + 0x58) as usize;
    let table = g.jino_off - 7 * isz;
    let at = table + (f as usize - 1) * isz;
    assert!(l16(&img, at + 0x28 + 16) >= 61);
    let top = l32(&img, at + 0x28 + 20) as usize;
    let block = name(top as u64, &g, (at / 1024) as u64) as u32;
    let node = |img: &mut [u8], o: usize, n: u16, max: u16, depth: u16, entry: &dyn Fn(u32) -> [u32; 3]| {
        for (k, v) in [0xF30A, n, max, depth, 0, 0].into_iter().enumerate() {
            pl16(img, o + 2 * k, v);
        }
        for k in 0..n as u32 {
            for (x, v) in entry(k).into_iter().enumerate() {
                pl32(img, o + 12 + 12 * k as usize + 4 * x, v);
            }
        }
    };
    for leaf in 0..60 {
        node(&mut img, (top + 1 + leaf) * 1024, 84, 84, 0, &|k| [leaf as u32 * 84 + k, 1, block]);
    }
    node(&mut img, top * 1024, 60, 84, 1, &|k| [k * 84, top as u32 + 1 + k, 0]);
    node(&mut img, at + 0x28, 1, 4, 2, &|_| [0, top as u32, 0]);
    pl32(&mut img, at + 4, 60 * 84 * 1024);
    if orphan {
        pl16(&mut img, at + 0x1A, 0);
        pl32(&mut img, at + 0x14, 0);
        pl32(&mut img, 1024 + 0xE8, f);
    }
    (img, f)
}

/// An orphan that names a block of its own tree: what a turn did went with that block at its commit, and the next did it again.
#[test]
fn an_orphan_that_frees_its_own_tree_ends_the_cleanup() {
    let bitmap = |_, g: &Geo, _| g.bitmap;
    let names: [(&str, &dyn Fn(u64, &Geo, u64) -> u64); 6] = [
        ("its index block", &|top, _, _| top),
        ("its last leaf", &|top, _, _| top + 60),
        ("its inode", &|_, _, table| table),
        ("the bitmap", &bitmap),
        ("the journal", &|_, g, _| g.jstart + 5),
        ("a free block", &|_, _, _| 16_000),
    ];
    for (what, name) in names {
        let mut d = mem_from(&file_of_one_block(true, name).0);
        for _ in 0..2 {
            let fs = Fs::mount(Bound(&mut d, 5000), small()).unwrap();
            assert_eq!((fs.read_only_reason(), fs.orphans_processed()), (Some("the orphan list is corrupt"), 0), "{what}");
        }
    }
}

/// A file whose data is the inode table, a bitmap or the journal is neither read nor written, nor freed.
#[test]
fn a_file_has_none_of_the_file_system_s_blocks() {
    let names: [&dyn Fn(u64, &Geo, u64) -> u64; 3] = [&|_, _, table| table, &|_, g, _| g.bitmap, &|_, g, _| g.jstart + 5];
    for name in names {
        let (img, f) = file_of_one_block(false, name);
        let mut fs = mount(mem_from(&img));
        let (mut b, no) = ([0; 100], Error::Corrupt("a file with the file system's own blocks"));
        assert_eq!(fs.read(f, 5000, &mut b), Err(no));
        assert_eq!(fs.write(f, 5000, &b), Err(no));
        assert_eq!(fs.truncate(f, 1024), Err(no));
        assert_eq!(fs.unlink(ROOT_INO, b"f"), Err(no));
        // The rest of the disk goes on, and nothing of that is in it.
        fs.mkdir(ROOT_INO, b"d", 0o755, 0, 0).unwrap();
        fs.sync().unwrap();
        assert_eq!((fs.read_only_reason(), fs.lookup(ROOT_INO, b"f")), (None, Ok(f)));
    }
}

/// Orphans' runs in more groups than the journal has room for at once: some at a time, not a list called corrupt.
#[test]
fn an_orphan_over_many_groups_with_a_small_journal() {
    // 1,300 groups of 8 MiB, one block of the file in each: 1,300 bitmaps, and the journal takes 1,023 blocks.
    let groups = 1300u64;
    let o = MkfsOptions { inode_ratio: 1 << 20, journal_blocks: Some(1024), ..opts1k() };
    let mut d = fresh(groups << 23, &o);
    let mut fs = mount(&mut d);
    let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
    // Its blocks become the tree laid by hand below.
    fs.write(f, 0, &vec![1; 20 * 1024]).unwrap();
    fs.open_ref(f).unwrap();
    fs.unlink(ROOT_INO, b"f").unwrap();
    let mut d = fs.unmount().map(|d| d.clone()).unwrap();
    let mut sb = [0; 1024];
    d.read_at(1024, &mut sb).unwrap();
    // The descriptors are changed by hand: without their checksums.
    let ro = l32(&sb, 0x64) & !0x10;
    pl32(&mut sb, 0x64, ro);
    d.write_at(1024, &sb).unwrap();
    let at = |d: &mut MemDevice, o: u64, n: usize| {
        let mut b = vec![0; n];
        d.read_at(o, &mut b).unwrap();
        b
    };
    let isz = l16(&sb, 0x58) as u64;
    let gd = |d: &mut MemDevice, g: u64| at(d, 2048 + 32 * g, 32);
    let ino_at = l32(&gd(&mut d, 0), 8) as u64 * 1024 + (f as u64 - 1) * isz;
    let mut ino = at(&mut d, ino_at, isz as usize);
    let top = l32(&ino, 0x28 + 20) as u64;
    assert!(l16(&ino, 0x28 + 16) >= 20);
    // The last block of each group from the second on, but the last's, taken in its bitmap and its descriptor.
    let runs = groups as usize - 2;
    for g in 1..=runs as u64 {
        let mut e = gd(&mut d, g);
        let p = 1 + 8192 * (g + 1) - 1;
        let bb = l32(&e, 0) as u64 * 1024;
        let mut b = at(&mut d, bb, 1024);
        if l16(&e, 18) & 2 != 0 {
            // Not made yet: what the group has of its own is before the rest, as mkfs lays it.
            let used = 8192 - l16(&e, 12) as usize;
            b.fill(0);
            (0..used).for_each(|x| b[x / 8] |= 1 << (x % 8));
        }
        b[1023] |= 0x80;
        d.write_at(bb, &b).unwrap();
        let free = l16(&e, 12) - 1;
        let flags = l16(&e, 18) & !2;
        pl16(&mut e, 12, free);
        pl16(&mut e, 18, flags);
        d.write_at(2048 + 32 * g, &e).unwrap();
        let k = g as usize - 1;
        let leaf = (top + 1 + k as u64 / 84) * 1024;
        let mut x = [0; 12];
        for (y, v) in [k as u32, 1, p as u32].into_iter().enumerate() {
            pl32(&mut x, 4 * y, v);
        }
        d.write_at(leaf + 12 + 12 * (k as u64 % 84), &x).unwrap();
    }
    let node = |n: usize, max: u16, depth: u16| {
        let mut h = [0; 12];
        for (k, v) in [0xF30A, n as u16, max, depth].into_iter().enumerate() {
            pl16(&mut h, 2 * k, v);
        }
        h
    };
    let leaves = runs.div_ceil(84);
    for l in 0..leaves {
        d.write_at((top + 1 + l as u64) * 1024, &node(84.min(runs - 84 * l), 84, 0)).unwrap();
        let mut x = [0; 12];
        pl32(&mut x, 0, 84 * l as u32);
        pl32(&mut x, 4, top as u32 + 1 + l as u32);
        d.write_at(top * 1024 + 12 + 12 * l as u64, &x).unwrap();
    }
    d.write_at(top * 1024, &node(leaves, 84, 1)).unwrap();
    ino[0x28..0x34].copy_from_slice(&node(1, 4, 2));
    ino[0x34..0x40].fill(0);
    pl32(&mut ino, 0x38, top as u32);
    d.write_at(ino_at, &ino).unwrap();
    let fs = Fs::mount(Bound(&mut d, 100_000), small()).unwrap();
    assert_eq!((fs.read_only_reason(), fs.orphans_processed()), (None, 1));
}
