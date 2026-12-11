//! MPEG audio Layers I and II (MP1, MP2: DAB and DVB broadcasts, old CDs of sound), decoded from
//! ISO/IEC 11172-3 2.4.1.5-2.4.1.6 and 2.4.3.2-2.4.3.3, and 13818-3's lower rates for Layer II:
//! the bit allocation, the scale factors (Layer II's chosen by `scfsi`), the samples (Layer II's
//! grouped in threes for 3, 5 and 9 steps), requantization, joint stereo's shared subbands above
//! the bound, and the polyphase synthesis ([`crate::synth`]).

use crate::mp3::{Bits, Outcome};
use crate::mpeg::{crc_matches, Header, Version};
use crate::synth::Synth;

/// The steps of each allocation, a row a kind of subband (11172-3 Tables B.2a-d, 13818-3
/// Table B.1); 0: nothing sent.
const ROW_A0: [u16; 16] = [0, 3, 7, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383, 32767, 65535];
const ROW_A1: [u16; 16] = [0, 3, 5, 7, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 65535];
const ROW_A2: [u16; 8] = [0, 3, 5, 7, 9, 15, 31, 65535];
const ROW_A3: [u16; 4] = [0, 3, 5, 65535];
const ROW_C0: [u16; 16] = [0, 3, 5, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383, 32767];
const ROW_C1: [u16; 8] = [0, 3, 5, 9, 15, 31, 63, 127];
const ROW_L0: [u16; 16] = [0, 3, 5, 7, 9, 15, 31, 63, 127, 255, 511, 1023, 2047, 4095, 8191, 16383];
const ROW_L2: [u16; 4] = [0, 3, 5, 9];

/// Layer II's allocation table for a frame: each subband's row, up to `sblimit`.
fn table(h: &Header) -> Vec<&'static [u16]> {
    let rows = |spec: &[(usize, &'static [u16])]| -> Vec<&'static [u16]> { spec.iter().flat_map(|&(n, r)| std::iter::repeat_n(r, n)).collect() };
    if h.version != Version::Mpeg1 {
        return rows(&[(4, &ROW_L0), (7, &ROW_C1), (19, &ROW_L2)]);
    }
    let per_channel = h.bitrate / h.channels();
    let (a, b, c, d) = (&[(3, &ROW_A0[..]), (8, &ROW_A1), (12, &ROW_A2), (4, &ROW_A3)][..], &[(3, &ROW_A0[..]), (8, &ROW_A1), (12, &ROW_A2), (7, &ROW_A3)][..], &[(2, &ROW_C0[..]), (6, &ROW_C1)][..], &[(2, &ROW_C0[..]), (10, &ROW_C1)][..]);
    rows(match (per_channel, h.rate) {
        (1..=48, 32_000) => d,
        (1..=48, _) => c,
        (_, 48_000) => a,
        (56..=80, _) => a,
        _ => b,
    })
}

/// A sample's value from its code: (2c - (steps - 1)) / steps (the standard's C(s''' + D) with
/// the code's top bit turned over, in one step).
fn value(code: u32, steps: u32) -> f32 {
    (2.0 * code as f32 - (steps - 1) as f32) / steps as f32
}

/// Scale factor `i` (Table B.1: 2^(1 - i/3)); 63 is none.
fn scale(i: u32) -> f32 {
    if i >= 63 {
        0.0
    } else {
        (1.0 - i as f32 / 3.0).exp2()
    }
}

/// The Layer I and II decoder: each channel's filterbank.
#[derive(Default)]
pub struct Layer12 {
    synth: [Synth; 2],
}

impl Layer12 {
    pub fn reset(&mut self) {
        for s in &mut self.synth {
            s.reset();
        }
    }

    /// Decodes `frame` (its header first), adding its samples (384 or 1152 a channel,
    /// interleaved) to `out` whatever happens; and whether its CRC matched, when it has one and
    /// `check` asks. A frame that cannot be right, or whose CRC does not match, is silence.
    pub fn decode(&mut self, h: &Header, frame: &[u8], check: bool, out: &mut Vec<f32>) -> (Outcome, Option<bool>) {
        let nch = h.channels() as usize;
        let at = out.len();
        out.resize(at + h.samples() as usize * nch, 0.0);
        let body = frame.get(4 + if h.crc { 2 } else { 0 }..).unwrap_or(&[]);
        let mut sub = vec![[[0f32; 32]; 2]; h.samples() as usize / 32];
        let (ok, crc) = if h.layer == 1 { self.layer1(h, frame, body, check, &mut sub) } else { self.layer2(h, frame, body, check, &mut sub) };
        if !ok {
            sub.iter_mut().for_each(|s| *s = [[0.0; 32]; 2]);
        }
        for (t, slot) in sub.iter().enumerate() {
            for ch in 0..nch {
                let from = at + t * 32 * nch + ch;
                self.synth[ch].slot(&slot[ch], &mut out[from..], nch);
            }
        }
        (if ok { Outcome::Ok } else { Outcome::Damaged }, crc)
    }

    /// Layer I (2.4.1.5): 12 slots of 32 subbands.
    fn layer1(&mut self, h: &Header, frame: &[u8], body: &[u8], check: bool, sub: &mut [[[f32; 32]; 2]]) -> (bool, Option<bool>) {
        let nch = h.channels() as usize;
        let bound = if h.mode == 1 { 4 * (h.mode_ext as usize + 1) } else { 32 };
        let mut r = Bits::new(body);
        let mut alloc = [[0u32; 32]; 2];
        for sb in 0..32 {
            if sb < bound {
                for a in alloc.iter_mut().take(nch) {
                    a[sb] = r.bits(4);
                }
            } else {
                let a = r.bits(4);
                for c in alloc.iter_mut().take(nch) {
                    c[sb] = a;
                }
            }
        }
        let crc = (h.crc && check).then(|| crc_matches(frame, r.pos));
        if crc == Some(false) || alloc.iter().flatten().any(|&a| a == 15) {
            return (false, crc);
        }
        let mut sf = [[0f32; 32]; 2];
        for sb in 0..32 {
            for ch in 0..nch {
                if alloc[ch][sb] != 0 {
                    sf[ch][sb] = scale(r.bits(6));
                }
            }
        }
        for slot in sub.iter_mut().take(12) {
            for sb in 0..32 {
                if sb < bound {
                    for ch in 0..nch {
                        let a = alloc[ch][sb];
                        if a != 0 {
                            let nb = a + 1;
                            slot[ch][sb] = value(r.bits(nb), (1 << nb) - 1) * sf[ch][sb];
                        }
                    }
                } else if alloc[0][sb] != 0 {
                    let nb = alloc[0][sb] + 1;
                    let v = value(r.bits(nb), (1 << nb) - 1);
                    for ch in 0..nch {
                        slot[ch][sb] = v * sf[ch][sb];
                    }
                }
            }
        }
        (!r.past(), crc)
    }

    /// Layer II (2.4.1.6): 12 granules of 3 slots, the allocation by table.
    fn layer2(&mut self, h: &Header, frame: &[u8], body: &[u8], check: bool, sub: &mut [[[f32; 32]; 2]]) -> (bool, Option<bool>) {
        let nch = h.channels() as usize;
        let rows = table(h);
        let limit = rows.len();
        let bound = if h.mode == 1 { (4 * (h.mode_ext as usize + 1)).min(limit) } else { limit };
        let nbal = |row: &[u16]| row.len().trailing_zeros();
        let mut r = Bits::new(body);
        let mut steps = [[0u32; 32]; 2];
        for (sb, row) in rows.iter().enumerate() {
            let take = |a: u32| -> Option<u32> { row.get(a as usize).map(|&s| s as u32) };
            if sb < bound {
                for ch in 0..nch {
                    let Some(s) = take(r.bits(nbal(row))) else { return (false, None) };
                    steps[ch][sb] = s;
                }
            } else {
                let Some(s) = take(r.bits(nbal(row))) else { return (false, None) };
                for st in steps.iter_mut().take(nch) {
                    st[sb] = s;
                }
            }
        }
        let mut scfsi = [[0u32; 32]; 2];
        for sb in 0..limit {
            for ch in 0..nch {
                if steps[ch][sb] != 0 {
                    scfsi[ch][sb] = r.bits(2);
                }
            }
        }
        let crc = (h.crc && check).then(|| crc_matches(frame, r.pos));
        if crc == Some(false) {
            return (false, crc);
        }
        let mut sf = [[[0f32; 3]; 32]; 2];
        for sb in 0..limit {
            for ch in 0..nch {
                if steps[ch][sb] == 0 {
                    continue;
                }
                let s = &mut sf[ch][sb];
                *s = match scfsi[ch][sb] {
                    0 => [scale(r.bits(6)), scale(r.bits(6)), scale(r.bits(6))],
                    1 => {
                        let (a, b) = (scale(r.bits(6)), scale(r.bits(6)));
                        [a, a, b]
                    }
                    2 => {
                        let a = scale(r.bits(6));
                        [a, a, a]
                    }
                    _ => {
                        let (a, b) = (scale(r.bits(6)), scale(r.bits(6)));
                        [a, b, b]
                    }
                };
            }
        }
        // three samples of a subband: grouped in one code word (3, 5 and 9 steps) or one by one
        let read3 = |r: &mut Bits, s: u32| -> [f32; 3] {
            match s {
                3 | 5 | 9 => {
                    let bits = match s {
                        3 => 5,
                        5 => 7,
                        _ => 10,
                    };
                    let mut c = r.bits(bits);
                    let mut v = [0f32; 3];
                    for x in v.iter_mut() {
                        *x = value(c % s, s);
                        c /= s;
                    }
                    v
                }
                _ => {
                    let nb = 32 - s.leading_zeros();
                    [value(r.bits(nb), s), value(r.bits(nb), s), value(r.bits(nb), s)]
                }
            }
        };
        for gr in 0..12 {
            let part = gr / 4;
            for sb in 0..limit {
                if sb < bound {
                    for ch in 0..nch {
                        let s = steps[ch][sb];
                        if s != 0 {
                            let v = read3(&mut r, s);
                            for j in 0..3 {
                                sub[gr * 3 + j][ch][sb] = v[j] * sf[ch][sb][part];
                            }
                        }
                    }
                } else if steps[0][sb] != 0 {
                    let v = read3(&mut r, steps[0][sb]);
                    for ch in 0..nch {
                        for j in 0..3 {
                            sub[gr * 3 + j][ch][sb] = v[j] * sf[ch][sb][part];
                        }
                    }
                }
            }
        }
        (!r.past(), crc)
    }
}
