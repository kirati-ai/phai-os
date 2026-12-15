//! phai-tls's certificate, part 1: RFC 8446 (TLS 1.3), clause by clause, over a real loopback TCP
//! connection. A well-behaved client (phai-tls's own) proves the handshake and the data; a raw
//! client sends what the RFC says a server must refuse, and the server's answer is checked byte by
//! byte (the alert record). The table that maps every clause to its test: docs/cert/phai-tls.md.

use phai_tls::server::ServerConfig;
use phai_tls::x509::{make_ca, make_server};
use phai_tls::{cert::Cert, hello, Error, Tls, Verify};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

const HRR_RANDOM: [u8; 32] = [
    0xCF, 0x21, 0xAD, 0x74, 0xE5, 0x9A, 0x61, 0x11, 0xBE, 0x1D, 0x8C, 0x02, 0x1E, 0x65, 0xB8, 0x91, 0xC2, 0xA2, 0x11, 0x16, 0x7A, 0xBB, 0x8C, 0x5E, 0x07, 0x9E, 0x09, 0xE2, 0xC8, 0xA8, 0x33, 0x9C,
];

struct Pki {
    ca: Vec<u8>,
    cfg: ServerConfig,
}

fn pki(alpn: &[&str]) -> Pki {
    let now = 1_780_000_000; // 2026
    let ca = make_ca("Phai Test CA", [7; 32], [1; 16], now).expect("CA");
    let srv = make_server("Phai Test CA", &ca.key, [9; 32], &["localhost".to_string()], &[], [2; 16], now).expect("server cert");
    Pki { ca: ca.der, cfg: ServerConfig { chain: vec![srv.der], key: srv.key, alpn: alpn.iter().map(|s| s.to_string()).collect() } }
}

/// A server on a loopback port that accepts one connection and, after its handshake, echoes one
/// line; its result comes back through the handle.
fn serve(cfg: ServerConfig) -> (String, thread::JoinHandle<Result<Option<String>, Error>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let h = thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut t = Tls::accept(s, &cfg)?;
        let alpn = t.alpn.clone();
        let mut buf = [0u8; 64];
        if let Ok(n) = t.read(&mut buf) {
            if n > 0 {
                let _ = t.write_all(&buf[..n]);
                let _ = t.flush();
            }
        }
        Ok(alpn)
    });
    (addr, h)
}

fn raw(addr: &str) -> TcpStream {
    let s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s
}

/// A ClientHello handshake message from `hello`'s body.
fn record(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut r = vec![kind, 3, 1];
    r.extend_from_slice(&(body.len() as u16).to_be_bytes());
    r.extend_from_slice(body);
    r
}

fn handshake_record(hello_body: &[u8]) -> Vec<u8> {
    let msg = if hello_body.first() == Some(&1) {
        hello_body.to_vec()
    } else {
        let mut m = vec![1];
        m.extend_from_slice(&(hello_body.len() as u32).to_be_bytes()[1..]);
        m.extend_from_slice(hello_body);
        m
    };
    record(22, &msg)
}

/// The first record the server sends back: (content type, body).
fn first_record(s: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    s.read_exact(&mut head).ok()?;
    let len = u16::from_be_bytes([head[3], head[4]]) as usize;
    let mut body = vec![0u8; len];
    s.read_exact(&mut body).ok()?;
    Some((head[0], body))
}

/// The alert description the server answered with, if its answer was an alert.
fn alert_of(s: &mut TcpStream) -> Option<u8> {
    match first_record(s)? {
        (21, b) if b.len() == 2 => Some(b[1]),
        _ => None,
    }
}

fn client(addr: &str, ca: &[u8], host: &str, alpn: &[&str]) -> Result<Tls<TcpStream>, Error> {
    let s = raw(addr);
    Tls::connect_alpn(s, host, Verify::Roots(vec![Cert::parse(ca).unwrap()]), alpn)
}

// ---- 2, 4: a whole handshake, then application data (5) ----

#[test]
fn s4_handshake_and_application_data_both_ways() {
    let p = pki(&[]);
    let (addr, h) = serve(p.cfg.clone());
    let mut t = client(&addr, &p.ca, "localhost", &[]).expect("handshake");
    t.write_all(b"hello phai\n").unwrap();
    t.flush().unwrap();
    let mut back = [0u8; 11];
    t.read_exact(&mut back).unwrap();
    assert_eq!(&back, b"hello phai\n");
    assert!(h.join().unwrap().is_ok());
}

// ---- 4.4.2 / RFC 6125: the certificate is checked ----

#[test]
fn s4_4_2_a_certificate_from_an_untrusted_root_is_refused() {
    let p = pki(&[]);
    let other = make_ca("Someone Else", [3; 32], [5; 16], 1_780_000_000).unwrap();
    let (addr, _h) = serve(p.cfg.clone());
    assert!(client(&addr, &other.der, "localhost", &[]).is_err());
}

#[test]
fn rfc6125_a_certificate_for_another_name_is_refused() {
    let p = pki(&[]);
    let (addr, _h) = serve(p.cfg.clone());
    assert!(client(&addr, &p.ca, "bank.example", &[]).is_err());
}

// ---- RFC 7301 3.2: ALPN ----

#[test]
fn rfc7301_the_server_picks_from_the_clients_list_by_its_own_preference() {
    let p = pki(&["http/1.1"]);
    let (addr, h) = serve(p.cfg.clone());
    let t = client(&addr, &p.ca, "localhost", &["h2", "http/1.1"]).expect("handshake");
    assert_eq!(t.alpn.as_deref(), Some("http/1.1"));
    drop(t);
    assert_eq!(h.join().unwrap().unwrap().as_deref(), Some("http/1.1"));
}

// ---- 4.1.2, 4.2.1: TLS 1.3 only ----

#[test]
fn s4_2_1_a_hello_without_supported_versions_gets_protocol_version() {
    // A TLS 1.2 ClientHello: legacy_version 0x0303, no supported_versions. MUST abort with
    // protocol_version (70) when the server does not take 1.2.
    let mut b = vec![3, 3];
    b.extend_from_slice(&[0x11; 32]);
    b.push(0);
    b.extend_from_slice(&[0, 2, 0x13, 0x01]);
    b.extend_from_slice(&[1, 0]);
    let ext: Vec<u8> = vec![0, 13, 0, 4, 0, 2, 4, 3]; // signature_algorithms: ecdsa_secp256r1_sha256
    b.extend_from_slice(&(ext.len() as u16).to_be_bytes());
    b.extend_from_slice(&ext);
    let p = pki(&[]);
    let (addr, h) = serve(p.cfg.clone());
    let mut s = raw(&addr);
    s.write_all(&handshake_record(&b)).unwrap();
    assert_eq!(alert_of(&mut s), Some(70));
    assert!(h.join().unwrap().is_err());
}

// ---- 4.1.4: HelloRetryRequest ----

#[test]
fn s4_1_4_a_hello_with_no_share_the_server_takes_gets_a_hello_retry_request() {
    // Only a secp384r1 share: the server takes X25519 or P-256, so it asks again.
    let share = [4u8; 97];
    let body = hello("localhost", &[1; 32], &[2; 32], &[(0x0018, &share[..])], &[], None);
    let p = pki(&[]);
    let (addr, _h) = serve(p.cfg.clone());
    let mut s = raw(&addr);
    s.write_all(&handshake_record(&body)).unwrap();
    let (kind, rec) = first_record(&mut s).expect("an answer");
    assert_eq!(kind, 22, "a handshake record");
    assert_eq!(rec[0], 2, "a ServerHello");
    assert_eq!(rec[6..38], HRR_RANDOM, "with the HelloRetryRequest random");
}

// ---- 4.2.8.2, 7.4.2: key shares are checked ----

#[test]
fn s7_4_2_an_all_zero_x25519_result_must_abort_with_illegal_parameter() {
    // A low-order point (zero) gives an all-zero shared secret: MUST abort (illegal_parameter, 47).
    let body = hello("localhost", &[1; 32], &[2; 32], &[(0x001d, &[0u8; 32][..])], &[], None);
    let p = pki(&[]);
    let (addr, h) = serve(p.cfg.clone());
    let mut s = raw(&addr);
    s.write_all(&handshake_record(&body)).unwrap();
    assert_eq!(alert_of(&mut s), Some(47));
    assert!(h.join().unwrap().is_err());
}

#[test]
fn s4_2_8_2_a_p256_share_not_on_the_curve_must_abort_with_illegal_parameter() {
    let mut share = [0u8; 65];
    share[0] = 4;
    share[1..].copy_from_slice(&[0x5a; 64]);
    let body = hello("localhost", &[1; 32], &[2; 32], &[(0x0017, &share[..])], &[], None);
    let p = pki(&[]);
    let (addr, h) = serve(p.cfg.clone());
    let mut s = raw(&addr);
    s.write_all(&handshake_record(&body)).unwrap();
    assert_eq!(alert_of(&mut s), Some(47));
    assert!(h.join().unwrap().is_err());
}

// ---- 5.1, 5.2: records ----

#[test]
fn s5_1_a_record_over_the_limit_is_refused() {
    // TLSPlaintext.length MUST NOT exceed 2^14; TLSCiphertext 2^14 + 256 (record_overflow, 22).
    let p = pki(&[]);
    let (addr, h) = serve(p.cfg.clone());
    let mut s = raw(&addr);
    let mut r = vec![22, 3, 1];
    r.extend_from_slice(&(16384u16 + 300).to_be_bytes());
    r.extend_from_slice(&vec![0u8; 16384 + 300]);
    let _ = s.write_all(&r);
    assert!(h.join().unwrap().is_err());
}

#[test]
fn s5_garbage_and_truncated_hellos_end_in_an_error_not_a_hang() {
    for junk in [&b"GET / HTTP/1.1\r\n\r\n"[..], &[22, 3, 1, 0, 4, 1, 0, 0, 9][..], &[23, 3, 3, 0, 1, 0][..]] {
        let p = pki(&[]);
        let (addr, h) = serve(p.cfg.clone());
        let mut s = raw(&addr);
        s.write_all(junk).unwrap();
        let _ = s.shutdown(std::net::Shutdown::Write);
        assert!(h.join().unwrap().is_err(), "{junk:?}");
    }
}
