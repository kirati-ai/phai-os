//! UpdateCard (มีรุ่นใหม่): the machine looks for a new version by itself and says so in a card at the top
//! right; whether it is installed is the person's choice (the owner, 2026-12-19: "ให้มันคือ มี update ใหม่ เหมือน
//! windows เลยไม่ได้เหรอ แล้วแต่ใครจะติดตั้ง หรือไม่ติดตั้ง"). Phai Studio made this file once; it is yours. The form
//! itself is in update_card_ui.rs, which Phai Studio writes from update_card.phf.
//!
//! The looking is `phai-update look --brief`, run as the person, never by this program, which is root's
//! (docs/update-format.md 7); here are its answer read, when it is asked, and the card.

use crate::canvas::Rect;
use crate::shell;
use crate::update_card_ui::{UpdateCardEvents, FORM};
use phai_surface::{Live, Painter};
use std::time::{Duration, Instant};

/// The form's events (none: main.rs handles a press by [`hit`]).
#[derive(Default)]
pub struct UpdateCard {}

impl UpdateCardEvents for UpdateCard {}

/// The first look, this long after the person signed in (and up to a minute more, so an office's machines,
/// switched on together, do not all ask at once); then every so often; sooner after one that failed.
const FIRST: Duration = Duration::from_secs(90);
const EVERY: Duration = Duration::from_secs(6 * 3600);
const AGAIN: Duration = Duration::from_secs(3600);

/// When the next look is.
#[derive(Debug, Clone, Copy, Default)]
pub struct Clock(Option<Instant>);

impl Clock {
    /// Whether to look now. `may`: someone is at the desktop and the switch is on; while not, nothing is
    /// asked, and the wait starts over.
    pub fn due(&mut self, now: Instant, may: bool, spread: u64) -> bool {
        if !may {
            self.0 = None;
            return false;
        }
        let at = *self.0.get_or_insert(now + FIRST + Duration::from_secs(spread % 60));
        if now < at {
            return false;
        }
        self.0 = Some(now + EVERY);
        true
    }

    /// The look failed (no network): again in an hour.
    pub fn failed(&mut self, now: Instant) {
        self.0 = Some(now + AGAIN);
    }
}

/// A new version, as `phai-update look --brief` said it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct News {
    pub version: String,
    /// The person said ไว้ทีหลัง to this one lately: no card, the settings still say it.
    pub later: bool,
    /// What is new, the titles.
    pub titles: Vec<String>,
}

/// The answer read: the version, `new` or `later`, then a title a line; nothing for nothing new.
pub fn parse(text: &str) -> Option<News> {
    let mut l = text.lines().map(str::trim);
    let version = l.next().filter(|v| !v.is_empty() && v.len() <= 40 && v.bytes().all(|b| b.is_ascii_digit() || b == b'.'))?.to_string();
    let later = match l.next()? {
        "later" => true,
        "new" => false,
        _ => return None,
    };
    let titles = l.filter(|t| !t.is_empty()).take(20).map(|t| t.chars().filter(|c| !c.is_control()).take(120).collect()).collect();
    Some(News { version, later, titles })
}

/// What a press on the card chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// ดูและติดตั้ง: the software centre's update page.
    See,
    /// ไว้ทีหลัง.
    Later,
    /// The card, not a button.
    Card,
}

/// Where the card stands on a screen `w` wide: where notice.phf's does, under it when both show.
pub fn area(w: i32, notice: bool) -> Rect {
    let (fw, fh) = (FORM.size[0], FORM.size[1]);
    let top = if notice { crate::notice::area(w).bottom() + 10 } else { shell::menubar_h() + 10 };
    Rect::new((w - fw - 12).max(0), top, fw, fh)
}

/// The form's state: the version, and the first two things new in it, the second saying how many more there are.
pub fn live(n: &News) -> Live {
    let mut live = Live { css: crate::update_card_ui::sheet(), ..Live::default() };
    crate::update_card_ui::set_language(&mut live, &phai_surface::words::language());
    let en = live.english();
    live.text.insert("title".into(), format!("{} {}", if en { "New version" } else { "มีรุ่นใหม่" }, n.version));
    let t = |i: usize| n.titles.get(i).cloned().unwrap_or_default();
    live.text.insert("new0".into(), t(0));
    let second = match n.titles.len() {
        0..=2 => t(1),
        more if en => format!("and {} more", more - 1),
        more => format!("และอีก {} เรื่อง", more - 1),
    };
    live.text.insert("new1".into(), second);
    live
}

/// The card drawn on a screen `w` wide, its button under the pointer lit by `springs`.
pub fn draw(p: &mut dyn Painter, w: i32, notice: bool, n: &News, springs: Option<&phai_surface::Springs>) {
    phai_surface::draw(p, &FORM, shell::to_surface(area(w, notice)), &live(n), springs);
}

/// What a press at (x, y) chose; None: not on the card.
pub fn hit(w: i32, notice: bool, n: &News, x: i32, y: i32) -> Option<Press> {
    let a = area(w, notice);
    if !a.contains(x, y) {
        return None;
    }
    Some(match FORM.hit(shell::to_surface(a), &live(n), x, y).map(|c| c.id) {
        Some("see") => Press::See,
        Some("later") => Press::Later,
        _ => Press::Card,
    })
}

/// The springs to light for the pointer at (x, y): the button under it.
pub fn hover_keys(w: i32, notice: bool, n: &News, x: i32, y: i32) -> Vec<String> {
    FORM.hover_keys(shell::to_surface(area(w, notice)), &live(n), x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn news(titles: &[&str]) -> News {
        News { version: "1.0.1".into(), later: false, titles: titles.iter().map(|t| t.to_string()).collect() }
    }

    #[test]
    fn the_answer_is_read_and_a_strange_one_is_not() {
        assert_eq!(parse("1.0.1\nnew\nก\nข\n"), Some(news(&["ก", "ข"])));
        assert!(parse("1.0.1\nlater\n").unwrap().later);
        for bad in ["", "\n", "1.0.1", "1.0.1\nmaybe\n", "phai-update: no\nnew\n", "1.0.1\x1b[2J\nnew\n"] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
        let long = format!("1.0.1\nnew\n{}\n{}", "ก\x07".repeat(500), "x\n".repeat(90));
        let n = parse(&long).unwrap();
        assert!(n.titles.len() == 20 && n.titles[0].chars().count() == 120);
    }

    #[test]
    fn it_looks_after_signing_in_and_then_now_and_again() {
        let t = Instant::now();
        let s = Duration::from_secs;
        let mut c = Clock::default();
        assert!(!c.due(t, false, 7) && !c.due(t + s(9000), false, 7), "nobody there, or switched off: never");
        assert!(!c.due(t, true, 67) && !c.due(t + s(96), true, 67) && c.due(t + s(97), true, 67));
        assert!(!c.due(t + s(98), true, 67), "once");
        c.failed(t + s(100));
        assert!(!c.due(t + s(3600), true, 67) && c.due(t + s(3700), true, 67));
        assert!(c.due(t + s(3700 + 6 * 3600), true, 67));
        assert!(!c.due(t + s(99_999), false, 67) && !c.due(t + s(99_999), true, 67), "signed out and in: the first wait again");
    }

    /// Each button does its thing at every width, under the other card too; the words say how many more.
    #[test]
    fn the_card_s_buttons_and_words() {
        let n = news(&["ก", "ข", "ค"]);
        for (w, both) in [(800, false), (1280, true), (3840, false), (200, true)] {
            let a = area(w, both);
            assert!(!both || a.y >= crate::notice::area(w).bottom());
            for (id, want) in [("see", Press::See), ("later", Press::Later)] {
                let i = FORM.controls.iter().position(|c| c.id == id).unwrap();
                let r = FORM.layout_live(shell::to_surface(a), &live(&n))[i];
                assert_eq!(hit(w, both, &n, r.x + r.w / 2, r.y + r.h / 2), Some(want), "{id} at {w}");
            }
            assert_eq!(hit(w, both, &n, a.x + 5, a.y + 5), Some(Press::Card));
            assert_eq!(hit(w, both, &n, a.x + 5, a.y - 3), None);
        }
        assert_eq!(live(&n).text["new1"], "และอีก 2 เรื่อง");
        assert_eq!((live(&news(&["ก", "ข"])).text["new1"].as_str(), live(&news(&[])).text["new0"].as_str()), ("ข", ""));
    }
}
