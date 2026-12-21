//! A line along a path as a pen draws it ([`Painter::stroke_path_with`]): its width, how its ends
//! are capped (butt, round, square), how its corners are joined (round, bevel, miter with a limit),
//! and dashes (on, off... lengths and where in them the line starts), the dashes laid along curves
//! as along straight lines and capped each. Asked by Phai Office (ใบไผ่'s shapes, DrawingML
//! 20.1.8: `prstDash`, `custDash`, `round`, `bevel`, `miter`, `cap`), for every Studio program.
//!
//! The line is turned into the outlines it covers, each turning the same way so the non-zero rule
//! fills their union ([`crate::path::cover`]): a band for each straight piece of the flattened
//! path, at each corner the wedge its join adds on the outer side, at each end its cap. A corner
//! that turns so little that its outer gap is under a fiftieth of a pixel takes only the bevel's
//! triangle (a curve's flattened corners), so a curve costs its length.
//!
//! What it bears: a pen of no width or not a number draws nothing; dashes that are not numbers,
//! negative or all nothing draw the line whole; dashes finer than half a pixel are drawn as the
//! whole line in the share of the colour they would lay (never millions of pieces); at most
//! [`MOST_DASHES`] dashes a drawing, the rest of the line drawn whole; a stretch of the line
//! outside the window a path may reach ([`crate::path::LIMIT`]) is passed over in one step,
//! however many dashes it holds; a dash of no length is a dot when its cap is round or square; a
//! closed path's dash that runs over its start is one dash, joined there.
//!
//! [`Painter::stroke_path_with`]: crate::Painter::stroke_path_with

use crate::path::{Path, LIMIT};

type P = (f64, f64);

/// How a line's ends (and each dash's) are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cap {
    /// Ends at the end point.
    #[default]
    Butt,
    /// A half circle past the end, half the width.
    Round,
    /// A half square past the end, half the width.
    Square,
}

/// How a line's corners are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Join {
    #[default]
    Round,
    /// The corner cut straight across.
    Bevel,
    /// The outer edges carried on to their meeting point, unless that is farther from the corner
    /// than the limit times the width (SVG's ratio; DrawingML's `lim` of 800% is 8): then a bevel.
    Miter(f32),
}

/// A pen: width (the form's units), caps, joins, and dashes (on, off, on... lengths in the form's
/// units, empty for a whole line), the line starting `dash_offset` into them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pen {
    pub width: f32,
    pub cap: Cap,
    pub join: Join,
    pub dash: Vec<f32>,
    pub dash_offset: f32,
}

/// At most this many dashes in one drawing of a path; the rest of the line is drawn whole.
pub const MOST_DASHES: usize = 1 << 18;

impl Pen {
    /// A whole line `width` wide, butt ends, round joins.
    pub fn new(width: f32) -> Pen {
        Pen { width, ..Pen::default() }
    }

    pub fn with_cap(mut self, cap: Cap) -> Pen {
        self.cap = cap;
        self
    }

    pub fn with_join(mut self, join: Join) -> Pen {
        self.join = join;
        self
    }

    /// Dashed by `dash` (on, off...), starting `offset` into it.
    pub fn with_dash(mut self, dash: &[f32], offset: f32) -> Pen {
        self.dash = dash.to_vec();
        self.dash_offset = offset;
        self
    }

    /// The same pen for a path `k` times larger.
    pub fn scaled(&self, k: f32) -> Pen {
        Pen { width: self.width * k, cap: self.cap, join: self.join, dash: self.dash.iter().map(|d| d * k).collect(), dash_offset: self.dash_offset * k }
    }

    /// Drawn as [`crate::Painter::stroke_path`] draws (round joins, butt or round ends, whole).
    pub fn is_plain(&self) -> bool {
        self.join == Join::Round && self.cap != Cap::Square && self.dashes(1.0).is_none()
    }

    /// The dashes in device pixels (`k` to a unit), even in count (an odd list is said twice, as SVG
    /// does), or None for a whole line.
    fn dashes(&self, k: f64) -> Option<Vec<f64>> {
        if self.dash.is_empty() || self.dash.iter().any(|d| !d.is_finite() || *d < 0.0) {
            return None;
        }
        let mut d: Vec<f64> = self.dash.iter().map(|v| *v as f64 * k).collect();
        if d.len() % 2 == 1 {
            d.extend_from_slice(&d.clone());
        }
        (d.iter().sum::<f64>() > 0.0).then_some(d)
    }
}

/// The outlines (device pixels, `k` to a unit) that `pen` covers along `path`, each turning the
/// same way, and the share of the colour to lay (1, or the dashes' share when they are too fine to
/// draw one by one).
pub fn outlines(path: &Path, pen: &Pen, k: f32) -> (Vec<Vec<P>>, f32) {
    let mut out = Vec::new();
    let w = pen.width as f64 * k as f64;
    if !(w.is_finite() && w > 0.0) {
        return (out, 1.0);
    }
    let r = w / 2.0;
    let m = [k as f64, 0.0, 0.0, k as f64, 0.0, 0.0];
    let mut dashes = pen.dashes(k as f64);
    let mut share = 1.0f32;
    if let Some(d) = &dashes {
        let period: f64 = d.iter().sum();
        if period < 0.5 {
            share = (d.iter().step_by(2).sum::<f64>() / period) as f32;
            dashes = None;
        }
    }
    let mut left = MOST_DASHES;
    for s in path.subs() {
        if s.segs.is_empty() {
            continue;
        }
        let mut pts: Vec<P> = phai_icon::draw::flatten(s, &m).into_iter().filter(|p| p.0.is_finite() && p.1.is_finite()).collect();
        pts.dedup_by(|a, b| (a.0 - b.0).hypot(a.1 - b.1) < 1e-9);
        if pts.is_empty() {
            continue;
        }
        let closed = s.closed && pts.len() > 2;
        match &dashes {
            Some(d) if left > 0 => dash(&pts, closed, d, pen.dash_offset as f64 * k as f64, r, pen, &mut left, &mut out),
            _ => line(&pts, closed, r, pen.cap, pen.join, &mut out),
        }
    }
    (out, share)
}

fn area(poly: &[P]) -> f64 {
    let mut a = 0.0;
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        a += p.0 * q.1 - q.0 * p.1;
    }
    a / 2.0
}

/// Pushed turning the same way as every other, so with non-zero filling they only add up.
fn push(out: &mut Vec<Vec<P>>, mut poly: Vec<P>) {
    if area(&poly) < 0.0 {
        poly.reverse();
    }
    out.push(poly);
}

fn unit(d: P) -> P {
    let n = d.0.hypot(d.1);
    if n > 0.0 {
        (d.0 / n, d.1 / n)
    } else {
        (1.0, 0.0)
    }
}

/// The arc of radius `r` round `c` from `from` to `to` on the side `via` points to, as a wedge
/// from the centre, its sides within a fiftieth of a pixel of the circle.
fn wedge(c: P, from: P, to: P, via: P, r: f64, out: &mut Vec<Vec<P>>) {
    use std::f64::consts::{PI, TAU};
    let a0 = (from.1 - c.1).atan2(from.0 - c.0);
    let a1 = (to.1 - c.1).atan2(to.0 - c.0);
    let mut d = a1 - a0;
    while d > PI {
        d -= TAU;
    }
    while d <= -PI {
        d += TAU;
    }
    let mid = a0 + d / 2.0;
    if mid.cos() * via.0 + mid.sin() * via.1 < 0.0 {
        d -= TAU * d.signum();
    }
    let step = if r > 0.02 { 2.0 * (1.0 - 0.02 / r).acos() } else { PI / 2.0 };
    let n = ((d.abs() / step.max(1e-3)).ceil() as usize).clamp(1, 256);
    let mut poly = Vec::with_capacity(n + 2);
    poly.push(c);
    for i in 0..=n {
        let a = a0 + d * i as f64 / n as f64;
        poly.push((c.0 + r * a.cos(), c.1 + r * a.sin()));
    }
    push(out, poly);
}

/// The cap at an end `q` whose line leaves it along `d` (outward).
fn cap(q: P, d: P, r: f64, cap: Cap, out: &mut Vec<Vec<P>>) {
    let n = (-d.1 * r, d.0 * r);
    match cap {
        Cap::Butt => {}
        Cap::Square => push(out, vec![(q.0 + n.0, q.1 + n.1), (q.0 + n.0 + d.0 * r, q.1 + n.1 + d.1 * r), (q.0 - n.0 + d.0 * r, q.1 - n.1 + d.1 * r), (q.0 - n.0, q.1 - n.1)]),
        Cap::Round => wedge(q, (q.0 + n.0, q.1 + n.1), (q.0 - n.0, q.1 - n.1), d, r, out),
    }
}

/// A dash of no length at `q` along `d`: a dot when the cap is round or square.
fn dot(q: P, d: P, r: f64, c: Cap, out: &mut Vec<Vec<P>>) {
    cap(q, d, r, c, out);
    cap(q, (-d.0, -d.1), r, c, out);
}

/// The join at corner `p` between a piece along `a` and the next along `b` (unit directions).
fn join(p: P, a: P, b: P, r: f64, how: Join, out: &mut Vec<Vec<P>>) {
    let cross = a.0 * b.1 - a.1 * b.0;
    let dot = a.0 * b.0 + a.1 * b.1;
    if cross.abs() < 1e-12 && dot > 0.0 {
        return;
    }
    // the outer side: where the two bands leave a gap
    let s = if cross > 0.0 { -1.0 } else { 1.0 };
    let (na, nb) = ((-a.1, a.0), (-b.1, b.0));
    let pa = (p.0 + s * na.0 * r, p.1 + s * na.1 * r);
    let pb = (p.0 + s * nb.0 * r, p.1 + s * nb.1 * r);
    push(out, vec![p, pa, pb]);
    let theta = cross.abs().atan2(dot);
    if r * (1.0 - (theta / 2.0).cos()) < 0.02 {
        return;
    }
    match how {
        Join::Bevel => {}
        Join::Miter(limit) => {
            let c = (theta / 2.0).cos();
            if c > 1e-9 && 1.0 / c <= limit as f64 {
                let k = s * r / (1.0 + dot);
                push(out, vec![p, pa, (p.0 + (na.0 + nb.0) * k, p.1 + (na.1 + nb.1) * k), pb]);
            }
        }
        Join::Round => {
            let m = (s * (na.0 + nb.0), s * (na.1 + nb.1));
            let via = if m.0.hypot(m.1) > 1e-9 { m } else { a };
            wedge(p, pa, pb, via, r, out);
        }
    }
}

/// A line through `pts` (no two the same), closed or not: bands, joins, and caps at open ends.
fn line(pts: &[P], closed: bool, r: f64, c: Cap, how: Join, out: &mut Vec<Vec<P>>) {
    let n = pts.len();
    if n == 1 {
        // a point: a dot by a round cap, an upright square by a square one
        dot(pts[0], (1.0, 0.0), r, c, out);
        return;
    }
    let dir = |i: usize| unit((pts[i + 1].0 - pts[i].0, pts[i + 1].1 - pts[i].1));
    for i in 0..n - 1 {
        let (a, b) = (pts[i], pts[i + 1]);
        let d = dir(i);
        let nn = (-d.1 * r, d.0 * r);
        push(out, vec![(a.0 + nn.0, a.1 + nn.1), (b.0 + nn.0, b.1 + nn.1), (b.0 - nn.0, b.1 - nn.1), (a.0 - nn.0, a.1 - nn.1)]);
    }
    for (i, p) in pts.iter().enumerate().take(n - 1).skip(1) {
        join(*p, dir(i - 1), dir(i), r, how, out);
    }
    let shut = closed || (n > 2 && pts[0] == pts[n - 1]);
    if shut {
        if pts[0] == pts[n - 1] {
            join(pts[0], dir(n - 2), dir(0), r, how, out);
        } else {
            // the closing piece back to the start
            let (a, b) = (pts[n - 1], pts[0]);
            let d = unit((b.0 - a.0, b.1 - a.1));
            let nn = (-d.1 * r, d.0 * r);
            push(out, vec![(a.0 + nn.0, a.1 + nn.1), (b.0 + nn.0, b.1 + nn.1), (b.0 - nn.0, b.1 - nn.1), (a.0 - nn.0, a.1 - nn.1)]);
            join(a, dir(n - 2), d, r, how, out);
            join(b, d, dir(0), r, how, out);
        }
    } else {
        let d0 = dir(0);
        cap(pts[0], (-d0.0, -d0.1), r, c, out);
        cap(pts[n - 1], dir(n - 2), r, c, out);
    }
}

/// A dash's points drawn: a line, or a dot when it has no length (`d` its way).
fn piece(pts: &mut Vec<P>, d: P, r: f64, pen: &Pen, out: &mut Vec<Vec<P>>) {
    pts.dedup_by(|a, b| (a.0 - b.0).hypot(a.1 - b.1) < 1e-9);
    match pts.len() {
        0 => {}
        1 => dot(pts[0], d, r, pen.cap, out),
        _ => line(pts, false, r, pen.cap, pen.join, out),
    }
    pts.clear();
}

/// Where in the dashes the line is: which one, and how much of it is left.
struct Phase<'a> {
    d: &'a [f64],
    i: usize,
    rest: f64,
}

impl Phase<'_> {
    fn on(&self) -> bool {
        self.i.is_multiple_of(2)
    }

    fn next(&mut self) {
        self.i = (self.i + 1) % self.d.len();
        self.rest = self.d[self.i];
    }

    /// Moved on by `l` in one step, whatever the count of dashes in it.
    fn skip(&mut self, l: f64) {
        let period: f64 = self.d.iter().sum();
        let mut l = if l >= period { l % period } else { l };
        while l >= self.rest {
            l -= self.rest;
            self.next();
        }
        self.rest -= l;
    }
}

/// The part of the segment from `a` to `b` inside the square of half-side `e` round the origin, as
/// fractions of it (Liang and Barsky); None when none of it is.
fn inside(a: P, b: P, e: f64) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let d = (b.0 - a.0, b.1 - a.1);
    for (p, q) in [(-d.0, a.0 + e), (d.0, e - a.0), (-d.1, a.1 + e), (d.1, e - a.1)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
        }
    }
    (t0 <= t1).then_some((t0, t1))
}

/// The line through `pts` dashed by `d` (device pixels, even in count, a period over half a pixel)
/// starting `offset` into it. Only the part inside the window a path may reach is cut into dashes;
/// the rest moves the dashes on in one step.
#[allow(clippy::too_many_arguments)]
fn dash(pts: &[P], closed: bool, d: &[f64], offset: f64, r: f64, pen: &Pen, left: &mut usize, out: &mut Vec<Vec<P>>) {
    let mut pts = pts.to_vec();
    if closed && pts.first() != pts.last() {
        pts.push(pts[0]);
    }
    let mut ph = Phase { d, i: 0, rest: d[0] };
    ph.skip(if offset.is_finite() { offset.rem_euclid(d.iter().sum()) } else { 0.0 });
    let started_on = ph.on();
    let mut cur: Vec<P> = if started_on { vec![pts[0]] } else { Vec::new() };
    // the first dash of a closed line, kept to be joined to its last
    let mut first: Option<Vec<P>> = None;
    let mut first_open = closed && started_on;
    let edge = LIMIT as f64 + r + 1.0;
    let mut last_dir = (1.0, 0.0);
    for j in 0..pts.len() - 1 {
        let (a, b) = (pts[j], pts[j + 1]);
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        let dir = unit((b.0 - a.0, b.1 - a.1));
        last_dir = dir;
        let at = |t: f64| (a.0 + dir.0 * t, a.1 + dir.1 * t);
        let (s0, s1) = match inside(a, b, edge) {
            Some((t0, t1)) => (t0 * len, t1 * len),
            None => (len, len),
        };
        if s0 > 0.0 {
            // before the window: passed over
            if !cur.is_empty() {
                piece(&mut cur, dir, r, pen, out);
            }
            first_open = false;
            ph.skip(s0);
            if ph.on() {
                cur.push(at(s0));
            }
        }
        let mut t = s0;
        while s1 - t >= ph.rest {
            t += ph.rest;
            cur.push(at(t));
            if ph.on() {
                if first_open {
                    first = Some(std::mem::take(&mut cur));
                    first_open = false;
                } else {
                    piece(&mut cur, dir, r, pen, out);
                }
                *left = left.saturating_sub(1);
                if *left == 0 {
                    // too many: the rest of the line drawn whole, from here
                    let mut tail = vec![at(t)];
                    tail.extend_from_slice(&pts[j + 1..]);
                    tail.dedup_by(|a, b| (a.0 - b.0).hypot(a.1 - b.1) < 1e-9);
                    line(&tail, false, r, pen.cap, pen.join, out);
                    if let Some(mut f) = first {
                        piece(&mut f, (1.0, 0.0), r, pen, out);
                    }
                    return;
                }
            }
            ph.next();
        }
        ph.rest -= s1 - t;
        if s1 < len {
            // after the window: passed over
            if ph.on() {
                cur.push(at(s1));
            }
            if !cur.is_empty() {
                piece(&mut cur, dir, r, pen, out);
            }
            first_open = false;
            ph.skip(len - s1);
        }
        if ph.on() {
            cur.push(b);
        }
    }
    if first_open {
        // never turned off: the whole closed line
        let mut ring = pts.clone();
        ring.pop();
        line(&ring, true, r, pen.cap, pen.join, out);
        return;
    }
    match first {
        Some(mut f) if closed && ph.on() && !cur.is_empty() => {
            // the last dash runs over the start into the first: one dash
            cur.extend(f.drain(1..));
            piece(&mut cur, last_dir, r, pen, out);
        }
        Some(mut f) => {
            piece(&mut f, (1.0, 0.0), r, pen, out);
            if ph.on() {
                piece(&mut cur, last_dir, r, pen, out);
            }
        }
        None => {
            if ph.on() {
                piece(&mut cur, last_dir, r, pen, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::path::cover;

    /// Coverage of the outlines over a window 0..w, 0..h.
    fn covered(path: &Path, pen: &Pen, w: usize, h: usize) -> Vec<f32> {
        let (polys, share) = outlines(path, pen, 1.0);
        cover(&polys, 0, 0, w, h).into_iter().map(|c| c.min(1.0) * share).collect()
    }

    fn at(c: &[f32], w: usize, x: usize, y: usize) -> f32 {
        c[y * w + x]
    }

    #[test]
    fn caps_reach_as_far_as_they_say() {
        let line = Path::polyline(&[(20.0, 20.0), (60.0, 20.0)]);
        for (cap, past) in [(Cap::Butt, 0.0), (Cap::Round, 5.0), (Cap::Square, 5.0)] {
            let c = covered(&line, &Pen::new(10.0).with_cap(cap), 80, 40);
            // how far past the end the line reaches along its middle row
            let reach = (60..80).map(|x| at(&c, 80, x, 20)).sum::<f32>();
            assert!((reach - past).abs() < 0.3, "{cap:?} {reach}");
            // a round cap's corner is cut: 4 px past and 4 px off the middle is outside the circle
            let corner = at(&c, 80, 64, 16);
            match cap {
                Cap::Round => assert!(corner < 0.2, "{corner}"),
                Cap::Square => assert!(corner > 0.99),
                Cap::Butt => assert_eq!(corner, 0.0),
            }
        }
        // a round cap's extent is a half disc of the width: pi r^2 / 2 past the end
        let c = covered(&line, &Pen::new(10.0).with_cap(Cap::Round), 80, 40);
        let past: f32 = (0..40).flat_map(|y| (60..80).map(move |x| (x, y))).map(|(x, y)| at(&c, 80, x, y)).sum();
        let want = std::f32::consts::PI * 25.0 / 2.0;
        assert!((past - want).abs() < want * 0.03, "{past} {want}");
    }

    #[test]
    fn joins_round_bevel_and_miter_with_its_limit() {
        // a right angle: down then right, 10 wide; the outer corner is at (15, 45) for a miter
        let corner = Path::polyline(&[(20.0, 10.0), (20.0, 40.0), (60.0, 40.0)]);
        let c = |j: Join| covered(&corner, &Pen::new(10.0).with_join(j), 80, 60);
        let (round, bevel, miter) = (c(Join::Round), c(Join::Bevel), c(Join::Miter(4.0)));
        // the outer corner pixel (15..16, 44..45): the miter fills it, the round and the bevel do not
        assert!(at(&miter, 80, 15, 44) > 0.99);
        assert!(at(&round, 80, 15, 44) < 0.05 && at(&bevel, 80, 15, 44) < 0.05);
        // between: the round join covers what is within 5 of the corner, the bevel only its triangle
        assert!(at(&round, 80, 17, 42) > 0.99, "{}", at(&round, 80, 17, 42));
        assert!(at(&bevel, 80, 16, 43) < 0.3, "{}", at(&bevel, 80, 16, 43));
        let sum = |v: &[f32]| v.iter().sum::<f32>();
        assert!(sum(&bevel) < sum(&round) && sum(&round) < sum(&miter));
        // the miter's extra is the corner square's quarter less the round's: 25 - 25 pi / 4
        assert!(((sum(&miter) - sum(&round)) - (25.0 - 25.0 * std::f32::consts::PI / 4.0)).abs() < 0.5);
        // a sharp turn whose miter would go past the limit is beveled
        let sharp = Path::polyline(&[(10.0, 10.0), (60.0, 20.0), (10.0, 30.0)]);
        let m = covered(&sharp, &Pen::new(6.0).with_join(Join::Miter(4.0)), 100, 40);
        let b = covered(&sharp, &Pen::new(6.0).with_join(Join::Bevel), 100, 40);
        assert_eq!(sum(&m), sum(&b));
        let m10 = covered(&sharp, &Pen::new(6.0).with_join(Join::Miter(20.0)), 100, 40);
        assert!(sum(&m10) > sum(&b) + 5.0);
    }

    #[test]
    fn dashes_leave_their_gaps() {
        // 6 on, 4 off along a straight line, butt ends
        let line = Path::polyline(&[(0.0, 10.0), (100.0, 10.0)]);
        let c = covered(&line, &Pen::new(4.0).with_dash(&[6.0, 4.0], 0.0), 100, 20);
        let row: Vec<f32> = (0..100).map(|x| at(&c, 100, x, 10)).collect();
        for k in 0..10 {
            for (x, v) in row.iter().enumerate().skip(k * 10).take(10) {
                assert!(if x < k * 10 + 6 { *v > 0.99 } else { *v < 0.01 }, "{x} {v}");
            }
        }
        // an offset shifts them: starting 3 into the pattern
        let c = covered(&line, &Pen::new(4.0).with_dash(&[6.0, 4.0], 3.0), 100, 20);
        assert!(at(&c, 100, 2, 10) > 0.99 && at(&c, 100, 4, 10) < 0.01 && at(&c, 100, 7, 10) > 0.99);
        // round caps on dashes of no length: dots
        let c = covered(&line, &Pen::new(4.0).with_cap(Cap::Round).with_dash(&[0.0, 10.0], 0.0), 100, 20);
        let dot: f32 = (0..20).flat_map(|y| (15..25).map(move |x| (x, y))).map(|(x, y)| at(&c, 100, x, y)).sum();
        assert!((dot - std::f32::consts::PI * 4.0).abs() < 0.3, "{dot}");
        assert!(at(&c, 100, 15, 10) < 0.01);
        // an odd list is said twice: [5] is 5 on, 5 off
        let c = covered(&line, &Pen::new(4.0).with_dash(&[5.0], 0.0), 100, 20);
        assert!(at(&c, 100, 2, 10) > 0.99 && at(&c, 100, 7, 10) < 0.01 && at(&c, 100, 12, 10) > 0.99);
    }

    #[test]
    fn dashes_follow_curves_and_close_round() {
        // a circle of radius 30 (length 188.5): dashes of 10 on, 10 off cover about half of it
        let circle = Path::circle(40.0, 40.0, 30.0);
        let whole: f32 = covered(&circle, &Pen::new(2.0), 80, 80).iter().sum();
        let dashed: f32 = covered(&circle, &Pen::new(2.0).with_dash(&[10.0, 10.0], 0.0), 80, 80).iter().sum();
        assert!((dashed / whole - 0.5).abs() < 0.06, "{}", dashed / whole);
        // a square of side 40 (length 160) in dashes of 30 on, 10 off: the last dash runs over the
        // start into the first, so the corner at the start is joined, not two butt ends
        let sq = Path::polygon(&[(10.0, 10.0), (50.0, 10.0), (50.0, 50.0), (10.0, 50.0)]);
        let c = covered(&sq, &Pen::new(4.0).with_join(Join::Miter(4.0)).with_dash(&[30.0, 10.0], 20.0), 60, 60);
        assert!(at(&c, 60, 8, 8) > 0.99, "{}", at(&c, 60, 8, 8));
        // a pattern that never turns off on a closed line is the closed line
        let all: f32 = covered(&sq, &Pen::new(4.0).with_join(Join::Miter(4.0)).with_dash(&[1000.0, 1.0], 0.0), 60, 60).iter().sum();
        let solid: f32 = covered(&sq, &Pen::new(4.0).with_join(Join::Miter(4.0)), 60, 60).iter().sum();
        assert!((all - solid).abs() < 0.5, "{all} {solid}");
    }

    #[test]
    fn what_if_a_pen_is_odd() {
        let line = Path::polyline(&[(0.0, 10.0), (100.0, 10.0)]);
        for w in [0.0, -3.0, f32::NAN, f32::INFINITY] {
            assert!(outlines(&line, &Pen::new(w), 1.0).0.is_empty(), "{w}");
        }
        // dashes not numbers, negative, all nothing: the whole line
        for d in [vec![f32::NAN, 2.0], vec![-1.0, 3.0], vec![0.0, 0.0]] {
            let c = covered(&line, &Pen::new(2.0).with_dash(&d, 0.0), 100, 20);
            assert!((0..100).all(|x| at(&c, 100, x, 10) > 0.99), "{d:?}");
        }
        // finer than half a pixel: the whole line in their share of the colour
        let (polys, share) = outlines(&line, &Pen::new(2.0).with_dash(&[0.1, 0.3], 0.0), 1.0);
        assert!(!polys.is_empty() && (share - 0.25).abs() < 1e-6);
        // an offset that is not a number: from the start
        let c = covered(&line, &Pen::new(2.0).with_dash(&[5.0, 5.0], f32::NAN), 100, 20);
        assert!(at(&c, 100, 2, 10) > 0.99 && at(&c, 100, 7, 10) < 0.01);
        // a line to a billion pixels in dashes of one: the far part passed over, in time
        let far = Path::polyline(&[(-1.0e9, 10.0), (50.0, 10.0), (1.0e9, 10.0)]);
        let t = std::time::Instant::now();
        let (polys, _) = outlines(&far, &Pen::new(2.0).with_dash(&[1.0, 1.0], 0.0), 1.0);
        assert!(t.elapsed().as_secs_f32() < 3.0, "{:?}", t.elapsed());
        assert!(polys.len() < 4 * (LIMIT as usize + 100), "{}", polys.len());
        // a point of no length: a dot by a round cap, nothing by a butt one
        let pt = Path::polyline(&[(5.0, 5.0), (5.0, 5.0)]);
        assert!(outlines(&pt, &Pen::new(4.0), 1.0).0.is_empty());
        assert!(!outlines(&pt, &Pen::new(4.0).with_cap(Cap::Round), 1.0).0.is_empty());
    }

    #[test]
    fn a_long_dashed_curve_costs_its_length() {
        let pts: Vec<(f32, f32)> = (0..20_000).map(|i| (i as f32 * 0.1, 100.0 + 80.0 * (i as f32 * 0.005).sin())).collect();
        let path = Path::polyline(&pts);
        let t = std::time::Instant::now();
        let (polys, _) = outlines(&path, &Pen::new(3.0).with_cap(Cap::Round).with_join(Join::Round).with_dash(&[4.0, 3.0], 0.0), 1.0);
        let c = cover(&polys, 0, 0, 2000, 200);
        assert!(t.elapsed().as_secs_f32() < 5.0, "{:?}", t.elapsed());
        assert!(c.iter().any(|v| *v > 0.99));
    }
}
