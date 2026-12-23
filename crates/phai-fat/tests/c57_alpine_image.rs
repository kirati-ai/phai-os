//! ค5.7: a FAT32 that the reference program made, read by phai-fat.
//!
//! `tests/images/fat.img.gz` is 64 MiB made on Phai Server (Alpine 3.24, Linux 6.18) by `mkfs.vfat -F 32`
//! (dosfstools 4.2) and filled by Linux's own vfat (`iocharset=utf8,shortname=mixed`) with the recipe in
//! `../phai-ext4/tests/images/make-images.sh`: Thai names (long names), a 20 MiB file, a 16 MiB file written as
//! holes (FAT has none: Linux wrote the zeros), and a directory of 50,000 names (8.3, upper case). FAT has no
//! symbolic or hard links, so the ext4 image's are not here. Beside it: `fat.files` (every file's SHA-256 as
//! Linux read it), `fat.mkfs` (mkfs.vfat -v's words and fsck.vfat -n's), `fat.img.sha256`.

use crate::common::MemDev;
use phai_crypto::Sha256;
use phai_fat::{BlockDevice, Entry, FatType, Fs, Options};
use std::collections::BTreeSet;
use std::path::PathBuf;

const IMAGE_LEN: usize = 64 << 20;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("images")
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn image() -> Vec<u8> {
    let gz = std::fs::read(dir().join("fat.img.gz")).expect("fat.img.gz");
    let img = phai_gzip::gunzip(&gz, IMAGE_LEN).expect("gunzip");
    assert_eq!(img.len(), IMAGE_LEN);
    let want = std::fs::read_to_string(dir().join("fat.img.sha256")).unwrap();
    assert_eq!(hex(&Sha256::digest(&img)), want.split_whitespace().next().unwrap(), "the image is not the one Alpine made");
    img
}

fn mount(img: &[u8], read_only: bool) -> Fs<MemDev> {
    let mut dev = MemDev::new((img.len() / 512) as u64);
    for (i, c) in img.chunks(1 << 20).enumerate() {
        dev.write((i << 11) as u64, c).unwrap();
    }
    Fs::mount(dev, Options { read_only, ..Options::default() }).expect("mount Alpine's FAT32")
}

/// The number after `before` in mkfs.vfat's words ("... has 2 32-bit FATs and 1 sector per cluster.").
fn number_after(text: &str, before: &str) -> u64 {
    let at = text.find(before).unwrap_or_else(|| panic!("fat.mkfs has no {before:?}")) + before.len();
    let s: String = text[at..].trim_start().chars().take_while(|c| c.is_ascii_hexdigit() || *c == 'x').collect();
    match s.strip_prefix("0x") {
        Some(h) => u64::from_str_radix(h, 16).unwrap(),
        None => s.parse().unwrap(),
    }
}

#[test]
fn the_boot_sector_is_what_mkfs_said() {
    let img = image();
    let fs = mount(&img, true);
    let words = std::fs::read_to_string(dir().join("fat.mkfs")).unwrap();
    let g = fs.geometry();
    assert_eq!(g.fat_type, FatType::Fat32);
    assert_eq!(g.bytes_per_sector as u64, number_after(&words, "logical sector size is"));
    assert_eq!(g.total_sectors as u64, number_after(&words, "with"));
    assert_eq!(g.fats as u64, number_after(&words, "filesystem has"));
    assert_eq!(g.sectors_per_cluster as u64, number_after(&words, "32-bit FATs and"));
    assert_eq!(g.fat_sectors as u64, number_after(&words, "FAT size is"));
    assert_eq!(g.clusters as u64, number_after(&words, "sectors, and provides"));
    assert_eq!(g.reserved_sectors as u64, number_after(&words, "There are"));
    assert_eq!(g.media as u64, number_after(&words, "using"));
    let id = words.split("Volume ID is ").nth(1).unwrap().split(',').next().unwrap();
    assert_eq!(format!("{:08x}", g.volume_id), id);
    assert_eq!(g.root_cluster, 2);
    assert!(!fs.was_dirty(), "Linux unmounted it cleanly");
    assert!(!fs.used_backup_boot());
}

fn sha256_of(fs: &mut Fs<MemDev>, f: &Entry) -> String {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut off = 0u64;
    while off < f.size as u64 {
        let n = fs.read(f, off, &mut buf).unwrap();
        assert!(n > 0, "{}: short read at {off}", f.name);
        h.update(&buf[..n]);
        off += n as u64;
    }
    assert_eq!(fs.read(f, off, &mut buf).unwrap(), 0);
    hex(&h.finish())
}

#[test]
fn every_file_reads_as_linux_read_it() {
    let img = image();
    let mut fs = mount(&img, true);
    let manifest = std::fs::read_to_string(dir().join("fat.files")).unwrap();
    let mut top = BTreeSet::new();
    let mut checked = 0;
    for line in manifest.lines() {
        let w: Vec<&str> = line.splitn(6, ' ').collect();
        let path = w[5];
        top.insert(path.split('/').next().unwrap().to_string());
        let e = fs.open(path).unwrap_or_else(|err| panic!("{path}: {err:?}"));
        // the name as Linux wrote it, case and Thai included
        assert_eq!(e.name, path.rsplit('/').next().unwrap(), "{path}: name");
        match w[0] {
            "f" => {
                assert!(!e.is_dir(), "{path}");
                assert_eq!(e.size as u64, w[2].parse::<u64>().unwrap(), "{path}: size");
                assert_eq!(sha256_of(&mut fs, &e), w[1], "{path}: SHA-256");
            }
            "d" => assert!(e.is_dir(), "{path}"),
            "m" => {
                let (first, last) = w[4].split_once("..").unwrap();
                let count: usize = w[3].parse().unwrap();
                let names = fs.list(&e).unwrap();
                assert_eq!(names.len(), count, "{path}: names");
                let set: BTreeSet<&str> = names.iter().map(|n| n.name.as_str()).collect();
                assert_eq!(set.len(), count, "{path}: a name twice");
                assert_eq!(*set.first().unwrap(), first);
                assert_eq!(*set.last().unwrap(), last);
                for n in &names {
                    assert!(!n.is_dir());
                    assert_eq!(n.size as u64, w[2].parse::<u64>().unwrap(), "{}", n.name);
                    assert_eq!(sha256_of(&mut fs, n), w[1], "{}", n.name);
                }
                // and each found by name (the lookup's index over 50,000 names)
                for n in names.iter().step_by(97) {
                    assert_eq!(fs.lookup(&e, &n.name).unwrap().name, n.name);
                }
                checked += count;
            }
            other => panic!("manifest: {other} (FAT has no links)"),
        }
        checked += 1;
    }
    let root = fs.root();
    let names: BTreeSet<String> = fs.list(&root).unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(names, top, "nothing on the disk the manifest does not name");
    assert!(checked > 50_000);
}

#[test]
fn phai_fat_s_check_agrees_with_fsck_vfat() {
    let img = image();
    let mut fs = mount(&img, true);
    let r = fs.check().unwrap();
    assert!(r.errors.is_empty(), "{:#?}", r.errors);
    assert_eq!(r.lost_clusters, 0);
    assert!(r.fats_equal);
    // fsck.vfat -n: "fat.img: F files, U/T clusters"
    let words = std::fs::read_to_string(dir().join("fat.mkfs")).unwrap();
    let last = words.lines().rev().find(|l| l.contains(" clusters")).expect("fsck.vfat's summary");
    let (files, clusters) = last.split_once(" files, ").unwrap();
    let files: u32 = files.rsplit(' ').next().unwrap().parse().unwrap();
    let (used, total) = clusters.split(' ').next().unwrap().split_once('/').unwrap();
    assert_eq!(r.used_clusters, used.parse::<u32>().unwrap(), "used clusters");
    assert_eq!(r.used_clusters + r.free_clusters, total.parse::<u32>().unwrap(), "clusters");
    // fsck.fat counts files and directories together, without the root; phai-fat's dirs has the root
    assert_eq!(r.files + r.dirs - 1, files, "files and directories");
    assert_eq!(fs.free_clusters().unwrap(), r.free_clusters);
}

/// phai-fat writes into Alpine's image: a Thai directory and file (long names), 500 of the 50,000 names removed and
/// 500 long ones added, the 20 MiB file cut; its own check, and the image read again. With `PHAI_C57_OUT=FILE` the
/// written image is saved, for `fsck.fat -n` on Alpine (the independent checker): done on 2026-12-21, clean
/// (server/HANDOFF.md, ค5.7).
#[test]
fn phai_fat_writes_alpine_s_image_and_it_stays_whole() {
    let img = image();
    let mut fs = mount(&img, false);
    let root = fs.root();
    let thai = fs.mkdir(&root, "เขียนโดยไผ่", crate::common::T0).unwrap();
    let mut f = fs.create(&thai, "ไฟล์ใหม่ของไผ่.txt", crate::common::T0).unwrap();
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    assert_eq!(fs.write(&mut f, 0, &data, crate::common::T0).unwrap(), data.len());
    let many = fs.open("many").unwrap();
    for i in 0..500 {
        fs.unlink(&many, &format!("N{:05}", i * 7)).unwrap();
        fs.create(&many, &format!("ชื่อยาว-{i:04}"), crate::common::T0).unwrap();
    }
    let mut big = fs.open("big20m.bin").unwrap();
    fs.truncate(&mut big, 5 << 20, crate::common::T0).unwrap();
    fs.sync().unwrap();
    let r = fs.check().unwrap();
    assert!(r.errors.is_empty(), "{:#?}", r.errors);
    let mut dev = fs.unmount().unwrap();
    let mut out = vec![0u8; img.len()];
    dev.read(0, &mut out).unwrap();
    if let Ok(p) = std::env::var("PHAI_C57_OUT") {
        std::fs::write(p, &out).unwrap();
    }
    let mut fs = mount(&out, true);
    let f = fs.open("เขียนโดยไผ่/ไฟล์ใหม่ของไผ่.txt").unwrap();
    assert_eq!(sha256_of(&mut fs, &f), hex(&Sha256::digest(&data)));
    let many = fs.open("many").unwrap();
    assert_eq!(fs.list(&many).unwrap().len(), 50_000);
    assert_eq!(fs.open("big20m.bin").unwrap().size, 5 << 20);
    assert!(!fs.was_dirty(), "unmounted clean");
    let r = fs.check().unwrap();
    assert!(r.errors.is_empty() && r.lost_clusters == 0 && r.fats_equal, "{r:#?}");
}
