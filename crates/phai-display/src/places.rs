// Copyright (c) 2026 Phai Family by Monrak Net (Kirati Kittikhun)
//! Where each program's window stood when it was closed, for the next time it opens. A program never seen before fills the screen
//! (the owner, 2026-12-28: "เปิดโปรแกรมใดๆ ให้ default เต็มจอก่อนเลยได้ไหม แล้วค่อยจำ default ของ ขณะที่ปิด").
//!
//! One file for each person, the display's own (`/var/lib/phai-display/windows-UID`), a line a program:
//! `large|free X Y W H PROGRAM`, the last closed first. What does not read is left out.

use crate::canvas::Rect;
use std::collections::HashMap;

/// Programs remembered; the one closed longest ago is forgotten.
pub const MOST: usize = 200;
/// The longest program name believed.
const NAME_MAX: usize = 200;
/// The least a window comes back at.
const LEAST: (i32, i32) = (160, 100);

/// `large`: it filled the screen. `at`: its content, or the content it comes back to from filling the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub large: bool,
    pub at: Rect,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Places {
    list: Vec<(String, Place)>,
}

fn named(app: &str) -> bool {
    !app.trim().is_empty() && app.len() <= NAME_MAX && !app.chars().any(char::is_control)
}

impl Places {
    pub fn parse(text: &str) -> Places {
        let mut out = Places::default();
        for line in text.lines() {
            let mut f = line.splitn(6, ' ');
            let large = match f.next() {
                Some("large") => true,
                Some("free") => false,
                _ => continue,
            };
            let mut n = || f.next()?.parse::<i32>().ok().filter(|v| v.abs() <= 100_000);
            let (Some(x), Some(y), Some(w), Some(h)) = (n(), n(), n(), n()) else { continue };
            let Some(app) = f.next().filter(|a| named(a)) else { continue };
            if w > 0 && h > 0 && out.list.len() < MOST && out.get(app).is_none() {
                out.list.push((app.into(), Place { large, at: Rect::new(x, y, w, h) }));
            }
        }
        out
    }

    pub fn text(&self) -> String {
        self.list.iter().map(|(a, p)| format!("{} {} {} {} {} {a}\n", if p.large { "large" } else { "free" }, p.at.x, p.at.y, p.at.w, p.at.h)).collect()
    }

    pub fn get(&self, app: &str) -> Option<Place> {
        self.list.iter().find(|(a, _)| a == app).map(|x| x.1)
    }

    /// `app` was closed at `p`. Whether that is news, to be written.
    pub fn closed(&mut self, app: &str, p: Place) -> bool {
        if !named(app) || p.at.w <= 0 || p.at.h <= 0 || self.get(app) == Some(p) {
            return false;
        }
        self.list.retain(|(a, _)| a != app);
        self.list.insert(0, (app.into(), p));
        self.list.truncate(MOST);
        true
    }

    /// The programs that come back at a size of their own, for the first word a program hears of its window;
    /// 0 x 0: those that were closed filling the screen.
    pub fn sizes(&self, room: (i32, i32)) -> HashMap<String, (i32, i32)> {
        self.list.iter().map(|(a, p)| (a.clone(), if p.large { (0, 0) } else { size_in(p.at, room) })).collect()
    }
}

fn size_in(at: Rect, room: (i32, i32)) -> (i32, i32) {
    (at.w.min(room.0).max(LEAST.0.min(room.0)), at.h.min(room.1).max(LEAST.1.min(room.1)))
}

/// `at` on the screen there is now (another monitor, another scale): inside `room` (its work area), no larger than it.
pub fn fitted(at: Rect, room: Rect) -> Rect {
    let (w, h) = size_in(at, (room.w, room.h));
    Rect::new(at.x.clamp(room.x, (room.right() - w).max(room.x)), at.y.clamp(room.y, (room.bottom() - h).max(room.y)), w, h)
}

/// What a window that opened filling the screen comes back to when it has no size of its own yet: seven tenths, in the middle.
pub fn middle(room: Rect) -> Rect {
    let (w, h) = ((room.w * 7 / 10).max(1), (room.h * 7 / 10).max(1));
    Rect::new(room.x + (room.w - w) / 2, room.y + (room.h - h) / 2, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Rect = Rect { x: 0, y: 60, w: 1366, h: 640 };

    #[test]
    fn what_was_closed_comes_back_the_same() {
        let mut p = Places::default();
        let (a, b) = (Place { large: false, at: Rect::new(-4, 80, 640, 480) }, Place { large: true, at: Rect::new(200, 90, 700, 500) });
        assert!(p.closed("phai-files", a) && p.closed("โปรแกรม ของ เรา", b));
        assert!(!p.closed("phai-files", a), "no news, nothing written");
        assert_eq!(Places::parse(&p.text()), p);
        assert_eq!((p.get("phai-files"), p.get("โปรแกรม ของ เรา"), p.get("other")), (Some(a), Some(b), None));
        assert_eq!(p.sizes((1366, 640)), HashMap::from([("phai-files".to_string(), (640, 480)), ("โปรแกรม ของ เรา".to_string(), (0, 0))]), "one that filled the screen fills it again");
        for bad in ["", "  ", "a\nb", &"x".repeat(NAME_MAX + 1)] {
            assert!(!p.closed(bad, a), "{bad:?}");
        }
        assert!(!p.closed("x", Place { large: false, at: Rect::new(0, 0, 0, 5) }));
    }

    #[test]
    fn a_broken_file_loses_its_broken_lines_alone() {
        let t = "large 1 2 3 4 a\nfree 1 2 3 a\nbig 1 2 3 4 b\nfree 1 2 -3 4 c\nfree 1 2 3 99999999999 d\nfree 1 2 3 4 \n\u{0}\nfree 5 6 7 8 e f\nfree 9 9 9 9 a\n";
        let p = Places::parse(t);
        assert_eq!(p.text(), "large 1 2 3 4 a\nfree 5 6 7 8 e f\n");
    }

    #[test]
    fn it_never_grows_past_its_most() {
        let mut p = Places::default();
        for i in 0..MOST as i32 + 50 {
            p.closed(&format!("p{i}"), Place { large: false, at: Rect::new(0, 0, 200 + i, 200) });
        }
        assert_eq!((p.list.len(), p.get("p0"), p.get(&format!("p{}", MOST + 49)).is_some()), (MOST, None, true));
        assert_eq!(Places::parse(&p.text()), p);
    }

    #[test]
    fn a_place_from_another_screen_is_brought_onto_this_one() {
        for at in [Rect::new(3000, 2000, 800, 500), Rect::new(-900, -900, 800, 500), Rect::new(10, 100, 4000, 4000), Rect::new(0, 0, 1, 1)] {
            let r = fitted(at, ROOM);
            assert!(r.x >= ROOM.x && r.y >= ROOM.y && r.right() <= ROOM.right() && r.bottom() <= ROOM.bottom() && r.w >= 160 && r.h >= 100, "{at:?} -> {r:?}");
        }
        assert_eq!(fitted(Rect::new(100, 100, 640, 480), ROOM), Rect::new(100, 100, 640, 480));
        assert_eq!(fitted(middle(ROOM), ROOM), middle(ROOM));
        let tiny = Rect::new(0, 0, 50, 50);
        assert_eq!(fitted(Rect::new(9, 9, 900, 900), tiny), tiny);
    }
}
