//! Item 197 (review of item 196, probe p13): a cluster taken for a directory goes into the directories' cache
//! zeroed (and for mkdir with `.` and `..`) and sealed with that, never read back from the device first; a
//! device that ignores the zeroing is only ever compared, never trusted.
//! - c197_01: mkdir on a device that ignores zeroing and serves `.`, `..` and EVIL.TXT naming A's cluster: EVIL
//!   is never listed, nothing lands in A, A is never freed.
//! - c197_02: a directory grown by one cluster on such a device: the device's junk never shows, and the cluster
//!   is written back zeroed past the new entries.

use crate::common::*;
use phai_fat::*;

const EOC: u32 = 0x0FFF_FFFF;

fn csec(g: &Geometry, c: u32) -> u64 {
    u64::from(g.first_data_sector) + u64::from(c - 2) * u64::from(g.sectors_per_cluster)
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

fn fat_of(d: &MemDev, g: &Geometry, c: u32) -> u32 {
    let o = u64::from(g.reserved_sectors) * 512 + u64::from(c) * 4;
    u32::from_le_bytes([d.byte(o), d.byte(o + 1), d.byte(o + 2), d.byte(o + 3)])
}

/// A device that ignores every zeroing.
struct NoZeros(MemDev);
impl BlockDevice for NoZeros {
    fn blocks(&self) -> u64 {
        self.0.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        self.0.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        self.0.write(lba, buf)
    }
    fn write_zeros(&mut self, _lba: u64, _n: u64) -> std::result::Result<(), IoError> {
        Ok(())
    }
}

/// A FAT32 volume with A (cluster 100, "AAAA"), mounted once honestly to learn which cluster `op` takes; that
/// cluster then holds `.`, `..` and EVIL.TXT naming A.
fn with_junk(op: impl Fn(&mut Fs<MemDev>) -> u32) -> (MemDev, Geometry, u32) {
    let mut d = volume(FatType::Fat32, 70_000, Some(1));
    let g = Fs::mount(d.clone(), Options { read_only: true, ..Options::default() }).unwrap().geometry().clone();
    let fat = u64::from(g.reserved_sectors) * 512 + 400;
    for copy in 0..u64::from(g.fats) {
        for (i, b) in EOC.to_le_bytes().iter().enumerate() {
            d.set_byte(fat + copy * u64::from(g.fat_sectors) * 512 + i as u64, *b);
        }
    }
    d.blocks.insert(csec(&g, 100), Box::new([b'A'; 512]));
    put_at(&mut d, csec(&g, g.root_cluster), 0, &ent(b"A       TXT", 0x20, 100, 512));
    let c = op(&mut Fs::mount(d.clone(), Options::default()).unwrap());
    let s = csec(&g, c);
    put_at(&mut d, s, 0, &ent(b".          ", ATTR_DIRECTORY, c, 0));
    put_at(&mut d, s, 1, &ent(b"..         ", ATTR_DIRECTORY, 0, 0));
    for k in 2..16 {
        put_at(&mut d, s, k, &ent(b"EVIL    TXT", 0x20, 100, 512));
    }
    (d, g, c)
}

fn a_intact(d: &MemDev, g: &Geometry) {
    assert_eq!(d.blocks.get(&csec(g, 100)).map(|b| b[0]), Some(b'A'), "A's data was written");
    assert_eq!(fat_of(d, g, 100), EOC, "A was freed");
}

#[test]
fn c197_01_mkdir_never_trusts_the_devices_copy() {
    let (d, g, c) = with_junk(|fs| {
        let r = fs.root();
        fs.mkdir(&r, "D", T0).unwrap().cluster
    });
    let mut fs = Fs::mount(NoZeros(d), Options::default()).unwrap();
    let r = fs.root();
    let dd = fs.mkdir(&r, "D", T0).unwrap();
    assert_eq!(dd.cluster, c);
    let names: Vec<String> = fs.list(&dd).unwrap().into_iter().map(|e| e.name).collect();
    assert!(names.iter().all(|n| n != "EVIL.TXT"), "{names:?}");
    if let Ok(mut e) = fs.open("D/EVIL.TXT") {
        let _ = fs.write(&mut e, 0, &[b'X'; 512], T0);
    }
    let _ = fs.unlink(&dd, "EVIL.TXT");
    let _ = fs.sync();
    let d = fs.unmount().unwrap().0;
    a_intact(&d, &g);
}

/// SUB: one 512-byte cluster, full (`.`, `..` and 14 files): the next create grows it.
fn fill<D: BlockDevice>(fs: &mut Fs<D>) -> Entry {
    let r = fs.root();
    let sub = fs.mkdir(&r, "SUB", T0).unwrap();
    for i in 0..14 {
        fs.create(&sub, &format!("F{i}.TXT"), T0).unwrap();
    }
    sub
}

#[test]
fn c197_02_a_grown_directory_never_trusts_the_devices_copy() {
    let (d, g, c) = with_junk(|fs| {
        let sub = fill(fs);
        fs.create(&sub, "NEXT.TXT", T0).unwrap();
        fs.list(&sub).unwrap();
        // The cluster SUB grew into: the one after SUB's own.
        sub.cluster + 1
    });
    let mut fs = Fs::mount(NoZeros(d), Options::default()).unwrap();
    let sub = fill(&mut fs);
    fs.create(&sub, "NEXT.TXT", T0).unwrap();
    let names: Vec<String> = fs.list(&sub).unwrap().into_iter().map(|e| e.name).collect();
    assert!(names.iter().all(|n| n != "EVIL.TXT"), "{names:?}");
    assert!(names.iter().any(|n| n == "NEXT.TXT"));
    fs.sync().unwrap();
    let d = fs.unmount().unwrap().0;
    a_intact(&d, &g);
    // NEXT.TXT in slot 0 of the new cluster, the end mark in slot 1, zeros after: never the device's junk.
    let b = d.blocks.get(&csec(&g, c)).map(|b| **b).unwrap_or([0; 512]);
    assert_eq!(&b[..4], b"NEXT");
    assert!(b[32..].iter().all(|&x| x == 0), "the device's junk was kept past the end mark");
}

/// D is a directory the mount saw; it is removed, and its cluster (the only free one) is taken by a file whose
/// bytes look like entries naming A. Through a stale handle of D they are never listed or followed: the freed
/// cluster is no longer a directory's.
#[test]
fn c197_03_a_freed_directory_cluster_is_no_longer_a_directorys() {
    let (d, g, _) = with_junk(|fs| {
        let r = fs.root();
        fs.mkdir(&r, "D", T0).unwrap().cluster
    });
    let d = {
        let mut fs = Fs::mount(d, Options::default()).unwrap();
        let r = fs.root();
        fs.mkdir(&r, "D", T0).unwrap();
        fs.unmount().unwrap()
    };
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let r = fs.root();
    let stale = fs.lookup(&r, "D").unwrap();
    let free = fs.free_clusters().unwrap();
    let mut fill = fs.create(&r, "FILL.BIN", T0).unwrap();
    fs.truncate(&mut fill, u64::from(free) * 512, T0).unwrap();
    fs.rmdir(&r, "D").unwrap();
    let mut f = fs.create(&r, "F.BIN", T0).unwrap();
    let mut data = [0u8; 512];
    for k in 0..16 {
        data[k * 32..k * 32 + 32].copy_from_slice(&ent(b"EVIL    TXT", 0x20, 100, 512));
    }
    fs.write(&mut f, 0, &data, T0).unwrap();
    assert_eq!(f.cluster, stale.cluster);
    if let Ok(v) = fs.list(&stale) {
        assert!(v.iter().all(|e| e.name != "EVIL.TXT"), "the file's bytes were listed as D's entries");
    }
    let _ = fs.unlink(&stale, "EVIL.TXT");
    let _ = fs.sync();
    let d = fs.unmount().unwrap();
    a_intact(&d, &g);
}
