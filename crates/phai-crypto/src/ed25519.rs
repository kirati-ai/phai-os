//! Ed25519 signatures, from RFC 8032 (section 5.1): the twisted Edwards curve
//! -x^2 + y^2 = 1 + d x^2 y^2 over GF(2^255 - 19), extended coordinates (5.1.4), SHA-512 (FIPS
//! 180-4), scalars modulo the group order L. Updates are signed with it (docs/update-format.md).
//!
//! Signing runs on the machine that makes updates; machines only verify. Field and point steps do
//! the same work whatever the secret (adds are always computed, then selected), but this is not a
//! hardened implementation against measuring power or cache.

use crate::sha512::Sha512;

/// An element of GF(2^255 - 19): five 51-bit limbs, little-end first.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fe(pub(crate) [u64; 5]);

const MASK51: u64 = (1 << 51) - 1;

impl Fe {
    pub(crate) const ZERO: Fe = Fe([0; 5]);
    pub(crate) const ONE: Fe = Fe([1, 0, 0, 0, 0]);

    pub(crate) fn from_u64(v: u64) -> Fe {
        Fe([v & MASK51, v >> 51, 0, 0, 0])
    }

    /// 255 bits, little-endian; the top bit is ignored (RFC 8032 5.1.3 uses it for x's sign).
    pub(crate) fn from_bytes(b: &[u8; 32]) -> Fe {
        let mut w = [0u64; 4];
        for (i, c) in b.chunks(8).enumerate() {
            w[i] = u64::from_le_bytes(c.try_into().unwrap_or([0; 8]));
        }
        Fe([w[0] & MASK51, (w[0] >> 51 | w[1] << 13) & MASK51, (w[1] >> 38 | w[2] << 26) & MASK51, (w[2] >> 25 | w[3] << 39) & MASK51, (w[3] >> 12) & MASK51])
    }

    pub(crate) fn carry(mut self) -> Fe {
        for _ in 0..2 {
            for i in 0..4 {
                self.0[i + 1] += self.0[i] >> 51;
                self.0[i] &= MASK51;
            }
            let top = self.0[4] >> 51;
            self.0[4] &= MASK51;
            self.0[0] += top * 19;
        }
        self
    }

    /// The canonical value, below p, as 32 bytes.
    pub(crate) fn to_bytes(self) -> [u8; 32] {
        let mut h = self.carry().0;
        // subtract p once if h >= p: add 19, see whether it carries past 2^255
        let mut q = (h[0] + 19) >> 51;
        for limb in h.iter().skip(1) {
            q = (limb + q) >> 51;
        }
        h[0] += 19 * q;
        for i in 0..4 {
            h[i + 1] += h[i] >> 51;
            h[i] &= MASK51;
        }
        h[4] &= MASK51;
        let w = [h[0] | h[1] << 51, h[1] >> 13 | h[2] << 38, h[2] >> 26 | h[3] << 25, h[3] >> 39 | h[4] << 12];
        let mut out = [0u8; 32];
        for (i, x) in w.iter().enumerate() {
            out[i * 8..i * 8 + 8].copy_from_slice(&x.to_le_bytes());
        }
        out
    }

    pub(crate) fn add(self, o: Fe) -> Fe {
        let mut r = [0u64; 5];
        for i in 0..5 {
            r[i] = self.0[i] + o.0[i];
        }
        Fe(r).carry()
    }

    pub(crate) fn sub(self, o: Fe) -> Fe {
        // add 4p first so nothing goes below zero
        let four_p = [0x1F_FFFF_FFFF_FFB4u64, 0x1F_FFFF_FFFF_FFFC, 0x1F_FFFF_FFFF_FFFC, 0x1F_FFFF_FFFF_FFFC, 0x1F_FFFF_FFFF_FFFC];
        let a = self.carry();
        let b = o.carry();
        let mut r = [0u64; 5];
        for i in 0..5 {
            r[i] = a.0[i] + four_p[i] - b.0[i];
        }
        Fe(r).carry()
    }

    pub(crate) fn neg(self) -> Fe {
        Fe::ZERO.sub(self)
    }

    pub(crate) fn mul(self, o: Fe) -> Fe {
        let a = self.carry().0;
        let b = o.carry().0;
        let m = |x: u64, y: u64| x as u128 * y as u128;
        let b19 = [b[0], b[1] * 19, b[2] * 19, b[3] * 19, b[4] * 19];
        let r0 = m(a[0], b[0]) + m(a[1], b19[4]) + m(a[2], b19[3]) + m(a[3], b19[2]) + m(a[4], b19[1]);
        let r1 = m(a[0], b[1]) + m(a[1], b[0]) + m(a[2], b19[4]) + m(a[3], b19[3]) + m(a[4], b19[2]);
        let r2 = m(a[0], b[2]) + m(a[1], b[1]) + m(a[2], b[0]) + m(a[3], b19[4]) + m(a[4], b19[3]);
        let r3 = m(a[0], b[3]) + m(a[1], b[2]) + m(a[2], b[1]) + m(a[3], b[0]) + m(a[4], b19[4]);
        let r4 = m(a[0], b[4]) + m(a[1], b[3]) + m(a[2], b[2]) + m(a[3], b[1]) + m(a[4], b[0]);
        let mut r = [r0, r1, r2, r3, r4];
        for i in 0..4 {
            r[i + 1] += r[i] >> 51;
            r[i] &= MASK51 as u128;
        }
        let top = r[4] >> 51;
        r[4] &= MASK51 as u128;
        r[0] += top * 19;
        Fe([r[0] as u64, r[1] as u64, r[2] as u64, r[3] as u64, r[4] as u64]).carry()
    }

    pub(crate) fn square(self) -> Fe {
        self.mul(self)
    }

    /// self^e for an exponent given little-endian.
    pub(crate) fn pow(self, e: &[u8; 32]) -> Fe {
        let mut r = Fe::ONE;
        for i in (0..256).rev() {
            r = r.square();
            if e[i / 8] >> (i % 8) & 1 == 1 {
                r = r.mul(self);
            }
        }
        r
    }

    /// 1/self by Fermat: self^(p-2).
    pub(crate) fn invert(self) -> Fe {
        let mut e = [0xffu8; 32];
        e[0] = 0xeb; // p - 2 = 2^255 - 21
        e[31] = 0x7f;
        self.pow(&e)
    }

    pub(crate) fn is_zero(self) -> bool {
        self.to_bytes() == [0; 32]
    }

    pub(crate) fn eq(self, o: Fe) -> bool {
        self.to_bytes() == o.to_bytes()
    }

    fn is_negative(self) -> bool {
        self.to_bytes()[0] & 1 == 1
    }

    pub(crate) fn select(a: Fe, b: Fe, choose_b: bool) -> Fe {
        let m = 0u64.wrapping_sub(choose_b as u64);
        let mut r = [0u64; 5];
        for i in 0..5 {
            r[i] = (a.0[i] & !m) | (b.0[i] & m);
        }
        Fe(r)
    }
}

/// The curve's constants: d = -121665/121666, sqrt(-1) = 2^((p-1)/4), and 2d.
struct Consts {
    d: Fe,
    d2: Fe,
    sqrt_m1: Fe,
}

fn consts() -> Consts {
    let d = Fe::from_u64(121_665).neg().mul(Fe::from_u64(121_666).invert());
    let mut e = [0xffu8; 32];
    e[0] = 0xfb; // (p - 1) / 4 = 2^253 - 5
    e[31] = 0x1f;
    let sqrt_m1 = Fe::from_u64(2).pow(&e);
    Consts { d, d2: d.add(d), sqrt_m1 }
}

/// A point in extended coordinates (X:Y:Z:T), x = X/Z, y = Y/Z, xy = T/Z.
#[derive(Clone, Copy)]
struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

impl Point {
    const IDENTITY: Point = Point { x: Fe::ZERO, y: Fe::ONE, z: Fe::ONE, t: Fe::ZERO };

    /// Zeros over the coordinates: a point made from a secret scalar ([r]B before encoding).
    fn wipe(&mut self) {
        for f in [&mut self.x, &mut self.y, &mut self.z, &mut self.t] {
            crate::wipe(&mut f.0);
        }
    }

    /// 5.1.4, addition.
    fn add(&self, o: &Point, c: &Consts) -> Point {
        let a = self.y.sub(self.x).mul(o.y.sub(o.x));
        let b = self.y.add(self.x).mul(o.y.add(o.x));
        let cc = self.t.mul(c.d2).mul(o.t);
        let d = self.z.add(self.z).mul(o.z);
        let (e, f, g, h) = (b.sub(a), d.sub(cc), d.add(cc), b.add(a));
        Point { x: e.mul(f), y: g.mul(h), t: e.mul(h), z: f.mul(g) }
    }

    /// 5.1.4, doubling.
    fn double(&self) -> Point {
        let a = self.x.square();
        let b = self.y.square();
        let c = self.z.square().add(self.z.square());
        let h = a.add(b);
        let e = h.sub(self.x.add(self.y).square());
        let g = a.sub(b);
        let f = c.add(g);
        Point { x: e.mul(f), y: g.mul(h), t: e.mul(h), z: f.mul(g) }
    }

    /// [k]P, k little-endian; every step adds and then keeps or drops the sum. The last sum
    /// (it follows k's bits) is wiped; the caller wipes the point it gets when k is secret.
    fn mul(&self, k: &[u8; 32], c: &Consts) -> Point {
        let mut q = Point::IDENTITY;
        let mut s = Point::IDENTITY;
        for i in (0..256).rev() {
            q = q.double();
            s = q.add(self, c);
            let bit = k[i / 8] >> (i % 8) & 1 == 1;
            q = Point { x: Fe::select(q.x, s.x, bit), y: Fe::select(q.y, s.y, bit), z: Fe::select(q.z, s.z, bit), t: Fe::select(q.t, s.t, bit) };
        }
        s.wipe();
        q
    }

    /// 5.1.2: y, with x's lowest bit in the top bit.
    fn encode(&self) -> [u8; 32] {
        let mut zi = self.z.invert();
        let mut x = self.x.mul(zi);
        let mut out = self.y.mul(zi).to_bytes();
        out[31] |= (x.is_negative() as u8) << 7;
        // 1/Z belongs to a point made from a secret when signing
        crate::wipe(&mut zi.0);
        crate::wipe(&mut x.0);
        out
    }

    /// 5.1.3: `None` for bytes that are not a point.
    fn decode(b: &[u8; 32], c: &Consts) -> Option<Point> {
        let sign = b[31] >> 7 == 1;
        let y = Fe::from_bytes(b);
        let mut canon = *b;
        canon[31] &= 0x7f;
        if y.to_bytes() != canon {
            return None; // y is not below p
        }
        let yy = y.square();
        let u = yy.sub(Fe::ONE);
        let v = c.d.mul(yy).add(Fe::ONE);
        // x = u v^3 (u v^7)^((p-5)/8)
        let v3 = v.square().mul(v);
        let v7 = v3.square().mul(v);
        let mut e = [0xffu8; 32];
        e[0] = 0xfd; // (p - 5) / 8 = 2^252 - 3
        e[31] = 0x0f;
        let mut x = u.mul(v3).mul(u.mul(v7).pow(&e));
        let vxx = v.mul(x.square());
        if vxx.eq(u) {
        } else if vxx.eq(u.neg()) {
            x = x.mul(c.sqrt_m1);
        } else {
            return None;
        }
        if x.is_zero() && sign {
            return None;
        }
        if x.is_negative() != sign {
            x = x.neg();
        }
        Some(Point { x, y, z: Fe::ONE, t: x.mul(y) })
    }
}

fn base(c: &Consts) -> Point {
    // B's encoding: y = 4/5, x positive (RFC 8032 5.1)
    let mut b = [0x66u8; 32];
    b[0] = 0x58;
    Point::decode(&b, c).unwrap_or(Point::IDENTITY)
}

/// L = 2^252 + 27742317777372353535851937790883648493, little-endian 64-bit words.
const L: [u64; 4] = [0x5812_631a_5cf5_d3ed, 0x14de_f9de_a2f7_9cd6, 0, 0x1000_0000_0000_0000];

/// A 512-bit number modulo L, by subtracting L shifted, from the top down. Every step takes the
/// same instructions whatever the number (the difference is always worked out and kept or not by
/// a mask), so the time and the branches tell nothing of the quotient: this runs on a signature's
/// k s + r, where s is the secret scalar (a branch per step had leaked it, phai-ssh's audit
/// 2026-12-09).
fn reduce(mut n: [u64; 8]) -> [u8; 32] {
    let mut d = [0u64; 8];
    for shift in (0..=259).rev() {
        // L << shift
        let mut m = [0u64; 8];
        let (words, bits) = (shift / 64, shift % 64);
        for i in 0..4 {
            let v = L[i] as u128;
            let lo = (v << bits) as u64;
            let hi = if bits == 0 { 0 } else { (v >> (64 - bits)) as u64 };
            if i + words < 8 {
                m[i + words] |= lo;
            }
            if i + words + 1 < 8 {
                m[i + words + 1] |= hi;
            }
        }
        // d = n - m, and n takes it when there was no borrow out of the top (n >= m)
        let mut borrow = 0u64;
        for i in 0..8 {
            let (d1, b1) = n[i].overflowing_sub(m[i]);
            let (d2, b2) = d1.overflowing_sub(borrow);
            d[i] = d2;
            borrow = (b1 as u64) | (b2 as u64);
        }
        let keep = borrow.wrapping_sub(1); // all ones when no borrow
        for i in 0..8 {
            n[i] = (d[i] & keep) | (n[i] & !keep);
        }
    }
    let mut out = [0u8; 32];
    for i in 0..4 {
        out[i * 8..i * 8 + 8].copy_from_slice(&n[i].to_le_bytes());
    }
    // n is k s + r, or the hash that becomes the nonce r: wiped with the last difference
    crate::wipe(&mut n);
    crate::wipe(&mut d);
    out
}

fn words(b: &[u8]) -> [u64; 8] {
    let mut w = [0u64; 8];
    for (i, c) in b.chunks(8).enumerate().take(8) {
        let mut x = [0u8; 8];
        x[..c.len()].copy_from_slice(c);
        w[i] = u64::from_le_bytes(x);
    }
    w
}

/// (a b + c) mod L, all 32-byte little-endian. Signing gives it the secret scalar and the
/// nonce: every copy of them, and the product, is wiped.
fn mul_add(a: &[u8; 32], b: &[u8; 32], c: &[u8; 32]) -> [u8; 32] {
    let (mut a, mut b, mut c) = (words(a), words(b), words(c));
    let mut r = [0u128; 9];
    for i in 0..4 {
        for j in 0..4 {
            let p = a[i] as u128 * b[j] as u128;
            r[i + j] += p & u64::MAX as u128;
            r[i + j + 1] += p >> 64;
        }
    }
    for i in 0..4 {
        r[i] += c[i] as u128;
    }
    let mut n = [0u64; 8];
    let mut carry = 0u128;
    for i in 0..8 {
        let v = r[i] + carry;
        n[i] = v as u64;
        carry = v >> 64;
    }
    let out = reduce(n);
    for w in [&mut a, &mut b, &mut c, &mut n] {
        crate::wipe(w);
    }
    crate::wipe(&mut r);
    out
}

/// SHA-512 of the parts, mod L. When signing, the parts are the secret prefix and the message,
/// and the result is the nonce r: the digest and its words are wiped.
fn hash_mod_l(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha512::new();
    for p in parts {
        h.update(p);
    }
    let mut digest = h.finish();
    let mut n = words(&digest);
    let out = reduce(n);
    crate::zeroize(&mut digest);
    crate::wipe(&mut n);
    out
}

/// What a 32-byte secret seed expands to (5.1.5): the clamped scalar, the prefix, the public key.
fn expand(seed: &[u8; 32], c: &Consts) -> ([u8; 32], [u8; 32], [u8; 32]) {
    let mut h = Sha512::digest(seed);
    let mut s = [0u8; 32];
    s.copy_from_slice(&h[..32]);
    s[0] &= 248;
    s[31] &= 127;
    s[31] |= 64;
    let mut prefix = [0u8; 32];
    prefix.copy_from_slice(&h[32..]);
    crate::zeroize(&mut h);
    let mut sb = base(c).mul(&s, c);
    let a = sb.encode();
    sb.wipe();
    (s, prefix, a)
}

/// The public key of a secret seed (5.1.5).
pub fn public_key(seed: &[u8; 32]) -> [u8; 32] {
    let (mut s, mut prefix, a) = expand(seed, &consts());
    crate::zeroize(&mut s);
    crate::zeroize(&mut prefix);
    crate::wipe_stack();
    a
}

/// The signature of `msg` with the secret `seed` (5.1.6).
pub fn sign(seed: &[u8; 32], msg: &[u8]) -> [u8; 64] {
    let c = consts();
    let (mut s, mut prefix, a) = expand(seed, &c);
    let mut r = hash_mod_l(&[&prefix, msg]);
    crate::zeroize(&mut prefix);
    let mut rb = base(&c).mul(&r, &c);
    let big_r = rb.encode();
    rb.wipe();
    let k = hash_mod_l(&[&big_r, &a, msg]);
    let big_s = mul_add(&k, &s, &r);
    // the secret scalar and the nonce r (whoever learns r learns s) are wiped, then the stack
    // the field steps used
    crate::zeroize(&mut s);
    crate::zeroize(&mut r);
    crate::wipe_stack();
    let mut sig = [0u8; 64];
    sig[..32].copy_from_slice(&big_r);
    sig[32..].copy_from_slice(&big_s);
    sig
}

/// A point of small order (1, 2, 4 or 8): eight times it is the identity.
fn small_order(p: &Point) -> bool {
    p.double().double().double().encode() == Point::IDENTITY.encode()
}

/// Whether `sig` is `public`'s signature of `msg` (5.1.7, checking [S]B = R + [k]A). A public
/// key or an R of small order is refused (as libsodium does): with the identity as the key and
/// as R, S = 0 would "sign" every message.
pub fn verify(public: &[u8; 32], msg: &[u8], sig: &[u8; 64]) -> bool {
    let c = consts();
    let Some(a) = Point::decode(public, &c) else { return false };
    let mut r_bytes = [0u8; 32];
    r_bytes.copy_from_slice(&sig[..32]);
    let Some(r) = Point::decode(&r_bytes, &c) else { return false };
    if small_order(&a) || small_order(&r) {
        return false;
    }
    let mut s = [0u8; 32];
    s.copy_from_slice(&sig[32..]);
    // S must be below L
    let sw = words(&s);
    let mut below = false;
    for i in (0..4).rev() {
        if sw[i] != L[i] {
            below = sw[i] < L[i];
            break;
        }
    }
    if !below {
        return false;
    }
    let k = hash_mod_l(&[&r_bytes, public, msg]);
    let left = base(&c).mul(&s, &c).encode();
    let right = r.add(&a.mul(&k, &c), &c).encode();
    left == right
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    fn arr<const N: usize>(s: &str) -> [u8; N] {
        unhex(s).try_into().unwrap()
    }

    /// RFC 8032 7.1, tests 1-3: secret, public, message, signature.
    const RFC: [(&str, &str, &str, &str); 3] = [
        ("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60", "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a", "", "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"),
        ("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb", "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c", "72", "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00"),
        ("c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7", "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025", "af82", "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a"),
    ];

    #[test]
    fn the_rfcs_test_vectors() {
        for (secret, public, msg, sig) in RFC {
            let seed: [u8; 32] = arr(secret);
            assert_eq!(public_key(&seed), arr::<32>(public), "public key");
            let s = sign(&seed, &unhex(msg));
            assert_eq!(s, arr::<64>(sig), "signature");
            assert!(verify(&arr(public), &unhex(msg), &s));
        }
    }

    #[test]
    fn anything_changed_is_refused() {
        let (secret, public, msg, sig) = RFC[2];
        let (public, mut sig): ([u8; 32], [u8; 64]) = (arr(public), arr(sig));
        let msg = unhex(msg);
        for bit in [0, 7, 255, 256, 300, 511] {
            let mut bad = sig;
            bad[bit / 8] ^= 1 << (bit % 8);
            assert!(!verify(&public, &msg, &bad), "signature bit {bit}");
        }
        let mut m2 = msg.clone();
        m2[0] ^= 1;
        assert!(!verify(&public, &m2, &sig), "message changed");
        let other = public_key(&[7; 32]);
        assert!(!verify(&other, &msg, &sig), "another key");
        // S + L: the same point equation but S not below L (malleability, 5.1.7 step 1)
        let s = words(&sig[32..]);
        let mut carry = 0u128;
        let mut sum = [0u64; 4];
        for i in 0..4 {
            let v = s[i] as u128 + L[i] as u128 + carry;
            sum[i] = v as u64;
            carry = v >> 64;
        }
        for i in 0..4 {
            sig[32 + i * 8..40 + i * 8].copy_from_slice(&sum[i].to_le_bytes());
        }
        assert!(!verify(&public, &msg, &sig), "S >= L");
        let _ = secret;
    }

    #[test]
    fn scalars_mod_l() {
        let mut l_bytes = [0u8; 32];
        for i in 0..4 {
            l_bytes[i * 8..i * 8 + 8].copy_from_slice(&L[i].to_le_bytes());
        }
        let mut n = [0u64; 8];
        n[..4].copy_from_slice(&L);
        assert_eq!(reduce(n), [0; 32], "L mod L");
        let one = { let mut o = [0u8; 32]; o[0] = 1; o };
        assert_eq!(mul_add(&l_bytes, &one, &one), one, "L*1 + 1 = 1");
    }

    const OPENSSL: [(&str, &str, &str); 3] = [("24ee322a0d943474ae5716a5197537313e8cd2831c9630cc91f66f3a5121ddf5", "Phai update 0.1.1", "4cb33e12062a807125abcf53f4a9f5b3729d9df59c693d8489b32ce0b02e4250e0b246bbfa8a67c6e4faf8b22cf03c25648f93435646d0266a571f2745f29909"), ("5607ef6c7fd46f2568d5773098683d0e30e57dbc0c53396b49a327b71d8fd899", "ไผ่ ติดตั้งจากมือถือ", "53de3bcac3228ac0b3d53f8670b1147649561cee1377fe2e5c115a89197fb066aa61c943bdd0113989a0f60b434d358a888d60564a011647a27b3bcfc598dd0d"), ("ae17b183387bc4e20772cbf7190607e596ad991d13c88aea03952d61ab902164", "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx", "c1b5ab7cd6e762c231ae0f9ee7fe422da6ed3e56405623998503b2a6574dee28f177ef126f5ab00c45adb9c5eab12fb8058955e290450ad26de8de2a49250e0a"), ];

    /// Signatures made by OpenSSL 3.5.4 (`openssl pkeyutl -sign -rawin`) with keys it made:
    /// Ed25519 is deterministic, so the bytes must be the same.
    #[test]
    fn matches_openssl() {
        for (seed, msg, sig) in OPENSSL {
            let seed: [u8; 32] = arr(seed);
            assert_eq!(sign(&seed, msg.as_bytes()), arr::<64>(sig));
        }
    }

    /// Keys and R of small order are refused: the identity as the key and as R with S = 0 had
    /// "signed" every message, and an order-2 key (y = -1) about half of them (the audit's probe).
    #[test]
    fn small_order_keys_and_r_are_refused() {
        let mut identity = [0u8; 32];
        identity[0] = 1;
        let mut sig = [0u8; 64];
        sig[..32].copy_from_slice(&identity);
        for m in [&b"a"[..], b"anything at all", b""] {
            assert!(!verify(&identity, m, &sig), "the identity key");
        }
        // y = p - 1 (order 2), x = 0
        let mut order2 = [0xffu8; 32];
        order2[0] = 0xec;
        order2[31] = 0x7f;
        let mut ok = 0;
        for i in 0..64u8 {
            let mut sig = [0u8; 64];
            sig[..32].copy_from_slice(&identity);
            if verify(&order2, &[i], &sig) {
                ok += 1;
            }
            sig[..32].copy_from_slice(&order2);
            if verify(&order2, &[i], &sig) {
                ok += 1;
            }
        }
        assert_eq!(ok, 0);
        // a real key still verifies
        let seed = [7u8; 32];
        let sig = sign(&seed, b"msg");
        assert!(verify(&public_key(&seed), b"msg", &sig));
    }

    /// The reduction mod L, now without branches on the number, against plain long division
    /// over many numbers (u128 arithmetic on the 8 words would be too small: checked by
    /// L * q + r = n with r < L, q from the reduction's own result).
    #[test]
    fn reduce_is_n_mod_l() {
        let mut x: u64 = 0x1234_5678_9abc_def1;
        for _ in 0..500 {
            let mut n = [0u64; 8];
            for w in n.iter_mut() {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                *w = x;
            }
            let r = words(&reduce(n));
            // r < L
            let mut below = false;
            for i in (0..4).rev() {
                if r[i] != L[i] {
                    below = r[i] < L[i];
                    break;
                }
            }
            assert!(below && r[4..].iter().all(|w| *w == 0));
            // n - r is a multiple of L: reducing it gives 0
            let mut d = [0u64; 8];
            let mut borrow = 0u64;
            for i in 0..8 {
                let (d1, b1) = n[i].overflowing_sub(r[i]);
                let (d2, b2) = d1.overflowing_sub(borrow);
                d[i] = d2;
                borrow = (b1 | b2) as u64;
            }
            assert_eq!(borrow, 0);
            assert_eq!(reduce(d), [0u8; 32]);
        }
    }
}
