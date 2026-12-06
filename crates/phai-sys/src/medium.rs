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
        .map(|m| m.replace("\040", " "))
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

#[cfg(test)]
mod tests {
    use super::*;

    const STICK: &str = "rootfs / rootfs rw 0 0\n/dev/sda /media/sda iso9660 ro,relatime 0 0\n/dev/loop0 /.modloop squashfs ro 0 0\n/dev/sdb1 /media/rung/MY\040USB vfat rw 0 0\n";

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
