//! A canonical prefix code for decoding, as Brotli uses them (RFC 7932 3.2, the same codes as
//! DEFLATE's 3.2.2): up to 15 bits, any alphabet, a code of one symbol read with no bits at all.
//! A table of the first `bits` bits answers most codes at once; longer ones are walked bit by bit.

use super::Error;

const FAST: u32 = 8;
/// The largest alphabet (distances with 120 direct codes and 3 postfix bits: 16 + 120 + 48 << 3).
const MAX_ALPHABET: usize = 1024;
/// A second-level entry: `SUB | offset << 4 | its bits`.
const SUB: u32 = 1 << 30;
const VALID: u32 = 1 << 31;

/// Two levels: the first `bits` (at most `FAST`) bits look up `VALID | symbol << 8 | length`, or
/// for a longer code a second table indexed by the bits after them; one or two loads a symbol.
pub(crate) struct Huffman {
    bits: u32,
    fast: Vec<u32>,
}

impl Huffman {
    /// A code with one symbol: it takes no bits.
    pub(crate) fn single(sym: u16) -> Huffman {
        Huffman { bits: 0, fast: vec![VALID | (sym as u32) << 8] }
    }

    /// The code of `lengths` (0: not in the code), which must be complete: every string of bits
    /// begins one code (Brotli refuses any other, 3.5).
    pub(crate) fn build(lengths: &[u8]) -> Result<Huffman, Error> {
        let mut fast = Vec::new();
        let bits = build_into(lengths, &mut fast)?;
        Ok(Huffman { bits, fast })
    }

    /// The code of `l`, as `build`.
    pub(crate) fn build_sparse(l: &Lengths) -> Result<Huffman, Error> {
        let mut fast = Vec::new();
        let bits = build_sparse(l, &mut fast)?;
        Ok(Huffman { bits, fast })
    }

    /// (symbol, code length) from the next bits, the first one lowest; `bits` must hold at least
    /// 15 bits of input (or all that is left).
    #[inline(always)]
    pub(crate) fn decode(&self, bits: u64) -> Result<(u16, u32), Error> {
        let mut e = self.fast[(bits & ((1 << self.bits) - 1)) as usize];
        if e & SUB != 0 {
            let (off, n) = (((e & !SUB) >> 4) as usize, e & 15);
            e = self.fast[off + ((bits >> self.bits) & ((1 << n) - 1)) as usize];
        }
        if e & VALID == 0 {
            return Err(Error::Bad("a code not in its table"));
        }
        Ok(((e >> 8) as u16, e & 0xff))
    }
}

/// A code's lengths as they are read: the symbols that are in it (in order) with their lengths,
/// and how many there are of each length. A code over 704 symbols has a few dozen in it; this
/// keeps the work of making its table to those.
pub(crate) struct Lengths {
    pub(crate) n: usize,
    pub(crate) sym: [u16; MAX_ALPHABET],
    pub(crate) len: [u8; MAX_ALPHABET],
    pub(crate) count: [u16; 16],
}

impl Lengths {
    pub(crate) fn new() -> Lengths {
        Lengths { n: 0, sym: [0; MAX_ALPHABET], len: [0; MAX_ALPHABET], count: [0; 16] }
    }

    /// `sym` has a code of `len` (1 to 15) bits; symbols come in increasing order, each once.
    #[inline(always)]
    pub(crate) fn push(&mut self, sym: usize, len: u8) {
        self.sym[self.n] = sym as u16;
        self.len[self.n] = len;
        self.count[len as usize & 15] += 1;
        self.n += 1;
    }

    /// From lengths of every symbol (0: not in the code).
    pub(crate) fn from_dense(lengths: &[u8]) -> Result<Lengths, Error> {
        if lengths.len() > MAX_ALPHABET {
            return Err(Error::Bad("an alphabet larger than Brotli's"));
        }
        let mut l = Lengths::new();
        for (s, &x) in lengths.iter().enumerate() {
            if x > 15 {
                return Err(Error::Bad("a code longer than 15 bits"));
            }
            if x != 0 {
                l.push(s, x);
            }
        }
        Ok(l)
    }
}

/// The code of `lengths` (0: not in the code), which must be complete: every string of bits begins
/// one code (Brotli refuses any other, 3.5).
fn build_into(lengths: &[u8], out: &mut Vec<u32>) -> Result<u32, Error> {
    build_sparse(&Lengths::from_dense(lengths)?, out)
}

/// The code of `l`, which must be complete; its tables appended to `out` (the first level at the
/// length `out` had, second levels after it, their places counted from `out`'s front). Its first
/// level's bits.
pub(crate) fn build_sparse(l: &Lengths, out: &mut Vec<u32>) -> Result<u32, Error> {
    let mut count = l.count;
    count[0] = 0;
    let mut left: i64 = 1;
    let mut max = 0;
    for (k, &c) in count.iter().enumerate().skip(1) {
        left = (left << 1) - c as i64;
        if left < 0 {
            return Err(Error::Bad("an over-subscribed prefix code"));
        }
        if c > 0 {
            max = k as u32;
        }
    }
    if left != 0 {
        return Err(Error::Bad("an incomplete prefix code"));
    }
    let bits = max.min(FAST);
    let first = 1usize << bits;
    let base = out.len();
    out.resize(base + first, 0);
    let mut start = [0u32; 17];
    let mut code = 0u32;
    for k in 1..16 {
        code = (code + count[k - 1] as u32) << 1;
        start[k] = code;
    }
    let (syms, lens) = (&l.sym[..l.n], &l.len[..l.n]);
    // the first level, and how many bits each second level needs
    let mut next = start;
    let mut sub_bits = [0u8; 1 << FAST];
    let mut long = false;
    for (&s, &n) in syms.iter().zip(lens) {
        let n = n as u32;
        let r = (next[n as usize] as u16).reverse_bits() >> (16 - n);
        next[n as usize] += 1;
        if n <= bits {
            let e = VALID | (s as u32) << 8 | n;
            let mut k = r as usize;
            while k < first {
                out[base + k] = e;
                k += 1 << n;
            }
        } else {
            let p = r as usize & (first - 1);
            sub_bits[p] = sub_bits[p].max((n - bits) as u8);
            long = true;
        }
    }
    if !long {
        return Ok(bits);
    }
    for (p, &b) in sub_bits[..first].iter().enumerate() {
        if b > 0 {
            let off = out.len() as u32;
            out.resize(out.len() + (1 << b), 0);
            out[base + p] = SUB | off << 4 | b as u32;
        }
    }
    // the second levels: the codes counted again in the same order
    let mut next = start;
    for (&s, &n) in syms.iter().zip(lens) {
        let n = n as u32;
        let r = (next[n as usize] as u16).reverse_bits() >> (16 - n);
        next[n as usize] += 1;
        if n <= bits {
            continue;
        }
        let e = out[base + (r as usize & (first - 1))];
        let (off, b) = (((e & !SUB) >> 4) as usize, e & 15);
        let mut k = (r >> bits) as usize;
        while k < 1 << b {
            out[off + k] = VALID | (s as u32) << 8 | n;
            k += 1 << (n - bits);
        }
    }
    Ok(bits)
}

/// The prefix codes of one kind in a meta-block (Brotli's literal codes, up to 256 of them) in one
/// table: one allocation for them all, and neighbours in memory.
pub(crate) struct HuffGroup {
    table: Vec<u32>,
    /// Each code's first level: where it starts, and its bits.
    codes: Vec<(u32, u32)>,
}

impl HuffGroup {
    pub(crate) fn with_capacity(n: usize) -> HuffGroup {
        HuffGroup { table: Vec::with_capacity(n * 512), codes: Vec::with_capacity(n) }
    }

    /// A code with one symbol: it takes no bits.
    pub(crate) fn push_single(&mut self, sym: u16) {
        self.codes.push((self.table.len() as u32, 0));
        self.table.push(VALID | (sym as u32) << 8);
    }

    /// The code of `l`, as [`Huffman::build`].
    pub(crate) fn push(&mut self, l: &Lengths) -> Result<(), Error> {
        let start = self.table.len() as u32;
        let bits = build_sparse(l, &mut self.table)?;
        self.codes.push((start, bits));
        Ok(())
    }

    /// Where code `i` starts and its first level's bits, for [`HuffGroup::decode_at`].
    #[inline(always)]
    pub(crate) fn code(&self, i: usize) -> (u32, u32) {
        self.codes[i]
    }

    /// `decode_known` of the code at `(start, b)` (from [`HuffGroup::code`]).
    #[inline(always)]
    pub(crate) fn decode_at(&self, (start, b): (u32, u32), bits: u64) -> (u16, u32) {
        let mut e = self.table[start as usize + (bits & ((1 << b) - 1)) as usize];
        if e & SUB != 0 {
            let (off, n) = (((e & !SUB) >> 4) as usize, e & 15);
            e = self.table[off + ((bits >> b) & ((1 << n) - 1)) as usize];
        }
        debug_assert!(e & VALID != 0);
        ((e >> 8) as u16, e & 0xff)
    }

    /// `decode` with no check: a code is built only when complete (every string of bits begins a
    /// code), so every entry it can reach holds a symbol.
    #[inline(always)]
    pub(crate) fn decode_known(&self, i: usize, bits: u64) -> (u16, u32) {
        let (start, b) = self.codes[i];
        let mut e = self.table[start as usize + (bits & ((1 << b) - 1)) as usize];
        if e & SUB != 0 {
            let (off, n) = (((e & !SUB) >> 4) as usize, e & 15);
            e = self.table[off + ((bits >> b) & ((1 << n) - 1)) as usize];
        }
        debug_assert!(e & VALID != 0);
        ((e >> 8) as u16, e & 0xff)
    }

    /// (symbol, code length) of code `i` from the next bits, as [`Huffman::decode`].
    #[inline(always)]
    pub(crate) fn decode(&self, i: usize, bits: u64) -> Result<(u16, u32), Error> {
        let (start, b) = self.codes[i];
        let mut e = self.table[start as usize + (bits & ((1 << b) - 1)) as usize];
        if e & SUB != 0 {
            let (off, n) = (((e & !SUB) >> 4) as usize, e & 15);
            e = self.table[off + ((bits >> b) & ((1 << n) - 1)) as usize];
        }
        if e & VALID == 0 {
            return Err(Error::Bad("a code not in its table"));
        }
        Ok(((e >> 8) as u16, e & 0xff))
    }
}
