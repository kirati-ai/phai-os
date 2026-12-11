//! Extended Inquiry Response and LE advertising data (Core Specification Vol 3 Part C 8 and 11:
//! both are a run of structures, each a length byte, then its type and length - 1 bytes of data; a
//! length of 0 ends the significant part). The types are the Assigned Numbers' "Common Data Types".
//! mgmt's Device Found and Device Connected give them as they came, with a Class of Device
//! structure added by the kernel when the device sent only its class.

/// Data types Phai reads.
pub const FLAGS: u8 = 0x01;
pub const UUID16_SOME: u8 = 0x02;
pub const UUID16_ALL: u8 = 0x03;
pub const UUID32_SOME: u8 = 0x04;
pub const UUID32_ALL: u8 = 0x05;
pub const UUID128_SOME: u8 = 0x06;
pub const UUID128_ALL: u8 = 0x07;
pub const NAME_SHORT: u8 = 0x08;
pub const NAME_COMPLETE: u8 = 0x09;
pub const TX_POWER: u8 = 0x0A;
pub const CLASS_OF_DEVICE: u8 = 0x0D;
pub const APPEARANCE: u8 = 0x19;
pub const MANUFACTURER: u8 = 0xFF;

/// The most service UUIDs kept from one device (a device may list many; a page shows few).
pub const MAX_UUIDS: usize = 32;
/// A local name's longest (Vol 3 Part C 3.2.2: 248 bytes of UTF-8).
pub const MAX_NAME: usize = 248;

/// What the data says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Eir {
    pub flags: Option<u8>,
    pub name: Option<String>,
    /// A shortened name, when that is what the device sent.
    pub short_name: Option<String>,
    pub class: Option<u32>,
    pub appearance: Option<u16>,
    pub tx_power: Option<i8>,
    /// 16-bit service UUIDs, and the 32- and 128-bit ones that are 16-bit ones written long
    /// (on the Bluetooth Base UUID).
    pub uuids: Vec<u16>,
    /// The company of the manufacturer's data (Assigned Numbers' company identifiers).
    pub manufacturer: Option<u16>,
}

/// The Bluetooth Base UUID 0000xxxx-0000-1000-8000-00805F9B34FB, its bytes least significant
/// first as they are in the data, without the 16 bits that vary (bytes 12-13).
const BASE: [u8; 12] = [0xFB, 0x34, 0x9B, 0x5F, 0x80, 0x00, 0x00, 0x80, 0x00, 0x10, 0x00, 0x00];

/// A name's bytes as a person sees them: UTF-8 (others as U+FFFD), up to a NUL, no control
/// characters, no space around, at most 248 bytes; nothing left is no name.
pub fn name(b: &[u8]) -> Option<String> {
    let b = &b[..b.len().min(MAX_NAME)];
    let end = b.iter().position(|&x| x == 0).unwrap_or(b.len());
    let s: String = String::from_utf8_lossy(&b[..end]).chars().filter(|c| !c.is_control()).collect();
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// The data read. A structure cut off by the end is left out with what follows; unknown types are
/// passed over.
pub fn parse(data: &[u8]) -> Eir {
    let mut e = Eir::default();
    let mut i = 0;
    while i < data.len() {
        let len = data[i] as usize;
        if len == 0 || i + 1 + len > data.len() {
            break;
        }
        let kind = data[i + 1];
        let v = &data[i + 2..i + 1 + len];
        let mut uuid = |u: u16| {
            if e.uuids.len() < MAX_UUIDS && !e.uuids.contains(&u) {
                e.uuids.push(u);
            }
        };
        match kind {
            FLAGS if !v.is_empty() => e.flags = Some(v[0]),
            UUID16_SOME | UUID16_ALL => v.chunks_exact(2).for_each(|c| uuid(u16::from_le_bytes([c[0], c[1]]))),
            UUID32_SOME | UUID32_ALL => v.chunks_exact(4).filter(|c| c[2] == 0 && c[3] == 0).for_each(|c| uuid(u16::from_le_bytes([c[0], c[1]]))),
            UUID128_SOME | UUID128_ALL => v.chunks_exact(16).filter(|c| c[..12] == BASE && c[14] == 0 && c[15] == 0).for_each(|c| uuid(u16::from_le_bytes([c[12], c[13]]))),
            NAME_SHORT => e.short_name = name(v),
            NAME_COMPLETE => e.name = name(v),
            TX_POWER if !v.is_empty() => e.tx_power = Some(v[0] as i8),
            CLASS_OF_DEVICE if v.len() >= 3 => e.class = Some(u32::from_le_bytes([v[0], v[1], v[2], 0])),
            APPEARANCE if v.len() >= 2 => e.appearance = Some(u16::from_le_bytes([v[0], v[1]])),
            MANUFACTURER if v.len() >= 2 => e.manufacturer = Some(u16::from_le_bytes([v[0], v[1]])),
            _ => {}
        }
        i += 1 + len;
    }
    e
}
