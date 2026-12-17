//! X.509 certificates (RFC 5280): read, a chain built up to one of the machine's roots, each
//! signature, time and CA mark checked, and the server's name matched (RFC 6125 6.4).

use crate::client::der::{items, take, time, tlv, whole};
use phai_crypto::ecdsa::{self, Curve};
use phai_crypto::rsa::{self, PublicKey};

const RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
const EC: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const P384: &[u8] = &[0x2b, 0x81, 0x04, 0x00, 0x22];
const SAN: &[u8] = &[0x55, 0x1d, 0x11];
const BASIC: &[u8] = &[0x55, 0x1d, 0x13];
const EKU: &[u8] = &[0x55, 0x1d, 0x25];
const SERVER_AUTH: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01];
const ANY_EKU: &[u8] = &[0x55, 0x1d, 0x25, 0x00];
const AIA: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x01, 0x01];
const AIA_OCSP: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x30, 0x01];
const CRL_DP: &[u8] = &[0x55, 0x1d, 0x1f];
pub const OCSP_SIGNING: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x09];
const CN: &[u8] = &[0x55, 0x04, 0x03];
const O: &[u8] = &[0x55, 0x04, 0x0a];

/// A certificate's public key.
#[derive(Clone, Debug)]
pub enum Key {
    Rsa(PublicKey),
    /// 256 or 384 (P-256, P-384) and the point, 04 || x || y.
    Ec(u16, Vec<u8>),
    /// A kind Phai does not check yet (its OID).
    Other(Vec<u8>),
}

/// A certificate as the checks need it.
#[derive(Clone, Debug)]
pub struct Cert {
    pub der: Vec<u8>,
    tbs: Vec<u8>,
    sig_alg: Vec<u8>,
    signature: Vec<u8>,
    /// The issuer's and the subject's Name, DER whole: a chain links them byte for byte.
    pub issuer: Vec<u8>,
    pub subject: Vec<u8>,
    pub not_before: i64,
    pub not_after: i64,
    pub key: Key,
    pub dns: Vec<String>,
    pub ips: Vec<Vec<u8>>,
    /// basicConstraints cA (None when the extension is not there).
    pub ca: Option<bool>,
    /// extKeyUsage's purposes (None when the extension is not there).
    pub eku: Option<Vec<Vec<u8>>>,
    /// The serial number's INTEGER content, as OCSP and CRLs name the certificate.
    pub serial: Vec<u8>,
    /// subjectPublicKey's bits (what OCSP's issuerKeyHash is a hash of).
    pub key_bits: Vec<u8>,
    /// Where to ask whether it was revoked: OCSP responders (authorityInfoAccess) and CRLs
    /// (cRLDistributionPoints), http:// URLs as RFC 5280 4.2.1.13 and 4.2.2.1 give them.
    pub ocsp: Vec<String>,
    pub crl: Vec<String>,
}

impl Cert {
    /// A certificate from its DER, or None when it is not one.
    pub fn parse(der: &[u8]) -> Option<Cert> {
        let (cert, _) = take(der, 0x30)?;
        let (tbs_whole, r) = whole(cert)?;
        let (tbs, _) = take(tbs_whole, 0x30)?;
        let (sig_alg, r) = take(r, 0x30)?;
        let (sig_oid, _) = take(sig_alg, 0x06)?;
        let (bits, _) = take(r, 0x03)?;
        let signature = bits.get(1..)?.to_vec();
        let mut r = tbs;
        if r.first() == Some(&0xa0) {
            r = tlv(r)?.2;
        }
        let (serial, r) = take(r, 0x02)?;
        let (_sig, r) = take(r, 0x30)?;
        let (issuer, r) = whole(r)?;
        let (validity, r) = take(r, 0x30)?;
        let (subject, r) = whole(r)?;
        let (spki, mut r) = take(r, 0x30)?;
        let (from_tag, from, vr) = tlv(validity)?;
        let (to_tag, to, _) = tlv(vr)?;
        let key = spki_key(spki)?;
        let key_bits = take(take(spki, 0x30)?.1, 0x03)?.0.get(1..)?.to_vec();
        let mut c = Cert {
            der: der.to_vec(),
            tbs: tbs_whole.to_vec(),
            sig_alg: sig_oid.to_vec(),
            signature,
            issuer: issuer.to_vec(),
            subject: subject.to_vec(),
            not_before: time(from_tag, from)?,
            not_after: time(to_tag, to)?,
            key,
            dns: Vec::new(),
            ips: Vec::new(),
            ca: None,
            eku: None,
            serial: serial.to_vec(),
            key_bits,
            ocsp: Vec::new(),
            crl: Vec::new(),
        };
        while !r.is_empty() {
            let (t, body, rest) = tlv(r)?;
            if t == 0xa3 {
                let (list, _) = take(body, 0x30)?;
                for (_, e) in items(list)? {
                    let (oid, er) = take(e, 0x06)?;
                    let (mut t2, mut v, mut er2) = tlv(er)?;
                    if t2 == 0x01 {
                        (t2, v, er2) = tlv(er2)?;
                    }
                    let _ = er2;
                    if t2 != 0x04 {
                        continue;
                    }
                    if oid == SAN {
                        let (names, _) = take(v, 0x30)?;
                        for (t, n) in items(names)? {
                            match t {
                                0x82 => c.dns.push(String::from_utf8_lossy(n).to_ascii_lowercase()),
                                0x87 => c.ips.push(n.to_vec()),
                                _ => {}
                            }
                        }
                    } else if oid == BASIC {
                        let (seq, _) = take(v, 0x30)?;
                        c.ca = Some(matches!(tlv(seq), Some((0x01, b, _)) if b.first().is_some_and(|&x| x != 0)));
                    } else if oid == AIA {
                        let (seq, _) = take(v, 0x30)?;
                        for (_, ad) in items(seq)? {
                            let Some((method, loc)) = take(ad, 0x06) else { continue };
                            if method == AIA_OCSP {
                                if let Some((0x86, uri, _)) = tlv(loc) {
                                    c.ocsp.push(String::from_utf8_lossy(uri).into_owned());
                                }
                            }
                        }
                    } else if oid == CRL_DP {
                        uris(v, &mut c.crl);
                    } else if oid == EKU {
                        let (seq, _) = take(v, 0x30)?;
                        c.eku = Some(items(seq)?.into_iter().filter(|(t, _)| *t == 0x06).map(|(_, o)| o.to_vec()).collect());
                    }
                }
            }
            r = rest;
        }
        Some(c)
    }

    /// The subject's common name (or organization), for messages.
    pub fn name(&self) -> String {
        name_part(&self.subject, CN).or_else(|| name_part(&self.subject, O)).unwrap_or_else(|| "?".into())
    }

    /// The issuer's common name (or organization), for messages.
    pub fn issuer_name(&self) -> String {
        name_part(&self.issuer, CN).or_else(|| name_part(&self.issuer, O)).unwrap_or_else(|| "?".into())
    }

    /// Whether `key` signed this certificate.
    pub fn signed_by(&self, key: &Key) -> bool {
        verify_signed(&self.sig_alg, &self.tbs, &self.signature, key)
    }

}

/// Whether `key` made `signature` over `tbs` with the algorithm `a` (its OID's content):
/// sha256/384/512WithRSAEncryption, ecdsa-with-SHA256/384/512. Certificates, CRLs, OCSP answers.
pub fn verify_signed(a: &[u8], tbs: &[u8], signature: &[u8], key: &Key) -> bool {
        let rsa_hash = |o: u8| match o {
            11 => Some(rsa::Hash::Sha256),
            12 => Some(rsa::Hash::Sha384),
            13 => Some(rsa::Hash::Sha512),
            _ => None,
        };
        const PKCS1: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01];
        const ECDSA: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03];
        if a.len() == 9 && a.starts_with(PKCS1) {
            let (Some(h), Key::Rsa(k)) = (rsa_hash(a[8]), key) else { return false };
            return k.verify_pkcs1(h, tbs, signature);
        }
        if a.len() == 8 && a.starts_with(ECDSA) {
            let digest = match a[7] {
                2 => rsa::Hash::Sha256.digest(tbs),
                3 => rsa::Hash::Sha384.digest(tbs),
                4 => rsa::Hash::Sha512.digest(tbs),
                _ => return false,
            };
            return ec_verify(key, &digest, signature);
        }
        false
}

/// Every URI (GeneralName [6]) inside a DER value, however deep: cRLDistributionPoints' fullName.
fn uris(mut b: &[u8], out: &mut Vec<String>) {
    while let Some((t, body, rest)) = tlv(b) {
        if t == 0x86 {
            out.push(String::from_utf8_lossy(body).into_owned());
        } else if t & 0x20 != 0 {
            uris(body, out);
        }
        b = rest;
    }
}

impl Cert {
    /// Whether the certificate is for `host` (a DNS name or an IP address): its subjectAltName,
    /// a `*` only as the whole leftmost label and matching one label (RFC 6125 6.4.3).
    pub fn for_host(&self, host: &str) -> bool {
        if let Some(ip) = ip_bytes(host) {
            return self.ips.iter().any(|i| *i == ip);
        }
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        self.dns.iter().any(|d| name_matches(d.trim_end_matches('.'), &host))
    }

    /// Whether it may serve a TLS server: no extKeyUsage, or one with serverAuth or any.
    pub fn serves(&self) -> bool {
        self.eku.as_ref().map_or(true, |e| e.iter().any(|o| o == SERVER_AUTH || o.as_slice() == &ANY_EKU[..]))
    }
}

/// Whether a name of the certificate (`*.example.com` allowed) matches `host`.
pub fn name_matches(pattern: &str, host: &str) -> bool {
    if pattern.is_empty() || host.is_empty() {
        return false;
    }
    match pattern.strip_prefix("*.") {
        Some(rest) => {
            // one label only, and never a wildcard over a public suffix of one label (`*.com`)
            let Some((first, tail)) = host.split_once('.') else { return false };
            !first.is_empty() && tail == rest && rest.contains('.')
        }
        None => !pattern.contains('*') && pattern == host,
    }
}

/// An IPv4 or IPv6 address as its bytes.
pub fn ip_bytes(host: &str) -> Option<Vec<u8>> {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    match h.parse::<std::net::IpAddr>().ok()? {
        std::net::IpAddr::V4(a) => Some(a.octets().to_vec()),
        std::net::IpAddr::V6(a) => Some(a.octets().to_vec()),
    }
}

/// An ECDSA signature (DER) over a digest, with an EC key.
pub fn ec_verify(key: &Key, digest: &[u8], der_sig: &[u8]) -> bool {
    let Key::Ec(bits, point) = key else { return false };
    let curve = match bits {
        256 => Curve::p256(),
        384 => Curve::p384(),
        _ => return false,
    };
    let l = (*bits / 8) as usize;
    let Some((r, s)) = ecdsa::der_signature(der_sig) else { return false };
    let fit = |x: &[u8]| -> Option<Vec<u8>> {
        let x = &x[x.iter().position(|&b| b != 0).unwrap_or(x.len())..];
        (x.len() <= l).then(|| {
            let mut v = vec![0u8; l - x.len()];
            v.extend_from_slice(x);
            v
        })
    };
    let (Some(r), Some(s)) = (fit(&r), fit(&s)) else { return false };
    // a hash longer than the curve is cut to its leftmost bits (FIPS 186-4 6.4): SHA-512 with P-256
    curve.verify(point, &digest[..digest.len().min(l)], &r, &s)
}

/// A SubjectPublicKeyInfo's key.
fn spki_key(spki: &[u8]) -> Option<Key> {
    let (alg, r) = take(spki, 0x30)?;
    let (oid, params) = take(alg, 0x06)?;
    let (bits, _) = take(r, 0x03)?;
    let bits = bits.get(1..)?;
    if oid == RSA {
        let (seq, _) = take(bits, 0x30)?;
        let (n, r) = take(seq, 0x02)?;
        let (e, _) = take(r, 0x02)?;
        let strip = |x: &[u8]| x[x.iter().position(|&b| b != 0).unwrap_or(x.len())..].to_vec();
        return Some(Key::Rsa(PublicKey { n: strip(n), e: strip(e) }));
    }
    if oid == EC {
        let (curve, _) = take(params, 0x06)?;
        let size = if curve == P256 {
            256
        } else if curve == P384 {
            384
        } else {
            return Some(Key::Other(curve.to_vec()));
        };
        return Some(Key::Ec(size, bits.to_vec()));
    }
    Some(Key::Other(oid.to_vec()))
}

/// One attribute's text in a Name (the first with that OID).
fn name_part(name: &[u8], want: &[u8]) -> Option<String> {
    let (body, _) = take(name, 0x30)?;
    for (_, rdn) in items(body)? {
        for (_, atv) in items(rdn)? {
            let (oid, r) = take(atv, 0x06)?;
            if oid == want {
                let (t, v, _) = tlv(r)?;
                return Some(if t == 0x1e {
                    String::from_utf16_lossy(&v.chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect::<Vec<_>>())
                } else {
                    String::from_utf8_lossy(v).into_owned()
                });
            }
        }
    }
    None
}

/// Why a chain was refused, Thai first.
#[derive(Debug, Clone, PartialEq)]
pub enum ChainError {
    Empty,
    Unreadable(usize),
    WrongHost(String, Vec<String>),
    NotYet(String),
    Expired(String),
    NotServer,
    UnknownIssuer(String),
    NotCa(String),
    BadSignature(String),
    TooLong,
}

impl std::fmt::Display for ChainError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            ChainError::Empty => write!(f, "เครื่องปลายทางไม่ส่งใบรับรองมา / no certificate was sent"),
            ChainError::Unreadable(i) => write!(f, "อ่านใบรับรองใบที่ {} ไม่ได้ / certificate {} unreadable", i + 1, i + 1),
            ChainError::WrongHost(h, names) => write!(f, "ใบรับรองไม่ใช่ของ {h} (เป็นของ {}) / the certificate is not for {h}", names.join(", ")),
            ChainError::NotYet(n) => write!(f, "ใบรับรอง {n} ยังไม่ถึงเวลาใช้ / certificate {n} is not valid yet"),
            ChainError::Expired(n) => write!(f, "ใบรับรอง {n} หมดอายุแล้ว / certificate {n} has expired"),
            ChainError::NotServer => write!(f, "ใบรับรองนี้ไม่ได้ออกให้ใช้กับเซิร์ฟเวอร์ / the certificate is not for a server"),
            ChainError::UnknownIssuer(n) => write!(f, "ไม่รู้จักผู้ออกใบรับรอง {n} ในรากของเครื่องนี้ / issuer {n} is not among this machine's roots"),
            ChainError::NotCa(n) => write!(f, "{n} ไม่ใช่ผู้ออกใบรับรอง (CA) / {n} is not a CA"),
            ChainError::BadSignature(n) => write!(f, "ลายเซ็นบนใบรับรอง {n} ไม่ถูก / the signature on {n} is wrong"),
            ChainError::TooLong => write!(f, "สายใบรับรองยาวเกิน / the chain is too long"),
        }
    }
}

/// Checks the server's chain (`certs[0]` the server's own) for `host` at `now` against `roots`;
/// the server's key when it holds. The chain is built from what the server sent, in any order,
/// up to a root whose key signed the last link; roots are trusted as they are (RFC 5280 6.1.1 d).
pub fn check_chain(certs: &[Vec<u8>], host: &str, now: i64, roots: &[Cert]) -> Result<Key, ChainError> {
    check_path(certs, host, now, roots).map(|p| p[0].key.clone())
}

/// As check_chain, the path found: the server's certificate, each issuer, the root.
pub fn check_path(certs: &[Vec<u8>], host: &str, now: i64, roots: &[Cert]) -> Result<Vec<Cert>, ChainError> {
    if certs.is_empty() {
        return Err(ChainError::Empty);
    }
    let mut chain = Vec::with_capacity(certs.len());
    for (i, d) in certs.iter().enumerate() {
        chain.push(Cert::parse(d).ok_or(ChainError::Unreadable(i))?);
    }
    let leaf = &chain[0];
    if !leaf.for_host(host) {
        return Err(ChainError::WrongHost(host.into(), leaf.dns.clone()));
    }
    if !leaf.serves() {
        return Err(ChainError::NotServer);
    }
    let mut at = 0usize;
    let mut used = vec![false; chain.len()];
    used[0] = true;
    let mut path = vec![0usize];
    for _ in 0..12 {
        let c = &chain[at];
        if now < c.not_before {
            return Err(ChainError::NotYet(c.name()));
        }
        if now > c.not_after {
            return Err(ChainError::Expired(c.name()));
        }
        // a root that signed it: done
        let mut wrong_sig = false;
        for r in roots.iter().filter(|r| r.subject == c.issuer) {
            if c.signed_by(&r.key) {
                let mut out: Vec<Cert> = path.iter().map(|&i| chain[i].clone()).collect();
                out.push(r.clone());
                return Ok(out);
            }
            wrong_sig = true;
        }
        // the next link among what the server sent
        let next = (0..chain.len()).find(|&j| !used[j] && chain[j].subject == c.issuer && c.signed_by(&chain[j].key));
        match next {
            Some(j) => {
                if chain[j].ca != Some(true) {
                    return Err(ChainError::NotCa(chain[j].name()));
                }
                used[j] = true;
                path.push(j);
                at = j;
            }
            None if wrong_sig => return Err(ChainError::BadSignature(c.name())),
            None if (0..chain.len()).any(|j| chain[j].subject == c.issuer && j != at) => return Err(ChainError::BadSignature(c.name())),
            None => return Err(ChainError::UnknownIssuer(c.issuer_name())),
        }
    }
    Err(ChainError::TooLong)
}
