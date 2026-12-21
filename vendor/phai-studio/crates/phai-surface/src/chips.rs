//! A row of small buttons the program fills (a panel of class `chips`): a web browser's bookmarks
//! bar, a list of recent files. Each chip its picture (a site's icon) or Phai's icon, and its
//! words; flat, lit under the pointer; a click tells the program which (phai-app's
//! `Program::chip`), the middle button too (open it in a new tab). What does not fit is left out
//! on the right, as Chrome's bar leaves it. A chip pressed and dragged along the row moves: a line
//! shows where it will go, a chip that holds others (a folder) lights when it is dropped into, and
//! the program hears where (phai-ui's `Program::chip_moved`).

use crate::{fit, rgba, Painter, Rect, Theme};

/// One chip: what a click on it sends, its words, its picture.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chip {
    pub id: String,
    pub words: String,
    /// 16 x 16 R G B A (a site's icon); empty: `icon`.
    pub picture: Vec<u8>,
    /// Phai's icon name when it has no picture (`web`, `bookmark`); empty: none.
    pub icon: String,
    /// It holds others (a folder): a chip dropped on its middle goes into it.
    pub holds: bool,
}

/// Where a dragged chip would go: before chip `i` (the row's length: after the last), or into
/// chip `i` (one that [`Chip::holds`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipDrop {
    Before(usize),
    Into(usize),
}

impl ChipDrop {
    /// Whether dropping chip `from` here changes nothing (its own place, either side of itself).
    pub fn stays(self, from: usize) -> bool {
        matches!(self, ChipDrop::Before(i) if i == from || i == from + 1) || self == ChipDrop::Into(from)
    }
}

/// A chip pressed and held in the row `id` ([`crate::Live::chip_drag`]): where it was pressed,
/// the row's places then (they stay while it is held), where the pointer is, whether it has left
/// its place by more than [`DRAG_FROM`] (until then a let go is a click), where it would go.
#[derive(Debug, Clone, PartialEq)]
pub struct ChipDrag {
    pub id: String,
    pub from: usize,
    pub pressed: (i32, i32),
    pub at: (i32, i32),
    pub row: Rect,
    pub places: Vec<Rect>,
    pub moving: bool,
    pub drop: Option<ChipDrop>,
}

/// How far (pixels, either way) a pressed chip is moved before it is dragged, as Windows' own.
pub const DRAG_FROM: i32 = 4;

impl ChipDrag {
    /// The pointer at (x, y) while the chip is held: dragged once it is [`DRAG_FROM`] away, then
    /// where it would go (`chips` the row's, for which hold others). True when it looks different.
    pub fn moved(&mut self, chips: &[Chip], x: i32, y: i32) -> bool {
        self.at = (x, y);
        if !self.moving && ((x - self.pressed.0).abs() > DRAG_FROM || (y - self.pressed.1).abs() > DRAG_FROM) {
            self.moving = true;
        }
        if !self.moving {
            return false;
        }
        self.drop = drop_at(&self.places, chips, self.row, self.from, x, y);
        true
    }
}

/// Where a chip dragged from `from` and let go at (x, y) would go in the row `r` whose chips are
/// at `places`: none when the pointer is off the row (a little above and below still counts);
/// into a chip that holds others when on its middle half (never into itself); else before the
/// chip whose left half it is on, or after the one whose right half.
pub fn drop_at(places: &[Rect], chips: &[Chip], r: Rect, from: usize, x: i32, y: i32) -> Option<ChipDrop> {
    if y < r.y - 8 || y >= r.bottom() + 8 || x < r.x || x >= r.right() {
        return None;
    }
    for (i, p) in places.iter().enumerate() {
        if x < p.right() + 1 {
            let quarter = p.w / 4;
            if i != from && chips.get(i).is_some_and(|c| c.holds) && x >= p.x + quarter && x < p.right() - quarter {
                return Some(ChipDrop::Into(i));
            }
            return Some(ChipDrop::Before(if x < p.x + p.w / 2 { i } else { i + 1 }));
        }
    }
    Some(ChipDrop::Before(places.len()))
}

const H: i32 = 26;
const MAX_W: i32 = 180;

/// Where each chip is in the row `r` (those that fit), as wide as its words, at most 180.
pub fn places(p: &mut dyn Painter, r: Rect, chips: &[Chip]) -> Vec<Rect> {
    let mut x = r.x + 6;
    let y = r.y + (r.h - H) / 2;
    let mut out = Vec::new();
    for c in chips {
        let has_pic = !c.picture.is_empty() || !c.icon.is_empty();
        // 8 before, the picture's 16 and 6 after it, the words, 8 after (as draw puts them): every
        // name with a picture was 4 pixels short and cut (Phai Browser's bar, 2026-12-10)
        let w = ((p.width(&c.words, 12.0, false).ceil() as i32) + if has_pic { 38 } else { 16 }).min(MAX_W);
        if x + w > r.right() - 4 {
            break;
        }
        out.push(Rect::new(x, y, w, H));
        x += w + 2;
    }
    out
}

/// The chip at (x, y) in the row `r`, if any.
pub fn hit(p: &mut dyn Painter, r: Rect, chips: &[Chip], x: i32, y: i32) -> Option<usize> {
    places(p, r, chips).iter().position(|c| c.contains(x, y))
}

/// Draws the row; `lit(i)` how lit chip i is under the pointer; `drag` a chip of this row held:
/// while it is dragged, the chip it would go into lit, or a line where it would go, and the chip
/// itself under the pointer.
pub fn draw(p: &mut dyn Painter, r: Rect, chips: &[Chip], t: &Theme, lit: &dyn Fn(usize) -> f32, drag: Option<&ChipDrag>) {
    let drag = drag.filter(|d| d.moving);
    let at = places(p, r, chips);
    for (i, (c, cr)) in chips.iter().zip(at.iter().copied()).enumerate() {
        let k = if drag.is_some() { 0.0 } else { lit(i) };
        if drag.is_some_and(|d| d.from == i) {
            // its place, kept while it is carried
            p.round(cr, cr.h as f32 / 2.0, &mut |_, _, _| t.lit(18));
        } else if k > 0.01 {
            p.round(cr, cr.h as f32 / 2.0, &mut |_, _, _| t.lit((30.0 * k.min(1.2)) as u8));
        }
        one(p, c, cr, t);
    }
    let Some(d) = drag else { return };
    // the chip carried under the pointer, held where it was pressed: see-through a little, its
    // words faded, as Windows carries what is dragged (what it would go into or beside is drawn
    // over it, below, so the pointer never hides it)
    if let (Some(c), Some(from)) = (chips.get(d.from), at.get(d.from)) {
        let cr = Rect::new(d.at.0 - (d.pressed.0 - from.x), d.at.1 - (d.pressed.1 - from.y), from.w, from.h);
        p.round(cr, cr.h as f32 / 2.0, &mut |_, _, _| rgba(t.bar.0, t.bar.1, t.bar.2, 235));
        p.round(cr, cr.h as f32 / 2.0, &mut |_, _, _| t.lit(30));
        let fade = |a: u8, b: u8| ((a as u32 * 3 + b as u32 * 2) / 5) as u8;
        let faded = Theme { text: (fade(t.text.0, t.bar.0), fade(t.text.1, t.bar.1), fade(t.text.2, t.bar.2)), dim: (fade(t.dim.0, t.bar.0), fade(t.dim.1, t.bar.1), fade(t.dim.2, t.bar.2)), ..*t };
        one(p, c, cr, &faded);
    }
    match d.drop.filter(|w| !w.stays(d.from)) {
        // the folder it would go into: lit over it
        Some(ChipDrop::Into(i)) => {
            if let Some(&cr) = at.get(i) {
                p.round(cr, cr.h as f32 / 2.0, &mut |_, _, _| t.lit(40));
                let a = rgba(t.accent.0, t.accent.1, t.accent.2, 255);
                p.round(Rect::new(cr.x + 6, cr.bottom() - 3, cr.w - 12, 2), 1.0, &mut |_, _, _| a);
            }
        }
        // the line between the two chips it would go between (after the last: past its edge)
        Some(ChipDrop::Before(i)) => {
            let x = match (at.get(i), i.checked_sub(1).and_then(|j| at.get(j))) {
                (Some(next), Some(prev)) => (prev.right() + next.x) / 2,
                (Some(next), None) => next.x - 2,
                (None, Some(prev)) => prev.right() + 1,
                (None, None) => r.x + 6,
            };
            let h = at.first().map_or(H, |c| c.h);
            let y = r.y + (r.h - h) / 2;
            p.round(Rect::new(x - 1, y + 1, 2, h - 2), 1.0, &mut |_, _, _| rgba(t.accent.0, t.accent.1, t.accent.2, 255));
        }
        None => {}
    }
}

/// One chip's picture or icon and its words, in `cr`.
fn one(p: &mut dyn Painter, c: &Chip, cr: Rect, t: &Theme) {
    let mut x = cr.x + 8;
    if c.picture.len() == 16 * 16 * 4 {
        p.image(&c.picture, 16, 16, Rect::new(x, cr.y + (cr.h - 16) / 2, 16, 16));
        x += 22;
    } else if !c.icon.is_empty() {
        p.icon(&format!("{}-16", c.icon), x, cr.y + (cr.h - 16) / 2, t.dim);
        x += 22;
    }
    let s = fit(p, &c.words, 12.0, false, (cr.right() - 8 - x) as f32);
    p.text(&s, 12.0, x, cr.y + (cr.h as f32 / 2.0 + 12.0 * 0.42).round() as i32, t.text, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mono;
    impl Painter for Mono {
        fn fill(&mut self, _: Rect, _: u32) {}
        fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
        fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
        fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
            self.width(s, size, b)
        }
        fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
            s.chars().count() as f32 * 7.0
        }
        fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
    }

    #[test]
    fn chips_fill_the_row_and_what_does_not_fit_is_left_out() {
        let mut p = Mono;
        let chip = |id: &str, w: &str| Chip { id: id.into(), words: w.into(), icon: "web".into(), ..Chip::default() };
        let chips: Vec<Chip> = (0..20).map(|i| chip(&format!("b{i}"), "วิกิพีเดีย")).collect();
        let r = Rect::new(0, 100, 400, 30);
        let at = places(&mut p, r, &chips);
        assert!(at.len() < 20 && !at.is_empty(), "only those that fit: {}", at.len());
        assert!(at.last().unwrap().right() <= 396);
        assert_eq!(at[0].w, 10 * 7 + 38, "as wide as its words and icon");
        // the words get all the room they were measured at: never cut when they fit
        assert_eq!(fit(&mut p, "วิกิพีเดีย", 12.0, false, (at[0].right() - 8 - (at[0].x + 8 + 22)) as f32), "วิกิพีเดีย");
        assert_eq!(hit(&mut p, r, &chips, at[1].x + 5, at[1].y + 5), Some(1));
        assert_eq!(hit(&mut p, r, &chips, 399, 115), None);
        let long = vec![chip("x", &"ก".repeat(80))];
        assert_eq!(places(&mut p, r, &long)[0].w, 180, "a long name cut at 180");
    }

    #[test]
    fn a_dragged_chip_goes_before_after_or_into() {
        let mut p = Mono;
        let mut chips: Vec<Chip> = (0..4).map(|i| Chip { id: format!("b{i}"), words: "abcdefghij".into(), icon: "web".into(), ..Chip::default() }).collect();
        chips[2].holds = true;
        let r = Rect::new(0, 100, 800, 30);
        let at = places(&mut p, r, &chips);
        let y = at[0].y + 5;
        let d = |x: i32, from: usize| drop_at(&at, &chips, r, from, x, y);
        assert_eq!(d(at[1].x + 2, 0), Some(ChipDrop::Before(1)), "the left part of a chip: before it");
        assert_eq!(d(at[1].right() - 2, 0), Some(ChipDrop::Before(2)), "its right part: after it");
        assert_eq!(d(at[2].x + at[2].w / 2, 0), Some(ChipDrop::Into(2)), "a folder's middle: into it");
        assert_eq!(d(at[2].x + 2, 0), Some(ChipDrop::Before(2)), "a folder's edge: beside it");
        assert_eq!(d(at[2].x + at[2].w / 2, 2), Some(ChipDrop::Before(3)), "never into itself");
        assert_eq!(d(at[3].right() + 1, 3), Some(ChipDrop::Before(4)), "the gap between two chips");
        assert_eq!(d(700, 0), Some(ChipDrop::Before(4)), "past the last: at the end");
        assert_eq!(drop_at(&at, &chips, r, 0, 50, 60), None, "off the row: nowhere");
        assert_eq!(drop_at(&at, &chips, r, 0, 50, r.bottom() + 6), Some(ChipDrop::Before(0)), "a little under it still counts");
        assert!(ChipDrop::Before(1).stays(1) && ChipDrop::Before(2).stays(1) && !ChipDrop::Before(3).stays(1));
        // held, not dragged until moved past DRAG_FROM; then where it would go
        let mut h = ChipDrag { id: "bar".into(), from: 0, pressed: (at[0].x + 5, y), at: (at[0].x + 5, y), row: r, places: at.clone(), moving: false, drop: None };
        assert!(!h.moved(&chips, at[0].x + 5 + DRAG_FROM, y) && !h.moving, "a press that shakes is still a click");
        assert!(h.moved(&chips, at[3].right() - 2, y) && h.drop == Some(ChipDrop::Before(4)));
        // thousands of chips: one pass over those that fit
        let many: Vec<Chip> = (0..20_000).map(|i| Chip { id: format!("{i}"), words: "x".into(), ..Chip::default() }).collect();
        let t = std::time::Instant::now();
        let at = places(&mut p, r, &many);
        assert!(drop_at(&at, &many, r, 0, 799, y).is_some() && t.elapsed().as_millis() < 200);
    }
}
