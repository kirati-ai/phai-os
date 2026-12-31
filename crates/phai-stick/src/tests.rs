use super::*;
use std::io::Cursor;

fn stick() -> Disk {
    Disk { path: "/dev/sdb".into(), name: "SanDisk Ultra".into(), serial: "4C53".into(), bytes: 8 << 20, sector: 512, usb: true, removable: true, read_only: false, system: false, volumes: vec![] }
}

fn iso(len: usize) -> Vec<u8> {
    let mut b: Vec<u8> = (0..len as u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
    b[510..512].copy_from_slice(&[0x55, 0xAA]);
    let v = &mut b[32768..];
    v[..7].copy_from_slice(b"\x01CD001\x01");
    v[40..72].copy_from_slice(b"phai-server 1.0.0-preview x86_64");
    v[80..84].copy_from_slice(&((len / 2048) as u32).to_le_bytes());
    b
}

/// A disk of memory. `real`: how much there is behind the size it tells, written round and round as the false ones do.
struct Mem {
    says: u64,
    held: Vec<u8>,
    writes: Vec<(u64, usize)>,
    pulled_after: usize,
    /// The byte it gives back wrong.
    flips: Option<usize>,
}

impl Mem {
    fn new(says: usize, real: usize) -> Mem {
        Mem { says: says as u64, held: vec![0xEE; real], writes: vec![], pulled_after: usize::MAX, flips: None }
    }
}

impl Stick for Mem {
    fn bytes(&self) -> u64 {
        self.says
    }
    fn write_at(&mut self, at: u64, data: &[u8]) -> Result<(), String> {
        assert!(at % 512 == 0 && data.len() % 512 == 0 && !data.is_empty() && at + data.len() as u64 <= self.says);
        assert_eq!(data.as_ptr() as usize % 4096, 0, "an address the uncached disk refuses");
        if self.writes.len() >= self.pulled_after {
            return Err("no such device".into());
        }
        self.writes.push((at, data.len()));
        let real = self.held.len();
        for (i, b) in data.iter().enumerate() {
            self.held[(at as usize + i) % real] = *b;
        }
        Ok(())
    }
    fn read_at(&mut self, at: u64, data: &mut [u8]) -> Result<(), String> {
        assert_eq!(data.as_ptr() as usize % 4096, 0);
        let real = self.held.len();
        for (i, b) in data.iter_mut().enumerate() {
            *b = self.held[(at as usize + i) % real];
            if self.flips == Some(at as usize + i) {
                *b ^= 1;
            }
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), String> {
        Ok(())
    }
}

const M: usize = 1 << 20;
fn starts(m: &Mem) -> bool {
    m.held[510..512] == [0x55, 0xAA]
}

#[test]
fn only_a_stick_is_ever_written() {
    assert_eq!(refuse(&stick()), None);
    type Change = fn(&mut Disk);
    let never: [(&str, Change); 7] = [
        ("the system", |d| d.system = true),
        ("an inner disk", |d| d.usb = false),
        ("an inner disk that says removable (a card reader, hot-swap SATA)", |d| (d.usb, d.removable) = (false, true)),
        ("a USB hard disk", |d| d.removable = false),
        ("a locked stick", |d| d.read_only = true),
        ("an empty reader", |d| d.bytes = 0),
        ("blocks of 4096", |d| d.sector = 4096),
    ];
    for (what, change) in never {
        let mut d = stick();
        change(&mut d);
        assert!(matches!(refuse(&d), Some(Error::Refused(_))), "{what}");
        assert!(sticks(vec![d]).is_empty(), "{what} is offered");
    }
}

#[test]
fn a_stick_changed_for_another_is_not_the_same() {
    let mut d = stick();
    d.volumes = vec!["/media/x".into()];
    assert!(same(&stick(), &d), "a volume mounted meanwhile changes nothing");
    let other: [fn(&mut Disk); 4] = [|d| d.serial = "4C54".into(), |d| d.bytes += 512, |d| d.name = "Kingston".into(), |d| d.path = "/dev/sdc".into()];
    for change in other {
        let mut d = stick();
        change(&mut d);
        assert!(!same(&stick(), &d));
    }
}

#[test]
fn written_whole_the_start_last_and_the_old_end_gone() {
    let (img, mut m) = (iso(3 * M + 2048), Mem::new(8 * M, 8 * M));
    let mut steps = vec![];
    let sum = Sha256::digest(&img);
    let made = make(&mut Cursor::new(&img), Some(sum), &mut m, |s, at, len| {
        assert!(at <= len);
        steps.push(s);
        true
    });
    assert_eq!(made, Ok(sum));
    assert!(m.held[..img.len()] == img[..]);
    assert!(m.held[7 * M..].iter().all(|b| *b == 0), "the old backup table");
    assert_eq!(m.writes.last(), Some(&(0, M)), "what makes it start is written last");
    steps.dedup();
    assert_eq!(steps, [Step::Checking, Step::Writing, Step::ReadingBack]);
}

#[test]
fn a_stick_exactly_as_large_as_the_image_or_a_little_larger() {
    let img = iso(2 * M + 2048);
    for more in [0, 512, 4096, M] {
        let mut m = Mem::new(img.len() + more, img.len() + more);
        assert!(make(&mut Cursor::new(&img), None, &mut m, |_, _, _| true).is_ok(), "{more} more");
        assert!(m.held[..img.len()] == img[..] && m.held[img.len()..].iter().all(|b| *b == 0));
    }
    let mut m = Mem::new(img.len() - 512, img.len() - 512);
    assert!(matches!(make(&mut Cursor::new(&img), None, &mut m, |_, _, _| true), Err(Error::TooSmall { .. })));
    assert!(m.writes.is_empty());
}

#[test]
fn a_damaged_image_never_touches_the_stick() {
    let mut img = iso(2 * M);
    let sum = Sha256::digest(&img);
    img[M + 7] ^= 1;
    let mut m = Mem::new(4 * M, 4 * M);
    assert_eq!(make(&mut Cursor::new(&img), Some(sum), &mut m, |_, _, _| true), Err(Error::WrongSum));
    assert!(m.writes.is_empty());
}

#[test]
fn an_image_of_no_iso_goes_by_its_sum_alone() {
    let img: Vec<u8> = (0..2 * M + 1024).map(|i| (i * 7 % 251) as u8).collect();
    let sum = Sha256::digest(&img);
    let mut m = Mem::new(img.len() + M, img.len() + M);
    assert!(matches!(make(&mut Cursor::new(&img), Some(sum), &mut m, |_, _, _| true), Err(Error::NotPhai(_))));
    assert_eq!(make_by_sum(&mut Cursor::new(&img), Sha256::digest(b"another"), &mut m, |_, _, _| true), Err(Error::WrongSum));
    assert!(matches!(make_by_sum(&mut Cursor::new(&img[..700]), sum, &mut m, |_, _, _| true), Err(Error::NotPhai(_))));
    assert!(matches!(make_by_sum(&mut Cursor::new(&[]), sum, &mut m, |_, _, _| true), Err(Error::NotPhai(_))));
    assert!(m.writes.is_empty());
    assert_eq!(make_by_sum(&mut Cursor::new(&img), sum, &mut m, |_, _, _| true), Ok(sum));
    assert!(m.held[..img.len()] == img[..], "the image");
    assert!(m.held[img.len()..].iter().all(|b| *b == 0), "the old end");
}

#[test]
fn a_stick_smaller_than_it_says_is_found_out() {
    let img = iso(5 * M);
    let mut m = Mem::new(64 * M, 3 * M);
    assert!(matches!(make(&mut Cursor::new(&img), None, &mut m, |_, _, _| true), Err(Error::Differs(_))));
    assert!(!starts(&m));
}

#[test]
fn one_wrong_bit_is_found_out_and_the_stick_left_dead() {
    let img = iso(3 * M);
    let mut m = Mem::new(4 * M, 4 * M);
    m.flips = Some(2 * M + 99);
    assert_eq!(make(&mut Cursor::new(&img), None, &mut m, |_, _, _| true), Err(Error::Differs(2 * M as u64)));
    assert!(!starts(&m));
}

#[test]
fn pulled_out_or_stopped_anywhere_it_never_looks_whole() {
    let img = iso(4 * M);
    for after in 0..6 {
        let mut m = Mem::new(8 * M, 8 * M);
        m.pulled_after = after;
        assert!(matches!(make(&mut Cursor::new(&img), None, &mut m, |_, _, _| true), Err(Error::Io { .. })), "after {after}");
        assert!(!starts(&m), "after {after} writes");
    }
    for stop in 0..9 {
        let (mut m, mut n) = (Mem::new(8 * M, 8 * M), 0);
        let r = make(&mut Cursor::new(&img), None, &mut m, |_, _, _| {
            n += 1;
            n <= stop
        });
        if stop < 8 {
            assert_eq!(r, Err(Error::Stopped), "stopped at {stop}");
            assert!(!starts(&m), "stopped at {stop}");
        }
    }
}

#[test]
fn only_phais_own_images() {
    let look = |b: &[u8]| image::look(&mut Cursor::new(b));
    let good = iso(64 * 2048);
    let i = look(&good).unwrap();
    assert_eq!((i.edition, i.label.as_str(), i.bytes), (image::Edition::Server, "phai-server 1.0.0-preview x86_64", 131072));
    let change = |at: usize, to: &[u8]| {
        let mut b = good.clone();
        b[at..at + to.len()].copy_from_slice(to);
        b
    };
    for (what, b) in [
        ("empty", vec![]),
        ("a picture", vec![7; 100_000]),
        ("another system", change(32768 + 40, b"Ubuntu 26.04 LTS amd64          ")),
        ("a name that only begins alike", change(32768 + 40, b"phai-serverless")),
        ("a disc only", change(510, &[0, 0])),
        ("cut short", good[..good.len() - 2048].to_vec()),
        ("a size of 8 TiB", change(32768 + 80, &[0xFF; 4])),
        ("half a block more", [&good[..], &[0; 100]].concat()),
    ] {
        assert!(matches!(look(&b), Err(Error::NotPhai(_))), "{what}");
    }
}

#[cfg(windows)]
#[test]
fn windows_words_are_read_with_care() {
    let mut b = vec![0u8; 80];
    b[10] = 1;
    for (at, v) in [(12, 40u32), (16, 50), (24, 60), (28, 7)] {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    b[40..47].copy_from_slice(b"SanDisk");
    b[50..55].copy_from_slice(b"Ultra");
    b[60..66].copy_from_slice(b"4C\x1b530");
    assert_eq!(windows::descriptor(&b), Some(("SanDisk Ultra".into(), "4C530".into(), true, true)));
    b[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(windows::descriptor(&b), None, "a word past the end");
    for n in 0..b.len() {
        let _ = windows::descriptor(&b[..n]);
    }
    let mut e = vec![0u8; 8 + 48];
    e[0] = 2;
    (e[8], e[32]) = (3, 5);
    assert_eq!(windows::extents(&e), [3, 5]);
    e[..4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(windows::extents(&e), [3, 5], "a count larger than what is there");
    assert_eq!(windows::extents(&[]), [0u32; 0]);
}

/// This computer itself, only looked at: the disk Windows runs from is known and never offered.
#[cfg(windows)]
#[test]
fn windows_own_disk_is_never_offered() {
    let all = list().unwrap();
    let own: Vec<_> = all.iter().filter(|d| d.system).collect();
    assert!(!own.is_empty(), "{all:?}");
    assert!(own.iter().all(|d| refuse(d).is_some() && matches!(open(d), Err(Error::Refused(_)))));
}

#[cfg(target_os = "linux")]
mod on_linux {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};

    fn put(at: &Path, files: &[(&str, &str)]) {
        for (f, t) in files {
            fs::create_dir_all(at.join(f).parent().unwrap()).unwrap();
            fs::write(at.join(f), format!("{t}\n")).unwrap();
        }
    }

    /// A /sys of two disks: sda inside, with one partition; sdb a stick, with one.
    fn sys(name: &str) -> PathBuf {
        let s = std::env::temp_dir().join(format!("phai-stick-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&s);
        fs::create_dir_all(s.join("block")).unwrap();
        let usb = "devices/pci0000:00/0000:00:14.0/usb2/2-1";
        put(&s.join(usb), &[("serial", "4C53")]);
        for (n, at, removable, dev) in [("sda", "devices/pci0000:00/0000:00:17.0/ata1/host0/block/sda".into(), "0", 0), ("sdb", format!("{usb}/2-1:1.0/host6/block/sdb"), "1", 16)] {
            let d = s.join(&at);
            put(&d, &[("size", "16384"), ("removable", removable), ("ro", "0"), ("dev", &format!("8:{dev}")), ("queue/logical_block_size", "512"), ("device/vendor", "SanDisk "), ("device/model", "Ultra   ")]);
            put(&d.join(format!("{n}1")), &[("partition", "1"), ("dev", &format!("8:{}", dev + 1))]);
            fs::create_dir_all(d.join(format!("{n}1/holders"))).unwrap();
            symlink(&d, s.join("block").join(n)).unwrap();
        }
        s
    }

    #[test]
    fn the_stick_alone_is_offered() {
        let s = sys("offer");
        let m = |sdb: &str| format!("22 1 8:1 / / rw - ext4 /dev/sda1 rw\n30 22 8:17 / {sdb} rw - vfat /dev/sdb1 rw\n");
        let all = linux::read(&s, &m(r"/media/rung/MY\040DATA"), "");
        assert_eq!(all.len(), 2);
        assert!(all[0].system && !all[0].usb && refuse(&all[0]).is_some());
        assert_eq!(all[1], Disk { volumes: vec!["/media/rung/MY DATA".into()], ..stick() });
        assert_eq!(refuse(&all[1]), None);
        // The machine runs from the stick, or keeps part of itself on it.
        for (mounts, swaps) in [(m("/boot"), ""), (m("/"), ""), (String::new(), "Filename Type\n/dev/sdb1 partition 1 0 -2\n")] {
            assert!(refuse(&linux::read(&s, &mounts, swaps)[1]).is_some(), "{mounts}{swaps}");
        }
        fs::write(s.join("block/sdb/sdb1/holders/dm-0"), "").unwrap();
        assert!(refuse(&linux::read(&s, "", "")[1]).is_some(), "encrypted and open");
        fs::remove_dir_all(s).unwrap();
    }
}
