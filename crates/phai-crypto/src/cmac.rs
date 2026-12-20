//! AES-CMAC (NIST SP 800-38B, RFC 4493) and the key-derivation function in counter mode with
//! HMAC-SHA256 (NIST SP 800-108 section 5.1): how SMB 3 signs its messages and makes its keys
//! (MS-SMB2 3.1.4.1 and 3.1.4.2).

use alloc::vec::Vec;
use crate::aes::Aes;
use crate::mac::hmac_sha256;

/// One step of the subkeys: shifted left one bit, 0x87 folded in when a bit falls off.
fn double(b: &[u8; 16]) -> [u8; 16] {
    let v = u128::from_be_bytes(*b);
    let mut d = v << 1;
    if v >> 127 == 1 {
        d ^= 0x87;
    }
    d.to_be_bytes()
}

/// AES-CMAC of `msg` under a 128- or 256-bit `key` (RFC 4493 section 2.4).
pub fn aes_cmac(key: &[u8], msg: &[u8]) -> [u8; 16] {
    let aes = Aes::new(key);
    let k1 = double(&aes.encrypt(&[0u8; 16]));
    let k2 = double(&k1);
    let n = msg.len().div_ceil(16).max(1);
    let whole = !msg.is_empty() && msg.len() % 16 == 0;
    let mut x = [0u8; 16];
    for i in 0..n - 1 {
        let blk: [u8; 16] = core::array::from_fn(|j| x[j] ^ msg[16 * i + j]);
        x = aes.encrypt(&blk);
    }
    let rest = &msg[16 * (n - 1)..];
    let mut last = [0u8; 16];
    last[..rest.len()].copy_from_slice(rest);
    let sub = if whole {
        k1
    } else {
        last[rest.len()] = 0x80;
        k2
    };
    let blk: [u8; 16] = core::array::from_fn(|j| x[j] ^ last[j] ^ sub[j]);
    let tag = aes.encrypt(&blk);
    // the subkeys come from the key (the round keys are wiped when `aes` is dropped)
    let (mut k1, mut k2, mut sub) = (k1, k2, sub);
    crate::zeroize(&mut k1);
    crate::zeroize(&mut k2);
    crate::zeroize(&mut sub);
    tag
}

/// SP 800-108's KDF in counter mode with HMAC-SHA256, `bits` long (128 or 256), as SMB 3 makes
/// its signing and sealing keys: K(i) = HMAC(key, [i]_32 || label || 0x00 || context || [L]_32).
pub fn kdf_ctr_sha256(key: &[u8], label: &[u8], context: &[u8], bits: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 1u32;
    while out.len() * 8 < bits as usize {
        let mut m = i.to_be_bytes().to_vec();
        m.extend_from_slice(label);
        m.push(0);
        m.extend_from_slice(context);
        m.extend_from_slice(&bits.to_be_bytes());
        out.extend_from_slice(&hmac_sha256(key, &m));
        i += 1;
    }
    out.truncate(bits as usize / 8);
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
    fn aes_cmac_by_rfc_4493_4() {
        let key = unhex("2b7e151628aed2a6abf7158809cf4f3c");
        let m = unhex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e5130c81c46a35ce411e5fbc1191a0a52eff69f2445df4f9b17ad2b417be66c3710");
        assert_eq!(hex(&aes_cmac(&key, &[])), "bb1d6929e95937287fa37d129b756746");
        assert_eq!(hex(&aes_cmac(&key, &m[..16])), "070a16b46b4d4144f79bdd9dd04a287c");
        assert_eq!(hex(&aes_cmac(&key, &m[..40])), "dfa66747de9ae63030ca32611497c827");
        assert_eq!(hex(&aes_cmac(&key, &m)), "51f0bebf7e3b9d92fc49741779363cfe");
        // the subkeys of RFC 4493 section 4
        let l = Aes::new(&key).encrypt(&[0u8; 16]);
        assert_eq!(hex(&l), "7df76b0c1ab899b33e42f047b91b546f");
        assert_eq!(hex(&double(&l)), "fbeed618357133667c85e08f7236a8de");
        assert_eq!(hex(&double(&double(&l))), "f7ddac306ae266ccf90bc11ee46d513b");
    }

    #[test]
    fn the_kdf_against_its_definition() {
        // a reference written separately (Python's hmac over the same definition):
        // HMAC-SHA256(key, 00000001 || "SMB2AESCMAC" 00 || 00 || "SmbSign" 00 || 00000080)[..16]
        let key = unhex("000102030405060708090a0b0c0d0e0f");
        assert_eq!(hex(&kdf_ctr_sha256(&key, b"SMB2AESCMAC\0", b"SmbSign\0", 128)), "6234814cbb8ea9227440ebfeb5eacbe1");
    }
}
