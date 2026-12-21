//! XXH64 (the xxHash specification, version 0.1.1, which RFC 8878 3.1.1 names for Zstandard's
//! content checksum), in pieces.

const P1: u64 = 0x9E37_79B1_85EB_CA87;
const P2: u64 = 0xC2B2_AE3D_27D4_EB4F;
const P3: u64 = 0x1656_67B1_9E37_79F9;
const P4: u64 = 0x85EB_CA77_C2B2_AE63;
const P5: u64 = 0x27D4_EB2F_1656_67C5;

/// XXH64 of everything given to `update`, with a seed.
#[derive(Clone)]
pub struct Xxh64 {
    v: [u64; 4],
    seed: u64,
    total: u64,
    /// Bytes waiting for a whole stripe of 32.
    tail: [u8; 32],
    n: usize,
}

#[inline]
fn round(acc: u64, lane: u64) -> u64 {
    acc.wrapping_add(lane.wrapping_mul(P2)).rotate_left(31).wrapping_mul(P1)
}

#[inline]
fn merge(acc: u64, v: u64) -> u64 {
    (acc ^ round(0, v)).wrapping_mul(P1).wrapping_add(P4)
}

#[inline]
fn lane(b: &[u8]) -> u64 {
    u64::from_le_bytes(b[..8].try_into().unwrap())
}

impl Xxh64 {
    pub fn new(seed: u64) -> Xxh64 {
        Xxh64 { v: [seed.wrapping_add(P1).wrapping_add(P2), seed.wrapping_add(P2), seed, seed.wrapping_sub(P1)], seed, total: 0, tail: [0; 32], n: 0 }
    }

    fn stripe(v: &mut [u64; 4], s: &[u8]) {
        v[0] = round(v[0], lane(&s[0..]));
        v[1] = round(v[1], lane(&s[8..]));
        v[2] = round(v[2], lane(&s[16..]));
        v[3] = round(v[3], lane(&s[24..]));
    }

    pub fn update(&mut self, mut bytes: &[u8]) {
        self.total += bytes.len() as u64;
        if self.n > 0 {
            let k = bytes.len().min(32 - self.n);
            self.tail[self.n..self.n + k].copy_from_slice(&bytes[..k]);
            self.n += k;
            bytes = &bytes[k..];
            if self.n < 32 {
                return;
            }
            let t = self.tail;
            Self::stripe(&mut self.v, &t);
            self.n = 0;
        }
        let (stripes, rest) = bytes.as_chunks::<32>();
        for s in stripes {
            Self::stripe(&mut self.v, s);
        }
        self.tail[..rest.len()].copy_from_slice(rest);
        self.n = rest.len();
    }

    pub fn value(&self) -> u64 {
        let mut acc = if self.total >= 32 {
            let v = self.v;
            let mut a = v[0].rotate_left(1).wrapping_add(v[1].rotate_left(7)).wrapping_add(v[2].rotate_left(12)).wrapping_add(v[3].rotate_left(18));
            for x in v {
                a = merge(a, x);
            }
            a
        } else {
            self.seed.wrapping_add(P5)
        };
        acc = acc.wrapping_add(self.total);
        let mut t = &self.tail[..self.n];
        while t.len() >= 8 {
            acc ^= round(0, lane(t));
            acc = acc.rotate_left(27).wrapping_mul(P1).wrapping_add(P4);
            t = &t[8..];
        }
        if t.len() >= 4 {
            acc ^= (u32::from_le_bytes(t[..4].try_into().unwrap()) as u64).wrapping_mul(P1);
            acc = acc.rotate_left(23).wrapping_mul(P2).wrapping_add(P3);
            t = &t[4..];
        }
        for &b in t {
            acc ^= (b as u64).wrapping_mul(P5);
            acc = acc.rotate_left(11).wrapping_mul(P1);
        }
        acc ^= acc >> 33;
        acc = acc.wrapping_mul(P2);
        acc ^= acc >> 29;
        acc = acc.wrapping_mul(P3);
        acc ^= acc >> 32;
        acc
    }
}

/// XXH64 of `bytes` with `seed`.
pub fn xxh64(bytes: &[u8], seed: u64) -> u64 {
    let mut h = Xxh64::new(seed);
    h.update(bytes);
    h.value()
}
