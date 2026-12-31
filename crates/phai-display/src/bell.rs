//! Bell (ระฆังแจ้งเตือน): what the machine told, kept until the person has read it (the owner, 2026-12-31: "เราต้องมี ระฆังแจ้งเตือนด้วย
//! ไหม อาจจะแจ้งเตือนเช่น update อะไรแบบนี้"). A toast and มีรุ่นใหม่'s card are gone when they go; here is where to look back. Phai
//! Studio made this file once; it is yours. The forms are in bell_ui.rs, bell_row_ui.rs and bell_day_ui.rs, which Phai Studio writes
//! from bell.phf (the panel), bell_row.phf (a notice) and bell_day.phf (a day).
//!
//! - Told here: a new version, a drive plugged in or in trouble, the battery low, the disk nearly full, a server whose backups
//!   stopped. Not told: what answers a person's own press (a picture saved), which the toast says at once and is done with.
//! - The bell on the top bar has a red dot while something is unread; opening the panel reads it all.
//! - ห้ามรบกวน: nothing comes up over the work, all of it still goes in here. A battery nearly empty comes up all the same.
//! - Each person's own (`~/.local/state/phai/notices`, written with their rights), [`MOST`] at the most and none older than
//!   [`OLDEST`]; nothing of it shows on the lock screen.
//! - The file is the person's, so a program of theirs could write in it: what is read back is words to show and a kind this file
//!   knows, never something to run, and only the machine itself makes a notice come up over the work.

use crate::bell_day_ui::FORM as DAY;
use crate::bell_row_ui::FORM as ROW;
use crate::bell_ui::{BellEvents, FORM};
use crate::canvas::Rect;
use crate::shell;
use phai_surface::{Live, Painter, Springs};

/// The form's events (none: main.rs handles a press by [`Bell::press`]).
#[derive(Default)]
pub struct Events {}

impl BellEvents for Events {}

/// The most notices kept, and how old one may be: a machine that is never turned off keeps no more.
pub const MOST: usize = 60;
pub const OLDEST: i64 = 30 * 86_400;
/// The most read of the file (60 notices of the longest words are under half of it).
pub const FILE_MOST: u64 = 128 * 1024;

/// What a notice is of: its icon, its colour, its buttons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A new version of Phai OS, by its number.
    Update(String),
    Drive,
    /// A drive that could not be opened, or was pulled out while it was written.
    DriveTrouble,
    Battery,
    DiskFull,
    /// The server's nightly backups stopped.
    Backup,
}

impl Kind {
    fn key(&self) -> &'static str {
        match self {
            Kind::Update(_) => "update",
            Kind::Drive => "drive",
            Kind::DriveTrouble => "drive-trouble",
            Kind::Battery => "battery",
            Kind::DiskFull => "disk-full",
            Kind::Backup => "backup",
        }
    }

    fn of(key: &str, more: &str) -> Option<Kind> {
        Some(match key {
            "update" => Kind::Update(more.to_string()),
            "drive" => Kind::Drive,
            "drive-trouble" => Kind::DriveTrouble,
            "battery" => Kind::Battery,
            "disk-full" => Kind::DiskFull,
            "backup" => Kind::Backup,
            _ => return None,
        })
    }

    fn look(&self) -> (&'static str, &'static str) {
        match self {
            Kind::Update(_) => ("update", "tile tile-green"),
            Kind::Drive => ("usb", "tile tile-green"),
            Kind::DriveTrouble => ("usb", "tile tile-orange"),
            Kind::Battery => ("battery-low", "tile tile-orange"),
            Kind::DiskFull => ("disk", "tile tile-orange"),
            Kind::Backup => ("backup", "tile tile-orange"),
        }
    }

    /// Of these only the newest says anything: a second one takes the first one's place.
    fn alone(&self) -> bool {
        matches!(self, Kind::Update(_) | Kind::Battery | Kind::DiskFull | Kind::Backup)
    }
}

/// One thing told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// Seconds since 1970.
    pub at: i64,
    pub kind: Kind,
    pub title: String,
    pub line: String,
    pub read: bool,
}

/// The bell: its notices, the newest first, and the panel.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bell {
    pub notices: Vec<Notice>,
    pub quiet: bool,
    pub open: bool,
    /// The first notice shown.
    pub top: usize,
}

/// What a press in the panel chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Clear,
    Quiet,
    /// The first button of a notice (ดูว่ามีอะไรใหม่, เปิดหน้าสำรอง), by its place in the list.
    Go(usize),
    Later(usize),
    /// The panel, on nothing.
    Panel,
}

/// Words fit to keep: one line, no control characters, not endless.
fn one_line(s: &str, most: usize) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).take(most).collect::<String>().trim().to_string()
}

impl Bell {
    /// Something to tell at `now`.
    pub fn tell(&mut self, now: i64, kind: Kind, title: &str, line: &str) {
        let n = Notice { at: now, kind, title: one_line(title, 120), line: one_line(line, 160), read: self.open };
        // the same said again (a stick put in and out): once, with the newer time
        self.notices.retain(|o| !(o.kind.key() == n.kind.key() && (n.kind.alone() || (&o.title, &o.line) == (&n.title, &n.line))));
        self.notices.insert(0, n);
        self.tidy(now);
    }

    /// Whether version `v` has been told already (it is asked for every six hours).
    pub fn told(&self, v: &str) -> bool {
        self.notices.iter().any(|n| n.kind == Kind::Update(v.to_string()))
    }

    /// A new version put off, or not there any more (installed): its notice goes.
    pub fn no_update(&mut self) -> bool {
        self.drop_kind("update")
    }

    /// What was wrong is right again.
    pub fn over(&mut self, kind: &Kind) -> bool {
        self.drop_kind(kind.key())
    }

    fn drop_kind(&mut self, key: &str) -> bool {
        let n = self.notices.len();
        self.notices.retain(|o| o.kind.key() != key);
        self.top = self.top.min(self.notices.len().saturating_sub(1));
        n != self.notices.len()
    }

    fn tidy(&mut self, now: i64) {
        // one from the future (the clock was wrong when it came) stays: it goes when the list is full
        self.notices.retain(|n| now.saturating_sub(n.at) <= OLDEST);
        self.notices.truncate(MOST);
        self.top = self.top.min(self.notices.len().saturating_sub(1));
    }

    /// Something unread: the dot.
    pub fn unread(&self) -> bool {
        self.notices.iter().any(|n| !n.read)
    }

    /// The panel opened: all of it is read. Whether anything changed (to be written down).
    pub fn show(&mut self) -> bool {
        self.open = true;
        self.top = 0;
        let was = self.unread();
        self.notices.iter_mut().for_each(|n| n.read = true);
        was
    }

    pub fn clear(&mut self) {
        self.notices.clear();
        self.top = 0;
    }

    /// The file's words: a line of what it is, then a notice a line, its parts between tabs.
    pub fn text(&self) -> String {
        let mut t = format!("phai-notices 1 {}\n", if self.quiet { "quiet" } else { "open" });
        for n in &self.notices {
            let more = if let Kind::Update(v) = &n.kind { v.as_str() } else { "" };
            t.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{}\n", n.at, n.kind.key(), more, if n.read { "read" } else { "new" }, n.title, n.line));
        }
        t
    }

    /// Read back; a line that is not one of ours is passed over, and a file that is not ours is an empty bell.
    pub fn parse(text: &str, now: i64) -> Bell {
        let mut lines = text.lines();
        let Some(head) = lines.next().and_then(|l| l.strip_prefix("phai-notices 1 ")) else { return Bell::default() };
        let mut b = Bell { quiet: head == "quiet", ..Bell::default() };
        for l in lines.take(MOST) {
            let p: Vec<&str> = l.split('\t').collect();
            let [at, key, more, read, title, line] = p[..] else { continue };
            // a version is digits and dots, as update_card reads it
            let more = if more.len() <= 40 && more.bytes().all(|c| c.is_ascii_digit() || c == b'.') { more } else { continue };
            let (Ok(at), Some(kind)) = (at.parse(), Kind::of(key, more)) else { continue };
            b.notices.push(Notice { at, kind, title: one_line(title, 120), line: one_line(line, 160), read: read == "read" });
        }
        b.tidy(now);
        b
    }
}

/// The buttons a notice has.
fn buttons(k: &Kind, en: bool) -> Option<(&'static str, Option<&'static str>)> {
    match k {
        Kind::Update(_) => Some(if en { ("What's new", Some("Later")) } else { ("ดูว่ามีอะไรใหม่", Some("ไว้ทีหลัง")) }),
        Kind::Backup => Some((if en { "Open backups" } else { "เปิดหน้าสำรอง" }, None)),
        _ => None,
    }
}

const HEAD: i32 = 46;
const FOOT: i32 = 42;
const DAY_H: i32 = 24;
const PLAIN_H: i32 = 56;
const EMPTY_H: i32 = 100;

/// What stands in the panel between its head and its foot.
#[derive(Debug, Clone, PartialEq)]
enum Item {
    Day(String),
    Notice(usize),
}

/// The day of `at` as it is said on `now`'s day.
fn day_words(at: i64, now: i64, en: bool) -> String {
    let d = |t: i64| {
        let w = shell::when(t);
        (w.year, w.month, w.day)
    };
    match d(at) {
        x if x == d(now) => if en { "Today" } else { "วันนี้" }.into(),
        x if x == d(now - 86_400) => if en { "Yesterday" } else { "เมื่อวาน" }.into(),
        _ => {
            let w = shell::when(at);
            // the clock's words without the time
            let c = if en { w.clock_en() } else { w.clock() };
            c.split("  ").next().unwrap_or("").to_string()
        }
    }
}

/// Everything laid out in the forms' units: the panel, and each thing in it.
struct Laid {
    panel: phai_surface::Rect,
    items: Vec<(Item, phai_surface::Rect)>,
}

fn zoom() -> f32 {
    shell::text_k()
}

fn on_screen(r: phai_surface::Rect) -> Rect {
    let n = |v: i32| (v as f32 * zoom()).round() as i32;
    Rect::new(n(r.x), n(r.y), n(r.right()) - n(r.x), n(r.bottom()) - n(r.y))
}

fn units(x: i32, y: i32) -> (i32, i32) {
    ((x as f32 / zoom()).floor() as i32, (y as f32 / zoom()).floor() as i32)
}

impl Bell {
    fn lay(&self, w: i32, h: i32, now: i64, en: bool) -> Laid {
        let k = zoom();
        let fw = FORM.size[0] as i32;
        // under the bar at the right, as การตั้งค่าด่วน; on a screen narrower than it, from the left edge
        let x = (((w - 8) as f32 / k).round() as i32 - fw).max(0);
        let y = ((shell::menubar_h() + 6) as f32 / k).round() as i32;
        // down to just above the dock, and never the whole of a tall screen
        let room = (((h - shell::BOTTOM - 8) as f32 / k) as i32 - y - HEAD - FOOT).clamp(DAY_H + 94, 560);
        let mut items = Vec::new();
        let (mut at, mut day) = (0, String::new());
        for (i, n) in self.notices.iter().enumerate().skip(self.top) {
            let d = day_words(n.at, now, en);
            let head = if d != day { DAY_H } else { 0 };
            let tall = if buttons(&n.kind, en).is_some() { ROW.size[1] as i32 } else { PLAIN_H };
            if at + head + tall > room {
                break;
            }
            if head > 0 {
                items.push((Item::Day(d.clone()), phai_surface::Rect::new(x, y + HEAD + at, fw, DAY_H)));
                day = d;
            }
            items.push((Item::Notice(i), phai_surface::Rect::new(x, y + HEAD + at + head, fw, tall)));
            at += head + tall;
        }
        let body = if self.notices.is_empty() { EMPTY_H } else { at };
        Laid { panel: phai_surface::Rect::new(x, y, fw, HEAD + body + FOOT), items }
    }

    /// The panel's place on the screen.
    pub fn area(&self, w: i32, h: i32, now: i64) -> Rect {
        on_screen(self.lay(w, h, now, english()).panel)
    }

    fn live(&self) -> Live {
        let mut live = Live { css: crate::bell_ui::sheet(), ..Live::default() };
        crate::bell_ui::set_language(&mut live, &phai_surface::words::language());
        if self.notices.is_empty() {
            live.hidden.insert("clear".into());
        } else {
            live.hidden.insert("none".into());
        }
        if self.quiet {
            live.checked.insert("quiet".into());
        }
        live
    }

    fn row(&self, i: usize, en: bool) -> Live {
        let n = &self.notices[i];
        let mut live = Live { css: crate::bell_row_ui::sheet(), ..Live::default() };
        let (icon, class) = n.kind.look();
        live.classes.insert("icon".into(), class.into());
        live.icons.insert("icon".into(), icon.into());
        let w = shell::when(n.at);
        for (id, t) in [("title", n.title.clone()), ("line", n.line.clone()), ("time", format!("{:02}:{:02}", w.hour, w.minute))] {
            live.text.insert(id.into(), t);
        }
        let (go, later) = buttons(&n.kind, en).map_or((None, None), |(a, b)| (Some(a), b));
        for (id, t) in [("go", go), ("later", later)] {
            match t {
                Some(t) => {
                    live.text.insert(id.into(), t.into());
                }
                None => {
                    live.hidden.insert(id.into());
                }
            }
        }
        live
    }

    /// The panel drawn on a screen `w` by `h`, what is under the pointer lit by `springs`.
    pub fn draw(&self, p: &mut dyn Painter, w: i32, h: i32, now: i64, pointer: (i32, i32), springs: Option<&Springs>) {
        let en = english();
        let l = self.lay(w, h, now, en);
        let (px, py) = units(pointer.0, pointer.1);
        let mut p = phai_surface::Scaled { inner: p, scale: zoom() };
        shell::words_at_own_size(|| {
            phai_surface::draw(&mut p, &FORM, l.panel, &self.live(), springs);
            for (item, r) in &l.items {
                match item {
                    Item::Day(d) => {
                        let mut live = Live { css: crate::bell_day_ui::sheet(), ..Live::default() };
                        live.text.insert("day".into(), d.clone());
                        phai_surface::draw(&mut p, &DAY, *r, &live, None);
                    }
                    // every notice is the same form: only the one under the pointer lights
                    Item::Notice(i) => phai_surface::draw(&mut p, &ROW, *r, &self.row(*i, en), springs.filter(|_| r.contains(px, py))),
                }
            }
        });
    }

    /// What a press at (x, y) chose; None: off the panel.
    pub fn press(&self, w: i32, h: i32, now: i64, x: i32, y: i32) -> Option<Press> {
        let en = english();
        let l = self.lay(w, h, now, en);
        let (ux, uy) = units(x, y);
        if !l.panel.contains(ux, uy) {
            return None;
        }
        for (item, r) in &l.items {
            if let (Item::Notice(i), true) = (item, r.contains(ux, uy)) {
                return Some(match ROW.hit(*r, &self.row(*i, en), ux, uy).map(|c| c.id) {
                    Some("go") => Press::Go(*i),
                    Some("later") => Press::Later(*i),
                    _ => Press::Panel,
                });
            }
        }
        // of any kind: the switch is no button
        Some(match FORM.hit_any(l.panel, &self.live(), ux, uy).map(|c| c.id) {
            Some("clear") => Press::Clear,
            Some("quiet" | "quiet_name") => Press::Quiet,
            _ => Press::Panel,
        })
    }

    /// The springs to light for the pointer at (x, y).
    pub fn hover_keys(&self, w: i32, h: i32, now: i64, x: i32, y: i32) -> Vec<String> {
        let en = english();
        let l = self.lay(w, h, now, en);
        let (ux, uy) = units(x, y);
        match l.items.iter().find(|(i, r)| matches!(i, Item::Notice(_)) && r.contains(ux, uy)) {
            Some((Item::Notice(i), r)) => ROW.hover_keys(*r, &self.row(*i, en), ux, uy),
            _ => FORM.hover_keys(l.panel, &self.live(), ux, uy),
        }
    }

    /// The wheel over the panel, a notice a notch; it stops when the last one shows.
    pub fn wheel(&mut self, w: i32, h: i32, now: i64, notches: i32) -> bool {
        let was = self.top;
        for _ in 0..notches.unsigned_abs().min(MOST as u32) {
            if notches < 0 {
                self.top = self.top.saturating_sub(1);
            } else {
                let last = self.lay(w, h, now, english()).items.iter().rev().find_map(|(i, _)| if let Item::Notice(i) = i { Some(*i) } else { None });
                if last.is_some_and(|i| i + 1 < self.notices.len()) {
                    self.top += 1;
                }
            }
        }
        was != self.top
    }
}

fn english() -> bool {
    phai_surface::words::language() == "en"
}

/// The machine's disk: when to say it is nearly full, and when that is over.
#[derive(Debug, Default, Clone, Copy)]
pub struct Full(bool);

/// Under this much free, and under a twentieth of the disk (a small disk is not always full, nor a large one never).
const FREE: u64 = 10_000_000_000;

impl Full {
    /// `Some(true)`: it has just become nearly full. `Some(false)`: there is room again. `space`: all of it, and what is free.
    pub fn look(&mut self, (all, free): (u64, u64)) -> Option<bool> {
        if all == 0 {
            return None;
        }
        // said once, and again only after there was clearly more room: a disk at the edge does not ring all day
        let now = if self.0 { free < FREE / 4 * 5 && free < all / 16 } else { free < FREE && free < all / 20 };
        (now != self.0).then(|| {
            self.0 = now;
            now
        })
    }
}

/// How long the nightly backups have stopped, in whole days, by the newest one's time; None: they go on, or there never was one.
pub fn backups_stopped(newest: Option<i64>, now: i64) -> Option<i64> {
    // a night missed while the machine was off is made up for in the morning (phai-cron): two whole days are not
    newest.map(|t| now.saturating_sub(t) / 86_400).filter(|d| *d >= 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_704_000; // 2026-12-31 08:00 UTC, 15:00 in Thailand

    fn bell(n: usize) -> Bell {
        let mut b = Bell::default();
        for i in 0..n {
            b.tell(NOW - (n - i) as i64 * 7200, Kind::Drive, &format!("เสียบแท่งที่ {i} แล้ว"), "62 GB");
        }
        b
    }

    fn update(b: &mut Bell, v: &str) {
        b.tell(NOW, Kind::Update(v.into()), &format!("มีรุ่นใหม่ {v}"), "ก · ข");
    }

    #[test]
    fn told_once_read_once_and_never_without_end() {
        let mut b = bell(2);
        assert!(b.unread() && b.show() && !b.unread() && !b.show(), "opened: all of it is read, written down once");
        b.tell(NOW, Kind::Drive, "เสียบอีกแท่งแล้ว", "");
        assert!(!b.unread(), "told while the panel is open: it is seen");
        b.open = false;
        // the same stick again: one line, its time the newer
        let same = b.notices.len();
        b.tell(NOW + 5, Kind::Drive, "เสียบอีกแท่งแล้ว", "");
        assert_eq!((b.notices.len(), b.notices[0].at, b.unread()), (same, NOW + 5, true));
        // a newer version takes the older one's place
        update(&mut b, "1.0.1");
        update(&mut b, "1.0.2");
        assert!(!b.told("1.0.1") && b.told("1.0.2"));
        assert_eq!(b.notices.iter().filter(|n| matches!(n.kind, Kind::Update(_))).count(), 1);
        assert!(b.no_update() && !b.no_update() && !b.told("1.0.2"));
        // thousands: the newest sixty
        for i in 0..5000 {
            b.tell(NOW + i, Kind::DriveTrouble, &format!("เรื่องที่ {i}"), "");
        }
        assert_eq!((b.notices.len(), b.notices[0].title.as_str()), (MOST, "เรื่องที่ 4999"));
        // a month later
        b.tell(NOW + OLDEST + 9000, Kind::Battery, "แบตเตอรี่เหลือ 10%", "");
        assert_eq!(b.notices.len(), 1);
        b.clear();
        assert!(b.notices.is_empty() && !b.unread());
    }

    #[test]
    fn what_is_written_is_read_back_and_a_strange_file_is_not() {
        let mut b = bell(3);
        b.show();
        b.open = false;
        b.quiet = true;
        update(&mut b, "1.0.1");
        b.tell(NOW, Kind::Backup, "ไม่ได้\tสำรอง\nข้อมูล\x1b[2J", &"ย".repeat(900));
        assert_eq!(b.notices[0].title, "ไม่ได้ สำรอง ข้อมูล [2J");
        assert_eq!(b.notices[0].line.chars().count(), 160);
        assert_eq!(Bell::parse(&b.text(), NOW), b);
        for bad in ["", "\n\n", "hello", "phai-notices 2 open\n1\tdrive\t\tnew\tก\tข"] {
            assert_eq!(Bell::parse(bad, NOW), Bell::default(), "{bad:?}");
        }
        let odd = format!("phai-notices 1 open\n\nx\tdrive\t\tnew\tก\tข\n{NOW}\trun-this\t\tnew\tก\tข\n{NOW}\tupdate\t1.0;reboot\tnew\tก\tข\n{NOW}\tdrive\t\tnew\tก\n{NOW}\tdrive\t\tnew\tก\tข\n");
        assert_eq!(Bell::parse(&odd, NOW).notices.len(), 1, "only the one that is whole");
        let endless = format!("phai-notices 1 open\n{}", format!("{NOW}\tdrive\t\tnew\tก\tข\n").repeat(9000));
        assert!(Bell::parse(&endless, NOW).notices.len() <= MOST);
        assert!(Bell::parse(&bell(MOST).text(), i64::MAX).notices.is_empty(), "a clock that is wrong breaks nothing");
        assert_eq!(Bell::parse(&bell(3).text(), i64::MIN).notices.len(), 3);
    }

    /// Every button does its thing at every size of screen, and the panel never leaves it.
    #[test]
    fn the_panel_s_buttons_at_every_size() {
        let mut b = bell(30);
        update(&mut b, "1.0.1");
        for (w, h) in [(800, 600), (1366, 768), (1920, 1080), (3840, 2160)] {
            let a = b.area(w, h, NOW);
            assert!(a.x >= 0 && a.right() <= w && a.y >= shell::menubar_h() && a.bottom() <= h, "{w}x{h}: {a:?}");
            let l = b.lay(w, h, NOW, false);
            assert_eq!(l.items[0].0, Item::Day("วันนี้".into()));
            let (_, r) = &l.items[1];
            let live = b.row(0, false);
            let mid = |id: &str| {
                let i = ROW.controls.iter().position(|c| c.id == id).unwrap();
                let m = on_screen(ROW.layout_live(*r, &live)[i]);
                (m.x + m.w / 2, m.y + m.h / 2)
            };
            for (id, want) in [("go", Press::Go(0)), ("later", Press::Later(0)), ("title", Press::Panel)] {
                let (x, y) = mid(id);
                assert_eq!(b.press(w, h, NOW, x, y), Some(want), "{id} at {w}");
            }
            for (id, want) in [("clear", Press::Clear), ("quiet", Press::Quiet)] {
                let m = on_screen(FORM.rect(l.panel, id).unwrap());
                assert_eq!(b.press(w, h, NOW, m.x + m.w / 2, m.y + m.h / 2), Some(want), "{id} at {w}");
            }
            assert_eq!(b.press(w, h, NOW, a.x - 3, a.y + 5), None);
        }
        let none = Bell::default();
        assert_eq!(none.lay(1280, 800, NOW, false).items, vec![]);
        let l = none.lay(1280, 800, NOW, false);
        let m = on_screen(FORM.rect(l.panel, "clear").unwrap());
        assert_eq!(none.press(1280, 800, NOW, m.x + 5, m.y + 5), Some(Press::Panel), "nothing to clear: no button");
    }

    /// The wheel reaches the last notice and stops there, and comes back to the first.
    #[test]
    fn the_wheel_reaches_the_last() {
        let mut b = bell(30);
        let shown = |b: &Bell| b.lay(1366, 768, NOW, false).items.iter().filter_map(|(i, _)| if let Item::Notice(i) = i { Some(*i) } else { None }).collect::<Vec<_>>();
        assert_eq!(shown(&b)[0], 0);
        assert!(shown(&b).len() < 30);
        assert!(b.wheel(1366, 768, NOW, i32::MAX));
        assert_eq!(*shown(&b).last().unwrap(), 29);
        assert!(!b.wheel(1366, 768, NOW, 1));
        assert!(b.wheel(1366, 768, NOW, i32::MIN));
        assert_eq!(b.top, 0);
        b.top = 29;
        b.notices.truncate(3);
        b.tidy(NOW);
        assert!(b.top < 3);
    }

    #[test]
    fn the_days_are_the_machine_s() {
        assert_eq!(day_words(NOW, NOW, false), "วันนี้");
        assert_eq!(day_words(NOW - 86_400, NOW, false), "เมื่อวาน");
        assert_eq!(day_words(NOW - 86_400, NOW, true), "Yesterday");
        let before = day_words(NOW - 5 * 86_400, NOW, false);
        assert!(before.contains("26") && !before.contains(':'), "{before}");
    }

    #[test]
    fn the_disk_and_the_backups_are_said_once() {
        const G: u64 = 1_000_000_000;
        let mut f = Full::default();
        assert_eq!(f.look((0, 0)), None);
        assert_eq!((f.look((500 * G, 30 * G)), f.look((500 * G, 9 * G)), f.look((500 * G, 8 * G))), (None, Some(true), None));
        assert_eq!((f.look((500 * G, 11 * G)), f.look((500 * G, 9 * G))), (None, None), "at the edge it does not ring again");
        assert_eq!(f.look((500 * G, 40 * G)), Some(false));
        assert_eq!(Full::default().look((16 * G, 3 * G)), None, "a small disk with a fifth free");
        assert_eq!(backups_stopped(None, NOW), None, "never one: not a server that keeps them");
        assert_eq!(backups_stopped(Some(NOW - 30 * 3600), NOW), None);
        assert_eq!(backups_stopped(Some(NOW - 3 * 86_400), NOW), Some(3));
        assert_eq!(backups_stopped(Some(NOW + 86_400), NOW), None);
    }

    /// No words of a button wrap or run out of it, in either language.
    #[test]
    fn every_button_has_its_words_on_one_line() {
        for (k, en) in [(Kind::Update("1".into()), false), (Kind::Update("1".into()), true), (Kind::Backup, false), (Kind::Backup, true)] {
            let (a, b) = buttons(&k, en).unwrap();
            for (id, t) in [("go", Some(a)), ("later", b)] {
                let Some(t) = t else { continue };
                let w = ROW.get(id).unwrap().bounds[2];
                // Thai marks take no width; a letter is at most 9 at the buttons' size
                let letters = t.chars().filter(|c| !matches!(*c as u32, 0xE31 | 0xE34..=0xE3A | 0xE47..=0xE4E)).count() as i32;
                assert!(letters * 9 + 16 <= w as i32, "{t}: {letters} letters in {w}");
            }
        }
    }
}
