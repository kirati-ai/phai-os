//! Linux's way: the disks from /sys/block (Documentation/ABI: `removable`, `ro`, `size` in blocks of 512, `queue/
//! logical_block_size`, `device/vendor` and `model`), what is mounted from /proc/self/mountinfo (proc_pid_mountinfo(5)).
//! A block device opened with O_EXCL is refused by the kernel while anything has it mounted or holds it (open(2)), so nothing
//! can be written under a mounted file system even when this file's own look at it missed something.

use crate::{refuse, same, Disk, Error, Stick};
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::os::unix::fs::{FileExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const O_EXCL: i32 = 0o200;
const O_CLOEXEC: i32 = 0o2000000;
#[cfg(any(target_arch = "x86_64", target_arch = "x86", target_arch = "riscv64"))]
const O_DIRECT: i32 = 0o40000;
#[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
const O_DIRECT: i32 = 0o200000;
const UMOUNT_NOFOLLOW: i32 = 8;

extern "C" {
    fn umount2(target: *const std::ffi::c_char, flags: i32) -> i32;
}

/// Where people's drives are mounted; a disk mounted anywhere else is the system's own.
const PEOPLES: [&str; 3] = ["/media/", "/run/media/", "/mnt"];

pub fn list() -> Result<Vec<Disk>, Error> {
    let mounts = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let swaps = fs::read_to_string("/proc/swaps").unwrap_or_default();
    Ok(read(Path::new("/sys"), &mounts, &swaps))
}

/// The disks under `sys`, which a test makes of its own.
pub(crate) fn read(sys: &Path, mounts: &str, swaps: &str) -> Vec<Disk> {
    let mut names: Vec<String> = fs::read_dir(sys.join("block")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    // Not made of anything one plugs in.
    names.retain(|n| !["loop", "ram", "zram", "dm-", "md", "sr", "fd", "nbd"].iter().any(|p| n.starts_with(p)));
    let mounts = parse_mounts(mounts);
    names.iter().filter_map(|n| one(sys, n, &mounts, swaps)).collect()
}

fn text(p: PathBuf) -> String {
    fs::read_to_string(p).unwrap_or_default().trim().to_string()
}

fn one(sys: &Path, name: &str, mounts: &[(String, String)], swaps: &str) -> Option<Disk> {
    let at = sys.join("block").join(name);
    let bytes = text(at.join("size")).parse::<u64>().ok()?.checked_mul(512)?;
    let real = fs::canonicalize(&at).ok()?;
    // The path of a device on USB goes through its bus: .../usb2/2-1/2-1:1.0/host6/...
    let usb = real.components().any(|c| c.as_os_str().to_str().is_some_and(|c| c.strip_prefix("usb").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))));
    // The USB device's own number, on the way up from the disk.
    let serial = if usb { real.ancestors().map(|a| text(a.join("serial"))).find(|s| !s.is_empty()).unwrap_or_default() } else { String::new() };
    let mut parts = vec![(name.to_string(), at.clone())];
    parts.extend(fs::read_dir(&at).ok()?.flatten().filter(|e| e.path().join("partition").exists()).map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())));
    let (mut volumes, mut system) = (Vec::new(), false);
    for (n, p) in &parts {
        let dev = text(p.join("dev"));
        for (_, to) in mounts.iter().filter(|(d, _)| *d == dev) {
            system |= !PEOPLES.iter().any(|p| to.starts_with(p));
            volumes.push(to.clone());
        }
        // Encrypted, joined with others, or swap: something of the system's holds it.
        system |= fs::read_dir(p.join("holders")).is_ok_and(|mut d| d.next().is_some());
        system |= swaps.lines().any(|l| l.split_whitespace().next() == Some(&format!("/dev/{n}")));
    }
    let name_of = [text(at.join("device/vendor")), text(at.join("device/model"))].join(" ").trim().to_string();
    Some(Disk {
        path: format!("/dev/{name}"),
        name: name_of,
        serial,
        bytes,
        sector: text(at.join("queue/logical_block_size")).parse().unwrap_or(0),
        usb,
        removable: text(at.join("removable")) == "1",
        read_only: text(at.join("ro")) != "0",
        system,
        volumes,
    })
}

/// Each mount's device (`8:17`) and where it is, its escapes (`\040`) undone.
pub(crate) fn parse_mounts(t: &str) -> Vec<(String, String)> {
    t.lines().filter_map(|l| {
        let mut w = l.split(' ');
        let (dev, to) = (w.nth(2)?, w.nth(1)?);
        Some((dev.to_string(), unescape(to)))
    }).collect()
}

fn unescape(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let code = b.get(i + 1..i + 4).filter(|d| b[i] == b'\\' && d.iter().all(|c| (b'0'..=b'7').contains(c)));
        match code.map(|d| d.iter().fold(0u32, |n, c| n * 8 + u32::from(c - b'0'))) {
            Some(n) if n < 256 => {
                out.push(n as u8);
                i += 4;
            }
            _ => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The stick, held by this program alone; its volumes are taken off first.
pub struct Held {
    f: File,
    bytes: u64,
}

pub fn open(chosen: &Disk) -> Result<Held, Error> {
    let find = || list().map(|l| l.into_iter().find(|d| d.path == chosen.path));
    let now = find()?.ok_or(Error::Changed)?;
    if !same(chosen, &now) {
        return Err(Error::Changed);
    }
    if let Some(e) = refuse(&now) {
        return Err(e);
    }
    let io = |doing: &'static str| move |e: std::io::Error| match e.raw_os_error() {
        Some(16) => Error::InUse,
        Some(1 | 13) => Error::NotAllowed,
        _ if e.kind() == ErrorKind::NotFound => Error::Changed,
        _ => Error::Io { doing, at: 0, why: e.to_string() },
    };
    // The last mounted first: one may be inside another.
    for v in now.volumes.iter().rev() {
        let to = CString::new(v.as_str()).map_err(|_| Error::Changed)?;
        // SAFETY: a string ended by NUL, read only during the call. Never forced (no MNT_FORCE, no MNT_DETACH): what someone
        // is still writing is worth more than this stick.
        if unsafe { umount2(to.as_ptr(), UMOUNT_NOFOLLOW) } != 0 {
            return Err(io("taking the stick's drives off")(std::io::Error::last_os_error()));
        }
    }
    let f = OpenOptions::new().read(true).write(true).custom_flags(O_EXCL | O_DIRECT | O_CLOEXEC).open(&now.path).map_err(io("opening the stick"))?;
    // What was opened is what /sys tells of under that name, now that it cannot be changed for another unseen.
    let m = f.metadata().map_err(io("opening the stick"))?;
    let dev = text(Path::new("/sys/block").join(now.path.trim_start_matches("/dev/")).join("dev"));
    let (major, minor) = (((m.rdev() >> 8) & 0xfff) | ((m.rdev() >> 32) & !0xfff), (m.rdev() & 0xff) | ((m.rdev() >> 12) & !0xff));
    if !m.file_type().is_block_device() || dev != format!("{major}:{minor}") || !find()?.is_some_and(|d| same(chosen, &d)) {
        return Err(Error::Changed);
    }
    Ok(Held { f, bytes: now.bytes })
}

impl Stick for Held {
    fn bytes(&self) -> u64 {
        self.bytes
    }
    fn write_at(&mut self, at: u64, data: &[u8]) -> Result<(), String> {
        self.f.write_all_at(data, at).map_err(|e| e.to_string())
    }
    fn read_at(&mut self, at: u64, data: &mut [u8]) -> Result<(), String> {
        self.f.read_exact_at(data, at).map_err(|e| e.to_string())
    }
    fn flush(&mut self) -> Result<(), String> {
        self.f.sync_all().map_err(|e| e.to_string())
    }
}
