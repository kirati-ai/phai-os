//! Review L31: the super block a journal's replay brings is asked all that the disk's own was, before a block is written home.
use crate::common::*;
use phai_ext4::crc::crc32c;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;

const RO_COMPAT: usize = 0x64;
const ORPHAN_FILE: usize = 0x280;

/// A clean disk whose journal holds one transaction: the super block's block, with `change` made in it.
fn with_super(o: &MkfsOptions, change: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let mut fs = mount(fresh(16 << 20, o));
    let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
    fs.write(f, 0, b"a person's").unwrap();
    let mut img = img_bytes(&mut fs.unmount().unwrap());
    let bs = geo(&img).bs;
    let home = 1024 / bs;
    let mut b = img[home * bs..(home + 1) * bs].to_vec();
    let sb = &mut b[1024 % bs..][..1024];
    change(sb);
    if l32(sb, RO_COMPAT) & 0x400 != 0 {
        let c = crc32c(!0, &sb[..0x3FC]);
        pl32(sb, 0x3FC, c);
    }
    write_log(&mut img, &[Txn { copies: vec![(home as u64, b)], revokes: vec![] }]);
    img
}
fn disks() -> [MkfsOptions; 2] {
    [MkfsOptions { orphan_file: true, ..opts1k() }, MkfsOptions { orphan_file: true, ..opts4k() }]
}

#[test]
fn a_replayed_super_block_that_may_not_be_written_is_only_read() {
    let feature = "a ro_compat feature this kernel does not keep";
    let own = "the orphan file's inode is one of the file system's own";
    for o in disks() {
        let or = |v: u32| move |sb: &mut [u8]| { let was = l32(sb, RO_COMPAT); pl32(sb, RO_COMPAT, was | v) };
        let of = |v: u32| move |sb: &mut [u8]| pl32(sb, ORPHAN_FILE, v);
        for (what, img, why) in [
            ("quota", with_super(&o, or(0x100)), feature),
            ("project", with_super(&o, or(0x2000)), feature),
            ("a bit nobody knows", with_super(&o, or(1 << 31)), feature),
            ("no orphan file", with_super(&o, of(0)), "orphan_file feature enabled without an orphan file inode"),
            ("the root", with_super(&o, of(ROOT_INO)), own),
            ("the journal", with_super(&o, of(8)), own),
        ] {
            let mut d = mem_from(&img);
            let mut fs = mount(&mut d);
            assert_eq!(fs.read_only_reason(), Some(why), "{what}");
            assert!(fs.create(ROOT_INO, b"g", 0o644, 0, 0).is_err(), "{what}");
            let f = fs.lookup(ROOT_INO, b"f").unwrap();
            let mut b = [0; 10];
            assert_eq!((fs.read(f, 0, &mut b), &b), (Ok(10), b"a person's"), "{what}");
            fs.unmount().unwrap();
            assert!(img_bytes(&mut d) == img, "{what}: the disk was written");
        }
    }
}

/// A transaction changes no size and no place: neither the inodes' size, nor the descriptors', nor the first inode for files.
#[test]
fn a_replayed_super_block_with_another_geometry_is_refused() {
    for o in disks() {
        for (what, at, v) in [
            ("inode size", 0x58, 512),
            ("first inode", 0x54, 13),
            ("descriptor size", 0xFE, 128),
        ] {
            let img = with_super(&MkfsOptions { bit64: true, ..o.clone() }, |sb| pl16(sb, at, v));
            let mut d = mem_from(&img);
            let r = Fs::mount(&mut d, MountOptions { time: T0, ..MountOptions::default() }).map(|_| ());
            assert_eq!(r, Err(Error::Corrupt("journal replay changed the geometry")), "{what}");
            assert!(img_bytes(&mut d) == img, "{what}: the disk was written");
        }
    }
}

/// What a transaction does change is taken, and the disk is written as before.
#[test]
fn a_replayed_super_block_as_linux_writes_it_is_taken() {
    for o in disks() {
        let img = with_super(&o, |sb| {
            pl16(sb, 0x34, 77); // the count of mounts
            let was = l32(sb, RO_COMPAT);
            pl32(sb, RO_COMPAT, was | 0x2); // the first file past 2 GiB
        });
        let mut d = mem_from(&img);
        let mut fs = mount(&mut d);
        assert_eq!((fs.read_only_reason(), fs.replayed_blocks()), (None, 1));
        fs.create(ROOT_INO, b"g", 0o644, 0, 0).unwrap();
        fs.unmount().unwrap();
        let after = img_bytes(&mut d);
        assert_eq!((l16(&after, 1024 + 0x34), l32(&after, 1024 + RO_COMPAT) & 2), (78, 2));
        assert_clean(&mut mount(&mut d));
    }
}
