//! The kernel's HID host for classic Bluetooth (HIDP, net/bluetooth/hidp): once a device's
//! control (PSM 0x11) and interrupt (PSM 0x13) channels are open, a socket of BTPROTO_HIDP takes
//! both with the device's report descriptor (ioctl HIDPCONNADD) and the kernel makes it an input
//! device; the HID Profile's transactions are then the kernel's. This module is the ABI as the
//! kernel's hidp.h declares it - the ioctl numbers and `struct hidp_connadd_req` - laid out as
//! bytes so it is checked here; the ioctl itself is `link.rs`'s.

/// Bluetooth's socket protocol for HIDP (include/net/bluetooth/bluetooth.h: BTPROTO_HIDP).
pub const BTPROTO_HIDP: i32 = 6;
/// The control and interrupt channels' PSMs (HID Profile 1.1, 5.2).
pub const PSM_CONTROL: u16 = 0x0011;
pub const PSM_INTERRUPT: u16 = 0x0013;

/// `_IOW('H', 200, int)`: direction write (1) at bit 30, the size of int (4) at bit 16, the type
/// 'H' (0x48) at bit 8, the number at bit 0 (asm-generic/ioctl.h).
pub const HIDPCONNADD: u32 = ioc(1, 200);
/// `_IOW('H', 201, int)`.
pub const HIDPCONNDEL: u32 = ioc(1, 201);
/// `_IOR('H', 210, int)`, `_IOR('H', 211, int)`.
pub const HIDPGETCONNLIST: u32 = ioc(2, 210);
pub const HIDPGETCONNINFO: u32 = ioc(2, 211);

const fn ioc(dir: u32, nr: u32) -> u32 {
    (dir << 30) | (4 << 16) | (0x48 << 8) | nr
}

/// Flags of a connection (hidp.h): the device unplugged its virtual cable; boot protocol.
pub const FLAG_VIRTUAL_CABLE_UNPLUG: u32 = 1 << 0;
pub const FLAG_BOOT_PROTOCOL_MODE: u32 = 1 << 1;

/// The name field's length.
pub const NAME_LEN: usize = 128;

/// What HIDPCONNADD is given.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConnAdd {
    pub ctrl_sock: i32,
    pub intr_sock: i32,
    /// HIDParserVersion (usually 0x0111).
    pub parser: u16,
    pub descriptor: Vec<u8>,
    pub country: u8,
    pub subclass: u8,
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
    pub flags: u32,
    /// Seconds idle before the kernel disconnects (0: never).
    pub idle_to: u32,
    pub name: String,
}

/// struct hidp_connadd_req, its offsets for a pointer of `ptr` bytes (8 on x86_64 and aarch64):
/// two ints, two u16, the descriptor's pointer at the next multiple of its size, two u8, three
/// u16, two u32, 128 bytes of name; the whole rounded up to the pointer's alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub rd_data: usize,
    pub country: usize,
    pub name: usize,
    pub size: usize,
}

pub const fn layout(ptr: usize) -> Layout {
    let rd_data = (12 + ptr - 1) / ptr * ptr;
    let country = rd_data + ptr;
    let name = country + 2 + 6 + 8;
    let end = name + NAME_LEN;
    Layout { rd_data, country, name, size: (end + ptr - 1) / ptr * ptr }
}

impl ConnAdd {
    /// The struct's bytes in this machine's order, `rd` the descriptor's address (the caller
    /// keeps `self.descriptor` alive and unmoved while the ioctl runs), `ptr` the pointer size.
    /// The name is cut at a character's edge to fit with its NUL; the descriptor's size is cut to
    /// what 16 bits hold (the caller refuses longer ones before).
    pub fn encode(&self, rd: u64, ptr: usize) -> Vec<u8> {
        let l = layout(ptr);
        let mut b = vec![0u8; l.size];
        b[0..4].copy_from_slice(&self.ctrl_sock.to_ne_bytes());
        b[4..8].copy_from_slice(&self.intr_sock.to_ne_bytes());
        b[8..10].copy_from_slice(&self.parser.to_ne_bytes());
        b[10..12].copy_from_slice(&(self.descriptor.len().min(0xffff) as u16).to_ne_bytes());
        if ptr == 8 {
            b[l.rd_data..l.rd_data + 8].copy_from_slice(&rd.to_ne_bytes());
        } else {
            b[l.rd_data..l.rd_data + 4].copy_from_slice(&(rd as u32).to_ne_bytes());
        }
        let c = l.country;
        b[c] = self.country;
        b[c + 1] = self.subclass;
        b[c + 2..c + 4].copy_from_slice(&self.vendor.to_ne_bytes());
        b[c + 4..c + 6].copy_from_slice(&self.product.to_ne_bytes());
        b[c + 6..c + 8].copy_from_slice(&self.version.to_ne_bytes());
        b[c + 8..c + 12].copy_from_slice(&self.flags.to_ne_bytes());
        b[c + 12..c + 16].copy_from_slice(&self.idle_to.to_ne_bytes());
        let mut end = self.name.len().min(NAME_LEN - 1);
        while !self.name.is_char_boundary(end) {
            end -= 1;
        }
        b[l.name..l.name + end].copy_from_slice(&self.name.as_bytes()[..end]);
        b
    }
}

/// `struct sockaddr_l2` (include/net/bluetooth/l2cap.h): family (the machine's order), PSM
/// (little-endian), the address (wire order), CID (little-endian), the address type (mgmt's
/// numbers: 0 BR/EDR, 1 LE public, 2 LE random), and a byte of padding: 14 bytes.
pub const SOCKADDR_L2_LEN: usize = 14;
pub const AF_BLUETOOTH: u16 = 31;

pub fn sockaddr_l2(psm: u16, addr: crate::Address, cid: u16, addr_type: u8) -> [u8; SOCKADDR_L2_LEN] {
    let mut b = [0u8; SOCKADDR_L2_LEN];
    b[0..2].copy_from_slice(&AF_BLUETOOTH.to_ne_bytes());
    b[2..4].copy_from_slice(&psm.to_le_bytes());
    b[4..10].copy_from_slice(&addr.0);
    b[10..12].copy_from_slice(&cid.to_le_bytes());
    b[12] = addr_type;
    b
}

/// The PSM, address, CID and address type of a sockaddr_l2 the kernel filled in.
pub fn parse_sockaddr_l2(b: &[u8]) -> Option<(u16, crate::Address, u16, u8)> {
    if b.len() < 13 || u16::from_ne_bytes([b[0], b[1]]) != AF_BLUETOOTH {
        return None;
    }
    Some((u16::from_le_bytes([b[2], b[3]]), crate::Address::from_wire(&b[4..10]), u16::from_le_bytes([b[10], b[11]]), b[12]))
}

/// `setsockopt(SOL_BLUETOOTH, BT_SECURITY, struct bt_security { u8 level; u8 key_size; })`.
pub const SOL_BLUETOOTH: i32 = 274;
pub const BT_SECURITY: i32 = 4;
/// Encrypted with a key (paired); HIGH asks a key made with a check by a person (MITM).
pub const BT_SECURITY_LOW: u8 = 1;
pub const BT_SECURITY_MEDIUM: u8 = 2;
pub const BT_SECURITY_HIGH: u8 = 3;
