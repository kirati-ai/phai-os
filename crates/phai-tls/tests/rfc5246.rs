//! phai-tls's certificate, part 1.1: TLS 1.2 (RFC 5246), the asking side only, clause by clause.
//! The server here is written in the test from the RFC (ECDHE with ECDSA, AES-GCM of RFC 5288/5289
//! and ChaCha20-Poly1305 of RFC 7905, the extended master secret of RFC 7627), over a real
//! loopback TCP connection, with a twist for each clause: it signs the wrong thing, sends a wrong
//! Finished, a point off the curve, an extension never asked for... and the client
//! (`phai_tls::connect`) must refuse each one, and connect when nothing is twisted. The table
//! that maps every clause to its test: docs/cert/phai-tls.md, 1.1.

use phai_crypto::ecdsa::Curve;
use phai_crypto::mac::Hash;
use phai_crypto::{aes, chacha, p256, x25519};
use phai_tls::client::prf;
use phai_tls::cert::Cert;
use phai_tls::x509::{make_ca, make_server};
use phai_tls::{Config, Revocation, Versions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

/// What the server does differently from the RFC (none: it follows it).
#[derive(Clone, Default)]
struct Twist {
    suite: Option<u16>,
    version: Option<u16>,
    x25519: bool,
    downgrade: bool,
    no_ems: bool,
    extra: Option<(u16, Vec<u8>)>,
    twice: bool,
    reneg: Option<Vec<u8>>,
    alpn: Option<&'static str>,
    bad_signature: bool,
    point: Option<Vec<u8>>,
    key_exchange_first: bool,
    no_certificate: bool,
    bad_finished: bool,
    hello_request: bool,
    tamper_data: bool,
    alert_instead: Option<u8>,
    /// A NewSessionTicket (RFC 5077 3.3) before the server's change_cipher_spec.
    ticket: bool,
}

const NOW: i64 = 1_780_000_000; // 2026

struct Pki {
    ca: Vec<u8>,
    leaf: Vec<u8>,
    key: [u8; 32],
}

fn pki() -> Pki {
    let ca = make_ca("Phai Test CA", [7; 32], [1; 16], NOW).expect("CA");
    let srv = make_server("Phai Test CA", &ca.key, [9; 32], &["localhost".to_string()], &[], [2; 16], NOW).expect("server cert");
    Pki { ca: ca.der, leaf: srv.der, key: srv.key }
}

fn read_record(s: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    s.read_exact(&mut head).ok()?;
    let mut body = vec![0u8; u16::from_be_bytes([head[3], head[4]]) as usize];
    s.read_exact(&mut body).ok()?;
    Some((head[0], body))
}

fn plain(typ: u8, body: &[u8]) -> Vec<u8> {
    let mut r = vec![typ, 3, 3];
    r.extend_from_slice(&(body.len() as u16).to_be_bytes());
    r.extend_from_slice(body);
    r
}

fn msg(typ: u8, body: &[u8]) -> Vec<u8> {
    let mut m = vec![typ];
    m.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
    m.extend_from_slice(body);
    m
}

fn v16(b: &[u8]) -> Vec<u8> {
    let mut v = (b.len() as u16).to_be_bytes().to_vec();
    v.extend_from_slice(b);
    v
}

/// ECDSA's (r, s) as DER (RFC 5480's Ecdsa-Sig-Value).
fn der_sig(r: &[u8], s: &[u8]) -> Vec<u8> {
    let int = |x: &[u8]| {
        let mut x: Vec<u8> = x.iter().copied().skip_while(|&b| b == 0).collect();
        if x.first().is_none_or(|&b| b & 0x80 != 0) {
            x.insert(0, 0);
        }
        let mut v = vec![2, x.len() as u8];
        v.extend_from_slice(&x);
        v
    };
    let body = [int(r), int(s)].concat();
    let mut v = vec![0x30, body.len() as u8];
    v.extend_from_slice(&body);
    v
}

/// One direction's record protection as RFC 5288 (GCM: 4 bytes of IV, 8 sent) and RFC 7905
/// (ChaCha20: 12 bytes of IV XORed with the sequence number) say, the sequence number and the
/// header in the additional data (RFC 5246 6.2.3.3).
struct Rec {
    chacha: bool,
    key: Vec<u8>,
    iv: Vec<u8>,
    seq: u64,
}

impl Rec {
    fn nonce(&self) -> [u8; 12] {
        let mut n = [0u8; 12];
        if self.chacha {
            n.copy_from_slice(&self.iv);
            for (i, b) in self.seq.to_be_bytes().iter().enumerate() {
                n[4 + i] ^= b;
            }
        } else {
            n[..4].copy_from_slice(&self.iv);
            n[4..].copy_from_slice(&self.seq.to_be_bytes());
        }
        n
    }
    fn aad(&self, typ: u8, len: usize) -> Vec<u8> {
        let mut a = self.seq.to_be_bytes().to_vec();
        a.extend_from_slice(&[typ, 3, 3, (len >> 8) as u8, len as u8]);
        a
    }
    fn seal(&mut self, typ: u8, data: &[u8]) -> Vec<u8> {
        let (n, aad) = (self.nonce(), self.aad(typ, data.len()));
        let body = if self.chacha {
            chacha::seal(&self.key.clone().try_into().unwrap(), &n, &aad, data)
        } else {
            [&n[4..], &aes::gcm_seal(&self.key, &n, &aad, data)[..]].concat()
        };
        self.seq += 1;
        plain(typ, &body)
    }
    fn open(&mut self, typ: u8, body: &[u8]) -> Option<Vec<u8>> {
        let mut n = self.nonce();
        let ct = if self.chacha {
            body
        } else {
            n[4..].copy_from_slice(body.get(..8)?);
            &body[8..]
        };
        let aad = self.aad(typ, ct.len().checked_sub(16)?);
        let out = if self.chacha { chacha::open(&self.key.clone().try_into().ok()?, &n, &aad, ct) } else { aes::gcm_open(&self.key, &n, &aad, ct) };
        self.seq += 1;
        out
    }
}

/// What the server saw of the client: its hello's extension types, and how it ended.
struct Seen {
    hello_types: Vec<u16>,
    hello_suites: Vec<u16>,
    ended: String,
}

fn extension_types(ch: &[u8]) -> (Vec<u16>, Vec<u16>) {
    let b = &ch[4..];
    let mut p = 2 + 32;
    p += 1 + b[p] as usize;
    let n = u16::from_be_bytes([b[p], b[p + 1]]) as usize;
    let suites = b[p + 2..p + 2 + n].chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    p += 2 + n;
    p += 1 + b[p] as usize;
    let end = p + 2 + u16::from_be_bytes([b[p], b[p + 1]]) as usize;
    p += 2;
    let mut types = Vec::new();
    while p + 4 <= end {
        types.push(u16::from_be_bytes([b[p], b[p + 1]]));
        p += 4 + u16::from_be_bytes([b[p + 2], b[p + 3]]) as usize;
    }
    (types, suites)
}

/// The TLS 1.2 server: one connection, the handshake with `tw`'s twist, then one line echoed.
fn server(s: &mut TcpStream, pki: &Pki, tw: &Twist) -> Seen {
    let mut seen = Seen { hello_types: Vec::new(), hello_suites: Vec::new(), ended: String::new() };
    let Some((22, ch)) = read_record(s) else {
        seen.ended = "no hello".into();
        return seen;
    };
    (seen.hello_types, seen.hello_suites) = extension_types(&ch);
    if let Some(a) = tw.alert_instead {
        let _ = s.write_all(&plain(21, &[2, a]));
        seen.ended = "alert sent".into();
        return seen;
    }
    let client_random = ch[6..38].to_vec();
    let suite = tw.suite.unwrap_or(0xc02b);
    let (h, kl, il, chacha) = match suite {
        0xc02c => (Hash::Sha384, 32, 4, false),
        0xcca9 => (Hash::Sha256, 32, 12, true),
        _ => (Hash::Sha256, 16, 4, false),
    };
    let mut server_random = [0x5au8; 32];
    if tw.downgrade {
        server_random[24..].copy_from_slice(b"DOWNGRD\x01");
    }
    let mut exts = Vec::new();
    let mut ext = |t: u16, b: &[u8]| {
        exts.extend_from_slice(&t.to_be_bytes());
        exts.extend_from_slice(&v16(b));
    };
    if !tw.no_ems {
        ext(23, &[]);
    }
    ext(0xff01, tw.reneg.as_deref().unwrap_or(&[0]));
    ext(11, &[1, 0]);
    if tw.twice {
        ext(11, &[1, 0]);
    }
    if let Some(p) = tw.alpn {
        let mut l = vec![p.len() as u8];
        l.extend_from_slice(p.as_bytes());
        ext(16, &v16(&l));
    }
    if let Some((t, b)) = &tw.extra {
        ext(*t, b);
    }
    let mut sh = tw.version.unwrap_or(0x0303).to_be_bytes().to_vec();
    sh.extend_from_slice(&server_random);
    sh.push(32);
    sh.extend_from_slice(&[0x11; 32]);
    sh.extend_from_slice(&suite.to_be_bytes());
    sh.push(0);
    sh.extend_from_slice(&v16(&exts));
    let sh = msg(2, &sh);

    let mut list = Vec::new();
    list.extend_from_slice(&(pki.leaf.len() as u32).to_be_bytes()[1..]);
    list.extend_from_slice(&pki.leaf);
    let mut cert = (list.len() as u32).to_be_bytes()[1..].to_vec();
    cert.extend_from_slice(&list);
    let cert = msg(11, &cert);

    // the ephemeral key and its point (RFC 8422 5.4), signed with the certificate's key (7.4.3)
    let (group, secret, public): (u16, Vec<u8>, Vec<u8>) = if tw.x25519 {
        let s = [0x42u8; 32];
        (0x001d, s.to_vec(), x25519::public(&s).to_vec())
    } else {
        let c = Curve::p256();
        let s = c.secret(&[0x42; 32]).unwrap();
        (0x0017, s.clone(), c.public(&s))
    };
    let point = tw.point.clone().unwrap_or(public);
    let mut params = vec![3];
    params.extend_from_slice(&group.to_be_bytes());
    params.push(point.len() as u8);
    params.extend_from_slice(&point);
    let mut signed = [&client_random[..], &server_random[..], &params[..]].concat();
    if tw.bad_signature {
        signed[0] ^= 1;
    }
    let (r, sg) = p256::sign(&pki.key, &phai_crypto::Sha256::digest(&signed)).unwrap();
    let mut ske = params.clone();
    ske.extend_from_slice(&[4, 3]);
    ske.extend_from_slice(&v16(&der_sig(&r, &sg)));
    let ske = msg(12, &ske);
    let done = msg(14, &[]);

    let flight: Vec<Vec<u8>> = match (tw.no_certificate, tw.key_exchange_first) {
        (true, _) => vec![sh, ske, done],
        (_, true) => vec![sh, ske, cert, done],
        _ => vec![sh, cert, ske, done],
    };
    let mut transcript = ch.clone();
    for m in &flight {
        transcript.extend_from_slice(m);
    }
    let _ = s.write_all(&plain(22, &flight.concat()));

    // the client's key exchange, change_cipher_spec, Finished
    let Some((t, cke)) = read_record(s) else {
        seen.ended = "the client closed after our flight".into();
        return seen;
    };
    if t != 22 || cke[0] != 16 {
        seen.ended = format!("the client sent record {t} instead of its key exchange: {cke:02x?}");
        return seen;
    }
    transcript.extend_from_slice(&cke);
    let peer = &cke[5..5 + cke[4] as usize];
    let mut pre = if tw.x25519 {
        x25519::shared(&secret.clone().try_into().unwrap(), &peer.try_into().unwrap()).unwrap().to_vec()
    } else {
        Curve::p256().shared(&secret, peer).expect("the client's point is on the curve")
    };
    let master = if tw.no_ems {
        prf(h, &pre, "master secret", &[&client_random[..], &server_random[..]].concat(), 48)
    } else {
        prf(h, &pre, "extended master secret", &h.digest(&transcript), 48)
    };
    pre.fill(0);
    let kb = prf(h, &master, "key expansion", &[&server_random[..], &client_random[..]].concat(), 2 * kl + 2 * il);
    let mut from_client = Rec { chacha, key: kb[..kl].to_vec(), iv: kb[2 * kl..2 * kl + il].to_vec(), seq: 0 };
    let mut to_client = Rec { chacha, key: kb[kl..2 * kl].to_vec(), iv: kb[2 * kl + il..].to_vec(), seq: 0 };
    if read_record(s) != Some((20, vec![1])) {
        seen.ended = "no change_cipher_spec".into();
        return seen;
    }
    let Some((22, sealed)) = read_record(s) else {
        seen.ended = "no Finished".into();
        return seen;
    };
    let Some(fin) = from_client.open(22, &sealed) else {
        seen.ended = "the client's Finished did not decrypt".into();
        return seen;
    };
    let want = msg(20, &prf(h, &master, "client finished", &h.digest(&transcript), 12));
    if fin != want {
        seen.ended = "the client's Finished is wrong".into();
        return seen;
    }
    transcript.extend_from_slice(&fin);
    if tw.ticket {
        // lifetime hint, then an opaque ticket (RFC 5077 3.3), in the transcript of the Finished
        let t = msg(4, &[&[0, 0, 0x1c, 0x20][..], &[0, 6], b"TICKET"].concat());
        let _ = s.write_all(&plain(22, &t));
        transcript.extend_from_slice(&t);
    }
    let mut sfin = prf(h, &master, "server finished", &h.digest(&transcript), 12);
    if tw.bad_finished {
        sfin[11] ^= 1;
    }
    let _ = s.write_all(&plain(20, &[1]));
    let _ = s.write_all(&to_client.seal(22, &msg(20, &sfin)));
    if tw.hello_request {
        let _ = s.write_all(&to_client.seal(22, &msg(0, &[])));
    }
    // one line, echoed; the client must send data, never a new hello
    match read_record(s) {
        Some((23, body)) => {
            let Some(line) = from_client.open(23, &body) else {
                seen.ended = "the client's data did not decrypt".into();
                return seen;
            };
            let mut back = to_client.seal(23, &[b"echo: ", &line[..]].concat());
            if tw.tamper_data {
                let n = back.len();
                back[n - 1] ^= 1;
            }
            let _ = s.write_all(&back);
            seen.ended = format!("echoed {}", String::from_utf8_lossy(&line));
        }
        Some((t, _)) => seen.ended = format!("the client sent record {t} after the handshake"),
        None => seen.ended = "the client closed".into(),
    }
    seen
}

/// Runs the server with `tw` and the client with `cfg`: the client's result (its line echoed,
/// or its error) and what the server saw.
fn run(tw: Twist, cfg: Config) -> (Result<String, String>, Seen) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let pki = pki();
    let ca = pki.ca.clone();
    let h = thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        server(&mut s, &pki, &tw)
    });
    let s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let cfg = Config { roots: Some(vec![Cert::parse(&ca).unwrap()]), revocation: Revocation::Off, ..cfg };
    let res = (|| {
        let mut t = phai_tls::connect(s, "localhost", &cfg).map_err(|e| e.to_string())?;
        if t.version != 0x0303 {
            return Err(format!("version {:04x}", t.version));
        }
        t.write_all(b"ping").map_err(|e| e.to_string())?;
        let mut buf = [0u8; 64];
        let n = t.read(&mut buf).map_err(|e| e.to_string())?;
        Ok(format!("{} {}", t.describe(), String::from_utf8_lossy(&buf[..n])))
    })();
    (res, h.join().unwrap())
}

fn ok(tw: Twist) -> String {
    let (r, seen) = run(tw, Config::default());
    let line = r.unwrap_or_else(|e| panic!("the client refused: {e} (the server: {})", seen.ended));
    assert_eq!(seen.ended, "echoed ping");
    line
}

fn refused(tw: Twist) -> String {
    let (r, _) = run(tw, Config::default());
    r.expect_err("the client must refuse")
}

#[test]
fn rfc5246_7_3_a_whole_handshake_and_data_both_ways() {
    // ECDHE_ECDSA with AES_128_GCM_SHA256 (RFC 5289), the P-256 key exchange
    assert_eq!(ok(Twist::default()), "TLS 1.2 ECDHE_AES_128_GCM_SHA256 echo: ping");
}

#[test]
fn rfc5289_aes_256_gcm_with_the_sha384_prf() {
    assert_eq!(ok(Twist { suite: Some(0xc02c), ..Default::default() }), "TLS 1.2 ECDHE_AES_256_GCM_SHA384 echo: ping");
}

#[test]
fn rfc7905_chacha20_poly1305_and_an_x25519_key_exchange() {
    assert_eq!(ok(Twist { suite: Some(0xcca9), x25519: true, ..Default::default() }), "TLS 1.2 ECDHE_CHACHA20_POLY1305_SHA256 echo: ping");
}

#[test]
fn rfc5246_7_4_1_2_the_hello_offers_only_ecdhe_with_aead_and_what_1_2_needs() {
    let (_, seen) = run(Twist::default(), Config::default());
    // no RSA key transport, no CBC, no RC4: every 1.2 suite offered is ECDHE with an AEAD
    // GREASE (RFC 8701) values aside, never chosen
    for s in seen.hello_suites.iter().filter(|s| *s & 0x0f0f != 0x0a0a) {
        assert!(matches!(s, 0x1301..=0x1303 | 0xc02b | 0xc02c | 0xc02f | 0xc030 | 0xcca8 | 0xcca9), "suite {s:04x} offered");
    }
    // ec_point_formats (RFC 8422 5.1.2), extended_master_secret (RFC 7627), renegotiation_info (RFC 5746)
    for t in [11u16, 23, 0xff01] {
        assert!(seen.hello_types.contains(&t), "extension {t} offered");
    }
}

#[test]
fn rfc8446_4_2_1_offering_1_2_alone_sends_no_supported_versions() {
    let (r, seen) = run(Twist { downgrade: true, ..Default::default() }, Config { versions: Versions::Only12, ..Default::default() });
    assert!(!seen.hello_types.contains(&43), "no supported_versions");
    assert!(seen.hello_suites.iter().all(|s| s >> 8 != 0x13), "no TLS 1.3 suites");
    // a 1.3 server answering a 1.2 hello marks its random so; a client that offered only 1.2 goes on
    assert!(r.is_ok(), "{r:?}");
}

#[test]
fn rfc8446_4_1_3_a_downgrade_from_1_3_is_refused() {
    assert!(refused(Twist { downgrade: true, ..Default::default() }).contains("downgrade"));
}

#[test]
fn only_1_3_refuses_a_1_2_server() {
    let (r, _) = run(Twist::default(), Config { versions: Versions::Only13, ..Default::default() });
    assert!(r.unwrap_err().contains("TLS 1.2"));
}

#[test]
fn rfc8996_tls_1_1_and_1_0_are_refused() {
    for v in [0x0302u16, 0x0301, 0x0300] {
        assert!(refused(Twist { version: Some(v), ..Default::default() }).contains("RFC 8996"), "{v:04x}");
    }
}

#[test]
fn rfc5246_7_4_1_3_a_suite_not_offered_is_refused() {
    // RSA key transport (0x009c), CBC (0xc023, 0xc027), and a 1.3 suite in a 1.2 hello
    for s in [0x009cu16, 0xc023, 0xc027, 0x1301] {
        assert!(refused(Twist { suite: Some(s), ..Default::default() }).contains("cipher suite"), "{s:04x}");
    }
}

#[test]
fn rfc5246_7_4_1_4_an_extension_not_asked_for_is_refused() {
    // heartbeat (15), padding (21, the client's own) and an unknown one were never offered
    for t in [15u16, 21, 0x3374] {
        assert!(refused(Twist { extra: Some((t, vec![])), ..Default::default() }).contains("unsupported_extension"), "{t}");
    }
}

#[test]
fn rfc5077_a_session_ticket_offered_is_taken_and_counted_in_the_finished() {
    // the hello offers session_ticket as browsers do; the server's ticket comes before its
    // change_cipher_spec and is in the transcript of its Finished
    let (_, seen) = run(Twist::default(), Config::default());
    assert!(seen.hello_types.contains(&35));
    ok(Twist { extra: Some((35, vec![])), ticket: true, ..Default::default() });
    // a ticket the server did not announce in its ServerHello is refused
    assert!(refused(Twist { ticket: true, ..Default::default() }).contains("Finished"));
}

#[test]
fn rfc5246_7_4_1_4_an_extension_twice_is_refused() {
    assert!(refused(Twist { twice: true, ..Default::default() }).contains("twice"));
}

#[test]
fn rfc5746_3_4_renegotiation_info_must_be_empty_on_a_first_handshake() {
    assert!(refused(Twist { reneg: Some(vec![12, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]), ..Default::default() }).contains("renegotiation_info"));
}

#[test]
fn rfc5746_a_hello_request_after_the_handshake_starts_no_renegotiation() {
    // 7.4.1.1: the client may ignore it; it must never send a new hello in the same connection
    let (r, seen) = run(Twist { hello_request: true, ..Default::default() }, Config::default());
    assert_eq!(seen.ended, "echoed ping");
    assert!(r.is_ok(), "{r:?}");
}

#[test]
fn rfc7301_alpn_in_a_1_2_server_hello_must_be_one_offered() {
    let cfg = Config { alpn: vec![b"http/1.1".to_vec()], ..Default::default() };
    let (r, _) = run(Twist { alpn: Some("http/1.1"), ..Default::default() }, cfg.clone());
    assert!(r.is_ok(), "{r:?}");
    let (r, _) = run(Twist { alpn: Some("h2"), ..Default::default() }, cfg);
    assert!(r.unwrap_err().contains("ALPN"));
}

#[test]
fn rfc5246_7_4_3_a_key_exchange_signature_that_does_not_hold_is_refused() {
    assert!(refused(Twist { bad_signature: true, ..Default::default() }).contains("signature"));
}

/// A pinned certificate on TLS 1.2: the right thumbprint opens, another does not, and the key must still
/// sign the key exchange.
#[test]
fn a_pin_is_the_whole_check_on_1_2_too() {
    let leaf = pki().leaf;
    let with = |pin: Vec<u8>| Config { pins: vec![("localhost".into(), pin)], ..Config::default() };
    let right = [phai_crypto::Sha256::digest(&leaf).to_vec(), phai_crypto::md::sha1(&leaf).to_vec()];
    for pin in right {
        let (r, _) = run(Twist::default(), with(pin.clone()));
        assert!(r.is_ok(), "{r:?}");
        let (r, _) = run(Twist { bad_signature: true, ..Default::default() }, with(pin));
        assert!(r.unwrap_err().contains("signature"));
    }
    // a root signed it, and still it is not the pinned one
    assert!(run(Twist::default(), with(vec![7; 32])).0.is_err());
}

#[test]
fn rfc5246_7_4_3_the_key_exchange_before_the_certificate_is_refused() {
    assert!(!refused(Twist { key_exchange_first: true, ..Default::default() }).is_empty());
    assert!(refused(Twist { no_certificate: true, ..Default::default() }).contains("certificate"));
}

#[test]
fn rfc8422_5_1_2_a_point_off_the_curve_or_compressed_is_refused() {
    let c = Curve::p256();
    let mut off = c.public(&c.secret(&[0x42; 32]).unwrap());
    off[64] ^= 1;
    let mut compressed = vec![2u8];
    compressed.extend_from_slice(&off[1..33]);
    for p in [off, compressed, vec![0u8; 65], vec![4u8]] {
        assert!(refused(Twist { point: Some(p.clone()), ..Default::default() }).contains("key share"), "{p:02x?}");
    }
    // X25519's all-zero result (a point of small order: u = 0) is refused too (RFC 7748 6.1)
    assert!(refused(Twist { x25519: true, point: Some(vec![0u8; 32]), ..Default::default() }).contains("key share"));
}

#[test]
fn rfc5246_7_4_9_a_wrong_server_finished_is_refused() {
    assert!(refused(Twist { bad_finished: true, ..Default::default() }).contains("Finished"));
}

#[test]
fn rfc5246_6_2_3_3_a_changed_record_fails_its_tag() {
    let (r, seen) = run(Twist { tamper_data: true, ..Default::default() }, Config::default());
    assert_eq!(seen.ended, "echoed ping");
    assert!(r.unwrap_err().contains("bad_record_mac"));
}

#[test]
fn rfc7627_without_the_extended_master_secret_the_standard_derivation_is_used() {
    // 5.3: both sides then derive the master secret as RFC 5246 8.1 says. phai-tls makes no
    // resumption and no renegotiation, which are what the extension guards (the triple handshake)
    assert!(ok(Twist { no_ems: true, ..Default::default() }).ends_with("echo: ping"));
}

#[test]
fn rfc5246_7_2_an_alert_instead_of_a_hello_is_said_by_name() {
    let (r, _) = run(Twist { alert_instead: Some(40), ..Default::default() }, Config::default());
    assert!(r.unwrap_err().contains("handshake_failure"));
}
