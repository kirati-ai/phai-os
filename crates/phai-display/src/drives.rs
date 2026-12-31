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

/// On Phai Kernel a stick's files are read by a program in a box, never by the kernel (its blueprint 5.4). Where it is not, mount(8) is used.
pub const STICK: &str = "/usr/local/bin/phai-stickfs";

/// One stick shown by [`STICK`]: from its start until its program ended.
pub struct Stick {
    pub dev: String,
    pub at: String,
    pub name: String,
    child: std::process::Child,
    said: std::sync::mpsc::Receiver<bool>,
    /// Its files are shown.
    pub shown: bool,
    /// It was let go, and its last writes may still be on their way.
    pub leaving: bool,
}

impl Stick {
    /// Starts reading `dev`, to be shown at `at` to one person. It may take seconds (a large stick's tables): ask [`Stick::ready`].
    pub fn start(program: &str, dev: &str, at: &str, name: &str, uid: u32, gid: u32) -> std::io::Result<Stick> {
        let mut child = std::process::Command::new(program)
            .args([dev, at, &uid.to_string(), &gid.to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .spawn()?;
        let (tx, said) = std::sync::mpsc::channel();
        let out = child.stdout.take();
        std::thread::spawn(move || {
            let mut line = String::new();
            if let Some(o) = out {
                let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(o), &mut line);
            }
            let _ = tx.send(line.starts_with("ready"));
        });
        Ok(Stick { dev: dev.into(), at: at.into(), name: name.into(), child, said, shown: false, leaving: false })
    }

    /// Once: whether its files are there now, or never will be. `None`: not known yet, or told already.
    pub fn ready(&mut self) -> Option<bool> {
        let r = self.said.try_recv().ok()?;
        self.shown = r;
        Some(r)
    }

    /// Whether its program ended, and whether all that was written is on the stick then.
    pub fn over(&mut self) -> Option<bool> {
        match self.child.try_wait() {
            Ok(None) => None,
            Ok(Some(st)) => Some(st.success()),
            Err(_) => Some(false),
        }
    }

    /// As [`Stick::over`], waited for at most `most`.
    pub fn put_away(&mut self, most: std::time::Duration) -> Option<bool> {
        self.leaving = true;
        let end = std::time::Instant::now() + most;
        loop {
            let r = self.over();
            if r.is_some() || std::time::Instant::now() >= end {
                return r;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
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

/// exFAT's label is an entry of the root folder, not of the boot sector (sections 3.1, 7.3): where the root's first bytes are, from the boot
/// sector. `None`: numbers that cannot be.
pub fn exfat_root(b: &[u8]) -> Option<u64> {
    let word = |o: usize| b.get(o..o + 4).map(|x| u64::from(u32::from_le_bytes([x[0], x[1], x[2], x[3]])));
    let (sector, cluster) = (u32::from(*b.get(108)?), u32::from(*b.get(109)?));
    if !(9..=12).contains(&sector) || cluster > 25 - sector {
        return None;
    }
    let (heap, root) = (word(88)?, word(96)?.checked_sub(2)?);
    heap.checked_add(root << cluster)?.checked_mul(1 << sector)
}

/// The label among the root's first entries.
pub fn exfat_label(entries: &[u8]) -> String {
    let e = entries.chunks_exact(32).take_while(|e| e[0] != 0).find(|e| e[0] == 0x83);
    let letters: Vec<u16> = e.map_or(Vec::new(), |e| e[2..24].chunks_exact(2).take(usize::from(e[1])).map(|c| u16::from_le_bytes([c[0], c[1]])).collect());
    label(String::from_utf16_lossy(&letters).as_bytes())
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

/// A device's size in bytes by /proc/partitions' text (in KiB there, on every kernel); 0: not there.
pub fn size(partitions: &str, device: &str) -> u64 {
    partitions
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>())
        .find(|f| f.len() == 4 && device.strip_prefix("/dev/") == Some(f[3]))
        .and_then(|f| f[2].parse::<u64>().ok())
        .map_or(0, |k| k.saturating_mul(1024))
}

/// Where a device is mounted now, from /proc/mounts (with its \040-style escapes undone).
pub fn mounted_at(mounts: &str, device: &str) -> Option<String> {
    mounts.lines().find_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        (f.len() >= 2 && f[0] == device).then(|| unescape(f[1]))
    })
}

/// Whether `device` is shown under /media by [`STICK`] (a FUSE mount of Phai's), as /proc/mounts says.
pub fn by_stickfs(mounts: &str, device: &str) -> bool {
    mounts.lines().map(|l| l.split_whitespace().collect::<Vec<_>>()).any(|f| f.len() > 2 && f[0] == device && f[1].starts_with("/media/") && f[2] == "fuse.phai")
}

/// Whether a [`STICK`] for `device` runs now. Asked of /proc, never of its folder: a drive that answers slowly would hold the desktop up.
pub fn stickfs_runs(device: &str) -> bool {
    std::fs::read_dir("/proc").into_iter().flatten().flatten().any(|e| {
        e.file_name().as_encoded_bytes()[0].is_ascii_digit() && std::fs::read(e.path().join("cmdline")).is_ok_and(|c| shows(&c, device))
    })
}

/// Whether a command line (its words ended by a zero each) is [`STICK`] with `device` as one of its words.
fn shows(cmdline: &[u8], device: &str) -> bool {
    let mut words = cmdline.split(|b| *b == 0);
    words.next().is_some_and(|p| p.ends_with(b"phai-stickfs")) && words.any(|w| w == device.as_bytes())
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

    #[test]
    fn a_stick_left_by_the_desktop_before() {
        let m = "/dev/sda2 / ext4 rw 0 0\n/dev/sdb1 /media/somsri/A fuse.phai rw 0 0\n/dev/sdc1 /media/somsri/B vfat rw 0 0\n/dev/sdd1 /mnt fuse.phai rw 0 0\nx\n";
        assert_eq!(["/dev/sda2", "/dev/sdb1", "/dev/sdc1", "/dev/sdd1", "/dev/sdb"].map(|d| by_stickfs(m, d)), [false, true, false, false, false]);
        assert!(shows(b"/usr/local/bin/phai-stickfs\0/dev/sdb1\0/media/somsri/A\0", "/dev/sdb1"));
        for other in [&b""[..], b"phai-stickfs", b"phai-stickfs\0/dev/sdb10\0", b"cat\0/dev/sdb1\0"] {
            assert!(!shows(other, "/dev/sdb1"));
        }
    }

    #[test]
    fn a_drives_size() {
        let t = "major minor  #blocks  name\n\n 241 16 100352 sdb\n 241 17 98304 sdb1\n 8 1 x sdc1\n";
        assert_eq!((size(t, "/dev/sdb1"), size(t, "/dev/sdb"), size(t, "/dev/sdb2"), size(t, "/dev/sdc1"), size("", "sdb")), (98304 * 1024, 100352 * 1024, 0, 0, 0));
    }

    fn sector() -> Vec<u8> {
        vec![0u8; 2048]
    }

    #[test]
    fn an_exfat_label_is_found_and_lies_are_borne() {
        let mut b = vec![0u8; 2048];
        assert_eq!(exfat_root(&b), None);
        (b[108], b[109]) = (9, 3);
        b[88..92].copy_from_slice(&4096u32.to_le_bytes());
        b[96..100].copy_from_slice(&5u32.to_le_bytes());
        assert_eq!(exfat_root(&b), Some((4096 + 3 * 8) * 512));
        b[96..100].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(exfat_root(&b), None);
        b[96..100].fill(0xFF);
        (b[108], b[109]) = (12, 13);
        assert!(exfat_root(&b).is_some());
        assert_eq!(exfat_root(&b[..100]), None);
        let mut e = vec![0u8; 96];
        (e[0], e[32], e[33]) = (0x81, 0x83, 200);
        for (i, u) in "แท่งไผ่".encode_utf16().enumerate() {
            e[34 + i * 2..36 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        assert_eq!(exfat_label(&e), "แท่งไผ่");
        assert_eq!(exfat_label(&e[..32]), "");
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
