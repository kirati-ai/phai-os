//! What Phai knows of Bluetooth and what it asks of the kernel, without the socket: packets in
//! ([`Core::feed`]), packets out ([`Core::pop_out`]), the clock given by the caller (milliseconds
//! from any start), and events for a page ([`Core::take_events`]). The socket's side is
//! [`crate::Bluetooth`]; the tests drive this with the bytes mgmt-api.txt lays out.

use crate::addr::{Address, AddressType, SCAN_BREDR, SCAN_LE};
use crate::eir::{self, Eir};
use crate::keys::{clean_name, AdapterRecord, Record, Store, MAX_IRKS, MAX_LINK_KEYS, MAX_LTKS, STORE};
use crate::kind::{self, Kind};
use crate::mgmt::{self, op, Command, Discoverable, IoCapability, Reason, Settings, Status, INDEX_NONE};
use crate::rfkill::{self, Blocked};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;

/// How long a pairing may go without a word from the device or the person before it is cancelled.
pub const PAIR_TIMEOUT: u64 = 60_000;
/// How long a question (a number to compare, a passkey or a PIN to type) waits for the person.
pub const ASK_TIMEOUT: u64 = 60_000;
/// How long a command may go unanswered before it is reported failed (Pair Device's own wait is
/// PAIR_TIMEOUT).
pub const COMMAND_TIMEOUT: u64 = 30_000;
/// The wait before looking again when the kernel ended a scan someone still wants.
pub const RESCAN_DELAY: u64 = 1_000;
/// The wait before powering on again after rfkill was undone (the adapter may lag a moment).
pub const POWER_RETRY_DELAY: u64 = 500;
/// The most devices kept per adapter; past it the one not seen longest that is neither paired nor
/// connected nor pairing makes room.
pub const MAX_DEVICES: usize = 512;
/// The most events kept for a page that has not taken them (then the oldest that are not
/// questions go).
pub const MAX_EVENTS: usize = 4096;
/// The most packets waiting to be written.
pub const MAX_OUT: usize = 4096;

/// How the core is set up.
#[derive(Debug, Clone)]
pub struct Options {
    /// Where keys are kept (None: nothing on disk, nothing loaded).
    pub store: Option<PathBuf>,
    /// The sysfs root for rfkill (None: rfkill is not looked at).
    pub sys: Option<PathBuf>,
    /// /dev/rfkill, for when a switch's `soft` cannot be written.
    pub dev_rfkill: Option<PathBuf>,
    /// Put each adapter back as it was last set (on or off, its name): the service that owns
    /// Bluetooth does; the console does not.
    pub restore: bool,
    /// Turn on what pairing needs when an adapter appears: Secure Simple Pairing, LE, Secure
    /// Connections, bondable, connectable, the IO capability.
    pub bring_up: bool,
    /// Give the kernel the store's keys when an adapter appears (replacing its lists). Only the
    /// program that owns Bluetooth should; until Phai has that service, the console does.
    pub load_keys: bool,
    pub io_capability: IoCapability,
    pub max_devices: usize,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            store: Some(STORE.into()),
            sys: Some("/sys".into()),
            dev_rfkill: Some("/dev/rfkill".into()),
            restore: false,
            bring_up: true,
            load_keys: true,
            io_capability: IoCapability::KeyboardDisplay,
            max_devices: MAX_DEVICES,
        }
    }
}

impl Options {
    /// Nothing on disk and no rfkill: for tests and tries.
    pub fn quiet() -> Options {
        Options { store: None, sys: None, dev_rfkill: None, ..Options::default() }
    }
}

/// An adapter (a controller, mgmt's index).
#[derive(Debug, Clone, PartialEq)]
pub struct Adapter {
    pub index: u16,
    pub address: Address,
    /// The HCI version ([`mgmt::version_name`]).
    pub version: u8,
    pub manufacturer: u16,
    pub supported: Settings,
    pub settings: Settings,
    pub class: u32,
    pub name: String,
    pub short_name: String,
    pub scanning: bool,
}

impl Adapter {
    pub fn powered(&self) -> bool {
        self.settings.has(Settings::POWERED)
    }
    pub fn discoverable(&self) -> bool {
        self.settings.has(Settings::DISCOVERABLE)
    }
    pub fn connectable(&self) -> bool {
        self.settings.has(Settings::CONNECTABLE)
    }
    pub fn bondable(&self) -> bool {
        self.settings.has(Settings::BONDABLE)
    }
    /// "hci0", as the kernel and rfkill name it.
    pub fn hci(&self) -> String {
        format!("hci{}", self.index)
    }
    /// "5.0".
    pub fn version_name(&self) -> &'static str {
        mgmt::version_name(self.version)
    }
}

/// A device, kept by address.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub address: Address,
    /// Seen over classic Bluetooth.
    pub bredr: bool,
    /// Seen over LE, by this address type.
    pub le: Option<AddressType>,
    pub name: Option<String>,
    /// The name is the device's shortened one (its complete one not heard yet).
    pub name_shortened: bool,
    pub class: Option<u32>,
    pub appearance: Option<u16>,
    pub uuids: Vec<u16>,
    pub kind: Kind,
    /// The signal in dBm when last heard.
    pub rssi: Option<i8>,
    pub tx_power: Option<i8>,
    pub paired: bool,
    /// Its keys are on disk (it stays paired after a restart).
    pub saved: bool,
    pub connected: bool,
    pub pairing: bool,
    /// It pairs the old way, with a PIN.
    pub legacy_pairing: bool,
    pub connectable: bool,
    /// The public address it said is its own while pairing over LE by another: its classic face, where music goes.
    pub also: Option<Address>,
    /// The core's clock when it was last heard in a scan; 0: not heard (known from the store or a
    /// connection only).
    pub last_seen: u64,
    order: u64,
}

impl Device {
    fn new(address: Address) -> Device {
        Device {
            address,
            bredr: false,
            le: None,
            name: None,
            name_shortened: false,
            class: None,
            appearance: None,
            uuids: vec![],
            kind: Kind::Other,
            rssi: None,
            tx_power: None,
            paired: false,
            saved: false,
            connected: false,
            pairing: false,
            legacy_pairing: false,
            connectable: true,
            also: None,
            last_seen: 0,
            order: 0,
        }
    }

    /// The type to pair and connect by: classic when it was seen so (headphones and keyboards
    /// that do both are classic devices first), else its LE type.
    pub fn address_type(&self) -> AddressType {
        if self.bredr {
            AddressType::BrEdr
        } else {
            self.le.unwrap_or(AddressType::BrEdr)
        }
    }

    fn seen_as(&mut self, t: AddressType) {
        if t == AddressType::BrEdr {
            self.bredr = true;
        } else {
            self.le = Some(t);
        }
    }

    /// What it says of itself put in; true when what a person sees of it changed. A complete
    /// name is never replaced by a shortened one; nothing is wiped by a packet that leaves it out
    /// (LE sends its name and its kind in separate packets).
    pub fn merge(&mut self, e: &Eir) -> bool {
        let before = (self.name.clone(), self.name_shortened, self.class, self.appearance, self.kind);
        if let Some(n) = &e.name {
            self.name = Some(n.clone());
            self.name_shortened = false;
        } else if let Some(n) = &e.short_name {
            if self.name.is_none() || self.name_shortened {
                self.name = Some(n.clone());
                self.name_shortened = true;
            }
        }
        self.class = e.class.or(self.class);
        self.appearance = e.appearance.or(self.appearance);
        self.tx_power = e.tx_power.or(self.tx_power);
        for u in &e.uuids {
            if self.uuids.len() < eir::MAX_UUIDS && !self.uuids.contains(u) {
                self.uuids.push(*u);
            }
        }
        self.kind = kind::kind(self.class, self.appearance, &self.uuids);
        before != (self.name.clone(), self.name_shortened, self.class, self.appearance, self.kind)
    }

    /// Its name for a person; with none, its kind and address ("Mouse (00:1A:7D:DA:71:13)"). A
    /// shortened name ends with "…".
    pub fn label(&self) -> String {
        match &self.name {
            Some(n) if self.name_shortened => format!("{n}…"),
            Some(n) => n.clone(),
            None => {
                let k = self.kind.english();
                format!("{}{} ({})", k[..1].to_uppercase(), &k[1..], self.address)
            }
        }
    }

    /// The same in Thai ("เมาส์ (00:1A:7D:DA:71:13)").
    pub fn label_th(&self) -> String {
        match &self.name {
            Some(_) => self.label(),
            None => format!("{} ({})", self.kind.thai(), self.address),
        }
    }

    /// The signal in words, None when not heard.
    pub fn signal_th(&self) -> Option<&'static str> {
        self.rssi.map(|r| match r {
            -60.. => "สัญญาณดีมาก",
            -70..=-61 => "สัญญาณดี",
            -80..=-71 => "สัญญาณพอใช้",
            _ => "สัญญาณอ่อน",
        })
    }
}

/// What a command was for, to say what failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Reading the adapters and making them ready.
    Setup,
    Power,
    Discoverable,
    Connectable,
    Bondable,
    Name,
    Class,
    Scan,
    Pair,
    Disconnect,
    Forget,
    LoadKeys,
    /// An answer to a pairing question.
    Reply,
    /// Letting a paired device connect again by itself (mgmt Add Device / Remove Device).
    Reconnect,
}

impl Action {
    pub fn english(self) -> &'static str {
        match self {
            Action::Setup => "setting up the adapter",
            Action::Power => "turning Bluetooth on or off",
            Action::Discoverable => "making this computer visible",
            Action::Connectable => "letting devices connect",
            Action::Bondable => "allowing pairing",
            Action::Name => "renaming this computer",
            Action::Class => "setting this computer's kind",
            Action::Scan => "looking for devices",
            Action::Pair => "pairing",
            Action::Disconnect => "disconnecting",
            Action::Forget => "removing the device",
            Action::LoadKeys => "loading paired devices",
            Action::Reply => "answering the device",
            Action::Reconnect => "letting the device reconnect",
        }
    }

    pub fn thai(self) -> &'static str {
        match self {
            Action::Setup => "เตรียมตัวรับส่งบลูทูธ",
            Action::Power => "เปิดหรือปิดบลูทูธ",
            Action::Discoverable => "ให้อุปกรณ์อื่นมองเห็นเครื่องนี้",
            Action::Connectable => "ให้อุปกรณ์เชื่อมต่อเข้ามา",
            Action::Bondable => "อนุญาตการจับคู่",
            Action::Name => "เปลี่ยนชื่อเครื่องนี้",
            Action::Class => "ตั้งชนิดของเครื่องนี้",
            Action::Scan => "ค้นหาอุปกรณ์",
            Action::Pair => "จับคู่",
            Action::Disconnect => "ตัดการเชื่อมต่อ",
            Action::Forget => "นำอุปกรณ์ออก",
            Action::LoadKeys => "โหลดอุปกรณ์ที่จับคู่ไว้",
            Action::Reply => "ตอบอุปกรณ์",
            Action::Reconnect => "ให้อุปกรณ์เชื่อมต่อกลับเอง",
        }
    }
}

/// A question pairing asks of the person, to answer with [`Core::confirm`], [`Core::passkey`] or
/// [`Core::pin`] (ShowPasskey needs no answer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Does the device show this number? With `just_works`, no number: only "allow?".
    Confirm { address: Address, passkey: u32, just_works: bool },
    /// Type the number the device shows.
    Passkey { address: Address },
    /// Type the device's PIN; `secure`: it must be 16 digits.
    Pin { address: Address, secure: bool },
    /// Type this number on the device (a keyboard); `entered` keys pressed so far.
    ShowPasskey { address: Address, passkey: u32, entered: u8 },
}

impl Request {
    pub fn address(&self) -> Address {
        match self {
            Request::Confirm { address, .. } | Request::Passkey { address } | Request::Pin { address, .. } | Request::ShowPasskey { address, .. } => *address,
        }
    }

    /// A sentence for the console, about the device called `name`.
    pub fn english(&self, name: &str) -> String {
        match self {
            Request::Confirm { just_works: true, .. } => format!("{name} asks to pair. Allow?"),
            Request::Confirm { passkey, .. } => format!("Does {name} show {passkey:06}?"),
            Request::Passkey { .. } => format!("Type the number {name} shows."),
            Request::Pin { secure: true, .. } => format!("Type {name}'s 16-digit PIN."),
            Request::Pin { .. } => format!("Type {name}'s PIN (often 0000 or 1234)."),
            Request::ShowPasskey { passkey, .. } => format!("Type {passkey:06} on {name}, then Enter."),
        }
    }

    /// A sentence a person reads.
    pub fn thai(&self, name: &str) -> String {
        match self {
            Request::Confirm { just_works: true, .. } => format!("{name} ขอจับคู่กับเครื่องนี้ อนุญาตหรือไม่"),
            Request::Confirm { passkey, .. } => format!("{name} แสดงเลข {passkey:06} ตรงกับเลขนี้หรือไม่"),
            Request::Passkey { .. } => format!("พิมพ์เลขที่แสดงบน {name}"),
            Request::Pin { secure: true, .. } => format!("ใส่ PIN 16 หลักของ {name}"),
            Request::Pin { .. } => format!("ใส่ PIN ของ {name} (มักเป็น 0000 หรือ 1234)"),
            Request::ShowPasskey { passkey, .. } => format!("พิมพ์ {passkey:06} บน {name} แล้วกด Enter"),
        }
    }
}

/// What happened, for a page to show. Device events are coalesced: one DeviceChanged per device
/// between two [`Core::take_events`].
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    AdapterAdded(u16),
    /// Unplugged or gone: its devices, scan and questions with it.
    AdapterRemoved(u16),
    /// Its settings, name or class changed.
    AdapterChanged(u16),
    Scanning(u16, bool),
    DeviceFound(u16, Address),
    DeviceChanged(u16, Address),
    /// Out of the table (room for others, or forgotten and not in range).
    DeviceGone(u16, Address),
    Connected(u16, Address),
    Disconnected(u16, Address, Reason),
    ConnectFailed(u16, Address, Status),
    Request(u16, Request),
    /// A question answered, withdrawn, timed out or ended with its pairing: its dialog closes.
    RequestClosed(u16, Address),
    Paired(u16, Address),
    PairFailed(u16, Address, Status),
    Forgotten(u16, Address),
    Failed(u16, Action, Status),
    /// A key could not be written: the device works now but will not stay paired.
    KeysNotSaved(u16, Address, String),
    ControllerError(u16, u8),
}

/// What an action could not do before asking the kernel.
#[derive(Debug)]
pub enum Error {
    /// The kernel has no Bluetooth (no AF_BLUETOOTH).
    NoBluetooth,
    NoAdapter(u16),
    /// Not in the table: scan first (or give its address type).
    UnknownDevice(Address),
    /// An answer to a question not asked (or asked differently, or closed).
    NotAsked(Address),
    Blocked(Blocked),
    /// What was given is out of range.
    Invalid(&'static str),
    Status(Status),
    Io(std::io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::NoBluetooth => write!(f, "this kernel has no Bluetooth"),
            Error::NoAdapter(i) if *i == INDEX_NONE => write!(f, "no Bluetooth adapter"),
            Error::NoAdapter(i) => write!(f, "no Bluetooth adapter hci{i}"),
            Error::UnknownDevice(a) => write!(f, "{a}: not found (scan first)"),
            Error::NotAsked(a) => write!(f, "{a}: no such question waiting"),
            Error::Blocked(b) => write!(f, "rfkill: {}", b.english()),
            Error::Invalid(s) => write!(f, "{s}"),
            Error::Status(s) => write!(f, "{s}"),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    pub fn thai(&self) -> String {
        match self {
            Error::NoBluetooth => "ระบบนี้ไม่มีบลูทูธ".into(),
            Error::NoAdapter(_) => "ไม่พบตัวรับส่งบลูทูธ".into(),
            Error::UnknownDevice(_) => "ไม่พบอุปกรณ์นี้ ค้นหาอุปกรณ์ก่อน".into(),
            Error::NotAsked(_) => "ไม่มีคำถามนี้รออยู่แล้ว".into(),
            Error::Blocked(b) => b.thai().into(),
            Error::Invalid(_) => "ค่าที่ใส่ไม่ถูกต้อง".into(),
            Error::Status(s) => s.thai(),
            Error::Io(e) => format!("อ่านหรือเขียนไม่ได้: {e}"),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AskKind {
    Confirm,
    Passkey,
    Pin { secure: bool },
    Show,
}

#[derive(Debug, Clone, Copy)]
struct Ask {
    kind: AskKind,
    address_type: AddressType,
    until: u64,
}

#[derive(Debug, Clone)]
struct Pending {
    index: u16,
    opcode: u16,
    address: Option<Address>,
    action: Action,
    at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Timer {
    RetryPower(u16),
    Rescan(u16),
}

struct Slot {
    adapter: Adapter,
    devices: HashMap<Address, Device>,
    want_scan: bool,
    scan_mask: u8,
    /// rfkill was undone for this power-on: one retry if the kernel still says blocked.
    power_retry: bool,
    saved: AdapterRecord,
}

/// Commands whose answers begin with the address they were about.
fn carries_address(opcode: u16) -> bool {
    matches!(
        opcode,
        op::DISCONNECT
            | op::PIN_CODE_REPLY
            | op::PIN_CODE_NEG_REPLY
            | op::PAIR_DEVICE
            | op::CANCEL_PAIR_DEVICE
            | op::UNPAIR_DEVICE
            | op::USER_CONFIRM_REPLY
            | op::USER_CONFIRM_NEG_REPLY
            | op::USER_PASSKEY_REPLY
            | op::USER_PASSKEY_NEG_REPLY
            | op::CONFIRM_NAME
            | op::ADD_DEVICE
            | op::REMOVE_DEVICE
    )
}

/// Bluetooth's state and its conversation with the kernel.
pub struct Core {
    opts: Options,
    store: Option<Store>,
    slots: BTreeMap<u16, Slot>,
    pending: VecDeque<Pending>,
    out: VecDeque<Vec<u8>>,
    events: Vec<Event>,
    marked: HashSet<(u16, Address)>,
    marked_adapters: HashSet<u16>,
    pairs: HashMap<(u16, Address), u64>,
    asks: HashMap<(u16, Address), Ask>,
    timers: Vec<(u64, Timer)>,
    /// A device's random address and the identity its IRK gave, to finish a pairing begun by the
    /// random one.
    moved: HashMap<(u16, Address), Address>,
    version: Option<(u8, u16)>,
    listed: bool,
    order: u64,
}

impl Core {
    /// A core that asks the kernel for its version and its adapters first.
    pub fn new(opts: Options, now: u64) -> Core {
        let store = opts.store.clone().map(Store::new);
        let mut c = Core {
            opts,
            store,
            slots: BTreeMap::new(),
            pending: VecDeque::new(),
            out: VecDeque::new(),
            events: vec![],
            marked: HashSet::new(),
            marked_adapters: HashSet::new(),
            pairs: HashMap::new(),
            asks: HashMap::new(),
            timers: vec![],
            moved: HashMap::new(),
            version: None,
            listed: false,
            order: 0,
        };
        c.send(INDEX_NONE, Command::ReadVersion, Action::Setup, now);
        c.send(INDEX_NONE, Command::ReadIndexList, Action::Setup, now);
        c
    }

    // ---- what is known ----

    /// mgmt's version and revision, once the kernel said.
    pub fn mgmt_version(&self) -> Option<(u8, u16)> {
        self.version
    }

    /// Whether the adapters are still being read (the first answers not all in).
    pub fn busy(&self) -> bool {
        !self.listed || self.pending.iter().any(|p| p.action == Action::Setup && matches!(p.opcode, op::READ_INDEX_LIST | op::READ_INFO))
    }

    pub fn adapters(&self) -> Vec<&Adapter> {
        self.slots.values().map(|s| &s.adapter).collect()
    }

    pub fn adapter(&self, index: u16) -> Option<&Adapter> {
        self.slots.get(&index).map(|s| &s.adapter)
    }

    /// The adapter a page uses when it names none: the first powered, else the first.
    pub fn default_adapter(&self) -> Option<u16> {
        self.slots.values().find(|s| s.adapter.powered()).or_else(|| self.slots.values().next()).map(|s| s.adapter.index)
    }

    /// An adapter's devices in the order a person wants them: connected, paired, named, the
    /// strongest, by name.
    pub fn devices(&self, index: u16) -> Vec<&Device> {
        let Some(s) = self.slots.get(&index) else { return vec![] };
        let mut v: Vec<(String, &Device)> = s.devices.values().map(|d| (d.label(), d)).collect();
        v.sort_by(|(la, a), (lb, b)| {
            b.connected
                .cmp(&a.connected)
                .then(b.paired.cmp(&a.paired))
                .then(b.name.is_some().cmp(&a.name.is_some()))
                .then(b.rssi.unwrap_or(-128).cmp(&a.rssi.unwrap_or(-128)))
                .then(la.cmp(lb))
                .then(a.address.cmp(&b.address))
        });
        v.into_iter().map(|(_, d)| d).collect()
    }

    pub fn device(&self, index: u16, address: Address) -> Option<&Device> {
        self.slots.get(&index)?.devices.get(&address)
    }

    /// How rfkill holds an adapter now (No when rfkill is not looked at).
    pub fn blocked(&self, index: u16) -> Blocked {
        match &self.opts.sys {
            Some(sys) => rfkill::state(&rfkill::for_adapter(&rfkill::read(sys), index)),
            None => Blocked::No,
        }
    }

    /// The Bluetooth switches of the whole machine (for "no adapter, but blocked" when a laptop's
    /// switch takes the adapter away altogether).
    pub fn switches(&self) -> Vec<rfkill::Switch> {
        self.opts.sys.as_ref().map(|s| rfkill::read(s)).unwrap_or_default()
    }

    // ---- the conversation ----

    /// The next packet to write.
    pub fn pop_out(&mut self) -> Option<Vec<u8>> {
        self.out.pop_front()
    }

    /// A packet the socket could not take yet, back at the front.
    pub fn unpop_out(&mut self, p: Vec<u8>) {
        self.out.push_front(p);
    }

    /// The events since the last call.
    pub fn take_events(&mut self) -> Vec<Event> {
        self.marked.clear();
        self.marked_adapters.clear();
        std::mem::take(&mut self.events)
    }

    /// When [`Core::tick`] must run next even if nothing comes (a timeout, a retry).
    pub fn next_deadline(&self) -> Option<u64> {
        let asks = self.asks.values().map(|a| a.until);
        let pairs = self.pairs.values().copied();
        let timers = self.timers.iter().map(|t| t.0);
        let pend = self.pending.iter().map(|p| p.at + if p.opcode == op::PAIR_DEVICE { 5 * PAIR_TIMEOUT } else { COMMAND_TIMEOUT });
        asks.chain(pairs).chain(timers).chain(pend).min()
    }

    fn push(&mut self, e: Event) {
        if self.events.len() >= MAX_EVENTS {
            if let Some(i) = self.events.iter().position(|e| !matches!(e, Event::Request(..))) {
                match self.events.remove(i) {
                    Event::DeviceChanged(x, a) | Event::DeviceFound(x, a) => {
                        self.marked.remove(&(x, a));
                    }
                    Event::AdapterChanged(x) => {
                        self.marked_adapters.remove(&x);
                    }
                    _ => {}
                }
            }
        }
        self.events.push(e);
    }

    fn changed(&mut self, index: u16, a: Address) {
        if self.marked.insert((index, a)) {
            self.push(Event::DeviceChanged(index, a));
        }
    }

    fn adapter_changed(&mut self, index: u16) {
        if self.marked_adapters.insert(index) {
            self.push(Event::AdapterChanged(index));
        }
    }

    fn send(&mut self, index: u16, cmd: Command, action: Action, now: u64) {
        if self.out.len() >= MAX_OUT {
            self.push(Event::Failed(index, action, Status::BUSY));
            return;
        }
        self.out.push_back(cmd.encode(index));
        self.pending.push_back(Pending { index, opcode: cmd.opcode(), address: cmd.address(), action, at: now });
    }

    fn slot(&mut self, index: u16) -> Result<&mut Slot, Error> {
        self.slots.get_mut(&index).ok_or(Error::NoAdapter(index))
    }

    /// One packet from the kernel. Packets that do not read are passed over.
    pub fn feed(&mut self, packet: &[u8], now: u64) {
        let Ok((index, e)) = mgmt::decode(packet) else { return };
        self.event(index, e, now);
    }

    /// Time passes: questions and pairings that waited too long end, retries and rescans run,
    /// commands never answered are reported.
    pub fn tick(&mut self, now: u64) {
        let mut asks: Vec<((u16, Address), Ask)> = self.asks.iter().filter(|(_, a)| a.until <= now).map(|(k, a)| (*k, *a)).collect();
        asks.sort_by_key(|(k, _)| *k);
        for ((index, a), ask) in asks {
            self.asks.remove(&(index, a));
            let t = ask.address_type;
            match ask.kind {
                AskKind::Confirm => self.send(index, Command::UserConfirmNegReply(a, t), Action::Reply, now),
                AskKind::Passkey => self.send(index, Command::UserPasskeyNegReply(a, t), Action::Reply, now),
                AskKind::Pin { .. } => self.send(index, Command::PinCodeNegReply(a, t), Action::Reply, now),
                AskKind::Show => {}
            }
            if !self.pairs.contains_key(&(index, a)) {
                // a pairing the device began: nothing else will end it here
                if let Some(d) = self.slots.get_mut(&index).and_then(|s| s.devices.get_mut(&a)) {
                    d.pairing = false;
                }
                self.changed(index, a);
            }
            self.push(Event::RequestClosed(index, a));
        }
        let mut pairs: Vec<(u16, Address)> = self.pairs.iter().filter(|(_, d)| **d <= now).map(|(k, _)| *k).collect();
        pairs.sort();
        for (index, a) in pairs {
            self.pairs.remove(&(index, a));
            let t = self.device(index, a).map(|d| d.address_type()).unwrap_or(AddressType::BrEdr);
            self.send(index, Command::CancelPairDevice(a, t), Action::Pair, now);
            self.close_ask(index, a);
            if let Some(d) = self.slots.get_mut(&index).and_then(|s| s.devices.get_mut(&a)) {
                d.pairing = false;
            }
            self.push(Event::PairFailed(index, a, Status::TIMEOUT));
            self.changed(index, a);
        }
        let due: Vec<Timer> = self.timers.iter().filter(|t| t.0 <= now).map(|t| t.1).collect();
        self.timers.retain(|t| t.0 > now);
        for t in due {
            match t {
                Timer::RetryPower(i) => {
                    if self.slots.contains_key(&i) {
                        self.send(i, Command::SetPowered(true), Action::Power, now);
                    }
                }
                Timer::Rescan(i) => {
                    if let Some(s) = self.slots.get(&i) {
                        if s.want_scan && s.adapter.powered() && !s.adapter.scanning && !self.start_pending(i) {
                            let m = s.scan_mask;
                            self.send(i, Command::StartDiscovery(m), Action::Scan, now);
                        }
                    }
                }
            }
        }
        let mut stale = vec![];
        self.pending.retain(|p| {
            let limit = if p.opcode == op::PAIR_DEVICE { 5 * PAIR_TIMEOUT } else { COMMAND_TIMEOUT };
            let old = p.at + limit <= now;
            if old {
                stale.push(p.clone());
            }
            !old
        });
        for p in stale {
            if p.opcode == op::READ_INDEX_LIST {
                self.listed = true;
            }
            // a pairing's own timeout has spoken already
            if p.opcode != op::PAIR_DEVICE && p.opcode != op::CONFIRM_NAME {
                self.push(Event::Failed(p.index, p.action, Status::TIMEOUT));
            }
        }
    }

    fn start_pending(&self, index: u16) -> bool {
        self.pending.iter().any(|p| p.index == index && p.opcode == op::START_DISCOVERY)
    }

    fn event(&mut self, index: u16, e: mgmt::Event, now: u64) {
        use mgmt::Event as M;
        match e {
            M::CommandComplete { opcode, status, params } => self.answer(index, opcode, status, &params, now),
            M::CommandStatus { opcode, status } => self.answer(index, opcode, status, &[], now),
            M::IndexAdded => {
                if !self.slots.contains_key(&index) && !self.pending.iter().any(|p| p.index == index && p.opcode == op::READ_INFO) {
                    self.send(index, Command::ReadInfo, Action::Setup, now);
                }
            }
            M::IndexRemoved => self.removed(index),
            M::ControllerError(c) => self.push(Event::ControllerError(index, c)),
            M::NewSettings(s) => self.settings(index, s),
            M::ClassChanged(c) => {
                if let Some(s) = self.slots.get_mut(&index) {
                    s.adapter.class = c;
                    self.adapter_changed(index);
                }
            }
            M::LocalNameChanged { name, short } => {
                if let Some(s) = self.slots.get_mut(&index) {
                    s.adapter.name = name;
                    s.adapter.short_name = short;
                    self.adapter_changed(index);
                }
            }
            M::NewLinkKey { store, key } => {
                if self.touch(index, key.address, key.address_type, false) {
                    self.keep(index, key.address, store, |r| r.link_key = Some(key));
                }
            }
            M::NewLongTermKey { store, key } => {
                if self.touch(index, key.address, key.address_type, false) {
                    self.keep(index, key.address, store, |r| r.put_ltk(key));
                }
            }
            M::NewIrk { store, random, key } => {
                if !self.slots.contains_key(&index) {
                    return;
                }
                if key.value == [0; 16] {
                    // no key: it only tells an address of its own. The pairing stays where it was made
                    let public = key.address_type == AddressType::LePublic && key.address != random;
                    if let Some(d) = self.slots.get_mut(&index).and_then(|s| s.devices.get_mut(&random)).filter(|_| public) {
                        d.also = Some(key.address);
                    }
                    return;
                }
                if random != Address::ANY && random != key.address {
                    self.move_device(index, random, key.address, key.address_type);
                }
                if self.touch(index, key.address, key.address_type, false) {
                    self.keep(index, key.address, store, |r| r.irk = Some(key));
                }
            }
            M::DeviceFound { address, kind, rssi, flags, eir } => self.found(index, address, kind, rssi, flags, &eir, now),
            M::DeviceConnected { address, kind, eir, .. } => {
                if !self.touch(index, address, kind, false) {
                    return;
                }
                let e = eir::parse(&eir);
                let d = self.dev(index, address);
                d.merge(&e);
                d.connected = true;
                self.save_meta(index, address);
                self.push(Event::Connected(index, address));
                self.changed(index, address);
            }
            M::DeviceDisconnected { address, reason, .. } => {
                if let Some(d) = self.slots.get_mut(&index).and_then(|s| s.devices.get_mut(&address)) {
                    d.connected = false;
                    self.push(Event::Disconnected(index, address, Reason(reason)));
                    self.changed(index, address);
                }
            }
            M::ConnectFailed { address, status, .. } => {
                if self.slots.contains_key(&index) && !self.pairs.contains_key(&(index, address)) {
                    self.push(Event::ConnectFailed(index, address, status));
                }
            }
            M::PinCodeRequest { address, kind, secure } => self.ask(index, address, kind, AskKind::Pin { secure }, Request::Pin { address, secure }, now),
            M::UserConfirmRequest { address, kind, hint, value } => {
                if hint && self.pairs.contains_key(&(index, address)) {
                    // "just works" on a pairing this machine began: the person chose it already
                    self.send(index, Command::UserConfirmReply(address, kind), Action::Reply, now);
                } else {
                    self.ask(index, address, kind, AskKind::Confirm, Request::Confirm { address, passkey: value, just_works: hint }, now)
                }
            }
            M::UserPasskeyRequest { address, kind } => self.ask(index, address, kind, AskKind::Passkey, Request::Passkey { address }, now),
            M::PasskeyNotify { address, kind, passkey, entered } => self.ask(index, address, kind, AskKind::Show, Request::ShowPasskey { address, passkey, entered }, now),
            M::AuthFailed { address, status, .. } => {
                if !self.slots.contains_key(&index) {
                    return;
                }
                self.close_ask(index, address);
                if !self.pairs.contains_key(&(index, address)) {
                    if let Some(d) = self.slots.get_mut(&index).and_then(|s| s.devices.get_mut(&address)) {
                        d.pairing = false;
                    }
                    self.push(Event::PairFailed(index, address, status));
                    self.changed(index, address);
                }
            }
            M::Discovering { on, .. } => {
                let Some(s) = self.slots.get_mut(&index) else { return };
                let was = s.adapter.scanning;
                s.adapter.scanning = on;
                let again = !on && s.want_scan && s.adapter.powered();
                if was != on {
                    self.push(Event::Scanning(index, on));
                }
                if again {
                    // the kernel ends each look after a while; a page that still looks wants more
                    self.timers.retain(|t| t.1 != Timer::Rescan(index));
                    self.timers.push((now + RESCAN_DELAY, Timer::Rescan(index)));
                }
            }
            M::DeviceUnpaired { address, .. } => {
                if !self.slots.contains_key(&index) {
                    return;
                }
                if let Err(e) = self.unkeep(index, address) {
                    self.push(Event::KeysNotSaved(index, address, format!("its keys could not be deleted: {e}")));
                }
                if let Some(d) = self.slots.get_mut(&index).and_then(|s| s.devices.get_mut(&address)) {
                    d.paired = false;
                    d.saved = false;
                }
                self.push(Event::Forgotten(index, address));
                self.changed(index, address);
            }
            M::Other(_) => {}
        }
    }

    fn removed(&mut self, index: u16) {
        self.pending.retain(|p| p.index != index);
        self.pairs.retain(|k, _| k.0 != index);
        self.asks.retain(|k, _| k.0 != index);
        self.moved.retain(|k, _| k.0 != index);
        self.timers.retain(|t| !matches!(t.1, Timer::RetryPower(i) | Timer::Rescan(i) if i == index));
        if self.slots.remove(&index).is_some() {
            self.push(Event::AdapterRemoved(index));
        }
    }

    fn settings(&mut self, index: u16, new: Settings) {
        let Some(s) = self.slots.get_mut(&index) else { return };
        let old = s.adapter.settings;
        s.adapter.settings = new;
        let mut lost = vec![];
        let mut stopped = false;
        if old.has(Settings::POWERED) && !new.has(Settings::POWERED) {
            // off: no scan, no connection
            stopped = s.adapter.scanning;
            s.adapter.scanning = false;
            s.want_scan = false;
            for d in s.devices.values_mut().filter(|d| d.connected || d.pairing) {
                d.connected = false;
                d.pairing = false;
                lost.push(d.address);
            }
        }
        if stopped {
            self.push(Event::Scanning(index, false));
        }
        lost.sort();
        for a in lost {
            self.changed(index, a);
        }
        if old != new {
            self.adapter_changed(index);
        }
    }

    fn answer(&mut self, index: u16, opcode: u16, status: Status, params: &[u8], now: u64) {
        let addr = (carries_address(opcode) && params.len() >= 7).then(|| Address::from_wire(params));
        let Some(i) = self.pending.iter().position(|p| p.index == index && p.opcode == opcode && (addr.is_none() || p.address.is_none() || p.address == addr)) else {
            return;
        };
        let p = self.pending.remove(i).unwrap_or_else(|| unreachable!());
        let ok = status.ok();
        let current = |params: &[u8]| (params.len() >= 4).then(|| Settings(u32::from_le_bytes([params[0], params[1], params[2], params[3]])));
        match opcode {
            op::READ_VERSION => {
                if ok {
                    self.version = mgmt::read_version(params);
                }
            }
            op::READ_INDEX_LIST => {
                self.listed = true;
                if !ok {
                    self.push(Event::Failed(INDEX_NONE, Action::Setup, status));
                    return;
                }
                for i in mgmt::read_index_list(params) {
                    if !self.slots.contains_key(&i) && !self.pending.iter().any(|p| p.index == i && p.opcode == op::READ_INFO) {
                        self.send(i, Command::ReadInfo, Action::Setup, now);
                    }
                }
            }
            op::READ_INFO => {
                if let (true, Some(info)) = (ok, mgmt::read_info(params)) {
                    self.info(index, info, now);
                }
            }
            op::SET_POWERED => {
                if ok {
                    if let Some(s) = current(params) {
                        self.settings(index, s);
                    }
                    if p.action == Action::Power {
                        let on = current(params).is_some_and(|s| s.has(Settings::POWERED));
                        self.remember(index, |r| r.powered = Some(on));
                    }
                } else if let Some(s) = self.slots.get_mut(&index).filter(|s| status == Status::RFKILLED && s.power_retry) {
                    s.power_retry = false;
                    self.timers.push((now + POWER_RETRY_DELAY, Timer::RetryPower(index)));
                } else {
                    self.push(Event::Failed(index, p.action, status));
                }
            }
            op::SET_DISCOVERABLE | op::SET_CONNECTABLE | op::SET_BONDABLE | op::SET_SSP | op::SET_LE | op::SET_SECURE_CONN | op::SET_FAST_CONNECTABLE => {
                if ok {
                    if let Some(s) = current(params) {
                        self.settings(index, s);
                    }
                } else if !(p.action == Action::Setup && status == Status::NOT_SUPPORTED) {
                    self.push(Event::Failed(index, p.action, status));
                }
            }
            op::SET_DEV_CLASS => {
                if ok && params.len() >= 3 {
                    if let Some(s) = self.slots.get_mut(&index) {
                        s.adapter.class = u32::from_le_bytes([params[0], params[1], params[2], 0]);
                        self.adapter_changed(index);
                    }
                } else if !ok {
                    self.push(Event::Failed(index, p.action, status));
                }
            }
            op::SET_LOCAL_NAME => {
                if ok && params.len() >= mgmt::NAME_LEN + mgmt::SHORT_NAME_LEN {
                    let name = mgmt::read_str(&params[..mgmt::NAME_LEN]);
                    if let Some(s) = self.slots.get_mut(&index) {
                        s.adapter.name = name.clone();
                        s.adapter.short_name = mgmt::read_str(&params[mgmt::NAME_LEN..mgmt::NAME_LEN + mgmt::SHORT_NAME_LEN]);
                        self.adapter_changed(index);
                    }
                    if p.action == Action::Name {
                        self.remember(index, |r| r.name = Some(name));
                    }
                } else if !ok {
                    self.push(Event::Failed(index, p.action, status));
                }
            }
            op::SET_IO_CAPABILITY | op::LOAD_LINK_KEYS | op::LOAD_LONG_TERM_KEYS => {
                if !ok {
                    self.push(Event::Failed(index, p.action, status));
                }
            }
            op::LOAD_IRKS => {
                // a kernel before 3.17 has no IRKs: LE privacy is then all it lacks
                if !ok && status != Status::UNKNOWN_COMMAND {
                    self.push(Event::Failed(index, p.action, status));
                }
            }
            op::START_DISCOVERY => {
                let Some(s) = self.slots.get_mut(&index) else { return };
                if ok {
                    let was = s.adapter.scanning;
                    s.adapter.scanning = true;
                    let stop = !s.want_scan;
                    let m = s.scan_mask;
                    if !was {
                        self.push(Event::Scanning(index, true));
                    }
                    if stop {
                        // turned off while the start was on its way
                        self.send(index, Command::StopDiscovery(m), Action::Scan, now);
                    }
                } else if status == Status::BUSY && s.want_scan {
                    // another program's scan, or the last one still ending: look again shortly
                    if !s.adapter.scanning {
                        self.timers.retain(|t| t.1 != Timer::Rescan(index));
                        self.timers.push((now + RESCAN_DELAY, Timer::Rescan(index)));
                    }
                } else {
                    s.want_scan = false;
                    self.push(Event::Failed(index, Action::Scan, status));
                }
            }
            op::STOP_DISCOVERY => {
                if !ok && status != Status::REJECTED && status != Status::INVALID_PARAMS {
                    self.push(Event::Failed(index, Action::Scan, status));
                }
            }
            op::PAIR_DEVICE => {
                if let Some(a) = p.address {
                    self.pair_done(index, a, status);
                }
            }
            op::UNPAIR_DEVICE => {
                if !ok && status != Status::NOT_PAIRED {
                    self.push(Event::Failed(index, Action::Forget, status));
                }
            }
            op::DISCONNECT => {
                if !ok && status != Status::NOT_CONNECTED {
                    self.push(Event::Failed(index, Action::Disconnect, status));
                }
            }
            op::GET_CONNECTIONS => {
                if ok {
                    for (a, t) in mgmt::read_connections(params) {
                        if self.touch(index, a, t, false) {
                            let d = self.dev(index, a);
                            if !d.connected {
                                d.connected = true;
                                self.push(Event::Connected(index, a));
                                self.changed(index, a);
                            }
                        }
                    }
                }
            }
            op::ADD_DEVICE | op::REMOVE_DEVICE => {
                // a kernel before 3.20 has neither: devices then reconnect only while connectable;
                // removing one not in the list is no news
                let quiet = matches!(status, Status::UNKNOWN_COMMAND | Status::NOT_SUPPORTED) || (opcode == op::REMOVE_DEVICE && status == Status::INVALID_PARAMS);
                if !ok && !quiet {
                    self.push(Event::Failed(index, Action::Reconnect, status));
                }
            }
            op::PIN_CODE_REPLY | op::PIN_CODE_NEG_REPLY | op::USER_CONFIRM_REPLY | op::USER_CONFIRM_NEG_REPLY | op::USER_PASSKEY_REPLY | op::USER_PASSKEY_NEG_REPLY => {
                // the pairing gone already (cancelled, failed) is no news
                if !ok && status != Status::NOT_CONNECTED && status != Status::INVALID_PARAMS {
                    self.push(Event::Failed(index, Action::Reply, status));
                }
            }
            _ => {}
        }
    }

    /// An adapter read: kept, then made ready.
    fn info(&mut self, index: u16, info: mgmt::Info, now: u64) {
        let adapter = Adapter {
            index,
            address: info.address,
            version: info.version,
            manufacturer: info.manufacturer,
            supported: info.supported,
            settings: info.current,
            class: info.class,
            name: info.name,
            short_name: info.short_name,
            scanning: false,
        };
        if let Some(s) = self.slots.get_mut(&index) {
            let scanning = s.adapter.scanning;
            s.adapter = Adapter { scanning, ..adapter };
            self.adapter_changed(index);
            return;
        }
        self.slots.insert(index, Slot { adapter, devices: HashMap::new(), want_scan: false, scan_mask: 0, power_retry: false, saved: AdapterRecord::default() });
        self.push(Event::AdapterAdded(index));
        self.setup(index, now);
    }

    fn setup(&mut self, index: u16, now: u64) {
        let Some(s) = self.slots.get(&index) else { return };
        let (sup, cur, address, name) = (s.adapter.supported, s.adapter.settings, s.adapter.address, s.adapter.name.clone());
        if self.opts.bring_up {
            self.send(index, Command::SetIoCapability(self.opts.io_capability), Action::Setup, now);
            if sup.has(Settings::SSP) && !cur.has(Settings::SSP) {
                self.send(index, Command::SetSsp(true), Action::Setup, now);
            }
            if sup.has(Settings::LE) && !cur.has(Settings::LE) {
                self.send(index, Command::SetLe(true), Action::Setup, now);
            }
            if sup.has(Settings::SECURE_CONN) && !cur.has(Settings::SECURE_CONN) {
                self.send(index, Command::SetSecureConn(1), Action::Setup, now);
            }
            if !cur.has(Settings::BONDABLE) {
                self.send(index, Command::SetBondable(true), Action::Setup, now);
            }
            if sup.has(Settings::CONNECTABLE) && !cur.has(Settings::CONNECTABLE) {
                self.send(index, Command::SetConnectable(true), Action::Setup, now);
            }
        }
        let records = self.store.as_ref().map(|st| st.load(address)).unwrap_or_default();
        if self.store.is_some() && self.opts.load_keys {
            // the kernel's lists replaced by the store's (empty too: a key forgotten while this
            // program was away is not left in the kernel)
            if sup.has(Settings::BREDR) {
                let keys = records.iter().filter_map(|r| r.link_key).filter(|k| k.valid()).take(MAX_LINK_KEYS).collect();
                self.send(index, Command::LoadLinkKeys { debug: false, keys }, Action::LoadKeys, now);
            }
            if sup.has(Settings::LE) {
                let ltks = records.iter().flat_map(|r| r.ltks.iter().copied()).filter(|k| k.valid()).take(MAX_LTKS).collect();
                self.send(index, Command::LoadLongTermKeys(ltks), Action::LoadKeys, now);
                let irks = records.iter().filter_map(|r| r.irk).filter(|k| k.valid()).take(MAX_IRKS).collect();
                self.send(index, Command::LoadIrks(irks), Action::LoadKeys, now);
            }
        }
        for r in &records {
            let Some(s) = self.slots.get_mut(&index) else { return };
            let d = s.devices.entry(r.address).or_insert_with(|| Device::new(r.address));
            for t in r.transports() {
                d.seen_as(t);
            }
            d.name = r.name.clone();
            d.class = r.class;
            d.appearance = r.appearance;
            d.kind = kind::kind(d.class, d.appearance, &d.uuids);
            d.paired = true;
            d.saved = true;
        }
        self.send(index, Command::GetConnections, Action::Setup, now);
        if self.opts.restore {
            let saved = self.store.as_ref().map(|st| st.load_adapter(address)).unwrap_or_default();
            if let Some(n) = saved.name.clone().filter(|n| *n != name) {
                self.send(index, Command::SetLocalName { name: n, short: String::new() }, Action::Setup, now);
            }
            let on = saved.powered == Some(true) && !cur.has(Settings::POWERED);
            if let Some(s) = self.slots.get_mut(&index) {
                s.saved = saved;
            }
            if on {
                if let Err(e) = self.power(index, true, now) {
                    let st = match e {
                        Error::Blocked(_) => Status::RFKILLED,
                        _ => Status::FAILED,
                    };
                    self.push(Event::Failed(index, Action::Power, st));
                }
            }
        }
    }

    /// An adapter's remembered settings changed and written.
    fn remember(&mut self, index: u16, f: impl FnOnce(&mut AdapterRecord)) {
        let Some(s) = self.slots.get_mut(&index) else { return };
        f(&mut s.saved);
        let (addr, rec) = (s.adapter.address, s.saved.clone());
        if let Some(st) = &self.store {
            if let Err(e) = st.save_adapter(addr, &rec) {
                self.push(Event::KeysNotSaved(index, addr, e.to_string()));
            }
        }
    }

    fn dev(&mut self, index: u16, a: Address) -> &mut Device {
        self.slots.get_mut(&index).and_then(|s| s.devices.get_mut(&a)).unwrap_or_else(|| unreachable!("touched before"))
    }

    /// A device made sure of in the table (new ones make room when it is full); false when there
    /// is no such adapter. `seen`: heard in a scan now.
    fn touch(&mut self, index: u16, a: Address, t: AddressType, seen: bool) -> bool {
        let max = self.opts.max_devices.max(1);
        self.order += 1;
        let order = self.order;
        let Some(s) = self.slots.get_mut(&index) else { return false };
        let mut gone = None;
        let mut new = false;
        if !s.devices.contains_key(&a) {
            new = true;
            if s.devices.len() >= max {
                // bounded: the one heard longest ago that nobody holds makes room
                let pairing = &self.pairs;
                if let Some(old) = s.devices.values().filter(|d| !d.paired && !d.connected && !d.pairing && !pairing.contains_key(&(index, d.address))).min_by_key(|d| d.order).map(|d| d.address) {
                    s.devices.remove(&old);
                    gone = Some(old);
                }
            }
            s.devices.insert(a, Device::new(a));
        }
        let d = s.devices.get_mut(&a).unwrap_or_else(|| unreachable!());
        d.seen_as(t);
        if seen || new {
            d.order = order;
        }
        if let Some(old) = gone {
            self.marked.remove(&(index, old));
            self.push(Event::DeviceGone(index, old));
        }
        if new {
            self.marked.insert((index, a));
            self.push(Event::DeviceFound(index, a));
        }
        true
    }

    fn found(&mut self, index: u16, a: Address, t: AddressType, rssi: i8, flags: u32, data: &[u8], now: u64) {
        if !self.touch(index, a, t, true) {
            return;
        }
        let e = eir::parse(data);
        let d = self.dev(index, a);
        // 127: the controller did not measure it
        if rssi != 127 {
            d.rssi = Some(rssi);
        }
        d.last_seen = now.max(1);
        d.legacy_pairing = flags & mgmt::FOUND_LEGACY_PAIRING != 0;
        d.connectable = flags & mgmt::FOUND_NOT_CONNECTABLE == 0;
        let shown = d.merge(&e);
        let known = (d.name.is_some() && !d.name_shortened) || flags & mgmt::FOUND_NAME_REQUEST_FAILED != 0;
        let paired = d.paired;
        if flags & mgmt::FOUND_CONFIRM_NAME != 0 {
            // a classic device's name not yet known: the kernel asks it when told so
            self.send(index, Command::ConfirmName(a, t, known), Action::Scan, now);
        }
        if shown && paired {
            self.save_meta(index, a);
        }
        self.changed(index, a);
    }

    /// A key kept (when the kernel says it is a bonding's) and the device marked paired.
    fn keep(&mut self, index: u16, a: Address, store: bool, f: impl FnOnce(&mut Record)) {
        let Some(s) = self.slots.get(&index) else { return };
        let adapter = s.adapter.address;
        if store {
            if let Some(st) = &self.store {
                let mut r = st.load_one(adapter, a).unwrap_or_else(|| Record::new(a));
                f(&mut r);
                if let Some(d) = s.devices.get(&a) {
                    r.name = d.name.clone().filter(|_| !d.name_shortened).or(r.name).or(d.name.clone());
                    r.class = d.class.or(r.class);
                    r.appearance = d.appearance.or(r.appearance);
                }
                match st.save(adapter, &r) {
                    Ok(()) => {
                        if let Some(d) = self.slots.get_mut(&index).and_then(|s| s.devices.get_mut(&a)) {
                            d.saved = true;
                        }
                    }
                    Err(e) => self.push(Event::KeysNotSaved(index, a, e.to_string())),
                }
            }
        }
        if let Some(d) = self.slots.get_mut(&index).and_then(|s| s.devices.get_mut(&a)) {
            d.paired = true;
        }
        self.changed(index, a);
    }

    /// A paired device's name and kind written again when they changed.
    fn save_meta(&mut self, index: u16, a: Address) {
        let (Some(s), Some(st)) = (self.slots.get(&index), &self.store) else { return };
        let Some(d) = s.devices.get(&a).filter(|d| d.saved) else { return };
        let Some(mut r) = st.load_one(s.adapter.address, a) else { return };
        let name = d.name.clone().filter(|_| !d.name_shortened).or(r.name.clone());
        if (name.clone(), d.class.or(r.class), d.appearance.or(r.appearance)) == (r.name.clone(), r.class, r.appearance) {
            return;
        }
        r.name = name;
        r.class = d.class.or(r.class);
        r.appearance = d.appearance.or(r.appearance);
        if let Err(e) = st.save(s.adapter.address, &r) {
            self.push(Event::KeysNotSaved(index, a, e.to_string()));
        }
    }

    fn unkeep(&mut self, index: u16, a: Address) -> Result<(), Error> {
        let (Some(s), Some(st)) = (self.slots.get(&index), &self.store) else { return Ok(()) };
        Ok(st.remove(s.adapter.address, a)?)
    }

    /// A device known by a random address that turned out (by its IRK) to be `to`: one entry.
    fn move_device(&mut self, index: u16, from: Address, to: Address, t: AddressType) {
        if self.moved.len() >= 256 {
            self.moved.clear();
        }
        self.moved.insert((index, from), to);
        let Some(s) = self.slots.get_mut(&index) else { return };
        let Some(old) = s.devices.remove(&from) else { return };
        let d = s.devices.entry(to).or_insert_with(|| Device { address: to, ..old.clone() });
        d.seen_as(t);
        d.name = d.name.clone().or(old.name);
        d.class = d.class.or(old.class);
        d.appearance = d.appearance.or(old.appearance);
        d.rssi = d.rssi.or(old.rssi);
        d.connected |= old.connected;
        d.pairing |= old.pairing;
        d.last_seen = d.last_seen.max(old.last_seen);
        d.kind = kind::kind(d.class, d.appearance, &d.uuids);
        self.marked.remove(&(index, from));
        self.push(Event::DeviceGone(index, from));
        self.changed(index, to);
    }

    fn pair_done(&mut self, index: u16, a: Address, status: Status) {
        let tracked = self.pairs.remove(&(index, a)).is_some();
        let ident = self.moved.get(&(index, a)).copied().unwrap_or(a);
        self.close_ask(index, a);
        if ident != a {
            self.close_ask(index, ident);
        }
        let Some(s) = self.slots.get_mut(&index) else { return };
        for x in [a, ident] {
            if let Some(d) = s.devices.get_mut(&x) {
                d.pairing = false;
            }
        }
        if status.ok() || status == Status::ALREADY_PAIRED {
            if let Some(d) = s.devices.get_mut(&ident) {
                d.paired = true;
            }
            self.save_meta(index, ident);
            self.push(Event::Paired(index, ident));
        } else if tracked {
            self.push(Event::PairFailed(index, a, status));
        }
        self.changed(index, ident);
    }

    fn ask(&mut self, index: u16, a: Address, t: AddressType, kind: AskKind, r: Request, now: u64) {
        if !self.touch(index, a, t, false) {
            return;
        }
        let until = now + ASK_TIMEOUT;
        self.asks.insert((index, a), Ask { kind, address_type: t, until });
        // a pairing waits as long as its question does, and a little for the device after
        if let Some(d) = self.pairs.get_mut(&(index, a)) {
            *d = (*d).max(until + 10_000);
        }
        self.dev(index, a).pairing = true;
        self.push(Event::Request(index, r));
    }

    fn close_ask(&mut self, index: u16, a: Address) {
        if self.asks.remove(&(index, a)).is_some() {
            self.push(Event::RequestClosed(index, a));
        }
    }

    fn take_ask(&mut self, index: u16, a: Address, want: impl Fn(AskKind) -> bool) -> Result<Ask, Error> {
        match self.asks.get(&(index, a)) {
            Some(ask) if want(ask.kind) => Ok(*ask),
            _ => Err(Error::NotAsked(a)),
        }
    }

    // ---- what a page asks ----

    /// Bluetooth on or off. On: rfkill's soft block undone first; a hard block is said, not tried.
    pub fn power(&mut self, index: u16, on: bool, now: u64) -> Result<(), Error> {
        self.slot(index)?;
        let mut retry = false;
        if on {
            if let Some(sys) = self.opts.sys.clone() {
                let sw = rfkill::for_adapter(&rfkill::read(&sys), index);
                match rfkill::state(&sw) {
                    Blocked::Hard => return Err(Error::Blocked(Blocked::Hard)),
                    Blocked::Soft => {
                        rfkill::unblock(&sys, self.opts.dev_rfkill.as_deref(), &sw)?;
                        retry = true;
                    }
                    Blocked::No => {}
                }
            }
        }
        let s = self.slot(index)?;
        s.power_retry = retry;
        if !on {
            s.want_scan = false;
        }
        self.send(index, Command::SetPowered(on), Action::Power, now);
        Ok(())
    }

    /// Visible to other devices: Off, General, or Limited for `seconds` (General with 0 seconds
    /// stays until turned off). Being visible needs being connectable, which is turned on first.
    pub fn set_discoverable(&mut self, index: u16, mode: Discoverable, seconds: u16, now: u64) -> Result<(), Error> {
        let connectable = self.slot(index)?.adapter.connectable();
        if mode == Discoverable::Limited && seconds == 0 {
            return Err(Error::Invalid("limited visibility needs a time"));
        }
        let seconds = if mode == Discoverable::Off { 0 } else { seconds };
        if mode != Discoverable::Off && !connectable {
            self.send(index, Command::SetConnectable(true), Action::Discoverable, now);
        }
        self.send(index, Command::SetDiscoverable(mode, seconds), Action::Discoverable, now);
        Ok(())
    }

    /// Paired devices may connect (off also ends being visible).
    pub fn set_connectable(&mut self, index: u16, on: bool, now: u64) -> Result<(), Error> {
        self.slot(index)?;
        self.send(index, Command::SetConnectable(on), Action::Connectable, now);
        Ok(())
    }

    /// Devices may pair with this computer.
    pub fn set_bondable(&mut self, index: u16, on: bool, now: u64) -> Result<(), Error> {
        self.slot(index)?;
        self.send(index, Command::SetBondable(on), Action::Bondable, now);
        Ok(())
    }

    /// The name other devices see (cut to 248 bytes at a letter's edge); remembered.
    pub fn set_name(&mut self, index: u16, name: &str, now: u64) -> Result<(), Error> {
        self.slot(index)?;
        let name = clean_name(name);
        if name.is_empty() {
            return Err(Error::Invalid("the name is empty"));
        }
        self.send(index, Command::SetLocalName { name, short: String::new() }, Action::Name, now);
        Ok(())
    }

    /// The kind other devices see: a major class (0x01 computer) and its minor (for a computer: 1
    /// desktop, 3 laptop, 7 tablet), as Assigned Numbers number them.
    pub fn set_class(&mut self, index: u16, major: u8, minor: u8, now: u64) -> Result<(), Error> {
        self.slot(index)?;
        if major > 0x1f || minor > 0x3f {
            return Err(Error::Invalid("major class is 5 bits, minor 6"));
        }
        self.send(index, Command::SetClass { major, minor: minor << 2 }, Action::Class, now);
        Ok(())
    }

    /// How this computer answers pairing, on every adapter.
    pub fn set_io_capability(&mut self, cap: IoCapability, now: u64) {
        self.opts.io_capability = cap;
        let idx: Vec<u16> = self.slots.keys().copied().collect();
        for i in idx {
            self.send(i, Command::SetIoCapability(cap), Action::Setup, now);
        }
    }

    /// Look for devices (classic and LE, as the adapter has them on) until told to stop; the
    /// kernel's looks end by themselves, and are begun again while wanted.
    pub fn scan(&mut self, index: u16, on: bool, now: u64) -> Result<(), Error> {
        let starting = self.start_pending(index);
        let s = self.slot(index)?;
        if on {
            if !s.adapter.powered() {
                return Err(Error::Status(Status::NOT_POWERED));
            }
            let st = s.adapter.settings;
            let mask = if st.has(Settings::BREDR) { SCAN_BREDR } else { 0 } | if st.has(Settings::LE) { SCAN_LE } else { 0 };
            if mask == 0 {
                return Err(Error::Status(Status::NOT_SUPPORTED));
            }
            s.want_scan = true;
            s.scan_mask = mask;
            if !s.adapter.scanning && !starting {
                self.send(index, Command::StartDiscovery(mask), Action::Scan, now);
            }
        } else {
            s.want_scan = false;
            let mask = if s.scan_mask == 0 { SCAN_BREDR | SCAN_LE } else { s.scan_mask };
            if s.adapter.scanning {
                self.send(index, Command::StopDiscovery(mask), Action::Scan, now);
            }
            self.timers.retain(|t| t.1 != Timer::Rescan(index));
        }
        Ok(())
    }

    /// Pair with a device in the table, by the way it was seen. The answer comes as Paired or
    /// PairFailed (and Requests on the way).
    pub fn pair(&mut self, index: u16, a: Address, now: u64) -> Result<(), Error> {
        self.slot(index)?;
        let t = self.device(index, a).ok_or(Error::UnknownDevice(a))?.address_type();
        self.pair_as(index, a, t, now)
    }

    /// Pair by an address type given (a device not seen yet).
    pub fn pair_as(&mut self, index: u16, a: Address, t: AddressType, now: u64) -> Result<(), Error> {
        self.slot(index)?;
        if self.pairs.contains_key(&(index, a)) {
            return Ok(());
        }
        self.touch(index, a, t, false);
        self.dev(index, a).pairing = true;
        self.pairs.insert((index, a), now + PAIR_TIMEOUT);
        self.send(index, Command::PairDevice(a, t, self.opts.io_capability), Action::Pair, now);
        self.changed(index, a);
        Ok(())
    }

    /// `a` was paired over LE and said it has a public address too: that one paired as a classic device, taken for a speaker until
    /// it is found not to be. (A speaker's LE face carries no music, and is often the only one heard.) The address, if it was begun.
    pub fn pair_twin(&mut self, index: u16, a: Address, now: u64) -> Option<Address> {
        let d = self.device(index, a).filter(|d| d.paired && d.address_type() != AddressType::BrEdr && d.kind.group() != kind::Group::Input)?;
        let (twin, name) = (d.also?, d.name.clone());
        if self.device(index, twin).is_some_and(|t| t.bredr && t.paired) {
            return None;
        }
        self.pair_as(index, twin, AddressType::BrEdr, now).ok()?;
        if !self.slots.get(&index)?.devices.contains_key(&twin) {
            return None;
        }
        let t = self.dev(index, twin);
        t.name = t.name.clone().or(name);
        if !t.uuids.contains(&crate::audio::AUDIO_SINK) {
            t.uuids.push(crate::audio::AUDIO_SINK);
        }
        t.kind = kind::kind(t.class, t.appearance, &t.uuids);
        Some(twin)
    }

    /// The LE faces paired here of the classic device `a`.
    pub fn twins_of(&self, index: u16, a: Address) -> Vec<Address> {
        self.devices(index).iter().filter(|d| d.also == Some(a) && d.address != a && d.paired).map(|d| d.address).collect()
    }

    /// `a` took sound: a speaker, remembered so where its class was never heard (it was reached without a search).
    pub fn is_a_speaker(&mut self, index: u16, a: Address) {
        const LOUDSPEAKER: u32 = 0x24_0414;
        if self.device(index, a).is_none_or(|d| d.class.is_some()) {
            return;
        }
        let d = self.dev(index, a);
        d.class = Some(LOUDSPEAKER);
        d.kind = kind::kind(d.class, d.appearance, &d.uuids);
        self.save_meta(index, a);
        self.changed(index, a);
    }

    /// A pairing on its way stopped.
    pub fn cancel_pair(&mut self, index: u16, a: Address, now: u64) -> Result<(), Error> {
        self.slot(index)?;
        let t = self.device(index, a).ok_or(Error::UnknownDevice(a))?.address_type();
        self.send(index, Command::CancelPairDevice(a, t), Action::Pair, now);
        Ok(())
    }

    /// Unpaired and its keys deleted, over every transport it was paired by, and disconnected.
    pub fn forget(&mut self, index: u16, a: Address, now: u64) -> Result<(), Error> {
        let adapter = self.slot(index)?.adapter.address;
        let rec = self.store.as_ref().and_then(|st| st.load_one(adapter, a));
        let dev = self.device(index, a).cloned();
        if rec.is_none() && dev.is_none() {
            return Err(Error::UnknownDevice(a));
        }
        let mut types = rec.map(|r| r.transports()).unwrap_or_default();
        if let Some(d) = &dev {
            if d.bredr && !types.contains(&AddressType::BrEdr) {
                types.push(AddressType::BrEdr);
            }
            if let Some(t) = d.le.filter(|t| !types.contains(t)) {
                types.push(t);
            }
        }
        if types.is_empty() {
            types.push(AddressType::BrEdr);
        }
        self.unkeep(index, a)?;
        if self.pairs.contains_key(&(index, a)) {
            self.pairs.remove(&(index, a));
            self.send(index, Command::CancelPairDevice(a, types[0]), Action::Forget, now);
        }
        self.close_ask(index, a);
        for t in types {
            self.send(index, Command::UnpairDevice(a, t, true), Action::Forget, now);
        }
        let s = self.slot(index)?;
        // not heard in a scan nor connected: nothing of it is left to show
        let away = s.devices.get(&a).is_some_and(|d| d.last_seen == 0 && !d.connected);
        if away {
            s.devices.remove(&a);
            self.marked.remove(&(index, a));
            self.push(Event::Forgotten(index, a));
            self.push(Event::DeviceGone(index, a));
        } else {
            if let Some(d) = s.devices.get_mut(&a) {
                d.paired = false;
                d.saved = false;
                d.pairing = false;
            }
            self.push(Event::Forgotten(index, a));
            self.changed(index, a);
        }
        Ok(())
    }

    /// A connected device disconnected.
    pub fn disconnect(&mut self, index: u16, a: Address, now: u64) -> Result<(), Error> {
        self.slot(index)?;
        let d = self.device(index, a).ok_or(Error::UnknownDevice(a))?;
        if !d.connected {
            return Err(Error::Status(Status::NOT_CONNECTED));
        }
        let t = d.address_type();
        self.send(index, Command::Disconnect(a, t), Action::Disconnect, now);
        Ok(())
    }

    /// A paired device let back (mgmt Add Device): `action` 1 lets a classic device connect to
    /// this computer even when it is not connectable; 2 has the kernel connect to an LE device
    /// whenever it advertises (0 only reports it when seen). The kernel keeps the list until the
    /// adapter goes, so the owner gives it again at each start.
    pub fn add_device(&mut self, index: u16, a: Address, t: AddressType, action: u8, now: u64) -> Result<(), Error> {
        self.slot(index)?;
        if action > 2 || (t == AddressType::BrEdr && action != 1) {
            return Err(Error::Invalid("Add Device: classic takes action 1, LE 0 to 2"));
        }
        self.send(index, Command::AddDevice(a, t, action), Action::Reconnect, now);
        Ok(())
    }

    /// Taken off that list (mgmt Remove Device).
    pub fn remove_device(&mut self, index: u16, a: Address, t: AddressType, now: u64) -> Result<(), Error> {
        self.slot(index)?;
        self.send(index, Command::RemoveDevice(a, t), Action::Reconnect, now);
        Ok(())
    }

    /// The answer to Request::Confirm: yes, the numbers match (or, just works, allow).
    pub fn confirm(&mut self, index: u16, a: Address, yes: bool, now: u64) -> Result<(), Error> {
        let ask = self.take_ask(index, a, |k| k == AskKind::Confirm)?;
        let t = ask.address_type;
        self.send(index, if yes { Command::UserConfirmReply(a, t) } else { Command::UserConfirmNegReply(a, t) }, Action::Reply, now);
        self.close_ask(index, a);
        Ok(())
    }

    /// The answer to Request::Passkey: the number typed (0 to 999999), or None to refuse.
    pub fn passkey(&mut self, index: u16, a: Address, key: Option<u32>, now: u64) -> Result<(), Error> {
        let ask = self.take_ask(index, a, |k| k == AskKind::Passkey)?;
        if key.is_some_and(|k| k > 999_999) {
            return Err(Error::Invalid("a passkey is six digits"));
        }
        let t = ask.address_type;
        self.send(index, key.map_or(Command::UserPasskeyNegReply(a, t), |k| Command::UserPasskeyReply(a, t, k)), Action::Reply, now);
        self.close_ask(index, a);
        Ok(())
    }

    /// The answer to Request::Pin: the PIN (1 to 16 characters; 16 when secure), or None.
    pub fn pin(&mut self, index: u16, a: Address, pin: Option<&str>, now: u64) -> Result<(), Error> {
        let ask = self.take_ask(index, a, |k| matches!(k, AskKind::Pin { .. }))?;
        let secure = ask.kind == AskKind::Pin { secure: true };
        if let Some(p) = pin {
            if p.is_empty() || p.len() > 16 {
                return Err(Error::Invalid("a PIN is 1 to 16 characters"));
            }
            if secure && p.len() != 16 {
                return Err(Error::Invalid("this device needs a 16-digit PIN"));
            }
        }
        let t = ask.address_type;
        self.send(index, pin.map_or(Command::PinCodeNegReply(a, t), |p| Command::PinCodeReply(a, t, p.as_bytes().to_vec())), Action::Reply, now);
        self.close_ask(index, a);
        Ok(())
    }
}
