//! Pictures and the core protocol's drawing on them: fills (solid, tiled, stippled) with the sixteen
//! functions and the plane mask, copies, thin and wide lines with dashes, joins and caps, arcs,
//! polygons. Every shape becomes rectangles of whole pixels first, each pixel once, so a function
//! such as xor is right; then the rectangles are filled inside the clip.
//!
//! A pixel is a `u32` whatever the depth: one kind of picture, at the cost of memory for small depths.
//! The shapes follow the protocol's rule (a pixel belongs to a shape when its centre, at whole
//! coordinates, is inside). Arcs are drawn from their outline cut into short lines, so a circle's
//! edge can differ by a pixel from X.Org's.

use crate::region::{Rect, Region};
use std::cell::Cell;
use std::rc::Rc;

/// What a client's memory is counted by: taken when made, given back when dropped.
#[derive(Debug)]
pub struct Charge(Rc<Cell<u64>>, u64);

impl Charge {
    /// None past `most`.
    pub fn new(c: &Rc<Cell<u64>>, n: u64, most: u64) -> Option<Charge> {
        let now = c.get().checked_add(n)?;
        if now > most {
            return None;
        }
        c.set(now);
        Some(Charge(c.clone(), n))
    }
}

impl Drop for Charge {
    fn drop(&mut self) {
        self.0.set(self.0.get().saturating_sub(self.1));
    }
}

/// A picture: a pixmap, or a top-level window with everything in it.
#[derive(Debug)]
pub struct Buf {
    pub w: i32,
    pub h: i32,
    pub depth: u8,
    pub px: Vec<u32>,
    pub charge: Option<Charge>,
}

pub fn depth_mask(depth: u8) -> u32 {
    if depth >= 32 {
        u32::MAX
    } else {
        (1 << depth) - 1
    }
}

impl Buf {
    pub fn new(w: i32, h: i32, depth: u8) -> Buf {
        let (w, h) = (w.max(0), h.max(0));
        Buf { w, h, depth, px: vec![0; w as usize * h as usize], charge: None }
    }
    pub fn rect(&self) -> Rect {
        Rect::new(0, 0, self.w, self.h)
    }
    pub fn get(&self, x: i32, y: i32) -> u32 {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return 0;
        }
        self.px[y as usize * self.w as usize + x as usize]
    }
    pub fn put(&mut self, x: i32, y: i32, v: u32) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[y as usize * self.w as usize + x as usize] = v;
        }
    }
    /// Row `y` from `x0` to `x1`, which must be inside.
    pub fn row(&self, y: i32, x0: i32, x1: i32) -> &[u32] {
        let o = y as usize * self.w as usize;
        &self.px[o + x0 as usize..o + x1 as usize]
    }
    pub fn row_mut(&mut self, y: i32, x0: i32, x1: i32) -> &mut [u32] {
        let o = y as usize * self.w as usize;
        &mut self.px[o + x0 as usize..o + x1 as usize]
    }
    /// A copy of the part `r`, clear where that is outside.
    pub fn part(&self, r: Rect) -> Buf {
        let mut b = Buf::new(r.w(), r.h(), self.depth);
        let i = r.and(&self.rect());
        if !i.empty() {
            for y in i.y0..i.y1 {
                b.row_mut(y - r.y0, i.x0 - r.x0, i.x1 - r.x0).copy_from_slice(self.row(y, i.x0, i.x1));
            }
        }
        b
    }
}

/// One of the sixteen functions (GXclear 0 .. GXset 15).
#[inline]
pub fn rop(f: u8, s: u32, d: u32) -> u32 {
    match f {
        0 => 0,
        1 => s & d,
        2 => s & !d,
        3 => s,
        4 => !s & d,
        5 => d,
        6 => s ^ d,
        7 => s | d,
        8 => !(s | d),
        9 => !(s ^ d),
        10 => !d,
        11 => s | !d,
        12 => !s,
        13 => !s | d,
        14 => !(s & d),
        _ => u32::MAX,
    }
}

/// Where a fill's pixels come from; `ox`, `oy`: where the tile or stipple begins on the picture.
pub enum Src<'a> {
    Solid(u32),
    Tile { p: &'a Buf, ox: i32, oy: i32 },
    /// Set bits in `fg`; the others in `bg`, or left alone.
    Stipple { p: &'a Buf, ox: i32, oy: i32, fg: u32, bg: Option<u32> },
}

pub struct Ink<'a> {
    pub src: Src<'a>,
    pub func: u8,
    pub planes: u32,
}

impl Ink<'_> {
    pub fn solid(v: u32) -> Ink<'static> {
        Ink { src: Src::Solid(v), func: 3, planes: u32::MAX }
    }
}

#[inline]
fn put(d: &mut u32, s: u32, func: u8, planes: u32) {
    *d = (*d & !planes) | (rop(func, s, *d) & planes);
}

/// `r` filled on `d` where `clip` lets it.
pub fn fill(d: &mut Buf, clip: &Region, r: Rect, ink: &Ink) {
    let r = r.and(&d.rect());
    if r.empty() {
        return;
    }
    let planes = ink.planes & depth_mask(d.depth);
    let whole = planes == depth_mask(d.depth);
    for c in clip.near(r.y0, r.y1) {
        let i = c.and(&r);
        if i.empty() {
            continue;
        }
        for y in i.y0..i.y1 {
            let row = d.row_mut(y, i.x0, i.x1);
            match &ink.src {
                Src::Solid(v) if whole && ink.func == 3 => row.fill(*v & planes),
                Src::Solid(v) => row.iter_mut().for_each(|p| put(p, *v, ink.func, planes)),
                Src::Tile { p, ox, oy } if p.w > 0 && p.h > 0 => {
                    let t = p.row((y - oy).rem_euclid(p.h), 0, p.w);
                    let mut k = (i.x0 - ox).rem_euclid(p.w) as usize;
                    for q in row {
                        put(q, t[k], ink.func, planes);
                        k += 1;
                        if k == t.len() {
                            k = 0;
                        }
                    }
                }
                Src::Stipple { p, ox, oy, fg, bg } if p.w > 0 && p.h > 0 => {
                    let t = p.row((y - oy).rem_euclid(p.h), 0, p.w);
                    let mut k = (i.x0 - ox).rem_euclid(p.w) as usize;
                    for q in row {
                        if t[k] & 1 != 0 {
                            put(q, *fg, ink.func, planes);
                        } else if let Some(b) = bg {
                            put(q, *b, ink.func, planes);
                        }
                        k += 1;
                        if k == t.len() {
                            k = 0;
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// `src`'s part at (sx, sy) put at `to` on `d` where `clip` lets it. What `src` has not is left alone.
pub fn copy(src: &Buf, sx: i32, sy: i32, d: &mut Buf, to: Rect, clip: &Region, func: u8, planes: u32) {
    let (ox, oy) = (to.x0 - sx, to.y0 - sy);
    let to = to.and(&d.rect()).and(&src.rect().moved(ox, oy));
    if to.empty() {
        return;
    }
    let planes = planes & depth_mask(d.depth);
    let plain = func == 3 && planes == depth_mask(d.depth) && src.depth == d.depth;
    for c in clip.near(to.y0, to.y1) {
        let i = c.and(&to);
        if i.empty() {
            continue;
        }
        for y in i.y0..i.y1 {
            let s = src.row(y - oy, i.x0 - ox, i.x1 - ox);
            let t = d.row_mut(y, i.x0, i.x1);
            if plain {
                t.copy_from_slice(s);
            } else {
                t.iter_mut().zip(s).for_each(|(p, s)| put(p, *s, func, planes));
            }
        }
    }
}

/// A part of `d` put elsewhere on it: the source read whole before anything is written, unless one
/// rectangle can be moved row by row.
pub fn copy_within(d: &mut Buf, sx: i32, sy: i32, to: Rect, clip: &Region, func: u8, planes: u32) {
    let (ox, oy) = (to.x0 - sx, to.y0 - sy);
    let to = to.and(&d.rect()).and(&d.rect().moved(ox, oy));
    if to.empty() || (ox, oy) == (0, 0) && func == 3 {
        return;
    }
    let mut parts = clip.near(to.y0, to.y1).iter().map(|c| c.and(&to)).filter(|c| !c.empty());
    if func == 3 && planes & depth_mask(d.depth) == depth_mask(d.depth) {
        if let (Some(one), None) = (parts.next(), parts.next()) {
            let w = d.w as usize;
            let n = one.w() as usize;
            let mut go = |y: i32| {
                let from = (y - oy) as usize * w + (one.x0 - ox) as usize;
                d.px.copy_within(from..from + n, y as usize * w + one.x0 as usize);
            };
            if oy > 0 {
                (one.y0..one.y1).rev().for_each(&mut go);
            } else {
                (one.y0..one.y1).for_each(&mut go);
            }
            return;
        }
    }
    let from = d.part(to.moved(-ox, -oy));
    copy(&from, 0, 0, d, to, clip, func, planes);
}

/// Runs of pixels gathered from many shapes, then each pixel once.
#[derive(Default)]
pub struct Spans(Vec<(i32, i32, i32)>);

impl Spans {
    fn push(&mut self, y: i32, x0: i32, x1: i32) {
        if x1 > x0 {
            self.0.push((y, x0, x1));
        }
    }
    pub fn rects(mut self) -> Vec<Rect> {
        self.0.sort_unstable();
        let mut out: Vec<Rect> = Vec::with_capacity(self.0.len());
        for (y, x0, x1) in self.0 {
            match out.last_mut() {
                Some(l) if l.y0 == y && x0 <= l.x1 => l.x1 = l.x1.max(x1),
                _ => out.push(Rect { x0, y0: y, x1, y1: y + 1 }),
            }
        }
        out
    }
}

type P = (f64, f64);

/// The pixels inside a closed outline, within `lim`.
pub fn polygon(pts: &[P], winding: bool, lim: Rect, out: &mut Spans) {
    if pts.len() < 2 || lim.empty() {
        return;
    }
    // (first row, row past the last, x at the first row, x a row, direction)
    let mut edges: Vec<(i32, i32, f64, f64, i32)> = vec![];
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        if !(a.0.is_finite() && a.1.is_finite() && b.0.is_finite() && b.1.is_finite()) || a.1 == b.1 {
            continue;
        }
        let (t, u, d) = if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) };
        let (y0, y1) = ((t.1.ceil() as i32).max(lim.y0), (u.1.ceil() as i32).min(lim.y1));
        if y1 <= y0 {
            continue;
        }
        let k = (u.0 - t.0) / (u.1 - t.1);
        edges.push((y0, y1, t.0 + (y0 as f64 - t.1) * k, k, d));
    }
    edges.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    let Some(mut y) = edges.last().map(|e| e.0) else { return };
    let mut on: Vec<(i32, f64, f64, i32)> = vec![];
    while !on.is_empty() || !edges.is_empty() {
        if on.is_empty() {
            y = y.max(edges.last().map_or(y, |e| e.0));
        }
        while edges.last().is_some_and(|e| e.0 <= y) {
            if let Some((_, y1, x, k, d)) = edges.pop() {
                on.push((y1, x, k, d));
            }
        }
        on.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
        let mut w = 0;
        let mut from = 0.0;
        for &(_, x, _, d) in &on {
            let was = if winding { w != 0 } else { w & 1 != 0 };
            w += if winding { d } else { 1 };
            let is = if winding { w != 0 } else { w & 1 != 0 };
            match (was, is) {
                (false, true) => from = x,
                (true, false) => out.push(y, (from.ceil() as i32).max(lim.x0), (x.ceil() as i32).min(lim.x1)),
                _ => {}
            }
        }
        y += 1;
        on.retain_mut(|e| {
            e.1 += e.2;
            e.0 > y
        });
    }
}

/// A line one pixel wide from `a` to `b`: each pixel given in turn, the last one only when `last`.
/// The parts beside `lim` are passed over without walking them: a program that draws a million
/// lines far outside its window holds nobody up. Gives how many pixels were passed over before
/// the first one and after the last (dashes go on through them).
fn thin(a: (i32, i32), b: (i32, i32), last: bool, lim: Rect, mut each: impl FnMut(i64, i32, i32)) -> i64 {
    let (dx, dy) = ((b.0 - a.0) as i64, (b.1 - a.1) as i64);
    let n = dx.abs().max(dy.abs()) + last as i64;
    let (sx, sy) = (dx.signum() as i32, dy.signum() as i32);
    let wide = dx.abs() >= dy.abs();
    let (major, minor) = if wide { (dx.abs(), dy.abs()) } else { (dy.abs(), dx.abs()) };
    // the same line both ways: the tie falls to the same side
    let tie = if wide { dx < 0 } else { dy < 0 };
    let (from, s, l0, l1) = if wide { (a.0, sx, lim.x0, lim.x1) } else { (a.1, sy, lim.y0, lim.y1) };
    let (first, end) = match s {
        1 => ((l0 - from) as i64, (l1 - from) as i64),
        -1 => ((from - l1 + 1) as i64, (from - l0 + 1) as i64),
        _ => (0, n),
    };
    let (first, end) = (first.clamp(0, n), end.clamp(0, n));
    // sideways steps made before the first
    let q = 2 * minor * first - major;
    let m = match (major, tie) {
        (0, _) => 0,
        (_, true) => q.div_euclid(2 * major) + 1,
        _ => -(-q).div_euclid(2 * major),
    };
    let mut e = 2 * minor * (first + 1) - major - 2 * major * m;
    let (mut x, mut y) = if wide { (a.0 + sx * first as i32, a.1 + sy * m as i32) } else { (a.0 + sx * m as i32, a.1 + sy * first as i32) };
    for i in first..end {
        each(i, x, y);
        let step = if tie { e >= 0 } else { e > 0 };
        if step {
            if wide {
                y += sy;
            } else {
                x += sx;
            }
            e -= 2 * major;
        }
        e += 2 * minor;
        if wide {
            x += sx;
        } else {
            y += sy;
        }
    }
    n
}

/// How a line is drawn (a graphics context's part of it).
#[derive(Debug, Clone)]
pub struct Pen {
    pub width: i32,
    /// 0 solid, 1 on-off dashes, 2 double dashes.
    pub style: u8,
    /// 0 not last, 1 butt, 2 round, 3 projecting.
    pub cap: u8,
    /// 0 miter, 1 round, 2 bevel.
    pub join: u8,
    pub dashes: Vec<u8>,
    pub dash_off: i32,
}

/// Where in the dashes a line is: which dash, how much of it is left.
fn dash_at(p: &Pen, along: f64) -> (usize, f64) {
    // an odd list is said twice
    let n = p.dashes.len().max(1);
    let list = |i: usize| p.dashes.get(i % n).copied().unwrap_or(4).max(1) as f64;
    let total: f64 = (0..2 * n).map(list).sum();
    let mut at = (p.dash_off as f64 + along).rem_euclid(total);
    for i in 0..2 * n {
        if at < list(i) {
            return (i, list(i) - at);
        }
        at -= list(i);
    }
    (0, list(0))
}

/// The pixels of a line through `pts`: those in the foreground, and (double dashes) in the background.
pub fn line(pts: &[(i32, i32)], p: &Pen, lim: Rect) -> (Vec<Rect>, Vec<Rect>) {
    if pts.is_empty() || lim.empty() {
        return (vec![], vec![]);
    }
    if p.width <= 0 || p.width == 1 && p.style == 0 {
        return thin_line(pts, p, lim);
    }
    let f: Vec<P> = pts.iter().map(|&(x, y)| (x as f64, y as f64)).collect();
    let (mut on, mut off) = (Spans::default(), Spans::default());
    if p.style == 0 {
        stroke(&f, p, lim, &mut on);
        return (on.rects(), vec![]);
    }
    // cut into dashes, each a line of its own
    let mut along = 0.0;
    let (mut i, mut left) = dash_at(p, 0.0);
    let n = p.dashes.len().max(1);
    let mut piece = vec![f[0]];
    let mut count = 0usize;
    for w in f.windows(2) {
        let (mut a, b) = (w[0], w[1]);
        let mut len = (b.0 - a.0).hypot(b.1 - a.1);
        while len > left && count < 1 << 20 {
            let k = left / len;
            let m = (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k);
            piece.push(m);
            if i % 2 == 0 {
                stroke(&piece, p, lim, &mut on);
            } else if p.style == 2 {
                stroke(&piece, p, lim, &mut off);
            }
            piece = vec![m];
            along += left;
            len -= left;
            a = m;
            i = (i + 1) % (2 * n);
            left = p.dashes.get(i % n).copied().unwrap_or(4).max(1) as f64;
            count += 1;
        }
        left -= len;
        along += len;
        piece.push(b);
    }
    let _ = along;
    if i % 2 == 0 {
        stroke(&piece, p, lim, &mut on);
    } else if p.style == 2 {
        stroke(&piece, p, lim, &mut off);
    }
    (on.rects(), off.rects())
}

fn thin_line(pts: &[(i32, i32)], p: &Pen, lim: Rect) -> (Vec<Rect>, Vec<Rect>) {
    let (mut on, mut off): (Vec<Rect>, Vec<Rect>) = (vec![], vec![]);
    let add = |v: &mut Vec<Rect>, x: i32, y: i32| {
        if !lim.has(x, y) {
            return;
        }
        match v.last_mut() {
            Some(r) if r.y0 == y && r.y1 == y + 1 && r.x1 == x => r.x1 += 1,
            Some(r) if r.y0 == y && r.y1 == y + 1 && r.x0 == x + 1 => r.x0 = x,
            Some(r) if r.x0 == x && r.x1 == x + 1 && r.y1 == y => r.y1 += 1,
            Some(r) if r.x0 == x && r.x1 == x + 1 && r.y0 == y + 1 => r.y0 = y,
            _ => v.push(Rect::new(x, y, 1, 1)),
        }
    };
    let (mut i, mut left) = dash_at(p, 0.0);
    let closed = pts.len() > 2 && pts.first() == pts.last();
    if pts.len() == 1 {
        if p.cap != 0 {
            add(&mut on, pts[0].0, pts[0].1);
        }
        return (on, off);
    }
    let end = pts.len() - 2;
    for (k, w) in pts.windows(2).enumerate() {
        let last = k == end && !closed && p.cap != 0;
        // on and off again: the pattern's whole length
        let round = 2 * p.dashes.iter().map(|d| (*d).max(1) as i64).sum::<i64>().max(1);
        let (mut at, mut left_at) = (0i64, left);
        let mut go = |to: i64, i: &mut usize| {
            if p.style == 0 || p.dashes.is_empty() {
                return;
            }
            let mut n = ((to - at) % round) as f64;
            at = to;
            while n >= left_at {
                n -= left_at;
                *i = (*i + 1) % (2 * p.dashes.len());
                left_at = p.dashes[*i % p.dashes.len()].max(1) as f64;
            }
            left_at -= n;
        };
        let n = thin(w[0], w[1], last, lim, |k, x, y| {
            go(k, &mut i);
            if p.style == 0 || i % 2 == 0 {
                add(&mut on, x, y);
            } else if p.style == 2 {
                add(&mut off, x, y);
            }
        });
        go(n, &mut i);
        left = left_at;
    }
    // a line that goes nowhere is still a point
    if on.is_empty() && off.is_empty() && p.cap != 0 && pts.iter().all(|q| *q == pts[0]) {
        add(&mut on, pts[0].0, pts[0].1);
    }
    (on, off)
}

fn disc(c: P, r: f64, lim: Rect, out: &mut Spans) {
    let n = ((r * 4.0) as usize).clamp(12, 256);
    let pts: Vec<P> = (0..n).map(|i| (i as f64 / n as f64 * std::f64::consts::TAU).sin_cos()).map(|(s, k)| (c.0 + r * k, c.1 + r * s)).collect();
    polygon(&pts, true, lim, out);
}

/// A wide line's pixels: each piece's box, the joins, the caps.
fn stroke(pts: &[P], p: &Pen, lim: Rect, out: &mut Spans) {
    let r = (p.width.max(1)) as f64 / 2.0;
    let mut v: Vec<P> = Vec::with_capacity(pts.len());
    for &q in pts {
        if v.last() != Some(&q) {
            v.push(q);
        }
    }
    if v.len() < 2 {
        let Some(&c) = v.first() else { return };
        match p.cap {
            2 => disc(c, r, lim, out),
            3 => polygon(&[(c.0 - r, c.1 - r), (c.0 + r, c.1 - r), (c.0 + r, c.1 + r), (c.0 - r, c.1 + r)], true, lim, out),
            _ => {}
        }
        return;
    }
    let closed = v.len() > 2 && v.first() == v.last();
    let dir = |a: P, b: P| {
        let l = (b.0 - a.0).hypot(b.1 - a.1).max(1e-9);
        ((b.0 - a.0) / l, (b.1 - a.1) / l)
    };
    let last = v.len() - 2;
    for (i, w) in v.windows(2).enumerate() {
        let (mut a, mut b) = (w[0], w[1]);
        let d = dir(a, b);
        if p.cap == 3 && !closed {
            if i == 0 {
                a = (a.0 - d.0 * r, a.1 - d.1 * r);
            }
            if i == last {
                b = (b.0 + d.0 * r, b.1 + d.1 * r);
            }
        }
        let n = (-d.1 * r, d.0 * r);
        polygon(&[(a.0 + n.0, a.1 + n.1), (b.0 + n.0, b.1 + n.1), (b.0 - n.0, b.1 - n.1), (a.0 - n.0, a.1 - n.1)], true, lim, out);
        let next = if i < last {
            v[i + 2]
        } else if closed {
            v[1]
        } else {
            continue;
        };
        let (c, e) = (w[1], dir(w[1], next));
        let cross = d.0 * e.1 - d.1 * e.0;
        if p.join == 1 {
            disc(c, r, lim, out);
        } else if cross.abs() > 1e-9 {
            let s = if cross > 0.0 { -1.0 } else { 1.0 };
            let (m, q) = ((c.0 - d.1 * r * s, c.1 + d.0 * r * s), (c.0 - e.1 * r * s, c.1 + e.0 * r * s));
            let mut join = vec![c, m, q];
            // the protocol's miter limit: an angle under 11 degrees is cut
            let dot = d.0 * e.0 + d.1 * e.1;
            if p.join == 0 && dot > -0.981_627 {
                let k = r / (1.0 + dot);
                let tip = (c.0 + (-d.1 - e.1) * k * s, c.1 + (d.0 + e.0) * k * s);
                join = vec![c, m, tip, q];
            }
            polygon(&join, true, lim, out);
        }
    }
    if p.cap == 2 && !closed {
        disc(v[0], r, lim, out);
        disc(v[v.len() - 1], r, lim, out);
    }
}

/// An arc: its box (x, y, w, h) and its angles in 64ths of a degree, counted against the clock.
pub type Arc = (i32, i32, i32, i32, i32, i32);

fn arc_points(a: Arc) -> Vec<P> {
    let (rx, ry) = (a.2 as f64 / 2.0, a.3 as f64 / 2.0);
    let (cx, cy) = (a.0 as f64 + rx, a.1 as f64 + ry);
    let sweep = a.5.clamp(-360 * 64, 360 * 64) as f64;
    let n = (((rx + ry) * sweep.abs() / 23040.0 * 4.0) as usize).clamp(8, 8192);
    (0..=n)
        .map(|i| {
            let t = (a.4 as f64 + sweep * i as f64 / n as f64) / 64.0;
            let (s, c) = t.to_radians().sin_cos();
            (cx + rx * c, cy - ry * s)
        })
        .collect()
}

/// An arc's outline.
pub fn arc(a: Arc, p: &Pen, lim: Rect) -> (Vec<Rect>, Vec<Rect>) {
    let pts = arc_points(a);
    if p.width > 1 && p.style == 0 {
        let mut s = Spans::default();
        stroke(&pts, &Pen { join: if p.join == 1 { 1 } else { 2 }, ..p.clone() }, lim, &mut s);
        return (s.rects(), vec![]);
    }
    let mut q: Vec<(i32, i32)> = pts.iter().map(|v| (v.0.round() as i32, v.1.round() as i32)).collect();
    q.dedup();
    // a staircase corner between two steps to the diagonal is left out, as a thin circle has none
    let mut i = 1;
    while i + 1 < q.len() {
        let (a, b, c) = (q[i - 1], q[i], q[i + 1]);
        if (a.0 - c.0).abs() == 1 && (a.1 - c.1).abs() == 1 && (b.0 == a.0 || b.1 == a.1) && (b.0 == c.0 || b.1 == c.1) {
            q.remove(i);
        } else {
            i += 1;
        }
    }
    if p.width > 1 {
        return line(&q, p, lim);
    }
    let (on, off) = thin_line(&q, &Pen { cap: 1, ..p.clone() }, lim);
    (Region::from_rects(&on).rects().to_vec(), off)
}

/// An arc filled, as a slice or cut straight across.
pub fn fill_arc(a: Arc, pie: bool, lim: Rect) -> Vec<Rect> {
    let mut pts = arc_points(a);
    if pie && a.5.abs() < 360 * 64 {
        pts.push((a.0 as f64 + a.2 as f64 / 2.0, a.1 as f64 + a.3 as f64 / 2.0));
    }
    let mut s = Spans::default();
    polygon(&pts, true, lim, &mut s);
    s.rects()
}

pub fn fill_poly(pts: &[(i32, i32)], winding: bool, lim: Rect) -> Vec<Rect> {
    let f: Vec<P> = pts.iter().map(|&(x, y)| (x as f64, y as f64)).collect();
    let mut s = Spans::default();
    polygon(&f, winding, lim, &mut s);
    s.rects()
}

/// `fg` over `d` by `cov` of 255 (a glyph's edge).
#[inline]
pub fn blend(d: u32, fg: u32, cov: u32) -> u32 {
    if cov >= 255 {
        return fg;
    }
    let k = cov + (cov >> 7); // 0..=256
    let rb = (((fg & 0x00ff_00ff) * k + (d & 0x00ff_00ff) * (256 - k)) >> 8) & 0x00ff_00ff;
    let ag = ((fg >> 8) & 0x00ff_00ff) * k + ((d >> 8) & 0x00ff_00ff) * (256 - k);
    rb | (ag & 0xff00_ff00)
}

#[cfg(test)]
mod tests {
    use super::*;
    const LIM: Rect = Rect { x0: 0, y0: 0, x1: 40, y1: 40 };

    fn show(r: &[Rect]) -> usize {
        let mut seen = std::collections::HashSet::new();
        for r in r {
            for y in r.y0..r.y1 {
                for x in r.x0..r.x1 {
                    assert!(seen.insert((x, y)), "a pixel twice: {x},{y}");
                }
            }
        }
        seen.len()
    }
    fn pen(width: i32, style: u8) -> Pen {
        Pen { width, style, cap: 1, join: 0, dashes: vec![4, 4], dash_off: 0 }
    }

    #[test]
    fn lines() {
        assert_eq!(show(&line(&[(1, 1), (10, 1)], &pen(0, 0), LIM).0), 10);
        assert_eq!(show(&line(&[(1, 1), (10, 1)], &Pen { cap: 0, ..pen(0, 0) }, LIM).0), 9, "not the last");
        assert_eq!(show(&line(&[(1, 1), (10, 1), (10, 10), (1, 10), (1, 1)], &pen(0, 0), LIM).0), 36, "a closed box, each corner once");
        assert_eq!(show(&line(&[(5, 5), (5, 5)], &pen(0, 0), LIM).0), 1);
        // the same pixels both ways
        let (a, b) = (line(&[(1, 1), (17, 8)], &pen(0, 0), LIM).0, line(&[(17, 8), (1, 1)], &pen(0, 0), LIM).0);
        assert_eq!(Region::from_rects(&a), Region::from_rects(&b));
        let (on, off) = line(&[(0, 0), (15, 0)], &pen(0, 2), LIM);
        assert_eq!((show(&on), show(&off)), (8, 8));
        // 4 wide, 10 long
        assert_eq!(show(&line(&[(5, 10), (15, 10)], &pen(4, 0), LIM).0), 40);
        assert_eq!(show(&line(&[(5, 10), (15, 10)], &Pen { cap: 3, ..pen(4, 0) }, LIM).0), 56);
        // a corner: two boxes of 10 x 4 sharing 2 x 2, and the miter's 2 x 2
        assert_eq!(show(&line(&[(5, 10), (15, 10), (15, 20)], &pen(4, 0), LIM).0), 80);
        assert_eq!(show(&line(&[(0, 10), (16, 10)], &pen(2, 1), LIM).0), 16, "dashes of 4, 2 wide");
    }

    #[test]
    fn thin_lines_outside() {
        let whole = Rect::new(-40000, -40000, 80000, 80000);
        let lim = Rect::new(10, 20, 50, 30);
        for (a, b) in [((-300, -200), (400, 350)), ((400, 350), (-300, -200)), ((0, 0), (31, 47)), ((31, 47), (0, 0)), ((20, 25), (20, 25)), ((-5, 30), (90, 30)), ((40, 90), (40, -90)), ((500, 0), (0, 77))] {
            for last in [false, true] {
                let (mut v, mut u) = (vec![], vec![]);
                let n = thin(a, b, last, whole, |i, x, y| v.push((i, x, y)));
                assert_eq!((v.len() as i64, n), (n, ((b.0 - a.0) as i64).abs().max(((b.1 - a.1) as i64).abs()) + last as i64));
                thin(a, b, last, lim, |i, x, y| u.push((i, x, y)));
                let inside = |v: &[(i64, i32, i32)]| v.iter().filter(|p| lim.has(p.1, p.2)).copied().collect::<Vec<_>>();
                assert_eq!(inside(&v), inside(&u), "{a:?} {b:?} {last}");
            }
        }
        // dashes seen through a small window are the whole line's
        for style in [1, 2] {
            let mut p = pen(0, style);
            p.dashes = vec![5, 3, 1];
            p.dash_off = 4;
            let pts = [(-700, -100), (300, 55), (20, 21), (33, -600)];
            let (a, b) = (thin_line(&pts, &p, whole), thin_line(&pts, &p, lim));
            let set = |v: &[Rect]| v.iter().flat_map(|r| (r.y0..r.y1).flat_map(move |y| (r.x0..r.x1).map(move |x| (x, y)))).filter(|q| lim.has(q.0, q.1)).collect::<std::collections::BTreeSet<_>>();
            assert_eq!(set(&a.0), set(&b.0));
            assert_eq!(set(&a.1), set(&b.1));
        }
        let t = std::time::Instant::now();
        let far: Vec<(i32, i32)> = (0..200_000).map(|i| (-32000 + i % 2 * 64000, 30000)).collect();
        assert!(thin_line(&far, &pen(0, 0), lim).0.len() < 200_000 && t.elapsed().as_millis() < 3000, "{:?}", t.elapsed());
    }

    #[test]
    fn shapes() {
        assert_eq!(show(&fill_poly(&[(0, 0), (10, 0), (10, 10), (0, 10)], false, LIM)), 100);
        // a star's middle: in by winding, out by even-odd
        let star = [(20, 2), (31, 36), (2, 15), (38, 15), (9, 36)];
        let has = |r: Vec<Rect>| r.iter().any(|r| r.has(20, 20));
        assert!(!has(fill_poly(&star, false, LIM)) && has(fill_poly(&star, true, LIM)));
        let n = show(&fill_arc((0, 0, 20, 20, 0, 360 * 64), true, LIM)) as f64;
        // the points at whole coordinates inside a circle of 10, those on it or not
        assert!((305.0..=317.0).contains(&n), "{n}");
        let q = show(&fill_arc((0, 0, 20, 20, 0, 90 * 64), true, LIM)) as f64;
        assert!((q - 78.0).abs() < 8.0, "{q}");
        let o = show(&arc((0, 0, 20, 20, 0, 360 * 64), &pen(0, 0), LIM).0);
        assert!((50..=62).contains(&o), "{o}");
    }

    #[test]
    fn fills_and_copies() {
        let mut b = Buf::new(8, 8, 24);
        let all = Region::rect(b.rect());
        fill(&mut b, &all, Rect::new(-5, -5, 100, 100), &Ink::solid(0xff12_3456));
        assert!(b.px.iter().all(|p| *p == 0x12_3456));
        fill(&mut b, &all, Rect::new(0, 0, 1, 1), &Ink { src: Src::Solid(0xffffff), func: 6, planes: 0xff });
        assert_eq!(b.get(0, 0), 0x12_34a9);
        let mut s = Buf::new(2, 1, 1);
        s.put(1, 0, 1);
        fill(&mut b, &all, Rect::new(0, 1, 8, 1), &Ink { src: Src::Stipple { p: &s, ox: 0, oy: 0, fg: 1, bg: Some(2) }, func: 3, planes: u32::MAX });
        assert_eq!(b.row(1, 0, 4), [2, 1, 2, 1]);
        // over itself, both ways
        for (i, p) in b.px.iter_mut().enumerate() {
            *p = i as u32;
        }
        let was = b.part(b.rect());
        copy_within(&mut b, 0, 0, Rect::new(1, 1, 7, 7), &all, 3, u32::MAX);
        assert!((1..8).all(|y| (1..8).all(|x| b.get(x, y) == was.get(x - 1, y - 1))));
        copy_within(&mut b, 1, 1, Rect::new(0, 0, 7, 7), &all, 3, u32::MAX);
        assert!((0..7).all(|y| (0..7).all(|x| b.get(x, y) == was.get(x, y))));
        assert_eq!(blend(0, 0xff80_4020, 255), 0xff80_4020);
        assert_eq!(blend(0x11223344, 0xff80_4020, 0), 0x11223344);
    }
}
