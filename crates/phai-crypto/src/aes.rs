//! AES (FIPS 197) and GCM (NIST SP 800-38D): TLS_AES_128_GCM_SHA256, the cipher every TLS 1.3
//! server must accept (RFC 8446 9.1). The S-box is built at first use from its definition (the
//! inverse in GF(2^8) and the affine map), not typed in. Tables in memory: not hardened against
//! cache timing on shared machines; ChaCha20-Poly1305 is preferred where that matters.

use std::sync::OnceLock;

fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    while b != 0 {
        if b & 1 != 0 {
            p ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1b;
        }
        b >>= 1;
    }
    p
}

fn sbox() -> &'static [u8; 256] {
    static S: OnceLock<[u8; 256]> = OnceLock::new();
    S.get_or_init(|| {
        let mut s = [0u8; 256];
        for (x, out) in s.iter_mut().enumerate() {
            // the multiplicative inverse (0 for 0): x^254
            let mut inv = 1u8;
            let mut p = x as u8;
            let mut e = 254u32;
            while e > 0 {
                if e & 1 == 1 {
                    inv = gmul(inv, p);
                }
                p = gmul(p, p);
                e >>= 1;
            }
            if x == 0 {
                inv = 0;
            }
            let b = inv;
            *out = b ^ b.rotate_left(1) ^ b.rotate_left(2) ^ b.rotate_left(3) ^ b.rotate_left(4) ^ 0x63;
        }
        s
    })
}

/// An AES key, expanded: 128 or 256 bits.
pub struct Aes {
    rk: Vec<[u8; 16]>,
}

impl Aes {
    pub fn new(key: &[u8]) -> Aes {
        let s = sbox();
        let nk = key.len() / 4;
        let nr = nk + 6;
        let mut w: Vec<[u8; 4]> = key.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
        let mut rcon = 1u8;
        for i in nk..4 * (nr + 1) {
            let mut t = w[i - 1];
            if i % nk == 0 {
                t = [s[t[1] as usize] ^ rcon, s[t[2] as usize], s[t[3] as usize], s[t[0] as usize]];
                rcon = gmul(rcon, 2);
            } else if nk > 6 && i % nk == 4 {
                t = t.map(|b| s[b as usize]);
            }
            let p = w[i - nk];
            w.push([p[0] ^ t[0], p[1] ^ t[1], p[2] ^ t[2], p[3] ^ t[3]]);
        }
        let rk = w.chunks(4).map(|c| core::array::from_fn(|i| c[i / 4][i % 4])).collect();
        Aes { rk }
    }

    /// One block encrypted (FIPS 197 5.1).
    pub fn encrypt(&self, block: &[u8; 16]) -> [u8; 16] {
        let s = sbox();
        let nr = self.rk.len() - 1;
        let mut st: [u8; 16] = core::array::from_fn(|i| block[i] ^ self.rk[0][i]);
        for round in 1..=nr {
            // SubBytes and ShiftRows (column-major state: byte r + 4c)
            let mut t = [0u8; 16];
            for c in 0..4 {
                for r in 0..4 {
                    t[r + 4 * c] = s[st[r + 4 * ((c + r) % 4)] as usize];
                }
            }
            if round != nr {
                for c in 0..4 {
                    let a = [t[4 * c], t[4 * c + 1], t[4 * c + 2], t[4 * c + 3]];
                    t[4 * c] = gmul(a[0], 2) ^ gmul(a[1], 3) ^ a[2] ^ a[3];
                    t[4 * c + 1] = a[0] ^ gmul(a[1], 2) ^ gmul(a[2], 3) ^ a[3];
                    t[4 * c + 2] = a[0] ^ a[1] ^ gmul(a[2], 2) ^ gmul(a[3], 3);
                    t[4 * c + 3] = gmul(a[0], 3) ^ a[1] ^ a[2] ^ gmul(a[3], 2);
                }
            }
            st = core::array::from_fn(|i| t[i] ^ self.rk[round][i]);
        }
        st
    }
}

/// Multiplication in GF(2^128) as GCM defines it (SP 800-38D 6.3, bits reflected).
fn gf_mul(x: u128, y: u128) -> u128 {
    let mut z = 0u128;
    let mut v = y;
    for i in 0..128 {
        if (x >> (127 - i)) & 1 == 1 {
            z ^= v;
        }
        let lsb = v & 1;
        v >>= 1;
        if lsb == 1 {
            v ^= 0xe1 << 120;
        }
    }
    z
}

fn ghash(h: u128, aad: &[u8], ct: &[u8]) -> u128 {
    let mut y = 0u128;
    for part in [aad, ct] {
        for chunk in part.chunks(16) {
            let mut b = [0u8; 16];
            b[..chunk.len()].copy_from_slice(chunk);
            y = gf_mul(y ^ u128::from_be_bytes(b), h);
        }
    }
    let lens = ((aad.len() as u128 * 8) << 64) | (ct.len() as u128 * 8);
    gf_mul(y ^ lens, h)
}

fn ctr(aes: &Aes, j0: [u8; 16], data: &mut [u8]) {
    let mut ctrv = u32::from_be_bytes([j0[12], j0[13], j0[14], j0[15]]);
    for chunk in data.chunks_mut(16) {
        ctrv = ctrv.wrapping_add(1);
        let mut cb = j0;
        cb[12..].copy_from_slice(&ctrv.to_be_bytes());
        let ks = aes.encrypt(&cb);
        for (b, k) in chunk.iter_mut().zip(ks) {
            *b ^= k;
        }
    }
}

fn tag(aes: &Aes, j0: [u8; 16], aad: &[u8], ct: &[u8]) -> [u8; 16] {
    let h = u128::from_be_bytes(aes.encrypt(&[0; 16]));
    let s = ghash(h, aad, ct);
    (u128::from_be_bytes(aes.encrypt(&j0)) ^ s).to_be_bytes()
}

fn j0(nonce: &[u8; 12]) -> [u8; 16] {
    let mut j = [0u8; 16];
    j[..12].copy_from_slice(nonce);
    j[15] = 1;
    j
}

/// AES-GCM sealing with a 96-bit nonce: ciphertext then the 16-byte tag.
pub fn gcm_seal(key: &[u8], nonce: &[u8; 12], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let aes = Aes::new(key);
    let j = j0(nonce);
    let mut out = plain.to_vec();
    ctr(&aes, j, &mut out);
    let t = tag(&aes, j, aad, &out);
    out.extend_from_slice(&t);
    out
}

/// Opening: the plaintext, or None when the tag is wrong.
pub fn gcm_open(key: &[u8], nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < 16 {
        return None;
    }
    let aes = Aes::new(key);
    let j = j0(nonce);
    let (ct, t) = sealed.split_at(sealed.len() - 16);
    let want = tag(&aes, j, aad, ct);
    if want.iter().zip(t).fold(0u8, |a, (x, y)| a | (x ^ y)) != 0 {
        return None;
    }
    let mut out = ct.to_vec();
    ctr(&aes, j, &mut out);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex;

    #[test]
    fn the_sbox_from_its_definition() {
        let s = sbox();
        assert_eq!((s[0x00], s[0x01], s[0x53], s[0xff]), (0x63, 0x7c, 0xed, 0x16));
    }

    #[test]
    fn fips197_examples() {
        // Appendix C.1 and C.3
        let pt: [u8; 16] = core::array::from_fn(|i| (i as u8) * 0x11);
        let k128: Vec<u8> = (0..16).collect();
        assert_eq!(hex(&Aes::new(&k128).encrypt(&pt)), "69c4e0d86a7b0430d8cdb78070b4c55a");
        let k256: Vec<u8> = (0..32).collect();
        assert_eq!(hex(&Aes::new(&k256).encrypt(&pt)), "8ea2b7ca516745bfeafc49904b496089");
    }

    #[test]
    fn gcm_spec_test_cases() {
        // the GCM specification's test cases 1 and 2 (zero key, zero nonce)
        assert_eq!(hex(&gcm_seal(&[0; 16], &[0; 12], &[], &[])), "58e2fccefa7e3061367f1d57a4e7455a");
        assert_eq!(hex(&gcm_seal(&[0; 16], &[0; 12], &[], &[0; 16])), "0388dace60b6a392f328c2b971b2fe78ab6e47d42cec13bdf53a67b21257bddf");
        let s = gcm_seal(&[3; 16], &[9; 12], b"aad", "ใบไผ่".as_bytes());
        assert_eq!(gcm_open(&[3; 16], &[9; 12], b"aad", &s).as_deref(), Some("ใบไผ่".as_bytes()));
        let mut bad = s.clone();
        bad[0] ^= 1;
        assert_eq!(gcm_open(&[3; 16], &[9; 12], b"aad", &bad), None);
    }
}
