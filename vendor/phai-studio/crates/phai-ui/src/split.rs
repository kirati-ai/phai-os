//! WinForms' SplitContainer: two panes side by side (or one over the other) with a bar between
//! them the mouse drags. The controls in each pane keep their anchors to that pane, so a list
//! anchored all round grows as its pane does. The window's [`crate::layout::Layout`] places them
//! ([`crate::layout::Layout::add_split`]); dragging the bar asks it to again.

use std::collections::HashMap;
use std::sync::Mutex;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi;
use windows::Win32::UI::Input::KeyboardAndMouse as km;
use windows::Win32::UI::WindowsAndMessaging as wm;

use crate::layout::{scale, unscale};
use crate::theme::Color;
use crate::win::{self, Kind};

/// The bar's thickness, design pixels - WinForms' SplitterWidth.
pub const BAR: i32 = 4;

#[derive(Clone, Copy, Debug)]
struct Split {
    vertical: bool,
    /// The first pane's width (or height), design pixels.
    distance: i32,
    /// Where a drag began: the mouse, the distance then.
    drag: Option<(i32, i32)>,
    /// Panel1Collapsed (1), Panel2Collapsed (2), or neither (0): the other pane takes it all.
    collapsed: u8,
    /// FixedPanel = Panel2: the second pane keeps its size, the first takes a change of the split's.
    second: bool,
    /// That size, once the split was laid out.
    keep: Option<i32>,
}

/// The least the first pane keeps beside a kept second - WinForms' Panel1MinSize.
const MIN: i32 = 25;

impl Split {
    /// The first pane's size in a split `total` long.
    fn at(&self, total: i32) -> i32 {
        match self.keep {
            Some(k) if self.second => (total - BAR - k).max(MIN),
            _ => self.distance,
        }
    }
    fn move_to(&mut self, d: i32, total: i32) {
        self.distance = d.max(0);
        if self.second && self.keep.is_some() {
            self.keep = Some((total - BAR - self.distance).max(0));
        }
    }
}

static SPLITS: Mutex<Option<HashMap<isize, Split>>> = Mutex::new(None);

fn with<R>(h: HWND, f: impl FnOnce(&mut Split) -> R) -> Option<R> {
    SPLITS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).get_mut(&(h.0 as isize)).map(f)
}

/// A split container: `vertical`, the panes are left and right (WinForms' Orientation.Vertical);
/// `distance`, the first pane's size in design pixels.
pub fn split(parent: HWND, id: i32, vertical: bool, distance: i32) -> HWND {
    let class = win::register("PhaiSplit", Some(proc_), None);
    let h = unsafe { wm::CreateWindowExW(Default::default(), PCWSTR(class.as_ptr()), PCWSTR::null(), wm::WS_CHILD | wm::WS_VISIBLE | wm::WS_CLIPSIBLINGS, 0, 0, 10, 10, Some(parent), Some(wm::HMENU(id as isize as *mut _)), Some(win::instance()), None) }.unwrap_or_default();
    // Under the controls in its panes, as a group frame is.
    win::register_kind(h, Kind::Group);
    SPLITS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(h.0 as isize, Split { vertical, distance, drag: None, collapsed: 0, second: false, keep: None });
    h
}

/// Whether the panes are side by side.
pub fn is_vertical(h: HWND) -> bool {
    with(h, |s| s.vertical).unwrap_or(true)
}

/// The first pane's size now, design pixels - SplitterDistance.
pub fn distance(h: HWND) -> i32 {
    let total = total(h);
    with(h, |s| s.at(total)).unwrap_or(0)
}

/// How long split `h` is now across its bar, design pixels.
fn total(h: HWND) -> i32 {
    let mut c = RECT::default();
    unsafe {
        let _ = wm::GetClientRect(h, &mut c);
    }
    unscale(if is_vertical(h) { c.right } else { c.bottom }, win::dpi(h))
}

/// Whether the second pane keeps its size as the split is sized (FixedPanel = Panel2), or the first does.
pub fn set_fixed_second(h: HWND, on: bool) {
    let d = distance(h);
    with(h, |s| {
        (s.distance, s.second, s.keep) = (d, on, None);
    });
}

/// The kept second pane's size, taken the first time split `h` is laid out: what its bar leaves it in a split
/// as designed (`total` long).
pub(crate) fn measure(h: HWND, total: i32) {
    with(h, |s| {
        if s.second && s.keep.is_none() {
            s.keep = Some((total - BAR - s.distance).max(0));
        }
    });
}

/// Moves the bar: the panes and what is in them are placed again.
pub fn set_distance(h: HWND, d: i32) {
    let total = total(h);
    with(h, |s| s.move_to(d, total));
    relayout(h);
}

/// Which pane is collapsed - 1 (Panel1Collapsed), 2 (Panel2Collapsed) - or 0.
pub fn collapsed(h: HWND) -> u8 {
    with(h, |s| s.collapsed).unwrap_or(0)
}

/// Pane `which` (1 or 2) collapsed or not: the other takes all the room, the bar goes; the panes'
/// controls are placed again. Collapsing one opens the other, as WinForms'.
pub fn set_collapsed(h: HWND, which: u8, on: bool) {
    with(h, |s| {
        if on {
            s.collapsed = which;
        } else if s.collapsed == which {
            s.collapsed = 0;
        }
    });
    relayout(h);
}

/// The panes of split `h` now, `w` by `ht`: as [`panes`], or one taking it all while the other is
/// collapsed (that one empty).
pub fn panes_now(h: HWND, w: i32, ht: i32) -> (Pane, Pane) {
    let (vertical, d, c) = with(h, |s| (s.vertical, s.at(if s.vertical { w } else { ht }), s.collapsed)).unwrap_or((true, 0, 0));
    match c {
        1 => ((0, 0, 0, 0), (0, 0, w, ht)),
        2 => ((0, 0, w, ht), (0, 0, 0, 0)),
        _ => panes(vertical, d, w, ht),
    }
}

/// A pane: x, y, width, height - design pixels.
pub type Pane = (i32, i32, i32, i32);

/// The two panes inside a split of `w` by `h` (design pixels) with the bar at `distance`.
pub fn panes(vertical: bool, distance: i32, w: i32, h: i32) -> (Pane, Pane) {
    let total = if vertical { w } else { h };
    let d = distance.clamp(0, (total - BAR).max(0));
    if vertical {
        ((0, 0, d, h), (d + BAR, 0, (w - d - BAR).max(0), h))
    } else {
        ((0, 0, w, d), (0, d + BAR, w, (h - d - BAR).max(0)))
    }
}

/// The window asked to place its controls again, as when it is sized.
fn relayout(h: HWND) {
    unsafe {
        if let Ok(parent) = wm::GetParent(h) {
            let mut c = RECT::default();
            let _ = wm::GetClientRect(parent, &mut c);
            wm::SendMessageW(parent, wm::WM_SIZE, Some(WPARAM(0)), Some(LPARAM(((c.bottom as isize) << 16) | (c.right as isize & 0xFFFF))));
            let _ = Gdi::InvalidateRect(Some(h), None, true);
        }
    }
}

fn bar_rect(h: HWND) -> RECT {
    if collapsed(h) != 0 {
        return RECT::default();
    }
    let mut c = RECT::default();
    unsafe {
        let _ = wm::GetClientRect(h, &mut c);
    }
    let dpi = win::dpi(h);
    let (w, ht) = (unscale(c.right, dpi), unscale(c.bottom, dpi));
    let (vertical, d) = with(h, |s| (s.vertical, s.at(if s.vertical { w } else { ht }))).unwrap_or((true, 0));
    let (_, p2) = panes(vertical, d, w, ht);
    if vertical {
        RECT { left: scale(p2.0 - BAR, dpi), top: 0, right: scale(p2.0, dpi), bottom: c.bottom }
    } else {
        RECT { left: 0, top: scale(p2.1 - BAR, dpi), right: c.right, bottom: scale(p2.1, dpi) }
    }
}

extern "system" fn proc_(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        wm::WM_ERASEBKGND => LRESULT(1),
        wm::WM_PAINT => unsafe {
            let mut ps = Gdi::PAINTSTRUCT::default();
            let screen = Gdi::BeginPaint(h, &mut ps);
            let buf = crate::win::off_screen(h, screen);
            let dc = buf.dc;
            let mut r = RECT::default();
            let _ = wm::GetClientRect(h, &mut r);
            match win::style_of(h, Kind::Group, Default::default()).background {
                Some(c) => win::fill(dc, &r, c),
                None => win::paint_behind(h, dc, &r),
            }
            // The bar: a thin line in its middle, the rule colour.
            let b = bar_rect(h);
            let line = crate::theme::current().var_color("--rule").unwrap_or(Color::rgb(0xe0, 0xe0, 0xe0));
            let t = win::px(h, 1).max(1);
            let mid = if is_vertical(h) { RECT { left: (b.left + b.right - t) / 2, right: (b.left + b.right + t) / 2, ..b } } else { RECT { top: (b.top + b.bottom - t) / 2, bottom: (b.top + b.bottom + t) / 2, ..b } };
            win::fill(dc, &mid, line);
            drop(buf);
            let _ = Gdi::EndPaint(h, &ps);
            LRESULT(0)
        },
        wm::WM_SETCURSOR => {
            let mut p = windows::Win32::Foundation::POINT::default();
            unsafe {
                let _ = wm::GetCursorPos(&mut p);
                let _ = Gdi::ScreenToClient(h, &mut p);
            }
            let b = bar_rect(h);
            if p.x >= b.left && p.x < b.right && p.y >= b.top && p.y < b.bottom {
                unsafe {
                    let _ = wm::SetCursor(wm::LoadCursorW(None, if is_vertical(h) { wm::IDC_SIZEWE } else { wm::IDC_SIZENS }).ok());
                }
                return LRESULT(1);
            }
            win::def(h, msg, w, l)
        }
        wm::WM_LBUTTONDOWN => {
            let (x, y) = win::point_of(l);
            let b = bar_rect(h);
            if x >= b.left && x < b.right && y >= b.top && y < b.bottom {
                let at = if is_vertical(h) { x } else { y };
                let d = distance(h);
                with(h, |s| s.drag = Some((at, d)));
                unsafe {
                    km::SetCapture(h);
                }
            }
            LRESULT(0)
        }
        wm::WM_MOUSEMOVE => {
            if let Some((from, d0)) = with(h, |s| s.drag).flatten() {
                let (x, y) = win::point_of(l);
                let at = if is_vertical(h) { x } else { y };
                let d = d0 + unscale(at - from, win::dpi(h));
                let total = total(h);
                with(h, |s| s.move_to(d, total));
                relayout(h);
            }
            LRESULT(0)
        }
        wm::WM_LBUTTONUP | wm::WM_CAPTURECHANGED => {
            if with(h, |s| s.drag.take()).flatten().is_some() {
                unsafe {
                    let _ = km::ReleaseCapture();
                    // SplitterMoved, as any change of value comes.
                    let id = wm::GetDlgCtrlID(h);
                    if let Ok(parent) = wm::GetParent(h) {
                        wm::SendMessageW(parent, wm::WM_COMMAND, Some(WPARAM((0x0300usize << 16) | (id as u16 as usize))), Some(LPARAM(h.0 as isize)));
                    }
                }
            }
            LRESULT(0)
        }
        wm::WM_NCDESTROY => {
            if let Some(m) = SPLITS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                m.remove(&(h.0 as isize));
            }
            win::forget_kind(h);
            win::def(h, msg, w, l)
        }
        _ => win::def(h, msg, w, l),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panes_share_what_the_bar_leaves() {
        assert_eq!(panes(true, 100, 300, 200), ((0, 0, 100, 200), (104, 0, 196, 200)));
        assert_eq!(panes(false, 50, 300, 200), ((0, 0, 300, 50), (0, 54, 300, 146)));
        assert_eq!(panes(true, 999, 300, 200), ((0, 0, 296, 200), (300, 0, 0, 200)), "the bar stays inside");
    }

    #[test]
    fn the_second_pane_kept_as_the_split_is_sized() {
        let mut s = Split { vertical: false, distance: 526, drag: None, collapsed: 0, second: true, keep: Some(210) };
        let second = |s: &Split, h: i32| panes(false, s.at(h), 300, h).1 .3;
        // the same numbers as phai-surface's own split
        assert_eq!((second(&s, 740), second(&s, 600), second(&s, 1400)), (210, 210, 210));
        assert_eq!((second(&s, 150), second(&s, 10), second(&s, 0)), (150 - BAR - MIN, 0, 0));
        s.move_to(400, 600);
        assert_eq!((s.at(600), second(&s, 740)), (400, 196));
        s.second = false;
        assert_eq!(s.at(900), 400, "the first pane keeps its size");
    }
}
