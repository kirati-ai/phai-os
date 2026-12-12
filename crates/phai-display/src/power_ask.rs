//! ปิดเครื่องตอนนี้ไหม (PowerAsk): asked before the machine shuts down or restarts (the owner,
//! 2026-12-13: "ก่อนปิดเครื่อง ฉันอยากให้มี dialog ถามย้ำว่า ต้องการปิดจริงๆ หรือไม่ ก่อนจะปิดจริง").
//! Phai Studio made this file once; it is yours. The form itself is in power_ask_ui.rs, which Phai
//! Studio writes from power_ask.phf.
//!
//! What it says is what will be lost, not a bare "are you sure": on a person's computer the programs
//! still open; on a Server, that the office's services stop for everyone. It counts down and does it
//! by itself after [`COUNT`] seconds (someone who chose ปิดเครื่อง and walked away), but only when
//! nothing would be lost: never with a program open (its work may not be saved: phai-display cannot
//! know), never on a Server (it waits for a press). Escape or a press off the card cancels; Enter
//! does it. This file says the words and what a press chose; main.rs carries it out.

use crate::canvas::Rect;
use crate::power_ask_ui::{PowerAskEvents, FORM};
use crate::shell;
use phai_surface::{Live, Painter};
use std::time::{Duration, Instant};

/// The form's events (none: main.rs handles a press by [`hit`]).
#[derive(Default)]
pub struct PowerAsk {}

impl PowerAskEvents for PowerAsk {}

/// Seconds before it is done by itself, when nothing would be lost (as the Mac's 60).
pub const COUNT: u64 = 60;
/// The programs named on the card; the rest counted ("และอีก 3 โปรแกรม").
pub const NAMED: usize = 3;

/// What is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Shutdown,
    Restart,
}

/// The question on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub act: Act,
    /// The programs still open (their names as people read them), each once.
    pub open: Vec<String>,
    /// The machine is a Server: the office uses it.
    pub server: bool,
    /// When it was asked (the count starts here).
    pub since: Instant,
}

impl Ask {
    /// The question for `act`, with the programs `open` (names repeated or empty are left out).
    pub fn new(act: Act, open: &[String], server: bool, now: Instant) -> Ask {
        let mut names: Vec<String> = Vec::new();
        for n in open.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
            if !names.iter().any(|m| m == n) {
                names.push(n.to_string());
            }
        }
        Ask { act, open: names, server, since: now }
    }

    /// Whether it counts down: only when nothing would be lost.
    pub fn counts(&self) -> bool {
        !self.server && self.open.is_empty()
    }

    /// The seconds left at `now` (None: it does not count); 0 means do it now.
    pub fn left(&self, now: Instant) -> Option<u64> {
        self.counts().then(|| COUNT.saturating_sub(now.saturating_duration_since(self.since).as_secs()))
    }

    /// Whether the count has run out at `now`.
    pub fn due(&self, now: Instant) -> bool {
        self.left(now) == Some(0)
    }

    /// When the card must be drawn again (its count moves each second); None: it does not move.
    pub fn next_change(&self, now: Instant) -> Option<Instant> {
        let gone = now.saturating_duration_since(self.since);
        self.counts().then(|| self.since + Duration::from_secs(gone.as_secs() + 1))
    }
}

/// What a press chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// The act itself (ปิดเครื่อง, เริ่มใหม่).
    Go,
    /// ยกเลิก.
    Cancel,
    /// The card, not a button: nothing.
    Card,
    /// Off the card: cancels, as Escape does.
    Off,
}

/// Where the card stands on a screen `w` x `h`: in the middle across, a little above the middle down
/// (where the eye is), whole on a screen smaller than it (from its top left).
pub fn area(w: i32, h: i32) -> Rect {
    let (fw, fh) = (FORM.size[0], FORM.size[1]);
    Rect::new(((w - fw) / 2).max(0), ((h - fh) * 2 / 5).max(shell::menubar_h()).min((h - fh).max(0)), fw, fh)
}

/// The programs in a line: the first [`NAMED`], then how many more.
fn names(open: &[String], en: bool) -> String {
    let shown = open.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");
    match (open.len().saturating_sub(NAMED), en) {
        (0, _) => shown,
        (k, false) => format!("{shown} และอีก {k} โปรแกรม"),
        (1, true) => format!("{shown} and 1 more"),
        (k, true) => format!("{shown} and {k} more"),
    }
}

/// The words of the card for `a` at `now`, in Thai or English: (title, line, more, count, go);
/// an empty one is hidden. With nothing to save, the count is the second line (`more`).
pub fn words(a: &Ask, now: Instant, en: bool) -> [String; 5] {
    let title = match (a.act, en) {
        (Act::Shutdown, false) => "ปิดเครื่องตอนนี้ไหม",
        (Act::Shutdown, true) => "Shut down now?",
        (Act::Restart, false) => "เริ่มเครื่องใหม่ตอนนี้ไหม",
        (Act::Restart, true) => "Restart now?",
    };
    let go = match (a.act, en) {
        (Act::Shutdown, false) => "ปิดเครื่อง",
        (Act::Shutdown, true) => "Shut down",
        (Act::Restart, false) => "เริ่มใหม่",
        (Act::Restart, true) => "Restart",
    };
    let (line, more) = if a.server {
        if en {
            ("This server's shared folders, web and every service stop".to_string(), "No one in the office can use them until it is back".to_string())
        } else {
            ("แชร์ไฟล์ เว็บ และทุกบริการของเซิร์ฟเวอร์นี้จะหยุด".to_string(), "ทุกคนในสำนักงานใช้ไม่ได้จนกว่าเครื่องจะกลับมา".to_string())
        }
    } else if a.open.is_empty() {
        (if en { "No program is open" } else { "ไม่มีโปรแกรมเปิดค้างอยู่" }.to_string(), String::new())
    } else if en {
        (format!("Still open: {}", names(&a.open, true)), format!("Save your work first, then {}", go.to_lowercase()))
    } else {
        (format!("โปรแกรมที่ยังเปิดอยู่: {}", names(&a.open, false)), format!("บันทึกงานที่ค้างไว้ก่อน แล้วค่อยกด{go}"))
    };
    let count = match (a.left(now), a.act, en) {
        (None, ..) => String::new(),
        (Some(n), Act::Shutdown, false) => format!("จะปิดเองใน {n} วินาที"),
        (Some(n), Act::Restart, false) => format!("จะเริ่มใหม่เองใน {n} วินาที"),
        (Some(n), Act::Shutdown, true) => format!("Shutting down by itself in {n} seconds"),
        (Some(n), Act::Restart, true) => format!("Restarting by itself in {n} seconds"),
    };
    // nothing to save: the count stands in the second line, with no gap above it
    let (more, count) = if more.is_empty() { (count, String::new()) } else { (more, count) };
    [title.to_string(), line, more, count, go.to_string()]
}

/// The form's state for `a` at `now`.
pub fn live(a: &Ask, now: Instant) -> Live {
    let mut live = Live { css: crate::power_ask_ui::sheet(), ..Live::default() };
    let lang = phai_surface::words::language();
    crate::power_ask_ui::set_language(&mut live, &lang);
    let [title, line, more, count, go] = words(a, now, lang == "en");
    for (id, t) in [("title", title), ("line", line), ("more", more), ("count", count), ("go", go)] {
        if t.is_empty() {
            live.hidden.insert(id.into());
        } else {
            live.text.insert(id.into(), t);
        }
    }
    live
}

/// The card for `a` drawn on a screen `w` x `h`, its button under the pointer lit by `springs`.
pub fn draw(p: &mut dyn Painter, w: i32, h: i32, a: &Ask, now: Instant, springs: Option<&phai_surface::Springs>) {
    phai_surface::draw(p, &FORM, shell::to_surface(area(w, h)), &live(a, now), springs);
}

/// What a press at (x, y) chose.
pub fn hit(w: i32, h: i32, a: &Ask, x: i32, y: i32) -> Press {
    let r = area(w, h);
    if !r.contains(x, y) {
        return Press::Off;
    }
    match FORM.hit(shell::to_surface(r), &live(a, a.since), x, y).map(|c| c.id) {
        Some("go") => Press::Go,
        Some("cancel") => Press::Cancel,
        _ => Press::Card,
    }
}

/// The springs to light for the pointer at (x, y): the button under it.
pub fn hover_keys(w: i32, h: i32, a: &Ask, x: i32, y: i32) -> Vec<String> {
    FORM.hover_keys(shell::to_surface(area(w, h)), &live(a, a.since), x, y)
}

/// A button's place on the screen (the preview, the tests).
pub fn place(w: i32, h: i32, a: &Ask, id: &str) -> Option<Rect> {
    let i = FORM.controls.iter().position(|c| c.id == id)?;
    let r = FORM.layout_live(shell::to_surface(area(w, h)), &live(a, a.since))[i];
    Some(Rect::new(r.x, r.y, r.w, r.h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    /// It counts down only when nothing would be lost, and is due at 0, never before.
    #[test]
    fn it_counts_only_when_nothing_is_lost() {
        let t = Instant::now();
        let free = Ask::new(Act::Shutdown, &[], false, t);
        assert_eq!(free.left(t), Some(COUNT));
        assert_eq!(free.left(t + Duration::from_millis(59_999)), Some(1));
        assert!(!free.due(t + Duration::from_secs(COUNT - 1)) && free.due(t + Duration::from_secs(COUNT)));
        assert!(free.due(t + Duration::from_secs(10 * COUNT)), "long after: still due, not wrapped");
        assert_eq!(free.left(t - Duration::from_secs(5)), Some(COUNT), "a clock before it was asked");
        assert_eq!(free.next_change(t + Duration::from_millis(2500)), Some(t + Duration::from_secs(3)));
        let open = Ask::new(Act::Shutdown, &s(&["สมุดจด"]), false, t);
        assert_eq!(open.left(t + Duration::from_secs(1000)), None, "a program open: waits for a press");
        assert!(!open.due(t + Duration::from_secs(1000)) && open.next_change(t).is_none());
        let server = Ask::new(Act::Restart, &[], true, t);
        assert!(!server.counts() && !server.due(t + Duration::from_secs(1000)), "a Server waits for a press");
    }

    /// The words say what will be lost, in Thai and English, each act its own.
    #[test]
    fn the_words_say_what_is_lost() {
        let t = Instant::now();
        let [title, line, more, count, go] = words(&Ask::new(Act::Shutdown, &[], false, t), t + Duration::from_secs(3), false);
        assert_eq!((title.as_str(), line.as_str(), more.as_str(), count.as_str(), go.as_str()), ("ปิดเครื่องตอนนี้ไหม", "ไม่มีโปรแกรมเปิดค้างอยู่", "จะปิดเองใน 57 วินาที", "", "ปิดเครื่อง"));
        let w = words(&Ask::new(Act::Restart, &s(&["สมุดจด", "ไฟล์", "สมุดจด", " ", "เพลงไผ่", "ดูรูป", "เครื่องคิดเลข"]), false, t), t, false);
        assert_eq!(w[1], "โปรแกรมที่ยังเปิดอยู่: สมุดจด, ไฟล์, เพลงไผ่ และอีก 2 โปรแกรม", "each once, the rest counted");
        assert_eq!(w[2], "บันทึกงานที่ค้างไว้ก่อน แล้วค่อยกดเริ่มใหม่");
        assert!(w[3].is_empty() && w[4] == "เริ่มใหม่");
        let en = words(&Ask::new(Act::Shutdown, &s(&["Notes", "Files", "Music", "Pictures"]), false, t), t, true);
        assert_eq!((en[0].as_str(), en[1].as_str(), en[2].as_str()), ("Shut down now?", "Still open: Notes, Files, Music and 1 more", "Save your work first, then shut down"));
        let server = words(&Ask::new(Act::Shutdown, &s(&["สมุดจด"]), true, t), t, false);
        assert!(server[1].contains("ทุกบริการ") && server[2].contains("ทุกคนในสำนักงาน") && server[3].is_empty(), "{server:?}");
        let many: Vec<String> = (0..5000).map(|k| format!("โปรแกรม {k}")).collect();
        assert!(Ask::new(Act::Shutdown, &many, false, t).open.len() == 5000 && words(&Ask::new(Act::Shutdown, &many, false, t), t, false)[1].ends_with("และอีก 4997 โปรแกรม"));
    }

    /// Each button does its thing; the card elsewhere nothing; off it, cancel; on every screen.
    #[test]
    fn the_buttons_and_off_the_card() {
        let t = Instant::now();
        for a in [Ask::new(Act::Shutdown, &[], false, t), Ask::new(Act::Restart, &s(&["ไฟล์"]), true, t)] {
            for (w, h) in [(800, 600), (1280, 800), (3840, 2160), (300, 120)] {
                let r = area(w, h);
                assert!(r.x >= 0 && r.y >= 0, "{w}x{h}");
                if w >= r.w && h >= r.h + shell::menubar_h() {
                    assert!(r.right() <= w && r.bottom() <= h && r.y >= shell::menubar_h(), "whole on {w}x{h}");
                }
                for (id, want) in [("go", Press::Go), ("cancel", Press::Cancel)] {
                    let b = place(w, h, &a, id).unwrap();
                    assert_eq!(hit(w, h, &a, b.x + b.w / 2, b.y + b.h / 2), want, "{id} at {w}x{h}");
                }
                assert_eq!(hit(w, h, &a, r.x + 5, r.y + 5), Press::Card);
                if r.x > 0 {
                    assert_eq!(hit(w, h, &a, r.x - 5, r.y + 5), Press::Off);
                }
            }
        }
    }
}
