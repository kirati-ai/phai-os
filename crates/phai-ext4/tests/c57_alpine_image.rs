//! ค5.7: an ext4 that the reference program made, read by phai-ext4.
//!
//! `tests/images/ext4.img.gz` is 64 MiB made on Phai Server (Alpine 3.24, Linux 6.18) by `mkfs.ext4` with its
//! defaults (e2fsprogs 1.47.4) and filled by Linux's own ext4 (`tests/images/make-images.sh`, the whole recipe):
//! Thai names, a 20 MiB file, a 16 MiB file with holes, fast and slow symbolic links, hard links, and a
//! directory of 50,000 names (hashed, `dir_index`). Beside it: `ext4.files` (every file's SHA-256 as Linux read
//! it), `ext4.dumpe2fs` (`dumpe2fs -h`), `ext4.e2fsck` (`e2fsck -fn`: clean), `ext4.img.sha256`.
//! Nothing here was written by Phai: every fact checked is the reference program's.

use phai_crypto::Sha256;
use phai_ext4::{BlockDevice, FileType, Fs, MemDevice, MountOptions, SUPPORTED_INCOMPAT};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

const IMAGE_LEN: usize = 64 << 20;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("images")
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn image() -> Vec<u8> {
    let gz = std::fs::read(dir().join("ext4.img.gz")).expect("ext4.img.gz");
    let img = phai_gzip::gunzip(&gz, IMAGE_LEN).expect("gunzip");
    assert_eq!(img.len(), IMAGE_LEN);
    let want = std::fs::read_to_string(dir().join("ext4.img.sha256")).unwrap();
    assert_eq!(hex(&Sha256::digest(&img)), want.split_whitespace().next().unwrap(), "the image is not the one Alpine made");
    img
}

fn mount(img: &[u8]) -> Fs<MemDevice> {
    let mut dev = MemDevice::new(img.len() as u64);
    for (i, c) in img.chunks(1 << 20).enumerate() {
        dev.write_at((i << 20) as u64, c).unwrap();
    }
    Fs::mount(dev, MountOptions { read_only: true, ..MountOptions::default() }).expect("mount Alpine's ext4")
}

/// `dumpe2fs -h`'s lines as name -> value.
fn dumpe2fs() -> BTreeMap<String, String> {
    std::fs::read_to_string(dir().join("ext4.dumpe2fs"))
        .unwrap()
        .lines()
        .filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
        .collect()
}

fn le(b: &[u8], at: usize, n: usize) -> u64 {
    b[at..at + n].iter().rev().fold(0, |a, &x| a << 8 | x as u64)
}

/// The feature names dumpe2fs prints, by (word, bit), from the ext4 documentation's superblock table.
const FEATURES: &[(&str, usize, u32)] = &[
    ("dir_prealloc", 0x5C, 0x1),
    ("imagic_inodes", 0x5C, 0x2),
    ("has_journal", 0x5C, 0x4),
    ("ext_attr", 0x5C, 0x8),
    ("resize_inode", 0x5C, 0x10),
    ("dir_index", 0x5C, 0x20),
    ("sparse_super2", 0x5C, 0x200),
    ("fast_commit", 0x5C, 0x400),
    ("stable_inodes", 0x5C, 0x800),
    ("orphan_file", 0x5C, 0x1000),
    ("compression", 0x60, 0x1),
    ("filetype", 0x60, 0x2),
    ("needs_recovery", 0x60, 0x4),
    ("journal_dev", 0x60, 0x8),
    ("meta_bg", 0x60, 0x10),
    ("extent", 0x60, 0x40),
    ("64bit", 0x60, 0x80),
    ("mmp", 0x60, 0x100),
    ("flex_bg", 0x60, 0x200),
    ("ea_inode", 0x60, 0x400),
    ("dirdata", 0x60, 0x1000),
    ("metadata_csum_seed", 0x60, 0x2000),
    ("large_dir", 0x60, 0x4000),
    ("inline_data", 0x60, 0x8000),
    ("encrypt", 0x60, 0x10000),
    ("casefold", 0x60, 0x20000),
    ("sparse_super", 0x64, 0x1),
    ("large_file", 0x64, 0x2),
    ("huge_file", 0x64, 0x8),
    ("uninit_bg", 0x64, 0x10),
    ("dir_nlink", 0x64, 0x20),
    ("extra_isize", 0x64, 0x40),
    ("quota", 0x64, 0x100),
    ("bigalloc", 0x64, 0x200),
    ("metadata_csum", 0x64, 0x400),
    ("read-only", 0x64, 0x1000),
    ("project", 0x64, 0x2000),
    ("shared_blocks", 0x64, 0x4000),
    ("verity", 0x64, 0x8000),
    ("orphan_present", 0x64, 0x10000),
];

#[test]
fn the_superblock_is_what_dumpe2fs_says() {
    let img = image();
    let sb = &img[1024..2048];
    let d = dumpe2fs();
    let n = |k: &str| -> u64 { d[k].split_whitespace().next().unwrap().parse().unwrap_or_else(|_| panic!("{k}: {}", d[k])) };
    assert_eq!(le(sb, 0x38, 2), 0xEF53);
    assert_eq!(le(sb, 0x00, 4), n("Inode count"));
    assert_eq!(le(sb, 0x04, 4) | le(sb, 0x150, 4) << 32, n("Block count"));
    assert_eq!(le(sb, 0x08, 4) | le(sb, 0x154, 4) << 32, n("Reserved block count"));
    assert_eq!(le(sb, 0x0C, 4) | le(sb, 0x158, 4) << 32, n("Free blocks"));
    assert_eq!(le(sb, 0x10, 4), n("Free inodes"));
    assert_eq!(le(sb, 0x14, 4), n("First block"));
    assert_eq!(1024 << le(sb, 0x18, 4), n("Block size"));
    assert_eq!(le(sb, 0x20, 4), n("Blocks per group"));
    assert_eq!(le(sb, 0x28, 4), n("Inodes per group"));
    assert_eq!(le(sb, 0x54, 4), n("First inode"));
    assert_eq!(le(sb, 0x58, 2), n("Inode size"));
    assert_eq!(le(sb, 0xE0, 4), n("Journal inode"));
    assert_eq!(le(sb, 0xFE, 2), n("Group descriptor size"));
    assert_eq!(le(sb, 0xCE, 2), n("Reserved GDT blocks"));
    assert_eq!(1u64 << sb[0x174], n("Flex block group size"));
    assert_eq!(le(sb, 0x15C, 2), n("Required extra isize"));
    assert_eq!(format!("0x{:08x}", le(sb, 0x270, 4)), d["Checksum seed"]);
    let uuid = &sb[0x68..0x78];
    let u = hex(uuid);
    assert_eq!(format!("{}-{}-{}-{}-{}", &u[..8], &u[8..12], &u[12..16], &u[16..20], &u[20..]), d["Filesystem UUID"]);
    assert_eq!(d["Filesystem state"], "clean");
    assert_eq!(le(sb, 0x3A, 2) & 1, 1, "state: cleanly unmounted");
    assert_eq!(d["Checksum type"], "crc32c");
    assert_eq!(format!("0x{:08x}", le(sb, 0x3FC, 4)), d["Checksum"]);
    // every feature dumpe2fs names is set, and no other
    let named: BTreeSet<&str> = d["Filesystem features"].split_whitespace().collect();
    let set: BTreeSet<&str> = FEATURES.iter().filter(|(_, at, bit)| le(sb, *at, 4) as u32 & bit != 0).map(|f| f.0).collect();
    assert_eq!(set, named);
    // the defaults this plan expected (kernel-c5-plan ค5.3), and Alpine's orphan_file and metadata_csum_seed
    for f in [
        "has_journal", "ext_attr", "resize_inode", "dir_index", "filetype", "extent", "64bit", "flex_bg", "sparse_super",
        "large_file", "huge_file", "dir_nlink", "extra_isize", "metadata_csum", "orphan_file", "metadata_csum_seed",
    ] {
        assert!(named.contains(f), "{f}");
    }
    // phai-ext4 accepts every incompat feature of it (one it did not know would refuse the mount)
    assert_eq!(le(sb, 0x60, 4) as u32 & !SUPPORTED_INCOMPAT, 0, "incompat features phai-ext4 does not take");
}

#[test]
fn phai_ext4_sees_the_same_file_system() {
    let img = image();
    let d = dumpe2fs();
    let n = |k: &str| -> u64 { d[k].split_whitespace().next().unwrap().parse().unwrap() };
    // read-write (on the memory copy): every ro_compat feature of Alpine's defaults is one phai-ext4 writes
    let mut dev = MemDevice::new(img.len() as u64);
    dev.write_at(0, &img).unwrap();
    let mut fs = Fs::mount(dev, MountOptions::default()).expect("mount Alpine's ext4 read-write");
    assert_eq!(fs.read_only_reason(), None, "Alpine's default ext4 is writable by phai-ext4");
    assert_eq!(fs.block_size() as u64, n("Block size"));
    assert_eq!(fs.blocks(), n("Block count"));
    let (free_blocks, free_inodes) = fs.free_counts().unwrap();
    assert_eq!((free_blocks, free_inodes as u64), (n("Free blocks"), n("Free inodes")));
    assert_eq!(fs.replayed_blocks(), 0, "a clean journal: nothing to replay");
    let r = fs.check().expect("check");
    assert!(r.is_clean(), "phai-ext4's own check of Alpine's disk: {:#?}", r.problems);
    assert_eq!(r.used_inodes, n("Inode count") - n("Free inodes"));
}

fn lookup_path(fs: &mut Fs<MemDevice>, path: &str) -> u32 {
    path.split('/').fold(2u32, |ino, name| fs.lookup(ino, name.as_bytes()).unwrap_or_else(|e| panic!("{path}: {name}: {e:?}")))
}

fn sha256_of(fs: &mut Fs<MemDevice>, ino: u32, size: u64) -> String {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut off = 0u64;
    while off < size {
        let n = fs.read(ino, off, &mut buf).unwrap();
        assert!(n > 0, "short read at {off} of {size}");
        h.update(&buf[..n]);
        off += n as u64;
    }
    assert_eq!(fs.read(ino, size, &mut buf).unwrap(), 0, "read past the end");
    hex(&h.finish())
}

fn list(fs: &mut Fs<MemDevice>, dir: u32) -> Vec<(String, u32, FileType)> {
    let mut out = Vec::new();
    let mut pos = 0;
    loop {
        let (entries, next) = fs.readdir(dir, pos, 4096).unwrap();
        for e in entries {
            let name = String::from_utf8(e.name).expect("a name that is not UTF-8");
            if name != "." && name != ".." {
                out.push((name, e.ino, e.kind));
            }
        }
        match next {
            Some(p) => pos = p,
            None => return out,
        }
    }
}

#[test]
fn every_file_reads_as_linux_read_it() {
    let img = image();
    let mut fs = mount(&img);
    let manifest = std::fs::read_to_string(dir().join("ext4.files")).unwrap();
    let mut groups: BTreeMap<String, u32> = BTreeMap::new();
    let mut top: BTreeSet<String> = BTreeSet::new();
    let mut checked = 0;
    for line in manifest.lines() {
        let w: Vec<&str> = line.splitn(6, ' ').collect();
        let path = w[5];
        top.insert(path.split('/').next().unwrap().to_string());
        let ino = lookup_path(&mut fs, path);
        let st = fs.stat(ino).unwrap();
        match w[0] {
            "f" => {
                let size: u64 = w[2].parse().unwrap();
                assert_eq!(st.kind, FileType::Regular, "{path}");
                assert_eq!(st.size, size, "{path}: size");
                assert_eq!(st.links as u64, w[3].parse::<u64>().unwrap(), "{path}: link count");
                assert_eq!(sha256_of(&mut fs, ino, size), w[1], "{path}: SHA-256");
                // names Linux showed as one inode are one inode here, and the others are not
                let g = groups.entry(w[4].to_string()).or_insert(ino);
                assert_eq!(*g, ino, "{path}: hard link");
                if path == "sparse16m.bin" {
                    assert!(st.sectors * 512 < size / 4, "the holes are kept: {} sectors", st.sectors);
                }
            }
            "d" => assert_eq!(st.kind, FileType::Directory, "{path}"),
            "l" => {
                assert_eq!(st.kind, FileType::Symlink, "{path}");
                assert_eq!(String::from_utf8(fs.readlink(ino).unwrap()).unwrap(), w[1], "{path}: target");
            }
            "m" => {
                let (first, last) = w[4].split_once("..").unwrap();
                let count: usize = w[3].parse().unwrap();
                let size: u64 = w[2].parse().unwrap();
                let names = list(&mut fs, ino);
                assert_eq!(names.len(), count, "{path}: names");
                let set: BTreeSet<&str> = names.iter().map(|n| n.0.as_str()).collect();
                assert_eq!(set.len(), count, "{path}: a name twice");
                assert_eq!(*set.first().unwrap(), first);
                assert_eq!(*set.last().unwrap(), last);
                let one = names[0].1;
                assert_eq!(sha256_of(&mut fs, one, size), w[1], "{path}: SHA-256");
                for (name, i, kind) in &names {
                    assert_eq!(*kind, FileType::Regular, "{name}");
                    assert_eq!(*i, one, "{name}: every name is a link of one file");
                    assert_eq!(fs.lookup(ino, name.as_bytes()).unwrap(), one, "{name}: lookup through the hash tree");
                }
                assert_eq!(fs.stat(one).unwrap().links as usize, count + 1);
                checked += count;
            }
            other => panic!("manifest: {other}"),
        }
        checked += 1;
    }
    // nothing on the disk that the manifest does not name (lost+found aside)
    let root: BTreeSet<String> = list(&mut fs, 2).into_iter().map(|e| e.0).filter(|n| n != "lost+found").collect();
    assert_eq!(root, top);
    assert!(checked > 50_000);
}

/// phai-ext4 writes into Alpine's image: a file unlinked while open (the orphan file Linux made), new names in the
/// hashed directory, a big file truncated, a Thai directory; then its own check, and the image read again. With
/// `PHAI_C57_OUT=FILE` the written image is saved, for `e2fsck -fn` on Alpine (the independent checker): done on
/// 2026-12-21, clean (server/HANDOFF.md, ค5.7).
#[test]
fn phai_ext4_writes_alpine_s_image_and_it_stays_whole() {
    let img = image();
    let mut dev = MemDevice::new(img.len() as u64);
    dev.write_at(0, &img).unwrap();
    let mut fs = Fs::mount(dev, MountOptions::default()).unwrap();
    let thai = fs.mkdir(2, "เขียนโดยไผ่".as_bytes(), 0o755, 0, 0).unwrap();
    let f = fs.create(thai, "ไฟล์ใหม่.txt".as_bytes(), 0o644, 0, 0).unwrap();
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    assert_eq!(fs.write(f, 0, &data).unwrap(), data.len());
    let many = lookup_path(&mut fs, "many");
    let one = lookup_path(&mut fs, "one.txt");
    for i in 0..500 {
        fs.link(many, format!("p{i:04}").as_bytes(), one).unwrap();
    }
    for i in 0..500 {
        fs.unlink(many, format!("n{:05}", i * 7).as_bytes()).unwrap();
    }
    let big = lookup_path(&mut fs, "big20m.bin");
    fs.truncate(big, 5 << 20).unwrap();
    // open, unlinked, still open at the sync: it lives in the orphan file
    let gone = fs.create(2, b"open-then-unlinked", 0o600, 0, 0).unwrap();
    fs.write(gone, 0, b"still open").unwrap();
    fs.open_ref(gone).unwrap();
    fs.unlink(2, b"open-then-unlinked").unwrap();
    fs.sync().unwrap();
    fs.close_ref(gone).unwrap();
    fs.sync().unwrap();
    let r = fs.check().unwrap();
    assert!(r.is_clean(), "{:#?}", r.problems);
    let mut dev = fs.unmount().unwrap();
    let mut out = vec![0u8; img.len()];
    dev.read_at(0, &mut out).unwrap();
    if let Ok(p) = std::env::var("PHAI_C57_OUT") {
        std::fs::write(p, &out).unwrap();
    }
    let mut fs = mount(&out);
    let f = lookup_path(&mut fs, "เขียนโดยไผ่/ไฟล์ใหม่.txt");
    assert_eq!(sha256_of(&mut fs, f, data.len() as u64), hex(&Sha256::digest(&data)));
    let one = lookup_path(&mut fs, "one.txt");
    assert_eq!(fs.stat(one).unwrap().links, 50_001);
    let big = lookup_path(&mut fs, "big20m.bin");
    assert_eq!(fs.stat(big).unwrap().size, 5 << 20);
    assert_eq!(list(&mut fs, many).len(), 50_000);
    let r = fs.check().unwrap();
    assert!(r.is_clean(), "{:#?}", r.problems);
}
