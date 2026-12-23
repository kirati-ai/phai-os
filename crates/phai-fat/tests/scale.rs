//! What it must bear: a directory of 65,000 entries (and the 65,536-slot limit), and a file of 4 GiB less one
//! byte on a sparse device. Nothing may grow as the square of the count: the directory is timed at two sizes
//! and the time per call at the larger may not be many times that at the smaller.


use std::time::Instant;

use crate::common::*;
use phai_fat::*;

#[test]
fn a_directory_of_65000_entries() {
    let mut fs = mount(kinds().remove(2).1);
    let root = fs.root();
    let dir = fs.mkdir(&root, "big", T0).unwrap();
    let name = |i: u32| format!("F{i:07}.DAT");
    let t = Instant::now();
    for i in 0..16_000 {
        fs.create(&dir, &name(i), T0).unwrap();
    }
    let small = t.elapsed().as_secs_f64() / 16_000.0;
    let t = Instant::now();
    for i in 16_000..65_000 {
        fs.create(&dir, &name(i), T0).unwrap();
    }
    let large = t.elapsed().as_secs_f64() / 49_000.0;
    println!("create: {:.2} us per call for the first 16,000, {:.2} us for the next 49,000", small * 1e6, large * 1e6);
    assert!(large < small * 4.0 + 2e-6, "creating grows faster than the count: {small} then {large}");
    // The slots left (65,536 less '.', '..' and 65,000) fill; then the directory is full.
    for i in 65_000..65_534 {
        fs.create(&dir, &name(i), T0).unwrap();
    }
    assert_eq!(fs.create(&dir, &name(70_000), T0), Err(Error::DirFull));
    assert_eq!(fs.create(&dir, "a long name that needs three slots", T0), Err(Error::DirFull));
    let t = Instant::now();
    for i in (0..65_534).step_by(7) {
        assert_eq!(fs.lookup(&dir, &name(i).to_lowercase()).unwrap().name, name(i));
    }
    assert_eq!(fs.list(&dir).unwrap().len(), 65_534);
    println!("lookups and a full listing: {:.2} s", t.elapsed().as_secs_f64());
    clean(&mut fs);
    // Remount (the index is built again from the disk) and remove them all.
    let d = fs.unmount().unwrap();
    let mut fs = mount(d);
    let dir = fs.open("big").unwrap();
    let t = Instant::now();
    for i in 0..65_534 {
        fs.unlink(&dir, &name(i)).unwrap();
    }
    println!("unlink 65,534: {:.2} s", t.elapsed().as_secs_f64());
    fs.rmdir(&fs.root(), "big").unwrap();
    clean(&mut fs);
}

#[test]
fn a_file_of_4_gib_less_one_byte() {
    let mut d = MemDev::new(8_400_000);
    let g = mkfs(&mut d, &MkfsOptions { sectors_per_cluster: Some(64), ..MkfsOptions::default() }).unwrap();
    assert_eq!(g.fat_type, FatType::Fat32);
    let mut fs = mount(d);
    let free0 = fs.free_clusters().unwrap();
    let root = fs.root();
    let mut f = fs.create(&root, "huge.bin", T0).unwrap();
    let t = Instant::now();
    fs.truncate(&mut f, MAX_FILE_SIZE, T0).unwrap();
    println!("truncate to 4 GiB - 1: {:.2} s", t.elapsed().as_secs_f64());
    assert_eq!(f.size, u32::MAX);
    assert_eq!(fs.write(&mut f, MAX_FILE_SIZE - 1, b"AB", T0).unwrap(), 1);
    assert_eq!(fs.write(&mut f, MAX_FILE_SIZE, b"C", T0), Err(Error::FileTooLarge));
    fs.write(&mut f, 3_000_000_000, b"middle", T0).unwrap();
    let d = fs.unmount().unwrap();
    // The sparse device holds only what was written: metadata and two small pieces, not 4 GiB of zeros.
    assert!(d.blocks.len() < 5_000, "{} blocks held", d.blocks.len());
    let mut fs = mount(d);
    let f = fs.open("HUGE.BIN").unwrap();
    let mut b = [9u8; 8];
    assert_eq!(fs.read(&f, MAX_FILE_SIZE - 4, &mut b).unwrap(), 4);
    assert_eq!(&b[..4], &[0, 0, 0, b'A']);
    assert_eq!(fs.read(&f, 3_000_000_000 - 1, &mut b).unwrap(), 8);
    assert_eq!(&b, b"\0middle\0");
    assert_eq!(fs.read(&f, 1 << 31, &mut b).unwrap(), 8);
    assert_eq!(b, [0; 8]);
    let t = Instant::now();
    clean(&mut fs);
    println!("check: {:.2} s", t.elapsed().as_secs_f64());
    let mut f = f;
    fs.truncate(&mut f, 0, T0).unwrap();
    fs.unlink(&fs.root(), "huge.bin").unwrap();
    assert_eq!(fs.free_clusters().unwrap(), free0);
    clean(&mut fs);
}
