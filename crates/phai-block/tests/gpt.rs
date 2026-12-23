//! The GPT: the writer lifted from phai-install checked field by field (UEFI 2.10 tables 5.4-5.6), and the
//! reader against tables written that way, broken on purpose: each check of 5.3.2, the backup taking over, and
//! headers that lie about the entry array.

use phai_block::gpt::{self, Broken, Guid, Partition, ReadError, Source, types};
use phai_block::{BlockDevice, MemDisk};

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn le64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

#[test]
fn crc32_check_value() {
    assert_eq!(gpt::crc32(b"123456789"), 0xCBF4_3926, "the IEEE 802.3 CRC's catalogued check value");
    assert_eq!(gpt::crc32(b""), 0);
}

#[test]
fn guids_are_mixed_endian() {
    let g = Guid::parse(types::EFI_SYSTEM).unwrap();
    assert_eq!(g.0, [0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11, 0xBA, 0x4B, 0x00, 0xA0, 0xC9, 0x3E, 0xC9, 0x3B]);
    assert_eq!(g.to_text(), types::EFI_SYSTEM);
    assert!(Guid::parse("not-a-guid").is_none());
    assert!(Guid::parse("C12A7328-F81F-11D2-BA4B-00A0C93EC93").is_none());
    assert!(Guid::parse("C12A7328F-81F-11D2-BA4B-00A0C93EC93B").is_none(), "a dash out of place");
    assert!(Guid::parse("C12A7328-F81F-11D2-BA4B-00A0C93EC9ก").is_none());
    let r = Guid::from_random([0xAB; 16]);
    let t = r.to_text();
    assert_eq!(&t[14..15], "4");
    assert_eq!(Guid::parse(&t), Some(r));
}

fn plan(block: u64, blocks: u64) -> Vec<Partition> {
    let (first, last) = gpt::usable(block, blocks).unwrap();
    let esp_start = gpt::align_up(block, first);
    let esp_end = esp_start + (1 << 20) / block - 1;
    vec![
        Partition { type_guid: Guid::parse(types::EFI_SYSTEM).unwrap(), unique_guid: Guid::from_random([1; 16]), first_lba: esp_start, last_lba: esp_end, attributes: gpt::LEGACY_BIOS_BOOTABLE, name: "phai-boot".into() },
        Partition { type_guid: Guid::parse(types::LINUX_FS).unwrap(), unique_guid: Guid::from_random([2; 16]), first_lba: gpt::align_up(block, esp_end + 1), last_lba: last, attributes: 0, name: "ระบบไผ่".into() },
    ]
}

/// A disk with only the table on it (the middle is left out: the reader never reads the partitions).
fn disk(block: u64, blocks: u64) -> (MemDisk, Vec<Partition>) {
    let parts = plan(block, blocks);
    let w = gpt::write(block, blocks, Guid::from_random([9; 16]), &parts, &[]).unwrap();
    let mut d = MemDisk::new(block as usize, blocks);
    d.bytes_mut()[..w.start.len()].copy_from_slice(&w.start);
    let at = (w.end_lba * block) as usize;
    d.bytes_mut()[at..at + w.end.len()].copy_from_slice(&w.end);
    (d, parts)
}

/// Lifted from phai-install's test: the layout of 5.3.1 and the fields of tables 5.4, 5.5 and 5.6.
#[test]
fn a_table_as_the_spec_lays_it_out() {
    let blocks = 1024 * 2048; // 1 GiB of 512-byte blocks
    let w = gpt::write(512, blocks, Guid::from_random([9; 16]), &plan(512, blocks), &[]).unwrap();
    assert_eq!(w.start.len(), 34 * 512);
    assert_eq!(w.end.len(), 33 * 512);
    let mbr = &w.start[..512];
    assert_eq!((mbr[446 + 4], le32(mbr, 446 + 8)), (0xEE, 1));
    assert_eq!(&mbr[510..512], &[0x55, 0xAA]);
    let h = &w.start[512..1024];
    assert_eq!(&h[0..8], b"EFI PART");
    assert_eq!((le32(h, 8), le32(h, 12)), (0x0001_0000, 92));
    let mut z = h[0..92].to_vec();
    z[16..20].fill(0);
    assert_eq!(le32(h, 16), gpt::crc32(&z));
    assert_eq!((le64(h, 24), le64(h, 32), le64(h, 40), le64(h, 48)), (1, blocks - 1, 34, blocks - 34));
    assert_eq!(le64(&w.start[1024..], 32), 2048, "on the 1 MiB boundary");
    let b = &w.end[32 * 512..];
    assert_eq!((le64(b, 24), le64(b, 32), le64(b, 72)), (blocks - 1, 1, blocks - 33));
}

#[test]
fn reads_what_was_written() {
    for (block, blocks) in [(512u64, 1u64 << 15), (4096, 1 << 13)] {
        let (mut d, parts) = disk(block, blocks);
        let t = gpt::read(&mut d).unwrap();
        assert_eq!(t.source, Source::Primary);
        assert_eq!(t.other, None);
        assert!(t.protective_mbr);
        assert_eq!(t.partitions.len(), 2);
        assert_eq!(t.partitions[0], (0, parts[0].clone()));
        assert_eq!(t.partitions[1].1.name, "ระบบไผ่");
        assert_eq!(t.disk_guid, Guid::from_random([9; 16]));
        assert_eq!((t.first_usable, t.last_usable), gpt::usable(block, blocks).unwrap(), "{block}");
    }
}

fn corrupt(d: &mut MemDisk, at: usize) {
    d.bytes_mut()[at] ^= 0x40;
}

/// Fixes a header's CRC32 after a field was changed on purpose, so the check after it is the one met.
fn reseal_header(d: &mut MemDisk, lba: u64) {
    let at = lba as usize * 512;
    let h = &mut d.bytes_mut()[at..at + 512];
    h[16..20].fill(0);
    let c = gpt::crc32(&h[0..92]);
    h[16..20].copy_from_slice(&c.to_le_bytes());
}

fn reseal_entries(d: &mut MemDisk, header_lba: u64) {
    let at = header_lba as usize * 512;
    let e_lba = le64(&d.bytes()[at..], 72);
    let n = u64::from(le32(&d.bytes()[at..], 80)) * u64::from(le32(&d.bytes()[at..], 84));
    // A header spoiled by the fuzz may point anywhere: reseal only what is on the disk.
    let Some(end) = e_lba.checked_mul(512).and_then(|s| s.checked_add(n)).filter(|e| *e <= d.bytes().len() as u64) else { return };
    let c = gpt::crc32(&d.bytes()[(e_lba * 512) as usize..end as usize]);
    d.bytes_mut()[at + 88..at + 92].copy_from_slice(&c.to_le_bytes());
    reseal_header(d, header_lba);
}

#[test]
fn the_backup_takes_over() {
    let blocks: u64 = 1 << 15;
    let last = blocks - 1;
    let cases: Vec<(Box<dyn Fn(&mut MemDisk)>, Broken)> = vec![
        (Box::new(|d| corrupt(d, 512)), Broken::NoSignature),
        (Box::new(|d| corrupt(d, 512 + 40)), Broken::HeaderCrc),
        (Box::new(|d| corrupt(d, 1024 + 5)), Broken::EntriesCrc),
        (Box::new(|d| { d.bytes_mut()[512 + 12] = 91; reseal_header(d, 1) }), Broken::HeaderSize),
        (Box::new(|d| { d.bytes_mut()[512 + 13] = 2; reseal_header(d, 1) }), Broken::HeaderSize),
        (Box::new(|d| { d.bytes_mut()[512 + 24] = 2; reseal_header(d, 1) }), Broken::MyLba),
        (Box::new(move |d| { d.bytes_mut()[512 + 48..512 + 56].copy_from_slice(&last.to_le_bytes()); reseal_header(d, 1) }), Broken::UsableRange),
        (Box::new(|d| { d.bytes_mut()[512 + 72] = 40; reseal_header(d, 1) }), Broken::EntryArray), // into the usable range
        (Box::new(|d| { d.bytes_mut()[512 + 80..512 + 84].copy_from_slice(&u32::MAX.to_le_bytes()); reseal_header(d, 1) }), Broken::EntryArray),
        (Box::new(|d| { d.bytes_mut()[512 + 84] = 100; reseal_header(d, 1) }), Broken::EntryArray),
        (Box::new(|d| { d.bytes_mut()[512 + 72..512 + 80].copy_from_slice(&(u64::MAX - 3).to_le_bytes()); reseal_header(d, 1) }), Broken::EntryArray),
        // The second partition starting inside the first.
        (Box::new(|d| { d.bytes_mut()[1024 + 128 + 32..1024 + 128 + 40].copy_from_slice(&3000u64.to_le_bytes()); reseal_entries(d, 1) }), Broken::Partition(1)),
        // Ending past the usable range, and ending before it starts.
        (Box::new(move |d| { d.bytes_mut()[1024 + 128 + 40..1024 + 128 + 48].copy_from_slice(&(last - 1).to_le_bytes()); reseal_entries(d, 1) }), Broken::Partition(1)),
        (Box::new(|d| { d.bytes_mut()[1024 + 40..1024 + 48].copy_from_slice(&10u64.to_le_bytes()); reseal_entries(d, 1) }), Broken::Partition(0)),
    ];
    for (i, (spoil, why)) in cases.iter().enumerate() {
        let (mut d, parts) = disk(512, blocks);
        spoil(&mut d);
        let t = gpt::read(&mut d).unwrap_or_else(|e| panic!("case {i}: {e:?}"));
        assert_eq!(t.source, Source::Backup, "case {i}");
        assert_eq!(t.other, Some(*why), "case {i}");
        assert_eq!(t.partitions[1].1, parts[1], "case {i}");
        // Both broken: no table.
        let (mut d, _) = disk(512, blocks);
        spoil(&mut d);
        corrupt(&mut d, (last * 512) as usize + 3);
        assert_eq!(gpt::read(&mut d), Err(ReadError::Broken { primary: *why, backup: Broken::NoSignature }), "case {i}");
    }
    // The primary whole, the backup broken: the primary, with the backup's fault reported.
    let (mut d, _) = disk(512, blocks);
    corrupt(&mut d, (last * 512) as usize + 50);
    let t = gpt::read(&mut d).unwrap();
    assert_eq!((t.source, t.other), (Source::Primary, Some(Broken::HeaderCrc)));
}

#[test]
fn devices_too_small_or_odd() {
    assert_eq!(gpt::read(&mut MemDisk::new(512, 5)), Err(ReadError::Device));
    let mut blank = MemDisk::new(512, 100);
    assert_eq!(gpt::read(&mut blank), Err(ReadError::Broken { primary: Broken::NoSignature, backup: Broken::NoSignature }));
    assert_eq!(gpt::write(512, 60, Guid::ZERO, &[], &[]), Err(gpt::WriteError::TooSmall));
    assert_eq!(gpt::write(1000, 6000, Guid::ZERO, &[], &[]), Err(gpt::WriteError::BadBlockSize));
    assert_eq!(blank.blocks(), 100);
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

/// Random bytes changed in the table's blocks, with the CRCs fixed now and then so the checks after them are
/// met: nothing panics, and every table taken has its partitions inside the usable range, apart.
#[test]
fn fuzz_the_reader() {
    let rounds: usize = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(20_000) / 10;
    let blocks = 8192u64;
    let (clean, _) = disk(512, blocks);
    let mut d = clean.clone();
    let mut r = Rng(0x1234_5678_9ABC_DEF1);
    let mut taken = 0;
    let head = 34 * 512;
    let tail = ((blocks - 33) * 512) as usize;
    for _ in 0..rounds {
        d.bytes_mut()[..head].copy_from_slice(&clean.bytes()[..head]);
        d.bytes_mut()[tail..].copy_from_slice(&clean.bytes()[tail..]);
        for _ in 0..1 + r.next() % 8 {
            let region = r.next() % 3;
            let at = match region {
                0 => 512 + (r.next() % 92) as usize,
                1 => 1024 + (r.next() % (256 + 64)) as usize,
                _ => ((blocks - 1) * 512 + r.next() % 92) as usize,
            };
            d.bytes_mut()[at] = r.next() as u8;
        }
        if r.next() % 2 == 0 {
            reseal_entries(&mut d, 1);
        }
        if r.next() % 4 == 0 {
            reseal_header(&mut d, blocks - 1);
        }
        if let Ok(t) = gpt::read(&mut d) {
            taken += 1;
            let mut ps: Vec<_> = t.partitions.iter().map(|p| (p.1.first_lba, p.1.last_lba)).collect();
            ps.sort();
            for p in &ps {
                assert!(p.0 >= t.first_usable && p.1 <= t.last_usable && p.0 <= p.1);
            }
            for w in ps.windows(2) {
                assert!(w[1].0 > w[0].1);
            }
        }
    }
    assert!(taken > 0);
}
