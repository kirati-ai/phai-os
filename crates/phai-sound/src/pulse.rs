//! The PulseAudio native protocol, the client's side, as PipeWire's pipewire-pulse serves it on
//! Phai Desktop: what libpulse sends, written down here from the protocol's message layout (no
//! libpulse, no code of PulseAudio's).
//!
//! The wire: every packet is a 20-byte descriptor (five big-endian u32: length, channel, offset
//! high, offset low, flags) and its payload. A command is on channel 0xFFFFFFFF and its payload a
//! "tagstruct": values each after a one-letter type (`L` u32, `t` string ending in NUL, `N` no
//! string, `B` u8, `1`/`0` true/false, `x` u32 length then bytes, `a` sample spec, `m` channel
//! map, `v` channel volumes, `P` property list ending in `N`). A command's first values are its
//! number and a tag the reply carries back. Sound goes on the stream's own channel, its payload
//! the samples themselves (no shared memory is asked for, so none is used).
//!
//! The talk: AUTH (protocol version 13 and a cookie), SET_CLIENT_NAME (a property list),
//! CREATE_PLAYBACK_STREAM (float32 stereo at the song's rate, the default output, a quarter
//! second of buffer); then the server asks for bytes with REQUEST and they are sent. CORK holds
//! it, FLUSH throws away what it holds. The version is 13 because nothing newer is needed: the
//! server reads each command as the version the client gave says (fewer fields, fewer to get
//! wrong).

use std::io::{Read, Write};
use std::time::{Duration, Instant};

/// Commands (their numbers: the order of PulseAudio's command list, 0 first).
pub const ERROR: u32 = 0;
pub const REPLY: u32 = 2;
pub const CREATE_PLAYBACK_STREAM: u32 = 3;
pub const DELETE_PLAYBACK_STREAM: u32 = 4;
pub const AUTH: u32 = 8;
pub const SET_CLIENT_NAME: u32 = 9;
pub const DRAIN_PLAYBACK_STREAM: u32 = 12;
pub const CORK_PLAYBACK_STREAM: u32 = 41;
pub const FLUSH_PLAYBACK_STREAM: u32 = 42;
pub const SET_DEFAULT_SINK: u32 = 44;
pub const LOAD_MODULE: u32 = 51;
pub const UNLOAD_MODULE: u32 = 52;
pub const REQUEST: u32 = 61;
pub const PLAYBACK_STREAM_KILLED: u32 = 64;

/// The protocol version asked for.
pub const VERSION: u32 = 13;
/// PA_SAMPLE_FLOAT32LE.
const FLOAT32LE: u8 = 5;
/// Positions: front left, front right.
const FRONT_LEFT: u8 = 1;
const FRONT_RIGHT: u8 = 2;
/// The full volume (PA_VOLUME_NORM).
const VOLUME_NORM: u32 = 0x10000;
/// "The server's own" for a buffer's sizes.
const DEFAULT: u32 = 0xFFFF_FFFF;
/// The largest sound packet sent.
const MOST_DATA: usize = 64 << 10;

pub use crate::tags::{packet, Reader, Tags, COMMAND};

/// The socket of the person's sound server: `$PULSE_SERVER` (`unix:/path`), else
/// `$XDG_RUNTIME_DIR/pulse/native`; None when it is not there.
pub fn socket() -> Option<std::path::PathBuf> {
    if let Some(s) = std::env::var_os("PULSE_SERVER") {
        let s = s.to_string_lossy().into_owned();
        let p = std::path::PathBuf::from(s.strip_prefix("unix:").unwrap_or(&s));
        if p.exists() {
            return Some(p);
        }
    }
    let run = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from)?;
    let p = run.join("pulse/native");
    p.exists().then_some(p)
}

/// A connection that can wait a little for what comes (a socket; a test's stand-in).
pub trait Wire: Read + Write + Send {
    fn wait_at_most(&mut self, d: Option<Duration>);
}

#[cfg(unix)]
impl Wire for std::os::unix::net::UnixStream {
    fn wait_at_most(&mut self, d: Option<Duration>) {
        let _ = self.set_read_timeout(d);
    }
}

/// A playback stream on a PulseAudio-speaking server.
pub struct Client<W: Wire> {
    w: W,
    /// Bytes come and not yet made into packets.
    inbox: Vec<u8>,
    tag: u32,
    channel: u32,
    pub rate: u32,
    /// Bytes the server has asked for and not yet been sent.
    credit: usize,
    /// When credit last came (a server that never asks is paced by the clock).
    asked_at: Instant,
    seen_request: bool,
    held: bool,
    /// A quarter second, in bytes: what the server holds.
    target: usize,
    written: u64,
    pub killed: bool,
}

/// Bytes a stereo float frame takes.
const FRAME: usize = 8;

impl<W: Wire> Client<W> {
    /// The talk until the stream is made (each answer waited for at most two seconds).
    pub fn start(w: W, rate: u32, song: &str, cookie: &[u8]) -> Result<Client<W>, String> {
        let mut c = Client::meet(w, rate, cookie)?;
        let target = c.target as u32;
        let tag = c.send(CREATE_PLAYBACK_STREAM, |t| {
            t.sample_spec(FLOAT32LE, 2, rate)
                .channel_map(&[FRONT_LEFT, FRONT_RIGHT])
                .u32(DEFAULT) // the sink's index: the default sink
                .string(None) // the sink's name: none
                .u32(DEFAULT) // maxlength
                .bool(false) // corked at the start
                .u32(target) // tlength
                .u32(DEFAULT) // prebuf
                .u32(DEFAULT) // minreq
                .u32(0) // sync id
                .volume(&[VOLUME_NORM, VOLUME_NORM]);
            // version 12: no remap, no remix, fix format, fix rate, fix channels, don't move, variable rate
            for _ in 0..7 {
                t.bool(false);
            }
            // version 13: start muted, adjust latency, the stream's properties
            t.bool(false).bool(true).props(&[("media.name", song), ("media.role", "music")]);
        })?;
        let r = c.reply(tag)?;
        let mut rd = Reader::new(&r);
        c.channel = rd.u32().ok_or("PipeWire ตอบการสร้างเสียงไม่ถูกต้อง")?;
        let _sink_input = rd.u32();
        c.credit = rd.u32().unwrap_or(0) as usize;
        c.asked_at = Instant::now();
        Ok(c)
    }

    /// The server met: the version, the cookie and who this is. No stream yet.
    pub fn meet(mut w: W, rate: u32, cookie: &[u8]) -> Result<Client<W>, String> {
        w.wait_at_most(Some(Duration::from_millis(100)));
        let mut c = Client { w, inbox: Vec::new(), tag: 0, channel: 0, rate, credit: 0, asked_at: Instant::now(), seen_request: false, held: false, target: rate as usize / 4 * FRAME, written: 0, killed: false };
        // AUTH: the version and the cookie (pipewire-pulse lets the person's own programs in)
        let mut cookie = cookie.to_vec();
        cookie.resize(256, 0);
        let tag = c.send(AUTH, |t| {
            t.u32(VERSION).bytes(&cookie);
        })?;
        c.reply(tag)?;
        let tag = c.send(SET_CLIENT_NAME, |t| {
            let (name, id) = crate::program();
            t.props(&[("application.name", name), ("application.id", id), ("application.icon_name", id), ("application.process.binary", id), ("application.language", "th_TH.UTF-8")]);
        })?;
        c.reply(tag)?;
        Ok(c)
    }

    /// A module of the server's loaded; its number.
    pub fn load_module(&mut self, name: &str, args: &str) -> Result<u32, String> {
        let tag = self.send(LOAD_MODULE, |t| {
            t.string(Some(name)).string(Some(args));
        })?;
        let r = self.reply(tag)?;
        Reader::new(&r).u32().ok_or_else(|| "PipeWire ตอบไม่ถูกต้อง".into())
    }

    pub fn unload_module(&mut self, index: u32) -> Result<(), String> {
        let tag = self.send(UNLOAD_MODULE, |t| {
            t.u32(index);
        })?;
        self.reply(tag).map(|_| ())
    }

    /// Where sound goes from now on: the sink `name`.
    pub fn default_sink(&mut self, name: &str) -> Result<(), String> {
        let tag = self.send(SET_DEFAULT_SINK, |t| {
            t.string(Some(name));
        })?;
        self.reply(tag).map(|_| ())
    }

    fn send(&mut self, cmd: u32, f: impl FnOnce(&mut Tags)) -> Result<u32, String> {
        self.tag = self.tag.wrapping_add(1);
        let mut t = Tags::command(cmd, self.tag);
        f(&mut t);
        self.w.write_all(&t.packet()).map_err(|e| format!("ส่งถึง PipeWire ไม่ได้: {e}"))?;
        Ok(self.tag)
    }

    /// Reads what has come (waiting at most the wire's time), and acts on each command: REQUEST
    /// adds credit, a killed stream is marked. A reply is given back when it is the one `want`ed.
    fn pump(&mut self, want: Option<u32>) -> Result<Option<(u32, Vec<u8>)>, String> {
        let mut buf = [0u8; 4096];
        match self.w.read(&mut buf) {
            Ok(0) => return Err("PipeWire ปิดการเชื่อมต่อ".into()),
            Ok(n) => self.inbox.extend_from_slice(&buf[..n]),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted) => {}
            Err(e) => return Err(format!("อ่านจาก PipeWire ไม่ได้: {e}")),
        }
        let mut got = None;
        while self.inbox.len() >= 20 {
            let len = u32::from_be_bytes([self.inbox[0], self.inbox[1], self.inbox[2], self.inbox[3]]) as usize;
            if len > 16 << 20 {
                return Err("PipeWire ส่งข้อมูลผิดรูปแบบ".into());
            }
            if self.inbox.len() < 20 + len {
                break;
            }
            let ch = u32::from_be_bytes([self.inbox[4], self.inbox[5], self.inbox[6], self.inbox[7]]);
            let payload: Vec<u8> = self.inbox[20..20 + len].to_vec();
            self.inbox.drain(..20 + len);
            if ch != COMMAND {
                continue;
            }
            let mut r = Reader::new(&payload);
            let (Some(cmd), Some(tag)) = (r.u32(), r.u32()) else { continue };
            match cmd {
                REPLY | ERROR if Some(tag) == want => {
                    if cmd == ERROR {
                        let code = r.u32().unwrap_or(0);
                        return Err(format!("PipeWire ไม่รับ (รหัส {code})"));
                    }
                    got = Some((tag, r.rest().to_vec()));
                }
                REQUEST => {
                    let (Some(ch), Some(bytes)) = (r.u32(), r.u32()) else { continue };
                    if ch == self.channel {
                        self.credit = self.credit.saturating_add(bytes as usize);
                        self.seen_request = true;
                        self.asked_at = Instant::now();
                    }
                }
                PLAYBACK_STREAM_KILLED => self.killed = true,
                _ => {}
            }
        }
        Ok(got)
    }

    /// The reply to command `tag`, its values after the tag.
    fn reply(&mut self, tag: u32) -> Result<Vec<u8>, String> {
        self.reply_within(tag, Duration::from_secs(2))
    }

    fn reply_within(&mut self, tag: u32, at_most: Duration) -> Result<Vec<u8>, String> {
        let until = Instant::now() + at_most;
        while Instant::now() < until {
            if let Some((_, r)) = self.pump(Some(tag))? {
                return Ok(r);
            }
        }
        Err("PipeWire ไม่ตอบ".into())
    }

    /// Sends `frames` as the server asks for them.
    pub fn write(&mut self, frames: &[f32]) -> Result<(), String> {
        let bytes: Vec<u8> = frames.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut at = 0;
        while at < bytes.len() {
            if self.killed {
                return Err("PipeWire หยุดเสียงของโปรแกรมนี้".into());
            }
            if self.credit == 0 {
                self.pump(None)?;
                // a server that has never asked (a version that names REQUEST otherwise): paced by
                // the clock, a quarter second ahead
                if self.credit == 0 && !self.seen_request && !self.held && self.asked_at.elapsed() > Duration::from_millis(50) {
                    let due = (self.asked_at.elapsed().as_secs_f64() * self.rate as f64) as usize * FRAME;
                    self.credit = due.min(self.target);
                    self.asked_at = Instant::now();
                }
                continue;
            }
            let n = (bytes.len() - at).min(self.credit).min(MOST_DATA) / FRAME * FRAME;
            if n == 0 {
                self.credit = 0;
                continue;
            }
            self.w.write_all(&packet(self.channel, &bytes[at..at + n])).map_err(|e| format!("ส่งเสียงถึง PipeWire ไม่ได้: {e}"))?;
            self.credit -= n;
            at += n;
            self.written += (n / FRAME) as u64;
        }
        Ok(())
    }

    pub fn cork(&mut self, held: bool) {
        self.held = held;
        let ch = self.channel;
        let _ = self.send(CORK_PLAYBACK_STREAM, |t| {
            t.u32(ch).bool(held);
        });
        self.asked_at = Instant::now();
    }

    pub fn flush(&mut self) {
        let ch = self.channel;
        let _ = self.send(FLUSH_PLAYBACK_STREAM, |t| {
            t.u32(ch);
        });
        self.written = 0;
    }

    /// Asks the server to say when it has played all it was sent, and waits for that. The clock cannot tell: while a
    /// session starts, the stream waits for its card, and a program that ended by the clock took the sound's end with it
    /// (the sign-in sound, 2026-12-28: "มาไม่เต็มเสียง").
    pub fn drain(&mut self, at_most: Duration) -> Result<(), String> {
        let ch = self.channel;
        let tag = self.send(DRAIN_PLAYBACK_STREAM, |t| {
            t.u32(ch);
        })?;
        self.reply_within(tag, at_most).map(|_| ())
    }

    pub fn delay(&self) -> f64 {
        (self.written.min((self.target / FRAME) as u64)) as f64 / self.rate as f64
    }
}

impl<W: Wire> Drop for Client<W> {
    fn drop(&mut self) {
        let ch = self.channel;
        let _ = self.send(DELETE_PLAYBACK_STREAM, |t| {
            t.u32(ch);
        });
    }
}

/// The person's PipeWire by its PulseAudio door, and the cookie to show there.
#[cfg(unix)]
fn door() -> Result<(std::os::unix::net::UnixStream, Vec<u8>), String> {
    let path = socket().ok_or("ไม่พบ PipeWire (ไม่มีเซิร์ฟเวอร์เสียงทำงานอยู่)")?;
    let s = std::os::unix::net::UnixStream::connect(&path).map_err(|e| format!("ต่อ PipeWire ไม่ได้: {e}"))?;
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    Ok((s, std::fs::read(home.join(".config/pulse/cookie")).unwrap_or_default()))
}

/// The person's PipeWire, to ask things of it: no stream of its own.
#[cfg(unix)]
pub fn control() -> Result<Client<std::os::unix::net::UnixStream>, String> {
    let (s, cookie) = door()?;
    Client::meet(s, 48_000, &cookie)
}

/// The program's stream on the person's PipeWire (named as [`crate::set_program`] says).
pub struct Pulse {
    #[cfg(unix)]
    c: Client<std::os::unix::net::UnixStream>,
}

impl Pulse {
    #[cfg(unix)]
    pub fn open(rate: u32, song: &str) -> Result<Pulse, String> {
        let (s, cookie) = door()?;
        Ok(Pulse { c: Client::start(s, rate, song, &cookie)? })
    }

    #[cfg(not(unix))]
    pub fn open(_rate: u32, _song: &str) -> Result<Pulse, String> {
        Err("เล่นเสียงได้บน Phai Desktop (ที่นี่ไม่มี PipeWire)".into())
    }
}

#[cfg(unix)]
impl super::Sink for Pulse {
    fn rate(&self) -> u32 {
        self.c.rate
    }
    fn write(&mut self, frames: &[f32]) -> Result<(), String> {
        self.c.write(frames)
    }
    fn pause(&mut self, held: bool) {
        self.c.cork(held);
    }
    fn flush(&mut self) {
        self.c.flush();
    }
    fn delay(&self) -> f64 {
        self.c.delay()
    }
    fn finish(&mut self, at_most: Duration) {
        if let Err(e) = self.c.drain(at_most) {
            eprintln!("phai-sound: the sound's end was not told: {e}");
        }
        // the card's own buffer after the server's
        std::thread::sleep(Duration::from_millis(150));
    }
    fn name(&self) -> String {
        "PipeWire".into()
    }
}

#[cfg(not(unix))]
impl super::Sink for Pulse {
    fn rate(&self) -> u32 {
        0
    }
    fn write(&mut self, _: &[f32]) -> Result<(), String> {
        Err(String::new())
    }
    fn pause(&mut self, _: bool) {}
    fn flush(&mut self) {}
    fn delay(&self) -> f64 {
        0.0
    }
    fn name(&self) -> String {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// A server in a test: what the client sends is kept; it answers AUTH, SET_CLIENT_NAME and
    /// CREATE_PLAYBACK_STREAM as a server does, and asks for bytes with REQUEST.
    #[derive(Clone, Default)]
    struct Fake {
        sent: Arc<Mutex<Vec<u8>>>,
        replies: Arc<Mutex<std::collections::VecDeque<u8>>>,
        request: u32,
        /// How many times DRAIN is not answered yet (a card that comes late), counted down by reads.
        late: Arc<Mutex<u32>>,
        drained: Arc<Mutex<Option<u32>>>,
    }

    impl Read for Fake {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let mut r = self.replies.lock().unwrap();
            let mut late = self.late.lock().unwrap();
            if *late > 0 {
                *late -= 1;
            } else if let Some(tag) = self.drained.lock().unwrap().take() {
                r.extend(Tags::command(REPLY, tag).packet());
            }
            if r.is_empty() {
                return Err(std::io::ErrorKind::WouldBlock.into());
            }
            let n = buf.len().min(r.len());
            for b in buf.iter_mut().take(n) {
                *b = r.pop_front().unwrap();
            }
            Ok(n)
        }
    }

    impl Write for Fake {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.sent.lock().unwrap().extend_from_slice(buf);
            // a command: answered at once
            if buf.len() >= 30 && u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]) == COMMAND {
                let mut r = Reader::new(&buf[20..]);
                let (cmd, tag) = (r.u32().unwrap(), r.u32().unwrap());
                let mut reply = Tags::command(REPLY, tag);
                match cmd {
                    AUTH => {
                        reply.u32(35);
                    }
                    SET_CLIENT_NAME => {
                        reply.u32(7);
                    }
                    CREATE_PLAYBACK_STREAM => {
                        reply.u32(3).u32(42).u32(4096);
                    }
                    DRAIN_PLAYBACK_STREAM => {
                        assert_eq!(r.u32(), Some(3), "the stream's channel");
                        *self.drained.lock().unwrap() = Some(tag);
                        return Ok(buf.len());
                    }
                    _ => return Ok(buf.len()),
                }
                self.replies.lock().unwrap().extend(reply.packet());
            } else if self.request > 0 {
                // sound: once taken, the server asks for as much again
                let mut q = Tags::command(REQUEST, 0xFFFF_FFFF);
                q.u32(3).u32(self.request);
                self.replies.lock().unwrap().extend(q.packet());
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Wire for Fake {
        fn wait_at_most(&mut self, _: Option<Duration>) {}
    }

    /// The tagstruct's bytes, as the protocol lays them out.
    #[test]
    fn tagstruct_bytes() {
        let mut t = Tags::default();
        t.u32(0x0102_0304).bool(true).bool(false).string(Some("ไผ่")).string(None).u8(9);
        assert_eq!(t.0, [b'L', 1, 2, 3, 4, b'1', b'0', b't', 0xE0, 0xB9, 0x84, 0xE0, 0xB8, 0x9C, 0xE0, 0xB9, 0x88, 0, b'N', b'B', 9]);
        let mut s = Tags::default();
        s.sample_spec(FLOAT32LE, 2, 44_100).channel_map(&[1, 2]).volume(&[0x10000, 0x10000]);
        assert_eq!(s.0, [b'a', 5, 2, 0, 0, 0xAC, 0x44, b'm', 2, 1, 2, b'v', 2, 0, 1, 0, 0, 0, 1, 0, 0]);
        let mut p = Tags::default();
        p.props(&[("media.role", "music")]);
        let mut want = vec![b'P', b't'];
        want.extend_from_slice(b"media.role\0");
        want.extend_from_slice(&[b'L', 0, 0, 0, 6, b'x', 0, 0, 0, 6]);
        want.extend_from_slice(b"music\0");
        want.push(b'N');
        assert_eq!(p.0, want);
        let pk = Tags::command(AUTH, 1).packet();
        assert_eq!(&pk[..20], [0, 0, 0, 10, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    /// The whole talk with a stand-in server: the stream made at the song's rate, sound sent only
    /// as far as the server asked, each packet on the stream's channel.
    #[test]
    fn a_stream_made_and_fed() {
        let fake = Fake { request: 8192, ..Fake::default() };
        let sent = fake.sent.clone();
        let mut c = Client::start(fake, 48_000, "ลมหนาว", &[]).unwrap();
        assert_eq!((c.channel, c.credit), (3, 4096));
        // the commands, in order
        let all = sent.lock().unwrap().clone();
        let mut at = 0;
        let mut cmds = Vec::new();
        while at + 20 <= all.len() {
            let len = u32::from_be_bytes([all[at], all[at + 1], all[at + 2], all[at + 3]]) as usize;
            let mut r = Reader::new(&all[at + 20..at + 20 + len]);
            cmds.push(r.u32().unwrap());
            if cmds.len() == 3 {
                // the stream's sample spec right after the tag: float32le, stereo, 48 kHz
                assert_eq!(&all[at + 20 + 10..at + 20 + 17], [b'a', 5, 2, 0, 0, 0xBB, 0x80]);
                let body = &all[at + 20..at + 20 + len];
                assert!(body.windows("ลมหนาว".len()).any(|w| w == "ลมหนาว".as_bytes()), "the song's name in media.name");
                assert_eq!(body.last(), Some(&b'N'), "the property list is the last thing (version 13)");
            }
            at += 20 + len;
        }
        assert_eq!(cmds, [AUTH, SET_CLIENT_NAME, CREATE_PLAYBACK_STREAM]);
        sent.lock().unwrap().clear();
        // a second of sound: sent in packets no larger than asked
        let second = vec![0.25f32; 2 * 48_000];
        c.write(&second).unwrap();
        let all = sent.lock().unwrap().clone();
        let (mut at, mut bytes) = (0, 0);
        while at + 20 <= all.len() {
            let len = u32::from_be_bytes([all[at], all[at + 1], all[at + 2], all[at + 3]]) as usize;
            let ch = u32::from_be_bytes([all[at + 4], all[at + 5], all[at + 6], all[at + 7]]);
            if ch != COMMAND {
                assert_eq!(ch, 3);
                assert!(len <= 8192);
                assert_eq!(&all[at + 20..at + 24], 0.25f32.to_le_bytes());
                bytes += len;
            }
            at += 20 + len;
        }
        assert_eq!(bytes, second.len() * 4);
    }

    /// The end is waited for as the server says it, however late its card; one that never says holds nobody for ever.
    #[test]
    fn the_end_is_heard() {
        let fake = Fake { request: 8192, late: Arc::new(Mutex::new(1000)), ..Fake::default() };
        let late = fake.late.clone();
        *late.lock().unwrap() = 0;
        let mut c = Client::start(fake, 48_000, "x", &[]).unwrap();
        c.write(&[0.5; 9600]).unwrap();
        *late.lock().unwrap() = 1000;
        c.drain(Duration::from_secs(5)).unwrap();
        assert_eq!(*late.lock().unwrap(), 0, "not before the server said so");
        *late.lock().unwrap() = u32::MAX;
        let t = Instant::now();
        assert!(c.drain(Duration::from_millis(50)).is_err());
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    /// A server that answers ERROR: the stream is not made, and why is said.
    #[test]
    fn an_error_is_said() {
        #[derive(Clone, Default)]
        struct No(Arc<Mutex<std::collections::VecDeque<u8>>>);
        impl Read for No {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let mut r = self.0.lock().unwrap();
                if r.is_empty() {
                    return Err(std::io::ErrorKind::WouldBlock.into());
                }
                let n = buf.len().min(r.len());
                for b in buf.iter_mut().take(n) {
                    *b = r.pop_front().unwrap();
                }
                Ok(n)
            }
        }
        impl Write for No {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                let mut r = Reader::new(&buf[20..]);
                let (_, tag) = (r.u32().unwrap(), r.u32().unwrap());
                let mut e = Tags::command(ERROR, tag);
                e.u32(1);
                self.0.lock().unwrap().extend(e.packet());
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        impl Wire for No {
            fn wait_at_most(&mut self, _: Option<Duration>) {}
        }
        let e = Client::start(No::default(), 44_100, "x", &[]).err().unwrap();
        assert!(e.contains("ไม่รับ"), "{e}");
    }
}
