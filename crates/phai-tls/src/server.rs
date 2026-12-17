//! TLS 1.3, the server side (RFC 8446), for Phai Server's own HTTPS (blueprint 2.8, ร7):
//! ClientHello read (4.1.2), a HelloRetryRequest when the client sent no key share we take
//! (4.1.4), ServerHello with X25519 or secp256r1, EncryptedExtensions (ALPN, RFC 7301),
//! Certificate, CertificateVerify signed with ECDSA P-256 in constant time (phai-crypto p256),
//! Finished, and the client's Finished checked. Application data then flows through the same
//! `Tls` as the client side's (records, KeyUpdate).

use crate::{derive_secret_with, expand_label_with, suite_hash, u24, Error, Keys, Tls, AES_128_GCM_SHA256, AES_256_GCM_SHA384, CHACHA20_POLY1305_SHA256, HRR_RANDOM, SECP256R1_GROUP, X25519_GROUP};
use phai_crypto::ecdsa::Curve;
use phai_crypto::mac::{hkdf_extract_with, hmac, Digest};
use phai_crypto::{p256, x25519, Sha256};
use std::io::{Read, Write};

/// What the server presents.
#[derive(Clone)]
pub struct ServerConfig {
    /// DER certificates, the server's own first.
    pub chain: Vec<Vec<u8>>,
    /// The P-256 private key of the first certificate.
    pub key: [u8; 32],
    /// Protocols offered by ALPN, the server's preference first (e.g. "http/1.1").
    pub alpn: Vec<String>,
}

/// What a ClientHello says that the server needs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClientHello {
    pub session_id: Vec<u8>,
    pub suites: Vec<u16>,
    pub tls13: bool,
    pub groups: Vec<u16>,
    pub shares: Vec<(u16, Vec<u8>)>,
    pub sig_algs: Vec<u16>,
    pub alpn: Vec<String>,
    pub server_name: Option<String>,
}

fn u16_list(b: &[u8]) -> Vec<u16> {
    b.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c)).collect()
}

/// Reads a ClientHello message (type 1 and its 3-byte length included).
pub fn parse_client_hello(m: &[u8]) -> Option<ClientHello> {
    if m.first() != Some(&1) || m.len() < 4 || u24(&m[1..4]) != m.len() - 4 {
        return None;
    }
    let b = &m[4..];
    let mut p = 2 + 32; // legacy_version, random
    let sid_len = *b.get(p)? as usize;
    let session_id = b.get(p + 1..p + 1 + sid_len)?.to_vec();
    p += 1 + sid_len;
    let cs_len = u16::from_be_bytes([*b.get(p)?, *b.get(p + 1)?]) as usize;
    let suites = u16_list(b.get(p + 2..p + 2 + cs_len)?);
    p += 2 + cs_len;
    let comp_len = *b.get(p)? as usize;
    p += 1 + comp_len;
    let mut ch = ClientHello { session_id, suites, ..ClientHello::default() };
    if p == b.len() {
        return Some(ch); // no extensions: not TLS 1.3, refused by the caller
    }
    let ext_len = u16::from_be_bytes([*b.get(p)?, *b.get(p + 1)?]) as usize;
    let mut e = b.get(p + 2..p + 2 + ext_len)?;
    while e.len() >= 4 {
        let kind = u16::from_be_bytes([e[0], e[1]]);
        let len = u16::from_be_bytes([e[2], e[3]]) as usize;
        let d = e.get(4..4 + len)?;
        match kind {
            0 => {
                // server_name: list of (type, name); host_name is type 0
                if d.len() >= 5 && d[2] == 0 {
                    let n = u16::from_be_bytes([d[3], d[4]]) as usize;
                    ch.server_name = d.get(5..5 + n).map(|s| String::from_utf8_lossy(s).into_owned());
                }
            }
            10 => ch.groups = u16_list(d.get(2..)?),
            13 => ch.sig_algs = u16_list(d.get(2..)?),
            16 => {
                let mut q = d.get(2..)?;
                while let Some(&n) = q.first() {
                    ch.alpn.push(String::from_utf8_lossy(q.get(1..1 + n as usize)?).into_owned());
                    q = &q[1 + n as usize..];
                }
            }
            43 => ch.tls13 = d.get(1..).map(u16_list).unwrap_or_default().contains(&0x0304),
            51 => {
                let mut q = d.get(2..)?;
                while q.len() >= 4 {
                    let g = u16::from_be_bytes([q[0], q[1]]);
                    let n = u16::from_be_bytes([q[2], q[3]]) as usize;
                    ch.shares.push((g, q.get(4..4 + n)?.to_vec()));
                    q = &q[4 + n..];
                }
            }
            _ => {}
        }
        e = &e[4 + len..];
    }
    Some(ch)
}

fn ext(out: &mut Vec<u8>, kind: u16, body: &[u8]) {
    out.extend_from_slice(&kind.to_be_bytes());
    out.extend_from_slice(&(body.len() as u16).to_be_bytes());
    out.extend_from_slice(body);
}

fn handshake(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut m = vec![kind, (body.len() >> 16) as u8, (body.len() >> 8) as u8, body.len() as u8];
    m.extend_from_slice(body);
    m
}

/// The ServerHello (or, with `random` = HRR_RANDOM, the HelloRetryRequest) body's message.
pub fn server_hello(random: &[u8; 32], session_id: &[u8], suite: u16, key_share: &[u8]) -> Vec<u8> {
    let mut b = vec![3, 3];
    b.extend_from_slice(random);
    b.push(session_id.len() as u8);
    b.extend_from_slice(session_id);
    b.extend_from_slice(&suite.to_be_bytes());
    b.push(0);
    let mut exts = Vec::new();
    ext(&mut exts, 43, &[3, 4]);
    ext(&mut exts, 51, key_share);
    b.extend_from_slice(&(exts.len() as u16).to_be_bytes());
    b.extend_from_slice(&exts);
    handshake(2, &b)
}

/// The suite: the client's order, among ours.
/// The server's own order (RFC 8446 4.1.1 lets it choose among the client's): ChaCha20-Poly1305
/// first, since phai-crypto's AES is constant-time software, about ten times slower (measured on
/// Phai Server, 2026-12-10: 20 MiB over HTTPS in 0.6 s with ChaCha20, 6.9 s with AES-128-GCM);
/// then the AES suites in the client's order.
fn pick_suite(ch: &ClientHello) -> Option<u16> {
    if ch.suites.contains(&CHACHA20_POLY1305_SHA256) {
        return Some(CHACHA20_POLY1305_SHA256);
    }
    ch.suites.iter().copied().find(|s| [AES_128_GCM_SHA256, AES_256_GCM_SHA384].contains(s))
}

#[cfg(test)]
#[test]
fn chacha20_chosen_first() {
    let ch = |suites: &[u16]| ClientHello { suites: suites.to_vec(), ..ClientHello::default() };
    assert_eq!(pick_suite(&ch(&[AES_256_GCM_SHA384, AES_128_GCM_SHA256, CHACHA20_POLY1305_SHA256])), Some(CHACHA20_POLY1305_SHA256));
    assert_eq!(pick_suite(&ch(&[AES_256_GCM_SHA384, AES_128_GCM_SHA256])), Some(AES_256_GCM_SHA384));
    assert_eq!(pick_suite(&ch(&[0x1305])), None);
}

fn alert<S: Read + Write>(t: &mut Tls<S>, code: u8) {
    let _ = t.write_record(21, &[2, code], 0x0303);
}

fn random32() -> std::io::Result<[u8; 32]> {
    crate::random::<32>()
}

impl<S: Read + Write> Tls<S> {
    /// The server's handshake over `io`; a `Tls` for the application data after it.
    pub fn accept(io: S, cfg: &ServerConfig) -> Result<Tls<S>, Error> {
        Tls::accept_with(io, cfg, false)
    }

    /// The same, asking the client for its certificate (4.3.2, บร4: a machine's). A client may send
    /// none; one it sends must be proven by its CertificateVerify (4.4.3), and is then in
    /// `certificates` for the program to judge (cert::check_client: its CA, dates, revocation).
    pub fn accept_asking(io: S, cfg: &ServerConfig) -> Result<Tls<S>, Error> {
        Tls::accept_with(io, cfg, true)
    }

    fn accept_with(io: S, cfg: &ServerConfig, ask: bool) -> Result<Tls<S>, Error> {
        let mut t = Tls::empty(io, String::new());
        let mut m = t.handshake_message()?;
        let mut ch = parse_client_hello(&m).ok_or(Error::Protocol("a ClientHello that does not parse".into()))?;
        if !ch.tls13 {
            alert(&mut t, 70); // protocol_version
            return Err(Error::Protocol("the client does not speak TLS 1.3".into()));
        }
        if !ch.sig_algs.contains(&0x0403) {
            alert(&mut t, 40); // handshake_failure
            return Err(Error::Protocol("the client takes no ecdsa_secp256r1_sha256".into()));
        }
        let suite = pick_suite(&ch).ok_or_else(|| {
            alert(&mut t, 40);
            Error::Protocol("no cipher suite in common".into())
        })?;
        let h = suite_hash(suite);
        let mut transcript = Digest::new(h);
        let take = |ch: &ClientHello| {
            ch.shares.iter().find(|(g, k)| *g == X25519_GROUP && k.len() == 32).or_else(|| ch.shares.iter().find(|(g, k)| *g == SECP256R1_GROUP && k.len() == 65)).cloned()
        };
        let mut share = take(&ch);
        if share.is_none() {
            // HelloRetryRequest (4.1.4): ask for a group we take; the transcript then begins with
            // the message_hash of the first ClientHello (4.4.1)
            let group = if ch.groups.contains(&X25519_GROUP) {
                X25519_GROUP
            } else if ch.groups.contains(&SECP256R1_GROUP) {
                SECP256R1_GROUP
            } else {
                alert(&mut t, 40);
                return Err(Error::Protocol("no key exchange group in common".into()));
            };
            let first_hash = h.digest(&m);
            let mut mh = vec![254, 0, 0, first_hash.len() as u8];
            mh.extend_from_slice(&first_hash);
            transcript.update(&mh);
            let hrr = server_hello(&HRR_RANDOM, &ch.session_id, suite, &group.to_be_bytes());
            transcript.update(&hrr);
            t.write_record(22, &hrr, 0x0303)?;
            if !ch.session_id.is_empty() {
                t.write_raw(20, &[1], 0x0303)?;
            }
            m = t.handshake_message()?;
            ch = parse_client_hello(&m).ok_or(Error::Protocol("a second ClientHello that does not parse".into()))?;
            share = take(&ch).filter(|(g, _)| *g == group);
            if share.is_none() || pick_suite(&ch) != Some(suite) {
                alert(&mut t, 47); // illegal_parameter
                return Err(Error::Protocol("the second ClientHello did not follow the retry".into()));
            }
        }
        transcript.update(&m);
        let (group, peer) = share.unwrap();
        let (our_share, shared) = if group == X25519_GROUP {
            let private = random32()?;
            let peer: [u8; 32] = peer.try_into().unwrap();
            let s = x25519::x25519(&private, &peer);
            if s == [0u8; 32] {
                alert(&mut t, 47);
                return Err(Error::Protocol("an X25519 share of low order".into()));
            }
            (x25519::public(&private).to_vec(), s.to_vec())
        } else {
            let c = Curve::p256();
            let r = random32()?;
            let secret = c.secret(&r).ok_or(Error::Protocol("no P-256 secret".into()))?;
            let s = c.shared(&secret, &peer).ok_or_else(|| {
                alert(&mut t, 47);
                Error::Protocol("a P-256 share not on the curve".into())
            })?;
            (c.public(&secret), s)
        };
        let mut ks = group.to_be_bytes().to_vec();
        ks.extend_from_slice(&(our_share.len() as u16).to_be_bytes());
        ks.extend_from_slice(&our_share);
        let sh = server_hello(&random32()?, &ch.session_id, suite, &ks);
        transcript.update(&sh);
        t.write_record(22, &sh, 0x0303)?;
        if !ch.session_id.is_empty() {
            t.write_raw(20, &[1], 0x0303)?; // middlebox compatibility (D.4)
        }
        t.suite = suite;
        t.group = group;
        // the key schedule (7.1)
        let zeros = vec![0u8; h.len()];
        let early = hkdf_extract_with(h, &[], &zeros);
        let empty_hash = h.digest(&[]);
        let derived = derive_secret_with(h, &early, "derived", &empty_hash);
        let hs = hkdf_extract_with(h, &derived, &shared);
        let th = transcript.clone().finish();
        let c_hs = derive_secret_with(h, &hs, "c hs traffic", &th);
        let s_hs = derive_secret_with(h, &hs, "s hs traffic", &th);
        t.write_keys = Some(Keys::new(suite, &s_hs));
        // EncryptedExtensions: ALPN when the client offered one of ours (our preference)
        let chosen = cfg.alpn.iter().find(|p| ch.alpn.contains(p)).cloned();
        let mut ee_ext = Vec::new();
        if let Some(p) = &chosen {
            let mut list = vec![p.len() as u8];
            list.extend_from_slice(p.as_bytes());
            let mut body = (list.len() as u16).to_be_bytes().to_vec();
            body.extend_from_slice(&list);
            ext(&mut ee_ext, 16, &body);
        }
        let mut ee = (ee_ext.len() as u16).to_be_bytes().to_vec();
        ee.extend_from_slice(&ee_ext);
        let ee = handshake(8, &ee);
        transcript.update(&ee);
        t.write_record(22, &ee, 0x0303)?;
        // CertificateRequest (4.3.2): an empty context, signature_algorithms ecdsa_secp256r1_sha256
        if ask {
            let mut cr_ext = Vec::new();
            ext(&mut cr_ext, 13, &[0, 2, 0x04, 0x03]);
            let mut body = vec![0];
            body.extend_from_slice(&(cr_ext.len() as u16).to_be_bytes());
            body.extend_from_slice(&cr_ext);
            let cr = handshake(13, &body);
            transcript.update(&cr);
            t.write_record(22, &cr, 0x0303)?;
        }
        // Certificate (4.4.2): empty context, each certificate with no extensions
        let mut list = Vec::new();
        for c in &cfg.chain {
            list.extend_from_slice(&[(c.len() >> 16) as u8, (c.len() >> 8) as u8, c.len() as u8]);
            list.extend_from_slice(c);
            list.extend_from_slice(&[0, 0]);
        }
        let mut body = vec![0, (list.len() >> 16) as u8, (list.len() >> 8) as u8, list.len() as u8];
        body.extend_from_slice(&list);
        let cm = handshake(11, &body);
        transcript.update(&cm);
        t.write_record(22, &cm, 0x0303)?;
        // CertificateVerify (4.4.3): 64 spaces, the context string, a zero, the transcript hash
        let mut content = vec![0x20u8; 64];
        content.extend_from_slice(b"TLS 1.3, server CertificateVerify\0");
        content.extend_from_slice(&transcript.clone().finish());
        let (r, s) = p256::sign(&cfg.key, &Sha256::digest(&content)).ok_or(Error::Protocol("the server key is not a P-256 key".into()))?;
        let sig = p256::der_signature(&r, &s);
        let mut cv = vec![0x04, 0x03];
        cv.extend_from_slice(&(sig.len() as u16).to_be_bytes());
        cv.extend_from_slice(&sig);
        let cv = handshake(15, &cv);
        transcript.update(&cv);
        t.write_record(22, &cv, 0x0303)?;
        // Finished
        let fk = expand_label_with(h, &s_hs, "finished", &[], h.len());
        let fin = handshake(20, &hmac(h, &fk, &transcript.clone().finish()));
        transcript.update(&fin);
        t.write_record(22, &fin, 0x0303)?;
        let th_sf = transcript.clone().finish();
        let derived2 = derive_secret_with(h, &hs, "derived", &empty_hash);
        let master = hkdf_extract_with(h, &derived2, &zeros);
        let c_ap = derive_secret_with(h, &master, "c ap traffic", &th_sf);
        let s_ap = derive_secret_with(h, &master, "s ap traffic", &th_sf);
        t.write_keys = Some(Keys::new(suite, &s_ap));
        // the client's Finished, under its handshake keys
        t.read_keys = Some(Keys::new(suite, &c_hs));
        let mut cf = t.handshake_message()?;
        if ask {
            if cf.first() != Some(&11) || cf.get(4) != Some(&0) {
                alert(&mut t, 10); // unexpected_message
                return Err(Error::Protocol("no Certificate from the client after a CertificateRequest".into()));
            }
            let chain = crate::parse_certificates(&cf[4..]);
            transcript.update(&cf);
            if !chain.is_empty() {
                let leaf = crate::cert::Cert::parse(&chain[0]).ok_or_else(|| {
                    alert(&mut t, 42); // bad_certificate
                    Error::Protocol("a client certificate that does not parse".into())
                })?;
                let cv = t.handshake_message()?;
                let mut content = vec![0x20u8; 64];
                content.extend_from_slice(b"TLS 1.3, client CertificateVerify\0");
                content.extend_from_slice(&transcript.clone().finish());
                let b = cv.get(4..).unwrap_or(&[]);
                let ok = cv.first() == Some(&15) && b.len() >= 4 && b[..2] == [0x04, 0x03] && {
                    let len = u16::from_be_bytes([b[2], b[3]]) as usize;
                    b.get(4..4 + len).is_some_and(|sig| crate::cert::verify(&leaf.key, crate::cert::SigAlg::Ecdsa(phai_crypto::rsa::Hash::Sha256), &content, sig))
                };
                if !ok {
                    alert(&mut t, 51);
                    return Err(Error::BadCertificateVerify);
                }
                transcript.update(&cv);
                t.certificates = chain;
            }
            cf = t.handshake_message()?;
        }
        let th_cf = transcript.clone().finish();
        let fk = expand_label_with(h, &c_hs, "finished", &[], h.len());
        if cf.first() != Some(&20) || !crate::same(&hmac(h, &fk, &th_cf), cf.get(4..).unwrap_or(&[])) {
            alert(&mut t, 51); // decrypt_error
            return Err(Error::BadFinished);
        }
        t.read_keys = Some(Keys::new(suite, &c_ap));
        t.hs_done = true;
        t.read_secret = c_ap;
        t.write_secret = s_ap;
        t.alpn = chosen;
        Ok(t)
    }
}
