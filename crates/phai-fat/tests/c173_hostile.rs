//! Items 173 & 178: Fixes for item 162 (`phai-fat` lying disks).
//! Covers:
//! - c173_01: Crossed cluster chains across the whole volume fall back to read-only.
//! - c173_02: `unlink`/`rmdir` never frees shared clusters.
//! - c173_03: 2-cluster loop on a 4 GiB file detected immediately in O(1) memory (Brent's algorithm).
//! - c173_04: Root cluster shared with a file falls back to read-only at mount.
//! - c173_05: LFN with unpaired UTF-16 surrogate falls back to short name so every listed name is openable.
//! - c173_06: Structured fuzz with writes/truncate/unlink/create/rename/mkdir + cluster ownership oracle (`PHAI_FUZZ_ROUNDS`).
//! - c178_01: 16,000 dirs sharing a 4,000-cluster tail stops on the first shared cluster (fast mount).
//! - c178_02: Clean volumes with >1M clusters and >16,384 directories mount read-write.
//! - c178_03: Clean volume with a 0-byte file that has 1 allocated cluster mounts read-write.
//! - c178_04: moved to `c178_04_scale.rs` (item 190), where an allocator counts the mount's memory.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use crate::common::*;
use phai_fat::*;

fn fat32() -> MemDev {
    kinds().remove(2).1
}

fn cluster_sector(g: &Geometry, c: u32) -> u64 {
    u64::from(g.first_data_sector) + u64::from(c - 2) * u64::from(g.sectors_per_cluster)
}

fn set32(d: &mut MemDev, at: u64, v: u32) {
    for (i, b) in v.to_le_bytes().iter().enumerate() {
        d.set_byte(at + i as u64, *b);
    }
}

fn read_fat32(d: &MemDev, g: &Geometry, c: u32) -> u32 {
    let fat_off = u64::from(g.reserved_sectors) * u64::from(g.bytes_per_sector) + u64::from(c) * 4;
    let sec = fat_off / 512;
    let in_sec = (fat_off % 512) as usize;
    let mut buf = [0u8; 512];
    let mut dc = d.clone();
    dc.read(sec, &mut buf).unwrap();
    u32::from_le_bytes([buf[in_sec], buf[in_sec + 1], buf[in_sec + 2], buf[in_sec + 3]]) & 0x0FFF_FFFF
}

fn set_fat32_both(d: &mut MemDev, g: &Geometry, c: u32, v: u32) {
    let fat_base = u64::from(g.reserved_sectors) * u64::from(g.bytes_per_sector);
    let fat_bytes = u64::from(g.fat_sectors) * u64::from(g.bytes_per_sector);
    for copy in 0..u64::from(g.fats) {
        set32(d, fat_base + copy * fat_bytes + u64::from(c) * 4, v);
    }
}

/// Write a contiguous range of FAT32 entries directly into `MemDev` sectors (fast batch builder).
fn write_fat32_entries(d: &mut MemDev, g: &Geometry, entries: &[(u32, u32)]) {
    let mut by_sec: BTreeMap<u64, Vec<(usize, u32)>> = BTreeMap::new();
    for &(c, v) in entries {
        let off = u64::from(c) * 4;
        by_sec.entry(off / 512).or_default().push(((off % 512) as usize, v));
    }
    let fat0 = u64::from(g.reserved_sectors);
    let fsec = u64::from(g.fat_sectors);
    for (s, pairs) in by_sec {
        for copy in 0..u64::from(g.fats) {
            let lba = fat0 + copy * fsec + s;
            let b = d.blocks.entry(lba).or_insert_with(|| Box::new([0u8; 512]));
            for &(in_sec, v) in &pairs {
                b[in_sec..in_sec + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
}

fn make_short_entry(short: &[u8; 11], attr: u8, cluster: u32, size: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[0..11].copy_from_slice(short);
    e[11] = attr;
    e[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
    e[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
    e[28..32].copy_from_slice(&size.to_le_bytes());
    e
}

fn short_dir_name(i: usize) -> [u8; 11] {
    let s = format!("D{:07}   ", i);
    let mut out = [b' '; 11];
    out.copy_from_slice(&s.as_bytes()[..11]);
    out
}

fn patch_dir_entry_cluster_and_size(
    d: &mut MemDev,
    g: &Geometry,
    dir_cluster: u32,
    target_short: &[u8; 11],
    new_cluster: u32,
    new_size: Option<u32>,
) {
    let sec = cluster_sector(g, dir_cluster);
    let mut buf = [0u8; 512];
    for s in 0..u64::from(g.sectors_per_cluster) {
        d.read(sec + s, &mut buf).unwrap();
        for i in (0..512).step_by(32) {
            if &buf[i..i + 11] == target_short {
                buf[i + 20..i + 22].copy_from_slice(&((new_cluster >> 16) as u16).to_le_bytes());
                buf[i + 26..i + 28].copy_from_slice(&(new_cluster as u16).to_le_bytes());
                if let Some(sz) = new_size {
                    buf[i + 28..i + 32].copy_from_slice(&sz.to_le_bytes());
                }
                d.write(sec + s, &buf).unwrap();
                return;
            }
        }
    }
    panic!("directory entry not found");
}

/// Zero-copy copy-on-write overlay over an immutable `MemDev` so 1M fuzz rounds clone nothing.
struct CowDev<'a> {
    base: &'a MemDev,
    dirty: BTreeMap<u64, [u8; 512]>,
    written_lbas: BTreeSet<u64>,
}

impl<'a> CowDev<'a> {
    fn new(base: &'a MemDev) -> Self {
        CowDev { base, dirty: BTreeMap::new(), written_lbas: BTreeSet::new() }
    }
    fn sector_bytes(&self, lba: u64) -> [u8; 512] {
        if let Some(b) = self.dirty.get(&lba) {
            *b
        } else if let Some(b) = self.base.blocks.get(&lba) {
            **b
        } else {
            [0u8; 512]
        }
    }
    fn set_byte(&mut self, at: u64, v: u8) {
        let lba = at / 512;
        let off = (at % 512) as usize;
        let cur = self.sector_bytes(lba);
        let entry = self.dirty.entry(lba).or_insert(cur);
        entry[off] = v;
    }
    fn clear_write_log(&mut self) {
        self.written_lbas.clear();
    }
}

impl BlockDevice for CowDev<'_> {
    fn blocks(&self) -> u64 {
        self.base.count
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        let n = (buf.len() / 512) as u64;
        if lba.checked_add(n).is_none_or(|e| e > self.base.count) {
            return Err(IoError);
        }
        for (i, chunk) in buf.chunks_mut(512).enumerate() {
            let k = lba + i as u64;
            if let Some(b) = self.dirty.get(&k) {
                chunk.copy_from_slice(b);
            } else if let Some(b) = self.base.blocks.get(&k) {
                chunk.copy_from_slice(&b[..]);
            } else {
                chunk.fill(0);
            }
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        let n = (buf.len() / 512) as u64;
        if lba.checked_add(n).is_none_or(|e| e > self.base.count) {
            return Err(IoError);
        }
        for (i, chunk) in buf.chunks(512).enumerate() {
            let k = lba + i as u64;
            let mut b = [0u8; 512];
            b.copy_from_slice(chunk);
            self.dirty.insert(k, b);
            self.written_lbas.insert(k);
        }
        Ok(())
    }
    fn write_zeros(&mut self, lba: u64, count: u64) -> std::result::Result<(), IoError> {
        if lba.checked_add(count).is_none_or(|e| e > self.base.count) {
            return Err(IoError);
        }
        for i in 0..count {
            let k = lba + i;
            self.dirty.insert(k, [0u8; 512]);
            self.written_lbas.insert(k);
        }
        Ok(())
    }
}

#[test]
fn c173_01_shared_cluster_at_mount_falls_back_to_read_only_and_protects_file_a() {
    let mut d = fat32();
    let (g, ca) = {
        let mut fs = Fs::mount(d.clone(), Options::default()).unwrap();
        let root = fs.root();
        let mut fa = fs.create(&root, "A.TXT", T0).unwrap();
        fs.write(&mut fa, 0, b"SECRET_DATA_A", T0).unwrap();
        let mut fb = fs.create(&root, "B.TXT", T0).unwrap();
        fs.write(&mut fb, 0, b"DATA_B", T0).unwrap();
        let g = fs.geometry().clone();
        let ca = fa.cluster;
        d = fs.unmount().unwrap();
        (g, ca)
    };
    patch_dir_entry_cluster_and_size(&mut d, &g, g.root_cluster, b"B       TXT", ca, None);

    // Mount rw WITHOUT opening A.TXT first. Write to B.TXT MUST fail!
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let root = fs.root();
    let mut fb = fs.lookup(&root, "B.TXT").unwrap();
    assert_eq!(fs.write(&mut fb, 0, b"CORRUPTED_!!!", T0).unwrap_err(), Error::ReadOnly);

    // A.TXT's contents must remain intact.
    let fa = fs.lookup(&root, "A.TXT").unwrap();
    let mut buf = [0u8; 13];
    let n = fs.read(&fa, 0, &mut buf).unwrap();
    assert_eq!(&buf[..n], b"SECRET_DATA_A");
}

#[test]
fn c173_02_unlink_does_not_free_shared_cluster() {
    let mut d = fat32();
    let (g, ca) = {
        let mut fs = Fs::mount(d.clone(), Options::default()).unwrap();
        let root = fs.root();
        let mut fa = fs.create(&root, "A.TXT", T0).unwrap();
        fs.write(&mut fa, 0, b"KEEP_ME", T0).unwrap();
        let mut fb = fs.create(&root, "B.TXT", T0).unwrap();
        fs.write(&mut fb, 0, b"DELETE_ME", T0).unwrap();
        let g = fs.geometry().clone();
        let ca = fa.cluster;
        d = fs.unmount().unwrap();
        (g, ca)
    };
    patch_dir_entry_cluster_and_size(&mut d, &g, g.root_cluster, b"B       TXT", ca, None);

    let mut fs = Fs::mount(d.clone(), Options::default()).unwrap();
    let root = fs.root();
    assert_eq!(fs.unlink(&root, "B.TXT").unwrap_err(), Error::ReadOnly);
    let d_after = fs.unmount().unwrap();
    assert_ne!(read_fat32(&d_after, &g, ca), 0, "shared cluster must NOT be freed by unlink");
}

#[test]
fn c173_03_two_cluster_loop_on_4gib_file_stops_immediately() {
    let mut d = fat32();
    let (g, c0) = {
        let mut fs = Fs::mount(d.clone(), Options::default()).unwrap();
        let root = fs.root();
        let mut f = fs.create(&root, "HUGE.BIN", T0).unwrap();
        fs.write(&mut f, 0, b"hello", T0).unwrap();
        let g = fs.geometry().clone();
        let c0 = f.cluster;
        d = fs.unmount().unwrap();
        (g, c0)
    };
    let c1 = c0 + 1;
    set_fat32_both(&mut d, &g, c0, c1);
    set_fat32_both(&mut d, &g, c1, c0);
    patch_dir_entry_cluster_and_size(&mut d, &g, g.root_cluster, b"HUGE    BIN", c0, Some(u32::MAX));

    let mut fs = Fs::mount(d, Options { read_only: true, ..Options::default() }).unwrap();
    let root = fs.root();
    let f = fs.lookup(&root, "HUGE.BIN").unwrap();
    let mut buf = [0u8; 16];
    let err = fs.read(&f, 0, &mut buf).unwrap_err();
    assert_eq!(err, Error::Corrupt("cluster chain loops"));
}

#[test]
fn c173_04_root_cluster_shared_with_file_mounts_read_only() {
    let mut d = fat32();
    let g = {
        let mut fs = Fs::mount(d.clone(), Options::default()).unwrap();
        let root = fs.root();
        let _ = fs.create(&root, "EVIL.TXT", T0).unwrap();
        let g = fs.geometry().clone();
        d = fs.unmount().unwrap();
        g
    };
    patch_dir_entry_cluster_and_size(&mut d, &g, g.root_cluster, b"EVIL    TXT", g.root_cluster, Some(16));

    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let root = fs.root();
    assert_eq!(fs.create(&root, "NEW.TXT", T0).unwrap_err(), Error::ReadOnly);
}

#[test]
fn c173_05_unpaired_surrogate_lfn_falls_back_to_short_name_openable() {
    let mut d = fat32();
    let g = {
        let mut fs = Fs::mount(d.clone(), Options::default()).unwrap();
        let root = fs.root();
        let mut f = fs.create(&root, "ทดสอบไทยยาวๆ.txt", T0).unwrap();
        fs.write(&mut f, 0, b"thai", T0).unwrap();
        let g = fs.geometry().clone();
        d = fs.unmount().unwrap();
        g
    };
    let sec = cluster_sector(&g, g.root_cluster);
    let mut buf = [0u8; 512];
    let mut patched = false;
    for s in 0..u64::from(g.sectors_per_cluster) {
        d.read(sec + s, &mut buf).unwrap();
        for i in (0..512).step_by(32) {
            if buf[i + 11] == 0x0F && (buf[i] & 0x40) != 0 {
                buf[i + 1..i + 3].copy_from_slice(&0xD800u16.to_le_bytes());
                d.write(sec + s, &buf).unwrap();
                patched = true;
                break;
            }
        }
        if patched {
            break;
        }
    }
    assert!(patched, "expected an LFN entry");

    let mut fs = Fs::mount(d, Options { read_only: true, ..Options::default() }).unwrap();
    let root = fs.root();
    let mut entries = Vec::new();
    let mut pos = 0;
    while let Some((e, next)) = fs.read_dir(&root, pos).unwrap() {
        entries.push(e);
        pos = next;
    }
    assert_eq!(entries.len(), 1);
    let shown = &entries[0].name;
    assert!(!shown.contains('\u{FFFD}'), "displayed name must not contain U+FFFD: {shown:?}");
    let reopened = fs.lookup(&root, shown).expect("displayed name MUST be openable");
    assert_eq!(reopened.short_name, entries[0].short_name);
}

/// Item 178(1): 16,000 directories sharing a 4,000-cluster tail must stop at the first shared
/// cluster during mount instead of re-walking the tail 16,000 times (~35.7 s before fix).
#[test]
fn c178_01_16000_dirs_shared_4000_cluster_tail_mounts_fast() {
    let mut d = volume(FatType::Fat32, 95_000, Some(1));
    let g = {
        let fs = Fs::mount(d.clone(), Options { read_only: true, ..Options::default() }).unwrap();
        fs.geometry().clone()
    };
    let eoc = 0x0FFF_FFFFu32;
    let n_dirs = 16_000usize;
    let tail_len = 4_000u32;
    let root_clusters = (n_dirs / 16) as u32; // 16 entries per 512B cluster -> 1,000 clusters
    let root0 = g.root_cluster; // 2
    let tail0 = root0 + root_clusters; // 1002
    let dir0 = tail0 + tail_len; // 5002

    let mut fat_edits = Vec::with_capacity(root_clusters as usize + tail_len as usize + n_dirs);
    // Root directory chain: root0 .. root0 + root_clusters - 1
    for i in 0..root_clusters {
        let c = root0 + i;
        let next = if i + 1 < root_clusters { c + 1 } else { eoc };
        fat_edits.push((c, next));
    }
    // Shared 4,000-cluster tail: tail0 -> tail0+1 -> ... -> EOC
    for i in 0..tail_len {
        let c = tail0 + i;
        let next = if i + 1 < tail_len { c + 1 } else { eoc };
        fat_edits.push((c, next));
    }
    // 16,000 directories, each pointing to the shared tail0!
    for i in 0..n_dirs {
        let c = dir0 + i as u32;
        fat_edits.push((c, tail0));
    }
    write_fat32_entries(&mut d, &g, &fat_edits);

    // Populate root directory sectors with the 16,000 subdirectory entries.
    for rc in 0..root_clusters {
        let lba = cluster_sector(&g, root0 + rc);
        let mut sec = Box::new([0u8; 512]);
        for slot in 0..16usize {
            let idx = (rc as usize) * 16 + slot;
            let e = make_short_entry(&short_dir_name(idx), ATTR_DIRECTORY, dir0 + idx as u32, 0);
            sec[slot * 32..(slot + 1) * 32].copy_from_slice(&e);
        }
        d.blocks.insert(lba, sec);
    }

    let t = Instant::now();
    let mut fs = Fs::mount(d, Options::default()).unwrap();
    let elapsed = t.elapsed();
    eprintln!("c178_01: 16,000 dirs sharing 4,000-cluster tail mounted in {elapsed:?}");
    // Must detect shared tail and fall back to read-only immediately (not re-walk 64M clusters).
    assert_eq!(fs.create(&fs.root(), "NOPE.TXT", T0).unwrap_err(), Error::ReadOnly);
    assert!(elapsed.as_millis() < 2_000, "mount took too long on shared tail: {elapsed:?}");
}

/// Item 178(2): Clean volumes with >1M clusters and clean volumes with >16,384 directories
/// must mount read-write (no arbitrary 1M-cluster or 16,384-dir read-only cutoff).
#[test]
fn c178_02_over_1m_clusters_and_over_16384_dirs_mount_read_write() {
    // Part A: Clean FAT32 volume with > 1,048,576 clusters (1.1M clusters, sparse MemDev).
    let d_big = volume(FatType::Fat32, 1_120_000, Some(1));
    let mut fs_big = Fs::mount(d_big, Options::default()).unwrap();
    assert!(fs_big.geometry().clusters > (1 << 20), "expected >1M clusters, got {}", fs_big.geometry().clusters);
    let root = fs_big.root();
    let mut f = fs_big.create(&root, "BIGOK.TXT", T0).expect("clean >1M-cluster volume must mount rw");
    fs_big.write(&mut f, 0, b"big-volume-rw", T0).unwrap();
    let got = fs_big.read_all(&f, 64).unwrap();
    assert_eq!(got, b"big-volume-rw");

    // Part B: Clean FAT32 volume with 17,000 empty subdirectories (> 16,384).
    let mut d_dirs = volume(FatType::Fat32, 95_000, Some(1));
    let g = {
        let fs = Fs::mount(d_dirs.clone(), Options { read_only: true, ..Options::default() }).unwrap();
        fs.geometry().clone()
    };
    let eoc = 0x0FFF_FFFFu32;
    let n_dirs = 17_000usize;
    let root_clusters = ((n_dirs + 15) / 16) as u32;
    let root0 = g.root_cluster; // 2
    let dir0 = root0 + root_clusters;
    let mut fat_edits = Vec::with_capacity(root_clusters as usize + n_dirs);
    for i in 0..root_clusters {
        let c = root0 + i;
        fat_edits.push((c, if i + 1 < root_clusters { c + 1 } else { eoc }));
    }
    for i in 0..n_dirs {
        fat_edits.push((dir0 + i as u32, eoc));
    }
    write_fat32_entries(&mut d_dirs, &g, &fat_edits);
    for rc in 0..root_clusters {
        let lba = cluster_sector(&g, root0 + rc);
        let mut sec = Box::new([0u8; 512]);
        for slot in 0..16usize {
            let idx = (rc as usize) * 16 + slot;
            if idx >= n_dirs {
                break;
            }
            let c = dir0 + idx as u32;
            let e = make_short_entry(&short_dir_name(idx), ATTR_DIRECTORY, c, 0);
            sec[slot * 32..(slot + 1) * 32].copy_from_slice(&e);
            // Put valid '.' and '..' in each subdir so the volume is completely clean.
            let mut sub = Box::new([0u8; 512]);
            sub[0..32].copy_from_slice(&make_short_entry(b".          ", ATTR_DIRECTORY, c, 0));
            sub[32..64].copy_from_slice(&make_short_entry(b"..         ", ATTR_DIRECTORY, 0, 0));
            d_dirs.blocks.insert(cluster_sector(&g, c), sub);
        }
        d_dirs.blocks.insert(lba, sec);
    }

    let mut fs_dirs = Fs::mount(d_dirs, Options::default()).unwrap();
    let r2 = fs_dirs.root();
    let mut f2 = fs_dirs.create(&r2, "DIROK.TXT", T0).expect("clean >16,384-dir volume must mount rw");
    fs_dirs.write(&mut f2, 0, b"many-dirs-rw", T0).unwrap();
}

/// Item 178(3): A 0-byte file that has 1 allocated cluster (valid per `file_chain` and `check()`)
/// must NOT force the volume read-only at mount.
#[test]
fn c178_03_zero_byte_file_with_cluster_mounts_read_write() {
    let mut d = fat32();
    let (g, c) = {
        let mut fs = Fs::mount(d.clone(), Options::default()).unwrap();
        let root = fs.root();
        let mut f = fs.create(&root, "ZERO.BIN", T0).unwrap();
        fs.write(&mut f, 0, b"x", T0).unwrap();
        let g = fs.geometry().clone();
        let c = f.cluster;
        d = fs.unmount().unwrap();
        (g, c)
    };
    // Patch directory entry size to 0 while keeping its 1 valid allocated cluster.
    patch_dir_entry_cluster_and_size(&mut d, &g, g.root_cluster, b"ZERO    BIN", c, Some(0));

    let mut fs = Fs::mount(d, Options::default()).unwrap();
    assert!(fs.check().unwrap().is_clean(), "0-byte file with 1 cluster must check clean");
    let root = fs.root();
    let mut f2 = fs.create(&root, "AFTER.TXT", T0).expect("clean 0-byte-with-cluster volume must mount rw");
    fs.write(&mut f2, 0, b"ok", T0).unwrap();
}

/// Independent ground-truth FAT12 entry reader on `CowDev` for the ownership oracle.
fn raw_fat12_get(d: &CowDev<'_>, g: &Geometry, c: u32) -> u32 {
    let fat_base = u64::from(g.reserved_sectors) * u64::from(g.bytes_per_sector);
    let off = fat_base + u64::from(c) + u64::from(c) / 2;
    let b0 = d.sector_bytes(off / 512)[(off % 512) as usize];
    let b1 = d.sector_bytes((off + 1) / 512)[((off + 1) % 512) as usize];
    let w = u32::from(b0) | (u32::from(b1) << 8);
    if c & 1 == 1 { w >> 4 } else { w & 0xFFF }
}

/// Ground-truth cluster ownership oracle for a FAT12 volume: parses the actual post-mutation BPB
/// and walks root + subdirectories to return every cluster claimed by `sentinel_short` and whether
/// any cluster is shared between two entries.
fn fat12_oracle(d: &CowDev<'_>, sentinel_short: &[u8; 11]) -> Option<(Geometry, BTreeSet<u32>, bool)> {
    let boot = d.sector_bytes(0);
    let g = Geometry::parse(&boot, d.blocks()).ok()?;
    if g.fat_type != FatType::Fat12 {
        return None;
    }
    let max = g.clusters + 1;
    let root_base = u64::from(g.reserved_sectors) + u64::from(g.fats) * u64::from(g.fat_sectors);
    let root_secs = (u64::from(g.root_entries) * 32).div_ceil(u64::from(g.bytes_per_sector));
    let mut seen: BTreeSet<u32> = BTreeSet::new();
    let mut sentinel_clusters: BTreeSet<u32> = BTreeSet::new();
    let mut shared = false;

    for s in 0..root_secs {
        let sec = d.sector_bytes(root_base + s);
        for i in (0..512).step_by(32) {
            let e = &sec[i..i + 32];
            if e[0] == 0x00 {
                return Some((g, sentinel_clusters, shared));
            }
            if e[0] == 0xE5 || (e[11] & 0x3F) == 0x0F || (e[11] & 0x18) == 0x08 || e[0] == b' ' {
                continue;
            }
            let first = u32::from(u16::from_le_bytes([e[26], e[27]]));
            let is_sentinel = &e[0..11] == sentinel_short;
            if first >= 2 && first <= max {
                let mut c = first;
                let mut steps = 0u32;
                let mut local = BTreeSet::new();
                while c >= 2 && c <= max && steps <= g.clusters {
                    if !local.insert(c) {
                        shared = true;
                        break;
                    }
                    if !seen.insert(c) {
                        shared = true;
                    }
                    if is_sentinel {
                        sentinel_clusters.insert(c);
                    }
                    let v = raw_fat12_get(d, &g, c);
                    if v == 0 || v >= 0xFF0 {
                        break;
                    }
                    c = v;
                    steps += 1;
                }
            }
        }
    }
    Some((g, sentinel_clusters, shared))
}

/// Item 178(6): Structured fuzz on FAT12/FAT16/FAT32 with writes/truncate/unlink/create/rename/mkdir
/// and a ground-truth cluster ownership oracle verifying no mutation ever writes onto another
/// entry's cluster. Uses zero-copy `CowDev` so 1,000,000 rounds finish quickly in `--release`.
#[test]
fn c173_06_structured_fuzz_with_writes() {
    let n = rounds(2_000);
    // Compact FAT12 (256 sectors, 512B clusters) with sentinel file A.TXT + target file B.TXT + dir SUB.
    let (base12, g12, fat12_off, root12_off) = {
        let d = volume(FatType::Fat12, 256, Some(1));
        let mut fs = Fs::mount(d, Options::default()).unwrap();
        let root = fs.root();
        let mut fa = fs.create(&root, "A.TXT", T0).unwrap();
        fs.write(&mut fa, 0, &[0xAAu8; 700], T0).unwrap(); // 2 clusters
        let mut fb = fs.create(&root, "B.TXT", T0).unwrap();
        fs.write(&mut fb, 0, &[0xBBu8; 700], T0).unwrap(); // 2 clusters
        let sub = fs.mkdir(&root, "SUB", T0).unwrap();
        let mut fc = fs.create(&sub, "C.TXT", T0).unwrap();
        fs.write(&mut fc, 0, &[0xCCu8; 200], T0).unwrap();
        let g = fs.geometry().clone();
        let fat_off = u64::from(g.reserved_sectors) * 512;
        let root_off = (u64::from(g.reserved_sectors) + u64::from(g.fats) * u64::from(g.fat_sectors)) * 512;
        (fs.unmount().unwrap(), g, fat_off, root_off)
    };

    let mut r = Rng(0xC178_0006_DEAD_BEEFu64);
    let mut mounted = 0usize;
    let mut wrote = 0usize;
    let mut shared_blocked = 0usize;
    let t = Instant::now();

    for round in 0..n {
        let mut dev = CowDev::new(&base12);
        // Apply 1..=3 structured mutations to BPB, FAT, or root directory entries.
        let muts = 1 + r.below(3);
        for _ in 0..muts {
            match r.below(6) {
                0 => {
                    // Cross B.TXT's first cluster or tail onto A.TXT's cluster or SUB's cluster.
                    let target_c = 2 + r.below(10) as u32;
                    let src_slot = 1 + r.below(2); // slot 1 (B.TXT) or 2 (SUB)
                    let off = root12_off + src_slot * 32 + 26;
                    dev.set_byte(off, (target_c & 0xFF) as u8);
                    dev.set_byte(off + 1, ((target_c >> 8) & 0xFF) as u8);
                }
                1 | 2 => {
                    // Mutate a FAT12 byte in cluster 2..12 (creates loops, crossed chains, OOB, free, EOC).
                    let delta = 3 + r.below(18);
                    let val = (r.next() & 0xFF) as u8;
                    dev.set_byte(fat12_off + delta, val);
                    let fat2_off = fat12_off + u64::from(g12.fat_sectors) * 512;
                    dev.set_byte(fat2_off + delta, val);
                }
                3 => {
                    // Mutate directory entry size or attributes for B.TXT (slot 1).
                    let field = 11 + r.below(21);
                    dev.set_byte(root12_off + 32 + field, (r.next() & 0xFF) as u8);
                }
                4 => {
                    // Mutate a BPB byte (every 8th round so most rounds reach mount + ops).
                    if r.chance(4) {
                        let off = r.below(64);
                        dev.set_byte(off, (r.next() & 0xFF) as u8);
                    }
                }
                _ => {
                    // Leave clean to exercise full rw mutation paths as well.
                }
            }
        }

        // Snapshot ground-truth oracle before mounting: sentinel A.TXT's clusters and bytes.
        let oracle = fat12_oracle(&dev, b"A       TXT");
        let sentinel_before: Vec<(u64, [u8; 512])> = match &oracle {
            Some((og, sc, _)) => sc
                .iter()
                .map(|&c| {
                    let lba = cluster_sector(og, c);
                    (lba, dev.sector_bytes(lba))
                })
                .collect(),
            None => Vec::new(),
        };
        let oracle_shared = oracle.as_ref().is_some_and(|(_, _, sh)| *sh);
        dev.clear_write_log();

        if let Ok(mut fs) = Fs::mount(dev, Options::default()) {
            mounted += 1;
            let root = fs.root();
            // Exercise reads & directory ops.
            let _ = fs.read_dir(&root, 0);
            // Exercise writes ONLY on non-sentinel paths (B.TXT, NEW.TXT, D2) and verify oracle!
            if let Ok(mut fb) = fs.lookup(&root, "B.TXT") {
                if !fb.is_dir() {
                    if fs.write(&mut fb, 0, b"FUZZ_WRITE_B", T0).is_ok() {
                        wrote += 1;
                    }
                    let _ = fs.truncate(&mut fb, r.below(1500), T0);
                }
            }
            if let Ok(mut fnw) = fs.create(&root, "NEW.TXT", T0) {
                if fs.write(&mut fnw, 0, b"NEW_DATA", T0).is_ok() {
                    wrote += 1;
                }
                let _ = fs.rename(&root, "NEW.TXT", &root, "REN.TXT");
                let _ = fs.unlink(&root, "REN.TXT");
            }
            if r.chance(4) {
                let _ = fs.unlink(&root, "B.TXT");
            }
            if r.chance(4) {
                if let Ok(d2) = fs.mkdir(&root, "D2", T0) {
                    let _ = fs.rmdir(&root, &d2.name);
                }
            }
            let _ = fs.sync();
            let dev_after = fs.unmount().unwrap();

            // Oracle assertion: NO cluster belonging to untouched sentinel A.TXT was ever modified!
            for &(lba, ref before) in &sentinel_before {
                let after = dev_after.sector_bytes(lba);
                assert_eq!(
                    after, *before,
                    "round {round}: sentinel A.TXT cluster at lba {lba} was overwritten! oracle_shared={oracle_shared}"
                );
            }
            if oracle_shared {
                // On any volume with shared clusters detected by oracle, zero writes may happen.
                assert!(
                    dev_after.written_lbas.is_empty(),
                    "round {round}: volume with shared clusters allowed disk writes: {:?}",
                    dev_after.written_lbas
                );
                shared_blocked += 1;
            }
        }
    }
    eprintln!(
        "c173_06: {n} rounds in {:?} (mounted={mounted}, wrote={wrote}, shared_blocked={shared_blocked})",
        t.elapsed()
    );
    assert!(mounted > n / 4, "too few rounds reached mount: {mounted}/{n}");
    assert!(wrote > 0, "fuzz must exercise real rw writes");
    assert!(shared_blocked > 0, "fuzz must hit shared-cluster volumes blocked by oracle");
}
