//! SILK (RFC 6716 4.2), the speech layer of Opus: written from the RFC's description. The
//! header bits (VAD and LBRR flags), stereo prediction, the indices of each frame (type, gains,
//! NLSFs, pitch, LTP, seed), the excitation by the shell coder, then the synthesis: NLSFs to LPC
//! (stabilized, fitted to 16 bits, checked for stability), LTP and LPC filters, gains; mid/side
//! to left/right; and the resampling to 48 kHz (not normative: the reference's shape, 4.2.9).
//! Integer arithmetic throughout, as the RFC gives it (the decoder is bit exact up to the
//! resampler).

use crate::opus_range::Range;
use crate::silk_tables::*;

#[inline]
fn smulwb(a: i32, b: i32) -> i32 {
    ((a as i64 * (b as i16) as i64) >> 16) as i32
}
#[inline]
fn smlawb(a: i32, b: i32, c: i32) -> i32 {
    a.wrapping_add(smulwb(b, c))
}
#[inline]
fn smulww(a: i32, b: i32) -> i32 {
    ((a as i64 * b as i64) >> 16) as i32
}
#[inline]
fn smlaww(a: i32, b: i32, c: i32) -> i32 {
    a.wrapping_add(smulww(b, c))
}
#[inline]
fn smulbb(a: i32, b: i32) -> i32 {
    (a as i16 as i32) * (b as i16 as i32)
}
#[inline]
fn smmul(a: i32, b: i32) -> i32 {
    ((a as i64 * b as i64) >> 32) as i32
}
#[inline]
fn rshift_round(a: i32, s: u32) -> i32 {
    if s == 1 {
        (a >> 1) + (a & 1)
    } else {
        ((a >> (s - 1)) + 1) >> 1
    }
}
#[inline]
fn rshift_round64(a: i64, s: u32) -> i64 {
    if s == 1 {
        (a >> 1) + (a & 1)
    } else {
        ((a >> (s - 1)) + 1) >> 1
    }
}
#[inline]
fn sat16(a: i32) -> i32 {
    a.clamp(-32768, 32767)
}
#[inline]
fn lshift_sat32(a: i32, s: u32) -> i32 {
    a.clamp(i32::MIN >> s, i32::MAX >> s) << s
}
fn clz32(a: i32) -> i32 {
    (a as u32).leading_zeros() as i32
}
/// A value held between two limits given either way round (silk_LIMIT).
fn limit(a: i32, l1: i32, l2: i32) -> i32 {
    if l1 > l2 {
        a.clamp(l2, l1)
    } else {
        a.clamp(l1, l2)
    }
}

/// 1/b in Q`q` (silk_INVERSE32_varQ, with RFC 8251's correction made plain).
pub fn inverse32_varq(b32: i32, qres: i32) -> i32 {
    let b_headrm = clz32(b32.wrapping_abs()) - 1;
    let b32_nrm = b32.wrapping_shl(b_headrm as u32);
    let d = b32_nrm >> 16;
    let b32_inv = if d == 0 { i32::MAX >> 2 } else { (i32::MAX >> 2) / d };
    let mut result = b32_inv.wrapping_shl(16);
    let err_q32 = ((1i32 << 29).wrapping_sub(smulwb(b32_nrm, b32_inv))).wrapping_shl(3);
    result = smlaww(result, err_q32, b32_inv);
    let lshift = 61 - b_headrm - qres;
    if lshift <= 0 {
        lshift_sat32(result, (-lshift) as u32)
    } else if lshift < 32 {
        result >> lshift
    } else {
        0
    }
}

/// a/b in Q`q` (silk_DIV32_varQ).
fn div32_varq(a32: i32, b32: i32, qres: i32) -> i32 {
    let a_headrm = clz32(a32.wrapping_abs()) - 1;
    let mut a32_nrm = a32.wrapping_shl(a_headrm as u32);
    let b_headrm = clz32(b32.wrapping_abs()) - 1;
    let b32_nrm = b32.wrapping_shl(b_headrm as u32);
    let d = b32_nrm >> 16;
    let b32_inv = if d == 0 { i32::MAX >> 2 } else { (i32::MAX >> 2) / d };
    let mut result = smulwb(a32_nrm, b32_inv);
    a32_nrm = a32_nrm.wrapping_sub(smmul(b32_nrm, result).wrapping_shl(3));
    result = smlawb(result, a32_nrm, b32_inv);
    let lshift = 29 + a_headrm - b_headrm - qres;
    if lshift < 0 {
        lshift_sat32(result, (-lshift) as u32)
    } else if lshift < 32 {
        result >> lshift
    } else {
        0
    }
}

/// 2^(x/128) (silk_log2lin, 4.2.7.4).
pub fn log2lin(in_log_q7: i32) -> i32 {
    if in_log_q7 < 0 {
        return 0;
    }
    if in_log_q7 >= 3967 {
        return i32::MAX;
    }
    let mut out = 1i32 << (in_log_q7 >> 7);
    let frac = in_log_q7 & 0x7F;
    let t = smlawb(frac, frac * (128 - frac), -174);
    if in_log_q7 < 2048 {
        out += (out * t) >> 7;
    } else {
        out += (out >> 7) * t;
    }
    out
}

/// The resampler to 48 kHz (4.2.9 leaves it open; this is the reference's shape): a delay, a 2x
/// all-pass up-sampler, then a 12-phase 8-tap FIR between its samples.
#[derive(Clone)]
pub struct Resampler {
    fs_in_khz: usize,
    delay: usize,
    delay_buf: [i16; 16],
    s_iir: [i32; 6],
    s_fir: [i16; 8],
    inv_ratio_q16: i32,
    batch: usize,
}

impl Resampler {
    pub fn new(fs_in_hz: i32, fs_out_hz: i32) -> Resampler {
        let fs_in_khz = (fs_in_hz / 1000) as usize;
        let delay = match fs_in_khz {
            8 => 0,
            12 => 4,
            _ => 7,
        };
        let mut inv = (((fs_in_hz as i64) << 15) / fs_out_hz as i64) as i32;
        inv <<= 2;
        while smulww(inv, fs_out_hz) < fs_in_hz << 1 {
            inv += 1;
        }
        Resampler { fs_in_khz, delay, delay_buf: [0; 16], s_iir: [0; 6], s_fir: [0; 8], inv_ratio_q16: inv, batch: fs_in_khz * 10 }
    }

    fn up2(&mut self, out: &mut [i16], input: &[i16]) {
        let s = &mut self.s_iir;
        for (k, &x) in input.iter().enumerate() {
            let in32 = (x as i32) << 10;
            let y = in32 - s[0];
            let xx = smulwb(y, UP2_HQ_0[0]);
            let o1 = s[0] + xx;
            s[0] = in32 + xx;
            let y = o1 - s[1];
            let xx = smulwb(y, UP2_HQ_0[1]);
            let o2 = s[1] + xx;
            s[1] = o1 + xx;
            let y = o2 - s[2];
            let xx = smlawb(y, y, UP2_HQ_0[2]);
            let o1b = s[2] + xx;
            s[2] = o2 + xx;
            out[2 * k] = sat16(rshift_round(o1b, 10)) as i16;
            let y = in32 - s[3];
            let xx = smulwb(y, UP2_HQ_1[0]);
            let o1 = s[3] + xx;
            s[3] = in32 + xx;
            let y = o1 - s[4];
            let xx = smulwb(y, UP2_HQ_1[1]);
            let o2 = s[4] + xx;
            s[4] = o1 + xx;
            let y = o2 - s[5];
            let xx = smlawb(y, y, UP2_HQ_1[2]);
            let o1b = s[5] + xx;
            s[5] = o2 + xx;
            out[2 * k + 1] = sat16(rshift_round(o1b, 10)) as i16;
        }
    }

    fn iir_fir(&mut self, out: &mut Vec<i16>, mut input: &[i16]) {
        let mut buf = vec![0i16; 2 * self.batch + 8];
        buf[..8].copy_from_slice(&self.s_fir);
        let mut n_in;
        loop {
            n_in = input.len().min(self.batch);
            let (_, rest) = buf.split_at_mut(8);
            self.up2(&mut rest[..2 * n_in], &input[..n_in]);
            let max_index = (n_in as i32) << 17;
            let mut index = 0i32;
            while index < max_index {
                let t = smulwb(index & 0xFFFF, 12) as usize;
                let p = &buf[(index >> 16) as usize..];
                let f = &FRAC_FIR_12[t];
                let g = &FRAC_FIR_12[11 - t];
                let mut r = p[0] as i32 * f[0];
                r += p[1] as i32 * f[1];
                r += p[2] as i32 * f[2];
                r += p[3] as i32 * f[3];
                r += p[4] as i32 * g[3];
                r += p[5] as i32 * g[2];
                r += p[6] as i32 * g[1];
                r += p[7] as i32 * g[0];
                out.push(sat16(rshift_round(r, 15)) as i16);
                index += self.inv_ratio_q16;
            }
            input = &input[n_in..];
            if !input.is_empty() {
                buf.copy_within(2 * n_in..2 * n_in + 8, 0);
            } else {
                break;
            }
        }
        self.s_fir.copy_from_slice(&buf[2 * n_in..2 * n_in + 8]);
    }

    /// `input` (at least 1 ms) resampled, appended to `out`.
    pub fn process(&mut self, out: &mut Vec<i16>, input: &[i16]) {
        let f = self.fs_in_khz;
        let d = self.delay;
        if input.len() < f {
            return;
        }
        self.delay_buf[d..f].copy_from_slice(&input[..f - d]);
        let first: Vec<i16> = self.delay_buf[..f].to_vec();
        self.iir_fir(out, &first);
        self.iir_fir(out, &input[f - d..input.len() - d]);
        self.delay_buf[..d].copy_from_slice(&input[input.len() - d..]);
    }
}

/// What a frame's indices say (4.2.7.3-4.2.7.6).
#[derive(Default, Clone)]
struct Indices {
    signal_type: i32,
    quant_offset_type: i32,
    gains: [i32; 4],
    nlsf: [i32; 17],
    nlsf_interp_q2: i32,
    lag_index: i32,
    contour_index: i32,
    per_index: usize,
    ltp_index: [usize; 4],
    ltp_scale_index: usize,
    seed: i32,
}

#[derive(Clone, Copy, PartialEq)]
enum Cond {
    Independently,
    IndependentlyNoLtpScaling,
    Conditionally,
}

/// One channel's decoder state (mid or side).
#[derive(Clone)]
struct Channel {
    fs_khz: usize,
    nb_subfr: usize,
    frame_len: usize,
    subfr_len: usize,
    ltp_mem_len: usize,
    lpc_order: usize,
    frames_per_packet: usize,
    prev_gain_q16: i32,
    last_gain_index: i32,
    out_buf: Vec<i16>,
    s_lpc_q14: [i32; 16],
    prev_nlsf_q15: [i32; 16],
    lag_prev: i32,
    prev_signal_type: i32,
    first_frame_after_reset: bool,
    ec_prev_signal_type: i32,
    ec_prev_lag_index: i32,
    vad: [bool; 3],
    lbrr: bool,
    lbrr_flags: [bool; 3],
    resampler: Resampler,
}

impl Channel {
    fn new() -> Channel {
        Channel {
            fs_khz: 0,
            nb_subfr: 4,
            frame_len: 0,
            subfr_len: 0,
            ltp_mem_len: 0,
            lpc_order: 10,
            frames_per_packet: 1,
            prev_gain_q16: 65536,
            last_gain_index: 10,
            out_buf: Vec::new(),
            s_lpc_q14: [0; 16],
            prev_nlsf_q15: [0; 16],
            lag_prev: 100,
            prev_signal_type: 0,
            first_frame_after_reset: true,
            ec_prev_signal_type: 0,
            ec_prev_lag_index: 0,
            vad: [false; 3],
            lbrr: false,
            lbrr_flags: [false; 3],
            resampler: Resampler::new(16000, 48000),
        }
    }

    /// silk_decoder_set_fs.
    fn set_fs(&mut self, fs_khz: usize, nb_subfr: usize) {
        let frame_len = nb_subfr * 5 * fs_khz;
        if fs_khz != self.fs_khz {
            self.resampler = Resampler::new(fs_khz as i32 * 1000, 48000);
            self.ltp_mem_len = 20 * fs_khz;
            self.lpc_order = if fs_khz == 16 { 16 } else { 10 };
            self.first_frame_after_reset = true;
            self.lag_prev = 100;
            self.last_gain_index = 10;
            self.prev_signal_type = 0;
            self.s_lpc_q14 = [0; 16];
        }
        if fs_khz != self.fs_khz {
            self.out_buf = vec![0; 640];
        }
        self.fs_khz = fs_khz;
        self.nb_subfr = nb_subfr;
        self.subfr_len = 5 * fs_khz;
        self.frame_len = frame_len;
    }

    fn contour_table(&self) -> &'static [u8] {
        match (self.fs_khz == 8, self.nb_subfr == 4) {
            (true, true) => &PITCH_CONTOUR_NB_20,
            (true, false) => &PITCH_CONTOUR_NB_10,
            (false, true) => &PITCH_CONTOUR_20,
            (false, false) => &PITCH_CONTOUR_10,
        }
    }

    /// silk_decode_indices.
    fn decode_indices(&mut self, rd: &mut Range, frame: usize, lbrr: bool, cond: Cond) -> Indices {
        let mut ix = Indices::default();
        let t = if lbrr || self.vad[frame] { rd.icdf(&TYPE_VAD, 8) as i32 + 2 } else { rd.icdf(&TYPE_NO_VAD, 8) as i32 };
        ix.signal_type = t >> 1;
        ix.quant_offset_type = t & 1;
        // gains
        if cond == Cond::Conditionally {
            ix.gains[0] = rd.icdf(&DELTA_GAIN, 8) as i32;
        } else {
            ix.gains[0] = (rd.icdf(&GAIN_MSB[ix.signal_type as usize], 8) as i32) << 3;
            ix.gains[0] += rd.icdf(&UNIFORM8, 8) as i32;
        }
        for k in 1..self.nb_subfr {
            ix.gains[k] = rd.icdf(&DELTA_GAIN, 8) as i32;
        }
        // NLSFs
        let wb = self.lpc_order == 16;
        let cb1 = if wb { &NLSF_CB1_ICDF_WB[(ix.signal_type >> 1) as usize] } else { &NLSF_CB1_ICDF_NB_MB[(ix.signal_type >> 1) as usize] };
        ix.nlsf[0] = rd.icdf(cb1, 8) as i32;
        let (sel, _) = nlsf_unpack(self.lpc_order, ix.nlsf[0] as usize);
        for i in 0..self.lpc_order {
            let t = if wb { &NLSF_CB2_ICDF_WB[sel[i]] } else { &NLSF_CB2_ICDF_NB_MB[sel[i]] };
            let mut v = rd.icdf(t, 8) as i32;
            if v == 0 {
                v -= rd.icdf(&NLSF_EXT, 8) as i32;
            } else if v == 8 {
                v += rd.icdf(&NLSF_EXT, 8) as i32;
            }
            ix.nlsf[i + 1] = v - 4;
        }
        ix.nlsf_interp_q2 = if self.nb_subfr == 4 { rd.icdf(&NLSF_INTERP, 8) as i32 } else { 4 };
        if ix.signal_type == 2 {
            // pitch lag
            let mut absolute = true;
            if cond == Cond::Conditionally && self.ec_prev_signal_type == 2 {
                let d = rd.icdf(&PITCH_DELTA, 8) as i32;
                if d > 0 {
                    ix.lag_index = self.ec_prev_lag_index + d - 9;
                    absolute = false;
                }
            }
            if absolute {
                ix.lag_index = rd.icdf(&PITCH_LAG, 8) as i32 * (self.fs_khz as i32 >> 1);
                let low: &[u8] = match self.fs_khz {
                    8 => &UNIFORM4,
                    12 => &UNIFORM6,
                    _ => &UNIFORM8,
                };
                ix.lag_index += rd.icdf(low, 8) as i32;
            }
            self.ec_prev_lag_index = ix.lag_index;
            ix.contour_index = rd.icdf(self.contour_table(), 8) as i32;
            ix.per_index = rd.icdf(&LTP_PER_INDEX, 8);
            for k in 0..self.nb_subfr {
                ix.ltp_index[k] = match ix.per_index {
                    0 => rd.icdf(&LTP_GAIN_ICDF_0, 8),
                    1 => rd.icdf(&LTP_GAIN_ICDF_1, 8),
                    _ => rd.icdf(&LTP_GAIN_ICDF_2, 8),
                };
            }
            ix.ltp_scale_index = if cond == Cond::Independently { rd.icdf(&LTP_SCALE, 8) } else { 0 };
        }
        self.ec_prev_signal_type = ix.signal_type;
        ix.seed = rd.icdf(&UNIFORM4, 8) as i32;
        ix
    }
}

/// For a stage-1 vector: each coefficient's stage-2 PDF and its predictor.
fn nlsf_unpack(order: usize, cb1: usize) -> ([usize; 16], [i32; 16]) {
    let (sel_t, pred_t): (&[u8], &[u8]) = if order == 16 { (&NLSF_CB2_SELECT_WB, &NLSF_PRED_WB) } else { (&NLSF_CB2_SELECT_NB_MB, &NLSF_PRED_NB_MB) };
    let mut sel = [0usize; 16];
    let mut pred = [0i32; 16];
    for i in (0..order).step_by(2) {
        let e = sel_t[cb1 * order / 2 + i / 2] as usize;
        sel[i] = (e >> 1) & 7;
        pred[i] = pred_t.get(i + (e & 1) * (order - 1)).copied().unwrap_or(0) as i32;
        sel[i + 1] = (e >> 5) & 7;
        pred[i + 1] = pred_t.get(i + ((e >> 4) & 1) * (order - 1) + 1).copied().unwrap_or(0) as i32;
    }
    (sel, pred)
}

/// The weights of a stage-1 vector (4.2.7.5.3): from the distances to its neighbours.
fn nlsf_weights(cb: &[u8]) -> [i32; 16] {
    let d = cb.len();
    let mut w = [0i32; 16];
    for k in 0..d {
        let prev = if k == 0 { 0 } else { cb[k - 1] as i32 };
        let next = if k + 1 == d { 256 } else { cb[k + 1] as i32 };
        let c = cb[k] as i32;
        let w2 = ((1024 / (c - prev).max(1)) + (1024 / (next - c).max(1))) << 16;
        let i = 32 - (w2 as u32).leading_zeros() as i32;
        let f = (w2 >> (i - 8)) & 127;
        let y = if i & 1 == 1 { 32768 } else { 46214 } >> ((32 - i) >> 1);
        w[k] = y + ((213 * f * y) >> 16);
    }
    w
}

/// silk_NLSF_decode: the stage-1 vector, the stage-2 residual, then stabilization.
fn nlsf_decode(ix: &[i32; 17], order: usize) -> [i32; 16] {
    let (_, pred) = nlsf_unpack(order, ix[0] as usize);
    let (step, cb): (i32, &[u8]) = if order == 16 { (9830, &NLSF_CB1_WB[ix[0] as usize][..]) } else { (11796, &NLSF_CB1_NB_MB[ix[0] as usize][..]) };
    // residual dequantization, last coefficient first (4.2.7.5.3)
    let mut res = [0i32; 16];
    let mut out_q10 = 0i32;
    for i in (0..order).rev() {
        let pred_q10 = (smulbb(out_q10, pred[i])) >> 8;
        out_q10 = ix[i + 1] << 10;
        if out_q10 > 0 {
            out_q10 -= 102;
        } else if out_q10 < 0 {
            out_q10 += 102;
        }
        out_q10 = smlawb(pred_q10, out_q10, step);
        res[i] = out_q10;
    }
    let w = nlsf_weights(cb);
    let mut nlsf = [0i32; 16];
    for i in 0..order {
        let v = ((res[i] << 14) / w[i].max(1)) + ((cb[i] as i32) << 7);
        nlsf[i] = v.clamp(0, 32767);
    }
    let dmin: &[i32] = if order == 16 { &NLSF_DELTA_MIN_WB } else { &NLSF_DELTA_MIN_NB_MB };
    nlsf_stabilize(&mut nlsf[..order], dmin);
    nlsf
}

/// silk_NLSF_stabilize (4.2.7.5.4).
pub fn nlsf_stabilize(nlsf: &mut [i32], dmin: &[i32]) {
    let l = nlsf.len();
    for _ in 0..20 {
        let mut min_diff = nlsf[0] - dmin[0];
        let mut imin = 0;
        for i in 1..l {
            let d = nlsf[i] - (nlsf[i - 1] + dmin[i]);
            if d < min_diff {
                min_diff = d;
                imin = i;
            }
        }
        let d = (1 << 15) - (nlsf[l - 1] + dmin[l]);
        if d < min_diff {
            min_diff = d;
            imin = l;
        }
        if min_diff >= 0 {
            return;
        }
        if imin == 0 {
            nlsf[0] = dmin[0];
        } else if imin == l {
            nlsf[l - 1] = (1 << 15) - dmin[l];
        } else {
            let mut min_center = 0;
            for k in 0..imin {
                min_center += dmin[k];
            }
            min_center += dmin[imin] >> 1;
            let mut max_center = 1 << 15;
            for k in (imin + 1..=l).rev() {
                max_center -= dmin[k];
            }
            max_center -= dmin[imin] >> 1;
            let center = limit(rshift_round(nlsf[imin - 1] + nlsf[imin], 1), min_center, max_center);
            nlsf[imin - 1] = center - (dmin[imin] >> 1);
            nlsf[imin] = nlsf[imin - 1] + dmin[imin];
        }
    }
    // the fall-back
    nlsf.sort_unstable();
    nlsf[0] = nlsf[0].max(dmin[0]);
    for i in 1..l {
        nlsf[i] = nlsf[i].max(sat16(nlsf[i - 1] + dmin[i]).max(-32768));
    }
    nlsf[l - 1] = nlsf[l - 1].min((1 << 15) - dmin[l]);
    for i in (0..l - 1).rev() {
        nlsf[i] = nlsf[i].min(nlsf[i + 1] - dmin[i + 1]);
    }
}

fn bwexpander_32(ar: &mut [i32], chirp: i32) {
    let mut c = chirp;
    let minus_one = c - 65536;
    let d = ar.len();
    for a in ar.iter_mut().take(d - 1) {
        *a = smulww(c, *a);
        c += rshift_round(c.wrapping_mul(minus_one), 16);
    }
    ar[d - 1] = smulww(c, ar[d - 1]);
}

/// silk_LPC_inverse_pred_gain: 0 when the filter is unstable (or nearly so), else 1/gain in Q30.
pub fn lpc_inverse_pred_gain(a_q12: &[i32]) -> i32 {
    const QA: i32 = 24;
    const A_LIMIT: i32 = 16773022; // 0.99975 in Q24
    const LIMIT: i32 = 107374; // 1/10000 in Q30
    let order = a_q12.len();
    let mut dc = 0;
    let mut a: [i32; 16] = [0; 16];
    for k in 0..order {
        dc += a_q12[k];
        a[k] = a_q12[k] << (QA - 12);
    }
    if dc >= 4096 {
        return 0;
    }
    let mut inv_gain = 1i32 << 30;
    for k in (1..order).rev() {
        if a[k] > A_LIMIT || a[k] < -A_LIMIT {
            return 0;
        }
        let rc_q31 = -(a[k] << (31 - QA));
        let rc_mult1 = (1i32 << 30) - smmul(rc_q31, rc_q31);
        inv_gain = smmul(inv_gain, rc_mult1) << 2;
        if inv_gain < LIMIT {
            return 0;
        }
        let mult2q = 32 - clz32(rc_mult1.abs());
        let rc_mult2 = inverse32_varq(rc_mult1, mult2q + 30);
        for n in 0..(k + 1) >> 1 {
            let t1 = a[n];
            let t2 = a[k - n - 1];
            let f2 = rshift_round64(t2 as i64 * rc_q31 as i64, 31) as i32;
            let v = rshift_round64((t1.saturating_sub(f2)) as i64 * rc_mult2 as i64, mult2q as u32);
            if v > i32::MAX as i64 || v < i32::MIN as i64 {
                return 0;
            }
            a[n] = v as i32;
            let f1 = rshift_round64(t1 as i64 * rc_q31 as i64, 31) as i32;
            let v = rshift_round64((t2.saturating_sub(f1)) as i64 * rc_mult2 as i64, mult2q as u32);
            if v > i32::MAX as i64 || v < i32::MIN as i64 {
                return 0;
            }
            a[k - n - 1] = v as i32;
        }
    }
    if a[0] > A_LIMIT || a[0] < -A_LIMIT {
        return 0;
    }
    let rc_q31 = -(a[0] << (31 - QA));
    let rc_mult1 = (1i32 << 30) - smmul(rc_q31, rc_q31);
    inv_gain = smmul(inv_gain, rc_mult1) << 2;
    if inv_gain < LIMIT {
        return 0;
    }
    inv_gain
}

/// silk_NLSF2A (4.2.7.5.6-4.2.7.5.8): the LPC filter in Q12, fitted to 16 bits and stable.
pub fn nlsf2a(nlsf: &[i32]) -> [i32; 16] {
    let d = nlsf.len();
    let order: &[usize] = if d == 16 { &LSF_ORDER_16 } else { &LSF_ORDER_10 };
    let mut c = [0i32; 16];
    for k in 0..d {
        let f_int = (nlsf[k] >> 8) as usize;
        let f_frac = nlsf[k] - ((f_int as i32) << 8);
        let cv = LSF_COS_Q12[f_int.min(127)];
        let delta = LSF_COS_Q12[(f_int + 1).min(128)] - cv;
        c[order[k]] = rshift_round((cv << 8) + delta * f_frac, 4);
    }
    let dd = d / 2;
    let poly = |off: usize| -> [i32; 9] {
        let mut out = [0i32; 9];
        out[0] = 1 << 16;
        out[1] = -c[off];
        for k in 1..dd {
            let f = c[2 * k + off] as i64;
            out[k + 1] = (out[k - 1] << 1) - rshift_round64(f * out[k] as i64, 16) as i32;
            for n in (2..=k).rev() {
                out[n] += out[n - 2] - rshift_round64(f * out[n - 1] as i64, 16) as i32;
            }
            out[1] -= f as i32;
        }
        out
    };
    let p = poly(0);
    let q = poly(1);
    let mut a32 = [0i32; 16];
    for k in 0..dd {
        let pt = p[k + 1] + p[k];
        let qt = q[k + 1] - q[k];
        a32[k] = -qt - pt;
        a32[d - k - 1] = qt - pt;
    }
    let mut a = [0i32; 16];
    // silk_LPC_fit: 17 bits to 12, with bandwidth expansion while too large
    let mut i = 0;
    while i < 10 {
        let (mut maxabs, mut idx) = (0i32, 0usize);
        for (k, &v) in a32[..d].iter().enumerate() {
            if v.abs() > maxabs {
                maxabs = v.abs();
                idx = k;
            }
        }
        let maxabs = rshift_round(maxabs, 5);
        if maxabs > 32767 {
            let maxabs = maxabs.min(163838);
            let chirp = 65470 - ((maxabs - 32767) << 14) / ((maxabs * (idx as i32 + 1)) >> 2);
            bwexpander_32(&mut a32[..d], chirp);
        } else {
            break;
        }
        i += 1;
    }
    if i == 10 {
        for k in 0..d {
            a[k] = sat16(rshift_round(a32[k], 5));
            a32[k] = a[k] << 5;
        }
    } else {
        for k in 0..d {
            a[k] = rshift_round(a32[k], 5);
        }
    }
    for i in 0..16 {
        if lpc_inverse_pred_gain(&a[..d]) == 0 {
            bwexpander_32(&mut a32[..d], 65536 - (2 << i));
            for k in 0..d {
                a[k] = rshift_round(a32[k], 5);
            }
        } else {
            break;
        }
    }
    a
}

/// What `decode_parameters` makes of the indices.
struct Ctrl {
    pitch_l: [i32; 4],
    gains_q16: [i32; 4],
    pred_coef_q12: [[i32; 16]; 2],
    ltp_coef_q14: [i32; 20],
    ltp_scale_q14: i32,
    /// The first half of the frame has its own (interpolated) LPC filter: w_Q2 < 4 as used, which
    /// is 4 after a reset or an uncoded side frame whatever was coded (4.2.7.5.5, 4.2.7.9.1).
    interp: bool,
}

/// Stereo state (4.2.8).
#[derive(Clone, Default)]
struct Stereo {
    pred_prev_q13: [i32; 2],
    s_mid: [i16; 2],
    s_side: [i16; 2],
}

/// The SILK decoder of one Opus stream.
pub struct Silk {
    ch: [Channel; 2],
    stereo: Stereo,
    channels_api: usize,
    channels_internal: usize,
    prev_decode_only_middle: bool,
    frames_decoded: usize,
}

impl Silk {
    pub fn new(channels_api: usize) -> Silk {
        Silk { ch: [Channel::new(), Channel::new()], stereo: Stereo::default(), channels_api, channels_internal: 1, prev_decode_only_middle: false, frames_decoded: 0 }
    }

    /// silk_InitDecoder: everything as at the start.
    pub fn reset(&mut self) {
        *self = Silk::new(self.channels_api);
    }

    /// Decodes one SILK frame (10 or 20 ms) of an Opus frame of `payload_ms`, at `fs_hz` inside,
    /// `channels` coded: 48 kHz samples (int16 scale), channels interleaved as the API's, added
    /// to `out`. `first` is the first call for this Opus frame (it reads the header bits).
    pub fn decode(&mut self, rd: &mut Range, first: bool, payload_ms: usize, fs_hz: usize, channels: usize, out: &mut Vec<f32>) {
        if first {
            self.frames_decoded = 0;
        }
        if channels > self.channels_internal {
            self.ch[1] = Channel::new();
        }
        let fs_khz = (fs_hz >> 10) + 1;
        if self.frames_decoded == 0 {
            let (per, subfr) = match payload_ms {
                10 => (1, 2),
                40 => (2, 4),
                60 => (3, 4),
                _ => (1, 4),
            };
            for n in 0..channels {
                self.ch[n].frames_per_packet = per;
                self.ch[n].set_fs(fs_khz, subfr);
            }
        }
        if self.channels_api == 2 && channels == 2 && self.channels_internal == 1 {
            self.stereo.pred_prev_q13 = [0; 2];
            self.stereo.s_side = [0; 2];
            self.ch[1].resampler = self.ch[0].resampler.clone();
        }
        self.channels_internal = channels;
        let per = self.ch[0].frames_per_packet;
        if self.frames_decoded == 0 {
            // VAD and LBRR flags (4.2.3, 4.2.4)
            for n in 0..channels {
                for i in 0..per {
                    self.ch[n].vad[i] = rd.bit_logp(1);
                }
                self.ch[n].lbrr = rd.bit_logp(1);
            }
            for n in 0..channels {
                self.ch[n].lbrr_flags = [false; 3];
                if self.ch[n].lbrr {
                    if per == 1 {
                        self.ch[n].lbrr_flags[0] = true;
                    } else {
                        let sym = if per == 2 { rd.icdf(&LBRR_40, 8) } else { rd.icdf(&LBRR_60, 8) } + 1;
                        for i in 0..per {
                            self.ch[n].lbrr_flags[i] = (sym >> i) & 1 == 1;
                        }
                    }
                }
            }
            // the LBRR frames, read past (no loss is concealed with them here)
            for i in 0..per {
                for n in 0..channels {
                    if self.ch[n].lbrr_flags[i] {
                        if channels == 2 && n == 0 {
                            stereo_pred(rd);
                            if !self.ch[1].lbrr_flags[i] {
                                rd.icdf(&STEREO_ONLY_MID, 8);
                            }
                        }
                        let cond = if i > 0 && self.ch[n].lbrr_flags[i - 1] { Cond::Conditionally } else { Cond::Independently };
                        let ix = self.ch[n].decode_indices(rd, i, true, cond);
                        let mut pulses = vec![0i32; self.ch[n].frame_len];
                        decode_pulses(rd, &mut pulses, ix.signal_type, ix.quant_offset_type);
                    }
                }
            }
        }
        // stereo prediction for this frame
        let mut pred_q13 = [0i32; 2];
        let mut only_middle = false;
        if channels == 2 {
            pred_q13 = stereo_pred(rd);
            if !self.ch[1].vad[self.frames_decoded] {
                only_middle = rd.icdf(&STEREO_ONLY_MID, 8) == 1;
            }
        }
        if channels == 2 && !only_middle && self.prev_decode_only_middle {
            let c = &mut self.ch[1];
            c.out_buf.iter_mut().for_each(|x| *x = 0);
            c.s_lpc_q14 = [0; 16];
            c.lag_prev = 100;
            c.last_gain_index = 10;
            c.prev_signal_type = 0;
            c.first_frame_after_reset = true;
        }
        let flen = self.ch[0].frame_len;
        let mut bufs = [vec![0i16; flen + 2], vec![0i16; flen + 2]];
        for n in 0..channels {
            if n == 0 || !only_middle {
                let fi = self.frames_decoded;
                let cond = if fi == 0 {
                    Cond::Independently
                } else if n == 1 && self.prev_decode_only_middle {
                    Cond::IndependentlyNoLtpScaling
                } else {
                    Cond::Conditionally
                };
                let c = &mut self.ch[n];
                let ix = c.decode_indices(rd, fi, false, cond);
                let mut pulses = vec![0i32; c.frame_len];
                decode_pulses(rd, &mut pulses, ix.signal_type, ix.quant_offset_type);
                let ctrl = c.decode_parameters(&ix, cond);
                c.decode_core(&ix, &ctrl, &pulses, &mut bufs[n][2..]);
                // the output buffer moves on (silk_decode_frame)
                let mv = c.ltp_mem_len - c.frame_len;
                c.out_buf.copy_within(c.frame_len..c.frame_len + mv, 0);
                c.out_buf[mv..mv + c.frame_len].copy_from_slice(&bufs[n][2..]);
                c.lag_prev = ctrl.pitch_l[c.nb_subfr - 1];
                c.prev_signal_type = ix.signal_type;
                c.first_frame_after_reset = false;
            }
        }
        self.frames_decoded += 1;
        let [b0, b1] = &mut bufs;
        if self.channels_api == 2 && channels == 2 {
            ms_to_lr(&mut self.stereo, b0, b1, pred_q13, self.ch[0].fs_khz);
        } else {
            b0[..2].copy_from_slice(&self.stereo.s_mid);
            self.stereo.s_mid.copy_from_slice(&b0[flen..flen + 2]);
        }
        let mut r0 = Vec::with_capacity(flen * 6);
        self.ch[0].resampler.process(&mut r0, &b0[1..flen + 1]);
        if self.channels_api == 2 {
            let r1 = if channels == 2 {
                let mut r1 = Vec::with_capacity(flen * 6);
                self.ch[1].resampler.process(&mut r1, &b1[1..flen + 1]);
                r1
            } else {
                r0.clone()
            };
            for (a, b) in r0.iter().zip(&r1) {
                out.push(*a as f32);
                out.push(*b as f32);
            }
        } else {
            out.extend(r0.iter().map(|&a| a as f32));
        }
        self.prev_decode_only_middle = only_middle;
    }
}

/// The stereo prediction weights (4.2.7.1).
fn stereo_pred(rd: &mut Range) -> [i32; 2] {
    let n = rd.icdf(&STEREO_JOINT, 8);
    let mut ix = [[0usize; 3]; 2];
    ix[0][2] = n / 5;
    ix[1][2] = n - 5 * ix[0][2];
    for i in &mut ix {
        i[0] = rd.icdf(&UNIFORM3, 8);
        i[1] = rd.icdf(&UNIFORM5, 8);
    }
    let mut pred = [0i32; 2];
    for k in 0..2 {
        let i0 = (ix[k][0] + 3 * ix[k][2]).min(14);
        let low = STEREO_PRED_Q13[i0];
        let step = smulwb(STEREO_PRED_Q13[i0 + 1] - low, 6554);
        pred[k] = low + step * (2 * ix[k][1] as i32 + 1);
    }
    pred[0] -= pred[1];
    pred
}

/// The excitation's pulses (4.2.7.8): rate level, counts per block, the shell splits, LSBs, signs.
fn decode_pulses(rd: &mut Range, pulses: &mut [i32], signal_type: i32, quant_offset_type: i32) {
    let flen = pulses.len();
    let rate = rd.icdf(&RATE_LEVEL[(signal_type >> 1) as usize], 8);
    let mut iter = flen >> 4;
    if iter * 16 < flen {
        iter += 1;
    }
    let mut sum = vec![0i32; iter];
    let mut lshifts = vec![0u32; iter];
    for i in 0..iter {
        sum[i] = rd.icdf(&PULSES_PER_BLOCK[rate], 8) as i32;
        while sum[i] == 17 {
            lshifts[i] += 1;
            let t: &[u8] = if lshifts[i] == 10 { &PULSES_PER_BLOCK[9][1..] } else { &PULSES_PER_BLOCK[9] };
            sum[i] = rd.icdf(t, 8) as i32;
            if lshifts[i] > 10 {
                break;
            }
        }
    }
    let mut padded = vec![0i32; iter * 16];
    for i in 0..iter {
        if sum[i] > 0 {
            shell(rd, &mut padded[i * 16..i * 16 + 16], sum[i] as usize);
        }
    }
    for i in 0..iter {
        if lshifts[i] > 0 {
            for k in 0..16 {
                let mut q = padded[i * 16 + k];
                for _ in 0..lshifts[i] {
                    q = (q << 1) + rd.icdf(&LSB, 8) as i32;
                }
                padded[i * 16 + k] = q;
            }
            sum[i] |= (lshifts[i] as i32) << 5;
        }
    }
    // signs (4.2.7.8.5)
    let t = &SIGN[(quant_offset_type + 2 * signal_type) as usize];
    for i in 0..iter {
        let p = sum[i];
        if p > 0 {
            let icdf = [t[((p & 0x1F) as usize).min(6)], 0];
            for q in padded[i * 16..i * 16 + 16].iter_mut() {
                if *q > 0 && rd.icdf(&icdf, 8) == 0 {
                    *q = -*q;
                }
            }
        }
    }
    pulses.copy_from_slice(&padded[..flen]);
}

fn split(rd: &mut Range, p: usize, table: &[u8; 152]) -> (usize, usize) {
    if p == 0 {
        return (0, 0);
    }
    let a = rd.icdf(&table[SHELL_OFFSETS[p.min(16)]..], 8).min(p);
    (a, p - a)
}

/// The shell decoder (4.2.7.8.3): 16 samples split in halves down to single ones.
fn shell(rd: &mut Range, out: &mut [i32], p: usize) {
    let (a8, b8) = split(rd, p, &SHELL[3]);
    for (h, p8) in [a8, b8].into_iter().enumerate() {
        let (a4, b4) = split(rd, p8, &SHELL[2]);
        for (q, p4) in [a4, b4].into_iter().enumerate() {
            let (a2, b2) = split(rd, p4, &SHELL[1]);
            for (r, p2) in [a2, b2].into_iter().enumerate() {
                let (x, y) = split(rd, p2, &SHELL[0]);
                let at = h * 8 + q * 4 + r * 2;
                out[at] = x as i32;
                out[at + 1] = y as i32;
            }
        }
    }
}

/// silk_stereo_MS_to_LR (4.2.8): the side predicted from the mid, then the sum and difference.
fn ms_to_lr(st: &mut Stereo, x1: &mut [i16], x2: &mut [i16], pred_q13: [i32; 2], fs_khz: usize) {
    let n = x1.len() - 2;
    x1[..2].copy_from_slice(&st.s_mid);
    x2[..2].copy_from_slice(&st.s_side);
    st.s_mid.copy_from_slice(&x1[n..n + 2]);
    st.s_side.copy_from_slice(&x2[n..n + 2]);
    let mut p0 = st.pred_prev_q13[0];
    let mut p1 = st.pred_prev_q13[1];
    let interp = 8 * fs_khz;
    let denom = (1 << 16) / interp as i32;
    let d0 = rshift_round(smulbb(pred_q13[0] - st.pred_prev_q13[0], denom), 16);
    let d1 = rshift_round(smulbb(pred_q13[1] - st.pred_prev_q13[1], denom), 16);
    for i in 0..n {
        if i < interp {
            p0 += d0;
            p1 += d1;
        } else {
            p0 = pred_q13[0];
            p1 = pred_q13[1];
        }
        let sum = (x1[i] as i32 + x1[i + 2] as i32 + ((x1[i + 1] as i32) << 1)) << 9;
        let sum = smlawb((x2[i + 1] as i32) << 8, sum, p0);
        let sum = smlawb(sum, (x1[i + 1] as i32) << 11, p1);
        x2[i + 1] = sat16(rshift_round(sum, 8)) as i16;
    }
    st.pred_prev_q13 = pred_q13;
    for i in 1..=n {
        let s = x1[i] as i32 + x2[i] as i32;
        let d = x1[i] as i32 - x2[i] as i32;
        x1[i] = sat16(s) as i16;
        x2[i] = sat16(d) as i16;
    }
}

impl Channel {
    /// silk_decode_parameters: gains, LPC filters (interpolated for the first half), pitch, LTP.
    fn decode_parameters(&mut self, ix: &Indices, cond: Cond) -> Ctrl {
        let mut ctrl = Ctrl { pitch_l: [0; 4], gains_q16: [0; 4], pred_coef_q12: [[0; 16]; 2], ltp_coef_q14: [0; 20], ltp_scale_q14: 0, interp: false };
        // gains (4.2.7.4)
        for k in 0..self.nb_subfr {
            if k == 0 && cond != Cond::Conditionally {
                self.last_gain_index = ix.gains[0].max(self.last_gain_index - 16);
            } else {
                let t = ix.gains[k] - 4;
                let thr = 8 + self.last_gain_index;
                if t > thr {
                    self.last_gain_index += (t << 1) - thr;
                } else {
                    self.last_gain_index += t;
                }
            }
            self.last_gain_index = self.last_gain_index.clamp(0, 63);
            ctrl.gains_q16[k] = log2lin((smulwb(1907825, self.last_gain_index) + 2090).min(3967));
        }
        let d = self.lpc_order;
        let nlsf = nlsf_decode(&ix.nlsf, d);
        ctrl.pred_coef_q12[1] = nlsf2a(&nlsf[..d]);
        let interp = if self.first_frame_after_reset { 4 } else { ix.nlsf_interp_q2 };
        ctrl.interp = interp < 4;
        if interp < 4 {
            let mut n0 = [0i32; 16];
            for i in 0..d {
                n0[i] = self.prev_nlsf_q15[i] + ((interp * (nlsf[i] - self.prev_nlsf_q15[i])) >> 2);
            }
            ctrl.pred_coef_q12[0] = nlsf2a(&n0[..d]);
        } else {
            ctrl.pred_coef_q12[0] = ctrl.pred_coef_q12[1];
        }
        self.prev_nlsf_q15[..d].copy_from_slice(&nlsf[..d]);
        if ix.signal_type == 2 {
            // pitch lags (4.2.7.6.1)
            let min_lag = 2 * self.fs_khz as i32;
            let max_lag = 18 * self.fs_khz as i32;
            let lag = min_lag + ix.lag_index;
            let ci = ix.contour_index as usize;
            for k in 0..self.nb_subfr {
                let off = match (self.fs_khz == 8, self.nb_subfr == 4) {
                    (true, true) => CB_LAGS_NB_20.get(ci).map_or(0, |v| v[k]),
                    (true, false) => CB_LAGS_NB_10.get(ci).map_or(0, |v| v[k]),
                    (false, true) => CB_LAGS_20.get(ci).map_or(0, |v| v[k]),
                    (false, false) => CB_LAGS_10.get(ci).map_or(0, |v| v[k]),
                } as i32;
                ctrl.pitch_l[k] = (lag + off).clamp(min_lag, max_lag);
            }
            for k in 0..self.nb_subfr {
                let v: [i8; 5] = match ix.per_index {
                    0 => LTP_VQ_0[ix.ltp_index[k].min(7)],
                    1 => LTP_VQ_1[ix.ltp_index[k].min(15)],
                    _ => LTP_VQ_2[ix.ltp_index[k].min(31)],
                };
                for i in 0..5 {
                    ctrl.ltp_coef_q14[k * 5 + i] = (v[i] as i32) << 7;
                }
            }
            ctrl.ltp_scale_q14 = LTP_SCALES_Q14[ix.ltp_scale_index.min(2)];
        }
        ctrl
    }

    /// silk_decode_core (4.2.7.9): excitation, LTP and LPC synthesis, the gains.
    fn decode_core(&mut self, ix: &Indices, ctrl: &Ctrl, pulses: &[i32], xq: &mut [i16]) {
        let flen = self.frame_len;
        let sl = self.subfr_len;
        let d = self.lpc_order;
        let ltp_mem = self.ltp_mem_len;
        let mut s_ltp = vec![0i16; ltp_mem];
        let mut s_ltp_q15 = vec![0i32; ltp_mem + flen];
        let mut exc = vec![0i32; flen];
        let offset = QUANT_OFFSET_Q10[(ix.signal_type >> 1) as usize][ix.quant_offset_type as usize];
        let interp_flag = ctrl.interp;
        let mut seed = ix.seed;
        for i in 0..flen {
            seed = seed.wrapping_mul(196314165).wrapping_add(907633515);
            let mut e = pulses[i] << 14;
            if e > 0 {
                e -= 80 << 4;
            } else if e < 0 {
                e += 80 << 4;
            }
            e += offset << 4;
            if seed < 0 {
                e = -e;
            }
            exc[i] = e;
            seed = seed.wrapping_add(pulses[i]);
        }
        let mut s_lpc = [0i32; 32 + 320];
        s_lpc[..16].copy_from_slice(&self.s_lpc_q14);
        let mut ltp_idx = ltp_mem;
        let mut pres = vec![0i32; sl];
        for k in 0..self.nb_subfr {
            let a = &ctrl.pred_coef_q12[k >> 1];
            let b = &ctrl.ltp_coef_q14[k * 5..k * 5 + 5];
            let gain_q10 = ctrl.gains_q16[k] >> 6;
            let mut inv_gain_q31 = inverse32_varq(ctrl.gains_q16[k], 47);
            let gain_adj_q16 = if ctrl.gains_q16[k] != self.prev_gain_q16 {
                let g = div32_varq(self.prev_gain_q16, ctrl.gains_q16[k], 16);
                for v in s_lpc[..16].iter_mut() {
                    *v = smulww(g, *v);
                }
                g
            } else {
                1 << 16
            };
            self.prev_gain_q16 = ctrl.gains_q16[k];
            let ex = &exc[k * sl..(k + 1) * sl];
            if ix.signal_type == 2 {
                let lag = ctrl.pitch_l[k] as usize;
                if k == 0 || (k == 2 && interp_flag) {
                    // re-whitening with the new LPC coefficients
                    let start = ltp_mem as isize - lag as isize - d as isize - 2;
                    let start = start.max(0) as usize;
                    if k == 2 {
                        self.out_buf[ltp_mem..ltp_mem + 2 * sl].copy_from_slice(&xq[..2 * sl]);
                    }
                    let input = &self.out_buf[start + k * sl..start + k * sl + (ltp_mem - start)];
                    lpc_analysis(&mut s_ltp[start..], input, &a[..d]);
                    if k == 0 {
                        inv_gain_q31 = smulwb(inv_gain_q31, ctrl.ltp_scale_q14) << 2;
                    }
                    for i in 0..(lag + 2).min(ltp_mem) {
                        s_ltp_q15[ltp_idx - i - 1] = smulwb(inv_gain_q31, s_ltp[ltp_mem - i - 1] as i32);
                    }
                } else if gain_adj_q16 != 1 << 16 {
                    for i in 0..(lag + 2).min(ltp_idx) {
                        let j = ltp_idx - i - 1;
                        s_ltp_q15[j] = smulww(gain_adj_q16, s_ltp_q15[j]);
                    }
                }
                // long-term prediction
                for i in 0..sl {
                    let base = ltp_idx as isize - lag as isize + 2;
                    let at = |o: isize| -> i32 { s_ltp_q15.get((base - o) as usize).copied().unwrap_or(0) };
                    let mut p = 2i32;
                    p = smlawb(p, at(0), b[0]);
                    p = smlawb(p, at(1), b[1]);
                    p = smlawb(p, at(2), b[2]);
                    p = smlawb(p, at(3), b[3]);
                    p = smlawb(p, at(4), b[4]);
                    pres[i] = ex[i].wrapping_add(p << 1);
                    s_ltp_q15[ltp_idx] = pres[i] << 1;
                    ltp_idx += 1;
                }
            } else {
                pres.copy_from_slice(ex);
            }
            for i in 0..sl {
                let mut p = (d >> 1) as i32;
                for j in 0..d {
                    p = smlawb(p, s_lpc[16 + i - j - 1], a[j]);
                }
                s_lpc[16 + i] = pres[i].saturating_add(lshift_sat32(p, 4));
                xq[k * sl + i] = sat16(rshift_round(smulww(s_lpc[16 + i], gain_q10), 8)) as i16;
            }
            s_lpc.copy_within(sl..sl + 16, 0);
        }
        self.s_lpc_q14.copy_from_slice(&s_lpc[..16]);
    }
}

/// silk_LPC_analysis_filter: the residual of `input` through A(z); the first `d` outputs zero.
fn lpc_analysis(out: &mut [i16], input: &[i16], b: &[i32]) {
    let d = b.len();
    let len = input.len().min(out.len());
    for ix in d..len {
        let mut acc = 0i32;
        for j in 0..d {
            acc = acc.wrapping_add(smulbb(input[ix - 1 - j] as i32, b[j]));
        }
        let v = ((input[ix] as i32) << 12).wrapping_sub(acc);
        out[ix] = sat16(rshift_round(v, 12)) as i16;
    }
    for o in out.iter_mut().take(d.min(len)) {
        *o = 0;
    }
}
