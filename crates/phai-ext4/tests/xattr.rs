//! Extended attributes written: in the inode, in its block, shared by several; blocks a hostile disk may hold; power cuts.
//!
//! `tests/images/i128.img.gz` is a reference program's disk with inodes of 128 bytes (no room for attributes in them) and
//! without the feature that says there are any: e2fsprogs 1.47.2's
//! `mke2fs -t ext4 -b 1024 -I 128 -O ^metadata_csum,^64bit,^orphan_file,^metadata_csum_seed,^ext_attr IMAGE 8M`.
//!
//! With `PHAI_XATTR_OUT=DIR` the disks written here are kept for `e2fsck -fn`, the independent checker, which reads every
//! entry, its hash and its place, and counts who shares a block.
use crate::common::*;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;
use std::collections::BTreeMap;

const ACCESS: u8 = XATTR_ACL_ACCESS;
const DEFAULT: u8 = XATTR_ACL_DEFAULT;
const USER: u8 = 1;

fn i128() -> MemDevice {
    let gz = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/images/i128.img.gz")).unwrap();
    mem_from(&phai_gzip::gunzip(&gz, 8 << 20).unwrap())
}

/// The disks: 4 KiB blocks with checksums, 1 KiB without, and the reference one whose inodes hold none.
fn disks() -> [(&'static str, MemDevice); 3] {
    let d = |o| fresh(16 << 20, &MkfsOptions { inode_ratio: 8192, ..o });
    [("csum4k", d(opts4k())), ("plain1k", d(opts1k())), ("i128", i128())]
}

fn keep(name: &str, d: &mut MemDevice) {
    if let Ok(dir) = std::env::var("PHAI_XATTR_OUT") {
        std::fs::write(format!("{dir}/{name}.img"), img_bytes(d)).unwrap();
    }
}

fn set(fs: &mut Fs<impl BlockDevice>, i: u32, x: (u8, &[u8]), v: Option<&[u8]>) -> Result<bool> {
    fs.set_xattr(i, x.0, x.1, v, SetAttr::default())
}

fn sound(fs: &mut Fs<impl BlockDevice>) {
    fs.sync().unwrap();
    assert_clean(fs);
}

fn free(fs: &mut Fs<impl BlockDevice>) -> u64 {
    fs.sync().unwrap();
    fs.free_counts().unwrap().0
}

#[test]
fn attributes_are_kept_moved_and_taken_away() {
    for (name, d) in disks() {
        let mut fs = mount(d);
        let before = free(&mut fs);
        let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
        let g = fs.create(ROOT_INO, b"g", 0o644, 0, 0).unwrap();
        assert_eq!(set(&mut fs, f, (ACCESS, b""), None), Ok(false), "{name}");
        assert_eq!(set(&mut fs, f, (ACCESS, b""), Some(b"one")), Ok(false));
        assert_eq!(set(&mut fs, f, (USER, "ชื่อ".as_bytes()), Some(b"")), Ok(false));
        assert_eq!(set(&mut fs, f, (USER, b"long"), Some(&data(3, 700))), Ok(false));
        assert_eq!(set(&mut fs, f, (USER, b"b"), Some(&[7; 33])), Ok(false));
        assert_eq!(set(&mut fs, g, (USER, b"b"), Some(&[7; 300])), Ok(false));
        sound(&mut fs);
        // Longer: out of the inode into the block; shorter: back. What stands beside it stays.
        assert_eq!(set(&mut fs, f, (ACCESS, b""), Some(&[1; 90])), Ok(true));
        assert_eq!(fs.xattr(f, ACCESS, b""), Ok(Some(vec![1; 90])));
        assert_eq!(set(&mut fs, f, (ACCESS, b""), Some(&[2; 5])), Ok(true));
        assert_eq!(set(&mut fs, g, (USER, b"b"), None), Ok(true));
        assert_eq!(set(&mut fs, f, (USER, &[b'n'; 256]), Some(b"x")), Err(Error::NameTooLong));
        // More than a block, and more than is left of it: nothing is changed.
        let bs = fs.block_size() as usize;
        for n in [bs + 1, bs - 32 - 700] {
            assert_eq!(set(&mut fs, f, (USER, b"big"), Some(&vec![1; n])), Err(Error::NoSpace), "{name} {n}");
        }
        sound(&mut fs);
        let d = fs.unmount().unwrap();
        // Without the name that is not ASCII: e2fsck before 1.47.1 has its hash only as from signed bytes.
        if std::env::var_os("PHAI_XATTR_OUT").is_some() {
            let mut fs = mount(d.clone());
            set(&mut fs, f, (USER, "ชื่อ".as_bytes()), None).unwrap();
            keep(name, &mut fs.unmount().unwrap());
        }
        let mut fs = mount(d);
        for (x, v) in [((ACCESS, &b""[..]), vec![2; 5]), ((USER, "ชื่อ".as_bytes()), vec![]), ((USER, b"long"), data(3, 700)), ((USER, b"b"), vec![7; 33])] {
            assert_eq!(fs.xattr(f, x.0, x.1), Ok(Some(v)), "{name}");
        }
        assert_eq!(fs.xattr(g, USER, b"b"), Ok(None));
        assert_eq!(fs.xattr(f, DEFAULT, b""), Ok(None));
        fs.unlink(ROOT_INO, b"f").unwrap();
        fs.unlink(ROOT_INO, b"g").unwrap();
        sound(&mut fs);
        assert_eq!(free(&mut fs), before, "{name}: a block of attributes was lost");
    }
}

#[test]
fn a_change_of_the_mode_goes_with_its_acl() {
    let mut fs = mount(fresh(16 << 20, &opts4k()));
    let f = fs.create(ROOT_INO, b"f", 0o600, 0, 0).unwrap();
    let a = SetAttr { perm: Some(0o670), ..SetAttr::default() };
    assert_eq!(fs.set_xattr(f, ACCESS, b"", Some(&[1; 20]), a), Ok(false));
    assert_eq!(fs.stat(f).unwrap().mode & 0o7777, 0o670);
    let a = SetAttr { perm: Some(0o777), ..SetAttr::default() };
    assert_eq!(fs.set_xattr(f, ACCESS, b"", Some(&[1; 5000]), a), Err(Error::NoSpace));
    assert_eq!(fs.set_xattr(f, ACCESS, b"", Some(&[1; 4090]), a), Err(Error::NoSpace));
    assert_eq!(fs.stat(f).unwrap().mode & 0o7777, 0o670);
}

/// Directories made one in another, each with its parent's: one block for up to 1,024 of them, its own again when one changes.
#[test]
fn a_block_is_shared_by_those_made_alike() {
    for (name, d) in disks() {
        let mut fs = mount(d);
        let before = free(&mut fs);
        let v = data(9, 300);
        let x = [Xattr { index: ACCESS, name: b"", value: &v }, Xattr { index: DEFAULT, name: b"", value: &v }];
        let dir = NewInode { perm: 0o755, xattrs: &x, ..NewInode::of(FileType::Directory) };
        let top = fs.make(ROOT_INO, b"top", dir).unwrap();
        let used = before - free(&mut fs);
        assert_eq!(used, 2, "{name}: a directory and its attributes");
        let n = 1100;
        for k in 0..n {
            fs.make(top, format!("d{k:04}").as_bytes(), dir).unwrap();
        }
        sound(&mut fs);
        // Its own blocks (they grew), one for each made, and one more of attributes past the 1,024th sharer of the first,
        // then one for each: only the directory's own block is looked at.
        let own = fs.stat(top).unwrap().sectors * 512 / fs.block_size() as u64 - 1;
        let taken = before - free(&mut fs);
        assert_eq!(taken, own + 1 + n + (n - 1023), "{name}");
        let one = fs.lookup(top, b"d0001").unwrap();
        assert_eq!(set(&mut fs, one, (ACCESS, b""), Some(&[6; 300])), Ok(true));
        assert_eq!(fs.xattr(one, DEFAULT, b""), Ok(Some(v.clone())));
        for (dir, who) in [(top, &b"d0000"[..]), (ROOT_INO, b"top")] {
            let i = fs.lookup(dir, who).unwrap();
            assert_eq!(fs.xattr(i, ACCESS, b""), Ok(Some(v.clone())), "{name}: another's was changed");
        }
        sound(&mut fs);
        let mut d = fs.unmount().unwrap();
        keep(&format!("shared-{name}"), &mut d);
        let mut fs = mount(d);
        for k in 0..n {
            fs.rmdir(top, format!("d{k:04}").as_bytes()).unwrap();
        }
        fs.rmdir(ROOT_INO, b"top").unwrap();
        sound(&mut fs);
        assert_eq!(free(&mut fs), before, "{name}");
    }
}

#[test]
fn a_model_agrees() {
    for (name, d) in disks() {
        let mut fs = mount(d);
        let files: Vec<u32> = (0..6).map(|k| fs.create(ROOT_INO, format!("f{k}").as_bytes(), 0o644, 0, 0).unwrap()).collect();
        let mut model: Vec<BTreeMap<(u8, Vec<u8>), Vec<u8>>> = vec![BTreeMap::new(); files.len()];
        let mut r = Rng(0x9e37_79b9_7f4a_7c15);
        let (mut kept, mut full) = (0, 0);
        for step in 0..3000 {
            let k = r.below(6) as usize;
            let key = data(r.below(12) + 1, r.below(9) as usize).iter().map(|b| b'a' + b % 26).collect();
            let x: (u8, Vec<u8>) = (1 + r.below(7) as u8, key);
            if r.chance(3) {
                let had = set(&mut fs, files[k], (x.0, &x.1), None).unwrap();
                assert_eq!(had, model[k].remove(&x).is_some(), "{name} {step}");
            } else {
                let n = if r.chance(5) { r.below(1200) } else { r.below(60) } as usize;
                let v = data(step, n);
                match set(&mut fs, files[k], (x.0, &x.1), Some(&v)) {
                    Ok(had) => {
                        assert_eq!(had, model[k].insert(x, v).is_some());
                        kept += 1;
                    }
                    Err(e) => {
                        assert_eq!(e, Error::NoSpace);
                        full += 1;
                    }
                }
            }
            if step % 500 == 499 {
                sound(&mut fs);
                let mut d = fs.unmount().unwrap();
                keep(&format!("model-{name}"), &mut d);
                fs = mount(d);
            }
            for (x, v) in &model[k] {
                assert_eq!(fs.xattr(files[k], x.0, &x.1).unwrap().as_ref(), Some(v), "{name} {step}");
            }
        }
        assert!(kept > 150 && full > 50, "{name}: {kept} {full}");
    }
}

fn block_of(d: &mut MemDevice, bs: usize) -> usize {
    let b = img_bytes(d);
    // The last one found: the journal, which may have a copy, is before it or its copy does no harm (its log is empty).
    let at: Vec<usize> = (0..b.len()).step_by(bs).filter(|&o| b[o..o + 4] == [0, 0, 2, 0xEA]).collect();
    *at.last().unwrap()
}

/// What a disk may say in a block of attributes: each is an error for whoever changes them, nothing is changed after it, and
/// nothing is read from outside the block.
#[test]
fn a_block_that_makes_no_sense_is_refused() {
    let o = MkfsOptions { metadata_csum: false, ..opts4k() };
    let mut fs = mount(fresh(16 << 20, &o));
    let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
    // Entries at 32 (2, "", 200 bytes at 3896) and 48 (3, "", 200 bytes at 3696) of 16 bytes each.
    set(&mut fs, f, (ACCESS, b""), Some(&data(1, 200))).unwrap();
    set(&mut fs, f, (DEFAULT, b""), Some(&data(2, 200))).unwrap();
    let mut clean = fs.unmount().unwrap();
    let at = block_of(&mut clean, 4096);
    let mut whole = [0u8; 80];
    clean.read_at(at as u64, &mut whole).unwrap();
    assert_eq!((g16(&whole, 34), g16(&whole, 50)), (3896, 3696));
    let edits: [(&str, &[(usize, &[u8])]); 19] = [
        ("magic", &[(0, &[1])]),
        ("no references", &[(4, &[0])]),
        ("two blocks", &[(8, &[2])]),
        ("no block", &[(8, &[0])]),
        ("a value past the end", &[(34, &[0xFF, 0x0F])]),
        ("a value of 4 GiB less one", &[(40, &[0xFF; 4])]),
        ("a value from the header", &[(34, &[0, 0])]),
        ("a value over the entries", &[(34, &[40, 0])]),
        ("a value over the table's end", &[(34, &[64, 0])]),
        ("two values in one place", &[(50, &3896u16.to_le_bytes())]),
        ("two values a byte over", &[(50, &3697u16.to_le_bytes())]),
        ("a wrong hash", &[(44, &[1, 2, 3, 4])]),
        ("a value in an inode", &[(36, &[12])]),
        ("a name to the end", &[(48, &[255]), (64, &[1; 4])]),
        ("the same name twice", &[(49, &[2]), (60, &[0; 4])]),
        // No end: each entry's 16 bytes are filled with one more entry, of no value, to the block's last byte.
        ("no end", &[(32, &[])]),
        ("a hash of the block that is wrong is the block's", &[(12, &[9; 4])]),
        ("a kept hash of 0", &[(44, &[0; 4])]),
        ("references nobody has", &[(4, &[9])]),
    ];
    for (what, e) in edits {
        let mut d = clean.clone();
        for (off, b) in e {
            d.write_at((at + off) as u64, b).unwrap();
        }
        if what == "no end" {
            for k in (32..4096).step_by(16) {
                let mut b = [0u8; 16];
                b[1] = 1;
                d.write_at((at + k) as u64, &b).unwrap();
            }
        }
        let mut fs = mount(d);
        let sound = ["a hash of the block that is wrong is the block's", "a kept hash of 0", "references nobody has"].contains(&what);
        for index in [ACCESS, DEFAULT, USER] {
            let _ = fs.xattr(f, index, b"");
            let _ = fs.xattr(f, index, b"x");
        }
        let r = [set(&mut fs, f, (DEFAULT, b""), Some(&[3; 200])), set(&mut fs, f, (DEFAULT, b""), None)];
        if sound {
            assert_eq!(r, [Ok(true), Ok(true)], "{what}");
            if what == "references nobody has" {
                assert!(!fs.check().unwrap().is_clean(), "{what}: the checker did not count");
            }
            continue;
        }
        for r in r {
            assert!(matches!(r, Err(Error::Corrupt(_) | Error::Unsupported(_))), "{what}: {r:?}");
        }
        assert!(!fs.check().unwrap().is_clean(), "{what}: the checker did not see it");
        fs.sync().unwrap();
        assert_eq!(fs.stat(f).unwrap().sectors, 8, "{what}");
    }
    // A block that is the file system's own: not read as attributes, never written or freed.
    let mut b = [0u8; 4];
    clean.read_at(4096, &mut b).unwrap();
    let bitmap = u32::from_le_bytes(b);
    let raw = img_bytes(&mut clean);
    for (what, to) in [("a bitmap", bitmap), ("the superblock", 0), ("past the disk", 1 << 30)] {
        let mut d = clean.clone();
        let ptr = ((at / 4096) as u32).to_le_bytes();
        for o in (0..raw.len()).step_by(256).filter(|&o| raw[o + 0x68..o + 0x6C] == ptr && raw[o + 0x1A] == 1) {
            d.write_at(o as u64 + 0x68, &to.to_le_bytes()).unwrap();
        }
        let mut fs = mount(d);
        if to != 0 {
            assert!(matches!(fs.xattr(f, ACCESS, b""), Err(Error::Corrupt(_))), "{what}");
            assert!(matches!(fs.unlink(ROOT_INO, b"f"), Err(Error::Corrupt(_))), "{what}");
        }
    }
}

fn g16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

/// Random words put into the block and into the inode's own table, on a disk without checksums, where nothing
/// else says they are wrong. No panic, no hang, and what is refused changes nothing.
#[test]
fn random_words_in_the_tables_never_panic() {
    let o = MkfsOptions { metadata_csum: false, ..opts4k() };
    let mut fs = mount(fresh(16 << 20, &o));
    let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
    for k in 0..6u8 {
        set(&mut fs, f, (USER, &[b'a' + k; 5]), Some(&vec![k; 10 + 30 * k as usize])).unwrap();
    }
    let mut clean = fs.unmount().unwrap();
    let raw = img_bytes(&mut clean);
    let at = block_of(&mut clean, 4096);
    let inode = (0..raw.len()).step_by(256).filter(|&o| raw[o + 160..o + 164] == [0, 0, 2, 0xEA]).last().unwrap();
    let mut r = Rng(77);
    let plan: Vec<Vec<(u64, [u8; 2])>> = (0..rounds(1500))
        .map(|_| {
            (0..1 + r.below(3))
                .map(|_| {
                    let o = if r.chance(2) { inode as u64 + 128 + r.below(64) * 2 } else { at as u64 + r.below(100) * 2 };
                    (o, if r.chance(3) { [(r.below(64) * 4) as u8, 0] } else { (r.next() as u16).to_le_bytes() })
                })
                .collect()
        })
        .collect();
    let refused = each(&plan, |_, edits| {
        let mut d = clean.clone();
        for (o, b) in edits {
            d.write_at(*o, b).unwrap();
        }
        let Ok(mut fs) = Fs::mount(d, MountOptions { time: T0, ..MountOptions::default() }) else { return true };
        let mut refused = false;
        for k in 0..6u8 {
            let _ = fs.xattr(f, USER, &[b'a' + k; 5]);
            refused |= set(&mut fs, f, (USER, &[b'a' + k; 5]), Some(&[9; 77])).is_err();
        }
        let _ = fs.check();
        let _ = fs.unlink(ROOT_INO, b"f");
        let _ = fs.sync();
        let _ = fs.check();
        refused
    });
    let n = refused.iter().filter(|&&r| r).count();
    assert!(n > plan.len() / 3, "{n} of {} refused", plan.len());
}

/// The power goes after any write: a file is there with its ACL, or is not there; a mode is the one its ACL goes with.
#[test]
fn no_power_cut_leaves_a_file_without_its_acl() {
    let start = fresh(8 << 20, &MkfsOptions { journal_blocks: Some(1024), ..opts4k() });
    let mut rec = Rec { inner: start.clone(), log: Vec::new() };
    {
        let mut fs = mount(&mut rec);
        let x = [Xattr { index: ACCESS, name: b"", value: &[1; 400] }];
        for k in 0..3u8 {
            let name = [b'a' + k];
            let f = fs.make(ROOT_INO, &name, NewInode { perm: 0o640, xattrs: &x, ..NewInode::of(FileType::Regular) }).unwrap();
            fs.sync().unwrap();
            let a = SetAttr { perm: Some(0o660), ..SetAttr::default() };
            fs.set_xattr(f, ACCESS, b"", Some(&[2; 400]), a).unwrap();
            fs.sync().unwrap();
        }
    }
    let mut seen = [0; 3];
    let mut d = start;
    for e in &rec.log {
        let Ev::W(off, data) = e else { continue };
        d.write_at(*off, data).unwrap();
        let mut fs = mount(d.clone());
        sound(&mut fs);
        for k in 0..3u8 {
            let Ok(f) = fs.lookup(ROOT_INO, &[b'a' + k]) else {
                seen[0] += 1;
                continue;
            };
            let v = fs.xattr(f, ACCESS, b"").unwrap().expect("a file without the ACL it began with");
            let mode = fs.stat(f).unwrap().mode & 0o777;
            assert!((v[0], mode) == (1, 0o640) || (v[0], mode) == (2, 0o660), "{} {mode:o}", v[0]);
            seen[v[0] as usize] += 1;
        }
    }
    assert!(seen.iter().all(|&n| n > 5), "{seen:?}");
}
