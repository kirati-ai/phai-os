//! โปรแกรมสำนักงาน, for now (docs/decisions.md): LibreOffice comes installed with the Server (2026-12-23), until Phai
//! Office is finished; the person in charge may take it off in เพิ่มบริการ, and put it back.
//! Firefox ESR stays when it is taken off.
//!
//! The packages are roles/common.list's `apk libreoffice-` lines, never a name a request gives. They come
//! from Phai's CD or USB stick when one is in the machine (found mounted, or mounted here read-only),
//! else from Alpine over the internet; apk checks every package against the keys in /etc/apk/keys
//! either way. It takes minutes, so it runs behind: `services` says what it is doing and how it ended.

use phai_json::Value;
use std::path::Path;
use std::sync::Mutex;

/// The role's name in เพิ่มบริการ.
pub const NAME: &str = "apps";
/// The program that must be here for it to count as installed.
const PROGRAMS: [&str; 1] = ["/usr/bin/libreoffice"];
/// Free space asked for before starting: under 1,071 MB installed (that was with Firefox), and room for the server to live.
const NEED_KB: u64 = 2 * 1024 * 1024;
#[cfg_attr(not(unix), allow(dead_code))]
const MOUNT: &str = "/run/phai-apps-medium";

struct State {
    /// What it is doing now, in Thai; None when nothing runs.
    doing: Option<&'static str>,
    /// Why the last press did not work, in Thai; "" when it did.
    error: String,
}

static STATE: Mutex<State> = Mutex::new(State { doing: None, error: String::new() });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The packages: roles/common.list's LibreOffice lines.
pub fn packages() -> Vec<&'static str> {
    include_str!("../../../roles/common.list").lines().filter_map(|l| l.split('#').next()?.trim().strip_prefix("apk ")).map(str::trim).filter(|p| p.starts_with("libreoffice-")).collect()
}

pub fn installed() -> bool {
    PROGRAMS.iter().all(|p| Path::new(p).exists())
}

/// Its row in `services`' answer: the others' keys, and `doing` and `error` in words.
pub fn row() -> Value {
    let s = state();
    Value::object([
        ("name", Value::from(NAME)),
        ("service", Value::from("")),
        ("on", Value::from(installed())),
        ("here", Value::from(true)),
        ("doing", Value::from(s.doing.unwrap_or(""))),
        ("error", Value::from(s.error.as_str())),
    ])
}

/// Starts installing (`on`) or removing, behind; Err in words when it cannot start.
pub fn switch(on: bool) -> Result<Value, String> {
    let doing = if on { "กำลังติดตั้ง" } else { "กำลังถอน" };
    {
        let mut s = state();
        if let Some(d) = s.doing {
            return Err(format!("{d}อยู่ รอสักครู่"));
        }
        s.doing = Some(doing);
        s.error.clear();
    }
    // the mark is always taken away, even if the work panics: the button must not stay shut
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            state().doing = None;
        }
    }
    let done = Done;
    std::thread::Builder::new()
        .name("apps".into())
        .spawn(move || {
            let _done = done;
            if let Err(e) = work(on) {
                eprintln!("phaid: the office programs: {e}");
                state().error = e;
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Value::object([("service", Value::from(NAME)), ("on", Value::from(on)), ("note", Value::from(doing))]))
}

#[cfg(unix)]
fn work(on: bool) -> Result<(), String> {
    let mut args: Vec<String> = vec![];
    if !on {
        args.extend(["del", "--no-progress"].map(String::from));
        args.extend(packages().iter().map(|p| p.to_string()));
        return apk(&args).map_err(|_| "ถอนไม่สำเร็จ ดูสาเหตุใน /var/log/phai-apps.log".into());
    }
    if let Some(free) = free_kb("/").filter(|f| *f < NEED_KB) {
        return Err(format!("ที่ว่างในดิสก์ไม่พอ ต้องมีอย่างน้อย 2 GB ตอนนี้เหลือ {:.1} GB", free as f64 / 1048576.0));
    }
    let add = |sources: &[String], net: bool| {
        // the machine's own repositories file names a CD that is not there: only these sources
        let mut a: Vec<String> = ["add", "--no-progress", "--no-cache", "--repositories-file", "/dev/null"].map(String::from).to_vec();
        if !net {
            a.push("--no-network".into());
        }
        for s in sources {
            a.extend(["--repository".into(), s.clone()]);
        }
        a.extend(packages().iter().map(|p| p.to_string()));
        apk(&a)
    };
    let medium = Medium::find();
    if let Some(m) = &medium {
        match add(&[format!("{}/apks", m.at)], false) {
            Ok(()) => return Ok(()),
            // an older CD without them: Alpine is asked next
            Err(e) => eprintln!("phaid: the programs from {}: {e}", m.at),
        }
    }
    drop(medium);
    let version = std::fs::read_to_string("/etc/alpine-release").unwrap_or_default();
    let net = alpine(&version).ok_or("ไม่รู้รุ่นของ Alpine ในเครื่องนี้")?;
    add(&net, true).map_err(|_| "ติดตั้งไม่สำเร็จ เสียบแผ่นหรือ USB ของ Phai Server แล้วกดอีกครั้ง หรือต่ออินเทอร์เน็ต".into())
}

#[cfg(not(unix))]
fn work(_: bool) -> Result<(), String> {
    Err("Linux only".into())
}

/// Alpine's repositories for this machine's release ("3.24.1" is v3.24); None for anything odd.
pub fn alpine(version: &str) -> Option<[String; 2]> {
    let mut n = version.trim().split('.');
    let (a, b) = (n.next()?.parse::<u16>().ok()?, n.next()?.parse::<u16>().ok()?);
    Some(["main", "community"].map(|r| format!("https://dl-cdn.alpinelinux.org/alpine/v{a}.{b}/{r}")))
}

/// apk run, its words added to /var/log/phai-apps.log (the weekly update's log too).
#[cfg(unix)]
fn apk(args: &[String]) -> Result<(), String> {
    let log = std::fs::OpenOptions::new().create(true).append(true).open("/var/log/phai-apps.log").map_err(|e| e.to_string())?;
    let out = log.try_clone().map_err(|e| e.to_string())?;
    let s = std::process::Command::new("apk").args(args).stdin(std::process::Stdio::null()).stdout(out).stderr(log).status().map_err(|e| format!("apk: {e}"))?;
    if s.success() { Ok(()) } else { Err(format!("apk ended with {s}")) }
}

/// Free space of the file system at `at`, from BusyBox's `df -Pk`.
#[cfg(unix)]
fn free_kb(at: &str) -> Option<u64> {
    let o = std::process::Command::new("df").args(["-Pk", at]).output().ok()?;
    free_of(&String::from_utf8_lossy(&o.stdout))
}

#[cfg_attr(not(unix), allow(dead_code))]
fn free_of(df: &str) -> Option<u64> {
    df.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()
}

/// Phai's CD or stick in the machine; what was mounted here is let go when dropped.
#[cfg(unix)]
struct Medium {
    at: String,
    mounted: bool,
}

#[cfg(unix)]
impl Medium {
    fn find() -> Option<Medium> {
        if let Some(at) = phai_sys::medium::medium() {
            return Some(Medium { at, mounted: false });
        }
        let devices = std::fs::read_to_string("/proc/partitions").unwrap_or_default();
        std::fs::create_dir_all(MOUNT).ok()?;
        for d in devices_of(&devices) {
            if !is_iso(&format!("/dev/{d}")) {
                continue;
            }
            let ok = std::process::Command::new("mount").args(["-t", "iso9660", "-o", "ro,nosuid,nodev,noexec", &format!("/dev/{d}"), MOUNT]).output().is_ok_and(|o| o.status.success());
            if !ok {
                continue;
            }
            let m = Medium { at: MOUNT.into(), mounted: true };
            if Path::new(MOUNT).join("apks").is_dir() {
                return Some(m);
            }
        }
        None
    }
}

#[cfg(unix)]
impl Drop for Medium {
    fn drop(&mut self) {
        if self.mounted {
            let _ = std::process::Command::new("umount").arg(&self.at).output();
        }
    }
}

/// The devices of /proc/partitions' text a CD's image may be on: CDs, disks and partitions.
#[cfg_attr(not(unix), allow(dead_code))]
fn devices_of(partitions: &str) -> Vec<&str> {
    partitions.lines().skip(2).filter_map(|l| l.split_whitespace().nth(3)).filter(|n| !["loop", "ram", "zram", "fd", "dm-"].iter().any(|p| n.starts_with(p))).collect()
}

/// An ISO 9660 file system: "CD001" at byte 32,769 (ECMA-119 8.4).
#[cfg(unix)]
fn is_iso(device: &str) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(device) else { return false };
    let mut b = [0u8; 5];
    f.seek(SeekFrom::Start(32769)).is_ok() && f.read_exact(&mut b).is_ok() && &b == b"CD001"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_packages_are_the_lists() {
        let p = packages();
        assert!(p.len() == 5 && !p.contains(&"firefox-esr") && p.contains(&"libreoffice-writer") && p.contains(&"libreoffice-lang-th"), "{p:?}");
        assert!(p.iter().all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || "-_+.".contains(c)) && !n.starts_with('-')), "names only, never an option: {p:?}");
    }

    #[test]
    fn alpines_place_for_this_release() {
        assert_eq!(alpine("3.24.1\n").unwrap()[1], "https://dl-cdn.alpinelinux.org/alpine/v3.24/community");
        for odd in ["", "edge", "3", "3.x", "../../3.24", "3/.24"] {
            assert!(alpine(odd).is_none(), "{odd:?}");
        }
    }

    #[test]
    fn devices_and_free_space() {
        let t = "major minor  #blocks  name\n\n   8  0  100 sda\n   8  1  90 sda1\n  11  0  5 sr0\n   7  0  5 loop0\n 253 0 5 dm-0\n";
        assert_eq!(devices_of(t), ["sda", "sda1", "sr0"]);
        assert_eq!(free_of("Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/sda2 100 40 60 40% /\n"), Some(60));
        assert_eq!(free_of(""), None);
    }

    /// A press that fails says why and can be pressed again (here Linux's apk is not there).
    #[test]
    #[cfg(not(unix))]
    fn a_failed_press_lets_go() {
        switch(true).unwrap();
        for _ in 0..200 {
            if state().doing.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(state().doing.is_none() && !state().error.is_empty());
        assert_eq!(row().get("on").and_then(|v| v.as_bool()), Some(false));
        switch(true).unwrap();
    }
}
