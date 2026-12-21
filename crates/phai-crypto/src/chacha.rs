//! ChaCha20, Poly1305 and their AEAD construction, from RFC 8439 (sections 2.3-2.8), plus
//! HChaCha20 and XChaCha20-Poly1305 (draft-irtf-cfrg-xchacha, for WireGuard's 24-byte cookie
//! nonces): fast without AES instructions, which old machines lack.

use alloc::vec::Vec;

fn quarter(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(7);
}

/// One 64-byte block of key stream (RFC 8439 2.3).
pub fn block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let w = |b: &[u8], i: usize| u32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
    let mut s = [0x61707865, 0x3320646e, 0x79622d32, 0x6b206574, w(key, 0), w(key, 1), w(key, 2), w(key, 3), w(key, 4), w(key, 5), w(key, 6), w(key, 7), counter, w(nonce, 0), w(nonce, 1), w(nonce, 2)];
    let start = s;
    for _ in 0..10 {
        quarter(&mut s, 0, 4, 8, 12);
        quarter(&mut s, 1, 5, 9, 13);
        quarter(&mut s, 2, 6, 10, 14);
        quarter(&mut s, 3, 7, 11, 15);
        quarter(&mut s, 0, 5, 10, 15);
        quarter(&mut s, 1, 6, 11, 12);
        quarter(&mut s, 2, 7, 8, 13);
        quarter(&mut s, 3, 4, 9, 14);
    }
    let mut out = [0u8; 64];
    for i in 0..16 {
        out[i * 4..i * 4 + 4].copy_from_slice(&s[i].wrapping_add(start[i]).to_le_bytes());
    }
    // the state held the key
    let mut start = start;
    crate::wipe(&mut s);
    crate::wipe(&mut start);
    out
}

/// The most bytes one nonce encrypts from block 1 on: 2^32 - 1 blocks of 64 (RFC 8439 2.8).
pub const MAX_LEN: u64 = ((1u64 << 32) - 1) * 64;

/// ChaCha20 over `data` in place, the key stream starting at block `counter` (RFC 8439 2.4).
/// The 32-bit block counter never wraps: more data than it can count is refused (a panic: the
/// caller asked for a key stream used twice).
pub fn xor(key: &[u8; 32], counter: u32, nonce: &[u8; 12], data: &mut [u8]) {
    assert!(data.len().div_ceil(64) as u64 <= (1u64 << 32) - counter as u64, "ChaCha20: more data than the block counter can count");
    for (i, chunk) in data.chunks_mut(64).enumerate() {
        let mut ks = block(key, counter.wrapping_add(i as u32), nonce);
        for (b, k) in chunk.iter_mut().zip(ks) {
            *b ^= k;
        }
        crate::zeroize(&mut ks);
    }
}

/// Poly1305 (RFC 8439 2.5): a one-time 16-byte tag of `msg` under a 32-byte key, in 26-bit limbs.
pub fn poly1305(key: &[u8; 32], msg: &[u8]) -> [u8; 16] {
    let le = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    // r clamped (2.5)
    let r0 = le(&key[0..]) & 0x3ffffff;
    let r1 = (le(&key[3..]) >> 2) & 0x3ffff03;
    let r2 = (le(&key[6..]) >> 4) & 0x3ffc0ff;
    let r3 = (le(&key[9..]) >> 6) & 0x3f03fff;
    let r4 = (le(&key[12..]) >> 8) & 0x00fffff;
    let (s1, s2, s3, s4) = (r1 * 5, r2 * 5, r3 * 5, r4 * 5);
    let (mut h0, mut h1, mut h2, mut h3, mut h4) = (0u32, 0u32, 0u32, 0u32, 0u32);
    for chunk in msg.chunks(16) {
        let mut b = [0u8; 17];
        b[..chunk.len()].copy_from_slice(chunk);
        b[chunk.len()] = 1;
        h0 += le(&b[0..]) & 0x3ffffff;
        h1 += (le(&b[3..]) >> 2) & 0x3ffffff;
        h2 += (le(&b[6..]) >> 4) & 0x3ffffff;
        h3 += (le(&b[9..]) >> 6) & 0x3ffffff;
        h4 += (le(&b[12..]) >> 8) | ((b[16] as u32) << 24);
        let m = |a: u32, b: u32| a as u64 * b as u64;
        let d0 = m(h0, r0) + m(h1, s4) + m(h2, s3) + m(h3, s2) + m(h4, s1);
        let mut d1 = m(h0, r1) + m(h1, r0) + m(h2, s4) + m(h3, s3) + m(h4, s2);
        let mut d2 = m(h0, r2) + m(h1, r1) + m(h2, r0) + m(h3, s4) + m(h4, s3);
        let mut d3 = m(h0, r3) + m(h1, r2) + m(h2, r1) + m(h3, r0) + m(h4, s4);
        let mut d4 = m(h0, r4) + m(h1, r3) + m(h2, r2) + m(h3, r1) + m(h4, r0);
        let mut c = (d0 >> 26) as u32;
        h0 = d0 as u32 & 0x3ffffff;
        d1 += c as u64;
        c = (d1 >> 26) as u32;
        h1 = d1 as u32 & 0x3ffffff;
        d2 += c as u64;
        c = (d2 >> 26) as u32;
        h2 = d2 as u32 & 0x3ffffff;
        d3 += c as u64;
        c = (d3 >> 26) as u32;
        h3 = d3 as u32 & 0x3ffffff;
        d4 += c as u64;
        c = (d4 >> 26) as u32;
        h4 = d4 as u32 & 0x3ffffff;
        h0 += c * 5;
        c = h0 >> 26;
        h0 &= 0x3ffffff;
        h1 += c;
    }
    // full carry, then h - p if h >= p
    let mut c = h1 >> 26;
    h1 &= 0x3ffffff;
    h2 += c;
    c = h2 >> 26;
    h2 &= 0x3ffffff;
    h3 += c;
    c = h3 >> 26;
    h3 &= 0x3ffffff;
    h4 += c;
    c = h4 >> 26;
    h4 &= 0x3ffffff;
    h0 += c * 5;
    c = h0 >> 26;
    h0 &= 0x3ffffff;
    h1 += c;
    let mut g0 = h0.wrapping_add(5);
    c = g0 >> 26;
    g0 &= 0x3ffffff;
    let mut g1 = h1.wrapping_add(c);
    c = g1 >> 26;
    g1 &= 0x3ffffff;
    let mut g2 = h2.wrapping_add(c);
    c = g2 >> 26;
    g2 &= 0x3ffffff;
    let mut g3 = h3.wrapping_add(c);
    c = g3 >> 26;
    g3 &= 0x3ffffff;
    let g4 = h4.wrapping_add(c).wrapping_sub(1 << 26);
    // g4's top bit clear: h >= p, take g
    let mask = crate::hidden(g4 >> 31).wrapping_sub(1);
    let (h0, h1, h2, h3, h4) = ((h0 & !mask) | (g0 & mask), (h1 & !mask) | (g1 & mask), (h2 & !mask) | (g2 & mask), (h3 & !mask) | (g3 & mask), (h4 & !mask) | (g4 & mask));
    // h as 128 bits, plus s
    let w0 = (h0 | (h1 << 26)) as u64;
    let w1 = ((h1 >> 6) | (h2 << 20)) as u64;
    let w2 = ((h2 >> 12) | (h3 << 14)) as u64;
    let w3 = ((h3 >> 18) | (h4 << 8)) as u64;
    let mut f = w0 + le(&key[16..]) as u64;
    let o0 = f as u32;
    f = w1 + le(&key[20..]) as u64 + (f >> 32);
    let o1 = f as u32;
    f = w2 + le(&key[24..]) as u64 + (f >> 32);
    let o2 = f as u32;
    f = w3 + le(&key[28..]) as u64 + (f >> 32);
    let o3 = f as u32;
    let mut out = [0u8; 16];
    for (i, o) in [o0, o1, o2, o3].iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&o.to_le_bytes());
    }
    out
}

fn aead_tag(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], ct: &[u8]) -> [u8; 16] {
    let mut first = block(key, 0, nonce);
    let mut otk: [u8; 32] = first[..32].try_into().unwrap_or([0; 32]);
    crate::zeroize(&mut first);
    let pad = |v: &mut Vec<u8>| {
        while v.len() % 16 != 0 {
            v.push(0);
        }
    };
    let mut m = aad.to_vec();
    pad(&mut m);
    m.extend_from_slice(ct);
    pad(&mut m);
    m.extend_from_slice(&(aad.len() as u64).to_le_bytes());
    m.extend_from_slice(&(ct.len() as u64).to_le_bytes());
    let tag = poly1305(&otk, &m);
    // the one-time key is used once and wiped
    crate::zeroize(&mut otk);
    tag
}

/// ChaCha20-Poly1305 sealing (RFC 8439 2.8): the ciphertext with its 16-byte tag after it.
pub fn seal(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let mut out = plain.to_vec();
    xor(key, 1, nonce, &mut out);
    let tag = aead_tag(key, nonce, aad, &out);
    out.extend_from_slice(&tag);
    out
}

/// Opening: the plaintext, or None when the tag is wrong (nothing is decrypted then).
pub fn open(key: &[u8; 32], nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < 16 || (sealed.len() - 16) as u64 > MAX_LEN {
        return None;
    }
    let (ct, tag) = sealed.split_at(sealed.len() - 16);
    let want = aead_tag(key, nonce, aad, ct);
    if want.iter().zip(tag).fold(0u8, |a, (x, y)| a | (x ^ y)) != 0 {
        return None;
    }
    let mut out = ct.to_vec();
    xor(key, 1, nonce, &mut out);
    Some(out)
}

/// HChaCha20 (draft-irtf-cfrg-xchacha 2.2): derives a 32-byte subkey from `key` and a 16-byte
/// nonce using 20 ChaCha rounds without the final state addition.
pub fn hchacha20(key: &[u8; 32], nonce: &[u8; 16]) -> [u8; 32] {
    let w = |b: &[u8], i: usize| u32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]);
    let mut s = [
        0x61707865, 0x3320646e, 0x79622d32, 0x6b206574,
        w(key, 0), w(key, 1), w(key, 2), w(key, 3),
        w(key, 4), w(key, 5), w(key, 6), w(key, 7),
        w(nonce, 0), w(nonce, 1), w(nonce, 2), w(nonce, 3),
    ];
    for _ in 0..10 {
        quarter(&mut s, 0, 4, 8, 12);
        quarter(&mut s, 1, 5, 9, 13);
        quarter(&mut s, 2, 6, 10, 14);
        quarter(&mut s, 3, 7, 11, 15);
        quarter(&mut s, 0, 5, 10, 15);
        quarter(&mut s, 1, 6, 11, 12);
        quarter(&mut s, 2, 7, 8, 13);
        quarter(&mut s, 3, 4, 9, 14);
    }
    let mut out = [0u8; 32];
    for (i, &word) in [s[0], s[1], s[2], s[3], s[12], s[13], s[14], s[15]].iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

/// XChaCha20-Poly1305 sealing (draft-irtf-cfrg-xchacha 2.3): 24-byte nonce, ciphertext + 16-byte tag.
pub fn xseal(key: &[u8; 32], nonce: &[u8; 24], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let n16: [u8; 16] = nonce[..16].try_into().unwrap_or([0; 16]);
    let mut subkey = hchacha20(key, &n16);
    let mut n12 = [0u8; 12];
    n12[4..12].copy_from_slice(&nonce[16..24]);
    let out = seal(&subkey, &n12, aad, plain);
    subkey.fill(0);
    out
}

/// XChaCha20-Poly1305 opening: plaintext, or None when the tag is wrong.
pub fn xopen(key: &[u8; 32], nonce: &[u8; 24], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    let n16: [u8; 16] = nonce[..16].try_into().unwrap_or([0; 16]);
    let mut subkey = hchacha20(key, &n16);
    let mut n12 = [0u8; 12];
    n12[4..12].copy_from_slice(&nonce[16..24]);
    let out = open(&subkey, &n12, aad, sealed);
    subkey.fill(0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn poly1305_rfc8439() {
        // 2.5.2
        let key: [u8; 32] = unhex("85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b").try_into().unwrap();
        assert_eq!(hex(&poly1305(&key, b"Cryptographic Forum Research Group")), "a8061dc1305136c6c22b8baf0c0127a9");
    }

    #[test]
    fn chacha20_block_rfc8439() {
        // 2.3.2: key 00..1f, nonce 00 00 00 09 00 00 00 4a 00 00 00 00, counter 1
        let key: [u8; 32] = core::array::from_fn(|i| i as u8);
        let nonce = [0, 0, 0, 9, 0, 0, 0, 0x4a, 0, 0, 0, 0];
        let b = block(&key, 1, &nonce);
        assert_eq!(hex(&b[..16]), "10f1e7e4d13b5915500fdd1fa32071c4");
    }

    #[test]
    fn aead_round_trip_and_tamper() {
        let key = [7u8; 32];
        let nonce = [1u8; 12];
        let msg = "ไผ่ปลอดภัย: TLS 1.3 needs this to be right".as_bytes();
        let s = seal(&key, &nonce, b"header", msg);
        assert_eq!(s.len(), msg.len() + 16);
        assert_eq!(open(&key, &nonce, b"header", &s).as_deref(), Some(msg));
        let mut bad = s.clone();
        bad[3] ^= 1;
        assert_eq!(open(&key, &nonce, b"header", &bad), None, "a changed byte is refused");
        assert_eq!(open(&key, &nonce, b"other", &s), None, "other associated data is refused");
    }

    #[test]
    fn hchacha20_and_xchacha20_poly1305_vectors() {
        // draft-irtf-cfrg-xchacha 2.2.1
        let key: [u8; 32] = core::array::from_fn(|i| i as u8);
        let n16: [u8; 16] = unhex("000000090000004a0000000031415927").try_into().unwrap();
        assert_eq!(
            hex(&hchacha20(&key, &n16)),
            "82413b4227b27bfed30e42508a877d73a0f9e4d58a74a853c12ec41326d3ecdc"
        );

        // draft-irtf-cfrg-xchacha Appendix A.3.1
        let aead_key: [u8; 32] = core::array::from_fn(|i| 0x80 + i as u8);
        let nonce: [u8; 24] = core::array::from_fn(|i| 0x40 + i as u8);
        let aad = unhex("50515253c0c1c2c3c4c5c6c7");
        let plain = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let sealed = xseal(&aead_key, &nonce, &aad, plain);
        assert_eq!(
            hex(&sealed[..32]),
            "bd6d179d3e83d43b9576579493c0e939572a1700252bfaccbed2902c21396cbb"
        );
        assert_eq!(hex(&sealed[sealed.len() - 16..]), "c0875924c1c7987947deafd8780acf49");
        assert_eq!(xopen(&aead_key, &nonce, &aad, &sealed).as_deref(), Some(&plain[..]));
        let mut tampered = sealed.clone();
        tampered[0] ^= 0x80;
        assert_eq!(xopen(&aead_key, &nonce, &aad, &tampered), None);
    }
}
