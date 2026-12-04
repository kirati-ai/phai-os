//! Keys: OpenSSH's private key file (openssh-key-v1, unencrypted, as OpenSSH's PROTOCOL.key
//! describes it), authorized_keys lines (sshd(8) "AUTHORIZED_KEYS FILE FORMAT"), the public key
//! blobs of RFC 4253 6.6 / RFC 8709 / RFC 8332, and base64 (RFC 4648 4).

use crate::wire::{Reader, Writer};
use phai_crypto::{ed25519, rsa};

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace()) {
        if c == b'=' {
            break;
        }
        let v = B64.iter().position(|x| *x == c)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

pub fn base64_encode(b: &[u8]) -> String {
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                s.push(B64[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// The server's host key (ssh-ed25519).
#[derive(Clone)]
pub struct HostKey {
    pub seed: [u8; 32],
    pub public: [u8; 32],
}

impl HostKey {
    pub fn from_seed(seed: [u8; 32]) -> HostKey {
        HostKey { seed, public: ed25519::public_key(&seed) }
    }

    /// K_S: string "ssh-ed25519", string key (RFC 8709 4).
    pub fn blob(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.text("ssh-ed25519").string(&self.public);
        w.0
    }

    /// The signature blob of RFC 8709 6: string "ssh-ed25519", string signature.
    pub fn sign(&self, msg: &[u8]) -> Vec<u8> {
        let mut w = Writer::default();
        w.text("ssh-ed25519").string(&ed25519::sign(&self.seed, msg));
        w.0
    }

    /// OpenSSH's fingerprint form: SHA256: and base64 without padding.
    pub fn fingerprint(&self) -> String {
        format!("SHA256:{}", base64_encode(&phai_crypto::Sha256::digest(&self.blob())).trim_end_matches('='))
    }

    /// Reads an unencrypted openssh-key-v1 file holding an ssh-ed25519 key.
    pub fn from_openssh(text: &str) -> Option<HostKey> {
        let body: String = text
            .lines()
            .skip_while(|l| !l.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----"))
            .skip(1)
            .take_while(|l| !l.starts_with("-----END"))
            .collect();
        let b = base64_decode(&body)?;
        let rest = b.strip_prefix(b"openssh-key-v1\0")?;
        let mut r = Reader::new(rest);
        if r.string().ok()? != b"none" || r.string().ok()? != b"none" {
            return None; // encrypted with a passphrase: not for a server's host key
        }
        r.string().ok()?; // kdf options
        if r.u32().ok()? != 1 {
            return None;
        }
        r.string().ok()?; // the public key
        let private = r.string().ok()?;
        let mut p = Reader::new(private);
        if p.u32().ok()? != p.u32().ok()? {
            return None; // the check words differ: wrong passphrase or damage
        }
        if p.string().ok()? != b"ssh-ed25519" {
            return None;
        }
        let public: [u8; 32] = p.string().ok()?.try_into().ok()?;
        let both = p.string().ok()?;
        let seed: [u8; 32] = both.get(..32)?.try_into().ok()?;
        let k = HostKey::from_seed(seed);
        (k.public == public).then_some(k)
    }

    /// Writes an openssh-key-v1 file for this key (so OpenSSH tools can read Phai's key too).
    pub fn to_openssh(&self, comment: &str, check: u32) -> String {
        let mut private = Writer::default();
        private.u32(check).u32(check).text("ssh-ed25519").string(&self.public);
        let mut both = self.seed.to_vec();
        both.extend_from_slice(&self.public);
        private.string(&both).text(comment);
        let mut pad = 1u8;
        while private.0.len() % 8 != 0 {
            private.0.push(pad);
            pad += 1;
        }
        let mut w = Writer::default();
        w.raw(b"openssh-key-v1\0").text("none").text("none").string(b"").u32(1).string(&self.blob()).string(&private.0);
        let b64 = base64_encode(&w.0);
        let mut s = String::from("-----BEGIN OPENSSH PRIVATE KEY-----\n");
        for c in b64.as_bytes().chunks(70) {
            s.push_str(std::str::from_utf8(c).unwrap());
            s.push('\n');
        }
        s.push_str("-----END OPENSSH PRIVATE KEY-----\n");
        s
    }
}

/// A key a user may log in with.
#[derive(Clone)]
pub enum UserKey {
    Ed25519([u8; 32]),
    Rsa(rsa::PublicKey),
}

impl UserKey {
    /// From a public key blob (RFC 4253 6.6, RFC 8709 4).
    pub fn from_blob(b: &[u8]) -> Option<UserKey> {
        let mut r = Reader::new(b);
        match r.string().ok()? {
            b"ssh-ed25519" => Some(UserKey::Ed25519(r.string().ok()?.try_into().ok()?)),
            b"ssh-rsa" => {
                let e = r.string().ok()?.to_vec();
                let n = r.string().ok()?.to_vec();
                let strip = |v: Vec<u8>| v.into_iter().skip_while(|x| *x == 0).collect::<Vec<u8>>();
                let (e, n) = (strip(e), strip(n));
                // RSA keys under 2048 bits are refused, as OpenSSH does since 9.0.
                (n.len() * 8 >= 2048).then_some(UserKey::Rsa(rsa::PublicKey { n, e }))
            }
            _ => None,
        }
    }

    /// Whether `sig` (a signature blob) signs `msg` with this key, under the algorithm `alg`
    /// the client named (RFC 4252 7): ssh-ed25519, or rsa-sha2-256/512 (RFC 8332; plain
    /// ssh-rsa, SHA-1, is refused).
    pub fn verify(&self, alg: &str, msg: &[u8], sig: &[u8]) -> bool {
        let mut r = Reader::new(sig);
        let (Ok(name), Ok(s)) = (r.text(), r.string()) else { return false };
        if name != alg {
            return false;
        }
        match (self, alg) {
            (UserKey::Ed25519(pk), "ssh-ed25519") => s.try_into().map(|s: [u8; 64]| ed25519::verify(pk, msg, &s)).unwrap_or(false),
            (UserKey::Rsa(pk), "rsa-sha2-256") => pk.verify_pkcs1(rsa::Hash::Sha256, msg, s),
            (UserKey::Rsa(pk), "rsa-sha2-512") => pk.verify_pkcs1(rsa::Hash::Sha512, msg, s),
            _ => false,
        }
    }
}

/// The keys of an authorized_keys file. Lines with options (from=, command=...) are skipped:
/// Phai does not carry them out, so it does not pretend to.
pub fn authorized_keys(text: &str) -> Vec<UserKey> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let kind = w.next()?;
            if kind != "ssh-ed25519" && kind != "ssh-rsa" {
                return None;
            }
            let blob = base64_decode(w.next()?)?;
            let k = UserKey::from_blob(&blob)?;
            // the type in the line must be the type in the blob
            (Reader::new(&blob).string().ok()? == kind.as_bytes()).then_some(k)
        })
        .collect()
}

impl PartialEq for UserKey {
    fn eq(&self, other: &UserKey) -> bool {
        match (self, other) {
            (UserKey::Ed25519(a), UserKey::Ed25519(b)) => a == b,
            (UserKey::Rsa(a), UserKey::Rsa(b)) => a.n == b.n && a.e == b.e,
            _ => false,
        }
    }
}

impl std::fmt::Debug for UserKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UserKey::Ed25519(k) => write!(f, "ssh-ed25519 {}", base64_encode(k)),
            UserKey::Rsa(k) => write!(f, "ssh-rsa ({} bits)", k.n.len() * 8),
        }
    }
}
