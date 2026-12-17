//! Making certificates (RFC 5280; DER from X.690): a Phai Server makes its own small authority
//! ("Phai Server CA ...", 10 years) and, signed by it, the certificate its HTTPS presents (for its
//! name, NAME.local and its addresses; 397 days, made again before it ends). A browser trusts the
//! pages once the CA's certificate is installed in it, as with a router's or a printer's own pages.
//! Keys and signatures: ECDSA P-256 with SHA-256 (phai-crypto p256, constant time).

use crate::cert::Constraints;
use phai_crypto::{p256, Sha256};
use std::net::IpAddr;

fn len(n: usize) -> Vec<u8> {
    if n < 0x80 {
        vec![n as u8]
    } else if n < 0x100 {
        vec![0x81, n as u8]
    } else {
        vec![0x82, (n >> 8) as u8, n as u8]
    }
}

fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut v = vec![tag];
    v.extend(len(content.len()));
    v.extend_from_slice(content);
    v
}

fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
    tlv(0x30, &parts.concat())
}

fn oid(dotted: &str) -> Vec<u8> {
    let n: Vec<u64> = dotted.split('.').map(|x| x.parse().unwrap()).collect();
    let mut b = vec![(n[0] * 40 + n[1]) as u8];
    for &v in &n[2..] {
        let mut chunk = vec![(v & 0x7f) as u8];
        let mut x = v >> 7;
        while x > 0 {
            chunk.push(0x80 | (x & 0x7f) as u8);
            x >>= 7;
        }
        chunk.reverse();
        b.extend(chunk);
    }
    tlv(0x06, &b)
}

fn int(v: &[u8]) -> Vec<u8> {
    let mut v: Vec<u8> = v.iter().copied().skip_while(|b| *b == 0).collect();
    if v.is_empty() || v[0] & 0x80 != 0 {
        v.insert(0, 0);
    }
    tlv(0x02, &v)
}

fn utf8(s: &str) -> Vec<u8> {
    tlv(0x0C, s.as_bytes())
}

/// A Name with a common name and an organisation.
fn name(cn: &str) -> Vec<u8> {
    seq(&[tlv(0x31, &seq(&[oid("2.5.4.10"), utf8("Phai")])), tlv(0x31, &seq(&[oid("2.5.4.3"), utf8(cn)]))])
}

/// UTCTime before 2050, GeneralizedTime from then (RFC 5280 4.1.2.5).
pub fn time(unix: i64) -> Vec<u8> {
    let days = unix.div_euclid(86400);
    let secs = unix.rem_euclid(86400);
    // civil from days (H. Hinnant's algorithm)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let hms = format!("{:02}{:02}{:02}{:02}{:02}Z", m, d, secs / 3600, secs / 60 % 60, secs % 60);
    if y < 2050 {
        tlv(0x17, format!("{:02}{hms}", y % 100).as_bytes())
    } else {
        tlv(0x18, format!("{y:04}{hms}").as_bytes())
    }
}

fn spki(public: &[u8; 65]) -> Vec<u8> {
    let mut bits = vec![0u8];
    bits.extend_from_slice(public);
    seq(&[seq(&[oid("1.2.840.10045.2.1"), oid("1.2.840.10045.3.1.7")]), tlv(0x03, &bits)])
}

fn ecdsa_sha256() -> Vec<u8> {
    seq(&[oid("1.2.840.10045.4.3.2")])
}

fn extension(id: &str, critical: bool, value: Vec<u8>) -> Vec<u8> {
    let mut parts = vec![oid(id)];
    if critical {
        parts.push(tlv(0x01, &[0xff]));
    }
    parts.push(tlv(0x04, &value));
    seq(&parts)
}

/// keyUsage bits (RFC 5280 4.2.1.3): digitalSignature 0, keyCertSign 5, cRLSign 6.
fn key_usage(bits: &[u8]) -> Vec<u8> {
    let mut b = 0u8;
    for &i in bits {
        b |= 0x80 >> i;
    }
    let unused = b.trailing_zeros().min(7) as u8;
    tlv(0x03, &[unused, b])
}

fn key_id(public: &[u8; 65]) -> Vec<u8> {
    Sha256::digest(public)[..20].to_vec()
}

/// A signed certificate: tbs, the algorithm, the signature (RFC 5280 4.1).
fn signed(tbs: Vec<u8>, issuer_key: &[u8; 32]) -> Option<Vec<u8>> {
    let (r, s) = p256::sign(issuer_key, &Sha256::digest(&tbs))?;
    let mut bits = vec![0u8];
    bits.extend(p256::der_signature(&r, &s));
    Some(seq(&[tbs, ecdsa_sha256(), tlv(0x03, &bits)]))
}

pub struct Made {
    pub der: Vec<u8>,
    pub key: [u8; 32],
}

/// A P-256 private key from 32 random bytes (tried again with a hash of them if out of range).
pub fn key_from(random: [u8; 32]) -> [u8; 32] {
    let mut k = random;
    while p256::public_key(&k).is_none() {
        k = Sha256::digest(&k);
    }
    k
}

/// The names an office's authority may sign for (RFC 5280 4.2.1.10, nameConstraints; blueprint
/// 10.3 บร1): its own DNS names and the private address ranges, so that its key, were it to leak,
/// could not be used to pass for google.com or a bank on the machines that trust it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Limits {
    /// DNS subtrees: each name and every name under it ("home.arpa": home.arpa and x.home.arpa).
    pub dns: Vec<String>,
    /// Address ranges: an address and its prefix length.
    pub ips: Vec<(IpAddr, u8)>,
}

impl Limits {
    /// An office's: its domain (from Phai DNS or DHCP), the machine's own name, localhost, and the
    /// names no one can buy (`local` RFC 6762, `home.arpa` RFC 8375, `internal` ICANN 2024); the
    /// private ranges (RFC 1918, RFC 6598's shared 100.64/10, loopback, link-local, RFC 4193's fd00::/8).
    pub fn office(domain: &str, host: &str) -> Limits {
        let mut dns: Vec<String> = Vec::new();
        for n in [domain, host, "localhost", "local", "home.arpa", "internal"] {
            let n = n.trim().trim_end_matches('.').to_ascii_lowercase();
            // a name a certificate may carry (letters, digits, - and .), no empty labels
            let fine = !n.is_empty() && n.len() <= 253 && n.split('.').all(|l| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
            if fine && !dns.contains(&n) {
                dns.push(n);
            }
        }
        let v4 = |a: [u8; 4], p: u8| (IpAddr::from(a), p);
        let mut ips = vec![v4([10, 0, 0, 0], 8), v4([172, 16, 0, 0], 12), v4([192, 168, 0, 0], 16), v4([100, 64, 0, 0], 10), v4([127, 0, 0, 0], 8), v4([169, 254, 0, 0], 16)];
        ips.push(("fd00::".parse().unwrap(), 8));
        ips.push(("fe80::".parse().unwrap(), 10));
        ips.push(("::1".parse().unwrap(), 128));
        Limits { dns, ips }
    }

    /// The limits an authority must have now: the office's own, with every name it was limited to
    /// before (a name it signed stays signable); None when the authority's are enough already.
    pub fn needed(old: Option<&Constraints>, domain: &str, host: &str) -> Option<Limits> {
        let mut l = Limits::office(domain, host);
        let Some(old) = old else { return Some(l) };
        let new: Vec<String> = l.dns.iter().filter(|d| !old.allow(std::slice::from_ref(*d), &[])).cloned().collect();
        if new.is_empty() {
            return None;
        }
        l.dns = old.permitted_dns.clone();
        l.dns.extend(new);
        Some(l)
    }

    /// The extension's value: permittedSubtrees only (a GeneralSubtree each, its minimum 0 left out).
    fn der(&self) -> Vec<u8> {
        let mut trees = Vec::new();
        for n in &self.dns {
            trees.extend(seq(&[tlv(0x82, n.as_bytes())]));
        }
        for (ip, prefix) in &self.ips {
            let bytes = match ip {
                IpAddr::V4(v) => v.octets().to_vec(),
                IpAddr::V6(v) => v.octets().to_vec(),
            };
            let bits = bytes.len() * 8;
            let p = (*prefix as usize).min(bits);
            let mask: Vec<u8> = (0..bytes.len()).map(|i| (0xffu16 << 8 >> (p.saturating_sub(i * 8).min(8))) as u8).collect();
            let addr: Vec<u8> = bytes.iter().zip(&mask).map(|(a, m)| a & m).collect();
            trees.extend(seq(&[tlv(0x87, &[addr, mask].concat())]));
        }
        seq(&[tlv(0xa0, &trees)])
    }
}

/// The names and addresses within the authority's limits, and those left out.
pub fn keep_within(c: Option<&Constraints>, names: Vec<String>, ips: Vec<IpAddr>) -> (Vec<String>, Vec<IpAddr>, Vec<String>) {
    let Some(c) = c else { return (names, ips, Vec::new()) };
    let mut out = Vec::new();
    let names = names.into_iter().filter(|n| c.allow(std::slice::from_ref(n), &[]) || { out.push(n.clone()); false }).collect();
    let ips = ips.into_iter().filter(|i| c.allow(&[], &[*i]) || { out.push(i.to_string()); false }).collect();
    (names, ips, out)
}

/// The authority: self-signed, CA:TRUE, may sign certificates.
pub fn make_ca(cn: &str, key: [u8; 32], serial: [u8; 16], now: i64) -> Option<Made> {
    make_ca_limited(cn, key, serial, now, None)
}

/// The authority with its names limited (`limits`), the constraint marked critical as RFC 5280
/// says a CA must: a program that cannot read it refuses the CA rather than trust it unlimited.
/// Made again with the key of an older authority and its name, it signs as that one did, so the
/// certificates it signed stay good (บร1's move from the unlimited CA).
pub fn make_ca_limited(cn: &str, key: [u8; 32], serial: [u8; 16], now: i64, limits: Option<&Limits>) -> Option<Made> {
    let public = p256::public_key(&key)?;
    let mut parts = vec![
        extension("2.5.29.19", true, seq(&[tlv(0x01, &[0xff])])),
        extension("2.5.29.15", true, key_usage(&[0, 5, 6])),
        extension("2.5.29.14", false, tlv(0x04, &key_id(&public))),
    ];
    if let Some(l) = limits {
        parts.push(extension("2.5.29.30", true, l.der()));
    }
    let exts = seq(&parts);
    let tbs = seq(&[
        tlv(0xA0, &int(&[2])),
        int(&serial),
        ecdsa_sha256(),
        name(cn),
        seq(&[time(now - 86400), time(now + 10 * 365 * 86400)]),
        name(cn),
        spki(&public),
        tlv(0xA3, &exts),
    ]);
    Some(Made { der: signed(tbs, &key)?, key })
}

/// The server's certificate, signed by the authority: for these names and addresses,
/// serverAuth only, 397 days (under the 398 browsers allow).
pub fn make_server(ca_cn: &str, ca_key: &[u8; 32], key: [u8; 32], names: &[String], ips: &[IpAddr], serial: [u8; 16], now: i64) -> Option<Made> {
    make_server_days(ca_cn, ca_key, key, names, ips, serial, now, 397)
}

/// The same for `days` days (บร2: an office's roles take 90, made again when a third is left).
#[allow(clippy::too_many_arguments)]
pub fn make_server_days(ca_cn: &str, ca_key: &[u8; 32], key: [u8; 32], names: &[String], ips: &[IpAddr], serial: [u8; 16], now: i64, days: i64) -> Option<Made> {
    let public = p256::public_key(&key)?;
    let der = make_server_for(ca_cn, ca_key, &spki(&public), names, ips, serial, now, days)?;
    Some(Made { der, key })
}

/// A server's certificate for a key someone else holds (บร5: from a certificate request; ACME):
/// `spki` is its SubjectPublicKeyInfo as it came (P-256, P-384, RSA, Ed25519), put in as it is.
#[allow(clippy::too_many_arguments)]
pub fn make_server_for(ca_cn: &str, ca_key: &[u8; 32], spki_der: &[u8], names: &[String], ips: &[IpAddr], serial: [u8; 16], now: i64, days: i64) -> Option<Vec<u8>> {
    let ca_public = p256::public_key(ca_key)?;
    // the key identifier: SHA-256 of the subjectPublicKey's bits (RFC 7093 2), as for our own keys
    let bits = {
        let (top, _) = crate::cert::der(spki_der)?;
        let parts = crate::cert::items(top.body);
        parts.get(1).filter(|b| b.tag == 0x03)?.body.get(1..)?.to_vec()
    };
    let mut san = Vec::new();
    for n in names {
        san.extend(tlv(0x82, n.as_bytes())); // dNSName
    }
    for ip in ips {
        match ip {
            IpAddr::V4(v) => san.extend(tlv(0x87, &v.octets())),
            IpAddr::V6(v) => san.extend(tlv(0x87, &v.octets())),
        }
    }
    let exts = seq(&[
        extension("2.5.29.19", true, seq(&[])),
        extension("2.5.29.15", true, key_usage(&[0])),
        extension("2.5.29.37", false, seq(&[oid("1.3.6.1.5.5.7.3.1")])),
        extension("2.5.29.17", false, tlv(0x30, &san)),
        extension("2.5.29.14", false, tlv(0x04, &Sha256::digest(&bits)[..20])),
        extension("2.5.29.35", false, seq(&[tlv(0x80, &key_id(&ca_public))])),
    ]);
    let cn = names.first().cloned().unwrap_or_else(|| "phai".into());
    let tbs = seq(&[
        tlv(0xA0, &int(&[2])),
        int(&serial),
        ecdsa_sha256(),
        name(ca_cn),
        seq(&[time(now - 86400), time(now + days.clamp(1, 397) * 86400)]),
        name(&cn),
        spki_der.to_vec(),
        tlv(0xA3, &exts),
    ]);
    signed(tbs, ca_key)
}

/// A machine's certificate (บร4): clientAuth only, for `name` (its dNSName and common name), the
/// key the machine made itself (`public`, an uncompressed P-256 point: its private half never
/// leaves it), `days` days (at most 397).
#[allow(clippy::too_many_arguments)]
pub fn make_client(ca_cn: &str, ca_key: &[u8; 32], public: &[u8; 65], name_: &str, serial: [u8; 16], now: i64, days: i64) -> Option<Vec<u8>> {
    let ca_public = p256::public_key(ca_key)?;
    // a point on the curve, or nothing is signed (the shared x of 1 times it exists only then)
    let mut one = [0u8; 32];
    one[31] = 1;
    phai_crypto::ecdsa::Curve::p256().shared(&one, public)?;
    let exts = seq(&[
        extension("2.5.29.19", true, seq(&[])),
        extension("2.5.29.15", true, key_usage(&[0])),
        extension("2.5.29.37", false, seq(&[oid("1.3.6.1.5.5.7.3.2")])),
        extension("2.5.29.17", false, tlv(0x30, &tlv(0x82, name_.as_bytes()))),
        extension("2.5.29.14", false, tlv(0x04, &key_id(public))),
        extension("2.5.29.35", false, seq(&[tlv(0x80, &key_id(&ca_public))])),
    ]);
    let tbs = seq(&[
        tlv(0xA0, &int(&[2])),
        int(&serial),
        ecdsa_sha256(),
        name(ca_cn),
        seq(&[time(now - 86400), time(now + days.clamp(1, 397) * 86400)]),
        name(name_),
        spki(public),
        tlv(0xA3, &exts),
    ]);
    signed(tbs, ca_key)
}

/// The authority's revocation list (RFC 5280 5.1, v2): `revoked` (serial numbers as written in
/// the certificates, and when), made `now`, the next by `next`, numbered `number` (cRLNumber, which
/// only grows), with the authority key identifier (5.2.1).
pub fn make_crl(ca_cn: &str, ca_key: &[u8; 32], revoked: &[(Vec<u8>, i64)], number: u64, now: i64, next: i64) -> Option<Vec<u8>> {
    let ca_public = p256::public_key(ca_key)?;
    let mut tbs = vec![int(&[1]), ecdsa_sha256(), name(ca_cn), time(now), time(next)];
    if !revoked.is_empty() {
        let list: Vec<Vec<u8>> = revoked.iter().map(|(s, t)| seq(&[int(s), time(*t)])).collect();
        tbs.push(seq(&list));
    }
    let exts = seq(&[
        extension("2.5.29.35", false, seq(&[tlv(0x80, &key_id(&ca_public))])),
        extension("2.5.29.20", false, int(&number.to_be_bytes())),
    ]);
    tbs.push(tlv(0xA0, &exts));
    signed(seq(&tbs), ca_key)
}

/// PEM for a DER revocation list.
pub fn pem_crl(der: &[u8]) -> String {
    armour("X509 CRL", der)
}

/// PEM for a DER certificate.
pub fn pem(der: &[u8]) -> String {
    armour("CERTIFICATE", der)
}

/// A P-256 private key as SEC1's ECPrivateKey (RFC 5915 3: version 1, the key, the curve
/// prime256v1, the public point) in PEM, "EC PRIVATE KEY": what OpenSSL's `ec` writes and what
/// servers built on rustls (phai-sql-server's `--tls-key`) read. None: not a key on the curve.
pub fn pem_key(key: &[u8; 32]) -> Option<String> {
    let public = p256::public_key(key)?;
    let mut bits = vec![0u8];
    bits.extend_from_slice(&public);
    let der = seq(&[tlv(0x02, &[1]), tlv(0x04, key), tlv(0xa0, &oid("1.2.840.10045.3.1.7")), tlv(0xa1, &tlv(0x03, &bits))]);
    Some(armour("EC PRIVATE KEY", &der))
}

/// PEM (RFC 7468): base64 in lines of 64 between the label's lines.
fn armour(label: &str, der: &[u8]) -> String {
    const B: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in der.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { B[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    let mut out = format!("-----BEGIN {label}-----\n");
    for line in s.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(line).unwrap());
        out.push('\n');
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cert::{self, Cert};

    #[test]
    fn oids_and_times_encode_as_x690() {
        // 1.2.840.10045.2.1 = 06 07 2A 86 48 CE 3D 02 01
        assert_eq!(oid("1.2.840.10045.2.1"), vec![0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01]);
        assert_eq!(time(1_796_342_400), tlv(0x17, b"261204000000Z"));
        assert_eq!(time(2_556_143_999), tlv(0x18, b"20501231235959Z")); // from 2050: GeneralizedTime
        assert_eq!(key_usage(&[0]), tlv(0x03, &[7, 0x80]));
        assert_eq!(key_usage(&[0, 5, 6]), tlv(0x03, &[1, 0x86]));
    }

    /// The key 01 02 .. 20 as OpenSSL 3.5's `openssl ec -outform PEM` wrote it.
    #[test]
    fn a_key_as_openssl_writes_it() {
        let key: [u8; 32] = std::array::from_fn(|i| i as u8 + 1);
        let openssl = "-----BEGIN EC PRIVATE KEY-----\n\
            MHcCAQEEIAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8goAoGCCqGSM49\n\
            AwEHoUQDQgAEUVw9brnjlrkE0/7Kf1T9zQzB6Ze/N13KUVrQpsO0A19FNr46UPMY\n\
            +/mlR1kCoiFQK+8NV+CMU7LMClbxfZ+TVA==\n\
            -----END EC PRIVATE KEY-----\n";
        assert_eq!(pem_key(&key).unwrap(), openssl);
        assert_eq!(pem_key(&[0; 32]), None);
    }

    #[test]
    fn a_chain_phai_tls_itself_accepts() {
        let now = 1_796_342_400; // 2026-12-04
        let ca = make_ca("Phai Server CA office", key_from([1; 32]), [9; 16], now).unwrap();
        let names = vec!["office".to_string(), "office.local".to_string()];
        let srv = make_server("Phai Server CA office", &ca.key, key_from([2; 32]), &names, &["192.168.1.10".parse().unwrap()], [8; 16], now).unwrap();
        let root = Cert::parse(&ca.der).expect("the CA parses");
        let leaf = Cert::parse(&srv.der).expect("the server certificate parses");
        assert!(leaf.signed_by(&root));
        assert!(root.signed_by(&root));
        assert!(leaf.names("office.local") && leaf.names("office"));
        assert!(!leaf.names("other.local"));
        // the client side's own chain check, with this CA as the only root
        assert!(cert::check_chain(&[srv.der.clone()], "office.local", &[root], now + 60).is_ok());
        let pem_text = pem(&ca.der);
        assert_eq!(cert::pem_certificates(&pem_text), vec![ca.der.clone()]);
    }

    const NOW: i64 = 1_796_342_400; // 2026-12-04

    /// A certificate with the extensions given, signed by `issuer_key` for `issuer_cn`.
    fn made(issuer_cn: &str, issuer_key: &[u8; 32], key: [u8; 32], cn: &str, exts: Vec<Vec<u8>>) -> Vec<u8> {
        let public = p256::public_key(&key).unwrap();
        let tbs = seq(&[tlv(0xA0, &int(&[2])), int(&[7]), ecdsa_sha256(), name(issuer_cn), seq(&[time(NOW - 86400), time(NOW + 86400)]), name(cn), spki(&public), tlv(0xA3, &seq(&exts))]);
        signed(tbs, issuer_key).unwrap()
    }

    fn ca_exts(path_len: Option<u8>, usage: &[u8]) -> Vec<Vec<u8>> {
        let mut bc = vec![tlv(0x01, &[0xff])];
        if let Some(n) = path_len {
            bc.push(int(&[n]));
        }
        vec![extension("2.5.29.19", true, seq(&bc)), extension("2.5.29.15", true, key_usage(usage))]
    }

    fn leaf_exts(names: &[&str], ips: &[&[u8]]) -> Vec<Vec<u8>> {
        let mut san = Vec::new();
        for n in names {
            san.extend(tlv(0x82, n.as_bytes()));
        }
        for ip in ips {
            san.extend(tlv(0x87, ip));
        }
        vec![extension("2.5.29.19", true, seq(&[])), extension("2.5.29.15", true, key_usage(&[0])), extension("2.5.29.17", false, tlv(0x30, &san))]
    }

    /// The audit's CRITICAL-02: a connection to an address checked that address against the
    /// certificate's iPAddress names, where before any certificate passed for any address.
    #[test]
    fn an_address_is_checked_against_the_certificates_addresses() {
        let ca = make_ca("Phai Server CA office", key_from([1; 32]), [9; 16], NOW).unwrap();
        let ips: Vec<IpAddr> = vec!["192.168.1.10".parse().unwrap(), "fd00::10".parse().unwrap()];
        let srv = make_server("Phai Server CA office", &ca.key, key_from([2; 32]), &["office".into()], &ips, [8; 16], NOW).unwrap();
        let root = Cert::parse(&ca.der).unwrap();
        let leaf = Cert::parse(&srv.der).unwrap();
        assert_eq!(leaf.ip_addrs, ips);
        let check = |host: &str| cert::check_chain(&[srv.der.clone()], host, &[root.clone()], NOW + 60);
        assert!(check("192.168.1.10").is_ok());
        assert!(check("fd00::10").is_ok() && check("[fd00::10]").is_ok() && check("fd00:0:0::10").is_ok());
        assert_eq!(check("192.168.1.11").unwrap_err(), cert::Problem::WrongName, "another address");
        assert_eq!(check("1.1.1.1").unwrap_err(), cert::Problem::WrongName);
        assert_eq!(check("fd00::11").unwrap_err(), cert::Problem::WrongName);
        // a certificate with names but no addresses is for no address at all
        let named = make_server("Phai Server CA office", &ca.key, key_from([3; 32]), &["office".into()], &[], [8; 16], NOW).unwrap();
        assert_eq!(cert::check_chain(&[named.der], "192.168.1.10", &[root.clone()], NOW + 60).unwrap_err(), cert::Problem::WrongName);
        // an IPv4 address as text is not a DNS name either
        let as_dns = made("Phai Server CA office", &ca.key, key_from([4; 32]), "x", leaf_exts(&["192.168.1.10"], &[]));
        assert_eq!(cert::check_chain(&[as_dns], "192.168.1.10", &[root], NOW + 60).unwrap_err(), cert::Problem::WrongName);
    }

    /// RFC 5280 4.2: an extension marked critical that is not understood refuses the certificate;
    /// the same extension not critical is passed over.
    #[test]
    fn an_unknown_critical_extension_is_refused() {
        let ca = make_ca("CA", key_from([1; 32]), [9; 16], NOW).unwrap();
        let root = Cert::parse(&ca.der).unwrap();
        let odd = |critical| {
            let mut e = leaf_exts(&["a.example"], &[]);
            e.push(extension("1.3.6.1.4.1.99999.1", critical, tlv(0x05, &[])));
            made("CA", &ca.key, key_from([2; 32]), "a", e)
        };
        assert_eq!(cert::check_chain(&[odd(true)], "a.example", &[root.clone()], NOW).unwrap_err(), cert::Problem::NotAllowed("a critical extension not understood"));
        assert!(cert::check_chain(&[odd(false)], "a.example", &[root.clone()], NOW).is_ok());
        // an intermediate CA with one is refused too
        let mut ie = ca_exts(None, &[5, 6]);
        ie.push(extension("1.3.6.1.4.1.99999.2", true, tlv(0x05, &[])));
        let inter = made("CA", &ca.key, key_from([3; 32]), "Inter", ie);
        let leaf = made("Inter", &key_from([3; 32]), key_from([4; 32]), "a", leaf_exts(&["a.example"], &[]));
        assert_eq!(cert::check_chain(&[leaf, inter], "a.example", &[root], NOW).unwrap_err(), cert::Problem::NotAllowed("a critical extension not understood"));
    }

    /// keyCertSign, pathLenConstraint and extKeyUsage on the way up (RFC 5280 4.2.1.3, .9, .12).
    #[test]
    fn a_ca_signs_only_as_its_extensions_allow() {
        let rk = key_from([1; 32]);
        let ca = make_ca("Root", rk, [9; 16], NOW).unwrap();
        let root = Cert::parse(&ca.der).unwrap();
        let (k1, k2, kl) = (key_from([2; 32]), key_from([3; 32]), key_from([4; 32]));
        let leaf_by = |issuer: &str, key: &[u8; 32]| made(issuer, key, kl, "a", leaf_exts(&["a.example"], &[]));
        let check = |chain: Vec<Vec<u8>>| cert::check_chain(&chain, "a.example", &[root.clone()], NOW);
        // root -> inter1 -> leaf: fine; inter1 without keyCertSign: refused
        let good = made("Root", &rk, k1, "I1", ca_exts(None, &[5, 6]));
        assert!(check(vec![leaf_by("I1", &k1), good.clone()]).is_ok());
        let no_sign = made("Root", &rk, k1, "I1", ca_exts(None, &[0]));
        assert_eq!(check(vec![leaf_by("I1", &k1), no_sign]).unwrap_err(), cert::Problem::NotAllowed("a CA without keyCertSign"));
        // root -> inter1 (pathLen 0) -> inter2 -> leaf: one CA too many below inter1
        let i1_len0 = made("Root", &rk, k1, "I1", ca_exts(Some(0), &[5, 6]));
        let i2 = made("I1", &k1, k2, "I2", ca_exts(None, &[5, 6]));
        assert_eq!(check(vec![leaf_by("I2", &k2), i2.clone(), i1_len0]).unwrap_err(), cert::Problem::NotAllowed("more CAs below than its pathLenConstraint"));
        let i1_len1 = made("Root", &rk, k1, "I1", ca_exts(Some(1), &[5, 6]));
        assert!(check(vec![leaf_by("I2", &k2), i2, i1_len1]).is_ok());
        // a server certificate for e-mail only; an intermediate for code signing only
        let mut mail = leaf_exts(&["a.example"], &[]);
        mail.push(extension("2.5.29.37", false, seq(&[oid("1.3.6.1.5.5.7.3.4")])));
        assert_eq!(check(vec![made("I1", &k1, kl, "a", mail), good.clone()]).unwrap_err(), cert::Problem::NotAllowed("not for servers (extKeyUsage)"));
        let mut code = ca_exts(None, &[5, 6]);
        code.push(extension("2.5.29.37", false, seq(&[oid("1.3.6.1.5.5.7.3.3")])));
        let i_code = made("Root", &rk, k1, "I1", code);
        assert_eq!(check(vec![leaf_by("I1", &k1), i_code]).unwrap_err(), cert::Problem::NotAllowed("not for servers (extKeyUsage)"));
    }

    /// nameConstraints (RFC 5280 4.2.1.10): dNSName and iPAddress subtrees, permitted and excluded.
    #[test]
    fn a_cas_name_constraints_hold_below_it() {
        let rk = key_from([1; 32]);
        let root = Cert::parse(&make_ca("Root", rk, [9; 16], NOW).unwrap().der).unwrap();
        let k1 = key_from([2; 32]);
        let inter = |permitted: Vec<Vec<u8>>, excluded: Vec<Vec<u8>>| {
            let mut nc = Vec::new();
            if !permitted.is_empty() {
                nc.push(tlv(0xa0, &permitted.iter().map(|b| seq(&[b.clone()])).collect::<Vec<_>>().concat()));
            }
            if !excluded.is_empty() {
                nc.push(tlv(0xa1, &excluded.iter().map(|b| seq(&[b.clone()])).collect::<Vec<_>>().concat()));
            }
            let mut e = ca_exts(None, &[5, 6]);
            e.push(extension("2.5.29.30", true, seq(&nc)));
            made("Root", &rk, k1, "I1", e)
        };
        let leaf = |names: &[&str], ips: &[&[u8]]| made("I1", &k1, key_from([4; 32]), "a", leaf_exts(names, ips));
        let check = |chain: Vec<Vec<u8>>, host: &str| cert::check_chain(&chain, host, &[root.clone()], NOW);
        let school = inter(vec![tlv(0x82, b"school.example")], vec![tlv(0x82, b"secret.school.example")]);
        assert!(check(vec![leaf(&["www.school.example"], &[]), school.clone()], "www.school.example").is_ok());
        assert!(check(vec![leaf(&["school.example"], &[]), school.clone()], "school.example").is_ok());
        let outside = Err(cert::Problem::NotAllowed("a name outside the CA's constraints"));
        assert_eq!(check(vec![leaf(&["www.bank.example"], &[]), school.clone()], "www.bank.example").map(|_| ()), outside);
        assert_eq!(check(vec![leaf(&["evilschool.example"], &[]), school.clone()], "evilschool.example").map(|_| ()), outside, "a label boundary");
        assert_eq!(check(vec![leaf(&["x.secret.school.example"], &[]), school.clone()], "x.secret.school.example").map(|_| ()), outside, "excluded");
        assert_eq!(check(vec![leaf(&["*.bank.example"], &[]), school.clone()], "a.bank.example").map(|_| ()), outside, "a wildcard outside");
        // a name inside, beside one outside in the same certificate: refused
        assert_eq!(check(vec![leaf(&["www.school.example", "bank.example"], &[]), school], "www.school.example").map(|_| ()), outside);
        // 10.0.0.0/8 permitted
        let lan = inter(vec![tlv(0x87, &[10, 0, 0, 0, 255, 0, 0, 0])], vec![]);
        assert!(check(vec![leaf(&[], &[&[10, 1, 2, 3]]), lan.clone()], "10.1.2.3").is_ok());
        assert_eq!(check(vec![leaf(&[], &[&[192, 168, 1, 1]]), lan], "192.168.1.1").map(|_| ()), outside);
    }

    /// บร1: an office's authority signs only its own names and the private addresses, and the
    /// same authority made again with its name limits keeps what it signed before good.
    #[test]
    fn an_offices_authority_is_limited_to_its_names() {
        let l = Limits::office("Office.Example.", "phai-srv");
        assert_eq!(l.dns, ["office.example", "phai-srv", "localhost", "local", "home.arpa", "internal"]);
        // a domain that is no name is left out, never written as a constraint
        assert_eq!(Limits::office("bad name", "").dns, ["localhost", "local", "home.arpa", "internal"]);
        let key = key_from([5; 32]);
        let limited = make_ca_limited("Phai Server CA phai-srv", key, [3; 16], NOW, Some(&l)).unwrap();
        let root = Cert::parse(&limited.der).unwrap();
        let c = root.constraints.clone().expect("nameConstraints read back");
        assert!(c.permitted_ip.contains(&(vec![172, 16, 0, 0], vec![255, 240, 0, 0])), "{:?}", c.permitted_ip);
        assert!(c.permitted_ip.contains(&(vec![100, 64, 0, 0], vec![255, 192, 0, 0])));
        let mut fd = vec![0u8; 16];
        fd[0] = 0xfd;
        let mut fd_mask = vec![0u8; 16];
        fd_mask[0] = 0xff;
        assert!(c.permitted_ip.contains(&(fd, fd_mask)));
        let leaf = |names: &[&str], ips: &[&str]| {
            let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            let ips: Vec<IpAddr> = ips.iter().map(|i| i.parse().unwrap()).collect();
            make_server("Phai Server CA phai-srv", &key, key_from([6; 32]), &names, &ips, [4; 16], NOW).unwrap().der
        };
        let check = |der: Vec<u8>, host: &str| cert::check_chain(&[der], host, &[root.clone()], NOW).map(|_| ());
        for (names, ips, host) in [
            (&["phai-srv", "phai-srv.local", "localhost"][..], &["192.168.1.10", "127.0.0.1", "::1"][..], "phai-srv.local"),
            (&["mail.office.example"], &[], "mail.office.example"),
            (&["office.example"], &[], "office.example"),
            (&["printer.home.arpa"], &["10.9.0.1", "fd12:3456::1"], "10.9.0.1"),
            (&["wiki.internal"], &["100.64.1.2"], "wiki.internal"),
        ] {
            assert_eq!(check(leaf(names, ips), host), Ok(()), "{names:?} {ips:?}");
        }
        let outside = Err(cert::Problem::NotAllowed("a name outside the CA's constraints"));
        for (names, ips, host) in [
            (&["www.google.com"][..], &[][..], "www.google.com"),
            (&["ktb.co.th"], &[], "ktb.co.th"),
            (&["notoffice.example"], &[], "notoffice.example"),
            (&["phai-srv.evil.com"], &[], "phai-srv.evil.com"),
            (&["*.evil.example"], &[], "a.evil.example"),
            (&[], &["8.8.8.8"], "8.8.8.8"),
            (&[], &["2001:db8::1"], "2001:db8::1"),
            // one name outside beside the office's own: the whole certificate is refused
            (&["phai-srv.local", "www.bank.example"], &[], "phai-srv.local"),
        ] {
            assert_eq!(check(leaf(names, ips), host), outside, "{names:?} {ips:?}");
        }
        // a wildcard over a suffix of one label is no name at all (RFC 6125 6.4.3)
        assert_eq!(check(leaf(&["*.example"], &[]), "a.example"), Err(cert::Problem::WrongName));
        // what must be made again: an unlimited authority; a domain or a machine name set later
        // (widened, never narrowed: what was signed stays signable); nothing for a name within
        assert_eq!(Limits::needed(None, "office.example", "phai-srv"), Some(l.clone()));
        assert_eq!(Limits::needed(Some(&c), "office.example", "phai-srv"), None);
        assert_eq!(Limits::needed(Some(&c), "branch.office.example", "x.local"), None, "within already");
        let wider = Limits::needed(Some(&c), "company.co.th", "phai-srv2").unwrap();
        assert_eq!(wider.dns, ["office.example", "phai-srv", "localhost", "local", "home.arpa", "internal", "company.co.th", "phai-srv2"]);
        let wider_ca = Cert::parse(&make_ca_limited("Phai Server CA phai-srv", key, [7; 16], NOW, Some(&wider)).unwrap().der).unwrap();
        assert_eq!(Limits::needed(wider_ca.constraints.as_ref(), "company.co.th", "phai-srv2"), None, "made once, not again each time");
        // the names a certificate is made for: those outside left out and said
        let (names, ips, out) = keep_within(Some(&c), vec!["phai-srv".into(), "www.example.com".into(), "phai-srv.local".into()], vec!["192.168.1.10".parse().unwrap(), "203.0.113.5".parse().unwrap()]);
        assert_eq!((names, ips, out), (vec!["phai-srv".to_string(), "phai-srv.local".into()], vec!["192.168.1.10".parse::<IpAddr>().unwrap()], vec!["www.example.com".to_string(), "203.0.113.5".into()]));
        assert_eq!(keep_within(None, vec!["a.com".into()], vec![]).0, ["a.com"]);
        // บร2's 90 days (from a day before, for a clock a little behind), never past the 397 browsers allow
        let short = Cert::parse(&make_server_days("Phai Server CA phai-srv", &key, key_from([6; 32]), &["phai-srv".into()], &[], [4; 16], NOW, 90).unwrap().der).unwrap();
        assert_eq!((short.not_before, short.not_after), (NOW - 86400, NOW + 90 * 86400));
        let long = Cert::parse(&make_server_days("Phai Server CA phai-srv", &key, key_from([6; 32]), &["phai-srv".into()], &[], [4; 16], NOW, 5000).unwrap().der).unwrap();
        assert_eq!(long.not_after, NOW + 397 * 86400);
        // what the unlimited authority of the same key and name signed is good under the limited one
        let old = make_ca("Phai Server CA phai-srv", key, [1; 16], NOW - 400 * 86400).unwrap();
        assert_ne!(old.der, limited.der);
        assert!(Cert::parse(&old.der).unwrap().constraints.is_none());
        let signed_before = leaf(&["phai-srv.local"], &["192.168.1.10"]);
        assert_eq!(check(signed_before.clone(), "phai-srv.local"), Ok(()));
        // and the machines that still trust the old certificate trust what the limited one signs
        assert!(cert::check_chain(&[signed_before], "192.168.1.10", &[Cert::parse(&old.der).unwrap()], NOW).is_ok());
    }

    /// The same Finished compared in constant time: equal, and unequal at either end or in length.
    #[test]
    fn macs_are_compared_whole() {
        assert!(crate::same(&[1, 2, 3], &[1, 2, 3]));
        assert!(!crate::same(&[1, 2, 3], &[0, 2, 3]) && !crate::same(&[1, 2, 3], &[1, 2, 4]));
        assert!(!crate::same(&[1, 2, 3], &[1, 2]) && crate::same(&[], &[]));
    }
}

#[cfg(test)]
mod handshake_tests {
    use super::*;
    use crate::server::ServerConfig;
    use crate::{cert, cert::Cert, Identity, Tls, Verify};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    /// phai-tls's client against phai-tls's server over a real socket: the chain checked up to
    /// the CA, CertificateVerify's ECDSA signature checked, both Finished checked, data both ways.
    #[test]
    fn the_client_accepts_the_server() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let ca = make_ca("Phai Server CA test", key_from([3; 32]), [1; 16], now).unwrap();
        let srv = make_server("Phai Server CA test", &ca.key, key_from([4; 32]), &["phai.test".into()], &[], [2; 16], now).unwrap();
        let cfg = ServerConfig { chain: vec![srv.der.clone()], key: srv.key, alpn: vec!["http/1.1".into()] };
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut t = Tls::accept(s, &cfg).expect("server handshake");
            let mut buf = [0u8; 5];
            t.read_exact(&mut buf).unwrap();
            t.write_all(b"pong:").unwrap();
            t.write_all(&buf).unwrap();
            t.flush().unwrap();
            t.alpn.clone()
        });
        let s = TcpStream::connect(addr).unwrap();
        let roots = vec![Cert::parse(&ca.der).unwrap()];
        let mut c = Tls::connect_alpn(s, "phai.test", Verify::Roots(roots), &["h2", "http/1.1"]).expect("client handshake");
        c.write_all(b"ping!").unwrap();
        let mut back = [0u8; 10];
        c.read_exact(&mut back).unwrap();
        assert_eq!(&back, b"pong:ping!");
        assert_eq!(c.alpn.as_deref(), Some("http/1.1"));
        assert_eq!(server.join().unwrap().as_deref(), Some("http/1.1"));
    }

    /// บร4: a machine's certificate (its own key, clientAuth) presented when the server asks and
    /// proven by CertificateVerify; judged by check_client against the CA and its revocation list:
    /// good, then revoked, then a list from another CA refused; a client with none still connects
    /// and the server sees no certificate; a certificate whose key the client does not hold fails.
    #[test]
    fn a_machine_proves_itself_and_can_be_revoked() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let limits = Limits::office("office.home.arpa", "phai-server");
        let ca = make_ca_limited("Phai Office CA", key_from([7; 32]), [1; 16], now, Some(&limits)).unwrap();
        let srv = make_server_days("Phai Office CA", &ca.key, key_from([8; 32]), &["phai-server".into()], &[], [2; 16], now, 90).unwrap();
        let desk_key = key_from([9; 32]);
        let desk_pub = p256::public_key(&desk_key).unwrap();
        let desk = make_client("Phai Office CA", &ca.key, &desk_pub, "desk-01.local", [3; 16], now, 90).unwrap();
        assert!(make_client("Phai Office CA", &ca.key, &[4; 65], "x.local", [4; 16], now, 90).is_none(), "a point off the curve");
        let roots = vec![Cert::parse(&ca.der).unwrap()];
        let parsed = Cert::parse(&desk).unwrap();
        assert!(parsed.for_clients() && !parsed.is_ca && parsed.dns_names == ["desk-01.local"]);
        assert_eq!(cert::check_chain(&[desk.clone()], "desk-01.local", &roots, now).err(), Some(cert::Problem::NotAllowed("not for servers (extKeyUsage)")), "a machine's certificate is not a server's");
        assert_eq!(cert::check_client(&[srv.der.clone()], &roots, None, now).err(), Some(cert::Problem::NotAllowed("not for clients (extKeyUsage)")));
        // the lists: empty, then naming the machine's certificate
        let empty = make_crl("Phai Office CA", &ca.key, &[], 1, now, now + 86400).unwrap();
        let with = make_crl("Phai Office CA", &ca.key, &[(vec![3; 16], now)], 2, now, now + 86400).unwrap();
        let l0 = cert::Crl::parse(&empty).unwrap();
        let l1 = cert::Crl::parse(&with).unwrap();
        assert!(l0.signed_by(&roots[0]) && l1.signed_by(&roots[0]) && l1.number == Some(2) && l1.next_update == Some(now + 86400));
        assert!(!l0.revokes(&parsed) && l1.revokes(&parsed) && !l1.revokes(&Cert::parse(&srv.der).unwrap()));
        let other = make_ca("Another CA", key_from([10; 32]), [1; 16], now).unwrap();
        let foreign = cert::Crl::parse(&make_crl("Phai Office CA", &other.key, &[], 9, now, now + 86400).unwrap()).unwrap();
        assert!(!foreign.signed_by(&roots[0]), "the same name, another key");
        let mut bent = with.clone();
        let at = bent.len() - 5;
        bent[at] ^= 1;
        assert!(cert::Crl::parse(&bent).is_none_or(|l| !l.signed_by(&roots[0])));

        let run = |identity: Option<Identity>| {
            let cfg = ServerConfig { chain: vec![srv.der.clone(), ca.der.clone()], key: srv.key, alpn: vec![] };
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = l.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (s, _) = l.accept().unwrap();
                let mut t = Tls::accept_asking(s, &cfg)?;
                let mut b = [0u8; 2];
                t.read_exact(&mut b).map_err(crate::Error::Io)?;
                t.write_all(b"ok").map_err(crate::Error::Io)?;
                Ok::<_, crate::Error>(t.certificates.clone())
            });
            let s = TcpStream::connect(addr).unwrap();
            let roots = vec![Cert::parse(&ca.der).unwrap()];
            let client = match &identity {
                Some(id) => Tls::connect_as(s, "phai-server", Verify::Roots(roots), &[], id),
                None => Tls::connect(s, "phai-server", Verify::Roots(roots)),
            };
            if let Ok(mut c) = client {
                let _ = c.write_all(b"hi");
                let mut b = [0u8; 2];
                let _ = c.read_exact(&mut b);
            }
            server.join().unwrap()
        };
        let seen = run(Some(Identity { chain: vec![desk.clone()], key: desk_key })).expect("the machine's handshake");
        assert_eq!(seen, vec![desk.clone()]);
        assert!(cert::check_client(&seen, &roots, Some(&l0), now).is_ok());
        assert_eq!(cert::check_client(&seen, &roots, Some(&l1), now).err(), Some(cert::Problem::Revoked));
        assert!(cert::check_client(&seen, &roots, Some(&foreign), now).is_err(), "a list not the CA's is never a pass");
        assert_eq!(cert::check_client(&seen, &roots, None, now + 91 * 86400).err(), Some(cert::Problem::Expired));
        assert!(run(None).expect("no certificate, still a handshake").is_empty());
        assert!(matches!(run(Some(Identity { chain: vec![desk.clone()], key: key_from([11; 32]) })), Err(crate::Error::BadCertificateVerify)), "someone else's certificate");
        // a name outside the CA's limits is refused although signed
        let outside = make_client("Phai Office CA", &ca.key, &desk_pub, "bank.example", [5; 16], now, 90).unwrap();
        assert!(cert::check_client(&[outside], &roots, None, now).is_err());
    }

    /// บร5: certificate requests made by OpenSSL 3.5.4 (RSA 2048, P-256, P-384; tests/csr) read
    /// and proven by their own signature, a changed byte refused; certificates made for their keys
    /// check under the CA, with the request's key in them and the names asked for.
    #[test]
    fn requests_from_other_machines() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let ca = make_ca_limited("Phai Office CA", key_from([12; 32]), [1; 16], now, Some(&Limits::office("office.home.arpa", "phai-server"))).unwrap();
        let roots = vec![Cert::parse(&ca.der).unwrap()];
        let files = [
            ("rsa2048", include_str!("../tests/csr/rsa2048.pem"), Some("nas.office.home.arpa"), vec!["nas.office.home.arpa"], 1),
            ("p256", include_str!("../tests/csr/p256.pem"), Some("camera-1.local"), vec![], 0),
            ("p384", include_str!("../tests/csr/p384.pem"), Some("router.home.arpa"), vec!["router.home.arpa", "gw.home.arpa"], 0),
        ];
        for (i, (what, pem, cn, dns, ips)) in files.into_iter().enumerate() {
            let r = cert::Request::from_pem(pem).unwrap_or_else(|| panic!("{what}"));
            assert_eq!(r.common_name.as_deref(), cn, "{what}");
            assert_eq!(r.dns_names, dns, "{what}");
            assert_eq!(r.ip_addrs.len(), ips, "{what}");
            let mut names = r.dns_names.clone();
            if names.is_empty() {
                names.push(r.common_name.clone().unwrap());
            }
            let der = make_server_for("Phai Office CA", &ca.key, &r.spki, &names, &r.ip_addrs, [20 + i as u8; 16], now, 397).unwrap();
            let c = Cert::parse(&der).unwrap();
            assert_eq!(format!("{:?}", c.key), format!("{:?}", r.key), "{what}: the request's key");
            assert!(cert::check_chain(&[der.clone()], &names[0], &roots, now).is_ok(), "{what}");
            // a byte of the request changed: its signature no longer holds
            let body = cert::base64(pem.split("-----").nth(2).unwrap());
            let mut bent = body.clone();
            bent[40] ^= 1;
            assert!(cert::Request::parse(&bent).is_none(), "{what}: changed");
            assert!(cert::Request::parse(&body).is_some());
        }
        assert!(cert::Request::from_pem("-----BEGIN CERTIFICATE REQUEST-----\nAAAA\n-----END CERTIFICATE REQUEST-----").is_none());
        assert!(cert::Request::from_pem("nothing").is_none());
    }

    /// A relay's way of reading (phai-web's HTTPS): `read_one` takes one record and no more, what
    /// came is `buffered` and read without waiting; `false` once the client said close_notify.
    /// The certificate names 300 sites' names, each one matched.
    #[test]
    fn a_record_at_a_time_and_many_names() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let ca = make_ca("Phai Server CA test", key_from([5; 32]), [1; 16], now).unwrap();
        let names: Vec<String> = (0..300).map(|i| format!("site{i}.home.arpa")).collect();
        let srv = make_server("Phai Server CA test", &ca.key, key_from([6; 32]), &names, &["192.168.50.1".parse().unwrap()], [2; 16], now).unwrap();
        let c = Cert::parse(&srv.der).expect("a certificate of 300 names parses");
        assert!(names.iter().all(|n| c.names(n)) && !c.names("other.home.arpa"));
        let cfg = ServerConfig { chain: vec![srv.der.clone(), ca.der.clone()], key: srv.key, alpn: vec!["http/1.1".into()] };
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut t = Tls::accept(s, &cfg).expect("server handshake");
            let mut got = Vec::new();
            // two records written by the client: each read_one takes exactly one
            assert!(t.read_one().unwrap());
            let first = t.buffered();
            let mut buf = vec![0u8; first];
            assert_eq!(t.read(&mut buf).unwrap(), first);
            got.extend(buf);
            assert_eq!(t.buffered(), 0);
            assert!(t.read_one().unwrap());
            let mut buf = vec![0u8; t.buffered()];
            t.read_exact(&mut buf).unwrap();
            got.extend(buf);
            t.write_all(b"ok").unwrap();
            // close_notify: false, and false again after
            assert!(!t.read_one().unwrap());
            assert!(!t.read_one().unwrap());
            (first, got)
        });
        let s = TcpStream::connect(addr).unwrap();
        let roots = vec![Cert::parse(&ca.der).unwrap()];
        let mut c = Tls::connect(s, "site299.home.arpa", Verify::Roots(roots)).expect("client handshake");
        c.write_all(b"one").unwrap();
        c.write_all(b"two!").unwrap();
        let mut back = [0u8; 2];
        c.read_exact(&mut back).unwrap();
        assert_eq!(&back, b"ok");
        let _ = c.close();
        let (first, got) = server.join().unwrap();
        assert_eq!(first, 3);
        assert_eq!(got, b"onetwo!");
    }
}
