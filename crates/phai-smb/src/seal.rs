//! Encrypted messages (MS-SMB2 2.2.41 TRANSFORM_HEADER, 3.1.4.3, 3.3.5.2.1.1, 3.3.4.1.4):
//! AES-128/256-GCM and AES-128/256-CCM with keys made from the session key (3.3.5.5.3). A
//! request that came sealed is answered sealed, and a session the server asked to encrypt takes
//! nothing else (docs/smb.md ส5).
//!
//! What if: a nonce used twice under one key breaks GCM, so each session's server nonces are a
//! random prefix (made once, per session) and a counter that never wraps in its lifetime; a
//! message that does not open (changed on the way, another key, cut short) ends the connection,
//! as 3.3.5.2.1.1 says; its stated size must be its size.

use crate::negotiate::{cipher, dialect};
use phai_crypto::aes::{ccm_open, ccm_seal, gcm_open, gcm_seal};
use phai_crypto::cmac::kdf_ctr_sha256;

/// The TRANSFORM_HEADER's size; the authenticated part is from its nonce (byte 20) to its end.
pub const TRANSFORM: usize = 52;

/// A session's keys both ways, and where its next nonce comes from.
#[derive(Clone, Debug)]
pub struct Sealer {
    pub cipher: u16,
    /// Server to client, and client to server.
    enc: Vec<u8>,
    dec: Vec<u8>,
    prefix: [u8; 4],
    count: u64,
}

fn gcm(c: u16) -> bool {
    c == cipher::AES128_GCM || c == cipher::AES256_GCM
}

impl Sealer {
    /// The keys (3.3.5.5.3): 3.1.1's from the pre-authentication hash, 3.0's from fixed labels;
    /// 256-bit ciphers take 256-bit keys. `prefix`: random bytes for this session's nonces.
    pub fn new(dialect_: u16, cipher_: u16, session_key: &[u8; 16], preauth: &[u8; 64], prefix: [u8; 4]) -> Sealer {
        let bits = if cipher_ == cipher::AES256_GCM || cipher_ == cipher::AES256_CCM { 256 } else { 128 };
        let (enc, dec) = if dialect_ == dialect::SMB311 {
            (kdf_ctr_sha256(session_key, b"SMBS2CCipherKey\0", preauth, bits), kdf_ctr_sha256(session_key, b"SMBC2SCipherKey\0", preauth, bits))
        } else {
            (kdf_ctr_sha256(session_key, b"SMB2AESCCM\0", b"ServerOut\0", 128), kdf_ctr_sha256(session_key, b"SMB2AESCCM\0", b"ServerIn \0", 128))
        };
        Sealer { cipher: cipher_, enc, dec, prefix, count: 0 }
    }

    /// The keys the other side has (a client's view: what it seals with is the server's
    /// decryption key), for tests.
    pub fn client_side(&self) -> Sealer {
        Sealer { cipher: self.cipher, enc: self.dec.clone(), dec: self.enc.clone(), prefix: [0xc1; 4], count: 0 }
    }

    /// `msg` (one message or a compound) sealed for the session `sid`.
    pub fn seal(&mut self, msg: &[u8], sid: u64) -> Vec<u8> {
        self.count += 1;
        let mut nonce = [0u8; 16];
        let n = if gcm(self.cipher) { 12 } else { 11 };
        nonce[..4].copy_from_slice(&self.prefix);
        nonce[4..n.min(12)].copy_from_slice(&self.count.to_le_bytes()[..n - 4]);
        let mut t = Vec::with_capacity(TRANSFORM + msg.len());
        t.extend_from_slice(&crate::wire::PROTOCOL_TRANSFORM);
        t.extend_from_slice(&[0; 16]);
        t.extend_from_slice(&nonce);
        t.extend_from_slice(&(msg.len() as u32).to_le_bytes());
        t.extend_from_slice(&0u16.to_le_bytes());
        t.extend_from_slice(&1u16.to_le_bytes()); // Flags: encrypted (3.0's EncryptionAlgorithm: AES-128-CCM, also 1)
        t.extend_from_slice(&sid.to_le_bytes());
        let sealed = if gcm(self.cipher) {
            gcm_seal(&self.enc, nonce[..12].try_into().unwrap(), &t[20..TRANSFORM], msg)
        } else {
            ccm_seal(&self.enc, &nonce[..11], &t[20..TRANSFORM], msg, 16)
        };
        let (ct, tag) = sealed.split_at(msg.len());
        t[4..20].copy_from_slice(tag);
        t.extend_from_slice(ct);
        t
    }

    /// A sealed message opened: what was in it, or None (wrong key, changed, cut, a size that
    /// is not its size, flags not "encrypted").
    pub fn open(&self, t: &[u8]) -> Option<Vec<u8>> {
        if t.len() < TRANSFORM || t[..4] != crate::wire::PROTOCOL_TRANSFORM || u16::from_le_bytes([t[42], t[43]]) != 1 {
            return None;
        }
        let size = u32::from_le_bytes(t[36..40].try_into().unwrap()) as usize;
        if size != t.len() - TRANSFORM || size == 0 {
            return None;
        }
        let mut sealed = t[TRANSFORM..].to_vec();
        sealed.extend_from_slice(&t[4..20]);
        if gcm(self.cipher) {
            gcm_open(&self.dec, t[20..32].try_into().unwrap(), &t[20..TRANSFORM], &sealed)
        } else {
            ccm_open(&self.dec, &t[20..31], &t[20..TRANSFORM], &sealed, 16)
        }
    }
}

/// The session a sealed message is for (its header's last 8 bytes).
pub fn session_of(t: &[u8]) -> Option<u64> {
    t.get(44..52).map(|b| u64::from_le_bytes(b.try_into().unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_and_opened_with_every_cipher() {
        for (d, c) in [(dialect::SMB311, cipher::AES128_GCM), (dialect::SMB311, cipher::AES256_GCM), (dialect::SMB311, cipher::AES128_CCM), (dialect::SMB311, cipher::AES256_CCM), (dialect::SMB30, cipher::AES128_CCM)] {
            let mut server = Sealer::new(d, c, &[5; 16], &[6; 64], [1, 2, 3, 4]);
            let mut client = server.client_side();
            let msg = "ปล้องไผ่ ".repeat(50).into_bytes();
            // the client's sealed request opens at the server, and the answer the other way
            let req = client.seal(&msg, 77);
            assert_eq!(session_of(&req), Some(77));
            assert_eq!(server.open(&req).as_deref(), Some(&msg[..]), "{d:#x} {c}");
            let a = server.seal(&msg, 77);
            assert_eq!(client.open(&a).as_deref(), Some(&msg[..]));
            // never the same nonce twice
            let b = server.seal(&msg, 77);
            assert_ne!(a[20..36], b[20..36]);
            // a key one way does not open the other way
            assert_eq!(server.open(&a), None);
            // changed anywhere (the header's authenticated part, the tag, the body), cut, or its size wrong
            for at in [4, 25, 44, TRANSFORM, a.len() - 1] {
                let mut bad = a.clone();
                bad[at] ^= 1;
                assert_eq!(client.open(&bad), None, "{c}: byte {at}");
            }
            assert_eq!(client.open(&a[..a.len() - 1]), None);
            assert_eq!(client.open(&a[..30]), None);
        }
        // 3.1.1's keys follow the pre-authentication hash; 3.0's do not have one
        let a = Sealer::new(dialect::SMB311, cipher::AES128_GCM, &[5; 16], &[6; 64], [0; 4]);
        let b = Sealer::new(dialect::SMB311, cipher::AES128_GCM, &[5; 16], &[7; 64], [0; 4]);
        assert_ne!(a.enc, b.enc);
        assert_eq!(Sealer::new(dialect::SMB311, cipher::AES256_GCM, &[5; 16], &[6; 64], [0; 4]).enc.len(), 32);
        assert_eq!(a.enc, kdf_ctr_sha256(&[5; 16], b"SMBS2CCipherKey\0", &[6; 64], 128));
    }
}
