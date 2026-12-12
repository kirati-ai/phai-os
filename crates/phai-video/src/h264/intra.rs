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
