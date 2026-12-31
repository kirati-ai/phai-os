//! What the machine is, on Phai OS: [`now`] reads [`Device`] (the same set as on Windows and the
//! web: phai-ui's `device_info.rs`), [`on_change`] says when it changes. From the files Linux
//! keeps (their man pages: proc(5), sysfs(5), statvfs(3), tzfile(5), locale(7)):
//!
//! - the time zone: `/etc/localtime`, a link into `/usr/share/zoneinfo` (its name) or a copy
//!   (`/etc/timezone` names it); the offset from its TZif data, the type in force now;
//! - languages: `LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG` as locale(7) orders them;
//! - the network: `/sys/class/net/<if>/operstate` up, not `lo`; a `wireless` folder in it Wi-Fi,
//!   `DEVTYPE=wwan` in its `uevent` a mobile network, else wired; online: a default route in
//!   `/proc/net/route` (or `ipv6_route`);
//! - the battery: `/sys/class/power_supply/*` of `type` Battery: `capacity`, `status` Charging;
//! - memory: `/proc/meminfo` MemTotal; storage: statvfs(3) on the program's folder;
//! - cores: what the program may run on.
//!
//! - the screen, touch, dark, being looked at: what the program's window hears from Phai Desktop
//!   ([`told`], by `drawn`'s Wayland loop); unknown until a window has heard it.
//!
//! Not yet known here (unknown, as the set allows): reduce motion (Phai Desktop has no such setting), the
//! calendar and digits (Phai OS has no locale of them yet).

#[path = "../device_info.rs"]
mod info;
pub use info::*;

use std::cell::RefCell;

/// A program on Phai OS is installed already: nothing to offer (the same call as a web app's).
pub fn can_install() -> bool {
    false
}

/// Nothing to do on Phai OS (a web app's offer to be installed, phai-web's `install`).
pub fn install() {}

/// What only the program's window knows: Wayland says it to a window, no file does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Window {
    /// The screen in design pixels, and device pixels for each.
    pub screen: Option<(i32, i32)>,
    pub pixel_ratio: Option<f32>,
    pub touch: Option<bool>,
    pub dark: Option<bool>,
    /// The desktop asks for its next frame (not minimized).
    pub visible: Option<bool>,
}

static WINDOW: std::sync::Mutex<Window> = std::sync::Mutex::new(Window { screen: None, pixel_ratio: None, touch: None, dark: None, visible: None });

/// The window's loop says what it has heard.
pub fn told(w: Window) {
    *WINDOW.lock().unwrap_or_else(|p| p.into_inner()) = w;
}

/// A screen of `mode` pixels at `ratio` device pixels a unit, in design pixels.
pub fn design_screen(mode: Option<(i32, i32)>, ratio: f32) -> Option<(i32, i32)> {
    let (w, h) = mode.filter(|&(w, h)| w > 0 && h > 0)?;
    (ratio > 0.0).then(|| ((w as f32 / ratio).round() as i32, (h as f32 / ratio).round() as i32))
}

/// The machine now.
pub fn now() -> Device {
    let mut d = Device { time_ms: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|t| t.as_millis() as i64), installed: Some(true), installable: Some(false), ..Default::default() };
    d.cores = std::thread::available_parallelism().ok().map(|n| n.get() as u32);
    d.languages = languages(|k| std::env::var(k).ok());
    #[cfg(target_os = "linux")]
    linux::read(&mut d);
    let w = *WINDOW.lock().unwrap_or_else(|p| p.into_inner());
    (d.screen, d.pixel_ratio, d.touch, d.dark, d.visible) = (w.screen, w.pixel_ratio, w.touch, w.dark, w.visible);
    d
}

/// The languages as locale(7) orders them: `LANGUAGE` (a list apart by `:`) when a locale is
/// set, else the first of `LC_ALL`, `LC_MESSAGES`, `LANG`.
pub fn languages(var: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let set = |k: &str| var(k).filter(|v| !v.trim().is_empty());
    let one = set("LC_ALL").or_else(|| set("LC_MESSAGES")).or_else(|| set("LANG"));
    let mut out: Vec<String> = Vec::new();
    if one.as_deref().and_then(bcp47).is_some() {
        if let Some(list) = set("LANGUAGE") {
            out.extend(list.split(':').filter_map(bcp47));
        }
    }
    out.extend(one.as_deref().and_then(bcp47));
    out.dedup();
    out.truncate(16);
    out
}

/// The zone's name from where `/etc/localtime` leads (`.../zoneinfo/Asia/Bangkok`).
pub fn zone_of_link(target: &str) -> Option<String> {
    let at = target.find("zoneinfo/")? + "zoneinfo/".len();
    let name = target[at..].trim_start_matches("posix/").trim_start_matches("right/");
    (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "/_-+".contains(c))).then(|| name.to_string())
}

/// The offset (seconds ahead of UTC) a TZif file (RFC 8536) gives at `now` (seconds since
/// 1970): the type of the last transition at or before it, or the first standard type before
/// them all. Version 1's 32-bit data is enough to the year 2038; the 64-bit block after it is
/// read when there is one.
pub fn tzif_offset(data: &[u8], now: i64) -> Option<i32> {
    fn be32(d: &[u8], at: usize) -> Option<u32> {
        d.get(at..at + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn header(d: &[u8]) -> Option<[usize; 6]> {
        if d.get(..4)? != b"TZif" {
            return None;
        }
        let mut c = [0usize; 6];
        for (i, v) in c.iter_mut().enumerate() {
            *v = be32(d, 20 + 4 * i)? as usize;
        }
        // isutcnt, isstdcnt, leapcnt, timecnt, typecnt, charcnt; none may be absurd.
        if c.iter().any(|n| *n > 100_000) || c[4] == 0 {
            return None;
        }
        Some(c)
    }
    let c = header(data)?;
    let (mut body, mut wide) = (&data[44..], false);
    let v1_len = c[3] * 4 + c[3] + c[4] * 6 + c[5] + c[2] * 8 + c[1] + c[0];
    if data.get(4).is_some_and(|v| *v >= b'2') {
        if let Some(second) = data.get(44 + v1_len..) {
            if header(second).is_some() {
                body = &second[44..];
                wide = true;
            }
        }
    }
    let c = if wide { header(&data[44 + v1_len..])? } else { c };
    let (timecnt, typecnt) = (c[3], c[4]);
    let tsize = if wide { 8 } else { 4 };
    let times = body.get(..timecnt * tsize)?;
    let idx = body.get(timecnt * tsize..timecnt * tsize + timecnt)?;
    let types = body.get(timecnt * (tsize + 1)..timecnt * (tsize + 1) + typecnt * 6)?;
    let time_at = |i: usize| -> i64 {
        if wide {
            i64::from_be_bytes(times[i * 8..i * 8 + 8].try_into().unwrap_or([0; 8]))
        } else {
            i32::from_be_bytes(times[i * 4..i * 4 + 4].try_into().unwrap_or([0; 4])) as i64
        }
    };
    // The last transition at or before now: halves, not a walk (a zone has hundreds).
    let (mut lo, mut hi) = (0usize, timecnt);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if time_at(mid) <= now {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let ty = if lo == 0 {
        // Before them all: the first type that is not summer time, else the first.
        (0..typecnt).find(|t| types[t * 6 + 4] == 0).unwrap_or(0)
    } else {
        idx[lo - 1] as usize
    };
    let t = types.get(ty * 6..ty * 6 + 6)?;
    Some(i32::from_be_bytes([t[0], t[1], t[2], t[3]]))
}

/// Which network a list of interfaces is on: each (name, up, wireless, wwan). The first that is
/// up and not the loopback, in the order given.
pub fn net_of(ifaces: &[(String, bool, bool, bool)]) -> Option<Net> {
    ifaces.iter().find(|(n, up, _, _)| *up && n != "lo").map(|(_, _, wifi, wwan)| match (wifi, wwan) {
        (true, _) => Net::Wifi,
        (_, true) => Net::Cellular,
        _ => Net::Wired,
    })
}

/// Whether `/proc/net/route`'s text has a default route (Destination 00000000, the route up).
pub fn has_default_route(route: &str) -> bool {
    route.lines().skip(1).any(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        f.len() > 3 && f[1] == "00000000" && u32::from_str_radix(f[3], 16).is_ok_and(|flags| flags & 1 != 0)
    })
}

/// `MemTotal` of `/proc/meminfo`'s text, in GB.
pub fn mem_total_gb(meminfo: &str) -> Option<f32> {
    let l = meminfo.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kb: f64 = l.split_whitespace().nth(1)?.parse().ok()?;
    (kb > 0.0).then(|| (kb / (1024.0 * 1024.0)) as f32)
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::fs;

    pub fn read(d: &mut Device) {
        zone(d);
        network(d);
        battery(d);
        d.memory_gb = fs::read_to_string("/proc/meminfo").ok().as_deref().and_then(mem_total_gb);
        storage(d);
    }

    fn zone(d: &mut Device) {
        d.zone = fs::read_link("/etc/localtime").ok().and_then(|p| zone_of_link(&p.to_string_lossy())).or_else(|| fs::read_to_string("/etc/timezone").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && s.len() < 64));
        // A file of a few KB; one larger is not a zone.
        if let Ok(data) = fs::read("/etc/localtime") {
            if data.len() < 1 << 20 {
                let now = d.time_ms.unwrap_or(0) / 1000;
                d.utc_offset_min = tzif_offset(&data, now).map(|s| s / 60);
            }
        } else if d.zone.is_none() {
            // No zone set at all: Linux keeps the time as UTC.
            d.utc_offset_min = Some(0);
            d.zone = Some("UTC".into());
        }
    }

    fn network(d: &mut Device) {
        let mut list = Vec::new();
        if let Ok(dir) = fs::read_dir("/sys/class/net") {
            for e in dir.flatten().take(256) {
                let name = e.file_name().to_string_lossy().to_string();
                let p = e.path();
                let up = fs::read_to_string(p.join("operstate")).map(|s| s.trim() == "up").unwrap_or(false);
                let wifi = p.join("wireless").exists() || p.join("phy80211").exists();
                let wwan = fs::read_to_string(p.join("uevent")).map(|s| s.lines().any(|l| l.trim() == "DEVTYPE=wwan")).unwrap_or(false);
                list.push((name, up, wifi, wwan));
            }
            list.sort();
            d.net = net_of(&list);
        }
        let v4 = fs::read_to_string("/proc/net/route").ok();
        let v6 = fs::read_to_string("/proc/net/ipv6_route").ok();
        d.online = match (v4, v6) {
            (None, None) => None,
            (v4, v6) => Some(v4.as_deref().is_some_and(has_default_route) || v6.is_some_and(|t| t.lines().any(|l| l.starts_with("00000000000000000000000000000000 00 ") && !l.contains(" lo")))),
        };
        if d.online == Some(false) {
            d.net = None;
        }
    }

    fn battery(d: &mut Device) {
        let Ok(dir) = fs::read_dir("/sys/class/power_supply") else { return };
        let mut seen = false;
        for e in dir.flatten().take(64) {
            let p = e.path();
            if fs::read_to_string(p.join("type")).map(|s| s.trim() == "Battery").unwrap_or(false) && fs::read_to_string(p.join("scope")).map(|s| s.trim() != "Device").unwrap_or(true) {
                seen = true;
                d.has_battery = Some(true);
                d.battery = fs::read_to_string(p.join("capacity")).ok().and_then(|s| s.trim().parse::<u8>().ok()).filter(|c| *c <= 100);
                d.charging = fs::read_to_string(p.join("status")).ok().map(|s| s.trim() == "Charging");
                break;
            }
        }
        if !seen {
            d.has_battery = Some(false);
        }
    }

    /// statvfs(3), as POSIX gives it on 64-bit Linux (glibc and musl alike: eleven words, then
    /// six ints); room to spare after it.
    #[repr(C)]
    #[derive(Default)]
    struct StatVfs {
        bsize: u64,
        frsize: u64,
        blocks: u64,
        bfree: u64,
        bavail: u64,
        files: u64,
        ffree: u64,
        favail: u64,
        fsid: u64,
        flag: u64,
        namemax: u64,
        spare: [i32; 16],
    }
    extern "C" {
        fn statvfs(path: *const std::ffi::c_char, buf: *mut StatVfs) -> i32;
    }

    fn storage(d: &mut Device) {
        if cfg!(not(target_pointer_width = "64")) {
            return;
        }
        let folder = crate::os::app::app_folder();
        let Ok(path) = std::ffi::CString::new(folder.to_string_lossy().as_bytes()) else { return };
        let mut s = StatVfs::default();
        if unsafe { statvfs(path.as_ptr(), &mut s) } != 0 || s.frsize == 0 {
            return;
        }
        let mb = |blocks: u64| blocks.saturating_mul(s.frsize) / (1024 * 1024);
        d.storage_free_mb = Some(mb(s.bavail));
        d.storage_used_mb = Some(mb(s.blocks.saturating_sub(s.bfree)));
    }
}

type Heard = Box<dyn FnMut(&Device, &[What])>;

thread_local! {
    static HEARD: RefCell<Vec<Heard>> = RefCell::new(Vec::new());
    static LAST: RefCell<Option<Device>> = const { RefCell::new(None) };
}

/// How often the machine is read again, for [`on_change`]: Linux tells a program of none of
/// these by itself, so it is looked at.
pub const EVERY_MS: u64 = 2000;

/// `f` called when the machine changes: the new reading and what changed. Read again by
/// [`check`] on a timer of the program's window ([`crate::os::form::timer`]), every [`EVERY_MS`].
pub fn on_change(f: impl FnMut(&Device, &[What]) + 'static) {
    HEARD.with(|h| h.borrow_mut().push(Box::new(f)));
    let first = LAST.with(|l| {
        let mut l = l.borrow_mut();
        let first = l.is_none();
        if first {
            *l = Some(now());
        }
        first
    });
    if first {
        crate::os::form::timer(EVERY_MS as u32, true, check);
    }
}

/// Every `on_change` let go of.
pub fn stop_watching() {
    HEARD.with(|h| h.borrow_mut().clear());
}

/// Read again when someone listens; they are told what changed, if anything did.
pub fn check() {
    if HEARD.with(|h| h.borrow().is_empty()) {
        return;
    }
    let new = now();
    let what = LAST.with(|l| l.borrow().as_ref().map(|old| changes(old, &new)).unwrap_or_default());
    LAST.with(|l| *l.borrow_mut() = Some(new.clone()));
    if what.is_empty() {
        return;
    }
    let mut list = HEARD.with(|h| std::mem::take(&mut *h.borrow_mut()));
    for f in list.iter_mut() {
        f(&new, &what);
    }
    HEARD.with(|h| {
        let mut h = h.borrow_mut();
        list.append(&mut h);
        *h = list;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_as_locale_7_orders_them() {
        let env = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|p| p.0 == k).map(|p| p.1.to_string());
        assert_eq!(languages(env(&[("LANG", "th_TH.UTF-8")])), vec!["th-TH"]);
        assert_eq!(languages(env(&[("LANG", "th_TH.UTF-8"), ("LANGUAGE", "th:en_US")])), vec!["th", "en-US", "th-TH"]);
        assert_eq!(languages(env(&[("LANG", "C"), ("LANGUAGE", "th")])), Vec::<String>::new(), "LANGUAGE counts only with a locale set");
        assert_eq!(languages(env(&[("LC_ALL", "en_GB.UTF-8"), ("LANG", "th_TH.UTF-8")])), vec!["en-GB"]);
    }

    #[test]
    fn the_zone_s_name_and_offset() {
        assert_eq!(zone_of_link("/usr/share/zoneinfo/Asia/Bangkok").as_deref(), Some("Asia/Bangkok"));
        assert_eq!(zone_of_link("../usr/share/zoneinfo/posix/Europe/London").as_deref(), Some("Europe/London"));
        assert_eq!(zone_of_link("/etc/foo"), None);
        // A TZif of version 1 made here: two types (+7 standard, +8 summer), a change to summer at
        // 1000 and back at 2000 - the offsets before, between and after.
        let mut f = b"TZif".to_vec();
        f.extend([0u8; 16]);
        for n in [0u32, 0, 0, 2, 2, 4] {
            f.extend(n.to_be_bytes());
        }
        f.extend(1000i32.to_be_bytes());
        f.extend(2000i32.to_be_bytes());
        f.extend([1u8, 0]);
        f.extend(25200i32.to_be_bytes());
        f.extend([0u8, 0]);
        f.extend(28800i32.to_be_bytes());
        f.extend([1u8, 0]);
        f.extend(b"+07\0");
        assert_eq!(tzif_offset(&f, 0), Some(25200), "before them all: standard time");
        assert_eq!(tzif_offset(&f, 1500), Some(28800));
        assert_eq!(tzif_offset(&f, 5000), Some(25200));
        assert_eq!(tzif_offset(&f[..30], 0), None, "cut short");
        assert_eq!(tzif_offset(b"not a zone at all, not at all.................", 0), None);
    }

    #[test]
    fn the_network_and_memory_as_linux_writes_them() {
        let l = |n: &str, up, w, ww| (n.to_string(), up, w, ww);
        assert_eq!(net_of(&[l("eth0", false, false, false), l("lo", true, false, false), l("wlan0", true, true, false)]), Some(Net::Wifi));
        assert_eq!(net_of(&[l("wwan0", true, false, true)]), Some(Net::Cellular));
        assert_eq!(net_of(&[l("lo", true, false, false)]), None);
        let route = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\nenp0s3\t00000000\t0202000A\t0003\t0\t0\t100\t00000000\nenp0s3\t0002000A\t00000000\t0001\t0\t0\t100\t00FFFFFF\n";
        assert!(has_default_route(route));
        assert!(!has_default_route("Iface\tDestination\tGateway \tFlags\nenp0s3\t0002000A\t00000000\t0001\n"));
        assert_eq!(mem_total_gb("MemTotal:        8388608 kB\nMemFree: 1 kB\n"), Some(8.0));
        assert_eq!(mem_total_gb("nothing"), None);
    }

    #[test]
    fn what_the_window_heard_is_in_the_reading() {
        assert_eq!(design_screen(Some((2880, 1800)), 2.0), Some((1440, 900)));
        assert_eq!((design_screen(None, 1.0), design_screen(Some((0, 5)), 1.0), design_screen(Some((5, 5)), 0.0)), (None, None, None));
        told(Window { screen: Some((1440, 900)), pixel_ratio: Some(2.0), touch: Some(false), dark: Some(true), visible: Some(true) });
        let a = now();
        assert_eq!((a.screen, a.touch, a.dark, a.visible), (Some((1440, 900)), Some(false), Some(true), Some(true)));
        told(Window { visible: Some(false), ..Window::default() });
        let b = now();
        assert!(changes(&a, &b).contains(&What::Visible));
        told(Window::default());
    }

    #[test]
    fn this_machine_reads_without_guessing() {
        let d = now();
        assert!(d.cores.unwrap() >= 1);
        assert_eq!(d.installed, Some(true));
        assert_eq!(rows(&d).len(), 19);
    }
}
