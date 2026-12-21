//! A writer of HEVC pictures made of PCM blocks alone, for tests (here, in phai-image's HEIC
//! tests and wherever a picture of known samples is wanted): any size, chroma format 4:0:0 to
//! 4:4:4 and bit depth 8 to 16, every sample given, so what a decoder gives back is known
//! exactly. 16 x 16 coding tree blocks, each one coding unit sent as PCM (7.3.8.7) at the full
//! bit depth; the size rounded up to 16 and cut back by the conformance window; deblocking off.
//! The arithmetic coder is the encoder H.264 9.3.4.2 describes (H.265 has the same engine and
//! leaves its encoder unwritten), on the contexts and tables of cabac.rs.

use crate::cabac::{self, RANGE_LPS, TRANS_LPS, TRANS_MPS};

/// What to write.
pub struct PcmPicture<'a> {
    pub width: usize,
    pub height: usize,
    /// 0 (4:0:0), 1 (4:2:0), 2 (4:2:2) or 3 (4:4:4)
    pub chroma_format: u8,
    pub bit_depth: u8,
    pub bit_depth_chroma: u8,
    /// VUI's colour description: primaries, transfer, matrix, full range
    pub colour: Option<(u8, u8, u8, bool)>,
    /// The sample of component `c` at (x, y), in that component's own samples.
    pub sample: &'a dyn Fn(usize, usize, usize) -> u16,
}

#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    cur: u32,
    n: u32,
}

impl Bits {
    fn u(&mut self, bits: u32, v: u64) {
        for i in (0..bits).rev() {
            self.cur = self.cur << 1 | ((v >> i) & 1) as u32;
            self.n += 1;
            if self.n == 8 {
                self.out.push(self.cur as u8);
                (self.cur, self.n) = (0, 0);
            }
        }
    }
    fn ue(&mut self, v: u32) {
        let v = v as u64 + 1;
        let len = 64 - v.leading_zeros();
        self.u(len - 1, 0);
        self.u(len, v);
    }
    fn se(&mut self, v: i32) {
        self.ue(if v > 0 { 2 * v as u32 - 1 } else { (-2 * v) as u32 });
    }
    fn aligned(&self) -> bool {
        self.n == 0
    }
    fn align_zero(&mut self) {
        while !self.aligned() {
            self.u(1, 0);
        }
    }
    fn trailing(mut self) -> Vec<u8> {
        self.u(1, 1);
        self.align_zero();
        self.out
    }
}

/// A NAL unit of `kind`: its header, then the RBSP with emulation prevention (7.4.2).
fn nal(kind: u8, rbsp: &[u8]) -> Vec<u8> {
    let mut v = vec![kind << 1, 1];
    let mut zeros = 0;
    for &b in rbsp {
        if zeros >= 2 && b <= 3 {
            v.push(3);
            zeros = 0;
        }
        v.push(b);
        zeros = if b == 0 { zeros + 1 } else { 0 };
    }
    v
}

fn profile(w: &mut Bits, p: &PcmPicture) {
    let idc = match (p.chroma_format, p.bit_depth.max(p.bit_depth_chroma)) {
        (1, 8) => 1,
        (1, 9..=10) => 2,
        _ => 4,
    };
    w.u(2, 0);
    w.u(1, 0);
    w.u(5, idc);
    w.u(32, 1 << (31 - idc));
    // progressive, not interlaced, not packed, frames only; 43 + 1 bits reserved
    w.u(4, 0b1001);
    w.u(44, 0);
    w.u(8, 186);
}

struct Engine {
    bits: Bits,
    low: u32,
    range: u32,
    first: bool,
    outstanding: u32,
}

impl Engine {
    fn new(bits: Bits) -> Engine {
        Engine { bits, low: 0, range: 510, first: true, outstanding: 0 }
    }
    fn put(&mut self, b: u32) {
        if self.first {
            self.first = false;
        } else {
            self.bits.u(1, b as u64);
        }
        while self.outstanding > 0 {
            self.bits.u(1, 1 - b as u64);
            self.outstanding -= 1;
        }
    }
    fn renorm(&mut self) {
        while self.range < 256 {
            if self.low < 256 {
                self.put(0);
            } else if self.low >= 512 {
                self.low -= 512;
                self.put(1);
            } else {
                self.low -= 256;
                self.outstanding += 1;
            }
            self.range <<= 1;
            self.low <<= 1;
        }
    }
    fn decision(&mut self, st: &mut u8, bin: u32) {
        let (state, mps) = ((*st >> 1) as usize, (*st & 1) as u32);
        let lps = RANGE_LPS[state][((self.range >> 6) & 3) as usize] as u32;
        self.range -= lps;
        if bin != mps {
            self.low += self.range;
            self.range = lps;
            let mps = if state == 0 { 1 - mps } else { mps };
            *st = TRANS_LPS[state] << 1 | mps as u8;
        } else {
            *st = TRANS_MPS[state] << 1 | mps as u8;
        }
        self.renorm();
    }
    /// A terminating bin; 1 ends the arithmetic code: flushed, its last bit a 1 (the RBSP's
    /// stop bit, or before PCM samples the bit HM writes there), then zeros to the byte.
    fn terminate(&mut self, bin: bool) {
        self.range -= 2;
        if bin {
            self.low += self.range;
            self.range = 2;
            self.renorm();
            self.put((self.low >> 9) & 1);
            self.bits.u(2, (((self.low >> 7) & 3) | 1) as u64);
        } else {
            self.renorm();
        }
    }
}

/// The parameter sets (VPS, SPS, PPS) and the one slice (an IDR picture) of `p`, as NAL units
/// without start codes or lengths.
pub fn pcm_picture(p: &PcmPicture) -> (Vec<Vec<u8>>, Vec<u8>) {
    let (sw, sh) = match p.chroma_format {
        1 => (2, 2),
        2 => (2, 1),
        _ => (1, 1),
    };
    let (pw, ph) = (p.width.div_ceil(16) * 16, p.height.div_ceil(16) * 16);
    // VPS (7.3.2.1)
    let mut w = Bits::default();
    w.u(4, 0);
    w.u(2, 3);
    w.u(6, 0);
    w.u(3, 0);
    w.u(1, 1);
    w.u(16, 0xffff);
    profile(&mut w, p);
    w.u(1, 1);
    w.ue(0);
    w.ue(0);
    w.ue(0);
    w.u(6, 0);
    w.ue(0);
    w.u(1, 0);
    w.u(1, 0);
    let vps = nal(32, &w.trailing());
    // SPS (7.3.2.2)
    let mut w = Bits::default();
    w.u(4, 0);
    w.u(3, 0);
    w.u(1, 1);
    profile(&mut w, p);
    w.ue(0);
    w.ue(p.chroma_format as u32);
    if p.chroma_format == 3 {
        w.u(1, 0);
    }
    w.ue(pw as u32);
    w.ue(ph as u32);
    let crop = (pw != p.width) || (ph != p.height);
    w.u(1, crop as u64);
    if crop {
        w.ue(0);
        w.ue(((pw - p.width) / sw) as u32);
        w.ue(0);
        w.ue(((ph - p.height) / sh) as u32);
    }
    w.ue(p.bit_depth as u32 - 8);
    w.ue(p.bit_depth_chroma as u32 - 8);
    w.ue(4);
    w.u(1, 1);
    w.ue(0);
    w.ue(0);
    w.ue(0);
    // coding blocks 8 to 16, transform blocks 4 to 16, no deeper hierarchy
    w.ue(0);
    w.ue(1);
    w.ue(0);
    w.ue(2);
    w.ue(0);
    w.ue(0);
    // no scaling lists, AMP, SAO
    w.u(3, 0);
    // PCM: at the full bit depths, 16 x 16 alone, not filtered
    w.u(1, 1);
    w.u(4, p.bit_depth as u64 - 1);
    w.u(4, p.bit_depth_chroma as u64 - 1);
    w.ue(1);
    w.ue(0);
    w.u(1, 1);
    // no short-term or long-term sets, temporal MVP or strong smoothing
    w.ue(0);
    w.u(3, 0);
    match p.colour {
        Some((pri, tr, mx, full)) => {
            w.u(1, 1);
            w.u(2, 0);
            w.u(1, 1);
            w.u(3, 5);
            w.u(1, full as u64);
            w.u(1, 1);
            w.u(8, pri as u64);
            w.u(8, tr as u64);
            w.u(8, mx as u64);
            // chroma location, neutral chroma, field, frame field, display window, timing,
            // restrictions
            w.u(7, 0);
        }
        None => w.u(1, 0),
    }
    w.u(1, 0);
    let sps = nal(33, &w.trailing());
    // PPS (7.3.2.3)
    let mut w = Bits::default();
    w.ue(0);
    w.ue(0);
    w.u(7, 0);
    w.ue(0);
    w.ue(0);
    w.se(0);
    // constrained intra, transform skip, cu_qp_delta
    w.u(3, 0);
    w.se(0);
    w.se(0);
    w.u(7, 0);
    // deblocking control present: no override, disabled
    w.u(1, 1);
    w.u(1, 0);
    w.u(1, 1);
    w.u(2, 0);
    w.ue(0);
    w.u(2, 0);
    let pps = nal(34, &w.trailing());
    // the slice: an IDR_N_LP picture (7.3.6.1), then its data
    let mut w = Bits::default();
    w.u(1, 1);
    w.u(1, 0);
    w.ue(0);
    w.ue(2);
    w.se(0);
    w.u(1, 1);
    w.align_zero();
    let mut st = cabac::init_contexts(0, 26);
    let mut e = Engine::new(w);
    let (cols, rows) = (pw / 16, ph / 16);
    let at = |c: usize, x: usize, y: usize| -> u64 {
        let (w, h) = if c == 0 { (p.width, p.height) } else { (p.width.div_ceil(sw), p.height.div_ceil(sh)) };
        (p.sample)(c, x.min(w - 1), y.min(h - 1)) as u64
    };
    for k in 0..cols * rows {
        let (x0, y0) = ((k % cols) * 16, (k / cols) * 16);
        // split_cu_flag 0 (its neighbours never deeper: context 0), pcm_flag 1
        e.decision(&mut st[cabac::SPLIT_CU], 0);
        e.terminate(true);
        e.bits.align_zero();
        for y in 0..16 {
            for x in 0..16 {
                e.bits.u(p.bit_depth as u32, at(0, x0 + x, y0 + y));
            }
        }
        if p.chroma_format != 0 {
            for c in 1..3 {
                for y in 0..16 / sh {
                    for x in 0..16 / sw {
                        e.bits.u(p.bit_depth_chroma as u32, at(c, x0 / sw + x, y0 / sh + y));
                    }
                }
            }
        }
        let bits = std::mem::take(&mut e.bits);
        e = Engine::new(bits);
        e.terminate(k + 1 == cols * rows);
    }
    let slice = nal(20, &e.bits.out);
    (vec![vps, sps, pps], slice)
}

/// The `hvcC` record (ISO/IEC 14496-15 8.3.3.1) of `p` with its parameter sets, lengths of 4.
pub fn hvcc(p: &PcmPicture, params: &[Vec<u8>]) -> Vec<u8> {
    let mut w = Bits::default();
    w.u(8, 1);
    profile(&mut w, p);
    w.u(4, 15);
    w.u(12, 0);
    w.u(6, 63);
    w.u(2, 0);
    w.u(6, 63);
    w.u(2, p.chroma_format as u64);
    w.u(5, 31);
    w.u(3, p.bit_depth as u64 - 8);
    w.u(5, 31);
    w.u(3, p.bit_depth_chroma as u64 - 8);
    w.u(16, 0);
    w.u(2, 0);
    w.u(3, 1);
    w.u(1, 1);
    w.u(2, 3);
    let mut v = w.out;
    v.push(params.len() as u8);
    for n in params {
        v.push(0x80 | (n[0] >> 1));
        v.extend(1u16.to_be_bytes());
        v.extend((n.len() as u16).to_be_bytes());
        v.extend_from_slice(n);
    }
    v
}

/// NAL units each after a length of 4 bytes, as an HEIF item's data.
pub fn with_lengths(nals: &[&[u8]]) -> Vec<u8> {
    nals.iter().flat_map(|n| (n.len() as u32).to_be_bytes().into_iter().chain(n.iter().copied())).collect()
}
