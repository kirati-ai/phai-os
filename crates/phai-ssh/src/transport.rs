//! The transport layer (RFC 4253): the binary packet protocol (6), algorithm negotiation (7.1),
//! curve25519-sha256 (RFC 8731), the exchange hash and keys (7.2, 8), and the AEAD ciphers:
//! aes256-gcm@openssh.com / aes128-gcm@openssh.com (RFC 5647, with OpenSSH's names) and
//! chacha20-poly1305@openssh.com (OpenSSH's PROTOCOL.chacha20poly1305).
//! Pure: bytes in, bytes out; the connection (server.rs) does the socket.

use crate::wire::{Reader, Writer};
use phai_crypto::{aes, chacha, x25519, Sha256};

pub const MSG_DISCONNECT: u8 = 1;
pub const MSG_IGNORE: u8 = 2;
pub const MSG_UNIMPLEMENTED: u8 = 3;
pub const MSG_DEBUG: u8 = 4;
pub const MSG_SERVICE_REQUEST: u8 = 5;
pub const MSG_SERVICE_ACCEPT: u8 = 6;
pub const MSG_EXT_INFO: u8 = 7;
pub const MSG_KEXINIT: u8 = 20;
pub const MSG_NEWKEYS: u8 = 21;
pub const MSG_KEX_ECDH_INIT: u8 = 30;
pub const MSG_KEX_ECDH_REPLY: u8 = 31;

/// The most this server takes in one packet (RFC 4253 6.1 asks for at least 35000).
pub const MAX_PACKET: usize = 256 * 1024;

pub const KEX: [&str; 2] = ["curve25519-sha256", "curve25519-sha256@libssh.org"];
/// Strict key exchange (OpenSSH's PROTOCOL, "kex-strict"): against the Terrapin attack.
pub const KEX_STRICT_S: &str = "kex-strict-s-v00@openssh.com";
pub const KEX_STRICT_C: &str = "kex-strict-c-v00@openssh.com";
pub const HOST_KEYS: [&str; 1] = ["ssh-ed25519"];
pub const CIPHERS: [&str; 3] = ["chacha20-poly1305@openssh.com", "aes256-gcm@openssh.com", "aes128-gcm@openssh.com"];
/// What phai-ssh's server lists: ChaCha20-Poly1305 alone. Both sides take the client's first
/// choice the server lists (RFC 4253 7.1), so the server chooses only by what it lists.
/// phai-crypto's AES reads its S-box at places that depend on the key (a cache-timing leak to
/// someone on the same machine), so the server does not offer AES-GCM; and ChaCha20-Poly1305 is
/// safe from Terrapin only with strict key exchange, which the server therefore requires
/// (phai-ssh's audit, 2026-12-09). Every SSH client since 2014 has ChaCha20-Poly1305, and strict
/// key exchange since the end of 2023 (OpenSSH 9.6, PuTTY 0.80).
pub const SERVER_CIPHERS: [&str; 1] = ["chacha20-poly1305@openssh.com"];
/// Only named because the lists must meet; with AEAD ciphers no MAC is used (RFC 5647 5.1).
pub const MACS: [&str; 2] = ["hmac-sha2-256", "hmac-sha2-512"];

/// Phai's version line (RFC 4253 4.2), the server's and the client's.
pub const VERSION: &str = "SSH-2.0-PhaiSSH_0.1";

// The authentication (RFC 4252) and connection (RFC 4254) messages, for both sides.
pub const MSG_USERAUTH_REQUEST: u8 = 50;
pub const MSG_USERAUTH_FAILURE: u8 = 51;
pub const MSG_USERAUTH_SUCCESS: u8 = 52;
pub const MSG_USERAUTH_BANNER: u8 = 53;
/// USERAUTH_PK_OK for publickey, USERAUTH_PASSWD_CHANGEREQ for a password, USERAUTH_INFO_REQUEST
/// for keyboard-interactive (RFC 4256): one number, read by the method asked.
pub const MSG_USERAUTH_60: u8 = 60;
pub const MSG_USERAUTH_INFO_RESPONSE: u8 = 61;
pub const MSG_GLOBAL_REQUEST: u8 = 80;
pub const MSG_REQUEST_FAILURE: u8 = 82;
pub const MSG_CHANNEL_OPEN: u8 = 90;
pub const MSG_CHANNEL_OPEN_CONFIRMATION: u8 = 91;
pub const MSG_CHANNEL_OPEN_FAILURE: u8 = 92;
pub const MSG_CHANNEL_WINDOW_ADJUST: u8 = 93;
pub const MSG_CHANNEL_DATA: u8 = 94;
pub const MSG_CHANNEL_EXTENDED_DATA: u8 = 95;
pub const MSG_CHANNEL_EOF: u8 = 96;
pub const MSG_CHANNEL_CLOSE: u8 = 97;
pub const MSG_CHANNEL_REQUEST: u8 = 98;
pub const MSG_CHANNEL_SUCCESS: u8 = 99;
pub const MSG_CHANNEL_FAILURE: u8 = 100;

/// The window each side gives a channel it opens or takes (RFC 4254 5.2), and the largest data
/// packet it takes on one.
pub const CHANNEL_WINDOW: u32 = 2 * 1024 * 1024;
pub const CHANNEL_MAX_PACKET: u32 = 32768;

/// RFC 4253 7.1's rule for every list: the client's first choice the server also has.
pub fn first_choice<C: AsRef<str>, S: AsRef<str>>(client: &[C], server: &[S]) -> Option<String> {
    client.iter().find(|c| server.iter().any(|s| s.as_ref() == c.as_ref())).map(|c| c.as_ref().to_string())
}

/// A KEXINIT payload (RFC 4253 7.1) with these key exchanges and host key algorithms; the
/// ciphers and MACs are Phai's own, the same both ways, no compression.
pub fn kexinit_payload(cookie: &[u8; 16], kex: &[&str], host_keys: &[&str], ciphers: &[&str]) -> Vec<u8> {
    let mut w = Writer::new(MSG_KEXINIT);
    w.raw(cookie).name_list(kex).name_list(host_keys).name_list(ciphers).name_list(ciphers).name_list(&MACS).name_list(&MACS).name_list(&["none"]).name_list(&["none"]).name_list(&[]).name_list(&[]).boolean(false).u32(0);
    w.0
}

/// One direction's packet protection.
#[derive(Clone)]
pub enum Cipher {
    None,
    Gcm { key: Vec<u8>, iv: [u8; 12] },
    Chacha { k_main: [u8; 32], k_len: [u8; 32] },
}

impl Cipher {
    pub fn new(name: &str, key: &[u8], iv: &[u8]) -> Cipher {
        match name {
            "chacha20-poly1305@openssh.com" => Cipher::Chacha { k_main: key[..32].try_into().unwrap(), k_len: key[32..64].try_into().unwrap() },
            "aes256-gcm@openssh.com" => Cipher::Gcm { key: key[..32].to_vec(), iv: iv[..12].try_into().unwrap() },
            _ => Cipher::Gcm { key: key[..16].to_vec(), iv: iv[..12].try_into().unwrap() },
        }
    }

    /// Key and IV lengths for the key derivation.
    pub fn sizes(name: &str) -> (usize, usize) {
        match name {
            "chacha20-poly1305@openssh.com" => (64, 0),
            "aes256-gcm@openssh.com" => (32, 12),
            _ => (16, 12),
        }
    }
}

/// One direction: its cipher and its packet sequence number (RFC 4253 6.4), and how much has
/// gone under the present keys.
pub struct Direction {
    pub cipher: Cipher,
    pub seq: u32,
    /// Packets and bytes since these keys came into use ([`Direction::set_cipher`]).
    pub packets: u64,
    pub bytes: u64,
}

/// New keys are asked for (a KEXINIT from the server) after this many packets or bytes under
/// one set of keys, either way (OpenSSH asks at 2^31 packets; RFC 4253 9 says after a gigabyte).
pub const REKEY_PACKETS: u64 = 1 << 28;
pub const REKEY_BYTES: u64 = 1 << 30;
/// And the connection ends rather than go on past this without new keys: the sequence number,
/// which is ChaCha20's nonce, must never come round again under the same key.
pub const LAST_PACKETS: u64 = 1 << 31;

#[derive(Debug, PartialEq)]
pub enum PacketError {
    TooLong(usize),
    BadPadding,
    /// The tag did not match: changed on the way, or the keys differ.
    BadMac,
}

fn chacha_nonce(seq: u32) -> [u8; 12] {
    // ChaCha20 as djb wrote it has a 64-bit counter and a 64-bit nonce; the RFC 8439 form's
    // 96-bit nonce is the counter's high word (0 here) and then that nonce: the sequence number.
    let mut n = [0u8; 12];
    n[4..].copy_from_slice(&(seq as u64).to_be_bytes());
    n
}

impl Direction {
    pub fn new() -> Direction {
        Direction::with(Cipher::None, 0)
    }

    pub fn with(cipher: Cipher, seq: u32) -> Direction {
        Direction { cipher, seq, packets: 0, bytes: 0 }
    }

    /// New keys from the next packet on: the counts start again.
    pub fn set_cipher(&mut self, cipher: Cipher) {
        self.cipher = cipher;
        self.packets = 0;
        self.bytes = 0;
    }

    /// Time to ask for new keys (only under real keys: before the first exchange there are none).
    pub fn needs_rekey(&self) -> bool {
        !matches!(self.cipher, Cipher::None) && (self.packets >= REKEY_PACKETS || self.bytes >= REKEY_BYTES)
    }

    /// No more packets under these keys.
    pub fn exhausted(&self) -> bool {
        !matches!(self.cipher, Cipher::None) && self.packets >= LAST_PACKETS
    }

    /// A payload into a packet: length, padding length, payload, random padding (at least 4
    /// bytes, the whole a multiple of the cipher's block: 8, or 16 for GCM, the length counted
    /// only where the cipher counts it), then the tag.
    pub fn seal(&mut self, payload: &[u8], random: &[u8]) -> Vec<u8> {
        let (block, len_counted) = match self.cipher {
            Cipher::None => (8, true),
            Cipher::Gcm { .. } => (16, false),
            Cipher::Chacha { .. } => (8, false),
        };
        let base = 1 + payload.len() + if len_counted { 4 } else { 0 };
        let mut pad = block - base % block;
        if pad < 4 {
            pad += block;
        }
        let packet_len = (1 + payload.len() + pad) as u32;
        let mut body = Vec::with_capacity(packet_len as usize);
        body.push(pad as u8);
        body.extend_from_slice(payload);
        body.extend_from_slice(&random[..pad]);
        let len = packet_len.to_be_bytes();
        let out = match &mut self.cipher {
            Cipher::None => [&len[..], &body].concat(),
            Cipher::Gcm { key, iv } => {
                let sealed = aes::gcm_seal(key, iv, &len, &body);
                // the invocation counter: the IV's last 8 bytes, one more each packet (RFC 5647 7.1)
                let c = u64::from_be_bytes(iv[4..].try_into().unwrap()).wrapping_add(1);
                iv[4..].copy_from_slice(&c.to_be_bytes());
                [&len[..], &sealed].concat()
            }
            Cipher::Chacha { k_main, k_len } => {
                let nonce = chacha_nonce(self.seq);
                let mut elen = len;
                chacha::xor(k_len, 0, &nonce, &mut elen);
                let poly_key: [u8; 32] = chacha::block(k_main, 0, &nonce)[..32].try_into().unwrap();
                chacha::xor(k_main, 1, &nonce, &mut body);
                let mut out = elen.to_vec();
                out.extend_from_slice(&body);
                let tag = chacha::poly1305(&poly_key, &out);
                out.extend_from_slice(&tag);
                out
            }
        };
        self.seq = self.seq.wrapping_add(1);
        self.packets += 1;
        self.bytes += out.len() as u64;
        out
    }

    /// How many bytes follow the first four (the rest of the packet and its tag).
    pub fn rest_len(&self, first4: &[u8; 4]) -> Result<usize, PacketError> {
        let (len, tag) = match &self.cipher {
            Cipher::None => (u32::from_be_bytes(*first4) as usize, 0),
            Cipher::Gcm { .. } => (u32::from_be_bytes(*first4) as usize, 16),
            Cipher::Chacha { k_len, .. } => {
                let mut l = *first4;
                chacha::xor(k_len, 0, &chacha_nonce(self.seq), &mut l);
                (u32::from_be_bytes(l) as usize, 16)
            }
        };
        if !(5..=MAX_PACKET).contains(&len) {
            return Err(PacketError::TooLong(len));
        }
        // RFC 4253 6: the packet fills whole cipher blocks (8 bytes, 16 for GCM; the length's
        // four bytes counted only where the cipher encrypts them)
        let whole = match self.cipher {
            Cipher::None => (len + 4) % 8 == 0,
            Cipher::Gcm { .. } => len % 16 == 0,
            Cipher::Chacha { .. } => len % 8 == 0,
        };
        if !whole {
            return Err(PacketError::BadPadding);
        }
        Ok(len + tag)
    }

    /// The payload of a whole packet (`first4` and `rest`, as `rest_len` said).
    pub fn open(&mut self, first4: &[u8; 4], rest: &[u8]) -> Result<Vec<u8>, PacketError> {
        let body = match &mut self.cipher {
            Cipher::None => rest.to_vec(),
            Cipher::Gcm { key, iv } => {
                let b = aes::gcm_open(key, iv, first4, rest).ok_or(PacketError::BadMac)?;
                let c = u64::from_be_bytes(iv[4..].try_into().unwrap()).wrapping_add(1);
                iv[4..].copy_from_slice(&c.to_be_bytes());
                b
            }
            Cipher::Chacha { k_main, .. } => {
                let nonce = chacha_nonce(self.seq);
                let poly_key: [u8; 32] = chacha::block(k_main, 0, &nonce)[..32].try_into().unwrap();
                let (enc, tag) = rest.split_at(rest.len() - 16);
                let want = chacha::poly1305(&poly_key, &[&first4[..], enc].concat());
                // compared in constant time
                if want.iter().zip(tag).fold(0u8, |a, (x, y)| a | (x ^ y)) != 0 {
                    return Err(PacketError::BadMac);
                }
                let mut b = enc.to_vec();
                chacha::xor(k_main, 1, &nonce, &mut b);
                b
            }
        };
        self.seq = self.seq.wrapping_add(1);
        self.packets += 1;
        self.bytes += (4 + rest.len()) as u64;
        let pad = *body.first().ok_or(PacketError::BadPadding)? as usize;
        if pad < 4 || pad + 1 > body.len() {
            return Err(PacketError::BadPadding);
        }
        Ok(body[1..body.len() - pad].to_vec())
    }
}

impl Default for Direction {
    fn default() -> Self {
        Direction::new()
    }
}

/// A KEXINIT's lists (RFC 4253 7.1).
#[derive(Debug, Clone, PartialEq)]
pub struct KexInit {
    pub kex: Vec<String>,
    pub host_key: Vec<String>,
    pub cipher_cs: Vec<String>,
    pub cipher_sc: Vec<String>,
    pub mac_cs: Vec<String>,
    pub mac_sc: Vec<String>,
    pub comp_cs: Vec<String>,
    pub comp_sc: Vec<String>,
    pub first_follows: bool,
}

impl KexInit {
    pub fn parse(payload: &[u8]) -> Option<KexInit> {
        let mut r = Reader::new(payload);
        if r.byte().ok()? != MSG_KEXINIT {
            return None;
        }
        r.bytes(16).ok()?; // cookie
        let mut l = || r.name_list().ok();
        let k = KexInit {
            kex: l()?,
            host_key: l()?,
            cipher_cs: l()?,
            cipher_sc: l()?,
            mac_cs: l()?,
            mac_sc: l()?,
            comp_cs: l()?,
            comp_sc: l()?,
            first_follows: false,
        };
        l()?; // languages
        l()?;
        let first_follows = r.boolean().ok()?;
        Some(KexInit { first_follows, ..k })
    }

    /// The server's KEXINIT payload.
    pub fn ours(cookie: &[u8; 16], strict: bool) -> Vec<u8> {
        let mut kex: Vec<&str> = KEX.to_vec();
        if strict {
            kex.push(KEX_STRICT_S);
        }
        kexinit_payload(cookie, &kex, &HOST_KEYS, &SERVER_CIPHERS)
    }
}

/// What both sides agreed: the client's first choice the server also has (7.1).
#[derive(Debug, Clone, PartialEq)]
pub struct Agreed {
    pub kex: String,
    pub cipher_cs: String,
    pub cipher_sc: String,
    /// The client sent a guessed key exchange packet that is wrong: it is to be ignored (7).
    pub ignore_guess: bool,
    pub strict: bool,
    pub ext_info: bool,
}

/// The agreement with what phai-ssh's server lists (`SERVER_CIPHERS`). Whether the client has
/// strict key exchange is in `strict`: the server refuses one that has not (`on_kexinit`).
pub fn agree(client: &KexInit) -> Option<Agreed> {
    agree_with(client, &SERVER_CIPHERS)
}

/// The agreement of RFC 4253 7.1 with a server that lists `ciphers`.
pub fn agree_with(client: &KexInit, ciphers: &[&str]) -> Option<Agreed> {
    let kex = first_choice(&client.kex, &KEX)?;
    let host = first_choice(&client.host_key, &HOST_KEYS)?;
    let strict = client.kex.iter().any(|k| k == KEX_STRICT_C);
    let cipher_cs = first_choice(&client.cipher_cs, ciphers)?;
    let cipher_sc = first_choice(&client.cipher_sc, ciphers)?;
    if !client.comp_cs.iter().any(|c| c == "none") || !client.comp_sc.iter().any(|c| c == "none") {
        return None;
    }
    let ignore_guess = client.first_follows && (client.kex.first() != Some(&kex) || client.host_key.first() != Some(&host));
    Some(Agreed {
        kex,
        cipher_cs,
        cipher_sc,
        ignore_guess,
        strict,
        ext_info: client.kex.iter().any(|k| k == "ext-info-c"),
    })
}

/// The shared secret K as an mpint (RFC 8731 3.1: X25519's 32 bytes read as a big-endian number).
pub fn k_mpint(shared: &[u8; 32]) -> Vec<u8> {
    let mut w = Writer::default();
    w.mpint(shared);
    w.0
}

/// H = SHA-256(V_C, V_S, I_C, I_S, K_S, Q_C, Q_S, K) (RFC 4253 8, RFC 8731 3).
#[allow(clippy::too_many_arguments)]
pub fn exchange_hash(v_c: &[u8], v_s: &[u8], i_c: &[u8], i_s: &[u8], k_s: &[u8], q_c: &[u8], q_s: &[u8], shared: &[u8; 32]) -> [u8; 32] {
    let mut w = Writer::default();
    w.string(v_c).string(v_s).string(i_c).string(i_s).string(k_s).string(q_c).string(q_s).raw(&k_mpint(shared));
    Sha256::digest(&w.0)
}

/// The key derivation of RFC 4253 7.2: HASH(K || H || letter || session_id), extended by
/// HASH(K || H || K1 || ...) until long enough.
pub fn derive(shared: &[u8; 32], h: &[u8; 32], letter: u8, session_id: &[u8], len: usize) -> Vec<u8> {
    let k = k_mpint(shared);
    let mut out = Sha256::digest(&[&k[..], h, &[letter], session_id].concat()).to_vec();
    while out.len() < len {
        let more = Sha256::digest(&[&k[..], h, &out[..]].concat());
        out.extend_from_slice(&more);
    }
    out.truncate(len);
    out
}

/// The server's half of curve25519-sha256: from the client's Q_C and the server's random
/// private key, Q_S and the shared secret; None for a Q_C of the wrong size or a shared secret
/// of all zeros (RFC 8731 3: "MUST abort").
pub fn ecdh(q_c: &[u8], private: &[u8; 32]) -> Option<([u8; 32], [u8; 32])> {
    let q_c: [u8; 32] = q_c.try_into().ok()?;
    let q_s = x25519::public(private);
    let shared = x25519::x25519(private, &q_c);
    // all zeros: told without stopping at the first byte that is not
    (shared.iter().fold(0u8, |a, b| a | b) != 0).then_some((q_s, shared))
}
