//! BLAKE2b from RFC 7693 (sections 2 and 3): 1- to 64-byte digests over 64-bit words, unkeyed or
//! keyed (up to 64-byte keys). Argon2 (RFC 9106 3.2) is built on it: H0, the variable-length
//! hash H' and, with its round function, the compression G (docs/disk-encryption.md, ข1).

use alloc::vec::Vec;

/// Initial vector IV[0..7] (RFC 7693 2.6): the same fractional square roots as SHA-512's H(0).
const IV: [u64; 8] = [
    0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1,
    0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
];

/// Message word permutations (RFC 7693 2.7); BLAKE2b's 12 rounds use rows 0-9, then 0-1 again.
const SIGMA: [[usize; 16]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];

/// Mixing function G with BLAKE2b's rotations (32, 24, 16, 63) (RFC 7693 3.1).
#[inline(always)]
fn g(v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64) {
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
    v[d] = (v[d] ^ v[a]).rotate_right(32);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(24);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(63);
}

/// Compression function F (RFC 7693 3.2); `t` is the byte counter (128 bits, the high half is
/// always 0 here: no message reaches 2^64 bytes).
fn compress(h: &mut [u64; 8], block: &[u8; 128], t: u64, last: bool) {
    let mut m = [0u64; 16];
    for (i, chunk) in block.chunks_exact(8).enumerate() {
        m[i] = u64::from_le_bytes(chunk.try_into().unwrap());
    }
    let mut v = [
        h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7],
        IV[0], IV[1], IV[2], IV[3],
        IV[4] ^ t,
        IV[5],
        if last { !IV[6] } else { IV[6] },
        IV[7],
    ];
    for round in 0..12 {
        let s = &SIGMA[round % 10];
        g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
        g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
        g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
        g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
        g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
        g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
        g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
        g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
    }
    for i in 0..8 {
        h[i] ^= v[i] ^ v[i + 8];
    }
}

/// Streaming BLAKE2b (RFC 7693 3.3). The last block is held until [`Blake2b::finish`], so the
/// final-block flag is set only on the true final block.
#[derive(Clone)]
pub struct Blake2b {
    h: [u64; 8],
    buf: [u8; 128],
    used: usize,
    compressed: u64,
    out_len: usize,
}

impl Default for Blake2b {
    fn default() -> Self {
        Blake2b::new()
    }
}

impl Blake2b {
    /// Unkeyed BLAKE2b-512.
    pub fn new() -> Blake2b {
        Blake2b::with_params(64, &[])
    }

    /// BLAKE2b with `out_len` (1..=64) and an optional `key` (0..=64 bytes).
    pub fn with_params(out_len: usize, key: &[u8]) -> Blake2b {
        assert!((1..=64).contains(&out_len), "BLAKE2b digest length must be 1..=64");
        assert!(key.len() <= 64, "BLAKE2b key length must be 0..=64");
        let mut h = IV;
        h[0] ^= 0x0101_0000 ^ ((key.len() as u64) << 8) ^ (out_len as u64);
        let mut buf = [0u8; 128];
        let used = if key.is_empty() {
            0
        } else {
            buf[..key.len()].copy_from_slice(key);
            128
        };
        Blake2b { h, buf, used, compressed: 0, out_len }
    }

    /// The unkeyed 64-byte digest of `data` at once.
    pub fn digest(data: &[u8]) -> [u8; 64] {
        let mut b = Blake2b::new();
        b.update(data);
        b.finish64()
    }

    pub fn update(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            if self.used == 128 {
                self.compressed = self.compressed.wrapping_add(128);
                compress(&mut self.h, &self.buf, self.compressed, false);
                self.used = 0;
            }
            let take = (128 - self.used).min(data.len());
            self.buf[self.used..self.used + take].copy_from_slice(&data[..take]);
            self.used += take;
            data = &data[take..];
        }
    }

    fn finish_raw(mut self) -> ([u8; 64], usize) {
        let total = self.compressed.wrapping_add(self.used as u64);
        self.buf[self.used..].fill(0);
        compress(&mut self.h, &self.buf, total, true);
        let mut full = [0u8; 64];
        for (i, w) in self.h.iter().enumerate() {
            full[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
        }
        self.buf.fill(0);
        (full, self.out_len)
    }

    /// Finishes and returns the `out_len`-byte digest.
    pub fn finish(self) -> Vec<u8> {
        let (full, len) = self.finish_raw();
        full[..len].to_vec()
    }

    /// Finishes a 64-byte digest without allocating.
    pub fn finish64(self) -> [u8; 64] {
        debug_assert_eq!(self.out_len, 64);
        self.finish_raw().0
    }
}

/// BLAKE2b's round on 16 words, as Argon2's permutation P uses it (RFC 9106 3.6): the same
/// G, but its additions are BlaMka's a + b + 2 * lo32(a) * lo32(b).
#[inline(always)]
pub(crate) fn blamka_g(v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize) {
    #[inline(always)]
    fn fbl(x: u64, y: u64) -> u64 {
        let m = (x & 0xffff_ffff).wrapping_mul(y & 0xffff_ffff);
        x.wrapping_add(y).wrapping_add(m.wrapping_mul(2))
    }
    v[a] = fbl(v[a], v[b]);
    v[d] = (v[d] ^ v[a]).rotate_right(32);
    v[c] = fbl(v[c], v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(24);
    v[a] = fbl(v[a], v[b]);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = fbl(v[c], v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(63);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    /// RFC 7693 Appendix A: BLAKE2b-512("abc").
    #[test]
    fn rfc7693_abc() {
        assert_eq!(
            hex(&Blake2b::digest(b"abc")),
            "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d1\
             7d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923"
        );
    }

    /// The empty message, and lengths around the 128-byte block (Python's hashlib.blake2b gave
    /// the expected digests: a reference program, not this code).
    #[test]
    fn lengths_and_keys() {
        assert_eq!(
            hex(&Blake2b::digest(b"")),
            "786a02f742015903c6c6fd852552d272912f4740e15847618a86e217f71f5419\
             d25e1031afee585313896444934eb04b903a685b1448b755d56f701afe9be2ce"
        );
        let data: Vec<u8> = (0..=255u8).collect();
        for (len, want) in [
            (127usize, "f2fe67ff342e21b8f45e8f2e0bcd1d9243245d50ee6c78042e9c491388791c72"),
            (128, "c3582f71ebb2be66fa5dd750f80baae97554f3b015663c8be377cfcb2488c1d1"),
            (129, "f7f3c46ba2564ff4c4c162da1f5b605f9f1c4aa6a20652a9f9a337c1a2f5b9c9"),
        ] {
            let mut b = Blake2b::with_params(32, &[]);
            b.update(&data[..len]);
            assert_eq!(hex(&b.finish()), want, "length {len}");
        }
        // keyed: key 00..3f, the empty message (hashlib.blake2b(b'', key=bytes(range(64))))
        let key: Vec<u8> = (0..64u8).collect();
        let mut b = Blake2b::with_params(64, &key);
        b.update(&[]);
        assert_eq!(
            hex(&b.finish()),
            "10ebb67700b1868efb4417987acf4690ae9d972fb7a590c2f02871799aaa4786\
             b5e996e8f0f4eb981fc214b005f42d2ff4233499391653df7aefcbc13fc51568"
        );
    }

    /// Split updates give the same digest as one.
    #[test]
    fn streaming() {
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 7 + 3) as u8).collect();
        let one = Blake2b::digest(&data);
        for cut in [0usize, 1, 127, 128, 129, 256, 999] {
            let mut b = Blake2b::new();
            b.update(&data[..cut]);
            b.update(&data[cut..]);
            assert_eq!(b.finish64(), one, "cut {cut}");
        }
    }
}
