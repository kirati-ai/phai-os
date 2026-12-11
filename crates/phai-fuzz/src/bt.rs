//! phai-bluetooth's readers of bytes and text from outside (written 2026-12-11): the kernel's mgmt
//! events, what devices send (EIR, SDP, ATT), uhid's events, the control socket's lines, the key
//! and .hid files; and the owner itself (`Daemon`: the core, HID and the clients) driven by a
//! recorded session, so the mutations reach pairing, SDP, HID over GATT and uhid.
//!
//! The devices here (a keyboard's SDP records, a keyboard's and a mouse's GATT tables) are lifted
//! from phai-bluetooth's tests (src/tests.rs, src/tests_hid.rs).

use phai_bluetooth::control::{self, Client};
use phai_bluetooth::daemon::Daemon;
use phai_bluetooth::hid::{HidCache, Io, LinkId, UhidId};
use phai_bluetooth::hogp::Hogp;
use phai_bluetooth::keys::{AdapterRecord, Irk, LinkKey, LongTermKey, Record};
use phai_bluetooth::mgmt::{self, ev, op, packet, Settings};
use phai_bluetooth::{att, eir, hidp, kind, sdp, uhid, Address, AddressType, Options};
use phai_fuzz::Target;

fn t(s: &str) -> Vec<u8> {
    s.as_bytes().to_vec()
}

fn text_of(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

// ------------------------------------------------------------ what the kernel and devices say

const HCI0: [u8; 6] = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06];
/// 00:1A:7D:DA:71:13, a classic keyboard (wire order).
const DEV: [u8; 6] = [0x13, 0x71, 0xDA, 0x7D, 0x1A, 0x00];
/// 0C:BE:EF:00:00:01, an LE mouse.
const LE: [u8; 6] = [0x01, 0x00, 0x00, 0xEF, 0xBE, 0x0C];
const ALL: u32 = 0x0000_3eff;
const ON: u32 = Settings::BREDR | Settings::LE | Settings::POWERED | Settings::CONNECTABLE | Settings::BONDABLE | Settings::SSP;

fn cc(index: u16, opcode: u16, status: u8, params: &[u8]) -> Vec<u8> {
    let mut p = opcode.to_le_bytes().to_vec();
    p.push(status);
    p.extend_from_slice(params);
    packet(ev::CMD_COMPLETE, index, &p)
}

fn info(addr: [u8; 6], supported: u32, current: u32, name: &str) -> Vec<u8> {
    let mut p = addr.to_vec();
    p.push(9);
    p.extend_from_slice(&[0x02, 0x00]);
    p.extend_from_slice(&supported.to_le_bytes());
    p.extend_from_slice(&current.to_le_bytes());
    p.extend_from_slice(&[0x0c, 0x01, 0x00]);
    let mut n = name.as_bytes().to_vec();
    n.resize(249, 0);
    p.extend_from_slice(&n);
    p.extend_from_slice(&[0u8; 11]);
    p
}

fn found(index: u16, addr: [u8; 6], t: u8, rssi: i8, flags: u32, eir: &[u8]) -> Vec<u8> {
    let mut p = addr.to_vec();
    p.push(t);
    p.push(rssi as u8);
    p.extend_from_slice(&flags.to_le_bytes());
    p.extend_from_slice(&(eir.len() as u16).to_le_bytes());
    p.extend_from_slice(eir);
    packet(ev::DEVICE_FOUND, index, &p)
}

fn addr_ev(code: u16, index: u16, addr: [u8; 6], t: u8, rest: &[u8]) -> Vec<u8> {
    let mut p = addr.to_vec();
    p.push(t);
    p.extend_from_slice(rest);
    packet(code, index, &p)
}

fn link_key_ev(addr: [u8; 6]) -> Vec<u8> {
    let mut p = vec![1];
    p.extend_from_slice(&addr);
    p.extend_from_slice(&[0x00, 0x05]);
    p.extend_from_slice(&[0xAA; 16]);
    p.push(0);
    packet(ev::NEW_LINK_KEY, 0, &p)
}

fn ltk_ev(addr: [u8; 6]) -> Vec<u8> {
    let mut p = vec![1];
    p.extend_from_slice(&addr);
    p.extend_from_slice(&[1, 0x02, 0x00, 16, 0, 0]);
    p.extend_from_slice(&[0; 8]);
    p.extend_from_slice(&[0x55; 16]);
    packet(ev::NEW_LONG_TERM_KEY, 0, &p)
}

/// EIR: flags, a complete name, a class of device (a keyboard), a 16-bit UUID list (HID).
fn keyboard_eir() -> Vec<u8> {
    let mut e = vec![2, 0x01, 0x06];
    let name = "Keyboard ไผ่".as_bytes();
    e.push(name.len() as u8 + 1);
    e.push(0x09);
    e.extend(name);
    e.extend([4, 0x0D, 0x40, 0x25, 0x00]);
    e.extend([3, 0x03, 0x24, 0x11]);
    e
}

/// A keyboard's HID record (HID Profile 1.1 5.3), from phai-bluetooth's tests.
fn hid_lists() -> Vec<u8> {
    vec![
        0x35, 0x3D, 0x35, 0x3B, 0x09, 0x01, 0x00, 0x25, 0x05, b'M', b'o', b'u', b's', b'e', 0x09, 0x02, 0x01, 0x09, 0x01, 0x11, 0x09, 0x02, 0x02, 0x08, 0x80, 0x09, 0x02, 0x03, 0x08, 0x21, 0x09, 0x02, 0x04, 0x28, 0x01, 0x09, 0x02, 0x05, 0x28, 0x00, 0x09,
        0x02, 0x06, 0x35, 0x0D, 0x35, 0x0B, 0x08, 0x22, 0x25, 0x07, 0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0xC0, 0x09, 0x02, 0x0E, 0x28, 0x01,
    ]
}

/// The Device ID record: vendor 0x046D, product 0xB01A, version 0x0100.
fn pnp_lists() -> Vec<u8> {
    vec![0x35, 0x1A, 0x35, 0x18, 0x09, 0x02, 0x01, 0x09, 0x04, 0x6D, 0x09, 0x02, 0x02, 0x09, 0xB0, 0x1A, 0x09, 0x02, 0x03, 0x09, 0x01, 0x00, 0x09, 0x02, 0x05, 0x09, 0x00, 0x02]
}

fn sdp_rsp(tid: u16, part: &[u8], cont: &[u8]) -> Vec<u8> {
    let plen = 2 + part.len() + 1 + cont.len();
    let mut v = vec![0x07, (tid >> 8) as u8, tid as u8, (plen >> 8) as u8, plen as u8, (part.len() >> 8) as u8, part.len() as u8];
    v.extend_from_slice(part);
    v.push(cont.len() as u8);
    v.extend_from_slice(cont);
    v
}

fn kbd_map() -> Vec<u8> {
    vec![
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0x95, 0x01, 0x75, 0x08, 0x81, 0x01, 0x95, 0x06, 0x75, 0x08, 0x15, 0x00, 0x25, 0x65,
        0x19, 0x00, 0x29, 0x65, 0x81, 0x00, 0x95, 0x05, 0x75, 0x01, 0x05, 0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02, 0x95, 0x01, 0x75, 0x03, 0x91, 0x01, 0xC0,
    ]
}

fn mouse_map() -> Vec<u8> {
    vec![
        0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01, 0x29, 0x03, 0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01, 0x75, 0x05, 0x81, 0x01, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31,
        0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x02, 0x81, 0x06, 0xC0, 0xC0,
    ]
}

/// A GATT server in a few lines (lifted from phai-bluetooth's tests): its attributes, answering
/// the requests HID over GATT makes.
struct Server {
    attrs: Vec<(u16, u16, Vec<u8>)>,
    mtu: usize,
}

impl Server {
    fn keyboard() -> Server {
        let a = vec![
            (1, 0x2800, vec![0x00, 0x18]),
            (2, 0x2803, vec![0x02, 0x03, 0x00, 0x00, 0x2A]),
            (3, 0x2A00, b"Kbd".to_vec()),
            (4, 0x2800, vec![0x0F, 0x18]),
            (5, 0x2803, vec![0x12, 0x06, 0x00, 0x19, 0x2A]),
            (6, 0x2A19, vec![87]),
            (7, 0x2902, vec![0, 0]),
            (8, 0x2800, vec![0x12, 0x18]),
            (9, 0x2803, vec![0x02, 0x0A, 0x00, 0x4A, 0x2A]),
            (10, 0x2A4A, vec![0x11, 0x01, 0x00, 0x03]),
            (11, 0x2803, vec![0x02, 0x0C, 0x00, 0x4B, 0x2A]),
            (12, 0x2A4B, kbd_map()),
            (13, 0x2803, vec![0x12, 0x0E, 0x00, 0x4D, 0x2A]),
            (14, 0x2A4D, vec![0; 8]),
            (15, 0x2902, vec![0, 0]),
            (16, 0x2908, vec![0x01, 0x01]),
            (17, 0x2803, vec![0x0E, 0x12, 0x00, 0x4D, 0x2A]),
            (18, 0x2A4D, vec![0]),
            (19, 0x2908, vec![0x01, 0x02]),
            (20, 0x2803, vec![0x04, 0x15, 0x00, 0x4E, 0x2A]),
            (21, 0x2A4E, vec![0x01]),
            (22, 0x2800, vec![0x0A, 0x18]),
            (23, 0x2803, vec![0x02, 0x18, 0x00, 0x50, 0x2A]),
            (24, 0x2A50, vec![0x02, 0x6D, 0x04, 0x1A, 0xB0, 0x01, 0x00]),
        ];
        Server { attrs: a, mtu: 23 }
    }

    fn mouse() -> Server {
        let a = vec![
            (1, 0x2800, vec![0x12, 0x18]),
            (2, 0x2803, vec![0x02, 0x03, 0x00, 0x4B, 0x2A]),
            (3, 0x2A4B, mouse_map()),
            (4, 0x2803, vec![0x12, 0x05, 0x00, 0x4D, 0x2A]),
            (5, 0x2A4D, vec![0, 0, 0]),
            (6, 0x2902, vec![0, 0]),
            (7, 0x2908, vec![0x00, 0x01]),
        ];
        Server { attrs: a, mtu: 23 }
    }

    fn err(op: u8, h: u16, code: u8) -> Option<Vec<u8>> {
        Some(vec![0x01, op, h as u8, (h >> 8) as u8, code])
    }

    fn answer(&self, q: &[u8]) -> Option<Vec<u8>> {
        let le = |i: usize| q.get(i..i + 2).map_or(0, |x| u16::from_le_bytes([x[0], x[1]]));
        let o = *q.first()?;
        let find = |h: u16| self.attrs.iter().position(|a| a.0 == h);
        match o {
            0x02 => Some(vec![0x03, self.mtu as u8, (self.mtu >> 8) as u8]),
            0x10 => {
                let (s, e) = (le(1), le(3));
                let starts: Vec<u16> = self.attrs.iter().filter(|a| a.1 == 0x2800).map(|a| a.0).collect();
                let mut out = vec![0x11, 6];
                for (k, &h) in starts.iter().enumerate().filter(|(_, h)| **h >= s && **h <= e) {
                    let end = starts.get(k + 1).map_or(0xFFFF, |n| n - 1);
                    if out.len() + 6 > self.mtu {
                        break;
                    }
                    out.extend_from_slice(&h.to_le_bytes());
                    out.extend_from_slice(&end.to_le_bytes());
                    out.extend_from_slice(&self.attrs[find(h)?].2);
                }
                if out.len() == 2 {
                    Server::err(o, s, 0x0A)
                } else {
                    Some(out)
                }
            }
            0x08 => {
                let (s, e, ty) = (le(1), le(3), le(5));
                let mut out = vec![0x09, 7];
                for a in self.attrs.iter().filter(|a| a.0 >= s && a.0 <= e && a.1 == ty) {
                    if out.len() + 7 > self.mtu {
                        break;
                    }
                    out.extend_from_slice(&a.0.to_le_bytes());
                    out.extend_from_slice(&a.2);
                }
                if out.len() == 2 {
                    Server::err(o, s, 0x0A)
                } else {
                    Some(out)
                }
            }
            0x04 => {
                let (s, e) = (le(1), le(3));
                let mut out = vec![0x05, 0x01];
                for a in self.attrs.iter().filter(|a| a.0 >= s && a.0 <= e) {
                    if out.len() + 4 > self.mtu {
                        break;
                    }
                    out.extend_from_slice(&a.0.to_le_bytes());
                    out.extend_from_slice(&a.1.to_le_bytes());
                }
                if out.len() == 2 {
                    Server::err(o, s, 0x0A)
                } else {
                    Some(out)
                }
            }
            0x0A | 0x0C => {
                let h = le(1);
                let Some(i) = find(h) else { return Server::err(o, h, 0x01) };
                let v = &self.attrs[i].2;
                let off = if o == 0x0C { le(3) as usize } else { 0 };
                if off > v.len() {
                    return Server::err(o, h, 0x07);
                }
                let mut out = vec![o + 1];
                out.extend_from_slice(&v[off..(off + self.mtu - 1).min(v.len())]);
                Some(out)
            }
            0x12 => Some(vec![0x13]),
            0x52 | 0x1E => None,
            _ => Server::err(o, 0, 0x06),
        }
    }
}

// ------------------------------------------------------------ records: one input, many events

/// An input of records, each a kind, a 2-byte length (little end) and its bytes.
fn records(b: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut rest = b;
    std::iter::from_fn(move || {
        if rest.len() < 3 {
            return None;
        }
        let kind = rest[0];
        let len = (u16::from_le_bytes([rest[1], rest[2]]) as usize).min(rest.len() - 3);
        let p = &rest[3..3 + len];
        rest = &rest[3 + len..];
        Some((kind, p))
    })
    .take(1024)
}

fn record(out: &mut Vec<u8>, kind: u8, p: &[u8]) {
    out.push(kind);
    out.extend((p.len() as u16).to_le_bytes());
    out.extend(p);
}

/// The owner, as `serve` runs it, with the socket side's part played by the records: the
/// kernel's packets, a client's bytes, channels opening and their data, uhid's events, time.
struct Rig {
    d: Daemon,
    now: u64,
    client: u32,
    links: Vec<LinkId>,
    ctrls: Vec<LinkId>,
    uhids: Vec<UhidId>,
    /// What HID sent on its channels since last looked (for the recorder).
    sent: Vec<(LinkId, Vec<u8>)>,
}

/// What each record's kind does.
mod rec {
    pub const MGMT: u8 = 0;
    pub const CLIENT: u8 = 1;
    pub const LINK_UP: u8 = 2;
    pub const LINK_DATA: u8 = 3;
    pub const TIME: u8 = 4;
    pub const ANSWER: u8 = 5;
    pub const UHID: u8 = 6;
    pub const HIDP_DONE: u8 = 7;
    pub const ACCEPTED: u8 = 8;
    pub const LINK_CLOSED: u8 = 9;
    pub const UHID_FAILED: u8 = 10;
    pub const KINDS: u8 = 11;
}

impl Rig {
    fn new() -> Rig {
        let mut d = Daemon::new(Options::quiet(), 0);
        let client = d.client_open().expect("a client");
        let mut r = Rig { d, now: 1, client, links: vec![], ctrls: vec![], uhids: vec![], sent: vec![] };
        r.settle();
        r
    }

    fn pick<T: Copy>(v: &[T], p: &[u8]) -> Option<T> {
        (!v.is_empty()).then(|| v[*p.first().unwrap_or(&0) as usize % v.len()])
    }

    /// The pump run and what came out taken, as the socket side takes it.
    fn settle(&mut self) {
        self.d.pump(self.now);
        while let Some(io) = self.d.hid.pop_io() {
            match io {
                Io::Connect { link, .. } => self.links.push(link),
                Io::Send { link, data } => self.sent.push((link, data)),
                Io::HidpAdd { ctrl, .. } => self.ctrls.push(ctrl),
                Io::UhidCreate { uhid, .. } => self.uhids.push(uhid),
                _ => {}
            }
        }
        for v in [&mut self.links, &mut self.ctrls, &mut self.uhids] {
            if v.len() > 64 {
                v.drain(..v.len() - 64);
            }
        }
        if self.sent.len() > 256 {
            self.sent.clear();
        }
        let _ = self.d.take_log();
        if let Some(c) = self.d.client(self.client) {
            let n = c.waiting();
            c.consume(n);
        }
    }

    fn step(&mut self, kind: u8, p: &[u8]) {
        let now = self.now;
        match kind % rec::KINDS {
            rec::MGMT => self.d.core.feed(p, now),
            rec::CLIENT => self.d.client_input(self.client, p, now),
            rec::LINK_UP => {
                if let Some(l) = Self::pick(&self.links, p) {
                    self.d.hid.link_up(l, now);
                }
            }
            rec::LINK_DATA => {
                if let Some(l) = Self::pick(&self.links, p) {
                    self.d.hid.link_data(l, p.get(1..).unwrap_or(&[]), now);
                }
            }
            rec::TIME => {
                let add = p.iter().take(4).fold(0u64, |a, &x| a << 8 | x as u64);
                self.now = self.now.saturating_add(add.max(1));
            }
            rec::ANSWER => {
                // the kernel answers every command waiting, with the status the record gives
                let status = p.first().copied().unwrap_or(0);
                let mut n = 0;
                while let Some(q) = self.d.core.pop_out() {
                    n += 1;
                    if n > 64 || q.len() < 6 {
                        break;
                    }
                    let (o, index) = (u16::from_le_bytes([q[0], q[1]]), u16::from_le_bytes([q[2], q[3]]));
                    let params: Vec<u8> = match o {
                        op::READ_VERSION => vec![1, 22, 0],
                        op::READ_INDEX_LIST => vec![1, 0, 0, 0],
                        op::READ_INFO => info(HCI0, ALL, ON, "phai"),
                        op::GET_CONNECTIONS => vec![0, 0],
                        op::LOAD_LINK_KEYS | op::LOAD_LONG_TERM_KEYS | op::LOAD_IRKS | op::SET_IO_CAPABILITY | op::ADD_DEVICE | op::REMOVE_DEVICE => q.get(6..13).map(<[u8]>::to_vec).filter(|_| matches!(o, op::ADD_DEVICE | op::REMOVE_DEVICE)).unwrap_or_default(),
                        op::PAIR_DEVICE | op::CANCEL_PAIR_DEVICE | op::UNPAIR_DEVICE | op::DISCONNECT | op::USER_CONFIRM_REPLY | op::USER_CONFIRM_NEG_REPLY | op::USER_PASSKEY_REPLY | op::USER_PASSKEY_NEG_REPLY | op::PIN_CODE_REPLY | op::PIN_CODE_NEG_REPLY => q.get(6..13).map(<[u8]>::to_vec).unwrap_or_default(),
                        op::START_DISCOVERY | op::STOP_DISCOVERY => q.get(6..7).map(<[u8]>::to_vec).unwrap_or_default(),
                        _ => ON.to_le_bytes().to_vec(),
                    };
                    self.d.core.feed(&cc(index, o, status, &params), now);
                }
            }
            rec::UHID => {
                if let Some(u) = Self::pick(&self.uhids, p) {
                    self.d.hid.uhid_event(u, p.get(1..).unwrap_or(&[]), now);
                }
            }
            rec::HIDP_DONE => {
                if let Some(c) = Self::pick(&self.ctrls, p) {
                    let r = if p.get(1).copied().unwrap_or(0) % 2 == 0 { Ok(()) } else { Err("EIO".to_string()) };
                    self.d.hid.hidp_done(c, r, now);
                }
            }
            rec::ACCEPTED => {
                let peer = if p.len() >= 6 { Address::from_wire(p) } else { Address(DEV) };
                let psm = p.get(6..8).map_or(hidp::PSM_CONTROL, |x| u16::from_le_bytes([x[0], x[1]]));
                if let Some(l) = self.d.hid.accepted(Address(HCI0), peer, psm, now) {
                    self.links.push(l);
                }
            }
            rec::LINK_CLOSED => {
                if let Some(l) = Self::pick(&self.links, p) {
                    self.d.hid.link_closed(l, "closed", now);
                }
            }
            rec::UHID_FAILED => {
                if let Some(u) = Self::pick(&self.uhids, p) {
                    self.d.hid.uhid_failed(u, "ENODEV", now);
                }
            }
            _ => {}
        }
        self.settle();
    }
}

fn run_daemon(b: &[u8]) {
    let mut r = Rig::new();
    for (kind, p) in records(b) {
        r.step(kind, p);
    }
    let _ = r.d.deadline();
}

/// A recorded session: the adapter read, a scan, a classic keyboard paired (SDP, HIDP) and an LE
/// mouse paired (HID over GATT, uhid), keys, lights and a get-report from the kernel, a
/// disconnect and time passing. Each step is done and written down, so the replay is the same.
struct Recorder {
    r: Rig,
    out: Vec<u8>,
}

impl Recorder {
    fn step(&mut self, kind: u8, p: &[u8]) {
        record(&mut self.out, kind, p);
        self.r.step(kind, p);
    }

    fn link_index(&self, l: LinkId) -> u8 {
        self.r.links.iter().position(|x| *x == l).unwrap_or(0) as u8
    }

    /// The latest link's index, opened.
    fn up_latest(&mut self) -> Option<LinkId> {
        let l = *self.r.links.last()?;
        let i = self.link_index(l);
        self.step(rec::LINK_UP, &[i]);
        Some(l)
    }

    /// What was sent on `l` since last asked.
    fn sent_on(&mut self, l: LinkId) -> Vec<Vec<u8>> {
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.r.sent).into_iter().partition(|(x, _)| *x == l);
        self.r.sent = rest;
        mine.into_iter().map(|(_, d)| d).collect()
    }

    fn data(&mut self, l: LinkId, d: &[u8]) {
        let mut p = vec![self.link_index(l)];
        p.extend(d);
        self.step(rec::LINK_DATA, &p);
    }
}

fn daemon_seed(classic: bool, le: bool) -> Vec<u8> {
    let mut w = Recorder { r: Rig::new(), out: Vec::new() };
    for _ in 0..4 {
        w.step(rec::ANSWER, &[0]);
    }
    w.step(rec::CLIENT, b"watch on\nlist\nscan on\n");
    w.step(rec::ANSWER, &[0]);
    w.step(rec::MGMT, &packet(ev::DISCOVERING, 0, &[7, 1]));
    w.step(rec::MGMT, &found(0, DEV, 0, -50, 0, &keyboard_eir()));
    w.step(rec::MGMT, &found(0, LE, 1, -40, 0, &[3, 0x19, 0xC2, 0x03, 6, 0x09, b'M', b'o', b'u', b's', b'e']));
    w.step(rec::CLIENT, b"devices\n");
    if classic {
        w.step(rec::CLIENT, b"pair 00:1A:7D:DA:71:13\n");
        w.step(rec::MGMT, &addr_ev(ev::USER_CONFIRM_REQUEST, 0, DEV, 0, &[0, 0x40, 0xE2, 0x01, 0x00]));
        w.step(rec::CLIENT, b"confirm 00:1A:7D:DA:71:13 yes\n");
        w.step(rec::MGMT, &link_key_ev(DEV));
        w.step(rec::ANSWER, &[0]);
        // SDP: the HID record, then the Device ID
        if let Some(sdp_link) = w.up_latest() {
            for lists in [hid_lists(), pnp_lists()] {
                let q = w.sent_on(sdp_link);
                let tid = q.last().filter(|q| q.len() >= 3).map_or(1, |q| u16::from_be_bytes([q[1], q[2]]));
                w.data(sdp_link, &sdp_rsp(tid, &lists, &[]));
            }
            // its control channel, then the interrupt one, then HIDP
            w.up_latest();
            w.up_latest();
            w.step(rec::HIDP_DONE, &[0, 0]);
        }
    }
    if le {
        w.step(rec::CLIENT, b"pair 0C:BE:EF:00:00:01 hci0 le-public\n");
        w.step(rec::MGMT, &addr_ev(ev::DEVICE_CONNECTED, 0, LE, 1, &[0, 0, 0, 0, 0, 0]));
        w.step(rec::MGMT, &ltk_ev(LE));
        w.step(rec::ANSWER, &[0]);
        if let Some(att_link) = w.up_latest() {
            let s = if classic { Server::mouse() } else { Server::keyboard() };
            for _ in 0..200 {
                let q = w.sent_on(att_link);
                if q.is_empty() {
                    break;
                }
                for x in q {
                    if let Some(a) = s.answer(&x) {
                        w.data(att_link, &a);
                    }
                }
            }
            // a movement, the battery, an indication
            w.data(att_link, &[0x1B, 0x05, 0x00, 1, 5, 0xFB]);
            w.data(att_link, &[0x1D, 0x0E, 0x00, 0, 0, 4, 0, 0, 0, 0, 0]);
            // the kernel: start, open, the lights, a get-report
            for e in [uhid_ev(uhid::ev::START, &[]), uhid_ev(uhid::ev::OPEN, &[]), uhid_output(&[0x02]), uhid_get_report(9, 1, 0)] {
                let mut p = vec![0];
                p.extend(e);
                w.step(rec::UHID, &p);
            }
        }
    }
    w.step(rec::TIME, &[0, 0, 0xEA, 0x60]);
    w.step(rec::MGMT, &addr_ev(ev::DEVICE_DISCONNECTED, 0, LE, 1, &[1]));
    w.step(rec::MGMT, &addr_ev(ev::DEVICE_DISCONNECTED, 0, DEV, 0, &[3]));
    w.step(rec::TIME, &[0, 0, 0x13, 0x88]);
    w.step(rec::ACCEPTED, &[DEV, [0x11, 0x00, 0, 0, 0, 0]].concat());
    w.step(rec::CLIENT, b"forget 00:1A:7D:DA:71:13\nscan off\npower off\nquit\n");
    w.step(rec::ANSWER, &[0]);
    w.out
}

/// uhid's events as the kernel writes them (linux/uhid.h: a u32 type, then the union).
fn uhid_ev(ty: u32, body: &[u8]) -> Vec<u8> {
    let mut v = ty.to_ne_bytes().to_vec();
    v.extend(body);
    v.resize(uhid::EVENT_LEN, 0);
    v
}

fn uhid_output(data: &[u8]) -> Vec<u8> {
    let mut body = data.to_vec();
    body.resize(uhid::DATA_MAX, 0);
    body.extend((data.len() as u16).to_ne_bytes());
    body.push(uhid::OUTPUT_REPORT);
    uhid_ev(uhid::ev::OUTPUT, &body)
}

fn uhid_get_report(id: u32, rnum: u8, rtype: u8) -> Vec<u8> {
    let mut body = id.to_ne_bytes().to_vec();
    body.push(rnum);
    body.push(rtype);
    uhid_ev(uhid::ev::GET_REPORT, &body)
}

// ------------------------------------------------------------ the stateless readers

fn run_bytes(b: &[u8]) {
    let _ = mgmt::decode(b);
    let p = b.get(mgmt::HEADER..).unwrap_or(&[]);
    let _ = mgmt::read_version(p);
    let _ = mgmt::read_index_list(p);
    let _ = mgmt::read_info(p);
    let _ = mgmt::read_connections(p);
    let _ = (LinkKey::decode(b), LongTermKey::decode(b), Irk::decode(b));
    let e = eir::parse(b);
    let _ = kind::kind(e.class, e.appearance, &e.uuids);
    let _ = eir::name(b);
    if let Ok(att::Pdu::Request { opcode, body }) = att::decode(b) {
        let _ = att::answer_request(opcode, &body, 23);
        let _ = att::answer_request(opcode, &body, 517);
    }
    if b.len() >= 4 {
        let (s, e2) = (u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]]));
        let _ = att::Characteristic::parse(s, &b[4..]);
        let _ = att::Service::parse(s, e2, &b[4..]);
    }
    let _ = uhid::decode(b);
    let _ = uhid::check_descriptor(b);
    let _ = hidp::parse_sockaddr_l2(b);
    if let Ok((e, n)) = sdp::decode(b) {
        assert!(n <= b.len());
        let mut again = Vec::new();
        sdp::encode(&e, &mut again);
        assert_eq!(sdp::decode(&again).map(|x| x.0).ok(), Some(e), "an element written and read again");
    }
    if let Ok(rs) = sdp::records(b) {
        let _ = sdp::hid_record(&rs);
        let _ = sdp::pnp_record(&rs);
    }
    let _ = sdp::parse_response(b);
}

fn bytes_seeds() -> Vec<Vec<u8>> {
    let mut v = vec![
        cc(0, op::READ_INFO, 0, &info(HCI0, ALL, ON, "phai")),
        cc(0xffff, op::READ_INDEX_LIST, 0, &[2, 0, 0, 0, 1, 0]),
        cc(0, op::GET_CONNECTIONS, 0, &[1, 0, 0x13, 0x71, 0xDA, 0x7D, 0x1A, 0x00, 0]),
        found(0, DEV, 0, -50, 0, &keyboard_eir()),
        link_key_ev(DEV),
        ltk_ev(LE),
        keyboard_eir(),
        hid_lists(),
        pnp_lists(),
        sdp_rsp(1, &hid_lists(), &[0x02, 0xAA, 0xBB]),
        vec![0x11, 6, 0x01, 0x00, 0x07, 0x00, 0x00, 0x18, 0x08, 0x00, 0xFF, 0xFF, 0x12, 0x18],
        vec![0x09, 7, 0x02, 0x00, 0x02, 0x03, 0x00, 0x00, 0x2A, 0x05, 0x00, 0x12, 0x06, 0x00, 0x19, 0x2A],
        vec![0x05, 0x02, 0x01, 0x00, 0xFB, 0x34, 0x9B, 0x5F, 0x80, 0x00, 0x00, 0x80, 0x00, 0x10, 0x00, 0x00, 0x4D, 0x2A, 0x00, 0x00],
        vec![0x10, 0x01, 0x00, 0xFF, 0xFF, 0x00, 0x28],
        uhid_get_report(9, 1, 0),
        kbd_map(),
        hidp::sockaddr_l2(hidp::PSM_CONTROL, Address(DEV), 0, 0).to_vec(),
    ];
    v.push(uhid_output(&[0x02]));
    v
}

/// SDP's ServiceSearchAttribute transaction, continuations included: the replies, each with a
/// 2-byte length (big end), to the queries the client makes.
fn run_sdp(b: &[u8]) {
    let mut q = sdp::Query::new(1, 0x1124, &[(0, 0xffff)]);
    let _ = q.first();
    let mut rest = b;
    while rest.len() >= 2 {
        let n = (u16::from_be_bytes([rest[0], rest[1]]) as usize).min(rest.len() - 2);
        match q.answer(&rest[2..2 + n]) {
            Ok(sdp::Step::More(_)) => {}
            Ok(sdp::Step::Done(rs)) => {
                let _ = sdp::hid_record(&rs);
                let _ = sdp::pnp_record(&rs);
                break;
            }
            Err(_) => break,
        }
        rest = &rest[2 + n..];
    }
}

fn sdp_seeds() -> Vec<Vec<u8>> {
    let framed = |ps: &[Vec<u8>]| ps.iter().flat_map(|p| [(p.len() as u16).to_be_bytes().to_vec(), p.clone()].concat()).collect::<Vec<u8>>();
    let l = hid_lists();
    vec![framed(&[sdp_rsp(1, &l, &[])]), framed(&[sdp_rsp(1, &l[..20], &[0x02, 0xAA, 0xBB]), sdp_rsp(2, &l[20..], &[])]), framed(&[sdp_rsp(1, &pnp_lists(), &[])])]
}

/// HID over GATT as the client meets a device: what the device sends, in records (0 a PDU, 1
/// time, 2-4 the kernel's get-report, set-report and output, 5 the link closed).
fn run_hogp(b: &[u8]) {
    let mut h = Hogp::new(0);
    let mut now = 1u64;
    for (kind, p) in records(b) {
        while h.pop_out().is_some() {}
        match kind % 6 {
            0 => h.input(p, now),
            1 => {
                now = now.saturating_add(p.iter().take(4).fold(0u64, |a, &x| a << 8 | x as u64));
                h.tick(now);
            }
            2 => {
                let _ = h.get_report(p.first().copied().unwrap_or(0) as usize, 7, p.get(1).copied().unwrap_or(1), p.get(2).copied().unwrap_or(0), now);
            }
            3 => {
                let _ = h.set_report(p.first().copied().unwrap_or(0) as usize, 8, p.get(1).copied().unwrap_or(1), p.get(2).copied().unwrap_or(1), p.get(3..).unwrap_or(&[]).to_vec(), now);
            }
            4 => {
                let _ = h.output(p.first().copied().unwrap_or(0) as usize, p.get(1).copied().unwrap_or(1), p.get(2).copied().unwrap_or(1), p.get(3..).unwrap_or(&[]).to_vec(), now);
            }
            _ => h.close(),
        }
        let _ = (h.take_events(), h.ready(), h.failed(), h.services().len(), h.next_deadline());
    }
}

fn hogp_seed(s: &Server) -> Vec<u8> {
    let mut h = Hogp::new(0);
    let mut out = Vec::new();
    for _ in 0..10_000 {
        let Some(q) = h.pop_out() else { break };
        if let Some(a) = s.answer(&q) {
            record(&mut out, 0, &a);
            h.input(&a, 1);
        }
    }
    record(&mut out, 0, &[0x1B, 0x0E, 0x00, 0x00, 0x00, 0x04, 0, 0, 0, 0, 0]);
    record(&mut out, 0, &[0x1B, 0x06, 0x00, 50]);
    record(&mut out, 4, &[0, 1, 2, 0x02]);
    record(&mut out, 2, &[0, 1, 0]);
    record(&mut out, 0, &[0x0B, 0, 0, 0, 0, 0, 0, 0, 0]);
    record(&mut out, 0, &[0x02, 0x40, 0x00]);
    record(&mut out, 1, &[0, 0, 0x75, 0x30]);
    out
}

// ------------------------------------------------------------ text

fn run_text(b: &[u8]) {
    let s = text_of(b);
    for l in s.lines().take(64) {
        let _ = control::parse(l);
        for w in l.split_whitespace().take(8) {
            let _ = Address::parse(w);
            let _ = AddressType::from_word(w);
        }
    }
    let mut c = Client::new();
    let _ = c.feed(b);
    c.event("event x");
    c.answer(&["ok".to_string()]);
    let _ = Record::from_text(Address(DEV), &s).to_text();
    let _ = AdapterRecord::from_text(&s).to_text();
    // written and read again, the same (a name of control characters only once read as Some("")
    // and came back as none: tests/fuzz/hid-name-only-control.hid in phai-bluetooth, fixed)
    if let Some(h) = HidCache::from_text(&s) {
        assert_eq!(HidCache::from_text(&h.to_text()), Some(h), "a .hid file written and read again");
    }
}

fn text_seeds() -> Vec<Vec<u8>> {
    let mut rec = Record::new(Address(DEV));
    rec.link_key = LinkKey::decode(&link_key_ev(DEV)[mgmt::HEADER + 1..]);
    rec.name = Some("Keyboard ไผ่".into());
    let mut h = HidCache::new(AddressType::BrEdr);
    h.name = Some("Mouse".into());
    let hid = String::from("transport = bredr\nname = Mouse\nparser = 0x0111\nsubclass = 0x80\ncountry = 33\nvirtual_cable = yes\nreconnect_initiate = no\nnormally_connectable = no\nboot_device = yes\nservice_name = Mouse\ndescriptor = 05010902a101c0\npnp = 2 0x046d 0xb01a 0x0100\n");
    vec![
        t(control::HELP.replace(" | ", "\n").as_str()),
        t("pair 00:1A:7D:DA:71:13 hci0 le-random\nconfirm 00:1A:7D:DA:71:13 yes\npasskey 0C:BE:EF:00:00:01 123456\npin 00:1A:7D:DA:71:13 0000\nwatch on\r\n"),
        rec.to_text().into_bytes(),
        h.to_text().into_bytes(),
        t(&hid),
        t("powered = yes\nname = phai ไผ่\nclass = 0x00010c\n"),
    ]
}

pub fn targets() -> Vec<Target> {
    vec![
        Target { name: "bt-bytes", text: false, seeds: bytes_seeds, run: run_bytes },
        Target { name: "bt-sdp", text: false, seeds: sdp_seeds, run: run_sdp },
        Target { name: "bt-hogp", text: false, seeds: || vec![hogp_seed(&Server::keyboard()), hogp_seed(&Server::mouse())], run: run_hogp },
        Target { name: "bt-text", text: true, seeds: text_seeds, run: run_text },
        Target { name: "bt-daemon", text: false, seeds: || vec![daemon_seed(true, true), daemon_seed(false, true), daemon_seed(true, false)], run: run_daemon },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recorded sessions get as far as they claim when replayed: HIDP asked for the classic
    /// keyboard, uhid for the LE device.
    #[test]
    fn recorded_sessions_reach_hid() {
        for (classic, le) in [(true, true), (false, true), (true, false)] {
            let seed = daemon_seed(classic, le);
            let mut r = Rig::new();
            let mut hidp = false;
            let mut uhid = false;
            for (kind, p) in records(&seed) {
                r.step(kind, p);
                hidp |= !r.ctrls.is_empty();
                uhid |= !r.uhids.is_empty();
            }
            assert_eq!((hidp, uhid), (classic, le), "classic {classic}, le {le}");
        }
    }

    #[test]
    fn hogp_seeds_reach_ready() {
        for s in [Server::keyboard(), Server::mouse()] {
            let seed = hogp_seed(&s);
            let mut h = Hogp::new(0);
            for (kind, p) in records(&seed) {
                if kind == 0 {
                    while h.pop_out().is_some() {}
                    h.input(p, 1);
                }
            }
            assert!(h.services().iter().any(|x| !x.reports.is_empty()), "the reports found");
        }
    }

    #[test]
    fn sdp_seeds_end_in_records() {
        let mut q = sdp::Query::new(1, 0x1124, &[(0, 0xffff)]);
        q.first();
        let b = &sdp_seeds()[1];
        let n = u16::from_be_bytes([b[0], b[1]]) as usize;
        assert!(matches!(q.answer(&b[2..2 + n]), Ok(sdp::Step::More(_))));
        assert!(matches!(q.answer(&b[4 + n..]), Ok(sdp::Step::Done(_))));
    }
}
