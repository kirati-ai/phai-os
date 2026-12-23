//! Reading and writing: every call, checked by the crate's checker after each step and after a remount.
use crate::common::*;
use phai_ext4::*;

fn both() -> Vec<(u64, phai_ext4::mkfs::MkfsOptions)> {
    vec![(64 << 20, opts4k()), (16 << 20, opts1k())]
}

#[test]
fn files_dirs_links() {
    for (size, o) in both() {
        let mut fs = mount(fresh(size, &o));
        let a = fs.create(ROOT_INO, b"a.txt", 0o644, 1000, 100).unwrap();
        assert_eq!(fs.create(ROOT_INO, b"a.txt", 0o644, 0, 0), Err(Error::Exists));
        assert_eq!(fs.write(a, 0, b"hello ext4").unwrap(), 10);
        let mut buf = [0u8; 32];
        assert_eq!(fs.read(a, 0, &mut buf).unwrap(), 10);
        assert_eq!(&buf[..10], b"hello ext4");
        let st = fs.stat(a).unwrap();
        assert_eq!((st.size, st.uid, st.gid, st.mode & 0o7777, st.links), (10, 1000, 100, 0o644, 1));
        let d = fs.mkdir(ROOT_INO, b"dir", 0o755, 0, 0).unwrap();
        assert_eq!(fs.stat(ROOT_INO).unwrap().links, 4);
        let s = fs.symlink(d, b"short", b"../a.txt", 0, 0).unwrap();
        let long: Vec<u8> = (0..300).map(|i| b'a' + (i % 26) as u8).collect();
        let l = fs.symlink(d, b"long", &long, 0, 0).unwrap();
        assert_eq!(fs.readlink(s).unwrap(), b"../a.txt");
        assert_eq!(fs.readlink(l).unwrap(), long);
        fs.link(d, b"hard", a).unwrap();
        assert_eq!(fs.stat(a).unwrap().links, 2);
        let c = fs.mknod(d, b"null", FileType::CharDevice, 0o666, (1, 3), 0, 0).unwrap();
        assert_eq!(fs.stat(c).unwrap().rdev, (1, 3));
        let big = fs.mknod(d, b"big", FileType::BlockDevice, 0o660, (259, 70000), 0, 0).unwrap();
        assert_eq!(fs.stat(big).unwrap().rdev, (259, 70000));
        fs.mknod(d, b"fifo", FileType::Fifo, 0o600, (0, 0), 0, 0).unwrap();
        fs.sync().unwrap();
        assert_clean(&mut fs);
        // Rename within and across directories, over a file, a directory into another.
        fs.rename(ROOT_INO, b"a.txt", d, b"b.txt").unwrap();
        assert_eq!(fs.lookup(d, b"b.txt").unwrap(), a);
        assert_eq!(fs.lookup(ROOT_INO, b"a.txt"), Err(Error::NotFound));
        let e = fs.mkdir(ROOT_INO, b"e", 0o755, 0, 0).unwrap();
        fs.rename(ROOT_INO, b"e", d, b"e2").unwrap();
        assert_eq!(fs.lookup(e, b"..").unwrap(), d);
        assert_eq!(fs.rename(d, b"e2", e, b"x"), Err(Error::Invalid));
        assert_eq!(fs.rename(ROOT_INO, b"dir", e, b"x"), Err(Error::Invalid));
        let f2 = fs.create(d, b"other", 0o600, 0, 0).unwrap();
        fs.rename(d, b"other", d, b"hard").unwrap();
        assert_eq!(fs.lookup(d, b"hard").unwrap(), f2);
        assert_eq!(fs.stat(a).unwrap().links, 1);
        assert_eq!(fs.rename(d, b"hard", d, b"e2"), Err(Error::IsDir));
        fs.sync().unwrap();
        assert_clean(&mut fs);
        // Remove.
        assert_eq!(fs.rmdir(ROOT_INO, b"dir"), Err(Error::NotEmpty));
        assert_eq!(fs.unlink(d, b"e2"), Err(Error::IsDir));
        fs.rmdir(d, b"e2").unwrap();
        for n in [&b"b.txt"[..], b"hard", b"short", b"long", b"null", b"big", b"fifo"] {
            fs.unlink(d, n).unwrap();
        }
        fs.rmdir(ROOT_INO, b"dir").unwrap();
        assert_eq!(fs.stat(ROOT_INO).unwrap().links, 3);
        fs.sync().unwrap();
        assert_clean(&mut fs);
        let free = fs.free_counts().unwrap();
        let dev = fs.unmount().unwrap();
        let mut fs = mount(dev);
        assert_eq!(fs.free_counts().unwrap(), free);
        assert_clean(&mut fs);
        let fresh_free = mount(fresh(size, &o)).free_counts().unwrap();
        assert_eq!(free, fresh_free, "everything freed");
    }
}

#[test]
fn bad_names() {
    let mut fs = mount(fresh(32 << 20, &opts4k()));
    assert_eq!(fs.create(ROOT_INO, b"", 0o644, 0, 0), Err(Error::Invalid));
    assert_eq!(fs.create(ROOT_INO, b"a/b", 0o644, 0, 0), Err(Error::Invalid));
    assert_eq!(fs.create(ROOT_INO, &[b'x'; 256], 0o644, 0, 0), Err(Error::NameTooLong));
    assert!(fs.create(ROOT_INO, &[b'x'; 255], 0o644, 0, 0).is_ok());
    assert_eq!(fs.mkdir(ROOT_INO, b"..", 0o755, 0, 0), Err(Error::Exists));
    assert_eq!(fs.rmdir(ROOT_INO, b"."), Err(Error::Invalid));
    assert_eq!(fs.lookup(ROOT_INO, b"nope"), Err(Error::NotFound));
    let f = fs.lookup(ROOT_INO, &[b'x'; 255]).unwrap();
    assert_eq!(fs.lookup(f, b"x"), Err(Error::NotDir));
}

#[test]
fn write_read_holes_truncate() {
    for (size, o) in both() {
        let mut fs = mount(fresh(size, &o));
        let bs = fs.block_size() as u64;
        let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
        let body = data(7, 300_000);
        fs.write(f, 0, &body).unwrap();
        // A hole, then data far out.
        fs.write(f, 5_000_000, b"tail").unwrap();
        let mut got = vec![0u8; 300_000];
        fs.read(f, 0, &mut got).unwrap();
        assert_eq!(got, body);
        let mut hole = vec![1u8; 10_000];
        fs.read(f, 1_000_000, &mut hole).unwrap();
        assert!(hole.iter().all(|&b| b == 0));
        let mut t = [0u8; 10];
        assert_eq!(fs.read(f, 5_000_000, &mut t).unwrap(), 4);
        assert_eq!(&t[..4], b"tail");
        // Overwrite across a block edge.
        fs.write(f, bs - 3, b"XXXXXX").unwrap();
        let mut x = [0u8; 6];
        fs.read(f, bs - 3, &mut x).unwrap();
        assert_eq!(&x, b"XXXXXX");
        fs.sync().unwrap();
        assert_clean(&mut fs);
        // Shrink to a part block, grow again: zeros after the cut.
        fs.truncate(f, 1000).unwrap();
        fs.truncate(f, 2 * bs).unwrap();
        let mut z = vec![9u8; (2 * bs) as usize];
        fs.read(f, 0, &mut z).unwrap();
        assert_eq!(&z[..1000], &body[..1000]);
        assert!(z[1000..].iter().all(|&b| b == 0));
        assert_eq!(fs.stat(f).unwrap().size, 2 * bs);
        fs.sync().unwrap();
        assert_clean(&mut fs);
        fs.truncate(f, 0).unwrap();
        assert_eq!(fs.stat(f).unwrap().sectors, 0);
        fs.sync().unwrap();
        assert_clean(&mut fs);
        assert_eq!(fs.write(f, u64::MAX - 2, b"abc"), Err(Error::TooBig));
    }
}

#[test]
fn deep_extent_trees() {
    // Every other block written: as many extents as blocks, a tree of depth 2 on 1 KiB blocks.
    let mut fs = mount(fresh(32 << 20, &opts1k()));
    let f = fs.create(ROOT_INO, b"frag", 0o644, 0, 0).unwrap();
    let n = 2500u64;
    // Written backwards too, so inserts land in the middle of leaves.
    for k in (0..n).rev() {
        fs.write(f, k * 2 * 1024, &[(k % 251) as u8 + 1; 1024]).unwrap();
    }
    assert!(fs.extent_depth(f).unwrap() >= 2, "depth {}", fs.extent_depth(f).unwrap());
    fs.sync().unwrap();
    assert_clean(&mut fs);
    let dev = fs.unmount().unwrap();
    let mut fs = mount(dev);
    let mut b = [0u8; 1024];
    for k in 0..n {
        fs.read(f, k * 2048, &mut b).unwrap();
        assert!(b.iter().all(|&x| x == (k % 251) as u8 + 1), "block {k}");
        fs.read(f, k * 2048 + 1024, &mut b).unwrap();
        assert!(k == n - 1 || b.iter().all(|&x| x == 0));
    }
    fs.truncate(f, 1000 * 2048).unwrap();
    fs.sync().unwrap();
    assert_clean(&mut fs);
    fs.unlink(ROOT_INO, b"frag").unwrap();
    fs.sync().unwrap();
    assert_clean(&mut fs);
}

#[test]
fn hashed_directories_read_and_change() {
    let one_k = phai_ext4::mkfs::MkfsOptions { inode_ratio: 2048, ..opts1k() };
    let one_k_unsigned = phai_ext4::mkfs::MkfsOptions { block_size: 1024, signed_hash: false, inode_ratio: 2048, ..Default::default() };
    for (size, o) in [(64 << 20, opts4k()), (16 << 20, one_k), (16 << 20, one_k_unsigned)] {
        let mut fs = mount(fresh(size, &o));
        let d = fs.mkdir(ROOT_INO, b"big", 0o755, 0, 0).unwrap();
        let n = if o.block_size == 1024 { 3000 } else { 2000 };
        for k in 0..n {
            fs.create(d, format!("name-{k:05}-{}", "x".repeat(k % 40)).as_bytes(), 0o644, 0, 0).unwrap();
        }
        fs.make_hashed(d).unwrap();
        fs.sync().unwrap();
        assert_clean(&mut fs);
        // Read through the index after a remount (no name index in memory).
        let dev = fs.unmount().unwrap();
        let mut fs = mount(dev);
        for k in (0..n).step_by(7) {
            let name = format!("name-{k:05}-{}", "x".repeat(k % 40));
            assert!(fs.lookup(d, name.as_bytes()).is_ok(), "{name}");
        }
        assert_eq!(fs.lookup(d, b"missing"), Err(Error::NotFound));
        assert_eq!(fs.list(d).unwrap().len(), n + 2);
        // A change makes it linear again, still whole.
        fs.create(d, b"new", 0o644, 0, 0).unwrap();
        fs.unlink(d, b"name-00003-xxx").unwrap();
        fs.sync().unwrap();
        assert_clean(&mut fs);
        assert_eq!(fs.list(d).unwrap().len(), n + 2);
    }
}

#[test]
fn setattr_and_times() {
    let mut fs = mount(fresh(32 << 20, &opts4k()));
    let f = fs.create(ROOT_INO, b"t", 0o600, 0, 0).unwrap();
    fs.set_time(Time::new(5_000_000_000, 123)); // past 2038
    fs.setattr(f, SetAttr { perm: Some(0o4755), uid: Some(70000), gid: Some(80000), atime: Some(Time::new(-5, 7)), mtime: None }).unwrap();
    let st = fs.stat(f).unwrap();
    assert_eq!(st.mode, 0o104755);
    assert_eq!((st.uid, st.gid), (70000, 80000));
    assert_eq!(st.atime, Time::new(-5, 7));
    assert_eq!(st.ctime, Time::new(5_000_000_000, 123));
}

#[test]
fn full_disk_leaves_nothing_half_done() {
    let mut fs = mount(fresh(16 << 20, &opts1k()));
    let f = fs.create(ROOT_INO, b"fill", 0o644, 0, 0).unwrap();
    let chunk = vec![0xAB; 1 << 20];
    let mut off = 0u64;
    loop {
        match fs.write(f, off, &chunk) {
            // The last takes what fits (write(2)).
            Ok(n) => off += n as u64,
            Err(Error::NoSpace) => break,
            Err(e) => panic!("{e:?}"),
        }
    }
    fs.sync().unwrap();
    assert_clean(&mut fs);
    // A failed write changes nothing: the size is what the last one that wrote left; hardly a block is free.
    assert_eq!(fs.stat(f).unwrap().size, off);
    assert!(fs.counts().unwrap().free < 8, "{:?}", fs.counts());
    // Truncating a full disk needs no block.
    fs.truncate(f, 0).unwrap();
    fs.sync().unwrap();
    assert_clean(&mut fs);
}

#[test]
fn unwritten_extents_read_as_zeros_and_convert_on_write() {
    // Linux's fallocate leaves unwritten extents; this crate never makes them, so one is made by hand:
    // a file of 3 blocks whose single extent gets the unwritten mark (a plain image: no checksum to mend).
    let mut fs = mount(fresh(16 << 20, &opts1k()));
    let f = fs.create(ROOT_INO, b"u", 0o644, 0, 0).unwrap();
    fs.write(f, 0, &[7u8; 3072]).unwrap();
    let mut dev = fs.unmount().unwrap();
    let mut gd = [0u8; 32];
    dev.read_at(2 * 1024, &mut gd).unwrap(); // group 0's descriptor: block 2 on 1 KiB blocks
    let itable = u32::from_le_bytes(gd[8..12].try_into().unwrap()) as u64;
    let at = itable * 1024 + (f as u64 - 1) * 256 + 0x28 + 12 + 4; // first extent's ee_len
    let mut len = [0u8; 2];
    dev.read_at(at, &mut len).unwrap();
    assert_eq!(u16::from_le_bytes(len), 3);
    dev.write_at(at, &(3u16 + 32768).to_le_bytes()).unwrap();
    let mut fs = mount(dev);
    let mut b = vec![1u8; 3072];
    fs.read(f, 0, &mut b).unwrap();
    assert!(b.iter().all(|&x| x == 0), "unwritten reads as zeros");
    fs.write(f, 1024 + 10, b"mid").unwrap();
    fs.read(f, 0, &mut b).unwrap();
    assert!(b[..1034].iter().all(|&x| x == 0));
    assert_eq!(&b[1034..1037], b"mid");
    assert!(b[1037..].iter().all(|&x| x == 0));
    fs.sync().unwrap();
    assert_clean(&mut fs);
    let dev = fs.unmount().unwrap();
    let mut fs = mount(dev);
    fs.read(f, 0, &mut b).unwrap();
    assert_eq!(&b[1034..1037], b"mid");
    assert!(b[2048..].iter().all(|&x| x == 0));
}
