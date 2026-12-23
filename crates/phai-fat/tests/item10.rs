use crate::common::*;
use phai_fat::mkfs::{MkfsOptions, mkfs};
use phai_fat::*;

#[test]
fn backup_boot_sector_used_when_primary_corrupt() {
    let mut d = MemDev::new(70_000); // FAT32 (> 66,600 sectors) has backup boot sector at 6
    mkfs(&mut d, &MkfsOptions { fat_type: Some(FatType::Fat32), label: "BACKUP", ..MkfsOptions::default() }).unwrap();
    // Corrupt primary boot sector signature.
    d.set_byte(510, 0x00);
    d.set_byte(511, 0x00);
    let fs = Fs::mount(d, Options::default()).unwrap();
    assert!(fs.used_backup_boot());
}

#[test]
fn media_byte_mismatch_in_fat0_is_refused() {
    let mut d = MemDev::new(70_000);
    let g = mkfs(&mut d, &MkfsOptions { fat_type: Some(FatType::Fat32), label: "MEDIA", ..MkfsOptions::default() }).unwrap();
    let fat0_off = u64::from(g.reserved_sectors) * 512;
    d.set_byte(fat0_off, 0xF0); // BPB_Media is 0xF8
    assert!(matches!(Fs::mount(d, Options::default()), Err(Error::Corrupt(_))));
}

#[test]
fn crossed_chain_refused_on_write_immediately() {
    let mut d = MemDev::new(16_384);
    mkfs(&mut d, &MkfsOptions { fat_type: Some(FatType::Fat16), label: "CROSS", ..MkfsOptions::default() }).unwrap();
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let root = fs.root();
    let mut a = fs.create(&root, "a.txt", T0).unwrap();
    fs.write(&mut a, 0, b"aaaa", T0).unwrap();
    let mut b = fs.create(&root, "b.txt", T0).unwrap();
    fs.write(&mut b, 0, b"bbbb", T0).unwrap();
    let dev = fs.unmount().unwrap();

    // Re-mount and corrupt b's FAT chain to point to a's cluster.
    let mut fs = Fs::mount(dev, Options::default()).unwrap();
    let g = fs.geometry().clone();
    let a = fs.lookup(&fs.root(), "a.txt").unwrap();
    let b = fs.lookup(&fs.root(), "b.txt").unwrap();
    let mut buf = [0u8; 4];
    fs.read(&a, 0, &mut buf).unwrap();
    fs.read(&b, 0, &mut buf).unwrap();
    // Point b's first cluster to a's first cluster in raw FAT and reload.
    let mut dev = fs.unmount().unwrap();
    let a_cl = a.cluster;
    let b_cl = b.cluster;
    let fat_off = u64::from(g.reserved_sectors) * 512 + u64::from(b_cl) * 2;
    let bytes = a_cl.to_le_bytes();
    dev.set_byte(fat_off, bytes[0]);
    dev.set_byte(fat_off + 1, bytes[1]);
    let mut fs = Fs::mount(dev, Options::default()).unwrap();
    let a = fs.lookup(&fs.root(), "a.txt").unwrap();
    let mut b = fs.lookup(&fs.root(), "b.txt").unwrap();
    fs.read(&a, 0, &mut buf).unwrap();
    assert!(matches!(fs.write(&mut b, 0, b"xxxx", T0), Err(Error::Corrupt(_) | Error::ReadOnly)));
}

#[test]
fn update_atime_is_opt_in_on_read_at() {
    let mut d = MemDev::new(16_384);
    mkfs(&mut d, &MkfsOptions { fat_type: Some(FatType::Fat16), label: "ATIME", ..MkfsOptions::default() }).unwrap();
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let mut f = fs.create(&fs.root(), "t.txt", T0).unwrap();
    fs.write(&mut f, 0, b"hi", T0).unwrap();
    let d = fs.unmount().unwrap();

    let later = Timestamp { year: 2026, month: 12, day: 25, hour: 12, minute: 0, second: 0, centis: 0 };
    // Default (off): access date unchanged.
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let mut f = fs.lookup(&fs.root(), "t.txt").unwrap();
    let mut buf = [0u8; 4];
    fs.read_at(&mut f, 0, &mut buf, later).unwrap();
    assert_eq!(f.accessed.day, T0.day);
    let d = fs.unmount().unwrap();

    // Enabled: access date updated.
    let mut fs = Fs::mount(d, Options { update_atime: true, ..Options::default() }).unwrap();
    let mut f = fs.lookup(&fs.root(), "t.txt").unwrap();
    fs.read_at(&mut f, 0, &mut buf, later).unwrap();
    assert_eq!((f.accessed.year, f.accessed.month, f.accessed.day), (2026, 12, 25));
}

fn measure_fragmented_writes(runs: usize, writes: usize) -> std::time::Duration {
    let sectors = 70_000u64;
    let mut d = MemDev::new(sectors);
    let g = mkfs(
        &mut d,
        &MkfsOptions {
            fat_type: Some(FatType::Fat32),
            sectors_per_cluster: Some(1),
            label: "FRAG",
            ..MkfsOptions::default()
        },
    )
    .unwrap();
    let cb = g.cluster_bytes() as usize;
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let root = fs.root();
    let mut a = fs.create(&root, "a.bin", T0).unwrap();
    let mut b = fs.create(&root, "b.bin", T0).unwrap();
    let blk = vec![0x5au8; cb];
    for i in 0..runs {
        let off = (i as u64) * cb as u64;
        fs.write(&mut a, off, &blk, T0).unwrap();
        fs.write(&mut b, off, &blk, T0).unwrap();
    }
    let start = std::time::Instant::now();
    let patch = [0xa5u8; 16];
    for w in 0..writes {
        let off = ((w % runs) as u64) * cb as u64;
        fs.write(&mut a, off, &patch, T0).unwrap();
    }
    let elapsed = start.elapsed();
    let _ = fs.unmount().unwrap();
    elapsed
}

#[test]
fn fragmented_file_writes_scale_linearly() {
    let t1k = measure_fragmented_writes(1_000, 10_000);
    let t4k = measure_fragmented_writes(4_000, 10_000);
    // With O(log n) index lookup, 4,000 runs vs 1,000 runs must NOT grow quadratically (16x+).
    // Allow generous margin for debug/CI jitter while still failing badly on O(runs^2).
    assert!(
        t4k.as_secs_f64() < (t1k.as_secs_f64() * 8.0).max(0.5),
        "writes scaled super-linearly: 1k={t1k:?}, 4k={t4k:?}"
    );
}
