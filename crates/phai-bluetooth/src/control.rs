//! The owner's local control socket's protocol (/run/phai-bluetooth.sock, root only): lines of
//! UTF-8 text ending in "\n", one request per line, each answered by zero or more data lines and
//! then exactly one `ok` or `error CODE TEXT`; a client that asked `watch on` also gets `event
//! ...` lines, never in the middle of an answer. Words are English and codes are numbers, so a
//! settings page (phai-display) shows its own Thai: [`crate::Status::thai`],
//! [`crate::mgmt::Reason::thai`], [`crate::Request::thai`], [`crate::hid::InputState::thai`].
//! Written down in desktop/docs/bluetooth.md. This module is the protocol without the socket:
//! requests parsed, lines made, and a client's bounded buffers.

use crate::core::{Action, Event};
use crate::hid::HidEvent;
use crate::{Address, AddressType, Request as Ask};
use std::collections::VecDeque;

/// The longest request line; a longer one is refused whole.
pub const MAX_LINE: usize = 1024;
/// The most bytes waiting for a client to read; past it events are dropped (and counted), and
/// a client whose answers do not fit is closed.
pub const MAX_OUT: usize = 256 * 1024;
/// Room kept for answers when events fill a client's buffer.
pub const ANSWER_ROOM: usize = 32 * 1024;
/// The most clients at once.
pub const MAX_CLIENTS: usize = 16;

/// A request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Req {
    List,
    Devices(Option<u16>),
    Scan(bool, Option<u16>),
    Power(bool, Option<u16>),
    Pair(Address, Option<u16>, Option<AddressType>),
    Forget(Address, Option<u16>),
    Connect(Address, Option<u16>),
    Disconnect(Address, Option<u16>),
    Confirm(Address, bool),
    Passkey(Address, Option<u32>),
    Pin(Address, Option<String>),
    Watch(bool),
    Help,
    Quit,
}

/// Why a line is not a request (the `error` line's code and text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub &'static str, pub String);

pub const HELP: &str = "list | devices [hciN] | scan on|off [hciN] | power on|off [hciN] | pair ADDR [hciN] [bredr|le-public|le-random] | forget ADDR [hciN] | connect ADDR [hciN] | disconnect ADDR [hciN] | confirm ADDR yes|no | passkey ADDR NUMBER|no | pin ADDR PIN|no | watch on|off | help | quit";

fn usage() -> Refused {
    Refused("usage", HELP.into())
}

/// A request line read (without its "\n"; a "\r" before it is allowed). Words are split on
/// spaces; an adapter is named `hciN` anywhere after the command word.
pub fn parse(line: &str) -> Result<Req, Refused> {
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.chars().any(|c| c.is_control()) {
        return Err(Refused("invalid", "control characters in the request".into()));
    }
    let mut words: Vec<&str> = line.split(' ').filter(|w| !w.is_empty()).collect();
    if words.len() > 8 {
        return Err(usage());
    }
    let mut adapter = None;
    if let Some(i) = words.iter().skip(1).position(|w| w.starts_with("hci")) {
        let w = words.remove(i + 1);
        adapter = Some(w[3..].parse::<u16>().map_err(|_| Refused("invalid", format!("{w}: not an adapter (hci0, hci1...)")))?);
    }
    let addr = |w: Option<&&str>| -> Result<Address, Refused> {
        let w = w.ok_or_else(usage)?;
        Address::parse(w).ok_or_else(|| Refused("invalid", format!("{w}: not an address (AA:BB:CC:DD:EE:FF)")))
    };
    let on_off = |w: Option<&&str>| match w.copied() {
        Some("on") => Ok(true),
        Some("off") => Ok(false),
        _ => Err(usage()),
    };
    let n = words.len();
    let r = match words.first().copied().unwrap_or("") {
        "list" if n == 1 => Req::List,
        "devices" if n == 1 => Req::Devices(adapter),
        "scan" if n == 2 => Req::Scan(on_off(words.get(1))?, adapter),
        "power" if n == 2 => Req::Power(on_off(words.get(1))?, adapter),
        "pair" if n == 2 || n == 3 => {
            let t = match words.get(2) {
                Some(w) => Some(AddressType::from_word(w).ok_or_else(usage)?),
                None => None,
            };
            Req::Pair(addr(words.get(1))?, adapter, t)
        }
        "forget" if n == 2 => Req::Forget(addr(words.get(1))?, adapter),
        "connect" if n == 2 => Req::Connect(addr(words.get(1))?, adapter),
        "disconnect" if n == 2 => Req::Disconnect(addr(words.get(1))?, adapter),
        "confirm" if n == 3 => Req::Confirm(
            addr(words.get(1))?,
            match words[2] {
                "yes" => true,
                "no" => false,
                _ => return Err(usage()),
            },
        ),
        "passkey" if n == 3 => Req::Passkey(
            addr(words.get(1))?,
            match words[2] {
                "no" => None,
                w if w.len() <= 6 && w.bytes().all(|b| b.is_ascii_digit()) => Some(w.parse().map_err(|_| usage())?),
                _ => return Err(Refused("invalid", "a passkey is up to six digits".into())),
            },
        ),
        "pin" if n == 3 => Req::Pin(
            addr(words.get(1))?,
            match words[2] {
                "no" => None,
                w if (1..=16).contains(&w.len()) && w.is_ascii() => Some(w.to_string()),
                _ => return Err(Refused("invalid", "a PIN is 1 to 16 characters".into())),
            },
        ),
        "watch" if n == 2 => Req::Watch(on_off(words.get(1))?),
        "help" if n == 1 => Req::Help,
        "quit" if n == 1 => Req::Quit,
        _ => return Err(usage()),
    };
    Ok(r)
}

/// A string in double quotes, `"` and `\` escaped, control characters dropped: one line always.
pub fn quote(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if c.is_control() => {}
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// An `event` line's words for a pairing question.
fn ask_words(r: &Ask) -> String {
    match r {
        Ask::Confirm { just_works: true, .. } => "confirm-just-works".into(),
        Ask::Confirm { passkey, .. } => format!("confirm {passkey:06}"),
        Ask::Passkey { .. } => "passkey".into(),
        Ask::Pin { secure: true, .. } => "pin-secure".into(),
        Ask::Pin { .. } => "pin".into(),
        Ask::ShowPasskey { passkey, entered, .. } => format!("show-passkey {passkey:06} {entered}"),
    }
}

fn action_word(a: Action) -> &'static str {
    match a {
        Action::Setup => "setup",
        Action::Power => "power",
        Action::Discoverable => "discoverable",
        Action::Connectable => "connectable",
        Action::Bondable => "bondable",
        Action::Name => "name",
        Action::Class => "class",
        Action::Scan => "scan",
        Action::Pair => "pair",
        Action::Disconnect => "disconnect",
        Action::Forget => "forget",
        Action::LoadKeys => "load-keys",
        Action::Reply => "reply",
        Action::Reconnect => "reconnect",
    }
}

/// A core event as an `event` line.
pub fn event_line(e: &Event) -> String {
    let h = |i: &u16| if *i == crate::mgmt::INDEX_NONE { "-".to_string() } else { format!("hci{i}") };
    match e {
        Event::AdapterAdded(i) => format!("event adapter-added {}", h(i)),
        Event::AdapterRemoved(i) => format!("event adapter-removed {}", h(i)),
        Event::AdapterChanged(i) => format!("event adapter-changed {}", h(i)),
        Event::Scanning(i, on) => format!("event scanning {} {}", h(i), if *on { "on" } else { "off" }),
        Event::DeviceFound(i, a) => format!("event device-found {} {a}", h(i)),
        Event::DeviceChanged(i, a) => format!("event device-changed {} {a}", h(i)),
        Event::DeviceGone(i, a) => format!("event device-gone {} {a}", h(i)),
        Event::Connected(i, a) => format!("event connected {} {a}", h(i)),
        Event::Disconnected(i, a, r) => format!("event disconnected {} {a} {}", h(i), r.0),
        Event::ConnectFailed(i, a, s) => format!("event connect-failed {} {a} 0x{:02x}", h(i), s.0),
        Event::Request(i, r) => format!("event request {} {} {}", h(i), r.address(), ask_words(r)),
        Event::RequestClosed(i, a) => format!("event request-closed {} {a}", h(i)),
        Event::Paired(i, a) => format!("event paired {} {a}", h(i)),
        Event::PairFailed(i, a, s) => format!("event pair-failed {} {a} 0x{:02x}", h(i), s.0),
        Event::Forgotten(i, a) => format!("event forgotten {} {a}", h(i)),
        Event::Failed(i, act, s) => format!("event failed {} {} 0x{:02x}", h(i), action_word(*act), s.0),
        Event::KeysNotSaved(i, a, why) => format!("event keys-not-saved {} {a} {}", h(i), quote(why)),
        Event::ControllerError(i, c) => format!("event controller-error {} 0x{c:02x}", h(i)),
    }
}

/// An input device's event as an `event` line.
pub fn hid_event_line(e: &HidEvent) -> String {
    match e {
        HidEvent::Ready(i, a) => format!("event input-ready hci{i} {a}"),
        HidEvent::Down(i, a) => format!("event input-down hci{i} {a}"),
        HidEvent::Failed(i, a, why) => format!("event input-failed hci{i} {a} {}", quote(why)),
        HidEvent::PairingLost(i, a) => format!("event pairing-lost hci{i} {a}"),
        HidEvent::Battery(i, a, p) => format!("event battery hci{i} {a} {p}"),
    }
}

/// One client's buffers: what it sent and has not ended with "\n" yet (at most MAX_LINE), and
/// what waits to be written to it (at most MAX_OUT).
#[derive(Debug, Default)]
pub struct Client {
    inbuf: Vec<u8>,
    /// A line too long is being passed over until its end.
    skipping: bool,
    out: VecDeque<u8>,
    pub watch: bool,
    /// Events dropped since the client last had room.
    pub dropped: u64,
    /// To be closed once what waits is written (it said quit, or did not read its answers).
    pub closing: bool,
}

/// A line from a client: a request's text, or why it is not one.
pub type Line = Result<String, Refused>;

impl Client {
    pub fn new() -> Client {
        Client::default()
    }

    /// Bytes read; the whole lines among them.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Line> {
        let mut lines = vec![];
        for &b in bytes {
            if b == b'\n' {
                if self.skipping {
                    self.skipping = false;
                    lines.push(Err(Refused("line-too-long", format!("a request is at most {MAX_LINE} bytes"))));
                } else {
                    let l = std::mem::take(&mut self.inbuf);
                    lines.push(String::from_utf8(l).map_err(|_| Refused("not-utf8", "the request is not UTF-8".into())));
                }
            } else if !self.skipping {
                if self.inbuf.len() >= MAX_LINE {
                    self.inbuf.clear();
                    self.skipping = true;
                } else {
                    self.inbuf.push(b);
                }
            }
        }
        lines
    }

    fn put(&mut self, line: &str) {
        self.out.extend(line.as_bytes());
        self.out.push_back(b'\n');
    }

    /// An answer's lines (one request's, whole). One that does not fit closes the client: it
    /// asks without reading.
    pub fn answer(&mut self, lines: &[String]) {
        let n: usize = lines.iter().map(|l| l.len() + 1).sum();
        if self.out.len() + n > MAX_OUT {
            self.closing = true;
            self.out.clear();
            return;
        }
        for l in lines {
            self.put(l);
        }
    }

    /// An event line, when the client watches. Kept out of the last ANSWER_ROOM bytes; dropped
    /// events are counted and said with `event overflow N` when there is room again.
    pub fn event(&mut self, line: &str) {
        if !self.watch || self.closing {
            return;
        }
        let limit = MAX_OUT - ANSWER_ROOM;
        if self.dropped > 0 {
            let note = format!("event overflow {}", self.dropped);
            if self.out.len() + note.len() + line.len() + 2 > limit {
                self.dropped += 1;
                return;
            }
            self.put(&note);
            self.dropped = 0;
        }
        if self.out.len() + line.len() + 1 > limit {
            self.dropped += 1;
            return;
        }
        self.put(line);
    }

    /// What waits to be written (the first part; call again after [`Client::consume`]).
    pub fn pending(&self) -> &[u8] {
        self.out.as_slices().0
    }

    pub fn consume(&mut self, n: usize) {
        self.out.drain(..n.min(self.out.len()));
    }

    pub fn waiting(&self) -> usize {
        self.out.len()
    }

    /// Done: closing and nothing left to write.
    pub fn done(&self) -> bool {
        self.closing && self.out.is_empty()
    }
}
