//! Whole numbers of fixed size modulo an odd number, in Montgomery form (P. Montgomery, "Modular
//! multiplication without trial division", 1985; the CIOS loop of Koc, Acar and Kaliski, 1996):
//! the arithmetic under RSA (RFC 8017) and the NIST curves (FIPS 186-5). `mul`, `pow`, `add`,
//! `sub` are not constant-time: for public values (verification). Secrets go through `mul_ct`
//! and `pow_secret` (the same steps whatever the bits): RSA's private side (rsa.rs) raises to
//! its secret exponent with them, and blinds the base, so the time follows neither d nor the
//! message. Every number ([`Limbs`]) wipes its buffer when it is dropped.

use alloc::{vec, vec::Vec};
use core::cmp::Ordering;

/// A number as 32-bit limbs, least significant first. Its whole allocation (the spare capacity
/// too) is wiped when it is dropped: ECDH's steps work on values made from a private key, and
/// each step's temporaries are freed at once. Its length is fixed when it is made (no `push`, no
/// growth), so the buffer never moves and leaves no copy behind; a clone is a new `Limbs` that
/// wipes itself in turn. It reads and writes as a `[u32]`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Limbs(Vec<u32>);

impl Limbs {
    /// `n` zero limbs.
    pub fn zero(n: usize) -> Limbs {
        Limbs(vec![0; n])
    }

    /// A copy of `l`, in a buffer of exactly its size.
    pub fn from_slice(l: &[u32]) -> Limbs {
        Limbs(l.to_vec())
    }

    /// Zeros over the whole allocation: filled to its capacity first (never past it, so no new
    /// buffer), which reaches limbs a shortening left beyond the length, then one volatile wipe.
    fn burn(&mut self) {
        let cap = self.0.capacity();
        self.0.resize(cap, 0);
        crate::wipe(&mut self.0);
    }
}

impl Drop for Limbs {
    fn drop(&mut self) {
        self.burn();
    }
}

impl core::ops::Deref for Limbs {
    type Target = [u32];
    fn deref(&self) -> &[u32] {
        &self.0
    }
}

impl core::ops::DerefMut for Limbs {
    fn deref_mut(&mut self) -> &mut [u32] {
        &mut self.0
    }
}

/// The limbs are not printed: they may be made from a secret.
impl core::fmt::Debug for Limbs {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Limbs({} limbs)", self.0.len())
    }
}

/// Big-endian bytes to `n` limbs (extra high bytes must be zero; None if not).
pub fn from_be(b: &[u8], n: usize) -> Option<Limbs> {
    let b = &b[b.iter().position(|&x| x != 0).unwrap_or(b.len())..];
    if b.len() > n * 4 {
        return None;
    }
    let mut l = Limbs::zero(n);
    for (i, &byte) in b.iter().rev().enumerate() {
        l[i / 4] |= (byte as u32) << (8 * (i % 4));
    }
    Some(l)
}

/// `n` limbs to `len` big-endian bytes.
pub fn to_be(l: &[u32], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    for i in 0..len {
        let limb = i / 4;
        if limb < l.len() {
            out[len - 1 - i] = (l[limb] >> (8 * (i % 4))) as u8;
        }
    }
    out
}

pub fn cmp(a: &[u32], b: &[u32]) -> Ordering {
    for i in (0..a.len().max(b.len())).rev() {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x.cmp(&y);
        }
    }
    Ordering::Equal
}

pub fn is_zero(a: &[u32]) -> bool {
    a.iter().all(|&x| x == 0)
}

// ---- for RSA's private side (rsa.rs PrivateKey), from phai-os's bignum.rs (2026-12-14) ----------

/// a * b, as many limbs as both together (schoolbook).
pub fn mul(a: &[u32], b: &[u32]) -> Limbs {
    let mut r = Limbs::zero(a.len() + b.len());
    for (i, &x) in a.iter().enumerate() {
        let mut c = 0u64;
        for (j, &y) in b.iter().enumerate() {
            let s = r[i + j] as u64 + x as u64 * y as u64 + c;
            r[i + j] = s as u32;
            c = s >> 32;
        }
        r[i + b.len()] = c as u32;
    }
    r
}

/// a * s, one limb longer.
pub fn mul_small(a: &[u32], s: u32) -> Limbs {
    let mut r = Limbs::zero(a.len() + 1);
    let mut c = 0u64;
    for (i, &x) in a.iter().enumerate() {
        let t = x as u64 * s as u64 + c;
        r[i] = t as u32;
        c = t >> 32;
    }
    r[a.len()] = c as u32;
    r
}

/// a / s and a mod s (s > 0).
pub fn div_small(a: &[u32], s: u32) -> (Limbs, u32) {
    let mut q = Limbs::zero(a.len());
    let mut rem = 0u64;
    for i in (0..a.len()).rev() {
        let cur = (rem << 32) | a[i] as u64;
        q[i] = (cur / s as u64) as u32;
        rem = cur % s as u64;
    }
    (q, rem as u32)
}

/// The number of bits in a (0 for zero).
pub fn bits(a: &[u32]) -> usize {
    match a.iter().rposition(|&x| x != 0) {
        Some(i) => 32 * i + 32 - a[i].leading_zeros() as usize,
        None => 0,
    }
}

/// a without its high zero limbs, at least one.
pub fn trim(a: &[u32]) -> Limbs {
    let n = a.iter().rposition(|&x| x != 0).map_or(1, |i| i + 1);
    Limbs::from_slice(&a[..n])
}

/// a - b in place (a >= b); the borrow out.
pub fn sub_in(a: &mut [u32], b: &[u32]) -> u32 {
    let mut borrow = 0i64;
    for i in 0..a.len() {
        let d = a[i] as i64 - b.get(i).copied().unwrap_or(0) as i64 - borrow;
        a[i] = d as u32;
        borrow = (d < 0) as i64;
    }
    borrow as u32
}

/// a + b in place; the carry out.
pub fn add_in(a: &mut [u32], b: &[u32]) -> u32 {
    let mut carry = 0u64;
    for i in 0..a.len() {
        let s = a[i] as u64 + b.get(i).copied().unwrap_or(0) as u64 + carry;
        a[i] = s as u32;
        carry = s >> 32;
    }
    carry as u32
}

/// Arithmetic modulo an odd `m`.
#[derive(Clone, Debug)]
pub struct Mont {
    pub m: Limbs,
    n: usize,
    /// -m^-1 mod 2^32
    m0: u32,
    /// R^2 mod m, R = 2^(32 n)
    r2: Limbs,
}

impl Mont {
    pub fn new(m: Limbs) -> Mont {
        let n = m.len();
        // inverse of m[0] mod 2^32 by Newton's iteration
        let mut inv = 1u32;
        for _ in 0..5 {
            inv = inv.wrapping_mul(2u32.wrapping_sub(m[0].wrapping_mul(inv)));
        }
        let m0 = inv.wrapping_neg();
        // R mod m, then doubled up to R^2 mod m
        let mut r = Limbs::zero(n);
        // 2^(32n) mod m: start from 1 and double 32n times
        r[0] = 1;
        let mut mt = Mont { m, n, m0, r2: Limbs::default() };
        for _ in 0..(64 * n) {
            mt.double_in(&mut r);
        }
        mt.r2 = r;
        mt
    }

    /// x = 2x mod m (x < m).
    fn double_in(&self, x: &mut [u32]) {
        let mut carry = 0u32;
        for limb in x.iter_mut() {
            let nc = *limb >> 31;
            *limb = (*limb << 1) | carry;
            carry = nc;
        }
        if carry == 1 || cmp(x, &self.m) != Ordering::Less {
            sub_in(x, &self.m);
        }
    }

    /// a * b / R mod m with the final subtraction chosen by a mask, not a branch: for values that
    /// are secret (RSA signing). The multiplication itself has no branch on the limbs' values.
    pub fn mul_ct(&self, a: &[u32], b: &[u32]) -> Limbs {
        let (r, top) = self.mul_raw(a, b);
        let mut d = r.clone();
        let borrow = sub_in(&mut d, &self.m);
        // keep d when the top limb carried or r >= m (no borrow); top and borrow are 0 or 1
        let keep_d = crate::hidden(top | (borrow ^ 1)).wrapping_neg();
        for (x, &y) in d.iter_mut().zip(r.iter()) {
            *x = (*x & keep_d) | (y & !keep_d);
        }
        d
    }

    /// base^exp with the same multiplications whatever exp's bits are (each bit squares, multiplies,
    /// and keeps the product by a mask): for a secret exponent (RSA's d). base in Montgomery form.
    pub fn pow_secret(&self, base: &[u32], exp: &[u8]) -> Limbs {
        let mut acc = self.one();
        for &byte in exp {
            for bit in (0..8).rev() {
                acc = self.mul_ct(&acc, &acc);
                let t = self.mul_ct(&acc, base);
                let keep_t = crate::hidden(((byte >> bit) & 1) as u32).wrapping_neg();
                for (x, &y) in acc.iter_mut().zip(t.iter()) {
                    *x = (y & keep_t) | (*x & !keep_t);
                }
            }
        }
        acc
    }

    /// CIOS without the final subtraction: t[..n] and the top limb (0 or 1).
    fn mul_raw(&self, a: &[u32], b: &[u32]) -> (Limbs, u32) {
        let n = self.n;
        // the partial products are wiped with it
        let mut t = Limbs::zero(n + 2);
        for i in 0..n {
            let mut c = 0u64;
            for j in 0..n {
                let s = t[j] as u64 + a[j] as u64 * b[i] as u64 + c;
                t[j] = s as u32;
                c = s >> 32;
            }
            let s = t[n] as u64 + c;
            t[n] = s as u32;
            t[n + 1] = (s >> 32) as u32;
            let q = t[0].wrapping_mul(self.m0);
            let s = t[0] as u64 + q as u64 * self.m[0] as u64;
            let mut c = s >> 32;
            for j in 1..n {
                let s = t[j] as u64 + q as u64 * self.m[j] as u64 + c;
                t[j - 1] = s as u32;
                c = s >> 32;
            }
            let s = t[n] as u64 + c;
            t[n - 1] = s as u32;
            t[n] = t[n + 1] + (s >> 32) as u32;
        }
        let top = t[n];
        (Limbs::from_slice(&t[..n]), top)
    }

    /// a * b / R mod m (CIOS).
    pub fn mul(&self, a: &[u32], b: &[u32]) -> Limbs {
        let n = self.n;
        // the partial products are wiped with it
        let mut t = Limbs::zero(n + 2);
        for i in 0..n {
            let mut c = 0u64;
            for j in 0..n {
                let s = t[j] as u64 + a[j] as u64 * b[i] as u64 + c;
                t[j] = s as u32;
                c = s >> 32;
            }
            let s = t[n] as u64 + c;
            t[n] = s as u32;
            t[n + 1] = (s >> 32) as u32;
            let q = t[0].wrapping_mul(self.m0);
            let s = t[0] as u64 + q as u64 * self.m[0] as u64;
            let mut c = s >> 32;
            for j in 1..n {
                let s = t[j] as u64 + q as u64 * self.m[j] as u64 + c;
                t[j - 1] = s as u32;
                c = s >> 32;
            }
            let s = t[n] as u64 + c;
            t[n - 1] = s as u32;
            t[n] = t[n + 1] + (s >> 32) as u32;
        }
        let mut r = Limbs::from_slice(&t[..n]);
        if t[n] != 0 || cmp(&r, &self.m) != Ordering::Less {
            sub_in(&mut r, &self.m);
        }
        r
    }

    /// Into Montgomery form: x R mod m (x < m).
    pub fn to(&self, x: &[u32]) -> Limbs {
        self.mul(x, &self.r2)
    }

    /// Out of it.
    pub fn from(&self, x: &[u32]) -> Limbs {
        let mut one = Limbs::zero(self.n);
        one[0] = 1;
        self.mul(x, &one)
    }

    pub fn one(&self) -> Limbs {
        let mut one = Limbs::zero(self.n);
        one[0] = 1;
        self.to(&one)
    }

    pub fn add(&self, a: &[u32], b: &[u32]) -> Limbs {
        let mut r = Limbs::from_slice(a);
        let c = add_in(&mut r, b);
        if c == 1 || cmp(&r, &self.m) != Ordering::Less {
            sub_in(&mut r, &self.m);
        }
        r
    }

    pub fn sub(&self, a: &[u32], b: &[u32]) -> Limbs {
        let mut r = Limbs::from_slice(a);
        if sub_in(&mut r, b) == 1 {
            add_in(&mut r, &self.m);
        }
        r
    }

    /// base^exp (base in Montgomery form, exp big-endian bytes); the result in Montgomery form.
    pub fn pow(&self, base: &[u32], exp: &[u8]) -> Limbs {
        let mut acc = self.one();
        for &byte in exp {
            for bit in (0..8).rev() {
                acc = self.mul(&acc, &acc);
                if (byte >> bit) & 1 == 1 {
                    acc = self.mul(&acc, base);
                }
            }
        }
        acc
    }

    /// x^-1 (Montgomery form in and out), m prime (Fermat).
    pub fn inv(&self, x: &[u32]) -> Limbs {
        let mut e = self.m.clone();
        sub_in(&mut e, &[2]);
        self.pow(x, &to_be(&e, self.n * 4))
    }

    /// [`Mont::inv`] for a secret modulus (an RSA prime, whose m - 2 is the exponent): the same steps whatever
    /// m's bits are.
    pub fn inv_secret(&self, x: &[u32]) -> Limbs {
        let mut e = self.m.clone();
        sub_in(&mut e, &[2]);
        self.pow_secret(x, &to_be(&e, self.n * 4))
    }

    /// x mod m for any x of up to n limbs: by subtracting when x is below a few times m, else bit
    /// by bit (shift and subtract), so a small m under a big x never takes long (phai-os's).
    pub fn reduce(&self, x: &[u32]) -> Limbs {
        // one buffer, big enough at once: resizing it never moves it (a longer x's high limbs
        // stay in its spare capacity, which the drop wipes too)
        let mut r = Limbs(Vec::with_capacity(self.n.max(x.len())));
        r.0.extend_from_slice(x);
        r.0.resize(self.n, 0);
        if bits(&r) <= bits(&self.m) + 1 {
            while cmp(&r, &self.m) != Ordering::Less {
                sub_in(&mut r, &self.m);
            }
            return r;
        }
        let mut acc = Limbs::zero(self.n + 1);
        for i in (0..bits(&r)).rev() {
            let mut carry = (r[i / 32] >> (i % 32)) & 1;
            for limb in acc.iter_mut() {
                let nc = *limb >> 31;
                *limb = (*limb << 1) | carry;
                carry = nc;
            }
            if cmp(&acc, &self.m) != Ordering::Less {
                sub_in(&mut acc, &self.m);
            }
        }
        let mut out = Limbs::zero(self.n);
        out.copy_from_slice(&acc[..self.n]);
        out
    }

    /// x mod m for x of any length: its limbs taken from the top, each step x = x R + limb done as
    /// to() of the part so far (x R mod m is mul(x, R^2) of the reduced x). From phai-os.
    pub fn reduce_long(&self, x: &[u32]) -> Limbs {
        let n = self.n;
        let mut acc = Limbs::zero(n);
        let mut chunks: Vec<&[u32]> = x.chunks(n).collect();
        chunks.reverse();
        for c in chunks {
            // acc * 2^(32n) + c, mod m
            let shifted = if is_zero(&acc) { acc.clone() } else { self.to(&acc) };
            let mut c2 = Limbs::zero(n);
            c2[..c.len()].copy_from_slice(c);
            acc = self.add(&shifted, &self.reduce(&c2));
        }
        acc
    }

    pub fn limbs(&self) -> usize {
        self.n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::WIPES;

    fn wipes() -> usize {
        WIPES.with(|n| n.get())
    }

    /// A dropped number runs its wipe, and so does each clone, on its own buffer.
    #[test]
    fn a_secret_inverse_is_the_inverse() {
        // 2^255 - 19 and 2^521 - 1 (primes); x from 1 to 40, and p - 1 (its own inverse)
        let mut p25519 = [0xffu8; 32];
        (p25519[0], p25519[31]) = (0x7f, 0xed);
        let mut p521 = [0xffu8; 68];
        (p521[0], p521[1], p521[2]) = (0, 0, 1);
        for (p, limbs) in [(&p25519[..], 8), (&p521[..], 17)] {
            let m = Mont::new(from_be(p, limbs).unwrap());
            let mut last = m.m.clone();
            sub_in(&mut last, &[1]);
            let small = (1..=40u32).map(|v| {
                let mut x = Limbs::zero(limbs);
                x[0] = v;
                x
            });
            for x in small.chain([last]) {
                let xm = m.to(&x);
                let i = m.inv_secret(&xm);
                assert!(m.mul(&i, &xm) == m.one(), "x x^-1 = 1");
                assert!(i == m.inv(&xm), "as inv gives it");
            }
        }
    }

    #[test]
    fn a_dropped_number_is_wiped() {
        let a = from_be(&[0xab; 32], 8).unwrap();
        let b = a.clone();
        assert_eq!(a, b);
        assert_ne!(a.as_ptr(), b.as_ptr(), "a clone has a buffer of its own");
        let before = wipes();
        drop(a);
        assert_eq!(wipes() - before, 1);
        assert!(b.iter().all(|&x| x == 0xabababab), "the clone is untouched");
        drop(b);
        assert_eq!(wipes() - before, 2);
    }

    /// The wipe covers the whole allocation: limbs a shortening left past the length are zeroed
    /// too, in place (the buffer does not move).
    #[test]
    fn the_wipe_reaches_the_spare_capacity() {
        let mut l = Limbs(Vec::with_capacity(8));
        l.0.extend_from_slice(&[0xdead_beef; 8]);
        l.0.truncate(2);
        let (ptr, cap) = (l.0.as_ptr(), l.0.capacity());
        l.burn();
        assert_eq!((l.0.as_ptr(), l.0.capacity(), l.len()), (ptr, cap, cap));
        assert!(l.iter().all(|&x| x == 0));
        // reduce keeps one buffer even when x is longer than m
        let m = Mont::new(from_be(&[0xff, 0xff, 0xff, 0xfb], 1).unwrap());
        let r = m.reduce(&[5, 0, 0]);
        assert_eq!((&r[..], r.0.capacity()), (&[5u32][..], 3));
    }

    #[test]
    fn debug_does_not_print_the_value() {
        assert_eq!(format!("{:?}", Limbs::from_slice(&[7, 7])), "Limbs(2 limbs)");
    }
}
