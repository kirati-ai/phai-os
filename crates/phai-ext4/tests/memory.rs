//! `MountOptions::memory` is all a mount holds, whatever the disk is and whatever is done on it.
use crate::common::*;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;
use std::alloc::Layout;
use std::cell::Cell;
use std::rc::Rc;

thread_local! {
    static HELD: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
    /// Whether the disk itself asks: its bytes are not the mount's.
    static DISK: Cell<bool> = const { Cell::new(false) };
}
/// What the kernel's heap gives for a piece: phai-kmem's classes, then whole pages, a power of two of them.
fn given(size: usize) -> usize {
    let class = [16, 32, 48, 64, 96, 128, 192, 256, 384, 512, 1024, 2048].into_iter().find(|&c| c >= size);
    class.unwrap_or_else(|| size.next_power_of_two().max(4096))
}
pub fn asked(l: Layout, wanted: bool) -> bool {
    let n = given(l.size()) as isize;
    count(if wanted { n } else { -n });
    true
}
fn count(n: isize) {
    if DISK.try_with(Cell::get).unwrap_or(true) {
        return;
    }
    let _ = HELD.try_with(|h| {
        h.set(h.get() + n);
        let _ = PEAK.try_with(|p| p.set(p.get().max(h.get())));
    });
}
/// What `f` held at its most, above what was held before it.
fn peak<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let before = HELD.get();
    PEAK.set(before);
    let r = f();
    (r, (PEAK.get() - before) as usize)
}

/// A disk that takes no memory of the mount's, and fails from its `left`th write on.
struct Disk<'a>(&'a mut MemDevice, Rc<Cell<u64>>);
fn disk(d: &mut MemDevice) -> Disk<'_> {
    Disk(d, Rc::new(Cell::new(u64::MAX)))
}
fn apart<R>(f: impl FnOnce() -> R) -> R {
    let was = DISK.replace(true);
    let r = f();
    DISK.set(was);
    r
}
impl BlockDevice for Disk<'_> {
    fn size(&self) -> u64 {
        self.0.size()
    }
    fn read_at(&mut self, off: u64, b: &mut [u8]) -> std::result::Result<(), IoError> {
        apart(|| self.0.read_at(off, b))
    }
    fn write_at(&mut self, off: u64, b: &[u8]) -> std::result::Result<(), IoError> {
        self.1.set(self.1.get().checked_sub(1).ok_or(IoError)?);
        apart(|| self.0.write_at(off, b))
    }
    fn flush(&mut self) -> std::result::Result<(), IoError> {
        if self.1.get() == 0 { Err(IoError) } else { Ok(()) }
    }
}

fn with(memory: usize) -> MountOptions {
    MountOptions { time: T0, memory, ..MountOptions::default() }
}
const LONG: usize = 240;
fn name(k: usize) -> Vec<u8> {
    format!("{k:05}{}", "n".repeat(LONG)).into_bytes()
}
const DIRS: usize = 6;
const NAMES: usize = 3000;

/// What a hostile stick has: directories without an index, of names as long as they come; a file and an orphan of thousands of
/// pieces in every group; a journal that ends in the middle of a transaction of many blocks.
fn hostile(bs: u32) -> MemDevice {
    let o = MkfsOptions { block_size: bs, metadata_csum: false, bit64: false, inode_ratio: 32768, journal_blocks: Some(4096), ..MkfsOptions::default() };
    let mut d = fresh(256 << 20, &o);
    let mut sb = [0; 1024];
    d.read_at(1024, &mut sb).unwrap();
    // Without dir_index: every directory stays linear.
    let c = l32(&sb, 0x5C);
    pl32(&mut sb, 0x5C, c & !0x20);
    d.write_at(1024, &sb).unwrap();
    let mut fs = mount(d);
    let f = fs.create(ROOT_INO, b"pieces", 0o644, 0, 0).unwrap();
    let g = fs.create(ROOT_INO, b"gone", 0o644, 0, 0).unwrap();
    for k in 0..6000u64 {
        for i in [f, g] {
            fs.write(i, 2 * k * bs as u64, b"x").unwrap();
        }
    }
    for k in 0..DIRS {
        let dir = fs.mkdir(ROOT_INO, format!("d{k}").as_bytes(), 0o755, 0, 0).unwrap();
        for n in 0..NAMES {
            if n == 0 { fs.create(dir, &name(n), 0o644, 0, 0).unwrap() } else { let f = fs.lookup(dir, &name(0)).unwrap(); fs.link(dir, &name(n), f).unwrap(); f };
        }
    }
    fs.open_ref(g).unwrap();
    fs.unlink(ROOT_INO, b"gone").unwrap();
    fs.sync().unwrap();
    // The machine stops: the orphan stays, and the journal is replayed.
    fs.into_device()
}

#[test]
fn everything_on_a_hostile_disk_is_within_the_least_memory() {
    for bs in [1024, 4096] {
        let mut d = hostile(bs);
        for memory in [MEMORY_LEAST, 4 << 20] {
            let mut d = d.clone();
            let mut most = 0;
            let mut step = |what: &str, m: usize| {
                apart(|| println!("{bs}, {memory}: {what}: {m}"));
                most = most.max(m);
            };
            let start = HELD.get();
            let (mut fs, m) = peak(|| Fs::mount(disk(&mut d), with(memory)).unwrap());
            assert_eq!(fs.read_only_reason(), None);
            assert_eq!(fs.orphans_processed(), 1);
            step("mount", m);
            let above = |fs_held: isize| (PEAK.get() - fs_held) as usize;
            PEAK.set(HELD.get());
            // Every name listed, looked for (some of them, for a directory without an index is read for each) and its file read.
            for k in 0..DIRS {
                let dir = fs.lookup(ROOT_INO, format!("d{k}").as_bytes()).unwrap();
                let (mut pos, mut n) = (0, 0);
                loop {
                    let (v, next) = fs.readdir(dir, pos, 32).unwrap();
                    for e in &v {
                        fs.stat(e.ino).unwrap();
                    }
                    n += v.len();
                    let Some(p) = next else { break };
                    pos = p;
                }
                assert_eq!(n, NAMES + 2);
                for n in (0..NAMES).step_by(271) {
                    fs.lookup(dir, &name(n)).unwrap();
                }
                assert_eq!(fs.lookup(dir, b"none"), Err(Error::NotFound));
            }
            let f = fs.lookup(ROOT_INO, b"pieces").unwrap();
            let mut b = [0; 1];
            for k in (0..6000).step_by(7) {
                fs.read(f, 2 * k * bs as u64, &mut b).unwrap();
                assert_eq!(b, *b"x");
            }
            step("walk", above(start));
            PEAK.set(HELD.get());
            let (d0, d1) = (fs.lookup(ROOT_INO, b"d0").unwrap(), fs.lookup(ROOT_INO, b"d1").unwrap());
            for k in 0..60 {
                let i = fs.create(d0, &name(10_000 + k), 0o644, 0, 0).unwrap();
                fs.write(i, 0, &[7; 70_000]).unwrap();
                fs.set_xattr(i, 1, b"a", Some(&[9; 300]), SetAttr::default()).unwrap();
                fs.rename(d0, &name(10_000 + k), d1, &name(20_000 + k)).unwrap();
            }
            for k in 0..1000u32 {
                fs.create(ROOT_INO, format!("{k}").as_bytes(), 0o644, 0, 0).unwrap();
            }
            step("change", above(start));
            PEAK.set(HELD.get());
            // Thousands of pieces: cut to a half, then without a name.
            let free = fs.counts().unwrap().free;
            fs.truncate(f, 6000 * bs as u64).unwrap();
            fs.unlink(ROOT_INO, b"pieces").unwrap();
            fs.sync().unwrap();
            assert!(fs.counts().unwrap().free >= free + 6000);
            for n in 1..200 {
                fs.unlink(d0, &name(n)).unwrap();
            }
            step("drop", above(start));
            PEAK.set(HELD.get());
            fs.unmount().unwrap();
            step("unmount", above(start));
            assert!(most <= memory, "{most} of {memory}");
            assert_eq!(HELD.get(), start);
            assert_clean(&mut mount(&mut d));
        }
        // Less than the least is refused before anything is written.
        let before = img_bytes(&mut d);
        for memory in [0, 10_000, 100_000, 200_000] {
            let r = Fs::mount(&mut d, with(memory)).map(|_| ());
            assert!(matches!(r, Err(Error::NoMemory | Error::ReplayLimit)), "{memory}: {r:?}");
        }
        assert!(img_bytes(&mut d) == before);
    }
}

/// A mount refused for memory at any figure held no more than it, and wrote nothing; one that stands works.
#[test]
fn any_figure_is_kept_or_refused() {
    for bs in [1024, 4096] {
        let mut clean = hostile(bs);
        let before = img_bytes(&mut clean);
        let (mut no, mut yes) = (0, 0);
        for memory in (0..2 << 20).step_by(50_000) {
            for read_only in [false, true] {
                let mut d = clean.clone();
                let (r, m) = peak(|| Fs::mount(disk(&mut d), MountOptions { read_only, ..with(memory) }).map(|mut fs| {
                    let dir = fs.lookup(ROOT_INO, b"d3").unwrap();
                    fs.lookup(dir, &name(NAMES - 1)).unwrap();
                    if !read_only {
                        fs.create(dir, b"new", 0o644, 0, 0).unwrap();
                        fs.unmount().unwrap();
                    }
                }));
                match r {
                    Ok(()) => {
                        yes += 1;
                        assert!(m <= memory, "{m} of {memory}");
                    }
                    Err(e) => {
                        no += 1;
                        assert!(matches!(e, Error::NoMemory | Error::ReplayLimit) && memory < MEMORY_LEAST, "{memory}: {e:?}");
                        assert!(m <= memory.max(16 << 10), "{m} of {memory}, refused");
                        assert!(img_bytes(&mut d) == before, "{memory}: written");
                    }
                }
            }
        }
        println!("{bs}: {no} refused, {yes} stood");
    }
}

/// The power goes, or the disk, at every write of a file's cut and end in steps: the file is there with its old size or its
/// new, or gone, and the next mount gives back the rest.
#[test]
fn a_file_dropped_in_steps_is_whole_after_a_cut_at_any_write() {
    let mut fs = mount(hostile(1024));
    for k in 0..DIRS {
        let d = fs.lookup(ROOT_INO, format!("d{k}").as_bytes()).unwrap();
        for n in 200..NAMES {
            fs.unlink(d, &name(n)).unwrap();
        }
    }
    let d = fs.unmount().unwrap();
    let run = |left: u64, seen: &mut [u32; 3]| {
        let mut d = d.clone();
        let done = (|| -> Result<()> {
            let mut fs = Fs::mount(Disk(&mut d, Rc::new(Cell::new(left))), with(MEMORY_LEAST))?;
            let f = fs.lookup(ROOT_INO, b"pieces")?;
            fs.truncate(f, 9000 * 1024)?;
            fs.sync()?;
            fs.unlink(ROOT_INO, b"pieces")?;
            fs.unmount()?;
            Ok(())
        })();
        let mut fs = Fs::mount(d, with(MEMORY_LEAST)).unwrap();
        assert_eq!(fs.read_only_reason(), None);
        let r = fs.check().unwrap();
        assert!(r.is_clean(), "{left}: {:#?}", r.problems);
        let size = fs.lookup(ROOT_INO, b"pieces").and_then(|f| fs.stat(f)).map(|s| s.size);
        seen[match size {
            Ok(s) if s == 9000 * 1024 => 1,
            Ok(s) => (assert_eq!(s, 11998 * 1024 + 1), 0).1,
            Err(e) => (assert_eq!(e, Error::NotFound), 2).1,
        }] += 1;
        // What said it was done is done.
        assert!(done.is_err() || size == Err(Error::NotFound), "{left}");
        done.is_ok()
    };
    let mut seen = [0; 3];
    let mut n = 0;
    let mut writes = 0;
    while !run(n, &mut seen) {
        writes = n;
        n += 1 + n / 40;
    }
    println!("{writes} writes; old size {}, new {}, gone {}", seen[0], seen[1], seen[2]);
    assert!(seen.iter().all(|&s| s > 0));
}

/// The disk refuses each write of an unmount in turn: the next mount finds all that was synced, whether it replays the
/// journal or not, and until the last write the disk says it was in use.
#[test]
fn an_unmount_that_fails_leaves_a_disk_to_be_replayed() {
    for bs in [1024, 4096] {
        let o = MkfsOptions { block_size: bs, ..MkfsOptions::default() };
        let mut fs = mount(fresh(32 << 20, &o));
        for k in 0..50u32 {
            fs.create(ROOT_INO, format!("before{k}").as_bytes(), 0o644, 0, 0).unwrap();
        }
        let base = fs.unmount().unwrap();
        let mut last = 0;
        for left in 0.. {
            // Its writes are counted from the unmount on.
            let mut d = base.clone();
            let dev = disk(&mut d);
            let writes = dev.1.clone();
            let mut fs = Fs::mount(dev, with(MEMORY_LEAST)).unwrap();
            let f = fs.create(ROOT_INO, b"synced", 0o644, 0, 0).unwrap();
            fs.write(f, 0, &[5; 9000]).unwrap();
            fs.sync().unwrap();
            for k in 0..30u32 {
                fs.create(ROOT_INO, format!("last{k}").as_bytes(), 0o644, 0, 0).unwrap();
            }
            writes.set(left);
            let r = fs.unmount().map(|_| ());
            let mut sb = [0; 1024];
            d.read_at(1024, &mut sb).unwrap();
            let in_use = l32(&sb, 0x60) & 4 != 0;
            assert!(in_use || r.is_ok() || left > 0);
            let mut fs = mount(&mut d);
            assert_eq!(fs.read_only_reason(), None, "{left}");
            assert_clean(&mut fs);
            let f = fs.lookup(ROOT_INO, b"synced").unwrap();
            let mut b = [0; 9000];
            assert_eq!(fs.read(f, 0, &mut b), Ok(9000));
            assert_eq!(b, [5; 9000]);
            let n = (0..30u32).filter(|k| fs.lookup(ROOT_INO, format!("last{k}").as_bytes()).is_ok()).count();
            assert!(n == 0 || n == 30, "{left}: {n} of one transaction");
            if r.is_ok() {
                assert!(!in_use && n == 30);
                last = left;
                break;
            }
            // Only a refused last flush leaves it marked clean, with all of it written.
            assert!(in_use || n == 30, "{left}");
        }
        println!("{bs}: an unmount of {last} writes");
    }
}
