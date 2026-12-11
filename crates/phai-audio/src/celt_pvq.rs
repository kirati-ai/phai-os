//! CELT's shape coding (RFC 6716 4.3.4): the PVQ codebook (the enumeration of 4.3.4.2, written
//! from its counting rule), the bit cache it implies, the splitting of bands (theta, 4.3.4.4),
//! stereo, TF changes and the Hadamard order, folding and its noise, spreading (4.3.4.3), and the
//! collapse masks for anti-collapse.

use std::sync::OnceLock;

use crate::celt_tables::*;
use crate::opus_range::Range;

pub const BITRES: i32 = 3;
const MAX_PSEUDO: usize = 40;
pub const MAX_FINE_BITS: i32 = 8;
pub const FINE_OFFSET: i32 = 21;
const QTHETA_OFFSET: i32 = 4;
const QTHETA_OFFSET_TWOPHASE: i32 = 16;

/// The number of pulses a pseudo-pulse index stands for.
pub fn get_pulses(i: usize) -> usize {
    if i < 8 {
        i
    } else {
        (8 + (i & 7)) << ((i >> 3) - 1)
    }
}

const U_N: usize = 177;
const U_K: usize = 131;

/// U(n, k) of the PVQ enumeration (4.3.4.2), saturated at 2^32 - 1: the vectors of n
/// dimensions and k pulses whose first non-zero is positive and less than... counted by
/// U(n,k) = U(n-1,k) + U(n,k-1) + U(n-1,k-1); V(n,k) = U(n,k) + U(n,k+1).
fn u_table() -> &'static Vec<u32> {
    static T: OnceLock<Vec<u32>> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = vec![0u64; U_N * U_K];
        t[0] = 1;
        for n in 1..U_N {
            for k in 1..U_K {
                let v = t[(n - 1) * U_K + k] + t[n * U_K + k - 1] + t[(n - 1) * U_K + k - 1];
                t[n * U_K + k] = v.min(u32::MAX as u64);
            }
        }
        t.into_iter().map(|v| v as u32).collect()
    })
}

pub fn pvq_u(a: usize, b: usize) -> u32 {
    // symmetric: U(n, k) = U(k, n); the table keeps the larger first
    let (n, k) = if a >= b { (a, b) } else { (b, a) };
    if n >= U_N || k >= U_K {
        return u32::MAX;
    }
    u_table()[n * U_K + k]
}

/// V(n, k): how many vectors of n integers have absolute values summing to k (saturated).
pub fn pvq_v(n: usize, k: usize) -> u64 {
    pvq_u(n, k) as u64 + pvq_u(n, k + 1) as u64
}

/// Exactly V(n,k) < 2^32, counted in 128 bits (the codebooks the coder can index).
fn fits_in32(n: usize, k: usize) -> bool {
    let mut row = vec![0u128; k + 2];
    // V(0, 0) = 1, V(0, k > 0) = 0; V(n, k) = V(n-1, k) + V(n, k-1) + V(n-1, k-1)
    row[0] = 1;
    for _ in 0..n {
        let prev = row.clone();
        for kk in 1..=k {
            row[kk] = (prev[kk] + row[kk - 1] + prev[kk - 1]).min(1 << 40);
        }
    }
    row[k] < 1 << 32
}

/// log2 of `val` in 1/2^frac bits, rounded up (as the coder's cost needs).
fn log2_frac(mut val: u32, frac: i32) -> i32 {
    let mut l = 32 - val.leading_zeros() as i32;
    if val & val.wrapping_sub(1) != 0 {
        if l > 16 {
            val = ((val - 1) >> (l - 16)) + 1;
        } else {
            val <<= 16 - l;
        }
        l = (l - 1) << frac;
        let mut f = frac;
        loop {
            let b = (val >> 16) as i32;
            l += b << f;
            val = (val + b as u32) >> b;
            val = (val * val + 0x7FFF) >> 15;
            if f == 0 {
                break;
            }
            f -= 1;
        }
        l + (val > 0x8000) as i32
    } else {
        (l - 1) << frac
    }
}

/// The bit cache (bits for each pseudo-pulse count of each band size) and the caps.
pub struct Cache {
    pub index: [i32; 5 * NB_EBANDS],
    pub bits: Vec<u8>,
    pub caps: [[i32; NB_EBANDS]; 8],
}

pub fn cache() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(build_cache)
}

fn build_cache() -> Cache {
    let mut index = [-1i32; 5 * NB_EBANDS];
    let mut entries: Vec<(usize, usize, usize)> = Vec::new(); // (N, K, where)
    let mut curr = 0usize;
    for i in 0..=4usize {
        for j in 0..NB_EBANDS {
            let n = ((EBANDS[j + 1] - EBANDS[j]) << i) >> 1;
            // a band of the same size seen before shares its entry
            let mut found = -1;
            'k: for k in 0..=i {
                for nn in 0..NB_EBANDS {
                    if k == i && nn >= j {
                        break;
                    }
                    if n == ((EBANDS[nn + 1] - EBANDS[nn]) << k) >> 1 {
                        found = index[k * NB_EBANDS + nn];
                        break 'k;
                    }
                }
            }
            index[i * NB_EBANDS + j] = found;
            if found == -1 && n != 0 {
                let mut k = 0;
                while k < MAX_PSEUDO && fits_in32(n, get_pulses(k + 1)) {
                    k += 1;
                }
                index[i * NB_EBANDS + j] = curr as i32;
                entries.push((n, k, curr));
                curr += k + 1;
            }
        }
    }
    let mut bits = vec![0u8; curr];
    for &(n, k, at) in &entries {
        let maxk = get_pulses(k);
        let mut req = vec![0i32; maxk + 1];
        if n == 1 {
            for r in req.iter_mut().skip(1) {
                *r = 1 << BITRES;
            }
        } else {
            for (kk, r) in req.iter_mut().enumerate().skip(1) {
                *r = log2_frac((pvq_u(n, kk) as u64 + pvq_u(n, kk + 1) as u64) as u32, BITRES);
            }
        }
        for j in 1..=k {
            bits[at + j] = (req[get_pulses(j)] - 1) as u8;
        }
        bits[at] = k as u8;
    }
    // the caps: the most bits a band reliably uses
    let mut caps = [[0i32; NB_EBANDS]; 8];
    for i in 0..=3i32 {
        for c in 1..=2i32 {
            for j in 0..NB_EBANDS {
                let mut n0 = (EBANDS[j + 1] - EBANDS[j]) as i32;
                let max_bits;
                if n0 << i == 1 {
                    max_bits = c * (1 + MAX_FINE_BITS) << BITRES;
                } else {
                    let mut lm0 = 0;
                    if n0 > 2 {
                        n0 >>= 1;
                        lm0 -= 1;
                    } else if n0 <= 1 {
                        lm0 = i.min(1);
                        n0 <<= lm0;
                    }
                    let pc = index[((lm0 + 1) as usize) * NB_EBANDS + j] as usize;
                    let mut mb = bits[pc + bits[pc] as usize] as i32 + 1;
                    let mut n = n0;
                    for k in 0..i - lm0 {
                        mb <<= 1;
                        let offset = ((LOGN[j] + ((lm0 + k) << BITRES)) >> 1) - QTHETA_OFFSET;
                        let num = 459 * ((2 * n - 1) * offset + mb);
                        let den = ((2 * n - 1) << 9) - 459;
                        let qb = ((num + (den >> 1)) / den).min(57);
                        mb += qb;
                        n <<= 1;
                    }
                    if c == 2 {
                        mb <<= 1;
                        let offset = ((LOGN[j] + (i << BITRES)) >> 1) - if n == 2 { QTHETA_OFFSET_TWOPHASE } else { QTHETA_OFFSET };
                        let ndof = 2 * n - 1 - (n == 2) as i32;
                        let p = if n == 2 { 512 } else { 487 };
                        let num = p * (mb + ndof * offset);
                        let den = (ndof << 9) - p;
                        let qb = ((num + (den >> 1)) / den).min(if n == 2 { 64 } else { 61 });
                        mb += qb;
                    }
                    let ndof = c * n + (c == 2 && n > 2) as i32;
                    let mut offset = ((LOGN[j] + (i << BITRES)) >> 1) - FINE_OFFSET;
                    if n == 2 {
                        offset += 1 << BITRES >> 2;
                    }
                    let num = mb + ndof * offset;
                    let den = (ndof - 1) << BITRES;
                    let qb = ((num + (den >> 1)) / den).min(MAX_FINE_BITS);
                    mb += c * qb << BITRES;
                    max_bits = mb;
                }
                let w = (EBANDS[j + 1] - EBANDS[j]) as i32;
                let v = (4 * max_bits / (c * (w << i))) - 64;
                caps[(2 * i + c - 1) as usize][j] = v.clamp(0, 255);
            }
        }
    }
    Cache { index, bits, caps }
}

/// The cache row of band `band` at `lm` (-1 to 3).
pub fn cache_row(lm: i32, band: usize) -> &'static [u8] {
    let c = cache();
    let i = c.index[((lm + 1) as usize) * NB_EBANDS + band];
    if i < 0 {
        return &[0];
    }
    &c.bits[i as usize..]
}

pub fn bits2pulses(cache: &[u8], bits: i32) -> usize {
    let (mut lo, mut hi) = (0usize, cache[0] as usize);
    let bits = bits - 1;
    for _ in 0..6 {
        let mid = (lo + hi + 1) >> 1;
        if cache[mid] as i32 >= bits {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let low = if lo == 0 { -1 } else { cache[lo] as i32 };
    if bits - low <= cache[hi] as i32 - bits {
        lo
    } else {
        hi
    }
}

pub fn pulses2bits(cache: &[u8], q: usize) -> i32 {
    if q == 0 {
        0
    } else {
        cache[q] as i32 + 1
    }
}

/// The vector of index `i` among those of n dimensions and k pulses (4.3.4.2's decoding);
/// returns its squared length.
pub(crate) fn cwrsi(mut n: usize, mut k: usize, mut i: u32, y: &mut [i32]) -> f32 {
    let mut yy = 0i64;
    let mut at = 0;
    let mut push = |v: i32, y: &mut [i32]| {
        y[at] = v;
        at += 1;
        yy += v as i64 * v as i64;
    };
    while n > 2 {
        if k >= n {
            let p = pvq_u(n, k + 1);
            let neg = i >= p;
            if neg {
                i -= p;
            }
            let k0 = k;
            let q = pvq_u(n, n);
            let mut p;
            if q > i {
                k = n;
                loop {
                    k -= 1;
                    p = pvq_u(k, n);
                    if p <= i {
                        break;
                    }
                }
            } else {
                p = pvq_u(n, k);
                while p > i {
                    k -= 1;
                    p = pvq_u(n, k);
                }
            }
            i -= p;
            let v = (k0 - k) as i32;
            push(if neg { -v } else { v }, y);
        } else {
            let p = pvq_u(k, n);
            let q = pvq_u(k + 1, n);
            if p <= i && i < q {
                i -= p;
                push(0, y);
            } else {
                let neg = i >= q;
                if neg {
                    i -= q;
                }
                let k0 = k;
                let mut p;
                loop {
                    k -= 1;
                    p = pvq_u(k, n);
                    if p <= i {
                        break;
                    }
                }
                i -= p;
                let v = (k0 - k) as i32;
                push(if neg { -v } else { v }, y);
            }
        }
        n -= 1;
    }
    // n == 2
    let p = 2 * k as u32 + 1;
    let neg = i >= p;
    if neg {
        i -= p;
    }
    let k0 = k;
    k = ((i + 1) >> 1) as usize;
    if k > 0 {
        i -= 2 * k as u32 - 1;
    }
    let v = (k0 - k) as i32;
    push(if neg { -v } else { v }, y);
    // n == 1
    let v = k as i32;
    push(if i != 0 { -v } else { v }, y);
    yy as f32
}

/// Reads a PVQ vector (4.3.4.2): its index, uniform among V(n, k).
pub fn decode_pulses(rd: &mut Range, y: &mut [i32], k: usize) -> f32 {
    let n = y.len();
    if n == 1 {
        let s = rd.bits(1);
        y[0] = if s == 1 { -(k as i32) } else { k as i32 };
        return (k * k) as f32;
    }
    let v = pvq_v(n, k).min(u32::MAX as u64) as u32;
    let i = rd.uint(v);
    cwrsi(n, k, i.min(v.saturating_sub(1)), y)
}

/// The spreading rotations (4.3.4.3), undone (dir -1) as the decoder does.
fn exp_rotation(x: &mut [f32], dir: i32, stride: usize, k: usize, spread: usize) {
    let len = x.len();
    if 2 * k >= len || spread == 0 {
        return;
    }
    let factor = [15, 10, 5][spread - 1];
    let gain = len as f32 / (len + factor * k) as f32;
    let theta = 0.5 * gain * gain;
    let c = (0.5 * std::f32::consts::PI * theta).cos();
    let s = (0.5 * std::f32::consts::PI * (1.0 - theta)).cos();
    let mut stride2 = 0;
    if len >= 8 * stride {
        stride2 = 1;
        while (stride2 * stride2 + stride2) * stride + (stride >> 2) < len {
            stride2 += 1;
        }
    }
    let l = len / stride;
    for i in 0..stride {
        let xs = &mut x[i * l..(i + 1) * l];
        if dir < 0 {
            if stride2 > 0 {
                rotation1(xs, stride2, s, c);
            }
            rotation1(xs, 1, c, s);
        } else {
            rotation1(xs, 1, c, -s);
            if stride2 > 0 {
                rotation1(xs, stride2, s, -c);
            }
        }
    }
}

fn rotation1(x: &mut [f32], stride: usize, c: f32, s: f32) {
    let len = x.len();
    if len <= stride {
        return;
    }
    for i in 0..len - stride {
        let (x1, x2) = (x[i], x[i + stride]);
        x[i + stride] = c * x2 + s * x1;
        x[i] = c * x1 - s * x2;
    }
    if len < 2 * stride + 1 {
        return;
    }
    for i in (0..len - 2 * stride).rev() {
        let (x1, x2) = (x[i], x[i + stride]);
        x[i + stride] = c * x2 + s * x1;
        x[i] = c * x1 - s * x2;
    }
}

pub fn renormalise(x: &mut [f32], gain: f32) {
    let e: f32 = 1e-15 + x.iter().map(|v| v * v).sum::<f32>();
    let g = gain / e.sqrt();
    x.iter_mut().for_each(|v| *v *= g);
}

fn haar1(x: &mut [f32], n0: usize, stride: usize) {
    let n0 = n0 >> 1;
    let r = std::f32::consts::FRAC_1_SQRT_2;
    for i in 0..stride {
        for j in 0..n0 {
            let a = stride * 2 * j + i;
            let b = stride * (2 * j + 1) + i;
            if b >= x.len() {
                continue;
            }
            let (t1, t2) = (r * x[a], r * x[b]);
            x[a] = t1 + t2;
            x[b] = t1 - t2;
        }
    }
}

fn deinterleave_hadamard(x: &mut [f32], n0: usize, stride: usize, hadamard: bool) {
    let n = n0 * stride;
    let mut tmp = vec![0f32; n];
    if hadamard && stride >= 2 {
        let ord = &ORDERY[stride - 2..];
        for i in 0..stride {
            for j in 0..n0 {
                tmp[ord[i] * n0 + j] = x[j * stride + i];
            }
        }
    } else {
        for i in 0..stride {
            for j in 0..n0 {
                tmp[i * n0 + j] = x[j * stride + i];
            }
        }
    }
    x[..n].copy_from_slice(&tmp);
}

fn interleave_hadamard(x: &mut [f32], n0: usize, stride: usize, hadamard: bool) {
    let n = n0 * stride;
    let mut tmp = vec![0f32; n];
    if hadamard && stride >= 2 {
        let ord = &ORDERY[stride - 2..];
        for i in 0..stride {
            for j in 0..n0 {
                tmp[j * stride + i] = x[ord[i] * n0 + j];
            }
        }
    } else {
        for i in 0..stride {
            for j in 0..n0 {
                tmp[j * stride + i] = x[i * n0 + j];
            }
        }
    }
    x[..n].copy_from_slice(&tmp);
}

pub fn lcg(seed: u32) -> u32 {
    seed.wrapping_mul(1664525).wrapping_add(1013904223)
}

fn isqrt32(v: u32) -> u32 {
    let mut r = (v as f64).sqrt() as u32;
    while (r as u64) * (r as u64) > v as u64 {
        r -= 1;
    }
    while ((r + 1) as u64) * ((r + 1) as u64) <= v as u64 {
        r += 1;
    }
    r
}

fn frac_mul16(a: i32, b: i32) -> i32 {
    (16384 + (a as i16 as i32) * (b as i16 as i32)) >> 15
}

/// cos(pi/2 * x / 16384) in Q15, bit exact (4.3.4.4).
pub fn bitexact_cos(x: i32) -> i32 {
    let tmp = (4096 + x * x) >> 13;
    let x2 = tmp;
    let x2 = (32767 - x2) + frac_mul16(x2, -7651 + frac_mul16(x2, 8277 + frac_mul16(-626, x2)));
    1 + x2
}

pub fn bitexact_log2tan(isin: i32, icos: i32) -> i32 {
    let lc = 32 - (icos as u32).leading_zeros() as i32;
    let ls = 32 - (isin as u32).leading_zeros() as i32;
    let icos = icos << (15 - lc);
    let isin = isin << (15 - ls);
    (ls - lc) * (1 << 11) + frac_mul16(isin, frac_mul16(isin, -2597) + 7932) - frac_mul16(icos, frac_mul16(icos, -2597) + 7932)
}

/// What the band loop shares with the bands.
pub struct Ctx<'a, 'b> {
    pub rd: &'a mut Range<'b>,
    pub band: usize,
    pub spread: usize,
    pub tf_change: i32,
    pub remaining_bits: i32,
    pub seed: u32,
    pub intensity: usize,
}

struct Theta {
    imid: i32,
    iside: i32,
    delta: i32,
    itheta: i32,
    qalloc: i32,
    inv: bool,
}

fn compute_qn(n: usize, b: i32, offset: i32, pulse_cap: i32, stereo: bool) -> i32 {
    const EXP2_TABLE8: [i32; 8] = [16384, 17866, 19483, 21247, 23170, 25267, 27554, 30048];
    let mut n2 = 2 * n as i32 - 1;
    if stereo && n == 2 {
        n2 -= 1;
    }
    let mut qb = (b + n2 * offset) / n2;
    qb = qb.min(b - pulse_cap - (4 << BITRES));
    qb = qb.min(8 << BITRES);
    if qb < (1 << BITRES >> 1) {
        1
    } else {
        let qn = EXP2_TABLE8[(qb & 7) as usize] >> (14 - (qb >> BITRES));
        (qn + 1) >> 1 << 1
    }
}

fn compute_theta(ctx: &mut Ctx, n: usize, b: &mut i32, bb: usize, b0: usize, lm: i32, stereo: bool, fill: &mut u32) -> Theta {
    let i = ctx.band;
    let pulse_cap = LOGN[i] + lm * (1 << BITRES);
    let offset = (pulse_cap >> 1) - if stereo && n == 2 { QTHETA_OFFSET_TWOPHASE } else { QTHETA_OFFSET };
    let mut qn = compute_qn(n, *b, offset, pulse_cap, stereo);
    if stereo && i >= ctx.intensity {
        qn = 1;
    }
    let tell = ctx.rd.tell_frac();
    let mut itheta = 0i32;
    let mut inv = false;
    if qn != 1 {
        if stereo && n > 2 {
            let p0 = 3u32;
            let x0 = qn as u32 / 2;
            let ft = p0 * (x0 + 1) + x0;
            let fs = ctx.rd.decode(ft);
            let x = if fs < (x0 + 1) * p0 { fs / p0 } else { x0 + 1 + (fs - (x0 + 1) * p0) };
            let (fl, fh) = if x <= x0 { (p0 * x, p0 * (x + 1)) } else { ((x - 1 - x0) + (x0 + 1) * p0, (x - x0) + (x0 + 1) * p0) };
            ctx.rd.update(fl, fh.min(ft), ft);
            itheta = x as i32;
        } else if b0 > 1 || stereo {
            itheta = ctx.rd.uint(qn as u32 + 1) as i32;
        } else {
            let h = (qn >> 1) as u32;
            let ft = (h + 1) * (h + 1);
            let fm = ctx.rd.decode(ft);
            let (fl, fs);
            if fm < (h * (h + 1)) >> 1 {
                let t = (isqrt32(8 * fm + 1) - 1) >> 1;
                itheta = t as i32;
                fs = t + 1;
                fl = (t * (t + 1)) >> 1;
            } else {
                let q1 = qn as u32 + 1;
                let t = (2 * q1 - isqrt32(8 * (ft - fm - 1) + 1)) >> 1;
                itheta = t as i32;
                fs = q1 - t;
                fl = ft - (((q1 - t) * (q1 + 1 - t)) >> 1);
            }
            ctx.rd.update(fl, (fl + fs).min(ft), ft);
        }
        itheta = itheta * 16384 / qn;
    } else if stereo {
        if *b > 2 << BITRES && ctx.remaining_bits > 2 << BITRES {
            inv = ctx.rd.bit_logp(2);
        }
        itheta = 0;
    }
    let qalloc = ctx.rd.tell_frac() - tell;
    *b -= qalloc;
    let (imid, iside, delta);
    if itheta == 0 {
        imid = 32767;
        iside = 0;
        *fill &= (1 << bb) - 1;
        delta = -16384;
    } else if itheta == 16384 {
        imid = 0;
        iside = 32767;
        *fill &= ((1 << bb) - 1) << bb;
        delta = 16384;
    } else {
        imid = bitexact_cos(itheta);
        iside = bitexact_cos(16384 - itheta);
        delta = frac_mul16(((n as i32) - 1) << 7, bitexact_log2tan(iside, imid));
    }
    Theta { imid, iside, delta, itheta, qalloc, inv }
}

fn quant_band_n1(ctx: &mut Ctx, x: &mut [f32], y: Option<&mut [f32]>, lowband_out: Option<&mut [f32]>) -> u32 {
    for v in [Some(x.as_mut()), y].into_iter().flatten() {
        let mut sign = 0;
        if ctx.remaining_bits >= 1 << BITRES {
            sign = ctx.rd.bits(1);
            ctx.remaining_bits -= 1 << BITRES;
        }
        v[0] = if sign == 1 { -1.0 } else { 1.0 };
    }
    if let Some(o) = lowband_out {
        o[0] = x[0];
    }
    1
}

fn quant_partition(ctx: &mut Ctx, x: &mut [f32], mut b: i32, bb: usize, lowband: Option<&[f32]>, lm: i32, gain: f32, mut fill: u32) -> u32 {
    let n = x.len();
    let cache = cache_row(lm, ctx.band);
    if lm != -1 && b > cache[cache[0] as usize] as i32 + 12 && n > 2 {
        let n2 = n >> 1;
        let lm2 = lm - 1;
        if bb == 1 {
            fill = (fill & 1) | (fill << 1);
        }
        let bnew = (bb + 1) >> 1;
        let th = compute_theta(ctx, n2, &mut b, bnew, bb, lm2, false, &mut fill);
        let mid = th.imid as f32 / 32768.0;
        let side = th.iside as f32 / 32768.0;
        let mut delta = th.delta;
        if bb > 1 && th.itheta & 0x3fff != 0 {
            if th.itheta > 8192 {
                delta -= delta >> (4 - lm2);
            } else {
                delta = (delta + (((n2 as i32) << BITRES) >> (5 - lm2))).min(0);
            }
        }
        let mbits = ((b - delta) / 2).min(b).max(0);
        let mut sbits = b - mbits;
        let mut mbits = mbits;
        ctx.remaining_bits -= th.qalloc;
        let (xa, ya) = x.split_at_mut(n2);
        let next2 = lowband.map(|l| &l[n2.min(l.len())..]);
        let rebalance0 = ctx.remaining_bits;
        let mut cm;
        if mbits >= sbits {
            cm = quant_partition(ctx, xa, mbits, bnew, lowband, lm2, gain * mid, fill);
            let rebalance = mbits - (rebalance0 - ctx.remaining_bits);
            if rebalance > 3 << BITRES && th.itheta != 0 {
                sbits += rebalance - (3 << BITRES);
            }
            cm |= quant_partition(ctx, ya, sbits, bnew, next2, lm2, gain * side, fill >> bnew) << (bb >> 1);
        } else {
            cm = quant_partition(ctx, ya, sbits, bnew, next2, lm2, gain * side, fill >> bnew) << (bb >> 1);
            let rebalance = sbits - (rebalance0 - ctx.remaining_bits);
            if rebalance > 3 << BITRES && th.itheta != 16384 {
                mbits += rebalance - (3 << BITRES);
            }
            cm |= quant_partition(ctx, xa, mbits, bnew, lowband, lm2, gain * mid, fill);
        }
        cm
    } else {
        let mut q = bits2pulses(cache, b);
        let mut curr = pulses2bits(cache, q);
        ctx.remaining_bits -= curr;
        while ctx.remaining_bits < 0 && q > 0 {
            ctx.remaining_bits += curr;
            q -= 1;
            curr = pulses2bits(cache, q);
            ctx.remaining_bits -= curr;
        }
        if q != 0 {
            let k = get_pulses(q);
            let mut iy = vec![0i32; n];
            let ryy = decode_pulses(ctx.rd, &mut iy, k);
            let g = gain / ryy.max(1e-30).sqrt();
            for (v, &p) in x.iter_mut().zip(&iy) {
                *v = g * p as f32;
            }
            exp_rotation(x, -1, bb, k, ctx.spread);
            if bb <= 1 {
                return 1;
            }
            let n0 = n / bb;
            let mut cm = 0;
            for i in 0..bb {
                if iy[i * n0..(i + 1) * n0].iter().any(|&v| v != 0) {
                    cm |= 1 << i;
                }
            }
            cm
        } else {
            let mask = ((1u64 << bb) - 1) as u32;
            fill &= mask;
            if fill == 0 {
                x.iter_mut().for_each(|v| *v = 0.0);
                0
            } else {
                let cm;
                match lowband {
                    None => {
                        for v in x.iter_mut() {
                            ctx.seed = lcg(ctx.seed);
                            *v = ((ctx.seed as i32) >> 20) as f32;
                        }
                        cm = mask;
                    }
                    Some(l) => {
                        for (j, v) in x.iter_mut().enumerate() {
                            ctx.seed = lcg(ctx.seed);
                            let t = if ctx.seed & 0x8000 != 0 { 1.0 / 256.0 } else { -1.0 / 256.0 };
                            *v = l.get(j).copied().unwrap_or(0.0) + t;
                        }
                        cm = fill;
                    }
                }
                renormalise(x, gain);
                cm
            }
        }
    }
}

const BIT_INTERLEAVE: [u32; 16] = [0, 1, 1, 1, 2, 3, 3, 3, 2, 3, 3, 3, 2, 3, 3, 3];
const BIT_DEINTERLEAVE: [u32; 16] = [0x00, 0x03, 0x0C, 0x0F, 0x30, 0x33, 0x3C, 0x3F, 0xC0, 0xC3, 0xCC, 0xCF, 0xF0, 0xF3, 0xFC, 0xFF];

/// One band of one channel (quant_band): TF changes, the time order, the partition, and back.
pub fn quant_band(ctx: &mut Ctx, x: &mut [f32], b: i32, bb: usize, lowband: Option<Vec<f32>>, lm: i32, lowband_out: Option<&mut [f32]>, gain: f32, fill: u32) -> u32 {
    let n0 = x.len();
    let mut n_b = n0 / bb.max(1);
    let long_blocks = bb == 1;
    if n0 == 1 {
        return quant_band_n1(ctx, x, None, lowband_out);
    }
    let tf_change = ctx.tf_change;
    let recombine = tf_change.max(0) as usize;
    let mut lowband = lowband;
    let mut fill = fill;
    let mut b_cnt = bb;
    for k in 0..recombine {
        if let Some(l) = lowband.as_mut() {
            haar1(l, n0 >> k, 1 << k);
        }
        fill = BIT_INTERLEAVE[(fill & 0xF) as usize] | BIT_INTERLEAVE[((fill >> 4) & 0xF) as usize] << 2;
    }
    b_cnt >>= recombine;
    n_b <<= recombine;
    let mut time_divide = 0;
    let mut tfc = tf_change;
    while n_b & 1 == 0 && tfc < 0 {
        if let Some(l) = lowband.as_mut() {
            haar1(l, n_b, b_cnt);
        }
        fill |= fill << b_cnt;
        b_cnt <<= 1;
        n_b >>= 1;
        time_divide += 1;
        tfc += 1;
    }
    let b0 = b_cnt;
    let n_b0 = n_b;
    if b0 > 1 {
        if let Some(l) = lowband.as_mut() {
            deinterleave_hadamard(l, n_b >> recombine, b0 << recombine, long_blocks);
        }
    }
    let mut cm = quant_partition(ctx, x, b, b_cnt, lowband.as_deref(), lm, gain, fill);
    if b0 > 1 {
        interleave_hadamard(x, n_b >> recombine, b0 << recombine, long_blocks);
    }
    n_b = n_b0;
    b_cnt = b0;
    for _ in 0..time_divide {
        b_cnt >>= 1;
        n_b <<= 1;
        cm |= cm >> b_cnt;
        haar1(x, n_b, b_cnt);
    }
    for k in 0..recombine {
        cm = BIT_DEINTERLEAVE[(cm & 0xF) as usize];
        haar1(x, n0 >> k, 1 << k);
    }
    b_cnt <<= recombine;
    if let Some(o) = lowband_out {
        let s = (n0 as f32).sqrt();
        for (d, v) in o.iter_mut().zip(x.iter()) {
            *d = s * v;
        }
    }
    cm & (((1u64 << b_cnt) - 1) as u32)
}

/// A stereo band (quant_band_stereo): theta between mid and side, then each, then merged.
pub fn quant_band_stereo(ctx: &mut Ctx, x: &mut [f32], y: &mut [f32], b: i32, bb: usize, lowband: Option<Vec<f32>>, lm: i32, lowband_out: Option<&mut [f32]>, fill: u32) -> u32 {
    let n = x.len();
    if n == 1 {
        return quant_band_n1(ctx, x, Some(y), lowband_out);
    }
    let orig_fill = fill;
    let mut fill = fill;
    let mut b = b;
    let th = compute_theta(ctx, n, &mut b, bb, bb, lm, true, &mut fill);
    let mid = th.imid as f32 / 32768.0;
    let side = th.iside as f32 / 32768.0;
    let mut cm;
    if n == 2 {
        let mut sbits = 0;
        if th.itheta != 0 && th.itheta != 16384 {
            sbits = 1 << BITRES;
        }
        let mbits = b - sbits;
        let c = th.itheta > 8192;
        ctx.remaining_bits -= th.qalloc + sbits;
        let mut sign = 0;
        if sbits != 0 {
            sign = ctx.rd.bits(1) as i32;
        }
        let sign = (1 - 2 * sign) as f32;
        if c {
            cm = quant_band(ctx, y, mbits, bb, lowband, lm, lowband_out, 1.0, orig_fill);
            x[0] = -sign * y[1];
            x[1] = sign * y[0];
        } else {
            cm = quant_band(ctx, x, mbits, bb, lowband, lm, lowband_out, 1.0, orig_fill);
            y[0] = -sign * x[1];
            y[1] = sign * x[0];
        }
        x[0] *= mid;
        x[1] *= mid;
        y[0] *= side;
        y[1] *= side;
        for k in 0..2 {
            let t = x[k];
            x[k] = t - y[k];
            y[k] = t + y[k];
        }
    } else {
        let mut mbits = ((b - th.delta) / 2).min(b).max(0);
        let mut sbits = b - mbits;
        ctx.remaining_bits -= th.qalloc;
        let rebalance0 = ctx.remaining_bits;
        if mbits >= sbits {
            cm = quant_band(ctx, x, mbits, bb, lowband, lm, lowband_out, 1.0, fill);
            let rebalance = mbits - (rebalance0 - ctx.remaining_bits);
            if rebalance > 3 << BITRES && th.itheta != 0 {
                sbits += rebalance - (3 << BITRES);
            }
            cm |= quant_band(ctx, y, sbits, bb, None, lm, None, side, fill >> bb);
        } else {
            cm = quant_band(ctx, y, sbits, bb, None, lm, None, side, fill >> bb);
            let rebalance = sbits - (rebalance0 - ctx.remaining_bits);
            if rebalance > 3 << BITRES && th.itheta != 16384 {
                mbits += rebalance - (3 << BITRES);
            }
            cm |= quant_band(ctx, x, mbits, bb, lowband, lm, lowband_out, 1.0, fill);
        }
        stereo_merge(x, y, mid);
    }
    if th.inv {
        y.iter_mut().for_each(|v| *v = -*v);
    }
    cm
}

fn stereo_merge(x: &mut [f32], y: &mut [f32], mid: f32) {
    let mut xp = 0f32;
    let mut side = 0f32;
    for (a, b) in x.iter().zip(y.iter()) {
        xp += b * a;
        side += b * b;
    }
    let xp = mid * xp;
    let el = mid * mid + side - 2.0 * xp;
    let er = mid * mid + side + 2.0 * xp;
    if er < 6e-4 || el < 6e-4 {
        y.copy_from_slice(x);
        return;
    }
    let lg = 1.0 / el.sqrt();
    let rg = 1.0 / er.sqrt();
    for (a, b) in x.iter_mut().zip(y.iter_mut()) {
        let l = mid * *a;
        let r = *b;
        *a = lg * (l - r);
        *b = rg * (l + r);
    }
}
