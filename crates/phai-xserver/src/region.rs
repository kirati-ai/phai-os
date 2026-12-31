//! Regions: sets of pixels as rectangles in bands (y-x order: rectangles of one band share their
//! top and bottom, bands do not overlap, neighbours that say the same are one), as clips and
//! exposures need them.
//!
//! Bounded: a client can ask for a region whose exact form is millions of rectangles (n bars across
//! n bars). Past [`MOST`] rectangles a region becomes its bounding box.

/// The rectangles one region keeps at most.
pub const MOST: usize = 1 << 17;

/// `x0..x1` by `y0..y1`, empty when an end is not past its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x0: x, y0: y, x1: x.saturating_add(w), y1: y.saturating_add(h) }
    }
    pub fn empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
    pub fn and(&self, o: &Rect) -> Rect {
        Rect { x0: self.x0.max(o.x0), y0: self.y0.max(o.y0), x1: self.x1.min(o.x1), y1: self.y1.min(o.y1) }
    }
    pub fn or(&self, o: &Rect) -> Rect {
        if self.empty() {
            return *o;
        }
        if o.empty() {
            return *self;
        }
        Rect { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }
    pub fn moved(&self, dx: i32, dy: i32) -> Rect {
        Rect { x0: self.x0.saturating_add(dx), y0: self.y0.saturating_add(dy), x1: self.x1.saturating_add(dx), y1: self.y1.saturating_add(dy) }
    }
    pub fn has(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
    pub fn w(&self) -> i32 {
        self.x1 - self.x0
    }
    pub fn h(&self) -> i32 {
        self.y1 - self.y0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Region {
    r: Vec<Rect>,
}

impl Region {
    pub fn new() -> Region {
        Region::default()
    }
    pub fn rect(r: Rect) -> Region {
        Region { r: if r.empty() { vec![] } else { vec![r] } }
    }
    pub fn rects(&self) -> &[Rect] {
        &self.r
    }
    pub fn is_empty(&self) -> bool {
        self.r.is_empty()
    }
    pub fn bounds(&self) -> Rect {
        let (Some(a), Some(b)) = (self.r.first(), self.r.last()) else { return Rect::default() };
        let (x0, x1) = self.r.iter().fold((i32::MAX, i32::MIN), |(l, r), c| (l.min(c.x0), r.max(c.x1)));
        Rect { x0, y0: a.y0, x1, y1: b.y1 }
    }
    /// The union of any rectangles: halves joined, so n of them cost n log n joins.
    pub fn from_rects(v: &[Rect]) -> Region {
        match v.len() {
            0 => Region::new(),
            1 => Region::rect(v[0]),
            n => Region::from_rects(&v[..n / 2]).or(&Region::from_rects(&v[n / 2..])),
        }
    }
    pub fn or(&self, o: &Region) -> Region {
        if self.is_empty() {
            return o.clone();
        }
        if o.is_empty() {
            return self.clone();
        }
        op(self, o, |a, b| a || b)
    }
    pub fn and(&self, o: &Region) -> Region {
        if self.is_empty() || o.is_empty() || self.bounds().and(&o.bounds()).empty() {
            return Region::new();
        }
        op(self, o, |a, b| a && b)
    }
    pub fn sub(&self, o: &Region) -> Region {
        if self.is_empty() || o.is_empty() || self.bounds().and(&o.bounds()).empty() {
            return self.clone();
        }
        op(self, o, |a, b| a && !b)
    }
    pub fn moved(&self, dx: i32, dy: i32) -> Region {
        if (dx, dy) == (0, 0) {
            return self.clone();
        }
        Region { r: self.r.iter().map(|r| r.moved(dx, dy)).filter(|r| !r.empty()).collect() }
    }
    /// The rectangles that may meet rows `y0..y1` (the bands are sorted: found by halving).
    pub fn near(&self, y0: i32, y1: i32) -> &[Rect] {
        let a = self.r.partition_point(|r| r.y1 <= y0);
        let b = a + self.r[a..].partition_point(|r| r.y0 < y1);
        &self.r[a..b]
    }
    pub fn has(&self, x: i32, y: i32) -> bool {
        self.near(y, y.saturating_add(1)).iter().any(|r| r.has(x, y))
    }
    /// 0: `b` is wholly outside, 1: partly inside, 2: wholly inside.
    pub fn covers(&self, b: Rect) -> u8 {
        let inside = self.and(&Region::rect(b));
        match inside.r.as_slice() {
            [] => 0,
            [one] if *one == b => 2,
            _ => 1,
        }
    }
}

/// Two regions joined band by band; `keep` says which pixels stay.
fn op(a: &Region, b: &Region, keep: fn(bool, bool) -> bool) -> Region {
    let (ra, rb) = (&a.r[..], &b.r[..]);
    let mut out: Vec<Rect> = Vec::with_capacity(ra.len() + rb.len());
    let (mut i, mut j) = (0, 0);
    let mut last = 0; // where the last band written begins
    let mut y = i32::MIN;
    let band = |v: &[Rect], at: usize| at + v[at..].iter().take_while(|r| r.y0 == v[at].y0).count();
    loop {
        while i < ra.len() && ra[i].y1 <= y {
            i += 1;
        }
        while j < rb.len() && rb[j].y1 <= y {
            j += 1;
        }
        let (na, nb) = (ra.get(i), rb.get(j));
        if na.is_none() && nb.is_none() {
            break;
        }
        y = y.max(na.map_or(i32::MAX, |r| r.y0).min(nb.map_or(i32::MAX, |r| r.y0)));
        let edge = |r: Option<&Rect>| r.map_or(i32::MAX, |r| if r.y0 > y { r.y0 } else { r.y1 });
        let next = edge(na).min(edge(nb));
        let sa = if na.is_some_and(|r| r.y0 <= y) { &ra[i..band(ra, i)] } else { &[] };
        let sb = if nb.is_some_and(|r| r.y0 <= y) { &rb[j..band(rb, j)] } else { &[] };
        let at = out.len();
        spans(sa, sb, keep, y, next, &mut out);
        // the same as the band above it: one band
        if at > last && out[last].y1 == y && at - last == out.len() - at && (0..at - last).all(|k| (out[last + k].x0, out[last + k].x1) == (out[at + k].x0, out[at + k].x1)) {
            for r in &mut out[last..at] {
                r.y1 = next;
            }
            out.truncate(at);
        } else if out.len() > at {
            last = at;
        }
        if out.len() > MOST {
            let all = match (keep(true, false), keep(false, true)) {
                (true, true) => a.bounds().or(&b.bounds()),
                (true, false) => a.bounds(),
                _ => a.bounds().and(&b.bounds()),
            };
            return Region::rect(all);
        }
        y = next;
    }
    Region { r: out }
}

fn spans(a: &[Rect], b: &[Rect], keep: fn(bool, bool) -> bool, y0: i32, y1: i32, out: &mut Vec<Rect>) {
    let (mut i, mut j) = (0, 0);
    let mut open: Option<i32> = None;
    // the ends of both, left to right: 2k is the k-th's left, 2k+1 its right
    let at = |v: &[Rect], n: usize| v.get(n / 2).map_or(i32::MAX, |r| if n % 2 == 0 { r.x0 } else { r.x1 });
    loop {
        let x = at(a, i).min(at(b, j));
        if x == i32::MAX && i >= a.len() * 2 && j >= b.len() * 2 {
            break;
        }
        while i < a.len() * 2 && at(a, i) == x {
            i += 1;
        }
        while j < b.len() * 2 && at(b, j) == x {
            j += 1;
        }
        match (keep(i % 2 == 1, j % 2 == 1), open) {
            (true, None) => open = Some(x),
            (false, Some(x0)) => {
                out.push(Rect { x0, y0, x1: x, y1 });
                open = None;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small, repeatable source of numbers.
    fn rnd(s: &mut u32) -> i32 {
        *s ^= *s << 13;
        *s ^= *s >> 17;
        *s ^= *s << 5;
        (*s >> 8) as i32
    }

    #[test]
    fn as_sets_of_pixels() {
        let mut s = 7;
        for _ in 0..300 {
            let mut make = || {
                let v: Vec<Rect> = (0..rnd(&mut s) % 7).map(|_| Rect::new(rnd(&mut s) % 20, rnd(&mut s) % 20, rnd(&mut s) % 9, rnd(&mut s) % 9)).collect();
                (Region::from_rects(&v), v)
            };
            let ((a, va), (b, vb)) = (make(), make());
            let (or, and, sub) = (a.or(&b), a.and(&b), a.sub(&b));
            for y in -1..30 {
                for x in -1..30 {
                    let (ia, ib) = (va.iter().any(|r| r.has(x, y)), vb.iter().any(|r| r.has(x, y)));
                    assert_eq!(a.has(x, y), ia);
                    assert_eq!((or.has(x, y), and.has(x, y), sub.has(x, y)), (ia || ib, ia && ib, ia && !ib), "{x},{y}");
                }
            }
            for r in [&or, &and, &sub] {
                assert!(r.rects().windows(2).all(|w| (w[0].y0 == w[1].y0 && w[0].y1 == w[1].y1 && w[0].x1 < w[1].x0) || w[0].y1 <= w[1].y0), "bands: {r:?}");
            }
        }
    }

    #[test]
    fn bars_across_bars_stay_small() {
        let v: Vec<Rect> = (0..2000).map(|i| Rect::new(i * 2, 0, 1, 4000)).collect();
        let h: Vec<Rect> = (0..2000).map(|i| Rect::new(0, i * 2, 4000, 1)).collect();
        let grid = Region::from_rects(&v).and(&Region::from_rects(&h));
        assert!(grid.rects().len() <= MOST);
        assert_eq!(grid.bounds(), Rect::new(0, 0, 3999, 3999));
    }

    #[test]
    fn covered_partly_wholly_not() {
        let r = Region::from_rects(&[Rect::new(0, 0, 10, 10), Rect::new(10, 0, 5, 5)]);
        assert_eq!((r.covers(Rect::new(1, 1, 3, 3)), r.covers(Rect::new(8, 2, 6, 6)), r.covers(Rect::new(11, 6, 2, 2))), (2, 1, 0));
    }
}
