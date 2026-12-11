//! The LE mouse's ATT server (Core Vol 3 Part F 3.4) and its GATT database (Vol 3 Part G 3):
//! GAP, Device Information (PnP ID), Battery and HID over GATT (HOGP 1.0, HIDS 1.0) with a
//! Report Map, one Input Report with its Report Reference, Protocol Mode and HID Control Point.

/// ATT opcodes (3.4.8).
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
    pub const READ_REQ: u8 = 0x0a;
    pub const READ_RSP: u8 = 0x0b;
    pub const READ_BLOB_REQ: u8 = 0x0c;
    pub const READ_BLOB_RSP: u8 = 0x0d;
    pub const READ_BY_GROUP_REQ: u8 = 0x10;
    pub const READ_BY_GROUP_RSP: u8 = 0x11;
    pub const WRITE_REQ: u8 = 0x12;
    pub const WRITE_RSP: u8 = 0x13;
    pub const NOTIFY: u8 = 0x1b;
    pub const INDICATE: u8 = 0x1d;
    pub const CONFIRM: u8 = 0x1e;
    pub const WRITE_CMD: u8 = 0x52;
}

/// Error codes (3.4.1.1).
pub mod err {
    pub const INVALID_HANDLE: u8 = 0x01;
    pub const READ_NOT_PERMITTED: u8 = 0x02;
    pub const WRITE_NOT_PERMITTED: u8 = 0x03;
    pub const INVALID_PDU: u8 = 0x04;
    pub const INSUFFICIENT_AUTHENTICATION: u8 = 0x05;
    pub const REQUEST_NOT_SUPPORTED: u8 = 0x06;
    pub const INVALID_OFFSET: u8 = 0x07;
    pub const ATTRIBUTE_NOT_FOUND: u8 = 0x0a;
    pub const ATTRIBUTE_NOT_LONG: u8 = 0x0b;
    pub const INVALID_LENGTH: u8 = 0x0d;
    pub const UNSUPPORTED_GROUP_TYPE: u8 = 0x10;
    pub const INSUFFICIENT_ENCRYPTION: u8 = 0x0f;
}

pub const PRIMARY: u16 = 0x2800;
pub const CHARACTERISTIC: u16 = 0x2803;
pub const CCCD: u16 = 0x2902;
pub const REPORT_REFERENCE: u16 = 0x2908;

/// The ATT_MTU this server takes (the default, 3.2.8), so the Report Map needs Read Blob.
pub const SERVER_MTU: u16 = 23;

#[derive(Debug, Clone)]
pub struct Attr {
    pub handle: u16,
    pub kind: u16,
    pub value: Vec<u8>,
    /// Readable or writable only on an encrypted link.
    pub secure: bool,
    pub writable: bool,
}

pub struct Db {
    pub attrs: Vec<Attr>,
    /// The handle of the Input Report's value, its CCCD, and Battery Level's.
    pub report: u16,
    pub report_cccd: u16,
    pub battery: u16,
    pub battery_cccd: u16,
}

/// Characteristic properties (Vol 3 Part G 3.3.1.1).
const READ: u8 = 0x02;
const WRITE_NO_RSP: u8 = 0x04;
const WRITE: u8 = 0x08;
const NOTIFY: u8 = 0x10;

struct Builder {
    attrs: Vec<Attr>,
}

impl Builder {
    fn next(&self) -> u16 {
        self.attrs.len() as u16 + 1
    }
    fn add(&mut self, kind: u16, value: Vec<u8>, secure: bool, writable: bool) -> u16 {
        let handle = self.next();
        self.attrs.push(Attr { handle, kind, value, secure, writable });
        handle
    }
    fn service(&mut self, uuid: u16) {
        self.add(PRIMARY, uuid.to_le_bytes().to_vec(), false, false);
    }
    /// A characteristic's declaration and value; the value's handle.
    fn chr(&mut self, uuid: u16, props: u8, value: Vec<u8>, secure: bool) -> u16 {
        let vh = self.next() + 1;
        let mut decl = vec![props];
        decl.extend_from_slice(&vh.to_le_bytes());
        decl.extend_from_slice(&uuid.to_le_bytes());
        self.add(CHARACTERISTIC, decl, false, false);
        self.add(uuid, value, secure, props & (WRITE | WRITE_NO_RSP) != 0)
    }
}

impl Db {
    pub fn mouse(name: &str, report_map: &[u8], pnp: (u16, u16, u16), battery: u8) -> Db {
        let mut b = Builder { attrs: Vec::new() };
        b.service(0x1800);
        b.chr(0x2a00, READ, name.as_bytes().to_vec(), false);
        b.chr(0x2a01, READ, 0x03c2u16.to_le_bytes().to_vec(), false);
        b.service(0x180a);
        let mut p = vec![0x02];
        p.extend_from_slice(&pnp.0.to_le_bytes());
        p.extend_from_slice(&pnp.1.to_le_bytes());
        p.extend_from_slice(&pnp.2.to_le_bytes());
        b.chr(0x2a50, READ, p, false);
        b.service(0x180f);
        let battery_h = b.chr(0x2a19, READ | NOTIFY, vec![battery], false);
        let battery_cccd = b.add(CCCD, vec![0, 0], false, true);
        b.service(0x1812);
        // HID Information: bcdHID 1.11, no country, normally connectable (HIDS 3.4)
        b.chr(0x2a4a, READ, vec![0x11, 0x01, 0x00, 0x02], true);
        b.chr(0x2a4b, READ, report_map.to_vec(), true);
        b.chr(0x2a4e, READ | WRITE_NO_RSP, vec![0x01], true);
        let report = b.chr(0x2a4d, READ | NOTIFY, vec![0, 0, 0, 0], true);
        let report_cccd = b.add(CCCD, vec![0, 0], true, true);
        // Report Reference: report id 0, Input (HIDS 3.6.2)
        b.add(REPORT_REFERENCE, vec![0x00, 0x01], true, false);
        b.chr(0x2a4c, WRITE_NO_RSP, vec![0], true);
        Db { attrs: b.attrs, report, report_cccd, battery: battery_h, battery_cccd }
    }

    fn get(&self, h: u16) -> Option<&Attr> {
        self.attrs.get((h as usize).checked_sub(1)?)
    }

    /// The last handle of the service that starts at `h`.
    fn group_end(&self, h: u16) -> u16 {
        self.attrs.iter().find(|a| a.handle > h && a.kind == PRIMARY).map(|a| a.handle - 1).unwrap_or(self.attrs.len() as u16)
    }

    pub fn notifying(&self, cccd: u16) -> bool {
        self.get(cccd).is_some_and(|a| a.value.first().is_some_and(|v| v & 1 != 0))
    }
}

fn error(req: u8, handle: u16, code: u8) -> Vec<u8> {
    let mut v = vec![op::ERROR_RSP, req];
    v.extend_from_slice(&handle.to_le_bytes());
    v.push(code);
    v
}

fn uuid16(b: &[u8]) -> Option<u16> {
    // 16-bit, or 128-bit on the Base UUID (Vol 3 Part B 2.5.1), as ATT carries them (little endian)
    match b.len() {
        2 => Some(u16::from_le_bytes([b[0], b[1]])),
        16 => {
            const BASE_LE: [u8; 12] = [0xfb, 0x34, 0x9b, 0x5f, 0x80, 0, 0, 0x80, 0, 0x10, 0, 0];
            (b[..12] == BASE_LE && b[14] == 0 && b[15] == 0).then(|| u16::from_le_bytes([b[12], b[13]]))
        }
        _ => None,
    }
}

/// The server: the database and what this link agreed.
pub struct Server {
    pub db: Db,
    pub mtu: u16,
}

impl Server {
    pub fn new(db: Db) -> Server {
        Server { db, mtu: 23 }
    }

    fn denied(&self, a: &Attr, encrypted: bool, paired: bool) -> Option<u8> {
        if a.secure && !encrypted {
            Some(if paired { err::INSUFFICIENT_ENCRYPTION } else { err::INSUFFICIENT_AUTHENTICATION })
        } else {
            None
        }
    }

    /// One PDU from the client; the answer, if any (commands and notifications get none).
    pub fn request(&mut self, p: &[u8], encrypted: bool, paired: bool) -> Option<Vec<u8>> {
        let (&code, d) = p.split_first()?;
        let le = |at: usize| d.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
        let max = self.mtu as usize;
        let range = || -> Result<(u16, u16), Vec<u8>> {
            let (Some(s), Some(e)) = (le(0), le(2)) else { return Err(error(code, 0, err::INVALID_PDU)) };
            if s == 0 || s > e {
                return Err(error(code, s, err::INVALID_HANDLE));
            }
            Ok((s, e))
        };
        Some(match code {
            op::MTU_REQ => {
                let Some(client) = le(0) else { return Some(error(code, 0, err::INVALID_PDU)) };
                self.mtu = client.clamp(23, SERVER_MTU.max(23));
                let mut v = vec![op::MTU_RSP];
                v.extend_from_slice(&SERVER_MTU.to_le_bytes());
                v
            }
            op::FIND_INFO_REQ => {
                let (s, e) = match range() {
                    Ok(r) => r,
                    Err(v) => return Some(v),
                };
                let mut v = vec![op::FIND_INFO_RSP, 1];
                for a in self.db.attrs.iter().filter(|a| a.handle >= s && a.handle <= e) {
                    if v.len() + 4 > max {
                        break;
                    }
                    v.extend_from_slice(&a.handle.to_le_bytes());
                    v.extend_from_slice(&a.kind.to_le_bytes());
                }
                if v.len() == 2 {
                    return Some(error(code, s, err::ATTRIBUTE_NOT_FOUND));
                }
                v
            }
            op::FIND_BY_TYPE_REQ => {
                let (s, e) = match range() {
                    Ok(r) => r,
                    Err(v) => return Some(v),
                };
                let Some(kind) = le(4) else { return Some(error(code, 0, err::INVALID_PDU)) };
                let want = &d[6..];
                let mut v = vec![op::FIND_BY_TYPE_RSP];
                for a in self.db.attrs.iter().filter(|a| a.handle >= s && a.handle <= e && a.kind == kind && a.value == want) {
                    if v.len() + 4 > max {
                        break;
                    }
                    let end = if kind == PRIMARY { self.db.group_end(a.handle) } else { a.handle };
                    v.extend_from_slice(&a.handle.to_le_bytes());
                    v.extend_from_slice(&end.to_le_bytes());
                }
                if v.len() == 1 {
                    return Some(error(code, s, err::ATTRIBUTE_NOT_FOUND));
                }
                v
            }
            op::READ_BY_GROUP_REQ => {
                let (s, e) = match range() {
                    Ok(r) => r,
                    Err(v) => return Some(v),
                };
                if uuid16(&d[4..]) != Some(PRIMARY) {
                    return Some(error(code, s, err::UNSUPPORTED_GROUP_TYPE));
                }
                let mut v = vec![op::READ_BY_GROUP_RSP, 0];
                let mut each = 0usize;
                for a in self.db.attrs.iter().filter(|a| a.handle >= s && a.handle <= e && a.kind == PRIMARY) {
                    let n = 4 + a.value.len();
                    if each != 0 && n != each || v.len() + n > max {
                        break;
                    }
                    each = n;
                    v.extend_from_slice(&a.handle.to_le_bytes());
                    v.extend_from_slice(&self.db.group_end(a.handle).to_le_bytes());
                    v.extend_from_slice(&a.value);
                }
                if each == 0 {
                    return Some(error(code, s, err::ATTRIBUTE_NOT_FOUND));
                }
                v[1] = each as u8;
                v
            }
            op::READ_BY_TYPE_REQ => {
                let (s, e) = match range() {
                    Ok(r) => r,
                    Err(v) => return Some(v),
                };
                let Some(kind) = uuid16(&d[4..]) else { return Some(error(code, s, err::ATTRIBUTE_NOT_FOUND)) };
                let mut v = vec![op::READ_BY_TYPE_RSP, 0];
                let mut each = 0usize;
                for a in self.db.attrs.iter().filter(|a| a.handle >= s && a.handle <= e && a.kind == kind) {
                    if let Some(c) = self.denied(a, encrypted, paired) {
                        if each == 0 {
                            return Some(error(code, a.handle, c));
                        }
                        break;
                    }
                    let value = &a.value[..a.value.len().min(max - 4).min(253)];
                    let n = 2 + value.len();
                    if each != 0 && n != each || v.len() + n > max {
                        break;
                    }
                    each = n;
                    v.extend_from_slice(&a.handle.to_le_bytes());
                    v.extend_from_slice(value);
                }
                if each == 0 {
                    return Some(error(code, s, err::ATTRIBUTE_NOT_FOUND));
                }
                v[1] = each as u8;
                v
            }
            op::READ_REQ | op::READ_BLOB_REQ => {
                let Some(h) = le(0) else { return Some(error(code, 0, err::INVALID_PDU)) };
                let offset = if code == op::READ_BLOB_REQ { le(2).unwrap_or(0) as usize } else { 0 };
                let Some(a) = self.db.get(h) else { return Some(error(code, h, err::INVALID_HANDLE)) };
                if let Some(c) = self.denied(a, encrypted, paired) {
                    return Some(error(code, h, c));
                }
                if offset > a.value.len() {
                    return Some(error(code, h, err::INVALID_OFFSET));
                }
                let mut v = vec![if code == op::READ_REQ { op::READ_RSP } else { op::READ_BLOB_RSP }];
                let end = a.value.len().min(offset + max - 1);
                v.extend_from_slice(&a.value[offset..end]);
                v
            }
            op::WRITE_REQ | op::WRITE_CMD => {
                let reply = code == op::WRITE_REQ;
                let Some(h) = le(0) else { return reply.then(|| error(code, 0, err::INVALID_PDU)) };
                let denied = match self.db.get(h) {
                    None => Some(err::INVALID_HANDLE),
                    Some(a) if !a.writable => Some(err::WRITE_NOT_PERMITTED),
                    Some(a) => self.denied(a, encrypted, paired),
                };
                if let Some(c) = denied {
                    return reply.then(|| error(code, h, c));
                }
                let value = d[2..].to_vec();
                let a = &mut self.db.attrs[h as usize - 1];
                if a.kind == CCCD && value.len() != 2 {
                    return reply.then(|| error(code, h, err::INVALID_LENGTH));
                }
                a.value = value;
                return reply.then(|| vec![op::WRITE_RSP]);
            }
            op::CONFIRM | op::NOTIFY | op::INDICATE | op::ERROR_RSP => return None,
            // commands (bit 6) get no answer, unknown requests are refused (3.4.9)
            c if c & 0x40 != 0 => return None,
            _ => error(code, 0, err::REQUEST_NOT_SUPPORTED),
        })
    }

    /// A Handle Value Notification of `h`, if its client asked for them.
    pub fn notify(&mut self, h: u16, cccd: u16, value: &[u8]) -> Option<Vec<u8>> {
        if let Some(a) = self.db.attrs.get_mut(h as usize - 1) {
            a.value = value.to_vec();
        }
        if !self.db.notifying(cccd) {
            return None;
        }
        let mut v = vec![op::NOTIFY];
        v.extend_from_slice(&h.to_le_bytes());
        v.extend_from_slice(&value[..value.len().min(self.mtu as usize - 3)]);
        Some(v)
    }
}
