//! Item 172: Fixes for item 161 (`phai-ext4` lying disks).
//! Every test here targets a real bug found in review:
//! 1. `check_gd` returning on bad checksum before checking bounds and counts (causing panics on `p161`).
//! 2. `rw` replay writing home blocks to disk before validating the resulting superblock/descriptors/metadata.
//! 3. JBD2 revoke tid wrap-around comparison around `0xFFFF_FFFF -> 0`.
//! 4. Truncated journal descriptor tag (`o > end`).
//! The 20 `p161` panic images are kept in tests/fuzz/seeds.txt (c161_01, c180_09); the fuzz that
//! replays and writes is c180_10 (item 180).

use crate::common::*;
use phai_ext4::crc::crc32c;
use phai_ext4::*;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone)]
struct SharedDev(Rc<RefCell<MemDevice>>);

impl BlockDevice for SharedDev {
    fn size(&self) -> u64 {
        self.0.borrow().size()
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        self.0.borrow_mut().read_at(off, buf)
    }
    fn write_at(&mut self, off: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        self.0.borrow_mut().write_at(off, buf)
    }
    fn flush(&mut self) -> std::result::Result<(), IoError> {
        self.0.borrow_mut().flush()
    }
}

fn make_4k_csum() -> Vec<u8> {
    let o = opts4k();
    let mut dev = fresh(8 << 20, &o);
    let mut buf = vec![0u8; dev.size() as usize];
    dev.read_at(0, &mut buf).unwrap();
    buf
}

fn mem_from(bytes: &[u8]) -> MemDevice {
    let mut dev = MemDevice::new(bytes.len() as u64);
    dev.write_at(0, bytes).unwrap();
    dev
}

fn pb32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_be_bytes());
}

fn p16le(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}

fn p32le(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

fn g32be(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn g32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

fn find_journal_phys_start(img: &[u8], bs: usize) -> u64 {
    for blk in 1..(img.len() / bs) {
        let off = blk * bs;
        if g32be(img, off) == 0xc03b_3998 && matches!(g32be(img, off + 4), 3 | 4) {
            return blk as u64;
        }
    }
    panic!("journal superblock not found");
}

fn seal_jbd2(seed: u32, blk: &mut [u8]) {
    let n = blk.len() - 4;
    pb32(blk, n, 0);
    let c = crc32c(seed, blk);
    pb32(blk, n, c);
}

#[test]
fn c172_01_bad_gd_csum_and_bad_bounds_or_itable_unused_rejected() {
    let mut img = make_4k_csum();
    let bs = 4096usize;
    let gd_off = bs; // block 1 on 4k fs
    let ipg = g32le(&img, 1024 + 0x28);
    let bad_unused = ipg + 5;
    p16le(&mut img, gd_off + 0x1C, bad_unused as u16); // bg_itable_unused_lo
    img[gd_off + 0x1E] ^= 0x55; // break bg_checksum

    let dev = mem_from(&img);
    match Fs::mount(dev, MountOptions { time: T0, read_only: true, ..MountOptions::default() }) {
        Err(Error::Corrupt("group descriptor counts")) => {}
        Ok(mut fs) => {
            let _ = fs.check();
            panic!("mount must reject group descriptor with itable_unused > ipg even when checksum is bad");
        }
        Err(e) => panic!("unexpected error: {e:?}"),
    }
}

#[test]
fn c172_02_rw_replay_forged_superblock_leaves_disk_untouched() {
    let img = make_4k_csum();
    let bs = 4096usize;
    let j_start_phys = find_journal_phys_start(&img, bs);
    let j_off = j_start_phys as usize * bs;
    let mut uuid = [0u8; 16];
    uuid.copy_from_slice(&img[j_off + 0x30..j_off + 0x40]);
    let seed = crc32c(!0, &uuid);
    let seq = g32be(&img, j_off + 0x18);
    let first = g32be(&img, j_off + 0x14);

    let mut forged_sb_blk = img[0..bs].to_vec();
    let orig_blocks = g32le(&forged_sb_blk, 1024 + 0x04);
    p32le(&mut forged_sb_blk, 1024 + 0x04, orig_blocks / 2);
    let sb_csum = crc32c(!0, &forged_sb_blk[1024..1024 + 0x3FC]);
    p32le(&mut forged_sb_blk, 1024 + 0x3FC, sb_csum);

    let mut tampered = img.clone();
    let d_off = (j_start_phys as usize + first as usize) * bs;
    let mut desc = vec![0u8; bs];
    pb32(&mut desc, 0, 0xc03b_3998);
    pb32(&mut desc, 4, 1); // DESCRIPTOR
    pb32(&mut desc, 8, seq);
    pb32(&mut desc, 12, 0); // home_lo = 0
    pb32(&mut desc, 16, 0x08); // FLAG_LAST_TAG
    pb32(&mut desc, 20, 0); // home_hi = 0
    let tag_csum = crc32c(crc32c(seed, &seq.to_be_bytes()), &forged_sb_blk);
    pb32(&mut desc, 24, tag_csum);
    desc[28..44].copy_from_slice(&uuid);
    seal_jbd2(seed, &mut desc);
    tampered[d_off..d_off + bs].copy_from_slice(&desc);
    tampered[d_off + bs..d_off + 2 * bs].copy_from_slice(&forged_sb_blk);

    let mut commit = vec![0u8; bs];
    pb32(&mut commit, 0, 0xc03b_3998);
    pb32(&mut commit, 4, 2); // COMMIT
    pb32(&mut commit, 8, seq);
    let cc = crc32c(seed, &commit);
    pb32(&mut commit, 0x10, cc);
    tampered[d_off + 2 * bs..d_off + 3 * bs].copy_from_slice(&commit);

    pb32(&mut tampered[j_off..j_off + bs], 0x1C, first);
    pb32(&mut tampered[j_off..j_off + bs], 0xFC, 0);
    let jsb_csum = crc32c(!0, &tampered[j_off..j_off + 1024]);
    pb32(&mut tampered[j_off..j_off + bs], 0xFC, jsb_csum);

    let before_blk0 = tampered[0..bs].to_vec();
    let shared = SharedDev(Rc::new(RefCell::new(mem_from(&tampered))));
    let res = Fs::mount(shared.clone(), MountOptions { time: T0, read_only: false, ..MountOptions::default() });
    assert_eq!(res.err(), Some(Error::Corrupt("journal replay changed the geometry")), "forged geometry must be refused");
    let mut after_blk0 = vec![0u8; bs];
    shared.0.borrow_mut().read_at(0, &mut after_blk0).unwrap();
    assert_eq!(after_blk0, before_blk0, "rw replay must not overwrite home block 0 before validating overlay");
}

#[test]
fn c172_03_journal_revoke_tid_wrap_around_ffffffff() {
    let mut img = make_4k_csum();
    let bs = 4096usize;
    let j_start_phys = find_journal_phys_start(&img, bs);
    let j_off = j_start_phys as usize * bs;
    let mut uuid = [0u8; 16];
    uuid.copy_from_slice(&img[j_off + 0x30..j_off + 0x40]);
    let seed = crc32c(!0, &uuid);
    let first = g32be(&img, j_off + 0x14);
    let target_blk = 1500u64;
    let sentinel = vec![0xAAu8; bs];
    let original = img[target_blk as usize * bs..(target_blk as usize + 1) * bs].to_vec();
    assert_ne!(original, sentinel);

    let seq0 = 0xFFFF_FFFFu32;
    let seq1 = 0x0000_0000u32;
    let d0 = (j_start_phys as usize + first as usize) * bs;

    let mut desc = vec![0u8; bs];
    pb32(&mut desc, 0, 0xc03b_3998);
    pb32(&mut desc, 4, 1);
    pb32(&mut desc, 8, seq0);
    pb32(&mut desc, 12, target_blk as u32);
    pb32(&mut desc, 16, 0x08);
    pb32(&mut desc, 20, 0);
    let tc = crc32c(crc32c(seed, &seq0.to_be_bytes()), &sentinel);
    pb32(&mut desc, 24, tc);
    desc[28..44].copy_from_slice(&uuid);
    seal_jbd2(seed, &mut desc);
    img[d0..d0 + bs].copy_from_slice(&desc);
    img[d0 + bs..d0 + 2 * bs].copy_from_slice(&sentinel);

    let mut c0 = vec![0u8; bs];
    pb32(&mut c0, 0, 0xc03b_3998);
    pb32(&mut c0, 4, 2);
    pb32(&mut c0, 8, seq0);
    let cc0 = crc32c(seed, &c0);
    pb32(&mut c0, 0x10, cc0);
    img[d0 + 2 * bs..d0 + 3 * bs].copy_from_slice(&c0);

    let mut rev = vec![0u8; bs];
    pb32(&mut rev, 0, 0xc03b_3998);
    pb32(&mut rev, 4, 5); // REVOKE
    pb32(&mut rev, 8, seq1);
    pb32(&mut rev, 12, 24); // count = 16 + 8
    rev[16..24].copy_from_slice(&target_blk.to_be_bytes());
    seal_jbd2(seed, &mut rev);
    img[d0 + 3 * bs..d0 + 4 * bs].copy_from_slice(&rev);

    let mut c1 = vec![0u8; bs];
    pb32(&mut c1, 0, 0xc03b_3998);
    pb32(&mut c1, 4, 2);
    pb32(&mut c1, 8, seq1);
    let cc1 = crc32c(seed, &c1);
    pb32(&mut c1, 0x10, cc1);
    img[d0 + 4 * bs..d0 + 5 * bs].copy_from_slice(&c1);

    pb32(&mut img[j_off..j_off + bs], 0x18, seq0);
    pb32(&mut img[j_off..j_off + bs], 0x1C, first);
    pb32(&mut img[j_off..j_off + bs], 0xFC, 0);
    let jsb_csum = crc32c(!0, &img[j_off..j_off + 1024]);
    pb32(&mut img[j_off..j_off + bs], 0xFC, jsb_csum);

    let shared = SharedDev(Rc::new(RefCell::new(mem_from(&img))));
    let fs = Fs::mount(shared.clone(), MountOptions { time: T0, read_only: false, ..MountOptions::default() }).unwrap();
    let _ = fs;
    let mut after = vec![0u8; bs];
    shared.0.borrow_mut().read_at(target_blk * bs as u64, &mut after).unwrap();
    assert_eq!(after, original, "revoked block across 0xFFFFFFFF->0 wrap-around must NOT be replayed");
}

#[test]
fn c172_04_journal_tag_truncated_rejected() {
    let mut img = make_4k_csum();
    let bs = 4096usize;
    let j_start_phys = find_journal_phys_start(&img, bs);
    let j_off = j_start_phys as usize * bs;
    let mut uuid = [0u8; 16];
    uuid.copy_from_slice(&img[j_off + 0x30..j_off + 0x40]);
    let seed = crc32c(!0, &uuid);
    let seq = g32be(&img, j_off + 0x18);
    let first = g32be(&img, j_off + 0x14);
    let d0 = (j_start_phys as usize + first as usize) * bs;

    let mut desc = vec![0u8; bs];
    pb32(&mut desc, 0, 0xc03b_3998);
    pb32(&mut desc, 4, 1);
    pb32(&mut desc, 8, seq);
    let end = bs - 4;
    let mut o = 12usize;
    while o + 16 + 16 <= end {
        pb32(&mut desc, o, 1500);
        pb32(&mut desc, o + 4, 0x02); // FLAG_SAME_UUID
        o += 16;
    }
    pb32(&mut desc, o, 1500);
    pb32(&mut desc, o + 4, 0x00); // FLAG_SAME_UUID clear -> UUID overflows end
    seal_jbd2(seed, &mut desc);
    img[d0..d0 + bs].copy_from_slice(&desc);

    pb32(&mut img[j_off..j_off + bs], 0x1C, first);
    pb32(&mut img[j_off..j_off + bs], 0xFC, 0);
    let jsb_csum = crc32c(!0, &img[j_off..j_off + 1024]);
    pb32(&mut img[j_off..j_off + bs], 0xFC, jsb_csum);

    let dev = mem_from(&img);
    let err = Fs::mount(dev, MountOptions { time: T0, read_only: false, ..MountOptions::default() }).err();
    assert_eq!(err, Some(Error::Corrupt("journal descriptor tag truncated")));
}
