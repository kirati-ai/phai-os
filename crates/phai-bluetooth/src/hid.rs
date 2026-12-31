//! Paired keyboards, mice and game controllers made to work, after pairing and after every
//! restart, without sockets: what [`crate::Core`] tells ([`Hid::on_core`]) and what the sockets
//! say ([`Hid::link_up`], [`Hid::link_data`], [`Hid::link_closed`], [`Hid::accepted`],
//! [`Hid::hidp_done`], [`Hid::uhid_event`]) come in; what to do goes out as [`Io`] (open, send,
//! close a channel; give two to the kernel's HIDP; create, feed or destroy a uhid device) and
//! [`Mgmt`] (the kernel's list of devices that may connect or are connected to when seen).
//!
//! - Classic (BR/EDR, the HID Profile): the device's HID record read by SDP (its report
//!   descriptor, kept in `<store>/<adapter>/<device>.hid` so a device that comes back needs no
//!   SDP), its control and interrupt channels opened (or taken when the device opens them), both
//!   given to the kernel with HIDPCONNADD; the kernel then makes the input device.
//! - LE (HID over GATT): when the kernel connects to it (mgmt Add Device, action 2), the ATT
//!   channel opened and [`crate::hogp::Hogp`] run over it; each HID service becomes a uhid device.
//!
//! What may go wrong is handled here: a device off or away (a failed attempt waits longer each
//! time, to 5 minutes, and a classic device that reconnects by itself is not paged again), a
//! device that connects and drops over and over (counted as failures; LE's auto-connection taken
//! from the kernel for the wait), a descriptor too large or that does not read (refused), a
//! device that forgot its pairing (said, not retried), an adapter gone or off mid-connection
//! (everything of it closed), keys held when an LE link drops (released), and every table
//! bounded.

use crate::core::{Core, Event as CoreEvent};
use crate::hogp::{Hogp, HogpEvent};
use crate::keys::{clean_name, write_private};
use crate::kind::Group;
use crate::mgmt::Status;
use crate::sdp::{self, HidRecord, Query, Step};
use crate::{hidp, uhid, Address, AddressType, Device};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;

pub type LinkId = u32;
pub type UhidId = u32;

/// The most input devices looked after at once.
pub const MAX_DEVICES: usize = 32;
/// An L2CAP channel's connection (paging, the link's security) may take this long.
pub const CONNECT_TIMEOUT: u64 = 20_000;
/// The SDP queries, both together.
pub const SDP_TIMEOUT: u64 = 15_000;
/// After a device opened its control channel, how long its interrupt channel may take.
pub const INCOMING_WAIT: u64 = 10_000;
/// HID over GATT's whole setup (each request has ATT's 30 s besides).
pub const LE_SETUP_TIMEOUT: u64 = 60_000;
/// HIDPCONNADD's answer (the kernel's own call; only a stuck kernel takes long).
pub const ADD_TIMEOUT: u64 = 10_000;
/// A session shorter than this counts as a failure (a device dropping over and over).
pub const SHORT_SESSION: u64 = 10_000;
/// A session this long clears the failures counted.
pub const STABLE_SESSION: u64 = 30_000;
/// The longest wait between attempts.
pub const BACKOFF_MAX: u64 = 300_000;
/// LE failures in a row before the kernel's auto-connection is taken away for a while.
pub const LE_PAUSE_AFTER: u32 = 3;
/// Classic sessions that fail in a row before the device's own connections are refused for a while.
pub const INCOMING_PAUSE_AFTER: u32 = 5;
/// How long an LE device's input devices stay after its link drops, for it to come back to.
pub const UHID_LINGER: u64 = 30_000;
/// The most events kept for an owner that does not take them.
pub const MAX_EVENTS: usize = 1024;
/// The largest `.hid` file read back.
pub const MAX_CACHE_FILE: u64 = 64 * 1024;

/// The wait after `failures` failures in a row: 2 s, 4 s, 8 s ... 5 minutes.
pub fn backoff(failures: u32) -> u64 {
    (1000u64 << failures.min(9)).min(BACKOFF_MAX)
}

/// The kinds of channel this module opens or takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkKind {
    Sdp,
    Control,
    Interrupt,
    Att,
}

impl LinkKind {
    pub fn psm(self) -> u16 {
        match self {
            LinkKind::Sdp => sdp::PSM,
            LinkKind::Control => hidp::PSM_CONTROL,
            LinkKind::Interrupt => hidp::PSM_INTERRUPT,
            LinkKind::Att => 0,
        }
    }

    pub fn cid(self) -> u16 {
        if self == LinkKind::Att {
            crate::att::CID
        } else {
            0
        }
    }

    /// Whether this side reads it (HIDP's channels are the kernel's to read once given).
    pub fn reads(self) -> bool {
        matches!(self, LinkKind::Sdp | LinkKind::Att)
    }

    /// The security asked before it opens: HID's channels and ATT encrypted with the pairing's
    /// key; SDP open (it is how a device is learned before anything).
    pub fn security(self) -> u8 {
        if self == LinkKind::Sdp {
            hidp::BT_SECURITY_LOW
        } else {
            hidp::BT_SECURITY_MEDIUM
        }
    }
}

/// What the socket side is to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Io {
    /// Open a channel from the adapter `local` (its type: BR/EDR for classic, LE public else).
    Connect { link: LinkId, local: Address, peer: Address, peer_type: AddressType, kind: LinkKind },
    Send { link: LinkId, data: Vec<u8> },
    Close { link: LinkId },
    /// Raise the link's security (BT_SECURITY on the ATT socket: medium, or high when the
    /// device asks for an authenticated key).
    Elevate { link: LinkId, level: u8 },
    /// HIDPCONNADD with these two channels' sockets put in `req`; answer with [`Hid::hidp_done`].
    /// After it the two are only watched for their end.
    HidpAdd { ctrl: LinkId, intr: LinkId, req: hidp::ConnAdd },
    /// Open /dev/uhid and write this UHID_CREATE2; answer trouble with [`Hid::uhid_failed`].
    UhidCreate { uhid: UhidId, event: Vec<u8> },
    UhidWrite { uhid: UhidId, event: Vec<u8> },
    /// Write UHID_DESTROY and close it.
    UhidDestroy { uhid: UhidId },
}

/// What is asked of the kernel's mgmt (for [`Core::add_device`] and [`Core::remove_device`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mgmt {
    /// Action 1: may connect to this computer (classic); 2: connected to when seen (LE).
    AddDevice(u16, Address, AddressType, u8),
    RemoveDevice(u16, Address, AddressType),
}

/// What happened to an input device, for the owner's log and a settings page.
#[derive(Debug, Clone, PartialEq)]
pub enum HidEvent {
    /// Its keys and buttons reach the computer.
    Ready(u16, Address),
    /// No longer (off, away, or turned off here).
    Down(u16, Address),
    /// An attempt failed, and why (English, for the log).
    Failed(u16, Address, String),
    /// The device refused this computer's keys: it was unpaired on the device. Pair it again.
    PairingLost(u16, Address),
    /// Its battery, in percent.
    Battery(u16, Address, u8),
}

/// An input device's state, for a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputState {
    Off,
    Connecting,
    Ready,
    /// Failing over and over: waiting before the next attempt.
    Waiting,
    /// It forgot the pairing: pair again.
    Lost,
}

impl InputState {
    pub fn word(self) -> &'static str {
        match self {
            InputState::Off => "off",
            InputState::Connecting => "connecting",
            InputState::Ready => "ready",
            InputState::Waiting => "waiting",
            InputState::Lost => "lost",
        }
    }

    pub fn thai(self) -> &'static str {
        match self {
            InputState::Off => "ไม่ได้เชื่อมต่อ",
            InputState::Connecting => "กำลังเชื่อมต่อ",
            InputState::Ready => "พร้อมใช้",
            InputState::Waiting => "เชื่อมต่อไม่สำเร็จหลายครั้ง รอสักครู่แล้วจะลองใหม่",
            InputState::Lost => "อุปกรณ์ลืมการจับคู่แล้ว นำออกแล้วจับคู่ใหม่",
        }
    }
}

/// What is kept of an input device beside its keys: how it connects and, for classic, its HID
/// record and Device ID, so it works when it comes back without asking SDP again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HidCache {
    pub transport: AddressType,
    pub name: Option<String>,
    pub record: Option<HidRecord>,
    pub pnp: Option<sdp::Pnp>,
}

fn yes(b: bool) -> &'static str {
    if b {
        "yes"
    } else {
        "no"
    }
}

impl HidCache {
    pub fn new(transport: AddressType) -> HidCache {
        HidCache { transport, name: None, record: None, pnp: None }
    }

    pub fn to_text(&self) -> String {
        let mut s = String::from("# Phai Bluetooth: a paired input device (phai-bluetooth)\n");
        s += &format!("transport = {}\n", self.transport.word());
        if let Some(n) = &self.name {
            s += &format!("name = {}\n", clean_name(n));
        }
        if let Some(r) = &self.record {
            s += &format!("parser = 0x{:04x}\nsubclass = 0x{:02x}\ncountry = {}\n", r.parser, r.subclass, r.country);
            s += &format!("virtual_cable = {}\nreconnect_initiate = {}\nnormally_connectable = {}\nboot_device = {}\n", yes(r.virtual_cable), yes(r.reconnect_initiate), yes(r.normally_connectable), yes(r.boot_device));
            if let Some(n) = &r.name {
                s += &format!("service_name = {}\n", clean_name(n));
            }
            s += "descriptor = ";
            s.extend(r.descriptor.iter().map(|b| format!("{b:02x}")));
            s += "\n";
        }
        if let Some(p) = &self.pnp {
            s += &format!("pnp = {} 0x{:04x} 0x{:04x} 0x{:04x}\n", p.source, p.vendor, p.product, p.version);
        }
        s
    }

    /// Read back; None without a transport. A descriptor that is not hex, is empty or is larger
    /// than the kernel takes leaves the record out (SDP is asked again).
    pub fn from_text(text: &str) -> Option<HidCache> {
        let mut c: Option<HidCache> = None;
        let mut r = HidRecord { parser: 0x0111, reconnect_initiate: true, ..Default::default() };
        let mut have_rd = false;
        let mut name = None;
        let mut pnp = None;
        let num = |v: &str| match v.strip_prefix("0x") {
            Some(h) => u32::from_str_radix(h, 16).ok(),
            None => v.parse().ok(),
        };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "transport" => c = AddressType::from_word(v).map(HidCache::new),
                // a name that is nothing once cleaned (control characters only) is no name
                "name" if !v.is_empty() => name = Some(clean_name(v)).filter(|n| !n.is_empty()),
                "parser" => r.parser = num(v).unwrap_or(0x0111) as u16,
                "subclass" => r.subclass = num(v).unwrap_or(0) as u8,
                "country" => r.country = num(v).unwrap_or(0) as u8,
                "virtual_cable" => r.virtual_cable = v == "yes",
                "reconnect_initiate" => r.reconnect_initiate = v != "no",
                "normally_connectable" => r.normally_connectable = v == "yes",
                "boot_device" => r.boot_device = v == "yes",
                "service_name" if !v.is_empty() => r.name = Some(clean_name(v)).filter(|n| !n.is_empty()),
                "descriptor" => {
                    if v.len() % 2 == 0 && v.len() <= 2 * uhid::DESCRIPTOR_MAX && v.is_ascii() {
                        let b: Option<Vec<u8>> = (0..v.len()).step_by(2).map(|i| u8::from_str_radix(&v[i..i + 2], 16).ok()).collect();
                        if let Some(b) = b.filter(|b| uhid::check_descriptor(b).is_ok()) {
                            r.descriptor = b;
                            have_rd = true;
                        }
                    }
                }
                "pnp" => {
                    let f: Vec<u32> = v.split_whitespace().filter_map(num).collect();
                    if let [s, ve, p, ver] = f[..] {
                        pnp = Some(sdp::Pnp { source: s as u16, vendor: ve as u16, product: p as u16, version: ver as u16 });
                    }
                }
                _ => {}
            }
        }
        let mut c = c?;
        c.name = name;
        c.pnp = pnp;
        c.record = have_rd.then_some(r);
        Some(c)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SdpStage {
    Hid,
    Pnp,
}

enum State {
    Idle,
    Sdp { link: LinkId, up: bool, query: Query, stage: SdpStage, record: Option<HidRecord>, hold: Option<(LinkId, LinkId)>, until: u64 },
    /// Our control channel on its way.
    Control { link: LinkId, until: u64 },
    /// The control channel open; the interrupt one ours on its way (Some) or the device's
    /// awaited (None).
    Interrupt { ctrl: LinkId, link: Option<LinkId>, until: u64 },
    Adding { ctrl: LinkId, intr: LinkId, until: u64 },
    Active { ctrl: LinkId, intr: LinkId },
    /// The ATT channel; `hogp` once it is open.
    Le { link: LinkId, hogp: Option<Hogp>, until: u64 },
}

impl State {
    fn links(&self) -> Vec<LinkId> {
        match self {
            State::Idle => vec![],
            State::Sdp { link, hold, .. } => std::iter::once(*link).chain(hold.iter().flat_map(|h| [h.0, h.1])).collect(),
            State::Control { link, .. } => vec![*link],
            State::Interrupt { ctrl, link, .. } => std::iter::once(*ctrl).chain(*link).collect(),
            State::Adding { ctrl, intr, .. } | State::Active { ctrl, intr } => vec![*ctrl, *intr],
            State::Le { link, .. } => vec![*link],
        }
    }

    fn ready(&self) -> bool {
        matches!(self, State::Active { .. }) || matches!(self, State::Le { hogp: Some(h), .. } if h.ready())
    }

    fn until(&self) -> Option<u64> {
        match self {
            State::Sdp { until, .. } | State::Control { until, .. } | State::Interrupt { until, .. } | State::Adding { until, .. } => Some(*until),
            State::Le { until, hogp, .. } if !hogp.as_ref().is_some_and(|h| h.ready()) => Some(*until),
            _ => None,
        }
    }
}

struct UhidDev {
    id: UhidId,
    svc: usize,
    map: Vec<u8>,
    /// UHID_START's flags (which report types the kernel numbers).
    flags: Option<u64>,
    numbered: bool,
    /// Each report ID's last length, to release what is held when the link drops.
    last: BTreeMap<u8, usize>,
    linger_until: Option<u64>,
}

struct Dev {
    index: u16,
    addr: Address,
    transport: AddressType,
    name: String,
    state: State,
    failures: u32,
    retry_at: u64,
    paused: bool,
    lost: bool,
    ready_since: Option<u64>,
    cache: HidCache,
    uhids: Vec<UhidDev>,
    battery: Option<u8>,
    /// A classic device whose class nobody told (its link was up before it was looked for): asked by SDP whether it is an
    /// input device, and dropped when it is not. Some(true): it has been asked.
    guess: Option<bool>,
}

impl Dev {
    fn classic(&self) -> bool {
        self.transport == AddressType::BrEdr
    }

    /// A classic device that does not reconnect by itself: this side pages it.
    fn host_reconnects(&self) -> bool {
        self.cache.record.as_ref().is_some_and(|r| !r.reconnect_initiate)
    }
}

type Key = (u16, Address);

/// Whether a paired device is one this module looks after.
pub fn is_input(d: &Device) -> bool {
    d.kind.group() == Group::Input || d.uuids.contains(&sdp::HID_SERVICE) || d.uuids.contains(&crate::att::uuid::HID)
}

pub struct Hid {
    store: Option<PathBuf>,
    devs: BTreeMap<Key, Dev>,
    links: HashMap<LinkId, (Key, LinkKind)>,
    uhid_owner: HashMap<UhidId, Key>,
    adapters: BTreeMap<u16, (Address, bool)>,
    next_link: LinkId,
    next_uhid: UhidId,
    next_tid: u16,
    io: VecDeque<Io>,
    mgmt: Vec<Mgmt>,
    events: VecDeque<HidEvent>,
}

impl Hid {
    /// `store`: where keys are kept (the `.hid` files go beside them); None keeps nothing.
    pub fn new(store: Option<PathBuf>) -> Hid {
        Hid {
            store,
            devs: BTreeMap::new(),
            links: HashMap::new(),
            uhid_owner: HashMap::new(),
            adapters: BTreeMap::new(),
            next_link: 1,
            next_uhid: 1,
            next_tid: 1,
            io: VecDeque::new(),
            mgmt: vec![],
            events: VecDeque::new(),
        }
    }

    pub fn pop_io(&mut self) -> Option<Io> {
        self.io.pop_front()
    }

    pub fn take_mgmt(&mut self) -> Vec<Mgmt> {
        std::mem::take(&mut self.mgmt)
    }

    pub fn take_events(&mut self) -> Vec<HidEvent> {
        self.events.drain(..).collect()
    }

    /// The input devices looked after (adapter, address).
    pub fn devices(&self) -> Vec<(u16, Address)> {
        self.devs.keys().copied().collect()
    }

    pub fn state(&self, index: u16, a: Address) -> Option<InputState> {
        let d = self.devs.get(&(index, a))?;
        Some(if d.lost {
            InputState::Lost
        } else if d.state.ready() {
            InputState::Ready
        } else if !matches!(d.state, State::Idle) {
            InputState::Connecting
        } else if d.paused || d.retry_at > 0 {
            InputState::Waiting
        } else {
            InputState::Off
        })
    }

    pub fn battery(&self, index: u16, a: Address) -> Option<u8> {
        self.devs.get(&(index, a))?.battery
    }

    /// How many channels are open or opening (for the log; bounded by MAX_DEVICES * 3).
    pub fn link_count(&self) -> usize {
        self.links.len()
    }

    pub fn link_kind(&self, link: LinkId) -> Option<LinkKind> {
        self.links.get(&link).map(|l| l.1)
    }

    fn event(&mut self, e: HidEvent) {
        if self.events.len() >= MAX_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(e);
    }

    fn cache_file(&self, adapter: Address, dev: Address) -> Option<PathBuf> {
        Some(self.store.as_ref()?.join(adapter.file_name()).join(format!("{}.hid", dev.file_name())))
    }

    fn load_cache(&self, adapter: Address, dev: Address) -> Option<HidCache> {
        let p = self.cache_file(adapter, dev)?;
        if std::fs::metadata(&p).ok()?.len() > MAX_CACHE_FILE {
            return None;
        }
        HidCache::from_text(&std::fs::read_to_string(p).ok()?)
    }

    fn save_cache(&mut self, d: &Dev) {
        let Some(adapter) = self.adapters.get(&d.index).map(|a| a.0) else { return };
        let (Some(root), Some(_)) = (self.store.clone(), self.cache_file(adapter, d.addr)) else { return };
        let dir = root.join(adapter.file_name());
        if let Err(e) = write_private(&root, &dir, &format!("{}.hid", d.addr.file_name()), &d.cache.to_text()) {
            self.event(HidEvent::Failed(d.index, d.addr, format!("its input record could not be saved: {e}")));
        }
    }

    fn remove_cache(&self, adapter: Address, dev: Address) {
        if let Some(p) = self.cache_file(adapter, dev) {
            let _ = std::fs::remove_file(p);
        }
    }

    fn new_link(&mut self, key: Key, kind: LinkKind) -> LinkId {
        // ids are never reused while one is open: a late answer for a closed one finds nothing
        loop {
            let id = self.next_link;
            self.next_link = self.next_link.wrapping_add(1).max(1);
            if !self.links.contains_key(&id) {
                self.links.insert(id, (key, kind));
                return id;
            }
        }
    }

    fn open(&mut self, d: &Dev, kind: LinkKind) -> Option<LinkId> {
        let local = self.adapters.get(&d.index)?.0;
        let link = self.new_link((d.index, d.addr), kind);
        self.io.push_back(Io::Connect { link, local, peer: d.addr, peer_type: d.transport, kind });
        Some(link)
    }

    fn close(&mut self, link: LinkId) {
        if self.links.remove(&link).is_some() {
            self.io.push_back(Io::Close { link });
        }
    }

    fn tid(&mut self) -> u16 {
        self.next_tid = self.next_tid.wrapping_add(1);
        self.next_tid
    }

    fn take(&mut self, key: Key) -> Option<Dev> {
        self.devs.remove(&key)
    }

    fn put(&mut self, d: Dev) {
        if d.guess == Some(true) && matches!(d.state, State::Idle) {
            return;
        }
        self.devs.insert((d.index, d.addr), d);
    }

    // ---- what the core says ----

    /// One of the core's events (all of them may be given; the others pass).
    pub fn on_core(&mut self, e: &CoreEvent, core: &Core, now: u64) {
        match e {
            CoreEvent::AdapterAdded(i) | CoreEvent::AdapterChanged(i) => {
                let Some(a) = core.adapter(*i) else { return };
                let was = self.adapters.insert(*i, (a.address, a.powered())).map(|x| x.1);
                if was.is_none() {
                    let paired: Vec<Address> = core.devices(*i).iter().filter(|d| d.paired).map(|d| d.address).collect();
                    for addr in paired {
                        self.register(*i, addr, core, false);
                    }
                }
                if a.powered() && was != Some(true) {
                    let keys: Vec<Key> = self.devs.keys().filter(|k| k.0 == *i).copied().collect();
                    for k in keys {
                        self.kick(k, core, now, false);
                    }
                } else if !a.powered() && was == Some(true) {
                    self.adapter_down(*i, false, now);
                }
            }
            CoreEvent::AdapterRemoved(i) => {
                self.adapter_down(*i, true, now);
                self.devs.retain(|k, _| k.0 != *i);
                self.adapters.remove(i);
            }
            CoreEvent::Paired(i, a) => {
                if !self.register(*i, *a, core, true) {
                    return;
                }
                if let Some(mut d) = self.take((*i, *a)) {
                    d.lost = false;
                    d.failures = 0;
                    d.retry_at = 0;
                    if d.paused && !d.classic() {
                        self.mgmt.push(Mgmt::AddDevice(d.index, d.addr, d.transport, 2));
                    }
                    d.paused = false;
                    self.put(d);
                }
                self.kick((*i, *a), core, now, true);
            }
            CoreEvent::Connected(i, a) => {
                let Some(d) = self.devs.get(&(*i, *a)) else { return };
                if !d.classic() && matches!(d.state, State::Idle) && !d.lost && !d.paused {
                    self.kick((*i, *a), core, now, true);
                }
            }
            CoreEvent::Disconnected(i, a, reason) => {
                let Some(mut d) = self.take((*i, *a)) else { return };
                // 4: the link ended because authentication failed (the device has no key now)
                if reason.0 == 4 {
                    self.lose(&mut d);
                }
                self.end_session(&mut d, "the device disconnected", now);
                self.put(d);
            }
            CoreEvent::PairFailed(i, a, st) => {
                let paired = core.device(*i, *a).is_some_and(|d| d.paired && d.saved);
                if *st == Status::AUTH_FAILED && paired {
                    if let Some(mut d) = self.take((*i, *a)) {
                        let _ = self.end_session(&mut d, "authentication failed", now);
                        self.lose(&mut d);
                        self.put(d);
                    }
                }
            }
            CoreEvent::Forgotten(i, a) => {
                let Some(mut d) = self.take((*i, *a)) else { return };
                let st = std::mem::replace(&mut d.state, State::Idle);
                for l in st.links() {
                    self.close(l);
                }
                for u in std::mem::take(&mut d.uhids) {
                    self.destroy_uhid(u.id);
                }
                self.mgmt.push(Mgmt::RemoveDevice(d.index, d.addr, d.transport));
                if let Some(ad) = self.adapters.get(&d.index).map(|x| x.0) {
                    self.remove_cache(ad, d.addr);
                }
                if st.ready() {
                    self.event(HidEvent::Down(d.index, d.addr));
                }
            }
            _ => {}
        }
    }

    /// A paired device taken in when it is an input device; true when it is (or was already).
    /// `ask`: one just paired, of a class not known, is taken in to be asked.
    fn register(&mut self, index: u16, a: Address, core: &Core, ask: bool) -> bool {
        if self.devs.contains_key(&(index, a)) {
            return true;
        }
        let (Some(dev), Some(ad)) = (core.device(index, a), core.adapter(index)) else { return false };
        let cache = self.load_cache(ad.address, a);
        let known = cache.is_some() || is_input(dev);
        if !known && !(ask && dev.address_type() == AddressType::BrEdr && dev.class.unwrap_or(0) == 0) {
            return false;
        }
        if self.devs.len() >= MAX_DEVICES {
            self.event(HidEvent::Failed(index, a, format!("more than {MAX_DEVICES} input devices: this one is not connected")));
            return false;
        }
        self.adapters.entry(index).or_insert((ad.address, ad.powered()));
        let transport = cache.as_ref().map_or(dev.address_type(), |c| c.transport);
        let mut cache = cache.unwrap_or_else(|| HidCache::new(transport));
        let fresh = cache.name.is_none();
        cache.name = cache.name.or(dev.name.clone().filter(|_| !dev.name_shortened));
        let d = Dev {
            index,
            addr: a,
            transport,
            name: dev.label(),
            state: State::Idle,
            failures: 0,
            retry_at: 0,
            paused: false,
            lost: false,
            ready_since: None,
            cache,
            uhids: vec![],
            battery: None,
            guess: (!known).then_some(false),
        };
        if known {
            self.mgmt.push(Mgmt::AddDevice(index, a, transport, if d.classic() { 1 } else { 2 }));
        }
        if fresh && known {
            self.save_cache(&d);
        }
        self.put(d);
        true
    }

    /// An attempt begun when it may be: classic pages the device (only once for one that
    /// reconnects by itself, unless `asked`); LE opens ATT when the kernel says it is connected.
    fn kick(&mut self, key: Key, core: &Core, now: u64, asked: bool) {
        let Some(mut d) = self.take(key) else { return };
        let powered = self.adapters.get(&key.0).is_some_and(|a| a.1);
        if powered && matches!(d.state, State::Idle) && !d.lost && (asked || d.retry_at <= now) && !(d.paused && !asked) {
            if d.classic() {
                d.state = match d.cache.record {
                    Some(_) => self.open(&d, LinkKind::Control).map_or(State::Idle, |link| State::Control { link, until: now + CONNECT_TIMEOUT }),
                    None => self.start_sdp(&d, None, now),
                };
                d.guess = d.guess.map(|_| true);
            } else if core.device(key.0, key.1).is_some_and(|x| x.connected) {
                if let Some(link) = self.open(&d, LinkKind::Att) {
                    d.state = State::Le { link, hogp: None, until: now + LE_SETUP_TIMEOUT };
                }
            }
        }
        self.put(d);
    }

    fn start_sdp(&mut self, d: &Dev, hold: Option<(LinkId, LinkId)>, now: u64) -> State {
        let Some(link) = self.open(d, LinkKind::Sdp) else {
            if let Some((c, i)) = hold {
                self.close(c);
                self.close(i);
            }
            return State::Idle;
        };
        let tid = self.tid();
        State::Sdp { link, up: false, query: Query::new(tid, sdp::HID_SERVICE, sdp::HID_ATTRS), stage: SdpStage::Hid, record: None, hold, until: now + SDP_TIMEOUT }
    }

    /// Everything of an adapter closed: its channels, and its uhid devices destroyed (`gone`) or
    /// released to linger (turned off).
    fn adapter_down(&mut self, index: u16, gone: bool, now: u64) {
        let keys: Vec<Key> = self.devs.keys().filter(|k| k.0 == index).copied().collect();
        for k in keys {
            let Some(mut d) = self.take(k) else { continue };
            let st = std::mem::replace(&mut d.state, State::Idle);
            for l in st.links() {
                self.close(l);
            }
            if st.ready() {
                self.event(HidEvent::Down(d.index, d.addr));
            }
            d.ready_since = None;
            if gone {
                for u in std::mem::take(&mut d.uhids) {
                    self.destroy_uhid(u.id);
                }
            } else {
                self.release(&mut d, now);
            }
            self.put(d);
        }
        if let Some(a) = self.adapters.get_mut(&index) {
            a.1 = false;
        }
    }

    /// A session (or an attempt) ended: its channels closed, held keys released, the failure
    /// counted when it was one. True when it had been ready.
    fn end_session(&mut self, d: &mut Dev, why: &str, now: u64) -> bool {
        let st = std::mem::replace(&mut d.state, State::Idle);
        if matches!(st, State::Idle) {
            return false;
        }
        for l in st.links() {
            self.close(l);
        }
        let was_ready = st.ready();
        // this side's page that found nobody: the device is off or away, not failing
        let unreachable = matches!(st, State::Control { .. } | State::Sdp { up: false, hold: None, .. });
        if let State::Le { hogp: Some(mut h), .. } = st {
            // the kernel's questions still waiting are answered
            h.close();
            for e in h.take_events() {
                if let HogpEvent::Reply { svc, id, err, data } = e {
                    self.reply(d, svc, id, err, data);
                }
            }
        }
        self.release(d, now);
        if was_ready {
            self.event(HidEvent::Down(d.index, d.addr));
            let lasted = d.ready_since.map_or(0, |s| now.saturating_sub(s));
            d.ready_since = None;
            if lasted < SHORT_SESSION {
                self.failed(d, &format!("{why} after {} ms", lasted), now);
            } else if lasted >= STABLE_SESSION {
                d.failures = 0;
            }
        } else if d.guess.is_some() {
            // no input device, or not to be asked: nothing a person waits for failed
        } else if unreachable {
            self.event(HidEvent::Failed(d.index, d.addr, format!("not reached: {why}")));
            if d.host_reconnects() && !d.lost {
                // only a device that waits to be paged is paged again, ever more slowly
                d.failures = d.failures.saturating_add(1);
                d.retry_at = now + backoff(d.failures);
            }
        } else {
            self.failed(d, why, now);
        }
        was_ready
    }

    /// The device forgot its pairing: said once, and no more attempts. An LE device also leaves
    /// the kernel's auto-connection list (Add Device action 2), or the kernel connects it again
    /// each time it advertises, for ever, and its discovery is held up by it (seen on the VM with
    /// phai-bt-sim, 2026-12-11); pairing it again puts it back (`Paired` with `paused`).
    fn lose(&mut self, d: &mut Dev) {
        if d.lost {
            return;
        }
        d.lost = true;
        d.retry_at = 0;
        self.event(HidEvent::PairingLost(d.index, d.addr));
        if !d.classic() && !d.paused {
            self.mgmt.push(Mgmt::RemoveDevice(d.index, d.addr, d.transport));
            d.paused = true;
        }
    }

    /// A failure counted, and the next attempt put off by the back-off.
    fn failed(&mut self, d: &mut Dev, why: &str, now: u64) {
        d.failures = d.failures.saturating_add(1);
        self.event(HidEvent::Failed(d.index, d.addr, why.to_string()));
        if d.lost {
            return;
        }
        let wait = backoff(d.failures);
        if d.classic() {
            if d.host_reconnects() {
                d.retry_at = now + wait;
            } else if d.failures >= INCOMING_PAUSE_AFTER {
                d.paused = true;
                d.retry_at = now + wait;
            }
        } else if d.failures >= LE_PAUSE_AFTER {
            if !d.paused {
                // the kernel would connect again at once: its auto-connection taken for the wait
                self.mgmt.push(Mgmt::RemoveDevice(d.index, d.addr, d.transport));
            }
            d.paused = true;
            d.retry_at = now + wait;
        }
    }

    // ---- what the sockets say ----

    /// A channel this module asked for is open.
    pub fn link_up(&mut self, link: LinkId, now: u64) {
        let Some(&(key, kind)) = self.links.get(&link) else { return };
        let Some(mut d) = self.take(key) else { return };
        match (&mut d.state, kind) {
            (State::Sdp { link: l, up, query, .. }, LinkKind::Sdp) if *l == link => {
                *up = true;
                let req = query.first();
                self.io.push_back(Io::Send { link, data: req });
            }
            (State::Control { link: l, .. }, LinkKind::Control) if *l == link => {
                let ctrl = *l;
                match self.open(&d, LinkKind::Interrupt) {
                    Some(intr) => d.state = State::Interrupt { ctrl, link: Some(intr), until: now + CONNECT_TIMEOUT },
                    None => {
                        let _ = self.end_session(&mut d, "the adapter went away", now);
                    }
                }
            }
            (State::Interrupt { ctrl, link: Some(l), .. }, LinkKind::Interrupt) if *l == link => {
                let ctrl = *ctrl;
                self.both_open(&mut d, ctrl, link, now);
            }
            (State::Le { link: l, hogp, .. }, LinkKind::Att) if *l == link && hogp.is_none() => {
                *hogp = Some(Hogp::new(now));
                self.drain_hogp(&mut d, now);
            }
            _ => {}
        }
        self.put(d);
    }

    /// A channel failed to open, or ended (by either side, or its socket's error).
    pub fn link_closed(&mut self, link: LinkId, why: &str, now: u64) {
        let Some((key, _)) = self.links.remove(&link) else { return };
        let Some(mut d) = self.take(key) else { return };
        if d.state.links().contains(&link) {
            let _ = self.end_session(&mut d, why, now);
        }
        self.put(d);
    }

    /// Bytes read from a channel this side reads (SDP, ATT).
    pub fn link_data(&mut self, link: LinkId, data: &[u8], now: u64) {
        let Some(&(key, kind)) = self.links.get(&link) else { return };
        let Some(mut d) = self.take(key) else { return };
        match kind {
            LinkKind::Sdp => self.sdp_data(&mut d, link, data, now),
            LinkKind::Att => {
                if let State::Le { link: l, hogp: Some(h), .. } = &mut d.state {
                    if *l == link {
                        h.input(data, now);
                        self.drain_hogp(&mut d, now);
                    }
                }
            }
            _ => {}
        }
        self.put(d);
    }

    fn sdp_data(&mut self, d: &mut Dev, link: LinkId, data: &[u8], now: u64) {
        let State::Sdp { link: l, query, stage, record, hold, .. } = &mut d.state else { return };
        if *l != link {
            return;
        }
        let step = query.answer(data);
        match (step, *stage) {
            (Ok(Step::More(req)), _) => self.io.push_back(Io::Send { link, data: req }),
            (Ok(Step::Done(recs)), SdpStage::Hid) => match sdp::hid_record(&recs) {
                Ok(r) => {
                    *record = Some(r);
                    if d.guess.take().is_some() {
                        self.mgmt.push(Mgmt::AddDevice(d.index, d.addr, d.transport, 1));
                    }
                    *stage = SdpStage::Pnp;
                    let tid = self.tid();
                    *query = Query::new(tid, sdp::PNP_INFORMATION, sdp::PNP_ATTRS);
                    let req = query.first();
                    self.io.push_back(Io::Send { link, data: req });
                }
                Err(e) => {
                    let _ = self.end_session(d, e, now);
                }
            },
            (Err(e), SdpStage::Hid) => {
                let _ = self.end_session(d, &e, now);
            }
            // the Device ID record is optional: without it, vendor and product are 0
            (r, SdpStage::Pnp) => {
                let pnp = match r {
                    Ok(Step::Done(recs)) => sdp::pnp_record(&recs),
                    _ => None,
                };
                let (record, hold) = (record.take(), hold.take());
                self.close(link);
                d.cache.record = record;
                d.cache.pnp = pnp;
                d.state = State::Idle;
                self.save_cache(d);
                match hold {
                    Some((ctrl, intr)) => self.both_open(d, ctrl, intr, now),
                    None => match self.open(d, LinkKind::Control) {
                        Some(link) => d.state = State::Control { link, until: now + CONNECT_TIMEOUT },
                        None => self.failed(d, "the adapter went away", now),
                    },
                }
            }
        }
    }

    /// Both HID channels open: given to the kernel, after SDP when the record is not known yet.
    fn both_open(&mut self, d: &mut Dev, ctrl: LinkId, intr: LinkId, now: u64) {
        let Some(r) = d.cache.record.clone() else {
            d.state = self.start_sdp(d, Some((ctrl, intr)), now);
            return;
        };
        if let Err(e) = uhid::check_descriptor(&r.descriptor) {
            d.state = State::Adding { ctrl, intr, until: now };
            let _ = self.end_session(d, &format!("its report descriptor does not read: {}", e.0), now);
            d.cache.record = None;
            return;
        }
        let pnp = d.cache.pnp.unwrap_or_default();
        let req = hidp::ConnAdd {
            ctrl_sock: -1,
            intr_sock: -1,
            parser: r.parser,
            descriptor: r.descriptor,
            country: r.country,
            subclass: r.subclass,
            vendor: pnp.vendor,
            product: pnp.product,
            version: pnp.version,
            flags: 0,
            idle_to: 0,
            name: d.cache.name.clone().or(r.name).unwrap_or_else(|| d.name.clone()),
        };
        self.io.push_back(Io::HidpAdd { ctrl, intr, req });
        d.state = State::Adding { ctrl, intr, until: now + ADD_TIMEOUT };
    }

    /// A channel a device opened to this computer (`local` the adapter's address it came to).
    /// Some: kept, by this id; None: the socket side closes it (not a paired input device, not
    /// now, or not in the order HID allows).
    pub fn accepted(&mut self, local: Address, peer: Address, psm: u16, now: u64) -> Option<LinkId> {
        let index = self.adapters.iter().find(|(_, a)| a.0 == local).map(|(i, _)| *i)?;
        let key = (index, peer);
        let mut d = self.take(key)?;
        let mut out = None;
        if d.paused && d.retry_at <= now {
            d.paused = false;
        }
        if d.classic() && !d.lost && !d.paused {
            if psm == hidp::PSM_CONTROL {
                // the device's own connection wins over this side's attempt or an old session
                let st = std::mem::replace(&mut d.state, State::Idle);
                for l in st.links() {
                    self.close(l);
                }
                if st.ready() {
                    self.event(HidEvent::Down(d.index, d.addr));
                }
                let ctrl = self.new_link(key, LinkKind::Control);
                d.state = State::Interrupt { ctrl, link: None, until: now + INCOMING_WAIT };
                out = Some(ctrl);
            } else if psm == hidp::PSM_INTERRUPT {
                if let State::Interrupt { ctrl, link: None, .. } = d.state {
                    let intr = self.new_link(key, LinkKind::Interrupt);
                    self.both_open(&mut d, ctrl, intr, now);
                    out = Some(intr);
                }
            }
        }
        self.put(d);
        out
    }

    /// HIDPCONNADD's answer (Err with the reason).
    pub fn hidp_done(&mut self, ctrl: LinkId, result: Result<(), String>, now: u64) {
        let Some(&(key, _)) = self.links.get(&ctrl) else { return };
        let Some(mut d) = self.take(key) else { return };
        if let State::Adding { ctrl: c, intr, .. } = d.state {
            if c == ctrl {
                match result {
                    Ok(()) => {
                        d.state = State::Active { ctrl, intr };
                        d.ready_since = Some(now);
                        self.event(HidEvent::Ready(d.index, d.addr));
                    }
                    Err(e) => {
                        let _ = self.end_session(&mut d, &format!("the kernel's HIDP refused it: {e}"), now);
                    }
                }
            }
        }
        self.put(d);
    }

    // ---- HID over GATT and uhid ----

    fn drain_hogp(&mut self, d: &mut Dev, now: u64) {
        let State::Le { link, hogp: Some(h), .. } = &mut d.state else { return };
        let link = *link;
        while let Some(p) = h.pop_out() {
            self.io.push_back(Io::Send { link, data: p });
        }
        let events = h.take_events();
        for e in events {
            match e {
                HogpEvent::Ready => self.le_ready(d, now),
                HogpEvent::Input { svc, data } => {
                    if let Some(u) = d.uhids.iter_mut().find(|u| u.svc == svc && u.linger_until.is_none()) {
                        let id = if u.numbered { data.first().copied().unwrap_or(0) } else { 0 };
                        if u.last.len() < 256 || u.last.contains_key(&id) {
                            u.last.insert(id, data.len());
                        }
                        self.io.push_back(Io::UhidWrite { uhid: u.id, event: uhid::input2(&data) });
                    }
                }
                HogpEvent::Battery(p) => {
                    if d.battery != Some(p) {
                        d.battery = Some(p);
                        self.event(HidEvent::Battery(d.index, d.addr, p));
                    }
                }
                HogpEvent::Reply { svc, id, err, data } => self.reply(d, svc, id, err, data),
                HogpEvent::Elevate { mitm } => self.io.push_back(Io::Elevate { link, level: if mitm { hidp::BT_SECURITY_HIGH } else { hidp::BT_SECURITY_MEDIUM } }),
                HogpEvent::Failed { reason, lost } => {
                    if lost {
                        self.lose(d);
                    }
                    let _ = self.end_session(d, &reason, now);
                    return;
                }
            }
        }
    }

    fn reply(&mut self, d: &Dev, svc: usize, id: u32, err: u16, data: Option<Vec<u8>>) {
        let Some(u) = d.uhids.iter().find(|u| u.svc == svc) else { return };
        let event = match data {
            Some(v) => uhid::get_report_reply(id, err, &v),
            None => uhid::set_report_reply(id, err),
        };
        self.io.push_back(Io::UhidWrite { uhid: u.id, event });
    }

    /// GATT is ready: each usable HID service gets its uhid device (one left from a drop with
    /// the same map is taken back, so programs see no new device).
    fn le_ready(&mut self, d: &mut Dev, now: u64) {
        let State::Le { hogp: Some(h), .. } = &d.state else { return };
        let services: Vec<(usize, Vec<u8>, bool, u8)> = h.services().iter().enumerate().filter(|(_, s)| s.failed.is_none() && !s.map.is_empty()).map(|(i, s)| (i, s.map.clone(), s.numbered, s.country)).collect();
        let pnp = h.pnp.unwrap_or_default();
        let mut old = std::mem::take(&mut d.uhids);
        let local = self.adapters.get(&d.index).map(|a| a.0).unwrap_or_default();
        for (svc, map, numbered, country) in services {
            if let Some(pos) = old.iter().position(|u| u.svc == svc && u.map == map) {
                let mut u = old.remove(pos);
                u.linger_until = None;
                d.uhids.push(u);
                continue;
            }
            let c = uhid::Create {
                name: d.cache.name.clone().unwrap_or_else(|| d.name.clone()),
                phys: local.to_string().to_lowercase(),
                uniq: d.addr.to_string().to_lowercase(),
                vendor: pnp.vendor as u32,
                product: pnp.product as u32,
                version: pnp.version as u32,
                country: country as u32,
                descriptor: map.clone(),
            };
            let Ok(event) = c.encode() else { continue };
            let id = self.new_uhid((d.index, d.addr));
            self.io.push_back(Io::UhidCreate { uhid: id, event });
            d.uhids.push(UhidDev { id, svc, map, flags: None, numbered, last: BTreeMap::new(), linger_until: None });
        }
        for u in old {
            self.destroy_uhid(u.id);
        }
        d.ready_since = Some(now);
        self.event(HidEvent::Ready(d.index, d.addr));
    }

    fn new_uhid(&mut self, key: Key) -> UhidId {
        loop {
            let id = self.next_uhid;
            self.next_uhid = self.next_uhid.wrapping_add(1).max(1);
            if !self.uhid_owner.contains_key(&id) {
                self.uhid_owner.insert(id, key);
                return id;
            }
        }
    }

    fn destroy_uhid(&mut self, id: UhidId) {
        if self.uhid_owner.remove(&id).is_some() {
            self.io.push_back(Io::UhidDestroy { uhid: id });
        }
    }

    /// The link dropped: every report last seen sent again as zeros (keys and buttons let go,
    /// no key repeating for ever), and the devices kept a while for the device to come back to.
    fn release(&mut self, d: &mut Dev, now: u64) {
        for u in d.uhids.iter_mut().filter(|u| u.linger_until.is_none()) {
            for (&id, &len) in &u.last {
                let mut z = vec![0u8; len];
                if u.numbered && id != 0 && len > 0 {
                    z[0] = id;
                }
                self.io.push_back(Io::UhidWrite { uhid: u.id, event: uhid::input2(&z) });
            }
            u.last.clear();
            u.linger_until = Some(now + UHID_LINGER);
        }
    }

    /// An event read from a uhid device.
    pub fn uhid_event(&mut self, id: UhidId, bytes: &[u8], now: u64) {
        let Some(&key) = self.uhid_owner.get(&id) else { return };
        let Ok(e) = uhid::decode(bytes) else { return };
        let Some(mut d) = self.take(key) else { return };
        let Some(ui) = d.uhids.iter().position(|u| u.id == id) else {
            self.put(d);
            return;
        };
        let (svc, flags, numbered) = (d.uhids[ui].svc, d.uhids[ui].flags, d.uhids[ui].numbered);
        // which report types carry their ID first: as UHID_START said, else as the map says
        let numbered_for = |t: u8| match flags {
            Some(f) => f & if t == uhid::FEATURE_REPORT { uhid::NUMBERED_FEATURE } else { uhid::NUMBERED_OUTPUT } != 0,
            None => numbered,
        };
        let split = |data: &[u8], t: u8| -> (u8, Vec<u8>) {
            if numbered_for(t) && !data.is_empty() {
                (data[0], data[1..].to_vec())
            } else {
                (0, data.to_vec())
            }
        };
        let mut refuse = None;
        match e {
            uhid::Event::Start { flags } => d.uhids[ui].flags = Some(flags),
            uhid::Event::Output { data, rtype } => {
                let (rnum, payload) = split(&data, rtype);
                if let State::Le { hogp: Some(h), .. } = &mut d.state {
                    h.output(svc, rnum, rtype, payload, now);
                }
            }
            uhid::Event::GetReport { id: rid, rnum, rtype } => {
                let ok = if let State::Le { hogp: Some(h), .. } = &mut d.state { h.get_report(svc, rid, rnum, rtype, now) } else { false };
                if !ok {
                    refuse = Some(uhid::get_report_reply(rid, uhid::EIO, &[]));
                }
            }
            uhid::Event::SetReport { id: rid, rnum, rtype, data } => {
                let payload = if numbered_for(rtype) && data.first() == Some(&rnum) { data[1..].to_vec() } else { data };
                let ok = if let State::Le { hogp: Some(h), .. } = &mut d.state { h.set_report(svc, rid, rnum, rtype, payload, now) } else { false };
                if !ok {
                    refuse = Some(uhid::set_report_reply(rid, uhid::EIO));
                }
            }
            _ => {}
        }
        if let Some(event) = refuse {
            self.io.push_back(Io::UhidWrite { uhid: id, event });
        }
        self.drain_hogp(&mut d, now);
        self.put(d);
    }

    /// A uhid device could not be made or written (no /dev/uhid, the kernel refused the map):
    /// it is closed, the link with it, and the failure counted.
    pub fn uhid_failed(&mut self, id: UhidId, why: &str, now: u64) {
        let Some(key) = self.uhid_owner.remove(&id) else { return };
        let Some(mut d) = self.take(key) else { return };
        d.uhids.retain(|u| u.id != id);
        self.io.push_back(Io::UhidDestroy { uhid: id });
        if matches!(d.state, State::Le { .. }) {
            let _ = self.end_session(&mut d, &format!("its input device could not be made: {why}"), now);
        } else {
            self.event(HidEvent::Failed(d.index, d.addr, why.to_string()));
        }
        self.put(d);
    }

    // ---- asked by a person ----

    /// Connect to it now (classic: page it; LE: let the kernel connect when it is seen), past
    /// any wait. Err with the reason when it cannot be.
    pub fn connect(&mut self, index: u16, a: Address, core: &Core, now: u64) -> Result<(), &'static str> {
        let Some(mut d) = self.take((index, a)) else { return Err("not a paired input device") };
        if d.lost {
            self.put(d);
            return Err("the device forgot its pairing: forget it and pair again");
        }
        d.retry_at = 0;
        d.failures = 0;
        if d.paused && !d.classic() {
            self.mgmt.push(Mgmt::AddDevice(d.index, d.addr, d.transport, 2));
        }
        d.paused = false;
        self.put(d);
        self.kick((index, a), core, now, true);
        Ok(())
    }

    // ---- time ----

    pub fn next_deadline(&self) -> Option<u64> {
        self.devs
            .values()
            .flat_map(|d| {
                let h = match &d.state {
                    State::Le { hogp: Some(h), .. } => h.next_deadline(),
                    _ => None,
                };
                let r = (d.retry_at > 0).then_some(d.retry_at);
                let l = d.uhids.iter().filter_map(|u| u.linger_until).min();
                [d.state.until(), h, r, l].into_iter().flatten()
            })
            .min()
    }

    pub fn tick(&mut self, core: &Core, now: u64) {
        let keys: Vec<Key> = self.devs.keys().copied().collect();
        for k in keys {
            let Some(mut d) = self.take(k) else { continue };
            if d.state.until().is_some_and(|u| u <= now) {
                let _ = self.end_session(&mut d, "timed out", now);
            }
            if let State::Le { hogp: Some(h), .. } = &mut d.state {
                h.tick(now);
                self.drain_hogp(&mut d, now);
            }
            let expired: Vec<UhidId> = d.uhids.iter().filter(|u| u.linger_until.is_some_and(|t| t <= now)).map(|u| u.id).collect();
            d.uhids.retain(|u| !expired.contains(&u.id));
            for id in expired {
                self.destroy_uhid(id);
            }
            let mut again = false;
            if d.retry_at > 0 && d.retry_at <= now {
                d.retry_at = 0;
                if d.paused {
                    d.paused = false;
                    if !d.classic() {
                        self.mgmt.push(Mgmt::AddDevice(d.index, d.addr, d.transport, 2));
                    }
                }
                again = d.classic() && d.host_reconnects();
            }
            self.put(d);
            if again {
                self.kick(k, core, now, false);
            }
        }
    }
}
