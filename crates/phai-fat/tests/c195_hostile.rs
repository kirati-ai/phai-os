//! Item 195 (review of item 194): the mount reads and seals every cluster of every directory, entries at and
//! after the 0x00 end mark are free whatever they hold, and only a cluster taken after the mount is read for
//! the first time later.
//! - c195_01: the reviewer's p11, a spec-legal volume with stale entries after the end mark (in a later sector
//!   of a 4 KiB root, and in the second cluster of a two-cluster root): creating past them works, listing works.
//! - c195_02: a stale handle of a removed directory whose cluster now holds a file's bytes shaped as an entry
//!   naming A's cluster (0x10000: only the high half is non-zero): the volume turns read-only, A is never freed.
//! - c195_03: a directory cluster freed and taken again for a new directory: its old seal is dropped.
//! - c195_04: 200,000 nested directories: mount time and the memory its seals hold.
//! - c195_05: in such a cluster, entries after the end mark name nothing.

use std::time::Instant;

use crate::common::*;
use phai_fat::*;

const EOC: u32 = 0x0FFF_FFFF;

fn geo(d: &MemDev) -> Geometry {
    Fs::mount(d.clone(), Options { read_only: true, ..Options::default() }).unwrap().geometry().clone()
}

fn csec(g: &Geometry, c: u32) -> u64 {
    u64::from(g.first_data_sector) + u64::from(c - 2) * u64::from(g.sectors_per_cluster)
}

fn fat_put(d: &mut MemDev, g: &Geometry, c: u32, v: u32) {
    let off = u64::from(c) * 4;
    for copy in 0..u64::from(g.fats) {
        let lba = u64::from(g.reserved_sectors) + copy * u64::from(g.fat_sectors) + off / 512;
        let b = d.blocks.entry(lba).or_insert_with(|| Box::new([0u8; 512]));
        let i = (off % 512) as usize;
        b[i..i + 4].copy_from_slice(&v.to_le_bytes());
    }
}

fn fat_of(d: &MemDev, g: &Geometry, c: u32) -> u32 {
    let o = u64::from(g.reserved_sectors) * 512 + u64::from(c) * 4;
    u32::from_le_bytes([d.byte(o), d.byte(o + 1), d.byte(o + 2), d.byte(o + 3)])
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

/// Entry `slot` of the cluster starting at sector `sec0`.
fn put_at(d: &mut MemDev, sec0: u64, slot: u32, e: &[u8; 32]) {
    let off = u64::from(slot) * 32;
    let b = d.blocks.entry(sec0 + off / 512).or_insert_with(|| Box::new([0u8; 512]));
    let i = (off % 512) as usize;
    b[i..i + 32].copy_from_slice(e);
}

fn creates_past_stale(d: MemDev, n: usize) {
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let r = fs.root();
    for j in 0..n {
        fs.create(&r, &format!("F{j}.TXT"), T0).unwrap_or_else(|e| panic!("create {j}: {e:?}"));
    }
    let names = fs.list(&r).unwrap();
    assert_eq!(names.iter().filter(|e| e.name.starts_with('F')).count(), n);
    assert!(names.iter().all(|e| !e.name.starts_with("STALE")));
    let mut f = fs.create(&r, "LAST.TXT", T0).unwrap();
    fs.write(&mut f, 0, b"ok", T0).unwrap();
    let d = fs.unmount().unwrap();
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    clean(&mut fs);
}

#[test]
fn c195_01_stale_entries_after_the_end_mark_are_free() {
    // p11: a 4 KiB root; A in slot 0, the end mark in slot 1, stale entries naming clusters in sector 3.
    let mut d = volume(FatType::Fat32, 600_000, Some(8));
    let g = geo(&d);
    let root = csec(&g, g.root_cluster);
    fat_put(&mut d, &g, 100, EOC);
    put_at(&mut d, root, 0, &ent(b"A       TXT", 0x20, 100, 512));
    for k in 0..4 {
        put_at(&mut d, root, 48 + k, &ent(b"STALE   TXT", 0x20, 100 + k, 512));
    }
    creates_past_stale(d, 60);
    // A root of two 512-byte clusters: the end mark in the first, stale entries in the second from slot 0.
    let mut d = volume(FatType::Fat32, 70_000, Some(1));
    let g = geo(&d);
    let second = 3u32;
    fat_put(&mut d, &g, g.root_cluster, second);
    fat_put(&mut d, &g, second, EOC);
    fat_put(&mut d, &g, 100, EOC);
    put_at(&mut d, csec(&g, g.root_cluster), 0, &ent(b"A       TXT", 0x20, 100, 512));
    for k in 0..4 {
        put_at(&mut d, csec(&g, second), k, &ent(b"STALE   TXT", 0x20, 100 + k, 512));
    }
    creates_past_stale(d, 25);
}

/// A FAT32 volume with A at cluster 0x10000, a directory D made and written out, and every other cluster taken
/// by FILL: removing D leaves its cluster the only free one.
fn full_with_d() -> (Fs<MemDev>, Geometry, Entry, u32) {
    let mut d = volume(FatType::Fat32, 70_000, Some(1));
    let g = geo(&d);
    let a = 0x10000u32;
    assert!(a < g.clusters);
    fat_put(&mut d, &g, a, EOC);
    d.blocks.insert(csec(&g, a), Box::new([b'A'; 512]));
    put_at(&mut d, csec(&g, g.root_cluster), 0, &ent(b"A       TXT", 0x20, a, 512));
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let r = fs.root();
    let dd = fs.mkdir(&r, "D", T0).unwrap();
    fs.sync().unwrap();
    let free = fs.free_clusters().unwrap();
    let mut fill = fs.create(&r, "FILL.BIN", T0).unwrap();
    fs.truncate(&mut fill, u64::from(free) * 512, T0).unwrap();
    assert_eq!(fs.free_clusters().unwrap(), 0);
    let x = dd.cluster;
    fs.rmdir(&r, "D").unwrap();
    (fs, g, dd, x)
}

#[test]
fn c195_02_a_cluster_taken_since_the_mount_names_no_cluster() {
    let (mut fs, g, stale_d, x) = full_with_d();
    let r = fs.root();
    // A file takes D's old cluster; its bytes look like an entry naming A's cluster (0x10000: low half 0).
    let mut f = fs.create(&r, "F.BIN", T0).unwrap();
    let mut data = [0u8; 512];
    data[..32].copy_from_slice(&ent(b"EVIL    TXT", 0x20, 0x10000, 512));
    fs.write(&mut f, 0, &data, T0).unwrap();
    assert_eq!(f.cluster, x);
    // Through the stale handle, the file's bytes would be read as D's entries.
    let _ = fs.unlink(&stale_d, "EVIL.TXT");
    let _ = fs.sync();
    let d = fs.unmount().unwrap();
    assert_eq!(fat_of(&d, &g, 0x10000), EOC, "A was freed");
    assert_eq!(d.blocks.get(&csec(&g, 0x10000)).map(|b| b[0]), Some(b'A'));
}

#[test]
fn c195_03_a_directory_cluster_taken_again_drops_its_old_seal() {
    let (mut fs, _g, _stale, x) = full_with_d();
    let r = fs.root();
    let e = fs.mkdir(&r, "E", T0).unwrap_or_else(|e| panic!("mkdir E: {e:?}"));
    assert_eq!(e.cluster, x);
    fs.create(&e, "IN.TXT", T0).unwrap_or_else(|e| panic!("create in E: {e:?}"));
    assert_eq!(fs.list(&e).unwrap().len(), 1);
}

/// Counts the sectors read.
struct Counted(MemDev, std::rc::Rc<std::cell::Cell<u64>>);
impl BlockDevice for Counted {
    fn blocks(&self) -> u64 {
        self.0.count
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        self.1.set(self.1.get() + buf.len() as u64 / 512);
        self.0.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        self.0.write(lba, buf)
    }
}

#[test]
fn c195_04_200000_directories_sealed_at_mount() {
    let n = 200_000u32;
    let mut d = volume(FatType::Fat32, 600_000, Some(1));
    let g = geo(&d);
    let mut parent = g.root_cluster;
    for i in 0..n {
        let c = 3 + i;
        fat_put(&mut d, &g, c, EOC);
        put_at(&mut d, csec(&g, c), 0, &ent(b".          ", ATTR_DIRECTORY, c, 0));
        let up = if parent == g.root_cluster { 0 } else { parent };
        put_at(&mut d, csec(&g, c), 1, &ent(b"..         ", ATTR_DIRECTORY, up, 0));
        let slot = if parent == g.root_cluster { 0 } else { 2 };
        put_at(&mut d, csec(&g, parent), slot, &ent(b"D          ", ATTR_DIRECTORY, c, 0));
        parent = c;
    }
    let reads = std::rc::Rc::new(std::cell::Cell::new(0));
    let t = Instant::now();
    let mut fs = Fs::mount(Counted(d, reads.clone()), Options::default()).unwrap();
    let (el, sectors) = (t.elapsed(), reads.get());
    let (held, peak) = fs.test_only_memory();
    eprintln!("c195_04: {n} directories, mount {el:?}, {sectors} sectors read, held {held} bytes, mount peak {peak}");
    let r = fs.root();
    assert!(fs.create(&r, "NEW.TXT", T0).is_ok());
    // A seal per directory cluster (about 64 bytes with its share of the map), one bit per cluster, the FAT's
    // seals and the caches.
    let bound = n as usize * 72 + (g.clusters as usize / 8) + 3 * 1024 * 1024;
    assert!(held <= bound, "{held} > {bound}");
    // Each directory's sector once and the FAT at most twice; not the time, which is the computer's.
    let most = u64::from(n) + 2 * u64::from(g.fat_sectors) + 100;
    assert!(sectors <= most, "{sectors} sectors read, more than {most}");
}

/// The same stale handle, the file's bytes an end mark then an entry naming A's cluster: past the end mark is
/// free, as the specification says. Nothing is found, and the volume stays read-write.
#[test]
fn c195_05_past_the_end_mark_names_nothing_even_in_a_late_cluster() {
    let (mut fs, _g, stale_d, x) = full_with_d();
    let r = fs.root();
    let mut f = fs.create(&r, "F.BIN", T0).unwrap();
    let mut data = [0u8; 512];
    data[32..64].copy_from_slice(&ent(b"EVIL    TXT", 0x20, 0x10000, 512));
    fs.write(&mut f, 0, &data, T0).unwrap();
    assert_eq!(f.cluster, x);
    assert_eq!(fs.lookup(&stale_d, "EVIL.TXT").unwrap_err(), Error::NotFound);
    assert!(fs.create(&r, "STILL.TXT", T0).is_ok(), "the volume must stay read-write");
}
