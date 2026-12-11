//! The kernel's Bluetooth Management interface (mgmt), its packets as its documentation lays them
//! out (doc/mgmt-api.txt of the kernel's Bluetooth tree): every command and event is a 6-byte
//! header - its code, the controller's index (0xffff: none), the parameters' length, each 16 bits
//! little-endian - then the parameters, little-endian too. Commands go one per write on the
//! control channel; each is answered by Command Complete (with its return parameters) or Command
//! Status (an error, no parameters), and the kernel tells what happens by events.

use crate::addr::{Address, AddressType};
use crate::keys::{Irk, LinkKey, LongTermKey, IRK_LEN, LINK_KEY_LEN, LTK_LEN};

pub const HEADER: usize = 6;
/// The index of commands and events that belong to no controller.
pub const INDEX_NONE: u16 = 0xffff;
/// The longest packet: a header and 0xffff bytes of parameters.
pub const MAX_PACKET: usize = HEADER + 0xffff;

/// Command codes (mgmt-api.txt, "Management Commands").
pub mod op {
    pub const READ_VERSION: u16 = 0x0001;
    pub const READ_INDEX_LIST: u16 = 0x0003;
    pub const READ_INFO: u16 = 0x0004;
    pub const SET_POWERED: u16 = 0x0005;
    pub const SET_DISCOVERABLE: u16 = 0x0006;
    pub const SET_CONNECTABLE: u16 = 0x0007;
    pub const SET_FAST_CONNECTABLE: u16 = 0x0008;
    pub const SET_BONDABLE: u16 = 0x0009;
    pub const SET_SSP: u16 = 0x000B;
    pub const SET_LE: u16 = 0x000D;
    pub const SET_DEV_CLASS: u16 = 0x000E;
    pub const SET_LOCAL_NAME: u16 = 0x000F;
    pub const LOAD_LINK_KEYS: u16 = 0x0012;
    pub const LOAD_LONG_TERM_KEYS: u16 = 0x0013;
    pub const DISCONNECT: u16 = 0x0014;
    pub const GET_CONNECTIONS: u16 = 0x0015;
    pub const PIN_CODE_REPLY: u16 = 0x0016;
    pub const PIN_CODE_NEG_REPLY: u16 = 0x0017;
    pub const SET_IO_CAPABILITY: u16 = 0x0018;
    pub const PAIR_DEVICE: u16 = 0x0019;
    pub const CANCEL_PAIR_DEVICE: u16 = 0x001A;
    pub const UNPAIR_DEVICE: u16 = 0x001B;
    pub const USER_CONFIRM_REPLY: u16 = 0x001C;
    pub const USER_CONFIRM_NEG_REPLY: u16 = 0x001D;
    pub const USER_PASSKEY_REPLY: u16 = 0x001E;
    pub const USER_PASSKEY_NEG_REPLY: u16 = 0x001F;
    pub const START_DISCOVERY: u16 = 0x0023;
    pub const STOP_DISCOVERY: u16 = 0x0024;
    pub const CONFIRM_NAME: u16 = 0x0025;
    pub const SET_SECURE_CONN: u16 = 0x002D;
    pub const LOAD_IRKS: u16 = 0x0030;
    pub const ADD_DEVICE: u16 = 0x0033;
    pub const REMOVE_DEVICE: u16 = 0x0034;
}

/// Event codes (mgmt-api.txt, "Management Events").
pub mod ev {
    pub const CMD_COMPLETE: u16 = 0x0001;
    pub const CMD_STATUS: u16 = 0x0002;
    pub const CONTROLLER_ERROR: u16 = 0x0003;
    pub const INDEX_ADDED: u16 = 0x0004;
    pub const INDEX_REMOVED: u16 = 0x0005;
    pub const NEW_SETTINGS: u16 = 0x0006;
    pub const CLASS_CHANGED: u16 = 0x0007;
    pub const LOCAL_NAME_CHANGED: u16 = 0x0008;
    pub const NEW_LINK_KEY: u16 = 0x0009;
    pub const NEW_LONG_TERM_KEY: u16 = 0x000A;
    pub const DEVICE_CONNECTED: u16 = 0x000B;
    pub const DEVICE_DISCONNECTED: u16 = 0x000C;
    pub const CONNECT_FAILED: u16 = 0x000D;
    pub const PIN_CODE_REQUEST: u16 = 0x000E;
    pub const USER_CONFIRM_REQUEST: u16 = 0x000F;
    pub const USER_PASSKEY_REQUEST: u16 = 0x0010;
    pub const AUTH_FAILED: u16 = 0x0011;
    pub const DEVICE_FOUND: u16 = 0x0012;
    pub const DISCOVERING: u16 = 0x0013;
    pub const DEVICE_UNPAIRED: u16 = 0x0016;
    pub const PASSKEY_NOTIFY: u16 = 0x0017;
    pub const NEW_IRK: u16 = 0x0018;
}

/// A command's or an event's status (mgmt-api.txt, "Error Codes"), with words for the console and
/// a Thai sentence for people.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Status(pub u8);

impl Status {
    pub const SUCCESS: Status = Status(0x00);
    pub const UNKNOWN_COMMAND: Status = Status(0x01);
    pub const NOT_CONNECTED: Status = Status(0x02);
    pub const FAILED: Status = Status(0x03);
    pub const CONNECT_FAILED: Status = Status(0x04);
    pub const AUTH_FAILED: Status = Status(0x05);
    pub const NOT_PAIRED: Status = Status(0x06);
    pub const NO_RESOURCES: Status = Status(0x07);
    pub const TIMEOUT: Status = Status(0x08);
    pub const ALREADY_CONNECTED: Status = Status(0x09);
    pub const BUSY: Status = Status(0x0A);
    pub const REJECTED: Status = Status(0x0B);
    pub const NOT_SUPPORTED: Status = Status(0x0C);
    pub const INVALID_PARAMS: Status = Status(0x0D);
    pub const DISCONNECTED: Status = Status(0x0E);
    pub const NOT_POWERED: Status = Status(0x0F);
    pub const CANCELLED: Status = Status(0x10);
    pub const INVALID_INDEX: Status = Status(0x11);
    pub const RFKILLED: Status = Status(0x12);
    pub const ALREADY_PAIRED: Status = Status(0x13);
    pub const PERMISSION_DENIED: Status = Status(0x14);

    pub fn ok(self) -> bool {
        self == Status::SUCCESS
    }

    /// mgmt-api.txt's name for it.
    pub fn english(self) -> &'static str {
        match self.0 {
            0x00 => "Success",
            0x01 => "Unknown Command",
            0x02 => "Not Connected",
            0x03 => "Failed",
            0x04 => "Connect Failed",
            0x05 => "Authentication Failed",
            0x06 => "Not Paired",
            0x07 => "No Resources",
            0x08 => "Timeout",
            0x09 => "Already Connected",
            0x0A => "Busy",
            0x0B => "Rejected",
            0x0C => "Not Supported",
            0x0D => "Invalid Parameters",
            0x0E => "Disconnected",
            0x0F => "Not Powered",
            0x10 => "Cancelled",
            0x11 => "Invalid Index",
            0x12 => "Blocked by rfkill",
            0x13 => "Already Paired",
            0x14 => "Permission Denied",
            _ => "Unknown Error",
        }
    }

    /// A sentence a person reads: what happened and, where there is one, what to do.
    pub fn thai(self) -> String {
        match self.0 {
            0x00 => "สำเร็จ".into(),
            0x01 => "ระบบยังไม่รู้จักคำสั่งนี้ (เคอร์เนลอาจเก่าเกินไป)".into(),
            0x02 => "อุปกรณ์ไม่ได้เชื่อมต่ออยู่".into(),
            0x03 => "ทำไม่สำเร็จ ลองอีกครั้ง".into(),
            0x04 => "เชื่อมต่อกับอุปกรณ์ไม่ได้ ตรวจดูว่าอุปกรณ์เปิดอยู่และอยู่ใกล้เครื่อง".into(),
            0x05 => "จับคู่ไม่สำเร็จ รหัสไม่ตรงกันหรืออุปกรณ์ปฏิเสธ".into(),
            0x06 => "อุปกรณ์นี้ยังไม่ได้จับคู่".into(),
            0x07 => "ตัวรับส่งบลูทูธรับงานเพิ่มไม่ไหว ลองตัดการเชื่อมต่ออุปกรณ์อื่นก่อน".into(),
            0x08 => "อุปกรณ์ไม่ตอบในเวลาที่กำหนด ลองอีกครั้ง".into(),
            0x09 => "อุปกรณ์เชื่อมต่ออยู่แล้ว".into(),
            0x0A => "บลูทูธกำลังทำงานอื่นอยู่ รอสักครู่แล้วลองอีกครั้ง".into(),
            0x0B => "ถูกปฏิเสธ".into(),
            0x0C => "ตัวรับส่งบลูทูธนี้ทำสิ่งนี้ไม่ได้".into(),
            0x0D => "ค่าที่ส่งไปไม่ถูกต้อง".into(),
            0x0E => "การเชื่อมต่อหลุดระหว่างทำงาน".into(),
            0x0F => "บลูทูธปิดอยู่ เปิดบลูทูธก่อน".into(),
            0x10 => "ยกเลิกแล้ว".into(),
            0x11 => "ไม่พบตัวรับส่งบลูทูธนี้ อาจถูกถอดออกไปแล้ว".into(),
            0x12 => "บลูทูธถูกปิดด้วยสวิตช์หรือโหมดเครื่องบิน".into(),
            0x13 => "อุปกรณ์นี้จับคู่ไว้แล้ว".into(),
            0x14 => "ไม่มีสิทธิ์ ต้องใช้สิทธิ์ผู้ดูแลระบบ".into(),
            n => format!("เกิดข้อผิดพลาดที่ระบบยังไม่รู้จัก (รหัส {n})"),
        }
    }
}

impl std::fmt::Debug for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} (0x{:02x})", self.english(), self.0)
    }
}

impl std::fmt::Display for Status {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.english())
    }
}

/// A controller's settings, one bit each (mgmt-api.txt, Read Controller Information's
/// Current_Settings).
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Settings(pub u32);

impl Settings {
    pub const POWERED: u32 = 1 << 0;
    pub const CONNECTABLE: u32 = 1 << 1;
    pub const FAST_CONNECTABLE: u32 = 1 << 2;
    pub const DISCOVERABLE: u32 = 1 << 3;
    pub const BONDABLE: u32 = 1 << 4;
    pub const LINK_SECURITY: u32 = 1 << 5;
    pub const SSP: u32 = 1 << 6;
    pub const BREDR: u32 = 1 << 7;
    pub const HS: u32 = 1 << 8;
    pub const LE: u32 = 1 << 9;
    pub const ADVERTISING: u32 = 1 << 10;
    pub const SECURE_CONN: u32 = 1 << 11;
    pub const DEBUG_KEYS: u32 = 1 << 12;
    pub const PRIVACY: u32 = 1 << 13;
    pub const CONFIGURATION: u32 = 1 << 14;
    pub const STATIC_ADDRESS: u32 = 1 << 15;
    pub const PHY_CONFIGURATION: u32 = 1 << 16;
    pub const WIDEBAND_SPEECH: u32 = 1 << 17;

    const NAMES: [&'static str; 18] = [
        "powered",
        "connectable",
        "fast-connectable",
        "discoverable",
        "bondable",
        "link-security",
        "ssp",
        "br/edr",
        "hs",
        "le",
        "advertising",
        "secure-conn",
        "debug-keys",
        "privacy",
        "configuration",
        "static-addr",
        "phy-configuration",
        "wideband-speech",
    ];

    pub fn has(self, bit: u32) -> bool {
        self.0 & bit != 0
    }

    /// The bits set, by name (unnamed ones as "bitN").
    pub fn names(self) -> Vec<String> {
        (0..32).filter(|i| self.0 & (1 << i) != 0).map(|i| Settings::NAMES.get(i).map(|s| s.to_string()).unwrap_or(format!("bit{i}"))).collect()
    }
}

impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}", self.names().join(" "))
    }
}

/// How the adapter answers pairing (mgmt-api.txt, Set IO Capability; Core Vol 3 Part C 5.2.2.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IoCapability {
    DisplayOnly = 0,
    DisplayYesNo = 1,
    KeyboardOnly = 2,
    NoInputNoOutput = 3,
    /// A computer: a screen to show a number and a keyboard to type one. Phai's default.
    KeyboardDisplay = 4,
}

/// Set Discoverable's mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Discoverable {
    Off = 0,
    /// Found by any device that looks.
    General = 1,
    /// Found only by devices that look for limited ones; needs a timeout.
    Limited = 2,
}

/// Set Local Name's name field (248 bytes of UTF-8 and its NUL) and short name (10 and its NUL).
pub const NAME_LEN: usize = 249;
pub const SHORT_NAME_LEN: usize = 11;

/// A command, as the kernel reads it.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    ReadVersion,
    ReadIndexList,
    ReadInfo,
    SetPowered(bool),
    /// The mode and how long, in seconds (0: until turned off).
    SetDiscoverable(Discoverable, u16),
    SetConnectable(bool),
    SetFastConnectable(bool),
    SetBondable(bool),
    SetSsp(bool),
    SetLe(bool),
    /// Major class (5 bits) and minor class (6 bits, in the byte's bits 2-7, as the class of device
    /// lays them).
    SetClass {
        major: u8,
        minor: u8,
    },
    SetLocalName {
        name: String,
        short: String,
    },
    LoadLinkKeys {
        debug: bool,
        keys: Vec<LinkKey>,
    },
    LoadLongTermKeys(Vec<LongTermKey>),
    LoadIrks(Vec<Irk>),
    Disconnect(Address, AddressType),
    GetConnections,
    /// The PIN's bytes (1 to 16).
    PinCodeReply(Address, AddressType, Vec<u8>),
    PinCodeNegReply(Address, AddressType),
    SetIoCapability(IoCapability),
    PairDevice(Address, AddressType, IoCapability),
    CancelPairDevice(Address, AddressType),
    /// The last: disconnect it as well.
    UnpairDevice(Address, AddressType, bool),
    UserConfirmReply(Address, AddressType),
    UserConfirmNegReply(Address, AddressType),
    UserPasskeyReply(Address, AddressType, u32),
    UserPasskeyNegReply(Address, AddressType),
    /// The address types to look for (Start Discovery's mask).
    StartDiscovery(u8),
    StopDiscovery(u8),
    /// The last: whether the name is known already (else the kernel asks the device for it).
    ConfirmName(Address, AddressType, bool),
    /// 0 off, 1 on, 2 only.
    SetSecureConn(u8),
    /// The last: 0 scan for it, 1 let it connect, 2 connect to it when seen.
    AddDevice(Address, AddressType, u8),
    RemoveDevice(Address, AddressType),
}

fn addr(out: &mut Vec<u8>, a: &Address, t: &AddressType) {
    out.extend_from_slice(&a.0);
    out.push(*t as u8);
}

/// A string in a fixed field: cut at a character's boundary so it fits with its NUL, then NULs.
pub fn fixed_str(out: &mut Vec<u8>, s: &str, len: usize) {
    let mut end = s.len().min(len - 1);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    out.extend_from_slice(&s.as_bytes()[..end]);
    out.resize(out.len() + len - end, 0);
}

/// A NUL-ended string from a fixed field (UTF-8; bytes that are not are shown as U+FFFD).
pub fn read_str(b: &[u8]) -> String {
    let end = b.iter().position(|&x| x == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

impl Command {
    pub fn opcode(&self) -> u16 {
        use Command::*;
        match self {
            ReadVersion => op::READ_VERSION,
            ReadIndexList => op::READ_INDEX_LIST,
            ReadInfo => op::READ_INFO,
            SetPowered(_) => op::SET_POWERED,
            SetDiscoverable(..) => op::SET_DISCOVERABLE,
            SetConnectable(_) => op::SET_CONNECTABLE,
            SetFastConnectable(_) => op::SET_FAST_CONNECTABLE,
            SetBondable(_) => op::SET_BONDABLE,
            SetSsp(_) => op::SET_SSP,
            SetLe(_) => op::SET_LE,
            SetClass { .. } => op::SET_DEV_CLASS,
            SetLocalName { .. } => op::SET_LOCAL_NAME,
            LoadLinkKeys { .. } => op::LOAD_LINK_KEYS,
            LoadLongTermKeys(_) => op::LOAD_LONG_TERM_KEYS,
            LoadIrks(_) => op::LOAD_IRKS,
            Disconnect(..) => op::DISCONNECT,
            GetConnections => op::GET_CONNECTIONS,
            PinCodeReply(..) => op::PIN_CODE_REPLY,
            PinCodeNegReply(..) => op::PIN_CODE_NEG_REPLY,
            SetIoCapability(_) => op::SET_IO_CAPABILITY,
            PairDevice(..) => op::PAIR_DEVICE,
            CancelPairDevice(..) => op::CANCEL_PAIR_DEVICE,
            UnpairDevice(..) => op::UNPAIR_DEVICE,
            UserConfirmReply(..) => op::USER_CONFIRM_REPLY,
            UserConfirmNegReply(..) => op::USER_CONFIRM_NEG_REPLY,
            UserPasskeyReply(..) => op::USER_PASSKEY_REPLY,
            UserPasskeyNegReply(..) => op::USER_PASSKEY_NEG_REPLY,
            StartDiscovery(_) => op::START_DISCOVERY,
            StopDiscovery(_) => op::STOP_DISCOVERY,
            ConfirmName(..) => op::CONFIRM_NAME,
            SetSecureConn(_) => op::SET_SECURE_CONN,
            AddDevice(..) => op::ADD_DEVICE,
            RemoveDevice(..) => op::REMOVE_DEVICE,
        }
    }

    /// The address a command is about, which its answer carries back.
    pub fn address(&self) -> Option<Address> {
        use Command::*;
        match self {
            Disconnect(a, _)
            | PinCodeReply(a, ..)
            | PinCodeNegReply(a, _)
            | PairDevice(a, ..)
            | CancelPairDevice(a, _)
            | UnpairDevice(a, ..)
            | UserConfirmReply(a, _)
            | UserConfirmNegReply(a, _)
            | UserPasskeyReply(a, ..)
            | UserPasskeyNegReply(a, _)
            | ConfirmName(a, ..)
            | AddDevice(a, ..)
            | RemoveDevice(a, _) => Some(*a),
            _ => None,
        }
    }

    pub fn params(&self) -> Vec<u8> {
        use Command::*;
        let mut p = Vec::new();
        match self {
            ReadVersion | ReadIndexList | ReadInfo | GetConnections => {}
            SetPowered(b) | SetConnectable(b) | SetFastConnectable(b) | SetBondable(b) | SetSsp(b) | SetLe(b) => p.push(*b as u8),
            SetDiscoverable(m, t) => {
                p.push(*m as u8);
                p.extend_from_slice(&t.to_le_bytes());
            }
            SetClass { major, minor } => p.extend_from_slice(&[*major, *minor]),
            SetLocalName { name, short } => {
                fixed_str(&mut p, name, NAME_LEN);
                fixed_str(&mut p, short, SHORT_NAME_LEN);
            }
            LoadLinkKeys { debug, keys } => {
                p.push(*debug as u8);
                p.extend_from_slice(&(keys.len() as u16).to_le_bytes());
                keys.iter().for_each(|k| k.encode(&mut p));
            }
            LoadLongTermKeys(keys) => {
                p.extend_from_slice(&(keys.len() as u16).to_le_bytes());
                keys.iter().for_each(|k| k.encode(&mut p));
            }
            LoadIrks(keys) => {
                p.extend_from_slice(&(keys.len() as u16).to_le_bytes());
                keys.iter().for_each(|k| k.encode(&mut p));
            }
            Disconnect(a, t) | PinCodeNegReply(a, t) | CancelPairDevice(a, t) | UserConfirmReply(a, t) | UserConfirmNegReply(a, t) | UserPasskeyNegReply(a, t) | RemoveDevice(a, t) => {
                addr(&mut p, a, t)
            }
            PinCodeReply(a, t, pin) => {
                addr(&mut p, a, t);
                let n = pin.len().min(16);
                p.push(n as u8);
                p.extend_from_slice(&pin[..n]);
                p.resize(p.len() + 16 - n, 0);
            }
            SetIoCapability(c) => p.push(*c as u8),
            PairDevice(a, t, c) => {
                addr(&mut p, a, t);
                p.push(*c as u8);
            }
            UnpairDevice(a, t, d) | ConfirmName(a, t, d) => {
                addr(&mut p, a, t);
                p.push(*d as u8);
            }
            UserPasskeyReply(a, t, k) => {
                addr(&mut p, a, t);
                p.extend_from_slice(&k.to_le_bytes());
            }
            StartDiscovery(m) | StopDiscovery(m) => p.push(*m),
            SetSecureConn(m) => p.push(*m),
            AddDevice(a, t, action) => {
                addr(&mut p, a, t);
                p.push(*action);
            }
        }
        p
    }

    /// The whole packet for a controller (or INDEX_NONE).
    pub fn encode(&self, index: u16) -> Vec<u8> {
        packet(self.opcode(), index, &self.params())
    }
}

/// A packet: header and parameters.
pub fn packet(code: u16, index: u16, params: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(HEADER + params.len());
    v.extend_from_slice(&code.to_le_bytes());
    v.extend_from_slice(&index.to_le_bytes());
    v.extend_from_slice(&(params.len() as u16).to_le_bytes());
    v.extend_from_slice(params);
    v
}

/// An event from the kernel.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    CommandComplete {
        opcode: u16,
        status: Status,
        params: Vec<u8>,
    },
    CommandStatus {
        opcode: u16,
        status: Status,
    },
    ControllerError(u8),
    IndexAdded,
    IndexRemoved,
    NewSettings(Settings),
    ClassChanged(u32),
    LocalNameChanged {
        name: String,
        short: String,
    },
    /// `store`: the key belongs to a bonding and is to be kept (Store_Hint).
    NewLinkKey {
        store: bool,
        key: LinkKey,
    },
    NewLongTermKey {
        store: bool,
        key: LongTermKey,
    },
    DeviceConnected {
        address: Address,
        kind: AddressType,
        flags: u32,
        eir: Vec<u8>,
    },
    DeviceDisconnected {
        address: Address,
        kind: AddressType,
        reason: u8,
    },
    ConnectFailed {
        address: Address,
        kind: AddressType,
        status: Status,
    },
    PinCodeRequest {
        address: Address,
        kind: AddressType,
        secure: bool,
    },
    /// `hint`: only a yes or no is asked, no number to compare (Confirm_Hint).
    UserConfirmRequest {
        address: Address,
        kind: AddressType,
        hint: bool,
        value: u32,
    },
    UserPasskeyRequest {
        address: Address,
        kind: AddressType,
    },
    AuthFailed {
        address: Address,
        kind: AddressType,
        status: Status,
    },
    /// `rssi` in dBm, 127 when not known.
    DeviceFound {
        address: Address,
        kind: AddressType,
        rssi: i8,
        flags: u32,
        eir: Vec<u8>,
    },
    Discovering {
        kinds: u8,
        on: bool,
    },
    DeviceUnpaired {
        address: Address,
        kind: AddressType,
    },
    PasskeyNotify {
        address: Address,
        kind: AddressType,
        passkey: u32,
        entered: u8,
    },
    /// `random`: the address the device used while pairing (00:00:00:00:00:00 if none); the key
    /// carries its identity address.
    NewIrk {
        store: bool,
        random: Address,
        key: Irk,
    },
    /// An event Phai does not use, by its code.
    Other(u16),
}

/// Device Found's flags.
pub const FOUND_CONFIRM_NAME: u32 = 0x01;
pub const FOUND_LEGACY_PAIRING: u32 = 0x02;
pub const FOUND_NOT_CONNECTABLE: u32 = 0x04;
pub const FOUND_NAME_REQUEST_FAILED: u32 = 0x10;

/// Why a packet could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Malformed(pub &'static str);

fn u16le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32le(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn addr_at(p: &[u8]) -> Result<(Address, AddressType), Malformed> {
    if p.len() < 7 {
        return Err(Malformed("too short for an address"));
    }
    Ok((Address::from_wire(p), AddressType::from_u8(p[6]).ok_or(Malformed("unknown address type"))?))
}

/// An event read: its controller's index and what it says. Parameters longer than this program
/// knows (a later kernel's) are fine; shorter ones, or a length that is not the packet's, are not.
pub fn decode(b: &[u8]) -> Result<(u16, Event), Malformed> {
    if b.len() < HEADER {
        return Err(Malformed("shorter than a header"));
    }
    let (code, index, len) = (u16le(b, 0), u16le(b, 2), u16le(b, 4) as usize);
    if b.len() != HEADER + len {
        return Err(Malformed("length is not the packet's"));
    }
    let p = &b[HEADER..];
    let need = |n: usize| if p.len() < n { Err(Malformed("parameters too short")) } else { Ok(()) };
    let e = match code {
        ev::CMD_COMPLETE => {
            need(3)?;
            Event::CommandComplete { opcode: u16le(p, 0), status: Status(p[2]), params: p[3..].to_vec() }
        }
        ev::CMD_STATUS => {
            need(3)?;
            Event::CommandStatus { opcode: u16le(p, 0), status: Status(p[2]) }
        }
        ev::CONTROLLER_ERROR => {
            need(1)?;
            Event::ControllerError(p[0])
        }
        ev::INDEX_ADDED => Event::IndexAdded,
        ev::INDEX_REMOVED => Event::IndexRemoved,
        ev::NEW_SETTINGS => {
            need(4)?;
            Event::NewSettings(Settings(u32le(p, 0)))
        }
        ev::CLASS_CHANGED => {
            need(3)?;
            Event::ClassChanged(u32le(&[p[0], p[1], p[2], 0], 0))
        }
        ev::LOCAL_NAME_CHANGED => {
            need(NAME_LEN + SHORT_NAME_LEN)?;
            Event::LocalNameChanged { name: read_str(&p[..NAME_LEN]), short: read_str(&p[NAME_LEN..NAME_LEN + SHORT_NAME_LEN]) }
        }
        ev::NEW_LINK_KEY => {
            need(1 + LINK_KEY_LEN)?;
            Event::NewLinkKey { store: p[0] != 0, key: LinkKey::decode(&p[1..]).ok_or(Malformed("link key"))? }
        }
        ev::NEW_LONG_TERM_KEY => {
            need(1 + LTK_LEN)?;
            Event::NewLongTermKey { store: p[0] != 0, key: LongTermKey::decode(&p[1..]).ok_or(Malformed("long term key"))? }
        }
        ev::DEVICE_CONNECTED | ev::DEVICE_FOUND => {
            let found = code == ev::DEVICE_FOUND;
            let at = if found { 8 } else { 7 };
            need(at + 6)?;
            let (address, kind) = addr_at(p)?;
            let flags = u32le(p, at);
            let n = u16le(p, at + 4) as usize;
            let eir = p.get(at + 6..at + 6 + n).ok_or(Malformed("EIR longer than the packet"))?.to_vec();
            if found {
                Event::DeviceFound { address, kind, rssi: p[7] as i8, flags, eir }
            } else {
                Event::DeviceConnected { address, kind, flags, eir }
            }
        }
        ev::DEVICE_DISCONNECTED => {
            // the kernels before 3.5 sent no reason
            let (address, kind) = addr_at(p)?;
            Event::DeviceDisconnected { address, kind, reason: p.get(7).copied().unwrap_or(0) }
        }
        ev::CONNECT_FAILED | ev::AUTH_FAILED | ev::PIN_CODE_REQUEST => {
            need(8)?;
            let (address, kind) = addr_at(p)?;
            match code {
                ev::CONNECT_FAILED => Event::ConnectFailed { address, kind, status: Status(p[7]) },
                ev::AUTH_FAILED => Event::AuthFailed { address, kind, status: Status(p[7]) },
                _ => Event::PinCodeRequest { address, kind, secure: p[7] != 0 },
            }
        }
        ev::USER_CONFIRM_REQUEST => {
            need(12)?;
            let (address, kind) = addr_at(p)?;
            Event::UserConfirmRequest { address, kind, hint: p[7] != 0, value: u32le(p, 8) }
        }
        ev::USER_PASSKEY_REQUEST => {
            let (address, kind) = addr_at(p)?;
            Event::UserPasskeyRequest { address, kind }
        }
        ev::DISCOVERING => {
            need(2)?;
            Event::Discovering { kinds: p[0], on: p[1] != 0 }
        }
        ev::DEVICE_UNPAIRED => {
            let (address, kind) = addr_at(p)?;
            Event::DeviceUnpaired { address, kind }
        }
        ev::PASSKEY_NOTIFY => {
            need(12)?;
            let (address, kind) = addr_at(p)?;
            Event::PasskeyNotify { address, kind, passkey: u32le(p, 7), entered: p[11] }
        }
        ev::NEW_IRK => {
            need(7 + IRK_LEN)?;
            Event::NewIrk { store: p[0] != 0, random: Address::from_wire(&p[1..]), key: Irk::decode(&p[7..]).ok_or(Malformed("identity resolving key"))? }
        }
        other => Event::Other(other),
    };
    Ok((index, e))
}

/// Read Management Version Information's answer: the version and revision.
pub fn read_version(p: &[u8]) -> Option<(u8, u16)> {
    (p.len() >= 3).then(|| (p[0], u16le(p, 1)))
}

/// Read Controller Index List's answer: the indexes, as many as the count says and the packet
/// holds.
pub fn read_index_list(p: &[u8]) -> Vec<u16> {
    if p.len() < 2 {
        return vec![];
    }
    let n = u16le(p, 0) as usize;
    p[2..].chunks_exact(2).take(n).map(|c| u16le(c, 0)).collect()
}

/// Read Controller Information's answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    pub address: Address,
    /// The HCI version (Bluetooth Assigned Numbers: 6 is 4.0, 9 is 5.0).
    pub version: u8,
    pub manufacturer: u16,
    pub supported: Settings,
    pub current: Settings,
    pub class: u32,
    pub name: String,
    pub short_name: String,
}

pub const INFO_LEN: usize = 6 + 1 + 2 + 4 + 4 + 3 + NAME_LEN + SHORT_NAME_LEN;

pub fn read_info(p: &[u8]) -> Option<Info> {
    if p.len() < INFO_LEN {
        return None;
    }
    Some(Info {
        address: Address::from_wire(p),
        version: p[6],
        manufacturer: u16le(p, 7),
        supported: Settings(u32le(p, 9)),
        current: Settings(u32le(p, 13)),
        class: u32le(&[p[17], p[18], p[19], 0], 0),
        name: read_str(&p[20..20 + NAME_LEN]),
        short_name: read_str(&p[20 + NAME_LEN..INFO_LEN]),
    })
}

/// Get Connections' answer: each connection's address and type.
pub fn read_connections(p: &[u8]) -> Vec<(Address, AddressType)> {
    if p.len() < 2 {
        return vec![];
    }
    let n = u16le(p, 0) as usize;
    p[2..].chunks_exact(7).take(n).filter_map(|c| Some((Address::from_wire(c), AddressType::from_u8(c[6])?))).collect()
}

/// The HCI version's name (Bluetooth Assigned Numbers, "Core Specification Version").
pub fn version_name(v: u8) -> &'static str {
    match v {
        0 => "1.0b",
        1 => "1.1",
        2 => "1.2",
        3 => "2.0",
        4 => "2.1",
        5 => "3.0",
        6 => "4.0",
        7 => "4.1",
        8 => "4.2",
        9 => "5.0",
        10 => "5.1",
        11 => "5.2",
        12 => "5.3",
        13 => "5.4",
        14 => "6.0",
        15 => "6.1",
        _ => "?",
    }
}

/// Why a connection ended (Device Disconnected's Reason).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reason(pub u8);

impl Reason {
    pub fn english(self) -> &'static str {
        match self.0 {
            1 => "connection timed out",
            2 => "disconnected here",
            3 => "disconnected by the device",
            4 => "authentication failed",
            5 => "disconnected here to suspend",
            _ => "unspecified",
        }
    }

    pub fn thai(self) -> &'static str {
        match self.0 {
            1 => "สัญญาณหาย อุปกรณ์อาจอยู่ไกลเกินไป",
            2 => "ตัดการเชื่อมต่อจากเครื่องนี้",
            3 => "อุปกรณ์ตัดการเชื่อมต่อเอง",
            4 => "ตรวจสอบสิทธิ์ไม่ผ่าน",
            5 => "ตัดการเชื่อมต่อเพราะเครื่องพักหน้าจอ",
            _ => "การเชื่อมต่อสิ้นสุด",
        }
    }
}
