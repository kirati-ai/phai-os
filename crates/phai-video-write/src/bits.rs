//! Plain bits (`f(n)`) and VP9's boolean encoder (spec 9.2), the other side of `phai_video::vp9::bits`.

/// Bits, the highest first, for the uncompressed header.
#[derive(Default)]
pub struct BitWriter {
    bytes: Vec<u8>,
    bits: u32,
}

impl BitWriter {
    pub fn f(&mut self, n: u32, v: u32) {
        for i in (0..n).rev() {
            if self.bits % 8 == 0 {
                self.bytes.push(0);
            }
            if let Some(b) = self.bytes.last_mut() {
                *b |= ((v >> i & 1) as u8) << (7 - self.bits % 8);
            }
            self.bits += 1;
        }
    }

    pub fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

/// The boolean encoder: what it is given is read back by `BoolDecoder` in the same order.
pub struct BoolEncoder {
    out: Vec<u8>,
    range: u32,
    low: u64,
    /// Bits ready past the next whole byte; under zero: that many are still missing.
    have: i32,
}

impl Default for BoolEncoder {
    fn default() -> Self {
        Self::new()
    }
}

impl BoolEncoder {
    pub fn new() -> Self {
        let mut e = Self { out: Vec::new(), range: 255, low: 0, have: -24 };
        // the marker bit every stream starts with
        e.write(false, 128);
        e
    }

    /// `bit`, whose chance of being 0 is `prob` in 256.
    #[inline(always)]
    pub fn write(&mut self, bit: bool, prob: u8) {
        let split = 1 + (((self.range - 1) * prob as u32) >> 8);
        if bit {
            self.low += split as u64;
            self.range -= split;
        } else {
            self.range = split;
        }
        let shift = self.range.leading_zeros() as i32 - 24;
        if shift > 0 {
            self.range <<= shift;
            self.low <<= shift;
            self.have += shift;
            if self.have >= 0 {
                self.byte();
            }
        }
    }

    fn byte(&mut self) {
        let at = 24 + self.have;
        if self.low >> (at + 8) != 0 {
            // a carry goes up through the bytes already out
            for b in self.out.iter_mut().rev() {
                *b = b.wrapping_add(1);
                if *b != 0 {
                    break;
                }
            }
        }
        self.out.push((self.low >> at) as u8);
        self.low &= (1u64 << at) - 1;
        self.have -= 8;
    }

    pub fn literal(&mut self, n: u32, v: u32) {
        for i in (0..n).rev() {
            self.write(v >> i & 1 != 0, 128);
        }
    }

    /// A symbol of a tree by its path ([`Paths`]) and the tree's probabilities.
    #[inline]
    pub fn tree(&mut self, paths: &Paths, probs: &[u8], symbol: usize) {
        for &(node, bit) in &paths.0[symbol] {
            self.write(bit, probs[node as usize]);
        }
    }

    /// The last bytes out. A zero byte ends them: a frame's last byte is never taken for a superframe's mark.
    pub fn finish(mut self) -> Vec<u8> {
        for _ in 0..34 {
            self.write(false, 128);
        }
        self.out.push(0);
        self.out
    }
}

/// Each symbol of a tree as the (probability's place, bit) pairs that lead to it.
pub struct Paths(Vec<Vec<(u8, bool)>>);

impl Paths {
    pub fn new(tree: &[i8]) -> Paths {
        let most = tree.iter().map(|&v| if v <= 0 { -(v as i32) } else { 0 }).max().unwrap_or(0) as usize;
        let mut out = vec![Vec::new(); most + 1];
        let mut todo = vec![(0usize, Vec::new())];
        while let Some((node, path)) = todo.pop() {
            for bit in [false, true] {
                let next = tree[node + bit as usize];
                let mut p: Vec<(u8, bool)> = path.clone();
                p.push(((node >> 1) as u8, bit));
                if next <= 0 {
                    out[-(next as i32) as usize] = p;
                } else {
                    todo.push((next as usize, p));
                }
            }
        }
        Paths(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_video::vp9::{bits::BoolDecoder, probs};

    /// A long run of bits at every chance, and every symbol of the trees used, come back as they went.
    #[test]
    fn what_is_written_is_read() {
        let mut seed = 7u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 8
        };
        let bits: Vec<(bool, u8)> = (0..200_000)
            .map(|i| {
                let p = (next() % 255 + 1) as u8;
                // long runs of the unlikely too: carries
                (if i % 5000 < 400 { true } else { next() % 256 >= p as u32 }, p)
            })
            .collect();
        let tree = Paths::new(&probs::TOKEN_TREE_HIGH);
        let p8 = [200u8, 120, 90, 60, 128, 70, 210, 33];
        let mut e = BoolEncoder::new();
        for &(b, p) in &bits {
            e.write(b, p);
        }
        for s in 2..=10 {
            e.tree(&tree, &p8, s);
        }
        let out = e.finish();
        let mut d = BoolDecoder::new(&out).unwrap();
        for (i, &(b, p)) in bits.iter().enumerate() {
            assert_eq!(d.read(p), b, "bit {i}");
        }
        for s in 2..=10 {
            assert_eq!(d.tree(&probs::TOKEN_TREE_HIGH, &p8), s);
        }
        assert!(!d.past_end());
    }
}
