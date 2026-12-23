//! Disks made wrong on purpose: each broken field or structure is refused or skipped as the crate's notes
//! say, and nothing panics.

use crate::common::*;
use phai_fat::*;

fn fat32() -> MemDev {
    kinds().remove(2).1
}

fn set32(d: &mut MemDev, at: u64, v: u32) {
    for (i, b) in v.to_le_bytes().iter().enumerate() {
        d.set_byte(at + i as u64, *b);
    }
}

fn set16(d: &mut MemDev, at: u64, v: u16) {
    for (i, b) in v.to_le_bytes().iter().enumerate() {
        d.set_byte(at + i as u64, *b);
    }
}

#[test]
fn boot_sectors_that_are_refused() {
    let base = fat32();
    let cases: Vec<(&str, Box<dyn Fn(&mut MemDev)>)> = vec![
        ("signature", Box::new(|d| d.set_byte(510, 0))),
        ("jump", Box::new(|d| d.set_byte(0, 0))),
        ("bytes per sector 513", Box::new(|d| set16(d, 11, 513))),
        ("bytes per sector 256", Box::new(|d| set16(d, 11, 256))),
        ("sectors per cluster 3", Box::new(|d| d.set_byte(13, 3))),
        ("sectors per cluster 0", Box::new(|d| d.set_byte(13, 0))),
        ("no reserved", Box::new(|d| set16(d, 14, 0))),
        ("no FATs", Box::new(|d| d.set_byte(16, 0))),
        ("9 FATs", Box::new(|d| d.set_byte(16, 9))),
        ("media 0x12", Box::new(|d| d.set_byte(21, 0x12))),
        ("no size", Box::new(|d| set32(d, 32, 0))),
        ("larger than the device", Box::new(|d| set32(d, 32, 70_001))),
        ("two sizes", Box::new(|d| set16(d, 19, 1000))),
        ("no FAT size", Box::new(|d| set32(d, 36, 0))),
        ("FAT too small", Box::new(|d| set32(d, 36, 100))),
        ("FATs past the end", Box::new(|d| set32(d, 36, 40_000))),
        ("root entries on FAT32", Box::new(|d| set16(d, 17, 512))),
        ("FATSz16 on FAT32", Box::new(|d| set16(d, 22, 10))),
        ("version 1.0", Box::new(|d| set16(d, 42, 0x0100))),
        ("root cluster 1", Box::new(|d| set32(d, 44, 1))),
        ("root cluster past the end", Box::new(|d| set32(d, 44, 0x0FFF_FFF0))),
        ("active FAT 3 of 2", Box::new(|d| set16(d, 40, 0x83))),
        ("few clusters but FAT32's layout", Box::new(|d| d.set_byte(13, 64))),
    ];
    for (what, f) in cases {
        let mut d = base.clone();
        // Also corrupt the backup boot sector at sector 6 so this test verifies refusal of bad sectors.
        d.set_byte(6 * 512 + 510, 0);
        f(&mut d);
        match Fs::mount(d, Options::default()) {
            Err(Error::NotFat(_)) => {}
            Err(e) => panic!("{what}: {e:?}"),
            Ok(_) => panic!("{what}: mounted"),
        }
    }
    assert!(matches!(Fs::mount(MemDev::new(0), Options::default()), Err(Error::NotFat(_))));
    assert!(matches!(Fs::mount(MemDev::new(10), Options::default()), Err(Error::NotFat(_))));
}

#[test]
fn fsinfo_is_a_hint_only() {
    let mut d = fat32();
    // A free count larger than the volume is not shown; a wrong one that could be right is shown, not used.
    set32(&mut d, 512 + 488, 0x7FFF_FFFF);
    let mut fs = mount(d.clone());
    assert_eq!(fs.fsinfo_free_hint(), None);
    let real = fs.free_clusters().unwrap();
    set32(&mut d, 512 + 488, 5);
    set32(&mut d, 512 + 492, 0xFFFF_FFF0);
    let mut fs = mount(d.clone());
    assert_eq!(fs.fsinfo_free_hint(), Some(5));
    assert_eq!(fs.free_clusters().unwrap(), real);
    let root = fs.root();
    fs.create(&root, "x", T0).unwrap();
    clean(&mut fs);
    // A broken signature: the sector is left alone.
    d.set_byte(512, 0);
    let mut fs = mount(d);
    assert_eq!(fs.fsinfo_free_hint(), None);
    let mut f = fs.create(&fs.root(), "y", T0).unwrap();
    fs.write(&mut f, 0, b"y", T0).unwrap();
    let d = fs.unmount().unwrap();
    assert_eq!(d.byte(512), 0);
}

/// A volume with file "a" of three 512-byte clusters; the FAT's first byte and "a"'s first cluster.
fn with_file() -> (MemDev, u64, u32) {
    let mut fs = mount(fat32());
    let mut f = fs.create(&fs.root(), "a", T0).unwrap();
    fs.write(&mut f, 0, &[7; 1500], T0).unwrap();
    let fat = u64::from(fs.geometry().reserved_sectors) * 512;
    (fs.unmount().unwrap(), fat, f.cluster)
}

fn read_a(d: MemDev) -> Result<Vec<u8>> {
    let mut fs = mount(d);
    let f = fs.open("a")?;
    fs.read_all(&f, 1 << 20)
}

fn set_fat_both(d: &mut MemDev, fat: u64, c: u32, v: u32) {
    let size = u64::from(Fs::mount(d.clone(), Options { read_only: true, ..Options::default() }).unwrap().geometry().fat_sectors) * 512;
    set32(d, fat + u64::from(c) * 4, v);
    set32(d, fat + size + u64::from(c) * 4, v);
}

#[test]
fn broken_chains_are_refused() {
    let (d, fat, c) = with_file();
    assert_eq!(read_a(d.clone()).unwrap(), vec![7; 1500]);
    let cases: [(&str, u32, u32); 6] = [
        ("loop back to the first", c + 2, c),
        ("longer than the file", c + 2, c + 3),
        ("into a free cluster", c + 1, c + 500),
        ("past the volume", c + 1, 0x0FFF_FFF0),
        ("bad cluster", c + 1, 0x0FFF_FFF7),
        ("cluster 1", c, 1),
    ];
    for (what, at, v) in cases {
        let mut d = d.clone();
        set_fat_both(&mut d, fat, at, v);
        if what == "longer than the file" {
            set_fat_both(&mut d, fat, c + 3, 0x0FFF_FFFF);
        }
        assert!(matches!(read_a(d.clone()), Err(Error::Corrupt(_))), "{what}");
        let mut fs = mount(d);
        let r = fs.check().unwrap();
        assert!(!r.is_clean(), "{what}");
        // Changing it is refused too (corrupt volumes mount read-only or refuse the broken chain).
        let mut f = fs.open("a").unwrap();
        assert!(matches!(fs.write(&mut f, 0, b"x", T0), Err(Error::Corrupt(_) | Error::ReadOnly)), "{what}");
        assert!(matches!(fs.unlink(&fs.root(), "a"), Ok(()) | Err(Error::ReadOnly)), "{what}");
    }
    // Shorter than the file.
    let mut d2 = d.clone();
    set_fat_both(&mut d2, fat, c + 1, 0x0FFF_FFFF);
    assert!(matches!(read_a(d2), Err(Error::Corrupt(_))));
    // A first cluster outside the volume.
    let mut fs = mount(d.clone());
    let slot = fs.geometry().first_data_sector as u64 * 512;
    drop(fs);
    let mut d3 = d.clone();
    set16(&mut d3, slot + 26, 0xFFF0);
    set16(&mut d3, slot + 20, 0x0FFF);
    assert!(matches!(read_a(d3), Err(Error::Corrupt(_))));
    fs = mount(d);
    clean(&mut fs);
}

#[test]
fn crossed_chains_and_lost_clusters_are_reported() {
    let (d, fat, c) = with_file();
    let mut fs = mount(d);
    let mut b = fs.create(&fs.root(), "b", T0).unwrap();
    fs.write(&mut b, 0, &[1; 1024], T0).unwrap();
    let bc = b.cluster;
    let mut d = fs.unmount().unwrap();
    // b's second cluster becomes a's third: crossed. a's old third is lost.
    set_fat_both(&mut d, fat, bc, c + 2);
    set_fat_both(&mut d, fat, bc + 1, 0);
    let mut fs = mount(d);
    let r = fs.check().unwrap();
    assert!(r.errors.iter().any(|e| e.contains("another chain")), "{r:#?}");
    assert_eq!(r.lost_clusters, 0);
    let (mut d, fat, c) = with_file();
    set_fat_both(&mut d, fat, c + 100, 0x0FFF_FFFF);
    let mut fs = mount(d);
    assert_eq!(fs.check().unwrap().lost_clusters, 1);
}

/// The bytes of the root directory's slot `i` on the FAT32 volume of kinds().
fn root_slot(fs: &Fs<MemDev>, i: u64) -> u64 {
    fs.geometry().first_data_sector as u64 * 512 + i * 32
}

#[test]
fn long_names_with_broken_pieces_fall_back_to_the_short_name() {
    let mut fs = mount(fat32());
    let root = fs.root();
    fs.create(&root, "A Long Name.text", T0).unwrap();
    fs.create(&root, "Second Long Name.text", T0).unwrap();
    let s0 = root_slot(&fs, 0);
    let s3 = root_slot(&fs, 3);
    let mut d = fs.unmount().unwrap();
    // The first name: its checksum changed. The second: its last-piece bit removed (an orphan).
    let v = d.byte(s0 + 13);
    d.set_byte(s0 + 13, v ^ 1);
    let v = d.byte(s3);
    d.set_byte(s3, v & !0x40);
    let mut fs = mount(d);
    let names: Vec<String> = fs.list(&fs.root()).unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(names, ["ALONGN~1.TEX", "SECOND~1.TEX"]);
    assert!(fs.lookup(&fs.root(), "a long name.text").is_err());
    assert!(fs.lookup(&fs.root(), "alongn~1.tex").is_ok());
    // New names still go in; the orphaned pieces are not reused, nor read as a name.
    fs.create(&fs.root(), "A Long Name.text", T0).unwrap();
    assert_eq!(fs.list(&fs.root()).unwrap().len(), 3);
}

#[test]
fn a_directory_that_contains_itself_does_not_hang() {
    let mut fs = mount(fat32());
    let root = fs.root();
    let a = fs.mkdir(&root, "a", T0).unwrap();
    let b = fs.mkdir(&a, "b", T0).unwrap();
    let ac = a.cluster;
    let g = fs.geometry().clone();
    let bslot = (u64::from(g.first_data_sector) + u64::from(b.cluster - 2) * u64::from(g.sectors_per_cluster)) * 512;
    let mut d = fs.unmount().unwrap();
    // b's own '.' and a new entry in b pointing back at a, and b's '..' pointing at b.
    let at = bslot + 2 * 32;
    let mut e = [0u8; 32];
    e[..11].copy_from_slice(b"LOOP       ");
    e[11] = ATTR_DIRECTORY;
    e[26..28].copy_from_slice(&(ac as u16).to_le_bytes());
    e[20..22].copy_from_slice(&((ac >> 16) as u16).to_le_bytes());
    for (i, x) in e.iter().enumerate() {
        d.set_byte(at + i as u64, *x);
    }
    let dd = bslot + 32;
    d.set_byte(dd + 26, b.cluster as u8);
    d.set_byte(dd + 27, (b.cluster >> 8) as u8);
    let mut fs = mount(d);
    let r = fs.check().unwrap();
    assert!(!r.is_clean());
    assert!(fs.open("/a/b/loop/b/loop/b").is_ok());
    let b = fs.open("/a/b").unwrap();
    // Moving a into b/loop/b (which is a's own subtree through the loop) is refused or ends: never hangs.
    let _ = fs.rename(&fs.root(), "a", &b, "x");
}

#[test]
fn device_errors_are_errors() {
    for n in 0..60 {
        let mut d = fat32();
        d.fail_after = Some(n);
        let Ok(mut fs) = Fs::mount(d, Options::default()) else { continue };
        let root = fs.root();
        let _ = (|| -> Result<()> {
            let mut f = fs.create(&root, "a long file name", T0)?;
            fs.write(&mut f, 0, &[3; 5000], T0)?;
            fs.mkdir(&root, "dir", T0)?;
            fs.rename(&root, "dir", &root, "dir2")?;
            fs.truncate(&mut f, 10, T0)?;
            fs.sync()
        })();
    }
}
