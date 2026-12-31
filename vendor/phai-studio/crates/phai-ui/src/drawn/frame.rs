//! The frame of a frameless window (`Program::frameless`), one for every system: its own three
//! buttons (minimize, maximize, close), the edges it is resized from and the parts of its top row it is
//! moved by. Lifted from win.rs, where Windows alone had them (docs/events.md, 2026-12-26). Windows is told
//! by WM_NCHITTEST; a Wayland compositor is asked (xdg_toplevel.move, resize).

use crate::drawn::{scale, WINDOW_BUTTONS};
use phai_surface::{rgba, Cursor, Painter, Rect, Theme};

/// xdg_toplevel's `resize_edge`: a corner is two of them.
pub const TOP: u32 = 1;
pub const BOTTOM: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;

/// What is at a point of a frameless window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Resized from here.
    Edge(u32),
    /// Its own button: 0 minimize, 1 maximize, 2 close.
    Button(usize),
    /// Moved from here; pressed twice, maximized or back.
    Drag,
    /// The program's own.
    Program,
}

/// What is at (x, y) of a window `w` x `h`, all in device pixels: its edges (unless maximized), its
/// buttons, then the program's drag areas.
pub fn hit(x: i32, y: i32, w: i32, h: i32, maximized: bool, drag: &[Rect]) -> Part {
    const E: i32 = 6;
    if !maximized {
        let vertical = if y < E { TOP } else if y >= h - E { BOTTOM } else { 0 };
        let across = if x < E { LEFT } else if x >= w - E { RIGHT } else { 0 };
        if vertical | across != 0 {
            return Part::Edge(vertical | across);
        }
    }
    if let Some(i) = window_buttons(w).iter().position(|r| r.contains(x, y)) {
        return Part::Button(i);
    }
    if drag.iter().any(|r| r.contains(x, y)) {
        return Part::Drag;
    }
    Part::Program
}

/// The pointer's shape over an edge.
pub fn edge_cursor(edges: u32) -> Cursor {
    match edges {
        e if e == TOP | LEFT || e == BOTTOM | RIGHT => Cursor::NwseResize,
        e if e == TOP | RIGHT || e == BOTTOM | LEFT => Cursor::NeswResize,
        LEFT | RIGHT => Cursor::EwResize,
        TOP | BOTTOM => Cursor::NsResize,
        _ => Cursor::Default,
    }
}

/// A frameless window's own buttons: (minimize, maximize, close) in a window `w` device pixels
/// wide, at the window's scale.
pub fn window_buttons(w: i32) -> [Rect; 3] {
    let s = scale();
    let bw = (WINDOW_BUTTONS as f32 / 3.0 * s).round() as i32;
    let bh = (34.0 * s).round() as i32;
    [Rect::new(w - 3 * bw, 0, bw, bh), Rect::new(w - 2 * bw, 0, bw, bh), Rect::new(w - bw, 0, bw, bh)]
}

/// The buttons drawn in theme `t`'s colours, through `c` (device pixels) on a window `w` pixels wide: the
/// window's buffer walks them as it walks the form.
pub fn draw_buttons(c: &mut dyn Painter, w: i32, ptr: (i32, i32), maximized: bool, t: &Theme) {
    let ink = if t.glass { rgba(225, 240, 232, 255) } else { Theme::solid(t.text) };
    let px = |c: &mut dyn Painter, x: i32, y: i32| c.fill(Rect::new(x, y, 1, 1), ink);
    // the marks' sizes at the window's scale (10 units: 15 pixels at 150 %), lines one pixel
    let u = |v: i32| (v as f32 * scale()).round() as i32;
    for (i, r) in window_buttons(w).iter().enumerate() {
        if r.contains(ptr.0, ptr.1) {
            let light = if i == 2 { rgba(232, 17, 35, 255) } else if t.glass { rgba(255, 255, 255, 28) } else { t.lit(40) };
            c.fill(Rect::new(r.x, r.y, r.w, r.h), light);
        }
        let (cx, cy) = (r.x + r.w / 2, r.y + r.h / 2);
        let (m, n) = (u(5), u(10));
        match i {
            0 => c.fill(Rect::new(cx - m, cy, n, 1), ink),
            1 if maximized => {
                // two windows, one behind the other
                for (ox, oy, s) in [(-u(3), -u(1), u(8)), (-u(1), -u(3), u(8))] {
                    let (x0, y0) = (cx + ox, cy + oy);
                    c.fill(Rect::new(x0, y0, s, 1), ink);
                    c.fill(Rect::new(x0, y0 + s - 1, s, 1), ink);
                    c.fill(Rect::new(x0, y0, 1, s), ink);
                    c.fill(Rect::new(x0 + s - 1, y0, 1, s), ink);
                }
            }
            1 => {
                c.fill(Rect::new(cx - m, cy - m, n, 1), ink);
                c.fill(Rect::new(cx - m, cy - m + n - 1, n, 1), ink);
                c.fill(Rect::new(cx - m, cy - m, 1, n), ink);
                c.fill(Rect::new(cx - m + n - 1, cy - m, 1, n), ink);
            }
            _ => {
                for k in 0..n {
                    px(c, cx - m + k, cy - m + k);
                    px(c, cx - m + n - 1 - k, cy - m + k);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_buttons_and_the_top_row() {
        let drag = [Rect::new(300, 0, 600, 42)];
        let at = |x, y, max| hit(x, y, 1100, 720, max, &drag);
        assert_eq!((at(2, 2, false), at(1098, 718, false)), (Part::Edge(TOP | LEFT), Part::Edge(BOTTOM | RIGHT)));
        assert_eq!((at(500, 2, false), at(1098, 300, false)), (Part::Edge(TOP), Part::Edge(RIGHT)), "an edge before the row under it");
        assert_eq!((at(500, 20, false), at(100, 20, false), at(500, 2, true)), (Part::Drag, Part::Program, Part::Drag));
        let b = window_buttons(1100);
        for (i, r) in b.iter().enumerate() {
            assert_eq!(at(r.x + 20, 15, false), Part::Button(i));
        }
        assert_eq!(edge_cursor(TOP | RIGHT), Cursor::NeswResize);
        // a window smaller than its edges and buttons is no panic
        for (w, h) in [(0, 0), (1, 1), (5, 400), (40, 8)] {
            for (x, y) in [(-1, -1), (0, 0), (w, h)] {
                hit(x, y, w, h, false, &drag);
            }
        }
    }
}
