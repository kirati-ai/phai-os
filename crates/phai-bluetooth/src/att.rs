//! The Attribute Protocol (Bluetooth Core Specification Vol 3 Part F), the PDUs a GATT client
//! sends and reads, little-endian as the specification lays them out (3.4), and the answers a
//! client with no attributes of its own owes a device that asks it something (a request
//! unanswered stalls the device's ATT for 30 seconds and then drops the link, 3.3.3). Over the
//! fixed L2CAP channel 4 of an LE link, one PDU per packet.

use crate::mgmt::Malformed;

/// ATT's fixed channel on LE (Vol 3 Part A 2.1).
pub const CID: u16 = 0x0004;
/// The ATT_MTU before an exchange (LE: 23, Vol 3 Part G 5.2.1).
pub const DEFAULT_MTU: u16 = 23;
/// The MTU Phai offers: an LE data packet of 251 bytes less L2CAP's 4.
pub const OUR_MTU: u16 = 247;
/// A request without an answer for this long ends the bearer (Vol 3 Part F 3.3.3).
pub const TIMEOUT: u64 = 30_000;

/// Opcodes (Vol 3 Part F 3.4.8, table 3.37).
pub mod op {
    pub const ERROR_RSP: u8 = 0x01;
    pub const MTU_REQ: u8 = 0x02;
    pub const MTU_RSP: u8 = 0x03;
    pub const FIND_INFO_REQ: u8 = 0x04;
    pub const FIND_INFO_RSP: u8 = 0x05;
    pub const FIND_BY_TYPE_REQ: u8 = 0x06;
    pub const FIND_BY_TYPE_RSP: u8 = 0x07;
    pub const READ_BY_TYPE_REQ: u8 = 0x08;
    pub const READ_BY_TYPE_RSP: u8 = 0x09;
    pub const READ_REQ: u8 = 0x0A;
    pub const READ_RSP: u8 = 0x0B;
    pub const READ_BLOB_REQ: u8 = 0x0C;
    pub const READ_BLOB_RSP: u8 = 0x0D;
    pub const READ_MULTI_REQ: u8 = 0x0E;
    pub const READ_BY_GROUP_REQ: u8 = 0x10;
    pub const READ_BY_GROUP_RSP: u8 = 0x11;
    pub const WRITE_REQ: u8 = 0x12;
    pub const WRITE_RSP: u8 = 0x13;
    pub const PREP_WRITE_REQ: u8 = 0x16;
    pub const EXEC_WRITE_REQ: u8 = 0x18;
    pub const NOTIFY: u8 = 0x1B;
    pub const INDICATE: u8 = 0x1D;
    pub const CONFIRM: u8 = 0x1E;
    pub const READ_MULTI_VAR_REQ: u8 = 0x20;
    pub const WRITE_CMD: u8 = 0x52;
    /// Bit 6 of an opcode: a command, never answered.
    pub const COMMAND_FLAG: u8 = 0x40;
}

/// Error codes (Vol 3 Part F 3.4.1.1, table 3.4).
pub mod err {
    pub const INVALID_HANDLE: u8 = 0x01;
    pub const READ_NOT_PERMITTED: u8 = 0x02;
    pub const WRITE_NOT_PERMITTED: u8 = 0x03;
    pub const INSUFFICIENT_AUTHENTICATION: u8 = 0x05;
    pub const REQUEST_NOT_SUPPORTED: u8 = 0x06;
    pub const INVALID_OFFSET: u8 = 0x07;
    pub const INSUFFICIENT_AUTHORIZATION: u8 = 0x08;
    pub const ATTRIBUTE_NOT_FOUND: u8 = 0x0A;
    pub const ATTRIBUTE_NOT_LONG: u8 = 0x0B;
    pub const INSUFFICIENT_KEY_SIZE: u8 = 0x0C;
    pub const INVALID_LENGTH: u8 = 0x0D;
    pub const INSUFFICIENT_ENCRYPTION: u8 = 0x0F;
}

/// GATT's attribute types and the HID, battery and device information UUIDs (Assigned Numbers).
pub mod uuid {
    pub const PRIMARY_SERVICE: u16 = 0x2800;
    pub const CHARACTERISTIC: u16 = 0x2803;
    pub const CCCD: u16 = 0x2902;
    pub const REPORT_REFERENCE: u16 = 0x2908;
    pub const DEVICE_INFORMATION: u16 = 0x180A;
    pub const BATTERY: u16 = 0x180F;
    pub const HID: u16 = 0x1812;
    pub const BATTERY_LEVEL: u16 = 0x2A19;
    pub const HID_INFORMATION: u16 = 0x2A4A;
    pub const REPORT_MAP: u16 = 0x2A4B;
    pub const REPORT: u16 = 0x2A4D;
    pub const PROTOCOL_MODE: u16 = 0x2A4E;
    pub const PNP_ID: u16 = 0x2A50;
}

/// Characteristic properties (Vol 3 Part G 3.3.1.1).
pub mod prop {
    pub const READ: u8 = 0x02;
    pub const WRITE_NO_RSP: u8 = 0x04;
    pub const WRITE: u8 = 0x08;
    pub const NOTIFY: u8 = 0x10;
    pub const INDICATE: u8 = 0x20;
}

/// A UUID as ATT writes it: 2 bytes, or 16 in wire order (least significant first).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Uuid {
    U16(u16),
    U128([u8; 16]),
}

/// The Bluetooth Base UUID's first 12 bytes in wire order (…-0000-1000-8000-00805F9B34FB).
const BASE_HEAD: [u8; 12] = [0xFB, 0x34, 0x9B, 0x5F, 0x80, 0x00, 0x00, 0x80, 0x00, 0x10, 0x00, 0x00];

impl Uuid {
    fn read(b: &[u8]) -> Option<Uuid> {
        match b.len() {
            2 => Some(Uuid::U16(u16::from_le_bytes([b[0], b[1]]))),
            16 => Some(Uuid::U128(b.try_into().ok()?)),
            _ => None,
        }
    }

    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Uuid::U16(v) => out.extend_from_slice(&v.to_le_bytes()),
            Uuid::U128(b) => out.extend_from_slice(b),
        }
    }

    /// Its 16-bit form when it is one (a 128-bit UUID on the Base UUID too).
    pub fn short(&self) -> Option<u16> {
        match *self {
            Uuid::U16(v) => Some(v),
            Uuid::U128(b) if b[..12] == BASE_HEAD && b[14..] == [0, 0] => Some(u16::from_le_bytes([b[12], b[13]])),
            Uuid::U128(_) => None,
        }
    }

    pub fn is(&self, v: u16) -> bool {
        self.short() == Some(v)
    }
}

/// What a client asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    ExchangeMtu(u16),
    FindInformation { start: u16, end: u16 },
    ReadByType { start: u16, end: u16, uuid: Uuid },
    ReadByGroupType { start: u16, end: u16, uuid: Uuid },
    Read(u16),
    ReadBlob { handle: u16, offset: u16 },
    Write { handle: u16, value: Vec<u8> },
    WriteCommand { handle: u16, value: Vec<u8> },
    /// The confirmation of an indication.
    Confirm,
}

impl Request {
    pub fn opcode(&self) -> u8 {
        match self {
            Request::ExchangeMtu(_) => op::MTU_REQ,
            Request::FindInformation { .. } => op::FIND_INFO_REQ,
            Request::ReadByType { .. } => op::READ_BY_TYPE_REQ,
            Request::ReadByGroupType { .. } => op::READ_BY_GROUP_REQ,
            Request::Read(_) => op::READ_REQ,
            Request::ReadBlob { .. } => op::READ_BLOB_REQ,
            Request::Write { .. } => op::WRITE_REQ,
            Request::WriteCommand { .. } => op::WRITE_CMD,
            Request::Confirm => op::CONFIRM,
        }
    }

    /// Whether the device answers it (commands and confirmations get no answer).
    pub fn answered(&self) -> bool {
        !matches!(self, Request::WriteCommand { .. } | Request::Confirm)
    }

    /// The PDU. A value longer than the MTU allows is the caller's to cut ([`Request::fits`]).
    pub fn encode(&self) -> Vec<u8> {
        let mut v = vec![self.opcode()];
        match self {
            Request::ExchangeMtu(m) => v.extend_from_slice(&m.to_le_bytes()),
            Request::FindInformation { start, end } => {
                v.extend_from_slice(&start.to_le_bytes());
                v.extend_from_slice(&end.to_le_bytes());
            }
            Request::ReadByType { start, end, uuid } | Request::ReadByGroupType { start, end, uuid } => {
                v.extend_from_slice(&start.to_le_bytes());
                v.extend_from_slice(&end.to_le_bytes());
                uuid.write(&mut v);
            }
            Request::Read(h) => v.extend_from_slice(&h.to_le_bytes()),
            Request::ReadBlob { handle, offset } => {
                v.extend_from_slice(&handle.to_le_bytes());
                v.extend_from_slice(&offset.to_le_bytes());
            }
            Request::Write { handle, value } | Request::WriteCommand { handle, value } => {
                v.extend_from_slice(&handle.to_le_bytes());
                v.extend_from_slice(value);
            }
            Request::Confirm => {}
        }
        v
    }
}

/// What a device sends a client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pdu {
    Error { request: u8, handle: u16, code: u8 },
    Mtu(u16),
    /// Handles and their types (Find Information Response).
    Information(Vec<(u16, Uuid)>),
    /// Handles and values (Read By Type Response), every value the same length.
    ByType(Vec<(u16, Vec<u8>)>),
    /// Groups: start, end and value (Read By Group Type Response).
    ByGroup(Vec<(u16, u16, Vec<u8>)>),
    Read(Vec<u8>),
    ReadBlob(Vec<u8>),
    Written,
    Notify { handle: u16, value: Vec<u8> },
    Indicate { handle: u16, value: Vec<u8> },
    /// A request the device asks of this side, to be answered ([`answer_request`]).
    Request { opcode: u8, body: Vec<u8> },
    /// A command (bit 6): never answered.
    Command(u8),
    /// A reply or confirmation nothing here asked for (FIND_BY_TYPE_RSP, a newer ATT's PDUs).
    Unexpected(u8),
}

fn le16(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

/// Lists of fixed-length entries (each `len` bytes, at least `min`), refused when they do not
/// divide evenly.
fn entries(b: &[u8], min: usize) -> Result<(usize, &[u8]), Malformed> {
    let len = *b.first().ok_or(Malformed("ATT: list without its length"))? as usize;
    let rest = &b[1..];
    if len < min || rest.is_empty() || rest.len() % len != 0 {
        return Err(Malformed("ATT: list entries of a length that does not fit"));
    }
    Ok((len, rest))
}

pub fn decode(b: &[u8]) -> Result<Pdu, Malformed> {
    let o = *b.first().ok_or(Malformed("ATT: empty"))?;
    let p = &b[1..];
    let need = |n: usize| if p.len() < n { Err(Malformed("ATT: too short")) } else { Ok(()) };
    Ok(match o {
        op::ERROR_RSP => {
            need(4)?;
            Pdu::Error { request: p[0], handle: le16(p, 1), code: p[3] }
        }
        op::MTU_RSP => {
            need(2)?;
            Pdu::Mtu(le16(p, 0))
        }
        op::FIND_INFO_RSP => {
            need(1)?;
            let n = match p[0] {
                1 => 2,
                2 => 16,
                _ => return Err(Malformed("ATT: unknown information format")),
            };
            let rest = &p[1..];
            if rest.is_empty() || rest.len() % (2 + n) != 0 {
                return Err(Malformed("ATT: information entries do not fit"));
            }
            Pdu::Information(rest.chunks_exact(2 + n).map(|c| (le16(c, 0), Uuid::read(&c[2..]).unwrap_or(Uuid::U16(0)))).collect())
        }
        op::READ_BY_TYPE_RSP => {
            let (len, rest) = entries(p, 2)?;
            Pdu::ByType(rest.chunks_exact(len).map(|c| (le16(c, 0), c[2..].to_vec())).collect())
        }
        op::READ_BY_GROUP_RSP => {
            let (len, rest) = entries(p, 4)?;
            Pdu::ByGroup(rest.chunks_exact(len).map(|c| (le16(c, 0), le16(c, 2), c[4..].to_vec())).collect())
        }
        op::READ_RSP => Pdu::Read(p.to_vec()),
        op::READ_BLOB_RSP => Pdu::ReadBlob(p.to_vec()),
        op::WRITE_RSP => Pdu::Written,
        op::NOTIFY | op::INDICATE => {
            need(2)?;
            let (handle, value) = (le16(p, 0), p[2..].to_vec());
            if o == op::NOTIFY {
                Pdu::Notify { handle, value }
            } else {
                Pdu::Indicate { handle, value }
            }
        }
        o if o & op::COMMAND_FLAG != 0 => Pdu::Command(o),
        // requests have even opcodes (a confirmation is even too, and answers nothing); an odd
        // one this client does not know is a reply to nothing it asked
        o if o % 2 == 0 && o != op::CONFIRM => Pdu::Request { opcode: o, body: p.to_vec() },
        o => Pdu::Unexpected(o),
    })
}

/// An Error Response.
pub fn error(request: u8, handle: u16, code: u8) -> Vec<u8> {
    let mut v = vec![op::ERROR_RSP, request];
    v.extend_from_slice(&handle.to_le_bytes());
    v.push(code);
    v
}

/// The answer a client with no attributes gives a device's request: its MTU to an exchange,
/// "not found" to a search (with the handle searched from), "invalid handle" to a read or write
/// of a handle, "not supported" to anything else.
pub fn answer_request(opcode: u8, body: &[u8], mtu: u16) -> Vec<u8> {
    let handle = if body.len() >= 2 { le16(body, 0) } else { 0 };
    match opcode {
        op::MTU_REQ => {
            let mut v = vec![op::MTU_RSP];
            v.extend_from_slice(&mtu.to_le_bytes());
            v
        }
        op::FIND_INFO_REQ | op::FIND_BY_TYPE_REQ | op::READ_BY_TYPE_REQ | op::READ_BY_GROUP_REQ => error(opcode, handle, err::ATTRIBUTE_NOT_FOUND),
        op::READ_REQ | op::READ_BLOB_REQ | op::WRITE_REQ | op::PREP_WRITE_REQ => error(opcode, handle, err::INVALID_HANDLE),
        _ => error(opcode, 0, err::REQUEST_NOT_SUPPORTED),
    }
}

/// A primary service: its handles and type (Read By Group Type's value).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Service {
    pub start: u16,
    pub end: u16,
    pub uuid: Uuid,
}

/// A characteristic declaration's value: properties, value handle, type (Vol 3 Part G 3.3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Characteristic {
    pub decl: u16,
    pub props: u8,
    pub value: u16,
    pub uuid: Uuid,
}

impl Characteristic {
    pub fn parse(decl: u16, v: &[u8]) -> Option<Characteristic> {
        if v.len() != 5 && v.len() != 19 {
            return None;
        }
        Some(Characteristic { decl, props: v[0], value: le16(v, 1), uuid: Uuid::read(&v[3..])? })
    }
}

impl Service {
    pub fn parse(start: u16, end: u16, v: &[u8]) -> Option<Service> {
        Some(Service { start, end, uuid: Uuid::read(v)? })
    }
}
