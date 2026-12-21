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
        if f.len() < 3 || !f[0].starts_with("/dev/sd") || f[1] == "/" || f[1].starts_with("/boot") {
            continue;
        }
        let disk: String = f[0].trim_start_matches("/dev/").chars().take_while(|c| c.is_ascii_alphabetic()).collect();
        // /proc/mounts writes a space in a path as \040
        let at = f[1].replace("\\040", " ");
        if removable(&disk) && !out.contains(&at) {
            out.push(at);
        }
    }
    out
}

/// Whether the disk `name` (sda) is removable or on USB, as the kernel says (/sys/block).
pub fn removable(disk: &str) -> bool {
    let base = format!("/sys/block/{disk}");
    std::fs::read_to_string(format!("{base}/removable")).is_ok_and(|r| r.trim() == "1") || std::fs::canonicalize(&base).is_ok_and(|p| p.to_string_lossy().contains("/usb"))
}

/// The USB drives mounted now, writable ones a person brought: not the stick Phai started from
/// (it holds `apks/`), not a read-only mount.
pub fn usb_drives() -> Vec<String> {
    let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    let read_only: Vec<String> = mounts.lines().filter(|l| l.split_whitespace().nth(3).is_some_and(|o| o.split(',').any(|x| x == "ro"))).filter_map(|l| l.split_whitespace().nth(1)).map(|m| m.replace("\\040", " ")).collect();
    usb_mounts(&mounts, removable).into_iter().filter(|m| !read_only.contains(m) && !std::path::Path::new(m).join("apks").is_dir()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
