//! RSA signature verification, from RFC 8017: RSASSA-PKCS1-v1_5 (8.2.2, EMSA-PKCS1-v1_5 in 9.2)
//! and RSASSA-PSS (8.1.2, EMSA-PSS in 9.1.2, MGF1 in B.2.1), with SHA-256, SHA-384 and SHA-512.
//! What certificates are signed with, and TLS 1.3's rsa_pss_rsae_* (RFC 8446 4.2.3).

use crate::bignum::{cmp, from_be, to_be, Mont};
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
        let limbs = k.div_ceil(4);
        let n = from_be(&self.n, limbs)?;
        if n[0] & 1 == 0 {
            return None;
        }
        let s = from_be(sig, limbs)?;
        if cmp(&s, &n) != std::cmp::Ordering::Less {
            return None;
        }
        let m = Mont::new(n);
        let em = m.from(&m.pow(&m.to(&s), &self.e));
        Some(to_be(&em, k))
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
        let s_len = h_len;
        if em_len < h_len + s_len + 2 || em[em_len - 1] != 0xbc {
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
            mask.extend(hash.digest(&x));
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
