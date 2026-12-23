//! Directories a disk may hold that ask too much of whoever reads them: names that are paths, more names than memory, one
//! block said to be thousands.
use crate::common::*;
use phai_ext4::*;
use std::collections::BTreeSet;

/// Every place `a` is on the disk becomes `b`.
fn swap(d: &mut MemDevice, a: &[u8], b: &[u8]) {
    let raw = img_bytes(d);
    let at: Vec<usize> = raw.windows(a.len()).enumerate().filter(|(_, w)| *w == a).map(|x| x.0).collect();
    assert!(!at.is_empty());
    for o in at {
        d.write_at(o as u64, b).unwrap();
    }
}

#[test]
fn a_name_that_is_a_path_is_a_broken_disk() {
    for to in [&b"../yz"[..], b"/etcz", b"QqX\0z"] {
        let mut fs = mount(fresh(16 << 20, &opts1k()));
        fs.create(ROOT_INO, b"QqXyz", 0o644, 0, 0).unwrap();
        let mut d = fs.unmount().unwrap();
        swap(&mut d, b"QqXyz", to);
        let mut fs = mount(d);
        assert!(matches!(fs.list(ROOT_INO), Err(Error::Corrupt(_))), "{to:?}");
        assert!(matches!(fs.lookup(ROOT_INO, b"other"), Err(Error::Corrupt(_))), "{to:?}");
        assert!(!fs.check().unwrap().is_clean());
    }
}

/// A disk without `dir_index`: its directories stay linear, and one past 1 MiB is no longer kept in memory whole.
#[test]
fn a_large_linear_directory_is_looked_through() {
    let mut d = fresh(64 << 20, &phai_ext4::mkfs::MkfsOptions { inode_ratio: 1 << 16, block_size: 4096, ..opts1k() });
    let mut b = [0u8; 4];
    d.read_at(1024 + 0x5C, &mut b).unwrap();
    d.write_at(1024 + 0x5C, &(u32::from_le_bytes(b) & !0x20).to_le_bytes()).unwrap();
    let mut fs = mount(d);
    let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
    let dir = fs.mkdir(ROOT_INO, b"d", 0o755, 0, 0).unwrap();
    let name = |k: usize| format!("{k:0>200}").into_bytes();
    let mut have = BTreeSet::new();
    let n = 5400;
    for k in 0..n {
        fs.link(dir, &name(k), f).unwrap();
        have.insert(name(k));
    }
    assert!(!fs.is_hashed(dir).unwrap());
    assert!(fs.stat(dir).unwrap().size > 1 << 20);
    assert_eq!(fs.link(dir, &name(n - 1), f), Err(Error::Exists));
    assert_eq!(fs.link(dir, &name(0), f), Err(Error::Exists));
    // Room made in the middle is used again: the directory does not grow.
    let size = fs.stat(dir).unwrap().size;
    for k in (0..n).step_by(50) {
        fs.unlink(dir, &name(k)).unwrap();
        have.remove(&name(k));
    }
    for k in n..n + 80 {
        fs.link(dir, &name(k), f).unwrap();
        have.insert(name(k));
    }
    assert_eq!(fs.stat(dir).unwrap().size, size);
    fs.rename(dir, &name(1), dir, &name(n + 90)).unwrap();
    have.remove(&name(1));
    have.insert(name(n + 90));
    assert_eq!(fs.lookup(dir, &name(1)), Err(Error::NotFound));
    fs.sync().unwrap();
    assert_clean(&mut fs);
    let mut fs = mount(fs.unmount().unwrap());
    let got: BTreeSet<Vec<u8>> = fs.list(dir).unwrap().into_iter().map(|e| e.name).filter(|n| n != b"." && n != b"..").collect();
    assert!(got == have);
    assert_eq!(fs.rmdir(ROOT_INO, b"d"), Err(Error::NotEmpty));
    for n in have {
        fs.unlink(dir, &n).unwrap();
    }
    fs.rmdir(ROOT_INO, b"d").unwrap();
    fs.sync().unwrap();
    assert_clean(&mut fs);
}

/// A directory that says it is larger than anyone looks through: each name is refused at once, before a block is read.
#[test]
fn a_name_is_not_looked_for_without_end() {
    let mut d = fresh(80 << 20, &opts1k());
    let mut b = [0u8; 4];
    d.read_at(2 * 1024 + 8, &mut b).unwrap();
    let root = u32::from_le_bytes(b) as u64 * 1024 + 256;
    for (size, want) in [(64u32 << 20, "directory blocks not contiguous"), ((64 << 20) + 1024, "")] {
        d.write_at(root + 4, &size.to_le_bytes()).unwrap();
        let mut fs = mount(d);
        let e = fs.lookup(ROOT_INO, b"x");
        if want.is_empty() {
            assert!(matches!(e, Err(Error::TooBig)), "{e:?}");
        } else {
            assert!(matches!(e, Err(Error::Corrupt(w)) if w == want), "{e:?}");
        }
        d = fs.unmount().unwrap();
    }
}

/// A reading stops after the blocks it was given, wherever that is, and goes on to the same names.
#[test]
fn a_reading_in_parts_gives_every_name_once() {
    let mut fs = mount(fresh(16 << 20, &opts1k()));
    let d = fs.mkdir(ROOT_INO, b"d", 0o755, 0, 0).unwrap();
    for k in 0..700 {
        fs.create(d, format!("name-{k:04}").as_bytes(), 0o644, 0, 0).unwrap();
    }
    // The index spreads the names over its blocks by their hashes: few are left, so that some blocks have none.
    for k in 3..698 {
        fs.unlink(d, format!("name-{k:04}").as_bytes()).unwrap();
    }
    let whole: Vec<_> = fs.list(d).unwrap().into_iter().map(|e| e.name).collect();
    let (mut got, mut pos, mut empty) = (Vec::new(), 0, 0);
    loop {
        let mut blocks = 1;
        let (v, next) = fs.readdir_within(d, pos, 5, &mut blocks).unwrap();
        empty += usize::from(v.is_empty());
        got.extend(v.into_iter().map(|e| e.name));
        match next {
            Some(p) => assert!(std::mem::replace(&mut pos, p) < p || blocks == 1),
            None => break,
        }
    }
    assert_eq!(got, whole);
    assert!(empty > 0, "no part was without names: nothing was tried");
}
