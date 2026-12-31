//! Topbar (แถบบนสุด): what its bar shows now. Phai Studio made this file once; it is yours.
//! The form itself is in topbar_ui.rs, which Phai Studio writes from topbar.phf.
//!
//! The bar was made in shell.rs's code first (`shell::menubar`, `shell::tabs` and their drawing);
//! it is now the form's panel of class `menubar top`, laid out and drawn by phai-surface (the
//! owner, 2026-12-08: "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด"). This file says what is there:
//! the clock's words, the battery's and the sound's words, icons and levels, the language, the
//! windows as tabs, what is hidden (no battery, no drives; the installer's bar); main.rs carries
//! out what is clicked.

use crate::canvas::Rect;
use crate::shell::{self, Owner, When};
use crate::topbar_ui::FORM;
use phai_surface::menu::{self, Bar, BarTab};
use phai_surface::Live;

/// The bar's id in the form (topbar.phf).
pub const ID: &str = "bar";

/// What the bar shows: the machine's state now.
#[derive(Debug, Clone, Default)]
pub struct Status {
    /// The open windows, in the order they were opened ([`tabs`]).
    pub tabs: Vec<BarTab>,
    /// Installing from the CD: ไผ่, the language and the clock alone, nothing to open.
    pub installing: bool,
    /// The program panel is open: ไผ่ lit.
    pub programs_open: bool,
    /// Typing Thai (ก) or English (A), and Caps Lock (a line under the A).
    pub thai: bool,
    pub caps: bool,
    /// The clock's words ([`clock`]).
    pub clock: String,
    /// The sound's level and whether it is muted; None: no sound.
    pub volume: Option<(u8, bool)>,
    /// The battery; None: none (a desktop computer).
    pub battery: Option<phai_sys::Battery>,
    /// Drives the person plugged in: a button to take them off.
    pub drives: usize,
    /// Something the machine told is unread: a dot on the bell (bell.rs).
    pub unread: bool,
    /// The bell's panel is open: the bell lit.
    pub bell_open: bool,
}

/// The clock's words in the language the desktop shows: `อา. 6 ธ.ค.  14:05`, or `Sun 6 Dec  14:05` in
/// English (the owner, 2026-12-21: after English is chosen, the menu bar is English too).
pub fn clock(w: &When) -> String {
    clock_in(w, phai_surface::words::language() == "en")
}

/// [`clock`] in English (`en`) or Thai.
pub fn clock_in(w: &When, en: bool) -> String {
    if en {
        w.clock_en()
    } else {
        w.clock()
    }
}

/// The open windows as tabs: the program's name and icon when Phai knows it (ไฟล์ไผ่, a tab being short: the whole
/// name `ไฟล์ไผ่ · Phai Files` is the dock's and the menu bar's; not
/// "File System - Thunar"), else the window's title; `tab<k>` the k-th.
pub fn tabs(tasks: &[shell::Task]) -> Vec<BarTab> {
    tasks
        .iter()
        .enumerate()
        .map(|(k, t)| {
            let (words, icon) = match &t.owner {
                Owner::App(j) => (shell::apps()[*j].name().to_string(), shell::apps()[*j].icon.to_string()),
                Owner::Other(id) => (t.title.to_string(), shell::own_icon(id).to_string()),
            };
            BarTab { name: format!("tab{k}"), words, icon, front: t.active, faint: t.minimized }
        })
        .collect()
}

/// The words of the bar's first title, which opens the Phai menu: the edition this machine is, as
/// a short place names it (the owner, 2026-12-10: Thai first; not the bare "ไผ่").
pub fn edition(english: bool) -> &'static str {
    match (shell::server(), english) {
        (true, false) => "เซิร์ฟเวอร์ไผ่",
        (true, true) => "Phai Server",
        (false, false) => "เดสก์ท็อปไผ่",
        (false, true) => "Phai Desktop",
    }
}

/// The k-th window's tab from its name (`tab3`: 3).
pub fn tab_of(name: &str) -> Option<usize> {
    name.strip_prefix("tab").and_then(|k| k.parse().ok())
}

/// The form's state for `s`: the words of the clock, battery and sound, their icons by level,
/// the language, what is lit, faint, warning, hidden, and the windows.
pub fn live(s: &Status) -> Live {
    live_in(s, &phai_surface::words::language())
}

/// [`live`] in the language `lang` (`en`; empty or `th`: Thai).
pub fn live_in(s: &Status, lang: &str) -> Live {
    let mut live = Live { css: crate::topbar_ui::sheet(), ..Live::default() };
    // in the language the desktop shows (desktop.conf's `language`, or the one chosen on the installer's
    // first page; topbar.en.phs, Phai Studio): the bar's words in it (ไผ่ is Phai), the program's own put in them below
    crate::topbar_ui::set_language(&mut live, lang);
    let own = FORM.get(ID).map(|c| c.text.to_string()).unwrap_or_default();
    let mut text = live.words.and_then(|t| phai_surface::words::find(t, "bar.Text")).filter(|t| !t.is_empty()).map_or(own, str::to_string);
    text = menu::set_bar_words(&text, "start", edition(lang == "en"));
    text = menu::set_bar_words(&text, "clock", &s.clock);
    text = menu::set_bar_icon(&text, "lang", if s.thai { "lang-th-16" } else { "lang-en-16" });
    let mut bar = Bar { text_k: shell::text_k(), ..Bar::default() };
    if s.programs_open {
        bar.on.push("start".into());
    }
    if s.caps && !s.thai {
        bar.under.push("lang".into());
    }
    match s.battery.filter(|_| !s.installing) {
        Some(b) => {
            let low = b.percent <= 20 && !b.plugged;
            let words = if b.charging { format!("{}% {}", b.percent, if lang == "en" { "charging" } else { "ชาร์จ" }) } else { format!("{}%", b.percent) };
            text = menu::set_bar_words(&text, "battery", &words);
            let icon = if b.charging {
                "battery-charge-16"
            } else if low {
                bar.warn.push("battery".into());
                "battery-low-16"
            } else {
                bar.levels.push(("battery".into(), b.percent.min(100) as f32 / 100.0));
                "battery-16"
            };
            text = menu::set_bar_icon(&text, "battery", icon);
        }
        None => bar.hidden.push("battery".into()),
    }
    match s.volume.filter(|_| !s.installing) {
        Some((v, muted)) => {
            let icon = if muted {
                bar.faint.push("sound".into());
                "mute-16"
            } else {
                match v {
                    0 => "sound-0-16",
                    1..=33 => "sound-1-16",
                    34..=66 => "sound-16",
                    _ => "sound-3-16",
                }
            };
            text = menu::set_bar_icon(&text, "sound", icon);
            text = menu::set_bar_words(&text, "sound", &if muted { if lang == "en" { "Off" } else { "ปิด" }.to_string() } else { format!("{v}%") });
        }
        None => bar.hidden.push("sound".into()),
    }
    if s.drives == 0 || s.installing {
        bar.hidden.push("drive".into());
    } else {
        bar.ringed.push("drive".into());
    }
    if s.installing {
        bar.hidden.push("bell".into());
    } else {
        bar.tabs = s.tabs.clone();
        if s.unread {
            bar.dots.push("bell".into());
        }
        if s.bell_open {
            bar.on.push("bell".into());
        }
    }
    live.text.insert(ID.into(), text);
    live.bars.insert(ID.into(), bar);
    live
}

/// How far up the bar has gone: it hides with the dock while the window in front is maximized, and slides down when the
/// pointer rests at the screen's top edge (the owner, 2026-12-28: "พอเอาเม้าไปข้างบน และค่อยๆ เลื่อนลงมา จะดูดีกว่าไหมนะ").
static UP: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

pub fn up() -> i32 {
    UP.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_up(px: i32) {
    UP.store(px.max(0), std::sync::atomic::Ordering::Relaxed);
}

/// Where the form stands on a screen `w` wide: the whole width, the menu bar's height; higher while it hides.
pub fn area(w: i32) -> Rect {
    Rect::new(0, -up(), w, shell::menubar_h())
}

/// Where a maximized window's content begins, `top` being its place with the bar away and `up` how far the bar has gone: the
/// window goes down as the bar comes, so its title and its buttons are never under it.
pub fn pushed(top: i32, up: i32) -> i32 {
    top + (shell::menubar_h() - up).max(0)
}

/// What is at (x, y): a title's name (`start`, `drive`, `battery`, `sound`, `lang`, `clock`) or a
/// window's tab (`tab<k>`), and its place. None: not on a title or a tab.
pub fn hit(live: &Live, w: i32, x: i32, y: i32) -> Option<(String, Rect)> {
    FORM.bar_hit(shell::to_surface(area(w)), live, x, y).map(|(_, _, name, r)| (name, Rect::new(r.x, r.y, r.w, r.h)))
}

/// Title `name`'s place on a bar `w` wide as it stands with nothing open (ไผ่'s, under which the
/// Phai menu hangs).
pub fn place(w: i32, name: &str) -> Option<Rect> {
    let live = live(&Status::default());
    let titles = menu::bar_titles(&live.text[ID]);
    let i = titles.iter().position(|t| t.name == name)?;
    let r = shell::to_surface(area(w));
    let p = menu::bar_layout(r, &titles, &live.bars[ID]).titles[i]?;
    Some(Rect::new(p.x, p.y, p.w, p.h))
}

/// Title `name` drawn alone at its place (not lit), as the bar draws it: the Phai menu lays its
/// sheet over ไผ่'s place and draws ไผ่ again on it.
pub fn draw_title(p: &mut dyn phai_surface::Painter, live: &Live, w: i32, name: &str) {
    let titles = menu::bar_titles(live.text.get(ID).map(String::as_str).unwrap_or(""));
    let own = Bar::default();
    menu::draw_bar_title(p, shell::to_surface(area(w)), &titles, name, &live.theme, live.bars.get(ID).unwrap_or(&own));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(n: usize) -> Status {
        let tab = |k: usize| BarTab { name: format!("tab{k}"), words: format!("หน้าต่าง {k}"), icon: "folder".into(), front: k == 0, faint: false };
        Status {
            tabs: (0..n).map(tab).collect(),
            clock: "อา. 6 ธ.ค.  14:05".into(),
            volume: Some((40, false)),
            battery: Some(phai_sys::Battery { percent: 80, charging: false, plugged: false }),
            drives: 1,
            thai: true,
            ..Status::default()
        }
    }

    /// The bar in English has the titles and the icons it has in Thai, in their order: one written in one table alone would be missing.
    #[test]
    fn every_title_in_both_languages() {
        let en = include_str!("topbar.en.phs").lines().find_map(|l| l.strip_prefix("bar.Text = ")).unwrap().replace("\\n", "\n");
        let of = |t: &str| t.lines().map(|l| (l.split('|').next().unwrap_or("").trim().to_string(), l.split(['@', ' ']).find(|w| w.contains('-')).unwrap_or("").to_string())).collect::<Vec<_>>();
        let th = FORM.get(ID).unwrap().text;
        assert_eq!(of(&en), of(th));
        assert!(of(th).iter().any(|t| t.0 == "bell"));
        // what the program itself puts in it, too
        let s = Status { battery: Some(phai_sys::Battery { percent: 76, charging: true, plugged: true }), volume: Some((40, true)), ..status(0) };
        let words = |lang| live_in(&Status { clock: "12:00".into(), ..s.clone() }, lang).text[ID].clone();
        assert!(words("en").contains("76% charging") && words("en").contains("Off") && words("en").is_ascii(), "{}", words("en"));
        assert!(words("").contains("76% ชาร์จ") && words("").contains("ปิด"));
    }

    /// Every title and tab is reached by a click at its place; between them, nothing.
    #[test]
    fn a_click_names_the_title_or_the_window() {
        for w in [800, 1280, 1920, 3840] {
            let live = live(&status(5));
            for name in ["start", "drive", "battery", "sound", "lang", "bell", "clock"] {
                let titles = menu::bar_titles(&live.text[ID]);
                let i = titles.iter().position(|t| t.name == name).unwrap();
                let p = menu::bar_layout(shell::to_surface(area(w)), &titles, &live.bars[ID]);
                let r = p.titles[i].unwrap_or_else(|| panic!("{name} shown at {w}"));
                assert_eq!(hit(&live, w, r.x + r.w / 2, r.y + r.h / 2).map(|h| h.0), Some(name.to_string()), "{w}");
            }
            let p = menu::bar_layout(shell::to_surface(area(w)), &menu::bar_titles(&live.text[ID]), &live.bars[ID]);
            assert!(!p.tabs.is_empty(), "{w}");
            for (k, t) in p.tabs.iter().enumerate() {
                let (name, _) = hit(&live, w, t.x + 2, t.y + 2).unwrap();
                assert_eq!(tab_of(&name), Some(k));
            }
        }
    }

    /// The installer's bar: ไผ่, the language and the clock alone; no windows, battery, sound or
    /// drives. A desktop computer: no battery. No drives: no button.
    #[test]
    fn what_is_not_there_is_not_shown() {
        let mut s = status(3);
        s.installing = true;
        let l = live(&s);
        let b = &l.bars[ID];
        assert!(b.tabs.is_empty());
        for n in ["battery", "sound", "drive", "bell"] {
            assert!(b.hidden.iter().any(|h| h == n), "{n}");
        }
        // the bell: always there on the desktop, its dot only while something is unread
        let dots = |unread| live(&Status { unread, ..status(1) }).bars[ID].dots.clone();
        assert_eq!((dots(false), dots(true)), (vec![], vec!["bell".to_string()]));
        let mut s = status(0);
        s.battery = None;
        s.drives = 0;
        let b = &live(&s).bars[ID];
        assert!(b.hidden.contains(&"battery".to_string()) && b.hidden.contains(&"drive".to_string()));
        assert!(!b.hidden.contains(&"sound".to_string()));
    }

    /// The battery and sound by their level: low is amber with no level, charging says so, a
    /// muted sound is faint and says ปิด; Caps Lock underlines the A, not the ก.
    #[test]
    fn levels_and_states() {
        let t = |l: &Live, n: &str| menu::bar_titles(&l.text[ID]).into_iter().find(|t| t.name == n).unwrap();
        let mut s = status(0);
        let l = live(&s);
        assert_eq!((t(&l, "battery").icon.as_str(), t(&l, "battery").words.as_str()), ("battery-16", "80%"));
        assert_eq!(l.bars[ID].levels, vec![("battery".to_string(), 0.8)]);
        assert_eq!(t(&l, "clock").words, "อา. 6 ธ.ค.  14:05");
        assert_eq!(t(&l, "start").icon, "mark-18:own");
        // the edition by its own name, never the bare ไผ่ (the owner, 2026-12-10)
        assert!(t(&l, "start").words == edition(false) || t(&l, "start").words == edition(true), "{}", t(&l, "start").words);
        assert_eq!((edition(false).ends_with("ไผ่"), edition(true).starts_with("Phai ")), (true, true));
        s.battery = Some(phai_sys::Battery { percent: 15, charging: false, plugged: false });
        s.volume = Some((70, true));
        s.caps = true;
        let l = live(&s);
        assert_eq!(t(&l, "battery").icon, "battery-low-16");
        assert!(l.bars[ID].warn.contains(&"battery".to_string()) && l.bars[ID].levels.is_empty());
        assert_eq!((t(&l, "sound").icon.as_str(), t(&l, "sound").words.as_str()), ("mute-16", "ปิด"));
        assert!(l.bars[ID].faint.contains(&"sound".to_string()));
        assert!(l.bars[ID].under.is_empty(), "Thai: no Caps line");
        s.thai = false;
        s.battery = Some(phai_sys::Battery { percent: 50, charging: true, plugged: true });
        let l = live(&s);
        assert_eq!(t(&l, "lang").icon, "lang-en-16");
        assert!(l.bars[ID].under.contains(&"lang".to_string()));
        assert_eq!((t(&l, "battery").icon.as_str(), t(&l, "battery").words.as_str()), ("battery-charge-16", "50% ชาร์จ"));
    }

    /// The installer's bar after English is chosen on its first page (the owner, 2026-12-21): the edition's
    /// name and the clock in English, nothing Thai left in what it shows; Thai as before when Thai is chosen.
    #[test]
    fn the_installer_s_bar_speaks_the_language_chosen() {
        let w = phai_surface::when::When::from_unix_in(1_797_000_000, 7 * 3600);
        let thai = |t: &str| t.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c));
        for (lang, en) in [("en", true), ("", false), ("th", false)] {
            let mut s = Status { installing: true, thai: true, clock: clock_in(&w, en), ..Status::default() };
            s.battery = Some(phai_sys::Battery { percent: 80, charging: false, plugged: false });
            let l = live_in(&s, lang);
            let shown: Vec<String> = menu::bar_titles(&l.text[ID]).into_iter().filter(|t| !l.bars[ID].hidden.contains(&t.name)).map(|t| t.words).collect();
            assert!(shown.iter().any(|t| t.contains(edition(en))), "{lang}: {shown:?}");
            assert!(shown.iter().any(|t| *t == clock_in(&w, en)), "{lang}: {shown:?}");
            assert_eq!(shown.iter().any(|t| thai(t)), !en, "{lang}: {shown:?}");
        }
        assert!(clock_in(&w, true).is_ascii() && !clock_in(&w, false).is_ascii());
    }

    /// ไผ่'s place: at the bar's left, the Phai menu hangs from it.
    #[test]
    fn the_bamboo_is_at_the_left() {
        let r = place(1280, "start").unwrap();
        assert_eq!((r.x, r.y), (6, 3));
        assert!(r.w > 40 && r.bottom() <= shell::menubar_h());
    }
}
