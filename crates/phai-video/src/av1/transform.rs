//! The inverse transforms (7.13): the butterflies B and H, the inverse DCT (4-64), ADST (4-16),
//! identity (4-32) and Walsh-Hadamard, and the 2D inverse transform of a block (7.13.3), each
//! step as the spec writes it.

use super::consts::*;
use super::tables::{COS128_LOOKUP, TRANSFORM_ROW_SHIFT, TX_HEIGHT_LOG2, TX_WIDTH_LOG2};

/// What a transform's values are held in: i32 for 8 and 10 bits (7.13.2's requirements keep
/// every value of a conforming stream within r + 12 <= 30 bits, products included), i64 for 12
/// bits. A stream that breaks them wraps instead of failing.
pub trait Elem: Copy + Default + Ord + Send + Sync + 'static {
    fn of(v: i32) -> Self;
    fn i32(self) -> i32;
    fn mul(self, c: i32) -> Self;
    fn add(self, o: Self) -> Self;
    fn sub(self, o: Self) -> Self;
    fn neg(self) -> Self;
    fn shr(self, n: u32) -> Self;
    fn lim(r: u32) -> (Self, Self);
}

impl Elem for i32 {
    #[inline(always)]
    fn of(v: i32) -> Self {
        v
    }
    #[inline(always)]
    fn i32(self) -> i32 {
        self
    }
    #[inline(always)]
    fn mul(self, c: i32) -> Self {
        self.wrapping_mul(c)
    }
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        self.wrapping_add(o)
    }
    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        self.wrapping_sub(o)
    }
    #[inline(always)]
    fn neg(self) -> Self {
        self.wrapping_neg()
    }
    #[inline(always)]
    fn shr(self, n: u32) -> Self {
        self >> n
    }
    #[inline(always)]
    fn lim(r: u32) -> (Self, Self) {
        let r = r.min(32);
        ((-(1i64 << (r - 1))) as i32, ((1i64 << (r - 1)) - 1) as i32)
    }
}

impl Elem for i64 {
    #[inline(always)]
    fn of(v: i32) -> Self {
        v as i64
    }
    #[inline(always)]
    fn i32(self) -> i32 {
        self as i32
    }
    #[inline(always)]
    fn mul(self, c: i32) -> Self {
        self.wrapping_mul(c as i64)
    }
    #[inline(always)]
    fn add(self, o: Self) -> Self {
        self.wrapping_add(o)
    }
    #[inline(always)]
    fn sub(self, o: Self) -> Self {
        self.wrapping_sub(o)
    }
    #[inline(always)]
    fn neg(self) -> Self {
        self.wrapping_neg()
    }
    #[inline(always)]
    fn shr(self, n: u32) -> Self {
        self >> n
    }
    #[inline(always)]
    fn lim(r: u32) -> (Self, Self) {
        let r = r.min(63);
        (-(1i64 << (r - 1)), (1i64 << (r - 1)) - 1)
    }
}

/// Round2 (4.7) on a transform value.
#[inline(always)]
fn round2<E: Elem>(x: E, n: u32) -> E {
    if n == 0 {
        x
    } else {
        x.add(E::of(1 << (n - 1))).shr(n)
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
fn cos128(angle: i32) -> i32 {
    let a = (angle & 255) as usize;
    if a <= 64 {
        COS128_LOOKUP[a]
    } else if a <= 128 {
        -COS128_LOOKUP[128 - a]
    } else if a <= 192 {
        -COS128_LOOKUP[a - 128]
    } else {
        COS128_LOOKUP[256 - a]
    }
}

#[inline]
fn sin128(angle: i32) -> i32 {
    cos128(angle - 64)
}

/// The array T of 7.13.2 for `l` transforms at once (the lanes): T[k] of lane j is
/// `t[k * l + j]`, so each step of the spec is one loop over the lanes.
pub struct Lanes<'a, E> {
    pub t: &'a mut [E],
    pub l: usize,
    pub tmp: &'a mut [E],
}

impl<E: Elem> Lanes<'_, E> {
    #[inline(always)]
    fn two(&mut self, a: usize, b: usize) -> (&mut [E], &mut [E]) {
        let l = self.l;
        if a < b {
            let (x, y) = self.t.split_at_mut(b * l);
            (&mut x[a * l..a * l + l], &mut y[..l])
        } else {
            let (x, y) = self.t.split_at_mut(a * l);
            (&mut y[..l], &mut x[b * l..b * l + l])
        }
    }

    /// The butterfly rotation B( a, b, angle, flip ) (7.13.2.1).
    #[inline(always)]
    fn bf(&mut self, a: usize, b: usize, angle: i32, flip: bool) {
        let c = cos128(angle);
        let s = sin128(angle);
        let (ra, rb) = self.two(a, b);
        for (pa, pb) in ra.iter_mut().zip(rb.iter_mut()) {
            let (x0, y0) = (*pa, *pb);
            let x = round2(x0.mul(c).sub(y0.mul(s)), 12);
            let y = round2(x0.mul(s).add(y0.mul(c)), 12);
            if flip {
                *pa = y;
                *pb = x;
            } else {
                *pa = x;
                *pb = y;
            }
        }
    }

    /// The Hadamard rotation H( a, b, flip, r ) (7.13.2.1).
    #[inline(always)]
    fn hd(&mut self, a: usize, b: usize, flip: bool, r: u32) {
        let (a, b) = if flip { (b, a) } else { (a, b) };
        let (lo, hi) = E::lim(r);
        let (ra, rb) = self.two(a, b);
        for (pa, pb) in ra.iter_mut().zip(rb.iter_mut()) {
            let (x, y) = (*pa, *pb);
            *pa = x.add(y).clamp(lo, hi);
            *pb = x.sub(y).clamp(lo, hi);
        }
    }

    /// T[i] = (negated when `src` says so) T[src(i)] for i < n0.
    #[inline(always)]
    fn permute(&mut self, n0: usize, src: impl Fn(usize) -> (usize, bool)) {
        let l = self.l;
        self.tmp[..n0 * l].copy_from_slice(&self.t[..n0 * l]);
        for i in 0..n0 {
            let (k, neg) = src(i);
            let from = &self.tmp[k * l..k * l + l];
            let to = &mut self.t[i * l..i * l + l];
            if neg {
                for (d, s) in to.iter_mut().zip(from) {
                    *d = s.neg();
                }
            } else {
                to.copy_from_slice(from);
            }
        }
    }
}

/// The inverse DCT (7.13.2.2 and 7.13.2.3) on t[0..1<<n].
pub fn idct<E: Elem>(t: &mut Lanes<E>, n: u32, r: u32) {
    let n0 = 1usize << n;
    t.permute(n0, |i| (brev(n, i), false));
    if n == 6 {
        for i in 0..16 {
            t.bf(32 + i, 63 - i, 63 - 4 * brev(4, i) as i32, false);
        }
    }
    if n >= 5 {
        for i in 0..8 {
            t.bf(16 + i, 31 - i, 6 + ((brev(3, 7 - i) as i32) << 3), false);
        }
    }
    if n == 6 {
        for i in 0..16 {
            t.hd(32 + i * 2, 33 + i * 2, i & 1 == 1, r);
        }
    }
    if n >= 4 {
        for i in 0..4 {
            t.bf(8 + i, 15 - i, 12 + ((brev(2, 3 - i) as i32) << 4), false);
        }
    }
    if n >= 5 {
        for i in 0..8 {
            t.hd(16 + 2 * i, 17 + 2 * i, i & 1 == 1, r);
        }
    }
    if n == 6 {
        for i in 0..4 {
            for j in 0..2 {
                t.bf(62 - i * 4 - j, 33 + i * 4 + j, 60 - 16 * brev(2, i) as i32 + 64 * j as i32, true);
            }
        }
    }
    if n >= 3 {
        for i in 0..2 {
            t.bf(4 + i, 7 - i, 56 - 32 * i as i32, false);
        }
    }
    if n >= 4 {
        for i in 0..4 {
            t.hd(8 + 2 * i, 9 + 2 * i, i & 1 == 1, r);
        }
    }
    if n >= 5 {
        for i in 0..2 {
            for j in 0..2 {
                t.bf(30 - 4 * i - j, 17 + 4 * i + j, 24 + ((j as i32) << 6) + ((1 - i as i32) << 5), true);
            }
        }
    }
    if n == 6 {
        for i in 0..8 {
            for j in 0..2 {
                t.hd(32 + i * 4 + j, 35 + i * 4 - j, i & 1 == 1, r);
            }
        }
    }
    for i in 0..2 {
        t.bf(2 * i, 2 * i + 1, 32 + 16 * i as i32, i == 0);
    }
    if n >= 3 {
        for i in 0..2 {
            t.hd(4 + 2 * i, 5 + 2 * i, i == 1, r);
        }
    }
    if n >= 4 {
        for i in 0..2 {
            t.bf(14 - i, 9 + i, 48 + 64 * i as i32, true);
        }
    }
    if n >= 5 {
        for i in 0..4 {
            for j in 0..2 {
                t.hd(16 + 4 * i + j, 19 + 4 * i - j, i & 1 == 1, r);
            }
        }
    }
    if n == 6 {
        for i in 0..2 {
            for j in 0..4 {
                t.bf(61 - i * 8 - j, 34 + i * 8 + j, 56 - i as i32 * 32 + (j as i32 >> 1) * 64, true);
            }
        }
    }
    for i in 0..2 {
        t.hd(i, 3 - i, false, r);
    }
    if n >= 3 {
        t.bf(6, 5, 32, true);
    }
    if n >= 4 {
        for i in 0..2 {
            for j in 0..2 {
                t.hd(8 + 4 * i + j, 11 + 4 * i - j, i == 1, r);
            }
        }
    }
    if n >= 5 {
        for i in 0..4 {
            t.bf(29 - i, 18 + i, 48 + (i as i32 >> 1) * 64, true);
        }
    }
    if n == 6 {
        for i in 0..4 {
            for j in 0..4 {
                t.hd(32 + 8 * i + j, 39 + 8 * i - j, i & 1 == 1, r);
            }
        }
    }
    if n >= 3 {
        for i in 0..4 {
            t.hd(i, 7 - i, false, r);
        }
    }
    if n >= 4 {
        for i in 0..2 {
            t.bf(13 - i, 10 + i, 32, true);
        }
    }
    if n >= 5 {
        for i in 0..2 {
            for j in 0..4 {
                t.hd(16 + i * 8 + j, 23 + i * 8 - j, i == 1, r);
            }
        }
    }
    if n == 6 {
        for i in 0..8 {
            t.bf(59 - i, 36 + i, if i < 4 { 48 } else { 112 }, true);
        }
    }
    if n >= 4 {
        for i in 0..8 {
            t.hd(i, 15 - i, false, r);
        }
    }
    if n >= 5 {
        for i in 0..4 {
            t.bf(27 - i, 20 + i, 32, true);
        }
    }
    if n == 6 {
        for i in 0..8 {
            t.hd(32 + i, 47 - i, false, r);
            t.hd(48 + i, 63 - i, true, r);
        }
    }
    if n >= 5 {
        for i in 0..16 {
            t.hd(i, 31 - i, false, r);
        }
    }
    if n == 6 {
        for i in 0..8 {
            t.bf(55 - i, 40 + i, 32, true);
        }
    }
    if n == 6 {
        for i in 0..32 {
            t.hd(i, 63 - i, false, r);
        }
    }
}

/// The ADST input permutation (7.13.2.4).
fn adst_in_perm<E: Elem>(t: &mut Lanes<E>, n: u32) {
    let n0 = 1usize << n;
    t.permute(n0, |i| (if i & 1 == 1 { i - 1 } else { n0 - i - 1 }, false));
}

/// The ADST output permutation (7.13.2.5).
fn adst_out_perm<E: Elem>(t: &mut Lanes<E>, n: u32) {
    let n0 = 1usize << n;
    t.permute(n0, |i| {
        let a = (i >> 3) & 1;
        let b = ((i >> 2) & 1) ^ ((i >> 3) & 1);
        let c = ((i >> 1) & 1) ^ ((i >> 2) & 1);
        let d = (i & 1) ^ ((i >> 1) & 1);
        (((d << 3) | (c << 2) | (b << 1) | a) >> (4 - n), i & 1 == 1)
    });
}

/// The inverse ADST4 (7.13.2.6).
fn iadst4<E: Elem>(t: &mut Lanes<E>) {
    const SINPI_1_9: i32 = 1321;
    const SINPI_2_9: i32 = 2482;
    const SINPI_3_9: i32 = 3344;
    const SINPI_4_9: i32 = 3803;
    let l = t.l;
    let (r0, rest) = t.t.split_at_mut(l);
    let (r1, rest) = rest.split_at_mut(l);
    let (r2, rest) = rest.split_at_mut(l);
    let r3 = &mut rest[..l];
    for j in 0..l {
        let (t0, t1, t2, t3) = (r0[j], r1[j], r2[j], r3[j]);
        let mut s0 = t0.mul(SINPI_1_9);
        let mut s1 = t0.mul(SINPI_2_9);
        let mut s2 = t1.mul(SINPI_3_9);
        let mut s3 = t2.mul(SINPI_4_9);
        let s4 = t2.mul(SINPI_1_9);
        let s5 = t3.mul(SINPI_2_9);
        let s6 = t3.mul(SINPI_4_9);
        let a7 = t0.sub(t2);
        let b7 = a7.add(t3);
        s0 = s0.add(s3);
        s1 = s1.sub(s4);
        s3 = s2;
        s2 = b7.mul(SINPI_3_9);
        s0 = s0.add(s5);
        s1 = s1.sub(s6);
        let x0 = s0.add(s3);
        let x1 = s1.add(s3);
        let x2 = s2;
        let x3 = s0.add(s1).sub(s3);
        r0[j] = round2(x0, 12);
        r1[j] = round2(x1, 12);
        r2[j] = round2(x2, 12);
        r3[j] = round2(x3, 12);
    }
}

/// The inverse ADST8 (7.13.2.7).
fn iadst8<E: Elem>(t: &mut Lanes<E>, r: u32) {
    adst_in_perm(t, 3);
    for i in 0..4 {
        t.bf(2 * i, 2 * i + 1, 60 - 16 * i as i32, true);
    }
    for i in 0..4 {
        t.hd(i, 4 + i, false, r);
    }
    for i in 0..2 {
        t.bf(4 + 3 * i, 5 + i, 48 - 32 * i as i32, true);
    }
    for i in 0..2 {
        for j in 0..2 {
            t.hd(4 * j + i, 2 + 4 * j + i, false, r);
        }
    }
    for i in 0..2 {
        t.bf(2 + 4 * i, 3 + 4 * i, 32, true);
    }
    adst_out_perm(t, 3);
}

/// The inverse ADST16 (7.13.2.8).
fn iadst16<E: Elem>(t: &mut Lanes<E>, r: u32) {
    adst_in_perm(t, 4);
    for i in 0..8 {
        t.bf(2 * i, 2 * i + 1, 62 - 8 * i as i32, true);
    }
    for i in 0..8 {
        t.hd(i, 8 + i, false, r);
    }
    for i in 0..2 {
        t.bf(8 + 2 * i, 9 + 2 * i, 56 - 32 * i as i32, true);
        t.bf(13 + 2 * i, 12 + 2 * i, 8 + 32 * i as i32, true);
    }
    for i in 0..4 {
        for j in 0..2 {
            t.hd(8 * j + i, 4 + 8 * j + i, false, r);
        }
    }
    for i in 0..2 {
        for j in 0..2 {
            t.bf(4 + 8 * j + 3 * i, 5 + 8 * j + i, 48 - 32 * i as i32, true);
        }
    }
    for i in 0..2 {
        for j in 0..4 {
            t.hd(4 * j + i, 2 + 4 * j + i, false, r);
        }
    }
    for i in 0..4 {
        t.bf(2 + 4 * i, 3 + 4 * i, 32, true);
    }
    adst_out_perm(t, 4);
}

/// The inverse ADST (7.13.2.9).
pub fn iadst<E: Elem>(t: &mut Lanes<E>, n: u32, r: u32) {
    match n {
        2 => iadst4(t),
        3 => iadst8(t, r),
        _ => iadst16(t, r),
    }
}

/// The inverse identity transforms (7.13.2.11-15).
pub fn iidentity<E: Elem>(t: &mut Lanes<E>, n: u32) {
    let v = &mut t.t[..(1usize << n) * t.l];
    match n {
        2 => v.iter_mut().for_each(|v| *v = round2(v.mul(5793), 12)),
        3 => v.iter_mut().for_each(|v| *v = v.mul(2)),
        4 => v.iter_mut().for_each(|v| *v = round2(v.mul(11586), 12)),
        _ => v.iter_mut().for_each(|v| *v = v.mul(4)),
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

/// Work space for inverse_2d, kept by each tile.
pub struct TxBuf {
    a32: Vec<i32>,
    b32: Vec<i32>,
    t32: Vec<i32>,
    a64: Vec<i64>,
    b64: Vec<i64>,
    t64: Vec<i64>,
}

impl Default for TxBuf {
    fn default() -> Self {
        TxBuf { a32: vec![0; 4096], b32: vec![0; 4096], t32: vec![0; 4096], a64: Vec::new(), b64: Vec::new(), t64: Vec::new() }
    }
}

/// The 2D inverse transform (7.13.3): `dequant` (raster, `min(w,32)` wide, only its first
/// `rows` rows other than zero) into `residual` (raster, w wide).
#[allow(clippy::too_many_arguments)]
pub fn inverse_2d(dequant: &[i32], rows: usize, residual: &mut [i32], tx_sz: usize, ptt: u8, lossless: bool, bit_depth: u32, buf: &mut TxBuf) {
    if lossless {
        return inverse_wht(dequant, residual);
    }
    if bit_depth <= 10 {
        inverse_lanes::<i32>(dequant, rows, residual, tx_sz, ptt, bit_depth, &mut buf.a32, &mut buf.b32, &mut buf.t32);
    } else {
        if buf.a64.is_empty() {
            buf.a64 = vec![0; 4096];
            buf.b64 = vec![0; 4096];
            buf.t64 = vec![0; 4096];
        }
        inverse_lanes::<i64>(dequant, rows, residual, tx_sz, ptt, bit_depth, &mut buf.a64, &mut buf.b64, &mut buf.t64);
    }
}

/// 7.13.3 for Lossless: the Walsh-Hadamard transform of a 4x4, rows then columns.
fn inverse_wht(dequant: &[i32], residual: &mut [i32]) {
    let mut t = [0i32; 4];
    for i in 0..4 {
        t.copy_from_slice(&dequant[i * 4..i * 4 + 4]);
        iwht(&mut t, 2);
        residual[i * 4..i * 4 + 4].copy_from_slice(&t);
    }
    for j in 0..4 {
        for i in 0..4 {
            t[i] = residual[i * 4 + j];
        }
        iwht(&mut t, 0);
        for i in 0..4 {
            residual[i * 4 + j] = t[i];
        }
    }
}

/// 7.13.3 with the rows' transforms side by side as lanes (the block turned on its side), then
/// the columns' as lanes.
#[allow(clippy::too_many_arguments)]
fn inverse_lanes<E: Elem>(dequant: &[i32], rows: usize, residual: &mut [i32], tx_sz: usize, ptt: u8, bit_depth: u32, a: &mut [E], b: &mut [E], tmp: &mut [E]) {
    let log2w = TX_WIDTH_LOG2[tx_sz] as u32;
    let log2h = TX_HEIGHT_LOG2[tx_sz] as u32;
    let w = 1usize << log2w;
    let h = 1usize << log2h;
    let tw = w.min(32);
    let row_shift = TRANSFORM_ROW_SHIFT[tx_sz] as u32;
    let row_clamp = bit_depth + 8;
    let col_clamp = (bit_depth + 6).max(16);
    let (lo, hi) = E::lim(col_clamp);
    // the rows that are not all zero (the others give zeros)
    let n = rows.min(32).min(h).max(1);
    let a = &mut a[..w * n];
    for (k, col) in a.chunks_exact_mut(n).enumerate() {
        if k < tw {
            for (i, v) in col.iter_mut().enumerate() {
                *v = E::of(dequant[i * tw + k]);
            }
        } else {
            col.fill(E::default());
        }
    }
    if log2w.abs_diff(log2h) == 1 {
        for v in a.iter_mut() {
            *v = round2(v.mul(2896), 12);
        }
    }
    {
        let mut t = Lanes { t: &mut *a, l: n, tmp: &mut *tmp };
        match row_kind(ptt) {
            Kind::Dct => idct(&mut t, log2w, row_clamp),
            Kind::Adst => iadst(&mut t, log2w, row_clamp),
            Kind::Identity => iidentity(&mut t, log2w),
        }
    }
    let b = &mut b[..w * h];
    for (k, col) in a.chunks_exact(n).enumerate() {
        for (i, &v) in col.iter().enumerate() {
            b[i * w + k] = round2(v, row_shift).clamp(lo, hi);
        }
    }
    b[n * w..].fill(E::default());
    {
        let mut t = Lanes { t: &mut *b, l: w, tmp: &mut *tmp };
        match col_kind(ptt) {
            Kind::Dct => idct(&mut t, log2h, col_clamp),
            Kind::Adst => iadst(&mut t, log2h, col_clamp),
            Kind::Identity => iidentity(&mut t, log2h),
        }
    }
    for (r, &v) in residual[..w * h].iter_mut().zip(b.iter()) {
        *r = round2(v, 4).i32();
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
                let mut t = [0i64; 64];
                let mut tmp = [0i64; 64];
                for (d, &v) in t.iter_mut().zip(&x) {
                    *d = v as i64;
                }
                idct(&mut Lanes { t: &mut t, l: 1, tmp: &mut tmp }, n, 24);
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
                let mut t = [0i64; 64];
                let mut tmp = [0i64; 64];
                for (d, &v) in t.iter_mut().zip(&x) {
                    *d = v as i64;
                }
                iadst(&mut Lanes { t: &mut t, l: 1, tmp: &mut tmp }, n, 24);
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
