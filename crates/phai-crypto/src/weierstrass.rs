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
//! - doubling is the same paper's Algorithm 6 (a = -3), also exception-free;
//! - a scalar multiplication k P is a fixed 4-bit window: the 16 multiples of P made first, then
//!   for each four bits of k (all of them, from the top) four doublings and one addition of the
//!   multiple those bits name, read by a masked scan of all 16 (no index on k);
//! - k G uses a table made once per curve: 16 multiples of 16^w G for every window w, so k G is
//!   one addition per window and no doubling, the multiple read by the same masked scan.
//!
//! Inversions use Fermat (x^(m-2)) with the public exponent m-2.

use alloc::{vec, vec::Vec};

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
    let mask = crate::hidden(mask);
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

/// One of the curves: its field and b, both in Montgomery form, its base point, and the table
/// of G's multiples (public: made from G alone).
pub(crate) struct Curve<const W: usize> {
    pub(crate) f: Mont<W>,
    b: L<W>,
    gx: L<W>,
    gy: L<W>,
    /// For each 4-bit window w (16 W of them, the lowest first): i 16^w G for i in 0..16.
    g_table: Vec<[Point<W>; 16]>,
}

/// The four bits of k at window w (bits 4w..4w+3).
fn nibble<const W: usize>(k: &L<W>, w: usize) -> u64 {
    (k[w / 16] >> (4 * (w % 16))) & 15
}

/// table[i] for a secret i in 0..16, read without an index on i: every entry is read and kept
/// or dropped by a mask.
fn select_point<const W: usize>(table: &[Point<W>; 16], i: u64) -> Point<W> {
    let mut out = Point { x: [0; W], y: [0; W], z: [0; W] };
    for (j, e) in table.iter().enumerate() {
        // all ones when j == i: (x - 1) >> 63 is 1 only for x = 0 (x below 2^63)
        let m = crate::hidden((j as u64 ^ i).wrapping_sub(1) >> 63).wrapping_neg();
        for (o, v) in [(&mut out.x, &e.x), (&mut out.y, &e.y), (&mut out.z, &e.z)] {
            for t in 0..W {
                o[t] |= v[t] & m;
            }
        }
    }
    out
}

impl<const W: usize> Curve<W> {
    /// The curve from p, b and G in normal form, with G's table (16 W windows of 16 points; for
    /// P-256 1,024 points, 96 KiB, about a thousand additions once: the callers keep the curve).
    pub(crate) fn new(p: L<W>, b: &L<W>, gx: &L<W>, gy: &L<W>) -> Curve<W> {
        let f = Mont::new(p);
        let mut c = Curve { b: f.to(b), gx: f.to(gx), gy: f.to(gy), f, g_table: Vec::new() };
        let mut base = c.g();
        let mut table = Vec::with_capacity(16 * W);
        for _ in 0..16 * W {
            let mut row = [c.infinity(); 16];
            row[1] = base;
            for i in 2..16 {
                row[i] = c.add(&row[i - 1], &base);
            }
            base = c.add(&row[15], &base);
            table.push(row);
        }
        c.g_table = table;
        c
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

    /// Renes-Costello-Batina 2016, Algorithm 6: exception-free doubling for a = -3 (the same
    /// point as add(p, p), fewer steps).
    pub(crate) fn double(&self, p: &Point<W>) -> Point<W> {
        let f = &self.f;
        let (x, y, z) = (&p.x, &p.y, &p.z);
        let mut t0 = f.mul(x, x); // 1
        let t1 = f.mul(y, y); // 2
        let mut t2 = f.mul(z, z); // 3
        let mut t3 = f.mul(x, y); // 4
        t3 = f.add(&t3, &t3); // 5
        let mut z3 = f.mul(x, z); // 6
        z3 = f.add(&z3, &z3); // 7
        let mut y3 = f.mul(&self.b, &t2); // 8
        y3 = f.sub(&y3, &z3); // 9
        let mut x3 = f.add(&y3, &y3); // 10
        y3 = f.add(&x3, &y3); // 11
        x3 = f.sub(&t1, &y3); // 12
        y3 = f.add(&t1, &y3); // 13
        y3 = f.mul(&x3, &y3); // 14
        x3 = f.mul(&x3, &t3); // 15
        t3 = f.add(&t2, &t2); // 16
        t2 = f.add(&t2, &t3); // 17
        z3 = f.mul(&self.b, &z3); // 18
        z3 = f.sub(&z3, &t2); // 19
        z3 = f.sub(&z3, &t0); // 20
        t3 = f.add(&z3, &z3); // 21
        z3 = f.add(&z3, &t3); // 22
        t3 = f.add(&t0, &t0); // 23
        t0 = f.add(&t3, &t0); // 24
        t0 = f.sub(&t0, &t2); // 25
        t0 = f.mul(&t0, &z3); // 26
        y3 = f.add(&y3, &t0); // 27
        t0 = f.mul(y, z); // 28
        t0 = f.add(&t0, &t0); // 29
        z3 = f.mul(&t0, &z3); // 30
        x3 = f.sub(&x3, &z3); // 31
        z3 = f.mul(&t0, &t1); // 32
        z3 = f.add(&z3, &z3); // 33
        z3 = f.add(&z3, &z3); // 34
        Point { x: x3, y: y3, z: z3 }
    }

    /// k * P by a fixed 4-bit window: P's 16 multiples, then for every window from the top four
    /// doublings and one addition of the multiple its bits name (a masked scan): the same steps
    /// whatever k is. The multiples and the working point are wiped; the caller wipes the point
    /// it gets when k is secret.
    pub(crate) fn mul(&self, k: &L<W>, p: &Point<W>) -> Point<W> {
        let mut t = [self.infinity(); 16];
        t[1] = *p;
        for i in 2..16 {
            t[i] = if i % 2 == 0 { self.double(&t[i / 2]) } else { self.add(&t[i - 1], p) };
        }
        let mut r = self.infinity();
        for w in (0..16 * W).rev() {
            for _ in 0..4 {
                r = self.double(&r);
            }
            let mut e = select_point(&t, nibble(k, w));
            r = self.add(&r, &e);
            e.wipe();
        }
        for e in t.iter_mut() {
            e.wipe();
        }
        r
    }

    /// k * G from G's table: one addition per window, the multiple read by a masked scan. The
    /// caller wipes the point it gets when k is secret.
    pub(crate) fn mul_g(&self, k: &L<W>) -> Point<W> {
        let mut r = self.infinity();
        for (w, row) in self.g_table.iter().enumerate() {
            let mut e = select_point(row, nibble(k, w));
            r = self.add(&r, &e);
            e.wipe();
        }
        r
    }

    /// ECDSA verification (FIPS 186-5 6.4.2): (r, s), as the signature's INTEGERs hold them
    /// (leading zeros allowed), over `hash` with the public point (04 || x || y), n the group's
    /// order in normal form. Everything here is public; the time it takes may vary.
    pub(crate) fn verify(&self, n: &L<W>, public: &[u8], hash: &[u8], r: &[u8], s: &[u8]) -> bool {
        let scalar = |b: &[u8]| -> Option<L<W>> {
            let b = &b[b.iter().take_while(|&&x| x == 0).count()..];
            if b.len() > 8 * W {
                return None;
            }
            let mut full = vec![0u8; 8 * W - b.len()];
            full.extend_from_slice(b);
            from_be::<W>(&full)
        };
        let (Some(r), Some(s), Some(q)) = (scalar(r), scalar(s), self.point(public)) else { return false };
        if is_zero(&r) || is_zero(&s) || !lt(&r, n) || !lt(&s, n) {
            return false;
        }
        // e: the leftmost bits of the hash (6.4.1 step 2), as many as n has (whole bytes on
        // these curves), then mod n: e < 2^(64 W) < 2n, one subtraction
        let mut eb = hash[..hash.len().min(8 * W)].to_vec();
        while eb.len() < 8 * W {
            eb.insert(0, 0);
        }
        let reduce = |x: &L<W>| {
            let (d, borrow) = sub_raw(x, n);
            select(borrow.wrapping_neg(), x, &d)
        };
        let Some(e) = from_be::<W>(&eb) else { return false };
        let e = reduce(&e);
        let nm = Mont::new(*n);
        let w = nm.inv(&nm.to(&s));
        let u1 = nm.from(&nm.mul(&nm.to(&e), &w));
        let u2 = nm.from(&nm.mul(&nm.to(&r), &w));
        let x = self.add(&self.mul_g(&u1), &self.mul(&u2, &q));
        let Some((xa, _)) = self.affine(&x) else { return false };
        reduce(&xa) == r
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
            let mut dg = self.mul_g(&d);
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



#[cfg(test)]
mod tests {
    //! The window, G's table, the doubling and verify against the plainest forms of each: the
    //! complete addition alone (k P as additions one bit at a time), and ecdsa.rs's first
    //! verification on bignum (`verify_reference`).
    use super::*;
    use crate::ecdsa;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn scalar<const W: usize>(&mut self, n: &L<W>) -> L<W> {
            loop {
                let k: L<W> = core::array::from_fn(|_| self.next());
                if !is_zero(&k) && lt(&k, n) {
                    return k;
                }
            }
        }
    }

    fn same<const W: usize>(c: &Curve<W>, a: &Point<W>, b: &Point<W>) -> bool {
        c.affine(a) == c.affine(b)
    }

    /// k P by double-and-add on the complete addition alone (no window, no doubling formula).
    fn plain<const W: usize>(c: &Curve<W>, k: &L<W>, p: &Point<W>) -> Point<W> {
        let mut r = c.infinity();
        for i in (0..64 * W).rev() {
            r = c.add(&r, &r);
            if (k[i / 64] >> (i % 64)) & 1 == 1 {
                r = c.add(&r, p);
            }
        }
        r
    }

    fn check<const W: usize>(c: &Curve<W>, n: &L<W>, rounds: usize) {
        let mut r = Rng(0x9e37_79b9_7f4a_7c15 ^ W as u64);
        let g = c.g();
        // doubling: G, infinity, and random multiples
        assert!(same(c, &c.double(&c.infinity()), &c.infinity()));
        assert!(c.affine(&c.double(&c.infinity())).is_none());
        for _ in 0..rounds {
            let k = r.scalar(n);
            let p = plain(c, &k, &g);
            assert!(same(c, &c.double(&p), &c.add(&p, &p)), "double");
            assert!(same(c, &c.mul(&k, &g), &p), "window");
            assert!(same(c, &c.mul_g(&k), &p), "G's table");
            let k2 = r.scalar(n);
            assert!(same(c, &c.mul(&k2, &p), &plain(c, &k2, &p)), "window on another point");
        }
        // the ends: 0, 1, n - 1, n, small values
        let one: L<W> = one();
        let (nm1, _) = sub_raw(n, &one);
        for k in [[0; W], one, nm1, *n] {
            assert!(same(c, &c.mul(&k, &g), &plain(c, &k, &g)));
            assert!(same(c, &c.mul_g(&k), &plain(c, &k, &g)));
        }
        for small in 2..40u64 {
            let mut k = [0u64; W];
            k[0] = small;
            assert!(same(c, &c.mul_g(&k), &plain(c, &k, &g)), "{small} G");
        }
    }

    #[test]
    fn the_window_the_table_and_the_doubling_agree_with_plain_addition() {
        check(&crate::p256::test_curve(), &crate::p256::test_n(), 24);
        check(&crate::p384::test_curve(), &crate::p384::test_n(), 8);
    }

    /// verify against verify_reference on signatures made here, each changed in r, s, the hash
    /// or the key, and on random (r, s).
    #[test]
    fn verify_agrees_with_the_reference() {
        let mut rng = Rng(77);
        let curve = ecdsa::Curve::p256();
        for i in 0..40 {
            let x: [u8; 32] = core::array::from_fn(|_| rng.next() as u8);
            let h: [u8; 32] = core::array::from_fn(|_| rng.next() as u8);
            let (Some(pk), Some((r, s))) = (crate::p256::public_key(&x), crate::p256::sign(&x, &h)) else { continue };
            let both = |pk: &[u8], h: &[u8], r: &[u8], s: &[u8]| {
                let a = curve.verify(pk, h, r, s);
                assert_eq!(a, curve.verify_reference(pk, h, r, s), "case {i}");
                a
            };
            assert!(both(&pk, &h, &r, &s));
            let mut h2 = h;
            h2[i % 32] ^= 1;
            assert!(!both(&pk, &h2, &r, &s));
            let mut r2 = r;
            r2[31 - i % 32] ^= 0x80;
            assert!(!both(&pk, &h, &r2, &s));
            let mut s2 = s;
            s2[i % 32] ^= 4;
            assert!(!both(&pk, &h, &r, &s2));
            let rnd: [u8; 32] = core::array::from_fn(|_| rng.next() as u8);
            assert!(!both(&pk, &h, &rnd, &s));
            // leading zeros on r: the same answer
            let mut r0 = vec![0u8, 0];
            r0.extend_from_slice(&r);
            assert!(both(&pk, &h, &r0, &s));
        }
    }
}
