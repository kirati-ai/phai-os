//! Outlines to coverage: every edge adds the signed area it covers to the cells it crosses, and a
//! running sum along each row gives how much of each pixel is inside (non-zero filling, clamped,
//! which is right for the overlapping contours variable-font instances keep). Curves are cut into
//! lines short enough that the error stays under a tenth of a pixel.

use crate::Cmd;

/// A glyph drawn: `w` x `h` coverage values (0-255), its top-left at (`left`, `top`) from the pen
/// on the baseline (y down).
#[derive(Debug, Clone, Default)]
pub struct Bitmap {
    pub left: i32,
    pub top: i32,
    pub w: usize,
    pub h: usize,
    pub cov: Vec<u8>,
}

struct Acc {
    w: usize,
    h: usize,
    a: Vec<f32>,
}

impl Acc {
    fn line(&mut self, (x0, y0): (f32, f32), (x1, y1): (f32, f32)) {
        if (y0 - y1).abs() < 1e-6 {
            return;
        }
        let (dir, (x0, y0), (x1, y1)) = if y0 < y1 { (1.0, (x0, y0), (x1, y1)) } else { (-1.0, (x1, y1), (x0, y0)) };
        let dxdy = (x1 - x0) / (y1 - y0);
        let wmax = self.w as f32;
        let ystart = y0.max(0.0);
        let yend = y1.min(self.h as f32);
        let mut x = x0 + (ystart - y0) * dxdy;
        let mut row = ystart.floor() as usize;
        while (row as f32) < yend {
            let top = (row as f32).max(ystart);
            let bot = ((row + 1) as f32).min(yend);
            let dy = bot - top;
            if dy <= 0.0 {
                row += 1;
                continue;
            }
            let xn = x + dxdy * dy;
            let d = dy * dir;
            let (xa, xb) = if x < xn { (x.clamp(0.0, wmax), xn.clamp(0.0, wmax)) } else { (xn.clamp(0.0, wmax), x.clamp(0.0, wmax)) };
            let base = row * (self.w + 2);
            let ia = xa.floor() as usize;
            let ib = xb.ceil() as usize;
            if ib <= ia + 1 {
                // inside one cell: the part right of the edge's middle is covered
                let xm = (xa + xb) / 2.0 - ia as f32;
                self.a[base + ia] += d * (1.0 - xm);
                self.a[base + ia + 1] += d * xm;
            } else {
                // across cells: the edge's area spread by how far it runs in each
                let s = 1.0 / (xb - xa);
                let fa = xa - ia as f32;
                let a0 = 0.5 * s * (1.0 - fa) * (1.0 - fa);
                let fb = xb - (ib - 1) as f32;
                let am = 0.5 * s * fb * fb;
                self.a[base + ia] += d * a0;
                if ib == ia + 2 {
                    self.a[base + ia + 1] += d * (1.0 - a0 - am);
                } else {
                    let a1 = s * (1.5 - fa);
                    self.a[base + ia + 1] += d * (a1 - a0);
                    for i in ia + 2..ib - 1 {
                        self.a[base + i] += d * s;
                    }
                    let a2 = a1 + (ib - ia - 3) as f32 * s;
                    self.a[base + ib - 1] += d * (1.0 - a2 - am);
                }
                self.a[base + ib] += d * am;
            }
            x = xn;
            row += 1;
        }
    }
}

/// Draws an outline at `scale` pixels per font unit, the pen at x = `dx` (a fraction of a pixel).
pub fn rasterize(cmds: &[Cmd], scale: f32, dx: f32) -> Bitmap {
    rasterize_affine(cmds, [scale, 0.0, 0.0, scale, dx, 0.0])
}

/// A bitmap is never wider or taller than this many pixels, nor larger than `MAX_AREA` (a glyph asked
/// at an absurd size or matrix gives an empty bitmap, not gigabytes).
pub const MAX_SIDE: usize = 8192;
/// See [`MAX_SIDE`].
pub const MAX_AREA: usize = 1 << 24;

/// Where an outline lands in pixels under `m` (font units to pixels, y up: x' = m[0] x + m[2] y + m[4],
/// y' = m[1] x + m[3] y + m[5]): the bitmap's left, top (y down from the pen's baseline), width and
/// height, whole pixels around every point (control points too); None for no outline, a point not
/// finite, or past [`MAX_SIDE`] / [`MAX_AREA`]. What [`rasterize_affine`] gives, without drawing.
pub fn bounds_affine(cmds: &[Cmd], m: [f32; 6]) -> Option<(i32, i32, usize, usize)> {
    let (mut xmin, mut ymin, mut xmax, mut ymax) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let mut finite = true;
    let mut see = |x: f32, y: f32| {
        let (px, py) = (m[0] * x + m[2] * y + m[4], -(m[1] * x + m[3] * y + m[5]));
        finite &= px.is_finite() && py.is_finite();
        xmin = xmin.min(px);
        xmax = xmax.max(px);
        ymin = ymin.min(py);
        ymax = ymax.max(py);
    };
    for c in cmds {
        match *c {
            Cmd::Move(x, y) | Cmd::Line(x, y) => see(x, y),
            Cmd::Quad(a, b, x, y) => {
                see(a, b);
                see(x, y);
            }
            Cmd::Cubic(a, b, c, d, x, y) => {
                see(a, b);
                see(c, d);
                see(x, y);
            }
            Cmd::Close => {}
        }
    }
    if !finite || xmin > xmax || xmax - xmin > MAX_SIDE as f32 || ymax - ymin > MAX_SIDE as f32 {
        return None;
    }
    let (left, top) = (xmin.floor() as i32, ymin.floor() as i32);
    let (w, h) = ((xmax.ceil() as i32 - left).max(1) as usize, (ymax.ceil() as i32 - top).max(1) as usize);
    (w <= MAX_SIDE && h <= MAX_SIDE && w * h <= MAX_AREA).then_some((left, top, w, h))
}

/// Draws an outline under `m` (font units to pixels, y up; see [`bounds_affine`]): rotated, slanted,
/// mirrored and moved by a fraction of a pixel in x and y. An empty bitmap for what `bounds_affine`
/// refuses.
pub fn rasterize_affine(cmds: &[Cmd], m: [f32; 6]) -> Bitmap {
    let Some((left, top, w, h)) = bounds_affine(cmds, m) else { return Bitmap::default() };
    let mut acc = Acc { w, h, a: vec![0.0; (w + 2) * h + 1] };
    let px = |x: f32, y: f32| (m[0] * x + m[2] * y + m[4] - left as f32, -(m[1] * x + m[3] * y + m[5]) - top as f32);
    let (mut start, mut cur) = ((0.0, 0.0), (0.0, 0.0));
    for c in cmds {
        match *c {
            Cmd::Move(x, y) => {
                if cur != start {
                    acc.line(cur, start);
                }
                start = px(x, y);
                cur = start;
            }
            Cmd::Line(x, y) => {
                let p = px(x, y);
                acc.line(cur, p);
                cur = p;
            }
            Cmd::Quad(a, b, x, y) => {
                let (c1, p) = (px(a, b), px(x, y));
                // segments so the curve strays under 0.1 px: n = sqrt(|p0 - 2c + p| / 0.8)
                let dd = ((cur.0 - 2.0 * c1.0 + p.0).powi(2) + (cur.1 - 2.0 * c1.1 + p.1).powi(2)).sqrt();
                let n = ((dd / 0.8).sqrt().ceil() as usize).clamp(1, 64);
                let mut last = cur;
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    let q = (u * u * cur.0 + 2.0 * u * t * c1.0 + t * t * p.0, u * u * cur.1 + 2.0 * u * t * c1.1 + t * t * p.1);
                    acc.line(last, q);
                    last = q;
                }
                cur = p;
            }
            Cmd::Cubic(a, b, c, d, x, y) => {
                let (c1, c2, p) = (px(a, b), px(c, d), px(x, y));
                // segments so the curve strays under 0.1 px: the largest second difference dd bounds
                // the error by 3 dd / (4 n^2)
                let d1 = ((cur.0 - 2.0 * c1.0 + c2.0).powi(2) + (cur.1 - 2.0 * c1.1 + c2.1).powi(2)).sqrt();
                let d2 = ((c1.0 - 2.0 * c2.0 + p.0).powi(2) + (c1.1 - 2.0 * c2.1 + p.1).powi(2)).sqrt();
                let n = ((d1.max(d2) * 7.5).sqrt().ceil() as usize).clamp(1, 100);
                let mut last = cur;
                for i in 1..=n {
                    let t = i as f32 / n as f32;
                    let u = 1.0 - t;
                    let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    let q = (w0 * cur.0 + w1 * c1.0 + w2 * c2.0 + w3 * p.0, w0 * cur.1 + w1 * c1.1 + w2 * c2.1 + w3 * p.1);
                    acc.line(last, q);
                    last = q;
                }
                cur = p;
            }
            Cmd::Close => {
                if cur != start {
                    acc.line(cur, start);
                }
                cur = start;
            }
        }
    }
    if cur != start {
        acc.line(cur, start);
    }
    let mut cov = vec![0u8; w * h];
    for y in 0..h {
        let mut s = 0.0f32;
        for x in 0..w {
            s += acc.a[y * (w + 2) + x];
            cov[y * w + x] = (s.abs().min(1.0) * 255.0 + 0.5) as u8;
        }
    }
    Bitmap { left, top, w, h, cov }
}

/// How a glyph is drawn ([`draw_glyph`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphStyle {
    /// Pixels an em: the font's size on the screen (CSS px times the device's scale).
    pub size: f32,
    /// Applied to the glyph at its size, x right and y up: x' = m[0] x + m[2] y, y' = m[1] x + m[3] y
    /// (rotated, slanted, mirrored or stretched text); `[1.0, 0.0, 0.0, 1.0]` for upright text.
    pub matrix: [f32; 4],
    /// Where the pen sits in its pixel, x right and y up (a fraction of a pixel, the glyph's
    /// position less its whole pixels; any value is taken).
    pub offset: (f32, f32),
}

impl GlyphStyle {
    /// Upright at `size` pixels an em, the pen at a pixel's corner.
    pub fn new(size: f32) -> GlyphStyle {
        GlyphStyle { size, matrix: [1.0, 0.0, 0.0, 1.0], offset: (0.0, 0.0) }
    }

    /// Font units to pixels for `font`.
    fn affine(&self, font: &crate::Font) -> [f32; 6] {
        let s = self.size / font.units_per_em.max(1) as f32;
        let m = self.matrix;
        [m[0] * s, m[1] * s, m[2] * s, m[3] * s, self.offset.0, self.offset.1]
    }
}

/// Glyph `g` of `font` (at the font's instance, `Font::set_variations`) drawn as `style` says: its
/// coverage, unhinted, every pixel the outline's own area in it (non-zero filling). The bitmap's
/// `left` and `top` are from the pen (`top` y down: WebRender's top is `-top`). Empty for a glyph
/// with no outline (a space), and for a size or matrix past [`MAX_SIDE`] / [`MAX_AREA`].
pub fn draw_glyph(font: &crate::Font, g: u16, style: &GlyphStyle) -> Bitmap {
    rasterize_affine(&font.outline(g), style.affine(font))
}

/// The box [`draw_glyph`] gives (left, top, width, height), without drawing it (WebRender asks it
/// before it asks the pixels); None when `draw_glyph` gives an empty bitmap.
pub fn glyph_box(font: &crate::Font, g: u16, style: &GlyphStyle) -> Option<(i32, i32, usize, usize)> {
    bounds_affine(&font.outline(g), style.affine(font))
}

/// Glyph `g` of `font` hinted by `hinter` (made for `font` at a size: the font's own TrueType instructions at the hinter's size, moving
/// points up and down only, as smooth text on today's screens is hinted: what FreeType's light hinting
/// and DirectWrite's natural modes do), then drawn as `style` says. `style.size` may differ from the
/// hinter's (the hinted outline is scaled by their ratio: a zoom between hinted sizes); its matrix and
/// offset apply after hinting. A font without instructions, or a size its `prep` leaves unhinted, gives
/// the outline as [`draw_glyph`] does.
pub fn draw_glyph_hinted(font: &crate::Font, hinter: &crate::hint::Hinter, g: u16, style: &GlyphStyle) -> Bitmap {
    rasterize_affine(&hinter.outline(font, g), hinted_affine(hinter, style))
}

/// The box [`draw_glyph_hinted`] gives, without drawing it.
pub fn glyph_box_hinted(font: &crate::Font, hinter: &crate::hint::Hinter, g: u16, style: &GlyphStyle) -> Option<(i32, i32, usize, usize)> {
    bounds_affine(&hinter.outline(font, g), hinted_affine(hinter, style))
}

/// Pixels at the hinter's size to the style's.
fn hinted_affine(hinter: &crate::hint::Hinter, style: &GlyphStyle) -> [f32; 6] {
    let k = style.size / hinter.size();
    let m = style.matrix;
    [m[0] * k, m[1] * k, m[2] * k, m[3] * k, style.offset.0, style.offset.1]
}
