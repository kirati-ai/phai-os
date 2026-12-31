//! Volumes in memory, looked at by a reader written apart from the crate's own (`look`): every cluster has one owner and is marked, every
//! checksum is right, whatever was done and wherever the stick was pulled out.

use phai_exfat::{BlockDevice, Error, Fs, IoError, MkfsOptions, Options, Time, mkfs};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Inner {
    b: Vec<u8>,
    /// Writes since the start, and where each flush was.
    log: Option<(Vec<(u64, Vec<u8>)>, Vec<usize>)>,
    dead: bool,
}

#[derive(Clone, Default)]
struct Mem(Arc<Mutex<Inner>>);

impl BlockDevice for Mem {
    fn size(&self) -> u64 {
        self.0.lock().unwrap().b.len() as u64
    }
    fn read(&mut self, at: u64, buf: &mut [u8]) -> Result<(), IoError> {
        assert!(at % 512 == 0 && buf.len() % 512 == 0, "whole sectors: {at} {}", buf.len());
        let m = self.0.lock().unwrap();
        if m.dead {
            return Err(IoError);
        }
        buf.copy_from_slice(m.b.get(at as usize..at as usize + buf.len()).ok_or(IoError)?);
        Ok(())
    }
    fn write(&mut self, at: u64, data: &[u8]) -> Result<(), IoError> {
        assert!(at % 512 == 0 && data.len() % 512 == 0, "whole sectors: {at} {}", data.len());
        let mut m = self.0.lock().unwrap();
        if m.dead {
            return Err(IoError);
        }
        m.b.get_mut(at as usize..at as usize + data.len()).ok_or(IoError)?.copy_from_slice(data);
        if let Some(l) = &mut m.log {
            l.0.push((at, data.to_vec()));
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), IoError> {
        let mut m = self.0.lock().unwrap();
        if let Some(l) = &mut m.log {
            l.1.push(l.0.len());
        }
        if m.dead { Err(IoError) } else { Ok(()) }
    }
}

fn new(mib: usize, cluster: u32) -> Mem {
    let mut m = Mem::default();
    m.0.lock().unwrap().b = vec![0xA5; mib << 20];
    mkfs(&mut m, &MkfsOptions { label: "แท่งไผ่", serial: 7, cluster, hidden: 0 }).unwrap();
    m
}

fn open(m: &Mem) -> Fs<Mem> {
    Fs::mount(m.clone(), Options { read_only: false, minutes_east: 420 }).unwrap()
}

fn rd<const N: usize>(b: &[u8], at: usize) -> u64 {
    b[at..at + N].iter().rev().fold(0, |v, &x| v << 8 | u64::from(x))
}

/// The files of a volume with their bytes (None: a folder), after every rule was looked at. `pulled`: clusters nobody owns are borne.
fn look(b: &[u8], pulled: bool) -> Result<BTreeMap<String, Option<Vec<u8>>>, String> {
    let sum32 = |b: &[u8], skip: bool| b.iter().enumerate().filter(|(i, _)| !(skip && [106, 107, 112].contains(i))).fold(0u32, |c, (_, &x)| c.rotate_right(1).wrapping_add(x.into()));
    for region in [0, 512 * 12] {
        let r = &b[region..region + 512 * 12];
        if r[512 * 11..].chunks(4).any(|c| rd::<4>(c, 0) != u64::from(sum32(&r[..512 * 11], true))) {
            return Err("boot checksum".into());
        }
    }
    let cl = 512usize << b[109];
    let (fat, heap, n, root) = (rd::<4>(b, 80) as usize * 512, rd::<4>(b, 88) as usize * 512, rd::<4>(b, 92) as usize, rd::<4>(b, 96) as u32);
    let mut owner: BTreeMap<u32, String> = BTreeMap::new();
    let mut clusters = |first: u32, row: bool, size: Option<u64>, who: &str| -> Result<Vec<u32>, String> {
        let mut v = vec![];
        let mut c = first;
        let need = size.map(|s| s.div_ceil(cl as u64) as usize);
        while need.is_none_or(|k| v.len() < k) {
            if c < 2 || c as usize >= n + 2 {
                return Err(format!("{who}: cluster {c}"));
            }
            if let Some(o) = owner.insert(c, who.into()) {
                return Err(format!("cluster {c} is {o}'s and {who}'s"));
            }
            v.push(c);
            let next = if row { c + 1 } else { rd::<4>(b, fat + c as usize * 4) as u32 };
            if next == u32::MAX {
                break;
            }
            c = next;
        }
        if need.is_some_and(|k| k != v.len()) {
            return Err(format!("{who}: {} clusters, not {need:?}", v.len()));
        }
        Ok(v)
    };
    let bytes = |v: &[u32]| v.iter().flat_map(|&c| b[heap + (c as usize - 2) * cl..][..cl].iter().copied()).collect::<Vec<u8>>();
    let mut all = BTreeMap::new();
    let mut firsts = std::collections::BTreeSet::new();
    let mut bits = vec![];
    let mut todo = vec![(String::new(), clusters(root, false, None, "/")?)];
    while let Some((path, v)) = todo.pop() {
        let d = bytes(&v);
        let mut i = 0;
        while i < d.len() && d[i] != 0 {
            let e = &d[i..i + 32];
            i += 32;
            match e[0] {
                0x81 => bits = bytes(&clusters(rd::<4>(e, 20) as u32, false, Some(rd::<8>(e, 24)), "bitmap")?),
                0x82 => {
                    let t = bytes(&clusters(rd::<4>(e, 20) as u32, false, Some(rd::<8>(e, 24)), "letters")?);
                    if u64::from(sum32(&t[..rd::<8>(e, 24) as usize], false)) != rd::<4>(e, 4) {
                        return Err("letters checksum".into());
                    }
                }
                0x83 => {}
                0x85 => {
                    let set = &d[i - 32..i + 32 * usize::from(e[1])];
                    let sum = set.iter().enumerate().filter(|(k, _)| *k != 2 && *k != 3).fold(0u16, |c, (_, &x)| c.rotate_right(1).wrapping_add(x.into()));
                    if u64::from(sum) != rd::<2>(set, 2) || set[32] != 0xC0 {
                        return Err(format!("{path}: a set's checksum"));
                    }
                    i += 32 * usize::from(e[1]);
                    let name: Vec<u16> = set[64..].chunks(32).flat_map(|c| c[2..].chunks(2).map(|u| rd::<2>(u, 0) as u16)).take(set[35].into()).collect();
                    let p = format!("{path}/{}", String::from_utf16(&name).unwrap());
                    let (first, size, valid) = (rd::<4>(set, 52) as u32, rd::<8>(set, 56), rd::<8>(set, 40));
                    if size > 0 && !firsts.insert(first) && pulled {
                        continue;
                    }
                    let v = if size == 0 { vec![] } else { clusters(first, set[33] & 2 != 0, Some(size), &p)? };
                    if valid > size || (size == 0 && first != 0) {
                        return Err(format!("{p}: {valid} of {size} at {first}"));
                    }
                    if rd::<2>(set, 4) & 16 != 0 {
                        todo.push((p.clone(), v));
                        all.insert(p, None);
                    } else {
                        let mut b = bytes(&v);
                        b.truncate(size as usize);
                        b[valid as usize..].fill(0);
                        if all.insert(p.clone(), Some(b)).is_some() {
                            return Err(format!("{p} twice"));
                        }
                    }
                }
                t if t & 0x80 == 0 => {}
                t => return Err(format!("{path}: an entry {t:#x}")),
            }
        }
        if d[i.min(d.len())..].chunks(32).any(|e| e[0] != 0) {
            return Err(format!("{path}: something after the end mark"));
        }
    }
    for c in 0..n {
        let used = bits[c / 8] >> (c % 8) & 1 != 0;
        let owned = owner.contains_key(&(c as u32 + 2));
        if owned && !used || used && !owned && !pulled {
            return Err(format!("cluster {}: marked {used}, owned {owned}", c + 2));
        }
    }
    Ok(all)
}

struct Rng(u64);
impl Rng {
    fn n(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

type Model = BTreeMap<String, Option<Vec<u8>>>;

/// One change made to the volume and to the model of it, both answering the same.
fn step(f: &mut Fs<Mem>, m: &mut Model, r: &mut Rng, sizes: u64) {
    let folders: Vec<String> = std::iter::once(String::new()).chain(m.iter().filter(|x| x.1.is_none()).map(|x| x.0.clone())).collect();
    let any = |r: &mut Rng, m: &Model| m.keys().nth(r.n(m.len().max(1) as u64) as usize).cloned().unwrap_or("/none".into());
    let fresh = |r: &mut Rng| {
        let long = "ชื่อยาวๆ ".repeat(r.n(4) as usize);
        format!("{}/{long}f{}", folders[r.n(folders.len() as u64) as usize], r.n(40))
    };
    let t = Time(1_798_000_000);
    match r.n(10) {
        0 | 1 => {
            let p = fresh(r);
            let folder = r.n(4) == 0;
            let want = if m.contains_key(&p) { Err(Error::Exists) } else { Ok(()) };
            let got = f.create(&p, folder, t);
            if got == Err(Error::NoSpace) {
                return;
            }
            assert_eq!(got, want, "create {p}");
            if want.is_ok() {
                m.insert(p, if folder { None } else { Some(vec![]) });
            }
        }
        2..=5 => {
            let p = any(r, m);
            let data = vec![r.n(255) as u8 + 1; r.n(sizes) as usize + 1];
            match m.get_mut(&p) {
                Some(Some(b)) => {
                    let at = r.n(b.len() as u64 + 3000) as usize;
                    let end = at + data.len();
                    match f.write(&p, at as u64, &data, t) {
                        Ok(()) => {
                            b.resize(b.len().max(end), 0);
                            b[at..end].copy_from_slice(&data);
                        }
                        Err(e) => assert_eq!(e, Error::NoSpace),
                    }
                }
                x => assert_eq!(f.write(&p, 0, &data, t), Err(if x.is_some() { Error::IsADirectory } else { Error::NotFound })),
            }
        }
        6 => {
            let p = any(r, m);
            if let Some(Some(b)) = m.get_mut(&p) {
                let n = r.n(b.len() as u64 * 2 + 1);
                match f.truncate(&p, n, t) {
                    Ok(()) => b.resize(n as usize, 0),
                    Err(e) => assert_eq!(e, Error::NoSpace),
                }
            }
        }
        7 => {
            let p = any(r, m);
            let has = m.keys().any(|k| k.starts_with(&format!("{p}/")));
            match m.get(&p) {
                None => assert_eq!(f.unlink(&p), Err(Error::NotFound)),
                Some(None) => {
                    assert_eq!(f.unlink(&p), Err(Error::IsADirectory));
                    assert_eq!(f.rmdir(&p), if has { Err(Error::NotEmpty) } else { Ok(()) });
                    if !has {
                        m.remove(&p);
                    }
                }
                Some(Some(_)) => {
                    assert_eq!(f.rmdir(&p), Err(Error::NotADirectory));
                    f.unlink(&p).unwrap();
                    m.remove(&p);
                }
            }
        }
        8 => {
            let (a, b) = (any(r, m), if r.n(3) == 0 { any(r, m) } else { fresh(r) });
            let has = |p: &str| m.keys().any(|k| k.starts_with(&format!("{p}/")));
            let want = match (m.get(&a), m.get(&b)) {
                (None, _) => Err(Error::NotFound),
                _ if a == b => Ok(()),
                (Some(None), _) if b.starts_with(&format!("{a}/")) => Err(Error::Invalid),
                (Some(None), Some(Some(_))) => Err(Error::NotADirectory),
                (Some(None), Some(None)) if has(&b) => Err(Error::NotEmpty),
                (Some(Some(_)), Some(None)) => Err(Error::IsADirectory),
                _ => Ok(()),
            };
            let got = f.rename(&a, &b);
            if got == Err(Error::NoSpace) {
                return;
            }
            assert_eq!(got, want, "rename {a} {b}");
            if want.is_ok() && a != b {
                let under = format!("{a}/");
                let moved: Vec<String> = m.keys().filter(|k| **k == a || k.starts_with(&under)).cloned().collect();
                m.remove(&b);
                for k in moved {
                    let v = m.remove(&k).unwrap();
                    m.insert(format!("{b}{}", &k[a.len()..]), v);
                }
            }
        }
        _ => {
            let p = any(r, m);
            if let Some(Some(b)) = m.get(&p) {
                let at = r.n(b.len() as u64 + 10) as usize;
                let mut out = vec![7; 5000];
                let n = f.read(&p, at as u64, &mut out).unwrap();
                assert_eq!(&out[..n], &b[at.min(b.len())..b.len().min(at + 5000)]);
            }
        }
    }
}

#[test]
fn whatever_is_done_it_stays_right() {
    for (seed, mib, cluster, sizes) in [(1u64, 8, 4096u32, 20_000u64), (2, 4, 512, 9_000), (3, 2, 1024, 60_000), (4, 40, 32768, 200_000), (5, 1, 512, 3_000)] {
        let m = new(mib, cluster);
        let (mut r, mut model) = (Rng(seed * 0x9E37_79B9), Model::new());
        for round in 0..12 {
            let mut f = open(&m);
            assert_eq!(f.only_read(), None);
            assert!(!f.was_dirty());
            for _ in 0..150 {
                step(&mut f, &mut model, &mut r, sizes);
                if r.n(40) == 0 {
                    f.sync().unwrap();
                }
            }
            f.end().1.unwrap();
            let got = look(&m.0.lock().unwrap().b, false).unwrap_or_else(|e| panic!("seed {seed}, round {round}: {e}"));
            assert!(got == model, "seed {seed}, round {round}: other files than were made");
        }
    }
}

/// Pulled out at any write, those since the last flush on the stick in any part: what is there is whole.
#[test]
fn pulled_out_anywhere() {
    let rounds = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(10u32);
    let m = new(1, 512);
    let (mut r, mut model) = (Rng(99), Model::new());
    let mut f = open(&m);
    (0..150).for_each(|_| step(&mut f, &mut model, &mut r, 3000));
    f.sync().unwrap();
    let start = {
        let mut i = m.0.lock().unwrap();
        i.log = Some(Default::default());
        i.b.clone()
    };
    for _ in 0..rounds {
        (0..8).for_each(|_| step(&mut f, &mut model, &mut r, 3000));
        f.sync().unwrap();
    }
    let (writes, flushes) = m.0.lock().unwrap().log.take().unwrap();
    let (mut b, mut from) = (start, 0);
    for to in flushes {
        for _ in 0..3 {
            let mut cut = b.clone();
            for (at, d) in &writes[from..to] {
                if r.n(2) == 0 {
                    cut[*at as usize..*at as usize + d.len()].copy_from_slice(d);
                }
            }
            // Folders written in part may leave a name of two sectors in half, or one file under its old and its new name; never two files
            // on one cluster, nor one whose clusters are not there.
            if let Err(e) = look(&cut, true) {
                assert!(["a set's checksum", "an entry 0x", "after the end mark", " twice"].iter().any(|w| e.contains(w)), "{e}");
            }
            let again = Mem::default();
            again.0.lock().unwrap().b = cut;
            let mut f = open(&again);
            let _ = f.list("", 0, 1000).unwrap();
        }
        for (at, d) in &writes[from..to] {
            b[*at as usize..*at as usize + d.len()].copy_from_slice(d);
        }
        look(&b, true).unwrap();
        from = to;
    }
}

#[test]
fn a_folder_of_many_and_its_pieces() {
    let m = new(64, 4096);
    let mut f = open(&m);
    f.create("d", true, Time(0)).unwrap();
    let began = std::time::Instant::now();
    for i in 0..20_000 {
        f.create(&format!("d/file number {i}"), false, Time(1_798_000_000)).unwrap();
    }
    for i in (0..20_000).step_by(2) {
        f.unlink(&format!("d/file number {i}")).unwrap();
    }
    // Longer names than were deleted: no hole fits, and that is seen once, not each time.
    for i in 0..3000 {
        f.create(&format!("d/another with a name of more than thirty letters {i}"), false, Time(0)).unwrap();
    }
    assert!(began.elapsed().as_secs() < 20, "{:?}", began.elapsed());
    let (mut n, mut more) = (0, true);
    while more {
        let (some, m) = f.list("d", n, 256).unwrap();
        (n, more) = (n + some.len(), m);
    }
    assert_eq!(n, 13_000);
    f.end().1.unwrap();
    assert_eq!(look(&m.0.lock().unwrap().b, false).unwrap().len(), 13_001);
}

#[test]
fn names_times_and_the_label() {
    let m = new(8, 0);
    let mut f = open(&m);
    assert_eq!(f.label(), "แท่งไผ่");
    f.create("ReadMe.TXT", false, Time(1_798_000_001)).unwrap();
    assert_eq!(f.stat("readme.txt").unwrap().modified, Time(1_798_000_001));
    assert_eq!(f.create("README.txt", false, Time(0)), Err(Error::Exists));
    f.rename("readme.txt", "readme.txt").unwrap();
    assert_eq!(f.list("", 0, 9).unwrap().0[0].0, "readme.txt");
    for bad in ["a:b", "a*", "a?", "", "..", "x\u{1}", &"y".repeat(256)] {
        assert!(f.create(bad, false, Time(0)).is_err(), "{bad}");
    }
    f.create(&"ก".repeat(255), false, Time(0)).unwrap();
    f.touch("readme.txt", Time(1_000_000_000)).unwrap();
    f.end().1.unwrap();
    let mut f = open(&m);
    assert_eq!(f.stat("README.TXT").unwrap().modified, Time(1_000_000_000));
    assert_eq!(f.stat("nothing"), Err(Error::NotFound));
    assert_eq!(f.list("readme.txt", 0, 1), Err(Error::NotADirectory));
}

/// A stick that lies, or is gone: every call ends, in words, and none panics.
#[test]
fn broken_in_every_way() {
    let rounds = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(1500u64);
    let m = new(1, 512);
    let (mut r, mut model) = (Rng(5), Model::new());
    let mut f = open(&m);
    (0..250).for_each(|_| step(&mut f, &mut model, &mut r, 3000));
    f.end().1.unwrap();
    let whole = m.0.lock().unwrap().b.clone();
    let used: Vec<usize> = (0..whole.len()).filter(|&i| whole[i] != 0xA5 && whole[i] != 0).collect();
    let mut mounted = 0;
    for n in 0..rounds {
        let mut b = whole.clone();
        for _ in 0..=r.n(6) {
            let at = used[r.n(used.len() as u64) as usize];
            b[at] = if r.n(2) == 0 { r.n(256) as u8 } else { b[at] ^ 1 << r.n(8) };
        }
        // Checksums made right again, or nearly everything would end there.
        if n % 2 == 0 {
            heal(&mut b);
        }
        let x = Mem::default();
        x.0.lock().unwrap().b = b;
        let Ok(mut f) = Fs::mount(x.clone(), Options::default()) else { continue };
        mounted += 1;
        let t = Time(1);
        let mut todo = vec![String::new()];
        let mut out = [0u8; 4000];
        while let Some(p) = todo.pop() {
            if p.matches('/').count() > 40 {
                break;
            }
            for (name, i) in f.list(&p, 0, 200).map(|l| l.0).unwrap_or_default() {
                let q = format!("{p}/{name}");
                if i.folder {
                    todo.push(q.clone());
                }
                let _ = f.read(&q, r.n(4000), &mut out);
                match r.n(6) {
                    0 => drop(f.write(&q, r.n(9000), &[1; 700], t)),
                    1 => drop(f.unlink(&q)),
                    2 => drop(f.truncate(&q, r.n(20_000), t)),
                    3 => drop(f.rename(&q, &format!("/n{}", r.n(9)))),
                    4 => drop(f.create(&format!("{q}/x"), r.n(2) == 0, t)),
                    _ => drop(f.rmdir(&q)),
                }
            }
            if r.n(50) == 0 {
                x.0.lock().unwrap().dead = true;
            }
        }
        let _ = f.sync();
    }
    assert!(mounted > rounds / 4, "{mounted} of {rounds} were mounted");
}

fn heal(b: &mut [u8]) {
    let sum = b[..512 * 11].iter().enumerate().filter(|(i, _)| ![106, 107, 112].contains(i)).fold(0u32, |c, (_, &x)| c.rotate_right(1).wrapping_add(x.into()));
    b[512 * 11..512 * 12].chunks_exact_mut(4).for_each(|c| c.copy_from_slice(&sum.to_le_bytes()));
    let heap = rd::<4>(b, 88) as usize * 512;
    let mut i = heap;
    while i + 96 <= b.len() {
        let n = (usize::from(b[i + 1]) + 1) * 32;
        if b[i] == 0x85 && b[i + 32] == 0xC0 && i + n <= b.len() {
            let s = b[i..i + n].iter().enumerate().filter(|(k, _)| *k != 2 && *k != 3).fold(0u16, |c, (_, &x)| c.rotate_right(1).wrapping_add(x.into()));
            b[i + 2..i + 4].copy_from_slice(&s.to_le_bytes());
            i += n;
        } else {
            i += 32;
        }
    }
}

/// With PHAI_EXFAT_IMAGE=FILE, a volume another program made: filled by this crate, looked at, and left there for that program's own check.
/// A FILE that is not there is made by this crate's mkfs first.
#[test]
fn a_volume_of_another_program() {
    let Ok(path) = std::env::var("PHAI_EXFAT_IMAGE") else { return };
    let m = match std::fs::read(&path) {
        Ok(b) => Mem(Arc::new(Mutex::new(Inner { b, ..Default::default() }))),
        Err(_) => new(64, 0),
    };
    let mut f = open(&m);
    assert_eq!((f.only_read(), f.was_dirty()), (None, false));
    let (mut r, mut model) = (Rng(77), Model::new());
    for _ in 0..3000 {
        step(&mut f, &mut model, &mut r, 100_000);
    }
    f.end().1.unwrap();
    let b = &m.0.lock().unwrap().b;
    assert!(look(b, false).unwrap() == model);
    println!("{} files and folders, {:?}", model.len(), open(&Mem(Arc::new(Mutex::new(Inner { b: b.clone(), ..Default::default() })))).usage());
    std::fs::write(path, b).unwrap();
}
