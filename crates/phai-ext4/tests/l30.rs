//! Review L30: no name, no orphan and no super block leads a person to the file system's own inodes.
use crate::common::*;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;

fn opts() -> MkfsOptions {
    MkfsOptions { orphan_file: true, ..opts1k() }
}
/// Where inode `ino` of the first group lies.
fn inode_at(img: &[u8], ino: u32) -> usize {
    let isz = l16(img, 1024 + 0x58) as usize;
    geo(img).jino_off - 7 * isz + (ino as usize - 1) * isz
}
/// A disk with the file `f`, and that file's number.
fn disk() -> (Vec<u8>, u32) {
    let mut fs = mount(fresh(16 << 20, &opts()));
    let f = fs.create(ROOT_INO, b"f", 0o666, 1000, 1000).unwrap();
    fs.write(f, 0, b"a person's").unwrap();
    (img_bytes(&mut fs.unmount().unwrap()), f)
}
fn orphan_file(img: &[u8]) -> u32 {
    l32(img, 1024 + 0x280)
}

#[test]
fn a_name_for_the_file_system_s_own_inode_leads_nowhere() {
    let (img, f) = disk();
    let of = orphan_file(&img);
    assert_eq!(of, 12);
    // Its record in the root's first block.
    let root = l32(&img, inode_at(&img, ROOT_INO) + 0x28 + 20) as usize * 1024;
    let rec = (root..root + 1024).step_by(4).find(|&o| l32(&img, o) == f && img[o + 6] == 1 && img[o + 8] == b'f').unwrap();
    for own in [1, 3, 7, 8, 10, of] {
        let mut img = img.clone();
        pl32(&mut img, rec, own);
        // As a person would have it: a file of theirs, open to all.
        let at = inode_at(&img, own);
        for (o, v) in [(0, 0o100666), (2, 1000), (0x18, 1000), (0x1A, 1)] {
            pl16(&mut img, at + o, v);
        }
        let mut fs = mount(mem_from(&img));
        assert_eq!(fs.read_only_reason(), None);
        let no = Error::Corrupt("a name for the file system's own inode");
        let mut b = [7; 1024];
        assert_eq!(fs.lookup(ROOT_INO, b"f"), Ok(own));
        assert_eq!(fs.stat(own).map(|_| ()), Err(no), "{own}");
        assert_eq!(fs.read(own, 0, &mut b), Err(no), "{own}");
        assert_eq!(fs.write(own, 1024, &b), Err(no), "{own}");
        assert_eq!(fs.truncate(own, 0), Err(no), "{own}");
        assert_eq!(fs.open_ref(own), Err(no), "{own}");
        assert_eq!(fs.generation(own), Ok(None), "{own}");
        assert_eq!(fs.link(ROOT_INO, b"g", own), Err(no), "{own}");
        assert_eq!(fs.setattr(own, SetAttr { perm: Some(0o777), ..SetAttr::default() }), Err(no), "{own}");
        assert_eq!(fs.unlink(ROOT_INO, b"f"), Err(no), "{own}");
        // The rest goes on, the journal and the orphan file with it.
        let g = fs.create(ROOT_INO, b"g", 0o644, 0, 0).unwrap();
        fs.open_ref(g).unwrap();
        fs.unlink(ROOT_INO, b"g").unwrap();
        fs.sync().unwrap();
        let mut d = fs.into_device();
        let fs = mount(&mut d);
        assert_eq!((fs.read_only_reason(), fs.orphans_processed()), (None, 1), "{own}");
    }
}

/// The super block's own list names the file system's inodes: none is freed.
#[test]
fn the_file_system_s_own_inodes_are_no_orphans() {
    let (img, _) = disk();
    let of = orphan_file(&img);
    for own in [ROOT_INO, 8, of] {
        let mut img = img.clone();
        pl32(&mut img, 1024 + 0xE8, own);
        let mut fs = mount(mem_from(&img));
        assert_eq!((fs.read_only_reason(), fs.orphans_processed()), (Some("the orphan list is corrupt"), 0), "{own}");
        assert!(fs.stat(ROOT_INO).is_ok());
    }
}

/// The super block says the journal, or the root, is the orphan file.
#[test]
fn the_orphan_file_is_none_of_the_others() {
    let (img, f) = disk();
    for own in [ROOT_INO, 8, 10] {
        let mut img = img.clone();
        pl32(&mut img, 1024 + 0x280, own);
        let mut fs = mount(mem_from(&img));
        assert_eq!(fs.read_only_reason(), Some("the orphan file's inode is one of the file system's own"), "{own}");
        let mut b = [0; 10];
        assert_eq!((fs.read(f, 0, &mut b), &b), (Ok(10), b"a person's"));
    }
}
