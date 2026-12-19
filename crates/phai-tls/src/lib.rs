//! TLS 1.3, the client side, from RFC 8446: the record layer (5), the handshake (4: ClientHello
//! with X25519 and secp256r1 key shares, ServerHello, the encrypted EncryptedExtensions,
//! Certificate, CertificateVerify and Finished), the key schedule (7.1-7.3) over the suite's hash
//! and application data both ways. Cipher suites: TLS_AES_128_GCM_SHA256, TLS_AES_256_GCM_SHA384
//! and TLS_CHACHA20_POLY1305_SHA256. Every cipher is Phai's own (phai-crypto). For mail (สารไผ่),
//! the browser and Phai Server's HTTPS; `starttls` brings SMTP, IMAP and POP3 up to TLS.
//!
//! The server is checked (`Verify::Roots`): its certificate chain up to a trusted root, its name,
//! the dates (cert.rs), and its CertificateVerify signature over the handshake (4.4.3).
//! A CertificateRequest (mail servers send one) is answered with no certificate (4.4.2).
//! KeyUpdate (4.6.3) both ways, so a connection may stay open for hours (IMAP IDLE); ALPN (RFC 7301).
//! HelloRetryRequest (4.1.4): a server that wants secp384r1, or a cookie, gets a second ClientHello.
//! Session tickets (4.6.1) and resumption with a PSK and a new key exchange (2.2, psk_dhe_ke):
//! `tickets` gathers what the server gives, `Tls::resume` uses one.
//! Not yet: 0-RTT; client certificates of our own; revocation (`client` checks it: see there).

pub mod cert;
pub mod client;
pub mod server;
pub mod x509;
pub mod starttls;

// The asking side with TLS 1.2 for older servers and revocation (OCSP stapled or asked, CRLs),
// on the machine's roots (Windows' ROOT store too): `phai_tls::connect(tcp, host, &Config)`.
pub use client::revoke::Revocation;
pub use client::{connect, Config, Stream, Suite, Versions};

use phai_crypto::ecdsa::Curve;
use phai_crypto::mac::{hkdf_expand_with, hkdf_extract_with, hmac, Digest, Hash};
use phai_crypto::{aes, chacha, x25519, Sha256};
use std::io::{self, Read, Write};

/// How the server's certificate is checked.
#[derive(Debug, Clone)]
pub enum Verify {
    /// Not checked: only for a server this machine runs for a test. The connection is encrypted but
    /// anyone in between could pretend to be the server.
    None,
    /// Checked against these roots, at the current time.
    Roots(Vec<cert::Cert>),
    /// Checked against the machine's roots (`cert::system_roots`, read once and kept).
    System,
}

impl Verify {
    /// The roots this machine trusts (Windows' ROOT store, or the system's bundle).
    pub fn system() -> Verify {
        Verify::System
    }

    /// The roots to check against: none when nothing is checked.
    fn roots(&self) -> Option<&[cert::Cert]> {
        match self {
            Verify::None => None,
            Verify::Roots(r) => Some(r),
            Verify::System => Some(client::roots::system()),
        }
    }
}

/// How the asking side connects: what it checks and offers. `Tls::connect*` ask for TLS 1.3 alone
/// with no revocation check, as they always have; `phai_tls::connect` sets them from its `Config`.
pub(crate) struct Ask<'a> {
    pub verify: Verify,
    pub alpn: &'a [&'a str],
    /// The time certificates are checked at (seconds since 1970) instead of now: for tests.
    pub now: Option<i64>,
    /// Whether to ask if the server's certificate was revoked (its stapled OCSP answer first).
    pub revocation: Option<client::revoke::Revocation>,
    pub versions: Versions,
    /// Certificates a person accepted for a host after a refusal (host, the server's own DER).
    pub accept: &'a [(String, Vec<u8>)],
    /// Thumbprints that are the whole check for a host (`client::Config::pins`).
    pub pins: &'a [(String, Vec<u8>)],
    pub resume: Option<&'a Ticket>,
    pub identity: Option<&'a Identity>,
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// The server said something the specification does not allow, or that this client does not do.
    Protocol(String),
    /// An alert from the server (RFC 8446 6): level, description.
    Alert(u8, u8),
    /// A record's tag did not match: changed on the way, or the keys differ.
    BadRecord,
    /// The server's Finished did not match the handshake both sides saw.
    BadFinished,
    /// The server's certificates do not prove who it is: why, and the certificates it sent (its own
    /// first; empty when it sent none), for a browser's "accept this certificate" (`Config::accept`).
    Certificate(cert::Problem, Vec<Vec<u8>>),
    /// The server did not sign the handshake with its certificate's key.
    BadCertificateVerify,
    /// The mail server's plain words before TLS (STARTTLS) went wrong: what it said.
    StartTls(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Protocol(s) => write!(f, "TLS: {s}"),
            Error::Alert(l, d) => write!(f, "TLS alert {d} (level {l})"),
            Error::BadRecord => write!(f, "TLS: a record failed its check (bad_record_mac)"),
            Error::BadFinished => write!(f, "TLS: the server's Finished does not match (decrypt_error)"),
            Error::Certificate(p, _) => write!(f, "TLS: the server's certificate: {p}"),
            Error::BadCertificateVerify => write!(f, "TLS: the server's CertificateVerify does not verify"),
            Error::StartTls(s) => write!(f, "STARTTLS: {s}"),
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

fn proto<T>(s: &str) -> Result<T, Error> {
    Err(Error::Protocol(s.into()))
}

pub const AES_128_GCM_SHA256: u16 = 0x1301;
pub const AES_256_GCM_SHA384: u16 = 0x1302;
pub const CHACHA20_POLY1305_SHA256: u16 = 0x1303;
const SUITES: [u16; 3] = [AES_128_GCM_SHA256, AES_256_GCM_SHA384, CHACHA20_POLY1305_SHA256];
/// TLS 1.2's suites (ECDHE and AEAD only: RFC 5289, RFC 7905), ECDSA before RSA of each cipher.
const SUITES12: [u16; 6] = [0xc02b, 0xc02f, 0xc02c, 0xc030, 0xcca9, 0xcca8];
/// The extensions a TLS 1.2 ServerHello may answer ours with: server_name, status_request,
/// ec_point_formats, ALPN, extended_master_secret, renegotiation_info.
const TLS12_ANSWERS: [u16; 8] = [0, 5, 11, 16, 18, 23, 35, 0xff01];

/// The TLS 1.3 suite with the same AEAD and hash as a TLS 1.2 suite (its records and PRF).
fn suite13_of(suite12: u16) -> u16 {
    match suite12 {
        0xc02c | 0xc030 => AES_256_GCM_SHA384,
        0xcca8 | 0xcca9 => CHACHA20_POLY1305_SHA256,
        _ => AES_128_GCM_SHA256,
    }
}
const X25519_GROUP: u16 = 0x001d;
const SECP256R1_GROUP: u16 = 0x0017;
const SECP384R1_GROUP: u16 = 0x0018;

/// The longest handshake message taken (a certificate chain is some kilobytes; 4.4.2 allows 16 MiB).
const MAX_HANDSHAKE: usize = 1 << 20;

/// The hash a cipher suite's key schedule runs on (B.4).
pub fn suite_hash(suite: u16) -> Hash {
    if suite == AES_256_GCM_SHA384 {
        Hash::Sha384
    } else {
        Hash::Sha256
    }
}

/// HKDF-Expand-Label (RFC 8446 7.1), over SHA-256.
pub fn expand_label(secret: &[u8], label: &str, context: &[u8], len: usize) -> Vec<u8> {
    expand_label_with(Hash::Sha256, secret, label, context, len)
}

/// HKDF-Expand-Label over the hash `h`.
pub fn expand_label_with(h: Hash, secret: &[u8], label: &str, context: &[u8], len: usize) -> Vec<u8> {
    let full = format!("tls13 {label}");
    let mut info = Vec::new();
    info.extend_from_slice(&(len as u16).to_be_bytes());
    info.push(full.len() as u8);
    info.extend_from_slice(full.as_bytes());
    info.push(context.len() as u8);
    info.extend_from_slice(context);
    hkdf_expand_with(h, secret, &info, len)
}

/// Derive-Secret (RFC 8446 7.1): over the transcript hash, SHA-256.
pub fn derive_secret(secret: &[u8], label: &str, transcript_hash: &[u8; 32]) -> [u8; 32] {
    expand_label(secret, label, transcript_hash, 32).try_into().unwrap_or([0; 32])
}

/// Derive-Secret over the hash `h` (the transcript hash given is `h`'s).
pub fn derive_secret_with(h: Hash, secret: &[u8], label: &str, transcript_hash: &[u8]) -> Vec<u8> {
    expand_label_with(h, secret, label, transcript_hash, h.len())
}

/// One direction's record protection: the AEAD, its key and IV, and the sequence number.
struct Keys {
    suite: u16,
    key: Vec<u8>,
    iv: [u8; 12],
    seq: u64,
    /// TLS 1.2's records (RFC 5246 6.2.3.3): the type in the header, the sequence number and the
    /// header in the AAD; GCM's nonce is 4 fixed bytes and 8 sent with each record (RFC 5288 3),
    /// ChaCha20's 12 bytes XORed with the sequence number (RFC 7905 2).
    v12: bool,
}

impl Keys {
    fn new(suite: u16, secret: &[u8]) -> Keys {
        let h = suite_hash(suite);
        let klen = if suite == AES_128_GCM_SHA256 { 16 } else { 32 };
        let iv: [u8; 12] = expand_label_with(h, secret, "iv", &[], 12).try_into().unwrap_or([0; 12]);
        Keys { suite, key: expand_label_with(h, secret, "key", &[], klen), iv, seq: 0, v12: false }
    }

    /// TLS 1.2's keys from the key block: `suite` as the TLS 1.3 suite of the same AEAD, `fixed`
    /// GCM's 4 bytes (the rest zero, so the nonce is they and the sequence number) or ChaCha20's 12.
    fn v12(suite: u16, key: Vec<u8>, fixed: &[u8]) -> Keys {
        let mut iv = [0u8; 12];
        iv[..fixed.len()].copy_from_slice(fixed);
        Keys { suite, key, iv, seq: 0, v12: true }
    }

    /// TLS 1.2: seals one record of type `typ`: what follows its header (GCM's explicit nonce first).
    fn seal12(&mut self, typ: u8, plain: &[u8]) -> Vec<u8> {
        let seq = self.seq;
        let mut aad = seq.to_be_bytes().to_vec();
        aad.extend_from_slice(&[typ, 3, 3, (plain.len() >> 8) as u8, plain.len() as u8]);
        let sealed = self.seal(&aad, plain);
        if self.suite == CHACHA20_POLY1305_SHA256 {
            sealed
        } else {
            [&seq.to_be_bytes()[..], &sealed].concat()
        }
    }

    /// TLS 1.2: opens one record of type `typ` (the nonce GCM's sender chose, as it came).
    fn open12(&mut self, typ: u8, body: &[u8]) -> Option<Vec<u8>> {
        let seq = self.seq;
        let mut n = self.iv;
        let ct = if self.suite == CHACHA20_POLY1305_SHA256 {
            for (i, b) in seq.to_be_bytes().iter().enumerate() {
                n[4 + i] ^= b;
            }
            body
        } else {
            n[4..].copy_from_slice(body.get(..8)?);
            &body[8..]
        };
        let len = ct.len().checked_sub(16)?;
        let mut aad = seq.to_be_bytes().to_vec();
        aad.extend_from_slice(&[typ, 3, 3, (len >> 8) as u8, len as u8]);
        self.seq += 1;
        if self.suite == CHACHA20_POLY1305_SHA256 {
            chacha::open(&self.key.clone().try_into().ok()?, &n, &aad, ct)
        } else {
            aes::gcm_open(&self.key, &n, &aad, ct)
        }
    }

    /// The per-record nonce (5.3): the IV with the sequence number in its last 8 bytes.
    fn nonce(&mut self) -> [u8; 12] {
        let mut n = self.iv;
        for (i, b) in self.seq.to_be_bytes().iter().enumerate() {
            n[4 + i] ^= b;
        }
        self.seq += 1;
        n
    }

    fn seal(&mut self, aad: &[u8], plain: &[u8]) -> Vec<u8> {
        let n = self.nonce();
        if self.suite != CHACHA20_POLY1305_SHA256 {
            aes::gcm_seal(&self.key, &n, aad, plain)
        } else {
            chacha::seal(&self.key.clone().try_into().unwrap_or([0; 32]), &n, aad, plain)
        }
    }

    fn open(&mut self, aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        let n = self.nonce();
        if self.suite != CHACHA20_POLY1305_SHA256 {
            aes::gcm_open(&self.key, &n, aad, sealed)
        } else {
            chacha::open(&self.key.clone().try_into().unwrap_or([0; 32]), &n, aad, sealed)
        }
    }
}

/// A TLS 1.3 connection over a byte stream.
pub struct Tls<S: Read + Write> {
    io: S,
    read_keys: Option<Keys>,
    write_keys: Option<Keys>,
    /// Plaintext of handshake messages not yet taken.
    hs_buf: Vec<u8>,
    /// Application data received and not yet read.
    app_buf: Vec<u8>,
    closed: bool,
    pub suite: u16,
    /// The server's certificates (DER), first its own.
    pub certificates: Vec<Vec<u8>>,
    /// The trusted root the chain ended at (DER), when checked.
    pub root: Option<Vec<u8>>,
    /// The key exchange the server chose: 0x001d X25519, 0x0017 secp256r1.
    pub group: u16,
    /// The protocol the server chose by ALPN (RFC 7301), when one was offered and it chose.
    pub alpn: Option<String>,
    /// The application traffic secrets now in use (7.1), for KeyUpdate (7.2): the server's, ours.
    read_secret: Vec<u8>,
    write_secret: Vec<u8>,
    /// Key updates seen from the server and made by us.
    pub updates: (u32, u32),
    /// Tickets the server gave on this connection (NewSessionTicket), for `Tls::resume`.
    pub tickets: Vec<Ticket>,
    /// This connection was resumed from a ticket (no certificate was sent this time).
    pub resumed: bool,
    /// The server's certificates came compressed (RFC 8879, Brotli).
    pub certificate_compressed: bool,
    host: String,
    res_master: Vec<u8>,
    /// 0x0304 for TLS 1.3, 0x0303 for TLS 1.2 (asking side only).
    pub version: u16,
    /// TLS 1.2: the server's keys, taken up at its change_cipher_spec (RFC 5246 7.1).
    read_next: Option<Keys>,
    /// The handshake is over: a change_cipher_spec now is an unexpected record (RFC 8446 5).
    hs_done: bool,
}

/// What a client presents when a server asks (บร4): its certificates, its own first, and the
/// P-256 private key of the first.
#[derive(Clone)]
pub struct Identity {
    pub chain: Vec<Vec<u8>>,
    pub key: [u8; 32],
}

/// A session ticket (RFC 8446 4.6.1): what lets the next connection to the same server skip the
/// certificate, with a fresh key exchange all the same (psk_dhe_ke). The PSK is a secret: kept in
/// memory only.
#[derive(Clone)]
pub struct Ticket {
    pub host: String,
    pub suite: u16,
    /// The key exchange the server chose when it gave the ticket, offered first when resuming.
    pub group: u16,
    psk: Vec<u8>,
    ticket: Vec<u8>,
    age_add: u32,
    /// Seconds it may be used, from the server (at most 7 days).
    pub lifetime: u32,
    issued: std::time::Instant,
    /// The certificates that proved the server when the ticket was given, and their root.
    pub certificates: Vec<Vec<u8>>,
    pub root: Option<Vec<u8>>,
}

impl std::fmt::Debug for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Ticket {{ host: {:?}, suite: {:04x}, lifetime: {} s, {} bytes }}", self.host, self.suite, self.lifetime, self.ticket.len())
    }
}

impl Ticket {
    /// Still to be used: not older than its lifetime (and never more than 7 days, 4.6.1).
    pub fn fresh(&self) -> bool {
        self.issued.elapsed().as_secs() < u64::from(self.lifetime.min(604_800))
    }
}

/// A NewSessionTicket body (4.6.1): lifetime, age_add, nonce, ticket.
fn parse_ticket(b: &[u8]) -> Option<(u32, u32, Vec<u8>, Vec<u8>)> {
    let lifetime = u32::from_be_bytes(b.get(0..4)?.try_into().ok()?);
    let age_add = u32::from_be_bytes(b.get(4..8)?.try_into().ok()?);
    let nl = *b.get(8)? as usize;
    let nonce = b.get(9..9 + nl)?.to_vec();
    let p = 9 + nl;
    let tl = u16::from_be_bytes([*b.get(p)?, *b.get(p + 1)?]) as usize;
    let ticket = b.get(p + 2..p + 2 + tl)?.to_vec();
    (!ticket.is_empty()).then_some((lifetime, age_add, nonce, ticket))
}

fn u24(b: &[u8]) -> usize {
    ((b[0] as usize) << 16) | ((b[1] as usize) << 8) | b[2] as usize
}

fn ext(out: &mut Vec<u8>, kind: u16, body: &[u8]) {
    out.extend_from_slice(&kind.to_be_bytes());
    out.extend_from_slice(&(body.len() as u16).to_be_bytes());
    out.extend_from_slice(body);
}

/// The ClientHello (4.1.2) offering the three suites, X25519 and secp256r1 (a key share for each,
/// so no server needs a HelloRetryRequest for them) and these signature schemes.
pub fn client_hello(host: &str, random: &[u8; 32], session_id: &[u8; 32], share: &[u8; 32], p256_share: &[u8], alpn: &[&str]) -> Vec<u8> {
    hello(host, random, session_id, &[(X25519_GROUP, &share[..]), (SECP256R1_GROUP, p256_share)], alpn, None)
}

/// A ClientHello with these key shares (group, public key) and, after a HelloRetryRequest, the
/// server's cookie given back (4.2.2).
pub fn hello(host: &str, random: &[u8; 32], session_id: &[u8; 32], shares: &[(u16, &[u8])], alpn: &[&str], cookie: Option<&[u8]>) -> Vec<u8> {
    hello_psk(host, random, session_id, shares, alpn, cookie, None)
}

/// The same, offering a ticket (identity, obfuscated age, the hash's length): psk_key_exchange_modes
/// psk_dhe_ke and pre_shared_key, the last extension (4.2.11), its binder left as zeros: the
/// binder is the last `hash length` bytes, computed over all that comes before it (`binder_patch`).
pub fn hello_psk(host: &str, random: &[u8; 32], session_id: &[u8; 32], shares: &[(u16, &[u8])], alpn: &[&str], cookie: Option<&[u8]>, psk: Option<(&[u8], u32, usize)>) -> Vec<u8> {
    hello_full(host, random, session_id, shares, alpn, cookie, psk, Versions::Only13, cookie.is_some())
}

/// A GREASE value (RFC 8701 2): 0x0A0A, 0x1A1A ... 0xFAFA, by the low half of `seed`.
fn grease(seed: u8) -> u16 {
    let n = (seed & 0x0f) as u16;
    (n << 12) | 0x0a00 | (n << 4) | 0x0a
}

/// The extensions a ClientHello carries, in the order of the hello made from `random` (with
/// GREASE as 0x0A0A, padding and pre_shared_key where they fall): for tests, and for a reader
/// that wants to compare hellos.
pub fn hello_extensions(ch: &[u8]) -> Option<Vec<u16>> {
    let mut r = Cur(ch.get(4..)?);
    r.take(2 + 32).ok()?;
    r.v8().ok()?;
    r.v16().ok()?;
    r.v8().ok()?;
    let mut e = Cur(r.v16().ok()?);
    let mut kinds = Vec::new();
    while !e.0.is_empty() {
        let k = e.u16().ok()?;
        e.v16().ok()?;
        kinds.push(if k & 0x0f0f == 0x0a0a && k >> 12 == (k >> 4) & 0x0f { 0x0a0a } else { k });
    }
    Some(kinds)
}

/// The one ClientHello: TLS 1.3, 1.2 or both (`versions`), shaped as a browser's (the extensions
/// people's browsers send, GREASE (RFC 8701) in the suites, groups, key shares, versions and two
/// extensions, the extensions in an order drawn per connection, padding (RFC 7685) as BoringSSL
/// pads), so a site that tells browsers from programs by the hello sees a browser; it offers only
/// what phai-tls does. Everything drawn comes from `random` (the kernel's), so the second hello
/// after a HelloRetryRequest (`retry`) keeps the same GREASE values and order. A stapled OCSP
/// answer and certificate timestamps are always asked (read only when revocation is asked);
/// certificates may come compressed by Brotli (RFC 8879); ECH is GREASE (no ECH config: a server's
/// retry_configs are ignored). With 1.2 offered: its suites, uncompressed points (RFC 8422 5.1.2),
/// the extended master secret (RFC 7627), renegotiation_info of a first handshake (RFC 5746 3.4),
/// session tickets (RFC 5077, taken and not kept: phai-tls resumes TLS 1.3 only); 1.2 alone sends
/// no supported_versions (RFC 8446 4.2.1).
#[allow(clippy::too_many_arguments)]
pub(crate) fn hello_full(host: &str, random: &[u8; 32], session_id: &[u8; 32], shares: &[(u16, &[u8])], alpn: &[&str], cookie: Option<&[u8]>, psk: Option<(&[u8], u32, usize)>, versions: Versions, retry: bool) -> Vec<u8> {
    let drawn = {
        let mut h = Sha256::new();
        h.update(random);
        h.update(b"phai-tls hello shape");
        h.finish()
    };
    let g_suite = grease(drawn[0]);
    let g_first = grease(drawn[1]);
    let mut g_last = grease(drawn[2]);
    if g_last == g_first {
        g_last ^= 0x1010;
    }
    let g_group = grease(drawn[3]);
    let g_version = grease(drawn[4]);
    let suites: Vec<u16> = match versions {
        Versions::Only13 => SUITES.to_vec(),
        Versions::Both => SUITES.iter().chain(SUITES12.iter()).copied().collect(),
        Versions::Only12 => SUITES12.to_vec(),
    };
    let mut b = Vec::new();
    b.extend_from_slice(&[0x03, 0x03]);
    b.extend_from_slice(random);
    b.push(32);
    b.extend_from_slice(session_id);
    b.extend_from_slice(&((suites.len() * 2 + 2) as u16).to_be_bytes());
    b.extend_from_slice(&g_suite.to_be_bytes());
    for c in suites {
        b.extend_from_slice(&c.to_be_bytes());
    }
    b.extend_from_slice(&[1, 0]); // compression: null
    let u16s = |list: &[u16], len_bytes: usize| -> Vec<u8> {
        let n = list.len() * 2;
        let mut v = if len_bytes == 1 { vec![n as u8] } else { (n as u16).to_be_bytes().to_vec() };
        for x in list {
            v.extend_from_slice(&x.to_be_bytes());
        }
        v
    };
    // the extensions whose order is drawn
    let mut exts: Vec<(u16, Vec<u8>)> = Vec::new();
    if !host.is_empty() && host.parse::<std::net::IpAddr>().is_err() {
        // server_name (RFC 6066 3)
        let mut sn = Vec::new();
        sn.extend_from_slice(&((host.len() + 3) as u16).to_be_bytes());
        sn.push(0);
        sn.extend_from_slice(&(host.len() as u16).to_be_bytes());
        sn.extend_from_slice(host.as_bytes());
        exts.push((0, sn));
    }
    exts.push((23, Vec::new())); // extended_master_secret
    exts.push((0xff01, vec![0])); // renegotiation_info, a first handshake
    exts.push((10, u16s(&[g_group, X25519_GROUP, SECP256R1_GROUP, SECP384R1_GROUP], 2))); // supported_groups
    exts.push((11, vec![1, 0])); // ec_point_formats: uncompressed
    exts.push((35, Vec::new())); // session_ticket (RFC 5077), none held
    if !alpn.is_empty() {
        // application_layer_protocol_negotiation (RFC 7301 3.1): names of 1-255 bytes
        let mut list = Vec::new();
        for a in alpn.iter().filter(|a| (1..=255).contains(&a.len())) {
            list.push(a.len() as u8);
            list.extend_from_slice(a.as_bytes());
        }
        let mut body = (list.len() as u16).to_be_bytes().to_vec();
        body.extend_from_slice(&list);
        exts.push((16, body));
    }
    exts.push((5, vec![1, 0, 0, 0, 0])); // status_request: ocsp, no responder ids, no extensions
    // signature_algorithms: a browser's eight first (ECDSA P-256, RSA-PSS, PKCS #1 v1.5 by
    // strength), then Ed25519 and ecdsa_secp521r1_sha512 (Phai's own machines, certificates)
    exts.push((13, u16s(&[0x0403, 0x0804, 0x0401, 0x0503, 0x0805, 0x0501, 0x0806, 0x0601, 0x0807, 0x0603], 2)));
    exts.push((18, Vec::new())); // signed_certificate_timestamp (RFC 6962 3.3.1)
    let mut entries = Vec::new();
    entries.extend_from_slice(&g_group.to_be_bytes());
    entries.extend_from_slice(&[0, 1, 0]); // GREASE's key share: one byte (RFC 8701 3)
    for &(group, key) in shares {
        entries.extend_from_slice(&group.to_be_bytes());
        entries.extend_from_slice(&(key.len() as u16).to_be_bytes());
        entries.extend_from_slice(key);
    }
    let mut ks = (entries.len() as u16).to_be_bytes().to_vec();
    ks.extend_from_slice(&entries);
    exts.push((51, ks)); // key_share
    // psk_key_exchange_modes, psk_dhe_ke, always: a server sends tickets only to a client that
    // lists it (4.2.9; Google, Cloudflare and Office 365 sent none without it)
    exts.push((45, vec![1, 1]));
    match versions {
        Versions::Only13 => exts.push((43, u16s(&[g_version, 0x0304], 1))), // supported_versions
        Versions::Both => exts.push((43, u16s(&[g_version, 0x0304, 0x0303], 1))),
        Versions::Only12 => {}
    }
    if versions != Versions::Only12 {
        exts.push((27, vec![2, 0, 2])); // compress_certificate (RFC 8879 3): brotli
        // encrypted_client_hello as GREASE (draft-ietf-tls-esni 6.2): outer, HKDF-SHA256 with
        // AES-128-GCM, a drawn config id and key, a payload of a drawn size; after a retry the
        // same suite and id, no key, a new payload of the same size
        let mut more = Sha256::new();
        more.update(&drawn);
        more.update(if retry { &b"ech 2"[..] } else { &b"ech 1"[..] });
        let mut fill = more.finish().to_vec();
        let payload_len = 144 + 32 * (drawn[5] as usize & 3);
        let mut i = 0u32;
        while fill.len() < 32 + payload_len {
            let mut h = Sha256::new();
            h.update(&fill[..32]);
            h.update(&i.to_be_bytes());
            fill.extend_from_slice(&h.finish());
            i += 1;
        }
        let mut ech = vec![0, 0, 1, 0, 1, drawn[6]];
        if retry {
            ech.extend_from_slice(&[0, 0]);
        } else {
            ech.extend_from_slice(&[0, 32]);
            ech.extend_from_slice(&fill[..32]);
        }
        ech.extend_from_slice(&(payload_len as u16).to_be_bytes());
        ech.extend_from_slice(&fill[32..32 + payload_len]);
        exts.push((0xfe0d, ech));
    }
    if let Some(c) = cookie {
        exts.push((44, c.to_vec())); // cookie: the server's own bytes, given back as they came
    }
    // the order, drawn (Fisher-Yates) as a browser draws it per connection
    for k in (1..exts.len()).rev() {
        let j = drawn[8 + k % 24] as usize % (k + 1);
        exts.swap(k, j);
    }
    let mut e = Vec::new();
    ext(&mut e, g_first, &[]);
    for (kind, body) in &exts {
        ext(&mut e, *kind, body);
    }
    ext(&mut e, g_last, &[0]);
    let mut psk_ext = Vec::new();
    if let Some((id, age, hlen)) = psk {
        let mut ids = Vec::new();
        ids.extend_from_slice(&(id.len() as u16).to_be_bytes());
        ids.extend_from_slice(id);
        ids.extend_from_slice(&age.to_be_bytes());
        let mut body = (ids.len() as u16).to_be_bytes().to_vec();
        body.extend_from_slice(&ids);
        body.extend_from_slice(&((1 + hlen) as u16).to_be_bytes());
        body.push(hlen as u8);
        body.extend_from_slice(&vec![0u8; hlen]);
        ext(&mut psk_ext, 41, &body); // pre_shared_key, always last
    }
    // padding (RFC 7685) as BoringSSL: a hello of 256-511 bytes made 512 (some servers hang on them)
    let size = 4 + b.len() + 2 + e.len() + psk_ext.len();
    if (0x100..0x200).contains(&size) {
        let pad = 0x200 - size;
        let pad = if pad >= 5 { pad - 4 } else { 1 };
        ext(&mut e, 21, &vec![0u8; pad]);
    }
    e.extend_from_slice(&psk_ext);
    b.extend_from_slice(&(e.len() as u16).to_be_bytes());
    b.extend_from_slice(&e);
    let mut msg = vec![1];
    msg.extend_from_slice(&(b.len() as u32).to_be_bytes()[1..]);
    msg.extend_from_slice(&b);
    msg
}

/// Fills in a ClientHello's PSK binder (4.2.11.2): HMAC with the binder's finished key over the
/// hash of the message up to its binders list.
fn binder_patch(ch: &mut [u8], h: Hash, early: &[u8]) {
    let hl = h.len();
    let truncated = ch.len() - (2 + 1 + hl);
    let binder_key = derive_secret_with(h, early, "res binder", &h.digest(&[]));
    let fk = expand_label_with(h, &binder_key, "finished", &[], hl);
    let b = hmac(h, &fk, &h.digest(&ch[..truncated]));
    let n = ch.len();
    ch[n - hl..].copy_from_slice(&b);
}

/// TLSInnerPlaintext (5.2, 5.4): the content and its real type, the last byte that is not zero
/// padding. Found by a pass over every byte that takes the same steps whatever the padding is,
/// so the time does not tell how much padding the sender chose (5.4 asks for this). None when the
/// record is all zeros.
/// What a TLS SignatureScheme (RFC 8446 4.2.3) means with this key, or None when the two do not
/// go together. In TLS 1.3 an ECDSA scheme names its curve (0x0403 P-256, 0x0503 P-384; P-521 is
/// not taken) and RSA signs only with PSS; in TLS 1.2 (RFC 5246 7.4.1.4.1) an ECDSA scheme names
/// only the hash, and RSA PKCS #1 v1.5 is allowed too.
pub(crate) fn signature_alg(key: &cert::Key, scheme: u16, tls12: bool) -> Option<cert::SigAlg> {
    use cert::{Key, SigAlg};
    use phai_crypto::rsa::Hash;
    let ec = |want384: bool| match key {
        Key::P256(_) => tls12 || !want384,
        Key::P384(_) => tls12 || want384,
        _ => false,
    };
    Some(match (scheme, key) {
        (0x0403, _) if ec(false) => SigAlg::Ecdsa(Hash::Sha256),
        (0x0503, _) if ec(true) => SigAlg::Ecdsa(Hash::Sha384),
        (0x0603, Key::P256(_) | Key::P384(_)) if tls12 => SigAlg::Ecdsa(Hash::Sha512),
        (0x0804, Key::Rsa(_)) => SigAlg::RsaPss(Hash::Sha256),
        (0x0805, Key::Rsa(_)) => SigAlg::RsaPss(Hash::Sha384),
        (0x0806, Key::Rsa(_)) => SigAlg::RsaPss(Hash::Sha512),
        (0x0807, Key::Ed25519(_)) => SigAlg::Ed25519,
        (0x0401, Key::Rsa(_)) if tls12 => SigAlg::RsaPkcs1(Hash::Sha256),
        (0x0501, Key::Rsa(_)) if tls12 => SigAlg::RsaPkcs1(Hash::Sha384),
        (0x0601, Key::Rsa(_)) if tls12 => SigAlg::RsaPkcs1(Hash::Sha512),
        _ => return None,
    })
}

pub(crate) fn inner_plaintext(mut inner: Vec<u8>) -> Option<(u8, Vec<u8>)> {
    let mut end = 0usize; // one past the type byte
    for (i, &b) in inner.iter().enumerate() {
        let nonzero = ((b as usize) | (b as usize).wrapping_neg()) >> (usize::BITS - 1);
        end ^= (end ^ (i + 1)) & nonzero.wrapping_neg();
    }
    if end == 0 {
        return None;
    }
    let kind = inner[end - 1];
    inner.truncate(end - 1);
    Some((kind, inner))
}

/// Two MACs compared in time that does not depend on where they differ (the audit's CRITICAL-02:
/// a Finished was compared with `!=`, which stops at the first byte that differs).
pub(crate) fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Random bytes from the operating system: /dev/urandom, or BCryptGenRandom on Windows.
fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut b = [0u8; N];
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        extern "system" {
            fn BCryptGenRandom(alg: *mut u8, buf: *mut u8, len: u32, flags: u32) -> i32;
        }
        // BCRYPT_USE_SYSTEM_PREFERRED_RNG (2). SAFETY: writes exactly N bytes into `b`.
        if unsafe { BCryptGenRandom(std::ptr::null_mut(), b.as_mut_ptr(), N as u32, 2) } != 0 {
            return Err(io::Error::other("BCryptGenRandom failed"));
        }
    }
    #[cfg(not(windows))]
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b))?;
    Ok(b)
}

impl<S: Read + Write> Tls<S> {
    /// A connection with no keys yet: the start of either side's handshake.
    fn empty(io: S, host: String) -> Tls<S> {
        Tls { io, read_keys: None, write_keys: None, hs_buf: vec![], app_buf: vec![], closed: false, suite: 0, certificates: vec![], root: None, group: 0, alpn: None, read_secret: vec![], write_secret: vec![], updates: (0, 0), tickets: vec![], resumed: false, certificate_compressed: false, host, res_master: vec![], version: 0x0304, read_next: None, hs_done: false }
    }

    /// Opens TLS 1.3 to `host` over `io` (a connected TCP stream).
    pub fn connect(io: S, host: &str, verify: Verify) -> Result<Tls<S>, Error> {
        let private: [u8; 32] = random()?;
        let rnd: [u8; 32] = random()?;
        let sid: [u8; 32] = random()?;
        Tls::handshake(io, host, verify, private, rnd, sid, &[], None)
    }

    /// Opens TLS 1.3 to the server `ticket` came from, offering the ticket (2.2); the server may
    /// accept it (`resumed`, no certificate sent) or fall back to a full handshake, checked as usual.
    pub fn resume(io: S, host: &str, verify: Verify, ticket: &Ticket) -> Result<Tls<S>, Error> {
        if ticket.host != host {
            return proto("a ticket from another server");
        }
        let private: [u8; 32] = random()?;
        let rnd: [u8; 32] = random()?;
        let sid: [u8; 32] = random()?;
        Tls::handshake(io, host, verify, private, rnd, sid, &[], Some(ticket).filter(|t| t.fresh()))
    }

    /// The same, offering these protocols by ALPN (first the most wanted, e.g. "http/1.1"); the
    /// server's choice is in `alpn`.
    pub fn connect_alpn(io: S, host: &str, verify: Verify, alpn: &[&str]) -> Result<Tls<S>, Error> {
        let private: [u8; 32] = random()?;
        let rnd: [u8; 32] = random()?;
        let sid: [u8; 32] = random()?;
        Tls::handshake(io, host, verify, private, rnd, sid, alpn, None)
    }

    /// The same, presenting `identity` when the server asks for a certificate (บร4: a machine's
    /// certificate and its P-256 key); `certificates` stays the server's.
    pub fn connect_as(io: S, host: &str, verify: Verify, alpn: &[&str], identity: &Identity) -> Result<Tls<S>, Error> {
        let private: [u8; 32] = random()?;
        let rnd: [u8; 32] = random()?;
        let sid: [u8; 32] = random()?;
        Tls::handshake_as(io, host, verify, private, rnd, sid, alpn, None, Some(identity))
    }

    /// The same, with the random values given (for tests).
    pub fn connect_with(io: S, host: &str, verify: Verify, private: [u8; 32], rnd: [u8; 32], sid: [u8; 32]) -> Result<Tls<S>, Error> {
        Tls::handshake(io, host, verify, private, rnd, sid, &[], None)
    }

    #[allow(clippy::too_many_arguments)]
    fn handshake(io: S, host: &str, verify: Verify, private: [u8; 32], rnd: [u8; 32], sid: [u8; 32], alpn: &[&str], resume: Option<&Ticket>) -> Result<Tls<S>, Error> {
        Tls::handshake_as(io, host, verify, private, rnd, sid, alpn, resume, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn handshake_as(io: S, host: &str, verify: Verify, private: [u8; 32], rnd: [u8; 32], sid: [u8; 32], alpn: &[&str], resume: Option<&Ticket>, identity: Option<&Identity>) -> Result<Tls<S>, Error> {
        let ask = Ask { verify, alpn, now: None, revocation: None, versions: Versions::Only13, resume, identity, accept: &[], pins: &[] };
        Tls::handshake_ask(io, host, ask, private, rnd, sid)
    }

    /// The one asking side's handshake: TLS 1.3 (RFC 8446 4), or 1.2 (`tls12`) when the server
    /// answers so and `ask.versions` allows it.
    pub(crate) fn handshake_ask(io: S, host: &str, ask: Ask, private: [u8; 32], rnd: [u8; 32], sid: [u8; 32]) -> Result<Tls<S>, Error> {
        let Ask { verify, alpn, now, revocation, versions, resume, identity, accept, pins } = ask;
        // every hello asks for a stapled answer, as browsers' do; it is read only when revocation is
        let staple = true;
        let now = now.unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0));
        let mut leaf: Option<cert::Cert> = None;
        let mut proven = false;
        let mut t = Tls::empty(io, host.to_string());
        let share = x25519::public(&private);
        // the secp256r1 key, from the same fresh random: SHA-256 of it with a counter, the first
        // that is a key (SP 800-56A 5.6.1.2.2)
        let p256 = Curve::p256();
        let p256_secret = (0u8..=255)
            .find_map(|i| {
                let mut h = Sha256::new();
                h.update(&private);
                h.update(b"phai-tls secp256r1");
                h.update(&[i]);
                p256.secret(&h.finish())
            })
            .ok_or(Error::Protocol("no secp256r1 key".into()))?;
        let p256_public = p256.public(&p256_secret);
        let mut ch = hello_full(host, &rnd, &sid, &[(X25519_GROUP, &share[..]), (SECP256R1_GROUP, &p256_public[..])], alpn, None, None, versions, false);
        // a P-384 key (48 bytes) from the same fresh random, as the P-256 one: made when a server
        // asks for it (HelloRetryRequest), or at once when resuming with a server that chose it
        let p384 = Curve::p384();
        let p384_key = || {
            (0u8..=255)
                .find_map(|i| {
                    let mut h = phai_crypto::sha512::Sha512::new();
                    h.update(&private);
                    h.update(b"phai-tls secp384r1");
                    h.update(&[i]);
                    p384.secret(&h.finish()[..48])
                })
                .ok_or(Error::Protocol("no secp384r1 key".into()))
        };
        let mut p384_secret = None;
        let mut p384_first = Vec::new();
        if resume.is_some_and(|tk| tk.group == SECP384R1_GROUP) {
            let k = p384_key()?;
            p384_first = p384.public(&k);
            p384_secret = Some(k);
        }
        // a ticket offered: its early secret (7.1, from the PSK), and the binder over this hello
        let psk_early = resume.map(|tk| {
            let h = suite_hash(tk.suite);
            let age = (tk.issued.elapsed().as_millis() as u32).wrapping_add(tk.age_add);
            // the key share the server chose last time, so it needs no retry
            let shares: Vec<(u16, &[u8])> = if p384_first.is_empty() { vec![(X25519_GROUP, &share[..]), (SECP256R1_GROUP, &p256_public[..])] } else { vec![(X25519_GROUP, &share[..]), (SECP384R1_GROUP, &p384_first[..])] };
            ch = hello_full(host, &rnd, &sid, &shares, alpn, None, Some((&tk.ticket, age, h.len())), versions, false);
            let early = hkdf_extract_with(h, &[], &tk.psk);
            binder_patch(&mut ch, h, &early);
            (h, early)
        });
        t.write_record(22, &ch, 0x0301)?;
        // ServerHello, or a HelloRetryRequest (4.1.4) asking for another key share or a cookie
        let mut sh = t.handshake_message()?;
        let mut info = server_hello(&sh, &sid, versions, staple, !alpn.is_empty())?;
        if info.version == 0x0303 {
            if resume.is_some() {
                return proto("a TLS 1.2 answer to a ticket: connect without it");
            }
            let ask = Ask { verify, alpn, now: Some(now), revocation, versions, resume: None, identity: None, accept, pins };
            return t.tls12(ch, sh, info, &rnd, host, ask);
        }
        // the messages before the second ServerHello, when there is a retry: the first ClientHello
        // as its hash (message_hash, 4.4.1), the HelloRetryRequest, the second ClientHello
        let mut before: Vec<Vec<u8>> = vec![ch.clone()];
        if info.retry && resume.is_some() {
            // the binder would have to be made again over the retry; the caller connects anew
            return proto("HelloRetryRequest while resuming: connect without the ticket");
        }
        if info.retry {
            let hh = suite_hash(info.suite);
            let mut synthetic = vec![254, 0, 0, hh.len() as u8];
            synthetic.extend_from_slice(&hh.digest(&ch));
            let p384_public;
            let shares: Vec<(u16, &[u8])> = match info.selected {
                None => vec![(X25519_GROUP, &share[..]), (SECP256R1_GROUP, &p256_public[..])],
                Some(SECP384R1_GROUP) => {
                    let k = p384_key()?;
                    p384_public = p384.public(&k);
                    p384_secret = Some(k);
                    vec![(SECP384R1_GROUP, &p384_public[..])]
                }
                // 4.1.4: a group not offered, or one whose share was already sent, is an error
                Some(g) => return proto(&format!("HelloRetryRequest asks for group {g:04x}, which this client cannot or already sent")),
            };
            let ch2 = hello_full(host, &rnd, &sid, &shares, alpn, info.cookie.as_deref(), None, versions, true);
            t.write_record(22, &ch2, 0x0303)?;
            before = vec![synthetic, sh.clone(), ch2];
            let first = info;
            sh = t.handshake_message()?;
            info = server_hello(&sh, &sid, versions, staple, !alpn.is_empty())?;
            if info.retry || info.version != 0x0304 {
                return proto("a second HelloRetryRequest, or TLS 1.2 after one");
            }
            if info.suite != first.suite || first.selected.is_some_and(|g| info.share.as_ref().map(|s| s.0) != Some(g)) {
                return proto("the ServerHello after a retry does not match the HelloRetryRequest");
            }
        }
        let suite = info.suite;
        let server_share = info.share.as_ref().and_then(|(group, key)| match *group {
            X25519_GROUP if key.len() == 32 => key[..].try_into().ok().map(|k: [u8; 32]| (*group, x25519::x25519(&private, &k).to_vec())),
            SECP256R1_GROUP => p256.shared(&p256_secret, key).map(|x| (*group, x)),
            SECP384R1_GROUP => p384_secret.as_ref().and_then(|s| p384.shared(s, key)).map(|x| (*group, x)),
            _ => None,
        });
        let Some((group, shared)) = server_share else { return proto("no usable key share from the server (X25519, secp256r1 or secp384r1)") };
        t.suite = suite;
        t.group = group;
        // the transcript, over the suite's hash, now that it is known
        let h = suite_hash(suite);
        let mut transcript = Digest::new(h);
        for m in &before {
            transcript.update(m);
        }
        transcript.update(&sh);
        // the key schedule (7.1)
        let zeros = vec![0u8; h.len()];
        // the server took the ticket (pre_shared_key in its ServerHello): the early secret is the
        // PSK's, and its certificate is not sent; the ticket's suite must share this hash
        let accepted = info.psk_selected == Some(0) && psk_early.as_ref().is_some_and(|(ph, _)| ph.len() == h.len());
        if info.psk_selected.is_some() && !accepted {
            return proto("the server chose a PSK not offered");
        }
        let early = match (&psk_early, accepted) {
            (Some((_, e)), true) => e.clone(),
            _ => hkdf_extract_with(h, &[], &zeros),
        };
        if accepted {
            t.resumed = true;
            if let Some(tk) = resume {
                t.certificates = tk.certificates.clone();
                t.root = tk.root.clone();
            }
        }
        let empty_hash = h.digest(&[]);
        let derived = derive_secret_with(h, &early, "derived", &empty_hash);
        let hs = hkdf_extract_with(h, &derived, &shared);
        let th = transcript.clone().finish();
        let c_hs = derive_secret_with(h, &hs, "c hs traffic", &th);
        let s_hs = derive_secret_with(h, &hs, "s hs traffic", &th);
        t.read_keys = Some(Keys::new(suite, &s_hs));
        // the server's encrypted flight
        // a CertificateRequest's context (4.3.2): mail servers ask for a client certificate that
        // may be left out, so the answer is an empty Certificate (4.4.2)
        let mut asked: Option<Vec<u8>> = None;
        loop {
            let m = t.handshake_message()?;
            match m[0] {
                8 => {
                    // EncryptedExtensions (4.3.1): the protocol chosen by ALPN, one of ours
                    t.alpn = encrypted_extensions(&m[4..], alpn)?;
                }
                13 => {
                    let n = *m.get(4).unwrap_or(&0) as usize;
                    asked = Some(m.get(5..5 + n).ok_or(Error::Protocol("a CertificateRequest too short".into()))?.to_vec());
                }
                11 | 25 => {
                    // a CompressedCertificate (RFC 8879 4) is the Certificate once uncompressed; the
                    // transcript keeps the message as it came
                    let plain;
                    let body = if m[0] == 25 {
                        if versions == Versions::Only12 {
                            return proto("a CompressedCertificate not asked for");
                        }
                        plain = uncompressed_certificate(&m[4..])?;
                        t.certificate_compressed = true;
                        &plain[..]
                    } else {
                        &m[4..]
                    };
                    let (certs, staple) = certificates_and_staple(body)?;
                    t.certificates = certs;
                    leaf = prove(&t.certificates, host, &verify, now, revocation, staple.as_deref(), &mut t.root, accept, pins)?;
                }
                15 => {
                    if let Some(l) = &leaf {
                        // 4.4.3: 64 spaces, the context string, a zero, the transcript hash so far
                        let mut content = vec![0x20u8; 64];
                        content.extend_from_slice(b"TLS 1.3, server CertificateVerify\0");
                        content.extend_from_slice(&transcript.clone().finish());
                        let b = &m[4..];
                        if b.len() < 4 {
                            return Err(Error::BadCertificateVerify);
                        }
                        let scheme = u16::from_be_bytes([b[0], b[1]]);
                        let len = u16::from_be_bytes([b[2], b[3]]) as usize;
                        let sig = b.get(4..4 + len).ok_or(Error::BadCertificateVerify)?;
                        let alg = signature_alg(&l.key, scheme, false).ok_or(Error::BadCertificateVerify)?;
                        if !cert::verify(&l.key, alg, &content, sig) {
                            return Err(Error::BadCertificateVerify);
                        }
                        proven = true;
                    }
                }
                20 => {
                    if verify.roots().is_some() && !proven && !accepted {
                        return Err(Error::BadCertificateVerify);
                    }
                    let fk = expand_label_with(h, &s_hs, "finished", &[], h.len());
                    let want = hmac(h, &fk, &transcript.clone().finish());
                    if !same(&want, m.get(4..).unwrap_or(&[])) {
                        return Err(Error::BadFinished);
                    }
                    transcript.update(&m);
                    break;
                }
                k => return proto(&format!("unexpected handshake message {k}")),
            }
            transcript.update(&m);
        }
        let th_sf = transcript.clone().finish();
        let derived2 = derive_secret_with(h, &hs, "derived", &empty_hash);
        let master = hkdf_extract_with(h, &derived2, &zeros);
        let c_ap = derive_secret_with(h, &master, "c ap traffic", &th_sf);
        let s_ap = derive_secret_with(h, &master, "s ap traffic", &th_sf);
        // middlebox compatibility (D.4), then the client's Finished
        t.write_raw(20, &[1], 0x0303)?;
        t.write_keys = Some(Keys::new(suite, &c_hs));
        let mut th_cf = th_sf.clone();
        if let Some(ctx) = asked {
            // our certificate when we have one, else an empty certificate_list (4.4.2), the context
            // echoed; then our CertificateVerify (4.4.3); the client's Finished covers them (4.4.4),
            // the application keys do not (7.1)
            let mut list = Vec::new();
            for c in identity.map(|i| i.chain.as_slice()).unwrap_or(&[]) {
                list.extend_from_slice(&[(c.len() >> 16) as u8, (c.len() >> 8) as u8, c.len() as u8]);
                list.extend_from_slice(c);
                list.extend_from_slice(&[0, 0]);
            }
            let mut body = vec![ctx.len() as u8];
            body.extend_from_slice(&ctx);
            body.extend_from_slice(&[(list.len() >> 16) as u8, (list.len() >> 8) as u8, list.len() as u8]);
            body.extend_from_slice(&list);
            let mut c = vec![11, (body.len() >> 16) as u8, (body.len() >> 8) as u8, body.len() as u8];
            c.extend_from_slice(&body);
            t.write_record(22, &c, 0x0303)?;
            transcript.update(&c);
            if let Some(id) = identity.filter(|i| !i.chain.is_empty()) {
                let mut content = vec![0x20u8; 64];
                content.extend_from_slice(b"TLS 1.3, client CertificateVerify\0");
                content.extend_from_slice(&transcript.clone().finish());
                let (r, s) = phai_crypto::p256::sign(&id.key, &phai_crypto::Sha256::digest(&content)).ok_or(Error::Protocol("our key is not a P-256 key".into()))?;
                let sig = phai_crypto::p256::der_signature(&r, &s);
                let mut cv = vec![15, 0, 0, (4 + sig.len()) as u8, 0x04, 0x03];
                cv.extend_from_slice(&(sig.len() as u16).to_be_bytes());
                cv.extend_from_slice(&sig);
                t.write_record(22, &cv, 0x0303)?;
                transcript.update(&cv);
            }
            th_cf = transcript.clone().finish();
        }
        let fk = expand_label_with(h, &c_hs, "finished", &[], h.len());
        let mut fin = vec![20, 0, 0, h.len() as u8];
        fin.extend_from_slice(&hmac(h, &fk, &th_cf));
        t.write_record(22, &fin, 0x0303)?;
        // the secret later tickets' PSKs come from (7.1): over the transcript to our Finished
        transcript.update(&fin);
        t.res_master = derive_secret_with(h, &master, "res master", &transcript.clone().finish());
        t.read_keys = Some(Keys::new(suite, &s_ap));
        t.write_keys = Some(Keys::new(suite, &c_ap));
        t.read_secret = s_ap;
        t.write_secret = c_ap;
        t.hs_done = true;
        Ok(t)
    }

    /// TLS 1.2 after its ServerHello (RFC 5246 7.3): the server's certificate, its signed ECDHE
    /// share (RFC 8422), our share, the keys from the (extended, RFC 7627) master secret, and both
    /// Finished messages. Lifted from the asking side PHS brought (client/mod.rs).
    fn tls12(mut self, ch: Vec<u8>, sh: Vec<u8>, hello: ServerHello, client_random: &[u8; 32], host: &str, ask: Ask) -> Result<Tls<S>, Error> {
        // a server that speaks 1.3 and still answers 1.2 says so in its random (RFC 8446 4.1.3):
        // someone between us took 1.3 out of our hello (a hello of 1.2 alone is answered so by
        // every 1.3 server, and is not fooled)
        if ask.versions != Versions::Only12 && (hello.random[24..] == *b"DOWNGRD\x01" || hello.random[24..] == *b"DOWNGRD\x00") {
            return proto("a downgrade to TLS 1.2 was forced (RFC 8446 4.1.3)");
        }
        let h = if matches!(hello.suite, 0xc02c | 0xc030) { Hash::Sha384 } else { Hash::Sha256 };
        self.version = 0x0303;
        self.suite = suite13_of(hello.suite);
        if let Some(a) = &hello.alpn12 {
            self.alpn = Some(alpn_answer(a, ask.alpn)?);
        }
        let now = ask.now.unwrap_or(0);
        let mut transcript = [ch, sh].concat();
        let mut leaf: Option<cert::Cert> = None;
        let mut certs: Vec<Vec<u8>> = Vec::new();
        let mut staple: Option<Vec<u8>> = None;
        let mut share: Option<(u16, Vec<u8>)> = None;
        let mut asked = false;
        loop {
            let m = self.handshake_message()?;
            let mut r = Cur(&m[4..]);
            match m[0] {
                11 if certs.is_empty() && share.is_none() => {
                    let mut list = Cur(r.v24()?);
                    r.end()?;
                    while !list.0.is_empty() {
                        certs.push(list.v24()?.to_vec());
                    }
                    if certs.is_empty() {
                        return proto("an empty Certificate");
                    }
                }
                // CertificateStatus (RFC 6066 8), after the Certificate
                22 if !certs.is_empty() && share.is_none() => staple = ocsp_of(&m[4..]),
                12 if share.is_none() => {
                    if r.u8()? != 3 {
                        return proto("an unnamed curve (RFC 8422 5.4)");
                    }
                    let group = r.u16()?;
                    let point = r.v8()?.to_vec();
                    let params = &m[4..4 + 4 + point.len()];
                    let scheme = r.u16()?;
                    let sig = r.v16()?;
                    r.end()?;
                    if ask.verify.roots().is_some() {
                        // the chain first: the key that signs must be proven (7.4.3)
                        if leaf.is_none() {
                            if certs.is_empty() {
                                return proto("ServerKeyExchange before the server's certificate (RFC 5246 7.4.3)");
                            }
                            leaf = prove(&certs, host, &ask.verify, now, None, None, &mut self.root, ask.accept, ask.pins)?;
                        }
                        let key = &leaf.as_ref().expect("proven").key;
                        let mut content = client_random.to_vec();
                        content.extend_from_slice(&hello.random);
                        content.extend_from_slice(params);
                        if !signature_alg(key, scheme, true).is_some_and(|a| cert::verify(key, a, &content, sig)) {
                            return Err(Error::BadCertificateVerify);
                        }
                    }
                    share = Some((group, point));
                }
                13 if share.is_some() => asked = true,
                14 if share.is_some() => {
                    r.end()?;
                    transcript.extend_from_slice(&m);
                    break;
                }
                t => return proto(&format!("unexpected handshake message {t} (TLS 1.2)")),
            }
            transcript.extend_from_slice(&m);
        }
        if ask.verify.roots().is_some() && leaf.is_none() {
            return proto("the server showed no certificate");
        }
        if ask.verify.roots().is_some() && ask.revocation.is_some_and(|m| m != client::revoke::Revocation::Off) {
            // revocation, now that a stapled answer may have come
            prove(&certs, host, &ask.verify, now, ask.revocation, staple.as_deref(), &mut self.root, ask.accept, ask.pins)?;
        }
        self.certificates = certs;
        let (group, peer) = share.ok_or(Error::Protocol("no ECDHE key exchange (RSA key transport is refused)".into()))?;
        let mine = Share::new(group).ok_or(Error::Protocol(format!("a key exchange group not offered ({group:04x})")))?;
        let mut pre = mine.shared(&peer).ok_or(Error::Protocol("the server's key share is not on its curve".into()))?;
        self.group = group;
        if asked {
            // no client certificate (RFC 5246 7.4.6: an empty list)
            let c = [11u8, 0, 0, 3, 0, 0, 0];
            self.write_record(22, &c, 0x0303)?;
            transcript.extend_from_slice(&c);
        }
        let n = mine.public.len() + 1;
        let mut cke = vec![16, 0, (n >> 8) as u8, n as u8, mine.public.len() as u8];
        cke.extend_from_slice(&mine.public);
        self.write_record(22, &cke, 0x0303)?;
        transcript.extend_from_slice(&cke);
        let master = if hello.ems {
            client::prf(h, &pre, "extended master secret", &h.digest(&transcript), 48)
        } else {
            // RFC 7627 5.3: without it, no resumption and no renegotiation, which phai-tls never does
            client::prf(h, &pre, "master secret", &[&client_random[..], &hello.random[..]].concat(), 48)
        };
        phai_crypto::zeroize(&mut pre);
        let (kl, il) = (if self.suite == AES_128_GCM_SHA256 { 16 } else { 32 }, if self.suite == CHACHA20_POLY1305_SHA256 { 12 } else { 4 });
        let mut kb = client::prf(h, &master, "key expansion", &[&hello.random[..], &client_random[..]].concat(), 2 * kl + 2 * il);
        let ours = Keys::v12(self.suite, kb[..kl].to_vec(), &kb[2 * kl..2 * kl + il]);
        let theirs = Keys::v12(self.suite, kb[kl..2 * kl].to_vec(), &kb[2 * kl + il..]);
        phai_crypto::zeroize(&mut kb);
        self.write_raw(20, &[1], 0x0303)?;
        self.write_keys = Some(ours);
        let mut fin = vec![20, 0, 0, 12];
        fin.extend_from_slice(&client::prf(h, &master, "client finished", &h.digest(&transcript), 12));
        self.write_record(22, &fin, 0x0303)?;
        transcript.extend_from_slice(&fin);
        self.read_next = Some(theirs);
        let mut m = self.handshake_message()?;
        if m[0] == 4 && hello.ticket12 && self.read_next.is_some() {
            // NewSessionTicket (RFC 5077 3.3), before the server's change_cipher_spec: in the
            // transcript of the server's Finished, the ticket itself not kept (phai-tls resumes 1.3 only)
            transcript.extend_from_slice(&m);
            m = self.handshake_message()?;
        }
        if self.read_next.is_some() || m[0] != 20 {
            return proto("no Finished after the server's change_cipher_spec");
        }
        if !same(m.get(4..).unwrap_or(&[]), &client::prf(h, &master, "server finished", &h.digest(&transcript), 12)) {
            return Err(Error::BadFinished);
        }
        self.hs_done = true;
        Ok(self)
    }

    fn write_raw(&mut self, kind: u8, body: &[u8], version: u16) -> io::Result<()> {
        let mut r = vec![kind];
        r.extend_from_slice(&version.to_be_bytes());
        r.extend_from_slice(&(body.len() as u16).to_be_bytes());
        r.extend_from_slice(body);
        self.io.write_all(&r)
    }

    /// One record: in clear before keys, else as TLSCiphertext with the real type inside (5.2).
    fn write_record(&mut self, kind: u8, body: &[u8], version: u16) -> io::Result<()> {
        match self.write_keys.as_mut() {
            None => {
                let mut r = vec![kind];
                r.extend_from_slice(&version.to_be_bytes());
                r.extend_from_slice(&(body.len() as u16).to_be_bytes());
                r.extend_from_slice(body);
                self.io.write_all(&r)
            }
            Some(k) if k.v12 => {
                let sealed = k.seal12(kind, body);
                let mut r = vec![kind, 3, 3, (sealed.len() >> 8) as u8, sealed.len() as u8];
                r.extend_from_slice(&sealed);
                self.io.write_all(&r)
            }
            Some(k) => {
                let mut inner = body.to_vec();
                inner.push(kind);
                let len = inner.len() + 16;
                let aad = [23, 3, 3, (len >> 8) as u8, len as u8];
                let sealed = k.seal(&aad, &inner);
                let mut r = aad.to_vec();
                r.extend_from_slice(&sealed);
                self.io.write_all(&r)
            }
        }
    }

    /// Reads one record; handshake bytes go to hs_buf, application data to app_buf.
    fn read_record(&mut self) -> Result<(), Error> {
        let mut h = [0u8; 5];
        self.io.read_exact(&mut h)?;
        let len = u16::from_be_bytes([h[3], h[4]]) as usize;
        if len > 16384 + 256 {
            return proto("a record too long");
        }
        let mut body = vec![0u8; len];
        self.io.read_exact(&mut body)?;
        let (kind, data) = match (h[0], self.read_keys.as_mut()) {
            // ChangeCipherSpec (5, D.4): the one byte 1, unprotected, only during the handshake;
            // in TLS 1.2 the server's keys begin with it (RFC 5246 7.1)
            (20, _) if body == [1] && !self.hs_done => {
                if let Some(k) = self.read_next.take() {
                    if !self.hs_buf.is_empty() {
                        return proto("handshake data across a key change");
                    }
                    self.read_keys = Some(k);
                }
                return Ok(());
            }
            (20, _) if body == [1] => return proto("a change_cipher_spec after the handshake"),
            (20, _) => return proto("a change_cipher_spec that is not the byte 1"),
            (21..=23, Some(k)) if k.v12 => {
                let data = k.open12(h[0], &body).ok_or(Error::BadRecord)?;
                if data.len() > 16384 {
                    return proto("a record too long");
                }
                (h[0], data)
            }
            (23, Some(k)) => {
                let inner = k.open(&h, &body).ok_or(Error::BadRecord)?;
                inner_plaintext(inner).ok_or(Error::BadRecord)?
            }
            // 5: once keys are in use every record is protected; a plain handshake message or
            // alert then is someone else's (a forged close_notify would cut the data short unseen)
            (_, Some(_)) => return proto("an unprotected record after the keys changed"),
            (k, None) => (k, body),
        };
        match kind {
            22 => {
                self.hs_buf.extend_from_slice(&data);
                // a message that claims up to 16 MiB would be gathered record by record: the
                // ceiling is checked as soon as its length is known (server and client alike)
                if self.hs_buf.len() >= 4 && u24(&self.hs_buf[1..4]) > MAX_HANDSHAKE {
                    return proto("a handshake message too long");
                }
            }
            23 => self.app_buf.extend_from_slice(&data),
            21 => {
                if data.len() >= 2 && data[1] == 0 {
                    self.closed = true;
                    return Ok(());
                }
                return Err(Error::Alert(data.first().copied().unwrap_or(0), data.get(1).copied().unwrap_or(0)));
            }
            _ => return proto("an unknown record type"),
        }
        Ok(())
    }

    /// The next whole handshake message (type, 3-byte length, body).
    fn handshake_message(&mut self) -> Result<Vec<u8>, Error> {
        loop {
            if self.hs_buf.len() >= 4 {
                let len = u24(&self.hs_buf[1..4]);
                if self.hs_buf.len() >= 4 + len {
                    return Ok(self.hs_buf.drain(..4 + len).collect());
                }
            }
            self.read_record()?;
            if self.closed {
                return proto("closed during the handshake");
            }
        }
    }

    /// Renews our sending keys (KeyUpdate, 4.6.3), asking the server to renew its own too when
    /// `both`: what a connection open for a long time should do now and then.
    pub fn update_keys(&mut self, both: bool) -> io::Result<()> {
        self.write_record(22, &[24, 0, 0, 1, both as u8], 0x0303)?;
        let h = suite_hash(self.suite);
        self.write_secret = expand_label_with(h, &self.write_secret, "traffic upd", &[], h.len());
        self.write_keys = Some(Keys::new(self.suite, &self.write_secret));
        self.updates.1 += 1;
        Ok(())
    }

    /// The server renewed its keys (KeyUpdate): the next secret (7.2) for reading; and when it
    /// asks, ours renewed too.
    fn key_update(&mut self, m: &[u8]) -> Result<(), Error> {
        if m.len() != 5 || m[4] > 1 {
            return proto("a KeyUpdate that is not one byte of 0 or 1");
        }
        let h = suite_hash(self.suite);
        self.read_secret = expand_label_with(h, &self.read_secret, "traffic upd", &[], h.len());
        self.read_keys = Some(Keys::new(self.suite, &self.read_secret));
        self.updates.0 += 1;
        if m[4] == 1 {
            self.update_keys(false)?;
        }
        Ok(())
    }

    /// The stream underneath (to set a socket's timeouts while TLS is on it).
    /// Ends the connection with a fatal alert (RFC 8446 6.2), e.g. 44 certificate_revoked when a
    /// client's certificate is judged after the handshake (บร4), so the other side can say why.
    pub fn refuse(mut self, code: u8) {
        let _ = self.write_record(21, &[2, code], 0x0303);
        let _ = self.io.flush();
    }

    pub fn get_ref(&self) -> &S {
        &self.io
    }

    /// Says goodbye (close_notify) and keeps the connection: reading gives what is still sent.
    pub fn send_close(&mut self) -> io::Result<()> {
        self.write_record(21, &[1, 0], 0x0303)?;
        self.io.flush()
    }

    /// Says goodbye (close_notify) and gives the stream back.
    pub fn close(mut self) -> io::Result<S> {
        let _ = self.write_record(21, &[1, 0], 0x0303);
        Ok(self.io)
    }
}

/// What a ServerHello (or HelloRetryRequest) says.
struct ServerHello {
    retry: bool,
    /// The suite chosen: a TLS 1.3 one, or (`version` 0x0303) a TLS 1.2 one.
    suite: u16,
    /// 0x0304, or 0x0303 for a server that answered TLS 1.2.
    version: u16,
    random: [u8; 32],
    /// The server's key share: group, public key (ServerHello).
    share: Option<(u16, Vec<u8>)>,
    /// The group a HelloRetryRequest asks for, and its cookie extension's body.
    selected: Option<u16>,
    cookie: Option<Vec<u8>>,
    /// The ticket the server took (pre_shared_key's selected_identity).
    psk_selected: Option<u16>,
    /// TLS 1.2: the extended master secret agreed (RFC 7627), and ALPN's answer (RFC 7301 3.1).
    ems: bool,
    alpn12: Option<Vec<u8>>,
    /// TLS 1.2: the server will send a NewSessionTicket (session_ticket in its ServerHello, RFC 5077 3.2).
    ticket12: bool,
}

/// A key share of ours for TLS 1.2's ECDHE (RFC 8422): the group, our secret, what we send.
struct Share {
    group: u16,
    secret: Vec<u8>,
    public: Vec<u8>,
}

impl Share {
    fn new(group: u16) -> Option<Share> {
        match group {
            X25519_GROUP => {
                let s: [u8; 32] = random().ok()?;
                Some(Share { group, public: x25519::public(&s).to_vec(), secret: s.to_vec() })
            }
            SECP256R1_GROUP | SECP384R1_GROUP => {
                let (c, n) = if group == SECP256R1_GROUP { (Curve::p256(), 32) } else { (Curve::p384(), 48) };
                for _ in 0..64 {
                    let mut r = vec![0u8; n];
                    client::fill_random(&mut r);
                    if let Some(s) = c.secret(&r) {
                        phai_crypto::zeroize(&mut r);
                        return Some(Share { group, public: c.public(&s), secret: s });
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn shared(&self, peer: &[u8]) -> Option<Vec<u8>> {
        match self.group {
            X25519_GROUP => x25519::shared(&self.secret.as_slice().try_into().ok()?, &peer.try_into().ok()?).map(|x| x.to_vec()),
            SECP256R1_GROUP => Curve::p256().shared(&self.secret, peer),
            SECP384R1_GROUP => Curve::p384().shared(&self.secret, peer),
            _ => None,
        }
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        phai_crypto::zeroize(&mut self.secret);
    }
}

/// A cursor over a message's bytes: each read refused past the end (decode_error).
struct Cur<'a>(&'a [u8]);

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if self.0.len() < n {
            return proto("a message cut short");
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, Error> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn v8(&mut self) -> Result<&'a [u8], Error> {
        let n = self.u8()? as usize;
        self.take(n)
    }
    fn v16(&mut self) -> Result<&'a [u8], Error> {
        let n = self.u16()? as usize;
        self.take(n)
    }
    fn v24(&mut self) -> Result<&'a [u8], Error> {
        let b = self.take(3)?;
        self.take(u24(b))
    }
    fn end(&self) -> Result<(), Error> {
        if self.0.is_empty() { Ok(()) } else { proto("bytes after the end of a message") }
    }
}

/// Reads a ServerHello (RFC 8446 4.1.3; RFC 5246 7.4.1.3): the version, suite and extensions the
/// client offered, each extension once (4.2), only those a ServerHello carries; in TLS 1.3 our
/// session id echoed; TLS 1.1 and older refused (RFC 8996). `staple` and `alpn`: whether
/// status_request and ALPN were offered (TLS 1.2 answers them here).
fn server_hello(m: &[u8], sid: &[u8], versions: Versions, staple: bool, alpn: bool) -> Result<ServerHello, Error> {
    if m.first() != Some(&2) {
        return proto("expected ServerHello");
    }
    let mut r = Cur(m.get(4..).unwrap_or(&[]));
    let legacy = r.u16()?;
    let random: [u8; 32] = r.take(32)?.try_into().expect("32 bytes");
    let retry = random == HRR_RANDOM;
    let echoed = r.v8()? == sid;
    let suite = r.u16()?;
    if r.u8()? != 0 {
        return proto("the server chose compression");
    }
    let mut e = Cur(if r.0.is_empty() { &[] } else { r.v16()? });
    r.end()?;
    let mut sh = ServerHello { retry, suite, version: 0, random, share: None, selected: None, cookie: None, psk_selected: None, ems: false, alpn12: None, ticket12: false };
    let mut types: Vec<u16> = Vec::new();
    let mut version = None;
    while !e.0.is_empty() {
        let kind = e.u16()?;
        let body = e.v16()?;
        if types.contains(&kind) {
            return proto(&format!("extension {kind} twice in a ServerHello"));
        }
        types.push(kind);
        let mut d = Cur(body);
        match kind {
            43 => {
                version = Some(d.u16()?);
                d.end()?;
            }
            51 if retry => {
                sh.selected = Some(d.u16()?);
                d.end()?;
            }
            51 => {
                let g = d.u16()?;
                sh.share = Some((g, d.v16()?.to_vec()));
                d.end()?;
            }
            44 => sh.cookie = Some(body.to_vec()),
            41 => {
                sh.psk_selected = Some(d.u16()?);
                d.end()?;
            }
            23 => {
                d.end()?;
                sh.ems = true;
            }
            11 => {
                // ec_point_formats: uncompressed among them (RFC 8422 5.2)
                if !d.v8()?.contains(&0) {
                    return proto("ec_point_formats without uncompressed points");
                }
            }
            16 => sh.alpn12 = Some(body.to_vec()),
            35 => {
                d.end()?;
                sh.ticket12 = true;
            }
            0xff01 => {
                // RFC 5746 3.4: on a first handshake renegotiated_connection is empty
                if body != [0] {
                    return proto("renegotiation_info not empty on a first handshake");
                }
            }
            _ => {}
        }
    }
    match version {
        Some(0x0304) if versions != Versions::Only12 => {
            // 4.2: an extension a ServerHello (or HelloRetryRequest) may not carry, or one not offered
            let allowed: &[u16] = if retry { &[43, 51, 44] } else { &[43, 51, 41] };
            if let Some(t) = types.iter().find(|t| !allowed.contains(t)) {
                return proto(&format!("extension {t} in a TLS 1.3 ServerHello (unsupported_extension)"));
            }
            if !echoed {
                return proto("the session id is not echoed (illegal_parameter)");
            }
            if !SUITES.contains(&suite) {
                return proto("the server chose a cipher suite not offered");
            }
            sh.version = 0x0304;
            Ok(sh)
        }
        Some(_) => proto("the server chose a version not offered (supported_versions)"),
        None if legacy == 0x0303 && !retry && versions != Versions::Only13 => {
            for t in &types {
                let offered = TLS12_ANSWERS.contains(t) && (*t != 5 || staple) && (*t != 16 || alpn);
                if !offered {
                    return proto(&format!("extension {t} not asked for in a TLS 1.2 ServerHello (unsupported_extension)"));
                }
            }
            if !SUITES12.contains(&suite) {
                return proto("the server chose a cipher suite not offered");
            }
            sh.version = 0x0303;
            Ok(sh)
        }
        None if legacy == 0x0303 => proto("the server speaks only TLS 1.2 and 1.3 alone was asked for"),
        None => proto("the server speaks only TLS 1.1 or older (RFC 8996)"),
    }
}

/// The random a HelloRetryRequest carries instead (4.1.3).
const HRR_RANDOM: [u8; 32] = [0xCF, 0x21, 0xAD, 0x74, 0xE5, 0x9A, 0x61, 0x11, 0xBE, 0x1D, 0x8C, 0x02, 0x1E, 0x65, 0xB8, 0x91, 0xC2, 0xA2, 0x11, 0x16, 0x7A, 0xBB, 0x8C, 0x5E, 0x07, 0x9E, 0x09, 0xE2, 0xC8, 0xA8, 0x33, 0x9C];

/// The server's certificates proven for `host` at `now` (with `verify`'s roots; nothing checked when
/// there are none) and, when asked, not revoked (`staple` first): the server's certificate, the
/// root kept in `root`. A server certificate a person accepted for this host (`accept`: the exact
/// bytes, bound to the host) stands in for a proven path: its key must still sign the handshake.
/// So must a pinned one's (`pins`), and for a pinned host nothing else is asked or taken.
#[allow(clippy::too_many_arguments)]
fn prove(certs: &[Vec<u8>], host: &str, verify: &Verify, now: i64, revocation: Option<client::revoke::Revocation>, staple: Option<&[u8]>, root: &mut Option<Vec<u8>>, accept: &[(String, Vec<u8>)], pins: &[(String, Vec<u8>)]) -> Result<Option<cert::Cert>, Error> {
    let Some(roots) = verify.roots() else { return Ok(None) };
    let refused = |p| Error::Certificate(p, certs.to_vec());
    if client::is_pinned(pins, host) {
        // the pin is the whole check, not a hint a root or an acceptance may overrule
        *root = None;
        let leaf = certs.first().filter(|c| client::pin_matches(pins, host, c)).and_then(|c| cert::Cert::parse(c));
        return leaf.map(Some).ok_or_else(|| refused(cert::Problem::Untrusted));
    }
    let accepted = || certs.first().filter(|c| accept.iter().any(|(h, d)| h.eq_ignore_ascii_case(host) && d == *c)).and_then(|c| cert::Cert::parse(c));
    if roots.is_empty() {
        if let Some(c) = accepted() {
            *root = None;
            return Ok(Some(c));
        }
        return Err(refused(cert::Problem::Untrusted));
    }
    let path = match cert::check_path(certs, host, roots, now) {
        Ok(p) => p,
        Err(p) => match accepted() {
            Some(c) => {
                *root = None;
                return Ok(Some(c));
            }
            None => return Err(refused(p)),
        },
    };
    if let (Some(mode), [leaf, issuer, ..]) = (revocation, path.as_slice()) {
        // revoked is never accepted over, whatever a person accepted before
        client::revoke::check(leaf, issuer, staple, now, mode).map_err(refused)?;
    }
    *root = path.last().map(|r| r.der.clone());
    Ok(path.into_iter().next())
}

/// The protocol an ALPN extension's body names (RFC 7301 3.1): exactly one name, one offered (3.2).
fn alpn_answer(body: &[u8], offered: &[&str]) -> Result<String, Error> {
    let mut b = Cur(body);
    let mut list = Cur(b.v16()?);
    b.end()?;
    let name = list.v8()?;
    list.end()?;
    match std::str::from_utf8(name) {
        Ok(n) if !n.is_empty() && offered.contains(&n) => Ok(n.to_string()),
        _ => proto("the server chose a protocol not offered (ALPN)"),
    }
}

/// An EncryptedExtensions body (4.3.1): each extension once; ALPN's answer, when there is one.
fn encrypted_extensions(b: &[u8], offered: &[&str]) -> Result<Option<String>, Error> {
    let mut r = Cur(b);
    let mut e = Cur(r.v16()?);
    r.end()?;
    let mut seen = Vec::new();
    let mut chosen = None;
    while !e.0.is_empty() {
        let kind = e.u16()?;
        let body = e.v16()?;
        if seen.contains(&kind) {
            return proto(&format!("extension {kind} twice in EncryptedExtensions"));
        }
        seen.push(kind);
        // 4.2: what only a ServerHello, a Certificate or a client carries may not come here
        if [41, 42, 43, 44, 45, 47, 49, 50, 51].contains(&kind) {
            return proto(&format!("extension {kind} in EncryptedExtensions (illegal_parameter)"));
        }
        if kind == 16 {
            chosen = Some(alpn_answer(body, offered)?);
        }
    }
    Ok(chosen)
}

/// A CompressedCertificate's body (RFC 8879 4): Brotli, the one algorithm offered, its stated
/// length at most MAX_HANDSHAKE and exactly what the stream gives (bad_certificate otherwise).
fn uncompressed_certificate(b: &[u8]) -> Result<Vec<u8>, Error> {
    let mut r = Cur(b);
    if r.u16()? != 2 {
        return proto("a certificate compressed by an algorithm not offered (bad_certificate)");
    }
    let len = u24(r.take(3)?);
    let data = r.v24()?;
    r.end()?;
    if len == 0 || len > MAX_HANDSHAKE {
        return proto("a compressed certificate's length out of bounds (bad_certificate)");
    }
    let out = phai_gzip::unbrotli(data, len).map_err(|e| Error::Protocol(format!("a compressed certificate that does not decompress: {e} (bad_certificate)")))?;
    if out.len() != len {
        return proto("a compressed certificate not of its stated length (bad_certificate)");
    }
    Ok(out)
}

/// A Certificate message's list (4.4.2) with the first entry's stapled OCSP answer
/// (status_request in its extensions, RFC 8446 4.4.2.1).
fn certificates_and_staple(b: &[u8]) -> Result<(Vec<Vec<u8>>, Option<Vec<u8>>), Error> {
    let mut r = Cur(b);
    r.v8()?; // the request context
    let mut list = Cur(r.v24()?);
    r.end()?;
    let (mut certs, mut staple) = (Vec::new(), None);
    while !list.0.is_empty() {
        certs.push(list.v24()?.to_vec());
        let mut exts = Cur(list.v16()?);
        while !exts.0.is_empty() {
            let kind = exts.u16()?;
            let body = exts.v16()?;
            if kind == 5 && certs.len() == 1 {
                staple = ocsp_of(body);
            }
        }
    }
    Ok((certs, staple))
}

/// A CertificateStatus (RFC 6066 8): its OCSPResponse.
fn ocsp_of(body: &[u8]) -> Option<Vec<u8>> {
    let mut r = Cur(body);
    (r.u8().ok()? == 1).then(|| r.v24().ok().map(<[u8]>::to_vec)).flatten()
}

/// The certificate_list of a Certificate message (4.4.2): each entry's DER.
pub(crate) fn parse_certificates(b: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    if b.is_empty() {
        return out;
    }
    let ctx = b[0] as usize;
    let mut p = 1 + ctx;
    if p + 3 > b.len() {
        return out;
    }
    let end = (p + 3 + u24(&b[p..])).min(b.len());
    p += 3;
    while p + 3 <= end {
        let l = u24(&b[p..]);
        p += 3;
        if p + l > end {
            break;
        }
        out.push(b[p..p + l].to_vec());
        p += l;
        if p + 2 > end {
            break;
        }
        p += 2 + u16::from_be_bytes([b[p], b[p + 1]]) as usize;
    }
    out
}

impl<S: Read + Write> Tls<S> {
    /// One record read and handled, never more: for a program that waits on the socket itself
    /// (a relay between TLS and plain bytes polls both sides, and must not wait inside `read` for
    /// a second record while the other side has bytes to send). `false` once the peer has closed
    /// (close_notify or the end of the stream). What came is [`Tls::buffered`] bytes, which `read`
    /// then gives without waiting.
    pub fn read_one(&mut self) -> io::Result<bool> {
        if self.closed {
            return Ok(false);
        }
        match self.read_record() {
            Ok(()) => self.after_record()?,
            Err(Error::Io(e)) if e.kind() == io::ErrorKind::UnexpectedEof => self.closed = true,
            Err(e) => return Err(io::Error::other(e.to_string())),
        }
        Ok(!self.closed)
    }

    /// Application data received and not yet read.
    pub fn buffered(&self) -> usize {
        self.app_buf.len()
    }

    /// After the handshake: NewSessionTicket and KeyUpdate are handshake messages.
    fn after_record(&mut self) -> io::Result<()> {
        while self.hs_buf.len() >= 4 && self.hs_buf.len() >= 4 + u24(&self.hs_buf[1..4]) {
            let len = u24(&self.hs_buf[1..4]);
            let m: Vec<u8> = self.hs_buf.drain(..4 + len).collect();
            if m[0] == 24 {
                self.key_update(&m).map_err(|e| io::Error::other(e.to_string()))?;
            }
            if m[0] == 4 && !self.res_master.is_empty() {
                if let Some((lifetime, age_add, nonce, ticket)) = parse_ticket(&m[4..]) {
                    let h = suite_hash(self.suite);
                    let psk = expand_label_with(h, &self.res_master, "resumption", &nonce, h.len());
                    self.tickets.push(Ticket { host: self.host.clone(), suite: self.suite, group: self.group, psk, ticket, age_add, lifetime, issued: std::time::Instant::now(), certificates: self.certificates.clone(), root: self.root.clone() });
                }
            }
        }
        Ok(())
    }
}

impl<S: Read + Write> Read for Tls<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.app_buf.is_empty() && !self.closed {
            match self.read_record() {
                Ok(()) => self.after_record()?,
                Err(Error::Io(e)) if e.kind() == io::ErrorKind::UnexpectedEof => {
                    self.closed = true;
                }
                // nothing more to read now, kept as its kind so a caller that feeds the records
                // itself can wait and call again. Safe only when the source gives whole records
                // (a record cut by a timeout would be lost): phai-browser's bridge does so.
                Err(Error::Io(e)) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => return Err(e),
                Err(e) => return Err(io::Error::other(e.to_string())),
            }
        }
        let n = buf.len().min(self.app_buf.len());
        buf[..n].copy_from_slice(&self.app_buf[..n]);
        self.app_buf.drain(..n);
        Ok(n)
    }
}

impl<S: Read + Write> Write for Tls<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = buf.len().min(16384);
        self.write_record(23, &buf[..n], 0x0303)?;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.io.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_crypto::hex;

    /// RFC 8448 3 ("Simple 1-RTT Handshake"): the key schedule from the shared secret it gives.
    #[test]
    fn key_schedule_rfc8448() {
        let unhex = |s: &str| -> Vec<u8> { (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect() };
        let early = hkdf_extract_with(Hash::Sha256, &[], &[0u8; 32]);
        assert_eq!(hex(&early), "33ad0a1c607ec03b09e6cd9893680ce210adf300aa1f2660e1b22e10f170f92a");
        let derived = derive_secret(&early, "derived", &Sha256::digest(&[]));
        assert_eq!(hex(&derived), "6f2615a108c702c5678f54fc9dbab69716c076189c48250cebeac3576c3611ba");
        let shared = unhex("8bd4054fb55b9d63fdfbacf9f04b9f0d35e6d63f537563efd46272900f89492d");
        let hs = hkdf_extract_with(Hash::Sha256, &derived, &shared);
        assert_eq!(hex(&hs), "1dc826e93606aa6fdc0aadc12f741b01046aa6b99f691ed221a9f0ca043fbeac");
        // the general derive agrees with the SHA-256 one
        assert_eq!(derive_secret_with(Hash::Sha256, &early, "derived", &Sha256::digest(&[])), derived.to_vec());
    }

    /// An extension's body in a ClientHello, by its type.
    fn ext_body(ch: &[u8], kind: u16) -> Option<Vec<u8>> {
        let mut r = Cur(&ch[4..]);
        r.take(34).ok()?;
        r.v8().ok()?;
        r.v16().ok()?;
        r.v8().ok()?;
        let mut e = Cur(r.v16().ok()?);
        while !e.0.is_empty() {
            let k = e.u16().ok()?;
            let b = e.v16().ok()?;
            if k == kind {
                return Some(b.to_vec());
            }
        }
        None
    }

    fn is_grease(v: u16) -> bool {
        v & 0x0f0f == 0x0a0a && v >> 12 == (v >> 4) & 0x0f
    }

    #[test]
    fn hello_is_well_formed() {
        let p256 = Curve::p256();
        let key = p256.public(&p256.secret(&[9; 32]).unwrap());
        let ch = client_hello("example.com", &[1; 32], &[2; 32], &[3; 32], &key, &["h2", "http/1.1"]);
        assert_eq!(ch[0], 1);
        assert_eq!(u24(&ch[1..4]), ch.len() - 4);
        // the suites: GREASE, then the three
        let suites = &ch[4 + 2 + 32 + 1 + 32..];
        assert_eq!(&suites[..2], &[0, 8]);
        assert!(is_grease(u16::from_be_bytes([suites[2], suites[3]])));
        assert_eq!(hex(&suites[4..10]), "130113021303", "the three suites");
        let groups = ext_body(&ch, 10).unwrap();
        assert!(is_grease(u16::from_be_bytes([groups[2], groups[3]])));
        assert_eq!(hex(&groups[4..]), "001d00170018", "x25519, secp256r1 and secp384r1");
        let ks = ext_body(&ch, 51).unwrap();
        assert!(is_grease(u16::from_be_bytes([ks[2], ks[3]])) && ks[4..7] == [0, 1, 0], "GREASE's one-byte share first");
        assert_eq!(hex(&ks[7..]), format!("001d0020{}00170041{}", hex(&[3; 32]), hex(&key)), "a key share for each");
        assert_eq!(&ks[..2], &((ks.len() - 2) as u16).to_be_bytes());
        let sv = ext_body(&ch, 43).unwrap();
        assert!(sv[0] == 4 && is_grease(u16::from_be_bytes([sv[1], sv[2]])) && sv[3..] == [3, 4], "TLS 1.3 offered");
        assert!(hex(&ext_body(&ch, 0).unwrap()).contains(&hex(b"example.com")), "the server's name");
        assert_eq!(ext_body(&ch, 45).unwrap(), [1, 1], "psk_dhe_ke listed, so servers give tickets");
        // RFC 7301 3.1: extension 16, a list of length-prefixed names
        assert_eq!(hex(&ext_body(&ch, 16).unwrap()), format!("000c02{}08{}", hex(b"h2"), hex(b"http/1.1")), "ALPN");
        assert!(ext_body(&client_hello("example.com", &[1; 32], &[2; 32], &[3; 32], &key, &[]), 16).is_none(), "no ALPN when none is asked");
    }

    /// The hello is a browser's (phai-browser, 2026-12-18: a site sent phai-tls to its bot check):
    /// this set of extensions, GREASE first and last, padding and pre_shared_key after them, the
    /// order drawn from the random (another random, another order; the same random after a
    /// retry, the same order), and nothing else.
    #[test]
    fn the_hello_has_a_browsers_extensions() {
        let p256 = Curve::p256();
        let key = p256.public(&p256.secret(&[9; 32]).unwrap());
        let shares: [(u16, &[u8]); 2] = [(X25519_GROUP, &[3; 32]), (SECP256R1_GROUP, &key)];
        let make = |rnd: [u8; 32], versions, psk: Option<(&[u8], u32, usize)>, retry| hello_full("example.com", &rnd, &[2; 32], &shares, &["h2", "http/1.1"], None, psk, versions, retry);
        let mut chrome_like: Vec<u16> = vec![0, 5, 10, 11, 13, 16, 18, 23, 27, 35, 43, 45, 51, 0xfe0d, 0xff01];
        chrome_like.sort();
        let mut orders = std::collections::HashSet::new();
        for i in 0..64u8 {
            let rnd = [i; 32];
            let ch = make(rnd, Versions::Both, None, false);
            let kinds = hello_extensions(&ch).unwrap();
            assert_eq!(kinds[0], 0x0a0a, "GREASE first");
            let mut rest: Vec<u16> = kinds[1..].iter().copied().filter(|&k| k != 21).collect();
            assert_eq!(rest.pop(), Some(0x0a0a), "GREASE last (before padding)");
            orders.insert(rest.clone());
            rest.sort();
            assert_eq!(rest, chrome_like, "the browser's set, no more");
            // a hello of 256-511 bytes is padded to 512 (RFC 7685, as BoringSSL)
            let size = ch.len();
            assert!(!(0x100..0x200).contains(&size), "{size} bytes, unpadded");
            if kinds.contains(&21) {
                assert_eq!(size, 0x200, "padded to 512");
            }
            // after a retry: the same order, a new ECH payload of the same size and no key
            let ch2 = make(rnd, Versions::Both, None, true);
            assert_eq!(hello_extensions(&ch2).unwrap().iter().filter(|&&k| k != 21).collect::<Vec<_>>(), kinds.iter().filter(|&&k| k != 21).collect::<Vec<_>>());
            let (e1, e2) = (ext_body(&ch, 0xfe0d).unwrap(), ext_body(&ch2, 0xfe0d).unwrap());
            assert_eq!(e1[..6], e2[..6], "the same suite and config id");
            assert_eq!(&e1[6..8], &[0, 32]);
            assert_eq!(&e2[6..8], &[0, 0], "no key after a retry");
            assert_eq!(e1.len() - 32, e2.len());
            assert!([144, 176, 208, 240].contains(&(e2.len() - 10)), "payload {}", e2.len() - 10);
            // with a ticket, pre_shared_key is last of all
            let ch3 = make(rnd, Versions::Only13, Some((b"TICKET", 1, 32)), false);
            assert_eq!(hello_extensions(&ch3).unwrap().last(), Some(&41));
        }
        assert!(orders.len() > 50, "the order is drawn: {} orders of 64", orders.len());
        // the two GREASE extensions differ, and so the hello reads as one
        for i in 0..=255u8 {
            let ch = make([i; 32], Versions::Both, None, false);
            let mut r = Cur(&ch[4 + 2 + 32 + 1 + 32..]);
            let suites = r.v16().unwrap();
            assert!(is_grease(u16::from_be_bytes([suites[0], suites[1]])));
            r.v8().unwrap();
            let mut e = Cur(r.v16().unwrap());
            let mut greases = Vec::new();
            while !e.0.is_empty() {
                let k = e.u16().unwrap();
                e.v16().unwrap();
                if is_grease(k) {
                    greases.push(k);
                }
            }
            assert_eq!(greases.len(), 2);
            assert_ne!(greases[0], greases[1]);
        }
        // TLS 1.2 alone: no supported_versions, no ECH, no compressed certificates
        let only12 = hello_extensions(&make([7; 32], Versions::Only12, None, false)).unwrap();
        assert!(!only12.contains(&43) && !only12.contains(&0xfe0d) && !only12.contains(&27));
    }

    /// A CompressedCertificate (RFC 8879) is read when it is Brotli of its stated length, and only then.
    #[test]
    fn compressed_certificates() {
        // the Brotli stream of 'phai' as one uncompressed meta-block (RFC 7932 9.2), then the empty last
        let brotli = |data: &[u8]| -> Vec<u8> {
            // WBITS 16 (one bit 0), ISLAST 0, MNIBBLES 4, MLEN-1, ISUNCOMPRESSED 1, aligned, the data, ISLAST 1 ISEMPTY 1
            let n = data.len() - 1;
            let mut bits: Vec<u8> = vec![0, 0, 0, 0];
            for b in 0..16 {
                bits.push(((n >> b) & 1) as u8);
            }
            bits.push(1);
            let mut out = Vec::new();
            let mut cur = 0u8;
            for (i, bit) in bits.iter().enumerate() {
                cur |= bit << (i % 8);
                if i % 8 == 7 {
                    out.push(cur);
                    cur = 0;
                }
            }
            if bits.len() % 8 != 0 {
                out.push(cur);
            }
            out.extend_from_slice(data);
            out.push(0b11);
            out
        };
        let plain = b"phai certificate list";
        let stream = brotli(plain);
        assert_eq!(phai_gzip::unbrotli(&stream, 100).unwrap(), plain, "the test's stream is Brotli");
        let msg = |alg: u16, len: usize, data: &[u8]| {
            let mut m = alg.to_be_bytes().to_vec();
            m.extend_from_slice(&(len as u32).to_be_bytes()[1..]);
            m.extend_from_slice(&(data.len() as u32).to_be_bytes()[1..]);
            m.extend_from_slice(data);
            m
        };
        assert_eq!(uncompressed_certificate(&msg(2, plain.len(), &stream)).unwrap(), plain);
        assert!(uncompressed_certificate(&msg(1, plain.len(), &stream)).is_err(), "zlib was not offered");
        assert!(uncompressed_certificate(&msg(2, plain.len() + 1, &stream)).is_err(), "longer than stated");
        assert!(uncompressed_certificate(&msg(2, plain.len() - 1, &stream)).is_err(), "shorter than stated");
        assert!(uncompressed_certificate(&msg(2, MAX_HANDSHAKE + 1, &stream)).is_err(), "too long a statement");
        assert!(uncompressed_certificate(&msg(2, 0, &[])).is_err());
        assert!(uncompressed_certificate(&[&msg(2, plain.len(), &stream)[..], &[0]].concat()).is_err(), "bytes after it");
    }

    /// A HelloRetryRequest (RFC 8446 4.1.4, the layout of its 4.1.3) is read as one, with the group
    /// it asks for and its cookie; the second ClientHello carries the cookie back.
    #[test]
    fn a_hello_retry_request() {
        let mut body = vec![3, 3];
        body.extend_from_slice(&HRR_RANDOM);
        body.push(0);
        body.extend_from_slice(&[0x13, 0x02, 0]);
        let exts = [&[0u8, 43, 0, 2, 3, 4][..], &[0, 51, 0, 2, 0, 0x18], &[0, 44, 0, 5, 0, 3, 7, 8, 9]].concat();
        body.extend_from_slice(&(exts.len() as u16).to_be_bytes());
        body.extend_from_slice(&exts);
        let mut m = vec![2, 0, 0, body.len() as u8];
        m.extend_from_slice(&body);
        let h = server_hello(&m, &[], Versions::Only13, false, false).unwrap();
        assert!(h.retry);
        assert_eq!((h.suite, h.selected, h.cookie.clone()), (0x1302, Some(0x0018), Some(vec![0, 3, 7, 8, 9])));
        let p384 = Curve::p384();
        let key = p384.public(&p384.secret(&[5; 48]).unwrap());
        let ch2 = hello("example.com", &[1; 32], &[2; 32], &[(0x0018, &key)], &[], h.cookie.as_deref());
        // the session id not echoed in a ServerHello is refused (4.1.3)
        assert!(server_hello(&m, &[1; 32], Versions::Only13, false, false).is_err());
        // a second extension of the same type, and one a HelloRetryRequest may not carry (4.2)
        let twice = [&m[..], &[0, 44, 0, 2, 0, 0]].concat();
        let mut twice = twice;
        let n = twice.len() - 4;
        twice[1..4].copy_from_slice(&[0, 0, n as u8]);
        let el = 4 + 2 + 32 + 1 + 2 + 1;
        let e = u16::from_be_bytes([twice[el], twice[el + 1]]) + 6;
        twice[el..el + 2].copy_from_slice(&e.to_be_bytes());
        assert!(server_hello(&twice, &[], Versions::Only13, false, false).is_err(), "cookie twice");
        assert_eq!(ext_body(&ch2, 44).unwrap(), [0, 3, 7, 8, 9], "the cookie given back");
        assert_eq!(hex(&ext_body(&ch2, 51).unwrap()[7..]), format!("00180061{}", hex(&key)), "one share, for secp384r1 (after GREASE's)");
        // a ServerHello that is not TLS 1.3 is refused
        let mut old = m.clone();
        let n = old.len();
        assert_eq!(old[n - 16], 4, "the version's last byte");
        old[n - 16] = 3;
        assert!(server_hello(&old, &[], Versions::Only13, false, false).is_err());
    }

    /// A ticket offered (RFC 8446 4.2.11): pre_shared_key is the last extension, and the binder is
    /// HMAC over the hello up to its binders, as RFC 8448 3's resumed handshake lays it out.
    #[test]
    fn a_ticket_offered() {
        let p256 = Curve::p256();
        let key = p256.public(&p256.secret(&[9; 32]).unwrap());
        let mut ch = hello_psk("example.com", &[1; 32], &[2; 32], &[(0x001d, &[3; 32]), (0x0017, &key)], &[], None, Some((b"TICKET", 0x0102_0304, 32)));
        // ... 0029 len, identities (2+6+4), binders 0021 20 [32 bytes]
        let n = ch.len();
        assert_eq!(&ch[n - 32 - 3 - 12 - 2 - 4..n - 32 - 3 - 12 - 2], &[0, 41, 0, (2 + 12 + 2 + 33) as u8], "pre_shared_key last");
        assert_eq!(&ch[n - 32 - 3 - 12..n - 32 - 3], &[0, 6, b'T', b'I', b'C', b'K', b'E', b'T', 1, 2, 3, 4]);
        assert!(hex(&ch).contains("002d00020101"), "psk_dhe_ke offered");
        let early = hkdf_extract_with(Hash::Sha256, &[], &[7; 32]);
        binder_patch(&mut ch, Hash::Sha256, &early);
        let bk = derive_secret_with(Hash::Sha256, &early, "res binder", &Sha256::digest(&[]));
        let fk = expand_label_with(Hash::Sha256, &bk, "finished", &[], 32);
        assert_eq!(&ch[n - 32..], &hmac(Hash::Sha256, &fk, &Sha256::digest(&ch[..n - 35]))[..]);
        // NewSessionTicket's body (4.6.1)
        let nst = [&[0u8, 0, 0x1c, 0x20][..], &[0, 0, 0, 7], &[2, 0xaa, 0xbb], &[0, 3, 1, 2, 3], &[0, 0]].concat();
        assert_eq!(parse_ticket(&nst), Some((7200, 7, vec![0xaa, 0xbb], vec![1, 2, 3])));
        assert_eq!(parse_ticket(&[0; 9]), None);
    }

    #[test]
    fn alpn_and_key_update_by_their_specifications() {
        // EncryptedExtensions with ALPN "http/1.1" (RFC 7301 3.1) and another extension around it
        let ee = [&[0u8, 0x13][..], &[0, 0, 0, 0], &[0, 16, 0, 11, 0, 9, 8], b"http/1.1"].concat();
        assert_eq!(encrypted_extensions(&ee, &["h2", "http/1.1"]).unwrap().as_deref(), Some("http/1.1"));
        assert_eq!(encrypted_extensions(&[0, 0], &["h2"]).unwrap(), None);
        assert!(encrypted_extensions(&ee, &["h2"]).is_err(), "a protocol not offered");
        // two names, an empty one, the extension twice, one that belongs in a ServerHello, bytes after
        assert!(encrypted_extensions(&[&[0u8, 0x0b][..], &[0, 16, 0, 7, 0, 5, 2], b"h2", &[1, b'x']].concat(), &["h2", "x"]).is_err(), "two names");
        assert!(encrypted_extensions(&[0, 6, 0, 16, 0, 2, 0, 0], &["h2"]).is_err());
        assert!(encrypted_extensions(&[0, 8, 0, 1, 0, 0, 0, 1, 0, 0], &[]).is_err());
        assert!(encrypted_extensions(&[0, 6, 0, 43, 0, 2, 3, 4], &[]).is_err());
        assert!(encrypted_extensions(&[0, 0, 7], &[]).is_err());
        // RFC 8446 7.2: the next secret is HKDF-Expand-Label(secret, "traffic upd", "", Hash.length)
        let s = [7u8; 32];
        assert_eq!(expand_label_with(Hash::Sha256, &s, "traffic upd", &[], 32), expand_label(&s, "traffic upd", &[], 32));
        assert_ne!(expand_label(&s, "traffic upd", &[], 32), s.to_vec());
    }
}

#[cfg(test)]
mod certtests;
#[cfg(test)]
pub(crate) mod rfc8448tests;
