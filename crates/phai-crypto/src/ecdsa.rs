//! ECDSA signature verification on the NIST curves P-256 and P-384 (FIPS 186-5 6.4.2, curves from
//! SP 800-186 3.2.1.3-4), points in Jacobian coordinates (a = -3: "dbl-2001-b", "add-2007-bl" of
//! the Explicit-Formulas Database), field and scalar arithmetic in Montgomery form. What most web
//! certificates and TLS 1.3's ecdsa_secp256r1_sha256 use. Also ECDH (SP 800-56A), TLS 1.3's
//! secp256r1 key share, which servers without X25519 (Office 365) ask for.
//!
//! The scalar multiplication here (`twin`) is not constant time: it is for verifying, where
//! every value is public. Whatever touches a private key (`public`, `shared`) goes through
//! p256.rs and p384.rs, in constant time.

use alloc::vec::Vec;
use crate::bignum::{cmp, from_be, is_zero, to_be, Limbs, Mont};

#[derive(Clone)]
pub struct Curve {
    pub name: &'static str,
    bytes: usize,
    p: Mont,
    n: Mont,
    b: Limbs,
    gx: Limbs,
    gy: Limbs,
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(0)).collect()
}

impl Curve {
    fn make(name: &'static str, bytes: usize, p: &str, n: &str, b: &str, gx: &str, gy: &str) -> Curve {
        let l = bytes / 4;
        let pm = Mont::new(from_be(&hex(p), l).unwrap_or_default());
        let nm = Mont::new(from_be(&hex(n), l).unwrap_or_default());
        let f = |s: &str| pm.to(&from_be(&hex(s), l).unwrap_or_default());
        Curve { name, bytes, b: f(b), gx: f(gx), gy: f(gy), p: pm, n: nm }
    }

    /// P-256: made once (its Montgomery constants cost more than a handshake's key share now)
    /// and copied for each caller.
    pub fn p256() -> Curve {
        #[cfg(any(feature = "std", test))]
        {
            static C: std::sync::LazyLock<Curve> = std::sync::LazyLock::new(Curve::make_p256);
            C.clone()
        }
        #[cfg(not(any(feature = "std", test)))]
        {
            Curve::make_p256()
        }
    }

    fn make_p256() -> Curve {
        Curve::make(
            "P-256",
            32,
            "ffffffff00000001000000000000000000000000ffffffffffffffffffffffff",
            "ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551",
            "5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b",
            "6b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296",
            "4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5",
        )
    }

    /// P-384, made once as P-256.
    pub fn p384() -> Curve {
        #[cfg(any(feature = "std", test))]
        {
            static C: std::sync::LazyLock<Curve> = std::sync::LazyLock::new(Curve::make_p384);
            C.clone()
        }
        #[cfg(not(any(feature = "std", test)))]
        {
            Curve::make_p384()
        }
    }

    fn make_p384() -> Curve {
        Curve::make(
            "P-384",
            48,
            "fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000ffffffff",
            "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973",
            "b3312fa7e23ee7e4988e056be3f82d19181d9c6efe8141120314088f5013875ac656398d8a2ed19d2a85c8edd3ec2aef",
            "aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a385502f25dbf55296c3a545e3872760ab7",
            "3617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c00a60b1ce1d7e819d7a431d7c90ea0e5f",
        )
    }

    /// y^2 = x^3 - 3x + b (Montgomery form in).
    fn on_curve(&self, x: &[u32], y: &[u32]) -> bool {
        let f = &self.p;
        let y2 = f.mul(y, y);
        let x3 = f.mul(&f.mul(x, x), x);
        let three_x = f.add(&f.add(x, x), x);
        let rhs = f.add(&f.sub(&x3, &three_x), &self.b);
        y2 == rhs
    }

    fn double(&self, (x, y, z): &(Limbs, Limbs, Limbs)) -> (Limbs, Limbs, Limbs) {
        let f = &self.p;
        if is_zero(z) || is_zero(y) {
            return (f.one(), f.one(), Limbs::zero(f.limbs()));
        }
        let delta = f.mul(z, z);
        let gamma = f.mul(y, y);
        let beta = f.mul(x, &gamma);
        let t = f.mul(&f.sub(x, &delta), &f.add(x, &delta));
        let alpha = f.add(&f.add(&t, &t), &t);
        let beta4 = f.add(&f.add(&beta, &beta), &f.add(&beta, &beta));
        let beta8 = f.add(&beta4, &beta4);
        let x3 = f.sub(&f.mul(&alpha, &alpha), &beta8);
        let yz = f.add(y, z);
        let z3 = f.sub(&f.sub(&f.mul(&yz, &yz), &gamma), &delta);
        let g2 = f.mul(&gamma, &gamma);
        let g4 = f.add(&g2, &g2);
        let g8 = f.add(&f.add(&g4, &g4), &f.add(&g4, &g4));
        let y3 = f.sub(&f.mul(&alpha, &f.sub(&beta4, &x3)), &g8);
        (x3, y3, z3)
    }

    fn add(&self, p1: &(Limbs, Limbs, Limbs), p2: &(Limbs, Limbs, Limbs)) -> (Limbs, Limbs, Limbs) {
        let f = &self.p;
        if is_zero(&p1.2) {
            return p2.clone();
        }
        if is_zero(&p2.2) {
            return p1.clone();
        }
        let (x1, y1, z1) = p1;
        let (x2, y2, z2) = p2;
        let z1z1 = f.mul(z1, z1);
        let z2z2 = f.mul(z2, z2);
        let u1 = f.mul(x1, &z2z2);
        let u2 = f.mul(x2, &z1z1);
        let s1 = f.mul(&f.mul(y1, z2), &z2z2);
        let s2 = f.mul(&f.mul(y2, z1), &z1z1);
        let h = f.sub(&u2, &u1);
        let rr = f.sub(&s2, &s1);
        if is_zero(&h) {
            return if is_zero(&rr) { self.double(p1) } else { (f.one(), f.one(), Limbs::zero(f.limbs())) };
        }
        let h2 = f.add(&h, &h);
        let i = f.mul(&h2, &h2);
        let j = f.mul(&h, &i);
        let r = f.add(&rr, &rr);
        let v = f.mul(&u1, &i);
        let x3 = f.sub(&f.sub(&f.mul(&r, &r), &j), &f.add(&v, &v));
        let s1j = f.mul(&s1, &j);
        let y3 = f.sub(&f.mul(&r, &f.sub(&v, &x3)), &f.add(&s1j, &s1j));
        let zz = f.add(z1, z2);
        let z3 = f.mul(&f.sub(&f.sub(&f.mul(&zz, &zz), &z1z1), &z2z2), &h);
        (x3, y3, z3)
    }

    /// u1 G + u2 Q (scalars big-endian), Shamir's trick. For ECDH one scalar is the secret: each
    /// accumulator, and each step's temporaries, wipe themselves when dropped ([`Limbs`]).
    fn twin(&self, u1: &[u8], q: &(Limbs, Limbs, Limbs), u2: &[u8]) -> (Limbs, Limbs, Limbs) {
        let f = &self.p;
        let g = (self.gx.clone(), self.gy.clone(), f.one());
        let gq = self.add(&g, q);
        let mut acc = (f.one(), f.one(), Limbs::zero(f.limbs()));
        for i in 0..u1.len() * 8 {
            let doubled = self.double(&acc);
            let b1 = (u1[i / 8] >> (7 - i % 8)) & 1;
            let b2 = (u2[i / 8] >> (7 - i % 8)) & 1;
            let plus = match (b1, b2) {
                (1, 1) => Some(&gq),
                (1, 0) => Some(&g),
                (0, 1) => Some(q),
                _ => None,
            };
            // the replaced accumulator (and `doubled`, when added to) are dropped, so wiped
            acc = match plus {
                Some(p) => self.add(&doubled, p),
                None => doubled,
            };
        }
        acc
    }

    /// A Jacobian point to affine (x, y) bytes; None at infinity (tests: `public_variable_time`).
    #[cfg(test)]
    fn affine(&self, (x, y, z): &(Limbs, Limbs, Limbs)) -> Option<(Vec<u8>, Vec<u8>)> {
        if is_zero(z) {
            return None;
        }
        let f = &self.p;
        // Z belongs to a point made from a secret in ECDH: these wipe themselves when dropped
        let zi = f.inv(z);
        let zi2 = f.mul(&zi, &zi);
        let zi3 = f.mul(&zi2, &zi);
        let (xm, ym) = (f.mul(x, &zi2), f.mul(y, &zi3));
        let (xa, ya) = (f.from(&xm), f.from(&ym));
        Some((to_be(&xa, self.bytes), to_be(&ya, self.bytes)))
    }

    /// A private key from random bytes (as many as the curve's size), when they make one: not 0
    /// and below n (SP 800-56A 5.6.1.2.2, "testing candidates"); otherwise draw again.
    pub fn secret(&self, random: &[u8]) -> Option<Vec<u8>> {
        // k wipes itself when dropped
        let k = from_be(random, self.bytes / 4).filter(|_| random.len() == self.bytes)?;
        let good = !is_zero(&k) && cmp(&k, &self.n.m) == core::cmp::Ordering::Less;
        good.then(|| random.to_vec())
    }

    /// The public key of `secret`: 04 || x || y (SEC 1 2.3.3, uncompressed), as TLS sends it.
    /// In constant time (p256.rs, p384.rs); empty for a secret outside 1..n-1 or of another length.
    pub fn public(&self, secret: &[u8]) -> Vec<u8> {
        match self.bytes {
            32 => secret.try_into().ok().and_then(crate::p256::public_key).map(|q| q.to_vec()),
            _ => secret.try_into().ok().and_then(crate::p384::public_key),
        }
        .unwrap_or_default()
    }

    /// The public key by the variable-time `twin`: for tests that check p384.rs against it.
    #[cfg(test)]
    pub(crate) fn public_variable_time(&self, secret: &[u8]) -> Vec<u8> {
        let g = (self.gx.clone(), self.gy.clone(), self.p.one());
        let zero = vec![0u8; secret.len()];
        let (x, y) = self.affine(&self.twin(secret, &g, &zero)).unwrap_or_default();
        [vec![4u8], x, y].concat()
    }

    /// ECDH (SP 800-56A 5.7.1.2): the x coordinate of secret x Q, Q the peer's public key (04 || x
    /// || y). None when Q is not a point of the curve (5.6.2.3.4), the secret is not one, or the
    /// result is infinity. In constant time (p256.rs, p384.rs).
    pub fn shared(&self, secret: &[u8], peer: &[u8]) -> Option<Vec<u8>> {
        match self.bytes {
            32 => crate::p256::shared(secret.try_into().ok()?, peer).map(|x| x.to_vec()),
            _ => crate::p384::shared(secret.try_into().ok()?, peer).map(|x| x.to_vec()),
        }
    }

    /// Verifies (r, s) over `hash` with the public point (uncompressed: 04 || x || y): on
    /// p256.rs's and p384.rs's 64-bit arithmetic with G's table (about 6 times faster than the
    /// `twin` below, which stays as the second opinion the tests compare against).
    pub fn verify(&self, public: &[u8], hash: &[u8], r: &[u8], s: &[u8]) -> bool {
        match self.bytes {
            32 => crate::p256::verify(public, hash, r, s),
            _ => crate::p384::verify(public, hash, r, s),
        }
    }

    /// The first verification, on `bignum` and Jacobian coordinates (Shamir's trick): kept as
    /// the reference `verify` is tested against.
    #[doc(hidden)]
    pub fn verify_reference(&self, public: &[u8], hash: &[u8], r: &[u8], s: &[u8]) -> bool {
        let l = self.bytes;
        if public.len() != 1 + 2 * l || public[0] != 4 {
            return false;
        }
        let limbs = l / 4;
        let (Some(qx), Some(qy), Some(r), Some(s)) = (from_be(&public[1..1 + l], limbs), from_be(&public[1 + l..], limbs), from_be(r, limbs), from_be(s, limbs)) else { return false };
        let n = &self.n;
        let lt = |a: &[u32], b: &[u32]| cmp(a, b) == core::cmp::Ordering::Less;
        if is_zero(&r) || is_zero(&s) || !lt(&r, &n.m) || !lt(&s, &n.m) || !lt(&qx, &self.p.m) || !lt(&qy, &self.p.m) {
            return false;
        }
        let (qx, qy) = (self.p.to(&qx), self.p.to(&qy));
        if !self.on_curve(&qx, &qy) {
            return false;
        }
        // e: the leftmost bits of the hash (6.4.1 step 2)
        let mut e_bytes = hash[..hash.len().min(l)].to_vec();
        while e_bytes.len() < l {
            e_bytes.insert(0, 0);
        }
        let e = n.reduce(&from_be(&e_bytes, limbs).unwrap_or_default());
        let w = n.inv(&n.to(&s));
        let u1 = n.from(&n.mul(&n.to(&e), &w));
        let u2 = n.from(&n.mul(&n.to(&r), &w));
        let q = (qx, qy, self.p.one());
        let (x, _, z) = self.twin(&to_be(&u1, l), &q, &to_be(&u2, l));
        if is_zero(&z) {
            return false;
        }
        let zi = self.p.inv(&z);
        let xa = self.p.from(&self.p.mul(&x, &self.p.mul(&zi, &zi)));
        n.reduce(&xa) == r
    }
}

/// An ECDSA signature in DER (SEQUENCE of two INTEGERs, SEC 1 C.5) to (r, s) bytes, as the
/// INTEGERs hold them (a leading 00 kept). Only DER is taken (X.690 10.1, 8.3.2): definite
/// lengths in their shortest form, the SEQUENCE exactly as long as the bytes, nothing after s,
/// INTEGERs non-empty, positive and without extra leading zeros. A lenient reader lets one
/// signature be written many ways (Wycheproof's ecdsa_*_test cases 8-62, 84, 128).
pub fn der_signature(der: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    /// A DER length at `p`: the length and where its contents start.
    fn length(der: &[u8], p: usize) -> Option<(usize, usize)> {
        match *der.get(p)? {
            n @ 0..=0x7f => Some((n as usize, p + 1)),
            // one length byte: only for 128..=255 (otherwise the short form is the shortest)
            0x81 => der.get(p + 1).filter(|&&n| n >= 0x80).map(|&n| (n as usize, p + 2)),
            // a signature's SEQUENCE is under 256 bytes for every curve here (P-521's: 139)
            _ => None,
        }
    }
    fn integer(der: &[u8], p: &mut usize) -> Option<Vec<u8>> {
        if *der.get(*p)? != 0x02 {
            return None;
        }
        let (len, start) = length(der, *p + 1)?;
        let v = der.get(start..start.checked_add(len)?)?;
        match v {
            [] => return None,
            [b, ..] if b & 0x80 != 0 => return None,
            [0, b, ..] if b & 0x80 == 0 => return None,
            _ => {}
        }
        *p = start + len;
        Some(v.to_vec())
    }
    if *der.first()? != 0x30 {
        return None;
    }
    let (len, mut p) = length(der, 1)?;
    if der.len() - p != len {
        return None;
    }
    let r = integer(der, &mut p)?;
    let s = integer(der, &mut p)?;
    (p == der.len()).then_some((r, s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_base_points_are_on_their_curves() {
        for c in [Curve::p256(), Curve::p384()] {
            assert!(c.on_curve(&c.gx, &c.gy), "{}", c.name);
            assert!(!c.on_curve(&c.gx, &c.gx), "{}", c.name);
        }
    }

    #[test]
    fn ecdh_matches_openssl() {
        let unhex = |s: &str| -> Vec<u8> { (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect() };
        let c = Curve::p256();
        let text = include_str!("../testdata/openssl-ecdh.txt");
        let mut seen = 0;
        for block in text.split("\n\n") {
            let get = |k: &str| block.lines().find_map(|l| l.strip_prefix(&format!("{k}="))).map(unhex);
            let (Some(secret), Some(peer), Some(public), Some(shared)) = (get("secret"), get("peer"), get("public"), get("shared")) else { continue };
            assert_eq!(c.secret(&secret), Some(secret.clone()));
            assert_eq!(c.public(&secret), public);
            assert_eq!(c.shared(&secret, &peer), Some(shared));
            // a changed byte of the peer's point is off the curve
            let mut bad = peer.clone();
            bad[40] ^= 1;
            assert_eq!(c.shared(&secret, &bad), None);
            seen += 1;
        }
        assert_eq!(seen, 2);
        // the two sides agree
        let (a, b) = (c.secret(&[0x11; 32]).unwrap(), c.secret(&[0x22; 32]).unwrap());
        assert_eq!(c.shared(&a, &c.public(&b)), c.shared(&b, &c.public(&a)));
        // 0 and n are not keys
        assert_eq!(c.secret(&[0; 32]), None);
        assert_eq!(c.secret(&to_be(&c.n.m, 32)), None);
    }

    /// The variable-time steps wipe what they make: thousands of numbers (every temporary of
    /// every double-and-add step), each one wiped as it is dropped ([`Limbs`]). ECDH with a
    /// private key goes through p256.rs/p384.rs, whose own wipes lib.rs's tests count.
    #[test]
    fn twin_wipes_its_numbers() {
        let c = Curve::p256();
        let zero = vec![0u8; 32];
        let g = (c.gx.clone(), c.gy.clone(), c.p.one());
        let before = crate::tests::WIPES.with(|n| n.get());
        let p = c.twin(&[0x11; 32], &g, &zero);
        let wipes = crate::tests::WIPES.with(|n| n.get()) - before;
        assert!(!is_zero(&p.2));
        // 256 doublings of about 20 numbers each, plus the additions
        assert!(wipes >= 256 * 20, "{wipes} wipes");
        assert!(c.shared(&[0x11; 32], &c.public(&[0x22; 32])).is_some());
    }

    #[test]
    fn n_times_g_is_infinity() {
        // the order of G: n G is the point at infinity, (n-1) G has G's x
        let c = Curve::p256();
        let n = to_be(&c.n.m, 32);
        let zero = vec![0u8; 32];
        let g = (c.gx.clone(), c.gy.clone(), c.p.one());
        let (_, _, z) = c.twin(&n, &g, &zero);
        assert!(is_zero(&z));
    }

    #[test]
    fn der_signatures_are_strict() {
        let ok = [0x30, 6, 0x02, 1, 0x05, 0x02, 1, 0x07];
        assert_eq!(der_signature(&ok), Some((vec![5], vec![7])));
        let padded = [0x30, 7, 0x02, 2, 0x00, 0x80, 0x02, 1, 0x07];
        assert_eq!(der_signature(&padded), Some((vec![0, 0x80], vec![7])), "00 before a high bit is needed");
        // INTEGER 0 is DER (X.690 8.3.2): ECDSA's verify refuses r or s of zero, not the reader
        assert_eq!(der_signature(&[0x30, 6, 0x02, 1, 0x00, 0x02, 1, 0x07]), Some((vec![0], vec![7])));
        let bad: [&[u8]; 8] = [
            &[0x30, 6, 0x02, 1, 0x05, 0x02, 1, 0x07, 0x00],       // a byte after the SEQUENCE
            &[0x30, 7, 0x02, 1, 0x05, 0x02, 1, 0x07, 0x00],       // the SEQUENCE's length takes it in
            &[0x30, 9, 0x02, 1, 0x05, 0x02, 1, 0x07],             // too long a SEQUENCE
            &[0x30, 0x81, 6, 0x02, 1, 0x05, 0x02, 1, 0x07],       // long form for a short length
            &[0x30, 7, 0x02, 2, 0x00, 0x05, 0x02, 1, 0x07],       // 00 not needed
            &[0x30, 6, 0x02, 1, 0x85, 0x02, 1, 0x07],             // negative
            &[0x30, 6, 0x02, 0, 0x02, 0x02, 2, 0x07, 0x07][..8], // empty INTEGER
            &[0x30, 6, 0x03, 1, 0x05, 0x02, 1, 0x07],             // not an INTEGER
        ];
        for (i, b) in bad.iter().enumerate() {
            assert_eq!(der_signature(b), None, "case {i}");
        }
        // P-521 sized: SEQUENCE length in the 81 form, INTEGERs of 66 bytes
        let int = |b: u8| [vec![0x02, 66, 0x01], vec![b; 65]].concat();
        let body = [int(1), int(2)].concat();
        let der = [vec![0x30, 0x81, body.len() as u8], body].concat();
        assert_eq!(der_signature(&der).map(|(r, s)| (r.len(), s.len())), Some((66, 66)));
    }
}
