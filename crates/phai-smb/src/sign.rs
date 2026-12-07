//! Signing SMB2 messages (MS-SMB2 3.1.4.1) and making the signing key (3.1.4.2, 3.3.5.5.3):
//! HMAC-SHA256 for 2.0.2 and 2.1, AES-CMAC for 3.0 and 3.0.2, and for 3.1.1 AES-CMAC or
//! AES-GMAC with a key made from the pre-authentication hash, so a sign-in changed on the way
//! gives keys that do not match.

use crate::negotiate::{dialect, sign};
use crate::wire::{cmd, flags, HEADER};
use phai_crypto::aes::gcm_seal;
use phai_crypto::cmac::{aes_cmac, kdf_ctr_sha256};
use phai_crypto::mac::hmac_sha256;

/// A session's signing: its algorithm and key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signer {
    pub alg: u16,
    pub key: [u8; 16],
}

impl Signer {
    /// The signing key for `dialect` from the session key (NTLM's exported key) and, for 3.1.1,
    /// the session's pre-authentication hash after the last SESSION_SETUP request.
    pub fn new(dialect: u16, alg: u16, session_key: &[u8; 16], preauth: &[u8; 64]) -> Signer {
        let key: [u8; 16] = match dialect {
            dialect::SMB311 => kdf_ctr_sha256(session_key, b"SMBSigningKey\0", preauth, 128).try_into().unwrap(),
            d if d >= dialect::SMB30 => kdf_ctr_sha256(session_key, b"SMB2AESCMAC\0", b"SmbSign\0", 128).try_into().unwrap(),
            _ => *session_key,
        };
        Signer { alg, key }
    }

    /// The signature of `msg` (one message of a compound: its header to its end), whose own
    /// signature field is taken as zero.
    pub fn signature(&self, msg: &[u8]) -> [u8; 16] {
        let mut m = msg.to_vec();
        m[48..64].fill(0);
        match self.alg {
            sign::HMAC_SHA256 => hmac_sha256(&self.key, &m)[..16].try_into().unwrap(),
            sign::AES_GMAC => {
                // the nonce: the message id, then a word whose bit 0 says "from the server" and
                // bit 1 "a CANCEL" (3.1.4.1)
                let mut nonce = [0u8; 12];
                nonce[..8].copy_from_slice(&m[24..32]);
                let fl = u32::from_le_bytes(m[16..20].try_into().unwrap());
                let command = u16::from_le_bytes([m[12], m[13]]);
                let role = u32::from(fl & flags::SERVER_TO_REDIR != 0) | (u32::from(command == cmd::CANCEL) << 1);
                nonce[8..].copy_from_slice(&role.to_le_bytes());
                gcm_seal(&self.key, &nonce, &m, &[])[..16].try_into().unwrap()
            }
            _ => aes_cmac(&self.key, &m),
        }
    }

    /// Signs `msg` in place: the SIGNED flag set, then the signature written.
    pub fn sign(&self, msg: &mut [u8]) {
        if msg.len() < HEADER {
            return;
        }
        let fl = u32::from_le_bytes(msg[16..20].try_into().unwrap()) | flags::SIGNED;
        msg[16..20].copy_from_slice(&fl.to_le_bytes());
        let s = self.signature(msg);
        msg[48..64].copy_from_slice(&s);
    }

    /// Whether `msg` carries the SIGNED flag and a right signature (in time that does not
    /// depend on where it is wrong).
    pub fn verify(&self, msg: &[u8]) -> bool {
        if msg.len() < HEADER || u32::from_le_bytes(msg[16..20].try_into().unwrap()) & flags::SIGNED == 0 {
            return false;
        }
        let want = self.signature(msg);
        want.iter().zip(&msg[48..64]).fold(0u8, |d, (a, b)| d | (a ^ b)) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{message, Header};
    use phai_crypto::hex;

    fn msg(id: u64, f: u32) -> Vec<u8> {
        message(&Header { command: cmd::ECHO, message_id: id, flags: f, session_id: 7, ..Header::default() }, &[4, 0, 0, 0])
    }

    #[test]
    fn keys_by_dialect() {
        let sk = [0x11; 16];
        assert_eq!(Signer::new(dialect::SMB21, sign::HMAC_SHA256, &sk, &[0; 64]).key, sk, "2.x signs with the session key itself");
        let k30 = Signer::new(dialect::SMB30, sign::AES_CMAC, &sk, &[0; 64]).key;
        assert_eq!(k30.to_vec(), kdf_ctr_sha256(&sk, b"SMB2AESCMAC\0", b"SmbSign\0", 128));
        let a = Signer::new(dialect::SMB311, sign::AES_GMAC, &sk, &[1; 64]).key;
        let b = Signer::new(dialect::SMB311, sign::AES_GMAC, &sk, &[2; 64]).key;
        assert_ne!(a, b, "3.1.1's key follows the pre-authentication hash");
    }

    #[test]
    fn hmac_sha256_against_python() {
        // hmac.new(b'\x11'*16, <this ECHO with a zero signature>, 'sha256').digest()[:16]
        let s = Signer::new(dialect::SMB21, sign::HMAC_SHA256, &[0x11; 16], &[0; 64]);
        let m = msg(5, flags::SIGNED);
        assert_eq!(hex(&s.signature(&m)), "e6973c2553284df08ea6f5bed986c2b6");
    }

    #[test]
    fn signed_and_checked_every_way() {
        for (d, alg) in [(dialect::SMB21, sign::HMAC_SHA256), (dialect::SMB302, sign::AES_CMAC), (dialect::SMB311, sign::AES_CMAC), (dialect::SMB311, sign::AES_GMAC)] {
            let s = Signer::new(d, alg, &[0x42; 16], &[9; 64]);
            let mut m = msg(3, 0);
            assert!(!s.verify(&m), "unsigned is refused");
            s.sign(&mut m);
            assert!(s.verify(&m), "{alg}");
            // one bit changed anywhere, or the signature itself
            for at in [0usize, 30, 50, 66] {
                let mut bad = m.clone();
                bad[at] ^= 1;
                assert!(!s.verify(&bad), "{alg}: byte {at}");
            }
            // another key
            assert!(!Signer::new(d, alg, &[0x43; 16], &[9; 64]).verify(&m));
        }
        // GMAC: the same message from the server signs differently (the role bit)
        let s = Signer::new(dialect::SMB311, sign::AES_GMAC, &[0x42; 16], &[9; 64]);
        assert_ne!(s.signature(&msg(3, 0)), s.signature(&msg(3, flags::SERVER_TO_REDIR)));
    }
}
