//! Intra prediction (8.3.1.2, 8.3.2.2, 8.3.3, 8.3.4) from the neighbouring samples p[x, y]
//! gathered by the slice decoder.

/// The neighbouring samples of a block: `top[x + 1]` is p[x, -1] for x = -1..(2N - 1), `left[y]`
/// is p[-1, y]; which of them are there.
#[derive(Clone, Copy)]
pub struct Edge {
    pub top: [i32; 33],
    pub left: [i32; 16],
    pub has_top: bool,
    pub has_topright: bool,
    pub has_left: bool,
    pub has_corner: bool,
    /// Which samples p[-1, y] are available, by row (chroma DC takes each 4x4 block's own
    /// rows: in an MBAFF frame they can come from two macroblocks, one of them inter).
    pub left_ok: u16,
}

impl Default for Edge {
    fn default() -> Self {
        Edge { top: [0; 33], left: [0; 16], has_top: false, has_topright: false, has_left: false, has_corner: false, left_ok: 0 }
    }
}

impl Edge {
    #[inline(always)]
    fn t(&self, x: i32) -> i32 {
        self.top[(x + 1) as usize]
    }
    #[inline(always)]
    fn l(&self, y: i32) -> i32 {
        if y < 0 {
            self.top[0]
        } else {
            self.left[y as usize]
        }
    }
}

/// Before Intra_8x8 prediction: the reference sample filtering (8.3.2.2.1). The samples above to
/// the right are already filled in from p[7, -1] when they were missing.
pub fn filter8(e: &mut Edge) {
    let o = *e;
    if o.has_top {
        e.top[1] = if o.has_corner { (o.t(-1) + 2 * o.t(0) + o.t(1) + 2) >> 2 } else { (3 * o.t(0) + o.t(1) + 2) >> 2 };
        for x in 1..15 {
            e.top[x as usize + 1] = (o.t(x - 1) + 2 * o.t(x) + o.t(x + 1) + 2) >> 2;
        }
        e.top[16] = (o.t(14) + 3 * o.t(15) + 2) >> 2;
    }
    if o.has_corner {
        e.top[0] = match (o.has_top, o.has_left) {
            (true, true) => (o.t(0) + 2 * o.t(-1) + o.l(0) + 2) >> 2,
            (true, false) => (3 * o.t(-1) + o.t(0) + 2) >> 2,
            (false, true) => (3 * o.t(-1) + o.l(0) + 2) >> 2,
            (false, false) => o.t(-1),
        };
    }
    if o.has_left {
        e.left[0] = if o.has_corner { (o.t(-1) + 2 * o.l(0) + o.l(1) + 2) >> 2 } else { (3 * o.l(0) + o.l(1) + 2) >> 2 };
        for y in 1..7 {
            e.left[y as usize] = (o.l(y - 1) + 2 * o.l(y) + o.l(y + 1) + 2) >> 2;
        }
        e.left[7] = (o.l(6) + 3 * o.l(7) + 2) >> 2;
    }
}

/// Intra_4x4 (8.3.1.2) and Intra_8x8 (8.3.2.2) prediction of an n x n block (n = 4 or 8) into
/// `out` (raster, n wide). The modes 3 to 8 are written once for both sizes: the 8x8 equations
/// give the 4x4 ones for n = 4.
pub fn pred_nxn(n: i32, mode: u8, e: &Edge, depth: u32, out: &mut [i32]) {
    let sh = if n == 4 { 3 } else { 4 };
    for y in 0..n {
        for x in 0..n {
            let v = match mode {
                0 => e.t(x),
                1 => e.l(y),
                2 => {
                    if x == 0 && y == 0 {
                        let st: i32 = (0..n).map(|i| e.t(i)).sum();
                        let sl: i32 = (0..n).map(|i| e.l(i)).sum();
                        match (e.has_top, e.has_left) {
                            (true, true) => (st + sl + n) >> sh,
                            (false, true) => (sl + n / 2) >> (sh - 1),
                            (true, false) => (st + n / 2) >> (sh - 1),
                            _ => 1 << (depth - 1),
                        }
                    } else {
                        out[0]
                    }
                }
                3 => {
                    if x == n - 1 && y == n - 1 {
                        (e.t(2 * n - 2) + 3 * e.t(2 * n - 1) + 2) >> 2
                    } else {
                        (e.t(x + y) + 2 * e.t(x + y + 1) + e.t(x + y + 2) + 2) >> 2
                    }
                }
                4 => {
                    if x > y {
                        (e.t(x - y - 2) + 2 * e.t(x - y - 1) + e.t(x - y) + 2) >> 2
                    } else if x < y {
                        (e.l(y - x - 2) + 2 * e.l(y - x - 1) + e.l(y - x) + 2) >> 2
                    } else {
                        (e.t(0) + 2 * e.t(-1) + e.l(0) + 2) >> 2
                    }
                }
                5 => {
                    let z = 2 * x - y;
                    if z >= 0 && z % 2 == 0 {
                        (e.t(x - (y >> 1) - 1) + e.t(x - (y >> 1)) + 1) >> 1
                    } else if z >= 0 {
                        (e.t(x - (y >> 1) - 2) + 2 * e.t(x - (y >> 1) - 1) + e.t(x - (y >> 1)) + 2) >> 2
                    } else if z == -1 {
                        (e.l(0) + 2 * e.t(-1) + e.t(0) + 2) >> 2
                    } else {
                        (e.l(y - 2 * x - 1) + 2 * e.l(y - 2 * x - 2) + e.l(y - 2 * x - 3) + 2) >> 2
                    }
                }
                6 => {
                    let z = 2 * y - x;
                    if z >= 0 && z % 2 == 0 {
                        (e.l(y - (x >> 1) - 1) + e.l(y - (x >> 1)) + 1) >> 1
                    } else if z >= 0 {
                        (e.l(y - (x >> 1) - 2) + 2 * e.l(y - (x >> 1) - 1) + e.l(y - (x >> 1)) + 2) >> 2
                    } else if z == -1 {
                        (e.l(0) + 2 * e.t(-1) + e.t(0) + 2) >> 2
                    } else {
                        (e.t(x - 2 * y - 1) + 2 * e.t(x - 2 * y - 2) + e.t(x - 2 * y - 3) + 2) >> 2
                    }
                }
                7 => {
                    if y % 2 == 0 {
                        (e.t(x + (y >> 1)) + e.t(x + (y >> 1) + 1) + 1) >> 1
                    } else {
                        (e.t(x + (y >> 1)) + 2 * e.t(x + (y >> 1) + 1) + e.t(x + (y >> 1) + 2) + 2) >> 2
                    }
                }
                _ => {
                    let z = x + 2 * y;
                    let last = 2 * n - 3;
                    if z < last && z % 2 == 0 {
                        (e.l(y + (x >> 1)) + e.l(y + (x >> 1) + 1) + 1) >> 1
                    } else if z < last {
                        (e.l(y + (x >> 1)) + 2 * e.l(y + (x >> 1) + 1) + e.l(y + (x >> 1) + 2) + 2) >> 2
                    } else if z == last {
                        (e.l(n - 2) + 3 * e.l(n - 1) + 2) >> 2
                    } else {
                        e.l(n - 1)
                    }
                }
            };
            out[(y * n + x) as usize] = v;
        }
    }
}

/// The samples around an N x N block (N 4 or 8) in one line, from below its left side up to its corner and on along
/// the row above it, both ends repeated: along it every directional mode (8.3.1.2.3 to 8.3.1.2.9, 8.3.2.2.3 to
/// 8.3.2.2.9) is the mean of two neighbours or the 1-2-1 mean of three, and the block's rows are pieces of those
/// means. Only for a block whose left, upper and corner samples are all there; `pred_nxn` is the equations as they
/// are written, for the others, and what this is tested against.
pub struct Line<const N: usize> {
    p: [u16; 40],
}

/// Where the corner p[-1, -1] is in the line: p[-1, y] is at CORNER - 1 - y, p[x, -1] at CORNER + 1 + x.
const CORNER: usize = 15;

impl<const N: usize> Line<N> {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Line { p: [0; 40] }
    }

    /// The corner and the N samples above, and N more when they are there (else the last one is repeated).
    pub fn above(&mut self, s: &[u16]) {
        self.p[CORNER..CORNER + s.len()].copy_from_slice(s);
        let last = s[s.len() - 1];
        self.p[CORNER + s.len()..CORNER + 2 * N + 4].fill(last);
    }

    /// The N samples to the left, from the top.
    pub fn left<'s>(&mut self, s: impl Iterator<Item = &'s u16>) {
        for (y, &v) in s.take(N).enumerate() {
            self.p[CORNER - 1 - y] = v;
        }
        let last = self.p[CORNER - N];
        self.p[..CORNER - N].fill(last);
    }

    /// The 1-2-1 mean at each place.
    #[inline(always)]
    fn three(&self) -> [u16; 40] {
        let mut o = self.p;
        for i in 1..39 {
            // samples of 14 bits at most: the sum fits 16
            o[i] = (self.p[i - 1] + 2 * self.p[i] + self.p[i + 1] + 2) >> 2;
        }
        o
    }

    /// The mean of each place and the next.
    #[inline(always)]
    fn two(&self) -> [u16; 40] {
        let mut o = self.p;
        for i in 0..39 {
            o[i] = (self.p[i] + self.p[i + 1] + 1) >> 1;
        }
        o
    }

    /// The reference sample filtering of Intra_8x8 (8.3.2.2.1): the 1-2-1 mean, the ends as if repeated.
    pub fn filter(&mut self) {
        let mut f = self.three();
        let (first, last) = (f[CORNER - N], f[CORNER + 2 * N]);
        f[..CORNER - N].fill(first);
        f[CORNER + 2 * N + 1..].fill(last);
        self.p = f;
    }

    /// The prediction into the block's samples at `d`.
    pub fn predict(&self, mode: u8, d: &mut [u16], stride: usize) {
        let rows = d.chunks_mut(stride).map(|r| &mut r[..N]).take(N).enumerate();
        // place of p[x, -1] is T + x
        const T: usize = CORNER + 1;
        match mode {
            0 => {
                for (_, r) in rows {
                    r.copy_from_slice(&self.p[T..T + N]);
                }
            }
            1 => {
                for (y, r) in rows {
                    r.fill(self.p[CORNER - 1 - y]);
                }
            }
            2 => {
                let sum: u32 = self.p[CORNER - N..CORNER].iter().chain(&self.p[T..T + N]).map(|&v| v as u32).sum();
                let v = ((sum + N as u32) >> (N.trailing_zeros() + 1)) as u16;
                for (_, r) in rows {
                    r.fill(v);
                }
            }
            3 => {
                let f = self.three();
                for (y, r) in rows {
                    r.copy_from_slice(&f[T + 1 + y..T + 1 + y + N]);
                }
            }
            4 => {
                let f = self.three();
                for (y, r) in rows {
                    r.copy_from_slice(&f[CORNER - y..CORNER - y + N]);
                }
            }
            5 => {
                let (f2, f3) = (self.two(), self.three());
                for (y, r) in rows {
                    let k = y >> 1;
                    // zVR = 2x - y: from -1 on, along the row above; before, down the left side
                    let f = if y % 2 == 0 { &f2 } else { &f3 };
                    r[k..].copy_from_slice(&f[CORNER..CORNER + N - k]);
                    for (x, v) in r[..k].iter_mut().enumerate() {
                        *v = f3[CORNER + 1 + 2 * x - y];
                    }
                }
            }
            6 => {
                let (f2, f3) = (self.two(), self.three());
                // by x - 2y (-zHD), from -(2N - 2)
                let z: [u16; 24] = std::array::from_fn(|i| {
                    let u = i as i32 - (2 * N as i32 - 2);
                    match u {
                        1.. => f3[(CORNER as i32 - 1 + u).min(39) as usize],
                        _ if u % 2 == 0 => f2[(CORNER as i32 - 1 + u / 2) as usize],
                        _ => f3[(CORNER as i32 - (1 - u) / 2) as usize],
                    }
                });
                for (y, r) in rows {
                    let o = 2 * (N - 1 - y);
                    r.copy_from_slice(&z[o..o + N]);
                }
            }
            7 => {
                let (f2, f3) = (self.two(), self.three());
                for (y, r) in rows {
                    let k = y >> 1;
                    r.copy_from_slice(if y % 2 == 0 { &f2[T + k..T + k + N] } else { &f3[T + 1 + k..T + 1 + k + N] });
                }
            }
            _ => {
                let (f2, f3) = (self.two(), self.three());
                // by zHU = x + 2y
                let z: [u16; 24] = std::array::from_fn(|z| if z % 2 == 0 { f2[CORNER - 2 - z / 2] } else { f3[CORNER - 2 - z / 2] });
                for (y, r) in rows {
                    r.copy_from_slice(&z[2 * y..2 * y + N]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agree<const N: usize>(seed: &mut u64, depth: u32) {
        let mut next = |n: u32| {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 7;
            *seed ^= *seed << 17;
            (*seed % n as u64) as u16
        };
        for right in [false, true] {
            let above: Vec<u16> = (0..N + 1 + if right { N } else { 0 }).map(|_| next(1 << depth)).collect();
            let left: Vec<u16> = (0..N).map(|_| next(1 << depth)).collect();
            let mut e = Edge { has_top: true, has_topright: true, has_left: true, has_corner: true, ..Edge::default() };
            for i in 0..=2 * N {
                e.top[i] = above[i.min(above.len() - 1)] as i32;
            }
            for (d, &s) in e.left.iter_mut().zip(&left) {
                *d = s as i32;
            }
            let mut l = Line::<N>::new();
            l.above(&above);
            l.left(left.iter());
            if N == 8 {
                filter8(&mut e);
                l.filter();
            }
            for mode in 0..9 {
                let mut want = vec![0; N * N];
                pred_nxn(N as i32, mode, &e, depth, &mut want);
                let stride = N + 3;
                let mut got = vec![0u16; (N - 1) * stride + N];
                l.predict(mode, &mut got, stride);
                for y in 0..N {
                    let row: Vec<i32> = got[y * stride..y * stride + N].iter().map(|&v| v as i32).collect();
                    assert_eq!(row, want[y * N..y * N + N], "{N}x{N} mode {mode} row {y} right {right}");
                }
            }
        }
    }

    #[test]
    fn the_line_predicts_as_the_equations_do() {
        let mut seed = 0x2468_1357_9bdf_ace0;
        for round in 0..300 {
            let depth = [8, 10, 14][round % 3];
            agree::<4>(&mut seed, depth);
            agree::<8>(&mut seed, depth);
        }
    }
}

/// Intra_16x16 prediction (8.3.3) into `out` (16x16 raster).
pub fn pred16(mode: u8, e: &Edge, depth: u32, out: &mut [i32; 256]) {
    let max = (1 << depth) - 1;
    match mode {
        0 => {
            for y in 0..16 {
                for x in 0..16 {
                    out[y * 16 + x] = e.t(x as i32);
                }
            }
        }
        1 => {
            for y in 0..16 {
                for x in 0..16 {
                    out[y * 16 + x] = e.left[y];
                }
            }
        }
        2 => {
            let st: i32 = (0..16).map(|i| e.t(i)).sum();
            let sl: i32 = e.left.iter().sum();
            let v = match (e.has_top, e.has_left) {
                (true, true) => (st + sl + 16) >> 5,
                (false, true) => (sl + 8) >> 4,
                (true, false) => (st + 8) >> 4,
                _ => 1 << (depth - 1),
            };
            out.fill(v);
        }
        _ => {
            let mut h = 0;
            let mut v = 0;
            for i in 0..8 {
                h += (i + 1) * (e.t(8 + i) - e.t(6 - i));
                v += (i + 1) * (e.l(8 + i) - e.l(6 - i));
            }
            let a = 16 * (e.l(15) + e.t(15));
            let b = (5 * h + 32) >> 6;
            let c = (5 * v + 32) >> 6;
            for y in 0..16 {
                for x in 0..16 {
                    out[(y * 16 + x) as usize] = ((a + b * (x - 7) + c * (y - 7) + 16) >> 5).clamp(0, max);
                }
            }
        }
    }
}

/// Intra chroma prediction (8.3.4) of a w x h block (8x8 for 4:2:0, 8x16 for 4:2:2) into `out`.
pub fn pred_chroma(mode: u8, e: &Edge, w: usize, h: usize, depth: u32, out: &mut [i32]) {
    let max = (1 << depth) - 1;
    match mode {
        0 => {
            // 8.3.4.1: each 4x4 block from its own neighbours
            for by in 0..h / 4 {
                for bx in 0..w / 4 {
                    let (xo, yo) = (bx * 4, by * 4);
                    let st: i32 = (0..4).map(|i| e.t((xo + i) as i32)).sum();
                    let sl: i32 = (0..4).map(|i| e.left[yo + i]).sum();
                    let both = (st + sl + 4) >> 3;
                    let top = (st + 2) >> 2;
                    let left = (sl + 2) >> 2;
                    let grey = 1 << (depth - 1);
                    let has_left = (e.left_ok >> yo) & 15 == 15;
                    let v = if (xo == 0 && yo == 0) || (xo > 0 && yo > 0) {
                        match (e.has_top, has_left) {
                            (true, true) => both,
                            (false, true) => left,
                            (true, false) => top,
                            _ => grey,
                        }
                    } else if xo > 0 {
                        // the top row of blocks, not the first: above first
                        if e.has_top {
                            top
                        } else if has_left {
                            left
                        } else {
                            grey
                        }
                    } else if has_left {
                        left
                    } else if e.has_top {
                        top
                    } else {
                        grey
                    };
                    for y in 0..4 {
                        for x in 0..4 {
                            out[(yo + y) * w + xo + x] = v;
                        }
                    }
                }
            }
        }
        1 => {
            for y in 0..h {
                for x in 0..w {
                    out[y * w + x] = e.left[y];
                }
            }
        }
        2 => {
            for y in 0..h {
                for x in 0..w {
                    out[y * w + x] = e.t(x as i32);
                }
            }
        }
        _ => {
            let ycf = if h == 16 { 4 } else { 0 };
            let mut hh = 0;
            let mut vv = 0;
            for x in 0..4 {
                hh += (x + 1) * (e.t(4 + x) - e.t(2 - x));
            }
            for y in 0..4 + ycf {
                vv += (y + 1) * (e.l(4 + ycf + y) - e.l(2 + ycf - y));
            }
            let a = 16 * (e.l(h as i32 - 1) + e.t(w as i32 - 1));
            let b = (34 * hh + 32) >> 6;
            let c = ((if h == 16 { 5 } else { 34 }) * vv + 32) >> 6;
            for y in 0..h as i32 {
                for x in 0..w as i32 {
                    out[(y * w as i32 + x) as usize] = ((a + b * (x - 3) + c * (y - 3 - ycf) + 16) >> 5).clamp(0, max);
                }
            }
        }
    }
}
