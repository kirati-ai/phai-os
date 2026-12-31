//! RENDER 0.10: pictures with alpha put over one another, glyphs programs draw themselves, shapes
//! with soft edges, gradients. Written from the extension's protocol document. Colours here are
//! 32-bit, alpha first, already multiplied by it.
//!
//! Everything is drawn row by row: a row of the source is fetched, multiplied by the mask's, and
//! put on the destination by the operator, only inside the clip. Shapes and glyphs become a mask of
//! at most [`BAND`] rows at a time, so no request takes memory by the size it says.

use crate::cursor::Look;
use crate::draw::Buf;
use crate::gc::Target;
use crate::region::{Rect, Region};
use crate::server::*;
use crate::wire::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub const OP: u8 = 132;
pub const ERROR: u8 = 131;
const A1: u32 = 0x60;
const A8: u32 = 0x61;
const RGB24: u32 = 0x62;
const ARGB32: u32 = 0x63;
const BAND: i32 = 128;
const MOST_STOPS: u32 = 4096;

pub enum Paint {
    /// A window (by its id, looked for each time) or a pixmap.
    Window(u32),
    Pixmap(u32, Pix),
    Solid(u32),
    Linear { p: (f64, f64), d: (f64, f64), stops: Stops },
    Radial { a: (f64, f64, f64), b: (f64, f64, f64), stops: Stops },
    Conical { c: (f64, f64), turn: f64, stops: Stops },
}

/// Where each colour of a gradient is, in order; the colours not multiplied by their alpha.
pub type Stops = Vec<(f64, [f64; 4])>;

pub struct Picture {
    paint: Paint,
    depth: u8,
    /// 0 none, 1 again and again, 2 the edge's colour, 3 mirrored.
    repeat: u8,
    clip: Option<Rc<Region>>,
    clip_org: (i32, i32),
    inferiors: bool,
    by_colour: bool,
    turned: Option<[f64; 9]>,
    smooth: bool,
}

pub struct Glyph {
    pic: Buf,
    x: i32,
    y: i32,
    off: (i32, i32),
}

pub struct GlyphSet {
    depth: u8,
    glyphs: HashMap<u32, Rc<Glyph>>,
}

fn fixed(v: i32) -> f64 {
    v as f64 / 65536.0
}

// ---------------------------------------------------------------------- colours

/// Each of four bytes times `a` / 255, rounded.
#[inline]
pub fn mul(c: u32, a: u32) -> u32 {
    let x = (c & 0xff00ff) * a + 0x800080;
    let y = (c >> 8 & 0xff00ff) * a + 0x800080;
    (x + (x >> 8 & 0xff00ff)) >> 8 & 0xff00ff | (y + (y >> 8 & 0xff00ff)) & 0xff00ff00
}

/// Each byte added, 255 at most.
#[inline]
pub fn add(a: u32, b: u32) -> u32 {
    let x = (a & 0xff00ff) + (b & 0xff00ff);
    let y = (a >> 8 & 0xff00ff) + (b >> 8 & 0xff00ff);
    let full = |v: u32| (v | 0x1000100 - (v >> 8 & 0xff00ff)) & 0xff00ff;
    full(x) | full(y) << 8
}

/// Each byte times the same byte of the other.
fn mul4(a: u32, b: u32) -> u32 {
    let one = |s: u32| {
        let t = (a >> s & 0xff) * (b >> s & 0xff) + 0x80;
        (t + (t >> 8)) >> 8 << s
    };
    one(0) | one(8) | one(16) | one(24)
}

fn each(f: impl Fn(u32) -> u32) -> u32 {
    f(0) | f(8) << 8 | f(16) << 16 | f(24) << 24
}

/// The part of the source and of the destination an operator keeps, of 255: `sa` the source's alpha
/// (for this colour), `da` the destination's.
fn factors(op: u8, sa: u32, da: u32) -> (u32, u32) {
    let (ns, nd) = (255 - sa, 255 - da);
    // a / b, 1 at most, and 1 when b is 0
    let q = |a: u32, b: u32| if a >= b { 255 } else { (a * 255 + b / 2) / b };
    let no = |v: u32| 255 - v;
    match op {
        0 | 16 | 32 => (0, 0),
        1 | 17 | 33 => (255, 0),
        2 | 18 | 34 => (0, 255),
        3 => (255, ns),
        4 => (nd, 255),
        5 => (da, 0),
        6 => (0, sa),
        7 => (nd, 0),
        8 => (0, ns),
        9 => (da, ns),
        10 => (nd, sa),
        11 => (nd, ns),
        12 => (255, 255),
        13 => (q(nd, sa), 255),
        19 => (255, q(ns, da)),
        20 => (q(nd, sa), 255),
        21 => (no(q(nd, sa)), 0),
        22 => (0, no(q(ns, da))),
        23 => (q(nd, sa), 0),
        24 => (0, q(ns, da)),
        25 => (no(q(nd, sa)), q(ns, da)),
        26 => (q(nd, sa), no(q(ns, da))),
        27 => (q(nd, sa), q(ns, da)),
        35 => (255, no(q(sa, da))),
        36 => (no(q(da, sa)), 255),
        37 => (q(da, sa), 0),
        38 => (0, q(sa, da)),
        39 => (no(q(da, sa)), 0),
        40 => (0, no(q(sa, da))),
        41 => (q(da, sa), no(q(sa, da))),
        42 => (no(q(da, sa)), q(sa, da)),
        _ => (no(q(da, sa)), no(q(sa, da))),
    }
}

fn known(op: u8) -> bool {
    matches!(op, 0..=13 | 16..=27 | 32..=43)
}

/// Whether the operator leaves a destination as it is where the source is nothing.
fn bounded(op: u8) -> bool {
    matches!(op, 2..=4 | 8 | 9 | 11..=13 | 18..=20 | 24 | 25 | 27 | 34..=36 | 40 | 41 | 43)
}

/// A row of sources put on a row of destinations; `m`: each colour's own mask.
fn combine(op: u8, s: &[u32], m: Option<&[u32]>, d: &mut [u32]) {
    let Some(m) = m else {
        match op {
            1 => d.copy_from_slice(s),
            3 => over(d, s),
            12 => d.iter_mut().zip(s).for_each(|(d, s)| *d = add(*s, *d)),
            _ => {
                for (d, s) in d.iter_mut().zip(s) {
                    let (a, b) = factors(op, s >> 24, *d >> 24);
                    *d = add(mul(*s, a), mul(*d, b));
                }
            }
        }
        return;
    };
    for ((d, s), m) in d.iter_mut().zip(s).zip(m) {
        let (c, da) = (mul4(*s, *m), *d >> 24);
        let sa = mul(*m, *s >> 24);
        let f = |k: u32| factors(op, sa >> k & 0xff, da);
        let (fa, fb) = (each(|k| f(k).0), each(|k| f(k).1));
        *d = add(mul4(c, fa), mul4(*d, fb));
    }
}

/// `s` laid over `d` (premultiplied both): a pixel's four bytes multiplied at once, each in a
/// place of 16 bits.
fn over(d: &mut [u32], s: &[u32]) {
    const LOW: u64 = 0x00ff_00ff_00ff_00ff;
    let wide = |v: u32| (v as u64 | (v as u64) << 24) & LOW;
    for (d, s) in d.iter_mut().zip(s) {
        let a = 255 - (*s >> 24) as u64;
        let t = wide(*d) * a + 0x0080_0080_0080_0080;
        let t = ((t + (t >> 8 & LOW)) >> 8 & LOW) + wide(*s);
        // past 255 only where a colour is brighter than its alpha allows
        let t = if t & !LOW == 0 { t } else { (t | (0x0100_0100_0100_0100 - (t >> 8 & LOW))) & LOW };
        *d = (t | t >> 24) as u32;
    }
}

/// A pixel of a picture of this depth as a colour, and back.
#[inline]
fn colour(v: u32, depth: u8) -> u32 {
    match depth {
        32 => v,
        8 => v << 24,
        1 => (v & 1) * 0xff00_0000,
        _ => v | 0xff00_0000,
    }
}

#[inline]
fn pixel(c: u32, depth: u8) -> u32 {
    match depth {
        32 => c,
        8 => c >> 24,
        1 => c >> 31,
        _ => c & 0xff_ffff,
    }
}

// ---------------------------------------------------------------------- sources

enum From<'a> {
    Solid(u32),
    /// A picture, where the drawable begins on it, and its size.
    Pic { b: &'a Buf, ox: i32, oy: i32, w: i32, h: i32 },
    Gradient(&'a Paint),
}

/// A source ready to be read by rows.
struct Fetch<'a> {
    from: From<'a>,
    depth: u8,
    repeat: u8,
    turned: Option<[f64; 9]>,
    smooth: bool,
}

/// A place along a side of `n`, by the way it repeats.
#[inline]
fn wrap(v: i32, n: i32, repeat: u8) -> Option<i32> {
    if v >= 0 && v < n {
        return Some(v);
    }
    match repeat {
        _ if n <= 0 => None,
        1 => Some(v.rem_euclid(n)),
        2 => Some(v.clamp(0, n - 1)),
        3 => {
            let m = v.rem_euclid(2 * n);
            Some(if m < n { m } else { 2 * n - 1 - m })
        }
        _ => None,
    }
}

impl Fetch<'_> {
    fn at(&self, x: i32, y: i32) -> u32 {
        let From::Pic { b, ox, oy, w, h } = self.from else { return 0 };
        match (wrap(x, w, self.repeat), wrap(y, h, self.repeat)) {
            (Some(x), Some(y)) => {
                let (x, y) = (x + ox, y + oy);
                if x >= 0 && y >= 0 && x < b.w && y < b.h {
                    colour(b.px[y as usize * b.w as usize + x as usize], self.depth)
                } else {
                    0
                }
            }
            _ => 0,
        }
    }

    /// The row from (x, y) on.
    fn row(&self, x: i32, y: i32, out: &mut [u32]) {
        match &self.from {
            From::Solid(c) => out.fill(*c),
            From::Pic { b, ox, oy, w, h } if self.turned.is_none() => {
                let Some(sy) = wrap(y, *h, self.repeat).map(|y| y + oy).filter(|y| *y >= 0 && *y < b.h) else { return out.fill(0) };
                let row = &b.px[sy as usize * b.w as usize..][..b.w as usize];
                // the part that lies in it, one piece; the rest one by one
                let (from, to) = ((-x).max(-(x + ox)).clamp(0, out.len() as i32), (w - x).min(b.w - ox - x).clamp(0, out.len() as i32));
                let to = to.max(from);
                for (i, o) in out.iter_mut().enumerate() {
                    let i = i as i32;
                    if i < from || i >= to {
                        *o = self.at(x + i, y);
                    }
                }
                if from < to {
                    let s = &row[(x + ox + from) as usize..(x + ox + to) as usize];
                    let o = &mut out[from as usize..to as usize];
                    match self.depth {
                        32 => o.copy_from_slice(s),
                        k => o.iter_mut().zip(s).for_each(|(o, s)| *o = colour(*s, k)),
                    }
                }
            }
            _ => {
                let t = self.turned.unwrap_or([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
                let flat = (t[6], t[7]) == (0.0, 0.0) && t[8] != 0.0;
                let (py, k) = (y as f64 + 0.5, 1.0 / t[8]);
                for (i, o) in out.iter_mut().enumerate() {
                    let px = x as f64 + i as f64 + 0.5;
                    let (u, v) = (t[0] * px + t[1] * py + t[2], t[3] * px + t[4] * py + t[5]);
                    let k = if flat { k } else { 1.0 / (t[6] * px + t[7] * py + t[8]) };
                    let (u, v) = (u * k, v * k);
                    *o = if !(u.abs() < 1e9 && v.abs() < 1e9) {
                        0
                    } else if let From::Gradient(p) = &self.from {
                        gradient(p, u, v, self.repeat)
                    } else if self.smooth {
                        self.between(u - 0.5, v - 0.5)
                    } else {
                        self.at((u - 1e-6).floor() as i32, (v - 1e-6).floor() as i32)
                    };
                }
            }
        }
    }

    fn between(&self, u: f64, v: f64) -> u32 {
        let (x, y) = (u.floor(), v.floor());
        let (fx, fy) = (((u - x) * 256.0) as u32, ((v - y) * 256.0) as u32);
        let (x, y) = (x as i32, y as i32);
        let a = self.at(x, y);
        if fx == 0 && fy == 0 {
            return a;
        }
        let (b, c, d) = (self.at(x + 1, y), self.at(x, y + 1), self.at(x + 1, y + 1));
        each(|k| {
            let p = |v: u32| v >> k & 0xff;
            ((p(a) * (256 - fx) + p(b) * fx) * (256 - fy) + (p(c) * (256 - fx) + p(d) * fx) * fy + 0x8000) >> 16
        })
    }
}

fn gradient(p: &Paint, x: f64, y: f64, repeat: u8) -> u32 {
    let (t, stops) = match p {
        Paint::Linear { p, d, stops } => {
            let l = d.0 * d.0 + d.1 * d.1;
            (if l == 0.0 { 0.0 } else { ((x - p.0) * d.0 + (y - p.1) * d.1) / l }, stops)
        }
        Paint::Radial { a, b, stops } => {
            // the largest t whose circle passes here and has a radius
            let (dx, dy, dr) = (b.0 - a.0, b.1 - a.1, b.2 - a.2);
            let (px, py) = (x - a.0, y - a.1);
            let (qa, qb, qc) = (dx * dx + dy * dy - dr * dr, px * dx + py * dy + a.2 * dr, px * px + py * py - a.2 * a.2);
            let fits = |t: f64| a.2 + t * dr >= 0.0 && (repeat != 0 || (0.0..=1.0).contains(&t));
            let t = if qa.abs() < 1e-9 {
                if qb == 0.0 {
                    return 0;
                }
                Some(qc / qb / 2.0).filter(|t| fits(*t))
            } else {
                let disc = qb * qb - qa * qc;
                if disc < 0.0 {
                    return 0;
                }
                let r = disc.sqrt();
                let (t0, t1) = ((qb + r) / qa, (qb - r) / qa);
                let (hi, lo) = (t0.max(t1), t0.min(t1));
                Some(hi).filter(|t| fits(*t)).or(Some(lo).filter(|t| fits(*t)))
            };
            let Some(t) = t else { return 0 };
            (t, stops)
        }
        Paint::Conical { c, turn, stops } => {
            let a = (y - c.1).atan2(x - c.0).to_degrees();
            ((a + turn).rem_euclid(360.0) / 360.0, stops)
        }
        _ => return 0,
    };
    let t = match repeat {
        0 if !(0.0..=1.0).contains(&t) => return 0,
        1 => t.rem_euclid(1.0),
        3 => {
            let m = t.rem_euclid(2.0);
            if m > 1.0 { 2.0 - m } else { m }
        }
        _ => t,
    };
    let i = stops.partition_point(|s| s.0 <= t);
    let c = match (i.checked_sub(1).map(|i| &stops[i]), stops.get(i)) {
        (Some(a), Some(b)) => {
            let k = (t - a.0) / (b.0 - a.0);
            [0, 1, 2, 3].map(|n| a.1[n] + (b.1[n] - a.1[n]) * k)
        }
        (Some(a), None) | (None, Some(a)) => a.1,
        _ => return 0,
    };
    let b = |v: f64| (v * 255.0 + 0.5) as u32;
    b(c[3]) << 24 | b(c[0] * c[3]) << 16 | b(c[1] * c[3]) << 8 | b(c[2] * c[3])
}

/// A colour of the wire (16 bits each, red first), already multiplied by its alpha.
fn wire_colour(r: &mut Rd) -> R<u32> {
    let (a, b, c, d) = (r.u16()? as u32, r.u16()? as u32, r.u16()? as u32, r.u16()? as u32);
    Ok((d >> 8) << 24 | (a >> 8) << 16 | b >> 8 << 8 | c >> 8)
}

// ---------------------------------------------------------------------- shapes with soft edges

/// How much of each pixel of a band is covered, gathered from many shapes.
struct Cover {
    r: Rect,
    part: Vec<i32>,
    run: Vec<i32>,
}

/// Lines looked at in each row of pixels.
const FINE: i32 = 16;

impl Cover {
    fn new(r: Rect) -> Cover {
        let n = (r.w() + 2) as usize * r.h() as usize;
        Cover { r, part: vec![0; n], run: vec![0; n] }
    }

    /// One fine line of row `y` covered from `a` to `b`.
    fn span(&mut self, y: i32, a: f64, b: f64) {
        let (lo, hi) = (self.r.x0 as f64, self.r.x1 as f64);
        let a = ((a.clamp(lo, hi) - lo) * 256.0) as i32;
        let b = ((b.clamp(lo, hi) - lo) * 256.0) as i32;
        if b <= a {
            return;
        }
        let row = (y - self.r.y0) as usize * (self.r.w() + 2) as usize;
        let (i, j) = ((a >> 8) as usize + row, (b >> 8) as usize + row);
        if i == j {
            self.part[i] += b - a;
            return;
        }
        self.part[i] += 256 - (a & 255);
        self.run[i + 1] += 256;
        self.run[j] -= 256;
        self.part[j] += b & 255;
    }

    /// Between two lines (each by two points) from `top` to `bottom`.
    fn between(&mut self, top: f64, bottom: f64, l: [(f64, f64); 2], r: [(f64, f64); 2]) {
        let x = |l: &[(f64, f64); 2], y: f64| {
            let dy = l[1].1 - l[0].1;
            if dy == 0.0 { l[0].0 } else { l[0].0 + (l[1].0 - l[0].0) * (y - l[0].1) / dy }
        };
        let f = FINE as f64;
        let from = ((top * f - 0.5).ceil().max((self.r.y0 * FINE) as f64)) as i32;
        let to = ((bottom * f - 0.5).ceil().min((self.r.y1 * FINE) as f64)) as i32;
        for k in from..to {
            let y = (k as f64 + 0.5) / f;
            self.span(k.div_euclid(FINE), x(&l, y), x(&r, y));
        }
    }

    fn triangle(&mut self, mut p: [(f64, f64); 3]) {
        p.sort_by(|a, b| a.1.total_cmp(&b.1));
        let [a, b, c] = p;
        // where the long side is at the middle point's height
        let at = if c.1 == a.1 { a.0 } else { a.0 + (c.0 - a.0) * (b.1 - a.1) / (c.1 - a.1) };
        let (long, up, down) = ([a, c], [a, b], [b, c]);
        if b.0 < at {
            self.between(a.1, b.1, up, long);
            self.between(b.1, c.1, down, long);
        } else {
            self.between(a.1, b.1, long, up);
            self.between(b.1, c.1, long, down);
        }
    }

    fn mask(self, sharp: bool) -> Buf {
        let mut b = Buf::new(self.r.w(), self.r.h(), 8);
        let wide = (self.r.w() + 2) as usize;
        for (y, out) in b.px.chunks_exact_mut(self.r.w().max(1) as usize).enumerate() {
            let (part, run) = (&self.part[y * wide..], &self.run[y * wide..]);
            let mut sum = 0;
            for ((o, p), r) in out.iter_mut().zip(part).zip(run) {
                sum += r;
                let c = (sum + p).clamp(0, FINE * 256) as u32;
                *o = if sharp { if c * 2 >= FINE as u32 * 256 { 255 } else { 0 } } else { (c * 255 + FINE as u32 * 128) / (FINE as u32 * 256) };
            }
        }
        b
    }
}

enum Shape {
    Trap { top: f64, bottom: f64, l: [(f64, f64); 2], r: [(f64, f64); 2] },
    Three([(f64, f64); 3]),
}

impl Shape {
    fn rows(&self) -> (f64, f64) {
        match self {
            Shape::Trap { top, bottom, .. } => (*top, *bottom),
            Shape::Three(p) => (p.iter().fold(f64::MAX, |a, p| a.min(p.1)), p.iter().fold(f64::MIN, |a, p| a.max(p.1))),
        }
    }
    /// Its place, a little more rather than less.
    fn bounds(&self) -> Rect {
        let (t, b) = self.rows();
        let xs: Vec<f64> = match self {
            Shape::Trap { l, r, .. } => {
                let x = |l: &[(f64, f64); 2], y: f64| if l[1].1 == l[0].1 { l[0].0 } else { l[0].0 + (l[1].0 - l[0].0) * (y - l[0].1) / (l[1].1 - l[0].1) };
                vec![x(l, t), x(l, b), x(r, t), x(r, b)]
            }
            Shape::Three(p) => p.iter().map(|p| p.0).collect(),
        };
        let (lo, hi) = (xs.iter().copied().fold(f64::MAX, f64::min), xs.iter().copied().fold(f64::MIN, f64::max));
        let i = |v: f64| v.clamp(-1e6, 1e6) as i32;
        Rect { x0: i(lo.floor()), y0: i(t.floor()), x1: i(hi.ceil()) + 1, y1: i(b.ceil()) }
    }
    fn draw(&self, c: &mut Cover) {
        match self {
            Shape::Trap { top, bottom, l, r } => c.between(*top, *bottom, *l, *r),
            Shape::Three(p) => c.triangle(*p),
        }
    }
}

// ---------------------------------------------------------------------- requests

/// What an operation puts where.
struct Put {
    op: u8,
    dst: u32,
    src: u32,
    /// Added to a place on the target to get the source's.
    s: (i32, i32),
}

impl Server {
    fn picture(&self, id: u32) -> R<&Picture> {
        match self.res.get(&id) {
            Some(Res::Picture(p)) => Ok(p),
            _ => bad(ERROR + 1, id),
        }
    }

    pub fn picture_clip(&self, id: u32) -> R<Option<Rc<Region>>> {
        Ok(self.picture(id)?.clip.clone())
    }

    pub fn set_picture_clip(&mut self, id: u32, v: Option<Rc<Region>>, x: i32, y: i32) -> R {
        match self.res.get_mut(&id) {
            Some(Res::Picture(p)) => {
                (p.clip, p.clip_org) = (v, (x, y));
                Ok(())
            }
            _ => bad(ERROR + 1, id),
        }
    }

    fn picture_target(&self, id: u32) -> R<(Target, u32)> {
        let p = self.picture(id)?;
        let (mut t, d) = match &p.paint {
            Paint::Window(w) => (self.target(*w, p.inferiors)?, *w),
            Paint::Pixmap(d, pic) => {
                let r = pic.borrow().rect();
                (Target { pic: pic.clone(), ox: 0, oy: 0, clip: Region::rect(r), depth: p.depth, win: 0, top: 0, w: r.x1, h: r.y1 }, *d)
            }
            _ => return bad(MATCH, id),
        };
        if let Some(c) = &p.clip {
            t.clip = t.clip.and(&c.moved(t.ox + p.clip_org.0, t.oy + p.clip_org.1));
        }
        Ok((t, d))
    }

    /// `f` given the picture ready to be read; one that is the target itself is read from a copy.
    fn fetch<T>(&self, id: u32, target: &Pix, f: impl FnOnce(&Fetch) -> T) -> R<T> {
        let p = self.picture(id)?;
        let ready = |from| Fetch { from, depth: p.depth, repeat: p.repeat, turned: p.turned, smooth: p.smooth };
        let (pic, ox, oy, w, h) = match &p.paint {
            Paint::Solid(c) => return Ok(f(&ready(From::Solid(*c)))),
            Paint::Window(d) => {
                let t = self.target(*d, true)?;
                (t.pic, t.ox, t.oy, t.w, t.h)
            }
            Paint::Pixmap(_, pic) => {
                let (w, h) = (pic.borrow().w, pic.borrow().h);
                (pic.clone(), 0, 0, w, h)
            }
            g => return Ok(f(&ready(From::Gradient(g)))),
        };
        let own = Rc::ptr_eq(&pic, target).then(|| pic.borrow().part(Rect::new(ox, oy, w, h)));
        if let Some(own) = own {
            return Ok(f(&ready(From::Pic { b: &own, ox: 0, oy: 0, w, h })));
        }
        let b = pic.borrow();
        // one pixel again and again is a colour
        if (w, h, p.repeat) == (1, 1, 1) && ox >= 0 && oy >= 0 && ox < b.w && oy < b.h {
            return Ok(f(&ready(From::Solid(colour(b.get(ox, oy), p.depth)))));
        }
        Ok(f(&ready(From::Pic { b: &b, ox, oy, w, h })))
    }

    /// The heart of it: `area` (on the target's picture) of the source, by the mask, put there.
    fn put(op: u8, src: &Fetch, s: (i32, i32), mask: Option<(&Fetch, (i32, i32), bool)>, t: &Target, area: Rect) {
        let mut to = t.pic.borrow_mut();
        let area = area.and(&to.rect());
        if area.empty() || op == 2 {
            return;
        }
        let n = area.w() as usize;
        let (mut row, mut cover, mut over) = (vec![0u32; n], vec![0u32; if mask.is_some() { n } else { 0 }], vec![0u32; n]);
        let depth = t.depth;
        // a single opaque colour, or one colour for every row, is fetched once
        let one = matches!(src.from, From::Solid(_));
        if one {
            src.row(0, 0, &mut row);
        }
        let plain = one.then(|| row[0]);
        for r in t.clip.near(area.y0, area.y1) {
            let r = r.and(&area);
            if r.empty() {
                continue;
            }
            let n = r.w() as usize;
            for y in r.y0..r.y1 {
                if !one {
                    src.row(r.x0 + s.0, y + s.1, &mut row[..n]);
                }
                let d = to.row_mut(y, r.x0, r.x1);
                let Some((m, ms, by_colour)) = &mask else {
                    if depth == 32 {
                        combine(op, &row[..n], None, d);
                    } else if op == 3 && matches!(depth, 24 | 15 | 16) {
                        // the alpha that comes out is not kept: what it was does not matter
                        self::over(d, &row[..n]);
                        d.iter_mut().for_each(|d| *d &= 0xff_ffff);
                    } else {
                        let over = &mut over[..n];
                        over.iter_mut().zip(d.iter()).for_each(|(o, d)| *o = colour(*d, depth));
                        combine(op, &row[..n], None, over);
                        d.iter_mut().zip(over.iter()).for_each(|(d, o)| *d = pixel(*o, depth));
                    }
                    continue;
                };
                let cover = &mut cover[..n];
                m.row(r.x0 + ms.0, y + ms.1, cover);
                if *by_colour {
                    let over = &mut over[..n];
                    over.iter_mut().zip(d.iter()).for_each(|(o, d)| *o = colour(*d, depth));
                    combine(op, &row[..n], Some(cover), over);
                    d.iter_mut().zip(over.iter()).for_each(|(d, o)| *d = pixel(*o, depth));
                    continue;
                }
                if let (Some(c), 3) = (plain, op) {
                    // a colour through a mask: what text is
                    for (d, m) in d.iter_mut().zip(cover.iter()) {
                        let m = m >> 24;
                        if m == 0 {
                            continue;
                        }
                        let c = if m == 255 { c } else { mul(c, m) };
                        *d = pixel(if c >> 24 == 255 { c } else { add(c, mul(colour(*d, depth), 255 - (c >> 24))) }, depth);
                    }
                    continue;
                }
                cover.iter_mut().zip(&row[..n]).for_each(|(m, s)| *m = mul(*s, *m >> 24));
                let over = &mut over[..n];
                over.iter_mut().zip(d.iter()).for_each(|(o, d)| *o = colour(*d, depth));
                combine(op, cover, None, over);
                d.iter_mut().zip(over.iter()).for_each(|(d, o)| *d = pixel(*o, depth));
            }
        }
    }

    /// Shapes drawn: together as one mask, or each by itself when no mask is asked for.
    fn shapes(&mut self, p: Put, format: u32, v: &[Shape]) -> R {
        let (t, d) = self.picture_target(p.dst)?;
        self.picture(p.src)?;
        let all = v.iter().fold(Rect::default(), |a, s| a.or(&s.bounds())).moved(t.ox, t.oy);
        // outside the shapes nothing is drawn, but where an operator clears it by the whole target
        let area = if bounded(p.op) || format == 0 { all.and(&t.clip.bounds()) } else { t.clip.bounds() };
        if area.empty() {
            return Ok(());
        }
        let sharp = format == A1;
        self.fetch(p.src, &t.pic, |src| {
            let mut y = area.y0;
            while y < area.y1 {
                let band = Rect { y0: y, y1: (y + BAND).min(area.y1), ..area };
                let here = band.moved(-t.ox, -t.oy);
                let draw = |v: &[&Shape], here: Rect| {
                    let mut c = Cover::new(here);
                    v.iter().for_each(|s| s.draw(&mut c));
                    let m = c.mask(sharp);
                    let (w, h) = (m.w, m.h);
                    let m = Fetch { from: From::Pic { b: &m, ox: 0, oy: 0, w, h }, depth: 8, repeat: 0, turned: None, smooth: false };
                    Self::put(p.op, src, p.s, Some((&m, (-t.ox - here.x0, -t.oy - here.y0), false)), &t, here.moved(t.ox, t.oy));
                };
                let in_band: Vec<&Shape> = v.iter().filter(|s| s.rows().0 < here.y1 as f64 && s.rows().1 > here.y0 as f64).collect();
                if format == 0 {
                    for s in in_band {
                        let b = s.bounds().and(&here);
                        if !b.empty() {
                            draw(&[s], b);
                        }
                    }
                } else {
                    draw(&in_band, here);
                }
                y += BAND;
            }
        })?;
        self.drawn(d, &t, area);
        Ok(())
    }

    fn picture_list(&self, p: &mut Picture, r: &mut Rd) -> R {
        let bits = r.u32()?;
        if r.left() != bits.count_ones() as usize * 4 || bits >> 13 != 0 {
            return bad(if bits >> 13 != 0 { VALUE } else { LENGTH }, bits);
        }
        for i in (0..13).filter(|i| bits & 1 << i != 0) {
            let v = r.u32()?;
            match i {
                0 if v > 3 => return bad(VALUE, v),
                0 => p.repeat = v as u8,
                4 => p.clip_org.0 = v as i16 as i32,
                5 => p.clip_org.1 = v as i16 as i32,
                6 if v == 0 => p.clip = None,
                6 => {
                    let m = self.pixmap(v)?;
                    if m.borrow().depth != 1 {
                        return bad(MATCH, v);
                    }
                    p.clip = Some(Rc::new(crate::gc::bits(&m.borrow())));
                }
                8 => p.inferiors = v == 1,
                12 => p.by_colour = v != 0,
                // an alpha map, exposures, how edges and dithers are done: nothing here hangs on them
                _ => {}
            }
        }
        Ok(())
    }

    fn new_paint(&mut self, id: u32, paint: Paint) {
        let p = Picture { paint, depth: 32, repeat: 0, clip: None, clip_org: (0, 0), inferiors: false, by_colour: false, turned: None, smooth: false };
        self.add(id, Res::Picture(Box::new(p)));
    }

    fn stops(r: &mut Rd) -> R<Stops> {
        let n = r.u32()?;
        if n == 0 || n > MOST_STOPS {
            return bad(VALUE, n);
        }
        let at: Vec<f64> = (0..n).map(|_| r.i32().map(fixed)).collect::<R<_>>()?;
        let mut v: Stops = vec![];
        for a in at {
            let mut c = [0.0; 4];
            for c in &mut c {
                *c = r.u16()? as f64 / 65535.0;
            }
            // in order, whatever was sent
            let a = v.last().map_or(a, |l| a.max(l.0)).clamp(0.0, 1.0);
            v.push((a, c));
        }
        Ok(v)
    }

    fn glyphs(&self, id: u32) -> R<Rc<RefCell<GlyphSet>>> {
        match self.res.get(&id) {
            Some(Res::Glyphs(g)) => Ok(g.clone()),
            _ => bad(ERROR + 3, id),
        }
    }

    pub fn render(&mut self, c: usize, op: u8, mut r: Rd) -> R {
        let how = |r: &mut Rd| -> R<u8> {
            let op = r.u8()?;
            r.skip(3)?;
            if known(op) { Ok(op) } else { bad(ERROR + 2, op as u32) }
        };
        let format = |f: u32, none: bool| match f {
            A1 => Ok(1),
            A8 => Ok(8),
            RGB24 => Ok(24),
            ARGB32 => Ok(32),
            0 if none => Ok(0),
            f => bad(ERROR, f),
        };
        match op {
            0 => {
                let v = (r.u32()?, r.u32()?).min((0, 10));
                self.reply(c, 0, Wr::default().u32(v.0).u32(v.1));
            }
            1 => {
                let one = |w: Wr, id: u32, depth: u8, m: [u16; 8], map: u32| m.iter().fold(w.u32(id).u8(1).u8(depth).u16(0), |w, m| w.u16(*m)).u32(map);
                let b = Wr::default().u32(4).u32(1).u32(4).u32(2).u32(1).u32(0);
                let b = one(b, A1, 1, [0, 0, 0, 0, 0, 0, 0, 1], 0);
                let b = one(b, A8, 8, [0, 0, 0, 0, 0, 0, 0, 255], 0);
                let b = one(b, RGB24, 24, [16, 255, 8, 255, 0, 255, 0, 0], 0);
                let b = one(b, ARGB32, 32, [16, 255, 8, 255, 0, 255, 24, 255], 0);
                let b = b.u32(4).u32(RGB24);
                let b = b.u8(24).u8(0).u16(1).u32(0).u32(VIS24).u32(RGB24).u8(32).u8(0).u16(1).u32(0).u32(VIS32).u32(ARGB32);
                self.reply(c, 0, b.u8(1).u8(0).u16(0).u32(0).u8(8).u8(0).u16(0).u32(0).u32(0));
            }
            2 => {
                format(r.u32()?, false)?;
                return bad(MATCH, 0);
            }
            4 => {
                let (id, d, f) = (self.new_id(c, r.u32()?)?, r.u32()?, r.u32()?);
                let depth = format(f, false)?;
                let paint = match self.windows.get(&d) {
                    Some(w) if w.input_only || w.depth != depth => return bad(MATCH, d),
                    Some(_) => Paint::Window(d),
                    None => {
                        let Some(Res::Pixmap(p)) = self.res.get(&d) else { return bad(DRAWABLE, d) };
                        if p.borrow().depth != depth {
                            return bad(MATCH, d);
                        }
                        Paint::Pixmap(d, p.clone())
                    }
                };
                let mut p = Picture { paint, depth, repeat: 0, clip: None, clip_org: (0, 0), inferiors: false, by_colour: false, turned: None, smooth: false };
                self.picture_list(&mut p, &mut r)?;
                self.add(id, Res::Picture(Box::new(p)));
            }
            5 => {
                let id = r.u32()?;
                self.picture(id)?;
                let Some(Res::Picture(mut p)) = self.res.remove(&id) else { return Ok(()) };
                let done = self.picture_list(&mut p, &mut r);
                self.res.insert(id, Res::Picture(p));
                done?;
            }
            6 => {
                let (id, x, y) = (r.u32()?, r.i16()?, r.i16()?);
                let v = Self::rects_region(&mut r)?;
                self.set_picture_clip(id, Some(Rc::new(v)), x, y)?;
            }
            7 => {
                let id = r.u32()?;
                self.picture(id)?;
                self.free(id);
            }
            8 => {
                let op = how(&mut r)?;
                let (src, mask, dst) = (r.u32()?, r.u32()?, r.u32()?);
                let (sx, sy, mx, my, dx, dy) = (r.i16()?, r.i16()?, r.i16()?, r.i16()?, r.i16()?, r.i16()?);
                let (w, h) = (r.u16()? as i32, r.u16()? as i32);
                let (t, d) = self.picture_target(dst)?;
                let at = (dx + t.ox, dy + t.oy);
                let area = Rect::new(at.0, at.1, w, h);
                let by_colour = if mask == 0 { false } else { self.picture(mask)?.by_colour };
                self.fetch(src, &t.pic, |s| {
                    if mask == 0 {
                        Self::put(op, s, (sx - at.0, sy - at.1), None, &t, area);
                        return Ok(());
                    }
                    self.fetch(mask, &t.pic, |m| Self::put(op, s, (sx - at.0, sy - at.1), Some((m, (mx - at.0, my - at.1), by_colour)), &t, area))
                })??;
                self.drawn(d, &t, area);
            }
            10..=13 => {
                let (op_, src, dst, f, sx, sy) = (how(&mut r)?, r.u32()?, r.u32()?, r.u32()?, r.i16()?, r.i16()?);
                format(f, true)?;
                let mut v = vec![];
                let point = |r: &mut Rd| -> R<(f64, f64)> { Ok((fixed(r.i32()?), fixed(r.i32()?))) };
                let first;
                if op == 10 {
                    let mut start = None;
                    while r.left() > 0 {
                        let (top, bottom) = (fixed(r.i32()?), fixed(r.i32()?));
                        let (l, rt) = ([point(&mut r)?, point(&mut r)?], [point(&mut r)?, point(&mut r)?]);
                        start.get_or_insert(l[0]);
                        // one that is no trapezoid is passed over
                        if bottom > top && l[0].1 != l[1].1 && rt[0].1 != rt[1].1 {
                            v.push(Shape::Trap { top, bottom, l, r: rt });
                        }
                    }
                    first = start;
                } else {
                    let mut p = vec![];
                    while r.left() > 0 {
                        p.push(point(&mut r)?);
                    }
                    first = p.first().copied();
                    match op {
                        11 if p.len() % 3 != 0 => return bad(LENGTH, 0),
                        11 => v.extend(p.chunks_exact(3).map(|p| Shape::Three([p[0], p[1], p[2]]))),
                        12 => v.extend(p.windows(3).map(|p| Shape::Three([p[0], p[1], p[2]]))),
                        _ if p.len() > 2 => v.extend(p[1..].windows(2).map(|q| Shape::Three([p[0], q[0], q[1]]))),
                        _ => {}
                    }
                }
                let Some(f0) = first.filter(|_| !v.is_empty()) else {
                    self.picture_target(dst)?;
                    self.picture(src)?;
                    return Ok(());
                };
                let (t, _) = self.picture_target(dst)?;
                // the source lies by the first point of the first shape
                let s = (sx - f0.0.floor() as i32 - t.ox, sy - f0.1.floor() as i32 - t.oy);
                self.shapes(Put { op: op_, dst, src, s }, f, &v)?;
            }
            17 => {
                let (id, f) = (self.new_id(c, r.u32()?)?, r.u32()?);
                let depth = format(f, false)?;
                self.add(id, Res::Glyphs(Rc::new(RefCell::new(GlyphSet { depth, glyphs: HashMap::new() }))));
            }
            18 => {
                let (id, from) = (self.new_id(c, r.u32()?)?, r.u32()?);
                let g = self.glyphs(from)?;
                self.add(id, Res::Glyphs(g));
            }
            19 => {
                let id = r.u32()?;
                self.glyphs(id)?;
                self.free(id);
            }
            20 => self.add_glyphs(c, r)?,
            22 => {
                let g = self.glyphs(r.u32()?)?;
                for id in r.u32s()? {
                    g.borrow_mut().glyphs.remove(&id);
                }
            }
            23..=25 => {
                let (o, src, dst, f, set, sx, sy) = (how(&mut r)?, r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.i16()?, r.i16()?);
                format(f, true)?;
                self.put_glyphs(1 << (op - 23), Put { op: o, dst, src, s: (sx, sy) }, f, set, r)?;
            }
            26 => {
                let (op, dst) = (how(&mut r)?, r.u32()?);
                let colour = wire_colour(&mut r)?;
                let v = r.rects()?;
                let (t, d) = self.picture_target(dst)?;
                let src = Fetch { from: From::Solid(colour), depth: 32, repeat: 1, turned: None, smooth: false };
                let mut all = Rect::default();
                for (x, y, w, h) in v {
                    let a = Rect::new(x + t.ox, y + t.oy, w, h);
                    Self::put(op, &src, (0, 0), None, &t, a);
                    all = all.or(&a.and(&t.clip.bounds()));
                }
                self.drawn(d, &t, all);
            }
            27 => {
                let (id, p, x, y) = (self.new_id(c, r.u32()?)?, r.u32()?, r.u16()? as i32, r.u16()? as i32);
                let (t, _) = self.picture_target(p)?;
                let mut b = t.pic.borrow().part(Rect::new(t.ox, t.oy, t.w.min(256), t.h.min(256)));
                if x >= t.w.max(1) || y >= t.h.max(1) {
                    return bad(MATCH, p);
                }
                b.px.iter_mut().for_each(|v| *v = colour(*v, t.depth));
                self.cursor_picture(id, &b, x, y);
            }
            28 => {
                let id = r.u32()?;
                let mut m = [0.0; 9];
                for m in &mut m {
                    *m = fixed(r.i32()?);
                }
                let det = m[0] * (m[4] * m[8] - m[5] * m[7]) - m[1] * (m[3] * m[8] - m[5] * m[6]) + m[2] * (m[3] * m[7] - m[4] * m[6]);
                if det == 0.0 || m[8] == 0.0 {
                    return bad(VALUE, id);
                }
                self.picture(id)?;
                if let Some(Res::Picture(p)) = self.res.get_mut(&id) {
                    p.turned = (m != [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]).then_some(m);
                }
            }
            29 => {
                let names = ["nearest", "bilinear", "fast", "good", "best"];
                let b = [0xffffu16, 0xffff, 0, 1, 1].iter().fold(Wr::default().u32(5).u32(5).zeros(16), |b, a| b.u16(*a));
                self.reply(c, 0, names.iter().fold(b, |b, n| b.u8(n.len() as u8).bytes(n.as_bytes())));
            }
            30 => {
                let (id, n) = (r.u32()?, r.u16()? as usize);
                r.skip(2)?;
                let smooth = match r.padded(n)? {
                    b"nearest" | b"fast" => false,
                    b"bilinear" | b"good" | b"best" => true,
                    _ => return bad(NAME, id),
                };
                self.picture(id)?;
                if let Some(Res::Picture(p)) = self.res.get_mut(&id) {
                    p.smooth = smooth;
                }
            }
            31 => {
                let id = self.new_id(c, r.u32()?)?;
                let mut v = vec![];
                while r.left() > 0 && v.len() < 1024 {
                    let (k, ms) = (self.cursor_of(r.u32()?)?, r.u32()?);
                    if matches!(k.look, Look::Moving(_)) {
                        return bad(MATCH, id);
                    }
                    v.push((k, ms.max(10)));
                }
                if v.is_empty() {
                    return bad(VALUE, id);
                }
                self.add_cursor(id, Look::Moving(v));
            }
            32 => self.add_traps(r)?,
            33 => {
                let id = self.new_id(c, r.u32()?)?;
                let v = wire_colour(&mut r)?;
                self.new_paint(id, Paint::Solid(v));
            }
            34..=36 => {
                let id = self.new_id(c, r.u32()?)?;
                let mut f = || r.i32().map(fixed);
                let paint = match op {
                    34 => {
                        let (p, q) = ((f()?, f()?), (f()?, f()?));
                        Paint::Linear { p, d: (q.0 - p.0, q.1 - p.1), stops: Self::stops(&mut r)? }
                    }
                    35 => {
                        let (a, b, ra, rb) = ((f()?, f()?), (f()?, f()?), f()?, f()?);
                        Paint::Radial { a: (a.0, a.1, ra), b: (b.0, b.1, rb), stops: Self::stops(&mut r)? }
                    }
                    _ => {
                        let (p, turn) = ((f()?, f()?), f()?);
                        Paint::Conical { c: p, turn, stops: Self::stops(&mut r)? }
                    }
                };
                self.new_paint(id, paint);
            }
            _ => return bad(REQUEST, 0),
        }
        Ok(())
    }

    fn add_traps(&mut self, mut r: Rd) -> R {
        let (dst, ox, oy) = (r.u32()?, r.i16()? as f64, r.i16()? as f64);
        let (t, d) = self.picture_target(dst)?;
        let mut v = vec![];
        while r.left() > 0 {
            let mut f = || r.i32().map(fixed);
            let (tl, tr, ty, bl, br, by) = (f()? + ox, f()? + ox, f()? + oy, f()? + ox, f()? + ox, f()? + oy);
            if by > ty {
                v.push(Shape::Trap { top: ty, bottom: by, l: [(tl, ty), (bl, by)], r: [(tr, ty), (br, by)] });
            }
        }
        let all = v.iter().fold(Rect::default(), |a, s| a.or(&s.bounds())).and(&t.clip.bounds());
        let white = Fetch { from: From::Solid(u32::MAX), depth: 32, repeat: 1, turned: None, smooth: false };
        let mut y = all.y0;
        while y < all.y1 {
            let band = Rect { y0: y, y1: (y + BAND).min(all.y1), ..all };
            let mut k = Cover::new(band);
            v.iter().for_each(|s| s.draw(&mut k));
            let m = k.mask(false);
            let m = Fetch { from: From::Pic { b: &m, ox: 0, oy: 0, w: m.w, h: m.h }, depth: 8, repeat: 0, turned: None, smooth: false };
            Self::put(12, &white, (0, 0), Some((&m, (-band.x0, -band.y0), false)), &t, band);
            y += BAND;
        }
        self.drawn(d, &t, all);
        Ok(())
    }

    fn add_glyphs(&mut self, c: usize, mut r: Rd) -> R {
        let (id, n) = (r.u32()?, r.u32()? as usize);
        let g = self.glyphs(id)?;
        if n > r.left() / 16 {
            return bad(LENGTH, 0);
        }
        let ids: Vec<u32> = (0..n).map(|_| r.u32()).collect::<R<_>>()?;
        let mut info = vec![];
        for _ in 0..n {
            info.push((r.u16()? as i32, r.u16()? as i32, r.i16()?, r.i16()?, r.i16()?, r.i16()?));
        }
        let depth = g.borrow().depth;
        for (id, (w, h, x, y, ox, oy)) in ids.into_iter().zip(info) {
            let line = if depth == 1 { (w as usize).div_ceil(32) * 4 } else { Self::line(w, depth) };
            let mut pic = Self::unpack(r.take(line * h as usize)?, w, h, depth, 2, 0)?;
            pic.charge = self.charge(c, pic.px.len() as u64 * 4 + 128)?;
            g.borrow_mut().glyphs.insert(id, Rc::new(Glyph { pic, x, y, off: (ox, oy) }));
        }
        Ok(())
    }

    fn put_glyphs(&mut self, size: usize, p: Put, format: u32, set: u32, mut r: Rd) -> R {
        let (t, d) = self.picture_target(p.dst)?;
        self.picture(p.src)?;
        let mut set = self.glyphs(set)?;
        // every glyph, and where it goes on the target's picture
        let mut v: Vec<(Rc<Glyph>, i32, i32)> = vec![];
        let (mut x, mut y) = (t.ox, t.oy);
        let mut first = None;
        let clip = t.clip.bounds();
        let mut all = Rect::default();
        while r.left() >= 4 {
            let n = r.u8()? as usize;
            r.skip(3)?;
            if n == 255 {
                r.skip(4)?;
                set = self.glyphs(r.u32()?)?;
                continue;
            }
            let (dx, dy) = (r.i16()?, r.i16()?);
            (x, y) = ((x + dx).clamp(-1 << 24, 1 << 24), (y + dy).clamp(-1 << 24, 1 << 24));
            first.get_or_insert((x, y));
            let b = r.padded(n * size)?;
            let g = set.borrow();
            for b in b.chunks_exact(size) {
                let id = b.iter().rev().fold(0u32, |a, b| a << 8 | *b as u32);
                // one that is not there is passed over
                let Some(g) = g.glyphs.get(&id) else { continue };
                let a = Rect::new(x - g.x, y - g.y, g.pic.w, g.pic.h).and(&clip);
                if !a.empty() {
                    all = all.or(&a);
                    v.push((g.clone(), x - g.x, y - g.y));
                }
                (x, y) = ((x + g.off.0).clamp(-1 << 24, 1 << 24), (y + g.off.1).clamp(-1 << 24, 1 << 24));
            }
        }
        let Some(f0) = first else { return Ok(()) };
        let s = (p.s.0 - f0.0, p.s.1 - f0.1);
        let area = if bounded(p.op) || format == 0 { all } else { clip };
        if area.empty() {
            return Ok(());
        }
        // glyphs that do not lie on one another give the same drawn one by one as by one mask, and
        // that is the quick way; so do any with no mask asked for
        let apart = bounded(p.op) && {
            let mut last = i32::MIN;
            v.iter().all(|(g, x, _)| {
                let ok = *x >= last;
                last = x + g.pic.w;
                ok
            })
        };
        let by_colour = |g: &Glyph| g.pic.depth == 32;
        let of = |g: &'_ Glyph| (g.pic.w, g.pic.h, g.pic.depth);
        self.fetch(p.src, &t.pic, |src| {
            if format == 0 || apart {
                for (g, x, y) in &v {
                    let (w, h, depth) = of(g);
                    let m = Fetch { from: From::Pic { b: &g.pic, ox: 0, oy: 0, w, h }, depth, repeat: 0, turned: None, smooth: false };
                    Self::put(p.op, src, s, Some((&m, (-x, -y), by_colour(g))), &t, Rect::new(*x, *y, w, h));
                }
                return;
            }
            let white = Fetch { from: From::Solid(u32::MAX), depth: 32, repeat: 1, turned: None, smooth: false };
            let mut y0 = area.y0;
            while y0 < area.y1 {
                let band = Rect { y0, y1: (y0 + BAND).min(area.y1), ..area };
                let pic = Rc::new(RefCell::new(Buf::new(band.w(), band.h(), 32)));
                let on = Target { pic: pic.clone(), ox: 0, oy: 0, clip: Region::rect(Rect::new(0, 0, band.w(), band.h())), depth: 32, win: 0, top: 0, w: band.w(), h: band.h() };
                let mut colours = false;
                for (g, x, y) in &v {
                    let (w, h, depth) = of(g);
                    let (x, y) = (x - band.x0, y - band.y0);
                    colours |= by_colour(g);
                    let m = Fetch { from: From::Pic { b: &g.pic, ox: 0, oy: 0, w, h }, depth, repeat: 0, turned: None, smooth: false };
                    Self::put(12, &white, (0, 0), Some((&m, (-x, -y), by_colour(g))), &on, Rect::new(x, y, w, h));
                }
                let b = pic.borrow();
                let m = Fetch { from: From::Pic { b: &b, ox: 0, oy: 0, w: b.w, h: b.h }, depth: 32, repeat: 0, turned: None, smooth: false };
                Self::put(p.op, src, s, Some((&m, (-band.x0, -band.y0), colours)), &t, band);
                y0 += BAND;
            }
        })?;
        self.drawn(d, &t, area);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        assert_eq!((mul(0xffffffff, 128), mul(0x80402010, 255), mul(0xffffffff, 0)), (0x80808080, 0x80402010, 0));
        assert_eq!(add(0xff80_01f0, 0x0180_0220), 0xffff_03ff);
        for a in [0u32, 1, 100, 254, 255] {
            for c in 0..256u32 {
                let want = (c * a + 127) / 255;
                assert!(mul(c * 0x0101_0101, a) & 0xff == want && mul4(c, a) == want, "{c} {a}");
            }
        }
        let on = |op: u8, s: u32, d: u32| {
            let mut v = [d];
            combine(op, &[s], None, &mut v);
            v[0]
        };
        // half red over opaque blue, in, out, atop, xor
        let (red, blue) = (0x8080_0000, 0xff00_00ff);
        assert_eq!((on(3, red, blue), on(5, red, blue), on(7, red, blue), on(9, red, blue), on(11, red, blue)), (0xff80_007f, 0x8080_0000, 0, 0xff80_007f, 0x7f00_007f));
        // each colour's own mask
        let mut v = [0xffff_ffff];
        combine(3, &[0xff00_0000], Some(&[0xffff_8000]), &mut v);
        assert_eq!(v[0], 0xff00_7fff);
    }

    #[test]
    fn laid_over() {
        let mut v = 1u32;
        let mut next = || {
            v = v.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            v ^ v >> 13
        };
        for n in [0, 1, 3, 4, 7, 64, 101] {
            let s: Vec<u32> = (0..n).map(|i| match i / 4 % 4 { 0 => 0, 1 => next() | 0xff00_0000, _ => next() }).collect();
            let mut d: Vec<u32> = (0..n).map(|_| next()).collect();
            let want: Vec<u32> = d.iter().zip(&s).map(|(d, s)| add(*s, mul(*d, 255 - (s >> 24)))).collect();
            over(&mut d, &s);
            assert_eq!(d, want);
        }
    }

    /// Its speed: `cargo test --release -p phai-xserver over_speed -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measure"]
    fn over_speed() {
        let s = vec![0x8020_1040u32; 250_000];
        let mut d = vec![0xff40_3020u32; 250_000];
        let t = std::time::Instant::now();
        for _ in 0..200 {
            over(&mut d, std::hint::black_box(&s));
        }
        println!("500 x 500 laid over in {:.0} us", t.elapsed().as_secs_f64() * 1e6 / 200.0);
    }

    #[test]
    fn covered() {
        // a square from 1.5 to 3.5: whole pixels inside, half ones at the sides, quarters at corners
        let mut c = Cover::new(Rect::new(0, 0, 5, 5));
        let s = Shape::Trap { top: 1.5, bottom: 3.5, l: [(1.5, 0.0), (1.5, 9.0)], r: [(3.5, 0.0), (3.5, 9.0)] };
        s.draw(&mut c);
        let m = c.mask(false);
        assert_eq!(m.row(1, 0, 5), [0, 64, 128, 64, 0]);
        assert_eq!(m.row(2, 0, 5), [0, 128, 255, 128, 0]);
        // two triangles that make a square leave no seam
        let mut c = Cover::new(Rect::new(0, 0, 8, 8));
        c.triangle([(0.0, 0.0), (8.0, 0.0), (8.0, 8.0)]);
        c.triangle([(0.0, 0.0), (0.0, 8.0), (8.0, 8.0)]);
        assert!(c.mask(false).px.iter().all(|p| *p >= 254));
    }
}
