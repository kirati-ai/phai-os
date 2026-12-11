//! A small VP9 writer for the tests: the boolean encoder (the inverse of spec 9.2's decoder, written
//! from its arithmetic) and a plain bit writer for the uncompressed header.

/// The boolean encoder: keeps the low end of the interval with the bits not yet sent above the
/// decoder's 8-bit window, and carries into the bytes already written when the low end grows.
pub struct BoolEncoder {
    pub out: Vec<u8>,
    low: u64,
    range: u32,
    /// Bits of `low` above its 8-bit window that are not written yet.
    extra: u32,
}

impl BoolEncoder {
    /// A new coder, with the marker bit (a 0 at probability 128) already written, as init_bool
    /// expects.
    pub fn new() -> Self {
        let mut e = BoolEncoder { out: Vec::new(), low: 0, range: 255, extra: 0 };
        e.put(false, 128);
        e
    }

    pub fn put(&mut self, bit: bool, p: u8) {
        let split = 1 + (((self.range - 1) * p as u32) >> 8);
        if bit {
            self.low += split as u64;
            self.range -= split;
        } else {
            self.range = split;
        }
        while self.range < 128 {
            self.range <<= 1;
            self.low <<= 1;
            self.extra += 1;
        }
        while self.extra >= 8 {
            // the top byte is settled but for a carry: 8 + extra bits are in use
            let total = 8 + self.extra;
            if self.low >> total != 0 {
                self.carry();
                self.low &= (1u64 << total) - 1;
            }
            self.out.push((self.low >> (total - 8)) as u8);
            self.low &= (1u64 << (total - 8)) - 1;
            self.extra -= 8;
        }
    }

    fn carry(&mut self) {
        for b in self.out.iter_mut().rev() {
            if *b == 0xff {
                *b = 0;
            } else {
                *b += 1;
                return;
            }
        }
    }

    pub fn literal(&mut self, v: u32, n: u32) {
        for i in (0..n).rev() {
            self.put((v >> i) & 1 == 1, 128);
        }
    }

    /// Writes `value` through a tree laid out as the decoder's `tree()` reads it.
    pub fn tree(&mut self, tree: &[i8], probs: &[u8], value: usize) {
        // find the path to the leaf -value
        fn path(tree: &[i8], n: usize, value: usize, out: &mut Vec<(usize, bool)>) -> bool {
            for side in 0..2 {
                let i = tree[n + side];
                out.push((n, side == 1));
                if i <= 0 {
                    if (-i) as usize == value {
                        return true;
                    }
                } else if path(tree, i as usize, value, out) {
                    return true;
                }
                out.pop();
            }
            false
        }
        let mut steps = Vec::new();
        assert!(path(tree, 0, value, &mut steps), "value {value} is not in the tree");
        for (n, bit) in steps {
            self.put(bit, probs[n >> 1]);
        }
    }

    /// Ends the data: padding bits as an encoder writes them, so the decoder never reads past the
    /// end, then the bits still held.
    pub fn finish(mut self) -> Vec<u8> {
        for _ in 0..32 {
            self.put(false, 128);
        }
        let total = 8 + self.extra;
        if self.low >> total != 0 {
            self.carry();
            self.low &= (1u64 << total) - 1;
        }
        let mut bits = total;
        while bits > 0 {
            let take = bits.min(8);
            let byte = ((self.low >> (bits - take)) << (8 - take)) as u8;
            self.out.push(byte);
            bits -= take;
        }
        self.out
    }
}

/// Bits written most significant first (the uncompressed header's f(n)).
#[derive(Default)]
pub struct BitWriter {
    pub out: Vec<u8>,
    n: u32,
}

impl BitWriter {
    pub fn f(&mut self, v: u32, n: u32) {
        for i in (0..n).rev() {
            if self.n.is_multiple_of(8) {
                self.out.push(0);
            }
            if (v >> i) & 1 == 1 {
                let last = self.out.len() - 1;
                self.out[last] |= 0x80 >> (self.n % 8);
            }
            self.n += 1;
        }
    }
}
