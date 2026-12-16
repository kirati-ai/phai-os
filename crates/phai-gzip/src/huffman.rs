//! A canonical prefix code for decoding, as Brotli uses them (RFC 7932 3.2, the same codes as
//! DEFLATE's 3.2.2): up to 15 bits, any alphabet, a code of one symbol read with no bits at all.
//! A table of the first `bits` bits answers most codes at once; longer ones are walked bit by bit.

use super::Error;

const FAST: u32 = 10;
const VALID: u32 = 1 << 31;

pub(crate) struct Huffman {
    bits: u32,
    /// VALID | symbol << 8 | length
    fast: Vec<u32>,
    count: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    /// A code with one symbol: it takes no bits.
    pub(crate) fn single(sym: u16) -> Huffman {
        Huffman { bits: 0, fast: vec![VALID | (sym as u32) << 8], count: [0; 16], symbols: vec![sym] }
    }

    /// The code of `lengths` (0: not in the code), which must be complete: every string of bits
    /// begins one code (Brotli refuses any other, 3.5).
    pub(crate) fn build(lengths: &[u8]) -> Result<Huffman, Error> {
        let mut count = [0u16; 16];
        let mut max = 0;
        for &l in lengths {
            if l > 15 {
                return Err(Error::Bad("a code longer than 15 bits"));
            }
            count[l as usize] += 1;
            max = max.max(l as u32);
        }
        count[0] = 0;
        let mut left: i64 = 1;
        for &c in count.iter().skip(1) {
            left = (left << 1) - c as i64;
            if left < 0 {
                return Err(Error::Bad("an over-subscribed prefix code"));
            }
        }
        if left != 0 {
            return Err(Error::Bad("an incomplete prefix code"));
        }
        let bits = max.min(FAST);
        let mut fast = vec![0u32; 1 << bits];
        let mut offs = [0usize; 17];
        let mut next = [0u32; 17];
        let mut code = 0u32;
        for l in 1..16 {
            offs[l + 1] = offs[l] + count[l] as usize;
            code = (code + count[l - 1] as u32) << 1;
            next[l] = code;
        }
        let mut symbols = vec![0u16; offs[16]];
        for (s, &l) in lengths.iter().enumerate() {
            if l == 0 {
                continue;
            }
            let l = l as usize;
            symbols[offs[l]] = s as u16;
            offs[l] += 1;
            if l as u32 <= bits {
                let rev = ((next[l] as u16).reverse_bits() >> (16 - l)) as usize;
                let mut k = rev;
                while k < 1 << bits {
                    fast[k] = VALID | (s as u32) << 8 | l as u32;
                    k += 1 << l;
                }
            }
            next[l] += 1;
        }
        Ok(Huffman { bits, fast, count, symbols })
    }

    /// (symbol, code length) from the next bits, the first one lowest; `bits` must hold at least
    /// 15 bits of input (or all that is left).
    #[inline]
    pub(crate) fn decode(&self, bits: u64) -> Result<(u16, u32), Error> {
        let e = self.fast[(bits & ((1 << self.bits) - 1)) as usize];
        if e & VALID != 0 {
            return Ok(((e >> 8) as u16, e & 0xff));
        }
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16usize {
            code |= ((bits >> (len - 1)) & 1) as i32;
            let count = self.count[len] as i32;
            if code - count < first {
                return Ok((self.symbols[(index + (code - first)) as usize], len as u32));
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err(Error::Bad("a code not in its table"))
    }
}
