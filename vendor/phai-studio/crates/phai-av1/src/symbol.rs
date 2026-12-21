//! The symbol decoder (spec 8.2): init_symbol, read_symbol with the CDF adaptation, read_bool,
//! read_literal and the arithmetic-coded NS and subexp forms used by loop restoration. It follows
//! the spec's arithmetic exactly: a 15-bit window (SymbolValue), SymbolRange, and SymbolMaxBits
//! counting the bits still in the tile, so a cut tile reads zeros (the spec's padding) and never
//! reads past its data.

pub struct SymbolDecoder<'a> {
    data: &'a [u8],
    /// The next byte of `data` to put in the window.
    next: usize,
    /// The spec's SymbolValue followed by the next `count` bits of the tile, inverted as the
    /// renormalization of 8.2.6 puts them in (bytes past the end read as zeros): SymbolValue is
    /// `win >> count`. Taking bits a byte at a time instead of a renormalization at a time gives
    /// the same SymbolValue at every step.
    win: u64,
    count: u32,
    range: u32,
    /// disable_cdf_update: the CDFs are read but not adapted.
    pub disable_update: bool,
}

impl<'a> SymbolDecoder<'a> {
    /// init_symbol(sz) (8.2.2), sz = data.len().
    pub fn new(data: &'a [u8], disable_update: bool) -> Self {
        let mut d = SymbolDecoder { data, next: 0, win: 0, count: 0, range: 1 << 15, disable_update };
        // SymbolValue = ((1 << 15) - 1) ^ f(15): the first 15 bits inverted, then 41 more
        for _ in 0..7 {
            d.push_byte();
        }
        d.count = 56 - 15;
        d
    }

    /// The bits SymbolValue has taken from the tile (15 at init, then each renormalization's),
    /// past its end included: SymbolMaxBits is 8 * sz - used.
    fn used(&self) -> i64 {
        self.next as i64 * 8 - self.count as i64
    }

    #[inline]
    fn push_byte(&mut self) {
        let b = self.data.get(self.next).copied().unwrap_or(0);
        self.next += 1;
        self.win = (self.win << 8) | (b ^ 0xFF) as u64;
    }

    /// More bits after SymbolValue (at most 48, so SymbolValue, below 1 << 16, stays in 64 bits).
    #[inline]
    fn refill(&mut self) {
        while self.count <= 40 {
            self.push_byte();
            self.count += 8;
        }
    }

    /// read_symbol(cdf) (8.2.6): `cdf` holds N cumulative values (the last 32768) and the count.
    #[inline]
    pub fn read(&mut self, cdf: &mut [u16]) -> usize {
        let n = cdf.len() - 1;
        let value = (self.win >> self.count) as u32;
        let r8 = self.range >> 8;
        let mut cur = self.range;
        let mut prev;
        let mut symbol = 0usize;
        loop {
            prev = cur;
            let f = (1u32 << 15) - cdf[symbol] as u32;
            cur = ((r8 * (f >> 6)) >> 1) + 4 * (n - symbol - 1) as u32;
            if value >= cur {
                break;
            }
            symbol += 1;
        }
        self.win -= (cur as u64) << self.count;
        self.renormalize(prev - cur);
        if !self.disable_update {
            let count = cdf[n];
            let rate = 3 + (count > 15) as u32 + (count > 31) as u32 + (31 - (n as u32).leading_zeros()).min(2);
            let (lo, hi) = cdf[..n - 1].split_at_mut(symbol.min(n - 1));
            for c in lo {
                // tmp = 0
                *c -= *c >> rate;
            }
            for c in hi {
                // tmp = 1 << 15
                *c += (32768 - *c) >> rate;
            }
            cdf[n] += (count < 32) as u16;
        }
        symbol
    }

    /// The renormalization of 8.2.6, with the new SymbolRange.
    #[inline]
    fn renormalize(&mut self, range: u32) {
        let bits = range.leading_zeros() - 16;
        self.range = range << bits;
        self.count -= bits;
        if self.count < 16 {
            self.refill();
        }
    }

    /// read_bool (8.2.3): read_symbol with the CDF {1 << 14, 1 << 15, 0} and no adaptation.
    #[inline]
    pub fn bool(&mut self) -> bool {
        let value = (self.win >> self.count) as u32;
        let cur = ((self.range >> 8) << 7) + 4;
        if value >= cur {
            self.win -= (cur as u64) << self.count;
            self.renormalize(self.range - cur);
            false
        } else {
            self.renormalize(cur);
            true
        }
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
        let end = self.data.len() as i64 * 8;
        let max_bits = end - self.used();
        let pos = self.used().min(end);
        let trailing = pos - (15i64).min(max_bits + 15);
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
        (self.used() - self.data.len() as i64 * 8).max(0)
    }
}
