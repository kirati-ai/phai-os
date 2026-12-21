//! What a program may know of the machine it runs on: one set of values, the same names on
//! Windows (phai-ui), Phai OS (phai-ui-os) and a web page or PWA (phai-web), so a program's
//! code reads `phai_ui::device::now()` the same everywhere (the owner, 2026-12-10, phai-studio
//! docs/requests.md "ข้อมูลเครื่อง"). This file is the values themselves, how they read in Thai
//! and English, and what changed between two readings; each crate's `device.rs` reads them where
//! it runs and says when they change.
//!
//! - **Unknown is a value.** What a place cannot read (a battery on an iPhone, the network's kind
//!   on Windows' older versions) is `None`, shown as "ไม่ทราบ", never guessed; a program works
//!   when it is.
//! - **Nothing that names a person or a machine**: no machine number, account, name, address,
//!   place, camera, microphone or notification - those are asked of the person first and are not
//!   part of this set.

use crate::text::{t, tf};

/// The network a machine is on now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Net {
    Wired,
    Wifi,
    /// A phone's network (3G, 4G, 5G).
    Cellular,
    /// Something else (Bluetooth, a VPN alone...).
    Other,
}

/// One reading of the machine. Every value may be unknown (`None`, an empty list).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    /// Milliseconds since 1970-01-01 UTC, by the machine's clock.
    pub time_ms: Option<i64>,
    /// The time zone as the system names it: IANA's on a page and on Phai OS (Asia/Bangkok),
    /// Windows' own on Windows (SE Asia Standard Time).
    pub zone: Option<String>,
    /// Minutes ahead of UTC now (Thailand 420), summer time counted.
    pub utc_offset_min: Option<i32>,
    /// The languages the person set, the first most wanted, as BCP 47 tags (th-TH, en-US).
    pub languages: Vec<String>,
    /// The calendar of the person's locale: `buddhist` (พ.ศ.), `gregory` (ค.ศ.), or another's
    /// Unicode name.
    pub calendar: Option<String>,
    /// The digits of the person's locale: `thai` (๐๑๒), `latn` (012), or another's.
    pub digits: Option<String>,
    /// Whether the machine is on a network that reaches further than itself.
    pub online: Option<bool>,
    pub net: Option<Net>,
    /// Whether the machine has a battery at all (a desktop has none).
    pub has_battery: Option<bool>,
    /// Per cent, 0 to 100.
    pub battery: Option<u8>,
    pub charging: Option<bool>,
    /// The screen's size in design pixels (CSS pixels, points, dp), as it is turned now.
    pub screen: Option<(i32, i32)>,
    /// Device pixels per design pixel (2 on most phones).
    pub pixel_ratio: Option<f32>,
    pub touch: Option<bool>,
    pub dark: Option<bool>,
    /// The person asked for less moving on the screen.
    pub reduce_motion: Option<bool>,
    pub cores: Option<u32>,
    /// The memory, in GB, roughly (a page is told it only in steps, 8 at most).
    pub memory_gb: Option<f32>,
    /// Storage this program uses (a page: its own; Windows and Phai OS: the drive its folder is
    /// on), in MB.
    pub storage_used_mb: Option<u64>,
    /// Storage it may still use, in MB.
    pub storage_free_mb: Option<u64>,
    /// Whether the program is being looked at: its window or tab shown, not behind another tab,
    /// not minimized.
    pub visible: Option<bool>,
    /// Whether it runs as an installed app (a PWA from the home screen; a program on Windows and
    /// Phai OS always is).
    pub installed: Option<bool>,
    /// Whether it can be installed now by `device::install()` (a web app the browser lets be
    /// installed, or on an iPhone or iPad by the Share button's way); never for a program on
    /// Windows or Phai OS, which is installed already.
    pub installable: Option<bool>,
}

/// What changed between two readings: what a program's `on_change` is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Zone,
    Languages,
    Locale,
    /// Online or offline.
    Online,
    Net,
    Battery,
    Screen,
    Theme,
    Motion,
    Storage,
    Visible,
    Installed,
}

/// What differs from `old` to `new`, in [`What`]'s order; the clock alone is no change (it
/// always moves), nor are the cores and memory (they do not, while a program runs).
pub fn changes(old: &Device, new: &Device) -> Vec<What> {
    let mut out = Vec::new();
    let mut put = |w: What, changed: bool| {
        if changed {
            out.push(w);
        }
    };
    put(What::Zone, old.zone != new.zone || old.utc_offset_min != new.utc_offset_min);
    put(What::Languages, old.languages != new.languages);
    put(What::Locale, old.calendar != new.calendar || old.digits != new.digits);
    put(What::Online, old.online != new.online);
    put(What::Net, old.net != new.net);
    put(What::Battery, old.has_battery != new.has_battery || old.battery != new.battery || old.charging != new.charging);
    put(What::Screen, old.screen != new.screen || old.pixel_ratio != new.pixel_ratio || old.touch != new.touch);
    put(What::Theme, old.dark != new.dark);
    put(What::Motion, old.reduce_motion != new.reduce_motion);
    // Storage moves by a little all the time: a change of 1 MB or more.
    let moved = |a: Option<u64>, b: Option<u64>| match (a, b) {
        (Some(a), Some(b)) => a.abs_diff(b) >= 1,
        (a, b) => a.is_some() != b.is_some(),
    };
    put(What::Storage, moved(old.storage_used_mb, new.storage_used_mb) || moved(old.storage_free_mb, new.storage_free_mb));
    put(What::Visible, old.visible != new.visible);
    put(What::Installed, old.installed != new.installed || old.installable != new.installable);
    out
}

impl What {
    /// Its name for a log or a program's `match` on words: `online`, `battery`...
    pub fn name(self) -> &'static str {
        match self {
            What::Zone => "zone",
            What::Languages => "languages",
            What::Locale => "locale",
            What::Online => "online",
            What::Net => "net",
            What::Battery => "battery",
            What::Screen => "screen",
            What::Theme => "theme",
            What::Motion => "motion",
            What::Storage => "storage",
            What::Visible => "visible",
            What::Installed => "installed",
        }
    }
}

/// "Unknown" in the words of the day: ไม่ทราบ.
pub fn unknown() -> String {
    t("Unknown").to_string()
}

fn yes_no(v: Option<bool>, yes: &'static str, no: &'static str) -> String {
    match v {
        Some(true) => t(yes).to_string(),
        Some(false) => t(no).to_string(),
        None => unknown(),
    }
}

/// A date and time from milliseconds since 1970 UTC and minutes ahead of UTC: (year, month,
/// day, hour, minute, second) - the proleptic Gregorian calendar, no table, any year.
pub fn civil(ms: i64, offset_min: i32) -> (i64, u32, u32, u32, u32, u32) {
    let secs = ms.div_euclid(1000) + offset_min as i64 * 60;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant's days-to-civil (public domain, chrono-Compatible Low-Level Date Algorithms).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, (rem / 3600) as u32, (rem % 3600 / 60) as u32, (rem % 60) as u32)
}

fn offset_words(min: i32) -> String {
    let sign = if min < 0 { '-' } else { '+' };
    let a = min.unsigned_abs();
    format!("UTC{sign}{}:{:02}", a / 60, a % 60)
}

/// Each value as people read it: (its name, its label in the words of the day, its value -
/// "ไม่ทราบ" when unknown). The names are those of [`Device`]'s fields, so a program or a test
/// finds one by name.
pub fn rows(d: &Device) -> Vec<(&'static str, String, String)> {
    let gb = |v: Option<u64>| v.map(|mb| if mb >= 1024 { format!("{:.1} GB", mb as f64 / 1024.0) } else { format!("{mb} MB") }).unwrap_or_else(unknown);
    let time = match (d.time_ms, d.utc_offset_min) {
        (Some(ms), off) => {
            let (y, mo, da, h, mi, s) = civil(ms, off.unwrap_or(0));
            let when = format!("{y:04}-{mo:02}-{da:02} {h:02}:{mi:02}:{s:02}");
            match off {
                Some(_) => when,
                None => format!("{when} UTC"),
            }
        }
        (None, _) => unknown(),
    };
    let zone = match (&d.zone, d.utc_offset_min) {
        (Some(z), Some(o)) => format!("{z} ({})", offset_words(o)),
        (Some(z), None) => z.clone(),
        (None, Some(o)) => offset_words(o),
        (None, None) => unknown(),
    };
    let net = match (d.online, d.net) {
        (Some(false), _) => t("None").to_string(),
        (_, Some(Net::Wired)) => t("Wired").to_string(),
        (_, Some(Net::Wifi)) => "Wi-Fi".to_string(),
        (_, Some(Net::Cellular)) => t("Mobile network").to_string(),
        (_, Some(Net::Other)) => t("Other").to_string(),
        _ => unknown(),
    };
    let battery = match (d.has_battery, d.battery, d.charging) {
        (Some(false), _, _) => t("No battery").to_string(),
        (_, Some(p), Some(true)) => tf("{0}%, charging", &[&p]),
        (_, Some(p), Some(false)) => tf("{0}%, not charging", &[&p]),
        (_, Some(p), None) => format!("{p}%"),
        _ => unknown(),
    };
    let screen = match (d.screen, d.pixel_ratio) {
        (Some((w, h)), r) => {
            let turn = if w > h { t("landscape") } else { t("portrait") };
            match r {
                Some(r) => format!("{w} × {h} ({turn}) ×{}", (r * 100.0).round() / 100.0),
                None => format!("{w} × {h} ({turn})"),
            }
        }
        (None, _) => unknown(),
    };
    let calendar = match d.calendar.as_deref() {
        Some("buddhist") => t("Buddhist Era (B.E.)").to_string(),
        Some("gregory") | Some("gregorian") => t("Christian Era (A.D.)").to_string(),
        Some(c) => c.to_string(),
        None => unknown(),
    };
    let digits = match d.digits.as_deref() {
        Some("thai") => t("Thai digits ๐๑๒").to_string(),
        Some("latn") => t("Arabic digits 012").to_string(),
        Some(c) => c.to_string(),
        None => unknown(),
    };
    vec![
        ("time_ms", t("Date and time").to_string(), time),
        ("zone", t("Time zone").to_string(), zone),
        ("languages", t("Languages").to_string(), if d.languages.is_empty() { unknown() } else { d.languages.join(", ") }),
        ("calendar", t("Calendar").to_string(), calendar),
        ("digits", t("Digits").to_string(), digits),
        ("online", t("Online").to_string(), yes_no(d.online, "Yes", "No")),
        ("net", t("Network").to_string(), net),
        ("battery", t("Battery").to_string(), battery),
        ("screen", t("Screen").to_string(), screen),
        ("touch", t("Touch").to_string(), yes_no(d.touch, "Yes", "No")),
        ("dark", t("Theme").to_string(), yes_no(d.dark, "Dark", "Light")),
        ("reduce_motion", t("Reduce motion").to_string(), yes_no(d.reduce_motion, "Yes", "No")),
        ("cores", t("CPU cores").to_string(), d.cores.map(|c| c.to_string()).unwrap_or_else(unknown)),
        ("memory_gb", t("Memory (roughly)").to_string(), d.memory_gb.map(|g| format!("{} GB", (g * 10.0).round() / 10.0)).unwrap_or_else(unknown)),
        ("storage_used_mb", t("Storage used").to_string(), gb(d.storage_used_mb)),
        ("storage_free_mb", t("Storage free").to_string(), gb(d.storage_free_mb)),
        ("visible", t("Being looked at").to_string(), yes_no(d.visible, "Yes", "No")),
        ("installed", t("Installed as an app").to_string(), yes_no(d.installed, "Yes", "No")),
        ("installable", t("Can be installed now").to_string(), yes_no(d.installable, "Yes", "No")),
    ]
}

/// BCP 47's way of writing a locale: `th_TH.UTF-8@x` and `th-TH` both `th-TH`; `C` and `POSIX`
/// (no language set) none.
pub fn bcp47(locale: &str) -> Option<String> {
    let base = locale.split(['.', '@']).next().unwrap_or("").trim();
    if base.is_empty() || base == "C" || base == "POSIX" || !base.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return None;
    }
    Some(base.replace('_', "-"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_is_shown_never_guessed() {
        // The language is the process's; tests run side by side, so it is not switched here.
        let r = rows(&Device::default());
        assert_eq!(r.len(), 19);
        assert!(r.iter().all(|(_, _, v)| *v == unknown()), "{r:?}");
        assert!(crate::text::LIBRARY.contains(&("Unknown", "ไม่ทราบ")));
    }

    #[test]
    fn values_read_as_people_read_them() {
        let d = Device {
            time_ms: Some(1_765_324_800_000), // 2025-12-10 00:00 UTC
            zone: Some("Asia/Bangkok".into()),
            utc_offset_min: Some(420),
            languages: vec!["th-TH".into(), "en-US".into()],
            online: Some(true),
            net: Some(Net::Wifi),
            has_battery: Some(true),
            battery: Some(80),
            charging: Some(true),
            screen: Some((844, 390)),
            pixel_ratio: Some(3.0),
            storage_free_mb: Some(2048),
            ..Default::default()
        };
        let r = rows(&d);
        let v = |n: &str| r.iter().find(|x| x.0 == n).unwrap().2.clone();
        assert_eq!(v("time_ms"), "2025-12-10 07:00:00");
        assert_eq!(v("zone"), "Asia/Bangkok (UTC+7:00)");
        assert_eq!(v("languages"), "th-TH, en-US");
        assert_eq!(v("net"), "Wi-Fi");
        assert_eq!(v("battery"), "80%, charging");
        assert_eq!(v("screen"), "844 × 390 (landscape) ×3");
        assert_eq!(v("storage_free_mb"), "2.0 GB");
        let off = Device { online: Some(false), net: Some(Net::Wifi), has_battery: Some(false), ..Default::default() };
        let r = rows(&off);
        assert_eq!(r.iter().find(|x| x.0 == "net").unwrap().2, "None", "offline: no network, whatever it was");
        assert_eq!(r.iter().find(|x| x.0 == "battery").unwrap().2, "No battery");
    }

    #[test]
    fn the_calendar_is_right_far_from_today() {
        assert_eq!(civil(0, 0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(civil(-1, 0), (1969, 12, 31, 23, 59, 59));
        assert_eq!(civil(951_782_400_000, 0), (2000, 2, 29, 0, 0, 0), "a leap day of a 400th year");
        assert_eq!(civil(4_107_542_400_000, 0), (2100, 3, 1, 0, 0, 0), "2100 is not a leap year");
        assert_eq!(civil(0, -330), (1969, 12, 31, 18, 30, 0));
        assert_eq!(offset_words(-330), "UTC-5:30");
    }

    #[test]
    fn changes_are_what_moved_not_the_clock() {
        let a = Device { time_ms: Some(1), online: Some(true), storage_used_mb: Some(100), ..Default::default() };
        let mut b = a.clone();
        b.time_ms = Some(2);
        assert!(changes(&a, &b).is_empty(), "the clock alone is no change");
        b.online = Some(false);
        b.dark = Some(true);
        b.storage_used_mb = Some(101);
        assert_eq!(changes(&a, &b), vec![What::Online, What::Theme, What::Storage]);
        b.storage_used_mb = None;
        assert!(changes(&a, &b).contains(&What::Storage), "known to unknown is a change");
        assert_eq!(What::Online.name(), "online");
    }

    #[test]
    fn locales_in_bcp47() {
        assert_eq!(bcp47("th_TH.UTF-8").as_deref(), Some("th-TH"));
        assert_eq!(bcp47("en_US.UTF-8@euro").as_deref(), Some("en-US"));
        assert_eq!(bcp47("C"), None);
        assert_eq!(bcp47(""), None);
        assert_eq!(bcp47("x;rm -rf"), None);
    }
}
