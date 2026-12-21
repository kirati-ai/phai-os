//! A form taller than its window, scrolled as a web page is ([`crate::Live::scroll_form`]): laid out
//! at its designed height, moved up by where it is scrolled, with a bar at the window's right edge.
//! The wheel scrolls it where nothing under the pointer scrolls itself, the bar is pressed or its
//! thumb dragged, and the keyboard's place (Tab) is brought into view. What lies over the form (an
//! open combo's list, a menu, a dialog, a tip) stays in the window, as it did.
//!
//! First asked by phai-os's session (2026-12-16) for ไดเรกทอรีไผ่, whose form is the same as the web
//! page /phai/people (600 by 1932): one form for the window and the browser.
//!
//! What it bears: a window shorter than the form or taller (no bar, as before); a window made
//! smaller while scrolled to the end (the place kept inside the form); a form of any height, the
//! thumb never shorter than 24; a window narrower than its bar (no bar, nothing moves); fast wheels
//! (each notch 48 pixels, clamped at both ends).

use crate::{Painter, Rect};

/// The bar's width at the window's right edge; the form is laid out that much narrower while it has one.
pub const BAR: i32 = 12;
/// Pixels a wheel's notch moves the form.
pub const NOTCH: i32 = 48;

/// Where a scrolled form is: its top this many pixels above the window's, and the thumb held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScrollForm {
    /// Pixels the form is moved up (kept between 0 and [`most`] when it is used).
    pub y: i32,
    /// The thumb held, this far below its top (the pointer's place on it).
    pub held: Option<i32>,
}

/// How far a form `form_h` tall can move in `area`: 0 when it fits.
pub fn most(form_h: i32, area: Rect) -> i32 {
    if area.w <= 3 * BAR {
        return 0;
    }
    (form_h - area.h).max(0)
}

impl ScrollForm {
    /// Where it is, kept inside what the window allows now (the window may have grown since).
    pub fn at(&self, form_h: i32, area: Rect) -> i32 {
        self.y.clamp(0, most(form_h, area))
    }

    /// The area the form is laid out in: as tall as designed, moved up, narrower by the bar; `area`
    /// itself when the form fits.
    pub fn page(&self, form_h: i32, area: Rect) -> Rect {
        if most(form_h, area) == 0 {
            return area;
        }
        Rect::new(area.x, area.y - self.at(form_h, area), area.w - BAR, form_h)
    }

    /// The bar, when the form does not fit.
    pub fn bar(&self, form_h: i32, area: Rect) -> Option<Rect> {
        (most(form_h, area) > 0).then(|| Rect::new(area.right() - BAR, area.y, BAR, area.h))
    }

    /// The thumb: as long as the window is of the form (never shorter than 24), where it is.
    pub fn thumb(&self, form_h: i32, area: Rect) -> Option<Rect> {
        let bar = self.bar(form_h, area)?;
        let len = ((i64::from(bar.h) * i64::from(area.h)) / i64::from(form_h.max(1))).clamp(i64::from(24.min(bar.h)), i64::from(bar.h)) as i32;
        let room = (bar.h - len).max(0);
        let top = (i64::from(room) * i64::from(self.at(form_h, area)) / i64::from(most(form_h, area).max(1))) as i32;
        Some(Rect::new(bar.x + 3, bar.y + top, bar.w - 6, len))
    }

    /// Moved by `dy` pixels (down when positive), kept inside. True when it moved.
    pub fn by(&mut self, form_h: i32, area: Rect, dy: i32) -> bool {
        let was = self.at(form_h, area);
        self.y = was.saturating_add(dy).clamp(0, most(form_h, area));
        self.y != was
    }

    /// A press at (x, y): on the thumb it is held, above or below it a window up or down. True when
    /// it was on the bar.
    pub fn press(&mut self, form_h: i32, area: Rect, x: i32, y: i32) -> bool {
        let (Some(bar), Some(t)) = (self.bar(form_h, area), self.thumb(form_h, area)) else { return false };
        if !bar.contains(x, y) {
            return false;
        }
        if y >= t.y && y < t.bottom() {
            self.held = Some(y - t.y);
        } else {
            self.by(form_h, area, if y < t.y { -area.h } else { area.h });
        }
        true
    }

    /// The pointer at `y` with the thumb held: the form follows. True when it is held.
    pub fn drag(&mut self, form_h: i32, area: Rect, y: i32) -> bool {
        let (Some(grab), Some(bar), Some(t)) = (self.held, self.bar(form_h, area), self.thumb(form_h, area)) else {
            // the form came to fit while held (the window grew): let go
            self.held = None;
            return false;
        };
        let room = (bar.h - t.h).max(1);
        let top = (y - grab - bar.y).clamp(0, room);
        self.y = (i64::from(top) * i64::from(most(form_h, area)) / i64::from(room)) as i32;
        true
    }

    /// `r` (a control where the form is laid out now) brought into the window, with 8 pixels round
    /// it when there is room; one taller than the window shows its top. True when the form moved.
    pub fn show(&mut self, form_h: i32, area: Rect, r: Rect) -> bool {
        if most(form_h, area) == 0 {
            return false;
        }
        let margin = 8;
        let dy = if r.y < area.y || r.h + 2 * margin > area.h {
            r.y - margin - area.y
        } else if r.bottom() > area.bottom() {
            r.bottom() + margin - area.bottom()
        } else {
            0
        };
        dy != 0 && self.by(form_h, area, dy)
    }
}

/// The bar drawn at the window's edge, when the form does not fit: a light track and a grey thumb,
/// darker while held (as a document's).
pub fn draw(p: &mut dyn Painter, s: &ScrollForm, form_h: i32, area: Rect) {
    if let (Some(bar), Some(t)) = (s.bar(form_h, area), s.thumb(form_h, area)) {
        p.fill(bar, crate::rgba(0, 0, 0, 24));
        p.fill(t, if s.held.is_some() { crate::rgba(110, 110, 110, 255) } else { crate::rgba(165, 165, 165, 255) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect { x: 0, y: 0, w: 600, h: 700 };

    #[test]
    fn a_form_that_fits_is_as_before() {
        let s = ScrollForm::default();
        assert_eq!(s.page(500, AREA), AREA);
        assert_eq!(s.bar(700, AREA), None, "exactly the window's height: no bar");
        let mut s = ScrollForm { y: 300, held: None };
        assert_eq!(s.page(500, AREA), AREA, "a place left over from a smaller window is not used");
        assert!(!s.by(500, AREA, 48));
        assert!(!s.press(500, AREA, 595, 10));
    }

    #[test]
    fn a_tall_form_scrolls_and_stays_inside() {
        let mut s = ScrollForm::default();
        let h = 1932;
        assert_eq!(s.page(h, AREA), Rect::new(0, 0, 600 - BAR, h));
        assert!(s.by(h, AREA, 3 * NOTCH));
        assert_eq!(s.page(h, AREA).y, -144);
        assert!(s.by(h, AREA, 100_000));
        assert_eq!(s.y, h - 700, "to the end and no further");
        assert!(!s.by(h, AREA, 48));
        assert!(s.by(h, AREA, i32::MIN), "no overflow far up");
        assert_eq!(s.y, 0);
        // the window grows after scrolling to the end: the place is kept inside
        let s = ScrollForm { y: h - 700, held: None };
        let big = Rect::new(0, 0, 600, 1500);
        assert_eq!(s.page(h, big).y, -(h - 1500));
    }

    #[test]
    fn the_bar_pages_and_drags() {
        let h = 1932;
        let mut s = ScrollForm::default();
        let t = s.thumb(h, AREA).unwrap();
        assert!(t.h >= 24 && t.y == 0);
        // below the thumb: a window down
        assert!(s.press(h, AREA, 594, 690));
        assert_eq!(s.y, 700);
        // on the thumb: held, then dragged to the bottom
        let t = s.thumb(h, AREA).unwrap();
        assert!(s.press(h, AREA, 594, t.y + 2));
        assert_eq!(s.held, Some(2));
        assert!(s.drag(h, AREA, 10_000));
        assert_eq!(s.y, h - 700);
        assert!(s.drag(h, AREA, -10_000));
        assert_eq!(s.y, 0);
        // left of the bar: not the bar's
        assert!(!s.press(h, AREA, 500, 300));
        // the window grows so the form fits while the thumb is held: let go
        assert!(!s.drag(h, Rect::new(0, 0, 600, 2000), 50));
        assert_eq!(s.held, None);
        // a tiny form height or a huge one: the thumb stays inside its bar
        for fh in [701, 5_000_000] {
            let t = ScrollForm { y: i32::MAX, held: None }.thumb(fh, AREA).unwrap();
            assert!(t.y >= 0 && t.bottom() <= 700, "{fh}: {t:?}");
        }
    }

    #[test]
    fn a_narrow_window_has_no_bar() {
        let thin = Rect::new(0, 0, 30, 100);
        assert_eq!(most(1000, thin), 0);
        assert_eq!(ScrollForm { y: 50, held: None }.page(1000, thin), thin);
    }

    #[test]
    fn a_place_is_brought_into_view() {
        let h = 1932;
        let mut s = ScrollForm::default();
        // a box at 1500 (laid out at y 0): scrolled until its bottom and 8 more are in
        assert!(s.show(h, AREA, Rect::new(10, 1500, 200, 30)));
        assert_eq!(s.y, 1530 + 8 - 700);
        // already in view: nothing moves
        let r = Rect::new(10, 300, 200, 30);
        assert!(!s.show(h, AREA, r));
        // above the window: its top and 8 more
        assert!(s.show(h, AREA, Rect::new(10, -200, 200, 30)));
        assert_eq!(s.y, 1530 + 8 - 700 - 208);
        // taller than the window: its top
        let mut s = ScrollForm { y: 500, held: None };
        assert!(s.show(h, AREA, Rect::new(0, 100, 200, 900)));
        assert_eq!(s.y, 592);
    }
}
