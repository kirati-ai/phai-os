//! An inode's checksum is taken once for the bytes held in memory (cache.rs, `good`). The mark must go with the bytes: a wrong inode
//! read from the disk is found at every look, and one that was changed is read as it was changed.

use crate::common::*;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;

/// Byte 0x08 (the access time) of inode `ino`'s place in an image of 4 KiB blocks.
fn place(img: &[u8], ino: u32) -> usize {
    let ipg = l32(img, 1024 + 0x28);
    let isz = l16(img, 1024 + 0x58) as usize;
    let table = l32(img, 4096 + ((ino - 1) / ipg) as usize * 64 + 8) as usize;
    table * 4096 + ((ino - 1) % ipg) as usize * isz + 8
}

fn with_file() -> (Vec<u8>, u32) {
    let mut fs = mount(fresh(8 << 20, &opts4k()));
    let i = fs.create(ROOT_INO, b"a", 0o644, 0, 0).unwrap();
    // Taken out whole: with its journal still to replay, the right copy there would stand in for the bytes made wrong below.
    (img_bytes(&mut fs.unmount().unwrap()), i)
}

#[test]
fn a_wrong_inode_is_found_at_every_look_and_beside_a_right_one() {
    let (mut img, i) = with_file();
    let at = place(&img, i);
    img[at] ^= 1;
    let mut fs = Fs::mount(mem_from(&img), MountOptions { time: T0, read_only: true, ..MountOptions::default() }).unwrap();
    for _ in 0..3 {
        // The root, in the same block, is right and marked: it lends its mark to nobody.
        assert!(fs.stat(ROOT_INO).is_ok());
        let r = fs.stat(i);
        assert!(matches!(r, Err(Error::Corrupt("inode checksum"))), "inode {i} at {at}: {r:?}");
    }
}

#[test]
fn a_changed_inode_is_read_as_it_was_changed() {
    let (img, i) = with_file();
    let mut fs = Fs::mount(mem_from(&img), MountOptions { time: T0, ..MountOptions::default() }).unwrap();
    for n in 1..200u16 {
        fs.setattr(i, SetAttr { perm: Some(0o600 | (n & 7)), ..SetAttr::default() }).unwrap();
        assert_eq!(fs.stat(i).unwrap().mode & 0o777, 0o600 | (n & 7));
        assert!(fs.stat(ROOT_INO).is_ok());
        if n % 50 == 0 {
            fs.sync().unwrap();
        }
    }
    fs.sync().unwrap();
    let mut again = Fs::mount(mem_from(&img_bytes(&mut fs.into_device())), MountOptions { time: T0, ..MountOptions::default() }).unwrap();
    assert_eq!(again.stat(i).unwrap().mode & 0o777, 0o600 | (199 & 7));
}

/// [`Fs::stat_of`] is [`Fs::generation`] and [`Fs::stat`] in one look, for every inode there is and at every turn of a file's life.
#[test]
fn asked_with_its_generation_an_inode_says_the_same() {
    fn both(fs: &mut Fs<MemDevice>, ino: u32) {
        let wrong = 0x1234_5678;
        let g = match fs.generation(ino) {
            Ok(g) => g,
            // An inode nobody had yet, its place in the table never written: the same is said of it.
            Err(e) => return assert_eq!(fs.stat_of(ino, wrong), Err(e), "inode {ino}"),
        };
        for asked in [g.unwrap_or(0), wrong] {
            let want = if g == Some(asked) { Some(fs.stat(ino).unwrap()) } else { None };
            assert_eq!(fs.stat_of(ino, asked).unwrap(), want, "inode {ino}, generation {asked} of {g:?}");
        }
    }
    let mut fs = mount(fresh(8 << 20, &opts4k()));
    let f = fs.create(ROOT_INO, b"f", 0o640, 7, 8).unwrap();
    let d = fs.mkdir(ROOT_INO, b"d", 0o755, 0, 0).unwrap();
    fs.write(f, 0, &[5; 9000]).unwrap();
    for ino in 0..64 {
        both(&mut fs, ino);
    }
    assert!(fs.generation(f).unwrap().is_some() && fs.generation(d).unwrap().is_some());
    // Nameless with somebody in it: there still; with nobody: gone, and its number given to another file is not the first.
    let old = fs.generation(f).unwrap().unwrap();
    fs.open_ref(f).unwrap();
    fs.unlink(ROOT_INO, b"f").unwrap();
    assert!(fs.stat_of(f, old).unwrap().is_some_and(|s| s.links == 0));
    both(&mut fs, f);
    fs.close_ref(f).unwrap();
    assert_eq!(fs.stat_of(f, old), Ok(None));
    assert_eq!(fs.create(ROOT_INO, b"g", 0o644, 0, 0), Ok(f));
    assert_eq!(fs.stat_of(f, old), Ok(None));
    both(&mut fs, f);
    for ino in [f, u32::MAX, d, 0, ROOT_INO, f, d] {
        both(&mut fs, ino);
    }
}

/// Inodes of several groups by turns: where the inode table of the group asked for last begins is kept, and is no other group's.
#[test]
fn inodes_of_several_groups_by_turns() {
    // Few inodes to a group, more directories than one of them has.
    let mut fs = mount(fresh(300 << 20, &MkfsOptions { inode_ratio: 1 << 20, ..opts4k() }));
    let made: Vec<(u32, u32)> = (0..200).map(|n| (fs.mkdir(ROOT_INO, format!("d{n}").as_bytes(), 0o755, n, 0).unwrap(), n)).collect();
    for _ in 0..3 {
        for &(i, n) in made.iter().chain(made.iter().rev()) {
            let s = fs.stat(i).unwrap();
            assert_eq!((s.ino, s.uid), (i, n));
        }
    }
    let per = l32(&img_bytes(&mut fs.unmount().unwrap()), 1024 + 0x28);
    let groups: std::collections::BTreeSet<u32> = made.iter().map(|(i, _)| (i - 1) / per).collect();
    assert!(groups.len() > 1, "all in {groups:?}");
}

/// A file read together with what it is, in one look: the bytes `read` gives and what `stat` says, by its generation alone.
#[test]
fn read_with_its_generation_a_file_says_what_it_is_too() {
    let mut fs = mount(fresh(8 << 20, &opts4k()));
    let f = fs.create(ROOT_INO, b"f", 0o640, 7, 8).unwrap();
    let d = fs.mkdir(ROOT_INO, b"d", 0o755, 0, 0).unwrap();
    let big = fs.create(ROOT_INO, b"big", 0o600, 1, 1).unwrap();
    fs.write(f, 0, b"a hundred bytes or so").unwrap();
    // A hole, then bytes over two blocks: another file read between does not lend its inode to this one.
    fs.write(big, 20_000, &[9; 5000]).unwrap();
    for (ino, off, n) in [(f, 0, 100), (big, 19_990, 6000), (f, 5, 3), (big, 0, 64), (f, 21, 10), (big, 30_000, 1), (f, 0, 0)] {
        let g = fs.generation(ino).unwrap().unwrap();
        let (mut one, mut two) = (vec![1u8; n], vec![1u8; n]);
        let want = fs.read(ino, off, &mut one).unwrap();
        let (got, s) = fs.read_of(ino, g, off, &mut two).unwrap().unwrap();
        assert_eq!((got, &two), (want, &one), "inode {ino} at {off}");
        assert_eq!(s, fs.stat(ino).unwrap());
        assert_eq!(fs.read_of(ino, g ^ 1, off, &mut two), Ok(None));
    }
    let g = fs.generation(d).unwrap().unwrap();
    assert_eq!(fs.read_of(d, g, 0, &mut [0; 8]), Err(Error::IsDir));
    assert_eq!(fs.read_of(0, 0, 0, &mut [0; 8]), Ok(None));
}
