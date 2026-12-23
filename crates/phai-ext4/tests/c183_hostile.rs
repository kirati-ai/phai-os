//! Item 183: what the replay checked on its first read of a log block was not what it used later. Each
//! test fails with its bug:
//! - 01: a device that answers a copy's block differently from its Nth read (the review: a halved block
//!   count from the 4th read was written home and the disk no longer mounted). Each copy keeps a crc32c
//!   SHA-256 of its first read (a crc32c cannot: the attack's superblock, resealed, has the same crc32c
//!   as the real one); every later read is compared, and a change is refused with nothing written.
//! - 02: the same for a revoke block, read once at the scan and again at the commit.
//! - 03: a copy whose tag checksum is wrong: nothing of the journal is written home, and the disk is only read (until
//!   review L32 the others of its transaction were written without it).
//! - 04: a copy that begins with the journal's magic is escaped in the log; the overlay of a read-only
//!   mount and the write home both put the magic back.
//! - 05: `check` reports a journal inode naming a block that is not the journal's.
//! - 06: `replay_limit` counts the index, the tags and the revoke blocks together, and a journal over it
//!   gets `Error::ReplayLimit` (not `Corrupt`), with nothing written, and mounts with a larger limit.

use crate::common::*;
use phai_ext4::crc::crc32c;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;

fn ro() -> MountOptions {
    MountOptions { time: T0, read_only: true, ..MountOptions::default() }
}
fn rw() -> MountOptions {
    MountOptions { time: T0, ..MountOptions::default() }
}

/// A device that gives `alt` for the block at `off` from its `from`-th read of it on.
struct Changing {
    inner: MemDevice,
    off: u64,
    from: usize,
    reads: usize,
    alt: Vec<u8>,
}

impl BlockDevice for Changing {
    fn size(&self) -> u64 {
        self.inner.size()
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> core::result::Result<(), IoError> {
        self.inner.read_at(off, buf)?;
        if off == self.off && buf.len() == self.alt.len() {
            self.reads += 1;
            if self.reads >= self.from {
                buf.copy_from_slice(&self.alt);
            }
        }
        Ok(())
    }
    fn write_at(&mut self, off: u64, data: &[u8]) -> core::result::Result<(), IoError> {
        self.inner.write_at(off, data)
    }
    fn flush(&mut self) -> core::result::Result<(), IoError> {
        Ok(())
    }
}

fn reseal_sb(blk0: &mut [u8]) {
    let c = crc32c(!0, &blk0[1024..1024 + 0x3FC]);
    pl32(blk0, 1024 + 0x3FC, c);
}

#[test]
fn c183_01_copy_changing_between_reads_refused() {
    let base = img_bytes(&mut fresh(8 << 20, &opts4k()));
    let g = geo(&base);
    let blocks = l32(&base, 1024 + 4);
    let mut genuine = base[..4096].to_vec();
    let mc = l16(&genuine, 1024 + 0x34);
    pl16(&mut genuine, 1024 + 0x34, mc + 5);
    reseal_sb(&mut genuine);
    let mut attack = genuine.clone();
    pl32(&mut attack, 1024 + 4, blocks / 2);
    reseal_sb(&mut attack);
    let mut img = base.clone();
    write_log(&mut img, &[Txn { copies: vec![(0, genuine.clone())], revokes: vec![] }]);
    // The log: the journal superblock, the descriptor, then the copy.
    let copy_off = (g.jstart + 2) * 4096;
    assert!(img[copy_off as usize..][..4096] == genuine[..]);
    let mut refused = 0;
    for from in 1..=6 {
        let mut dev = Changing { inner: mem_from(&img), off: copy_off, from, reads: 0, alt: attack.clone() };
        let r = Fs::mount(&mut dev, rw()).map(|_| ());
        if r == Err(Error::Corrupt("journal block changed between reads")) {
            refused += 1;
        }
        let after = img_bytes(&mut dev.inner);
        assert_ne!(l32(&after, 1024 + 4), blocks / 2, "from read {from}: the changed copy was written home ({r:?})");
        // Whatever happened, the disk (with an honest device now) still mounts.
        let mut fs = Fs::mount(mem_from(&after), rw()).unwrap_or_else(|e| panic!("from read {from}: {e:?}"));
        assert_eq!(fs.blocks(), blocks as u64);
        assert_clean(&mut fs);
    }
    // Reads 2 to 5 (the superblock check, the overlay, the check before writing, the write) each
    // refuse a change.
    assert_eq!(refused, 4, "a change after the first read must be refused");
}

#[test]
fn c183_02_revoke_block_changing_between_reads_refused() {
    let base = img_bytes(&mut fresh(8 << 20, &opts4k()));
    let g = geo(&base);
    let x = (base.len() / 4096) as u64 - 1;
    let mut img = base.clone();
    write_log(&mut img, &[Txn { copies: vec![(x, vec![0x5A; 4096])], revokes: vec![x] }]);
    // descriptor 1, copy 2, revoke 3, commit 4: the attack drops the record (count 16).
    let rev_off = (g.jstart + 3) * 4096;
    let mut alt = img[rev_off as usize..][..4096].to_vec();
    pb32(&mut alt, 12, 16);
    let mut dev = Changing { inner: mem_from(&img), off: rev_off, from: 2, reads: 0, alt };
    let r = Fs::mount(&mut dev, rw()).map(|_| ());
    assert_eq!(r, Err(Error::Corrupt("journal block changed between reads")));
    let after = img_bytes(&mut dev.inner);
    assert!(after[x as usize * 4096..][..4096] == base[x as usize * 4096..][..4096], "the revoked copy was written");
    assert!(after == img, "a refused replay wrote");
}

#[test]
fn c183_03_copy_with_wrong_tag_checksum_not_replayed() {
    let base = img_bytes(&mut fresh(8 << 20, &opts4k()));
    let g = geo(&base);
    let n = (base.len() / 4096) as u64;
    let (a, b) = (n - 1, n - 2);
    let mut img = base.clone();
    write_log(&mut img, &[Txn { copies: vec![(a, vec![0x11; 4096]), (b, vec![0x22; 4096])], revokes: vec![] }]);
    // The copy of `b` (log block 3) changed after its tag checksum was made.
    let off = ((g.jstart + 3) * 4096) as usize;
    img[off + 100] ^= 0xFF;
    let mut dev = mem_from(&img);
    let fs = Fs::mount(&mut dev, rw()).unwrap();
    assert_eq!((fs.replayed_blocks(), fs.read_only_reason()), (1, Some("a block in the journal has a wrong checksum")));
    drop(fs);
    assert!(img_bytes(&mut dev) == img, "a part of a transaction was written");
}

#[test]
fn c183_04_escaped_copy_restored_in_overlay_and_home() {
    let o = MkfsOptions { metadata_csum: false, inode_ratio: 8192, journal_blocks: Some(1024), ..opts4k() };
    let mut dev = fresh(8 << 20, &o);
    let mut target = JMAGIC.to_be_bytes().to_vec();
    target.extend(std::iter::repeat_n(b'a', 196));
    let s;
    {
        let mut fs = mount(&mut dev);
        s = fs.symlink(ROOT_INO, b"m", &target, 0, 0).unwrap();
        fs.sync().unwrap();
        fs.unmount().unwrap();
    }
    let mut img = img_bytes(&mut dev);
    let home = (0..img.len() / 4096).find(|&b| img[b * 4096..][..200] == target[..]).expect("the link's block") as u64;
    let mut new = JMAGIC.to_be_bytes().to_vec();
    new.extend(std::iter::repeat_n(b'b', 196));
    let mut blk = vec![0u8; 4096];
    blk[..200].copy_from_slice(&new);
    write_log(&mut img, &[Txn { copies: vec![(home, blk.clone())], revokes: vec![] }]);
    let g = geo(&img);
    assert_eq!(&img[((g.jstart + 2) * 4096) as usize..][..4], &[0, 0, 0, 0], "the log holds it escaped");
    // Read-only: through the overlay.
    let mut fs = Fs::mount(mem_from(&img), ro()).unwrap();
    assert_eq!(fs.readlink(s).unwrap(), new, "the overlay lost the escaped magic");
    // Read-write: written home.
    let mut d = mem_from(&img);
    Fs::mount(&mut d, rw()).unwrap().unmount().unwrap();
    assert!(img_bytes(&mut d)[home as usize * 4096..][..4096] == blk[..], "the write home lost the escaped magic");
    assert_eq!(mount_ro(&mut d).readlink(s).unwrap(), new);
}

#[test]
fn c183_05_check_reports_journal_inode_outside_the_journal() {
    let plain = MkfsOptions { metadata_csum: false, inode_ratio: 8192, journal_blocks: Some(1024), ..opts4k() };
    let mut img = img_bytes(&mut base_clean(&plain, 8 << 20));
    let g = geo(&img);
    let home = (g.jino_off / g.bs) as u64;
    let mut blk = img[home as usize * g.bs..][..g.bs].to_vec();
    let at = g.jino_off % g.bs + 0x28 + 12 + 8;
    let v = l32(&blk, at);
    pl32(&mut blk, at, v + 1);
    write_log(&mut img, &[Txn { copies: vec![(home, blk)], revokes: vec![] }]);
    // Read-only, the replayed inode is what the overlay shows; the journal is the one loaded.
    let mut fs = Fs::mount(mem_from(&img), ro()).unwrap();
    let r = fs.check().unwrap();
    assert!(
        r.problems.iter().any(|p| p.contains("a block not loaded as the journal's")),
        "check missed the journal inode: {:?}",
        r.problems
    );
}

/// A clean 16 MiB disk with checksums whose journal holds `txns` (copies of free blocks at the end).
fn journal_of(txns: &[(usize, usize)]) -> Vec<u8> {
    let mut img = img_bytes(&mut fresh(16 << 20, &MkfsOptions { journal_blocks: Some(2048), ..opts4k() }));
    let blocks = (img.len() / 4096) as u64;
    let mut next = blocks - 1;
    let mut t = Vec::new();
    for &(copies, revokes) in txns {
        let c = (0..copies)
            .map(|_| {
                next -= 1;
                (next + 1, vec![0x33; 4096])
            })
            .collect();
        t.push(Txn { copies: c, revokes: (0..revokes as u64).map(|k| 2_000_000 + k).collect() });
    }
    write_log(&mut img, &t);
    img
}

#[test]
fn c183_06_replay_limit_counts_index_tags_and_revoke_blocks() {
    let lim = |n| MountOptions { replay_limit: n, ..rw() };
    // Two transactions of 150: the first's 150 in the index when the second's tags are read.
    let two = journal_of(&[(150, 0), (150, 0)]);
    let mut d = mem_from(&two);
    let r = Fs::mount(&mut d, lim(200)).map(|_| ());
    assert_eq!(r, Err(Error::ReplayLimit), "the index is counted");
    assert_eq!(Error::ReplayLimit.errno(), 12);
    assert!(img_bytes(&mut d) == two, "a refused replay wrote");
    assert_eq!(Fs::mount(mem_from(&two), lim(310)).unwrap().replayed_blocks(), 300, "a larger limit replays it");
    // 100 copies and 20 revoke blocks (10,000 records): 120 tracked.
    let revs = journal_of(&[(100, 10_000)]);
    assert_eq!(Fs::mount(mem_from(&revs), lim(110)).map(|_| ()), Err(Error::ReplayLimit), "revoke blocks are counted");
    assert_eq!(Fs::mount(mem_from(&revs), lim(130)).unwrap().replayed_blocks(), 100);
}
