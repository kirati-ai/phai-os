//! Certificates: DER (ITU-T X.690) and X.509 (RFC 5280) as far as checking a server needs - the
//! signed part, issuer and subject, validity, the public key (RSA, P-256, P-384, Ed25519), basic
//! constraints and subject alternative names; a chain from the server's certificate up to a root
//! this machine trusts; the server's name against the certificate (RFC 6125 6.4, one-label
//! wildcards), an address against its iPAddress names (RFC 6125 6.2.1, RFC 5280 4.2.1.6). Roots
//! come as PEM (RFC 7468), Alpine's /etc/ssl/certs/ca-certificates.crt.
//!
//! What RFC 5280 6.1 asks of a path, as far as a server's certificate goes (the audit of
//! 2026-12-10, CRITICAL-02): an extension marked critical that is not understood here refuses the
//! certificate (4.2); a CA signs only with keyCertSign when it says its key usage (4.2.1.3), and
//! no more CAs below it than its pathLenConstraint (4.2.1.9); an extended key usage, where there
//! is one, includes serverAuth (4.2.1.12); and the dNSName and iPAddress name constraints of every
//! CA above are kept (4.2.1.10; other kinds of names do not appear in a server's certificate here,
//! which is checked by its subject alternative names alone).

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
    /// RSASSA-PSS as TLS 1.3 signs (RFC 8446 4.2.3): MGF1 with the same hash, the salt as long as it.
    RsaPss(Hash),
    /// RSASSA-PSS with the parameters a certificate names (RFC 4055 3.1): the hash, MGF1's hash,
    /// the salt's length.
    RsaPssWith(Hash, Hash, u16),
    Ecdsa(Hash),
    Ed25519,
    /// An algorithm this reader does not verify (SHA-1, MD5, P-521...): the certificate is read (a
    /// root's own signature is never checked, RFC 5280 6.1.1 d), but nothing signed so is proven.
    Unsupported,
}

#[derive(Debug, Clone)]
pub struct Cert {
    pub der: Vec<u8>,
    /// serialNumber's contents (RFC 5280 4.1.2.2), as a CRL names it.
    pub serial: Vec<u8>,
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
    /// iPAddress names (RFC 5280 4.2.1.6: 4 bytes for IPv4, 16 for IPv6).
    pub ip_addrs: Vec<std::net::IpAddr>,
    /// basicConstraints' pathLenConstraint: at most this many CAs below this one.
    pub path_len: Option<u32>,
    /// keyUsage's keyCertSign, when the certificate says its key usage.
    pub cert_sign: Option<bool>,
    /// extKeyUsage's purposes (dotted), when the certificate has them.
    pub ext_key_usage: Option<Vec<String>>,
    /// nameConstraints (4.2.1.10), as far as dNSName and iPAddress go.
    pub constraints: Option<Constraints>,
    /// An extension marked critical that this reader does not understand (4.2: such a
    /// certificate must be refused).
    pub unknown_critical: Option<String>,
    /// Where to ask whether it was revoked: OCSP responders (authorityInfoAccess, 4.2.2.1) and
    /// CRLs (cRLDistributionPoints, 4.2.1.13), as URIs.
    pub ocsp: Vec<String>,
    pub crl: Vec<String>,
    /// subjectPublicKey's bits (without the unused-bits count): OCSP's CertID hashes them.
    spki_bits: (usize, usize),
}

/// A CA's name constraints: the names below it must be within a permitted subtree of their kind
/// (when there is one of that kind) and in no excluded one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Constraints {
    pub permitted_dns: Vec<String>,
    pub excluded_dns: Vec<String>,
    /// An address and its mask, both 4 or both 16 bytes.
    pub permitted_ip: Vec<(Vec<u8>, Vec<u8>)>,
    pub excluded_ip: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Constraints {
    fn parse(val: &[u8]) -> Option<Constraints> {
        let (seq, _) = der(val)?;
        let mut c = Constraints::default();
        for part in items(seq.body) {
            let permitted = match part.tag {
                0xa0 => true,
                0xa1 => false,
                _ => return None,
            };
            for sub in items(part.body) {
                let (base, _) = der(sub.body)?;
                match base.tag {
                    0x82 => {
                        let n = std::str::from_utf8(base.body).ok()?.to_ascii_lowercase();
                        if permitted { c.permitted_dns.push(n) } else { c.excluded_dns.push(n) }
                    }
                    0x87 if base.body.len() == 8 || base.body.len() == 32 => {
                        let half = base.body.len() / 2;
                        let am = (base.body[..half].to_vec(), base.body[half..].to_vec());
                        if permitted { c.permitted_ip.push(am) } else { c.excluded_ip.push(am) }
                    }
                    0x87 => return None,
                    // directoryName, rfc822Name, URI...: not names a server's certificate is
                    // checked by here
                    _ => {}
                }
            }
        }
        Some(c)
    }

    /// Whether a DNS name is within `base` (4.2.1.10: "example.com" is it and every name under
    /// it; ".example.com" only the names under it; "" all).
    fn dns_within(name: &str, base: &str) -> bool {
        let name = name.trim_end_matches('.');
        let base = base.trim_end_matches('.');
        if base.is_empty() {
            return true;
        }
        if let Some(sub) = base.strip_prefix('.') {
            return name.len() > sub.len() && name.ends_with(sub) && name.as_bytes()[name.len() - sub.len() - 1] == b'.';
        }
        name == base || (name.len() > base.len() && name.ends_with(base) && name.as_bytes()[name.len() - base.len() - 1] == b'.')
    }

    fn ip_within(ip: &[u8], (addr, mask): &(Vec<u8>, Vec<u8>)) -> bool {
        ip.len() == addr.len() && ip.iter().zip(addr).zip(mask).all(|((i, a), m)| i & m == a & m)
    }

    /// Whether `dns` and `ips` (a certificate's names, and the name asked for) are all allowed.
    pub fn allow(&self, dns: &[String], ips: &[std::net::IpAddr]) -> bool {
        for n in dns {
            // a wildcard's names are under its base: "*.a.com" is checked as a name under a.com
            let n = n.strip_prefix("*.").map(|rest| format!("x.{rest}")).unwrap_or_else(|| n.clone());
            if self.excluded_dns.iter().any(|b| Self::dns_within(&n, b)) {
                return false;
            }
            if !self.permitted_dns.is_empty() && !self.permitted_dns.iter().any(|b| Self::dns_within(&n, b)) {
                return false;
            }
        }
        for ip in ips {
            let b = ip_bytes(ip);
            if self.excluded_ip.iter().any(|r| Self::ip_within(&b, r)) {
                return false;
            }
            let same_kind: Vec<_> = self.permitted_ip.iter().filter(|(a, _)| a.len() == b.len()).collect();
            if !same_kind.is_empty() && !same_kind.iter().any(|r| Self::ip_within(&b, r)) {
                return false;
            }
        }
        true
    }
}

fn ip_bytes(ip: &std::net::IpAddr) -> Vec<u8> {
    match ip {
        std::net::IpAddr::V4(v) => v.octets().to_vec(),
        std::net::IpAddr::V6(v) => v.octets().to_vec(),
    }
}

/// The extensions this reader understands, and so may be critical (RFC 5280 4.2.1).
const UNDERSTOOD: [&str; 7] = [
    "2.5.29.19", // basicConstraints
    "2.5.29.15", // keyUsage
    "2.5.29.17", // subjectAltName
    "2.5.29.37", // extKeyUsage
    "2.5.29.30", // nameConstraints
    "2.5.29.14", // subjectKeyIdentifier (never critical; read as nothing to check)
    "2.5.29.35", // authorityKeyIdentifier (the same)
];
/// serverAuth and anyExtendedKeyUsage (4.2.1.12).
const SERVER_AUTH: &str = "1.3.6.1.5.5.7.3.1";
const ANY_EKU: &str = "2.5.29.37.0";

/// A hash's AlgorithmIdentifier: SHA-256, -384 or -512 (their parameters NULL or absent, RFC 5754 2).
fn hash_alg(alg: &[u8]) -> Option<Hash> {
    let parts = items(alg);
    if parts.len() > 2 || parts.get(1).is_some_and(|p| p.tag != 0x05 || !p.body.is_empty()) {
        return None;
    }
    match oid(parts.first()?.body).as_str() {
        "2.16.840.1.101.3.4.2.1" => Some(Hash::Sha256),
        "2.16.840.1.101.3.4.2.2" => Some(Hash::Sha384),
        "2.16.840.1.101.3.4.2.3" => Some(Hash::Sha512),
        _ => None,
    }
}

/// RSASSA-PSS-params (RFC 4055 3.1): [0] hashAlgorithm, [1] maskGenAlgorithm (MGF1 and its hash),
/// [2] saltLength, [3] trailerField (1 only). An absent field takes its default: SHA-1 for the
/// hashes, which is refused (None) as every SHA-1 signature is, 20 for the salt.
fn pss_params(params: Option<&Der>) -> Option<SigAlg> {
    let params = params?;
    if params.tag != 0x30 {
        return None;
    }
    let (mut hash, mut mgf, mut salt) = (None, None, 20u16);
    let mut last = None;
    for it in items(params.body) {
        // each field at most once, in order (DER)
        if last.is_some_and(|l| it.tag <= l) {
            return None;
        }
        last = Some(it.tag);
        let (inner, rest) = der(it.body)?;
        if !rest.is_empty() {
            return None;
        }
        match it.tag {
            0xa0 => hash = Some(hash_alg(inner.body)?),
            0xa1 => {
                let p = items(inner.body);
                if p.len() != 2 || oid(p[0].body) != "1.2.840.113549.1.1.8" || p[1].tag != 0x30 {
                    return None;
                }
                mgf = Some(hash_alg(p[1].body)?);
            }
            0xa2 => {
                if inner.tag != 0x02 || inner.body.is_empty() || inner.body.len() > 2 || inner.body[0] & 0x80 != 0 {
                    return None;
                }
                salt = inner.body.iter().fold(0u16, |a, &b| a << 8 | b as u16);
            }
            0xa3 => {
                if inner.tag != 0x02 || inner.body != [1] {
                    return None;
                }
            }
            _ => return None,
        }
    }
    let (h, m) = (hash?, mgf?);
    Some(if m == h && salt as usize == h.digest(&[]).len() { SigAlg::RsaPss(h) } else { SigAlg::RsaPssWith(h, m, salt) })
}

fn sig_alg(alg: &Der) -> Option<SigAlg> {
    let parts = items(alg.body);
    let o = oid(parts.first()?.body);
    Some(match o.as_str() {
        "1.2.840.113549.1.1.11" => SigAlg::RsaPkcs1(Hash::Sha256),
        "1.2.840.113549.1.1.12" => SigAlg::RsaPkcs1(Hash::Sha384),
        "1.2.840.113549.1.1.13" => SigAlg::RsaPkcs1(Hash::Sha512),
        "1.2.840.113549.1.1.10" => pss_params(parts.get(1))?,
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
        let mut ip_addrs = Vec::new();
        let (mut path_len, mut cert_sign, mut ext_key_usage, mut constraints, mut unknown_critical) = (None, None, None, None, None);
        let (mut ocsp, mut crl) = (Vec::new(), Vec::new());
        for x in f.iter().skip(6).filter(|x| x.tag == 0xa3) {
            let (exts, _) = der(x.body)?;
            for e in items(exts.body) {
                // Extension ::= SEQUENCE { extnID, critical BOOLEAN DEFAULT FALSE, extnValue }
                let ep = items(e.body);
                let id = oid(ep.first()?.body);
                let val = ep.last()?.body;
                let critical = ep.len() == 3 && ep[1].tag == 0x01 && ep[1].body.first().is_some_and(|&v| v != 0);
                if critical && !UNDERSTOOD.contains(&id.as_str()) {
                    unknown_critical.get_or_insert(id.clone());
                }
                match id.as_str() {
                    "2.5.29.19" => {
                        if let Some((seq, _)) = der(val) {
                            let bc = items(seq.body);
                            is_ca = bc.first().is_some_and(|b| b.tag == 0x01 && b.body.first().is_some_and(|&v| v != 0));
                            // pathLenConstraint: a small INTEGER after cA
                            if let Some(n) = bc.iter().find(|b| b.tag == 0x02) {
                                path_len = Some(if n.body.len() > 4 { u32::MAX } else { n.body.iter().fold(0u32, |a, &b| (a << 8) | b as u32) });
                            }
                        }
                    }
                    "2.5.29.15" => {
                        // a BIT STRING: the unused-bits count, then bit 0 first; keyCertSign is bit 5
                        let (bits, _) = der(val)?;
                        cert_sign = Some(bits.body.get(1).is_some_and(|b| b & 0x04 != 0));
                    }
                    "2.5.29.37" => {
                        let (seq, _) = der(val)?;
                        ext_key_usage = Some(items(seq.body).iter().filter(|o| o.tag == 0x06).map(|o| oid(o.body)).collect());
                    }
                    "2.5.29.30" => constraints = Some(Constraints::parse(val)?),
                    "1.3.6.1.5.5.7.1.1" => {
                        // AccessDescription { accessMethod, accessLocation }: id-ad-ocsp's URIs
                        if let Some((seq, _)) = der(val) {
                            for ad in items(seq.body) {
                                let a = items(ad.body);
                                if a.len() == 2 && oid(a[0].body) == "1.3.6.1.5.5.7.48.1" && a[1].tag == 0x86 {
                                    ocsp.push(String::from_utf8_lossy(a[1].body).into_owned());
                                }
                            }
                        }
                    }
                    "2.5.29.31" => uris(val, 0, &mut crl),
                    "2.5.29.17" => {
                        if let Some((seq, _)) = der(val) {
                            for n in items(seq.body) {
                                match n.tag {
                                    0x82 => dns_names.push(String::from_utf8_lossy(n.body).to_ascii_lowercase()),
                                    0x87 => match n.body.len() {
                                        4 => ip_addrs.push(std::net::IpAddr::from(<[u8; 4]>::try_from(n.body).ok()?)),
                                        16 => ip_addrs.push(std::net::IpAddr::from(<[u8; 16]>::try_from(n.body).ok()?)),
                                        _ => return None,
                                    },
                                    _ => {}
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
        let bits = items(spki.body).get(1).filter(|b| b.tag == 0x03 && !b.body.is_empty()).map(|b| b.body)?;
        Some(Cert {
            ocsp,
            crl,
            spki_bits: span(base, &bits[1..]),
            tbs: span(base, tbs.raw),
            issuer: span(base, issuer.raw),
            subject: span(base, subject.raw),
            not_before: time(validity.first()?)?,
            not_after: time(validity.get(1)?)?,
            key: key(spki)?,
            sig_alg: sig_alg(alg).unwrap_or(SigAlg::Unsupported),
            signature: sig.body.get(1..)?.to_vec(),
            serial: f.first()?.body.to_vec(),
            is_ca,
            dns_names,
            ip_addrs,
            path_len,
            cert_sign,
            ext_key_usage,
            constraints,
            unknown_critical,
            der: owned,
        })
    }

    pub fn issuer(&self) -> &[u8] {
        &self.der[self.issuer.0..self.issuer.1]
    }

    pub fn subject(&self) -> &[u8] {
        &self.der[self.subject.0..self.subject.1]
    }

    /// subjectPublicKey's bits (OCSP's CertID hashes the issuer's, RFC 6960 4.1.1).
    pub fn key_bits(&self) -> &[u8] {
        &self.der[self.spki_bits.0..self.spki_bits.1]
    }

    /// The subject's commonName, or its first DNS name, for people to read.
    pub fn name(&self) -> String {
        common_name(self.subject()).or_else(|| self.dns_names.first().cloned()).unwrap_or_else(|| "?".into())
    }

    /// The issuer's commonName.
    pub fn issuer_name(&self) -> String {
        common_name(self.issuer()).unwrap_or_else(|| "?".into())
    }

    /// Whether `issuer`'s key signed this certificate.
    pub fn signed_by(&self, issuer: &Cert) -> bool {
        verify(&issuer.key, self.sig_alg, &self.der[self.tbs.0..self.tbs.1], &self.signature)
    }

    /// The name asked for against the certificate: an address (`192.168.1.1`, `::1`, `[::1]`)
    /// against its iPAddress names only, any other name against its DNS names
    /// (RFC 6125 6.2.1 and 6.4; an address is never taken as a DNS name, nor skipped).
    pub fn matches(&self, host: &str) -> bool {
        let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
        match bare.parse::<std::net::IpAddr>() {
            Ok(ip) => self.ip_addrs.iter().any(|a| *a == ip || a.to_canonical() == ip.to_canonical()),
            Err(_) => self.names(host),
        }
    }

    /// Whether a CA's key may sign the certificates under it, `below` CAs being between it and
    /// the server's certificate, for a server (RFC 5280 4.2.1.3, 4.2.1.9, 4.2.1.12).
    fn may_sign(&self, below: u32) -> Result<(), &'static str> {
        if !self.is_ca {
            return Err("not a CA");
        }
        if self.unknown_critical.is_some() {
            return Err("a critical extension not understood");
        }
        if self.cert_sign == Some(false) {
            return Err("a CA without keyCertSign");
        }
        if self.path_len.is_some_and(|n| below > n) {
            return Err("more CAs below than its pathLenConstraint");
        }
        if !self.for_servers() {
            return Err("not for servers (extKeyUsage)");
        }
        Ok(())
    }

    /// An extKeyUsage, where there is one, with serverAuth or any purpose.
    /// May authenticate a client (extKeyUsage clientAuth, RFC 5280 4.2.1.12), when it says.
    pub fn for_clients(&self) -> bool {
        self.ext_key_usage.as_ref().is_none_or(|u| u.iter().any(|o| o == "1.3.6.1.5.5.7.3.2" || o == ANY_EKU))
    }

    fn for_servers(&self) -> bool {
        self.ext_key_usage.as_ref().is_none_or(|u| u.iter().any(|o| o == SERVER_AUTH || o == ANY_EKU))
    }

    /// The server's name against the certificate's DNS names.
    pub fn names(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.dns_names.iter().any(|n| name_matches(n, &host))
    }
}

/// Whether a certificate's DNS name (`*.example.com` allowed) matches `host` (both lower case):
/// a `*` only as the whole leftmost label, standing for one label, and never over a suffix of one
/// label (`*.com`) (RFC 6125 6.4.3).
pub fn name_matches(pattern: &str, host: &str) -> bool {
    if pattern.is_empty() || host.is_empty() {
        return false;
    }
    match pattern.strip_prefix("*.") {
        Some(rest) => {
            let Some((first, tail)) = host.split_once('.') else { return false };
            !first.is_empty() && tail == rest && rest.contains('.') && !rest.contains('*')
        }
        None => !pattern.contains('*') && pattern == host,
    }
}

/// Every URI (GeneralName [6]) inside a DER value, however deep (cRLDistributionPoints' fullName),
/// at most 16 of them and 8 levels down.
fn uris(b: &[u8], depth: u8, out: &mut Vec<String>) {
    if depth > 8 {
        return;
    }
    let mut rest = b;
    while let Some((d, more)) = der(rest) {
        if d.tag == 0x86 && out.len() < 16 {
            out.push(String::from_utf8_lossy(d.body).into_owned());
        } else if d.tag & 0x20 != 0 {
            uris(d.body, depth + 1, out);
        }
        rest = more;
    }
}

/// A Name's commonName (2.5.4.3), when it has one.
fn common_name(name: &[u8]) -> Option<String> {
    let (n, _) = der(name)?;
    for rdn in items(n.body) {
        for atv in items(rdn.body) {
            let a = items(atv.body);
            if a.len() == 2 && oid(a[0].body) == "2.5.4.3" {
                return Some(String::from_utf8_lossy(a[1].body).into_owned());
            }
        }
    }
    None
}

/// A signature by the AlgorithmIdentifier whose contents are `alg_body` (as an OCSP answer or a
/// CRL names it): the same algorithms and parameters a certificate may use.
pub fn verify_by(alg_body: &[u8], key: &Key, msg: &[u8], sig: &[u8]) -> bool {
    let d = Der { tag: 0x30, raw: alg_body, body: alg_body };
    sig_alg(&d).is_some_and(|a| verify(key, a, msg, sig))
}

/// A signature over `msg` with `key`, by `alg`.
pub fn verify(key: &Key, alg: SigAlg, msg: &[u8], sig: &[u8]) -> bool {
    match (key, alg) {
        (Key::Rsa(k), SigAlg::RsaPkcs1(h)) => k.verify_pkcs1(h, msg, sig),
        (Key::Rsa(k), SigAlg::RsaPss(h)) => k.verify_pss(h, msg, sig),
        (Key::Rsa(k), SigAlg::RsaPssWith(h, m, s)) => k.verify_pss_with(h, m, s as usize, msg, sig),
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
    /// A certificate of the chain may not be used so (RFC 5280: a critical extension not
    /// understood, a CA without keyCertSign or past its pathLenConstraint, not for servers, a name
    /// outside a CA's constraints).
    NotAllowed(&'static str),
    /// Revoked: on the CA's revocation list (บร4), or so by OCSP.
    Revoked,
    /// Whether it was revoked could not be learnt, and the caller asked to refuse then
    /// (`Revocation::Hard`).
    RevocationUnknown,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Problem::NoCertificate => write!(f, "เครื่องปลายทางไม่ส่งใบรับรองมา / no certificate was sent"),
            Problem::Unreadable(i) => write!(f, "อ่านใบรับรองใบที่ {} ไม่ได้ / certificate {} unreadable", i + 1, i + 1),
            Problem::WrongName => write!(f, "ใบรับรองไม่ใช่ของชื่อที่ขอ / the certificate is not for this name"),
            Problem::Expired => write!(f, "ใบรับรองหมดอายุแล้ว / a certificate has expired"),
            Problem::NotYetValid => write!(f, "ใบรับรองยังไม่ถึงเวลาใช้ / a certificate is not valid yet"),
            Problem::Untrusted => write!(f, "ไม่รู้จักผู้ออกใบรับรองในรากของเครื่องนี้ หรือลายเซ็นไม่ถูก / no chain to a trusted root"),
            Problem::NotAllowed(why) => write!(f, "ใบรับรองในสายนี้ใช้อย่างนี้ไม่ได้ / not allowed: {why}"),
            Problem::Revoked => write!(f, "ใบรับรองถูกเพิกถอนแล้ว / the certificate was revoked"),
            Problem::RevocationUnknown => write!(f, "ตรวจไม่ได้ว่าใบรับรองถูกเพิกถอนหรือไม่ / whether the certificate was revoked could not be checked"),
        }
    }
}

/// Checks `chain` (the server's certificates, its own first) for `host` at `now` against `roots`:
/// the server's certificate, and the index of the root the chain ends at.
pub fn check_chain(chain: &[Vec<u8>], host: &str, roots: &[Cert], now: i64) -> Result<(Cert, usize), Problem> {
    let path = check_path(chain, host, roots, now)?;
    let root = path.last().expect("a path ends at a root");
    let i = roots.iter().position(|r| r.der == root.der).expect("the root is one of the roots");
    Ok((path[0].clone(), i))
}

/// As check_chain, the path proven: the server's certificate, each CA above it, the root (the
/// server's certificate alone when it is itself a root). Revocation asks about path[0] of path[1].
pub fn check_path(chain: &[Vec<u8>], host: &str, roots: &[Cert], now: i64) -> Result<Vec<Cert>, Problem> {
    let first = chain.first().ok_or(Problem::NoCertificate)?;
    let leaf = Cert::parse(first).ok_or(Problem::Unreadable(0))?;
    // an address is checked against the certificate's addresses, never skipped (CRITICAL-02)
    if !leaf.matches(host) {
        return Err(Problem::WrongName);
    }
    if leaf.unknown_critical.is_some() {
        return Err(Problem::NotAllowed("a critical extension not understood"));
    }
    if !leaf.for_servers() {
        return Err(Problem::NotAllowed("not for servers (extKeyUsage)"));
    }
    // the names every CA above must allow: the certificate's, and the one asked for
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
    let (mut dns, mut ips) = (leaf.dns_names.clone(), leaf.ip_addrs.clone());
    match bare.parse::<std::net::IpAddr>() {
        Ok(ip) => ips.push(ip),
        Err(_) => dns.push(host.trim_end_matches('.').to_ascii_lowercase()),
    }
    let mut others = Vec::new();
    for (i, c) in chain.iter().enumerate().skip(1) {
        others.push(Cert::parse(c).ok_or(Problem::Unreadable(i))?);
    }
    let mut cur = leaf.clone();
    let mut path = vec![leaf.clone()];
    // CAs between the one at hand and the server's certificate
    let mut below = 0u32;
    for _ in 0..8 {
        if now > cur.not_after {
            return Err(Problem::Expired);
        }
        if now < cur.not_before {
            return Err(Problem::NotYetValid);
        }
        if roots.iter().any(|r| r.der == cur.der) {
            return Ok(path);
        }
        if let Some(i) = roots.iter().position(|r| r.subject() == cur.issuer() && cur.signed_by(r)) {
            // a root is trusted as it is; its own name constraints, if it has them, still hold
            if roots[i].constraints.as_ref().is_some_and(|c| !c.allow(&dns, &ips)) {
                return Err(Problem::NotAllowed("a name outside the CA's constraints"));
            }
            path.push(roots[i].clone());
            return Ok(path);
        }
        match others.iter().find(|o| o.is_ca && o.subject() == cur.issuer() && cur.signed_by(o)) {
            Some(next) => {
                next.may_sign(below).map_err(Problem::NotAllowed)?;
                if next.constraints.as_ref().is_some_and(|c| !c.allow(&dns, &ips)) {
                    return Err(Problem::NotAllowed("a name outside the CA's constraints"));
                }
                below += 1;
                cur = next.clone();
                path.push(cur.clone());
            }
            None => return Err(Problem::Untrusted),
        }
    }
    Err(Problem::Untrusted)
}

/// This machine's own authority (a Phai Server's is the office's; a Desktop's is for its own pages).
pub const OWN_CA: &str = "/etc/phai/tls/ca.der";
/// The office's authority on a Desktop that joined it, taken from its Server over phai-link
/// (blueprint 10.3 บร3); kept apart from the Desktop's own so neither writes over the other.
pub const OFFICE_CA: &str = "/etc/phai/tls/office-ca.der";
/// The office's other authority while it moves to a new one (บร5ข): the new one before it signs,
/// then the old one until it is retired. Trusted beside OFFICE_CA; gone when there is one.
pub const OFFICE_CA_ALSO: &str = "/etc/phai/tls/office-ca-also.der";

/// A Desktop's own certificate from the office (บร4: clientAuth) and its key, made by phaid when it
/// joined; shown to the office's services that ask.
pub const MACHINE_CERT: &str = "/etc/phai/tls/machine.der";
pub const MACHINE_KEY: &str = "/etc/phai/tls/machine.key";

/// This machine's identity for the office's services, when it has one (only root reads the key).
pub fn machine_identity() -> Option<crate::Identity> {
    let der = std::fs::read(MACHINE_CERT).ok()?;
    let key = <[u8; 32]>::try_from(std::fs::read(MACHINE_KEY).ok()?.as_slice()).ok()?;
    Cert::parse(&der)?;
    Some(crate::Identity { chain: vec![der], key })
}

/// The roots a Phai program trusts: the system's, this machine's own authority and the office's.
pub fn office_roots() -> Vec<Cert> {
    let mut r = system_roots();
    for f in [OWN_CA, OFFICE_CA, OFFICE_CA_ALSO] {
        if let Some(c) = std::fs::read(f).ok().and_then(|d| Cert::parse(&d)) {
            if !r.iter().any(|x| x.der == c.der) {
                r.push(c);
            }
        }
    }
    r
}

/// The roots this machine trusts: PHAI_TLS_CA_FILE, Windows' ROOT store, or the system's bundle
/// (Alpine's ca-certificates first; client/roots.rs, read once).
pub fn system_roots() -> Vec<Cert> {
    crate::client::roots::system().to_vec()
}

/// A certificate revocation list (RFC 5280 5): who signed it, when it was made and when the next
/// comes, and the serial numbers it revokes. Only a v2 list with no critical entry or list
/// extension it does not understand is taken (5.2, 5.3: such a list must not be used).
#[derive(Debug, Clone)]
pub struct Crl {
    pub der: Vec<u8>,
    tbs: (usize, usize),
    issuer: (usize, usize),
    pub sig_alg: SigAlg,
    pub signature: Vec<u8>,
    pub this_update: i64,
    pub next_update: Option<i64>,
    /// cRLNumber (5.2.3), when it has one.
    pub number: Option<u64>,
    /// The serial numbers revoked (their INTEGER contents), with when.
    pub revoked: Vec<(Vec<u8>, i64)>,
}

impl Crl {
    pub fn parse(der_bytes: &[u8]) -> Option<Crl> {
        let (top, _) = der(der_bytes)?;
        let parts = items(top.body);
        let (tbs, alg, sig) = (parts.first()?, parts.get(1)?, parts.get(2)?);
        let f = items(tbs.body);
        // version (v2 = 1), signature, issuer, thisUpdate, [nextUpdate], [revoked], [0] extensions
        let mut i = 0;
        if f.first()?.tag == 0x02 {
            i = 1;
        }
        let issuer = f.get(i + 1)?;
        let this_update = time(f.get(i + 2)?)?;
        let mut rest = &f[i + 3..];
        let mut next_update = None;
        if let Some(t) = rest.first().filter(|t| t.tag == 0x17 || t.tag == 0x18) {
            next_update = Some(time(t)?);
            rest = &rest[1..];
        }
        let mut revoked = Vec::new();
        let mut number = None;
        for x in rest {
            match x.tag {
                0x30 => {
                    for r in items(x.body) {
                        let e = items(r.body);
                        let serial = e.first().filter(|d| d.tag == 0x02)?;
                        let when = time(e.get(1)?)?;
                        // crlEntryExtensions: reasonCode and the like are read past; a critical
                        // one (certificateIssuer, for an indirect list) is not ours to take
                        if let Some(exts) = e.get(2) {
                            for ext in items(exts.body) {
                                let ep = items(ext.body);
                                if ep.len() == 3 && ep[1].tag == 0x01 && ep[1].body.first().is_some_and(|&v| v != 0) {
                                    return None;
                                }
                            }
                        }
                        revoked.push((serial.body.to_vec(), when));
                    }
                }
                0xa0 => {
                    let (exts, _) = der(x.body)?;
                    for ext in items(exts.body) {
                        let ep = items(ext.body);
                        let id = oid(ep.first()?.body);
                        let critical = ep.len() == 3 && ep[1].tag == 0x01 && ep[1].body.first().is_some_and(|&v| v != 0);
                        match id.as_str() {
                            "2.5.29.20" => {
                                let (n, _) = der(ep.last()?.body)?;
                                if n.body.len() <= 8 {
                                    number = Some(n.body.iter().fold(0u64, |a, &b| (a << 8) | b as u64));
                                }
                            }
                            "2.5.29.35" => {}
                            _ if critical => return None,
                            _ => {}
                        }
                    }
                }
                _ => return None,
            }
        }
        let base = &der_bytes[..top.raw.len()];
        Some(Crl {
            tbs: span(base, tbs.raw),
            issuer: span(base, issuer.raw),
            sig_alg: sig_alg(alg)?,
            signature: sig.body.get(1..)?.to_vec(),
            this_update,
            next_update,
            number,
            revoked,
            der: base.to_vec(),
        })
    }

    pub fn issuer(&self) -> &[u8] {
        &self.der[self.issuer.0..self.issuer.1]
    }

    /// Made by `ca`: its name and its key's signature.
    pub fn signed_by(&self, ca: &Cert) -> bool {
        self.issuer() == ca.subject() && verify(&ca.key, self.sig_alg, &self.der[self.tbs.0..self.tbs.1], &self.signature)
    }

    /// Whether it revokes `c` (one of its issuer's certificates).
    pub fn revokes(&self, c: &Cert) -> bool {
        c.issuer() == self.issuer() && self.revoked.iter().any(|(s, _)| strip(s) == strip(&c.serial))
    }
}

fn strip(b: &[u8]) -> &[u8] {
    let n = b.iter().take_while(|&&x| x == 0).count();
    &b[n.min(b.len().saturating_sub(1))..]
}

/// Checks a client's certificate (a machine's, บร4) at `now`: issued by one of `roots` directly,
/// for clients, in its dates, within the CA's name constraints, and not revoked by `crl` (which
/// must be that CA's, made by it; a list from elsewhere is a refusal, never a pass). The
/// certificate, and the index of its root.
pub fn check_client(chain: &[Vec<u8>], roots: &[Cert], crl: Option<&Crl>, now: i64) -> Result<(Cert, usize), Problem> {
    let first = chain.first().ok_or(Problem::NoCertificate)?;
    let leaf = Cert::parse(first).ok_or(Problem::Unreadable(0))?;
    if leaf.unknown_critical.is_some() {
        return Err(Problem::NotAllowed("a critical extension not understood"));
    }
    if leaf.is_ca || !leaf.for_clients() {
        return Err(Problem::NotAllowed("not for clients (extKeyUsage)"));
    }
    if now > leaf.not_after {
        return Err(Problem::Expired);
    }
    if now < leaf.not_before {
        return Err(Problem::NotYetValid);
    }
    let i = roots.iter().position(|r| r.subject() == leaf.issuer() && leaf.signed_by(r)).ok_or(Problem::Untrusted)?;
    if roots[i].constraints.as_ref().is_some_and(|c| !c.allow(&leaf.dns_names, &leaf.ip_addrs)) {
        return Err(Problem::NotAllowed("a name outside the CA's constraints"));
    }
    if let Some(l) = crl {
        if !l.signed_by(&roots[i]) {
            return Err(Problem::NotAllowed("a revocation list not made by the CA"));
        }
        if l.revokes(&leaf) {
            return Err(Problem::Revoked);
        }
    }
    Ok((leaf, i))
}

/// A certificate request (PKCS #10, RFC 2986), as a router, a NAS or a camera makes one (บร5): its
/// key (the SubjectPublicKeyInfo as it came, and read), the common name and the names it asks for
/// (subjectAltName in an extensionRequest, PKCS #9), proven by its own signature.
#[derive(Debug, Clone)]
pub struct Request {
    /// The SubjectPublicKeyInfo, DER as in the request (put as it is in the certificate).
    pub spki: Vec<u8>,
    pub key: Key,
    pub common_name: Option<String>,
    pub dns_names: Vec<String>,
    pub ip_addrs: Vec<std::net::IpAddr>,
}

impl Request {
    /// Read and checked: a request whose signature does not verify with its own key is none.
    pub fn parse(der_bytes: &[u8]) -> Option<Request> {
        let (top, _) = der(der_bytes)?;
        let parts = items(top.body);
        let (info, alg, sig) = (parts.first()?, parts.get(1)?, parts.get(2)?);
        let f = items(info.body);
        // version 0, subject, subjectPKInfo, [0] attributes
        if f.first()?.tag != 0x02 || f.first()?.body != [0] {
            return None;
        }
        let subject = f.get(1)?;
        let spki = f.get(2)?;
        let key = key(spki)?;
        let alg = sig_alg(alg)?;
        if !verify(&key, alg, info.raw, sig.body.get(1..)?) {
            return None;
        }
        let mut common_name = None;
        for rdn in items(subject.body) {
            for atv in items(rdn.body) {
                let a = items(atv.body);
                if a.len() == 2 && oid(a[0].body) == "2.5.4.3" {
                    common_name = Some(String::from_utf8_lossy(a[1].body).into_owned());
                }
            }
        }
        let (mut dns_names, mut ip_addrs) = (Vec::new(), Vec::new());
        for attrs in f.iter().skip(3).filter(|x| x.tag == 0xa0) {
            for attr in items(attrs.body) {
                let a = items(attr.body);
                if a.len() != 2 || oid(a.first()?.body) != "1.2.840.113549.1.9.14" {
                    continue;
                }
                for exts in items(a[1].body) {
                    for e in items(exts.body) {
                        let ep = items(e.body);
                        if oid(ep.first()?.body) != "2.5.29.17" {
                            continue;
                        }
                        let (seq, _) = der(ep.last()?.body)?;
                        for n in items(seq.body) {
                            match (n.tag, n.body.len()) {
                                (0x82, _) => dns_names.push(String::from_utf8_lossy(n.body).to_ascii_lowercase()),
                                (0x87, 4) => ip_addrs.push(std::net::IpAddr::from(<[u8; 4]>::try_from(n.body).ok()?)),
                                (0x87, 16) => ip_addrs.push(std::net::IpAddr::from(<[u8; 16]>::try_from(n.body).ok()?)),
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        Some(Request { spki: spki.raw.to_vec(), key, common_name, dns_names, ip_addrs })
    }

    /// From PEM text (`CERTIFICATE REQUEST`, or `NEW CERTIFICATE REQUEST` as older programs write).
    pub fn from_pem(text: &str) -> Option<Request> {
        for label in ["CERTIFICATE REQUEST", "NEW CERTIFICATE REQUEST"] {
            let begin = format!("-----BEGIN {label}-----");
            if let Some(a) = text.find(&begin) {
                let body = &text[a + begin.len()..];
                let b = body.find(&format!("-----END {label}-----"))?;
                return Request::parse(&base64(&body[..b]));
            }
        }
        None
    }
}

#[cfg(test)]
mod pss_tests {
    use super::*;

    /// DER: a tag and its body (short lengths only: enough for these parameters).
    fn t(tag: u8, body: &[u8]) -> Vec<u8> {
        [&[tag, body.len() as u8][..], body].concat()
    }
    fn alg(oid_body: &[u8], null: bool) -> Vec<u8> {
        let mut b = t(0x06, oid_body);
        if null {
            b.extend(t(0x05, &[]));
        }
        t(0x30, &b)
    }
    const SHA256: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];
    const SHA384: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02];
    const SHA1: &[u8] = &[0x2b, 0x0e, 0x03, 0x02, 0x1a];
    const MGF1: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x08];

    fn params(hash: Option<&[u8]>, mgf: Option<&[u8]>, salt: Option<&[u8]>, trailer: Option<u8>) -> Vec<u8> {
        let mut b = Vec::new();
        if let Some(h) = hash {
            b.extend(t(0xa0, &alg(h, true)));
        }
        if let Some(m) = mgf {
            b.extend(t(0xa1, &t(0x30, &[t(0x06, MGF1), alg(m, true)].concat())));
        }
        if let Some(s) = salt {
            b.extend(t(0xa2, &t(0x02, s)));
        }
        if let Some(x) = trailer {
            b.extend(t(0xa3, &t(0x02, &[x])));
        }
        t(0x30, &b)
    }
    fn read(p: &[u8]) -> Option<SigAlg> {
        let (d, rest) = der(p)?;
        assert!(rest.is_empty());
        pss_params(Some(&d))
    }

    #[test]
    fn rfc4055_3_1_the_tls_profile_is_rsa_pss() {
        assert_eq!(read(&params(Some(SHA256), Some(SHA256), Some(&[32]), None)), Some(SigAlg::RsaPss(Hash::Sha256)));
        assert_eq!(read(&params(Some(SHA384), Some(SHA384), Some(&[48]), Some(1))), Some(SigAlg::RsaPss(Hash::Sha384)));
    }

    #[test]
    fn rfc4055_3_1_other_salts_and_mgf_hashes_are_kept() {
        // saltLength absent: 20 (the default), not the hash's length
        assert_eq!(read(&params(Some(SHA256), Some(SHA256), None, None)), Some(SigAlg::RsaPssWith(Hash::Sha256, Hash::Sha256, 20)));
        assert_eq!(read(&params(Some(SHA256), Some(SHA384), Some(&[0]), None)), Some(SigAlg::RsaPssWith(Hash::Sha256, Hash::Sha384, 0)));
        assert_eq!(read(&params(Some(SHA384), Some(SHA384), Some(&[1, 0]), None)), Some(SigAlg::RsaPssWith(Hash::Sha384, Hash::Sha384, 256)));
    }

    #[test]
    fn rfc4055_3_1_sha1_by_default_or_named_is_refused() {
        // no parameters, an empty SEQUENCE (both hashes SHA-1), SHA-1 named, and the hash absent
        assert_eq!(pss_params(None), None);
        assert_eq!(read(&t(0x30, &[])), None);
        assert_eq!(read(&params(Some(SHA1), Some(SHA256), Some(&[32]), None)), None);
        assert_eq!(read(&params(Some(SHA256), Some(SHA1), Some(&[32]), None)), None);
        assert_eq!(read(&params(None, Some(SHA256), Some(&[32]), None)), None);
        assert_eq!(read(&params(Some(SHA256), None, Some(&[32]), None)), None);
    }

    #[test]
    fn rfc4055_3_1_odd_fields_are_refused() {
        // trailerField other than 1, a negative salt, fields out of order or twice, an unknown field
        assert_eq!(read(&params(Some(SHA256), Some(SHA256), Some(&[32]), Some(2))), None);
        assert_eq!(read(&params(Some(SHA256), Some(SHA256), Some(&[0x80]), None)), None);
        let h = t(0xa0, &alg(SHA256, true));
        let m = t(0xa1, &t(0x30, &[t(0x06, MGF1), alg(SHA256, true)].concat()));
        assert_eq!(read(&t(0x30, &[m.clone(), h.clone()].concat())), None);
        assert_eq!(read(&t(0x30, &[h.clone(), h.clone(), m.clone()].concat())), None);
        assert_eq!(read(&t(0x30, &[h.clone(), m.clone(), t(0xa4, &t(0x05, &[]))].concat())), None);
        // a hash with parameters other than NULL
        let odd = t(0xa0, &t(0x30, &[t(0x06, SHA256), t(0x02, &[1])].concat()));
        assert_eq!(read(&t(0x30, &[odd, m].concat())), None);
    }
}

#[cfg(test)]
mod unsupported_tests {
    use super::*;
    use crate::x509::{key_from, make_ca};

    /// Old roots in Windows' store and in Alpine's bundle sign themselves with SHA-1: they must be
    /// read (a root is trusted as it is), and nothing signed with an algorithm not verified here
    /// may pass.
    #[test]
    fn a_certificate_signed_with_an_algorithm_not_verified_is_read_and_proves_nothing() {
        let ca = make_ca("Old Root", key_from([1; 32]), [9; 16], 1_800_000_000).unwrap().der;
        let good = Cert::parse(&ca).unwrap();
        assert!(good.signed_by(&good));
        // ecdsa-with-SHA256 (1.2.840.10045.4.3.2) after the tbs becomes ecdsa-with-SHA224 (...4.3.1)
        let oid = [0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
        let at = ca.windows(oid.len()).rposition(|w| w == oid).unwrap();
        let mut old = ca.clone();
        old[at + oid.len() - 1] = 0x01;
        let c = Cert::parse(&old).expect("read");
        assert_eq!(c.sig_alg, SigAlg::Unsupported);
        assert_eq!(c.name(), "Old Root");
        assert!(!c.signed_by(&good), "a signature by an unsupported algorithm proves nothing");
        assert!(!verify(&good.key, SigAlg::Unsupported, b"x", &[0; 64]));
    }
}
