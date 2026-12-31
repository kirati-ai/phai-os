//! What stands on a disk, told from its first bytes as each format's specification lays them out: the kernel's name for
//! the file system, its UUID and its label. For `mount UUID=...` and `mount` without a type.

use crate::util::os;
use std::io::{Read, Seek, SeekFrom};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Volume {
    pub kind: &'static str,
    pub uuid: String,
    pub label: Vec<u8>,
}

/// So many of a volume's first bytes are looked at (btrfs begins at 64 KiB).
pub const LOOK: usize = 0x11000;

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// 8-4-4-4-12.
fn uuid(b: &[u8]) -> String {
    [&b[..4], &b[4..6], &b[6..8], &b[8..10], &b[10..16]].map(hex).join("-")
}

fn word(b: &[u8]) -> Vec<u8> {
    let b = b.split(|c| *c == 0).next().unwrap_or_default();
    let n = b.iter().rposition(|c| *c != b' ').map_or(0, |n| n + 1);
    b[..n].to_vec()
}

pub fn look(b: &[u8]) -> Option<Volume> {
    let at = |i: usize, n: usize| b.get(i..i + n);
    let is = |i: usize, s: &[u8]| at(i, s.len()) == Some(s);
    let n32 = |i: usize| at(i, 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let v = |kind, uuid, label| Some(Volume { kind, uuid, label });
    // ext2/3/4: the superblock at 1024 (the kernel's ext4 documentation, "Super Block"); one driver reads all three
    if is(1024 + 56, &[0x53, 0xEF]) {
        return v("ext4", uuid(at(1024 + 104, 16)?), word(at(1024 + 120, 16)?));
    }
    if is(0, b"XFSB") {
        return v("xfs", uuid(at(32, 16)?), word(at(108, 12)?));
    }
    if is(0x10040, b"_BHRfS_M") {
        return v("btrfs", uuid(at(0x10020, 16)?), word(at(0x1012b, 256)?));
    }
    if is(0, b"hsqs") {
        return v("squashfs", String::new(), Vec::new());
    }
    if is(0x400, &[0x10, 0x20, 0xF5, 0xF2]) {
        // the label is UTF-16
        let l: Vec<u16> = at(0x400 + 124, 1024)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        return v("f2fs", uuid(at(0x400 + 108, 16)?), String::from_utf16_lossy(&l).into_bytes());
    }
    if is(4086, b"SWAPSPACE2") {
        return v("swap", uuid(at(1036, 16)?), word(at(1052, 16)?));
    }
    if is(0, b"LUKS\xba\xbe") {
        return v("crypto_LUKS", String::from_utf8_lossy(&word(at(168, 40)?)).into_owned(), word(at(24, 48)?));
    }
    // the boot sectors: exFAT and NTFS by their names, FAT by its table of parameters
    if is(510, &[0x55, 0xAA]) {
        let short = |n: u32| format!("{:04X}-{:04X}", n >> 16, n & 0xffff);
        if is(3, b"EXFAT   ") {
            return v("exfat", short(n32(100)), Vec::new());
        }
        if is(3, b"NTFS    ") {
            return v("ntfs3", at(72, 8)?.iter().rev().map(|b| format!("{b:02X}")).collect(), Vec::new());
        }
        let label = |i: usize| at(i, 11).map(word).filter(|l| l != b"NO NAME").unwrap_or_default();
        if is(82, b"FAT32   ") {
            return v("vfat", short(n32(67)), label(71));
        }
        if is(54, b"FAT") {
            return v("vfat", short(n32(39)), label(43));
        }
    }
    // ISO 9660: the first volume descriptor at sector 16; its number is when it was made
    if is(0x8001, b"CD001") {
        let t = word(at(0x8000 + 813, 16)?);
        let t = String::from_utf8_lossy(&t).into_owned();
        let id = if t.len() == 16 && t.bytes().all(|c| c.is_ascii_digit()) { format!("{}-{}-{}-{}-{}-{}-{}", &t[..4], &t[4..6], &t[6..8], &t[8..10], &t[10..12], &t[12..14], &t[14..]) } else { String::new() };
        return v("iso9660", id, word(at(0x8000 + 40, 32)?));
    }
    None
}

pub fn of(path: &[u8]) -> Option<Volume> {
    let mut f = std::fs::File::open(os(path)).ok()?;
    let mut b = vec![0u8; LOOK];
    let mut n = 0;
    while n < b.len() {
        match f.read(&mut b[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            // a sector that cannot be read: what came before it is looked at
            Err(_) => break,
        }
    }
    let _ = f.seek(SeekFrom::Start(0));
    look(&b[..n])
}

/// The device a `UUID=...` or `LABEL=...` names, by a look at every disk the kernel tells of.
pub fn find(kind: &[u8], what: &[u8]) -> Option<Vec<u8>> {
    let list = std::fs::read_to_string("/proc/partitions").ok()?;
    let mut first: Option<Vec<u8>> = None;
    for l in list.lines().skip(2) {
        let mut f = l.split_ascii_whitespace().skip(2);
        let (Some(size), Some(name)) = (f.next(), f.next()) else { continue };
        // an empty CD drive is slow to say so, and an extended partition has no volume
        if size == "0" || size == "1" || name.starts_with("ram") {
            continue;
        }
        let mut dev = format!("/dev/{name}").into_bytes();
        if name.starts_with("dm-") {
            if let Ok(n) = std::fs::read_to_string(format!("/sys/block/{name}/dm/name")) {
                dev = format!("/dev/mapper/{}", n.trim()).into_bytes();
            }
        }
        let Some(v) = of(&dev) else { continue };
        let yes = if kind == b"UUID" { !v.uuid.is_empty() && v.uuid.as_bytes().eq_ignore_ascii_case(what) } else { !v.label.is_empty() && v.label == what };
        if yes {
            // a whole disk and its only partition cannot both have it, but a RAID's half and the RAID can: the later
            first = Some(dev);
        }
    }
    first
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn told_from_its_first_bytes() {
        let put = |parts: &[(usize, &[u8])]| {
            let mut b = vec![0u8; LOOK];
            parts.iter().for_each(|(i, s)| b[*i..*i + s.len()].copy_from_slice(s));
            b
        };
        let id: Vec<u8> = (1..=16).collect();
        let e = look(&put(&[(1080, &[0x53, 0xEF]), (1128, &id), (1144, b"root")])).unwrap();
        assert_eq!((e.kind, &e.uuid[..], &e.label[..]), ("ext4", "01020304-0506-0708-090a-0b0c0d0e0f10", &b"root"[..]));
        let f = look(&put(&[(510, &[0x55, 0xAA]), (82, b"FAT32   "), (67, &[0x78, 0x56, 0x34, 0x12]), (71, b"MY STICK   ")])).unwrap();
        assert_eq!((f.kind, &f.uuid[..], &f.label[..]), ("vfat", "1234-5678", &b"MY STICK"[..]));
        let i = look(&put(&[(0x8001, b"CD001"), (0x8028, b"PHAI_OS                         "), (0x832d, b"2026123008304500")])).unwrap();
        assert_eq!((i.kind, &i.uuid[..], &i.label[..]), ("iso9660", "2026-12-30-08-30-45-00", &b"PHAI_OS"[..]));
        assert_eq!(look(&put(&[(0, b"hsqs")])).unwrap().kind, "squashfs");
        // cut short anywhere, it is never read past its end
        let whole = put(&[(1080, &[0x53, 0xEF]), (0, b"XFSB"), (0x10040, b"_BHRfS_M"), (510, &[0x55, 0xAA]), (0x400, &[0x10, 0x20, 0xF5, 0xF2]), (4086, b"SWAPSPACE2"), (0x8001, b"CD001")]);
        for n in (0..LOOK).step_by(7) {
            look(&whole[..n]);
        }
        for bad in [&b""[..], &[0; 10], &[0xff; LOOK]] {
            assert_eq!(look(bad), None);
        }
    }
}
