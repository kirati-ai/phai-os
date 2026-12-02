//! Whole numbers of fixed size modulo an odd number, in Montgomery form (P. Montgomery, "Modular
//! multiplication without trial division", 1985; the CIOS loop of Koc, Acar and Kaliski, 1996):
//! the arithmetic under RSA (RFC 8017) and the NIST curves (FIPS 186-5). Verification only: the
//! values are public, so the work is not made constant-time.

/// A number as 32-bit limbs, least significant first.
pub type Limbs = Vec<u32>;

/// Big-endian bytes to `n` limbs (extra high bytes must be zero; None if not).
pub fn from_be(b: &[u8], n: usize) -> Option<Limbs> {
    let b = &b[b.iter().position(|&x| x != 0).unwrap_or(b.len())..];
    if b.len() > n * 4 {
        return None;
    }
    let mut l = vec![0u32; n];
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

pub fn cmp(a: &[u32], b: &[u32]) -> std::cmp::Ordering {
    for i in (0..a.len().max(b.len())).rev() {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x.cmp(&y);
        }
    }
    std::cmp::Ordering::Equal
}

pub fn is_zero(a: &[u32]) -> bool {
    a.iter().all(|&x| x == 0)
}

/// a - b in place (a >= b); the borrow out.
fn sub_in(a: &mut [u32], b: &[u32]) -> u32 {
    let mut borrow = 0i64;
    for i in 0..a.len() {
        let d = a[i] as i64 - b.get(i).copied().unwrap_or(0) as i64 - borrow;
        a[i] = d as u32;
        borrow = (d < 0) as i64;
    }
    borrow as u32
}

/// a + b in place; the carry out.
fn add_in(a: &mut [u32], b: &[u32]) -> u32 {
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
        let mut r = vec![0u32; n];
        // 2^(32n) mod m: start from 1 and double 32n times
        r[0] = 1;
        let mut mt = Mont { m, n, m0, r2: vec![] };
        for _ in 0..(64 * n) {
            mt.double_in(&mut r);
        }
        mt.r2 = r;
        mt
    }

    /// x = 2x mod m (x < m).
    fn double_in(&self, x: &mut Limbs) {
        let mut carry = 0u32;
        for limb in x.iter_mut() {
            let nc = *limb >> 31;
            *limb = (*limb << 1) | carry;
            carry = nc;
        }
        if carry == 1 || cmp(x, &self.m) != std::cmp::Ordering::Less {
            sub_in(x, &self.m);
        }
    }

    /// a * b / R mod m (CIOS).
    pub fn mul(&self, a: &[u32], b: &[u32]) -> Limbs {
        let n = self.n;
        let mut t = vec![0u32; n + 2];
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
        let mut r: Limbs = t[..n].to_vec();
        if t[n] != 0 || cmp(&r, &self.m) != std::cmp::Ordering::Less {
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
        let mut one = vec![0u32; self.n];
        one[0] = 1;
        self.mul(x, &one)
    }

    pub fn one(&self) -> Limbs {
        let mut one = vec![0u32; self.n];
        one[0] = 1;
        self.to(&one)
    }

    pub fn add(&self, a: &[u32], b: &[u32]) -> Limbs {
        let mut r = a.to_vec();
        let c = add_in(&mut r, b);
        if c == 1 || cmp(&r, &self.m) != std::cmp::Ordering::Less {
            sub_in(&mut r, &self.m);
        }
        r
    }

    pub fn sub(&self, a: &[u32], b: &[u32]) -> Limbs {
        let mut r = a.to_vec();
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

    /// x mod m for any x of up to n limbs (by subtracting: for x below a few times m).
    pub fn reduce(&self, x: &[u32]) -> Limbs {
        let mut r = x.to_vec();
        r.resize(self.n, 0);
        while cmp(&r, &self.m) != std::cmp::Ordering::Less {
            sub_in(&mut r, &self.m);
        }
        r
    }

    pub fn limbs(&self) -> usize {
        self.n
    }
}
