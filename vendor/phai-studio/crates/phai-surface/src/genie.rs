//! The genie (phai-os's request 7; made by hand in phai-display's `Canvas::genie` first, 3 seconds
//! as the owner chose): a window's picture poured between where it stands (`from`) and a tile
//! (`to`: its dock tile, or the button that opened it), `t` from 0 (the window as it is) to 1 (gone
//! into the tile). In the first 40 % its sides bend toward the tile, more the nearer they are to
//! it; then the picture slides down the funnel, the end nearer the tile faster, and is squeezed in.
//! A tile above the window pours the same way upward. Run `t` backward and it comes out.
//!
//! [`rows`] gives the shape, row by row, for any canvas; [`crate::Pixels::genie`] draws it.

use crate::Rect;

/// How long the owner chose it to take, seconds.
pub const SECONDS: f32 = 3.0;

/// One row of the poured picture: at `y`, from `left` to `right`, showing the picture's row at `v`
/// (0 its top, 1 its bottom).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Row {
    pub y: i32,
    pub left: f32,
    pub right: f32,
    pub v: f32,
}

fn smooth(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

/// How opaque the picture is at `t`: whole, fading in the last 15 %.
pub fn alpha(t: f32) -> f32 {
    if t > 0.85 {
        ((1.0 - t) / 0.15).max(0.0)
    } else {
        1.0
    }
}

/// The rows the picture covers at `t` (pixels of the same canvas as `from` and `to`).
pub fn rows(from: Rect, to: Rect, t: f32) -> Vec<Row> {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 || from.w <= 0 || from.h <= 0 {
        return Vec::new();
    }
    let up = to.y + to.h / 2 < from.y + from.h / 2;
    let a = smooth((t / 0.4).min(1.0));
    let b = smooth(((t - 0.4) / 0.6).clamp(0.0, 1.0));
    let total = if up { from.bottom() - to.y } else { to.bottom() - from.y }.max(1) as f32;
    let hf = (from.h as f32 / total).min(1.0);
    let (top, bot) = (b, hf + b * (1.0 - hf));
    if bot - top <= 0.0005 {
        return Vec::new();
    }
    let (y0, y1) = if up { (to.y, from.bottom()) } else { (from.y, to.bottom()) };
    let mut out = Vec::new();
    for y in y0..y1 {
        // p runs from the window's far edge toward the tile
        let p = if up { (from.bottom() - 1 - y) as f32 / total } else { (y - from.y) as f32 / total };
        let mut v = (p - top) / (bot - top);
        if !(0.0..1.0).contains(&v) {
            continue;
        }
        if up {
            v = 1.0 - v;
        }
        let f = a * smooth(p.clamp(0.0, 1.0));
        let left = from.x as f32 + (to.x - from.x) as f32 * f;
        let right = from.right() as f32 + (to.right() - from.right()) as f32 * f;
        if right - left >= 1.0 {
            out.push(Row { y, left, right, v });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_pours_into_the_tile_and_comes_out() {
        let win = Rect::new(100, 100, 400, 300);
        let tile = Rect::new(280, 700, 44, 44);
        let at0 = rows(win, tile, 0.0);
        assert_eq!(at0.len(), 300, "at first: the window as it is");
        assert!(at0.iter().all(|r| r.left == 100.0 && r.right == 500.0));
        assert_eq!((at0[0].v, at0[0].y), (0.0, 100));
        // part way: its lower rows narrower, nearer the tile
        let mid = rows(win, tile, 0.4);
        let (first, last) = (mid.first().unwrap(), mid.last().unwrap());
        assert!(last.right - last.left < first.right - first.left, "the funnel narrows toward the tile");
        // later: the picture has slid down; its top row lower than the window's
        let late = rows(win, tile, 0.8);
        assert!(late.first().unwrap().y > 300, "{:?}", late.first());
        assert!(late.last().unwrap().y < 744);
        assert!(rows(win, tile, 1.0).is_empty(), "gone");
        assert!(alpha(0.5) == 1.0 && alpha(0.95) < 0.5);
        // a tile above: it pours upward, its bottom row last to go
        let up = rows(Rect::new(100, 300, 400, 300), Rect::new(10, 10, 40, 40), 0.8);
        assert!(up.last().unwrap().y < 600 && up.first().unwrap().y >= 10);
    }
}
