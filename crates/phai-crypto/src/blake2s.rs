//! BLAKE2s from RFC 7693 (sections 2 and 3): 1- to 32-byte digests over 32-bit words, unkeyed or
//! keyed (up to 32-byte keys), plus HMAC-BLAKE2s (RFC 2104) and HKDF (RFC 5869) for WireGuard's
//! `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` handshake and `mac1`/`mac2` cookies (`docs/vpn.md`).

use alloc::vec::Vec;

/// Initial vector IV[0..7] (RFC 7693 2.6): same fractional square roots of the first 8 primes as SHA-256.
const IV: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
    0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

/// Message word permutations for the 10 rounds of BLAKE2s (RFC 7693 2.7).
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

/// Mixing function G with BLAKE2s rotation constants (16, 12, 8, 7) (RFC 7693 3.1).
#[inline]
fn g(v: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, x: u32, y: u32) {
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(12);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
    v[d] = (v[d] ^ v[a]).rotate_right(8);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(7);
}

/// Compression function F (RFC 7693 3.2).
fn compress(h: &mut [u32; 8], block: &[u8; 64], t: u64, last: bool) {
    let mut m = [0u32; 16];
    for (i, chunk) in block.chunks_exact(4).enumerate() {
        m[i] = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    let mut v = [
        h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7],
        IV[0], IV[1], IV[2], IV[3],
        IV[4] ^ (t as u32),
        IV[5] ^ ((t >> 32) as u32),
        if last { !IV[6] } else { IV[6] },
        IV[7],
    ];
    for s in &SIGMA {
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

/// Streaming BLAKE2s state (RFC 7693 3.3). Holds the last block until [`Blake2s::finish`] so the
/// final-block flag `f0` is set only on the true final block.
#[derive(Clone)]
pub struct Blake2s {
    h: [u32; 8],
    buf: [u8; 64],
    used: usize,
    compressed: u64,
    out_len: usize,
}

impl Default for Blake2s {
    fn default() -> Self {
        Blake2s::new()
    }
}

impl Blake2s {
    /// Unkeyed BLAKE2s-256 (32-byte digest).
    pub fn new() -> Blake2s {
        Blake2s::with_params(32, &[])
    }

    /// BLAKE2s with `out_len` (1..=32) and an optional `key` (0..=32 bytes).
    pub fn with_params(out_len: usize, key: &[u8]) -> Blake2s {
        assert!((1..=32).contains(&out_len), "BLAKE2s digest length must be 1..=32");
        assert!(key.len() <= 32, "BLAKE2s key length must be 0..=32");
        let mut h = IV;
        h[0] ^= 0x0101_0000 ^ ((key.len() as u32) << 8) ^ (out_len as u32);
        let mut buf = [0u8; 64];
        let used = if key.is_empty() {
            0
        } else {
            buf[..key.len()].copy_from_slice(key);
            64
        };
        Blake2s { h, buf, used, compressed: 0, out_len }
    }

    /// Unkeyed 32-byte BLAKE2s digest of `data` at once.
    pub fn digest(data: &[u8]) -> [u8; 32] {
        let mut b = Blake2s::new();
        b.update(data);
        b.finish32()
    }

    pub fn update(&mut self, mut data: &[u8]) {
        if data.is_empty() {
            return;
        }
        while !data.is_empty() {
            if self.used == 64 {
                self.compressed = self.compressed.wrapping_add(64);
                compress(&mut self.h, &self.buf, self.compressed, false);
                self.used = 0;
            }
            let take = (64 - self.used).min(data.len());
            self.buf[self.used..self.used + take].copy_from_slice(&data[..take]);
            self.used += take;
            data = &data[take..];
        }
    }

    fn finish_raw(mut self) -> ([u8; 32], usize) {
        let total = self.compressed.wrapping_add(self.used as u64);
        self.buf[self.used..].fill(0);
        compress(&mut self.h, &self.buf, total, true);
        let mut full = [0u8; 32];
        for (i, w) in self.h.iter().enumerate() {
            full[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
        self.buf.fill(0);
        (full, self.out_len)
    }

    /// Finishes and returns the `out_len`-byte digest.
    pub fn finish(self) -> Vec<u8> {
        let (full, len) = self.finish_raw();
        full[..len].to_vec()
    }

    /// Finishes a 32-byte digest without allocating.
    pub fn finish32(self) -> [u8; 32] {
        debug_assert_eq!(self.out_len, 32);
        self.finish_raw().0
    }

    /// Finishes a 16-byte digest (WireGuard's `MAC`) without allocating.
    pub fn finish16(self) -> [u8; 16] {
        debug_assert_eq!(self.out_len, 16);
        let (full, _) = self.finish_raw();
        let mut out = [0u8; 16];
        out.copy_from_slice(&full[..16]);
        out
    }
}

/// Keyed BLAKE2s-128: WireGuard's `MAC(key, input)` (`mac1`, `mac2` and cookie derivation).
pub fn mac16(key: &[u8], data: &[u8]) -> [u8; 16] {
    let mut b = Blake2s::with_params(16, key);
    b.update(data);
    b.finish16()
}

/// Keyed BLAKE2s-256 (32-byte tag).
pub fn mac32(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut b = Blake2s::with_params(32, key);
    b.update(data);
    b.finish32()
}

/// HMAC-BLAKE2s-256 (RFC 2104, 64-byte block, 32-byte output): WireGuard's `HMAC(key, input)`.
/// Note: RFC 2104 HMAC is distinct from BLAKE2s's native keyed mode and is what WireGuard's HKDF specifies.
pub fn hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&Blake2s::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    k.fill(0);
    let mut inner = Blake2s::new();
    inner.update(&ipad);
    inner.update(data);
    let ih = inner.finish32();
    ipad.fill(0);

    let mut outer = Blake2s::new();
    outer.update(&opad);
    outer.update(&ih);
    opad.fill(0);
    outer.finish32()
}

/// WireGuard's `KDF1(key, input)`: single 32-byte output from HKDF-BLAKE2s.
pub fn kdf1(chaining_key: &[u8; 32], input: &[u8]) -> [u8; 32] {
    let mut prk = hmac(chaining_key, input);
    let t1 = hmac(&prk, &[0x01]);
    prk.fill(0);
    t1
}

/// WireGuard's `KDF2(key, input)`: two 32-byte outputs from HKDF-BLAKE2s.
pub fn kdf2(chaining_key: &[u8; 32], input: &[u8]) -> ([u8; 32], [u8; 32]) {
    let mut prk = hmac(chaining_key, input);
    let t1 = hmac(&prk, &[0x01]);
    let mut m2 = [0u8; 33];
    m2[..32].copy_from_slice(&t1);
    m2[32] = 0x02;
    let t2 = hmac(&prk, &m2);
    prk.fill(0);
    m2.fill(0);
    (t1, t2)
}

/// WireGuard's `KDF3(key, input)`: three 32-byte outputs from HKDF-BLAKE2s.
pub fn kdf3(chaining_key: &[u8; 32], input: &[u8]) -> ([u8; 32], [u8; 32], [u8; 32]) {
    let mut prk = hmac(chaining_key, input);
    let t1 = hmac(&prk, &[0x01]);
    let mut m = [0u8; 33];
    m[..32].copy_from_slice(&t1);
    m[32] = 0x02;
    let t2 = hmac(&prk, &m);
    m[..32].copy_from_slice(&t2);
    m[32] = 0x03;
    let t3 = hmac(&prk, &m);
    prk.fill(0);
    m.fill(0);
    (t1, t2, t3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex;

    #[test]
    fn rfc7693_abc_and_empty() {
        // RFC 7693 Appendix A.2: BLAKE2s-256("abc")
        assert_eq!(
            hex(&Blake2s::digest(b"abc")),
            "508c5e8c327c14e2e1a72ba34eeb452f37458b209ed63a294d999b4c86675982"
        );
        // BLAKE2s-256("")
        assert_eq!(
            hex(&Blake2s::digest(b"")),
            "69217a3079908094e11121d042354a7c1f55b6482ca1a51e1b250dfd1ed0eef9"
        );
    }

    #[test]
    fn rfc7693_appendix_e_selftest() {
        // RFC 7693 Appendix E.2: official self-test covering digest lengths [16, 20, 28, 32]
        // and input lengths [0, 3, 64, 65, 255, 1024], both unkeyed and 32-byte keyed.
        fn selftest_seq(out: &mut [u8], seed: u32) {
            let mut a = 0xDEAD4BADu32.wrapping_mul(seed);
            let mut b = 1u32;
            for byte in out.iter_mut() {
                let t = a.wrapping_add(b);
                a = b;
                b = t;
                *byte = (t >> 24) as u8;
            }
        }

        let md_lens = [16usize, 20, 28, 32];
        let in_lens = [0usize, 3, 64, 65, 255, 1024];
        let mut outer = Blake2s::new();
        let mut buf = [0u8; 1024];
        let mut key = [0u8; 32];

        for &out_len in &md_lens {
            for &in_len in &in_lens {
                selftest_seq(&mut buf[..in_len], in_len as u32);
                let mut h = Blake2s::with_params(out_len, &[]);
                h.update(&buf[..in_len]);
                outer.update(&h.finish());

                selftest_seq(&mut key[..out_len], out_len as u32);
                let mut kh = Blake2s::with_params(out_len, &key[..out_len]);
                kh.update(&buf[..in_len]);
                outer.update(&kh.finish());
            }
        }
        assert_eq!(
            hex(&outer.finish32()),
            "6a411f08ce25adcdfb02aba641451cec53c598b24f4fc787fbdc88797f4c1dfe"
        );
    }

    #[test]
    fn streaming_piece_by_piece_matches_whole() {
        let data: Vec<u8> = (0..300u32).map(|i| (i.wrapping_mul(37) ^ (i >> 2)) as u8).collect();
        let key = b"phai-vpn-cookie-key";
        for len in [0, 1, 63, 64, 65, 127, 128, 129, 300] {
            let want_unkeyed = Blake2s::digest(&data[..len]);
            let want_keyed = mac16(key, &data[..len]);
            for step in [1, 2, 7, 31, 64, 65] {
                let mut u = Blake2s::new();
                let mut k = Blake2s::with_params(16, key);
                u.update(&[]);
                k.update(&[]);
                for chunk in data[..len].chunks(step) {
                    u.update(chunk);
                    k.update(chunk);
                }
                u.update(&[]);
                k.update(&[]);
                assert_eq!(u.finish32(), want_unkeyed, "unkeyed len={len} step={step}");
                assert_eq!(k.finish16(), want_keyed, "keyed len={len} step={step}");
            }
        }
    }

    #[test]
    fn wireguard_construction_hash_and_kdf() {
        // WireGuard whitepaper 5.4:
        // CONSTRUCTION = "Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s"
        // IDENTIFIER   = "WireGuard v1 zx2c4 Jason@zx2c4.com"
        let ck = Blake2s::digest(b"Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s");
        assert_eq!(
            hex(&ck),
            "60e26daef327efc02ec335e2a025d2d016eb4206f87277f52d38d1988b78cd36"
        );
        let mut h = Blake2s::new();
        h.update(&ck);
        h.update(b"WireGuard v1 zx2c4 Jason@zx2c4.com");
        assert_eq!(
            hex(&h.finish32()),
            "2211b361081ac566691243db458ad5322d9c6c662293e8b70ee19c65ba079ef3"
        );
        let (a, b, c) = kdf3(&ck, b"ephemeral");
        let (a2, b2) = kdf2(&ck, b"ephemeral");
        let a1 = kdf1(&ck, b"ephemeral");
        assert_eq!(a, a2);
        assert_eq!(b, b2);
        assert_eq!(a, a1);
        assert_ne!(a, b);
        assert_ne!(b, c);
    }
}
