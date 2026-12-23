//! The on-disk format: images made by the mkfs mount and check clean, features are refused or make the
//! mount read-only as they should, bad checksums are caught.
use crate::common::*;
use phai_ext4::*;

fn sb_edit(d: &mut MemDevice, f: impl FnOnce(&mut [u8])) {
    let mut sb = vec![0u8; 1024];
    d.read_at(1024, &mut sb).unwrap();
    f(&mut sb);
    let c = phai_ext4::crc::crc32c(!0, &sb[..0x3FC]);
    sb[0x3FC..0x400].copy_from_slice(&c.to_le_bytes());
    d.write_at(1024, &sb).unwrap();
}

#[test]
fn fresh_images_check_clean() {
    for (size, o) in [(64 << 20, opts4k()), (16 << 20, opts1k()), (300 << 20, opts4k()), (40 << 20, MkfsOptions1k_csum())] {
        let d = fresh(size, &o);
        let mut fs = mount(d);
        assert_eq!(fs.read_only_reason(), None);
        assert_clean(&mut fs);
        let names: Vec<Vec<u8>> = fs.list(ROOT_INO).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec![b".".to_vec(), b"..".to_vec(), b"lost+found".to_vec()]);
        let lf = fs.lookup(ROOT_INO, b"lost+found").unwrap();
        assert_eq!(lf, 11);
        assert_eq!(fs.stat(lf).unwrap().kind, FileType::Directory);
        let d = fs.unmount().unwrap();
        let mut fs = mount(d);
        assert_clean(&mut fs);
    }
}

#[allow(non_snake_case)]
fn MkfsOptions1k_csum() -> phai_ext4::mkfs::MkfsOptions {
    phai_ext4::mkfs::MkfsOptions { block_size: 1024, ..Default::default() }
}

#[test]
fn unknown_incompat_refuses() {
    let mut d = fresh(32 << 20, &opts4k());
    sb_edit(&mut d, |sb| sb[0x60] |= 0x10); // meta_bg
    assert!(matches!(Fs::mount(d.clone(), MountOptions::default()), Err(Error::Unsupported(_))));
    let mut d = fresh(32 << 20, &opts4k());
    sb_edit(&mut d, |sb| sb[0x62] |= 0x80); // inline_data (0x8000)
    assert!(matches!(Fs::mount(d, MountOptions::default()), Err(Error::Unsupported(_))));
}

#[test]
fn unknown_ro_compat_mounts_read_only() {
    let mut d = fresh(32 << 20, &opts4k());
    sb_edit(&mut d, |sb| sb[0x65] |= 0x01); // quota (0x100)
    let mut fs = mount(d);
    assert!(fs.read_only_reason().is_some());
    assert_eq!(fs.create(ROOT_INO, b"x", 0o644, 0, 0), Err(Error::ReadOnly));
    assert!(fs.lookup(ROOT_INO, b"lost+found").is_ok());
}

#[test]
fn bad_checksums_are_caught() {
    let mut d = fresh(32 << 20, &opts4k());
    let mut b = [0u8; 4];
    d.read_at(1024 + 0x3FC, &mut b).unwrap();
    b[0] ^= 1;
    d.write_at(1024 + 0x3FC, &b).unwrap();
    assert_eq!(Fs::mount(d, MountOptions::default()).err(), Some(Error::Corrupt("superblock checksum")));
    // A group descriptor's checksum.
    let mut d = fresh(32 << 20, &opts4k());
    let mut b = [0u8; 1];
    d.read_at(4096 + 0x0C, &mut b).unwrap();
    b[0] ^= 1;
    d.write_at(4096 + 0x0C, &b).unwrap();
    let fs = Fs::mount(d, MountOptions::default()).expect("opens read-only on bad gd checksum");
    assert_eq!(fs.read_only_reason(), Some("group descriptor checksum"));
}

#[test]
fn not_ext4_is_refused() {
    let d = MemDevice::new(8 << 20);
    assert!(matches!(Fs::mount(d, MountOptions::default()), Err(Error::Corrupt(_))));
    let d = MemDevice::new(100);
    assert!(Fs::mount(d, MountOptions::default()).is_err());
}

#[test]
fn errno_values() {
    assert_eq!(Error::NotFound.errno(), 2);
    assert_eq!(Error::NoSpace.errno(), 28);
    assert_eq!(Error::Corrupt("x").errno(), 117);
}
