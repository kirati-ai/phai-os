//! Lines, shapes and paths drawn on a [`Painter`]: straight and Bézier, filled or stroked with a
//! width, their edges anti-aliased, clipped as the rest of the painter's drawing is. A chart's lines
//! and slices (phai-chart through [`crate::chart`]), a shape's outline, a pen's mark.
//!
//! One rasteriser for all of Phai: phai-icon's (curves flattened within a tenth of a pixel, a
//! stroke turned into the outlines it covers - a band for each piece, a disc at each join - and
//! those filled by scanlines, exact across each row and 16 samples down each pixel). A painter that
//! can lay coverage on its own pixels does so ([`crate::pixels::Pixels::fill_path`], phai-display's
//! canvas); any other is given pictures ([`Painter::image`]) of the covered pixels, a band of rows
//! at a time, so a long line costs its length and never a picture as large as the screen.
//!
//! What it bears (asked by Phai Office's charts, 2026-12-09): points that are not numbers are left
//! out; a path far outside the screen draws only what is inside the window it may reach
//! ([`LIMIT`]); thousands of points cost their length (phai-icon's active edge list); a stroke of
//! no width, an empty path and a colour of nothing draw nothing; a painter at 150 % gets the path at
//! its own pixels (`Scaled` passes it on scaled, not a picture stretched).

use crate::brush::Brush;
use crate::stroke::Pen;
use crate::{Painter, Rect};
use phai_icon::path::{Seg, Sub};
use phai_icon::{Cap, FillRule};

/// How far from the form's top-left a path is drawn, in device pixels either way: beyond it
/// nothing (a line to a million pixels away is drawn to there, not rasterised all the way).
pub const LIMIT: i32 = 1 << 14;

/// Rows rasterised at once by a painter given pictures.
const BAND: i32 = 64;

/// A path: subpaths of straight lines and cubic Béziers, each open or closed, in the form's units.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Path {
    subs: Vec<Sub>,
}

impl Path {
    pub fn new() -> Path {
        Path::default()
    }

    /// A new subpath from (x, y).
    pub fn move_to(&mut self, x: f32, y: f32) -> &mut Path {
        self.subs.push(Sub { start: (x as f64, y as f64), segs: Vec::new(), closed: false });
        self
    }

    fn last(&mut self) -> &mut Sub {
        if self.subs.last().is_none_or(|s| s.closed) {
            let start = self.subs.last().map(|s| s.start).unwrap_or((0.0, 0.0));
            self.subs.push(Sub { start, segs: Vec::new(), closed: false });
        }
        self.subs.last_mut().expect("a subpath")
    }

    fn here(&self) -> (f64, f64) {
        match self.subs.last() {
            Some(s) if !s.closed => match s.segs.last() {
                Some(Seg::Line(p)) | Some(Seg::Cubic(_, _, p)) => *p,
                None => s.start,
            },
            Some(s) => s.start,
            None => (0.0, 0.0),
        }
    }

    /// A straight line to (x, y) (from the subpath's start when none was begun).
    pub fn line_to(&mut self, x: f32, y: f32) -> &mut Path {
        self.last().segs.push(Seg::Line((x as f64, y as f64)));
        self
    }

    /// A quadratic Bézier through the control point (cx, cy) to (x, y), raised to a cubic.
    pub fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) -> &mut Path {
        let p0 = self.here();
        let (c, p) = ((cx as f64, cy as f64), (x as f64, y as f64));
        let c1 = (p0.0 + 2.0 / 3.0 * (c.0 - p0.0), p0.1 + 2.0 / 3.0 * (c.1 - p0.1));
        let c2 = (p.0 + 2.0 / 3.0 * (c.0 - p.0), p.1 + 2.0 / 3.0 * (c.1 - p.1));
        self.last().segs.push(Seg::Cubic(c1, c2, p));
        self
    }

    /// A cubic Bézier by the control points (c1x, c1y) and (c2x, c2y) to (x, y).
    pub fn cubic_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) -> &mut Path {
        self.last().segs.push(Seg::Cubic((c1x as f64, c1y as f64), (c2x as f64, c2y as f64), (x as f64, y as f64)));
        self
    }

    /// An arc of the circle round (cx, cy) of radius `r`, from `start` degrees (0 at the right,
    /// turning as a clock does, y down) for `sweep` (negative: the other way), joined to where the
    /// path is by a line (a new subpath when there is none); at most a whole turn. Cubics of a
    /// quarter turn at most (each within 0.03 % of the radius).
    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, start: f32, sweep: f32) -> &mut Path {
        let sweep = sweep.clamp(-360.0, 360.0) as f64;
        let (cx, cy, r) = (cx as f64, cy as f64, r as f64);
        let a0 = (start as f64).to_radians();
        let at = |a: f64| (cx + r * a.cos(), cy + r * a.sin());
        let p0 = at(a0);
        if self.subs.last().is_none_or(|s| s.closed) {
            self.subs.push(Sub { start: p0, segs: Vec::new(), closed: false });
        } else {
            self.last().segs.push(Seg::Line(p0));
        }
        let n = ((sweep.abs() / 90.0).ceil() as usize).max(1);
        let step = sweep.to_radians() / n as f64;
        let k = 4.0 / 3.0 * (step / 4.0).tan();
        for i in 0..n {
            let (b0, b1) = (a0 + step * i as f64, a0 + step * (i + 1) as f64);
            let (p, q) = (at(b0), at(b1));
            let c1 = (p.0 - k * r * b0.sin(), p.1 + k * r * b0.cos());
            let c2 = (q.0 + k * r * b1.sin(), q.1 - k * r * b1.cos());
            self.last().segs.push(Seg::Cubic(c1, c2, q));
        }
        self
    }

    /// The subpath closed back to its start.
    pub fn close(&mut self) -> &mut Path {
        if let Some(s) = self.subs.last_mut() {
            s.closed = true;
        }
        self
    }

    /// A line through `pts`.
    pub fn polyline(pts: &[(f32, f32)]) -> Path {
        let mut p = Path::new();
        if let Some((&(x, y), rest)) = pts.split_first() {
            p.move_to(x, y);
            for &(x, y) in rest {
                p.line_to(x, y);
            }
        }
        p
    }

    /// A shape closed by `pts`.
    pub fn polygon(pts: &[(f32, f32)]) -> Path {
        let mut p = Path::polyline(pts);
        p.close();
        p
    }

    /// A circle round (cx, cy).
    pub fn circle(cx: f32, cy: f32, r: f32) -> Path {
        let mut p = Path::new();
        p.arc(cx, cy, r, 0.0, 360.0).close();
        p
    }

    /// Nothing to draw.
    pub fn is_empty(&self) -> bool {
        self.subs.iter().all(|s| s.segs.is_empty())
    }

    /// The same path `k` times larger (from the origin): a form's units to a screen's pixels.
    pub fn scaled(&self, k: f32) -> Path {
        let k = k as f64;
        let m = |p: (f64, f64)| (p.0 * k, p.1 * k);
        let subs = self.subs.iter().map(|s| Sub {
            start: m(s.start),
            segs: s.segs.iter().map(|g| match *g {
                Seg::Line(p) => Seg::Line(m(p)),
                Seg::Cubic(a, b, p) => Seg::Cubic(m(a), m(b), m(p)),
            }).collect(),
            closed: s.closed,
        }).collect();
        Path { subs }
    }

    /// The same path moved by (dx, dy).
    pub fn moved(&self, dx: f32, dy: f32) -> Path {
        let (dx, dy) = (dx as f64, dy as f64);
        let m = |p: (f64, f64)| (p.0 + dx, p.1 + dy);
        let subs = self.subs.iter().map(|s| Sub {
            start: m(s.start),
            segs: s.segs.iter().map(|g| match *g {
                Seg::Line(p) => Seg::Line(m(p)),
                Seg::Cubic(a, b, p) => Seg::Cubic(m(a), m(b), m(p)),
            }).collect(),
            closed: s.closed,
        }).collect();
        Path { subs }
    }

    /// Its subpaths (phai-icon's), for a painter that draws them itself.
    pub fn subs(&self) -> &[Sub] {
        &self.subs
    }
}

/// How a path is drawn: its inside filled (non-zero), or a line along it `width` wide with round
/// joins and butt ends (round ends when `round`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ink {
    Fill,
    Stroke { width: f32, round: bool },
}

/// The outlines `path` covers drawn as `ink`, in pixels `k` to a unit: what [`cover`] fills.
pub fn outlines(path: &Path, ink: Ink, k: f32) -> Vec<Vec<(f64, f64)>> {
    let m = [k as f64, 0.0, 0.0, k as f64, 0.0, 0.0];
    let mut out = Vec::new();
    for s in &path.subs {
        if s.segs.is_empty() {
            continue;
        }
        let pts: Vec<(f64, f64)> = phai_icon::draw::flatten(s, &m).into_iter().filter(|p| p.0.is_finite() && p.1.is_finite()).collect();
        match ink {
            Ink::Fill => {
                if pts.len() > 2 {
                    out.push(pts);
                }
            }
            Ink::Stroke { width, round } => {
                let w = (width * k) as f64;
                if w.is_finite() && w > 0.0 {
                    // a pixel's 16th at least, so a hairline still shows faintly
                    phai_icon::draw::stroke_outlines(&pts, s.closed, w, if round { Cap::Round } else { Cap::Butt }, &mut out);
                }
            }
        }
    }
    out
}

/// What of a path is covered: as [`Ink`] says, or a line drawn by a [`Pen`] (caps, joins, dashes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cover<'a> {
    Ink(Ink),
    Pen(&'a Pen),
}

/// The outlines `path` covers drawn as `how`, in pixels `k` to a unit, and the share of the colour
/// to lay (below 1 only for dashes too fine to draw one by one: [`crate::stroke`]).
pub fn covered(path: &Path, how: Cover, k: f32) -> (Vec<Vec<(f64, f64)>>, f32) {
    match how {
        Cover::Ink(ink) => (outlines(path, ink, k), 1.0),
        Cover::Pen(pen) => crate::stroke::outlines(path, pen, k),
    }
}

/// The device pixels the outlines reach, inside the window [`LIMIT`] allows: (x0, y0, x1, y1).
pub fn reach(polys: &[Vec<(f64, f64)>]) -> Option<(i32, i32, i32, i32)> {
    let (mut lo, mut hi) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for p in polys.iter().flatten() {
        lo = (lo.0.min(p.0), lo.1.min(p.1));
        hi = (hi.0.max(p.0), hi.1.max(p.1));
    }
    if lo.0 > hi.0 {
        return None;
    }
    let l = LIMIT as f64;
    let (x0, y0) = (lo.0.floor().max(-l) as i32, lo.1.floor().max(-l) as i32);
    let (x1, y1) = (hi.0.ceil().min(l) as i32, hi.1.ceil().min(l) as i32);
    (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
}

/// How much of each pixel of the window (x, y, w, h) (device pixels) the outlines cover, 0 to 1.
pub fn cover(polys: &[Vec<(f64, f64)>], x: i32, y: i32, w: usize, h: usize) -> Vec<f32> {
    phai_icon::draw::cover(polys, FillRule::NonZero, x, y, w, h)
}

/// The colour `color` (premultiplied 0xAARRGGBB, as [`Painter::fill`] takes it) as R G B A not
/// premultiplied.
pub fn straight(color: u32) -> [u8; 4] {
    let a = color >> 24;
    if a == 0 {
        return [0; 4];
    }
    let un = |s: u32| ((((color >> s) & 0xff) * 255 + a / 2) / a).min(255) as u8;
    [un(16), un(8), un(0), a as u8]
}

/// `path` drawn as `ink` by pictures given to `p` ([`Painter::image`]): what a painter that cannot
/// lay coverage itself does. At the painter's scale (sharp at 150 %), a band of rows at a time,
/// each picture only as wide as what is covered in it.
pub fn by_pictures<P: Painter + ?Sized>(p: &mut P, path: &Path, ink: Ink, color: u32) {
    paint_by_pictures(p, path, Cover::Ink(ink), &Brush::Solid(color));
}

/// `path` covered as `how` and painted with `brush` (a colour, a gradient, a pattern) by pictures
/// given to `p`, as [`by_pictures`] does: each pixel its brush's colour at its middle.
pub fn paint_by_pictures<P: Painter + ?Sized>(p: &mut P, path: &Path, how: Cover, brush: &Brush) {
    if path.is_empty() || brush.solid() == Some(0) || matches!(brush, Brush::Solid(c) if c >> 24 == 0) {
        return;
    }
    let k = p.scale().max(0.01);
    let shader = brush.shader(k);
    let (polys, share) = covered(path, how, k);
    let Some((x0, y0, x1, y1)) = reach(&polys) else { return };
    let w = (x1 - x0) as usize;
    // one picture at a scale that is not whole (its edges would not meet a band's), else bands
    let band = if (k - 1.0).abs() < 1e-6 { BAND } else { y1 - y0 };
    let mut y = y0;
    while y < y1 {
        let h = band.min(y1 - y);
        let c = cover(&polys, x0, y, w, h as usize);
        // the columns covered in this band
        let (mut c0, mut c1) = (w, 0);
        for row in c.chunks_exact(w) {
            if let Some(i) = row.iter().position(|v| *v > 0.002) {
                c0 = c0.min(i);
                c1 = c1.max(row.iter().rposition(|v| *v > 0.002).unwrap_or(i) + 1);
            }
        }
        if c1 > c0 {
            let cw = c1 - c0;
            let mut rgba = Vec::with_capacity(cw * h as usize * 4);
            for (j, row) in c.chunks_exact(w).enumerate() {
                for (i, v) in row[c0..c1].iter().enumerate() {
                    let cov = v.min(1.0) * share;
                    let px = if cov > 0.002 {
                        let colour = shader.solid().unwrap_or_else(|| shader.at((x0 + (c0 + i) as i32) as f64 + 0.5, (y + j as i32) as f64 + 0.5));
                        straight(times(colour, cov))
                    } else {
                        [0; 4]
                    };
                    rgba.extend_from_slice(&px);
                }
            }
            let dest = if band == BAND {
                Rect::new(x0 + c0 as i32, y, cw as i32, h)
            } else {
                // in the form's units: the painter makes it its own size again
                let (dx, dy) = (((x0 + c0 as i32) as f32 / k).round() as i32, (y as f32 / k).round() as i32);
                Rect::new(dx, dy, (cw as f32 / k).round().max(1.0) as i32, (h as f32 / k).round().max(1.0) as i32)
            };
            p.image(&rgba, cw, h as usize, dest);
        }
        y += h;
    }
}

/// A premultiplied colour `k` of the way to nothing (coverage).
pub fn times(c: u32, k: f32) -> u32 {
    if k >= 1.0 {
        return c;
    }
    let m = |s: u32| ((((c >> s) & 0xff) as f32 * k.max(0.0)).round() as u32) << s;
    m(24) | m(16) | m(8) | m(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{rgba, Rgb};

    /// A painter that has only pictures: what the trait's own drawing of paths gives.
    struct Pics {
        px: crate::Pixels,
        pictures: usize,
        widest: usize,
    }

    impl Painter for Pics {
        fn fill(&mut self, r: Rect, color: u32) {
            self.px.fill(r, color);
        }
        fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
        fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
        fn text(&mut self, _: &str, _: f32, _: i32, _: i32, _: Rgb, _: bool) -> f32 {
            0.0
        }
        fn width(&mut self, _: &str, _: f32, _: bool) -> f32 {
            0.0
        }
        fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
        fn image(&mut self, rgba: &[u8], w: usize, h: usize, dest: Rect) {
            self.pictures += 1;
            self.widest = self.widest.max(w * h);
            self.px.image(rgba, w, h, dest);
        }
        fn clip(&mut self, r: Option<Rect>) {
            self.px.set_clip(r);
        }
    }

    fn pics(w: i32, h: i32) -> Pics {
        Pics { px: crate::Pixels::new(w, h, 1.0), pictures: 0, widest: 0 }
    }

    fn alpha(p: &crate::Pixels, x: i32, y: i32) -> u32 {
        p.at(x, y) >> 24
    }

    #[test]
    fn a_square_filled_is_its_pixels_and_its_edges_are_soft() {
        for by_canvas in [false, true] {
            let mut p = pics(40, 40);
            let sq = Path::polygon(&[(10.0, 10.0), (30.0, 10.0), (30.0, 30.0), (10.0, 30.0)]);
            if by_canvas {
                p.px.fill_path(&sq, Ink::Fill, rgba(255, 0, 0, 255));
            } else {
                p.fill_path(&sq, rgba(255, 0, 0, 255));
            }
            assert_eq!(p.px.at(20, 20), rgba(255, 0, 0, 255), "{by_canvas}");
            assert_eq!(p.px.at(9, 20), 0);
            assert_eq!(p.px.at(30, 20), 0);
            // half a pixel in: half covered
            let mut q = pics(40, 40);
            q.fill_path(&Path::polygon(&[(10.5, 10.0), (30.0, 10.0), (30.0, 30.0), (10.5, 30.0)]), rgba(0, 0, 0, 255));
            assert!((alpha(&q.px, 10, 20) as i32 - 128).abs() <= 2, "{}", alpha(&q.px, 10, 20));
        }
    }

    #[test]
    fn a_line_has_its_width_and_a_diagonal_is_smooth() {
        let mut p = pics(60, 60);
        p.line(5.0, 20.0, 55.0, 20.0, 4.0, rgba(0, 0, 255, 255));
        assert_eq!(alpha(&p.px, 30, 18), 255);
        assert_eq!(alpha(&p.px, 30, 21), 255);
        assert_eq!(alpha(&p.px, 30, 22), 0);
        assert_eq!(alpha(&p.px, 30, 17), 0);
        // butt ends: nothing before the start
        assert_eq!(alpha(&p.px, 3, 20), 0);
        let mut d = pics(60, 60);
        d.line(0.0, 0.0, 60.0, 60.0, 2.0, rgba(0, 0, 0, 255));
        let soft = (0..60).filter(|x| (1..255).contains(&alpha(&d.px, *x, 30))).count();
        assert!(soft >= 2, "anti-aliased: {soft}");
        assert_eq!(alpha(&d.px, 30, 30), 255);
        assert_eq!(alpha(&d.px, 10, 40), 0);
    }

    #[test]
    fn a_polyline_of_thousands_of_points_costs_its_length() {
        let pts: Vec<(f32, f32)> = (0..5000).map(|i| (i as f32 * 0.2, 100.0 + 80.0 * (i as f32 * 0.01).sin())).collect();
        let mut p = pics(1000, 200);
        let t = std::time::Instant::now();
        p.polyline(&pts, 2.0, rgba(0, 120, 0, 255));
        let took = t.elapsed();
        // bands of rows, each no wider than what is covered in it
        assert!(p.pictures >= 3, "{}", p.pictures);
        assert!(p.widest <= 1000 * 64, "{}", p.widest);
        assert_eq!(alpha(&p.px, 0, 100), 255);
        assert!(took.as_secs_f32() < 5.0, "{took:?}");
    }

    #[test]
    fn what_cannot_be_drawn_draws_nothing() {
        let mut p = pics(50, 50);
        p.fill_path(&Path::new(), rgba(0, 0, 0, 255));
        p.polyline(&[(1.0, 1.0)], 2.0, rgba(0, 0, 0, 255));
        p.line(0.0, 0.0, 40.0, 40.0, 0.0, rgba(0, 0, 0, 255));
        p.line(0.0, 0.0, 40.0, 40.0, 3.0, 0);
        p.polyline(&[(f32::NAN, 3.0), (f32::INFINITY, 4.0)], 2.0, rgba(0, 0, 0, 255));
        assert_eq!(p.pictures, 0);
        assert!(p.px.px.iter().all(|c| *c == 0));
        // a line to a million pixels away: drawn as far as the window it may reach
        p.line(0.0, 25.0, 1.0e6, 25.0, 2.0, rgba(0, 0, 0, 255));
        assert_eq!(alpha(&p.px, 49, 25), 255);
        assert!(p.widest <= (LIMIT as usize + 1) * 64, "{}", p.widest);
    }

    #[test]
    fn a_path_is_clipped_as_the_rest() {
        let mut p = pics(40, 40);
        p.clip(Some(Rect::new(0, 0, 20, 40)));
        p.fill_path(&Path::circle(20.0, 20.0, 15.0), rgba(0, 0, 0, 255));
        assert_eq!(alpha(&p.px, 15, 20), 255);
        assert_eq!(alpha(&p.px, 25, 20), 0);
        let mut c = pics(40, 40);
        c.px.set_clip(Some(Rect::new(0, 0, 20, 40)));
        c.px.fill_path(&Path::circle(20.0, 20.0, 15.0), Ink::Fill, rgba(0, 0, 0, 255));
        assert_eq!(alpha(&c.px, 15, 20), 255);
        assert_eq!(alpha(&c.px, 25, 20), 0);
    }

    #[test]
    fn curves_and_arcs_are_round() {
        // a circle's area by its pixels: pi r squared within a pixel's worth
        let mut p = pics(60, 60);
        p.fill_path(&Path::circle(30.0, 30.0, 20.0), rgba(0, 0, 0, 255));
        let area: f32 = p.px.px.iter().map(|c| (c >> 24) as f32 / 255.0).sum();
        let want = std::f32::consts::PI * 400.0;
        assert!((area - want).abs() < want * 0.005, "{area} {want}");
        // a quarter by a quadratic and by a cubic: both from (0, 0) to (40, 40)
        let mut q = Path::new();
        q.move_to(0.0, 0.0).quad_to(40.0, 0.0, 40.0, 40.0).line_to(0.0, 40.0).close();
        let mut c = Path::new();
        c.move_to(0.0, 0.0).cubic_to(26.667, 0.0, 40.0, 13.333, 40.0, 40.0).line_to(0.0, 40.0).close();
        let (mut a, mut b) = (pics(50, 50), pics(50, 50));
        a.fill_path(&q, rgba(0, 0, 0, 255));
        b.fill_path(&c, rgba(0, 0, 0, 255));
        let diff = a.px.px.iter().zip(&b.px.px).filter(|(x, y)| ((**x >> 24) as i32 - (**y >> 24) as i32).abs() > 3).count();
        assert!(diff < 5, "{diff}");
        // a pie slice: a quarter from 12 o'clock to 3
        let mut s = Path::new();
        s.move_to(30.0, 30.0).arc(30.0, 30.0, 20.0, -90.0, 90.0).close();
        let mut p = pics(60, 60);
        p.fill_path(&s, rgba(0, 0, 0, 255));
        assert_eq!(alpha(&p.px, 40, 20), 255);
        assert_eq!(alpha(&p.px, 20, 20), 0);
        assert_eq!(alpha(&p.px, 40, 40), 0);
    }

    #[test]
    fn scaled_it_is_drawn_at_the_screen_s_own_pixels() {
        let mut px = pics(80, 80);
        {
            let mut s = crate::Scaled { inner: &mut px, scale: 2.0 };
            s.line(5.0, 10.0, 35.0, 10.0, 1.0, rgba(0, 0, 0, 255));
        }
        // one unit wide at 200 %: two device pixels, sharp
        assert_eq!(alpha(&px.px, 30, 19), 255);
        assert_eq!(alpha(&px.px, 30, 20), 255);
        assert_eq!(alpha(&px.px, 30, 21), 0);
        assert_eq!(alpha(&px.px, 30, 18), 0);
        assert_eq!(alpha(&px.px, 71, 20), 0);
    }

    #[test]
    fn a_gradient_and_a_pattern_fill_a_path_on_any_painter() {
        use crate::brush::{Brush, Gradient, Pattern, Shade};
        let sq = Path::polygon(&[(0.0, 0.0), (100.0, 0.0), (100.0, 40.0), (0.0, 40.0)]);
        let red_blue = Brush::Gradient(Gradient { shade: Shade::Linear { from: (0.0, 0.0), to: (100.0, 0.0) }, stops: vec![(0.0, rgba(255, 0, 0, 255)), (1.0, rgba(0, 0, 255, 255))], tile: None });
        let close = |c: u32, r: u8, b: u8| ((c >> 16) & 255).abs_diff(r as u32) <= 3 && (c & 255).abs_diff(b as u32) <= 3 && c >> 24 == 255;
        // by pictures (any painter), on a canvas's own pixels, and through Scaled at 200 %
        let mut a = pics(100, 40);
        a.fill_path_with(&sq, &red_blue);
        let mut b = crate::Pixels::new(100, 40, 1.0);
        b.paint_path(&sq, Cover::Ink(Ink::Fill), &red_blue);
        let mut c = pics(200, 80);
        crate::Scaled { inner: &mut c, scale: 2.0 }.fill_path_with(&sq, &red_blue);
        for (px, k) in [(&a.px, 1), (&b, 1), (&c.px, 2)] {
            assert!(close(px.at(0, 20 * k), 255, 0), "{:08x}", px.at(0, 20 * k));
            assert!(close(px.at(100 * k - 1, 20 * k), 0, 255), "{:08x}", px.at(100 * k - 1, 20 * k));
            let mid = px.at(50 * k, 20 * k);
            assert!(close(mid, 126, 128) || close(mid, 128, 126), "{mid:08x}");
        }
        // one colour all over goes to fill_path as before
        let mut d = pics(100, 40);
        d.fill_path_with(&sq, &Brush::Solid(rgba(0, 255, 0, 255)));
        assert_eq!(d.px.at(50, 20), rgba(0, 255, 0, 255));
        // a pattern: a bit a pixel, the top row set
        let horz = Brush::Pattern(Pattern { bits: [0xFF, 0, 0, 0, 0, 0, 0, 0], fg: rgba(0, 0, 0, 255), bg: rgba(255, 255, 255, 255), origin: (0.0, 0.0), cell: 1.0 });
        let mut e = pics(100, 40);
        e.fill_path_with(&sq, &horz);
        assert_eq!((e.px.at(10, 8), e.px.at(10, 9), e.px.at(10, 16)), (rgba(0, 0, 0, 255), rgba(255, 255, 255, 255), rgba(0, 0, 0, 255)));
    }

    #[test]
    fn a_pen_draws_its_dashes_caps_and_joins_on_any_painter() {
        use crate::brush::Brush;
        use crate::stroke::{Cap, Join, Pen};
        let black = Brush::Solid(rgba(0, 0, 0, 255));
        let line = Path::polyline(&[(10.0, 20.0), (90.0, 20.0)]);
        let pen = Pen::new(4.0).with_dash(&[8.0, 4.0], 0.0);
        let mut a = pics(100, 40);
        a.stroke_path_with(&line, &pen, &black);
        let row: Vec<u32> = (0..100).map(|x| alpha(&a.px, x, 20)).collect();
        assert!(row[12] == 255 && row[17] == 255 && row[19] == 0 && row[21] == 0 && row[23] == 255, "{:?}", &row[8..30]);
        // a square cap reaches half the width past the end; a round one too, but not at its corner
        let mut sq = pics(100, 40);
        sq.stroke_path_with(&line, &Pen::new(10.0).with_cap(Cap::Square), &black);
        assert_eq!((alpha(&sq.px, 93, 16), alpha(&sq.px, 95, 20)), (255, 0));
        let mut rd = pics(100, 40);
        rd.stroke_path_with(&line, &Pen::new(10.0).with_cap(Cap::Round), &black);
        assert!(alpha(&rd.px, 93, 20) == 255 && alpha(&rd.px, 94, 16) < 60, "{}", alpha(&rd.px, 94, 16));
        // a mitered corner fills the corner a round join leaves
        let corner = Path::polyline(&[(20.0, 5.0), (20.0, 30.0), (80.0, 30.0)]);
        let mut m = pics(100, 40);
        m.stroke_path_with(&corner, &Pen::new(10.0).with_join(Join::Miter(4.0)), &black);
        let mut r = pics(100, 40);
        r.stroke_path_with(&corner, &Pen::new(10.0).with_join(Join::Round), &black);
        assert!(alpha(&m.px, 15, 34) == 255 && alpha(&r.px, 15, 34) < 30);
        // at 200 % the dashes are as long on the form (twice the device pixels)
        let mut s = pics(200, 80);
        crate::Scaled { inner: &mut s, scale: 2.0 }.stroke_path_with(&line, &pen, &black);
        assert!(alpha(&s.px, 34, 40) == 255 && alpha(&s.px, 38, 40) == 0 && alpha(&s.px, 46, 40) == 255);
    }
}
