//! The symbol decoder (spec 8.2): init_symbol, read_symbol with the CDF adaptation, read_bool,
//! read_literal and the arithmetic-coded NS and subexp forms used by loop restoration. It follows
//! the spec's arithmetic exactly: a 15-bit window (SymbolValue), SymbolRange, and SymbolMaxBits
//! counting the bits still in the tile, so a cut tile reads zeros (the spec's padding) and never
//! reads past its data.

pub struct SymbolDecoder<'a> {
    data: &'a [u8],
    /// The next bit of `data` to read.
    pos: usize,
    value: u32,
    range: u32,
    max_bits: i64,
    /// disable_cdf_update: the CDFs are read but not adapted.
    pub disable_update: bool,
}

impl<'a> SymbolDecoder<'a> {
    /// init_symbol(sz) (8.2.2), sz = data.len().
    pub fn new(data: &'a [u8], disable_update: bool) -> Self {
        let sz = data.len() as i64;
        let mut d = SymbolDecoder { data, pos: 0, value: 0, range: 1 << 15, max_bits: 8 * sz - 15, disable_update };
        let num_bits = (sz * 8).min(15) as u32;
        let buf = d.bits(num_bits);
        let padded = buf << (15 - num_bits);
        d.value = ((1 << 15) - 1) ^ padded;
        d
    }

    /// f(n) from the tile's bytes, n <= 24; the caller never asks past the end (SymbolMaxBits).
    #[inline]
    fn bits(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let byte = self.pos >> 3;
        let mut w = 0u32;
        for k in 0..4 {
            w = (w << 8) | *self.data.get(byte + k).unwrap_or(&0) as u32;
        }
        let shift = 32 - (self.pos & 7) as u32 - n;
        self.pos += n as usize;
        (w >> shift) & ((1u32 << n) - 1)
    }

    /// read_symbol(cdf) (8.2.6): `cdf` holds N cumulative values (the last 32768) and the count.
    #[inline]
    pub fn read(&mut self, cdf: &mut [u16]) -> usize {
        let n = cdf.len() - 1;
        let mut cur = self.range;
        let mut prev;
        let mut symbol = 0usize;
        loop {
            prev = cur;
            let f = (1u32 << 15) - cdf[symbol] as u32;
            cur = ((self.range >> 8) * (f >> 6)) >> 1;
            cur += 4 * (n - symbol - 1) as u32;
            if self.value >= cur {
                break;
            }
            symbol += 1;
        }
        self.range = prev - cur;
        self.value -= cur;
        self.renormalize();
        if !self.disable_update {
            let count = cdf[n];
            let rate = 3 + (count > 15) as u32 + (count > 31) as u32 + (31 - (n as u32).leading_zeros()).min(2);
            for i in 0..n - 1 {
                if i < symbol {
                    // tmp = 0
                    cdf[i] -= cdf[i] >> rate;
                } else {
                    // tmp = 1 << 15
                    cdf[i] += (((1u32 << 15) - cdf[i] as u32) >> rate) as u16;
                }
            }
            cdf[n] += (count < 32) as u16;
        }
        symbol
    }

    fn renormalize(&mut self) {
        let bits = 15 - (31 - self.range.leading_zeros());
        if bits == 0 {
            return;
        }
        self.range <<= bits;
        let num_bits = (bits as i64).min(self.max_bits.max(0)) as u32;
        let new_data = self.bits(num_bits);
        let padded = new_data << (bits - num_bits);
        self.value = padded ^ (((self.value + 1) << bits) - 1);
        self.max_bits -= bits as i64;
    }

    /// read_bool (8.2.3): an even chance, no adaptation.
    #[inline]
    pub fn bool(&mut self) -> bool {
        let mut cdf = [1u16 << 14, 1 << 15, 0];
        let keep = self.disable_update;
        self.disable_update = true;
        let b = self.read(&mut cdf) == 1;
        self.disable_update = keep;
        b
    }

    /// read_literal(n) (8.2.5).
    pub fn literal(&mut self, n: u32) -> u32 {
        let mut x = 0;
        for _ in 0..n {
            x = 2 * x + self.bool() as u32;
        }
        x
    }

    /// NS(n) (4.10.10).
    pub fn ns(&mut self, n: u32) -> u32 {
        if n <= 1 {
            return 0;
        }
        let w = 32 - n.leading_zeros();
        let m = (1u32 << w) - n;
        let v = self.literal(w - 1);
        if v < m {
            return v;
        }
        let extra = self.literal(1);
        (v << 1) - m + extra
    }

    /// decode_signed_subexp_with_ref_bool (5.11.58).
    pub fn signed_subexp_with_ref(&mut self, low: i32, high: i32, k: u32, r: i32) -> i32 {
        let x = self.unsigned_subexp_with_ref(high - low, k, r - low);
        x + low
    }

    fn unsigned_subexp_with_ref(&mut self, mx: i32, k: u32, r: i32) -> i32 {
        let v = self.subexp(mx, k);
        if (r << 1) <= mx {
            super::header::inverse_recenter(r, v)
        } else {
            mx - 1 - super::header::inverse_recenter(mx - 1 - r, v)
        }
    }

    fn subexp(&mut self, num_syms: i32, k: u32) -> i32 {
        let mut i = 0u32;
        let mut mk = 0i32;
        loop {
            let b2 = if i != 0 { k + i - 1 } else { k };
            let a = 1i32 << b2;
            if num_syms <= mk + 3 * a {
                return self.ns((num_syms - mk) as u32) as i32 + mk;
            }
            if self.literal(1) == 1 {
                i += 1;
                mk += a;
            } else {
                return self.literal(b2) as i32 + mk;
            }
        }
    }

    /// exit_symbol's conformance check (8.2.4): the bit at trailingBitPosition is 1 and every
    /// bit after it in the tile is 0.
    pub fn trailing_bits_ok(&self) -> bool {
        let pos = self.pos as i64;
        let trailing = pos - (15i64).min(self.max_bits + 15);
        let end = self.data.len() as i64 * 8;
        if trailing < 0 || trailing >= end {
            return false;
        }
        let bit = |i: i64| (self.data[(i >> 3) as usize] >> (7 - (i & 7))) & 1;
        if bit(trailing) != 1 {
            return false;
        }
        ((trailing + 1)..end).all(|i| bit(i) == 0)
    }

    /// How far past the tile's data the decoder has read, in bits (padding used; a cut tile
    /// shows here).
    pub fn overrun(&self) -> i64 {
        (-self.max_bits).max(0)
    }
}
