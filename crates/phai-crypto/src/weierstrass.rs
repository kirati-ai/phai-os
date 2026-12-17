//! Constant-time arithmetic on the NIST prime curves y^2 = x^3 - 3x + b (SP 800-186 3.2.1.3-4),
//! lifted from p256.rs and made generic over the number of 64-bit limbs: 4 for P-256, 6 for
//! P-384. p256.rs and p384.rs hold each curve's constants and its public functions.
//!
//! Constant time means no branch and no memory index depends on a secret:
//! - the field and the scalar ring are Montgomery arithmetic whose final subtraction is chosen
//!   by a mask, not an `if`;
//! - points are added with the complete formulas of Renes, Costello and Batina, "Complete
//!   addition formulas for prime order elliptic curves" (2016), Algorithm 4 (a = -3): one
//!   formula for every pair of points, the point at infinity and doubling included, so there
//!   are no special cases to branch on;
//! - the scalar multiplication is a Montgomery ladder with masked swaps.
//!
//! Inversions use Fermat (x^(m-2)) with the public exponent m-2.

/// W little-endian 64-bit limbs.
pub(crate) type L<const W: usize> = [u64; W];

/// Big-endian bytes (8 W of them) to limbs; None for another length.
pub(crate) fn from_be<const W: usize>(b: &[u8]) -> Option<L<W>> {
    if b.len() != 8 * W {
        return None;
    }
    Some(core::array::from_fn(|i| u64::from_be_bytes(b[8 * (W - 1 - i)..8 * (W - i)].try_into().unwrap())))
}

pub(crate) fn to_be<const W: usize>(l: &L<W>) -> Vec<u8> {
    (0..W).rev().flat_map(|i| l[i].to_be_bytes()).collect()
}

/// a - b and the borrow (1 when a < b).
pub(crate) fn sub_raw<const W: usize>(a: &L<W>, b: &L<W>) -> (L<W>, u64) {
    let mut r = [0u64; W];
    let mut borrow = 0u64;
    for i in 0..W {
        let (d1, b1) = a[i].overflowing_sub(b[i]);
        let (d2, b2) = d1.overflowing_sub(borrow);
        r[i] = d2;
        borrow = (b1 | b2) as u64;
    }
    (r, borrow)
}

fn add_raw<const W: usize>(a: &L<W>, b: &L<W>) -> (L<W>, u64) {
    let mut r = [0u64; W];
    let mut carry = 0u64;
    for i in 0..W {
        let (s1, c1) = a[i].overflowing_add(b[i]);
        let (s2, c2) = s1.overflowing_add(carry);
        r[i] = s2;
        carry = (c1 | c2) as u64;
    }
    (r, carry)
}

/// `mask` all ones picks a, all zeros picks b.
pub(crate) fn select<const W: usize>(mask: u64, a: &L<W>, b: &L<W>) -> L<W> {
    core::array::from_fn(|i| (a[i] & mask) | (b[i] & !mask))
}

pub(crate) fn one<const W: usize>() -> L<W> {
    core::array::from_fn(|i| (i == 0) as u64)
}

/// a < b (variable time in nothing: the borrow of a full subtraction).
pub(crate) fn lt<const W: usize>(a: &L<W>, b: &L<W>) -> bool {
    sub_raw(a, b).1 == 1
}

pub(crate) fn is_zero<const W: usize>(a: &L<W>) -> bool {
    a.iter().fold(0, |acc, x| acc | x) == 0
}

/// Montgomery arithmetic modulo an odd number m of W limbs, with R = 2^(64 W).
#[derive(Clone, Copy)]
pub(crate) struct Mont<const W: usize> {
    m: L<W>,
    /// -m^-1 mod 2^64
    m0: u64,
    /// R^2 mod m
    r2: L<W>,
}

impl<const W: usize> Mont<W> {
    pub(crate) fn new(m: L<W>) -> Mont<W> {
        // the product's scratch below holds W + 2 limbs
        assert!(W <= 6, "Mont: at most 6 limbs");
        // m0 = -m^-1 mod 2^64 by Newton's iteration (m is public).
        let mut inv: u64 = 1;
        for _ in 0..6 {
            inv = inv.wrapping_mul(2u64.wrapping_sub(m[0].wrapping_mul(inv)));
        }
        let mut k = Mont { m, m0: inv.wrapping_neg(), r2: [0; W] };
        // R^2 mod m: 1 doubled 128 W times, reduced each time (public).
        let mut x = one::<W>();
        for _ in 0..128 * W {
            x = k.add(&x, &x);
        }
        k.r2 = x;
        k
    }

    pub(crate) fn add(&self, a: &L<W>, b: &L<W>) -> L<W> {
        let (s, carry) = add_raw(a, b);
        let (d, borrow) = sub_raw(&s, &self.m);
        // keep s - m unless that borrowed without the sum having carried
        let keep_s = (borrow & !carry).wrapping_neg();
        select(keep_s, &s, &d)
    }

    pub(crate) fn sub(&self, a: &L<W>, b: &L<W>) -> L<W> {
        let (d, borrow) = sub_raw(a, b);
        let (fixed, _) = add_raw(&d, &self.m);
        select(borrow.wrapping_neg(), &fixed, &d)
    }

    /// a * b * R^-1 mod m (CIOS: the coarsely integrated operand scanning method).
    pub(crate) fn mul(&self, a: &L<W>, b: &L<W>) -> L<W> {
        let mut t = [0u64; 8];
        for &ai in a.iter() {
            let mut c: u128 = 0;
            for j in 0..W {
                c += t[j] as u128 + ai as u128 * b[j] as u128;
                t[j] = c as u64;
                c >>= 64;
            }
            let s = t[W] as u128 + c;
            t[W] = s as u64;
            t[W + 1] = (s >> 64) as u64;
            let q = t[0].wrapping_mul(self.m0);
            let mut c: u128 = (t[0] as u128 + q as u128 * self.m[0] as u128) >> 64;
            for j in 1..W {
                c += t[j] as u128 + q as u128 * self.m[j] as u128;
                t[j - 1] = c as u64;
                c >>= 64;
            }
            let s = t[W] as u128 + c;
            t[W - 1] = s as u64;
            t[W] = t[W + 1] + (s >> 64) as u64;
        }
        let r: L<W> = core::array::from_fn(|i| t[i]);
        let (d, borrow) = sub_raw(&r, &self.m);
        let keep_r = (borrow & (t[W] == 0) as u64).wrapping_neg();
        select(keep_r, &r, &d)
    }

    pub(crate) fn to(&self, a: &L<W>) -> L<W> {
        self.mul(a, &self.r2)
    }

    pub(crate) fn from(&self, a: &L<W>) -> L<W> {
        self.mul(a, &one())
    }

    /// a^e with e public (square and multiply on e's bits).
    fn pow(&self, a: &L<W>, e: &L<W>) -> L<W> {
        let mut r = self.to(&one());
        for i in (0..64 * W).rev() {
            r = self.mul(&r, &r);
            if (e[i / 64] >> (i % 64)) & 1 == 1 {
                r = self.mul(&r, a);
            }
        }
        r
    }

    /// a^-1 by Fermat (a^(m-2), m prime; the exponent is public, a may be secret).
    pub(crate) fn inv(&self, a: &L<W>) -> L<W> {
        let mut two = [0u64; W];
        two[0] = 2;
        let (e, _) = sub_raw(&self.m, &two);
        self.pow(a, &e)
    }
}

/// A point (X : Y : Z), homogeneous projective, coordinates in Montgomery form.
#[derive(Clone, Copy)]
pub(crate) struct Point<const W: usize> {
    x: L<W>,
    y: L<W>,
    z: L<W>,
}

impl<const W: usize> Point<W> {
    /// Zeros over the coordinates: a point made from a secret scalar (d G, k G, the ladder's).
    pub(crate) fn wipe(&mut self) {
        for c in [&mut self.x, &mut self.y, &mut self.z] {
            crate::wipe(c);
        }
    }
}

/// One of the curves: its field and b, both in Montgomery form, and its base point.
pub(crate) struct Curve<const W: usize> {
    pub(crate) f: Mont<W>,
    b: L<W>,
    gx: L<W>,
    gy: L<W>,
}

impl<const W: usize> Curve<W> {
    /// The curve from p, b and G in normal form.
    pub(crate) fn new(p: L<W>, b: &L<W>, gx: &L<W>, gy: &L<W>) -> Curve<W> {
        let f = Mont::new(p);
        Curve { b: f.to(b), gx: f.to(gx), gy: f.to(gy), f }
    }

    pub(crate) fn infinity(&self) -> Point<W> {
        Point { x: [0; W], y: self.f.to(&one()), z: [0; W] }
    }

    pub(crate) fn g(&self) -> Point<W> {
        Point { x: self.gx, y: self.gy, z: self.f.to(&one()) }
    }

    /// A peer's point (04 || x || y, SEC 1 2.3.4) checked as SP 800-56A 5.6.2.3.4 asks:
    /// coordinates below p, on the curve. The point is public: variable time is right here.
    pub(crate) fn point(&self, bytes: &[u8]) -> Option<Point<W>> {
        let l = 8 * W;
        if bytes.len() != 1 + 2 * l || bytes[0] != 4 {
            return None;
        }
        let (qx, qy) = (from_be::<W>(&bytes[1..1 + l])?, from_be::<W>(&bytes[1 + l..])?);
        if !lt(&qx, &self.f.m) || !lt(&qy, &self.f.m) {
            return None;
        }
        let f = &self.f;
        let (x, y) = (f.to(&qx), f.to(&qy));
        // y^2 = x^3 - 3x + b
        let x3 = f.mul(&f.mul(&x, &x), &x);
        let three_x = f.add(&f.add(&x, &x), &x);
        (f.mul(&y, &y) == f.add(&f.sub(&x3, &three_x), &self.b)).then(|| Point { x, y, z: f.to(&one()) })
    }

    /// Renes-Costello-Batina 2016, Algorithm 4: complete addition for a = -3.
    pub(crate) fn add(&self, p: &Point<W>, q: &Point<W>) -> Point<W> {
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

    /// k * P by a Montgomery ladder: the same additions whatever k's bits are. The second rung
    /// is wiped; the caller wipes the point it gets when k is secret.
    pub(crate) fn mul(&self, k: &L<W>, p: &Point<W>) -> Point<W> {
        let mut r0 = self.infinity();
        let mut r1 = *p;
        for i in (0..64 * W).rev() {
            let bit = (k[i / 64] >> (i % 64)) & 1;
            let m = bit.wrapping_neg();
            cswap(m, &mut r0, &mut r1);
            r1 = self.add(&r0, &r1);
            r0 = self.add(&r0, &r0);
            cswap(m, &mut r0, &mut r1);
        }
        r1.wipe();
        r0
    }

    /// The affine x and y (normal form), or None for the point at infinity. 1/Z is wiped (Z
    /// belongs to k G when signing).
    pub(crate) fn affine(&self, p: &Point<W>) -> Option<(L<W>, L<W>)> {
        let mut zi = self.f.inv(&p.z);
        let x = self.f.from(&self.f.mul(&p.x, &zi));
        let y = self.f.from(&self.f.mul(&p.y, &zi));
        crate::wipe(&mut zi);
        (!is_zero(&p.z)).then_some((x, y))
    }

    /// 04 || x || y of k G, or None for k outside 1..n-1 (n given in normal form).
    pub(crate) fn public_key(&self, n: &L<W>, private: &[u8]) -> Option<Vec<u8>> {
        let mut d = from_be::<W>(private)?;
        let ok = !is_zero(&d) && lt(&d, n);
        let point = if ok {
            let mut dg = self.mul(&d, &self.g());
            let xy = self.affine(&dg);
            dg.wipe();
            xy
        } else {
            None
        };
        // the private scalar, then the stack the ladder's field steps used
        crate::wipe(&mut d);
        crate::wipe_stack();
        let (x, y) = point?;
        Some([vec![4u8], to_be(&x), to_be(&y)].concat())
    }

    /// ECDH (SP 800-56A 5.7.1.2): the x coordinate of `private` x Q. The peer's point is public
    /// and checked in variable time; the scalar goes only through the ladder. None for a point
    /// that is not one, a scalar outside 1..n-1, or a result at infinity.
    pub(crate) fn shared(&self, n: &L<W>, private: &[u8], peer: &[u8]) -> Option<Vec<u8>> {
        let mut d = from_be::<W>(private)?;
        let q = if !is_zero(&d) && lt(&d, n) { self.point(peer) } else { None };
        let out = q.and_then(|q| {
            let mut dq = self.mul(&d, &q);
            let xy = self.affine(&dq);
            dq.wipe();
            xy.map(|(x, mut y)| {
                crate::wipe(&mut y);
                to_be(&x)
            })
        });
        crate::wipe(&mut d);
        crate::wipe_stack();
        out
    }
}

fn cswap<const W: usize>(mask: u64, a: &mut Point<W>, b: &mut Point<W>) {
    for (u, v) in [(&mut a.x, &mut b.x), (&mut a.y, &mut b.y), (&mut a.z, &mut b.z)] {
        for i in 0..W {
            let t = (u[i] ^ v[i]) & mask;
            u[i] ^= t;
            v[i] ^= t;
        }
    }
}
