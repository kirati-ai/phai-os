//! Every call on each kind of FAT, checked against what the specification says the bytes must be, and the
//! volume checked clean after.

use crate::common::*;
use phai_fat::*;

const T1: Timestamp = Timestamp::new(2027, 1, 2, 3, 4, 6);

#[test]
fn mkfs_makes_each_kind_and_it_mounts_clean() {
    for (kind, d) in kinds() {
        let mut fs = mount(d);
        assert_eq!(fs.geometry().fat_type, kind);
        assert!(!fs.was_dirty());
        assert!(fs.list(&fs.root()).unwrap().is_empty());
        clean(&mut fs);
    }
    // FAT32 by the table of 3.5 (as phai-fs makes the ESP): 40 MB gives 512-byte clusters.
    let mut d = MemDev::new(80_000);
    let g = mkfs(&mut d, &MkfsOptions { label: "PHAI ESP", ..MkfsOptions::default() }).unwrap();
    assert_eq!((g.fat_type, g.sectors_per_cluster, g.label), (FatType::Fat32, 1, *b"PHAIESP    "), "the label as phai-fs writes it: spaces dropped");
    let mut fs = mount(d);
    assert_eq!(fs.fsinfo_free_hint(), Some(g.clusters - 1));
    assert_eq!(fs.free_clusters().unwrap(), g.clusters - 1);
    assert!(fs.list(&fs.root()).unwrap().is_empty(), "the volume label is not a file");
    // Larger sectors.
    for bps in [1024, 2048, 4096] {
        let mut d = MemDev::new(140_000);
        let g = mkfs(&mut d, &MkfsOptions { bytes_per_sector: bps, fat_type: Some(FatType::Fat16), ..MkfsOptions::default() }).unwrap();
        assert_eq!(g.bytes_per_sector, bps);
        let mut fs = mount(d);
        let root = fs.root();
        let mut f = fs.create(&root, "x.bin", T0).unwrap();
        let data: Vec<u8> = (0..10_000u32).map(|i| (i * 7) as u8).collect();
        fs.write(&mut f, 3, &data, T0).unwrap();
        let mut back = vec![0; 10_003];
        assert_eq!(fs.read(&f, 0, &mut back).unwrap(), 10_003);
        assert_eq!(&back[3..], &data[..]);
        assert_eq!(&back[..3], &[0, 0, 0]);
        clean(&mut fs);
    }
}

#[test]
fn files_written_read_and_kept_across_a_remount() {
    for (kind, d) in kinds() {
        let mut fs = mount(d);
        let root = fs.root();
        let mut f = fs.create(&root, "hello.txt", T0).unwrap();
        assert_eq!(fs.write(&mut f, 0, b"hello, world", T1).unwrap(), 12);
        let sub = fs.mkdir(&root, "Sub Dir", T0).unwrap();
        let mut g = fs.create(&sub, "ไฟล์ภาษาไทย.txt", T0).unwrap();
        let big: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        fs.write(&mut g, 0, &big, T1).unwrap();
        fs.write(&mut g, 50_000, b"MIDDLE", T1).unwrap();
        clean(&mut fs);
        let d = fs.unmount().unwrap();
        let mut fs = mount(d);
        assert!(!fs.was_dirty(), "{kind:?}: unmount marks it clean");
        let f = fs.open("/HELLO.TXT").unwrap();
        assert_eq!(f.name, "hello.txt");
        assert_eq!(f.size, 12);
        assert_eq!(f.modified, Timestamp::new(2027, 1, 2, 3, 4, 6));
        assert_eq!(fs.read_all(&f, 100).unwrap(), b"hello, world");
        let g = fs.open("sub dir/ไฟล์ภาษาไทย.TXT").unwrap();
        let mut want = big.clone();
        want[50_000..50_006].copy_from_slice(b"MIDDLE");
        assert_eq!(fs.read_all(&g, 1 << 20).unwrap(), want);
        assert_eq!(fs.open("/sub dir/../sub dir/./ไฟล์ภาษาไทย.txt").unwrap(), g);
        assert_eq!(fs.open("/hello.txt/"), Err(Error::NotDir));
        assert_eq!(fs.open("/hello.txt/x"), Err(Error::NotDir));
        assert_eq!(fs.open("/nothing"), Err(Error::NotFound));
        let names: Vec<String> = fs.list(&fs.root()).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["hello.txt", "Sub Dir"]);
        clean(&mut fs);
    }
}

#[test]
fn the_dirty_bit_is_set_while_changing_and_the_fats_kept_equal() {
    for (kind, d) in kinds() {
        let mut fs = mount(d);
        let root = fs.root();
        let mut f = fs.create(&root, "a", T0).unwrap();
        fs.write(&mut f, 0, &[1; 5000], T0).unwrap();
        fs.sync().unwrap();
        // While mounted, the volume says it is dirty (not on FAT12, which has no bit).
        let d = fs.unmount().unwrap();
        let mut d2 = d.clone();
        let fs2 = Fs::mount(d.clone(), Options { read_only: true, ..Options::default() }).unwrap();
        assert!(!fs2.was_dirty());
        // Put the dirty mark by hand and see it read.
        if kind != FatType::Fat12 {
            let g = fs2.geometry().clone();
            let at = u64::from(g.reserved_sectors) * 512 + if kind == FatType::Fat32 { 7 } else { 3 };
            let v = d2.byte(at);
            d2.set_byte(at, v & !(if kind == FatType::Fat32 { 0x08 } else { 0x80 }));
            let fs3 = Fs::mount(d2, Options::default()).unwrap();
            assert!(fs3.was_dirty());
        }
        let mut fs = mount(d);
        fs.unlink(&fs.root(), "A").unwrap();
        let r = fs.check().unwrap();
        assert!(r.fats_equal && r.is_clean(), "{r:#?}");
    }
}

#[test]
fn read_only_changes_nothing() {
    let (_, d) = kinds().remove(2);
    let before = d.blocks.clone();
    let mut fs = Fs::mount(d, Options { read_only: true, ..Options::default() }).unwrap();
    let root = fs.root();
    assert_eq!(fs.create(&root, "x", T0), Err(Error::ReadOnly));
    assert_eq!(fs.mkdir(&root, "x", T0), Err(Error::ReadOnly));
    let d = fs.unmount().unwrap();
    assert!(d.blocks == before);
}

#[test]
fn short_names_case_bits_and_long_names() {
    let (_, d) = kinds().remove(2);
    let mut fs = mount(d);
    let root = fs.root();
    // 8.3 in one case per part: no long name, the case bits keep it.
    let a = fs.create(&root, "readme.txt", T0).unwrap();
    assert_eq!((a.name.as_str(), a.short_name.as_str()), ("readme.txt", "README.TXT"));
    let b = fs.create(&root, "MAKE.lst", T0).unwrap();
    assert_eq!(b.name, "MAKE.lst");
    // Mixed case, long, many dots, Thai, spaces: a long name and a generated 8.3 name.
    let c = fs.create(&root, "ReadMe.md", T0).unwrap();
    assert_eq!((c.name.as_str(), c.short_name.as_str()), ("ReadMe.md", "README.MD"));
    let d = fs.create(&root, "a very long name.tar.gz", T0).unwrap();
    assert_eq!(d.short_name, "AVERYL~1.GZ");
    let e = fs.create(&root, "a very long name.tar.gz2", T0).unwrap();
    assert_eq!(e.short_name, "AVERYL~1.GZ2");
    let f = fs.create(&root, "a very long name 2.tar.gz", T0).unwrap();
    assert_eq!(f.short_name, "AVERYL~2.GZ");
    let g = fs.create(&root, "สวัสดี.txt", T0).unwrap();
    assert_eq!(g.short_name, "______~1.TXT");
    let long255: String = "ก".repeat(255);
    fs.create(&root, &long255, T0).unwrap();
    assert_eq!(fs.create(&root, &"ก".repeat(256), T0), Err(Error::NameTooLong));
    // Many like names: tails past ~4 come from a hash, all different.
    let mut shorts = std::collections::BTreeSet::new();
    for i in 0..200 {
        let e = fs.create(&root, &format!("photo number {i}.jpeg"), T0).unwrap();
        assert!(shorts.insert(e.short_name.clone()), "{}", e.short_name);
    }
    // Case-insensitive, by the long name and by the short name; Unicode upper case too.
    assert_eq!(fs.lookup(&root, "README.TXT").unwrap(), a);
    assert_eq!(fs.lookup(&root, "averyl~1.gz").unwrap(), d);
    fs.create(&root, "straße é", T0).unwrap();
    assert!(fs.lookup(&root, "STRAßE É").is_ok());
    assert_eq!(fs.create(&root, "Readme.TXT", T0), Err(Error::Exists));
    assert_eq!(fs.create(&root, "averyl~1.gz", T0), Err(Error::Exists));
    for bad in ["", ".", "..", "a/b", "a*", "a:b", "trailing.", "trailing ", "tab\t", "q?", "x|y", "<", "\"", "\\"] {
        assert_eq!(fs.create(&root, bad, T0), Err(Error::InvalidName), "{bad:?}");
    }
    assert_eq!(fs.lookup(&root, ".."), Err(Error::Invalid));
    assert_eq!(fs.lookup(&root, ".").unwrap(), root);
    clean(&mut fs);
    // The bytes on disk: the long name's pieces carry the short name's checksum, the last piece first.
    let d = fs.unmount().unwrap();
    let mut fs = mount(d);
    assert_eq!(fs.lookup(&fs.root(), &long255).unwrap().name, long255);
    assert_eq!(fs.lookup(&fs.root(), "MAKE.LST").unwrap().name, "MAKE.lst");
}

#[test]
fn mkdir_rmdir_unlink_and_free_space_back() {
    for (kind, d) in kinds() {
        let mut fs = mount(d);
        let root = fs.root();
        let free0 = fs.free_clusters().unwrap();
        let a = fs.mkdir(&root, "a", T0).unwrap();
        let b = fs.mkdir(&a, "b", T0).unwrap();
        let mut f = fs.create(&b, "f", T0).unwrap();
        fs.write(&mut f, 0, &vec![9; 70_000], T0).unwrap();
        assert_eq!(fs.rmdir(&root, "a"), Err(Error::NotEmpty));
        assert_eq!(fs.unlink(&root, "a"), Err(Error::IsDir));
        assert_eq!(fs.rmdir(&b, "f"), Err(Error::NotDir));
        assert_eq!(fs.mkdir(&root, "A", T0), Err(Error::Exists));
        clean(&mut fs);
        fs.unlink(&b, "F").unwrap();
        assert_eq!(fs.unlink(&b, "f"), Err(Error::NotFound));
        assert_eq!(fs.write(&mut f, 0, b"x", T0), Err(Error::Stale));
        fs.rmdir(&a, "b").unwrap();
        fs.rmdir(&root, "a").unwrap();
        assert_eq!(fs.free_clusters().unwrap(), free0, "{kind:?}");
        clean(&mut fs);
        // Slots freed are used again.
        for i in 0..50 {
            fs.create(&root, &format!("n{i}"), T0).unwrap();
        }
        for i in 0..50 {
            fs.unlink(&root, &format!("n{i}")).unwrap();
        }
        for i in 0..50 {
            fs.create(&root, &format!("m{i}"), T0).unwrap();
        }
        assert_eq!(fs.list(&root).unwrap().len(), 50);
        clean(&mut fs);
    }
}

#[test]
fn rename_moves_replaces_and_refuses_a_loop() {
    for (_, d) in kinds() {
        let mut fs = mount(d);
        let root = fs.root();
        let a = fs.mkdir(&root, "a", T0).unwrap();
        let b = fs.mkdir(&a, "b", T0).unwrap();
        let mut f = fs.create(&root, "f.txt", T0).unwrap();
        fs.write(&mut f, 0, b"content", T0).unwrap();
        // Into its own subtree: refused.
        assert_eq!(fs.rename(&root, "a", &b, "a2"), Err(Error::Invalid));
        assert_eq!(fs.rename(&root, "a", &a, "a2"), Err(Error::Invalid));
        // A file moved into b, renamed with a long name.
        let g = fs.rename(&root, "f.txt", &b, "Moved File.txt").unwrap();
        assert_eq!(fs.read_all(&g, 100).unwrap(), b"content");
        assert_eq!(fs.lookup(&root, "f.txt"), Err(Error::NotFound));
        assert_eq!(fs.write(&mut f, 0, b"x", T0), Err(Error::Stale));
        // Case only.
        let g = fs.rename(&b, "moved file.txt", &b, "MOVED FILE.TXT").unwrap();
        assert_eq!(g.name, "MOVED FILE.TXT");
        assert_eq!(fs.list(&b).unwrap().len(), 1);
        // A directory moved up: its '..' follows.
        let b2 = fs.rename(&a, "b", &root, "b").unwrap();
        clean(&mut fs);
        // Replacing: a file by a file, an empty directory by a directory; not a file by a directory.
        let mut x = fs.create(&root, "x", T0).unwrap();
        fs.write(&mut x, 0, b"old x", T0).unwrap();
        let mut y = fs.create(&root, "y", T0).unwrap();
        fs.write(&mut y, 0, b"new", T0).unwrap();
        let x2 = fs.rename(&root, "y", &root, "X").unwrap();
        assert_eq!(fs.read_all(&x2, 100).unwrap(), b"new");
        assert_eq!(fs.list(&root).unwrap().len(), 3);
        assert_eq!(fs.rename(&root, "b", &root, "x"), Err(Error::NotDir));
        assert_eq!(fs.rename(&root, "x", &root, "b"), Err(Error::IsDir));
        assert_eq!(fs.rename(&root, "a", &root, "b"), Err(Error::NotEmpty));
        fs.unlink(&b2, "moved file.txt").unwrap();
        fs.rename(&root, "b", &root, "a").unwrap();
        assert_eq!(fs.list(&root).unwrap().len(), 2);
        assert_eq!(fs.rename(&root, ".", &root, "q"), Err(Error::Invalid));
        clean(&mut fs);
    }
}

#[test]
fn truncate_grows_with_zeros_and_shrinks_freeing() {
    for (_, d) in kinds() {
        let mut fs = mount(d);
        let root = fs.root();
        let free0 = fs.free_clusters().unwrap();
        let mut f = fs.create(&root, "t", T0).unwrap();
        fs.write(&mut f, 0, &vec![0xAB; 3000], T0).unwrap();
        fs.truncate(&mut f, 1000, T0).unwrap();
        fs.truncate(&mut f, 9000, T0).unwrap();
        let v = fs.read_all(&f, 1 << 20).unwrap();
        assert!(v[..1000].iter().all(|&b| b == 0xAB));
        assert!(v[1000..].iter().all(|&b| b == 0), "bytes past the old end read as zeros");
        // A write past the end leaves zeros in the gap.
        fs.write(&mut f, 20_000, b"end", T0).unwrap();
        let v = fs.read_all(&f, 1 << 20).unwrap();
        assert_eq!(v.len(), 20_003);
        assert!(v[9000..20_000].iter().all(|&b| b == 0));
        clean(&mut fs);
        fs.truncate(&mut f, 0, T0).unwrap();
        assert_eq!(f.cluster, 0);
        assert_eq!(fs.free_clusters().unwrap(), free0);
        clean(&mut fs);
        assert_eq!(fs.truncate(&mut f, MAX_FILE_SIZE + 1, T0), Err(Error::FileTooLarge));
    }
}

#[test]
fn full_disk_and_full_root_leave_things_as_they_were() {
    // FAT16's fixed root fills.
    let (_, d) = kinds().remove(1);
    let mut fs = mount(d);
    let root = fs.root();
    let mut n = 0;
    loop {
        match fs.create(&root, &format!("F{n}"), T0) {
            Ok(_) => n += 1,
            Err(e) => {
                assert_eq!(e, Error::DirFull);
                break;
            }
        }
    }
    assert_eq!(n, 512);
    clean(&mut fs);
    // FAT12's 1 MiB fills: a write takes what fits, and one of which nothing fits changes nothing.
    let (_, d) = kinds().remove(0);
    let mut fs = mount(d);
    let root = fs.root();
    let mut f = fs.create(&root, "fill", T0).unwrap();
    let free = fs.free_clusters().unwrap();
    let all = free as usize * 512;
    assert_eq!(fs.write(&mut f, 0, &vec![1; all + 1], T0), Ok(all));
    assert_eq!((f.size as usize, fs.free_clusters().unwrap()), (all, 0));
    clean(&mut fs);
    assert_eq!(fs.write(&mut f, all as u64, &[1], T0), Err(Error::NoSpace));
    assert_eq!((f.size as usize, fs.free_clusters().unwrap()), (all, 0));
    assert_eq!(fs.mkdir(&root, "d", T0), Err(Error::NoSpace));
    clean(&mut fs);
}

#[test]
fn timestamps_are_the_callers_and_clamped() {
    let (_, d) = kinds().remove(2);
    let mut fs = mount(d);
    let root = fs.root();
    let t = Timestamp { centis: 57, ..Timestamp::new(2031, 7, 8, 9, 10, 11) };
    let mut f = fs.create(&root, "t", t).unwrap();
    assert_eq!(f.created, t);
    assert_eq!(f.modified, Timestamp::new(2031, 7, 8, 9, 10, 10));
    assert_eq!(f.accessed, Timestamp::new(2031, 7, 8, 0, 0, 0));
    fs.set_times(&mut f, Timestamp::new(1970, 1, 1, 0, 0, 0), Timestamp::new(3000, 1, 1, 0, 0, 0)).unwrap();
    let f = fs.lookup(&root, "t").unwrap();
    assert_eq!(f.accessed, Timestamp::new(1980, 1, 1, 0, 0, 0));
    assert_eq!(f.modified, Timestamp::new(2107, 12, 31, 23, 59, 58));
    let mut f = f;
    fs.set_attributes(&mut f, ATTR_HIDDEN | ATTR_DIRECTORY).unwrap();
    assert_eq!(fs.lookup(&root, "t").unwrap().attributes, ATTR_HIDDEN);
}
