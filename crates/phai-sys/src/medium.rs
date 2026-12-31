//! The medium Phai started from (a CD, or the same image on a USB stick): where its packages are.
//!
//! Alpine's initramfs (nlplug-findfs) mounts the boot medium at `/media/<device>`: a CD at
//! `/media/cdrom`, a stick written by Rufus's DD mode at `/media/sda` or `/media/sdb` (the laptop,
//! 2026-12-06: Phai took a stick for an installed system, so the installer never opened). The
//! medium is the mount under `/media/` that holds `apks/`; the CD's place is kept as the answer
//! when nothing is mounted (the tests, and an installed system's `/etc/apk/repositories`).

/// Where a CD is mounted, and so the answer when no medium is found.
pub const CD: &str = "/media/cdrom";

/// The mount points under `/media/` in `/proc/mounts`' text, in order (`\040` is a space).
pub fn media_mounts(mounts: &str) -> Vec<String> {
    mounts
        .lines()
        .filter_map(|l| l.split_whitespace().nth(1))
        .map(|m| m.replace("\\040", " "))
        .filter(|m| m.starts_with("/media/") && m.len() > "/media/".len())
        .collect()
}

/// The boot medium among `mounts`: the first one where `has_apks(mount)` says `apks/` is there.
pub fn find_medium(mounts: &str, has_apks: impl Fn(&str) -> bool) -> Option<String> {
    media_mounts(mounts).into_iter().find(|m| has_apks(m))
}

/// The medium this machine started from, if it is still mounted (a live system).
pub fn medium() -> Option<String> {
    let mounts = std::fs::read_to_string("/proc/mounts").ok()?;
    find_medium(&mounts, |m| std::path::Path::new(m).join("apks").is_dir())
}

/// The medium's packages (`<medium>/apks`), or the CD's place when none is mounted.
pub fn medium_repo() -> String {
    format!("{}/apks", medium().as_deref().unwrap_or(CD))
}

/// Started from a CD or a stick and not installed: the live system that offers to install.
pub fn live() -> bool {
    medium().is_some() && !std::path::Path::new("/etc/phai/installed").exists()
}

/// The mount points of removable drives in /proc/mounts' text: `removable(name)` says whether the
/// disk `name` (sda, not sda1) is removable or on USB. The system's own `/` and `/boot` are never
/// one. Lifted from phaid's disk.rs (the recovery key saved to USB) on 2026-12-21, for SSH access's
/// keys too.
pub fn usb_mounts(mounts: &str, removable: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    for l in mounts.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() < 3 || f[1] == "/" || f[1].starts_with("/boot") {
            continue;
        }
        let Some(disk) = brought(f[0]) else { continue };
        // /proc/mounts writes a space in a path as \040
        let at = f[1].replace("\\040", " ");
        if removable(&disk) && !out.contains(&at) {
            out.push(at);
        }
    }
    out
}

/// The disk of `/dev/sdb1` (sdb) or of a card in a slot, `/dev/mmcblk0p1` (mmcblk0): what a person may have brought.
fn brought(source: &str) -> Option<String> {
    let name = source.strip_prefix("/dev/")?;
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if let Some(card) = name.strip_prefix("mmcblk") {
        // not an eMMC's boot areas (mmcblk0boot0), which nobody mounts
        let (number, part) = card.split_once('p').unwrap_or((card, ""));
        return (!number.is_empty() && digits(number) && digits(part)).then(|| format!("mmcblk{number}"));
    }
    name.starts_with("sd").then(|| name.chars().take_while(|c| c.is_ascii_alphabetic()).collect())
}

/// Whether the disk `name` (sda) is removable or on USB, as the kernel says (/sys/block).
pub fn removable(disk: &str) -> bool {
    let base = format!("/sys/block/{disk}");
    std::fs::read_to_string(format!("{base}/removable")).is_ok_and(|r| r.trim() == "1") || std::fs::canonicalize(&base).is_ok_and(|p| p.to_string_lossy().contains("/usb"))
}

/// The USB drives, and cards in a slot, mounted now, writable ones a person brought: not the stick Phai started from
/// (it holds `apks/`), not a read-only mount.
pub fn usb_drives() -> Vec<String> {
    let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    let read_only: Vec<String> = mounts.lines().filter(|l| l.split_whitespace().nth(3).is_some_and(|o| o.split(',').any(|x| x == "ro"))).filter_map(|l| l.split_whitespace().nth(1)).map(|m| m.replace("\\040", " ")).collect();
    usb_mounts(&mounts, removable).into_iter().filter(|m| !read_only.contains(m) && !std::path::Path::new(m).join("apks").is_dir()).collect()
}

/// Whether a disk's first sector of ISO 9660 (its bytes from 32768 on, ECMA-119 8.4) is a Phai disc's.
pub fn phai_disc(descriptor: &[u8]) -> bool {
    descriptor.get(..6) == Some(b"\x01CD001") && descriptor.get(40..44).is_some_and(|l| l.eq_ignore_ascii_case(b"phai"))
}

/// Is this mount's source (`/dev/sdb1`) the disk `name` (`sdb`) or a partition of it, and not another disk's (`sdba`, `nvme0n12`)?
pub fn on_disk(source: &str, name: &str) -> bool {
    let Some(rest) = source.strip_prefix("/dev/").and_then(|s| s.strip_prefix(name)) else { return false };
    let part = if name.ends_with(|c: char| c.is_ascii_digit()) && !rest.is_empty() { rest.strip_prefix('p').unwrap_or("x") } else { rest };
    rest.is_empty() || (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// Phai's install stick, never a disk to install on: the one this started from, or any other that can be unplugged and carries a
/// Phai disc (the medium is let go of when all of it is in memory, so what is mounted does not tell; the owner, 2026-12-27).
/// A disk of the machine's own that had the disc written on it once is not one.
pub fn install_stick(name: &str) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    if let Some(m) = medium() {
        if mounts.lines().any(|l| l.split_whitespace().next().is_some_and(|s| on_disk(s, name)) && media_mounts(l).contains(&m)) {
            return true;
        }
    }
    let mut d = [0; 72];
    let read = std::fs::File::open(format!("/dev/{name}")).and_then(|mut f| f.seek(SeekFrom::Start(32768)).and_then(|_| f.read_exact(&mut d)));
    read.is_ok() && phai_disc(&d) && removable(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_in_a_slot_is_a_drive_as_a_stick_is() {
        let mounts = "/dev/mmcblk0p1 /media/a/CARD vfat rw 0 0\n/dev/mmcblk1 /media/a/Whole\\040card exfat rw 0 0\n/dev/mmcblk2p2 / ext4 rw 0 0\n/dev/mmcblk0boot0 /mnt/x ext4 rw 0 0\n/dev/sdb1 /media/a/STICK vfat rw 0 0\n/dev/nvme0n1p3 /mnt/d ext4 rw 0 0\n/dev/mmcblkp1 /mnt/y ext4 rw 0 0\n";
        assert_eq!(usb_mounts(mounts, |_| true), ["/media/a/CARD", "/media/a/Whole card", "/media/a/STICK"]);
        // An eMMC soldered in is a disk of the machine's own.
        assert_eq!(usb_mounts(mounts, |d| d == "mmcblk0"), ["/media/a/CARD"]);
    }

    #[test]
    fn a_phai_disc_by_its_label_and_a_disk_by_its_name() {
        let mut d = *b"\x01CD001\x01\0LINUX                           phai-server 1.0.1 x86_64            ";
        assert!(phai_disc(&d));
        d[40..51].copy_from_slice(b"PHAI_KERNEL");
        assert!(phai_disc(&d));
        d[40..51].copy_from_slice(b"OTHER_LINUX");
        assert!(!phai_disc(&d) && !phai_disc(&[0; 72]) && !phai_disc(b"\x01CD001"));
        for (source, name, yes) in [
            ("/dev/sdb", "sdb", true), ("/dev/sdb1", "sdb", true), ("/dev/sdba1", "sdb", false), ("/dev/sda1", "sdb", false),
            ("/dev/nvme0n1p2", "nvme0n1", true), ("/dev/nvme0n1", "nvme0n1", true), ("/dev/nvme0n12", "nvme0n1", false), ("/dev/nvme0n1p", "nvme0n1", false), ("tmpfs", "sda", false),
        ] {
            assert_eq!(on_disk(source, name), yes, "{source} {name}");
        }
    }

    const STICK: &str = "rootfs / rootfs rw 0 0\n/dev/sda /media/sda iso9660 ro,relatime 0 0\n/dev/loop0 /.modloop squashfs ro 0 0\n/dev/sdb1 /media/rung/MY\\040USB vfat rw 0 0\n";

    #[test]
    fn the_stick_is_found_where_alpine_mounted_it() {
        assert_eq!(media_mounts(STICK), ["/media/sda", "/media/rung/MY USB"]);
        assert_eq!(find_medium(STICK, |m| m == "/media/sda").as_deref(), Some("/media/sda"));
        let cd = "/dev/sr0 /media/cdrom iso9660 ro 0 0\n";
        assert_eq!(find_medium(cd, |_| true).as_deref(), Some(CD));
    }

    #[test]
    fn a_drive_without_packages_is_not_the_medium() {
        assert_eq!(find_medium(STICK, |m| m == "/media/rung/MY USB").as_deref(), Some("/media/rung/MY USB"));
        assert_eq!(find_medium(STICK, |_| false), None, "an installed system: no medium");
        assert_eq!(find_medium("/dev/sda2 / ext4 rw 0 0\n/dev/x /media ext4 rw 0 0\n", |_| true), None, "/media itself is not one");
    }
}
