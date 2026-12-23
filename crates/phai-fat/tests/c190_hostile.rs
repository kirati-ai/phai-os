//! Item 190 (review of item 178, row "162 phai-fat lying disks"): what holds a lying or changing device back,
//! and one test for each check of the mount's ownership scan.
//! - c190_01/02: a device that turns a cluster in use into a free one after its FAT sector left the cache (the
//!   reviewer's p5): caught by the FAT's seal (01) and, with the seal off, by the in-use bitset in `alloc` (02).
//! - c190_03: a device that turns a file's end into a link to another file's cluster: caught by the seal
//!   (the bitset alone would let `unlink` free the other file's cluster).
//! - c190_04: `free_chain` reaching a cluster the mount saw free goes read-only.
//! - c190_05: the reviewer's 32 GiB volume (4 KiB clusters, seven 4 GiB files in strided chains): one read per
//!   FAT sector at mount (7,211,403 reads before), read-write when honest, read-only when one more file joins a chain.
//! - c190_06..13: each check of the scan (files in subdirectories, sizes without clusters, scan errors, a
//!   directory past its 65,536 entries, loops, links to a free cluster, two entries on one cluster, lengths
//!   left to `file_chain`).

use std::cell::Cell;
use std::rc::Rc;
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

/// FAT32 entry `c` = `v` in every FAT copy.
fn fat_put(d: &mut MemDev, g: &Geometry, c: u32, v: u32) {
    let off = u64::from(c) * 4;
    for copy in 0..u64::from(g.fats) {
        let lba = u64::from(g.reserved_sectors) + copy * u64::from(g.fat_sectors) + off / 512;
        let b = d.blocks.entry(lba).or_insert_with(|| Box::new([0u8; 512]));
        let i = (off % 512) as usize;
        b[i..i + 4].copy_from_slice(&v.to_le_bytes());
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

/// Directory entry `slot` of the directory starting at cluster `dirc` (its first cluster).
fn put_ent(d: &mut MemDev, g: &Geometry, dirc: u32, slot: u32, e: &[u8; 32]) {
    let off = u64::from(slot) * 32;
    let lba = csec(g, dirc) + off / 512;
    let b = d.blocks.entry(lba).or_insert_with(|| Box::new([0u8; 512]));
    let i = (off % 512) as usize;
    b[i..i + 32].copy_from_slice(e);
}

fn fill(d: &mut MemDev, g: &Geometry, c: u32, byte: u8) {
    d.blocks.insert(csec(g, c), Box::new([byte; 512]));
}

/// A subdirectory at cluster `c` (one cluster) with `.` and `..`, entered in `parent` at `slot`.
fn subdir(d: &mut MemDev, g: &Geometry, parent: u32, slot: u32, name: &[u8; 11], c: u32) {
    fat_put(d, g, c, EOC);
    put_ent(d, g, c, 0, &ent(b".          ", ATTR_DIRECTORY, c, 0));
    let up = if parent == g.root_cluster { 0 } else { parent };
    put_ent(d, g, c, 1, &ent(b"..         ", ATTR_DIRECTORY, up, 0));
    put_ent(d, g, parent, slot, &ent(name, ATTR_DIRECTORY, c, 0));
}

fn small() -> (MemDev, Geometry) {
    let d = volume(FatType::Fat32, 70_000, Some(1));
    let g = geo(&d);
    (d, g)
}

fn is_rw(d: MemDev) -> bool {
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let r = fs.root();
    match fs.create(&r, "PROBE.TXT", T0) {
        Ok(_) => true,
        Err(Error::ReadOnly) => false,
        Err(e) => panic!("create: {e:?}"),
    }
}

/// A device that, once armed (after the mount), shows the 4 bytes at `at` of sector `lba` as `value`.
struct Liar {
    d: MemDev,
    lba: u64,
    at: usize,
    value: u32,
    armed: Rc<Cell<bool>>,
}

impl BlockDevice for Liar {
    fn blocks(&self) -> u64 {
        self.d.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        self.d.read(lba, buf)?;
        if self.armed.get() && lba <= self.lba && self.lba < lba + (buf.len() / 512) as u64 {
            let o = ((self.lba - lba) * 512) as usize + self.at;
            buf[o..o + 4].copy_from_slice(&self.value.to_le_bytes());
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        self.d.write(lba, buf)
    }
    fn write_zeros(&mut self, lba: u64, n: u64) -> std::result::Result<(), IoError> {
        self.d.write_zeros(lba, n)
    }
}

/// The reviewer's p5: A (cluster 100, "AAAA") and a volume whose FAT is larger than the cache, so A's FAT
/// sector leaves the cache during the mount; FSInfo's next-free hint names A's cluster. Once armed (after the
/// mount), the device says A's entry is 0 (free).
fn p5_device() -> (Liar, Geometry, u64) {
    let mut d = volume(FatType::Fat32, 400_000, Some(1));
    let g = geo(&d);
    assert!(g.fat_sectors as usize > SECTOR_CACHE, "the FAT must not fit the cache");
    let a = 100u32;
    fat_put(&mut d, &g, a, EOC);
    fill(&mut d, &g, a, b'A');
    put_ent(&mut d, &g, g.root_cluster, 0, &ent(b"A       TXT", 0x20, a, 512));
    let fsi = u64::from(g.fsinfo_sector.unwrap()) * 512;
    for (i, b) in a.to_le_bytes().iter().enumerate() {
        d.set_byte(fsi + 492 + i as u64, *b);
    }
    let off = u64::from(a) * 4;
    let lba = u64::from(g.reserved_sectors) + off / 512;
    let blk = csec(&g, a);
    (Liar { d, lba, at: (off % 512) as usize, value: 0, armed: Rc::new(Cell::new(false)) }, g, blk)
}

fn p5_run(unseal: bool) {
    let (liar, _g, blk) = p5_device();
    let armed = liar.armed.clone();
    let mut fs = Fs::mount(liar, Options::default()).unwrap();
    if unseal {
        fs.test_only_unseal_fat();
    }
    let r = fs.root();
    assert!(fs.create(&r, "FIRST.TXT", T0).is_ok(), "an honest mount is read-write");
    armed.set(true);
    // Counting the free clusters reads the whole FAT: A's FAT sector is read again (the seal sees the change)
    // and then leaves the cache (so `alloc` reads it once more).
    let _ = fs.free_clusters();
    if let Ok(mut b) = fs.create(&r, "B.TXT", T0) {
        if fs.write(&mut b, 0, &[b'B'; 512], T0).is_ok() {
            assert_ne!(b.cluster, 100, "B was given A's cluster");
        }
    }
    // From now on the volume is read-only.
    assert_eq!(fs.create(&r, "C.TXT", T0).unwrap_err(), Error::ReadOnly);
    // Reading A through the lying FAT may fail; what it gives, if anything, is A's own bytes.
    if let Ok(v) = fs.open("A.TXT").and_then(|fa| fs.read_all(&fa, 4096)) {
        assert_eq!(v, vec![b'A'; 512]);
    }
    let dev = fs.unmount().unwrap().d;
    assert_eq!(dev.blocks.get(&blk).map(|x| x[0]), Some(b'A'), "A's cluster on the disk was written");
}

#[test]
fn c190_01_device_frees_a_cluster_in_use_caught_by_the_seal() {
    p5_run(false);
}

#[test]
fn c190_02_device_frees_a_cluster_in_use_caught_by_the_bitset() {
    p5_run(true);
}

/// A at 100, S at 101 (sentinel "SSSS"). The device turns A's end mark into a link to S once A's FAT sector has
/// left the cache. `unlink A` would free S too; then B, two clusters, would be written over S.
fn link_to_sentinel(unseal: bool) {
    let (mut liar, g, _) = p5_device();
    let s = 101u32;
    fat_put(&mut liar.d, &g, s, EOC);
    fill(&mut liar.d, &g, s, b'S');
    put_ent(&mut liar.d, &g, g.root_cluster, 1, &ent(b"S       TXT", 0x20, s, 512));
    liar.value = s;
    let armed = liar.armed.clone();
    let mut fs = Fs::mount(liar, Options::default()).unwrap();
    if unseal {
        fs.test_only_unseal_fat();
    }
    let r = fs.root();
    assert!(fs.create(&r, "FIRST.TXT", T0).is_ok(), "an honest mount is read-write");
    armed.set(true);
    let _ = fs.free_clusters();
    let gone = fs.unlink(&r, "A.TXT");
    if let Ok(mut b) = fs.create(&r, "B.TXT", T0) {
        let _ = fs.write(&mut b, 0, &[b'B'; 1024], T0);
    }
    let _ = fs.sync();
    let dev = fs.unmount().unwrap().d;
    assert_eq!(
        dev.blocks.get(&csec(&g, s)).map(|x| x[0]),
        Some(b'S'),
        "S's cluster was written over (unlink A: {gone:?})"
    );
}

#[test]
fn c190_03_device_links_a_file_into_another_caught_by_the_seal() {
    link_to_sentinel(false);
}

/// A device that, besides the liar's change, shows the 4 bytes at `at` of the same sector as an end mark once
/// the liar is armed.
struct Two(Liar, usize);
impl BlockDevice for Two {
    fn blocks(&self) -> u64 {
        self.0.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        self.0.read(lba, buf)?;
        if lba == self.0.lba && self.0.armed.get() {
            buf[self.1..self.1 + 4].copy_from_slice(&EOC.to_le_bytes());
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        self.0.write(lba, buf)
    }
    fn write_zeros(&mut self, lba: u64, n: u64) -> std::result::Result<(), IoError> {
        self.0.write_zeros(lba, n)
    }
}

/// With the seal off: A's end turns into a link to cluster 120 (in the same FAT sector), free when mounted, which now reads as an end
/// mark. Freeing A reaches a cluster nobody here took: stop, read-only.
#[test]
fn c190_04_free_chain_into_a_cluster_seen_free_goes_read_only() {
    let (mut liar, _g, _) = p5_device();
    liar.value = 120;
    let armed = liar.armed.clone();
    let mut fs = Fs::mount(Two(liar, 120 * 4), Options::default()).unwrap();
    fs.test_only_unseal_fat();
    let r = fs.root();
    assert!(fs.create(&r, "FIRST.TXT", T0).is_ok(), "an honest mount is read-write");
    armed.set(true);
    fs.free_clusters().unwrap();
    assert!(fs.unlink(&r, "A.TXT").is_err(), "freeing into a cluster seen free must stop");
    assert_eq!(fs.create(&r, "C.TXT", T0).unwrap_err(), Error::ReadOnly);
}

/// Counts the device's reads.
struct Ctr(MemDev, u64);
impl BlockDevice for Ctr {
    fn blocks(&self) -> u64 {
        self.0.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        self.1 += 1;
        self.0.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        self.0.write(lba, buf)
    }
    fn write_zeros(&mut self, lba: u64, n: u64) -> std::result::Result<(), IoError> {
        self.0.write_zeros(lba, n)
    }
}

/// The reviewer's 32 GiB layout: 4 KiB clusters (8,384,... clusters), seven files of 4 GiB less one byte, each
/// chain strided by 1,031 over its own 1,048,576 clusters; with `cross`, an eighth file whose second cluster is
/// the first file's last. Built sparsely: the first FAT is written whole (the one read), the second is not.
fn big(cross: bool) -> (MemDev, Geometry) {
    let mut d = volume(FatType::Fat32, 67_108_864, Some(8));
    let g = geo(&d);
    let max = g.clusters + 1;
    let mut fat = vec![0u32; max as usize + 1];
    let per = 1_048_576u32;
    let stride = 1031u64;
    let mut last_of_0 = 0;
    let mut heads = Vec::new();
    for f in 0..7u32 {
        let base = 3 + f * per;
        let at = |k: u32| base + ((u64::from(k) * stride) % u64::from(per)) as u32;
        for k in 0..per {
            fat[at(k) as usize] = if k + 1 < per { at(k + 1) } else { EOC };
        }
        if f == 0 {
            last_of_0 = at(per - 1);
        }
        heads.push(at(0));
    }
    fat[g.root_cluster as usize] = EOC;
    let first = u64::from(g.reserved_sectors);
    // FAT[0] and FAT[1] as mkfs wrote them.
    let mut s0 = [0u8; 512];
    d.read(first, &mut s0).unwrap();
    fat[0] = u32::from_le_bytes(s0[0..4].try_into().unwrap());
    fat[1] = u32::from_le_bytes(s0[4..8].try_into().unwrap());
    if cross {
        let x = 3 + 7 * per + 10;
        fat[x as usize] = last_of_0;
        heads.push(x);
    }
    for (k, chunk) in fat.chunks(128).enumerate() {
        let mut b = Box::new([0u8; 512]);
        for (i, v) in chunk.iter().enumerate() {
            b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        d.blocks.insert(first + k as u64, b);
    }
    for (i, &h) in heads.iter().enumerate() {
        let name = format!("F{i:07}TXT");
        let size = if i < 7 { u32::MAX } else { 8192 };
        put_ent(&mut d, &g, g.root_cluster, i as u32, &ent(name.as_bytes().try_into().unwrap(), 0x20, h, size));
    }
    (d, g)
}

#[test]
fn c190_05_32_gib_fragmented_mount_reads_each_fat_sector_once() {
    for cross in [false, true] {
        let (d, g) = big(cross);
        let t = Instant::now();
        let fs = Fs::mount(Ctr(d, 0), Options::default()).unwrap();
        let el = t.elapsed();
        let (held, peak) = fs.test_only_memory();
        let reads = fs.unmount().unwrap().1;
        eprintln!("c190_05 cross={cross}: memory held {held} bytes, mount peak {peak}");
        // One bit per cluster and 32 bytes of seal per FAT sector, both caches, 256 KiB for the rest.
        let bits = (g.clusters as usize + 2).div_ceil(64) * 8;
        let rest = g.fat_sectors as usize * 32 + 2 * SECTOR_CACHE * (512 + 64) + 262_144;
        if !cross {
            assert!(held <= bits + rest && peak <= 2 * bits + rest, "{held} / {peak}");
        }
        let (d, _) = big(cross);
        let rw = is_rw(d);
        eprintln!(
            "c190_05 cross={cross}: {} clusters, {} FAT sectors, mount {el:?}, {reads} device reads, rw={rw}",
            g.clusters, g.fat_sectors
        );
        assert_eq!(rw, !cross);
        assert!(reads <= u64::from(g.fat_sectors) + 64, "{reads} reads for {} FAT sectors", g.fat_sectors);
    }
}

/// A (root, two clusters 10-11), and SUB/DEEP/X whose first cluster is A's second: only found by scanning
/// the subdirectories (each directory found is pushed to be scanned).
#[test]
fn c190_06_a_file_two_directories_down_inside_another_chain() {
    let (mut d, g) = small();
    let root = g.root_cluster;
    fat_put(&mut d, &g, 10, 11);
    fat_put(&mut d, &g, 11, EOC);
    put_ent(&mut d, &g, root, 0, &ent(b"A       TXT", 0x20, 10, 1024));
    subdir(&mut d, &g, root, 1, b"SUB        ", 20);
    subdir(&mut d, &g, 20, 2, b"DEEP       ", 21);
    let clean = d.clone();
    assert!(is_rw(clean));
    put_ent(&mut d, &g, 21, 2, &ent(b"X       TXT", 0x20, 11, 512));
    assert!(!is_rw(d));
}

/// A file with bytes and no cluster: read-only.
#[test]
fn c190_07_a_file_with_bytes_and_no_cluster() {
    let (mut d, g) = small();
    put_ent(&mut d, &g, g.root_cluster, 0, &ent(b"E       TXT", 0x20, 0, 100));
    assert!(!is_rw(d));
}

/// A directory whose chain points outside the volume: scanning it fails, so read-only.
#[test]
fn c190_08_a_directory_that_cannot_be_scanned() {
    let (mut d, g) = small();
    subdir(&mut d, &g, g.root_cluster, 0, b"SUB        ", 20);
    fat_put(&mut d, &g, 20, g.clusters + 5);
    assert!(!is_rw(d));
}

/// A directory of 4,097 clusters (512-byte clusters: past 65,536 entries), honest otherwise: read-only.
#[test]
fn c190_09_a_directory_past_65536_entries() {
    let (mut d, g) = small();
    subdir(&mut d, &g, g.root_cluster, 0, b"SUB        ", 20);
    let n = 65_536 * 32 / 512 + 1;
    for k in 0..n {
        fat_put(&mut d, &g, 20 + k, if k + 1 < n { 21 + k } else { EOC });
    }
    assert!(!is_rw(d));
}

/// Loops: one through the first cluster (it gets a predecessor), one entered from outside (a cluster with two).
#[test]
fn c190_10_loops_through_the_head_or_from_outside() {
    let (mut d, g) = small();
    fat_put(&mut d, &g, 10, 11);
    fat_put(&mut d, &g, 11, 10);
    put_ent(&mut d, &g, g.root_cluster, 0, &ent(b"L       BIN", 0x20, 10, 1024));
    assert!(!is_rw(d));
    let (mut d, g) = small();
    fat_put(&mut d, &g, 10, 11);
    fat_put(&mut d, &g, 11, 12);
    fat_put(&mut d, &g, 12, 11);
    put_ent(&mut d, &g, g.root_cluster, 0, &ent(b"L       BIN", 0x20, 10, 1536));
    assert!(!is_rw(d));
}

/// A chain that runs into a free cluster (which could be given to another file): read-only.
#[test]
fn c190_11_a_link_to_a_free_cluster() {
    let (mut d, g) = small();
    fat_put(&mut d, &g, 10, 11);
    put_ent(&mut d, &g, g.root_cluster, 0, &ent(b"F       BIN", 0x20, 10, 1024));
    assert!(!is_rw(d));
    // And an entry whose first cluster is free.
    let (mut d, g) = small();
    put_ent(&mut d, &g, g.root_cluster, 0, &ent(b"F       BIN", 0x20, 10, 100));
    assert!(!is_rw(d));
}

/// Two entries on one first cluster (one in a subdirectory, one a directory): read-only.
#[test]
fn c190_12_two_entries_on_one_cluster() {
    let (mut d, g) = small();
    fat_put(&mut d, &g, 10, EOC);
    put_ent(&mut d, &g, g.root_cluster, 0, &ent(b"A       TXT", 0x20, 10, 100));
    subdir(&mut d, &g, g.root_cluster, 1, b"SUB        ", 20);
    put_ent(&mut d, &g, 20, 2, &ent(b"B       TXT", 0x20, 10, 100));
    assert!(!is_rw(d));
    let (mut d, g) = small();
    subdir(&mut d, &g, g.root_cluster, 0, b"SUB        ", 20);
    put_ent(&mut d, &g, g.root_cluster, 1, &ent(b"T       TXT", 0x20, 20, 100));
    assert!(!is_rw(d));
}

/// A chain longer (or shorter) than its file: the mount allows writing (its clusters are its own), but the file itself is
/// refused by `file_chain`, its extra cluster is never given to another file, and nothing of it is written.
#[test]
fn c190_13_a_chain_longer_than_its_file_is_left_to_file_chain() {
    let (mut d, g) = small();
    fat_put(&mut d, &g, 10, 11);
    fat_put(&mut d, &g, 11, EOC);
    fill(&mut d, &g, 10, b'L');
    fill(&mut d, &g, 11, b'T');
    put_ent(&mut d, &g, g.root_cluster, 0, &ent(b"LONG    BIN", 0x20, 10, 100));
    // And one shorter than its file: two clusters' bytes on one cluster.
    fat_put(&mut d, &g, 12, EOC);
    put_ent(&mut d, &g, g.root_cluster, 1, &ent(b"SHORT   BIN", 0x20, 12, 1024));
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let r = fs.root();
    let mut s = fs.lookup(&r, "SHORT.BIN").unwrap();
    assert!(matches!(fs.write(&mut s, 0, b"x", T0), Err(Error::Corrupt(_))));
    let mut f = fs.lookup(&r, "LONG.BIN").unwrap();
    assert!(matches!(fs.write(&mut f, 0, b"x", T0), Err(Error::Corrupt(_))));
    assert!(matches!(fs.truncate(&mut f, 0, T0), Err(Error::Corrupt(_))));
    let mut b = fs.create(&r, "B.BIN", T0).unwrap();
    fs.write(&mut b, 0, &[b'B'; 512 * 40], T0).unwrap();
    let d = fs.unmount().unwrap();
    assert_eq!(d.blocks.get(&csec(&g, 10)).map(|x| x[0]), Some(b'L'));
    assert_eq!(d.blocks.get(&csec(&g, 11)).map(|x| x[0]), Some(b'T'));
}
