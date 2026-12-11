//! Bluetooth device addresses (Core Specification Vol 2 Part B 1.2, BD_ADDR; Vol 6 Part B 1.3, LE's
//! public and random addresses). On the wire (HCI and mgmt) the six bytes go least significant
//! first; people read them most significant first, "00:1A:7D:DA:71:13".

use std::fmt;

/// A device's or an adapter's address, its bytes in wire order (least significant first).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Address(pub [u8; 6]);

/// What an LE random address is (Vol 6 Part B 1.3.2): its two top bits say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Random {
    /// 11: the same for the device's whole power cycle or longer; an identity a key may be kept for.
    Static,
    /// 01: made from the device's IRK, changed every few minutes (a private address).
    Resolvable,
    /// 00: made fresh, not resolvable to anyone.
    NonResolvable,
    /// 10: reserved.
    Reserved,
}

impl Address {
    pub const ANY: Address = Address([0; 6]);

    /// Six bytes as they come on the wire. `b` must hold at least six.
    pub fn from_wire(b: &[u8]) -> Address {
        let mut a = [0u8; 6];
        a.copy_from_slice(&b[..6]);
        Address(a)
    }

    /// "AA:BB:CC:DD:EE:FF" (or with '-' between, as the store's file names have it), case-blind.
    pub fn parse(s: &str) -> Option<Address> {
        let s = s.trim();
        let parts: Vec<&str> = s.split([':', '-']).collect();
        if parts.len() != 6 {
            return None;
        }
        let mut a = [0u8; 6];
        for (i, p) in parts.iter().enumerate() {
            if p.len() != 2 {
                return None;
            }
            a[5 - i] = u8::from_str_radix(p, 16).ok()?;
        }
        Some(Address(a))
    }

    /// The name of its file or folder in the store: "AA-BB-CC-DD-EE-FF" (no ':', which some file
    /// systems refuse).
    pub fn file_name(&self) -> String {
        self.to_string().replace(':', "-")
    }

    /// What kind of random address it is, were it one.
    pub fn random(&self) -> Random {
        match self.0[5] >> 6 {
            3 => Random::Static,
            1 => Random::Resolvable,
            0 => Random::NonResolvable,
            _ => Random::Reserved,
        }
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let b = self.0;
        write!(f, "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}", b[5], b[4], b[3], b[2], b[1], b[0])
    }
}

impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// An address's type as mgmt numbers it (mgmt-api.txt, "Address_Type").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AddressType {
    /// Classic Bluetooth (BR/EDR).
    BrEdr = 0,
    /// Low Energy, the maker's public address.
    LePublic = 1,
    /// Low Energy, a random address.
    LeRandom = 2,
}

impl AddressType {
    pub fn from_u8(b: u8) -> Option<AddressType> {
        match b {
            0 => Some(AddressType::BrEdr),
            1 => Some(AddressType::LePublic),
            2 => Some(AddressType::LeRandom),
            _ => None,
        }
    }

    pub fn is_le(self) -> bool {
        self != AddressType::BrEdr
    }

    /// Its bit in Start Discovery's Address_Type mask.
    pub fn bit(self) -> u8 {
        1 << self as u8
    }

    /// The word the console and the store use.
    pub fn word(self) -> &'static str {
        match self {
            AddressType::BrEdr => "bredr",
            AddressType::LePublic => "le-public",
            AddressType::LeRandom => "le-random",
        }
    }

    pub fn from_word(s: &str) -> Option<AddressType> {
        [AddressType::BrEdr, AddressType::LePublic, AddressType::LeRandom].into_iter().find(|t| t.word() == s)
    }
}

/// Start Discovery's mask: classic, LE public and LE random.
pub const SCAN_BREDR: u8 = 0x01;
pub const SCAN_LE: u8 = 0x06;
