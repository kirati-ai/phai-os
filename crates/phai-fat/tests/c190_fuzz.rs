//! Item 190: a structured fuzz with a model of every file's bytes and a raw-disk sentinel, on FAT12, FAT16 and a
//! FAT32 whose FAT is larger than the cache (so FAT sectors leave it and are read again).
//!
//! Each round is one call: write, truncate, unlink, rename or read, in the root or a subdirectory, checked against
//! the model at once; every few dozen rounds the volume is unmounted, mounted again and (now and then) checked
//! whole (the device may also rewrite a directory entry's first cluster). On FAT32 a filler file leaves about 2,000 clusters free, so allocation keeps wrapping round past the
//! sentinel. One session in four the device changes a FAT entry (to free, an end mark, a link anywhere or into the
//! sentinel) at a random read, during the mount or after it, so the change may be seen as the volume's truth at
//! mount or found between two reads; then no answer is trusted, but the sentinel's sectors on the raw disk must
//! be as they were, and the disk is put back for the model. PHAI_FUZZ_ROUNDS sets the rounds (default 200,000).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Instant;

use crate::common::*;
use phai_fat::*;

struct Disk {
    d: MemDev,
    reads: u64,
    /// At this read, write `change` into the disk (the device changes under the filesystem).
    at: Option<u64>,
    change: Vec<(u64, u8)>,
    changed: bool,
}

#[derive(Clone)]
struct Shared(Rc<RefCell<Disk>>);

impl BlockDevice for Shared {
    fn blocks(&self) -> u64 {
        self.0.borrow().d.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        let mut k = self.0.borrow_mut();
        k.reads += 1;
        if k.at.is_some_and(|n| k.reads >= n) {
            k.at = None;
            let ch = std::mem::take(&mut k.change);
            for (a, v) in ch {
                k.d.set_byte(a, v);
            }
            k.changed = true;
        }
        k.d.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        self.0.borrow_mut().d.write(lba, buf)
    }
    fn write_zeros(&mut self, lba: u64, n: u64) -> std::result::Result<(), IoError> {
        self.0.borrow_mut().d.write_zeros(lba, n)
    }
}

const SENT_CLUSTERS: u32 = 3;

fn pattern(i: u64) -> [u8; 512] {
    let mut b = [0u8; 512];
    for (j, x) in b.iter_mut().enumerate() {
        *x = (i as u8).wrapping_mul(31).wrapping_add(j as u8) ^ 0x5A;
    }
    b
}

/// The bytes that set FAT entry `c` to `v` in the first FAT (the one read).
fn entry_change(d: &MemDev, g: &Geometry, c: u32, v: u32) -> Vec<(u64, u8)> {
    let base = u64::from(g.reserved_sectors) * 512;
    match g.fat_type {
        FatType::Fat32 => {
            let at = base + u64::from(c) * 4;
            let top = d.byte(at + 3) & 0xF0;
            let b = (v & 0x0FFF_FFFF).to_le_bytes();
            vec![(at, b[0]), (at + 1, b[1]), (at + 2, b[2]), (at + 3, top | b[3])]
        }
        FatType::Fat16 => {
            let at = base + u64::from(c) * 2;
            let b = (v as u16).to_le_bytes();
            vec![(at, b[0]), (at + 1, b[1])]
        }
        FatType::Fat12 => {
            let at = base + u64::from(c) + u64::from(c) / 2;
            let mut w = u16::from_le_bytes([d.byte(at), d.byte(at + 1)]);
            let v = (v & 0xFFF) as u16;
            w = if c & 1 == 1 { (w & 0x000F) | (v << 4) } else { (w & 0xF000) | v };
            let b = w.to_le_bytes();
            vec![(at, b[0]), (at + 1, b[1])]
        }
    }
}

const NAMES: [&str; 6] = ["A.TXT", "B.BIN", "Long name ไผ่.txt", "D.DAT", "E", "F.LOG"];

struct Stats {
    rounds: usize,
    sessions: usize,
    lying: usize,
    lying_ro: usize,
    remounts: usize,
}

fn run(kind: FatType, d: MemDev, rounds: usize, seed: u64, st: &mut Stats) {
    let mut r = Rng(seed);
    // The sentinel first, so its clusters are the first ones after the root.
    let (d, g, sent_lbas, sent_first, sub) = {
        let mut fs = Fs::mount(d, Options::default()).unwrap();
        let root = fs.root();
        let mut s = fs.create(&root, "SENTINEL.BIN", T0).unwrap();
        let cb = fs.geometry().cluster_bytes() as usize;
        let bytes = SENT_CLUSTERS as usize * cb;
        let mut data = Vec::with_capacity(bytes);
        for i in 0..(bytes / 512) as u64 {
            data.extend_from_slice(&pattern(i));
        }
        fs.write(&mut s, 0, &data, T0).unwrap();
        let sub = fs.mkdir(&root, "SUB", T0).unwrap();
        let sub_cluster = sub.cluster;
        if kind == FatType::Fat32 {
            // A filler leaves about 2,000 clusters free, so allocation wraps round to the low clusters (the
            // root, the sentinel) again and again.
            let free = fs.free_clusters().unwrap();
            let mut f = fs.create(&root, "FILLER.BIN", T0).unwrap();
            fs.truncate(&mut f, u64::from(free - 2000) * cb as u64, T0).unwrap();
        }
        let g = fs.geometry().clone();
        let first = s.cluster;
        let d = fs.unmount().unwrap();
        let spc = u64::from(g.sectors_per_cluster);
        let mut lbas = Vec::new();
        for k in 0..u64::from(SENT_CLUSTERS) {
            let at = u64::from(g.first_data_sector) + (u64::from(first) - 2 + k) * spc;
            for j in 0..spc {
                lbas.push(at + j);
            }
        }
        for (i, &l) in lbas.iter().enumerate() {
            assert_eq!(d.blocks.get(&l).map(|b| **b), Some(pattern(i as u64)), "{kind:?}: the sentinel is not contiguous");
        }
        (d, g, lbas, first, (sub.name, sub_cluster))
    };
    let (sub, sub_cluster) = sub;
    // The first sector of the root and of SUB: where a changing device may rewrite an entry's cluster.
    let data_sector = |c: u32| u64::from(g.first_data_sector) + u64::from(c - 2) * u64::from(g.sectors_per_cluster);
    let root_sector = if kind == FatType::Fat32 { data_sector(g.root_cluster) } else { u64::from(g.first_root_sector) };
    let dir_sectors = [root_sector, data_sector(sub_cluster)];
    let disk = Shared(Rc::new(RefCell::new(Disk { d, reads: 0, at: None, change: Vec::new(), changed: false })));
    // The model: (in SUB, name) -> bytes.
    let mut model: BTreeMap<(bool, String), Vec<u8>> = BTreeMap::new();
    let max = g.clusters + 1;
    let mut done = 0;
    let mut session = 0usize;
    while done < rounds {
        session += 1;
        st.sessions += 1;
        let lying = session % 4 == 0;
        let model_before = if lying { Some(model.clone()) } else { None };
        let snapshot = if lying {
            let mut k = disk.0.borrow_mut();
            let snap = k.d.clone();
            // The entry changed: a sentinel cluster's, one where the model's files live (on FAT32 the last 2,200
            // clusters, past the filler), or anyone's.
            let c = match r.below(4) {
                0 => sent_first + r.below(u64::from(SENT_CLUSTERS)) as u32,
                1 | 2 if kind == FatType::Fat32 => max - r.below(2200) as u32,
                _ => 2 + r.below(u64::from(max - 1)) as u32,
            };
            let v = match r.below(5) {
                0 => 0,
                1 => 0x0FFF_FFFF,
                2 => sent_first + r.below(u64::from(SENT_CLUSTERS)) as u32,
                _ => 2 + r.below(u64::from(max - 1)) as u32,
            };
            k.change = if r.chance(3) {
                // A directory entry's first cluster instead of a FAT entry.
                let at = dir_sectors[r.below(2) as usize] * 512 + r.below(16) * 32;
                let b = v.to_le_bytes();
                let mut ch = vec![(at + 26, b[0]), (at + 27, b[1])];
                if kind == FatType::Fat32 {
                    ch.extend([(at + 20, b[2]), (at + 21, b[3])]);
                }
                ch
            } else {
                entry_change(&k.d, &g, c, v)
            };
            // Half the time FSInfo's next-free hint also names a sentinel cluster (a hint is only a hint).
            if let (Some(fsi), true) = (g.fsinfo_sector, r.chance(2)) {
                let h = sent_first + r.below(u64::from(SENT_CLUSTERS)) as u32;
                for (i, b) in h.to_le_bytes().iter().enumerate() {
                    k.d.set_byte(u64::from(fsi) * 512 + 492 + i as u64, *b);
                }
            }
            let now = k.reads;
            let span = if r.chance(2) { 40 } else { 3000 };
            k.at = Some(now + 1 + r.below(span));
            k.changed = false;
            Some(snap)
        } else {
            None
        };
        let mut fs = match Fs::mount(disk.clone(), Options::default()) {
            Ok(fs) => fs,
            Err(e) => {
                assert!(lying, "{kind:?} session {session}: an honest disk does not mount: {e:?}");
                restore(&disk, snapshot, &sent_lbas);
                model = model_before.unwrap();
                continue;
            }
        };
        st.remounts += 1;
        let root = fs.root();
        let sub_e = fs.lookup(&root, &sub);
        // FAT32's mounts read 1,166 FAT sectors: longer sessions there.
        let ops = if kind == FatType::Fat32 { 40 + r.below(200) } else { 10 + r.below(60) } as usize;
        let mut went_ro = false;
        for _ in 0..ops {
            done += 1;
            st.rounds += 1;
            let in_sub = r.chance(3);
            let dir = if in_sub {
                match &sub_e {
                    Ok(s) => s.clone(),
                    Err(_) => continue,
                }
            } else {
                root.clone()
            };
            let name = NAMES[r.below(NAMES.len() as u64) as usize];
            let key = (in_sub, name.to_string());
            let res: Result<()> = match r.below(10) {
                0..=3 => {
                    let off = r.below(3000);
                    let len = 1 + r.below(2500) as usize;
                    let byte = r.next() as u8;
                    let data: Vec<u8> = (0..len).map(|i| byte.wrapping_add(i as u8)).collect();
                    let f = match fs.lookup(&dir, name) {
                        Ok(f) => Ok(f),
                        Err(Error::NotFound) => fs.create(&dir, name, T0),
                        Err(e) => Err(e),
                    };
                    match f.and_then(|mut f| fs.write(&mut f, off, &data, T0)) {
                        Ok(n) => {
                            assert_eq!(n, len);
                            let m = model.entry(key.clone()).or_default();
                            let end = off as usize + len;
                            if m.len() < end {
                                m.resize(end, 0);
                            }
                            m[off as usize..end].copy_from_slice(&data);
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                }
                4 | 5 => {
                    let size = r.below(6000);
                    match fs.lookup(&dir, name).and_then(|mut f| fs.truncate(&mut f, size, T0)) {
                        Ok(()) => {
                            model.get_mut(&key).expect("truncate of a file the model lacks").resize(size as usize, 0);
                            Ok(())
                        }
                        Err(Error::NotFound) if !model.contains_key(&key) => Ok(()),
                        Err(e) => Err(e),
                    }
                }
                6 => match fs.unlink(&dir, name) {
                    Ok(()) => {
                        assert!(model.remove(&key).is_some(), "unlink of a file the model lacks");
                        Ok(())
                    }
                    Err(Error::NotFound) if !model.contains_key(&key) => Ok(()),
                    Err(e) => Err(e),
                },
                7 => {
                    let to = NAMES[r.below(NAMES.len() as u64) as usize];
                    let to_key = (in_sub, to.to_string());
                    match fs.rename(&dir, name, &dir, to) {
                        Ok(_) => {
                            let v = model.remove(&key).expect("rename of a file the model lacks");
                            model.insert(to_key, v);
                            Ok(())
                        }
                        Err(Error::NotFound) if !model.contains_key(&key) => Ok(()),
                        Err(e) => Err(e),
                    }
                }
                _ => match fs.lookup(&dir, name).and_then(|f| fs.read_all(&f, 1 << 20)) {
                    Ok(v) => {
                        if !lying {
                            assert_eq!(Some(&v), model.get(&key), "{kind:?} session {session}: {key:?} differs");
                        }
                        Ok(())
                    }
                    Err(Error::NotFound) if !model.contains_key(&key) => Ok(()),
                    Err(e) => Err(e),
                },
            };
            if let Err(e) = res {
                assert!(lying, "{kind:?} session {session}: {key:?}: {e:?} on an honest disk");
                if e == Error::ReadOnly {
                    went_ro = true;
                }
            }
        }
        if !lying {
            for ((in_sub, name), want) in &model {
                let dir = if *in_sub { sub_e.clone().unwrap() } else { root.clone() };
                let f = fs.lookup(&dir, name).unwrap();
                assert_eq!(&fs.read_all(&f, 1 << 20).unwrap(), want, "{kind:?} session {session}: {name}");
            }
            if session % 32 == 1 {
                let rep = fs.check().expect("check");
                assert!(rep.is_clean(), "{kind:?} session {session}: {rep:#?}");
            }
        }
        let _ = fs.sync();
        let _ = fs.unmount();
        if lying {
            st.lying += 1;
            if went_ro {
                st.lying_ro += 1;
            }
            restore(&disk, snapshot, &sent_lbas);
            model = model_before.unwrap();
        } else {
            check_sentinel(&disk, &sent_lbas, kind, session);
        }
    }
}

fn check_sentinel(disk: &Shared, lbas: &[u64], kind: FatType, session: usize) {
    let k = disk.0.borrow();
    for (i, &l) in lbas.iter().enumerate() {
        assert_eq!(
            k.d.blocks.get(&l).map(|b| **b),
            Some(pattern(i as u64)),
            "{kind:?} session {session}: the sentinel's sector {l} was written"
        );
    }
}

/// After a lying session: the sentinel untouched on the raw disk, then the disk as it was before.
fn restore(disk: &Shared, snapshot: Option<MemDev>, lbas: &[u64]) {
    let kind = FatType::Fat32;
    check_sentinel(disk, lbas, kind, 0);
    let mut k = disk.0.borrow_mut();
    if let Some(s) = snapshot {
        k.d = s;
    }
    k.at = None;
    k.change.clear();
}

#[test]
fn c190_14_model_and_sentinel_with_a_device_that_changes_between_reads() {
    let n = rounds(200_000);
    let t = Instant::now();
    let mut st = Stats { rounds: 0, sessions: 0, lying: 0, lying_ro: 0, remounts: 0 };
    // FAT32 with 512-byte clusters and 1,166 FAT sectors: more than the cache holds.
    let vols = [
        (FatType::Fat12, volume(FatType::Fat12, 2048, Some(1))),
        (FatType::Fat16, volume(FatType::Fat16, 32768, Some(4))),
        (FatType::Fat32, volume(FatType::Fat32, 150_000, Some(1))),
    ];
    for (i, (kind, d)) in vols.into_iter().enumerate() {
        if kind == FatType::Fat32 {
            let g = Fs::mount(d.clone(), Options { read_only: true, ..Options::default() }).unwrap().geometry().clone();
            assert!(g.fat_sectors as usize > SECTOR_CACHE);
        }
        let tk = Instant::now();
        run(kind, d, n / 3, 0x190C_0FFE_E000_0001 ^ (i as u64) << 40, &mut st);
        eprintln!("c190_14: {kind:?} {:?}", tk.elapsed());
    }
    eprintln!(
        "c190_14: {} rounds, {} sessions ({} mounts), {} with a changing device ({} went read-only), {:?}",
        st.rounds,
        st.sessions,
        st.remounts,
        st.lying,
        st.lying_ro,
        t.elapsed()
    );
    assert!(st.lying > 0 && st.lying_ro > 0);
}
