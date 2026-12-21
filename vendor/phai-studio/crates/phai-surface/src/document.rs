//! A document's pages (a panel of class `document` in a Phai form): Phai Office's word processor
//! lays out and draws each page itself (Thai set letter by letter, lines broken between Thai
//! words, pages broken), and this control does the rest - pages one under another on a grey
//! desk, each with its shadow, scrolled and zoomed; the program's picture of each page drawn in
//! its place and cut to the control; the words chosen lit and the caret blinking where the program
//! says; and where on which page a click landed, so the program can place its caret and choose
//! by dragging. Keys (letters typed in Thai Kedmanee or Pattachote, arrows, Enter) are the
//! program's: the control does not take them ([`crate::Form::type_key`] gives them back).
//!
//! Places on a page are in the page's own pixels at 100 % (96 to the inch: A4 is 794 x 1123);
//! the control turns them into the screen's with its zoom and scroll.
//!
//! Asked by phai-office (docs/requests.md, R1).

use crate::{Painter, Picture, Rect, Theme};

/// The grey between pages, and above and below them.
pub const GAP: i32 = 16;

/// The scroll bar's width at the control's right edge (over the grey, which is wider: [`GAP`]).
pub const BAR: i32 = 12;

/// A place on a page, in its own pixels at 100 %.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DocPoint {
    pub page: usize,
    pub x: f32,
    pub y: f32,
}

/// The pages of a document as the control shows them (in [`crate::Live::docs`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Doc {
    /// A page's size in its own pixels at 100 % (A4: 794 x 1123).
    pub page: (i32, i32),
    pub pages: usize,
    /// 1.0 is 100 %.
    pub zoom: f32,
    /// How far down the desk is scrolled, in the screen's pixels.
    pub scroll: i32,
    /// The caret: its page and its place on it (a thin rectangle as tall as the line); none: no caret.
    pub caret: Option<(usize, Rect)>,
    /// The words chosen: rectangles on pages, lit in the accent.
    pub chosen: Vec<(usize, Rect)>,
    /// The places a search found (Word's Navigation pane: every one lit in yellow under the words chosen),
    /// rectangles on pages; empty: none.
    pub found: Vec<(usize, Rect)>,
    /// Each page's picture as the program drew it (any size: drawn to fill the page), by page.
    pub pictures: std::collections::HashMap<usize, Picture>,
    /// The width of a column beside each page's right edge, in the page's own pixels at 100 %
    /// (0: none): where a word processor draws its comments and changes (Word's markup area).
    /// The pages move left to make room for it; a click there is a place on the page whose x is
    /// past the page's width ([`Doc::at`], [`Doc::nearest`]); the program draws in it.
    pub markup: i32,
    /// Each page's own size, where pages differ (a landscape section among upright ones): set by
    /// [`Doc::set_sizes`]; empty: every page is `page`. A page past its end is `page` too.
    sizes: Vec<(i32, i32)>,
    /// The pages' heights added up before each page in `sizes` (and after the last): a page's
    /// place is found without going through the pages before it.
    heights: Vec<i64>,
    /// Web layout (Word's เค้าโครงเว็บ, Outlook's message body): one page as wide as the control, no
    /// grey desk round it, no shadow, no gap above; the program lays its lines to the control's width
    /// ([`Doc::web_width`]).
    pub web: bool,
    /// How many pages side by side in a row (Word's หลายหน้า, its โหมดการอ่าน's two): 1 is a column of
    /// pages. Set by [`Doc::set_across`].
    across: usize,
    /// With pages of different sizes and more than one across: each row's tallest page added up before
    /// each row (and after the last), in the pages' own pixels.
    row_heights: Vec<i64>,
    /// The scroll bar's thumb held: how far down the thumb it was taken (the screen's pixels); while it is,
    /// a tip beside it names the page at the view's top (Word's "หน้า 3").
    pub held: Option<i32>,
    /// Scrolling by itself (the wheel pressed, as Word's): where it was pressed and where the pointer is now
    /// (screen y); the further apart, the faster ([`Doc::auto_step`]). Any press ends it.
    pub auto: Option<(i32, i32)>,
}

impl Default for Doc {
    fn default() -> Doc {
        Doc::a4(1)
    }
}

impl Doc {
    /// `pages` pages of A4 (210 x 297 mm) at 100 %.
    pub fn a4(pages: usize) -> Doc {
        Doc { page: (794, 1123), pages, zoom: 1.0, scroll: 0, caret: None, chosen: Vec::new(), found: Vec::new(), pictures: Default::default(), markup: 0, sizes: Vec::new(), heights: Vec::new(), web: false, across: 1, row_heights: Vec::new(), held: None, auto: None }
    }

    /// Pages side by side, `n` in a row (at least 1): Word's หลายหน้า, its โหมดการอ่าน.
    pub fn set_across(&mut self, n: usize) {
        self.across = n.max(1);
        self.rebuild_rows();
    }

    /// How many pages lie side by side in a row.
    pub fn across(&self) -> usize {
        self.across
    }

    fn rebuild_rows(&mut self) {
        self.row_heights.clear();
        if self.across <= 1 || self.sizes.is_empty() {
            return;
        }
        let mut h = 0i64;
        self.row_heights.push(0);
        for row in self.sizes.chunks(self.across) {
            h += row.iter().map(|s| s.1.max(0) as i64).max().unwrap_or(0);
            self.row_heights.push(h);
        }
    }

    /// The rows' tallest pages added up before row `r` (pages of different sizes, more than one across).
    fn row_above(&self, r: usize) -> i64 {
        let n = self.row_heights.len().saturating_sub(1);
        if r <= n {
            self.row_heights.get(r).copied().unwrap_or(0)
        } else {
            self.row_heights.get(n).copied().unwrap_or(0) + (r - n) as i64 * self.page.1.max(0) as i64
        }
    }

    /// How many rows the pages take.
    fn rows(&self) -> usize {
        self.pages.div_ceil(self.across.max(1))
    }

    /// The grey above, between and below the pages: none in web layout.
    pub fn gap(&self) -> i32 {
        if self.web {
            0
        } else {
            GAP
        }
    }

    /// In web layout, the width (in the page's own pixels at this zoom) a program lays its lines out to
    /// in a control at `r`: the whole control, so lines wrap at the window's edge at any zoom.
    pub fn web_width(&self, r: Rect) -> i32 {
        ((r.w.max(1) as f32) / self.zoom.max(0.1)).floor().max(1.0) as i32
    }

    /// The markup column's width on the screen.
    fn markup_w(&self) -> i32 {
        (self.markup.max(0) as f32 * self.zoom).round() as i32
    }

    /// A page of the size `page` on the screen.
    fn scaled(&self) -> (i32, i32) {
        ((self.page.0 as f32 * self.zoom).round() as i32, (self.page.1 as f32 * self.zoom).round() as i32)
    }

    /// Each page's own size (its own pixels at 100 %), where pages differ; none (empty): every page
    /// is `page`.
    pub fn set_sizes(&mut self, sizes: Vec<(i32, i32)>) {
        let mut heights = Vec::with_capacity(sizes.len() + 1);
        let mut h = 0i64;
        for &(_, ph) in &sizes {
            heights.push(h);
            h += ph.max(0) as i64;
        }
        heights.push(h);
        self.heights = if sizes.is_empty() { Vec::new() } else { heights };
        self.sizes = sizes;
        self.rebuild_rows();
    }

    /// Page `i`'s own size at 100 %.
    pub fn size_of(&self, i: usize) -> (i32, i32) {
        self.sizes.get(i).copied().unwrap_or(self.page)
    }

    /// Whether every page is the same size (found by arithmetic then).
    fn uniform(&self) -> bool {
        self.sizes.is_empty()
    }

    /// The pages' own heights added up before page `i`.
    fn above(&self, i: usize) -> i64 {
        let n = self.sizes.len();
        if i <= n {
            self.heights.get(i).copied().unwrap_or(0)
        } else {
            self.heights.get(n).copied().unwrap_or(0) + (i - n) as i64 * self.page.1.max(0) as i64
        }
    }

    /// Page `i`'s top on the desk (from the desk's top, the first grey included).
    fn top_of(&self, i: usize) -> i32 {
        let row = i / self.across.max(1);
        if self.uniform() {
            let (_, ph) = self.scaled();
            self.gap() + row as i32 * (ph + self.gap())
        } else if self.across > 1 {
            self.gap() + row as i32 * self.gap() + (self.row_above(row) as f64 * self.zoom as f64).round() as i32
        } else {
            self.gap() + i as i32 * self.gap() + (self.above(i) as f64 * self.zoom as f64).round() as i32
        }
    }

    /// Page `i`'s size on the screen (its height so that each page ends where the next one's grey
    /// starts).
    fn scaled_of(&self, i: usize) -> (i32, i32) {
        if self.uniform() {
            return self.scaled();
        }
        let z = self.zoom as f64;
        if self.across > 1 {
            let (w, h) = self.size_of(i);
            return ((w as f64 * z).round() as i32, (h as f64 * z).round() as i32);
        }
        let w = (self.size_of(i).0 as f64 * z).round() as i32;
        let h = (self.above(i + 1) as f64 * z).round() as i32 - (self.above(i) as f64 * z).round() as i32;
        (w, h)
    }

    /// The page whose band (it and the grey under it) holds `y`, measured from the first page's
    /// top (may be past the last page): arithmetic, or a binary search (thousands of pages). With
    /// pages side by side, the first page of the row there.
    fn page_at(&self, y: i32) -> usize {
        let across = self.across.max(1);
        if self.uniform() {
            let (_, ph) = self.scaled();
            return (y.max(0) / (ph + self.gap()).max(1)) as usize * across;
        }
        if across > 1 {
            let (mut lo, mut hi) = (0usize, self.rows() + 1);
            while hi - lo > 1 {
                let mid = (lo + hi) / 2;
                if self.top_of(mid * across) - self.gap() <= y {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            return lo * across;
        }
        let (mut lo, mut hi) = (0usize, self.pages + 1);
        // the last i (up to pages) whose top is at or above y
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if self.top_of(mid) - self.gap() <= y {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// The whole desk's height at this zoom: every page and the grey between.
    pub fn height(&self) -> i32 {
        if self.uniform() {
            let (_, ph) = self.scaled();
            self.gap() + self.rows() as i32 * (ph + self.gap())
        } else {
            self.top_of(self.rows() * self.across.max(1))
        }
    }

    /// The furthest the desk scrolls in a place `r`.
    pub fn max_scroll(&self, r: Rect) -> i32 {
        (self.height() - r.h).max(0)
    }

    /// Where page `i` is on the screen when the control is at `r` (it may be out of `r`).
    pub fn page_rect(&self, r: Rect, i: usize) -> Rect {
        let (pw, ph) = self.scaled_of(i);
        let y = r.y + self.top_of(i) - self.scroll;
        let across = self.across.max(1);
        if across > 1 {
            // the row's pages side by side, the row centred; when wider than the control, from its left edge
            let first = i / across * across;
            // a full row's room, so a last row of fewer pages keeps the columns (Word's)
            let last = first + across;
            let slot = |k: usize| self.scaled_of(k).0 + self.markup_w();
            let all: i32 = (first..last).map(slot).sum::<i32>() + (last - first).saturating_sub(1) as i32 * self.gap();
            let x0 = if all + 2 * self.gap() <= r.w { r.x + (r.w - all) / 2 } else { r.x + self.gap() };
            let x = x0 + (first..i).map(|k| slot(k) + self.gap()).sum::<i32>();
            return Rect::new(x, y, pw, ph);
        }
        // the page and its markup column centred across; when wider than the control, from its left edge
        let all = pw + self.markup_w();
        let x = if all + 2 * self.gap() <= r.w { r.x + (r.w - all) / 2 } else { r.x + self.gap() };
        Rect::new(x, y, pw, ph)
    }

    /// Where page `i`'s markup column is on the screen (beside its right edge, as tall), when the
    /// document has one.
    pub fn markup_rect(&self, r: Rect, i: usize) -> Option<Rect> {
        let w = self.markup_w();
        (w > 0).then(|| {
            let pr = self.page_rect(r, i);
            Rect::new(pr.right(), pr.y, w, pr.h)
        })
    }

    /// The page and its markup column together.
    fn sheet_rect(&self, r: Rect, i: usize) -> Rect {
        let pr = self.page_rect(r, i);
        Rect::new(pr.x, pr.y, pr.w + self.markup_w(), pr.h)
    }

    /// A place on page `page` (its own pixels) on the screen.
    pub fn to_screen(&self, r: Rect, page: usize, at: Rect) -> Rect {
        let pr = self.page_rect(r, page);
        let z = self.zoom;
        let x0 = pr.x + (at.x as f32 * z).round() as i32;
        let y0 = pr.y + (at.y as f32 * z).round() as i32;
        let x1 = pr.x + (at.right() as f32 * z).round() as i32;
        let y1 = pr.y + (at.bottom() as f32 * z).round() as i32;
        Rect::new(x0, y0, (x1 - x0).max(1), (y1 - y0).max(1))
    }

    /// The page under (x, y) on the screen and the place on it, if a page is there.
    pub fn at(&self, r: Rect, x: i32, y: i32) -> Option<DocPoint> {
        if !r.contains(x, y) {
            return None;
        }
        // the page under y, found by arithmetic or a binary search (a document of thousands of pages)
        let rel = y - (r.y + self.gap() - self.scroll);
        if rel < 0 {
            return None;
        }
        let first = self.page_at(rel);
        // the row's pages (one, in a column of pages)
        (first..(first + self.across.max(1)).min(self.pages)).find_map(|i| {
            let sr = self.sheet_rect(r, i);
            sr.contains(x, y).then(|| DocPoint { page: i, x: (x - sr.x) as f32 / self.zoom, y: (y - sr.y) as f32 / self.zoom })
        })
    }

    /// The nearest place on a page to (x, y), even in the grey (a drag that runs past a page's
    /// edge still chooses up to it): the page whose band (it and half the grey round it) holds y.
    pub fn nearest(&self, r: Rect, x: i32, y: i32) -> DocPoint {
        let rel = y - (r.y + self.gap() - self.scroll) + self.gap() / 2;
        let first = self.page_at(rel.max(0)).min(self.pages.saturating_sub(1));
        // in a row of pages, the one nearest across
        let i = (first..(first + self.across.max(1)).min(self.pages.max(1)))
            .min_by_key(|&k| {
                let s = self.sheet_rect(r, k);
                if x < s.x { s.x - x } else if x >= s.right() { x - s.right() + 1 } else { 0 }
            })
            .unwrap_or(first);
        let (pw, ph) = self.scaled_of(i);
        let pr = self.page_rect(r, i);
        // in the markup column: a place there (past the page's width); else up to the page's edge
        let cx = if self.markup > 0 && x >= pr.right() { (x - pr.x).min(pw + self.markup_w()) } else { (x - pr.x).clamp(0, pw) };
        let cy = (y - pr.y).clamp(0, ph);
        DocPoint { page: i, x: cx as f32 / self.zoom, y: cy as f32 / self.zoom }
    }

    /// Scrolls `by` screen pixels (down when positive), never past either end.
    pub fn scroll_by(&mut self, r: Rect, by: i32) {
        self.scroll = (self.scroll + by).clamp(0, self.max_scroll(r));
    }

    /// Zooms to `zoom` (kept between 10 % and 500 %), the place on the screen at height `y`
    /// staying where it is (the wheel's place, or the middle).
    pub fn zoom_to(&mut self, r: Rect, zoom: f32, y: i32) {
        let z = zoom.clamp(0.1, 5.0);
        // the desk's y under the pointer, as a fraction of the desk's height
        let at = (self.scroll + y - r.y) as f32 / self.height().max(1) as f32;
        self.zoom = z;
        self.scroll = ((at * self.height() as f32).round() as i32 - (y - r.y)).clamp(0, self.max_scroll(r));
    }

    /// Scrolls so the caret is in view (after the program moved it), a line's room kept round it.
    pub fn show_caret(&mut self, r: Rect) {
        let Some((page, c)) = self.caret else { return };
        let s = self.to_screen(r, page, c);
        let room = (24.0 * self.zoom) as i32;
        if s.y - room < r.y {
            self.scroll -= r.y - (s.y - room);
        } else if s.bottom() + room > r.bottom() {
            self.scroll += s.bottom() + room - r.bottom();
        }
        self.scroll = self.scroll.clamp(0, self.max_scroll(r));
    }

    /// The scroll bar at the control's right edge: only when the pages are taller than the view.
    pub fn vbar(&self, r: Rect) -> Option<Rect> {
        (self.max_scroll(r) > 0 && r.w > 3 * BAR).then(|| Rect::new(r.right() - BAR, r.y, BAR, r.h))
    }

    /// The bar's thumb: as long as the view is of the desk (never shorter than 24), where the view is.
    pub fn vthumb(&self, r: Rect) -> Option<Rect> {
        let bar = self.vbar(r)?;
        let total = i64::from(self.height().max(1));
        let len = ((i64::from(bar.h) * i64::from(r.h)) / total).clamp(24.min(i64::from(bar.h)), i64::from(bar.h)) as i32;
        let room = (bar.h - len).max(0);
        let at = (i64::from(room) * i64::from(self.scroll) / i64::from(self.max_scroll(r).max(1))) as i32;
        Some(Rect::new(bar.x + 2, bar.y + at, bar.w - 4, len))
    }

    /// A press on the bar at (x, y): the thumb held, or a screen up or down (above or below it). True when it
    /// was on the bar.
    pub fn bar_press(&mut self, r: Rect, x: i32, y: i32) -> bool {
        let (Some(bar), Some(t)) = (self.vbar(r), self.vthumb(r)) else { return false };
        if !bar.contains(x, y) {
            return false;
        }
        if y >= t.y && y < t.bottom() {
            self.held = Some(y - t.y);
        } else {
            self.scroll_by(r, if y < t.y { -r.h } else { r.h });
        }
        true
    }

    /// The pointer at `y` while the thumb is held: the view follows it. True when it is held.
    pub fn bar_drag(&mut self, r: Rect, y: i32) -> bool {
        let (Some(grab), Some(bar), Some(t)) = (self.held, self.vbar(r), self.vthumb(r)) else { return false };
        let room = (bar.h - t.h).max(1);
        let top = (y - grab - bar.y).clamp(0, room);
        self.scroll = (i64::from(top) * i64::from(self.max_scroll(r)) / i64::from(room)) as i32;
        true
    }

    /// The page at the view's top (the one a scroll bar's tip names).
    pub fn top_page(&self, r: Rect) -> usize {
        let _ = r;
        self.page_at(self.scroll).min(self.pages.saturating_sub(1))
    }

    /// Scrolling by itself, `dt` seconds on: as many pixels as the pointer is from where the wheel was pressed
    /// (none within 8 of it), ten times that a second, up or down. True when the view moved.
    pub fn auto_step(&mut self, r: Rect, dt: f32) -> bool {
        let Some((from, now)) = self.auto else { return false };
        let off = now - from;
        if off.abs() <= 8 {
            return false;
        }
        let speed = (off - 8 * off.signum()) as f32 * 10.0;
        let by = (speed * dt.clamp(0.0, 0.1)).round() as i32;
        let before = self.scroll;
        self.scroll_by(r, if by == 0 { off.signum() } else { by });
        self.scroll != before
    }

    /// The pages any of which shows in `r`.
    pub fn shown(&self, r: Rect) -> Vec<usize> {
        // only the pages near the view are looked at (a document of thousands of pages)
        let first = self.page_at(self.scroll - self.gap()).min(self.pages);
        let last = (self.page_at(self.scroll + r.h) + self.across.max(1)).min(self.pages);
        (first.min(last)..last).filter(|&i| overlap(self.sheet_rect(r, i), r).is_some()).collect()
    }
}

/// Where two rectangles overlap, if they do.
pub fn overlap(a: Rect, b: Rect) -> Option<Rect> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = (a.right().min(b.right()), a.bottom().min(b.bottom()));
    (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// What of `outer` lies outside `inner`: up to four strips (above, below, left, right), none empty.
pub fn around(outer: Rect, inner: Rect) -> Vec<Rect> {
    let Some(i) = overlap(outer, inner) else { return vec![outer] };
    [
        Rect::new(outer.x, outer.y, outer.w, i.y - outer.y),
        Rect::new(outer.x, i.bottom(), outer.w, outer.bottom() - i.bottom()),
        Rect::new(outer.x, i.y, i.x - outer.x, i.h),
        Rect::new(i.right(), i.y, outer.right() - i.right(), i.h),
    ]
    .into_iter()
    .filter(|s| s.w > 0 && s.h > 0)
    .collect()
}

/// The part of a picture (`w` x `h`) that shows when it fills `dest` and only `shown` is seen:
/// its pixels cut out (a new picture) and where they go. None when nothing shows.
pub fn cut(pic: &Picture, dest: Rect, shown: Rect) -> Option<(Picture, Rect)> {
    let vis = overlap(dest, shown)?;
    if vis == dest {
        return Some((pic.clone(), dest));
    }
    let (kx, ky) = (pic.w as f32 / dest.w as f32, pic.h as f32 / dest.h as f32);
    let sx0 = (((vis.x - dest.x) as f32 * kx).floor() as usize).min(pic.w.saturating_sub(1));
    let sy0 = (((vis.y - dest.y) as f32 * ky).floor() as usize).min(pic.h.saturating_sub(1));
    let sx1 = (((vis.right() - dest.x) as f32 * kx).ceil() as usize).clamp(sx0 + 1, pic.w);
    let sy1 = (((vis.bottom() - dest.y) as f32 * ky).ceil() as usize).clamp(sy0 + 1, pic.h);
    let (cw, ch) = (sx1 - sx0, sy1 - sy0);
    let mut px = Vec::with_capacity(cw * ch * 4);
    for y in sy0..sy1 {
        let row = (y * pic.w + sx0) * 4;
        px.extend_from_slice(&pic.rgba[row..row + cw * 4]);
    }
    // where the cut pixels go: their own edges on the screen (whole source pixels, so the scale stays)
    let to = |s: usize, k: f32, o: i32| o + (s as f32 / k).round() as i32;
    let (x0, y0, x1, y1) = (to(sx0, kx, dest.x), to(sy0, ky, dest.y), to(sx1, kx, dest.x), to(sy1, ky, dest.y));
    Some((Picture::new(cw, ch, px), Rect::new(x0, y0, (x1 - x0).max(1), (y1 - y0).max(1))))
}

/// Draws the desk in `r`: grey, the pages shown, each with its shadow and its picture (white
/// when the program has none yet), cut to the control.
pub fn draw(p: &mut dyn Painter, r: Rect, d: &Doc, t: &Theme) {
    // web layout: the page is the whole control, white, with nothing round it
    if d.web {
        p.fill(r, crate::rgba(255, 255, 255, 255));
        for i in d.shown(r) {
            if let Some((pic, to)) = d.pictures.get(&i).and_then(|pic| cut(pic, d.page_rect(r, i), r)) {
                p.image(&pic.rgba, pic.w, pic.h, to);
            }
        }
        return;
    }
    // behind the pages: the look's own frame colour when a look is set (a light look's is light), Look 2's deep green when none
    p.fill(r, if t.glass && crate::look::palette().is_none() { crate::rgba(4, 14, 10, 255) } else { Theme::solid(t.frame) });
    for i in d.shown(r) {
        let pr = d.page_rect(r, i);
        // the shadow round the page and its markup column together, as one sheet
        let sr = d.sheet_rect(r, i);
        // only its strips outside the sheet: the sheet is painted over opaque, so the inside of a page
        // (a million pixels and more at 150 %) is not blended twice for nothing every frame
        for (g, a) in [(3, 20u8), (1, 40)] {
            for strip in around(Rect::new(sr.x - g + 1, sr.y - g + 2, sr.w + 2 * g, sr.h + 2 * g), sr) {
                if let Some(s) = overlap(strip, r) {
                    p.fill(s, crate::rgba(0, 0, 0, a));
                }
            }
        }
        if let Some(paper) = overlap(pr, r) {
            p.fill(paper, crate::rgba(255, 255, 255, 255));
        }
        // the markup column: a paler grey than the desk, a line between it and the page
        if let Some(m) = d.markup_rect(r, i) {
            if let Some(s) = overlap(m, r) {
                p.fill(s, crate::rgba(243, 243, 243, 255));
            }
            if let Some(s) = overlap(Rect::new(m.x, m.y, 1, m.h), r) {
                p.fill(s, crate::rgba(220, 220, 220, 255));
            }
        }
        if let Some((pic, to)) = d.pictures.get(&i).and_then(|pic| cut(pic, pr, r)) {
            p.image(&pic.rgba, pic.w, pic.h, to);
        }
    }
}

/// Draws what lies over the pages, over the program's own drawing too: the words chosen, lit,
/// and the caret, blinking with `phase` (seconds) while the control has the keyboard.
pub fn draw_over(p: &mut dyn Painter, r: Rect, d: &Doc, focused: bool, phase: f32, t: &Theme) {
    let a = t.accent;
    // the places found, under the words chosen: Word's yellow, as a highlighter (the same on every theme)
    for &(page, c) in &d.found {
        if let Some(s) = overlap(d.to_screen(r, page, c), r) {
            p.fill(s, crate::rgba(255, 214, 0, 110));
        }
    }
    for &(page, c) in &d.chosen {
        if let Some(s) = overlap(d.to_screen(r, page, c), r) {
            p.fill(s, crate::rgba(a.0, a.1, a.2, if focused { 90 } else { 50 }));
        }
    }
    if let Some((page, c)) = d.caret {
        if focused && (phase * 2.0).fract() < 0.6 {
            let s = d.to_screen(r, page, Rect::new(c.x, c.y, 0, c.h));
            if let Some(s) = overlap(Rect::new(s.x, s.y, 2, s.h), r) {
                p.fill(s, crate::rgba(20, 20, 20, 255));
            }
        }
    }
    draw_bar(p, r, d, t);
}

/// The scroll bar over the grey at the right (a thumb darker while held), and, while it is held, a tip beside
/// the thumb: "หน้า 3 จาก 12" (Word's); where the wheel was pressed to scroll by itself, a mark.
fn draw_bar(p: &mut dyn Painter, r: Rect, d: &Doc, t: &Theme) {
    if let (Some(bar), Some(th)) = (d.vbar(r), d.vthumb(r)) {
        p.fill(bar, crate::rgba(0, 0, 0, 40));
        p.fill(th, if d.held.is_some() { crate::rgba(110, 110, 110, 255) } else { crate::rgba(170, 170, 170, 255) });
        if d.held.is_some() {
            let words = format!("หน้า {} จาก {}", d.top_page(r) + 1, d.pages.max(1));
            let w = p.width(&words, 12.0, false).ceil() as i32 + 16;
            let tip = Rect::new((th.x - w - 6).max(r.x), th.y.clamp(r.y, (r.bottom() - 26).max(r.y)), w, 26);
            p.fill(tip, crate::rgba(255, 255, 255, 255));
            for edge in around(Rect::new(tip.x - 1, tip.y - 1, tip.w + 2, tip.h + 2), tip) {
                p.fill(edge, crate::rgba(150, 150, 150, 255));
            }
            p.text(&words, 12.0, tip.x + 8, tip.y + 18, (30, 30, 30), false);
        }
    }
    if let Some((from, _)) = d.auto {
        let _ = t;
        let mx = r.x + r.w / 2;
        let m = Rect::new(mx - 9, from - 9, 18, 18);
        p.fill(m, crate::rgba(255, 255, 255, 230));
        for edge in around(Rect::new(m.x - 1, m.y - 1, m.w + 2, m.h + 2), m) {
            p.fill(edge, crate::rgba(90, 90, 90, 255));
        }
        p.fill(Rect::new(mx - 1, from - 6, 2, 12), crate::rgba(60, 60, 60, 255));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pages side by side (Word's หลายหน้า, its โหมดการอ่าน): two to a row, the row centred, the next row under
    /// it; a click finds the page across; the desk as tall as its rows; pages of different sizes too.
    #[test]
    fn pages_side_by_side() {
        let r = Rect::new(0, 0, 2000, 4000);
        let mut d = Doc::a4(5);
        let one = d.height();
        d.set_across(2);
        assert_eq!(d.across(), 2);
        let (p0, p1, p2) = (d.page_rect(r, 0), d.page_rect(r, 1), d.page_rect(r, 2));
        assert_eq!(p0.y, p1.y, "a row");
        assert_eq!(p1.x, p0.right() + GAP, "beside it");
        assert_eq!((p2.x, p2.y), (p0.x, p0.bottom() + GAP), "the next row");
        assert_eq!(r.w - p1.right(), p0.x - r.x, "centred");
        assert_eq!(d.height(), GAP + 3 * (1123 + GAP), "three rows of five pages, not {one}");
        assert_eq!(d.at(r, p1.x + 5, p1.y + 5).map(|p| p.page), Some(1));
        assert_eq!(d.at(r, p0.x + 5, p2.y + 5).map(|p| p.page), Some(2));
        assert_eq!(d.at(r, p1.x + 5, p2.y + 5).map(|p| p.page), Some(3));
        let p4 = d.page_rect(r, 4);
        assert_eq!(d.at(r, p1.x + 5, p4.y + 5).map(|p| p.page), None, "no sixth page");
        assert_eq!(d.nearest(r, p1.right() + 40, p1.y + 10).page, 1);
        assert_eq!(d.shown(Rect::new(0, 0, 2000, 900)), vec![0, 1]);
        // pages of different sizes: a row as tall as its tallest
        d.set_sizes(vec![(794, 1123), (1123, 794), (794, 1123), (794, 1123), (794, 1123)]);
        assert_eq!(d.page_rect(r, 1).h, 794);
        assert_eq!(d.page_rect(r, 2).y, d.page_rect(r, 0).bottom() + GAP);
        assert_eq!(d.at(r, d.page_rect(r, 1).x + 3, d.page_rect(r, 1).y + 3).map(|p| p.page), Some(1));
        // back to one across: as it was
        d.set_across(1);
        assert_eq!(d.page_rect(r, 1).y, d.page_rect(r, 0).bottom() + GAP);
    }

    /// The shadow drawn as strips outside the sheet is, pixel for pixel, the shadow drawn whole under it
    /// (the sheet is opaque), cut by the desk at any edge: above, below, at a side, a page wider than the desk.
    #[test]
    fn a_pages_shadow_as_strips_is_the_whole_shadow_under_it() {
        use crate::pixels::Pixels;
        let desk = Rect::new(10, 10, 200, 150);
        for sheet in [Rect::new(40, 30, 100, 80), Rect::new(40, -50, 100, 120), Rect::new(40, 120, 100, 300), Rect::new(-20, 30, 300, 80), Rect::new(0, 0, 400, 400), Rect::new(300, 300, 20, 20)] {
            let mut whole = Pixels::new(240, 200, 1.0);
            let mut strips = whole.clone();
            for (g, a) in [(3, 20u8), (1, 40)] {
                let s = Rect::new(sheet.x - g + 1, sheet.y - g + 2, sheet.w + 2 * g, sheet.h + 2 * g);
                if let Some(o) = overlap(s, desk) {
                    whole.fill(o, crate::rgba(0, 0, 0, a));
                }
                for st in around(s, sheet) {
                    assert!(overlap(st, sheet).is_none(), "a strip never lies on the sheet");
                    if let Some(o) = overlap(st, desk) {
                        strips.fill(o, crate::rgba(0, 0, 0, a));
                    }
                }
            }
            for c in [&mut whole, &mut strips] {
                if let Some(o) = overlap(sheet, desk) {
                    c.fill(o, crate::rgba(255, 255, 255, 255));
                }
            }
            assert_eq!(whole.px, strips.px, "sheet {sheet:?}");
        }
        assert_eq!(around(Rect::new(0, 0, 10, 10), Rect::new(50, 50, 5, 5)), vec![Rect::new(0, 0, 10, 10)], "apart: all of it");
        assert!(around(Rect::new(0, 0, 10, 10), Rect::new(-5, -5, 30, 30)).is_empty(), "covered: none");
    }

    /// The places found are lit yellow, under the words chosen (which stay the accent's); none: nothing.
    #[test]
    fn places_found_are_lit_yellow_under_the_words_chosen() {
        struct Fills(Vec<(Rect, u32)>);
        impl Painter for Fills {
            fn fill(&mut self, r: Rect, c: u32) {
                self.0.push((r, c));
            }
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, _: &str, _: f32, _: i32, _: i32, _: (u8, u8, u8), _: bool) -> f32 {
                0.0
            }
            fn width(&mut self, _: &str, _: f32, _: bool) -> f32 {
                0.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        // the page wholly in view: no scroll bar drawn over it
        let r = Rect::new(0, 0, 900, 1200);
        let mut d = Doc::a4(1);
        let mut none = Fills(Vec::new());
        draw_over(&mut none, r, &d, false, 0.9, &Theme::default());
        assert!(none.0.is_empty(), "nothing found, nothing chosen: nothing drawn");
        d.found = vec![(0, Rect::new(100, 100, 60, 20)), (0, Rect::new(100, 200, 60, 20))];
        d.chosen = vec![(0, Rect::new(100, 200, 60, 20))];
        let mut f = Fills(Vec::new());
        draw_over(&mut f, r, &d, false, 0.9, &Theme::default());
        let yellow = crate::rgba(255, 214, 0, 110);
        assert_eq!(f.0.iter().filter(|(_, c)| *c == yellow).count(), 2, "{:?}", f.0);
        assert_eq!(f.0.len(), 3);
        assert_ne!(f.0[2].1, yellow, "the words chosen drawn last, over the yellow, in the accent");
        assert_eq!(f.0[2].0, d.to_screen(r, 0, Rect::new(100, 200, 60, 20)));
    }

    #[test]
    fn pages_lie_on_the_desk_and_a_click_finds_its_place() {
        let r = Rect::new(100, 50, 1000, 600);
        let mut d = Doc::a4(3);
        assert_eq!(d.page_rect(r, 0), Rect::new(100 + (1000 - 794) / 2, 50 + GAP, 794, 1123));
        assert_eq!(d.page_rect(r, 1).y, 50 + GAP + 1123 + GAP);
        assert_eq!(d.height(), GAP + 3 * (1123 + GAP));
        let p = d.at(r, 203 + 100, 66 + 200).unwrap();
        assert_eq!((p.page, p.x, p.y), (0, 100.0, 200.0));
        assert_eq!(d.at(r, 120, 300), None, "the grey beside a page");
        // half size, scrolled to the second page
        d.zoom = 0.5;
        d.scroll = 562 + GAP;
        let pr = d.page_rect(r, 1);
        assert_eq!((pr.w, pr.h, pr.y), (397, 562, 50 + GAP));
        let p = d.at(r, pr.x + 50, pr.y + 100).unwrap();
        assert_eq!((p.page, p.x, p.y), (1, 100.0, 200.0), "places are the page's own at 100 %");
        assert_eq!(d.to_screen(r, 1, Rect::new(100, 200, 10, 20)), Rect::new(pr.x + 50, pr.y + 100, 5, 10));
        // past a page's edge: its nearest place
        let n = d.nearest(r, pr.x - 30, pr.y + 100);
        assert_eq!((n.page, n.x, n.y), (1, 0.0, 200.0));
        assert_eq!(d.nearest(r, pr.x + 10, 0).page, 0, "above the control: the page above");
        assert_eq!(d.shown(r), vec![1, 2]);
    }

    /// Pages of their own sizes (a landscape section among upright pages): each where the ones
    /// above it end, a click found on the right one, the desk as tall as them all; what if there
    /// are thousands, sizes for fewer pages than there are, or none again.
    #[test]
    fn pages_of_their_own_sizes_lie_one_under_another() {
        let r = Rect::new(0, 0, 1400, 700);
        let mut d = Doc::a4(3);
        d.set_sizes(vec![(816, 1056), (1056, 816), (816, 1056)]);
        assert_eq!(d.page_rect(r, 0), Rect::new((1400 - 816) / 2, GAP, 816, 1056));
        let p1 = d.page_rect(r, 1);
        assert_eq!(p1, Rect::new((1400 - 1056) / 2, GAP + 1056 + GAP, 1056, 816), "the landscape page, wider and lower");
        assert_eq!(d.page_rect(r, 2).y, p1.bottom() + GAP);
        assert_eq!(d.height(), GAP + 1056 + GAP + 816 + GAP + 1056 + GAP);
        d.scroll = p1.y - 10;
        let p1 = d.page_rect(r, 1);
        let p = d.at(r, p1.x + 1000, p1.y + 100).unwrap();
        assert_eq!((p.page, p.x, p.y), (1, 1000.0, 100.0), "past an upright page's width, on the landscape one");
        assert_eq!(d.nearest(r, p1.x + 5, p1.bottom() + 3).page, 1);
        assert_eq!(d.nearest(r, p1.x + 5, p1.bottom() + GAP - 2).page, 2);
        assert_eq!(d.shown(r), vec![1], "the landscape page fills the view");
        // at half size each page's height still meets the next one's grey
        d.zoom = 0.5;
        for i in 0..2 {
            assert_eq!(d.page_rect(r, i).bottom() + GAP, d.page_rect(r, i + 1).y);
        }
        // sizes for fewer pages than there are: the rest are `page`
        let mut d = Doc::a4(10_000);
        d.set_sizes(vec![(1123, 794)]);
        assert_eq!(d.page_rect(r, 1).h, 1123);
        assert_eq!(d.height(), GAP + 794 + GAP + 9_999 * (1123 + GAP));
        d.scroll = d.max_scroll(r);
        assert_eq!(d.shown(r).last(), Some(&9_999));
        d.set_sizes(Vec::new());
        assert_eq!(d.height(), GAP + 10_000 * (1123 + GAP));
    }

    #[test]
    fn scrolling_and_zooming_stay_on_the_desk() {
        let r = Rect::new(0, 0, 900, 700);
        let mut d = Doc::a4(2);
        d.scroll_by(r, -50);
        assert_eq!(d.scroll, 0);
        d.scroll_by(r, 100_000);
        assert_eq!(d.scroll, d.height() - 700);
        // the place under the pointer stays under it
        d.scroll = 400;
        let before = d.nearest(r, 450, 300);
        d.zoom_to(r, 1.5, 300);
        let after = d.nearest(r, 450, 300);
        assert_eq!(before.page, after.page);
        assert!((before.y - after.y).abs() < 3.0, "{before:?} {after:?}");
        d.zoom_to(r, 50.0, 0);
        assert_eq!(d.zoom, 5.0, "at most 500 %");
        // the caret below the view: scrolled down to it, and back up
        let mut d = Doc::a4(2);
        d.caret = Some((1, Rect::new(96, 500, 2, 20)));
        d.show_caret(r);
        let s = d.to_screen(r, 1, Rect::new(96, 500, 2, 20));
        assert!(s.y >= 0 && s.bottom() <= 700, "{s:?}");
        d.caret = Some((0, Rect::new(96, 96, 2, 20)));
        d.show_caret(r);
        assert_eq!(d.scroll, GAP + 96 - 24, "back up, a line's room above the caret");
    }

    #[test]
    fn a_markup_column_beside_each_page_moves_the_pages_left_and_takes_clicks() {
        let r = Rect::new(0, 0, 1400, 700);
        let mut d = Doc::a4(3);
        let alone = d.page_rect(r, 0);
        d.markup = 300;
        let pr = d.page_rect(r, 0);
        assert_eq!(pr.x, (1400 - 794 - 300) / 2, "the page and its column centred together");
        assert!(pr.x < alone.x);
        let m = d.markup_rect(r, 0).unwrap();
        assert_eq!((m.x, m.y, m.w, m.h), (pr.right(), pr.y, 300, pr.h));
        // a click in the column: a place past the page's width
        let p = d.at(r, m.x + 20, m.y + 50).unwrap();
        assert_eq!((p.page, p.x, p.y), (0, 814.0, 50.0));
        assert_eq!(d.nearest(r, m.x + 20, m.y + 50).x, 814.0);
        assert_eq!(d.at(r, m.right() + 5, m.y + 50), None, "past the column: the desk");
        assert_eq!(d.nearest(r, m.right() + 50, m.y + 50).x, 1094.0, "no further than the column's edge");
        // without a column a click past the page is its edge, as before
        d.markup = 0;
        assert_eq!(d.nearest(r, pr.right() + 400, pr.y + 50).x, 794.0);
        // at half size the column is half as wide; the pages the view shows are found among thousands
        d.markup = 300;
        d.zoom = 0.5;
        assert_eq!(d.markup_rect(r, 0).unwrap().w, 150);
        let mut many = Doc::a4(20_000);
        many.markup = 300;
        many.scroll = 10_000 * (1123 + GAP);
        assert_eq!(many.shown(r), vec![10_000]);
        let p = many.at(r, many.page_rect(r, 10_000).x + 5, 300).unwrap();
        assert_eq!(p.page, 10_000);
    }

    #[test]
    fn a_picture_is_cut_to_what_shows() {
        // 4 x 4 pixels, each its own number in red
        let px: Vec<u8> = (0..16u8).flat_map(|i| [i, 0, 0, 255]).collect();
        let pic = Picture::new(4, 4, px);
        // drawn at 8 x 8, its top half showing
        let (c, to) = cut(&pic, Rect::new(10, 10, 8, 8), Rect::new(0, 0, 100, 14)).unwrap();
        assert_eq!((c.w, c.h, to), (4, 2, Rect::new(10, 10, 8, 4)));
        assert_eq!(c.rgba[4 * 4], 4, "the second row starts with pixel 4");
        let (c, to) = cut(&pic, Rect::new(10, 10, 8, 8), Rect::new(14, 0, 100, 100)).unwrap();
        assert_eq!((c.w, c.h, to.x, to.w), (2, 4, 14, 4), "its right half");
        assert_eq!(c.rgba[0], 2);
        assert!(cut(&pic, Rect::new(10, 10, 8, 8), Rect::new(50, 50, 5, 5)).is_none());
    }

    #[test]
    fn web_layout_is_one_page_as_wide_as_the_control_with_no_grey_round_it() {
        let r = Rect::new(100, 50, 900, 600);
        let mut d = Doc::a4(1);
        d.web = true;
        d.zoom = 1.5;
        // lines laid to the control's width at this zoom: the page fills it edge to edge
        let w = d.web_width(r);
        assert_eq!(w, 600);
        d.page = (w, 2000);
        let pr = d.page_rect(r, 0);
        assert_eq!((pr.x, pr.y, pr.w), (100, 50, 900), "no grey above or beside");
        assert_eq!(d.height(), 3000, "no grey below either");
        assert_eq!(d.max_scroll(r), 2400);
        // a click at the control's top-left corner is the page's own (0, 0)
        let at = d.at(r, 100, 50).expect("on the page");
        assert_eq!((at.page, at.x, at.y), (0, 0.0, 0.0));
        // what if: a tiny or zero-wide control, a tiny zoom: still at least a pixel, never a panic
        assert_eq!(d.web_width(Rect::new(0, 0, 0, 0)), 1);
        d.zoom = 0.0;
        assert!(d.web_width(r) >= 1);
        // the desk drawn: white over the whole control, nothing darker (no shadow, no grey)
        d.zoom = 1.0;
        d.page = (900, 600);
        let mut fills = Vec::new();
        struct Fills<'a>(&'a mut Vec<(Rect, u32)>);
        impl Painter for Fills<'_> {
            fn fill(&mut self, r: Rect, c: u32) {
                self.0.push((r, c));
            }
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, _: &str, _: f32, _: i32, _: i32, _: (u8, u8, u8), _: bool) -> f32 {
                0.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 7.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        draw(&mut Fills(&mut fills), r, &d, &Theme::default());
        assert!(!fills.is_empty() && fills.iter().all(|(_, c)| *c == crate::rgba(255, 255, 255, 255)), "{fills:?}");
        // and back to pages: the grey is there again
        d.web = false;
        assert_eq!(d.page_rect(r, 0).y, 50 + GAP);
    }

    /// The scroll bar (Word's): only when the pages are taller than the view; its thumb as long as the view is
    /// of the desk; held and dragged the view follows to either end, and a tip names the page at the top; a
    /// press above or below it a screen; the wheel pressed scrolls by itself, faster the further the pointer
    /// goes, not within 8 pixels of where it was pressed.
    #[test]
    fn the_scroll_bar_the_page_tip_and_scrolling_by_itself() {
        let r = Rect::new(0, 0, 900, 600);
        let mut d = Doc::a4(1);
        d.zoom = 0.4;
        assert!(d.vbar(r).is_none(), "a page smaller than the view: no bar");
        let mut d = Doc::a4(20);
        let bar = d.vbar(r).expect("twenty pages: a bar");
        assert_eq!((bar.x, bar.w, bar.h), (900 - BAR, BAR, 600));
        let t = d.vthumb(r).unwrap();
        assert_eq!(t.y, 0);
        assert!(t.h >= 24 && t.h < 60, "{t:?}");
        // a press under the thumb: a screen down
        assert!(d.bar_press(r, bar.x + 5, 500));
        assert_eq!(d.scroll, 600);
        assert!(!d.bar_press(r, 400, 300), "off the bar: not its");
        // held and dragged to the bottom: the last page at the top, the tip says so
        let t = d.vthumb(r).unwrap();
        assert!(d.bar_press(r, bar.x + 5, t.y + 2));
        assert_eq!(d.held, Some(2));
        assert!(d.bar_drag(r, 5000));
        assert_eq!(d.scroll, d.max_scroll(r));
        assert_eq!(d.top_page(r), 19);
        struct Words(Vec<String>);
        impl Painter for Words {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, _: i32, _: i32, _: (u8, u8, u8), _: bool) -> f32 {
                self.0.push(s.to_string());
                0.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 7.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        let mut w = Words(Vec::new());
        draw_over(&mut w, r, &d, false, 0.0, &Theme::default());
        assert_eq!(w.0, ["หน้า 20 จาก 20"]);
        assert!(d.bar_drag(r, -100));
        assert_eq!((d.scroll, d.top_page(r)), (0, 0));
        d.held = None;
        assert!(!d.bar_drag(r, 300), "let go: no more");
        let mut w = Words(Vec::new());
        draw_over(&mut w, r, &d, false, 0.0, &Theme::default());
        assert!(w.0.is_empty(), "no tip once let go");
        // scrolling by itself
        d.auto = Some((300, 305));
        assert!(!d.auto_step(r, 0.05), "within 8: still");
        d.auto = Some((300, 400));
        assert!(d.auto_step(r, 0.05));
        let slow = d.scroll;
        assert_eq!(slow, 46);
        d.auto = Some((300, 600));
        d.auto_step(r, 0.05);
        assert!(d.scroll - slow > 46, "further: faster");
        d.auto = Some((300, 0));
        for _ in 0..100 {
            d.auto_step(r, 0.1);
        }
        assert_eq!(d.scroll, 0, "up, never past the top");
        assert!(!d.auto_step(r, 0.1), "at the top: nothing moves");
    }
}
