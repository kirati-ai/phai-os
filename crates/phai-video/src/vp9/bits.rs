//! The two ways VP9 reads bits (spec 4.10 and 9.2): plain bits for the uncompressed header, and
//! the boolean (arithmetic) decoder for everything after it.

/// Plain bits, most significant first (spec 4.10: f(n), the uncompressed header).
pub struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        BitReader { data, pos: 0 }
    }
    /// One bit; past the end: `None`.
    pub fn bit(&mut self) -> Option<u32> {
        let byte = *self.data.get(self.pos >> 3)?;
        let b = (byte >> (7 - (self.pos & 7))) & 1;
        self.pos += 1;
        Some(b as u32)
    }
    /// f(n): `n` bits (n <= 32), the first read the most significant.
    pub fn f(&mut self, n: u32) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Some(v)
    }
    /// su(n): n bits of magnitude, then a sign bit (1: negative).
    pub fn su(&mut self, n: u32) -> Option<i32> {
        let v = self.f(n)? as i32;
        Some(if self.bit()? == 1 { -v } else { v })
    }
    /// Bytes read so far, the last partial one counted (trailing_bits pads to a byte).
    pub fn bytes_used(&self) -> usize {
        self.pos.div_ceil(8)
    }
}

/// The boolean decoder (spec 9.2). The spec's BoolValue holds 8 bits and takes one bit at a time;
/// here the same value is kept left-aligned in a 64-bit window with more bits behind it, which
/// gives the same answers (each comparison looks only at the top 8 bits plus what follows them,
/// exactly as the spec's shifting does). Past the end of its data it reads zeros, as the spec
/// says (BoolMaxBits reached: "read_bit returns 0").
pub struct BoolDecoder<'a> {
    data: &'a [u8],
    pos: usize,
    /// The window: its top 8 bits are the spec's BoolValue, the rest the bits still to come.
    value: u64,
    /// How many bits of `value`, from the top, are real data (or the zeros after the end).
    bits: i32,
    range: u32,
    /// Bytes of zeros read after the end of the data (a broken or cut tile shows here).
    pub overrun: usize,
}

impl<'a> BoolDecoder<'a> {
    /// init_bool(sz): reads the first byte(s) and the marker bit, which must be 0.
    pub fn new(data: &'a [u8]) -> Option<Self> {
        if data.is_empty() {
            return None;
        }
        let mut d = BoolDecoder { data, pos: 0, value: 0, bits: 0, range: 255, overrun: 0 };
        d.fill();
        if d.read(128) {
            return None; // the marker bit must be zero (spec 9.2.1)
        }
        Some(d)
    }

    #[inline]
    fn fill(&mut self) {
        while self.bits <= 56 {
            let byte = match self.data.get(self.pos) {
                Some(&b) => b,
                None => {
                    self.overrun += 1;
                    0
                }
            };
            self.pos += 1;
            self.value |= (byte as u64) << (56 - self.bits);
            self.bits += 8;
        }
    }

    /// read_bool(p): a bit that is 0 with probability p/256.
    #[inline]
    pub fn read(&mut self, p: u8) -> bool {
        let split = 1 + (((self.range - 1) * p as u32) >> 8);
        let big = (split as u64) << 56;
        let bit = if self.value >= big {
            self.range -= split;
            self.value -= big;
            true
        } else {
            self.range = split;
            false
        };
        // normalise: shift until range is at least 128 again
        let shift = self.range.leading_zeros() as i32 - 24;
        self.range <<= shift;
        self.value <<= shift;
        self.bits -= shift;
        if self.bits < 16 {
            self.fill();
        }
        bit
    }

    /// L(n) (read_literal): n bits, each at probability 128, the first the most significant.
    pub fn literal(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for _ in 0..n {
            v = (v << 1) | self.read(128) as u32;
        }
        v
    }

    /// A value read by a tree (spec 9.3): `tree` holds pairs; a positive entry is the index of the
    /// next pair, zero or below is a leaf, `-value`. `probs[i >> 1]` is the probability at the
    /// pair starting at `i`.
    #[inline]
    pub fn tree(&mut self, tree: &[i8], probs: &[u8]) -> usize {
        let mut n = 0usize;
        loop {
            let i = tree[n + self.read(probs[n >> 1]) as usize];
            if i <= 0 {
                return (-i) as usize;
            }
            n = i as usize;
        }
    }

    /// Whether the decoder has read more than its data held (a cut or lying tile size). The
    /// spec allows padding to be read as zeros, so a few bytes over is normal near the end.
    pub fn exhausted(&self) -> bool {
        self.overrun > 8
    }

    /// Whether more bits were taken than the data held: the spec's position (the 8 bits of
    /// BoolValue plus every bit shifted in since) is past the end. A whole stream never does this
    /// (its encoder pads); a cut or lying size does.
    pub fn past_end(&self) -> bool {
        (self.pos as i64) * 8 - self.bits as i64 + 8 > self.data.len() as i64 * 8
    }
}
