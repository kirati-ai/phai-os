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
//!
//! The panel itself is the Studio form quick.phf in desktop.css's look, laid out and drawn by
//! phai-surface (Studio writes quick_ui.rs); it was drawn in shell.rs's code first (`quick_panel`,
//! this file's `layout`) (the owner, 2026-12-08: "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด"). This file
//! fills it from the machine ([`live`]), says what each press means ([`press`]) and where it lies
//! ([`area`]), as large as the desktop's words ([`zoom`]).

use crate::canvas::Rect;
use crate::quick_ui::FORM;
use phai_surface::Live;

/// What the panel shows. None in a field: the machine has no such thing (the switch is dimmed and
/// says so).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Quick {
    /// Wi-Fi on, and the network joined (empty: none).
    pub wifi: Option<(bool, String)>,
    /// Bluetooth on, and the device it is with (empty: none); None: no Bluetooth in the machine
    /// (or its service not running).
    pub bluetooth: Option<(bool, String)>,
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
            Tile::Bluetooth => match &self.bluetooth {
                Some((true, with)) if !with.is_empty() => (true, true, with.clone()),
                Some((on, _)) => (*on, true, off(*on)),
                None => (false, false, "ไม่มีบลูทูธ".into()),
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

impl Tile {
    /// Its button in quick.phf (its icon `<id>_icon`, its name `<id>_name`, its line `<id>_line`, its
    /// arrow `<id>_more`).
    pub fn id(self) -> &'static str {
        match self {
            Tile::Wifi => "wifi",
            Tile::Bluetooth => "bluetooth",
            Tile::Night => "night",
            Tile::Airplane => "airplane",
            Tile::Saver => "saver",
            Tile::Lang => "lang",
        }
    }
}

/// How much larger than designed the panel is drawn: as large as the desktop's words are
/// (shell::text_k), as it grew with them before it was a form.
pub fn zoom() -> f32 {
    crate::shell::text_k()
}

/// Where the panel lies, in the form's units (drawn [`zoom`] times larger: shell::quick_panel), on a
/// screen `w` wide under a menu bar `menubar_h` high: 8 in from the right, 6 under the bar.
pub fn area(w: i32, menubar_h: i32) -> phai_surface::Rect {
    let k = zoom();
    let (fw, fh) = (FORM.size[0] as i32, FORM.size[1] as i32);
    let right = ((w - 8) as f32 / k).round() as i32;
    phai_surface::Rect::new(right - fw, ((menubar_h + 6) as f32 / k).round() as i32, fw, fh)
}

/// A place in the form's units on the screen, its edges [`zoom`] times out (as phai-surface's
/// Scaled draws it).
fn on_screen(r: phai_surface::Rect) -> Rect {
    let k = zoom();
    let n = |v: i32| (v as f32 * k).round() as i32;
    Rect::new(n(r.x), n(r.y), n(r.right()) - n(r.x), n(r.bottom()) - n(r.y))
}

/// A point on the screen in the form's units.
fn units(x: i32, y: i32) -> (i32, i32) {
    let k = zoom();
    ((x as f32 / k).floor() as i32, (y as f32 / k).floor() as i32)
}

/// The panel's place on the screen (to redraw it, and to know a press is on it).
pub fn panel(w: i32, menubar_h: i32) -> Rect {
    on_screen(area(w, menubar_h))
}

/// Where control `id` of the form lies on the screen (the preview points at a switch).
pub fn place(w: i32, menubar_h: i32, id: &str) -> Option<Rect> {
    FORM.rect(area(w, menubar_h), id).map(on_screen)
}

/// The panel showing `q`: each switch lit when on (checked: its tile, icon, line and arrow), off
/// when the machine lacks it (`:disabled`, faded; its arrow hidden), its line; a slider or the note
/// saying there is none; the battery; the words in the desktop's language; its look from desktop.css.
pub fn live(q: &Quick) -> Live {
    let mut live = Live::default();
    live.css = crate::quick_ui::sheet();
    crate::quick_ui::set_language(&mut live, &phai_surface::words::language());
    for t in TILES {
        let (on, can, line) = q.state(t);
        let id = t.id();
        if on {
            for part in ["", "_icon", "_line", "_more"] {
                live.checked.insert(format!("{id}{part}"));
            }
        }
        if !can {
            for part in ["", "_icon", "_name"] {
                live.off.insert(format!("{id}{part}"));
            }
            live.hidden.insert(format!("{id}_more"));
        }
        live.text.insert(format!("{id}_line"), line);
    }
    // the language's icon: ก (Thai) or A (English); on (lit) when Thai
    if q.thai {
        live.hidden.insert("lang_en_icon".into());
    } else {
        live.hidden.insert("lang_icon".into());
    }
    match q.brightness {
        Some(v) => {
            live.value.insert("brightness".into(), v.clamp(0.0, 1.0));
            live.hidden.insert("brightness_note".into());
        }
        None => {
            live.hidden.insert("brightness".into());
            live.off.insert("bright_icon".into());
        }
    }
    match q.volume {
        Some((v, muted)) => {
            live.value.insert("volume".into(), if muted { 0.0 } else { v.min(100) as f32 / 100.0 });
            live.hidden.insert("volume_note".into());
            live.hidden.insert(if muted { "sound_icon" } else { "mute_icon" }.into());
        }
        None => {
            live.hidden.insert("volume".into());
            live.hidden.insert("mute_icon".into());
            live.off.insert("sound_icon".into());
        }
    }
    if q.battery.is_empty() {
        live.hidden.insert("battery_icon".into());
        live.hidden.insert("battery".into());
    } else {
        live.text.insert("battery".into(), q.battery.clone());
    }
    live
}

/// A slider's row: from its icon to its end, pressed anywhere (the icon is the bar's start).
fn slider_row(a: phai_surface::Rect, slider: &str, icon: &str) -> Option<(phai_surface::Rect, phai_surface::Rect)> {
    let (s, i) = (FORM.rect(a, slider)?, FORM.rect(a, icon)?);
    Some((phai_surface::Rect::new(i.x, s.y, s.right() - i.x, s.h), s))
}

/// What a press at (x, y) on a screen `w` wide means; None outside the panel. Every switch can be
/// pressed here (main.rs does nothing for one the machine lacks).
pub fn press(w: i32, menubar_h: i32, x: i32, y: i32) -> Option<Press> {
    let a = area(w, menubar_h);
    let (ux, uy) = units(x, y);
    if !a.contains(ux, uy) {
        return None;
    }
    if let Some(c) = FORM.hit(a, &Live::default(), ux, uy) {
        match c.id {
            "settings" => return Some(Press::Settings),
            "power" => return Some(Press::Power),
            id => {
                for t in TILES {
                    if id == t.id() {
                        return Some(Press::Switch(t));
                    }
                    if t.has_more() && id.strip_suffix("_more") == Some(t.id()) {
                        return Some(Press::More(t));
                    }
                }
            }
        }
    }
    for (slider, icon, make) in [("brightness", "bright_icon", Press::Brightness as fn(f32) -> Press), ("volume", "sound_icon", Press::Sound)] {
        if let Some((_, s)) = slider_row(a, slider, icon).filter(|(row, _)| row.contains(ux, uy)) {
            return Some(make(phai_surface::modern::slider_value(s, false, ux)));
        }
    }
    Some(Press::Panel)
}

/// The value of slider `which` (0 brightness, 1 sound) held and dragged to `x`.
pub fn slide(w: i32, menubar_h: i32, which: u8, x: i32) -> f32 {
    let id = if which == 0 { "brightness" } else { "volume" };
    FORM.rect(area(w, menubar_h), id).map_or(0.0, |s| phai_surface::modern::slider_value(s, false, units(x, 0).0))
}

/// What lights under the pointer at (x, y): the switch, the arrow or the round key (a switch the
/// machine lacks does not).
pub fn hover_keys(q: &Quick, w: i32, menubar_h: i32, x: i32, y: i32) -> Vec<String> {
    let (ux, uy) = units(x, y);
    FORM.hover_keys(area(w, menubar_h), &live(q), ux, uy)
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

/// What a key for the light asks: a tenth a press, and again for as long as it is held, on the tens; never darker than the bar goes.
pub fn light_key(code: u16, value: i32, now: f32) -> Option<f32> {
    use phai_input::events::{KEY_BRIGHTNESSDOWN, KEY_BRIGHTNESSUP};
    let tens = (now * 10.0).clamp(0.0, 10.0);
    match (code, value) {
        // a hair over or under a ten (367 of 937 parts, read back) is that ten
        (KEY_BRIGHTNESSUP, 1 | 2) => Some(((tens + 0.05).floor() + 1.0).min(10.0) / 10.0),
        (KEY_BRIGHTNESSDOWN, 1 | 2) => Some((((tens - 0.05).ceil() - 1.0) / 10.0).max(0.05)),
        _ => None,
    }
}

/// Airplane mode on a machine whose kernel has no switch over the radios (no rfkill, as Phai Kernel): each radio there is turned
/// off by its own switch, and what was on is kept to be turned on again. `kept`: what was on before (Wi-Fi, Bluetooth), while the
/// mode is on. None with no radio at all.
pub fn airplane_by_hand(kept: Option<(bool, bool)>, wifi: Option<bool>, bluetooth: Option<bool>) -> Option<bool> {
    (wifi.is_some() || bluetooth.is_some()).then_some(kept.is_some())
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

    /// Up from the darkest to full and down again, each press one step, as the card gives the value back.
    #[test]
    fn the_light_by_its_keys() {
        let (max, up, down) = (937, 225, 224);
        let mut v = 0.05;
        let mut seen = vec![];
        for code in [up; 11].into_iter().chain([down; 11]) {
            v = light_key(code, 1, v).unwrap();
            // read back from the card
            v = backlight(&backlight_value(v, max).to_string(), &max.to_string()).unwrap();
            seen.push((v * 100.0).round() as u8);
        }
        assert_eq!(seen, [10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 100, 90, 80, 70, 60, 50, 40, 30, 20, 10, 5, 5]);
        assert_eq!((light_key(up, 0, 0.5), light_key(up, 2, 0.5), light_key(30, 1, 0.5)), (None, Some(0.6), None), "let go; held; a letter");
        assert_eq!(light_key(up, 1, 0.392), Some(0.4));
    }

    /// The panel comes out of its form (quick.phf): under the menu bar at the right, every place
    /// inside it; a press finds what is there; what it shows follows the machine.
    #[test]
    fn quick_settings_come_out_of_their_form() {
        let p = panel(1280, 28);
        assert_eq!((p.right(), p.y), (1280 - 8, 28 + 6), "{p:?}");
        assert_eq!((p.w, p.h), (FORM.size[0] as i32, FORM.size[1] as i32), "at Phai's own text size, as designed");
        let at = |id: &str| place(1280, 28, id).unwrap_or_else(|| panic!("{id}"));
        for id in ["wifi", "lang", "brightness", "volume", "foot", "settings", "power"] {
            let r = at(id);
            assert!(r.x >= p.x && r.right() <= p.right() && r.y >= p.y && r.bottom() <= p.bottom(), "{id} {r:?}");
        }
        let c = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);
        let (x, y) = c(at("night"));
        assert_eq!(press(1280, 28, x, y), Some(Press::Switch(Tile::Night)));
        let (x, y) = c(at("wifi_more"));
        assert_eq!(press(1280, 28, x, y), Some(Press::More(Tile::Wifi)));
        // the night light has no arrow: its corner is the switch
        let n = at("night");
        assert_eq!(press(1280, 28, n.right() - 12, n.y + 18), Some(Press::Switch(Tile::Night)));
        let b = at("brightness");
        assert!(matches!(press(1280, 28, b.x + b.w / 2, b.y + 2), Some(Press::Brightness(v)) if (v - 0.5).abs() < 0.01));
        let s = at("volume");
        assert!(matches!(press(1280, 28, s.right() - 1, s.y), Some(Press::Sound(v)) if v > 0.99));
        assert_eq!(press(1280, 28, at("sound_icon").x + 2, s.y + 4), Some(Press::Sound(0.0)), "the icon is the bar's start");
        assert!((slide(1280, 28, 1, s.x + s.w / 2) - 0.5).abs() < 0.01);
        let (x, y) = c(at("power"));
        assert_eq!(press(1280, 28, x, y), Some(Press::Power));
        let (x, y) = c(at("settings"));
        assert_eq!(press(1280, 28, x, y), Some(Press::Settings));
        assert_eq!(press(1280, 28, p.x + 3, p.y + 3), Some(Press::Panel));
        assert_eq!(press(1280, 28, 10, 400), None);

        // a laptop: Wi-Fi joined, Bluetooth missing, Thai, a backlight, sound, a battery
        let q = Quick { wifi: Some((true, "office".into())), thai: true, layout: "เกษมณี".into(), brightness: Some(0.7), volume: Some((40, false)), battery: "76%".into(), ..Quick::default() };
        let l = live(&q);
        assert!(l.css.is_some(), "desktop.css's look");
        assert!(["wifi", "wifi_icon", "wifi_line", "wifi_more", "lang"].iter().all(|id| l.checked.contains(*id)));
        assert!(!l.checked.contains("night"));
        assert!(["bluetooth", "bluetooth_icon", "bluetooth_name"].iter().all(|id| l.off.contains(*id)) && l.hidden.contains("bluetooth_more"), "the machine lacks it");
        assert_eq!(l.text.get("wifi_line").map(String::as_str), Some("office"));
        assert_eq!((l.value.get("brightness"), l.value.get("volume")), (Some(&0.7), Some(&0.4)));
        assert!(["brightness_note", "volume_note", "mute_icon", "lang_en_icon"].iter().all(|id| l.hidden.contains(*id)));
        assert_eq!(l.text.get("battery").map(String::as_str), Some("76%"));
        let (x, y) = c(at("night"));
        assert!(!hover_keys(&q, 1280, 28, x, y).is_empty(), "the switch under the pointer lights");
        let (x, y) = c(at("bluetooth"));
        assert!(hover_keys(&q, 1280, 28, x, y).is_empty(), "one the machine lacks does not");
        // a VM: no backlight, no sound card, no battery, English, sound muted elsewhere
        let l = live(&Quick { volume: None, ..Quick::default() });
        assert!(["brightness", "volume", "mute_icon", "battery", "battery_icon", "lang_icon"].iter().all(|id| l.hidden.contains(*id)));
        assert!(l.off.contains("bright_icon") && l.off.contains("sound_icon"));
        let l = live(&Quick { volume: Some((40, true)), ..Quick::default() });
        assert!(l.hidden.contains("sound_icon") && !l.hidden.contains("mute_icon") && l.value.get("volume") == Some(&0.0), "muted");
    }

    /// Each switch's words, and the ones the machine lacks dimmed.
    #[test]
    fn what_the_switches_say() {
        let q = Quick { wifi: Some((true, "office".into())), thai: true, layout: "เกษมณี".into(), ..Quick::default() };
        assert_eq!(q.state(Tile::Wifi), (true, true, "office".into()));
        assert_eq!(q.state(Tile::Bluetooth), (false, false, "ไม่มีบลูทูธ".into()));
        // Bluetooth on, with what it is connected to; on with nothing; off (or blocked by the airplane switch)
        let bt = |on: bool, with: &str| Quick { bluetooth: Some((on, with.into())), ..Quick::default() }.state(Tile::Bluetooth);
        assert_eq!(bt(true, "แป้นพิมพ์ Phai"), (true, true, "แป้นพิมพ์ Phai".into()));
        assert_eq!(bt(true, ""), (true, true, "เปิดอยู่".into()));
        assert_eq!(bt(false, "ignored"), (false, true, "ปิดอยู่".into()));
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
        // no rfkill: a Wi-Fi card alone is enough for the switch, and with no radio there is none
        assert_eq!(airplane_by_hand(None, Some(true), None), Some(false));
        assert_eq!(airplane_by_hand(None, Some(false), None), Some(false), "Wi-Fi turned off alone is not the mode");
        assert_eq!(airplane_by_hand(Some((true, false)), Some(false), Some(false)), Some(true));
        assert_eq!(airplane_by_hand(None, None, None), None);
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
