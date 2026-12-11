//! MPEG audio Layer III, decoded from ISO/IEC 11172-3 (MPEG-1) and ISO/IEC 13818-3 (MPEG-2's
//! lower sampling rates, and MPEG-2.5's, which follow them): the side information (2.4.1.7), the
//! main data taken from the bit reservoir (2.4.3.4.1: `main_data_begin` bytes back, across frames),
//! the scale factors (2.4.2.7; MPEG-2's `scalefac_compress` of 9 bits and its intensity stereo's
//! own, 13818-3 2.4.3.2), the Huffman codes (big values in up to three regions with `linbits`,
//! then count1 quadruples), requantization (2.4.3.4.7), the reordering of short blocks, mid/side
//! and intensity stereo (2.4.3.4.9; MPEG-2's intensity positions, 13818-3 2.4.3.2), alias
//! reduction (2.4.3.4.10), the inverse MDCT of long, short and mixed blocks with their windows
//! and overlap (2.4.3.4.10.2), frequency inversion, and the polyphase synthesis
//! ([`crate::synth`]).
//!
//! A frame is decoded whole into floats between -1 and 1 (more, rarely, where the encoder
//! overshot), channels interleaved. A frame whose data cannot be right (a Huffman code that is
//! none, big values past 288, a region past its bits, a table the standard does not use, a CRC
//! that does not match) is concealed: its sound is silence, faded in and out by the overlap of
//! the blocks around it, and it is counted; the next frame goes on.

use std::sync::OnceLock;

use crate::mp3_tables as tab;
use crate::mpeg::{Header, Version};
use crate::synth::Synth;

/// Bits read most significant first (MPEG audio's order); past the end they are zeros.
pub(crate) struct Bits<'a> {
    b: &'a [u8],
    pub pos: usize,
}

impl<'a> Bits<'a> {
    pub fn new(b: &'a [u8]) -> Bits<'a> {
        Bits { b, pos: 0 }
    }

    pub fn bit(&mut self) -> u32 {
        let byte = self.b.get(self.pos >> 3).copied().unwrap_or(0);
        let v = (byte >> (7 - (self.pos & 7))) & 1;
        self.pos += 1;
        v as u32
    }

    pub fn bits(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for _ in 0..n {
            v = v << 1 | self.bit();
        }
        v
    }

    /// Whether the reading went past the bytes.
    pub fn past(&self) -> bool {
        self.pos > self.b.len() * 8
    }
}

/// A Huffman code as a tree: each node's two children; a leaf holds its symbol.
pub(crate) struct Tree {
    nodes: Vec<[u16; 2]>,
}

const LEAF: u16 = 0x8000;

impl Tree {
    /// The tree of code words `codes` of lengths `lens` (symbol = place; length 0: not in it).
    /// An error if one code word begins another (a table written wrong).
    pub fn build(codes: &[u16], lens: &[u8]) -> Result<Tree, &'static str> {
        let mut nodes = vec![[0u16; 2]];
        for (sym, (&c, &l)) in codes.iter().zip(lens).enumerate() {
            if l == 0 {
                continue;
            }
            let mut n = 0usize;
            for i in (0..l).rev() {
                let bit = ((c as u32 >> i) & 1) as usize;
                let next = nodes[n][bit];
                if i == 0 {
                    if next != 0 {
                        return Err("a code word begins another");
                    }
                    nodes[n][bit] = LEAF | sym as u16;
                } else if next == 0 {
                    nodes.push([0, 0]);
                    let k = (nodes.len() - 1) as u16;
                    nodes[n][bit] = k;
                    n = k as usize;
                } else if next & LEAF != 0 {
                    return Err("a code word begins another");
                } else {
                    n = next as usize;
                }
            }
        }
        Ok(Tree { nodes })
    }

    /// The next symbol, or None where the bits are no code word.
    pub fn decode(&self, r: &mut Bits) -> Option<usize> {
        let mut n = 0usize;
        loop {
            let next = self.nodes[n][r.bit() as usize];
            if next & LEAF != 0 {
                return Some((next & !LEAF) as usize);
            }
            if next == 0 {
                return None;
            }
            n = next as usize;
        }
    }
}

struct Tables {
    /// Big-values code tables by number (1-24; None where there is none), with their size.
    big: Vec<Option<(Tree, usize)>>,
    /// Count1 table A.
    a: Tree,
    /// |i|^(4/3) for every value Huffman decoding can give (15 + 2^13 - 1).
    pow43: Vec<f32>,
    /// The inverse MDCT of long blocks: `long[r][k]` for the outputs 0-8 (r 0-8) and 18-26
    /// (r 9-17); the others follow by symmetry.
    long: [[f32; 18]; 18],
    /// The short blocks' inverse MDCT, 12 outputs from 6.
    short: [[f32; 6]; 12],
    /// The windows of block types 0, 1, 3 (36 points) and of short blocks (12).
    win: [[f32; 36]; 4],
    /// Alias reduction's butterflies (cs, ca), from Table B.9's c.
    alias: [(f32, f32); 8],
    /// MPEG-1's intensity stereo factors (left, right) for is_pos 0-6.
    is1: [(f32, f32); 7],
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        use std::f64::consts::PI;
        let mut big = Vec::new();
        for n in 0..=24u8 {
            big.push(tab::big_codes(n).map(|(c, l, dim)| (Tree::build(c, l).expect("Layer III's Huffman tables"), dim)));
        }
        let a = Tree::build(&tab::CODES_A, &tab::LENS_A).expect("count1 table A");
        let pow43 = (0..8207).map(|i| (i as f64).powf(4.0 / 3.0) as f32).collect();
        let mut long = [[0f32; 18]; 18];
        for (r, row) in long.iter_mut().enumerate() {
            let i = if r < 9 { r } else { r + 9 };
            for (k, v) in row.iter_mut().enumerate() {
                *v = (PI / 72.0 * (2 * i + 19) as f64 * (2 * k + 1) as f64).cos() as f32;
            }
        }
        let mut short = [[0f32; 6]; 12];
        for (i, row) in short.iter_mut().enumerate() {
            for (k, v) in row.iter_mut().enumerate() {
                *v = (PI / 24.0 * (2 * i + 7) as f64 * (2 * k + 1) as f64).cos() as f32;
            }
        }
        let mut win = [[0f32; 36]; 4];
        let s36 = |i: usize| (PI / 36.0 * (i as f64 + 0.5)).sin() as f32;
        let s12 = |i: usize| (PI / 12.0 * (i as f64 + 0.5)).sin() as f32;
        for i in 0..36 {
            win[0][i] = s36(i);
            win[1][i] = match i {
                0..=17 => s36(i),
                18..=23 => 1.0,
                24..=29 => s12(i - 18),
                _ => 0.0,
            };
            win[2][i] = match i {
                0..=5 => 0.0,
                6..=11 => s12(i - 6),
                12..=17 => 1.0,
                _ => s36(i),
            };
        }
        for i in 0..12 {
            win[3][i] = s12(i);
        }
        let c = [-0.6, -0.535, -0.33, -0.185, -0.095, -0.041, -0.0142, -0.0037f64];
        let mut alias = [(0f32, 0f32); 8];
        for (i, a) in alias.iter_mut().enumerate() {
            let d = (1.0 + c[i] * c[i]).sqrt();
            *a = ((1.0 / d) as f32, (c[i] / d) as f32);
        }
        let mut is1 = [(0f32, 0f32); 7];
        for (p, v) in is1.iter_mut().enumerate() {
            let t = p as f64 * PI / 12.0;
            let (s, c) = (t.sin(), t.cos());
            *v = ((s / (s + c)) as f32, (c / (s + c)) as f32);
        }
        Tables { big, a, pow43, long, short, win, alias, is1 }
    })
}

/// One granule of one channel, as the side information says (2.4.1.7).
#[derive(Debug, Clone, Copy, Default)]
struct Granule {
    part2_3: usize,
    big_values: usize,
    global_gain: i32,
    scalefac_compress: u32,
    /// 0 normal, 1 start, 2 short, 3 stop.
    block_type: u8,
    mixed: bool,
    table: [u8; 3],
    subblock_gain: [i32; 3],
    region0: usize,
    region1: usize,
    preflag: bool,
    scalefac_scale: bool,
    count1_b: bool,
}

#[derive(Debug, Clone, Copy, Default)]
struct Side {
    main_data_begin: usize,
    scfsi: [[bool; 4]; 2],
    gr: [[Granule; 2]; 2],
}

/// The side information of a frame (after its header and CRC).
fn side_info(h: &Header, b: &[u8]) -> Option<Side> {
    let mpeg1 = h.version == Version::Mpeg1;
    let nch = h.channels() as usize;
    let mut r = Bits::new(b);
    let mut s = Side { main_data_begin: r.bits(if mpeg1 { 9 } else { 8 }) as usize, ..Side::default() };
    r.bits(match (mpeg1, nch) {
        (true, 1) => 5,
        (true, _) => 3,
        (false, 1) => 1,
        (false, _) => 2,
    });
    if mpeg1 {
        for ch in 0..nch {
            for band in 0..4 {
                s.scfsi[ch][band] = r.bit() == 1;
            }
        }
    }
    for gr in 0..if mpeg1 { 2 } else { 1 } {
        for ch in 0..nch {
            let g = &mut s.gr[gr][ch];
            g.part2_3 = r.bits(12) as usize;
            g.big_values = r.bits(9) as usize;
            if g.big_values > 288 {
                return None;
            }
            g.global_gain = r.bits(8) as i32;
            g.scalefac_compress = r.bits(if mpeg1 { 4 } else { 9 });
            if r.bit() == 1 {
                g.block_type = r.bits(2) as u8;
                if g.block_type == 0 {
                    // window switching with a normal block: not allowed
                    return None;
                }
                g.mixed = r.bit() == 1;
                g.table[0] = r.bits(5) as u8;
                g.table[1] = r.bits(5) as u8;
                for w in 0..3 {
                    g.subblock_gain[w] = r.bits(3) as i32;
                }
            } else {
                for t in 0..3 {
                    g.table[t] = r.bits(5) as u8;
                }
                g.region0 = r.bits(4) as usize;
                g.region1 = r.bits(3) as usize;
            }
            if mpeg1 {
                g.preflag = r.bit() == 1;
            }
            g.scalefac_scale = r.bit() == 1;
            g.count1_b = r.bit() == 1;
        }
    }
    (!r.past()).then_some(s)
}

/// A channel's scale factors, and (for intensity stereo) the illegal position of each band: 7
/// in MPEG-1, the largest value its bits can hold in MPEG-2.
#[derive(Debug, Clone, Copy)]
struct Scale {
    l: [u8; 22],
    s: [[u8; 3]; 13],
    l_max: [u8; 22],
    s_max: [[u8; 3]; 13],
}

impl Default for Scale {
    fn default() -> Self {
        Scale { l: [0; 22], s: [[0; 3]; 13], l_max: [7; 22], s_max: [[7; 3]; 13] }
    }
}

/// MPEG-1's scale factors (2.4.2.7), granule 1 taking granule 0's where `scfsi` says.
fn scalefactors_1(r: &mut Bits, g: &Granule, scfsi: &[bool; 4], gr: usize, sc: &mut Scale) {
    let [s1, s2] = tab::SLEN[g.scalefac_compress as usize & 15];
    let (s1, s2) = (s1 as u32, s2 as u32);
    sc.l_max = [7; 22];
    sc.s_max = [[7; 3]; 13];
    if g.block_type == 2 {
        let first_short = if g.mixed {
            for sfb in 0..8 {
                sc.l[sfb] = r.bits(s1) as u8;
            }
            3
        } else {
            0
        };
        for sfb in first_short..12 {
            let n = if sfb < 6 { s1 } else { s2 };
            for w in 0..3 {
                sc.s[sfb][w] = r.bits(n) as u8;
            }
        }
        sc.s[12] = [0; 3];
    } else {
        const GROUPS: [(usize, usize); 4] = [(0, 6), (6, 11), (11, 16), (16, 21)];
        for (k, &(from, to)) in GROUPS.iter().enumerate() {
            if gr == 1 && scfsi[k] {
                continue;
            }
            let n = if k < 2 { s1 } else { s2 };
            for sfb in from..to {
                sc.l[sfb] = r.bits(n) as u8;
            }
        }
        sc.l[21] = 0;
    }
}

/// MPEG-2's scale factors (13818-3 2.4.3.2): four groups of bands, their number and bits from
/// `scalefac_compress`; the right channel under intensity stereo has its own reading. Gives the
/// preflag and the intensity scale.
fn scalefactors_2(r: &mut Bits, g: &Granule, right_is: bool, sc: &mut Scale) -> (bool, u32) {
    let sfc = g.scalefac_compress;
    let (slen, table, preflag, iscale) = if right_is {
        let i = sfc >> 1;
        let (slen, t) = if i < 180 {
            ([i / 36, (i % 36) / 6, (i % 36) % 6, 0], 3)
        } else if i < 244 {
            let i = i - 180;
            ([(i % 64) >> 4, (i % 16) >> 2, i % 4, 0], 4)
        } else {
            let i = i - 244;
            ([i / 3, i % 3, 0, 0], 5)
        };
        (slen, t, false, sfc & 1)
    } else if sfc < 400 {
        ([(sfc >> 4) / 5, (sfc >> 4) % 5, (sfc & 15) >> 2, sfc & 3], 0, false, 0)
    } else if sfc < 500 {
        let s = sfc - 400;
        ([(s >> 2) / 5, (s >> 2) % 5, s & 3, 0], 1, false, 0)
    } else {
        let s = sfc - 500;
        ([s / 3, s % 3, 0, 0], 2, true, 0)
    };
    let col = match (g.block_type, g.mixed) {
        (2, false) => 1,
        (2, true) => 2,
        _ => 0,
    };
    let nr = tab::NR_OF_SFB[table][col];
    let mut vals = [(0u8, 0u8); 40];
    let mut k = 0;
    for i in 0..4 {
        for _ in 0..nr[i] {
            if k < vals.len() {
                let bits = slen[i].min(8);
                vals[k] = (r.bits(bits) as u8, ((1u32 << bits) - 1) as u8);
                k += 1;
            }
        }
    }
    *sc = Scale { l_max: [0; 22], s_max: [[0; 3]; 13], ..Scale::default() };
    let mut it = vals[..k].iter();
    let mut take = || it.next().copied().unwrap_or((0, 0));
    if g.block_type == 2 {
        let first_short = if g.mixed {
            for sfb in 0..6 {
                (sc.l[sfb], sc.l_max[sfb]) = take();
            }
            3
        } else {
            0
        };
        for sfb in first_short..12 {
            for w in 0..3 {
                (sc.s[sfb][w], sc.s_max[sfb][w]) = take();
            }
        }
    } else {
        for sfb in 0..21 {
            (sc.l[sfb], sc.l_max[sfb]) = take();
        }
    }
    (preflag, iscale)
}

/// The big values and count1 quadruples of one granule's channel, up to bit `end`; where the
/// values not all zero end. None: the bits cannot be right.
fn huffman(r: &mut Bits, end: usize, g: &Granule, long: &[u16; 23], short: &[u16; 14], out: &mut [i32; 576]) -> Option<usize> {
    let t = tables();
    out.fill(0);
    let big = (g.big_values * 2).min(576);
    let (r1, r2) = if g.block_type != 0 {
        let r1 = if g.block_type == 2 && !g.mixed { 3 * short[3] as usize } else { long[8] as usize };
        (r1, 576)
    } else {
        (long[(g.region0 + 1).min(22)] as usize, long[(g.region0 + g.region1 + 2).min(22)] as usize)
    };
    let (r1, r2) = (r1.min(big), r2.min(big));
    let mut i = 0;
    while i < big {
        let sel = g.table[if i < r1 { 0 } else if i < r2 { 1 } else { 2 }] as usize;
        let (code, linbits) = tab::BIG_TABLES[sel];
        if code == 0 {
            if sel == 4 || sel == 14 {
                return None;
            }
            // table 0: every value in the region is 0, and no bits
            i += 2;
            continue;
        }
        let (tree, dim) = t.big[code as usize].as_ref()?;
        let sym = tree.decode(r)?;
        let (mut x, mut y) = ((sym / dim) as i32, (sym % dim) as i32);
        if linbits > 0 && x == 15 {
            x += r.bits(linbits as u32) as i32;
        }
        if x != 0 && r.bit() == 1 {
            x = -x;
        }
        if linbits > 0 && y == 15 {
            y += r.bits(linbits as u32) as i32;
        }
        if y != 0 && r.bit() == 1 {
            y = -y;
        }
        out[i] = x;
        out[i + 1] = y;
        i += 2;
        if r.pos > end {
            return None;
        }
    }
    while i + 4 <= 576 && r.pos < end {
        let q = if g.count1_b { (r.bits(4) ^ 15) as usize } else { t.a.decode(r)? };
        let mut v = [(q >> 3 & 1) as i32, (q >> 2 & 1) as i32, (q >> 1 & 1) as i32, (q & 1) as i32];
        for x in v.iter_mut() {
            if *x != 0 && r.bit() == 1 {
                *x = -1;
            }
        }
        if r.pos > end {
            // the last quadruple ran past the granule's bits: it is not one
            break;
        }
        out[i..i + 4].copy_from_slice(&v);
        i += 4;
    }
    r.pos = end;
    Some(out[..i].iter().rposition(|&v| v != 0).map_or(0, |p| p + 1))
}

/// Requantization (2.4.3.4.7): |is|^(4/3) times 2^(gain / 4) and the scale factors.
fn requantize(g: &Granule, sc: &Scale, long: &[u16; 23], short: &[u16; 14], is: &[i32; 576], nz: usize, xr: &mut [f32; 576]) {
    let pow43 = &tables().pow43;
    xr.fill(0.0);
    let base = (g.global_gain - 210) as f32 * 0.25;
    let m = if g.scalefac_scale { 1.0 } else { 0.5 };
    let q = |v: i32, f: f32| -> f32 {
        let a = pow43[(v.unsigned_abs() as usize).min(8206)] * f;
        if v < 0 {
            -a
        } else {
            a
        }
    };
    // the long bands (all of them, or a mixed block's below line 36)
    let (long_bands, first_short) = match (g.block_type, g.mixed) {
        (2, false) => (0, 0),
        (2, true) => (long.iter().skip(1).take_while(|&&e| e <= 36).count(), short.iter().position(|&s| 3 * s as usize >= 36).unwrap_or(13)),
        _ => (22, 13),
    };
    for sfb in 0..long_bands {
        let (a, b) = (long[sfb] as usize, (long[sfb + 1] as usize).min(nz));
        if a >= b {
            break;
        }
        let pre = if g.preflag { tab::PRETAB[sfb] as f32 } else { 0.0 };
        let f = (base - m * (sc.l[sfb] as f32 + pre)).exp2();
        for i in a..b {
            xr[i] = q(is[i], f);
        }
    }
    if g.block_type == 2 {
        for sfb in first_short..13 {
            let width = (short[sfb + 1] - short[sfb]) as usize;
            for w in 0..3 {
                let a = 3 * short[sfb] as usize + w * width;
                if a >= nz {
                    break;
                }
                let f = (base - 2.0 * g.subblock_gain[w] as f32 - m * sc.s[sfb][w] as f32).exp2();
                for i in a..(a + width).min(nz) {
                    xr[i] = q(is[i], f);
                }
            }
        }
    }
}

const INV_SQRT2: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// What stereo processing does to one band of lines.
#[derive(Clone, Copy, PartialEq)]
enum Band {
    Plain,
    MidSide,
    /// Intensity stereo with these factors (left, right) of the left channel's values.
    Intensity(f32, f32),
}

/// Mid/side and intensity stereo (2.4.3.4.9; MPEG-2's intensity, 13818-3 2.4.3.2). `g` and `sc`
/// are the right channel's; `nz` where each channel's values end.
#[allow(clippy::too_many_arguments)]
fn stereo(h: &Header, g: &Granule, sc: &Scale, iscale: u32, long: &[u16; 23], short: &[u16; 14], is_r: &[i32; 576], nz: [usize; 2], xr: &mut [[f32; 576]; 2]) {
    let ms = h.mode == 1 && h.mode_ext & 2 != 0;
    let intensity = h.mode == 1 && h.mode_ext & 1 != 0;
    let end = nz[0].max(nz[1]);
    let [left, right] = xr;
    let apply = |band: Band, a: usize, b: usize, left: &mut [f32; 576], right: &mut [f32; 576]| match band {
        Band::Plain => {}
        Band::MidSide => {
            for i in a..b {
                let (m, s) = (left[i], right[i]);
                left[i] = (m + s) * INV_SQRT2;
                right[i] = (m - s) * INV_SQRT2;
            }
        }
        Band::Intensity(kl, kr) => {
            for i in a..b {
                let v = left[i];
                left[i] = v * kl;
                right[i] = v * kr;
            }
        }
    };
    if !intensity {
        if ms {
            apply(Band::MidSide, 0, end, left, right);
        }
        return;
    }
    let other = if ms { Band::MidSide } else { Band::Plain };
    let mpeg1 = h.version == Version::Mpeg1;
    let t = tables();
    let io = if iscale == 0 { 2f32.powf(-0.25) } else { 0.5f32.sqrt() };
    // the factors of an intensity position, or None where it is illegal
    let factors = |pos: u8, max: u8| -> Option<(f32, f32)> {
        if pos >= max {
            return None;
        }
        if mpeg1 {
            t.is1.get(pos as usize).copied()
        } else if pos == 0 {
            Some((1.0, 1.0))
        } else if pos % 2 == 1 {
            Some((io.powi((pos as i32 + 1) / 2), 1.0))
        } else {
            Some((1.0, io.powi(pos as i32 / 2)))
        }
    };
    let long_band = |sfb: usize| -> Band {
        let k = sfb.min(20);
        factors(sc.l[k], sc.l_max[k]).map_or(other, |(a, b)| Band::Intensity(a, b))
    };
    let short_band = |sfb: usize, w: usize| -> Band {
        let k = sfb.min(11);
        factors(sc.s[k][w], sc.s_max[k][w]).map_or(other, |(a, b)| Band::Intensity(a, b))
    };
    // the right channel's last value not zero is where intensity stereo may begin
    let last = nz[1];
    if g.block_type != 2 {
        let first_is = long.iter().take(22).rposition(|&s| (s as usize) < last).map_or(0, |k| k + 1);
        for sfb in 0..22 {
            let (a, b) = (long[sfb] as usize, long[sfb + 1] as usize);
            if a >= end && sfb < first_is {
                break;
            }
            let band = if sfb >= first_is { long_band(sfb) } else { other };
            apply(band, a, b, left, right);
        }
        return;
    }
    let long_bands = if g.mixed { long.iter().skip(1).take_while(|&&e| e <= 36).count() } else { 0 };
    let first_short = if g.mixed { short.iter().position(|&s| 3 * s as usize >= 36).unwrap_or(13) } else { 0 };
    let long_end = if g.mixed { long[long_bands] as usize } else { 0 };
    // in a mixed block whose right channel ends in its long part, intensity starts there and
    // covers every short band
    let in_long = g.mixed && last <= long_end;
    for sfb in 0..long_bands {
        let (a, b) = (long[sfb] as usize, long[sfb + 1] as usize);
        let band = if in_long && a >= last { long_band(sfb) } else { other };
        apply(band, a, b, left, right);
    }
    for w in 0..3 {
        // the window's first band past the right channel's last value
        let mut first_is = first_short;
        if !in_long {
            for sfb in first_short..13 {
                let width = (short[sfb + 1] - short[sfb]) as usize;
                let a = 3 * short[sfb] as usize + w * width;
                if a < 576 && is_r[a..(a + width).min(576)].iter().any(|&v| v != 0) {
                    first_is = sfb + 1;
                }
            }
        }
        for sfb in first_short..13 {
            let width = (short[sfb + 1] - short[sfb]) as usize;
            let a = 3 * short[sfb] as usize + w * width;
            let band = if sfb >= first_is { short_band(sfb, w) } else { other };
            apply(band, a.min(576), (a + width).min(576), left, right);
        }
    }
}

/// The inverse MDCT of a long block (36 outputs from 18), from its symmetry: x[17 - i] = -x[i]
/// and x[53 - i] = x[i], so 18 sums of 18 products give all 36.
fn imdct36(x: &[f32], out: &mut [f32; 36]) {
    let t = tables();
    let mut v = [0f32; 18];
    for (r, row) in t.long.iter().enumerate() {
        let mut s = 0f32;
        for k in 0..18 {
            s += row[k] * x[k];
        }
        v[r] = s;
    }
    for i in 0..9 {
        out[i] = v[i];
        out[17 - i] = -v[i];
        out[18 + i] = v[9 + i];
        out[35 - i] = v[9 + i];
    }
}

/// The inverse MDCT of one short window (12 outputs from 6).
fn imdct12(x: &[f32], out: &mut [f32; 12]) {
    let t = tables();
    for (i, row) in t.short.iter().enumerate() {
        let mut s = 0f32;
        for k in 0..6 {
            s += row[k] * x[k];
        }
        out[i] = s;
    }
}

/// One channel's state between frames.
#[derive(Clone)]
struct Chan {
    /// The second halves of the last granule's blocks, 18 a subband.
    overlap: [f32; 576],
    synth: Synth,
    scale: Scale,
}

impl Default for Chan {
    fn default() -> Self {
        Chan { overlap: [0.0; 576], synth: Synth::default(), scale: Scale::default() }
    }
}

/// How a frame went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    /// Its main data began in frames not read (the first after a jump, or a reservoir pointing
    /// before the stream's start): silence.
    NoReservoir,
    /// Its data could not be right: silence.
    Damaged,
}

/// The Layer III decoder: the bit reservoir and each channel's overlap and filterbank.
pub struct Layer3 {
    reservoir: Vec<u8>,
    main: Vec<u8>,
    ch: [Chan; 2],
}

impl Default for Layer3 {
    fn default() -> Self {
        Layer3 { reservoir: Vec::with_capacity(4096), main: Vec::with_capacity(4096), ch: [Chan::default(), Chan::default()] }
    }
}

/// The most bytes main_data_begin can reach back (9 bits).
const RESERVOIR: usize = 511;

impl Layer3 {
    /// Back to the start: no reservoir, silence in the filters (a jump, a new stream).
    pub fn reset(&mut self) {
        self.reservoir.clear();
        for c in &mut self.ch {
            *c = Chan::default();
        }
    }

    /// Forgets the reservoir only (bytes between frames were lost).
    pub fn lose_reservoir(&mut self) {
        self.reservoir.clear();
    }

    /// Decodes `frame` (the whole frame, its header first), adding its samples (1152 or 576 a
    /// channel, interleaved) to `out` whatever happens. `trusted` false (its CRC did not match):
    /// its main data is kept for the frames after it, and its own sound is silence.
    pub fn decode(&mut self, h: &Header, frame: &[u8], trusted: bool, out: &mut Vec<f32>) -> Outcome {
        let mpeg1 = h.version == Version::Mpeg1;
        let nch = h.channels() as usize;
        let ngr = if mpeg1 { 2 } else { 1 };
        let at = out.len();
        out.resize(at + ngr * 576 * nch, 0.0);
        let side_at = 4 + if h.crc { 2 } else { 0 };
        let main_at = side_at + h.side_len();
        let Some(this_main) = frame.get(main_at..) else {
            self.silence(ngr, nch, &mut out[at..]);
            return Outcome::Damaged;
        };
        let side = if trusted { side_info(h, &frame[side_at..main_at]) } else { None };
        let mut outcome = Outcome::Ok;
        match side {
            Some(side) if side.main_data_begin <= self.reservoir.len() => {
                self.main.clear();
                self.main.extend_from_slice(&self.reservoir[self.reservoir.len() - side.main_data_begin..]);
                self.main.extend_from_slice(this_main);
                let main = std::mem::take(&mut self.main);
                if !self.granules(h, &side, &main, &mut out[at..]) {
                    outcome = Outcome::Damaged;
                }
                self.main = main;
            }
            Some(_) => {
                self.silence(ngr, nch, &mut out[at..]);
                outcome = Outcome::NoReservoir;
            }
            None => {
                self.silence(ngr, nch, &mut out[at..]);
                outcome = Outcome::Damaged;
            }
        }
        // this frame's main data waits for the frames after it
        self.reservoir.extend_from_slice(this_main);
        if self.reservoir.len() > RESERVOIR {
            let cut = self.reservoir.len() - RESERVOIR;
            self.reservoir.drain(..cut);
        }
        outcome
    }

    /// Granules of nothing: the last sound's tail, then silence.
    fn silence(&mut self, ngr: usize, nch: usize, out: &mut [f32]) {
        let zero = [0f32; 576];
        for gr in 0..ngr {
            for ch in 0..nch {
                self.hybrid(ch, &Granule::default(), &zero, &tab::SFB_SHORT[0], &mut out[gr * 576 * nch..], nch);
            }
        }
    }

    /// The granules of a frame from its main data. False where one was damaged (its sound then
    /// silence, the others decoded).
    fn granules(&mut self, h: &Header, side: &Side, main: &[u8], out: &mut [f32]) -> bool {
        let mpeg1 = h.version == Version::Mpeg1;
        let nch = h.channels() as usize;
        let ri = h.rate_index();
        let (long, short) = (&tab::SFB_LONG[ri], &tab::SFB_SHORT[ri]);
        let mut fine = true;
        let mut r = Bits::new(main);
        let mut is = [[0i32; 576]; 2];
        let mut xr = [[0f32; 576]; 2];
        for gr in 0..if mpeg1 { 2 } else { 1 } {
            let mut ok = true;
            let mut nz = [0usize; 2];
            let mut iscale = 0;
            for ch in 0..nch {
                let g = &side.gr[gr][ch];
                let start = r.pos;
                let end = start + g.part2_3;
                let mut sc = self.ch[ch].scale;
                let preflag = if mpeg1 {
                    scalefactors_1(&mut r, g, &side.scfsi[ch], gr, &mut sc);
                    g.preflag
                } else {
                    let right_is = ch == 1 && h.mode == 1 && h.mode_ext & 1 != 0;
                    let (p, s) = scalefactors_2(&mut r, g, right_is, &mut sc);
                    if ch == 1 {
                        iscale = s;
                    }
                    p
                };
                self.ch[ch].scale = sc;
                let g = Granule { preflag, ..*g };
                if r.pos > end || end > main.len() * 8 {
                    ok = false;
                    r.pos = end;
                    continue;
                }
                match huffman(&mut r, end, &g, long, short, &mut is[ch]) {
                    Some(n) => nz[ch] = n,
                    None => {
                        ok = false;
                        r.pos = end;
                        continue;
                    }
                }
                requantize(&g, &sc, long, short, &is[ch], nz[ch], &mut xr[ch]);
            }
            if !ok {
                fine = false;
                xr = [[0.0; 576]; 2];
            } else if nch == 2 && h.mode == 1 {
                stereo(h, &side.gr[gr][1], &self.ch[1].scale, iscale, long, short, &is[1], nz, &mut xr);
            }
            for ch in 0..nch {
                let g = if ok { side.gr[gr][ch] } else { Granule::default() };
                self.hybrid(ch, &g, &xr[ch], short, &mut out[gr * 576 * nch..], nch);
            }
        }
        fine
    }

    /// Reordering, alias reduction, the inverse MDCT with overlap, frequency inversion and the
    /// synthesis filterbank: one granule of one channel to 576 samples (at `ch`, every `nch`).
    fn hybrid(&mut self, ch: usize, g: &Granule, xr: &[f32; 576], short: &[u16; 14], out: &mut [f32], nch: usize) {
        let t = tables();
        let mut spec = *xr;
        if g.block_type == 2 {
            // short windows' lines, in band, window, line order, to each subband's three windows
            // of six lines
            let (keep, first_short) = if g.mixed { (36, short.iter().position(|&s| 3 * s as usize >= 36).unwrap_or(13)) } else { (0, 0) };
            spec[keep..].fill(0.0);
            for sfb in first_short..13 {
                let width = (short[sfb + 1] - short[sfb]) as usize;
                for w in 0..3 {
                    let from = 3 * short[sfb] as usize + w * width;
                    for j in 0..width {
                        let f = short[sfb] as usize + j;
                        if from + j < 576 && f < 192 {
                            spec[18 * (f / 6) + 6 * w + f % 6] = xr[from + j];
                        }
                    }
                }
            }
        }
        // alias reduction between long subbands
        let last_sb = match (g.block_type, g.mixed) {
            (2, false) => 0,
            (2, true) => 1,
            _ => 31,
        };
        for sb in 1..=last_sb {
            for (i, &(cs, ca)) in t.alias.iter().enumerate() {
                let (lo, hi) = (18 * sb - 1 - i, 18 * sb + i);
                let (a, b) = (spec[lo], spec[hi]);
                spec[lo] = a * cs - b * ca;
                spec[hi] = b * cs + a * ca;
            }
        }
        let c = &mut self.ch[ch];
        let mut res = [0f32; 576];
        for sb in 0..32 {
            let x = &spec[18 * sb..18 * sb + 18];
            let ov = &mut c.overlap[18 * sb..18 * sb + 18];
            let r = &mut res[18 * sb..18 * sb + 18];
            if x.iter().all(|&v| v == 0.0) {
                r.copy_from_slice(ov);
                ov.fill(0.0);
            } else {
                let bt = if g.mixed && sb < 2 { 0 } else { g.block_type };
                let mut z = [0f32; 36];
                if bt == 2 {
                    let mut y = [0f32; 12];
                    for w in 0..3 {
                        imdct12(&x[6 * w..6 * w + 6], &mut y);
                        for i in 0..12 {
                            z[6 + 6 * w + i] += y[i] * t.win[3][i];
                        }
                    }
                } else {
                    imdct36(x, &mut z);
                    let win = &t.win[match bt {
                        1 => 1,
                        3 => 2,
                        _ => 0,
                    }];
                    for i in 0..36 {
                        z[i] *= win[i];
                    }
                }
                for i in 0..18 {
                    r[i] = z[i] + ov[i];
                    ov[i] = z[18 + i];
                }
            }
            if sb % 2 == 1 {
                for i in (1..18).step_by(2) {
                    r[i] = -r[i];
                }
            }
        }
        let mut s = [0f32; 32];
        for slot in 0..18 {
            for sb in 0..32 {
                s[sb] = res[18 * sb + slot];
            }
            let from = slot * 32 * nch + ch;
            if from < out.len() {
                c.synth.slot(&s, &mut out[from..], nch);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::f64::consts::PI;

    /// Every big-values table and count1 table A: a complete prefix code (Kraft's sum exactly 1,
    /// no code word beginning another), its every symbol read back from its own code word.
    #[test]
    fn huffman_tables_are_complete_prefix_codes() {
        let mut all: Vec<(String, &[u16], &[u8], usize)> = (1..=24u8).filter_map(|n| tab::big_codes(n).map(|(c, l, d)| (format!("table {n}"), c, l, d))).collect();
        all.push(("count1 A".into(), &tab::CODES_A[..], &tab::LENS_A[..], 4));
        assert_eq!(all.len(), 16);
        for (name, codes, lens, dim) in all {
            assert!(dim * dim == codes.len() || (name == "count1 A" && codes.len() == 16), "{name}");
            // Kraft's sum, in units of 2^-24
            let kraft: u64 = lens.iter().map(|&l| 1u64 << (24 - l)).sum();
            assert_eq!(kraft, 1 << 24, "{name}: Kraft's sum");
            assert!(codes.iter().zip(lens).all(|(&c, &l)| (c as u32) < 1 << l), "{name}: a code word longer than its length");
            let tree = Tree::build(codes, lens).unwrap_or_else(|e| panic!("{name}: {e}"));
            for (sym, (&c, &l)) in codes.iter().zip(lens).enumerate() {
                let bytes = ((c as u32) << (32 - l)).to_be_bytes();
                let mut r = Bits::new(&bytes);
                assert_eq!(tree.decode(&mut r), Some(sym), "{name}: symbol {sym}");
                assert_eq!(r.pos, l as usize, "{name}: symbol {sym}'s length");
            }
        }
    }

    /// The fast inverse MDCTs are the standard's formula (2.4.3.4.10.2) summed as written.
    #[test]
    fn imdct_is_the_formula() {
        let mut seed = 3;
        for _ in 0..20 {
            let x: Vec<f32> = (0..18).map(|_| crate::synth::tests::noise(&mut seed)).collect();
            let mut fast = [0f32; 36];
            imdct36(&x, &mut fast);
            for i in 0..36 {
                let want: f64 = (0..18).map(|k| x[k] as f64 * (PI / 72.0 * (2 * i + 1 + 18) as f64 * (2 * k + 1) as f64).cos()).sum();
                assert!((fast[i] as f64 - want).abs() < 1e-5, "long {i}: {} {want}", fast[i]);
            }
            let mut short = [0f32; 12];
            imdct12(&x[..6], &mut short);
            for i in 0..12 {
                let want: f64 = (0..6).map(|k| x[k] as f64 * (PI / 24.0 * (2 * i + 1 + 6) as f64 * (2 * k + 1) as f64).cos()).sum();
                assert!((short[i] as f64 - want).abs() < 1e-5, "short {i}");
            }
        }
    }

    /// The windows as the standard writes them; and a long block's window and its neighbour's
    /// overlap to a constant (Princen-Bradley: w[i]^2 + w[i + 18]^2 = 1), so a steady signal
    /// passes the transform unchanged.
    #[test]
    fn windows_overlap_to_one() {
        let t = tables();
        for i in 0..18 {
            let a = t.win[0][i];
            let b = t.win[0][i + 18];
            assert!((a * a + b * b - 1.0).abs() < 1e-6);
            // a start block's second half meets a short block's first window
            let s = t.win[1][i + 18];
            let next = if i >= 6 && i < 18 { t.win[3][i - 6] } else { 0.0 };
            if i < 6 {
                assert_eq!(s, 1.0);
            } else if i >= 12 {
                assert_eq!(s, 0.0, "{i}");
            } else {
                assert!((s * s + next * next - 1.0).abs() < 1e-6, "{i}");
            }
        }
        assert_eq!(t.win[2][..6], [0.0; 6]);
        assert!((t.win[0][0] - (PI / 72.0).sin() as f32).abs() < 1e-7);
    }
}

/// What a stream's Layer III frames use (for tests: which parts of the decoder a file reached).
#[cfg(test)]
pub(crate) fn census(b: &[u8]) -> String {
    use std::collections::BTreeMap;
    let (s, e) = crate::mpeg::audio_span(b);
    let mut at = s;
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut add = |k: String| *kinds.entry(k).or_default() += 1;
    while let Some(h) = crate::mpeg::header(&b[..e], at) {
        let Some(len) = h.len() else { break };
        if h.layer == 3 && at + len <= e {
            let side_at = 4 + if h.crc { 2 } else { 0 };
            if let Some(side) = side_info(&h, &b[at + side_at..at + side_at + h.side_len()]) {
                add(format!("mode {} ext {}", h.mode, h.mode_ext));
                for gr in 0..if h.version == Version::Mpeg1 { 2 } else { 1 } {
                    for ch in 0..h.channels() as usize {
                        let g = side.gr[gr][ch];
                        add(format!("block {}{}", g.block_type, if g.mixed { " mixed" } else { "" }));
                        for t in g.table {
                            add(format!("table {t:02}"));
                        }
                        if g.scalefac_scale {
                            add("scalefac_scale".into());
                        }
                        if g.preflag {
                            add("preflag".into());
                        }
                        if g.count1_b {
                            add("count1 B".into());
                        }
                    }
                }
                if side.scfsi.iter().flatten().any(|&x| x) {
                    add("scfsi".into());
                }
                if side.main_data_begin > 0 {
                    add("reservoir".into());
                }
            }
        }
        at += len;
    }
    kinds.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join(", ")
}
