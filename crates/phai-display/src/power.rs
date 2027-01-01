//! พลังงานและแบตเตอรี่ (Power & battery), as Windows has them (the owner, 2026-12-11: "เขียนโปรแกรม
//! ยากๆ สวยๆ มี option เยอะๆ ตามแบบฉบับของ windows", "ไม่ใช่ simple ถ้าจะแก้ มันจะแก้ยาก"): the
//! machine's power settings, each for plugged in (AC) and on battery (DC) as Windows' power plans
//! keep them, what the machine can do ([`Caps`]: a lid, a battery, sleep, hibernate, the CPUs'
//! modes), the battery read whole ([`Supply`]: percent, time left, health), and [`Engine`], which
//! decides from the time idle, the lid, the power button and the battery what phai-display does
//! ([`Do`]). Everything here is plain data and decisions, tested on any computer; main.rs reads the
//! machine's files and carries the decisions out.
//!
//! The settings are the machine's (`/etc/phai/power.conf`), as Windows' power options are.

use std::collections::BTreeMap;

/// Where the power comes from now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Plugged,
    Battery,
}

/// What closing the lid, pressing the power button or a battery nearly empty does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Nothing,
    Sleep,
    Hibernate,
    Shutdown,
    /// The power menu, asking (พักเครื่อง, เริ่มใหม่, ปิดเครื่อง).
    Ask,
    /// The screen off, the machine left on.
    ScreenOff,
}

impl Act {
    pub const ALL: [Act; 6] = [Act::Nothing, Act::Sleep, Act::Hibernate, Act::Shutdown, Act::Ask, Act::ScreenOff];

    pub fn key(self) -> &'static str {
        match self {
            Act::Nothing => "nothing",
            Act::Sleep => "sleep",
            Act::Hibernate => "hibernate",
            Act::Shutdown => "shutdown",
            Act::Ask => "ask",
            Act::ScreenOff => "screen-off",
        }
    }

    pub fn from_key(k: &str) -> Option<Act> {
        Act::ALL.into_iter().find(|a| a.key() == k.trim())
    }

    /// The words people read.
    pub fn words(self, en: bool) -> &'static str {
        match (self, en) {
            (Act::Nothing, false) => "ไม่ต้องทำอะไร",
            (Act::Nothing, true) => "Do nothing",
            (Act::Sleep, false) => "พักเครื่อง",
            (Act::Sleep, true) => "Sleep",
            (Act::Hibernate, false) => "ไฮเบอร์เนต",
            (Act::Hibernate, true) => "Hibernate",
            (Act::Shutdown, false) => "ปิดเครื่อง",
            (Act::Shutdown, true) => "Shut down",
            (Act::Ask, false) => "ถามก่อน",
            (Act::Ask, true) => "Ask me",
            (Act::ScreenOff, false) => "ปิดจอ",
            (Act::ScreenOff, true) => "Turn off the screen",
        }
    }
}

/// How hard the machine works (Windows' power mode).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Efficiency,
    Balanced,
    Performance,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Efficiency, Mode::Balanced, Mode::Performance];

    pub fn key(self) -> &'static str {
        match self {
            Mode::Efficiency => "efficiency",
            Mode::Balanced => "balanced",
            Mode::Performance => "performance",
        }
    }

    pub fn from_key(k: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.key() == k.trim())
    }

    pub fn words(self, en: bool) -> &'static str {
        match (self, en) {
            (Mode::Efficiency, false) => "ประหยัดพลังงาน",
            (Mode::Efficiency, true) => "Best power efficiency",
            (Mode::Balanced, false) => "สมดุล",
            (Mode::Balanced, true) => "Balanced",
            (Mode::Performance, false) => "ประสิทธิภาพสูงสุด",
            (Mode::Performance, true) => "Best performance",
        }
    }
}

/// The minutes offered for the screen and for sleep, as Windows offers them (0: never).
pub const MINUTES: [u32; 16] = [0, 1, 2, 3, 5, 10, 15, 20, 25, 30, 45, 60, 120, 180, 240, 300];
/// Battery saver on by itself at this percent (0: never; 100: always on battery).
pub const SAVER_AT: [u8; 7] = [0, 10, 20, 30, 40, 50, 100];
/// The low battery warning at this percent.
pub const LOW_AT: [u8; 6] = [5, 10, 15, 20, 25, 30];
/// The critical level, where the critical action is taken.
pub const CRITICAL_AT: [u8; 8] = [3, 4, 5, 6, 7, 8, 9, 10];

/// The minutes the screen locks after: the person's choice (0 never), no later than the office's
/// policy when it has one (`most`; the person may choose sooner, never later or never).
pub fn lock_minutes(person: u32, most: Option<u32>) -> u32 {
    match most {
        Some(m) if m > 0 && (person == 0 || person > m) => m,
        _ => person,
    }
}

/// The minutes offered for locking: every one of [`MINUTES`], or under an office's policy only those
/// up to its most (and the most itself, though it is not one of them), with no "never".
pub fn lock_offered(most: Option<u32>) -> Vec<u32> {
    match most {
        Some(m) if m > 0 => {
            let mut v: Vec<u32> = MINUTES.iter().copied().filter(|&n| n > 0 && n < m).collect();
            v.push(m);
            v
        }
        _ => MINUTES.to_vec(),
    }
}

/// Minutes in words: "ไม่ปิด" / "5 นาที" / "2 ชั่วโมง".
pub fn minutes_words(m: u32, never: &'static str, en: bool) -> String {
    match (m, en) {
        (0, _) => never.to_string(),
        (m, false) if m < 60 => format!("{m} นาที"),
        (m, true) if m < 60 => format!("{m} min"),
        (m, false) => format!("{} ชั่วโมง", m / 60),
        (m, true) if m == 60 => "1 hour".to_string(),
        (m, true) => format!("{} hours", m / 60),
    }
}

/// One source's settings (plugged in, or on battery).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Each {
    /// The screen off after this many minutes without input (0: never).
    pub screen_off: u32,
    /// Sleep after this many minutes without input (0: never).
    pub sleep: u32,
    pub lid: Act,
    pub button: Act,
    pub mode: Mode,
}

/// The machine's power settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub ac: Each,
    pub dc: Each,
    /// The screen locked after this many minutes without input (0: never): the lock screen, the
    /// person's wallpaper with the clock (the owner, 2026-12-15: "wallper จะแสดง หลังจาก ตั้งเวลาไว้
    /// เพื่อ lock screen"). One for both sources, as Windows' is: locking is for safety, not power
    /// (the owner: "มันต้องมีแยก ไฟบ้าน กับ แบตเตอร์รี่ ด้วยไหม" - agreed, one).
    pub lock: u32,
    /// Battery saver on by itself at this percent (0 never, 100 always on battery).
    pub saver_at: u8,
    /// The screen dimmer while battery saver is on.
    pub saver_dim: bool,
    /// A warning when the battery is down to this percent.
    pub low_at: u8,
    pub low_note: bool,
    /// At this percent, `critical` is done (Windows' critical battery action).
    pub critical_at: u8,
    pub critical: Act,
    /// After sleep the screen is locked: the password asked (Windows' "require sign-in on wake").
    pub wake_lock: bool,
    /// The screen dims 15 seconds before it turns off.
    pub dim_first: bool,
    /// A window filling the screen (a film, a presentation) keeps the screen on and the machine awake.
    pub keep_full: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings::for_edition(false)
    }
}

impl Settings {
    /// Windows' defaults, made a little kinder to batteries; the Server never sleeps by itself and
    /// its power button shuts it down (as Windows Server's does).
    pub fn for_edition(server: bool) -> Settings {
        // the screen locks after 10 minutes on both editions, one setting (the owner, 2026-12-21: "ปล่อยเครื่องไว้
        // 10 นาที จอล็อกเอง มันต้องกำหนดเวลาได้ เหมือนๆ กับ desktop", "ต้องเป็นชุดเดียวกัน"). What differs, and why: a
        // server serves others, so it never sleeps by itself and its power button shuts it down cleanly
        let ac = Each { screen_off: 15, sleep: if server { 0 } else { 30 }, lid: Act::Sleep, button: if server { Act::Shutdown } else { Act::Sleep }, mode: Mode::Balanced };
        let dc = Each { screen_off: 5, sleep: if server { 0 } else { 15 }, lid: Act::Sleep, button: ac.button, mode: Mode::Balanced };
        Settings { ac, dc, lock: 10, saver_at: 20, saver_dim: true, low_at: 10, low_note: true, critical_at: 5, critical: Act::Hibernate, wake_lock: true, dim_first: true, keep_full: true }
    }

    pub fn each(&self, s: Source) -> &Each {
        match s {
            Source::Plugged => &self.ac,
            Source::Battery => &self.dc,
        }
    }

    pub fn each_mut(&mut self, s: Source) -> &mut Each {
        match s {
            Source::Plugged => &mut self.ac,
            Source::Battery => &mut self.dc,
        }
    }

    /// From the file's text (`key = value` a line, `#` notes): a key missing or a value not
    /// understood keeps its default, so an old or damaged file still gives a working machine.
    pub fn parse(text: &str, server: bool) -> Settings {
        let mut s = Settings::for_edition(server);
        let kv: BTreeMap<&str, &str> = text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim())).filter(|(k, _)| !k.starts_with('#')).collect();
        let num = |k: &str, allowed: &[u32]| kv.get(k).and_then(|v| v.parse::<u32>().ok()).filter(|n| allowed.contains(n));
        let pct = |k: &str, allowed: &[u8]| kv.get(k).and_then(|v| v.trim_end_matches('%').parse::<u8>().ok()).filter(|n| allowed.contains(n));
        let flag = |k: &str| kv.get(k).and_then(|v| match *v {
            "yes" | "true" | "1" | "on" => Some(true),
            "no" | "false" | "0" | "off" => Some(false),
            _ => None,
        });
        for (src, e) in [("ac", &mut s.ac), ("dc", &mut s.dc)] {
            if let Some(n) = num(&format!("{src}.screen-off"), &MINUTES) {
                e.screen_off = n;
            }
            if let Some(n) = num(&format!("{src}.sleep"), &MINUTES) {
                e.sleep = n;
            }
            if let Some(a) = kv.get(format!("{src}.lid").as_str()).and_then(|v| Act::from_key(v)).filter(|a| LID_ACTS.contains(a)) {
                e.lid = a;
            }
            if let Some(a) = kv.get(format!("{src}.button").as_str()).and_then(|v| Act::from_key(v)) {
                e.button = a;
            }
            if let Some(m) = kv.get(format!("{src}.mode").as_str()).and_then(|v| Mode::from_key(v)) {
                e.mode = m;
            }
        }
        // one lock; a file written on 2026-12-15 with one for each source gives its plugged-in one
        if let Some(n) = num("lock", &MINUTES).or_else(|| num("ac.lock", &MINUTES)) {
            s.lock = n;
        }
        if let Some(n) = pct("saver.at", &SAVER_AT) {
            s.saver_at = n;
        }
        if let Some(n) = pct("low.at", &LOW_AT) {
            s.low_at = n;
        }
        if let Some(n) = pct("critical.at", &CRITICAL_AT) {
            s.critical_at = n;
        }
        if let Some(a) = kv.get("critical.do").and_then(|v| Act::from_key(v)).filter(|a| CRITICAL_ACTS.contains(a)) {
            s.critical = a;
        }
        for (k, f) in [("saver.dim", &mut s.saver_dim), ("low.note", &mut s.low_note), ("wake.lock", &mut s.wake_lock), ("dim.first", &mut s.dim_first), ("keep.fullscreen", &mut s.keep_full)] {
            if let Some(v) = flag(k) {
                *f = v;
            }
        }
        // the critical level is always under the warning's, or the warning would never be seen
        if s.critical_at >= s.low_at {
            s.critical_at = CRITICAL_AT.iter().copied().filter(|&c| c < s.low_at).max().unwrap_or(CRITICAL_AT[0]);
        }
        s
    }

    /// The file's text: every key, with a note on top.
    pub fn to_text(&self) -> String {
        let yes = |b: bool| if b { "yes" } else { "no" };
        let mut t = String::from("# Phai OS power settings (แผงควบคุม > พลังงานและแบตเตอรี่); ac = plugged in, dc = on battery.\n# Minutes 0 = never.\n");
        for (src, e) in [("ac", &self.ac), ("dc", &self.dc)] {
            t += &format!("{src}.screen-off = {}\n{src}.sleep = {}\n{src}.lid = {}\n{src}.button = {}\n{src}.mode = {}\n", e.screen_off, e.sleep, e.lid.key(), e.button.key(), e.mode.key());
        }
        t += &format!("lock = {}\n", self.lock);
        t += &format!(
            "saver.at = {}\nsaver.dim = {}\nlow.at = {}\nlow.note = {}\ncritical.at = {}\ncritical.do = {}\nwake.lock = {}\ndim.first = {}\nkeep.fullscreen = {}\n",
            self.saver_at,
            yes(self.saver_dim),
            self.low_at,
            yes(self.low_note),
            self.critical_at,
            self.critical.key(),
            yes(self.wake_lock),
            yes(self.dim_first),
            yes(self.keep_full)
        );
        t
    }
}

/// What closing the lid may do.
pub const LID_ACTS: [Act; 5] = [Act::Nothing, Act::Sleep, Act::Hibernate, Act::Shutdown, Act::ScreenOff];
/// What the power button may do.
pub const BUTTON_ACTS: [Act; 6] = [Act::Sleep, Act::Hibernate, Act::Shutdown, Act::Ask, Act::ScreenOff, Act::Nothing];
/// What a battery nearly empty may do.
pub const CRITICAL_ACTS: [Act; 4] = [Act::Nothing, Act::Sleep, Act::Hibernate, Act::Shutdown];

/// How the CPUs' mode is set on this machine, the best first: the firmware's profile
/// (`/sys/firmware/acpi/platform_profile`), the CPUs' energy preference (`energy_performance_preference`,
/// intel_pstate and amd-pstate), or the cpufreq governor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModeHow {
    /// The firmware profile's choices (`platform_profile_choices`).
    pub profiles: Vec<String>,
    /// The energy preferences offered (`energy_performance_available_preferences`).
    pub prefs: Vec<String>,
    /// The governors offered (`scaling_available_governors`).
    pub governors: Vec<String>,
}

impl ModeHow {
    pub fn any(&self) -> bool {
        !self.profiles.is_empty() || !self.prefs.is_empty() || !self.governors.is_empty()
    }

    /// What to write for `m`: (which file kind, the value). Several when the machine has several
    /// (the firmware's profile and the CPUs' preference together); the governor only when there
    /// is no preference (with intel_pstate the governor is not the mode).
    pub fn writes(&self, m: Mode) -> Vec<(ModeFile, String)> {
        let pick = |have: &[String], wanted: &[&str]| wanted.iter().find(|w| have.iter().any(|h| h == *w)).map(|w| w.to_string());
        let mut out = vec![];
        let profile = match m {
            Mode::Efficiency => pick(&self.profiles, &["low-power", "quiet", "cool", "balanced"]),
            Mode::Balanced => pick(&self.profiles, &["balanced"]),
            Mode::Performance => pick(&self.profiles, &["performance", "balanced-performance", "balanced"]),
        };
        if let Some(p) = profile {
            out.push((ModeFile::Profile, p));
        }
        let pref = match m {
            Mode::Efficiency => pick(&self.prefs, &["power", "balance_power"]),
            Mode::Balanced => pick(&self.prefs, &["balance_performance", "default", "balance_power"]),
            Mode::Performance => pick(&self.prefs, &["performance", "balance_performance"]),
        };
        if let Some(p) = pref {
            out.push((ModeFile::Pref, p));
        } else {
            let gov = match m {
                Mode::Efficiency => pick(&self.governors, &["powersave", "conservative", "schedutil"]),
                Mode::Balanced => pick(&self.governors, &["schedutil", "ondemand", "conservative", "powersave"]),
                Mode::Performance => pick(&self.governors, &["performance", "schedutil", "ondemand"]),
            };
            if let Some(g) = gov {
                out.push((ModeFile::Governor, g));
            }
        }
        out
    }
}

/// Which file a mode is written to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeFile {
    Profile,
    Pref,
    Governor,
}

/// What this machine can do.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Caps {
    pub lid: bool,
    pub battery: bool,
    /// Sleep to RAM (`mem`) or, failing that, the kernel's light sleep (`freeze`).
    pub sleep: Option<&'static str>,
    /// Hibernate: `disk` offered, a resume device set (without one the machine would start fresh
    /// and lose what was open: so not offered), and that device's swap turned on (the kernel
    /// writes the image only there; another swap, a zram one or a second disk's, is not it).
    pub hibernate: bool,
    pub modes: ModeHow,
    pub backlight: bool,
    pub server: bool,
}

impl Caps {
    /// From `/sys/power/state`, `/proc/swaps` and `/sys/power/resume` (`MAJ:MIN`); `dev_of` gives a
    /// swap's `MAJ:MIN` from its name and type in /proc/swaps (a partition's own number; a swap
    /// file's, the file system's device, as `resume=` names it with `resume_offset=`).
    pub fn sleep_from(state: &str, swaps: &str, resume: &str, dev_of: impl Fn(&str, &str) -> Option<String>) -> (Option<&'static str>, bool) {
        let has = |w: &str| state.split_whitespace().any(|s| s == w);
        let sleep = if has("mem") {
            Some("mem")
        } else if has("freeze") {
            Some("freeze")
        } else {
            None
        };
        let resume = resume.trim();
        let set = !resume.is_empty() && resume != "0:0";
        let on = set
            && swaps.lines().skip(1).any(|l| {
                let mut f = l.split_whitespace();
                match (f.next(), f.next()) {
                    (Some(name), Some(kind)) => dev_of(&name.replace("\\040", " "), kind).is_some_and(|d| d.trim() == resume),
                    _ => false,
                }
            });
        (sleep, has("disk") && on)
    }

    /// The acts offered for `list` on this machine: hibernate only where it can, sleep only where it can.
    pub fn offered(&self, list: &[Act]) -> Vec<Act> {
        list.iter().copied().filter(|a| match a {
            Act::Hibernate => self.hibernate,
            Act::Sleep => self.sleep.is_some(),
            _ => true,
        }).collect()
    }

    /// `a` as this machine can do it: hibernate falls back to sleep, sleep to the screen off.
    pub fn can(&self, a: Act) -> Act {
        match a {
            Act::Hibernate if !self.hibernate => self.can(Act::Sleep),
            Act::Sleep if self.sleep.is_none() => Act::ScreenOff,
            a => a,
        }
    }
}

/// One battery's files (Documentation/ABI/testing/sysfs-class-power): energy in µWh or charge in
/// µAh (with the voltage), whichever the battery gives.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cell {
    pub status: String,
    pub capacity: Option<u8>,
    pub now: Option<f64>,
    pub full: Option<f64>,
    pub design: Option<f64>,
    /// The rate (µW, or µA for charge), always positive here.
    pub rate: Option<f64>,
}

/// The machine's power: its batteries and whether a charger is plugged in.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Supply {
    pub cells: Vec<Cell>,
    /// A `Mains` (or USB-PD) supply online; None when the machine shows none.
    pub mains: Option<bool>,
    /// The charger in it gives power, but how many watts it can give cannot be read (the kernel's `health` of it: Unknown):
    /// a Dell then keeps its processor very slow.
    pub unread: bool,
}

/// The battery as people read it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub percent: u8,
    pub plugged: bool,
    pub charging: bool,
    /// Minutes to empty (on battery) or to full (charging), when the batteries say their rate.
    pub minutes: Option<u32>,
    /// The batteries' capacity now against new, in percent.
    pub health: Option<u8>,
    /// The charger's watts cannot be read: the machine goes very slowly ([`Supply::unread`]).
    pub unread: bool,
}

impl Supply {
    /// One supply from its files' text (`type`, `scope`, `status`, `capacity`, `energy_now` or
    /// `charge_now`...), added to this machine's.
    pub fn add(&mut self, files: &BTreeMap<String, String>) {
        let get = |k: &str| files.get(k).map(|s| s.trim()).unwrap_or("");
        let f = |k: &str| get(k).parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0);
        // a rate may be negative while discharging (some machines): its size is what counts
        let rate = |k: &str| get(k).parse::<f64>().ok().filter(|v| v.is_finite()).map(f64::abs);
        match get("type") {
            "Mains" | "USB" => {
                let on = get("online") == "1";
                self.mains = Some(self.mains.unwrap_or(false) || on);
                self.unread |= on && get("type") == "Mains" && get("health") == "Unknown";
            }
            "Battery" if get("scope") != "Device" => {
                let (now, full, design, rate) = if f("energy_full").is_some() {
                    (f("energy_now"), f("energy_full"), f("energy_full_design"), rate("power_now"))
                } else {
                    (f("charge_now"), f("charge_full"), f("charge_full_design"), rate("current_now"))
                };
                self.cells.push(Cell { status: get("status").to_string(), capacity: get("capacity").parse::<u8>().ok().map(|c| c.min(100)), now, full, design, rate });
            }
            _ => {}
        }
    }

    /// The batteries together; None with no battery (a desktop computer).
    pub fn reading(&self) -> Option<Reading> {
        if self.cells.is_empty() {
            return None;
        }
        let sum = |g: fn(&Cell) -> Option<f64>| -> Option<f64> { self.cells.iter().map(g).sum::<Option<f64>>() };
        let (now, full) = (sum(|c| c.now), sum(|c| c.full));
        let percent = match (now, full) {
            (Some(n), Some(f)) if f > 0.0 => ((n / f) * 100.0).round().clamp(0.0, 100.0) as u8,
            _ => {
                let caps: Vec<u8> = self.cells.iter().filter_map(|c| c.capacity).collect();
                if caps.is_empty() {
                    return None;
                }
                (caps.iter().map(|&c| c as u32).sum::<u32>() / caps.len() as u32) as u8
            }
        };
        let charging = self.cells.iter().any(|c| c.status == "Charging");
        let discharging = self.cells.iter().any(|c| c.status == "Discharging");
        // plugged: the charger says so, else the batteries do (Full / Not charging / Charging)
        let plugged = self.mains.unwrap_or(!discharging && self.cells.iter().any(|c| matches!(c.status.as_str(), "Charging" | "Full" | "Not charging")));
        let rate = sum(|c| c.rate).filter(|r| *r > 0.0);
        let minutes = match (now, full, rate) {
            (Some(n), Some(f), Some(r)) if charging => Some(((f - n).max(0.0) / r * 60.0).round()),
            (Some(n), _, Some(r)) if discharging && !plugged => Some((n / r * 60.0).round()),
            _ => None,
        }
        .filter(|m| *m < 60.0 * 48.0)
        .map(|m| m as u32);
        let health = match (full, sum(|c| c.design)) {
            (Some(f), Some(d)) if d > 0.0 => Some(((f / d) * 100.0).round().clamp(1.0, 100.0) as u8),
            _ => None,
        };
        Some(Reading { percent, plugged, charging, minutes, health, unread: plugged && self.unread })
    }
}

/// Minutes as "2 ชม. 15 นาที" / "2 h 15 min".
pub fn hours_words(m: u32, en: bool) -> String {
    let (h, mm) = (m / 60, m % 60);
    match (h, en) {
        (0, false) => format!("{mm} นาที"),
        (0, true) => format!("{mm} min"),
        (h, false) if mm == 0 => format!("{h} ชม."),
        (h, true) if mm == 0 => format!("{h} h"),
        (h, false) => format!("{h} ชม. {mm} นาที"),
        (h, true) => format!("{h} h {mm} min"),
    }
}

/// The battery's words under its percent: "กำลังชาร์จ · เต็มในอีก 40 นาที".
pub fn status_words(r: &Reading, saver: bool, en: bool) -> String {
    let mut s = match (r.charging, r.plugged, en) {
        (true, _, false) => "กำลังชาร์จ".to_string(),
        (true, _, true) => "Charging".to_string(),
        (false, true, false) => if r.percent >= 95 { "เสียบปลั๊กอยู่ · ชาร์จเต็มแล้ว" } else { "เสียบปลั๊กอยู่ · ไม่ได้ชาร์จ" }.to_string(),
        (false, true, true) => if r.percent >= 95 { "Plugged in · fully charged" } else { "Plugged in · not charging" }.to_string(),
        (false, false, false) => "ใช้แบตเตอรี่".to_string(),
        (false, false, true) => "On battery".to_string(),
    };
    if let Some(m) = r.minutes {
        s += &match (r.charging, en) {
            (true, false) => format!(" · เต็มในอีก {}", hours_words(m, false)),
            (true, true) => format!(" · full in {}", hours_words(m, true)),
            (false, false) => format!(" · ใช้ได้อีกประมาณ {}", hours_words(m, false)),
            (false, true) => format!(" · about {} left", hours_words(m, true)),
        };
    }
    if saver {
        s += if en { " · battery saver on" } else { " · ประหยัดแบตอยู่" };
    }
    s
}

/// What phai-display is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Do {
    /// The screen dimmed (true) or back (false).
    Dim(bool),
    /// The screen on (true) or off (false).
    Screen(bool),
    Sleep,
    Hibernate,
    Shutdown,
    /// The power menu shown.
    Ask,
    /// ปิดเครื่องตอนนี้ไหม, asked.
    AskOff,
    /// The screen locked (no input for the lock's minutes).
    Lock,
    /// Battery saver on or off (the CPUs to Efficiency, the backlight lower when `saver_dim`).
    Saver(bool),
    /// The charger's watts cannot be read, and the machine goes very slowly for it.
    Charger,
    /// The battery is low (false) or nearly empty (true): said, and kept in the bell.
    Low(String, bool),
    /// The CPUs' mode set.
    Mode(Mode),
    /// Words for people (a toast).
    Note(String),
}

/// What the engine is told each moment.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Now {
    /// Milliseconds since phai-display started (monotonic: a sleep does not count).
    pub ms: u64,
    /// Milliseconds since the last key, click or move.
    pub idle_ms: u64,
    pub battery: Option<Reading>,
    /// A window fills the screen (a film, a presentation).
    pub full_screen: bool,
    /// A window that can be seen keeps the screen on (idle-inhibit: a film playing, a browser's too).
    pub playing: bool,
    /// Installing from the CD: nothing sleeps, shuts down or turns the screen off by itself (a dark screen half way through
    /// an install looks like a machine that died).
    pub installing: bool,
    /// Another screen is plugged in (a laptop on a desk): the lid closed does nothing.
    pub external: bool,
}

impl Now {
    pub fn source(&self) -> Source {
        match self.battery {
            Some(b) if !b.plugged => Source::Battery,
            _ => Source::Plugged,
        }
    }
}

/// How long the screen is dim before it turns off.
pub const DIM_MS: u64 = 15_000;
/// After waking, how long before idle may sleep again (the person has a moment to touch a key).
pub const AFTER_WAKE_MS: u64 = 60_000;

/// The decisions, kept between moments.
#[derive(Debug, Clone)]
pub struct Engine {
    pub set: Settings,
    pub caps: Caps,
    /// The office's policy: locked after at most this many minutes, whatever the person chose.
    pub most_lock: Option<u32>,
    /// Locked in this idle stretch already: once, until the next key, click or move.
    locked: bool,
    dimmed: bool,
    off: bool,
    /// Battery saver's switch pressed by the person (None: as the settings say); forgotten when
    /// the charger is plugged in, as Windows does.
    pub saver_by_hand: Option<bool>,
    saver: bool,
    warned: bool,
    critical_done: bool,
    woke_ms: u64,
    /// When the screen was last kept on by a window: idle is counted from then.
    kept_ms: Option<u64>,
    idle_slept: bool,
    mode: Option<Mode>,
    plugged_before: Option<bool>,
    unread_told: bool,
}

impl Engine {
    pub fn new(set: Settings, caps: Caps) -> Engine {
        Engine { set, caps, most_lock: None, locked: false, dimmed: false, off: false, saver_by_hand: None, saver: false, warned: false, critical_done: false, woke_ms: 0, kept_ms: None, idle_slept: false, mode: None, plugged_before: None, unread_told: false }
    }

    pub fn screen_off(&self) -> bool {
        self.off
    }

    pub fn dimmed(&self) -> bool {
        self.dimmed
    }

    pub fn saver_on(&self) -> bool {
        self.saver
    }

    /// The machine woke from sleep at `ms`: the screen on, idle counted afresh.
    pub fn woke(&mut self, ms: u64) -> Vec<Do> {
        self.woke_ms = ms;
        self.idle_slept = false;
        self.locked = false;
        self.wake_screen()
    }

    fn wake_screen(&mut self) -> Vec<Do> {
        let mut out = vec![];
        if self.off {
            self.off = false;
            out.push(Do::Screen(true));
        }
        if self.dimmed {
            self.dimmed = false;
            out.push(Do::Dim(false));
        }
        out
    }

    /// A key, a click or a move: the screen back.
    pub fn input(&mut self) -> Vec<Do> {
        self.idle_slept = false;
        self.locked = false;
        self.wake_screen()
    }

    /// `a` done as this machine can, with the words people read when it cannot.
    fn act(&mut self, a: Act, now: &Now, en: bool) -> Vec<Do> {
        let can = self.caps.can(a);
        let mut out = vec![];
        if now.installing && matches!(can, Act::Sleep | Act::Hibernate | Act::Shutdown) {
            out.push(Do::Note(if en { "Installing: the machine stays on" } else { "กำลังติดตั้งอยู่ เครื่องจึงยังไม่พักหรือปิด" }.into()));
            return out;
        }
        if can != a && a != Act::Nothing {
            out.push(Do::Note(match (a, en) {
                (Act::Hibernate, false) => "เครื่องนี้ไฮเบอร์เนตไม่ได้ จึงพักเครื่องแทน",
                (Act::Hibernate, true) => "This machine cannot hibernate: sleeping instead",
                (_, false) => "เครื่องนี้พักเครื่องไม่ได้ จึงปิดจอแทน",
                (_, true) => "This machine cannot sleep: turning the screen off instead",
            }
            .into()));
        }
        match can {
            Act::Nothing => {}
            Act::Sleep => out.push(Do::Sleep),
            Act::Hibernate => out.push(Do::Hibernate),
            Act::Shutdown => out.push(Do::Shutdown),
            Act::Ask => out.push(Do::Ask),
            Act::ScreenOff => {
                if !self.off {
                    self.off = true;
                    out.push(Do::Screen(false));
                }
            }
        }
        out
    }

    /// The lid closed (true) or opened.
    pub fn lid(&mut self, closed: bool, now: &Now, en: bool) -> Vec<Do> {
        if !closed {
            self.idle_slept = false;
            return self.wake_screen();
        }
        // on a desk with another screen, or a server: closing the lid is only closing it
        if now.external || self.caps.server {
            return vec![];
        }
        let a = self.set.each(now.source()).lid;
        self.act(a, now, en)
    }

    /// The power button pressed (not held: its repeats are not presses).
    pub fn button(&mut self, now: &Now, en: bool) -> Vec<Do> {
        // a dark or dim screen: the press only brings it back, as a laptop's does
        if self.off || self.dimmed {
            return self.wake_screen();
        }
        let a = self.set.each(now.source()).button;
        // a machine that cannot sleep: a screen that only goes dark looks like one that broke, so it asks
        if matches!(a, Act::Sleep | Act::Hibernate) && self.caps.can(a) == Act::ScreenOff {
            // installing: `act` says why the machine stays on
            return if now.installing { self.act(Act::Shutdown, now, en) } else { vec![Do::AskOff] };
        }
        self.act(a, now, en)
    }

    /// A sleep key pressed (KEY_SLEEP, KEY_SUSPEND): sleep, or only the screen back when it is dark.
    pub fn sleep_key(&mut self, now: &Now, en: bool) -> Vec<Do> {
        if self.off || self.dimmed {
            return self.wake_screen();
        }
        self.act(Act::Sleep, now, en)
    }

    /// The saver's switch pressed.
    pub fn saver_switch(&mut self, on: bool) -> Vec<Do> {
        self.saver_by_hand = Some(on);
        let mut out = vec![];
        if on != self.saver {
            self.saver = on;
            out.push(Do::Saver(on));
        }
        out
    }

    /// The settings changed: applied at the next tick (the mode at once).
    pub fn set_settings(&mut self, s: Settings) {
        self.set = s;
        self.mode = None;
    }

    /// A moment: what idle and the battery ask for now.
    pub fn tick(&mut self, now: &Now, en: bool) -> Vec<Do> {
        let mut out = vec![];
        let src = now.source();
        let each = *self.set.each(src);
        // the battery: plugged in forgets the saver's switch and resets the warnings
        if let Some(b) = now.battery {
            if self.plugged_before != Some(b.plugged) {
                if b.plugged {
                    self.saver_by_hand = None;
                    self.warned = false;
                    self.critical_done = false;
                }
                self.plugged_before = Some(b.plugged);
            }
            // the charger's watts not read: said once each time it is put in so (the owner's Dell, 2027-01-01: the whole
            // machine stuttered, and nothing said why)
            if b.plugged && b.unread && !self.unread_told {
                out.push(Do::Charger);
            }
            self.unread_told = b.plugged && b.unread;
            let auto = !b.plugged && self.set.saver_at > 0 && (self.set.saver_at >= 100 || b.percent <= self.set.saver_at);
            let want = self.saver_by_hand.unwrap_or(auto);
            if want != self.saver {
                self.saver = want;
                out.push(Do::Saver(want));
            }
            if !b.plugged {
                // the warning once a discharge; again only after going 3 % above the level
                if b.percent > self.set.low_at + 3 {
                    self.warned = false;
                }
                if b.percent > self.set.critical_at + 3 {
                    self.critical_done = false;
                }
                if self.set.low_note && !self.warned && b.percent <= self.set.low_at && b.percent > self.set.critical_at {
                    self.warned = true;
                    out.push(Do::Low(if en { format!("Battery low ({}%): plug in the charger", b.percent) } else { format!("แบตเตอรี่เหลือ {}% เสียบสายชาร์จได้แล้ว", b.percent) }, false));
                }
                if !self.critical_done && b.percent <= self.set.critical_at {
                    self.critical_done = true;
                    self.warned = true;
                    let a = self.set.critical;
                    out.push(Do::Low(if en { format!("Battery nearly empty ({}%)", b.percent) } else { format!("แบตเตอรี่ใกล้หมด ({}%)", b.percent) }, true));
                    out.extend(self.act(a, now, en));
                }
            }
        } else if self.saver_by_hand.is_none() && self.saver {
            self.saver = false;
            out.push(Do::Saver(false));
        }
        // the mode: battery saver is Efficiency
        if self.caps.modes.any() {
            let m = if self.saver { Mode::Efficiency } else { each.mode };
            if self.mode != Some(m) {
                self.mode = Some(m);
                out.push(Do::Mode(m));
            }
        }
        // idle: locked, dim, the screen off, then sleep; a window filling the screen (a film, a
        // presentation) keeps it all on and unlocked, except the office's lock, which is for its safety
        let kept = now.playing || now.full_screen && self.set.keep_full;
        if kept {
            self.kept_ms = Some(now.ms);
        }
        let lock = lock_minutes(if kept { 0 } else { self.set.lock }, self.most_lock);
        // a film of two hours has ended: the minutes start now, not at the last key before it
        let since_kept = self.kept_ms.map_or(u64::MAX, |k| now.ms.saturating_sub(k));
        let idle_ms = now.idle_ms.min(since_kept);
        // the office's lock counts from the last key all the same
        let locks_at = |min: u32| idle_ms >= min as u64 * 60_000 || self.most_lock.is_some_and(|m| m > 0 && now.idle_ms >= m as u64 * 60_000);
        // locked when the screen goes off at the latest (on battery it may go off first): never a
        // dark screen left unlocked because the lock was set later than it
        let off = if each.screen_off > 0 && lock > 0 { lock.min(each.screen_off) } else { lock };
        if off > 0 && !self.locked && !now.installing && locks_at(off) {
            self.locked = true;
            out.push(Do::Lock);
        }
        if kept {
            return out;
        }
        if each.screen_off > 0 && !now.installing {
            let off_ms = each.screen_off as u64 * 60_000;
            if self.set.dim_first && !self.dimmed && !self.off && idle_ms + DIM_MS >= off_ms && off_ms > DIM_MS {
                self.dimmed = true;
                out.push(Do::Dim(true));
            }
            if !self.off && idle_ms >= off_ms {
                self.off = true;
                out.push(Do::Screen(false));
            }
        }
        let woke_long_ago = self.woke_ms == 0 || now.ms.saturating_sub(self.woke_ms) >= AFTER_WAKE_MS;
        if each.sleep > 0 && !self.caps.server && !now.installing && !self.idle_slept && woke_long_ago && idle_ms >= each.sleep as u64 * 60_000 {
            self.idle_slept = true;
            if self.caps.sleep.is_some() {
                out.push(Do::Sleep);
            }
        }
        out
    }
}

/// The screen dimmed while idle, before it turns off: a pixel (0xAARRGGBB) at 40 % of its light.
pub fn dim(p: u32) -> u32 {
    let c = |s: u32| ((p >> s) & 0xFF) * 2 / 5;
    (p & 0xFF00_0000) | c(16) << 16 | c(8) << 8 | c(0)
}

/// Where the settings are kept.
pub const SETTINGS_FILE: &str = "/etc/phai/power.conf";

/// The machine's side (Linux): what it can do, its batteries, the mode and sleep written.
#[cfg(target_os = "linux")]
pub mod machine {
    use super::*;
    use std::fs;

    fn read(p: &str) -> String {
        fs::read_to_string(p).unwrap_or_default()
    }

    fn words(p: &str) -> Vec<String> {
        read(p).split_whitespace().map(|w| w.trim_matches(|c| c == '[' || c == ']').to_string()).collect()
    }

    /// A swap's `MAJ:MIN` (see `Caps::sleep_from`): a partition's from /sys/class/block, a file's
    /// file system's from stat(2) (Linux's dev_t: the major in bits 8-19 and 32-63, the minor in
    /// bits 0-7 and 12-31).
    fn swap_dev(name: &str, kind: &str) -> Option<String> {
        if kind == "partition" {
            let dev = name.strip_prefix("/dev/")?;
            return Some(read(&format!("/sys/class/block/{dev}/dev")).trim().to_string()).filter(|s| !s.is_empty());
        }
        use std::os::unix::fs::MetadataExt;
        let d = fs::metadata(name).ok()?.dev();
        Some(format!("{}:{}", ((d >> 32) & 0xffff_f000) | ((d >> 8) & 0xfff), ((d >> 12) & 0xffff_ff00) | (d & 0xff)))
    }

    /// The CPUs' frequency folders (`policy0`, `policy1`...), sorted.
    fn policies() -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir("/sys/devices/system/cpu/cpufreq").map(|d| d.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("policy")).map(|e| e.path().display().to_string()).collect()).unwrap_or_default();
        v.sort();
        v
    }

    /// What the machine can do: read once at start (a lid or a battery does not come later; a
    /// swap made later is seen at the next start).
    pub fn caps(server: bool, lid: bool) -> Caps {
        let (sleep, hibernate) = Caps::sleep_from(&read("/sys/power/state"), &read("/proc/swaps"), &read("/sys/power/resume"), swap_dev);
        let first = policies().into_iter().next().unwrap_or_default();
        let modes = ModeHow {
            profiles: words("/sys/firmware/acpi/platform_profile_choices"),
            prefs: if first.is_empty() { vec![] } else { words(&format!("{first}/energy_performance_available_preferences")) },
            governors: if first.is_empty() { vec![] } else { words(&format!("{first}/scaling_available_governors")) },
        };
        let backlight = fs::read_dir("/sys/class/backlight").is_ok_and(|mut d| d.next().is_some());
        Caps { lid, battery: supply().reading().is_some(), sleep, hibernate, modes, backlight, server }
    }

    /// Every supply's files (Documentation/ABI/testing/sysfs-class-power).
    pub fn supply() -> Supply {
        let mut s = Supply::default();
        let mut dirs: Vec<_> = fs::read_dir("/sys/class/power_supply").map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        dirs.sort();
        for d in dirs {
            let mut files = BTreeMap::new();
            for n in ["type", "scope", "online", "health", "status", "capacity", "energy_now", "energy_full", "energy_full_design", "power_now", "charge_now", "charge_full", "charge_full_design", "current_now"] {
                if let Ok(t) = fs::read_to_string(d.join(n)) {
                    files.insert(n.to_string(), t);
                }
            }
            s.add(&files);
        }
        s
    }

    /// The mode written where the machine takes it; what could not be written is said back.
    pub fn set_mode(how: &ModeHow, m: Mode) -> Vec<String> {
        let mut failed = vec![];
        for (file, v) in how.writes(m) {
            let paths: Vec<String> = match file {
                ModeFile::Profile => vec!["/sys/firmware/acpi/platform_profile".into()],
                ModeFile::Pref => policies().into_iter().map(|p| format!("{p}/energy_performance_preference")).collect(),
                ModeFile::Governor => policies().into_iter().map(|p| format!("{p}/scaling_governor")).collect(),
            };
            for p in paths {
                if let Err(e) = fs::write(&p, &v) {
                    failed.push(format!("{p}: {e}"));
                }
            }
        }
        failed
    }

    /// Sleep or hibernate: the write returns when the machine is awake again (or at once with an
    /// error: a device refused).
    pub fn suspend(state: &str) -> std::io::Result<()> {
        fs::write("/sys/power/state", state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps() -> Caps {
        Caps { lid: true, battery: true, sleep: Some("mem"), hibernate: true, modes: ModeHow { prefs: vec!["default".into(), "performance".into(), "balance_performance".into(), "balance_power".into(), "power".into()], ..ModeHow::default() }, backlight: true, server: false }
    }

    fn on_battery(p: u8) -> Option<Reading> {
        Some(Reading { percent: p, plugged: false, charging: false, minutes: None, health: None, unread: false })
    }

    /// A film playing in a window: no lock, no dim, nothing off or asleep; when it ends, the minutes start again from
    /// there. The office's lock holds through it, as through a full screen.
    #[test]
    fn a_film_playing_keeps_the_screen() {
        let set = Settings::default();
        let caps = Caps { sleep: Some("mem".into()), ..Caps::default() };
        let min = 60_000u64;
        let at = |m: u64, playing: bool| Now { ms: 100 * min + m * min, idle_ms: m * min, playing, ..Now::default() };
        let mut e = Engine::new(set.clone(), caps.clone());
        e.tick(&at(0, true), false);
        for m in 1..=120 {
            let d = e.tick(&at(m, true), false);
            assert!(!d.iter().any(|d| matches!(d, Do::Lock | Do::Dim(_) | Do::Screen(_) | Do::Sleep)), "{m}: {d:?}");
        }
        assert!(!e.tick(&at(121, false), false).contains(&Do::Lock), "not the moment it ends");
        assert!(!e.tick(&at(129, false), false).contains(&Do::Lock));
        assert!(e.tick(&at(130, false), false).contains(&Do::Lock), "ten minutes after it");
        let mut e = Engine::new(set, caps);
        e.most_lock = Some(5);
        e.tick(&at(0, true), false);
        assert!(!e.tick(&at(4, true), false).contains(&Do::Lock));
        assert!(e.tick(&at(5, true), false).contains(&Do::Lock), "the office's policy");
    }

    /// The settings to their file and back; a damaged file keeps what it can; the critical level
    /// stays under the warning's.
    #[test]
    fn power_settings_round_trip() {
        let mut s = Settings::default();
        s.ac.screen_off = 45;
        s.dc.lid = Act::Hibernate;
        s.dc.mode = Mode::Efficiency;
        s.ac.button = Act::Ask;
        s.saver_at = 100;
        s.critical = Act::Shutdown;
        s.keep_full = false;
        assert_eq!(Settings::parse(&s.to_text(), false), s);
        let d = Settings::parse("ac.screen-off = 7\ndc.sleep = 15\nac.lid = ask\nsaver.at = 20%\nnonsense\nwake.lock = maybe\nlow.at = 5\ncritical.at = 8\n", false);
        assert_eq!(d.ac.screen_off, 15, "7 is not offered");
        assert_eq!(d.ac.lid, Act::Sleep, "the lid cannot ask");
        assert_eq!((d.dc.sleep, d.saver_at, d.wake_lock), (15, 20, true));
        assert_eq!((d.low_at, d.critical_at), (5, 4), "critical under low");
        assert_eq!(Settings::parse("", true).ac.sleep, 0, "a Server never sleeps by itself");
        assert_eq!(Settings::parse("", true).ac.button, Act::Shutdown);
    }

    /// What the machine can do, from its files; hibernate needs a resume device whose swap is on.
    #[test]
    fn what_the_machine_can_do() {
        // as phai-install makes it: the swap partition 3, the initramfs set /sys/power/resume to it
        let dev_of = |name: &str, kind: &str| match (name, kind) {
            ("/dev/sda3", "partition") => Some("8:3\n".to_string()),
            ("/dev/zram0", "partition") => Some("252:0".to_string()),
            ("/swap file", "file") => Some("8:2".to_string()),
            _ => None,
        };
        let swaps = "Filename\tType\tSize\tUsed\tPriority\n/dev/sda3                               partition\t4194300\t\t0\t\t-2\n";
        assert_eq!(Caps::sleep_from("freeze mem disk\n", swaps, "8:3\n", dev_of), (Some("mem"), true));
        assert_eq!(Caps::sleep_from("freeze mem disk\n", "Filename\tType\n", "8:3", dev_of), (Some("mem"), false), "no swap");
        assert_eq!(Caps::sleep_from("freeze mem disk", swaps, "0:0", dev_of), (Some("mem"), false), "no resume device");
        assert_eq!(Caps::sleep_from("freeze mem disk", swaps, "", dev_of), (Some("mem"), false), "no resume device");
        assert_eq!(Caps::sleep_from("freeze mem", swaps, "8:3", dev_of), (Some("mem"), false), "no disk: no hibernation in the kernel (or locked down)");
        // a swap on, but not the resume device's (zram, or the disk's swap could not be turned on)
        let zram = "Filename Type Size Used Priority\n/dev/zram0 partition 1000 0 100\n";
        assert_eq!(Caps::sleep_from("mem disk", zram, "8:3", dev_of), (Some("mem"), false));
        assert_eq!(Caps::sleep_from("mem disk", &format!("{zram}/dev/sda3 partition 4194300 0 -2\n"), "8:3", dev_of), (Some("mem"), true));
        // a swap file: resume names its file system's device
        assert_eq!(Caps::sleep_from("mem disk", "Filename Type\n/swap\\040file file 1000 0 -2\n", "8:2", dev_of), (Some("mem"), true));
        assert_eq!(Caps::sleep_from("freeze", "", "", dev_of), (Some("freeze"), false));
        assert_eq!(Caps::sleep_from("", "", "", dev_of), (None, false));
        let mut c = caps();
        c.hibernate = false;
        assert_eq!(c.offered(&LID_ACTS), [Act::Nothing, Act::Sleep, Act::Shutdown, Act::ScreenOff]);
        assert_eq!(c.can(Act::Hibernate), Act::Sleep);
        c.sleep = None;
        assert_eq!(c.can(Act::Hibernate), Act::ScreenOff);
    }

    /// The CPUs' mode: the firmware's profile and the preference together, the governor only
    /// without a preference; what the machine lacks is skipped.
    #[test]
    fn the_cpus_mode() {
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let h = ModeHow { profiles: v(&["low-power", "balanced", "performance"]), prefs: v(&["performance", "balance_performance", "balance_power", "power"]), governors: v(&["performance", "powersave"]) };
        assert_eq!(h.writes(Mode::Efficiency), [(ModeFile::Profile, "low-power".to_string()), (ModeFile::Pref, "power".to_string())]);
        assert_eq!(h.writes(Mode::Balanced), [(ModeFile::Profile, "balanced".to_string()), (ModeFile::Pref, "balance_performance".to_string())]);
        let g = ModeHow { governors: v(&["ondemand", "performance", "powersave"]), ..ModeHow::default() };
        assert_eq!(g.writes(Mode::Balanced), [(ModeFile::Governor, "ondemand".to_string())]);
        assert_eq!(g.writes(Mode::Performance), [(ModeFile::Governor, "performance".to_string())]);
        assert!(ModeHow::default().writes(Mode::Performance).is_empty());
        assert!(!ModeHow::default().any());
    }

    /// The battery from its files: energy or charge, two batteries summed, time left and to full,
    /// health; a desktop computer has none; odd values are not believed.
    #[test]
    fn the_battery_read_whole() {
        let m = |kv: &[(&str, &str)]| kv.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>();
        let mut s = Supply::default();
        s.add(&m(&[("type", "Mains"), ("online", "0")]));
        s.add(&m(&[("type", "Battery"), ("status", "Discharging"), ("capacity", "50"), ("energy_now", "25000000"), ("energy_full", "50000000"), ("energy_full_design", "57000000"), ("power_now", "-10000000")]));
        let r = s.reading().unwrap();
        assert_eq!((r.percent, r.plugged, r.charging, r.minutes, r.health), (50, false, false, Some(150), Some(88)));
        assert_eq!(status_words(&r, true, false), "ใช้แบตเตอรี่ · ใช้ได้อีกประมาณ 2 ชม. 30 นาที · ประหยัดแบตอยู่");
        assert_eq!(status_words(&r, false, true), "On battery · about 2 h 30 min left");
        // a second battery by charge, the charger in
        s.mains = None;
        s.add(&m(&[("type", "Mains"), ("online", "1")]));
        s.add(&m(&[("type", "Battery"), ("status", "Charging"), ("charge_now", "1000000"), ("charge_full", "2000000"), ("current_now", "1000000")]));
        let r = s.reading().unwrap();
        assert!(r.plugged && r.charging);
        // the charger's watts: only said of one that is in
        let of = |kv: &[(&str, &str)]| {
            let mut s = Supply::default();
            s.add(&m(kv));
            s.unread
        };
        assert!(of(&[("type", "Mains"), ("online", "1"), ("health", "Unknown\n")]));
        assert!(!of(&[("type", "Mains"), ("online", "0"), ("health", "Unknown")]) && !of(&[("type", "Mains"), ("online", "1"), ("health", "Good")]) && !of(&[("type", "Mains"), ("online", "1")]));
        // a mouse's battery is its own
        let mut mouse = Supply::default();
        mouse.add(&m(&[("type", "Battery"), ("scope", "Device"), ("capacity", "80")]));
        assert_eq!(mouse.reading(), None);
        assert_eq!(Supply::default().reading(), None, "a desktop computer");
        // capacity alone; a rate of 0 gives no time
        let mut c = Supply::default();
        c.add(&m(&[("type", "Battery"), ("status", "Full"), ("capacity", "100"), ("power_now", "0")]));
        let r = c.reading().unwrap();
        assert_eq!((r.percent, r.plugged, r.minutes), (100, true, None));
        assert_eq!(status_words(&r, false, false), "เสียบปลั๊กอยู่ · ชาร์จเต็มแล้ว");
        assert_eq!((minutes_words(0, "ไม่ปิด", false), minutes_words(45, "", false), minutes_words(120, "", true), minutes_words(60, "", true)), ("ไม่ปิด".to_string(), "45 นาที".to_string(), "2 hours".to_string(), "1 hour".to_string()));
    }

    /// From the CD the screen stays on however long an install takes (seen dark at 88 % on 2026-12-23).
    #[test]
    fn installing_keeps_the_screen_on() {
        let mut e = Engine::new(Settings::default(), caps());
        for min in [0, 10, 15, 30, 600] {
            let d = e.tick(&Now { ms: 3_600_000, idle_ms: min * 60_000, installing: true, ..Now::default() }, false);
            assert!(d.iter().all(|d| matches!(d, Do::Mode(_))), "{min} min: {d:?}");
        }
    }

    /// Idle: the screen dims 15 seconds before it turns off, then the machine sleeps; a key
    /// brings it back; a full-screen film keeps it all on; once asleep for idle, not again until
    /// the person comes back; not right after waking.
    #[test]
    fn idle_dims_turns_off_and_sleeps() {
        let mut e = Engine::new(Settings::default(), caps());
        let at = |idle_min: f64| Now { ms: 3_600_000, idle_ms: (idle_min * 60_000.0) as u64, ..Now::default() };
        assert_eq!(e.tick(&at(0.0), false), [Do::Mode(Mode::Balanced)]);
        assert!(e.tick(&at(9.9), false).is_empty());
        assert_eq!(e.tick(&at(10.0), false), [Do::Lock], "locked first (10 minutes, both editions), the lock screen seen before the screen goes off");
        assert!(e.tick(&at(14.0), false).is_empty(), "locked once");
        assert_eq!(e.tick(&at(14.8), false), [Do::Dim(true)]);
        assert_eq!(e.tick(&at(15.0), false), [Do::Screen(false)]);
        assert_eq!(e.input(), [Do::Screen(true), Do::Dim(false)]);
        assert_eq!(e.tick(&Now { full_screen: true, ..at(40.0) }, false), [], "a film keeps it on");
        assert_eq!(e.tick(&at(40.0), false), [], "nor does it go off the moment the film ends");
        let d = e.tick(&Now { ms: 3_600_000 + 30 * 60_000, ..at(70.0) }, false);
        assert!(d.contains(&Do::Screen(false)) && d.contains(&Do::Sleep), "{d:?}");
        assert!(!e.tick(&Now { ms: 3_600_000 + 31 * 60_000, ..at(71.0) }, false).contains(&Do::Sleep), "once");
        // woke: a minute's grace before idle sleeps again
        e.woke(7_600_000);
        assert!(!e.tick(&Now { ms: 7_620_000, idle_ms: 40 * 60_000, ..Now::default() }, false).contains(&Do::Sleep));
        assert!(e.tick(&Now { ms: 7_700_000, idle_ms: 40 * 60_000, ..Now::default() }, false).contains(&Do::Sleep));
        // installing: no sleep; a Server: no sleep
        let mut e = Engine::new(Settings::default(), caps());
        assert!(!e.tick(&Now { installing: true, ..at(60.0) }, false).contains(&Do::Sleep));
        let mut e = Engine::new(Settings::for_edition(true), Caps { server: true, ..caps() });
        assert!(!e.tick(&at(600.0), false).contains(&Do::Sleep));
        // a machine that cannot sleep: the screen off only
        let mut e = Engine::new(Settings::default(), Caps { sleep: None, ..caps() });
        assert!(!e.tick(&at(60.0), false).contains(&Do::Sleep));
    }

    /// Locking when idle (the owner, 2026-12-15): each source's own minutes, once an idle stretch,
    /// never while a window fills the screen (unless the office's policy says), never while
    /// installing; the office's policy the latest it may be, the person free to choose sooner; the
    /// file keeps it.
    #[test]
    fn locked_when_idle() {
        let at = |idle_min: f64| Now { ms: 3_600_000, idle_ms: (idle_min * 60_000.0) as u64, ..Now::default() };
        let locks = |e: &mut Engine, now: Now| e.tick(&now, false).contains(&Do::Lock);
        let mut e = Engine::new(Settings::default(), caps());
        assert!(!locks(&mut e, at(9.0)) && locks(&mut e, at(10.0)) && !locks(&mut e, at(11.0)));
        e.input();
        assert!(!locks(&mut e, at(1.0)) && locks(&mut e, at(10.5)), "again after the person came back");
        // on battery the same minutes; locked by the time the screen goes off, if that is sooner
        let bat = Some(Reading { percent: 80, plugged: false, charging: false, minutes: None, health: None, unread: false });
        let mut e = Engine::new(Settings::default(), caps());
        assert!(!locks(&mut e, Now { battery: bat, ..at(4.9) }) && locks(&mut e, Now { battery: bat, ..at(5.0) }));
        let mut s = Settings::default();
        s.lock = 30;
        let mut e = Engine::new(s, caps());
        assert!(!locks(&mut e, Now { battery: bat, ..at(4.0) }) && locks(&mut e, Now { battery: bat, ..at(5.0) }), "with the screen going off at 5");
        // a film: never; installing: never
        let mut e = Engine::new(Settings::default(), caps());
        assert!(!locks(&mut e, Now { full_screen: true, ..at(50.0) }));
        assert!(!locks(&mut e, Now { installing: true, ..at(50.0) }));
        // never, as chosen; but the office's 10 minutes still lock, a film or not
        let mut s = Settings::default();
        s.lock = 0;
        s.ac.screen_off = 0;
        let mut e = Engine::new(s.clone(), caps());
        assert!(!locks(&mut e, at(120.0)));
        e.most_lock = Some(10);
        assert!(!locks(&mut e, at(9.0)) && locks(&mut e, Now { full_screen: true, ..at(10.0) }));
        // the person sooner than the office: theirs
        assert_eq!((lock_minutes(3, Some(10)), lock_minutes(30, Some(10)), lock_minutes(0, Some(10)), lock_minutes(30, None), lock_minutes(0, None)), (3, 10, 10, 30, 0));
        assert_eq!(lock_offered(Some(7)), [1, 2, 3, 5, 7]);
        assert_eq!(lock_offered(Some(10)), [1, 2, 3, 5, 10]);
        assert_eq!(lock_offered(None), MINUTES);
        // kept in the file; an old file without it takes the default
        s.lock = 15;
        assert_eq!(Settings::parse(&s.to_text(), false), s);
        assert_eq!(Settings::parse("ac.screen-off = 20\n", false).lock, 10);
        assert_eq!(Settings::parse("lock = 7\n", false).lock, 10, "not one offered");
        assert_eq!(Settings::for_edition(true).lock, Settings::for_edition(false).lock, "one lock for both editions");
        assert_eq!(Settings::parse("ac.lock = 2\ndc.lock = 3\n", false).lock, 2, "the day's file with two");
    }

    /// The lid and the power button: each source's own act; another screen plugged in, the lid
    /// does nothing; a dark screen, the button only wakes it; installing, nothing sleeps; what
    /// the machine cannot do falls back with words.
    #[test]
    fn the_lid_and_the_button() {
        let mut s = Settings::default();
        s.ac.lid = Act::Nothing;
        s.dc.lid = Act::Hibernate;
        s.ac.button = Act::Ask;
        let mut e = Engine::new(s, caps());
        let plugged = Now::default();
        let battery = Now { battery: on_battery(60), ..Now::default() };
        assert!(e.lid(true, &plugged, false).is_empty());
        assert_eq!(e.lid(true, &battery, false), [Do::Hibernate]);
        assert!(e.lid(true, &Now { external: true, ..battery }, false).is_empty(), "on a desk");
        assert_eq!(e.button(&plugged, false), [Do::Ask]);
        assert_eq!(e.button(&battery, false), [Do::Sleep]);
        let n = e.lid(true, &Now { installing: true, ..battery }, true);
        assert!(matches!(&n[..], [Do::Note(t)] if t.contains("Installing")));
        // the screen off by idle: the button wakes it, nothing more
        e.tick(&Now { idle_ms: 16 * 60_000, ..plugged }, false);
        assert!(e.screen_off());
        assert_eq!(e.button(&plugged, false), [Do::Screen(true), Do::Dim(false)]);
        // the lid opened: the screen back
        let mut s = Settings::default();
        s.ac.lid = Act::ScreenOff;
        let mut e = Engine::new(s, caps());
        assert_eq!(e.lid(true, &plugged, false), [Do::Screen(false)]);
        assert_eq!(e.lid(false, &plugged, false), [Do::Screen(true)]);
        // no sleep here: the button asks, in the dark it only wakes; installing, it says why not
        let mut e = Engine::new(Settings::default(), Caps { sleep: None, hibernate: false, ..caps() });
        assert_eq!(e.button(&plugged, false), [Do::AskOff]);
        assert!(matches!(&e.button(&Now { installing: true, ..plugged }, true)[..], [Do::Note(t)] if t.contains("Installing")));
        assert!(e.lid(true, &plugged, false).contains(&Do::Screen(false)), "the lid: the screen alone");
        assert_eq!(e.button(&plugged, false), [Do::Screen(true)]);
        // no hibernate here: sleep, said
        let mut s = Settings::default();
        s.dc.lid = Act::Hibernate;
        let mut e = Engine::new(s, Caps { hibernate: false, ..caps() });
        let d = e.lid(true, &battery, false);
        assert!(matches!(&d[..], [Do::Note(t), Do::Sleep] if t.contains("ไฮเบอร์เนตไม่ได้")), "{d:?}");
        // a Server: the lid is only a lid
        let mut e = Engine::new(Settings::for_edition(true), Caps { server: true, ..caps() });
        assert!(e.lid(true, &battery, false).is_empty());
    }

    #[test]
    fn a_dim_pixel() {
        assert_eq!(dim(0xFF_FF_80_0A), 0xFF_66_33_04);
        assert_eq!(dim(0), 0);
    }

    /// The battery: saver on by itself at its level and off when plugged in; the switch by hand
    /// wins until the charger; the warning once, again only after a real rise; the critical act
    /// once; the mode follows the saver.
    #[test]
    fn the_battery_s_warnings_and_saver() {
        let mut e = Engine::new(Settings::default(), caps());
        let at = |p: u8| Now { ms: 1, battery: on_battery(p), ..Now::default() };
        assert_eq!(e.tick(&at(50), false), [Do::Mode(Mode::Balanced)]);
        assert_eq!(e.tick(&at(20), false), [Do::Saver(true), Do::Mode(Mode::Efficiency)]);
        assert!(e.saver_on());
        let w = e.tick(&at(10), false);
        assert!(matches!(&w[..], [Do::Low(t, false)] if t.contains("10%")), "{w:?}");
        assert!(e.tick(&at(9), false).is_empty(), "warned once");
        assert!(e.tick(&at(11), false).is_empty(), "a flicker above is not a new discharge");
        let c = e.tick(&at(5), true);
        assert!(matches!(&c[..], [Do::Low(t, true), Do::Hibernate] if t.contains("5%")), "{c:?}");
        assert!(e.tick(&at(4), false).is_empty(), "once");
        // plugged in: the saver off, the warnings reset
        let plugged = Now { battery: Some(Reading { percent: 6, plugged: true, charging: true, minutes: None, health: None, unread: false }), ..Now::default() };
        assert_eq!(e.tick(&plugged, false), [Do::Saver(false), Do::Mode(Mode::Balanced)]);
        // a charger it cannot read: said once, and again when it is put in so again
        let weak = |plugged| Now { battery: Some(Reading { percent: 60, plugged, charging: false, minutes: None, health: None, unread: plugged }), ..Now::default() };
        let mut w = Engine::new(Settings::default(), Caps::default());
        let said = |d: Vec<Do>| d.iter().filter(|d| **d == Do::Charger).count();
        assert_eq!([said(w.tick(&weak(true), false)), said(w.tick(&weak(true), false)), said(w.tick(&weak(false), false)), said(w.tick(&weak(true), false))], [1, 0, 0, 1]);
        // by hand: on while plugged in stays on until the charger is plugged in again
        assert_eq!(e.saver_switch(true), [Do::Saver(true)]);
        assert_eq!(e.tick(&plugged, false), [Do::Mode(Mode::Efficiency)]);
        assert_eq!(e.tick(&at(80), false), [], "unplugged: still by hand");
        assert_eq!(e.tick(&plugged, false), [Do::Saver(false), Do::Mode(Mode::Balanced)], "plugged in again: forgotten");
        // always on battery
        let mut s = Settings::default();
        s.saver_at = 100;
        let mut e = Engine::new(s, Caps { modes: ModeHow::default(), ..caps() });
        assert_eq!(e.tick(&at(99), false), [Do::Saver(true)], "no mode to set on this machine");
    }
}
