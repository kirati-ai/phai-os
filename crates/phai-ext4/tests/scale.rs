//! Size: a directory of 100,000 names, a file of 1 GiB on a sparse device. Nothing may grow as the
//! square of a count, so both finish in seconds.
use crate::common::*;
use phai_ext4::mkfs::MkfsOptions;
use phai_ext4::*;
use std::time::Instant;

#[test]
fn a_directory_of_100000_names() {
    // 20,000 by default (debug builds are slow); PHAI_SCALE_NAMES=100000 for the full size.
    let n: usize = std::env::var("PHAI_SCALE_NAMES").ok().and_then(|s| s.parse().ok()).unwrap_or(20_000);
    let o = MkfsOptions { inode_ratio: 4096, ..opts4k() };
    let mut fs = mount(fresh(1 << 30, &o));
    let d = fs.mkdir(ROOT_INO, b"many", 0o755, 0, 0).unwrap();
    let t = Instant::now();
    for k in 0..n {
        fs.create(d, format!("file-{k:06}").as_bytes(), 0o644, 0, 0).unwrap();
    }
    fs.sync().unwrap();
    eprintln!("{n} creates: {:?}", t.elapsed());
    let t = Instant::now();
    for k in (0..n).step_by(3) {
        fs.lookup(d, format!("file-{k:06}").as_bytes()).unwrap();
    }
    eprintln!("{} lookups: {:?}", n.div_ceil(3), t.elapsed());
    let dev = fs.unmount().unwrap();
    let mut fs = mount(dev);
    let t = Instant::now();
    assert_eq!(fs.list(d).unwrap().len(), n + 2);
    fs.lookup(d, format!("file-{:06}", n - 1).as_bytes()).unwrap();
    for k in (0..n).step_by(2) {
        fs.unlink(d, format!("file-{k:06}").as_bytes()).unwrap();
    }
    fs.sync().unwrap();
    eprintln!("readdir, lookup and {} unlinks after a remount: {:?}", n.div_ceil(2), t.elapsed());
    let t = Instant::now();
    assert_clean(&mut fs);
    eprintln!("check: {:?}", t.elapsed());
}

#[test]
fn a_file_of_one_gib() {
    let mut fs = mount(fresh(2 << 30, &opts4k()));
    let f = fs.create(ROOT_INO, b"big", 0o644, 0, 0).unwrap();
    let gib = 1u64 << 30;
    fs.write(f, gib - 3, b"end").unwrap();
    assert_eq!(fs.stat(f).unwrap().size, gib);
    let t = Instant::now();
    let chunk = data(9, 1 << 20);
    for k in 0..64u64 {
        fs.write(f, k << 20, &chunk).unwrap();
    }
    fs.sync().unwrap();
    eprintln!("64 MiB in 1 MiB writes: {:?}", t.elapsed());
    let mut b = vec![0u8; 1 << 20];
    fs.read(f, 63 << 20, &mut b).unwrap();
    assert_eq!(b, chunk);
    fs.read(f, 512 << 20, &mut b).unwrap();
    assert!(b.iter().all(|&x| x == 0));
    let mut e = [0u8; 3];
    fs.read(f, gib - 3, &mut e).unwrap();
    assert_eq!(&e, b"end");
    assert_clean(&mut fs);
    let t = Instant::now();
    fs.truncate(f, 0).unwrap();
    fs.sync().unwrap();
    eprintln!("truncate to 0: {:?}", t.elapsed());
    assert_clean(&mut fs);
    let dev = fs.unmount().unwrap();
    eprintln!("device holds {} MiB of 2048", dev.stored() >> 20);
}
