//! MPEG audio checked with streams made here, bit by bit, with nothing from outside: a small
//! Layer III writer (side information, scale factors, Huffman codes with linbits and both count1
//! tables, main data placed in the bit reservoir, the CRC, a Xing header with LAME's tag) and a
//! slow decoder written again straight from the standard's formulas (requantization by its
//! equation, the stereo rules, the reordering of short blocks, the alias butterflies, the inverse
//! MDCT summed as written, the windows, the synthesis's own steps), all in f64. The fast decoder
//! must give the slow one's samples.

use std::f64::consts::PI;

use crate::mp3_tables as tab;
use crate::mpeg::{self, header, Reader};
use crate::stream;
use crate::synth::tests::Slow;

// ---------------------------------------------------------------- writing bits

#[derive(Default, Clone, Debug)]
struct W {
    b: Vec<u8>,
    n: usize,
}

impl W {
    fn put(&mut self, v: u32, bits: u32) {
        for i in (0..bits).rev() {
            if self.n % 8 == 0 {
                self.b.push(0);
            }
            if (v >> i) & 1 == 1 {
                let k = self.n / 8;
                self.b[k] |= 0x80 >> (self.n % 8);
            }
            self.n += 1;
        }
    }

    fn bit(&self, i: usize) -> u32 {
        ((self.b[i / 8] >> (7 - i % 8)) & 1) as u32
    }

    fn append(&mut self, o: &W) {
        for i in 0..o.n {
            self.put(o.bit(i), 1);
        }
    }
}

/// Numbers that are the same every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn below(&mut self, n: u32) -> u32 {
        if n == 0 {
            0
        } else {
            self.next() % n
        }
    }
}

// ---------------------------------------------------------------- a granule and a stream

/// One granule of one channel, as it is to be written.
#[derive(Clone, Debug)]
struct G {
    gain: u32,
    sfc: u32,
    bt: u8,
    mixed: bool,
    sbg: [u32; 3],
    scale: bool,
    preflag: bool,
    sf_l: [u8; 22],
    sf_s: [[u8; 3]; 13],
    v: Vec<i32>,
    table: u8,
    /// Where the count1 quadruples begin (every value after it -1, 0 or 1); None: none.
    count1: Option<usize>,
    count1_b: bool,
}

impl Default for G {
    fn default() -> G {
        G { gain: 180, sfc: 0, bt: 0, mixed: false, sbg: [0; 3], scale: false, preflag: false, sf_l: [0; 22], sf_s: [[0; 3]; 13], v: vec![0; 576], table: 15, count1: None, count1_b: false }
    }
}

#[derive(Clone, Copy, Debug)]
struct Fmt {
    /// 1, 2 or 25.
    version: u8,
    rate: u32,
    kbps: u32,
    mode: u8,
    ext: u8,
    crc: bool,
    /// Free format: every frame this long.
    free: usize,
}

impl Fmt {
    fn new(version: u8, rate: u32, kbps: u32, mode: u8) -> Fmt {
        Fmt { version, rate, kbps, mode, ext: 0, crc: false, free: 0 }
    }
    fn mpeg1(&self) -> bool {
        self.version == 1
    }
    fn nch(&self) -> usize {
        if self.mode == 3 {
            1
        } else {
            2
        }
    }
    fn ngr(&self) -> usize {
        if self.mpeg1() {
            2
        } else {
            1
        }
    }
    fn spf(&self) -> usize {
        576 * self.ngr()
    }
    fn ri(&self) -> usize {
        tab::RATES.iter().position(|&r| r == self.rate).unwrap()
    }
    fn head(&self) -> [u8; 4] {
        let v: u8 = match self.version {
            1 => 3,
            2 => 2,
            _ => 0,
        };
        let ri = (self.ri() % 3) as u8;
        let kb: &[u32] = if self.mpeg1() { &[0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320] } else { &[0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160] };
        let bi = if self.free > 0 { 0 } else { kb.iter().position(|&k| k == self.kbps).expect("a bitrate") as u8 };
        [0xFF, 0xE0 | v << 3 | 1 << 1 | if self.crc { 0 } else { 1 }, bi << 4 | ri << 2, self.mode << 6 | self.ext << 4]
    }
    fn len(&self) -> usize {
        if self.free > 0 {
            self.free
        } else {
            header(&self.head(), 0).unwrap().len().unwrap()
        }
    }
    fn side_len(&self) -> usize {
        header(&self.head(), 0).unwrap().side_len()
    }
}

/// MPEG-2's bits of each group of scale factors and the table of their numbers.
fn lsf_slen(sfc: u32, right_is: bool) -> ([u32; 4], usize) {
    if right_is {
        let i = sfc >> 1;
        if i < 180 {
            ([i / 36, (i % 36) / 6, (i % 36) % 6, 0], 3)
        } else if i < 244 {
            let i = i - 180;
            ([(i % 64) >> 4, (i % 16) >> 2, i % 4, 0], 4)
        } else {
            let i = i - 244;
            ([i / 3, i % 3, 0, 0], 5)
        }
    } else if sfc < 400 {
        ([(sfc >> 4) / 5, (sfc >> 4) % 5, (sfc & 15) >> 2, sfc & 3], 0)
    } else if sfc < 500 {
        let s = sfc - 400;
        ([(s >> 2) / 5, (s >> 2) % 5, s & 3, 0], 1)
    } else {
        let s = sfc - 500;
        ([s / 3, s % 3, 0, 0], 2)
    }
}

/// MPEG-2: each long band's bits (for the right channel's illegal intensity position).
fn lsf_band_bits(sfc: u32, right_is: bool) -> [u32; 22] {
    let (slen, t) = lsf_slen(sfc, right_is);
    let nr = tab::NR_OF_SFB[t][0];
    let mut out = [0u32; 22];
    let mut k = 0;
    for i in 0..4 {
        for _ in 0..nr[i] {
            out[k] = slen[i];
            k += 1;
        }
    }
    out
}

fn write_scalefactors(w: &mut W, g: &G, f: &Fmt, gr: usize, scfsi: [bool; 4], right_is: bool) {
    if f.mpeg1() {
        let [s1, s2] = tab::SLEN[g.sfc as usize];
        let (s1, s2) = (s1 as u32, s2 as u32);
        if g.bt == 2 {
            let first = if g.mixed {
                for sfb in 0..8 {
                    w.put(g.sf_l[sfb] as u32, s1);
                }
                3
            } else {
                0
            };
            for sfb in first..12 {
                for win in 0..3 {
                    w.put(g.sf_s[sfb][win] as u32, if sfb < 6 { s1 } else { s2 });
                }
            }
        } else {
            for (k, (a, b)) in [(0, 6), (6, 11), (11, 16), (16, 21)].into_iter().enumerate() {
                if gr == 1 && scfsi[k] {
                    continue;
                }
                for sfb in a..b {
                    w.put(g.sf_l[sfb] as u32, if k < 2 { s1 } else { s2 });
                }
            }
        }
    } else {
        let (slen, t) = lsf_slen(g.sfc, right_is);
        let col = match (g.bt, g.mixed) {
            (2, false) => 1,
            (2, true) => 2,
            _ => 0,
        };
        let nr = tab::NR_OF_SFB[t][col];
        let mut vals = Vec::new();
        if g.bt == 2 {
            if g.mixed {
                vals.extend(g.sf_l[..6].iter().copied());
            }
            for sfb in if g.mixed { 3 } else { 0 }..12 {
                vals.extend(g.sf_s[sfb]);
            }
        } else {
            vals.extend(g.sf_l[..21].iter().copied());
        }
        let mut k = 0;
        for i in 0..4 {
            for _ in 0..nr[i] {
                w.put(vals[k] as u32, slen[i]);
                k += 1;
            }
        }
    }
}

fn put_pair(w: &mut W, t: u8, x: i32, y: i32) {
    let (code, linbits) = tab::BIG_TABLES[t as usize];
    if code == 0 {
        assert!(x == 0 && y == 0);
        return;
    }
    let (codes, lens, dim) = tab::big_codes(code).unwrap();
    let cap = |v: i32| -> u32 {
        let a = v.unsigned_abs();
        if linbits > 0 {
            a.min(15)
        } else {
            assert!((a as usize) < dim, "{v} in table {t}");
            a
        }
    };
    let (a, b) = (cap(x), cap(y));
    let sym = a as usize * dim + b as usize;
    w.put(codes[sym] as u32, lens[sym] as u32);
    for (v, c) in [(x, a), (y, b)] {
        if linbits > 0 && c == 15 {
            w.put(v.unsigned_abs() - 15, linbits as u32);
        }
        if v != 0 {
            w.put((v < 0) as u32, 1);
        }
    }
}

/// The Huffman part of a granule; its big_values.
fn write_values(w: &mut W, g: &G) -> usize {
    let last = g.v.iter().rposition(|&v| v != 0).map_or(0, |p| p + 1);
    let c1 = g.count1.unwrap_or(last + last % 2).min(576);
    assert!(c1 % 2 == 0);
    for i in (0..c1).step_by(2) {
        put_pair(w, g.table, g.v[i], g.v[i + 1]);
    }
    let mut i = c1;
    while i < last {
        let q: Vec<i32> = (0..4).map(|k| g.v.get(i + k).copied().unwrap_or(0)).collect();
        assert!(q.iter().all(|v| v.abs() <= 1), "count1 values");
        let code = q.iter().fold(0usize, |a, &v| a << 1 | (v != 0) as usize);
        if g.count1_b {
            w.put(!code as u32 & 15, 4);
        } else {
            w.put(tab::CODES_A[code] as u32, tab::LENS_A[code] as u32);
        }
        for &v in &q {
            if v != 0 {
                w.put((v < 0) as u32, 1);
            }
        }
        i += 4;
    }
    c1 / 2
}

/// One frame's granules (granule, channel), with each channel's scfsi.
#[derive(Clone, Debug)]
struct Frame {
    g: Vec<Vec<G>>,
    scfsi: [[bool; 4]; 2],
}

impl Frame {
    fn new(g: Vec<Vec<G>>) -> Frame {
        Frame { g, scfsi: [[false; 4]; 2] }
    }
}

/// A frame's side information.
fn side_info(f: &Fmt, mdb: usize, fr: &Frame, sizes: &[Vec<(usize, usize)>]) -> W {
    let mut w = W::default();
    w.put(mdb as u32, if f.mpeg1() { 9 } else { 8 });
    w.put(0, match (f.mpeg1(), f.nch()) {
        (true, 1) => 5,
        (true, _) => 3,
        (false, 1) => 1,
        (false, _) => 2,
    });
    if f.mpeg1() {
        for ch in 0..f.nch() {
            for k in 0..4 {
                w.put(fr.scfsi[ch][k] as u32, 1);
            }
        }
    }
    for gr in 0..f.ngr() {
        for ch in 0..f.nch() {
            let g = &fr.g[gr][ch];
            let (p23, big) = sizes[gr][ch];
            w.put(p23 as u32, 12);
            w.put(big as u32, 9);
            w.put(g.gain, 8);
            w.put(g.sfc, if f.mpeg1() { 4 } else { 9 });
            w.put((g.bt != 0) as u32, 1);
            if g.bt != 0 {
                w.put(g.bt as u32, 2);
                w.put(g.mixed as u32, 1);
                w.put(g.table as u32, 5);
                w.put(g.table as u32, 5);
                for s in g.sbg {
                    w.put(s, 3);
                }
            } else {
                for _ in 0..3 {
                    w.put(g.table as u32, 5);
                }
                w.put(7, 4);
                w.put(7, 3);
            }
            if f.mpeg1() {
                w.put(g.preflag as u32, 1);
            }
            w.put(g.scale as u32, 1);
            w.put(g.count1_b as u32, 1);
        }
    }
    assert_eq!(w.n, f.side_len() * 8);
    w
}

/// A stream of frames; `reservoir`: each frame's main data begins as early as the frames before
/// leave room (511 bytes back at most, 255 in MPEG-2).
fn build(f: &Fmt, frames: &[Frame], reservoir: bool) -> Vec<u8> {
    let len = f.len();
    let side_at = 4 + if f.crc { 2 } else { 0 };
    let main_at = side_at + f.side_len();
    let cap = len - main_at;
    let most = if f.mpeg1() { 511 } else { 255 };
    let mut main = vec![0u8; cap * frames.len()];
    let mut free_from = 0usize;
    let mut sides = Vec::new();
    for (i, fr) in frames.iter().enumerate() {
        let mut data = W::default();
        let mut sizes = Vec::new();
        for gr in 0..f.ngr() {
            let mut row = Vec::new();
            for ch in 0..f.nch() {
                let right_is = !f.mpeg1() && ch == 1 && f.mode == 1 && f.ext & 1 != 0;
                let mut w = W::default();
                write_scalefactors(&mut w, &fr.g[gr][ch], f, gr, fr.scfsi[ch], right_is);
                let big = write_values(&mut w, &fr.g[gr][ch]);
                row.push((w.n, big));
                data.append(&w);
            }
            sizes.push(row);
        }
        let a = i * cap;
        let mdb = if reservoir { (a - free_from.min(a)).min(most) } else { 0 };
        let start = a - mdb;
        assert!(start + data.b.len() <= a + cap, "frame {i}: {} bytes of main data, room for {}", data.b.len(), a + cap - start);
        main[start..start + data.b.len()].copy_from_slice(&data.b);
        free_from = start + data.b.len();
        sides.push(side_info(f, mdb, fr, &sizes));
    }
    let mut out = Vec::new();
    for (i, side) in sides.iter().enumerate() {
        let mut frame = f.head().to_vec();
        if f.crc {
            frame.extend([0, 0]);
        }
        frame.extend(&side.b);
        frame.extend(&main[i * cap..(i + 1) * cap]);
        if f.crc {
            let crc = mpeg::crc16(&frame[6..], side.n, mpeg::crc16(&frame[2..4], 16, 0xFFFF));
            frame[4..6].copy_from_slice(&crc.to_be_bytes());
        }
        assert_eq!(frame.len(), len);
        out.extend(frame);
    }
    out
}

// ---------------------------------------------------------------- the slow decoder

const PRETAB: [f64; 22] = [0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 1., 1., 1., 1., 2., 2., 3., 3., 3., 2., 0.];

enum Place {
    Long(usize),
    /// Band, window, the line in the window's spectrum.
    Short(usize, usize, usize),
}

fn place(g: &G, ri: usize, i: usize) -> Place {
    let l = &tab::SFB_LONG[ri];
    let s = &tab::SFB_SHORT[ri];
    if g.bt != 2 || (g.mixed && i < 36) {
        Place::Long((0..22).rev().find(|&k| l[k] as usize <= i).unwrap())
    } else {
        let k = (0..13).rev().find(|&k| 3 * s[k] as usize <= i).unwrap();
        let width = (s[k + 1] - s[k]) as usize;
        let off = i - 3 * s[k] as usize;
        Place::Short(k, off / width, s[k] as usize + off % width)
    }
}

/// 2.4.3.4.7's equation, line by line.
fn ref_xr(g: &G, ri: usize) -> Vec<f64> {
    (0..576)
        .map(|i| {
            let v = g.v[i];
            if v == 0 {
                return 0.0;
            }
            let m = if g.scale { 1.0 } else { 0.5 };
            let e = match place(g, ri, i) {
                Place::Long(k) => 0.25 * (g.gain as f64 - 210.0) - m * (g.sf_l[k] as f64 + if g.preflag { PRETAB[k] } else { 0.0 }),
                Place::Short(k, w, _) => 0.25 * (g.gain as f64 - 210.0 - 8.0 * g.sbg[w] as f64) - m * g.sf_s[k][w] as f64,
            };
            v.signum() as f64 * (v.abs() as f64).powf(4.0 / 3.0) * 2f64.powf(e)
        })
        .collect()
}

/// Mid/side and intensity stereo as the standard says (long blocks for intensity).
fn ref_stereo(f: &Fmt, right: &G, xr: &mut [Vec<f64>]) {
    if f.mode != 1 {
        return;
    }
    let ms = f.ext & 2 != 0;
    let ms_line = |xr: &mut [Vec<f64>], i: usize| {
        let (m, s) = (xr[0][i], xr[1][i]);
        xr[0][i] = (m + s) / 2f64.sqrt();
        xr[1][i] = (m - s) / 2f64.sqrt();
    };
    if f.ext & 1 == 0 {
        if ms {
            for i in 0..576 {
                ms_line(xr, i);
            }
        }
        return;
    }
    assert!(right.bt != 2, "the slow decoder's intensity stereo is for long blocks");
    let l = &tab::SFB_LONG[f.ri()];
    let last = right.v.iter().rposition(|&v| v != 0).map_or(0, |p| p + 1);
    let first = (0..22).find(|&k| l[k] as usize >= last).unwrap_or(22);
    let bits = lsf_band_bits(right.sfc, true);
    let io = if right.sfc & 1 == 0 { 2f64.powf(-0.25) } else { 2f64.powf(-0.5) };
    for sfb in 0..22 {
        let k = sfb.min(20);
        let pos = right.sf_l[k] as u32;
        let factors = if sfb < first {
            None
        } else if f.mpeg1() {
            (pos < 7).then(|| {
                if pos == 6 {
                    (1.0, 0.0)
                } else {
                    let r = (pos as f64 * PI / 12.0).tan();
                    (r / (1.0 + r), 1.0 / (1.0 + r))
                }
            })
        } else if pos >= (1 << bits[k]) - 1 {
            None
        } else if pos == 0 {
            Some((1.0, 1.0))
        } else if pos % 2 == 1 {
            Some((io.powf(((pos + 1) / 2) as f64), 1.0))
        } else {
            Some((1.0, io.powf((pos / 2) as f64)))
        };
        for i in l[sfb] as usize..l[sfb + 1] as usize {
            match factors {
                Some((kl, kr)) => {
                    let v = xr[0][i];
                    xr[0][i] = v * kl;
                    xr[1][i] = v * kr;
                }
                None if ms => ms_line(xr, i),
                None => {}
            }
        }
    }
}

fn ref_window(bt: u8, i: usize) -> f64 {
    let long = (PI / 36.0 * (i as f64 + 0.5)).sin();
    match bt {
        1 => match i {
            0..=17 => long,
            18..=23 => 1.0,
            24..=29 => (PI / 12.0 * (i as f64 - 18.0 + 0.5)).sin(),
            _ => 0.0,
        },
        3 => match i {
            0..=5 => 0.0,
            6..=11 => (PI / 12.0 * (i as f64 - 6.0 + 0.5)).sin(),
            12..=17 => 1.0,
            _ => long,
        },
        _ => long,
    }
}

struct Ref {
    ov: Vec<Vec<f64>>,
    syn: Vec<Slow>,
}

impl Ref {
    fn new() -> Ref {
        Ref { ov: vec![vec![0.0; 576]; 2], syn: vec![Slow::default(), Slow::default()] }
    }

    /// Reordering, alias reduction, the inverse MDCT, the windows, overlap, frequency inversion
    /// and the synthesis, as written in 2.4.3.4.10 and Annex A.
    fn hybrid(&mut self, ch: usize, g: &G, ri: usize, xr: &[f64], out: &mut [f64], nch: usize) {
        let mut long = vec![[0f64; 18]; 32];
        let mut short = vec![[[0f64; 6]; 3]; 32];
        let is_long = |sb: usize| g.bt != 2 || (g.mixed && sb < 2);
        for i in 0..576 {
            match place(g, ri, i) {
                Place::Long(_) => long[i / 18][i % 18] = xr[i],
                Place::Short(_, w, f) => short[f / 6][w][f % 6] = xr[i],
            }
        }
        let c = [-0.6, -0.535, -0.33, -0.185, -0.095, -0.041, -0.0142, -0.0037f64];
        for sb in 1..32 {
            if !(is_long(sb) && is_long(sb - 1)) {
                continue;
            }
            for i in 0..8 {
                let cs = 1.0 / (1.0 + c[i] * c[i]).sqrt();
                let ca = c[i] * cs;
                let (a, b) = (long[sb - 1][17 - i], long[sb][i]);
                long[sb - 1][17 - i] = a * cs - b * ca;
                long[sb][i] = b * cs + a * ca;
            }
        }
        let mut res = vec![[0f64; 18]; 32];
        for sb in 0..32 {
            let mut z = [0f64; 36];
            if is_long(sb) {
                let bt = if g.bt == 2 { 0 } else { g.bt };
                for (i, zi) in z.iter_mut().enumerate() {
                    let x: f64 = (0..18).map(|k| long[sb][k] * (PI / 72.0 * (2 * i + 19) as f64 * (2 * k + 1) as f64).cos()).sum();
                    *zi = x * ref_window(bt, i);
                }
            } else {
                for w in 0..3 {
                    for i in 0..12 {
                        let y: f64 = (0..6).map(|k| short[sb][w][k] * (PI / 24.0 * (2 * i + 7) as f64 * (2 * k + 1) as f64).cos()).sum();
                        z[6 + 6 * w + i] += y * (PI / 12.0 * (i as f64 + 0.5)).sin();
                    }
                }
            }
            for i in 0..18 {
                let mut v = z[i] + self.ov[ch][sb * 18 + i];
                self.ov[ch][sb * 18 + i] = z[18 + i];
                if sb % 2 == 1 && i % 2 == 1 {
                    v = -v;
                }
                res[sb][i] = v;
            }
        }
        for t in 0..18 {
            let s: [f64; 32] = std::array::from_fn(|sb| res[sb][t]);
            let o = self.syn[ch].slot(&s);
            for j in 0..32 {
                out[(t * 32 + j) * nch + ch] = o[j];
            }
        }
    }
}

/// The slow decoder's samples of a stream given as its frames.
fn reference(f: &Fmt, frames: &[Frame]) -> Vec<f64> {
    let nch = f.nch();
    let mut r = Ref::new();
    let mut out = Vec::new();
    for fr in frames {
        for gr in 0..f.ngr() {
            let mut xr: Vec<Vec<f64>> = (0..nch).map(|ch| ref_xr(&fr.g[gr][ch], f.ri())).collect();
            if nch == 2 {
                ref_stereo(f, &fr.g[gr][1], &mut xr);
            }
            let at = out.len();
            out.resize(at + 576 * nch, 0.0);
            for ch in 0..nch {
                r.hybrid(ch, &fr.g[gr][ch], f.ri(), &xr[ch], &mut out[at..], nch);
            }
        }
    }
    out
}

/// The fast decoder's samples (and how many frames it found damaged).
fn decoded(b: &[u8]) -> (Vec<f32>, u64) {
    let mut r = Reader::open(b).unwrap();
    let mut out = Vec::new();
    while let Some(block) = r.next(b) {
        out.extend(block.unwrap());
    }
    (out, r.damaged)
}

fn largest_difference(a: &[f32], b: &[f64]) -> f64 {
    assert_eq!(a.len(), b.len(), "how many samples");
    a.iter().zip(b).map(|(x, y)| (*x as f64 - y).abs()).fold(0.0, f64::max)
}

/// A granule of random values in its first `lines` lines (and count1 quadruples after them),
/// random scale factors within their bits, random gains.
fn random_g(rng: &mut Rng, f: &Fmt, bt: u8, mixed: bool, lines: usize, table: u8, right_is: bool) -> G {
    let mut g = G { bt, mixed, table, gain: 165 + rng.below(25), scale: rng.below(2) == 1, ..G::default() };
    g.count1_b = rng.below(2) == 1;
    if f.mpeg1() {
        g.sfc = rng.below(16);
        let [s1, s2] = tab::SLEN[g.sfc as usize];
        for sfb in 0..21 {
            g.sf_l[sfb] = rng.below(1 << if sfb < 11 { s1 } else { s2 }) as u8;
        }
        for sfb in 0..12 {
            for w in 0..3 {
                g.sf_s[sfb][w] = rng.below(1 << if sfb < 6 { s1 } else { s2 }) as u8;
            }
        }
        if mixed {
            for sfb in 0..8 {
                g.sf_l[sfb] = rng.below(1 << s1) as u8;
            }
        }
        g.preflag = bt != 2 && rng.below(2) == 1;
    } else {
        g.sfc = rng.below(512);
        let (slen, t) = lsf_slen(g.sfc, right_is);
        let col = match (bt, mixed) {
            (2, false) => 1,
            (2, true) => 2,
            _ => 0,
        };
        let nr = tab::NR_OF_SFB[t][col];
        let mut bits = Vec::new();
        for i in 0..4 {
            bits.extend(std::iter::repeat_n(slen[i], nr[i] as usize));
        }
        let mut it = bits.into_iter();
        if bt == 2 {
            if mixed {
                for sfb in 0..6 {
                    g.sf_l[sfb] = rng.below(1 << it.next().unwrap()) as u8;
                }
            }
            for sfb in if mixed { 3 } else { 0 }..12 {
                for w in 0..3 {
                    g.sf_s[sfb][w] = rng.below(1 << it.next().unwrap()) as u8;
                }
            }
        } else {
            for sfb in 0..21 {
                g.sf_l[sfb] = rng.below(1 << it.next().unwrap()) as u8;
            }
        }
        g.preflag = !right_is && g.sfc >= 500;
    }
    for s in g.sbg.iter_mut() {
        *s = rng.below(4);
    }
    let (code, linbits) = tab::BIG_TABLES[table as usize];
    let top = if linbits > 0 { 15 + ((1u32 << linbits) - 1).min(100) } else { tab::big_codes(code).map_or(1, |c| c.2) as u32 - 1 };
    for i in 0..lines {
        if rng.below(3) > 0 {
            let a = rng.below(top + 1) as i32;
            g.v[i] = if rng.below(2) == 0 { a } else { -a };
        }
    }
    let c1 = lines + lines % 2;
    g.count1 = Some(c1);
    for i in c1..(c1 + 24).min(576) {
        g.v[i] = [0, 1, -1][rng.below(3) as usize];
    }
    g
}

fn frames_of(f: &Fmt, n: usize, mut make: impl FnMut(usize, usize, usize) -> G) -> Vec<Frame> {
    (0..n).map(|i| Frame::new((0..f.ngr()).map(|gr| (0..f.nch()).map(|ch| make(i, gr, ch)).collect()).collect())).collect()
}

fn same_as_the_standard(name: &str, f: &Fmt, frames: &[Frame], reservoir: bool) {
    let b = build(f, frames, reservoir);
    let (got, damaged) = decoded(&b);
    assert_eq!(damaged, 0, "{name}");
    let want = reference(f, frames);
    let d = largest_difference(&got, &want);
    let peak = want.iter().fold(0f64, |m, v| m.max(v.abs()));
    eprintln!("{name}: {} samples, peak {peak:.3}, largest difference from the slow decoder {d:.2e}", got.len());
    assert!(peak > 0.01, "{name}: some sound");
    assert!(d < 2e-4 * peak.max(1.0), "{name}: {d}");
}

// ---------------------------------------------------------------- against the standard

#[test]
fn long_blocks_are_the_standards() {
    let mut rng = Rng(1);
    for (f, table, lines) in [(Fmt::new(1, 48_000, 320, 0), 15u8, 120), (Fmt::new(1, 44_100, 320, 3), 13, 120), (Fmt::new(1, 32_000, 320, 2), 24, 100), (Fmt::new(1, 48_000, 320, 0), 31, 50), (Fmt::new(1, 48_000, 320, 3), 7, 120), (Fmt::new(1, 48_000, 320, 3), 1, 200)] {
        let frames = frames_of(&f, 4, |_, _, _| random_g(&mut rng, &f, 0, false, lines, table, false));
        same_as_the_standard(&format!("long blocks, {} Hz, table {table}", f.rate), &f, &frames, true);
    }
}

#[test]
fn short_start_stop_and_mixed_blocks_are_the_standards() {
    let mut rng = Rng(2);
    let f = Fmt::new(1, 48_000, 320, 3);
    // a long block, a start, three short, a mixed, a stop, a long: every pair of neighbours
    let kinds = [(0u8, false), (1, false), (2, false), (2, false), (2, true), (2, false), (3, false), (0, false)];
    let frames = frames_of(&f, 4, |i, gr, _| {
        let (bt, mixed) = kinds[i * 2 + gr];
        random_g(&mut rng, &f, bt, mixed, 150, 15, false)
    });
    same_as_the_standard("short, start, stop and mixed blocks", &f, &frames, true);
}

#[test]
fn mid_side_stereo_is_the_standards() {
    let mut rng = Rng(3);
    let mut f = Fmt::new(1, 44_100, 320, 1);
    f.ext = 2;
    let frames = frames_of(&f, 3, |i, _, _| random_g(&mut rng, &f, if i == 1 { 2 } else { 0 }, false, 100, 15, false));
    same_as_the_standard("mid/side stereo", &f, &frames, true);
}

#[test]
fn intensity_stereo_is_the_standards() {
    for (version, rate, ext) in [(1u8, 48_000u32, 1u8), (1, 48_000, 3), (2, 24_000, 1), (2, 22_050, 3)] {
        let mut rng = Rng(4 + ext as u64);
        let mut f = Fmt::new(version, rate, if version == 1 { 320 } else { 160 }, 1);
        f.ext = ext;
        let frames = frames_of(&f, 3, |i, _, ch| {
            let right_is = version != 1 && ch == 1;
            // the left channel full; the right one only low, its scale factors above it the
            // intensity positions (every one, the illegal one too)
            let mut g = random_g(&mut rng, &f, 0, false, if ch == 0 { 140 } else { 20 }, 15, right_is);
            if ch == 1 {
                g.count1 = Some(20);
                g.v[20..].fill(0);
                if version == 1 {
                    g.sfc = 13; // 3 and 3 bits
                    for sfb in 0..21 {
                        g.sf_l[sfb] = ((sfb + i) % 8) as u8;
                    }
                    g.preflag = false;
                } else {
                    let bits = lsf_band_bits(g.sfc, true);
                    for sfb in 0..21 {
                        g.sf_l[sfb] = ((sfb + i) % (1 << bits[sfb])) as u8;
                    }
                }
            }
            g
        });
        same_as_the_standard(&format!("intensity stereo, MPEG-{version}, mode extension {ext}"), &f, &frames, true);
    }
}

#[test]
fn mpeg2_and_mpeg25_are_the_standards() {
    let mut rng = Rng(6);
    for (version, rate, kbps) in [(2u8, 22_050u32, 160u32), (2, 16_000, 160), (25, 11_025, 160), (25, 8_000, 160)] {
        let f = Fmt::new(version, rate, kbps, 3);
        let frames = frames_of(&f, 6, |i, _, _| {
            let bt = [0u8, 1, 2, 3, 0, 0][i];
            random_g(&mut rng, &f, bt, false, 80, 15, false)
        });
        same_as_the_standard(&format!("MPEG-{version} at {rate} Hz"), &f, &frames, true);
    }
}

/// A single spectral line: a sine in one subband, its loudness as the gain says.
#[test]
fn a_single_line_is_a_tone() {
    let f = Fmt::new(1, 48_000, 128, 3);
    let frames = frames_of(&f, 8, |_, _, _| {
        let mut g = G { gain: 210 - 4 * 8, ..G::default() };
        // line 100: subband 5, 375 Hz into it: about (100 + 0.5) * 24000 / 576 = 4188 Hz
        g.v[100] = 8;
        g
    });
    same_as_the_standard("one line", &f, &frames, false);
    let (got, _) = decoded(&build(&f, &frames, false));
    // after the first granules, a steady tone: count its zero crossings over the last frames
    let tail = &got[576 * 6..];
    let crossings = tail.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
    let hz = crossings as f64 / 2.0 / (tail.len() as f64 / 48_000.0);
    eprintln!("one line: {hz:.0} Hz");
    assert!((hz - 4188.0).abs() < 60.0, "{hz}");
}

// ---------------------------------------------------------------- the stream around the frames

/// A plain stream for the tests that follow: 48 kHz stereo at 320 kbit/s, frames that differ.
fn plain(n: usize, seed: u64) -> (Fmt, Vec<Frame>) {
    let mut rng = Rng(seed);
    let f = Fmt::new(1, 48_000, 320, 0);
    let frames = frames_of(&f, n, |i, _, _| random_g(&mut rng, &f, if i % 5 == 3 { 2 } else { 0 }, false, 100, 15, false));
    (f, frames)
}

#[test]
fn the_reservoir_reaches_across_frames() {
    let (f, frames) = plain(8, 10);
    let with = build(&f, &frames, true);
    let without = build(&f, &frames, false);
    // the reservoir is used: some frame's data begins before it
    let begins: Vec<u32> = with.chunks(f.len()).map(|fr| (fr[4] as u32) << 1 | (fr[5] >> 7) as u32).collect();
    assert!(begins.iter().any(|&b| b > 100), "{begins:?}");
    assert_eq!(decoded(&with).0, decoded(&without).0);
    // a stream that begins where the reservoir points before it (cut from another): the first
    // frame is silence, the rest as they were
    let cut = &with[f.len()..];
    let (got, _) = decoded(cut);
    let (whole, _) = decoded(&with);
    let per = f.spf() * 2;
    assert!(got[..per].iter().all(|&v| v == 0.0), "the first frame silence");
    assert_eq!(got[2 * per..], whole[3 * per..], "from the second frame after, the same");
}

#[test]
fn the_crc_is_checked() {
    let (mut f, frames) = plain(5, 11);
    let plain_out = decoded(&build(&f, &frames, false)).0;
    f.crc = true;
    let b = build(&f, &frames, false);
    let (with_crc, damaged) = decoded(&b);
    assert_eq!(damaged, 0);
    assert_eq!(with_crc, plain_out, "a frame with a CRC decodes the same");
    // a changed bit in frame 2's side information: that frame is silence, the others decode
    let mut bad = b.clone();
    bad[2 * f.len() + 10] ^= 0x04;
    let (out, damaged) = decoded(&bad);
    assert_eq!(damaged, 1);
    assert_eq!(out.len(), plain_out.len());
    let per = f.spf() * 2;
    assert_eq!(out[..2 * per], plain_out[..2 * per]);
    // a CRC every frame gets wrong (an encoder that writes them wrong): after eight, not looked at
    let many = plain(12, 12);
    let mut f2 = many.0;
    f2.crc = true;
    let mut w2 = build(&f2, &many.1, false);
    for k in 0..12 {
        w2[k * f2.len() + 4] ^= 0xFF;
    }
    let (_, d2) = decoded(&w2);
    assert_eq!(d2, 8, "eight frames, then the CRC is no longer believed");
}

#[test]
fn a_damaged_frame_is_silence_and_the_rest_plays() {
    let (f, frames) = plain(6, 13);
    let b = build(&f, &frames, false);
    let (whole, _) = decoded(&b);
    let per = f.spf() * 2;
    // frame 3's big_values made 511 (past 288): it cannot be right
    // (side information: main_data_begin 9 bits, private 3, scfsi 8, part2_3_length 12, then
    // big_values from its fifth byte)
    let mut bad = b.clone();
    let at = 3 * f.len() + 4;
    bad[at + 4] = 0xFF;
    bad[at + 5] |= 0x80;
    let (out, damaged) = decoded(&bad);
    assert!(damaged >= 1);
    assert_eq!(out.len(), whole.len(), "the time goes on");
    assert_eq!(out[..3 * per], whole[..3 * per]);
    // two frames after it everything is as it was
    assert_eq!(out[5 * per..], whole[5 * per..]);
    // the silence is quiet: the damaged frame's second granule is the first's tail, then nothing
    let quiet = out[3 * per + per / 2 + 16 * 32 * 2..4 * per].iter().fold(0f32, |m, v| m.max(v.abs()));
    assert!(quiet < 1e-3, "{quiet}");
    // garbage in the Huffman data of every frame: never a panic, never a hang
    let mut rng = Rng(5);
    for _ in 0..300 {
        let mut g = b.clone();
        for _ in 0..1 + rng.below(8) {
            let k = rng.below(g.len() as u32) as usize;
            g[k] = rng.below(256) as u8;
        }
        if let Ok(mut r) = Reader::open(&g) {
            let mut n = 0;
            while let Some(block) = r.next(&g) {
                assert!(block.is_ok());
                n += 1;
                assert!(n < 100);
            }
        }
    }
}

#[test]
fn junk_between_frames_is_stepped_over() {
    let (f, frames) = plain(6, 14);
    let b = build(&f, &frames, false);
    let (whole, _) = decoded(&b);
    let mut rng = Rng(9);
    let mut j = Vec::new();
    for (k, fr) in b.chunks(f.len()).enumerate() {
        j.extend(fr);
        // junk: random bytes, sync-like bytes, and a header with nothing after it
        for _ in 0..rng.below(40) {
            j.push(rng.below(256) as u8);
        }
        if k % 2 == 0 {
            j.extend([0xFF, 0xFB, 0x90, 0x44, 0xFF, 0xF3]);
        }
    }
    let (got, damaged) = decoded(&j);
    let first = got.iter().zip(&whole).position(|(a, b)| a != b);
    assert!(got.len() == whole.len() && first.is_none(), "the same sound: {} and {} samples, the first difference at {first:?}, {damaged} damaged", got.len(), whole.len());
    // and junk before the first frame (no tag)
    let mut front = vec![0x00, 0xFF, 0x12, 0xFF, 0xE0, 0x55];
    front.extend(&b);
    assert_eq!(decoded(&front).0, whole);
}

/// An ID3v2 tag of `size` bytes of padding (v2.4, its footer if asked).
fn id3v2(size: usize, footer: bool) -> Vec<u8> {
    let s = size as u32;
    let mut t = vec![b'I', b'D', b'3', 4, 0, if footer { 0x10 } else { 0 }, (s >> 21 & 0x7F) as u8, (s >> 14 & 0x7F) as u8, (s >> 7 & 0x7F) as u8, (s & 0x7F) as u8];
    t.extend(b"TIT2\0\0\0\x04\0\0\x03ab");
    t.resize(10 + size, 0);
    if footer {
        t.extend([b'3', b'D', b'I', 4, 0, 0x10]);
        t.extend(&[(s >> 21 & 0x7F) as u8, (s >> 14 & 0x7F) as u8, (s >> 7 & 0x7F) as u8, (s & 0x7F) as u8]);
    }
    t
}

#[test]
fn tags_at_both_ends_are_stepped_over() {
    let (f, frames) = plain(4, 15);
    let b = build(&f, &frames, true);
    let (whole, _) = decoded(&b);
    // an enormous tag (a 3 MB cover), a second one after it, ID3v1, APEv2, Lyrics3v2, and an
    // ID3v2 appended at the end with its footer
    let mut t = id3v2(3 << 20, false);
    t.extend(id3v2(100, true));
    t.extend(&b);
    let mut ape = b"APETAGEX".to_vec();
    ape.extend(2000u32.to_le_bytes());
    ape.extend(64u32.to_le_bytes()); // items and footer
    ape.extend(0u32.to_le_bytes());
    ape.extend(0x8000_0000u32.to_le_bytes());
    ape.extend([0u8; 8]);
    let mut apetag = ape.clone();
    apetag.extend(vec![0xFFu8; 32]); // items that look like sync words
    apetag.extend(&ape);
    t.extend(&apetag);
    t.extend(b"LYRICSBEGININD0000210");
    t.extend(b"000021LYRICS200");
    t.extend(id3v2(50, true));
    let mut v1 = b"TAG".to_vec();
    v1.resize(128, b' ');
    t.extend(v1);
    let (s, e) = mpeg::audio_span(&t);
    assert_eq!((s, e - s), ((3 << 20) + 10 + 120, b.len()), "the sound's place");
    assert_eq!(stream::kind(&t), Some(stream::Kind::Mp3));
    assert_eq!(decoded(&t).0, whole);
    // a file of tags only
    let only = id3v2(5000, false);
    assert_eq!(stream::kind(&only), Some(stream::Kind::Mp3));
    assert!(Reader::open(&only).is_err());
    assert!(stream::Decoder::open(only.into()).is_err());
    // a tag whose size says more than the file has
    let mut lying = id3v2(10, false);
    lying[6] = 0x7F;
    lying.extend(&b);
    assert!(Reader::open(&lying).is_err(), "everything is inside the tag it says");
}

#[test]
fn every_cut_never_panics() {
    let (f, frames) = plain(3, 16);
    let mut b = id3v2(30, false);
    b.extend(build(&f, &frames, true));
    let full = decoded(&b).0.len();
    for cut in 0..b.len() {
        let part = &b[..cut];
        if let Ok(mut r) = Reader::open(part) {
            let mut n = 0;
            while let Some(block) = r.next(part) {
                n += block.unwrap().len();
            }
            assert!(n <= full);
            r.seek(part, 1000);
            while r.next(part).is_some() {}
        }
    }
    // cut in the middle of the last frame: the whole frames before it, nothing of it
    let cut = &b[..b.len() - 100];
    assert_eq!(decoded(cut).0.len(), full / 3 * 2);
}

#[test]
fn free_format_is_read_by_where_the_next_frame_is() {
    let mut rng = Rng(17);
    let mut f = Fmt::new(1, 48_000, 0, 0);
    f.free = 1500; // 500 kbit/s
    let frames = frames_of(&f, 5, |_, _, _| random_g(&mut rng, &f, 0, false, 160, 24, false));
    same_as_the_standard("free format", &f, &frames, true);
}

/// A Xing (or Info) frame: frames, bytes, a table of contents, and LAME's tag with the delay and
/// padding.
fn xing(f: &Fmt, tag: &[u8; 4], frames: u32, bytes: u32, toc: &[u8; 100], gapless: Option<(u32, u32)>) -> Vec<u8> {
    let mut x = f.head().to_vec();
    x.resize(4 + f.side_len(), 0);
    x.extend(tag);
    x.extend(15u32.to_be_bytes());
    x.extend(frames.to_be_bytes());
    x.extend(bytes.to_be_bytes());
    x.extend(toc);
    x.extend(50u32.to_be_bytes());
    if let Some((d, p)) = gapless {
        let mut lame = b"LAME3.100".to_vec();
        lame.resize(21, 0);
        lame.extend([(d >> 4) as u8, ((d & 15) << 4 | p >> 8) as u8, p as u8]);
        x.extend(lame);
    }
    x.resize(f.len(), 0);
    x
}

#[test]
fn xing_and_lame_say_the_length_and_trim_it() {
    let (f, frames) = plain(10, 18);
    let body = build(&f, &frames, true);
    let (whole, _) = decoded(&body);
    let toc: [u8; 100] = std::array::from_fn(|i| (i * 256 / 100) as u8);
    let (delay, padding) = (576u32, 1200u32);
    let mut b = xing(&f, b"Info", 10, (body.len() + f.len()) as u32, &toc, Some((delay, padding)));
    b.extend(&body);
    let mut r = Reader::open(&b).unwrap();
    assert!(r.info_believed);
    assert_eq!(r.gapless, Some((delay, padding)));
    let total = 10 * 1152 - (delay + padding) as u64;
    assert_eq!(r.total, total);
    let mut got = Vec::new();
    while let Some(block) = r.next(&b) {
        got.extend(block.unwrap());
    }
    let from = (delay as usize + 529) * 2;
    assert_eq!(got.len(), total as usize * 2, "trimmed at both ends");
    assert_eq!(got[..], whole[from..from + got.len()]);
    // through the stream's Decoder too
    let mut d = stream::Decoder::open(b.clone().into()).unwrap();
    assert_eq!((d.kind, d.rate, d.channels, d.bits, d.total), (stream::Kind::Mp3, 48_000, 2, 0, total));
    let mut n = 0;
    while let Some(block) = d.next() {
        n += block.unwrap().len();
    }
    assert_eq!(n, got.len());
}

#[test]
fn lying_headers_are_not_believed() {
    let (f, frames) = plain(10, 19);
    let body = build(&f, &frames, false);
    let toc: [u8; 100] = std::array::from_fn(|i| (i * 256 / 100) as u8);
    for (frames_said, bytes_said) in [(u32::MAX, 0u32), (1, 0), (10, 50_000_000), (0, 0), (3, 3 * f.len() as u32)] {
        let mut b = xing(&f, b"Xing", frames_said, bytes_said, &toc, Some((4000, 4000)));
        b.extend(&body);
        let r = Reader::open(&b).unwrap();
        assert!(!r.info_believed, "{frames_said} {bytes_said}");
        // the length by bitrate, the start still trimmed by the delay
        assert_eq!(r.total, 10 * 1152 - 4000 - 529, "{frames_said}");
        let (got, _) = decoded(&b);
        assert_eq!(got.len(), (10 * 1152 - 4000 - 529) * 2);
    }
}

/// After a jump, what comes is the whole decode from where it says, sample for sample.
fn check_seeks(name: &str, b: &[u8], exact: bool) {
    let mut r = Reader::open(b).unwrap();
    let ch = r.channels as usize;
    let mut whole = Vec::new();
    while let Some(block) = r.next(b) {
        whole.extend(block.unwrap());
    }
    let total = (whole.len() / ch) as u64;
    assert_eq!(r.total, total, "{name}: the length said");
    for (k, want) in [0, 1, 1151, 1152, 5000, total / 2, total - 1, total, total + 10_000, 20_000, 3000].into_iter().enumerate() {
        // a fresh reader every other time: a jump before anything was played (by the table
        // alone), and after (where the frames are known)
        if k % 2 == 0 {
            r = Reader::open(b).unwrap();
        }
        let at = r.seek(b, want);
        let mut got = Vec::new();
        while got.len() < 2000 * ch {
            match r.next(b) {
                Some(block) => got.extend(block.unwrap()),
                None => break,
            }
        }
        let at = if exact {
            assert_eq!(at, want.min(total), "{name}: {want}");
            at
        } else {
            // a table's estimate: where the samples that came are found in the whole decode
            let probe = &got[..(256 * ch).min(got.len())];
            if probe.is_empty() {
                continue;
            }
            let found = (0..=(whole.len() - probe.len()) / ch).filter(|k| (*k as i64 - at as i64).abs() <= 2 * 1152).find(|k| probe.iter().zip(&whole[k * ch..]).all(|(a, b)| (a - b).abs() < 1e-6));
            let found = found.unwrap_or_else(|| panic!("{name}: {want}: what came after a jump to {at} is not near it"));
            eprintln!("{name}: {want}: said {at}, found at {found}");
            found as u64
        };
        let from = (at as usize * ch).min(whole.len());
        let n = got.len().min(whole.len() - from);
        assert_eq!(n, got.len(), "{name}: {want}: as many as are left");
        let d = got[..n].iter().zip(&whole[from..from + n]).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(d < 1e-6, "{name}: {want} at {at}: differs by {d}");
    }
}

#[test]
fn seeking_by_bitrate_by_count_and_by_table() {
    // constant bitrate, the reservoir used: primed by the frames before
    let (f, frames) = plain(30, 20);
    let cbr = build(&f, &frames, true);
    check_seeks("constant bitrate", &cbr, true);
    // a variable bitrate without a header: frames counted
    let mut rng = Rng(21);
    let mut vbr = Vec::new();
    let mut fmts = Vec::new();
    for k in 0..30 {
        let f = Fmt::new(1, 48_000, [320, 256, 192][k % 3], 0);
        let fr = frames_of(&f, 1, |_, _, _| random_g(&mut rng, &f, 0, false, 40, 15, false));
        vbr.extend(build(&f, &fr, false));
        fmts.push(f);
    }
    let r = Reader::open(&vbr).unwrap();
    assert_eq!(r.total, 30 * 1152);
    check_seeks("variable bitrate, counted", &vbr, true);
    // the same with a Xing header and its table of contents, and LAME's delay
    let mut toc = [0u8; 100];
    let lens: Vec<usize> = fmts.iter().map(|f| f.len()).collect();
    let all = lens.iter().sum::<usize>() + f.len();
    for (i, t) in toc.iter_mut().enumerate() {
        let frame = i * 30 / 100;
        let at = f.len() + lens[..frame].iter().sum::<usize>();
        *t = (at * 256 / all) as u8;
    }
    let mut x = xing(&f, b"Xing", 30, all as u32, &toc, Some((576, 1152)));
    x.extend(&vbr);
    let r = Reader::open(&x).unwrap();
    assert!(r.info_believed);
    check_seeks("variable bitrate, by Xing's table", &x, false);
}

#[test]
fn songs_joined_at_other_rates_and_channels_play_on() {
    let (f, frames) = plain(4, 22);
    let a = build(&f, &frames, true);
    let mut rng = Rng(23);
    let g = Fmt::new(2, 24_000, 64, 3);
    let gf = frames_of(&g, 8, |_, _, _| random_g(&mut rng, &g, 0, false, 40, 15, false));
    let bb = build(&g, &gf, true);
    let mut joined = a.clone();
    joined.extend(&id3v2(200, false));
    joined.extend(&bb);
    let mut r = Reader::open(&joined).unwrap();
    assert_eq!((r.rate, r.channels), (48_000, 2));
    let mut n = 0;
    while let Some(block) = r.next(&joined) {
        n += block.unwrap().len();
    }
    // the first song's 4 * 1152 frames, then the second's 8 * 576 at twice the rate
    let want = 4 * 1152 + 2 * 8 * 576;
    assert!((n as i64 / 2 - want as i64).abs() <= 2, "{} {want}", n / 2);
    // the other way: a mono 24 kHz stream, then stereo 48 kHz: mixed to mono, at 24 kHz
    let mut other = bb.clone();
    other.extend(&a);
    let mut r = Reader::open(&other).unwrap();
    assert_eq!((r.rate, r.channels), (24_000, 1));
    let mut n = 0;
    while let Some(block) = r.next(&other) {
        n += block.unwrap().len();
    }
    assert!((n as i64 - (8 * 576 + 4 * 1152 / 2) as i64).abs() <= 2, "{n}");
}

#[test]
fn a_long_file_keeps_a_small_index() {
    // the index of a ten-hour file at 38 frames a second: as small as a song's
    // a stream of many frames whose length must be counted (no header, two bitrates)
    let f1 = Fmt::new(25, 8_000, 8, 3);
    let f2 = Fmt::new(25, 8_000, 16, 3);
    let silent = |f: &Fmt| build(f, &frames_of(f, 1, |_, _, _| G::default()), false);
    let (s1, s2) = (silent(&f1), silent(&f2));
    let mut b = Vec::new();
    for k in 0..20_000 {
        b.extend(if k % 7 == 0 { &s2 } else { &s1 });
    }
    let mut r = Reader::open(&b).unwrap();
    assert_eq!(r.total, 20_000 * 576);
    assert!(r.index_len() <= mpeg::INDEX_MOST, "{}", r.index_len());
    assert_eq!(r.seek(&b, 19_000 * 576 + 3), 19_000 * 576 + 3);
    assert!(r.next(&b).is_some());
    let n = mpeg::index_after(10 * 3600 * 38);
    assert!(n <= mpeg::INDEX_MOST && n >= mpeg::INDEX_MOST / 2, "{n}");
}

// ---------------------------------------------------------------- Layers I and II

/// One subband with something in it, against the synthesis of the same subband samples.
#[test]
fn layer1_and_layer2_one_subband() {
    // Layer I, 48 kHz mono, 384 kbit/s (a slot is 4 bytes: 384 * 12 / 48 = 96 slots)
    let mut w = W::default();
    for b in [0xFFu8, 0xFF, 0xC4, 0xC0] {
        w.put(b as u32, 8);
    }
    let sb = 3;
    for k in 0..32 {
        w.put(if k == sb { 3 } else { 0 }, 4); // nb = 4 bits: 15 steps
    }
    w.put(6, 6); // scale factor 6: 2^(1 - 2) = 0.5
    let codes: Vec<u32> = (0..12).map(|s| (s * 5 + 1) % 15).collect();
    for &c in &codes {
        w.put(c, 4);
    }
    let h = header(&w.b, 0).unwrap();
    assert_eq!((h.layer, h.rate, h.bitrate), (1, 48_000, 384));
    let mut frame = w.b.clone();
    frame.resize(h.len().unwrap(), 0);
    let mut b = frame.clone();
    b.extend(&frame);
    let (got, damaged) = decoded(&b);
    assert_eq!(damaged, 0);
    let mut slow = Slow::default();
    let mut want = Vec::new();
    for _ in 0..2 {
        for &c in &codes {
            let mut s = [0f64; 32];
            s[sb] = (2.0 * c as f64 - 14.0) / 15.0 * 0.5;
            want.extend(slow.slot(&s));
        }
    }
    let d = largest_difference(&got, &want);
    eprintln!("Layer I: largest difference {d:.2e}");
    assert!(d < 1e-5);

    // Layer II, MPEG-2 (22.05 kHz mono, 32 kbit/s): subband 2 with 3 steps (grouped), scfsi 2
    let mut w = W::default();
    for b in [0xFFu8, 0xF5, 0x40, 0xC0] {
        w.put(b as u32, 8);
    }
    let h = header(&w.b, 0).unwrap();
    assert_eq!((h.version, h.layer, h.rate, h.bitrate, h.crc), (mpeg::Version::Mpeg2, 2, 22_050, 32, false));
    let nbal = [4, 4, 4, 4, 3, 3, 3, 3, 3, 3, 3, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2];
    for (k, &n) in nbal.iter().enumerate() {
        w.put(if k == 2 { 1 } else { 0 }, n);
    }
    w.put(2, 2); // one scale factor for the three parts
    w.put(3, 6); // 2^(1 - 1) = 1
    let mut want_s = Vec::new();
    for gr in 0..12 {
        let v = [gr % 3, (gr + 1) % 3, 2 - gr % 3];
        w.put(v[0] + 3 * v[1] + 9 * v[2], 5);
        want_s.extend(v);
    }
    let mut frame = w.b.clone();
    frame.resize(h.len().unwrap(), 0);
    let mut b = frame.clone();
    b.extend(&frame);
    let (got, damaged) = decoded(&b);
    assert_eq!(damaged, 0);
    let mut slow = Slow::default();
    let mut want = Vec::new();
    for _ in 0..2 {
        for &c in &want_s {
            let mut s = [0f64; 32];
            s[2] = (2.0 * c as f64 - 2.0) / 3.0;
            want.extend(slow.slot(&s));
        }
    }
    let d = largest_difference(&got, &want);
    eprintln!("Layer II: largest difference {d:.2e}");
    assert!(d < 1e-5);
}

// ---------------------------------------------------------------- a real file, and speed

/// MP3 files already on this machine, if any, in the places one looks (only read): PHAI_MP3,
/// Windows' own sounds, the Music folder and the folders in it.
fn files_here() -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(p) = std::env::var("PHAI_MP3") {
        out.push(p.into());
    }
    let mut dirs: Vec<std::path::PathBuf> = vec!["C:\\Windows\\Media".into()];
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let music = std::path::Path::new(&home).join("Music");
        if let Ok(rd) = std::fs::read_dir(&music) {
            dirs.extend(rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()));
        }
        dirs.push(music);
    }
    for d in dirs {
        if let Ok(rd) = std::fs::read_dir(&d) {
            out.extend(rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("mp3"))).take(3));
        }
    }
    out
}

/// A real MP3, when one is here: it decodes without a damaged frame, as long as it says, with
/// sound in it, and a jump lands on the decode's own samples. Skipped when there is none.
#[test]
fn a_real_file_when_there_is_one() {
    let files = files_here();
    if files.is_empty() {
        eprintln!("no MP3 on this machine: skipped");
    }
    for p in files {
        let b = std::fs::read(&p).unwrap();
        let mut r = Reader::open(&b).unwrap();
        let ch = r.channels as usize;
        let mut all = Vec::new();
        while let Some(block) = r.next(&b) {
            all.extend(block.unwrap());
        }
        let n = all.len() / ch;
        let rms = (all.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / all.len().max(1) as f64).sqrt();
        eprintln!("{}: {} Hz, {ch} channels, {:.2} s (said {:.2} s), rms {rms:.4}, {} damaged", p.display(), r.rate, n as f64 / r.rate as f64, r.total as f64 / r.rate as f64, r.damaged);
        assert_eq!(r.damaged, 0);
        assert!(rms > 1e-4 && rms < 1.0);
        assert!((n as i64 - r.total as i64).abs() <= 1152, "the length said");
        let mut s = Reader::open(&b).unwrap();
        for want in [n as u64 / 3, n as u64 / 2, n as u64 - 1] {
            let at = s.seek(&b, want) as usize;
            let got = s.next(&b).unwrap().unwrap();
            let d = got.iter().zip(&all[at * ch..]).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
            assert!(d < 1e-6, "{}: a jump to {want} (at {at}) differs by {d}", p.display());
        }
    }
}

/// Decoding must keep well ahead of the sound on old machines: a dense stream (320 kbit/s,
/// stereo, values in every line, long and short blocks), timed. The number is written out; only
/// a release build is held to it.
#[test]
fn speed() {
    let mut rng = Rng(30);
    let f = Fmt::new(1, 48_000, 320, 1);
    let mut f = f;
    f.ext = 2;
    let frames = frames_of(&f, 60, |i, _, _| random_g(&mut rng, &f, if i % 6 == 5 { 2 } else { 0 }, false, 150, 15, false));
    let one = build(&f, &frames, true);
    let mut b = Vec::new();
    for _ in 0..10 {
        b.extend(&one);
    }
    let seconds = (600 * 1152) as f64 / 48_000.0;
    let t = std::time::Instant::now();
    let (out, _) = decoded(&b);
    let took = t.elapsed().as_secs_f64();
    let fast = seconds / took;
    eprintln!("speed: {seconds:.1} s of 320 kbit/s stereo in {took:.3} s: {fast:.0} times as fast as it plays ({})", if cfg!(debug_assertions) { "debug build" } else { "release build" });
    assert_eq!(out.len(), 600 * 1152 * 2);
    if !cfg!(debug_assertions) {
        assert!(fast > 50.0, "{fast}");
    }
}
