//! What a Phai machine knows about itself.
//!
//! Every reader is split in two: a `parse_*` function that takes the file's text (tested on any
//! machine, Windows included) and [`Machine::read`], which opens the real files on Linux. Phai
//! Suite's `status.php` did this job in PHP; this is its Rust replacement, shared by the `phai`
//! command, the admin page and the status screen.

pub mod account;
pub mod acl;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
pub mod at;
pub mod board_clock;
pub mod clean;
pub mod devices;
pub mod home;
pub mod ifaces;
pub mod init;
pub mod listen;
pub mod login;
pub mod medium;
pub mod notify;
pub mod own;
pub mod packages;
pub mod peer;
pub mod perf;
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
pub mod procs;
pub mod random;
pub mod share;
pub mod words;
pub mod signal;
pub mod tz;

use std::collections::BTreeMap;
use std::fmt;

/// What went wrong reading the machine's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A file had no line the reader needs (the file's path or name, and the field).
    Missing(&'static str, &'static str),
    /// A value was there but was not a number (the field, and the text).
    BadNumber(&'static str, String),
    /// A file could not be opened (its path, and the system's message).
    Io(&'static str, String),
    /// This machine is not Linux: the files do not exist here.
    Unsupported,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Missing(file, field) => write!(f, "{file} has no {field}"),
            Error::BadNumber(field, text) => write!(f, "{field} is not a number: {text:?}"),
            Error::Io(path, msg) => write!(f, "cannot read {path}: {msg}"),
            Error::Unsupported => write!(f, "this works on a Phai machine (Linux) only"),
        }
    }
}

impl std::error::Error for Error {}

/// Memory, from `/proc/meminfo`, in kibibytes as the kernel gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Memory {
    pub total_kib: u64,
    /// What programs could still take without the machine swapping (`MemAvailable`). The kernel
    /// keeps a reserve out of it (its watermarks), so on a small idle machine it is tens of MiB
    /// below what is free.
    pub available_kib: u64,
    /// What is in use: `MemTotal - MemFree - Buffers - Cached - SReclaimable + Shmem`, as htop
    /// and procps count it, with files in RAM (tmpfs, the root of a CD-booted machine) counted as
    /// used. Cache the kernel can drop at once is not counted.
    pub in_use_kib: u64,
}

impl Memory {
    pub fn used_kib(&self) -> u64 {
        self.in_use_kib
    }

    /// Used memory as a whole percentage of the total (0 when the total is 0).
    pub fn used_percent(&self) -> u8 {
        if self.total_kib == 0 {
            return 0;
        }
        ((self.used_kib() as u128 * 100 + self.total_kib as u128 / 2) / self.total_kib as u128) as u8
    }
}

/// Reads `/proc/meminfo`'s text (proc(5)). `MemAvailable` has been there since Linux 3.14. When
/// a field of the in-use sum is missing, in use is `MemTotal - MemAvailable`.
pub fn parse_meminfo(text: &str) -> Result<Memory, Error> {
    let keys = ["MemTotal", "MemAvailable", "MemFree", "Buffers", "Cached", "SReclaimable", "Shmem"];
    let mut found: [Option<u64>; 7] = [None; 7];
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else { continue };
        let Some(i) = keys.iter().position(|k| *k == key.trim()) else { continue };
        let number = rest.trim().trim_end_matches("kB").trim();
        found[i] = Some(number.parse::<u64>().map_err(|_| Error::BadNumber("meminfo", number.to_string()))?);
    }
    let total = found[0].ok_or(Error::Missing("/proc/meminfo", "MemTotal"))?;
    let available = found[1].ok_or(Error::Missing("/proc/meminfo", "MemAvailable"))?;
    let in_use = match (found[2], found[3], found[4], found[5], found[6]) {
        (Some(free), Some(buffers), Some(cached), Some(srec), Some(shmem)) => (total + shmem).saturating_sub(free + buffers + cached + srec),
        _ => total.saturating_sub(available),
    };
    Ok(Memory { total_kib: total, available_kib: available, in_use_kib: in_use })
}

/// Reads `/proc/uptime`'s first number: whole seconds since the machine started.
pub fn parse_uptime(text: &str) -> Result<u64, Error> {
    let first = text
        .split_whitespace()
        .next()
        .ok_or(Error::Missing("/proc/uptime", "uptime"))?;
    let whole = first.split('.').next().unwrap_or(first);
    whole
        .parse()
        .map_err(|_| Error::BadNumber("uptime", first.to_string()))
}

/// Reads `/proc/loadavg`'s three load averages (1, 5 and 15 minutes).
pub fn parse_loadavg(text: &str) -> Result<[f32; 3], Error> {
    let mut out = [0.0; 3];
    let mut words = text.split_whitespace();
    for slot in &mut out {
        let word = words.next().ok_or(Error::Missing("/proc/loadavg", "load"))?;
        *slot = word
            .parse()
            .map_err(|_| Error::BadNumber("loadavg", word.to_string()))?;
    }
    Ok(out)
}

/// The OS's name and version, from `/etc/os-release`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OsRelease {
    /// `PRETTY_NAME`, for example "Phai Server 1.0" (or `NAME` when there is no pretty one).
    pub name: String,
    /// `ID`, for example "phai" or "alpine".
    pub id: String,
    /// `VERSION_ID`, for example "1.0" (empty on a rolling system).
    pub version: String,
}

/// Reads `/etc/os-release` (freedesktop.org's os-release format: shell-style `KEY=value`, where a
/// value may be in single or double quotes and `\` escapes `"`, `\`, `$` and `` ` `` inside double
/// quotes).
pub fn parse_os_release(text: &str) -> OsRelease {
    let pairs = parse_assignments(text);
    let get = |k: &str| pairs.get(k).cloned().unwrap_or_default();
    let pretty = get("PRETTY_NAME");
    OsRelease {
        name: if pretty.is_empty() { get("NAME") } else { pretty },
        id: get("ID"),
        version: get("VERSION_ID"),
    }
}

/// The system's name from Phai's own release file and the OS's, Phai's first.
///
/// On Alpine, `/etc/os-release` (a link to `/usr/lib/os-release`) belongs to the
/// `alpine-release` package, so an update would write over a Phai name put there (checked on
/// Alpine 3.24.3, 2026-11-30). Phai's name lives in `/etc/phai-release` instead, in the same
/// format. Phai Suite's `/etc/phai-release` is one plain line ("Phai Server 1.0") with no
/// `NAME=`: such a file is not taken, and the OS's own name is used.
pub fn parse_release(phai_release: Option<&str>, os_release: &str) -> OsRelease {
    if let Some(text) = phai_release {
        let pairs = parse_assignments(text);
        if pairs.contains_key("NAME") || pairs.contains_key("PRETTY_NAME") {
            return parse_os_release(text);
        }
    }
    parse_os_release(os_release)
}

/// Which edition this is: `VARIANT_ID` of /etc/phai-release (`server`, `desktop`), the product an
/// update must be for. A file without it is a Server's from before the Desktop (their CDs wrote
/// none), so `server`.
pub fn edition(phai_release: Option<&str>) -> String {
    phai_release.and_then(|t| parse_assignments(t).remove("VARIANT_ID")).map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty()).unwrap_or_else(|| "server".into())
}

fn parse_assignments(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        out.insert(key.trim().to_string(), unquote(value.trim()));
    }
    out
}

fn unquote(value: &str) -> String {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\'' {
        return value[1..value.len() - 1].to_string();
    }
    if bytes.len() >= 2 && bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"' {
        let inner = &value[1..value.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some(n @ ('"' | '\\' | '$' | '`')) => out.push(n),
                    Some(n) => {
                        out.push('\\');
                        out.push(n);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }
    value.to_string()
}

/// Reads a Phai status file: one `key=value` a line, no quotes (for example
/// `/var/lib/phai/backup-status`, which Phai Suite's backup writes). Blank lines and `#` lines are
/// skipped; a later key replaces an earlier one.
pub fn parse_status(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            out.insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    out
}

/// SIGHUP to the process whose command line is `cmd` (its words joined by spaces): read your
/// settings again.
#[cfg(unix)]
pub fn hup(cmd: &str) {
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    let Ok(dir) = std::fs::read_dir("/proc") else { return };
    for e in dir.flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<i32>() else { continue };
        let line = std::fs::read(e.path().join("cmdline")).unwrap_or_default();
        let words: Vec<String> = line.split(|b| *b == 0).filter(|w| !w.is_empty()).map(|w| String::from_utf8_lossy(w).into_owned()).collect();
        let name = words.first().map(|w| w.rsplit('/').next().unwrap_or(w).to_string()).unwrap_or_default();
        if !words.is_empty() && std::iter::once(name).chain(words[1..].iter().cloned()).collect::<Vec<_>>().join(" ") == cmd {
            // SAFETY: kill(2) with a pid read from /proc.
            unsafe { kill(pid, 1) };
        }
    }
}

#[cfg(not(unix))]
pub fn hup(_: &str) {}

/// A length of time in words, largest units first, at most two of them: "3 days 4 hours",
/// "5 minutes", "less than a minute".
pub fn duration_en(seconds: u64) -> String {
    duration_words(seconds, ["day", "hour", "minute"], true, "less than a minute")
}

/// The same in Thai: "3 วัน 4 ชั่วโมง", "5 นาที", "ไม่ถึงนาที". For screens that can draw Thai
/// (the status screen, the admin page) - the Linux text console cannot.
pub fn duration_th(seconds: u64) -> String {
    duration_words(seconds, ["วัน", "ชั่วโมง", "นาที"], false, "ไม่ถึงนาที")
}

fn duration_words(seconds: u64, units: [&str; 3], plural: bool, none: &str) -> String {
    let counts = [seconds / 86_400, seconds % 86_400 / 3_600, seconds % 3_600 / 60];
    let parts: Vec<String> = counts
        .iter()
        .zip(units)
        .filter(|(n, _)| **n > 0)
        .take(2)
        .map(|(n, unit)| {
            let s = if plural && *n != 1 { "s" } else { "" };
            format!("{n} {unit}{s}")
        })
        .collect();
    if parts.is_empty() {
        none.to_string()
    } else {
        parts.join(" ")
    }
}


/// A battery as the kernel's power_supply class shows it (Documentation/ABI/testing/sysfs-class-power):
/// its charge in percent and whether it is charging, from the files `capacity` and `status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    /// "Full" or "Not charging" on the charger.
    pub plugged: bool,
}

/// One battery from the text of its `type`, `capacity` and `status` files; None when it is not a
/// battery (a charger is "Mains", a mouse's battery has `scope` Device and is left to its program).
pub fn parse_battery(kind: &str, capacity: &str, status: &str) -> Option<Battery> {
    if kind.trim() != "Battery" {
        return None;
    }
    let percent = capacity.trim().parse::<u8>().ok()?.min(100);
    let st = status.trim();
    Some(Battery { percent, charging: st == "Charging", plugged: matches!(st, "Charging" | "Full" | "Not charging") })
}

/// The machine's own battery (the first under /sys/class/power_supply whose scope is not Device).
pub fn read_battery() -> Option<Battery> {
    let mut names: Vec<_> = std::fs::read_dir("/sys/class/power_supply").ok()?.flatten().map(|e| e.path()).collect();
    names.sort();
    names.into_iter().find_map(|d| {
        let f = |n: &str| std::fs::read_to_string(d.join(n)).unwrap_or_default();
        if f("scope").trim() == "Device" {
            return None;
        }
        parse_battery(&f("type"), &f("capacity"), &f("status"))
    })
}

/// The machine as it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct Machine {
    pub os: OsRelease,
    pub hostname: String,
    pub memory: Memory,
    pub uptime_seconds: u64,
    pub load: [f32; 3],
}

impl Machine {
    /// Reads the real files. On a machine that is not Linux this is [`Error::Unsupported`].
    pub fn read() -> Result<Machine, Error> {
        if !cfg!(target_os = "linux") {
            return Err(Error::Unsupported);
        }
        let read = |path: &'static str| {
            std::fs::read_to_string(path).map_err(|e| Error::Io(path, e.to_string()))
        };
        let phai_release = std::fs::read_to_string("/etc/phai-release").ok();
        Ok(Machine {
            os: parse_release(phai_release.as_deref(), &read("/etc/os-release")?),
            hostname: read("/proc/sys/kernel/hostname")?.trim().to_string(),
            memory: parse_meminfo(&read("/proc/meminfo")?)?,
            uptime_seconds: parse_uptime(&read("/proc/uptime")?)?,
            load: parse_loadavg(&read("/proc/loadavg")?)?,
        })
    }
}

/// The release's stage as people read it, Thai first, from /etc/phai-release's `PHAI_STAGE` (docs/decisions.md
/// 2026-12-21: Preview before Alpha): "รุ่นทดลอง · Preview", or None for a release with no stage.
pub fn stage_words(phai_release: Option<&str>) -> Option<&'static str> {
    match phai_release.and_then(|t| parse_assignments(t).remove("PHAI_STAGE")).as_deref().map(str::trim) {
        Some("preview") => Some("รุ่นทดลอง · Preview"),
        Some("alpha") => Some("รุ่นอัลฟา · Alpha"),
        Some("beta") => Some("รุ่นเบตา · Beta"),
        Some("rc") => Some("รุ่นก่อนออกจริง · RC"),
        _ => None,
    }
}

/// The space of the file system holding `dir`: (bytes in all, bytes free for the person), by
/// statvfs(3); None where it cannot be asked.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
pub fn space(dir: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn statvfs(path: *const std::ffi::c_char, buf: *mut [u64; 16]) -> i32;
    }
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // struct statvfs on 64-bit Linux: f_bsize, f_frsize, f_blocks, f_bfree, f_bavail, ... 8 bytes
    // each (112 in all); the buffer of 128 is never too small (as phai-backup's free_bytes)
    let mut buf = [0u64; 16];
    // SAFETY: `c` is a NUL-terminated path living through the call; `buf` is larger than the
    // struct the C library writes.
    let r = unsafe { statvfs(c.as_ptr(), &mut buf) };
    (r == 0).then(|| (buf[1].saturating_mul(buf[2]), buf[1].saturating_mul(buf[4])))
}

#[cfg(not(all(target_os = "linux", target_pointer_width = "64")))]
pub fn space(_dir: &std::path::Path) -> Option<(u64, u64)> {
    None
}

/// An edition's name as people read it, Thai first (the owner, 2026-12-10: "ให้ขึ้นชื่อไทยก่อน
/// และค่อยภาษาอังกฤษ"): "Phai Server 0.1.1" is "เซิร์ฟเวอร์ไผ่ · Phai Server 0.1.1". Any other name stays.
pub fn thai_first(name: &str) -> String {
    for (en, th) in [("Phai Server", "เซิร์ฟเวอร์ไผ่"), ("Phai Desktop", "เดสก์ท็อปไผ่"), ("Phai OS", "ระบบปฏิบัติการไผ่")] {
        if name == en || name.strip_prefix(en).is_some_and(|r| r.starts_with(' ')) {
            return format!("{th} · {name}");
        }
    }
    name.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stage_in_thai_first() {
        assert_eq!(stage_words(Some("NAME=\"Phai Desktop\"\nPHAI_STAGE=preview\n")), Some("รุ่นทดลอง · Preview"));
        assert_eq!(stage_words(Some("PHAI_STAGE=\"rc\"\n")), Some("รุ่นก่อนออกจริง · RC"));
        assert_eq!(stage_words(Some("PHAI_STAGE=nightly\n")), None);
        assert_eq!(stage_words(Some("VERSION_ID=1.0.0\n")), None);
        assert_eq!(stage_words(None), None);
    }

    #[test]
    fn batteries_from_power_supply() {
        assert_eq!(parse_battery("Battery\n", "87\n", "Discharging\n"), Some(Battery { percent: 87, charging: false, plugged: false }));
        assert_eq!(parse_battery("Battery", "100", "Full"), Some(Battery { percent: 100, charging: false, plugged: true }));
        assert_eq!(parse_battery("Battery", "41", "Charging"), Some(Battery { percent: 41, charging: true, plugged: true }));
        assert_eq!(parse_battery("Mains", "", ""), None, "a charger is no battery");
        assert_eq!(parse_battery("Battery", "", "Unknown"), None);
    }

    const MEMINFO: &str = "MemTotal:        4028160 kB\nMemFree:          212340 kB\n\
                           MemAvailable:    3021120 kB\nBuffers:           10240 kB\n";

    #[test]
    fn meminfo() {
        let m = parse_meminfo(MEMINFO).unwrap();
        assert_eq!(m.total_kib, 4_028_160);
        assert_eq!(m.available_kib, 3_021_120);
        assert_eq!(m.used_kib(), 1_007_040, "no Cached or Shmem lines: total minus available");
        assert_eq!(m.used_percent(), 25);
    }

    /// Phai Server's CD, 1 minute after boot in a 2 GB VM (2026-12-01): 15 MiB of processes,
    /// 23 MiB of root in RAM, 149 MiB of the CD's pages in cache and a 70 MiB kernel reserve.
    #[test]
    fn meminfo_in_use_as_htop_counts_it() {
        let text = "MemTotal:        2019000 kB
MemFree:         1740424 kB
MemAvailable:    1762012 kB
Buffers:              84 kB
Cached:           172460 kB
Shmem:             23560 kB
SReclaimable:       8876 kB
";
        let m = parse_meminfo(text).unwrap();
        assert_eq!(m.in_use_kib, 2_019_000 + 23_560 - 1_740_424 - 84 - 172_460 - 8_876);
        assert_eq!(m.used_kib() / 1024, 117);
        assert_eq!((m.total_kib - m.available_kib) / 1024, 250, "the old measure, with cache and reserve");
    }

    #[test]
    fn meminfo_without_available_is_an_error() {
        assert_eq!(
            parse_meminfo("MemTotal: 100 kB\n"),
            Err(Error::Missing("/proc/meminfo", "MemAvailable"))
        );
        assert!(matches!(
            parse_meminfo("MemTotal: lots kB\nMemAvailable: 1 kB\n"),
            Err(Error::BadNumber(..))
        ));
    }

    #[test]
    fn empty_memory_is_zero_percent() {
        let m = Memory { total_kib: 0, available_kib: 0, in_use_kib: 0 };
        assert_eq!(m.used_percent(), 0);
    }

    #[test]
    fn uptime_and_load() {
        assert_eq!(parse_uptime("350735.47 234388.90\n").unwrap(), 350_735);
        assert_eq!(parse_uptime("12\n").unwrap(), 12);
        assert!(parse_uptime("").is_err());
        assert_eq!(parse_loadavg("0.20 0.18 0.12 1/80 11206\n").unwrap(), [0.20, 0.18, 0.12]);
        assert!(parse_loadavg("0.20 0.18").is_err());
    }

    #[test]
    fn os_release_quotes() {
        let text = "NAME=\"Alpine Linux\"\nID=alpine\nVERSION_ID=3.24.0\n\
                    PRETTY_NAME=\"Alpine Linux v3.24\"\n# a comment\nHOME_URL='https://x/'\n";
        let os = parse_os_release(text);
        assert_eq!(os.name, "Alpine Linux v3.24");
        assert_eq!(os.id, "alpine");
        assert_eq!(os.version, "3.24.0");
        assert_eq!(parse_assignments(text)["HOME_URL"], "https://x/");
    }

    #[test]
    fn os_release_escapes_and_fallback() {
        let os = parse_os_release("NAME=\"Phai \\\"Server\\\" \\$1\"\nID=phai\n");
        assert_eq!(os.name, "Phai \"Server\" $1");
        assert_eq!(os.version, "");
    }

    /// An update is checked against the edition it is for (the audit's 12: phaid said "server"
    /// on a Desktop too, so a Desktop's own updates were refused).
    #[test]
    fn the_edition_is_the_release_files_variant() {
        assert_eq!(edition(Some("NAME=\"Phai Desktop\"
VARIANT_ID=desktop
")), "desktop");
        assert_eq!(edition(Some("VARIANT_ID=\"server\"
")), "server");
        assert_eq!(edition(Some("NAME=\"Phai Server\"
VERSION_ID=0.1
")), "server");
        assert_eq!(edition(Some("VARIANT_ID=
")), "server");
        assert_eq!(edition(None), "server");
    }

    #[test]
    fn phai_release_comes_first() {
        let alpine = "NAME=\"Alpine Linux\"\nID=alpine\nVERSION_ID=3.24.3\nPRETTY_NAME=\"Alpine Linux v3.24\"\n";
        let phai = "NAME=\"Phai Server\"\nID=phai\nID_LIKE=alpine\nVERSION_ID=0.1\n\
                    PRETTY_NAME=\"Phai Server 0.1\"\nVARIANT_ID=server\n";
        let os = parse_release(Some(phai), alpine);
        assert_eq!((os.name.as_str(), os.id.as_str(), os.version.as_str()), ("Phai Server 0.1", "phai", "0.1"));
        // No Phai file: the OS's own name.
        assert_eq!(parse_release(None, alpine).name, "Alpine Linux v3.24");
        // Phai Suite's one plain line is not an os-release file: the OS's own name.
        assert_eq!(parse_release(Some("Phai Server 1.0\n"), alpine).name, "Alpine Linux v3.24");
    }

    #[test]
    fn status_file() {
        let s = parse_status("running=0\nlast_ok=2026-11-30 02:00\n\n# x\nerror=\nrunning=1\n");
        assert_eq!(s["running"], "1");
        assert_eq!(s["last_ok"], "2026-11-30 02:00");
        assert_eq!(s["error"], "");
        assert_eq!(s.len(), 3);
    }

    #[test]
    fn durations() {
        assert_eq!(duration_en(30), "less than a minute");
        assert_eq!(duration_en(60), "1 minute");
        assert_eq!(duration_en(3 * 86_400 + 4 * 3_600 + 5 * 60), "3 days 4 hours");
        assert_eq!(duration_en(86_400 + 120), "1 day 2 minutes");
        assert_eq!(duration_th(3 * 86_400 + 4 * 3_600), "3 วัน 4 ชั่วโมง");
        assert_eq!(duration_th(59), "ไม่ถึงนาที");
    }

    #[test]
    fn read_says_unsupported_off_linux() {
        if !cfg!(target_os = "linux") {
            assert_eq!(Machine::read(), Err(Error::Unsupported));
        }
    }

    #[test]
    fn an_edition_thai_first() {
        assert_eq!(super::thai_first("Phai Server 0.1.1"), "เซิร์ฟเวอร์ไผ่ · Phai Server 0.1.1");
        assert_eq!(super::thai_first("Phai Desktop"), "เดสก์ท็อปไผ่ · Phai Desktop");
        assert_eq!(super::thai_first("Phai Serverless"), "Phai Serverless");
        assert_eq!(super::thai_first("Alpine Linux v3.24"), "Alpine Linux v3.24");
    }
}
