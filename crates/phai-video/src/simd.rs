//! SIMD written by hand: the one module of phai-video where `unsafe` is allowed (the owner,
//! 2026-12-12; docs/blueprint.md 2.8 rule 6).
//!
//! Why: the decoders' inner loops (interpolation, loop filters, CDEF, transforms) run several times
//! faster with the CPU's vector instructions written out, and the compiler does not find them on its
//! own (a whole build for AVX2 was measured no faster). Rust lets a `#[target_feature]` function use
//! those instructions safely, but calling it from ordinary code is `unsafe`, even for SSE2, which every
//! 64-bit x86 CPU has. So the rule here, for every function this module offers:
//!
//! 1. The decoders call only the safe function of this module (`simd::xxx(...)`), never an
//!    instruction or a `#[target_feature]` function themselves.
//! 2. That safe function asks [`cpu`] which instructions are there, then calls the fastest version
//!    the CPU has, in an `unsafe` block whose only reason is that check (one line saying so); the
//!    plain Rust version is always there for every other CPU (and for ARM).
//! 3. A `#[target_feature]` function does no indexing that could leave its slices: it reads and writes
//!    through `chunks_exact`, or checks the lengths first and panics before any instruction runs.
//! 4. Each function has a test that its every version gives the same bytes as the plain one, on
//!    random input and at the edges (lengths 0, 1, odd, one under and over a vector), so a CPU that
//!    takes another path cannot give another picture.
//! 5. The conformance vectors (AV1 242/242, H.264 188 of 190) stay exact with the SIMD in.

#![allow(unsafe_code)]

use std::sync::OnceLock;

/// What the CPU this runs on can do, asked once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cpu {
    /// SSE2: every x86-64 CPU (2003 on); false only off x86-64.
    pub sse2: bool,
    /// SSSE3 (pshufb, pmaddubsw, pabsw): Intel 2006 on, AMD 2011 on.
    pub ssse3: bool,
    /// SSE4.1 (pminsw/pmaxsd, pmulld, blends): Intel 2008 on, AMD 2011 on.
    pub sse41: bool,
    /// AVX2 (256-bit integers): Intel 2013 on, AMD 2015 on.
    pub avx2: bool,
}

/// The CPU's instructions; `PHAI_SIMD=plain` (or `sse2`, `ssse3`, `sse41`) holds them back to that
/// level, to compare the versions on one machine.
// used by the first kernel the decoders take (AV1 and H.264 agents, after frame threading)
#[allow(dead_code)]
pub(crate) fn cpu() -> Cpu {
    static CPU: OnceLock<Cpu> = OnceLock::new();
    *CPU.get_or_init(|| limit(detect(), std::env::var("PHAI_SIMD").ok().as_deref()))
}

#[cfg(target_arch = "x86_64")]
fn detect() -> Cpu {
    Cpu {
        sse2: true,
        ssse3: std::arch::is_x86_feature_detected!("ssse3"),
        sse41: std::arch::is_x86_feature_detected!("sse4.1"),
        avx2: std::arch::is_x86_feature_detected!("avx2"),
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn detect() -> Cpu {
    Cpu::default()
}

/// The CPU held back to `level`; an unknown word holds nothing back.
fn limit(c: Cpu, level: Option<&str>) -> Cpu {
    match level {
        Some("plain") => Cpu::default(),
        Some("sse2") => Cpu { ssse3: false, sse41: false, avx2: false, ..c },
        Some("ssse3") => Cpu { sse41: false, avx2: false, ..c },
        Some("sse41") => Cpu { avx2: false, ..c },
        _ => c,
    }
}

// ---------------------------------------------------------------------------------------------
// AV1 (crate::av1): each kernel's plain version first (the reference, and the path off x86-64),
// then its SIMD versions, then the safe function the decoder calls.
// ---------------------------------------------------------------------------------------------

/// AV1's block warp process (7.11.3.5) for one 8x8: `win` the 15x15 reference samples from
/// (x - 7, y - 7), `hoff` the filter of each of the horizontal filter's 15 x 8 outputs and `voff`
/// of the vertical filter's 8 x 8 (indexes into `filters`, Warped_Filters), `r0` and `r1`
/// InterRound0 and InterRound1. Gives the 8 x 8 predicted values. Samples and the horizontal
/// filter's results fit in i16 (under 1 << 15 either way at 12 bits), as the spec's ranges say.
pub(crate) fn av1_warp8x8(win: &[i16; 225], filters: &[[i16; 8]; 193], hoff: &[u8; 120], voff: &[u8; 64], r0: u32, r1: u32) -> [[i32; 8]; 8] {
    #[cfg(target_arch = "x86_64")]
    if cpu().sse2 {
        // SAFETY: cpu() found SSE2 on this CPU.
        return unsafe { av1_warp8x8_sse2(win, filters, hoff, voff, r0, r1) };
    }
    av1_warp8x8_plain(win, filters, hoff, voff, r0, r1)
}

/// [`av1_warp8x8`] in plain Rust.
pub(crate) fn av1_warp8x8_plain(win: &[i16; 225], filters: &[[i16; 8]; 193], hoff: &[u8; 120], voff: &[u8; 64], r0: u32, r1: u32) -> [[i32; 8]; 8] {
    let dot = |k: &[i16; 8], s: &[i16]| -> i32 { k.iter().zip(s).map(|(&a, &b)| a as i32 * b as i32).sum() };
    let add0 = (1i32 << r0) >> 1;
    let add1 = (1i32 << r1) >> 1;
    // the horizontal filter, kept column by column for the vertical one
    let mut inter_t = [[0i16; 15]; 8];
    for i1 in 0..15 {
        let row = &win[i1 * 15..i1 * 15 + 15];
        for i2 in 0..8 {
            let k = &filters[(hoff[i1 * 8 + i2] as usize).min(192)];
            inter_t[i2][i1] = ((dot(k, &row[i2..i2 + 8]) + add0) >> r0) as i16;
        }
    }
    let mut out = [[0i32; 8]; 8];
    for (r, o) in out.iter_mut().enumerate() {
        for (i2, d) in o.iter_mut().enumerate() {
            let k = &filters[(voff[r * 8 + i2] as usize).min(192)];
            *d = (dot(k, &inter_t[i2][r..r + 8]) + add1) >> r1;
        }
    }
    out
}

/// [`av1_warp8x8`] with SSE2: each output's 8 taps by pmaddwd, four outputs' sums gathered into
/// one register.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
// SAFETY: compiled for SSE2, which its caller has checked (cpu().sse2; every x86_64 has it); its loads and stores are of fixed-size arrays or slices checked first (try_into), never past them.
unsafe fn av1_warp8x8_sse2(win: &[i16; 225], filters: &[[i16; 8]; 193], hoff: &[u8; 120], voff: &[u8; 64], r0: u32, r1: u32) -> [[i32; 8]; 8] {
    use std::arch::x86_64::*;
    // the sums of four registers' four lanes each, as the four lanes of one
    #[inline(always)]
    // SAFETY: SSE2 arithmetic on registers only (the enclosing function is compiled for SSE2); no memory is touched.
    unsafe fn hsum4(a: __m128i, b: __m128i, c: __m128i, d: __m128i) -> __m128i {
        let ab = _mm_add_epi32(_mm_unpacklo_epi32(a, b), _mm_unpackhi_epi32(a, b));
        let cd = _mm_add_epi32(_mm_unpacklo_epi32(c, d), _mm_unpackhi_epi32(c, d));
        _mm_add_epi32(_mm_unpacklo_epi64(ab, cd), _mm_unpackhi_epi64(ab, cd))
    }
    #[inline(always)]
    // SAFETY: reads 16 bytes from a block of exactly 16 (a [i16; 8] or a [i32; 4] checked by try_into); SSE2 as the enclosing function.
    unsafe fn load8(s: &[i16; 8]) -> __m128i {
        _mm_loadu_si128(s.as_ptr() as *const __m128i)
    }
    let add0 = _mm_set1_epi32((1i32 << r0) >> 1);
    let add1 = _mm_set1_epi32((1i32 << r1) >> 1);
    let sh0 = _mm_cvtsi32_si128(r0 as i32);
    let sh1 = _mm_cvtsi32_si128(r1 as i32);
    // the horizontal filter: 15 rows of 8 outputs, kept column by column (16 wide, so each
    // column's 8 taps for the vertical filter are one load)
    let mut inter_t = [[0i16; 16]; 8];
    for (i1, (row, offs)) in win.chunks_exact(15).zip(hoff.chunks_exact(8)).enumerate() {
        let mut m = [_mm_setzero_si128(); 8];
        for (i2, mi) in m.iter_mut().enumerate() {
            let s: &[i16; 8] = match row[i2..i2 + 8].try_into() {
                Ok(s) => s,
                Err(_) => return av1_warp8x8_plain(win, filters, hoff, voff, r0, r1),
            };
            let k = &filters[(offs[i2] as usize).min(192)];
            *mi = _mm_madd_epi16(load8(k), load8(s));
        }
        let lo = _mm_sra_epi32(_mm_add_epi32(hsum4(m[0], m[1], m[2], m[3]), add0), sh0);
        let hi = _mm_sra_epi32(_mm_add_epi32(hsum4(m[4], m[5], m[6], m[7]), add0), sh0);
        let mut v = [0i16; 8];
        _mm_storeu_si128(v.as_mut_ptr() as *mut __m128i, _mm_packs_epi32(lo, hi));
        for (col, &x) in inter_t.iter_mut().zip(&v) {
            col[i1] = x;
        }
    }
    // the vertical filter: 8 rows of 8 outputs
    let mut out = [[0i32; 8]; 8];
    for (r, (o, offs)) in out.iter_mut().zip(voff.chunks_exact(8)).enumerate() {
        let mut m = [_mm_setzero_si128(); 8];
        for (i2, mi) in m.iter_mut().enumerate() {
            let s: &[i16; 8] = match inter_t[i2][r..r + 8].try_into() {
                Ok(s) => s,
                Err(_) => return av1_warp8x8_plain(win, filters, hoff, voff, r0, r1),
            };
            let k = &filters[(offs[i2] as usize).min(192)];
            *mi = _mm_madd_epi16(load8(k), load8(s));
        }
        let lo = _mm_sra_epi32(_mm_add_epi32(hsum4(m[0], m[1], m[2], m[3]), add1), sh1);
        let hi = _mm_sra_epi32(_mm_add_epi32(hsum4(m[4], m[5], m[6], m[7]), add1), sh1);
        let (a, b) = o.split_at_mut(4);
        _mm_storeu_si128(a.as_mut_ptr() as *mut __m128i, lo);
        _mm_storeu_si128(b.as_mut_ptr() as *mut __m128i, hi);
    }
    out
}

/// AV1's horizontal filter of 7.11.3.4 when it is not scaled: each of `inter`'s rows (w wide) from
/// `fetch`'s (cols wide, at least w + 7), the 8 taps `k`, Round2 by `r0`. Samples are at most 12
/// bits and InterRound0 keeps the results in i16 (the spec's ranges); a result past i16 is held at
/// its end, the same in every version.
pub(crate) fn av1_filter_rows(fetch: &[i16], cols: usize, k: &[i16; 8], w: usize, r0: u32, inter: &mut [i16]) {
    #[cfg(target_arch = "x86_64")]
    if cpu().sse2 {
        // SAFETY: cpu() found SSE2 on this CPU.
        return unsafe { av1_filter_rows_sse2(fetch, cols, k, w, r0, inter) };
    }
    av1_filter_rows_plain(fetch, cols, k, w, r0, inter)
}

/// [`av1_filter_rows`] in plain Rust: tap by tap over a row (the order the compiler vectorises
/// best on its own), in pieces of up to 128 outputs.
pub(crate) fn av1_filter_rows_plain(fetch: &[i16], cols: usize, k: &[i16; 8], w: usize, r0: u32, inter: &mut [i16]) {
    if w == 0 || cols < w + 7 {
        return;
    }
    let add = (1i32 << r0) >> 1;
    for (src, dst) in fetch.chunks_exact(cols).zip(inter.chunks_exact_mut(w)) {
        row_plain(src, k, add, r0, dst, 0);
    }
}

/// One row of the horizontal filter from output `from` on.
fn row_plain(src: &[i16], k: &[i16; 8], add: i32, r0: u32, dst: &mut [i16], from: usize) {
    let mut acc = [0i32; 128];
    for (n, d) in dst[from..].chunks_mut(128).enumerate() {
        let x0 = from + n * 128;
        let acc = &mut acc[..d.len()];
        acc.fill(add);
        for (t, &kt) in k.iter().enumerate() {
            let kt = kt as i32;
            if kt == 0 {
                continue;
            }
            for (a, &v) in acc.iter_mut().zip(&src[x0 + t..x0 + t + d.len()]) {
                *a += kt * v as i32;
            }
        }
        for (d, &a) in d.iter_mut().zip(acc.iter()) {
            *d = (a >> r0).clamp(-32768, 32767) as i16;
        }
    }
}

/// [`av1_filter_rows`] with SSE2: 8 outputs at a time, each pair of taps by pmaddwd on the
/// samples interleaved with their right neighbours.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
// SAFETY: compiled for SSE2, which its caller has checked (cpu().sse2; every x86_64 has it); its loads and stores are of fixed-size arrays or slices checked first (try_into), never past them.
unsafe fn av1_filter_rows_sse2(fetch: &[i16], cols: usize, k: &[i16; 8], w: usize, r0: u32, inter: &mut [i16]) {
    use std::arch::x86_64::*;
    if w == 0 || cols < w + 7 {
        return;
    }
    let add = (1i32 << r0) >> 1;
    let addv = _mm_set1_epi32(add);
    let sh = _mm_cvtsi32_si128(r0 as i32);
    // the tap pairs (k0, k1), (k2, k3), ... each in every lane pair
    let pair = |t: usize| _mm_set1_epi32((k[t] as u16 as i32) | ((k[t + 1] as i32) << 16));
    let kp = [pair(0), pair(2), pair(4), pair(6)];
    let full = w & !7;
    for (src, dst) in fetch.chunks_exact(cols).zip(inter.chunks_exact_mut(w)) {
        let src = &src[..w + 7];
        for (x, out) in dst[..full].chunks_exact_mut(8).enumerate().map(|(i, o)| (i * 8, o)) {
            // src[x + t .. x + t + 8] for t = 0..8: all inside src (x + 15 <= w + 7 - 1 + 1)
            let s = &src[x..x + 15];
            let mut v = [_mm_setzero_si128(); 8];
            for (t, vt) in v.iter_mut().enumerate() {
                let p: &[i16; 8] = match s[t..t + 8].try_into() {
                    Ok(p) => p,
                    Err(_) => return,
                };
                *vt = _mm_loadu_si128(p.as_ptr() as *const __m128i);
            }
            let mut lo = addv;
            let mut hi = addv;
            for (j, kj) in kp.iter().enumerate() {
                let (a, b) = (v[2 * j], v[2 * j + 1]);
                lo = _mm_add_epi32(lo, _mm_madd_epi16(_mm_unpacklo_epi16(a, b), *kj));
                hi = _mm_add_epi32(hi, _mm_madd_epi16(_mm_unpackhi_epi16(a, b), *kj));
            }
            let r = _mm_packs_epi32(_mm_sra_epi32(lo, sh), _mm_sra_epi32(hi, sh));
            let o: &mut [i16; 8] = match out.try_into() {
                Ok(o) => o,
                Err(_) => return,
            };
            _mm_storeu_si128(o.as_mut_ptr() as *mut __m128i, r);
        }
        row_plain(src, k, add, r0, dst, full);
    }
}

/// AV1's vertical filter of 7.11.3.4 when it is not scaled: `out` (w x h) from `inter` (w wide,
/// h + 7 rows), the 8 taps `k`, Round2 by `r1`.
pub(crate) fn av1_filter_cols(inter: &[i16], k: &[i16; 8], w: usize, h: usize, r1: u32, out: &mut [i32]) {
    #[cfg(target_arch = "x86_64")]
    if cpu().sse2 {
        // SAFETY: cpu() found SSE2 on this CPU.
        return unsafe { av1_filter_cols_sse2(inter, k, w, h, r1, out) };
    }
    av1_filter_cols_plain(inter, k, w, h, r1, out)
}

/// [`av1_filter_cols`] in plain Rust.
pub(crate) fn av1_filter_cols_plain(inter: &[i16], k: &[i16; 8], w: usize, h: usize, r1: u32, out: &mut [i32]) {
    if w == 0 || inter.len() < (h + 7) * w {
        return;
    }
    let add = (1i32 << r1) >> 1;
    for (r, dst) in out.chunks_exact_mut(w).take(h).enumerate() {
        col_plain(inter, k, w, r, add, r1, dst, 0);
    }
}

/// One row of the vertical filter from column `from` on, tap by tap.
#[allow(clippy::too_many_arguments)]
fn col_plain(inter: &[i16], k: &[i16; 8], w: usize, r: usize, add: i32, r1: u32, dst: &mut [i32], from: usize) {
    let dst = &mut dst[from..w];
    dst.fill(add);
    for (t, &kt) in k.iter().enumerate() {
        let kt = kt as i32;
        if kt == 0 {
            continue;
        }
        let src = &inter[(r + t) * w + from..(r + t + 1) * w];
        for (d, &v) in dst.iter_mut().zip(src) {
            *d += kt * v as i32;
        }
    }
    for d in dst.iter_mut() {
        *d >>= r1;
    }
}

/// [`av1_filter_cols`] with SSE2: 8 columns at a time, each pair of taps by pmaddwd on two rows
/// interleaved.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
// SAFETY: compiled for SSE2, which its caller has checked (cpu().sse2; every x86_64 has it); its loads and stores are of fixed-size arrays or slices checked first (try_into), never past them.
unsafe fn av1_filter_cols_sse2(inter: &[i16], k: &[i16; 8], w: usize, h: usize, r1: u32, out: &mut [i32]) {
    use std::arch::x86_64::*;
    if w == 0 || inter.len() < (h + 7) * w {
        return;
    }
    let add = (1i32 << r1) >> 1;
    let addv = _mm_set1_epi32(add);
    let sh = _mm_cvtsi32_si128(r1 as i32);
    let pair = |t: usize| _mm_set1_epi32((k[t] as u16 as i32) | ((k[t + 1] as i32) << 16));
    let kp = [pair(0), pair(2), pair(4), pair(6)];
    let full = w & !7;
    for (r, dst) in out.chunks_exact_mut(w).take(h).enumerate() {
        let rows = &inter[r * w..(r + 8) * w];
        for x in (0..full).step_by(8) {
            let mut v = [_mm_setzero_si128(); 8];
            for (t, vt) in v.iter_mut().enumerate() {
                let p: &[i16; 8] = match rows[t * w + x..t * w + x + 8].try_into() {
                    Ok(p) => p,
                    Err(_) => return,
                };
                *vt = _mm_loadu_si128(p.as_ptr() as *const __m128i);
            }
            let mut lo = addv;
            let mut hi = addv;
            for (j, kj) in kp.iter().enumerate() {
                let (a, b) = (v[2 * j], v[2 * j + 1]);
                lo = _mm_add_epi32(lo, _mm_madd_epi16(_mm_unpacklo_epi16(a, b), *kj));
                hi = _mm_add_epi32(hi, _mm_madd_epi16(_mm_unpackhi_epi16(a, b), *kj));
            }
            let o: &mut [i32; 8] = match (&mut dst[x..x + 8]).try_into() {
                Ok(o) => o,
                Err(_) => return,
            };
            let (a, b) = o.split_at_mut(4);
            _mm_storeu_si128(a.as_mut_ptr() as *mut __m128i, _mm_sra_epi32(lo, sh));
            _mm_storeu_si128(b.as_mut_ptr() as *mut __m128i, _mm_sra_epi32(hi, sh));
        }
        col_plain(inter, k, w, r, add, r1, dst, full);
    }
}


/// AV1's write-out of a prediction (7.11.3.1, the end of the motion vector scaling's caller): each
/// of the h rows of `dst` (stride apart) takes w values ((a + b + add) >> sh) clamped to 0..=max,
/// from the prediction `a` and, for compound averaging (7.11.3.1's COMPOUND_AVERAGE), the second
/// prediction `b` (with no `b`, sh is 0 and the value is a's). Panics, before writing, when `a`,
/// `b` or `dst` are shorter than w x h. `max` is at most 4095 (12 bits).
pub(crate) fn av1_put(a: &[i32], b: Option<&[i32]>, w: usize, h: usize, sh: u32, max: i32, dst: &mut [u16], stride: usize) {
    if w == 0 || h == 0 {
        return;
    }
    assert!(a.len() >= w * h && b.is_none_or(|b| b.len() >= w * h) && stride >= w && dst.len() >= (h - 1) * stride + w && max <= 4095 && sh < 31);
    #[cfg(target_arch = "x86_64")]
    if cpu().sse2 {
        // SAFETY: cpu() found SSE2 on this CPU.
        return unsafe { av1_put_sse2(a, b, w, h, sh, max, dst, stride) };
    }
    av1_put_plain(a, b, w, h, sh, max, dst, stride)
}

/// [`av1_put`] in plain Rust, from output `from` of each row on.
#[allow(clippy::too_many_arguments)]
fn av1_put_from(a: &[i32], b: Option<&[i32]>, w: usize, h: usize, sh: u32, max: i32, dst: &mut [u16], stride: usize, from: usize) {
    let add = (1i32 << sh) >> 1;
    for (r, d) in dst.chunks_mut(stride).take(h).enumerate() {
        let ar = &a[r * w..r * w + w];
        match b {
            Some(b) => {
                let br = &b[r * w..r * w + w];
                for ((d, &x), &y) in d[..w].iter_mut().zip(ar).zip(br).skip(from) {
                    *d = ((x + y + add) >> sh).clamp(0, max) as u16;
                }
            }
            None => {
                for (d, &x) in d[..w].iter_mut().zip(ar).skip(from) {
                    *d = ((x + add) >> sh).clamp(0, max) as u16;
                }
            }
        }
    }
}

/// [`av1_put`] in plain Rust.
#[allow(clippy::too_many_arguments)]
pub(crate) fn av1_put_plain(a: &[i32], b: Option<&[i32]>, w: usize, h: usize, sh: u32, max: i32, dst: &mut [u16], stride: usize) {
    av1_put_from(a, b, w, h, sh, max, dst, stride, 0)
}

/// [`av1_put`] with SSE2: 8 values at a time, packed to i16 with saturation (the same as the
/// clamp, max being under 32767) and held to 0..=max by pmaxsw and pminsw.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
#[allow(clippy::too_many_arguments)]
// SAFETY: compiled for SSE2, which its caller has checked (cpu().sse2; every x86_64 has it); its loads and stores are of fixed-size arrays or slices checked first (try_into), never past them.
unsafe fn av1_put_sse2(a: &[i32], b: Option<&[i32]>, w: usize, h: usize, sh: u32, max: i32, dst: &mut [u16], stride: usize) {
    use std::arch::x86_64::*;
    let addv = _mm_set1_epi32((1i32 << sh) >> 1);
    let shv = _mm_cvtsi32_si128(sh as i32);
    let zero = _mm_setzero_si128();
    let maxv = _mm_set1_epi16(max as i16);
    let full = w & !7;
    #[inline(always)]
    // SAFETY: reads 16 bytes from a block of exactly 16 (a [i16; 8] or a [i32; 4] checked by try_into); SSE2 as the enclosing function.
    unsafe fn load4(s: &[i32]) -> __m128i {
        match <&[i32; 4]>::try_from(s) {
            Ok(s) => _mm_loadu_si128(s.as_ptr() as *const __m128i),
            Err(_) => _mm_setzero_si128(),
        }
    }
    for (r, d) in dst.chunks_mut(stride).take(h).enumerate() {
        let ar = &a[r * w..r * w + full];
        let br = b.map(|b| &b[r * w..r * w + full]);
        for (i, out) in d[..full].chunks_exact_mut(8).enumerate() {
            let x = i * 8;
            let mut lo = load4(&ar[x..x + 4]);
            let mut hi = load4(&ar[x + 4..x + 8]);
            if let Some(br) = br {
                lo = _mm_add_epi32(lo, load4(&br[x..x + 4]));
                hi = _mm_add_epi32(hi, load4(&br[x + 4..x + 8]));
            }
            lo = _mm_sra_epi32(_mm_add_epi32(lo, addv), shv);
            hi = _mm_sra_epi32(_mm_add_epi32(hi, addv), shv);
            let v = _mm_min_epi16(_mm_max_epi16(_mm_packs_epi32(lo, hi), zero), maxv);
            if let Ok(o) = <&mut [u16; 8]>::try_from(out) {
                _mm_storeu_si128(o.as_mut_ptr() as *mut __m128i, v);
            }
        }
    }
    av1_put_from(a, b, w, h, sh, max, dst, stride, full)
}

/// AV1's loop filter: the 4 lines of an edge side by side: `v[k][l]` is line l's sample k - 8 from the edge (q0 at
/// k = 8, p0 at 7).
pub(crate) type Av1Lines = [[i32; 4]; 16];

/// The sample filtering process (7.14.6) on the 4 lines of an edge at once (`on`: the lines
/// inside the plane). Every choice of the spec is made for each line, as a selection between
/// values worked out for all four, so the arithmetic runs on the four lines together. Gives the
/// range of k it may have changed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn av1_lf_filter4(v: &mut Av1Lines, on: [bool; 4], plane: usize, limit: i32, blimit: i32, thresh: i32, filter_size: usize, bd: u32) -> Option<(usize, usize)> {
    #[cfg(target_arch = "x86_64")]
    if cpu().sse2 {
        // SAFETY: cpu() found SSE2 on this CPU.
        return unsafe { av1_lf_filter4_sse2(v, on, plane, limit, blimit, thresh, filter_size, bd) };
    }
    av1_lf_filter4_plain(v, on, plane, limit, blimit, thresh, filter_size, bd)
}

/// [`av1_lf_filter4`] in plain Rust.
#[allow(clippy::too_many_arguments)]
pub(crate) fn av1_lf_filter4_plain(v: &mut Av1Lines, on: [bool; 4], plane: usize, limit: i32, blimit: i32, thresh: i32, filter_size: usize, bd: u32) -> Option<(usize, usize)> {
    // each choice is a mask per line (-1 or 0), and each result a selection by it, so the four
    // lines run together with no branches
    type L = [i32; 4];
    #[inline(always)]
    fn ad(a: L, b: L) -> L {
        std::array::from_fn(|l| (a[l] - b[l]).abs())
    }
    #[inline(always)]
    fn gt(a: L, k: i32) -> L {
        std::array::from_fn(|l| -((a[l] > k) as i32))
    }
    #[inline(always)]
    fn or(a: L, b: L) -> L {
        std::array::from_fn(|l| a[l] | b[l])
    }
    #[inline(always)]
    fn and(a: L, b: L) -> L {
        std::array::from_fn(|l| a[l] & b[l])
    }
    #[inline(always)]
    fn not(a: L) -> L {
        std::array::from_fn(|l| !a[l])
    }
    #[inline(always)]
    fn sel(m: L, a: L, b: L) -> L {
        std::array::from_fn(|l| (a[l] & m[l]) | (b[l] & !m[l]))
    }
    let sh = bd - 8;
    let one = 1i32 << sh;
    let thresh_bd = thresh << sh;
    let limit_bd = limit << sh;
    let blimit_bd = blimit << sh;
    let filter_len = if filter_size == 4 {
        4
    } else if plane != 0 {
        6
    } else if filter_size == 8 {
        8
    } else {
        16
    };
    let (p3, p2, p1, p0) = (v[4], v[5], v[6], v[7]);
    let (q0, q1, q2, q3) = (v[8], v[9], v[10], v[11]);
    // the filter mask process (7.14.6.2)
    let (ap1, aq1) = (ad(p1, p0), ad(q1, q0));
    let hev = or(gt(ap1, thresh_bd), gt(aq1, thresh_bd));
    let edge: L = std::array::from_fn(|l| ad(p0, q0)[l] * 2 + (ad(p1, q1)[l] >> 1));
    let mut bad = or(or(gt(ap1, limit_bd), gt(aq1, limit_bd)), gt(edge, blimit_bd));
    if filter_len >= 6 {
        bad = or(bad, or(gt(ad(p2, p1), limit_bd), gt(ad(q2, q1), limit_bd)));
    }
    if filter_len >= 8 {
        bad = or(bad, or(gt(ad(p3, p2), limit_bd), gt(ad(q3, q2), limit_bd)));
    }
    let apply = and(on.map(|o| -(o as i32)), not(bad));
    if apply == [0; 4] {
        return None;
    }
    let mut flat = [0; 4];
    if filter_size >= 8 {
        let mut m = or(or(gt(ap1, one), gt(aq1, one)), or(gt(ad(p2, p0), one), gt(ad(q2, q0), one)));
        if filter_len >= 8 {
            m = or(m, or(gt(ad(p3, p0), one), gt(ad(q3, q0), one)));
        }
        flat = not(m);
    }
    let mut flat2 = [0; 4];
    if filter_size >= 16 {
        // p4..p6 lie 5..7 samples before the edge, q4..q6 4..6 after it
        let mut m = [0; 4];
        for k in 4..=6usize {
            m = or(m, or(gt(ad(v[7 - k], p0), one), gt(ad(v[8 + k], q0), one)));
        }
        flat2 = not(m);
    }
    // the narrow filter process (7.14.6.3), for every line
    let lo = -(1i32 << (bd - 1));
    let hi = (1i32 << (bd - 1)) - 1;
    let off = 0x80 << sh;
    let c = |x: i32| x.max(lo).min(hi);
    let mut narrow = [[0i32; 4]; 4];
    for l in 0..4 {
        let (ps1, ps0, qs0, qs1) = (p1[l] - off, p0[l] - off, q0[l] - off, q1[l] - off);
        let f0 = c(ps1 - qs1) & hev[l];
        let f = c(f0 + 3 * (qs0 - ps0));
        let f1 = c(f + 4) >> 3;
        let f2 = c(f + 3) >> 3;
        let fh = (f1 + 1) >> 1;
        narrow[0][l] = (p1[l] & hev[l]) | ((c(ps1 + fh) + off) & !hev[l]);
        narrow[1][l] = c(ps0 + f2) + off;
        narrow[2][l] = c(qs0 - f1) + off;
        narrow[3][l] = (q1[l] & hev[l]) | ((c(qs1 - fh) + off) & !hev[l]);
    }
    // which lines take which filter
    let all = [-1; 4];
    let use_narrow = and(apply, if filter_size == 4 { all } else { not(flat) });
    let wide_lines = if filter_size > 4 { and(apply, flat) } else { [0; 4] };
    let use_w4 = if filter_size >= 16 { and(wide_lines, flat2) } else { [0; 4] };
    let use_w3 = and(wide_lines, not(use_w4));
    // the wide filters read the samples before any change, so they go first
    let mut reach = 2;
    if wide_lines != [0; 4] {
        // the wide filter process (7.14.6.4): log2 3 (8 luma, 6 chroma) and log2 4 (16)
        let w4 = if use_w4 != [0; 4] { Some(av1_lf_wide::<6, 1, 4>(v)) } else { None };
        let (n3, w3) = if plane == 0 { (3, av1_lf_wide::<3, 0, 3>(v)) } else { (2, av1_lf_wide::<2, 1, 3>(v)) };
        for i in -n3..n3 {
            let k = (i + 8) as usize;
            v[k] = sel(use_w3, w3[(i + 6) as usize], v[k]);
        }
        reach = n3.max(2) as usize;
        if let Some(w4) = w4 {
            for i in -6isize..6 {
                let k = (i + 8) as usize;
                v[k] = sel(use_w4, w4[(i + 6) as usize], v[k]);
            }
            reach = 6;
        }
    }
    for (k, nv) in (6..10).zip(narrow) {
        v[k] = sel(use_narrow, nv, v[k]);
    }
    Some((8 - reach, 8 + reach))
}

/// The wide filter process (7.14.6.4) on the 4 lines for n, n2 and log2Size, F[i] at out[i + 6]
/// for i in -n..n (fixed numbers, so the loops unroll).
#[inline(always)]
fn av1_lf_wide<const N: isize, const N2: isize, const LOG2: u32>(src: &Av1Lines) -> [[i32; 4]; 12] {
    // t(i) = the sum of F[clamp(i + j)] for |j| <= n, plus that for |j| <= n2 (the taps of 2),
    // each kept as a running sum from one i to the next
    let at = |p: isize| src[(p.clamp(-(N + 1), N) + 8) as usize];
    let mut outer = [0i32; 4];
    let mut inner = [0i32; 4];
    for j in -N..=N {
        let s = at(-N + j);
        for l in 0..4 {
            outer[l] += s[l];
        }
    }
    for j in -N2..=N2 {
        let s = at(-N + j);
        for l in 0..4 {
            inner[l] += s[l];
        }
    }
    let mut out = [[0i32; 4]; 12];
    for i in -N..N {
        for l in 0..4 {
            out[(i + 6) as usize][l] = (outer[l] + inner[l] + (1 << (LOG2 - 1))) >> LOG2;
        }
        // on to i + 1
        let (o_out, o_in) = (at(i - N), at(i + N + 1));
        let (i_out, i_in) = (at(i - N2), at(i + N2 + 1));
        for l in 0..4 {
            outer[l] += o_in[l] - o_out[l];
            inner[l] += i_in[l] - i_out[l];
        }
    }
    out
}

/// [`av1_lf_filter4`] with SSE2: each of the 16 sample positions of the 4 lines is one register
/// of 4 i32 lanes (one lane a line), every choice a lane mask, as the plain version's.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
#[allow(clippy::too_many_arguments)]
// SAFETY: compiled for SSE2, which its caller has checked (cpu().sse2; every x86_64 has it); its loads and stores are of fixed-size arrays or slices checked first (try_into), never past them.
unsafe fn av1_lf_filter4_sse2(v: &mut Av1Lines, on: [bool; 4], plane: usize, limit: i32, blimit: i32, thresh: i32, filter_size: usize, bd: u32) -> Option<(usize, usize)> {
    use std::arch::x86_64::*;
    type L = __m128i;
    #[inline(always)]
    // SAFETY: SSE2 arithmetic on registers only (the enclosing function is compiled for SSE2); no memory is touched.
    unsafe fn ad(a: L, b: L) -> L {
        let d = _mm_sub_epi32(a, b);
        let m = _mm_srai_epi32(d, 31);
        _mm_sub_epi32(_mm_xor_si128(d, m), m)
    }
    #[inline(always)]
    // SAFETY: SSE2 arithmetic on registers only (the enclosing function is compiled for SSE2); no memory is touched.
    unsafe fn gt(a: L, k: L) -> L {
        _mm_cmpgt_epi32(a, k)
    }
    #[inline(always)]
    // SAFETY: SSE2 arithmetic on registers only (the enclosing function is compiled for SSE2); no memory is touched.
    unsafe fn or(a: L, b: L) -> L {
        _mm_or_si128(a, b)
    }
    #[inline(always)]
    // SAFETY: SSE2 arithmetic on registers only (the enclosing function is compiled for SSE2); no memory is touched.
    unsafe fn and(a: L, b: L) -> L {
        _mm_and_si128(a, b)
    }
    #[inline(always)]
    // SAFETY: SSE2 arithmetic on registers only (the enclosing function is compiled for SSE2); no memory is touched.
    unsafe fn sel(m: L, a: L, b: L) -> L {
        _mm_or_si128(_mm_and_si128(m, a), _mm_andnot_si128(m, b))
    }
    #[inline(always)]
    // SAFETY: SSE2 arithmetic on registers only (the enclosing function is compiled for SSE2); no memory is touched.
    unsafe fn clamp(x: L, lo: L, hi: L) -> L {
        let x = sel(_mm_cmpgt_epi32(lo, x), lo, x);
        sel(_mm_cmpgt_epi32(x, hi), hi, x)
    }
    #[inline(always)]
    // SAFETY: SSE2 arithmetic on registers only (the enclosing function is compiled for SSE2); no memory is touched.
    unsafe fn none(m: L) -> bool {
        _mm_movemask_epi8(m) == 0
    }
    let mut r = [_mm_setzero_si128(); 16];
    for (x, line) in r.iter_mut().zip(v.iter()) {
        *x = _mm_loadu_si128(line.as_ptr() as *const __m128i);
    }
    let sh = bd - 8;
    let one = _mm_set1_epi32(1i32 << sh);
    let thresh_bd = _mm_set1_epi32(thresh << sh);
    let limit_bd = _mm_set1_epi32(limit << sh);
    let blimit_bd = _mm_set1_epi32(blimit << sh);
    let filter_len = if filter_size == 4 {
        4
    } else if plane != 0 {
        6
    } else if filter_size == 8 {
        8
    } else {
        16
    };
    let (p3, p2, p1, p0) = (r[4], r[5], r[6], r[7]);
    let (q0, q1, q2, q3) = (r[8], r[9], r[10], r[11]);
    // the filter mask process (7.14.6.2)
    let (ap1, aq1) = (ad(p1, p0), ad(q1, q0));
    let hev = or(gt(ap1, thresh_bd), gt(aq1, thresh_bd));
    let a0 = ad(p0, q0);
    let edge = _mm_add_epi32(_mm_add_epi32(a0, a0), _mm_srai_epi32(ad(p1, q1), 1));
    let mut bad = or(or(gt(ap1, limit_bd), gt(aq1, limit_bd)), gt(edge, blimit_bd));
    if filter_len >= 6 {
        bad = or(bad, or(gt(ad(p2, p1), limit_bd), gt(ad(q2, q1), limit_bd)));
    }
    if filter_len >= 8 {
        bad = or(bad, or(gt(ad(p3, p2), limit_bd), gt(ad(q3, q2), limit_bd)));
    }
    let onv = _mm_set_epi32(-(on[3] as i32), -(on[2] as i32), -(on[1] as i32), -(on[0] as i32));
    let apply = _mm_andnot_si128(bad, onv);
    if none(apply) {
        return None;
    }
    let zero = _mm_setzero_si128();
    let all = _mm_set1_epi32(-1);
    let mut flat = zero;
    if filter_size >= 8 {
        let mut m = or(or(gt(ap1, one), gt(aq1, one)), or(gt(ad(p2, p0), one), gt(ad(q2, q0), one)));
        if filter_len >= 8 {
            m = or(m, or(gt(ad(p3, p0), one), gt(ad(q3, q0), one)));
        }
        flat = _mm_xor_si128(m, all);
    }
    let mut flat2 = zero;
    if filter_size >= 16 {
        // p4..p6 lie 5..7 samples before the edge, q4..q6 4..6 after it
        let m = or(or(or(gt(ad(r[3], p0), one), gt(ad(r[12], q0), one)), or(gt(ad(r[2], p0), one), gt(ad(r[13], q0), one))), or(gt(ad(r[1], p0), one), gt(ad(r[14], q0), one)));
        flat2 = _mm_xor_si128(m, all);
    }
    // the narrow filter process (7.14.6.3), for every line
    let lo = _mm_set1_epi32(-(1i32 << (bd - 1)));
    let hi = _mm_set1_epi32((1i32 << (bd - 1)) - 1);
    let off = _mm_set1_epi32(0x80 << sh);
    let c = |x: L| clamp(x, lo, hi);
    let (ps1, ps0, qs0, qs1) = (_mm_sub_epi32(p1, off), _mm_sub_epi32(p0, off), _mm_sub_epi32(q0, off), _mm_sub_epi32(q1, off));
    let f0 = and(c(_mm_sub_epi32(ps1, qs1)), hev);
    let d = _mm_sub_epi32(qs0, ps0);
    let f = c(_mm_add_epi32(f0, _mm_add_epi32(_mm_add_epi32(d, d), d)));
    let f1 = _mm_srai_epi32(c(_mm_add_epi32(f, _mm_set1_epi32(4))), 3);
    let f2 = _mm_srai_epi32(c(_mm_add_epi32(f, _mm_set1_epi32(3))), 3);
    let fh = _mm_srai_epi32(_mm_add_epi32(f1, _mm_set1_epi32(1)), 1);
    let narrow = [
        sel(hev, p1, _mm_add_epi32(c(_mm_add_epi32(ps1, fh)), off)),
        _mm_add_epi32(c(_mm_add_epi32(ps0, f2)), off),
        _mm_add_epi32(c(_mm_sub_epi32(qs0, f1)), off),
        sel(hev, q1, _mm_add_epi32(c(_mm_sub_epi32(qs1, fh)), off)),
    ];
    // which lines take which filter
    let use_narrow = and(apply, if filter_size == 4 { all } else { _mm_xor_si128(flat, all) });
    let wide_lines = if filter_size > 4 { and(apply, flat) } else { zero };
    let use_w4 = if filter_size >= 16 { and(wide_lines, flat2) } else { zero };
    let use_w3 = _mm_andnot_si128(use_w4, wide_lines);
    // the wide filters read the samples before any change, so they go first
    let mut reach = 2;
    if !none(wide_lines) {
        // the wide filter process (7.14.6.4): log2 3 (8 luma, 6 chroma) and log2 4 (16)
        let w4 = if !none(use_w4) { Some(wide_sse2::<6, 1, 4>(&r)) } else { None };
        let (n3, w3) = if plane == 0 { (3, wide_sse2::<3, 0, 3>(&r)) } else { (2, wide_sse2::<2, 1, 3>(&r)) };
        for i in -n3..n3 {
            let k = (i + 8) as usize;
            r[k] = sel(use_w3, w3[(i + 6) as usize], r[k]);
        }
        reach = n3.max(2) as usize;
        if let Some(w4) = w4 {
            for i in -6isize..6 {
                let k = (i + 8) as usize;
                r[k] = sel(use_w4, w4[(i + 6) as usize], r[k]);
            }
            reach = 6;
        }
    }
    for (k, nv) in (6..10).zip(narrow) {
        r[k] = sel(use_narrow, nv, r[k]);
    }
    for (line, x) in v.iter_mut().zip(r.iter()) {
        _mm_storeu_si128(line.as_mut_ptr() as *mut __m128i, *x);
    }
    Some((8 - reach, 8 + reach))
}

/// [`av1_lf_wide`] with SSE2, one register a sample position.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
// SAFETY: SSE2 arithmetic on the 16 registers it is given (compiled for SSE2, called from av1_lf_filter4_sse2 only); no memory is touched.
unsafe fn wide_sse2<const N: isize, const N2: isize, const LOG2: u32>(src: &[std::arch::x86_64::__m128i; 16]) -> [std::arch::x86_64::__m128i; 12] {
    use std::arch::x86_64::*;
    let at = |p: isize| src[(p.clamp(-(N + 1), N) + 8) as usize];
    let mut outer = _mm_setzero_si128();
    let mut inner = _mm_setzero_si128();
    for j in -N..=N {
        outer = _mm_add_epi32(outer, at(-N + j));
    }
    for j in -N2..=N2 {
        inner = _mm_add_epi32(inner, at(-N + j));
    }
    let round = _mm_set1_epi32(1 << (LOG2 - 1));
    let shift = _mm_cvtsi32_si128(LOG2 as i32);
    let mut out = [_mm_setzero_si128(); 12];
    for i in -N..N {
        out[(i + 6) as usize] = _mm_sra_epi32(_mm_add_epi32(_mm_add_epi32(outer, inner), round), shift);
        outer = _mm_add_epi32(outer, _mm_sub_epi32(at(i + N + 1), at(i - N)));
        inner = _mm_add_epi32(inner, _mm_sub_epi32(at(i + N2 + 1), at(i - N2)));
    }
    out
}

/// AV1's CDEF: a sample outside the frame in the block's window (CdefAvailable is 0 for it):
/// constrain gives 0 for it, as large as it is, and it is left out of the maximum.
pub(crate) const AV1_CDEF_OUTSIDE: i32 = 1 << 29;

/// AV1's CDEF: one tap: its offset in the window from the sample filtered, its weight (the
/// primary or secondary tap), its strength and constrain's damping shift for that strength.
pub(crate) type Av1CdefTap = (isize, i32, i32, u32);

/// AV1's CDEF filter process (7.15.3) on one block of `hh` rows of `w` samples (4 or 8), from
/// `win`, the block and the 2 samples around it (rows 12 long, AV1_CDEF_OUTSIDE where the frame
/// ends), with its 12 taps. Gives the filtered samples in out[i][..w]. Panics, before any
/// instruction, when w or hh is past 8 or a tap's offset leaves the window.
pub(crate) fn av1_cdef_filter(win: &[i32; 144], taps: &[Av1CdefTap; 12], w: usize, hh: usize, out: &mut [[i32; 8]; 8]) {
    assert!(w <= 8 && hh <= 8 && taps.iter().all(|t| t.0.abs() <= 26 && t.3 < 32));
    #[cfg(target_arch = "x86_64")]
    if cpu().sse2 && (w == 4 || w == 8) {
        // SAFETY: cpu() found SSE2 on this CPU.
        return unsafe { av1_cdef_filter_sse2(win, taps, w, hh, out) };
    }
    av1_cdef_filter_plain(win, taps, w, hh, out)
}

/// [`av1_cdef_filter`] in plain Rust.
pub(crate) fn av1_cdef_filter_plain(win: &[i32; 144], taps: &[Av1CdefTap; 12], w: usize, hh: usize, out: &mut [[i32; 8]; 8]) {
    for (i, o) in out.iter_mut().enumerate().take(hh) {
        let center = (i + 2) * 12 + 2;
        let xs = &win[center..center + w];
        let mut sum = [0i32; 8];
        let mut max = [0i32; 8];
        let mut min = [0i32; 8];
        max[..w].copy_from_slice(xs);
        min[..w].copy_from_slice(xs);
        for &(off, weight, thr, sh) in taps {
            let at = (center as isize + off) as usize;
            let ps = &win[at..at + w];
            for j in 0..w {
                let x = xs[j];
                let p = ps[j];
                // constrain (7.15.3); 0 when the threshold is 0
                let diff = p - x;
                let ad = diff.abs();
                let v = (thr - (ad >> sh)).max(0).min(ad);
                sum[j] += weight * if diff < 0 { -v } else { v };
                max[j] = max[j].max(if p == AV1_CDEF_OUTSIDE { x } else { p });
                min[j] = min[j].min(p);
            }
        }
        for (j, d) in o.iter_mut().enumerate().take(w) {
            let s = sum[j];
            *d = (xs[j] + ((8 + s - (s < 0) as i32) >> 4)).max(min[j]).min(max[j]);
        }
    }
}

/// [`av1_cdef_filter`] with SSE2: 4 samples of a row in a register, every tap's constrain on
/// them together (its weight times the value by pmaddwd: values are under 1 << 15).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
// SAFETY: compiled for SSE2, which its caller has checked (cpu().sse2; every x86_64 has it); its loads and stores are of fixed-size arrays or slices checked first (try_into), never past them.
unsafe fn av1_cdef_filter_sse2(win: &[i32; 144], taps: &[Av1CdefTap; 12], w: usize, hh: usize, out: &mut [[i32; 8]; 8]) {
    use std::arch::x86_64::*;
    type L = __m128i;
    #[inline(always)]
    // SAFETY: SSE2 arithmetic on registers only (the enclosing function is compiled for SSE2); no memory is touched.
    unsafe fn sel(m: L, a: L, b: L) -> L {
        _mm_or_si128(_mm_and_si128(m, a), _mm_andnot_si128(m, b))
    }
    #[inline(always)]
    // SAFETY: SSE2 arithmetic on registers only (the enclosing function is compiled for SSE2); no memory is touched.
    unsafe fn max(a: L, b: L) -> L {
        sel(_mm_cmpgt_epi32(a, b), a, b)
    }
    #[inline(always)]
    // SAFETY: SSE2 arithmetic on registers only (the enclosing function is compiled for SSE2); no memory is touched.
    unsafe fn min(a: L, b: L) -> L {
        sel(_mm_cmpgt_epi32(a, b), b, a)
    }
    #[inline(always)]
    // SAFETY: reads 16 bytes from a block of exactly 16 (a [i16; 8] or a [i32; 4] checked by try_into); SSE2 as the enclosing function.
    unsafe fn load(s: &[i32]) -> L {
        match <&[i32; 4]>::try_from(s) {
            Ok(s) => _mm_loadu_si128(s.as_ptr() as *const __m128i),
            Err(_) => _mm_setzero_si128(),
        }
    }
    let outside = _mm_set1_epi32(AV1_CDEF_OUTSIDE);
    let zero = _mm_setzero_si128();
    let eight = _mm_set1_epi32(8);
    // each tap's weight (pmaddwd's pair: the weight, then 0), strength and shift
    let tw: [(isize, L, L, L); 12] = std::array::from_fn(|k| {
        let (off, weight, thr, sh) = taps[k];
        (off, _mm_set1_epi32(weight & 0xffff), _mm_set1_epi32(thr), _mm_cvtsi32_si128(sh as i32))
    });
    for (i, o) in out.iter_mut().enumerate().take(hh) {
        let center = (i + 2) * 12 + 2;
        for j0 in (0..w).step_by(4) {
            let c = center + j0;
            let x = load(&win[c..c + 4]);
            let mut sum = zero;
            let mut mx = x;
            let mut mn = x;
            for &(off, weight, thr, sh) in &tw {
                let at = (c as isize + off) as usize;
                let p = load(&win[at..at + 4]);
                let diff = _mm_sub_epi32(p, x);
                let neg = _mm_srai_epi32(diff, 31);
                let ad = _mm_sub_epi32(_mm_xor_si128(diff, neg), neg);
                let v = min(max(_mm_sub_epi32(thr, _mm_sra_epi32(ad, sh)), zero), ad);
                let v = _mm_sub_epi32(_mm_xor_si128(v, neg), neg);
                sum = _mm_add_epi32(sum, _mm_madd_epi16(v, weight));
                mx = max(mx, sel(_mm_cmpeq_epi32(p, outside), x, p));
                mn = min(mn, p);
            }
            let r = _mm_srai_epi32(_mm_add_epi32(_mm_add_epi32(sum, eight), _mm_srai_epi32(sum, 31)), 4);
            let r = min(max(_mm_add_epi32(x, r), mn), mx);
            if let Ok(d) = <&mut [i32; 4]>::try_from(&mut o[j0..j0 + 4]) {
                _mm_storeu_si128(d.as_mut_ptr() as *mut __m128i, r);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_hold_back_and_never_add() {
        let all = Cpu { sse2: true, ssse3: true, sse41: true, avx2: true };
        assert_eq!(limit(all, Some("plain")), Cpu::default());
        assert_eq!(limit(all, Some("sse2")), Cpu { sse2: true, ..Cpu::default() });
        assert_eq!(limit(all, Some("sse41")), Cpu { avx2: false, ..all });
        assert_eq!(limit(all, None), all);
        assert_eq!(limit(all, Some("avx512")), all);
        // a CPU without a level is never given it
        let old = Cpu { sse2: true, ..Cpu::default() };
        assert_eq!(limit(old, Some("sse41")), old);
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn x86_64_always_has_sse2() {
        assert!(detect().sse2);
    }

    /// A small random source for the kernels' tests (xorshift).
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    #[test]
    fn av1_warp8x8_versions_agree() {
        let filters = &crate::av1::warped_filters();
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for case in 0..2000 {
            // 8, 10 and 12 bits; InterRound0 3 or 5, InterRound1 7 or 11 (and the extremes)
            let bd = [8u32, 10, 12][case % 3];
            let win: [i16; 225] = std::array::from_fn(|_| match case % 7 {
                0 => 0,
                1 => ((1u32 << bd) - 1) as i16,
                _ => rng.below(1 << bd) as i16,
            });
            let hoff: [u8; 120] = std::array::from_fn(|_| if case % 11 == 0 { 192 } else { rng.below(193) as u8 });
            let voff: [u8; 64] = std::array::from_fn(|_| if case % 13 == 0 { 0 } else { rng.below(193) as u8 });
            let r0 = if bd == 12 { 5 } else { 3 };
            let r1 = [7u32, 11][case % 2];
            let plain = av1_warp8x8_plain(&win, filters, &hoff, &voff, r0, r1);
            assert_eq!(av1_warp8x8(&win, filters, &hoff, &voff, r0, r1), plain, "case {case}");
            #[cfg(target_arch = "x86_64")]
            // SAFETY: every x86-64 CPU has SSE2.
            assert_eq!(unsafe { av1_warp8x8_sse2(&win, filters, &hoff, &voff, r0, r1) }, plain, "case {case}");
        }
    }

    #[test]
    fn av1_filters_versions_agree() {
        let filters = crate::av1::subpel_filters();
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        // every width the decoder uses and the edges around a vector (0, 1, 7, 9, 15, 17...)
        let widths = [0usize, 1, 2, 3, 4, 7, 8, 9, 15, 16, 17, 23, 24, 31, 32, 33, 64, 128];
        for case in 0..3000 {
            let bd = [8u32, 10, 12][case % 3];
            let w = widths[case % widths.len()];
            let h = [1usize, 2, 4, 8, 16, 32, 128][case % 7];
            let cols = w + 7 + case % 3;
            let k = &filters[case % 6][rng.below(16) as usize];
            let kv = &filters[(case / 6) % 6][rng.below(16) as usize];
            let fetch: Vec<i16> = (0..cols * (h + 7)).map(|_| match case % 5 {
                0 => ((1u32 << bd) - 1) as i16,
                1 => 0,
                _ => rng.below(1 << bd) as i16,
            }).collect();
            let r0 = if bd == 12 { 5 } else { 3 };
            let r1 = [7u32, 11][case % 2];
            let mut plain = vec![0i16; w * (h + 7)];
            av1_filter_rows_plain(&fetch, cols, k, w, r0, &mut plain);
            let mut got = vec![-1i16; w * (h + 7)];
            av1_filter_rows(&fetch, cols, k, w, r0, &mut got);
            assert_eq!(got, plain, "rows, case {case}");
            let mut out_plain = vec![0i32; w * h];
            av1_filter_cols_plain(&plain, kv, w, h, r1, &mut out_plain);
            let mut out = vec![-1i32; w * h];
            av1_filter_cols(&plain, kv, w, h, r1, &mut out);
            assert_eq!(out, out_plain, "cols, case {case}");
            #[cfg(target_arch = "x86_64")]
            {
                let mut got = vec![-1i16; w * (h + 7)];
                // SAFETY: every x86-64 CPU has SSE2.
                unsafe { av1_filter_rows_sse2(&fetch, cols, k, w, r0, &mut got) };
                assert_eq!(got, plain, "rows sse2, case {case}");
                let mut out = vec![-1i32; w * h];
                // SAFETY: every x86-64 CPU has SSE2.
                unsafe { av1_filter_cols_sse2(&plain, kv, w, h, r1, &mut out) };
                assert_eq!(out, out_plain, "cols sse2, case {case}");
            }
        }
        // the extremes of i16 in the intermediate rows, the sharpest filter
        let sharp = &filters[2][8];
        let inter: Vec<i16> = (0..32 * 15).map(|i| if i % 3 == 0 { 32767 } else { -32768 }).collect();
        let mut a = vec![0i32; 32 * 8];
        let mut b = vec![0i32; 32 * 8];
        av1_filter_cols_plain(&inter, sharp, 32, 8, 11, &mut a);
        av1_filter_cols(&inter, sharp, 32, 8, 11, &mut b);
        assert_eq!(a, b);
    }

    #[test]
    fn av1_put_versions_agree() {
        let mut rng = Rng(0x1234_5678_9abc_def1);
        let widths = [1usize, 2, 3, 4, 7, 8, 9, 15, 16, 17, 31, 32, 33, 64, 128];
        for case in 0..3000 {
            let bd = [8u32, 10, 12][case % 3];
            let max = (1i32 << bd) - 1;
            let w = widths[case % widths.len()];
            let h = [1usize, 2, 3, 4, 8, 16][case % 6];
            let stride = w + case % 5;
            let compound = case % 2 == 1;
            let sh = if compound { 1 + [4u32, 4, 2][case % 3] } else { 0 };
            // values past both ends, as a filter's overshoot gives
            let span = 1i64 << (bd + if compound { 5 } else { 1 });
            let mut v = || (rng.below(span as u64 * 2) as i64 - span) as i32;
            let a: Vec<i32> = (0..w * h).map(|_| v()).collect();
            let b: Vec<i32> = (0..w * h).map(|_| v()).collect();
            let b = if compound { Some(&b[..]) } else { None };
            let len = (h - 1) * stride + w;
            let mut plain = vec![7u16; len];
            av1_put_plain(&a, b, w, h, sh, max, &mut plain, stride);
            let mut got = vec![7u16; len];
            av1_put(&a, b, w, h, sh, max, &mut got, stride);
            assert_eq!(got, plain, "case {case}");
            #[cfg(target_arch = "x86_64")]
            {
                let mut got = vec![7u16; len];
                // SAFETY: every x86-64 CPU has SSE2.
                unsafe { av1_put_sse2(&a, b, w, h, sh, max, &mut got, stride) };
                assert_eq!(got, plain, "sse2, case {case}");
            }
        }
        // the extremes of i32 (single prediction, packed with saturation)
        let a = [i32::MAX, i32::MIN, 70000, -70000, 4096, 4095, -1, 0, 1];
        let mut x = [0u16; 9];
        let mut y = [0u16; 9];
        av1_put_plain(&a, None, 9, 1, 0, 4095, &mut x, 9);
        av1_put(&a, None, 9, 1, 0, 4095, &mut y, 9);
        assert_eq!(x, y);
    }

    /// The AV1 kernels' speed, plain against the CPU's best, in turns (run by hand:
    /// `--ignored --nocapture av1_kernels_speed`).
    #[test]
    #[ignore]
    fn av1_kernels_speed() {
        use std::hint::black_box;
        use std::time::Instant;
        let mut rng = Rng(7);
        let wf = crate::av1::warped_filters();
        let sf = crate::av1::subpel_filters();
        let win: [i16; 225] = std::array::from_fn(|_| rng.below(256) as i16);
        let hoff: [u8; 120] = std::array::from_fn(|_| 64 + rng.below(64) as u8);
        let voff: [u8; 64] = std::array::from_fn(|_| 64 + rng.below(64) as u8);
        let fetch: Vec<i16> = (0..23 * 23).map(|_| rng.below(256) as i16).collect();
        let mut inter = vec![0i16; 16 * 23];
        let mut out = vec![0i32; 16 * 16];
        let pred: Vec<i32> = (0..16 * 16).map(|_| rng.below(300) as i32 - 20).collect();
        let mut px = vec![0u16; 16 * 32];
        let k = &sf[0][5];
        type Run<'a> = Box<dyn FnMut(bool) + 'a>;
        let mut kernels: Vec<(&str, Run)> = vec![
            ("warp 8x8", Box::new(|plain| {
                let r = if plain { av1_warp8x8_plain(&win, &wf, &hoff, &voff, 3, 11) } else { av1_warp8x8(&win, &wf, &hoff, &voff, 3, 11) };
                black_box(r);
            })),
            ("filter rows 16x23", Box::new(|plain| {
                if plain { av1_filter_rows_plain(&fetch, 23, k, 16, 3, &mut inter) } else { av1_filter_rows(&fetch, 23, k, 16, 3, &mut inter) }
                black_box(&inter);
            })),
            ("filter cols 16x16", Box::new(|plain| {
                let src = vec![100i16; 16 * 23];
                if plain { av1_filter_cols_plain(&src, k, 16, 16, 11, &mut out) } else { av1_filter_cols(&src, k, 16, 16, 11, &mut out) }
                black_box(&out);
            })),
            ("loop filter 16, 4 lines", Box::new(|plain| {
                let mut v: Av1Lines = std::array::from_fn(|k| [100 + k as i32 / 4; 4]);
                let r = if plain { av1_lf_filter4_plain(&mut v, [true; 4], 0, 20, 60, 2, 16, 8) } else { av1_lf_filter4(&mut v, [true; 4], 0, 20, 60, 2, 16, 8) };
                black_box((r, v));
            })),
            ("loop filter 4, 4 lines", Box::new(|plain| {
                let mut v: Av1Lines = std::array::from_fn(|k| [100 + 3 * (k as i32 % 3); 4]);
                let r = if plain { av1_lf_filter4_plain(&mut v, [true; 4], 0, 20, 60, 2, 4, 8) } else { av1_lf_filter4(&mut v, [true; 4], 0, 20, 60, 2, 4, 8) };
                black_box((r, v));
            })),
            ("cdef 8x8", Box::new(|plain| {
                let cwin: [i32; 144] = std::array::from_fn(|i| 100 + (i as i32 * 7) % 13);
                let taps: [Av1CdefTap; 12] = std::array::from_fn(|k| ([-13isize, 13, -1, 1, -12, 12][k % 6], [4, 2, 1][k % 3], 8, 2));
                let mut o = [[0i32; 8]; 8];
                if plain { av1_cdef_filter_plain(&cwin, &taps, 8, 8, &mut o) } else { av1_cdef_filter(&cwin, &taps, 8, 8, &mut o) }
                black_box(o);
            })),
            ("put 16x16", Box::new(|plain| {
                if plain { av1_put_plain(&pred, None, 16, 16, 0, 255, &mut px, 32) } else { av1_put(&pred, None, 16, 16, 0, 255, &mut px, 32) }
                black_box(&px);
            })),
        ];
        for (name, run) in kernels.iter_mut() {
            let mut best = [f64::MAX; 2];
            for _ in 0..5 {
                for (i, plain) in [true, false].into_iter().enumerate() {
                    let t = Instant::now();
                    for _ in 0..20000 {
                        run(plain);
                    }
                    best[i] = best[i].min(t.elapsed().as_nanos() as f64 / 20000.0);
                }
            }
            println!("{name}: plain {:.0} ns, simd {:.0} ns, {:.2}x", best[0], best[1], best[0] / best[1]);
        }
    }

    #[test]
    fn av1_lf_filter4_versions_agree() {
        let mut rng = Rng(0xdead_beef_cafe_f00d);
        for case in 0..60000 {
            let bd = [8u32, 10, 12][case % 3];
            let max = (1i64 << bd) - 1;
            // smooth lines (so the flat and wide filters run), rough ones, and the extremes
            let base = rng.below(1 << bd) as i64;
            let spread = [0u64, 1, 2, 4, 16, 64, 1 << bd][case % 7] << (bd - 8);
            let mut v: Av1Lines = [[0; 4]; 16];
            for row in v.iter_mut() {
                for x in row.iter_mut() {
                    let d = if spread == 0 { 0 } else { rng.below(2 * spread + 1) as i64 - spread as i64 };
                    *x = match case % 11 {
                        0 => 0,
                        1 => max as i32,
                        _ => (base + d).clamp(0, max) as i32,
                    };
                }
            }
            let on = [case % 13 != 0, true, case % 17 != 1, case % 5 != 2];
            let plane = case % 3 / 2 + (case / 3) % 2;
            let filter_size = [4usize, 8, 16, 6][case % 4];
            let filter_size = if plane != 0 { filter_size.min(8) } else { filter_size };
            let lvl = 1 + rng.below(63) as i32;
            let limit = (lvl >> 1).max(1) + (rng.below(8) as i32);
            let (blimit, thresh) = (2 * (lvl + 2) + limit, lvl >> 4);
            let mut a = v;
            let ra = av1_lf_filter4_plain(&mut a, on, plane.min(2), limit, blimit, thresh, filter_size, bd);
            let mut b = v;
            let rb = av1_lf_filter4(&mut b, on, plane.min(2), limit, blimit, thresh, filter_size, bd);
            assert_eq!((ra, a), (rb, b), "case {case}");
            #[cfg(target_arch = "x86_64")]
            {
                let mut b = v;
                // SAFETY: every x86-64 CPU has SSE2.
                let rb = unsafe { av1_lf_filter4_sse2(&mut b, on, plane.min(2), limit, blimit, thresh, filter_size, bd) };
                assert_eq!((ra, a), (rb, b), "sse2, case {case}");
            }
        }
    }

    #[test]
    fn av1_cdef_filter_versions_agree() {
        let mut rng = Rng(0x0bad_cafe_1234_5678);
        // the offsets CDEF's directions give: up to 2 rows and 2 columns away
        let offs: Vec<isize> = (-2isize..=2).flat_map(|r| (-2isize..=2).map(move |c| r * 12 + c)).collect();
        for case in 0..20000 {
            let bd = [8u32, 10, 12][case % 3];
            let base = rng.below(1 << bd) as i32;
            let spread = [1u64, 8, 64, 1 << bd][case % 4];
            let win: [i32; 144] = std::array::from_fn(|i| {
                if case % 5 == 0 && (i % 12 < 2 || i < 24) {
                    AV1_CDEF_OUTSIDE
                } else {
                    (base + rng.below(2 * spread) as i32 - spread as i32).clamp(0, (1 << bd) - 1)
                }
            });
            let sh = bd as i32 - 8;
            let pri = (rng.below(16) as i32) << sh;
            let sec = [0, 1, 2, 4][case % 4] << sh;
            let damping = 3 + rng.below(4) as i32 + sh;
            let adj = |t: i32| if t == 0 { 0 } else { (damping - (31 - (t as u32).leading_zeros() as i32)).max(0) as u32 };
            let taps: [Av1CdefTap; 12] = std::array::from_fn(|k| {
                let off = offs[rng.below(offs.len() as u64) as usize];
                if k % 3 == 0 { (off, [4, 3, 2][k % 3 + (case % 2)], pri, adj(pri)) } else { (off, [2, 1][k % 2], sec, adj(sec)) }
            });
            let (w, hh) = [(8, 8), (4, 4), (4, 8), (8, 4)][case % 4];
            let mut a = [[0i32; 8]; 8];
            av1_cdef_filter_plain(&win, &taps, w, hh, &mut a);
            let mut b = [[0i32; 8]; 8];
            av1_cdef_filter(&win, &taps, w, hh, &mut b);
            assert_eq!(a, b, "case {case}");
            #[cfg(target_arch = "x86_64")]
            {
                let mut b = [[0i32; 8]; 8];
                // SAFETY: every x86-64 CPU has SSE2.
                unsafe { av1_cdef_filter_sse2(&win, &taps, w, hh, &mut b) };
                assert_eq!(a, b, "sse2, case {case}");
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// H.264 (h264/inter.rs)
// ---------------------------------------------------------------------------------------------

/// The stride of an H.264 luma window: (h + 5) rows of the block's w + 5 samples (w, h at most
/// 16), each row 32 samples apart, the block's top-left full sample at (2, 2).
pub(crate) const H264_LWS: usize = 32;
/// An H.264 luma window's samples.
pub(crate) type H264Win = [u16; H264_LWS * 21];

/// H.264 luma sample interpolation (8.4.2.2.1, Table 8-12) of a w x h block (w 4, 8 or 16, h at
/// most 16) of 8-bit samples from its window, at the quarter-sample fraction (fx, fy) (0 to 3);
/// the samples into `out`, w wide.
pub(crate) fn h264_luma8(win: &H264Win, w: usize, h: usize, fx: i32, fy: i32, out: &mut [i32]) {
    assert!((w == 4 || w == 8 || w == 16) && h <= 16 && out.len() >= w * h && (0..4).contains(&fx) && (0..4).contains(&fy));
    #[cfg(target_arch = "x86_64")]
    if cpu().sse2 {
        // unsafe only because the function is compiled for SSE2, which cpu() found
        // SAFETY: compiled for SSE2, which cpu() found just above.
        unsafe { h264_luma8_sse2(win, w, h, fx, fy, out) };
        return;
    }
    h264_luma8_plain(win, w, h, fx, fy, out)
}

/// The plain version: the spec's formulas sample by sample.
fn h264_luma8_plain(win: &H264Win, w: usize, h: usize, fx: i32, fy: i32, out: &mut [i32]) {
    let s = |x: usize, y: usize| win[y * H264_LWS + x] as i32;
    let tap = |a: i32, b: i32, c: i32, d: i32, e: i32, f: i32| a - 5 * b + 20 * c + 20 * d - 5 * e + f;
    let clip = |v: i32| v.clamp(0, 255);
    // b1 at window row r, block column x; h1 at block row y, window column c
    let b1 = |x: usize, r: usize| tap(s(x, r), s(x + 1, r), s(x + 2, r), s(x + 3, r), s(x + 4, r), s(x + 5, r));
    let h1 = |c: usize, y: usize| tap(s(c, y), s(c, y + 1), s(c, y + 2), s(c, y + 3), s(c, y + 4), s(c, y + 5));
    let b = |x: usize, y: usize| clip((b1(x, y + 2) + 16) >> 5);
    let hh = |c: usize, y: usize| clip((h1(c, y) + 16) >> 5);
    let j = |x: usize, y: usize| clip((tap(b1(x, y), b1(x, y + 1), b1(x, y + 2), b1(x, y + 3), b1(x, y + 4), b1(x, y + 5)) + 512) >> 10);
    let avg = |a: i32, b: i32| (a + b + 1) >> 1;
    for y in 0..h {
        for x in 0..w {
            let g = |dx: usize, dy: usize| s(x + 2 + dx, y + 2 + dy);
            out[y * w + x] = match (fx, fy) {
                (0, 0) => g(0, 0),
                (1, 0) => avg(g(0, 0), b(x, y)),
                (2, 0) => b(x, y),
                (3, 0) => avg(g(1, 0), b(x, y)),
                (0, 1) => avg(g(0, 0), hh(x + 2, y)),
                (0, 2) => hh(x + 2, y),
                (0, 3) => avg(g(0, 1), hh(x + 2, y)),
                (1, 1) => avg(b(x, y), hh(x + 2, y)),
                (3, 1) => avg(b(x, y), hh(x + 3, y)),
                (1, 3) => avg(hh(x + 2, y), b(x, y + 1)),
                (3, 3) => avg(hh(x + 3, y), b(x, y + 1)),
                (2, 2) => j(x, y),
                (2, 1) => avg(b(x, y), j(x, y)),
                (2, 3) => avg(j(x, y), b(x, y + 1)),
                (1, 2) => avg(hh(x + 2, y), j(x, y)),
                _ => avg(j(x, y), hh(x + 3, y)),
            };
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
fn h264_luma8_sse2(win: &H264Win, w: usize, h: usize, fx: i32, fy: i32, out: &mut [i32]) {
    use std::arch::x86_64::*;
    // the bounds: every load below reads 8 samples at window row < h + 5 <= 21 and column
    // <= 8 + 5 + 3 (+ 8 lanes = 24 <= 32); every store writes within w * h of `out`
    assert!(w <= 16 && h <= 16 && out.len() >= w * h);
    let p = win.as_ptr();
    // 8 samples of window row r from column c
    let ld = |r: usize, c: usize| {
        debug_assert!(r < 21 && c + 8 <= H264_LWS);
        // in the window: r < 21, c + 8 <= 32 (above)
        // SAFETY: the window is H264_LWS samples a row and at least 21 rows; r < 21 and c + 8 <= H264_LWS (asserted at the top: w, h <= 16), so the 8 samples are inside it.
        unsafe { _mm_loadu_si128(p.add(r * H264_LWS + c) as *const __m128i) }
    };
    let five = _mm_set1_epi16(5);
    let twenty = _mm_set1_epi16(20);
    let zero = _mm_setzero_si128();
    let max = _mm_set1_epi16(255);
    // a - 5b + 20c + 20d - 5e + f on 16-bit lanes (8-bit samples: within -2550..10710)
    let tap = |a: __m128i, b: __m128i, c: __m128i, d: __m128i, e: __m128i, f: __m128i| {
        let s = _mm_add_epi16(a, f);
        let m5 = _mm_mullo_epi16(_mm_add_epi16(b, e), five);
        let m20 = _mm_mullo_epi16(_mm_add_epi16(c, d), twenty);
        _mm_add_epi16(_mm_sub_epi16(s, m5), m20)
    };
    let clip5 = |v: __m128i| _mm_min_epi16(_mm_max_epi16(_mm_srai_epi16(_mm_add_epi16(v, _mm_set1_epi16(16)), 5), zero), max);
    let b1 = |r: usize, x0: usize| tap(ld(r, x0), ld(r, x0 + 1), ld(r, x0 + 2), ld(r, x0 + 3), ld(r, x0 + 4), ld(r, x0 + 5));
    let h1 = |c: usize, y: usize| tap(ld(y, c), ld(y + 1, c), ld(y + 2, c), ld(y + 3, c), ld(y + 4, c), ld(y + 5, c));
    let need_j = (fx == 2 && fy != 0) || (fy == 2 && fx != 0);
    let mut x0 = 0;
    while x0 < w {
        // b1 on every window row, for j
        let mut rows = [zero; 21];
        if need_j {
            for (r, v) in rows.iter_mut().enumerate().take(h + 5) {
                *v = b1(r, x0);
            }
        }
        // j at block row y: the vertical tap of b1 in 32 bits (pmaddwd on pairs of rows)
        let j = |y: usize| {
            let pair = |a: __m128i, b: __m128i, k: i16| {
                let kk = _mm_set1_epi16(k);
                (_mm_madd_epi16(_mm_unpacklo_epi16(a, b), kk), _mm_madd_epi16(_mm_unpackhi_epi16(a, b), kk))
            };
            let (l0, h0) = pair(rows[y], rows[y + 5], 1);
            let (l1, h1) = pair(rows[y + 1], rows[y + 4], -5);
            let (l2, h2) = pair(rows[y + 2], rows[y + 3], 20);
            let r512 = _mm_set1_epi32(512);
            let lo = _mm_srai_epi32(_mm_add_epi32(_mm_add_epi32(_mm_add_epi32(l0, l1), l2), r512), 10);
            let hi = _mm_srai_epi32(_mm_add_epi32(_mm_add_epi32(_mm_add_epi32(h0, h1), h2), r512), 10);
            _mm_min_epi16(_mm_max_epi16(_mm_packs_epi32(lo, hi), zero), max)
        };
        let b = |y: usize| clip5(b1(y + 2, x0));
        let hh = |dx: usize, y: usize| clip5(h1(x0 + 2 + dx, y));
        let g = |dx: usize, dy: usize, y: usize| ld(y + 2 + dy, x0 + 2 + dx);
        let avg = |a: __m128i, b: __m128i| _mm_avg_epu16(a, b);
        for y in 0..h {
            let v = match (fx, fy) {
                (0, 0) => g(0, 0, y),
                (1, 0) => avg(g(0, 0, y), b(y)),
                (2, 0) => b(y),
                (3, 0) => avg(g(1, 0, y), b(y)),
                (0, 1) => avg(g(0, 0, y), hh(0, y)),
                (0, 2) => hh(0, y),
                (0, 3) => avg(g(0, 1, y), hh(0, y)),
                (1, 1) => avg(b(y), hh(0, y)),
                (3, 1) => avg(b(y), hh(1, y)),
                (1, 3) => avg(hh(0, y), b(y + 1)),
                (3, 3) => avg(hh(1, y), b(y + 1)),
                (2, 2) => j(y),
                (2, 1) => avg(b(y), j(y)),
                (2, 3) => avg(j(y), b(y + 1)),
                (1, 2) => avg(hh(0, y), j(y)),
                _ => avg(j(y), hh(1, y)),
            };
            // the 8 (or 4) samples widened to 32 bits, written through a checked slice
            let mut lanes = [0i32; 8];
            let lo = _mm_unpacklo_epi16(v, zero);
            let hi = _mm_unpackhi_epi16(v, zero);
            // lanes is 8 i32 = two 16-byte stores
            // SAFETY: `lanes` is [i32; 8], 32 bytes: the two 16-byte stores at 0 and 4 fill it exactly.
            unsafe {
                _mm_storeu_si128(lanes.as_mut_ptr() as *mut __m128i, lo);
                _mm_storeu_si128(lanes.as_mut_ptr().add(4) as *mut __m128i, hi);
            }
            let n = (w - x0).min(8);
            out[y * w + x0..y * w + x0 + n].copy_from_slice(&lanes[..n]);
        }
        x0 += 8;
    }
}

/// The stride of an H.264 chroma window: (h + 1) rows of the block's w + 1 samples (w 2, 4 or 8,
/// h at most 16), each row 16 samples apart.
pub(crate) const H264_CWS: usize = 16;
/// An H.264 chroma window's samples.
pub(crate) type H264CWin = [u16; H264_CWS * 17];

/// H.264 chroma sample interpolation (8.4.2.2.2, 8-266) of a w x h block (w 2, 4 or 8, h at most
/// 16) of 8-bit samples from its window at the eighth-sample fraction (fx, fy) (0 to 7); the
/// samples into `out`, w wide.
pub(crate) fn h264_chroma8(win: &H264CWin, w: usize, h: usize, fx: i32, fy: i32, out: &mut [i32]) {
    assert!((w == 2 || w == 4 || w == 8) && h <= 16 && out.len() >= w * h && (0..8).contains(&fx) && (0..8).contains(&fy));
    #[cfg(target_arch = "x86_64")]
    if cpu().sse2 {
        // unsafe only because the function is compiled for SSE2, which cpu() found
        // SAFETY: compiled for SSE2, which cpu() found just above.
        unsafe { h264_chroma8_sse2(win, w, h, fx, fy, out) };
        return;
    }
    h264_chroma8_plain(win, w, h, fx, fy, out)
}

fn h264_chroma8_plain(win: &H264CWin, w: usize, h: usize, fx: i32, fy: i32, out: &mut [i32]) {
    let (a, b, c, d) = ((8 - fx) * (8 - fy), fx * (8 - fy), (8 - fx) * fy, fx * fy);
    let s = |x: usize, y: usize| win[y * H264_CWS + x] as i32;
    for y in 0..h {
        for x in 0..w {
            out[y * w + x] = (a * s(x, y) + b * s(x + 1, y) + c * s(x, y + 1) + d * s(x + 1, y + 1) + 32) >> 6;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
fn h264_chroma8_sse2(win: &H264CWin, w: usize, h: usize, fx: i32, fy: i32, out: &mut [i32]) {
    use std::arch::x86_64::*;
    // the bounds: loads of 8 samples at row <= h <= 16 < 17 and column <= 1 (+ 8 <= 16)
    assert!(w <= 8 && h <= 16 && out.len() >= w * h);
    let p = win.as_ptr();
    let ld = |r: usize, c: usize| {
        debug_assert!(r < 17 && c + 8 <= H264_CWS);
        // in the window: r < 17, c + 8 <= 16 (above)
        // SAFETY: the window is H264_CWS samples a row and at least 17 rows; r < 17 and c + 8 <= H264_CWS (asserted at the top), so the 8 samples are inside it.
        unsafe { _mm_loadu_si128(p.add(r * H264_CWS + c) as *const __m128i) }
    };
    // the weights sum to 64: every sum fits 16 bits for 8-bit samples (at most 16352)
    let (a, b, c, d) = ((8 - fx) * (8 - fy), fx * (8 - fy), (8 - fx) * fy, fx * fy);
    let (a, b, c, d) = (_mm_set1_epi16(a as i16), _mm_set1_epi16(b as i16), _mm_set1_epi16(c as i16), _mm_set1_epi16(d as i16));
    let r32 = _mm_set1_epi16(32);
    let zero = _mm_setzero_si128();
    let mut t0 = ld(0, 0);
    let mut t1 = ld(0, 1);
    for y in 0..h {
        let u0 = ld(y + 1, 0);
        let u1 = ld(y + 1, 1);
        let s = _mm_add_epi16(_mm_add_epi16(_mm_mullo_epi16(t0, a), _mm_mullo_epi16(t1, b)), _mm_add_epi16(_mm_mullo_epi16(u0, c), _mm_mullo_epi16(u1, d)));
        let v = _mm_srli_epi16(_mm_add_epi16(s, r32), 6);
        let mut lanes = [0i32; 8];
        // lanes is 8 i32 = two 16-byte stores
        // SAFETY: `lanes` is [i32; 8], 32 bytes: the two 16-byte stores at 0 and 4 fill it exactly.
        unsafe {
            _mm_storeu_si128(lanes.as_mut_ptr() as *mut __m128i, _mm_unpacklo_epi16(v, zero));
            _mm_storeu_si128(lanes.as_mut_ptr().add(4) as *mut __m128i, _mm_unpackhi_epi16(v, zero));
        }
        out[y * w..y * w + w].copy_from_slice(&lanes[..w]);
        t0 = u0;
        t1 = u1;
    }
}

#[cfg(test)]
mod h264_tests {
    use super::*;

    #[test]
    fn h264_chroma8_versions_agree() {
        let mut seed = 0x0fed_cba9_8765_4321u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..200 {
            let mut win: H264CWin = [0; H264_CWS * 17];
            for v in win.iter_mut() {
                *v = match round % 10 {
                    0 => 0,
                    1 => 255,
                    _ => (next() & 255) as u16,
                };
            }
            for &w in &[2usize, 4, 8] {
                for &h in &[1usize, 2, 4, 8, 16] {
                    for fx in 0..8 {
                        for fy in 0..8 {
                            let mut a = vec![0; w * h];
                            let mut b = vec![-1; w * h];
                            h264_chroma8_plain(&win, w, h, fx, fy, &mut a);
                            h264_chroma8(&win, w, h, fx, fy, &mut b);
                            assert_eq!(a, b, "w {w} h {h} fraction ({fx}, {fy})");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn h264_luma8_versions_agree() {
        let mut seed = 0x1234_5678_9abc_def0u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..200 {
            let mut win: H264Win = [0; H264_LWS * 21];
            for v in win.iter_mut() {
                // edges: all 0, all 255, and random
                *v = match round % 10 {
                    0 => 0,
                    1 => 255,
                    _ => (next() & 255) as u16,
                };
            }
            for &w in &[4usize, 8, 16] {
                for &h in &[1usize, 2, 4, 8, 16] {
                    for fx in 0..4 {
                        for fy in 0..4 {
                            let mut a = vec![0; w * h];
                            let mut b = vec![-1; w * h];
                            h264_luma8_plain(&win, w, h, fx, fy, &mut a);
                            h264_luma8(&win, w, h, fx, fy, &mut b);
                            assert_eq!(a, b, "w {w} h {h} fraction ({fx}, {fy})");
                        }
                    }
                }
            }
        }
    }
}
