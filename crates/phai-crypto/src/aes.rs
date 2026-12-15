//! AES (FIPS 197) and GCM (NIST SP 800-38D): TLS_AES_128_GCM_SHA256, the cipher every TLS 1.3
//! server must accept (RFC 8446 9.1). The S-box is built at first use from its definition (the
//! inverse in GF(2^8) and the affine map), not typed in. Tables in memory: not hardened against
//! cache timing on shared machines; ChaCha20-Poly1305 is preferred where that matters.

use std::sync::OnceLock;

/// a b in GF(2^8), eight steps whatever the bytes, by masks rather than branches (a is the
/// state, a secret: phai-ssh's audit, 2026-12-09).
fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        p ^= a & (b & 1).wrapping_neg();
        let hi = a >> 7;
        a = (a << 1) ^ (0x1b & hi.wrapping_neg());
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

/// x * {02} in GF(2^8) (FIPS 197 4.2.1, xtime), by a mask rather than a branch.
#[inline(always)]
fn xtime(a: u8) -> u8 {
    (a << 1) ^ (0x1b & (a >> 7).wrapping_neg())
}

/// MixColumns (FIPS 197 5.1.3) on the column-major state, with xtime: {03}a = {02}a ^ a.
#[inline(always)]
fn mix_columns(t: &mut [u8; 16]) {
    for c in 0..4 {
        let [a0, a1, a2, a3] = [t[4 * c], t[4 * c + 1], t[4 * c + 2], t[4 * c + 3]];
        let all = a0 ^ a1 ^ a2 ^ a3;
        t[4 * c] = a0 ^ all ^ xtime(a0 ^ a1);
        t[4 * c + 1] = a1 ^ all ^ xtime(a1 ^ a2);
        t[4 * c + 2] = a2 ^ all ^ xtime(a2 ^ a3);
        t[4 * c + 3] = a3 ^ all ^ xtime(a3 ^ a0);
    }
}

/// InvMixColumns (FIPS 197 5.3.3): the inverse matrix is MixColumns' times {04}x^2 + {05}, so
/// each column first gets {04}(a0 ^ a2) and {04}(a1 ^ a3) added, then MixColumns.
#[inline(always)]
fn inv_mix_columns(t: &mut [u8; 16]) {
    for c in 0..4 {
        let u = xtime(xtime(t[4 * c] ^ t[4 * c + 2]));
        let v = xtime(xtime(t[4 * c + 1] ^ t[4 * c + 3]));
        t[4 * c] ^= u;
        t[4 * c + 1] ^= v;
        t[4 * c + 2] ^= u;
        t[4 * c + 3] ^= v;
    }
    mix_columns(t);
}

/// The inverse S-box (FIPS 197 5.3.2), built from the S-box.
fn inv_sbox() -> &'static [u8; 256] {
    static S: OnceLock<[u8; 256]> = OnceLock::new();
    S.get_or_init(|| {
        let s = sbox();
        let mut inv = [0u8; 256];
        for (x, &y) in s.iter().enumerate() {
            inv[y as usize] = x as u8;
        }
        inv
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
                mix_columns(&mut t);
            }
            st = core::array::from_fn(|i| t[i] ^ self.rk[round][i]);
        }
        st
    }

    /// One block decrypted: the inverse cipher (FIPS 197 5.3), for XTS (docs/disk-encryption.md).
    pub fn decrypt(&self, block: &[u8; 16]) -> [u8; 16] {
        let si = inv_sbox();
        let nr = self.rk.len() - 1;
        let mut st: [u8; 16] = core::array::from_fn(|i| block[i] ^ self.rk[nr][i]);
        for round in (0..nr).rev() {
            // InvShiftRows and InvSubBytes
            let mut t = [0u8; 16];
            for c in 0..4 {
                for r in 0..4 {
                    t[r + 4 * c] = si[st[r + 4 * ((c + 4 - r) % 4)] as usize];
                }
            }
            for i in 0..16 {
                t[i] ^= self.rk[round][i];
            }
            if round != 0 {
                inv_mix_columns(&mut t);
            }
            st = t;
        }
        st
    }
}

/// XTS-AES (IEEE 1619-2018; NIST SP 800-38E) on whole 16-byte blocks, as dm-crypt's
/// `aes-xts-plain64` uses it: the key is two AES keys of equal length (32 bytes for AES-128,
/// 64 for AES-256), the first for the data, the second for the tweak; `plain64`'s tweak is the
/// sector number, little-endian, in 16 bytes. Disk sectors are whole blocks, so ciphertext
/// stealing is not needed and lengths that are not are refused.
pub struct Xts {
    data: Aes,
    tweak: Aes,
}

impl Xts {
    /// None unless the key is 32 or 64 bytes.
    pub fn new(key: &[u8]) -> Option<Xts> {
        if key.len() != 32 && key.len() != 64 {
            return None;
        }
        let (k1, k2) = key.split_at(key.len() / 2);
        Some(Xts { data: Aes::new(k1), tweak: Aes::new(k2) })
    }

    /// The tweak of `plain64`'s IV for `sector`.
    pub fn plain64(sector: u64) -> [u8; 16] {
        let mut iv = [0u8; 16];
        iv[..8].copy_from_slice(&sector.to_le_bytes());
        iv
    }

    fn run(&self, iv: &[u8; 16], buf: &mut [u8], enc: bool) {
        assert!(buf.len() % 16 == 0, "XTS data unit must be whole 16-byte blocks");
        let mut t = u128::from_le_bytes(self.tweak.encrypt(iv));
        for chunk in buf.chunks_exact_mut(16) {
            let tb = t.to_le_bytes();
            let x: [u8; 16] = core::array::from_fn(|i| chunk[i] ^ tb[i]);
            let y = if enc { self.data.encrypt(&x) } else { self.data.decrypt(&x) };
            for i in 0..16 {
                chunk[i] = y[i] ^ tb[i];
            }
            // multiply by alpha in GF(2^128), little-endian (IEEE 1619 5.2)
            t = (t << 1) ^ (0x87 & (t >> 127).wrapping_neg());
        }
    }

    /// One data unit encrypted in place with tweak `iv`.
    pub fn encrypt(&self, iv: &[u8; 16], buf: &mut [u8]) {
        self.run(iv, buf, true)
    }

    /// One data unit decrypted in place with tweak `iv`.
    pub fn decrypt(&self, iv: &[u8; 16], buf: &mut [u8]) {
        self.run(iv, buf, false)
    }

    /// `buf` encrypted as dm-crypt's aes-xts-plain64 does: data units of `sector_size` bytes,
    /// the first at 512-byte sector `first`. The IV counts 512-byte sectors whatever the unit
    /// (dm-crypt without `iv_large_sectors`, as cryptsetup sets up LUKS2: tried on Alpine,
    /// crates/phai-luks/tools/interop.sh C), so a 4096-byte unit's IVs step by 8.
    pub fn encrypt_sectors(&self, first: u64, sector_size: usize, buf: &mut [u8]) {
        let step = (sector_size / 512).max(1) as u64;
        for (i, s) in buf.chunks_mut(sector_size).enumerate() {
            self.encrypt(&Xts::plain64(first + i as u64 * step), s);
        }
    }

    pub fn decrypt_sectors(&self, first: u64, sector_size: usize, buf: &mut [u8]) {
        let step = (sector_size / 512).max(1) as u64;
        for (i, s) in buf.chunks_mut(sector_size).enumerate() {
            self.decrypt(&Xts::plain64(first + i as u64 * step), s);
        }
    }
}

/// Multiplication in GF(2^128) as GCM defines it (SP 800-38D 6.3, bits reflected).
fn gf_mul(x: u128, y: u128) -> u128 {
    let mut z = 0u128;
    let mut v = y;
    // masks, not branches: x and v carry H, GHASH's secret key (phai-ssh's audit, 2026-12-09)
    for i in 0..128 {
        z ^= v & ((x >> (127 - i)) & 1).wrapping_neg();
        let lsb = v & 1;
        v = (v >> 1) ^ ((0xe1u128 << 120) & lsb.wrapping_neg());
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

/// AES-CCM (NIST SP 800-38C; RFC 3610): a nonce of 7 to 13 bytes, a tag of 4 to 16 (even);
/// SMB 3 uses 11 and 16. Sealing gives the ciphertext then the tag.
pub fn ccm_seal(key: &[u8], nonce: &[u8], aad: &[u8], plain: &[u8], tag_len: usize) -> Vec<u8> {
    assert!((7..=13).contains(&nonce.len()) && (4..=16).contains(&tag_len) && tag_len % 2 == 0);
    let aes = Aes::new(key);
    let t = ccm_mac(&aes, nonce, aad, plain, tag_len);
    let mut out = plain.to_vec();
    ccm_ctr(&aes, nonce, &mut out);
    let s0 = aes.encrypt(&ccm_block(nonce, 0));
    out.extend((0..tag_len).map(|i| t[i] ^ s0[i]));
    out
}

/// Opening CCM: the plaintext, or None when the tag is wrong (or the sizes cannot be).
pub fn ccm_open(key: &[u8], nonce: &[u8], aad: &[u8], sealed: &[u8], tag_len: usize) -> Option<Vec<u8>> {
    if !(7..=13).contains(&nonce.len()) || !(4..=16).contains(&tag_len) || tag_len % 2 != 0 || sealed.len() < tag_len {
        return None;
    }
    let aes = Aes::new(key);
    let (ct, t) = sealed.split_at(sealed.len() - tag_len);
    let mut out = ct.to_vec();
    ccm_ctr(&aes, nonce, &mut out);
    let want = ccm_mac(&aes, nonce, aad, &out, tag_len);
    let s0 = aes.encrypt(&ccm_block(nonce, 0));
    if (0..tag_len).fold(0u8, |a, i| a | (want[i] ^ s0[i] ^ t[i])) != 0 {
        return None;
    }
    Some(out)
}

/// The counter block A_i (SP 800-38C A.3): the size of the length field less one, the nonce, i.
fn ccm_block(nonce: &[u8], i: u64) -> [u8; 16] {
    let q = 15 - nonce.len();
    let mut a = [0u8; 16];
    a[0] = (q - 1) as u8;
    a[1..1 + nonce.len()].copy_from_slice(nonce);
    let be = i.to_be_bytes();
    a[16 - q.min(8)..].copy_from_slice(&be[8 - q.min(8)..]);
    a
}

fn ccm_ctr(aes: &Aes, nonce: &[u8], data: &mut [u8]) {
    for (i, chunk) in data.chunks_mut(16).enumerate() {
        let ks = aes.encrypt(&ccm_block(nonce, i as u64 + 1));
        for (b, k) in chunk.iter_mut().zip(ks) {
            *b ^= k;
        }
    }
}

/// CBC-MAC over B0, the associated data with its length, and the payload (SP 800-38C A.2).
fn ccm_mac(aes: &Aes, nonce: &[u8], aad: &[u8], plain: &[u8], tag_len: usize) -> [u8; 16] {
    let q = 15 - nonce.len();
    let mut b0 = [0u8; 16];
    b0[0] = (u8::from(!aad.is_empty()) << 6) | ((((tag_len - 2) / 2) as u8) << 3) | (q - 1) as u8;
    b0[1..1 + nonce.len()].copy_from_slice(nonce);
    let n = (plain.len() as u64).to_be_bytes();
    b0[16 - q.min(8)..].copy_from_slice(&n[8 - q.min(8)..]);
    let mut x = aes.encrypt(&b0);
    let absorb = |x: &mut [u8; 16], data: &[u8]| {
        for chunk in data.chunks(16) {
            for (a, b) in x.iter_mut().zip(chunk) {
                *a ^= b;
            }
            *x = aes.encrypt(x);
        }
    };
    if !aad.is_empty() {
        let mut a = if aad.len() < 0xff00 {
            (aad.len() as u16).to_be_bytes().to_vec()
        } else if (aad.len() as u64) < 1 << 32 {
            [&[0xff, 0xfe][..], &(aad.len() as u32).to_be_bytes()].concat()
        } else {
            [&[0xff, 0xff][..], &(aad.len() as u64).to_be_bytes()].concat()
        };
        a.extend_from_slice(aad);
        a.resize(a.len().div_ceil(16) * 16, 0);
        absorb(&mut x, &a);
    }
    // the payload, its last block padded with zeros
    let whole = plain.len() / 16 * 16;
    absorb(&mut x, &plain[..whole]);
    if whole < plain.len() {
        let mut last = [0u8; 16];
        last[..plain.len() - whole].copy_from_slice(&plain[whole..]);
        absorb(&mut x, &last);
    }
    x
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

    #[test]
    fn ccm_sp800_38c_and_rfc3610() {
        let unhex = |t: &str| (0..t.len()).step_by(2).map(|i| u8::from_str_radix(&t[i..i + 2], 16).unwrap()).collect::<Vec<u8>>();
        let k = unhex("404142434445464748494a4b4c4d4e4f");
        let p = |a: u8, b: u8| (a..=b).collect::<Vec<u8>>();
        // SP 800-38C appendix C, examples 1 to 3
        assert_eq!(hex(&ccm_seal(&k, &p(0x10, 0x16), &p(0, 7), &p(0x20, 0x23), 4)), "7162015b4dac255d");
        assert_eq!(hex(&ccm_seal(&k, &p(0x10, 0x17), &p(0, 15), &p(0x20, 0x2f), 6)), "d2a1f0e051ea5f62081a7792073d593d1fc64fbfaccd");
        assert_eq!(hex(&ccm_seal(&k, &p(0x10, 0x1b), &p(0, 19), &p(0x20, 0x37), 8)), "e3b201a9f5b71a7a9b1ceaeccd97e70b6176aad9a4428aa5484392fbc1b09951");
        // RFC 3610 packet vector 1: a 13-byte nonce, 8 bytes in the clear before, an 8-byte tag
        let k3 = p(0xc0, 0xcf);
        let n3 = unhex("00000003020100a0a1a2a3a4a5");
        let sealed = ccm_seal(&k3, &n3, &p(0, 7), &p(8, 0x1e), 8);
        assert_eq!(hex(&sealed), "588c979a61c663d2f066d0c2c0f989806d5f6b61dac38417e8d12cfdf926e0");
        assert_eq!(ccm_open(&k3, &n3, &p(0, 7), &sealed, 8), Some(p(8, 0x1e)));
        // SMB 3's sizes, both ways; one bit changed anywhere: refused
        let s = ccm_seal(&[7; 16], &[1; 11], &[2; 32], "ปล้องไผ่".as_bytes(), 16);
        assert_eq!(ccm_open(&[7; 16], &[1; 11], &[2; 32], &s, 16).as_deref(), Some("ปล้องไผ่".as_bytes()));
        for at in [0, s.len() - 1] {
            let mut bad = s.clone();
            bad[at] ^= 1;
            assert_eq!(ccm_open(&[7; 16], &[1; 11], &[2; 32], &bad, 16), None);
        }
        assert_eq!(ccm_open(&[7; 16], &[1; 11], &[3; 32], &s, 16), None, "the associated data is checked");
        assert_eq!(ccm_open(&[7; 16], &[1; 11], &[2; 32], &s[..5], 16), None);
        // AES-256 and an empty message
        let e = ccm_seal(&[9; 32], &[4; 11], &[], &[], 16);
        assert_eq!(ccm_open(&[9; 32], &[4; 11], &[], &e, 16), Some(vec![]));
    }

    /// FIPS 197 Appendix C.1 and C.3: one block each way, AES-128 and AES-256.
    #[test]
    fn decrypt_fips197() {
        let pt: [u8; 16] = core::array::from_fn(|i| (i as u8) * 0x11);
        for (key, ct) in [
            ((0..16u8).collect::<Vec<u8>>(), "69c4e0d86a7b0430d8cdb78070b4c55a"),
            ((0..32u8).collect::<Vec<u8>>(), "8ea2b7ca516745bfeafc49904b496089"),
        ] {
            let a = Aes::new(&key);
            let c = a.encrypt(&pt);
            assert_eq!(hex(&c), ct);
            assert_eq!(a.decrypt(&c), pt);
        }
    }

    /// IEEE 1619 vectors 1-3 (XTS-AES-128, one 32-byte data unit), and an AES-256 sector of
    /// 512 bytes against XTS built on OpenSSL's AES-256-ECB with the tweak arithmetic done apart
    /// (a reference program for the cipher); each decrypts back.
    #[test]
    fn xts_ieee1619() {
        let cases: [(Vec<u8>, u64, [u8; 32], &str); 3] = [
            (vec![0; 32], 0, [0; 32], "917cf69ebd68b2ec9b9fe9a3eadda692cd43d2f59598ed858c02c2652fbf922e"),
            ([[0x11u8; 16], [0x22; 16]].concat(), 0x3333333333, [0x44; 32], "c454185e6a16936e39334038acef838bfb186fff7480adc4289382ecd6d394f0"),
            (
                [&[0xff, 0xfe, 0xfd, 0xfc, 0xfb, 0xfa, 0xf9, 0xf8, 0xf7, 0xf6, 0xf5, 0xf4, 0xf3, 0xf2, 0xf1, 0xf0][..], &[0x22; 16]].concat(),
                0x3333333333,
                [0x44; 32],
                "af85336b597afc1a900b2eb21ec949d292df4c047e0b21532186a5971a227a89",
            ),
        ];
        for (key, unit, pt, ct) in cases {
            let x = Xts::new(&key).unwrap();
            let mut b = pt;
            x.encrypt(&Xts::plain64(unit), &mut b);
            assert_eq!(hex(&b), ct);
            x.decrypt(&Xts::plain64(unit), &mut b);
            assert_eq!(b, pt);
        }
        let key: Vec<u8> = (0..64u8).collect();
        let data: Vec<u8> = (0..512u32).map(|i| ((i * 13 + 7) % 256) as u8).collect();
        let x = Xts::new(&key).unwrap();
        let mut b = data.clone();
        x.encrypt_sectors(123456789, 512, &mut b);
        assert_eq!(hex(&b[..16]), "728aa659853b511531262923bae130e4");
        assert_eq!(hex(&crate::Sha256::digest(&b)), "5f92174210c782f3b0ff94bea510f1934c42e85b6490c776e395e604982a41ca");
        x.decrypt_sectors(123456789, 512, &mut b);
        assert_eq!(b, data);
        assert!(Xts::new(&[0; 48]).is_none());
    }
}
