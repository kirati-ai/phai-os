//! The client against a small server made here from this crate's own server-side pieces
//! (transport's agree/ecdh, HostKey's signature), on any system: the key exchange in both
//! strict and plain KEX, the host key remembered and a changed one refused, passwords taken and
//! turned away, a direct-tcpip channel whose window is smaller than what is written, and keys
//! renewed by the server in the middle of the data. OpenSSH itself is tried in phai-data's
//! tests (a real server where one is reachable).

use super::*;
use crate::keys::HostKey;
use crate::transport::{agree, KexInit};
use std::net::TcpListener;

const V_S: &str = "SSH-2.0-TestServer";

struct Side {
    s: TcpStream,
    tx: Direction,
    rx: Direction,
    v_c: Vec<u8>,
    sid: Option<[u8; 32]>,
    strict: bool,
    /// What the client sent after our KEXINIT and before its own: dealt with after the exchange.
    held: Vec<Vec<u8>>,
}

impl Side {
    fn send(&mut self, p: &[u8]) {
        let pkt = self.tx.seal(p, &[7u8; 64]);
        self.s.write_all(&pkt).unwrap();
    }

    fn read(&mut self) -> Vec<u8> {
        let mut first = [0u8; 4];
        self.s.read_exact(&mut first).unwrap();
        let n = self.rx.rest_len(&first).unwrap();
        let mut rest = vec![0u8; n];
        self.s.read_exact(&mut rest).unwrap();
        self.rx.open(&first, &rest).unwrap()
    }

    /// The server's half of a key exchange, its KEXINIT sent first.
    fn kex(&mut self, host: &HostKey) {
        let i_s = KexInit::ours(&[3u8; 16], self.strict);
        self.send(&i_s);
        let i_c = loop {
            let p = self.read();
            if p[0] == transport::MSG_KEXINIT {
                break p;
            }
            assert!(self.sid.is_some(), "message {} before the first KEXINIT", p[0]);
            self.held.push(p);
        };
        let a = agree(&KexInit::parse(&i_c).unwrap()).unwrap();
        let first = self.sid.is_none();
        if first {
            self.strict = self.strict && a.strict;
        }
        let init = self.read();
        assert_eq!(init[0], transport::MSG_KEX_ECDH_INIT);
        let q_c = Reader::new(&init[1..]).string().unwrap().to_vec();
        let (q_s, shared) = transport::ecdh(&q_c, &[9u8; 32]).unwrap();
        let k_s = host.blob();
        let h = transport::exchange_hash(&self.v_c, V_S.as_bytes(), &i_c, &i_s, &k_s, &q_c, &q_s, &shared);
        let sid = *self.sid.get_or_insert(h);
        let mut w = Writer::new(transport::MSG_KEX_ECDH_REPLY);
        w.string(&k_s).string(&q_s).string(&host.sign(&h));
        self.send(&w.0);
        let (kc, ic) = Cipher::sizes(&a.cipher_cs);
        let (ks, is) = Cipher::sizes(&a.cipher_sc);
        let d = |l: u8, n: usize| transport::derive(&shared, &h, l, &sid, n);
        self.send(&[transport::MSG_NEWKEYS]);
        self.tx.cipher = Cipher::new(&a.cipher_sc, &d(b'D', ks), &d(b'B', is.max(1)));
        if self.strict {
            self.tx.seq = 0;
        }
        assert_eq!(self.read(), [transport::MSG_NEWKEYS]);
        self.rx.cipher = Cipher::new(&a.cipher_cs, &d(b'C', kc), &d(b'A', ic.max(1)));
        if self.strict {
            self.rx.seq = 0;
        }
    }
}

/// One client served: login with `password`, then a direct-tcpip channel that echoes what comes,
/// a window of 1000 bytes given back as it is used, keys renewed after the first data.
fn serve(l: TcpListener, host: HostKey, password: &'static str, strict: bool) -> std::thread::JoinHandle<Result<(), String>> {
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        s.write_all(format!("{V_S}\r\n").as_bytes()).unwrap();
        let mut v_c = Vec::new();
        let mut b = [0u8; 1];
        loop {
            s.read_exact(&mut b).unwrap();
            if b[0] == b'\n' {
                break;
            }
            v_c.push(b[0]);
        }
        if v_c.last() == Some(&b'\r') {
            v_c.pop();
        }
        let mut c = Side { s, tx: Direction::new(), rx: Direction::new(), v_c, sid: None, strict, held: Vec::new() };
        c.kex(&host);
        assert_eq!(c.read()[0], SERVICE_REQUEST);
        let mut w = Writer::new(transport::MSG_SERVICE_ACCEPT);
        w.text("ssh-userauth");
        c.send(&w.0);
        let p = c.read();
        let mut r = Reader::new(&p[1..]);
        let (user, _svc, method) = (r.text().unwrap(), r.text().unwrap(), r.text().unwrap());
        let _ = r.boolean();
        let ok = method == "password" && r.text().unwrap() == password && user == "phai";
        if !ok {
            let mut w = Writer::new(USERAUTH_FAILURE);
            w.name_list(&["password"]).boolean(false);
            c.send(&w.0);
            return Err("refused".into());
        }
        c.send(&[USERAUTH_SUCCESS]);
        let p = c.read();
        let mut r = Reader::new(&p[1..]);
        assert_eq!(r.text().unwrap(), "direct-tcpip");
        let (theirs, mut window) = (r.u32().unwrap(), r.u32().unwrap() as u64);
        let _ = r.u32();
        assert_eq!((r.text().unwrap(), r.u32().unwrap()), ("127.0.0.1".to_string(), 3306));
        let mut w = Writer::new(CHANNEL_OPEN_CONFIRMATION);
        w.u32(theirs).u32(7).u32(1000).u32(300);
        c.send(&w.0);
        let mut rekeyed = false;
        loop {
            let p = if c.held.is_empty() { c.read() } else { c.held.remove(0) };
            match p[0] {
                CHANNEL_DATA => {
                    let mut r = Reader::new(&p[1..]);
                    assert_eq!(r.u32().unwrap(), 7);
                    let data = r.string().unwrap().to_vec();
                    assert!(data.len() <= 300, "past the server's packet size");
                    // the echo, within the client's window
                    assert!(window >= data.len() as u64, "past the client's window");
                    window -= data.len() as u64;
                    let mut w = Writer::new(CHANNEL_DATA);
                    w.u32(theirs).string(&data);
                    c.send(&w.0);
                    let mut w = Writer::new(CHANNEL_WINDOW_ADJUST);
                    w.u32(theirs).u32(data.len() as u32);
                    c.send(&w.0);
                    if !rekeyed {
                        rekeyed = true;
                        let mut w = Writer::new(GLOBAL_REQUEST);
                        w.text("keepalive@openssh.com").boolean(true);
                        c.send(&w.0);
                        c.kex(&host);
                    }
                }
                CHANNEL_WINDOW_ADJUST => window += Reader::new(&p[5..]).u32().unwrap() as u64,
                REQUEST_FAILURE => {}
                CHANNEL_CLOSE => {
                    let mut w = Writer::new(CHANNEL_CLOSE);
                    w.u32(theirs);
                    c.send(&w.0);
                }
                transport::MSG_DISCONNECT => return Ok(()),
                k => return Err(format!("message {k}")),
            }
        }
    })
}

fn login<'a>(port: u16, auth: Auth<'a>, known: Option<&'a str>) -> Login<'a> {
    Login { host: "127.0.0.1", port, user: "phai", auth, known, timeout: Duration::from_secs(10) }
}

#[test]
fn through_a_server_and_back() {
    for strict in [true, false] {
        let host = HostKey::from_seed([5u8; 32]);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let server = serve(l, host.clone(), "ไผ่-pass", strict);
        let c = Client::connect(&login(port, Auth::Password("ไผ่-pass"), None)).unwrap();
        assert_eq!(c.host_key, host.fingerprint());
        assert_eq!(c.host_key_type, "ssh-ed25519");
        assert_eq!(c.strict, strict);
        let mut t = c.forward("127.0.0.1", 3306).unwrap();
        // 300 KB through a window of 1000 bytes and packets of 300, the keys renewed on the way.
        let sent: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut got = vec![0u8; sent.len()];
        let mut at = 0;
        for chunk in sent.chunks(4096) {
            t.write_all(chunk).unwrap();
            // read what came back so far as a database client would, a piece at a time
            while at < sent.len() && t.inbuf.len() > t.at {
                at += t.read(&mut got[at..]).unwrap();
            }
        }
        t.read_exact(&mut got[at..]).unwrap();
        assert!(got == sent, "the echo differs (strict {strict})");
        drop(t);
        server.join().unwrap().unwrap();
    }
}

#[test]
fn a_changed_key_and_a_wrong_password_are_refused() {
    let host = HostKey::from_seed([5u8; 32]);
    let other = HostKey::from_seed([6u8; 32]).fingerprint();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        let mut c = Side { s, tx: Direction::new(), rx: Direction::new(), v_c: Vec::new(), sid: None, strict: true, held: Vec::new() };
        c.s.write_all(format!("{V_S}\r\n").as_bytes()).unwrap();
        let mut line = String::new();
        let mut b = [0u8; 1];
        while b[0] != b'\n' {
            c.s.read_exact(&mut b).unwrap();
            line.push(b[0] as char);
        }
        c.v_c = line.trim_end().as_bytes().to_vec();
        c.kex(&host);
    });
    let e = Client::connect(&login(port, Auth::Password("x"), Some(&other))).err().unwrap().to_string();
    assert!(e.contains("not") && e.contains(&other), "{e}");
    let _ = server.join();

    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let server = serve(l, HostKey::from_seed([5u8; 32]), "right", true);
    let e = Client::connect(&login(port, Auth::Password("wrong"), None)).err().unwrap().to_string();
    assert!(e.contains("turned the password for phai away") && e.contains("password"), "{e}");
    assert_eq!(server.join().unwrap(), Err("refused".into()));
}

#[test]
fn what_is_not_an_ssh_server() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let t = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let _ = s.write_all(b"220 mail.example.com ESMTP\r\n");
    });
    let e = Client::connect(&login(port, Auth::Password("x"), None)).err().unwrap().to_string();
    assert!(e.contains("SSH"), "{e}");
    let _ = t.join();
}

#[test]
fn host_signatures_checked() {
    let k = HostKey::from_seed([1u8; 32]);
    let h = [42u8; 32];
    assert!(host_signature_ok("ssh-ed25519", &k.blob(), &h, &k.sign(&h)));
    assert!(!host_signature_ok("ssh-ed25519", &k.blob(), &[43u8; 32], &k.sign(&h)));
    assert!(!host_signature_ok("ssh-ed25519", &HostKey::from_seed([2u8; 32]).blob(), &h, &k.sign(&h)));
    assert!(!host_signature_ok("rsa-sha2-256", &k.blob(), &h, &k.sign(&h)), "an ed25519 key is no RSA key");
    // ecdsa-sha2-nistp256 (RFC 5656 3.1): the signature over SHA-256 of H.
    let private = [3u8; 32];
    let q = phai_crypto::p256::public_key(&private).unwrap();
    let mut blob = Writer::default();
    blob.text("ecdsa-sha2-nistp256").text("nistp256").string(&q);
    let (r, s) = phai_crypto::p256::sign(&private, &Sha256::digest(&h)).unwrap();
    let mut inner = Writer::default();
    inner.mpint(&r).mpint(&s);
    let mut sig = Writer::default();
    sig.text("ecdsa-sha2-nistp256").string(&inner.0);
    assert!(host_signature_ok("ecdsa-sha2-nistp256", &blob.0, &h, &sig.0));
    assert!(!host_signature_ok("ecdsa-sha2-nistp256", &blob.0, &[1u8; 32], &sig.0));
}

#[test]
fn random_bytes_differ() {
    let (a, b) = (random(32), random(32));
    assert_ne!(a, b);
    assert!(a.iter().any(|x| *x != 0));
}

/// A real OpenSSH server, where one is named: `PHAI_SSH_REAL=host:port:user:keyfile`
/// (an unencrypted ed25519 key in OpenSSH's format). The way through it goes to the server's
/// own port 22, whose first line is OpenSSH's version. Skipped, with a note, when not set.
#[test]
fn a_real_openssh_server() {
    let Ok(spec) = std::env::var("PHAI_SSH_REAL") else {
        eprintln!("a_real_openssh_server: PHAI_SSH_REAL not set, skipped");
        return;
    };
    let parts: Vec<&str> = spec.splitn(4, ':').collect();
    let key = HostKey::from_openssh(&std::fs::read_to_string(parts[3]).unwrap()).expect("an ed25519 key");
    let l = Login { host: parts[0], port: parts[1].parse().unwrap(), user: parts[2], auth: Auth::Key(&key), known: None, timeout: Duration::from_secs(10) };
    let started = std::time::Instant::now();
    let c = Client::connect(&l).unwrap();
    eprintln!("logged in to {} ({}, strict {}) in {:?}", c.host_key, c.host_key_type, c.strict, started.elapsed());
    let known = c.host_key.clone();
    match c.forward("127.0.0.1", 22) {
        Ok(mut t) => {
            let mut line = Vec::new();
            let mut b = [0u8; 1];
            while line.last() != Some(&b'\n') {
                t.read_exact(&mut b).unwrap();
                line.push(b[0]);
            }
            eprintln!("through the way: {}", String::from_utf8_lossy(&line).trim_end());
            assert!(line.starts_with(b"SSH-2.0-"));
        }
        Err(e) => panic!("{e}"),
    }
    // the remembered key is taken; another is refused
    let again = Login { known: Some(&known), ..l };
    drop(Client::connect(&again).unwrap());
    let wrong = Login { known: Some("SHA256:AAAA"), ..again };
    assert!(Client::connect(&wrong).is_err());
    // PHAI_SSH_REAL_ECHO=port: something there sends back what it gets (socat ... EXEC:cat);
    // 4 MB through it, with the server's RekeyLimit set low to have keys renewed on the way.
    if let Ok(port) = std::env::var("PHAI_SSH_REAL_ECHO") {
        let mut t = Client::connect(&again).unwrap().forward("127.0.0.1", port.parse().unwrap()).unwrap();
        let sent: Vec<u8> = (0..4_000_000u32).map(|i| (i * 13 % 251) as u8).collect();
        let mut got = vec![0u8; sent.len()];
        let started = std::time::Instant::now();
        for (i, chunk) in sent.chunks(32 * 1024).enumerate() {
            t.write_all(chunk).unwrap();
            let at = i * 32 * 1024;
            t.read_exact(&mut got[at..at + chunk.len()]).unwrap();
        }
        assert!(got == sent, "the echo differs");
        eprintln!("4 MB there and back in {:?}", started.elapsed());
    }
}
