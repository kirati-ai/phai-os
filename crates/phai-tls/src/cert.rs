//! Certificates: DER (ITU-T X.690) and X.509 (RFC 5280) as far as checking a server needs - the
//! signed part, issuer and subject, validity, the public key (RSA, P-256, P-384, Ed25519), basic
//! constraints and subject alternative names; a chain from the server's certificate up to a root
//! this machine trusts; the server's name against the certificate (RFC 6125 6.4, one-label
//! wildcards). Roots come as PEM (RFC 7468), Alpine's /etc/ssl/certs/ca-certificates.crt.

use phai_crypto::ecdsa::{der_signature, Curve};
use phai_crypto::rsa::{Hash, PublicKey};

/// One DER element: tag, the whole encoding, the contents.
#[derive(Debug, Clone, Copy)]
pub struct Der<'a> {
    pub tag: u8,
    pub raw: &'a [u8],
    pub body: &'a [u8],
}

/// The element at the start of `b`, and what follows it.
pub fn der(b: &[u8]) -> Option<(Der<'_>, &[u8])> {
    let tag = *b.first()?;
    let l0 = *b.get(1)? as usize;
    let (len, hdr) = if l0 < 0x80 {
        (l0, 2)
    } else {
        let n = l0 & 0x7f;
        if n == 0 || n > 4 {
            return None;
        }
        let mut len = 0usize;
        for i in 0..n {
            len = (len << 8) | *b.get(2 + i)? as usize;
        }
        (len, 2 + n)
    };
    let end = hdr.checked_add(len)?;
    let raw = b.get(..end)?;
    Some((Der { tag, raw, body: &raw[hdr..] }, &b[end..]))
}

/// The elements inside a SEQUENCE or SET.
pub fn items(b: &[u8]) -> Vec<Der<'_>> {
    let mut v = Vec::new();
    let mut rest = b;
    while !rest.is_empty() {
        match der(rest) {
            Some((d, r)) => {
                v.push(d);
                rest = r;
            }
            None => break,
        }
    }
    v
}

/// An OBJECT IDENTIFIER as dotted text.
pub fn oid(b: &[u8]) -> String {
    let mut parts = Vec::new();
    if let Some(&f) = b.first() {
        parts.push((f / 40).min(2) as u64);
        parts.push(f as u64 - 40 * (f / 40).min(2) as u64);
    }
    let mut v = 0u64;
    for &x in b.iter().skip(1) {
        v = (v << 7) | (x & 0x7f) as u64;
        if x & 0x80 == 0 {
            parts.push(v);
            v = 0;
        }
    }
    parts.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(".")
}

/// Seconds since 1970 from UTCTime or GeneralizedTime (RFC 5280 4.1.2.5).
fn time(d: &Der) -> Option<i64> {
    let s = std::str::from_utf8(d.body).ok()?;
    let (y, rest) = match d.tag {
        0x17 => {
            let yy: i64 = s.get(0..2)?.parse().ok()?;
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, s.get(2..)?)
        }
        0x18 => (s.get(0..4)?.parse().ok()?, s.get(4..)?),
        _ => return None,
    };
    let n = |a: usize| -> Option<i64> { rest.get(a..a + 2)?.parse().ok() };
    let (mo, da, h, mi, se) = (n(0)?, n(2)?, n(4)?, n(6)?, n(8)?);
    // days from civil (H. Hinnant)
    let (yy, m) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let doy = (153 * m + 2) / 5 + da - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86400 + h * 3600 + mi * 60 + se)
}

/// A server's or a root's public key.
#[derive(Debug, Clone)]
pub enum Key {
    Rsa(PublicKey),
    P256(Vec<u8>),
    P384(Vec<u8>),
    Ed25519([u8; 32]),
}

/// How a certificate is signed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SigAlg {
    RsaPkcs1(Hash),
    RsaPss(Hash),
    Ecdsa(Hash),
    Ed25519,
}

#[derive(Debug, Clone)]
pub struct Cert {
    pub der: Vec<u8>,
    tbs: (usize, usize),
    issuer: (usize, usize),
    subject: (usize, usize),
    pub not_before: i64,
    pub not_after: i64,
    pub key: Key,
    pub sig_alg: SigAlg,
    pub signature: Vec<u8>,
    pub is_ca: bool,
    pub dns_names: Vec<String>,
}

fn pss_hash(params: &[u8]) -> Hash {
    // RSASSA-PSS-params: [0] hashAlgorithm; SHA-1 by default, which is not accepted - the common
    // profiles all name SHA-256 or longer
    for it in items(params) {
        if it.tag == 0xa0 {
            if let Some((alg, _)) = der(it.body) {
                if let Some(o) = items(alg.body).first() {
                    return match oid(o.body).as_str() {
                        "2.16.840.1.101.3.4.2.2" => Hash::Sha384,
                        "2.16.840.1.101.3.4.2.3" => Hash::Sha512,
                        _ => Hash::Sha256,
                    };
                }
            }
        }
    }
    Hash::Sha256
}

fn sig_alg(alg: &Der) -> Option<SigAlg> {
    let parts = items(alg.body);
    let o = oid(parts.first()?.body);
    Some(match o.as_str() {
        "1.2.840.113549.1.1.11" => SigAlg::RsaPkcs1(Hash::Sha256),
        "1.2.840.113549.1.1.12" => SigAlg::RsaPkcs1(Hash::Sha384),
        "1.2.840.113549.1.1.13" => SigAlg::RsaPkcs1(Hash::Sha512),
        "1.2.840.113549.1.1.10" => SigAlg::RsaPss(parts.get(1).map(|p| pss_hash(p.body)).unwrap_or(Hash::Sha256)),
        "1.2.840.10045.4.3.2" => SigAlg::Ecdsa(Hash::Sha256),
        "1.2.840.10045.4.3.3" => SigAlg::Ecdsa(Hash::Sha384),
        "1.2.840.10045.4.3.4" => SigAlg::Ecdsa(Hash::Sha512),
        "1.3.101.112" => SigAlg::Ed25519,
        _ => return None,
    })
}

fn key(spki: &Der) -> Option<Key> {
    let parts = items(spki.body);
    let alg = items(parts.first()?.body);
    let bits = parts.get(1)?;
    let bytes = bits.body.get(1..)?; // the unused-bits count first
    match oid(alg.first()?.body).as_str() {
        "1.2.840.113549.1.1.1" => {
            let (seq, _) = der(bytes)?;
            let nums = items(seq.body);
            Some(Key::Rsa(PublicKey { n: nums.first()?.body.to_vec(), e: nums.get(1)?.body.to_vec() }))
        }
        "1.2.840.10045.2.1" => match oid(alg.get(1)?.body).as_str() {
            "1.2.840.10045.3.1.7" => Some(Key::P256(bytes.to_vec())),
            "1.3.132.0.34" => Some(Key::P384(bytes.to_vec())),
            _ => None,
        },
        "1.3.101.112" => Some(Key::Ed25519(bytes.try_into().ok()?)),
        _ => None,
    }
}

fn span(outer: &[u8], inner: &[u8]) -> (usize, usize) {
    let start = inner.as_ptr() as usize - outer.as_ptr() as usize;
    (start, start + inner.len())
}

impl Cert {
    pub fn parse(der_bytes: &[u8]) -> Option<Cert> {
        let (top, _) = der(der_bytes)?;
        let parts = items(top.body);
        let (tbs, alg, sig) = (parts.first()?, parts.get(1)?, parts.get(2)?);
        let mut f = items(tbs.body);
        if f.first()?.tag == 0xa0 {
            f.remove(0);
        }
        // serial, signature, issuer, validity, subject, spki, [extensions]
        let issuer = f.get(2)?;
        let validity = items(f.get(3)?.body);
        let subject = f.get(4)?;
        let spki = f.get(5)?;
        let mut is_ca = false;
        let mut dns_names = Vec::new();
        for x in f.iter().skip(6).filter(|x| x.tag == 0xa3) {
            let (exts, _) = der(x.body)?;
            for e in items(exts.body) {
                let ep = items(e.body);
                let id = oid(ep.first()?.body);
                let val = ep.last()?.body;
                match id.as_str() {
                    "2.5.29.19" => {
                        if let Some((seq, _)) = der(val) {
                            is_ca = items(seq.body).first().is_some_and(|b| b.tag == 0x01 && b.body.first().is_some_and(|&v| v != 0));
                        }
                    }
                    "2.5.29.17" => {
                        if let Some((seq, _)) = der(val) {
                            for n in items(seq.body) {
                                if n.tag == 0x82 {
                                    dns_names.push(String::from_utf8_lossy(n.body).to_ascii_lowercase());
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let owned = der_bytes[..top.raw.len()].to_vec();
        let base = &der_bytes[..top.raw.len()];
        Some(Cert {
            tbs: span(base, tbs.raw),
            issuer: span(base, issuer.raw),
            subject: span(base, subject.raw),
            not_before: time(validity.first()?)?,
            not_after: time(validity.get(1)?)?,
            key: key(spki)?,
            sig_alg: sig_alg(alg)?,
            signature: sig.body.get(1..)?.to_vec(),
            is_ca,
            dns_names,
            der: owned,
        })
    }

    pub fn issuer(&self) -> &[u8] {
        &self.der[self.issuer.0..self.issuer.1]
    }

    pub fn subject(&self) -> &[u8] {
        &self.der[self.subject.0..self.subject.1]
    }

    /// Whether `issuer`'s key signed this certificate.
    pub fn signed_by(&self, issuer: &Cert) -> bool {
        verify(&issuer.key, self.sig_alg, &self.der[self.tbs.0..self.tbs.1], &self.signature)
    }

    /// The server's name against the certificate's DNS names.
    pub fn names(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.dns_names.iter().any(|n| {
            if let Some(rest) = n.strip_prefix("*.") {
                host.split_once('.').is_some_and(|(first, tail)| !first.is_empty() && tail == rest)
            } else {
                *n == host
            }
        })
    }
}

/// A signature over `msg` with `key`, by `alg`.
pub fn verify(key: &Key, alg: SigAlg, msg: &[u8], sig: &[u8]) -> bool {
    match (key, alg) {
        (Key::Rsa(k), SigAlg::RsaPkcs1(h)) => k.verify_pkcs1(h, msg, sig),
        (Key::Rsa(k), SigAlg::RsaPss(h)) => k.verify_pss(h, msg, sig),
        (Key::P256(q), SigAlg::Ecdsa(h)) => der_signature(sig).is_some_and(|(r, s)| Curve::p256().verify(q, &h.digest(msg), &r, &s)),
        (Key::P384(q), SigAlg::Ecdsa(h)) => der_signature(sig).is_some_and(|(r, s)| Curve::p384().verify(q, &h.digest(msg), &r, &s)),
        (Key::Ed25519(k), SigAlg::Ed25519) => sig.try_into().is_ok_and(|s: [u8; 64]| phai_crypto::ed25519::verify(k, msg, &s)),
        _ => false,
    }
}

/// Base64 (RFC 4648 4), ignoring white space.
pub fn base64(s: &str) -> Vec<u8> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        if let Some(v) = val(c) {
            acc = (acc << 6) | v;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((acc >> bits) as u8);
            }
        }
    }
    out
}

/// Every CERTIFICATE in a PEM text.
pub fn pem_certificates(text: &str) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(a) = rest.find("-----BEGIN CERTIFICATE-----") {
        let body = &rest[a + 27..];
        let Some(b) = body.find("-----END CERTIFICATE-----") else { break };
        out.push(base64(&body[..b]));
        rest = &body[b..];
    }
    out
}

/// What is wrong with a server's certificates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    NoCertificate,
    Unreadable(usize),
    WrongName,
    Expired,
    NotYetValid,
    /// No chain to a trusted root.
    Untrusted,
}

/// Checks `chain` (the server's certificates, its own first) for `host` at `now` against `roots`:
/// the server's certificate, and the index of the root the chain ends at.
pub fn check_chain(chain: &[Vec<u8>], host: &str, roots: &[Cert], now: i64) -> Result<(Cert, usize), Problem> {
    let first = chain.first().ok_or(Problem::NoCertificate)?;
    let leaf = Cert::parse(first).ok_or(Problem::Unreadable(0))?;
    if host.parse::<std::net::IpAddr>().is_err() && !leaf.names(host) {
        return Err(Problem::WrongName);
    }
    let mut others = Vec::new();
    for (i, c) in chain.iter().enumerate().skip(1) {
        others.push(Cert::parse(c).ok_or(Problem::Unreadable(i))?);
    }
    let mut cur = leaf.clone();
    for _ in 0..8 {
        if now > cur.not_after {
            return Err(Problem::Expired);
        }
        if now < cur.not_before {
            return Err(Problem::NotYetValid);
        }
        if let Some(i) = roots.iter().position(|r| r.der == cur.der) {
            return Ok((leaf, i));
        }
        if let Some(i) = roots.iter().position(|r| r.subject() == cur.issuer() && cur.signed_by(r)) {
            return Ok((leaf, i));
        }
        match others.iter().find(|o| o.is_ca && o.subject() == cur.issuer() && cur.signed_by(o)) {
            Some(next) => cur = next.clone(),
            None => return Err(Problem::Untrusted),
        }
    }
    Err(Problem::Untrusted)
}

/// The roots this machine trusts (Alpine's ca-certificates bundle).
pub fn system_roots() -> Vec<Cert> {
    for p in ["/etc/ssl/certs/ca-certificates.crt", "/etc/ssl/cert.pem"] {
        if let Ok(t) = std::fs::read_to_string(p) {
            return pem_certificates(&t).iter().filter_map(|d| Cert::parse(d)).collect();
        }
    }
    vec![]
}
