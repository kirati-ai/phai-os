//! A desktop over two screens: the second stands to the right of the first, their tops level, in the same units. The menu bar, the
//! dock and the cards are the first one's; the second has the wallpaper, windows, their menus and the pointer. The arithmetic alone,
//! so it is tested anywhere; main_wide.rs has the screens.

use crate::canvas::Rect;
use crate::shell::{self, title_h, Zone};

/// What is to be drawn again, kept apart for each screen: one area over both, from a film on one to the clock on the other, would be
/// most of the two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Damage {
    /// Where the second screen begins; `i32::MAX`: there is one screen.
    split: i32,
    pub here: Rect,
    pub there: Rect,
}

impl Default for Damage {
    fn default() -> Damage {
        Damage { split: i32::MAX, here: Rect::default(), there: Rect::default() }
    }
}

impl Damage {
    /// `r` too. What is on neither (a window half off the screen) is cut off when it is drawn.
    pub fn union(&self, r: &Rect) -> Damage {
        let mut d = *self;
        if r.is_empty() {
            return d;
        }
        if r.x < self.split {
            d.here = d.here.union(&if r.right() > self.split { Rect::new(r.x, r.y, self.split - r.x, r.h) } else { *r });
        }
        if r.right() > self.split {
            let x = r.x.max(self.split);
            d.there = d.there.union(&Rect::new(x, r.y, r.right() - x, r.h));
        }
        d
    }

    /// Nothing to draw, the second screen beginning at `split` from now on.
    pub fn none(split: Option<i32>) -> Damage {
        Damage { split: split.unwrap_or(i32::MAX), ..Damage::default() }
    }
}

/// Where the pointer comes to when it would be at `to`: kept on the screens, the first `w` x `h`, `second` beside it. Coming to a
/// lower screen it stands at its foot rather than stop at the edge between them.
pub fn pointer(to: (f64, f64), (w, h): (i32, i32), second: Option<Rect>) -> (f64, f64) {
    let last = |v: i32| (v - 1).max(0) as f64;
    match second {
        Some(s) if to.0 >= s.x as f64 => (to.0.min(last(s.right())), to.1.clamp(s.y as f64, last(s.bottom()))),
        _ => (to.0.clamp(0.0, if second.is_some() { f64::MAX } else { last(w) }), to.1.clamp(0.0, last(h))),
    }
}

/// Where a maximized window's content goes on the second screen `s`: all of it under its title bar (no menu bar, no dock).
pub fn maximized(s: Rect) -> Rect {
    let top = title_h().min(s.h.max(0));
    Rect::new(s.x, s.y + top, s.w, s.h - top)
}

/// A zone's content on the second screen `s`, in twelfths of all of it.
pub fn zone_rect(s: Rect, z: Zone) -> Rect {
    let (x0, x1) = (z.0 * s.w / 12, (z.0 + z.2) * s.w / 12);
    let (y0, y1) = (z.1 * s.h / 12, (z.1 + z.3) * s.h / 12);
    Rect::new(s.x + x0, s.y + y0 + title_h(), x1 - x0, y1 - y0 - title_h())
}

/// [`shell::edge_zone`] with the second screen `s` beside the first `w` x `h`: at the edge between them a window only passes.
pub fn edge_zone(x: i32, y: i32, (w, h): (i32, i32), s: Rect) -> Option<Zone> {
    if x < s.x {
        // the top still maximizes there
        return shell::edge_zone(x.min(w - 3), y, w, h);
    }
    let (x, y) = (x - s.x, y - s.y);
    if x >= s.w - 2 {
        return Some(if y < 80 { (6, 0, 6, 6) } else if y > s.h - 80 { (6, 6, 6, 6) } else { (6, 0, 6, 12) });
    }
    (y <= 1).then_some((0, 0, 12, 12))
}

/// Where a window whose content is at `r` goes from the screen `from` to `to` (each its room for a window's content): as far along
/// and down as it was, no larger than the room.
pub fn over(r: Rect, from: Rect, to: Rect) -> Rect {
    let (w, h) = (r.w.min(to.w), r.h.min(to.h));
    let at = |p: i32, size: i32, a0: i32, a: i32, b0: i32, b: i32, now: i32| {
        // what is left beside it, before and now
        let (left, room) = ((a - size).max(1) as i64, (b - now).max(0) as i64);
        b0 + ((p - a0).clamp(0, left as i32) as i64 * room / left) as i32
    };
    Rect::new(at(r.x, r.w, from.x, from.w, to.x, to.w, w), at(r.y, r.h, from.y, from.h, to.y, to.h, h), w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Rect = Rect::new(1366, 0, 1920, 1080);

    #[test]
    fn what_changed_is_kept_for_each_screen() {
        let clock = Rect::new(1200, 0, 160, 28);
        let film = Rect::new(2000, 100, 800, 600);
        let d = Damage::none(Some(1366)).union(&clock).union(&film);
        assert_eq!((d.here, d.there), (clock, film));
        // over the edge: each its own part; nothing: nothing
        let d = Damage::none(Some(1366)).union(&Rect::new(1300, 10, 100, 50)).union(&Rect::default());
        assert_eq!((d.here, d.there), (Rect::new(1300, 10, 66, 50), Rect::new(1366, 10, 34, 50)));
        // up to the edge is the first's alone, from it the second's
        assert!(Damage::none(Some(1366)).union(&Rect::new(1266, 0, 100, 5)).there.is_empty());
        assert!(Damage::none(Some(1366)).union(&Rect::new(1366, 0, 100, 5)).here.is_empty());
        // one screen: all of it, wherever it is
        assert_eq!(Damage::default().union(&film).here, film);
    }

    #[test]
    fn the_pointer_stays_on_the_screens() {
        let one = |x, y| pointer((x, y), (1366, 768), None);
        assert_eq!((one(-5.0, 900.0), one(5000.0, -1.0)), ((0.0, 767.0), (1365.0, 0.0)));
        let two = |x, y| pointer((x, y), (1366, 768), Some(S));
        assert_eq!(two(1365.5, 900.0), (1365.5, 767.0));
        assert_eq!(two(1366.0, 900.0), (1366.0, 900.0));
        assert_eq!(two(9999.0, 9999.0), (3285.0, 1079.0));
        // down the larger one and back: at the first one's foot
        assert_eq!(two(1300.0, 1000.0), (1300.0, 767.0));
        // onto a lower one
        assert_eq!(pointer((1370.0, 760.0), (1366, 768), Some(Rect::new(1366, 0, 800, 600))), (1370.0, 599.0));
    }

    #[test]
    fn windows_fill_the_second_one_and_its_parts() {
        let m = maximized(S);
        assert_eq!((m.x, m.y, m.w, m.bottom()), (1366, title_h(), 1920, 1080));
        assert_eq!(zone_rect(S, (0, 0, 12, 12)), m);
        let (a, b) = (zone_rect(S, (0, 0, 6, 12)), zone_rect(S, (6, 0, 6, 12)));
        assert_eq!((a.x, a.right(), b.x, b.right()), (1366, 2326, 2326, 3286));
        let low = zone_rect(S, (6, 6, 6, 6));
        assert_eq!((low.y - title_h(), low.bottom()), (540, 1080));
    }

    #[test]
    fn a_window_only_passes_the_edge_between() {
        let e = |x, y| edge_zone(x, y, (1366, 768), S);
        assert_eq!((e(1365, 400), e(1366, 400), e(1367, 400)), (None, None, None));
        assert_eq!(e(0, 400), Some((0, 0, 6, 12)));
        assert_eq!(e(3285, 400), Some((6, 0, 6, 12)));
        assert_eq!((e(3285, 10), e(3285, 1075)), (Some((6, 0, 6, 6)), Some((6, 6, 6, 6))));
        assert_eq!((e(700, 0), e(1365, 0), e(2000, 0)), (Some((0, 0, 12, 12)), Some((0, 0, 12, 12)), Some((0, 0, 12, 12))));
        assert_eq!(e(2000, 1079), None);
    }

    #[test]
    fn over_and_back_it_stands_as_it_did() {
        let (one, two) = (Rect::new(0, 60, 1366, 640), maximized(S));
        let r = Rect::new(383, 170, 600, 420);
        let there = over(r, one, two);
        assert_eq!((there.w, there.h), (600, 420));
        assert!(there.x >= two.x && there.right() <= two.right() && there.y >= two.y && there.bottom() <= two.bottom());
        let back = over(there, two, one);
        assert!((back.x - r.x).abs() <= 1 && (back.y - r.y).abs() <= 1 && (back.w, back.h) == (600, 420));
        // larger than the room: made to fit, and wherever it was it ends inside
        for r in [Rect::new(1366, 0, 1920, 1080), Rect::new(-400, -90, 700, 300), Rect::new(3200, 1000, 900, 900), Rect::new(1400, 40, 1, 1)] {
            let b = over(r, two, one);
            assert!(b.x >= one.x && b.y >= one.y && b.right() <= one.right() && b.bottom() <= one.bottom(), "{r:?}: {b:?}");
        }
    }
}
