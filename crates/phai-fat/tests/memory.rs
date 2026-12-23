//! `Options::memory` is all a mount holds, whatever the disk is and whatever is done on it.
use crate::common::*;
use phai_fat::mkfs::{MkfsOptions, mkfs};
use phai_fat::*;
use std::alloc::Layout;
use std::cell::Cell;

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
/// A volume that takes no memory of the mount's.
struct Disk<'a>(&'a mut MemDev);
fn apart<R>(f: impl FnOnce() -> R) -> R {
    let was = DISK.replace(true);
    let r = f();
    DISK.set(was);
    r
}
impl BlockDevice for Disk<'_> {
    fn blocks(&self) -> u64 {
        self.0.blocks()
    }
    fn read(&mut self, lba: u64, b: &mut [u8]) -> std::result::Result<(), IoError> {
        apart(|| self.0.read(lba, b))
    }
    fn write(&mut self, lba: u64, b: &[u8]) -> std::result::Result<(), IoError> {
        apart(|| self.0.write(lba, b))
    }
    fn write_zeros(&mut self, lba: u64, n: u64) -> std::result::Result<(), IoError> {
        apart(|| self.0.write_zeros(lba, n))
    }
}

fn with(memory: usize) -> Options {
    Options { memory, ..Options::default() }
}
fn name(k: usize) -> String {
    format!("{k:05}{}", "ก".repeat(240))
}
const DIRS: usize = 3;
const NAMES: usize = 1000;
const PIECES: usize = 3000;

/// Directories of names as long as they come, and a file in thousands of pieces.
fn hostile(kind: FatType, blocks: u64, spc: u8) -> MemDev {
    let mut d = MemDev::new(blocks);
    mkfs(&mut d, &MkfsOptions { fat_type: Some(kind), sectors_per_cluster: Some(spc), ..MkfsOptions::default() }).unwrap();
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let root = fs.root();
    let mut a = fs.create(&root, "pieces", T0).unwrap();
    let mut b = fs.create(&root, "others", T0).unwrap();
    let cb = fs.geometry().cluster_bytes() as u64;
    for k in 0..PIECES as u64 {
        for f in [&mut a, &mut b] {
            fs.write(f, k * cb, &[k as u8], T0).unwrap();
        }
    }
    for k in 0..DIRS {
        let dir = fs.mkdir(&root, &format!("d{k}"), T0).unwrap();
        for n in 0..NAMES {
            fs.create(&dir, &name(n), T0).unwrap();
        }
    }
    fs.unmount().unwrap()
}

#[test]
fn everything_on_a_hostile_volume_is_within_the_memory() {
    for (kind, blocks, spc) in [(FatType::Fat16, 500_000, 16), (FatType::Fat32, 1_000_000, 8), (FatType::Fat32, 9_000_000, 128)] {
        let d = hostile(kind, blocks, spc);
        for memory in [MEMORY_LEAST, 3 << 20] {
            let mut d = d.clone();
            let start = HELD.get();
            let mut most = 0;
            PEAK.set(start);
            let mut step = |what: &str| {
                let m = (PEAK.get() - start) as usize;
                PEAK.set(HELD.get());
                apart(|| println!("{kind:?} {spc}, {memory}: {what}: {m}"));
                most = most.max(m);
            };
            let mut fs = Fs::mount(Disk(&mut d), with(memory)).unwrap();
            assert_eq!(fs.read_only_reason(), None);
            step("mount");
            let root = fs.root();
            for k in 0..DIRS {
                let dir = fs.lookup(&root, &format!("d{k}")).unwrap();
                let (mut pos, mut n) = (0, 0);
                while let Some((_, next)) = fs.read_dir(&dir, pos).unwrap() {
                    (pos, n) = (next, n + 1);
                }
                assert_eq!(n, NAMES);
                for n in (0..NAMES).step_by(191) {
                    assert_eq!(fs.lookup(&dir, &name(n)).unwrap().name, name(n));
                }
                assert!(matches!(fs.lookup(&dir, "none"), Err(Error::NotFound)));
            }
            step("walk");
            let p = fs.lookup(&root, "pieces").unwrap();
            let cb = fs.geometry().cluster_bytes() as u64;
            let mut b = [0; 1];
            for k in (0..PIECES as u64).step_by(17) {
                fs.read(&p, k * cb, &mut b).unwrap();
                assert_eq!(b[0], k as u8);
            }
            step("file");
            let (d0, d1) = (fs.lookup(&root, "d0").unwrap(), fs.lookup(&root, "d1").unwrap());
            for n in 0..12 {
                let mut f = fs.create(&d0, &name(NAMES + n), T0).unwrap();
                fs.write(&mut f, 0, &[7; 30_000], T0).unwrap();
                fs.rename(&d0, &name(NAMES + n), &d1, &name(2 * NAMES + n)).unwrap();
                fs.unlink(&d0, &name(n)).unwrap();
                // In the slots just left.
                fs.create(&d0, &name(3 * NAMES + n), T0).unwrap();
                assert!(matches!(fs.create(&d0, &name(3 * NAMES + n), T0), Err(Error::Exists)));
            }
            step("change");
            fs.unlink(&root, "pieces").unwrap();
            let u = fs.unmount();
            assert!(u.is_ok());
            drop((u, root, p, d0, d1));
            step("unmount");
            assert!(most <= memory, "{most} of {memory}");
            assert_eq!(HELD.get(), start);
            let mut fs = Fs::mount(d, Options::default()).unwrap();
            let r = fs.check().unwrap();
            assert!(r.is_clean(), "{r:?}");
            // No two short names alike, whichever way they were chosen.
            for k in 0..2 {
                let dir = fs.lookup(&fs.root(), &format!("d{k}")).unwrap();
                let l = fs.list(&dir).unwrap();
                let short: std::collections::BTreeSet<_> = l.iter().map(|e| e.short_name.clone()).collect();
                assert_eq!((l.len(), short.len()), (NAMES + 12 * k, NAMES + 12 * k));
            }
        }
        assert!(matches!(Fs::mount(d, with(MEMORY_LEAST - 1)), Err(Error::NoMemory)));
    }
}
