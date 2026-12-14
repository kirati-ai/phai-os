//! Joining an office and meeting again (docs/link.md): the Server's PIN, the machines it keeps,
//! the frames on TCP and the two ways a connection opens.
//!
//! Every frame is a 2-byte big-endian length and its bytes. A connection goes:
//!
//! 1. Server: `hello` = `"phai-link 1\0"` and its name.
//! 2. Desktop: `[1] sid(16) share(32)` to join with a PIN, or `[2]` to meet again.
//! 3. Joining: the Server answers `[0] share(32)` (CPace) or a refusal, one byte; then
//!    Noise_XXpsk3 with CPace's key as the PSK. Meeting again: Noise_XX, and each side checks the
//!    other's static key against the one it kept.
//! 4. The handshake's third message carries the Desktop's name; the Server answers with a
//!    transport message (the name it gave the machine) or a refusal of one byte. A transport
//!    message is never shorter than 16 bytes, so the two cannot be mistaken.

use crate::noise::{self, Handshake, Keys, Pattern, Rng, Transport};
use crate::pake::Pake;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::sync::Mutex;

/// The version both sides put first; a different one fails at the handshake's second message.
pub const HELLO: &[u8] = b"phai-link 1\0";
/// How long a PIN is good for, in seconds.
pub const PIN_SECONDS: u64 = 10 * 60;
/// Wrong tries after which a PIN is void.
pub const PIN_TRIES: u8 = 3;
/// Joining tries one address (an IPv6 /64) may make in a minute.
pub const TRIES_PER_MINUTE: u32 = 5;
/// Addresses the try counter remembers; past it, old ones are cleared, and a full table of fresh
/// ones refuses newcomers (busy) instead of growing.
pub const TRIES_TABLE: usize = 4096;

/// Why a connection did not go through.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// The other side closed, or the network failed.
    Io(io::ErrorKind),
    /// A frame or a field that is not what this version sends.
    Bad,
    /// The handshake or a transport message did not decrypt (a wrong PIN shows as this at the
    /// Server, and as `Refused(WrongPin)` at the Desktop).
    Noise(noise::Error),
    /// The Server said no.
    Refused(Refusal),
    /// The Server's static key is not the one this Desktop kept: someone else answers at that
    /// address, or the Server was set up again. The Desktop does not go on (it never sends its
    /// own key) and asks its person to join again.
    ServerChanged,
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e.kind())
    }
}

impl From<noise::Error> for Error {
    fn from(e: noise::Error) -> Error {
        Error::Noise(e)
    }
}

/// The Server's one-byte answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// No PIN is open (none made, used, out of time or voided).
    NoPin = 1,
    /// Too many tries from this address; wait a minute.
    TooFast = 2,
    /// The PIN was wrong (counted).
    WrongPin = 3,
    /// Meeting again with a key the Server does not keep: join with a PIN first.
    Stranger = 4,
    /// The machine's name is not a host name (letters, digits, '-', 1 to 63).
    BadName = 5,
    /// The PIN was used by another machine a moment before.
    PinUsed = 6,
}

impl Refusal {
    fn from_byte(b: u8) -> Option<Refusal> {
        use Refusal::*;
        [NoPin, TooFast, WrongPin, Stranger, BadName, PinUsed].into_iter().find(|r| *r as u8 == b)
    }

    /// Its name in phaid's answers (`refused (wrong-pin): ...`).
    pub fn code(self) -> &'static str {
        match self {
            Refusal::NoPin => "no-pin",
            Refusal::TooFast => "too-fast",
            Refusal::WrongPin => "wrong-pin",
            Refusal::Stranger => "stranger",
            Refusal::BadName => "bad-name",
            Refusal::PinUsed => "pin-used",
        }
    }

    pub fn from_code(code: &str) -> Option<Refusal> {
        use Refusal::*;
        [NoPin, TooFast, WrongPin, Stranger, BadName, PinUsed].into_iter().find(|r| r.code() == code)
    }

    /// For the console, which cannot draw Thai.
    pub fn english(self) -> &'static str {
        match self {
            Refusal::NoPin => "the Server has no PIN open, or it ran out of time: make a new one there",
            Refusal::TooFast => "too many tries; wait a minute",
            Refusal::WrongPin => "the PIN is wrong",
            Refusal::Stranger => "the Server does not know this machine: join with a new PIN",
            Refusal::BadName => "a machine's name is a-z, 0-9 and -, at most 63",
            Refusal::PinUsed => "another machine used this PIN a moment ago: make a new one",
        }
    }

    /// The words a person reads.
    pub fn thai(self) -> &'static str {
        match self {
            Refusal::NoPin => "เซิร์ฟเวอร์ยังไม่ได้เปิด PIN หรือ PIN หมดเวลาแล้ว ให้ผู้ดูแลสร้าง PIN ใหม่",
            Refusal::TooFast => "ลองบ่อยเกินไป รอสักหนึ่งนาทีแล้วลองใหม่",
            Refusal::WrongPin => "PIN ไม่ถูกต้อง",
            Refusal::Stranger => "เซิร์ฟเวอร์ไม่รู้จักเครื่องนี้ ต้องเข้าร่วมด้วย PIN ใหม่",
            Refusal::BadName => "ชื่อเครื่องใช้ได้เฉพาะ a-z 0-9 และ - ยาวไม่เกิน 63 ตัว",
            Refusal::PinUsed => "PIN นี้มีเครื่องอื่นใช้ไปแล้ว ให้ผู้ดูแลสร้าง PIN ใหม่",
        }
    }
}

// ---------------------------------------------------------------- frames

/// Writes one frame.
pub fn write_frame(w: &mut impl Write, bytes: &[u8]) -> Result<(), Error> {
    if bytes.len() > noise::MAX_MESSAGE {
        return Err(Error::Noise(noise::Error::TooLong));
    }
    let mut out = Vec::with_capacity(2 + bytes.len());
    out.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
    out.extend_from_slice(bytes);
    w.write_all(&out)?;
    w.flush()?;
    Ok(())
}

/// Reads one frame (at most 65535 bytes, by its 2-byte length).
pub fn read_frame(r: &mut impl Read) -> Result<Vec<u8>, Error> {
    let mut len = [0u8; 2];
    r.read_exact(&mut len)?;
    let mut bytes = vec![0u8; u16::from_be_bytes(len) as usize];
    r.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// A host name: ASCII letters, digits and '-', 1 to 63, not starting or ending with '-'.
pub fn good_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-')
        && b[0] != b'-'
        && b[b.len() - 1] != b'-'
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

// ---------------------------------------------------------------- the PIN

/// The one PIN open at a time (making a new one voids the old: the Server could not tell which
/// of several a Desktop meant without the Desktop saying, and saying would give it away).
#[derive(Default)]
pub struct Pins {
    open: Option<Pin>,
    serial: u64,
}

struct Pin {
    serial: u64,
    digits: String,
    until: u64,
    wrong: u8,
}

/// What the admin page shows of the PIN.
#[derive(Debug, PartialEq, Eq)]
pub struct PinShown {
    pub digits: String,
    pub seconds_left: u64,
    pub wrong: u8,
}

impl Pins {
    /// A new PIN of 6 digits, each of the million alike (bytes above the last whole million are
    /// drawn again), good for 10 minutes from `now`.
    pub fn make(&mut self, now: u64, rng: Rng) -> String {
        let n = loop {
            let mut b = [0u8; 4];
            rng(&mut b);
            let v = u32::from_be_bytes(b);
            if v < 4_294_000_000 {
                break v % 1_000_000;
            }
        };
        self.serial += 1;
        let digits = format!("{n:06}");
        self.open = Some(Pin { serial: self.serial, digits: digits.clone(), until: now.saturating_add(PIN_SECONDS), wrong: 0 });
        digits
    }

    pub fn cancel(&mut self) {
        self.open = None;
    }

    /// The open PIN, if it is still good.
    pub fn shown(&mut self, now: u64) -> Option<PinShown> {
        self.take(now)?;
        let p = self.open.as_ref()?;
        Some(PinShown { digits: p.digits.clone(), seconds_left: p.until - now, wrong: p.wrong })
    }

    /// The PIN a joining try uses, with its serial to report back with.
    fn take(&mut self, now: u64) -> Option<(u64, String)> {
        match &self.open {
            Some(p) if now < p.until && p.wrong < PIN_TRIES => Some((p.serial, p.digits.clone())),
            _ => {
                self.open = None;
                None
            }
        }
    }

    /// A wrong try with the PIN `serial`: counted if that PIN is still the open one.
    fn wrong(&mut self, serial: u64) {
        if let Some(p) = &mut self.open {
            if p.serial == serial {
                p.wrong += 1;
                if p.wrong >= PIN_TRIES {
                    self.open = None;
                }
            }
        }
    }

    /// A right try: the PIN is used up. False if it was used, voided or replaced meanwhile.
    fn used(&mut self, serial: u64, now: u64) -> bool {
        match self.take(now) {
            Some((s, _)) if s == serial => {
                self.open = None;
                true
            }
            _ => false,
        }
    }
}

// ---------------------------------------------------------------- tries per address

/// Joining tries per address, a minute at a time. IPv6 addresses count by their /64, so one
/// machine cannot step around the limit by changing its last 64 bits.
#[derive(Default)]
pub struct Tries {
    seen: HashMap<[u8; 16], (u64, u32)>,
}

impl Tries {
    fn key(ip: IpAddr) -> [u8; 16] {
        match ip {
            IpAddr::V4(a) => a.to_ipv6_mapped().octets(),
            IpAddr::V6(a) => {
                let mut k = a.octets();
                k[8..].fill(0);
                k
            }
        }
    }

    /// One more try from `ip` at `now`: false when it is over the limit, or the table is full of
    /// addresses seen this minute.
    pub fn allow(&mut self, ip: IpAddr, now: u64) -> bool {
        let k = Tries::key(ip);
        if !self.seen.contains_key(&k) && self.seen.len() >= TRIES_TABLE {
            self.seen.retain(|_, (start, _)| now < start.saturating_add(60));
            if self.seen.len() >= TRIES_TABLE {
                return false;
            }
        }
        let e = self.seen.entry(k).or_insert((now, 0));
        if now >= e.0.saturating_add(60) {
            *e = (now, 0);
        }
        e.1 += 1;
        e.1 <= TRIES_PER_MINUTE
    }
}

// ---------------------------------------------------------------- the machines kept

/// A machine that joined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub key: [u8; 32],
    pub name: String,
    /// When it joined (seconds since 1970).
    pub joined: u64,
}

/// The machines the Server keeps, by static key. As text (`/etc/phai/link/machines`), one line
/// each: the key in hex, when it joined, its name.
#[derive(Default, Debug)]
pub struct Machines {
    by_key: BTreeMap<[u8; 32], Machine>,
}

impl Machines {
    /// Reads the file's text; lines that are not right are skipped (a damaged line loses one
    /// machine, never all), and they are counted for the log.
    pub fn parse(text: &str) -> (Machines, usize) {
        let mut m = Machines::default();
        let mut skipped = 0;
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let mut f = line.splitn(3, ' ');
            let key = f.next().and_then(unhex32);
            let joined = f.next().and_then(|s| s.parse().ok());
            let name = f.next().filter(|n| good_name(n));
            match (key, joined, name) {
                (Some(key), Some(joined), Some(name)) => {
                    m.by_key.insert(key, Machine { key, name: name.to_string(), joined });
                }
                _ => skipped += 1,
            }
        }
        (m, skipped)
    }

    pub fn to_text(&self) -> String {
        let mut s = String::from("# phai-link: machines that joined this office (key, joined, name)\n");
        for m in self.by_key.values() {
            s += &format!("{} {} {}\n", hex(&m.key), m.joined, m.name);
        }
        s
    }

    pub fn find(&self, key: &[u8; 32]) -> Option<&Machine> {
        self.by_key.get(key)
    }

    pub fn len(&self) -> usize {
        self.by_key.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }

    pub fn list(&self) -> impl Iterator<Item = &Machine> {
        self.by_key.values()
    }

    /// Keeps a machine under `name`, or `name-2`, `name-3`... when another key has that name; a
    /// key that joins again keeps its place under the new name. Returns the name given.
    pub fn add(&mut self, key: [u8; 32], name: &str, now: u64) -> String {
        self.by_key.remove(&key);
        let taken: std::collections::HashSet<&str> = self.by_key.values().map(|m| m.name.as_str()).collect();
        let mut given = name.to_string();
        let mut n = 2;
        while taken.contains(given.as_str()) {
            let tail = format!("-{n}");
            let cut = name.len().min(63 - tail.len());
            given = format!("{}{tail}", &name[..cut]);
            n += 1;
        }
        self.by_key.insert(key, Machine { key, name: given.clone(), joined: now });
        given
    }

    /// Lets a machine go (the admin page's "นำเครื่องออก"): it must join with a PIN again.
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.by_key.len();
        self.by_key.retain(|_, m| m.name != name);
        self.by_key.len() != before
    }
}

// ---------------------------------------------------------------- the Server's side

/// The Server's side: its name and keys, the PIN, the tries, the machines. Shared by the
/// connection threads; each lock is held for a moment, never across network I/O.
pub struct Office {
    pub name: String,
    pub keys: Keys,
    pub pins: Mutex<Pins>,
    pub tries: Mutex<Tries>,
    pub machines: Mutex<Machines>,
}

/// A connection the Server let in.
pub struct Peer<S> {
    pub link: Link<S>,
    pub machine: Machine,
    /// True when it joined on this connection (the caller saves the machines' file).
    pub joined: bool,
}

impl Office {
    pub fn new(name: &str, keys: Keys, machines: Machines) -> Office {
        Office { name: name.to_string(), keys, pins: Mutex::default(), tries: Mutex::default(), machines: Mutex::new(machines) }
    }

    /// Answers one connection from `ip` (the caller sets the stream's timeouts: a connection
    /// that stops talking must not hold a thread). `now` is the time it came.
    pub fn serve<S: Read + Write>(&self, mut stream: S, ip: IpAddr, now: u64, rng: Rng) -> Result<Peer<S>, Error> {
        write_frame(&mut stream, &[HELLO, self.name.as_bytes()].concat())?;
        let first = read_frame(&mut stream)?;
        match first.first() {
            Some(1) if first.len() == 49 => self.serve_join(stream, &first[1..17], first[17..49].try_into().unwrap(), ip, now, rng),
            Some(2) if first.len() == 1 => self.serve_again(stream, rng),
            _ => Err(Error::Bad),
        }
    }

    fn serve_join<S: Read + Write>(&self, mut stream: S, sid: &[u8], ya: [u8; 32], ip: IpAddr, now: u64, rng: Rng) -> Result<Peer<S>, Error> {
        if !self.tries.lock().unwrap().allow(ip, now) {
            return refuse(stream, Refusal::TooFast);
        }
        let Some((serial, pin)) = self.pins.lock().unwrap().take(now) else {
            return refuse(stream, Refusal::NoPin);
        };
        let mut y = [0u8; 32];
        rng(&mut y);
        let (pake, yb) = Pake::start(&pin, self.name.as_bytes(), sid, false, y);
        let Ok(psk) = pake.finish(&ya) else {
            return Err(Error::Bad);
        };
        write_frame(&mut stream, &[&[0u8][..], &yb].concat())?;
        let prologue = [HELLO, b"join\0", self.name.as_bytes(), b"\0", sid, &ya, &yb].concat();
        let mut hs = Handshake::new(Pattern::XXpsk3, false, &prologue, self.keys.clone(), Some(psk), rng);
        hs.read(&read_frame(&mut stream)?)?;
        write_frame(&mut stream, &hs.write(b"")?)?;
        // the third message is where a wrong PIN shows: counted however it fails
        let third = read_frame(&mut stream);
        let name = match third.as_ref().map_err(|_| ()).and_then(|m| hs.read(m).map_err(|_| ())) {
            Ok(name) => name,
            Err(()) => {
                if third.is_ok() {
                    self.pins.lock().unwrap().wrong(serial);
                    return refuse(stream, Refusal::WrongPin);
                }
                return Err(third.err().unwrap());
            }
        };
        let Some(name) = std::str::from_utf8(&name).ok().filter(|n| good_name(n)) else {
            return refuse(stream, Refusal::BadName);
        };
        let remote = hs.remote_static().ok_or(Error::Bad)?;
        if !self.pins.lock().unwrap().used(serial, now) {
            return refuse(stream, Refusal::PinUsed);
        }
        let given = self.machines.lock().unwrap().add(remote, name, now);
        let machine = Machine { key: remote, name: given, joined: now };
        let mut link = Link { stream, t: hs.split()? };
        link.send(machine.name.as_bytes())?;
        Ok(Peer { link, machine, joined: true })
    }

    fn serve_again<S: Read + Write>(&self, mut stream: S, rng: Rng) -> Result<Peer<S>, Error> {
        let prologue = [HELLO, b"again\0", self.name.as_bytes()].concat();
        let mut hs = Handshake::new(Pattern::XX, false, &prologue, self.keys.clone(), None, rng);
        hs.read(&read_frame(&mut stream)?)?;
        write_frame(&mut stream, &hs.write(b"")?)?;
        hs.read(&read_frame(&mut stream)?)?;
        let remote = hs.remote_static().ok_or(Error::Bad)?;
        let Some(machine) = self.machines.lock().unwrap().find(&remote).cloned() else {
            return refuse(stream, Refusal::Stranger);
        };
        let mut link = Link { stream, t: hs.split()? };
        link.send(machine.name.as_bytes())?;
        Ok(Peer { link, machine, joined: false })
    }
}

fn refuse<S: Write, T>(mut stream: S, why: Refusal) -> Result<T, Error> {
    let _ = write_frame(&mut stream, &[why as u8]);
    Err(Error::Refused(why))
}

// ---------------------------------------------------------------- the Desktop's side

/// What a Desktop keeps of its office (`/etc/phai/link/office`: the key in hex, the name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub server_key: [u8; 32],
    pub server_name: String,
    /// The name the Server gave this machine.
    pub my_name: String,
    /// Where the Server was last found (`HOST`, `IP` or `IP:PORT`); a file written before this
    /// was kept has none, and the Server is looked for by its name.
    pub address: Option<String>,
}

impl Kept {
    pub fn parse(text: &str) -> Option<Kept> {
        let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'))?;
        let mut f = line.split(' ');
        let k = Kept { server_key: unhex32(f.next()?)?, server_name: f.next()?.to_string(), my_name: f.next()?.to_string(), address: f.next().filter(|a| !a.is_empty() && a.len() <= 255).map(str::to_string) };
        (f.next().is_none() && !k.server_name.is_empty() && good_name(&k.my_name)).then_some(k)
    }

    pub fn to_text(&self) -> String {
        let at = self.address.as_deref().filter(|a| !a.contains(char::is_whitespace)).map(|a| format!(" {a}")).unwrap_or_default();
        format!("# phai-link: this machine's office (its key, its name, this machine's name, where it was found)\n{} {} {}{at}\n", hex(&self.server_key), self.server_name, self.my_name)
    }
}

fn read_hello(stream: &mut impl Read) -> Result<String, Error> {
    let hello = read_frame(stream)?;
    let name = hello.strip_prefix(HELLO).ok_or(Error::Bad)?;
    let name = std::str::from_utf8(name).map_err(|_| Error::Bad)?;
    if name.is_empty() || name.len() > 255 || name.contains(' ') {
        return Err(Error::Bad);
    }
    Ok(name.to_string())
}

/// The Server's last word of a handshake: a refusal byte, or a transport message with a name.
fn read_welcome<S: Read + Write>(mut stream: S, t: Transport) -> Result<(Link<S>, String), Error> {
    let first = read_frame(&mut stream)?;
    if first.len() == 1 {
        return Err(Error::Refused(Refusal::from_byte(first[0]).ok_or(Error::Bad)?));
    }
    let mut link = Link { stream, t };
    let name = link.t.recv(&first)?;
    let name = String::from_utf8(name).ok().filter(|n| good_name(n)).ok_or(Error::Bad)?;
    Ok((link, name))
}

/// Joins the office at the other end of `stream` with the PIN its admin page shows. On success
/// the Desktop saves what it returns, and meets the Server again with [`again`] from then on.
pub fn join<S: Read + Write>(mut stream: S, pin: &str, keys: &Keys, my_name: &str, rng: Rng) -> Result<(Link<S>, Kept), Error> {
    if !good_name(my_name) {
        return Err(Error::Refused(Refusal::BadName));
    }
    let server_name = read_hello(&mut stream)?;
    let mut sid = [0u8; 16];
    rng(&mut sid);
    let mut y = [0u8; 32];
    rng(&mut y);
    let (pake, ya) = Pake::start(pin, server_name.as_bytes(), &sid, true, y);
    write_frame(&mut stream, &[&[1u8][..], &sid, &ya].concat())?;
    let answer = read_frame(&mut stream)?;
    let yb: [u8; 32] = match answer.as_slice() {
        [0, rest @ ..] if rest.len() == 32 => rest.try_into().unwrap(),
        [b] => return Err(Error::Refused(Refusal::from_byte(*b).ok_or(Error::Bad)?)),
        _ => return Err(Error::Bad),
    };
    let psk = pake.finish(&yb).map_err(|_| Error::Bad)?;
    let prologue = [HELLO, b"join\0", server_name.as_bytes(), b"\0", &sid, &ya, &yb].concat();
    let mut hs = Handshake::new(Pattern::XXpsk3, true, &prologue, keys.clone(), Some(psk), rng);
    write_frame(&mut stream, &hs.write(b"")?)?;
    hs.read(&read_frame(&mut stream)?)?;
    write_frame(&mut stream, &hs.write(my_name.as_bytes())?)?;
    let server_key = hs.remote_static().ok_or(Error::Bad)?;
    let (link, given) = read_welcome(stream, hs.split()?)?;
    Ok((link, Kept { server_key, server_name, my_name: given, address: None }))
}

/// Meets the office this Desktop joined. The Server's key is checked before this machine shows
/// its own: a stranger at that address learns nothing of it. Gives the link and the Server's name now.
pub fn again<S: Read + Write>(mut stream: S, keys: &Keys, kept: &Kept, rng: Rng) -> Result<(Link<S>, String), Error> {
    let server_name = read_hello(&mut stream)?;
    write_frame(&mut stream, &[2])?;
    let prologue = [HELLO, b"again\0", server_name.as_bytes()].concat();
    let mut hs = Handshake::new(Pattern::XX, true, &prologue, keys.clone(), None, rng);
    write_frame(&mut stream, &hs.write(b"")?)?;
    let second = read_frame(&mut stream)?;
    if second.len() == 1 {
        return Err(Error::Refused(Refusal::from_byte(second[0]).ok_or(Error::Bad)?));
    }
    hs.read(&second)?;
    if hs.remote_static() != Some(kept.server_key) {
        return Err(Error::ServerChanged);
    }
    write_frame(&mut stream, &hs.write(b"")?)?;
    // the Server's name as its hello says it (bound to this handshake by the prologue, and the key
    // checked is the one kept): the welcome after it carries this machine's own name, not the Server's
    read_welcome(stream, hs.split()?).map(|(link, _mine)| (link, server_name))
}

// ---------------------------------------------------------------- after the handshake

/// The encrypted channel: each message one frame, at most 65519 bytes of payload. A message
/// that does not decrypt ends the link (the caller drops it): Noise's counters cannot skip.
pub struct Link<S> {
    stream: S,
    t: Transport,
}

impl<S: Read + Write> Link<S> {
    pub fn send(&mut self, plain: &[u8]) -> Result<(), Error> {
        let sealed = self.t.send(plain)?;
        write_frame(&mut self.stream, &sealed)
    }

    pub fn recv(&mut self) -> Result<Vec<u8>, Error> {
        let sealed = read_frame(&mut self.stream)?;
        Ok(self.t.recv(&sealed)?)
    }

    /// The handshake's hash, the same at both ends: shown as a few words when two people want
    /// to check by eye that no one sits between them.
    pub fn hash(&self) -> [u8; 32] {
        self.t.hash
    }

    pub fn remote(&self) -> Option<[u8; 32]> {
        self.t.remote
    }
}

#[cfg(test)]
#[path = "office_tests.rs"]
mod tests;
