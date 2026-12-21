//! RSA signatures, from RFC 8017: RSASSA-PKCS1-v1_5 (8.2.2, EMSA-PKCS1-v1_5 in 9.2) and RSASSA-PSS
//! (8.1.2, EMSA-PSS in 9.1.2, MGF1 in B.2.1), with SHA-256, SHA-384 and SHA-512: what certificates
//! are signed with, and TLS 1.3's rsa_pss_rsae_* (RFC 8446 4.2.3). The private side (keys made as
//! FIPS 186-5 A.1.3 asks, Miller-Rabin of its B.3; PKCS#1 v1.5 signing with the message blinded,
//! RFC 8017's RSAPrivateKey and the SubjectPublicKeyInfo of RFC 5280 in DER) is what DKIM signs
//! mail with (RFC 6376, rsa-sha256).

use alloc::{vec, vec::Vec};
use core::cmp::Ordering;
use crate::bignum::{self, cmp, from_be, to_be, Limbs, Mont};
use crate::sha512::{sha384, Sha512};
use crate::Sha256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hash {
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    pub fn digest(self, data: &[u8]) -> Vec<u8> {
        match self {
            Hash::Sha256 => Sha256::digest(data).to_vec(),
            Hash::Sha384 => sha384(data).to_vec(),
            Hash::Sha512 => Sha512::digest(data).to_vec(),
        }
    }

    /// The DER DigestInfo prefix (RFC 8017 9.2 note 1).
    fn prefix(self) -> &'static [u8] {
        match self {
            Hash::Sha256 => &[0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20],
            Hash::Sha384 => &[0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02, 0x05, 0x00, 0x04, 0x30],
            Hash::Sha512 => &[0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03, 0x05, 0x00, 0x04, 0x40],
        }
    }
}

/// A public key: modulus and public exponent, big-endian.
#[derive(Debug, Clone)]
pub struct PublicKey {
    pub n: Vec<u8>,
    pub e: Vec<u8>,
}

impl PublicKey {
    fn k(&self) -> usize {
        self.n.iter().skip_while(|&&b| b == 0).count()
    }

    /// RSAVP1: s^e mod n as k bytes (None when s >= n or the key is not usable).
    fn open(&self, sig: &[u8]) -> Option<Vec<u8>> {
        let k = self.k();
        if sig.len() != k || k < 128 || k > 1024 {
            return None;
        }
        // e: odd, 3 <= e < 2^32 (RFC 8017 3.1 asks 3 <= e < n; 65537 is what keys have). A key
        // from outside (a DKIM record, a certificate) with a longer e would make one verification
        // take as many squarings as e has bits (docs/cert/phai-crypto.md 3).
        let e = &self.e[self.e.iter().position(|&b| b != 0).unwrap_or(self.e.len())..];
        if e.is_empty() || e.len() > 4 || e[e.len() - 1] & 1 == 0 || (e.len() == 1 && e[0] < 3) {
            return None;
        }
        // public numbers, on 64-bit limbs (mont64.rs): an even n and s >= n are refused there
        let e = e.iter().fold(0u32, |a, &b| (a << 8) | b as u32);
        crate::mont64::rsavp1(&self.n, sig, e, k)
    }

    /// RSASSA-PKCS1-v1_5 verification.
    pub fn verify_pkcs1(&self, hash: Hash, msg: &[u8], sig: &[u8]) -> bool {
        let Some(em) = self.open(sig) else { return false };
        let k = em.len();
        let t: Vec<u8> = hash.prefix().iter().copied().chain(hash.digest(msg)).collect();
        if k < t.len() + 11 {
            return false;
        }
        let mut want = vec![0x00, 0x01];
        want.resize(k - t.len() - 1, 0xff);
        want.push(0x00);
        want.extend_from_slice(&t);
        want == em
    }

    /// RSASSA-PSS verification, MGF1 with the same hash, salt as long as the hash (as TLS 1.3 and
    /// the common certificate profiles use).
    pub fn verify_pss(&self, hash: Hash, msg: &[u8], sig: &[u8]) -> bool {
        self.verify_pss_with(hash, hash, hash.digest(&[]).len(), msg, sig)
    }

    /// RSASSA-PSS verification with every parameter RFC 8017 (9.1.2, B.2.1) and RFC 4055's
    /// RSASSA-PSS-params allow: the message hash, MGF1's own hash and the salt's length in bytes
    /// (0 too). A certificate signed with PSS names all three in its algorithm's parameters.
    pub fn verify_pss_with(&self, hash: Hash, mgf: Hash, s_len: usize, msg: &[u8], sig: &[u8]) -> bool {
        let Some(em_full) = self.open(sig) else { return false };
        let nbits = {
            let n = &self.n[self.n.iter().position(|&b| b != 0).unwrap_or(0)..];
            n.len() * 8 - n[0].leading_zeros() as usize
        };
        let em_bits = nbits - 1;
        let em_len = em_bits.div_ceil(8);
        let em = &em_full[em_full.len() - em_len..];
        if em_full.len() > em_len && em_full[..em_full.len() - em_len].iter().any(|&b| b != 0) {
            return false;
        }
        let h_len = hash.digest(&[]).len();
        if em_len < h_len.saturating_add(s_len).saturating_add(2) || em[em_len - 1] != 0xbc {
            return false;
        }
        let (masked, rest) = em.split_at(em_len - h_len - 1);
        let h = &rest[..h_len];
        let top = 8 * em_len - em_bits;
        if top > 0 && masked[0] >> (8 - top) != 0 {
            return false;
        }
        // MGF1(H, len)
        let mut mask = Vec::new();
        let mut c = 0u32;
        while mask.len() < masked.len() {
            let mut x = h.to_vec();
            x.extend_from_slice(&c.to_be_bytes());
            mask.extend(mgf.digest(&x));
            c += 1;
        }
        let mut db: Vec<u8> = masked.iter().zip(&mask).map(|(a, b)| a ^ b).collect();
        if top > 0 {
            db[0] &= 0xff >> top;
        }
        let ps = db.len() - s_len - 1;
        if db[..ps].iter().any(|&b| b != 0) || db[ps] != 1 {
            return false;
        }
        let salt = &db[ps + 1..];
        let mut m2 = vec![0u8; 8];
        m2.extend(hash.digest(msg));
        m2.extend_from_slice(salt);
        hash.digest(&m2) == h
    }
}

/// e = 65537, the public exponent every key made here has (FIPS 186-5 A.1.1: odd, above 2^16).
pub const E: u32 = 65537;

/// A private key: the public half and the primes (big-endian), with d = e^-1 mod (p-1)(q-1).
#[derive(Clone)]
pub struct PrivateKey {
    pub n: Vec<u8>,
    pub e: Vec<u8>,
    pub d: Vec<u8>,
    pub p: Vec<u8>,
    pub q: Vec<u8>,
}

/// The secret parts wiped when the key is dropped (the numbers made from them wipe themselves:
/// bignum's [`Limbs`]).
impl Drop for PrivateKey {
    fn drop(&mut self) {
        crate::zeroize(&mut self.d);
        crate::zeroize(&mut self.p);
        crate::zeroize(&mut self.q);
    }
}

impl core::fmt::Debug for PrivateKey {
    /// Never the secret parts in a log.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "PrivateKey({} bits)", self.n.len() * 8)
    }
}

/// The first primes, for sieving candidates before Miller-Rabin.
fn small_primes() -> Vec<u32> {
    let mut v = Vec::new();
    let mut c = 3u32;
    while v.len() < 1000 {
        if v.iter().take_while(|&&p| p * p <= c).all(|&p| c % p != 0) {
            v.push(c);
        }
        c += 2;
    }
    v
}

/// Miller-Rabin (FIPS 186-5 B.3.1) of an odd n with `rounds` bases from `rand`.
fn probably_prime(n: &[u32], rounds: usize, rand: &mut dyn FnMut(&mut [u8])) -> bool {
    let limbs = n.len();
    let m = Mont::new(Limbs::from_slice(n));
    let mut n1 = n.to_vec();
    bignum::sub_in(&mut n1, &[1]);
    // n - 1 = 2^s d
    let s = n1.iter().enumerate().find(|(_, &x)| x != 0).map(|(i, &x)| 32 * i + x.trailing_zeros() as usize).unwrap_or(0);
    let mut d = n1.clone();
    for _ in 0..s {
        let mut carry = 0u32;
        for limb in d.iter_mut().rev() {
            let nc = *limb & 1;
            *limb = (*limb >> 1) | (carry << 31);
            carry = nc;
        }
    }
    let d_be = to_be(&d, limbs * 4);
    let one = m.one();
    let minus_one = m.to(&n1);
    let mut buf = vec![0u8; limbs * 4];
    for _ in 0..rounds {
        // a in [2, n-2]
        let a = loop {
            rand(&mut buf);
            let Some(a) = from_be(&buf, limbs) else { continue };
            let a = m.reduce_long(&a);
            if bignum::bits(&a) > 1 && cmp(&a, &n1) == Ordering::Less {
                break a;
            }
        };
        // n may be the key's own p or q, and d is all of it but its low bits: the same steps whatever they are
        let mut x = m.pow_secret(&m.to(&a), &d_be);
        if x == one || x == minus_one {
            continue;
        }
        let mut witness = true;
        for _ in 1..s {
            x = m.mul_ct(&x, &x);
            if x == minus_one {
                witness = false;
                break;
            }
            if x == one {
                break;
            }
        }
        if witness {
            return false;
        }
    }
    true
}

/// A prime of `bits` bits (a multiple of 32) with its two top bits set, p - 1 prime to e.
fn prime(bits: usize, rand: &mut dyn FnMut(&mut [u8])) -> Limbs {
    let limbs = bits / 32;
    let primes = small_primes();
    let mut buf = vec![0u8; limbs * 4];
    loop {
        rand(&mut buf);
        buf[0] |= 0xc0;
        let last = buf.len() - 1;
        buf[last] |= 1;
        let c = from_be(&buf, limbs).expect("sized");
        if primes.iter().any(|&p| bignum::div_small(&c, p).1 == 0) {
            continue;
        }
        if bignum::div_small(&c, E).1 == 1 {
            continue; // e divides p - 1
        }
        // 5 rounds after the sieve: below 2^-100 for 1024-bit candidates (FIPS 186-5 table B.1)
        if probably_prime(&c, 8, rand) {
            return c;
        }
    }
}

impl PrivateKey {
    /// A new key of `bits` (2048 or 3072, a multiple of 64): two primes of half the size each, far
    /// enough apart (FIPS 186-5 A.1.3: |p - q| > 2^(bits/2 - 100)), d from e = 65537.
    pub fn generate(bits: usize, rand: &mut dyn FnMut(&mut [u8])) -> PrivateKey {
        assert!(bits >= 1024 && bits % 64 == 0, "an RSA key of {bits} bits");
        loop {
            let p = prime(bits / 2, rand);
            let q = prime(bits / 2, rand);
            let (big, small) = if cmp(&p, &q) == Ordering::Greater { (&p, &q) } else { (&q, &p) };
            let mut diff = big.clone();
            bignum::sub_in(&mut diff, small);
            if bignum::bits(&diff) <= bits / 2 - 100 {
                continue;
            }
            let n = bignum::trim(&bignum::mul(&p, &q));
            if bignum::bits(&n) != bits {
                continue;
            }
            // phi = (p-1)(q-1); d = (k phi + 1) / e with k phi = -1 mod e (e is a small prime)
            let (mut p1, mut q1) = (p.clone(), q.clone());
            bignum::sub_in(&mut p1, &[1]);
            bignum::sub_in(&mut q1, &[1]);
            let phi = bignum::trim(&bignum::mul(&p1, &q1));
            let phi_mod_e = bignum::div_small(&phi, E).1 as u64;
            if phi_mod_e == 0 {
                continue;
            }
            // phi^-1 mod e by Fermat
            let mut inv = 1u64;
            let (mut b, mut x) = (phi_mod_e, E as u64 - 2);
            while x > 0 {
                if x & 1 == 1 {
                    inv = inv * b % E as u64;
                }
                b = b * b % E as u64;
                x >>= 1;
            }
            let k = (E as u64 - inv) % E as u64;
            let mut kphi = bignum::mul_small(&phi, k as u32);
            bignum::add_in(&mut kphi, &[1]);
            let (d, rem) = bignum::div_small(&kphi, E);
            debug_assert_eq!(rem, 0);
            let len = bits / 8;
            let key = PrivateKey { n: to_be(&n, len), e: E.to_be_bytes()[1..].to_vec(), d: to_be(&d, len), p: to_be(&p, len / 2), q: to_be(&q, len / 2) };
            return key;
        }
    }

    pub fn public(&self) -> PublicKey {
        PublicKey { n: self.n.clone(), e: self.e.clone() }
    }

    /// RSASSA-PKCS1-v1_5 signing (RFC 8017 8.2.1). The message representative m is blinded
    /// (m r^e, then times r^-1) with r from `rand`, and the signature is checked with the public
    /// key before it is given (a fault never lets a wrong one out).
    pub fn sign_pkcs1(&self, hash: Hash, msg: &[u8], rand: &mut dyn FnMut(&mut [u8])) -> Option<Vec<u8>> {
        let public = self.public();
        let k = public.k();
        let t: Vec<u8> = hash.prefix().iter().copied().chain(hash.digest(msg)).collect();
        if k < t.len() + 11 {
            return None;
        }
        let mut em = vec![0x00, 0x01];
        em.resize(k - t.len() - 1, 0xff);
        em.push(0x00);
        em.extend_from_slice(&t);
        let limbs = k.div_ceil(4);
        let n = from_be(&self.n, limbs)?;
        // Montgomery needs an odd modulus: an even n comes only from a damaged or made-up key
        if n[0] & 1 == 0 {
            return None;
        }
        let m = Mont::new(n.clone());
        let msg_rep = m.to(&from_be(&em, limbs)?);
        // r: random below n, prime to n (it is, unless it shares p or q: then another)
        let mut buf = vec![0u8; k];
        // the primes at their own size: a modulus with high zero limbs would make reduce() crawl
        let p_l = bignum::trim(&from_be(&self.p, limbs)?);
        let q_l = bignum::trim(&from_be(&self.q, limbs)?);
        if p_l[0] & 1 == 0 || q_l[0] & 1 == 0 {
            return None;
        }
        let (mp, mq) = (Mont::new(p_l.clone()), Mont::new(q_l.clone()));
        let r = loop {
            rand(&mut buf);
            buf[0] &= 0x7f;
            let r = from_be(&buf, limbs)?;
            let r = m.reduce_long(&r);
            if bignum::bits(&r) > 64 && !bignum::is_zero(&mp.reduce_long(&r)) && !bignum::is_zero(&mq.reduce_long(&r)) {
                break m.to(&r);
            }
        };
        // r^-1 = r^(phi - 1) (Euler)
        let (mut p1, mut q1) = (bignum::trim(&p_l), bignum::trim(&q_l));
        bignum::sub_in(&mut p1, &[1]);
        bignum::sub_in(&mut q1, &[1]);
        let mut phi1 = bignum::mul(&p1, &q1);
        bignum::sub_in(&mut phi1, &[1]);
        // d and phi are secret: their powers take the same steps whatever their bits
        // (docs/cert/phai-crypto.md 2); e is public
        let r_inv = m.pow_secret(&r, &to_be(&phi1, phi1.len() * 4));
        let blinded = m.mul_ct(&msg_rep, &m.pow(&r, &self.e));
        let s = m.mul_ct(&m.pow_secret(&blinded, &self.d), &r_inv);
        let sig = to_be(&m.from(&s), k);
        public.verify_pkcs1(hash, msg, &sig).then_some(sig)
    }

    /// RSAPrivateKey (RFC 8017 A.1.2) in DER, with dP, dQ and qInv as it asks.
    pub fn to_der(&self) -> Vec<u8> {
        let limbs = self.n.len().div_ceil(4);
        let half = self.p.len().div_ceil(4);
        let p = from_be(&self.p, half).expect("sized");
        let q = from_be(&self.q, half).expect("sized");
        let d = from_be(&self.d, limbs).expect("sized");
        // dP = d mod (p-1), dQ = d mod (q-1): by long division of limbs (p-1 is even, so no Mont)
        let rem = |x: &[u32], m: &[u32]| -> Limbs { long_mod(x, m) };
        let (mut p1, mut q1) = (p.clone(), q.clone());
        bignum::sub_in(&mut p1, &[1]);
        bignum::sub_in(&mut q1, &[1]);
        let dp = rem(&d, &p1);
        let dq = rem(&d, &q1);
        // qInv = q^-1 mod p (p prime: Fermat; the exponent p - 2 is as secret as p)
        let mp = Mont::new(p.clone());
        let qinv = mp.from(&mp.inv_secret(&mp.to(&mp.reduce_long(&q))));
        let ints: Vec<Vec<u8>> = vec![vec![0], self.n.clone(), self.e.clone(), self.d.clone(), self.p.clone(), self.q.clone(), to_be(&dp, self.p.len()), to_be(&dq, self.q.len()), to_be(&qinv, self.p.len())];
        der::seq(&ints.iter().map(|i| der::int(i)).collect::<Vec<_>>().concat())
    }

    /// Read back from [`PrivateKey::to_der`] (any RSAPrivateKey of 2 primes; the CRT values unused).
    pub fn from_der(b: &[u8]) -> Option<PrivateKey> {
        let (body, rest) = der::take(b, 0x30)?;
        if !rest.is_empty() {
            return None;
        }
        let mut ints = Vec::new();
        let mut r = body;
        while !r.is_empty() {
            let (i, more) = der::take(r, 0x02)?;
            ints.push(der::unsigned(i));
            r = more;
        }
        if ints.len() != 9 || ints[0] != [0u8; 0] && ints[0] != [0u8] {
            return None;
        }
        let k = ints[1].len();
        if !(128..=1024).contains(&k) {
            return None;
        }
        let pad = |v: &[u8], len: usize| -> Option<Vec<u8>> { (v.len() <= len).then(|| [vec![0; len - v.len()], v.to_vec()].concat()) };
        let key = PrivateKey { n: ints[1].clone(), e: ints[2].clone(), d: pad(&ints[3], k)?, p: pad(&ints[4], k / 2)?, q: pad(&ints[5], k / 2)? };
        for mut v in ints {
            crate::zeroize(&mut v);
        }
        Some(key)
    }

    /// PrivateKeyInfo (PKCS #8, RFC 5208 5: what `BEGIN PRIVATE KEY` holds) of rsaEncryption:
    /// what PHP's openssl and PKCS #12 files hold (PHS's openssl_pkey_get_private).
    pub fn from_pkcs8(b: &[u8]) -> Option<PrivateKey> {
        let (body, rest) = der::take(b, 0x30)?;
        if !rest.is_empty() {
            return None;
        }
        let (_version, r) = der::take(body, 0x02)?;
        let (alg, r) = der::take(r, 0x30)?;
        let (oid, _) = der::take(alg, 0x06)?;
        if oid != [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01] {
            return None;
        }
        let (key, _) = der::take(r, 0x04)?;
        PrivateKey::from_der(key)
    }
}

/// x mod m for any m (schoolbook shift and subtract, bit by bit: for keys made once, not hot).
fn long_mod(x: &[u32], m: &[u32]) -> Limbs {
    let m = bignum::trim(m);
    let mut r = Limbs::zero(m.len() + 1);
    for i in (0..bignum::bits(x)).rev() {
        // r = 2r + bit
        let mut carry = (x[i / 32] >> (i % 32)) & 1;
        for limb in r.iter_mut() {
            let nc = *limb >> 31;
            *limb = (*limb << 1) | carry;
            carry = nc;
        }
        if cmp(&r, &m) != Ordering::Less {
            bignum::sub_in(&mut r, &m);
        }
    }
    Limbs::from_slice(&r[..m.len()])
}

impl PublicKey {
    /// SubjectPublicKeyInfo (RFC 5280 4.1, rsaEncryption of RFC 8017 A.1) in DER: what DKIM's
    /// `p=` carries (RFC 6376 3.6.1).
    pub fn to_spki(&self) -> Vec<u8> {
        let rsa_key = der::seq(&[der::int(&self.n), der::int(&self.e)].concat());
        let alg = der::seq(&[vec![0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01], vec![0x05, 0x00]].concat());
        let mut bits = vec![0u8];
        bits.extend(rsa_key);
        der::seq(&[alg, der::tlv(0x03, &bits)].concat())
    }

    /// A SubjectPublicKeyInfo with an RSA key, or a bare RSAPublicKey (some DKIM records have one).
    pub fn from_spki(b: &[u8]) -> Option<PublicKey> {
        let (body, _) = der::take(b, 0x30)?;
        let rsa_key = match der::take(body, 0x30) {
            // SPKI: the algorithm, then the BIT STRING
            Some((alg, rest)) if alg.starts_with(&[0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01]) => {
                let (bits, _) = der::take(rest, 0x03)?;
                bits.strip_prefix(&[0])?.to_vec()
            }
            Some(_) => return None,
            None => b.to_vec(),
        };
        let (seq, _) = der::take(&rsa_key, 0x30)?;
        let (n, rest) = der::take(seq, 0x02)?;
        let (e, _) = der::take(rest, 0x02)?;
        Some(PublicKey { n: der::unsigned(n), e: der::unsigned(e) })
    }
}

/// Just enough DER (X.690) for the keys above.
mod der {
    use alloc::{vec, vec::Vec};

    pub fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        let n = body.len();
        if n < 0x80 {
            out.push(n as u8);
        } else {
            let len: Vec<u8> = n.to_be_bytes().iter().copied().skip_while(|&b| b == 0).collect();
            out.push(0x80 | len.len() as u8);
            out.extend(len);
        }
        out.extend_from_slice(body);
        out
    }

    pub fn seq(body: &[u8]) -> Vec<u8> {
        tlv(0x30, body)
    }

    /// An INTEGER from unsigned big-endian bytes: no extra leading zeros, one added when the top
    /// bit is set.
    pub fn int(v: &[u8]) -> Vec<u8> {
        let v = &v[v.iter().position(|&b| b != 0).unwrap_or(v.len().saturating_sub(1))..];
        let mut body = Vec::new();
        if v.is_empty() || v[0] & 0x80 != 0 {
            body.push(0);
        }
        body.extend_from_slice(v);
        tlv(0x02, &body)
    }

    /// An INTEGER's body as unsigned bytes (its sign byte dropped).
    pub fn unsigned(b: &[u8]) -> Vec<u8> {
        b[b.iter().position(|&x| x != 0).unwrap_or(b.len())..].to_vec()
    }

    /// One element with `tag`: its body and what follows. Lengths in the short or long form,
    /// at most 4 bytes of length, never past the end.
    pub fn take(b: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
        if b.len() < 2 || b[0] != tag {
            return None;
        }
        let (len, at) = if b[1] < 0x80 {
            (b[1] as usize, 2)
        } else {
            let k = (b[1] & 0x7f) as usize;
            if k == 0 || k > 4 || b.len() < 2 + k {
                return None;
            }
            (b[2..2 + k].iter().fold(0usize, |a, &x| a << 8 | x as usize), 2 + k)
        };
        let end = at.checked_add(len)?;
        (end <= b.len()).then(|| (&b[at..end], &b[end..]))
    }
}

#[cfg(test)]
mod private_tests {
    use super::*;

    /// A seeded stream for tests (SHA-256 of a counter), so a test's key is the same each run.
    fn stream(seed: u8) -> impl FnMut(&mut [u8]) {
        let mut ctr = 0u64;
        move |buf: &mut [u8]| {
            for chunk in buf.chunks_mut(32) {
                let mut x = vec![seed];
                x.extend_from_slice(&ctr.to_be_bytes());
                ctr += 1;
                let h = crate::Sha256::digest(&x);
                chunk.copy_from_slice(&h[..chunk.len()]);
            }
        }
    }

    #[test]
    fn a_key_is_made_signs_and_is_read_back() {
        let mut rand = stream(1);
        let key = PrivateKey::generate(1024, &mut rand);
        assert_eq!(key.n.len(), 128);
        assert_eq!(key.n[0] & 0x80, 0x80, "1024 bits exactly");
        let msg = "ไผ่ signs this".as_bytes();
        let sig = key.sign_pkcs1(Hash::Sha256, msg, &mut rand).unwrap();
        assert!(key.public().verify_pkcs1(Hash::Sha256, msg, &sig));
        assert!(!key.public().verify_pkcs1(Hash::Sha256, b"something else", &sig));
        // PKCS#1 v1.5 is deterministic: other blinding, the same signature
        let mut other = stream(9);
        assert_eq!(key.sign_pkcs1(Hash::Sha256, msg, &mut other).unwrap(), sig);
        // DER both ways
        let der = key.to_der();
        let back = PrivateKey::from_der(&der).unwrap();
        assert_eq!((back.n.clone(), back.d.clone(), back.p.clone()), (key.n.clone(), key.d.clone(), key.p.clone()));
        assert_eq!(back.sign_pkcs1(Hash::Sha256, msg, &mut rand).unwrap(), sig);
        let spki = key.public().to_spki();
        let p = PublicKey::from_spki(&spki).unwrap();
        assert_eq!((p.n.clone(), p.e.clone()), (key.n.clone(), vec![1, 0, 1]));
        assert!(p.verify_pkcs1(Hash::Sha256, msg, &sig));
        // a bare RSAPublicKey too, and junk refused without a panic
        let bare = der::seq(&[der::int(&key.n), der::int(&key.e)].concat());
        assert_eq!(PublicKey::from_spki(&bare).unwrap().n, key.n);
        for cut in [0, 1, 5, spki.len() / 2] {
            let _ = PublicKey::from_spki(&spki[..cut]);
            let _ = PrivateKey::from_der(&der[..cut]);
        }
        assert!(PrivateKey::from_der(&[0x30, 0x84, 0xff, 0xff, 0xff, 0xff]).is_none());
    }

    /// For the check against OpenSSL (HANDOFF, ม5): PHAI_RSA_OUT=DIR writes a 2048-bit key made
    /// here (key.der, PKCS#1), a message and Phai's signature of it; then
    /// `openssl rsa -inform DER -in key.der -check` and
    /// `openssl dgst -sha256 -sign key.der -keyform DER msg` must give the same bytes as sig.
    #[test]
    fn for_openssl() {
        let Some(dir) = std::env::var_os("PHAI_RSA_OUT") else { return };
        let dir = std::path::PathBuf::from(dir);
        let mut rand = stream(77);
        let key = PrivateKey::generate(2048, &mut rand);
        let msg = "ไผ่ signs this for OpenSSL\n".repeat(40);
        let sig = key.sign_pkcs1(Hash::Sha256, msg.as_bytes(), &mut rand).unwrap();
        std::fs::write(dir.join("key.der"), key.to_der()).unwrap();
        std::fs::write(dir.join("pub.der"), key.public().to_spki()).unwrap();
        std::fs::write(dir.join("msg"), &msg).unwrap();
        std::fs::write(dir.join("sig"), sig).unwrap();
    }

    fn unhex(s: &str) -> Vec<u8> {
        let s = s.trim();
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// A 2048-bit key PHP 8.2's openssl made (PKCS #8) and its RSA-SHA512 signature of a Thai
    /// message: PKCS #1 v1.5 is deterministic, so the signature made here is the same bytes,
    /// whatever blinding r comes. An even modulus is refused, not looped on.
    #[test]
    fn signs_as_openssl_signs() {
        let key = PrivateKey::from_pkcs8(&unhex(include_str!("../testdata/rsa-php-key.hex"))).expect("PHP's key read");
        let want = unhex(include_str!("../testdata/rsa-php-sig-sha512.hex"));
        let msg = "ไผ่ phai e-Tax".as_bytes();
        for seed in [1u8, 2, 3] {
            assert_eq!(key.sign_pkcs1(Hash::Sha512, msg, &mut stream(seed)).expect("signed"), want, "seed {seed}");
        }
        assert!(key.public().verify_pkcs1(Hash::Sha512, msg, &want));
        assert!(PrivateKey::from_pkcs8(b"\x30\x03\x02\x01\x00").is_none(), "cut short");
        assert!(format!("{key:?}").starts_with("PrivateKey(2048"), "no secret in a log");
        let mut even = key.clone();
        let last = even.n.len() - 1;
        even.n[last] &= 0xfe;
        assert_eq!(even.sign_pkcs1(Hash::Sha512, msg, &mut stream(1)), None);
    }

    #[test]
    fn known_primes_and_composites() {
        let mut rand = stream(2);
        // 2^127 - 1 is prime; 2^127 + 1 is not (divisible by 3), nor a Carmichael number
        let m127: Vec<u32> = vec![u32::MAX, u32::MAX, u32::MAX, 0x7fff_ffff];
        assert!(probably_prime(&m127, 8, &mut rand));
        let carmichael = [561u32];
        assert!(!probably_prime(&carmichael, 8, &mut rand));
        let p = [104_729u32]; // the 10000th prime
        assert!(probably_prime(&p, 8, &mut rand));
        assert_eq!(&long_mod(&[100, 1], &[7])[..], &[(((1u64 << 32) + 100) % 7) as u32]);
    }
}
