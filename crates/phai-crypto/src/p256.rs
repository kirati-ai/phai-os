//! ECDSA signing on P-256, in constant time, for a key that lives long: a server's certificate
//! key (HTTPS, ร7). FIPS 186-5 6.4.1 (signature generation) with the nonce of RFC 6979 3.2
//! (deterministic, HMAC-SHA-256), the curve of SP 800-186 3.2.1.3.
//!
//! Constant time: the field, the complete addition formulas and the Montgomery ladder are
//! weierstrass.rs's (lifted from here, shared with P-384), no branch and no memory index on a
//! secret. (ecdsa.rs keeps the faster variable-time code for verifying, where everything is
//! public.)

use alloc::{vec, vec::Vec};
use crate::mac::hmac_sha256;

use crate::weierstrass::{self as w, is_zero, lt, select, sub_raw};

type L = w::L<4>;
type Mont = w::Mont<4>;
type Curve = w::Curve<4>;

fn from_be(b: &[u8; 32]) -> L {
    w::from_be(b).unwrap()
}

fn to_be(l: &L) -> [u8; 32] {
    w::to_be(l).try_into().unwrap()
}

const P: L = [0xffff_ffff_ffff_ffff, 0x0000_0000_ffff_ffff, 0x0000_0000_0000_0000, 0xffff_ffff_0000_0001];
const N: L = [0xf3b9_cac2_fc63_2551, 0xbce6_faad_a717_9e84, 0xffff_ffff_ffff_ffff, 0xffff_ffff_0000_0000];
const B: L = [0x3bce_3c3e_27d2_604b, 0x651d_06b0_cc53_b0f6, 0xb3eb_bd55_7698_86bc, 0x5ac6_35d8_aa3a_93e7];
const GX: L = [0xf4a1_3945_d898_c296, 0x7703_7d81_2deb_33a0, 0xf8bc_e6e5_63a4_40f2, 0x6b17_d1f2_e12c_4247];
const GY: L = [0xcbb6_4068_37bf_51f5, 0x2bce_3357_6b31_5ece, 0x8ee7_eb4a_7c0f_9e16, 0x4fe3_42e2_fe1a_7f9b];

/// The curve, with G's table, made once (the table: about a thousand additions).
#[cfg(any(feature = "std", test))]
static CURVE: std::sync::LazyLock<Curve> = std::sync::LazyLock::new(|| Curve::new(P, &B, &GX, &GY));

fn curve() -> crate::RefOrOwned<'static, Curve> {
    #[cfg(any(feature = "std", test))]
    {
        crate::RefOrOwned::Ref(&CURVE)
    }
    #[cfg(not(any(feature = "std", test)))]
    {
        crate::RefOrOwned::Owned(Curve::new(P, &B, &GX, &GY))
    }
}

#[cfg(test)]
pub(crate) fn test_curve() -> &'static Curve {
    &CURVE
}

#[cfg(test)]
pub(crate) fn test_n() -> L {
    N
}

/// ECDSA verification (FIPS 186-5 6.4.2) of (r, s) over `hash` with the public point
/// (04 || x || y): G's table and the window, on 64-bit limbs. Public values: variable time.
pub fn verify(public: &[u8], hash: &[u8], r: &[u8], s: &[u8]) -> bool {
    curve().verify(&N, public, hash, r, s)
}

/// x mod n for x < 2^256 (one subtraction suffices: n > 2^255).
fn reduce_n(x: &L) -> L {
    let (d, borrow) = sub_raw(x, &N);
    select(borrow.wrapping_neg(), x, &d)
}

/// ECDH (SP 800-56A 5.7.1.2) in constant time: the x coordinate of `private` x Q, Q the peer's
/// point (04 || x || y, SEC 1 2.3.4). The peer's point is public and is checked in variable time
/// (5.6.2.3.4: coordinates below p, on the curve); the scalar goes only through the ladder.
/// None for a point that is not one, a scalar outside 1..n-1, or a result at infinity.
pub fn shared(private: &[u8; 32], peer: &[u8]) -> Option<[u8; 32]> {
    curve().shared(&N, private, peer)?.try_into().ok()
}

/// The public key (uncompressed SEC 1 point, 65 bytes) of a private scalar, or None for a
/// scalar outside 1..n-1.
pub fn public_key(private: &[u8; 32]) -> Option<[u8; 65]> {
    curve().public_key(&N, private)?.try_into().ok()
}

/// RFC 6979 3.2: the nonce k for the private key `x` and the message hash `h1` (SHA-256).
/// The generator's K and V, the messages holding the private key, and each candidate are wiped.
pub fn rfc6979_k(private: &[u8; 32], h1: &[u8; 32]) -> [u8; 32] {
    let h1o = to_be(&reduce_n(&from_be(h1))); // bits2octets
    let mut v = [1u8; 32];
    let mut k = [0u8; 32];
    let mut m = [&v[..], &[0], private, &h1o].concat();
    k = hmac_sha256(&k, &m);
    crate::zeroize(&mut m);
    v = hmac_sha256(&k, &v);
    let mut m = [&v[..], &[1], private, &h1o].concat();
    k = hmac_sha256(&k, &m);
    crate::zeroize(&mut m);
    v = hmac_sha256(&k, &v);
    loop {
        v = hmac_sha256(&k, &v);
        let mut t = from_be(&v);
        let good = !is_zero(&t) && lt(&t, &N);
        crate::wipe(&mut t);
        if good {
            let out = v;
            crate::zeroize(&mut k);
            crate::zeroize(&mut v);
            crate::wipe_stack();
            return out;
        }
        let mut m = [&v[..], &[0]].concat();
        k = hmac_sha256(&k, &m);
        crate::zeroize(&mut m);
        v = hmac_sha256(&k, &v);
    }
}

/// ECDSA signature (r, s) of the SHA-256 hash `h` with the private scalar `private`
/// (FIPS 186-5 6.4.1; k from RFC 6979). None for a private key outside 1..n-1.
pub fn sign(private: &[u8; 32], h: &[u8; 32]) -> Option<([u8; 32], [u8; 32])> {
    let mut d = from_be(private);
    if is_zero(&d) || !lt(&d, &N) {
        crate::wipe(&mut d);
        return None;
    }
    let c = curve();
    let n = Mont::new(N);
    let z = reduce_n(&from_be(h));
    let mut kb = rfc6979_k(private, h);
    // the private scalar d and the nonce k (whoever learns k learns d) are wiped on every way
    // out, then the stack the ladder and the field steps used
    let wipe_all = |d: &mut L, k: &mut L, kb: &mut [u8; 32]| {
        crate::wipe(d);
        crate::wipe(k);
        crate::zeroize(kb);
        crate::wipe_stack();
    };
    loop {
        let mut k = from_be(&kb);
        let mut kg = c.mul_g(&k);
        let affine = c.affine(&kg);
        kg.wipe();
        let Some((x, mut y)) = affine else {
            wipe_all(&mut d, &mut k, &mut kb);
            return None;
        };
        crate::wipe(&mut y);
        let r = reduce_n(&x);
        if !is_zero(&r) {
            // s = k^-1 (z + r d) mod n, in Montgomery form; everything but r, z and s holds d or k
            let mut km = n.to(&k);
            let mut kinv = n.inv(&km);
            let mut dm = n.to(&d);
            let mut rd = n.mul(&n.to(&r), &dm);
            let mut sum = n.add(&n.to(&z), &rd);
            let s = n.from(&n.mul(&kinv, &sum));
            for v in [&mut km, &mut kinv, &mut dm, &mut rd, &mut sum] {
                crate::wipe(v);
            }
            if !is_zero(&s) {
                wipe_all(&mut d, &mut k, &mut kb);
                return Some((to_be(&r), to_be(&s)));
            }
        }
        crate::wipe(&mut k);
        // r or s of zero: astronomically unlikely; the next value of the RFC 6979 generator
        let next = hmac_sha256(&kb, b"phai-p256-retry");
        crate::zeroize(&mut kb);
        kb = next;
    }
}

/// A signature as TLS and X.509 carry it: DER SEQUENCE { INTEGER r, INTEGER s }.
pub fn der_signature(r: &[u8; 32], s: &[u8; 32]) -> Vec<u8> {
    fn int(v: &[u8]) -> Vec<u8> {
        let mut v: Vec<u8> = v.iter().copied().skip_while(|b| *b == 0).collect();
        if v.is_empty() || v[0] & 0x80 != 0 {
            v.insert(0, 0);
        }
        let mut out = vec![0x02, v.len() as u8];
        out.extend(v);
        out
    }
    let body = [int(r), int(s)].concat();
    let mut out = vec![0x30, body.len() as u8];
    out.extend(body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ecdsa, hex, Sha256};

    fn h32(s: &str) -> [u8; 32] {
        let v: Vec<u8> = (0..64).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect();
        v.try_into().unwrap()
    }

    #[test]
    fn rfc_6979_a_2_5_p256_sha256_sample() {
        let x = h32("C9AFA9D845BA75166B5C215767B1D6934E50C3DB36E89B127B8A622B120F6721");
        let pk = public_key(&x).unwrap();
        // RFC 6979 A.2.5: Ux, Uy
        assert_eq!(hex(&pk[1..33]), "60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6");
        assert_eq!(hex(&pk[33..]), "7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299");
        let h = Sha256::digest(b"sample");
        assert_eq!(hex(&rfc6979_k(&x, &h)), "a6e3c57dd01abe90086538398355dd4c3b17aa873382b0f24d6129493d8aad60");
        let (r, s) = sign(&x, &h).unwrap();
        assert_eq!(hex(&r), "efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716");
        assert_eq!(hex(&s), "f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8");
        // "test" too (A.2.5's second message)
        let h = Sha256::digest(b"test");
        let (r, s) = sign(&x, &h).unwrap();
        assert_eq!(hex(&r), "f1abb023518351cd71d881567b1ea663ed3efcf6c5132b354f28d3b0b7d38367");
        assert_eq!(hex(&s), "019f4113742a2b14bd25926b49c649155f267e60d3814b4c0cc84250e46f0083");
    }

    #[test]
    fn signatures_verify_with_the_variable_time_verifier() {
        let c = ecdsa::Curve::p256();
        let mut seed = [7u8; 32];
        for i in 0..8u8 {
            seed[0] = i;
            let x = Sha256::digest(&seed);
            let Some(pk) = public_key(&x) else { continue };
            // the same public key as ecdsa.rs computes
            assert_eq!(pk.to_vec(), c.public(&x));
            let h = Sha256::digest(&[i; 5]);
            let (r, s) = sign(&x, &h).unwrap();
            assert!(c.verify(&pk, &h, &r, &s));
            assert!(!c.verify(&pk, &Sha256::digest(b"other"), &r, &s));
        }
    }

    #[test]
    fn complete_formulas_handle_doubling_and_infinity() {
        let c = curve();
        let g = c.g();
        let two_g = c.add(&g, &g);
        let (x2, _) = c.affine(&two_g).unwrap();
        // 2G's x from SP 800-186's test vectors of P-256 (point doubling of the base point)
        assert_eq!(hex(&to_be(&x2)), "7cf27b188d034f7e8a52380304b51ac3c08969e277f21b35a60b48fc47669978");
        let back = c.add(&g, &c.infinity());
        assert_eq!(c.affine(&back).unwrap(), c.affine(&g).unwrap());
        // n * G is the point at infinity
        assert!(c.affine(&c.mul(&N, &g)).is_none());
    }

    #[test]
    fn keys_out_of_range_are_refused() {
        assert!(public_key(&[0; 32]).is_none());
        assert!(public_key(&to_be(&N)).is_none());
        assert!(sign(&[0xff; 32], &[1; 32]).is_none());
    }

    #[test]
    fn der_signatures_get_their_zero_bytes() {
        let mut r = [0u8; 32];
        r[0] = 0x80;
        let mut s = [0u8; 32];
        s[31] = 5;
        let d = der_signature(&r, &s);
        assert_eq!(&d[..5], &[0x30, 2 + 33 + 3, 0x02, 33, 0x00]);
        assert_eq!(&d[d.len() - 3..], &[0x02, 1, 5]);
        assert_eq!(ecdsa::der_signature(&d).map(|(a, b)| (a.len(), b.len())), Some((33, 1)));
    }
}
