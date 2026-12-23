//! Names (the specification's sections 6 and 7): 8.3 names with Windows NT's case bits, long names in pieces
//! of 13 UTF-16 units with the short name's checksum, the basis name and its numeric tail, and the
//! case-insensitive form a lookup compares.

use alloc::string::String;
use alloc::vec::Vec;

use crate::{Error, MAX_NAME, Result};

/// Where the 13 units of a long-name piece are in its slot.
const UNITS: [usize; 13] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];

/// The checksum of an 8.3 name that each long-name piece carries (section 7.2).
pub(crate) fn checksum(short: &[u8]) -> u8 {
    let mut sum: u8 = 0;
    for &b in &short[..11] {
        sum = (if sum & 1 != 0 { 0x80u8 } else { 0 }).wrapping_add(sum >> 1).wrapping_add(b);
    }
    sum
}

/// `.` and `..` entries.
pub(crate) fn is_dot(e: &[u8]) -> bool {
    &e[..11] == b".          " || &e[..11] == b"..         "
}

fn short_char(b: u8, first: bool) -> char {
    let b = if first && b == 0x05 { 0xE5 } else { b };
    if b < 0x20 || b == b'/' || b == b'\\' {
        '_'
    } else {
        // An OEM byte above 0x7F is shown as the Latin-1 character of that byte: no code page is assumed, and
        // the same byte always gives the same character, so it is found again by the same name.
        char::from(b)
    }
}

/// The 8.3 name of a short entry as `NAME.EXT`, lower case where the case bits say so (`cased`).
pub(crate) fn short_display(e: &[u8], cased: bool) -> String {
    let lower_base = cased && e[12] & 0x08 != 0;
    let lower_ext = cased && e[12] & 0x10 != 0;
    let mut s = String::new();
    let base_len = 8 - e[..8].iter().rev().take_while(|&&b| b == b' ').count();
    for (i, &b) in e[..base_len].iter().enumerate() {
        let c = short_char(b, i == 0);
        s.push(if lower_base { c.to_ascii_lowercase() } else { c });
    }
    let ext_len = 3 - e[8..11].iter().rev().take_while(|&&b| b == b' ').count();
    if ext_len > 0 {
        s.push('.');
        for &b in &e[8..8 + ext_len] {
            let c = short_char(b, false);
            s.push(if lower_ext { c.to_ascii_lowercase() } else { c });
        }
    }
    s
}

fn upper(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_uppercase();
    }
    let mut it = c.to_uppercase();
    match (it.next(), it.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

/// The form two names are compared in: Unicode's simple upper case, unpaired surrogates kept as they are.
pub(crate) fn fold(units: impl IntoIterator<Item = u16>) -> Vec<u16> {
    let mut out = Vec::new();
    for r in char::decode_utf16(units) {
        match r {
            Ok(c) => {
                let mut b = [0u16; 2];
                out.extend_from_slice(upper(c).encode_utf16(&mut b));
            }
            Err(e) => out.push(e.unpaired_surrogate()),
        }
    }
    out
}

pub(crate) fn fold_str(s: &str) -> Vec<u16> {
    fold(s.encode_utf16())
}

pub(crate) fn to_string(units: &[u16]) -> String {
    char::decode_utf16(units.iter().copied()).map(|r| r.unwrap_or('\u{FFFD}')).collect()
}

/// Check a name given to create or rename; its UTF-16 units.
pub(crate) fn check_long(name: &str) -> Result<Vec<u16>> {
    if name.is_empty() || name == "." || name == ".." {
        return Err(Error::InvalidName);
    }
    let units: Vec<u16> = name.encode_utf16().collect();
    if units.len() > MAX_NAME {
        return Err(Error::NameTooLong);
    }
    if name.chars().any(|c| (c as u32) < 0x20 || "\"*/:<>?\\|".contains(c)) {
        return Err(Error::InvalidName);
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(Error::InvalidName);
    }
    Ok(units)
}

/// A byte an 8.3 name may hold (spaces and lower case excluded: they need a long name or the case bits).
fn short_ok(b: u8) -> bool {
    b > 0x20 && b < 0x7F && !b"\"*+,./:;<=>?[\\]|".contains(&b) && !b.is_ascii_lowercase()
}

/// A name that is already 8.3 (each part all upper or all lower case): its 11 bytes and case bits.
pub(crate) fn exact_short(name: &str) -> Option<([u8; 11], u8)> {
    if !name.is_ascii() {
        return None;
    }
    let (base, ext) = match name.rfind('.') {
        Some(i) => (&name[..i], &name[i + 1..]),
        None => (name, ""),
    };
    if base.is_empty() || base.len() > 8 || ext.len() > 3 || base.contains('.') {
        return None;
    }
    let mut out = [b' '; 11];
    let mut case = 0u8;
    for (part, at, bit) in [(base, 0usize, 0x08u8), (ext, 8, 0x10)] {
        let lower = part.bytes().any(|b| b.is_ascii_lowercase());
        let upper = part.bytes().any(|b| b.is_ascii_uppercase());
        if lower && upper {
            return None;
        }
        if lower {
            case |= bit;
        }
        for (i, b) in part.bytes().enumerate() {
            let u = b.to_ascii_uppercase();
            if !short_ok(u) {
                return None;
            }
            out[at + i] = u;
        }
    }
    Some((out, case))
}

fn hex(n: u32) -> u8 {
    b"0123456789ABCDEF"[(n & 0xF) as usize]
}

/// A short name for a long one that is not 8.3 (section 7.3's basis name and numeric tail), one `taken` does
/// not hold. Tails ~1 to ~4 first, then two letters, four hex digits of a hash of the long name, and ~1 to ~9,
/// so a directory of thousands of like names never tries thousands of tails for each.
pub(crate) fn generate(units: &[u16], taken: impl Fn(&[u8; 11]) -> bool) -> Option<[u8; 11]> {
    let up = fold(units.iter().copied());
    // Strip spaces everywhere and periods at the start.
    let mut chars: Vec<u16> = up.iter().copied().filter(|&u| u != u16::from(b' ')).collect();
    let lead = chars.iter().take_while(|&&u| u == u16::from(b'.')).count();
    chars.drain(..lead);
    let to_byte = |u: u16| -> u8 {
        if u < 0x80 && short_ok(u as u8) { u as u8 } else { b'_' }
    };
    let last_dot = chars.iter().rposition(|&u| u == u16::from(b'.'));
    let base_src: &[u16] = match chars.iter().position(|&u| u == u16::from(b'.')) {
        Some(i) => &chars[..i],
        None => &chars,
    };
    let mut base: Vec<u8> = base_src.iter().take(8).map(|&u| to_byte(u)).collect();
    if base.is_empty() {
        base.push(b'_');
    }
    let ext: Vec<u8> = match last_dot {
        Some(i) => chars[i + 1..].iter().take(3).map(|&u| to_byte(u)).collect(),
        None => Vec::new(),
    };
    // Section 7.3: no tail when the basis name is the long name in upper case (nothing changed but case).
    let lossless = {
        let dots = up.iter().filter(|&&u| u == u16::from(b'.')).count();
        let ext_src = last_dot.map_or(0, |i| chars.len() - i - 1);
        chars.len() == up.len()
            && dots <= 1
            && base_src.len() <= 8
            && !base_src.is_empty()
            && ext_src <= 3
            && chars.iter().all(|&u| u == u16::from(b'.') || (u < 0x80 && short_ok(u as u8)))
    };
    let make = |b: &[u8]| {
        let mut out = [b' '; 11];
        out[..b.len().min(8)].copy_from_slice(&b[..b.len().min(8)]);
        out[8..8 + ext.len()].copy_from_slice(&ext);
        out
    };
    if lossless {
        let s = make(&base);
        if !taken(&s) {
            return Some(s);
        }
    }
    for n in 1u32..=4 {
        let mut b: Vec<u8> = base.iter().copied().take(6).collect();
        b.push(b'~');
        b.push(b'0' + n as u8);
        let s = make(&b);
        if !taken(&s) {
            return Some(s);
        }
    }
    for salt in 0u32..64 {
        let mut h: u32 = 0x811C_9DC5 ^ salt.wrapping_mul(0x9E37_79B9);
        for &u in units {
            h = (h ^ u32::from(u)).wrapping_mul(0x0100_0193);
        }
        let h = (h >> 16) ^ (h & 0xFFFF);
        for n in 1u32..=9 {
            let mut b: Vec<u8> = base.iter().copied().take(2).collect();
            for k in (0..4).rev() {
                b.push(hex(h >> (k * 4)));
            }
            b.push(b'~');
            b.push(b'0' + n as u8);
            let s = make(&b);
            if !taken(&s) {
                return Some(s);
            }
        }
    }
    None
}

/// The long-name pieces for `units`, in the order they go on the disk (the last piece first).
pub(crate) fn lfn_slots(units: &[u16], sum: u8) -> Vec<[u8; 32]> {
    let n = units.len().div_ceil(13);
    let mut out = Vec::with_capacity(n);
    for ord in (1..=n).rev() {
        let mut e = [0u8; 32];
        e[0] = ord as u8 | if ord == n { 0x40 } else { 0 };
        e[11] = 0x0F;
        e[13] = sum;
        for (k, &at) in UNITS.iter().enumerate() {
            let i = (ord - 1) * 13 + k;
            let u = match i.cmp(&units.len()) {
                core::cmp::Ordering::Less => units[i],
                core::cmp::Ordering::Equal => 0,
                core::cmp::Ordering::Greater => 0xFFFF,
            };
            e[at..at + 2].copy_from_slice(&u.to_le_bytes());
        }
        out.push(e);
    }
    out
}

/// Long-name pieces read so far, waiting for their short entry.
pub(crate) struct Lfn {
    pub start: u32,
    next: u8,
    sum: u8,
    units: Vec<u16>,
}

/// Take one long-name slot: a piece with the last-piece bit starts a name, the others must follow in order
/// with the same checksum; anything else drops what was read (an orphan, skipped).
pub(crate) fn lfn_step(cur: Option<Lfn>, slot: u32, e: &[u8]) -> Option<Lfn> {
    if e[12] != 0 || e[0] & 0x80 != 0 {
        return None;
    }
    let ord = e[0] & 0x3F;
    let mut l = if e[0] & 0x40 != 0 {
        if ord == 0 || ord > 20 {
            return None;
        }
        Lfn { start: slot, next: ord + 1, sum: e[13], units: Vec::with_capacity(usize::from(ord) * 13) }
    } else {
        cur?
    };
    if ord == 0 || ord + 1 != l.next || e[13] != l.sum {
        return None;
    }
    l.next = ord;
    for &at in &UNITS {
        l.units.push(u16::from_le_bytes([e[at], e[at + 1]]));
    }
    Some(l)
}

impl Lfn {
    /// The long name, if all its pieces came and the short entry's checksum is theirs.
    pub fn finish(self, short: &[u8]) -> Option<(u32, Vec<u16>)> {
        if self.next != 1 || checksum(short) != self.sum {
            return None;
        }
        let mut name = Vec::with_capacity(self.units.len());
        for piece in self.units.chunks(13).rev() {
            name.extend_from_slice(piece);
        }
        if let Some(end) = name.iter().position(|&u| u == 0) {
            name.truncate(end);
        }
        if name.is_empty() || name.len() > MAX_NAME {
            return None;
        }
        let dot = u16::from(b'.');
        if name == [dot] || name == [dot, dot] {
            return None;
        }
        if name.iter().any(|&u| u < 0x20 || u == u16::from(b'/') || u == u16::from(b'\\')) {
            return None;
        }
        Some((self.start, name))
    }
}
