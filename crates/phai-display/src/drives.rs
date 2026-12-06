//! Drives a person plugs in (a flash drive, a card, a USB disk): found, mounted for them under
//! /media/NAME/LABEL, and taken off safely. The file system is told from its own first sectors, as
//! each format's specification lays them out, so nothing outside Phai (blkid, udisks) is needed:
//! - FAT12/16/32: Microsoft's "FAT: General Overview of On-Disk Format" (the BPB; 0x55AA at 510,
//!   "FAT32   " at 82 or "FAT1x   " at 54; the volume label at 71 or 43);
//! - exFAT: Microsoft's "exFAT file system specification" (main boot sector: "EXFAT   " at 3);
//! - NTFS: the boot sector's OEM ID "NTFS    " at 3;
//! - ext2/3/4: the superblock at 1024, magic 0xEF53 at 1024+56, the label at 1024+120.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fs {
    Fat,
    ExFat,
    Ntfs,
    Ext,
}

impl Fs {
    /// The kernel's name for it (mount -t).
    pub fn kernel(self) -> &'static str {
        match self {
            Fs::Fat => "vfat",
            Fs::ExFat => "exfat",
            Fs::Ntfs => "ntfs3",
            Fs::Ext => "ext4",
        }
    }

    /// Mount options so the person owns what they see (FAT, exFAT and NTFS keep no Unix owners).
    pub fn options(self, uid: u32, gid: u32) -> String {
        match self {
            Fs::Fat => format!("uid={uid},gid={gid},utf8,flush,nosuid,nodev"),
            Fs::ExFat | Fs::Ntfs => format!("uid={uid},gid={gid},nosuid,nodev"),
            Fs::Ext => "nosuid,nodev".into(),
        }
    }
}

/// The file system in a partition's first 2048 bytes, and its label when it has one.
pub fn identify(b: &[u8]) -> Option<(Fs, String)> {
    let at = |o: usize, n: usize| b.get(o..o + n);
    if at(3, 8) == Some(b"EXFAT   ") {
        return Some((Fs::ExFat, String::new()));
    }
    if at(3, 8) == Some(b"NTFS    ") {
        return Some((Fs::Ntfs, String::new()));
    }
    if at(1080, 2) == Some(&[0x53, 0xEF]) {
        return Some((Fs::Ext, label(at(1144, 16).unwrap_or(&[]))));
    }
    if at(510, 2) == Some(&[0x55, 0xAA]) {
        if at(82, 5) == Some(b"FAT32") {
            return Some((Fs::Fat, label(at(71, 11).unwrap_or(&[]))));
        }
        if at(54, 4) == Some(b"FAT1") {
            return Some((Fs::Fat, label(at(43, 11).unwrap_or(&[]))));
        }
    }
    None
}

/// A label as stored (padded with spaces or zeros); "NO NAME" is FAT's word for none.
fn label(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b).trim_end_matches(['\0', ' ']).trim().to_string();
    if s == "NO NAME" {
        String::new()
    } else {
        s
    }
}

/// A folder name from a label: what a path may hold, never empty, never `.` or `..`.
pub fn folder(label: &str, device: &str) -> String {
    let clean: String = label.chars().map(|c| if c == '/' || c.is_control() { '_' } else { c }).collect();
    let clean = clean.trim().to_string();
    if clean.is_empty() || clean == "." || clean == ".." {
        device.rsplit('/').next().unwrap_or("drive").to_string()
    } else {
        clean
    }
}

/// The partitions in /proc/partitions' text (name only, e.g. "sdb1"), not whole disks that
/// have partitions, and not loop, ram, zram or the CD.
pub fn partitions(proc_partitions: &str) -> Vec<String> {
    let names: Vec<&str> = proc_partitions.lines().skip(2).filter_map(|l| l.split_whitespace().nth(3)).collect();
    names
        .iter()
        .filter(|n| !["loop", "ram", "zram", "sr", "fd", "dm-"].iter().any(|p| n.starts_with(p)))
        // a whole disk with partitions is left for its partitions
        .filter(|n| !names.iter().any(|m| m != *n && disk_of(m) == **n))
        .map(|n| n.to_string())
        .collect()
}

/// The disk a partition belongs to: sdb1 -> sdb, nvme0n1p2 -> nvme0n1, mmcblk0p1 -> mmcblk0.
pub fn disk_of(part: &str) -> String {
    if let Some(i) = part.rfind('p').filter(|&i| (part.starts_with("nvme") || part.starts_with("mmcblk")) && part[i + 1..].chars().all(|c| c.is_ascii_digit()) && i + 1 < part.len()) {
        return part[..i].to_string();
    }
    part.trim_end_matches(|c: char| c.is_ascii_digit()).to_string()
}

/// Disks the system runs from: every disk with a partition mounted at /, /boot, as the medium it
/// started from (a CD, or a USB stick at /media/sda: `medium`) or as swap, from /proc/mounts and
/// /proc/swaps; their partitions are never touched.
pub fn system_disks(mounts: &str, swaps: &str, medium: Option<&str>) -> Vec<String> {
    let mut v = Vec::new();
    for l in mounts.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() >= 2 && (f[1] == "/" || f[1] == "/boot" || f[1].starts_with("/media/cdrom") || Some(f[1]) == medium) {
            if let Some(dev) = f[0].strip_prefix("/dev/") {
                v.push(disk_of(dev));
            }
        }
    }
    for l in swaps.lines().skip(1) {
        if let Some(dev) = l.split_whitespace().next().and_then(|d| d.strip_prefix("/dev/")) {
            v.push(disk_of(dev));
        }
    }
    v.sort();
    v.dedup();
    v
}

/// Where a device is mounted now, from /proc/mounts (with its \040-style escapes undone).
pub fn mounted_at(mounts: &str, device: &str) -> Option<String> {
    mounts.lines().find_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        (f.len() >= 2 && f[0] == device).then(|| unescape(f[1]))
    })
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
            out.push(u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 4]).unwrap_or("0"), 8).unwrap_or(b'?'));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sector() -> Vec<u8> {
        vec![0u8; 2048]
    }

    #[test]
    fn file_systems_by_their_first_sectors() {
        // FAT32: the boot sector's signature, "FAT32   " at 82, the label at 71 (Microsoft's FAT spec)
        let mut b = sector();
        b[510] = 0x55;
        b[511] = 0xAA;
        b[82..90].copy_from_slice(b"FAT32   ");
        b[71..82].copy_from_slice(b"PHAI USB   ");
        assert_eq!(identify(&b), Some((Fs::Fat, "PHAI USB".into())));
        b[71..82].copy_from_slice(b"NO NAME    ");
        assert_eq!(identify(&b), Some((Fs::Fat, String::new())));
        // FAT16: "FAT16   " at 54, the label at 43
        let mut b = sector();
        b[510] = 0x55;
        b[511] = 0xAA;
        b[54..62].copy_from_slice(b"FAT16   ");
        b[43..54].copy_from_slice(b"CARD       ");
        assert_eq!(identify(&b), Some((Fs::Fat, "CARD".into())));
        // exFAT and NTFS by the name at 3
        let mut b = sector();
        b[3..11].copy_from_slice(b"EXFAT   ");
        assert_eq!(identify(&b).map(|x| x.0), Some(Fs::ExFat));
        let mut b = sector();
        b[3..11].copy_from_slice(b"NTFS    ");
        assert_eq!(identify(&b).map(|x| x.0), Some(Fs::Ntfs));
        // ext4: 0xEF53 at 1080 (little-endian), the label at 1144
        let mut b = sector();
        b[1080] = 0x53;
        b[1081] = 0xEF;
        b[1144..1148].copy_from_slice(b"data");
        assert_eq!(identify(&b), Some((Fs::Ext, "data".into())));
        assert_eq!(identify(&sector()), None, "nothing known");
        assert_eq!(identify(&[0u8; 10]), None, "too short");
        assert_eq!(Fs::Fat.options(1000, 1000), "uid=1000,gid=1000,utf8,flush,nosuid,nodev");
    }

    #[test]
    fn partitions_disks_and_the_system() {
        let pp = "major minor  #blocks  name\n\n   8        0    8388608 sda\n   8        1     262144 sda1\n   8        2    8125440 sda2\n   8       16    1048576 sdb\n   8       17    1047552 sdb1\n   8       32     524288 sdc\n  11        0    1048575 sr0\n   7        0      12345 loop0\n 259        0  500000000 nvme0n1\n 259        1     500000 nvme0n1p1\n";
        assert_eq!(partitions(pp), vec!["sda1", "sda2", "sdb1", "sdc", "nvme0n1p1"], "a disk with no partitions is one itself");
        assert_eq!(partitions("x\n\n 8 0 1 sda\n 8 1 1 sda1\n 8 10 1 sda10\n"), vec!["sda1", "sda10"], "sda10 is sda's, not sda1's");
        assert_eq!((disk_of("sdb1"), disk_of("nvme0n1p1"), disk_of("mmcblk0p2"), disk_of("sdc")), ("sdb".into(), "nvme0n1".into(), "mmcblk0".into(), "sdc".into()));
        let mounts = "/dev/sda2 / ext4 rw,relatime 0 0\n/dev/sda1 /boot vfat rw 0 0\nproc /proc proc rw 0 0\n/dev/sdb1 /media/rung/PHAI\\040USB vfat rw 0 0\n";
        assert_eq!(system_disks(mounts, "Filename Type Size Used Priority\n", None), vec!["sda"]);
        let stick = "/dev/sdc /media/sdc iso9660 ro 0 0\n";
        assert_eq!(system_disks(stick, "", Some("/media/sdc")), vec!["sdc"], "the stick Phai started from");
        assert!(system_disks(stick, "", None).is_empty());
        assert_eq!(mounted_at(mounts, "/dev/sdb1").as_deref(), Some("/media/rung/PHAI USB"));
        assert_eq!(mounted_at(mounts, "/dev/sdc"), None);
        assert_eq!(folder("PHAI USB", "/dev/sdb1"), "PHAI USB");
        assert_eq!(folder("", "/dev/sdb1"), "sdb1");
        assert_eq!(folder("..", "/dev/sdb1"), "sdb1");
        assert_eq!(folder("a/b", "/dev/sdb1"), "a_b");
    }
}
