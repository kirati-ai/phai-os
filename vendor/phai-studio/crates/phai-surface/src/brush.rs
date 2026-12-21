//! What a path is filled with ([`Painter::fill_path_with`], [`Painter::stroke_path_with`]): one
//! colour, a gradient, or a pattern of 8 x 8 bits. Asked by Phai Office (ใบไผ่'s shapes, DrawingML
//! 20.1.8: `gradFill`, `pattFill`), for every Studio program.
//!
//! A gradient's colour at a point is its place `t` among the stops (0 at the start, 1 at the end;
//! before and after, the end colours): along a line ([`Shade::Linear`]), out from a centre to an
//! ellipse ([`Shade::Radial`]), out from a box to the edges of a frame ([`Shade::Rect`]: the
//! rectangles DrawingML's `path="rect"` draws), or out from a centre to a shape's own outline
//! ([`Shade::Shape`]: `path="shape"`, scaled copies of the outline). A [`Tile`] repeats it, each
//! copy turned over or not (DrawingML's `tileRect` and `flip`). Colours are premultiplied
//! `0xAARRGGBB`, as [`Painter::fill`] takes them, and mixed premultiplied, so a stop that is
//! see-through fades its neighbour's colour rather than darkening it.
//!
//! What it bears: stops out of order (sorted), at the same place (a hard edge), outside 0..1
//! (clamped), not numbers (left out), none (nothing drawn), one (its colour); a frame of no size
//! (its start colour); thousands of stops (a table of 1024 colours made once per drawing, so a pixel
//! costs the same whatever the count); a shape's outline of thousands of points (a table of its
//! distance from the centre in 1024 directions, made once).
//!
//! [`Painter::fill`]: crate::Painter::fill
//! [`Painter::fill_path_with`]: crate::Painter::fill_path_with
//! [`Painter::stroke_path_with`]: crate::Painter::stroke_path_with

use crate::path::Path;

type P = (f64, f64);

/// A box that may be turned, slanted or flipped: the point `origin + a u + b v` for `a`, `b` in
/// 0..1 (a shape's own box on the page: `u` along its top, `v` down its left side).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub origin: (f32, f32),
    pub u: (f32, f32),
    pub v: (f32, f32),
}

impl Frame {
    /// The upright box at (x, y), `w` by `h`.
    pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Frame {
        Frame { origin: (x, y), u: (w, 0.0), v: (0.0, h) }
    }

    /// `k` times larger (from the form's origin).
    pub fn scaled(&self, k: f32) -> Frame {
        let m = |p: (f32, f32)| (p.0 * k, p.1 * k);
        Frame { origin: m(self.origin), u: m(self.u), v: m(self.v) }
    }

    fn device(&self) -> Affine {
        Affine::of(self.origin, self.u, self.v)
    }
}

/// How a gradient's place is found.
#[derive(Debug, Clone, PartialEq)]
pub enum Shade {
    /// Along the line from `from` (place 0) to `to` (place 1); the same along each line across it.
    Linear { from: (f32, f32), to: (f32, f32) },
    /// Out from `centre` (place 0) to the ellipse whose half-axes are `u` and `v` (place 1): a
    /// circle when they are as long and square to each other.
    Radial { centre: (f32, f32), u: (f32, f32), v: (f32, f32) },
    /// Out from the box `focus` (fractions of `frame`: left, top, right, bottom; place 0 all
    /// through it) to the frame's edges (place 1) in rectangles, each side by itself.
    Rect { frame: Frame, focus: [f32; 4] },
    /// Out from `centre` (place 0) to `outline` (place 1) in scaled copies of it: a point's
    /// place is its distance from the centre over the outline's in that direction.
    Shape { centre: (f32, f32), outline: Path },
}

/// A gradient laid in `frame` and repeated across `bounds` (the shape's box: a point outside
/// it, an edge's soft pixel, takes the colour at the edge), each copy turned over across (`flip_x`)
/// or down (`flip_y`) from its neighbour, or not.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tile {
    pub frame: Frame,
    pub bounds: Frame,
    pub flip_x: bool,
    pub flip_y: bool,
}

/// A gradient: how its place is found, its stops (place, premultiplied colour), and its tiling.
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub shade: Shade,
    pub stops: Vec<(f32, u32)>,
    pub tile: Option<Tile>,
}

/// A pattern: 8 rows of 8 bits (the high bit at the left), each bit a square `cell` wide (the
/// form's units), the rows counted from `origin`; a set bit is `fg`, else `bg`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pattern {
    pub bits: [u8; 8],
    pub fg: u32,
    pub bg: u32,
    pub origin: (f32, f32),
    pub cell: f32,
}

/// What a path is filled with.
#[derive(Debug, Clone, PartialEq)]
pub enum Brush {
    Solid(u32),
    Gradient(Gradient),
    Pattern(Pattern),
}

impl Brush {
    /// The same brush for a path `k` times larger (a form's units to a screen's pixels).
    pub fn scaled(&self, k: f32) -> Brush {
        let m = |p: (f32, f32)| (p.0 * k, p.1 * k);
        match self {
            Brush::Solid(c) => Brush::Solid(*c),
            Brush::Pattern(p) => Brush::Pattern(Pattern { origin: m(p.origin), cell: p.cell * k, ..*p }),
            Brush::Gradient(g) => Brush::Gradient(Gradient {
                shade: match &g.shade {
                    Shade::Linear { from, to } => Shade::Linear { from: m(*from), to: m(*to) },
                    Shade::Radial { centre, u, v } => Shade::Radial { centre: m(*centre), u: m(*u), v: m(*v) },
                    Shade::Rect { frame, focus } => Shade::Rect { frame: frame.scaled(k), focus: *focus },
                    Shade::Shape { centre, outline } => Shade::Shape { centre: m(*centre), outline: outline.scaled(k) },
                },
                stops: g.stops.clone(),
                tile: g.tile.map(|t| Tile { frame: t.frame.scaled(k), bounds: t.bounds.scaled(k), ..t }),
            }),
        }
    }

    /// One colour all over: the colour (a gradient of one stop, or of none: nothing).
    pub fn solid(&self) -> Option<u32> {
        match self {
            Brush::Solid(c) => Some(*c),
            Brush::Gradient(g) => {
                let stops = sorted(&g.stops);
                match stops.len() {
                    0 => Some(0),
                    1 => Some(stops[0].1),
                    _ => None,
                }
            }
            Brush::Pattern(p) if p.fg == p.bg => Some(p.fg),
            Brush::Pattern(_) => None,
        }
    }

    /// The brush ready to give the colour at device pixels, `k` of them to a unit.
    pub fn shader(&self, k: f32) -> Shader {
        let b = if (k - 1.0).abs() > 1e-6 { self.scaled(k) } else { self.clone() };
        if let Some(c) = b.solid() {
            return Shader { kind: Kind::Solid(c), lut: Vec::new(), tile: None };
        }
        match b {
            Brush::Solid(c) => Shader { kind: Kind::Solid(c), lut: Vec::new(), tile: None },
            Brush::Pattern(p) => {
                let cell = if p.cell.is_finite() && p.cell > 0.0 { p.cell as f64 } else { 1.0 };
                let o = (finite(p.origin.0), finite(p.origin.1));
                Shader { kind: Kind::Pattern { bits: p.bits, fg: p.fg, bg: p.bg, origin: o, cell }, lut: Vec::new(), tile: None }
            }
            Brush::Gradient(g) => {
                let lut = table(&sorted(&g.stops));
                let kind = match &g.shade {
                    Shade::Linear { from, to } => {
                        let (f, t) = ((from.0 as f64, from.1 as f64), (to.0 as f64, to.1 as f64));
                        let d = (t.0 - f.0, t.1 - f.1);
                        let n2 = d.0 * d.0 + d.1 * d.1;
                        if n2.is_finite() && n2 > 1e-12 {
                            Kind::Linear { from: f, d: (d.0 / n2, d.1 / n2) }
                        } else {
                            Kind::Solid(lut[0])
                        }
                    }
                    Shade::Radial { centre, u, v } => Kind::Radial(Affine::of(*centre, *u, *v)),
                    Shade::Rect { frame, focus } => {
                        let f = focus.map(|v| if v.is_finite() { v as f64 } else { 0.5 });
                        Kind::Rect(frame.device(), [f[0].min(f[2]), f[1].min(f[3]), f[0].max(f[2]), f[1].max(f[3])])
                    }
                    Shade::Shape { centre, outline } => {
                        let c = (centre.0 as f64, centre.1 as f64);
                        Kind::Shape { centre: c, radii: polar(outline, c) }
                    }
                };
                let tile = g.tile.map(|t| (t.frame.device(), t.bounds.device(), t.flip_x, t.flip_y));
                Shader { kind, lut, tile }
            }
        }
    }
}

fn finite(v: f32) -> f64 {
    if v.is_finite() {
        v as f64
    } else {
        0.0
    }
}

/// The stops that are numbers, clamped to 0..1, in order of place (a stable sort keeps two at one
/// place in the order given: a hard edge).
fn sorted(stops: &[(f32, u32)]) -> Vec<(f32, u32)> {
    let mut s: Vec<(f32, u32)> = stops.iter().filter(|s| !s.0.is_nan()).map(|&(t, c)| (t.clamp(0.0, 1.0), c)).collect();
    s.sort_by(|a, b| a.0.total_cmp(&b.0));
    s
}

/// Entries in a gradient's table of colours.
pub const STEPS: usize = 1024;

/// The colour at each of [`STEPS`] places from 0 to 1, premultiplied channels mixed straight.
fn table(stops: &[(f32, u32)]) -> Vec<u32> {
    let mut out = Vec::with_capacity(STEPS);
    let mut j = 0;
    for i in 0..STEPS {
        let t = i as f32 / (STEPS - 1) as f32;
        while j + 1 < stops.len() && stops[j + 1].0 < t {
            j += 1;
        }
        let c = if t <= stops[0].0 {
            stops[0].1
        } else if j + 1 >= stops.len() {
            stops[stops.len() - 1].1
        } else {
            let ((a, ca), (b, cb)) = (stops[j], stops[j + 1]);
            let k = if b > a { ((t - a) / (b - a)).clamp(0.0, 1.0) } else { 1.0 };
            mix(ca, cb, k)
        };
        out.push(c);
    }
    out
}

/// Two premultiplied colours mixed, `k` of the way from `a` to `b`.
pub fn mix(a: u32, b: u32, k: f32) -> u32 {
    let ch = |s: u32| {
        let (x, y) = (((a >> s) & 0xff) as f32, ((b >> s) & 0xff) as f32);
        ((x + (y - x) * k).round().clamp(0.0, 255.0) as u32) << s
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

/// A frame's map from device points to its fractions (and back).
#[derive(Debug, Clone, Copy)]
struct Affine {
    o: P,
    u: P,
    v: P,
    /// The inverse of [u v]; None when the frame has no size.
    inv: Option<[f64; 4]>,
}

impl Affine {
    fn of(o: (f32, f32), u: (f32, f32), v: (f32, f32)) -> Affine {
        let (o, u, v) = ((o.0 as f64, o.1 as f64), (u.0 as f64, u.1 as f64), (v.0 as f64, v.1 as f64));
        let det = u.0 * v.1 - v.0 * u.1;
        let inv = (det.is_finite() && det.abs() > 1e-12).then(|| [v.1 / det, -v.0 / det, -u.1 / det, u.0 / det]);
        Affine { o, u, v, inv }
    }

    /// The fractions (a, b) of point p: p = o + a u + b v.
    fn local(&self, p: P) -> Option<P> {
        let m = self.inv?;
        let d = (p.0 - self.o.0, p.1 - self.o.1);
        Some((m[0] * d.0 + m[1] * d.1, m[2] * d.0 + m[3] * d.1))
    }

    fn at(&self, a: f64, b: f64) -> P {
        (self.o.0 + a * self.u.0 + b * self.v.0, self.o.1 + a * self.u.1 + b * self.v.1)
    }
}

#[derive(Debug, Clone)]
enum Kind {
    Solid(u32),
    Linear { from: P, d: P },
    Radial(Affine),
    Rect(Affine, [f64; 4]),
    Shape { centre: P, radii: Vec<f32> },
    Pattern { bits: [u8; 8], fg: u32, bg: u32, origin: P, cell: f64 },
}

/// A brush made ready for device pixels ([`Brush::shader`]): [`Shader::at`] gives the colour
/// at a point.
#[derive(Debug, Clone)]
pub struct Shader {
    kind: Kind,
    lut: Vec<u32>,
    tile: Option<(Affine, Affine, bool, bool)>,
}

/// Directions in a shape's table of distances.
const TURN: usize = 1024;

impl Shader {
    /// One colour everywhere.
    pub fn solid(&self) -> Option<u32> {
        match self.kind {
            Kind::Solid(c) => Some(c),
            _ => None,
        }
    }

    /// The colour (premultiplied) at device point (x, y): a pixel's middle is (x + 0.5, y + 0.5).
    pub fn at(&self, x: f64, y: f64) -> u32 {
        let mut p = (x, y);
        if let Some((frame, bounds, fx, fy)) = &self.tile {
            if let (Some(b), Some(_)) = (bounds.local(p), frame.inv) {
                p = bounds.at(b.0.clamp(0.0, 1.0), b.1.clamp(0.0, 1.0));
                if let Some((a, b)) = frame.local(p) {
                    p = frame.at(wrap(a, *fx), wrap(b, *fy));
                }
            }
        }
        let t = match &self.kind {
            Kind::Solid(c) => return *c,
            Kind::Pattern { bits, fg, bg, origin, cell } => {
                let col = ((p.0 - origin.0) / cell).floor().rem_euclid(8.0) as usize & 7;
                let row = ((p.1 - origin.1) / cell).floor().rem_euclid(8.0) as usize & 7;
                return if bits[row] & (0x80 >> col) != 0 { *fg } else { *bg };
            }
            Kind::Linear { from, d } => (p.0 - from.0) * d.0 + (p.1 - from.1) * d.1,
            Kind::Radial(f) => f.local(p).map(|(a, b)| a.hypot(b)).unwrap_or(0.0),
            Kind::Rect(f, [x0, y0, x1, y1]) => match f.local(p) {
                Some((a, b)) => side(a, *x0, *x1).max(side(b, *y0, *y1)),
                None => 0.0,
            },
            Kind::Shape { centre, radii } => {
                let d = (p.0 - centre.0, p.1 - centre.1);
                let r = d.0.hypot(d.1);
                if r == 0.0 {
                    0.0
                } else {
                    let turn = (d.1.atan2(d.0) / std::f64::consts::TAU).rem_euclid(1.0) * TURN as f64;
                    let i = turn.floor() as usize % TURN;
                    let k = turn - turn.floor();
                    let edge = radii[i] as f64 * (1.0 - k) + radii[(i + 1) % TURN] as f64 * k;
                    if edge > 0.0 {
                        r / edge
                    } else {
                        1.0
                    }
                }
            }
        };
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 1.0 };
        self.lut[((t * (STEPS - 1) as f64).round() as usize).min(STEPS - 1)]
    }
}

/// A fraction folded into 0..1: repeated, or turned over every other time.
fn wrap(a: f64, flip: bool) -> f64 {
    if !a.is_finite() {
        return 0.0;
    }
    if (0.0..=1.0).contains(&a) {
        return a;
    }
    if flip {
        let m = a.rem_euclid(2.0);
        if m > 1.0 {
            2.0 - m
        } else {
            m
        }
    } else {
        a.rem_euclid(1.0)
    }
}

/// How far `a` is from the focus `lo..hi` toward the frame's edge on its side (0 inside the focus,
/// 1 at the edge, more beyond it); a focus on or past the edge: 1 at once.
fn side(a: f64, lo: f64, hi: f64) -> f64 {
    if a < lo {
        if lo > 1e-12 {
            (lo - a) / lo
        } else {
            1.0
        }
    } else if a > hi {
        if hi < 1.0 - 1e-12 {
            (a - hi) / (1.0 - hi)
        } else {
            1.0
        }
    } else {
        0.0
    }
}

/// The outline's farthest distance from `c` in each of [`TURN`] directions: each edge of the
/// flattened outline is crossed only by the directions it spans, so the work is the outline's
/// length and the table's size, not their product.
fn polar(outline: &Path, c: P) -> Vec<f32> {
    let mut radii = vec![0f32; TURN];
    let m = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let step = std::f64::consts::TAU / TURN as f64;
    for s in outline.subs() {
        if s.segs.is_empty() {
            continue;
        }
        let mut pts = phai_icon::draw::flatten(s, &m);
        pts.retain(|p| p.0.is_finite() && p.1.is_finite());
        if pts.len() < 2 {
            continue;
        }
        if pts.first() != pts.last() {
            pts.push(pts[0]);
        }
        for w in pts.windows(2) {
            let (a, b) = ((w[0].0 - c.0, w[0].1 - c.1), (w[1].0 - c.0, w[1].1 - c.1));
            let (ta, tb) = (a.1.atan2(a.0), b.1.atan2(b.0));
            let mut span = tb - ta;
            if span > std::f64::consts::PI {
                span -= std::f64::consts::TAU;
            } else if span < -std::f64::consts::PI {
                span += std::f64::consts::TAU;
            }
            let (lo, hi) = if span >= 0.0 { (ta, ta + span) } else { (ta + span, ta) };
            let first = (lo / step).ceil() as i64;
            let last = (hi / step).floor() as i64;
            // the ray at angle th meets the edge a + s (b - a) where cross(dir, a + s (b - a)) = 0
            let e = (b.0 - a.0, b.1 - a.1);
            for j in first..=last.min(first + TURN as i64) {
                let th = j as f64 * step;
                let dir = (th.cos(), th.sin());
                let den = dir.0 * e.1 - dir.1 * e.0;
                let r = if den.abs() > 1e-12 {
                    let s = -(dir.0 * a.1 - dir.1 * a.0) / den;
                    let q = (a.0 + s.clamp(0.0, 1.0) * e.0, a.1 + s.clamp(0.0, 1.0) * e.1);
                    q.0 * dir.0 + q.1 * dir.1
                } else {
                    a.0.hypot(a.1).max(b.0.hypot(b.1))
                };
                let i = j.rem_euclid(TURN as i64) as usize;
                if r.is_finite() && r as f32 > radii[i] {
                    radii[i] = r as f32;
                }
            }
        }
    }
    radii
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rgba;

    const RED: u32 = 0xFFFF_0000;
    const BLUE: u32 = 0xFF00_00FF;

    fn channels(c: u32) -> [u32; 4] {
        [c >> 24, (c >> 16) & 255, (c >> 8) & 255, c & 255]
    }

    fn near(a: u32, b: u32, by: u32) -> bool {
        channels(a).iter().zip(channels(b)).all(|(x, y)| x.abs_diff(y) <= by)
    }

    fn grad(shade: Shade, stops: &[(f32, u32)]) -> Brush {
        Brush::Gradient(Gradient { shade, stops: stops.to_vec(), tile: None })
    }

    #[test]
    fn a_linear_gradient_is_its_stops_at_its_ends_and_mixed_between() {
        let b = grad(Shade::Linear { from: (0.0, 0.0), to: (100.0, 0.0) }, &[(0.0, RED), (1.0, BLUE)]);
        let s = b.shader(1.0);
        assert_eq!(s.at(0.0, 7.0), RED);
        assert_eq!(s.at(100.0, -40.0), BLUE);
        assert!(near(s.at(50.0, 3.0), rgba(128, 0, 128, 255), 1), "{:08x}", s.at(50.0, 3.0));
        // before and after: the end colours
        assert_eq!(s.at(-30.0, 0.0), RED);
        assert_eq!(s.at(300.0, 0.0), BLUE);
        // at 45 degrees on a square: the same along each line across it
        let d = grad(Shade::Linear { from: (0.0, 0.0), to: (10.0, 10.0) }, &[(0.0, RED), (0.5, 0xFF00_A000), (1.0, BLUE)]);
        let s = d.shader(1.0);
        assert_eq!(s.at(10.0, 0.0), s.at(0.0, 10.0));
        assert!(near(s.at(10.0, 0.0), 0xFF00_A000, 1));
        // scaled to the screen's pixels: the same colours at the same places
        let s2 = b.shader(2.0);
        assert_eq!(s2.at(100.0, 0.0), b.shader(1.0).at(50.0, 0.0));
    }

    #[test]
    fn stops_with_alpha_fade_without_darkening() {
        // blue to see-through blue: half way is half blue, not grey
        let b = grad(Shade::Linear { from: (0.0, 0.0), to: (10.0, 0.0) }, &[(0.0, rgba(0, 0, 255, 255)), (1.0, rgba(0, 0, 255, 0))]);
        let c = b.shader(1.0).at(5.0, 0.0);
        assert!((c >> 24).abs_diff(128) <= 1 && (c & 255).abs_diff(128) <= 1 && (c >> 8) & 255 == 0, "{c:08x}");
    }

    #[test]
    fn what_if_the_stops_are_odd() {
        let lin = Shade::Linear { from: (0.0, 0.0), to: (10.0, 0.0) };
        // out of order: sorted; outside 0..1: clamped; not numbers: left out
        let s = grad(lin.clone(), &[(1.5, BLUE), (f32::NAN, 0xFF00_FF00), (-2.0, RED)]).shader(1.0);
        assert_eq!((s.at(0.0, 0.0), s.at(10.0, 0.0)), (RED, BLUE));
        // two at one place: a hard edge
        let s = grad(lin.clone(), &[(0.0, RED), (0.5, RED), (0.5, BLUE), (1.0, BLUE)]).shader(1.0);
        assert_eq!((s.at(4.9, 0.0), s.at(5.1, 0.0)), (RED, BLUE));
        // none: nothing; one: its colour
        assert_eq!(grad(lin.clone(), &[]).solid(), Some(0));
        assert_eq!(grad(lin.clone(), &[(0.3, RED)]).shader(1.0).at(99.0, 0.0), RED);
        // a line of no length, a frame of no size: the start colour, never a panic
        assert_eq!(grad(Shade::Linear { from: (3.0, 3.0), to: (3.0, 3.0) }, &[(0.0, RED), (1.0, BLUE)]).shader(1.0).at(9.0, 9.0), RED);
        let flat = Frame { origin: (0.0, 0.0), u: (0.0, 0.0), v: (0.0, 5.0) };
        assert_eq!(grad(Shade::Rect { frame: flat, focus: [0.5; 4] }, &[(0.0, RED), (1.0, BLUE)]).shader(1.0).at(1.0, 1.0), RED);
        assert_eq!(grad(Shade::Radial { centre: (0.0, 0.0), u: (0.0, 0.0), v: (0.0, 0.0) }, &[(0.0, RED), (1.0, BLUE)]).shader(1.0).at(1.0, 1.0), RED);
        let r = grad(lin, &[(0.0, RED), (1.0, BLUE)]).shader(1.0);
        assert_eq!(r.at(f64::NAN, 0.0), BLUE);
        // thousands of stops cost a table of 1024, made once
        let many: Vec<(f32, u32)> = (0..100_000).map(|i| (i as f32 / 100_000.0, if i % 2 == 0 { RED } else { BLUE })).collect();
        let t = std::time::Instant::now();
        let s = grad(Shade::Linear { from: (0.0, 0.0), to: (1.0, 0.0) }, &many).shader(1.0);
        for i in 0..100_000 {
            s.at(i as f64 / 100_000.0, 0.0);
        }
        assert!(t.elapsed().as_secs_f32() < 2.0, "{:?}", t.elapsed());
    }

    #[test]
    fn a_radial_gradient_is_round_and_an_ellipse_in_a_wide_frame() {
        let b = grad(Shade::Radial { centre: (50.0, 50.0), u: (40.0, 0.0), v: (0.0, 40.0) }, &[(0.0, RED), (1.0, BLUE)]);
        let s = b.shader(1.0);
        assert_eq!(s.at(50.0, 50.0), RED);
        assert_eq!(s.at(90.0, 50.0), BLUE);
        // the same at the same distance in any direction
        let d = 20.0 / 2f64.sqrt();
        assert!(near(s.at(50.0 + d, 50.0 + d), s.at(70.0, 50.0), 1));
        assert!(near(s.at(70.0, 50.0), rgba(128, 0, 128, 255), 2));
        // an ellipse twice as wide as tall
        let e = grad(Shade::Radial { centre: (0.0, 0.0), u: (80.0, 0.0), v: (0.0, 40.0) }, &[(0.0, RED), (1.0, BLUE)]).shader(1.0);
        assert!(near(e.at(40.0, 0.0), e.at(0.0, 20.0), 1));
    }

    #[test]
    fn a_rect_gradient_goes_out_in_rectangles_and_from_a_corner() {
        let frame = Frame::rect(0.0, 0.0, 100.0, 60.0);
        let s = grad(Shade::Rect { frame, focus: [0.5, 0.5, 0.5, 0.5] }, &[(0.0, RED), (1.0, BLUE)]).shader(1.0);
        assert_eq!(s.at(50.0, 30.0), RED);
        assert_eq!((s.at(0.0, 30.0), s.at(100.0, 0.0), s.at(50.0, 60.0)), (BLUE, BLUE, BLUE));
        // a quarter of the way in on each side is the same colour: rectangles, each side by itself
        assert_eq!(s.at(25.0, 30.0), s.at(50.0, 15.0));
        // from the top-left corner (Word's "from corner": the focus at the frame's corner)
        let c = grad(Shade::Rect { frame, focus: [0.0, 0.0, 0.0, 0.0] }, &[(0.0, RED), (1.0, BLUE)]).shader(1.0);
        assert_eq!((c.at(0.0, 0.0), c.at(100.0, 30.0), c.at(30.0, 60.0)), (RED, BLUE, BLUE));
        assert!(near(c.at(50.0, 10.0), rgba(128, 0, 128, 255), 2));
        // a focus box: its colour all through it
        let f = grad(Shade::Rect { frame, focus: [0.25, 0.25, 0.75, 0.75] }, &[(0.0, RED), (1.0, BLUE)]).shader(1.0);
        assert_eq!((f.at(30.0, 20.0), f.at(70.0, 40.0)), (RED, RED));
    }

    #[test]
    fn a_shape_gradient_follows_the_outline() {
        // a triangle: the outline's colour all along its edges, the centre's at the centre
        let mut tri = Path::new();
        tri.move_to(50.0, 0.0).line_to(100.0, 90.0).line_to(0.0, 90.0).close();
        let s = grad(Shade::Shape { centre: (50.0, 60.0), outline: tri }, &[(0.0, RED), (1.0, BLUE)]).shader(1.0);
        assert_eq!(s.at(50.0, 60.0), RED);
        for p in [(50.0, 0.5), (99.0, 89.5), (1.0, 89.5), (50.0, 89.9), (75.0, 45.0)] {
            assert!(near(s.at(p.0, p.1), BLUE, 12), "{p:?} {:08x}", s.at(p.0, p.1));
        }
        // half way to the edge: half way between
        assert!(near(s.at(50.0, 75.0), rgba(128, 0, 128, 255), 6), "{:08x}", s.at(50.0, 75.0));
        // thousands of points: the table is made in time
        let pts: Vec<(f32, f32)> = (0..20_000).map(|i| {
            let a = i as f32 / 20_000.0 * std::f32::consts::TAU;
            (500.0 + (300.0 + 20.0 * (a * 40.0).sin()) * a.cos(), 500.0 + (300.0 + 20.0 * (a * 40.0).sin()) * a.sin())
        }).collect();
        let t = std::time::Instant::now();
        let s = grad(Shade::Shape { centre: (500.0, 500.0), outline: Path::polygon(&pts) }, &[(0.0, RED), (1.0, BLUE)]).shader(1.0);
        assert!(t.elapsed().as_secs_f32() < 2.0, "{:?}", t.elapsed());
        assert_eq!(s.at(500.0, 500.0), RED);
    }

    #[test]
    fn a_tile_repeats_the_gradient_turned_over_or_not() {
        // DrawingML's example: the tile is the right half (tileRect l=50%), flipped across
        let bounds = Frame::rect(0.0, 0.0, 100.0, 20.0);
        let tile = Frame::rect(50.0, 0.0, 50.0, 20.0);
        let lin = Shade::Linear { from: (50.0, 0.0), to: (100.0, 0.0) };
        let flip = Brush::Gradient(Gradient { shade: lin.clone(), stops: vec![(0.0, RED), (1.0, BLUE)], tile: Some(Tile { frame: tile, bounds, flip_x: true, flip_y: false }) }).shader(1.0);
        assert_eq!((flip.at(50.0, 5.0), flip.at(99.9, 5.0)), (RED, BLUE));
        // the copy on the left turned over: blue at the far left, red where they meet
        assert!(near(flip.at(0.5, 5.0), BLUE, 6) && near(flip.at(49.5, 5.0), RED, 6));
        let plain = Brush::Gradient(Gradient { shade: lin, stops: vec![(0.0, RED), (1.0, BLUE)], tile: Some(Tile { frame: tile, bounds, flip_x: false, flip_y: false }) }).shader(1.0);
        assert!(near(plain.at(0.5, 5.0), RED, 6) && near(plain.at(49.5, 5.0), BLUE, 6));
        // an edge's soft pixel just outside the shape takes the edge's colour, not the far side's
        assert_eq!(plain.at(100.4, 5.0), BLUE);
    }

    #[test]
    fn a_pattern_is_its_bits_cell_by_cell() {
        let p = Brush::Pattern(Pattern { bits: [0x80, 0, 0, 0, 0, 0, 0, 0], fg: RED, bg: BLUE, origin: (10.0, 10.0), cell: 2.0 });
        let s = p.shader(1.0);
        assert_eq!((s.at(10.5, 10.5), s.at(11.5, 11.5), s.at(12.5, 10.5), s.at(26.5, 10.5), s.at(10.5, 26.5)), (RED, RED, BLUE, RED, RED));
        assert_eq!(s.at(9.5, 10.5), BLUE);
        // at 200 % each bit is four pixels
        let s = p.shader(2.0);
        assert_eq!((s.at(23.5, 23.5), s.at(24.5, 20.5)), (RED, BLUE));
        // a cell of no size: a pixel each
        let z = Brush::Pattern(Pattern { bits: [0xAA; 8], fg: RED, bg: BLUE, origin: (0.0, 0.0), cell: 0.0 }).shader(1.0);
        assert_eq!((z.at(0.5, 0.5), z.at(1.5, 0.5)), (RED, BLUE));
    }
}
