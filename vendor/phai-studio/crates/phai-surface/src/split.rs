//! Two panes side by side (or one over the other) and the bar between them the pointer drags - WinForms'
//! SplitContainer in a form Phai draws (a panel of class `split`, its state the program's in
//! [`crate::Live::splits`]). The controls in each pane keep their anchors to that pane, so a list anchored
//! all round grows as its pane does when the bar moves or the window is sized; a pane collapsed
//! (Panel1Collapsed, Panel2Collapsed) gives the other all the room, its controls laid out to nothing.
//!
//! What if: the bar dragged past an edge stops where the other pane keeps its least size (both least
//! sizes larger than the split: the first pane's wins); the split narrower than its bar leaves both panes
//! empty and nothing negative; a control named in a pane that the form does not have is passed by; one
//! named in both panes takes the first; a split inside a split's pane follows its own after its pane is
//! laid out (the form's order: an outer split comes first); the second pane kept (FixedPanel) in a split too short
//! for it: the first keeps its least, the second has the rest.

use crate::{Painter, Rect, Theme};

/// The bar's thickness - WinForms' SplitterWidth.
pub const BAR: i32 = 4;

/// The least a pane is dragged to - WinForms' Panel1MinSize and Panel2MinSize.
pub const MIN: i32 = 25;

/// A split container's state: which way it splits, where the bar is, the controls in each pane.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Split {
    /// The panes side by side (the bar standing up): WinForms' Orientation.Vertical.
    pub vertical: bool,
    /// The first pane's width (or height) now - SplitterDistance.
    pub distance: i32,
    /// The first pane's size as designed: the controls' places in the form are measured in it.
    pub designed: i32,
    /// The controls (their ids) in the first pane and in the second.
    pub first: Vec<String>,
    pub second: Vec<String>,
    /// Panel1Collapsed (1), Panel2Collapsed (2), or neither (0).
    pub collapsed: u8,
    /// The second pane's size, kept as the split is sized while the first takes the change (FixedPanel =
    /// Panel2); none: the first pane keeps `distance`.
    pub keep: Option<i32>,
}

impl Split {
    /// The first pane's size in a split `total` long.
    pub fn at(&self, total: i32) -> i32 {
        match self.keep {
            Some(k) => total.saturating_sub(BAR).saturating_sub(k).max(MIN),
            None => self.distance,
        }
    }
    /// The bar put at `d` in a split `total` long: the kept pane's size is what that leaves it.
    pub fn move_to(&mut self, d: i32, total: i32) {
        self.distance = d;
        if self.keep.is_some() {
            self.keep = Some((total - BAR - d).max(0));
        }
    }
}

/// The two panes inside a split `w` by `h` with the bar at `distance` (relative to the split's corner): as
/// Windows' own (phai_ui::split::panes), the bar kept inside.
pub fn panes(vertical: bool, distance: i32, w: i32, h: i32) -> (Rect, Rect) {
    let total = if vertical { w } else { h };
    let d = distance.clamp(0, (total - BAR).max(0));
    if vertical {
        (Rect::new(0, 0, d, h), Rect::new(d + BAR, 0, (w - d - BAR).max(0), h))
    } else {
        (Rect::new(0, 0, w, d), Rect::new(0, d + BAR, w, (h - d - BAR).max(0)))
    }
}

/// The panes of `s` in its place `r` now: one taking all of it while the other is collapsed (empty).
pub fn panes_now(r: Rect, s: &Split) -> (Rect, Rect) {
    let all = Rect::new(r.x, r.y, r.w, r.h);
    let none = Rect::new(r.x, r.y, 0, 0);
    match s.collapsed {
        1 => (none, all),
        2 => (all, none),
        _ => {
            let (a, b) = panes(s.vertical, s.at(if s.vertical { r.w } else { r.h }), r.w, r.h);
            (Rect::new(r.x + a.x, r.y + a.y, a.w, a.h), Rect::new(r.x + b.x, r.y + b.y, b.w, b.h))
        }
    }
}

/// The bar of `s` in its place `r`; none while a pane is collapsed.
pub fn bar_rect(r: Rect, s: &Split) -> Option<Rect> {
    if s.collapsed != 0 {
        return None;
    }
    let (_, b) = panes(s.vertical, s.at(if s.vertical { r.w } else { r.h }), r.w, r.h);
    Some(if s.vertical { Rect::new(r.x + b.x - BAR, r.y, BAR, r.h) } else { Rect::new(r.x, r.y + b.y - BAR, r.w, BAR) })
}

/// Where the bar goes when dragged to `at` (x for a split side by side, y else) from `from`, where it was
/// at `d0`: each pane keeps its least size where it can.
pub fn dragged(r: Rect, s: &Split, from: i32, d0: i32, at: i32) -> i32 {
    let total = if s.vertical { r.w } else { r.h };
    let most = (total - BAR - MIN).max(MIN);
    (d0 + at - from).clamp(MIN.min(most), most)
}

/// Control `c` (designed at `b`, anchored `anchor`) placed in its pane: designed in pane `dp`, now in pane
/// `ap`; a pane with no room (collapsed) leaves it nothing.
pub fn in_pane(b: [i32; 4], anchor: u8, dp: Rect, ap: Rect) -> Rect {
    if ap.w <= 0 && ap.h <= 0 {
        return Rect::new(ap.x, ap.y, 0, 0);
    }
    let a = if anchor == 0 { crate::LEFT | crate::TOP } else { anchor };
    let (dw, dh) = (ap.w - dp.w, ap.h - dp.h);
    let [x, y, w, h] = [b[0] - dp.x, b[1] - dp.y, b[2], b[3]];
    let (x, w) = match (a & crate::LEFT != 0, a & crate::RIGHT != 0) {
        (true, true) => (x, w + dw),
        (false, true) => (x + dw, w),
        (false, false) => (x + dw / 2, w),
        (true, false) => (x, w),
    };
    let (y, h) = match (a & crate::TOP != 0, a & crate::BOTTOM != 0) {
        (true, true) => (y, h + dh),
        (false, true) => (y + dh, h),
        (false, false) => (y + dh / 2, h),
        (true, false) => (y, h),
    };
    Rect::new(ap.x + x, ap.y + y, w.max(0), h.max(0))
}

/// The bar: a thin line down (or across) its middle, the theme's rule colour.
pub fn draw(p: &mut dyn Painter, r: Rect, s: &Split, t: &Theme) {
    let Some(b) = bar_rect(r, s) else { return };
    let line = crate::rgba(t.rim.0, t.rim.1, t.rim.2, 70);
    if s.vertical {
        p.fill(Rect::new(b.x + b.w / 2, b.y + 2, 1, (b.h - 4).max(0)), line);
    } else {
        p.fill(Rect::new(b.x + 2, b.y + b.h / 2, (b.w - 4).max(0), 1), line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panes_share_what_the_bar_leaves() {
        // as Windows' own split
        assert_eq!(panes(true, 100, 300, 200), (Rect::new(0, 0, 100, 200), Rect::new(104, 0, 196, 200)));
        assert_eq!(panes(false, 50, 300, 200), (Rect::new(0, 0, 300, 50), Rect::new(0, 54, 300, 146)));
        assert_eq!(panes(true, 999, 300, 200), (Rect::new(0, 0, 296, 200), Rect::new(300, 0, 0, 200)), "the bar stays inside");
        assert_eq!(panes(true, 10, 2, 50), (Rect::new(0, 0, 0, 50), Rect::new(4, 0, 0, 50)), "narrower than the bar: nothing negative");
        let s = Split { vertical: true, distance: 100, designed: 100, collapsed: 1, ..Default::default() };
        let r = Rect::new(10, 20, 300, 200);
        assert_eq!(panes_now(r, &s), (Rect::new(10, 20, 0, 0), Rect::new(10, 20, 300, 200)), "the first collapsed");
        assert_eq!(bar_rect(r, &s), None);
        let s = Split { collapsed: 0, ..s };
        assert_eq!(bar_rect(r, &s), Some(Rect::new(110, 20, 4, 200)));
    }

    #[test]
    fn the_second_pane_kept_as_the_split_is_sized() {
        let mut s = Split { vertical: false, distance: 526, designed: 526, keep: Some(210), ..Default::default() };
        let second = |s: &Split, h: i32| panes_now(Rect::new(0, 0, 300, h), s).1.h;
        assert_eq!((s.at(740), second(&s, 740)), (526, 210), "as designed");
        assert_eq!((second(&s, 600), second(&s, 1400)), (210, 210), "shorter or taller: the first takes the change");
        assert_eq!(second(&s, 150), 150 - BAR - MIN, "too short for both: the first keeps its least");
        assert_eq!((second(&s, 10), second(&s, 0)), (0, 0), "nothing negative");
        s.move_to(400, 600);
        assert_eq!((s.at(600), second(&s, 740)), (400, 196), "the bar moved: that size is kept from then on");
        let mut first = Split { keep: None, ..s };
        first.move_to(300, 600);
        assert_eq!((first.at(900), first.keep), (300, None), "without it the first pane keeps its size");
    }

    #[test]
    fn the_bar_dragged_keeps_each_pane_s_least() {
        let s = Split { vertical: true, distance: 100, ..Default::default() };
        let r = Rect::new(0, 0, 300, 200);
        assert_eq!(dragged(r, &s, 102, 100, 152), 150);
        assert_eq!(dragged(r, &s, 102, 100, -500), MIN);
        assert_eq!(dragged(r, &s, 102, 100, 900), 300 - BAR - MIN);
        let tiny = Rect::new(0, 0, 30, 200);
        assert_eq!(dragged(tiny, &s, 0, 10, 5), MIN, "both least sizes larger than the split: the first pane's wins");
    }

    #[test]
    fn a_control_keeps_its_anchors_to_its_pane() {
        let dp = Rect::new(0, 0, 100, 200);
        let ap = Rect::new(50, 10, 160, 200);
        // anchored all round: grows as its pane
        assert_eq!(in_pane([8, 8, 84, 184], 15, dp, ap), Rect::new(58, 18, 144, 184));
        // to the right alone: moves
        assert_eq!(in_pane([60, 8, 30, 20], crate::TOP | crate::RIGHT, dp, ap), Rect::new(170, 18, 30, 20));
        // a collapsed pane: nothing
        assert_eq!(in_pane([8, 8, 84, 184], 15, dp, Rect::new(50, 10, 0, 0)), Rect::new(50, 10, 0, 0));
    }
}
