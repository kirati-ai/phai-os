//! The client side, on every system (Windows too): one connection to an SSH server, its key
//! exchange (RFC 4253 7-8, curve25519-sha256 of RFC 8731, strict KEX) and the server's host key
//! checked (ssh-ed25519, ecdsa-sha2-nistp256, rsa-sha2-512/256), the user's login (RFC 4252:
//! password, keyboard-interactive answered with it, or an ssh-ed25519 key), then one
//! "direct-tcpip" channel (RFC 4254 7.2) to a host and port as the server sees them: a
//! [`Tunnel`] that reads and writes as a socket does. For programs on this computer reaching a
//! database on a server whose port is closed (Phai Database Studio, through phai-data).
//!
//! One thread drives it: a read waits for the server's packets (answering its rekeys, global
//! requests and window adjustments on the way), a write waits for room in the server's window
//! the same way. Built from this crate's own transport, wire and keys, as the server is.

pub use crate::keys::host_signature_ok;
use crate::keys::{fingerprint_of, HostKey};
// The messages and the channel's window, shared with the server (transport.rs).
use crate::transport::{
    self, first_choice, kexinit_payload, Cipher, Direction, KexInit, CHANNEL_MAX_PACKET as MAX_PACKET, CHANNEL_WINDOW as WINDOW, KEX, KEX_STRICT_C, KEX_STRICT_S, MSG_CHANNEL_CLOSE as CHANNEL_CLOSE,
    MSG_CHANNEL_DATA as CHANNEL_DATA, MSG_CHANNEL_EOF as CHANNEL_EOF, MSG_CHANNEL_EXTENDED_DATA as CHANNEL_EXTENDED_DATA, MSG_CHANNEL_FAILURE as CHANNEL_FAILURE,
    MSG_CHANNEL_OPEN as CHANNEL_OPEN, MSG_CHANNEL_OPEN_CONFIRMATION as CHANNEL_OPEN_CONFIRMATION, MSG_CHANNEL_OPEN_FAILURE as CHANNEL_OPEN_FAILURE,
    MSG_CHANNEL_REQUEST as CHANNEL_REQUEST, MSG_CHANNEL_WINDOW_ADJUST as CHANNEL_WINDOW_ADJUST, MSG_GLOBAL_REQUEST as GLOBAL_REQUEST, MSG_REQUEST_FAILURE as REQUEST_FAILURE,
    MSG_SERVICE_REQUEST as SERVICE_REQUEST, MSG_USERAUTH_60 as USERAUTH_60, MSG_USERAUTH_BANNER as USERAUTH_BANNER, MSG_USERAUTH_FAILURE as USERAUTH_FAILURE,
    MSG_USERAUTH_INFO_RESPONSE as USERAUTH_INFO_RESPONSE, MSG_USERAUTH_REQUEST as USERAUTH_REQUEST, MSG_USERAUTH_SUCCESS as USERAUTH_SUCCESS,
};
pub use crate::transport::VERSION;
use crate::wire::{Reader, Writer};
use phai_crypto::x25519;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// The host key algorithms taken, in order of preference.
pub const HOST_KEYS: [&str; 4] = ["ssh-ed25519", "ecdsa-sha2-nistp256", "rsa-sha2-512", "rsa-sha2-256"];

/// Random bytes from the system: /dev/urandom, or Windows' RtlGenRandom.
pub fn fill_random(b: &mut [u8]) {
    #[cfg(windows)]
    {
        #[link(name = "advapi32")]
        extern "system" {
            #[link_name = "SystemFunction036"]
            fn rtl_gen_random(buf: *mut u8, len: u32) -> u8;
        }
        for chunk in b.chunks_mut(1 << 20) {
            // SAFETY: the buffer is ours and its length is given.
            let ok = unsafe { rtl_gen_random(chunk.as_mut_ptr(), chunk.len() as u32) };
            assert!(ok != 0, "RtlGenRandom failed");
        }
    }
    #[cfg(not(windows))]
    {
        std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(b)).expect("/dev/urandom");
    }
}

fn random(n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n];
    fill_random(&mut b);
    b
}

fn fail(text: impl Into<String>) -> io::Error {
    io::Error::other(text.into())
}

/// How the user proves who they are.
#[derive(Clone, Copy)]
pub enum Auth<'a> {
    /// A password: sent as "password", or as the answer to "keyboard-interactive"'s prompts when
    /// the server asks that way (sshd with PAM).
    Password(&'a str),
    /// An ssh-ed25519 key ([`HostKey::from_openssh`] reads OpenSSH's unencrypted key file).
    Key(&'a HostKey),
}

/// Where to and as whom.
#[derive(Clone, Copy)]
pub struct Login<'a> {
    pub host: &'a str,
    pub port: u16,
    pub user: &'a str,
    pub auth: Auth<'a>,
    /// The server's key as remembered (its fingerprint, `SHA256:...`): another key is refused.
    /// None the first time: the key is taken, and [`Client::host_key`] says which to remember.
    pub known: Option<&'a str>,
    /// For connecting and for each answer until logged in.
    pub timeout: Duration,
}

/// An SSH connection, logged in.
pub struct Client {
    stream: TcpStream,
    tx: Direction,
    rx: Direction,
    v_s: Vec<u8>,
    session_id: Option<[u8; 32]>,
    /// K_S of the first exchange: a rekey must show the same key.
    k_s: Vec<u8>,
    strict: bool,
    /// The server's key, as `ssh-keygen -l` writes it: `SHA256:` and base64.
    pub host_key: String,
    /// Its algorithm (ssh-ed25519...).
    pub host_key_type: String,
    /// A read or write failed: see [`Client::alive`].
    broken: bool,
}

fn disconnect_text(p: &[u8]) -> String {
    let mut r = Reader::new(&p[1..]);
    let code = r.u32().unwrap_or(0);
    let text = r.text().unwrap_or_default();
    format!("the SSH server closed the connection: {text} ({code})")
}

impl Client {
    /// Connects, agrees keys, checks the server's key and logs in.
    pub fn connect(l: &Login) -> io::Result<Client> {
        let addr = (l.host, l.port).to_socket_addrs()?.next().ok_or_else(|| fail(format!("{} not found", l.host)))?;
        let mut stream = TcpStream::connect_timeout(&addr, l.timeout)?;
        stream.set_read_timeout(Some(l.timeout))?;
        stream.set_write_timeout(Some(l.timeout))?;
        stream.set_nodelay(true)?;
        stream.write_all(format!("{VERSION}\r\n").as_bytes())?;
        // RFC 4253 4.2: lines before the version are allowed and skipped.
        let mut v_s = Vec::new();
        for _ in 0..50 {
            v_s.clear();
            let mut b = [0u8; 1];
            while v_s.len() < 255 {
                // A reset here is a server that hung up on what it did not understand.
                let n = match stream.read(&mut b) {
                    Err(e) if matches!(e.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted) => 0,
                    r => r?,
                };
                if n == 0 {
                    return Err(fail(format!("{}:{} closed without answering as an SSH server", l.host, l.port)));
                }
                if b[0] == b'\n' {
                    break;
                }
                v_s.push(b[0]);
            }
            if v_s.last() == Some(&b'\r') {
                v_s.pop();
            }
            if v_s.starts_with(b"SSH-") {
                break;
            }
        }
        if !v_s.starts_with(b"SSH-2.0-") && !v_s.starts_with(b"SSH-1.99-") {
            return Err(fail(format!("{}:{} does not answer as an SSH-2 server: {}", l.host, l.port, String::from_utf8_lossy(&v_s))));
        }
        let mut c = Client { stream, tx: Direction::new(), rx: Direction::new(), v_s, session_id: None, k_s: Vec::new(), strict: false, host_key: String::new(), host_key_type: String::new(), broken: false };
        c.kex(None)?;
        if let Some(known) = l.known.filter(|k| !k.is_empty()) {
            if known != c.host_key {
                return Err(fail(format!(
                    "the SSH server's key is {}, not {known} as remembered: someone may be between this computer and the server. If the server was installed again, forget the remembered key",
                    c.host_key
                )));
            }
        }
        c.login(l)?;
        Ok(c)
    }

    fn send(&mut self, payload: &[u8]) -> io::Result<()> {
        self.alive()?;
        let pad = random(32);
        let pkt = self.tx.seal(payload, &pad);
        let r = self.stream.write_all(&pkt);
        self.broken |= r.is_err();
        r
    }

    /// After a failed read or write the packets' order is lost (a timeout may come in the middle
    /// of one): nothing more is read or sent, so nothing wrong is taken for data.
    fn alive(&self) -> io::Result<()> {
        if self.broken {
            return Err(io::Error::new(io::ErrorKind::NotConnected, "the SSH connection broke earlier and was not used again"));
        }
        Ok(())
    }

    fn read_packet(&mut self) -> io::Result<Vec<u8>> {
        self.alive()?;
        let r = self.read_packet_now();
        self.broken |= r.is_err();
        r
    }

    fn read_packet_now(&mut self) -> io::Result<Vec<u8>> {
        let mut first = [0u8; 4];
        self.stream.read_exact(&mut first)?;
        let n = self.rx.rest_len(&first).map_err(|e| fail(format!("the SSH server sent a damaged packet ({e:?})")))?;
        let mut rest = vec![0u8; n];
        self.stream.read_exact(&mut rest)?;
        let p = self.rx.open(&first, &rest).map_err(|e| fail(format!("an SSH packet was changed on the way ({e:?})")))?;
        if p.is_empty() {
            return Err(fail("the SSH server sent an empty packet"));
        }
        Ok(p)
    }

    /// The next packet of a key exchange: IGNORE and DEBUG passed over (not in strict KEX's first
    /// exchange, where they are refused, as anything else is).
    fn kex_packet(&mut self, want: u8, first: bool) -> io::Result<Vec<u8>> {
        loop {
            let p = self.read_packet()?;
            match p[0] {
                k if k == want => return Ok(p),
                transport::MSG_DISCONNECT => return Err(fail(disconnect_text(&p))),
                transport::MSG_IGNORE | transport::MSG_DEBUG if !(first && self.strict) => {}
                k => return Err(fail(format!("the SSH server sent message {k} in the middle of the key exchange"))),
            }
        }
    }

    /// A key exchange: the first, or a rekey the server began with `theirs` (its KEXINIT).
    fn kex(&mut self, theirs: Option<Vec<u8>>) -> io::Result<()> {
        let first = self.session_id.is_none();
        let cookie: [u8; 16] = random(16).try_into().unwrap();
        let i_c = kexinit_payload(&cookie, &[KEX[0], KEX[1], KEX_STRICT_C], &HOST_KEYS, &transport::CIPHERS);
        self.send(&i_c)?;
        let i_s = match theirs {
            Some(p) => p,
            // Before the server's KEXINIT nothing is strict yet: its IGNOREs are passed over.
            None => self.kex_packet(transport::MSG_KEXINIT, false)?,
        };
        let s = KexInit::parse(&i_s).ok_or_else(|| fail("the SSH server's KEXINIT is damaged"))?;
        let none = |l: &[String]| l.iter().any(|c| c == "none");
        let agreed = (|| Some((first_choice(&KEX, &s.kex)?, first_choice(&HOST_KEYS, &s.host_key)?, first_choice(&transport::CIPHERS, &s.cipher_cs)?, first_choice(&transport::CIPHERS, &s.cipher_sc)?)))();
        let Some((_kex, host_alg, cipher_cs, cipher_sc)) = agreed.filter(|_| none(&s.comp_cs) && none(&s.comp_sc)) else {
            return Err(fail(format!(
                "the SSH server and Phai agree on no way to talk (it offers key exchange {:?}, host keys {:?}, ciphers {:?})",
                s.kex, s.host_key, s.cipher_sc
            )));
        };
        if first {
            self.strict = s.kex.iter().any(|k| k == KEX_STRICT_S);
            if self.strict && self.rx.seq != 1 {
                // Strict KEX: the server's KEXINIT must be its first packet (Terrapin).
                return Err(fail("the SSH server sent packets before its KEXINIT"));
            }
        }
        if !self.strict && (cipher_cs == transport::CIPHERS[0] || cipher_sc == transport::CIPHERS[0]) {
            // ChaCha20-Poly1305 without strict key exchange is open to Terrapin (CVE-2023-48795):
            // someone on the way can drop packets unseen. The KEXINITs were sent together, so
            // the choice cannot be changed now: refused, as the server should be updated.
            return Err(fail("the SSH server has no strict key exchange and would talk ChaCha20-Poly1305: open to the Terrapin attack (CVE-2023-48795), refused; update the server (OpenSSH 9.6 or later)"));
        }
        let mut private = [0u8; 32];
        fill_random(&mut private);
        let q_c = x25519::public(&private);
        let mut w = Writer::new(transport::MSG_KEX_ECDH_INIT);
        w.string(&q_c);
        self.send(&w.0)?;
        let reply = self.kex_packet(transport::MSG_KEX_ECDH_REPLY, first)?;
        let mut r = Reader::new(&reply[1..]);
        let (Ok(k_s), Ok(q_s), Ok(sig)) = (r.string(), r.string(), r.string()) else { return Err(fail("the SSH server's key exchange reply is damaged")) };
        let q_s: [u8; 32] = q_s.try_into().map_err(|_| fail("the SSH server's key exchange value is not 32 bytes"))?;
        let shared = x25519::x25519(&private, &q_s);
        // all bytes looked at, whatever they are: the secret's first non-zero byte is not told
        if shared.iter().fold(0u8, |a, b| a | b) == 0 {
            return Err(fail("the SSH server's key exchange value is not acceptable"));
        }
        let h = transport::exchange_hash(VERSION.as_bytes(), &self.v_s, &i_c, &i_s, k_s, &q_c, &q_s, &shared);
        if !host_signature_ok(&host_alg, k_s, &h, sig) {
            return Err(fail("the SSH server's signature does not match its key: refused"));
        }
        if first {
            self.k_s = k_s.to_vec();
            self.host_key = fingerprint_of(k_s);
            self.host_key_type = host_alg.clone();
        } else if k_s != self.k_s.as_slice() {
            return Err(fail("the SSH server showed another key when the keys were renewed: refused"));
        }
        let sid = *self.session_id.get_or_insert(h);
        let (klen_cs, ivlen_cs) = Cipher::sizes(&cipher_cs);
        let (klen_sc, ivlen_sc) = Cipher::sizes(&cipher_sc);
        let iv_cs = transport::derive(&shared, &h, b'A', &sid, ivlen_cs.max(1));
        let iv_sc = transport::derive(&shared, &h, b'B', &sid, ivlen_sc.max(1));
        let key_cs = transport::derive(&shared, &h, b'C', &sid, klen_cs);
        let key_sc = transport::derive(&shared, &h, b'D', &sid, klen_sc);
        self.send(&[transport::MSG_NEWKEYS])?;
        self.tx.cipher = Cipher::new(&cipher_cs, &key_cs, &iv_cs);
        if self.strict {
            self.tx.seq = 0;
        }
        self.kex_packet(transport::MSG_NEWKEYS, first)?;
        self.rx.cipher = Cipher::new(&cipher_sc, &key_sc, &iv_sc);
        if self.strict {
            self.rx.seq = 0;
        }
        Ok(())
    }

    /// A packet that is not the one awaited: the server's rekey, requests and notes answered.
    /// Returns it when the caller must look at it.
    fn other(&mut self, p: Vec<u8>) -> io::Result<Option<Vec<u8>>> {
        match p[0] {
            transport::MSG_DISCONNECT => Err(fail(disconnect_text(&p))),
            transport::MSG_IGNORE | transport::MSG_DEBUG | transport::MSG_UNIMPLEMENTED | transport::MSG_EXT_INFO | USERAUTH_BANNER => Ok(None),
            transport::MSG_KEXINIT => self.kex(Some(p)).map(|_| None),
            GLOBAL_REQUEST => {
                let mut r = Reader::new(&p[1..]);
                let _ = r.text();
                if r.boolean().unwrap_or(false) {
                    self.send(&[REQUEST_FAILURE])?;
                }
                Ok(None)
            }
            _ => Ok(Some(p)),
        }
    }

    /// The next packet the caller cares about.
    fn next(&mut self) -> io::Result<Vec<u8>> {
        loop {
            let p = self.read_packet()?;
            if let Some(p) = self.other(p)? {
                return Ok(p);
            }
        }
    }

    fn login(&mut self, l: &Login) -> io::Result<()> {
        let mut w = Writer::new(SERVICE_REQUEST);
        w.text("ssh-userauth");
        self.send(&w.0)?;
        let p = self.next()?;
        if p[0] != transport::MSG_SERVICE_ACCEPT {
            return Err(fail("the SSH server would not let this computer log in (no ssh-userauth)"));
        }
        let methods = |p: &[u8]| Reader::new(&p[1..]).name_list().unwrap_or_default().join(", ");
        match &l.auth {
            Auth::Key(k) => {
                let mut sign = Writer::default();
                sign.string(&self.session_id.unwrap()).byte(USERAUTH_REQUEST).text(l.user).text("ssh-connection").text("publickey").boolean(true).text("ssh-ed25519").string(&k.blob());
                let mut w = Writer::new(USERAUTH_REQUEST);
                w.text(l.user).text("ssh-connection").text("publickey").boolean(true).text("ssh-ed25519").string(&k.blob()).string(&k.sign(&sign.0));
                self.send(&w.0)?;
                let p = self.next()?;
                match p[0] {
                    USERAUTH_SUCCESS => Ok(()),
                    USERAUTH_FAILURE => Err(fail(format!("the SSH server did not take this key for {} (it takes: {})", l.user, methods(&p)))),
                    k => Err(fail(format!("the SSH server answered the key with message {k}"))),
                }
            }
            Auth::Password(pw) => {
                let mut w = Writer::new(USERAUTH_REQUEST);
                w.text(l.user).text("ssh-connection").text("password").boolean(false).text(pw);
                self.send(&w.0)?;
                let p = self.next()?;
                match p[0] {
                    USERAUTH_SUCCESS => return Ok(()),
                    USERAUTH_60 => return Err(fail(format!("the SSH server asks {} to change their password first: log in once with ssh and change it", l.user))),
                    USERAUTH_FAILURE if Reader::new(&p[1..]).name_list().unwrap_or_default().iter().any(|m| m == "keyboard-interactive") => {}
                    USERAUTH_FAILURE => return Err(fail(format!("the SSH server turned the password for {} away (it takes: {})", l.user, methods(&p)))),
                    k => return Err(fail(format!("the SSH server answered the password with message {k}"))),
                }
                // keyboard-interactive (RFC 4256): each prompt answered with the password.
                let mut w = Writer::new(USERAUTH_REQUEST);
                w.text(l.user).text("ssh-connection").text("keyboard-interactive").text("").text("");
                self.send(&w.0)?;
                for _ in 0..8 {
                    let p = self.next()?;
                    match p[0] {
                        USERAUTH_SUCCESS => return Ok(()),
                        USERAUTH_FAILURE => return Err(fail(format!("the SSH server turned the password for {} away (it takes: {})", l.user, methods(&p)))),
                        USERAUTH_60 => {
                            let mut r = Reader::new(&p[1..]);
                            let (_, _, _) = (r.text(), r.text(), r.text());
                            let n = r.u32().unwrap_or(0).min(16);
                            let mut w = Writer::new(USERAUTH_INFO_RESPONSE);
                            w.u32(n);
                            for _ in 0..n {
                                let (_prompt, _echo) = (r.text(), r.boolean());
                                w.text(pw);
                            }
                            self.send(&w.0)?;
                        }
                        k => return Err(fail(format!("the SSH server answered with message {k} while logging in"))),
                    }
                }
                Err(fail("the SSH server kept asking questions: not logged in"))
            }
        }
    }

    /// A way through the server to `host:port` as the server sees it (often 127.0.0.1:3306).
    pub fn forward(mut self, host: &str, port: u16) -> io::Result<Tunnel> {
        let mut w = Writer::new(CHANNEL_OPEN);
        w.text("direct-tcpip").u32(0).u32(WINDOW).u32(MAX_PACKET).text(host).u32(port as u32).text("127.0.0.1").u32(0);
        self.send(&w.0)?;
        let p = self.next()?;
        let mut r = Reader::new(&p[1..]);
        match p[0] {
            CHANNEL_OPEN_CONFIRMATION => {
                let (Ok(0), Ok(remote), Ok(window), Ok(max)) = (r.u32(), r.u32(), r.u32(), r.u32()) else { return Err(fail("the SSH server's channel confirmation is damaged")) };
                // Once logged in, a quiet database connection may wait as long as it likes;
                // the caller sets its own limits (Tunnel::set_read_timeout).
                self.stream.set_read_timeout(None)?;
                Ok(Tunnel { c: self, remote, window: window as u64, max: max.clamp(1, MAX_PACKET), inbuf: Vec::new(), at: 0, consumed: 0, eof: false, closed: false, ended: false })
            }
            CHANNEL_OPEN_FAILURE => {
                let _ = r.u32();
                let code = r.u32().unwrap_or(0);
                let text = r.text().unwrap_or_default();
                let why = match code {
                    1 => " - the server forbids it (sshd_config's AllowTcpForwarding)",
                    2 => " - nothing answers there",
                    _ => "",
                };
                Err(fail(format!("the SSH server would not open the way to {host}:{port}: {text} ({code}){why}")))
            }
            k => Err(fail(format!("the SSH server answered the channel with message {k}"))),
        }
    }
}

/// A way through the server: reads and writes as a socket to `host:port` would.
pub struct Tunnel {
    c: Client,
    remote: u32,
    /// What the server still takes from us.
    window: u64,
    max: u32,
    inbuf: Vec<u8>,
    at: usize,
    /// Read since the last window adjustment.
    consumed: u32,
    eof: bool,
    /// Our CHANNEL_CLOSE was sent.
    closed: bool,
    /// The server's CHANNEL_CLOSE came.
    ended: bool,
}

impl Tunnel {
    /// The server's key (`SHA256:...`), to remember.
    pub fn host_key(&self) -> &str {
        &self.c.host_key
    }

    pub fn set_read_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        self.c.stream.set_read_timeout(d)
    }

    pub fn set_write_timeout(&self, d: Option<Duration>) -> io::Result<()> {
        self.c.stream.set_write_timeout(d)
    }

    /// One packet from the server, taken in.
    fn pump(&mut self) -> io::Result<()> {
        let p = self.c.next()?;
        let mut r = Reader::new(&p[1..]);
        let bad = || fail("the SSH server sent a damaged channel message");
        match p[0] {
            CHANNEL_DATA => {
                let (_, data) = (r.u32(), r.string().map_err(|_| bad())?);
                if self.inbuf.len() - self.at + data.len() > WINDOW as usize + MAX_PACKET as usize {
                    return Err(fail("the SSH server sent more than it was allowed to"));
                }
                if self.at > 0 && self.at == self.inbuf.len() {
                    self.inbuf.clear();
                    self.at = 0;
                }
                self.inbuf.extend_from_slice(data);
            }
            CHANNEL_EXTENDED_DATA => {
                let (_, _, data) = (r.u32(), r.u32(), r.string().map_err(|_| bad())?);
                self.consumed += data.len() as u32;
                self.adjust()?;
            }
            CHANNEL_WINDOW_ADJUST => {
                let (_, n) = (r.u32(), r.u32().map_err(|_| bad())?);
                self.window = (self.window + n as u64).min(u32::MAX as u64);
            }
            CHANNEL_EOF => self.eof = true,
            CHANNEL_CLOSE => {
                self.ended = true;
                if !self.closed {
                    self.closed = true;
                    let mut w = Writer::new(CHANNEL_CLOSE);
                    w.u32(self.remote);
                    let _ = self.c.send(&w.0);
                }
                self.eof = true;
            }
            CHANNEL_REQUEST => {
                let (_, _) = (r.u32(), r.text());
                if r.boolean().unwrap_or(false) {
                    let mut w = Writer::new(CHANNEL_FAILURE);
                    w.u32(self.remote);
                    self.c.send(&w.0)?;
                }
            }
            _ => {
                let mut w = Writer::new(transport::MSG_UNIMPLEMENTED);
                w.u32(self.c.rx.seq.wrapping_sub(1));
                self.c.send(&w.0)?;
            }
        }
        Ok(())
    }

    /// Room given back to the server once half the window was read.
    fn adjust(&mut self) -> io::Result<()> {
        if self.consumed >= WINDOW / 2 {
            let mut w = Writer::new(CHANNEL_WINDOW_ADJUST);
            w.u32(self.remote).u32(self.consumed);
            self.consumed = 0;
            self.c.send(&w.0)?;
        }
        Ok(())
    }
}

impl Read for Tunnel {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.at == self.inbuf.len() {
            if self.eof {
                return Ok(0);
            }
            self.pump()?;
        }
        let n = buf.len().min(self.inbuf.len() - self.at);
        buf[..n].copy_from_slice(&self.inbuf[self.at..self.at + n]);
        self.at += n;
        if self.at == self.inbuf.len() {
            self.inbuf.clear();
            self.at = 0;
        }
        self.consumed += n as u32;
        self.adjust()?;
        Ok(n)
    }
}

impl Write for Tunnel {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        while self.window == 0 {
            if self.closed || self.ended {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            self.pump()?;
        }
        if self.closed || self.ended {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let n = buf.len().min(self.window as usize).min(self.max as usize);
        let mut w = Writer::new(CHANNEL_DATA);
        w.u32(self.remote).string(&buf[..n]);
        self.c.send(&w.0)?;
        self.window -= n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Tunnel {
    /// RFC 4254 5.3: our CLOSE, the server's CLOSE awaited (what still comes is let go), then
    /// DISCONNECT and what is left read to its end, so neither side's socket is reset with
    /// data unread. Two seconds at most for each wait: a server that is gone does not hold the
    /// program.
    fn drop(&mut self) {
        let _ = self.c.stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = self.c.stream.set_write_timeout(Some(Duration::from_secs(2)));
        let mut ok = true;
        if !self.closed {
            self.closed = true;
            let mut w = Writer::new(CHANNEL_CLOSE);
            w.u32(self.remote);
            ok = self.c.send(&w.0).is_ok();
        }
        let start = std::time::Instant::now();
        while ok && !self.ended && start.elapsed() < Duration::from_secs(2) {
            self.inbuf.clear();
            self.at = 0;
            ok = self.pump().is_ok();
        }
        if !ok {
            self.c.broken = true;
        }
        self.c.bye();
    }
}

impl Client {
    /// DISCONNECT ("by application", RFC 4253 11.1), then what is left read to its end, two
    /// seconds at most; nothing when the connection broke. Once.
    fn bye(&mut self) {
        if !self.broken {
            let _ = self.stream.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = self.stream.set_write_timeout(Some(Duration::from_secs(2)));
            let mut w = Writer::new(transport::MSG_DISCONNECT);
            w.u32(11).text("bye").text("");
            if self.send(&w.0).is_ok() {
                let _ = self.stream.shutdown(std::net::Shutdown::Write);
                let mut sink = [0u8; 4096];
                let start = std::time::Instant::now();
                while start.elapsed() < Duration::from_secs(2) {
                    match self.stream.read(&mut sink) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
            }
        }
        self.broken = true;
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

/// A client let go without a way opened (logged in to learn the server's key, a refused key or
/// password) says goodbye too, rather than dropping the socket.
impl Drop for Client {
    fn drop(&mut self) {
        self.bye();
    }
}

#[cfg(test)]
#[path = "client_tests.rs"]
mod tests;
