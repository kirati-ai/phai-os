//! HMAC (RFC 2104, FIPS 198-1) with SHA-256 or SHA-384, and HKDF (RFC 5869): the key derivation
//! TLS 1.3 builds its whole key schedule on (RFC 8446 section 7.1), over the hash of the cipher
//! suite (SHA-384 for TLS_AES_256_GCM_SHA384). The keys, the pads and each step are wiped.

use alloc::{vec, vec::Vec};
use crate::sha512::Sha512;
use crate::Sha256;

/// The hash a TLS 1.3 cipher suite runs its key schedule on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hash {
    Sha256,
    Sha384,
    /// SHA-512 (FIPS 180-4 6.4): HMAC-SHA-512 (RFC 4231) and HKDF-SHA-512.
    Sha512,
}

impl Hash {
    /// The digest's length in bytes.
    pub fn len(self) -> usize {
        match self {
            Hash::Sha256 => 32,
            Hash::Sha384 => 48,
            Hash::Sha512 => 64,
        }
    }

    /// The block length HMAC pads its key to.
    fn block(self) -> usize {
        match self {
            Hash::Sha256 => 64,
            Hash::Sha384 | Hash::Sha512 => 128,
        }
    }

    pub fn digest(self, data: &[u8]) -> Vec<u8> {
        let mut d = Digest::new(self);
        d.update(data);
        d.finish()
    }
}

/// A hash being computed, of either kind (TLS 1.3's transcript hash).
#[derive(Clone)]
pub enum Digest {
    Sha256(Sha256),
    Sha384(Sha512),
    Sha512(Sha512),
}

impl Digest {
    pub fn new(h: Hash) -> Digest {
        match h {
            Hash::Sha256 => Digest::Sha256(Sha256::new()),
            Hash::Sha384 => Digest::Sha384(Sha512::new384()),
            Hash::Sha512 => Digest::Sha512(Sha512::new()),
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        match self {
            Digest::Sha256(s) => s.update(data),
            Digest::Sha384(s) | Digest::Sha512(s) => s.update(data),
        }
    }

    pub fn finish(self) -> Vec<u8> {
        match self {
            Digest::Sha256(s) => s.finish().to_vec(),
            Digest::Sha384(s) => s.finish()[..48].to_vec(),
            Digest::Sha512(s) => s.finish().to_vec(),
        }
    }
}

/// HMAC of `data` under `key` with the hash `h`.
pub fn hmac(h: Hash, key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut k = vec![0u8; h.block()];
    if key.len() > k.len() {
        let mut d = h.digest(key);
        k[..d.len()].copy_from_slice(&d);
        crate::zeroize(&mut d);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    // the key and its two pads are wiped before they are freed (the hashes wipe their own state)
    let mut ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    let mut opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    crate::zeroize(&mut k);
    let mut inner = Digest::new(h);
    inner.update(&ipad);
    crate::zeroize(&mut ipad);
    inner.update(data);
    let ih = inner.finish();
    let mut outer = Digest::new(h);
    outer.update(&opad);
    crate::zeroize(&mut opad);
    outer.update(&ih);
    outer.finish()
}

/// HKDF-Extract with the hash `h` (an empty salt is a string of zeros as long as the hash).
pub fn hkdf_extract_with(h: Hash, salt: &[u8], ikm: &[u8]) -> Vec<u8> {
    if salt.is_empty() {
        hmac(h, &vec![0u8; h.len()], ikm)
    } else {
        hmac(h, salt, ikm)
    }
}

/// HKDF-Expand with the hash `h`: `len` bytes (at most 255 blocks).
pub fn hkdf_expand_with(h: Hash, prk: &[u8], info: &[u8], len: usize) -> Vec<u8> {
    // RFC 5869 2.3: L <= 255 HashLen. More cannot be made; giving fewer bytes than asked would
    // pass unseen, so asking is the caller's mistake (a panic), never outside input's.
    assert!(len <= 255 * h.len(), "HKDF-Expand: at most 255 hash lengths");
    let mut out = Vec::with_capacity(len + h.len()); // room for the last block: never moved
    let mut t: Vec<u8> = Vec::new();
    let mut i = 1u8;
    while out.len() < len && i != 0 {
        let mut m = Vec::with_capacity(t.len() + info.len() + 1); // never moved
        m.extend_from_slice(&t);
        m.extend_from_slice(info);
        m.push(i);
        crate::zeroize(&mut t);
        t = hmac(h, prk, &m);
        crate::zeroize(&mut m);
        out.extend_from_slice(&t);
        i = i.wrapping_add(1);
    }
    crate::zeroize(&mut t);
    // the bytes past `len` are key material too
    let cut = len.min(out.len());
    crate::zeroize(&mut out[cut..]);
    out.truncate(len);
    out
}

/// HMAC-SHA-256 of `data` under `key`.
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        let mut d = Sha256::digest(key);
        k[..32].copy_from_slice(&d);
        crate::zeroize(&mut d);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    // the key and its two pads are wiped (the hashes wipe their own state when dropped)
    let mut ipad = k.map(|b| b ^ 0x36);
    let mut opad = k.map(|b| b ^ 0x5c);
    crate::zeroize(&mut k);
    let mut inner = Sha256::new();
    inner.update(&ipad);
    crate::zeroize(&mut ipad);
    inner.update(data);
    let ih = inner.finish();
    let mut outer = Sha256::new();
    outer.update(&opad);
    crate::zeroize(&mut opad);
    outer.update(&ih);
    outer.finish()
}

/// HKDF-Extract (RFC 5869 2.2): the pseudorandom key from input keying material and a salt.
pub fn hkdf_extract(salt: &[u8], ikm: &[u8]) -> [u8; 32] {
    hmac_sha256(if salt.is_empty() { &[0u8; 32] } else { salt }, ikm)
}

/// HKDF-Expand (RFC 5869 2.3): `len` bytes (at most 255 x 32) from a pseudorandom key and `info`.
pub fn hkdf_expand(prk: &[u8], info: &[u8], len: usize) -> Vec<u8> {
    assert!(len <= 255 * 32, "HKDF-Expand: at most 255 hash lengths");
    let mut out = Vec::with_capacity(len + 32); // room for the last block: never moved
    let mut t: Vec<u8> = Vec::new();
    let mut i = 1u8;
    while out.len() < len && i != 0 {
        let mut m = t.clone();
        m.extend_from_slice(info);
        m.push(i);
        crate::zeroize(&mut t);
        t = hmac_sha256(prk, &m).to_vec();
        crate::zeroize(&mut m);
        out.extend_from_slice(&t);
        i = i.wrapping_add(1);
    }
    crate::zeroize(&mut t);
    let cut = len.min(out.len());
    crate::zeroize(&mut out[cut..]);
    out.truncate(len);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex;

    #[test]
    fn hmac_rfc4231() {
        // test case 2
        assert_eq!(hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        // test case 1
        assert_eq!(hex(&hmac_sha256(&[0x0b; 20], b"Hi There")), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
        // test case 6: a key longer than the block is hashed first
        assert_eq!(hex(&hmac_sha256(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")), "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54");
    }

    #[test]
    fn hmac_sha384_rfc4231() {
        // test cases 2 and 1 (the same values OpenSSL 3.5 gives)
        assert_eq!(hex(&hmac(Hash::Sha384, b"Jefe", b"what do ya want for nothing?")), "af45d2e376484031617f78d2b58a6b1b9c7ef464f5a01b47e42ec3736322445e8e2240ca5e69e2c78b3239ecfab21649");
        assert_eq!(hex(&hmac(Hash::Sha384, &[0x0b; 20], b"Hi There")), "afd03944d84895626b0825f4ab46907f15f9dadbe4101ec682aa034c7cebc59cfaea9ea9076ede7f4af152e8b2fa9cb6");
        // test case 6: a key longer than SHA-384's 128-byte block
        assert_eq!(hex(&hmac(Hash::Sha384, &[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First")), "4ece084485813e9088d2c63a041bc5b44f9ef1012a2b588f3cd11f05033ac4c60c2ef6ab4030fe8296248df163f44952");
        // the general one agrees with the SHA-256 one
        assert_eq!(hmac(Hash::Sha256, b"Jefe", b"what do ya want for nothing?"), hmac_sha256(b"Jefe", b"what do ya want for nothing?").to_vec());
        assert_eq!(hkdf_expand_with(Hash::Sha256, &[7; 32], b"info", 50), hkdf_expand(&[7; 32], b"info", 50));
    }

    #[test]
    fn hkdf_rfc5869() {
        // test case 1
        let salt: Vec<u8> = (0..=0x0c).collect();
        let info: Vec<u8> = (0xf0..=0xf9).collect();
        let prk = hkdf_extract(&salt, &[0x0b; 22]);
        assert_eq!(hex(&prk), "077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5");
        assert_eq!(hex(&hkdf_expand(&prk, &info, 42)), "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865");
        // test case 3: no salt, no info
        let prk = hkdf_extract(&[], &[0x0b; 22]);
        assert_eq!(hex(&prk), "19ef24a32c717b167f33a91d6f648bdf96596776afdb6377ac434c1c293ccb04");
        assert_eq!(hex(&hkdf_expand(&prk, &[], 42)), "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d9d201395faa4b61a96c8");
    }

}
