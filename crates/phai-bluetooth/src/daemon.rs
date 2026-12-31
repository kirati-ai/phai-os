//! `phai-bluetooth serve` without its sockets: the one owner of Bluetooth. [`Core`] restores the
//! adapters and loads the keys at start; [`Hid`] keeps the paired input devices connected; the
//! control socket's clients ask and watch ([`crate::control`]). The socket side (`serve.rs`)
//! only moves bytes: mgmt packets to `core.feed` / from `core.pop_out`, HID's [`crate::hid::Io`],
//! clients' bytes to [`Daemon::client_input`] / from [`Daemon::client`], and [`Daemon::pump`]
//! after each wake. So every request, answer and event line is tested on any machine.

use crate::audio::{self, Audio};
use crate::control::{self, event_line, hid_event_line, quote, Client, Refused, Req};
use crate::core::{Core, Error, Event, Options};
use crate::hid::{Hid, HidEvent, Mgmt};
use crate::kind::Group;
use crate::mgmt::INDEX_NONE;
use crate::rfkill::Blocked;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// The most log lines kept for the socket side to print.
pub const MAX_LOG: usize = 256;

pub struct Daemon {
    pub core: Core,
    pub hid: Hid,
    pub audio: Audio,
    clients: BTreeMap<u32, Client>,
    next_client: u32,
    /// Who asked for a scan, on which adapter: the scan runs while anyone still wants it, and
    /// stops when the last of them says off or goes away.
    scanners: BTreeSet<(u32, u16)>,
    log: VecDeque<String>,
}

fn word(b: bool) -> &'static str {
    if b {
        "yes"
    } else {
        "no"
    }
}

fn refuse(e: Error) -> Refused {
    let code = match &e {
        Error::NoBluetooth => "no-bluetooth",
        Error::NoAdapter(_) => "no-adapter",
        Error::UnknownDevice(_) => "unknown-device",
        Error::NotAsked(_) => "not-asked",
        Error::Blocked(Blocked::Hard) => "blocked-hard",
        Error::Blocked(_) => "blocked",
        Error::Invalid(_) => "invalid",
        Error::Status(s) => return Refused("status", format!("0x{:02x} {s}", s.0)),
        Error::Io(_) => "io",
    };
    Refused(code, e.to_string())
}

impl Daemon {
    /// The owner's options: keys loaded and the adapters put back as they were left.
    pub fn options() -> Options {
        Options { restore: true, load_keys: true, ..Options::default() }
    }

    pub fn new(opts: Options, now: u64) -> Daemon {
        let store = opts.store.clone();
        Daemon { core: Core::new(opts, now), hid: Hid::new(store), audio: Audio::new(), clients: BTreeMap::new(), next_client: 1, scanners: BTreeSet::new(), log: VecDeque::new() }
    }

    fn say(&mut self, line: String) {
        if self.log.len() >= MAX_LOG {
            self.log.pop_front();
        }
        self.log.push_back(line);
    }

    /// Lines for the service's log (English).
    pub fn take_log(&mut self) -> Vec<String> {
        self.log.drain(..).collect()
    }

    fn broadcast(&mut self, line: &str) {
        for c in self.clients.values_mut() {
            c.event(line);
        }
    }

    /// After anything came in, or the time asked for: the clock run, the core's events given to
    /// HID and to the watching clients, HID's requests given to the core.
    pub fn pump(&mut self, now: u64) {
        self.core.tick(now);
        let events = self.core.take_events();
        for e in &events {
            self.hid.on_core(e, &self.core, now);
            self.audio.on_core(e, &self.core, now);
            let line = event_line(e);
            if !matches!(e, Event::DeviceFound(..) | Event::DeviceChanged(..) | Event::DeviceGone(..)) {
                self.say(line.clone());
            }
            if let Event::AdapterRemoved(i) = e {
                self.scanners.retain(|s| s.1 != *i);
            }
            self.broadcast(&line);
            if let Event::Paired(i, a) = e {
                if let Some(twin) = self.core.pair_twin(*i, *a, now) {
                    self.say(format!("{a} says it is {twin} too: pairing that one for its sound"));
                }
                // the sound's own is paired: the other face would only be a second name in the list
                for low in self.core.twins_of(*i, *a) {
                    let _ = self.core.forget(*i, low, now);
                }
            }
        }
        self.hid.tick(&self.core, now);
        for m in self.hid.take_mgmt() {
            let r = match m {
                Mgmt::AddDevice(i, a, t, act) => self.core.add_device(i, a, t, act, now),
                Mgmt::RemoveDevice(i, a, t) => self.core.remove_device(i, a, t, now),
            };
            if let Err(e) = r {
                self.say(format!("reconnect list: {e}"));
            }
        }
        self.audio.tick(now);
        let mut events = self.hid.take_events();
        for e in self.audio.take_events() {
            if let HidEvent::Ready(i, a) = e {
                self.core.is_a_speaker(i, a);
            }
            events.push(e);
        }
        for e in events {
            let line = hid_event_line(&e);
            self.say(line.clone());
            self.broadcast(&line);
        }
    }

    /// When [`Daemon::pump`] must run next even if nothing comes.
    pub fn deadline(&self) -> Option<u64> {
        [self.core.next_deadline(), self.hid.next_deadline(), self.audio.next_deadline()].into_iter().flatten().min()
    }

    // ---- clients ----

    /// A new client's id; None when there are MAX_CLIENTS already.
    pub fn client_open(&mut self) -> Option<u32> {
        if self.clients.len() >= control::MAX_CLIENTS {
            return None;
        }
        let id = self.next_client;
        self.next_client = self.next_client.wrapping_add(1).max(1);
        self.clients.insert(id, Client::new());
        Some(id)
    }

    pub fn client(&mut self, id: u32) -> Option<&mut Client> {
        self.clients.get_mut(&id)
    }

    pub fn client_ids(&self) -> Vec<u32> {
        self.clients.keys().copied().collect()
    }

    /// A client gone: a scan it alone wanted stops.
    pub fn client_close(&mut self, id: u32, now: u64) {
        self.clients.remove(&id);
        let mine: Vec<u16> = self.scanners.iter().filter(|s| s.0 == id).map(|s| s.1).collect();
        self.scanners.retain(|s| s.0 != id);
        for i in mine {
            if !self.scanners.iter().any(|s| s.1 == i) {
                let _ = self.core.scan(i, false, now);
            }
        }
    }

    /// Bytes from a client: each whole line answered.
    pub fn client_input(&mut self, id: u32, bytes: &[u8], now: u64) {
        let Some(c) = self.clients.get_mut(&id) else { return };
        let lines = c.feed(bytes);
        for l in lines {
            if self.clients.get(&id).is_none_or(|c| c.closing) {
                return;
            }
            let answer = match l {
                Ok(text) => self.request(id, &text, now),
                Err(Refused(code, text)) => vec![format!("error {code} {text}")],
            };
            if let Some(c) = self.clients.get_mut(&id) {
                c.answer(&answer);
            }
        }
    }

    fn index(&self, a: Option<u16>) -> Result<u16, Refused> {
        match a {
            Some(i) if self.core.adapter(i).is_some() => Ok(i),
            Some(i) => Err(refuse(Error::NoAdapter(i))),
            None => self.core.default_adapter().ok_or_else(|| refuse(Error::NoAdapter(INDEX_NONE))),
        }
    }

    /// One request's answer: data lines, then `ok` or `error CODE TEXT`.
    pub fn request(&mut self, id: u32, line: &str, now: u64) -> Vec<String> {
        match self.run(id, line, now) {
            Ok(mut v) => {
                v.push("ok".into());
                v
            }
            Err(Refused(code, text)) => vec![format!("error {code} {text}")],
        }
    }

    fn run(&mut self, id: u32, line: &str, now: u64) -> Result<Vec<String>, Refused> {
        let req = control::parse(line)?;
        let mut out = vec![];
        match req {
            Req::List => {
                for a in self.core.adapters() {
                    let blocked = match self.core.blocked(a.index) {
                        Blocked::No => "no",
                        Blocked::Soft => "soft",
                        Blocked::Hard => "hard",
                    };
                    out.push(format!(
                        "adapter hci{} {} power={} scan={} visible={} connectable={} rfkill={} version={} {}",
                        a.index,
                        a.address,
                        if a.powered() { "on" } else { "off" },
                        if a.scanning { "on" } else { "off" },
                        if a.discoverable() { "on" } else { "off" },
                        if a.connectable() { "on" } else { "off" },
                        blocked,
                        a.version_name(),
                        quote(&a.name)
                    ));
                }
            }
            Req::Devices(a) => {
                let i = self.index(a)?;
                let all = self.core.devices(i);
                for d in all.iter().filter(|d| !audio::is_twin(d, &all)) {
                    let input = self.hid.state(i, d.address).or_else(|| self.audio.state(i, d.address)).map_or("-", |s| s.word());
                    let battery = self.hid.battery(i, d.address).map_or("-".into(), |b| b.to_string());
                    out.push(format!(
                        "device hci{i} {} {} {} paired={} saved={} connected={} input={input} battery={battery} rssi={} {}",
                        d.address,
                        d.address_type().word(),
                        d.kind.english().replace(' ', "-"),
                        word(d.paired),
                        word(d.saved),
                        word(d.connected),
                        d.rssi.map_or("-".into(), |r| r.to_string()),
                        quote(&d.label())
                    ));
                }
            }
            Req::Scan(on, a) => {
                let i = self.index(a)?;
                if on {
                    self.core.scan(i, true, now).map_err(refuse)?;
                    self.scanners.insert((id, i));
                } else {
                    self.scanners.remove(&(id, i));
                    // another client still looking keeps the scan going
                    if !self.scanners.iter().any(|s| s.1 == i) {
                        self.core.scan(i, false, now).map_err(refuse)?;
                    }
                }
            }
            Req::Power(on, a) => {
                let i = self.index(a)?;
                self.core.power(i, on, now).map_err(refuse)?;
            }
            Req::Pair(addr, a, t) => {
                let i = self.index(a)?;
                match t {
                    Some(t) => self.core.pair_as(i, addr, t, now),
                    None => self.core.pair(i, addr, now),
                }
                .map_err(refuse)?;
            }
            Req::Forget(addr, a) => {
                let i = self.index(a)?;
                self.core.forget(i, addr, now).map_err(refuse)?;
            }
            Req::Connect(addr, a) => {
                let i = self.index(a)?;
                // a headset may be both: its buttons an input device, its sound a speaker
                match self.audio.connect(i, addr, &self.core, now) {
                    Ok(()) => {
                        let _ = self.hid.connect(i, addr, &self.core, now);
                    }
                    Err(e) => self.hid.connect(i, addr, &self.core, now).map_err(|_| match self.core.device(i, addr) {
                        Some(d) if d.paired && d.kind.group() == Group::Audio => Refused("low-energy", "paired by Low Energy, which carries no music: forget it, and pair it again in pairing mode".into()),
                        _ => Refused("not-input", e.to_string()),
                    })?,
                }
            }
            Req::Disconnect(addr, a) => {
                let i = self.index(a)?;
                self.core.disconnect(i, addr, now).map_err(refuse)?;
            }
            Req::Confirm(addr, yes) => self.answer_ask(addr, |c, i| c.confirm(i, addr, yes, now))?,
            Req::Passkey(addr, k) => self.answer_ask(addr, |c, i| c.passkey(i, addr, k, now))?,
            Req::Pin(addr, p) => self.answer_ask(addr, |c, i| c.pin(i, addr, p.as_deref(), now))?,
            Req::Watch(on) => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.watch = on;
                    c.dropped = 0;
                }
            }
            Req::Help => out.push(format!("help {}", control::HELP)),
            Req::Quit => {
                if let Some(c) = self.clients.get_mut(&id) {
                    c.closing = true;
                }
            }
        }
        Ok(out)
    }

    /// An answer to a pairing question, on whichever adapter asked it.
    fn answer_ask(&mut self, addr: crate::Address, f: impl Fn(&mut Core, u16) -> Result<(), Error>) -> Result<(), Refused> {
        let adapters: Vec<u16> = self.core.adapters().iter().map(|a| a.index).collect();
        for i in adapters {
            match f(&mut self.core, i) {
                Err(Error::NotAsked(_)) => continue,
                r => return r.map_err(refuse),
            }
        }
        Err(refuse(Error::NotAsked(addr)))
    }
}
