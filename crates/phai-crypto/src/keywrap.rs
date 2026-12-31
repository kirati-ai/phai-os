//! AES Key Wrap (RFC 3394): how WPA2's access point gives the group's key (IEEE 802.11, 12.7.2).

use crate::aes::Aes;
use alloc::vec::Vec;

const IV: u64 = 0xA6A6_A6A6_A6A6_A6A6;

/// The most one wrap holds here: EAPOL-Key data is far shorter, and the counter below stays small.
pub const MOST: usize = 4096;

fn fits(n: usize) -> bool {
    n >= 16 && n <= MOST && n % 8 == 0
}

/// `plain` (16 bytes or more, in eights) wrapped under `kek` (16 or 32 bytes); 8 bytes longer.
pub fn wrap(kek: &[u8], plain: &[u8]) -> Option<Vec<u8>> {
    if !fits(plain.len()) {
        return None;
    }
    let aes = Aes::try_new(kek)?;
    let mut out = Vec::with_capacity(plain.len() + 8);
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(plain);
    let (mut a, n) = (IV, plain.len() / 8);
    for j in 0..6 {
        for i in 1..=n {
            let mut b = [0u8; 16];
            b[..8].copy_from_slice(&a.to_be_bytes());
            b[8..].copy_from_slice(&out[i * 8..i * 8 + 8]);
            let mut b = aes.encrypt(&b);
            a = be(&b[..8]) ^ (n * j + i) as u64;
            out[i * 8..i * 8 + 8].copy_from_slice(&b[8..]);
            crate::zeroize(&mut b);
        }
    }
    out[..8].copy_from_slice(&a.to_be_bytes());
    Some(out)
}

/// What [`wrap`] made, opened; nothing when the key is another or a bit was changed.
pub fn unwrap(kek: &[u8], wrapped: &[u8]) -> Option<Vec<u8>> {
    if !fits(wrapped.len().checked_sub(8)?) {
        return None;
    }
    let aes = Aes::try_new(kek)?;
    let mut out = wrapped[8..].to_vec();
    let (mut a, n) = (be(&wrapped[..8]), out.len() / 8);
    for j in (0..6).rev() {
        for i in (1..=n).rev() {
            let at = (i - 1) * 8;
            let mut b = [0u8; 16];
            b[..8].copy_from_slice(&(a ^ (n * j + i) as u64).to_be_bytes());
            b[8..].copy_from_slice(&out[at..at + 8]);
            let mut b = aes.decrypt(&b);
            a = be(&b[..8]);
            out[at..at + 8].copy_from_slice(&b[8..]);
            crate::zeroize(&mut b);
        }
    }
    if a ^ IV != 0 {
        crate::zeroize(&mut out);
        return None;
    }
    Some(out)
}

fn be(b: &[u8]) -> u64 {
    b.iter().fold(0, |v, x| v << 8 | *x as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    /// RFC 3394, 4.1 and 4.6.
    #[test]
    fn the_rfcs_own() {
        for (kek, plain, wrapped) in [
            ("000102030405060708090A0B0C0D0E0F", "00112233445566778899AABBCCDDEEFF", "1FA68B0A8112B447AEF34BD8FB5A7B829D3E862371D2CFE5"),
            (
                "000102030405060708090A0B0C0D0E0F101112131415161718191A1B1C1D1E1F",
                "00112233445566778899AABBCCDDEEFF000102030405060708090A0B0C0D0E0F",
                "28C9F404C4B810F4CBCCB35CFB87F8263F5786E2D80ED326CBC7F0E71A99F43BFB988B9B7A02DD21",
            ),
        ] {
            assert_eq!(wrap(&hex(kek), &hex(plain)).unwrap(), hex(wrapped));
            assert_eq!(unwrap(&hex(kek), &hex(wrapped)).unwrap(), hex(plain));
        }
    }

    #[test]
    fn a_changed_bit_or_a_wrong_length_opens_nothing() {
        let kek = [7u8; 16];
        let good = wrap(&kek, &[9; 24]).unwrap();
        for bit in 0..good.len() * 8 {
            let mut bad = good.clone();
            bad[bit / 8] ^= 1 << (bit % 8);
            assert!(unwrap(&kek, &bad).is_none(), "bit {bit}");
        }
        assert!(unwrap(&[8; 16], &good).is_none());
        for n in [0, 7, 8, 16, 23, 25, MOST + 16] {
            assert!(unwrap(&kek, &vec![0; n]).is_none(), "{n} bytes");
        }
        assert!(wrap(&kek, &[0; 8]).is_none() && wrap(&kek, &[0; 17]).is_none() && wrap(&[0; 5], &[0; 16]).is_none());
    }
}
