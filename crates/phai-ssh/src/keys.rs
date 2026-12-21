//! Keys: OpenSSH's private key file (openssh-key-v1, unencrypted or with a passphrase
//! (aes256-ctr, bcrypt_pbkdf), as OpenSSH's PROTOCOL.key describes it), authorized_keys lines (sshd(8) "AUTHORIZED_KEYS FILE FORMAT"), the public key
//! blobs of RFC 4253 6.6 / RFC 8709 / RFC 8332 / RFC 5656, and base64 (RFC 4648 4).

use crate::wire::{Reader, Writer};
use phai_crypto::{ecdsa, ed25519, rsa, Sha256};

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
        fingerprint_of(&self.blob())
    }

    /// Reads an unencrypted openssh-key-v1 file holding an ssh-ed25519 key.
    pub fn from_openssh(text: &str) -> Option<HostKey> {
        HostKey::read_openssh(text).ok()
    }

    /// As [`HostKey::from_openssh`], with what is wrong when it can't be read: the server's host
    /// key and the client's user key are read alike. A file with a passphrase: [`KeyFileError::Encrypted`].
    pub fn read_openssh(text: &str) -> Result<HostKey, KeyFileError> {
        HostKey::read_openssh_with(text, None)
    }

    /// An openssh-key-v1 file read, unencrypted or, with `passphrase`, encrypted as ssh-keygen
    /// writes it (aes256-ctr under bcrypt_pbkdf; PROTOCOL.key). A wrong passphrase:
    /// [`KeyFileError::WrongPassphrase`] (the two check words differ).
    pub fn read_openssh_with(text: &str, passphrase: Option<&[u8]>) -> Result<HostKey, KeyFileError> {
        if text.contains("PuTTY-User-Key-File") {
            return Err(KeyFileError::Putty);
        }
        // a key file is a few kilobytes: anything far longer is not one (and is not read whole)
        if text.len() > MAX_KEY_FILE {
            return Err(KeyFileError::Damaged);
        }
        if !text.lines().any(|l| l.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----")) {
            return Err(KeyFileError::NotOpenSsh);
        }
        let body: String = text
            .lines()
            .skip_while(|l| !l.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----"))
            .skip(1)
            .take_while(|l| !l.starts_with("-----END"))
            .collect();
        let damaged = || KeyFileError::Damaged;
        let b = base64_decode(&body).ok_or_else(damaged)?;
        let rest = b.strip_prefix(b"openssh-key-v1\0").ok_or(KeyFileError::NotOpenSsh)?;
        let mut r = Reader::new(rest);
        let (cipher, kdf) = (r.string().map_err(|_| damaged())?, r.string().map_err(|_| damaged())?);
        let options = r.string().map_err(|_| damaged())?;
        if r.u32().map_err(|_| damaged())? != 1 {
            return Err(damaged());
        }
        r.string().map_err(|_| damaged())?; // the public key
        let mut private = r.string().map_err(|_| damaged())?.to_vec();
        match (cipher, kdf) {
            (b"none", b"none") => {}
            (b"aes256-ctr", b"bcrypt") => {
                let Some(pass) = passphrase else { return Err(KeyFileError::Encrypted) };
                let mut o = Reader::new(options);
                let salt = o.string().map_err(|_| damaged())?;
                let rounds = o.u32().map_err(|_| damaged())?;
                // ssh-keygen's salt is 16 bytes and its rounds 16 by default (-a): a file asking
                // for a great many would hold the machine for minutes, so it is refused
                if salt.is_empty() || salt.len() > 64 || rounds == 0 || rounds > MAX_ROUNDS || private.len() % 16 != 0 {
                    return Err(damaged());
                }
                let mut kiv = [0u8; 48];
                phai_crypto::bcrypt::bcrypt_pbkdf(pass, salt, rounds, &mut kiv).ok_or_else(damaged)?;
                let iv: [u8; 16] = kiv[32..].try_into().unwrap();
                phai_crypto::aes::ctr128(&kiv[..32], &iv, &mut private).ok_or_else(damaged)?;
                phai_crypto::zeroize(&mut kiv);
            }
            _ => return Err(KeyFileError::Encrypted), // another cipher (aes256-gcm, chacha20-poly1305): not read
        }
        let out = HostKey::from_private_section(&private, passphrase.is_some());
        phai_crypto::zeroize(&mut private);
        out
    }

    fn from_private_section(private: &[u8], had_passphrase: bool) -> Result<HostKey, KeyFileError> {
        let damaged = || KeyFileError::Damaged;
        let mut p = Reader::new(private);
        if p.u32().map_err(|_| damaged())? != p.u32().map_err(|_| damaged())? {
            // the check words differ: a wrong passphrase, or damage
            return Err(if had_passphrase { KeyFileError::WrongPassphrase } else { damaged() });
        }
        if p.string().map_err(|_| damaged())? != b"ssh-ed25519" {
            return Err(KeyFileError::NotEd25519);
        }
        let public: [u8; 32] = p.string().ok().and_then(|x| x.try_into().ok()).ok_or_else(damaged)?;
        let both = p.string().map_err(|_| damaged())?;
        let seed: [u8; 32] = both.get(..32).and_then(|x| x.try_into().ok()).ok_or_else(damaged)?;
        let k = HostKey::from_seed(seed);
        if k.public == public {
            Ok(k)
        } else {
            Err(damaged())
        }
    }

    /// The private section of PROTOCOL.key: the check words, the key, the comment, then padding
    /// 1, 2, 3... to a whole number of `block` bytes.
    fn private_section(&self, comment: &str, check: u32, block: usize) -> Vec<u8> {
        let mut private = Writer::default();
        private.u32(check).u32(check).text("ssh-ed25519").string(&self.public);
        let mut both = self.seed.to_vec();
        both.extend_from_slice(&self.public);
        private.string(&both).text(comment);
        phai_crypto::zeroize(&mut both);
        let mut pad = 1u8;
        while private.0.len() % block != 0 {
            private.0.push(pad);
            pad += 1;
        }
        private.0
    }

    fn armour(bytes: &[u8]) -> String {
        let b64 = base64_encode(bytes);
        let mut s = String::from("-----BEGIN OPENSSH PRIVATE KEY-----\n");
        for c in b64.as_bytes().chunks(70) {
            s.push_str(std::str::from_utf8(c).unwrap());
            s.push('\n');
        }
        s.push_str("-----END OPENSSH PRIVATE KEY-----\n");
        s
    }

    /// Writes an openssh-key-v1 file for this key (so OpenSSH tools can read Phai's key too).
    pub fn to_openssh(&self, comment: &str, check: u32) -> String {
        let mut private = self.private_section(comment, check, 8);
        let mut w = Writer::default();
        w.raw(b"openssh-key-v1\0").text("none").text("none").string(b"").u32(1).string(&self.blob()).string(&private);
        phai_crypto::zeroize(&mut private);
        let s = HostKey::armour(&w.0);
        phai_crypto::zeroize(&mut w.0);
        s
    }

    /// Writes an openssh-key-v1 file protected by `passphrase`, as `ssh-keygen -N` does: the
    /// private section encrypted with aes256-ctr under a key and IV from bcrypt_pbkdf(passphrase,
    /// `salt`, `rounds`) (PROTOCOL.key). `salt` and `check` are the caller's random bytes.
    /// None for an empty passphrase (that is [`HostKey::to_openssh`]) or rounds out of 1..=[`MAX_ROUNDS`].
    pub fn to_openssh_sealed(&self, comment: &str, passphrase: &[u8], salt: &[u8; 16], rounds: u32, check: u32) -> Option<String> {
        if passphrase.is_empty() || rounds == 0 || rounds > MAX_ROUNDS {
            return None;
        }
        let mut private = self.private_section(comment, check, 16);
        let mut kiv = [0u8; 48];
        phai_crypto::bcrypt::bcrypt_pbkdf(passphrase, salt, rounds, &mut kiv)?;
        let iv: [u8; 16] = kiv[32..].try_into().unwrap();
        phai_crypto::aes::ctr128(&kiv[..32], &iv, &mut private)?;
        phai_crypto::zeroize(&mut kiv);
        let mut options = Writer::default();
        options.string(salt).u32(rounds);
        let mut w = Writer::default();
        w.raw(b"openssh-key-v1\0").text("aes256-ctr").text("bcrypt").string(&options.0).u32(1).string(&self.blob()).string(&private);
        Some(HostKey::armour(&w.0))
    }

    /// The public key's line, as a `.pub` file and authorized_keys hold it.
    pub fn public_line(&self, comment: &str) -> String {
        let c: String = comment.chars().filter(|c| !c.is_control()).collect();
        if c.trim().is_empty() {
            format!("ssh-ed25519 {}", base64_encode(&self.blob()))
        } else {
            format!("ssh-ed25519 {} {}", base64_encode(&self.blob()), c.trim())
        }
    }
}

/// The longest private key file read: OpenSSH's largest (RSA 16384 bits) is under 13 KB.
pub const MAX_KEY_FILE: usize = 64 * 1024;

/// The most bcrypt_pbkdf rounds a key file may ask for (ssh-keygen's default is 16).
pub const MAX_ROUNDS: u32 = 1000;

/// The rounds Phai writes a key with: a little over ssh-keygen's 16, about a second on an old
/// machine, so a stick that is lost costs a guesser that second for every passphrase tried.
pub const ROUNDS: u32 = 32;

/// A key a user may log in with.
#[derive(Clone)]
pub enum UserKey {
    Ed25519([u8; 32]),
    Rsa(rsa::PublicKey),
    /// ecdsa-sha2-nistp256 or -nistp384 (RFC 5656 3.1): the curve's name and the point Q
    /// (04 || x || y), checked to be on the curve.
    Ecdsa(EcCurve, Vec<u8>),
}

/// The ECDSA curves a user's key may be on (RFC 5656 10.1); nistp521 is not taken (phai-crypto
/// has no P-521).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EcCurve {
    P256,
    P384,
}

impl EcCurve {
    /// From the key type's name (ecdsa-sha2-nistp256...).
    pub fn of_kind(kind: &str) -> Option<EcCurve> {
        match kind {
            "ecdsa-sha2-nistp256" => Some(EcCurve::P256),
            "ecdsa-sha2-nistp384" => Some(EcCurve::P384),
            _ => None,
        }
    }

    pub fn kind(self) -> &'static str {
        match self {
            EcCurve::P256 => "ecdsa-sha2-nistp256",
            EcCurve::P384 => "ecdsa-sha2-nistp384",
        }
    }

    fn name(self) -> &'static str {
        &self.kind()[11..]
    }

    /// Whether `q` is a point on the curve (uncompressed, coordinates below p): an ECDH with the
    /// scalar 1, which checks the point first (phai-crypto, SP 800-56A 5.6.2.3.4).
    fn holds(self, q: &[u8]) -> bool {
        match self {
            EcCurve::P256 => {
                let mut one = [0u8; 32];
                one[31] = 1;
                q.len() == 65 && phai_crypto::p256::shared(&one, q).is_some()
            }
            EcCurve::P384 => {
                let mut one = [0u8; 48];
                one[47] = 1;
                q.len() == 97 && phai_crypto::p384::shared(&one, q).is_some()
            }
        }
    }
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
                // RSA keys under 2048 bits (counted to the top bit) are refused, as OpenSSH does
                // since 9.0, and so is a public exponent that is even, below 3 or over 64 bits
                // (e = 1 would make the signature the message itself)
                let bits = n.first().map_or(0, |top| n.len() * 8 - top.leading_zeros() as usize);
                let e_ok = !e.is_empty() && e.len() <= 8 && e[e.len() - 1] & 1 == 1 && !(e.len() == 1 && e[0] < 3);
                ((2048..=16384).contains(&bits) && e_ok).then_some(UserKey::Rsa(rsa::PublicKey { n, e }))
            }
            kind @ (b"ecdsa-sha2-nistp256" | b"ecdsa-sha2-nistp384") => {
                let curve = EcCurve::of_kind(std::str::from_utf8(kind).ok()?)?;
                // the curve's name inside must be the type's, and the point a point of that curve
                if r.string().ok()? != curve.name().as_bytes() {
                    return None;
                }
                let q = r.string().ok()?;
                curve.holds(q).then(|| UserKey::Ecdsa(curve, q.to_vec()))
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
            (UserKey::Rsa(pk), "rsa-sha2-256") => pk.verify_pkcs1(rsa::Hash::Sha256, msg, &rsa_full_length(pk, s)),
            (UserKey::Rsa(pk), "rsa-sha2-512") => pk.verify_pkcs1(rsa::Hash::Sha512, msg, &rsa_full_length(pk, s)),
            // RFC 5656 3.1.2: the blob holds mpint r and mpint s; the hash is the curve's (SHA-256, SHA-384)
            (UserKey::Ecdsa(curve, q), a) if a == curve.kind() => {
                let mut i = Reader::new(s);
                let (Ok(r), Ok(ss)) = (i.string(), i.string()) else { return false };
                let (r, ss) = (strip_zeros(r), strip_zeros(ss));
                match curve {
                    EcCurve::P256 => r.len() <= 32 && ss.len() <= 32 && phai_crypto::p256::verify(q, &Sha256::digest(msg), r, ss),
                    EcCurve::P384 => r.len() <= 48 && ss.len() <= 48 && phai_crypto::p384::verify(q, &phai_crypto::sha512::sha384(msg), r, ss),
                }
            }
            _ => false,
        }
    }
}

/// An RSA signature as long as the modulus: some clients drop its leading zero bytes, and
/// OpenSSH puts them back (ssh-rsa.c); one longer than the modulus is left as it is (refused).
fn rsa_full_length(pk: &rsa::PublicKey, sig: &[u8]) -> Vec<u8> {
    let k = pk.n.len();
    if sig.len() < k {
        let mut v = vec![0u8; k - sig.len()];
        v.extend_from_slice(sig);
        v
    } else {
        sig.to_vec()
    }
}

/// Why a private key file was not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyFileError {
    /// Not an OpenSSH private key at all.
    NotOpenSsh,
    /// PuTTY's own format (.ppk).
    Putty,
    /// Encrypted with a passphrase.
    Encrypted,
    /// Another kind of key (RSA, ECDSA...).
    NotEd25519,
    /// Its bytes don't hold together.
    Damaged,
    /// Encrypted, and the passphrase given does not open it.
    WrongPassphrase,
}

impl std::fmt::Display for KeyFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            KeyFileError::NotOpenSsh => "not an OpenSSH private key",
            KeyFileError::Putty => "a PuTTY key (.ppk): save it in OpenSSH's format (PuTTYgen: Conversions, Export OpenSSH key)",
            KeyFileError::Encrypted => "protected by a passphrase, which is not asked for yet: make a key without one for this, or remove it (ssh-keygen -p)",
            KeyFileError::NotEd25519 => "not an ssh-ed25519 key: RSA and ECDSA user keys are not read yet (ssh-keygen -t ed25519 makes one)",
            KeyFileError::Damaged => "damaged: its parts don't hold together",
            KeyFileError::WrongPassphrase => "the passphrase does not open it",
        })
    }
}

/// OpenSSH's fingerprint of a public key blob, as `ssh-keygen -l` writes it: `SHA256:` and
/// base64 without padding.
pub fn fingerprint_of(blob: &[u8]) -> String {
    format!("SHA256:{}", base64_encode(&Sha256::digest(blob)).trim_end_matches('='))
}

fn strip_zeros(b: &[u8]) -> &[u8] {
    let i = b.iter().position(|x| *x != 0).unwrap_or(b.len());
    &b[i..]
}

/// Whether `sig` (a signature blob) signs the exchange hash `h` with the host key `k_s` under
/// `alg` (RFC 4253 8): ssh-ed25519 and rsa-sha2-256/512 as a user's key is checked
/// ([`UserKey::verify`]), ecdsa-sha2-nistp256 as RFC 5656 3.1 says (over SHA-256 of `h`).
pub fn host_signature_ok(alg: &str, k_s: &[u8], h: &[u8], sig: &[u8]) -> bool {
    match alg {
        "ssh-ed25519" | "rsa-sha2-256" | "rsa-sha2-512" => {
            let want = if alg == "ssh-ed25519" { "ssh-ed25519" } else { "ssh-rsa" };
            Reader::new(k_s).text().is_ok_and(|t| t == want) && UserKey::from_blob(k_s).is_some_and(|k| k.verify(alg, h, sig))
        }
        "ecdsa-sha2-nistp256" => {
            let mut k = Reader::new(k_s);
            let (Ok(name), Ok(curve), Ok(q)) = (k.text(), k.text(), k.string()) else { return false };
            let mut s = Reader::new(sig);
            let (Ok(sname), Ok(inner)) = (s.text(), s.string()) else { return false };
            let mut i = Reader::new(inner);
            let (Ok(r), Ok(ss)) = (i.string(), i.string()) else { return false };
            let (r, ss) = (strip_zeros(r), strip_zeros(ss));
            name == alg && curve == "nistp256" && sname == alg && r.len() <= 32 && ss.len() <= 32 && ecdsa::Curve::p256().verify(q, &Sha256::digest(h), r, ss)
        }
        _ => false,
    }
}

/// Whether `b` is exactly one public key's blob: its parts, and nothing after them.
pub fn blob_is_whole(b: &[u8]) -> bool {
    let mut r = Reader::new(b);
    let parts = match r.string() {
        Ok(b"ssh-ed25519") => 1,
        Ok(k) if k == b"ssh-rsa" || k.starts_with(b"ecdsa-") => 2,
        _ => return false,
    };
    (0..parts).all(|_| r.string().is_ok()) && r.left() == 0
}

/// The key types phai-ssh lets a user log in with.
pub const KINDS: [&str; 4] = ["ssh-ed25519", "ssh-rsa", "ecdsa-sha2-nistp256", "ecdsa-sha2-nistp384"];

/// The keys of an authorized_keys file. Lines with options (from=, command=...) are skipped:
/// Phai does not carry them out, so it does not pretend to.
pub fn authorized_keys(text: &str) -> Vec<UserKey> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let kind = w.next()?;
            if !KINDS.contains(&kind) {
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
            (UserKey::Ecdsa(c, a), UserKey::Ecdsa(d, b)) => c == d && a == b,
            _ => false,
        }
    }
}

impl std::fmt::Debug for UserKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UserKey::Ed25519(k) => write!(f, "ssh-ed25519 {}", base64_encode(k)),
            UserKey::Rsa(k) => write!(f, "ssh-rsa ({} bits)", k.n.len() * 8),
            UserKey::Ecdsa(c, q) => write!(f, "{} {}", c.kind(), base64_encode(q)),
        }
    }
}
