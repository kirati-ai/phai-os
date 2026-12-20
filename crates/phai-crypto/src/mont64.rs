//! Montgomery arithmetic on 64-bit limbs for **public** numbers only: RSA verification's RSAVP1
//! (RFC 8017 5.2.2), s^e mod n with n, s and e all public. Variable-time (branches on the values)
//! and nothing is wiped, which is right only because nothing here is secret; RSA's private side
//! stays on bignum.rs's constant-time 32-bit path.
//!
//! Faster than bignum::Mont in two ways: a 64x64->128 multiplication does four times the work of
//! a 32-bit one per step, and R^2 mod n is found by doublings then a few Montgomery squarings
//! (2048 bits: about 576 doublings and 2 squarings) instead of 2 x 64n doublings.

use alloc::{vec, vec::Vec};
use core::cmp::Ordering;

/// Big-endian bytes to `n` limbs of 64 bits, least significant first (None when it does not fit).
pub fn from_be(b: &[u8], n: usize) -> Option<Vec<u64>> {
    let b = &b[b.iter().position(|&x| x != 0).unwrap_or(b.len())..];
    if b.len() > n * 8 {
        return None;
    }
    let mut l = vec![0u64; n];
    for (i, &byte) in b.iter().rev().enumerate() {
        l[i / 8] |= (byte as u64) << (8 * (i % 8));
    }
    Some(l)
}

/// `l` to `len` big-endian bytes (limbs past `len` bytes must be zero, as they are for x < n).
pub fn to_be(l: &[u64], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    for (i, o) in out.iter_mut().rev().enumerate() {
        if let Some(&limb) = l.get(i / 8) {
            *o = (limb >> (8 * (i % 8))) as u8;
        }
    }
    out
}

fn cmp(a: &[u64], b: &[u64]) -> Ordering {
    for i in (0..a.len()).rev() {
        if a[i] != b[i] {
            return a[i].cmp(&b[i]);
        }
    }
    Ordering::Equal
}

/// a -= b (same length); the borrow out.
fn sub_in(a: &mut [u64], b: &[u64]) -> bool {
    let mut borrow = false;
    for (x, &y) in a.iter_mut().zip(b) {
        let (d, b1) = x.overflowing_sub(y);
        let (d, b2) = d.overflowing_sub(borrow as u64);
        *x = d;
        borrow = b1 | b2;
    }
    borrow
}

fn bits(a: &[u64]) -> usize {
    match a.iter().rposition(|&x| x != 0) {
        Some(i) => 64 * i + 64 - a[i].leading_zeros() as usize,
        None => 0,
    }
}

/// Arithmetic modulo an odd public `m` of `n` limbs (its top limb not zero).
pub struct Mont64 {
    m: Vec<u64>,
    /// -m^-1 mod 2^64
    m0: u64,
    /// R^2 mod m, R = 2^(64 n)
    r2: Vec<u64>,
}

impl Mont64 {
    /// None when m is even, below 3, or has a zero top limb (give it exactly as many limbs as it needs).
    pub fn new(m: Vec<u64>) -> Option<Mont64> {
        let n = m.len();
        if n == 0 || m[0] & 1 == 0 || m[n - 1] == 0 || (n == 1 && m[0] < 3) {
            return None;
        }
        // m[0]^-1 mod 2^64 by Newton's iteration: each step doubles the correct bits (1 -> 64 in 6)
        let mut inv = 1u64;
        for _ in 0..6 {
            inv = inv.wrapping_mul(2u64.wrapping_sub(m[0].wrapping_mul(inv)));
        }
        debug_assert_eq!(m[0].wrapping_mul(inv), 1);
        let mut mt = Mont64 { m, m0: inv.wrapping_neg(), r2: Vec::new() };
        // R mod m: 2^(bits-1) is below m (m odd, so above it), then doubled up to 2^(64 n)
        let b = bits(&mt.m);
        let mut x = vec![0u64; n];
        x[(b - 1) / 64] = 1 << ((b - 1) % 64);
        for _ in 0..(64 * n - (b - 1)) {
            mt.double_in(&mut x);
        }
        // x is 1 in Montgomery form. 2^(64n) = 2^(t 2^s): double t times (2^t in Montgomery
        // form), then square s times (each squaring doubles the exponent). A doubling costs about
        // n steps and a squaring 2 n^2, so t is taken up to 512 doublings before squaring at all
        // (2048 bits: 512 doublings, 2 squarings).
        let total = 64 * n;
        let mut s = total.trailing_zeros();
        let mut t = total >> s;
        while s > 0 && t * 2 <= 512 {
            s -= 1;
            t *= 2;
        }
        for _ in 0..t {
            mt.double_in(&mut x);
        }
        for _ in 0..s {
            x = mt.mul(&x, &x);
        }
        mt.r2 = x;
        Some(mt)
    }

    /// x = 2x mod m (x < m).
    fn double_in(&self, x: &mut [u64]) {
        let mut carry = 0u64;
        for limb in x.iter_mut() {
            let nc = *limb >> 63;
            *limb = (*limb << 1) | carry;
            carry = nc;
        }
        if carry == 1 || cmp(x, &self.m) != Ordering::Less {
            sub_in(x, &self.m);
        }
    }

    /// a b / R mod m (CIOS, Koc, Acar and Kaliski 1996), a and b below m. The inner loops walk
    /// the limbs by iterators (no index, so no bounds check in them).
    pub fn mul(&self, a: &[u64], b: &[u64]) -> Vec<u64> {
        let n = self.m.len();
        let (a, m) = (&a[..n], &self.m[..n]);
        // t[..n] the running value, plus two limbs above it
        let mut t = vec![0u64; n];
        let (mut t_n, mut t_n1);
        t_n = 0u64;
        for &bi in &b[..n] {
            // t += a bi
            let mut c = 0u64;
            for (tj, &aj) in t.iter_mut().zip(a) {
                let s = *tj as u128 + aj as u128 * bi as u128 + c as u128;
                *tj = s as u64;
                c = (s >> 64) as u64;
            }
            let s = t_n as u128 + c as u128;
            t_n = s as u64;
            t_n1 = (s >> 64) as u64;
            // t = (t + q m) / 2^64, q making the low limb zero
            let q = t[0].wrapping_mul(self.m0);
            let s = t[0] as u128 + q as u128 * m[0] as u128;
            let mut c = (s >> 64) as u64;
            for j in 1..n {
                let s = t[j] as u128 + q as u128 * m[j] as u128 + c as u128;
                t[j - 1] = s as u64;
                c = (s >> 64) as u64;
            }
            let s = t_n as u128 + c as u128;
            t[n - 1] = s as u64;
            t_n = t_n1 + (s >> 64) as u64;
        }
        if t_n != 0 || cmp(&t, m) != Ordering::Less {
            sub_in(&mut t, m);
        }
        t
    }

    /// x^e mod m for x < m, as a plain number (in and out of Montgomery form inside).
    pub fn pow(&self, x: &[u64], e: u32) -> Vec<u64> {
        let base = self.mul(x, &self.r2);
        let mut acc = base.clone();
        // left to right from below the top bit (acc starts as base for the top one)
        for bit in (0..31 - e.leading_zeros()).rev() {
            acc = self.mul(&acc, &acc);
            if (e >> bit) & 1 == 1 {
                acc = self.mul(&acc, &base);
            }
        }
        let mut one = vec![0u64; self.m.len()];
        one[0] = 1;
        self.mul(&acc, &one)
    }
}

/// RSAVP1 for a public key: s^e mod n as `k` big-endian bytes, n's byte length. None when n is
/// even, s >= n, or e is 0. The caller checks the sizes (rsa.rs PublicKey::open).
pub fn rsavp1(n: &[u8], s: &[u8], e: u32, k: usize) -> Option<Vec<u8>> {
    if e == 0 {
        return None;
    }
    let limbs = k.div_ceil(8);
    let m = from_be(n, limbs)?;
    let s = from_be(s, limbs)?;
    let mt = Mont64::new(m)?;
    if cmp(&s, &mt.m) != Ordering::Less {
        return None;
    }
    Some(to_be(&mt.pow(&s, e), k))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bignum;

    /// A number of `bytes` bytes from a fixed seed, its top byte not zero.
    fn number(seed: &mut u64, bytes: usize) -> Vec<u8> {
        let mut v: Vec<u8> = (0..bytes)
            .map(|_| {
                *seed ^= *seed << 13;
                *seed ^= *seed >> 7;
                *seed ^= *seed << 17;
                *seed as u8
            })
            .collect();
        v[0] |= 1;
        v
    }

    /// The same s^e mod n as bignum.rs's 32-bit Montgomery (itself checked by Wycheproof and
    /// NIST's vectors), for moduli of every byte length from 1 to 72 and some large ones, odd byte
    /// lengths (a top limb partly used), s near 0 and near n, and exponents 3, 65537, and others.
    #[test]
    fn the_same_power_as_the_32_bit_arithmetic() {
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let lengths: Vec<usize> = (1..=72).chain([127, 128, 129, 255, 256, 257, 383, 384, 512]).collect();
        for k in lengths {
            let mut n = number(&mut seed, k);
            *n.last_mut().unwrap() |= 1;
            if k == 1 && n[0] < 3 {
                n[0] = 3;
            }
            let mut s = number(&mut seed, k);
            s[0] = s[0] % n[0].max(1); // below n most of the time; the rest is skipped below
            for e in [3u32, 5, 17, 65537, 0x8000_0001, u32::MAX] {
                for s in [s.clone(), vec![0], vec![1], vec![2]] {
                    let want = {
                        let l = k.div_ceil(4);
                        let (nl, sl) = (bignum::from_be(&n, l).unwrap(), bignum::from_be(&s, l).unwrap());
                        if bignum::cmp(&sl, &nl) != Ordering::Less {
                            None
                        } else {
                            let m = bignum::Mont::new(nl);
                            Some(bignum::to_be(&m.from(&m.pow(&m.to(&sl), &e.to_be_bytes())), k))
                        }
                    };
                    assert_eq!(rsavp1(&n, &s, e, k), want, "k {k}, e {e}");
                }
            }
            // s = n - 1 (the largest allowed) and s = n (refused)
            let mut n1 = n.clone();
            let i = n1.iter().rposition(|&b| b != 0).unwrap();
            n1[i] -= 1;
            assert!(rsavp1(&n, &n1, 65537, k).is_some(), "k {k}: n - 1");
            assert_eq!(rsavp1(&n, &n, 65537, k), None, "k {k}: s = n");
        }
    }

    /// R^2 mod m as defined, against bignum.rs's (which doubles 2 x 64n times).
    #[test]
    fn r_squared_is_r_squared() {
        let mut seed = 7u64;
        for limbs64 in [1usize, 2, 3, 5, 16, 32, 48, 64] {
            for top_bits in [1u32, 2, 63, 64] {
                let mut n = number(&mut seed, limbs64 * 8);
                *n.last_mut().unwrap() |= 1;
                // the top limb holds `top_bits` bits
                let keep = (top_bits as usize).div_ceil(8);
                let cut = 8 - keep;
                for b in &mut n[..cut] {
                    *b = 0;
                }
                n[cut] = (n[cut] & ((1u16 << ((top_bits - 1) % 8 + 1)) - 1) as u8) | (1 << ((top_bits - 1) % 8));
                *n.last_mut().unwrap() |= 1; // odd again when the cut reached the low byte
                let Some(m) = Mont64::new(from_be(&n, limbs64).unwrap()) else {
                    assert!(limbs64 == 1 && top_bits == 1, "only m = 1 is refused here");
                    continue;
                };
                // R^2 / R = R mod m, and R mod m from bignum's R^2 the same way
                let mut one = vec![0u64; limbs64];
                one[0] = 1;
                let r_mod = m.mul(&m.r2, &one);
                let l32 = limbs64 * 2;
                let m32 = bignum::Mont::new(bignum::from_be(&n, l32).unwrap());
                assert_eq!(to_be(&r_mod, limbs64 * 8), bignum::to_be(&m32.one(), limbs64 * 8), "{limbs64} limbs, {top_bits} top bits");
            }
        }
    }

    /// An even or zero-topped modulus, an empty one, 1, and e = 0 are refused, never a panic.
    #[test]
    fn odd_moduli_are_refused() {
        assert!(Mont64::new(vec![]).is_none());
        assert!(Mont64::new(vec![4]).is_none());
        assert!(Mont64::new(vec![1]).is_none());
        assert!(Mont64::new(vec![5, 0]).is_none());
        assert!(Mont64::new(vec![3]).is_some());
        assert_eq!(rsavp1(&[0x0d], &[2], 0, 1), None);
        assert_eq!(rsavp1(&[0x0c], &[2], 3, 1), None);
        assert_eq!(rsavp1(&[0x0d], &[2], 3, 1), Some(vec![8]));
        assert_eq!(rsavp1(&[0x0d], &[0x0d, 0], 3, 1), None, "s longer than n");
    }
}
