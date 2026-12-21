//! Scaling and transformation (H.265 8.6.2 to 8.6.6): the scaling of transform coefficient
//! levels with the scaling factors, the inverse DCT of 4 to 32 points and the 4-point DST
//! (the spec's matrices, columns where every coefficient is zero skipped), transform skip with
//! its rotation, the bypass, and the residual DPCM of the range extension.

use crate::params::{ScalingLists, Sps};

/// levelScale (8.6.3)
const LEVEL_SCALE: [i64; 6] = [40, 45, 51, 57, 64, 72];

/// The DST of 8-317 (row k: the k-th basis function).
const DST4: [[i32; 4]; 4] = [[29, 55, 74, 84], [74, 74, 0, -74], [84, -29, -74, 55], [55, -84, 74, -29]];

/// The up-right diagonal scan of a 4x4 and an 8x8 block (6.5.3): (x, y) by position.
pub fn diag(size: usize) -> Vec<(u8, u8)> {
    let mut v = Vec::with_capacity(size * size);
    let (mut x, mut y) = (0i32, 0i32);
    while v.len() < size * size {
        while y >= 0 {
            if (x as usize) < size && (y as usize) < size {
                v.push((x as u8, y as u8));
            }
            y -= 1;
            x += 1;
        }
        y = x;
        x = 0;
    }
    v
}

/// ScalingFactor[ sizeId ][ matrixId ] (7-44 to 7-51) of a set of lists, each n x n, row by row
/// (index y * n + x).
#[derive(Clone)]
pub struct Factors {
    pub f: [[Vec<u8>; 6]; 4],
}

impl Factors {
    pub fn new(sl: &ScalingLists) -> Factors {
        let d4 = diag(4);
        let d8 = diag(8);
        let mut f: [[Vec<u8>; 6]; 4] = Default::default();
        for m in 0..6 {
            let mut a = vec![0u8; 16];
            for (i, &(x, y)) in d4.iter().enumerate() {
                a[y as usize * 4 + x as usize] = sl.lists[0][m][i];
            }
            f[0][m] = a;
            for size_id in 1..4 {
                let n = 4 << size_id;
                let rep = n / 8;
                let mut a = vec![0u8; n * n];
                for (i, &(x, y)) in d8.iter().enumerate() {
                    for j in 0..rep {
                        for k in 0..rep {
                            a[(y as usize * rep + j) * n + x as usize * rep + k] = sl.lists[size_id][m][i];
                        }
                    }
                }
                if size_id >= 2 {
                    a[0] = sl.dc[size_id - 2][m];
                }
                f[size_id][m] = a;
            }
        }
        Factors { f }
    }
}

/// The residual of one transform block (8.6.2): `c` holds TransCoeffLevel (n x n, row by row)
/// and is turned into the residual in place.
pub struct Block<'a> {
    pub sps: &'a Sps,
    pub factors: Option<&'a Factors>,
    pub c_idx: usize,
    pub n: usize,
    /// Qp'Y, Qp'Cb or Qp'Cr
    pub qp: i32,
    pub intra: bool,
    pub transform_skip: bool,
    pub bypass: bool,
    /// residual DPCM: Some(vertical) (8.6.5)
    pub rdpcm: Option<bool>,
}

impl Block<'_> {
    /// Scales and transforms `c` into the residual (8.6.2 to 8.6.5); `max_x`, `max_y` bound the
    /// non-zero levels.
    pub fn residual(&self, c: &mut [i32], max_x: usize, max_y: usize) {
        let n = self.n;
        let sps = self.sps;
        let bit_depth = if self.c_idx == 0 { sps.bit_depth_y } else { sps.bit_depth_c } as i32;
        let ext = sps.extended_precision;
        let log2n = n.trailing_zeros() as i32;
        let rotate = sps.transform_skip_rotation && n == 4 && self.intra;
        let log2_range = if ext { 15.max(bit_depth + 6) } else { 15 };
        let (cmin, cmax) = (-(1i64 << log2_range), (1i64 << log2_range) - 1);
        if self.bypass {
            if rotate {
                c[..16].reverse();
            }
            self.dpcm(c);
            return;
        }
        // 8.6.3
        let bd_shift = bit_depth + log2n + 10 - log2_range;
        let scale = LEVEL_SCALE[(self.qp % 6) as usize] << (self.qp / 6);
        let round = 1i64 << (bd_shift - 1);
        let flat = self.factors.is_none() || (self.transform_skip && n > 4);
        let size_id = log2n as usize - 2;
        let matrix_id = (if self.intra { 0 } else { 3 }) + self.c_idx;
        let fac: &[u8] = if flat { &[] } else { &self.factors.unwrap().f[size_id][matrix_id] };
        for y in 0..=max_y.min(n - 1) {
            for x in 0..=max_x.min(n - 1) {
                let i = y * n + x;
                let l = c[i] as i64;
                if l != 0 {
                    let m = if flat { 16 } else { fac[i] as i64 };
                    c[i] = ((l * m * scale + round) >> bd_shift).clamp(cmin, cmax) as i32;
                }
            }
        }
        let bd_shift2 = (20 - bit_depth).max(if ext { 11 } else { 0 });
        let r = if bd_shift2 > 0 { 1i64 << (bd_shift2 - 1) } else { 0 };
        if self.transform_skip {
            let ts_shift = 5 + log2n;
            if rotate {
                c[..16].reverse();
            }
            for v in c[..n * n].iter_mut() {
                *v = ((((*v as i64) << ts_shift) + r) >> bd_shift2) as i32;
            }
        } else {
            let dst = self.intra && n == 4 && self.c_idx == 0;
            transform(c, n, max_x, max_y, dst, cmin, cmax, bd_shift2);
        }
        self.dpcm(c);
    }

    /// 8.6.5
    fn dpcm(&self, c: &mut [i32]) {
        let n = self.n;
        match self.rdpcm {
            Some(false) => {
                for y in 0..n {
                    for x in 1..n {
                        c[y * n + x] += c[y * n + x - 1];
                    }
                }
            }
            Some(true) => {
                for y in 1..n {
                    for x in 0..n {
                        c[y * n + x] += c[(y - 1) * n + x];
                    }
                }
            }
            None => {}
        }
    }
}

/// The two-stage inverse transform of 8.6.4.1 on an n x n block, row by row, with the rounding
/// shift of 8-299 after it.
fn transform(c: &mut [i32], n: usize, max_x: usize, max_y: usize, dst: bool, cmin: i64, cmax: i64, shift: i32) {
    let r = if shift > 0 { 1i64 << (shift - 1) } else { 0 };
    let step = 32 / n;
    let coef = |k: usize, i: usize| -> i64 {
        if dst {
            DST4[k][i] as i64
        } else {
            DCT32[k * step][i] as i64
        }
    };
    let mut g = [0i64; 32 * 32];
    // columns: e[x][y] = sum over k of coef(k, y) * d[x][k]
    let mx = max_x.min(n - 1);
    let my = max_y.min(n - 1);
    for x in 0..=mx {
        for y in 0..n {
            let mut s = 0i64;
            for k in 0..=my {
                s += coef(k, y) * c[k * n + x] as i64;
            }
            g[y * n + x] = ((s + 64) >> 7).clamp(cmin, cmax);
        }
    }
    // rows: r[x][y] = sum over k of coef(k, x) * g[k][y]
    for y in 0..n {
        for x in 0..n {
            let mut s = 0i64;
            for k in 0..=mx {
                s += coef(k, x) * g[y * n + k];
            }
            c[y * n + x] = ((s + r) >> shift) as i32;
        }
    }
}

/// transMatrix (8-319 to 8-321): row k is the k-th basis function at the 32 positions.
#[rustfmt::skip]
pub static DCT32: [[i8; 32]; 32] = [
    [64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64, 64],
    [90, 90, 88, 85, 82, 78, 73, 67, 61, 54, 46, 38, 31, 22, 13, 4, -4, -13, -22, -31, -38, -46, -54, -61, -67, -73, -78, -82, -85, -88, -90, -90],
    [90, 87, 80, 70, 57, 43, 25, 9, -9, -25, -43, -57, -70, -80, -87, -90, -90, -87, -80, -70, -57, -43, -25, -9, 9, 25, 43, 57, 70, 80, 87, 90],
    [90, 82, 67, 46, 22, -4, -31, -54, -73, -85, -90, -88, -78, -61, -38, -13, 13, 38, 61, 78, 88, 90, 85, 73, 54, 31, 4, -22, -46, -67, -82, -90],
    [89, 75, 50, 18, -18, -50, -75, -89, -89, -75, -50, -18, 18, 50, 75, 89, 89, 75, 50, 18, -18, -50, -75, -89, -89, -75, -50, -18, 18, 50, 75, 89],
    [88, 67, 31, -13, -54, -82, -90, -78, -46, -4, 38, 73, 90, 85, 61, 22, -22, -61, -85, -90, -73, -38, 4, 46, 78, 90, 82, 54, 13, -31, -67, -88],
    [87, 57, 9, -43, -80, -90, -70, -25, 25, 70, 90, 80, 43, -9, -57, -87, -87, -57, -9, 43, 80, 90, 70, 25, -25, -70, -90, -80, -43, 9, 57, 87],
    [85, 46, -13, -67, -90, -73, -22, 38, 82, 88, 54, -4, -61, -90, -78, -31, 31, 78, 90, 61, 4, -54, -88, -82, -38, 22, 73, 90, 67, 13, -46, -85],
    [83, 36, -36, -83, -83, -36, 36, 83, 83, 36, -36, -83, -83, -36, 36, 83, 83, 36, -36, -83, -83, -36, 36, 83, 83, 36, -36, -83, -83, -36, 36, 83],
    [82, 22, -54, -90, -61, 13, 78, 85, 31, -46, -90, -67, 4, 73, 88, 38, -38, -88, -73, -4, 67, 90, 46, -31, -85, -78, -13, 61, 90, 54, -22, -82],
    [80, 9, -70, -87, -25, 57, 90, 43, -43, -90, -57, 25, 87, 70, -9, -80, -80, -9, 70, 87, 25, -57, -90, -43, 43, 90, 57, -25, -87, -70, 9, 80],
    [78, -4, -82, -73, 13, 85, 67, -22, -88, -61, 31, 90, 54, -38, -90, -46, 46, 90, 38, -54, -90, -31, 61, 88, 22, -67, -85, -13, 73, 82, 4, -78],
    [75, -18, -89, -50, 50, 89, 18, -75, -75, 18, 89, 50, -50, -89, -18, 75, 75, -18, -89, -50, 50, 89, 18, -75, -75, 18, 89, 50, -50, -89, -18, 75],
    [73, -31, -90, -22, 78, 67, -38, -90, -13, 82, 61, -46, -88, -4, 85, 54, -54, -85, 4, 88, 46, -61, -82, 13, 90, 38, -67, -78, 22, 90, 31, -73],
    [70, -43, -87, 9, 90, 25, -80, -57, 57, 80, -25, -90, -9, 87, 43, -70, -70, 43, 87, -9, -90, -25, 80, 57, -57, -80, 25, 90, 9, -87, -43, 70],
    [67, -54, -78, 38, 85, -22, -90, 4, 90, 13, -88, -31, 82, 46, -73, -61, 61, 73, -46, -82, 31, 88, -13, -90, -4, 90, 22, -85, -38, 78, 54, -67],
    [64, -64, -64, 64, 64, -64, -64, 64, 64, -64, -64, 64, 64, -64, -64, 64, 64, -64, -64, 64, 64, -64, -64, 64, 64, -64, -64, 64, 64, -64, -64, 64],
    [61, -73, -46, 82, 31, -88, -13, 90, -4, -90, 22, 85, -38, -78, 54, 67, -67, -54, 78, 38, -85, -22, 90, 4, -90, 13, 88, -31, -82, 46, 73, -61],
    [57, -80, -25, 90, -9, -87, 43, 70, -70, -43, 87, 9, -90, 25, 80, -57, -57, 80, 25, -90, 9, 87, -43, -70, 70, 43, -87, -9, 90, -25, -80, 57],
    [54, -85, -4, 88, -46, -61, 82, 13, -90, 38, 67, -78, -22, 90, -31, -73, 73, 31, -90, 22, 78, -67, -38, 90, -13, -82, 61, 46, -88, 4, 85, -54],
    [50, -89, 18, 75, -75, -18, 89, -50, -50, 89, -18, -75, 75, 18, -89, 50, 50, -89, 18, 75, -75, -18, 89, -50, -50, 89, -18, -75, 75, 18, -89, 50],
    [46, -90, 38, 54, -90, 31, 61, -88, 22, 67, -85, 13, 73, -82, 4, 78, -78, -4, 82, -73, -13, 85, -67, -22, 88, -61, -31, 90, -54, -38, 90, -46],
    [43, -90, 57, 25, -87, 70, 9, -80, 80, -9, -70, 87, -25, -57, 90, -43, -43, 90, -57, -25, 87, -70, -9, 80, -80, 9, 70, -87, 25, 57, -90, 43],
    [38, -88, 73, -4, -67, 90, -46, -31, 85, -78, 13, 61, -90, 54, 22, -82, 82, -22, -54, 90, -61, -13, 78, -85, 31, 46, -90, 67, 4, -73, 88, -38],
    [36, -83, 83, -36, -36, 83, -83, 36, 36, -83, 83, -36, -36, 83, -83, 36, 36, -83, 83, -36, -36, 83, -83, 36, 36, -83, 83, -36, -36, 83, -83, 36],
    [31, -78, 90, -61, 4, 54, -88, 82, -38, -22, 73, -90, 67, -13, -46, 85, -85, 46, 13, -67, 90, -73, 22, 38, -82, 88, -54, -4, 61, -90, 78, -31],
    [25, -70, 90, -80, 43, 9, -57, 87, -87, 57, -9, -43, 80, -90, 70, -25, -25, 70, -90, 80, -43, -9, 57, -87, 87, -57, 9, 43, -80, 90, -70, 25],
    [22, -61, 85, -90, 73, -38, -4, 46, -78, 90, -82, 54, -13, -31, 67, -88, 88, -67, 31, 13, -54, 82, -90, 78, -46, 4, 38, -73, 90, -85, 61, -22],
    [18, -50, 75, -89, 89, -75, 50, -18, -18, 50, -75, 89, -89, 75, -50, 18, 18, -50, 75, -89, 89, -75, 50, -18, -18, 50, -75, 89, -89, 75, -50, 18],
    [13, -38, 61, -78, 88, -90, 85, -73, 54, -31, 4, 22, -46, 67, -82, 90, -90, 82, -67, 46, -22, -4, 31, -54, 73, -85, 90, -88, 78, -61, 38, -13],
    [9, -25, 43, -57, 70, -80, 87, -90, 90, -87, 80, -70, 57, -43, 25, -9, -9, 25, -43, 57, -70, 80, -87, 90, -90, 87, -80, 70, -57, 43, -25, 9],
    [4, -13, 22, -31, 38, -46, 54, -61, 67, -73, 78, -82, 85, -88, 90, -90, 90, -90, 88, -85, 82, -78, 73, -67, 61, -54, 46, -38, 31, -22, 13, -4],
];
