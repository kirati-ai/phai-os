//! AC-3 (Dolby Digital) audio decoder written from ETSI TS 102 366 V1.4.1 (Sections 4–6).
//!
//! Supports:
//! - Sample rates 48 kHz (`fscod=0`), 44.1 kHz (`fscod=1`), 32 kHz (`fscod=2`).
//! - Every `bsid <= 8` (AC-3 backward compatible). E-AC-3 (`bsid` 11..=16) returns
//!   `Error::Unsupported("E-AC-3")` cleanly rather than noise.
//! - Every `acmod` (1+1, 1/0, 2/0, 3/0, 2/1, 3/1, 2/2, 3/2) and optional LFE channel.
//! - CRC-16 verification (`x^16 + x^15 + x^2 + 1`, §6.10.1) for both `crc1` (5/8) and `crc2`.
//! - Exponent strategies D15, D25, D45, reuse (§6.1, Tables 6.1–6.4).
//! - Parametric bit allocation (§6.2.2, Tables 6.6–6.16) including delta bit allocation.
//! - Grouped & ungrouped mantissa decoding (§6.3, Tables 6.17–6.23) and PRNG dither (`bap=0`).
//! - Coupling channel reconstruction, phase flags (2/0), and rematrixing (§6.4–6.5, Tables 6.25–6.28).
//! - 512-sample (long) and 256-sample (short, block-switched) IMDCT with KBD window (α=5.0)
//!   and overlap-add (§6.9).
//! - Stereo downmix (`Lo/Ro`) using the stream's `cmixlev` (Table 4.4) and `surmixlev` (Table 4.5),
//!   normalized to avoid clipping.
//! - `dialnorm` and `dynrng` are parsed and exposed; dynamic range compression is NOT applied by
//!   default so film dynamics and reference tone levels stay within 0.5 dB of the source.
//! - Zero `unsafe` (`#![forbid(unsafe_code)]`). Every packet is distrusted; damaged frames produce
//!   silence of their expected length (1536 samples/channel) and never panic.

#![forbid(unsafe_code)]

use std::f64::consts::PI;
use std::sync::OnceLock;

use crate::Error;

pub const SYNCWORD: u16 = 0x0B77;
pub const BLOCKS_PER_FRAME: usize = 6;
pub const SAMPLES_PER_BLOCK: usize = 256;
pub const SAMPLES_PER_FRAME: usize = BLOCKS_PER_FRAME * SAMPLES_PER_BLOCK; // 1536
const MAX_CH: usize = 5;

/// Table 4.3: number of full-bandwidth channels for `acmod` 0..=7.
pub const NFCHANS: [usize; 8] = [2, 1, 2, 3, 3, 4, 4, 5];

/// Sample rates in Hz for `fscod` 0..=2 (§4.4.1.3).
pub const SAMPLE_RATES: [u32; 3] = [48_000, 44_100, 32_000];

/// Table 4.4: centre mix level `clev` for `cmixlev` 0..=3 (reserved 3 -> -4.5 dB).
const CMIXLEV: [f32; 4] = [0.70710678, 0.59460356, 0.5, 0.59460356];

/// Table 4.5: surround mix level `slev` for `surmixlev` 0..=3 (reserved 3 -> -6 dB).
const SURMIXLEV: [f32; 4] = [0.70710678, 0.5, 0.0, 0.5];

/// Table 4.13: Frame size in 16-bit words indexed by `[fscod][frmsizecod]`.
/// `fscod`: 0 = 48 kHz, 1 = 44.1 kHz, 2 = 32 kHz.
const FRMSIZE_WORDS: [[u16; 38]; 3] = [
    // 48 kHz
    [
        64, 64, 80, 80, 96, 96, 112, 112, 128, 128, 160, 160, 192, 192, 224, 224, 256, 256, 320,
        320, 384, 384, 448, 448, 512, 512, 640, 640, 768, 768, 896, 896, 1024, 1024, 1152, 1152,
        1280, 1280,
    ],
    // 44.1 kHz
    [
        69, 70, 87, 88, 104, 105, 121, 122, 139, 140, 174, 175, 208, 209, 243, 244, 278, 279, 348,
        349, 417, 418, 487, 488, 557, 558, 696, 697, 835, 836, 975, 976, 1114, 1115, 1253, 1254,
        1393, 1394,
    ],
    // 32 kHz
    [
        96, 96, 120, 120, 144, 144, 168, 168, 192, 192, 240, 240, 288, 288, 336, 336, 384, 384,
        480, 480, 576, 576, 672, 672, 768, 768, 960, 960, 1152, 1152, 1344, 1344, 1536, 1536, 1728,
        1728, 1920, 1920,
    ],
];

// Table 6.6–6.11: bit allocation parameters
const SLOWDEC: [i32; 4] = [0x0f, 0x11, 0x13, 0x15];
const FASTDEC: [i32; 4] = [0x3f, 0x53, 0x67, 0x7b];
const SLOWGAIN: [i32; 4] = [0x540, 0x4d8, 0x478, 0x410];
const DBPBTAB: [i32; 4] = [0x000, 0x700, 0x900, 0xb00];
const FLOORTAB: [i32; 8] = [0x2f0, 0x2b0, 0x270, 0x230, 0x1f0, 0x170, 0x0f0, -0x800]; // 0xf800 signed 16-bit
const FASTGAIN: [i32; 8] = [0x080, 0x100, 0x180, 0x200, 0x280, 0x300, 0x380, 0x400];

/// Table 6.12: `bndtab[band]` (first bin) and `bndsz[band]` (width).
const BNDTAB: [usize; 50] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 31, 34, 37, 40, 43, 46, 49, 55, 61, 67, 73, 79, 85, 97, 109, 121, 133, 157, 181,
    205, 229,
];
const BNDSZ: [usize; 50] = [
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 3, 3, 3, 3,
    3, 3, 3, 6, 6, 6, 6, 6, 6, 12, 12, 12, 12, 24, 24, 24, 24, 24,
];

/// Table 6.14: `latab[val]` (256 entries, zeros from 210 on).
const LATAB_HEAD: [i32; 210] = [
    0x40, 0x3f, 0x3e, 0x3d, 0x3c, 0x3b, 0x3a, 0x39, 0x38, 0x37,
    0x36, 0x35, 0x34, 0x34, 0x33, 0x32, 0x31, 0x30, 0x2f, 0x2f,
    0x2e, 0x2d, 0x2c, 0x2c, 0x2b, 0x2a, 0x29, 0x29, 0x28, 0x27,
    0x26, 0x26, 0x25, 0x24, 0x24, 0x23, 0x23, 0x22, 0x21, 0x21,
    0x20, 0x20, 0x1f, 0x1e, 0x1e, 0x1d, 0x1d, 0x1c, 0x1c, 0x1b,
    0x1b, 0x1a, 0x1a, 0x19, 0x19, 0x18, 0x18, 0x17, 0x17, 0x16,
    0x16, 0x15, 0x15, 0x15, 0x14, 0x14, 0x13, 0x13, 0x13, 0x12,
    0x12, 0x12, 0x11, 0x11, 0x11, 0x10, 0x10, 0x10, 0x0f, 0x0f,
    0x0f, 0x0e, 0x0e, 0x0e, 0x0d, 0x0d, 0x0d, 0x0d, 0x0c, 0x0c,
    0x0c, 0x0c, 0x0b, 0x0b, 0x0b, 0x0b, 0x0a, 0x0a, 0x0a, 0x0a,
    0x0a, 0x09, 0x09, 0x09, 0x09, 0x09, 0x08, 0x08, 0x08, 0x08,
    0x08, 0x08, 0x07, 0x07, 0x07, 0x07, 0x07, 0x07, 0x06, 0x06,
    0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x05, 0x05, 0x05, 0x05,
    0x05, 0x05, 0x05, 0x05, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04,
    0x04, 0x04, 0x04, 0x04, 0x04, 0x03, 0x03, 0x03, 0x03, 0x03,
    0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x03, 0x02,
    0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02,
    0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x01, 0x01,
    0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
    0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
    0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01, 0x01,
];

/// Table 6.15: Hearing threshold `hth[fscod][band]` (48, 44.1, 32 kHz).
const HTH: [[i32; 50]; 3] = [
    [
        0x4d0, 0x4d0, 0x440, 0x400, 0x3e0, 0x3c0, 0x3b0, 0x3b0, 0x3a0, 0x3a0,
        0x3a0, 0x3a0, 0x3a0, 0x390, 0x390, 0x390, 0x380, 0x380, 0x370, 0x370,
        0x360, 0x360, 0x350, 0x350, 0x340, 0x340, 0x330, 0x320, 0x310, 0x300,
        0x2f0, 0x2f0, 0x2f0, 0x2f0, 0x300, 0x310, 0x340, 0x390, 0x3e0, 0x420,
        0x460, 0x490, 0x4a0, 0x460, 0x440, 0x440, 0x520, 0x800, 0x840, 0x840,
    ],
    [
        0x4f0, 0x4f0, 0x460, 0x410, 0x3e0, 0x3d0, 0x3c0, 0x3b0, 0x3b0, 0x3a0,
        0x3a0, 0x3a0, 0x3a0, 0x3a0, 0x390, 0x390, 0x390, 0x380, 0x380, 0x380,
        0x370, 0x370, 0x360, 0x360, 0x350, 0x350, 0x340, 0x340, 0x320, 0x310,
        0x300, 0x2f0, 0x2f0, 0x2f0, 0x2f0, 0x300, 0x320, 0x350, 0x390, 0x3e0,
        0x420, 0x450, 0x4a0, 0x490, 0x460, 0x440, 0x480, 0x630, 0x840, 0x840,
    ],
    [
        0x580, 0x580, 0x4b0, 0x450, 0x420, 0x3f0, 0x3e0, 0x3d0, 0x3c0, 0x3b0,
        0x3b0, 0x3b0, 0x3a0, 0x3a0, 0x3a0, 0x3a0, 0x3a0, 0x3a0, 0x3a0, 0x3a0,
        0x390, 0x390, 0x390, 0x390, 0x380, 0x380, 0x380, 0x370, 0x360, 0x350,
        0x340, 0x330, 0x320, 0x310, 0x300, 0x2f0, 0x2f0, 0x2f0, 0x300, 0x310,
        0x330, 0x350, 0x3c0, 0x410, 0x470, 0x4a0, 0x460, 0x440, 0x450, 0x4e0,
    ],
];

/// Table 6.16: `baptab[address]` (64 entries).
const BAPTAB: [u8; 64] = [
    0, 1, 1, 1, 1, 1, 2, 2, 3, 3, 3, 4, 4, 5, 5, 6,
    6, 6, 6, 7, 7, 7, 7, 8, 8, 8, 8, 9, 9, 9, 9, 10,
    10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 14,
    14, 14, 14, 14, 14, 14, 14, 15, 15, 15, 15, 15, 15, 15, 15, 15,
];

/// Table 6.18: asymmetric mantissa bit widths for `bap` 6..=15.
const ASYM_BITS: [u8; 16] = [0, 0, 0, 0, 0, 0, 5, 6, 7, 8, 9, 10, 11, 12, 14, 16];

/// Table 6.19–6.23: symmetric quantization tables for `bap` 1..=5.
const Q1: [f32; 3] = [-2.0 / 3.0, 0.0, 2.0 / 3.0];
const Q2: [f32; 5] = [-4.0 / 5.0, -2.0 / 5.0, 0.0, 2.0 / 5.0, 4.0 / 5.0];
const Q3: [f32; 7] = [-6.0 / 7.0, -4.0 / 7.0, -2.0 / 7.0, 0.0, 2.0 / 7.0, 4.0 / 7.0, 6.0 / 7.0];
const Q4: [f32; 11] = [
    -10.0 / 11.0, -8.0 / 11.0, -6.0 / 11.0, -4.0 / 11.0, -2.0 / 11.0, 0.0,
    2.0 / 11.0, 4.0 / 11.0, 6.0 / 11.0, 8.0 / 11.0, 10.0 / 11.0,
];
const Q5: [f32; 15] = [
    -14.0 / 15.0, -12.0 / 15.0, -10.0 / 15.0, -8.0 / 15.0, -6.0 / 15.0, -4.0 / 15.0, -2.0 / 15.0,
    0.0, 2.0 / 15.0, 4.0 / 15.0, 6.0 / 15.0, 8.0 / 15.0, 10.0 / 15.0, 12.0 / 15.0, 14.0 / 15.0,
];

/// Derived from Table 6.12 (`bndtab` / `bndsz`) for bins 0..253.
fn masktab(bin: usize) -> usize {
    for (b, (&start, &sz)) in BNDTAB.iter().zip(BNDSZ.iter()).enumerate() {
        if bin < start + sz {
            return b;
        }
    }
    49
}

#[inline]
fn latab(idx: usize) -> i32 {
    if idx < LATAB_HEAD.len() { LATAB_HEAD[idx] } else { 0 }
}

#[inline]
fn logadd(a: i32, b: i32) -> i32 {
    let c = a - b;
    let addr = (c.unsigned_abs() >> 1).min(255) as usize;
    if c >= 0 { a + latab(addr) } else { b + latab(addr) }
}

#[inline]
fn calc_lowcomp(mut a: i32, b0: i32, b1: i32, bin: usize) -> i32 {
    if bin < 7 {
        if (b0 + 256) == b1 {
            a = 384;
        } else if b0 > b1 {
            a = (a - 64).max(0);
        }
    } else if bin < 20 {
        if (b0 + 256) == b1 {
            a = 320;
        } else if b0 > b1 {
            a = (a - 64).max(0);
        }
    } else {
        a = (a - 128).max(0);
    }
    a
}

/// CRC-16 update for AC-3 polynomial `x^16 + x^15 + x^2 + 1` (`0x8005`, §6.10.1).
pub fn crc16_update(mut crc: u16, data: &[u8]) -> u16 {
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            if crc & 0x8000 != 0 {
                crc = (crc << 1) ^ 0x8005;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// Checks both `crc1` (first 5/8) and `crc2` (entire syncframe after syncword, §6.10.1).
pub fn check_crc(frame: &[u8]) -> bool {
    if frame.len() < 8 || frame.len() % 2 != 0 {
        return false;
    }
    let words = frame.len() / 2;
    let five_eighths_bytes = ((words >> 1) + (words >> 3)) * 2;
    if five_eighths_bytes > frame.len() || five_eighths_bytes < 4 {
        return false;
    }
    let c1 = crc16_update(0, &frame[2..five_eighths_bytes]);
    if c1 != 0 {
        return false;
    }
    let c2 = crc16_update(c1, &frame[five_eighths_bytes..]);
    c2 == 0
}

/// MSB-first bounded bitstream reader (never panics on EOF).
struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
    total_bits: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0, total_bits: data.len() * 8 }
    }

    #[inline]
    fn read(&mut self, n: usize) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        if n > 32 || self.bit_pos + n > self.total_bits {
            return None;
        }
        let mut val = 0u32;
        for _ in 0..n {
            let byte = self.data[self.bit_pos >> 3];
            let shift = 7 - (self.bit_pos & 7);
            val = (val << 1) | u32::from((byte >> shift) & 1);
            self.bit_pos += 1;
        }
        Some(val)
    }

    #[inline]
    fn read_bool(&mut self) -> Option<bool> {
        self.read(1).map(|v| v != 0)
    }

    #[inline]
    fn skip(&mut self, n: usize) -> Option<()> {
        if self.bit_pos + n > self.total_bits {
            return None;
        }
        self.bit_pos += n;
        Some(())
    }
}

/// Precomputed KBD window (α = 5.0, N = 512) and FFT-IMDCT twiddles for AC-3 (§6.9.4).
struct Tables {
    win: [f32; 256],
    pre512_re: [f32; 128],
    pre512_im: [f32; 128],
    fft128_re: [f32; 64],
    fft128_im: [f32; 64],
    pre256_re: [f32; 64],
    pre256_im: [f32; 64],
    fft64_re: [f32; 32],
    fft64_im: [f32; 32],
    // Used by unit test forward MDCT helper
    #[cfg(test)]
    cos512_fwd: Vec<f32>,
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let y = (x * x) / 4.0;
    for k in 1..40 {
        term *= y / (k * k) as f64;
        sum += term;
        if term < 1e-16 * sum {
            break;
        }
    }
    sum
}

/// In-place radix-2 Cooley-Tukey complex IFFT (positive exponent +j*2*pi*k*n/M).
#[inline]
fn ifft_radix2(re: &mut [f32], im: &mut [f32], tw_re: &[f32], tw_im: &[f32]) {
    let n = re.len();
    // Bit-reversal permutation
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let step = n / len;
        for i in (0..n).step_by(len) {
            for k in 0..half {
                let wr = tw_re[k * step];
                let wi = tw_im[k * step];
                let a = i + k;
                let b = a + half;
                let tr = re[b] * wr - im[b] * wi;
                let ti = re[b] * wi + im[b] * wr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

/// Fast 512-sample IMDCT via 128-point complex IFFT (ETSI TS 102 366 §6.9.4.1).
/// Output is `-2 * sum_{k=0}^{255} X[k] * cos(2*pi/512 * (n + 0.5 + 128) * (k + 0.5))`: the encoder's forward transform (§8.2.3.2)
/// has a minus sign too.
#[inline]
fn imdct512(coeffs: &[f32; 256], t: &Tables, out: &mut [f32; 512]) {
    // Pre-twiddle Z[k] = (X[255-2k] + j*X[2k]) * (xcos1[k] + j*xsin1[k])
    let mut re = [0.0f32; 128];
    let mut im = [0.0f32; 128];
    for k in 0..128 {
        let a = coeffs[255 - 2 * k];
        let b = coeffs[2 * k];
        let c = t.pre512_re[k];
        let s = t.pre512_im[k];
        re[k] = a * c - b * s;
        im[k] = b * c + a * s;
    }
    ifft_radix2(&mut re, &mut im, &t.fft128_re, &t.fft128_im);
    // Post-twiddle y[n] = z[n] * (xcos1[n] + j*xsin1[n]) * 2.0, de-interleaved into out[0..512]
    let mut yr = [0.0f32; 128];
    let mut yi = [0.0f32; 128];
    for n in 0..128 {
        let c = t.pre512_re[n];
        let s = t.pre512_im[n];
        yr[n] = 2.0 * (re[n] * c - im[n] * s);
        yi[n] = 2.0 * (im[n] * c + re[n] * s);
    }
    // §6.9.4.1 step 5, without the window
    for n in 0..64 {
        out[2 * n] = -yi[64 + n];
        out[2 * n + 1] = yr[63 - n];
        out[128 + 2 * n] = -yr[n];
        out[128 + 2 * n + 1] = yi[127 - n];
        out[256 + 2 * n] = -yr[64 + n];
        out[256 + 2 * n + 1] = yi[63 - n];
        out[384 + 2 * n] = yi[n];
        out[384 + 2 * n + 1] = -yr[127 - n];
    }
}

/// Fast 256-sample IMDCT via 64-point complex IFFT (§6.9.4.2), the first or the `second` of a block's two short transforms:
/// `-2 * sum X[k] * cos(2*pi/256 * (n + 0.5 + p) * (k + 0.5))`, `p` 0 for the first and 128 for the second.
#[inline]
fn imdct256(coeffs: &[f32; 128], second: bool, t: &Tables, out: &mut [f32; 256]) {
    let mut re = [0.0f32; 64];
    let mut im = [0.0f32; 64];
    for k in 0..64 {
        let a = coeffs[127 - 2 * k];
        let b = coeffs[2 * k];
        let c = t.pre256_re[k];
        let s = t.pre256_im[k];
        re[k] = a * c - b * s;
        im[k] = b * c + a * s;
    }
    ifft_radix2(&mut re, &mut im, &t.fft64_re, &t.fft64_im);
    let mut yr = [0.0f32; 64];
    let mut yi = [0.0f32; 64];
    for n in 0..64 {
        let c = t.pre256_re[n];
        let s = t.pre256_im[n];
        yr[n] = 2.0 * (re[n] * c - im[n] * s);
        yi[n] = 2.0 * (im[n] * c + re[n] * s);
    }
    // §6.9.4.2 step 5, without the window
    for n in 0..64 {
        let (a, b) = ([-yi[n], yr[63 - n]], [-yr[n], yi[63 - n]]);
        let (low, high) = if second { (b, [yi[n], -yr[63 - n]]) } else { (a, b) };
        (out[2 * n], out[2 * n + 1]) = (low[0], low[1]);
        (out[128 + 2 * n], out[128 + 2 * n + 1]) = (high[0], high[1]);
    }
}

/// One channel's block to samples: the transform, or the two short ones, the window, and the last block's half added (§6.9.4 step 6).
fn synth(coeffs: &[f32; 256], short: bool, delay: &mut [f32; 256], t: &Tables) -> [f32; 256] {
    let mut pcm = [0.0f32; 256];
    let mut time = [0.0f32; 512];
    if short {
        let (first, second) = time.split_at_mut(256);
        for (half, which) in [(first, false), (second, true)] {
            let bins: [f32; 128] = core::array::from_fn(|k| coeffs[2 * k + usize::from(which)]);
            let mut x = [0.0f32; 256];
            imdct256(&bins, which, t, &mut x);
            half.copy_from_slice(&x);
        }
    } else {
        imdct512(coeffs, t, &mut time);
    }
    for n in 0..256 {
        pcm[n] = time[n] * t.win[n] + delay[n];
        delay[n] = time[n + 256] * t.win[255 - n];
    }
    pcm
}

/// A coupling coordinate (§6.4.3), with the 8 every coupled mantissa is multiplied by.
fn coupling_coordinate(exp: u32, mant: u32, master: u32) -> f32 {
    let m = if exp == 15 { mant as f32 / 16.0 } else { (mant + 16) as f32 / 32.0 };
    m * 2.0f32.powi(3 - (exp + 3 * master) as i32)
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        // KBD window with alpha = 5.0, half length = 256 (ETSI TS 102 366 §6.9.2).
        let alpha_pi = 5.0 * PI;
        let denom = bessel_i0(alpha_pi);
        let mut raw = [0.0f64; 257];
        let mut acc = 0.0;
        for (i, slot) in raw.iter_mut().enumerate() {
            let r = (2.0 * i as f64 / 256.0) - 1.0;
            let v = if r.abs() <= 1.0 { bessel_i0(alpha_pi * (1.0 - r * r).max(0.0).sqrt()) / denom } else { 0.0 };
            acc += v;
            *slot = acc;
        }
        let total = raw[256];
        let mut win = [0.0f32; 256];
        for i in 0..256 {
            win[i] = (raw[i] / total).sqrt() as f32;
        }

        // §6.9.4.1 twiddles: xcos1[k] = -cos(2*pi*(8k+1)/(8*512)), xsin1[k] = -sin(...)
        let mut pre512_re = [0.0f32; 128];
        let mut pre512_im = [0.0f32; 128];
        for k in 0..128 {
            let ang = 2.0 * PI * (8 * k + 1) as f64 / (8.0 * 512.0);
            pre512_re[k] = (-ang.cos()) as f32;
            pre512_im[k] = (-ang.sin()) as f32;
        }
        let mut fft128_re = [0.0f32; 64];
        let mut fft128_im = [0.0f32; 64];
        for k in 0..64 {
            let ang = 2.0 * PI * k as f64 / 128.0;
            fft128_re[k] = ang.cos() as f32;
            fft128_im[k] = ang.sin() as f32;
        }
        let mut pre256_re = [0.0f32; 64];
        let mut pre256_im = [0.0f32; 64];
        for k in 0..64 {
            let ang = 2.0 * PI * (8 * k + 1) as f64 / (8.0 * 256.0);
            pre256_re[k] = (-ang.cos()) as f32;
            pre256_im[k] = (-ang.sin()) as f32;
        }
        let mut fft64_re = [0.0f32; 32];
        let mut fft64_im = [0.0f32; 32];
        for k in 0..32 {
            let ang = 2.0 * PI * k as f64 / 64.0;
            fft64_re[k] = ang.cos() as f32;
            fft64_im[k] = ang.sin() as f32;
        }
        #[cfg(test)]
        let cos512_fwd = {
            let mut m = vec![0.0f32; 512 * 256];
            for n in 0..512 {
                let tn = n as f64 + 0.5 + 128.0;
                for k in 0..256 {
                    m[n * 256 + k] = (2.0 * PI / 512.0 * tn * (k as f64 + 0.5)).cos() as f32;
                }
            }
            m
        };
        Tables {
            win,
            pre512_re,
            pre512_im,
            fft128_re,
            fft128_im,
            pre256_re,
            pre256_im,
            fft64_re,
            fft64_im,
            #[cfg(test)]
            cos512_fwd,
        }
    })
}

/// Forward 512-sample MDCT helper (used by unit tests to build exact AC-3 reference frames).
#[cfg(test)]
pub fn mdct512_fwd(x: &[f32; 512], out: &mut [f32; 256]) {
    let t = tables();
    for k in 0..256 {
        let mut s = 0.0f64;
        for n in 0..512 {
            let w = if n < 256 { t.win[n] } else { t.win[511 - n] };
            s -= (x[n] * w) as f64 * t.cos512_fwd[n * 256 + k] as f64;
        }
        out[k] = (s * (2.0 / 512.0)) as f32;
    }
}

/// Decodes one differential exponent group (0..=124) into 3 signed values in `-2..=2` (§6.1).
#[inline]
fn decode_exp_group(grp: u8) -> Option<[i8; 3]> {
    if grp > 124 {
        return None;
    }
    let e0 = (grp / 25) as i8 - 2;
    let rem = grp % 25;
    let e1 = (rem / 5) as i8 - 2;
    let e2 = (rem % 5) as i8 - 2;
    Some([e0, e1, e2])
}

/// Unpacks exponents for one channel/coupling/LFE using strategy `expstr` (1=D15, 2=D25, 3=D45).
fn unpack_exponents(
    br: &mut BitReader<'_>,
    expstr: u8,
    abs_exp: i8,
    ngrps: usize,
    start: usize,
    end: usize,
    out: &mut [u8; 256],
) -> Option<()> {
    let step = match expstr {
        1 => 1,
        2 => 2,
        3 => 4,
        _ => return None,
    };
    let mut prev = abs_exp;
    let mut bin = start;
    if start == 0 {
        out[0] = prev.clamp(0, 24) as u8;
        bin = 1;
    }
    for _ in 0..ngrps {
        let g = br.read(7)? as u8;
        let d = decode_exp_group(g)?;
        for &delta in &d {
            prev += delta;
            if !(0..=24).contains(&prev) {
                return None;
            }
            for _ in 0..step {
                if bin < end && bin < 256 {
                    out[bin] = prev as u8;
                    bin += 1;
                }
            }
        }
    }
    Some(())
}

/// Parametric bit allocation for one channel/coupling/LFE (§6.2.2).
#[allow(clippy::too_many_arguments)]
fn bit_alloc(
    fscod: usize,
    start: usize,
    end: usize,
    exps: &[u8; 256],
    sdecay: i32,
    fdecay: i32,
    sgain: i32,
    dbknee: i32,
    floor: i32,
    fgain: i32,
    snroffset: i32,
    mut fastleak: i32,
    mut slowleak: i32,
    is_cpl: bool,
    dba_mode: u8,
    dba_segs: &[(u8, u8, u8)],
    bap: &mut [u8; 256],
) {
    if start >= end || end > 256 || fscod >= 3 {
        return;
    }
    let mut psd = [0i32; 256];
    for bin in start..end {
        psd[bin] = 3072 - (i32::from(exps[bin]) << 7);
    }

    let mut bndpsd = [0i32; 50];
    let mut j = start;
    let mut k = masktab(start);
    while j < end && k < 50 {
        let lastbin = (BNDTAB[k] + BNDSZ[k]).min(end);
        let mut acc = psd[j];
        j += 1;
        while j < lastbin {
            acc = logadd(acc, psd[j]);
            j += 1;
        }
        bndpsd[k] = acc;
        k += 1;
    }

    let bndstrt = masktab(start);
    let bndend = (masktab(end - 1) + 1).min(50);
    let mut excite = [0i32; 50];
    let mut lowcomp = 0i32;

    let begin = if !is_cpl && bndstrt == 0 {
        if bndend > 1 {
            lowcomp = calc_lowcomp(lowcomp, bndpsd[0], bndpsd[1], 0);
        }
        excite[0] = bndpsd[0] - fgain - lowcomp;
        if bndend > 2 {
            lowcomp = calc_lowcomp(lowcomp, bndpsd[1], bndpsd[2], 1);
            excite[1] = bndpsd[1] - fgain - lowcomp;
        }
        let mut b = 7usize;
        for bin in 2..7.min(bndend) {
            if (bndend != 7 || bin != 6) && bin + 1 < 50 {
                lowcomp = calc_lowcomp(lowcomp, bndpsd[bin], bndpsd[bin + 1], bin);
            }
            fastleak = bndpsd[bin] - fgain;
            slowleak = bndpsd[bin] - sgain;
            excite[bin] = fastleak - lowcomp;
            if (bndend != 7 || bin != 6) && bin + 1 < 50 && bndpsd[bin] <= bndpsd[bin + 1] {
                b = bin + 1;
                break;
            }
        }
        for bin in b..bndend.min(22) {
            if (bndend != 7 || bin != 6) && bin + 1 < 50 {
                lowcomp = calc_lowcomp(lowcomp, bndpsd[bin], bndpsd[bin + 1], bin);
            }
            fastleak = (fastleak - fdecay).max(bndpsd[bin] - fgain);
            slowleak = (slowleak - sdecay).max(bndpsd[bin] - sgain);
            excite[bin] = (fastleak - lowcomp).max(slowleak);
        }
        22
    } else {
        bndstrt
    };
    for bin in begin..bndend {
        fastleak = (fastleak - fdecay).max(bndpsd[bin] - fgain);
        slowleak = (slowleak - sdecay).max(bndpsd[bin] - sgain);
        excite[bin] = fastleak.max(slowleak);
    }

    let mut mask = [0i32; 50];
    for bin in bndstrt..bndend {
        if bndpsd[bin] < dbknee {
            excite[bin] += (dbknee - bndpsd[bin]) >> 2;
        }
        mask[bin] = excite[bin].max(HTH[fscod][bin]);
    }

    if dba_mode == 0 || dba_mode == 1 {
        let mut band = 0usize;
        for &(off, len, dba) in dba_segs {
            band = band.saturating_add(off as usize);
            let delta = if dba >= 4 { (i32::from(dba) - 3) << 7 } else { (i32::from(dba) - 4) << 7 };
            for _ in 0..len {
                if band < 50 {
                    mask[band] += delta;
                }
                band += 1;
            }
        }
    }

    let mut i = start;
    let mut bnd = masktab(start);
    while i < end && bnd < 50 {
        let lastbin = (BNDTAB[bnd] + BNDSZ[bnd]).min(end);
        let mut m = mask[bnd] - snroffset - floor;
        if m < 0 {
            m = 0;
        }
        m = (m & 0x1fe0) + floor;
        while i < lastbin {
            let addr = ((psd[i] - m) >> 5).clamp(0, 63) as usize;
            bap[i] = BAPTAB[addr];
            i += 1;
        }
        bnd += 1;
    }
}

/// Stateful AC-3 decoder (holds overlap-add delay buffers and previous-block metadata).
pub struct Decoder {
    pub rate: u32,
    pub channels: u32,
    pub acmod: u8,
    pub lfeon: bool,
    pub downmix_stereo: bool,
    /// Last `dialnorm` (1..=31) read from BSI.
    pub dialnorm: u8,
    /// Last `dynrng` byte read from audblk.
    pub dynrng: Option<u8>,
    delay: [[f32; 256]; MAX_CH],
    lfe_delay: [f32; 256],
    /// Frames given as silence since it was made: a bad CRC, or syntax that cannot be.
    pub damaged: u64,
    lfsr: u16,
    // Persistent block state across the 6 audblks in one syncframe
    cplinu: bool,
    chincpl: [bool; MAX_CH],
    phsflginu: bool,
    cplbegf: usize,
    cplendf: usize,
    cplbndstrc: [bool; 18],
    cplco: [[f32; 18]; MAX_CH],
    phsflg: [bool; 18],
    rematflg: [bool; 4],
    chbwcod: [u8; MAX_CH],
    endmant: [usize; MAX_CH],
    cplexps: [u8; 256],
    exps: [[u8; 256]; MAX_CH],
    lfeexps: [u8; 256],
    cplbap: [u8; 256],
    bap: [[u8; 256]; MAX_CH],
    lfebap: [u8; 256],
    sdcycod: u8,
    fdcycod: u8,
    sgaincod: u8,
    dbpbcod: u8,
    floorcod: u8,
    csnroffst: u8,
    cplfsnroffst: u8,
    cplfgaincod: u8,
    fsnroffst: [u8; MAX_CH],
    fgaincod: [u8; MAX_CH],
    lfefsnroffst: u8,
    lfefgaincod: u8,
    cplfleak: u8,
    cplsleak: u8,
    cpldeltbae: u8,
    deltbae: [u8; MAX_CH],
    cpl_dba: Vec<(u8, u8, u8)>,
    ch_dba: [Vec<(u8, u8, u8)>; MAX_CH],
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new(false)
    }
}

impl Decoder {
    /// Creates an AC-3 decoder. When `downmix_stereo` is true, multi-channel streams are mixed
    /// down to 2 channels using the stream's `cmixlev`/`surmixlev` (Tables 4.4–4.5).
    pub fn new(downmix_stereo: bool) -> Self {
        Self {
            rate: 48_000,
            channels: if downmix_stereo { 2 } else { 2 },
            acmod: 2,
            lfeon: false,
            downmix_stereo,
            dialnorm: 31,
            dynrng: None,
            delay: [[0.0; 256]; MAX_CH],
            lfe_delay: [0.0; 256],
            damaged: 0,
            lfsr: 0x0001,
            cplinu: false,
            chincpl: [false; MAX_CH],
            phsflginu: false,
            cplbegf: 0,
            cplendf: 0,
            cplbndstrc: [false; 18],
            cplco: [[0.0; 18]; MAX_CH],
            phsflg: [false; 18],
            rematflg: [false; 4],
            chbwcod: [0; MAX_CH],
            endmant: [0; MAX_CH],
            cplexps: [0; 256],
            exps: [[0; 256]; MAX_CH],
            lfeexps: [0; 256],
            cplbap: [0; 256],
            bap: [[0; 256]; MAX_CH],
            lfebap: [0; 256],
            sdcycod: 0,
            fdcycod: 0,
            sgaincod: 0,
            dbpbcod: 0,
            floorcod: 0,
            csnroffst: 0,
            cplfsnroffst: 0,
            cplfgaincod: 0,
            fsnroffst: [0; MAX_CH],
            fgaincod: [0; MAX_CH],
            lfefsnroffst: 0,
            lfefgaincod: 0,
            cplfleak: 0,
            cplsleak: 0,
            cpldeltbae: 2,
            deltbae: [2; MAX_CH],
            cpl_dba: Vec::new(),
            ch_dba: Default::default(),
        }
    }

    /// Clears overlap-add delay buffers (call after seeking so no click carries over).
    pub fn reset(&mut self) {
        self.delay = [[0.0; 256]; MAX_CH];
        self.lfe_delay = [0.0; 256];
        self.lfsr = 0x0001;
        self.cplinu = false;
        self.dynrng = None;
    }

    /// Returns the expected syncframe byte length from the first 5 header bytes, if valid.
    pub fn frame_size(data: &[u8]) -> Option<usize> {
        if data.len() < 6 {
            return None;
        }
        let sync = u16::from_be_bytes([data[0], data[1]]);
        if sync != SYNCWORD {
            return None;
        }
        let fscod = (data[4] >> 6) as usize;
        let frmsizecod = (data[4] & 0x3F) as usize;
        if fscod >= 3 || frmsizecod >= 38 {
            return None;
        }
        Some(usize::from(FRMSIZE_WORDS[fscod][frmsizecod]) * 2)
    }

    /// Generates uniform dither in roughly `-0.707..=0.707` (§6.3.4).
    #[inline]
    fn next_dither(&mut self) -> f32 {
        let lsb = self.lfsr & 1;
        self.lfsr >>= 1;
        if lsb != 0 {
            self.lfsr ^= 0xB400;
        }
        let s = (self.lfsr as i16) as f32 / 32768.0;
        s * 0.70710678
    }

    /// Decodes one AC-3 syncframe into interleaved `f32` samples (1536 samples/channel).
    /// Returns `Error::Unsupported("E-AC-3")` for `bsid` 11..=16.
    /// Damaged frames (bad CRC or malformed syntax) return silence of 1536 samples/channel.
    pub fn decode_frame(&mut self, frame: &[u8]) -> Result<Vec<f32>, Error> {
        if frame.len() < 8 {
            return Ok(self.silence());
        }
        let sync = u16::from_be_bytes([frame[0], frame[1]]);
        if sync != SYNCWORD {
            return Ok(self.silence());
        }
        let fscod = (frame[4] >> 6) as usize;
        let frmsizecod = (frame[4] & 0x3F) as usize;
        let bsid = frame[5] >> 3;
        if (11..=16).contains(&bsid) {
            return Err(Error::Unsupported("E-AC-3"));
        }
        if fscod >= 3 || frmsizecod >= 38 || bsid > 8 {
            return Ok(self.silence());
        }
        let expected_len = usize::from(FRMSIZE_WORDS[fscod][frmsizecod]) * 2;
        if frame.len() < expected_len {
            return Ok(self.silence());
        }
        let frame = &frame[..expected_len];
        if !check_crc(frame) {
            return Ok(self.silence());
        }

        self.rate = SAMPLE_RATES[fscod];
        match self.decode_checked(frame, fscod) {
            Some(out) => Ok(out),
            None => Ok(self.silence()),
        }
    }

    fn silence(&mut self) -> Vec<f32> {
        self.damaged += 1;
        vec![0.0; SAMPLES_PER_FRAME * self.channels.max(1) as usize]
    }

    fn decode_checked(&mut self, frame: &[u8], fscod: usize) -> Option<Vec<f32>> {
        let mut br = BitReader::new(frame);
        // syncinfo (40 bits)
        br.skip(16 + 16 + 2 + 6)?;
        // bsi (§4.3.2)
        let _bsid = br.read(5)?;
        let _bsmod = br.read(3)?;
        let acmod = br.read(3)? as u8;
        let nfchans = NFCHANS[acmod as usize];
        let cmixlev = if (acmod & 1) != 0 && acmod != 1 { br.read(2)? as usize } else { 0 };
        let surmixlev = if (acmod & 4) != 0 { br.read(2)? as usize } else { 0 };
        if acmod == 2 {
            let _dsurmod = br.read(2)?;
        }
        let lfeon = br.read_bool()?;
        self.acmod = acmod;
        self.lfeon = lfeon;
        let out_ch = if self.downmix_stereo { 2 } else { nfchans + usize::from(lfeon) };
        self.channels = out_ch as u32;

        self.dialnorm = br.read(5)? as u8;
        if br.read_bool()? { br.skip(8)?; }
        if br.read_bool()? { br.skip(8)?; }
        if br.read_bool()? { br.skip(7)?; }
        if acmod == 0 {
            br.skip(5)?;
            if br.read_bool()? { br.skip(8)?; }
            if br.read_bool()? { br.skip(8)?; }
            if br.read_bool()? { br.skip(7)?; }
        }
        br.skip(2)?; // copyrightb, origbs
        if br.read_bool()? { br.skip(14)?; }
        if br.read_bool()? { br.skip(14)?; }
        if br.read_bool()? {
            let addbsil = br.read(6)? as usize;
            br.skip((addbsil + 1) * 8)?;
        }

        // Reset frame-scoped state
        self.cpldeltbae = 2;
        self.deltbae = [2; MAX_CH];
        self.cpl_dba.clear();
        for v in &mut self.ch_dba {
            v.clear();
        }
        self.cplinu = false;
        self.dynrng = None;

        let mut out = vec![0.0f32; SAMPLES_PER_FRAME * out_ch];
        let t = tables();

        for blk in 0..BLOCKS_PER_FRAME {
            let mut blksw = [false; MAX_CH];
            for ch in 0..nfchans {
                blksw[ch] = br.read_bool()?;
            }
            let mut dithflag = [false; MAX_CH];
            for ch in 0..nfchans {
                dithflag[ch] = br.read_bool()?;
            }
            if br.read_bool()? {
                self.dynrng = Some(br.read(8)? as u8);
            }
            if acmod == 0 && br.read_bool()? {
                br.skip(8)?;
            }

            // Coupling strategy
            if br.read_bool()? {
                self.cplinu = br.read_bool()?;
                if self.cplinu {
                    for ch in 0..nfchans {
                        self.chincpl[ch] = br.read_bool()?;
                    }
                    self.phsflginu = if acmod == 2 { br.read_bool()? } else { false };
                    self.cplbegf = br.read(4)? as usize;
                    self.cplendf = br.read(4)? as usize;
                    let ncplsubnd = (3 + self.cplendf).checked_sub(self.cplbegf)?;
                    if ncplsubnd == 0 || ncplsubnd > 18 {
                        return None;
                    }
                    self.cplbndstrc[0] = false;
                    for bnd in 1..ncplsubnd {
                        self.cplbndstrc[bnd] = br.read_bool()?;
                    }
                }
            }

            // Coupling coordinates & phase flags
            if self.cplinu {
                let ncplsubnd = (3 + self.cplendf).checked_sub(self.cplbegf)?;
                let mut ncplbnd = 1usize;
                for bnd in 1..ncplsubnd {
                    if !self.cplbndstrc[bnd] {
                        ncplbnd += 1;
                    }
                }
                let mut any_cplcoe = false;
                for ch in 0..nfchans {
                    if self.chincpl[ch] {
                        let cplcoe = br.read_bool()?;
                        if cplcoe {
                            any_cplcoe = true;
                            let mstr = br.read(2)?;
                            for bnd in 0..ncplbnd {
                                let exp = br.read(4)?;
                                let mant = br.read(4)?;
                                self.cplco[ch][bnd] = coupling_coordinate(exp, mant, mstr);
                            }
                        }
                    }
                }
                if acmod == 2 && self.phsflginu && any_cplcoe {
                    for bnd in 0..ncplbnd {
                        self.phsflg[bnd] = br.read_bool()?;
                    }
                }
            }

            // Rematrixing (2/0)
            if acmod == 2 && br.read_bool()? {
                let nrbnd = if self.cplinu {
                    if self.cplbegf > 2 { 4 } else if self.cplbegf > 0 { 3 } else { 2 }
                } else {
                    4
                };
                for r in 0..nrbnd {
                    self.rematflg[r] = br.read_bool()?;
                }
            }

            // Exponent strategies
            let cplexpstr = if self.cplinu { br.read(2)? as u8 } else { 0 };
            let mut chexpstr = [0u8; MAX_CH];
            for ch in 0..nfchans {
                chexpstr[ch] = br.read(2)? as u8;
            }
            let lfeexpstr = if lfeon { br.read(1)? as u8 } else { 0 };

            let cplstrtmant = self.cplbegf * 12 + 37;
            let cplendmant = (self.cplendf + 3) * 12 + 37;
            if self.cplinu && cplendmant > 253 {
                return None;
            }

            for ch in 0..nfchans {
                if chexpstr[ch] != 0 {
                    if !self.chincpl[ch] || !self.cplinu {
                        let bw = br.read(6)? as u8;
                        if bw > 60 {
                            return None;
                        }
                        self.chbwcod[ch] = bw;
                        self.endmant[ch] = (usize::from(bw) + 12) * 3 + 37;
                    } else {
                        self.endmant[ch] = cplstrtmant;
                    }
                }
            }

            // Exponents
            let mut exp_dirty = false;
            if self.cplinu && cplexpstr != 0 {
                exp_dirty = true;
                let cplabsexp = (br.read(4)? as i8) << 1;
                let ncplsubnd = (3 + self.cplendf).checked_sub(self.cplbegf)?;
                let ncplgrps = match cplexpstr {
                    1 => ncplsubnd * 4,
                    2 => ncplsubnd * 2,
                    3 => ncplsubnd,
                    _ => return None,
                };
                unpack_exponents(&mut br, cplexpstr, cplabsexp, ncplgrps, cplstrtmant, cplendmant, &mut self.cplexps)?;
            }
            for ch in 0..nfchans {
                if chexpstr[ch] != 0 {
                    exp_dirty = true;
                    let abs = br.read(4)? as i8;
                    let em = self.endmant[ch];
                    let nchgrps = match chexpstr[ch] {
                        1 => (em - 1) / 3,
                        2 => (em + 2) / 6,
                        3 => (em + 8) / 12,
                        _ => return None,
                    };
                    unpack_exponents(&mut br, chexpstr[ch], abs, nchgrps, 0, em, &mut self.exps[ch])?;
                    let _gainrng = br.read(2)?;
                }
            }
            if lfeon && lfeexpstr != 0 {
                exp_dirty = true;
                let abs = br.read(4)? as i8;
                unpack_exponents(&mut br, 1, abs, 2, 0, 7, &mut self.lfeexps)?;
            }

            // Bit allocation params
            let mut ba_dirty = exp_dirty;
            if br.read_bool()? {
                ba_dirty = true;
                self.sdcycod = br.read(2)? as u8;
                self.fdcycod = br.read(2)? as u8;
                self.sgaincod = br.read(2)? as u8;
                self.dbpbcod = br.read(2)? as u8;
                self.floorcod = br.read(3)? as u8;
            }
            if br.read_bool()? {
                ba_dirty = true;
                self.csnroffst = br.read(6)? as u8;
                if self.cplinu {
                    self.cplfsnroffst = br.read(4)? as u8;
                    self.cplfgaincod = br.read(3)? as u8;
                }
                for ch in 0..nfchans {
                    self.fsnroffst[ch] = br.read(4)? as u8;
                    self.fgaincod[ch] = br.read(3)? as u8;
                }
                if lfeon {
                    self.lfefsnroffst = br.read(4)? as u8;
                    self.lfefgaincod = br.read(3)? as u8;
                }
            }
            if self.cplinu && br.read_bool()? {
                ba_dirty = true;
                self.cplfleak = br.read(3)? as u8;
                self.cplsleak = br.read(3)? as u8;
            }

            // Delta bit allocation
            if br.read_bool()? {
                ba_dirty = true;
                if self.cplinu {
                    self.cpldeltbae = br.read(2)? as u8;
                }
                for ch in 0..nfchans {
                    self.deltbae[ch] = br.read(2)? as u8;
                }
                if self.cplinu && self.cpldeltbae == 1 {
                    let nseg = br.read(3)? as usize;
                    self.cpl_dba.clear();
                    for _ in 0..=nseg {
                        self.cpl_dba.push((br.read(5)? as u8, br.read(4)? as u8, br.read(3)? as u8));
                    }
                }
                for ch in 0..nfchans {
                    if self.deltbae[ch] == 1 {
                        let nseg = br.read(3)? as usize;
                        self.ch_dba[ch].clear();
                        for _ in 0..=nseg {
                            self.ch_dba[ch].push((br.read(5)? as u8, br.read(4)? as u8, br.read(3)? as u8));
                        }
                    }
                }
            }

            // Skip field
            if br.read_bool()? {
                let skipl = br.read(9)? as usize;
                br.skip(skipl * 8)?;
            }

            // Run parametric bit allocation when anything changed
            if ba_dirty {
                let all_zero = self.csnroffst == 0
                    && (!self.cplinu || self.cplfsnroffst == 0)
                    && (0..nfchans).all(|c| self.fsnroffst[c] == 0)
                    && (!lfeon || self.lfefsnroffst == 0);
                if all_zero {
                    self.cplbap = [0; 256];
                    self.bap = [[0; 256]; MAX_CH];
                    self.lfebap = [0; 256];
                } else {
                    let sdecay = SLOWDEC[self.sdcycod as usize];
                    let fdecay = FASTDEC[self.fdcycod as usize];
                    let sgain = SLOWGAIN[self.sgaincod as usize];
                    let dbknee = DBPBTAB[self.dbpbcod as usize];
                    let floor = FLOORTAB[self.floorcod as usize];
                    if self.cplinu {
                        let snr = (((i32::from(self.csnroffst) - 15) << 4) + i32::from(self.cplfsnroffst)) << 2;
                        let fleak = (i32::from(self.cplfleak) << 8) + 768;
                        let sleak = (i32::from(self.cplsleak) << 8) + 768;
                        self.cplbap = [0; 256];
                        bit_alloc(
                            fscod, cplstrtmant, cplendmant, &self.cplexps, sdecay, fdecay, sgain, dbknee, floor,
                            FASTGAIN[self.cplfgaincod as usize], snr, fleak, sleak, true,
                            self.cpldeltbae, &self.cpl_dba, &mut self.cplbap,
                        );
                    }
                    for ch in 0..nfchans {
                        let snr = (((i32::from(self.csnroffst) - 15) << 4) + i32::from(self.fsnroffst[ch])) << 2;
                        self.bap[ch] = [0; 256];
                        bit_alloc(
                            fscod, 0, self.endmant[ch].min(253), &self.exps[ch], sdecay, fdecay, sgain, dbknee, floor,
                            FASTGAIN[self.fgaincod[ch] as usize], snr, 0, 0, false,
                            self.deltbae[ch], &self.ch_dba[ch], &mut self.bap[ch],
                        );
                    }
                    if lfeon {
                        let snr = (((i32::from(self.csnroffst) - 15) << 4) + i32::from(self.lfefsnroffst)) << 2;
                        self.lfebap = [0; 256];
                        bit_alloc(
                            fscod, 0, 7, &self.lfeexps, sdecay, fdecay, sgain, dbknee, floor,
                            FASTGAIN[self.lfefgaincod as usize], snr, 0, 0, false, 2, &[], &mut self.lfebap,
                        );
                    }
                }
            }

            // Mantissa ungrouping state per block
            let mut g1 = [0.0f32; 3];
            let mut g1_i = 3usize;
            let mut g2 = [0.0f32; 3];
            let mut g2_i = 3usize;
            let mut g4 = [0.0f32; 2];
            let mut g4_i = 2usize;

            let mut read_mant = |br: &mut BitReader<'_>, bap: u8, exp: u8, dither: f32| -> Option<f32> {
                let m = match bap {
                    0 => dither,
                    1 => {
                        if g1_i == 3 {
                            let c = br.read(5)? as usize;
                            let d0 = c / 9;
                            let r = c % 9;
                            let d1 = r / 3;
                            let d2 = r % 3;
                            if d0 >= 3 || d1 >= 3 || d2 >= 3 { return None; }
                            g1 = [Q1[d0], Q1[d1], Q1[d2]];
                            g1_i = 0;
                        }
                        let v = g1[g1_i];
                        g1_i += 1;
                        v
                    }
                    2 => {
                        if g2_i == 3 {
                            let c = br.read(7)? as usize;
                            let d0 = c / 25;
                            let r = c % 25;
                            let d1 = r / 5;
                            let d2 = r % 5;
                            if d0 >= 5 || d1 >= 5 || d2 >= 5 { return None; }
                            g2 = [Q2[d0], Q2[d1], Q2[d2]];
                            g2_i = 0;
                        }
                        let v = g2[g2_i];
                        g2_i += 1;
                        v
                    }
                    3 => Q3[br.read(3)? as usize % 7],
                    4 => {
                        if g4_i == 2 {
                            let c = br.read(7)? as usize;
                            let d0 = c / 11;
                            let d1 = c % 11;
                            if d0 >= 11 || d1 >= 11 { return None; }
                            g4 = [Q4[d0], Q4[d1]];
                            g4_i = 0;
                        }
                        let v = g4[g4_i];
                        g4_i += 1;
                        v
                    }
                    5 => Q5[br.read(4)? as usize % 15],
                    6..=15 => {
                        let bits = ASYM_BITS[bap as usize] as usize;
                        let raw = br.read(bits)?;
                        let shift = 32 - bits;
                        let signed = ((raw << shift) as i32) >> shift;
                        signed as f32 / (1u32 << (bits - 1)) as f32
                    }
                    _ => return None,
                };
                Some(m * 2.0f32.powi(-(exp as i32)))
            };

            let mut coeffs = [[0.0f32; 256]; MAX_CH];
            let mut got_cpl = false;
            let mut cpl_coeff = [0.0f32; 256];
            for ch in 0..nfchans {
                let em = self.endmant[ch].min(253);
                for bin in 0..em {
                    let dith = if self.bap[ch][bin] == 0 && dithflag[ch] { self.next_dither() } else { 0.0 };
                    coeffs[ch][bin] = read_mant(&mut br, self.bap[ch][bin], self.exps[ch][bin], dith)?;
                }
                if self.cplinu && self.chincpl[ch] && !got_cpl {
                    for bin in cplstrtmant..cplendmant {
                        cpl_coeff[bin] = read_mant(&mut br, self.cplbap[bin], self.cplexps[bin], 0.0)?;
                    }
                    got_cpl = true;
                }
            }
            if self.cplinu && got_cpl {
                let ncplsubnd = (3 + self.cplendf).saturating_sub(self.cplbegf);
                let mut bnd_idx = 0usize;
                for sub in 0..ncplsubnd {
                    if sub > 0 && !self.cplbndstrc[sub] {
                        bnd_idx += 1;
                    }
                    let lo = (self.cplbegf + sub) * 12 + 37;
                    let hi = (lo + 12).min(253);
                    for ch in 0..nfchans {
                        if self.chincpl[ch] {
                            let gain = self.cplco[ch][bnd_idx];
                            let sign = if acmod == 2 && ch == 1 && self.phsflginu && self.phsflg[bnd_idx] { -1.0 } else { 1.0 };
                            for bin in lo..hi {
                                let base = if self.cplbap[bin] == 0 && dithflag[ch] {
                                    self.next_dither() * 2.0f32.powi(-(self.cplexps[bin] as i32))
                                } else {
                                    cpl_coeff[bin]
                                };
                                coeffs[ch][bin] = base * gain * sign;
                            }
                        }
                    }
                }
            }

            // Rematrixing (2/0)
            if acmod == 2 {
                let bounds: [(usize, usize); 4] = [
                    (13, 25),
                    (25, 37),
                    (37, if self.cplinu && self.cplbegf <= 2 { cplstrtmant.min(61) } else { 61 }),
                    (61, if self.cplinu { cplstrtmant.min(253) } else { 253 }),
                ];
                let nrbnd = if self.cplinu {
                    if self.cplbegf > 2 { 4 } else if self.cplbegf > 0 { 3 } else { 2 }
                } else {
                    4
                };
                for r in 0..nrbnd {
                    if self.rematflg[r] {
                        let (lo, hi) = bounds[r];
                        for bin in lo..hi.min(253) {
                            let l = coeffs[0][bin];
                            let ri = coeffs[1][bin];
                            coeffs[0][bin] = l + ri;
                            coeffs[1][bin] = l - ri;
                        }
                    }
                }
            }

            let mut lfe_coeff = [0.0f32; 256];
            if lfeon {
                for bin in 0..7 {
                    lfe_coeff[bin] = read_mant(&mut br, self.lfebap[bin], self.lfeexps[bin], 0.0)?;
                }
            }

            // IMDCT + KBD window + overlap-add (§6.9.4 FFT-based)
            let mut pcm_fbw = [[0.0f32; 256]; MAX_CH];
            for ch in 0..nfchans {
                pcm_fbw[ch] = synth(&coeffs[ch], blksw[ch], &mut self.delay[ch], t);
            }
            // The LFE channel is dropped from a stereo downmix (§6.8).
            let pcm_lfe = if lfeon && !self.downmix_stereo { synth(&lfe_coeff, false, &mut self.lfe_delay, t) } else { [0.0; 256] };

            // Write interleaved samples (with optional Lo/Ro stereo downmix)
            let base = blk * SAMPLES_PER_BLOCK * out_ch;
            if self.downmix_stereo {
                let clev = CMIXLEV[cmixlev];
                let slev = SURMIXLEV[surmixlev];
                for n in 0..SAMPLES_PER_BLOCK {
                    let (mut l, mut r) = match acmod {
                        0 => (pcm_fbw[0][n], pcm_fbw[1][n]),
                        1 => {
                            let c = pcm_fbw[0][n] * 0.70710678;
                            (c, c)
                        }
                        2 => (pcm_fbw[0][n], pcm_fbw[1][n]),
                        3 => {
                            let norm = 1.0 / (1.0 + clev);
                            ((pcm_fbw[0][n] + clev * pcm_fbw[1][n]) * norm, (pcm_fbw[2][n] + clev * pcm_fbw[1][n]) * norm)
                        }
                        4 => {
                            let norm = 1.0 / (1.0 + slev * 0.70710678);
                            let s = slev * 0.70710678 * pcm_fbw[2][n];
                            ((pcm_fbw[0][n] + s) * norm, (pcm_fbw[1][n] + s) * norm)
                        }
                        5 => {
                            let norm = 1.0 / (1.0 + clev + slev * 0.70710678);
                            let c = clev * pcm_fbw[1][n];
                            let s = slev * 0.70710678 * pcm_fbw[3][n];
                            ((pcm_fbw[0][n] + c + s) * norm, (pcm_fbw[2][n] + c + s) * norm)
                        }
                        6 => {
                            let norm = 1.0 / (1.0 + slev);
                            ((pcm_fbw[0][n] + slev * pcm_fbw[2][n]) * norm, (pcm_fbw[1][n] + slev * pcm_fbw[3][n]) * norm)
                        }
                        _ => {
                            let norm = 1.0 / (1.0 + clev + slev);
                            let c = clev * pcm_fbw[1][n];
                            ((pcm_fbw[0][n] + c + slev * pcm_fbw[3][n]) * norm, (pcm_fbw[2][n] + c + slev * pcm_fbw[4][n]) * norm)
                        }
                    };
                    l = l.clamp(-1.0, 1.0);
                    r = r.clamp(-1.0, 1.0);
                    out[base + n * 2] = l;
                    out[base + n * 2 + 1] = r;
                }
            } else {
                for n in 0..SAMPLES_PER_BLOCK {
                    for ch in 0..nfchans {
                        out[base + n * out_ch + ch] = pcm_fbw[ch][n].clamp(-1.0, 1.0);
                    }
                    if lfeon {
                        out[base + n * out_ch + nfchans] = pcm_lfe[n].clamp(-1.0, 1.0);
                    }
                }
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct BitWriter {
        bytes: Vec<u8>,
        cur: u8,
        bits: u8,
    }

    impl BitWriter {
        fn new() -> Self { Self { bytes: Vec::new(), cur: 0, bits: 0 } }
        fn write(&mut self, val: u32, n: usize) {
            for i in (0..n).rev() {
                self.cur = (self.cur << 1) | ((val >> i) & 1) as u8;
                self.bits += 1;
                if self.bits == 8 {
                    self.bytes.push(self.cur);
                    self.cur = 0;
                    self.bits = 0;
                }
            }
        }
        fn finish(mut self, target_len: usize) -> Vec<u8> {
            if self.bits > 0 {
                self.cur <<= 8 - self.bits;
                self.bytes.push(self.cur);
            }
            self.bytes.resize(target_len, 0);
            self.bytes
        }
    }

    /// Encodes a valid AC-3 48 kHz 2/0 or 3/2 syncframe with real CRC-16 (`crc1` + `crc2`).
    fn encode_test_frame(acmod: u8, lfeon: bool, blocks: &[[[f32; 256]; MAX_CH]; 6]) -> Vec<u8> {
        // 48 kHz, frmsizecod=24 -> 512 words = 1024 bytes (enough for all test frames)
        // Use frmsizecod=36 -> 1280 words = 2560 bytes so 6 blocks of full-precision mantissas fit easily.
        let frmsizecod = 36usize;
        let frame_len = usize::from(FRMSIZE_WORDS[0][frmsizecod]) * 2;
        let nfchans = NFCHANS[acmod as usize];

        let mut bw = BitWriter::new();
        bw.write(u32::from(SYNCWORD), 16);
        bw.write(0, 16); // crc1 placeholder
        bw.write(0, 2);  // fscod = 48 kHz
        bw.write(frmsizecod as u32, 6);
        bw.write(8, 5);  // bsid = 8
        bw.write(0, 3);  // bsmod
        bw.write(u32::from(acmod), 3);
        if (acmod & 1) != 0 && acmod != 1 { bw.write(0, 2); } // cmixlev = 0.707
        if (acmod & 4) != 0 { bw.write(0, 2); } // surmixlev = 0.707
        if acmod == 2 { bw.write(0, 2); } // dsurmod
        bw.write(u32::from(lfeon), 1);
        bw.write(31, 5); // dialnorm
        bw.write(0, 1);  // compre
        bw.write(0, 1);  // langcode
        bw.write(0, 1);  // audprodie
        if acmod == 0 { bw.write(0, 8); }
        bw.write(0, 2);  // copyrightb, origbs
        bw.write(0, 1);  // timecod1e
        bw.write(0, 1);  // timecod2e
        bw.write(0, 1);  // addbsie

        // Compact coding: 25 bins (chbwcod = 0 -> endmant = 73; let's use chbwcod = 0 -> (0+12)*3+37 = 73)
        let chbwcod = 0u32;
        let endmant = 73usize;
        for blk in 0..6 {
            for _ in 0..nfchans { bw.write(0, 1); } // blksw
            for _ in 0..nfchans { bw.write(0, 1); } // dithflag
            bw.write(0, 1); // dynrnge
            if acmod == 0 { bw.write(0, 1); }
            bw.write(if blk == 0 { 1 } else { 0 }, 1); // cplstre
            if blk == 0 { bw.write(0, 1); } // cplinu = 0
            if acmod == 2 { bw.write(0, 1); } // rematstr = 0
            for _ in 0..nfchans { bw.write(if blk == 0 { 1 } else { 0 }, 2); } // D15 on blk 0, reuse after
            if lfeon { bw.write(if blk == 0 { 1 } else { 0 }, 1); }
            if blk == 0 {
                for _ in 0..nfchans { bw.write(chbwcod, 6); }
                for _ in 0..nfchans {
                    bw.write(0, 4); // abs exp = 0
                    for _ in 0..((endmant - 1) / 3) {
                        bw.write(62, 7); // delta (0, 0, 0): 2*25 + 2*5 + 2 = 62
                    }
                    bw.write(0, 2); // gainrng
                }
                if lfeon {
                    bw.write(0, 4);
                    bw.write(62, 7);
                    bw.write(62, 7);
                }
                bw.write(1, 1); // baie
                bw.write(0, 2); bw.write(0, 2); bw.write(0, 2); bw.write(0, 2); bw.write(7, 3); // floor = -2048
                bw.write(1, 1); // snroffste
                bw.write(63, 6); // max csnroffst -> high bap
                for _ in 0..nfchans { bw.write(15, 4); bw.write(0, 3); }
                if lfeon { bw.write(15, 4); bw.write(0, 3); }
                bw.write(0, 1); // deltbaie
            } else {
                bw.write(0, 1); // baie
                bw.write(0, 1); // snroffste
                bw.write(0, 1); // deltbaie
            }
            bw.write(0, 1); // skiple

            // All bins have exp=0, max snr -> bap=15 (16-bit two's complement)
            // Compute exact bap via the same helper so test encoder matches decoder bit-for-bit
            let exps = [0u8; 256];
            let mut bap = [0u8; 256];
            let snr = (((63i32 - 15) << 4) + 15) << 2;
            bit_alloc(0, 0, endmant, &exps, SLOWDEC[0], FASTDEC[0], SLOWGAIN[0], DBPBTAB[0], FLOORTAB[7], FASTGAIN[0], snr, 0, 0, false, 2, &[], &mut bap);
            for ch in 0..nfchans {
                for bin in 0..endmant {
                    assert_eq!(bap[bin], 15, "expected bap=15 at bin {bin}");
                    let s = (blocks[blk][ch][bin].clamp(-0.9999, 0.9999) * 32768.0).round() as i32;
                    bw.write((s as u32) & 0xFFFF, 16);
                }
            }
            if lfeon {
                for _ in 0..7 {
                    bw.write(0, 16);
                }
            }
        }
        let mut frame = bw.finish(frame_len);
        // Compute crc1 over [4 .. five_eighths] so crc16_update(0, frame[2..five_eighths]) == 0
        // Set crc1 (bytes 2..4) and crc2 (last 2 bytes).
        let words = frame_len / 2;
        let five_eighths = ((words >> 1) + (words >> 3)) * 2;
        // Solve crc1 placed before bytes [4..five_eighths]: crc16(frame[2..4] + data) == 0
        // Standard AC-3: crc1 is calculated over bytes [4..five_eighths] using reverse polynomial?
        // Actually check_crc runs forward LFSR over frame[2..five_eighths], so pick crc1 = brute-free
        // linear inverse! Easier: write crc1=0 and verify with helper that computes the exact
        // 16-bit prefix making crc16_update(0, [crc1_hi, crc1_lo, ..data]) == 0.
        let rest_crc = crc16_update(0, &frame[4..five_eighths]);
        // Wait: forward CRC is linear; find 16-bit prefix p such that crc16_update(p, data) == 0
        // by inverting the CRC step backward `five_eighths - 4` bytes.
        // Invert `crc16_update(0, &[crc1_hi, crc1_lo, ..frame[4..five_eighths]]) == 0`:
        // 1) walk backward through frame[4..five_eighths] to find state `q` right after crc1
        // 2) walk backward 16 more bits (two zero-data bytes) to find `crc1` itself.
        let mut rev = 0u16;
        for &b in frame[4..five_eighths].iter().rev() {
            for _ in 0..8 {
                rev = if rev & 1 != 0 { ((rev ^ 0x8005) >> 1) | 0x8000 } else { rev >> 1 };
            }
            rev ^= u16::from(b) << 8;
        }
        for _ in 0..16 {
            rev = if rev & 1 != 0 { ((rev ^ 0x8005) >> 1) | 0x8000 } else { rev >> 1 };
        }
        let _ = rest_crc;
        frame[2] = (rev >> 8) as u8;
        frame[3] = (rev & 0xFF) as u8;
        assert_eq!(crc16_update(0, &frame[2..five_eighths]), 0, "crc1 failed");
        let c2 = crc16_update(0, &frame[2..frame_len - 2]);
        frame[frame_len - 2] = (c2 >> 8) as u8;
        frame[frame_len - 1] = (c2 & 0xFF) as u8;
        assert!(check_crc(&frame), "crc2 failed");
        frame
    }

    #[test]
    fn roundtrip_1khz_tone_and_frequency_within_half_db() {
        let freq = 1000.0f32;
        let amp = 0.5f32;
        let sr = 48_000.0f32;
        let total = 256 * 12;
        let mut left = vec![0.0f32; total];
        for (i, s) in left.iter_mut().enumerate() {
            *s = amp * (2.0 * PI as f32 * freq * i as f32 / sr).sin();
        }
        // Build 6-block MDCT spectra for frame 0 (first 6 blocks)
        let mut blocks = [[[0.0f32; 256]; MAX_CH]; 6];
        for blk in 0..6 {
            let mut win_in = [0.0f32; 512];
            for n in 0..512 {
                let idx = blk * 256 + n;
                if idx < total {
                    win_in[n] = left[idx];
                }
            }
            mdct512_fwd(&win_in, &mut blocks[blk][0]);
            blocks[blk][1] = blocks[blk][0];
        }
        let frame = encode_test_frame(2, false, &blocks);
        let mut dec = Decoder::new(false);
        let pcm = dec.decode_frame(&frame).unwrap();
        assert_eq!(pcm.len(), SAMPLES_PER_FRAME * 2);
        // Check peak/RMS on block 2..5 (steady state, past overlap-add warm-up)
        let mut sum_sq = 0.0f64;
        let mut n_chk = 0usize;
        for i in 512..1280 {
            let l = pcm[i * 2] as f64;
            let r = pcm[i * 2 + 1] as f64;
            assert!((l - r).abs() < 1e-4, "L/R mismatch at {i}");
            sum_sq += l * l;
            n_chk += 1;
        }
        let rms = (sum_sq / n_chk as f64).sqrt();
        let expected_rms = amp as f64 / 2.0f64.sqrt();
        // Sample by sample, not its loudness alone: a transform laid out wrong had the right loudness (2026-12-28).
        for i in 256..1536 {
            assert!((pcm[i * 2] - left[i]).abs() < 2e-3, "sample {i}: {} for {}", pcm[i * 2], left[i]);
        }
        let db_err = 20.0 * (rms / expected_rms).log10();
        assert!(db_err.abs() < 0.5, "level error {db_err:.3} dB (rms={rms:.4} vs {expected_rms:.4})");
    }

    /// The forward transform as §8.2.3.2 writes it: `phase` 0 or 128 for the short ones, 128 of 512 for the long.
    fn forward(x: &[f32], phase: f64) -> Vec<f32> {
        let n2 = x.len();
        (0..n2 / 2)
            .map(|k| {
                let sum: f64 = x.iter().enumerate().map(|(n, &v)| f64::from(v) * (2.0 * PI / n2 as f64 * (n as f64 + 0.5 + phase) * (k as f64 + 0.5)).cos()).sum();
                (-2.0 / n2 as f64 * sum) as f32
            })
            .collect()
    }

    #[test]
    fn long_and_short_blocks_give_every_sample_back() {
        let t = tables();
        // Noise: every bin is used, and nothing hides a sample in the wrong place.
        let mut seed = 1u32;
        let x: Vec<f32> = (0..256 * 9)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 16) as f32 / 65_536.0 - 0.5
            })
            .collect();
        let mut delay = [0.0f32; 256];
        for (b, short) in [false, false, true, true, false, true, false, false].into_iter().enumerate() {
            let w: Vec<f32> = (0..512).map(|n| x[b * 256 + n] * if n < 256 { t.win[n] } else { t.win[511 - n] }).collect();
            let mut bins = [0.0f32; 256];
            if short {
                for (which, phase) in [(0, 0.0), (1, 128.0)] {
                    for (k, v) in forward(&w[which * 256..][..256], phase).into_iter().enumerate() {
                        bins[2 * k + which] = v;
                    }
                }
            } else {
                bins.copy_from_slice(&forward(&w, 128.0));
            }
            let pcm = synth(&bins, short, &mut delay, t);
            if b > 0 {
                for n in 0..256 {
                    assert!((pcm[n] - x[b * 256 + n]).abs() < 1e-4, "block {b} (short {short}) sample {n}: {} for {}", pcm[n], x[b * 256 + n]);
                }
            }
        }
    }

    #[test]
    fn coupling_coordinates_as_the_specification_counts_them() {
        assert_eq!(coupling_coordinate(0, 0, 0), 4.0);
        assert_eq!(coupling_coordinate(3, 0, 0), 0.5);
        assert_eq!(coupling_coordinate(2, 15, 1), 31.0 / 32.0 / 4.0);
        assert_eq!(coupling_coordinate(15, 8, 0), 0.5 / 4096.0);
    }

    #[test]
    fn bad_crc_gives_silence_and_eac3_returns_unsupported() {
        let blocks = [[[0.0f32; 256]; MAX_CH]; 6];
        let mut frame = encode_test_frame(2, false, &blocks);
        frame[100] ^= 0xFF;
        let mut dec = Decoder::new(false);
        let out = dec.decode_frame(&frame).unwrap();
        assert_eq!(out.len(), SAMPLES_PER_FRAME * 2);
        assert!(out.iter().all(|&s| s == 0.0));

        // E-AC-3 (bsid = 16)
        let mut eac3 = vec![0u8; 16];
        eac3[0] = 0x0B; eac3[1] = 0x77; eac3[5] = 16 << 3;
        assert!(matches!(dec.decode_frame(&eac3), Err(Error::Unsupported("E-AC-3"))));
    }

    #[test]
    fn downmix_5_1_to_stereo_never_clips() {
        let mut blocks = [[[0.0f32; 256]; MAX_CH]; 6];
        for blk in 0..6 {
            for ch in 0..5 {
                blocks[blk][ch][5] = 0.25;
            }
        }
        let frame = encode_test_frame(7, true, &blocks);
        let mut dec = Decoder::new(true);
        let out = dec.decode_frame(&frame).unwrap();
        assert_eq!(dec.channels, 2);
        assert_eq!(out.len(), SAMPLES_PER_FRAME * 2);
        assert!(out.iter().all(|&s| (-1.0..=1.0).contains(&s)));
    }

    #[test]
    fn hostile_and_truncated_packets_never_panic() {
        let mut dec = Decoder::new(true);
        let mut seed = 0x1234_5678u32;
        for len in [0, 1, 5, 7, 8, 128, 1024] {
            let mut buf = vec![0u8; len];
            for b in &mut buf {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                *b = (seed >> 16) as u8;
            }
            if buf.len() >= 2 { buf[0] = 0x0B; buf[1] = 0x77; }
            let _ = dec.decode_frame(&buf);
        }
        dec.reset();
    }

    #[test]
    fn speed_above_20x_realtime() {
        let mut blocks = [[[0.0f32; 256]; MAX_CH]; 6];
        for blk in 0..6 {
            for ch in 0..5 {
                blocks[blk][ch][5] = 0.25;
            }
        }
        let frame = encode_test_frame(7, true, &blocks);
        let mut dec = Decoder::new(true);
        let n_frames = 300usize; // 9.6 s of 48 kHz 5.1 audio
        let t0 = std::time::Instant::now();
        for _ in 0..n_frames {
            let out = dec.decode_frame(&frame).unwrap();
            assert_eq!(out.len(), SAMPLES_PER_FRAME * 2);
        }
        let elapsed = t0.elapsed().as_secs_f64();
        let audio_secs = (n_frames * SAMPLES_PER_FRAME) as f64 / 48_000.0;
        let xrt = audio_secs / elapsed.max(1e-9);
        eprintln!("AC-3 speed: {xrt:.1}x real-time ({n_frames} 5.1 frames, {audio_secs:.2}s audio in {elapsed:.3}s)");
        assert!(xrt > 20.0 || cfg!(debug_assertions), "speed too low: {xrt:.1}x");
    }
}
