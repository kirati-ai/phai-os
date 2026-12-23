//! Item 194 (review of item 190): directory sectors sealed, FAT seals per 4 KiB unit, and the lines that make a
//! changing device harmless, each with a test that fails without it.
//! - c194_01/02: the reviewer's p7: after the mount the device points B's entry at A's cluster (its sector has
//!   left the cache). Writing B must not land in A; unlinking B must not free A.
//! - c194_03: moved to c195_hostile.rs (item 195: the mount seals whole directory chains, so a unit first read
//!   after it is a cluster taken since).
//! - c194_04: a FAT unit that cannot be read at mount is never skipped (its clusters would look free).
//! - c194_05: once the device is distrusted, nothing still dirty in either cache is written.

use std::cell::RefCell;
use std::rc::Rc;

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

fn put_ent(d: &mut MemDev, g: &Geometry, dirc: u32, slot: u32, e: &[u8; 32]) {
    let spc = u64::from(g.sectors_per_cluster);
    let off = u64::from(slot) * 32;
    // Slot `slot` of a directory whose clusters are contiguous from `dirc`.
    let lba = csec(g, dirc) + (off / 512 / spc) * spc + (off / 512) % spc;
    let b = d.blocks.entry(lba).or_insert_with(|| Box::new([0u8; 512]));
    let i = (off % 512) as usize;
    b[i..i + 32].copy_from_slice(e);
}

/// The device's state, shared with the test: once armed, reads of `patch`'s sector show its bytes at its offset;
/// writes are counted once armed; reads of sector `fail` fail while `failing`.
#[derive(Default)]
struct State {
    armed: bool,
    patch: Option<(u64, usize, Vec<u8>)>,
    writes_armed: u64,
    fail: Option<u64>,
    failing: bool,
}

struct Dev(MemDev, Rc<RefCell<State>>);

impl BlockDevice for Dev {
    fn blocks(&self) -> u64 {
        self.0.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        let st = self.1.borrow();
        let n = (buf.len() / 512) as u64;
        if let (Some(f), true) = (st.fail, st.failing) {
            if lba <= f && f < lba + n {
                return Err(IoError);
            }
        }
        self.0.read(lba, buf)?;
        if let (Some((pl, at, bytes)), true) = (&st.patch, st.armed) {
            if lba <= *pl && *pl < lba + n {
                let o = ((*pl - lba) * 512) as usize + at;
                buf[o..o + bytes.len()].copy_from_slice(bytes);
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        {
            let mut st = self.1.borrow_mut();
            if st.armed {
                st.writes_armed += 1;
            }
        }
        self.0.write(lba, buf)
    }
    fn write_zeros(&mut self, lba: u64, n: u64) -> std::result::Result<(), IoError> {
        {
            let mut st = self.1.borrow_mut();
            if st.armed {
                st.writes_armed += 1;
            }
        }
        self.0.write_zeros(lba, n)
    }
}

/// A big directory BIG of `n` one-sector clusters from cluster `c0`, full of clusterless entries: listing it
/// reads more sectors than the directories' cache holds.
fn big_dir(d: &mut MemDev, g: &Geometry, slot_in_root: u32, c0: u32, n: u32) {
    for k in 0..n {
        fat_put(d, g, c0 + k, if k + 1 < n { c0 + k + 1 } else { EOC });
    }
    put_ent(d, g, g.root_cluster, slot_in_root, &ent(b"BIG        ", ATTR_DIRECTORY, c0, 0));
    put_ent(d, g, c0, 0, &ent(b".          ", ATTR_DIRECTORY, c0, 0));
    put_ent(d, g, c0, 1, &ent(b"..         ", ATTR_DIRECTORY, 0, 0));
    for slot in 2..n * 16 {
        let name = format!("E{slot:07}TXT");
        put_ent(d, g, c0, slot, &ent(name.as_bytes().try_into().unwrap(), 0x20, 0, 0));
    }
}

/// The reviewer's p7: A (100, "AAAA") and B (101, "BBBB") in the root, BIG to push the root's sector out of
/// the cache. Once armed, the device says B's entry names cluster 100.
fn p7() -> (Dev, Geometry, Rc<RefCell<State>>) {
    let mut d = volume(FatType::Fat32, 400_000, Some(1));
    let g = geo(&d);
    fat_put(&mut d, &g, 100, EOC);
    fat_put(&mut d, &g, 101, EOC);
    d.blocks.insert(csec(&g, 100), Box::new([b'A'; 512]));
    d.blocks.insert(csec(&g, 101), Box::new([b'B'; 512]));
    put_ent(&mut d, &g, g.root_cluster, 0, &ent(b"A       TXT", 0x20, 100, 512));
    put_ent(&mut d, &g, g.root_cluster, 1, &ent(b"B       TXT", 0x20, 101, 512));
    big_dir(&mut d, &g, 2, 2000, 1200);
    let mut lie = ent(b"B       TXT", 0x20, 100, 512).to_vec();
    lie.truncate(32);
    let st = Rc::new(RefCell::new(State {
        patch: Some((csec(&g, g.root_cluster), 32, lie)),
        ..State::default()
    }));
    (Dev(d, st.clone()), g, st)
}

fn a_intact(d: &MemDev, g: &Geometry) {
    assert_eq!(d.blocks.get(&csec(g, 100)).map(|x| x[0]), Some(b'A'), "A's data was written");
    assert_eq!(fat_of(d, g, 100), EOC, "A's FAT entry was changed");
}

/// Push the root's sector out of the directories' cache (the mount's scan of BIG did already; the lie may be
/// found right here).
fn evict(fs: &mut Fs<Dev>) {
    if let Ok(big) = fs.open("BIG") {
        let _ = fs.list(&big);
    }
}

#[test]
fn c194_01_p7_write_through_a_changed_entry_never_lands_in_a() {
    let (dev, g, st) = p7();
    let mut fs = Fs::mount(dev, Options::default()).unwrap();
    st.borrow_mut().armed = true;
    evict(&mut fs);
    if let Ok(mut b) = fs.open("B.TXT") {
        let _ = fs.write(&mut b, 0, &[b'X'; 512], T0);
    }
    let r = fs.root();
    assert_eq!(fs.create(&r, "Z.TXT", T0).unwrap_err(), Error::ReadOnly);
    let d = fs.unmount().unwrap().0;
    a_intact(&d, &g);
}

#[test]
fn c194_02_p7_unlink_through_a_changed_entry_never_frees_a() {
    let (dev, g, st) = p7();
    let mut fs = Fs::mount(dev, Options::default()).unwrap();
    st.borrow_mut().armed = true;
    evict(&mut fs);
    let r = fs.root();
    let _ = fs.unlink(&r, "B.TXT");
    for j in 0..3 {
        if let Ok(mut f) = fs.create(&r, &format!("N{j}.TXT"), T0) {
            let _ = fs.write(&mut f, 0, &[b'N'; 512], T0);
        }
    }
    let _ = fs.sync();
    let d = fs.unmount().unwrap().0;
    a_intact(&d, &g);
}

/// A lost cluster (in use, no owner) in a FAT unit whose read fails during the mount: read-only, not a
/// skipped unit whose clusters look free.
#[test]
fn c194_04_a_fat_unit_unread_at_mount_makes_it_read_only() {
    let mut d = volume(FatType::Fat32, 70_000, Some(1));
    let g = geo(&d);
    fat_put(&mut d, &g, 5000, EOC);
    let lba = u64::from(g.reserved_sectors) + 5000 * 4 / 512;
    let st = Rc::new(RefCell::new(State { fail: Some(lba), failing: true, ..State::default() }));
    let mut fs = Fs::mount(Dev(d.clone(), st.clone()), Options::default()).unwrap();
    st.borrow_mut().failing = false;
    let r = fs.root();
    assert_eq!(fs.create(&r, "X.TXT", T0).unwrap_err(), Error::ReadOnly);
    // The same volume read whole mounts read-write.
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let r = fs.root();
    assert!(fs.create(&r, "X.TXT", T0).is_ok());
}

/// B written (its FAT unit and the root's sector dirty in the caches), then the device changes A's FAT entry;
/// reading A finds it. After that, reading the whole FAT and a big directory fills both caches: nothing dirty
/// may be written, nor anything else.
#[test]
fn c194_05_once_distrusted_nothing_dirty_is_written() {
    let mut d = volume(FatType::Fat32, 400_000, Some(1));
    let g = geo(&d);
    // A in a FAT unit that is not among the last ones the mount leaves in the cache.
    let a = 300 * 1024 + 7;
    assert!(a < g.clusters);
    fat_put(&mut d, &g, a, EOC);
    put_ent(&mut d, &g, g.root_cluster, 0, &ent(b"A       TXT", 0x20, a, 512));
    big_dir(&mut d, &g, 1, 2000, 1200);
    let off = u64::from(a) * 4;
    let st = Rc::new(RefCell::new(State {
        patch: Some((u64::from(g.reserved_sectors) + off / 512, (off % 512) as usize, vec![0, 0, 0, 0])),
        ..State::default()
    }));
    let mut fs = Fs::mount(Dev(d, st.clone()), Options::default()).unwrap();
    let r = fs.root();
    let mut b = fs.create(&r, "B.TXT", T0).unwrap();
    fs.write(&mut b, 0, &[b'B'; 512], T0).unwrap();
    st.borrow_mut().armed = true;
    let fa = fs.open("A.TXT").unwrap();
    assert!(fs.read_all(&fa, 4096).is_err(), "the changed FAT unit must be found");
    assert_eq!(fs.create(&r, "C.TXT", T0).unwrap_err(), Error::ReadOnly);
    let _ = fs.free_clusters();
    let big = fs.open("BIG").unwrap();
    let _ = fs.list(&big);
    let _ = fs.sync();
    let _ = fs.unmount();
    assert_eq!(st.borrow().writes_armed, 0, "writes after the device was distrusted");
}
