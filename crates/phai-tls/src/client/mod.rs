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

// The client's own parts: its DER reader, chain check (x509.rs; the crate's root x509.rs is
// the server's and the CA's), revocation (OCSP, CRL) and the machine's roots (Windows' ROOT store too).
pub mod der;
pub mod revoke;
pub mod roots;
pub mod x509;
#[cfg(test)]
mod tests;

use x509::{Cert, Key};
use phai_crypto::ecdsa::Curve;
use phai_crypto::mac::{self, Hash};
use phai_crypto::{aes, chacha, rsa, x25519};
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
        Config { alpn: Vec::new(), verify: true, roots: None, now: None, revocation: Default::default(), versions: Versions::Both }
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
    /// TLS 1.2's ECDHE suites with the same ciphers and hashes.
    fn from12(id: u16) -> Option<Suite> {
        Some(match id {
            0xc02b | 0xc02f => Suite::Aes128Gcm,
            0xcca8 | 0xcca9 => Suite::Chacha20,
            0xc02c | 0xc030 => Suite::Aes256Gcm,
            _ => return None,
        })
    }
    fn from(id: u16) -> Option<Suite> {
        Some(match id {
            0x1301 => Suite::Aes128Gcm,
            0x1303 => Suite::Chacha20,
            0x1302 => Suite::Aes256Gcm,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Suite::Aes128Gcm => "TLS_AES_128_GCM_SHA256",
            Suite::Chacha20 => "TLS_CHACHA20_POLY1305_SHA256",
            Suite::Aes256Gcm => "TLS_AES_256_GCM_SHA384",
        }
    }
    fn hash(self) -> Hash {
        match self {
            Suite::Aes256Gcm => Hash::Sha384,
            _ => Hash::Sha256,
        }
    }
    fn key_len(self) -> usize {
        match self {
            Suite::Aes128Gcm => 16,
            _ => 32,
        }
    }
    fn seal(self, key: &[u8], nonce: &[u8; 12], aad: &[u8], plain: &[u8]) -> Vec<u8> {
        match self {
            Suite::Chacha20 => chacha::seal(key.try_into().expect("32-byte key"), nonce, aad, plain),
            _ => aes::gcm_seal(key, nonce, aad, plain),
        }
    }
    fn open(self, key: &[u8], nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        match self {
            Suite::Chacha20 => chacha::open(key.try_into().ok()?, nonce, aad, sealed),
            _ => aes::gcm_open(key, nonce, aad, sealed),
        }
    }
}

/// HKDF-Expand-Label (7.1).
pub fn expand_label(h: Hash, secret: &[u8], label: &str, context: &[u8], len: usize) -> Vec<u8> {
    let full = format!("tls13 {label}");
    let mut info = Vec::with_capacity(4 + full.len() + context.len());
    info.extend_from_slice(&(len as u16).to_be_bytes());
    info.push(full.len() as u8);
    info.extend_from_slice(full.as_bytes());
    info.push(context.len() as u8);
    info.extend_from_slice(context);
    mac::hkdf_expand_with(h, secret, &info, len)
}

/// Derive-Secret (7.1): the label over the transcript's hash.
fn derive(h: Hash, secret: &[u8], label: &str, transcript: &[u8]) -> Vec<u8> {
    expand_label(h, secret, label, &h.digest(transcript), h.len())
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

/// One direction's traffic keys (7.3) and its record numbers.
struct Keys {
    suite: Suite,
    secret: Vec<u8>,
    key: Vec<u8>,
    iv: [u8; 12],
    seq: u64,
    /// TLS 1.2's records: the type in the header, the sequence number in the AAD, GCM's nonce
    /// partly sent (its first 4 bytes fixed here, the other 8 written before each record).
    v12: bool,
}

impl Keys {
    fn new(suite: Suite, secret: Vec<u8>) -> Keys {
        let h = suite.hash();
        let key = expand_label(h, &secret, "key", b"", suite.key_len());
        let iv_v = expand_label(h, &secret, "iv", b"", 12);
        let mut iv = [0u8; 12];
        iv.copy_from_slice(&iv_v);
        Keys { suite, secret, key, iv, seq: 0, v12: false }
    }

    /// TLS 1.2's keys from the key block: GCM's 4 fixed bytes (the rest zero, so the nonce is
    /// they and the sequence number), ChaCha20's 12 (XORed with it, RFC 7905 2).
    fn v12(suite: Suite, key: Vec<u8>, fixed: &[u8]) -> Keys {
        let mut iv = [0u8; 12];
        iv[..fixed.len()].copy_from_slice(fixed);
        Keys { suite, secret: Vec::new(), key, iv, seq: 0, v12: true }
    }

    /// The next record's nonce (5.3): the IV with the record number in its last 8 bytes.
    fn nonce(&mut self) -> [u8; 12] {
        let mut n = self.iv;
        for (i, b) in self.seq.to_be_bytes().iter().enumerate() {
            n[4 + i] ^= b;
        }
        self.seq += 1;
        n
    }

    /// KeyUpdate (4.6.3, 7.2): the next generation of this direction's secret.
    fn update(&mut self) {
        let next = expand_label(self.suite.hash(), &self.secret, "traffic upd", b"", self.suite.hash().len());
        *self = Keys::new(self.suite, next);
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        phai_crypto::zeroize(&mut self.secret);
        phai_crypto::zeroize(&mut self.key);
    }
}

// ---- the connection ------------------------------------------------------------------------------

const MAX_PLAIN: usize = 1 << 14;
const MAX_RECORD: usize = MAX_PLAIN + 256;
const MAX_HANDSHAKE: usize = 1 << 20;

/// An encrypted connection: `Read` and `Write` give the plain bytes.
pub struct Stream<S: Read + Write> {
    sock: S,
    rd: Option<Keys>,
    wr: Option<Keys>,
    rd_next: Option<Keys>,
    hs: Vec<u8>,
    plain: Vec<u8>,
    at: usize,
    eof: bool,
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
}

impl<S: Read + Write> Stream<S> {
    fn send_record(&mut self, typ: u8, data: &[u8]) -> io::Result<()> {
        if debug() {
            eprintln!("phai-tls > record {typ} {} bytes {:02x?}", data.len(), &data[..data.len().min(6)]);
        }
        let mut out = Vec::with_capacity(data.len() + 64);
        for chunk in data.chunks(MAX_PLAIN).chain(if data.is_empty() { Some(&[][..]) } else { None }) {
            match self.wr.as_mut() {
                Some(k) if k.v12 => {
                    let seq = k.seq;
                    let nonce = k.nonce();
                    let mut aad = seq.to_be_bytes().to_vec();
                    aad.extend_from_slice(&[typ, 3, 3, (chunk.len() >> 8) as u8, chunk.len() as u8]);
                    let sealed = k.suite.seal(&k.key, &nonce, &aad, chunk);
                    let explicit: &[u8] = if k.suite == Suite::Chacha20 { &[] } else { &nonce[4..] };
                    let len = explicit.len() + sealed.len();
                    out.extend_from_slice(&[typ, 3, 3, (len >> 8) as u8, len as u8]);
                    out.extend_from_slice(explicit);
                    out.extend_from_slice(&sealed);
                }
                None => {
                    // 3.1 for the ClientHello only, as RFC 8446 5.1 allows for old servers; 3.3 after,
                    // which TLS 1.2 servers check
                    out.extend_from_slice(&[typ, 3, if typ == 22 && chunk.first() == Some(&1) { 1 } else { 3 }]);
                    out.extend_from_slice(&(chunk.len() as u16).to_be_bytes());
                    out.extend_from_slice(chunk);
                }
                Some(k) => {
                    let mut inner = Vec::with_capacity(chunk.len() + 1);
                    inner.extend_from_slice(chunk);
                    inner.push(typ);
                    let len = inner.len() + 16;
                    let head = [23u8, 3, 3, (len >> 8) as u8, len as u8];
                    let nonce = k.nonce();
                    let sealed = k.suite.seal(&k.key, &nonce, &head, &inner);
                    phai_crypto::zeroize(&mut inner);
                    out.extend_from_slice(&head);
                    out.extend_from_slice(&sealed);
                }
            }
        }
        self.sock.write_all(&out)?;
        self.sock.flush()
    }

    /// The next record: its real type and its plain bytes.
    fn read_record(&mut self) -> io::Result<(u8, Vec<u8>)> {
        let mut head = [0u8; 5];
        self.sock.read_exact(&mut head)?;
        let len = u16::from_be_bytes([head[3], head[4]]) as usize;
        if len > MAX_RECORD || head[1] != 3 {
            return Err(err(format!("ข้อมูลจากปลายทางไม่ใช่ TLS (record {:02x} {:02x}{:02x}, {len} ไบต์) / not a TLS record", head[0], head[1], head[2])));
        }
        let mut body = vec![0u8; len];
        self.sock.read_exact(&mut body)?;
        // change_cipher_spec is never encrypted (5, D.4): passed on as it is
        if head[0] == 20 || self.rd.is_none() {
            return Ok((head[0], body));
        }
        if self.rd.as_ref().is_some_and(|k| k.v12) {
            let k = self.rd.as_mut().expect("read keys");
            let seq = k.seq;
            let mut nonce = k.nonce();
            let ct = if k.suite == Suite::Chacha20 {
                &body[..]
            } else {
                if body.len() < 8 {
                    return Err(err("record สั้นเกิน / a record too short"));
                }
                nonce[4..].copy_from_slice(&body[..8]);
                &body[8..]
            };
            if ct.len() < 16 {
                return Err(err("record สั้นเกิน / a record too short"));
            }
            let n = ct.len() - 16;
            let mut aad = seq.to_be_bytes().to_vec();
            aad.extend_from_slice(&[head[0], 3, 3, (n >> 8) as u8, n as u8]);
            let plain = k.suite.open(&k.key, &nonce, &aad, ct).ok_or_else(|| err("ถอดรหัสข้อมูลจากปลายทางไม่ได้ (bad_record_mac) / a record did not decrypt"))?;
            return Ok((head[0], plain));
        }
        if head[0] != 23 {
            // RFC 8446 5: once keys are in use every record is protected; a plain handshake message
            // or alert then is someone else's (a forged close_notify would cut the data short unseen)
            return Err(err(format!("ได้ record ชนิด {} ที่ไม่เข้ารหัสหลังเปลี่ยนกุญแจ / an unprotected record after the keys changed", head[0])));
        }
        let k = self.rd.as_mut().expect("read keys");
        let nonce = k.nonce();
        let plain = k.suite.open(&k.key, &nonce, &head, &body).ok_or_else(|| err("ถอดรหัสข้อมูลจากปลายทางไม่ได้ (bad_record_mac) / a record did not decrypt"))?;
        // the real type: the last byte that is not padding (5.4), found in steps that do not follow it
        let (typ, plain) = crate::inner_plaintext(plain).ok_or_else(|| err("record ว่างทั้งก้อน / a record of padding only"))?;
        if plain.len() > MAX_PLAIN {
            return Err(err("record ยาวเกิน / record too long"));
        }
        Ok((typ, plain))
    }

    /// An alert as an error (or the end, for close_notify).
    fn alert(&mut self, body: &[u8]) -> io::Error {
        let desc = body.get(1).copied().unwrap_or(0);
        let what = match desc {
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
        err(format!("ปลายทางปฏิเสธ: {what} ({desc}) / the server sent an alert"))
    }

    /// The next handshake message whole (type, 3-byte length, body).
    fn handshake(&mut self) -> io::Result<Vec<u8>> {
        loop {
            if self.hs.len() >= 4 {
                let len = (self.hs[1] as usize) << 16 | (self.hs[2] as usize) << 8 | self.hs[3] as usize;
                if len > MAX_HANDSHAKE {
                    return Err(err("ข้อความ handshake ยาวเกิน / handshake message too long"));
                }
                if self.hs.len() >= 4 + len {
                    let rest = self.hs.split_off(4 + len);
                    return Ok(std::mem::replace(&mut self.hs, rest));
                }
            }
            let (typ, body) = self.read_record()?;
            if debug() {
                eprintln!("phai-tls < record {typ} {} bytes {:02x?}", body.len(), &body[..body.len().min(6)]);
            }
            match typ {
                22 => self.hs.extend_from_slice(&body),
                20 if body != [1] => return Err(err("change_cipher_spec ที่ไม่ใช่ไบต์ 1 / a bad change_cipher_spec")),
                20 => {
                    // TLS 1.2: the server's keys begin here (RFC 5246 7.1)
                    if let Some(k) = self.rd_next.take() {
                        if !self.hs.is_empty() {
                            return Err(err("ข้อความ handshake ข้ามจุดเปลี่ยนกุญแจ / handshake data across a key change"));
                        }
                        self.rd = Some(k);
                    }
                }
                21 => return Err(self.alert(&body)),
                _ => return Err(err(format!("ได้ record ชนิด {typ} ระหว่าง handshake / unexpected record"))),
            }
        }
    }

    /// Sends close_notify (6.1); reading after it gives what the server still sends.
    pub fn close(&mut self) -> io::Result<()> {
        self.send_record(21, &[1, 0])
    }

    /// The connection underneath (its timeouts).
    pub fn get_ref(&self) -> &S {
        &self.sock
    }
}

impl<S: Read + Write> Read for Stream<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.at >= self.plain.len() {
            if self.eof {
                return Ok(0);
            }
            let (typ, body) = match self.read_record() {
                Ok(r) => r,
                // a server that closes without close_notify: the end, as most clients take it
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                    self.eof = true;
                    return Ok(0);
                }
                Err(e) => return Err(e),
            };
            match typ {
                23 => {
                    self.plain = body;
                    self.at = 0;
                }
                21 => {
                    if body.get(1) == Some(&0) {
                        self.eof = true;
                        return Ok(0);
                    }
                    return Err(self.alert(&body));
                }
                22 => {
                    self.hs.extend_from_slice(&body);
                    while self.hs.len() >= 4 {
                        let len = (self.hs[1] as usize) << 16 | (self.hs[2] as usize) << 8 | self.hs[3] as usize;
                        if len > MAX_HANDSHAKE {
                            // a message that claims 16 MiB would be gathered record by record
                            return Err(err("ข้อความ handshake ยาวเกิน / handshake message too long"));
                        }
                        if self.hs.len() < 4 + len {
                            break;
                        }
                        let rest = self.hs.split_off(4 + len);
                        let m = std::mem::replace(&mut self.hs, rest);
                        // NewSessionTicket (4): not kept (no resumption); KeyUpdate (24): followed
                        if m[0] == 24 && self.version == 0x0304 {
                            if let Some(k) = self.rd.as_mut() {
                                k.update();
                            }
                            if m.get(4) == Some(&1) {
                                self.send_record(22, &[24, 0, 0, 1, 0])?;
                                if let Some(k) = self.wr.as_mut() {
                                    k.update();
                                }
                            }
                        }
                    }
                }
                // RFC 8446 5, RFC 5246 6.2.1: a record type not known, or change_cipher_spec after the
                // handshake, ends the connection (unexpected_message)
                t => return Err(err(format!("ได้ record ชนิด {t} หลัง handshake / unexpected record"))),
            }
        }
        let n = buf.len().min(self.plain.len() - self.at);
        buf[..n].copy_from_slice(&self.plain[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl<S: Read + Write> Write for Stream<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        self.send_record(23, buf)?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.sock.flush()
    }
}

// ---- the handshake -------------------------------------------------------------------------------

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

/// A key share of ours: the group, our secret, what we send.
struct Share {
    group: u16,
    secret: Vec<u8>,
    public: Vec<u8>,
}

impl Share {
    fn new(group: u16) -> Option<Share> {
        match group {
            0x001d => {
                let s: [u8; 32] = random();
                Some(Share { group, public: x25519::public(&s).to_vec(), secret: s.to_vec() })
            }
            0x0017 | 0x0018 => {
                let c = if group == 0x0017 { Curve::p256() } else { Curve::p384() };
                let n = if group == 0x0017 { 32 } else { 48 };
                for _ in 0..64 {
                    let mut r = vec![0u8; n];
                    fill_random(&mut r);
                    if let Some(s) = c.secret(&r) {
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
            0x001d => {
                let s: [u8; 32] = self.secret.as_slice().try_into().ok()?;
                let p: [u8; 32] = peer.try_into().ok()?;
                x25519::shared(&s, &p).map(|x| x.to_vec())
            }
            0x0017 => Curve::p256().shared(&self.secret, peer),
            0x0018 => Curve::p384().shared(&self.secret, peer),
            _ => None,
        }
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        phai_crypto::zeroize(&mut self.secret);
    }
}

fn put16(v: &mut Vec<u8>, x: usize) {
    v.extend_from_slice(&(x as u16).to_be_bytes());
}

fn ext(out: &mut Vec<u8>, typ: u16, body: &[u8]) {
    out.extend_from_slice(&typ.to_be_bytes());
    put16(out, body.len());
    out.extend_from_slice(body);
}

fn client_hello(host: &str, random: &[u8; 32], session: &[u8; 32], share: &Share, cookie: Option<&[u8]>, cfg: &Config) -> Vec<u8> {
    let mut e = Vec::new();
    if x509::ip_bytes(host).is_none() {
        // server_name (RFC 6066 3)
        let mut b = Vec::new();
        put16(&mut b, host.len() + 3);
        b.push(0);
        put16(&mut b, host.len());
        b.extend_from_slice(host.as_bytes());
        ext(&mut e, 0, &b);
    }
    // status_request: the server's OCSP answer stapled to its certificate (RFC 6066 8)
    ext(&mut e, 5, &[1, 0, 0, 0, 0]);
    ext(&mut e, 10, &[0, 6, 0x00, 0x1d, 0x00, 0x17, 0x00, 0x18]);
    // signature_algorithms: what CertificateVerify may use, then what certificates are signed with
    let algs: [u16; 9] = [0x0403, 0x0503, 0x0804, 0x0805, 0x0806, 0x0401, 0x0501, 0x0601, 0x0603];
    let mut b = Vec::new();
    put16(&mut b, algs.len() * 2);
    for a in algs {
        b.extend_from_slice(&a.to_be_bytes());
    }
    ext(&mut e, 13, &b);
    if !cfg.alpn.is_empty() {
        let mut list = Vec::new();
        for p in &cfg.alpn {
            list.push(p.len() as u8);
            list.extend_from_slice(p);
        }
        let mut b = Vec::new();
        put16(&mut b, list.len());
        b.extend_from_slice(&list);
        ext(&mut e, 16, &b);
    }
    match cfg.versions {
        Versions::Both => ext(&mut e, 43, &[4, 3, 4, 3, 3]),
        Versions::Only13 => ext(&mut e, 43, &[2, 3, 4]),
        // no supported_versions: a hello of TLS 1.2 (RFC 8446 4.2.1)
        Versions::Only12 => {}
    }
    // for TLS 1.2: uncompressed points (RFC 8422 5.1.2), the extended master secret (RFC 7627),
    // and that this is a first handshake (RFC 5746 3.4)
    ext(&mut e, 11, &[1, 0]);
    ext(&mut e, 23, &[]);
    ext(&mut e, 0xff01, &[0]);
    if let Some(c) = cookie {
        let mut b = Vec::new();
        put16(&mut b, c.len());
        b.extend_from_slice(c);
        ext(&mut e, 44, &b);
    }
    ext(&mut e, 45, &[1, 1]);
    let mut ks = Vec::new();
    put16(&mut ks, share.public.len() + 4);
    ks.extend_from_slice(&share.group.to_be_bytes());
    put16(&mut ks, share.public.len());
    ks.extend_from_slice(&share.public);
    ext(&mut e, 51, &ks);

    let mut body = vec![3, 3];
    body.extend_from_slice(random);
    body.push(32);
    body.extend_from_slice(session);
    let suites: &[u8] = match cfg.versions {
        Versions::Both => &[0, 18, 0x13, 0x01, 0x13, 0x03, 0x13, 0x02, 0xc0, 0x2b, 0xc0, 0x2f, 0xcc, 0xa9, 0xcc, 0xa8, 0xc0, 0x2c, 0xc0, 0x30],
        Versions::Only13 => &[0, 6, 0x13, 0x01, 0x13, 0x03, 0x13, 0x02],
        Versions::Only12 => &[0, 12, 0xc0, 0x2b, 0xc0, 0x2f, 0xcc, 0xa9, 0xcc, 0xa8, 0xc0, 0x2c, 0xc0, 0x30],
    };
    body.extend_from_slice(suites);
    body.extend_from_slice(&[1, 0]);
    put16(&mut body, e.len());
    body.extend_from_slice(&e);
    let mut m = vec![1, (body.len() >> 16) as u8, (body.len() >> 8) as u8, body.len() as u8];
    m.extend_from_slice(&body);
    m
}

/// A reader over a message's bytes.
struct R<'a>(&'a [u8]);

impl<'a> R<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if self.0.len() < n {
            return Err(err("ข้อความจากปลายทางสั้นกว่าที่บอก (decode_error) / a message is cut short"));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> io::Result<usize> {
        Ok(self.take(1)?[0] as usize)
    }
    fn u16(&mut self) -> io::Result<usize> {
        let b = self.take(2)?;
        Ok((b[0] as usize) << 8 | b[1] as usize)
    }
    fn u24(&mut self) -> io::Result<usize> {
        let b = self.take(3)?;
        Ok((b[0] as usize) << 16 | (b[1] as usize) << 8 | b[2] as usize)
    }
    fn v8(&mut self) -> io::Result<&'a [u8]> {
        let n = self.u8()?;
        self.take(n)
    }
    fn v16(&mut self) -> io::Result<&'a [u8]> {
        let n = self.u16()?;
        self.take(n)
    }
    fn v24(&mut self) -> io::Result<&'a [u8]> {
        let n = self.u24()?;
        self.take(n)
    }
}

/// A ServerHello's parts.
struct Hello {
    retry: bool,
    random: [u8; 32],
    ems: bool,
    suite: Suite,
    version: Option<u16>,
    share: Option<(u16, Vec<u8>)>,
    group: Option<u16>,
    cookie: Option<Vec<u8>>,
    /// The extensions' types, in order (TLS 1.2 checks them: RFC 5246 7.4.1.4).
    types: Vec<u16>,
    /// TLS 1.2: the protocol chosen by ALPN in the ServerHello (RFC 7301 3.1).
    alpn: Option<Vec<u8>>,
    /// TLS 1.2: renegotiation_info's body (RFC 5746 3.4).
    reneg: Option<Vec<u8>>,
}

/// The extensions a TLS 1.2 ServerHello may answer ours with: server_name, status_request,
/// ec_point_formats, ALPN, extended_master_secret, renegotiation_info.
const TLS12_ANSWERS: [u16; 6] = [0, 5, 11, 16, 23, 0xff01];

/// The protocol a server chose by ALPN (RFC 7301 3.1): exactly one name, one we offered (3.2).
fn alpn_answer(body: &[u8], cfg: &Config) -> io::Result<Vec<u8>> {
    let mut l = R(R(body).v16()?);
    let name = l.v8()?.to_vec();
    if !l.0.is_empty() || name.is_empty() || !cfg.alpn.contains(&name) {
        return Err(err("ปลายทางเลือกโปรโตคอลที่ไม่ได้เสนอ (ALPN) / the server chose a protocol not offered"));
    }
    Ok(name)
}

fn server_hello(m: &[u8], session: &[u8; 32]) -> io::Result<Hello> {
    let mut r = R(&m[4..]);
    let legacy = r.u16()? as u16;
    let random = r.take(32)?;
    let retry = random == phai_crypto::Sha256::digest(b"HelloRetryRequest").as_slice();
    let echoed = r.v8()? == session;
    let id = r.u16()? as u16;
    if r.u8()? != 0 {
        return Err(err("ปลายทางเลือกการบีบอัด / the server chose compression"));
    }
    let mut h = Hello { retry, random: random.try_into().expect("32"), ems: false, suite: Suite::Aes128Gcm, version: None, share: None, group: None, cookie: None, types: Vec::new(), alpn: None, reneg: None };
    let mut e = R(if r.0.is_empty() { &[] } else { r.v16()? });
    while !e.0.is_empty() {
        let typ = e.u16()? as u16;
        let body = e.v16()?;
        let mut b = R(body);
        if h.types.contains(&typ) {
            // RFC 8446 4.2, RFC 5246 7.4.1.4: no extension twice
            return Err(err(format!("ปลายทางส่งส่วนขยาย {typ} ซ้ำ / an extension twice")));
        }
        h.types.push(typ);
        match typ {
            16 => h.alpn = Some(body.to_vec()),
            0xff01 => h.reneg = Some(body.to_vec()),
            43 => h.version = Some(b.u16()? as u16),
            51 if retry => h.group = Some(b.u16()? as u16),
            51 => {
                let g = b.u16()? as u16;
                h.share = Some((g, b.v16()?.to_vec()));
            }
            44 => h.cookie = Some(b.v16()?.to_vec()),
            23 => h.ems = true,
            _ => {}
        }
    }
    if h.version.is_none() && legacy == 0x0303 && !retry {
        if let Some(t) = h.types.iter().find(|t| !TLS12_ANSWERS.contains(t)) {
            // 7.4.1.4: an extension we did not send, or not one a ServerHello carries
            return Err(err(format!("ปลายทางตอบส่วนขยาย {t} ที่ไม่ได้ขอ (unsupported_extension) / an extension not asked for")));
        }
        if h.reneg.as_deref().is_some_and(|r| r != [0]) {
            // RFC 5746 3.4: on a first handshake renegotiated_connection is empty
            return Err(err("renegotiation_info ของปลายทางไม่ว่าง (handshake_failure) / renegotiation_info not empty"));
        }
        h.version = Some(0x0303);
        h.suite = Suite::from12(id).ok_or_else(|| err(format!("ปลายทางเลือก cipher suite ที่ไม่ได้เสนอ {id:04x} / an unoffered cipher suite")))?;
        return Ok(h);
    }
    if h.version != Some(0x0304) {
        return Err(err(format!("เครื่องปลายทางพูดแค่ TLS 1.1 หรือเก่ากว่า ซึ่งเลิกใช้แล้ว (RFC 8996) / the server speaks only TLS 1.1 or older ({legacy:04x})")));
    }
    if !echoed {
        return Err(err("ปลายทางตอบ session id ไม่ตรง (illegal_parameter) / the session id is not echoed"));
    }
    h.suite = Suite::from(id).ok_or_else(|| err(format!("ปลายทางเลือก cipher suite ที่ไม่ได้เสนอ {id:04x} / an unoffered cipher suite")))?;
    Ok(h)
}

/// Whether the server's signature in CertificateVerify (4.4.3) holds.
fn verify_cv(key: &Key, scheme: u16, content: &[u8], sig: &[u8]) -> bool {
    match (scheme, key) {
        (0x0403, Key::Ec(256, _)) => x509::ec_verify(key, &rsa::Hash::Sha256.digest(content), sig),
        (0x0503, Key::Ec(384, _)) => x509::ec_verify(key, &rsa::Hash::Sha384.digest(content), sig),
        (0x0804, Key::Rsa(k)) => k.verify_pss(rsa::Hash::Sha256, content, sig),
        (0x0805, Key::Rsa(k)) => k.verify_pss(rsa::Hash::Sha384, content, sig),
        (0x0806, Key::Rsa(k)) => k.verify_pss(rsa::Hash::Sha512, content, sig),
        _ => false,
    }
}

/// Connects over `sock` (already connected to `host`) and proves the server: the encrypted
/// stream, or why not, Thai first.
pub fn connect<S: Read + Write>(sock: S, host: &str, cfg: &Config) -> io::Result<Stream<S>> {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let mut st = Stream { sock, rd: None, wr: None, rd_next: None, hs: Vec::new(), plain: Vec::new(), at: 0, eof: false, suite: Suite::Aes128Gcm, alpn: None, version: 0x0304 };
    let rand: [u8; 32] = random();
    let session: [u8; 32] = random();
    let mut share = Share::new(0x001d).ok_or_else(|| err("สร้างกุญแจไม่ได้ / no key share"))?;
    let ch1 = client_hello(host, &rand, &session, &share, None, cfg);
    st.send_record(22, &ch1)?;
    let mut transcript = ch1;
    // a refusal of the first hello is most often a server that speaks only TLS 1.2 or older
    let mut sh_msg = st.handshake()?;
    if sh_msg[0] != 2 {
        return Err(err(format!("ปลายทางตอบข้อความ {} แทน ServerHello / expected ServerHello", sh_msg[0])));
    }
    let mut hello = server_hello(&sh_msg, &session)?;
    if hello.retry {
        // HelloRetryRequest (4.1.4): ClientHello1 becomes its hash (4.4.1), then a new hello
        let group = hello.group.ok_or_else(|| err("HelloRetryRequest ไม่บอกกลุ่ม / no group"))?;
        share = Share::new(group).ok_or_else(|| err(format!("ปลายทางขอกลุ่มกุญแจ {group:04x} ที่ไผ่ไม่มี / an unknown group")))?;
        let h = hello.suite.hash();
        let mut t = vec![254, 0, 0, h.len() as u8];
        t.extend_from_slice(&h.digest(&transcript));
        t.extend_from_slice(&sh_msg);
        transcript = t;
        st.send_record(20, &[1])?;
        let ch2 = client_hello(host, &rand, &session, &share, hello.cookie.as_deref(), cfg);
        st.send_record(22, &ch2)?;
        transcript.extend_from_slice(&ch2);
        let first_suite = hello.suite;
        sh_msg = st.handshake()?;
        hello = server_hello(&sh_msg, &session)?;
        if hello.retry || hello.suite != first_suite || hello.version != Some(0x0304) {
            return Err(err("ปลายทางขอ HelloRetryRequest ซ้ำ หรือเปลี่ยน cipher suite / a second retry"));
        }
    }
    if hello.version == Some(0x0303) {
        if cfg.versions == Versions::Only13 {
            return Err(err("ปลายทางพูดแค่ TLS 1.2 แต่ตั้งไว้ให้ใช้ 1.3 เท่านั้น / the server speaks only TLS 1.2"));
        }
        transcript.extend_from_slice(&sh_msg);
        return tls12(st, transcript, hello, &rand, host, cfg);
    }
    let suite = hello.suite;
    let h = suite.hash();
    let (g, peer) = hello.share.take().ok_or_else(|| err("ServerHello ไม่มี key_share / no key share"))?;
    if g != share.group {
        return Err(err("ปลายทางใช้กลุ่มกุญแจที่ไม่ได้เสนอ / an unoffered group"));
    }
    let mut shared = share.shared(&peer).ok_or_else(|| err("กุญแจของปลายทางไม่ถูก / a bad key share"))?;
    transcript.extend_from_slice(&sh_msg);

    // the key schedule (7.1)
    let zeros = vec![0u8; h.len()];
    let early = mac::hkdf_extract_with(h, b"", &zeros);
    let salt = derive(h, &early, "derived", b"");
    let hs_secret = mac::hkdf_extract_with(h, &salt, &shared);
    phai_crypto::zeroize(&mut shared);
    let c_hs = derive(h, &hs_secret, "c hs traffic", &transcript);
    let s_hs = derive(h, &hs_secret, "s hs traffic", &transcript);
    let salt2 = derive(h, &hs_secret, "derived", b"");
    let master = mac::hkdf_extract_with(h, &salt2, &zeros);
    st.rd = Some(Keys::new(suite, s_hs.clone()));
    st.suite = suite;
    // the compatibility change_cipher_spec (D.4), if not sent already
    if !transcript.starts_with(&[254]) {
        st.send_record(20, &[1])?;
    }

    let (roots, now) = trust(cfg);
    let mut server_key: Option<Key> = None;
    let mut asked: Option<Vec<u8>> = None;
    let mut seen_cert = false;
    loop {
        let m = st.handshake()?;
        match m[0] {
            8 => {
                // EncryptedExtensions: the protocol chosen
                let mut r = R(&m[4..]);
                let mut e = R(r.v16()?);
                while !e.0.is_empty() {
                    let typ = e.u16()?;
                    let b = R(e.v16()?);
                    if typ == 16 {
                        st.alpn = Some(alpn_answer(b.0, cfg)?);
                    }
                }
                transcript.extend_from_slice(&m);
            }
            13 => {
                let mut r = R(&m[4..]);
                asked = Some(r.v8()?.to_vec());
                transcript.extend_from_slice(&m);
            }
            11 => {
                let mut r = R(&m[4..]);
                r.v8()?;
                let mut list = R(r.v24()?);
                let mut certs = Vec::new();
                let mut staple = None;
                while !list.0.is_empty() {
                    certs.push(list.v24()?.to_vec());
                    let mut exts = R(list.v16()?);
                    while certs.len() == 1 && !exts.0.is_empty() {
                        let typ = exts.u16()?;
                        let body = exts.v16()?;
                        if typ == 5 {
                            staple = ocsp_of(body);
                        }
                    }
                }
                let path;
                (server_key, path) = server_key_of(&certs, host, cfg, roots, now)?;
                revoked(&path, staple.as_deref(), now, cfg)?;
                seen_cert = true;
                transcript.extend_from_slice(&m);
            }
            15 => {
                let mut r = R(&m[4..]);
                let scheme = r.u16()? as u16;
                let sig = r.v16()?;
                if cfg.verify {
                    let mut content = vec![0x20u8; 64];
                    content.extend_from_slice(b"TLS 1.3, server CertificateVerify\0");
                    content.extend_from_slice(&h.digest(&transcript));
                    let key = server_key.as_ref().ok_or_else(|| err("CertificateVerify มาก่อนใบรับรอง / no certificate"))?;
                    if !verify_cv(key, scheme, &content, sig) {
                        return Err(err(format!("ลายเซ็นของเครื่องปลายทางไม่ถูก (แบบ {scheme:04x}) / the server's signature is wrong")));
                    }
                }
                transcript.extend_from_slice(&m);
            }
            20 => {
                if cfg.verify && !seen_cert {
                    return Err(err("ปลายทางไม่แสดงใบรับรอง / the server showed no certificate"));
                }
                let fk = expand_label(h, &s_hs, "finished", b"", h.len());
                let want = mac::hmac(h, &fk, &h.digest(&transcript));
                if !crate::same(&m[4..], &want) {
                    return Err(err("Finished ของปลายทางไม่ตรง (decrypt_error) / the server's Finished is wrong"));
                }
                transcript.extend_from_slice(&m);
                break;
            }
            t => return Err(err(format!("ได้ข้อความ handshake {t} ที่ไม่คาด / unexpected handshake message"))),
        }
    }
    if !st.hs.is_empty() {
        return Err(err("ข้อความ handshake ข้ามจุดเปลี่ยนกุญแจ / handshake data across a key change"));
    }
    let c_ap = derive(h, &master, "c ap traffic", &transcript);
    let s_ap = derive(h, &master, "s ap traffic", &transcript);
    st.wr = Some(Keys::new(suite, c_hs.clone()));
    if let Some(ctx) = asked {
        // a client certificate asked for: none (4.4.2.4)
        let mut c = vec![11, 0, 0, (ctx.len() + 4) as u8, ctx.len() as u8];
        c.extend_from_slice(&ctx);
        c.extend_from_slice(&[0, 0, 0]);
        st.send_record(22, &c)?;
        transcript.extend_from_slice(&c);
    }
    let fk = expand_label(h, &c_hs, "finished", b"", h.len());
    let verify = mac::hmac(h, &fk, &h.digest(&transcript));
    let mut fin = vec![20, 0, 0, verify.len() as u8];
    fin.extend_from_slice(&verify);
    st.send_record(22, &fin)?;
    st.rd = Some(Keys::new(suite, s_ap));
    st.wr = Some(Keys::new(suite, c_ap));
    Ok(st)
}

/// The roots to trust and the time to check at.
fn trust(cfg: &Config) -> (&[Cert], i64) {
    let roots: &[Cert] = match &cfg.roots {
        Some(r) => r,
        None => crate::client::roots::system(),
    };
    let now = cfg.now.unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64));
    (roots, now)
}

/// The server's key from its chain, and the path: proven (cfg.verify), or only read.
fn server_key_of(certs: &[Vec<u8>], host: &str, cfg: &Config, roots: &[Cert], now: i64) -> io::Result<(Option<Key>, Vec<Cert>)> {
    if !cfg.verify {
        return Ok((certs.first().and_then(|c| Cert::parse(c)).map(|c| c.key), Vec::new()));
    }
    if roots.is_empty() {
        return Err(err("ไม่พบใบรับรองรากของเครื่องนี้ (ตั้ง PHAI_TLS_CA_FILE ได้) / no root certificates on this machine"));
    }
    let path = x509::check_path(certs, host, now, roots).map_err(|e| err(e.to_string()))?;
    Ok((Some(path[0].key.clone()), path))
}

/// A CertificateStatus (RFC 6066 8): its OCSPResponse.
fn ocsp_of(body: &[u8]) -> Option<Vec<u8>> {
    let mut r = R(body);
    (r.u8().ok()? == 1).then(|| r.v24().ok().map(<[u8]>::to_vec)).flatten()
}

/// Whether the server's certificate (path[0], issued by path[1]) was revoked.
fn revoked(path: &[Cert], staple: Option<&[u8]>, now: i64, cfg: &Config) -> io::Result<()> {
    if !cfg.verify || path.len() < 2 {
        return Ok(());
    }
    crate::client::revoke::check(&path[0], &path[1], staple, now, cfg.revocation).map_err(err)
}

/// Whether the server's signature over its ECDHE share (RFC 5246 7.4.3) holds: RSA PKCS #1 v1.5 is
/// taken here as TLS 1.2 allows, besides what 1.3 takes.
fn verify_ske(key: &Key, scheme: u16, content: &[u8], sig: &[u8]) -> bool {
    match (scheme, key) {
        (0x0401, Key::Rsa(k)) => k.verify_pkcs1(rsa::Hash::Sha256, content, sig),
        (0x0501, Key::Rsa(k)) => k.verify_pkcs1(rsa::Hash::Sha384, content, sig),
        (0x0601, Key::Rsa(k)) => k.verify_pkcs1(rsa::Hash::Sha512, content, sig),
        // in TLS 1.2 an ECDSA scheme names only the hash; the curve is the certificate's
        (0x0403, Key::Ec(..)) => x509::ec_verify(key, &rsa::Hash::Sha256.digest(content), sig),
        (0x0503, Key::Ec(..)) => x509::ec_verify(key, &rsa::Hash::Sha384.digest(content), sig),
        (0x0603, Key::Ec(..)) => x509::ec_verify(key, &rsa::Hash::Sha512.digest(content), sig),
        _ => verify_cv(key, scheme, content, sig),
    }
}

/// TLS 1.2 after its ServerHello (RFC 5246 7.3): the server's certificate, its signed ECDHE
/// share, our share, the keys from the master secret, and both Finished messages.
fn tls12<S: Read + Write>(mut st: Stream<S>, mut transcript: Vec<u8>, hello: Hello, client_random: &[u8; 32], host: &str, cfg: &Config) -> io::Result<Stream<S>> {
    // a server that speaks 1.3 and still answers 1.2 says so in its random (RFC 8446 4.1.3):
    // someone between us took 1.3 out of our hello
    // (a client that offered only 1.2 is answered so by every 1.3 server, and is not fooled)
    if cfg.versions != Versions::Only12 && (hello.random[24..] == *b"DOWNGRD\x01" || hello.random[24..] == *b"DOWNGRD\x00") {
        return Err(err("มีผู้แทรกกลางทางบังคับให้ลดรุ่น TLS (downgrade) / a downgrade to TLS 1.2 was forced"));
    }
    let suite = hello.suite;
    let h = suite.hash();
    st.suite = suite;
    st.version = 0x0303;
    if let Some(a) = &hello.alpn {
        st.alpn = Some(alpn_answer(a, cfg)?);
    }
    let (roots, now) = trust(cfg);
    let mut server_key: Option<Key> = None;
    let mut seen_cert = false;
    let mut share: Option<(u16, Vec<u8>)> = None;
    let mut asked = false;
    let mut path: Vec<Cert> = Vec::new();
    let mut staple: Option<Vec<u8>> = None;
    loop {
        let m = st.handshake()?;
        match m[0] {
            11 => {
                let mut r = R(&m[4..]);
                let mut list = R(r.v24()?);
                let mut certs = Vec::new();
                while !list.0.is_empty() {
                    certs.push(list.v24()?.to_vec());
                }
                (server_key, path) = server_key_of(&certs, host, cfg, roots, now)?;
                seen_cert = true;
            }
            22 => staple = ocsp_of(&m[4..]),
            12 => {
                let mut r = R(&m[4..]);
                if r.u8()? != 3 {
                    return Err(err("ปลายทางใช้เส้นโค้งที่ไม่ได้ตั้งชื่อ / an unnamed curve"));
                }
                let group = r.u16()? as u16;
                let point = r.v8()?.to_vec();
                let params = &m[4..4 + 4 + point.len()];
                let scheme = r.u16()? as u16;
                let sig = r.v16()?;
                if cfg.verify {
                    let key = server_key.as_ref().ok_or_else(|| err("ServerKeyExchange มาก่อนใบรับรอง / no certificate"))?;
                    let mut content = client_random.to_vec();
                    content.extend_from_slice(&hello.random);
                    content.extend_from_slice(params);
                    if !verify_ske(key, scheme, &content, sig) {
                        return Err(err(format!("ลายเซ็นของเครื่องปลายทางไม่ถูก (แบบ {scheme:04x}) / the server's signature is wrong")));
                    }
                }
                share = Some((group, point));
            }
            13 => asked = true,
            14 => {
                transcript.extend_from_slice(&m);
                break;
            }
            t => return Err(err(format!("ได้ข้อความ handshake {t} ที่ไม่คาด (TLS 1.2) / unexpected handshake message"))),
        }
        transcript.extend_from_slice(&m);
    }
    if cfg.verify && !seen_cert {
        return Err(err("ปลายทางไม่แสดงใบรับรอง / the server showed no certificate"));
    }
    revoked(&path, staple.as_deref(), now, cfg)?;
    let (group, peer) = share.ok_or_else(|| err("ปลายทางไม่ใช้ ECDHE (RSA key exchange ไม่ปลอดภัย ไผ่ไม่รับ) / no ECDHE key exchange"))?;
    let mine = Share::new(group).ok_or_else(|| err(format!("ปลายทางขอกลุ่มกุญแจ {group:04x} ที่ไผ่ไม่มี / an unknown group")))?;
    let mut pre = mine.shared(&peer).ok_or_else(|| err("กุญแจของปลายทางไม่ถูก / a bad key share"))?;
    if asked {
        let c = [11u8, 0, 0, 3, 0, 0, 0];
        st.send_record(22, &c)?;
        transcript.extend_from_slice(&c);
    }
    let n = mine.public.len() + 1;
    let mut cke = vec![16, 0, (n >> 8) as u8, n as u8, mine.public.len() as u8];
    cke.extend_from_slice(&mine.public);
    st.send_record(22, &cke)?;
    transcript.extend_from_slice(&cke);
    let master = if hello.ems {
        prf(h, &pre, "extended master secret", &h.digest(&transcript), 48)
    } else {
        let mut seed = client_random.to_vec();
        seed.extend_from_slice(&hello.random);
        prf(h, &pre, "master secret", &seed, 48)
    };
    phai_crypto::zeroize(&mut pre);
    let (kl, il) = (suite.key_len(), if suite == Suite::Chacha20 { 12 } else { 4 });
    let mut seed = hello.random.to_vec();
    seed.extend_from_slice(client_random);
    let mut kb = prf(h, &master, "key expansion", &seed, 2 * kl + 2 * il);
    let client = Keys::v12(suite, kb[..kl].to_vec(), &kb[2 * kl..2 * kl + il]);
    let server = Keys::v12(suite, kb[kl..2 * kl].to_vec(), &kb[2 * kl + il..]);
    phai_crypto::zeroize(&mut kb);
    st.send_record(20, &[1])?;
    st.wr = Some(client);
    let mut fin = vec![20, 0, 0, 12];
    fin.extend_from_slice(&prf(h, &master, "client finished", &h.digest(&transcript), 12));
    st.send_record(22, &fin)?;
    transcript.extend_from_slice(&fin);
    st.rd_next = Some(server);
    let m = st.handshake()?;
    if st.rd.is_none() || m[0] != 20 {
        return Err(err("ปลายทางไม่ส่ง Finished หลังเปลี่ยนกุญแจ / no Finished after ChangeCipherSpec"));
    }
    if !crate::same(&m[4..], &prf(h, &master, "server finished", &h.digest(&transcript), 12)) {
        return Err(err("Finished ของปลายทางไม่ตรง (decrypt_error) / the server's Finished is wrong"));
    }
    Ok(st)
}

/// PHAI_TLS_DEBUG=1: each record's type and first bytes on stderr (never the keys).
pub(crate) fn debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PHAI_TLS_DEBUG").is_some())
}
