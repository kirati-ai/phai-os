//! LUKS's anti-forensic splitter (LUKS1 On-Disk Format 2.4, "AF-Splitter"; LUKS2 3.2.4, type
//! `luks1`): a key spread over `stripes` blocks so that losing any one block of the keyslot's
//! area loses the key. Split takes random stripes from the kernel and the last one is chosen so
//! that merging gives the key back.

use alloc::{vec, vec::Vec};
use crate::pbkdf2::Hash;

/// The diffusion H1 (LUKS1 2.4): the block hashed in digest-sized pieces, each prefixed with its
/// index as a 32-bit big-endian number; a last short piece takes only its own length.
fn diffuse(h: Hash, block: &mut [u8]) {
    let ds = h.len();
    let len = block.len();
    let mut out = vec![0u8; len];
    for (i, (src, dst)) in block.chunks(ds).zip(out.chunks_mut(ds)).enumerate() {
        let d = h.digest(&[&(i as u32).to_be_bytes(), src]);
        dst.copy_from_slice(&d[..dst.len()]);
    }
    block.copy_from_slice(&out);
    out.fill(0);
}

/// The key back from its `stripes` blocks (`split` is `key.len() * stripes` bytes).
pub fn merge(h: Hash, split: &[u8], key_len: usize, stripes: usize) -> Option<Vec<u8>> {
    if key_len == 0 || stripes == 0 || split.len() != key_len.checked_mul(stripes)? {
        return None;
    }
    let mut buf = vec![0u8; key_len];
    for s in 0..stripes - 1 {
        for (b, x) in buf.iter_mut().zip(&split[s * key_len..(s + 1) * key_len]) {
            *b ^= x;
        }
        diffuse(h, &mut buf);
    }
    for (b, x) in buf.iter_mut().zip(&split[(stripes - 1) * key_len..]) {
        *b ^= x;
    }
    Some(buf)
}

/// `key` spread over `stripes` blocks; `random` fills the first `stripes - 1` (the kernel's
/// random in use; a test may give its own).
pub fn split(h: Hash, key: &[u8], stripes: usize, random: &mut dyn FnMut(&mut [u8])) -> Vec<u8> {
    assert!(stripes >= 1 && !key.is_empty());
    let n = key.len();
    let mut out = vec![0u8; n * stripes];
    random(&mut out[..n * (stripes - 1)]);
    let mut buf = vec![0u8; n];
    for s in 0..stripes - 1 {
        for (b, x) in buf.iter_mut().zip(&out[s * n..(s + 1) * n]) {
            *b ^= x;
        }
        diffuse(h, &mut buf);
    }
    for (i, b) in buf.iter().enumerate() {
        out[(stripes - 1) * n + i] = b ^ key[i];
    }
    buf.fill(0);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counter() -> impl FnMut(&mut [u8]) {
        let mut n = 0u8;
        move |b: &mut [u8]| {
            for x in b {
                n = n.wrapping_mul(31).wrapping_add(17);
                *x = n;
            }
        }
    }

    /// Split then merge gives the key back for every hash, short keys (a last short digest
    /// piece) and LUKS's 4000 stripes.
    #[test]
    fn round_trip() {
        for h in [Hash::Sha1, Hash::Sha256, Hash::Sha512] {
            for len in [16usize, 20, 33, 64] {
                let key: Vec<u8> = (0..len as u8).collect();
                let s = split(h, &key, 4000, &mut counter());
                assert_eq!(s.len(), len * 4000);
                assert_eq!(merge(h, &s, len, 4000).unwrap(), key, "{h:?} {len}");
                // one changed byte anywhere loses the key
                let mut bad = s.clone();
                bad[len * 1234] ^= 1;
                assert_ne!(merge(h, &bad, len, 4000).unwrap(), key);
            }
        }
        assert!(merge(Hash::Sha256, &[0; 10], 3, 4).is_none());
    }

    /// The diffusion by hand for two stripes: merge = H1(s0) XOR s1, H1 = per-piece hashes.
    #[test]
    fn diffusion_by_definition() {
        let s0: Vec<u8> = (100..140u8).collect();
        let s1: Vec<u8> = (0..40u8).collect();
        let mut want = Hash::Sha256.digest(&[&0u32.to_be_bytes(), &s0[..32]]);
        want.extend_from_slice(&Hash::Sha256.digest(&[&1u32.to_be_bytes(), &s0[32..]])[..8]);
        for (w, x) in want.iter_mut().zip(&s1) {
            *w ^= x;
        }
        assert_eq!(merge(Hash::Sha256, &[s0, s1].concat(), 40, 2).unwrap(), want);
    }
}
