//! What a browser needs of `phai_tls::connect_tls` (servo-net's switch from rustls): a refusal as
//! its kind with the certificates the server sent, a certificate a person accepted for one host
//! (and only that host, only those bytes), revocation never accepted over. Over loopback TCP with
//! phai-tls's own server.

use phai_tls::cert::Problem;
use phai_tls::client::{connect_tls, Config};
use phai_tls::server::ServerConfig;
use phai_tls::x509::{make_ca, make_server};
use phai_tls::{cert::Cert, Error, Tls};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

const NOW: i64 = 1_780_000_000; // 2026

struct Pki {
    ca: Vec<u8>,
    cfg: ServerConfig,
}

fn pki(name: &str) -> Pki {
    let ca = make_ca("Phai Test CA", [7; 32], [1; 16], NOW).expect("CA");
    let srv = make_server("Phai Test CA", &ca.key, [9; 32], &[name.to_string()], &[], [2; 16], NOW).expect("server cert");
    Pki { ca: ca.der, cfg: ServerConfig { chain: vec![srv.der], key: srv.key, alpn: vec!["h2".into(), "http/1.1".into()] } }
}

/// A server for one connection that echoes one read.
fn serve(cfg: ServerConfig) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap().to_string();
    thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        if let Ok(mut t) = Tls::accept(s, &cfg) {
            let mut b = [0u8; 64];
            if let Ok(n) = t.read(&mut b) {
                let _ = t.write_all(&b[..n]);
            }
        }
    });
    addr
}

fn sock(addr: &str) -> TcpStream {
    let s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s
}

fn cfg(roots: Vec<Cert>) -> Config {
    Config { roots: Some(roots), now: Some(NOW + 3600), alpn: vec![b"h2".to_vec(), b"http/1.1".to_vec()], ..Config::default() }
}

#[test]
fn a_refusal_names_its_kind_and_carries_the_certificates() {
    let p = pki("localhost");
    let other = make_ca("Another CA", [8; 32], [3; 16], NOW).unwrap();
    let addr = serve(p.cfg.clone());
    match connect_tls(sock(&addr), "localhost", &cfg(vec![Cert::parse(&other.der).unwrap()])) {
        Err(Error::Certificate(Problem::Untrusted, chain)) => assert_eq!(chain, p.cfg.chain),
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("an untrusted root was taken"),
    }
    // the wrong name, with the right root
    let addr = serve(p.cfg.clone());
    assert!(matches!(connect_tls(sock(&addr), "other.example", &cfg(vec![Cert::parse(&p.ca).unwrap()])), Err(Error::Certificate(Problem::WrongName, _))));
    // and the right root and name connect, ALPN as the server chose
    let addr = serve(p.cfg.clone());
    let mut s = connect_tls(sock(&addr), "localhost", &cfg(vec![Cert::parse(&p.ca).unwrap()])).expect("proven");
    assert_eq!(s.alpn.as_deref(), Some(&b"h2"[..]));
    s.write_all(b"ping").unwrap();
    let mut b = [0u8; 4];
    s.read_exact(&mut b).unwrap();
    assert_eq!(&b, b"ping");
}

#[test]
fn an_accepted_certificate_opens_only_its_host_and_only_its_bytes() {
    let p = pki("localhost");
    let roots = vec![make_ca("Another CA", [8; 32], [3; 16], NOW).map(|c| Cert::parse(&c.der).unwrap()).unwrap()];
    let leaf = p.cfg.chain[0].clone();
    // accepted for this host: opens, and the server still had to sign with the certificate's key
    let mut c = cfg(roots.clone());
    c.accept = vec![("LOCALHOST".into(), leaf.clone())];
    let addr = serve(p.cfg.clone());
    let mut s = connect_tls(sock(&addr), "localhost", &c).expect("accepted");
    assert!(s.tls().root.is_none(), "no root: accepted, not proven");
    s.write_all(b"x").unwrap();
    // accepted for another host: refused
    let mut c = cfg(roots.clone());
    c.accept = vec![("example.com".into(), leaf.clone())];
    let addr = serve(p.cfg.clone());
    assert!(matches!(connect_tls(sock(&addr), "localhost", &c), Err(Error::Certificate(Problem::Untrusted, _))));
    // other bytes accepted (a byte changed): refused
    let mut changed = leaf.clone();
    let n = changed.len();
    changed[n - 1] ^= 1;
    let mut c = cfg(roots.clone());
    c.accept = vec![("localhost".into(), changed)];
    let addr = serve(p.cfg.clone());
    assert!(connect_tls(sock(&addr), "localhost", &c).is_err());
    // a server that has the certificate but not its key cannot use the acceptance: CertificateVerify
    let mut thief = p.cfg.clone();
    thief.key = [0x33; 32];
    let mut c = cfg(roots);
    c.accept = vec![("localhost".into(), leaf)];
    let addr = serve(thief);
    assert!(matches!(connect_tls(sock(&addr), "localhost", &c), Err(Error::BadCertificateVerify)));
}

#[test]
fn a_pin_is_the_whole_check_for_its_host() {
    let p = pki("another.name");
    let leaf = p.cfg.chain[0].clone();
    let right = [phai_crypto::Sha256::digest(&leaf).to_vec(), phai_crypto::md::sha1(&leaf).to_vec()];
    let with = |roots: Vec<Cert>, pins: Vec<(String, Vec<u8>)>| {
        let mut c = cfg(roots);
        c.pins = pins;
        c
    };
    // the right thumbprint, either length: opens, whatever name the certificate carries
    for pin in &right {
        let addr = serve(p.cfg.clone());
        let mut s = connect_tls(sock(&addr), "localhost", &with(vec![], vec![("LOCALHOST".into(), pin.clone())])).expect("pinned");
        assert!(s.tls().root.is_none());
        s.write_all(b"x").unwrap();
    }
    // with checking switched off a pin is still checked
    for (pin, opens) in [(right[0].clone(), true), (vec![7u8; 32], false)] {
        let mut c = with(vec![], vec![("localhost".into(), pin)]);
        c.verify = false;
        let addr = serve(p.cfg.clone());
        assert_eq!(connect_tls(sock(&addr), "localhost", &c).is_ok(), opens);
    }
    // another thumbprint, one cut short, none at all: refused, though a root signed the certificate and
    // a person accepted it
    for pin in [vec![7u8; 32], vec![7u8; 20], right[0][..20].to_vec(), right[1][..19].to_vec(), vec![]] {
        let q = pki("localhost");
        let mut c = with(vec![Cert::parse(&q.ca).unwrap()], vec![("localhost".into(), pin)]);
        c.accept = vec![("localhost".into(), q.cfg.chain[0].clone())];
        let addr = serve(q.cfg.clone());
        assert!(matches!(connect_tls(sock(&addr), "localhost", &c), Err(Error::Certificate(Problem::Untrusted, _))));
    }
    // another host's pin does not open this one
    let addr = serve(p.cfg.clone());
    assert!(matches!(connect_tls(sock(&addr), "localhost", &with(vec![], vec![("example.com".into(), right[0].clone())])), Err(Error::Certificate(Problem::Untrusted, _))));
    // the certificate copied off the wire, without its key
    let mut thief = p.cfg.clone();
    thief.key = [0x33; 32];
    let addr = serve(thief);
    assert!(matches!(connect_tls(sock(&addr), "localhost", &with(vec![], vec![("localhost".into(), right[0].clone())])), Err(Error::BadCertificateVerify)));
}

#[test]
fn nothing_to_read_now_is_said_as_would_block_and_the_stream_goes_on() {
    let p = pki("localhost");
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let cfg_s = p.cfg.clone();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        let mut t = Tls::accept(s, &cfg_s).unwrap();
        go_rx.recv().unwrap();
        t.write_all(b"ping").unwrap();
        t.flush().unwrap();
        thread::sleep(Duration::from_millis(500));
    });
    let mut s = connect_tls(sock(&addr), "localhost", &cfg(vec![Cert::parse(&p.ca).unwrap()])).unwrap();
    s.get_ref().set_nonblocking(true).unwrap();
    let mut b = [0u8; 16];
    let e = s.read(&mut b).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::WouldBlock, "{e}");
    go_tx.send(()).unwrap();
    thread::sleep(Duration::from_millis(200));
    let n = s.read(&mut b).unwrap();
    assert_eq!(&b[..n], b"ping");
}
