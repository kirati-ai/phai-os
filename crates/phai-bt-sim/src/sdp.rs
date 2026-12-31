//! The remote's SDP server (Core Vol 3 Part B): data elements (3), ServiceSearchAttributeRequest
//! and its response with continuation (4.7), and the records a HID device has (HID Profile 1.1
//! 5.3, Device ID 1.3). Written apart from phai-bluetooth's client on purpose: the two meet only
//! on the wire, so a misreading in one is not copied into the other.

/// A data element (3.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum De {
    U8(u8),
    U16(u16),
    U32(u32),
    /// A UUID; 16 and 32-bit ones are written short, others as 128 bits.
    Uuid16(u16),
    Uuid128([u8; 16]),
    Text(Vec<u8>),
    Bool(bool),
    Seq(Vec<De>),
}

/// The Bluetooth Base UUID (Vol 3 Part B 2.5.1): 00000000-0000-1000-8000-00805F9B34FB.
const BASE: [u8; 16] = [0, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0x80, 0x5f, 0x9b, 0x34, 0xfb];

fn header(out: &mut Vec<u8>, kind: u8, len: usize, fixed: Option<u8>) {
    if let Some(size) = fixed {
        out.push(kind << 3 | size);
    } else if len <= 0xff {
        out.push(kind << 3 | 5);
        out.push(len as u8);
    } else if len <= 0xffff {
        out.push(kind << 3 | 6);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(kind << 3 | 7);
        out.extend_from_slice(&(len as u32).to_be_bytes());
    }
}

impl De {
    pub fn encode(&self, out: &mut Vec<u8>) {
        match self {
            De::U8(v) => {
                header(out, 1, 1, Some(0));
                out.push(*v);
            }
            De::U16(v) => {
                header(out, 1, 2, Some(1));
                out.extend_from_slice(&v.to_be_bytes());
            }
            De::U32(v) => {
                header(out, 1, 4, Some(2));
                out.extend_from_slice(&v.to_be_bytes());
            }
            De::Uuid16(v) => {
                header(out, 3, 2, Some(1));
                out.extend_from_slice(&v.to_be_bytes());
            }
            De::Uuid128(v) => {
                header(out, 3, 16, Some(4));
                out.extend_from_slice(v);
            }
            De::Text(t) => {
                header(out, 4, t.len(), None);
                out.extend_from_slice(t);
            }
            De::Bool(b) => {
                header(out, 5, 1, Some(0));
                out.push(u8::from(*b));
            }
            De::Seq(items) => {
                let mut inner = Vec::new();
                for i in items {
                    i.encode(&mut inner);
                }
                header(out, 6, inner.len(), None);
                out.extend_from_slice(&inner);
            }
        }
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut v = Vec::new();
        self.encode(&mut v);
        v
    }

    /// Every UUID in this element, as 128 bits.
    fn uuids(&self, out: &mut Vec<[u8; 16]>) {
        match self {
            De::Uuid16(v) => out.push(full_uuid(u32::from(*v))),
            De::Uuid128(v) => out.push(*v),
            De::Seq(items) => items.iter().for_each(|i| i.uuids(out)),
            _ => {}
        }
    }
}

pub fn full_uuid(short: u32) -> [u8; 16] {
    let mut u = BASE;
    u[..4].copy_from_slice(&short.to_be_bytes());
    u
}

/// What a request's data elements are read as: only what the requests carry (UUIDs, unsigned
/// integers, sequences).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// An unsigned integer and its size in bytes (an attribute id list tells a single id, 2
    /// bytes, from a range, 4 bytes, by the size alone: 4.7.1).
    Uint(u64, usize),
    Uuid([u8; 16]),
    Seq(Vec<Item>),
    Other,
}

/// Nesting deeper than this is refused (a request never needs more than 2).
const MAX_DEPTH: usize = 8;

/// One data element from the front of `b`: it and the bytes it took.
pub fn read(b: &[u8]) -> Option<(Item, usize)> {
    read_at(b, 0)
}

fn read_at(b: &[u8], depth: usize) -> Option<(Item, usize)> {
    if depth > MAX_DEPTH {
        return None;
    }
    let h = *b.first()?;
    let (kind, size) = (h >> 3, h & 7);
    let (len, start): (usize, usize) = match size {
        0..=4 if kind == 0 => (0, 1),
        0..=4 => (1usize << size, 1),
        5 => (*b.get(1)? as usize, 2),
        6 => (u16::from_be_bytes([*b.get(1)?, *b.get(2)?]) as usize, 3),
        _ => (u32::from_be_bytes([*b.get(1)?, *b.get(2)?, *b.get(3)?, *b.get(4)?]) as usize, 5),
    };
    let body = b.get(start..start.checked_add(len)?)?;
    let item = match kind {
        1 if len <= 8 => Item::Uint(body.iter().fold(0u64, |a, &x| a << 8 | u64::from(x)), len),
        3 => match len {
            2 => Item::Uuid(full_uuid(u32::from(u16::from_be_bytes([body[0], body[1]])))),
            4 => Item::Uuid(full_uuid(u32::from_be_bytes([body[0], body[1], body[2], body[3]]))),
            16 => Item::Uuid(body.try_into().ok()?),
            _ => return None,
        },
        6 | 7 => {
            let mut items = Vec::new();
            let mut at = 0;
            while at < body.len() {
                let (i, n) = read_at(&body[at..], depth + 1)?;
                items.push(i);
                at += n;
            }
            Item::Seq(items)
        }
        _ => Item::Other,
    };
    Some((item, start + len))
}

/// A service record: (attribute id, value), in ascending id order.
#[derive(Debug, Clone)]
pub struct Record(pub Vec<(u16, De)>);

impl Record {
    fn uuids(&self) -> Vec<[u8; 16]> {
        let mut v = Vec::new();
        for (_, d) in &self.0 {
            d.uuids(&mut v);
        }
        v
    }

    /// The attributes whose ids fall in `ranges`, as the attribute list (a sequence of id, value).
    fn list(&self, ranges: &[(u16, u16)]) -> De {
        let mut items = Vec::new();
        for (id, v) in &self.0 {
            if ranges.iter().any(|&(lo, hi)| (lo..=hi).contains(id)) {
                items.push(De::U16(*id));
                items.push(v.clone());
            }
        }
        De::Seq(items)
    }
}

/// What a HID device's records say (HID Profile 1.1 5.3.4, Device ID 1.3).
#[derive(Debug, Clone)]
pub struct HidInfo {
    pub name: String,
    pub subclass: u8,
    pub descriptor: Vec<u8>,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
    /// HIDReconnectInitiate: the device reconnects by itself.
    pub reconnect_initiate: bool,
    pub normally_connectable: bool,
}

pub const L2CAP_UUID: u16 = 0x0100;
pub const HIDP_UUID: u16 = 0x0011;
pub const HID_SERVICE: u16 = 0x1124;
pub const PNP_SERVICE: u16 = 0x1200;
pub const PUBLIC_BROWSE: u16 = 0x1002;

pub fn hid_records(h: &HidInfo) -> Vec<Record> {
    let proto = |psm: u16| De::Seq(vec![De::Seq(vec![De::Uuid16(L2CAP_UUID), De::U16(psm)]), De::Seq(vec![De::Uuid16(HIDP_UUID)])]);
    let hid = Record(vec![
        (0x0000, De::U32(0x0001_0000)),
        (0x0001, De::Seq(vec![De::Uuid16(HID_SERVICE)])),
        (0x0004, proto(0x0011)),
        (0x0005, De::Seq(vec![De::Uuid16(PUBLIC_BROWSE)])),
        // LanguageBaseAttributeIDList: English, UTF-8 (MIBenum 106), base 0x0100
        (0x0006, De::Seq(vec![De::U16(0x656e), De::U16(106), De::U16(0x0100)])),
        (0x0009, De::Seq(vec![De::Seq(vec![De::Uuid16(HID_SERVICE), De::U16(0x0101)])])),
        (0x000d, De::Seq(vec![proto(0x0013)])),
        (0x0100, De::Text(h.name.as_bytes().to_vec())),
        (0x0201, De::U16(0x0111)),
        (0x0202, De::U8(h.subclass)),
        (0x0203, De::U8(0)),
        (0x0204, De::Bool(true)),
        (0x0205, De::Bool(h.reconnect_initiate)),
        (0x0206, De::Seq(vec![De::Seq(vec![De::U8(0x22), De::Text(h.descriptor.clone())])])),
        (0x0207, De::Seq(vec![De::Seq(vec![De::U16(0x0409), De::U16(0x0100)])])),
        (0x0209, De::Bool(true)),
        (0x020a, De::Bool(true)),
        (0x020c, De::U16(0x0c80)),
        (0x020d, De::Bool(h.normally_connectable)),
        (0x020e, De::Bool(true)),
    ]);
    let pnp = Record(vec![
        (0x0000, De::U32(0x0001_0001)),
        (0x0001, De::Seq(vec![De::Uuid16(PNP_SERVICE)])),
        (0x0005, De::Seq(vec![De::Uuid16(PUBLIC_BROWSE)])),
        (0x0200, De::U16(0x0103)),
        (0x0201, De::U16(h.vendor)),
        (0x0202, De::U16(h.product)),
        (0x0203, De::U16(h.version)),
        (0x0204, De::Bool(true)),
        // VendorIDSource 2: the USB Implementer's Forum's ids
        (0x0205, De::U16(0x0002)),
    ]);
    vec![hid, pnp]
}

/// Audio Sink, Advanced Audio Distribution, AVDTP (Assigned Numbers; A2DP 1.3 5.3).
pub const AUDIO_SINK: u16 = 0x110b;
pub const A2DP_PROFILE: u16 = 0x110d;
pub const AVDTP_UUID: u16 = 0x0019;

/// A speaker's one record (A2DP 5.3, Table 5.2).
pub fn speaker_records(name: &str) -> Vec<Record> {
    vec![Record(vec![
        (0x0000, De::U32(0x0001_0000)),
        (0x0001, De::Seq(vec![De::Uuid16(AUDIO_SINK)])),
        (0x0004, De::Seq(vec![De::Seq(vec![De::Uuid16(L2CAP_UUID), De::U16(0x0019)]), De::Seq(vec![De::Uuid16(AVDTP_UUID), De::U16(0x0103)])])),
        (0x0005, De::Seq(vec![De::Uuid16(PUBLIC_BROWSE)])),
        (0x0009, De::Seq(vec![De::Seq(vec![De::Uuid16(A2DP_PROFILE), De::U16(0x0103)])])),
        (0x0100, De::Text(name.as_bytes().to_vec())),
        // SupportedFeatures: a speaker
        (0x0311, De::U16(0x0002)),
    ])]
}

/// PDU ids (4.2).
pub const ERROR_RSP: u8 = 0x01;
pub const SEARCH_ATTR_REQ: u8 = 0x06;
pub const SEARCH_ATTR_RSP: u8 = 0x07;

/// Error codes (4.4.1).
pub const ERR_INVALID_SYNTAX: u16 = 0x0003;
pub const ERR_INVALID_PDU_SIZE: u16 = 0x0004;
pub const ERR_INVALID_CONTINUATION: u16 = 0x0005;

fn pdu(id: u8, tid: u16, params: &[u8]) -> Vec<u8> {
    let mut v = vec![id];
    v.extend_from_slice(&tid.to_be_bytes());
    v.extend_from_slice(&(params.len() as u16).to_be_bytes());
    v.extend_from_slice(params);
    v
}

pub fn error(tid: u16, code: u16) -> Vec<u8> {
    pdu(ERROR_RSP, tid, &code.to_be_bytes())
}

/// The answer to one SDP PDU from the host. ServiceSearchAttribute is what a HID host asks;
/// anything else is answered with Invalid Request Syntax.
pub fn answer(records: &[Record], req: &[u8]) -> Vec<u8> {
    if req.len() < 5 {
        return error(0, ERR_INVALID_PDU_SIZE);
    }
    let tid = u16::from_be_bytes([req[1], req[2]]);
    let plen = u16::from_be_bytes([req[3], req[4]]) as usize;
    let Some(p) = req.get(5..5 + plen) else { return error(tid, ERR_INVALID_PDU_SIZE) };
    if req[0] != SEARCH_ATTR_REQ {
        return error(tid, ERR_INVALID_SYNTAX);
    }
    match search_attr(records, p) {
        Ok(params) => pdu(SEARCH_ATTR_RSP, tid, &params),
        Err(code) => error(tid, code),
    }
}

fn search_attr(records: &[Record], p: &[u8]) -> Result<Vec<u8>, u16> {
    let (pattern, n) = read(p).ok_or(ERR_INVALID_SYNTAX)?;
    let Item::Seq(pattern) = pattern else { return Err(ERR_INVALID_SYNTAX) };
    let want: Vec<[u8; 16]> = pattern.iter().filter_map(|i| if let Item::Uuid(u) = i { Some(*u) } else { None }).collect();
    if want.is_empty() || want.len() != pattern.len() || want.len() > 12 {
        return Err(ERR_INVALID_SYNTAX);
    }
    let rest = &p[n..];
    if rest.len() < 2 {
        return Err(ERR_INVALID_SYNTAX);
    }
    let max = u16::from_be_bytes([rest[0], rest[1]]) as usize;
    if max < 7 {
        return Err(ERR_INVALID_SYNTAX);
    }
    let (ids, n2) = read(&rest[2..]).ok_or(ERR_INVALID_SYNTAX)?;
    let Item::Seq(ids) = ids else { return Err(ERR_INVALID_SYNTAX) };
    let mut ranges = Vec::new();
    for i in ids {
        match i {
            Item::Uint(v, 2) => ranges.push((v as u16, v as u16)),
            Item::Uint(v, 4) => ranges.push(((v >> 16) as u16, v as u16)),
            _ => return Err(ERR_INVALID_SYNTAX),
        }
    }
    let cont = &rest[2 + n2..];
    let offset = match cont {
        [0] => 0,
        [2, lo, hi] => u16::from_le_bytes([*lo, *hi]) as usize,
        _ => return Err(ERR_INVALID_CONTINUATION),
    };
    let lists: Vec<De> = records.iter().filter(|r| {
        let have = r.uuids();
        want.iter().all(|w| have.contains(w))
    }).map(|r| r.list(&ranges)).filter(|l| !matches!(l, De::Seq(v) if v.is_empty())).collect();
    let all = De::Seq(lists).bytes();
    if offset > all.len() {
        return Err(ERR_INVALID_CONTINUATION);
    }
    let end = (offset + max).min(all.len());
    let part = &all[offset..end];
    let mut out = Vec::new();
    out.extend_from_slice(&(part.len() as u16).to_be_bytes());
    out.extend_from_slice(part);
    if end < all.len() {
        out.push(2);
        out.extend_from_slice(&(end as u16).to_le_bytes());
    } else {
        out.push(0);
    }
    Ok(out)
}
