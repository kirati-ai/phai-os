//! Item 161 (lying disks), rewritten in item 180 so each test fails with the bug it names:
//! - 01: a group descriptor with a wrong checksum was taken read-only before its bounds and counts were
//!   checked; a block bitmap far past the disk then underflowed the layout (the 20 panics of the 161
//!   review came from this). The descriptor is refused, whatever its checksum.
//! - 02: a hash-tree index node naming itself was followed again (a real cycle, on a `largedir` disk
//!   whose three-level index allows it): the walk keeps the blocks it has read and refuses a repeat.
//! - 03: a journal transaction whose copy of block 0 has no superblock magic was written home.
//!
//! The other item 161 bugs have their tests where they were fixed: the truncated descriptor tag and the
//! revoke sequence wrap in c172_hostile, the replay writing before it checks in c172 and c180.

use crate::common::*;
use phai_ext4::crc::crc32c;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;

fn l16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}
fn g32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn p16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn p32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

#[test]
fn c161_01_lying_descriptor_with_bad_checksum_refused() {
    let mut img = img_bytes(&mut fresh(8 << 20, &opts4k()));
    // Group 0's block bitmap far past the end of the disk; the descriptor's checksum left wrong.
    p32(&mut img, 4096, 0x00FF_0000);
    for read_only in [true, false] {
        let r = std::panic::catch_unwind(|| {
            Fs::mount(mem_from(&img), MountOptions { time: T0, read_only, ..MountOptions::default() }).map(|_| ())
        });
        let r = r.unwrap_or_else(|_| panic!("mount panicked (read_only {read_only})"));
        assert_eq!(r, Err(Error::Corrupt("group descriptor points outside the file system")));
    }
    // And the panics the review found (tests/fuzz/seeds.txt, panic_*): none, read-only or read-write.
    let bases = fuzz_bases();
    for line in include_str!("fuzz/seeds.txt").lines().filter(|l| l.starts_with("panic_")) {
        let mut w = line.split_whitespace();
        let name = w.next().unwrap();
        let base = w.next().unwrap();
        let mut img = bases.iter().find(|b| b.0 == base).unwrap().1.clone();
        for p in w {
            let (o, v) = p.split_once('=').unwrap();
            p32(&mut img, usize::from_str_radix(o, 16).unwrap(), u32::from_str_radix(v, 16).unwrap());
        }
        for read_only in [true, false] {
            let r = std::panic::catch_unwind(|| {
                if let Ok(mut fs) = Fs::mount(mem_from(&img), MountOptions { time: T0, read_only, ..MountOptions::default() }) {
                    exercise(&mut fs);
                }
            });
            assert!(r.is_ok(), "{name} panicked (read_only {read_only})");
        }
    }
}

#[test]
fn c161_02_htree_index_node_naming_itself_refused() {
    let o = MkfsOptions { metadata_csum: false, largedir: true, ..opts4k() };
    let mut dev = fresh(16 << 20, &o);
    let h;
    {
        let mut fs = mount(&mut dev);
        h = fs.mkdir(ROOT_INO, b"hashed", 0o755, 0, 0).unwrap();
        for k in 0..400 {
            fs.create(h, format!("entry-{k}").as_bytes(), 0o644, 0, 0).unwrap();
        }
        fs.make_hashed(h).unwrap();
        fs.sync().unwrap();
        fs.unmount().unwrap();
    }
    assert!(mount_ro(&mut dev).lookup(h, b"entry-77").is_ok());
    let mut img = img_bytes(&mut dev);
    // The directory's blocks, from its inode's extents.
    let it = g32(&img, 4096 + 8) as usize;
    let isz = l16(&img, 1024 + 0x58) as usize;
    let ino = it * 4096 + (h as usize - 1) * isz;
    assert_eq!(l16(&img, ino + 0x28 + 6), 0, "a directory this small has its extents in the inode");
    let phys = |img: &[u8], lblk: u32| -> usize {
        for e in 0..l16(img, ino + 0x28 + 2) as usize {
            let x = ino + 0x28 + 12 + 12 * e;
            let (l, len) = (g32(img, x), l16(img, x + 4) as u32);
            if lblk >= l && lblk < l + len {
                return (g32(img, x + 8) as u64 | (l16(img, x + 6) as u64) << 32) as usize + (lblk - l) as usize;
            }
        }
        panic!("block {lblk} of the directory not mapped");
    };
    let root = phys(&img, 0) * 4096;
    assert_eq!(img[root + 0x1E], 0, "made with one level");
    // The root: two levels of index below it, every entry naming block L; block L made an index node
    // whose one entry names L itself.
    let lb = g32(&img, root + 0x24);
    assert!(lb > 0);
    img[root + 0x1E] = 2;
    let count = l16(&img, root + 0x22) as usize;
    for e in 0..count {
        p32(&mut img, root + 0x24 + 8 * e, lb);
    }
    let node = phys(&img, lb) * 4096;
    img[node..node + 4096].fill(0);
    p16(&mut img, node + 4, 4096); // the fake record spans the block (rec_len), inode 0
    p16(&mut img, node + 8, ((4096 - 8) / 8) as u16); // limit
    p16(&mut img, node + 10, 1); // count
    p32(&mut img, node + 12, lb); // block of entry 0: this node
    let mut fs = Fs::mount(mem_from(&img), MountOptions { time: T0, read_only: true, ..MountOptions::default() }).unwrap();
    assert_eq!(fs.lookup(h, b"entry-77"), Err(Error::Corrupt("hash index block")));
}

#[test]
fn c161_03_journal_replay_of_garbage_superblock_refused() {
    let o = opts4k();
    let mut rec = Rec { inner: fresh(8 << 20, &o), log: Vec::new() };
    let start = rec.inner.clone();
    {
        let mut fs = mount(&mut rec);
        fs.create(ROOT_INO, b"a", 0o644, 0, 0).unwrap();
        fs.sync().unwrap();
    }
    let flushes: Vec<usize> = rec.log.iter().enumerate().filter(|(_, e)| matches!(e, Ev::Flush)).map(|(i, _)| i).collect();
    assert!(flushes.len() >= 2);
    let cut = flushes[flushes.len() - 2] + 1;
    let mut img = start;
    for e in &rec.log[..cut] {
        if let Ev::W(off, data) = e {
            img.write_at(*off, data).unwrap();
        }
    }
    // The pending journal as it is replays.
    assert!(Fs::mount(img.clone(), MountOptions { time: T0, ..MountOptions::default() }).is_ok());
    // Its first descriptor's tag 0 pointed at block 0 (the superblock), the copy garbage, every
    // checksum right.
    let mut gd = [0u8; 64];
    img.read_at(4096, &mut gd).unwrap();
    let it_blk = g32(&gd, 8) as u64;
    let mut jino = [0u8; 256];
    img.read_at(it_blk * 4096 + 7 * 256, &mut jino).unwrap();
    let j_start_blk = g32(&jino, 0x28 + 12 + 8) as u64;
    let mut jsb = [0u8; 4096];
    img.read_at(j_start_blk * 4096, &mut jsb).unwrap();
    let j_start = u32::from_be_bytes(jsb[0x1C..0x20].try_into().unwrap()) as u64;
    let j_seq = u32::from_be_bytes(jsb[0x18..0x1C].try_into().unwrap());
    let seed = crc32c(!0, &jsb[0x30..0x40]);
    let desc_off = (j_start_blk + j_start) * 4096;
    let mut desc = [0u8; 4096];
    img.read_at(desc_off, &mut desc).unwrap();
    assert_eq!(u32::from_be_bytes(desc[0..4].try_into().unwrap()), 0xC03B_3998);
    assert_eq!(u32::from_be_bytes(desc[4..8].try_into().unwrap()), 1, "a descriptor block");
    desc[12..16].copy_from_slice(&0u32.to_be_bytes());
    desc[20..24].copy_from_slice(&0u32.to_be_bytes());
    let garbage = [0xDEu8; 4096];
    img.write_at((j_start_blk + j_start + 1) * 4096, &garbage).unwrap();
    let data_crc = crc32c(crc32c(seed, &j_seq.to_be_bytes()), &garbage);
    desc[24..28].copy_from_slice(&data_crc.to_be_bytes());
    desc[4092..4096].copy_from_slice(&0u32.to_be_bytes());
    let dc = crc32c(seed, &desc);
    desc[4092..4096].copy_from_slice(&dc.to_be_bytes());
    img.write_at(desc_off, &desc).unwrap();
    let before = img_bytes(&mut img.clone());
    let mut d = img;
    let bad = Fs::mount(&mut d, MountOptions { time: T0, ..MountOptions::default() }).map(|_| ());
    assert_eq!(bad, Err(Error::Corrupt("journal would corrupt superblock")));
    assert!(img_bytes(&mut d) == before, "the refused replay wrote");
}
