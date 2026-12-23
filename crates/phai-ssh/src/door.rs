//! ให้ช่างเข้าดูแล · Let a helper in (docs/ssh-access.md): the simple way in, with no key and no USB drive.
//! The owner opens the door at the machine's screen; the helper runs `ssh root@MACHINE` and is shown a
//! 6-digit code (keyboard-interactive, RFC 4256, with no question to answer); the screen shows the same
//! code and where it comes from; the owner presses อนุญาต. An hour later it closes by itself.
//!
//! [`Door`] is what is kept, in phai-ssh's memory only (a restart shuts it), and is pure: the time is
//! given, in seconds. The socket at the end carries the screen's words to it, by phaid.
//!
//! What if... (each has its test)
//! - nobody asks: shut [`WAIT`] seconds after opening; a knock does not make it longer;
//! - two computers ask at once: the first is asked about, the other is turned away at once; the codes
//!   differ, so a stranger who was first is not taken for the helper;
//! - a stranger keeps knocking: an address refused is not asked about again, and [`REFUSALS`] refusals
//!   shut the door;
//! - the answer comes late, or is for another request: an answer names its request, and only the one
//!   waiting now is taken;
//! - the helper's program goes away while waiting: the request goes, so nothing is left to allow;
//! - a second window or a file copy: the same computer asks again and is asked about again; the hour
//!   does not start again, and no other computer is taken in that hour;
//! - the line drops: the helper has [`WAIT`] seconds to ask again, never past the hour;
//! - the clock is moved: seconds here are the kernel's monotonic ones.
//!
//! What it cannot do: tell a machine in the middle of the network from the helper by the code alone, as
//! the code is told through the connection. The host key's fingerprint, which `ssh` shows the first time
//! and the screen shows too, is what tells; and a helper let in is root, so may leave things behind.

use std::net::IpAddr;

/// The door, opened, waits this long for someone to ask (seconds).
pub const WAIT: u64 = 300;
/// One request waits this long for the owner.
pub const ANSWER: u64 = 120;
/// How long a helper may stay, from the first อนุญาต.
pub const VISIT: u64 = 3600;
/// This many refused requests shut the door.
pub const REFUSALS: usize = 3;
/// The most connections of a visit at once.
pub const MAX_INSIDE: usize = 8;

/// An IPv4 address however it came (`::ffff:192.168.0.5` is 192.168.0.5).
pub fn plain(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(a) => a.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    }
}

/// A 6-digit code from 8 random bytes, `482 913`.
pub fn code(random: &[u8]) -> String {
    let n = random.iter().take(8).fold(0u64, |a, b| a << 8 | u64::from(*b)) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub id: u64,
    pub from: IpAddr,
    pub code: String,
    pub until: u64,
    allowed: bool,
}

/// What a waiting connection is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Waiting,
    Allowed,
    No,
}

/// Why a request was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turned {
    Shut,
    /// Another computer is being asked about, or is inside.
    Busy,
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Visit {
    from: IpAddr,
    until: u64,
}

/// What the screen shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shown {
    pub open: bool,
    /// Seconds until it shuts by itself with nobody inside.
    pub left: u64,
    pub ask: Option<Asked>,
    pub guest: Option<Guest>,
}

/// The request waiting now, for the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub id: u64,
    pub from: String,
    pub code: String,
    pub left: u64,
}

/// The helper inside now, for the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guest {
    pub from: String,
    pub left: u64,
}

#[derive(Debug, Default)]
pub struct Door {
    /// Shuts then unless someone is inside; None: shut.
    until: Option<u64>,
    by: String,
    ask: Option<Ask>,
    visit: Option<Visit>,
    inside: usize,
    refused: Vec<IpAddr>,
    last: u64,
}

impl Door {
    pub fn is_open(&self) -> bool {
        self.until.is_some()
    }

    /// Who opened it.
    pub fn by(&self) -> &str {
        &self.by
    }

    /// The owner opened it. Opened again: the waiting starts again and the refused ones are forgotten; a visit goes on.
    pub fn open(&mut self, by: &str, now: u64) {
        self.until = Some(now + WAIT);
        self.by = by.to_string();
        self.refused.clear();
    }

    /// Shut: the request goes, and who is inside must be put out by the caller.
    pub fn shut(&mut self) {
        let last = self.last;
        *self = Door { last, ..Door::default() };
    }

    /// A connection asks to come in.
    pub fn ask(&mut self, from: IpAddr, code: String, now: u64) -> Result<Ask, Turned> {
        let from = plain(from);
        if self.until.is_none() {
            return Err(Turned::Shut);
        }
        if self.refused.contains(&from) {
            return Err(Turned::Refused);
        }
        if self.ask.is_some() || self.inside >= MAX_INSIDE || self.visit.is_some_and(|v| v.from != from) {
            return Err(Turned::Busy);
        }
        self.last += 1;
        let a = Ask { id: self.last, from, code, until: now + ANSWER, allowed: false };
        self.ask = Some(a.clone());
        Ok(a)
    }

    /// The owner pressed อนุญาต for request `id`: true when it was the one waiting.
    pub fn allow(&mut self, id: u64, now: u64) -> bool {
        match self.ask.as_mut() {
            Some(a) if a.id == id && !a.allowed && a.until > now => {
                a.allowed = true;
                true
            }
            _ => false,
        }
    }

    /// The owner pressed ไม่อนุญาต; true when the door shut for it.
    pub fn refuse(&mut self, id: u64) -> bool {
        let Some(a) = self.ask.take_if(|a| a.id == id && !a.allowed) else { return false };
        self.refused.push(a.from);
        if self.refused.len() >= REFUSALS && self.visit.is_none() {
            self.shut();
            return true;
        }
        false
    }

    /// Request `id`'s connection asks what was said. Allowed: it is inside from now on, until [`Door::left`].
    pub fn answer(&mut self, id: u64, now: u64) -> Answer {
        match &self.ask {
            Some(a) if a.id == id && a.allowed => {
                let from = a.from;
                self.ask = None;
                self.visit.get_or_insert(Visit { from, until: now + VISIT });
                self.inside += 1;
                Answer::Allowed
            }
            Some(a) if a.id == id && a.until > now => Answer::Waiting,
            _ => {
                self.gave_up(id);
                Answer::No
            }
        }
    }

    /// Request `id`'s connection is gone, or its time is over.
    pub fn gave_up(&mut self, id: u64) {
        self.ask.take_if(|a| a.id == id);
    }

    /// One connection of the visit is over.
    pub fn left(&mut self, now: u64) {
        // after a shut the count is 0 already, and the connections put out come here too
        if self.inside == 0 {
            return;
        }
        self.inside -= 1;
        if self.inside == 0 {
            self.until = Some(now + WAIT);
        }
    }

    /// The time passes: true when the door shut now (put out who is inside).
    pub fn tick(&mut self, now: u64) -> bool {
        let Some(until) = self.until else { return false };
        self.ask.take_if(|a| a.until <= now);
        let over = match self.visit {
            Some(v) if v.until <= now => true,
            _ => self.inside == 0 && self.ask.is_none() && until <= now,
        };
        if over {
            self.shut();
        }
        over
    }

    pub fn shown(&self, now: u64) -> Shown {
        Shown {
            open: self.is_open(),
            left: self.until.unwrap_or(0).saturating_sub(now),
            ask: self.ask.as_ref().filter(|a| !a.allowed && a.until > now).map(|a| Asked { id: a.id, from: a.from.to_string(), code: a.code.clone(), left: a.until - now }),
            guest: self.visit.filter(|_| self.inside > 0).map(|v| Guest { from: v.from.to_string(), left: v.until.saturating_sub(now) }),
        }
    }
}

impl Shown {
    /// One line: `open LEFT`, then `ask ID LEFT FROM CODE` and `guest LEFT FROM` when there are; `shut`.
    pub fn line(&self) -> String {
        if !self.open {
            return "shut".into();
        }
        let mut s = format!("open {}", self.left);
        if let Some(a) = &self.ask {
            s += &format!(";ask {} {} {} {}", a.id, a.left, a.from, a.code);
        }
        if let Some(g) = &self.guest {
            s += &format!(";guest {} {}", g.left, g.from);
        }
        s
    }

    /// [`Shown::line`] read back; None when it is not one.
    pub fn read(line: &str) -> Option<Shown> {
        let mut out = Shown::default();
        if line == "shut" {
            return Some(out);
        }
        for (i, part) in line.split(';').enumerate() {
            let mut w = part.splitn(5, ' ');
            match (i, w.next()?) {
                (0, "open") => {
                    out.open = true;
                    out.left = w.next()?.parse().ok()?;
                }
                (1.., "ask") => {
                    let (id, left) = (w.next()?.parse().ok()?, w.next()?.parse().ok()?);
                    let from = w.next()?.parse::<IpAddr>().ok()?.to_string();
                    let code = w.next()?.to_string();
                    if code.len() != 7 || !code.bytes().all(|b| b.is_ascii_digit() || b == b' ') {
                        return None;
                    }
                    out.ask = Some(Asked { id, from, code, left });
                }
                (1.., "guest") => out.guest = Some(Guest { left: w.next()?.parse().ok()?, from: w.next()?.parse::<IpAddr>().ok()?.to_string() }),
                _ => return None,
            }
        }
        Some(out)
    }
}

/// What the screen says to phai-ssh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Say {
    State,
    /// Open it, by this person.
    Open(String),
    Allow(u64),
    Refuse(u64),
    Shut,
}

impl Say {
    pub fn line(&self) -> String {
        match self {
            Say::State => "state".into(),
            Say::Open(by) => format!("open {by}"),
            Say::Allow(id) => format!("allow {id}"),
            Say::Refuse(id) => format!("refuse {id}"),
            Say::Shut => "shut".into(),
        }
    }

    pub fn read(line: &str) -> Option<Say> {
        Some(match line.split_once(' ').unwrap_or((line, "")) {
            ("state", "") => Say::State,
            ("shut", "") => Say::Shut,
            ("open", by) if !by.is_empty() && by.len() <= 64 && by.bytes().all(|b| b.is_ascii_graphic()) => Say::Open(by.into()),
            ("allow", id) => Say::Allow(id.parse().ok()?),
            ("refuse", id) => Say::Refuse(id.parse().ok()?),
            _ => return None,
        })
    }
}

/// Where phai-ssh listens for the screen's words: root's alone (0600, and the caller's uid checked).
pub const SOCKET: &str = "/run/phai-ssh.sock";

#[cfg(target_os = "linux")]
pub use live::{ask_door, Live};

#[cfg(target_os = "linux")]
mod live {
    use super::*;
    use std::io::{self, Read, Write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::io::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    extern "C" {
        fn getsockopt(fd: i32, level: i32, name: i32, value: *mut [u32; 3], len: *mut u32) -> i32;
        fn umask(mask: u32) -> u32;
    }

    type Out = Box<dyn Fn() + Send>;

    /// The door of the running phai-ssh, and how to put out each connection inside.
    pub struct Live {
        door: Mutex<Door>,
        inside: Mutex<Vec<(u64, Out)>>,
        started: Instant,
    }

    fn root(s: &UnixStream) -> bool {
        // struct ucred: pid, uid, gid, 4 bytes each (unix(7))
        let mut c = [0u32, u32::MAX, u32::MAX];
        let mut len = 12u32;
        // SAFETY: the kernel writes at most 12 bytes into `c`, which is 12 bytes and lives for the call.
        unsafe { getsockopt(s.as_raw_fd(), 1, 17, &mut c, &mut len) == 0 && c[1] == 0 }
    }

    impl Live {
        pub fn new() -> Arc<Live> {
            Arc::new(Live { door: Mutex::new(Door::default()), inside: Mutex::new(Vec::new()), started: Instant::now() })
        }

        pub fn door(&self) -> MutexGuard<'_, Door> {
            self.door.lock().unwrap_or_else(|e| e.into_inner())
        }

        /// Seconds since phai-ssh started (monotonic).
        pub fn now(&self) -> u64 {
            self.started.elapsed().as_secs()
        }

        /// A connection of the visit, with how to put it out.
        pub fn came_in(&self, id: u64, out: Out) {
            self.inside.lock().unwrap_or_else(|e| e.into_inner()).push((id, out));
            // shut in the moment between อนุญาต and here
            if !self.door().is_open() {
                self.put_out();
            }
        }

        pub fn went(&self, id: u64) {
            let was = {
                let mut v = self.inside.lock().unwrap_or_else(|e| e.into_inner());
                let n = v.len();
                v.retain(|(i, _)| *i != id);
                v.len() < n
            };
            if was {
                self.door().left(self.now());
            }
        }

        fn put_out(&self) {
            let all = std::mem::take(&mut *self.inside.lock().unwrap_or_else(|e| e.into_inner()));
            for (_, out) in &all {
                out();
            }
        }

        fn said(&self, s: Say) -> String {
            let now = self.now();
            let mut d = self.door();
            let mut shut = false;
            let done = match s {
                Say::State => true,
                Say::Open(by) => {
                    d.open(&by, now);
                    true
                }
                Say::Allow(id) => d.allow(id, now),
                Say::Refuse(id) => {
                    shut = d.refuse(id);
                    true
                }
                Say::Shut => {
                    d.shut();
                    shut = true;
                    true
                }
            };
            let line = if done { d.shown(now).line() } else { "gone".into() };
            drop(d);
            if shut {
                self.put_out();
            }
            line
        }

        /// Listens for the screen and lets the time pass, on threads of its own; `over`: the door shut
        /// by itself or by refusals, or was never opened within 30 seconds of the start.
        pub fn run(self: &Arc<Live>, over: impl Fn(&str) + Send + 'static) -> io::Result<()> {
            let _ = std::fs::remove_file(SOCKET);
            // SAFETY: umask only sets this process's file-creation mask (called before any other thread runs).
            let old = unsafe { umask(0o077) };
            let l = UnixListener::bind(SOCKET);
            // SAFETY: as above, putting it back.
            unsafe { umask(old) };
            let l = l?;
            std::fs::set_permissions(SOCKET, std::fs::Permissions::from_mode(0o600))?;
            let me = self.clone();
            std::thread::spawn(move || {
                for s in l.incoming() {
                    let Ok(mut s) = s else {
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    };
                    if !root(&s) {
                        continue;
                    }
                    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
                    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
                    let say = line(&mut s).and_then(|l| Say::read(&l));
                    let _ = s.write_all(format!("{}\n", say.map(|w| me.said(w)).unwrap_or_else(|| "what".into())).as_bytes());
                }
            });
            let me = self.clone();
            std::thread::spawn(move || {
                let mut was = false;
                loop {
                    std::thread::sleep(Duration::from_millis(500));
                    let now = me.now();
                    let (shut, open, by) = {
                        let mut d = me.door();
                        let by = d.by().to_string();
                        (d.tick(now), d.is_open(), by)
                    };
                    if shut {
                        me.put_out();
                    }
                    if (was && !open) || (!was && !open && now >= 30) {
                        over(&by);
                    }
                    was = open;
                }
            });
            Ok(())
        }
    }

    /// One line, at most 256 bytes.
    fn line(s: &mut UnixStream) -> Option<String> {
        let mut out = Vec::new();
        s.take(256).read_to_end_line(&mut out)?;
        String::from_utf8(out).ok()
    }

    trait ReadLine {
        fn read_to_end_line(&mut self, out: &mut Vec<u8>) -> Option<()>;
    }

    impl<R: Read> ReadLine for R {
        fn read_to_end_line(&mut self, out: &mut Vec<u8>) -> Option<()> {
            let mut b = [0u8; 1];
            loop {
                match self.read(&mut b) {
                    Ok(1) if b[0] == b'\n' => return Some(()),
                    Ok(1) => out.push(b[0]),
                    _ => return None,
                }
            }
        }
    }

    /// `say` said to the running phai-ssh: what the door is after it. An error when none is listening; Ok(None)
    /// when the request it names is gone.
    pub fn ask_door(say: &Say) -> io::Result<Option<Shown>> {
        let mut s = UnixStream::connect(SOCKET)?;
        s.set_read_timeout(Some(Duration::from_secs(5)))?;
        s.write_all(format!("{}\n", say.line()).as_bytes())?;
        let l = line(&mut s).ok_or(io::ErrorKind::UnexpectedEof)?;
        Ok(Shown::read(&l))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    const HELPER: &str = "192.168.0.105";
    const OTHER: &str = "192.168.0.66";

    fn asked(d: &mut Door, from: &str, now: u64) -> u64 {
        d.ask(ip(from), code(&now.to_be_bytes()), now).unwrap().id
    }

    #[test]
    fn a_helper_asks_is_allowed_and_an_hour_later_is_out() {
        let mut d = Door::default();
        assert_eq!(d.ask(ip(HELPER), "482 913".into(), 0), Err(Turned::Shut));
        d.open("kirati", 10);
        let a = d.ask(ip("::ffff:192.168.0.105"), "482 913".into(), 20).unwrap();
        let s = d.shown(20);
        assert_eq!((s.ask.as_ref().unwrap().from.as_str(), s.ask.as_ref().unwrap().code.as_str(), &s.guest), (HELPER, "482 913", &None));
        assert_eq!(d.answer(a.id, 30), Answer::Waiting);
        assert!(!d.allow(a.id + 1, 40) && d.allow(a.id, 40) && !d.allow(a.id, 40), "one answer, for that request");
        assert_eq!(d.answer(a.id, 41), Answer::Allowed);
        assert_eq!(d.answer(a.id, 41), Answer::No, "an answer counts once");
        assert_eq!(d.shown(41).guest, Some(Guest { from: HELPER.into(), left: VISIT }));
        assert!(!d.tick(41 + VISIT - 1) && d.tick(41 + VISIT) && !d.is_open());
        d.left(41 + VISIT);
        assert!(!d.is_open(), "the connection put out does not open it again");
        assert!(!d.tick(9999), "said once");
    }

    #[test]
    fn nobody_asks_and_it_shuts() {
        let mut d = Door::default();
        d.open("kirati", 0);
        let a = asked(&mut d, HELPER, 290);
        assert!(!d.tick(WAIT + 10), "a request waiting is not cut off");
        assert_eq!(d.answer(a, 290 + ANSWER), Answer::No, "but it has its own end");
        assert!(d.tick(290 + ANSWER) && !d.is_open(), "and does not make the door's time longer");
        assert!(!d.allow(a, 0));
    }

    #[test]
    fn one_request_at_a_time_and_a_stranger_does_not_stay() {
        let mut d = Door::default();
        d.open("kirati", 0);
        let s = asked(&mut d, OTHER, 1);
        assert_eq!(d.ask(ip(HELPER), code(&[2]), 2), Err(Turned::Busy));
        assert!(!d.refuse(s));
        assert_eq!(d.answer(s, 3), Answer::No);
        assert_eq!(d.ask(ip(OTHER), code(&[3]), 3), Err(Turned::Refused));
        let h = asked(&mut d, HELPER, 4);
        assert!(!d.allow(s, 4), "an old button does not let the new one in");
        assert!(d.allow(h, 5) && d.answer(h, 5) == Answer::Allowed);
        assert_eq!(d.ask(ip("192.168.0.67"), code(&[4]), 6), Err(Turned::Busy), "nobody else in that hour");
        // refusals shut it only when nobody was let in
        let mut d = Door::default();
        d.open("kirati", 0);
        for (i, last) in [(1, false), (2, false), (3, true)] {
            let a = asked(&mut d, &format!("10.0.0.{i}"), i);
            assert_eq!(d.refuse(a), last);
        }
        assert!(!d.is_open());
    }

    #[test]
    fn a_second_window_and_a_dropped_line_stay_within_the_hour() {
        let mut d = Door::default();
        d.open("kirati", 0);
        let a = asked(&mut d, HELPER, 1);
        assert!(d.allow(a, 1) && d.answer(a, 1) == Answer::Allowed);
        let b = asked(&mut d, HELPER, 1000);
        assert!(d.shown(1000).ask.is_some() && d.shown(1000).guest.is_some(), "asked about again");
        assert!(d.allow(b, 1000) && d.answer(b, 1000) == Answer::Allowed);
        assert_eq!(d.shown(1000).guest.unwrap().left, VISIT - 999, "the hour is the first one's");
        d.left(1100);
        d.left(1100);
        assert!(d.shown(1100).guest.is_none() && d.is_open());
        assert!(!d.tick(1100 + WAIT - 1));
        let c = asked(&mut d, HELPER, 1100 + WAIT - 1);
        d.gave_up(c);
        assert!(!d.allow(c, 1400), "gone while waiting");
        assert!(d.tick(1100 + WAIT));
    }

    #[test]
    fn the_lines_read_back_and_strange_ones_do_not() {
        let mut d = Door::default();
        assert_eq!(Shown::read(&d.shown(0).line()), Some(d.shown(0)));
        d.open("kirati", 0);
        let a = d.ask(ip("fe80::1"), "000 007".into(), 0).unwrap().id;
        assert_eq!(Shown::read(&d.shown(5).line()), Some(d.shown(5)));
        d.allow(a, 5);
        assert_eq!(d.answer(a, 5), Answer::Allowed);
        asked(&mut d, "fe80::1", 6);
        assert_eq!(Shown::read(&d.shown(7).line()), Some(d.shown(7)));
        for bad in ["", "gone", "open", "open x", "open 1;ask 1 2 me 123 456", "open 1;ask 1 2 10.0.0.1 <b>", "ask 1 2 10.0.0.1 123 456", "open 1;what 2"] {
            assert_eq!(Shown::read(bad), None, "{bad:?}");
        }
        for s in [Say::State, Say::Open("kirati".into()), Say::Allow(7), Say::Refuse(8), Say::Shut] {
            assert_eq!(Say::read(&s.line()), Some(s));
        }
        for bad in ["", "open", "open a b", "allow", "allow -1", "allow 1 2", "shut now", "STATE"] {
            assert_eq!(Say::read(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_code_is_six_digits() {
        assert_eq!(code(&[0; 8]), "000 000");
        assert_eq!(code(&482_913u64.to_be_bytes()), "482 913");
        assert_eq!(code(&7u64.to_be_bytes()), "000 007");
    }
}
