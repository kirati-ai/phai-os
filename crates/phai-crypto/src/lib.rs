//! `phai-crypto`: the hashes, signatures and ciphers Phai's crates use (docs/blueprint.md 2.2).
//!
//! Each one is written from its specification and tested against the specification's own
//! examples. Now: SHA-256 (FIPS 180-4, sections 4.1.2, 4.2.2, 5.1.1, 5.3.3 and 6.2), for
//! `phai-backup`; SHA-512 (FIPS 180-4, 6.4) and Ed25519 (RFC 8032), for signed updates (ก6).
//! For TLS 1.3 (`phai-tls`): HMAC-SHA-256 and HKDF (RFC 2104, 5869), X25519 (RFC 7748),
//! ChaCha20-Poly1305 (RFC 8439), AES-128/256 and GCM (FIPS 197, SP 800-38D). For `phai-vpn`:
//! BLAKE2s (RFC 7693) and XChaCha20-Poly1305 (draft-irtf-cfrg-xchacha). For disk encryption
//! (docs/disk-encryption.md): BLAKE2b (RFC 7693), Argon2 (RFC 9106), PBKDF2 (RFC 8018), XTS-AES
//! (IEEE 1619) and LUKS's AF splitter; the recovery key's digits, shared by the disk and the
//! backups (`recovery`).

#![forbid(unsafe_code)]

pub mod aes;
pub mod af;
pub mod argon2;
pub mod bignum;
pub mod blake2b;
pub mod blake2s;
pub mod chacha;
pub mod cmac;
pub mod ecdsa;
pub mod ed25519;
pub mod elligator;
pub mod mac;
pub mod otp;
pub mod md;
pub mod p256;
pub mod p384;
pub mod pbkdf2;
pub mod recovery;
pub mod rsa;
pub mod sha512;
pub mod shacrypt;
pub mod x25519;
mod weierstrass;

/// SHA-256's constants K (FIPS 180-4, 4.2.2): the first 32 bits of the fractional parts of the
/// cube roots of the first 64 primes. A test derives them again with whole-number arithmetic.
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// The initial hash value H(0) (FIPS 180-4, 5.3.3): the first 32 bits of the fractional parts of
/// the square roots of the first 8 primes.
const H0: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];

/// SHA-256 over a stream of bytes: [`Sha256::update`] as they come, [`Sha256::finish`] at the end.
#[derive(Clone)]
pub struct Sha256 {
    h: [u32; 8],
    block: [u8; 64],
    used: usize,
    /// The message's length so far, in bytes.
    length: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Sha256::new()
    }
}

impl Sha256 {
    pub fn new() -> Sha256 {
        Sha256 { h: H0, block: [0; 64], used: 0, length: 0 }
    }

    /// The digest of `data` at once.
    pub fn digest(data: &[u8]) -> [u8; 32] {
        let mut s = Sha256::new();
        s.update(data);
        s.finish()
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);
        if self.used > 0 {
            let take = (64 - self.used).min(data.len());
            self.block[self.used..self.used + take].copy_from_slice(&data[..take]);
            self.used += take;
            data = &data[take..];
            if self.used < 64 {
                return;
            }
            let block = self.block;
            compress(&mut self.h, &block);
            self.used = 0;
        }
        let mut chunks = data.chunks_exact(64);
        for c in &mut chunks {
            compress(&mut self.h, c.try_into().expect("64 bytes"));
        }
        let rest = chunks.remainder();
        self.block[..rest.len()].copy_from_slice(rest);
        self.used = rest.len();
    }

    /// The digest: padding (5.1.1) is a 1 bit, zeros, then the length in bits as 64 bits.
    pub fn finish(mut self) -> [u8; 32] {
        let bits = self.length.wrapping_mul(8);
        let mut pad = [0u8; 72];
        pad[0] = 0x80;
        let zeros = (55usize.wrapping_sub(self.used)) % 64;
        self.update(&pad[..1 + zeros]);
        self.update(&bits.to_be_bytes());
        debug_assert_eq!(self.used, 0);
        let mut out = [0u8; 32];
        for (o, h) in out.chunks_exact_mut(4).zip(self.h) {
            o.copy_from_slice(&h.to_be_bytes());
        }
        out
    }
}

/// One 512-bit block (FIPS 180-4, 6.2.2), with the functions of 4.1.2.
fn compress(h: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (t, word) in block.chunks_exact(4).enumerate() {
        w[t] = u32::from_be_bytes(word.try_into().expect("4 bytes"));
    }
    for t in 16..64 {
        let s0 = w[t - 15].rotate_right(7) ^ w[t - 15].rotate_right(18) ^ (w[t - 15] >> 3);
        let s1 = w[t - 2].rotate_right(17) ^ w[t - 2].rotate_right(19) ^ (w[t - 2] >> 10);
        w[t] = w[t - 16].wrapping_add(s0).wrapping_add(w[t - 7]).wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for t in 0..64 {
        let big_s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh.wrapping_add(big_s1).wrapping_add(ch).wrapping_add(K[t]).wrapping_add(w[t]);
        let big_s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = big_s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
        *x = x.wrapping_add(y);
    }
}

/// Lowercase hexadecimal, as `sha256sum` prints a digest.
pub fn hex(bytes: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(D[(b >> 4) as usize] as char);
        s.push(D[(b & 15) as usize] as char);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRIMES: [u128; 64] = [
        2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97, 101, 103, 107, 109, 113, 127, 131, 137, 139, 149, 151, 157, 163,
        167, 173, 179, 181, 191, 193, 197, 199, 211, 223, 227, 229, 233, 239, 241, 251, 257, 263, 269, 271, 277, 281, 283, 293, 307, 311,
    ];

    /// The largest x with x^k <= n.
    fn root(n: u128, k: u32) -> u128 {
        let (mut lo, mut hi) = (0u128, 1u128 << 64);
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            match mid.checked_pow(k) {
                Some(p) if p <= n => lo = mid,
                _ => hi = mid - 1,
            }
        }
        lo
    }

    #[test]
    fn constants_from_their_definition() {
        // cbrt(p) * 2^32 = cbrt(p * 2^96); its low 32 bits are the fractional part's first 32 bits.
        for (i, p) in PRIMES.iter().enumerate() {
            assert_eq!(root(p << 96, 3) as u32, K[i], "K[{i}]");
        }
        for (i, p) in PRIMES[..8].iter().enumerate() {
            assert_eq!(root(p << 64, 2) as u32, H0[i], "H0[{i}]");
        }
    }

    fn sha(data: &[u8]) -> String {
        hex(&Sha256::digest(data))
    }

    #[test]
    fn the_standards_examples() {
        // FIPS 180-4's examples (NIST's "SHA256.pdf"): one block, two blocks, a million 'a'.
        assert_eq!(sha(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(sha(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
        assert_eq!(sha(&vec![b'a'; 1_000_000]), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
        assert_eq!(sha(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    }

    #[test]
    fn in_pieces_is_the_same_as_at_once() {
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 7 + i / 3) as u8).collect();
        let whole = Sha256::digest(&data);
        // every length around a block's edge, and pieces of every size
        for n in [0, 1, 55, 56, 63, 64, 65, 119, 120, 128, 999, 1000] {
            assert_eq!(Sha256::digest(&data[..n]), { let mut s = Sha256::new(); for c in data[..n].chunks(1) { s.update(c); } s.finish() }, "length {n}");
        }
        for piece in 1..130 {
            let mut s = Sha256::new();
            for c in data.chunks(piece) {
                s.update(c);
            }
            assert_eq!(s.finish(), whole, "pieces of {piece}");
        }
    }
}

#[cfg(test)]
mod sigtests;
