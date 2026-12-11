//! Opus's range decoder (RFC 6716 4.1), written from the RFC's description: the symbols are read
//! from the front of a frame, the raw bits (4.1.4) from its end, and `tell` counts the bits used
//! (4.1.6) in whole bits and in eighths.

/// A range decoder over one frame's bytes.
pub struct Range<'a> {
    buf: &'a [u8],
    /// Bytes the symbols may use (the frame, less a redundant frame's bytes at its end).
    storage: usize,
    /// The next byte read from the front, and how many were read from the end.
    offs: usize,
    end_offs: usize,
    end_window: u32,
    nend_bits: u32,
    /// Bits counted so far (4.1.6).
    nbits_total: i32,
    rng: u32,
    val: u32,
    /// The last byte read from the front (its low bit is used by the next).
    rem: u32,
    /// ec_decode's step, kept for `update`.
    ext: u32,
    /// A symbol read past the frame's bytes or an impossible one: the frame is damaged.
    pub error: bool,
    /// The tests' record of every symbol read, to write the same frame again with an encoder.
    #[cfg(test)]
    pub log: Option<Vec<Op>>,
}

/// A symbol as read: [fl, fh) of ft by the range coder, raw bits, or bits counted as read.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Op {
    Sym(u32, u32, u32),
    Raw(u32, u32),
    Skip(i32),
    Shrink,
}

#[cfg(test)]
thread_local! {
    /// While Some, every range decoder made on this thread gives its record here when dropped.
    pub static CAPTURE: std::cell::RefCell<Option<Vec<Vec<Op>>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
impl Drop for Range<'_> {
    fn drop(&mut self) {
        if let Some(l) = self.log.take() {
            CAPTURE.with(|c| {
                if let Some(v) = c.borrow_mut().as_mut() {
                    v.push(l);
                }
            });
        }
    }
}

const SYM_BITS: u32 = 8;
const CODE_BITS: i32 = 32;
const CODE_TOP: u32 = 1 << 31;
const CODE_BOT: u32 = CODE_TOP >> SYM_BITS;
const CODE_EXTRA: u32 = 7;

pub fn ilog(v: u32) -> i32 {
    32 - v.leading_zeros() as i32
}

impl<'a> Range<'a> {
    /// Begins decoding `buf` (4.1.1).
    pub fn new(buf: &'a [u8]) -> Range<'a> {
        let mut r = Range { buf, storage: buf.len(), offs: 0, end_offs: 0, end_window: 0, nend_bits: 0, nbits_total: CODE_BITS + 1 - ((CODE_BITS - CODE_EXTRA as i32) / SYM_BITS as i32) * SYM_BITS as i32, rng: 1 << CODE_EXTRA, val: 0, rem: 0, ext: 0, error: false, #[cfg(test)] log: None };
        #[cfg(test)]
        if CAPTURE.with(|c| c.borrow().is_some()) {
            r.log = Some(Vec::new());
        }
        r.rem = r.byte();
        r.val = r.rng - 1 - (r.rem >> (SYM_BITS - CODE_EXTRA));
        r.normalize();
        r
    }

    fn byte(&mut self) -> u32 {
        if self.offs < self.storage {
            self.offs += 1;
            self.buf[self.offs - 1] as u32
        } else {
            0
        }
    }

    fn byte_from_end(&mut self) -> u32 {
        if self.end_offs < self.storage {
            self.end_offs += 1;
            self.buf[self.storage - self.end_offs] as u32
        } else {
            0
        }
    }

    /// The renormalization of 4.1.2.1: a byte in whenever the range is 2^23 or less.
    fn normalize(&mut self) {
        while self.rng <= CODE_BOT {
            self.nbits_total += SYM_BITS as i32;
            self.rng <<= SYM_BITS;
            let sym = self.rem;
            self.rem = self.byte();
            let sym = (sym << SYM_BITS | self.rem) >> (SYM_BITS - CODE_EXTRA);
            self.val = ((self.val << SYM_BITS) + (255 & !sym)) & (CODE_TOP - 1);
        }
    }

    /// Shrinks the bytes the symbols may use by `n` at the end (a redundant frame's, 4.5.1).
    pub fn shrink(&mut self, n: usize) {
        #[cfg(test)]
        self.record(Op::Shrink);
        self.storage = self.storage.saturating_sub(n);
    }

    /// ec_decode (4.1.2): where in [0, ft) the next symbol's frequency falls.
    pub fn decode(&mut self, ft: u32) -> u32 {
        self.ext = self.rng / ft;
        let s = self.val / self.ext;
        ft - (s + 1).min(ft)
    }

    /// ec_decode_bin: `decode` with ft = 2^bits.
    pub fn decode_bin(&mut self, bits: u32) -> u32 {
        self.ext = self.rng >> bits;
        let s = self.val / self.ext;
        (1u32 << bits) - (s + 1).min(1 << bits)
    }

    /// ec_dec_update (4.1.2): the symbol with frequencies [fl, fh) of ft taken.
    pub fn update(&mut self, fl: u32, fh: u32, ft: u32) {
        #[cfg(test)]
        self.record(Op::Sym(fl, fh, ft));
        let s = self.ext * (ft - fh);
        self.val = self.val.wrapping_sub(s);
        self.rng = if fl > 0 { self.ext * (fh - fl) } else { self.rng - s };
        if self.val >= CODE_TOP {
            self.error = true;
            self.val &= CODE_TOP - 1;
        }
        self.normalize();
    }

    /// A bit whose chance of being 1 is 1/2^logp (4.1.3.2).
    pub fn bit_logp(&mut self, logp: u32) -> bool {
        let r = self.rng;
        let d = self.val;
        let s = r >> logp;
        let one = d < s;
        #[cfg(test)]
        self.record(if one { Op::Sym((1 << logp) - 1, 1 << logp, 1 << logp) } else { Op::Sym(0, (1 << logp) - 1, 1 << logp) });
        if !one {
            self.val = d - s;
        }
        self.rng = if one { s } else { r - s };
        self.normalize();
        one
    }

    /// A symbol by an inverse CDF table in 1/2^ftb (4.1.3.3): `icdf[k]` is 2^ftb less the
    /// frequencies of symbols 0..=k; the last is 0.
    pub fn icdf(&mut self, icdf: &[u8], ftb: u32) -> usize {
        let mut s = self.rng;
        let d = self.val;
        let r = s >> ftb;
        let mut k = 0;
        let mut t;
        loop {
            t = s;
            s = r * icdf.get(k).copied().unwrap_or(0) as u32;
            if d >= s {
                break;
            }
            k += 1;
        }
        self.val = d - s;
        self.rng = t - s;
        #[cfg(test)]
        {
            let ft = 1u32 << ftb;
            let fl = if k == 0 { 0 } else { ft - icdf[k - 1] as u32 };
            self.record(Op::Sym(fl, ft - icdf.get(k).copied().unwrap_or(0) as u32, ft));
        }
        self.normalize();
        k
    }

    /// A whole number in [0, ft) (4.1.5): its high bits by the range coder, the rest raw.
    pub fn uint(&mut self, ft: u32) -> u32 {
        if ft <= 1 {
            return 0;
        }
        let ft = ft - 1;
        let mut ftb = ilog(ft) as u32;
        if ftb > 8 {
            ftb -= 8;
            let ft1 = (ft >> ftb) + 1;
            let s = self.decode(ft1);
            self.update(s, s + 1, ft1);
            let t = s << ftb | self.bits(ftb);
            if t <= ft {
                t
            } else {
                self.error = true;
                ft
            }
        } else {
            let ft = ft + 1;
            let s = self.decode(ft);
            self.update(s, s + 1, ft);
            s
        }
    }

    /// `n` raw bits from the end of the frame (4.1.4), least significant first.
    pub fn bits(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let mut window = self.end_window;
        let mut avail = self.nend_bits;
        if avail < n {
            while avail <= 32 - SYM_BITS {
                window |= self.byte_from_end() << avail;
                avail += SYM_BITS;
            }
        }
        let v = if n >= 32 { window } else { window & ((1u32 << n) - 1) };
        window = if n >= 32 { 0 } else { window >> n };
        avail -= n;
        #[cfg(test)]
        self.record(Op::Raw(v, n));
        self.end_window = window;
        self.nend_bits = avail;
        self.nbits_total += n as i32;
        v
    }

    /// Bits used so far, rounded up (4.1.6.1).
    pub fn tell(&self) -> i32 {
        self.nbits_total - ilog(self.rng)
    }

    /// Bits used so far in eighths of a bit (4.1.6.2).
    pub fn tell_frac(&self) -> i32 {
        let nbits = self.nbits_total << 3;
        let mut l = ilog(self.rng);
        let mut r = self.rng >> (l - 16);
        for _ in 0..3 {
            r = (r * r) >> 15;
            let b = (r >> 16) as i32;
            l = l << 1 | b;
            r >>= b;
        }
        nbits - l
    }

    /// Counts `n` more bits as used (a silent CELT frame is taken as all read).
    pub fn add_bits(&mut self, n: i32) {
        #[cfg(test)]
        self.record(Op::Skip(n));
        self.nbits_total += n;
    }

    #[cfg(test)]
    fn record(&mut self, op: Op) {
        if let Some(l) = &mut self.log {
            l.push(op);
        }
    }

    /// The bytes the symbols may use.
    pub fn storage(&self) -> usize {
        self.storage
    }

    /// The final range (for checking against an encoder's).
    pub fn rng(&self) -> u32 {
        self.rng
    }
}

/// An inverse CDF in 1/256 from a PDF in 1/256 (the RFC's tables are PDFs).
pub const fn icdf<const N: usize>(pdf: [u16; N]) -> [u8; N] {
    let mut out = [0u8; N];
    let mut sum = 0u16;
    let mut i = 0;
    while i < N {
        sum += pdf[i];
        out[i] = if sum >= 256 { 0 } else { (256 - sum) as u8 };
        i += 1;
    }
    out
}
