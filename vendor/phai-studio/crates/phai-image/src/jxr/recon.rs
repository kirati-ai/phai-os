//! Sample reconstruction (T.832 9.9): the inverse transforms (9.9.7) and overlap filters (9.9.8),
//! and where in a plane each is applied (9.9.2-9.9.6).
//!
//! Every operation works on a few values taken as i64 and put back with `as i32`: a broken file
//! gives wrong pixels, never an overflow.

/// A plane of samples or coefficients, `w` x `h`, rows top to bottom.
pub(super) struct Grid<'a> {
    pub v: &'a mut [i32],
    pub w: usize,
}

impl Grid<'_> {
    fn take<const N: usize>(&self, at: [(usize, usize); N]) -> [i64; N] {
        at.map(|(x, y)| self.v[y * self.w + x] as i64)
    }

    fn put<const N: usize>(&mut self, at: [(usize, usize); N], c: [i64; N]) {
        for (k, (x, y)) in at.into_iter().enumerate() {
            self.v[y * self.w + x] = c[k] as i32;
        }
    }

    fn apply<const N: usize>(&mut self, at: [(usize, usize); N], f: fn(&mut [i64; N])) {
        let mut c = self.take(at);
        f(&mut c);
        self.put(at, c);
    }

    /// The 4 x 4 square with its top left corner at (`x`, `y`), raster order.
    fn square(x: usize, y: usize) -> [(usize, usize); 16] {
        std::array::from_fn(|k| (x + k % 4, y + k / 4))
    }

    /// ICT4x4 on the square at (`x`, `y`).
    pub fn ict(&mut self, x: usize, y: usize) {
        self.apply(Self::square(x, y), ict4x4);
    }
}

/// T2x2h (Table 161).
fn t2x2h(c: &mut [i64; 4], round: i64) {
    c[0] += c[3];
    c[1] -= c[2];
    let t1 = (c[0] - c[1] + round) >> 1;
    let t2 = c[2];
    c[2] = t1 - c[3];
    c[3] = t1 - t2;
    c[0] -= c[3];
    c[1] += c[2];
}

/// InvTodd (Table 162).
fn inv_todd(c: &mut [i64; 4]) {
    c[1] += c[3];
    c[0] -= c[2];
    c[3] -= c[1] >> 1;
    c[2] += (c[0] + 1) >> 1;
    c[0] -= (3 * c[1] + 4) >> 3;
    c[1] += (3 * c[0] + 4) >> 3;
    c[2] -= (3 * c[3] + 4) >> 3;
    c[3] += (3 * c[2] + 4) >> 3;
    c[2] -= (c[1] + 1) >> 1;
    c[3] = ((c[0] + 1) >> 1) - c[3];
    c[1] += c[2];
    c[0] -= c[3];
}

/// InvToddodd (Table 163).
fn inv_toddodd(c: &mut [i64; 4]) {
    c[3] += c[0];
    c[2] -= c[1];
    let t1 = c[3] >> 1;
    let t2 = c[2] >> 1;
    c[0] -= t1;
    c[1] += t2;
    c[0] -= (c[1] * 3 + 3) >> 3;
    c[1] += (c[0] * 3 + 3) >> 2;
    c[0] -= (c[1] * 3 + 4) >> 3;
    c[1] -= t2;
    c[0] += t1;
    c[2] += c[1];
    c[3] -= c[0];
    c[1] = -c[1];
    c[2] = -c[2];
}

fn on4(c: &mut [i64; 16], at: [usize; 4], f: impl Fn(&mut [i64; 4])) {
    let mut l = at.map(|i| c[i]);
    f(&mut l);
    for k in 0..4 {
        c[at[k]] = l[k];
    }
}

fn on2(c: &mut [i64; 16], at: [usize; 2], f: impl Fn(&mut [i64; 2])) {
    let mut l = at.map(|i| c[i]);
    f(&mut l);
    c[at[0]] = l[0];
    c[at[1]] = l[1];
}

/// InvPermArr (Table 164).
const INV_PERM: [usize; 16] = [0, 8, 4, 13, 2, 15, 3, 14, 1, 12, 5, 9, 7, 11, 6, 10];

/// ICT4x4 (Table 160) on 16 values in raster order.
pub(super) fn ict4x4(c: &mut [i64; 16]) {
    let mut t = [0i64; 16];
    for i in 0..16 {
        t[INV_PERM[i]] = c[i];
    }
    *c = t;
    on4(c, [0, 1, 4, 5], |l| t2x2h(l, 1));
    on4(c, [2, 3, 6, 7], inv_todd);
    on4(c, [8, 12, 9, 13], inv_todd);
    on4(c, [10, 11, 14, 15], inv_toddodd);
    on4(c, [0, 3, 12, 15], |l| t2x2h(l, 0));
    on4(c, [5, 6, 9, 10], |l| t2x2h(l, 0));
    on4(c, [1, 2, 13, 14], |l| t2x2h(l, 0));
    on4(c, [4, 7, 8, 11], |l| t2x2h(l, 0));
}

/// T2pt (Table 167).
pub(super) fn t2pt(c: &mut [i64; 2]) {
    c[0] -= (c[1] + 1) >> 1;
    c[1] += c[0];
}

/// InvRotate (Table 172).
fn inv_rotate(c: &mut [i64; 2]) {
    c[0] -= (c[1] + 1) >> 1;
    c[1] += (c[0] + 1) >> 1;
}

/// InvScale (Table 173).
fn inv_scale(c: &mut [i64; 2]) {
    c[0] += c[1];
    c[1] = (c[0] >> 1) - c[1];
    c[0] += (c[1] * 3) >> 3;
    c[1] += (c[0] * 3) >> 4;
    c[1] += c[0] >> 7;
    c[1] -= c[0] >> 10;
}

/// T2x2hPOST (Table 174).
fn t2x2h_post(c: &mut [i64; 4]) {
    c[1] -= c[2];
    c[0] += (c[3] * 3 + 4) >> 3;
    c[3] -= c[1] >> 1;
    c[2] = ((c[0] - c[1]) >> 1) - c[2];
    c.swap(2, 3);
    c[0] -= c[3];
    c[1] += c[2];
}

/// InvToddoddPOST (Table 175).
fn inv_toddodd_post(c: &mut [i64; 4]) {
    c[3] += c[0];
    c[2] -= c[1];
    let t1 = c[3] >> 1;
    let t2 = c[2] >> 1;
    c[0] -= t1;
    c[1] += t2;
    c[0] -= (c[1] * 3 + 6) >> 3;
    c[1] += (c[0] * 3 + 2) >> 2;
    c[0] -= (c[1] * 3 + 4) >> 3;
    c[1] -= t2;
    c[0] += t1;
    c[2] += c[1];
    c[3] -= c[0];
}

/// OverlapPostFilter4x4 (Table 168).
fn post4x4(c: &mut [i64; 16]) {
    on4(c, [0, 3, 12, 15], |l| t2x2h(l, 0));
    on4(c, [1, 2, 13, 14], |l| t2x2h(l, 0));
    on4(c, [4, 7, 8, 11], |l| t2x2h(l, 0));
    on4(c, [5, 6, 9, 10], |l| t2x2h(l, 0));
    on2(c, [13, 12], inv_rotate);
    on2(c, [9, 8], inv_rotate);
    on2(c, [7, 3], inv_rotate);
    on2(c, [6, 2], inv_rotate);
    on4(c, [10, 11, 14, 15], inv_toddodd_post);
    on2(c, [0, 15], inv_scale);
    on2(c, [1, 14], inv_scale);
    on2(c, [4, 11], inv_scale);
    on2(c, [5, 10], inv_scale);
    on4(c, [0, 3, 12, 15], t2x2h_post);
    on4(c, [1, 2, 13, 14], t2x2h_post);
    on4(c, [4, 7, 8, 11], t2x2h_post);
    on4(c, [5, 6, 9, 10], t2x2h_post);
}

/// OverlapPostFilter4 (Table 169).
fn post4(c: &mut [i64; 4]) {
    c[0] += c[3];
    c[1] += c[2];
    c[3] -= (c[0] + 1) >> 1;
    c[2] -= (c[1] + 1) >> 1;
    let mut a = [c[0], c[3]];
    inv_scale(&mut a);
    [c[0], c[3]] = a;
    let mut a = [c[1], c[2]];
    inv_scale(&mut a);
    [c[1], c[2]] = a;
    c[0] += (c[3] * 3 + 4) >> 3;
    c[1] += (c[2] * 3 + 4) >> 3;
    c[3] -= c[0] >> 1;
    c[2] -= c[1] >> 1;
    c[0] += c[3];
    c[1] += c[2];
    c[3] = -c[3];
    c[2] = -c[2];
    let mut a = [c[2], c[3]];
    inv_rotate(&mut a);
    [c[2], c[3]] = a;
    c[3] += (c[0] + 1) >> 1;
    c[2] += (c[1] + 1) >> 1;
    c[0] -= c[3];
    c[1] -= c[2];
}

/// OverlapPostFilter2x2 (Table 170).
fn post2x2(c: &mut [i64; 4]) {
    c[0] += c[3];
    c[1] += c[2];
    c[3] -= (c[0] + 1) >> 1;
    c[2] -= (c[1] + 1) >> 1;
    c[1] += (c[0] + 2) >> 2;
    c[0] += (c[1] + 1) >> 1;
    c[0] += c[1] >> 5;
    c[0] += c[1] >> 9;
    c[0] += c[1] >> 13;
    c[1] += (c[0] + 2) >> 2;
    c[3] += (c[0] + 1) >> 1;
    c[2] += (c[1] + 1) >> 1;
    c[0] -= c[3];
    c[1] -= c[2];
}

/// OverlapPostFilter2 (Table 171).
fn post2(c: &mut [i64; 2]) {
    c[1] += (c[0] + 2) >> 2;
    c[0] += (c[1] + 1) >> 1;
    c[0] += c[1] >> 5;
    c[0] += c[1] >> 9;
    c[0] += c[1] >> 13;
    c[1] += (c[0] + 2) >> 2;
}

/// A region of a plane the overlap filters treat as one picture: a hard tile, or the whole
/// plane when tiles are soft (the soft-tile seams of Tables 153-159 come to the same filters as
/// one plane with no seams). In samples, each side a multiple of the block size.
#[derive(Clone, Copy)]
pub(super) struct Region {
    pub x0: usize,
    pub x1: usize,
    pub y0: usize,
    pub y1: usize,
}

/// The overlap filtering of a plane whose blocks are 4 x 4 (9.9.6, and 9.9.3.2 where each
/// macroblock's 16 DC and LP coefficients are one block): the 4 x 4 filter across every inner
/// corner, the 4-point filter along the two outer rows and columns, and the corners.
pub(super) fn overlap4(g: &mut Grid, r: Region) {
    let (x0, x1, y0, y1) = (r.x0, r.x1, r.y0, r.y1);
    let mut y = y0 + 2;
    while y + 2 < y1 {
        let mut x = x0 + 2;
        while x + 2 < x1 {
            g.apply(Grid::square(x, y), post4x4);
            x += 4;
        }
        // the left and right two columns, each a 4-point filter down across the seam
        for xx in [x0, x0 + 1, x1 - 2, x1 - 1] {
            g.apply([(xx, y), (xx, y + 1), (xx, y + 2), (xx, y + 3)], post4);
        }
        y += 4;
    }
    let mut x = x0 + 2;
    while x + 2 < x1 {
        for yy in [y0, y0 + 1, y1 - 2, y1 - 1] {
            g.apply([(x, yy), (x + 1, yy), (x + 2, yy), (x + 3, yy)], post4);
        }
        x += 4;
    }
    for (cx, cy) in [(x0, y0), (x1 - 2, y0), (x0, y1 - 2), (x1 - 2, y1 - 2)] {
        g.apply([(cx, cy), (cx + 1, cy), (cx, cy + 1), (cx + 1, cy + 1)], post4);
    }
}

/// The first level overlap filtering of 4:2:0 and 4:2:2 chroma (9.9.3.3 and 9.9.3.4), whose
/// blocks are 2 x 2 coefficients (one 4:2:0 macroblock; half a 4:2:2 one): the 2 x 2 filter
/// across every inner corner, the 2-point filter along the outer rows and columns, and at the
/// four corners the adjacent coefficient residual (the corner taken as its difference from its
/// neighbour while the filters run).
pub(super) fn overlap2(g: &mut Grid, r: Region) {
    let (x0, x1, y0, y1) = (r.x0, r.x1, r.y0, r.y1);
    let corners = |g: &mut Grid, sign: i64| {
        for (a, b) in [((x0, y0), (x0 + 1, y0)), ((x1 - 1, y0), (x1 - 2, y0)), ((x0, y1 - 1), (x0 + 1, y1 - 1)), ((x1 - 1, y1 - 1), (x1 - 2, y1 - 1))] {
            let [p, q] = g.take([a, b]);
            g.put([a], [p + sign * q]);
        }
    };
    corners(g, -1);
    let mut y = y0 + 1;
    while y + 1 < y1 {
        let mut x = x0 + 1;
        while x + 1 < x1 {
            g.apply([(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)], post2x2);
            x += 2;
        }
        for xx in [x0, x1 - 1] {
            g.apply([(xx, y), (xx, y + 1)], post2);
        }
        y += 2;
    }
    let mut x = x0 + 1;
    while x + 1 < x1 {
        for yy in [y0, y1 - 1] {
            g.apply([(x, yy), (x + 1, yy)], post2);
        }
        x += 2;
    }
    corners(g, 1);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lone DC coefficient comes back as a flat block, as the transform's purpose says.
    #[test]
    fn a_dc_alone_gives_a_flat_block() {
        let mut c = [0i64; 16];
        c[0] = 64;
        ict4x4(&mut c);
        assert!(c.iter().all(|&v| v == c[0]), "{c:?}");
    }

    /// The overlap filters leave a flat plane flat (within their rounding) and the rest alone.
    #[test]
    fn overlap_keeps_a_flat_plane_flat_and_its_region_alone() {
        // the post-filter has a gain (the encoder's pre-filter scales down): a flat plane stays
        // flat but for rounding, and nothing outside the region is touched
        let spread = |v: &[i32]| v.iter().max().unwrap() - v.iter().min().unwrap();
        let mut v = vec![100i32; 20 * 16];
        let mut g = Grid { v: &mut v, w: 20 };
        overlap4(&mut g, Region { x0: 4, x1: 20, y0: 4, y1: 16 });
        let inside: Vec<i32> = (4..16).flat_map(|y| (4..20).map(move |x| (x, y))).map(|(x, y)| v[y * 20 + x]).collect();
        assert!(spread(&inside) <= 1 && inside[0] > 100, "{inside:?}");
        assert!((0..16).all(|y| (0..20).all(|x| (x >= 4 && y >= 4) || v[y * 20 + x] == 100)));
        let mut v = vec![-37i32; 8 * 6];
        let mut g = Grid { v: &mut v, w: 8 };
        overlap2(&mut g, Region { x0: 0, x1: 8, y0: 0, y1: 6 });
        assert!(spread(&v) <= 3, "{v:?}");
    }

    /// Wild values wrap rather than overflow.
    #[test]
    fn the_largest_values_do_not_overflow() {
        let mut c = [i32::MAX as i64; 16];
        ict4x4(&mut c);
        post4x4(&mut c);
        let mut v = vec![i32::MIN; 64];
        let mut g = Grid { v: &mut v, w: 8 };
        overlap4(&mut g, Region { x0: 0, x1: 8, y0: 0, y1: 8 });
        overlap2(&mut g, Region { x0: 0, x1: 8, y0: 0, y1: 8 });
    }
}
