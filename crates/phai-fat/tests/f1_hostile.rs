//! Review L36: phai-fat read once more for ค5.12, which mounts sticks from outside (desk-walls): what a disk can make long, what a
//! mount takes and reads before it answers, `..` that lies, and errors of the disk in the middle of a change.
use crate::common::*;
use phai_fat::*;
use std::alloc::Layout;
use std::cell::Cell;
use std::rc::Rc;

const EOC: u32 = 0x0FFF_FFFF;

thread_local! {
    /// No piece above 64 KiB is given, as the kernel's heap answers when memory is short.
    static SMALL: Cell<bool> = const { Cell::new(false) };
    static HELD: Cell<isize> = const { Cell::new(0) };
    static MOST: Cell<isize> = const { Cell::new(0) };
}
pub fn asked(l: Layout, wanted: bool) -> bool {
    if wanted && SMALL.get() && l.size() > 65536 {
        return false;
    }
    HELD.set(HELD.get() + if wanted { l.size() as isize } else { -(l.size() as isize) });
    MOST.set(MOST.get().max(HELD.get()));
    true
}

/// The most memory `f` held at once, beside what was there, and what it still holds.
fn memory<T>(f: impl FnOnce() -> T) -> (T, usize, usize) {
    let before = HELD.get();
    MOST.set(before);
    let r = f();
    (r, (MOST.get() - before) as usize, (HELD.get() - before).max(0) as usize)
}
fn small<T>(f: impl FnOnce() -> T) -> T {
    SMALL.set(true);
    let r = f();
    SMALL.set(false);
    r
}

fn geo(d: &MemDev) -> Geometry {
    Fs::mount(d.clone(), Options { read_only: true, ..Options::default() }).unwrap().geometry().clone()
}
fn csec(g: &Geometry, c: u32) -> u64 {
    u64::from(g.first_data_sector) + u64::from(c - 2) * u64::from(g.sectors_per_cluster)
}
fn fat_many(d: &mut MemDev, g: &Geometry, es: impl Iterator<Item = (u32, u32)>) {
    for (c, v) in es {
        let off = u64::from(c) * 4;
        for copy in 0..u64::from(g.fats) {
            let lba = u64::from(g.reserved_sectors) + copy * u64::from(g.fat_sectors) + off / 512;
            let b = d.blocks.entry(lba).or_insert_with(|| Box::new([0u8; 512]));
            let i = (off % 512) as usize;
            b[i..i + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
}
fn ent(name: &[u8; 11], attr: u8, c: u32, size: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[..11].copy_from_slice(name);
    e[11] = attr;
    e[20..22].copy_from_slice(&((c >> 16) as u16).to_le_bytes());
    e[26..28].copy_from_slice(&(c as u16).to_le_bytes());
    e[28..32].copy_from_slice(&size.to_le_bytes());
    e
}
fn put_at(d: &mut MemDev, sec0: u64, slot: u32, e: &[u8; 32]) {
    let off = u64::from(slot) * 32;
    let b = d.blocks.entry(sec0 + off / 512).or_insert_with(|| Box::new([0u8; 512]));
    let i = (off % 512) as usize;
    b[i..i + 32].copy_from_slice(e);
}
fn dots(d: &mut MemDev, g: &Geometry, c: u32, up: u32) {
    put_at(d, csec(g, c), 0, &ent(b".          ", ATTR_DIRECTORY, c, 0));
    put_at(d, csec(g, c), 1, &ent(b"..         ", ATTR_DIRECTORY, up, 0));
}

/// A volume of `clusters` clusters or a few more, and in its root `F.BIN`: `n` clusters, no two of them neighbours.
fn scattered(blocks: u64, n: u32) -> (MemDev, Geometry) {
    let mut d = volume(FatType::Fat32, blocks, Some(1));
    let g = geo(&d);
    let first = g.root_cluster + 1;
    assert!(first + 2 * n < g.clusters);
    fat_many(&mut d, &g, (0..n).map(|i| (first + 2 * i, if i + 1 < n { first + 2 * i + 2 } else { EOC })));
    put_at(&mut d, csec(&g, g.root_cluster), 0, &ent(b"F       BIN", 0x20, first, n * 512));
    d.blocks.insert(csec(&g, first + 2 * (n - 1)), Box::new([7; 512]));
    (d, g)
}

/// Before: the list of a chain's pieces was one piece of memory, and asking for it could not be refused: the kernel stops.
#[test]
fn a_scattered_file_asks_for_no_large_piece() {
    let n = 200_000u32;
    let (d, _) = scattered(500_000, n);
    small(|| {
        let mut fs = Fs::mount(d, Options::default()).unwrap();
        assert!(!fs.is_read_only());
        let r = fs.root();
        let mut f = fs.lookup(&r, "F.BIN").unwrap();
        let mut b = [0; 600];
        assert_eq!(fs.read(&f, u64::from(n) * 512 - 512, &mut b), Ok(512));
        assert!(b[..512].iter().all(|&x| x == 7));
        // Longer, shorter at a piece's edge and beside it, longer again, gone.
        assert_eq!(fs.write(&mut f, u64::from(n) * 512, &[9; 1500], T0), Ok(1500));
        for k in [150_001u32, 150_000, 1025, 1024, 1023, 1] {
            fs.truncate(&mut f, u64::from(k) * 512, T0).unwrap();
            assert_eq!(fs.read(&f, u64::from(k - 1) * 512, &mut b), Ok(512), "{k}");
        }
        assert_eq!(fs.write(&mut f, 512, &[5; 5000], T0), Ok(5000));
        clean(&mut fs);
        fs.unlink(&r, "F.BIN").unwrap();
        clean(&mut fs);
    });
}

/// Every directory with nothing in it but freed names, as long as a directory may be: the mount counted what it held only
/// where it met a name.
struct Freed(MemDev, std::ops::Range<u64>, u64);
impl BlockDevice for Freed {
    fn blocks(&self) -> u64 {
        self.0.count
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        self.2 += buf.len() as u64;
        self.0.read(lba, buf)?;
        for (i, b) in buf.chunks_mut(512).enumerate() {
            if self.1.contains(&(lba + i as u64)) && !self.0.blocks.contains_key(&(lba + i as u64)) {
                b.fill(0xE5);
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        self.0.write(lba, buf)
    }
}
fn freed(dirs: u32) -> Freed {
    let len = 4096u32;
    let mut d = volume(FatType::Fat32, 1_000_000, Some(1));
    let g = geo(&d);
    let (root, base) = (g.root_cluster, g.root_cluster + 32);
    fat_many(&mut d, &g, (0..32).map(|k| (root + k, if k < 31 { root + k + 1 } else { EOC })));
    fat_many(&mut d, &g, (0..dirs * len).map(|k| (base + k, if k % len < len - 1 { base + k + 1 } else { EOC })));
    for i in 0..dirs {
        let c = base + i * len;
        put_at(&mut d, csec(&g, root), i, &ent(format!("D{i:07}   ").as_bytes().try_into().unwrap(), ATTR_DIRECTORY, c, 0));
        dots(&mut d, &g, c, 0);
        // The rest of the first sector freed too, not ended.
        for s in 2..16 {
            put_at(&mut d, csec(&g, c), s, &[0xE5; 32]);
        }
    }
    Freed(d, csec(&g, base)..csec(&g, base + dirs * len), 0)
}

#[test]
fn directories_without_a_name_count_too() {
    let d = freed(100);
    let budget = 8 << 20;
    let (fs, most, _) = memory(|| Fs::mount(d, Options { memory_budget: budget, ..Options::default() }).unwrap());
    eprintln!("100 directories of 4,096 clusters of freed names: {most} bytes at most, budget {budget}");
    assert!(fs.is_read_only());
    assert!(most < budget + (3 << 20), "{most}");
}

/// The budget is what the memory really takes: here near it, and read-write.
#[test]
fn the_budget_is_kept_by_the_bytes_taken() {
    let d = freed(20); // 81,920 seals
    let budget = 11 << 20;
    let (fs, most, _) = memory(|| Fs::mount(d, Options { memory_budget: budget, ..Options::default() }).unwrap());
    let (_, seals) = fs.test_only_seals();
    eprintln!("{seals} seals: {most} bytes at most, budget {budget}, read-only {}", fs.is_read_only());
    assert!(!fs.is_read_only() && most < budget, "{most}");
}

/// Sixteen directories of as many names as one may have: their indexes took more than the whole budget.
#[test]
fn the_names_of_directories_have_an_end() {
    let (n, len) = (18u32, 4096u32);
    let mut d = volume(FatType::Fat32, 200_000, Some(1));
    let g = geo(&d);
    let (root, base) = (g.root_cluster, g.root_cluster + 1);
    fat_many(&mut d, &g, (0..n * len).map(|k| (base + k, if k % len < len - 1 { base + k + 1 } else { EOC })));
    fat_many(&mut d, &g, [(root, base + n * len), (base + n * len, EOC)].into_iter());
    for i in 0..n {
        let c = base + i * len;
        let to = if i < 16 { (root, i) } else { (base + n * len, i - 16) };
        put_at(&mut d, csec(&g, to.0), to.1, &ent(format!("D{i:07}   ").as_bytes().try_into().unwrap(), ATTR_DIRECTORY, c, 0));
        dots(&mut d, &g, c, 0);
        for s in 2..65536u32 {
            put_at(&mut d, csec(&g, c), s, &ent(format!("F{s:07}TXT").as_bytes().try_into().unwrap(), 0x20, 0, 0));
        }
    }
    let mut fs = mount(d);
    let r = fs.root();
    let (_, most, held) = memory(|| {
        for i in 0..n {
            let e = fs.lookup(&r, &format!("D{i:07}")).unwrap();
            assert!(fs.lookup(&e, "f0065535.txt").is_ok());
        }
    });
    eprintln!("{n} directories of 65,534 names looked into: {held} bytes kept, {most} at most");
    assert!(held < DIR_CACHE_BYTES + (1 << 20), "{held}");
    // Names made and removed after are counted with them.
    let e = fs.lookup(&r, "D0000003").unwrap();
    fs.unlink(&e, "F0000009.TXT").unwrap();
    fs.create(&e, "f0000009.txt", T0).unwrap();
    assert!(fs.lookup(&e, "F0000009.TXT").is_ok());
}

/// `a/b` whose `..` says the root: before, `a` could be moved into it, and both were gone from the disk's tree.
#[test]
fn a_dot_dot_that_lies_makes_it_read_only() {
    let mut fs = mount(volume(FatType::Fat32, 70_000, Some(1)));
    let r = fs.root();
    let a = fs.mkdir(&r, "A", T0).unwrap();
    let b = fs.mkdir(&a, "B", T0).unwrap();
    let g = fs.geometry().clone();
    let d = fs.unmount().unwrap();
    let (ac, bc) = (a.cluster, b.cluster);
    let up = |at: u32, slot: u32, name: &[u8; 11], c: u32| {
        let mut d = d.clone();
        put_at(&mut d, csec(&g, at), slot, &ent(name, ATTR_DIRECTORY, c, 0));
        d
    };
    let (dot, dotdot) = (b".          ", b"..         ");
    for (what, d, ok) in [
        ("as made", d.clone(), true),
        ("the root by its cluster", up(ac, 1, dotdot, g.root_cluster), true),
        ("b's .. the root", up(bc, 1, dotdot, 0), false),
        ("b's .. itself", up(bc, 1, dotdot, bc), false),
        ("a's .. b", up(ac, 1, dotdot, bc), false),
        ("a's .. past the volume", up(ac, 1, dotdot, u32::MAX), false),
        ("b's . another", up(bc, 0, dot, ac), false),
        ("b without ..", up(bc, 1, b"X          ", 0), false),
    ] {
        let mut fs = mount(d);
        let r = fs.root();
        assert_eq!(fs.is_read_only(), !ok, "{what}");
        let a = fs.lookup(&r, "A").unwrap();
        let b = fs.lookup(&a, "B").unwrap();
        assert_eq!(fs.rename(&r, "A", &b, "A").map(|_| ()), Err(if ok { Error::Invalid } else { Error::ReadOnly }), "{what}");
        assert!(fs.lookup(&r, "A").is_ok(), "{what}");
    }
}

/// Fails every read and write after so many more, while told to.
struct Shaky(MemDev, Rc<Cell<Option<u64>>>);
impl Shaky {
    fn tick(&self) -> std::result::Result<(), IoError> {
        match self.1.get() {
            Some(0) => Err(IoError),
            n => Ok(self.1.set(n.map(|n| n - 1))),
        }
    }
}
impl BlockDevice for Shaky {
    fn blocks(&self) -> u64 {
        self.0.count
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        self.tick()?;
        self.0.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        self.tick()?;
        self.0.write(lba, buf)
    }
}

/// One read or write in the middle of a change fails, and the disk works again after: no cluster has two names, none that
/// has a name is given to another.
#[test]
fn an_error_halfway_gives_no_cluster_two_owners() {
    // Clusters of 64 KiB: eight in the cache of directories. `T` two slots short of its cluster's end, `S0`... to fill it.
    let mut fs = mount(volume(FatType::Fat32, 65_600 * 128, Some(128)));
    let r = fs.root();
    let t = fs.mkdir(&r, "T", T0).unwrap();
    for i in 0..2044 {
        fs.create(&t, &format!("E{i}"), T0).unwrap();
    }
    for i in 0..9 {
        let s = fs.mkdir(&r, &format!("S{i}"), T0).unwrap();
        let mut f = fs.create(&s, "f", T0).unwrap();
        fs.write(&mut f, 0, &[i as u8 + 1; 3000], T0).unwrap();
    }
    let d = fs.unmount().unwrap();
    let long = "a name long enough to lie over the end of a cluster.text";
    let (mut failed, mut ended, mut both) = (0, 0, 0);
    // How many directories are looked into first: with these the cache is emptied in the middle of the change.
    for (op, warm) in [(0, 7), (1, 5), (2, 6)] {
        for after in 0.. {
            let left = Rc::new(Cell::new(None));
            let mut fs = Fs::mount(Shaky(d.clone(), left.clone()), Options::default()).unwrap();
            let r = fs.root();
            let t = fs.lookup(&r, "T").unwrap();
            fs.lookup(&t, "E5").unwrap();
            for i in 0..warm {
                let s = fs.lookup(&r, &format!("S{i}")).unwrap();
                fs.lookup(&s, "f").unwrap();
            }
            let s = fs.lookup(&r, "S8").unwrap();
            left.set(Some(after));
            let done = match op {
                0 => fs.mkdir(&t, long, T0).map(|_| ()),
                1 => fs.rename(&s, "f", &t, long).map(|_| ()),
                _ => fs.rename(&s, "f", &t, "E7").map(|_| ()),
            };
            left.set(None);
            if done.is_ok() {
                break;
            }
            failed += 1;
            ended += u32::from(fs.is_read_only());
            both += u32::from(fs.lookup(&s, "f").is_ok() && fs.lookup(&t, long).is_ok());
            // Whoever meets the names still there goes on: each removed, new files written.
            let _ = fs.unlink(&s, "f");
            let _ = fs.rmdir(&t, long);
            let _ = fs.create(&r, "NEW", T0).and_then(|mut f| fs.write(&mut f, 0, &[0xAA; 200_000], T0));
            let mut fs = Fs::mount(fs.unmount().unwrap().0, Options { read_only: true, ..Options::default() }).unwrap();
            let bad: Vec<_> = fs.check().unwrap().errors.into_iter().filter(|e| e.contains("another chain") || e.contains("free cluster")).collect();
            assert!(bad.is_empty(), "change {op}, warm {warm}, after {after}: {bad:?}");
        }
    }
    eprintln!("{failed} changes stopped by an error, {ended} of them halfway, {both} with both names there");
    assert!(both > 0 && ended < failed);
}

/// The device's zeroed blocks, counted.
struct Zeroed(MemDev, u64);
impl BlockDevice for Zeroed {
    fn blocks(&self) -> u64 {
        self.0.count
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        self.0.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        self.0.write(lba, buf)
    }
    fn write_zeros(&mut self, lba: u64, n: u64) -> std::result::Result<(), IoError> {
        self.1 += n;
        self.0.write_zeros(lba, n)
    }
}

/// Before: all that was free was zeroed first (4 GiB on a stick), and then given back.
#[test]
fn a_size_the_disk_has_no_room_for_is_refused_at_once() {
    let mut fs = Fs::mount(Zeroed(volume(FatType::Fat32, 70_000, Some(1)), 0), Options::default()).unwrap();
    let r = fs.root();
    let mut f = fs.create(&r, "F", T0).unwrap();
    fs.write(&mut f, 0, b"x", T0).unwrap();
    let free = fs.free_clusters().unwrap();
    assert_eq!(fs.truncate(&mut f, u64::from(free + 1) * 512 + 1, T0), Err(Error::NoSpace));
    assert_eq!((f.size, fs.free_clusters().unwrap()), (1, free));
    fs.truncate(&mut f, u64::from(free + 1) * 512, T0).unwrap();
    assert_eq!(fs.free_clusters().unwrap(), 0);
    fs.truncate(&mut f, 1, T0).unwrap();
    let d = fs.unmount().unwrap();
    assert!(d.1 <= u64::from(free) + 1, "{} blocks zeroed", d.1);
}

/// The disk fails for good while a file without clusters grows, and fails again where the way back reads the FAT: the open
/// file, which has no name any more, must not go on naming what was given back.
#[test]
fn a_way_back_that_fails_leaves_no_clusters_to_two_files() {
    /// Reads of FAT sectors from `.1` on fail, and once one did, those from `.2` on.
    struct Torn(MemDev, Rc<Cell<u64>>, u64);
    impl BlockDevice for Torn {
        fn blocks(&self) -> u64 {
            self.0.count
        }
        fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
            if lba >= self.1.get() {
                self.1.set(self.2);
                return Err(IoError);
            }
            self.0.read(lba, buf)
        }
        fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
            self.0.write(lba, buf)
        }
    }
    // 170,000 clusters of one sector: 1,330 sectors of FAT, and 1,024 in the cache of it.
    let d = volume(FatType::Fat32, 173_000, Some(1));
    let fat = u64::from(geo(&d).reserved_sectors);
    let from = Rc::new(Cell::new(u64::MAX));
    let mut fs = Fs::mount(Torn(d, from.clone(), fat + 3), Options::default()).unwrap();
    let r = fs.root();
    fs.create(&r, "OPEN", T0).unwrap();
    let mut open = fs.unlink_open(&r, "OPEN").unwrap();
    let free = fs.free_clusters().unwrap();
    from.set(fat + 1150);
    assert_eq!(fs.write(&mut open, 0, &vec![1; 80 << 20], T0), Err(Error::Io));
    from.set(u64::MAX);
    // Neither the way out nor the way back came to its end: most of what was taken is lost.
    let lost = free - fs.free_clusters().unwrap();
    assert!((100_000..149_000).contains(&lost), "{lost}");
    assert!(!fs.is_read_only());
    let mut other = fs.create(&r, "OTHER", T0).unwrap();
    let n = fs.write(&mut other, 0, &vec![2; 16 << 20], T0).unwrap();
    fs.free_nameless(open).unwrap();
    let mut third = fs.create(&r, "THIRD", T0).unwrap();
    let _ = fs.write(&mut third, 0, &[3; 100_000], T0);
    assert!(fs.read_all(&other, n).unwrap().iter().all(|&b| b == 2), "another file's bytes are in it");
    let bad: Vec<_> = fs.check().unwrap().errors.into_iter().filter(|e| e.contains("another chain") || e.contains("free cluster")).collect();
    assert!(bad.is_empty(), "{bad:?}");
}

/// One read or write that fails while a file is written, grown or cut: the file is read and written after it, its size and
/// its clusters agree, and the rest of the volume is written on.
#[test]
fn one_bad_sector_does_not_stop_the_volume() {
    let d = {
        let mut fs = mount(volume(FatType::Fat32, 70_000, Some(1)));
        let r = fs.root();
        for (name, n) in [("NONE", 0), ("SOME", 1300)] {
            let mut f = fs.create(&r, name, T0).unwrap();
            fs.write(&mut f, 0, &vec![7; n], T0).unwrap();
        }
        fs.unmount().unwrap()
    };
    let mut failed = 0;
    for name in ["NONE", "SOME"] {
        for op in 0..5 {
            for after in 0.. {
                let left = Rc::new(Cell::new(None));
                let mut fs = Fs::mount(Shaky(d.clone(), left.clone()), Options::default()).unwrap();
                let r = fs.root();
                let mut f = fs.lookup(&r, name).unwrap();
                let was = f.clone();
                left.set(Some(after));
                let done = match op {
                    0 => fs.write(&mut f, 0, &[8; 5000], T0).map(|_| ()),
                    1 => fs.write(&mut f, 3000, &[8; 5000], T0).map(|_| ()),
                    2 => fs.truncate(&mut f, 9000, T0),
                    3 => fs.truncate(&mut f, 600, T0),
                    _ => fs.truncate(&mut f, 0, T0),
                };
                left.set(None);
                if done.is_ok() {
                    break;
                }
                failed += 1;
                let what = format!("{name}, change {op}, after {after}");
                if op == 0 {
                    assert_eq!((f.size, f.cluster), (was.size, was.cluster), "{what}");
                }
                assert_eq!(fs.read_all(&f, 1 << 20).map(|v| v.len()), Ok(f.size as usize), "{what}");
                let again = fs.lookup(&r, name).unwrap();
                assert_eq!((again.size, again.cluster), (f.size, f.cluster), "{what}");
                fs.write(&mut f, 100, &[9; 4000], T0).unwrap_or_else(|e| panic!("{what}: {e:?}"));
                fs.create(&r, "NEW", T0).unwrap();
                assert!(!fs.is_read_only(), "{what}");
                let c = Fs::mount(fs.unmount().unwrap().0, Options::default()).unwrap().check().unwrap();
                assert!(c.errors.is_empty(), "{what}: {:?}", c.errors);
            }
        }
    }
    assert!(failed > 20, "{failed}");
}
