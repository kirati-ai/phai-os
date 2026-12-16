//! ECDSA signing on P-256, in constant time, for a key that lives long: a server's certificate
//! key (HTTPS, ร7). FIPS 186-5 6.4.1 (signature generation) with the nonce of RFC 6979 3.2
//! (deterministic, HMAC-SHA-256), the curve of SP 800-186 3.2.1.3.
//!
//! Constant time means no branch and no memory index depends on a secret:
//! - the field and the scalar ring are Montgomery arithmetic on four 64-bit limbs whose final
//!   subtraction is chosen by a mask, not an `if`;
//! - points are added with the complete formulas of Renes, Costello and Batina, "Complete
//!   addition formulas for prime order elliptic curves" (2016), Algorithm 4 (a = -3): one
//!   formula for every pair of points, the point at infinity and doubling included, so there
//!   are no special cases to branch on;
//! - the scalar multiplication is a Montgomery ladder with masked swaps.
//!
//! Inversions use Fermat (x^(m-2)) with the public exponent m-2. (ecdsa.rs keeps the faster
//! variable-time code for verifying, where everything is public.)

use crate::mac::hmac_sha256;

type L = [u64; 4];

/// Montgomery arithmetic modulo an odd 256-bit number m, with R = 2^256.
#[derive(Clone, Copy)]
struct Mont {
    m: L,
    /// -m^-1 mod 2^64
    m0: u64,
    /// R^2 mod m
    r2: L,
}

fn from_be(b: &[u8; 32]) -> L {
    let mut l = [0u64; 4];
    for (i, item) in l.iter_mut().enumerate() {
        *item = u64::from_be_bytes(b[24 - 8 * i..32 - 8 * i].try_into().unwrap());
    }
    l
}

fn to_be(l: &L) -> [u8; 32] {
    let mut b = [0u8; 32];
    for i in 0..4 {
        b[24 - 8 * i..32 - 8 * i].copy_from_slice(&l[i].to_be_bytes());
    }
    b
}

/// a - b and the borrow (1 when a < b).
fn sub_raw(a: &L, b: &L) -> (L, u64) {
    let mut r = [0u64; 4];
    let mut borrow = 0u64;
    for i in 0..4 {
        let (d1, b1) = a[i].overflowing_sub(b[i]);
        let (d2, b2) = d1.overflowing_sub(borrow);
        r[i] = d2;
        borrow = (b1 | b2) as u64;
    }
    (r, borrow)
}

fn add_raw(a: &L, b: &L) -> (L, u64) {
    let mut r = [0u64; 4];
    let mut carry = 0u64;
    for i in 0..4 {
        let (s1, c1) = a[i].overflowing_add(b[i]);
        let (s2, c2) = s1.overflowing_add(carry);
        r[i] = s2;
        carry = (c1 | c2) as u64;
    }
    (r, carry)
}

/// `mask` all ones picks a, all zeros picks b.
fn select(mask: u64, a: &L, b: &L) -> L {
    [(a[0] & mask) | (b[0] & !mask), (a[1] & mask) | (b[1] & !mask), (a[2] & mask) | (b[2] & !mask), (a[3] & mask) | (b[3] & !mask)]
}

impl Mont {
    fn new(m: L) -> Mont {
        // m0 = -m^-1 mod 2^64 by Newton's iteration (m is public).
        let mut inv: u64 = 1;
        for _ in 0..6 {
            inv = inv.wrapping_mul(2u64.wrapping_sub(m[0].wrapping_mul(inv)));
        }
        let mut k = Mont { m, m0: inv.wrapping_neg(), r2: [0; 4] };
        // R^2 mod m: 1 doubled 512 times, reduced each time (public).
        let mut x: L = [1, 0, 0, 0];
        for _ in 0..512 {
            x = k.add(&x, &x);
        }
        k.r2 = x;
        k
    }

    fn add(&self, a: &L, b: &L) -> L {
        let (s, carry) = add_raw(a, b);
        let (d, borrow) = sub_raw(&s, &self.m);
        // keep s - m unless that borrowed without the sum having carried
        let keep_s = (borrow & !carry).wrapping_neg();
        select(keep_s, &s, &d)
    }

    fn sub(&self, a: &L, b: &L) -> L {
        let (d, borrow) = sub_raw(a, b);
        let (fixed, _) = add_raw(&d, &self.m);
        select(borrow.wrapping_neg(), &fixed, &d)
    }

    /// a * b * R^-1 mod m (CIOS: the coarsely integrated operand scanning method).
    fn mul(&self, a: &L, b: &L) -> L {
        let mut t = [0u64; 6];
        for &ai in a.iter() {
            let mut c: u128 = 0;
            for j in 0..4 {
                c += t[j] as u128 + ai as u128 * b[j] as u128;
                t[j] = c as u64;
                c >>= 64;
            }
            let s = t[4] as u128 + c;
            t[4] = s as u64;
            t[5] = (s >> 64) as u64;
            let q = t[0].wrapping_mul(self.m0);
            let mut c: u128 = (t[0] as u128 + q as u128 * self.m[0] as u128) >> 64;
            for j in 1..4 {
                c += t[j] as u128 + q as u128 * self.m[j] as u128;
                t[j - 1] = c as u64;
                c >>= 64;
            }
            let s = t[4] as u128 + c;
            t[3] = s as u64;
            t[4] = t[5] + (s >> 64) as u64;
        }
        let r = [t[0], t[1], t[2], t[3]];
        let (d, borrow) = sub_raw(&r, &self.m);
        let keep_r = (borrow & (t[4] == 0) as u64).wrapping_neg();
        select(keep_r, &r, &d)
    }

    fn to(&self, a: &L) -> L {
        self.mul(a, &self.r2)
    }

    fn from(&self, a: &L) -> L {
        self.mul(a, &[1, 0, 0, 0])
    }

    /// a^e with e public (square and multiply on e's bits).
    fn pow(&self, a: &L, e: &L) -> L {
        let mut r = self.to(&[1, 0, 0, 0]);
        for i in (0..256).rev() {
            r = self.mul(&r, &r);
            if (e[i / 64] >> (i % 64)) & 1 == 1 {
                r = self.mul(&r, a);
            }
        }
        r
    }

    fn inv(&self, a: &L) -> L {
        let (e, _) = sub_raw(&self.m, &[2, 0, 0, 0]);
        self.pow(a, &e)
    }
}

const P: L = [0xffff_ffff_ffff_ffff, 0x0000_0000_ffff_ffff, 0x0000_0000_0000_0000, 0xffff_ffff_0000_0001];
const N: L = [0xf3b9_cac2_fc63_2551, 0xbce6_faad_a717_9e84, 0xffff_ffff_ffff_ffff, 0xffff_ffff_0000_0000];
const B: L = [0x3bce_3c3e_27d2_604b, 0x651d_06b0_cc53_b0f6, 0xb3eb_bd55_7698_86bc, 0x5ac6_35d8_aa3a_93e7];
const GX: L = [0xf4a1_3945_d898_c296, 0x7703_7d81_2deb_33a0, 0xf8bc_e6e5_63a4_40f2, 0x6b17_d1f2_e12c_4247];
const GY: L = [0xcbb6_4068_37bf_51f5, 0x2bce_3357_6b31_5ece, 0x8ee7_eb4a_7c0f_9e16, 0x4fe3_42e2_fe1a_7f9b];

/// A point (X : Y : Z), homogeneous projective, coordinates in Montgomery form.
#[derive(Clone, Copy)]
struct Point {
    x: L,
    y: L,
    z: L,
}

struct Curve {
    f: Mont,
    b: L,
}

impl Curve {
    fn new() -> Curve {
        let f = Mont::new(P);
        let b = f.to(&B);
        Curve { f, b }
    }

    fn infinity(&self) -> Point {
        Point { x: [0; 4], y: self.f.to(&[1, 0, 0, 0]), z: [0; 4] }
    }

    fn g(&self) -> Point {
        Point { x: self.f.to(&GX), y: self.f.to(&GY), z: self.f.to(&[1, 0, 0, 0]) }
    }

    /// Renes-Costello-Batina 2016, Algorithm 4: complete addition for a = -3.
    fn add(&self, p: &Point, q: &Point) -> Point {
        let f = &self.f;
        let (x1, y1, z1, x2, y2, z2) = (&p.x, &p.y, &p.z, &q.x, &q.y, &q.z);
        let mut t0 = f.mul(x1, x2); // 1
        let mut t1 = f.mul(y1, y2); // 2
        let mut t2 = f.mul(z1, z2); // 3
        let mut t3 = f.add(x1, y1); // 4
        let mut t4 = f.add(x2, y2); // 5
        t3 = f.mul(&t3, &t4); // 6
        t4 = f.add(&t0, &t1); // 7
        t3 = f.sub(&t3, &t4); // 8
        t4 = f.add(y1, z1); // 9
        let mut x3 = f.add(y2, z2); // 10
        t4 = f.mul(&t4, &x3); // 11
        x3 = f.add(&t1, &t2); // 12
        t4 = f.sub(&t4, &x3); // 13
        x3 = f.add(x1, z1); // 14
        let mut y3 = f.add(x2, z2); // 15
        x3 = f.mul(&x3, &y3); // 16
        y3 = f.add(&t0, &t2); // 17
        y3 = f.sub(&x3, &y3); // 18
        let mut z3 = f.mul(&self.b, &t2); // 19
        x3 = f.sub(&y3, &z3); // 20
        z3 = f.add(&x3, &x3); // 21
        x3 = f.add(&x3, &z3); // 22
        z3 = f.sub(&t1, &x3); // 23
        x3 = f.add(&t1, &x3); // 24
        y3 = f.mul(&self.b, &y3); // 25
        t1 = f.add(&t2, &t2); // 26
        t2 = f.add(&t1, &t2); // 27
        y3 = f.sub(&y3, &t2); // 28
        y3 = f.sub(&y3, &t0); // 29
        t1 = f.add(&y3, &y3); // 30
        y3 = f.add(&t1, &y3); // 31
        t1 = f.add(&t0, &t0); // 32
        t0 = f.add(&t1, &t0); // 33
        t0 = f.sub(&t0, &t2); // 34
        t1 = f.mul(&t4, &y3); // 35
        t2 = f.mul(&t0, &y3); // 36
        y3 = f.mul(&x3, &z3); // 37
        y3 = f.add(&y3, &t2); // 38
        x3 = f.mul(&t3, &x3); // 39
        x3 = f.sub(&x3, &t1); // 40
        z3 = f.mul(&t4, &z3); // 41
        t1 = f.mul(&t3, &t0); // 42
        z3 = f.add(&z3, &t1); // 43
        Point { x: x3, y: y3, z: z3 }
    }

    /// k * P by a Montgomery ladder: the same additions whatever k's bits are.
    fn mul(&self, k: &L, p: &Point) -> Point {
        let mut r0 = self.infinity();
        let mut r1 = *p;
        for i in (0..256).rev() {
            let bit = (k[i / 64] >> (i % 64)) & 1;
            let m = bit.wrapping_neg();
            cswap(m, &mut r0, &mut r1);
            r1 = self.add(&r0, &r1);
            r0 = self.add(&r0, &r0);
            cswap(m, &mut r0, &mut r1);
        }
        r0
    }

    /// The affine x and y (normal form), or None for the point at infinity.
    fn affine(&self, p: &Point) -> Option<(L, L)> {
        let zi = self.f.inv(&p.z);
        let x = self.f.from(&self.f.mul(&p.x, &zi));
        let y = self.f.from(&self.f.mul(&p.y, &zi));
        (p.z != [0; 4]).then_some((x, y))
    }
}

fn cswap(mask: u64, a: &mut Point, b: &mut Point) {
    for (u, v) in [(&mut a.x, &mut b.x), (&mut a.y, &mut b.y), (&mut a.z, &mut b.z)] {
        for i in 0..4 {
            let t = (u[i] ^ v[i]) & mask;
            u[i] ^= t;
            v[i] ^= t;
        }
    }
}

fn lt(a: &L, b: &L) -> bool {
    sub_raw(a, b).1 == 1
}

fn is_zero(a: &L) -> bool {
    (a[0] | a[1] | a[2] | a[3]) == 0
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
    let d = from_be(private);
    if is_zero(&d) || !lt(&d, &N) || peer.len() != 65 || peer[0] != 4 {
        return None;
    }
    let qx = from_be(peer[1..33].try_into().ok()?);
    let qy = from_be(peer[33..65].try_into().ok()?);
    if !lt(&qx, &P) || !lt(&qy, &P) {
        return None;
    }
    let c = Curve::new();
    let f = &c.f;
    let (x, y) = (f.to(&qx), f.to(&qy));
    // y^2 = x^3 - 3x + b
    let x3 = f.mul(&f.mul(&x, &x), &x);
    let three_x = f.add(&f.add(&x, &x), &x);
    if f.mul(&y, &y) != f.add(&f.sub(&x3, &three_x), &c.b) {
        return None;
    }
    let q = Point { x, y, z: f.to(&[1, 0, 0, 0]) };
    c.affine(&c.mul(&d, &q)).map(|(x, _)| to_be(&x))
}

/// The public key (uncompressed SEC 1 point, 65 bytes) of a private scalar, or None for a
/// scalar outside 1..n-1.
pub fn public_key(private: &[u8; 32]) -> Option<[u8; 65]> {
    let d = from_be(private);
    if is_zero(&d) || !lt(&d, &N) {
        return None;
    }
    let c = Curve::new();
    let (x, y) = c.affine(&c.mul(&d, &c.g()))?;
    let mut out = [0u8; 65];
    out[0] = 4;
    out[1..33].copy_from_slice(&to_be(&x));
    out[33..].copy_from_slice(&to_be(&y));
    Some(out)
}

/// RFC 6979 3.2: the nonce k for the private key `x` and the message hash `h1` (SHA-256).
pub fn rfc6979_k(private: &[u8; 32], h1: &[u8; 32]) -> [u8; 32] {
    let h1o = to_be(&reduce_n(&from_be(h1))); // bits2octets
    let mut v = [1u8; 32];
    let mut k = [0u8; 32];
    k = hmac_sha256(&k, &[&v[..], &[0], private, &h1o].concat());
    v = hmac_sha256(&k, &v);
    k = hmac_sha256(&k, &[&v[..], &[1], private, &h1o].concat());
    v = hmac_sha256(&k, &v);
    loop {
        v = hmac_sha256(&k, &v);
        let t = from_be(&v);
        if !is_zero(&t) && lt(&t, &N) {
            return v;
        }
        k = hmac_sha256(&k, &[&v[..], &[0]].concat());
        v = hmac_sha256(&k, &v);
    }
}

/// ECDSA signature (r, s) of the SHA-256 hash `h` with the private scalar `private`
/// (FIPS 186-5 6.4.1; k from RFC 6979). None for a private key outside 1..n-1.
pub fn sign(private: &[u8; 32], h: &[u8; 32]) -> Option<([u8; 32], [u8; 32])> {
    let d = from_be(private);
    if is_zero(&d) || !lt(&d, &N) {
        return None;
    }
    let c = Curve::new();
    let n = Mont::new(N);
    let z = reduce_n(&from_be(h));
    let mut kb = rfc6979_k(private, h);
    loop {
        let k = from_be(&kb);
        let (x, _) = c.affine(&c.mul(&k, &c.g()))?;
        let r = reduce_n(&x);
        if !is_zero(&r) {
            // s = k^-1 (z + r d) mod n, in Montgomery form
            let km = n.to(&k);
            let rd = n.mul(&n.to(&r), &n.to(&d));
            let sum = n.add(&n.to(&z), &rd);
            let s = n.from(&n.mul(&n.inv(&km), &sum));
            if !is_zero(&s) {
                return Some((to_be(&r), to_be(&s)));
            }
        }
        // r or s of zero: astronomically unlikely; the next value of the RFC 6979 generator
        kb = hmac_sha256(&kb, b"phai-p256-retry");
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
        let c = Curve::new();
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
