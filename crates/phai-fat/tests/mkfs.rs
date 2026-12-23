//! What `mkfs` makes at any size and of any options, what a power cut in it leaves, and what a mount makes of FAT[1]'s two marks.
use crate::common::{MemDev, T0};
use phai_fat::mkfs::{MkfsOptions, mkfs};
use phai_fat::*;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

fn clean(fs: &mut Fs<Log>) {
    let r = fs.check().unwrap();
    assert!(r.is_clean(), "{r:?}");
}

/// A device that keeps every write and every flush.
#[derive(Clone)]
struct Log {
    d: Vec<u8>,
    log: Vec<Option<(u64, Vec<u8>)>>,
    lost: Rc<Cell<bool>>,
}
impl Log {
    fn new(blocks: u64) -> Log {
        Log { d: vec![0; blocks as usize * 512], log: Vec::new(), lost: Rc::default() }
    }
}
impl BlockDevice for Log {
    fn blocks(&self) -> u64 {
        self.d.len() as u64 / 512
    }
    fn read(&mut self, lba: u64, b: &mut [u8]) -> std::result::Result<(), IoError> {
        let at = lba as usize * 512;
        b.copy_from_slice(self.d.get(at..at + b.len()).ok_or(IoError)?);
        Ok(())
    }
    fn write(&mut self, lba: u64, b: &[u8]) -> std::result::Result<(), IoError> {
        let at = lba as usize * 512;
        self.d.get_mut(at..at + b.len()).ok_or(IoError)?.copy_from_slice(b);
        self.log.push(Some((lba, b.to_vec())));
        Ok(())
    }
    fn flush(&mut self) -> std::result::Result<(), IoError> {
        self.log.push(None);
        Ok(())
    }
    fn write_failed(&self) -> bool {
        self.lost.get()
    }
}

const KINDS: [FatType; 3] = [FatType::Fat12, FatType::Fat16, FatType::Fat32];

#[test]
fn a_size_gives_a_whole_volume_or_nothing_is_written() {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    let (mut made, mut refused) = (0, 0);
    for k in 0..600u64 {
        let blocks = if k < 40 { k } else { next([600, 40_000, 300_000][k as usize % 3]) };
        let o = MkfsOptions {
            fat_type: [None, Some(KINDS[next(3) as usize])][next(4).min(1) as usize],
            bytes_per_sector: [512, 1024, 2048, 4096][next(4) as usize],
            sectors_per_cluster: [None, Some(next(256) as u8), Some(1 << next(8))][next(4).saturating_sub(1) as usize],
            fats: next(6) as u8,
            root_entries: [512, 1, 65535, next(65536) as u16][next(4) as usize],
            ..MkfsOptions::default()
        };
        let mut d = Log::new(blocks);
        match mkfs(&mut d, &o) {
            Ok(g) => {
                made += 1;
                assert_eq!(g.fat_type, o.fat_type.unwrap_or(FatType::Fat32));
                // No more FAT than the clusters need, but for what the computation of 3.5 rounds up.
                let need = match g.fat_type {
                    FatType::Fat12 => (g.clusters + 2) * 3 / 2 + 1,
                    FatType::Fat16 => (g.clusters + 2) * 2,
                    FatType::Fat32 => (g.clusters + 2) * 4,
                }
                .div_ceil(g.bytes_per_sector);
                assert!(g.fat_sectors >= need && g.fat_sectors <= need + 2 + need / 50, "{o:?}: {} for {need}", g.fat_sectors);
                assert_eq!(g.root_entries * 32 % g.bytes_per_sector, 0);
                let mut fs = Fs::mount(d, Options::default()).unwrap_or_else(|e| panic!("{blocks} {o:?}: {e:?}"));
                assert_eq!(fs.read_only_reason(), None);
                clean(&mut fs);
                let root = fs.root();
                fs.create(&root, "ไผ่.txt", T0).unwrap();
                clean(&mut fs);
            }
            Err(_) => {
                refused += 1;
                assert!(d.log.is_empty(), "{blocks} {o:?}: written, then refused");
            }
        }
    }
    println!("{made} made, {refused} refused");
    assert!(made > 60 && refused > 60);
}

/// 3 TiB, of which nothing is kept.
struct Vast(u64);
impl BlockDevice for Vast {
    fn blocks(&self) -> u64 {
        6 << 30
    }
    fn read(&mut self, _: u64, _: &mut [u8]) -> std::result::Result<(), IoError> {
        Err(IoError)
    }
    fn write(&mut self, _: u64, _: &[u8]) -> std::result::Result<(), IoError> {
        self.0 += 1;
        Ok(())
    }
    fn write_zeros(&mut self, _: u64, _: u64) -> std::result::Result<(), IoError> {
        self.0 += 1;
        Ok(())
    }
}

#[test]
fn a_vast_disk_is_made_as_far_as_fat_counts_or_not_at_all() {
    let g = mkfs(&mut Vast(0), &MkfsOptions::default()).unwrap();
    assert_eq!((g.total_sectors, g.sectors_per_cluster), (u32::MAX, 64));
    let mut d = Vast(0);
    assert!(mkfs(&mut d, &MkfsOptions { sectors_per_cluster: Some(1), ..MkfsOptions::default() }).is_err());
    assert_eq!(d.0, 0, "more clusters than FAT32 numbers: known before the first write");
}

#[test]
fn a_power_cut_in_mkfs_leaves_the_old_volume_none_or_the_new() {
    let mut x = 88172645463325252u64;
    for (kind, blocks) in [(FatType::Fat12, 4000), (FatType::Fat16, 20_000), (FatType::Fat32, 67_000)] {
        let o = |volume_id| MkfsOptions { fat_type: Some(kind), label: "PHAI", volume_id, ..MkfsOptions::default() };
        let mut d = Log::new(blocks);
        mkfs(&mut d, &o(1)).unwrap();
        let mut fs = Fs::mount(d, Options::default()).unwrap();
        let root = fs.root();
        fs.create(&root, "old", T0).unwrap();
        let mut d = fs.unmount().unwrap();
        let (mut durable, mut open) = (d.d.clone(), Vec::<(u64, Vec<u8>)>::new());
        d.log.clear();
        mkfs(&mut d, &o(2)).unwrap();
        let mut seen = [0; 3];
        let last = d.log.len();
        for (n, e) in d.log.iter().enumerate() {
            // At the flushes, and at some writes between them.
            if e.is_none() || n % 40 == 0 || n + 12 > last {
                for part in 0..3 {
                    let mut v = Log { d: durable.clone(), log: Vec::new(), lost: Rc::default() };
                    for (lba, b) in &open {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        if part == 0 || x & 1 == 0 {
                            v.write(*lba, b).unwrap();
                        }
                    }
                    match Fs::mount(v, Options::default()) {
                        Err(_) => seen[0] += 1,
                        Ok(mut fs) => {
                            let names = fs.list(&fs.root()).unwrap().len();
                            assert_eq!(names, if fs.geometry().volume_id == 1 { 1 } else { 0 }, "{kind:?} cut {n}");
                            clean(&mut fs);
                            seen[fs.geometry().volume_id as usize] += 1;
                        }
                    }
                }
            }
            match e {
                Some(w) => open.push(w.clone()),
                None => {
                    for (lba, b) in open.drain(..) {
                        durable[lba as usize * 512..][..b.len()].copy_from_slice(&b);
                    }
                }
            }
        }
        println!("{kind:?}: none {}, old {}, new {}", seen[0], seen[1], seen[2]);
        assert!(seen.iter().all(|&n| n > 0));
    }
}

/// What is written: bytes, or so many blocks of zeros.
type Bytes = std::result::Result<Vec<u8>, u64>;

/// A large device that keeps its writes in order; zeros are one write.
struct Order {
    d: MemDev,
    log: Vec<Option<(u64, Bytes)>>,
}
impl BlockDevice for Order {
    fn blocks(&self) -> u64 {
        self.d.blocks()
    }
    fn read(&mut self, lba: u64, b: &mut [u8]) -> std::result::Result<(), IoError> {
        self.d.read(lba, b)
    }
    fn write(&mut self, lba: u64, b: &[u8]) -> std::result::Result<(), IoError> {
        self.log.push(Some((lba, Ok(b.to_vec()))));
        self.d.write(lba, b)
    }
    fn write_zeros(&mut self, lba: u64, n: u64) -> std::result::Result<(), IoError> {
        self.log.push(Some((lba, Err(n))));
        zero(&mut self.d, lba, n);
        Ok(())
    }
    fn flush(&mut self) -> std::result::Result<(), IoError> {
        self.log.push(None);
        Ok(())
    }
}
fn zero(d: &mut MemDev, lba: u64, n: u64) {
    let there: Vec<u64> = d.blocks.range(lba..lba + n).map(|(&k, _)| k).collect();
    for k in there {
        d.blocks.remove(&k);
    }
}

/// From every kind and size of sector to others: the second boot sector of the one before is never found with its FAT gone.
#[test]
fn a_cut_from_one_kind_to_another_leaves_no_old_one_in_parts() {
    let f32 = |bps| (FatType::Fat32, bps);
    let kinds = [(FatType::Fat16, 512), (FatType::Fat16, 4096), f32(512), f32(1024), f32(2048), f32(4096)];
    let o = |(k, bps), volume_id| MkfsOptions { fat_type: Some(k), bytes_per_sector: bps, volume_id, ..MkfsOptions::default() };
    let mut seen = [0; 3];
    for from in kinds {
        let mut d = MemDev::new(530_000);
        mkfs(&mut d, &o(from, 1)).unwrap();
        let mut fs = Fs::mount(d, Options::default()).unwrap();
        let root = fs.root();
        let mut f = fs.create(&root, "old", T0).unwrap();
        // Its FAT is not empty anywhere near its beginning.
        fs.write(&mut f, 0, &vec![0; 12 << 20], T0).unwrap();
        let old = fs.unmount().unwrap();
        for to in [kinds[0], kinds[2], kinds[5]] {
            let mut l = Order { d: old.clone(), log: Vec::new() };
            mkfs(&mut l, &o(to, 2)).unwrap();
            let mut durable = old.clone();
            let mut open: Vec<&(u64, Bytes)> = Vec::new();
            let put = |d: &mut MemDev, w: &(u64, Bytes), part: u64| match &w.1 {
                Ok(b) => d.write(w.0, b).unwrap(),
                Err(n) => zero(d, w.0, n.div_ceil(part)),
            };
            for (n, e) in l.log.iter().enumerate() {
                for skip in BTreeSet::from([0, open.len() / 2, open.len()]) {
                    // All, or all but one, of what was not flushed; of zeros a half, or all.
                    let mut v = durable.clone();
                    for (i, w) in open.iter().enumerate().filter(|(i, _)| i + 1 != skip) {
                        put(&mut v, w, 1 + (i + skip) as u64 % 2);
                    }
                    match Fs::mount(v, Options::default()) {
                        Err(_) => seen[0] += 1,
                        Ok(mut fs) => {
                            let id = fs.geometry().volume_id as usize;
                            let r = fs.check().unwrap();
                            assert!(r.is_clean(), "{from:?} to {to:?}, cut {n}, {skip}: volume {id}: {r:?}");
                            assert_eq!(fs.list(&fs.root()).unwrap().len(), 2 - id, "{from:?} to {to:?}, cut {n}, {skip}");
                            seen[id] += 1;
                        }
                    }
                }
                match e {
                    Some(w) => open.push(w),
                    None => open.drain(..).for_each(|w| put(&mut durable, w, 1)),
                }
            }
        }
    }
    println!("none {}, old {}, new {}", seen[0], seen[1], seen[2]);
    assert!(seen.iter().all(|&n| n > 30));
}

#[test]
fn a_disk_that_loses_writes_is_not_said_to_be_made() {
    let mut d = Log::new(20_000);
    d.lost.set(true);
    assert_eq!(mkfs(&mut d, &MkfsOptions { fat_type: Some(FatType::Fat16), ..MkfsOptions::default() }), Err(Error::Io));
}

#[test]
fn a_label_of_no_character_fat_has_is_no_label() {
    for label in ["ไผ่", " ", "***"] {
        let mut d = Log::new(20_000);
        let g = mkfs(&mut d, &MkfsOptions { fat_type: Some(FatType::Fat16), label, ..MkfsOptions::default() }).unwrap();
        assert_eq!(&g.label, b"NO NAME    ");
        assert_eq!(d.d[g.first_root_sector as usize * 512..][..32], [0; 32]);
    }
}

/// The jump at byte 0 leads to `int 18h`.
#[test]
fn a_machine_started_from_it_is_told_so() {
    for (kind, blocks) in [(FatType::Fat12, 4000), (FatType::Fat16, 20_000), (FatType::Fat32, 67_000)] {
        let mut d = Log::new(blocks);
        mkfs(&mut d, &MkfsOptions { fat_type: Some(kind), ..MkfsOptions::default() }).unwrap();
        let to = d.d[1] as usize + 2;
        assert_eq!(d.d[to..to + 2], [0xCD, 0x18], "{kind:?}");
    }
}

#[test]
fn the_backup_boot_sector_is_found_whatever_the_sectors() {
    for bps in [512, 1024, 2048, 4096] {
        let mut d = Log::new(600_000);
        mkfs(&mut d, &MkfsOptions { bytes_per_sector: bps, ..MkfsOptions::default() }).unwrap();
        d.d[..512].fill(0);
        let mut fs = Fs::mount(d, Options::default()).unwrap();
        assert!(fs.used_backup_boot());
        clean(&mut fs);
    }
}

/// Takes `mask` out of FAT[1] in both FATs.
fn mark(d: &mut Log, g: &Geometry, mask: u32) {
    let n = if g.fat_type == FatType::Fat16 { 2 } else { 4 };
    for f in 0..g.fats {
        let at = (g.reserved_sectors + f * g.fat_sectors) as usize * 512 + n;
        for (b, m) in d.d[at..at + n].iter_mut().zip(mask.to_le_bytes()) {
            *b &= !m;
        }
    }
}

#[test]
fn a_disk_error_only_reads_and_an_early_pull_writes_and_stays_marked() {
    for (kind, blocks, unclean, error) in [(FatType::Fat16, 20_000, 0x8000, 0x4000), (FatType::Fat32, 67_000, 0x0800_0000, 0x0400_0000)] {
        let mut d = Log::new(blocks);
        let g = mkfs(&mut d, &MkfsOptions { fat_type: Some(kind), ..MkfsOptions::default() }).unwrap();
        for mask in [error, error | unclean] {
            let mut m = d.clone();
            mark(&mut m, &g, mask);
            let before = m.d.clone();
            let mut fs = Fs::mount(m, Options::default()).unwrap();
            assert_eq!((fs.read_only_reason(), fs.had_disk_error(), fs.was_dirty()), (Some(DISK_ERROR), true, mask != error));
            let root = fs.root();
            assert!(matches!(fs.create(&root, "x", T0), Err(Error::ReadOnly)));
            assert!(fs.unmount().unwrap().d == before);
        }
        let mut m = d.clone();
        mark(&mut m, &g, unclean);
        for n in ["a", "b"] {
            let mut fs = Fs::mount(m, Options::default()).unwrap();
            assert_eq!((fs.read_only_reason(), fs.had_disk_error(), fs.was_dirty()), (None, false, true));
            let root = fs.root();
            fs.create(&root, n, T0).unwrap();
            m = fs.unmount().unwrap();
        }
        // Taken out as it should be it is clean; a disk that took a write and lost it leaves it marked.
        for lost in [false, true] {
            let d = Log { lost: Rc::default(), ..d.clone() };
            let mut fs = Fs::mount(d.clone(), Options::default()).unwrap();
            let root = fs.root();
            fs.create(&root, "x", T0).unwrap();
            d.lost.set(lost);
            let after = fs.unmount().unwrap();
            assert_eq!(Fs::mount(after, Options::default()).unwrap().was_dirty(), lost);
        }
    }
}
