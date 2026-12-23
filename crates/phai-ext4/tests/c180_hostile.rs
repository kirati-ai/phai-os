//! Item 180: the journal replay trusted the journal it replayed, and the journal's blocks were not
//! the file system's to protect. Each test fails with its bug:
//! - 01-04: a transaction rewrites the journal's own inode (size, extent start, extent length, the
//!   extents flag) with everything else valid: the rw mount wrote it home and the next mount found no
//!   journal. Now the replayed inode is walked and must be the journal that was loaded: else read-only,
//!   nothing written.
//! - 05: the block bitmap calls the journal's blocks free: a file's data landed on the log. Now they are
//!   metadata, and a bitmap that calls them free mounts read-only.
//! - 06: a transaction names a block of the journal itself as a home: read-only, nothing written.
//! - 07: the replay keeps track of at most `replay_limit` log blocks; revoke records take no memory.
//! - 08: a valid journal with more than 64 MiB pending mounts (the copies are read from the log, never
//!   held), where the 64 MiB cap refused it.
//! - 09: the disks the item 161 and 172 reviews found (tests/fuzz/seeds.txt): no panic, no write
//!   outside, and a disk that mounted read-write still mounts after.
//! - 10: fuzz from disks with a pending journal: mount (replay), write, cut the power, mount again.

use crate::common::*;
use phai_ext4::crc::crc32c;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;
use std::time::Instant;

fn ro() -> MountOptions {
    MountOptions { time: T0, read_only: true, ..MountOptions::default() }
}
fn rw() -> MountOptions {
    MountOptions { time: T0, ..MountOptions::default() }
}

fn plain() -> MkfsOptions {
    MkfsOptions { metadata_csum: false, inode_ratio: 8192, journal_blocks: Some(1024), ..opts4k() }
}

/// A clean disk with files on it, and a pending transaction that rewrites the block holding the
/// journal's inode, the inode changed by `forge`.
fn journal_inode_forged(forge: impl Fn(&mut [u8])) -> Vec<u8> {
    let mut img = img_bytes(&mut base_clean(&plain(), 8 << 20));
    let g = geo(&img);
    let home = (g.jino_off / g.bs) as u64;
    let mut blk = img[home as usize * g.bs..(home as usize + 1) * g.bs].to_vec();
    let at = g.jino_off % g.bs;
    forge(&mut blk[at..at + 256]);
    write_log(&mut img, &[Txn { copies: vec![(home, blk)], revokes: vec![] }]);
    img
}

/// The rw mount of a forged disk: it mounts, read-only, writes nothing; and the disk still mounts.
fn forged_stays_mountable(img: Vec<u8>, what: &str) {
    let mut dev = mem_from(&img);
    {
        let mut fs = Fs::mount(&mut dev, rw()).unwrap_or_else(|e| panic!("{what}: rw mount {e:?}"));
        assert_eq!(fs.read_only_reason(), Some("the journal replay changes the journal's inode"), "{what}");
        assert!(fs.create(ROOT_INO, b"new", 0o644, 0, 0).is_err(), "{what}: a read-only mount wrote");
    }
    assert!(img_bytes(&mut dev) == img, "{what}: the refused replay wrote to the disk");
    // Mounted again, read-write and read-only: the same, the disk still mountable.
    Fs::mount(&mut dev, rw()).unwrap_or_else(|e| panic!("{what}: second mount {e:?}"));
    let mut fs = Fs::mount(&mut dev, ro()).unwrap_or_else(|e| panic!("{what}: ro mount {e:?}"));
    assert!(fs.lookup(ROOT_INO, b"d").is_ok(), "{what}");
}

#[test]
fn c180_01_replayed_journal_inode_size_refused() {
    let img = journal_inode_forged(|i| {
        pl32(i, 0x4, 8 * 4096);
        pl32(i, 0x6C, 0);
    });
    forged_stays_mountable(img, "size 8 blocks");
}

#[test]
fn c180_02_replayed_journal_inode_extent_start_refused() {
    let img = journal_inode_forged(|i| {
        let o = 0x28 + 12 + 8;
        let v = l32(i, o);
        pl32(i, o, v + 1);
    });
    forged_stays_mountable(img, "extent start +1");
}

#[test]
fn c180_03_replayed_journal_inode_extent_length_refused() {
    let img = journal_inode_forged(|i| {
        let o = 0x28 + 12 + 4;
        let v = l16(i, o);
        pl16(i, o, v / 2);
    });
    forged_stays_mountable(img, "extent length cut");
}

#[test]
fn c180_04_replayed_journal_inode_extents_flag_refused() {
    let img = journal_inode_forged(|i| {
        let v = l32(i, 0x20);
        pl32(i, 0x20, v & !0x80000);
    });
    forged_stays_mountable(img, "extents flag cleared");
}

#[test]
fn c180_05_bitmap_calling_the_journal_free_mounts_read_only() {
    let mut img = img_bytes(&mut base_clean(&plain(), 8 << 20));
    let g = geo(&img);
    let bm = g.bitmap as usize * g.bs;
    for b in g.jstart..g.jstart + g.jlen {
        let i = (b as usize) - g.first_data;
        img[bm + i / 8] &= !(1 << (i % 8));
    }
    let journal = img[g.jstart as usize * g.bs..(g.jstart + g.jlen) as usize * g.bs].to_vec();
    let mut dev = mem_from(&img);
    {
        let mut fs = Fs::mount(&mut dev, rw()).unwrap();
        assert_eq!(fs.read_only_reason(), Some("the block bitmap marks the journal free"));
        if let Ok(x) = fs.create(ROOT_INO, b"new", 0o644, 0, 0) {
            let _ = fs.write(x, 0, &[1u8; 9000]);
        }
        let _ = fs.sync();
    }
    let after = img_bytes(&mut dev);
    assert!(after[g.jstart as usize * g.bs..(g.jstart + g.jlen) as usize * g.bs] == journal[..], "a write landed on the journal");
    assert!(after == img, "a read-only mount wrote");
    Fs::mount(&mut dev, rw()).unwrap();
    // With the bitmap right, the journal's blocks are metadata: a check is clean, and a disk filled
    // with data leaves the log alone.
    let mut dev = base_clean(&plain(), 8 << 20);
    let mut fs = mount(&mut dev);
    assert_clean(&mut fs);
    let f = fs.create(ROOT_INO, b"fill", 0o644, 0, 0).unwrap();
    let mut off = 0;
    while fs.write(f, off, &[0x77; 65536]).is_ok() {
        off += 65536;
    }
    fs.sync().unwrap();
    assert_clean(&mut fs);
    fs.unmount().unwrap();
    let mut fs = mount_ro(&mut dev);
    assert_clean(&mut fs);
}

#[test]
fn c180_06_replay_over_the_journal_refused() {
    let mut img = img_bytes(&mut base_clean(&plain(), 8 << 20));
    let g = geo(&img);
    let home = g.jstart + g.jlen - 3;
    write_log(&mut img, &[Txn { copies: vec![(home, vec![0x5A; g.bs])], revokes: vec![] }]);
    let mut dev = mem_from(&img);
    {
        let fs = Fs::mount(&mut dev, rw()).unwrap();
        assert_eq!(fs.read_only_reason(), Some("the journal replays a block over the journal"));
    }
    assert!(img_bytes(&mut dev) == img, "the refused replay wrote to the disk");
}

/// A clean 4 KiB disk with checksums and a pending journal of `n` copies (homes from the free blocks
/// at the end) and `nrev` revoke records of blocks nothing journaled, plus a revoke of the first copy.
fn many_copies(n: usize, nrev: usize) -> (Vec<u8>, Vec<u64>) {
    let mut img = img_bytes(&mut fresh(16 << 20, &MkfsOptions { journal_blocks: Some(2048), ..opts4k() }));
    let blocks = (img.len() / 4096) as u64;
    let homes: Vec<u64> = (0..n as u64).map(|k| blocks - 1 - k).collect();
    let copies = homes.iter().map(|&h| (h, vec![(h % 251) as u8 + 1; 4096])).collect();
    let mut revokes: Vec<u64> = (0..nrev as u64).map(|k| 1_000_000 + k).collect();
    revokes.push(homes[0]);
    write_log(&mut img, &[Txn { copies, revokes }]);
    (img, homes)
}

#[test]
fn c180_07_replay_tracking_capped_revokes_free() {
    // 300 copies, 10,000 revoke records (20 revoke blocks).
    let (img, homes) = many_copies(300, 10_000);
    let lim = |n| MountOptions { replay_limit: n, ..rw() };
    // More log blocks than the limit: refused, nothing written.
    let mut dev = mem_from(&img);
    let r = Fs::mount(&mut dev, lim(200)).map(|_| ());
    assert_eq!(r, Err(Error::ReplayLimit));
    assert!(img_bytes(&mut dev) == img);
    // Within it (300 tags and 20 revoke blocks tracked, the 10,000 records not): replayed.
    let mut dev = mem_from(&img);
    let fs = Fs::mount(&mut dev, lim(330)).unwrap();
    assert_eq!(fs.read_only_reason(), None);
    assert_eq!(fs.replayed_blocks(), 299, "the revoked copy is not replayed");
    drop(fs);
    let after = img_bytes(&mut dev);
    assert!(after[homes[0] as usize * 4096..][..4096] == img[homes[0] as usize * 4096..][..4096], "revoked copy written");
    for &h in &homes[1..] {
        assert!(after[h as usize * 4096..][..4096].iter().all(|&b| b == (h % 251) as u8 + 1), "block {h} not replayed");
    }
    assert_eq!(DEFAULT_REPLAY_LIMIT, MountOptions::default().replay_limit);
}

#[test]
fn c180_08_journal_full_of_pending_blocks_mounts() {
    // The largest journal made, 64 MiB, all but full: a file of 16,300 blocks pending in it.
    let bs = 4096usize;
    let o = MkfsOptions { block_size: bs as u32, journal_blocks: Some(16384), inode_ratio: 1 << 20, ..opts4k() };
    let mut dev = fresh(160 << 20, &o);
    let n = 16_300usize;
    let mark = |k: usize, v: u8| {
        let mut b = vec![v; bs];
        b[..8].copy_from_slice(&(k as u64 | 0xF11E << 48).to_le_bytes());
        b
    };
    let f;
    {
        let mut fs = mount(&mut dev);
        f = fs.create(ROOT_INO, b"big", 0o644, 0, 0).unwrap();
        for k in 0..n {
            fs.write(f, (k * bs) as u64, &mark(k, 0x11)).unwrap();
        }
        fs.sync().unwrap();
        fs.unmount().unwrap();
    }
    let mut img = img_bytes(&mut dev);
    let mut homes = vec![0u64; n];
    let mut found = 0;
    for b in 0..img.len() / bs {
        let w = u64::from_le_bytes(img[b * bs..b * bs + 8].try_into().unwrap());
        if w >> 48 == 0xF11E && img[b * bs + 8] == 0x11 {
            homes[(w & 0xFFFF) as usize] = b as u64;
            found += 1;
        }
    }
    assert_eq!(found, n);
    let copies = (0..n).map(|k| (homes[k], mark(k, 0x22))).collect();
    write_log(&mut img, &[Txn { copies, revokes: vec![] }]);
    assert!(n * bs > 63 << 20);
    let t = Instant::now();
    let mut dev = mem_from(&img);
    let mut fs = Fs::mount(&mut dev, rw()).expect("a valid journal with 63 MiB pending mounts");
    eprintln!("replayed {} blocks of 4 KiB in {:?}", fs.replayed_blocks(), t.elapsed());
    assert_eq!(fs.replayed_blocks(), n);
    let mut buf = vec![0u8; bs];
    for k in [0, 1, n / 2, n - 1] {
        fs.read(f, (k * bs) as u64, &mut buf).unwrap();
        assert!(buf == mark(k, 0x22), "block {k} of the file not replayed");
    }
    fs.unmount().unwrap();
}

/// The disks kept in tests/fuzz/seeds.txt, rebuilt from their bases.
fn seeds() -> Vec<(String, Vec<u8>)> {
    let bases = fuzz_bases();
    let text = include_str!("fuzz/seeds.txt");
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let mut w = line.split_whitespace();
        let name = w.next().unwrap().to_string();
        let base = w.next().unwrap();
        let mut img = bases.iter().find(|b| b.0 == base).unwrap().1.clone();
        for p in w {
            let (o, v) = p.split_once('=').unwrap();
            let o = usize::from_str_radix(o, 16).unwrap();
            let v = u32::from_str_radix(v, 16).unwrap();
            pl32(&mut img, o, v);
        }
        out.push((name, img));
    }
    out
}

/// One round: a mount (ro or rw) with everything read; on rw a file written and synced; the power cut;
/// then the disk must mount again if the first mount was read-write. Gives (mounted, rw, unmountable,
/// wrote outside).
fn round(img: &[u8], rw_mount: bool) -> (bool, bool, bool, bool) {
    let size = img.len() as u64;
    let g = Guard { inner: mem_from(img), limit: size, bad: false };
    let opts = MountOptions { time: T0, read_only: !rw_mount, cache_blocks: 64, ..MountOptions::default() };
    let Ok(mut fs) = Fs::mount(g, opts) else { return (false, false, false, false) };
    exercise(&mut fs);
    let w = fs.read_only_reason().is_none();
    if w {
        if let Ok(x) = fs.create(ROOT_INO, b"new", 0o644, 0, 0) {
            let _ = fs.write(x, 0, &[1u8; 9000]);
        }
        let _ = fs.sync();
    }
    let mut g = fs.into_device();
    let bad = g.bad;
    let again = !w || Fs::mount(&mut g.inner, ro()).is_ok();
    (true, w, !again, bad)
}

#[test]
fn c180_09_review_seeds_no_panic_and_still_mount() {
    let seeds = seeds();
    assert_eq!(seeds.len(), 23);
    for (name, img) in &seeds {
        for rw_mount in [false, true] {
            let r = std::panic::catch_unwind(|| round(img, rw_mount));
            let Ok((_, _, unmountable, outside)) = r else { panic!("{name}: panicked (rw {rw_mount})") };
            assert!(!unmountable, "{name}: mounted read-write, then no longer mounts");
            assert!(!outside, "{name}: wrote outside the disk");
        }
    }
}

#[test]
fn c180_10_fuzz_pending_journal_replay_write_remount() {
    let n = rounds(500);
    let bases: Vec<(&str, Vec<u8>)> = fuzz_bases().into_iter().filter(|b| b.0.starts_with("pend")).collect();
    let ints: Vec<Vec<usize>> = bases
        .iter()
        .map(|b| (0..b.1.len() / 4).map(|k| k * 4).filter(|&o| l32(&b.1, o) != 0 && l32(&b.1, o) != 0xABAB_ABAB).collect())
        .collect();
    let seed: u64 = std::env::var("PHAI_FUZZ_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(180);
    let mut r = Rng(0x5EED_0180_0001 ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let t0 = Instant::now();
    // Every round's disk is drawn first (a base and the words changed in it), then the rounds are shared out.
    let mut work: Vec<Vec<u8>> = bases.iter().map(|b| b.1.clone()).collect();
    let mut plan: Vec<(usize, Vec<(usize, u32)>, bool)> = Vec::with_capacity(n);
    for _ in 0..n {
        let bi = r.below(bases.len() as u64) as usize;
        let img = &mut work[bi];
        let mut edits: Vec<(usize, u32)> = Vec::new();
        let mut sb_touched = false;
        for _ in 0..1 + r.below(4) {
            let iv = &ints[bi];
            let o = if r.chance(8) { (r.below(img.len() as u64 / 4) * 4) as usize } else { iv[r.below(iv.len() as u64) as usize] };
            let o = if r.chance(3) { (o + r.below(4) as usize) & !1 } else { o };
            if o + 4 > img.len() {
                continue;
            }
            sb_touched |= (1024..2048).contains(&o);
            let cur = l32(img, o);
            let v = match r.below(8) {
                0 => r.next() as u32,
                1 => cur ^ (1 << r.below(32)),
                2 => 0,
                3 => 0xFFFF_FFFF,
                4 => cur.wrapping_add(1),
                5 => cur.wrapping_sub(1),
                6 => l32(img, iv[r.below(iv.len() as u64) as usize]),
                _ => (cur & 0xFFFF_0000) | (r.next() as u32 & 0xFFFF),
            };
            pl32(img, o, v);
            edits.push((o, v));
        }
        if sb_touched && r.chance(2) {
            let c = crc32c(!0, &img[1024..1024 + 0x3FC]);
            pl32(img, 1024 + 0x3FC, c);
            edits.push((1024 + 0x3FC, c));
        }
        let rw_mount = !r.chance(3);
        // The working copy is the base again for the next round.
        for &(o, _) in &edits {
            img[o..o + 4].copy_from_slice(&bases[bi].1[o..o + 4]);
        }
        plan.push((bi, edits, rw_mount));
    }
    drop(work);
    let done = each(&plan, |i, (bi, edits, rw_mount)| {
        let (name, rw_mount) = (bases[*bi].0, *rw_mount);
        let mut img = bases[*bi].1.clone();
        for &(o, v) in edits {
            pl32(&mut img, o, v);
        }
        let t = Instant::now();
        let res = std::panic::catch_unwind(|| round(&img, rw_mount));
        let dt = t.elapsed().as_secs_f64();
        let Ok((m, w, unmountable, outside)) = res else { panic!("round {i} ({name}) panicked") };
        assert!(!unmountable, "round {i} ({name}): mounted read-write, then no longer mounts");
        assert!(!outside, "round {i} ({name}): wrote outside the disk");
        assert!(dt < 2.0, "round {i} ({name}) took {dt:.2}s");
        (m, w, dt)
    });
    let mounted = done.iter().filter(|d| d.0).count();
    let rwm = done.iter().filter(|d| d.1).count();
    let maxt = done.iter().fold(0f64, |a, d| a.max(d.2));
    eprintln!("{n} rounds in {:.1}s (slowest {maxt:.3}s): {mounted} mounted, {rwm} read-write", t0.elapsed().as_secs_f64());
    assert!(rwm > n / 4, "too few rounds reached a read-write mount: {rwm}");
}
