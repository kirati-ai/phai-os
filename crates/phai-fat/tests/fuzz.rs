//! Random calls against a model, and images changed at random. A deterministic xorshift generator;
//! PHAI_FUZZ_ROUNDS gives the number of calls (default 20,000) and of changed images (a tenth).
//!
//! - Calls: create, write, truncate, unlink, mkdir, rmdir and rename with names of every kind (8.3 in each
//!   case, long, Thai, names that differ only in case) on FAT12, FAT16 and FAT32; every answer is the one the
//!   model expects, every read gives the model's bytes, the volume is checked clean every 250 calls and
//!   mounted again every 1,000.
//! - Images: a populated volume with bytes of its boot sector, FSInfo, FATs, directories and first data
//!   changed, sometimes with the device failing part way; mounted, walked, read, changed and checked. Nothing
//!   may panic or hang.


use std::collections::BTreeMap;

use crate::common::*;
use phai_fat::*;

const NAMES: [&str; 14] = [
    "a", "A.TXT", "readme.txt", "ReadMe.TXT", "Long File Name.data", "long file name.DATA", "ไฟล์.txt",
    "x y z", "MANY.DOTS.IN.IT", "b~1", "เอกสาร ปี 2569 ฉบับที่ 1 (แก้ไข).docx", "Ü.txt", "ü.TXT", "z",
];

#[derive(Clone, Debug)]
enum Node {
    File(String, Vec<u8>),
    Dir,
}

fn key(s: &str) -> String {
    s.to_uppercase()
}

fn dir_of(fs: &mut Fs<MemDev>, i: usize) -> Entry {
    match i {
        0 => fs.root(),
        1 => fs.open("D1").unwrap(),
        _ => fs.open("d1/Dir Two").unwrap(),
    }
}

fn run_ops(kind: FatType, d: MemDev, rounds: usize, seed: u64) {
    let mut r = Rng(seed);
    let mut fs = mount(d);
    let root = fs.root();
    let d1 = fs.mkdir(&root, "d1", T0).unwrap();
    fs.mkdir(&d1, "Dir Two", T0).unwrap();
    let mut model: [BTreeMap<String, Node>; 3] = Default::default();
    model[0].insert(key("d1"), Node::Dir);
    model[1].insert(key("Dir Two"), Node::Dir);
    let fixed = |di: usize, k: &str| (di == 0 && k == "D1") || (di == 1 && k == "DIR TWO");
    for round in 0..rounds {
        let di = r.below(3) as usize;
        let name = NAMES[r.below(NAMES.len() as u64) as usize];
        let k = key(name);
        if fixed(di, &k) {
            continue;
        }
        let dir = dir_of(&mut fs, di);
        let have = model[di].get(&k).cloned();
        match r.below(9) {
            0 | 1 => {
                let res = fs.create(&dir, name, T0);
                match (&have, res) {
                    (Some(_), Err(Error::Exists)) => {}
                    (None, Ok(e)) => {
                        assert_eq!(e.name, name);
                        model[di].insert(k, Node::File(name.into(), Vec::new()));
                    }
                    (None, Err(Error::NoSpace | Error::DirFull)) => {}
                    (h, res) => panic!("round {round}: create {name} with {h:?}: {res:?}"),
                }
            }
            2 | 3 => {
                let Some(Node::File(n, mut data)) = have else { continue };
                let mut f = fs.lookup(&dir, name).unwrap();
                assert_eq!(f.name, n);
                let off = r.below(data.len() as u64 + 3000) as usize;
                let len = r.below(6000) as usize;
                let bytes: Vec<u8> = (0..len).map(|_| r.next() as u8).collect();
                match fs.write(&mut f, off as u64, &bytes, T0) {
                    Ok(w) => {
                        assert_eq!(w, len);
                        if len > 0 {
                            if data.len() < off + len {
                                data.resize(off + len, 0);
                            }
                            data[off..off + len].copy_from_slice(&bytes);
                        }
                        model[di].insert(k, Node::File(n, data));
                    }
                    Err(Error::NoSpace) => {
                        // A gap before `off` may have been filled with zeros before space ran out.
                        if off > data.len() {
                            let g = fs.lookup(&dir, name).unwrap();
                            data.resize(g.size as usize, 0);
                            model[di].insert(k, Node::File(n, data));
                        }
                    }
                    Err(e) => panic!("round {round}: write {name}: {e:?}"),
                }
            }
            4 => {
                let Some(Node::File(n, mut data)) = have else { continue };
                let mut f = fs.lookup(&dir, name).unwrap();
                let size = r.below(data.len() as u64 * 2 + 2000) as usize;
                match fs.truncate(&mut f, size as u64, T0) {
                    Ok(()) => {
                        data.resize(size, 0);
                        model[di].insert(k, Node::File(n, data));
                    }
                    Err(Error::NoSpace) => {}
                    Err(e) => panic!("round {round}: truncate {name}: {e:?}"),
                }
            }
            5 => {
                let res = fs.unlink(&dir, name);
                match (&have, res) {
                    (None, Err(Error::NotFound)) => {}
                    (Some(Node::Dir), Err(Error::IsDir)) => {}
                    (Some(Node::File(..)), Ok(())) => {
                        model[di].remove(&k);
                    }
                    (h, res) => panic!("round {round}: unlink {name} with {h:?}: {res:?}"),
                }
            }
            6 => {
                if di == 2 && r.chance(2) {
                    let res = fs.rmdir(&dir, name);
                    match (&have, res) {
                        (None, Err(Error::NotFound)) => {}
                        (Some(Node::File(..)), Err(Error::NotDir)) => {}
                        (Some(Node::Dir), Ok(())) => {
                            model[di].remove(&k);
                        }
                        (h, res) => panic!("round {round}: rmdir {name} with {h:?}: {res:?}"),
                    }
                } else {
                    let res = fs.mkdir(&dir, name, T0);
                    match (&have, res) {
                        (Some(_), Err(Error::Exists)) => {}
                        (None, Ok(_)) => {
                            model[di].insert(k, Node::Dir);
                        }
                        (None, Err(Error::NoSpace | Error::DirFull)) => {}
                        (h, res) => panic!("round {round}: mkdir {name} with {h:?}: {res:?}"),
                    }
                }
            }
            7 => {
                let tj = r.below(3) as usize;
                let to = NAMES[r.below(NAMES.len() as u64) as usize];
                let tk = key(to);
                if fixed(tj, &tk) {
                    continue;
                }
                let Some(Node::File(_, data)) = have else { continue };
                let tdir = dir_of(&mut fs, tj);
                let there = model[tj].get(&tk).cloned();
                let same = di == tj && k == tk;
                let res = fs.rename(&dir, name, &tdir, to);
                match (&there, res) {
                    (Some(Node::Dir), Err(Error::IsDir)) if !same => {}
                    (_, Ok(e)) => {
                        assert_eq!(e.name, to);
                        model[di].remove(&k);
                        model[tj].insert(tk, Node::File(to.into(), data));
                    }
                    (_, Err(Error::NoSpace | Error::DirFull)) => {}
                    (t, res) => panic!("round {round}: rename {name} to {to} over {t:?}: {res:?}"),
                }
            }
            _ => {
                // Read a file at a random place and compare.
                let Some(Node::File(n, data)) = have else { continue };
                let f = fs.lookup(&dir, name).unwrap();
                assert_eq!((f.name.as_str(), f.size as usize), (n.as_str(), data.len()), "round {round}");
                let off = r.below(data.len() as u64 + 10) as usize;
                let mut buf = vec![0u8; r.below(9000) as usize];
                let got = fs.read(&f, off as u64, &mut buf).unwrap();
                let want = data.len().saturating_sub(off).min(buf.len());
                assert_eq!(got, want);
                if got > 0 {
                    assert_eq!(&buf[..got], &data[off..off + got], "round {round}: {name}");
                }
            }
        }
        if round % 250 == 249 {
            let rep = fs.check().unwrap();
            assert!(rep.is_clean(), "{kind:?} round {round}: {rep:#?}");
        }
        if round % 1000 == 999 {
            let d = fs.unmount().unwrap();
            fs = mount(d);
            assert!(!fs.was_dirty());
            for (i, m) in model.iter().enumerate() {
                let dir = dir_of(&mut fs, i);
                let mut list: Vec<String> = fs.list(&dir).unwrap().into_iter().map(|e| key(&e.name)).collect();
                list.sort();
                let want: Vec<String> = m.keys().cloned().collect();
                assert_eq!(list, want, "{kind:?} round {round} dir {i}");
            }
        }
    }
    clean(&mut fs);
}

#[test]
fn random_calls_agree_with_the_model() {
    let n = rounds(20_000);
    for (i, (kind, d)) in kinds().into_iter().enumerate() {
        run_ops(kind, d, n / 3, 0x9E37_79B9_7F4A_7C15 ^ (i as u64 + 1));
    }
}

/// A populated image of each kind, and the bytes worth changing (everything before the first data clusters
/// and a little after).
fn populated() -> Vec<(MemDev, u64)> {
    let mut out = Vec::new();
    for (_, d) in kinds() {
        let mut fs = mount(d);
        let root = fs.root();
        let a = fs.mkdir(&root, "Folder A", T0).unwrap();
        let b = fs.mkdir(&a, "b", T0).unwrap();
        for (i, n) in NAMES.iter().enumerate() {
            let dir = [&root, &a, &b][i % 3];
            if let Ok(mut f) = fs.create(dir, n, T0) {
                let len = (i * 997) % 5000;
                fs.write(&mut f, 0, &vec![i as u8; len], T0).unwrap();
            }
        }
        let g = fs.geometry().clone();
        let span = (u64::from(g.first_data_sector) + 40 * u64::from(g.sectors_per_cluster)) * 512;
        out.push((fs.unmount().unwrap(), span));
    }
    out
}

fn walk(fs: &mut Fs<MemDev>, dir: &Entry, depth: u32, budget: &mut u32) {
    if depth > 8 {
        return;
    }
    let mut pos = 0;
    while *budget > 0 {
        *budget -= 1;
        let Ok(Some((e, next))) = fs.read_dir(dir, pos) else { return };
        pos = next;
        if e.is_dir() {
            walk(fs, &e, depth + 1, budget);
        } else {
            let mut buf = vec![0u8; 70_000];
            let _ = fs.read(&e, 0, &mut buf);
            let _ = fs.lookup(dir, &e.name);
        }
    }
}

#[test]
fn changed_images_never_panic() {
    let n = (rounds(20_000) / 10).max(1);
    let bases = populated();
    let mut r = Rng(0xD1B5_4A32_D192_ED03);
    let mut mounted = 0;
    for round in 0..n {
        let (base, span) = &bases[round % bases.len()];
        let mut d = base.clone();
        for _ in 0..1 + r.below(8) {
            let at = if r.chance(4) { r.below(512) } else { r.below(*span) };
            let v = match r.below(4) {
                0 => 0,
                1 => 0xFF,
                _ => r.next() as u8,
            };
            d.set_byte(at, v);
        }
        if r.chance(10) {
            d.fail_after = Some(r.below(200));
        }
        let Ok(mut fs) = Fs::mount(d, Options::default()) else { continue };
        mounted += 1;
        let root = fs.root();
        let mut budget = 300;
        walk(&mut fs, &root, 0, &mut budget);
        for _ in 0..6 {
            let name = NAMES[r.below(NAMES.len() as u64) as usize];
            let _ = match r.below(6) {
                0 => fs.create(&root, name, T0).map(|_| ()),
                1 => fs.unlink(&root, name),
                2 => fs.mkdir(&root, name, T0).map(|_| ()),
                3 => fs.rename(&root, name, &root, NAMES[r.below(NAMES.len() as u64) as usize]).map(|_| ()),
                4 => fs.lookup(&root, name).and_then(|mut f| fs.write(&mut f, r.below(9000), &[5; 3000], T0).map(|_| ())),
                _ => fs.open("Folder A/b").and_then(|d| fs.rmdir(&d, name)),
            };
        }
        let _ = fs.check();
        let _ = fs.unmount();
    }
    println!("{n} changed images, {mounted} mounted");
    assert!(mounted > n / 4);
}
