//! AAC-LC, read from ISO/IEC 14496-3 (subpart 4, General Audio) and 13818-7, the parts they
//! share: the AudioSpecificConfig (1.6.2.1) with its GASpecificConfig and program config element,
//! the ADTS header (13818-7 6.2, 14496-3 1.A.2), and the raw data block (4.4.2) with every element
//! AAC-LC has: single channel, channel pair (a common window, M/S), LFE, data stream, program
//! config, fill (its extension payloads stepped over whole: SBR and PS, so HE-AAC's core plays at
//! the core's rate) and the coupling channel (read past, its sound not mixed in). Inside a
//! channel: ICS info (window sequence, shape, grouping), section data, scale factors (with
//! intensity positions and noise energies), pulse data, TNS for long and short windows, spectral
//! data with the eleven codebooks and their escapes, inverse quantization, M/S and intensity
//! stereo, perceptual noise substitution, and the filterbank (IMDCT 2048 and 256 through a
//! quarter-size complex FFT, sine and Kaiser-Bessel-derived windows, the shape of each half by the
//! block it overlaps, long, start, eight short and stop sequences, overlap-add).
//!
//! [`Decoder`] decodes access units (raw data blocks) after an AudioSpecificConfig, as an MP4
//! file gives them; [`crate::adts`] reads `.aac` files (ADTS frames) with it. Sound comes out as
//! floats between -1 and 1 (the standard's 16-bit scale divided by 32768), channels interleaved in
//! WAVE's order: mono, stereo, three (front left, right, centre), six (5.1: the LFE silent when
//! there is none) or eight (7.1); see [`Pos`].
//!
//! What it does when things are not as they should be: a block that cannot be read (a codebook
//! that is reserved, a section past the last band, a scale factor out of range, the bits running
//! out) is an error and the filters start again cold; a channel missing from a block plays out what
//! it had and falls silent; elements the channel configuration does not name are decoded and
//! dropped (unless nothing is named, then they are placed by their order); noise is made the same
//! for the same bytes, so a jump gives what playing through gives.

use std::f64::consts::PI;
use std::sync::OnceLock;

use crate::aac_tables::{self as tab, BOOKS};
use crate::Error;

// ---------------------------------------------------------------- bits

/// Bits read from the most significant end; past the end they read as zeros and `over` says so.
#[derive(Clone)]
pub(crate) struct Bits<'a> {
    b: &'a [u8],
    pos: usize,
    end: usize,
}

impl<'a> Bits<'a> {
    pub(crate) fn new(b: &'a [u8]) -> Bits<'a> {
        Bits { b, pos: 0, end: b.len() * 8 }
    }

    /// The next `n` bits (at most 32) without taking them.
    #[inline]
    pub(crate) fn peek(&self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let at = self.pos >> 3;
        let v = match self.b.get(at..at.saturating_add(8)) {
            Some(s) => u64::from_be_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]),
            None => (0..8).fold(0u64, |v, i| v << 8 | self.b.get(at.saturating_add(i)).copied().unwrap_or(0) as u64),
        };
        ((v << (self.pos & 7)) >> (64 - n)) as u32
    }

    #[inline]
    pub(crate) fn skip(&mut self, n: u32) {
        self.pos = self.pos.saturating_add(n as usize);
    }

    #[inline]
    pub(crate) fn read(&mut self, n: u32) -> u32 {
        let v = self.peek(n);
        self.skip(n);
        v
    }

    #[inline]
    pub(crate) fn bit(&mut self) -> bool {
        self.read(1) == 1
    }

    pub(crate) fn over(&self) -> bool {
        self.pos > self.end
    }

    pub(crate) fn pos(&self) -> usize {
        self.pos
    }

    pub(crate) fn set_pos(&mut self, p: usize) {
        self.pos = p;
    }

    pub(crate) fn left(&self) -> usize {
        self.end.saturating_sub(self.pos)
    }

    pub(crate) fn align(&mut self) {
        self.pos = self.pos.saturating_add(7) & !7;
    }

    /// Skips `n` bytes' worth of bits.
    fn skip_bytes(&mut self, n: usize) {
        self.pos = self.pos.saturating_add(n.saturating_mul(8));
    }
}

// ---------------------------------------------------------------- Huffman codes

const LEAF: u32 = 1 << 31;

/// A prefix code read by table: the first `first` bits look up a symbol or a second table.
pub(crate) struct Huff {
    t: Vec<u32>,
    first: u32,
}

impl Huff {
    pub(crate) fn new(codes: &[u32], lens: &[u8], first: u32) -> Huff {
        let mut t = vec![0u32; 1 << first];
        let mut long: Vec<(u32, usize)> = Vec::new();
        for (s, (&c, &l)) in codes.iter().zip(lens).enumerate() {
            let l = l as u32;
            if l <= first {
                let base = (c << (first - l)) as usize;
                for e in &mut t[base..base + (1 << (first - l))] {
                    *e = LEAF | (s as u32) << 8 | l;
                }
            } else {
                long.push((c >> (l - first), s));
            }
        }
        long.sort_unstable();
        let mut i = 0;
        while i < long.len() {
            let p = long[i].0;
            let j = i + long[i..].iter().take_while(|x| x.0 == p).count();
            let bits = long[i..j].iter().map(|&(_, s)| lens[s] as u32 - first).max().unwrap_or(1);
            let base = t.len();
            t.resize(base + (1 << bits), 0);
            t[p as usize] = (base as u32) << 5 | bits;
            for &(_, s) in &long[i..j] {
                let l2 = lens[s] as u32 - first;
                let rest = codes[s] & ((1 << l2) - 1);
                let b0 = base + (rest << (bits - l2)) as usize;
                for e in &mut t[b0..b0 + (1 << (bits - l2))] {
                    *e = LEAF | (s as u32) << 8 | l2;
                }
            }
            i = j;
        }
        Huff { t, first }
    }

    /// The next symbol, or None where no code is.
    #[inline]
    pub(crate) fn decode(&self, b: &mut Bits) -> Option<usize> {
        let e = self.t[b.peek(self.first) as usize];
        if e & LEAF != 0 {
            b.skip(e & 0xFF);
            return Some(((e >> 8) & 0xFFFF) as usize);
        }
        if e == 0 {
            return None;
        }
        b.skip(self.first);
        let bits = e & 31;
        let e2 = self.t[(e >> 5) as usize + b.peek(bits) as usize];
        if e2 & LEAF == 0 {
            return None;
        }
        b.skip(e2 & 0xFF);
        Some(((e2 >> 8) & 0xFFFF) as usize)
    }
}

/// The scale factor code (index 0) and the spectral books 1 to 11.
pub(crate) fn books() -> &'static [Huff] {
    static B: OnceLock<Vec<Huff>> = OnceLock::new();
    B.get_or_init(|| {
        let mut v = vec![Huff::new(&tab::SF_CODES, &tab::SF_LENS, 8)];
        v.extend(BOOKS.iter().map(|b| Huff::new(b.codes, b.lens, 8)));
        v
    })
}

// ---------------------------------------------------------------- the filterbank's tables

/// A complex FFT of a power-of-two size, radix 2.
struct Fft {
    n: usize,
    rev: Vec<u32>,
    /// e^(-2 pi i k / n), k < n / 2.
    w: Vec<(f32, f32)>,
}

impl Fft {
    fn new(n: usize) -> Fft {
        let bits = n.trailing_zeros();
        let rev = (0..n as u32).map(|i| if bits == 0 { 0 } else { i.reverse_bits() >> (32 - bits) }).collect();
        let w = (0..n / 2).map(|k| {
            let a = -2.0 * PI * k as f64 / n as f64;
            (a.cos() as f32, a.sin() as f32)
        });
        Fft { n, rev, w: w.collect() }
    }

    fn run(&self, re: &mut [f32], im: &mut [f32]) {
        let n = self.n;
        for (i, &r) in self.rev.iter().enumerate().take(n) {
            let j = r as usize;
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            for start in (0..n).step_by(len) {
                for k in 0..half {
                    let (wr, wi) = self.w[k * step];
                    let (a, b) = (start + k, start + k + half);
                    let tr = re[b] * wr - im[b] * wi;
                    let ti = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            len *= 2;
        }
    }
}

/// The inverse MDCT of `m` lines to `2m` samples, through a DCT-IV of size `m` done as a complex
/// FFT of size `m / 2` between two twiddles:
/// `c[2p] = Re z[p]`, `c[m - 1 - 2p] = -Im z[p]`, `z = post * FFT(pre * (x[2n] + i x[m - 1 - 2n]))`,
/// both twiddles `e^(-i pi (n + 1/8) / m)`; then `y[n] = c[n + m/2]` for n < m/2, `-c[3m/2 - 1 - n]`
/// to 3m/2, `-c[n - 3m/2]` after (the IMDCT's own symmetries).
struct Mdct {
    m: usize,
    /// The pre-twiddle times the scale (2/N of the standard, and 1/32768 for floats).
    pre: Vec<(f32, f32)>,
    post: Vec<(f32, f32)>,
    fft: Fft,
}

impl Mdct {
    fn new(m: usize) -> Mdct {
        let scale = 1.0 / (m as f64 * 32768.0);
        let tw = |n: usize, s: f64| {
            let a = -PI * (n as f64 + 0.125) / m as f64;
            ((a.cos() * s) as f32, (a.sin() * s) as f32)
        };
        Mdct { m, pre: (0..m / 2).map(|n| tw(n, scale)).collect(), post: (0..m / 2).map(|n| tw(n, 1.0)).collect(), fft: Fft::new(m / 2) }
    }

    /// `x`: m lines; `out`: 2m samples; `re`, `im`, `c`: room for m/2, m/2 and m.
    fn run(&self, x: &[f32], out: &mut [f32], re: &mut [f32], im: &mut [f32], c: &mut [f32]) {
        let m = self.m;
        let h = m / 2;
        for n in 0..h {
            let (a, b) = (x[2 * n], x[m - 1 - 2 * n]);
            let (tc, ts) = self.pre[n];
            re[n] = a * tc - b * ts;
            im[n] = a * ts + b * tc;
        }
        self.fft.run(&mut re[..h], &mut im[..h]);
        for p in 0..h {
            let (tc, ts) = self.post[p];
            c[2 * p] = re[p] * tc - im[p] * ts;
            c[m - 1 - 2 * p] = -(re[p] * ts + im[p] * tc);
        }
        out[..h].copy_from_slice(&c[h..2 * h]);
        for n in h..3 * h {
            out[n] = -c[3 * h - 1 - n];
        }
        for n in 3 * h..2 * m {
            out[n] = -c[n - 3 * h];
        }
    }
}

/// The modified Bessel function of the first kind, order 0, by its series.
pub(crate) fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let q = x * x / 4.0;
    for k in 1..200 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

/// A whole window of `n` samples: sine (`sin(pi (i + 1/2) / n)`), or Kaiser-Bessel-derived with
/// `alpha` (4 long, 6 short): the first half `sqrt(sum_0^i w' / sum_0^(n/2) w')`,
/// `w'(j) = I0(pi alpha sqrt(1 - ((j - n/4) / (n/4))^2))`, the second its mirror.
pub(crate) fn window(n: usize, kbd: bool) -> Vec<f64> {
    if !kbd {
        return (0..n).map(|i| (PI * (i as f64 + 0.5) / n as f64).sin()).collect();
    }
    let alpha = if n >= 2048 { 4.0 } else { 6.0 };
    let q = n as f64 / 4.0;
    let w: Vec<f64> = (0..=n / 2).map(|j| bessel_i0(PI * alpha * (1.0 - ((j as f64 - q) / q).powi(2)).max(0.0).sqrt())).collect();
    let total: f64 = w.iter().sum();
    let mut out = vec![0.0; n];
    let mut run = 0.0;
    for i in 0..n / 2 {
        run += w[i];
        out[i] = (run / total).sqrt();
        out[n - 1 - i] = out[i];
    }
    out
}

struct Tables {
    /// |q|^(4/3).
    pow43: Vec<f32>,
    /// [sine, KBD] for 2048 and for 256 samples.
    long: [Vec<f32>; 2],
    short: [Vec<f32>; 2],
    mdct_long: Mdct,
    mdct_short: Mdct,
}

/// The largest quantized value: 8191 from an escape, and a pulse's 15 on it.
const Q_MOST: usize = 8191 + 15;

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let f = |v: Vec<f64>| v.into_iter().map(|x| x as f32).collect::<Vec<f32>>();
        Tables {
            pow43: (0..=Q_MOST).map(|q| (q as f64).powf(4.0 / 3.0) as f32).collect(),
            long: [f(window(2048, false)), f(window(2048, true))],
            short: [f(window(256, false)), f(window(256, true))],
            mdct_long: Mdct::new(1024),
            mdct_short: Mdct::new(128),
        }
    })
}

// ---------------------------------------------------------------- configuration

/// A program config element (4.4.1.1): the channel elements and where they sit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pce {
    pub object_type: u8,
    pub rate_index: u8,
    /// (is a pair, instance tag), front to back.
    pub front: Vec<(bool, u8)>,
    pub side: Vec<(bool, u8)>,
    pub back: Vec<(bool, u8)>,
    pub lfe: Vec<u8>,
}

fn read_pce(b: &mut Bits) -> Result<Pce, Error> {
    let _tag = b.read(4);
    let object_type = b.read(2) as u8;
    let rate_index = b.read(4) as u8;
    let (nf, ns, nb) = (b.read(4), b.read(4), b.read(4));
    let (nl, na, nc) = (b.read(2), b.read(3), b.read(4));
    if b.bit() {
        b.skip(4); // mono mixdown element
    }
    if b.bit() {
        b.skip(4); // stereo mixdown element
    }
    if b.bit() {
        b.skip(3); // matrix mixdown index, pseudo surround
    }
    let list = |n: u32, b: &mut Bits| -> Vec<(bool, u8)> { (0..n).map(|_| (b.bit(), b.read(4) as u8)).collect() };
    let front = list(nf, b);
    let side = list(ns, b);
    let back = list(nb, b);
    let lfe = (0..nl).map(|_| b.read(4) as u8).collect();
    b.skip(4 * na); // associated data elements
    b.skip(5 * nc); // coupling channel elements
    b.align();
    let comment = b.read(8) as usize;
    b.skip_bytes(comment);
    if b.over() {
        return Err(Error::Short);
    }
    Ok(Pce { object_type, rate_index, front, side, back, lfe })
}

/// What an AudioSpecificConfig (14496-3 1.6.2.1) says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The core's audio object type: 2 is AAC-LC (1, Main, and 4, LTP, are read as LC, and a
    /// frame that uses their prediction is damaged).
    pub object_type: u8,
    /// Samples a second of the core (what comes out).
    pub rate: u32,
    /// The index of the tables for that rate (0 to 12; a rate written out takes the nearest's).
    pub rate_index: u8,
    /// 0: the program config element says; 1 to 7: 14496-3's table 1.19.
    pub channel_config: u8,
    /// SBR (HE-AAC) and PS (HE-AAC v2) signalled: only the core is decoded.
    pub sbr: bool,
    pub ps: bool,
    /// SBR's rate (twice the core's, usually); 0 when not signalled.
    pub sbr_rate: u32,
    pub pce: Option<Pce>,
}

fn object_type(b: &mut Bits) -> u32 {
    let a = b.read(5);
    if a == 31 {
        32 + b.read(6)
    } else {
        a
    }
}

/// A sampling frequency index and, for 15, the rate written after it: (table index, rate).
fn rate_of(b: &mut Bits) -> Result<(u8, u32), Error> {
    let i = b.read(4) as usize;
    match i {
        0..=12 => Ok((i as u8, tab::RATES[i])),
        15 => {
            let r = b.read(24);
            if r == 0 {
                return Err(Error::Bad("AAC: a sampling rate of 0"));
            }
            Ok((tab::rate_index_for(r) as u8, r))
        }
        _ => Err(Error::Bad("AAC: a reserved sampling rate index")),
    }
}

/// Reads an AudioSpecificConfig (as MP4's esds holds it).
pub fn config(asc: &[u8]) -> Result<Config, Error> {
    let mut b = Bits::new(asc);
    let mut ot = object_type(&mut b);
    let (ri, rate) = rate_of(&mut b)?;
    let channel_config = b.read(4) as u8;
    let (mut sbr, mut ps, mut sbr_rate) = (false, false, 0);
    if ot == 5 || ot == 29 {
        sbr = true;
        ps = ot == 29;
        sbr_rate = rate_of(&mut b)?.1;
        ot = object_type(&mut b);
        if ot == 22 {
            b.skip(4);
        }
    }
    if !matches!(ot, 1 | 2 | 4) {
        return Err(Error::Bad("AAC: not AAC-LC (only the LC object type, and Main and LTP without prediction, are read)"));
    }
    if channel_config > 7 {
        return Err(Error::Bad("AAC: a channel configuration past 7"));
    }
    // GASpecificConfig
    if b.bit() {
        return Err(Error::Bad("AAC: 960-sample frames are not read"));
    }
    if b.bit() {
        b.skip(14); // the core coder's delay
    }
    let extension = b.bit();
    let pce = if channel_config == 0 { Some(read_pce(&mut b)?) } else { None };
    if extension {
        b.skip(1); // extensionFlag3
    }
    if b.over() {
        return Err(Error::Short);
    }
    // SBR signalled after the core's config (explicit, backward compatible)
    if !sbr && b.left() >= 16 && b.read(11) == 0x2b7 && object_type(&mut b) == 5 && b.bit() {
        let mut probe = b.clone();
        if let Ok((_, r)) = rate_of(&mut probe) {
            if !probe.over() {
                sbr = true;
                sbr_rate = r;
                if probe.left() >= 12 && probe.read(11) == 0x548 {
                    ps = probe.bit();
                }
            }
        }
    }
    Ok(Config { object_type: ot as u8, rate, rate_index: ri, channel_config, sbr, ps, sbr_rate, pce })
}

/// An ADTS frame's header (13818-7 6.2.1, 14496-3 1.A.2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    /// ID: MPEG-2 AAC (13818-7) rather than MPEG-4.
    pub mpeg2: bool,
    /// A CRC follows (protection_absent is 0).
    pub protected: bool,
    /// 0 Main, 1 LC, 2 SSR, 3 LTP (MPEG-4) or reserved (MPEG-2).
    pub profile: u8,
    pub rate_index: u8,
    pub rate: u32,
    pub channel_config: u8,
    /// The frame's length in bytes, its header included.
    pub len: usize,
    /// Raw data blocks in the frame (1 to 4), each 1024 samples.
    pub blocks: usize,
}

impl Header {
    /// Bytes before the first raw data block: the header, and with a CRC the blocks' places and
    /// the CRC.
    pub fn head_len(&self) -> usize {
        7 + if self.protected { 2 * self.blocks } else { 0 }
    }

    /// Whether `o` is of the same stream (the same kind, profile and rate; the channels may
    /// change).
    pub fn same_stream(&self, o: &Header) -> bool {
        self.mpeg2 == o.mpeg2 && self.profile == o.profile && self.rate_index == o.rate_index
    }

    /// Samples (a channel) the frame holds.
    pub fn samples(&self) -> u64 {
        1024 * self.blocks as u64
    }
}

/// The ADTS header at `at`, if one can be there.
pub fn header(b: &[u8], at: usize) -> Option<Header> {
    let h = b.get(at..at.checked_add(7)?)?;
    // the sync word and layer 00
    if h[0] != 0xFF || h[1] & 0xF6 != 0xF0 {
        return None;
    }
    let rate_index = (h[2] >> 2) & 15;
    if rate_index > 12 {
        return None;
    }
    let len = ((h[3] & 3) as usize) << 11 | (h[4] as usize) << 3 | (h[5] >> 5) as usize;
    let header = Header {
        mpeg2: h[1] & 8 != 0,
        protected: h[1] & 1 == 0,
        profile: h[2] >> 6,
        rate_index,
        rate: tab::RATES[rate_index as usize],
        channel_config: (h[2] & 1) << 2 | h[3] >> 6,
        len,
        blocks: (h[6] & 3) as usize + 1,
    };
    // room for the head, a byte a block (and a block's CRC each, when several)
    let least = header.head_len() + header.blocks + if header.protected && header.blocks > 1 { 2 * header.blocks } else { 0 };
    (len >= least).then_some(header)
}

/// CRC-16 as MPEG audio's (x^16 + x^15 + x^2 + 1, from all ones), over bit ranges of `b`.
pub(crate) fn crc_over(b: &[u8], ranges: &[(usize, usize)]) -> u16 {
    let mut crc = 0xFFFFu16;
    for &(start, len) in ranges {
        for i in start..start + len {
            let bit = (b.get(i / 8).copied().unwrap_or(0) >> (7 - i % 8)) & 1;
            let top = (crc >> 15) as u8 & 1;
            crc <<= 1;
            if top ^ bit == 1 {
                crc ^= 0x8005;
            }
        }
    }
    crc
}

// ---------------------------------------------------------------- channels and where they go

/// A loudspeaker's place. The output holds, in this order (WAVE's), those of its layout: mono is
/// `FC`; stereo `FL FR`; three `FL FR FC`; six `FL FR FC LFE BL BR`; eight adds `SL SR`. A back
/// centre is shared between `BL` and `BR` at -3 dB.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pos {
    FL,
    FR,
    FC,
    Lfe,
    BL,
    BR,
    SL,
    SR,
    BC,
}

const WAVE: [Pos; 8] = [Pos::FL, Pos::FR, Pos::FC, Pos::Lfe, Pos::BL, Pos::BR, Pos::SL, Pos::SR];

/// Channel elements: single, pair, LFE.
const SCE: u8 = 0;
const CPE: u8 = 1;
const LFE: u8 = 2;

/// Where each channel element goes: by its order among its kind (a channel configuration) or by
/// its instance tag (a program config element).
#[derive(Debug, Clone, PartialEq)]
struct Map {
    by_tag: bool,
    list: Vec<(u8, u8, Pos, Pos)>,
}

impl Map {
    /// Channel configurations 1 to 7 (14496-3 table 1.19). In 7 the first pair is the centre
    /// front pair (front left and right here) and the second the outside front pair (the sides).
    fn of_config(c: u8) -> Option<Map> {
        use Pos::*;
        let sce = (SCE, 0, FC, FC);
        let front = (CPE, 0, FL, FR);
        let list = match c {
            1 => vec![sce],
            2 => vec![front],
            3 => vec![sce, front],
            4 => vec![sce, front, (SCE, 1, BC, BC)],
            5 => vec![sce, front, (CPE, 1, BL, BR)],
            6 => vec![sce, front, (CPE, 1, BL, BR), (LFE, 0, Lfe, Lfe)],
            7 => vec![sce, front, (CPE, 1, SL, SR), (CPE, 2, BL, BR), (LFE, 0, Lfe, Lfe)],
            _ => return None,
        };
        Some(Map { by_tag: false, list })
    }

    fn of_pce(p: &Pce) -> Map {
        use Pos::*;
        let mut list = Vec::new();
        let mut pairs = 0;
        for &(cpe, tag) in &p.front {
            if cpe {
                list.push(if pairs == 1 { (CPE, tag, SL, SR) } else { (CPE, tag, FL, FR) });
                pairs += 1;
            } else {
                list.push((SCE, tag, FC, FC));
            }
        }
        // single side channels taken left, right, left...; single back channels the same, but
        // an odd last one is the back centre
        let mut singles = 0;
        for &(cpe, tag) in &p.side {
            list.push(if cpe {
                (CPE, tag, SL, SR)
            } else {
                singles += 1;
                let at = if singles % 2 == 1 { SL } else { SR };
                (SCE, tag, at, at)
            });
        }
        let back_singles = p.back.iter().filter(|e| !e.0).count();
        let mut singles = 0;
        for &(cpe, tag) in &p.back {
            list.push(if cpe {
                (CPE, tag, BL, BR)
            } else {
                singles += 1;
                let at = if back_singles % 2 == 1 && singles == back_singles {
                    BC
                } else if singles % 2 == 1 {
                    BL
                } else {
                    BR
                };
                (SCE, tag, at, at)
            });
        }
        for &tag in &p.lfe {
            list.push((LFE, tag, Lfe, Lfe));
        }
        Map { by_tag: true, list }
    }

    fn find(&self, kind: u8, ord: u8, tag: u8, ch: usize) -> Option<Pos> {
        let key = if self.by_tag { tag } else { ord };
        self.list.iter().find(|e| e.0 == kind && e.1 == key).map(|e| if ch == 0 { e.2 } else { e.3 })
    }

    fn places(&self) -> Vec<Pos> {
        self.list.iter().flat_map(|e| if e.0 == CPE { vec![e.2, e.3] } else { vec![e.2] }).collect()
    }
}

/// Where an element with no configuration to say goes, by its order among its kind.
fn by_order(kind: u8, ord: u8, ch: usize) -> Pos {
    use Pos::*;
    match (kind, ord) {
        (SCE, 0) => FC,
        (SCE, _) => BC,
        (CPE, 1) => [BL, BR][ch.min(1)],
        (CPE, 2) => [SL, SR][ch.min(1)],
        (CPE, _) => [FL, FR][ch.min(1)],
        _ => Lfe,
    }
}

/// The output's places for channels at `places`.
fn layout_of(places: &[Pos]) -> Vec<Pos> {
    use Pos::*;
    let all = |set: &[Pos]| places.iter().all(|p| set.contains(p));
    if places.is_empty() {
        Vec::new()
    } else if all(&[FC]) {
        vec![FC]
    } else if all(&[FL, FR]) {
        vec![FL, FR]
    } else if all(&[FL, FR, FC]) {
        vec![FL, FR, FC]
    } else if places.iter().any(|p| matches!(p, SL | SR)) {
        WAVE.to_vec()
    } else {
        WAVE[..6].to_vec()
    }
}

/// How a channel at `p` goes into `out`: up to two (place, gain).
fn route(p: Pos, out: &[Pos]) -> [(usize, f32); 2] {
    use Pos::*;
    const H: f32 = std::f32::consts::FRAC_1_SQRT_2;
    const NONE: (usize, f32) = (usize::MAX, 0.0);
    let at = |q: Pos| out.iter().position(|x| *x == q).unwrap_or(usize::MAX);
    if let Some(i) = out.iter().position(|x| *x == p) {
        return [(i, 1.0), NONE];
    }
    let has_back = at(BL) != usize::MAX;
    match (p, out.len()) {
        (Lfe, _) => [NONE, NONE],
        (_, 1) => [(0, if matches!(p, FL | FR | BC) { 0.5 } else { 0.5 * H }), NONE],
        (BC, _) if has_back => [(at(BL), H), (at(BR), H)],
        (SL, _) if has_back => [(at(BL), 1.0), NONE],
        (SR, _) if has_back => [(at(BR), 1.0), NONE],
        (FC, _) => [(at(FL), H), (at(FR), H)],
        (BC, _) => [(at(FL), 0.5), (at(FR), 0.5)],
        (BL | SL, _) => [(at(FL), H), NONE],
        (BR | SR, _) => [(at(FR), H), NONE],
        _ => [NONE, NONE],
    }
}

// ---------------------------------------------------------------- one channel's stream

const EIGHT_SHORT: u8 = 2;
const LONG_START: u8 = 1;
const LONG_STOP: u8 = 3;
const NOISE_HCB: u8 = 13;
const INTENSITY_HCB2: u8 = 14;
const INTENSITY_HCB: u8 = 15;

/// ICS info (4.4.2.1): the window sequence and shape, the bands sent, the groups of short windows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Info {
    pub seq: u8,
    pub shape: u8,
    pub max_sfb: usize,
    pub groups: usize,
    pub glen: [usize; 8],
}

impl Info {
    fn short(&self) -> bool {
        self.seq == EIGHT_SHORT
    }
}

fn read_info(b: &mut Bits, ri: usize) -> Result<Info, Error> {
    b.skip(1); // ics_reserved_bit
    let seq = b.read(2) as u8;
    let shape = b.read(1) as u8;
    let mut i = Info { seq, shape, groups: 1, ..Info::default() };
    i.glen[0] = 1;
    if seq == EIGHT_SHORT {
        i.max_sfb = b.read(4) as usize;
        let grouping = b.read(7);
        for k in (0..7).rev() {
            if grouping >> k & 1 == 1 {
                i.glen[i.groups - 1] += 1;
            } else {
                i.glen[i.groups] = 1;
                i.groups += 1;
            }
        }
        if i.max_sfb > tab::SWB_SHORT[ri].len() - 1 {
            return Err(Error::Bad("AAC: more bands than a short window has"));
        }
    } else {
        i.max_sfb = b.read(6) as usize;
        if b.bit() {
            return Err(Error::Bad("AAC: prediction (AAC Main or LTP), not AAC-LC"));
        }
        if i.max_sfb > tab::SWB_LONG[ri].len() - 1 {
            return Err(Error::Bad("AAC: more bands than a long window has"));
        }
    }
    Ok(i)
}

/// A TNS filter: the bands it covers (counted down from the top), its order, its direction and
/// its LPC coefficients a[1..=order] (in f64: a filter whose poles are near the unit circle
/// magnifies a coefficient's rounding many times).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Filt {
    pub length: usize,
    pub order: usize,
    pub down: bool,
    pub lpc: [f64; 13],
}

impl Default for Filt {
    fn default() -> Filt {
        Filt { length: 0, order: 0, down: false, lpc: [0.0; 13] }
    }
}

/// One individual channel stream, read and dequantized.
pub(crate) struct Ics {
    pub info: Info,
    pub gain: i32,
    /// Each band's codebook and scale factor (or intensity position, or noise energy).
    pub cb: [[u8; 64]; 8],
    pub sf: [[i32; 64]; 8],
    pub n_filt: [usize; 8],
    pub filt: [[Filt; 4]; 8],
    q: [i32; 1024],
    /// Pulses added (for the census).
    pub pulses: usize,
    /// The spectrum, eight short windows of 128 one after another, or one long window.
    pub spec: [f32; 1024],
}

impl Default for Ics {
    fn default() -> Ics {
        Ics { info: Info::default(), gain: 0, cb: [[0; 64]; 8], sf: [[0; 64]; 8], n_filt: [0; 8], filt: [[Filt::default(); 4]; 8], q: [0; 1024], pulses: 0, spec: [0.0; 1024] }
    }
}

fn swb(info: &Info, ri: usize) -> &'static [u16] {
    if info.short() {
        tab::SWB_SHORT[ri]
    } else {
        tab::SWB_LONG[ri]
    }
}

/// An escape (4.6.3.3): N ones, a zero, then N + 4 bits; 2^(N+4) plus them.
fn escape(b: &mut Bits) -> Result<i32, Error> {
    let mut n = 0;
    while b.bit() {
        n += 1;
        if n > 8 {
            return Err(Error::Bad("AAC: an escape too long"));
        }
    }
    Ok((1 << (n + 4)) + b.read(n + 4) as i32)
}

/// TNS's LPC coefficients from the transmitted ones (4.6.9.3): each by an arcsine-spaced
/// quantizer of `res` bits, then the step-up from reflection coefficients.
pub(crate) fn tns_lpc(raw: &[i32], res: u32) -> [f64; 33] {
    let half = (1u32 << (res - 1)) as f64;
    let iq = (half - 0.5) / (PI / 2.0);
    let iqm = (half + 0.5) / (PI / 2.0);
    let tmp: Vec<f64> = raw.iter().map(|&c| (c as f64 / if c >= 0 { iq } else { iqm }).sin()).collect();
    let mut a = [0f64; 33];
    a[0] = 1.0;
    for m in 1..=raw.len() {
        let was = a;
        for i in 1..m {
            a[i] = was[i] + tmp[m - 1] * was[m - i];
        }
        a[m] = tmp[m - 1];
    }
    a
}

fn read_tns(b: &mut Bits, ics: &mut Ics) {
    let short = ics.info.short();
    let (windows, nb, lb, ob) = if short { (8, 1, 4, 3) } else { (1, 2, 6, 5) };
    let most = if short { tab::TNS_MAX_ORDER.1 } else { tab::TNS_MAX_ORDER.0 };
    for w in 0..windows {
        let n = b.read(nb) as usize;
        ics.n_filt[w] = n;
        if n == 0 {
            continue;
        }
        let res = b.read(1) + 3;
        for slot in ics.filt[w].iter_mut().take(n) {
            let length = b.read(lb) as usize;
            let order = b.read(ob) as usize;
            let mut filt = Filt { length, order: 0, down: false, lpc: [0.0; 13] };
            if order > 0 {
                filt.down = b.bit();
                let compress = b.read(1);
                let bits = res - compress;
                let mut raw = [0i32; 32];
                for r in raw.iter_mut().take(order) {
                    let v = b.read(bits) as i32;
                    *r = if v >= 1 << (bits - 1) { v - (1 << bits) } else { v };
                }
                // the order used is at most AAC-LC's
                let used = order.min(most);
                let a = tns_lpc(&raw[..used], res);
                filt.order = used;
                filt.lpc[..=used].copy_from_slice(&a[..=used]);
            }
            *slot = filt;
        }
    }
}

/// Reads one individual channel stream (4.4.2.7) and dequantizes its spectrum; with a common
/// window, `common` is its ICS info.
pub(crate) fn read_ics(b: &mut Bits, common: Option<Info>, ri: usize, ics: &mut Ics) -> Result<(), Error> {
    let books = books();
    let t = tables();
    ics.gain = b.read(8) as i32;
    ics.info = match common {
        Some(i) => i,
        None => read_info(b, ri)?,
    };
    let info = ics.info;
    let short = info.short();
    let swb = swb(&info, ri);
    // section data
    let (sbits, esc) = if short { (3, 7) } else { (5, 31) };
    for row in ics.cb.iter_mut().take(info.groups) {
        let mut k = 0;
        while k < info.max_sfb {
            let c = b.read(4) as u8;
            if c == 12 {
                return Err(Error::Bad("AAC: the reserved codebook 12"));
            }
            let mut len = 0usize;
            loop {
                let inc = b.read(sbits) as usize;
                len += inc;
                if inc != esc || b.over() {
                    break;
                }
            }
            if b.over() {
                return Err(Error::Short);
            }
            if k + len > info.max_sfb {
                return Err(Error::Bad("AAC: a section past the last band"));
            }
            row[k..k + len].fill(c);
            k += len;
        }
        row[info.max_sfb..].fill(0);
    }
    // scale factors, intensity positions and noise energies
    let sfh = &books[0];
    let mut sf = ics.gain;
    let mut is = 0;
    let mut noise = ics.gain - 90 - 256;
    let mut first_noise = true;
    for g in 0..info.groups {
        for sfb in 0..info.max_sfb {
            let v = match ics.cb[g][sfb] {
                0 => 0,
                INTENSITY_HCB | INTENSITY_HCB2 => {
                    is += sfh.decode(b).ok_or(Error::Bad("AAC: a scale factor code"))? as i32 - 60;
                    is
                }
                NOISE_HCB => {
                    if first_noise {
                        first_noise = false;
                        noise += b.read(9) as i32;
                    } else {
                        noise += sfh.decode(b).ok_or(Error::Bad("AAC: a scale factor code"))? as i32 - 60;
                    }
                    noise
                }
                _ => {
                    sf += sfh.decode(b).ok_or(Error::Bad("AAC: a scale factor code"))? as i32 - 60;
                    if !(0..=255).contains(&sf) {
                        return Err(Error::Bad("AAC: a scale factor out of range"));
                    }
                    sf
                }
            };
            ics.sf[g][sfb] = v;
        }
    }
    // pulse data
    let mut pulses = [(0usize, 0i32); 4];
    let mut n_pulse = 0;
    let mut pulse_start = 0;
    if b.bit() {
        if short {
            return Err(Error::Bad("AAC: pulse data in short windows"));
        }
        n_pulse = b.read(2) as usize + 1;
        pulse_start = b.read(6) as usize;
        for p in pulses.iter_mut().take(n_pulse) {
            *p = (b.read(5) as usize, b.read(4) as i32);
        }
        if pulse_start >= swb.len() - 1 {
            return Err(Error::Bad("AAC: pulses past the last band"));
        }
    }
    // TNS
    ics.n_filt = [0; 8];
    if b.bit() {
        read_tns(b, ics);
    }
    if b.bit() {
        return Err(Error::Bad("AAC: gain control (AAC SSR), not AAC-LC"));
    }
    if b.over() {
        return Err(Error::Short);
    }
    // spectral data: by group, band, window of the group, line
    ics.q.fill(0);
    let mut win0 = 0;
    for g in 0..info.groups {
        let gl = info.glen[g];
        for sfb in 0..info.max_sfb {
            let c = ics.cb[g][sfb] as usize;
            if c == 0 || c >= NOISE_HCB as usize {
                continue;
            }
            let book = &BOOKS[c - 1];
            let h = &books[c];
            let (lo, hi) = (swb[sfb] as usize, swb[sfb + 1] as usize);
            for w in win0..win0 + gl {
                let base = w * 128;
                let mut k = base + lo;
                while k < base + hi {
                    let s = h.decode(b).ok_or(Error::Bad("AAC: a spectral code"))? as i32;
                    let q = &mut ics.q[k..k + book.dim];
                    if book.unsigned {
                        let m = book.lav + 1;
                        if book.dim == 4 {
                            q.copy_from_slice(&[s / 27, s / 9 % 3, s / 3 % 3, s % 3]);
                        } else {
                            q.copy_from_slice(&[s / m, s % m]);
                        }
                        for v in q.iter_mut() {
                            if *v != 0 && b.bit() {
                                *v = -*v;
                            }
                        }
                        if c == 11 {
                            for v in q.iter_mut() {
                                if v.abs() == 16 {
                                    *v = v.signum() * escape(b)?;
                                }
                            }
                        }
                    } else if book.dim == 4 {
                        q.copy_from_slice(&[s / 27 - 1, s / 9 % 3 - 1, s / 3 % 3 - 1, s % 3 - 1]);
                    } else {
                        q.copy_from_slice(&[s / 9 - 4, s % 9 - 4]);
                    }
                    k += book.dim;
                }
            }
            if b.over() {
                return Err(Error::Short);
            }
        }
        win0 += gl;
    }
    // pulses added to the quantized values
    ics.pulses = n_pulse;
    if n_pulse > 0 {
        let mut k = swb[pulse_start] as usize;
        for &(off, amp) in &pulses[..n_pulse] {
            k += off;
            if k >= 1024 {
                return Err(Error::Bad("AAC: a pulse past the last line"));
            }
            if ics.q[k] > 0 {
                ics.q[k] += amp;
            } else {
                ics.q[k] -= amp;
            }
        }
    }
    // inverse quantization and scaling: sign(q) |q|^(4/3) 2^((sf - 100) / 4)
    ics.spec.fill(0.0);
    let mut win0 = 0;
    for g in 0..info.groups {
        let gl = info.glen[g];
        for sfb in 0..info.max_sfb {
            let c = ics.cb[g][sfb];
            if c == 0 || c >= NOISE_HCB {
                continue;
            }
            let gain = ((ics.sf[g][sfb] - 100) as f32 * 0.25).exp2();
            let (lo, hi) = (swb[sfb] as usize, swb[sfb + 1] as usize);
            for w in win0..win0 + gl {
                for k in w * 128 + lo..w * 128 + hi {
                    let v = ics.q[k];
                    let m = t.pow43[(v.unsigned_abs() as usize).min(Q_MOST)] * gain;
                    ics.spec[k] = if v < 0 { -m } else { m };
                }
            }
        }
        win0 += gl;
    }
    Ok(())
}

/// The noise of one band of one window (perceptual noise substitution): values in -1..1 made from
/// the block's seed, the channel's number in the block, the window and the band, so the same
/// bytes always give the same noise. Not the standard's (it leaves the generator open).
pub(crate) fn noise_values(seed: u32, ch: u32, w: usize, sfb: usize, out: &mut [f32]) {
    let mut s = seed ^ ch.wrapping_mul(0x9E37_79B9) ^ ((w << 8 | sfb) as u32).wrapping_mul(0x85EB_CA6B);
    // spread the bits (MurmurHash3's finalizer)
    s ^= s >> 16;
    s = s.wrapping_mul(0x7FEB_352D);
    s ^= s >> 15;
    s = s.wrapping_mul(0x846C_A68B);
    s ^= s >> 16;
    for v in out {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *v = (s as i32) as f32 * (1.0 / 2_147_483_648.0);
    }
}

/// Noise put in a band: scaled so its energy is 2^(nrg / 2).
fn noise_band(band: &mut [f32], seed: u32, ch: u32, w: usize, sfb: usize, nrg: i32) {
    noise_values(seed, ch, w, sfb, band);
    let e: f64 = band.iter().map(|v| (*v as f64) * (*v as f64)).sum();
    let scale = if e > 0.0 { (2f64.powf(0.25 * nrg as f64) / e.sqrt()) as f32 } else { 0.0 };
    for v in band {
        *v *= scale;
    }
}

/// Every band of every window of `ics`: (group, band, window, first line, end line).
fn each_band(info: &Info, ri: usize, mut f: impl FnMut(usize, usize, usize, usize, usize)) {
    let swb = swb(info, ri);
    let mut win0 = 0;
    for g in 0..info.groups {
        for sfb in 0..info.max_sfb {
            for w in win0..win0 + info.glen[g] {
                f(g, sfb, w, w * 128 + swb[sfb] as usize, w * 128 + swb[sfb + 1] as usize);
            }
        }
        win0 += info.glen[g];
    }
}

/// TNS's filters run over the spectrum (4.6.9.3): all-pole, each over its bands (no higher than
/// TNS's limit for the rate and the bands sent), upward or downward.
pub(crate) fn apply_tns(ics: &mut Ics, ri: usize) {
    let info = ics.info;
    let short = info.short();
    let swb = swb(&info, ri);
    let num_swb = swb.len() - 1;
    let top_band = if short { tab::TNS_MAX_BANDS_SHORT[ri] } else { tab::TNS_MAX_BANDS_LONG[ri] }.min(info.max_sfb);
    let windows = if short { 8 } else { 1 };
    for w in 0..windows {
        let mut bottom = num_swb;
        for f in 0..ics.n_filt[w] {
            let filt = ics.filt[w][f];
            let top = bottom;
            bottom = top.saturating_sub(filt.length);
            if filt.order == 0 {
                continue;
            }
            let (s, e) = (swb[bottom.min(top_band)] as usize, swb[top.min(top_band)] as usize);
            if e <= s {
                continue;
            }
            let band = &mut ics.spec[w * 128 + s..w * 128 + e];
            let mut state = [0f64; 12];
            let ord = filt.order;
            let n = band.len();
            for m in 0..n {
                let i = if filt.down { n - 1 - m } else { m };
                let mut y = band[i] as f64;
                for j in 0..ord {
                    y -= filt.lpc[j + 1] * state[j];
                }
                state.copy_within(0..ord - 1, 1);
                state[0] = y;
                band[i] = y as f32;
            }
        }
    }
}

// ---------------------------------------------------------------- the filterbank

/// A channel's memory between blocks.
struct State {
    /// (element kind, instance tag, channel of the element).
    key: (u8, u8, u8),
    overlap: Box<[f32; 1024]>,
    prev_shape: Option<u8>,
    /// Where it went the last time.
    pos: Option<Pos>,
    fresh: bool,
}

/// Scratch room for the filterbank.
struct Work {
    buf: Vec<f32>,
    short: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
    c: Vec<f32>,
}

impl Work {
    fn new() -> Work {
        Work { buf: vec![0.0; 2048], short: vec![0.0; 256], re: vec![0.0; 512], im: vec![0.0; 512], c: vec![0.0; 1024] }
    }
}

/// The filterbank (4.6.11): the windowed IMDCT of `spec` overlapped with the last block's second
/// half into `out`; the left half of the window has the shape of the block before.
fn filterbank(info: &Info, spec: &[f32], st: &mut State, out: &mut [f32], w: &mut Work) {
    let t = tables();
    let cur = info.shape as usize;
    let prev = st.prev_shape.unwrap_or(info.shape) as usize;
    let (lw_prev, lw_cur) = (&t.long[prev], &t.long[cur]);
    let (sw_prev, sw_cur) = (&t.short[prev], &t.short[cur]);
    let buf = &mut w.buf;
    if info.seq == EIGHT_SHORT {
        buf.fill(0.0);
        for k in 0..8 {
            t.mdct_short.run(&spec[k * 128..k * 128 + 128], &mut w.short, &mut w.re, &mut w.im, &mut w.c);
            let left = if k == 0 { sw_prev } else { sw_cur };
            let at = 448 + 128 * k;
            for n in 0..128 {
                buf[at + n] += w.short[n] * left[n];
            }
            for n in 128..256 {
                buf[at + n] += w.short[n] * sw_cur[n];
            }
        }
    } else {
        t.mdct_long.run(spec, buf, &mut w.re, &mut w.im, &mut w.c);
        match info.seq {
            LONG_START => {
                for n in 0..1024 {
                    buf[n] *= lw_prev[n];
                }
                for n in 1472..1600 {
                    buf[n] *= sw_cur[n - 1472 + 128];
                }
                buf[1600..].fill(0.0);
            }
            LONG_STOP => {
                buf[..448].fill(0.0);
                for n in 448..576 {
                    buf[n] *= sw_prev[n - 448];
                }
                for n in 1024..2048 {
                    buf[n] *= lw_cur[n];
                }
            }
            _ => {
                for n in 0..1024 {
                    buf[n] *= lw_prev[n];
                }
                for n in 1024..2048 {
                    buf[n] *= lw_cur[n];
                }
            }
        }
    }
    for n in 0..1024 {
        out[n] = buf[n] + st.overlap[n];
    }
    st.overlap.copy_from_slice(&buf[1024..]);
    st.prev_shape = Some(info.shape);
}

// ---------------------------------------------------------------- the decoder

/// The most channels one block may hold (a program config element can name 93).
const MOST_CHANNELS: usize = 128;

/// FNV-1a over `b`: the seed of a block's noise.
pub(crate) fn seed_of(b: &[u8]) -> u32 {
    b.iter().fold(0x811C_9DC5u32, |h, &x| (h ^ x as u32).wrapping_mul(0x0100_0193))
}

/// What the blocks decoded so far used: for knowing what a file put to the test.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Census {
    pub blocks: u64,
    /// Channels by window sequence: long, start, eight short, stop.
    pub seq: [u64; 4],
    /// Channels with the KBD window.
    pub kbd: u64,
    /// Bands by codebook (0 to 15).
    pub books: [u64; 16],
    pub pairs_common: u64,
    pub ms_bands: u64,
    pub tns_filters: u64,
    pub pulses: u64,
    pub groups_short: u64,
    pub fill: u64,
    pub sbr: u64,
}

impl Census {
    fn ics(&mut self, ics: &Ics) {
        let i = ics.info;
        self.seq[i.seq as usize] += 1;
        self.kbd += i.shape as u64;
        if i.short() {
            self.groups_short += i.groups as u64;
        }
        for g in 0..i.groups {
            for sfb in 0..i.max_sfb {
                self.books[ics.cb[g][sfb] as usize] += 1;
            }
        }
        let windows = if i.short() { 8 } else { 1 };
        self.tns_filters += ics.n_filt[..windows].iter().sum::<usize>() as u64;
        self.pulses += ics.pulses as u64;
    }
}

/// AAC-LC decoded a block at a time.
pub struct Decoder {
    /// What was used in the blocks decoded.
    pub census: Census,
    /// The rate of what comes out (the core's).
    pub rate: u32,
    ri: usize,
    channel_config: u8,
    pce: Option<Pce>,
    layout: Option<Vec<Pos>>,
    states: Vec<State>,
    ics: Box<[Ics; 2]>,
    work: Work,
    /// Each channel decoded in the block: (kind, order among its kind, tag, channel, state).
    chans: Vec<(u8, u8, u8, usize, usize)>,
    times: Vec<Box<[f32; 1024]>>,
    /// SBR data (HE-AAC) seen in a fill element, or signalled: only the core is decoded.
    pub sbr: bool,
    /// The bit ranges the last block's CRC covers (13818-7's protected parts, as read).
    pub(crate) crc_ranges: Vec<(usize, usize)>,
}

impl Decoder {
    fn with(rate: u32, ri: usize, channel_config: u8, pce: Option<Pce>) -> Decoder {
        let mut d = Decoder {
            rate,
            ri,
            channel_config,
            pce,
            layout: None,
            states: Vec::new(),
            ics: Box::new([Ics::default(), Ics::default()]),
            work: Work::new(),
            chans: Vec::new(),
            times: Vec::new(),
            sbr: false,
            crc_ranges: Vec::new(),
            census: Census::default(),
        };
        if let Some(m) = d.map() {
            let l = layout_of(&m.places());
            if !l.is_empty() {
                d.layout = Some(l);
            }
        }
        d
    }

    /// A decoder for the access units an AudioSpecificConfig describes (MP4's).
    pub fn from_config(asc: &[u8]) -> Result<Decoder, Error> {
        let c = config(asc)?;
        let mut d = Decoder::with(c.rate, c.rate_index as usize, c.channel_config, c.pce);
        d.sbr = c.sbr;
        Ok(d)
    }

    /// A decoder for an ADTS stream whose first frame's header is `h`.
    pub fn from_adts(h: &Header) -> Decoder {
        Decoder::with(h.rate, h.rate_index as usize, h.channel_config, None)
    }

    /// Channels of what comes out; 0 until known (a program config element not yet read).
    pub fn channels(&self) -> u32 {
        self.layout.as_ref().map_or(0, |l| l.len() as u32)
    }

    /// The places of the channels that come out, in their order.
    pub fn layout(&self) -> &[Pos] {
        self.layout.as_deref().unwrap_or(&[])
    }

    /// Channels not known from the first frames (no channel in them): stereo.
    pub(crate) fn force_stereo(&mut self) {
        self.layout = Some(vec![Pos::FL, Pos::FR]);
    }

    /// Forgets the filters' memory (after a jump, or damage).
    pub fn reset(&mut self) {
        self.states.clear();
    }

    /// Follows an ADTS header: its rate (another: the filters start again) and its channel
    /// configuration (the output's channels stay).
    pub(crate) fn follow(&mut self, h: &Header) {
        if h.rate_index as usize != self.ri {
            self.ri = h.rate_index as usize;
            self.rate = h.rate;
            self.states.clear();
        }
        if h.channel_config != self.channel_config {
            self.channel_config = h.channel_config;
            if h.channel_config != 0 {
                self.pce = None;
            }
        }
    }

    fn map(&self) -> Option<Map> {
        match (self.channel_config, &self.pce) {
            (0, Some(p)) => Some(Map::of_pce(p)),
            (0, None) => None,
            (c, _) => Map::of_config(c),
        }
    }

    /// Decodes one access unit (a raw data block, as MP4 holds them): 1024 frames, channels
    /// interleaved; nothing while the channels are not yet known. An error is a block that could
    /// not be read: the filters start again cold.
    pub fn decode(&mut self, au: &[u8]) -> Result<Vec<f32>, Error> {
        let mut out = Vec::new();
        let mut b = Bits::new(au);
        let r = self.block(&mut b, seed_of(au), &mut out);
        if r.is_err() {
            self.reset();
        }
        r.map(|_| out)
    }

    /// Decodes an ADTS frame (all its blocks) into `out`. Whether its CRCs match, by the
    /// standard's protected parts as read here (None: it has none).
    pub(crate) fn decode_adts(&mut self, frame: &[u8], h: &Header, out: &mut Vec<f32>) -> Result<Option<bool>, Error> {
        let r = self.adts_inner(frame, h, out);
        if r.is_err() {
            self.reset();
        }
        r
    }

    fn adts_inner(&mut self, frame: &[u8], h: &Header, out: &mut Vec<f32>) -> Result<Option<bool>, Error> {
        self.follow(h);
        let mut b = Bits::new(frame);
        b.set_pos(56);
        // the noise's seed from the frame's own bytes (not junk after it)
        let seed = seed_of(&frame[..h.len.min(frame.len())]);
        let mut good = true;
        if h.blocks == 1 {
            let crc = if h.protected { Some(b.read(16) as u16) } else { None };
            self.block(&mut b, seed, out)?;
            if let Some(c) = crc {
                let mut ranges = vec![(0, 56)];
                ranges.extend(&self.crc_ranges);
                good = crc_over(frame, &ranges) == c;
            }
        } else {
            if h.protected {
                b.skip(16 * (h.blocks as u32 - 1)); // the blocks' places: each read in turn instead
                let c = b.read(16) as u16;
                good &= crc_over(frame, &[(0, 56 + 16 * (h.blocks - 1))]) == c;
            }
            for i in 0..h.blocks {
                self.block(&mut b, seed ^ (i as u32).wrapping_mul(0x2545_F491), out)?;
                if h.protected {
                    let c = b.read(16) as u16;
                    good &= crc_over(frame, &self.crc_ranges) == c;
                }
            }
        }
        if b.over() {
            return Err(Error::Bad("AAC: a block longer than its frame"));
        }
        Ok(h.protected.then_some(good))
    }

    fn state(&mut self, key: (u8, u8, u8)) -> usize {
        if let Some(i) = self.states.iter().position(|s| s.key == key) {
            return i;
        }
        self.states.push(State { key, overlap: Box::new([0.0; 1024]), prev_shape: None, pos: None, fresh: false });
        self.states.len() - 1
    }

    /// The filterbank of channel `ch` of the element just read (its ICS in `self.ics[ch]`), its
    /// sound kept for the mixing.
    fn finish(&mut self, kind: u8, ord: u8, tag: u8, ch: usize) -> Result<(), Error> {
        if self.chans.len() >= MOST_CHANNELS {
            return Err(Error::Bad("AAC: too many channels in a block"));
        }
        let s = self.state((kind, tag, ch as u8));
        let n = self.chans.len();
        if self.times.len() <= n {
            self.times.push(Box::new([0.0; 1024]));
        }
        self.census.ics(&self.ics[ch]);
        apply_tns(&mut self.ics[ch], self.ri);
        let st = &mut self.states[s];
        st.fresh = true;
        filterbank(&self.ics[ch].info, &self.ics[ch].spec, st, &mut self.times[n][..], &mut self.work);
        self.chans.push((kind, ord, tag, ch, s));
        Ok(())
    }

    /// PNS in channel `ch`: noise in its noise bands; with `pair`, a right channel whose left is
    /// noise in the same band with M/S on takes the left's noise (14496-3 4.6.13.3).
    fn pns(&mut self, ch: usize, ch_no: u32, seed: u32, pair: Option<&[[bool; 64]; 8]>) {
        let ri = self.ri;
        let (l, r) = self.ics.split_at_mut(1);
        let (me, left) = if ch == 0 { (&mut l[0], None) } else { (&mut r[0], Some(&l[0])) };
        let info = me.info;
        let mut jobs: Vec<(usize, usize, usize, usize, usize)> = Vec::new();
        each_band(&info, ri, |g, sfb, w, lo, hi| {
            if me.cb[g][sfb] == NOISE_HCB {
                jobs.push((g, sfb, w, lo, hi));
            }
        });
        for (g, sfb, w, lo, hi) in jobs {
            let nrg = me.sf[g][sfb];
            match (left, pair) {
                (Some(left), Some(ms)) if ms[g][sfb] && left.cb[g][sfb] == NOISE_HCB => {
                    let k = (0.25 * (nrg - left.sf[g][sfb]) as f32).exp2();
                    for i in lo..hi {
                        me.spec[i] = left.spec[i] * k;
                    }
                }
                _ => noise_band(&mut me.spec[lo..hi], seed, ch_no, w, sfb, nrg),
            }
        }
    }

    /// One raw data block (4.4.2.1): its elements decoded and mixed into `out`.
    fn block(&mut self, b: &mut Bits, seed: u32, out: &mut Vec<f32>) -> Result<(), Error> {
        let ri = self.ri;
        self.chans.clear();
        self.crc_ranges.clear();
        for s in &mut self.states {
            s.fresh = false;
        }
        let mut ord = [0u8; 3];
        let mut ch_no = 0u32;
        loop {
            let id = b.read(3);
            if b.over() {
                return Err(Error::Short);
            }
            let start = b.pos();
            match id {
                // single channel, LFE
                0 | 3 => {
                    let kind = if id == 0 { SCE } else { LFE };
                    let tag = b.read(4) as u8;
                    read_ics(b, None, ri, &mut self.ics[0])?;
                    self.crc_ranges.push((start, (b.pos() - start).min(192)));
                    self.pns(0, ch_no, seed, None);
                    ch_no += 1;
                    let o = ord[kind as usize];
                    ord[kind as usize] = o.saturating_add(1);
                    self.finish(kind, o, tag, 0)?;
                }
                // channel pair
                1 => {
                    let tag = b.read(4) as u8;
                    let common = b.bit();
                    let mut ms = [[false; 64]; 8];
                    let mut ms_mask = 0;
                    let info = if common {
                        let info = read_info(b, ri)?;
                        ms_mask = b.read(2);
                        match ms_mask {
                            1 => {
                                for row in ms.iter_mut().take(info.groups) {
                                    for m in row.iter_mut().take(info.max_sfb) {
                                        *m = b.bit();
                                    }
                                }
                            }
                            2 => ms = [[true; 64]; 8],
                            3 => return Err(Error::Bad("AAC: the reserved M/S mask 3")),
                            _ => {}
                        }
                        Some(info)
                    } else {
                        None
                    };
                    read_ics(b, info, ri, &mut self.ics[0])?;
                    let second = b.pos();
                    read_ics(b, info, ri, &mut self.ics[1])?;
                    self.crc_ranges.push((start, (second - start).min(192)));
                    self.crc_ranges.push((second, (b.pos() - second).min(128)));
                    if common {
                        self.census.pairs_common += 1;
                        self.census.ms_bands += ms.iter().take(info.map_or(0, |i| i.groups)).map(|r| r.iter().take(info.map_or(0, |i| i.max_sfb)).filter(|m| **m).count() as u64).sum::<u64>();
                        self.stereo(&ms, ms_mask, ch_no, seed);
                    } else {
                        self.pns(0, ch_no, seed, None);
                        self.pns(1, ch_no + 1, seed, None);
                    }
                    ch_no += 2;
                    let o = ord[CPE as usize];
                    ord[CPE as usize] = o.saturating_add(1);
                    self.finish(CPE, o, tag, 0)?;
                    self.finish(CPE, o, tag, 1)?;
                }
                // coupling channel: read past, not mixed in
                2 => {
                    b.skip(4);
                    let ind_sw = b.bit();
                    let n = b.read(3);
                    let mut lists = 0;
                    for _ in 0..=n {
                        lists += 1;
                        let cpe = b.bit();
                        b.skip(4);
                        if cpe {
                            let (l, r) = (b.bit(), b.bit());
                            if l && r {
                                lists += 1;
                            }
                        }
                    }
                    b.skip(4); // domain, sign, scale
                    read_ics(b, None, ri, &mut self.ics[0])?;
                    let sfh = &books()[0];
                    let info = self.ics[0].info;
                    for _ in 1..lists {
                        let common_gain = ind_sw || b.bit();
                        if common_gain {
                            sfh.decode(b).ok_or(Error::Bad("AAC: a gain code"))?;
                        } else {
                            for row in self.ics[0].cb.iter().take(info.groups) {
                                for &c in row.iter().take(info.max_sfb) {
                                    if c != 0 {
                                        sfh.decode(b).ok_or(Error::Bad("AAC: a gain code"))?;
                                    }
                                }
                            }
                        }
                    }
                    self.crc_ranges.push((start, (b.pos() - start).min(192)));
                    ch_no += 1;
                }
                // data stream
                4 => {
                    b.skip(4);
                    let align = b.bit();
                    let mut n = b.read(8) as usize;
                    if n == 255 {
                        n += b.read(8) as usize;
                    }
                    if align {
                        b.align();
                    }
                    b.skip_bytes(n);
                    self.crc_ranges.push((start, b.pos().saturating_sub(start)));
                }
                // program config
                5 => {
                    let p = read_pce(b)?;
                    self.crc_ranges.push((start, b.pos().saturating_sub(start)));
                    if self.channel_config == 0 && self.pce.as_ref() != Some(&p) {
                        self.pce = Some(p);
                    }
                }
                // fill: its extension payloads stepped over whole
                6 => {
                    let mut n = b.read(4) as usize;
                    if n == 15 {
                        n += b.read(8) as usize;
                        n -= 1;
                    }
                    self.census.fill += 1;
                    if n > 0 && matches!(b.peek(4), 13 | 14) {
                        self.sbr = true;
                        self.census.sbr += 1;
                    }
                    b.skip_bytes(n);
                    self.crc_ranges.push((start, b.pos().saturating_sub(start)));
                }
                _ => break,
            }
            if b.over() {
                return Err(Error::Short);
            }
        }
        b.align();
        self.census.blocks += 1;
        self.mix(out);
        Ok(())
    }

    /// A channel pair with a common window: M/S, noise, intensity (4.6.8.1, 4.6.13, 4.6.8.2).
    fn stereo(&mut self, ms: &[[bool; 64]; 8], ms_mask: u32, ch_no: u32, seed: u32) {
        let ri = self.ri;
        let info = self.ics[0].info;
        {
            let (l, r) = self.ics.split_at_mut(1);
            let (l, r) = (&mut l[0], &mut r[0]);
            each_band(&info, ri, |g, sfb, _w, lo, hi| {
                if ms[g][sfb] && l.cb[g][sfb] < NOISE_HCB && r.cb[g][sfb] < NOISE_HCB {
                    for k in lo..hi {
                        let (m, s) = (l.spec[k], r.spec[k]);
                        l.spec[k] = m + s;
                        r.spec[k] = m - s;
                    }
                }
            });
        }
        self.pns(0, ch_no, seed, None);
        self.pns(1, ch_no + 1, seed, Some(ms));
        let (l, r) = self.ics.split_at_mut(1);
        let (l, r) = (&l[0], &mut r[0]);
        each_band(&info, ri, |g, sfb, _w, lo, hi| {
            let c = r.cb[g][sfb];
            if c == INTENSITY_HCB || c == INTENSITY_HCB2 {
                let mut sign = if c == INTENSITY_HCB { 1.0 } else { -1.0 };
                if ms_mask == 1 && ms[g][sfb] {
                    sign = -sign;
                }
                let scale = sign * (-0.25 * r.sf[g][sfb] as f32).exp2();
                for k in lo..hi {
                    r.spec[k] = l.spec[k] * scale;
                }
            }
        });
    }

    /// The block's channels placed and mixed into the output's; channels not in the block play
    /// out what they held.
    fn mix(&mut self, out: &mut Vec<f32>) {
        let map = self.map();
        // where each goes: by the configuration, else (nothing named) by order
        let mut places: Vec<Option<Pos>> = self.chans.iter().map(|&(k, o, t, c, _)| map.as_ref().and_then(|m| m.find(k, o, t, c))).collect();
        if places.iter().all(|p| p.is_none()) {
            places = self.chans.iter().map(|&(k, o, _, c, _)| Some(by_order(k, o, c))).collect();
        }
        if self.layout.is_none() {
            let named = map.as_ref().map(|m| m.places()).unwrap_or_default();
            let have: Vec<Pos> = if named.is_empty() { places.iter().flatten().copied().collect() } else { named };
            let l = layout_of(&have);
            if l.is_empty() {
                return;
            }
            self.layout = Some(l);
        }
        let layout = self.layout.as_deref().unwrap_or(&[]);
        let n = layout.len();
        let base = out.len();
        out.resize(base + 1024 * n, 0.0);
        let frame = &mut out[base..];
        let mut add = |p: Pos, src: &[f32]| {
            for (i, g) in route(p, layout) {
                if i < n {
                    for (k, v) in src.iter().enumerate() {
                        frame[k * n + i] += v * g;
                    }
                }
            }
        };
        for (j, &(_, _, _, _, s)) in self.chans.iter().enumerate() {
            if let Some(p) = places[j] {
                add(p, &self.times[j][..]);
                self.states[s].pos = Some(p);
            }
        }
        // a channel that was and is not in this block: its tail, then silence
        for st in &mut self.states {
            if !st.fresh {
                if let Some(p) = st.pos {
                    add(p, &st.overlap[..]);
                }
                st.overlap.fill(0.0);
            }
        }
        self.states.retain(|s| s.fresh);
    }
}
