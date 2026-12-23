//! The client against a small server made here from this crate's own server-side pieces
//! (transport's agree/ecdh, HostKey's signature), on any system: the key exchange in both
//! strict and plain KEX, the host key remembered and a changed one refused, passwords taken and
//! turned away, a direct-tcpip channel whose window is smaller than what is written, and keys
//! renewed by the server in the middle of the data. OpenSSH itself is tried in phai-data's
//! tests (a real server where one is reachable).

use super::*;
use crate::keys::{HostKey, KeyFileError};
use phai_crypto::Sha256;
use crate::transport::KexInit;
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
        // a strict server as phai-ssh's; a plain one as an older OpenSSH, with AES-GCM too
        let ciphers: &[&str] = if self.strict { &transport::SERVER_CIPHERS } else { &transport::CIPHERS[1..] };
        let i_s = if self.strict { KexInit::ours(&[3u8; 16], true) } else { transport::kexinit_payload(&[3u8; 16], &transport::KEX, &transport::HOST_KEYS, ciphers) };
        self.send(&i_s);
        let i_c = loop {
            let p = self.read();
            if p[0] == transport::MSG_KEXINIT {
                break p;
            }
            assert!(self.sid.is_some(), "message {} before the first KEXINIT", p[0]);
            self.held.push(p);
        };
        let a = transport::agree_with(&KexInit::parse(&i_c).unwrap(), ciphers).unwrap();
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

/// What the test server does with the channel.
#[derive(Clone, Copy)]
struct Opts {
    password: &'static str,
    strict: bool,
    /// The window it gives at first; 0: none, then 1000 a moment later.
    window: u32,
    /// It closes the channel after the first data, and takes what still comes without a word.
    close_after_first: bool,
}

const ECHO: Opts = Opts { password: "ไผ่-pass", strict: true, window: 1000, close_after_first: false };

/// One client served: login with the password, then a direct-tcpip channel that echoes what
/// comes, a window of 1000 bytes given back as it is used, keys renewed after the first data.
fn serve(l: TcpListener, host: HostKey, o: Opts) -> std::thread::JoinHandle<Result<(), String>> {
    let (password, strict) = (o.password, o.strict);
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
        w.u32(theirs).u32(7).u32(o.window).u32(300);
        c.send(&w.0);
        if o.window == 0 {
            // the client must wait here, not spin and not send
            std::thread::sleep(Duration::from_millis(400));
            let mut w = Writer::new(CHANNEL_WINDOW_ADJUST);
            w.u32(theirs).u32(1000);
            c.send(&w.0);
        }
        let mut rekeyed = false;
        let mut closed = false;
        loop {
            let p = if c.held.is_empty() { c.read() } else { c.held.remove(0) };
            match p[0] {
                CHANNEL_DATA if closed => {}
                CHANNEL_DATA if o.close_after_first => {
                    closed = true;
                    let mut w = Writer::new(CHANNEL_CLOSE);
                    w.u32(theirs);
                    c.send(&w.0);
                }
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
                CHANNEL_CLOSE if closed => {}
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
        let server = serve(l, host.clone(), Opts { strict, ..ECHO });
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
    let host_fp = host.fingerprint();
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
    assert!(e.contains(&format!("is {}, not {other}", host_fp)), "both keys said: {e}");
    let _ = server.join();

    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let server = serve(l, HostKey::from_seed([5u8; 32]), Opts { password: "right", ..ECHO });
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

fn listener() -> (TcpListener, u16) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    (l, port)
}

/// A server that stops in the middle of the handshake: the client gives up after its timeout,
/// with words, and does not hang.
#[test]
fn a_server_that_stops_mid_handshake_times_out() {
    let (l, port) = listener();
    let t = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        s.write_all(format!("{V_S}\r\n").as_bytes()).unwrap();
        // the version, and then nothing: no KEXINIT
        std::thread::sleep(Duration::from_secs(4));
        drop(s);
    });
    let started = std::time::Instant::now();
    let e = Client::connect(&Login { timeout: Duration::from_millis(800), ..login(port, Auth::Password("x"), None) }).err().unwrap();
    let took = started.elapsed();
    assert!(took < Duration::from_secs(3), "waited {took:?}");
    assert!(matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock), "{e:?}");
    let _ = t.join();
}

/// A packet longer than the most taken (transport::MAX_PACKET) is refused from its first four
/// bytes, before anything is allocated for it.
#[test]
fn a_packet_over_the_maximum_is_refused() {
    let (l, port) = listener();
    let t = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        s.write_all(format!("{V_S}\r\n").as_bytes()).unwrap();
        let mut line = [0u8; 64];
        let _ = s.read(&mut line);
        // "4 GB follow"
        let _ = s.write_all(&[0xFF, 0xFF, 0xFF, 0xF0, 0, 0, 0, 0]);
        std::thread::sleep(Duration::from_millis(500));
    });
    let e = Client::connect(&login(port, Auth::Password("x"), None)).err().unwrap().to_string();
    assert!(e.contains("damaged packet") && e.contains("TooLong"), "{e}");
    let _ = t.join();
}

/// No window at first: the first write waits for the server's adjustment (400 ms later), then
/// goes; nothing is sent past the window meanwhile (the server checks).
#[test]
fn a_window_of_nothing_is_waited_for() {
    let (l, port) = listener();
    let host = HostKey::from_seed([5u8; 32]);
    let server = serve(l, host, Opts { window: 0, ..ECHO });
    let mut t = Client::connect(&login(port, Auth::Password("ไผ่-pass"), None)).unwrap().forward("127.0.0.1", 3306).unwrap();
    let started = std::time::Instant::now();
    t.write_all(b"after the adjustment").unwrap();
    assert!(started.elapsed() >= Duration::from_millis(300), "wrote before the window came: {:?}", started.elapsed());
    let mut back = [0u8; 20];
    t.read_exact(&mut back).unwrap();
    assert_eq!(&back, b"after the adjustment");
    drop(t);
    server.join().unwrap().unwrap();
}

/// The server closes the channel while the client is writing: the writes end in an error
/// (BrokenPipe), not a hang, and the client's own CLOSE and DISCONNECT still go.
#[test]
fn the_server_closing_while_we_write() {
    let (l, port) = listener();
    let host = HostKey::from_seed([5u8; 32]);
    let server = serve(l, host, Opts { close_after_first: true, ..ECHO });
    let mut t = Client::connect(&login(port, Auth::Password("ไผ่-pass"), None)).unwrap().forward("127.0.0.1", 3306).unwrap();
    let chunk = [7u8; 300];
    let mut sent = 0;
    let err = loop {
        match t.write(&chunk) {
            Ok(n) => sent += n,
            Err(e) => break e,
        }
        assert!(sent < 100_000, "still writing after {sent} bytes");
    };
    assert_eq!(err.kind(), io::ErrorKind::BrokenPipe, "{err:?}");
    let mut b = [0u8; 1];
    assert_eq!(t.read(&mut b).unwrap(), 0, "the end of the channel is read as the end");
    drop(t);
    server.join().unwrap().unwrap();
}

/// Key files that are not read, each with why (the server's host key is read the same way).
#[test]
fn key_files_that_are_not_read_say_why() {
    // an encrypted one, as ssh-keygen -N writes it: cipher aes256-ctr, kdf bcrypt
    let mut w = Writer::default();
    w.raw(b"openssh-key-v1\0").text("aes256-ctr").text("bcrypt").string(&[0u8; 24]).u32(1).string(&HostKey::from_seed([1u8; 32]).blob()).string(&[0u8; 64]);
    let wrap = |b: &[u8]| format!("-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n-----END OPENSSH PRIVATE KEY-----\n", crate::keys::base64_encode(b));
    let e = HostKey::read_openssh(&wrap(&w.0)).err().unwrap();
    assert_eq!(e, KeyFileError::Encrypted);
    assert!(e.to_string().contains("passphrase"), "{e}");
    assert_eq!(HostKey::read_openssh("PuTTY-User-Key-File-3: ssh-ed25519\n").err(), Some(KeyFileError::Putty));
    assert_eq!(HostKey::read_openssh("ssh-ed25519 AAAA... me@pc").err(), Some(KeyFileError::NotOpenSsh));
    // an RSA key in the same format
    let mut private = Writer::default();
    private.u32(9).u32(9).text("ssh-rsa").string(&[1]).string(&[3]);
    let mut w = Writer::default();
    w.raw(b"openssh-key-v1\0").text("none").text("none").string(&[]).u32(1).string(&[0u8; 8]).string(&private.0);
    assert_eq!(HostKey::read_openssh(&wrap(&w.0)).err(), Some(KeyFileError::NotEd25519));
    // and one Phai wrote itself comes back
    let k = HostKey::from_seed([4u8; 32]);
    assert_eq!(HostKey::read_openssh(&k.to_openssh("me", 7)).unwrap().fingerprint(), k.fingerprint());
}

/// The client against phai-ssh's own server (server::serve, in this process; Linux only): the
/// key exchange, the host key's signature and fingerprint, login with a key from the user's
/// authorized_keys, and the server's refusal of a way through (it forwards nothing), said in
/// words. `PHAI_SSH_SELF=user:keyfile` (a key that user's authorized_keys takes); skipped
/// without it.
#[cfg(target_os = "linux")]
#[test]
fn against_phai_ssh_s_own_server() {
    let Ok(spec) = std::env::var("PHAI_SSH_SELF") else {
        eprintln!("against_phai_ssh_s_own_server: PHAI_SSH_SELF not set, skipped");
        return;
    };
    let (user, file) = spec.split_once(':').unwrap();
    let key = HostKey::read_openssh(&std::fs::read_to_string(file).unwrap()).unwrap();
    let host = HostKey::from_seed([8u8; 32]);
    let cfg = std::sync::Arc::new(crate::server::Config { host: host.clone(), sftp_program: String::new(), guard: crate::guard::Guard::new(), door: crate::door::Live::new() });
    let (l, port) = listener();
    let server = std::thread::spawn(move || {
        for _ in 0..2 {
            let (s, peer) = l.accept().unwrap();
            let ticket = cfg.guard.admit(peer.ip(), crate::server::now()).ok().unwrap();
            crate::server::serve(s, cfg.clone(), ticket);
        }
    });
    let l = Login { user, auth: Auth::Key(&key), ..login(port, Auth::Password(""), None) };
    let c = Client::connect(&l).unwrap();
    assert_eq!(c.host_key, host.fingerprint());
    assert!(c.strict, "phai-ssh's server does strict KEX");
    let e = c.forward("127.0.0.1", 22).err().unwrap().to_string();
    assert!(e.contains("administratively prohibited") && e.contains("AllowTcpForwarding"), "{e}");
    // remembered, and another key refused with both said
    let fp = host.fingerprint();
    let e = Client::connect(&Login { known: Some("SHA256:AAAA"), ..l }).err().unwrap().to_string();
    assert!(e.contains(&format!("is {fp}, not SHA256:AAAA")), "{e}");
    server.join().unwrap();
}

/// A server without strict key exchange that would talk ChaCha20-Poly1305 (OpenSSH before 9.6):
/// open to Terrapin, so the client goes no further, and says why.
#[test]
fn a_server_open_to_terrapin_is_refused() {
    let (l, port) = listener();
    let t = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        s.write_all(format!("{V_S}\r\n").as_bytes()).unwrap();
        let mut tx = Direction::new();
        let i_s = transport::kexinit_payload(&[3u8; 16], &transport::KEX, &transport::HOST_KEYS, &transport::CIPHERS);
        let _ = s.write_all(&tx.seal(&i_s, &[0; 32]));
        let mut rest = Vec::new();
        let _ = s.read_to_end(&mut rest);
    });
    let e = Client::connect(&login(port, Auth::Password("x"), None)).err().unwrap().to_string();
    assert!(e.contains("Terrapin"), "{e}");
    let _ = t.join();
}

/// phai-ssh's own server and a client without strict key exchange (Linux only, as the server
/// is): its KEXINIT comes, then a DISCONNECT that says what to update.
#[cfg(target_os = "linux")]
#[test]
fn phai_ssh_refuses_a_client_open_to_terrapin() {
    use std::net::TcpStream;
    let cfg = std::sync::Arc::new(crate::server::Config { host: HostKey::from_seed([8u8; 32]), sftp_program: String::new(), guard: crate::guard::Guard::new(), door: crate::door::Live::new() });
    let (l, port) = listener();
    let server = std::thread::spawn(move || {
        let (s, peer) = l.accept().unwrap();
        let ticket = cfg.guard.admit(peer.ip(), crate::server::now()).ok().unwrap();
        crate::server::serve(s, cfg.clone(), ticket);
    });
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(b"SSH-2.0-OpenSSH_9.0\r\n").unwrap();
    let mut line = Vec::new();
    let mut b = [0u8; 1];
    while b[0] != b'\n' {
        s.read_exact(&mut b).unwrap();
        line.push(b[0]);
    }
    assert!(line.starts_with(b"SSH-2.0-"));
    let (mut tx, mut rx) = (Direction::new(), Direction::new());
    let i_c = transport::kexinit_payload(&[4u8; 16], &transport::KEX, &transport::HOST_KEYS, &transport::CIPHERS);
    s.write_all(&tx.seal(&i_c, &[0; 32])).unwrap();
    let mut read = || {
        let mut first = [0u8; 4];
        s.read_exact(&mut first).unwrap();
        let mut rest = vec![0u8; rx.rest_len(&first).unwrap()];
        s.read_exact(&mut rest).unwrap();
        rx.open(&first, &rest).unwrap()
    };
    assert_eq!(read()[0], transport::MSG_KEXINIT);
    let d = read();
    assert_eq!(d[0], transport::MSG_DISCONNECT);
    assert!(String::from_utf8_lossy(&d).contains("strict key exchange required"));
    server.join().unwrap();
}
