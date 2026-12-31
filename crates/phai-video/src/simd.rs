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
    #[cfg(test)]
    if PLAIN.get() {
        return Cpu::default();
    }
    static CPU: OnceLock<Cpu> = OnceLock::new();
    *CPU.get_or_init(|| limit(detect(), std::env::var("PHAI_SIMD").ok().as_deref()))
}

#[cfg(test)]
thread_local! {
    /// A test's thread that is to take the plain versions, to set beside the others.
    pub(crate) static PLAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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
// H.264 (h264/inter.rs, h264/transform.rs, h264/deblock.rs)
//
// The kernels with 8 lanes of 16 bits (SSE2) and with 16 (AVX2) are one text, `h264_kernels!`, put together twice with
// each width's instructions under the same names; what is written once for 8 lanes only (chroma, the transforms) is in
// `x8` below.
// ---------------------------------------------------------------------------------------------

/// A block's predicted samples: rows 16 apart; what lies past the block's width in a row is anything.
pub(crate) type H264Pred = [u16; 256];

/// The weights of a prediction (8.4.2.3) as one formula: ((p0 * w0 + p1 * w1 + round) >> shift) + off, clipped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct H264Weight {
    pub w0: i16,
    pub w1: i16,
    pub round: i32,
    pub shift: i32,
    pub off: i16,
}

/// H.264 luma sample interpolation (8.4.2.2.1, Table 8-12) of a w x h block (w 4, 8 or 16, h at most 16) of 8-bit
/// samples at the quarter-sample fraction (fx, fy) (0 to 3). `rows[r]` is the reference's row two above the block's
/// and r down, from two samples left of the block, max(w, 8) + 5 samples of it at least; rows the fraction does not
/// read ([`h264_luma_rows`]) may be empty.
pub(crate) fn h264_luma8(rows: &[&[u16]; 21], w: usize, h: usize, fx: i32, fy: i32, out: &mut H264Pred) {
    assert!((w == 4 || w == 8 || w == 16) && h <= 16 && (0..4).contains(&fx) && (0..4).contains(&fy));
    #[cfg(target_arch = "x86_64")]
    {
        if w == 16 && cpu().avx2 {
            // SAFETY: compiled for AVX2, which cpu() found just above.
            return unsafe { avx2::luma(rows, 0, h, fx, fy, out) };
        }
        if cpu().sse2 {
            for x in (0..w).step_by(8) {
                // SAFETY: compiled for SSE2, which cpu() found just above.
                unsafe { sse2::luma(rows, x, h, fx, fy, out) };
            }
            return;
        }
    }
    h264_luma8_plain(rows, w, h, fx, fy, out)
}

/// The rows of `h264_luma8` a fraction reads, for a block h high.
pub(crate) fn h264_luma_rows(h: usize, fy: i32) -> std::ops::Range<usize> {
    if fy == 0 {
        2..h + 2
    } else {
        0..h + 5
    }
}

/// The plain version: the spec's formulas sample by sample.
fn h264_luma8_plain(rows: &[&[u16]; 21], w: usize, h: usize, fx: i32, fy: i32, out: &mut H264Pred) {
    let s = |x: usize, y: usize| rows[y][x] as i32;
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
            out[y * 16 + x] = match (fx, fy) {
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
            } as u16;
        }
    }
}

/// H.264 chroma sample interpolation (8.4.2.2.2, 8-266) of a w x h block (w 2, 4 or 8, h at most 16) of 8-bit samples
/// at the eighth-sample fraction (fx, fy) (0 to 7). `rows[r]` is the reference's row r down from the block's first,
/// from the block's first sample, 9 samples of it at least (h + 1 rows).
pub(crate) fn h264_chroma8(rows: &[&[u16]; 17], w: usize, h: usize, fx: i32, fy: i32, out: &mut H264Pred) {
    assert!((w == 2 || w == 4 || w == 8) && h <= 16 && (0..8).contains(&fx) && (0..8).contains(&fy));
    #[cfg(target_arch = "x86_64")]
    if cpu().sse2 {
        // SAFETY: compiled for SSE2, which cpu() found just above.
        return unsafe { x8::chroma(rows, h, fx, fy, out) };
    }
    h264_chroma8_plain(rows, w, h, fx, fy, out)
}

fn h264_chroma8_plain(rows: &[&[u16]; 17], w: usize, h: usize, fx: i32, fy: i32, out: &mut H264Pred) {
    let (a, b, c, d) = ((8 - fx) * (8 - fy), fx * (8 - fy), (8 - fx) * fy, fx * fy);
    let s = |x: usize, y: usize| rows[y][x] as i32;
    for y in 0..h {
        for x in 0..w {
            out[y * 16 + x] = ((a * s(x, y) + b * s(x + 1, y) + c * s(x, y + 1) + d * s(x + 1, y + 1) + 32) >> 6) as u16;
        }
    }
}

/// Writes a w x h block (w 2, 4, 8 or 16) of 8-bit samples to `d`, rows `stride` apart: one prediction as it is, the
/// rounded mean of two, or either weighted (8.4.2.3).
pub(crate) fn h264_put8(d: &mut [u16], stride: usize, w: usize, h: usize, a: &H264Pred, b: Option<&H264Pred>, wt: Option<H264Weight>) {
    assert!(matches!(w, 2 | 4 | 8 | 16) && (1..=16).contains(&h) && stride >= w && d.len() >= (h - 1) * stride + w);
    #[cfg(target_arch = "x86_64")]
    {
        if w == 16 && cpu().avx2 {
            // SAFETY: compiled for AVX2, which cpu() found just above.
            return unsafe { avx2::put(d, stride, w, h, a, b, wt) };
        }
        if cpu().sse2 {
            // SAFETY: compiled for SSE2, which cpu() found just above.
            return unsafe { sse2::put(d, stride, w, h, a, b, wt) };
        }
    }
    h264_put8_plain(d, stride, w, h, a, b, wt)
}

fn h264_put8_plain(d: &mut [u16], stride: usize, w: usize, h: usize, a: &H264Pred, b: Option<&H264Pred>, wt: Option<H264Weight>) {
    for (y, row) in d.chunks_mut(stride).enumerate().take(h) {
        for (x, d) in row[..w].iter_mut().enumerate() {
            let p0 = a[y * 16 + x] as i32;
            let p1 = b.map(|b| b[y * 16 + x] as i32);
            *d = match wt {
                Some(k) => (((p0 * k.w0 as i32 + p1.unwrap_or(0) * k.w1 as i32 + k.round) >> k.shift) + k.off as i32).clamp(0, 255),
                None => p1.map_or(p0, |p1| (p0 + p1 + 1) >> 1),
            } as u16;
        }
    }
}

/// The inverse 4x4 transform of scaled coefficients (8.5.12.2) added to the samples at `d` (any depth up to 14 bits,
/// `max` the largest sample).
pub(crate) fn h264_idct4_add(d: &mut [u16], stride: usize, c: &[i32; 16], max: u16) {
    assert!(stride >= 4 && d.len() >= 3 * stride + 4 && max < 1 << 14);
    #[cfg(target_arch = "x86_64")]
    if cpu().sse2 {
        // SAFETY: compiled for SSE2, which cpu() found just above.
        return unsafe { x8::idct4_add(d, stride, c, max) };
    }
    h264_idct4_add_plain(d, stride, c, max)
}

fn h264_idct4_add_plain(d: &mut [u16], stride: usize, c: &[i32; 16], max: u16) {
    let mut c = *c;
    crate::h264::transform::idct4(&mut c);
    add_plain(d, stride, 4, &c, max);
}

/// The inverse 8x8 transform of scaled coefficients (8.5.13.2) added to the samples at `d`.
pub(crate) fn h264_idct8_add(d: &mut [u16], stride: usize, c: &[i32; 64], max: u16) {
    assert!(stride >= 8 && d.len() >= 7 * stride + 8 && max < 1 << 14);
    #[cfg(target_arch = "x86_64")]
    {
        if cpu().avx2 {
            // SAFETY: compiled for AVX2, which cpu() found just above.
            return unsafe { avx2_idct8_add(d, stride, c, max) };
        }
        if cpu().sse2 {
            // SAFETY: compiled for SSE2, which cpu() found just above.
            return unsafe { x8::idct8_add(d, stride, c, max) };
        }
    }
    h264_idct8_add_plain(d, stride, c, max)
}

fn h264_idct8_add_plain(d: &mut [u16], stride: usize, c: &[i32; 64], max: u16) {
    let mut c = *c;
    crate::h264::transform::idct8(&mut c);
    add_plain(d, stride, 8, &c, max);
}

fn add_plain(d: &mut [u16], stride: usize, n: usize, r: &[i32], max: u16) {
    for (row, r) in d.chunks_mut(stride).zip(r.chunks_exact(n)) {
        for (d, &r) in row[..n].iter_mut().zip(r) {
            *d = (*d as i32 + r).clamp(0, max as i32) as u16;
        }
    }
}

/// How an edge of 8-bit samples is filtered (8.7.2.2): alpha, beta, and tC0 of each of its samples, -1 where bS is 0;
/// `strong`: bS is 4 all along (tC0 is not read).
#[derive(Clone, Copy, Debug)]
pub(crate) struct H264Edge {
    pub alpha: i16,
    pub beta: i16,
    pub tc0: [i16; 16],
    pub strong: bool,
}

/// Filters a horizontal luma edge 16 samples long (8.7.2.3, 8.7.2.4): `p` begins at the row four above the edge, `q`
/// at the one below it.
pub(crate) fn h264_edge_h(p: &mut [u16], q: &mut [u16], stride: usize, e: &H264Edge) {
    assert!(stride >= 16 && p.len() >= 3 * stride + 16 && q.len() >= 3 * stride + 16);
    #[cfg(target_arch = "x86_64")]
    {
        if cpu().avx2 {
            // SAFETY: compiled for AVX2, which cpu() found just above.
            return unsafe { avx2::edge_h(p, q, stride, e) };
        }
        if cpu().sse2 {
            // SAFETY: compiled for SSE2, which cpu() found just above.
            return unsafe { sse2::edge_h(p, q, stride, e) };
        }
    }
    h264_edge_h_plain(p, q, stride, e)
}

/// Filters a vertical luma edge 16 rows long: `s` begins at the first row's sample four left of the edge.
pub(crate) fn h264_edge_v(s: &mut [u16], stride: usize, e: &H264Edge) {
    assert!(stride >= 8 && s.len() >= 15 * stride + 8);
    #[cfg(target_arch = "x86_64")]
    {
        if cpu().avx2 {
            // SAFETY: compiled for AVX2, which cpu() found just above.
            return unsafe { avx2_edge_v(s, stride, e) };
        }
        if cpu().sse2 {
            // SAFETY: compiled for SSE2, which cpu() found just above.
            return unsafe { x8::edge_v(s, stride, e) };
        }
    }
    h264_edge_v_plain(s, stride, e)
}

/// Filters a horizontal chroma edge 8 samples long: `p` begins at the row two above the edge, `q` at the one below it.
/// The first 8 of `tc0` are its samples'.
pub(crate) fn h264_chroma_edge_h(p: &mut [u16], q: &mut [u16], stride: usize, e: &H264Edge) {
    assert!(stride >= 8 && p.len() >= stride + 8 && q.len() >= stride + 8);
    #[cfg(target_arch = "x86_64")]
    if cpu().sse2 {
        // SAFETY: compiled for SSE2, which cpu() found just above.
        return unsafe { x8::chroma_edge_h(p, q, stride, e) };
    }
    h264_chroma_edge_h_plain(p, q, stride, e)
}

/// Filters a vertical chroma edge 8 rows long: `s` begins at the first row's sample two left of the edge.
pub(crate) fn h264_chroma_edge_v(s: &mut [u16], stride: usize, e: &H264Edge) {
    assert!(stride >= 4 && s.len() >= 7 * stride + 4);
    #[cfg(target_arch = "x86_64")]
    if cpu().sse2 {
        // SAFETY: compiled for SSE2, which cpu() found just above.
        return unsafe { x8::chroma_edge_v(s, stride, e) };
    }
    h264_chroma_edge_v_plain(s, stride, e)
}

/// The plain versions of the edges: the samples gathered, filtered one after another as deblock.rs does everywhere
/// else, and written back.
fn edge_plain(e: &H264Edge, chroma: bool, n: usize, mut at: impl FnMut(usize, usize, Option<u16>) -> u16) {
    use crate::h264::deblock::{filter_lanes, Lanes};
    let mut l = Lanes::default();
    for i in 0..n {
        if e.strong {
            l.set(i, 4, e.alpha as i32, e.beta as i32, 0);
        } else if e.tc0[i] >= 0 {
            l.set(i, 1, e.alpha as i32, e.beta as i32, e.tc0[i] as i32);
        }
    }
    let ks = if chroma { 2..6 } else { 0..8 };
    let mut v = [[0i32; 16]; 8];
    for k in ks.clone() {
        for i in 0..n {
            v[k][i] = at(k, i, None) as i32;
        }
    }
    filter_lanes(&mut v, n, &l, chroma, 255);
    for k in ks {
        for i in 0..n {
            at(k, i, Some(v[k][i] as u16));
        }
    }
}

/// Reads a sample, or writes it.
fn touch(s: &mut u16, v: Option<u16>) -> u16 {
    if let Some(v) = v {
        *s = v;
    }
    *s
}

fn h264_edge_h_plain(p: &mut [u16], q: &mut [u16], stride: usize, e: &H264Edge) {
    edge_plain(e, false, 16, |k, i, v| touch(if k < 4 { &mut p[k * stride + i] } else { &mut q[(k - 4) * stride + i] }, v));
}

fn h264_edge_v_plain(s: &mut [u16], stride: usize, e: &H264Edge) {
    edge_plain(e, false, 16, |k, i, v| touch(&mut s[i * stride + k], v));
}

fn h264_chroma_edge_h_plain(p: &mut [u16], q: &mut [u16], stride: usize, e: &H264Edge) {
    edge_plain(e, true, 8, |k, i, v| touch(if k < 4 { &mut p[(k - 2) * stride + i] } else { &mut q[(k - 4) * stride + i] }, v));
}

fn h264_chroma_edge_v_plain(s: &mut [u16], stride: usize, e: &H264Edge) {
    edge_plain(e, true, 8, |k, i, v| touch(&mut s[i * stride + k - 2], v));
}

/// One 8-point pass of the inverse 8x8 transform (8-358 to 8-381), with the instructions of a width.
#[cfg(target_arch = "x86_64")]
macro_rules! h264_pass8 {
    ($d:ident, $add:ident, $sub:ident, $sra:ident) => {{
        let d = $d;
        let e0 = $add(d[0], d[4]);
        let e1 = $sub($sub($sub(d[5], d[3]), d[7]), $sra::<1>(d[7]));
        let e2 = $sub(d[0], d[4]);
        let e3 = $sub($sub($add(d[1], d[7]), d[3]), $sra::<1>(d[3]));
        let e4 = $sub($sra::<1>(d[2]), d[6]);
        let e5 = $add($add($sub(d[7], d[1]), d[5]), $sra::<1>(d[5]));
        let e6 = $add(d[2], $sra::<1>(d[6]));
        let e7 = $add($add($add(d[3], d[5]), d[1]), $sra::<1>(d[1]));
        let f0 = $add(e0, e6);
        let f1 = $add(e1, $sra::<2>(e7));
        let f2 = $add(e2, e4);
        let f3 = $add(e3, $sra::<2>(e5));
        let f4 = $sub(e2, e4);
        let f5 = $sub($sra::<2>(e3), e5);
        let f6 = $sub(e0, e6);
        let f7 = $sub(e7, $sra::<2>(e1));
        [$add(f0, f7), $add(f2, f5), $add(f4, f3), $add(f6, f1), $sub(f6, f1), $sub(f4, f3), $sub(f2, f5), $sub(f0, f7)]
    }};
}

/// Eight rows of eight 16-bit samples turned (in each 128 bits, for AVX2).
#[cfg(target_arch = "x86_64")]
macro_rules! h264_turn8 {
    ($r:ident, $lo16:ident, $hi16:ident, $lo32:ident, $hi32:ident, $lo64:ident, $hi64:ident) => {{
        let r = $r;
        let (a0, a1, a2, a3) = ($lo16(r[0], r[1]), $hi16(r[0], r[1]), $lo16(r[2], r[3]), $hi16(r[2], r[3]));
        let (a4, a5, a6, a7) = ($lo16(r[4], r[5]), $hi16(r[4], r[5]), $lo16(r[6], r[7]), $hi16(r[6], r[7]));
        let (b0, b1, b2, b3) = ($lo32(a0, a2), $hi32(a0, a2), $lo32(a1, a3), $hi32(a1, a3));
        let (b4, b5, b6, b7) = ($lo32(a4, a6), $hi32(a4, a6), $lo32(a5, a7), $hi32(a5, a7));
        [$lo64(b0, b4), $hi64(b0, b4), $lo64(b1, b5), $hi64(b1, b5), $lo64(b2, b6), $hi64(b2, b6), $lo64(b3, b7), $hi64(b3, b7)]
    }};
}

/// The kernels written once for both widths: `V` is $n lanes of 16 bits, and each instruction has the same name in
/// the module that uses this.
#[cfg(target_arch = "x86_64")]
macro_rules! h264_kernels {
    ($feat:literal, $n:literal) => {
        /// a - 5b + 20c + 20d - 5e + f (8-bit samples: within -2550..10710).
        #[inline]
        #[target_feature(enable = $feat)]
        fn tap(a: V, b: V, c: V, d: V, e: V, f: V) -> V {
            add(add(a, f), mullo(sub(slli::<2>(add(c, d)), add(b, e)), set1(5)))
        }

        #[inline]
        #[target_feature(enable = $feat)]
        fn clip8(v: V) -> V {
            min(max(v, zero()), set1(255))
        }

        /// (v + 16) >> 5, clipped.
        #[inline]
        #[target_feature(enable = $feat)]
        fn clip5(v: V) -> V {
            clip8(srai::<5>(add(v, set1(16))))
        }

        /// b1 of a row: the horizontal filter before rounding.
        #[inline]
        #[target_feature(enable = $feat)]
        fn across(r: &[u16; $n + 5]) -> V {
            tap(load(&r[0..]), load(&r[1..]), load(&r[2..]), load(&r[3..]), load(&r[4..]), load(&r[5..]))
        }

        /// The interpolation of $n columns from `x` on (h264_luma8).
        #[target_feature(enable = $feat)]
        pub(super) fn luma(rows: &[&[u16]; 21], x: usize, h: usize, fx: i32, fy: i32, out: &mut H264Pred) {
            let none = [0u16; $n + 5];
            let mut r = [&none; 21];
            for i in h264_luma_rows(h, fy) {
                r[i] = rows[i][x..].first_chunk().expect("a row of the reference as long as its block needs");
            }
            // the full samples and the vertical filter's column to the right, for the fractions of three quarters
            let (cx, dy) = (2 + (fx == 3) as usize, 2 + (fy == 3) as usize);
            let down = |y: usize, c: usize| clip5(tap(load(&r[y][c..]), load(&r[y + 1][c..]), load(&r[y + 2][c..]), load(&r[y + 3][c..]), load(&r[y + 4][c..]), load(&r[y + 5][c..])));
            let rows_out = out.chunks_exact_mut(16).enumerate().take(h).map(|(y, o)| (y, &mut o[x..x + $n]));
            if fx == 0 && fy == 0 {
                for (y, o) in rows_out {
                    store(o, load(&r[y + 2][2..]));
                }
            } else if fy == 0 {
                for (y, o) in rows_out {
                    let b = clip5(across(r[y + 2]));
                    store(o, if fx == 2 { b } else { avg(b, load(&r[y + 2][cx..])) });
                }
            } else if fx == 0 {
                for (y, o) in rows_out {
                    let v = down(y, 2);
                    store(o, if fy == 2 { v } else { avg(v, load(&r[y + dy][2..])) });
                }
            } else if fx != 2 && fy != 2 {
                for (y, o) in rows_out {
                    store(o, avg(clip5(across(r[y + dy])), down(y, cx)));
                }
            } else {
                let mut b1 = [zero(); 21];
                for (b, r) in b1.iter_mut().zip(&r).take(h + 5) {
                    *b = across(r);
                }
                let (k0, k1, one) = (pair(1, -5), pair(20, 512), set1(1));
                for (y, o) in rows_out {
                    // j: the vertical filter of b1 in 32 bits, 512 added with the last product
                    let (s, t, u) = (add(b1[y], b1[y + 5]), add(b1[y + 1], b1[y + 4]), add(b1[y + 2], b1[y + 3]));
                    let lo = add32(madd(unpacklo(s, t), k0), madd(unpacklo(u, one), k1));
                    let hi = add32(madd(unpackhi(s, t), k0), madd(unpackhi(u, one), k1));
                    let j = clip8(packs32(srai32::<10>(lo), srai32::<10>(hi)));
                    store(
                        o,
                        match (fx, fy) {
                            (2, 2) => j,
                            (2, _) => avg(j, clip5(b1[y + dy])),
                            _ => avg(j, down(y, cx)),
                        },
                    );
                }
            }
        }

        /// h264_put8.
        #[target_feature(enable = $feat)]
        pub(super) fn put(d: &mut [u16], stride: usize, w: usize, h: usize, a: &H264Pred, b: Option<&H264Pred>, wt: Option<H264Weight>) {
            let rows = d.chunks_mut(stride).zip(a.chunks_exact(16)).zip(b.unwrap_or(a).chunks_exact(16)).take(h);
            let give = |d: &mut [u16], v: V| {
                if w == $n {
                    store(d, v);
                } else {
                    let mut t = [0u16; $n];
                    store(&mut t, v);
                    d[..w].copy_from_slice(&t[..w]);
                }
            };
            match (wt, b.is_some()) {
                (None, false) => {
                    for ((d, a), _) in rows {
                        d[..w].copy_from_slice(&a[..w]);
                    }
                }
                (None, true) => {
                    for ((d, a), b) in rows {
                        give(d, avg(load(a), load(b)));
                    }
                }
                (Some(k), two) => {
                    let (ks, rnd, sh, off) = (pair(k.w0, if two { k.w1 } else { 0 }), set1_32(k.round), count(k.shift), set1(k.off));
                    for ((d, a), b) in rows {
                        let (a, b) = (load(a), load(b));
                        let lo = sra32(add32(madd(unpacklo(a, b), ks), rnd), sh);
                        let hi = sra32(add32(madd(unpackhi(a, b), ks), rnd), sh);
                        give(d, clip8(adds(packs32(lo, hi), off)));
                    }
                }
            }
        }

        /// |a - b| < k.
        #[inline]
        #[target_feature(enable = $feat)]
        fn near(a: V, b: V, k: V) -> V {
            gt(k, max(sub(a, b), sub(b, a)))
        }

        /// a where m, else b.
        #[inline]
        #[target_feature(enable = $feat)]
        fn pick(m: V, a: V, b: V) -> V {
            or(and(m, a), andnot(m, b))
        }

        /// The luma filter of the samples p3, p2, p1, p0, q0, q1, q2, q3 of $n lanes (8.7.2.3, 8.7.2.4); false when
        /// nothing changes.
        #[inline]
        #[target_feature(enable = $feat)]
        pub(super) fn filter(v: &mut [V; 8], alpha: i16, beta: i16, tc0: V, strong: bool) -> bool {
            let [p3, p2, p1, p0, q0, q1, q2, q3] = *v;
            let b = set1(beta);
            // 8-460
            let mut on = and(near(p0, q0, set1(alpha)), and(near(p1, p0, b), near(q1, q0, b)));
            if !strong {
                on = and(on, gt(tc0, set1(-1)));
            }
            if !any(on) {
                return false;
            }
            let (ap, aq) = (near(p2, p0, b), near(q2, q0, b));
            if strong {
                let two = set1(2);
                let small = near(p0, q0, set1((alpha >> 2) + 2));
                let (ap, aq) = (and(ap, small), and(aq, small));
                let mid = add(p0, q0);
                let sp = add(add(p1, mid), two); // p1 + p0 + q0 + 2
                let sq = add(add(q1, mid), two);
                let p0s = srai::<3>(add(add(add(sp, sp), p2), q1));
                let p1s = srai::<2>(add(p2, sp));
                let p2s = srai::<3>(add(add(slli::<1>(add(p3, p2)), p2), add(sp, two)));
                let q0s = srai::<3>(add(add(add(sq, sq), q2), p1));
                let q1s = srai::<2>(add(q2, sq));
                let q2s = srai::<3>(add(add(slli::<1>(add(q3, q2)), q2), add(sq, two)));
                let p0w = srai::<2>(add(add(add(p1, p1), p0), add(q1, two)));
                let q0w = srai::<2>(add(add(add(q1, q1), q0), add(p1, two)));
                v[3] = pick(on, pick(ap, p0s, p0w), p0);
                v[4] = pick(on, pick(aq, q0s, q0w), q0);
                let (ap, aq) = (and(ap, on), and(aq, on));
                v[2] = pick(ap, p1s, p1);
                v[1] = pick(ap, p2s, p2);
                v[5] = pick(aq, q1s, q1);
                v[6] = pick(aq, q2s, q2);
                return true;
            }
            let bound = |v: V, t: V| min(max(v, sub(zero(), t)), t);
            // tC0 and one more for each side that is smooth (a mask is -1)
            let tc = sub(sub(tc0, ap), aq);
            let d = and(bound(srai::<3>(add(add(slli::<2>(sub(q0, p0)), sub(p1, q1)), set1(4))), tc), on);
            let mean = avg(p0, q0);
            let dp = bound(srai::<1>(sub(add(p2, mean), slli::<1>(p1))), tc0);
            let dq = bound(srai::<1>(sub(add(q2, mean), slli::<1>(q1))), tc0);
            v[3] = clip8(add(p0, d));
            v[4] = clip8(sub(q0, d));
            v[2] = add(p1, and(dp, and(ap, on)));
            v[5] = add(q1, and(dq, and(aq, on)));
            true
        }

        /// h264_edge_h.
        #[target_feature(enable = $feat)]
        pub(super) fn edge_h(p: &mut [u16], q: &mut [u16], stride: usize, e: &H264Edge) {
            for x in (0..16).step_by($n) {
                let mut v = [zero(); 8];
                for k in 0..4 {
                    v[k] = load(&p[k * stride + x..]);
                    v[4 + k] = load(&q[k * stride + x..]);
                }
                if !filter(&mut v, e.alpha, e.beta, load_i(&e.tc0[x..]), e.strong) {
                    continue;
                }
                for k in 1..4 {
                    store(&mut p[k * stride + x..], v[k]);
                    store(&mut q[(k - 1) * stride + x..], v[3 + k]);
                }
            }
        }

        /// The first $n of the samples, all of them there or a panic.
        #[inline]
        #[target_feature(enable = $feat)]
        fn load(s: &[u16]) -> V {
            let s: &[u16; $n] = s.first_chunk().expect("a vector of samples");
            // SAFETY: `s` is an array exactly as long as the vector; the load asks no alignment.
            unsafe { loadu(s.as_ptr() as *const V) }
        }

        #[inline]
        #[target_feature(enable = $feat)]
        fn load_i(s: &[i16]) -> V {
            let s: &[i16; $n] = s.first_chunk().expect("a vector of numbers");
            // SAFETY: `s` is an array exactly as long as the vector; the load asks no alignment.
            unsafe { loadu(s.as_ptr() as *const V) }
        }

        #[inline]
        #[target_feature(enable = $feat)]
        fn store(d: &mut [u16], v: V) {
            let d: &mut [u16; $n] = d.first_chunk_mut().expect("a vector of samples");
            // SAFETY: `d` is an array exactly as long as the vector; the store asks no alignment.
            unsafe { storeu(d.as_mut_ptr() as *mut V, v) }
        }

        /// Two 16-bit numbers side by side in every 32 bits (for madd).
        #[inline]
        #[target_feature(enable = $feat)]
        fn pair(a: i16, b: i16) -> V {
            set1_32((a as u16 as u32 | (b as u16 as u32) << 16) as i32)
        }

        #[inline]
        #[target_feature(enable = $feat)]
        fn any(m: V) -> bool {
            movemask(m) != 0
        }
    };
}

#[cfg(target_arch = "x86_64")]
mod sse2 {
    use super::{h264_luma_rows, H264Edge, H264Pred, H264Weight};
    use std::arch::x86_64::{
        __m128i as V, _mm_add_epi16 as add, _mm_add_epi32 as add32, _mm_adds_epi16 as adds, _mm_and_si128 as and, _mm_andnot_si128 as andnot, _mm_avg_epu16 as avg, _mm_cmpgt_epi16 as gt,
        _mm_cvtsi32_si128 as count, _mm_loadu_si128 as loadu, _mm_madd_epi16 as madd, _mm_max_epi16 as max, _mm_min_epi16 as min, _mm_movemask_epi8 as movemask, _mm_mullo_epi16 as mullo, _mm_or_si128 as or,
        _mm_packs_epi32 as packs32, _mm_set1_epi16 as set1, _mm_set1_epi32 as set1_32, _mm_setzero_si128 as zero, _mm_slli_epi16 as slli, _mm_sra_epi32 as sra32, _mm_srai_epi16 as srai, _mm_srai_epi32 as srai32,
        _mm_storeu_si128 as storeu, _mm_sub_epi16 as sub, _mm_unpackhi_epi16 as unpackhi, _mm_unpacklo_epi16 as unpacklo,
    };
    h264_kernels!("sse2", 8);
}

#[cfg(target_arch = "x86_64")]
mod avx2 {
    use super::{h264_luma_rows, H264Edge, H264Pred, H264Weight};
    use std::arch::x86_64::{
        __m256i as V, _mm256_add_epi16 as add, _mm256_add_epi32 as add32, _mm256_adds_epi16 as adds, _mm256_and_si256 as and, _mm256_andnot_si256 as andnot, _mm256_avg_epu16 as avg, _mm256_cmpgt_epi16 as gt,
        _mm256_loadu_si256 as loadu, _mm256_madd_epi16 as madd, _mm256_max_epi16 as max, _mm256_min_epi16 as min, _mm256_movemask_epi8 as movemask, _mm256_mullo_epi16 as mullo, _mm256_or_si256 as or,
        _mm256_packs_epi32 as packs32, _mm256_set1_epi16 as set1, _mm256_set1_epi32 as set1_32, _mm256_setzero_si256 as zero, _mm256_slli_epi16 as slli, _mm256_sra_epi32 as sra32, _mm256_srai_epi16 as srai,
        _mm256_srai_epi32 as srai32, _mm256_storeu_si256 as storeu, _mm256_sub_epi16 as sub, _mm256_unpackhi_epi16 as unpackhi, _mm256_unpacklo_epi16 as unpacklo, _mm_cvtsi32_si128 as count,
    };
    h264_kernels!("avx2", 16);
}

/// What is written for 8 lanes only (SSE2).
#[cfg(target_arch = "x86_64")]
mod x8 {
    use super::{sse2, H264Edge, H264Pred};
    use std::arch::x86_64::*;

    /// 8 samples of a slice, from its first.
    #[inline]
    #[target_feature(enable = "sse2")]
    fn ld(s: &[u16]) -> __m128i {
        let s: &[u16; 8] = s.first_chunk().expect("8 samples");
        // SAFETY: `s` is an array of 8 samples, the 16 bytes read; the load asks no alignment.
        unsafe { _mm_loadu_si128(s.as_ptr() as *const __m128i) }
    }

    #[inline]
    #[target_feature(enable = "sse2")]
    fn st(d: &mut [u16], v: __m128i) {
        let d: &mut [u16; 8] = d.first_chunk_mut().expect("8 samples");
        // SAFETY: `d` is an array of 8 samples, the 16 bytes written; the store asks no alignment.
        unsafe { _mm_storeu_si128(d.as_mut_ptr() as *mut __m128i, v) }
    }

    /// 4 samples of a slice, in the low half.
    #[inline]
    #[target_feature(enable = "sse2")]
    fn ld4(s: &[u16]) -> __m128i {
        let s: &[u16; 4] = s.first_chunk().expect("4 samples");
        // SAFETY: `s` is an array of 4 samples, the 8 bytes read.
        unsafe { _mm_loadl_epi64(s.as_ptr() as *const __m128i) }
    }

    #[inline]
    #[target_feature(enable = "sse2")]
    fn st4(d: &mut [u16], v: __m128i) {
        let d: &mut [u16; 4] = d.first_chunk_mut().expect("4 samples");
        // SAFETY: `d` is an array of 4 samples, the 8 bytes written.
        unsafe { _mm_storel_epi64(d.as_mut_ptr() as *mut __m128i, v) }
    }

    /// 4 coefficients.
    #[inline]
    #[target_feature(enable = "sse2")]
    fn ldc(s: &[i32]) -> __m128i {
        let s: &[i32; 4] = s.first_chunk().expect("4 coefficients");
        // SAFETY: `s` is an array of 4 numbers of 32 bits, the 16 bytes read; the load asks no alignment.
        unsafe { _mm_loadu_si128(s.as_ptr() as *const __m128i) }
    }

    /// h264_chroma8, 8 columns whatever the block's width.
    #[target_feature(enable = "sse2")]
    pub(super) fn chroma(rows: &[&[u16]; 17], h: usize, fx: i32, fy: i32, out: &mut H264Pred) {
        // the weights sum to 64: every sum fits 16 bits for 8-bit samples (at most 16352)
        let k = |v: i32| _mm_set1_epi16(v as i16);
        let (a, b, c, d) = (k((8 - fx) * (8 - fy)), k(fx * (8 - fy)), k((8 - fx) * fy), k(fx * fy));
        let r32 = _mm_set1_epi16(32);
        let (mut t0, mut t1) = (ld(rows[0]), ld(&rows[0][1..]));
        for (r, o) in rows[1..=h].iter().zip(out.chunks_exact_mut(16)) {
            let (u0, u1) = (ld(r), ld(&r[1..]));
            let s = _mm_add_epi16(_mm_add_epi16(_mm_mullo_epi16(t0, a), _mm_mullo_epi16(t1, b)), _mm_add_epi16(_mm_mullo_epi16(u0, c), _mm_mullo_epi16(u1, d)));
            st(o, _mm_srli_epi16::<6>(_mm_add_epi16(s, r32)));
            (t0, t1) = (u0, u1);
        }
    }

    #[inline]
    #[target_feature(enable = "sse2")]
    fn turn4(r: [__m128i; 4]) -> [__m128i; 4] {
        let (a, b) = (_mm_unpacklo_epi32(r[0], r[1]), _mm_unpacklo_epi32(r[2], r[3]));
        let (c, d) = (_mm_unpackhi_epi32(r[0], r[1]), _mm_unpackhi_epi32(r[2], r[3]));
        [_mm_unpacklo_epi64(a, b), _mm_unpackhi_epi64(a, b), _mm_unpacklo_epi64(c, d), _mm_unpackhi_epi64(c, d)]
    }

    /// One pass of the 4x4 transform over four columns.
    #[inline]
    #[target_feature(enable = "sse2")]
    fn pass4(d: [__m128i; 4]) -> [__m128i; 4] {
        let e0 = _mm_add_epi32(d[0], d[2]);
        let e1 = _mm_sub_epi32(d[0], d[2]);
        let e2 = _mm_sub_epi32(_mm_srai_epi32::<1>(d[1]), d[3]);
        let e3 = _mm_add_epi32(d[1], _mm_srai_epi32::<1>(d[3]));
        [_mm_add_epi32(e0, e3), _mm_add_epi32(e1, e2), _mm_sub_epi32(e1, e2), _mm_sub_epi32(e0, e3)]
    }

    /// h264_idct4_add.
    #[target_feature(enable = "sse2")]
    pub(super) fn idct4_add(d: &mut [u16], stride: usize, c: &[i32; 16], max: u16) {
        // along the rows (turned, so that each lane is a row), then down the columns
        let r = pass4(turn4([ldc(&c[0..]), ldc(&c[4..]), ldc(&c[8..]), ldc(&c[12..])]));
        let r = pass4(turn4(r));
        let (rnd, zero, top) = (_mm_set1_epi32(32), _mm_setzero_si128(), _mm_set1_epi16(max as i16));
        for (row, r) in d.chunks_mut(stride).zip(r) {
            let s = _mm_add_epi32(_mm_unpacklo_epi16(ld4(row), zero), _mm_srai_epi32::<6>(_mm_add_epi32(r, rnd)));
            st4(row, _mm_min_epi16(_mm_max_epi16(_mm_packs_epi32(s, s), zero), top));
        }
    }

    /// h264_idct8_add: the eight columns as two halves of four.
    #[target_feature(enable = "sse2")]
    pub(super) fn idct8_add(d: &mut [u16], stride: usize, c: &[i32; 64], max: u16) {
        let zero = _mm_setzero_si128();
        let (mut lo, mut hi) = ([zero; 8], [zero; 8]);
        for i in 0..8 {
            lo[i] = ldc(&c[i * 8..]);
            hi[i] = ldc(&c[i * 8 + 4..]);
        }
        for _ in 0..2 {
            // turned: the first four rows give the new left half's top four rows, and so on
            let [a, b, c, d] = [[lo[0], lo[1], lo[2], lo[3]], [lo[4], lo[5], lo[6], lo[7]], [hi[0], hi[1], hi[2], hi[3]], [hi[4], hi[5], hi[6], hi[7]]].map(|q| turn4(q));
            lo = pass8([a[0], a[1], a[2], a[3], c[0], c[1], c[2], c[3]]);
            hi = pass8([b[0], b[1], b[2], b[3], d[0], d[1], d[2], d[3]]);
        }
        let (rnd, top) = (_mm_set1_epi32(32), _mm_set1_epi16(max as i16));
        for ((row, l), h) in d.chunks_mut(stride).zip(lo).zip(hi) {
            let s = ld(row);
            let l = _mm_add_epi32(_mm_unpacklo_epi16(s, zero), _mm_srai_epi32::<6>(_mm_add_epi32(l, rnd)));
            let h = _mm_add_epi32(_mm_unpackhi_epi16(s, zero), _mm_srai_epi32::<6>(_mm_add_epi32(h, rnd)));
            st(row, _mm_min_epi16(_mm_max_epi16(_mm_packs_epi32(l, h), zero), top));
        }
    }

    /// One pass of the 8x8 transform over four columns.
    #[inline]
    #[target_feature(enable = "sse2")]
    fn pass8(d: [__m128i; 8]) -> [__m128i; 8] {
        h264_pass8!(d, _mm_add_epi32, _mm_sub_epi32, _mm_srai_epi32)
    }

    /// Eight rows of eight samples turned.
    #[inline]
    #[target_feature(enable = "sse2")]
    fn turn8(r: [__m128i; 8]) -> [__m128i; 8] {
        h264_turn8!(r, _mm_unpacklo_epi16, _mm_unpackhi_epi16, _mm_unpacklo_epi32, _mm_unpackhi_epi32, _mm_unpacklo_epi64, _mm_unpackhi_epi64)
    }

    /// h264_edge_v.
    #[target_feature(enable = "sse2")]
    pub(super) fn edge_v(s: &mut [u16], stride: usize, e: &H264Edge) {
        for half in 0..2 {
            let s = &mut s[half * 8 * stride..];
            let mut r = [_mm_setzero_si128(); 8];
            for (r, row) in r.iter_mut().zip(s.chunks(stride)) {
                *r = ld(row);
            }
            let mut v = turn8(r);
            let tc: [u16; 8] = std::array::from_fn(|i| e.tc0[half * 8 + i] as u16);
            if sse2::filter(&mut v, e.alpha, e.beta, ld(&tc), e.strong) {
                for (row, r) in s.chunks_mut(stride).zip(turn8(v)) {
                    st(row, r);
                }
            }
        }
    }

    /// The chroma filter: the new p0 and q0 (8.7.2.3, 8.7.2.4), or None when nothing changes.
    #[inline]
    #[target_feature(enable = "sse2")]
    fn chroma_filter(p1: __m128i, p0: __m128i, q0: __m128i, q1: __m128i, e: &H264Edge) -> Option<(__m128i, __m128i)> {
        let near = |a: __m128i, b: __m128i, k: i16| _mm_cmpgt_epi16(_mm_set1_epi16(k), _mm_max_epi16(_mm_sub_epi16(a, b), _mm_sub_epi16(b, a)));
        let tc: [u16; 8] = std::array::from_fn(|i| e.tc0[i] as u16);
        let tc0 = ld(&tc);
        let mut on = _mm_and_si128(near(p0, q0, e.alpha), _mm_and_si128(near(p1, p0, e.beta), near(q1, q0, e.beta)));
        if !e.strong {
            on = _mm_and_si128(on, _mm_cmpgt_epi16(tc0, _mm_set1_epi16(-1)));
        }
        if _mm_movemask_epi8(on) == 0 {
            return None;
        }
        if e.strong {
            let two = _mm_set1_epi16(2);
            let mean = |a: __m128i, b: __m128i, c: __m128i| _mm_srai_epi16::<2>(_mm_add_epi16(_mm_add_epi16(_mm_add_epi16(a, a), b), _mm_add_epi16(c, two)));
            let pick = |a: __m128i, b: __m128i| _mm_or_si128(_mm_and_si128(on, a), _mm_andnot_si128(on, b));
            return Some((pick(mean(p1, p0, q1), p0), pick(mean(q1, q0, p1), q0)));
        }
        let (zero, top) = (_mm_setzero_si128(), _mm_set1_epi16(255));
        let tc = _mm_add_epi16(tc0, _mm_set1_epi16(1));
        let d = _mm_srai_epi16::<3>(_mm_add_epi16(_mm_add_epi16(_mm_slli_epi16::<2>(_mm_sub_epi16(q0, p0)), _mm_sub_epi16(p1, q1)), _mm_set1_epi16(4)));
        let d = _mm_and_si128(_mm_min_epi16(_mm_max_epi16(d, _mm_sub_epi16(zero, tc)), tc), on);
        let clip = |v: __m128i| _mm_min_epi16(_mm_max_epi16(v, zero), top);
        Some((clip(_mm_add_epi16(p0, d)), clip(_mm_sub_epi16(q0, d))))
    }

    /// h264_chroma_edge_h.
    #[target_feature(enable = "sse2")]
    pub(super) fn chroma_edge_h(p: &mut [u16], q: &mut [u16], stride: usize, e: &H264Edge) {
        if let Some((p0, q0)) = chroma_filter(ld(p), ld(&p[stride..]), ld(q), ld(&q[stride..]), e) {
            st(&mut p[stride..], p0);
            st(q, q0);
        }
    }

    /// h264_chroma_edge_v.
    #[target_feature(enable = "sse2")]
    pub(super) fn chroma_edge_v(s: &mut [u16], stride: usize, e: &H264Edge) {
        let mut r = [_mm_setzero_si128(); 8];
        for (r, row) in r.iter_mut().zip(s.chunks(stride)) {
            *r = ld4(row);
        }
        let v = turn8(r);
        if let Some((p0, q0)) = chroma_filter(v[0], v[1], v[2], v[3], e) {
            let zero = _mm_setzero_si128();
            for (row, r) in s.chunks_mut(stride).zip(turn8([v[0], p0, q0, v[3], zero, zero, zero, zero])) {
                st4(row, r);
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn avx2_idct8_add(d: &mut [u16], stride: usize, c: &[i32; 64], max: u16) {
    use std::arch::x86_64::*;
    let mut r = [_mm256_setzero_si256(); 8];
    for (r, c) in r.iter_mut().zip(c.as_chunks::<8>().0) {
        // SAFETY: `c` is an array of 8 numbers of 32 bits, the 32 bytes read; the load asks no alignment.
        *r = unsafe { _mm256_loadu_si256(c.as_ptr() as *const __m256i) };
    }
    for _ in 0..2 {
        // turned: by 32 bits, by 64, then the halves
        let t: [__m256i; 8] = std::array::from_fn(|i| {
            let (a, b) = (r[(i / 2) * 2], r[(i / 2) * 2 + 1]);
            if i % 2 == 0 { _mm256_unpacklo_epi32(a, b) } else { _mm256_unpackhi_epi32(a, b) }
        });
        let quad = |k: usize| [_mm256_unpacklo_epi64(t[k], t[k + 2]), _mm256_unpackhi_epi64(t[k], t[k + 2]), _mm256_unpacklo_epi64(t[k + 1], t[k + 3]), _mm256_unpackhi_epi64(t[k + 1], t[k + 3])];
        let (u, w) = (quad(0), quad(4));
        let turned: [__m256i; 8] = std::array::from_fn(|i| if i < 4 { _mm256_permute2x128_si256::<0x20>(u[i], w[i]) } else { _mm256_permute2x128_si256::<0x31>(u[i - 4], w[i - 4]) });
        r = h264_pass8!(turned, _mm256_add_epi32, _mm256_sub_epi32, _mm256_srai_epi32);
    }
    let (rnd, zero, top) = (_mm256_set1_epi32(32), _mm_setzero_si128(), _mm_set1_epi16(max as i16));
    for (row, r) in d.chunks_mut(stride).zip(r) {
        let row: &mut [u16; 8] = row.first_chunk_mut().expect("8 samples");
        // SAFETY: `row` is an array of 8 samples, the 16 bytes read.
        let s = _mm256_cvtepu16_epi32(unsafe { _mm_loadu_si128(row.as_ptr() as *const __m128i) });
        let s = _mm256_add_epi32(s, _mm256_srai_epi32::<6>(_mm256_add_epi32(r, rnd)));
        let s = _mm_packs_epi32(_mm256_castsi256_si128(s), _mm256_extracti128_si256::<1>(s));
        // SAFETY: `row` is an array of 8 samples, the 16 bytes written.
        unsafe { _mm_storeu_si128(row.as_mut_ptr() as *mut __m128i, _mm_min_epi16(_mm_max_epi16(s, zero), top)) };
    }
}

/// h264_edge_v with rows 0-7 in the low halves and 8-15 in the high ones.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn avx2_edge_v(s: &mut [u16], stride: usize, e: &H264Edge) {
    use std::arch::x86_64::*;
    #[inline]
    #[target_feature(enable = "avx2")]
    fn turn(r: [__m256i; 8]) -> [__m256i; 8] {
        h264_turn8!(r, _mm256_unpacklo_epi16, _mm256_unpackhi_epi16, _mm256_unpacklo_epi32, _mm256_unpackhi_epi32, _mm256_unpacklo_epi64, _mm256_unpackhi_epi64)
    }
    let (top, bottom) = s.split_at_mut(8 * stride);
    let mut r = [_mm256_setzero_si256(); 8];
    for ((r, a), b) in r.iter_mut().zip(top.chunks(stride)).zip(bottom.chunks(stride)) {
        let (a, b): (&[u16; 8], &[u16; 8]) = (a.first_chunk().expect("8 samples"), b.first_chunk().expect("8 samples"));
        // SAFETY: each is an array of 8 samples, the 16 bytes read.
        *r = unsafe { _mm256_inserti128_si256::<1>(_mm256_castsi128_si256(_mm_loadu_si128(a.as_ptr() as *const __m128i)), _mm_loadu_si128(b.as_ptr() as *const __m128i)) };
    }
    let mut v = turn(r);
    // SAFETY: tc0 is an array of 16 numbers of 16 bits, the 32 bytes read.
    let tc = unsafe { _mm256_loadu_si256(e.tc0.as_ptr() as *const __m256i) };
    if !avx2::filter(&mut v, e.alpha, e.beta, tc, e.strong) {
        return;
    }
    for ((r, a), b) in turn(v).into_iter().zip(top.chunks_mut(stride)).zip(bottom.chunks_mut(stride)) {
        let (a, b): (&mut [u16; 8], &mut [u16; 8]) = (a.first_chunk_mut().expect("8 samples"), b.first_chunk_mut().expect("8 samples"));
        // SAFETY: each is an array of 8 samples, the 16 bytes written.
        unsafe {
            _mm_storeu_si128(a.as_mut_ptr() as *mut __m128i, _mm256_castsi256_si128(r));
            _mm_storeu_si128(b.as_mut_ptr() as *mut __m128i, _mm256_extracti128_si256::<1>(r));
        }
    }
}

#[cfg(test)]
mod h264_tests {
    use super::*;

    /// Numbers that look random, the same every time.
    struct Rnd(u64);
    impl Rnd {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> i32 {
            (self.next() % n) as i32
        }
        /// Samples: all 0, all 255, the two mixed, near one another (what edges filter), or any.
        fn samples(&mut self, round: usize, n: usize, max: u16) -> Vec<u16> {
            let near = self.below(max as u64 - 12) as u16;
            (0..n)
                .map(|_| match round % 8 {
                    0 => 0,
                    1 => max,
                    2 => max * self.below(2) as u16,
                    3..=5 => near + self.below(12) as u16,
                    _ => self.below(max as u64 + 1) as u16,
                })
                .collect()
        }
    }

    /// Each version there is, by name, called beside the plain one: on x86-64 the SSE2 one is tried on every machine,
    /// the AVX2 one where the machine has it.
    #[cfg(target_arch = "x86_64")]
    fn has_avx2() -> bool {
        detect().avx2
    }

    fn block(o: &H264Pred, w: usize, h: usize) -> Vec<u16> {
        o.chunks(16).take(h).flat_map(|r| r[..w].to_vec()).collect()
    }

    #[test]
    fn h264_luma8_versions_agree() {
        let mut r = Rnd(0x1234_5678_9abc_def0);
        for round in 0..120 {
            // rows exactly as long as asked for: one read past the end would panic
            for &w in &[4usize, 8, 16] {
                let len = w.max(8) + 5;
                let win = r.samples(round, 21 * len, 255);
                for &h in &[1usize, 2, 4, 8, 16] {
                    for (fx, fy) in (0..16).map(|k| (k % 4, k / 4)) {
                        let need = h264_luma_rows(h, fy);
                        let rows: [&[u16]; 21] = std::array::from_fn(|i| if need.contains(&i) { &win[i * len..(i + 1) * len] } else { &[] });
                        let (mut a, mut b) = ([0; 256], [9; 256]);
                        h264_luma8_plain(&rows, w, h, fx, fy, &mut a);
                        h264_luma8(&rows, w, h, fx, fy, &mut b);
                        assert_eq!(block(&a, w, h), block(&b, w, h), "w {w} h {h} fraction ({fx}, {fy})");
                        #[cfg(target_arch = "x86_64")]
                        {
                            let mut c = [9; 256];
                            for x in (0..w).step_by(8) {
                                // SAFETY: every x86-64 CPU has SSE2.
                                unsafe { sse2::luma(&rows, x, h, fx, fy, &mut c) };
                            }
                            assert_eq!(block(&a, w, h), block(&c, w, h), "SSE2: w {w} h {h} fraction ({fx}, {fy})");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn h264_chroma8_versions_agree() {
        let mut r = Rnd(0x0fed_cba9_8765_4321);
        for round in 0..100 {
            let win = r.samples(round, 17 * 9, 255);
            let rows: [&[u16]; 17] = std::array::from_fn(|i| &win[i * 9..(i + 1) * 9]);
            for &w in &[2usize, 4, 8] {
                for &h in &[1usize, 2, 4, 8, 16] {
                    for (fx, fy) in (0..64).map(|k| (k % 8, k / 8)) {
                        let (mut a, mut b) = ([0; 256], [9; 256]);
                        h264_chroma8_plain(&rows, w, h, fx, fy, &mut a);
                        h264_chroma8(&rows, w, h, fx, fy, &mut b);
                        assert_eq!(block(&a, w, h), block(&b, w, h), "w {w} h {h} fraction ({fx}, {fy})");
                    }
                }
            }
        }
    }

    #[test]
    fn h264_put8_versions_agree() {
        let mut r = Rnd(0x5555_1234_aaaa_9876);
        for round in 0..400 {
            let a: H264Pred = r.samples(round, 256, 255).try_into().unwrap();
            let b: H264Pred = r.samples(round + 3, 256, 255).try_into().unwrap();
            // the weights' ends too: -128 to 127, implicit ones to 128, offsets to 127, shifts 0 to 8
            let w = |r: &mut Rnd| if round % 5 == 0 { [-128, 127, 128, 0][r.below(4) as usize] } else { r.below(257) as i16 - 128 };
            let shift = r.below(9);
            let wt = H264Weight { w0: w(&mut r), w1: w(&mut r), round: if shift > 0 { 1 << (shift - 1) } else { 0 }, shift, off: r.below(256) as i16 - 128 };
            for &w in &[2usize, 4, 8, 16] {
                for &h in &[1usize, 2, 4, 8, 16] {
                    for stride in [16usize, 19, 40] {
                        // exactly as long as the block needs, and what is not the block's stays
                        let start = r.samples(7, (h - 1) * stride + w, 255);
                        for (two, weighted) in [(false, false), (true, false), (false, true), (true, true)] {
                            let (b, k) = (two.then_some(&b), weighted.then_some(wt));
                            let (mut x, mut y) = (start.clone(), start.clone());
                            h264_put8_plain(&mut x, stride, w, h, &a, b, k);
                            h264_put8(&mut y, stride, w, h, &a, b, k);
                            assert_eq!(x, y, "w {w} h {h} stride {stride} {k:?} two {two}");
                            #[cfg(target_arch = "x86_64")]
                            if w == 8 {
                                let mut z = start.clone();
                                // SAFETY: every x86-64 CPU has SSE2.
                                unsafe { sse2::put(&mut z, stride, w, h, &a, b, k) };
                                assert_eq!(x, z, "SSE2: w {w} h {h} stride {stride} {k:?} two {two}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn h264_transforms_versions_agree() {
        let mut r = Rnd(0x7777_0001_dead_beef);
        for round in 0..3000 {
            // coefficients as large as `lim` lets a lying stream make them, usual ones, and few
            let big: u64 = [1 << 25, 1 << 16, 2000, 64][round % 4];
            let few = round % 3 == 0;
            let mut c = [0i32; 64];
            for v in c.iter_mut() {
                if !few || r.below(8) == 0 {
                    *v = r.below(big + 1) - (big / 2) as i32;
                }
            }
            let max = [255u16, 1023, 16383][round % 3];
            for stride in [8usize, 13] {
                let start = r.samples(round, 7 * stride + 8, max);
                let (mut x, mut y) = (start.clone(), start.clone());
                h264_idct8_add_plain(&mut x, stride, &c, max);
                h264_idct8_add(&mut y, stride, &c, max);
                assert_eq!(x, y, "8x8");
                #[cfg(target_arch = "x86_64")]
                {
                    let mut z = start.clone();
                    // SAFETY: every x86-64 CPU has SSE2.
                    unsafe { x8::idct8_add(&mut z, stride, &c, max) };
                    assert_eq!(x, z, "8x8, SSE2");
                }
                let c4: [i32; 16] = c[..16].try_into().unwrap();
                let (mut x, mut y) = (start[..3 * stride + 4].to_vec(), start[..3 * stride + 4].to_vec());
                h264_idct4_add_plain(&mut x, stride, &c4, max);
                h264_idct4_add(&mut y, stride, &c4, max);
                assert_eq!(x, y, "4x4");
            }
        }
    }

    #[test]
    fn h264_edges_versions_agree() {
        let mut r = Rnd(0x0bad_cafe_1357_2468);
        let mut changed = 0;
        for round in 0..6000 {
            let mut tc0 = [0i16; 16];
            for g in tc0.chunks_mut(if round % 2 == 0 { 4 } else { 1 }) {
                g.fill(r.below(27) as i16 - 1);
            }
            // alpha to 255, beta to 18 (Table 8-16)
            let e = H264Edge { alpha: r.below(256) as i16, beta: r.below(19) as i16, tc0, strong: round % 3 == 0 };
            let stride = [16usize, 17, 24][round % 3];
            let p = r.samples(3 + round % 5, 3 * stride + 16, 255);
            // the other side a little off this one, so that the step is an edge to filter
            let q: Vec<u16> = p.iter().map(|&v| (v as i32 + r.below(9) - 4).clamp(0, 255) as u16).collect();
            let (mut a, mut b) = ((p.clone(), q.clone()), (p.clone(), q.clone()));
            h264_edge_h_plain(&mut a.0, &mut a.1, stride, &e);
            h264_edge_h(&mut b.0, &mut b.1, stride, &e);
            assert_eq!(a, b, "{e:?}");
            changed += (a.0 != p) as u32;
            #[cfg(target_arch = "x86_64")]
            {
                let mut c = (p.clone(), q.clone());
                // SAFETY: every x86-64 CPU has SSE2.
                unsafe { sse2::edge_h(&mut c.0, &mut c.1, stride, &e) };
                assert_eq!(a, c, "SSE2: {e:?}");
            }
            let (mut a, mut b) = ((p[..stride + 8].to_vec(), q[..stride + 8].to_vec()), (p[..stride + 8].to_vec(), q[..stride + 8].to_vec()));
            h264_chroma_edge_h_plain(&mut a.0, &mut a.1, stride, &e);
            h264_chroma_edge_h(&mut b.0, &mut b.1, stride, &e);
            assert_eq!(a, b, "chroma: {e:?}");
            let stride = [8usize, 9, 24][round % 3];
            let s = r.samples(3 + round % 5, 15 * stride + 8, 255);
            let (mut a, mut b) = (s.clone(), s.clone());
            h264_edge_v_plain(&mut a, stride, &e);
            h264_edge_v(&mut b, stride, &e);
            assert_eq!(a, b, "upright: {e:?}");
            changed += (a != s) as u32;
            #[cfg(target_arch = "x86_64")]
            {
                let mut c = s.clone();
                // SAFETY: every x86-64 CPU has SSE2.
                unsafe { x8::edge_v(&mut c, stride, &e) };
                assert_eq!(a, c, "upright, SSE2: {e:?}");
            }
            let s = &s[..7 * stride + 4];
            let (mut a, mut b) = (s.to_vec(), s.to_vec());
            h264_chroma_edge_v_plain(&mut a, stride, &e);
            h264_chroma_edge_v(&mut b, stride, &e);
            assert_eq!(a, b, "upright chroma: {e:?}");
        }
        assert!(changed > 3000, "the samples tried are filtered: {changed}");
        #[cfg(target_arch = "x86_64")]
        println!("AVX2 {}", if has_avx2() { "tried" } else { "not on this machine" });
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing (picture.rs): the scaler's blends and the matrix, with AVX2; other CPUs take the plain loops.
// ---------------------------------------------------------------------------------------------

/// A pixel drawn: 4 bytes of which every value is one. Only for the two kinds below: matrix_row writes them as bytes.
pub(crate) trait Pixel: Copy + Send {
    /// Whether red is the first byte in memory on a little-endian CPU (else blue is).
    // read by the x86-64 version only
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    const RED_FIRST: bool;
    fn rgb(r: u32, g: u32, b: u32) -> Self;
}

/// 0xFFRRGGBB.
impl Pixel for u32 {
    const RED_FIRST: bool = false;
    #[inline(always)]
    fn rgb(r: u32, g: u32, b: u32) -> u32 {
        0xFF00_0000 | r << 16 | g << 8 | b
    }
}

/// The bytes R, G, B, A.
impl Pixel for [u8; 4] {
    const RED_FIRST: bool = true;
    #[inline(always)]
    fn rgb(r: u32, g: u32, b: u32) -> [u8; 4] {
        [r as u8, g as u8, b as u8, 255]
    }
}

/// Two rows of samples blended: ((2^14 - w) * a + w * b + 2^(depth - 1)) >> depth, at most 2^14 - 1, for depths of
/// 1 to 14 bits and `w` at most 2^14. Samples past 15 bits (none of such depths) count as 2^15 - 1.
pub(crate) fn blend_rows(out: &mut [u16], a: &[u16], b: &[u16], w: u32, depth: u32) {
    assert!(a.len() >= out.len() && b.len() >= out.len() && w <= 1 << 14 && (1..=14).contains(&depth));
    #[cfg(target_arch = "x86_64")]
    if cpu().avx2 {
        // SAFETY: compiled for AVX2, which cpu() found just above.
        return unsafe { draw_avx2::blend_rows(out, a, b, w, depth) };
    }
    blend_rows_plain(out, a, b, w, depth)
}

fn blend_rows_plain(out: &mut [u16], a: &[u16], b: &[u16], w: u32, depth: u32) {
    let (w0, rnd) = ((1 << 14) - w, 1u32 << (depth - 1));
    for ((o, &a), &b) in out.iter_mut().zip(a).zip(b) {
        *o = ((w0 * a.min(0x7FFF) as u32 + w * b.min(0x7FFF) as u32 + rnd) >> depth).min((1 << 14) - 1) as u16;
    }
}

/// How a row is scaled across by pairs of neighbouring samples, four outputs at a time: where the eight samples they
/// are taken from begin, which bytes of those make the four pairs, and each pair's two weights.
#[derive(Default)]
pub(crate) struct Pairs {
    base: Vec<u32>,
    take: Vec<[u8; 16]>,
    w: Vec<[i16; 8]>,
}

impl Pairs {
    /// The groups of four for outputs made of samples `i0[o]` and the next one, the second weighted `w1[o]` of 2^14,
    /// from rows of `n` samples. None where this CPU would not use them, or a group's samples are too far apart.
    pub fn new(i0: &[u32], w1: &[u16], n: usize) -> Option<Pairs> {
        if !cpu().avx2 {
            return None;
        }
        Pairs::groups(i0, w1, n)
    }

    fn groups(i0: &[u32], w1: &[u16], n: usize) -> Option<Pairs> {
        let mut p = Pairs::default();
        for (i, w) in i0.as_chunks::<4>().0.iter().zip(w1.as_chunks::<4>().0) {
            let first = *i.iter().min()?;
            let base = first.min((n as u32).checked_sub(8)?);
            if i.iter().any(|&i| i - base > 6) || w.iter().any(|&w| w > 1 << 14) {
                return None;
            }
            p.base.push(base);
            p.take.push(std::array::from_fn(|k| ((i[k / 4] - base) * 2) as u8 + (k % 4) as u8));
            p.w.push(std::array::from_fn(|k| if k % 2 == 0 { (1 << 14) - w[k / 2] as i16 } else { w[k / 2] as i16 }));
        }
        Some(p)
    }

    /// Scales `mid` (values of at most 14 bits) across into the start of `out`; gives how many outputs were made (all
    /// but the last seven at most).
    pub fn scale(&self, mid: &[u16], out: &mut [u16]) -> usize {
        #[cfg(target_arch = "x86_64")]
        if cpu().avx2 {
            // SAFETY: compiled for AVX2, which cpu() found just above.
            return unsafe { draw_avx2::scale(self, mid, out) };
        }
        let _ = (mid, out);
        0
    }
}

/// Three rows of 14-bit values through a matrix to pixels: each colour (red, green, blue) is
/// (m0 * y + m1 * u + m2 * v + c) >> 18, 0 to 255, with `c` by the pixel's column and 3. Gives how many pixels were
/// made: a multiple of 16, or none where the CPU or a coefficient past 16 bits does not let it.
pub(crate) fn matrix_row<P: Pixel>(out: &mut [P], [y, u, v]: [&[u16]; 3], m: &[[i32; 3]; 3], c: &[[i32; 3]; 4]) -> usize {
    #[cfg(target_arch = "x86_64")]
    if cpu().avx2 && m.iter().flatten().all(|&k| i16::try_from(k).is_ok()) {
        // SAFETY: compiled for AVX2, which cpu() found just above.
        return unsafe { draw_avx2::matrix_row(out, [y, u, v], m, c) };
    }
    let _ = (out, y, u, v, m, c);
    0
}

#[cfg(target_arch = "x86_64")]
mod draw_avx2 {
    use super::{Pairs, Pixel};
    use std::arch::x86_64::*;

    #[inline]
    #[target_feature(enable = "avx2")]
    fn ld(s: &[u16; 16]) -> __m256i {
        // SAFETY: `s` is an array of 16 values, the 32 bytes read; the load asks no alignment.
        unsafe { _mm256_loadu_si256(s.as_ptr() as *const __m256i) }
    }

    #[inline]
    #[target_feature(enable = "avx2")]
    fn st(d: &mut [u16; 16], v: __m256i) {
        // SAFETY: `d` is an array of 16 values, the 32 bytes written; the store asks no alignment.
        unsafe { _mm256_storeu_si256(d.as_mut_ptr() as *mut __m256i, v) }
    }

    #[target_feature(enable = "avx2")]
    pub(super) fn blend_rows(out: &mut [u16], a: &[u16], b: &[u16], w: u32, depth: u32) {
        let n = out.len();
        let (oc, or) = out.as_chunks_mut::<16>();
        let ((ac, ar), (bc, br)) = (a[..n].as_chunks::<16>(), b[..n].as_chunks::<16>());
        let ws = _mm256_set1_epi32((((1 << 14) - w) | w << 16) as i32);
        let (rnd, sh) = (_mm256_set1_epi32(1 << (depth - 1)), _mm_cvtsi32_si128(depth as i32));
        let (top, most) = (_mm256_set1_epi16(0x7FFF), _mm256_set1_epi16((1 << 14) - 1));
        for ((o, a), b) in oc.iter_mut().zip(ac).zip(bc) {
            let (a, b) = (_mm256_min_epu16(ld(a), top), _mm256_min_epu16(ld(b), top));
            let lo = _mm256_srl_epi32(_mm256_add_epi32(_mm256_madd_epi16(_mm256_unpacklo_epi16(a, b), ws), rnd), sh);
            let hi = _mm256_srl_epi32(_mm256_add_epi32(_mm256_madd_epi16(_mm256_unpackhi_epi16(a, b), ws), rnd), sh);
            st(o, _mm256_min_epu16(_mm256_packus_epi32(lo, hi), most));
        }
        super::blend_rows_plain(or, ar, br, w, depth);
    }

    #[target_feature(enable = "avx2")]
    pub(super) fn scale(p: &Pairs, mid: &[u16], out: &mut [u16]) -> usize {
        let rnd = _mm256_set1_epi32(1 << 13);
        let mut n = 0;
        let groups = p.base.as_chunks::<2>().0.iter().zip(p.take.as_chunks::<2>().0).zip(p.w.as_chunks::<2>().0);
        for (o, ((b, take), w)) in out.as_chunks_mut::<8>().0.iter_mut().zip(groups) {
            let of = |b: u32| -> &[u16; 8] { mid[b as usize..].first_chunk().expect("eight samples of the row") };
            let (s0, s1) = (of(b[0]), of(b[1]));
            // SAFETY: each is an array of 8 values, the 16 bytes read.
            let s = unsafe { _mm256_inserti128_si256::<1>(_mm256_castsi128_si256(_mm_loadu_si128(s0.as_ptr() as *const __m128i)), _mm_loadu_si128(s1.as_ptr() as *const __m128i)) };
            // SAFETY: two arrays of 16 bytes side by side, the 32 bytes read.
            let take = unsafe { _mm256_loadu_si256(take.as_ptr() as *const __m256i) };
            // SAFETY: two arrays of 8 numbers of 16 bits side by side, the 32 bytes read.
            let w = unsafe { _mm256_loadu_si256(w.as_ptr() as *const __m256i) };
            let v = _mm256_srli_epi32::<14>(_mm256_add_epi32(_mm256_madd_epi16(_mm256_shuffle_epi8(s, take), w), rnd));
            let v = _mm_packus_epi32(_mm256_castsi256_si128(v), _mm256_extracti128_si256::<1>(v));
            // SAFETY: `o` is an array of 8 values, the 16 bytes written.
            unsafe { _mm_storeu_si128(o.as_mut_ptr() as *mut __m128i, v) };
            n += 8;
        }
        n
    }

    #[target_feature(enable = "avx2")]
    pub(super) fn matrix_row<P: Pixel>(out: &mut [P], [y, u, v]: [&[u16]; 3], m: &[[i32; 3]; 3], c: &[[i32; 3]; 4]) -> usize {
        const { assert!(std::mem::size_of::<P>() == 4) };
        let zero = _mm256_setzero_si256();
        let pair = |a: i32, b: i32| _mm256_set1_epi32((a as u16 as u32 | (b as u16 as u32) << 16) as i32);
        // the colours by their byte in memory
        let order = if P::RED_FIRST { [0, 1, 2] } else { [2, 1, 0] };
        let ks: [[__m256i; 3]; 3] = order.map(|k| {
            let at = |j: usize| c[j][k];
            [pair(m[k][0], m[k][1]), pair(m[k][2], 0), _mm256_setr_epi32(at(0), at(1), at(2), at(3), at(0), at(1), at(2), at(3))]
        });
        let top = _mm256_set1_epi16(255);
        let mut n = 0;
        for (((o, y), u), v) in out.as_chunks_mut::<16>().0.iter_mut().zip(y.as_chunks::<16>().0).zip(u.as_chunks::<16>().0).zip(v.as_chunks::<16>().0) {
            let (y, u, v) = (ld(y), ld(u), ld(v));
            let (yu0, yu1) = (_mm256_unpacklo_epi16(y, u), _mm256_unpackhi_epi16(y, u));
            let (v0, v1) = (_mm256_unpacklo_epi16(v, zero), _mm256_unpackhi_epi16(v, zero));
            let colour = |k: &[__m256i; 3]| {
                let half = |yu: __m256i, v: __m256i| _mm256_srai_epi32::<18>(_mm256_add_epi32(_mm256_add_epi32(_mm256_madd_epi16(yu, k[0]), _mm256_madd_epi16(v, k[1])), k[2]));
                _mm256_min_epi16(_mm256_max_epi16(_mm256_packs_epi32(half(yu0, v0), half(yu1, v1)), zero), top)
            };
            let b01 = _mm256_or_si256(colour(&ks[0]), _mm256_slli_epi16::<8>(colour(&ks[1])));
            let b23 = _mm256_or_si256(colour(&ks[2]), _mm256_set1_epi16(0xFF00u16 as i16));
            let (p0, p1) = (_mm256_unpacklo_epi16(b01, b23), _mm256_unpackhi_epi16(b01, b23));
            let (a, b) = o.split_at_mut(8);
            // SAFETY: each half is 8 pixels of 4 bytes (checked above), the 32 bytes written, and a Pixel is one of
            // two kinds of which any 4 bytes are a value.
            unsafe {
                _mm256_storeu_si256(a.as_mut_ptr() as *mut __m256i, _mm256_permute2x128_si256::<0x20>(p0, p1));
                _mm256_storeu_si256(b.as_mut_ptr() as *mut __m256i, _mm256_permute2x128_si256::<0x31>(p0, p1));
            }
            n += 16;
        }
        n
    }
}

#[cfg(test)]
mod draw_tests {
    use super::*;

    fn numbers(seed: &mut u64, n: usize, below: u64) -> Vec<u16> {
        (0..n)
            .map(|_| {
                *seed ^= *seed << 13;
                *seed ^= *seed >> 7;
                *seed ^= *seed << 17;
                (*seed % below) as u16
            })
            .collect()
    }

    const LENGTHS: [usize; 10] = [0, 1, 7, 8, 15, 16, 17, 33, 100, 1366];

    #[test]
    fn blend_rows_versions_agree() {
        let mut s = 0x1357_2468_9abc_def1;
        for depth in 1..=14 {
            for n in LENGTHS {
                for below in [1 << depth, 65536] {
                    let (a, b) = (numbers(&mut s, n, below), numbers(&mut s, n + 3, below));
                    for w in [0, 1, 8191, 16383, 16384, numbers(&mut s, 1, 16385)[0] as u32] {
                        let (mut x, mut y) = (vec![0; n], vec![1; n]);
                        blend_rows_plain(&mut x, &a, &b, w, depth);
                        blend_rows(&mut y, &a, &b, w, depth);
                        assert_eq!(x, y, "depth {depth} length {n} weight {w}");
                    }
                }
            }
        }
    }

    #[test]
    fn pairs_scale_as_sample_by_sample() {
        let mut s = 0x9999_1111_2222_3333;
        let mut made = 0;
        for n in [2usize, 8, 9, 40, 961, 1921] {
            for out_n in LENGTHS {
                // steps up to 2 samples an output, as picture.rs gives them
                let step = ((n - 2) as f64 / out_n.max(1) as f64).min(2.0);
                let i0: Vec<u32> = (0..out_n).map(|o| (o as f64 * step) as u32).collect();
                let w1: Vec<u16> = numbers(&mut s, out_n, 16385);
                let mid = numbers(&mut s, n, 16384);
                let Some(p) = Pairs::groups(&i0, &w1, n) else {
                    assert!(n < 8 && out_n >= 4, "{n} samples to {out_n}");
                    continue;
                };
                let mut out = vec![0; out_n];
                let done = p.scale(&mid, &mut out);
                assert!(done == 0 || done == out_n / 8 * 8);
                made += done;
                for o in 0..done {
                    let (a, w) = (i0[o] as usize, w1[o] as u32);
                    let want = ((16384 - w) * mid[a] as u32 + w * mid[a + 1] as u32 + 8192) >> 14;
                    assert_eq!(out[o] as u32, want, "{n} samples to {out_n}, output {o}");
                }
            }
        }
        assert!(made > 0 || !cpu().avx2);
        // samples too far apart are left to the plain loop
        assert!(Pairs::groups(&[0, 3, 6, 9], &[0; 4], 40).is_none());
    }

    fn matrix_agrees<P: Pixel + PartialEq + std::fmt::Debug>() {
        let mut s = 0x4242_4242_1717_1717;
        for round in 0..200 {
            for n in LENGTHS {
                let p: [Vec<u16>; 3] = std::array::from_fn(|_| numbers(&mut s, n, 16384));
                let k = numbers(&mut s, 21, 65536);
                let k = |i: usize| k[i] as i16 as i32;
                let m: [[i32; 3]; 3] = std::array::from_fn(|r| std::array::from_fn(|c| k(r * 3 + c) / if round % 2 == 0 { 3 } else { 1 }));
                let c: [[i32; 3]; 4] = std::array::from_fn(|j| std::array::from_fn(|r| k(9 + j * 3 + r) << 13));
                let mut out = vec![P::rgb(1, 2, 3); n];
                let done = matrix_row(&mut out, [&p[0], &p[1], &p[2]], &m, &c);
                assert!(done == 0 || done == n / 16 * 16);
                for x in 0..done {
                    let ch = |r: usize| ((m[r][0] * p[0][x] as i32 + m[r][1] * p[1][x] as i32 + m[r][2] * p[2][x] as i32 + c[x & 3][r]) >> 18).clamp(0, 255) as u32;
                    assert_eq!(out[x], P::rgb(ch(0), ch(1), ch(2)), "length {n} pixel {x}");
                }
            }
        }
    }

    #[test]
    fn matrix_row_versions_agree() {
        matrix_agrees::<u32>();
        matrix_agrees::<[u8; 4]>();
        // a coefficient past 16 bits is left to the plain loop
        let z = [0; 16];
        assert_eq!(matrix_row(&mut [0u32; 16], [&z, &z, &z], &[[40000, 0, 0]; 3], &[[0; 3]; 4]), 0);
    }
}
