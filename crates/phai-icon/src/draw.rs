//! Drawing an icon to pixels: curves flattened to lines, strokes turned into the outlines they
//! cover (a band for each line, a disc at each corner and round end: round joins and caps are
//! exactly that union), then every outline filled by scanlines with the non-zero or even-odd rule,
//! exact across each row and 16 samples down each pixel, and laid over what is drawn already.

use crate::path::{Seg, Sub, P};
use crate::{Cap, FillRule, Icon, Matrix, Paint};

/// An RGBA picture, 8 bits a channel, not premultiplied, rows top to bottom.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl Image {
    pub fn alpha(&self, x: usize, y: usize) -> u8 {
        self.rgba[(y * self.width + x) * 4 + 3]
    }
}

const SUB: usize = 16;

fn apply(m: &Matrix, p: P) -> P {
    (m[0] * p.0 + m[2] * p.1 + m[4], m[1] * p.0 + m[3] * p.1 + m[5])
}

/// Points along a subpath, curves split until each piece is within a tenth of a pixel.
fn flatten(sub: &Sub, m: &Matrix) -> Vec<P> {
    let mut pts = vec![apply(m, sub.start)];
    let mut cur = sub.start;
    for s in &sub.segs {
        match *s {
            Seg::Line(p) => {
                pts.push(apply(m, p));
                cur = p;
            }
            Seg::Cubic(c1, c2, p) => {
                let (a, b, c, d) = (apply(m, cur), apply(m, c1), apply(m, c2), apply(m, p));
                let hull = ((b.0 - a.0).hypot(b.1 - a.1)) + ((c.0 - b.0).hypot(c.1 - b.1)) + ((d.0 - c.0).hypot(d.1 - c.1));
                let n = ((hull / 0.5).sqrt() * 2.0).ceil().clamp(1.0, 200.0) as usize;
                for i in 1..=n {
                    let t = i as f64 / n as f64;
                    let u = 1.0 - t;
                    let x = u * u * u * a.0 + 3.0 * u * u * t * b.0 + 3.0 * u * t * t * c.0 + t * t * t * d.0;
                    let y = u * u * u * a.1 + 3.0 * u * u * t * b.1 + 3.0 * u * t * t * c.1 + t * t * t * d.1;
                    pts.push((x, y));
                }
                cur = p;
            }
        }
    }
    if sub.closed && pts.len() > 1 && pts.first() != pts.last() {
        pts.push(pts[0]);
    }
    pts
}

fn area(poly: &[P]) -> f64 {
    let mut a = 0.0;
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        a += p.0 * q.1 - q.0 * p.1;
    }
    a / 2.0
}

/// Makes every outline turn the same way, so with non-zero filling they only ever add up.
fn same_way(mut poly: Vec<P>) -> Vec<P> {
    if area(&poly) < 0.0 {
        poly.reverse();
    }
    poly
}

fn disc(c: P, r: f64) -> Vec<P> {
    let n = ((r * 8.0).ceil() as usize).clamp(12, 96);
    (0..n).map(|i| {
        let a = std::f64::consts::TAU * i as f64 / n as f64;
        (c.0 + r * a.cos(), c.1 + r * a.sin())
    }).collect()
}

/// The outlines a stroke of `width` covers along `pts`.
fn stroke_outlines(pts: &[P], closed: bool, width: f64, cap: Cap, out: &mut Vec<Vec<P>>) {
    let r = width / 2.0;
    if r <= 0.0 || pts.is_empty() {
        return;
    }
    let mut any = false;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dy);
        if len < 1e-9 {
            continue;
        }
        any = true;
        let (nx, ny) = (-dy / len * r, dx / len * r);
        out.push(same_way(vec![(a.0 + nx, a.1 + ny), (b.0 + nx, b.1 + ny), (b.0 - nx, b.1 - ny), (a.0 - nx, a.1 - ny)]));
    }
    // round joins at every inner point; round caps at the ends (or a dot for a zero-length line)
    let n = pts.len();
    for (i, p) in pts.iter().enumerate() {
        let end = !closed && (i == 0 || i == n - 1);
        if (end && cap == Cap::Round) || (!end && i > 0 && i < n - 1) || (closed && i == 0) || (!any && cap == Cap::Round) {
            out.push(disc(*p, r));
        }
    }
}

/// Fills `polys` into `cover` (one value per pixel, 0 to 1) by the rule.
fn fill(polys: &[Vec<P>], rule: FillRule, w: usize, h: usize, cover: &mut [f32]) {
    let mut edges: Vec<(P, P, i32)> = Vec::new();
    for poly in polys {
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            if a.1 != b.1 {
                edges.push(if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) });
            }
        }
    }
    if edges.is_empty() {
        return;
    }
    let ymin = edges.iter().map(|e| e.0 .1).fold(f64::MAX, f64::min).floor().max(0.0) as usize;
    let ymax = (edges.iter().map(|e| e.1 .1).fold(f64::MIN, f64::max).ceil().max(0.0) as usize).min(h);
    let mut xs: Vec<(f64, i32)> = Vec::new();
    for py in ymin..ymax {
        for sy in 0..SUB {
            let y = py as f64 + (sy as f64 + 0.5) / SUB as f64;
            xs.clear();
            for (a, b, dir) in &edges {
                if y >= a.1 && y < b.1 {
                    xs.push((a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1), *dir));
                }
            }
            xs.sort_by(|p, q| p.0.total_cmp(&q.0));
            let mut wind = 0;
            for k in 0..xs.len() {
                wind += xs[k].1;
                let inside = match rule {
                    FillRule::NonZero => wind != 0,
                    FillRule::EvenOdd => wind % 2 != 0,
                };
                if inside && k + 1 < xs.len() {
                    let (x0, x1) = (xs[k].0.max(0.0), xs[k + 1].0.min(w as f64));
                    if x1 <= x0 {
                        continue;
                    }
                    let row = &mut cover[py * w..py * w + w];
                    let (i0, i1) = (x0.floor() as usize, (x1.ceil() as usize).min(w));
                    for (i, c) in row.iter_mut().enumerate().take(i1).skip(i0) {
                        let lo = x0.max(i as f64);
                        let hi = x1.min(i as f64 + 1.0);
                        if hi > lo {
                            *c += ((hi - lo) / SUB as f64) as f32;
                        }
                    }
                }
            }
        }
    }
}

/// Draws `icon` into a `width` × `height` picture, `color` for `currentColor`.
pub fn draw(icon: &Icon, width: usize, height: usize, color: (u8, u8, u8)) -> Image {
    // viewBox to pixels (preserveAspectRatio xMidYMid meet, SVG's default)
    let [vx, vy, vw, vh] = icon.view;
    let s = (width as f64 / vw).min(height as f64 / vh);
    let (ox, oy) = ((width as f64 - vw * s) / 2.0, (height as f64 - vh * s) / 2.0);
    let view: Matrix = [s, 0.0, 0.0, s, ox - vx * s, oy - vy * s];
    let mut acc = vec![[0f32; 4]; width * height]; // premultiplied
    for shape in &icon.shapes {
        let m = crate::then(&shape.style.transform, &view);
        let scale = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
        let lines: Vec<(Vec<P>, bool)> = shape.subs.iter().map(|sb| (flatten(sb, &m), sb.closed)).collect();
        let mut layers: Vec<(Paint, Vec<Vec<P>>, FillRule)> = Vec::new();
        if shape.style.fill != Paint::None {
            let polys: Vec<Vec<P>> = lines.iter().filter(|(p, _)| p.len() > 2).map(|(p, _)| p.clone()).collect();
            layers.push((shape.style.fill, polys, shape.style.rule));
        }
        if shape.style.stroke != Paint::None {
            let mut polys = Vec::new();
            for (p, closed) in &lines {
                stroke_outlines(p, *closed, shape.style.width * scale, shape.style.cap, &mut polys);
            }
            layers.push((shape.style.stroke, polys, FillRule::NonZero));
        }
        for (paint, polys, rule) in layers {
            let (r, g, b) = match paint {
                Paint::Rgb(r, g, b) => (r, g, b),
                _ => color,
            };
            let mut cover = vec![0f32; width * height];
            fill(&polys, rule, width, height, &mut cover);
            let src = [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0];
            for (px, c) in acc.iter_mut().zip(&cover) {
                let a = c.min(1.0) * shape.style.opacity as f32;
                if a <= 0.0 {
                    continue;
                }
                for k in 0..3 {
                    px[k] = src[k] * a + px[k] * (1.0 - a);
                }
                px[3] = a + px[3] * (1.0 - a);
            }
        }
    }
    let mut rgba = Vec::with_capacity(width * height * 4);
    for px in acc {
        let a = px[3];
        let un = |v: f32| if a > 0.0 { (v / a * 255.0).round().clamp(0.0, 255.0) as u8 } else { 0 };
        rgba.extend_from_slice(&[un(px[0]), un(px[1]), un(px[2]), (a * 255.0).round().clamp(0.0, 255.0) as u8]);
    }
    Image { width, height, rgba }
}
