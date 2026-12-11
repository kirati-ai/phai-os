//! HCI packets as they cross /dev/vhci (Core Vol 4 Part E 5.4, with the UART transport's packet
//! type byte of Vol 4 Part A 2 in front): commands from the host, events and ACL data to it.
//! Every reader refuses a packet whose lengths do not agree.

/// The packet type byte (Vol 4 Part A 2, Table 2.1); 0xff is vhci's own (the vendor packet that
/// makes the controller).
pub const COMMAND: u8 = 0x01;
pub const ACL: u8 = 0x02;
pub const SCO: u8 = 0x03;
pub const EVENT: u8 = 0x04;
pub const ISO: u8 = 0x05;
pub const VENDOR: u8 = 0xff;

/// The largest ACL payload this controller sends in one packet (and says it takes, Read Buffer Size).
pub const ACL_MTU: usize = 1021;

/// Packet_Boundary_Flag (Vol 4 Part E 5.4.2): a first packet that may not be flushed (host to
/// controller), a continuing fragment, a first packet that may.
pub const PB_FIRST_NO_FLUSH: u8 = 0b00;
pub const PB_CONTINUING: u8 = 0b01;
pub const PB_FIRST: u8 = 0b10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Packet {
    /// HCI Command packet: opcode (OGF << 10 | OCF), parameters.
    Command { opcode: u16, params: Vec<u8> },
    /// HCI ACL Data packet: the 12-bit handle, PB and BC flags, the data.
    Acl { handle: u16, pb: u8, bc: u8, data: Vec<u8> },
    /// HCI Event packet.
    Event { code: u8, params: Vec<u8> },
    /// vhci's vendor packet (after its type byte).
    Vendor(Vec<u8>),
    /// SCO, ISO or a type this controller does not speak: kept whole, answered with nothing.
    Other { kind: u8, body: Vec<u8> },
}

pub fn opcode(ogf: u16, ocf: u16) -> u16 {
    (ogf << 10) | (ocf & 0x03ff)
}

/// One packet as vhci hands it over (type byte first).
pub fn parse(b: &[u8]) -> Result<Packet, &'static str> {
    let (&kind, body) = b.split_first().ok_or("empty packet")?;
    match kind {
        COMMAND => {
            if body.len() < 3 {
                return Err("command shorter than its header");
            }
            let opcode = u16::from_le_bytes([body[0], body[1]]);
            let n = body[2] as usize;
            if body.len() != 3 + n {
                return Err("command length does not match");
            }
            Ok(Packet::Command { opcode, params: body[3..].to_vec() })
        }
        ACL => {
            if body.len() < 4 {
                return Err("ACL shorter than its header");
            }
            let h = u16::from_le_bytes([body[0], body[1]]);
            let n = u16::from_le_bytes([body[2], body[3]]) as usize;
            if body.len() != 4 + n {
                return Err("ACL length does not match");
            }
            Ok(Packet::Acl { handle: h & 0x0fff, pb: ((h >> 12) & 3) as u8, bc: ((h >> 14) & 3) as u8, data: body[4..].to_vec() })
        }
        EVENT => {
            if body.len() < 2 {
                return Err("event shorter than its header");
            }
            let n = body[1] as usize;
            if body.len() != 2 + n {
                return Err("event length does not match");
            }
            Ok(Packet::Event { code: body[0], params: body[2..].to_vec() })
        }
        VENDOR => Ok(Packet::Vendor(body.to_vec())),
        _ => Ok(Packet::Other { kind, body: body.to_vec() }),
    }
}

impl Packet {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Packet::Command { opcode, params } => {
                let mut v = vec![COMMAND];
                v.extend_from_slice(&opcode.to_le_bytes());
                v.push(params.len().min(255) as u8);
                v.extend_from_slice(&params[..params.len().min(255)]);
                v
            }
            Packet::Acl { handle, pb, bc, data } => {
                let mut v = vec![ACL];
                let h = (handle & 0x0fff) | (u16::from(pb & 3) << 12) | (u16::from(bc & 3) << 14);
                v.extend_from_slice(&h.to_le_bytes());
                v.extend_from_slice(&(data.len() as u16).to_le_bytes());
                v.extend_from_slice(data);
                v
            }
            Packet::Event { code, params } => event(*code, params),
            Packet::Vendor(b) => {
                let mut v = vec![VENDOR];
                v.extend_from_slice(b);
                v
            }
            Packet::Other { kind, body } => {
                let mut v = vec![*kind];
                v.extend_from_slice(body);
                v
            }
        }
    }
}

/// An event packet (type byte included). Parameters past 255 bytes cannot be said and are cut;
/// every event this controller builds is within it.
pub fn event(code: u8, params: &[u8]) -> Vec<u8> {
    let n = params.len().min(255);
    let mut v = Vec::with_capacity(3 + n);
    v.push(EVENT);
    v.push(code);
    v.push(n as u8);
    v.extend_from_slice(&params[..n]);
    v
}

/// Events (Vol 4 Part E 7.7), by code.
pub mod ev {
    pub const INQUIRY_COMPLETE: u8 = 0x01;
    pub const INQUIRY_RESULT: u8 = 0x02;
    pub const CONN_COMPLETE: u8 = 0x03;
    pub const CONN_REQUEST: u8 = 0x04;
    pub const DISCONN_COMPLETE: u8 = 0x05;
    pub const AUTH_COMPLETE: u8 = 0x06;
    pub const REMOTE_NAME: u8 = 0x07;
    pub const ENCRYPT_CHANGE: u8 = 0x08;
    pub const REMOTE_FEATURES: u8 = 0x0b;
    pub const REMOTE_VERSION: u8 = 0x0c;
    pub const CMD_COMPLETE: u8 = 0x0e;
    pub const CMD_STATUS: u8 = 0x0f;
    pub const NUM_COMP_PKTS: u8 = 0x13;
    pub const PIN_CODE_REQ: u8 = 0x16;
    pub const LINK_KEY_REQ: u8 = 0x17;
    pub const LINK_KEY_NOTIFY: u8 = 0x18;
    pub const CLOCK_OFFSET: u8 = 0x1c;
    pub const PKT_TYPE_CHANGE: u8 = 0x1d;
    pub const INQUIRY_RESULT_RSSI: u8 = 0x22;
    pub const REMOTE_EXT_FEATURES: u8 = 0x23;
    pub const EXT_INQUIRY_RESULT: u8 = 0x2f;
    pub const IO_CAPA_REQUEST: u8 = 0x31;
    pub const IO_CAPA_RESPONSE: u8 = 0x32;
    pub const USER_CONFIRM_REQ: u8 = 0x33;
    pub const USER_PASSKEY_REQ: u8 = 0x34;
    pub const SIMPLE_PAIR_COMPLETE: u8 = 0x36;
    pub const USER_PASSKEY_NOTIFY: u8 = 0x3b;
    pub const KEYPRESS_NOTIFY: u8 = 0x3c;
    pub const LE_META: u8 = 0x3e;
    // LE Meta subevents (7.7.65)
    pub const LE_CONN_COMPLETE: u8 = 0x01;
    pub const LE_ADV_REPORT: u8 = 0x02;
    pub const LE_CONN_UPDATE_COMPLETE: u8 = 0x03;
    pub const LE_REMOTE_FEATURES: u8 = 0x04;
    pub const LE_LTK_REQUEST: u8 = 0x05;
}

/// Command Complete (7.7.14) of `opcode`, its return parameters (status first) after.
pub fn cmd_complete(opcode: u16, ret: &[u8]) -> Vec<u8> {
    let mut p = vec![1u8];
    p.extend_from_slice(&opcode.to_le_bytes());
    p.extend_from_slice(ret);
    event(ev::CMD_COMPLETE, &p)
}

/// Command Status (7.7.15).
pub fn cmd_status(status: u8, opcode: u16) -> Vec<u8> {
    let mut p = vec![status, 1u8];
    p.extend_from_slice(&opcode.to_le_bytes());
    event(ev::CMD_STATUS, &p)
}

/// LE Meta event (7.7.65): the subevent code, then its parameters.
pub fn le_meta(sub: u8, params: &[u8]) -> Vec<u8> {
    let mut p = vec![sub];
    p.extend_from_slice(params);
    event(ev::LE_META, &p)
}

/// Number Of Completed Packets (7.7.19) for one handle.
pub fn completed(handle: u16, count: u16) -> Vec<u8> {
    let mut p = vec![1u8];
    p.extend_from_slice(&handle.to_le_bytes());
    p.extend_from_slice(&count.to_le_bytes());
    event(ev::NUM_COMP_PKTS, &p)
}

/// An L2CAP frame (its length and channel in front, Vol 3 Part A 3.1) as ACL packets to the host,
/// cut at [`ACL_MTU`]: the first as "first, flushable", the rest as continuing fragments.
pub fn acl_frames(handle: u16, cid: u16, payload: &[u8]) -> Vec<Vec<u8>> {
    let mut l2 = Vec::with_capacity(4 + payload.len());
    l2.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    l2.extend_from_slice(&cid.to_le_bytes());
    l2.extend_from_slice(payload);
    l2.chunks(ACL_MTU)
        .enumerate()
        .map(|(i, c)| Packet::Acl { handle, pb: if i == 0 { PB_FIRST } else { PB_CONTINUING }, bc: 0, data: c.to_vec() }.encode())
        .collect()
}

/// Puts ACL fragments from the host back together into whole L2CAP frames (Vol 3 Part A 7.2).
#[derive(Debug, Default)]
pub struct Reassembly {
    buf: Vec<u8>,
}

/// The longest L2CAP frame put back together; a host sending more is cut off rather than let
/// the buffer grow (no frame this controller expects is near it).
pub const MAX_FRAME: usize = 65_539;

impl Reassembly {
    /// One fragment in; the whole frame (channel id, payload) when it is complete.
    pub fn push(&mut self, pb: u8, data: &[u8]) -> Option<(u16, Vec<u8>)> {
        if pb == PB_CONTINUING {
            if self.buf.is_empty() {
                return None; // a continuation of nothing: dropped
            }
        } else {
            self.buf.clear();
        }
        if self.buf.len() + data.len() > MAX_FRAME {
            self.buf.clear();
            return None;
        }
        self.buf.extend_from_slice(data);
        if self.buf.len() < 4 {
            return None;
        }
        let len = u16::from_le_bytes([self.buf[0], self.buf[1]]) as usize;
        if self.buf.len() < 4 + len {
            return None;
        }
        let cid = u16::from_le_bytes([self.buf[2], self.buf[3]]);
        let payload = self.buf[4..4 + len].to_vec();
        self.buf.clear();
        Some((cid, payload))
    }
}

/// A Bluetooth device address, kept as it is on the wire (least significant byte first).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Bdaddr(pub [u8; 6]);

impl Bdaddr {
    /// "AA:BB:CC:DD:EE:FF", most significant byte first, as people write it.
    pub fn parse(s: &str) -> Option<Bdaddr> {
        let parts: Vec<&str> = s.split(':').collect();
        if parts.len() != 6 {
            return None;
        }
        let mut b = [0u8; 6];
        for (i, p) in parts.iter().enumerate() {
            if p.len() != 2 {
                return None;
            }
            b[5 - i] = u8::from_str_radix(p, 16).ok()?;
        }
        Some(Bdaddr(b))
    }

    pub fn from_slice(b: &[u8]) -> Option<Bdaddr> {
        Some(Bdaddr(b.get(..6)?.try_into().ok()?))
    }
}

impl std::fmt::Display for Bdaddr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let b = self.0;
        write!(f, "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}", b[5], b[4], b[3], b[2], b[1], b[0])
    }
}
