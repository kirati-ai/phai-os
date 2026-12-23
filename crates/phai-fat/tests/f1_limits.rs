//! As `f1_hostile.rs`, of what is new with it: a mount that reads too much, a file in too many pieces, and why a volume is
//! read-only.
use crate::common::*;
use phai_fat::*;

const EOC: u32 = 0x0FFF_FFFF;

fn fat_many(d: &mut MemDev, g: &Geometry, es: impl Iterator<Item = (u32, u32)>) {
    for (c, v) in es {
        let off = u64::from(c) * 4;
        for copy in 0..u64::from(g.fats) {
            let lba = u64::from(g.reserved_sectors) + copy * u64::from(g.fat_sectors) + off / 512;
            let b = d.blocks.entry(lba).or_insert_with(|| Box::new([0u8; 512]));
            let i = (off % 512) as usize;
            b[i..i + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
}
fn root_entry(d: &mut MemDev, g: &Geometry, name: &[u8; 11], c: u32, size: u32) {
    let b = d.blocks.entry(u64::from(g.first_data_sector)).or_insert_with(|| Box::new([0u8; 512]));
    b[..11].copy_from_slice(name);
    b[11] = 0x20;
    b[20..22].copy_from_slice(&((c >> 16) as u16).to_le_bytes());
    b[26..28].copy_from_slice(&(c as u16).to_le_bytes());
    b[28..32].copy_from_slice(&size.to_le_bytes());
}

/// `n` clusters from 3 on, every other one.
fn scattered(n: u32) -> MemDev {
    let mut d = volume(FatType::Fat32, u64::from(n) * 2 + 60_000, Some(1));
    let g = Fs::mount(d.clone(), Options { read_only: true, ..Options::default() }).unwrap().geometry().clone();
    fat_many(&mut d, &g, (0..n).map(|i| (3 + 2 * i, if i + 1 < n { 5 + 2 * i } else { EOC })));
    root_entry(&mut d, &g, b"F       BIN", 3, n * 512);
    d
}

#[test]
fn a_file_in_too_many_pieces_is_refused_and_the_rest_works() {
    let most = 1u32 << 20;
    let mut fs = mount(scattered(most + 1));
    let r = fs.root();
    let f = fs.lookup(&r, "F.BIN").unwrap();
    assert_eq!(fs.read(&f, 0, &mut [0; 8]), Err(Error::NoMemory));
    let mut g = fs.create(&r, "G", T0).unwrap();
    assert_eq!(fs.write(&mut g, 0, b"all right", T0), Ok(9));
    fs.unlink(&r, "F.BIN").unwrap();
    clean(&mut fs);

    // One that has as many as it may: it does not grow by another, and is as it was.
    let mut fs = mount(scattered(most));
    let r = fs.root();
    let mut f = fs.lookup(&r, "F.BIN").unwrap();
    let size = f.size;
    assert_eq!(fs.read(&f, 0, &mut [0; 8]), Ok(8));
    assert_eq!(fs.write(&mut f, u64::from(size), &[1; 512], T0), Err(Error::NoMemory));
    assert_eq!(fs.truncate(&mut f, u64::from(size) + 5000, T0), Err(Error::NoMemory));
    assert_eq!((f.size, fs.read(&f, u64::from(size) - 8, &mut [0; 8]), fs.is_read_only()), (size, Ok(8), false));
    let r = fs.check().unwrap();
    assert!(r.lost_clusters == 0 && r.errors.iter().all(|e| e.contains("NoMemory")), "{r:?}");
}

struct Counted(MemDev, u64);
impl BlockDevice for Counted {
    fn blocks(&self) -> u64 {
        self.0.count
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        self.1 += buf.len() as u64;
        self.0.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        self.0.write(lba, buf)
    }
}

/// 3,000 directories of a cluster of 32 KiB, 96 MB to read; and a FAT that is larger than may be read.
#[test]
fn a_mount_reads_no_more_than_it_may() {
    let mut fs = mount(volume(FatType::Fat32, 70_000 * 64, Some(64)));
    let mut at = fs.root();
    for i in 0..3000 {
        if i % 50 == 0 {
            at = fs.root();
        }
        at = fs.mkdir(&at, &format!("D{i}"), T0).unwrap();
    }
    let d = fs.unmount().unwrap();
    let mib = 1u64 << 20;
    for (limit, why) in [(0, None), (100 * mib, None), (20 * mib, Some("its checks read more than the mount may")), (100_000, Some("its checks read more than the mount may"))] {
        let mut fs = Fs::mount(Counted(d.clone(), 0), Options { scan_limit: limit, ..Options::default() }).unwrap();
        assert_eq!(fs.read_only_reason(), why, "{limit}");
        assert!(fs.open("D50/D51/D52").is_ok());
        let read = fs.unmount().unwrap().1;
        assert!(why.is_none() || read < limit + 3 * mib, "{read} read, {limit} allowed");
    }
}

#[test]
fn a_read_only_volume_says_why() {
    let d = volume(FatType::Fat32, 70_000, Some(1));
    let why = |d: MemDev, o: Options| Fs::mount(d, o).unwrap().read_only_reason();
    assert_eq!(why(d.clone(), Options::default()), None);
    assert_eq!(why(d.clone(), Options { read_only: true, ..Options::default() }), Some("mounted read-only"));
    assert_eq!(why(d.clone(), Options { memory_budget: 1000, ..Options::default() }), Some("its checks need more memory than the mount may keep"));
    let g = Fs::mount(d.clone(), Options::default()).unwrap().geometry().clone();
    let mut x = d.clone();
    root_entry(&mut x, &g, b"F       BIN", 9, 100);
    assert_eq!(why(x, Options::default()), Some("two owners of one cluster, or a chain into a free one"));
    let mut x = d;
    root_entry(&mut x, &g, b"F       BIN", 0, 100);
    assert_eq!(why(x, Options::default()), Some("a file with bytes and no cluster"));
}
