//! Item 178(4), made to assert by item 190: a mount over a completely fragmented 1,000,000-cluster chain grows
//! linearly in time (against 250,000), reads each FAT sector about once, and holds memory within its bound as
//! the crate reports it ([`Fs::test_only_memory`]: two bits per cluster while mounting, one kept, the FAT's
//! SHA-256 seals and the caches). No allocator is counted: no `unsafe` here.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::common::*;
use phai_fat::*;

struct Ctr(MemDev, Rc<Cell<u64>>);
impl BlockDevice for Ctr {
    fn blocks(&self) -> u64 {
        self.0.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        self.1.set(self.1.get() + 1);
        self.0.read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> std::result::Result<(), IoError> {
        self.0.write(lba, buf)
    }
    fn write_zeros(&mut self, lba: u64, n: u64) -> std::result::Result<(), IoError> {
        self.0.write_zeros(lba, n)
    }
}

/// A volume of `blocks` with one file whose `len` clusters go even first (3, 5, 7...), then odd: every cluster
/// its own run, every step a jump.
fn fragmented(blocks: u64, len: u32) -> (MemDev, Geometry) {
    let mut d = volume(FatType::Fat32, blocks, Some(1));
    let g = Fs::mount(d.clone(), Options { read_only: true, ..Options::default() }).unwrap().geometry().clone();
    let first = 3u32;
    let half = len / 2;
    let fat0 = u64::from(g.reserved_sectors);
    let mut put = |c: u32, v: u32| {
        let off = u64::from(c) * 4;
        for copy in 0..u64::from(g.fats) {
            let b = d.blocks.entry(fat0 + copy * u64::from(g.fat_sectors) + off / 512).or_insert_with(|| Box::new([0; 512]));
            let i = (off % 512) as usize;
            b[i..i + 4].copy_from_slice(&v.to_le_bytes());
        }
    };
    for i in 0..half {
        put(first + i * 2, if i + 1 < half { first + (i + 1) * 2 } else { first + 1 });
        put(first + 1 + i * 2, if i + 1 < half { first + 1 + (i + 1) * 2 } else { 0x0FFF_FFFF });
    }
    let mut sec = Box::new([0u8; 512]);
    let e = &mut sec[0..32];
    e[..11].copy_from_slice(b"FRAG    BIN");
    e[11] = 0x20;
    e[26..28].copy_from_slice(&(first as u16).to_le_bytes());
    e[28..32].copy_from_slice(&(len * g.cluster_bytes()).to_le_bytes());
    d.blocks.insert(u64::from(g.first_data_sector), sec);
    (d, g)
}

/// Mount (best of five) and what it took: time, device reads, the bytes held after the mount and the most its
/// scan held; then the volume is written.
fn measure(blocks: u64, len: u32) -> (Duration, u64, (usize, usize), Geometry) {
    let (d, g) = fragmented(blocks, len);
    let mut best = Duration::MAX;
    let mut reads = 0;
    let mut mem = (0, 0);
    for _ in 0..5 {
        let dc = d.clone();
        let t = Instant::now();
        let n = Rc::new(Cell::new(0));
        let mut fs = Fs::mount(Ctr(dc, n.clone()), Options::default()).unwrap();
        best = best.min(t.elapsed());
        mem = fs.test_only_memory();
        reads = n.get();
        let r = fs.root();
        let mut f = fs.create(&r, "OK.TXT", T0).expect("an honest fragmented volume mounts read-write");
        fs.write(&mut f, 0, b"frag-ok", T0).unwrap();
        fs.unmount().unwrap();
    }
    (best, reads, mem, g)
}

#[test]
fn c178_04_1m_cluster_fragmented_chain_mounts_in_linear_time_and_bounded_memory() {
    let (t_small, _, _, _) = measure(280_000, 250_000);
    let (t_mid, _, _, _) = measure(560_000, 500_000);
    eprintln!("c178_04: 500,000 clusters {t_mid:?}");
    let (t_big, reads, (held, peak), g) = measure(1_060_000, 1_000_000);
    // One bit per cluster kept (two while mounting), 32 bytes of seal per FAT sector, two caches of 1,024
    // sectors with their map's share, and 64 KiB for the rest (cached chains, the directory stack).
    let bits = (g.clusters as usize + 2).div_ceil(64) * 8;
    let rest = g.fat_sectors as usize * 32 + 2 * SECTOR_CACHE * (512 + 64) + 65_536;
    let bound = 2 * bits + rest;
    assert!(held > 0 && held <= bits + rest, "the mount holds {held} bytes, bound {}", bits + rest);
    eprintln!(
        "c178_04: 250,000 clusters {t_small:?}; 1,000,000 clusters {t_big:?}, {reads} device reads for {} FAT sectors, {held} bytes held, peak {peak} (bound {bound})",
        g.fat_sectors
    );
    assert!(peak >= held && peak <= bound, "the mount's scan held {peak} bytes, bound {bound}");
    // Reads: the FAT once, the boot sector, FSInfo, the root directory.
    assert!(reads <= u64::from(g.fat_sectors) + 64, "{reads} reads");
    // Four times the clusters: at most eight times the time (a square would be sixteen), with 30 ms of slack; and never
    // near a second. Both are measured again when a busy machine slowed one of them: a square is one every time.
    let linear = |small: Duration, big: Duration| big <= small * 8 + Duration::from_millis(30) && big < Duration::from_secs(1);
    let mut seen = vec![(t_small, t_big)];
    while !linear(seen[seen.len() - 1].0, seen[seen.len() - 1].1) {
        assert!(seen.len() < 6, "never linear: {seen:?}");
        seen.push((measure(280_000, 250_000).0, measure(1_060_000, 1_000_000).0));
    }
}
