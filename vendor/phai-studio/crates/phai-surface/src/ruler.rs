//! A word processor's ruler (Word's ไม้บรรทัด): a panel of class `ruler` across the top of a document's pages,
//! or `ruler vertical` down its left side. The program tells it each frame, in [`crate::Live::rulers`], where the
//! page stands on the screen and at what zoom, where its text starts and ends (the margins, shaded outside), the
//! paragraph's indents (first line, hanging with the left indent under it, right) and its tab stops; the ruler
//! draws them with its marks every quarter centimetre (or eighth inch) and a number every one, counted from where
//! the text starts as Word counts. [`hit`] says what a press is on (a mark, a tab, a margin's edge, the corner that
//! chooses the kind of tab, the bare ruler where a click sets a tab), [`to_page`] where the pointer is on the page:
//! the program moves what is dragged and sets the paragraph's or the section's values.
//!
//! What-ifs: a page wider than the control or partly off it (only what is in the control is drawn; numbers past
//! its edges are not); zoomed small (fewer numbers: never closer than they can be read) or large; margins of 0 or
//! crossing (the text's width never below 0); indents past the margins (a hanging indent in the margin, as Word
//! draws); hundreds of tab stops (one walk, each drawn once; only those in the control); no paragraph (no marks);
//! a vertical ruler with a page scrolled half off (its numbers follow the page).

use crate::{Painter, Rect, Theme};

/// How tall the ruler across is (and how wide the one down the side), in pixels.
pub const RULER_H: i32 = 20;
/// Page pixels in an inch (the pages are 96 to the inch) and in a centimetre.
pub const PX_INCH: f32 = 96.0;
pub const PX_CM: f32 = 96.0 / 2.54;

/// A tab stop's kind (Word's five), as the corner chooses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabKind {
    #[default]
    Left,
    Center,
    Right,
    Decimal,
    Bar,
}

impl TabKind {
    /// The next in the corner's round (Word's order).
    pub fn next(self) -> TabKind {
        match self {
            TabKind::Left => TabKind::Center,
            TabKind::Center => TabKind::Right,
            TabKind::Right => TabKind::Decimal,
            TabKind::Decimal => TabKind::Bar,
            TabKind::Bar => TabKind::Left,
        }
    }

    /// Its Thai name (the corner's tooltip).
    pub fn thai(self) -> &'static str {
        match self {
            TabKind::Left => "แท็บชิดซ้าย",
            TabKind::Center => "แท็บกึ่งกลาง",
            TabKind::Right => "แท็บชิดขวา",
            TabKind::Decimal => "แท็บทศนิยม",
            TabKind::Bar => "แท็บแถบ",
        }
    }
}

/// What the program tells a ruler.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ruler {
    /// Where the page's left edge (top, down the side) is on the screen.
    pub origin: i32,
    pub zoom: f32,
    /// The page's width (height) in its own pixels.
    pub length: f32,
    /// Where the text starts and ends on the page (inside the margins), its own pixels.
    pub start: f32,
    pub end: f32,
    /// The paragraph's indents on the page, its own pixels: the first line, the other lines (the hanging and left
    /// marks), the right; None: no paragraph (a picture chosen), no marks.
    pub indents: Option<(f32, f32, f32)>,
    /// The paragraph's tab stops on the page.
    pub tabs: Vec<(f32, TabKind)>,
    /// Inches (else centimetres).
    pub inches: bool,
    /// The kind of tab a click on the bare ruler sets (the corner shows it).
    pub tab_kind: TabKind,
    /// Down the side (the page's height, its top and bottom margins).
    pub vertical: bool,
}

/// What a press on the ruler is on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    /// The corner at the left: the kind of tab a click sets.
    Corner,
    /// The first line's mark (the triangle at the top).
    First,
    /// The hanging mark (the triangle at the bottom): the other lines.
    Hanging,
    /// The box under it: the first line and the others together.
    Left,
    /// The right indent's mark.
    Right,
    /// Tab stop `n` of [`Ruler::tabs`].
    Tab(usize),
    /// The edge where the text starts (the left or top margin) or ends.
    MarginStart,
    MarginEnd,
    /// The bare ruler at this place on the page (a click sets a tab there).
    Bare(f32),
}

impl Ruler {
    /// A page place on the screen.
    fn at(&self, page: f32) -> i32 {
        self.origin + (page * self.zoom).round() as i32
    }
}

/// Where the corner is (across only: the control's left end).
pub fn corner(r: Rect, ru: &Ruler) -> Option<Rect> {
    (!ru.vertical).then(|| Rect::new(r.x + 2, r.y + 1, RULER_H - 2, r.h.min(RULER_H) - 2))
}

/// The place on the page under screen place `v` (x across, y down the side).
pub fn to_page(ru: &Ruler, v: i32) -> f32 {
    (v - ru.origin) as f32 / ru.zoom.max(0.01)
}

/// Draws the ruler in `r`.
pub fn draw(p: &mut dyn Painter, r: Rect, ru: &Ruler, t: &Theme) {
    let back = Theme::solid(t.bar);
    p.fill(r, back);
    if ru.zoom <= 0.0 || ru.length <= 0.0 {
        return;
    }
    let along = |a: i32, b: i32| -> Option<Rect> {
        let (a, b) = (a.min(b), a.max(b));
        let rect = if ru.vertical { Rect::new(r.x + 3, a, r.w - 6, b - a) } else { Rect::new(a, r.y + 3, b - a, r.h - 6) };
        crate::document::overlap(rect, r)
    };
    let (p0, p1) = (ru.at(0.0), ru.at(ru.length));
    let (s, e) = (ru.start.clamp(0.0, ru.length), ru.end.clamp(0.0, ru.length).max(ru.start.clamp(0.0, ru.length)));
    // the margins grey, the text's room white
    if let Some(g) = along(p0, p1) {
        p.fill(g, crate::rgba(214, 214, 214, 255));
    }
    if let Some(w) = along(ru.at(s), ru.at(e)) {
        p.fill(w, crate::rgba(255, 255, 255, 255));
    }
    // the marks: every quarter centimetre (eighth inch), longer at the half, a number at each whole one, counted
    // from the text's start both ways; numbers kept apart by at least their width
    let unit = if ru.inches { PX_INCH } else { PX_CM };
    let parts = if ru.inches { 8 } else { 4 };
    let tick = unit / parts as f32;
    let ink = t.dim;
    let ink_u = crate::rgba(ink.0, ink.1, ink.2, 255);
    let every = {
        // a number every n units, so they stay readable when small
        let w = unit * ru.zoom;
        if w >= 28.0 {
            1
        } else if w >= 14.0 {
            2
        } else {
            5
        }
    };
    let (lo, hi) = if ru.vertical { (r.y, r.bottom()) } else { (r.x + RULER_H, r.right()) };
    let first = ((0.0 - s) / tick).floor() as i64;
    let last = ((ru.length - s) / tick).ceil() as i64;
    let mid = if ru.vertical { r.x + r.w / 2 } else { r.y + r.h / 2 };
    let size = 9.0;
    for k in first..=last {
        let page = s + k as f32 * tick;
        if page < 0.0 || page > ru.length {
            continue;
        }
        let v = ru.at(page);
        if v < lo || v >= hi {
            continue;
        }
        let whole = k % parts as i64 == 0;
        if whole {
            let n = (k / parts as i64).abs();
            if n == 0 || n % every != 0 {
                continue;
            }
            let words = n.to_string();
            let w = p.width(&words, size, false).round() as i32;
            if ru.vertical {
                p.text(&words, size, mid - w / 2, v + 3, ink, false);
            } else {
                p.text(&words, size, v - w / 2, mid + 3, ink, false);
            }
        } else {
            let half = k % (parts as i64 / 2) == 0;
            let len = if half { 5 } else { 2 };
            let rect = if ru.vertical { Rect::new(mid - len / 2, v, len, 1) } else { Rect::new(v, mid - len / 2, 1, len) };
            if let Some(rr) = crate::document::overlap(rect, r) {
                p.fill(rr, ink_u);
            }
        }
    }
    if ru.vertical {
        return;
    }
    // the tab stops along the bottom
    let base = r.y + r.h - 4;
    let text = crate::rgba(t.text.0, t.text.1, t.text.2, 255);
    for &(at, kind) in &ru.tabs {
        let x = ru.at(at);
        if x < lo || x >= hi {
            continue;
        }
        draw_tab(p, x, base, kind, text, r);
    }
    // the paragraph's indents: first line at the top, hanging and the box under it at the bottom, right at the bottom
    if let Some((first, left, right)) = ru.indents {
        let mark = crate::rgba(110, 110, 110, 255);
        let fill = crate::rgba(250, 250, 250, 255);
        let fx = ru.at(first);
        // a thin band left between the triangles: the margin's edge is held there (Word's)
        if fx >= lo && fx < hi {
            triangle(p, fx, r.y + 1, 6, true, mark, fill, r);
        }
        let lx = ru.at(left);
        if lx >= lo && lx < hi {
            triangle(p, lx, r.y + r.h - 11, 5, false, mark, fill, r);
            boxed(p, Rect::new(lx - 4, r.y + r.h - 6, 9, 5), mark, fill, r);
        }
        let rx = ru.at(right);
        if rx >= lo && rx < hi {
            triangle(p, rx, r.y + r.h - 11, 6, false, mark, fill, r);
        }
    }
    // the corner: the kind a click sets
    if let Some(c) = corner(r, ru) {
        p.fill(c, crate::rgba(250, 250, 250, 255));
        for edge in [Rect::new(c.x, c.y, c.w, 1), Rect::new(c.x, c.bottom() - 1, c.w, 1), Rect::new(c.x, c.y, 1, c.h), Rect::new(c.right() - 1, c.y, 1, c.h)] {
            p.fill(edge, crate::rgba(180, 180, 180, 255));
        }
        draw_tab(p, c.x + c.w / 2, c.y + c.h - 5, ru.tab_kind, text, c);
    }
}

/// A tab stop's mark at x, its foot at `base` (Word's L shapes).
fn draw_tab(p: &mut dyn Painter, x: i32, base: i32, kind: TabKind, ink: u32, clip: Rect) {
    let mut put = |rect: Rect| {
        if let Some(rr) = crate::document::overlap(rect, clip) {
            p.fill(rr, ink);
        }
    };
    match kind {
        TabKind::Left => {
            put(Rect::new(x, base - 6, 2, 7));
            put(Rect::new(x, base - 1, 6, 2));
        }
        TabKind::Right => {
            put(Rect::new(x - 1, base - 6, 2, 7));
            put(Rect::new(x - 5, base - 1, 6, 2));
        }
        TabKind::Center => {
            put(Rect::new(x, base - 6, 2, 7));
            put(Rect::new(x - 3, base - 1, 8, 2));
        }
        TabKind::Decimal => {
            put(Rect::new(x, base - 6, 2, 7));
            put(Rect::new(x - 3, base - 1, 8, 2));
            put(Rect::new(x + 3, base - 4, 2, 2));
        }
        TabKind::Bar => put(Rect::new(x, base - 8, 2, 9)),
    }
}

/// A triangle of `h` rows with its point at (x, y) going down (`down`) or its point at the top going up.
#[allow(clippy::too_many_arguments)]
fn triangle(p: &mut dyn Painter, x: i32, y: i32, h: i32, down: bool, edge: u32, fill: u32, clip: Rect) {
    for k in 0..h {
        // the row's half width: wide at the base, a point at the tip
        let half = if down { h - 1 - k } else { k };
        let row = Rect::new(x - half, y + k, 2 * half + 1, 1);
        if let Some(rr) = crate::document::overlap(row, clip) {
            p.fill(rr, fill);
        }
        for e in [Rect::new(x - half, y + k, 1, 1), Rect::new(x + half, y + k, 1, 1)] {
            if let Some(rr) = crate::document::overlap(e, clip) {
                p.fill(rr, edge);
            }
        }
    }
    let base = if down { y } else { y + h - 1 };
    let full = Rect::new(x - (h - 1), base, 2 * h - 1, 1);
    if let Some(rr) = crate::document::overlap(full, clip) {
        p.fill(rr, edge);
    }
}

fn boxed(p: &mut dyn Painter, b: Rect, edge: u32, fill: u32, clip: Rect) {
    if let Some(rr) = crate::document::overlap(b, clip) {
        p.fill(rr, edge);
    }
    if let Some(rr) = crate::document::overlap(Rect::new(b.x + 1, b.y + 1, b.w - 2, b.h - 2), clip) {
        p.fill(rr, fill);
    }
}

/// What a press at (x, y) in the ruler at `r` is on: the marks first (they lie over the rest), then a tab stop,
/// a margin's edge, the corner, the bare ruler.
pub fn hit(r: Rect, ru: &Ruler, x: i32, y: i32) -> Option<Part> {
    if !r.contains(x, y) || ru.zoom <= 0.0 {
        return None;
    }
    if corner(r, ru).is_some_and(|c| c.contains(x, y)) {
        return Some(Part::Corner);
    }
    let v = if ru.vertical { y } else { x };
    let near = |page: f32, d: i32| (ru.at(page) - v).abs() <= d;
    if !ru.vertical {
        // the band between the triangles: a margin's edge there, before the marks over it
        let band = y >= r.y + 7 && y < r.y + 10;
        if band && near(ru.start, 3) {
            return Some(Part::MarginStart);
        }
        if band && near(ru.end, 3) {
            return Some(Part::MarginEnd);
        }
        let top = y < r.y + 7;
        if let Some((first, left, right)) = ru.indents {
            if top && near(first, 5) {
                return Some(Part::First);
            }
            if !top && !band && near(left, 5) {
                return Some(if y >= r.y + r.h - 6 { Part::Left } else { Part::Hanging });
            }
            if !top && !band && near(right, 5) {
                return Some(Part::Right);
            }
        }
        if !top {
            // the nearest tab stop within reach
            if let Some((i, _)) = ru.tabs.iter().enumerate().map(|(i, &(at, _))| (i, (ru.at(at) - v).abs())).filter(|(_, d)| *d <= 4).min_by_key(|(_, d)| *d) {
                return Some(Part::Tab(i));
            }
        }
    }
    if near(ru.start, 3) {
        return Some(Part::MarginStart);
    }
    if near(ru.end, 3) {
        return Some(Part::MarginEnd);
    }
    let page = to_page(ru, v);
    (page >= 0.0 && page <= ru.length).then_some(Part::Bare(page))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rgb;

    struct Count(Vec<(String, i32)>, usize);
    impl Painter for Count {
        fn fill(&mut self, _r: Rect, _c: u32) {
            self.1 += 1;
        }
        fn round(&mut self, _r: Rect, _radius: f32, _paint: &mut dyn FnMut(i32, i32, f32) -> u32) {}
        fn glass(&mut self, _r: Rect, _radius: f32, _dark: f32, _glow: f32) {}
        fn text(&mut self, s: &str, _size: f32, x: i32, _baseline: i32, _color: Rgb, _bold: bool) -> f32 {
            self.0.push((s.to_string(), x));
            s.len() as f32 * 5.0
        }
        fn width(&mut self, s: &str, _size: f32, _bold: bool) -> f32 {
            s.len() as f32 * 5.0
        }
        fn icon(&mut self, _name: &str, _x: i32, _y: i32, _color: Rgb) {}
    }

    fn a4() -> Ruler {
        // A4 at 100 %, its left edge at 100 on the screen, margins of an inch, a paragraph indented as a list
        Ruler { origin: 100, zoom: 1.0, length: 794.0, start: 96.0, end: 698.0, indents: Some((96.0, 120.0, 698.0)), tabs: vec![(300.0, TabKind::Center)], ..Default::default() }
    }

    /// The numbers count centimetres from the text's start; zoomed small they thin out; what is off the control
    /// is not drawn.
    #[test]
    fn numbers_count_from_the_text_s_start() {
        let r = Rect::new(0, 0, 1000, RULER_H);
        let ru = a4();
        let mut c = Count(Vec::new(), 0);
        draw(&mut c, r, &ru, &Theme::PHAI);
        let one = c.0.iter().find(|(s, x)| s == "1" && *x > 196).map(|(_, x)| *x).expect("1");
        // 1 cm past the text's start (196 on the screen), its number centred on it
        assert!((one + 2 - (100 + 96 + PX_CM.round() as i32)).abs() <= 2, "{one}");
        assert!(c.0.iter().filter(|(s, _)| s == "2").count() == 2, "2 cm both ways: in the margin too");
        let mut small = a4();
        small.zoom = 0.4;
        let mut c2 = Count(Vec::new(), 0);
        draw(&mut c2, r, &small, &Theme::PHAI);
        assert!(c2.0.len() < c.0.len() && !c2.0.iter().any(|(s, _)| s == "1"), "{:?}", c2.0);
        // a page mostly off the control: nothing drawn past its edge
        let mut off = a4();
        off.origin = -700;
        let mut c3 = Count(Vec::new(), 0);
        draw(&mut c3, r, &off, &Theme::PHAI);
        assert!(c3.0.iter().all(|(_, x)| *x >= RULER_H - 10 && *x < 1000));
    }

    /// A press finds the first line's mark at the top, the hanging one and the box under it at the bottom, the
    /// right indent, a tab stop, a margin's edge, the corner, and the bare ruler with its place on the page.
    #[test]
    fn a_press_finds_what_it_is_on() {
        let r = Rect::new(0, 0, 1000, RULER_H);
        let ru = a4();
        assert_eq!(hit(r, &ru, 196, 3), Some(Part::First));
        assert_eq!(hit(r, &ru, 220, 11), Some(Part::Hanging));
        assert_eq!(hit(r, &ru, 220, 17), Some(Part::Left));
        assert_eq!(hit(r, &ru, 798, 14), Some(Part::Right));
        assert_eq!(hit(r, &ru, 401, 15), Some(Part::Tab(0)));
        assert_eq!(hit(r, &ru, 798, 3), Some(Part::MarginEnd));
        // the margin's edge under the marks: held in the band between them
        assert_eq!(hit(r, &ru, 196, 8), Some(Part::MarginStart));
        assert_eq!(hit(r, &ru, 5, 5), Some(Part::Corner));
        assert_eq!(hit(r, &ru, 500, 4), Some(Part::Bare(400.0)));
        assert_eq!(to_page(&ru, 196), 96.0);
        assert_eq!(hit(r, &ru, 1200, 4), None, "outside the control");
        // down the side: margins only
        let v = Ruler { origin: 50, zoom: 1.0, length: 1123.0, start: 96.0, end: 1027.0, vertical: true, ..Default::default() };
        let rv = Rect::new(0, 0, RULER_H, 1200);
        assert_eq!(hit(rv, &v, 10, 146), Some(Part::MarginStart));
        assert_eq!(hit(rv, &v, 10, 600), Some(Part::Bare(550.0)));
    }

    /// What if: hundreds of tab stops, indents past the margins, margins crossing, a zero zoom: drawn without a
    /// panic, each tab once.
    #[test]
    fn odd_values_never_panic() {
        let r = Rect::new(0, 0, 1000, RULER_H);
        let mut ru = a4();
        ru.tabs = (0..500).map(|i| (i as f32 * 1.5, TabKind::Left)).collect();
        ru.indents = Some((-50.0, 900.0, 2000.0));
        ru.start = 700.0;
        ru.end = 100.0;
        let mut c = Count(Vec::new(), 0);
        draw(&mut c, r, &ru, &Theme::PHAI);
        assert!(c.1 < 5000, "{}", c.1);
        ru.zoom = 0.0;
        draw(&mut c, r, &ru, &Theme::PHAI);
        assert_eq!(hit(r, &ru, 300, 5), None);
        assert_eq!(TabKind::Bar.next(), TabKind::Left);
    }
}
