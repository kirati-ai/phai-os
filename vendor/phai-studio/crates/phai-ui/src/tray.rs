//! The toolbar tray's drag, as Visual Studio's: take a bar by its grip and it goes where the
//! pointer goes - up or down onto another row, along a row before or after the other bars, above
//! the first row or below the last onto a row of its own.
//!
//! Windows' own rebar keeps its grip 9 pixels wide whatever the scale: at 200% that is under 5
//! design pixels, and a little to its right the pointer is on the toolbar and nothing moves (the
//! owner, 2026-12-02: hard to move a toolbar). Here the grip is [`GRIP`] design pixels wide
//! (`win::rebar_add`), the pointer over it is the four-way move cursor, and the drag is done by
//! [`place`] and [`moved`], plain functions the tests check; `phai-studio --tray-drag` drives it
//! with mouse messages in a real window.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi;
use windows::Win32::UI::Controls as cc;
use windows::Win32::UI::Input::KeyboardAndMouse as km;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging as wm;

/// A band of the tray, in the tray's order: its id, whether it is shown, whether it starts a row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Band {
    pub id: u32,
    pub shown: bool,
    pub new_row: bool,
}

/// Where a dragged bar goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    /// Onto row `row` (of the shown rows), before the bar at `pos` among that row's other bars.
    Row(usize, usize),
    /// A row of its own above the first.
    Above,
    /// A row of its own below the last.
    Below,
}

/// The shown bands by row, their ids.
pub fn rows(bands: &[Band]) -> Vec<Vec<u32>> {
    let mut out: Vec<Vec<u32>> = Vec::new();
    for b in bands.iter().filter(|b| b.shown) {
        match out.last_mut() {
            Some(row) if !b.new_row => row.push(b.id),
            _ => out.push(vec![b.id]),
        }
    }
    out
}

/// The tray's bands after bar `id` is put at `place`. Hidden bands stay where they were.
pub fn moved(bands: &[Band], id: u32, place: Place) -> Vec<Band> {
    let before = rows(bands);
    let Some(me) = bands.iter().position(|b| b.id == id) else { return bands.to_vec() };
    let mut me_band = bands[me];
    let mut rest: Vec<Band> = bands.to_vec();
    rest.remove(me);
    // The bar that came after it on its row now starts the row.
    if let Some(row) = before.iter().find(|r| r.contains(&id)) {
        if row[0] == id {
            if let Some(&next) = row.get(1) {
                if let Some(b) = rest.iter_mut().find(|b| b.id == next) {
                    b.new_row = true;
                }
            }
        }
    }
    match place {
        Place::Above => {
            if let Some(b) = rest.iter_mut().find(|b| b.shown) {
                b.new_row = true;
            }
            me_band.new_row = true;
            rest.insert(0, me_band);
        }
        Place::Below => {
            me_band.new_row = true;
            rest.push(me_band);
        }
        Place::Row(r, pos) => {
            let others: Vec<u32> = before.get(r).map(|row| row.iter().copied().filter(|&b| b != id).collect()).unwrap_or_default();
            // Its own row and nothing else on it: it stays.
            if others.is_empty() {
                return bands.to_vec();
            }
            if let Some(&at_id) = others.get(pos) {
                let at = rest.iter().position(|b| b.id == at_id).unwrap_or(rest.len());
                me_band.new_row = rest[at].new_row;
                rest[at].new_row = false;
                rest.insert(at, me_band);
            } else {
                let last = others[others.len() - 1];
                let at = rest.iter().position(|b| b.id == last).map_or(rest.len(), |i| i + 1);
                me_band.new_row = false;
                rest.insert(at, me_band);
            }
        }
    }
    rest
}

/// A row of the tray as it lies: its top and bottom, and each bar's id and middle.
#[derive(Clone, Debug)]
pub struct RowAt {
    pub top: i32,
    pub bottom: i32,
    pub bars: Vec<(u32, i32)>,
}

/// Where the pointer at `x`, `y` puts bar `id`: the row it is over, before the bars whose middle
/// lies right of it; half a row above the tray or below it, a row of its own.
pub fn place(rows: &[RowAt], id: u32, x: i32, y: i32) -> Place {
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else { return Place::Below };
    if y < first.top - (first.bottom - first.top) / 2 {
        return Place::Above;
    }
    if y >= last.bottom + (last.bottom - last.top) / 2 {
        return Place::Below;
    }
    let r = rows.iter().position(|row| y < row.bottom).unwrap_or(rows.len() - 1);
    let pos = rows[r].bars.iter().filter(|(b, mid)| *b != id && *mid < x).count();
    Place::Row(r, pos)
}

// --- the tray window --------------------------------------------------------------------------

const RB_HITTEST: u32 = 0x0408;
const RB_GETRECT: u32 = 0x0409;
const RB_SETBANDINFOW: u32 = 0x040B;
const RB_GETBANDCOUNT: u32 = 0x040C;
const RB_GETBANDINFOW: u32 = 0x041C;
const RB_IDTOINDEX: u32 = 0x0410;
const RB_MOVEBAND: u32 = 0x0427;
const RBBS_BREAK: u32 = 0x0001;
const RBBS_HIDDEN: u32 = 0x0008;
const RBHT_CAPTION: u32 = 0x0002;
const RBHT_GRABBER: u32 = 0x0004;

/// The grip's width, design pixels: wider than Windows' own, so it is easy to take hold of.
pub const GRIP: i32 = 12;

#[repr(C)]
struct HitTest {
    pt: POINT,
    flags: u32,
    band: i32,
}

thread_local! {
    /// The bar being dragged: the tray and the band's id.
    static DRAG: Cell<Option<(isize, u32)>> = const { Cell::new(None) };
}

/// Makes `rb`, a rebar, drag its bars as this module does.
pub fn attach(rb: HWND) {
    unsafe {
        let _ = SetWindowSubclass(rb, Some(tray_proc), 0x7EA7, 0);
    }
}

fn info(rb: HWND, i: usize, mask: u32) -> cc::REBARBANDINFOW {
    let mut get = cc::REBARBANDINFOW { cbSize: std::mem::size_of::<cc::REBARBANDINFOW>() as u32, fMask: mask, ..Default::default() };
    unsafe {
        wm::SendMessageW(rb, RB_GETBANDINFOW, Some(WPARAM(i)), Some(LPARAM(&mut get as *mut _ as isize)));
    }
    get
}

fn count(rb: HWND) -> usize {
    unsafe { wm::SendMessageW(rb, RB_GETBANDCOUNT, None, None).0.max(0) as usize }
}

/// The tray's bands now, in order.
pub fn bands(rb: HWND) -> Vec<Band> {
    (0..count(rb))
        .map(|i| {
            let b = info(rb, i, cc::RBBIM_ID | cc::RBBIM_STYLE);
            Band { id: b.wID, shown: b.fStyle & RBBS_HIDDEN == 0, new_row: b.fStyle & RBBS_BREAK != 0 }
        })
        .collect()
}

/// The shown rows as they lie now.
fn rows_at(rb: HWND) -> Vec<RowAt> {
    let mut out: Vec<RowAt> = Vec::new();
    for i in 0..count(rb) {
        let b = info(rb, i, cc::RBBIM_ID | cc::RBBIM_STYLE);
        if b.fStyle & RBBS_HIDDEN != 0 {
            continue;
        }
        let mut r = RECT::default();
        unsafe {
            wm::SendMessageW(rb, RB_GETRECT, Some(WPARAM(i)), Some(LPARAM(&mut r as *mut _ as isize)));
        }
        let mid = (r.left + r.right) / 2;
        match out.last_mut() {
            Some(row) if r.top < row.bottom && r.bottom > row.top => {
                row.bars.push((b.wID, mid));
                row.bottom = row.bottom.max(r.bottom);
            }
            _ => out.push(RowAt { top: r.top, bottom: r.bottom, bars: vec![(b.wID, mid)] }),
        }
    }
    out
}

/// Lays the tray's bands out as `want`: the bar that moved put in its place, each row's start
/// marked. Says whether anything changed.
fn apply(rb: HWND, want: &[Band]) -> bool {
    let now = bands(rb);
    if now == want {
        return false;
    }
    unsafe {
        for (to, b) in want.iter().enumerate() {
            let from = wm::SendMessageW(rb, RB_IDTOINDEX, Some(WPARAM(b.id as usize)), None).0;
            if from >= 0 && from as usize != to {
                wm::SendMessageW(rb, RB_MOVEBAND, Some(WPARAM(from as usize)), Some(LPARAM(to as isize)));
            }
        }
        for (i, b) in want.iter().enumerate() {
            let get = info(rb, i, cc::RBBIM_STYLE);
            let style = if b.new_row { get.fStyle | RBBS_BREAK } else { get.fStyle & !RBBS_BREAK };
            if style != get.fStyle {
                let set = cc::REBARBANDINFOW { cbSize: std::mem::size_of::<cc::REBARBANDINFOW>() as u32, fMask: cc::RBBIM_STYLE, fStyle: style, ..Default::default() };
                wm::SendMessageW(rb, RB_SETBANDINFOW, Some(WPARAM(i)), Some(LPARAM(&set as *const _ as isize)));
            }
        }
    }
    true
}

/// Drags bar `id` of `rb` to the pointer at `x`, `y` (the tray's client pixels), as a mouse move
/// during a drag does. Says whether the bar moved. When the tray's height changes, Windows tells
/// its parent (`RBN_HEIGHTCHANGE`), so the panes below take the room.
pub fn drag_to(rb: HWND, id: u32, x: i32, y: i32) -> bool {
    apply(rb, &moved(&bands(rb), id, place(&rows_at(rb), id, x, y)))
}

/// The band whose grip is at `x`, `y`, its id.
fn grip_at(rb: HWND, x: i32, y: i32) -> Option<u32> {
    let mut hit = HitTest { pt: POINT { x, y }, flags: 0, band: -1 };
    unsafe {
        wm::SendMessageW(rb, RB_HITTEST, None, Some(LPARAM(&mut hit as *mut _ as isize)));
    }
    (hit.band >= 0 && (hit.flags == RBHT_GRABBER || hit.flags == RBHT_CAPTION)).then(|| info(rb, hit.band as usize, cc::RBBIM_ID).wID)
}

extern "system" fn tray_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        wm::WM_SETCURSOR => {
            let mut p = POINT::default();
            unsafe {
                let _ = wm::GetCursorPos(&mut p);
                let _ = Gdi::ScreenToClient(h, &mut p);
            }
            if grip_at(h, p.x, p.y).is_some() {
                unsafe {
                    let _ = wm::SetCursor(wm::LoadCursorW(None, wm::IDC_SIZEALL).ok());
                }
                return LRESULT(1);
            }
        }
        wm::WM_LBUTTONDOWN => {
            let (x, y) = crate::win::point_of(l);
            if let Some(id) = grip_at(h, x, y) {
                DRAG.with(|d| d.set(Some((h.0 as isize, id))));
                unsafe {
                    km::SetCapture(h);
                    let _ = wm::SetCursor(wm::LoadCursorW(None, wm::IDC_SIZEALL).ok());
                }
                return LRESULT(0);
            }
        }
        wm::WM_MOUSEMOVE => {
            if let Some((rb, id)) = DRAG.with(|d| d.get()) {
                if rb == h.0 as isize {
                    let (x, y) = crate::win::point_of(l);
                    drag_to(h, id, x, y);
                    return LRESULT(0);
                }
            }
        }
        wm::WM_LBUTTONUP | wm::WM_CAPTURECHANGED if DRAG.with(|d| d.get()).is_some_and(|(rb, _)| rb == h.0 as isize) => {
            DRAG.with(|d| d.set(None));
            if msg == wm::WM_LBUTTONUP {
                unsafe {
                    let _ = km::ReleaseCapture();
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefSubclassProc(h, msg, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tray(spec: &[(u32, bool, bool)]) -> Vec<Band> {
        spec.iter().map(|&(id, shown, new_row)| Band { id, shown, new_row }).collect()
    }

    /// Standard on row 1, Layout on row 2, Debug hidden - Studio's tray as it opens.
    fn studio() -> Vec<Band> {
        tray(&[(1, true, false), (2, true, true), (3, false, false)])
    }

    #[test]
    fn a_bar_alone_on_its_row_goes_up_beside_the_other() {
        let t = moved(&studio(), 2, Place::Row(0, 1));
        assert_eq!(rows(&t), vec![vec![1, 2]]);
        // And before it.
        assert_eq!(rows(&moved(&studio(), 2, Place::Row(0, 0))), vec![vec![2, 1]]);
    }

    #[test]
    fn a_bar_goes_down_onto_a_row_of_its_own() {
        let one = moved(&studio(), 2, Place::Row(0, 1));
        assert_eq!(rows(&moved(&one, 2, Place::Below)), vec![vec![1], vec![2]]);
        // The first bar taken off its row: the one after it starts the row.
        assert_eq!(rows(&moved(&one, 1, Place::Below)), vec![vec![2], vec![1]]);
        assert_eq!(rows(&moved(&studio(), 2, Place::Above)), vec![vec![2], vec![1]]);
    }

    #[test]
    fn a_bar_alone_staying_on_its_row_does_not_move() {
        assert_eq!(moved(&studio(), 2, Place::Row(1, 0)), studio());
        assert_eq!(moved(&studio(), 1, Place::Row(0, 0)), studio());
    }

    #[test]
    fn a_bar_moves_along_its_row() {
        let t = tray(&[(1, true, false), (2, true, false), (4, true, false)]);
        assert_eq!(rows(&moved(&t, 1, Place::Row(0, 2))), vec![vec![2, 4, 1]]);
        assert_eq!(rows(&moved(&t, 4, Place::Row(0, 0))), vec![vec![4, 1, 2]]);
        assert_eq!(moved(&t, 2, Place::Row(0, 1)), t);
    }

    #[test]
    fn a_hidden_bar_keeps_its_place() {
        let t = moved(&studio(), 2, Place::Row(0, 0));
        assert_eq!(t.iter().find(|b| b.id == 3), Some(&Band { id: 3, shown: false, new_row: false }));
        // Shown again, it is on the row it was put with.
        let shown: Vec<Band> = t.iter().map(|b| Band { shown: true, ..*b }).collect();
        assert_eq!(rows(&shown), vec![vec![2, 1, 3]]);
    }

    #[test]
    fn the_pointer_picks_the_row_and_the_place() {
        let at = [RowAt { top: 0, bottom: 30, bars: vec![(1, 200)] }, RowAt { top: 30, bottom: 60, bars: vec![(2, 150)] }];
        assert_eq!(place(&at, 2, 300, 10), Place::Row(0, 1));
        assert_eq!(place(&at, 2, 50, 10), Place::Row(0, 0));
        assert_eq!(place(&at, 2, 50, 45), Place::Row(1, 0));
        // Just under the tray it is still the last row; half a row under, a row of its own.
        assert_eq!(place(&at, 1, 50, 70), Place::Row(1, 0));
        assert_eq!(place(&at, 1, 50, 75), Place::Below);
        assert_eq!(place(&at, 2, 50, -20), Place::Above);
    }

    #[test]
    fn up_and_back_does_not_swing() {
        // Layout taken up beside Standard: the tray is one row; the pointer still over it stays.
        let one = [RowAt { top: 0, bottom: 30, bars: vec![(1, 150), (2, 400)] }];
        let t = moved(&studio(), 2, place(&one, 2, 380, 20));
        assert_eq!(rows(&t), vec![vec![1, 2]]);
        assert_eq!(moved(&t, 2, place(&one, 2, 380, 40)), t);
    }
}
