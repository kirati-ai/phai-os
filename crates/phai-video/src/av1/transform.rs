//! The inverse transforms (7.13): the butterflies B and H, the inverse DCT (4-64), ADST (4-16),
//! identity (4-32) and Walsh-Hadamard, and the 2D inverse transform of a block (7.13.3), each
//! step as the spec writes it.

use super::consts::*;
use super::tables::{COS128_LOOKUP, TRANSFORM_ROW_SHIFT, TX_HEIGHT_LOG2, TX_WIDTH_LOG2};

#[inline]
fn round2(x: i64, n: u32) -> i64 {
    if n == 0 {
        x
    } else {
        (x + (1 << (n - 1))) >> n
    }
}

/// brev (7.13.2.1).
fn brev(num_bits: u32, x: usize) -> usize {
    let mut t = 0;
    for i in 0..num_bits {
        let bit = (x >> i) & 1;
        t += bit << (num_bits - 1 - i);
    }
    t
}

/// cos128 and sin128 (7.13.2.1).
#[inline]
fn cos128(angle: i32) -> i64 {
    let a = (angle & 255) as usize;
    (if a <= 64 {
        COS128_LOOKUP[a]
    } else if a <= 128 {
        -COS128_LOOKUP[128 - a]
    } else if a <= 192 {
        -COS128_LOOKUP[a - 128]
    } else {
        COS128_LOOKUP[256 - a]
    }) as i64
}

#[inline]
fn sin128(angle: i32) -> i64 {
    cos128(angle - 64)
}

/// The butterfly rotation B( a, b, angle, flip ) (7.13.2.1).
#[inline]
fn bf(t: &mut [i32], a: usize, b: usize, angle: i32, flip: bool) {
    let x = t[a] as i64 * cos128(angle) - t[b] as i64 * sin128(angle);
    let y = t[a] as i64 * sin128(angle) + t[b] as i64 * cos128(angle);
    t[a] = round2(x, 12) as i32;
    t[b] = round2(y, 12) as i32;
    if flip {
        t.swap(a, b);
    }
}

/// The Hadamard rotation H( a, b, flip, r ) (7.13.2.1).
#[inline]
fn hd(t: &mut [i32], a: usize, b: usize, flip: bool, r: u32) {
    let (a, b) = if flip { (b, a) } else { (a, b) };
    let x = t[a] as i64;
    let y = t[b] as i64;
    let lo = -(1i64 << (r - 1));
    let hi = (1i64 << (r - 1)) - 1;
    t[a] = (x + y).clamp(lo, hi) as i32;
    t[b] = (x - y).clamp(lo, hi) as i32;
}

/// The inverse DCT (7.13.2.2 and 7.13.2.3) on t[0..1<<n].
pub fn idct(t: &mut [i32], n: u32, r: u32) {
    let n0 = 1usize << n;
    let mut copy = [0i32; 64];
    copy[..n0].copy_from_slice(&t[..n0]);
    for i in 0..n0 {
        t[i] = copy[brev(n, i)];
    }
    if n == 6 {
        for i in 0..16 {
            bf(t, 32 + i, 63 - i, 63 - 4 * brev(4, i) as i32, false);
        }
    }
    if n >= 5 {
        for i in 0..8 {
            bf(t, 16 + i, 31 - i, 6 + ((brev(3, 7 - i) as i32) << 3), false);
        }
    }
    if n == 6 {
        for i in 0..16 {
            hd(t, 32 + i * 2, 33 + i * 2, i & 1 == 1, r);
        }
    }
    if n >= 4 {
        for i in 0..4 {
            bf(t, 8 + i, 15 - i, 12 + ((brev(2, 3 - i) as i32) << 4), false);
        }
    }
    if n >= 5 {
        for i in 0..8 {
            hd(t, 16 + 2 * i, 17 + 2 * i, i & 1 == 1, r);
        }
    }
    if n == 6 {
        for i in 0..4 {
            for j in 0..2 {
                bf(t, 62 - i * 4 - j, 33 + i * 4 + j, 60 - 16 * brev(2, i) as i32 + 64 * j as i32, true);
            }
        }
    }
    if n >= 3 {
        for i in 0..2 {
            bf(t, 4 + i, 7 - i, 56 - 32 * i as i32, false);
        }
    }
    if n >= 4 {
        for i in 0..4 {
            hd(t, 8 + 2 * i, 9 + 2 * i, i & 1 == 1, r);
        }
    }
    if n >= 5 {
        for i in 0..2 {
            for j in 0..2 {
                bf(t, 30 - 4 * i - j, 17 + 4 * i + j, 24 + ((j as i32) << 6) + ((1 - i as i32) << 5), true);
            }
        }
    }
    if n == 6 {
        for i in 0..8 {
            for j in 0..2 {
                hd(t, 32 + i * 4 + j, 35 + i * 4 - j, i & 1 == 1, r);
            }
        }
    }
    for i in 0..2 {
        bf(t, 2 * i, 2 * i + 1, 32 + 16 * i as i32, i == 0);
    }
    if n >= 3 {
        for i in 0..2 {
            hd(t, 4 + 2 * i, 5 + 2 * i, i == 1, r);
        }
    }
    if n >= 4 {
        for i in 0..2 {
            bf(t, 14 - i, 9 + i, 48 + 64 * i as i32, true);
        }
    }
    if n >= 5 {
        for i in 0..4 {
            for j in 0..2 {
                hd(t, 16 + 4 * i + j, 19 + 4 * i - j, i & 1 == 1, r);
            }
        }
    }
    if n == 6 {
        for i in 0..2 {
            for j in 0..4 {
                bf(t, 61 - i * 8 - j, 34 + i * 8 + j, 56 - i as i32 * 32 + (j as i32 >> 1) * 64, true);
            }
        }
    }
    for i in 0..2 {
        hd(t, i, 3 - i, false, r);
    }
    if n >= 3 {
        bf(t, 6, 5, 32, true);
    }
    if n >= 4 {
        for i in 0..2 {
            for j in 0..2 {
                hd(t, 8 + 4 * i + j, 11 + 4 * i - j, i == 1, r);
            }
        }
    }
    if n >= 5 {
        for i in 0..4 {
            bf(t, 29 - i, 18 + i, 48 + (i as i32 >> 1) * 64, true);
        }
    }
    if n == 6 {
        for i in 0..4 {
            for j in 0..4 {
                hd(t, 32 + 8 * i + j, 39 + 8 * i - j, i & 1 == 1, r);
            }
        }
    }
    if n >= 3 {
        for i in 0..4 {
            hd(t, i, 7 - i, false, r);
        }
    }
    if n >= 4 {
        for i in 0..2 {
            bf(t, 13 - i, 10 + i, 32, true);
        }
    }
    if n >= 5 {
        for i in 0..2 {
            for j in 0..4 {
                hd(t, 16 + i * 8 + j, 23 + i * 8 - j, i == 1, r);
            }
        }
    }
    if n == 6 {
        for i in 0..8 {
            bf(t, 59 - i, 36 + i, if i < 4 { 48 } else { 112 }, true);
        }
    }
    if n >= 4 {
        for i in 0..8 {
            hd(t, i, 15 - i, false, r);
        }
    }
    if n >= 5 {
        for i in 0..4 {
            bf(t, 27 - i, 20 + i, 32, true);
        }
    }
    if n == 6 {
        for i in 0..8 {
            hd(t, 32 + i, 47 - i, false, r);
            hd(t, 48 + i, 63 - i, true, r);
        }
    }
    if n >= 5 {
        for i in 0..16 {
            hd(t, i, 31 - i, false, r);
        }
    }
    if n == 6 {
        for i in 0..8 {
            bf(t, 55 - i, 40 + i, 32, true);
        }
    }
    if n == 6 {
        for i in 0..32 {
            hd(t, i, 63 - i, false, r);
        }
    }
}

/// The ADST input permutation (7.13.2.4).
fn adst_in_perm(t: &mut [i32], n: u32) {
    let n0 = 1usize << n;
    let mut copy = [0i32; 16];
    copy[..n0].copy_from_slice(&t[..n0]);
    for i in 0..n0 {
        let idx = if i & 1 == 1 { i - 1 } else { n0 - i - 1 };
        t[i] = copy[idx];
    }
}

/// The ADST output permutation (7.13.2.5).
fn adst_out_perm(t: &mut [i32], n: u32) {
    let n0 = 1usize << n;
    let mut copy = [0i32; 16];
    copy[..n0].copy_from_slice(&t[..n0]);
    for i in 0..n0 {
        let a = (i >> 3) & 1;
        let b = ((i >> 2) & 1) ^ ((i >> 3) & 1);
        let c = ((i >> 1) & 1) ^ ((i >> 2) & 1);
        let d = (i & 1) ^ ((i >> 1) & 1);
        let idx = ((d << 3) | (c << 2) | (b << 1) | a) >> (4 - n);
        t[i] = if i & 1 == 1 { -copy[idx] } else { copy[idx] };
    }
}

/// The inverse ADST4 (7.13.2.6).
fn iadst4(t: &mut [i32]) {
    const SINPI_1_9: i64 = 1321;
    const SINPI_2_9: i64 = 2482;
    const SINPI_3_9: i64 = 3344;
    const SINPI_4_9: i64 = 3803;
    let (t0, t1, t2, t3) = (t[0] as i64, t[1] as i64, t[2] as i64, t[3] as i64);
    let mut s = [0i64; 7];
    s[0] = SINPI_1_9 * t0;
    s[1] = SINPI_2_9 * t0;
    s[2] = SINPI_3_9 * t1;
    s[3] = SINPI_4_9 * t2;
    s[4] = SINPI_1_9 * t2;
    s[5] = SINPI_2_9 * t3;
    s[6] = SINPI_4_9 * t3;
    let a7 = t0 - t2;
    let b7 = a7 + t3;
    s[0] += s[3];
    s[1] -= s[4];
    s[3] = s[2];
    s[2] = SINPI_3_9 * b7;
    s[0] += s[5];
    s[1] -= s[6];
    let x0 = s[0] + s[3];
    let x1 = s[1] + s[3];
    let x2 = s[2];
    let x3 = s[0] + s[1] - s[3];
    t[0] = round2(x0, 12) as i32;
    t[1] = round2(x1, 12) as i32;
    t[2] = round2(x2, 12) as i32;
    t[3] = round2(x3, 12) as i32;
}

/// The inverse ADST8 (7.13.2.7).
fn iadst8(t: &mut [i32], r: u32) {
    adst_in_perm(t, 3);
    for i in 0..4 {
        bf(t, 2 * i, 2 * i + 1, 60 - 16 * i as i32, true);
    }
    for i in 0..4 {
        hd(t, i, 4 + i, false, r);
    }
    for i in 0..2 {
        bf(t, 4 + 3 * i, 5 + i, 48 - 32 * i as i32, true);
    }
    for i in 0..2 {
        for j in 0..2 {
            hd(t, 4 * j + i, 2 + 4 * j + i, false, r);
        }
    }
    for i in 0..2 {
        bf(t, 2 + 4 * i, 3 + 4 * i, 32, true);
    }
    adst_out_perm(t, 3);
}

/// The inverse ADST16 (7.13.2.8).
fn iadst16(t: &mut [i32], r: u32) {
    adst_in_perm(t, 4);
    for i in 0..8 {
        bf(t, 2 * i, 2 * i + 1, 62 - 8 * i as i32, true);
    }
    for i in 0..8 {
        hd(t, i, 8 + i, false, r);
    }
    for i in 0..2 {
        bf(t, 8 + 2 * i, 9 + 2 * i, 56 - 32 * i as i32, true);
        bf(t, 13 + 2 * i, 12 + 2 * i, 8 + 32 * i as i32, true);
    }
    for i in 0..4 {
        for j in 0..2 {
            hd(t, 8 * j + i, 4 + 8 * j + i, false, r);
        }
    }
    for i in 0..2 {
        for j in 0..2 {
            bf(t, 4 + 8 * j + 3 * i, 5 + 8 * j + i, 48 - 32 * i as i32, true);
        }
    }
    for i in 0..2 {
        for j in 0..4 {
            hd(t, 4 * j + i, 2 + 4 * j + i, false, r);
        }
    }
    for i in 0..4 {
        bf(t, 2 + 4 * i, 3 + 4 * i, 32, true);
    }
    adst_out_perm(t, 4);
}

/// The inverse ADST (7.13.2.9).
pub fn iadst(t: &mut [i32], n: u32, r: u32) {
    match n {
        2 => iadst4(t),
        3 => iadst8(t, r),
        _ => iadst16(t, r),
    }
}

/// The inverse identity transforms (7.13.2.11-15).
pub fn iidentity(t: &mut [i32], n: u32) {
    let n0 = 1usize << n;
    match n {
        2 => t[..n0].iter_mut().for_each(|v| *v = round2(*v as i64 * 5793, 12) as i32),
        3 => t[..n0].iter_mut().for_each(|v| *v = v.wrapping_mul(2)),
        4 => t[..n0].iter_mut().for_each(|v| *v = round2(*v as i64 * 11586, 12) as i32),
        _ => t[..n0].iter_mut().for_each(|v| *v = v.wrapping_mul(4)),
    }
}

/// The inverse Walsh-Hadamard transform (7.13.2.10).
pub fn iwht(t: &mut [i32], shift: u32) {
    let mut a = t[0] >> shift;
    let mut c = t[1] >> shift;
    let mut d = t[2] >> shift;
    let mut b = t[3] >> shift;
    a += c;
    d -= b;
    let e = (a - d) >> 1;
    b = e - b;
    c = e - c;
    a -= b;
    d += c;
    t[0] = a;
    t[1] = b;
    t[2] = c;
    t[3] = d;
}

/// The kind of 1D transform the rows (or columns) of a PlaneTxType take.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Dct,
    Adst,
    Identity,
}

fn row_kind(t: u8) -> Kind {
    match t {
        DCT_DCT | ADST_DCT | FLIPADST_DCT | H_DCT => Kind::Dct,
        DCT_ADST | ADST_ADST | DCT_FLIPADST | FLIPADST_FLIPADST | ADST_FLIPADST | FLIPADST_ADST | H_ADST | H_FLIPADST => Kind::Adst,
        _ => Kind::Identity,
    }
}

fn col_kind(t: u8) -> Kind {
    match t {
        DCT_DCT | DCT_ADST | DCT_FLIPADST | V_DCT => Kind::Dct,
        ADST_DCT | ADST_ADST | FLIPADST_DCT | FLIPADST_FLIPADST | ADST_FLIPADST | FLIPADST_ADST | V_ADST | V_FLIPADST => Kind::Adst,
        _ => Kind::Identity,
    }
}

/// The 2D inverse transform (7.13.3): `dequant` (raster, `min(w,32)` wide) into `residual`
/// (raster, w wide).
pub fn inverse_2d(dequant: &[i32], residual: &mut [i32], tx_sz: usize, ptt: u8, lossless: bool, bit_depth: u32) {
    let log2w = TX_WIDTH_LOG2[tx_sz] as u32;
    let log2h = TX_HEIGHT_LOG2[tx_sz] as u32;
    let w = 1usize << log2w;
    let h = 1usize << log2h;
    let tw = w.min(32);
    let row_shift = if lossless { 0 } else { TRANSFORM_ROW_SHIFT[tx_sz] as u32 };
    let col_shift = if lossless { 0 } else { 4 };
    let row_clamp = bit_depth + 8;
    let col_clamp = (bit_depth + 6).max(16);
    let rk = row_kind(ptt);
    let ck = col_kind(ptt);
    let mut t = [0i32; 64];
    let lo = -(1i64 << (col_clamp - 1));
    let hi = (1i64 << (col_clamp - 1)) - 1;
    for i in 0..h {
        if i >= 32 {
            residual[i * w..i * w + w].fill(0);
            continue;
        }
        let row = &dequant[i * tw..i * tw + tw];
        if !lossless && row.iter().all(|&v| v == 0) {
            residual[i * w..i * w + w].fill(0);
            continue;
        }
        t[..w].fill(0);
        t[..tw].copy_from_slice(row);
        if log2w.abs_diff(log2h) == 1 {
            for v in t[..w].iter_mut() {
                *v = round2(*v as i64 * 2896, 12) as i32;
            }
        }
        if lossless {
            iwht(&mut t, 2);
        } else {
            match rk {
                Kind::Dct => idct(&mut t, log2w, row_clamp),
                Kind::Adst => iadst(&mut t, log2w, row_clamp),
                Kind::Identity => iidentity(&mut t, log2w),
            }
        }
        for j in 0..w {
            residual[i * w + j] = (round2(t[j] as i64, row_shift)).clamp(lo, hi) as i32;
        }
    }
    if lossless {
        // the column clamp applies between, as for the other transforms
    }
    for j in 0..w {
        for i in 0..h {
            t[i] = residual[i * w + j];
        }
        if lossless {
            iwht(&mut t, 0);
        } else {
            match ck {
                Kind::Dct => idct(&mut t, log2h, col_clamp),
                Kind::Adst => iadst(&mut t, log2h, col_clamp),
                Kind::Identity => iidentity(&mut t, log2h),
            }
        }
        for i in 0..h {
            residual[i * w + j] = round2(t[i] as i64, col_shift) as i32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small deterministic random source for the tests.
    fn rng(seed: &mut u64) -> i32 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((*seed >> 33) as i32 % 2001) - 1000
    }

    /// The inverse DCT of 7.13.2.3 agrees with the DCT it approximates
    /// (x[j] = X[0]/sqrt(2) + sum X[k] cos(pi (2j+1) k / 2N)) within rounding, at every size.
    #[test]
    fn idct_is_a_dct() {
        let mut seed = 1;
        for n in 2..=6u32 {
            let size = 1usize << n;
            let mut worst = 0f64;
            for _ in 0..200 {
                let x: Vec<i32> = (0..size).map(|_| rng(&mut seed)).collect();
                let mut t = [0i32; 64];
                t[..size].copy_from_slice(&x);
                idct(&mut t, n, 24);
                for j in 0..size {
                    let mut want = x[0] as f64 / 2f64.sqrt();
                    for (k, &xk) in x.iter().enumerate().skip(1) {
                        want += xk as f64 * (std::f64::consts::PI * (2 * j + 1) as f64 * k as f64 / (2 * size) as f64).cos();
                    }
                    worst = worst.max((want - t[j] as f64).abs());
                }
            }
            assert!(worst < 2.0 + size as f64 / 4.0, "DCT{size}: off by {worst}");
        }
    }

    /// The inverse ADST (7.13.2.6-9) agrees with the sine transform it approximates.
    #[test]
    fn iadst_is_a_dst() {
        let mut seed = 7;
        for n in 2..=4u32 {
            let size = 1usize << n;
            let mut worst = 0f64;
            for _ in 0..200 {
                let x: Vec<i32> = (0..size).map(|_| rng(&mut seed)).collect();
                let mut t = [0i32; 64];
                t[..size].copy_from_slice(&x);
                iadst(&mut t, n, 24);
                for j in 0..size {
                    let mut want = 0f64;
                    for (k, &xk) in x.iter().enumerate() {
                        want += xk as f64
                            * if n == 2 {
                                // ADST4 is the sine transform sin(pi (j+1)(2k+1) / 9) scaled by 2 sqrt(2)/3
                                (std::f64::consts::PI * (j + 1) as f64 * (2 * k + 1) as f64 / 9.0).sin() * 2.0 * 2f64.sqrt() / 3.0
                            } else {
                                (std::f64::consts::PI * (2 * j + 1) as f64 * (2 * k + 1) as f64 / (4 * size) as f64).sin()
                            };
                    }
                    worst = worst.max((want - t[j] as f64).abs());
                }
            }
            println!("ADST{size}: worst {worst}");
            assert!(worst < 2.0 + size as f64 / 4.0, "ADST{size}: off by {worst}");
        }
    }
}
