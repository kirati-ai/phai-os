//! Where each control goes when its window changes size: **dock** and **anchor**, as WinForms has
//! them. A designer can only put a control where it can be described, and these two describe
//! nearly every window people build - a toolbar docked to the top, a list filling the rest, OK
//! and Cancel anchored to the bottom right.
//!
//! Positions are design pixels at 96 DPI, given for the container at its design size. [`arrange`]
//! is pure arithmetic, so it is tested rather than looked at; [`Layout`] applies it to windows.
//!
//! **Dock** takes controls in the order given: each one docked to an edge takes a strip of what
//! is left, at its own height (top/bottom) or width (left/right); `Fill` takes all that remains.
//! **Anchor** keeps a control's distance to the edges it is anchored to. Anchored to both left
//! and right, it stretches; to neither, it stays centred where it was. The same for top/bottom.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging as wm;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Dock {
    #[default]
    None,
    Top,
    Bottom,
    Left,
    Right,
    Fill,
}

/// Which edges a control keeps its distance to. The default is top-left, as in WinForms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub left: bool,
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
}

impl Default for Anchor {
    fn default() -> Anchor {
        Anchor::TOP_LEFT
    }
}

impl Anchor {
    pub const TOP_LEFT: Anchor = Anchor { left: true, top: true, right: false, bottom: false };
    pub const ALL: Anchor = Anchor { left: true, top: true, right: true, bottom: true };
    pub const NONE: Anchor = Anchor { left: false, top: false, right: false, bottom: false };
    pub const BOTTOM_RIGHT: Anchor = Anchor { left: false, top: false, right: true, bottom: true };
    pub const TOP_LEFT_RIGHT: Anchor = Anchor { left: true, top: true, right: true, bottom: false };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Item {
    /// Where it is when the container is its design size.
    pub bounds: Rect,
    pub dock: Dock,
    pub anchor: Anchor,
}

/// Each item's place in a container of `size`, all at 96 DPI. `design` is the container's size
/// the bounds were given for. `padding` is kept clear inside the container's edges for docking.
pub fn arrange(design: (i32, i32), size: (i32, i32), padding: i32, items: &[Item]) -> Vec<Rect> {
    arrange_shared(design, size, padding, items, &[])
}

/// What a whole container's growth is in a [`share`](arrange_shared): sixtieths, as phai-surface's
/// `SHARE_WHOLE` (a form's `share = "0 0 1/2 1"`, the same on every backend).
pub const SHARE_WHOLE: i32 = 60;

/// [`arrange`], with `shares[i]` (when there, and `Some`) item i's share of the growth, edge by edge
/// (left, top, right, bottom, in [`SHARE_WHOLE`]ths) over its anchors: the cards of a row each take their
/// part of a wider window. A share turned inside out (an edge following less than the one before it)
/// is not one: its anchors say.
pub fn arrange_shared(design: (i32, i32), size: (i32, i32), padding: i32, items: &[Item], shares: &[Option<[i32; 4]>]) -> Vec<Rect> {
    let (dw, dh) = (size.0 - design.0, size.1 - design.1);
    // What docking has left, in the current size.
    let mut free = Rect::new(padding, padding, (size.0 - 2 * padding).max(0), (size.1 - 2 * padding).max(0));
    // Fill takes what the edges leave, wherever it is in the list - a grid docked to fill and
    // then a status bar docked to the bottom keeps its status bar.
    let edges = items.iter().map(|it| if it.dock == Dock::Fill { Item { dock: Dock::None, ..*it } } else { *it });
    let mut places: Vec<Rect> = edges
        .enumerate()
        .map(|(i, it)| {
            let b = it.bounds;
            let share = shares.get(i).copied().flatten().filter(|[l, t, r, bo]| l <= r && t <= bo && [*l, *t, *r, *bo].iter().all(|k| (0..=SHARE_WHOLE).contains(k)));
            if let (Dock::None, Some([l, t, r, bo])) = (it.dock, share) {
                let part = |d: i32, k: i32| (d as i64 * k as i64 / SHARE_WHOLE as i64) as i32;
                let (x0, x1) = (b.x + part(dw, l), b.x + b.w + part(dw, r));
                let (y0, y1) = (b.y + part(dh, t), b.y + b.h + part(dh, bo));
                return Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0));
            }
            match it.dock {
                Dock::Top => {
                    let h = b.h.min(free.h);
                    let r = Rect::new(free.x, free.y, free.w, h);
                    free.y += h;
                    free.h -= h;
                    r
                }
                Dock::Bottom => {
                    let h = b.h.min(free.h);
                    free.h -= h;
                    Rect::new(free.x, free.y + free.h, free.w, h)
                }
                Dock::Left => {
                    let w = b.w.min(free.w);
                    let r = Rect::new(free.x, free.y, w, free.h);
                    free.x += w;
                    free.w -= w;
                    r
                }
                Dock::Right => {
                    let w = b.w.min(free.w);
                    free.w -= w;
                    Rect::new(free.x + free.w, free.y, w, free.h)
                }
                Dock::Fill => unreachable!("fill is placed after the edges"),
                Dock::None => {
                    let a = it.anchor;
                    let (x, w) = axis(b.x, b.w, dw, a.left, a.right);
                    let (y, h) = axis(b.y, b.h, dh, a.top, a.bottom);
                    Rect::new(x, y, w, h)
                }
            }
        })
        .collect();
    for (i, it) in items.iter().enumerate() {
        if it.dock == Dock::Fill {
            places[i] = free;
            free = Rect::new(free.x, free.y, 0, 0);
        }
    }
    places
}

/// One direction of anchoring: the container grew by `grow`.
fn axis(pos: i32, len: i32, grow: i32, near: bool, far: bool) -> (i32, i32) {
    match (near, far) {
        (true, true) => (pos, (len + grow).max(0)),
        (false, true) => (pos + grow, len),
        (true, false) => (pos, len),
        // Centred where it was: half the growth on each side.
        (false, false) => (pos + grow / 2, len),
    }
}

/// `v` design pixels at `dpi`.
pub fn scale(v: i32, dpi: i32) -> i32 {
    (v as i64 * dpi as i64 / 96) as i32
}

/// The other way: `v` device pixels at `dpi` as design pixels.
pub fn unscale(v: i32, dpi: i32) -> i32 {
    (v as i64 * 96 / dpi.max(1) as i64) as i32
}

/// Windows and how each is placed, applied to their parent's client area at its scale.
#[derive(Default)]
pub struct Layout {
    pub design: (i32, i32),
    pub padding: i32,
    pub items: Vec<(HWND, Item)>,
    /// Split containers: the split, its bar's design distance, the controls in each pane.
    pub splits: Vec<(HWND, i32, Vec<HWND>, Vec<HWND>)>,
    /// The controls given a share of the growth ([`Layout::share`]).
    pub shares: Vec<(HWND, [i32; 4])>,
}

impl Layout {
    pub fn new(design: (i32, i32)) -> Layout {
        Layout { design, padding: 0, items: Vec::new(), splits: Vec::new(), shares: Vec::new() }
    }

    /// `split` (a [`crate::split::split`] already added) holds `first` in its first pane and
    /// `second` in its other: they keep their anchors to their pane as the bar moves.
    pub fn add_split(&mut self, split: HWND, first: &[HWND], second: &[HWND]) -> &mut Self {
        let d = crate::split::distance(split);
        self.splits.push((split, d, first.to_vec(), second.to_vec()));
        self
    }

    /// The rectangles `arrange` gave, with the controls in split panes placed in their panes.
    fn in_panes(&self, mut rects: Vec<Rect>) -> Vec<Rect> {
        let index = |h: HWND| self.items.iter().position(|(x, _)| *x == h);
        for (split, d0, first, second) in &self.splits {
            let Some(si) = index(*split) else { continue };
            let (b, r) = (self.items[si].1.bounds, rects[si]);
            let vertical = crate::split::is_vertical(*split);
            let (d1, d2) = crate::split::panes(vertical, *d0, b.w, b.h);
            crate::split::measure(*split, if vertical { b.w } else { b.h });
            let (a1, a2) = crate::split::panes_now(*split, r.w, r.h);
            for (members, dp, ap) in [(first, d1, a1), (second, d2, a2)] {
                for h in members {
                    let Some(i) = index(*h) else { continue };
                    let it = self.items[i].1;
                    // a collapsed pane: its controls laid out to nothing
                    if ap.2 <= 0 && ap.3 <= 0 {
                        rects[i] = Rect::new(r.x + ap.0, r.y + ap.1, 0, 0);
                        continue;
                    }
                    let rel = Item { bounds: Rect::new(it.bounds.x - b.x - dp.0, it.bounds.y - b.y - dp.1, it.bounds.w, it.bounds.h), dock: Dock::None, anchor: it.anchor };
                    let p = arrange((dp.2, dp.3), (ap.2, ap.3), 0, &[rel])[0];
                    rects[i] = Rect::new(p.x + r.x + ap.0, p.y + r.y + ap.1, p.w, p.h);
                }
            }
        }
        rects
    }

    pub fn add(&mut self, h: HWND, item: Item) -> &mut Self {
        self.items.push((h, item));
        self
    }

    /// `h` (added) takes `share` of the growth, left, top, right, bottom in [`SHARE_WHOLE`]ths, over its
    /// anchors (the form's `share`): as a form for Phai OS does.
    pub fn share(&mut self, h: HWND, share: [i32; 4]) -> &mut Self {
        self.shares.retain(|(x, _)| *x != h);
        self.shares.push((h, share));
        self
    }

    /// Places every window for `parent`'s client size now. Call from `WM_SIZE` and after a DPI
    /// change. Design pixels are scaled to the parent's DPI after arranging, so an anchored
    /// control keeps its distance in design pixels at any scale.
    pub fn apply(&self, parent: HWND) {
        /// A window other controls lie on: a group frame, a panel (flow and table ones too), a split container.
        fn holds_others(h: HWND) -> bool {
            if matches!(crate::win::kind_of(h), Some(crate::win::Kind::Group | crate::win::Kind::Panel)) {
                return true;
            }
            let mut buf = [0u16; 32];
            let n = unsafe { wm::GetClassNameW(h, &mut buf) } as usize;
            matches!(String::from_utf16_lossy(&buf[..n]).as_str(), "PhaiPanel" | "PhaiPanelOutlined" | "PhaiSplit")
        }
        let dpi = crate::win::dpi(parent);
        let mut c = RECT::default();
        unsafe {
            let _ = wm::GetClientRect(parent, &mut c);
        }
        let mut size = (unscale(c.right - c.left, dpi), unscale(c.bottom - c.top, dpi));
        // AutoScroll: never smaller than designed; scrolled to where its bars are.
        let scrolls = crate::form::scrolls(parent);
        if scrolls {
            size = (size.0.max(self.design.0), size.1.max(self.design.1));
        }
        let (ox, oy) = if scrolls { crate::form::update_scrollbars(parent, (scale(size.0, dpi), scale(size.1, dpi))) } else { (0, 0) };
        let items: Vec<Item> = self.items.iter().map(|(_, i)| *i).collect();
        let shares: Vec<Option<[i32; 4]>> = self.items.iter().map(|(h, _)| self.shares.iter().find(|(x, _)| x == h).map(|(_, s)| *s)).collect();
        let rects = self.in_panes(arrange_shared(self.design, size, self.padding, &items, &shares));
        let mut combos = Vec::new();
        unsafe {
            let Ok(mut batch) = wm::BeginDeferWindowPos(rects.len() as i32) else { return };
            for ((h, _), r) in self.items.iter().zip(&rects) {
                let (x, y) = (scale(r.x, dpi), scale(r.y, dpi));
                let (w, hgt) = (scale(r.x + r.w, dpi) - x, scale(r.y + r.h, dpi) - y);
                let w = crate::win::auto_width(*h).unwrap_or(w);
                let (x, y) = (x - ox, y - oy);
                // SWP_NOCOPYBITS: each control drawn anew where it goes. Windows otherwise copies
                // what it showed to its new place, and a label or a grid that paints over its
                // background (not erasing it) leaves the copy under its new words - a header
                // read "ClChoChoChoose a table" after a few moves as a window opened maximized.
                let (after, flags) = (None, wm::SWP_NOZORDER | wm::SWP_NOACTIVATE | wm::SWP_NOCOPYBITS);
                // A drop-down: its window's height is its list's room; its box takes the height
                // designed (below).
                let hgt = if crate::win::kind_of(*h) == Some(crate::win::Kind::Combo) {
                    combos.push((*h, hgt));
                    hgt + scale(240, dpi)
                } else {
                    hgt
                };
                match wm::DeferWindowPos(batch, *h, after, x, y, w.max(0), hgt.max(0), flags) {
                    Ok(b) => batch = b,
                    Err(_) => return,
                }
            }
            let _ = wm::EndDeferWindowPos(batch);
            // Group frames, panels and split containers go to the back, whenever they were made:
            // every control on them must clip them, or they paint over what they hold. One on
            // another lies in front of it, so the largest go furthest back - sent back last; of
            // two as large, the one first in the form stays in front, as with every other control.
            let mut holders: Vec<(i64, usize, HWND)> = self.items.iter().zip(&rects).enumerate().filter(|(_, ((h, _), _))| holds_others(*h)).map(|(i, ((h, _), r))| (r.w as i64 * r.h as i64, i, *h)).collect();
            holders.sort_by_key(|(area, i, _)| (*area, *i));
            for (_, _, h) in holders {
                let _ = wm::SetWindowPos(h, Some(wm::HWND_BOTTOM), 0, 0, 0, 0, wm::SWP_NOMOVE | wm::SWP_NOSIZE | wm::SWP_NOACTIVATE | wm::SWP_NOOWNERZORDER);
            }
        }
        for (h, height) in combos {
            crate::win::combo_box_height(h, height);
        }
        // Once the moves stop (a window opening maximized lays out several times, a bar dragged
        // many), the window drawn again whole: a part no move uncovered could keep an old picture.
        unsafe {
            wm::SetTimer(Some(parent), SETTLE_TIMER, 80, Some(settled));
        }
    }
}

/// The timer [`Layout::apply`] starts again on each layout, so only the last one ends in a redraw.
const SETTLE_TIMER: usize = 0x7EA8_5E77;

unsafe extern "system" fn settled(h: HWND, _msg: u32, id: usize, _time: u32) {
    unsafe {
        let _ = wm::KillTimer(Some(h), id);
        let _ = windows::Win32::Graphics::Gdi::RedrawWindow(Some(h), None, None, windows::Win32::Graphics::Gdi::RDW_INVALIDATE | windows::Win32::Graphics::Gdi::RDW_ERASE | windows::Win32::Graphics::Gdi::RDW_ALLCHILDREN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(x: i32, y: i32, w: i32, h: i32, dock: Dock, anchor: Anchor) -> Item {
        Item { bounds: Rect::new(x, y, w, h), dock, anchor }
    }

    /// `share` on Windows as on Phai OS: a 2 x 2 of cards in a 400 x 300 design fills the room within the
    /// same margins at 800 x 600 and 1920 x 1080, each a half; a share turned inside out keeps its anchors.
    #[test]
    fn shared_cards_fill_a_wider_window() {
        let card = |x, y| item(x, y, 170, 120, Dock::None, Anchor::TOP_LEFT);
        let items = [card(20, 20), card(210, 20), card(20, 160), card(210, 160), item(5, 5, 10, 10, Dock::None, Anchor::TOP_LEFT)];
        let shares = [Some([0, 0, 30, 30]), Some([30, 0, 60, 30]), Some([0, 30, 30, 60]), Some([30, 30, 60, 60]), Some([40, 0, 20, 0])];
        for (w, h) in [(800, 600), (1920, 1080), (400, 300)] {
            let r = arrange_shared((400, 300), (w, h), 0, &items, &shares);
            assert_eq!((r[0].x, r[1].x + r[1].w, r[2].y + r[2].h, r[3].y + r[3].h), (20, w - 20, h - 20, h - 20), "{w}");
            assert_eq!(r[1].x - (r[0].x + r[0].w), 20, "the gap kept");
            assert!((r[0].w - r[1].w).abs() <= 1 && (r[0].h - r[2].h).abs() <= 1);
            assert_eq!(r[4], Rect::new(5, 5, 10, 10), "inside out: its anchors");
        }
        assert_eq!(arrange_shared((400, 300), (800, 600), 0, &items, &[]), arrange((400, 300), (800, 600), 0, &items), "no shares: the anchors");
    }

    #[test]
    fn at_its_design_size_everything_stays_where_it_was_put() {
        let items = [item(10, 10, 80, 24, Dock::None, Anchor::TOP_LEFT), item(300, 260, 75, 23, Dock::None, Anchor::BOTTOM_RIGHT), item(10, 40, 380, 200, Dock::None, Anchor::ALL)];
        let r = arrange((400, 300), (400, 300), 0, &items);
        assert_eq!(r, items.iter().map(|i| i.bounds).collect::<Vec<_>>());
    }

    #[test]
    fn anchors_keep_their_distance_to_the_edges_they_hold() {
        let items = [
            item(10, 10, 80, 24, Dock::None, Anchor::TOP_LEFT),
            item(300, 260, 75, 23, Dock::None, Anchor::BOTTOM_RIGHT),
            item(10, 40, 380, 200, Dock::None, Anchor::ALL),
            item(10, 250, 200, 20, Dock::None, Anchor::TOP_LEFT_RIGHT),
            item(150, 100, 100, 50, Dock::None, Anchor::NONE),
        ];
        let r = arrange((400, 300), (600, 400), 0, &items);
        assert_eq!(r[0], Rect::new(10, 10, 80, 24), "top-left does not move");
        assert_eq!(r[1], Rect::new(500, 360, 75, 23), "bottom-right keeps 25 px right and 17 px below");
        assert_eq!(r[2], Rect::new(10, 40, 580, 300), "all four edges: it stretches both ways");
        assert_eq!(r[3], Rect::new(10, 250, 400, 20), "left and right: wider, same height and top");
        assert_eq!(r[4], Rect::new(250, 150, 100, 50), "no anchor: still centred");
    }

    #[test]
    fn a_window_made_smaller_than_designed_never_gives_a_negative_size() {
        let r = arrange((400, 300), (100, 50), 0, &[item(10, 40, 380, 200, Dock::None, Anchor::ALL)]);
        assert_eq!(r[0], Rect::new(10, 40, 80, 0));
    }

    #[test]
    fn docking_takes_strips_in_order_and_fill_takes_the_rest() {
        let items = [
            item(0, 0, 0, 30, Dock::Top, Anchor::default()),    // toolbar
            item(0, 0, 0, 22, Dock::Bottom, Anchor::default()), // status bar
            item(0, 0, 150, 0, Dock::Left, Anchor::default()),  // toolbox
            item(0, 0, 200, 0, Dock::Right, Anchor::default()), // properties
            item(0, 0, 0, 0, Dock::Fill, Anchor::default()),    // the form
        ];
        let r = arrange((800, 600), (1000, 700), 0, &items);
        assert_eq!(r[0], Rect::new(0, 0, 1000, 30));
        assert_eq!(r[1], Rect::new(0, 678, 1000, 22));
        assert_eq!(r[2], Rect::new(0, 30, 150, 648));
        assert_eq!(r[3], Rect::new(800, 30, 200, 648));
        assert_eq!(r[4], Rect::new(150, 30, 650, 648));
    }

    #[test]
    fn fill_takes_what_the_edges_leave_wherever_it_is_listed() {
        // As PhaiDesk's window: the list docked to fill, then the status bar to the bottom.
        let items = [item(0, 0, 0, 0, Dock::Fill, Anchor::default()), item(0, 0, 0, 26, Dock::Bottom, Anchor::default())];
        let r = arrange((944, 581), (944, 581), 0, &items);
        assert_eq!(r[0], Rect::new(0, 0, 944, 555));
        assert_eq!(r[1], Rect::new(0, 555, 944, 26));
    }

    #[test]
    fn padding_is_kept_clear_and_a_strip_never_takes_more_than_is_left() {
        let items = [item(0, 0, 0, 500, Dock::Top, Anchor::default()), item(0, 0, 0, 0, Dock::Fill, Anchor::default())];
        let r = arrange((100, 100), (200, 100), 8, &items);
        assert_eq!(r[0], Rect::new(8, 8, 184, 84));
        assert_eq!(r[1], Rect::new(8, 92, 184, 0));
    }

    #[test]
    fn scaling_rounds_the_same_way_both_ways() {
        assert_eq!(scale(75, 192), 150);
        assert_eq!(scale(75, 144), 112);
        assert_eq!(unscale(150, 192), 75);
        assert_eq!(unscale(1, 0), 96, "a DPI of 0 does not divide by zero");
    }
}

/// A flow panel's places, as WinForms' FlowLayoutPanel: each item at its size, left to right,
/// on to the next row when the row is full - `gap` between items and round the edge.
pub fn flow(area: Rect, sizes: &[(i32, i32)], gap: i32) -> Vec<(i32, i32)> {
    let mut out = Vec::with_capacity(sizes.len());
    let (mut x, mut y, mut row_h) = (area.x + gap, area.y + gap, 0);
    for &(w, h) in sizes {
        if x > area.x + gap && x + w > area.x + area.w - gap {
            x = area.x + gap;
            y += row_h + gap;
            row_h = 0;
        }
        out.push((x, y));
        x += w + gap;
        row_h = row_h.max(h);
    }
    out
}

/// A flow panel's places with WinForms' FlowDirection and WrapContents: `down`, top to bottom and
/// on to the next column; `wrap` off, one row (or column) however long.
pub fn flow_with(area: Rect, sizes: &[(i32, i32)], gap: i32, down: bool, wrap: bool) -> Vec<(i32, i32)> {
    if !down {
        let wide = if wrap { area } else { Rect { w: i32::MAX / 4, ..area } };
        return flow(wide, sizes, gap);
    }
    let mut out = Vec::with_capacity(sizes.len());
    let (mut x, mut y, mut col_w) = (area.x + gap, area.y + gap, 0);
    for &(w, h) in sizes {
        if wrap && y > area.y + gap && y + h > area.y + area.h - gap {
            y = area.y + gap;
            x += col_w + gap;
            col_w = 0;
        }
        out.push((x, y));
        y += h + gap;
        col_w = col_w.max(w);
    }
    out
}

/// A table panel's places, as WinForms' TableLayoutPanel: `cols` equal columns across the area,
/// items in order row by row, each as wide as its cell; a row as tall as its tallest item.
pub fn table(area: Rect, sizes: &[(i32, i32)], cols: usize, gap: i32) -> Vec<Rect> {
    let cols = cols.max(1);
    let cell_w = ((area.w - gap * (cols as i32 + 1)) / cols as i32).max(1);
    let mut out = Vec::with_capacity(sizes.len());
    let mut y = area.y + gap;
    for row in sizes.chunks(cols) {
        let row_h = row.iter().map(|s| s.1).max().unwrap_or(0);
        for (k, &(_, h)) in row.iter().enumerate() {
            out.push(Rect::new(area.x + gap + k as i32 * (cell_w + gap), y, cell_w, h));
        }
        y += row_h + gap;
    }
    out
}

#[cfg(test)]
mod arrange_tests {
    use super::*;

    #[test]
    fn flow_wraps_and_table_fills_its_columns() {
        let area = Rect::new(0, 0, 200, 300);
        // 80 + 80 fit a 200 row with gaps of 6; the third goes down.
        let p = flow(area, &[(80, 20), (80, 30), (80, 20)], 6);
        assert_eq!(p, vec![(6, 6), (92, 6), (6, 42)]);
        let t = table(area, &[(50, 20), (50, 25), (50, 20)], 2, 6);
        assert_eq!((t[0].x, t[0].w, t[1].x, t[2].y), (6, 91, 103, 37), "two columns of 91, the second row below the taller");
    }
}
