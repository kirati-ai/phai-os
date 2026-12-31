//! One SSH connection on Linux: version exchange, key exchange (and the client's rekeys),
//! user authentication, and session channels (RFC 4254) with a pty or pipes.

use crate::auth::{self, User};
use crate::door::{Answer, Live, Turned};
use crate::guard::{Guard, Ticket};
use crate::keys::{authorized_keys, HostKey, UserKey};
use crate::transport::{self, Agreed, Cipher, Direction, KexInit};
use crate::wire::{Reader, Writer};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub use crate::transport::VERSION;

// The messages and the channel's window, shared with the client (transport.rs).
use crate::transport::{
    CHANNEL_MAX_PACKET as MAX_PACKET_OUT, CHANNEL_WINDOW as WINDOW, MSG_CHANNEL_CLOSE as CHANNEL_CLOSE, MSG_CHANNEL_DATA as CHANNEL_DATA, MSG_CHANNEL_EOF as CHANNEL_EOF,
    MSG_CHANNEL_EXTENDED_DATA as CHANNEL_EXTENDED_DATA, MSG_CHANNEL_FAILURE as CHANNEL_FAILURE, MSG_CHANNEL_OPEN as CHANNEL_OPEN, MSG_CHANNEL_OPEN_CONFIRMATION as CHANNEL_OPEN_CONFIRMATION,
    MSG_CHANNEL_OPEN_FAILURE as CHANNEL_OPEN_FAILURE, MSG_CHANNEL_REQUEST as CHANNEL_REQUEST, MSG_CHANNEL_SUCCESS as CHANNEL_SUCCESS, MSG_CHANNEL_WINDOW_ADJUST as CHANNEL_WINDOW_ADJUST,
    MSG_GLOBAL_REQUEST as GLOBAL_REQUEST, MSG_REQUEST_FAILURE as REQUEST_FAILURE, MSG_USERAUTH_60 as USERAUTH_PK_OK, MSG_USERAUTH_60 as USERAUTH_INFO_REQUEST, MSG_USERAUTH_FAILURE as USERAUTH_FAILURE,
    MSG_USERAUTH_INFO_RESPONSE as USERAUTH_INFO_RESPONSE,
    MSG_USERAUTH_REQUEST as USERAUTH_REQUEST, MSG_USERAUTH_SUCCESS as USERAUTH_SUCCESS,
};

/// How long a client has to log in, from its first byte (sshd's LoginGraceTime): whatever it
/// sends meanwhile, it does not get longer.
const LOGIN_GRACE: Duration = Duration::from_secs(120);
/// The most `env` requests kept on one channel, and the longest value.
const MAX_ENV: usize = 32;
/// The longest password hashed.
const MAX_PASSWORD: usize = 1024;
const MAX_ENV_VALUE: usize = 1024;

extern "C" {
    fn posix_openpt(flags: i32) -> i32;
    fn grantpt(fd: i32) -> i32;
    fn unlockpt(fd: i32) -> i32;
    fn ptsname_r(fd: i32, buf: *mut u8, len: usize) -> i32;
    fn ioctl(fd: i32, req: u64, arg: *const u8) -> i32;
    fn setsid() -> i32;
    fn setgid(gid: u32) -> i32;
    fn setuid(uid: u32) -> i32;
    fn setgroups(n: usize, list: *const u32) -> i32;
    fn kill(pid: i32, sig: i32) -> i32;
}
const O_RDWR: i32 = 2;
const O_NOCTTY: i32 = 0o400;
const O_CLOEXEC: i32 = 0o2000000;
const TIOCSCTTY: u64 = 0x540E;
const TIOCSWINSZ: u64 = 0x5414;

extern "C" {
    fn getrandom(buf: *mut u8, len: usize, flags: u32) -> isize;
}

/// Random bytes from the kernel: getrandom(2), which needs no /dev (and waits, at boot, until
/// the kernel's pool is ready); /dev/urandom only if the call is not there. Without either the
/// server cannot be safe, so it stops.
pub fn random(n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n];
    let mut got = 0;
    while got < n {
        // SAFETY: writes at most n - got bytes into b's buffer from b[got].
        let r = unsafe { getrandom(b[got..].as_mut_ptr(), n - got, 0) };
        if r > 0 {
            got += r as usize;
        } else if std::io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("no source of random bytes");
            break;
        }
    }
    b
}

/// The sending side, shared by the reading thread and each channel's pumps.
struct Tx {
    state: Mutex<TxState>,
    cond: Condvar,
}

struct TxState {
    stream: TcpStream,
    dir: Direction,
    /// Between our KEXINIT and NEWKEYS only key exchange messages may go (RFC 4253 7.1).
    in_kex: bool,
    /// Answers of the reading thread kept until the new keys are in use ([`Tx::reply`]), and their bytes.
    held: Vec<Vec<u8>>,
    held_bytes: usize,
    closed: bool,
}

/// The most answers kept while keys change. What a client may still send then is what was on its way (its window), and its
/// answers are a few bytes each: more is a client that never ends the change.
const MAX_HELD: usize = 1024;
const MAX_HELD_BYTES: usize = 256 << 10;

/// The messages that may go while keys change (RFC 4253 7.1).
fn of_kex(payload: &[u8]) -> bool {
    matches!(payload.first().copied().unwrap_or(0), 1..=4 | 20..=49)
}

impl Tx {
    fn send(&self, payload: &[u8]) -> io::Result<()> {
        let mut s = self.state.lock().unwrap();
        while s.in_kex && !of_kex(payload) && !s.closed {
            s = self.cond.wait(s).unwrap();
        }
        self.put(&mut s, payload)
    }

    /// [`Tx::send`] for the thread that reads: it never waits for the new keys, since it is the one that reads them. What may not
    /// go yet is kept, and goes first of all under the new keys. (It waited until 2026-12-27: whatever was sent to this
    /// server past [`transport::REKEY_BYTES`] stood still for ever, at the first window given back during the change.)
    fn reply(&self, payload: &[u8]) -> io::Result<()> {
        let mut s = self.state.lock().unwrap();
        if !s.in_kex || of_kex(payload) || s.closed {
            return self.put(&mut s, payload);
        }
        if s.held.len() >= MAX_HELD || s.held_bytes + payload.len() > MAX_HELD_BYTES {
            s.closed = true;
            let _ = s.stream.shutdown(std::net::Shutdown::Both);
            self.cond.notify_all();
            return Err(io::Error::other("too much asked while keys change"));
        }
        s.held_bytes += payload.len();
        s.held.push(payload.to_vec());
        Ok(())
    }

    fn put(&self, s: &mut TxState, payload: &[u8]) -> io::Result<()> {
        if s.closed {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        // never past the last packet one set of keys may carry (the rekey asked for long before)
        if s.dir.exhausted() {
            s.closed = true;
            let _ = s.stream.shutdown(std::net::Shutdown::Both);
            self.cond.notify_all();
            return Err(io::Error::other("no new keys in time"));
        }
        let pad = random(32);
        let pkt = s.dir.seal(payload, &pad);
        s.stream.write_all(&pkt)
    }

    /// NEWKEYS, then the new keys from the very next packet (7.3).
    fn newkeys(&self, cipher: Cipher, reset_seq: bool) -> io::Result<()> {
        let mut s = self.state.lock().unwrap();
        let pkt = s.dir.seal(&[transport::MSG_NEWKEYS], &random(32));
        s.stream.write_all(&pkt)?;
        s.dir.set_cipher(cipher);
        if reset_seq {
            s.dir.seq = 0;
        }
        Ok(())
    }

    fn kex_began(&self) {
        self.state.lock().unwrap().in_kex = true;
    }

    /// The new keys are in use both ways: what was kept goes, in its order, before what others wait to send.
    fn kex_over(&self) -> io::Result<()> {
        let mut s = self.state.lock().unwrap();
        s.in_kex = false;
        s.held_bytes = 0;
        let sent = std::mem::take(&mut s.held).iter().try_for_each(|p| self.put(&mut s, p));
        self.cond.notify_all();
        sent
    }

    fn close(&self) {
        let mut s = self.state.lock().unwrap();
        s.closed = true;
        let _ = s.stream.shutdown(std::net::Shutdown::Both);
        self.cond.notify_all();
    }

    fn disconnect(&self, reason: u32, text: &str) {
        let mut w = Writer::new(transport::MSG_DISCONNECT);
        w.u32(reason).text(text).text("");
        let _ = self.send(&w.0);
        self.close();
    }
}

/// A session channel.
struct Channel {
    remote: u32,
    max_packet: u32,
    /// What the client still takes (RFC 4254 5.2).
    window: Mutex<u64>,
    window_cond: Condvar,
    /// The way to the process's input: the pty's master or a pipe, or a way through's socket.
    stdin: Mutex<Option<Arc<Feed>>>,
    pty: Mutex<Option<Pty>>,
    env: Mutex<Vec<(String, String)>>,
    pid: Mutex<Option<i32>>,
    /// The process ended and left nobody in its group: its number may be another's by now.
    empty: Mutex<bool>,
    /// Received and not yet given back by WINDOW_ADJUST.
    consumed: Mutex<u32>,
    closed: Mutex<bool>,
    /// A way through (direct-tcpip): the socket to the host and port, to shut when the client
    /// says EOF or goes.
    tcp: Mutex<Option<TcpStream>>,
}

impl Channel {
    /// `n` bytes of the client's went to where they go: once half its window is used up, the message that gives it back.
    fn given_back(&self, n: usize) -> Option<Vec<u8>> {
        let mut c = self.consumed.lock().unwrap();
        *c += n as u32;
        if *c < WINDOW / 2 {
            return None;
        }
        let mut w = Writer::new(CHANNEL_WINDOW_ADJUST);
        w.u32(self.remote).u32(std::mem::take(&mut *c));
        Some(w.0)
    }
}

/// What the client sent for a program's input, written by a thread of its own: a program slow to read holds up its own channel
/// alone, never the thread that reads the connection. (That thread wrote it itself until 2026-12-27: a program that waits to
/// write before it reads on, as `cat` does, stood still for ever with it when keys changed.) The client's window bounds it.
struct Feed {
    state: Mutex<Fed>,
    cond: Condvar,
}

#[derive(Default)]
struct Fed {
    queue: std::collections::VecDeque<Vec<u8>>,
    /// Bytes taken in and not yet written.
    bytes: usize,
    /// No more comes: what is here is written, then the input ends.
    ended: bool,
    /// The channel is gone: what is here is dropped.
    stopped: bool,
}

impl Feed {
    fn start(tx: Arc<Tx>, ch: &Arc<Channel>, mut to: std::fs::File) -> Arc<Feed> {
        let feed = Arc::new(Feed { state: Mutex::new(Fed::default()), cond: Condvar::new() });
        let (f, ch) = (feed.clone(), ch.clone());
        std::thread::spawn(move || {
            while let Some(data) = f.next() {
                // An input that is closed takes nothing more: the bytes are passed over, as before, and the window goes on.
                let _ = to.write_all(&data);
                f.state.lock().unwrap().bytes -= data.len();
                if let Some(m) = ch.given_back(data.len()).filter(|_| !*ch.closed.lock().unwrap()) {
                    if tx.send(&m).is_err() {
                        break;
                    }
                }
            }
            drop(to);
            if let Some(t) = ch.tcp.lock().unwrap().as_ref() {
                let _ = t.shutdown(std::net::Shutdown::Write);
            }
        });
        feed
    }

    /// The next to write; None at the end.
    fn next(&self) -> Option<Vec<u8>> {
        let mut s = self.state.lock().unwrap();
        loop {
            if s.stopped {
                return None;
            }
            if let Some(d) = s.queue.pop_front() {
                return Some(d);
            }
            if s.ended {
                return None;
            }
            s = self.cond.wait(s).unwrap();
        }
    }

    /// False when the client went past its window (RFC 4254 5.2).
    fn push(&self, data: &[u8]) -> bool {
        let mut s = self.state.lock().unwrap();
        if s.bytes + data.len() > WINDOW as usize {
            return false;
        }
        if !data.is_empty() && !s.ended && !s.stopped {
            s.bytes += data.len();
            s.queue.push_back(data.to_vec());
            self.cond.notify_one();
        }
        true
    }

    fn end(&self) {
        self.state.lock().unwrap().ended = true;
        self.cond.notify_one();
    }

    fn stop(&self) {
        let mut s = self.state.lock().unwrap();
        s.stopped = true;
        s.queue.clear();
        self.cond.notify_one();
    }
}

struct Pty {
    master: std::fs::File,
    slave_path: String,
    term: String,
}

fn winsize(cols: u32, rows: u32, wpx: u32, hpx: u32) -> [u8; 8] {
    let mut w = [0u8; 8];
    w[0..2].copy_from_slice(&(rows as u16).to_ne_bytes());
    w[2..4].copy_from_slice(&(cols as u16).to_ne_bytes());
    w[4..6].copy_from_slice(&(wpx as u16).to_ne_bytes());
    w[6..8].copy_from_slice(&(hpx as u16).to_ne_bytes());
    w
}

fn open_pty() -> io::Result<(std::fs::File, String)> {
    // SAFETY: posix_openpt/grantpt/unlockpt/ptsname_r on a descriptor this function owns; the
    // name is written into `buf`, at most its length.
    unsafe {
        let fd = posix_openpt(O_RDWR | O_NOCTTY | O_CLOEXEC);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let f = std::fs::File::from_raw_fd(fd);
        if grantpt(fd) != 0 || unlockpt(fd) != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buf = [0u8; 64];
        if ptsname_r(fd, buf.as_mut_ptr(), buf.len()) != 0 {
            return Err(io::Error::last_os_error());
        }
        let n = buf.iter().position(|b| *b == 0).unwrap_or(0);
        Ok((f, String::from_utf8_lossy(&buf[..n]).into_owned()))
    }
}

pub struct Config {
    pub host: HostKey,
    pub sftp_program: String,
    /// What is kept per client address (main.rs admits each connection through it).
    pub guard: Guard,
    /// ให้ช่างเข้าดูแล: a helper let in at the screen (door.rs).
    pub door: Arc<Live>,
}

/// Seconds since 1970 (the guard's clock).
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

struct Conn {
    tx: Arc<Tx>,
    rx: Direction,
    stream: TcpStream,
    cfg: Arc<Config>,
    peer: String,
    v_c: Vec<u8>,
    i_s: Vec<u8>,
    i_c: Vec<u8>,
    agreed: Option<Agreed>,
    session_id: Option<[u8; 32]>,
    /// Set by NEWKEYS from us; the client's NEWKEYS switches `rx`.
    pending_rx: Option<Cipher>,
    first_kex_done: bool,
    skip_guess: bool,
    /// A KEXINIT came in this round: only then is a KEX_ECDH_INIT taken.
    kex_round: bool,
    /// The client asked for ssh-userauth (RFC 4252 4).
    userauth_service: bool,
    started: Instant,
    /// The request at the door this connection waits on; Some(0): told to come as root, then turned away.
    asking: Option<u64>,
    /// The visit this connection belongs to (the request that let it in).
    guest: Option<u64>,
    ticket: Option<Ticket>,
    user: Option<User>,
    auth_tries: u32,
    channels: HashMap<u32, Arc<Channel>>,
    next_channel: u32,
}

fn log(peer: &str, s: &str) {
    eprintln!("phai-ssh {peer}: {s}");
}

/// Serves one client until it goes; `ticket` is its place in the guard, given back at the end.
pub fn serve(stream: TcpStream, cfg: Arc<Config>, ticket: Ticket) {
    let peer = stream.peer_addr().map(|a| a.to_string()).unwrap_or_default();
    let _ = stream.set_nodelay(true);
    let Ok(wstream) = stream.try_clone() else { return };
    let tx = Arc::new(Tx { state: Mutex::new(TxState { stream: wstream, dir: Direction::new(), in_kex: false, held: Vec::new(), held_bytes: 0, closed: false }), cond: Condvar::new() });
    let mut c = Conn {
        tx,
        rx: Direction::new(),
        stream,
        cfg,
        peer: peer.clone(),
        v_c: Vec::new(),
        i_s: Vec::new(),
        i_c: Vec::new(),
        agreed: None,
        session_id: None,
        pending_rx: None,
        first_kex_done: false,
        skip_guess: false,
        kex_round: false,
        userauth_service: false,
        started: Instant::now(),
        asking: None,
        guest: None,
        ticket: Some(ticket),
        user: None,
        auth_tries: 0,
        channels: HashMap::new(),
        next_channel: 0,
    };
    let r = c.run();
    if let Err(e) = r {
        if e.kind() != io::ErrorKind::UnexpectedEof {
            log(&peer, &format!("closed: {e}"));
        }
    }
    for ch in c.channels.values() {
        hang_up(ch);
    }
    c.tx.close();
    if let Some(id) = c.asking {
        c.cfg.door.door().gave_up(id);
    }
    if let Some(id) = c.guest {
        // a helper's visit is over: what does not end at the hang-up is ended
        std::thread::sleep(Duration::from_millis(500));
        for ch in c.channels.values() {
            end(ch);
        }
        c.cfg.door.went(id);
        log(&peer, "the helper is out");
        crate::access::log_door(&crate::access::Machine::this(), "phai-ssh", &format!("the helper from {} is out", c.address()));
    }
    if let Some(t) = c.ticket.take() {
        c.cfg.guard.gone(t);
    }
}

fn hang_up(ch: &Channel) {
    *ch.closed.lock().unwrap() = true;
    ch.window_cond.notify_all();
    if let Some(f) = ch.stdin.lock().unwrap().take() {
        f.stop();
    }
    if let Some(t) = ch.tcp.lock().unwrap().take() {
        let _ = t.shutdown(std::net::Shutdown::Both);
    }
    if let Some(pid) = ch.pid.lock().unwrap().filter(|_| !*ch.empty.lock().unwrap()) {
        // SAFETY: kill(2) to the session's process group (the child called setsid).
        unsafe { kill(-pid, 1) }; // SIGHUP, as a terminal hanging up
    }
}

/// The session's process group killed, if anything of it is left.
fn end(ch: &Channel) {
    if let Some(pid) = ch.pid.lock().unwrap().filter(|_| !*ch.empty.lock().unwrap()) {
        // SAFETY: kill(2) to the session's process group (the child called setsid).
        unsafe { kill(-pid, 9) };
    }
}

fn bad(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s.to_string())
}

impl Conn {
    fn run(&mut self) -> io::Result<()> {
        self.stream.set_read_timeout(Some(LOGIN_GRACE))?;
        // RFC 4253 4.2: our version, then theirs (lines before it are allowed and skipped).
        self.tx.state.lock().unwrap().stream.write_all(format!("{VERSION}\r\n").as_bytes())?;
        let mut line = Vec::new();
        for _ in 0..50 {
            line.clear();
            let mut b = [0u8; 1];
            while line.len() < 255 {
                self.stream.read_exact(&mut b)?;
                if b[0] == b'\n' {
                    break;
                }
                line.push(b[0]);
            }
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if line.starts_with(b"SSH-2.0-") || line.starts_with(b"SSH-1.99-") {
                break;
            }
        }
        if !line.starts_with(b"SSH-") {
            return Err(bad("no SSH version line"));
        }
        self.v_c = line.clone();
        self.send_kexinit()?;
        // Until it has logged in, a client has LOGIN_GRACE from its first byte, however busy it
        // keeps the line; afterwards a quiet session may stay as long as it likes.
        loop {
            if self.user.is_none() {
                let left = LOGIN_GRACE.saturating_sub(self.started.elapsed());
                if left.is_zero() {
                    self.tx.disconnect(2, "login time is over");
                    return Err(bad("login time is over"));
                }
                self.stream.set_read_timeout(Some(left))?;
            } else {
                self.stream.set_read_timeout(None)?;
            }
            let (payload, seq) = self.read_packet()?;
            self.handle(&payload, seq)?;
            // new keys asked for in time, either way (the sequence number is ChaCha20's nonce)
            if self.first_kex_done && !self.tx.state.lock().unwrap().in_kex && (self.rx.needs_rekey() || self.tx.state.lock().unwrap().dir.needs_rekey()) {
                self.send_kexinit()?;
            }
        }
    }

    fn read_packet(&mut self) -> io::Result<(Vec<u8>, u32)> {
        let mut first = [0u8; 4];
        self.stream.read_exact(&mut first)?;
        let n = self.rx.rest_len(&first).map_err(|e| bad(&format!("{e:?}")))?;
        if self.rx.exhausted() {
            self.tx.disconnect(2, "no new keys in time");
            return Err(bad("no new keys in time"));
        }
        let mut rest = vec![0u8; n];
        self.stream.read_exact(&mut rest)?;
        let seq = self.rx.seq;
        let p = self.rx.open(&first, &rest).map_err(|e| {
            self.tx.disconnect(2, "packet error");
            bad(&format!("{e:?}"))
        })?;
        if p.is_empty() {
            return Err(bad("empty packet"));
        }
        Ok((p, seq))
    }

    fn send_kexinit(&mut self) -> io::Result<()> {
        let cookie: [u8; 16] = random(16).try_into().unwrap();
        self.i_s = KexInit::ours(&cookie, true);
        self.tx.kex_began();
        self.tx.reply(&self.i_s.clone())
    }

    fn handle(&mut self, p: &[u8], seq: u32) -> io::Result<()> {
        let kind = p[0];
        let strict = self.agreed.as_ref().is_some_and(|a| a.strict);
        // Strict KEX: during the first exchange nothing but its own messages (Terrapin).
        if !self.first_kex_done
            && !matches!(kind, transport::MSG_KEXINIT | transport::MSG_KEX_ECDH_INIT | transport::MSG_NEWKEYS)
            && (strict || (kind != transport::MSG_IGNORE && kind != transport::MSG_DEBUG))
        {
            self.tx.disconnect(3, "unexpected message during key exchange");
            return Err(bad("unexpected message during key exchange"));
        }
        match kind {
            transport::MSG_DISCONNECT => Err(io::ErrorKind::UnexpectedEof.into()),
            transport::MSG_IGNORE | transport::MSG_DEBUG | transport::MSG_UNIMPLEMENTED => Ok(()),
            transport::MSG_KEXINIT => self.on_kexinit(p),
            transport::MSG_KEX_ECDH_INIT => self.on_ecdh(p),
            transport::MSG_NEWKEYS => self.on_newkeys(),
            transport::MSG_SERVICE_REQUEST => {
                let mut r = Reader::new(&p[1..]);
                let svc = r.text().map_err(|_| bad("service"))?;
                if svc != "ssh-userauth" {
                    self.tx.disconnect(7, "service not available");
                    return Err(bad("service"));
                }
                self.userauth_service = true;
                let mut w = Writer::new(transport::MSG_SERVICE_ACCEPT);
                w.text(&svc);
                self.tx.reply(&w.0)
            }
            USERAUTH_REQUEST => self.on_userauth(p),
            USERAUTH_INFO_RESPONSE if self.user.is_none() && self.asking.is_some() => self.on_door(),
            _ if self.user.is_none() => {
                self.tx.disconnect(2, "not authenticated");
                Err(bad("message before authentication"))
            }
            GLOBAL_REQUEST => {
                let mut r = Reader::new(&p[1..]);
                let _name = r.text();
                if r.boolean().unwrap_or(false) {
                    self.tx.reply(&[REQUEST_FAILURE])?;
                }
                Ok(())
            }
            CHANNEL_OPEN => self.on_channel_open(p),
            CHANNEL_REQUEST => self.on_channel_request(p),
            CHANNEL_DATA => self.on_channel_data(p),
            CHANNEL_WINDOW_ADJUST => {
                let mut r = Reader::new(&p[1..]);
                let (id, n) = (r.u32().map_err(|_| bad("adjust"))?, r.u32().map_err(|_| bad("adjust"))?);
                if let Some(ch) = self.channels.get(&id) {
                    let mut w = ch.window.lock().unwrap();
                    *w = (*w + n as u64).min(u32::MAX as u64);
                    ch.window_cond.notify_all();
                }
                Ok(())
            }
            CHANNEL_EOF => {
                let id = Reader::new(&p[1..]).u32().map_err(|_| bad("eof"))?;
                if let Some(ch) = self.channels.get(&id) {
                    // the process sees end of input (with a pty, the terminal stays: as sshd)
                    if ch.pty.lock().unwrap().is_none() {
                        // (a way through's socket is shut for writing once it has all)
                        if let Some(f) = ch.stdin.lock().unwrap().as_ref() {
                            f.end();
                        }
                    }
                }
                Ok(())
            }
            CHANNEL_CLOSE => {
                let id = Reader::new(&p[1..]).u32().map_err(|_| bad("close"))?;
                if let Some(ch) = self.channels.remove(&id) {
                    let already = *ch.closed.lock().unwrap();
                    hang_up(&ch);
                    if !already {
                        let mut w = Writer::new(CHANNEL_CLOSE);
                        w.u32(ch.remote);
                        let _ = self.tx.reply(&w.0);
                    }
                }
                Ok(())
            }
            CHANNEL_EXTENDED_DATA | CHANNEL_SUCCESS | CHANNEL_FAILURE => Ok(()),
            _ => {
                let mut w = Writer::new(transport::MSG_UNIMPLEMENTED);
                w.u32(seq);
                self.tx.reply(&w.0)
            }
        }
    }

    fn on_kexinit(&mut self, p: &[u8]) -> io::Result<()> {
        let k = KexInit::parse(p).ok_or_else(|| bad("KEXINIT"))?;
        let Some(a) = transport::agree(&k) else {
            self.tx.disconnect(3, "no matching algorithms: phai-ssh talks chacha20-poly1305@openssh.com only");
            return Err(bad("no matching algorithms"));
        };
        if !self.first_kex_done && !a.strict {
            // Without strict key exchange someone on the way can drop packets unseen (Terrapin,
            // CVE-2023-48795): such a client is refused, with what to do in its words.
            self.tx.disconnect(3, "strict key exchange required (Terrapin, CVE-2023-48795): update the SSH client (OpenSSH 9.6 or later, PuTTY 0.80 or later)");
            return Err(bad("a client without strict key exchange"));
        }
        if self.first_kex_done {
            // A rekey the client started: our KEXINIT goes now (we had none in flight).
            if !self.tx.state.lock().unwrap().in_kex {
                self.send_kexinit()?;
            }
            // strict-ness and ext-info belong to the first exchange
            let first = self.agreed.as_ref().unwrap();
            self.agreed = Some(Agreed { strict: first.strict, ext_info: false, ..a });
        } else {
            self.agreed = Some(a);
        }
        self.skip_guess = self.agreed.as_ref().unwrap().ignore_guess;
        self.kex_round = true;
        self.i_c = p.to_vec();
        Ok(())
    }

    fn on_ecdh(&mut self, p: &[u8]) -> io::Result<()> {
        if !self.kex_round {
            self.tx.disconnect(2, "key exchange out of turn");
            return Err(bad("KEX_ECDH_INIT without a KEXINIT"));
        }
        if self.skip_guess {
            self.skip_guess = false;
            return Ok(());
        }
        self.kex_round = false;
        let a = self.agreed.clone().ok_or_else(|| bad("ECDH before KEXINIT"))?;
        let q_c = Reader::new(&p[1..]).string().map_err(|_| bad("ECDH"))?.to_vec();
        let private: [u8; 32] = random(32).try_into().unwrap();
        let Some((q_s, shared)) = transport::ecdh(&q_c, &private) else {
            self.tx.disconnect(3, "bad key exchange value");
            return Err(bad("bad Q_C"));
        };
        let k_s = self.cfg.host.blob();
        let h = transport::exchange_hash(&self.v_c, VERSION.as_bytes(), &self.i_c, &self.i_s, &k_s, &q_c, &q_s, &shared);
        let sid = *self.session_id.get_or_insert(h);
        let mut w = Writer::new(transport::MSG_KEX_ECDH_REPLY);
        w.string(&k_s).string(&q_s).string(&self.cfg.host.sign(&h));
        self.tx.reply(&w.0)?;
        let (klen_cs, ivlen_cs) = Cipher::sizes(&a.cipher_cs);
        let (klen_sc, ivlen_sc) = Cipher::sizes(&a.cipher_sc);
        let iv_cs = transport::derive(&shared, &h, b'A', &sid, ivlen_cs.max(1));
        let iv_sc = transport::derive(&shared, &h, b'B', &sid, ivlen_sc.max(1));
        let key_cs = transport::derive(&shared, &h, b'C', &sid, klen_cs);
        let key_sc = transport::derive(&shared, &h, b'D', &sid, klen_sc);
        self.pending_rx = Some(Cipher::new(&a.cipher_cs, &key_cs, &iv_cs));
        // strict KEX: sequence numbers start again at every NEWKEYS, for the whole connection
        self.tx.newkeys(Cipher::new(&a.cipher_sc, &key_sc, &iv_sc), a.strict)
    }

    fn on_newkeys(&mut self) -> io::Result<()> {
        let c = self.pending_rx.take().ok_or_else(|| bad("NEWKEYS before the exchange"))?;
        let a = self.agreed.clone().unwrap();
        self.rx.set_cipher(c);
        if a.strict {
            self.rx.seq = 0;
        }
        let first = !self.first_kex_done;
        self.first_kex_done = true;
        self.tx.kex_over()?;
        if first && a.ext_info {
            // RFC 8308 3.1: which signature algorithms we take for publickey
            let mut w = Writer::new(transport::MSG_EXT_INFO);
            w.u32(1).text("server-sig-algs").text("ssh-ed25519,ecdsa-sha2-nistp256,ecdsa-sha2-nistp384,rsa-sha2-256,rsa-sha2-512");
            self.tx.reply(&w.0)?;
        }
        Ok(())
    }

    fn fail_auth(&mut self, methods: &[&str]) -> io::Result<()> {
        let mut w = Writer::new(USERAUTH_FAILURE);
        w.name_list(methods).boolean(false);
        self.tx.reply(&w.0)
    }

    fn on_userauth(&mut self, p: &[u8]) -> io::Result<()> {
        if self.user.is_some() {
            return Ok(()); // RFC 4252 5.1: later requests are ignored
        }
        if !self.userauth_service {
            self.tx.disconnect(2, "ssh-userauth was not asked for");
            return Err(bad("USERAUTH_REQUEST before SERVICE_REQUEST"));
        }
        let mut r = Reader::new(&p[1..]);
        let e = |_| bad("userauth");
        let name = r.text().map_err(e)?;
        let service = r.text().map_err(e)?;
        let method = r.text().map_err(e)?;
        if service != "ssh-connection" {
            self.tx.disconnect(7, "service not available");
            return Err(bad("service"));
        }
        let policy = auth::policy(&std::fs::read_to_string("/etc/ssh/sshd_config").unwrap_or_default());
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let shadow = std::fs::read_to_string("/etc/shadow").unwrap_or_default();
        let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
        let address = self.address();
        // the account it names; `name` stays as it was sent, for the client's signature is over that
        let login = auth::login_of(&passwd, &name).unwrap_or_default();
        let user = auth::find_user(&passwd, &login);
        let entry = auth::shadow_entry(&shadow, &login);
        // a real account: in passwd and shadow, not locked, not expired, its shell there, let
        // in by AllowUsers/DenyUsers/AllowGroups/DenyGroups
        let real = match (&user, &entry) {
            (Some(u), Some(sh)) => {
                !auth::locked(&sh.hash) && !sh.expired(now() / 86_400) && std::path::Path::new(&u.shell).is_file() && policy.allowed(u, &auth::groups_of(&group, u), &address)
            }
            _ => false,
        };
        // an earlier question at the door is over once anything else is asked (RFC 4256 3.1)
        if let Some(id) = self.asking.take() {
            self.cfg.door.door().gave_up(id);
        }
        let mut methods = match &user {
            Some(u) if real => policy.methods(u),
            // the same answer for anyone not let in, as for a real user: no hint who is real
            _ => {
                let mut m = Vec::new();
                if policy.pubkey {
                    m.push("publickey");
                }
                if policy.password {
                    m.push("password");
                }
                m
            }
        };
        // here only for a helper at the door: no key and no password, whoever asks
        if crate::access::door_only(&crate::access::Machine::this()) {
            methods.clear();
        }
        // offered to every name alike: no hint who is real
        if self.cfg.door.door().is_open() {
            methods.push("keyboard-interactive");
        }
        match method.as_str() {
            "keyboard-interactive" if methods.contains(&"keyboard-interactive") => self.at_the_door(&login),
            "publickey" if methods.contains(&"publickey") => {
                let has_sig = r.boolean().map_err(e)?;
                let alg = r.text().map_err(e)?;
                let blob = r.string().map_err(e)?.to_vec();
                let key = match (&user, real) {
                    (Some(u), true) => self.authorized(u, &policy).into_iter().find(|k| UserKey::from_blob(&blob).is_some_and(|b| b == *k)),
                    _ => None,
                };
                let Some(key) = key else {
                    // a key not let in counts as a try, as sshd counts it (else a real name, with
                    // its endless tries, would differ from a made-up one)
                    self.count_failure(&name, &method, policy.max_tries)?;
                    return self.fail_auth(&methods);
                };
                if !has_sig {
                    let mut w = Writer::new(USERAUTH_PK_OK);
                    w.text(&alg).string(&blob);
                    return self.tx.reply(&w.0);
                }
                let sig = r.string().map_err(e)?;
                let msg = auth::signed_data(&self.session_id.unwrap(), &name, &service, &alg, &blob);
                if key.verify(&alg, &msg, sig) {
                    log(&self.peer, &format!("accepted publickey ({}) for {}", auth::for_log(&alg), auth::for_log(&name)));
                    return self.logged_in(user.unwrap());
                }
                self.count_failure(&name, &method, policy.max_tries)?;
                self.fail_auth(&methods)
            }
            "password" if methods.contains(&"password") => {
                let _change = r.boolean().map_err(e)?;
                let pw = r.string().map_err(e)?;
                // OpenSSH's MAX_PASSWORD_LEN: a longer one is wrong, and only the stand-in is
                // hashed for it (the hash's work grows as the square of the length)
                let too_long = pw.len() > MAX_PASSWORD;
                // the hash is always worked out, a stand-in's when there is no real one, so the
                // time does not tell a real name from a made-up one
                let hash = entry.as_ref().map(|x| x.hash.as_str()).filter(|h| real && !too_long && h.starts_with("$6$")).unwrap_or(auth::STAND_IN_HASH);
                let matched = phai_crypto::shacrypt::verify(if too_long { b"" } else { pw }, hash) && !too_long;
                if matched && real && hash != auth::STAND_IN_HASH {
                    log(&self.peer, &format!("accepted password for {}", auth::for_log(&name)));
                    return self.logged_in(user.unwrap());
                }
                std::thread::sleep(Duration::from_secs(2)); // slows a guesser down
                self.count_failure(&name, &method, policy.max_tries)?;
                self.fail_auth(&methods)
            }
            "none" => self.fail_auth(&methods),
            _ => {
                self.count_failure(&name, &method, policy.max_tries)?;
                self.fail_auth(&methods)
            }
        }
    }

    /// Where the client comes from, without its port.
    fn address(&self) -> String {
        self.peer.rsplit_once(':').map(|(a, _)| a.trim_start_matches('[').trim_end_matches(']').trim_start_matches("::ffff:")).unwrap_or("").to_string()
    }

    /// keyboard-interactive at the open door: the code told in words, with no question (RFC 4256 3.2: the
    /// client answers at once, and shows the words). The owner's answer is waited for in [`Conn::on_door`].
    fn at_the_door(&mut self, name: &str) -> io::Result<()> {
        let say = |tx: &Tx, words: &str| {
            let mut w = Writer::new(USERAUTH_INFO_REQUEST);
            w.text("").text(words).text("").u32(0);
            tx.send(&w.0)
        };
        if name != "root" {
            self.asking = Some(0);
            return say(&self.tx, "Phai OS: come in as root, for example: ssh root@ADDRESS");
        }
        let Ok(ip) = self.address().split('%').next().unwrap_or("").parse() else { return Err(bad("no address")) };
        let code = crate::door::code(&random(8));
        let r = self.cfg.door.door().ask(ip, code.clone(), self.cfg.door.now());
        match r {
            Ok(a) => {
                self.asking = Some(a.id);
                log(&self.peer, "a helper asks to come in");
                // the owner has the whole time to answer, however long the fingerprint was looked at
                self.started = Instant::now();
                say(&self.tx, &format!("Phai OS\n\n    Your code:  {code}\n\nThe same code shows on the machine's screen now.\nAsk its owner to compare it and press Allow.\nWaiting up to {} minutes...\n", crate::door::ANSWER / 60))
            }
            Err(why) => {
                self.asking = Some(0);
                say(
                    &self.tx,
                    match why {
                        Turned::Busy => "Phai OS: another computer is asking or is already in. Try again in a moment.",
                        Turned::Refused => "Phai OS: the owner did not allow this computer.",
                        Turned::Shut => "Phai OS: the owner has not opened this machine to a helper.",
                    },
                )
            }
        }
    }

    /// The client showed the words: wait for the owner, noticing a client that goes away.
    fn on_door(&mut self) -> io::Result<()> {
        let id = self.asking.unwrap_or(0);
        if id == 0 {
            self.asking = None;
            self.tx.disconnect(14, "not let in");
            return Err(bad("turned away at the door"));
        }
        // a word nobody reads (RFC 4253 11.2) every few seconds: a client that asks whether the line lives (OpenSSH's
        // ServerAliveInterval) is not answered while the owner decides, and hung up after three (2026-12-23)
        const STILL_HERE: Duration = Duration::from_secs(3);
        let mut told = std::time::Instant::now();
        loop {
            if told.elapsed() >= STILL_HERE {
                told = std::time::Instant::now();
                self.tx.reply(&[transport::MSG_IGNORE, 0, 0, 0, 0])?;
            }
            let now = self.cfg.door.now();
            let said = self.cfg.door.door().answer(id, now);
            match said {
                Answer::Waiting => {}
                Answer::No => {
                    self.asking = None;
                    self.tx.disconnect(14, "the owner did not allow it, or the time is over");
                    return Err(bad("not allowed at the screen"));
                }
                Answer::Allowed => {
                    self.asking = None;
                    self.guest = Some(id);
                    let tx = self.tx.clone();
                    self.cfg.door.came_in(id, Box::new(move || tx.close()));
                    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
                    let root = auth::find_user(&passwd, "root").filter(|u| u.uid == 0).ok_or_else(|| bad("no root"))?;
                    log(&self.peer, "a helper let in at the screen");
                    crate::access::log_door(&crate::access::Machine::this(), "phai-ssh", &format!("the helper from {} is in", self.address()));
                    return self.logged_in(root);
                }
            }
            self.stream.set_read_timeout(Some(Duration::from_millis(250)))?;
            match self.stream.peek(&mut [0u8; 1]) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                // it sent something meanwhile: read after the answer
                Ok(_) => std::thread::sleep(Duration::from_millis(250)),
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => {}
                Err(e) => return Err(e),
            }
        }
    }

    /// The keys in a user's authorized_keys, when the file and the folders above it are safe
    /// (StrictModes: only the user or root may change them, as sshd checks).
    fn authorized(&self, u: &User, policy: &auth::Policy) -> Vec<UserKey> {
        use std::os::unix::fs::MetadataExt;
        let file = if policy.authorized_keys.starts_with('/') {
            policy.authorized_keys.replace("%u", &u.name).replace("%h", &u.home)
        } else {
            format!("{}/{}", u.home.trim_end_matches('/'), policy.authorized_keys.replace("%u", &u.name).replace("%h/", "").replace("%h", ""))
        };
        if policy.strict_modes {
            let mut at = std::path::Path::new(&file);
            loop {
                // symlink_metadata for the file itself: a link pointing elsewhere is not followed
                let Ok(m) = std::fs::symlink_metadata(at) else { return Vec::new() };
                if m.file_type().is_symlink() || !auth::safe_owner_and_mode(m.uid(), m.mode(), u.uid) {
                    log(&self.peer, &format!("refused {}: StrictModes (owner or rights)", auth::for_log(&at.to_string_lossy())));
                    return Vec::new();
                }
                match at.parent() {
                    Some(up) if !up.as_os_str().is_empty() && up != at => at = up,
                    _ => break,
                }
            }
        }
        // at most 1 MB of authorized_keys is read
        let mut text = String::new();
        if let Ok(f) = std::fs::File::open(&file) {
            let _ = f.take(1 << 20).read_to_string(&mut text);
        }
        authorized_keys(&text)
    }

    fn logged_in(&mut self, u: User) -> io::Result<()> {
        self.user = Some(u);
        if let Some(t) = self.ticket.as_mut() {
            self.cfg.guard.logged_in(t);
        }
        self.tx.reply(&[USERAUTH_SUCCESS])
    }

    fn count_failure(&mut self, name: &str, method: &str, max_tries: u32) -> io::Result<()> {
        self.auth_tries += 1;
        log(&self.peer, &format!("failed {} for {}", auth::for_log(method), auth::for_log(name)));
        let shut_out = self.ticket.as_ref().is_some_and(|t| self.cfg.guard.failed(t, now()));
        if shut_out {
            log(&self.peer, "too many failed logins from this address: shut out for a while");
        }
        if shut_out || self.auth_tries >= max_tries.min(auth::MAX_TRIES) {
            self.tx.disconnect(14, "too many authentication failures");
            return Err(bad("too many authentication failures"));
        }
        Ok(())
    }

    fn on_channel_open(&mut self, p: &[u8]) -> io::Result<()> {
        let mut r = Reader::new(&p[1..]);
        let e = |_| bad("channel open");
        let kind = r.text().map_err(e)?;
        let remote = r.u32().map_err(e)?;
        let window = r.u32().map_err(e)?;
        let max_packet = r.u32().map_err(e)?;
        let refuse = |tx: &Tx, code: u32, why: &str| {
            let mut w = Writer::new(CHANNEL_OPEN_FAILURE);
            w.u32(remote).u32(code).text(why).text("");
            tx.send(&w.0)
        };
        if self.user.is_none() || self.channels.len() >= 10 {
            return refuse(&self.tx, 1, "administratively prohibited");
        }
        // a way through to a host and port: only where sshd_config opens it for this user
        // (auth::Policy::may_open; Alpine's file opens none, ฐานข้อมูลไผ่'s block opens 3306)
        let mut tcp = None;
        if kind == "direct-tcpip" {
            let host = r.text().map_err(e)?.to_string();
            let port = r.u32().map_err(e)?;
            let u = self.user.clone().unwrap();
            let policy = auth::policy(&std::fs::read_to_string("/etc/ssh/sshd_config").unwrap_or_default());
            let groups = auth::groups_of(&std::fs::read_to_string("/etc/group").unwrap_or_default(), &u);
            let Ok(port) = u16::try_from(port) else { return refuse(&self.tx, 1, "administratively prohibited") };
            if !policy.may_open(&u.name, &groups, &host, port) {
                log(&self.peer, &format!("{} may not go through to {}:{port}", auth::for_log(&u.name), auth::for_log(&host)));
                return refuse(&self.tx, 1, "administratively prohibited");
            }
            // the name as the machine knows it, to this machine's own addresses only when it is localhost
            let target = if host == "localhost" { "127.0.0.1".to_string() } else { host.clone() };
            let addr = std::net::ToSocketAddrs::to_socket_addrs(&(target.as_str(), port)).ok().and_then(|mut a| a.next());
            match addr.map(|a| TcpStream::connect_timeout(&a, std::time::Duration::from_secs(5))) {
                Some(Ok(t)) => {
                    let _ = t.set_nodelay(true);
                    log(&self.peer, &format!("{} through to {}:{port}", auth::for_log(&u.name), auth::for_log(&host)));
                    tcp = Some(t);
                }
                _ => return refuse(&self.tx, 2, "connect failed"),
            }
        } else if kind != "session" {
            return refuse(&self.tx, 1, "administratively prohibited");
        }
        let id = self.next_channel;
        self.next_channel += 1;
        let ch = Arc::new(Channel {
                remote,
                max_packet: max_packet.clamp(1024, MAX_PACKET_OUT),
                window: Mutex::new(window as u64),
                window_cond: Condvar::new(),
                stdin: Mutex::new(None),
                pty: Mutex::new(None),
                env: Mutex::new(Vec::new()),
                pid: Mutex::new(None),
                empty: Mutex::new(false),
                consumed: Mutex::new(0),
                closed: Mutex::new(false),
                tcp: Mutex::new(None),
            });
        self.channels.insert(id, ch.clone());
        let mut w = Writer::new(CHANNEL_OPEN_CONFIRMATION);
        w.u32(remote).u32(id).u32(WINDOW).u32(MAX_PACKET_OUT);
        self.tx.reply(&w.0)?;
        if let Some(t) = tcp {
            // the client's data into the socket (as a session's into its process), the socket's
            // out within the client's window; when the far end closes: EOF and CLOSE
            let (reader, writer, keep) = (t.try_clone()?, t.try_clone()?, t);
            *ch.stdin.lock().unwrap() = Some(Feed::start(self.tx.clone(), &ch, std::fs::File::from(std::os::fd::OwnedFd::from(writer))));
            *ch.tcp.lock().unwrap() = Some(keep);
            let p = pump(self.tx.clone(), ch.clone(), std::fs::File::from(std::os::fd::OwnedFd::from(reader)), None);
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let _ = p.join();
                if *ch.closed.lock().unwrap() {
                    return;
                }
                let mut eof = Writer::new(CHANNEL_EOF);
                eof.u32(ch.remote);
                let _ = tx.send(&eof.0);
                *ch.closed.lock().unwrap() = true;
                let mut close = Writer::new(CHANNEL_CLOSE);
                close.u32(ch.remote);
                let _ = tx.send(&close.0);
            });
        }
        Ok(())
    }

    fn on_channel_request(&mut self, p: &[u8]) -> io::Result<()> {
        let mut r = Reader::new(&p[1..]);
        let e = |_| bad("channel request");
        let id = r.u32().map_err(e)?;
        let req = r.text().map_err(e)?;
        let want = r.boolean().map_err(e)?;
        let Some(ch) = self.channels.get(&id).cloned() else { return Ok(()) };
        // a way through carries bytes only: no terminal, shell or command on it
        let through = ch.tcp.lock().unwrap().is_some() || ch.stdin.lock().unwrap().is_some() && ch.pid.lock().unwrap().is_none();
        let ok = match req.as_str() {
            _ if through => false,
            "pty-req" => {
                let term = r.text().map_err(e)?;
                let (cols, rows, wpx, hpx) = (r.u32().map_err(e)?, r.u32().map_err(e)?, r.u32().map_err(e)?, r.u32().map_err(e)?);
                match open_pty() {
                    Ok((master, slave_path)) => {
                        let ws = winsize(cols, rows, wpx, hpx);
                        // SAFETY: TIOCSWINSZ reads a struct winsize (8 bytes) from `ws`.
                        unsafe { ioctl(master.as_raw_fd(), TIOCSWINSZ, ws.as_ptr()) };
                        *ch.pty.lock().unwrap() = Some(Pty { master, slave_path, term });
                        true
                    }
                    Err(_) => false,
                }
            }
            "window-change" => {
                let (cols, rows, wpx, hpx) = (r.u32().map_err(e)?, r.u32().map_err(e)?, r.u32().map_err(e)?, r.u32().map_err(e)?);
                if let Some(pty) = ch.pty.lock().unwrap().as_ref() {
                    let ws = winsize(cols, rows, wpx, hpx);
                    // SAFETY: as above.
                    unsafe { ioctl(pty.master.as_raw_fd(), TIOCSWINSZ, ws.as_ptr()) };
                }
                return Ok(()); // no reply (RFC 4254 6.7)
            }
            "env" => {
                let (k, v) = (r.text().map_err(e)?, r.text().map_err(e)?);
                // only the language, as sshd's usual AcceptEnv LANG LC_*: a name of letters,
                // digits and _, a value with no control character, a bounded number of them
                let name_ok = (k == "LANG" || k.starts_with("LC_")) && k.len() <= 64 && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
                let value_ok = v.len() <= MAX_ENV_VALUE && !v.chars().any(char::is_control);
                let mut env = ch.env.lock().unwrap();
                let ok = name_ok && value_ok && env.len() < MAX_ENV;
                if ok {
                    env.push((k, v));
                }
                ok
            }
            "shell" | "exec" | "subsystem" if ch.pid.lock().unwrap().is_none() => {
                let arg = if req == "shell" { None } else { Some(r.text().map_err(e)?) };
                let command = match (req.as_str(), arg) {
                    ("subsystem", Some(s)) if s == "sftp" => Some(Start::Sftp),
                    ("subsystem", _) => None,
                    ("exec", Some(c)) => Some(Start::Exec(c)),
                    _ => Some(Start::Shell),
                };
                match command {
                    Some(cmd) => match self.start(&ch, cmd) {
                        Ok(()) => true,
                        Err(err) => {
                            log(&self.peer, &format!("starting: {err}"));
                            false
                        }
                    },
                    None => false,
                }
            }
            _ => false,
        };
        if want {
            let mut w = Writer::new(if ok { CHANNEL_SUCCESS } else { CHANNEL_FAILURE });
            w.u32(ch.remote);
            self.tx.reply(&w.0)?;
        }
        Ok(())
    }

    fn on_channel_data(&mut self, p: &[u8]) -> io::Result<()> {
        let mut r = Reader::new(&p[1..]);
        let id = r.u32().map_err(|_| bad("data"))?;
        let data = r.string().map_err(|_| bad("data"))?;
        let Some(ch) = self.channels.get(&id).cloned() else { return Ok(()) };
        let feed = ch.stdin.lock().unwrap().clone();
        match feed {
            Some(f) if f.push(data) => Ok(()),
            Some(_) => {
                self.tx.disconnect(2, "data past the channel's window");
                Err(bad("data past the window"))
            }
            // nothing takes it yet
            None => ch.given_back(data.len()).map_or(Ok(()), |m| self.tx.reply(&m)),
        }
    }

    fn start(&mut self, ch: &Arc<Channel>, what: Start) -> io::Result<()> {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        let u = self.user.clone().unwrap();
        let mut cmd = match &what {
            Start::Shell => {
                let mut c = Command::new(&u.shell);
                let base = u.shell.rsplit('/').next().unwrap_or("sh");
                c.arg0(format!("-{base}")); // a login shell
                c
            }
            Start::Exec(s) => {
                let mut c = Command::new(&u.shell);
                c.arg("-c").arg(s);
                c
            }
            Start::Sftp => Command::new(&self.cfg.sftp_program),
        };
        if matches!(what, Start::Sftp) {
            cmd.arg("--sftp");
        }
        cmd.env_clear()
            .env("HOME", &u.home)
            .env("USER", &u.name)
            .env("LOGNAME", &u.name)
            .env("SHELL", &u.shell)
            .env("PATH", if u.uid == 0 { "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" } else { "/usr/local/bin:/usr/bin:/bin" })
            .env("SSH_CONNECTION", &self.peer)
            .current_dir(if std::path::Path::new(&u.home).is_dir() { u.home.clone() } else { "/".into() });
        for (k, v) in ch.env.lock().unwrap().iter() {
            cmd.env(k, v);
        }
        let pty = ch.pty.lock().unwrap().as_ref().map(|p| (p.slave_path.clone(), p.term.clone(), p.master.try_clone()));
        let (uid, gid) = (u.uid, u.gid);
        // the groups worked out here, before the fork: the child only calls setgroups (MEDIUM-08)
        let group_file = std::fs::read_to_string("/etc/group").unwrap_or_default();
        let groups = auth::group_ids(&group_file, &u);
        let use_pty = pty.is_some() && !matches!(what, Start::Sftp);
        if use_pty {
            let (slave_path, term, _) = pty.as_ref().unwrap();
            cmd.env("TERM", term);
            // the terminal is the user's (pts(4): owner the user, group tty, 0620), as login and
            // sshd leave it; musl's grantpt does nothing, so it was root's until now (MEDIUM-08)
            if uid != 0 {
                use std::os::unix::fs::PermissionsExt;
                let tty = auth::tty_gid(&group_file);
                std::os::unix::fs::chown(slave_path, Some(uid), Some(tty.unwrap_or(gid)))?;
                std::fs::set_permissions(slave_path, std::fs::Permissions::from_mode(if tty.is_some() { 0o620 } else { 0o600 }))?;
            }
            let slave = std::fs::OpenOptions::new().read(true).write(true).open(slave_path)?;
            cmd.stdin(Stdio::from(slave.try_clone()?)).stdout(Stdio::from(slave.try_clone()?)).stderr(Stdio::from(slave));
        } else {
            cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        }
        // SAFETY: only async-signal-safe calls between fork and exec: setsid, ioctl on fd 0,
        // setgroups/setgid/setuid to become the user (in that order, so the user cannot keep root),
        // on a list made before the fork.
        unsafe {
            cmd.pre_exec(move || {
                setsid();
                if use_pty {
                    ioctl(0, TIOCSCTTY, std::ptr::null());
                }
                if uid != 0 && (setgroups(groups.len(), groups.as_ptr()) != 0 || setgid(gid) != 0 || setuid(uid) != 0) {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = cmd.spawn()?;
        *ch.pid.lock().unwrap() = Some(child.id() as i32);
        let mut pumps = Vec::new();
        if use_pty {
            let master = pty.unwrap().2?;
            *ch.stdin.lock().unwrap() = Some(Feed::start(self.tx.clone(), ch, master.try_clone()?));
            pumps.push(pump(self.tx.clone(), ch.clone(), master, None));
        } else {
            *ch.stdin.lock().unwrap() = child.stdin.take().map(|s| Feed::start(self.tx.clone(), ch, std::fs::File::from(std::os::fd::OwnedFd::from(s))));
            if let Some(o) = child.stdout.take() {
                pumps.push(pump(self.tx.clone(), ch.clone(), std::fs::File::from(std::os::fd::OwnedFd::from(o)), None));
            }
            if let Some(e) = child.stderr.take() {
                pumps.push(pump(self.tx.clone(), ch.clone(), std::fs::File::from(std::os::fd::OwnedFd::from(e)), Some(1)));
            }
        }
        let tx = self.tx.clone();
        let ch = ch.clone();
        std::thread::spawn(move || {
            let status = child.wait();
            // SAFETY: kill(2) with signal 0 sends nothing: it only says whether the group has anyone left.
            if unsafe { kill(-(child.id() as i32), 0) } != 0 {
                *ch.empty.lock().unwrap() = true;
            }
            // with a pty, the master reads EIO once nothing holds the slave; give it a moment
            for p in pumps {
                let _ = p.join();
            }
            if *ch.closed.lock().unwrap() {
                return;
            }
            use std::os::unix::process::ExitStatusExt;
            let mut w = Writer::new(CHANNEL_REQUEST);
            match status {
                Ok(s) if s.signal().is_some() => {
                    let sig = match s.signal().unwrap() {
                        1 => "HUP",
                        2 => "INT",
                        9 => "KILL",
                        15 => "TERM",
                        11 => "SEGV",
                        _ => "USR1",
                    };
                    w.u32(ch.remote).text("exit-signal").boolean(false).text(sig).boolean(false).text("").text("");
                }
                Ok(s) => {
                    w.u32(ch.remote).text("exit-status").boolean(false).u32(s.code().unwrap_or(255) as u32);
                }
                Err(_) => {
                    w.u32(ch.remote).text("exit-status").boolean(false).u32(255);
                }
            }
            let _ = tx.send(&w.0);
            let mut eof = Writer::new(CHANNEL_EOF);
            eof.u32(ch.remote);
            let _ = tx.send(&eof.0);
            *ch.closed.lock().unwrap() = true;
            let mut close = Writer::new(CHANNEL_CLOSE);
            close.u32(ch.remote);
            let _ = tx.send(&close.0);
        });
        Ok(())
    }
}

enum Start {
    Shell,
    Exec(String),
    Sftp,
}

/// Copies what the process writes to the client, within the client's window.
fn pump(tx: Arc<Tx>, ch: Arc<Channel>, mut from: std::fs::File, ext: Option<u32>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = vec![0u8; ch.max_packet as usize];
        loop {
            let n = match from.read(&mut buf) {
                Ok(0) | Err(_) => break, // end, or EIO from a pty whose process has gone
                Ok(n) => n,
            };
            let mut off = 0;
            while off < n {
                let take = {
                    let mut w = ch.window.lock().unwrap();
                    while *w == 0 && !*ch.closed.lock().unwrap() {
                        w = ch.window_cond.wait(w).unwrap();
                    }
                    if *ch.closed.lock().unwrap() {
                        return;
                    }
                    let take = (n - off).min(*w as usize);
                    *w -= take as u64;
                    take
                };
                let mut m = Writer::new(if ext.is_some() { CHANNEL_EXTENDED_DATA } else { CHANNEL_DATA });
                m.u32(ch.remote);
                if let Some(t) = ext {
                    m.u32(t);
                }
                m.string(&buf[off..off + take]);
                if tx.send(&m.0).is_err() {
                    return;
                }
                off += take;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// A sending side and what arrives at the other end (no cipher: length, padding, payload).
    fn pair() -> (Arc<Tx>, TcpStream) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let there = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        there.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let stream = l.accept().unwrap().0;
        (Arc::new(Tx { state: Mutex::new(TxState { stream, dir: Direction::new(), in_kex: false, held: Vec::new(), held_bytes: 0, closed: false }), cond: Condvar::new() }), there)
    }

    fn payload(s: &mut TcpStream) -> Vec<u8> {
        let mut n = [0u8; 4];
        s.read_exact(&mut n).unwrap();
        let mut b = vec![0u8; u32::from_be_bytes(n) as usize];
        s.read_exact(&mut b).unwrap();
        b[1..b.len() - b[0] as usize].to_vec()
    }

    fn channel() -> Arc<Channel> {
        Arc::new(Channel {
            remote: 7,
            max_packet: 32768,
            window: Mutex::new(0),
            window_cond: Condvar::new(),
            stdin: Mutex::new(None),
            pty: Mutex::new(None),
            env: Mutex::new(Vec::new()),
            pid: Mutex::new(None),
            empty: Mutex::new(false),
            consumed: Mutex::new(0),
            closed: Mutex::new(false),
            tcp: Mutex::new(None),
        })
    }

    #[test]
    fn the_reading_thread_never_waits_for_the_keys_it_must_read() {
        let (tx, mut there) = pair();
        tx.kex_began();
        let from = Instant::now();
        tx.reply(&[CHANNEL_SUCCESS, 1]).unwrap();
        tx.reply(&[CHANNEL_SUCCESS, 2]).unwrap();
        assert!(from.elapsed() < Duration::from_secs(1));
        // Another thread's waits, and goes after them; the exchange's own message goes at once.
        let t = tx.clone();
        let other = std::thread::spawn(move || t.send(&[CHANNEL_DATA, 3]).unwrap());
        std::thread::sleep(Duration::from_millis(50));
        assert!(!other.is_finished());
        tx.reply(&[transport::MSG_KEX_ECDH_REPLY]).unwrap();
        tx.kex_over().unwrap();
        other.join().unwrap();
        let got: Vec<_> = (0..4).map(|_| payload(&mut there)).collect();
        assert_eq!(got, [vec![transport::MSG_KEX_ECDH_REPLY], vec![CHANNEL_SUCCESS, 1], vec![CHANNEL_SUCCESS, 2], vec![CHANNEL_DATA, 3]]);
        // The next change begins with nothing kept.
        tx.kex_began();
        let s = tx.state.lock().unwrap();
        assert_eq!((s.held.len(), s.held_bytes), (0, 0));
    }

    #[test]
    fn a_client_that_never_ends_the_change_is_shut_out() {
        let (tx, _there) = pair();
        tx.kex_began();
        for _ in 0..MAX_HELD {
            tx.reply(&[CHANNEL_SUCCESS]).unwrap();
        }
        assert!(tx.reply(&[CHANNEL_SUCCESS]).is_err() && tx.state.lock().unwrap().closed);
        let (tx, _there) = pair();
        tx.kex_began();
        assert!(tx.reply(&vec![CHANNEL_SUCCESS; MAX_HELD_BYTES + 1]).is_err());
    }

    #[test]
    fn a_slow_program_holds_up_nothing_but_its_own_input() {
        use std::os::unix::net::UnixStream;
        let (tx, mut there) = pair();
        let ch = channel();
        let (to, mut program) = UnixStream::pair().unwrap();
        let feed = Feed::start(tx.clone(), &ch, std::fs::File::from(std::os::fd::OwnedFd::from(to)));
        *ch.stdin.lock().unwrap() = Some(feed.clone());
        // The whole window, while the program reads nothing and the keys change.
        tx.kex_began();
        let from = Instant::now();
        let piece: Vec<u8> = (0..32768u32).map(|i| (i % 251) as u8).collect();
        for _ in 0..WINDOW as usize / piece.len() {
            assert!(feed.push(&piece));
        }
        assert!(from.elapsed() < Duration::from_secs(2));
        // What passes the window is refused (what the pipe took already makes room for as much, no more).
        assert!(!feed.push(&vec![0; WINDOW as usize]));
        feed.end();
        tx.kex_over().unwrap();
        let mut all = Vec::new();
        program.read_to_end(&mut all).unwrap();
        assert_eq!(all.len(), WINDOW as usize);
        assert!(all.chunks(piece.len()).all(|c| c == piece));
        // The window came back, whole.
        let mut back = 0;
        while back < WINDOW {
            let m = payload(&mut there);
            assert_eq!((m[0], u32::from_be_bytes(m[1..5].try_into().unwrap())), (CHANNEL_WINDOW_ADJUST, 7));
            back += u32::from_be_bytes(m[5..9].try_into().unwrap());
        }
        assert_eq!(back, WINDOW);
    }

    #[test]
    fn a_channel_gone_lets_its_input_go() {
        use std::os::unix::net::UnixStream;
        let (tx, _there) = pair();
        let ch = channel();
        let (to, mut program) = UnixStream::pair().unwrap();
        *ch.stdin.lock().unwrap() = Some(Feed::start(tx, &ch, std::fs::File::from(std::os::fd::OwnedFd::from(to))));
        hang_up(&ch);
        assert_eq!(program.read(&mut [0; 8]).unwrap(), 0, "the program sees the end");
    }
}
