//! The controller: what a Bluetooth controller answers its host over HCI (Core Vol 4 Part E 7),
//! and the pretend remote devices on the other side of its radio. No I/O: packets from the host
//! go in with [`Controller::feed`], packets to it come out of [`Controller::pop_due`] at their
//! time, and the clock (milliseconds, monotonic) is the caller's, so every path is tested with
//! bytes on any machine.
//!
//! The link layers (LMP, LL) are not spoken: as the controller, this program decides what the
//! remote's link manager would have said (its features, its IO capabilities, the link key it
//! agreed) and tells the host in events. Above HCI, the remote's L2CAP, SDP, HIDP, ATT and SMP
//! run in ACL data, as a real device's would.

use crate::att;
use crate::hci::{self, ev, Bdaddr, Packet, Reassembly};
use crate::hid;
use crate::l2cap::{self, Signaling};
use crate::sdp;
use crate::smp::{self, Ltk, Responder, Step};
use crate::speaker::Speaker;
use phai_a2dp::a2dp::AVDTP_PSM;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

/// HCI error codes (Vol 1 Part F 1.3).
pub mod status {
    pub const SUCCESS: u8 = 0x00;
    pub const UNKNOWN_COMMAND: u8 = 0x01;
    pub const UNKNOWN_CONNECTION: u8 = 0x02;
    pub const PAGE_TIMEOUT: u8 = 0x04;
    pub const AUTH_FAILURE: u8 = 0x05;
    pub const PIN_OR_KEY_MISSING: u8 = 0x06;
    pub const CONNECTION_EXISTS: u8 = 0x0b;
    pub const DISALLOWED: u8 = 0x0c;
    pub const INVALID_PARAMS: u8 = 0x12;
    pub const REMOTE_USER_TERMINATED: u8 = 0x13;
    pub const LOCAL_HOST_TERMINATED: u8 = 0x16;
}

/// One command this controller knows: opcode, name (for the log), its bit in the Supported
/// Commands table (Vol 4 Part E 6.27: octet, bit).
pub struct Known {
    pub opcode: u16,
    pub name: &'static str,
    pub bit: (u8, u8),
}

macro_rules! known {
    ($(($ogf:expr, $ocf:expr, $name:expr, $o:expr, $b:expr)),* $(,)?) => {
        pub const KNOWN: &[Known] = &[$(Known { opcode: ($ogf << 10) | $ocf, name: $name, bit: ($o, $b) }),*];
    };
}

known![
    (1, 0x0001, "Inquiry", 0, 0),
    (1, 0x0002, "Inquiry Cancel", 0, 1),
    (1, 0x0005, "Create Connection", 0, 4),
    (1, 0x0006, "Disconnect", 0, 5),
    (1, 0x0008, "Create Connection Cancel", 0, 7),
    (1, 0x0009, "Accept Connection Request", 1, 0),
    (1, 0x000a, "Reject Connection Request", 1, 1),
    (1, 0x000b, "Link Key Request Reply", 1, 2),
    (1, 0x000c, "Link Key Request Negative Reply", 1, 3),
    (1, 0x000d, "PIN Code Request Reply", 1, 4),
    (1, 0x000e, "PIN Code Request Negative Reply", 1, 5),
    (1, 0x000f, "Change Connection Packet Type", 1, 6),
    (1, 0x0011, "Authentication Requested", 1, 7),
    (1, 0x0013, "Set Connection Encryption", 2, 0),
    (1, 0x0019, "Remote Name Request", 2, 3),
    (1, 0x001a, "Remote Name Request Cancel", 2, 4),
    (1, 0x001b, "Read Remote Supported Features", 2, 5),
    (1, 0x001c, "Read Remote Extended Features", 2, 6),
    (1, 0x001d, "Read Remote Version Information", 2, 7),
    (1, 0x001f, "Read Clock Offset", 3, 0),
    (1, 0x002b, "IO Capability Request Reply", 18, 7),
    (1, 0x002c, "User Confirmation Request Reply", 19, 0),
    (1, 0x002d, "User Confirmation Request Negative Reply", 19, 1),
    (1, 0x002e, "User Passkey Request Reply", 19, 2),
    (1, 0x002f, "User Passkey Request Negative Reply", 19, 3),
    (1, 0x0034, "IO Capability Request Negative Reply", 20, 3),
    (2, 0x0009, "Role Discovery", 4, 7),
    (2, 0x000c, "Read Link Policy Settings", 5, 1),
    (2, 0x000d, "Write Link Policy Settings", 5, 2),
    (2, 0x000e, "Read Default Link Policy Settings", 5, 3),
    (2, 0x000f, "Write Default Link Policy Settings", 5, 4),
    (3, 0x0001, "Set Event Mask", 5, 6),
    (3, 0x0003, "Reset", 5, 7),
    (3, 0x0005, "Set Event Filter", 6, 0),
    (3, 0x0008, "Flush", 6, 1),
    (3, 0x0009, "Read PIN Type", 6, 2),
    (3, 0x000a, "Write PIN Type", 6, 3),
    (3, 0x000d, "Read Stored Link Key", 6, 5),
    (3, 0x0012, "Delete Stored Link Key", 6, 7),
    (3, 0x0013, "Write Local Name", 7, 0),
    (3, 0x0014, "Read Local Name", 7, 1),
    (3, 0x0015, "Read Connection Accept Timeout", 7, 2),
    (3, 0x0016, "Write Connection Accept Timeout", 7, 3),
    (3, 0x0017, "Read Page Timeout", 7, 4),
    (3, 0x0018, "Write Page Timeout", 7, 5),
    (3, 0x0019, "Read Scan Enable", 7, 6),
    (3, 0x001a, "Write Scan Enable", 7, 7),
    (3, 0x001b, "Read Page Scan Activity", 8, 0),
    (3, 0x001c, "Write Page Scan Activity", 8, 1),
    (3, 0x001d, "Read Inquiry Scan Activity", 8, 2),
    (3, 0x001e, "Write Inquiry Scan Activity", 8, 3),
    (3, 0x001f, "Read Authentication Enable", 8, 4),
    (3, 0x0020, "Write Authentication Enable", 8, 5),
    (3, 0x0023, "Read Class of Device", 9, 0),
    (3, 0x0024, "Write Class of Device", 9, 1),
    (3, 0x0025, "Read Voice Setting", 9, 2),
    (3, 0x0026, "Write Voice Setting", 9, 3),
    (3, 0x002d, "Read Transmit Power Level", 10, 2),
    (3, 0x0036, "Read Link Supervision Timeout", 11, 0),
    (3, 0x0037, "Write Link Supervision Timeout", 11, 1),
    (3, 0x0038, "Read Number of Supported IAC", 11, 2),
    (3, 0x0039, "Read Current IAC LAP", 11, 3),
    (3, 0x003a, "Write Current IAC LAP", 11, 4),
    (3, 0x0042, "Read Inquiry Scan Type", 12, 4),
    (3, 0x0043, "Write Inquiry Scan Type", 12, 5),
    (3, 0x0044, "Read Inquiry Mode", 12, 6),
    (3, 0x0045, "Write Inquiry Mode", 12, 7),
    (3, 0x0046, "Read Page Scan Type", 13, 0),
    (3, 0x0047, "Write Page Scan Type", 13, 1),
    (3, 0x0051, "Read Extended Inquiry Response", 17, 0),
    (3, 0x0052, "Write Extended Inquiry Response", 17, 1),
    (3, 0x0055, "Read Simple Pairing Mode", 17, 5),
    (3, 0x0056, "Write Simple Pairing Mode", 17, 6),
    (3, 0x0058, "Read Inquiry Response Transmit Power Level", 18, 0),
    (3, 0x0063, "Set Event Mask Page 2", 22, 2),
    (3, 0x006c, "Read LE Host Support", 24, 5),
    (3, 0x006d, "Write LE Host Support", 24, 6),
    (4, 0x0001, "Read Local Version Information", 14, 3),
    (4, 0x0002, "Read Local Supported Commands", 14, 4),
    (4, 0x0003, "Read Local Supported Features", 14, 5),
    (4, 0x0004, "Read Local Extended Features", 14, 6),
    (4, 0x0005, "Read Buffer Size", 14, 7),
    (4, 0x0009, "Read BD_ADDR", 15, 1),
    (5, 0x0005, "Read RSSI", 15, 5),
    (5, 0x0008, "Read Encryption Key Size", 20, 4),
    (8, 0x0001, "LE Set Event Mask", 25, 0),
    (8, 0x0002, "LE Read Buffer Size", 25, 1),
    (8, 0x0003, "LE Read Local Supported Features", 25, 2),
    (8, 0x0005, "LE Set Random Address", 25, 4),
    (8, 0x0006, "LE Set Advertising Parameters", 25, 5),
    (8, 0x0007, "LE Read Advertising Physical Channel Tx Power", 25, 6),
    (8, 0x0008, "LE Set Advertising Data", 25, 7),
    (8, 0x0009, "LE Set Scan Response Data", 26, 0),
    (8, 0x000a, "LE Set Advertising Enable", 26, 1),
    (8, 0x000b, "LE Set Scan Parameters", 26, 2),
    (8, 0x000c, "LE Set Scan Enable", 26, 3),
    (8, 0x000d, "LE Create Connection", 26, 4),
    (8, 0x000e, "LE Create Connection Cancel", 26, 5),
    (8, 0x000f, "LE Read Filter Accept List Size", 26, 6),
    (8, 0x0010, "LE Clear Filter Accept List", 26, 7),
    (8, 0x0011, "LE Add Device To Filter Accept List", 27, 0),
    (8, 0x0012, "LE Remove Device From Filter Accept List", 27, 1),
    (8, 0x0013, "LE Connection Update", 27, 2),
    (8, 0x0016, "LE Read Remote Features", 27, 5),
    (8, 0x0017, "LE Encrypt", 27, 6),
    (8, 0x0018, "LE Rand", 27, 7),
    (8, 0x0019, "LE Enable Encryption", 28, 0),
    (8, 0x001a, "LE Long Term Key Request Reply", 28, 1),
    (8, 0x001b, "LE Long Term Key Request Negative Reply", 28, 2),
    (8, 0x001c, "LE Read Supported States", 28, 3),
];

pub fn name(opcode: u16) -> &'static str {
    KNOWN.iter().find(|k| k.opcode == opcode).map(|k| k.name).unwrap_or("?")
}

/// The Supported Commands table (64 octets) for the commands in [`KNOWN`].
pub fn supported_commands() -> [u8; 64] {
    let mut t = [0u8; 64];
    for k in KNOWN {
        t[k.bit.0 as usize] |= 1 << k.bit.1;
    }
    t
}

/// LMP features page 0 (Vol 2 Part C 3.3): encryption; RSSI with inquiry results; LE
/// (controller); Extended Inquiry Response, simultaneous LE and BR/EDR, Secure Simple Pairing,
/// non-flushable packet boundary flag; extended features. No role switch, sniff or SCO: the
/// host then asks for none of them.
pub const LOCAL_FEATURES: [u8; 8] = [0x04, 0x00, 0x00, 0x40, 0x40, 0x00, 0x4b, 0x80];
/// A classic keyboard's: encryption, EIR, SSP, extended features.
pub const KEYBOARD_FEATURES: [u8; 8] = [0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x09, 0x80];
/// LE features (Vol 6 Part B 4.6): LE Encryption only.
pub const LE_FEATURES: [u8; 8] = [0x01, 0, 0, 0, 0, 0, 0, 0];

/// Bluetooth Core 4.2 (HCI and LMP version 8); company 0x05F1 (The Linux Foundation).
pub const VERSION: u8 = 0x08;
pub const MANUFACTURER: u16 = 0x05f1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A classic (BR/EDR) keyboard: HIDP over L2CAP.
    Keyboard,
    /// An LE mouse: HID over GATT.
    Mouse,
    /// A classic speaker: A2DP's sink.
    Speaker,
}

impl Kind {
    pub fn classic(self) -> bool {
        self != Kind::Mouse
    }
}

/// How the keyboard pairs (Secure Simple Pairing's association models, Vol 3 Part C 5.2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pairing {
    /// NoInputNoOutput: Just Works.
    JustWorks,
    /// KeyboardOnly: the host shows six digits, typed on the keyboard (Passkey Entry).
    Passkey,
}

pub struct Remote {
    pub kind: Kind,
    pub addr: Bdaddr,
    pub name: String,
    pub in_range: bool,
    pub pairing: Pairing,
    /// The link key this device keeps (classic) and its type.
    pub link_key: Option<([u8; 16], u8)>,
    /// The LTK it handed out (LE).
    pub ltk: Option<Ltk>,
    /// The mouse's GATT database (kept across connections: CCCDs of a bonded client persist,
    /// Vol 3 Part G 3.3.3.3).
    pub gatt: Option<att::Server>,
}

impl Remote {
    pub fn keyboard(addr: Bdaddr, name: &str) -> Remote {
        Remote { kind: Kind::Keyboard, addr, name: name.into(), in_range: true, pairing: Pairing::JustWorks, link_key: None, ltk: None, gatt: None }
    }

    pub fn speaker(addr: Bdaddr, name: &str) -> Remote {
        Remote { kind: Kind::Speaker, ..Remote::keyboard(addr, name) }
    }

    pub fn mouse(addr: Bdaddr, name: &str) -> Remote {
        let db = att::Db::mouse(name, hid::MOUSE_MAP, PNP, 85);
        Remote { kind: Kind::Mouse, addr, name: name.into(), in_range: true, pairing: Pairing::JustWorks, link_key: None, ltk: None, gatt: Some(att::Server::new(db)) }
    }

    /// Class of Device (Assigned Numbers 2.8): peripheral, keyboard / pointing device.
    pub fn class(&self) -> [u8; 3] {
        match self.kind {
            Kind::Keyboard => [0x40, 0x05, 0x00],
            Kind::Mouse => [0x80, 0x05, 0x00],
            // Rendering and Audio; Audio/Video, a loudspeaker
            Kind::Speaker => [0x14, 0x04, 0x24],
        }
    }

    /// The keyboard's EIR (Vol 3 Part C 8): its whole name, its services, 240 bytes.
    pub fn eir(&self) -> [u8; 240] {
        let mut e = Vec::new();
        let name = self.name.as_bytes();
        let n = name.len().min(200);
        e.push(n as u8 + 1);
        e.push(0x09);
        e.extend_from_slice(&name[..n]);
        e.extend_from_slice(&[5, 0x03]);
        e.extend_from_slice(&if self.kind == Kind::Speaker { sdp::AUDIO_SINK } else { sdp::HID_SERVICE }.to_le_bytes());
        e.extend_from_slice(&sdp::PNP_SERVICE.to_le_bytes());
        let mut out = [0u8; 240];
        out[..e.len()].copy_from_slice(&e);
        out
    }

    /// The mouse's advertising data (Vol 3 Part C 11, Supplement Part A): flags (LE General
    /// Discoverable, BR/EDR not supported), appearance Mouse (0x03C2), HID service, name.
    pub fn adv_data(&self) -> Vec<u8> {
        let mut a = vec![2, 0x01, 0x06, 3, 0x19, 0xc2, 0x03, 3, 0x03, 0x12, 0x18];
        let name = self.name.as_bytes();
        let room = 31 - a.len() - 2;
        let (t, n) = if name.len() > room { (0x08, room) } else { (0x09, name.len()) };
        a.push(n as u8 + 1);
        a.push(t);
        a.extend_from_slice(&name[..n]);
        a
    }

    /// The scan response: its TX power (Supplement Part A 1.5), 0 dBm.
    pub fn scan_response(&self) -> Vec<u8> {
        vec![2, 0x0a, 0x00]
    }

    pub fn hid_info(&self) -> sdp::HidInfo {
        sdp::HidInfo {
            name: self.name.clone(),
            subclass: 0x40,
            descriptor: hid::KEYBOARD_MAP.to_vec(),
            vendor: PNP.0,
            product: PNP.1,
            version: PNP.2,
            reconnect_initiate: true,
            normally_connectable: false,
        }
    }
}

/// The pretend devices' USB-IF vendor id, product, version (Device ID / PnP ID).
pub const PNP: (u16, u16, u16) = (0x1d6b, 0x0b70, 0x0100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Auth {
    None,
    /// Link Key Request sent.
    WaitKey,
    /// IO Capability Request sent.
    WaitIo,
    /// User Confirmation Request sent.
    WaitConfirm,
    /// User Passkey Request sent.
    WaitPasskey,
    /// PIN Code Request sent.
    WaitPin,
}

struct Conn {
    handle: u16,
    remote: usize,
    le: bool,
    authenticated: bool,
    encrypted: bool,
    auth: Auth,
    /// The host's IO capability and authentication requirements (IO Capability Request Reply).
    host_io: (u8, u8),
    reasm: Reassembly,
    sig: Signaling,
    smp: Option<Responder>,
    /// The device called the host: it proves itself and opens the channels.
    called: bool,
}

#[derive(Debug, Clone, Copy)]
struct LeConnecting {
    /// Initiator Filter Policy 1: whoever on the filter accept list is seen first.
    accept_list: bool,
    peer: (u8, Bdaddr),
    own_type: u8,
}

#[derive(Debug, Clone, Copy)]
struct Inquiry {
    results_at: u64,
    end_at: u64,
    sent: bool,
}

pub struct Controller {
    pub addr: Bdaddr,
    name: Vec<u8>,
    class: [u8; 3],
    scan_enable: u8,
    ssp: u8,
    le_host: u8,
    inquiry_mode: u8,
    random_addr: Bdaddr,
    le_scan: bool,
    /// LE_Scan_Type 1: the scanner asks each advertiser for its scan response.
    le_scan_active: bool,
    next_adv: u64,
    accept_list: Vec<(u8, Bdaddr)>,
    le_connecting: Option<LeConnecting>,
    /// The device whose Connection Request the host has not answered.
    calling: Option<Bdaddr>,
    inquiry: Option<Inquiry>,
    conns: Vec<Conn>,
    next_handle: u16,
    pub remotes: Vec<Remote>,
    out: BinaryHeap<Reverse<(u64, u64, Vec<u8>)>>,
    seq: u64,
    now: u64,
    /// Lines for the person running it (what happened, in English as console text is).
    pub log: Vec<String>,
    /// Every command logged, not only the interesting ones.
    pub verbose: bool,
    rng: u64,
    /// Opcodes answered with Unknown HCI Command.
    pub unknown: Vec<u16>,
    /// Key events the keyboard has sent (for the scenario's waiting).
    pub sent_reports: usize,
    /// The keyboard's LEDs as the host last set them.
    pub leds: Option<u8>,
    /// Pairings that finished, by address (for the scenario's waiting).
    pub paired: Vec<Bdaddr>,
    /// The speaker's AVDTP and what it heard.
    pub speaker: Speaker,
}

/// More queued packets than this and the host is not reading: the oldest are kept, new ones
/// dropped (a controller's buffers are finite too).
pub const MAX_QUEUE: usize = 4096;

impl Controller {
    pub fn new(addr: Bdaddr, seed: u64) -> Controller {
        Controller {
            addr,
            name: vec![0; 248],
            class: [0; 3],
            scan_enable: 0,
            ssp: 0,
            le_host: 0,
            inquiry_mode: 0,
            random_addr: Bdaddr::default(),
            le_scan: false,
            le_scan_active: false,
            next_adv: 0,
            accept_list: Vec::new(),
            le_connecting: None,
            calling: None,
            inquiry: None,
            conns: Vec::new(),
            next_handle: 0x0001,
            remotes: Vec::new(),
            out: BinaryHeap::new(),
            seq: 0,
            now: 0,
            log: Vec::new(),
            verbose: false,
            rng: seed | 1,
            unknown: Vec::new(),
            sent_reports: 0,
            leds: None,
            paired: Vec::new(),
            speaker: Speaker::default(),
        }
    }

    fn random(&mut self) -> u64 {
        // xorshift64*: enough for nonces nobody attacks
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        self.rng.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn random16(&mut self) -> [u8; 16] {
        let mut r = [0u8; 16];
        r[..8].copy_from_slice(&self.random().to_le_bytes());
        r[8..].copy_from_slice(&self.random().to_le_bytes());
        r
    }

    fn say(&mut self, s: String) {
        if self.log.len() < 10_000 {
            self.log.push(s);
        }
    }

    /// A packet to the host after `delay` ms (packets due at the same time keep their order).
    fn send(&mut self, delay: u64, p: Vec<u8>) {
        if self.out.len() >= MAX_QUEUE {
            return;
        }
        self.seq += 1;
        self.out.push(Reverse((self.now + delay, self.seq, p)));
    }

    /// The next packet due by `now`.
    pub fn pop_due(&mut self, now: u64) -> Option<Vec<u8>> {
        if self.out.peek().is_some_and(|Reverse((t, _, _))| *t <= now) {
            return self.out.pop().map(|Reverse((_, _, p))| p);
        }
        None
    }

    /// When the next packet is due.
    pub fn next_due(&self) -> Option<u64> {
        self.out.peek().map(|Reverse((t, _, _))| *t)
    }

    fn complete(&mut self, opcode: u16, ret: &[u8]) {
        self.send(0, hci::cmd_complete(opcode, ret));
    }

    fn ok(&mut self, opcode: u16) {
        self.complete(opcode, &[status::SUCCESS]);
    }

    fn status(&mut self, st: u8, opcode: u16) {
        self.send(0, hci::cmd_status(st, opcode));
    }

    fn conn_by_handle(&self, h: u16) -> Option<usize> {
        self.conns.iter().position(|c| c.handle == h)
    }

    fn conn_by_addr(&self, a: Bdaddr, le: bool) -> Option<usize> {
        self.conns.iter().position(|c| c.le == le && self.remotes[c.remote].addr == a)
    }

    fn remote_by_addr(&self, a: Bdaddr) -> Option<usize> {
        self.remotes.iter().position(|r| r.addr == a)
    }

    /// One packet from the host, at `now`.
    pub fn feed(&mut self, bytes: &[u8], now: u64) {
        self.now = now;
        match hci::parse(bytes) {
            Ok(Packet::Command { opcode, params }) => self.command(opcode, &params),
            Ok(Packet::Acl { handle, pb, data, .. }) => self.acl(handle, pb, &data),
            Ok(Packet::Vendor(b)) => self.say(format!("vendor packet from the host: {b:02x?}")),
            Ok(Packet::Event { code, .. }) => self.say(format!("an event (0x{code:02x}) from the host: dropped")),
            Ok(Packet::Other { kind, .. }) => self.say(format!("a packet of type 0x{kind:02x} from the host: not spoken here")),
            Err(e) => self.say(format!("a broken packet from the host: {e}")),
        }
    }

    /// What happens with time: inquiry results, advertising, connections waiting for a device.
    pub fn tick(&mut self, now: u64) {
        self.now = now;
        if let Some(mut q) = self.inquiry {
            if !q.sent && now >= q.results_at {
                q.sent = true;
                self.inquiry = Some(q);
                self.inquiry_results();
            }
            if now >= q.end_at {
                self.inquiry = None;
                self.send(0, hci::event(ev::INQUIRY_COMPLETE, &[status::SUCCESS]));
            }
        }
        if self.le_scan && now >= self.next_adv {
            self.next_adv = now + 300;
            self.advertise();
        }
        if let Some(lc) = self.le_connecting {
            if let Some(r) = self.le_target(lc) {
                self.le_connecting = None;
                self.le_connected(r, lc.own_type);
            }
        }
    }

    // ---------------------------------------------------------------- the commands

    fn command(&mut self, opcode: u16, p: &[u8]) {
        let known = KNOWN.iter().any(|k| k.opcode == opcode);
        if self.verbose || !known {
            self.say(format!("command 0x{opcode:04x} {} ({} bytes)", name(opcode), p.len()));
        }
        let addr = || Bdaddr::from_slice(p);
        let handle = || p.get(..2).map(|b| u16::from_le_bytes([b[0], b[1]]) & 0x0fff);
        let need = |n: usize| p.len() >= n;
        match opcode {
            // -------- Link Control (OGF 1)
            0x0401 if need(5) => {
                self.status(status::SUCCESS, opcode);
                // Inquiry_Length in units of 1.28 s; the pretend devices answer at once, so the
                // inquiry ends after at most 2 s (the host asks again if it wants)
                let len = u64::from(p[3]).max(1) * 1280;
                self.inquiry = Some(Inquiry { results_at: self.now + 150, end_at: self.now + len.min(2000), sent: false });
            }
            0x0402 => {
                self.inquiry = None;
                self.ok(opcode);
            }
            0x0405 if need(13) => {
                let a = addr().unwrap_or_default();
                if self.conn_by_addr(a, false).is_some() {
                    return self.status(status::CONNECTION_EXISTS, opcode);
                }
                self.status(status::SUCCESS, opcode);
                match self.remote_by_addr(a).filter(|&r| self.remotes[r].in_range && self.remotes[r].kind.classic()) {
                    Some(r) => {
                        let h = self.new_conn(r, false);
                        self.say(format!("{a} connected (classic, handle {h})"));
                        let mut e = vec![status::SUCCESS];
                        e.extend_from_slice(&h.to_le_bytes());
                        e.extend_from_slice(&a.0);
                        e.extend_from_slice(&[0x01, 0x00]);
                        self.send(30, hci::event(ev::CONN_COMPLETE, &e));
                    }
                    None => {
                        let mut e = vec![status::PAGE_TIMEOUT, 0, 0];
                        e.extend_from_slice(&a.0);
                        e.extend_from_slice(&[0x01, 0x00]);
                        self.send(1500, hci::event(ev::CONN_COMPLETE, &e));
                    }
                }
            }
            0x0406 if need(3) => {
                let h = handle().unwrap_or(0);
                match self.conn_by_handle(h) {
                    Some(i) => {
                        self.status(status::SUCCESS, opcode);
                        self.drop_conn(i, status::LOCAL_HOST_TERMINATED, 5);
                    }
                    None => self.status(status::UNKNOWN_CONNECTION, opcode),
                }
            }
            0x0408 if need(6) => {
                let mut r = vec![status::UNKNOWN_CONNECTION];
                r.extend_from_slice(&p[..6]);
                self.complete(opcode, &r);
            }
            0x0409 if need(6) => {
                let a = addr().unwrap_or_default();
                let called = self.calling.take() == Some(a) && self.conn_by_addr(a, false).is_none();
                match self.remote_by_addr(a).filter(|_| called) {
                    Some(r) => {
                        self.status(status::SUCCESS, opcode);
                        let h = self.new_conn(r, false);
                        self.say(format!("{a} connected by itself (classic, handle {h})"));
                        if let Some(c) = self.conns.last_mut() {
                            (c.called, c.auth) = (true, Auth::WaitKey);
                        }
                        let mut e = vec![status::SUCCESS];
                        e.extend_from_slice(&h.to_le_bytes());
                        e.extend_from_slice(&a.0);
                        e.extend_from_slice(&[0x01, 0x00]);
                        self.send(30, hci::event(ev::CONN_COMPLETE, &e));
                        // it proves itself first, as every device with Secure Simple Pairing does
                        self.send(80, hci::event(ev::LINK_KEY_REQ, &a.0));
                    }
                    None => self.status(status::UNKNOWN_CONNECTION, opcode),
                }
            }
            0x040a if need(6) => {
                self.calling = None;
                self.status(status::UNKNOWN_CONNECTION, opcode);
                self.say("the host refused the call".into());
            }
            0x040b if need(22) => self.link_key_reply(opcode, p),
            0x040c if need(6) => self.link_key_negative(opcode, p),
            0x040d if need(23) => self.pin_reply(opcode, p, true),
            0x040e if need(6) => self.pin_reply(opcode, p, false),
            0x040f if need(4) => {
                self.status(status::SUCCESS, opcode);
                let mut e = vec![status::SUCCESS];
                e.extend_from_slice(&p[..4]);
                self.send(5, hci::event(ev::PKT_TYPE_CHANGE, &e));
            }
            0x0411 if need(2) => self.auth_requested(opcode, handle().unwrap_or(0)),
            0x0413 if need(3) => self.set_encryption(opcode, handle().unwrap_or(0), p[2]),
            0x0419 if need(10) => {
                let a = addr().unwrap_or_default();
                self.status(status::SUCCESS, opcode);
                let mut e = Vec::with_capacity(255);
                match self.remote_by_addr(a).filter(|&r| self.remotes[r].in_range) {
                    Some(r) => {
                        e.push(status::SUCCESS);
                        e.extend_from_slice(&a.0);
                        let mut name = [0u8; 248];
                        let n = self.remotes[r].name.as_bytes();
                        name[..n.len().min(248)].copy_from_slice(&n[..n.len().min(248)]);
                        e.extend_from_slice(&name);
                        self.send(20, hci::event(ev::REMOTE_NAME, &e));
                    }
                    None => {
                        e.push(status::PAGE_TIMEOUT);
                        e.extend_from_slice(&a.0);
                        e.extend_from_slice(&[0u8; 248]);
                        self.send(1500, hci::event(ev::REMOTE_NAME, &e));
                    }
                }
            }
            0x041a if need(6) => {
                let mut r = vec![status::SUCCESS];
                r.extend_from_slice(&p[..6]);
                self.complete(opcode, &r);
            }
            0x041b | 0x041c | 0x041d | 0x041f if need(2) => {
                let h = handle().unwrap_or(0);
                let Some(i) = self.conn_by_handle(h) else { return self.status(status::UNKNOWN_CONNECTION, opcode) };
                self.status(status::SUCCESS, opcode);
                let hb = h.to_le_bytes();
                let mut e = vec![status::SUCCESS, hb[0], hb[1]];
                let code = match opcode {
                    0x041b => {
                        e.extend_from_slice(&KEYBOARD_FEATURES);
                        ev::REMOTE_FEATURES
                    }
                    0x041c => {
                        let page = p.get(2).copied().unwrap_or(0);
                        // page 1: Secure Simple Pairing (Host Support)
                        let f = match page {
                            0 => KEYBOARD_FEATURES,
                            1 => [0x01, 0, 0, 0, 0, 0, 0, 0],
                            _ => [0; 8],
                        };
                        e.extend_from_slice(&[page, 1]);
                        e.extend_from_slice(&f);
                        ev::REMOTE_EXT_FEATURES
                    }
                    0x041d => {
                        e.push(VERSION);
                        e.extend_from_slice(&MANUFACTURER.to_le_bytes());
                        e.extend_from_slice(&0u16.to_le_bytes());
                        ev::REMOTE_VERSION
                    }
                    _ => {
                        e.extend_from_slice(&0u16.to_le_bytes());
                        ev::CLOCK_OFFSET
                    }
                };
                let _ = i;
                self.send(5, hci::event(code, &e));
            }
            0x042b if need(9) => self.io_capability_reply(opcode, p),
            0x042c if need(6) => self.user_confirm(opcode, p, true),
            0x042d if need(6) => self.user_confirm(opcode, p, false),
            0x042e if need(10) => self.user_passkey(opcode, p, true),
            0x042f if need(6) => self.user_passkey(opcode, p, false),
            0x0434 if need(7) => {
                let a = addr().unwrap_or_default();
                let mut r = vec![status::SUCCESS];
                r.extend_from_slice(&a.0);
                self.complete(opcode, &r);
                if let Some(i) = self.conn_by_addr(a, false) {
                    self.pairing_failed(i, status::AUTH_FAILURE);
                }
            }
            // -------- Link Policy (OGF 2)
            0x0809 if need(2) => {
                let h = p[..2].to_vec();
                self.complete(opcode, &[status::SUCCESS, h[0], h[1], 0x00]);
            }
            0x080c if need(2) => self.complete(opcode, &[status::SUCCESS, p[0], p[1], 0, 0]),
            0x080d if need(2) => self.complete(opcode, &[status::SUCCESS, p[0], p[1]]),
            0x080e => self.complete(opcode, &[status::SUCCESS, 0, 0]),
            // -------- Controller & Baseband (OGF 3)
            0x0c03 => {
                self.reset();
                self.ok(opcode);
            }
            0x0c08 | 0x0c37 if need(2) => self.complete(opcode, &[status::SUCCESS, p[0], p[1]]),
            0x0c09 => self.complete(opcode, &[status::SUCCESS, 0]),
            0x0c0d => self.complete(opcode, &[status::SUCCESS, 0, 0, 0, 0]),
            0x0c12 => self.complete(opcode, &[status::SUCCESS, 0, 0]),
            0x0c13 if need(248) => {
                self.name = p[..248].to_vec();
                self.ok(opcode);
            }
            0x0c14 => {
                let mut r = vec![status::SUCCESS];
                r.extend_from_slice(&self.name);
                self.complete(opcode, &r);
            }
            0x0c15 => self.complete(opcode, &[status::SUCCESS, 0x00, 0x7d]),
            0x0c17 => self.complete(opcode, &[status::SUCCESS, 0x00, 0x20]),
            0x0c19 => {
                let s = self.scan_enable;
                self.complete(opcode, &[status::SUCCESS, s]);
            }
            0x0c1a if need(1) => {
                self.scan_enable = p[0];
                self.ok(opcode);
            }
            0x0c1b | 0x0c1d => self.complete(opcode, &[status::SUCCESS, 0x00, 0x08, 0x12, 0x00]),
            0x0c1f | 0x0c42 | 0x0c46 => self.complete(opcode, &[status::SUCCESS, 0]),
            0x0c23 => {
                let c = self.class;
                self.complete(opcode, &[status::SUCCESS, c[0], c[1], c[2]]);
            }
            0x0c24 if need(3) => {
                self.class.copy_from_slice(&p[..3]);
                self.ok(opcode);
            }
            0x0c25 => self.complete(opcode, &[status::SUCCESS, 0x60, 0x00]),
            0x0c2d if need(2) => self.complete(opcode, &[status::SUCCESS, p[0], p[1], 0]),
            0x0c36 if need(2) => self.complete(opcode, &[status::SUCCESS, p[0], p[1], 0x80, 0x0c]),
            0x0c38 => self.complete(opcode, &[status::SUCCESS, 2]),
            0x0c39 => self.complete(opcode, &[status::SUCCESS, 1, 0x33, 0x8b, 0x9e]),
            0x0c44 => {
                let m = self.inquiry_mode;
                self.complete(opcode, &[status::SUCCESS, m]);
            }
            0x0c45 if need(1) => {
                self.inquiry_mode = p[0];
                self.ok(opcode);
            }
            0x0c51 => {
                let mut r = vec![status::SUCCESS, 0];
                r.extend_from_slice(&[0u8; 240]);
                self.complete(opcode, &r);
            }
            0x0c55 => {
                let s = self.ssp;
                self.complete(opcode, &[status::SUCCESS, s]);
            }
            0x0c56 if need(1) => {
                self.ssp = p[0];
                self.ok(opcode);
            }
            0x0c58 => self.complete(opcode, &[status::SUCCESS, 0]),
            0x0c6c => {
                let l = self.le_host;
                self.complete(opcode, &[status::SUCCESS, l, 0]);
            }
            0x0c6d if need(1) => {
                self.le_host = p[0];
                self.ok(opcode);
            }
            0x0c01 | 0x0c05 | 0x0c0a | 0x0c16 | 0x0c18 | 0x0c1c | 0x0c1e | 0x0c20 | 0x0c26 | 0x0c3a | 0x0c43 | 0x0c47 | 0x0c52 | 0x0c63 | 0x080f => self.ok(opcode),
            // Host Number Of Completed Packets: no event (7.3.40)
            0x0c35 => {}
            // -------- Informational (OGF 4)
            0x1001 => {
                let mut r = vec![status::SUCCESS, VERSION, 0, 0, VERSION];
                r.extend_from_slice(&MANUFACTURER.to_le_bytes());
                r.extend_from_slice(&0u16.to_le_bytes());
                self.complete(opcode, &r);
            }
            0x1002 => {
                let mut r = vec![status::SUCCESS];
                r.extend_from_slice(&supported_commands());
                self.complete(opcode, &r);
            }
            0x1003 => {
                let mut r = vec![status::SUCCESS];
                r.extend_from_slice(&LOCAL_FEATURES);
                self.complete(opcode, &r);
            }
            0x1004 => {
                let page = p.first().copied().unwrap_or(0);
                // page 1: the host's own settings as written (SSP, LE, simultaneous LE and BR/EDR)
                let f = match page {
                    0 => LOCAL_FEATURES,
                    1 => [u8::from(self.ssp != 0) | if self.le_host != 0 { 0x02 } else { 0 }, 0, 0, 0, 0, 0, 0, 0],
                    _ => [0; 8],
                };
                let mut r = vec![status::SUCCESS, page, 1];
                r.extend_from_slice(&f);
                self.complete(opcode, &r);
            }
            0x1005 => {
                let mut r = vec![status::SUCCESS];
                r.extend_from_slice(&(hci::ACL_MTU as u16).to_le_bytes());
                r.push(64);
                r.extend_from_slice(&8u16.to_le_bytes());
                r.extend_from_slice(&8u16.to_le_bytes());
                self.complete(opcode, &r);
            }
            0x1009 => {
                let mut r = vec![status::SUCCESS];
                r.extend_from_slice(&self.addr.0);
                self.complete(opcode, &r);
            }
            // -------- Status (OGF 5)
            0x1405 if need(2) => self.complete(opcode, &[status::SUCCESS, p[0], p[1], 0xf6]),
            0x1408 if need(2) => self.complete(opcode, &[status::SUCCESS, p[0], p[1], 16]),
            // -------- LE (OGF 8)
            0x2002 => {
                let mut r = vec![status::SUCCESS];
                r.extend_from_slice(&251u16.to_le_bytes());
                r.push(8);
                self.complete(opcode, &r);
            }
            0x2003 => {
                let mut r = vec![status::SUCCESS];
                r.extend_from_slice(&LE_FEATURES);
                self.complete(opcode, &r);
            }
            0x2005 if need(6) => {
                self.random_addr = addr().unwrap_or_default();
                self.ok(opcode);
            }
            0x2007 => self.complete(opcode, &[status::SUCCESS, 0]),
            0x200c if need(2) => {
                self.le_scan = p[0] != 0;
                self.next_adv = self.now + 50;
                self.ok(opcode);
            }
            0x200d if need(25) => {
                if self.le_connecting.is_some() {
                    return self.status(status::DISALLOWED, opcode);
                }
                self.status(status::SUCCESS, opcode);
                let peer = (p[5], Bdaddr::from_slice(&p[6..]).unwrap_or_default());
                self.le_connecting = Some(LeConnecting { accept_list: p[4] != 0, peer, own_type: p[12] });
                let _ = peer;
            }
            0x200e => {
                if self.le_connecting.take().is_some() {
                    self.ok(opcode);
                    // the connection that was being made ends with Unknown Connection Identifier
                    let mut e = vec![status::UNKNOWN_CONNECTION];
                    e.extend_from_slice(&[0u8; 17]);
                    self.send(0, hci::le_meta(ev::LE_CONN_COMPLETE, &e));
                } else {
                    self.complete(opcode, &[status::DISALLOWED]);
                }
            }
            0x200f => self.complete(opcode, &[status::SUCCESS, 8]),
            0x2010 => {
                self.accept_list.clear();
                self.ok(opcode);
            }
            0x2011 | 0x2012 if need(7) => {
                let e = (p[0], Bdaddr::from_slice(&p[1..]).unwrap_or_default());
                self.accept_list.retain(|x| *x != e);
                if opcode == 0x2011 {
                    if self.accept_list.len() >= 8 {
                        return self.complete(opcode, &[0x07]); // Memory Capacity Exceeded
                    }
                    self.accept_list.push(e);
                }
                self.ok(opcode);
            }
            0x2013 if need(14) => {
                let h = handle().unwrap_or(0);
                if self.conn_by_handle(h).is_none() {
                    return self.status(status::UNKNOWN_CONNECTION, opcode);
                }
                self.status(status::SUCCESS, opcode);
                let mut e = vec![status::SUCCESS];
                e.extend_from_slice(&p[..2]);
                e.extend_from_slice(&p[4..6]); // the largest interval asked for
                e.extend_from_slice(&p[6..10]);
                self.send(10, hci::le_meta(ev::LE_CONN_UPDATE_COMPLETE, &e));
            }
            0x2016 if need(2) => {
                let h = handle().unwrap_or(0);
                if self.conn_by_handle(h).is_none() {
                    return self.status(status::UNKNOWN_CONNECTION, opcode);
                }
                self.status(status::SUCCESS, opcode);
                let mut e = vec![status::SUCCESS, p[0], p[1]];
                e.extend_from_slice(&LE_FEATURES);
                self.send(5, hci::le_meta(ev::LE_REMOTE_FEATURES, &e));
            }
            0x2017 if need(32) => {
                // LE Encrypt (7.8.22): key and data least significant octet first, as e() takes them
                let k: [u8; 16] = p[..16].try_into().unwrap_or([0; 16]);
                let d: [u8; 16] = p[16..32].try_into().unwrap_or([0; 16]);
                let mut r = vec![status::SUCCESS];
                r.extend_from_slice(&smp::e(&k, &d));
                self.complete(opcode, &r);
            }
            0x2018 => {
                let mut r = vec![status::SUCCESS];
                r.extend_from_slice(&self.random().to_le_bytes());
                self.complete(opcode, &r);
            }
            0x2019 if need(28) => self.le_start_encryption(opcode, p),
            0x201a | 0x201b if need(2) => self.complete(opcode, &[status::SUCCESS, p[0], p[1]]),
            0x201c => self.complete(opcode, &[status::SUCCESS, 0xff, 0xff, 0xff, 0xff, 0xff, 0x03, 0, 0]),
            0x200b if need(7) => {
                self.le_scan_active = p[0] == 0x01;
                self.ok(opcode);
            }
            0x2001 | 0x2006 | 0x2008 | 0x2009 | 0x200a => self.ok(opcode),
            _ if known => {
                self.say(format!("command 0x{opcode:04x} {} with too few parameters ({})", name(opcode), p.len()));
                self.complete(opcode, &[status::INVALID_PARAMS]);
            }
            _ => {
                if !self.unknown.contains(&opcode) && self.unknown.len() < 256 {
                    self.unknown.push(opcode);
                }
                self.complete(opcode, &[status::UNKNOWN_COMMAND]);
            }
        }
    }

    fn reset(&mut self) {
        self.conns.clear();
        self.inquiry = None;
        self.le_scan = false;
        self.le_scan_active = false;
        self.le_connecting = None;
        self.accept_list.clear();
        self.scan_enable = 0;
        self.ssp = 0;
        self.le_host = 0;
        self.inquiry_mode = 0;
        self.out.clear();
    }

    fn new_conn(&mut self, remote: usize, le: bool) -> u16 {
        let mut h = self.next_handle;
        while self.conns.iter().any(|c| c.handle == h) {
            h = if h >= 0x0eff { 1 } else { h + 1 };
        }
        self.next_handle = if h >= 0x0eff { 1 } else { h + 1 };
        let speaker = self.remotes[remote].kind == Kind::Speaker;
        let psms: &[u16] = if le { &[] } else if speaker { &[0x0001, 0x0019] } else { &[0x0001, 0x0011, 0x0013] };
        let mut sig = Signaling::new(psms);
        if speaker {
            sig.mtu = Some(crate::speaker::MTU);
            self.speaker.connected();
        }
        self.conns.push(Conn {
            handle: h,
            remote,
            le,
            authenticated: false,
            encrypted: false,
            auth: Auth::None,
            host_io: (0, 0),
            reasm: Reassembly::default(),
            sig,
            smp: None,
            called: false,
        });
        h
    }

    fn drop_conn(&mut self, i: usize, reason: u8, delay: u64) {
        let c = self.conns.remove(i);
        let hb = c.handle.to_le_bytes();
        let a = self.remotes[c.remote].addr;
        self.say(format!("{a} disconnected (reason 0x{reason:02x})"));
        self.send(delay, hci::event(ev::DISCONN_COMPLETE, &[status::SUCCESS, hb[0], hb[1], reason]));
    }

    // ---------------------------------------------------------------- inquiry and advertising

    fn inquiry_results(&mut self) {
        let found: Vec<usize> = (0..self.remotes.len()).filter(|&r| self.remotes[r].kind.classic() && self.remotes[r].in_range && self.conn_by_addr(self.remotes[r].addr, false).is_none()).collect();
        for r in found {
            let rem = &self.remotes[r];
            let mut e = vec![1u8];
            e.extend_from_slice(&rem.addr.0);
            // page scan repetition mode R1, reserved
            e.extend_from_slice(&[0x01, 0x00]);
            let (code, e) = match self.inquiry_mode {
                2 => {
                    e.extend_from_slice(&rem.class());
                    e.extend_from_slice(&[0, 0, 0xd8]); // clock offset, RSSI -40 dBm
                    e.extend_from_slice(&rem.eir());
                    (ev::EXT_INQUIRY_RESULT, e)
                }
                1 => {
                    e.extend_from_slice(&rem.class());
                    e.extend_from_slice(&[0, 0, 0xd8]);
                    (ev::INQUIRY_RESULT_RSSI, e)
                }
                _ => {
                    e.push(0x00);
                    e.extend_from_slice(&rem.class());
                    e.extend_from_slice(&[0, 0]);
                    (ev::INQUIRY_RESULT, e)
                }
            };
            self.send(0, hci::event(code, &e));
        }
    }

    fn advertise(&mut self) {
        let seen: Vec<usize> = (0..self.remotes.len()).filter(|&r| self.remotes[r].kind == Kind::Mouse && self.remotes[r].in_range && self.conn_by_addr(self.remotes[r].addr, true).is_none()).collect();
        for r in seen {
            let rem = &self.remotes[r];
            // one report each (7.7.65.2): ADV_IND, public address, the data, RSSI -50 dBm; to an
            // active scanner also the SCAN_RSP its SCAN_REQ brings (Vol 6 Part B 4.4.3), without
            // which a host holds the ADV_IND back, waiting for it
            let mut reports = vec![(0x00u8, rem.adv_data())];
            if self.le_scan_active {
                reports.push((0x04, rem.scan_response()));
            }
            let addr = rem.addr;
            for (kind, data) in reports {
                let mut e = vec![1u8, kind, 0x00];
                e.extend_from_slice(&addr.0);
                e.push(data.len() as u8);
                e.extend_from_slice(&data);
                e.push(0xce);
                self.send(0, hci::le_meta(ev::LE_ADV_REPORT, &e));
            }
        }
    }

    fn le_target(&self, lc: LeConnecting) -> Option<usize> {
        (0..self.remotes.len()).find(|&r| {
            let rem = &self.remotes[r];
            rem.kind == Kind::Mouse && rem.in_range && self.conn_by_addr(rem.addr, true).is_none() && if lc.accept_list { self.accept_list.contains(&(0, rem.addr)) } else { lc.peer == (0, rem.addr) }
        })
    }

    fn le_connected(&mut self, r: usize, own_type: u8) {
        let h = self.new_conn(r, true);
        let a = self.remotes[r].addr;
        // the host's address as the mouse sees it: public, or the random one it set
        let ia = if own_type & 1 == 1 { (1u8, self.random_addr.0) } else { (0u8, self.addr.0) };
        let srand = self.random16();
        let i = self.conns.len() - 1;
        self.conns[i].smp = Some(Responder::new(ia, (0, a.0), srand));
        if self.remotes[r].ltk.is_none() {
            // a client with no bond: its CCCDs start off (Vol 3 Part G 3.3.3.3)
            if let Some(g) = self.remotes[r].gatt.as_mut() {
                for at in g.db.attrs.iter_mut().filter(|x| x.kind == att::CCCD) {
                    at.value = vec![0, 0];
                }
            }
        }
        self.say(format!("{a} connected (LE, handle {h})"));
        let mut e = vec![status::SUCCESS];
        e.extend_from_slice(&h.to_le_bytes());
        // role central, peer public; interval 30 ms (24 x 1.25), latency 0, timeout 720 ms
        e.push(0x00);
        e.push(0x00);
        e.extend_from_slice(&a.0);
        e.extend_from_slice(&[0x18, 0x00, 0x00, 0x00, 0x48, 0x00, 0x00]);
        self.send(20, hci::le_meta(ev::LE_CONN_COMPLETE, &e));
    }

    // ---------------------------------------------------------------- classic pairing

    fn auth_requested(&mut self, opcode: u16, h: u16) {
        let Some(i) = self.conn_by_handle(h) else { return self.status(status::UNKNOWN_CONNECTION, opcode) };
        self.status(status::SUCCESS, opcode);
        self.conns[i].auth = Auth::WaitKey;
        let a = self.remotes[self.conns[i].remote].addr;
        self.send(5, hci::event(ev::LINK_KEY_REQ, &a.0));
    }

    fn link_key_reply(&mut self, opcode: u16, p: &[u8]) {
        let a = Bdaddr::from_slice(p).unwrap_or_default();
        let mut r = vec![status::SUCCESS];
        r.extend_from_slice(&a.0);
        self.complete(opcode, &r);
        let Some(i) = self.conn_by_addr(a, false).filter(|&i| self.conns[i].auth == Auth::WaitKey) else { return };
        let key: [u8; 16] = p[6..22].try_into().unwrap_or([0; 16]);
        let ri = self.conns[i].remote;
        let hb = self.conns[i].handle.to_le_bytes();
        self.conns[i].auth = Auth::None;
        if self.remotes[ri].link_key.is_some_and(|(k, _)| k == key) {
            self.conns[i].authenticated = true;
            self.say(format!("{a}: the host's link key is the device's"));
            if self.conns[i].called {
                // asked for by the device: the host hears of the encryption only
                self.conns[i].encrypted = true;
                self.send(10, hci::event(ev::ENCRYPT_CHANGE, &[status::SUCCESS, hb[0], hb[1], 1]));
                self.speaker.chooses = true;
                let c = self.conns[i].sig.connect(AVDTP_PSM);
                self.l2cap_send(i, l2cap::CID_SIGNALING, &c.encode(), 150);
                return;
            }
            self.send(10, hci::event(ev::AUTH_COMPLETE, &[status::SUCCESS, hb[0], hb[1]]));
        } else {
            self.say(format!("{a}: the host's link key is not one the device knows"));
            self.send(10, hci::event(ev::AUTH_COMPLETE, &[status::PIN_OR_KEY_MISSING, hb[0], hb[1]]));
        }
    }

    fn link_key_negative(&mut self, opcode: u16, p: &[u8]) {
        let a = Bdaddr::from_slice(p).unwrap_or_default();
        let mut r = vec![status::SUCCESS];
        r.extend_from_slice(&a.0);
        self.complete(opcode, &r);
        let Some(i) = self.conn_by_addr(a, false).filter(|&i| self.conns[i].auth == Auth::WaitKey) else { return };
        if self.ssp != 0 {
            self.conns[i].auth = Auth::WaitIo;
            self.send(5, hci::event(ev::IO_CAPA_REQUEST, &a.0));
        } else {
            self.conns[i].auth = Auth::WaitPin;
            self.send(5, hci::event(ev::PIN_CODE_REQ, &a.0));
        }
    }

    fn io_capability_reply(&mut self, opcode: u16, p: &[u8]) {
        let a = Bdaddr::from_slice(p).unwrap_or_default();
        let mut r = vec![status::SUCCESS];
        r.extend_from_slice(&a.0);
        self.complete(opcode, &r);
        let Some(i) = self.conn_by_addr(a, false).filter(|&i| self.conns[i].auth == Auth::WaitIo) else { return };
        let (host_io, host_auth) = (p[6], p[8]);
        self.conns[i].host_io = (host_io, host_auth);
        let ri = self.conns[i].remote;
        let mode = self.remotes[ri].pairing;
        // the keyboard: KeyboardOnly with MITM and general bonding, or NoInputNoOutput without
        let (io, auth) = match mode {
            Pairing::Passkey => (0x02u8, 0x05u8),
            Pairing::JustWorks => (0x03, 0x04),
        };
        let mut e = a.0.to_vec();
        e.extend_from_slice(&[io, 0x00, auth]);
        self.send(5, hci::event(ev::IO_CAPA_RESPONSE, &e));
        // the association model (Vol 3 Part C 5.2.2.6, Table 5.7)
        let keyboard_only = io == 0x02;
        if keyboard_only && matches!(host_io, 0x00 | 0x01 | 0x04) {
            // the host shows the passkey, the keyboard's person types it
            let passkey = (self.random() % 1_000_000) as u32;
            self.say(format!("{a}: Passkey Entry, the host shows {passkey:06}; the keyboard types it"));
            let mut e = a.0.to_vec();
            e.extend_from_slice(&passkey.to_le_bytes());
            self.send(10, hci::event(ev::USER_PASSKEY_NOTIFY, &e));
            // Keypress Notifications (7.7.49): started, six digits, completed
            let mut t = 300;
            for kind in [0u8, 1, 1, 1, 1, 1, 1, 4] {
                let mut k = a.0.to_vec();
                k.push(kind);
                self.send(t, hci::event(ev::KEYPRESS_NOTIFY, &k));
                t += 150;
            }
            self.conns[i].auth = Auth::None;
            self.pairing_done(i, 0x05, t + 50);
        } else if keyboard_only && host_io == 0x02 {
            self.conns[i].auth = Auth::WaitPasskey;
            self.send(10, hci::event(ev::USER_PASSKEY_REQ, &a.0));
        } else {
            // Numeric Comparison, which is Just Works when either side cannot show or answer
            self.conns[i].auth = Auth::WaitConfirm;
            let value = (self.random() % 1_000_000) as u32;
            let mut e = a.0.to_vec();
            e.extend_from_slice(&value.to_le_bytes());
            self.send(10, hci::event(ev::USER_CONFIRM_REQ, &e));
        }
    }

    fn user_confirm(&mut self, opcode: u16, p: &[u8], yes: bool) {
        let a = Bdaddr::from_slice(p).unwrap_or_default();
        let mut r = vec![status::SUCCESS];
        r.extend_from_slice(&a.0);
        self.complete(opcode, &r);
        let Some(i) = self.conn_by_addr(a, false).filter(|&i| self.conns[i].auth == Auth::WaitConfirm) else { return };
        self.conns[i].auth = Auth::None;
        if yes {
            // an unauthenticated key (Just Works) unless both could compare the numbers
            let host_io = self.conns[i].host_io.0;
            let kind = if self.remotes[self.conns[i].remote].pairing == Pairing::JustWorks || host_io == 0x03 { 0x04 } else { 0x05 };
            self.pairing_done(i, kind, 20);
        } else {
            self.pairing_failed(i, status::AUTH_FAILURE);
        }
    }

    fn user_passkey(&mut self, opcode: u16, p: &[u8], yes: bool) {
        let a = Bdaddr::from_slice(p).unwrap_or_default();
        let mut r = vec![status::SUCCESS];
        r.extend_from_slice(&a.0);
        self.complete(opcode, &r);
        let Some(i) = self.conn_by_addr(a, false).filter(|&i| self.conns[i].auth == Auth::WaitPasskey) else { return };
        self.conns[i].auth = Auth::None;
        if yes {
            self.pairing_done(i, 0x05, 20);
        } else {
            self.pairing_failed(i, status::AUTH_FAILURE);
        }
    }

    fn pin_reply(&mut self, opcode: u16, p: &[u8], yes: bool) {
        let a = Bdaddr::from_slice(p).unwrap_or_default();
        let mut r = vec![status::SUCCESS];
        r.extend_from_slice(&a.0);
        self.complete(opcode, &r);
        let Some(i) = self.conn_by_addr(a, false).filter(|&i| self.conns[i].auth == Auth::WaitPin) else { return };
        self.conns[i].auth = Auth::None;
        if yes {
            self.pairing_done(i, 0x00, 20);
        } else {
            let hb = self.conns[i].handle.to_le_bytes();
            self.send(5, hci::event(ev::AUTH_COMPLETE, &[status::PIN_OR_KEY_MISSING, hb[0], hb[1]]));
        }
    }

    /// Pairing succeeded: Simple Pairing Complete (if SSP), the new link key, Authentication
    /// Complete; the keyboard keeps the key.
    fn pairing_done(&mut self, i: usize, kind: u8, delay: u64) {
        let key = self.random16();
        let ri = self.conns[i].remote;
        let a = self.remotes[ri].addr;
        let hb = self.conns[i].handle.to_le_bytes();
        self.remotes[ri].link_key = Some((key, kind));
        self.conns[i].authenticated = true;
        if kind != 0x00 {
            let mut e = vec![status::SUCCESS];
            e.extend_from_slice(&a.0);
            self.send(delay, hci::event(ev::SIMPLE_PAIR_COMPLETE, &e));
        }
        let mut e = a.0.to_vec();
        e.extend_from_slice(&key);
        e.push(kind);
        self.send(delay + 5, hci::event(ev::LINK_KEY_NOTIFY, &e));
        self.send(delay + 10, hci::event(ev::AUTH_COMPLETE, &[status::SUCCESS, hb[0], hb[1]]));
        self.say(format!("{a}: paired (link key type 0x{kind:02x})"));
        if !self.paired.contains(&a) {
            self.paired.push(a);
        }
    }

    fn pairing_failed(&mut self, i: usize, st: u8) {
        let a = self.remotes[self.conns[i].remote].addr;
        let hb = self.conns[i].handle.to_le_bytes();
        self.conns[i].auth = Auth::None;
        let mut e = vec![st];
        e.extend_from_slice(&a.0);
        self.send(5, hci::event(ev::SIMPLE_PAIR_COMPLETE, &e));
        self.send(10, hci::event(ev::AUTH_COMPLETE, &[st, hb[0], hb[1]]));
        self.say(format!("{a}: pairing refused (0x{st:02x})"));
    }

    fn set_encryption(&mut self, opcode: u16, h: u16, on: u8) {
        let Some(i) = self.conn_by_handle(h) else { return self.status(status::UNKNOWN_CONNECTION, opcode) };
        self.status(status::SUCCESS, opcode);
        let hb = h.to_le_bytes();
        if self.conns[i].authenticated {
            self.conns[i].encrypted = on != 0;
            self.send(10, hci::event(ev::ENCRYPT_CHANGE, &[status::SUCCESS, hb[0], hb[1], on]));
        } else {
            self.send(10, hci::event(ev::ENCRYPT_CHANGE, &[status::PIN_OR_KEY_MISSING, hb[0], hb[1], 0]));
        }
    }

    // ---------------------------------------------------------------- LE security

    fn le_start_encryption(&mut self, opcode: u16, p: &[u8]) {
        let h = u16::from_le_bytes([p[0], p[1]]) & 0x0fff;
        let Some(i) = self.conn_by_handle(h) else { return self.status(status::UNKNOWN_CONNECTION, opcode) };
        self.status(status::SUCCESS, opcode);
        let rand: [u8; 8] = p[2..10].try_into().unwrap_or([0; 8]);
        let ediv = u16::from_le_bytes([p[10], p[11]]);
        let key: [u8; 16] = p[12..28].try_into().unwrap_or([0; 16]);
        let hb = h.to_le_bytes();
        let ri = self.conns[i].remote;
        let a = self.remotes[ri].addr;
        let stk = self.conns[i].smp.as_ref().and_then(|s| s.stk());
        if let Some(stk) = stk {
            if stk != key || rand != [0; 8] || ediv != 0 {
                self.say(format!("{a}: the host encrypts with a key that is not the STK both sides made (s1)"));
                return self.send(10, hci::event(ev::ENCRYPT_CHANGE, &[status::PIN_OR_KEY_MISSING, hb[0], hb[1], 0]));
            }
            self.conns[i].encrypted = true;
            self.send(10, hci::event(ev::ENCRYPT_CHANGE, &[status::SUCCESS, hb[0], hb[1], 1]));
            let ltk = Ltk { ltk: self.random16(), ediv: (self.random() & 0xffff) as u16, rand: self.random().to_le_bytes() };
            let keys = self.conns[i].smp.as_mut().map(|s| s.encrypted(ltk)).unwrap_or_default();
            if !keys.is_empty() {
                self.remotes[ri].ltk = Some(ltk);
            }
            for k in keys {
                self.l2cap_send(i, l2cap::CID_SMP, &k, 15);
            }
            self.say(format!("{a}: paired over LE (legacy, Just Works), encrypted with the STK"));
            if !self.paired.contains(&a) {
                self.paired.push(a);
            }
            return;
        }
        if self.remotes[ri].ltk.is_some_and(|l| l.ltk == key && l.ediv == ediv && l.rand == rand) {
            self.conns[i].encrypted = true;
            self.say(format!("{a}: encrypted with the bonded LTK"));
            self.send(10, hci::event(ev::ENCRYPT_CHANGE, &[status::SUCCESS, hb[0], hb[1], 1]));
        } else {
            self.say(format!("{a}: the host's LTK is not one the mouse knows"));
            self.send(10, hci::event(ev::ENCRYPT_CHANGE, &[status::PIN_OR_KEY_MISSING, hb[0], hb[1], 0]));
        }
    }

    // ---------------------------------------------------------------- ACL data

    fn l2cap_send(&mut self, i: usize, cid: u16, payload: &[u8], delay: u64) {
        let h = self.conns[i].handle;
        for f in hci::acl_frames(h, cid, payload) {
            self.send(delay, f);
        }
    }

    fn acl(&mut self, handle: u16, pb: u8, data: &[u8]) {
        // every packet the host sends is "transmitted" at once: its buffer is free again
        self.send(1, hci::completed(handle, 1));
        let Some(i) = self.conn_by_handle(handle) else { return };
        let Some((cid, payload)) = self.conns[i].reasm.push(pb, data) else { return };
        if self.conns[i].le {
            match cid {
                l2cap::CID_ATT => self.att(i, &payload),
                l2cap::CID_SMP => self.smp(i, &payload),
                l2cap::CID_LE_SIGNALING => {
                    // requests are not understood; responses need nothing
                    if let Some(s) = l2cap::parse_frame(&payload).first() {
                        if s.code & 1 == 0 && s.code != l2cap::CONN_PARAM_UPDATE_RSP {
                            let rej = l2cap::Sig { code: l2cap::COMMAND_REJECT, id: s.id, data: vec![0, 0] }.encode();
                            self.l2cap_send(i, l2cap::CID_LE_SIGNALING, &rej, 1);
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        if cid == l2cap::CID_SIGNALING {
            let out = self.conns[i].sig.frame(&payload);
            for s in &out.replies {
                self.l2cap_send(i, l2cap::CID_SIGNALING, &s.encode(), 1);
            }
            let a = self.remotes[self.conns[i].remote].addr;
            for (psm, _) in out.opened {
                self.say(format!("{a}: L2CAP channel on PSM 0x{psm:04x} open"));
                if psm == AVDTP_PSM {
                    self.speaker_channel(i);
                }
            }
            for (psm, _) in out.closed {
                self.say(format!("{a}: L2CAP channel on PSM 0x{psm:04x} closed"));
            }
            return;
        }
        let Some(ch) = self.conns[i].sig.by_local(cid).cloned() else { return };
        match ch.psm {
            0x0001 => {
                let r = &self.remotes[self.conns[i].remote];
                let records = if r.kind == Kind::Speaker { sdp::speaker_records(&r.name) } else { sdp::hid_records(&r.hid_info()) };
                let rsp = sdp::answer(&records, &payload);
                self.l2cap_send(i, ch.remote, &rsp, 1);
            }
            AVDTP_PSM => {
                // the first channel is the signalling's, the second the sound's
                if self.conns[i].sig.chans.iter().find(|c| c.psm == ch.psm).is_some_and(|c| c.local == cid) {
                    self.speaker.signal(&payload, self.now);
                    self.speaker_says(i);
                } else {
                    self.speaker.media(&payload);
                }
            }
            0x0011 => {
                if let Some(rsp) = hidp_control(&payload) {
                    self.l2cap_send(i, ch.remote, &rsp, 1);
                }
            }
            0x0013 => {
                // DATA | Output from the host: the keyboard's LEDs
                if payload.len() >= 2 && payload[0] == 0xa2 {
                    self.leds = Some(payload[1]);
                    let a = self.remotes[self.conns[i].remote].addr;
                    self.say(format!("{a}: LEDs set to 0x{:02x}", payload[1]));
                }
            }
            _ => {}
        }
    }

    /// A channel of the speaker's opened: the first is where it begins, if it is to choose.
    fn speaker_channel(&mut self, i: usize) {
        if self.conns[i].sig.chans.iter().filter(|c| c.psm == AVDTP_PSM).count() == 1 {
            self.speaker.signalling(self.now);
            self.speaker_says(i);
        }
    }

    /// What the speaker has to say, sent on its signalling channel, and the sound's channel opened when it is to.
    fn speaker_says(&mut self, i: usize) {
        let (packets, opens) = self.speaker.says();
        let Some(c) = self.conns[i].sig.by_psm(AVDTP_PSM).cloned() else { return };
        for p in packets {
            self.l2cap_send(i, c.remote, &p, 1);
        }
        if opens {
            let c = self.conns[i].sig.connect(AVDTP_PSM);
            self.l2cap_send(i, l2cap::CID_SIGNALING, &c.encode(), 1);
        }
        for l in self.speaker.take_log() {
            self.say(l);
        }
    }

    /// A device calls the host by itself, as one does when it is turned on.
    pub fn call(&mut self, kind: Kind, now: u64) -> Result<(), String> {
        self.now = now;
        let r = self.remotes.iter().position(|r| r.kind == kind && r.in_range).ok_or("it is off")?;
        if self.scan_enable & 2 == 0 {
            return Err("the host does not listen for calls (page scan is off)".into());
        }
        let a = self.remotes[r].addr;
        self.calling = Some(a);
        let mut e = a.0.to_vec();
        e.extend_from_slice(&self.remotes[r].class());
        e.push(0x01);
        self.send(1, hci::event(ev::CONN_REQUEST, &e));
        Ok(())
    }

    fn att(&mut self, i: usize, p: &[u8]) {
        let ri = self.conns[i].remote;
        let (enc, paired) = (self.conns[i].encrypted, self.remotes[ri].ltk.is_some());
        let Some(g) = self.remotes[ri].gatt.as_mut() else { return };
        if let Some(rsp) = g.request(p, enc, paired) {
            if self.verbose {
                self.say(format!("ATT {:02x?} -> {:02x?}", p, rsp));
            }
            self.l2cap_send(i, l2cap::CID_ATT, &rsp, 1);
        }
    }

    fn smp(&mut self, i: usize, p: &[u8]) {
        let a = self.remotes[self.conns[i].remote].addr;
        let Some(s) = self.conns[i].smp.as_mut() else { return };
        match s.pdu(p) {
            Step::Send(r) => self.l2cap_send(i, l2cap::CID_SMP, &r, 1),
            Step::Failed(r, why) => {
                self.say(format!("{a}: LE pairing failed: {why}"));
                self.l2cap_send(i, l2cap::CID_SMP, &r, 1);
            }
            Step::Nothing => {}
        }
    }

    // ---------------------------------------------------------------- what the scenario makes the devices do

    fn remote_conn(&self, kind: Kind) -> Option<usize> {
        self.conns.iter().position(|c| self.remotes[c.remote].kind == kind)
    }

    /// The keyboard types `text`: a press and a release for each character, 20 ms apart.
    pub fn type_text(&mut self, text: &str, now: u64) -> Result<usize, String> {
        self.now = now;
        let reports = hid::type_reports(text).map_err(|c| format!("no key for {c:?}"))?;
        let i = self.remote_conn(Kind::Keyboard).ok_or("the keyboard is not connected")?;
        let ch = self.conns[i].sig.by_psm(0x0013).cloned().ok_or("the keyboard's interrupt channel is not open")?;
        let mut t = 1;
        for r in &reports {
            let mut d = vec![0xa1];
            d.extend_from_slice(r);
            self.l2cap_send(i, ch.remote, &d, t);
            t += 20;
        }
        self.sent_reports += reports.len();
        Ok(reports.len())
    }

    /// The mouse moves (and presses `buttons` meanwhile), as notifications of its Input Report.
    pub fn mouse(&mut self, buttons: u8, dx: i8, dy: i8, now: u64) -> Result<(), String> {
        self.now = now;
        let i = self.remote_conn(Kind::Mouse).ok_or("the mouse is not connected")?;
        if !self.conns[i].encrypted {
            return Err("the mouse's link is not encrypted".into());
        }
        let ri = self.conns[i].remote;
        let g = self.remotes[ri].gatt.as_mut().ok_or("no GATT")?;
        let (h, c) = (g.db.report, g.db.report_cccd);
        let n = g.notify(h, c, &hid::mouse_report(buttons, dx, dy, 0)).ok_or("the host has not asked for the mouse's reports (CCCD off)")?;
        self.l2cap_send(i, l2cap::CID_ATT, &n, 1);
        Ok(())
    }

    /// A device goes out of range or is switched off: its link drops (Remote User Terminated
    /// Connection), it is no longer found.
    pub fn power_off(&mut self, kind: Kind, now: u64) {
        self.now = now;
        while let Some(i) = self.remote_conn(kind) {
            self.drop_conn(i, status::REMOTE_USER_TERMINATED, 1);
        }
        for r in self.remotes.iter_mut().filter(|r| r.kind == kind) {
            r.in_range = false;
        }
    }

    pub fn power_on(&mut self, kind: Kind) {
        for r in self.remotes.iter_mut().filter(|r| r.kind == kind) {
            r.in_range = true;
        }
    }

    /// The device forgets its pairing (as after a reset).
    pub fn forget(&mut self, kind: Kind) {
        for r in self.remotes.iter_mut().filter(|r| r.kind == kind) {
            r.link_key = None;
            r.ltk = None;
        }
    }

    pub fn connected(&self, kind: Kind) -> bool {
        self.remote_conn(kind).is_some()
    }

    /// Whether the host has the mouse's reports switched on (its CCCD written).
    pub fn mouse_ready(&self) -> bool {
        self.remote_conn(Kind::Mouse).is_some_and(|i| {
            let r = &self.remotes[self.conns[i].remote];
            self.conns[i].encrypted && r.gatt.as_ref().is_some_and(|g| g.db.notifying(g.db.report_cccd))
        })
    }

    /// Whether both of the speaker's channels are open.
    pub fn speaker_ready(&self) -> bool {
        self.remote_conn(Kind::Speaker).is_some_and(|i| self.conns[i].sig.chans.iter().filter(|c| c.psm == AVDTP_PSM && c.open()).count() == 2)
    }

    pub fn keyboard_ready(&self) -> bool {
        self.remote_conn(Kind::Keyboard).is_some_and(|i| self.conns[i].sig.by_psm(0x0011).is_some() && self.conns[i].sig.by_psm(0x0013).is_some())
    }
}

/// The keyboard's answer on the HIDP control channel (HID Profile 1.1 3.1.1): handshakes for
/// SET_*, data for GET_*, "unsupported" for the rest; nothing for HID_CONTROL.
pub fn hidp_control(p: &[u8]) -> Option<Vec<u8>> {
    let &h = p.first()?;
    let (kind, param) = (h >> 4, h & 0x0f);
    Some(match kind {
        // HID_CONTROL (NOP, suspend, exit suspend, virtual cable unplug): no answer
        0x1 => return None,
        // GET_REPORT: the report asked for, all zero (input 8 bytes, output 1)
        0x4 => match param & 0x03 {
            1 => {
                let mut v = vec![0xa1];
                v.extend_from_slice(&[0u8; 8]);
                v
            }
            2 => vec![0xa2, 0x00],
            // no feature reports: ERR_INVALID_REPORT_ID
            _ => vec![0x02],
        },
        // SET_REPORT, SET_PROTOCOL, SET_IDLE: SUCCESSFUL
        0x5 | 0x7 | 0x9 => vec![0x00],
        // GET_PROTOCOL: Report protocol; GET_IDLE: 0
        0x6 => vec![0xa0, 0x01],
        0x8 => vec![0xa0, 0x00],
        // a DATA on the control channel is not answered
        0xa => return None,
        // ERR_UNSUPPORTED_REQUEST
        _ => vec![0x03],
    })
}
