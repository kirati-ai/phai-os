// Copyright (c) 2026 Phai Family by Monrak Net (Kirati Kittikhun)
//! What a button that is only an icon says when the pointer rests on it: its name, then what a press brings (the owner,
//! 2026-12-28: "อยากให้มี tooltip บอกหน่อยว่ากดแล้ว ได้อะไร"). The top bar's titles and a window's lights; the program panel's own
//! are phai-surface's (`launcher::tip`), the dock's tiles say their program's name.

use crate::canvas::Rect;
use std::time::{Duration, Instant};

/// How long the pointer rests before the words come: a pointer passing by calls none.
pub const REST: Duration = Duration::from_millis(500);

/// The words for the place `name`: a title of the top bar, or a window's light (`close`, `maximize`, `restore`, `minimize`).
pub fn words(name: &str, english: bool) -> Option<&'static str> {
    Some(match (name, english) {
        ("start", false) => "เมนูไผ่\nตั้งค่า เกี่ยวกับเครื่องนี้ และปิดเครื่อง",
        ("start", true) => "Phai menu\nSettings, about this computer, shut down",
        ("lang", false) => "ภาษาแป้นพิมพ์\nกดเพื่อสลับไทยกับอังกฤษ",
        ("lang", true) => "Keyboard language\nSwitches Thai and English",
        ("sound", false) => "เสียง\nกดเพื่อเปิดการตั้งค่าด่วน หมุนล้อเมาส์เพื่อปรับดังเบา",
        ("sound", true) => "Sound\nOpens quick settings; the wheel changes the volume",
        ("battery", false) => "แบตเตอรี่\nกดเพื่อเปิดการตั้งค่าด่วน",
        ("battery", true) => "Battery\nOpens quick settings",
        ("bell", false) => "แจ้งเตือน (Win+N)\nเรื่องที่เครื่องบอก ดูย้อนหลังได้",
        ("bell", true) => "Notices (Win+N)\nWhat the computer told you, kept here",
        ("drive", false) => "ถอดไดรฟ์ USB\nกดแล้วรอข้อความบอก จึงดึงออกได้",
        ("drive", true) => "Eject the USB drive\nPull it out once the screen says so",
        ("close", false) => "ปิดหน้าต่าง",
        ("close", true) => "Close",
        ("maximize", false) => "ขยายเต็มจอ",
        ("maximize", true) => "Maximize",
        ("restore", false) => "กลับขนาดเดิม",
        ("restore", true) => "Restore",
        ("minimize", false) => "ย่อลง Dock",
        ("minimize", true) => "Minimize to the Dock",
        _ => return None,
    })
}

/// The tip on the screen, or the one about to come.
#[derive(Default)]
pub struct Tip {
    /// What the pointer rests on, its place, and since when; `None` for since: pressed, so it says no more until left.
    on: Option<(&'static str, Rect, Option<Instant>)>,
    shown: bool,
}

impl Tip {
    /// The pointer is on `on` now. True when what is drawn changes.
    pub fn step(&mut self, on: Option<(&'static str, Rect)>, pressed: bool, now: Instant) -> bool {
        let was = self.shown;
        match (on, &mut self.on) {
            (None, _) => (self.on, self.shown) = (None, false),
            (Some((w, r)), Some((ow, or, since))) if w == *ow && r == *or => {
                if pressed {
                    *since = None;
                }
                self.shown = since.is_some_and(|s| now.saturating_duration_since(s) >= REST);
            }
            (Some((w, r)), _) => {
                self.on = Some((w, r, (!pressed).then_some(now)));
                self.shown = false;
            }
        }
        was != self.shown
    }

    /// The words to draw, and the place they are for.
    pub fn now(&self) -> Option<(&'static str, Rect)> {
        self.on.filter(|_| self.shown).map(|(w, r, _)| (w, r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_after_a_rest_and_goes_with_a_press() {
        let (t0, ms) = (Instant::now(), Duration::from_millis);
        let (a, b) = (("ก", Rect::new(0, 0, 20, 20)), ("ข", Rect::new(20, 0, 20, 20)));
        let mut t = Tip::default();
        assert!(!t.step(Some(a), false, t0) && t.now().is_none());
        assert!(!t.step(Some(a), false, t0 + ms(400)));
        // on to the next: its own rest from the start
        assert!(!t.step(Some(b), false, t0 + ms(450)));
        assert!(!t.step(Some(b), false, t0 + ms(600)) && t.now().is_none());
        assert!(t.step(Some(b), false, t0 + ms(960)) && t.now() == Some(b));
        assert!(!t.step(Some(b), false, t0 + ms(970)), "nothing drawn again while it stands");
        // pressed: it goes, and does not come back while the pointer stays
        assert!(t.step(Some(b), true, t0 + ms(980)) && t.now().is_none());
        assert!(!t.step(Some(b), false, t0 + ms(5000)));
        assert!(!t.step(None, false, t0 + ms(5100)));
        assert!(!t.step(Some(b), false, t0 + ms(5200)));
        assert!(t.step(Some(b), false, t0 + ms(5800)));
        assert!(t.step(None, false, t0 + ms(5900)) && t.now().is_none());
        // its place moved (the bar slid): from the start
        assert!(!t.step(Some(a), false, t0) && !t.step(Some((a.0, b.1)), false, t0 + ms(900)));
    }

    #[test]
    fn both_languages_say_something() {
        for n in ["start", "lang", "sound", "battery", "drive", "bell", "close", "maximize", "restore", "minimize"] {
            let (th, en) = (words(n, false).unwrap(), words(n, true).unwrap());
            assert!(en.is_ascii() && !th.is_ascii(), "{n}");
            assert_eq!(th.lines().count(), en.lines().count(), "{n}");
        }
        assert_eq!(words("clock", false), None);
    }
}
