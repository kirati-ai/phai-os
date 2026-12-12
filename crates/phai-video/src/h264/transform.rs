//! Scaling (dequantisation) and the inverse transforms (8.5.6 to 8.5.13). Blocks are in
//! raster order, c[i * n + j] with i the row and j the column, as the specification's cij.

use super::tables::{NORM4, NORM8, ZIGZAG4, ZIGZAG8};

/// LevelScale4x4 (8-313) for the six 4x4 scaling lists and LevelScale8x8 (8-316) for the
/// two 8x8 lists of 4:2:0 and 4:2:2, by qP % 6, in raster order.
pub struct Scales {
    pub s4: [[[i32; 16]; 6]; 6],
    pub s8: [[[i32; 64]; 6]; 2],
}

/// Scaled coefficients are held within +-2^24: a conforming stream stays within +-2^(7 + bitDepth)
/// (8.5.12.1), and a lying one must not overflow the transforms that follow.
#[inline(always)]
fn lim(v: i64) -> i32 {
    v.clamp(-(1 << 24), 1 << 24) as i32
}

/// normAdjust4x4's class of a position (8-314).
fn class4(i: usize, j: usize) -> usize {
    if i.is_multiple_of(2) && j.is_multiple_of(2) {
        0
    } else if i % 2 == 1 && j % 2 == 1 {
        1
    } else {
        2
    }
}

/// normAdjust8x8's class of a position (8-317).
fn class8(i: usize, j: usize) -> usize {
    if i.is_multiple_of(4) && j.is_multiple_of(4) {
        0
    } else if i % 2 == 1 && j % 2 == 1 {
        1
    } else if i % 4 == 2 && j % 4 == 2 {
        2
    } else if (i.is_multiple_of(4) && j % 2 == 1) || (i % 2 == 1 && j.is_multiple_of(4)) {
        3
    } else if (i.is_multiple_of(4) && j % 4 == 2) || (i % 4 == 2 && j.is_multiple_of(4)) {
        4
    } else {
        5
    }
}

impl Scales {
    /// From the scaling lists in zig-zag order (8.5.6, 8.5.7: lists always use the zig-zag scan).
    pub fn new(l4: &[[u8; 16]; 6], l8: &[[u8; 64]; 6]) -> Box<Scales> {
        let mut s = Box::new(Scales { s4: [[[0; 16]; 6]; 6], s8: [[[0; 64]; 6]; 2] });
        for list in 0..6 {
            for k in 0..16 {
                let pos = ZIGZAG4[k] as usize;
                let (i, j) = (pos / 4, pos % 4);
                for m in 0..6 {
                    s.s4[list][m][pos] = l4[list][k] as i32 * NORM4[m][class4(i, j)] as i32;
                }
            }
        }
        for list in 0..2 {
            for k in 0..64 {
                let pos = ZIGZAG8[k] as usize;
                let (i, j) = (pos / 8, pos % 8);
                for m in 0..6 {
                    s.s8[list][m][pos] = l8[list][k] as i32 * NORM8[m][class8(i, j)] as i32;
                }
            }
        }
        s
    }
}

/// Scaling of a residual 4x4 block (8.5.12.1); the DC is left as it is when `keep_dc` (Intra_16x16
/// luma and chroma, whose DC was scaled with its own transform).
pub fn scale4(c: &mut [i32; 16], ls: &[i32; 16], qp: i32, keep_dc: bool) {
    let start = keep_dc as usize;
    if qp >= 24 {
        let sh = qp / 6 - 4;
        for k in start..16 {
            if c[k] != 0 {
                c[k] = lim((c[k] as i64 * ls[k] as i64) << sh);
            }
        }
    } else {
        let sh = 4 - qp / 6;
        let add = 1 << (3 - qp / 6);
        for k in start..16 {
            if c[k] != 0 {
                c[k] = lim((c[k] as i64 * ls[k] as i64 + add) >> sh);
            }
        }
    }
}

/// Scaling of a residual 8x8 block (8.5.13.1).
pub fn scale8(c: &mut [i32; 64], ls: &[i32; 64], qp: i32) {
    if qp >= 36 {
        let sh = qp / 6 - 6;
        for k in 0..64 {
            if c[k] != 0 {
                c[k] = lim((c[k] as i64 * ls[k] as i64) << sh);
            }
        }
    } else {
        let sh = 6 - qp / 6;
        let add = 1 << (5 - qp / 6);
        for k in 0..64 {
            if c[k] != 0 {
                c[k] = lim((c[k] as i64 * ls[k] as i64 + add) >> sh);
            }
        }
    }
}

/// The inverse 4x4 transform (8.5.12.2), giving the residual r in place.
pub fn idct4(d: &mut [i32; 16]) {
    for i in 0..4 {
        let r = &mut d[i * 4..i * 4 + 4];
        let e0 = r[0] + r[2];
        let e1 = r[0] - r[2];
        let e2 = (r[1] >> 1) - r[3];
        let e3 = r[1] + (r[3] >> 1);
        r[0] = e0 + e3;
        r[1] = e1 + e2;
        r[2] = e1 - e2;
        r[3] = e0 - e3;
    }
    for j in 0..4 {
        let f0 = d[j];
        let f1 = d[4 + j];
        let f2 = d[8 + j];
        let f3 = d[12 + j];
        let g0 = f0 + f2;
        let g1 = f0 - f2;
        let g2 = (f1 >> 1) - f3;
        let g3 = f1 + (f3 >> 1);
        d[j] = (g0 + g3 + 32) >> 6;
        d[4 + j] = (g1 + g2 + 32) >> 6;
        d[8 + j] = (g1 - g2 + 32) >> 6;
        d[12 + j] = (g0 - g3 + 32) >> 6;
    }
}

/// One 8-point pass of the inverse 8x8 transform (8-358 to 8-381).
#[inline(always)]
fn pass8(d: [i32; 8]) -> [i32; 8] {
    let e0 = d[0] + d[4];
    let e1 = -d[3] + d[5] - d[7] - (d[7] >> 1);
    let e2 = d[0] - d[4];
    let e3 = d[1] + d[7] - d[3] - (d[3] >> 1);
    let e4 = (d[2] >> 1) - d[6];
    let e5 = -d[1] + d[7] + d[5] + (d[5] >> 1);
    let e6 = d[2] + (d[6] >> 1);
    let e7 = d[3] + d[5] + d[1] + (d[1] >> 1);
    let f0 = e0 + e6;
    let f1 = e1 + (e7 >> 2);
    let f2 = e2 + e4;
    let f3 = e3 + (e5 >> 2);
    let f4 = e2 - e4;
    let f5 = (e3 >> 2) - e5;
    let f6 = e0 - e6;
    let f7 = e7 - (e1 >> 2);
    [f0 + f7, f2 + f5, f4 + f3, f6 + f1, f6 - f1, f4 - f3, f2 - f5, f0 - f7]
}

/// The inverse 8x8 transform (8.5.13.2), giving the residual r in place.
pub fn idct8(d: &mut [i32; 64]) {
    for i in 0..8 {
        let mut row = [0; 8];
        row.copy_from_slice(&d[i * 8..i * 8 + 8]);
        let o = pass8(row);
        d[i * 8..i * 8 + 8].copy_from_slice(&o);
    }
    for j in 0..8 {
        let mut col = [0; 8];
        for i in 0..8 {
            col[i] = d[i * 8 + j];
        }
        let o = pass8(col);
        for i in 0..8 {
            d[i * 8 + j] = (o[i] + 32) >> 6;
        }
    }
}

/// The Intra_16x16 luma DC: the inverse Hadamard transform and its scaling (8.5.10); c is the
/// 4x4 array of levels, dcY comes back in its place (dcY[i * 4 + j] belongs to the block at row i,
/// column j).
pub fn luma_dc(c: &mut [i32; 16], ls00: i32, qp: i32) {
    let mut f = [0i32; 16];
    // rows then columns of [1 1 1 1; 1 1 -1 -1; 1 -1 -1 1; 1 -1 1 -1]
    for i in 0..4 {
        let r = &c[i * 4..i * 4 + 4];
        let a = r[0] + r[1];
        let b = r[0] - r[1];
        let cc = r[2] + r[3];
        let d = r[2] - r[3];
        f[i * 4] = a + cc;
        f[i * 4 + 1] = a - cc;
        f[i * 4 + 2] = b - d;
        f[i * 4 + 3] = b + d;
    }
    for j in 0..4 {
        let a = f[j] + f[4 + j];
        let b = f[j] - f[4 + j];
        let cc = f[8 + j] + f[12 + j];
        let d = f[8 + j] - f[12 + j];
        f[j] = a + cc;
        f[4 + j] = a - cc;
        f[8 + j] = b - d;
        f[12 + j] = b + d;
    }
    for k in 0..16 {
        let v = f[k] as i64 * ls00 as i64;
        c[k] = lim(if qp >= 36 { v << (qp / 6 - 6) } else { (v + (1 << (5 - qp / 6))) >> (6 - qp / 6) });
    }
}

/// The 4:2:0 chroma DC (8.5.11): c holds c00 c01 c10 c11; dcC in its place.
pub fn chroma_dc420(c: &mut [i32; 8], ls00: i32, qp: i32) {
    let a = c[0] + c[1];
    let b = c[0] - c[1];
    let cc = c[2] + c[3];
    let d = c[2] - c[3];
    let f = [a + cc, b + d, a - cc, b - d];
    for k in 0..4 {
        c[k] = lim(((f[k] as i64 * ls00 as i64) << (qp / 6)) >> 5);
    }
}

/// The 4:2:2 chroma DC (8.5.11): c is 4 rows of 2 in raster order (c[i * 2 + j]); dcC in its
/// place. `ls_dc` is LevelScale4x4(qPDC % 6, 0, 0) with qPDC = qP + 3.
pub fn chroma_dc422(c: &mut [i32; 8], ls_dc: i32, qp_dc: i32) {
    // f = A4 * c * A2
    let mut t = [0i32; 8];
    for j in 0..2 {
        let (c0, c1, c2, c3) = (c[j], c[2 + j], c[4 + j], c[6 + j]);
        t[j] = c0 + c1 + c2 + c3;
        t[2 + j] = c0 + c1 - c2 - c3;
        t[4 + j] = c0 - c1 - c2 + c3;
        t[6 + j] = c0 - c1 + c2 - c3;
    }
    for i in 0..4 {
        let (a, b) = (t[i * 2], t[i * 2 + 1]);
        t[i * 2] = a + b;
        t[i * 2 + 1] = a - b;
    }
    for k in 0..8 {
        let v = t[k] as i64 * ls_dc as i64;
        c[k] = lim(if qp_dc >= 36 { v << (qp_dc / 6 - 6) } else { (v + (1 << (5 - qp_dc / 6))) >> (6 - qp_dc / 6) });
    }
}
