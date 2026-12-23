//! Item 196 (review of item 195): a memory budget for the checks a read-write mount keeps, read-only past it,
//! and the fixed root of FAT12/16 sealed whole at mount.
//! - c196_01: the reviewer's p12 (300 directories of 4,096 clusters, the end mark in slot 2): the mount marks
//!   directory clusters in a bitset and seals only the units it reads, so it stays small and read-write.
//! - c196_02: 200,000 directories under a 4 MiB budget: read-only, readable, within the budget, the scan
//!   stopped early.
//! - c196_03: a budget too small for the bitsets: read-only at once.
//! - c196_04: a read-write volume that reaches its budget while in use writes what it holds, then turns
//!   read-only.
//! - c196_06: a cluster taken and given back when zeroing it fails can be taken again (its bits cleared).
//! - c196_05 (E4): a FAT16 root with stale entries after its end mark: the mount seals the whole fixed root, so
//!   creating past them works.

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

/// FAT32 entries `(cluster, value)` written sector by sector into both FATs.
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

fn rw(fs: &mut Fs<MemDev>) -> bool {
    let r = fs.root();
    match fs.create(&r, "PROBE.TXT", T0) {
        Ok(_) => true,
        Err(Error::ReadOnly) => false,
        Err(e) => panic!("{e:?}"),
    }
}

#[test]
fn c196_01_p12_long_directory_chains_stay_small() {
    let (n, len) = (300u32, 4096u32);
    let mut d = volume(FatType::Fat32, 1_300_000, Some(1));
    let g = geo(&d);
    let root = csec(&g, g.root_cluster);
    // The root: 32 clusters from 2. Directory i: `len` contiguous clusters from 35 + i*len, its entry in the root.
    let base = 3 + 32;
    fat_many(&mut d, &g, (0..32u32).map(|k| (g.root_cluster + k, if k + 1 < 32 { g.root_cluster + k + 1 } else { EOC })));
    fat_many(
        &mut d,
        &g,
        (0..n).flat_map(|i| (0..len).map(move |k| (base + i * len + k, if k + 1 < len { base + i * len + k + 1 } else { EOC }))),
    );
    for i in 0..n {
        let c = base + i * len;
        let name = format!("D{i:07}   ");
        put_at(&mut d, root, i, &ent(name.as_bytes().try_into().unwrap(), ATTR_DIRECTORY, c, 0));
        put_at(&mut d, csec(&g, c), 0, &ent(b".          ", ATTR_DIRECTORY, c, 0));
        put_at(&mut d, csec(&g, c), 1, &ent(b"..         ", ATTR_DIRECTORY, 0, 0));
    }
    let t = Instant::now();
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let el = t.elapsed();
    let (held, peak) = fs.test_only_memory();
    let (limit, seals) = fs.test_only_seals();
    eprintln!("c196_01: {n} x {len} clusters: mount {el:?}, held {held}, peak {peak}, seals {seals} of {limit}");
    assert!(rw(&mut fs), "p12 fits the budget");
    assert!(seals < 2 * n as usize + 64, "{seals} seals for {n} directories");
    assert!(held < 8 << 20, "{held}");
    assert!(el.as_secs() < 3, "{el:?}");
}

/// 200,000 nested one-cluster directories (as c195_04).
fn nested(n: u32) -> MemDev {
    let mut d = volume(FatType::Fat32, 600_000, Some(1));
    let g = geo(&d);
    fat_many(&mut d, &g, (0..n).map(|i| (3 + i, EOC)));
    let mut parent = g.root_cluster;
    for i in 0..n {
        let c = 3 + i;
        put_at(&mut d, csec(&g, c), 0, &ent(b".          ", ATTR_DIRECTORY, c, 0));
        let up = if parent == g.root_cluster { 0 } else { parent };
        put_at(&mut d, csec(&g, c), 1, &ent(b"..         ", ATTR_DIRECTORY, up, 0));
        let slot = if parent == g.root_cluster { 0 } else { 2 };
        put_at(&mut d, csec(&g, parent), slot, &ent(b"D          ", ATTR_DIRECTORY, c, 0));
        parent = c;
    }
    d
}

#[test]
fn c196_02_past_the_budget_read_only_and_bounded() {
    let d = nested(200_000);
    let budget = 4 << 20;
    let t = Instant::now();
    let mut fs = Fs::mount(d.clone(), Options { memory_budget: budget, ..Options::default() }).unwrap();
    let el = t.elapsed();
    let (held, peak) = fs.test_only_memory();
    eprintln!("c196_02: 200,000 directories, budget {budget}: mount {el:?}, held {held}, peak {peak}");
    assert!(!rw(&mut fs), "past the budget the volume is read-only");
    assert!(fs.open("D/D/D/D").is_ok(), "and still readable");
    assert!(peak <= budget + (2 << 20), "{peak}");
    // The default budget takes it whole, read-write: the budgeted mount stopped early.
    let t2 = Instant::now();
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let el2 = t2.elapsed();
    assert!(rw(&mut fs));
    eprintln!("c196_02: the same, default budget: mount {el2:?}");
    assert!(el < el2, "{el:?} vs {el2:?}");
}

#[test]
fn c196_03_a_budget_too_small_for_the_bitsets() {
    let d = volume(FatType::Fat32, 70_000, Some(1));
    let mut fs = Fs::mount(d, Options { memory_budget: 1000, ..Options::default() }).unwrap();
    assert_eq!(fs.test_only_memory().1, 0, "no bitset was made");
    assert!(!rw(&mut fs));
    assert!(fs.list(&fs.root()).is_ok());
}

#[test]
fn c196_04_reaching_the_budget_in_use_writes_then_turns_read_only() {
    let d = volume(FatType::Fat32, 70_000, Some(1));
    let (limit, seals) = Fs::mount(d.clone(), Options::default()).unwrap().test_only_seals();
    // A budget that leaves room for about 100 directory seals more.
    let budget = MEMORY_BUDGET - (limit - seals - 100) * 120;
    let mut fs = Fs::mount(d, Options { memory_budget: budget, ..Options::default() }).unwrap();
    let r = fs.root();
    let mut made = 0;
    let mut stopped = false;
    for i in 0..200 {
        match fs.mkdir(&r, &format!("M{i}"), T0) {
            Ok(_) => made += 1,
            Err(Error::ReadOnly) => {
                stopped = true;
                break;
            }
            Err(e) => panic!("{e:?}"),
        }
    }
    assert!(stopped && made > 0, "made {made}");
    let d = fs.unmount().unwrap();
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    for i in 0..made {
        fs.open(&format!("M{i}")).unwrap_or_else(|e| panic!("M{i}: {e:?}"));
    }
    clean(&mut fs);
}

#[test]
fn c196_05_a_fixed_root_is_sealed_whole() {
    let mut d = volume(FatType::Fat16, 32768, Some(4));
    let g = geo(&d);
    let root = u64::from(g.first_root_sector);
    // A at cluster 10 in slot 0, the end mark in slot 1, stale entries naming clusters in sector 3.
    let fat = u64::from(g.reserved_sectors) * 512;
    for copy in 0..u64::from(g.fats) {
        let at = fat + copy * u64::from(g.fat_sectors) * 512 + 20;
        d.set_byte(at, 0xFF);
        d.set_byte(at + 1, 0xFF);
    }
    put_at(&mut d, root, 0, &ent(b"A       TXT", 0x20, 10, 512));
    for k in 0..4 {
        put_at(&mut d, root, 48 + k, &ent(b"STALE   TXT", 0x20, 11 + k, 512));
    }
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let r = fs.root();
    for j in 0..60 {
        fs.create(&r, &format!("F{j}.TXT"), T0).unwrap_or_else(|e| panic!("create {j}: {e:?}"));
    }
    assert_eq!(fs.list(&r).unwrap().len(), 61);
}

/// Fails its first `write_zeros` once armed.
struct ZeroFails(MemDev, bool);
impl BlockDevice for ZeroFails {
    fn blocks(&self) -> u64 {
        self.0.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        self.0.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        self.0.write(lba, buf)
    }
    fn write_zeros(&mut self, lba: u64, n: u64) -> std::result::Result<(), IoError> {
        if self.1 {
            self.1 = false;
            return Err(IoError);
        }
        self.0.write_zeros(lba, n)
    }
}

#[test]
fn c196_06_a_cluster_given_back_can_be_taken_again() {
    let d = volume(FatType::Fat32, 70_000, Some(1));
    let mut fs = Fs::mount(ZeroFails(d, false), Options::default()).unwrap();
    let r = fs.root();
    let mut f = fs.create(&r, "G.BIN", T0).unwrap();
    fs.write(&mut f, 0, b"x", T0).unwrap();
    // Growing by truncate zeroes new clusters: the first zeroing fails, the cluster is given back.
    fs.sync().unwrap();
    let mut fs = {
        let mut dev = fs.unmount().unwrap();
        dev.1 = true;
        Fs::mount(dev, Options::default()).unwrap()
    };
    let r = fs.root();
    let mut f = fs.lookup(&r, "G.BIN").unwrap();
    assert!(fs.truncate(&mut f, 4096, T0).is_err());
    // Every free cluster taken, the given-back one too (allocation wraps round to it).
    let free = fs.free_clusters().unwrap();
    let mut h = fs.create(&r, "H.BIN", T0).unwrap();
    fs.truncate(&mut h, u64::from(free) * 512, T0).unwrap_or_else(|e| panic!("the given-back cluster: {e:?}"));
    assert_eq!(fs.free_clusters().unwrap(), 0);
    fs.truncate(&mut h, 0, T0).unwrap();
    assert!(fs.create(&r, "I.TXT", T0).is_ok());
}
