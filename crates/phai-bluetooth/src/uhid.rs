//! The kernel's HID devices made from userspace (/dev/uhid; the kernel's Documentation/hid/uhid.rst
//! and include/uapi/linux/uhid.h): each `struct uhid_event` written creates a device, feeds it an
//! input report or answers the kernel; each read is the kernel asking (start, open, an output
//! report such as a keyboard's lights, a GET_REPORT or SET_REPORT to answer). HID over GATT
//! has no kernel side, so Phai is the transport and this is how its reports reach the input
//! layer. The structs are packed, the numbers in the machine's order; laid out as bytes here so
//! they are checked, written by `link.rs`. Also the report descriptor's items walked (HID 1.11,
//! 6.2.2), to refuse one that does not read before the kernel is given it.

use crate::mgmt::Malformed;

/// The event types (enum uhid_event_type).
pub mod ev {
    pub const DESTROY: u32 = 1;
    pub const START: u32 = 2;
    pub const STOP: u32 = 3;
    pub const OPEN: u32 = 4;
    pub const CLOSE: u32 = 5;
    pub const OUTPUT: u32 = 6;
    pub const GET_REPORT: u32 = 9;
    pub const GET_REPORT_REPLY: u32 = 10;
    pub const CREATE2: u32 = 11;
    pub const INPUT2: u32 = 12;
    pub const SET_REPORT: u32 = 13;
    pub const SET_REPORT_REPLY: u32 = 14;
}

/// Report types (enum uhid_report_type).
pub const FEATURE_REPORT: u8 = 0;
pub const OUTPUT_REPORT: u8 = 1;
pub const INPUT_REPORT: u8 = 2;

/// UHID_START's dev_flags: the kernel numbers these reports (their first byte is the ID).
pub const NUMBERED_FEATURE: u64 = 1 << 0;
pub const NUMBERED_OUTPUT: u64 = 1 << 1;
pub const NUMBERED_INPUT: u64 = 1 << 2;

/// UHID_DATA_MAX and HID_MAX_DESCRIPTOR_SIZE.
pub const DATA_MAX: usize = 4096;
pub const DESCRIPTOR_MAX: usize = 4096;
/// BUS_BLUETOOTH (linux/input.h).
pub const BUS_BLUETOOTH: u16 = 0x05;
/// sizeof(struct uhid_event): the type and the largest member, uhid_create2_req (128 + 64 + 64
/// + 2 + 2 + 4 * 4 + 4096).
pub const EVENT_LEN: usize = 4 + CREATE2_LEN;
const CREATE2_LEN: usize = 128 + 64 + 64 + 2 + 2 + 16 + DESCRIPTOR_MAX;
/// Where uhid_create2_req's rd_data begins in the event.
const CREATE2_RD: usize = 4 + 128 + 64 + 64 + 2 + 2 + 16;

/// errno values a reply carries.
pub const EIO: u16 = 5;

fn fixed(out: &mut [u8], s: &str) {
    let mut end = s.len().min(out.len() - 1);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    out[..end].copy_from_slice(&s.as_bytes()[..end]);
}

/// What UHID_CREATE2 is given.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Create {
    pub name: String,
    /// The adapter's address, as the kernel's Bluetooth HID devices give it.
    pub phys: String,
    /// The device's address.
    pub uniq: String,
    pub vendor: u32,
    pub product: u32,
    pub version: u32,
    pub country: u32,
    pub descriptor: Vec<u8>,
}

impl Create {
    /// The event, up to the descriptor's last byte (the kernel reads no further and zeroes the
    /// rest). Err when the descriptor is empty or longer than the kernel takes.
    pub fn encode(&self) -> Result<Vec<u8>, Malformed> {
        if self.descriptor.is_empty() || self.descriptor.len() > DESCRIPTOR_MAX {
            return Err(Malformed("uhid: a report descriptor is 1 to 4096 bytes"));
        }
        let mut b = vec![0u8; CREATE2_RD + self.descriptor.len()];
        b[0..4].copy_from_slice(&ev::CREATE2.to_ne_bytes());
        fixed(&mut b[4..132], &self.name);
        fixed(&mut b[132..196], &self.phys);
        fixed(&mut b[196..260], &self.uniq);
        b[260..262].copy_from_slice(&(self.descriptor.len() as u16).to_ne_bytes());
        b[262..264].copy_from_slice(&BUS_BLUETOOTH.to_ne_bytes());
        b[264..268].copy_from_slice(&self.vendor.to_ne_bytes());
        b[268..272].copy_from_slice(&self.product.to_ne_bytes());
        b[272..276].copy_from_slice(&self.version.to_ne_bytes());
        b[276..280].copy_from_slice(&self.country.to_ne_bytes());
        b[CREATE2_RD..].copy_from_slice(&self.descriptor);
        Ok(b)
    }
}

/// UHID_INPUT2: one input report (cut to DATA_MAX).
pub fn input2(data: &[u8]) -> Vec<u8> {
    let n = data.len().min(DATA_MAX);
    let mut b = Vec::with_capacity(6 + n);
    b.extend_from_slice(&ev::INPUT2.to_ne_bytes());
    b.extend_from_slice(&(n as u16).to_ne_bytes());
    b.extend_from_slice(&data[..n]);
    b
}

pub fn destroy() -> Vec<u8> {
    ev::DESTROY.to_ne_bytes().to_vec()
}

/// UHID_GET_REPORT_REPLY: the request's id, an errno (0: fine) and the report.
pub fn get_report_reply(id: u32, err: u16, data: &[u8]) -> Vec<u8> {
    let n = if err == 0 { data.len().min(DATA_MAX) } else { 0 };
    let mut b = Vec::with_capacity(12 + n);
    b.extend_from_slice(&ev::GET_REPORT_REPLY.to_ne_bytes());
    b.extend_from_slice(&id.to_ne_bytes());
    b.extend_from_slice(&err.to_ne_bytes());
    b.extend_from_slice(&(n as u16).to_ne_bytes());
    b.extend_from_slice(&data[..n]);
    b
}

pub fn set_report_reply(id: u32, err: u16) -> Vec<u8> {
    let mut b = Vec::with_capacity(10);
    b.extend_from_slice(&ev::SET_REPORT_REPLY.to_ne_bytes());
    b.extend_from_slice(&id.to_ne_bytes());
    b.extend_from_slice(&err.to_ne_bytes());
    b
}

/// What the kernel asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Start { flags: u64 },
    Stop,
    Open,
    Close,
    /// An output report (a keyboard's lights); `rtype` OUTPUT_REPORT or FEATURE_REPORT.
    Output { data: Vec<u8>, rtype: u8 },
    GetReport { id: u32, rnum: u8, rtype: u8 },
    SetReport { id: u32, rnum: u8, rtype: u8, data: Vec<u8> },
    Other(u32),
}

fn ne32(b: &[u8], i: usize) -> u32 {
    u32::from_ne_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn ne16(b: &[u8], i: usize) -> u16 {
    u16::from_ne_bytes([b[i], b[i + 1]])
}

/// One event read. A size past DATA_MAX or past what was read is refused.
pub fn decode(b: &[u8]) -> Result<Event, Malformed> {
    if b.len() < 4 {
        return Err(Malformed("uhid: shorter than an event type"));
    }
    let need = |n: usize| if b.len() < n { Err(Malformed("uhid: event too short")) } else { Ok(()) };
    Ok(match ne32(b, 0) {
        ev::START => {
            need(12)?;
            Event::Start { flags: u64::from_ne_bytes(b[4..12].try_into().map_err(|_| Malformed("uhid: start"))?) }
        }
        ev::STOP => Event::Stop,
        ev::OPEN => Event::Open,
        ev::CLOSE => Event::Close,
        ev::OUTPUT => {
            // struct uhid_output_req { data[4096]; u16 size; u8 rtype; }
            need(4 + DATA_MAX + 3)?;
            let n = ne16(b, 4 + DATA_MAX) as usize;
            if n > DATA_MAX {
                return Err(Malformed("uhid: output larger than its data"));
            }
            Event::Output { data: b[4..4 + n].to_vec(), rtype: b[4 + DATA_MAX + 2] }
        }
        ev::GET_REPORT => {
            need(10)?;
            Event::GetReport { id: ne32(b, 4), rnum: b[8], rtype: b[9] }
        }
        ev::SET_REPORT => {
            // struct uhid_set_report_req { u32 id; u8 rnum; u8 rtype; u16 size; data[4096]; }
            need(12)?;
            let n = ne16(b, 10) as usize;
            if n > DATA_MAX || b.len() < 12 + n {
                return Err(Malformed("uhid: set report larger than its data"));
            }
            Event::SetReport { id: ne32(b, 4), rnum: b[8], rtype: b[9], data: b[12..12 + n].to_vec() }
        }
        t => Event::Other(t),
    })
}

/// What a report descriptor says that the transport needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Descriptor {
    /// It has Report ID items: every report starts with its ID.
    pub numbered: bool,
    pub items: usize,
}

/// A report descriptor's items walked (short items: a prefix byte with the data's size in its
/// low two bits, 0/1/2/4; long items: 0xFE, the size, the tag). Err when it is empty, longer than
/// the kernel takes, or an item runs past the end.
pub fn check_descriptor(rd: &[u8]) -> Result<Descriptor, Malformed> {
    if rd.is_empty() || rd.len() > DESCRIPTOR_MAX {
        return Err(Malformed("report descriptor: 1 to 4096 bytes"));
    }
    let mut d = Descriptor::default();
    let mut i = 0;
    while i < rd.len() {
        let p = rd[i];
        let n = if p == 0xFE {
            2 + *rd.get(i + 1).ok_or(Malformed("report descriptor: a long item cut short"))? as usize + 1
        } else {
            [0, 1, 2, 4][(p & 3) as usize] + 1
        };
        if i + n > rd.len() {
            return Err(Malformed("report descriptor: an item runs past the end"));
        }
        // a global Report ID item (tag 8, type 1: prefix 0x84 with its size)
        if p & 0xFC == 0x84 {
            d.numbered = true;
        }
        d.items += 1;
        i += n;
    }
    Ok(d)
}
