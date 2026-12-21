//! VP8 key frames, read from their specification (RFC 6386), as WebP's lossy pictures carry them:
//! the boolean entropy decoder (7), the frame header (9, 19.2), intra modes (11), DCT tokens with
//! their contexts (13), dequantization (14.1), the inverse WHT and DCT (14.3, 14.4), intra
//! prediction (12) and both loop filters (15). The result is turned into RGB with the BT.601
//! integer formulas and the "fancy" chroma upsampling that libwebp and the browsers use, so a
//! picture comes out as they show it.
//!
//! Frames other than key frames (video) are not read here: WebP has none.

use crate::vp8_tables::{AC_Q, BMODE_PROBS, COEFF_PROBS, COEFF_UPDATE_PROBS, DC_Q};
use crate::Error;

/// The boolean decoder (RFC 6386 section 7), keeping more than one byte at a time: `value`
/// holds the bits not yet used, `bits` how many of them lie below the 8-bit window.
struct Bool<'a> {
    data: &'a [u8],
    at: usize,
    value: u64,
    bits: i32,
    /// the range minus one
    range: u32,
    /// asked past the end of the data
    eof: bool,
}

impl<'a> Bool<'a> {
    fn new(data: &'a [u8]) -> Bool<'a> {
        let mut b = Bool { data, at: 0, value: 0, bits: -8, range: 254, eof: false };
        b.load();
        b
    }

    fn load(&mut self) {
        while self.bits < 0 {
            if let Some(&byte) = self.data.get(self.at) {
                self.at += 1;
                self.value = (self.value << 8) | byte as u64;
                self.bits += 8;
            } else if !self.eof {
                // the stream is read as though zeros followed it, once
                self.value <<= 8;
                self.bits += 8;
                self.eof = true;
            } else {
                self.bits = 0;
            }
        }
        // take up to 7 bytes at a time when there are that many
        while self.bits < 48 {
            let Some(&byte) = self.data.get(self.at) else { break };
            self.at += 1;
            self.value = (self.value << 8) | byte as u64;
            self.bits += 8;
        }
    }

    #[inline]
    fn get(&mut self, prob: u8) -> bool {
        if self.bits < 0 {
            self.load();
        }
        let split = (self.range * prob as u32) >> 8;
        let v = (self.value >> self.bits) as u32;
        let bit = v > split;
        let mut range;
        if bit {
            range = self.range - split;
            self.value -= ((split + 1) as u64) << self.bits;
        } else {
            range = split + 1;
        }
        let shift = 7 ^ (31 - range.leading_zeros());
        range <<= shift;
        self.bits -= shift as i32;
        self.range = range - 1;
        bit
    }

    fn literal(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for _ in 0..n {
            v = (v << 1) | self.get(128) as u32;
        }
        v
    }

    /// A magnitude of `n` bits then its sign (RFC 6386 19.2's signed fields).
    fn signed(&mut self, n: u32) -> i32 {
        let v = self.literal(n) as i32;
        if self.get(128) { -v } else { v }
    }

    /// An optional signed field: a flag, then the value.
    fn maybe(&mut self, n: u32) -> i32 {
        if self.get(128) { self.signed(n) } else { 0 }
    }

    /// A value from a tree (RFC 6386 8.1): leaves are 0 or negative.
    fn tree(&mut self, tree: &[i8], probs: &[u8]) -> u8 {
        let mut i = 0i8;
        loop {
            i = tree[(i + self.get(probs[(i >> 1) as usize]) as i8) as usize];
            if i <= 0 {
                return (-i) as u8;
            }
        }
    }
}

// the intra modes, in RFC 6386's order
const DC_PRED: u8 = 0;
const V_PRED: u8 = 1;
const H_PRED: u8 = 2;
const TM_PRED: u8 = 3;
const B_PRED: u8 = 4;
const B_DC: u8 = 0;
const B_TM: u8 = 1;
const B_VE: u8 = 2;
const B_HE: u8 = 3;
const B_LD: u8 = 4;
const B_RD: u8 = 5;
const B_VR: u8 = 6;
const B_VL: u8 = 7;
const B_HD: u8 = 8;
const B_HU: u8 = 9;

const KF_YMODE_TREE: [i8; 8] = [-(B_PRED as i8), 2, 4, 6, -(DC_PRED as i8), -(V_PRED as i8), -(H_PRED as i8), -(TM_PRED as i8)];
const KF_YMODE_PROBS: [u8; 4] = [145, 156, 163, 128];
const UV_MODE_TREE: [i8; 6] = [-(DC_PRED as i8), 2, -(V_PRED as i8), 4, -(H_PRED as i8), -(TM_PRED as i8)];
const KF_UV_MODE_PROBS: [u8; 3] = [142, 114, 183];
#[rustfmt::skip]
const BMODE_TREE: [i8; 18] = [
    -(B_DC as i8), 2, -(B_TM as i8), 4, -(B_VE as i8), 6, 8, 12, -(B_HE as i8), 10,
    -(B_RD as i8), -(B_VR as i8), -(B_LD as i8), 14, -(B_VL as i8), 16, -(B_HD as i8), -(B_HU as i8),
];
const SEGMENT_TREE: [i8; 6] = [2, 4, -0, -1, -2, -3];
const BANDS: [usize; 17] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7, 0];
const ZIGZAG: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
const CAT3456: [&[u8]; 4] = [&[173, 148, 140], &[176, 155, 140, 135], &[180, 157, 141, 134, 130], &[254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129]];

/// Dequantization factors of one segment: [dc, ac] for Y, Y2 and UV.
#[derive(Clone, Copy, Default)]
struct Quant {
    y: [i32; 2],
    y2: [i32; 2],
    uv: [i32; 2],
}

/// What a macroblock's header says.
#[derive(Clone, Copy, Default)]
struct Mb {
    ymode: u8,
    bmodes: [u8; 16],
    uvmode: u8,
    segment: usize,
    skip: bool,
}

struct Header {
    segmentation: bool,
    update_map: bool,
    absolute: bool,
    seg_quant: [i32; 4],
    seg_lf: [i32; 4],
    seg_probs: [u8; 3],
    simple: bool,
    level: i32,
    sharpness: i32,
    lf_delta: bool,
    ref_delta0: i32,
    mode_delta0: i32,
}

/// Reads the coefficients of one 4x4 block (RFC 6386 13) into `out` (natural order,
/// dequantized), from place `first`; gives the place after the last token read, as libwebp's
/// GetCoeffs does, which the next blocks' contexts and the loop filter both depend on.
fn coeffs(b: &mut Bool, probs: &[[[u8; 11]; 3]; 8], ctx: usize, dq: [i32; 2], first: usize, out: &mut [i16; 16]) -> usize {
    let mut n = first;
    let mut p = &probs[BANDS[n]][ctx];
    while n < 16 {
        if !b.get(p[0]) {
            return n; // end of block
        }
        while !b.get(p[1]) {
            n += 1;
            if n == 16 {
                return 16;
            }
            p = &probs[BANDS[n]][0];
        }
        let v: i32;
        let next_ctx;
        if !b.get(p[2]) {
            v = 1;
            next_ctx = 1;
        } else {
            v = if !b.get(p[3]) {
                if !b.get(p[4]) { 2 } else { 3 + b.get(p[5]) as i32 }
            } else if !b.get(p[6]) {
                if !b.get(p[7]) { 5 + b.get(159) as i32 } else { 7 + 2 * b.get(165) as i32 + b.get(145) as i32 }
            } else {
                let b1 = b.get(p[8]) as usize;
                let b0 = b.get(p[9 + b1]) as usize;
                let cat = 2 * b1 + b0;
                let mut v = 0i32;
                for &pr in CAT3456[cat] {
                    v = 2 * v + b.get(pr) as i32;
                }
                v + 3 + (8 << cat)
            };
            next_ctx = 2;
        }
        let s = if b.get(128) { -v } else { v };
        // libwebp keeps coefficients in 16 bits: a broken stream wraps as it does there
        out[ZIGZAG[n]] = (s * dq[(n > 0) as usize]) as i16;
        n += 1;
        p = &probs[BANDS[n]][next_ctx];
    }
    16
}

/// The inverse Walsh-Hadamard transform of the Y2 block (RFC 6386 14.3): each result is the DC
/// of one luma block.
fn iwht(input: &[i16; 16]) -> [i16; 16] {
    let mut t = [0i32; 16];
    for i in 0..4 {
        let a1 = input[i] as i32 + input[12 + i] as i32;
        let b1 = input[4 + i] as i32 + input[8 + i] as i32;
        let c1 = input[4 + i] as i32 - input[8 + i] as i32;
        let d1 = input[i] as i32 - input[12 + i] as i32;
        t[i] = a1 + b1;
        t[4 + i] = c1 + d1;
        t[8 + i] = a1 - b1;
        t[12 + i] = d1 - c1;
    }
    let mut out = [0i16; 16];
    for r in 0..4 {
        let a1 = t[r * 4] + t[r * 4 + 3];
        let b1 = t[r * 4 + 1] + t[r * 4 + 2];
        let c1 = t[r * 4 + 1] - t[r * 4 + 2];
        let d1 = t[r * 4] - t[r * 4 + 3];
        out[r * 4] = ((a1 + b1 + 3) >> 3) as i16;
        out[r * 4 + 1] = ((c1 + d1 + 3) >> 3) as i16;
        out[r * 4 + 2] = ((a1 - b1 + 3) >> 3) as i16;
        out[r * 4 + 3] = ((d1 - c1 + 3) >> 3) as i16;
    }
    out
}

const C1: i64 = 20091; // cos(pi/8) * sqrt(2) - 1, in 16 bits
const C2: i64 = 35468; // sin(pi/8) * sqrt(2), in 16 bits

/// The inverse DCT (RFC 6386 14.4) of `c`, added to the prediction at `dst` (stride `s`). Worked in 64
/// bits: a broken file's coefficients would overflow 32 (found by phai-image's odd-input test); a
/// real one's give the same as the specification's 32-bit arithmetic.
fn idct_add(c: &[i16; 16], dst: &mut [u8], at: usize, s: usize) {
    let mut t = [0i64; 16];
    for i in 0..4 {
        let (i0, i4, i8, i12) = (c[i] as i64, c[4 + i] as i64, c[8 + i] as i64, c[12 + i] as i64);
        let a1 = i0 + i8;
        let b1 = i0 - i8;
        let c1 = ((i4 * C2) >> 16) - (i12 + ((i12 * C1) >> 16));
        let d1 = (i4 + ((i4 * C1) >> 16)) + ((i12 * C2) >> 16);
        t[i] = a1 + d1;
        t[12 + i] = a1 - d1;
        t[4 + i] = b1 + c1;
        t[8 + i] = b1 - c1;
    }
    for r in 0..4 {
        let (i0, i1, i2, i3) = (t[r * 4], t[r * 4 + 1], t[r * 4 + 2], t[r * 4 + 3]);
        let a1 = i0 + i2;
        let b1 = i0 - i2;
        let c1 = ((i1 * C2) >> 16) - (i3 + ((i3 * C1) >> 16));
        let d1 = (i1 + ((i1 * C1) >> 16)) + ((i3 * C2) >> 16);
        let row = at + r * s;
        for (k, v) in [a1 + d1, b1 + c1, b1 - c1, a1 - d1].into_iter().enumerate() {
            dst[row + k] = (dst[row + k] as i64 + ((v + 4) >> 3)).clamp(0, 255) as u8;
        }
    }
}

#[inline]
fn avg2(a: u8, b: u8) -> u8 {
    ((a as u32 + b as u32 + 1) >> 1) as u8
}

#[inline]
fn avg3(a: u8, b: u8, c: u8) -> u8 {
    ((a as u32 + 2 * b as u32 + c as u32 + 2) >> 2) as u8
}

/// The work area of one macroblock, as the specification's predictors see it: row 0 is the row
/// above (the corner, 16 pixels and 4 to the above right), column 0 the column to the left.
const BPS: usize = 32;

/// A 4x4 sub-block's prediction (RFC 6386 12.3) at row `r`, column `c` (pixels) of `ws`.
fn predict4(ws: &mut [u8], r: usize, c: usize, mode: u8) {
    let at = (r + 1) * BPS + c + 1;
    let top = at - BPS;
    let a: [u8; 8] = std::array::from_fn(|i| ws[top + i]);
    let p = ws[top - 1];
    let l: [u8; 4] = std::array::from_fn(|i| ws[at - 1 + i * BPS]);
    // the edge from the bottom left, up the left, the corner, along the top
    let e = [l[3], l[2], l[1], l[0], p, a[0], a[1], a[2], a[3]];
    let mut b = [[0u8; 4]; 4];
    match mode {
        B_DC => {
            let s: u32 = a[..4].iter().chain(&l).map(|&v| v as u32).sum();
            b = [[((s + 4) >> 3) as u8; 4]; 4];
        }
        B_TM => {
            for (rr, row) in b.iter_mut().enumerate() {
                for (cc, v) in row.iter_mut().enumerate() {
                    *v = (l[rr] as i32 + a[cc] as i32 - p as i32).clamp(0, 255) as u8;
                }
            }
        }
        B_VE => {
            let v = [avg3(p, a[0], a[1]), avg3(a[0], a[1], a[2]), avg3(a[1], a[2], a[3]), avg3(a[2], a[3], a[4])];
            b = [v; 4];
        }
        B_HE => {
            b = [[avg3(p, l[0], l[1]); 4], [avg3(l[0], l[1], l[2]); 4], [avg3(l[1], l[2], l[3]); 4], [avg3(l[2], l[3], l[3]); 4]];
        }
        B_LD => {
            for (rr, row) in b.iter_mut().enumerate() {
                for (cc, v) in row.iter_mut().enumerate() {
                    let i = rr + cc;
                    *v = if i == 6 { avg3(a[6], a[7], a[7]) } else { avg3(a[i], a[i + 1], a[i + 2]) };
                }
            }
        }
        B_RD => {
            for (rr, row) in b.iter_mut().enumerate() {
                for (cc, v) in row.iter_mut().enumerate() {
                    let i = 4 + cc - rr;
                    *v = avg3(e[i - 1], e[i], e[i + 1]);
                }
            }
        }
        B_VR => {
            b[3][0] = avg3(e[1], e[2], e[3]);
            b[2][0] = avg3(e[2], e[3], e[4]);
            (b[3][1], b[1][0]) = (avg3(e[3], e[4], e[5]), avg3(e[3], e[4], e[5]));
            (b[2][1], b[0][0]) = (avg2(e[4], e[5]), avg2(e[4], e[5]));
            (b[3][2], b[1][1]) = (avg3(e[4], e[5], e[6]), avg3(e[4], e[5], e[6]));
            (b[2][2], b[0][1]) = (avg2(e[5], e[6]), avg2(e[5], e[6]));
            (b[3][3], b[1][2]) = (avg3(e[5], e[6], e[7]), avg3(e[5], e[6], e[7]));
            (b[2][3], b[0][2]) = (avg2(e[6], e[7]), avg2(e[6], e[7]));
            b[1][3] = avg3(e[6], e[7], e[8]);
            b[0][3] = avg2(e[7], e[8]);
        }
        B_VL => {
            b[0][0] = avg2(a[0], a[1]);
            b[1][0] = avg3(a[0], a[1], a[2]);
            (b[2][0], b[0][1]) = (avg2(a[1], a[2]), avg2(a[1], a[2]));
            (b[1][1], b[3][0]) = (avg3(a[1], a[2], a[3]), avg3(a[1], a[2], a[3]));
            (b[2][1], b[0][2]) = (avg2(a[2], a[3]), avg2(a[2], a[3]));
            (b[3][1], b[1][2]) = (avg3(a[2], a[3], a[4]), avg3(a[2], a[3], a[4]));
            (b[2][2], b[0][3]) = (avg2(a[3], a[4]), avg2(a[3], a[4]));
            (b[3][2], b[1][3]) = (avg3(a[3], a[4], a[5]), avg3(a[3], a[4], a[5]));
            b[2][3] = avg3(a[4], a[5], a[6]);
            b[3][3] = avg3(a[5], a[6], a[7]);
        }
        B_HD => {
            b[3][0] = avg2(e[0], e[1]);
            b[3][1] = avg3(e[0], e[1], e[2]);
            (b[2][0], b[3][2]) = (avg2(e[1], e[2]), avg2(e[1], e[2]));
            (b[2][1], b[3][3]) = (avg3(e[1], e[2], e[3]), avg3(e[1], e[2], e[3]));
            (b[2][2], b[1][0]) = (avg2(e[2], e[3]), avg2(e[2], e[3]));
            (b[2][3], b[1][1]) = (avg3(e[2], e[3], e[4]), avg3(e[2], e[3], e[4]));
            (b[1][2], b[0][0]) = (avg2(e[3], e[4]), avg2(e[3], e[4]));
            (b[1][3], b[0][1]) = (avg3(e[3], e[4], e[5]), avg3(e[3], e[4], e[5]));
            b[0][2] = avg3(e[4], e[5], e[6]);
            b[0][3] = avg3(e[5], e[6], e[7]);
        }
        _ => {
            // B_HU
            b[0][0] = avg2(l[0], l[1]);
            b[0][1] = avg3(l[0], l[1], l[2]);
            (b[0][2], b[1][0]) = (avg2(l[1], l[2]), avg2(l[1], l[2]));
            (b[0][3], b[1][1]) = (avg3(l[1], l[2], l[3]), avg3(l[1], l[2], l[3]));
            (b[1][2], b[2][0]) = (avg2(l[2], l[3]), avg2(l[2], l[3]));
            (b[1][3], b[2][1]) = (avg3(l[2], l[3], l[3]), avg3(l[2], l[3], l[3]));
            b[2][2] = l[3];
            b[2][3] = l[3];
            b[3] = [l[3]; 4];
        }
    }
    for (rr, row) in b.iter().enumerate() {
        ws[at + rr * BPS..at + rr * BPS + 4].copy_from_slice(row);
    }
}

/// A whole-block prediction (16x16 luma or 8x8 chroma, RFC 6386 12.2) of size `n` in `ws`.
fn predict_block(ws: &mut [u8], n: usize, mode: u8, has_top: bool, has_left: bool) {
    let top: [u8; 16] = std::array::from_fn(|c| if c < n { ws[1 + c] } else { 0 });
    let left: [u8; 16] = std::array::from_fn(|r| if r < n { ws[(r + 1) * BPS] } else { 0 });
    let (top, left) = (&top[..n], &left[..n]);
    let p = ws[0] as i32;
    let shift = n.trailing_zeros();
    let st: u32 = top.iter().map(|&v| v as u32).sum();
    let sl: u32 = left.iter().map(|&v| v as u32).sum();
    let dc = match (has_top, has_left) {
        (true, true) => ((st + sl + n as u32) >> (shift + 1)) as u8,
        (true, false) => ((st + (n as u32 >> 1)) >> shift) as u8,
        (false, true) => ((sl + (n as u32 >> 1)) >> shift) as u8,
        _ => 128,
    };
    for r in 0..n {
        for c in 0..n {
            let v = match mode {
                V_PRED => top[c],
                H_PRED => left[r],
                TM_PRED => (left[r] as i32 + top[c] as i32 - p).clamp(0, 255) as u8,
                _ => dc,
            };
            ws[(r + 1) * BPS + c + 1] = v;
        }
    }
}

/// The loop filter's strength for one macroblock kind (RFC 6386 15.1, 9.6).
#[derive(Clone, Copy, Default)]
struct Strength {
    limit: i32,
    ilevel: i32,
    hev: i32,
}

#[inline]
fn c8(v: i32) -> i32 {
    v.clamp(-128, 127)
}

#[inline]
fn u8c(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// The filters on one edge, at pixel `at` across step `st` (1 for a vertical edge, the stride for
/// a horizontal one), for `n` pixels along it (step `along`).
#[allow(clippy::too_many_arguments)]
fn filter_edge(px: &mut [u8], mut at: usize, st: usize, along: usize, n: usize, s: Strength, mb_edge: bool, simple: bool) {
    let thresh = if mb_edge { s.limit + 4 } else { s.limit };
    let t2 = 2 * thresh + 1;
    for _ in 0..n {
        let g = |k: isize| px[(at as isize + k * st as isize) as usize] as i32;
        let (p1, p0, q0, q1) = (g(-2), g(-1), g(0), g(1));
        if 4 * (p0 - q0).abs() + (p1 - q1).abs() > t2 {
            at += along;
            continue;
        }
        if simple {
            let a = 3 * (q0 - p0) + c8(p1 - q1);
            let (a1, a2) = (((a + 4) >> 3).clamp(-16, 15), ((a + 3) >> 3).clamp(-16, 15));
            px[at - st] = u8c(p0 + a2);
            px[at] = u8c(q0 - a1);
            at += along;
            continue;
        }
        let (p3, p2, q2, q3) = (g(-4), g(-3), g(2), g(3));
        let it = s.ilevel;
        if (p3 - p2).abs() > it || (p2 - p1).abs() > it || (p1 - p0).abs() > it || (q3 - q2).abs() > it || (q2 - q1).abs() > it || (q1 - q0).abs() > it {
            at += along;
            continue;
        }
        let hev = (p1 - p0).abs() > s.hev || (q1 - q0).abs() > s.hev;
        if hev {
            let a = 3 * (q0 - p0) + c8(p1 - q1);
            let (a1, a2) = (((a + 4) >> 3).clamp(-16, 15), ((a + 3) >> 3).clamp(-16, 15));
            px[at - st] = u8c(p0 + a2);
            px[at] = u8c(q0 - a1);
        } else if mb_edge {
            let a = c8(3 * (q0 - p0) + c8(p1 - q1));
            let (a1, a2, a3) = ((27 * a + 63) >> 7, (18 * a + 63) >> 7, (9 * a + 63) >> 7);
            px[at - 3 * st] = u8c(p2 + a3);
            px[at - 2 * st] = u8c(p1 + a2);
            px[at - st] = u8c(p0 + a1);
            px[at] = u8c(q0 - a1);
            px[at + st] = u8c(q1 - a2);
            px[at + 2 * st] = u8c(q2 - a3);
        } else {
            let a = 3 * (q0 - p0);
            let (a1, a2) = (((a + 4) >> 3).clamp(-16, 15), ((a + 3) >> 3).clamp(-16, 15));
            let a3 = (a1 + 1) >> 1;
            px[at - 2 * st] = u8c(p1 + a3);
            px[at - st] = u8c(p0 + a2);
            px[at] = u8c(q0 - a1);
            px[at + st] = u8c(q1 - a3);
        }
        at += along;
    }
}

/// A decoded key frame: its planes, padded to whole macroblocks.
pub(crate) struct Planes {
    pub w: usize,
    pub h: usize,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    pub ys: usize,
    pub uvs: usize,
}

/// The size a VP8 key frame says it is (RFC 6386 9.1, 19.1).
pub(crate) fn header(data: &[u8]) -> Result<(usize, usize), Error> {
    if data.len() < 10 {
        return Err(Error::Short);
    }
    if data[0] & 1 != 0 {
        return Err(Error::Bad("VP8 frame that is not a key frame"));
    }
    if data[3..6] != [0x9D, 0x01, 0x2A] {
        return Err(Error::Bad("VP8 start code"));
    }
    let w = (u16::from_le_bytes([data[6], data[7]]) & 0x3FFF) as usize;
    let h = (u16::from_le_bytes([data[8], data[9]]) & 0x3FFF) as usize;
    if w == 0 || h == 0 {
        return Err(Error::Bad("VP8 of no size"));
    }
    Ok((w, h))
}

/// Decodes a VP8 key frame to its Y, U and V planes.
pub(crate) fn decode_planes(data: &[u8], most_pixels: usize) -> Result<Planes, Error> {
    let (w, h) = header(data)?;
    if w * h > most_pixels.min(crate::MOST_PIXELS) {
        return Err(Error::Bad("WebP larger than allowed"));
    }
    let tag = u32::from_le_bytes([data[0], data[1], data[2], 0]);
    if (tag >> 4) & 1 == 0 {
        return Err(Error::Bad("VP8 frame not to be shown"));
    }
    if (tag >> 1) & 7 > 3 {
        return Err(Error::Bad("VP8 version"));
    }
    let first_size = (tag >> 5) as usize;
    let rest = &data[10..];
    if first_size > rest.len() {
        return Err(Error::Short);
    }
    let mut b = Bool::new(&rest[..first_size]);
    let parts_data = &rest[first_size..];

    // the frame header (RFC 6386 19.2)
    let _colour_space = b.get(128);
    let _clamping = b.get(128);
    let mut hd = Header { segmentation: false, update_map: false, absolute: false, seg_quant: [0; 4], seg_lf: [0; 4], seg_probs: [255; 3], simple: false, level: 0, sharpness: 0, lf_delta: false, ref_delta0: 0, mode_delta0: 0 };
    hd.segmentation = b.get(128);
    if hd.segmentation {
        hd.update_map = b.get(128);
        let update_data = b.get(128);
        if update_data {
            hd.absolute = b.get(128);
            for q in hd.seg_quant.iter_mut() {
                *q = b.maybe(7);
            }
            for l in hd.seg_lf.iter_mut() {
                *l = b.maybe(6);
            }
        }
        if hd.update_map {
            for p in hd.seg_probs.iter_mut() {
                *p = if b.get(128) { b.literal(8) as u8 } else { 255 };
            }
        }
    }
    hd.simple = b.get(128);
    hd.level = b.literal(6) as i32;
    hd.sharpness = b.literal(3) as i32;
    hd.lf_delta = b.get(128);
    if hd.lf_delta && b.get(128) {
        // the reference frame deltas, then the mode deltas: a key frame uses the first of each
        let mut deltas = [0i32; 8];
        for d in deltas.iter_mut() {
            if b.get(128) {
                *d = b.signed(6);
            }
        }
        hd.ref_delta0 = deltas[0];
        hd.mode_delta0 = deltas[4];
    }
    let nparts = 1usize << b.literal(2);
    let base_q = b.literal(7) as i32;
    let (dy1, dy2, dy2a, duv, duva) = (b.maybe(4), b.maybe(4), b.maybe(4), b.maybe(4), b.maybe(4));
    let _refresh_probs = b.get(128);
    let mut probs = COEFF_PROBS;
    for (i, t) in probs.iter_mut().enumerate() {
        for (j, band) in t.iter_mut().enumerate() {
            for (k, ctx) in band.iter_mut().enumerate() {
                for (l, p) in ctx.iter_mut().enumerate() {
                    if b.get(COEFF_UPDATE_PROBS[i][j][k][l]) {
                        *p = b.literal(8) as u8;
                    }
                }
            }
        }
    }
    let skip_prob = if b.get(128) { Some(b.literal(8) as u8) } else { None };

    // the token partitions (RFC 6386 9.5): their sizes, then the data
    let sizes_len = 3 * (nparts - 1);
    if parts_data.len() < sizes_len {
        return Err(Error::Short);
    }
    let mut parts = Vec::with_capacity(nparts);
    let mut at = sizes_len;
    for p in 0..nparts {
        let left = parts_data.len() - at;
        let size = if p + 1 < nparts {
            let s = &parts_data[3 * p..3 * p + 3];
            (u32::from_le_bytes([s[0], s[1], s[2], 0]) as usize).min(left)
        } else {
            left
        };
        parts.push(Bool::new(&parts_data[at..at + size]));
        at += size;
    }

    // each segment's dequantization factors (RFC 6386 9.6, 14.1)
    let mut quant = [Quant::default(); 4];
    for (s, q) in quant.iter_mut().enumerate() {
        let base = if hd.segmentation { if hd.absolute { hd.seg_quant[s] } else { base_q + hd.seg_quant[s] } } else { base_q };
        let qi = |d: i32| (base + d).clamp(0, 127) as usize;
        q.y = [DC_Q[qi(dy1)], AC_Q[qi(0)]];
        q.y2 = [DC_Q[qi(dy2)] * 2, (AC_Q[qi(dy2a)] * 155 / 100).max(8)];
        q.uv = [DC_Q[qi(duv)].min(132), AC_Q[qi(duva)]];
    }
    // each segment's loop filter strength, for sub-block modes and not
    let mut strength = [[Strength::default(); 2]; 4];
    for (s, st) in strength.iter_mut().enumerate() {
        let base = if hd.segmentation { if hd.absolute { hd.seg_lf[s] } else { hd.level + hd.seg_lf[s] } } else { hd.level };
        for (i4, out) in st.iter_mut().enumerate() {
            let mut level = base;
            if hd.lf_delta {
                level += hd.ref_delta0;
                if i4 == 1 {
                    level += hd.mode_delta0;
                }
            }
            let level = level.clamp(0, 63);
            if level > 0 {
                let mut il = level;
                if hd.sharpness > 0 {
                    il >>= if hd.sharpness > 4 { 2 } else { 1 };
                    il = il.min(9 - hd.sharpness);
                }
                il = il.max(1);
                *out = Strength { limit: 2 * level + il, ilevel: il, hev: if level >= 40 { 2 } else if level >= 15 { 1 } else { 0 } };
            }
        }
    }

    let (mbw, mbh) = (w.div_ceil(16), h.div_ceil(16));
    let (ys, uvs) = (mbw * 16, mbw * 8);
    let mut yp = vec![0u8; ys * mbh * 16];
    let mut up = vec![0u8; uvs * mbh * 8];
    let mut vp = vec![0u8; uvs * mbh * 8];
    // what the loop filter needs of each macroblock: its strength and whether inner edges count
    let mut filt: Vec<(Strength, bool)> = vec![(Strength::default(), false); mbw * mbh];
    // the contexts: sub-block modes above (4 per macroblock) and non-zero flags above
    let mut above_b = vec![B_DC; mbw * 4];
    let mut above_nz = vec![[0u8; 9]; mbw]; // 4 Y, 2 U, 2 V, 1 Y2
    let mut ws = [0u8; BPS * 17];
    let mut wu = [0u8; BPS * 9];
    let mut wv = [0u8; BPS * 9];
    for my in 0..mbh {
        let mut left_b = [B_DC; 4];
        let mut left_nz = [0u8; 9];
        let tb = &mut parts[my % nparts];
        for mx in 0..mbw {
            // the macroblock header (RFC 6386 19.3)
            let mut mb = Mb::default();
            if hd.update_map {
                mb.segment = b.tree(&SEGMENT_TREE, &hd.seg_probs) as usize;
            }
            mb.skip = skip_prob.is_some_and(|p| b.get(p));
            mb.ymode = b.tree(&KF_YMODE_TREE, &KF_YMODE_PROBS);
            if mb.ymode == B_PRED {
                for i in 0..16 {
                    let (r, c) = (i / 4, i % 4);
                    let a = if r == 0 { above_b[mx * 4 + c] } else { mb.bmodes[i - 4] };
                    let l = if c == 0 { left_b[r] } else { mb.bmodes[i - 1] };
                    mb.bmodes[i] = b.tree(&BMODE_TREE, &BMODE_PROBS[a as usize][l as usize]);
                }
            } else {
                let m = match mb.ymode {
                    V_PRED => B_VE,
                    H_PRED => B_HE,
                    TM_PRED => B_TM,
                    _ => B_DC,
                };
                mb.bmodes = [m; 16];
            }
            for k in 0..4 {
                above_b[mx * 4 + k] = mb.bmodes[12 + k];
                left_b[k] = mb.bmodes[k * 4 + 3];
            }
            mb.uvmode = b.tree(&UV_MODE_TREE, &KF_UV_MODE_PROBS);

            // the coefficients (RFC 6386 13)
            let q = quant[mb.segment];
            let mut blocks = [[0i16; 16]; 24];
            let mut nonzero = 0u32; // a bit per block with something in it, as libwebp counts
            let an = &mut above_nz[mx];
            let i4 = mb.ymode == B_PRED;
            if !mb.skip {
                let mut first = 0;
                let mut yt = 3;
                if !i4 {
                    let mut y2 = [0i16; 16];
                    let ctx = (an[8] + left_nz[8]) as usize;
                    let n = coeffs(tb, &probs[1], ctx, q.y2, 0, &mut y2);
                    an[8] = (n > 0) as u8;
                    left_nz[8] = an[8];
                    let dc = iwht(&y2);
                    for (i, blk) in blocks.iter_mut().take(16).enumerate() {
                        blk[0] = dc[i];
                    }
                    first = 1;
                    yt = 0;
                }
                for (i, blk) in blocks.iter_mut().take(16).enumerate() {
                    let (r, c) = (i / 4, i % 4);
                    let ctx = (an[c] + left_nz[r]) as usize;
                    let n = coeffs(tb, &probs[yt], ctx, q.y, first, blk);
                    let nz = (n > first) as u8;
                    an[c] = nz;
                    left_nz[r] = nz;
                    if n > 1 || blk[0] != 0 {
                        nonzero |= 1 << i;
                    }
                }
                for (plane, base) in [(0usize, 16usize), (1, 20)] {
                    for i in 0..4 {
                        let (r, c) = (i / 2, i % 2);
                        let ctx = (an[4 + plane * 2 + c] + left_nz[4 + plane * 2 + r]) as usize;
                        let n = coeffs(tb, &probs[2], ctx, q.uv, 0, &mut blocks[base + i]);
                        let nz = (n > 0) as u8;
                        an[4 + plane * 2 + c] = nz;
                        left_nz[4 + plane * 2 + r] = nz;
                        if n > 1 || blocks[base + i][0] != 0 {
                            nonzero |= 1 << (base + i);
                        }
                    }
                }
            } else {
                for k in 0..8 {
                    an[k] = 0;
                    left_nz[k] = 0;
                }
                if !i4 {
                    an[8] = 0;
                    left_nz[8] = 0;
                }
            }
            if tb.eof {
                return Err(Error::Short);
            }
            let st = strength[mb.segment][i4 as usize];
            filt[my * mbw + mx] = (st, i4 || nonzero != 0);

            // the prediction, with the frame's edges as the specification sets them (127 above,
            // 129 to the left), and the residue added
            let corner = if my == 0 { 127 } else if mx == 0 { 129 } else { yp[(my * 16 - 1) * ys + mx * 16 - 1] };
            ws[0] = corner;
            for c in 0..20 {
                ws[1 + c] = if my == 0 {
                    127
                } else if c < 16 || mx + 1 < mbw {
                    yp[(my * 16 - 1) * ys + mx * 16 + c]
                } else {
                    yp[(my * 16 - 1) * ys + mx * 16 + 15]
                };
            }
            for r in 0..16 {
                ws[(r + 1) * BPS] = if mx == 0 { 129 } else { yp[(my * 16 + r) * ys + mx * 16 - 1] };
            }
            // the sub-blocks on the right take the macroblock's above-right pixels in every row
            for r in [4usize, 8, 12] {
                for k in 0..4 {
                    ws[r * BPS + 17 + k] = ws[17 + k];
                }
            }
            if i4 {
                for i in 0..16 {
                    let (r, c) = (i / 4 * 4, i % 4 * 4);
                    predict4(&mut ws, r, c, mb.bmodes[i]);
                    idct_add(&blocks[i], &mut ws, (r + 1) * BPS + c + 1, BPS);
                }
            } else {
                predict_block(&mut ws, 16, mb.ymode, my > 0, mx > 0);
                for (i, blk) in blocks.iter().take(16).enumerate() {
                    let (r, c) = (i / 4 * 4, i % 4 * 4);
                    idct_add(blk, &mut ws, (r + 1) * BPS + c + 1, BPS);
                }
            }
            for r in 0..16 {
                let at = (my * 16 + r) * ys + mx * 16;
                yp[at..at + 16].copy_from_slice(&ws[(r + 1) * BPS + 1..(r + 1) * BPS + 17]);
            }
            for (wsc, plane, base) in [(&mut wu, &mut up, 16usize), (&mut wv, &mut vp, 20)] {
                wsc[0] = if my == 0 { 127 } else if mx == 0 { 129 } else { plane[(my * 8 - 1) * uvs + mx * 8 - 1] };
                for c in 0..8 {
                    wsc[1 + c] = if my == 0 { 127 } else { plane[(my * 8 - 1) * uvs + mx * 8 + c] };
                }
                for r in 0..8 {
                    wsc[(r + 1) * BPS] = if mx == 0 { 129 } else { plane[(my * 8 + r) * uvs + mx * 8 - 1] };
                }
                predict_block(wsc, 8, mb.uvmode, my > 0, mx > 0);
                for i in 0..4 {
                    let (r, c) = (i / 2 * 4, i % 2 * 4);
                    idct_add(&blocks[base + i], wsc, (r + 1) * BPS + c + 1, BPS);
                }
                for r in 0..8 {
                    let at = (my * 8 + r) * uvs + mx * 8;
                    plane[at..at + 8].copy_from_slice(&wsc[(r + 1) * BPS + 1..(r + 1) * BPS + 9]);
                }
            }
        }
    }
    if b.eof {
        return Err(Error::Short);
    }

    // the loop filter over the whole frame, macroblock by macroblock (RFC 6386 15)
    if hd.level > 0 {
        for my in 0..mbh {
            for mx in 0..mbw {
                let (s, inner) = filt[my * mbw + mx];
                if s.limit == 0 {
                    continue;
                }
                let y0 = my * 16 * ys + mx * 16;
                let c0 = my * 8 * uvs + mx * 8;
                if mx > 0 {
                    filter_edge(&mut yp, y0, 1, ys, 16, s, true, hd.simple);
                    if !hd.simple {
                        filter_edge(&mut up, c0, 1, uvs, 8, s, true, false);
                        filter_edge(&mut vp, c0, 1, uvs, 8, s, true, false);
                    }
                }
                if inner {
                    for k in [4, 8, 12] {
                        filter_edge(&mut yp, y0 + k, 1, ys, 16, s, false, hd.simple);
                    }
                    if !hd.simple {
                        filter_edge(&mut up, c0 + 4, 1, uvs, 8, s, false, false);
                        filter_edge(&mut vp, c0 + 4, 1, uvs, 8, s, false, false);
                    }
                }
                if my > 0 {
                    filter_edge(&mut yp, y0, ys, 1, 16, s, true, hd.simple);
                    if !hd.simple {
                        filter_edge(&mut up, c0, uvs, 1, 8, s, true, false);
                        filter_edge(&mut vp, c0, uvs, 1, 8, s, true, false);
                    }
                }
                if inner {
                    for k in [4, 8, 12] {
                        filter_edge(&mut yp, y0 + k * ys, ys, 1, 16, s, false, hd.simple);
                    }
                    if !hd.simple {
                        filter_edge(&mut up, c0 + 4 * uvs, uvs, 1, 8, s, false, false);
                        filter_edge(&mut vp, c0 + 4 * uvs, uvs, 1, 8, s, false, false);
                    }
                }
            }
        }
    }
    Ok(Planes { w, h, y: yp, u: up, v: vp, ys, uvs })
}

// BT.601 in integers, as libwebp has it (14-bit coefficients, results in 6 extra bits)
#[inline]
fn mult_hi(v: i32, c: i32) -> i32 {
    (v * c) >> 8
}

#[inline]
fn clip8(v: i32) -> u8 {
    if v & !16383 == 0 { (v >> 6) as u8 } else if v < 0 { 0 } else { 255 }
}

#[inline]
fn rgb(y: u8, u: u8, v: u8, out: &mut [u8]) {
    let (y, u, v) = (y as i32, u as i32, v as i32);
    let yy = mult_hi(y, 19077);
    out[0] = clip8(yy + mult_hi(v, 26149) - 14234);
    out[1] = clip8(yy - mult_hi(u, 6419) - mult_hi(v, 13320) + 8708);
    out[2] = clip8(yy + mult_hi(u, 33050) - 17685);
}

/// One row of RGB(A) from luma row `yrow` and the two chroma rows nearest it (`top` the one
/// above or the same, `cur` below), upsampled as libwebp's "fancy" upsampler does: each chroma
/// value weighs 9, 3, 3, 1 by distance. `bottom` is whether this luma row lies below the middle
/// of `top` and `cur`.
#[allow(clippy::too_many_arguments)]
fn fancy_row(y: &[u8], tu: &[u8], tv: &[u8], cu: &[u8], cv: &[u8], bottom: bool, out: &mut [u8], w: usize) {
    // in each pair, the chroma nearer this row (n) and the farther one (f)
    let (nu, nv, fu, fv) = if bottom { (cu, cv, tu, tv) } else { (tu, tv, cu, cv) };
    let first = |n: u32, f: u32| (3 * n + f + 2) >> 2;
    let (mut ln, mut lf) = ((nu[0] as u32, nv[0] as u32), (fu[0] as u32, fv[0] as u32));
    rgb(y[0], first(ln.0, lf.0) as u8, first(ln.1, lf.1) as u8, &mut out[0..]);
    let pairs = (w - 1) >> 1;
    for x in 1..=pairs {
        let (n, f) = ((nu[x] as u32, nv[x] as u32), (fu[x] as u32, fv[x] as u32));
        let mut uv = [[0u32; 2]; 2];
        for k in 0..2 {
            let (tl, t, l, c) = if bottom {
                ([lf.0, lf.1][k], [f.0, f.1][k], [ln.0, ln.1][k], [n.0, n.1][k])
            } else {
                ([ln.0, ln.1][k], [n.0, n.1][k], [lf.0, lf.1][k], [f.0, f.1][k])
            };
            let avg = tl + t + l + c + 8;
            let d12 = (avg + 2 * (t + l)) >> 3;
            let d03 = (avg + 2 * (tl + c)) >> 3;
            uv[k] = if bottom { [(d03 + l) >> 1, (d12 + c) >> 1] } else { [(d12 + tl) >> 1, (d03 + t) >> 1] };
        }
        rgb(y[2 * x - 1], uv[0][0] as u8, uv[1][0] as u8, &mut out[(2 * x - 1) * 4..]);
        rgb(y[2 * x], uv[0][1] as u8, uv[1][1] as u8, &mut out[2 * x * 4..]);
        (ln, lf) = (n, f);
    }
    if w & 1 == 0 {
        rgb(y[w - 1], first(ln.0, lf.0) as u8, first(ln.1, lf.1) as u8, &mut out[(w - 1) * 4..]);
    }
}

/// The planes as RGBA (alpha 255).
pub(crate) fn to_rgba(p: &Planes) -> Vec<u8> {
    let (w, h) = (p.w, p.h);
    let uvh = h.div_ceil(2);
    let mut out = vec![255u8; w * h * 4];
    for y in 0..h {
        let (t, c, bottom) = if y == 0 {
            (0, 0, false)
        } else {
            let k = y.div_ceil(2);
            if k >= uvh { (uvh - 1, uvh - 1, false) } else { (k - 1, k, y % 2 == 0) }
        };
        let yr = &p.y[y * p.ys..y * p.ys + w];
        fancy_row(yr, &p.u[t * p.uvs..], &p.v[t * p.uvs..], &p.u[c * p.uvs..], &p.v[c * p.uvs..], bottom, &mut out[y * w * 4..(y + 1) * w * 4], w);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The boolean decoder reads back what RFC 6386 section 7.3's encoder wrote.
    #[test]
    fn bool_decoder_reads_what_the_encoder_wrote() {
        // the specification's encoder (section 7.3), here to make a stream
        struct Enc {
            out: Vec<u8>,
            range: u32,
            bottom: u32,
            bit_count: i32,
        }
        impl Enc {
            fn add_one(&mut self) {
                let mut i = self.out.len();
                while i > 0 {
                    i -= 1;
                    if self.out[i] == 255 {
                        self.out[i] = 0;
                    } else {
                        self.out[i] += 1;
                        break;
                    }
                }
            }
            fn put(&mut self, prob: u8, bit: bool) {
                let split = 1 + (((self.range - 1) * prob as u32) >> 8);
                if bit {
                    self.bottom = self.bottom.wrapping_add(split);
                    self.range -= split;
                } else {
                    self.range = split;
                }
                while self.range < 128 {
                    self.range <<= 1;
                    if self.bottom & (1 << 31) != 0 {
                        self.add_one();
                    }
                    self.bottom <<= 1;
                    self.bit_count -= 1;
                    if self.bit_count == 0 {
                        self.out.push((self.bottom >> 24) as u8);
                        self.bottom &= (1 << 24) - 1;
                        self.bit_count = 8;
                    }
                }
            }
            fn flush(mut self) -> Vec<u8> {
                let mut c = self.bit_count;
                let mut v = self.bottom;
                if v & (1 << (32 - c)) != 0 {
                    self.add_one();
                }
                v <<= c & 7;
                c >>= 3;
                while c > 0 {
                    v <<= 8;
                    c -= 1;
                }
                c = 4;
                while c > 0 {
                    self.out.push((v >> 24) as u8);
                    v <<= 8;
                    c -= 1;
                }
                self.out
            }
        }
        let mut e = Enc { out: Vec::new(), range: 255, bottom: 0, bit_count: 24 };
        let mut seed = 12345u32;
        let mut want = Vec::new();
        for _ in 0..20000 {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            let prob = ((seed >> 16) & 255).max(1) as u8;
            let bit = (seed >> 8) & 255 > prob as u32;
            want.push((prob, bit));
            e.put(prob, bit);
        }
        let data = e.flush();
        let mut d = Bool::new(&data);
        for (i, (p, bit)) in want.iter().enumerate() {
            assert_eq!(d.get(*p), *bit, "bit {i}");
        }
    }

    /// The largest coefficients a broken file can give pass through the inverse DCT without
    /// overflow (32-bit arithmetic overflowed: phai-image's odd-input test, 1,500 rounds).
    #[test]
    fn the_largest_coefficients_do_not_overflow() {
        let mut dst = [128u8; 4 * 4];
        idct_add(&[i16::MAX; 16], &mut dst, 0, 4);
        idct_add(&[i16::MIN; 16], &mut dst, 0, 4);
        let mut mixed = [i16::MAX; 16];
        mixed.iter_mut().step_by(2).for_each(|c| *c = i16::MIN);
        idct_add(&mixed, &mut dst, 0, 4);
    }

    #[test]
    fn transforms_of_a_lone_dc() {
        // a DC of 8 alone: every pixel moves by (8 + 4) >> 3 = 1
        let mut c = [0i16; 16];
        c[0] = 8;
        let mut px = [100u8; 16];
        idct_add(&c, &mut px, 0, 4);
        assert_eq!(px, [101; 16]);
        let mut y2 = [0i16; 16];
        y2[0] = 80;
        assert_eq!(iwht(&y2), [10; 16]);
    }
}
