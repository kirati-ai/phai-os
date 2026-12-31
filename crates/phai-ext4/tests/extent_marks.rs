//! A block of an extent tree is checked once for the bytes held in memory and the file it was found right for (extent.rs,
//! `node_find`), then only looked in. What a file reads stays what was written, and neither a wrong block nor another file's
//! passes by that mark.

use crate::common::*;
use phai_ext4::crc::crc32c;
use phai_ext4::*;

const B: usize = 4096;

/// Inode `ino`'s bytes in an image of 4 KiB blocks and one group.
fn place(img: &[u8], ino: u32) -> std::ops::Range<usize> {
    let isz = l16(img, 1024 + 0x58) as usize;
    let at = l32(img, B + 8) as usize * B + (ino as usize - 1) * isz;
    at..at + isz
}

/// Inode `ino`'s checksum made right for its bytes.
fn seal(img: &mut [u8], ino: u32) {
    let r = place(img, ino);
    let seed = crc32c(crc32c(!0, &img[1024 + 0x68..1024 + 0x78]), &ino.to_le_bytes());
    let i = &mut img[r];
    pl16(i, 0x7C, 0);
    pl16(i, 0x82, 0);
    let c = crc32c(crc32c(seed, &i[0x64..0x68]), i);
    pl16(i, 0x7C, c as u16);
    pl16(i, 0x82, (c >> 16) as u16);
}

/// Two files, "a" of every other block, so many runs that its tree has blocks of its own.
fn two() -> (Vec<u8>, u32, u32) {
    let mut fs = mount(fresh(16 << 20, &opts4k()));
    let a = fs.create(ROOT_INO, b"a", 0o644, 0, 0).unwrap();
    let b = fs.create(ROOT_INO, b"b", 0o644, 0, 0).unwrap();
    for n in 0..500u64 {
        fs.write(a, n * 2 * B as u64, &[n as u8 | 1; B]).unwrap();
    }
    assert!(fs.extent_depth(a).unwrap() > 0);
    (img_bytes(&mut fs.unmount().unwrap()), a, b)
}

fn ro(img: &[u8]) -> Fs<MemDevice> {
    Fs::mount(mem_from(img), MountOptions { time: T0, read_only: true, ..MountOptions::default() }).unwrap()
}

#[test]
fn a_file_of_many_runs_reads_as_written_while_it_changes() {
    let mut r = Rng(0x5048_4149);
    let mut fs = mount(fresh(16 << 20, &opts4k()));
    let ino = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
    let mut want = vec![0u8; 900 * B];
    for turn in 0..700 {
        // One block somewhere, then blocks looked at anywhere: runs, holes between them, before the first and after the last.
        let at = r.below(900) as usize;
        let byte = r.below(255) as u8 + 1;
        fs.write(ino, (at * B) as u64, &[byte; B]).unwrap();
        want[at * B..(at + 1) * B].fill(byte);
        if turn % 97 == 0 {
            fs.sync().unwrap();
        }
        let size = fs.stat(ino).unwrap().size as usize;
        for _ in 0..4 {
            let from = r.below(900 * B as u64) as usize;
            let mut got = vec![0xAA; 1 + r.below(3 * B as u64) as usize];
            let n = fs.read(ino, from as u64, &mut got).unwrap();
            let end = size.max(from).min(from + got.len());
            assert_eq!(n, end - from);
            assert!(got[..n] == want[from..end], "turn {turn}, from {from}");
        }
    }
    assert!(fs.extent_depth(ino).unwrap() > 0);
    fs.sync().unwrap();
    assert_clean(&mut fs);
}

#[test]
fn a_wrong_tree_block_is_found_at_every_look() {
    let (mut img, a, _) = two();
    let child = l32(&img[place(&img, a)], 0x28 + 12 + 4) as usize;
    // The block a run lies at, one beside the right one: no check but the sum sees it.
    img[child * B + 12 + 8] ^= 1;
    let mut fs = ro(&img);
    for _ in 0..3 {
        let r = fs.read(a, 0, &mut [0; 10]);
        assert!(matches!(r, Err(Error::Corrupt("extent block checksum"))), "{r:?}");
    }
}

#[test]
fn a_tree_block_right_for_one_file_is_not_so_for_another() {
    let (mut img, a, b) = two();
    let (from, to) = (place(&img, a), place(&img, b));
    let root = img[from.start + 0x28..from.start + 0x28 + 60].to_vec();
    img[to.start + 0x28..to.start + 0x28 + 60].copy_from_slice(&root);
    let size = l32(&img, from.start + 4);
    pl32(&mut img, to.start + 4, size);
    seal(&mut img, b);
    let mut fs = ro(&img);
    for _ in 0..3 {
        assert_eq!(fs.read(a, 0, &mut [0; 10]), Ok(10));
        let r = fs.read(b, 0, &mut [0; 10]);
        assert!(matches!(r, Err(Error::Corrupt("extent block checksum"))), "{r:?}");
    }
}
