//! Item 162: Adversarial/lying FAT32 disks — bad BPB, cyclic/OOB/crossed chains, file size
//! exceeding chain, bad LFN checksum/sequence, lying FSInfo, and structured fuzzing.

use crate::common::*;
use phai_fat::*;

fn fat32() -> MemDev {
    kinds().remove(2).1
}

fn set16(d: &mut MemDev, at: u64, v: u16) {
    for (i, b) in v.to_le_bytes().iter().enumerate() {
        d.set_byte(at + i as u64, *b);
    }
}

fn set32(d: &mut MemDev, at: u64, v: u32) {
    for (i, b) in v.to_le_bytes().iter().enumerate() {
        d.set_byte(at + i as u64, *b);
    }
}

fn set_fat_both(d: &mut MemDev, fat: u64, fat_bytes: u64, c: u32, v: u32) {
    set32(d, fat + u64::from(c) * 4, v);
    set32(d, fat + fat_bytes + u64::from(c) * 4, v);
}

#[test]
fn c162_01_bpb_bad_sector_cluster_fat_root_rejected() {
    let base = fat32();
    let cases: [(&str, fn(&mut MemDev)); 5] = [
        ("sector 513", |d| set16(d, 11, 513)),
        ("cluster 3", |d| d.set_byte(13, 3)),
        ("fat count 0", |d| d.set_byte(16, 0)),
        ("fat count 5", |d| d.set_byte(16, 5)),
        ("root cluster 0", |d| set32(d, 44, 0)),
    ];
    for (label, mutate) in cases {
        let mut d = base.clone();
        // Corrupt backup boot sector too so primary is actually judged.
        d.set_byte(6 * 512 + 510, 0);
        mutate(&mut d);
        assert!(matches!(Fs::mount(d, Options::default()), Err(Error::NotFat(_))), "{label}");
    }
}

#[test]
fn c162_02_cluster_chain_loop_oob_and_shared_cluster_detected() {
    let mut fs = mount(fat32());
    let root = fs.root();
    let mut a = fs.create(&root, "a", T0).unwrap();
    fs.write(&mut a, 0, &[0x11; 1024], T0).unwrap();
    let mut b = fs.create(&root, "b", T0).unwrap();
    fs.write(&mut b, 0, &[0x22; 1024], T0).unwrap();
    let fat = u64::from(fs.geometry().reserved_sectors) * 512;
    let fat_bytes = u64::from(fs.geometry().fat_sectors) * 512;
    let dev = fs.unmount().unwrap();

    // Self-loop on file a.
    let mut looped = dev.clone();
    set_fat_both(&mut looped, fat, fat_bytes, a.cluster, a.cluster);
    let mut fsl = mount(looped);
    let fa = fsl.open("a").unwrap();
    assert!(matches!(fsl.read_all(&fa, 1 << 20), Err(Error::Corrupt(_))));
    assert!(!fsl.check().unwrap().is_clean());

    // OOB next cluster on file a.
    let mut oob = dev.clone();
    set_fat_both(&mut oob, fat, fat_bytes, a.cluster, 0x0FFF_FFF0);
    let mut fso = mount(oob);
    let fa = fso.open("a").unwrap();
    assert!(matches!(fso.read_all(&fa, 1 << 20), Err(Error::Corrupt(_))));

    // Shared (crossed) cluster: b points to a's cluster.
    let mut crossed = dev;
    set_fat_both(&mut crossed, fat, fat_bytes, b.cluster, a.cluster);
    let mut fsc = mount(crossed);
    assert!(!fsc.check().unwrap().is_clean());
    let mut fb = fsc.open("b").unwrap();
    assert!(matches!(fsc.write(&mut fb, 0, b"boom", T0), Err(Error::Corrupt(_) | Error::ReadOnly)));
}

#[test]
fn c162_03_file_size_exceeds_chain_rejected() {
    let mut fs = mount(fat32());
    let root = fs.root();
    let mut f = fs.create(&root, "short", T0).unwrap();
    fs.write(&mut f, 0, &[9; 1024], T0).unwrap();
    let fat = u64::from(fs.geometry().reserved_sectors) * 512;
    let fat_bytes = u64::from(fs.geometry().fat_sectors) * 512;
    let dev = fs.unmount().unwrap();

    // Cut chain after 1 cluster while directory entry still says 1024 bytes.
    let mut cut = dev;
    set_fat_both(&mut cut, fat, fat_bytes, f.cluster, 0x0FFF_FFFF);
    let mut fs2 = mount(cut);
    let ff = fs2.open("short").unwrap();
    // Read only 16 bytes inside cluster 0: succeeds unless `file_chain()` enforces `len != need` (file.rs:20).
    let mut buf = [0u8; 16];
    assert_eq!(fs2.read(&ff, 0, &mut buf), Err(Error::Corrupt("cluster chain shorter than its file")));
    assert!(matches!(fs2.read_all(&ff, 1 << 20), Err(Error::Corrupt(_))));
}

#[test]
fn c162_04_lfn_bad_checksum_and_missing_sequence_ignored() {
    let mut fs = mount(fat32());
    let root = fs.root();
    let mut f = fs.create(&root, "a_very_long_filename_here.txt", T0).unwrap();
    fs.write(&mut f, 0, b"hello", T0).unwrap();
    let data_off = u64::from(fs.geometry().first_data_sector) * 512;
    let dev = fs.unmount().unwrap();

    // Corrupt LFN checksum byte (offset 13) identically across ALL LFN slots of this entry so
    // `lfn_step` sees consistent checksums across pieces and ONLY `Lfn::finish` (name.rs:292)
    // comparing against the short entry catches it.
    let mut bad_csum = dev.clone();
    let mut flipped = 0usize;
    for slot in 0..8u64 {
        let base = data_off + slot * 32;
        if bad_csum.byte(base + 11) == 0x0F {
            let old = bad_csum.byte(base + 13);
            bad_csum.set_byte(base + 13, old ^ 0xFF);
            flipped += 1;
        }
    }
    assert!(flipped >= 2, "expected multi-slot LFN");
    let mut fs1 = mount(bad_csum);
    let entries = fs1.list(&fs1.root()).unwrap();
    // Must not panic, must not expose the corrupted long name, and must fall back to short name.
    assert_eq!(entries.len(), 1);
    assert!(!entries.iter().any(|e| e.name == "a_very_long_filename_here.txt"));

    // Corrupt LFN sequence number to break ordering (offset 0 in first slot).
    let mut bad_seq = dev;
    bad_seq.set_byte(data_off, 0x45);
    let mut fs2 = mount(bad_seq);
    let entries2 = fs2.list(&fs2.root()).unwrap();
    assert_eq!(entries2.len(), 1);
    assert!(!entries2.iter().any(|e| e.name == "a_very_long_filename_here.txt"));
}

#[test]
fn c162_05_fsinfo_lying_values_never_trusted() {
    let mut d = fat32();
    // Lie about free cluster count (huge value > total clusters).
    set32(&mut d, 512 + 488, 0x7FFF_FFFF);
    let mut fs = mount(d);
    assert_eq!(fs.fsinfo_free_hint(), None);
    let real = fs.free_clusters().unwrap();
    assert!(real > 0 && real < 100_000);
}

#[test]
fn c162_06_fuzz_mount_walk_read_write_fat32() {
    let n = rounds(300);
    let mut fs = mount(fat32());
    let root = fs.root();
    let d1 = fs.mkdir(&root, "dir", T0).unwrap();
    let mut f = fs.create(&d1, "file.bin", T0).unwrap();
    fs.write(&mut f, 0, &[0xAB; 2048], T0).unwrap();
    let base = fs.unmount().unwrap();

    let mut r = Rng(0xC162_0006_DEAD_BEEFu64);
    for round in 0..n {
        let mut img = base.clone();
        let muts = 1 + r.below(5);
        for _ in 0..muts {
            let off = r.below(400 * 512);
            img.set_byte(off, (r.next() & 0xFF) as u8);
        }
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if let Ok(mut fs) = Fs::mount(img, Options { read_only: r.chance(2), ..Options::default() }) {
                let root = fs.root();
                if let Ok(entries) = fs.list(&root) {
                    for e in entries.into_iter().take(8) {
                        if e.is_dir() {
                            let _ = fs.list(&e);
                        } else {
                            let _ = fs.read_all(&e, 16_384);
                        }
                    }
                }
                let _ = fs.check();
            }
        }));
        assert!(res.is_ok(), "round {round} panicked");
    }
}
