//! การตั้งค่าด่วน (Win+A, or a click on the menu bar's right side), as Windows' Quick Settings
//! (desktop/docs/windows-like.md stage 1, blueprint 7.1 decision 45): six switches, brightness and
//! sound, the battery, แผงควบคุม and power. What it shows is read from the machine; what it
//! switches is written there:
//!
//! - Wi-Fi: iwd through phai-wifi (on or off; the arrow opens แผงควบคุม > เครือข่าย);
//! - Bluetooth: none yet (Phai has no Bluetooth stack: the switch says so);
//! - แสงกลางคืน: the screen warmer, done by phai-display as it copies the picture out;
//! - โหมดเครื่องบิน: every radio blocked through rfkill (`/sys/class/rfkill/*/soft`, the kernel's
//!   Documentation/ABI/stable/sysfs-class-rfkill);
//! - ประหยัดแบต: the CPUs' energy preference (`energy_performance_preference`, the kernel's
//!   admin-guide/pm/intel_pstate.rst and amd-pstate.rst) set to `power`;
//! - ภาษา: Thai or English (as the ~ key);
//! - ความสว่าง: the backlight (`/sys/class/backlight/*/brightness` of `max_brightness`, the kernel's
//!   Documentation/ABI/stable/sysfs-class-backlight); none on a desktop monitor or a VM.

use crate::canvas::Rect;

/// What the panel shows. None in a field: the machine has no such thing (the switch is dimmed and
/// says so).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Quick {
    /// Wi-Fi on, and the network joined (empty: none).
    pub wifi: Option<(bool, String)>,
    pub bluetooth: Option<bool>,
    pub night: bool,
    pub airplane: Option<bool>,
    pub saver: Option<bool>,
    pub thai: bool,
    /// The Thai layout's name (เกษมณี, ปัตตะโชติ).
    pub layout: String,
    /// The backlight, 0..1.
    pub brightness: Option<f32>,
    /// The sound, 0..100, and muted.
    pub volume: Option<(u8, bool)>,
    /// The battery line ("76% · กำลังชาร์จ"); empty: no battery.
    pub battery: String,
}

/// The six switches, in their places (left to right, then down).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tile {
    Wifi,
    Bluetooth,
    Night,
    Airplane,
    Saver,
    Lang,
}

pub const TILES: [Tile; 6] = [Tile::Wifi, Tile::Bluetooth, Tile::Night, Tile::Airplane, Tile::Saver, Tile::Lang];

impl Tile {
    /// Its icon and its name.
    pub fn look(self) -> (&'static str, &'static str) {
        match self {
            Tile::Wifi => ("wifi", "Wi-Fi"),
            Tile::Bluetooth => ("bluetooth", "Bluetooth"),
            Tile::Night => ("night", "แสงกลางคืน"),
            Tile::Airplane => ("airplane", "โหมดเครื่องบิน"),
            Tile::Saver => ("saver", "ประหยัดแบต"),
            Tile::Lang => ("lang-th", "ภาษา"),
        }
    }

    /// A page of its own behind an arrow (the networks, the devices, the keyboards).
    pub fn has_more(self) -> bool {
        matches!(self, Tile::Wifi | Tile::Bluetooth | Tile::Lang)
    }
}

impl Quick {
    /// A switch: on, can be pressed, and the line under its name.
    pub fn state(&self, t: Tile) -> (bool, bool, String) {
        let off = |b: bool| if b { "เปิดอยู่" } else { "ปิดอยู่" }.to_string();
        match t {
            Tile::Wifi => match &self.wifi {
                Some((true, net)) if !net.is_empty() => (true, true, net.clone()),
                Some((on, _)) => (*on, true, if *on { "ยังไม่ได้เชื่อมต่อ".into() } else { "ปิดอยู่".into() }),
                None => (false, false, "ไม่มี Wi-Fi".into()),
            },
            Tile::Bluetooth => match self.bluetooth {
                Some(b) => (b, true, off(b)),
                None => (false, false, "ยังไม่มีในไผ่".into()),
            },
            Tile::Night => (self.night, true, off(self.night)),
            Tile::Airplane => match self.airplane {
                Some(b) => (b, true, off(b)),
                None => (false, false, "ไม่มีวิทยุ".into()),
            },
            Tile::Saver => match self.saver {
                Some(b) => (b, true, off(b)),
                None => (false, false, "เครื่องนี้ไม่รองรับ".into()),
            },
            Tile::Lang => (self.thai, true, if self.thai { self.layout.clone() } else { "English (US)".into() }),
        }
    }
}

/// Where everything is, for a screen `w` wide (logical units).
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub panel: Rect,
    pub tiles: [Rect; 6],
    /// The arrows of Wi-Fi, Bluetooth and the language (inside their tiles).
    pub more: [Rect; 6],
    /// The two bars: their whole places (to press) and the bars themselves (for the value).
    pub bright: (Rect, Rect),
    pub sound: (Rect, Rect),
    pub foot: Rect,
    pub settings: Rect,
    pub power: Rect,
}

pub fn layout(w: i32, menubar_h: i32) -> Layout {
    use crate::shell::tx;
    // grown with the text size (shell::tx), as everything holding words
    let (tw, th, gap) = (tx(108), tx(68), 10);
    let (pw, row_h, foot_h) = (32 + 3 * tw + 2 * gap, tx(32), tx(57));
    let ph = 16 + 2 * (th + gap) + 8 + row_h + 12 + row_h + 16 + foot_h;
    let panel = Rect::new(w - 8 - pw, menubar_h + 6, pw, ph);
    let tile = |k: i32| Rect::new(panel.x + 16 + (k % 3) * (tw + gap), panel.y + 16 + (k / 3) * (th + gap), tw, th);
    let tiles = [tile(0), tile(1), tile(2), tile(3), tile(4), tile(5)];
    let more = tiles.map(|t| Rect::new(t.right() - 30, t.y + 4, 26, 28));
    let y = panel.y + 16 + 2 * (th + gap) + 8;
    let row = |y: i32| {
        let r = Rect::new(panel.x + 20, y, panel.w - 40, row_h);
        (r, Rect::new(r.x + 36, r.y + r.h / 2 - 3, r.w - 36, 6))
    };
    let foot = Rect::new(panel.x + 1, panel.bottom() - foot_h - 1, panel.w - 2, foot_h);
    let power = Rect::new(foot.right() - 52, foot.y + (foot.h - 36) / 2, 36, 36);
    let settings = Rect::new(power.x - 46, power.y, 36, 36);
    Layout { panel, tiles, more, bright: row(y), sound: row(y + row_h + 12), foot, settings, power }
}

/// What a press at (x, y) means.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Press {
    Switch(Tile),
    More(Tile),
    Brightness(f32),
    Sound(f32),
    Settings,
    Power,
    /// Inside the panel, on nothing.
    Panel,
}

/// A value from where the pointer is along a bar.
pub fn along(bar: Rect, x: i32) -> f32 {
    ((x - bar.x) as f32 / bar.w.max(1) as f32).clamp(0.0, 1.0)
}

pub fn press(l: &Layout, x: i32, y: i32) -> Option<Press> {
    if !l.panel.contains(x, y) {
        return None;
    }
    for (k, t) in TILES.iter().enumerate() {
        if t.has_more() && l.more[k].contains(x, y) {
            return Some(Press::More(*t));
        }
        if l.tiles[k].contains(x, y) {
            return Some(Press::Switch(*t));
        }
    }
    if l.bright.0.contains(x, y) {
        return Some(Press::Brightness(along(l.bright.1, x)));
    }
    if l.sound.0.contains(x, y) {
        return Some(Press::Sound(along(l.sound.1, x)));
    }
    if l.settings.contains(x, y) {
        return Some(Press::Settings);
    }
    if l.power.contains(x, y) {
        return Some(Press::Power);
    }
    Some(Press::Panel)
}

/// The backlight from its two files' text (`brightness`, `max_brightness`), 0..1.
pub fn backlight(cur: &str, max: &str) -> Option<f32> {
    let (c, m): (f32, f32) = (cur.trim().parse().ok()?, max.trim().parse().ok()?);
    (m > 0.0).then(|| (c / m).clamp(0.0, 1.0))
}

/// The value to write for `v` (0..1) of `max`: never 0 (a black screen with no way back by sight),
/// at least 5 %.
pub fn backlight_value(v: f32, max: u32) -> u32 {
    ((v.clamp(0.05, 1.0) * max as f32).round() as u32).clamp(1, max.max(1))
}

/// Airplane mode from the radios' `soft` files: on when every radio is blocked; None with no radio.
pub fn airplane(soft: &[&str]) -> Option<bool> {
    (!soft.is_empty()).then(|| soft.iter().all(|s| s.trim() == "1"))
}

/// Battery saving from the CPUs' energy preferences: on when every one is `power`; None when the
/// machine has none (its driver does not offer the preference).
pub fn saver(prefs: &[&str]) -> Option<bool> {
    (!prefs.is_empty()).then(|| prefs.iter().all(|p| p.trim() == "power"))
}

/// What the preference is set to for saving on or off (`balance_performance` is the drivers' own
/// default).
pub fn saver_value(on: bool) -> &'static str {
    if on {
        "power"
    } else {
        "balance_performance"
    }
}

/// The night light: a pixel (0xAARRGGBB) made warmer, red kept, green a little less, blue less
/// (about 4500 K from the screen's white).
pub fn warm(p: u32) -> u32 {
    let (r, g, b) = ((p >> 16) & 0xFF, (p >> 8) & 0xFF, p & 0xFF);
    (p & 0xFF00_0000) | r << 16 | (g * 220 / 255) << 8 | b * 170 / 255
}

/// The machine's side (Linux): read every value, write a switch.
#[cfg(target_os = "linux")]
pub mod machine {
    use std::fs;

    fn files(dir: &str, name: &str) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir).map(|d| d.flatten().map(|e| format!("{}/{name}", e.path().display())).filter(|p| std::path::Path::new(p).exists()).collect()).unwrap_or_default();
        v.sort();
        v
    }

    fn texts(paths: &[String]) -> Vec<String> {
        paths.iter().filter_map(|p| fs::read_to_string(p).ok()).collect()
    }

    pub fn backlight() -> Option<f32> {
        let d = files("/sys/class/backlight", "brightness").into_iter().next()?;
        let base = d.trim_end_matches("brightness");
        super::backlight(&fs::read_to_string(&d).ok()?, &fs::read_to_string(format!("{base}max_brightness")).ok()?)
    }

    pub fn set_backlight(v: f32) {
        for d in files("/sys/class/backlight", "brightness") {
            let base = d.trim_end_matches("brightness").to_string();
            if let Some(max) = fs::read_to_string(format!("{base}max_brightness")).ok().and_then(|m| m.trim().parse().ok()) {
                let _ = fs::write(&d, super::backlight_value(v, max).to_string());
            }
        }
    }

    pub fn airplane() -> Option<bool> {
        let t = texts(&files("/sys/class/rfkill", "soft"));
        super::airplane(&t.iter().map(String::as_str).collect::<Vec<_>>())
    }

    pub fn set_airplane(on: bool) {
        for f in files("/sys/class/rfkill", "soft") {
            let _ = fs::write(f, if on { "1" } else { "0" });
        }
    }

    pub fn saver() -> Option<bool> {
        let t = texts(&files("/sys/devices/system/cpu/cpufreq", "energy_performance_preference"));
        super::saver(&t.iter().map(String::as_str).collect::<Vec<_>>())
    }

    pub fn set_saver(on: bool) {
        for f in files("/sys/devices/system/cpu/cpufreq", "energy_performance_preference") {
            let _ = fs::write(f, super::saver_value(on));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every place inside the panel and the screen; a press finds what is there.
    #[test]
    fn the_panel_and_its_presses() {
        let l = layout(1280, 28);
        assert!(l.panel.right() <= 1280 && l.panel.y > 28);
        for r in l.tiles.iter().chain([&l.bright.0, &l.sound.0, &l.settings, &l.power]) {
            assert!(r.x >= l.panel.x && r.right() <= l.panel.right() && r.y >= l.panel.y && r.bottom() <= l.panel.bottom(), "{r:?}");
        }
        let c = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);
        let (x, y) = c(l.tiles[2]);
        assert_eq!(press(&l, x, y), Some(Press::Switch(Tile::Night)));
        let (x, y) = c(l.more[0]);
        assert_eq!(press(&l, x, y), Some(Press::More(Tile::Wifi)));
        // the night light has no arrow: its corner is the switch
        let (x, y) = c(l.more[2]);
        assert_eq!(press(&l, x, y), Some(Press::Switch(Tile::Night)));
        let b = l.bright.1;
        assert_eq!(press(&l, b.x + b.w / 2, b.y + 2), Some(Press::Brightness(0.5)));
        assert!(matches!(press(&l, l.sound.1.right() - 1, l.sound.1.y), Some(Press::Sound(v)) if v > 0.99));
        assert_eq!(press(&l, l.sound.1.x - 30, l.sound.1.y), Some(Press::Sound(0.0)), "the icon is the bar's start");
        let (x, y) = c(l.power);
        assert_eq!(press(&l, x, y), Some(Press::Power));
        assert_eq!(press(&l, 10, 400), None);
    }

    /// Each switch's words, and the ones the machine lacks dimmed.
    #[test]
    fn what_the_switches_say() {
        let q = Quick { wifi: Some((true, "office".into())), thai: true, layout: "เกษมณี".into(), ..Quick::default() };
        assert_eq!(q.state(Tile::Wifi), (true, true, "office".into()));
        assert_eq!(q.state(Tile::Bluetooth), (false, false, "ยังไม่มีในไผ่".into()));
        assert_eq!(q.state(Tile::Saver).1, false);
        assert_eq!(q.state(Tile::Lang), (true, true, "เกษมณี".into()));
        let q = Quick { wifi: Some((true, String::new())), airplane: Some(true), ..Quick::default() };
        assert_eq!(q.state(Tile::Wifi).2, "ยังไม่ได้เชื่อมต่อ");
        assert_eq!(q.state(Tile::Airplane), (true, true, "เปิดอยู่".into()));
        assert_eq!(Quick::default().state(Tile::Wifi), (false, false, "ไม่มี Wi-Fi".into()));
    }

    /// The machine's files as the kernel writes them.
    #[test]
    fn the_machine_files() {
        assert_eq!(backlight("96000\n", "120000\n"), Some(0.8));
        assert_eq!(backlight("5", "0"), None);
        assert_eq!(backlight_value(0.0, 120000), 6000, "never black");
        assert_eq!(backlight_value(1.0, 255), 255);
        assert_eq!(airplane(&["1\n", "1\n"]), Some(true));
        assert_eq!(airplane(&["1\n", "0\n"]), Some(false));
        assert_eq!(airplane(&[]), None);
        assert_eq!(saver(&["power\n", "power\n"]), Some(true));
        assert_eq!(saver(&["balance_performance\n"]), Some(false));
        assert_eq!(saver(&[]), None);
        assert_eq!((saver_value(true), saver_value(false)), ("power", "balance_performance"));
    }

    /// Warmer: white loses blue most, green a little; black stays black; alpha kept.
    #[test]
    fn the_night_light() {
        assert_eq!(warm(0xFFFF_FFFF), 0xFFFF_DCAA);
        assert_eq!(warm(0xFF00_0000), 0xFF00_0000);
        assert_eq!(warm(0x80FF_0000), 0x80FF_0000);
    }
}
