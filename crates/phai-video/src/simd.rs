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
//! 5. The conformance vectors (H.264 188 of 190; AV1 242/242 in phai-av1) stay exact with the SIMD in.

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
// used by H.264's kernels (AV1's are in phai-av1)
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

// AV1's kernels went with its decoder to Phai Studio's phai-av1 (2026-12-17).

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
