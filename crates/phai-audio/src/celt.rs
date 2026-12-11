//! CELT (RFC 6716 4.3), the transform layer of Opus, in Opus's one mode (48 kHz, 21 bands,
//! 2.5 to 20 ms frames, an overlap of 120): written from the RFC's description. The frame's flags
//! (silence, post-filter, transient, intra), coarse energy by the Laplace model, TF changes,
//! spreading, dynamic allocation, the trim, the allocation (4.3.3), fine energy, the bands
//! (`celt_pvq`), anti-collapse, the final fine bits, then the synthesis: energies applied, the
//! inverse MDCT (a DCT-IV by a mixed-radix FFT) with the low-overlap window, the pitch
//! post-filter, and de-emphasis.

use std::sync::OnceLock;

use crate::celt_pvq::*;
use crate::celt_tables::*;
use crate::opus_range::Range;

const HIST: usize = 1100;
const OVERLAP: usize = 120;
const NB: usize = NB_EBANDS;

/// The window over the overlap (4.3.7): sin(pi/2 sin^2(pi/2 (i + 1/2) / 120)).
fn window() -> &'static [f32; OVERLAP] {
    static W: OnceLock<[f32; OVERLAP]> = OnceLock::new();
    W.get_or_init(|| {
        let mut w = [0f32; OVERLAP];
        for (i, v) in w.iter_mut().enumerate() {
            let s = (0.5 * std::f64::consts::PI * (i as f64 + 0.5) / OVERLAP as f64).sin();
            *v = (0.5 * std::f64::consts::PI * s * s).sin() as f32;
        }
        w
    })
}

pub fn celt_window() -> &'static [f32; OVERLAP] {
    window()
}

#[derive(Clone, Copy, Default)]
struct Cpx {
    r: f32,
    i: f32,
}

impl Cpx {
    #[inline]
    fn mul(self, o: Cpx) -> Cpx {
        Cpx { r: self.r * o.r - self.i * o.i, i: self.r * o.i + self.i * o.r }
    }
}

/// A complex FFT of one size, by mixed radix (2, 3, 4, 5), and the IMDCT built on it.
pub struct Mdct {
    n: usize,
    m: usize,
    factors: Vec<usize>,
    tw: Vec<Cpx>,
    pre: Vec<Cpx>,
    post: Vec<Cpx>,
}

impl Mdct {
    fn new(n: usize) -> Mdct {
        let m = n / 2;
        let mut factors = Vec::new();
        let mut r = m;
        for p in [4, 2, 3, 5] {
            while r % p == 0 {
                factors.push(p);
                r /= p;
            }
        }
        if r > 1 {
            factors.push(r);
        }
        let tw = (0..m).map(|k| {
            let a = -2.0 * std::f64::consts::PI * k as f64 / m as f64;
            Cpx { r: a.cos() as f32, i: a.sin() as f32 }
        }).collect();
        let pre = (0..m).map(|k| {
            let a = -std::f64::consts::PI * k as f64 / n as f64;
            Cpx { r: a.cos() as f32, i: a.sin() as f32 }
        }).collect();
        let post = (0..m).map(|k| {
            let a = -std::f64::consts::PI * (k as f64 + 0.25) / n as f64;
            Cpx { r: a.cos() as f32, i: a.sin() as f32 }
        }).collect();
        Mdct { n, m, factors, tw, pre, post }
    }

    fn fft_rec(&self, input: &[Cpx], stride: usize, out: &mut [Cpx], fi: usize) {
        let n = out.len();
        if n == 1 {
            out[0] = input[0];
            return;
        }
        let p = self.factors[fi];
        let m = n / p;
        for q in 0..p {
            self.fft_rec(&input[q * stride..], stride * p, &mut out[q * m..(q + 1) * m], fi + 1);
        }
        let step = self.m / n;
        let mut t = [Cpx::default(); 8];
        for k in 0..m {
            for q in 0..p {
                let w = self.tw[(q * k * step) % self.m];
                t[q] = out[q * m + k].mul(w);
            }
            for r in 0..p {
                let mut s = Cpx::default();
                for (q, tq) in t.iter().enumerate().take(p) {
                    let w = self.tw[((q * r) % p) * (self.m / p)];
                    let v = tq.mul(w);
                    s.r += v.r;
                    s.i += v.i;
                }
                out[k + r * m] = s;
            }
        }
    }

    /// The DCT-IV of `x` (n values, read with `stride`): `v[t] = sum x[k] cos(pi/n (t+1/2)(k+1/2))`.
    pub fn dct4(&self, x: &[f32], stride: usize, v: &mut [f32]) {
        let n = self.n;
        let m = self.m;
        let mut z = vec![Cpx::default(); m];
        for (k, zk) in z.iter_mut().enumerate() {
            let c = Cpx { r: x[2 * k * stride], i: x[(n - 1 - 2 * k) * stride] };
            *zk = c.mul(self.pre[k]);
        }
        let mut f = vec![Cpx::default(); m];
        self.fft_rec(&z, 1, &mut f, 0);
        for p in 0..m {
            let d = f[p].mul(self.post[p]);
            v[2 * p] = d.r;
            v[n - 1 - 2 * p] = -d.i;
        }
    }

    /// The inverse MDCT: 2n samples from n coefficients,
    /// `y[t] = sum X[k] cos(pi/n (t + 1/2 + n/2)(k + 1/2))`, unscaled.
    pub fn imdct(&self, x: &[f32], stride: usize, y: &mut [f32]) {
        let n = self.n;
        let mut v = vec![0f32; n];
        self.dct4(x, stride, &mut v);
        let h = n / 2;
        for t in 0..h {
            y[t] = v[t + h];
        }
        for t in h..3 * h {
            y[t] = -v[3 * h - 1 - t];
        }
        for t in 3 * h..2 * n {
            y[t] = -v[t - 3 * h];
        }
    }
}

pub(crate) fn mdct(lm: usize) -> &'static Mdct {
    static M: OnceLock<[Mdct; 4]> = OnceLock::new();
    &M.get_or_init(|| [Mdct::new(120), Mdct::new(240), Mdct::new(480), Mdct::new(960)])[lm]
}

/// The CELT decoder of one Opus stream.
pub struct Celt {
    cc: usize,
    pub start: usize,
    pub end: usize,
    rng: u32,
    old_e: [f32; 2 * NB],
    old_log_e: [f32; 2 * NB],
    old_log_e2: [f32; 2 * NB],
    background: [f32; 2 * NB],
    hist: [Vec<f32>; 2],
    tail: [Vec<f32>; 2],
    pf_period: i32,
    pf_period_old: i32,
    pf_gain: f32,
    pf_gain_old: f32,
    pf_tapset: usize,
    pf_tapset_old: usize,
    deemph: [f32; 2],
    pub loss: usize,
}

impl Celt {
    pub fn new(cc: usize) -> Celt {
        Celt {
            cc,
            start: 0,
            end: NB,
            rng: 0,
            old_e: [0.0; 2 * NB],
            old_log_e: [-28.0; 2 * NB],
            old_log_e2: [-28.0; 2 * NB],
            background: [0.0; 2 * NB],
            hist: [vec![0.0; HIST], vec![0.0; HIST]],
            tail: [vec![0.0; OVERLAP], vec![0.0; OVERLAP]],
            pf_period: 0,
            pf_period_old: 0,
            pf_gain: 0.0,
            pf_gain_old: 0.0,
            pf_tapset: 0,
            pf_tapset_old: 0,
            deemph: [0.0; 2],
            loss: 0,
        }
    }

    /// OPUS_RESET_STATE: as new, keeping the bands asked for.
    pub fn reset(&mut self) {
        let (s, e) = (self.start, self.end);
        *self = Celt::new(self.cc);
        self.start = s;
        self.end = e;
    }

    pub fn final_range(&self) -> u32 {
        self.rng
    }

    /// Decodes one frame of `frame` samples (120, 240, 480, 960) of `c` coded channels from `rd`
    /// (its bytes the frame's): samples in int16 scale, the API's channels interleaved, written
    /// to `out` or added to it.
    pub fn decode(&mut self, rd: &mut Range, frame: usize, c: usize, out: &mut [f32], accum: bool) {
        let lm = match frame {
            120 => 0,
            240 => 1,
            480 => 2,
            _ => 3,
        };
        let m = 1usize << lm;
        let n = 120 << lm;
        let len = rd.storage();
        if len <= 1 {
            self.lost(frame, out, accum);
            return;
        }
        let start = self.start;
        let end = self.end.min(NB);
        if c == 1 {
            for i in 0..NB {
                self.old_e[i] = self.old_e[i].max(self.old_e[NB + i]);
            }
        }
        let mut total_bits = len as i32 * 8;
        let mut tell = rd.tell();
        let silence = if tell >= total_bits {
            true
        } else if tell == 1 {
            rd.bit_logp(15)
        } else {
            false
        };
        if silence {
            // as if every bit were read
            tell = len as i32 * 8;
            rd.skip_to(tell);
        }
        let (mut pf_pitch, mut pf_gain, mut pf_tapset) = (0i32, 0f32, 0usize);
        if start == 0 && tell + 16 <= total_bits {
            if rd.bit_logp(1) {
                let octave = rd.uint(6);
                pf_pitch = (16 << octave) + rd.bits(4 + octave) as i32 - 1;
                let qg = rd.bits(3);
                if rd.tell() + 2 <= total_bits {
                    pf_tapset = rd.icdf(&TAPSET_ICDF, 2);
                }
                pf_gain = 0.09375 * (qg + 1) as f32;
            }
            tell = rd.tell();
        }
        let transient = if lm > 0 && tell + 3 <= total_bits {
            let t = rd.bit_logp(3);
            tell = rd.tell();
            t
        } else {
            false
        };
        let short_blocks = transient;
        let intra = if tell + 3 <= total_bits { rd.bit_logp(3) } else { false };
        self.unquant_coarse(rd, start, end, intra, c, lm);
        let tf_res = tf_decode(rd, start, end, transient, lm);
        let tell = rd.tell();
        let spread = if tell + 4 <= total_bits { rd.icdf(&SPREAD_ICDF, 5) } else { 2 };
        let caps = &cache().caps[2 * lm + c - 1];
        let mut cap = [0i32; NB];
        for i in 0..NB {
            let w = ((EBANDS[i + 1] - EBANDS[i]) << lm) as i32;
            cap[i] = (caps[i] + 64) * c as i32 * w >> 2;
        }
        let mut offsets = [0i32; NB];
        let mut dynalloc_logp = 6;
        total_bits <<= BITRES;
        let mut tellf = rd.tell_frac();
        for i in start..end {
            let width = c as i32 * ((EBANDS[i + 1] - EBANDS[i]) << lm) as i32;
            let quanta = (width << BITRES).min((6 << BITRES).max(width));
            let mut loop_logp = dynalloc_logp;
            let mut boost = 0;
            while tellf + (loop_logp << BITRES) < total_bits && boost < cap[i] {
                let flag = rd.bit_logp(loop_logp as u32);
                tellf = rd.tell_frac();
                if !flag {
                    break;
                }
                boost += quanta;
                total_bits -= quanta;
                loop_logp = 1;
            }
            offsets[i] = boost;
            if boost > 0 {
                dynalloc_logp = (dynalloc_logp - 1).max(2);
            }
        }
        let trim = if tellf + (6 << BITRES) <= total_bits { rd.icdf(&TRIM_ICDF, 7) as i32 } else { 5 };
        let mut bits = ((len as i32 * 8) << BITRES) - rd.tell_frac() - 1;
        let anti_collapse_rsv = if transient && lm >= 2 && bits >= ((lm as i32 + 2) << BITRES) { 1 << BITRES } else { 0 };
        bits -= anti_collapse_rsv;
        let mut alloc = Alloc::default();
        let coded_bands = compute_allocation(rd, start, end, &offsets, &cap, trim, bits, c, lm, &mut alloc);
        alloc.tf_res = tf_res;
        self.unquant_fine(rd, start, end, &alloc.fine_quant, c);
        // the bands
        let mut x = vec![0f32; c * n];
        let mut collapse = vec![0u8; c * NB];
        self.quant_all_bands(rd, start, end, &mut x, c, &mut collapse, &alloc, short_blocks, spread, (len as i32 * (8 << BITRES)) - anti_collapse_rsv, lm, coded_bands);
        let anti_collapse_on = if anti_collapse_rsv > 0 { rd.bits(1) == 1 } else { false };
        let left = len as i32 * 8 - rd.tell();
        self.unquant_finalise(rd, start, end, &alloc.fine_quant, &alloc.fine_priority, left, c);
        if anti_collapse_on {
            self.anti_collapse(&mut x, &collapse, lm, c, n, start, end, &alloc.pulses);
        }
        if silence {
            for v in self.old_e.iter_mut() {
                *v = -28.0;
            }
        }
        let _ = m;
        self.synthesis(&x, c, start, end, lm, transient, silence, out, accum, pf_pitch, pf_gain, pf_tapset);
        if c == 1 {
            let (a, b) = self.old_e.split_at_mut(NB);
            b.copy_from_slice(a);
        }
        if !transient {
            self.old_log_e2 = self.old_log_e;
            self.old_log_e = self.old_e;
            for i in 0..2 * NB {
                self.background[i] = (self.background[i] + m as f32 * 0.001).min(self.old_e[i]);
            }
        } else {
            for i in 0..2 * NB {
                self.old_log_e[i] = self.old_log_e[i].min(self.old_e[i]);
            }
        }
        for ch in 0..2 {
            for i in (0..start).chain(end..NB) {
                self.old_e[ch * NB + i] = 0.0;
                self.old_log_e[ch * NB + i] = -28.0;
                self.old_log_e2[ch * NB + i] = -28.0;
            }
        }
        self.rng = rd.rng();
        self.loss = 0;
    }

    /// A lost frame: nothing new, so the last frame's overlap and the post-filter's ringing
    /// fade out (Phai's simple concealment; the RFC leaves it open, 4.4).
    pub fn lost(&mut self, frame: usize, out: &mut [f32], accum: bool) {
        let lm = match frame {
            120 => 0,
            240 => 1,
            480 => 2,
            _ => 3,
        };
        let x = vec![0f32; self.cc * frame];
        let (p, g, t) = (self.pf_period, self.pf_gain * 0.5, self.pf_tapset);
        self.synthesis(&x, self.cc, 0, 0, lm, false, true, out, accum, p, g, t);
        self.loss += 1;
    }

    fn unquant_coarse(&mut self, rd: &mut Range, start: usize, end: usize, intra: bool, c: usize, lm: usize) {
        let model = &E_PROB_MODEL[lm][intra as usize];
        let mut prev = [0f32; 2];
        let (coef, beta) = if intra { (0.0, BETA_INTRA) } else { (PRED_COEF[lm], BETA_COEF[lm]) };
        let budget = rd.storage() as i32 * 8;
        for i in start..end {
            for ch in 0..c {
                let tell = rd.tell();
                let qi = if budget - tell >= 15 {
                    let pi = 2 * i.min(20);
                    laplace_decode(rd, (model[pi] as u32) << 7, (model[pi + 1] as u32) << 6)
                } else if budget - tell >= 2 {
                    let q = rd.icdf(&SMALL_ENERGY_ICDF, 2) as i32;
                    (q >> 1) ^ -(q & 1)
                } else if budget - tell >= 1 {
                    -(rd.bit_logp(1) as i32)
                } else {
                    -1
                };
                let q = qi as f32;
                let e = &mut self.old_e[i + ch * NB];
                *e = e.max(-9.0);
                let tmp = coef * *e + prev[ch] + q;
                *e = tmp;
                prev[ch] = prev[ch] + q - beta * q;
            }
        }
    }

    fn unquant_fine(&mut self, rd: &mut Range, start: usize, end: usize, fine: &[i32; NB], c: usize) {
        for i in start..end {
            if fine[i] <= 0 {
                continue;
            }
            for ch in 0..c {
                let q2 = rd.bits(fine[i] as u32);
                let off = (q2 as f32 + 0.5) * (1 << (14 - fine[i])) as f32 / 16384.0 - 0.5;
                self.old_e[i + ch * NB] += off;
            }
        }
    }

    fn unquant_finalise(&mut self, rd: &mut Range, start: usize, end: usize, fine: &[i32; NB], prio: &[i32; NB], mut left: i32, c: usize) {
        for p in 0..2 {
            let mut i = start;
            while i < end && left >= c as i32 {
                if fine[i] >= MAX_FINE_BITS || prio[i] != p {
                    i += 1;
                    continue;
                }
                for ch in 0..c {
                    let q2 = rd.bits(1);
                    let off = (q2 as f32 - 0.5) * (1 << (14 - fine[i] - 1)) as f32 / 16384.0;
                    self.old_e[i + ch * NB] += off;
                    left -= 1;
                }
                i += 1;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn quant_all_bands(&mut self, rd: &mut Range, start: usize, end: usize, x: &mut [f32], c: usize, collapse: &mut [u8], alloc: &Alloc, short_blocks: bool, spread: usize, total_bits: i32, lm: usize, coded_bands: usize) {
        let m = 1usize << lm;
        let n_all = 120 << lm;
        let bb = if short_blocks { m } else { 1 };
        let norm_offset = m * EBANDS[start];
        let nlen = m * EBANDS[NB - 1] - norm_offset;
        let mut norm = vec![0f32; nlen.max(1)];
        let mut norm2 = vec![0f32; nlen.max(1)];
        let mut lowband_offset = 0usize;
        let mut update_lowband = true;
        let mut balance = alloc.balance;
        let mut dual_stereo = alloc.dual_stereo;
        let mut ctx = Ctx { rd, band: 0, spread, tf_change: 0, remaining_bits: 0, seed: self.rng, intensity: alloc.intensity };
        let (xs, ys) = x.split_at_mut(n_all);
        for i in start..end {
            ctx.band = i;
            let last = i == end - 1;
            let lo = m * EBANDS[i];
            let w = m * EBANDS[i + 1] - lo;
            let tell = ctx.rd.tell_frac();
            if i != start {
                balance -= tell;
            }
            let remaining = total_bits - tell - 1;
            ctx.remaining_bits = remaining;
            let b = if i + 1 <= coded_bands {
                let cb = balance / ((coded_bands - i).min(3) as i32);
                (alloc.pulses[i] + cb).min(remaining + 1).clamp(0, 16383)
            } else {
                0
            };
            if (lo as isize - w as isize >= (m * EBANDS[start]) as isize || i == start + 1) && (update_lowband || lowband_offset == 0) {
                lowband_offset = i;
            }
            if i == start + 1 {
                let n1 = m * (EBANDS[start + 1] - EBANDS[start]);
                let n2 = m * (EBANDS[start + 2] - EBANDS[start + 1]);
                if n2 > n1 && 2 * n1 >= n2 {
                    norm.copy_within(2 * n1 - n2..n1, n1);
                    if dual_stereo {
                        norm2.copy_within(2 * n1 - n2..n1, n1);
                    }
                }
            }
            ctx.tf_change = alloc.tf_res[i];
            let mut eff: isize = -1;
            let (mut x_cm, mut y_cm);
            if lowband_offset != 0 && (spread != 3 || bb > 1 || alloc.tf_res[i] < 0) {
                eff = ((m * EBANDS[lowband_offset]) as isize - norm_offset as isize - w as isize).max(0);
                let mut fold_start = lowband_offset;
                loop {
                    fold_start -= 1;
                    if (m * EBANDS[fold_start]) as isize <= eff + norm_offset as isize {
                        break;
                    }
                }
                let mut fold_end = lowband_offset - 1;
                loop {
                    fold_end += 1;
                    if !(fold_end < i && ((m * EBANDS[fold_end]) as isize) < eff + norm_offset as isize + w as isize) {
                        break;
                    }
                }
                x_cm = 0u32;
                y_cm = 0u32;
                let mut f = fold_start;
                loop {
                    x_cm |= collapse[f * c] as u32;
                    y_cm |= collapse[f * c + c - 1] as u32;
                    f += 1;
                    if f >= fold_end {
                        break;
                    }
                }
            } else {
                x_cm = (1 << bb) - 1;
                y_cm = (1 << bb) - 1;
            }
            if dual_stereo && i == alloc.intensity {
                dual_stereo = false;
                for j in 0..lo - norm_offset {
                    norm[j] = 0.5 * (norm[j] + norm2[j]);
                }
            }
            let out_at = lo - norm_offset;
            let lowband = |nb: &Vec<f32>| -> Option<Vec<f32>> { (eff >= 0).then(|| nb[eff as usize..(eff as usize + w).min(nb.len())].to_vec()) };
            let xb = &mut xs[lo..lo + w];
            if dual_stereo {
                let lb = lowband(&norm);
                let o = if last { None } else { Some(&mut norm[out_at..out_at + w]) };
                x_cm = quant_band(&mut ctx, xb, b / 2, bb, lb, lm as i32, o, 1.0, x_cm);
                let lb2 = lowband(&norm2);
                let o2 = if last { None } else { Some(&mut norm2[out_at..out_at + w]) };
                y_cm = quant_band(&mut ctx, &mut ys[lo..lo + w], b / 2, bb, lb2, lm as i32, o2, 1.0, y_cm);
            } else if c == 2 {
                let lb = lowband(&norm);
                let o = if last { None } else { Some(&mut norm[out_at..out_at + w]) };
                x_cm = quant_band_stereo(&mut ctx, xb, &mut ys[lo..lo + w], b, bb, lb, lm as i32, o, x_cm | y_cm);
                y_cm = x_cm;
            } else {
                let lb = lowband(&norm);
                let o = if last { None } else { Some(&mut norm[out_at..out_at + w]) };
                x_cm = quant_band(&mut ctx, xb, b, bb, lb, lm as i32, o, 1.0, x_cm | y_cm);
                y_cm = x_cm;
            }
            collapse[i * c] = x_cm as u8;
            collapse[i * c + c - 1] = y_cm as u8;
            balance += alloc.pulses[i] + tell;
            update_lowband = b > ((w as i32) << BITRES);
        }
        self.rng = ctx.seed;
    }

    #[allow(clippy::too_many_arguments)]
    fn anti_collapse(&mut self, x: &mut [f32], collapse: &[u8], lm: usize, c: usize, size: usize, start: usize, end: usize, pulses: &[i32; NB]) {
        let mut seed = self.rng;
        for i in start..end {
            let n0 = EBANDS[i + 1] - EBANDS[i];
            let depth = (((1 + pulses[i]) as u32 / n0 as u32) >> lm) as i32;
            let thresh = 0.5 * (-0.125 * depth as f32).exp2();
            let sqrt_1 = 1.0 / ((n0 << lm) as f32).sqrt();
            for ch in 0..c {
                let mut prev1 = self.old_log_e[ch * NB + i];
                let mut prev2 = self.old_log_e2[ch * NB + i];
                if c == 1 {
                    prev1 = prev1.max(self.old_log_e[NB + i]);
                    prev2 = prev2.max(self.old_log_e2[NB + i]);
                }
                let ediff = (self.old_e[ch * NB + i] - prev1.min(prev2)).max(0.0);
                let mut r = 2.0 * (-ediff).exp2();
                if lm == 3 {
                    r *= std::f32::consts::SQRT_2;
                }
                r = r.min(thresh) * sqrt_1;
                let base = ch * size + (EBANDS[i] << lm);
                let mut renorm = false;
                for k in 0..1usize << lm {
                    if collapse[i * c + ch] as u32 & (1 << k) == 0 {
                        for j in 0..n0 {
                            seed = lcg(seed);
                            x[base + (j << lm) + k] = if seed & 0x8000 != 0 { r } else { -r };
                        }
                        renorm = true;
                    }
                }
                if renorm {
                    renormalise(&mut x[base..base + (n0 << lm)], 1.0);
                }
            }
        }
    }

    /// The energies applied, the inverse MDCT and overlap, the post-filter, de-emphasis.
    #[allow(clippy::too_many_arguments)]
    fn synthesis(&mut self, x: &[f32], c: usize, start: usize, end: usize, lm: usize, transient: bool, silence: bool, out: &mut [f32], accum: bool, pf_pitch: i32, pf_gain: f32, pf_tapset: usize) {
        let m = 1usize << lm;
        let n = 120 << lm;
        let cc = self.cc;
        let win = window();
        let (blocks, nb) = if transient { (m, 120) } else { (1, n) };
        let md = mdct(if transient { 0 } else { lm });
        // the spectra, denormalized (4.3.6)
        let denorm = |ch: usize, old_e: &[f32]| -> Vec<f32> {
            let mut f = vec![0f32; n];
            if silence {
                return f;
            }
            for i in start..end {
                let g = (old_e[ch * NB + i] + EMEANS[i]).min(32.0).exp2();
                for j in m * EBANDS[i]..m * EBANDS[i + 1] {
                    f[j] = x[ch * n + j] * g;
                }
            }
            f
        };
        let mut freqs: Vec<Vec<f32>> = Vec::new();
        if cc == 2 && c == 1 {
            let f = denorm(0, &self.old_e);
            freqs.push(f.clone());
            freqs.push(f);
        } else if cc == 1 && c == 2 {
            let a = denorm(0, &self.old_e);
            let b = denorm(1, &self.old_e);
            freqs.push(a.iter().zip(&b).map(|(p, q)| 0.5 * p + 0.5 * q).collect());
        } else {
            for ch in 0..cc {
                freqs.push(denorm(ch, &self.old_e));
            }
        }
        let mut y = vec![0f32; 2 * nb];
        for ch in 0..cc {
            let mut buf = vec![0f32; HIST + n + OVERLAP];
            buf[..HIST].copy_from_slice(&self.hist[ch]);
            buf[HIST..HIST + OVERLAP].copy_from_slice(&self.tail[ch]);
            let r0 = (nb - OVERLAP) / 2;
            for b in 0..blocks {
                md.imdct(&freqs[ch][b..], blocks, &mut y);
                let at = HIST + b * nb;
                for t in 0..nb + OVERLAP {
                    let w = if t < OVERLAP {
                        win[t]
                    } else if t >= nb {
                        win[nb + OVERLAP - 1 - t]
                    } else {
                        1.0
                    };
                    buf[at + t] += y[r0 + t] * w;
                }
            }
            self.tail[ch].copy_from_slice(&buf[HIST + n..HIST + n + OVERLAP]);
            // the post-filter (4.3.7.1), in place
            let p_old = self.pf_period_old.max(15) as usize;
            let p = self.pf_period.max(15) as usize;
            comb_filter(&mut buf, HIST, p_old, p, 120, self.pf_gain_old, self.pf_gain, self.pf_tapset_old, self.pf_tapset, win);
            if lm != 0 {
                comb_filter(&mut buf, HIST + 120, p, pf_pitch.max(15) as usize, n - 120, self.pf_gain, pf_gain, self.pf_tapset, pf_tapset, win);
            }
            self.hist[ch].copy_from_slice(&buf[n..HIST + n]);
            // de-emphasis (4.3.7.2)
            let mut mem = self.deemph[ch];
            for j in 0..n {
                let t = buf[HIST + j] + 1e-30 + mem;
                mem = 0.850_006_1 * t;
                let o = &mut out[j * cc + ch];
                if accum {
                    *o += t;
                } else {
                    *o = t;
                }
            }
            self.deemph[ch] = mem;
        }
        self.pf_period_old = self.pf_period;
        self.pf_gain_old = self.pf_gain;
        self.pf_tapset_old = self.pf_tapset;
        self.pf_period = pf_pitch;
        self.pf_gain = pf_gain;
        self.pf_tapset = pf_tapset;
        if lm != 0 {
            self.pf_period_old = self.pf_period;
            self.pf_gain_old = self.pf_gain;
            self.pf_tapset_old = self.pf_tapset;
        }
    }
}

impl Range<'_> {
    /// Counts the bits as all read (a silent frame, 4.3: "as if").
    fn skip_to(&mut self, bits: i32) {
        let t = self.tell();
        self.add_bits(bits - t);
    }
}

/// The comb filter at `at` for `n` samples of `buf`, in place: its taps cross-faded from (t0, g0,
/// s0) to (t1, g1, s1) over the overlap.
#[allow(clippy::too_many_arguments)]
fn comb_filter(buf: &mut [f32], at: usize, t0: usize, t1: usize, n: usize, g0: f32, g1: f32, s0: usize, s1: usize, win: &[f32; OVERLAP]) {
    if g0 == 0.0 && g1 == 0.0 {
        return;
    }
    let (g00, g01, g02) = (g0 * COMB_GAINS[s0][0], g0 * COMB_GAINS[s0][1], g0 * COMB_GAINS[s0][2]);
    let (g10, g11, g12) = (g1 * COMB_GAINS[s1][0], g1 * COMB_GAINS[s1][1], g1 * COMB_GAINS[s1][2]);
    let overlap = if g0 == g1 && t0 == t1 && s0 == s1 { 0 } else { OVERLAP.min(n) };
    for i in 0..overlap {
        let j = at + i;
        let f = win[i] * win[i];
        let v = buf[j]
            + (1.0 - f) * g00 * buf[j - t0]
            + (1.0 - f) * g01 * (buf[j - t0 + 1] + buf[j - t0 - 1])
            + (1.0 - f) * g02 * (buf[j - t0 + 2] + buf[j - t0 - 2])
            + f * g10 * buf[j - t1]
            + f * g11 * (buf[j - t1 + 1] + buf[j - t1 - 1])
            + f * g12 * (buf[j - t1 + 2] + buf[j - t1 - 2]);
        buf[j] = v;
    }
    if g1 == 0.0 {
        return;
    }
    for i in overlap..n {
        let j = at + i;
        buf[j] = buf[j] + g10 * buf[j - t1] + g11 * (buf[j - t1 + 1] + buf[j - t1 - 1]) + g12 * (buf[j - t1 + 2] + buf[j - t1 - 2]);
    }
}

/// The Laplace-shaped coarse energy symbol (4.3.2.1): fs the chance of zero in 1/32768, decay
/// the ratio of each next magnitude's chance in 1/16384.
fn laplace_decode(rd: &mut Range, fs0: u32, decay: u32) -> i32 {
    const MINP: u32 = 1;
    const NMIN: u32 = 16;
    let mut val = 0i32;
    let mut fl = 0u32;
    let mut fs = fs0;
    let fm = rd.decode_bin(15);
    if fm >= fs {
        val += 1;
        fl = fs;
        let ft = 32768 - MINP * (2 * NMIN) - fs0;
        fs = ((ft * (16384 - decay)) >> 15) + MINP;
        while fs > MINP && fm >= fl + 2 * fs {
            fs *= 2;
            fl += fs;
            fs = (((fs - 2 * MINP) * decay) >> 15) + MINP;
            val += 1;
        }
        if fs <= MINP {
            let di = (fm - fl) >> 1;
            val += di as i32;
            fl += 2 * di * MINP;
        }
        if fm < fl + fs {
            val = -val;
        } else {
            fl += fs;
        }
    }
    rd.update(fl, (fl + fs).min(32768), 32768);
    val
}

fn tf_decode(rd: &mut Range, start: usize, end: usize, transient: bool, lm: usize) -> [i32; NB] {
    let mut res = [0i32; NB];
    let mut budget = rd.storage() as i32 * 8;
    let mut tell = rd.tell();
    let mut logp = if transient { 2 } else { 4 };
    let select_rsv = lm > 0 && tell + logp + 1 <= budget;
    budget -= select_rsv as i32;
    let mut changed = 0;
    let mut curr = 0;
    for r in res.iter_mut().take(end).skip(start) {
        if tell + logp <= budget {
            curr ^= rd.bit_logp(logp as u32) as i32;
            tell = rd.tell();
            changed |= curr;
        }
        *r = curr;
        logp = if transient { 4 } else { 5 };
    }
    let t = 4 * transient as usize;
    let mut select = 0;
    if select_rsv && TF_SELECT[lm][t + changed as usize] != TF_SELECT[lm][t + 2 + changed as usize] {
        select = rd.bit_logp(1) as usize;
    }
    for r in res.iter_mut().take(end).skip(start) {
        *r = TF_SELECT[lm][t + 2 * select + *r as usize] as i32;
    }
    res
}

#[derive(Default)]
pub struct Alloc {
    pub pulses: [i32; NB],
    pub fine_quant: [i32; NB],
    pub fine_priority: [i32; NB],
    pub tf_res: [i32; NB],
    pub intensity: usize,
    pub dual_stereo: bool,
    pub balance: i32,
}

/// The bit allocation (4.3.3): the allocation vectors interpolated to the bits there are, the
/// trim and the boosts, bands skipped from the top, intensity and dual stereo, the fine energy
/// bits taken out. Returns the number of coded bands.
#[allow(clippy::too_many_arguments)]
fn compute_allocation(rd: &mut Range, start: usize, end: usize, offsets: &[i32; NB], cap: &[i32; NB], trim: i32, total: i32, c: usize, lm: usize, a: &mut Alloc) -> usize {
    let c32 = c as i32;
    let lm32 = lm as i32;
    let mut total = total.max(0);
    let mut skip_start = start;
    let skip_rsv = if total >= 1 << BITRES { 1 << BITRES } else { 0 };
    total -= skip_rsv;
    let (mut intensity_rsv, mut dual_rsv) = (0, 0);
    if c == 2 {
        intensity_rsv = LOG2_FRAC[end - start];
        if intensity_rsv > total {
            intensity_rsv = 0;
        } else {
            total -= intensity_rsv;
            dual_rsv = if total >= 1 << BITRES { 1 << BITRES } else { 0 };
            total -= dual_rsv;
        }
    }
    let mut thresh = [0i32; NB];
    let mut trim_off = [0i32; NB];
    for j in start..end {
        let w = (EBANDS[j + 1] - EBANDS[j]) as i32;
        thresh[j] = (c32 << BITRES).max((3 * w << lm32 << BITRES) >> 4);
        trim_off[j] = c32 * w * (trim - 5 - lm32) * (end - j - 1) as i32 * (1 << (lm32 + BITRES)) >> 6;
        if w << lm32 == 1 {
            trim_off[j] -= c32 << BITRES;
        }
    }
    let (mut lo, mut hi) = (1usize, 10usize);
    loop {
        let mid = (lo + hi) >> 1;
        let mut done = false;
        let mut psum = 0;
        for j in (start..end).rev() {
            let w = (EBANDS[j + 1] - EBANDS[j]) as i32;
            let mut bitsj = c32 * w * (BAND_ALLOCATION[mid][j] as i32) << lm32 >> 2;
            if bitsj > 0 {
                bitsj = (bitsj + trim_off[j]).max(0);
            }
            bitsj += offsets[j];
            if bitsj >= thresh[j] || done {
                done = true;
                psum += bitsj.min(cap[j]);
            } else if bitsj >= c32 << BITRES {
                psum += c32 << BITRES;
            }
        }
        if psum > total {
            if mid == 0 {
                break;
            }
            hi = mid - 1;
        } else {
            lo = mid + 1;
        }
        if lo > hi {
            break;
        }
    }
    let hi = lo;
    let lo = lo - 1;
    let mut bits1 = [0i32; NB];
    let mut bits2 = [0i32; NB];
    for j in start..end {
        let w = (EBANDS[j + 1] - EBANDS[j]) as i32;
        let mut b1 = c32 * w * (BAND_ALLOCATION[lo][j] as i32) << lm32 >> 2;
        let mut b2 = if hi >= 11 { cap[j] } else { c32 * w * (BAND_ALLOCATION[hi][j] as i32) << lm32 >> 2 };
        if b1 > 0 {
            b1 = (b1 + trim_off[j]).max(0);
        }
        if b2 > 0 {
            b2 = (b2 + trim_off[j]).max(0);
        }
        if lo > 0 {
            b1 += offsets[j];
        }
        b2 += offsets[j];
        if offsets[j] > 0 {
            skip_start = j;
        }
        b2 = (b2 - b1).max(0);
        bits1[j] = b1;
        bits2[j] = b2;
    }
    // interp_bits2pulses
    let alloc_floor = c32 << BITRES;
    let stereo = (c > 1) as i32;
    let log_m = lm32 << BITRES;
    let (mut lo, mut hi) = (0i32, 64i32);
    for _ in 0..6 {
        let mid = (lo + hi) >> 1;
        let mut psum = 0;
        let mut done = false;
        for j in (start..end).rev() {
            let tmp = bits1[j] + (mid * bits2[j] >> 6);
            if tmp >= thresh[j] || done {
                done = true;
                psum += tmp.min(cap[j]);
            } else if tmp >= alloc_floor {
                psum += alloc_floor;
            }
        }
        if psum > total {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let mut psum = 0;
    let mut done = false;
    let bits = &mut a.pulses;
    for j in (start..end).rev() {
        let mut tmp = bits1[j] + (lo * bits2[j] >> 6);
        if tmp < thresh[j] && !done {
            tmp = if tmp >= alloc_floor { alloc_floor } else { 0 };
        } else {
            done = true;
        }
        tmp = tmp.min(cap[j]);
        bits[j] = tmp;
        psum += tmp;
    }
    let mut coded = end;
    loop {
        let j = coded - 1;
        if j <= skip_start {
            total += skip_rsv;
            break;
        }
        let mut left = total - psum;
        let span = (EBANDS[coded] - EBANDS[start]) as i32;
        let percoeff = left / span;
        left -= span * percoeff;
        let rem = (left - (EBANDS[j] - EBANDS[start]) as i32).max(0);
        let band_width = (EBANDS[coded] - EBANDS[j]) as i32;
        let mut band_bits = bits[j] + percoeff * band_width + rem;
        if band_bits >= thresh[j].max(alloc_floor + (1 << BITRES)) {
            if rd.bit_logp(1) {
                break;
            }
            psum += 1 << BITRES;
            band_bits -= 1 << BITRES;
        }
        psum -= bits[j] + intensity_rsv;
        if intensity_rsv > 0 {
            intensity_rsv = LOG2_FRAC[j - start];
        }
        psum += intensity_rsv;
        if band_bits >= alloc_floor {
            psum += alloc_floor;
            bits[j] = alloc_floor;
        } else {
            bits[j] = 0;
        }
        coded -= 1;
    }
    if intensity_rsv > 0 {
        a.intensity = start + rd.uint((coded + 1 - start) as u32) as usize;
    } else {
        a.intensity = 0;
    }
    if a.intensity <= start {
        total += dual_rsv;
        dual_rsv = 0;
    }
    a.dual_stereo = if dual_rsv > 0 { rd.bit_logp(1) } else { false };
    let mut left = total - psum;
    let span = (EBANDS[coded] - EBANDS[start]) as i32;
    let percoeff = left / span;
    left -= span * percoeff;
    for j in start..coded {
        bits[j] += percoeff * (EBANDS[j + 1] - EBANDS[j]) as i32;
    }
    for j in start..coded {
        let tmp = left.min((EBANDS[j + 1] - EBANDS[j]) as i32);
        bits[j] += tmp;
        left -= tmp;
    }
    let mut balance = 0;
    let mut j = start;
    while j < coded {
        let n0 = (EBANDS[j + 1] - EBANDS[j]) as i32;
        let n = n0 << lm32;
        let bit = bits[j] + balance;
        let mut excess;
        if n > 1 {
            excess = (bit - cap[j]).max(0);
            bits[j] = bit - excess;
            let den = c32 * n + (c == 2 && n > 2 && !a.dual_stereo && j < a.intensity) as i32;
            let nclogn = den * (LOGN[j] + log_m);
            let mut offset = (nclogn >> 1) - den * FINE_OFFSET;
            if n == 2 {
                offset += den << BITRES >> 2;
            }
            if bits[j] + offset < den * 2 << BITRES {
                offset += nclogn >> 2;
            } else if bits[j] + offset < den * 3 << BITRES {
                offset += nclogn >> 3;
            }
            let mut eb = (bits[j] + offset + (den << (BITRES - 1))).max(0);
            eb = (eb as u32 / den as u32) as i32 >> BITRES;
            if c32 * eb > bits[j] >> BITRES {
                eb = bits[j] >> stereo >> BITRES;
            }
            eb = eb.min(MAX_FINE_BITS);
            a.fine_priority[j] = (eb * (den << BITRES) >= bits[j] + offset) as i32;
            bits[j] -= c32 * eb << BITRES;
            a.fine_quant[j] = eb;
        } else {
            excess = (bit - (c32 << BITRES)).max(0);
            bits[j] = bit - excess;
            a.fine_quant[j] = 0;
            a.fine_priority[j] = 1;
        }
        if excess > 0 {
            let extra_fine = (excess >> (stereo + BITRES)).min(MAX_FINE_BITS - a.fine_quant[j]);
            a.fine_quant[j] += extra_fine;
            let extra_bits = extra_fine * c32 << BITRES;
            a.fine_priority[j] = (extra_bits >= excess - balance) as i32;
            excess -= extra_bits;
        }
        balance = excess;
        j += 1;
    }
    a.balance = balance;
    while j < end {
        a.fine_quant[j] = bits[j] >> stereo >> BITRES;
        bits[j] = 0;
        a.fine_priority[j] = (a.fine_quant[j] < 1) as i32;
        j += 1;
    }
    coded
}
