//! The MBR reader: a table another program wrote (QEMU), disks with chains of logical partitions built here entry by
//! entry, and disks that lie. A second reader, written apart and slow, answers the same on every disk of the fuzz.
//!
//! The same reader against busybox fdisk and Linux's own list: docs/kernel-real-runs.md.

use phai_block::mbr::*;
use phai_block::{BlockDevice, Error, MemDisk, check_range};
use std::collections::BTreeMap;

/// Only the blocks written are kept; counts the reads.
struct Sparse {
    bs: usize,
    blocks: u64,
    kept: BTreeMap<u64, Vec<u8>>,
    reads: usize,
    fails: Option<u64>,
}

impl Sparse {
    fn new(bs: usize, blocks: u64) -> Self {
        Sparse { bs, blocks, kept: BTreeMap::new(), reads: 0, fails: None }
    }
    /// An entry of the table in block `at`: type, start, length; the block is signed.
    fn entry(&mut self, at: u64, i: usize, kind: u8, start: u32, len: u32) {
        let b = self.kept.entry(at).or_insert_with(|| vec![0; self.bs]);
        b[510..512].copy_from_slice(&[0x55, 0xAA]);
        let e = &mut b[446 + i * 16..][..16];
        e[4] = kind;
        e[8..12].copy_from_slice(&start.to_le_bytes());
        e[12..].copy_from_slice(&len.to_le_bytes());
    }
}

impl BlockDevice for Sparse {
    fn block_size(&self) -> usize {
        self.bs
    }
    fn blocks(&self) -> u64 {
        self.blocks
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error> {
        check_range(self.bs, self.blocks, lba, buf.len())?;
        self.reads += 1;
        if self.fails == Some(lba) {
            return Err(Error::Io);
        }
        match self.kept.get(&lba) {
            Some(b) => buf.copy_from_slice(b),
            None => buf.fill(0),
        }
        Ok(())
    }
    fn write(&mut self, _: u64, _: &[u8]) -> Result<(), Error> {
        panic!("a reader writes nothing")
    }
    fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}

/// Number, type, first block, blocks.
fn list(t: &Table) -> Vec<(u32, u8, u64, u64)> {
    t.partitions.iter().map(|p| (p.number, p.kind, p.first, p.blocks)).collect()
}

/// Three primaries, and an extended one with three logical ones: what fdisk leaves.
fn usual(bs: usize) -> Sparse {
    let mut d = Sparse::new(bs, 200_000);
    d.entry(0, 0, 0x0C, 2048, 20_000);
    d.entry(0, 1, 0x82, 22_048, 10_000);
    d.entry(0, 2, 0x05, 40_000, 100_000);
    d.entry(40_000, 0, 0x83, 2048, 10_000);
    d.entry(40_000, 1, 0x05, 20_000, 12_048);
    d.entry(60_000, 0, 0x83, 2048, 10_000);
    d.entry(60_000, 1, 0x05, 50_000, 12_048);
    d.entry(90_000, 0, 0x07, 63, 11_985);
    d.kept.get_mut(&0).unwrap()[446] = 0x80;
    d.kept.get_mut(&0).unwrap()[440..444].copy_from_slice(&[0xfa, 0xfd, 0x1a, 0xbe]);
    d
}

#[test]
fn the_table_qemu_writes() {
    // `qemu-img convert -O raw fat:FOLDER` (QEMU 11.1): the first sector's bytes that are not 0.
    let mut b = vec![0; 512 * 1_032_192];
    b[440..444].copy_from_slice(&[0xfa, 0xfd, 0x1a, 0xbe]);
    b[446..462].copy_from_slice(&[0x80, 1, 1, 0, 6, 0x0f, 0xff, 0xff, 0x3f, 0, 0, 0, 0xc1, 0xbf, 0x0f, 0]);
    b[510..512].copy_from_slice(&[0x55, 0xaa]);
    let t = read(&mut MemDisk::from_bytes(512, b)).unwrap();
    assert_eq!(t.signature, 0xbe1a_fdfa);
    assert_eq!(list(&t), [(1, 6, 63, 1_032_129)]);
    assert!(t.partitions[0].active && !t.partitions[0].shared && !t.chain_broken);
}

#[test]
fn logical_partitions_in_blocks_of_two_sizes() {
    for bs in [512, 4096] {
        let t = read(&mut usual(bs)).unwrap();
        let want = [
            (1, 0x0C, 2048, 20_000),
            (2, 0x82, 22_048, 10_000),
            (3, 0x05, 40_000, 100_000),
            (5, 0x83, 42_048, 10_000),
            (6, 0x83, 62_048, 10_000),
            (7, 0x07, 90_063, 11_985),
        ];
        assert_eq!(list(&t), want);
        assert_eq!((t.signature, t.skipped.len(), t.chain_broken), (0xbe1a_fdfa, 0, false));
        assert!(t.partitions.iter().all(|p| !p.shared && p.extended == (p.number == 3) && p.active == (p.number == 1)));
    }
}

#[test]
fn a_disk_without_a_table_is_told_apart() {
    assert_eq!(read(&mut MemDisk::new(512, 100)), Err(ReadError::NoTable));
    assert_eq!(read(&mut MemDisk::new(512, 0)), Err(ReadError::Device));
    let mut d = Sparse::new(512, 100);
    d.fails = Some(0);
    assert_eq!(read(&mut d), Err(ReadError::Read(Error::Io)));
    // A stick formatted whole: the bytes where a table would be are the boot program's, and may look like entries.
    for (at, text) in [(54, &b"FAT16   "[..]), (82, b"FAT32   "), (3, b"EXFAT   "), (3, b"NTFS    ")] {
        let mut d = Sparse::new(512, 100_000);
        d.entry(0, 0, 0x83, 2048, 1000);
        let b = d.kept.get_mut(&0).unwrap();
        b[..3].copy_from_slice(&[0xEB, 0x58, 0x90]);
        b[at..at + 8].copy_from_slice(text);
        assert_eq!(read(&mut d), Err(ReadError::NoTable));
    }
    let mut d = usual(512);
    d.kept.get_mut(&0).unwrap()[446 + 16] = 0x20;
    assert_eq!(read(&mut d), Err(ReadError::NoTable));
    let mut d = usual(512);
    d.entry(0, 3, 0xEE, 1, 199_999);
    assert_eq!(read(&mut d), Err(ReadError::Protective));
    // Signed and empty: a table, with nothing in it.
    let mut d = Sparse::new(512, 100);
    d.entry(0, 0, 0, 0, 0);
    assert_eq!(read(&mut d).unwrap().partitions, []);
}

#[test]
fn nothing_past_the_disk_and_every_chain_ends() {
    // A stick that says it is larger than it is; the numbers of the rest stay.
    let mut d = usual(512);
    d.entry(0, 0, 0x0C, 199_999, 2);
    d.entry(0, 1, 0x82, u32::MAX, u32::MAX);
    d.entry(60_000, 0, 0x83, 2048, 100_000);
    let t = read(&mut d).unwrap();
    assert_eq!(t.skipped, [1, 2, 6]);
    assert_eq!(list(&t).iter().map(|p| p.0).collect::<Vec<_>>(), [3, 5, 7]);

    // Back to the first, to itself, out of the extended partition, unsigned, unreadable.
    type Break = fn(&mut Sparse);
    let breaks: [Break; 5] = [
        |d| d.entry(90_000, 1, 0x05, 0, 100),
        |d| d.entry(90_000, 1, 0x05, 50_000, 100),
        |d| d.entry(90_000, 1, 0x05, 100_000, 100),
        |d| d.entry(90_000, 1, 0x05, 51_000, 100),
        |d| {
            d.entry(90_000, 1, 0x05, 70_000, 100);
            d.fails = Some(110_000);
        },
    ];
    for b in breaks {
        let mut d = usual(512);
        b(&mut d);
        let t = read(&mut d).unwrap();
        assert!(t.chain_broken);
        assert_eq!(t.partitions.len(), 6);
    }

    // On and on: bounded.
    let mut d = Sparse::new(512, 1 << 32);
    d.entry(0, 0, 0x0F, 1, u32::MAX);
    for i in 0..100_000u32 {
        d.entry(u64::from(1 + i * 2), 0, 0x83, 1, 1);
        d.entry(u64::from(1 + i * 2), 1, 0x05, (i + 1) * 2, 2);
    }
    let t = read(&mut d).unwrap();
    assert!(t.chain_broken && t.partitions.len() == 1 + MAX_LOGICAL && d.reads == 1 + MAX_LOGICAL);
}

#[test]
fn partitions_over_one_another_are_told() {
    // A CD image written to a stick: the whole image from block 0, and the EFI partition inside it.
    let mut d = Sparse::new(512, 100_000);
    d.entry(0, 0, 0x00, 0, 90_000);
    d.entry(0, 1, 0xEF, 500, 3000);
    d.entry(0, 2, 0x83, 95_000, 5000);
    d.entry(0, 0, 0x17, 0, 90_000);
    let shared: Vec<bool> = read(&mut d).unwrap().partitions.iter().map(|p| p.shared).collect();
    assert_eq!(shared, [true, true, false]);
    // A logical one over the next chain sector, a primary over a logical one.
    let mut d = usual(512);
    d.entry(40_000, 0, 0x83, 2048, 18_000);
    d.entry(0, 1, 0x82, 90_100, 10);
    let t = read(&mut d).unwrap();
    assert_eq!(t.partitions.iter().filter(|p| p.shared).map(|p| p.number).collect::<Vec<_>>(), [2, 5, 7]);
}

/// The second reader: one pass of plain questions, and overlaps found by comparing every pair.
fn slow(d: &Sparse) -> Option<(Vec<(u32, u8, u64, u64, bool)>, Vec<u32>, bool)> {
    let zero = vec![0u8; d.bs];
    let sector = |at: u64| d.kept.get(&at).unwrap_or(&zero);
    let num = |b: &[u8], at: usize| (0..4).fold(0u64, |v, i| v + (u64::from(b[at + i]) << (8 * i)));
    let four = |at: u64| (0..4).map(|i| (sector(at)[450 + 16 * i], num(sector(at), 454 + 16 * i), num(sector(at), 458 + 16 * i))).collect::<Vec<_>>();
    let ok = |at: u64| sector(at)[510] == 0x55 && sector(at)[511] == 0xAA;
    let ext = |k: u8| k == 5 || k == 15 || k == 133;
    if !ok(0) || (0..4).any(|i| !matches!(sector(0)[446 + 16 * i], 0 | 0x80)) || four(0).iter().any(|e| e.0 == 0xEE) {
        return None;
    }
    let (mut parts, mut skipped, mut broken, mut tables, mut n) = (vec![], vec![], false, vec![0u64], 5);
    for (i, &(k, s, l)) in four(0).iter().enumerate() {
        if k != 0 && l != 0 {
            if s + l <= d.blocks { parts.push((i as u32 + 1, k, s, l)) } else { skipped.push(i as u32 + 1) }
        }
    }
    for (_, _, s, l) in parts.clone().into_iter().filter(|p| ext(p.1)) {
        let mut at = Some(s);
        while let Some(a) = at.take() {
            if tables.len() > MAX_LOGICAL || tables.contains(&a) || a >= s + l || !ok(a) {
                broken = true;
                break;
            }
            tables.push(a);
            let e = four(a);
            for &(k, x, y) in &e[..2] {
                if k != 0 && y != 0 && !ext(k) {
                    if a + x + y <= s + l { parts.push((n, k, a + x, y)) } else { skipped.push(n) }
                    n += 1;
                }
            }
            at = e.iter().find(|e| ext(e.0) && e.2 != 0).map(|e| s + e.1);
        }
    }
    let meet = |a: (u64, u64), b: (u64, u64)| a.0 < b.0 + b.1 && b.0 < a.0 + a.1;
    let shared = |i: usize| {
        let p = parts[i];
        !ext(p.1)
            && (tables.iter().any(|&t| meet((t, 1), (p.2, p.3)))
                || parts.iter().enumerate().any(|(j, q)| j != i && !ext(q.1) && meet((q.2, q.3), (p.2, p.3))))
    };
    let all = (0..parts.len()).map(|i| (parts[i].0, parts[i].1, parts[i].2, parts[i].3, shared(i))).collect();
    Some((all, skipped, broken))
}

#[test]
fn any_disk_reads_as_the_second_reader_says() {
    let rounds: u64 = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(20_000);
    let mut s = 0x9e37_79b9_7f4a_7c15u64;
    let mut any = |n: u64| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s % n
    };
    let (mut logical, mut shared, mut broken, mut none) = (0, 0, 0, 0);
    for _ in 0..rounds {
        // Small, so that everything meets everything.
        let mut d = Sparse::new(512, 1 + any(300));
        for at in 0..d.blocks {
            if at != 0 && any(3) == 0 {
                continue;
            }
            for i in 0..4 {
                let kind = [0, 5, 0x83, 0x0C, 15, 133][any(6) as usize];
                let (a, b) = if any(50) == 0 { (u32::MAX - any(3) as u32, u32::MAX) } else { (any(80) as u32, any(120) as u32) };
                if any(3) != 0 {
                    d.entry(at, i, kind, a, b);
                }
            }
        }
        if any(50) == 0 {
            d.kept.entry(0).or_insert_with(|| vec![0; 512])[446 + 16 * any(4) as usize + 4 * any(2) as usize] = 0xEE;
        }
        let want = slow(&d);
        let got = read(&mut d).ok();
        assert!(d.reads <= 1 + MAX_LOGICAL);
        let got = got.map(|t| {
            let all: Vec<_> = t.partitions.iter().map(|p| (p.number, p.kind, p.first, p.blocks, p.shared)).collect();
            assert!(t.partitions.iter().all(|p| p.blocks > 0 && p.first + p.blocks <= d.blocks));
            logical += usize::from(t.partitions.iter().any(|p| p.number > 5));
            shared += usize::from(t.partitions.iter().any(|p| p.shared));
            broken += usize::from(t.chain_broken);
            (all, t.skipped, t.chain_broken)
        });
        none += usize::from(got.is_none());
        assert_eq!(got, want);
    }
    println!("{rounds} disks: {logical} with several logical partitions, {shared} shared, {broken} broken chains, {none} without a table");
    assert!(logical > rounds as usize / 50 && shared > 0 && broken > 0 && none > 0);
}
