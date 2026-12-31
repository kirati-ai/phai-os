//! CABAC (9.3): the arithmetic decoding engine (9.3.1.2, 9.3.3.2), the context variables and
//! their initialization (9.3.1.1), and each syntax element's binarization (9.3.2) with the
//! derivation of its contexts (9.3.3.1).

use super::bits::BitReader;
use super::mb;
use super::slice;
use super::slicedec::{Ctx, NONE};
use super::tables::{CABAC_INIT, RANGE_LPS, TRANS_LPS, TRANS_MPS};
use super::Error;

fn bad(w: &'static str) -> Error {
    Error::Bad(w)
}

/// The decoding engine (9.3.1.2). codIOffset is kept with bits not yet asked for below it: `value` holds
/// 9 + `cnt` bits, and codIOffset >= codIRange is `value` >= `range` << `cnt`, so that a renormalization only
/// lowers `cnt` and the data is read four bytes at a time.
#[derive(Clone, Copy)]
struct Engine {
    value: u64,
    range: u32,
    cnt: i32,
    /// the byte of the data read next (past its end: zeros)
    pos: usize,
}

/// The decoding engine and the slice's context variables.
pub struct Cabac {
    data: Vec<u8>,
    e: Engine,
    /// pStateIdx << 1 | valMPS of each ctxIdx
    st: [u8; 1024],
}

/// rangeTabLPS by (state byte without valMPS) << 1 | qCodIRangeIdx.
const LPS: [u8; 256] = {
    let mut t = [0; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = RANGE_LPS[i / 4][i % 4];
        i += 1;
    }
    t
};

/// The state byte after a decision: by the state byte before, + 128 when the bin was the less probable one.
const NEXT: [u8; 256] = {
    let mut t = [0; 256];
    let mut i = 0;
    while i < 128 {
        let (state, mps) = (i / 2, (i % 2) as u8);
        t[i] = (TRANS_MPS[state] << 1) | mps;
        t[128 + i] = (TRANS_LPS[state] << 1) | if state == 0 { 1 - mps } else { mps };
        i += 1;
    }
    t
};

/// How far codIRange is shifted to be 256 or more, by codIRange >> 3 (it is at least 6).
const SHIFT: [u8; 64] = {
    let mut t = [6; 64];
    let mut i = 1u32;
    while i < 64 {
        t[i as usize] = (i.leading_zeros() - 26) as u8;
        i += 1;
    }
    t
};

impl Engine {
    /// Starts at byte `pos` (9.3.1.2).
    fn new(data: &[u8], pos: usize) -> Engine {
        let mut e = Engine { value: 0, range: 510, cnt: -9, pos };
        e.fill(data);
        e
    }

    /// Four more bytes.
    #[inline]
    fn fill(&mut self, data: &[u8]) {
        let v = match data.get(self.pos..self.pos + 4) {
            Some(b) => u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
            None => (0..4).fold(0, |v, k| (v << 8) | data.get(self.pos + k).copied().unwrap_or(0) as u32),
        };
        self.value = (self.value << 32) | v as u64;
        self.cnt += 32;
        self.pos += 4;
    }

    /// How many bits of the data the engine has taken.
    fn taken(&self) -> usize {
        (self.pos * 8).saturating_sub(self.cnt.max(0) as usize)
    }

    /// DecodeDecision (9.3.3.2.1) with its state transition and renormalization, without a branch on the bin: it is
    /// near to a coin's toss, and a wrong guess costs more than all of this.
    #[inline(always)]
    fn decision(&mut self, st: &mut u8, data: &[u8]) -> u32 {
        let s = (*st & 127) as usize;
        let lps = LPS[((s & 126) << 1) | ((self.range >> 6) & 3) as usize] as u32;
        let range = self.range.wrapping_sub(lps);
        let scaled = (range as u64) << (self.cnt & 63);
        // all ones when the bin is the less probable one
        let m = ((self.value >= scaled) as u64).wrapping_neg();
        self.value -= scaled & m;
        let range = range ^ ((range ^ lps) & m as u32);
        *st = NEXT[s | (m & 128) as usize];
        let n = SHIFT[((range >> 3) & 63) as usize];
        self.range = range << (n & 7);
        self.cnt -= n as i32;
        if self.cnt < 8 {
            self.fill(data);
        }
        ((s as u64 ^ m) & 1) as u32
    }

    /// DecodeBypass (9.3.3.2.3).
    #[inline(always)]
    fn bypass(&mut self, data: &[u8]) -> u32 {
        self.cnt -= 1;
        let scaled = (self.range as u64) << (self.cnt & 63);
        let one = self.value >= scaled;
        self.value -= scaled & (one as u64).wrapping_neg();
        if self.cnt < 8 {
            self.fill(data);
        }
        one as u32
    }

    /// The bypass-coded suffix of a UEGk binarization (9.3.2.3).
    fn ueg_suffix(&mut self, k: u32, data: &[u8]) -> Result<u32, Error> {
        let mut k = k;
        let mut v = 0u32;
        while self.bypass(data) == 1 {
            v = v.wrapping_add(1 << k);
            k += 1;
            if k > 24 {
                return Err(bad("h264: a CABAC Exp-Golomb suffix too long"));
            }
        }
        while k > 0 {
            k -= 1;
            v += self.bypass(data) << k;
        }
        Ok(v)
    }
}

/// The levels of one residual block that are not 0: their places in coefficient order, and their values.
pub struct Levels {
    pub n: usize,
    pub at: [u8; 64],
    pub v: [i32; 64],
}

impl Default for Levels {
    fn default() -> Self {
        Levels { n: 0, at: [0; 64], v: [0; 64] }
    }
}

/// ctxIdxBlockCatOffset (Table 9-40) of coded_block_flag, of significant_coeff_flag and
/// last_significant_coeff_flag, and of coeff_abs_level_minus1, for ctxBlockCat 0..5.
const CBF_OFF: [usize; 6] = [0, 4, 8, 12, 16, 0];
const SIG_OFF: [usize; 6] = [0, 15, 29, 44, 47, 0];
const ABS_OFF: [usize; 6] = [0, 10, 20, 30, 39, 0];

/// Table 9-43: ctxIdxInc of significant_coeff_flag in frame and in field coded 8x8 blocks, and
/// of last_significant_coeff_flag, by levelListIdx 0..62.
const SIG8_FRAME: [u8; 63] = [
    0, 1, 2, 3, 4, 5, 5, 4, 4, 3, 3, 4, 4, 4, 5, 5, 4, 4, 4, 4, 3, 3, 6, 7, 7, 7, 8, 9, 10, 9, 8, 7, 7, 6, 11, 12, 13, 11, 6, 7, 8, 9, 14, 10, 9, 8, 6, 11, 12, 13, 11, 6, 9, 14, 10, 9, 11, 12, 13, 11, 14, 10, 12,
];
const SIG8_FIELD: [u8; 63] = [
    0, 1, 1, 2, 2, 3, 3, 4, 5, 6, 7, 7, 7, 8, 4, 5, 6, 9, 10, 10, 8, 11, 12, 11, 9, 9, 10, 10, 8, 11, 12, 11, 9, 9, 10, 10, 8, 11, 12, 11, 9, 9, 10, 10, 8, 13, 13, 9, 9, 10, 10, 8, 13, 13, 9, 9, 10, 10, 14, 14, 14, 14, 14,
];
const LAST8: [u8; 63] = [
    0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 8, 8, 8,
];

impl Cabac {
    /// Starts CABAC at the reader's position (byte aligned): the context variables from
    /// SliceQPY (9.3.1.1) and the engine (9.3.1.2).
    pub fn new(r: &mut BitReader, slice_type: u32, idc: u32, qp: i32) -> Result<Cabac, Error> {
        let data = r.data().get(r.byte_pos()..).unwrap_or(&[]).to_vec();
        let col = if slice_type == slice::I || slice_type == slice::SI { 0 } else { idc as usize + 1 };
        if col > 3 {
            return Err(bad("h264: cabac_init_idc above 2"));
        }
        let qp = qp.clamp(0, 51);
        let mut st = [0u8; 1024];
        for (i, s) in st.iter_mut().enumerate() {
            let (m, n) = CABAC_INIT[i][col];
            let pre = (((m as i32 * qp) >> 4) + n as i32).clamp(1, 126);
            *s = if pre <= 63 { ((63 - pre) << 1) as u8 } else { (((pre - 64) << 1) | 1) as u8 };
        }
        let e = Engine::new(&data, 0);
        Ok(Cabac { data, e, st })
    }

    /// Whether the engine read well past the slice's data (a cut or lying stream).
    pub fn overrun(&self) -> bool {
        self.e.taken() > self.data.len() * 8 + 16
    }

    /// DecodeDecision (9.3.3.2.1) with context `ctx`.
    #[inline]
    pub fn decision(&mut self, ctx: usize) -> u32 {
        self.e.decision(&mut self.st[ctx & 1023], &self.data)
    }

    /// DecodeBypass (9.3.3.2.3).
    #[inline]
    pub fn bypass(&mut self) -> u32 {
        self.e.bypass(&self.data)
    }

    /// DecodeTerminate (9.3.3.2.4).
    pub fn terminate(&mut self) -> u32 {
        let e = &mut self.e;
        e.range -= 2;
        if e.value >= (e.range as u64) << (e.cnt & 63) {
            return 1;
        }
        if e.range < 256 {
            e.range <<= 1;
            e.cnt -= 1;
            if e.cnt < 8 {
                e.fill(&self.data);
            }
        }
        0
    }

    /// The I_PCM samples after mb_type, then the engine started again (9.3.1.2).
    pub fn pcm(&mut self, _r: &mut BitReader, s: &mut [u32], dy: u32, dc: u32) -> Result<(), Error> {
        let mut r = BitReader::new(&self.data);
        r.skip(self.e.taken().next_multiple_of(8));
        for (i, v) in s.iter_mut().enumerate() {
            *v = r.u(if i < 256 { dy } else { dc });
        }
        if r.overrun() {
            return Err(bad("h264: I_PCM samples cut short"));
        }
        self.e = Engine::new(&self.data, r.pos() / 8);
        Ok(())
    }
}

impl<'a, 'b> Ctx<'a, 'b> {
    #[inline]
    fn dec(&mut self, ctx: usize) -> u32 {
        match self.cabac.as_mut() {
            Some(c) => c.decision(ctx),
            None => 0,
        }
    }

    #[inline]
    fn byp(&mut self) -> u32 {
        match self.cabac.as_mut() {
            Some(c) => c.bypass(),
            None => 0,
        }
    }

    fn term(&mut self) -> u32 {
        match self.cabac.as_mut() {
            Some(c) => c.terminate(),
            None => 1,
        }
    }

    fn cabac_check(&self) -> Result<(), Error> {
        match &self.cabac {
            Some(c) if c.overrun() => Err(bad("h264: slice data cut short")),
            _ => Ok(()),
        }
    }

    /// The macroblocks A (left) and B (above) of the current one (6.4.11.1), when available.
    fn mb_ab(&self) -> [Option<usize>; 2] {
        if !self.mbaff {
            return [self.near[0], self.near[1]].map(|a| (a != NONE).then_some(a));
        }
        [self.locate(-1, 0, 16, 16).map(|l| l.0), self.locate(0, -1, 16, 16).map(|l| l.0)]
    }

    /// mb_skip_flag (9.3.3.1.1.1).
    pub fn cabac_skip_flag(&mut self) -> Result<bool, Error> {
        let mut inc = 0;
        for a in self.mb_ab().into_iter().flatten() {
            if !self.info(a).skip {
                inc += 1;
            }
        }
        let base = if self.slice_type == slice::B { 24 } else { 11 };
        let v = self.dec(base + inc);
        self.cabac_check()?;
        Ok(v == 1)
    }

    /// mb_field_decoding_flag (9.3.3.1.1.2): the left and above pairs (6.4.10).
    pub fn cabac_field_flag(&mut self) -> Result<bool, Error> {
        let pair = self.addr / 2;
        let mut inc = 0;
        if !pair.is_multiple_of(self.wmbs) && self.avail(2 * (pair - 1)) && self.mbs[2 * (pair - 1)].field {
            inc += 1;
        }
        if pair >= self.wmbs && self.avail(2 * (pair - self.wmbs)) && self.mbs[2 * (pair - self.wmbs)].field {
            inc += 1;
        }
        Ok(self.dec(70 + inc) == 1)
    }

    pub fn cabac_end_of_slice(&mut self) -> Result<bool, Error> {
        let v = self.term();
        self.cabac_check()?;
        Ok(v == 1)
    }

    /// The I macroblock types after their first bin (Table 9-36): `off` the ctxIdxOffset and
    /// whether the bins take the I slice's contexts (3) or the suffix ones (17, 32).
    fn cabac_i_type(&mut self, off: usize, prefix_ctx: bool) -> u32 {
        // bin 1: I_PCM or not
        if self.term() == 1 {
            return 25;
        }
        let (c2, c3) = if prefix_ctx { (off + 3, off + 4) } else { (off + 1, off + 2) };
        let luma = self.dec(c2);
        let chroma_nz = self.dec(c3);
        let mut chroma = 0;
        let (cm0, cm1);
        if chroma_nz != 0 {
            let cc = if prefix_ctx { off + 5 } else { off + 2 };
            chroma = 1 + self.dec(cc);
            cm0 = if prefix_ctx { off + 6 } else { off + 3 };
            cm1 = if prefix_ctx { off + 7 } else { off + 3 };
        } else {
            cm0 = if prefix_ctx { off + 6 } else { off + 3 };
            cm1 = if prefix_ctx { off + 7 } else { off + 3 };
        }
        let m = (self.dec(cm0) << 1) | self.dec(cm1);
        1 + m + 4 * chroma + 12 * luma
    }

    /// mb_type (9.3.2.5, 9.3.3.1.1.3, Table 9-39, 9-41).
    pub fn cabac_mb_type(&mut self) -> Result<u32, Error> {
        let v = match self.slice_type {
            slice::I => {
                let mut inc = 0;
                for a in self.mb_ab().into_iter().flatten() {
                    if self.info(a).kind != mb::I4 {
                        inc += 1;
                    }
                }
                if self.dec(3 + inc) == 0 {
                    0
                } else {
                    self.cabac_i_type(3, true)
                }
            }
            slice::P => {
                if self.dec(14) == 1 {
                    5 + if self.dec(17) == 0 { 0 } else { self.cabac_i_type(17, false) }
                } else if self.dec(15) == 0 {
                    if self.dec(16) == 0 {
                        0
                    } else {
                        3
                    }
                } else if self.dec(17) == 1 {
                    1
                } else {
                    2
                }
            }
            _ => {
                let mut inc = 0;
                for a in self.mb_ab().into_iter().flatten() {
                    let k = self.info(a).kind;
                    if k != mb::BSKIP && k != mb::BDIRECT {
                        inc += 1;
                    }
                }
                if self.dec(27 + inc) == 0 {
                    0
                } else if self.dec(27 + 3) == 0 {
                    1 + self.dec(27 + 5)
                } else {
                    let b2 = self.dec(27 + 4);
                    let b3 = self.dec(27 + 5);
                    let b4 = self.dec(27 + 5);
                    let b5 = self.dec(27 + 5);
                    if b2 == 0 {
                        3 + ((b3 << 2) | (b4 << 1) | b5)
                    } else if b3 == 0 {
                        let b6 = self.dec(27 + 5);
                        12 + ((b4 << 2) | (b5 << 1) | b6)
                    } else {
                        match (b4, b5) {
                            (1, 1) => 22,
                            (1, 0) => 11,
                            (0, 1) => 23 + if self.dec(32) == 0 { 0 } else { self.cabac_i_type(32, false) },
                            _ => 20 + self.dec(27 + 5),
                        }
                    }
                }
            }
        };
        self.cabac_check()?;
        Ok(v)
    }

    /// sub_mb_type (Table 9-38).
    pub fn cabac_sub_mb_type(&mut self) -> Result<u32, Error> {
        let v = if self.slice_type != slice::B {
            if self.dec(21) == 1 {
                0
            } else if self.dec(22) == 0 {
                1
            } else if self.dec(23) == 1 {
                2
            } else {
                3
            }
        } else if self.dec(36) == 0 {
            0
        } else if self.dec(37) == 0 {
            1 + self.dec(39)
        } else if self.dec(38) == 0 {
            let b3 = self.dec(39);
            let b4 = self.dec(39);
            3 + ((b3 << 1) | b4)
        } else if self.dec(39) == 0 {
            let b4 = self.dec(39);
            let b5 = self.dec(39);
            7 + ((b4 << 1) | b5)
        } else {
            11 + self.dec(39)
        };
        Ok(v)
    }

    /// The neighbouring partitions A and B of the 4x4 block `blk` (raster) for ref_idx and mvd
    /// contexts: (macroblock, 4x4 block, 8x8 block).
    fn part_ab(&self, blk: usize) -> [Option<(usize, usize, usize)>; 2] {
        let (x, y) = ((blk % 4) as i32 * 4, (blk / 4) as i32 * 4);
        let f = |l: Option<(usize, i32, i32)>| l.map(|(a, xw, yw)| (a, (yw / 4 * 4 + xw / 4) as usize, (yw / 8 * 2 + xw / 8) as usize));
        [f(self.locate(x - 1, y, 16, 16)), f(self.locate(x, y - 1, 16, 16))]
    }

    /// ref_idx_lX (9.3.3.1.1.6): unary with ctxIdxOffset 54.
    pub fn cabac_ref_idx(&mut self, l: usize, blk: usize) -> Result<u32, Error> {
        let mut inc = 0;
        for (k, n) in self.part_ab(blk).into_iter().enumerate() {
            let Some((a, _, b8)) = n else { continue };
            let m = self.info(a);
            if m.skip || m.intra || m.kind == mb::BDIRECT || m.direct & (1 << b8) != 0 {
                continue;
            }
            let thr = if self.mbaff && !self.field && m.field { 1 } else { 0 };
            if m.ref_idx[l][b8] > thr {
                inc += 1 + k;
            }
        }
        let max = self.num_refs(l).max(1);
        let mut v = 0;
        if self.dec(54 + inc) == 1 {
            v = 1;
            if self.dec(54 + 4) == 1 {
                v = 2;
                while self.dec(54 + 5) == 1 {
                    v += 1;
                    if v >= max {
                        return Err(bad("h264: ref_idx beyond the list"));
                    }
                }
            }
        }
        self.cabac_check()?;
        Ok(v)
    }

    /// mvd_lX (9.3.3.1.1.7): UEG3 with signedValFlag 1 and uCoff 9.
    pub fn cabac_mvd(&mut self, l: usize, blk: usize, comp: usize) -> Result<i32, Error> {
        let mut sum = 0u32;
        for (a, b4, _) in self.part_ab(blk).into_iter().flatten() {
            let m = self.info(a);
            let mut v = m.mvd[l][b4][comp] as u32;
            if comp == 1 && self.mbaff {
                if !self.field && m.field {
                    v *= 2;
                } else if self.field && !m.field {
                    v /= 2;
                }
            }
            sum += v;
        }
        let inc = if sum > 32 {
            2
        } else if sum > 2 {
            1
        } else {
            0
        };
        let base = if comp == 0 { 40 } else { 47 };
        if self.dec(base + inc) == 0 {
            return Ok(0);
        }
        let mut v = 1u32;
        let mut ctx = base + 3;
        while v < 9 && self.dec(ctx) == 1 {
            v += 1;
            if ctx < base + 6 {
                ctx += 1;
            }
        }
        if v >= 9 {
            let c = self.cabac.as_mut().ok_or(bad("h264: no CABAC"))?;
            v += c.e.ueg_suffix(3, &c.data)?;
        }
        let neg = self.byp() == 1;
        self.cabac_check()?;
        let v = v.min(1 << 20) as i32;
        Ok(if neg { -v } else { v })
    }

    /// coded_block_pattern (9.3.2.6, 9.3.3.1.1.4).
    pub fn cabac_cbp(&mut self) -> Result<u8, Error> {
        let mut luma = 0u8;
        for k in 0..4 {
            let (x, y) = ((k % 2) * 8, (k / 2) * 8);
            let mut inc = 0;
            for (j, (dx, dy)) in [(-1, 0), (0, -1)].into_iter().enumerate() {
                let Some((a, xw, yw)) = self.locate(x + dx, y + dy, 16, 16) else { continue };
                let b8 = (yw / 8 * 2 + xw / 8) as usize;
                let set = if a == self.addr { luma >> b8 & 1 != 0 } else { self.mbs[a].cbp >> b8 & 1 != 0 };
                if !set {
                    inc += 1 + j;
                }
            }
            luma |= (self.dec(73 + inc) as u8) << k;
        }
        let mut chroma = 0u8;
        if self.cat == 1 || self.cat == 2 {
            let ab = self.mb_ab();
            let cond = |s: &Self, bin: u32| -> usize {
                let mut inc = 0;
                for (j, n) in ab.iter().enumerate() {
                    let Some(a) = *n else { continue };
                    let m = s.info(a);
                    let c = m.cbp >> 4;
                    let one = if m.kind == mb::IPCM {
                        true
                    } else if m.skip {
                        false
                    } else if bin == 0 {
                        c != 0
                    } else {
                        c == 2
                    };
                    if one {
                        inc += 1 + j;
                    }
                }
                inc
            };
            let i0 = cond(self, 0);
            if self.dec(77 + i0) == 1 {
                let i1 = cond(self, 1);
                chroma = 1 + self.dec(77 + 4 + i1) as u8;
            }
        }
        self.cabac_check()?;
        Ok(luma | (chroma << 4))
    }

    /// transform_size_8x8_flag (9.3.3.1.1.10).
    pub fn cabac_t8x8(&mut self) -> Result<bool, Error> {
        let mut inc = 0;
        for a in self.mb_ab().into_iter().flatten() {
            if self.info(a).t8x8 {
                inc += 1;
            }
        }
        Ok(self.dec(399 + inc) == 1)
    }

    /// mb_qp_delta (9.3.2.7, 9.3.3.1.1.5).
    pub fn cabac_qp_delta(&mut self) -> Result<i32, Error> {
        let inc = self.last_dqp as usize;
        if self.dec(60 + inc) == 0 {
            return Ok(0);
        }
        let mut k = 1u32;
        let mut ctx = 62;
        while self.dec(ctx) == 1 {
            k += 1;
            ctx = 63;
            if k > 200 {
                return Err(bad("h264: mb_qp_delta out of range"));
            }
        }
        self.cabac_check()?;
        let m = k.div_ceil(2) as i32;
        Ok(if k % 2 == 1 { m } else { -m })
    }

    /// prev_intra_pred_mode_flag and rem_intra_pred_mode: -1 for "the predicted mode".
    pub fn cabac_ipred(&mut self) -> Result<i8, Error> {
        if self.dec(68) == 1 {
            return Ok(-1);
        }
        let b0 = self.dec(69);
        let b1 = self.dec(69);
        let b2 = self.dec(69);
        Ok((b0 | (b1 << 1) | (b2 << 2)) as i8)
    }

    /// intra_chroma_pred_mode (9.3.3.1.1.8): TU with cMax 3.
    pub fn cabac_chroma_pred(&mut self) -> Result<u32, Error> {
        let mut inc = 0;
        for a in self.mb_ab().into_iter().flatten() {
            let m = self.info(a);
            if m.intra && m.kind != mb::IPCM && m.chroma_pred != 0 {
                inc += 1;
            }
        }
        if self.dec(64 + inc) == 0 {
            return Ok(0);
        }
        if self.dec(64 + 3) == 0 {
            return Ok(1);
        }
        Ok(2 + self.dec(64 + 3))
    }

    /// coded_block_flag's ctxIdxInc (9.3.3.1.1.9) for a block of category `cat` (`blk` its
    /// raster 4x4 block, chroma component, or 16 + 8 * iCbCr + chroma block).
    fn cbf_inc(&self, cat: u8, blk: usize) -> usize {
        let intra = self.cur.intra;
        if !self.mbaff {
            // the flags of the macroblocks to the left and above; of one not there, 1 for an intra macroblock
            let of = |a: usize| if a == NONE { (intra as u64).wrapping_neg() } else { self.mbs[a].cbf };
            let (left, top, cur) = (of(self.near[0]), of(self.near[1]), self.cur.cbf);
            let (a, b) = match cat {
                0 => (left >> 32, top >> 32),
                3 => (left >> (33 + blk), top >> (33 + blk)),
                1 | 2 => (
                    if blk & 3 != 0 { cur >> (blk - 1) } else { left >> (blk + 3) },
                    if blk > 3 { cur >> (blk - 4) } else { top >> (blk + 12) },
                ),
                _ => {
                    let (base, b) = (16 + blk / 8 * 8, blk % 8);
                    // the last row of a chroma block's 4x4 blocks: 2 rows in 4:2:0, 4 in 4:2:2
                    let last = self.chh / 2 - 2;
                    (
                        if b & 1 != 0 { cur >> (base + b - 1) } else { left >> (base + b + 1) },
                        if b > 1 { cur >> (base + b - 2) } else { top >> (base + last + b) },
                    )
                }
            };
            return ((a & 1) + 2 * (b & 1)) as usize;
        }
        let cond = |n: Option<(usize, i32, i32)>, bit: &dyn Fn(i32, i32) -> u32| -> u32 {
            match n {
                None => intra as u32,
                Some((a, xw, yw)) => {
                    let m = self.info(a);
                    ((m.cbf >> bit(xw, yw)) & 1) as u32
                }
            }
        };
        let (a, b) = match cat {
            0 | 3 => {
                let bitn = if cat == 0 { 32 } else { 33 + blk as u32 };
                let f = move |_: i32, _: i32| bitn;
                (cond(self.locate(-1, 0, 16, 16), &f), cond(self.locate(0, -1, 16, 16), &f))
            }
            1 | 2 => {
                let (x, y) = ((blk % 4) as i32 * 4, (blk / 4) as i32 * 4);
                let f = |xw: i32, yw: i32| (yw / 4 * 4 + xw / 4) as u32;
                (cond(self.locate(x - 1, y, 16, 16), &f), cond(self.locate(x, y - 1, 16, 16), &f))
            }
            _ => {
                let c = blk / 8;
                let b = blk % 8;
                let (x, y) = ((b % 2) as i32 * 4, (b / 2) as i32 * 4);
                let (mw, mh) = (self.cw as i32, self.chh as i32);
                let f = move |xw: i32, yw: i32| (16 + c * 8) as u32 + (yw / 4 * 2 + xw / 4) as u32;
                (cond(self.locate(x - 1, y, mw, mh), &f), cond(self.locate(x, y - 1, mw, mh), &f))
            }
        };
        (a + 2 * b) as usize
    }

    /// residual_block_cabac (7.3.5.3.3): the levels of one block of `end` + 1 coefficients into `lv`.
    pub fn cabac_residual(&mut self, end: usize, cat: u8, blk: usize) -> Result<(), Error> {
        self.lv.n = 0;
        let cat = cat as usize;
        if cat != 5 {
            let inc = self.cbf_inc(cat as u8, blk);
            if self.dec(85 + CBF_OFF[cat] + inc) == 0 {
                return Ok(());
            }
        }
        let field = self.field;
        let (sig_base, last_base, abs_base) = if cat == 5 {
            (if field { 436 } else { 402 }, if field { 451 } else { 417 }, 426)
        } else {
            (if field { 277 } else { 105 } + SIG_OFF[cat], if field { 338 } else { 166 } + SIG_OFF[cat], 227 + ABS_OFF[cat])
        };
        let limit = self.level_limit;
        let c = self.cabac.as_mut().ok_or(bad("h264: no CABAC"))?;
        let lv = &mut self.lv;
        // the engine in this function's own variables while it works
        let mut e = c.e;
        let (st, data) = (&mut c.st, &c.data[..]);
        let mut n = match cat {
            5 => {
                let sig = if field { &SIG8_FIELD } else { &SIG8_FRAME };
                map(&mut e, st, data, &mut lv.at, 63, |i| (sig_base + sig[i] as usize, last_base + LAST8[i] as usize))
            }
            3 => {
                let num_c8x8 = if self.cat == 2 { 2 } else { 1 };
                map(&mut e, st, data, &mut lv.at, end, |i| (sig_base + (i / num_c8x8).min(2), last_base + (i / num_c8x8).min(2)))
            }
            _ => map(&mut e, st, data, &mut lv.at, end, |i| (sig_base + i, last_base + i)),
        };
        let mut eq1 = 0;
        let mut gt1 = 0;
        let gt1_max = if cat == 3 { 3 } else { 4 };
        lv.n = n;
        while n > 0 {
            n -= 1;
            let inc0 = if gt1 != 0 { 0 } else { (1 + eq1).min(4) };
            let mut v = 0u32;
            if e.decision(&mut st[(abs_base + inc0) & 1023], data) == 1 {
                let ctx = &mut st[(abs_base + 5 + gt1.min(gt1_max)) & 1023];
                v = 1;
                while v < 14 && e.decision(ctx, data) == 1 {
                    v += 1;
                }
                if v >= 14 {
                    v += e.ueg_suffix(0, data)?;
                }
                gt1 += 1;
            } else {
                eq1 += 1;
            }
            let level = (v as i64 + 1).min(1 << 30) as i32;
            let level = level.min(limit);
            let sign = -(e.bypass(data) as i32);
            lv.v[n & 63] = (level ^ sign) - sign;
        }
        c.e = e;
        self.cabac_check()
    }
}

/// The significance map (7.3.5.3.3): the places of the levels that are not 0 into `at`; how many. `ctx` gives the
/// contexts of significant_coeff_flag and last_significant_coeff_flag at a place.
#[inline(always)]
fn map(e: &mut Engine, st: &mut [u8; 1024], data: &[u8], at: &mut [u8; 64], end: usize, ctx: impl Fn(usize) -> (usize, usize)) -> usize {
    let mut n = 0;
    for i in 0..end {
        let (sig, last) = ctx(i);
        if e.decision(&mut st[sig & 1023], data) == 1 {
            at[n & 63] = i as u8;
            n += 1;
            if e.decision(&mut st[last & 1023], data) == 1 {
                return n;
            }
        }
    }
    // the last one is there when no other was said to be the last
    at[n & 63] = end as u8;
    n + 1
}
