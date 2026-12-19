//! `phai_tls::connect`: TLS 1.3 and 1.2, the asking side, with revocation checked (moved from
//! PHS, which reaches https:// with it: curl_*, stream_socket_*). TLS 1.3 (RFC 8446): the handshake (4), the record layer (5), the key schedule
//! (7). Cipher suites TLS_AES_128_GCM_SHA256, TLS_CHACHA20_POLY1305_SHA256 and
//! TLS_AES_256_GCM_SHA384; key exchange X25519, with secp256r1 and secp384r1 when the server asks
//! for them (HelloRetryRequest, 4.1.4); the server proven by its certificate chain (x509.rs) and
//! its CertificateVerify (4.4.3): ECDSA P-256/P-384 or RSA-PSS. No early data, no resumption, no
//! client certificate (an empty one is sent when asked, 4.4.2.4).
//!
//! TLS 1.2 (RFC 5246) for servers that speak nothing newer: ECDHE only (RFC 8422), AEAD only (AES-GCM,
//! RFC 5288/5289; ChaCha20-Poly1305, RFC 7905), the extended master secret (RFC 7627), and the
//! guard of RFC 8446 4.1.3 against being pushed down from 1.3. No RSA key transport, no CBC, no
//! renegotiation, no 1.1 or 1.0 (RFC 8996).

// Revocation's DER reader (der.rs), revocation (revoke.rs) and the machine's roots (roots.rs,
// Windows' ROOT store too); certificates are cert.rs's, the crate's one reader.
pub mod der;
pub mod revoke;
pub mod roots;
#[cfg(test)]
mod tests;

use crate::cert::Cert;
use crate::{Ask, Error, Tls, Verify};
use phai_crypto::mac::{self, Hash};
use std::io::{self, Read, Write};

/// How to connect.
#[derive(Clone, Debug)]
pub struct Config {
    /// Application protocols to offer (ALPN, RFC 7301), e.g. `http/1.1`; none offers nothing.
    pub alpn: Vec<Vec<u8>>,
    /// Whether the server's certificate is checked (curl's CURLOPT_SSL_VERIFYPEER). Off only when
    /// a program asks for it by name: the connection is then encrypted but not proven.
    pub verify: bool,
    /// The roots to trust instead of the machine's.
    pub roots: Option<Vec<Cert>>,
    /// The time to check certificates at (seconds since 1970) instead of now: for tests.
    pub now: Option<i64>,
    /// Whether to ask if the server's certificate was revoked (OCSP, CRL): revoke.rs.
    pub revocation: crate::client::revoke::Revocation,
    /// The versions offered: both (the default), or one alone (to test a server, or to refuse
    /// 1.2 where every server is known to speak 1.3).
    pub versions: Versions,
    /// Server certificates a person accepted after a refusal ("accept the risk"): (host, the
    /// server's own certificate as DER, from `Error::Certificate`'s list). Only these exact bytes,
    /// only for that host; the server must still sign the handshake with its key. Never revoked ones.
    pub accept: Vec<(String, Vec<u8>)>,
    /// A host known by its certificate's thumbprint: (host, SHA-256 or SHA-1 of the server's own
    /// certificate as DER, told apart by their length, 32 or 20 bytes). For a host with a pin, the pin
    /// is the whole check: a certificate any root signed is refused when it is not the pinned one, its
    /// name and dates are not asked, and the server must still sign the handshake with its key; it is
    /// checked with `verify` off too. A new publisher gives SHA-256; SHA-1 is only for Phai Desk's hosts
    /// already in use (no signature rests on it: passing needs a second preimage, not a collision). For a
    /// machine that makes its own certificate and publishes the thumbprint (Phai Desk's hosts).
    pub pins: Vec<(String, Vec<u8>)>,
    /// A ticket from an earlier connection to the same host (`Stream::tickets`), to resume
    /// (RFC 8446 2.2, TLS 1.3 only; with a fresh key exchange). Used only when its host is this one
    /// and it is still fresh.
    pub ticket: Option<crate::Ticket>,
}

/// Which TLS versions a connection may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Versions {
    /// TLS 1.3, and 1.2 with a server that speaks nothing newer.
    #[default]
    Both,
    /// TLS 1.3 only: a server that answers 1.2 is refused.
    Only13,
    /// TLS 1.2 only (no supported_versions sent): for testing servers' 1.2.
    Only12,
}

impl Default for Config {
    fn default() -> Config {
        Config { alpn: Vec::new(), verify: true, roots: None, now: None, revocation: Default::default(), versions: Versions::Both, accept: Vec::new(), pins: Vec::new(), ticket: None }
    }
}

/// An error, Thai first.
pub fn err(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

// ---- cipher suites and keys ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Suite {
    Aes128Gcm,
    Chacha20,
    Aes256Gcm,
}

impl Suite {
    pub fn name(self) -> &'static str {
        match self {
            Suite::Aes128Gcm => "TLS_AES_128_GCM_SHA256",
            Suite::Chacha20 => "TLS_CHACHA20_POLY1305_SHA256",
            Suite::Aes256Gcm => "TLS_AES_256_GCM_SHA384",
        }
    }
}

/// HKDF-Expand-Label (7.1): the crate's one (lib.rs), kept here by this name for its callers.
pub fn expand_label(h: Hash, secret: &[u8], label: &str, context: &[u8], len: usize) -> Vec<u8> {
    crate::expand_label_with(h, secret, label, context, len)
}

/// TLS 1.2's PRF (RFC 5246 5): P_hash over HMAC with the suite's hash.
pub fn prf(h: Hash, secret: &[u8], label: &str, seed: &[u8], len: usize) -> Vec<u8> {
    let mut ls = label.as_bytes().to_vec();
    ls.extend_from_slice(seed);
    let mut out = Vec::with_capacity(len + 64);
    let mut a = mac::hmac(h, secret, &ls);
    while out.len() < len {
        let mut x = a.clone();
        x.extend_from_slice(&ls);
        out.extend_from_slice(&mac::hmac(h, secret, &x));
        a = mac::hmac(h, secret, &a);
    }
    out.truncate(len);
    out
}

// ---- the connection ------------------------------------------------------------------------------

/// An encrypted connection: `Read` and `Write` give the plain bytes.
pub struct Stream<S: Read + Write> {
    tls: Tls<S>,
    /// The cipher suite agreed.
    pub suite: Suite,
    /// The application protocol the server chose (ALPN).
    pub alpn: Option<Vec<u8>>,
    /// 0x0304 for TLS 1.3, 0x0303 for TLS 1.2.
    pub version: u16,
}

impl<S: Read + Write> Stream<S> {
    /// What was agreed, as people read it: `TLS 1.3 TLS_AES_128_GCM_SHA256`.
    pub fn describe(&self) -> String {
        if self.version == 0x0303 {
            let kind = match self.suite {
                Suite::Aes128Gcm => "AES_128_GCM_SHA256",
                Suite::Aes256Gcm => "AES_256_GCM_SHA384",
                Suite::Chacha20 => "CHACHA20_POLY1305_SHA256",
            };
            format!("TLS 1.2 ECDHE_{kind}")
        } else {
            format!("TLS 1.3 {}", self.suite.name())
        }
    }

    /// Sends close_notify (6.1); reading after it gives what the server still sends.
    pub fn close(&mut self) -> io::Result<()> {
        self.tls.send_close()
    }

    /// The connection underneath (its timeouts).
    pub fn get_ref(&self) -> &S {
        self.tls.get_ref()
    }

    /// The connection itself: the server's certificates, the root they reached.
    pub fn tls(&self) -> &Tls<S> {
        &self.tls
    }

    /// The tickets the server gave so far (they come after the handshake, with the first reads):
    /// one goes in `Config::ticket` of the next connection to this host.
    pub fn tickets(&self) -> &[crate::Ticket] {
        &self.tls.tickets
    }

    /// Whether this connection resumed a ticket (no certificate was shown).
    pub fn resumed(&self) -> bool {
        self.tls.resumed
    }
}

impl<S: Read + Write> Read for Stream<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.tls.read(buf)
    }
}

impl<S: Read + Write> Write for Stream<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        self.tls.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.tls.flush()
    }
}

/// Whether `host` has a pin (`Config::pins`).
pub(crate) fn is_pinned(pins: &[(String, Vec<u8>)], host: &str) -> bool {
    pins.iter().any(|(h, _)| h.eq_ignore_ascii_case(host))
}

/// Whether `der` is a certificate pinned for `host`. A pin of any other length matches nothing.
pub(crate) fn pin_matches(pins: &[(String, Vec<u8>)], host: &str, der: &[u8]) -> bool {
    pins.iter().filter(|(h, _)| h.eq_ignore_ascii_case(host)).any(|(_, pin)| match pin.len() {
        32 => phai_crypto::Sha256::digest(der)[..] == pin[..],
        20 => phai_crypto::md::sha1(der)[..] == pin[..],
        _ => false,
    })
}

/// Connects over `sock` (already connected to `host`) and proves the server: the encrypted
/// stream, or why not, Thai first.
pub fn connect<S: Read + Write>(sock: S, host: &str, cfg: &Config) -> io::Result<Stream<S>> {
    connect_tls(sock, host, cfg).map_err(|e| err(said(&e)))
}

/// The same, the refusal as its kind (`Error`): a browser shows a certificate's `Problem` on its
/// own page and offers to accept the certificates it carries (`Config::accept`).
pub fn connect_tls<S: Read + Write>(sock: S, host: &str, cfg: &Config) -> Result<Stream<S>, Error> {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let names: Vec<String> = cfg.alpn.iter().map(|a| String::from_utf8_lossy(a).into_owned()).collect();
    let alpn: Vec<&str> = names.iter().map(String::as_str).collect();
    let pinned = is_pinned(&cfg.pins, host);
    let verify = match (&cfg.roots, cfg.verify) {
        // a pin is always checked, with `verify` off too: never passed over in silence
        _ if pinned => Verify::Roots(Vec::new()),
        (_, false) => Verify::None,
        (Some(r), true) => Verify::Roots(r.clone()),
        (None, true) => Verify::System,
    };
    // a ticket stands for the server proven when it was given: with checking on, only one from a
    // proven connection (its root kept) or from a certificate this person accepted for this host
    // (and for a pinned host, only from the pinned certificate)
    let proven = |t: &crate::Ticket| {
        let shown = |f: &dyn Fn(&Vec<u8>) -> bool| t.certificates.first().is_some_and(f);
        if pinned {
            return shown(&|c| pin_matches(&cfg.pins, host, c));
        }
        !cfg.verify || t.root.is_some() || shown(&|c| cfg.accept.iter().any(|(h, d)| h.eq_ignore_ascii_case(host) && d == c))
    };
    let resume = cfg.ticket.as_ref().filter(|t| t.host.eq_ignore_ascii_case(host) && t.fresh() && cfg.versions != Versions::Only12 && proven(t));
    let ask = Ask { verify, alpn: &alpn, now: cfg.now, revocation: Some(cfg.revocation), versions: cfg.versions, resume, identity: None, accept: &cfg.accept, pins: &cfg.pins };
    let (mut private, rnd, sid) = ([0u8; 32], random(), random());
    fill_random(&mut private);
    let tls = Tls::handshake_ask(sock, host, ask, private, rnd, sid)?;
    phai_crypto::zeroize(&mut private);
    let suite = match tls.suite {
        crate::AES_256_GCM_SHA384 => Suite::Aes256Gcm,
        crate::CHACHA20_POLY1305_SHA256 => Suite::Chacha20,
        _ => Suite::Aes128Gcm,
    };
    let (alpn, version) = (tls.alpn.clone().map(String::into_bytes), tls.version);
    Ok(Stream { tls, suite, alpn, version })
}

/// A refusal as people read it, Thai first.
fn said(e: &Error) -> String {
    match e {
        Error::Io(e) => e.to_string(),
        Error::Alert(_, d) => {
            let what = match d {
                0 => "close_notify",
                10 => "unexpected_message",
                20 => "bad_record_mac",
                40 => "handshake_failure",
                42 => "bad_certificate",
                47 => "illegal_parameter",
                48 => "unknown_ca",
                50 => "decode_error",
                51 => "decrypt_error",
                70 => "protocol_version (รุ่น TLS ไม่ตรงกัน / the TLS version is refused)",
                71 => "insufficient_security",
                80 => "internal_error",
                109 => "missing_extension",
                110 => "unsupported_extension",
                112 => "unrecognized_name",
                120 => "no_application_protocol",
                _ => "alert",
            };
            format!("ปลายทางปฏิเสธ: {what} ({d}) / the server sent an alert")
        }
        Error::BadRecord => "ถอดรหัสข้อมูลจากปลายทางไม่ได้ (bad_record_mac) / a record did not decrypt".into(),
        Error::BadFinished => "Finished ของปลายทางไม่ตรง (decrypt_error) / the server's Finished is wrong".into(),
        Error::BadCertificateVerify => "ลายเซ็นของเครื่องปลายทางไม่ถูก / the server's signature is wrong".into(),
        Error::Certificate(p, _) => p.to_string(),
        Error::Protocol(s) if !s.is_ascii() => s.clone(),
        Error::Protocol(s) => format!("ปลายทางตอบผิดข้อกำหนด TLS / the server broke TLS: {s}"),
        Error::StartTls(s) => s.clone(),
    }
}

// ---- the system's random -------------------------------------------------------------------------

/// Random bytes from the system: /dev/urandom, or Windows' RtlGenRandom (lifted from phai-ssh).
pub fn fill_random(b: &mut [u8]) {
    #[cfg(windows)]
    {
        #[link(name = "advapi32")]
        extern "system" {
            #[link_name = "SystemFunction036"]
            fn rtl_gen_random(buf: *mut u8, len: u32) -> u8;
        }
        for chunk in b.chunks_mut(1 << 20) {
            // SAFETY: the buffer is ours and its length is given.
            let ok = unsafe { rtl_gen_random(chunk.as_mut_ptr(), chunk.len() as u32) };
            assert!(ok != 0, "RtlGenRandom failed");
        }
    }
    #[cfg(not(windows))]
    {
        std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(b)).expect("/dev/urandom");
    }
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    fill_random(&mut b);
    b
}

/// PHAI_TLS_DEBUG=1: each record's type and first bytes on stderr (never the keys).
pub(crate) fn debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PHAI_TLS_DEBUG").is_some())
}
