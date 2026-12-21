//! What a spreadsheet lays over its cells besides their words (Phai Office's ปล้องไผ่ asked for
//! them: spec-plong 7.4 and 8.6): a conditional format's data bar ([`Bar`]) and icon ([`Icon`])
//! in a cell, the drop arrow of a cell whose validation is a list ([`Grid::list_button`]), red
//! rings round cells whose values fail their validation ([`Grid::circles`]), and the input
//! message beside the active cell ([`Grid::tip`]).
//!
//! The program works out what each cell shows (which icon, how long a bar): the grid only draws
//! it, and only in the cells in view. Icons are drawn from shapes (no picture files), so they are
//! sharp at every zoom; their meaning is the program's (arrows, lights, flags, signs, ticks,
//! stars, triangles, signal bars, quarters, boxes).
//!
//! What if: a bar's ends outside 0 to 1 are brought inside the cell; a cell too small for an icon
//! draws none; rings of cells out of view are not drawn (the program keeps at most a few hundred,
//! as a spreadsheet does); a message longer than the view is cut at the view's edge.

use super::*;

/// A data bar in a cell: from `from` to `to` across the cell's inner width (0 its left edge, 1 its
/// right; `to` below `from` for a negative value drawn leftward from the axis), its colour,
/// gradient (fading toward white at its far end) or solid, a border, and an axis (a dashed line)
/// at `axis` when the bars have one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bar {
    pub from: f32,
    pub to: f32,
    pub color: Rgb,
    pub gradient: bool,
    pub border: Option<Rgb>,
    pub axis: Option<f32>,
}

/// The shapes of a spreadsheet's icon sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconShape {
    /// Arrows: up, up and right, right, down and right, down.
    Up,
    UpRight,
    Right,
    DownRight,
    Down,
    /// A light (a filled circle), and one with a dark rim.
    Dot,
    RimDot,
    /// Signs: a triangle, a diamond.
    Triangle,
    Diamond,
    Flag,
    /// Symbols alone, and white in a circle of the colour.
    Check,
    Exclaim,
    Cross,
    CheckDot,
    ExclaimDot,
    CrossDot,
    /// A star: 0 empty, 1 half, 2 full.
    Star(u8),
    /// Triangles: up, a dash, down.
    TriUp,
    Dash,
    TriDown,
    /// Signal bars, quarters of a circle, boxes of four: how many of four are filled.
    Bars(u8),
    Quarter(u8),
    Boxes(u8),
}

/// An icon at a cell's left, in its colour.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Icon {
    pub shape: IconShape,
    pub color: Rgb,
}

/// A message beside a cell (a validation's input message): its title (bold) and words.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tip {
    pub at: At,
    pub title: String,
    pub text: String,
    /// A place the message must not cover (a list opened under its cell, in the window's pixels):
    /// the message goes to its right, or to its left when the window has no room there, as a
    /// spreadsheet moves its input message aside for the list.
    pub beside: Option<crate::Rect>,
}

/// An icon's side at 100 per cent.
pub const ICON: i32 = 16;

/// The room an icon takes at a cell's left (with its margin), at zoom `z`.
pub fn icon_room(z: f32) -> i32 {
    (ICON as f32 * z).round() as i32 + 4
}

/// `c` mixed toward white by `t` (0: `c`, 1: white).
fn toward_white(c: Rgb, t: f32) -> Rgb {
    let m = |v: u8| (f32::from(v) + (255.0 - f32::from(v)) * t.clamp(0.0, 1.0)).round() as u8;
    (m(c.0), m(c.1), m(c.2))
}

/// Draws `b` in `cell`.
pub(super) fn draw_bar(p: &mut dyn Painter, cell: Rect, b: &Bar) {
    let inner = Rect::new(cell.x + 2, cell.y + 2, (cell.w - 5).max(0), (cell.h - 5).max(0));
    if inner.w < 2 || inner.h < 2 {
        return;
    }
    let px = |f: f32| inner.x + (f.clamp(0.0, 1.0) * inner.w as f32).round() as i32;
    let (a, z) = (px(b.from), px(b.to));
    let (left, right) = (a.min(z), a.max(z));
    if right > left {
        if b.gradient {
            // bands of four pixels, from the colour at the axis end to near white at the far end
            let span = (right - left).max(1);
            let mut x = left;
            while x < right {
                let w = 4.min(right - x);
                let far = if z >= a { (x - left) as f32 / span as f32 } else { (right - x - w) as f32 / span as f32 };
                p.fill(Rect::new(x, inner.y, w, inner.h), solid(toward_white(b.color, far * 0.85)));
                x += 4;
            }
        } else {
            p.fill(Rect::new(left, inner.y, right - left, inner.h), solid(b.color));
        }
        if let Some(bc) = b.border {
            let c = solid(bc);
            p.fill(Rect::new(left, inner.y, right - left, 1), c);
            p.fill(Rect::new(left, inner.bottom() - 1, right - left, 1), c);
            p.fill(Rect::new(left, inner.y, 1, inner.h), c);
            p.fill(Rect::new(right - 1, inner.y, 1, inner.h), c);
        }
    }
    if let Some(ax) = b.axis {
        let x = px(ax);
        let mut y = inner.y;
        while y < inner.bottom() {
            p.fill(Rect::new(x, y, 1, 2.min(inner.bottom() - y)), solid((40, 40, 40)));
            y += 4;
        }
    }
}

/// The square an icon takes in `cell` at zoom `z`: at its left, in the middle up and down; None
/// when the cell is too small.
pub fn icon_rect(cell: Rect, z: f32) -> Option<Rect> {
    let s = ((ICON as f32 * z).round() as i32).min(cell.h - 4).min(cell.w - 4);
    (s >= 6).then(|| Rect::new(cell.x + 2, cell.y + (cell.h - s) / 2, s, s))
}

/// Draws `icon` in square `r`: each pixel from the shape, looked at nine times for soft edges.
pub(super) fn draw_icon(p: &mut dyn Painter, r: Rect, icon: &Icon) {
    let (x0, y0, side) = (r.x as f32, r.y as f32, r.w.max(1) as f32);
    let ic = *icon;
    p.round(r, 0.0, &mut |x, y, _| {
        let mut acc = [0.0f32; 3];
        let mut n = 0.0;
        for sy in 0..3 {
            for sx in 0..3 {
                let u = (x as f32 + (sx as f32 + 0.5) / 3.0 - x0) / side - 0.5;
                let v = (y as f32 + (sy as f32 + 0.5) / 3.0 - y0) / side - 0.5;
                if let Some(c) = shade(&ic, u, v) {
                    acc[0] += f32::from(c.0);
                    acc[1] += f32::from(c.1);
                    acc[2] += f32::from(c.2);
                    n += 1.0;
                }
            }
        }
        if n == 0.0 {
            return 0;
        }
        rgba((acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8, (255.0 * n / 9.0) as u8)
    });
}

const RIM: Rgb = (70, 70, 70);
const EMPTY: Rgb = (200, 200, 200);
const WHITE: Rgb = (255, 255, 255);

/// The distance from (u, v) to the segment (a, b).
fn seg(u: f32, v: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((u - a.0) * dx + (v - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((u - a.0 - t * dx).powi(2) + (v - a.1 - t * dy).powi(2)).sqrt()
}

/// An arrow pointing up at (u, v) (the middle at 0, 0; v grows downward).
fn arrow_up(u: f32, v: f32) -> bool {
    let head = (-0.46..=0.02).contains(&v) && u.abs() <= (v + 0.46) * 0.95;
    let shaft = u.abs() <= 0.13 && (-0.05..=0.44).contains(&v);
    head || shaft
}

/// Whether (u, v) is inside a five-pointed star of outer radius `ro`.
fn in_star(u: f32, v: f32, ro: f32) -> bool {
    let ri = ro * 0.42;
    let pts: Vec<(f32, f32)> = (0..10)
        .map(|k| {
            let a = std::f32::consts::PI * k as f32 / 5.0;
            let rr = if k % 2 == 0 { ro } else { ri };
            (rr * a.sin(), -rr * a.cos() + 0.04)
        })
        .collect();
    let mut inside = false;
    let mut j = pts.len() - 1;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[j]);
        if (a.1 > v) != (b.1 > v) && u < (b.0 - a.0) * (v - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// The colour of icon `ic` at (u, v), each from -0.5 to 0.5; None outside it.
pub(super) fn shade(ic: &Icon, u: f32, v: f32) -> Option<Rgb> {
    let c = ic.color;
    let d = (u * u + v * v).sqrt();
    let rot = |deg: f32| {
        let a = deg.to_radians();
        (u * a.cos() + v * a.sin(), -u * a.sin() + v * a.cos())
    };
    let check = |u: f32, v: f32, w: f32| seg(u, v, (-0.3, 0.02), (-0.08, 0.24)) <= w || seg(u, v, (-0.08, 0.24), (0.32, -0.26)) <= w;
    let exclaim = |u: f32, v: f32, w: f32| (u.abs() <= w && (-0.34..=0.1).contains(&v)) || ((u * u + (v - 0.26).powi(2)).sqrt() <= w * 1.1);
    let cross = |u: f32, v: f32, w: f32| u.abs() <= 0.28 && v.abs() <= 0.28 && ((u - v).abs() <= w * 1.4 || (u + v).abs() <= w * 1.4);
    match ic.shape {
        IconShape::Up => arrow_up(u, v).then_some(c),
        IconShape::UpRight => {
            let (a, b) = rot(45.0);
            arrow_up(a, b).then_some(c)
        }
        IconShape::Right => {
            let (a, b) = rot(90.0);
            arrow_up(a, b).then_some(c)
        }
        IconShape::DownRight => {
            let (a, b) = rot(135.0);
            arrow_up(a, b).then_some(c)
        }
        IconShape::Down => arrow_up(u, -v).then_some(c),
        IconShape::Dot => (d <= 0.42).then_some(c),
        IconShape::RimDot => {
            if d <= 0.34 {
                Some(c)
            } else {
                (d <= 0.47).then_some(RIM)
            }
        }
        IconShape::Triangle => ((-0.4..=0.4).contains(&v) && u.abs() <= (v + 0.4) * 0.6).then_some(c),
        IconShape::Diamond => (u.abs() + v.abs() <= 0.44).then_some(c),
        IconShape::Flag => {
            if (-0.36..=-0.28).contains(&u) && v.abs() <= 0.46 {
                Some(RIM)
            } else {
                ((-0.28..=0.38).contains(&u) && (-0.46..=0.06).contains(&v)).then_some(c)
            }
        }
        IconShape::Check => check(u, v, 0.08).then_some(c),
        IconShape::Exclaim => exclaim(u, v, 0.08).then_some(c),
        IconShape::Cross => cross(u, v, 0.07).then_some(c),
        IconShape::CheckDot | IconShape::ExclaimDot | IconShape::CrossDot => {
            if d > 0.48 {
                return None;
            }
            let mark = match ic.shape {
                IconShape::CheckDot => check(u * 1.25, v * 1.25, 0.08),
                IconShape::ExclaimDot => exclaim(u * 1.3, v * 1.3, 0.08),
                _ => cross(u * 1.3, v * 1.3, 0.07),
            };
            Some(if mark { WHITE } else { c })
        }
        IconShape::Star(n) => {
            if !in_star(u, v, 0.5) {
                return None;
            }
            let filled = n >= 2 || (n == 1 && u <= 0.0);
            if filled {
                Some(c)
            } else if in_star(u, v, 0.33) {
                Some(WHITE)
            } else {
                Some(c)
            }
        }
        IconShape::TriUp => ((-0.3..=0.3).contains(&v) && u.abs() <= (v + 0.3) * 0.8).then_some(c),
        IconShape::Dash => (u.abs() <= 0.34 && v.abs() <= 0.08).then_some(c),
        IconShape::TriDown => ((-0.3..=0.3).contains(&v) && u.abs() <= (0.3 - v) * 0.8).then_some(c),
        IconShape::Bars(n) => {
            // four bars, each taller, from the left; those of `n` in the colour
            for k in 0..4 {
                let left = -0.44 + k as f32 * 0.235;
                let top = 0.3 - k as f32 * 0.25;
                if (left..=left + 0.16).contains(&u) && (top..=0.44).contains(&v) {
                    return Some(if (k as u8) < n { c } else { EMPTY });
                }
            }
            None
        }
        IconShape::Quarter(n) => {
            if d > 0.46 {
                return None;
            }
            if d > 0.38 {
                return Some(c);
            }
            // clockwise from the top: the part `n` quarters fill
            let a = u.atan2(-v).rem_euclid(std::f32::consts::TAU);
            Some(if a < f32::from(n.min(4)) * std::f32::consts::FRAC_PI_2 { c } else { WHITE })
        }
        IconShape::Boxes(n) => {
            // four boxes, two by two, filled left to right, top to bottom
            let (cu, cv) = (u + 0.5, v + 0.5);
            let (i, j) = ((cu / 0.5).floor() as i32, (cv / 0.5).floor() as i32);
            let (fu, fv) = (cu - i as f32 * 0.5, cv - j as f32 * 0.5);
            if !(0..2).contains(&i) || !(0..2).contains(&j) || !(0.04..=0.46).contains(&fu) || !(0.04..=0.46).contains(&fv) {
                return None;
            }
            let k = (j * 2 + i) as u8;
            Some(if k < n { c } else { EMPTY })
        }
    }
}

impl Grid {
    /// The drop arrow of [`Grid::list_button`]'s cell: just right of the cell, as tall as it, when
    /// the cell is in view and nothing is typed in it.
    pub fn list_button_rect(&self, r: Rect) -> Option<Rect> {
        let at = self.list_button?;
        let cell = self.area_rect(r, at)?;
        let w = ((ICON as f32 * self.scale()).round() as i32).clamp(10, 40);
        Some(Rect::new(cell.right(), cell.y, w, cell.h))
    }
}

/// The list button, the rings and the message, over the cells (from [`draw_over`]).
pub(super) fn draw_marks(p: &mut dyn Painter, r: Rect, g: &Grid, t: &Theme) {
    let area = g.cells_rect(r);
    for &at in &g.circles {
        if let Some(c) = g.area_rect(r, at) {
            let o = Rect::new(c.x - 4, c.y - 3, c.w + 8, c.h + 6);
            let (cx, cy, rx, ry) = (o.x as f32 + o.w as f32 / 2.0, o.y as f32 + o.h as f32 / 2.0, o.w as f32 / 2.0, o.h as f32 / 2.0);
            p.round(o, 0.0, &mut |x, y, _| {
                let (dx, dy) = ((x as f32 + 0.5 - cx) / rx, (y as f32 + 0.5 - cy) / ry);
                let e = (dx * dx + dy * dy).sqrt();
                // two pixels of ring, softened at both edges
                let px = 1.0 / rx.min(ry);
                let k = 1.0 - ((e - (1.0 - px)).abs() / (px * 1.2)).min(1.0);
                if k <= 0.0 {
                    0
                } else {
                    rgba(220, 20, 20, (255.0 * k) as u8)
                }
            });
        }
    }
    if g.editing.is_none() {
        if let Some(b) = g.list_button_rect(r) {
            p.fill(b, rgba(150, 156, 164, 255));
            p.fill(Rect::new(b.x + 1, b.y + 1, b.w - 2, b.h - 2), rgba(243, 244, 246, 255));
            let (cx, cy) = (b.x + b.w / 2, b.y + b.h / 2);
            let half = (b.w / 4).clamp(2, 5);
            for k in 0..=half {
                p.fill(Rect::new(cx - (half - k), cy - half / 2 + k, 2 * (half - k) + 1, 1), rgba(60, 64, 70, 255));
            }
        }
    }
    if let Some(tip) = &g.tip {
        if let Some(c) = g.area_rect(r, tip.at) {
            let size = cell_size();
            let width = 230;
            let lines = edit::wrap(p, &tip.text, size, (width - 16) as f32);
            let step = (size * 1.35).round() as i32;
            let h = 10 + if tip.title.is_empty() { 0 } else { step } + step * lines.len().max(1) as i32;
            let mut x = c.x + c.w / 2;
            let mut y = c.bottom() + 6;
            if x + width > area.right() {
                x = (area.right() - width).max(area.x);
            }
            if y + h > area.bottom() {
                y = (c.y - h - 6).max(area.y);
            }
            if let Some(b) = tip.beside.filter(|b| b.w > 0 && b.h > 0) {
                // beside the list: at its right (its top), else its left, never over it
                if Rect::new(x, y, width, h).intersects(&b) {
                    x = if b.right() + 4 + width <= area.right() { b.right() + 4 } else { (b.x - 4 - width).max(area.x) };
                    y = b.y.clamp(area.y, (area.bottom() - h).max(area.y));
                }
            }
            let bx = Rect::new(x, y, width, h);
            p.fill(bx, rgba(120, 120, 120, 255));
            p.fill(Rect::new(bx.x + 1, bx.y + 1, bx.w - 2, bx.h - 2), rgba(255, 255, 225, 255));
            p.clip(Some(bx));
            let mut base = y + 5 + (size * 0.95).round() as i32;
            if !tip.title.is_empty() {
                p.text(&tip.title, size, x + 8, base, INK, true);
                base += step;
            }
            for (a, b) in lines {
                let words = tip.text[a..b].trim_end_matches(['\n', '\r']);
                p.text(words, size, x + 8, base, INK, false);
                base += step;
            }
            p.clip(Some(area));
            let _ = t;
        }
    }
}
