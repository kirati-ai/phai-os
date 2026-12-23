//! ให้คนอื่นเข้ามาช่วยเครื่องนี้ (docs/share.md): the screen's frames to one local program, and its mouse and
//! keys into the desktop, for รีโมทไผ่'s agent on Phai OS (the owner, 2026-12-21: "จะเหมือนกับ ultraviewer เลย มี user
//! และ รหัสก็เข้าได้เลย"): whoever has the machine's ID and its password connects straight in; the password,
//! checked by the agent and the relay, is the consent. phai-display asks nothing each time; it lets in only:
//!
//! - a person who turned ให้คนอื่นเข้ามาช่วยเครื่องนี้ได้ on ([`Allow`], `/etc/phai/remote-help.conf`, root's file:
//!   off until the person turns it on);
//! - that person's own program (the socket's peer uid) whose file is the agent installed by the system
//!   ([`AGENTS`], root's, so the person's other programs cannot pass for it);
//! - one at a time, with limits on rate and sizes.
//!
//! While it is connected the bar (share_bar.phf) shows who and since when over everything, with หยุด and
//! Win+Esc; each session is a line in `/var/log/phai-share.log` (when, how long, the helper's ID; nothing
//! of the screen). The lock screen and the login page are seen and used as a person at the machine would:
//! the injected keys go through the same password check, never around it.
//!
//! This file is the part that tests anywhere: the wire (little-endian, length first), the rules, the
//! session; main.rs (`main_share.rs`) owns the socket and the screen.

use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

/// The wire's version.
pub const VERSION: u16 = 1;
/// The socket in phai-display's runtime folder, and its link in the person's (`$XDG_RUNTIME_DIR/phai-share`).
pub const SOCKET: &str = "share";
pub const LINK: &str = "phai-share";
/// The switch, root's: `allow = LOGIN`, a line for each person who turned it on.
pub const ALLOW_FILE: &str = "/etc/phai/remote-help.conf";
/// The sessions' log, and how large it grows before it is moved to `.old` (one kept).
pub const LOG_FILE: &str = "/var/log/phai-share.log";
pub const LOG_MAX: u64 = 1 << 20;
/// The agent's file as the system installs it (root's): the only program let in.
pub const AGENTS: &[&str] = &["/usr/bin/phai-desk-agent"];
/// The agent phai-display starts at sign-in, as the person: the first of [`AGENTS`] that is on the disk, never on
/// the live CD (nobody's machine to help there, and the CD's person has no password). `None`: nothing to start.
pub fn agent_at_sign_in(live: bool, on_disk: impl Fn(&str) -> bool) -> Option<&'static str> {
    if live {
        return None;
    }
    AGENTS.iter().copied().find(|a| on_disk(a))
}

/// Frames a second: what is sent without asking, and the most.
pub const FPS_DEFAULT: u32 = 10;
pub const FPS_MAX: u32 = 30;
/// Input events a second (a burst as large), past which they are dropped.
pub const INPUT_PER_SECOND: f64 = 600.0;
/// A message from the program: its largest body, and what is read ahead of parsing.
pub const MAX_IN: usize = 80;
pub const IN_BUF: usize = 4096;
/// The helper's ID or name as the agent gives it: at most this many characters.
pub const WHO_MAX: usize = 48;
/// Seconds to say hello after connecting.
pub const HELLO_SECONDS: u64 = 5;
/// The largest side of a screen sent.
pub const MAX_SIDE: u32 = 16384;
/// Damaged rectangles kept apart before they are joined into one.
pub const MAX_RECTS: usize = 16;
/// The pixels: DRM's XRGB8888, little-endian: B, G, R, X in memory (the agent's BGRA).
pub const XRGB8888: u32 = u32::from_le_bytes(*b"XR24");

/// Why a program was refused or a session ended (one byte on the wire).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// ให้คนอื่นเข้ามาช่วยเครื่องนี้ได้ is off for this person.
    Off = 1,
    /// Not the person's own program (its uid), or nobody is logged in.
    NotYours = 2,
    /// Not the agent the system installed.
    NotAgent = 3,
    /// Another session is on.
    Busy = 4,
    /// A message the wire does not have, too long, or out of order.
    Bad = 5,
    /// A version this phai-display does not speak.
    Version = 6,
    /// The person pressed หยุด.
    Stopped = 7,
    /// The person pressed Win+Esc.
    Hotkey = 8,
    /// The person logged out (their programs end).
    Logout = 9,
    /// The program went away.
    Gone = 10,
    /// The switch was turned off while connected.
    TurnedOff = 11,
    /// No hello in time.
    Silent = 12,
}

impl Why {
    pub fn from_u8(b: u8) -> Option<Why> {
        use Why::*;
        [Off, NotYours, NotAgent, Busy, Bad, Version, Stopped, Hotkey, Logout, Gone, TurnedOff, Silent].into_iter().find(|w| *w as u8 == b)
    }

    /// In the log, in English (a log is read by whoever looks after the machine).
    pub fn word(self) -> &'static str {
        match self {
            Why::Off => "off",
            Why::NotYours => "not-yours",
            Why::NotAgent => "not-agent",
            Why::Busy => "busy",
            Why::Bad => "bad-message",
            Why::Version => "version",
            Why::Stopped => "stopped",
            Why::Hotkey => "hotkey",
            Why::Logout => "logout",
            Why::Gone => "gone",
            Why::TurnedOff => "turned-off",
            Why::Silent => "silent",
        }
    }
}

/// From the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToDisplay {
    /// 0x01: the version, whether it wants control too (else it only sees), the frames a second (0: the
    /// default), the helper's ID as the agent knows it.
    Hello { version: u16, control: bool, fps: u8, who: String },
    /// 0x02: the pointer to (x, y) in the screen's pixels.
    Move { x: u32, y: u32 },
    /// 0x03: a button (1 left, 2 middle, 3 right) down or up.
    Button { button: u8, down: bool },
    /// 0x04: the wheel, notches (down is positive).
    Wheel { steps: i8 },
    /// 0x05: a key by its Linux number (KEY_A 30...), down or up.
    Key { code: u16, down: bool },
    /// 0x06: the last update is in; the next may come.
    Ack,
    /// 0x07: done.
    Bye,
}

/// From phai-display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromDisplay {
    /// 0x82: in; whether it controls, the screen's size, the pixels' format.
    Granted { control: bool, w: u32, h: u32, format: u32 },
    /// 0x83: refused.
    Denied(Why),
    /// 0x84: a rectangle's pixels, rows of `w * 4` bytes.
    Frame { x: u32, y: u32, w: u32, h: u32, px: Vec<u8> },
    /// 0x85: the update's rectangles are all sent; an Ack is awaited.
    FrameEnd,
    /// 0x87: the screen's size changed; a whole frame follows.
    Size { w: u32, h: u32 },
    /// 0x88: the session ended.
    Ended(Why),
}

fn put_msg(out: &mut Vec<u8>, kind: u8, body: &[u8]) {
    out.extend_from_slice(&((body.len() + 1) as u32).to_le_bytes());
    out.push(kind);
    out.extend_from_slice(body);
}

impl ToDisplay {
    pub fn encode(&self) -> Vec<u8> {
        let mut o = Vec::new();
        match self {
            ToDisplay::Hello { version, control, fps, who } => {
                let w = who.as_bytes();
                let w = &w[..w.len().min(MAX_IN - 6)];
                let mut b = version.to_le_bytes().to_vec();
                b.extend([u8::from(*control), *fps, w.len() as u8]);
                b.extend_from_slice(w);
                put_msg(&mut o, 1, &b);
            }
            ToDisplay::Move { x, y } => put_msg(&mut o, 2, &[x.to_le_bytes(), y.to_le_bytes()].concat()),
            ToDisplay::Button { button, down } => put_msg(&mut o, 3, &[*button, u8::from(*down)]),
            ToDisplay::Wheel { steps } => put_msg(&mut o, 4, &[*steps as u8]),
            ToDisplay::Key { code, down } => put_msg(&mut o, 5, &[&code.to_le_bytes()[..], &[u8::from(*down)]].concat()),
            ToDisplay::Ack => put_msg(&mut o, 6, &[]),
            ToDisplay::Bye => put_msg(&mut o, 7, &[]),
        }
        o
    }

    /// One message off the front of `buf` (None: not all of it is here yet). Anything the wire does not
    /// have, or longer than [`MAX_IN`], is [`Why::Bad`]: the session ends.
    pub fn take(buf: &mut Vec<u8>) -> Result<Option<ToDisplay>, Why> {
        if buf.len() < 4 {
            return Ok(None);
        }
        let len = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        if len == 0 || len > MAX_IN + 1 {
            return Err(Why::Bad);
        }
        if buf.len() < 4 + len {
            return Ok(None);
        }
        let kind = buf[4];
        let b = &buf[5..4 + len];
        let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let flag = |v: u8| match v {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Why::Bad),
        };
        let m = match (kind, b.len()) {
            (1, n) if n >= 5 && n == 5 + b[4] as usize => {
                let who = std::str::from_utf8(&b[5..]).map_err(|_| Why::Bad)?;
                ToDisplay::Hello { version: u16::from_le_bytes([b[0], b[1]]), control: flag(b[2])?, fps: b[3], who: clean_who(who) }
            }
            (2, 8) => ToDisplay::Move { x: u32_at(0), y: u32_at(4) },
            (3, 2) if (1..=3).contains(&b[0]) => ToDisplay::Button { button: b[0], down: flag(b[1])? },
            (4, 1) => ToDisplay::Wheel { steps: b[0] as i8 },
            (5, 3) => ToDisplay::Key { code: u16::from_le_bytes([b[0], b[1]]), down: flag(b[2])? },
            (6, 0) => ToDisplay::Ack,
            (7, 0) => ToDisplay::Bye,
            _ => return Err(Why::Bad),
        };
        buf.drain(..4 + len);
        Ok(Some(m))
    }
}

impl FromDisplay {
    pub fn encode(&self) -> Vec<u8> {
        let mut o = Vec::new();
        match self {
            FromDisplay::Granted { control, w, h, format } => put_msg(&mut o, 0x82, &[&[u8::from(*control)][..], &w.to_le_bytes(), &h.to_le_bytes(), &format.to_le_bytes()].concat()),
            FromDisplay::Denied(why) => put_msg(&mut o, 0x83, &[*why as u8]),
            FromDisplay::Frame { x, y, w, h, px } => {
                let mut b = [x.to_le_bytes(), y.to_le_bytes(), w.to_le_bytes(), h.to_le_bytes()].concat();
                b.extend_from_slice(px);
                put_msg(&mut o, 0x84, &b);
            }
            FromDisplay::FrameEnd => put_msg(&mut o, 0x85, &[]),
            FromDisplay::Size { w, h } => put_msg(&mut o, 0x87, &[w.to_le_bytes(), h.to_le_bytes()].concat()),
            FromDisplay::Ended(why) => put_msg(&mut o, 0x88, &[*why as u8]),
        }
        o
    }

    /// One message off the front of `buf`, for the program's side (the example, phai-desk's agent): a
    /// frame larger than [`MAX_SIDE`] squared, or a size that disagrees with its pixels, is refused.
    pub fn take(buf: &mut Vec<u8>) -> Result<Option<FromDisplay>, Why> {
        if buf.len() < 4 {
            return Ok(None);
        }
        let len = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as u64;
        if len == 0 || len > 17 + MAX_SIDE as u64 * MAX_SIDE as u64 * 4 {
            return Err(Why::Bad);
        }
        let len = len as usize;
        if buf.len() < 4 + len {
            return Ok(None);
        }
        let b = &buf[5..4 + len];
        let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let m = match (buf[4], b.len()) {
            (0x82, 13) => FromDisplay::Granted { control: b[0] == 1, w: u32_at(1), h: u32_at(5), format: u32_at(9) },
            (0x83, 1) => FromDisplay::Denied(Why::from_u8(b[0]).ok_or(Why::Bad)?),
            (0x84, n) if n >= 16 => {
                let (w, h) = (u32_at(8), u32_at(12));
                if w > MAX_SIDE || h > MAX_SIDE || n - 16 != w as usize * h as usize * 4 {
                    return Err(Why::Bad);
                }
                FromDisplay::Frame { x: u32_at(0), y: u32_at(4), w, h, px: b[16..].to_vec() }
            }
            (0x85, 0) => FromDisplay::FrameEnd,
            (0x87, 8) => FromDisplay::Size { w: u32_at(0), h: u32_at(4) },
            (0x88, 1) => FromDisplay::Ended(Why::from_u8(b[0]).ok_or(Why::Bad)?),
            _ => return Err(Why::Bad),
        };
        buf.drain(..4 + len);
        Ok(Some(m))
    }
}

/// The helper's ID as the agent gives it, safe to draw and to log: no control characters, no
/// direction overrides (which could make it read as something else), no line breaks, at most
/// [`WHO_MAX`] characters.
pub fn clean_who(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !matches!(*c as u32, 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069))
        .take(WHO_MAX)
        .collect::<String>()
        .trim()
        .to_string()
}

/// ให้คนอื่นเข้ามาช่วยเครื่องนี้ได้, per person: root's file, written only by phai-display (so no program of
/// the person can turn it on by itself). Off for everyone until a person turns it on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Allow {
    pub people: Vec<String>,
}

impl Allow {
    pub fn parse(text: &str) -> Allow {
        let mut people: Vec<String> = Vec::new();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            if k.trim() == "allow" && !v.is_empty() && v.len() <= 64 && !people.iter().any(|p| p == v) {
                people.push(v.to_string());
            }
        }
        Allow { people }
    }

    pub fn to_text(&self) -> String {
        let mut t = String::from("# ให้คนอื่นเข้ามาช่วยเครื่องนี้ได้: the people who turned it on (phai-display writes this file)\n");
        for p in &self.people {
            t.push_str(&format!("allow = {p}\n"));
        }
        t
    }

    pub fn allows(&self, login: &str) -> bool {
        !login.is_empty() && self.people.iter().any(|p| p == login)
    }

    pub fn set(&mut self, login: &str, on: bool) {
        self.people.retain(|p| p != login);
        if on && !login.is_empty() {
            self.people.push(login.to_string());
        }
    }
}

/// Who knocked: what the kernel says of the program at the other end of the socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    /// SO_PEERCRED's uid (None: the kernel said nothing).
    pub uid: Option<u32>,
    /// `/proc/PID/exe` (None: unreadable; " (deleted)" at its end when the file was replaced).
    pub exe: Option<String>,
}

/// The person logged in now: their uid and login name, and the switch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub uid: u32,
    pub login: String,
}

/// Whether `peer` may come in now: the switch on for the person in the session, the person's own
/// program, the agent the system installed, no other session on.
pub fn admit(peer: &Peer, person: Option<&Person>, allow: &Allow, busy: bool) -> Result<(), Why> {
    let Some(p) = person else { return Err(Why::NotYours) };
    if !allow.allows(&p.login) {
        return Err(Why::Off);
    }
    if peer.uid != Some(p.uid) {
        return Err(Why::NotYours);
    }
    if !peer.exe.as_deref().is_some_and(|e| AGENTS.contains(&e)) {
        return Err(Why::NotAgent);
    }
    if busy {
        return Err(Why::Busy);
    }
    Ok(())
}

/// A rectangle in the screen's pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl PRect {
    pub fn new(x: u32, y: u32, w: u32, h: u32) -> PRect {
        PRect { x, y, w, h }
    }
    fn right(&self) -> u32 {
        self.x + self.w
    }
    fn bottom(&self) -> u32 {
        self.y + self.h
    }
    pub fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }
    fn touches(&self, o: &PRect) -> bool {
        self.x <= o.right() && o.x <= self.right() && self.y <= o.bottom() && o.y <= self.bottom()
    }
    fn union(&self, o: &PRect) -> PRect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        PRect::new(x, y, self.right().max(o.right()) - x, self.bottom().max(o.bottom()) - y)
    }
    /// Inside a screen `w` x `h`.
    pub fn clip(&self, w: u32, h: u32) -> PRect {
        let (x, y) = (self.x.min(w), self.y.min(h));
        PRect::new(x, y, self.right().min(w) - x, self.bottom().min(h) - y)
    }
}

/// What changed on the screen since the last update: at most [`MAX_RECTS`] rectangles, those that
/// touch joined; past that, all of it in one.
#[derive(Debug, Clone, Default)]
pub struct Damage {
    rects: Vec<PRect>,
}

impl Damage {
    pub fn add(&mut self, r: PRect) {
        if r.is_empty() {
            return;
        }
        let mut r = r;
        // joined with every one it touches (each join may reach another: again until none)
        loop {
            let Some(i) = self.rects.iter().position(|o| o.touches(&r)) else { break };
            r = r.union(&self.rects.swap_remove(i));
        }
        self.rects.push(r);
        if self.rects.len() > MAX_RECTS {
            let all = self.rects.iter().skip(1).fold(self.rects[0], |a, b| a.union(b));
            self.rects = vec![all];
        }
    }
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }
    pub fn take(&mut self) -> Vec<PRect> {
        std::mem::take(&mut self.rects)
    }
}

/// The pixels of `r` of a screen `px` (`w` wide, 0xAARRGGBB as phai-display draws them) as a frame
/// message: rows of B, G, R, X.
pub fn frame_msg(px: &[u32], w: usize, r: PRect) -> Vec<u8> {
    let n = r.w as usize * r.h as usize * 4;
    let mut o = Vec::with_capacity(n + 21);
    o.extend_from_slice(&((n + 17) as u32).to_le_bytes());
    o.push(0x84);
    for v in [r.x, r.y, r.w, r.h] {
        o.extend_from_slice(&v.to_le_bytes());
    }
    for y in r.y..r.bottom() {
        let a = y as usize * w + r.x as usize;
        for p in &px[a..a + r.w as usize] {
            o.extend_from_slice(&(p | 0xFF00_0000).to_le_bytes());
        }
    }
    o
}

/// What the program's mouse and keys do on the desktop, after the rules: the pointer to (x, y) in the
/// screen's pixels, a button (BTN_LEFT 0x110...), the wheel, a key (value 1 down, 0 up, 2 held).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inject {
    Move { x: u32, y: u32 },
    Button { code: u16, down: bool },
    Wheel(i32),
    Key { code: u16, value: i32 },
}

const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
/// The keys never taken from a program: power, sleep, wake, suspend (the machine's power is the person's).
const NEVER: [u16; 4] = [116, 142, 143, 205];
const CTRL: [u16; 2] = [29, 97];
const ALT: [u16; 2] = [56, 100];
/// F1 to F10, F11, F12.
fn is_f_key(c: u16) -> bool {
    (59..=68).contains(&c) || c == 87 || c == 88
}

/// One connected program.
#[derive(Debug)]
pub struct Session {
    pub who: String,
    pub control: bool,
    /// Said hello: in (before it, only Hello is taken).
    pub said_hello: bool,
    pub came: Instant,
    /// The wall clock when it came (seconds since 1970), for the bar and the log.
    pub came_unix: u64,
    pub fps: u32,
    last_update: Option<Instant>,
    waiting_ack: bool,
    pub damage: Damage,
    need_full: bool,
    screen: (u32, u32),
    bucket: (f64, Instant),
    /// Keys and buttons it holds down (released when it ends).
    held: Vec<u16>,
    /// Input dropped for the rate (counted, for the log).
    pub dropped: u64,
}

impl Session {
    pub fn new(now: Instant, now_unix: u64, screen: (u32, u32)) -> Session {
        Session { who: String::new(), control: false, said_hello: false, came: now, came_unix: now_unix, fps: FPS_DEFAULT, last_update: None, waiting_ack: false, damage: Damage::default(), need_full: true, screen, bucket: (INPUT_PER_SECOND, now), held: Vec::new(), dropped: 0 }
    }

    /// What a message does: what goes back to it, what goes into the desktop, or the end.
    pub fn take(&mut self, m: ToDisplay, now: Instant) -> Result<(Vec<FromDisplay>, Vec<Inject>), Why> {
        if !self.said_hello {
            return match m {
                ToDisplay::Hello { version, control, fps, who } => {
                    if version != VERSION {
                        return Err(Why::Version);
                    }
                    self.said_hello = true;
                    self.control = control;
                    self.who = who;
                    self.fps = if fps == 0 { FPS_DEFAULT } else { (fps as u32).min(FPS_MAX) };
                    let (w, h) = self.screen;
                    Ok((vec![FromDisplay::Granted { control, w, h, format: XRGB8888 }], vec![]))
                }
                _ => Err(Why::Bad),
            };
        }
        let input = |s: &mut Session| -> bool {
            if !s.control {
                return false;
            }
            let (tokens, at) = s.bucket;
            let t = (tokens + now.saturating_duration_since(at).as_secs_f64() * INPUT_PER_SECOND).min(INPUT_PER_SECOND);
            if t < 1.0 {
                s.bucket = (t, now);
                s.dropped += 1;
                return false;
            }
            s.bucket = (t - 1.0, now);
            true
        };
        let out = match m {
            ToDisplay::Hello { .. } => return Err(Why::Bad),
            ToDisplay::Bye => return Err(Why::Gone),
            ToDisplay::Ack => {
                self.waiting_ack = false;
                vec![]
            }
            ToDisplay::Move { x, y } => {
                let (w, h) = self.screen;
                if input(self) && x < w && y < h {
                    vec![Inject::Move { x, y }]
                } else {
                    vec![]
                }
            }
            ToDisplay::Button { button, down } => {
                let code = match button {
                    1 => BTN_LEFT,
                    2 => BTN_MIDDLE,
                    _ => BTN_RIGHT,
                };
                if input(self) {
                    self.press(code, down).map(|v| vec![Inject::Button { code, down: v != 0 }]).unwrap_or_default()
                } else {
                    vec![]
                }
            }
            ToDisplay::Wheel { steps } => {
                if input(self) && steps != 0 {
                    vec![Inject::Wheel((steps as i32).clamp(-10, 10))]
                } else {
                    vec![]
                }
            }
            ToDisplay::Key { code, down } => {
                let switch_vt = is_f_key(code) && self.held.iter().any(|k| CTRL.contains(k)) && self.held.iter().any(|k| ALT.contains(k));
                if (1..=248).contains(&code) && !NEVER.contains(&code) && !(down && switch_vt) && input(self) {
                    self.press(code, down).map(|value| vec![Inject::Key { code, value }]).unwrap_or_default()
                } else {
                    vec![]
                }
            }
        };
        Ok((vec![], out))
    }

    /// A key or button down (1, or 2 when already held) or up (0; nothing when it was not held).
    fn press(&mut self, code: u16, down: bool) -> Option<i32> {
        let held = self.held.contains(&code);
        match (down, held) {
            (true, true) => Some(2),
            (true, false) if self.held.len() < 64 => {
                self.held.push(code);
                Some(1)
            }
            (true, false) => None,
            (false, true) => {
                self.held.retain(|k| *k != code);
                Some(0)
            }
            (false, false) => None,
        }
    }

    /// Every key and button it still holds, let go (when it ends, so no Ctrl stays down).
    pub fn release_all(&mut self) -> Vec<Inject> {
        std::mem::take(&mut self.held).into_iter().map(|code| if (BTN_LEFT..=BTN_MIDDLE).contains(&code) { Inject::Button { code, down: false } } else { Inject::Key { code, value: 0 } }).collect()
    }

    /// The screen changed size: a Size, then all of it.
    pub fn resized(&mut self, w: u32, h: u32) -> Option<FromDisplay> {
        if (w, h) == self.screen {
            return None;
        }
        self.screen = (w, h);
        self.need_full = true;
        self.damage = Damage::default();
        self.said_hello.then_some(FromDisplay::Size { w, h })
    }

    /// Whether an update may go now: in, the last one taken, no sooner than the rate allows, something
    /// changed.
    pub fn due(&self, now: Instant) -> bool {
        self.said_hello && !self.waiting_ack && (self.need_full || !self.damage.is_empty()) && self.last_update.is_none_or(|t| now.saturating_duration_since(t) >= self.interval())
    }

    pub fn interval(&self) -> Duration {
        Duration::from_micros(1_000_000 / self.fps.max(1) as u64)
    }

    /// When the next update could go (for poll's wait), None: nothing waits.
    pub fn next_due(&self, now: Instant) -> Option<Duration> {
        if !self.said_hello || self.waiting_ack || (!self.need_full && self.damage.is_empty()) {
            return None;
        }
        Some(self.last_update.map_or(Duration::ZERO, |t| (t + self.interval()).saturating_duration_since(now)))
    }

    /// The update of a screen `px` (`w` x `h`), if due: its rectangles' frames, then FrameEnd.
    pub fn update(&mut self, now: Instant, px: &[u32], w: usize, h: usize) -> Option<Vec<u8>> {
        if !self.due(now) || px.len() < w * h {
            return None;
        }
        let rects = if std::mem::take(&mut self.need_full) {
            self.damage = Damage::default();
            vec![PRect::new(0, 0, w as u32, h as u32)]
        } else {
            self.damage.take()
        };
        let mut o = Vec::new();
        for r in rects.iter().map(|r| r.clip(w as u32, h as u32)).filter(|r| !r.is_empty()) {
            o.extend(frame_msg(px, w, r));
        }
        o.extend(FromDisplay::FrameEnd.encode());
        self.last_update = Some(now);
        self.waiting_ack = true;
        Some(o)
    }
}

/// The program's connection: what came and is not read yet, what waits to go. Not blocking: a read or
/// a write that would wait stops there and goes on at the next turn.
#[derive(Debug)]
pub struct Conn<S> {
    pub stream: S,
    inbuf: Vec<u8>,
    out: Vec<u8>,
    sent: usize,
}

impl<S: Read + Write> Conn<S> {
    pub fn new(stream: S) -> Conn<S> {
        Conn { stream, inbuf: Vec::new(), out: Vec::new(), sent: 0 }
    }

    /// Every whole message that came; Err when it went away or sent what the wire does not have.
    pub fn read(&mut self) -> Result<Vec<ToDisplay>, Why> {
        let mut got = Vec::new();
        let mut chunk = [0u8; 1024];
        loop {
            while let Some(m) = ToDisplay::take(&mut self.inbuf)? {
                got.push(m);
                // a flood is read a screenful at a time: the rest at the next turn
                if got.len() >= 4096 {
                    return Ok(got);
                }
            }
            let room = IN_BUF.saturating_sub(self.inbuf.len()).min(chunk.len());
            if room == 0 {
                return Err(Why::Bad);
            }
            match self.stream.read(&mut chunk[..room]) {
                Ok(0) => return if got.is_empty() { Err(Why::Gone) } else { Ok(got) },
                Ok(n) => self.inbuf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(got),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return Err(Why::Gone),
            }
        }
    }

    pub fn queue(&mut self, bytes: &[u8]) {
        if self.sent == self.out.len() {
            self.out.clear();
            self.sent = 0;
        }
        self.out.extend_from_slice(bytes);
    }

    pub fn pending(&self) -> bool {
        self.sent < self.out.len()
    }

    /// As much as the socket takes now.
    pub fn flush(&mut self) -> Result<(), Why> {
        while self.sent < self.out.len() {
            match self.stream.write(&self.out[self.sent..]) {
                Ok(0) => return Err(Why::Gone),
                Ok(n) => self.sent += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => return Err(Why::Gone),
            }
        }
        self.out.clear();
        self.sent = 0;
        Ok(())
    }
}

/// What the bar shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bar {
    pub who: String,
    pub control: bool,
    /// Since when, "HH:MM" on the machine's clock.
    pub since: String,
    /// The bar's own two lines in place of those (a helper let in by SSH, helper_ask.rs).
    pub words: Option<(String, String)>,
}

/// The one session and its connection; the rules between the socket and the desktop.
#[derive(Debug)]
pub struct Share<S> {
    pub on: Option<(Session, Conn<S>)>,
}

impl<S> Default for Share<S> {
    fn default() -> Self {
        Share { on: None }
    }
}

/// What became of a turn.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Turn {
    /// Into the desktop, in order.
    pub inject: Vec<Inject>,
    /// The session ended now: why, and its log line.
    pub ended: Option<(Why, String)>,
    /// The bar came or went: draw again.
    pub redraw: bool,
}

impl<S: Read + Write> Share<S> {
    pub fn busy(&self) -> bool {
        self.on.is_some()
    }

    /// A program admitted ([`admit`]) begins: it is in once it says hello.
    pub fn begin(&mut self, stream: S, now: Instant, now_unix: u64, screen: (u32, u32)) {
        self.on = Some((Session::new(now, now_unix, screen), Conn::new(stream)));
    }

    /// The bar while someone is connected (after hello).
    pub fn bar(&self, offset_minutes: i64) -> Option<Bar> {
        let (s, _) = self.on.as_ref()?;
        s.said_hello.then(|| {
            let local = s.came_unix as i64 + offset_minutes * 60;
            let m = local.rem_euclid(86_400) / 60;
            Bar { who: s.who.clone(), control: s.control, since: format!("{:02}:{:02}", m / 60, m % 60), words: None }
        })
    }

    /// A turn of the loop: what came read and done, the rules checked (the person still the one, the
    /// switch still on, hello in time), what waits sent.
    pub fn turn(&mut self, now: Instant, now_unix: u64, person: Option<&Person>, allow: &Allow) -> Turn {
        let mut t = Turn::default();
        let Some((s, c)) = self.on.as_mut() else { return t };
        let was_in = s.said_hello;
        let mut end: Option<Why> = None;
        match c.read() {
            Ok(msgs) => {
                for m in msgs {
                    match s.take(m, now) {
                        Ok((back, inj)) => {
                            for b in back {
                                c.queue(&b.encode());
                            }
                            t.inject.extend(inj);
                        }
                        Err(w) => {
                            end = Some(w);
                            break;
                        }
                    }
                }
            }
            Err(w) => end = Some(w),
        }
        if end.is_none() {
            if person.is_none() {
                end = Some(Why::Logout);
            } else if !person.is_some_and(|p| allow.allows(&p.login)) {
                end = Some(Why::TurnedOff);
            } else if !s.said_hello && now.saturating_duration_since(s.came) >= Duration::from_secs(HELLO_SECONDS) {
                end = Some(Why::Silent);
            }
        }
        if s.said_hello != was_in {
            t.redraw = true;
        }
        if let Some(w) = end {
            let mut inj = std::mem::take(&mut t.inject);
            t = self.end(w, now, now_unix);
            inj.extend(t.inject);
            t.inject = inj;
            return t;
        }
        if c.flush().is_err() {
            return self.end(Why::Gone, now, now_unix);
        }
        t
    }

    /// The screen changed in `r` (its pixels).
    pub fn damage(&mut self, r: PRect) {
        if let Some((s, _)) = self.on.as_mut() {
            if s.said_hello {
                s.damage.add(r);
            }
        }
    }

    /// The screen's update, if due, queued and sent as far as the socket takes it.
    pub fn send(&mut self, now: Instant, px: &[u32], w: usize, h: usize) {
        let Some((s, c)) = self.on.as_mut() else { return };
        if let Some(m) = s.resized(w as u32, h as u32) {
            c.queue(&m.encode());
        }
        if let Some(bytes) = s.update(now, px, w, h) {
            c.queue(&bytes);
        }
        let _ = c.flush();
    }

    /// Ended by the person (หยุด, Win+Esc), the program, or the rules: told why (as far as it reads), its
    /// keys let go, its line for the log.
    pub fn end(&mut self, why: Why, now: Instant, now_unix: u64) -> Turn {
        let Some((mut s, mut c)) = self.on.take() else { return Turn::default() };
        c.queue(&FromDisplay::Ended(why).encode());
        let _ = c.flush();
        let line = log_line(&s, why, now, now_unix);
        Turn { inject: s.release_all(), ended: Some((why, line)), redraw: true }
    }

    pub fn wants_write(&self) -> bool {
        self.on.as_ref().is_some_and(|(_, c)| c.pending())
    }

    pub fn next_due(&self, now: Instant) -> Option<Duration> {
        self.on.as_ref().and_then(|(s, _)| s.next_due(now))
    }
}

/// A session's line in the log: when it began (UTC), how long, whether it controlled, the helper's ID,
/// how it ended, input dropped for the rate. Nothing of what was on the screen or typed.
pub fn log_line(s: &Session, why: Why, now: Instant, now_unix: u64) -> String {
    let secs = now.saturating_duration_since(s.came).as_secs();
    let _ = now_unix;
    let (d, hms) = (s.came_unix / 86_400, s.came_unix % 86_400);
    let (y, m, day) = civil(d as i64);
    format!(
        "{y:04}-{m:02}-{day:02}T{:02}:{:02}:{:02}Z seconds={secs} control={} helper=\"{}\" end={} dropped={}",
        hms / 3600,
        hms % 3600 / 60,
        hms % 60,
        if s.control { "yes" } else { "no" },
        s.who.replace('"', "'"),
        why.word(),
        s.dropped
    )
}

/// Days since 1970-01-01 to a date (Howard Hinnant's civil_from_days).
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests;
