//! Orphans (a file unlinked while open lives until its last close, or until the next mount after a
//! power cut), root's reserved blocks, hashed directories kept hashed through changes (half-MD4 and TEA,
//! the checker walking the tree), and truncation from the right end of a deep extent tree.
use crate::common::*;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;


#[test]
fn unlinked_open_file_lives_until_last_close() {
    let mut fs = mount(fresh(32 << 20, &opts4k()));
    let before = fs.free_counts().unwrap();
    let f = fs.create(ROOT_INO, b"o", 0o644, 0, 0).unwrap();
    fs.write(f, 0, &data(3, 300_000)).unwrap();
    fs.open_ref(f).unwrap();
    fs.open_ref(f).unwrap();
    fs.unlink(ROOT_INO, b"o").unwrap();
    assert_eq!(fs.lookup(ROOT_INO, b"o"), Err(Error::NotFound));
    fs.sync().unwrap();
    assert_clean(&mut fs);
    // Still readable and writable through the open file.
    let mut buf = vec![0; 300_000];
    fs.read(f, 0, &mut buf).unwrap();
    assert_eq!(buf, data(3, 300_000));
    fs.write(f, 300_000, b"more").unwrap();
    fs.close_ref(f).unwrap();
    assert_eq!(fs.stat(f).unwrap().size, 300_004, "one open is left");
    fs.close_ref(f).unwrap();
    fs.sync().unwrap();
    assert_clean(&mut fs);
    assert_eq!(fs.free_counts().unwrap(), before);
    assert_eq!(fs.close_ref(f), Err(Error::Invalid));
    // Three orphans at once, the power cut before any close: all freed at the next mount.
    let mut ids = Vec::new();
    for k in 0..3u8 {
        let n = [b'p', b'0' + k];
        let f = fs.create(ROOT_INO, &n, 0o644, 0, 0).unwrap();
        fs.write(f, 0, &data(k as u64 + 9, 50_000)).unwrap();
        fs.open_ref(f).unwrap();
        fs.unlink(ROOT_INO, &n).unwrap();
        ids.push(f);
    }
    // The middle one closed: taken out of the middle of the list.
    fs.close_ref(ids[1]).unwrap();
    fs.sync().unwrap();
    assert_clean(&mut fs);
    let dev = fs.into_device(); // the power goes
    let mut fs = mount(dev);
    assert_eq!(fs.orphans_processed(), 2);
    assert_clean(&mut fs);
    assert_eq!(fs.free_counts().unwrap(), before);
    // A read-only mount leaves them for the next read-write one.
    let dev = fs.unmount().unwrap();
    let mut fs = mount_ro(dev);
    assert_eq!(fs.orphans_processed(), 0);
    assert_clean(&mut fs);
}

#[test]
fn a_bad_orphan_list_is_refused_not_followed() {
    let mut fs = mount(fresh(32 << 20, &opts4k()));
    let a = fs.create(ROOT_INO, b"a", 0o644, 0, 0).unwrap();
    let b = fs.create(ROOT_INO, b"b", 0o644, 0, 0).unwrap();
    fs.open_ref(a).unwrap();
    fs.open_ref(b).unwrap();
    fs.unlink(ROOT_INO, b"a").unwrap();
    fs.unlink(ROOT_INO, b"b").unwrap();
    fs.sync().unwrap();
    let mut dev = fs.unmount().unwrap(); // closed by nobody: both stay orphans
    // a's "next" is b, now b's points back at a: a loop. Find b's inode in the table by its dtime == a.
    let mut sb = vec![0u8; 1024];
    dev.read_at(1024, &mut sb).unwrap();
    assert_eq!(u32::from_le_bytes(sb[0xE8..0xEC].try_into().unwrap()), b);
    let ro = Fs::mount(dev.clone(), MountOptions { time: T0, read_only: true, ..MountOptions::default() }).unwrap();
    drop(ro);
    // Make the loop through the public surface: a's dtime already names 0, so point the head at an inode
    // that is free: the mount must go read-only, not free a random inode.
    sb[0xE8..0xEC].copy_from_slice(&(a + 100).to_le_bytes());
    // Superblock checksum (metadata_csum): crc32c over 0..0x3FC, raw, ~ seed.
    let c = phai_ext4::crc::crc32c(!0, &sb[..0x3FC]);
    sb[0x3FC..].copy_from_slice(&c.to_le_bytes());
    dev.write_at(1024, &sb).unwrap();
    let fs = Fs::mount(dev, MountOptions { time: T0, ..MountOptions::default() }).unwrap();
    assert_eq!(fs.read_only_reason(), Some("the orphan list is corrupt"));
}

#[test]
fn reserved_blocks_are_root_s() {
    let mut fs = mount(fresh(16 << 20, &opts4k()));
    fs.set_caller(1000, 100, false);
    let f = fs.create(ROOT_INO, b"fill", 0o644, 1000, 100).unwrap();
    let chunk = vec![7u8; 1 << 20];
    let mut off = 0u64;
    let err = loop {
        match fs.write(f, off, &chunk) {
            Ok(n) => off += n as u64,
            Err(e) => break e,
        }
    };
    assert_eq!(err, Error::NoSpace);
    fs.sync().unwrap();
    assert_clean(&mut fs);
    let (free, _) = fs.free_counts().unwrap();
    let total = fs.blocks();
    assert!(free >= total / 20 - 64 && free <= total / 20 + 300, "free {free} of {total}: the 5 % kept");
    // A user of the reserved group may use them; so may root.
    fs.set_caller(1000, 0, false);
    let g = fs.create(ROOT_INO, b"g", 0o644, 0, 0).unwrap();
    fs.write(g, 0, &vec![1u8; 64 << 10]).unwrap();
    fs.set_caller(0, 0, false);
    fs.write(g, 64 << 10, &vec![1u8; 64 << 10]).unwrap();
    fs.set_caller(1000, 100, true);
    fs.write(g, 128 << 10, &vec![1u8; 64 << 10]).unwrap();
    fs.set_caller(1000, 100, false);
    assert_eq!(fs.write(f, off, &chunk), Err(Error::NoSpace));
    // Others still may free space.
    fs.truncate(f, 0).unwrap();
    fs.write(f, 0, &chunk).unwrap();
    fs.sync().unwrap();
    assert_clean(&mut fs);
}

fn hashed_case(o: MkfsOptions, size: u64, n: usize) {
    let mut fs = mount(fresh(size, &o));
    let d = fs.mkdir(ROOT_INO, b"big", 0o755, 0, 0).unwrap();
    let name = |k: usize| format!("f{k:06}-{}", "y".repeat(k % 50));
    for k in 0..n {
        fs.create(d, name(k).as_bytes(), 0o644, 0, 0).unwrap();
        if k == 200 {
            assert!(fs.is_hashed(d).unwrap(), "hashed once past one block");
        }
    }
    fs.sync().unwrap();
    assert_clean(&mut fs);
    // Change it: remove every third, add more, rename some across.
    for k in (0..n).step_by(3) {
        fs.unlink(d, name(k).as_bytes()).unwrap();
    }
    for k in n..n + n / 2 {
        fs.create(d, name(k).as_bytes(), 0o644, 0, 0).unwrap();
    }
    let e = fs.mkdir(ROOT_INO, b"e", 0o755, 0, 0).unwrap();
    for k in (1..n).step_by(11) {
        if k % 3 != 0 {
            fs.rename(d, name(k).as_bytes(), e, name(k).as_bytes()).unwrap();
        }
    }
    let sub = fs.mkdir(d, b"sub", 0o755, 0, 0).unwrap();
    fs.rename(d, b"sub", e, b"sub").unwrap(); // `..` in a hashed directory's root
    assert_eq!(fs.lookup(sub, b"..").unwrap(), e);
    assert!(fs.is_hashed(d).unwrap(), "still hashed after changes");
    fs.sync().unwrap();
    assert_clean(&mut fs);
    let dev = fs.unmount().unwrap();
    let mut fs = mount(dev);
    let mut want = 2 + 1;
    for k in 0..n + n / 2 {
        let there = k >= n || (k % 3 != 0 && !(k % 11 == 1 && k < n));
        assert_eq!(fs.lookup(d, name(k).as_bytes()).is_ok(), there, "{}", name(k));
        want += there as usize;
    }
    assert_eq!(fs.list(d).unwrap().len(), want - 1);
    // Empty it: a hashed directory can be emptied and removed.
    for k in 0..n + n / 2 {
        let _ = fs.unlink(d, name(k).as_bytes());
    }
    fs.rmdir(ROOT_INO, b"big").unwrap();
    fs.sync().unwrap();
    assert_clean(&mut fs);
}

#[test]
fn hashed_directories_stay_hashed_half_md4_and_tea() {
    // 1 KiB blocks: the root fills and grows a level of nodes, and nodes split.
    let k1 = MkfsOptions { block_size: 1024, inode_ratio: 1024, ..MkfsOptions::default() };
    let cases = [
        (MkfsOptions { hash_version: 1, ..k1.clone() }, 32 << 20, 4_000),
        (MkfsOptions { hash_version: 2, signed_hash: false, ..k1.clone() }, 32 << 20, 4_000),
        (MkfsOptions { hash_version: 2, metadata_csum: false, bit64: false, ..k1 }, 32 << 20, 4_000),
        (MkfsOptions { hash_version: 1, ..opts4k() }, 64 << 20, 3_000),
    ];
    each(&cases, |_, (o, size, n)| hashed_case(o.clone(), *size, *n));
}

#[test]
fn truncation_from_the_right_end_of_a_deep_tree() {
    let mut fs = mount(fresh(64 << 20, &opts1k()));
    let f = fs.create(ROOT_INO, b"sparse", 0o644, 0, 0).unwrap();
    // One block in every other: an extent each, a tree of depth 2 or more.
    for k in 0..6000u64 {
        fs.write(f, k * 2048, &[k as u8; 16]).unwrap();
    }
    assert!(fs.extent_depth(f).unwrap() >= 2);
    let mut size: u64 = 6000 * 2048;
    while size > 0 {
        size = size.saturating_sub(37 * 2048 + 5);
        fs.truncate(f, size).unwrap();
        if size % 7 == 0 || size < 50_000 {
            fs.sync().unwrap();
            assert_clean(&mut fs);
        }
    }
    fs.sync().unwrap();
    assert_clean(&mut fs);
    assert_eq!(fs.stat(f).unwrap().sectors, 0);
    // Shrinking a big file a block at a time costs per call what is cut, not the whole file.
    fs.write(f, 0, &vec![9u8; 4 << 20]).unwrap();
    let t = std::time::Instant::now();
    for k in (0..4096u64).rev() {
        fs.truncate(f, k * 1024).unwrap();
    }
    fs.sync().unwrap();
    assert_clean(&mut fs);
    eprintln!("4096 one-block truncations: {:?}", t.elapsed());
}

