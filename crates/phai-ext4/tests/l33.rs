//! Review L33: a file from before extents (ext2, ext3), unlinked while it is open. And a disk somebody marked as having
//! errors (L35): only read, until a repair clears the mark.
use crate::common::*;
use phai_ext4::crc::crc32c;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;

const STATE: usize = 0x3A;
const NO: Error = Error::Unsupported("a block-mapped file (no extents)");

fn seal(sb: &mut [u8]) {
    if l32(sb, 0x64) & 0x400 != 0 {
        let c = crc32c(!0, &sb[..0x3FC]);
        pl32(sb, 0x3FC, c);
    }
}
/// A clean disk with a file `f`, in both sizes of block: with checksums, and without them with both kinds of orphan list.
fn disks() -> Vec<Vec<u8>> {
    [opts1k(), opts4k()]
        .into_iter()
        .flat_map(|o| [(true, true), (false, false), (false, true)].map(|(c, f)| MkfsOptions { metadata_csum: c, orphan_file: f, ..o.clone() }))
        .map(|o| {
            let mut fs = mount(fresh(16 << 20, &o));
            let f = fs.create(ROOT_INO, b"f", 0o644, 0, 0).unwrap();
            fs.write(f, 0, &data(1, 9000)).unwrap();
            img_bytes(&mut fs.unmount().unwrap())
        })
        .collect()
}
/// Only read: every change refused, the file as it was, not a byte of the disk written.
fn only_read(img: &[u8], why: &'static str) {
    let mut d = mem_from(img);
    let mut fs = mount(&mut d);
    assert_eq!(fs.read_only_reason(), Some(why));
    let f = fs.lookup(ROOT_INO, b"f").unwrap();
    assert_eq!(fs.create(ROOT_INO, b"g", 0o644, 0, 0), Err(Error::ReadOnly));
    assert_eq!(fs.write(f, 0, b"x"), Err(Error::ReadOnly));
    assert_eq!(fs.unlink(ROOT_INO, b"f"), Err(Error::ReadOnly));
    let mut b = vec![0; 9000];
    assert_eq!(fs.read(f, 0, &mut b), Ok(9000));
    assert!(b == data(1, 9000));
    fs.unmount().unwrap();
    assert!(img_bytes(&mut d) == img, "the disk was written");
}

#[test]
fn a_disk_marked_with_errors_is_only_read() {
    for clean in disks() {
        for state in [2, 3, 6] {
            let mut img = clean.clone();
            pl16(&mut img, 1024 + STATE, state);
            seal(&mut img[1024..2048]);
            only_read(&img, "the disk is marked as having errors");
        }
        // Repaired, or only not taken out cleanly: written again.
        for state in [1, 0] {
            let mut img = clean.clone();
            pl16(&mut img, 1024 + STATE, state);
            seal(&mut img[1024..2048]);
            let mut fs = mount(mem_from(&img));
            assert_eq!(fs.read_only_reason(), None);
            fs.create(ROOT_INO, b"g", 0o644, 0, 0).unwrap();
        }
    }
}

/// The mark may be in the journal alone when the power goes.
#[test]
fn a_mark_a_replay_brings_counts() {
    for mut img in disks() {
        let bs = geo(&img).bs;
        let home = 1024 / bs;
        let mut b = img[home * bs..(home + 1) * bs].to_vec();
        let sb = &mut b[1024 % bs..][..1024];
        pl16(sb, STATE, 3);
        seal(sb);
        write_log(&mut img, &[Txn { copies: vec![(home as u64, b)], revokes: vec![] }]);
        only_read(&img, "the disk is marked as having errors");
    }
}

#[test]
fn a_journal_marked_with_errors_counts() {
    for mut img in disks() {
        let g = geo(&img);
        let js = &mut img[g.jstart as usize * g.bs..][..1024];
        pb32(js, 0x20, -5i32 as u32);
        if b32(js, 0x28) & 0x18 != 0 {
            pb32(js, 0xFC, 0);
            let c = crc32c(!0, js);
            pb32(js, 0xFC, c);
        }
        only_read(&img, "the journal is marked as having errors");
    }
}

/// The inode of `f`, the first a mkfs leaves to files, made one from before extents.
fn unmap(img: &mut [u8], ino: u32) {
    let isz = l16(img, 1024 + 0x58) as usize;
    let at = geo(img).jino_off - 7 * isz + (ino as usize - 1) * isz;
    let flags = l32(img, at + 0x20);
    pl32(img, at + 0x20, flags & !0x8_0000);
}

/// Before: the unlink went through, the last close was refused, and the orphan left made the next mount read-only.
#[test]
fn a_file_without_extents_keeps_its_name_while_it_is_open() {
    for mut img in disks().into_iter().filter(|i| l32(i, 1024 + 0x64) & 0x400 == 0) {
        let f = mount(mem_from(&img)).lookup(ROOT_INO, b"f").unwrap();
        unmap(&mut img, f);
        let mut fs = mount(mem_from(&img));
        let g = fs.create(ROOT_INO, b"g", 0o644, 0, 0).unwrap();
        fs.open_ref(f).unwrap();
        assert_eq!(fs.unlink(ROOT_INO, b"f"), Err(NO));
        assert_eq!(fs.rename(ROOT_INO, b"g", ROOT_INO, b"f"), Err(NO));
        assert_eq!((fs.lookup(ROOT_INO, b"f"), fs.lookup(ROOT_INO, b"g")), (Ok(f), Ok(g)));
        assert_eq!(fs.close_ref(f), Ok(()));
        // One of two names may go: nothing is dropped.
        fs.link(ROOT_INO, b"h", f).unwrap();
        fs.open_ref(f).unwrap();
        assert_eq!(fs.unlink(ROOT_INO, b"f"), Ok(()));
        assert_eq!(fs.unlink(ROOT_INO, b"h"), Err(NO));
        assert_eq!(fs.close_ref(f), Ok(()));
        let fs = mount(fs.unmount().unwrap());
        assert_eq!(fs.read_only_reason(), None);
    }
}

/// One that Linux left: the disk is only read, and is not called corrupt.
#[test]
fn an_orphan_without_extents_is_told_as_one() {
    for mut img in disks().into_iter().filter(|i| l32(i, 1024 + 0x64) & 0x400 == 0) {
        let mut fs = mount(mem_from(&img));
        let f = fs.lookup(ROOT_INO, b"f").unwrap();
        fs.open_ref(f).unwrap();
        fs.unlink(ROOT_INO, b"f").unwrap();
        img = img_bytes(&mut fs.unmount().unwrap());
        unmap(&mut img, f);
        let fs = mount(mem_from(&img));
        assert_eq!(fs.read_only_reason(), Some("an orphan without extents"));
    }
}
