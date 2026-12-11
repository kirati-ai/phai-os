//! The Service Discovery Protocol's client side, as much as a HID host needs (Bluetooth Core
//! Specification Vol 3 Part B): data elements (3, "Data Representation") both ways, the
//! ServiceSearchAttribute transaction (4.7) with its continuation state (4.3), and the HID
//! service record's attributes (HID Profile 1.1, 5.3 "Service Discovery Protocol") and the
//! Device ID record's (Device ID Profile 1.3, 5). SDP is big-endian throughout, unlike HCI and
//! mgmt. Over an L2CAP channel on PSM 1, one PDU per packet.

use crate::mgmt::Malformed;

/// SDP's L2CAP PSM.
pub const PSM: u16 = 0x0001;

/// PDU IDs (Vol 3 Part B 4.2).
pub mod pdu {
    pub const ERROR_RSP: u8 = 0x01;
    pub const SERVICE_SEARCH_ATTR_REQ: u8 = 0x06;
    pub const SERVICE_SEARCH_ATTR_RSP: u8 = 0x07;
}

/// Service class UUIDs (Assigned Numbers, "Service Class and Profile UUIDs").
pub const HID_SERVICE: u16 = 0x1124;
pub const PNP_INFORMATION: u16 = 0x1200;

/// Attribute IDs: universal ones (Assigned Numbers, "SDP"), the HID record's (HID Profile 1.1
/// table 5.3) and the Device ID record's (DI Profile 1.3 table 5.1).
pub mod attr {
    pub const SERVICE_CLASS_ID_LIST: u16 = 0x0001;
    /// ServiceName at the primary language base (0x0100 + 0x0000).
    pub const SERVICE_NAME: u16 = 0x0100;
    pub const HID_PARSER_VERSION: u16 = 0x0201;
    pub const HID_DEVICE_SUBCLASS: u16 = 0x0202;
    pub const HID_COUNTRY_CODE: u16 = 0x0203;
    pub const HID_VIRTUAL_CABLE: u16 = 0x0204;
    pub const HID_RECONNECT_INITIATE: u16 = 0x0205;
    pub const HID_DESCRIPTOR_LIST: u16 = 0x0206;
    pub const HID_NORMALLY_CONNECTABLE: u16 = 0x020D;
    pub const HID_BOOT_DEVICE: u16 = 0x020E;
    pub const PNP_VENDOR_ID: u16 = 0x0201;
    pub const PNP_PRODUCT_ID: u16 = 0x0202;
    pub const PNP_VERSION: u16 = 0x0203;
    pub const PNP_VENDOR_ID_SOURCE: u16 = 0x0205;
}

/// The HID class descriptor type of a report descriptor (HID 1.11, 7.1: 0x22).
pub const REPORT_DESCRIPTOR: u8 = 0x22;
/// The largest report descriptor the kernel takes (HID_MAX_DESCRIPTOR_SIZE).
pub const MAX_DESCRIPTOR: usize = 4096;
/// How deep sequences may nest before a reply is refused (a HID record needs 3).
pub const MAX_DEPTH: usize = 16;
/// The most attribute bytes one query gathers over its continuations.
pub const MAX_BYTES: usize = 64 * 1024;
/// The most requests one query sends (continuations included).
pub const MAX_ROUNDS: u32 = 64;
/// MaximumAttributeByteCount asked for: fits a reply in L2CAP's default MTU of 672 with the
/// header (5), the count (2) and the longest continuation state (17).
pub const MAX_ATTR_BYTES: u16 = 640;

/// A UUID as SDP writes it: 2, 4 or 16 bytes, big-endian.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Uuid {
    U16(u16),
    U32(u32),
    U128([u8; 16]),
}

/// The Bluetooth Base UUID, 00000000-0000-1000-8000-00805F9B34FB, its last 12 bytes.
const BASE_TAIL: [u8; 12] = [0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0x80, 0x5F, 0x9B, 0x34, 0xFB];

impl Uuid {
    /// Its 16 or 32-bit short form when it is one (a 128-bit UUID on the Base UUID too).
    pub fn short(&self) -> Option<u32> {
        match *self {
            Uuid::U16(v) => Some(v as u32),
            Uuid::U32(v) => Some(v),
            Uuid::U128(b) if b[4..] == BASE_TAIL => Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]])),
            Uuid::U128(_) => None,
        }
    }
}

/// A data element (Vol 3 Part B 3.2): its type and value; integers keep their size in bytes.
#[derive(Debug, Clone, PartialEq)]
pub enum Element {
    Nil,
    Uint(u128, u8),
    Int(i128, u8),
    Uuid(Uuid),
    Text(Vec<u8>),
    Bool(bool),
    Seq(Vec<Element>),
    Alt(Vec<Element>),
    Url(Vec<u8>),
}

impl Element {
    pub fn uint(&self) -> Option<u128> {
        match self {
            Element::Uint(v, _) => Some(*v),
            _ => None,
        }
    }

    pub fn bool(&self) -> Option<bool> {
        match self {
            Element::Bool(b) => Some(*b),
            // some devices write booleans as uint8
            Element::Uint(v, 1) => Some(*v != 0),
            _ => None,
        }
    }

    pub fn items(&self) -> Option<&[Element]> {
        match self {
            Element::Seq(v) | Element::Alt(v) => Some(v),
            _ => None,
        }
    }
}

fn be(b: &[u8]) -> u128 {
    b.iter().fold(0u128, |a, &x| (a << 8) | x as u128)
}

/// One element read from the front of `b`, and how many bytes it took. Sizes that do not fit
/// the type, lengths past the end, unknown types and nesting past MAX_DEPTH are refused.
pub fn decode(b: &[u8]) -> Result<(Element, usize), Malformed> {
    decode_at(b, 0)
}

fn decode_at(b: &[u8], depth: usize) -> Result<(Element, usize), Malformed> {
    if depth > MAX_DEPTH {
        return Err(Malformed("SDP: sequences nested too deep"));
    }
    let h = *b.first().ok_or(Malformed("SDP: element missing"))?;
    let (t, s) = (h >> 3, h & 7);
    let (len, hdr): (usize, usize) = match s {
        0 if t == 0 => (0, 1),
        0..=4 => (1usize << s, 1),
        5 => (*b.get(1).ok_or(Malformed("SDP: length missing"))? as usize, 2),
        6 => {
            let l = b.get(1..3).ok_or(Malformed("SDP: length missing"))?;
            (u16::from_be_bytes([l[0], l[1]]) as usize, 3)
        }
        _ => {
            let l = b.get(1..5).ok_or(Malformed("SDP: length missing"))?;
            (u32::from_be_bytes([l[0], l[1], l[2], l[3]]) as usize, 5)
        }
    };
    let d = b.get(hdr..hdr.checked_add(len).ok_or(Malformed("SDP: length overflows"))?).ok_or(Malformed("SDP: element longer than its data"))?;
    let fixed = s <= 4;
    let e = match t {
        0 if s == 0 => Element::Nil,
        1 if fixed => Element::Uint(be(d), len as u8),
        2 if fixed => {
            let shift = 128 - 8 * len as u32;
            Element::Int(((be(d) << shift) as i128) >> shift, len as u8)
        }
        3 if fixed => match len {
            2 => Element::Uuid(Uuid::U16(be(d) as u16)),
            4 => Element::Uuid(Uuid::U32(be(d) as u32)),
            16 => Element::Uuid(Uuid::U128(d.try_into().map_err(|_| Malformed("SDP: UUID"))?)),
            _ => return Err(Malformed("SDP: a UUID is 2, 4 or 16 bytes")),
        },
        4 if !fixed => Element::Text(d.to_vec()),
        5 if s == 0 => Element::Bool(d[0] != 0),
        6 | 7 if !fixed => {
            let mut v = vec![];
            let mut i = 0;
            while i < d.len() {
                let (e, n) = decode_at(&d[i..], depth + 1)?;
                v.push(e);
                i += n;
            }
            if t == 6 {
                Element::Seq(v)
            } else {
                Element::Alt(v)
            }
        }
        8 if !fixed => Element::Url(d.to_vec()),
        _ => return Err(Malformed("SDP: unknown type or a size it cannot have")),
    };
    Ok((e, hdr + len))
}

fn header(out: &mut Vec<u8>, t: u8, len: usize) {
    if len < 0x100 {
        out.extend_from_slice(&[t << 3 | 5, len as u8]);
    } else if len < 0x10000 {
        out.push(t << 3 | 6);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(t << 3 | 7);
        out.extend_from_slice(&(len as u32).to_be_bytes());
    }
}

fn size_index(n: u8) -> u8 {
    match n {
        1 => 0,
        2 => 1,
        4 => 2,
        8 => 3,
        _ => 4,
    }
}

/// An element written: integers at their own size, strings and sequences with the shortest
/// length field that holds them.
pub fn encode(e: &Element, out: &mut Vec<u8>) {
    match e {
        Element::Nil => out.push(0),
        Element::Uint(..) | Element::Int(..) => {
            let (t, raw, n) = match e {
                Element::Int(i, n) => (2u8, *i as u128, *n),
                Element::Uint(v, n) => (1u8, *v, *n),
                _ => unreachable!(),
            };
            let n = match n {
                1 | 2 | 4 | 8 | 16 => n,
                _ => 16,
            };
            out.push(t << 3 | size_index(n));
            out.extend_from_slice(&raw.to_be_bytes()[16 - n as usize..]);
        }
        Element::Uuid(u) => match u {
            Uuid::U16(v) => {
                out.push(3 << 3 | 1);
                out.extend_from_slice(&v.to_be_bytes());
            }
            Uuid::U32(v) => {
                out.push(3 << 3 | 2);
                out.extend_from_slice(&v.to_be_bytes());
            }
            Uuid::U128(b) => {
                out.push(3 << 3 | 4);
                out.extend_from_slice(b);
            }
        },
        Element::Text(b) | Element::Url(b) => {
            header(out, if matches!(e, Element::Text(_)) { 4 } else { 8 }, b.len());
            out.extend_from_slice(b);
        }
        Element::Bool(b) => out.extend_from_slice(&[5 << 3, *b as u8]),
        Element::Seq(v) | Element::Alt(v) => {
            let mut inner = vec![];
            v.iter().for_each(|x| encode(x, &mut inner));
            header(out, if matches!(e, Element::Seq(_)) { 6 } else { 7 }, inner.len());
            out.extend_from_slice(&inner);
        }
    }
}

/// A ServiceSearchAttributeRequest PDU (Vol 3 Part B 4.7.1): the services to look for, the
/// most attribute bytes per reply, the attribute ranges (a single ID as uint16, a range as
/// uint32 low<<16|high), and the continuation state of the last reply (empty at first).
pub fn search_attr_request(tid: u16, services: &[Uuid], max: u16, ranges: &[(u16, u16)], cont: &[u8]) -> Vec<u8> {
    let mut p = vec![];
    encode(&Element::Seq(services.iter().map(|u| Element::Uuid(*u)).collect()), &mut p);
    p.extend_from_slice(&max.to_be_bytes());
    let ids = ranges.iter().map(|&(lo, hi)| if lo == hi { Element::Uint(lo as u128, 2) } else { Element::Uint(((lo as u128) << 16) | hi as u128, 4) }).collect();
    encode(&Element::Seq(ids), &mut p);
    let cont = &cont[..cont.len().min(16)];
    p.push(cont.len() as u8);
    p.extend_from_slice(cont);
    let mut v = vec![pdu::SERVICE_SEARCH_ATTR_REQ];
    v.extend_from_slice(&tid.to_be_bytes());
    v.extend_from_slice(&(p.len() as u16).to_be_bytes());
    v.extend_from_slice(&p);
    v
}

/// A reply read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    /// A part of the attribute lists and the continuation state (empty: the last part).
    Attributes { tid: u16, bytes: Vec<u8>, cont: Vec<u8> },
    /// ErrorResponse's code (4.4.1: 1 bad version, 2 bad record handle, 3 bad syntax, 4 bad
    /// PDU size, 5 bad continuation state, 6 insufficient resources).
    Error { tid: u16, code: u16 },
}

pub fn parse_response(b: &[u8]) -> Result<Response, Malformed> {
    if b.len() < 5 {
        return Err(Malformed("SDP: shorter than a header"));
    }
    let tid = u16::from_be_bytes([b[1], b[2]]);
    let plen = u16::from_be_bytes([b[3], b[4]]) as usize;
    let p = &b[5..];
    if p.len() != plen {
        return Err(Malformed("SDP: length is not the packet's"));
    }
    match b[0] {
        pdu::ERROR_RSP => {
            if p.len() < 2 {
                return Err(Malformed("SDP: error code missing"));
            }
            Ok(Response::Error { tid, code: u16::from_be_bytes([p[0], p[1]]) })
        }
        pdu::SERVICE_SEARCH_ATTR_RSP => {
            if p.len() < 3 {
                return Err(Malformed("SDP: reply too short"));
            }
            let n = u16::from_be_bytes([p[0], p[1]]) as usize;
            let bytes = p.get(2..2 + n).ok_or(Malformed("SDP: attribute bytes past the end"))?.to_vec();
            let c = *p.get(2 + n).ok_or(Malformed("SDP: continuation state missing"))? as usize;
            if c > 16 {
                return Err(Malformed("SDP: continuation state longer than 16"));
            }
            let cont = p.get(3 + n..3 + n + c).ok_or(Malformed("SDP: continuation state past the end"))?.to_vec();
            if p.len() != 3 + n + c {
                return Err(Malformed("SDP: bytes after the continuation state"));
            }
            Ok(Response::Attributes { tid, bytes, cont })
        }
        _ => Err(Malformed("SDP: not a reply this client asked for")),
    }
}

/// One service record: its attributes by ID.
pub type Record = Vec<(u16, Element)>;

/// AttributeLists read: a sequence of records, each a sequence of ID and value.
pub fn records(b: &[u8]) -> Result<Vec<Record>, Malformed> {
    let (e, n) = decode(b)?;
    if n != b.len() {
        return Err(Malformed("SDP: bytes after the attribute lists"));
    }
    let lists = match e {
        Element::Seq(v) => v,
        _ => return Err(Malformed("SDP: attribute lists not a sequence")),
    };
    lists
        .into_iter()
        .map(|r| {
            let Element::Seq(items) = r else { return Err(Malformed("SDP: a record not a sequence")) };
            if items.len() % 2 != 0 {
                return Err(Malformed("SDP: an attribute without a value"));
            }
            let mut out = vec![];
            let mut it = items.into_iter();
            while let (Some(id), Some(v)) = (it.next(), it.next()) {
                match id {
                    Element::Uint(id, 2) => out.push((id as u16, v)),
                    _ => return Err(Malformed("SDP: an attribute ID not a uint16")),
                }
            }
            Ok(out)
        })
        .collect()
}

/// One ServiceSearchAttribute transaction, continuation included: [`Query::first`] gives the
/// first request, [`Query::answer`] each reply, until it says Done.
#[derive(Debug, Clone)]
pub struct Query {
    tid: u16,
    service: Uuid,
    ranges: Vec<(u16, u16)>,
    acc: Vec<u8>,
    rounds: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// The next request (a continuation).
    More(Vec<u8>),
    Done(Vec<Record>),
}

impl Query {
    pub fn new(tid: u16, service: u16, ranges: &[(u16, u16)]) -> Query {
        Query { tid, service: Uuid::U16(service), ranges: ranges.to_vec(), acc: vec![], rounds: 0 }
    }

    pub fn tid(&self) -> u16 {
        self.tid
    }

    fn request(&mut self, cont: &[u8]) -> Vec<u8> {
        self.rounds += 1;
        search_attr_request(self.tid, &[self.service], MAX_ATTR_BYTES, &self.ranges, cont)
    }

    pub fn first(&mut self) -> Vec<u8> {
        self.acc.clear();
        self.rounds = 0;
        self.request(&[])
    }

    /// A reply taken. Err: the device answered with an error, a reply that does not read, one
    /// for another transaction, or more than this client keeps.
    pub fn answer(&mut self, b: &[u8]) -> Result<Step, String> {
        match parse_response(b).map_err(|e| e.0.to_string())? {
            Response::Error { tid, .. } | Response::Attributes { tid, .. } if tid != self.tid => Err("SDP: a reply to another request".into()),
            Response::Error { code, .. } => Err(format!("SDP error 0x{code:04x}")),
            Response::Attributes { bytes, cont, .. } => {
                if self.acc.len() + bytes.len() > MAX_BYTES {
                    return Err("SDP: the record is larger than Phai keeps".into());
                }
                self.acc.extend_from_slice(&bytes);
                if cont.is_empty() {
                    let r = records(&self.acc).map_err(|e| e.0.to_string());
                    self.acc = vec![];
                    return r.map(Step::Done);
                }
                if self.rounds >= MAX_ROUNDS {
                    return Err("SDP: too many continuations".into());
                }
                self.tid = self.tid.wrapping_add(1);
                Ok(Step::More(self.request(&cont)))
            }
        }
    }
}

/// What the HID service record says (HID Profile 1.1 5.3).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HidRecord {
    /// The report descriptor (at most MAX_DESCRIPTOR bytes).
    pub descriptor: Vec<u8>,
    pub parser: u16,
    pub subclass: u8,
    pub country: u8,
    pub virtual_cable: bool,
    /// The device reconnects by itself; false: the host must page it.
    pub reconnect_initiate: bool,
    pub normally_connectable: bool,
    pub boot_device: bool,
    pub name: Option<String>,
}

/// The HID record out of the records found; Err when there is none or it has no report
/// descriptor (or one larger than the kernel takes).
pub fn hid_record(records: &[Record]) -> Result<HidRecord, &'static str> {
    let get = |r: &Record, id: u16| r.iter().find(|(i, _)| *i == id).map(|(_, v)| v.clone());
    for r in records {
        let Some(list) = get(r, attr::HID_DESCRIPTOR_LIST) else { continue };
        let mut descriptor = None;
        for d in list.items().unwrap_or(&[]) {
            if let Some([Element::Uint(t, _), Element::Text(data), ..]) = d.items() {
                if *t == REPORT_DESCRIPTOR as u128 {
                    descriptor = Some(data.clone());
                    break;
                }
            }
        }
        let Some(descriptor) = descriptor else { return Err("the HID record has no report descriptor") };
        if descriptor.is_empty() {
            return Err("the report descriptor is empty");
        }
        if descriptor.len() > MAX_DESCRIPTOR {
            return Err("the report descriptor is larger than the kernel takes (4096 bytes)");
        }
        let num = |id: u16| get(r, id).and_then(|e| e.uint());
        let flag = |id: u16| get(r, id).and_then(|e| e.bool());
        let name = get(r, attr::SERVICE_NAME).and_then(|e| match e {
            Element::Text(t) => Some(crate::keys::clean_name(&String::from_utf8_lossy(&t))),
            _ => None,
        });
        return Ok(HidRecord {
            descriptor,
            parser: num(attr::HID_PARSER_VERSION).map_or(0x0111, |v| v as u16),
            subclass: num(attr::HID_DEVICE_SUBCLASS).map_or(0, |v| v as u8),
            country: num(attr::HID_COUNTRY_CODE).map_or(0, |v| v as u8),
            virtual_cable: flag(attr::HID_VIRTUAL_CABLE).unwrap_or(false),
            reconnect_initiate: flag(attr::HID_RECONNECT_INITIATE).unwrap_or(true),
            normally_connectable: flag(attr::HID_NORMALLY_CONNECTABLE).unwrap_or(false),
            boot_device: flag(attr::HID_BOOT_DEVICE).unwrap_or(false),
            name: name.filter(|n| !n.is_empty()),
        });
    }
    Err("the device has no HID service")
}

/// The Device ID record: who made it and which product (DI Profile 1.3 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pnp {
    /// 1: a Bluetooth SIG company ID, 2: a USB vendor ID.
    pub source: u16,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
}

pub fn pnp_record(records: &[Record]) -> Option<Pnp> {
    records.iter().find_map(|r| {
        let num = |id: u16| r.iter().find(|(i, _)| *i == id).and_then(|(_, v)| v.uint()).map(|v| v as u16);
        Some(Pnp { source: num(attr::PNP_VENDOR_ID_SOURCE).unwrap_or(0), vendor: num(attr::PNP_VENDOR_ID)?, product: num(attr::PNP_PRODUCT_ID)?, version: num(attr::PNP_VERSION).unwrap_or(0) })
    })
}

/// The attributes asked of the HID record and the Device ID record.
pub const HID_ATTRS: &[(u16, u16)] = &[(attr::SERVICE_NAME, attr::SERVICE_NAME), (attr::HID_PARSER_VERSION, attr::HID_BOOT_DEVICE)];
pub const PNP_ATTRS: &[(u16, u16)] = &[(attr::PNP_VENDOR_ID, attr::PNP_VENDOR_ID_SOURCE)];
