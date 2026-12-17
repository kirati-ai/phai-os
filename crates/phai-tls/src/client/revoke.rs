//! Whether a server's certificate was revoked: OCSP (RFC 6960), stapled by the server in its
//! handshake (RFC 6066 8, RFC 8446 4.4.2.1) or asked of the responder its certificate names, then
//! the CA's CRL (RFC 5280 5), kept in memory until its nextUpdate.
//!
//! A "revoked" answer, proven by the issuer's signature (or a responder it delegated to,
//! id-kp-OCSPSigning, RFC 6960 4.2.2.2), refuses the connection. When nobody can be asked (no
//! network, a responder down, a CRL too big), [`Revocation::Soft`] lets it through as browsers do,
//! [`Revocation::Hard`] refuses it. The server's own certificate is checked, not the CAs above it.
//!
//! What if: a responder that never answers (3 s to connect, 4 s a read, 8 s in all for each), an
//! answer that is old (thisUpdate in the future or nextUpdate past, 5 minutes' leeway) or about
//! another certificate or signed by someone else (not taken), a CRL of tens of megabytes (32 MB at
//! most; kept as the serials only), thousands of connections to one site (the answer and the CRL
//! cached until their nextUpdate, at most 256 of each, the oldest dropped).

use crate::client::der::{items, take, time, tlv, whole};
use crate::cert::{self, Cert};

/// id-kp-OCSPSigning (RFC 6960 4.2.2.2).
const OCSP_SIGNING: &str = "1.3.6.1.5.5.7.3.9";
use phai_crypto::mac::Hash;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How far a connection goes on what is known about revocation.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Revocation {
    /// Not asked.
    Off,
    /// Revoked refuses; nobody to ask lets it through (as browsers do).
    #[default]
    Soft,
    /// Revoked refuses, and so does nobody to ask.
    Hard,
}

/// What an OCSP answer or a CRL says of one certificate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    Good,
    Revoked,
    Unknown,
}

const LEEWAY: i64 = 300;
const SHA1: &[u8] = &[0x2b, 0x0e, 0x03, 0x02, 0x1a];
const SHA256: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];
const BASIC: &[u8] = &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x30, 0x01, 0x01];
const MAX_CRL: usize = 32 << 20;
const MAX_CACHE: usize = 256;

/// Checks `leaf` (issued by `issuer`) with what is at hand: the server's stapled answer first,
/// then its responders, then its CRLs. Err: `Problem::Revoked`, or (Hard) `Problem::RevocationUnknown`
/// when nobody could be asked; what was asked and answered goes to PHAI_TLS_DEBUG's log.
pub fn check(leaf: &Cert, issuer: &Cert, staple: Option<&[u8]>, now: i64, mode: Revocation) -> Result<(), crate::cert::Problem> {
    if mode == Revocation::Off {
        return Ok(());
    }
    let say = |m: String| {
        if crate::client::debug() {
            eprintln!("phai-tls revocation {}: {m}", leaf.name());
        }
    };
    let revoked = |how: &str| {
        say(format!("revoked ({how})"));
        Err(crate::cert::Problem::Revoked)
    };
    let mut asked = false;
    if let Some(st) = staple.and_then(|s| ocsp_status(s, leaf, issuer, now)) {
        say(format!("stapled {:?}", st.0));
        match st.0 {
            Status::Good => return Ok(()),
            Status::Revoked => return revoked("OCSP stapled"),
            Status::Unknown => {}
        }
    }
    let key = cache_key(leaf, issuer);
    if let Some(st) = OCSP_CACHE.lock().ok().and_then(|c| c.get(&key).filter(|(_, until)| *until > now).map(|(s, _)| *s)) {
        return if st == Status::Revoked { revoked("OCSP") } else { Ok(()) };
    }
    for url in &leaf.ocsp {
        let Some(answer) = fetch(url, Some(&ocsp_request(leaf, issuer)), 64 << 10) else { continue };
        asked = true;
        let got = ocsp_status(&answer, leaf, issuer, now);
        say(format!("OCSP {url}: {:?}", got.map(|g| g.0)));
        if let Some((st, until)) = got {
            remember(&OCSP_CACHE, key.clone(), (st, until.unwrap_or(now + 3600)));
            match st {
                Status::Good => return Ok(()),
                Status::Revoked => return revoked("OCSP"),
                Status::Unknown => {}
            }
        }
    }
    for url in &leaf.crl {
        let hit = CRL_CACHE.lock().ok().and_then(|c| c.get(url).filter(|(_, until)| *until > now).map(|(set, _)| set.contains(&leaf.serial)));
        let in_list = match hit {
            Some(h) => h,
            None => {
                let Some(body) = fetch(url, None, MAX_CRL) else { continue };
                let Some((set, until)) = crl_serials(&body, issuer, now) else { continue };
                let h = set.contains(&leaf.serial);
                remember(&CRL_CACHE, url.clone(), (set, until));
                h
            }
        };
        say(format!("CRL {url}: {}", if in_list { "listed" } else { "not listed" }));
        return if in_list { revoked("CRL") } else { Ok(()) };
    }
    say(format!("nobody answered (OCSP {:?}, CRL {:?}, asked {asked})", leaf.ocsp, leaf.crl));
    match mode {
        Revocation::Hard => Err(crate::cert::Problem::RevocationUnknown),
        _ => Ok(()),
    }
}

type Cache<V> = std::sync::LazyLock<Mutex<HashMap<String, V>>>;
static OCSP_CACHE: Cache<(Status, i64)> = std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
static CRL_CACHE: Cache<(HashSet<Vec<u8>>, i64)> = std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

fn remember<V>(c: &Cache<(V, i64)>, k: String, v: (V, i64)) {
    if let Ok(mut c) = c.lock() {
        if c.len() >= MAX_CACHE && !c.contains_key(&k) {
            // the one that ends soonest goes
            if let Some(old) = c.iter().min_by_key(|(_, (_, until))| *until).map(|(k, _)| k.clone()) {
                c.remove(&old);
            }
        }
        c.insert(k, v);
    }
}

fn cache_key(leaf: &Cert, issuer: &Cert) -> String {
    let h = Hash::Sha256.digest(&[issuer.key_bits(), &leaf.serial[..]].concat());
    h.iter().map(|b| format!("{b:02x}")).collect()
}

fn der(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut v = vec![tag];
    let n = body.len();
    if n < 0x80 {
        v.push(n as u8);
    } else if n < 0x100 {
        v.extend_from_slice(&[0x81, n as u8]);
    } else {
        v.extend_from_slice(&[0x82, (n >> 8) as u8, n as u8]);
    }
    v.extend_from_slice(body);
    v
}

/// The CertID of `leaf` (RFC 6960 4.1.1) with SHA-1, as every responder takes it.
fn cert_id(leaf: &Cert, issuer: &Cert) -> Vec<u8> {
    let alg = der(0x30, &[der(0x06, SHA1), vec![0x05, 0x00]].concat());
    let name = der(0x04, &phai_crypto::md::sha1(leaf.issuer()));
    let key = der(0x04, &phai_crypto::md::sha1(issuer.key_bits()));
    der(0x30, &[alg, name, key, der(0x02, &leaf.serial)].concat())
}

/// An OCSPRequest for one certificate, no nonce (cached answers are what responders give).
pub fn ocsp_request(leaf: &Cert, issuer: &Cert) -> Vec<u8> {
    let req = der(0x30, &cert_id(leaf, issuer));
    der(0x30, &der(0x30, &der(0x30, &req)))
}

/// What an OCSPResponse says of `leaf`, and until when, when it is one, signed by the issuer or
/// its delegate, fresh, and about this certificate; None otherwise.
pub fn ocsp_status(resp: &[u8], leaf: &Cert, issuer: &Cert, now: i64) -> Option<(Status, Option<i64>)> {
    let (body, _) = take(resp, 0x30)?;
    let (st, r) = take(body, 0x0a)?;
    if st != [0] {
        return None;
    }
    let (rb, _) = take(r, 0xa0)?;
    let (rb, _) = take(rb, 0x30)?;
    let (typ, r) = take(rb, 0x06)?;
    if typ != BASIC {
        return None;
    }
    let (basic, _) = take(r, 0x04)?;
    let (basic, _) = take(basic, 0x30)?;
    let (tbs_whole, r) = whole(basic)?;
    let (alg, r) = take(r, 0x30)?;
    take(alg, 0x06)?;
    let (sig, r) = take(r, 0x03)?;
    let sig = sig.get(1..)?;
    // who signed: the issuer, or a certificate it issued for OCSP signing
    let mut ok = cert::verify_by(alg, &issuer.key, tbs_whole, sig);
    if !ok {
        if let Some((certs, _)) = take(r, 0xa0) {
            let (list, _) = take(certs, 0x30)?;
            let mut rest = list;
            while let Some((one, more)) = whole(rest) {
                rest = more;
                let Some(c) = Cert::parse(one) else { continue };
                let delegated = c.issuer() == issuer.subject() && c.signed_by(issuer) && c.ext_key_usage.as_ref().is_some_and(|e| e.iter().any(|o| o == OCSP_SIGNING)) && now >= c.not_before - LEEWAY && now <= c.not_after + LEEWAY;
                if delegated && cert::verify_by(alg, &c.key, tbs_whole, sig) {
                    ok = true;
                    break;
                }
            }
        }
    }
    if !ok {
        return None;
    }
    let (tbs, _) = take(tbs_whole, 0x30)?;
    let mut r = tbs;
    if r.first() == Some(&0xa0) {
        r = tlv(r)?.2;
    }
    r = tlv(r)?.2; // responderID
    r = tlv(r)?.2; // producedAt
    let (responses, _) = take(r, 0x30)?;
    for (_, single) in items(responses)? {
        let (id, r) = take(single, 0x30)?;
        if !same_cert(id, leaf, issuer) {
            continue;
        }
        let (st_tag, _, r) = tlv(r)?;
        let (t_tag, t, r) = tlv(r)?;
        let this = time(t_tag, t)?;
        let next = match tlv(r) {
            Some((0xa0, n, _)) => {
                let (nt, nb, _) = tlv(n)?;
                Some(time(nt, nb)?)
            }
            _ => None,
        };
        if this > now + LEEWAY || next.is_some_and(|n| n < now - LEEWAY) {
            return None;
        }
        let status = match st_tag {
            0x80 => Status::Good,
            0xa1 => Status::Revoked,
            _ => Status::Unknown,
        };
        return Some((status, next));
    }
    None
}

/// Whether a CertID names `leaf`: its serial, and the issuer's name and key by the hash it uses.
fn same_cert(id: &[u8], leaf: &Cert, issuer: &Cert) -> bool {
    let f = || -> Option<bool> {
        let (alg, r) = take(id, 0x30)?;
        let (oid, _) = take(alg, 0x06)?;
        // CertID names its hash: SHA-1 (RFC 6960 4.1.1, what OCSP responders mostly use) or SHA-256
        let h: fn(&[u8]) -> Vec<u8> = if oid == SHA1 {
            |b| phai_crypto::md::sha1(b).to_vec()
        } else if oid == SHA256 {
            |b| Hash::Sha256.digest(b)
        } else {
            return Some(false);
        };
        let (name, r) = take(r, 0x04)?;
        let (key, r) = take(r, 0x04)?;
        let (serial, _) = take(r, 0x02)?;
        Some(serial == leaf.serial.as_slice() && name == h(leaf.issuer()).as_slice() && key == h(issuer.key_bits()).as_slice())
    };
    f().unwrap_or(false)
}

/// The serials a CRL lists and its nextUpdate, when it is `issuer`'s, signed by it, and current.
pub fn crl_serials(crl: &[u8], issuer: &Cert, now: i64) -> Option<(HashSet<Vec<u8>>, i64)> {
    let (body, _) = take(crl, 0x30)?;
    let (tbs_whole, r) = whole(body)?;
    let (alg, r) = take(r, 0x30)?;
    take(alg, 0x06)?;
    let (sig, _) = take(r, 0x03)?;
    if !cert::verify_by(alg, &issuer.key, tbs_whole, sig.get(1..)?) {
        return None;
    }
    let (tbs, _) = take(tbs_whole, 0x30)?;
    let mut r = tbs;
    if r.first() == Some(&0x02) {
        r = tlv(r)?.2;
    }
    r = tlv(r)?.2; // signature algorithm
    let (name, r) = whole(r)?;
    if name != issuer.subject() {
        return None;
    }
    let (tt, t, r) = tlv(r)?;
    let this = time(tt, t)?;
    let mut r = r;
    let mut next = this + 86400;
    if let Some((nt, n, rest)) = tlv(r) {
        if nt == 0x17 || nt == 0x18 {
            next = time(nt, n)?;
            r = rest;
        }
    }
    if this > now + LEEWAY || next < now - LEEWAY {
        return None;
    }
    let mut set = HashSet::new();
    if let Some((0x30, list, _)) = tlv(r) {
        let mut rest = list;
        while let Some((_, entry, more)) = tlv(rest) {
            rest = more;
            if let Some((serial, _)) = take(entry, 0x02) {
                set.insert(serial.to_vec());
            }
        }
    }
    Some((set, next))
}

/// One http:// exchange (OCSP and CRLs are served over plain HTTP: RFC 6960 A.1, RFC 5280 4.2.1.13;
/// their own signatures protect them): the body of a 200, or None.
fn fetch(url: &str, post: Option<&[u8]>, limit: usize) -> Option<Vec<u8>> {
    let rest = url.strip_prefix("http://")?;
    let (auth, path) = rest.find('/').map_or((rest, "/"), |i| (&rest[..i], &rest[i..]));
    let (host, port) = match auth.rsplit_once(':') {
        Some((h, p)) if !h.contains(']') || h.ends_with(']') => (h.trim_start_matches('[').trim_end_matches(']'), p.parse().ok()?),
        _ => (auth, 80u16),
    };
    let start = Instant::now();
    let total = Duration::from_secs(8);
    let addr = (host, port).to_socket_addrs().ok()?.next()?;
    let mut t = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).ok()?;
    t.set_read_timeout(Some(Duration::from_secs(4))).ok()?;
    t.set_write_timeout(Some(Duration::from_secs(4))).ok()?;
    let mut req = match post {
        Some(b) => format!("POST {path} HTTP/1.1\r\nHost: {auth}\r\nContent-Type: application/ocsp-request\r\nContent-Length: {}\r\n", b.len()),
        None => format!("GET {path} HTTP/1.1\r\nHost: {auth}\r\n"),
    }
    .into_bytes();
    req.extend_from_slice(b"User-Agent: phai-tls\r\nConnection: close\r\n\r\n");
    req.extend_from_slice(post.unwrap_or(&[]));
    t.write_all(&req).ok()?;
    let mut got = Vec::new();
    let mut buf = [0u8; 16384];
    loop {
        if start.elapsed() > total || got.len() > limit + 65536 {
            return None;
        }
        let n = t.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        got.extend_from_slice(&buf[..n]);
    }
    let end = got.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&got[..end]).to_ascii_lowercase();
    if head.split_whitespace().nth(1) != Some("200") {
        return None;
    }
    let mut body = got[end + 4..].to_vec();
    if head.contains("transfer-encoding: chunked") {
        let mut out = Vec::new();
        let mut at = 0;
        loop {
            let line_end = at + body[at..].windows(2).position(|w| w == b"\r\n")?;
            let size = usize::from_str_radix(String::from_utf8_lossy(&body[at..line_end]).split(';').next()?.trim(), 16).ok()?;
            if size == 0 {
                break;
            }
            let from = line_end + 2;
            out.extend_from_slice(body.get(from..from + size)?);
            at = from + size + 2;
        }
        body = out;
    } else if let Some(len) = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()) {
        body.truncate(len);
    }
    (body.len() <= limit).then_some(body)
}
