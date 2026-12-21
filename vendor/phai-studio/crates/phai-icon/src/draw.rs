//! Drawing an icon to pixels: curves flattened to lines, strokes turned into the outlines they
//! cover (a band for each line, a disc at each corner and round end: round joins and caps are
//! exactly that union), then every outline filled by scanlines with the non-zero or even-odd rule,
//! exact across each row and 16 samples down each pixel, and laid over what is drawn already.
//! A logo's blurred shapes (a soft shadow) are drawn together in a layer of their own, blurred,
//! then laid over the picture.

use crate::path::{Seg, Sub, P};
use crate::{Cap, FillRule, Icon, Matrix, Paint};

/// An RGBA picture, 8 bits a channel, not premultiplied, rows top to bottom: phai-image's, so a
/// picture read, drawn or written is one type everywhere in Phai.
pub use phai_image::Image;

const SUB: usize = 16;

fn apply(m: &Matrix, p: P) -> P {
    (m[0] * p.0 + m[2] * p.1 + m[4], m[1] * p.0 + m[3] * p.1 + m[5])
}

/// Points along a subpath in pixels (`m`: its units to pixels), curves split until each piece is
/// within a tenth of a pixel. Shared: phai-surface's `Painter::fill_path` draws with it.
pub fn flatten(sub: &Sub, m: &Matrix) -> Vec<P> {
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

/// The outlines a stroke of `width` covers along `pts` (round joins; `cap` at the ends), each
/// turning the same way, for [`cover`] with the non-zero rule.
pub fn stroke_outlines(pts: &[P], closed: bool, width: f64, cap: Cap, out: &mut Vec<Vec<P>>) {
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

/// How much of each pixel of a window `w` x `h` whose top-left is pixel (`x0`, `y0`) the outlines
/// `polys` (in pixels) cover by `rule`, 0 to 1 each, row after row: what is outside the window is
/// not looked at. Points that are not numbers (NaN, infinite) are left out. Shared: phai-surface's
/// `Painter::fill_path` and `stroke_path` draw with it, into a picture or a canvas's clip.
pub fn cover(polys: &[Vec<P>], rule: FillRule, x0: i32, y0: i32, w: usize, h: usize) -> Vec<f32> {
    let mut c = vec![0f32; w * h];
    fill_at(polys, rule, (x0 as f64, y0 as f64), w, h, &mut c);
    c
}

/// Fills `polys` into `cover` (one value per pixel, 0 to 1) by the rule.
fn fill(polys: &[Vec<P>], rule: FillRule, w: usize, h: usize, cover: &mut [f32]) {
    fill_at(polys, rule, (0.0, 0.0), w, h, cover);
}

/// [`fill`] of a window whose top-left is `at`: exact across each row, 16 samples down each pixel.
/// The edges are sorted by their tops and only those crossing a row are looked at (an active list),
/// so a line of thousands of points costs its length, not its points times its rows.
fn fill_at(polys: &[Vec<P>], rule: FillRule, at: P, w: usize, h: usize, cover: &mut [f32]) {
    let mut edges: Vec<(P, P, i32)> = Vec::new();
    for poly in polys {
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            if !(a.0.is_finite() && a.1.is_finite() && b.0.is_finite() && b.1.is_finite()) {
                continue;
            }
            let (a, b) = ((a.0 - at.0, a.1 - at.1), (b.0 - at.0, b.1 - at.1));
            if a.1 != b.1 {
                edges.push(if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) });
            }
        }
    }
    if edges.is_empty() || w == 0 || h == 0 {
        return;
    }
    edges.sort_by(|p, q| p.0 .1.total_cmp(&q.0 .1));
    let ymin = edges.iter().map(|e| e.0 .1).fold(f64::MAX, f64::min).floor().clamp(0.0, h as f64) as usize;
    let ymax = edges.iter().map(|e| e.1 .1).fold(f64::MIN, f64::max).ceil().clamp(0.0, h as f64) as usize;
    let mut xs: Vec<(f64, i32)> = Vec::new();
    let mut active: Vec<usize> = Vec::new();
    let mut next = 0;
    // the whole pixels a sub-row covers, counted at their two ends and summed once a row: a wide
    // shape costs its rows' widths and its edges, not its width sixteen times a row
    let mut whole = vec![0i32; w + 1];
    for py in ymin..ymax {
        for sy in 0..SUB {
            let y = py as f64 + (sy as f64 + 0.5) / SUB as f64;
            while next < edges.len() && edges[next].0 .1 <= y {
                active.push(next);
                next += 1;
            }
            active.retain(|&i| edges[i].1 .1 > y);
            xs.clear();
            for &i in &active {
                let (a, b, dir) = edges[i];
                xs.push((a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1), dir));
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
                    let (f0, f1) = (x0.ceil() as usize, (x1.floor() as usize).min(w));
                    if f1 > f0 {
                        // a part of the pixel before the whole ones, the whole ones, a part after
                        if (f0 as f64) > x0 {
                            row[f0 - 1] += ((f0 as f64 - x0) / SUB as f64) as f32;
                        }
                        whole[f0] += 1;
                        whole[f1] -= 1;
                        if f1 < w && x1 > f1 as f64 {
                            row[f1] += ((x1 - f1 as f64) / SUB as f64) as f32;
                        }
                    } else {
                        // within one pixel, or parts of two side by side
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
        // the row's whole pixels: how many sub-rows covered each
        let row = &mut cover[py * w..py * w + w];
        let mut n = 0;
        for (c, d) in row.iter_mut().zip(whole.iter_mut()) {
            n += *d;
            *d = 0;
            if n != 0 {
                *c += n as f32 / SUB as f32;
            }
        }
        whole[w] = 0;
    }
}

/// [`fill_at`] as it was, each sub-row walking every pixel it covers: the reference its tests
/// check the counted one against.
#[cfg(test)]
pub(crate) fn fill_at_by_pixel(polys: &[Vec<P>], rule: FillRule, at: P, w: usize, h: usize, cover: &mut [f32]) {
    for py in 0..h {
        for sy in 0..SUB {
            let y = py as f64 + (sy as f64 + 0.5) / SUB as f64 + at.1;
            let mut xs: Vec<(f64, i32)> = Vec::new();
            for poly in polys {
                for i in 0..poly.len() {
                    let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                    if !(a.0.is_finite() && a.1.is_finite() && b.0.is_finite() && b.1.is_finite()) || a.1 == b.1 {
                        continue;
                    }
                    let (a, b, dir) = if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) };
                    if a.1 <= y && b.1 > y {
                        xs.push((a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1) - at.0, dir));
                    }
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
                    for i in (x0.floor().max(0.0) as usize)..((x1.ceil().max(0.0) as usize).min(w)) {
                        let (lo, hi) = (x0.max(i as f64), x1.min(i as f64 + 1.0));
                        if hi > lo {
                            cover[py * w + i] += ((hi - lo) / SUB as f64) as f32;
                        }
                    }
                }
            }
        }
    }
}

/// `m` undone (None when it flattens everything).
fn invert(m: &Matrix) -> Option<Matrix> {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 {
        return None;
    }
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    Some([a, b, c, d, -(a * m[4] + c * m[5]), -(b * m[4] + d * m[5])])
}

/// The box around a shape's outline in its own units (before its transform).
fn bounds(subs: &[Sub]) -> Option<(P, P)> {
    let mut lo = (f64::MAX, f64::MAX);
    let mut hi = (f64::MIN, f64::MIN);
    for sb in subs {
        for p in flatten(sb, &crate::IDENTITY) {
            lo = (lo.0.min(p.0), lo.1.min(p.1));
            hi = (hi.0.max(p.0), hi.1.max(p.1));
        }
    }
    (lo.0 <= hi.0).then_some((lo, hi))
}

/// Where each pixel falls along a gradient (0 at its start, 1 at its end), for a shape drawn
/// with `m` (its units to pixels): None when SVG draws nothing (a box of no width or height with
/// objectBoundingBox, or a gradient of no length).
fn gradient_place(g: &crate::Gradient, subs: &[Sub], m: &Matrix) -> Option<impl Fn(f64, f64) -> f64> {
    // gradient space to the shape's units: its bounding box, or as it is
    let to_user: Matrix = if g.user_space {
        crate::IDENTITY
    } else {
        let (lo, hi) = bounds(subs)?;
        let (w, h) = (hi.0 - lo.0, hi.1 - lo.1);
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        [w, 0.0, 0.0, h, lo.0, lo.1]
    };
    let back = invert(&crate::then(&to_user, m))?;
    let (d0, d1) = (g.to.0 - g.from.0, g.to.1 - g.from.1);
    let len2 = d0 * d0 + d1 * d1;
    if len2 <= 0.0 {
        return None;
    }
    let from = g.from;
    Some(move |x: f64, y: f64| {
        let q = apply(&back, (x, y));
        ((q.0 - from.0) * d0 + (q.1 - from.1) * d1) / len2
    })
}

/// Draws `icon` into a `width` × `height` picture, `color` for `currentColor`.
pub fn draw(icon: &Icon, width: usize, height: usize, color: (u8, u8, u8)) -> Image {
    // viewBox to pixels (preserveAspectRatio xMidYMid meet, SVG's default)
    let [vx, vy, vw, vh] = icon.view;
    let s = (width as f64 / vw).min(height as f64 / vh);
    let (ox, oy) = ((width as f64 - vw * s) / 2.0, (height as f64 - vh * s) / 2.0);
    let view: Matrix = [s, 0.0, 0.0, s, ox - vx * s, oy - vy * s];
    let mut acc = vec![[0f32; 4]; width * height]; // premultiplied
    let mut i = 0;
    while i < icon.shapes.len() {
        let layer = icon.shapes[i].style.layer;
        if layer == 0 {
            paint_shape(icon, &icon.shapes[i], &view, width, height, color, &mut acc);
            i += 1;
            continue;
        }
        // the shapes of one layer, drawn apart, blurred, then laid over what is there
        let mut own = vec![[0f32; 4]; width * height];
        while i < icon.shapes.len() && icon.shapes[i].style.layer == layer {
            paint_shape(icon, &icon.shapes[i], &view, width, height, color, &mut own);
            i += 1;
        }
        let sigma = icon.blurs.get(layer as usize - 1).copied().unwrap_or(0.0) * s;
        blur(&mut own, width, height, sigma);
        for (px, o) in acc.iter_mut().zip(&own) {
            let a = o[3].min(1.0);
            for k in 0..3 {
                px[k] = o[k] + px[k] * (1.0 - a);
            }
            px[3] = a + px[3] * (1.0 - a);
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

/// Draws one shape over `acc` (premultiplied R G B A, a value per pixel).
fn paint_shape(icon: &Icon, shape: &crate::Shape, view: &Matrix, width: usize, height: usize, color: (u8, u8, u8), acc: &mut [[f32; 4]]) {
    let m = crate::then(&shape.style.transform, view);
    let scale = (m[0] * m[3] - m[1] * m[2]).abs().sqrt();
    let lines: Vec<(Vec<P>, bool)> = shape.subs.iter().map(|sb| (flatten(sb, &m), sb.closed)).collect();
    let mut layers: Vec<(Paint, Vec<Vec<P>>, FillRule, f64)> = Vec::new();
    if shape.style.fill != Paint::None {
        let polys: Vec<Vec<P>> = lines.iter().filter(|(p, _)| p.len() > 2).map(|(p, _)| p.clone()).collect();
        layers.push((shape.style.fill, polys, shape.style.rule, shape.style.fill_opacity));
    }
    if shape.style.stroke != Paint::None {
        let mut polys = Vec::new();
        for (p, closed) in &lines {
            stroke_outlines(p, *closed, shape.style.width * scale, shape.style.cap, &mut polys);
        }
        layers.push((shape.style.stroke, polys, FillRule::NonZero, shape.style.stroke_opacity));
    }
    for (paint, polys, rule, own_opacity) in layers {
        // the colour of each pixel: one, or along a gradient
        let solid = |(r, g, b): (u8, u8, u8)| [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0];
        let gradient = match paint {
            Paint::Gradient(i) => match icon.gradients.get(i as usize) {
                Some(g) => match gradient_place(g, &shape.subs, &m) {
                    Some(place) => Some((g, place)),
                    None => continue,
                },
                None => continue,
            },
            _ => None,
        };
        let one = match paint {
            Paint::Rgb(r, g, b) => solid((r, g, b)),
            _ => solid(color),
        };
        let mut cover = vec![0f32; width * height];
        fill(&polys, rule, width, height, &mut cover);
        let opacity = (shape.style.opacity * own_opacity) as f32;
        for (i, (px, c)) in acc.iter_mut().zip(&cover).enumerate() {
            let cov = c.min(1.0) * opacity;
            if cov <= 0.0 {
                continue;
            }
            let src = match &gradient {
                Some((g, place)) => g.at(place((i % width) as f64 + 0.5, (i / width) as f64 + 0.5)),
                None => one,
            };
            let a = cov * src[3];
            for k in 0..3 {
                px[k] = src[k] * a + px[k] * (1.0 - a);
            }
            px[3] = a + px[3] * (1.0 - a);
        }
    }
}

/// A Gaussian blur of standard deviation `sigma` pixels over premultiplied R G B A, as SVG's
/// feGaussianBlur allows it to be done: three box blurs each way, each box
/// d = floor(sigma * 3 * sqrt(2 pi) / 4 + 0.5) wide (odd: centred; even: two boxes leaning each
/// way, then one d + 1 wide). Each pass is a running sum: its cost is the picture's size, whatever
/// the blur. What spreads past the edge is lost, as past a filter's region.
pub fn blur(px: &mut [[f32; 4]], width: usize, height: usize, sigma: f64) {
    if sigma <= 0.0 || width == 0 || height == 0 {
        return;
    }
    let d = (sigma * 3.0 * (2.0 * std::f64::consts::PI).sqrt() / 4.0 + 0.5).floor() as usize;
    if d <= 1 {
        return;
    }
    // (box width, its first sample's offset from the pixel)
    let boxes: [(usize, isize); 3] = if d % 2 == 1 {
        let h = (d / 2) as isize;
        [(d, -h), (d, -h), (d, -h)]
    } else {
        let h = (d / 2) as isize;
        [(d, -h), (d, -h + 1), (d + 1, -h)]
    };
    let mut line: Vec<[f32; 4]> = Vec::new();
    for &(w, off) in &boxes {
        // across each row
        for y in 0..height {
            line.clear();
            line.extend_from_slice(&px[y * width..y * width + width]);
            box_line(&line, w, off, |x, v| px[y * width + x] = v);
        }
        // down each column
        for x in 0..width {
            line.clear();
            line.extend((0..height).map(|y| px[y * width + x]));
            box_line(&line, w, off, |y, v| px[y * width + x] = v);
        }
    }
}

/// One box blur along `src`: each place the mean of the `w` samples from `off` past it, the
/// samples past either end taken as clear.
fn box_line(src: &[[f32; 4]], w: usize, off: isize, mut put: impl FnMut(usize, [f32; 4])) {
    let n = src.len() as isize;
    let at = |i: isize| if i >= 0 && i < n { src[i as usize] } else { [0.0; 4] };
    let mut sum = [0f32; 4];
    for j in 0..w as isize {
        let v = at(off + j);
        for k in 0..4 {
            sum[k] += v[k];
        }
    }
    for i in 0..n {
        put(i as usize, sum.map(|v| v / w as f32));
        let (out, inn) = (at(i + off), at(i + off + w as isize));
        for k in 0..4 {
            sum[k] += inn[k] - out[k];
        }
    }
}
