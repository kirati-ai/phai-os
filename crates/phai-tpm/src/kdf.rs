//! The TPM's key derivations and its parameter cipher (Part 1 11.4.10 and 21.3).

use phai_crypto::aes::Aes;
use phai_crypto::Sha256;

/// KDFa (Part 1 11.4.10.2; NIST SP 800-108's counter mode with HMAC-SHA256):
/// HMAC(key, i || label || 00h || contextU || contextV || bits), i from 1, until `len` bytes.
pub fn kdfa(key: &[u8], label: &str, context_u: &[u8], context_v: &[u8], len: usize) -> Vec<u8> {
    let bits = (len as u32 * 8).to_be_bytes();
    let mut out = Vec::with_capacity(len + 32);
    let mut i = 1u32;
    while out.len() < len {
        let mut m = i.to_be_bytes().to_vec();
        m.extend_from_slice(label.as_bytes());
        m.push(0);
        m.extend_from_slice(context_u);
        m.extend_from_slice(context_v);
        m.extend_from_slice(&bits);
        out.extend_from_slice(&phai_crypto::mac::hmac_sha256(key, &m));
        i += 1;
    }
    out.truncate(len);
    out
}

/// KDFe (Part 1 11.4.10.3; NIST SP 800-56A's concatenation KDF with SHA-256):
/// H(i || Z || label || 00h || partyUInfo || partyVInfo), i from 1, until `len` bytes.
pub fn kdfe(z: &[u8], label: &str, party_u: &[u8], party_v: &[u8], len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 32);
    let mut i = 1u32;
    while out.len() < len {
        let mut h = Sha256::new();
        h.update(&i.to_be_bytes());
        h.update(z);
        h.update(label.as_bytes());
        h.update(&[0]);
        h.update(party_u);
        h.update(party_v);
        out.extend_from_slice(&h.finish());
        i += 1;
    }
    out.truncate(len);
    out
}

/// AES-128 in CFB mode with a full-block feedback (NIST SP 800-38A 6.3, CFB128), in place; the
/// last block may be short.
pub fn cfb(key: &[u8; 16], iv: &[u8; 16], data: &mut [u8], encrypt: bool) {
    let aes = Aes::new(key);
    let mut feedback = *iv;
    for block in data.chunks_mut(16) {
        let stream = aes.encrypt(&feedback);
        let mut next = [0u8; 16];
        for (i, b) in block.iter_mut().enumerate() {
            let c_in = *b;
            *b ^= stream[i];
            next[i] = if encrypt { *b } else { c_in };
        }
        feedback = next;
    }
}
