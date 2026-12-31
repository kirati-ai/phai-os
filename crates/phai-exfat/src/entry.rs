//! A file's entries in its folder (7.4, 7.6, 7.7): one File entry, one Stream Extension, the name in pieces of fifteen units, and whatever
//! a vendor put after.

use crate::{u16_at, u32_at, u64_at};
use alloc::vec;
use alloc::vec::Vec;

pub const SIZE: usize = 32;
pub const IN_USE: u8 = 0x80;
pub const BITMAP: u8 = 0x81;
pub const UPCASE: u8 = 0x82;
pub const LABEL: u8 = 0x83;
pub const FILE: u8 = 0x85;
pub const STREAM: u8 = 0xC0;
pub const NAME: u8 = 0xC1;

pub const READ_ONLY: u16 = 1;
pub const HIDDEN: u16 = 2;
pub const SYSTEM: u16 = 4;
pub const DIRECTORY: u16 = 16;
pub const ARCHIVE: u16 = 32;

/// A moment: seconds from 1970 in UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Time(pub i64);

/// Days from 1970-01-01 to a day of the Gregorian calendar.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let of_year = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + of_year - 719_468
}

/// 7.4.8 and 7.4.10: the double word, tens of milliseconds, and the offset in quarters of an hour. One without an offset is local time.
pub fn time(stamp: u32, ten_ms: u8, offset: u8, minutes_east: i32) -> Time {
    let f = |at: u32, bits: u32| i64::from(stamp >> at & ((1 << bits) - 1));
    let day = days(1980 + f(25, 7), f(21, 4).clamp(1, 12), f(16, 5).clamp(1, 31));
    let s = day * 86_400 + f(11, 5).min(23) * 3600 + f(5, 6).min(59) * 60 + (f(0, 5) * 2).min(59) + i64::from(ten_ms.min(199)) / 100;
    let east = if offset & 0x80 != 0 { i32::from(((offset << 1) as i8) >> 1) * 15 } else { minutes_east };
    Time(s - i64::from(east) * 60)
}

pub fn stamp(t: Time, minutes_east: i32) -> (u32, u8, u8) {
    let quarters = (minutes_east / 15).clamp(-64, 63);
    let s = (t.0.clamp(days(1980, 1, 2) * 86_400, days(2107, 12, 30) * 86_400)) + i64::from(quarters) * 900;
    let (day, of_day) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    let mut y = 1970 + day.div_euclid(365);
    while days(y, 1, 1) > day {
        y -= 1;
    }
    let mut m = 12;
    while days(y, m, 1) > day {
        m -= 1;
    }
    let d = day - days(y, m, 1) + 1;
    let v = (y - 1980) << 25 | m << 21 | d << 16 | of_day / 3600 << 11 | of_day / 60 % 60 << 5 | of_day % 60 / 2;
    (v as u32, (of_day % 2 * 100) as u8, 0x80 | (quarters as u8 & 0x7F))
}

/// Where a file's or a folder's bytes are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stream {
    /// 0: none.
    pub first: u32,
    /// Its clusters lie one after another, and the FAT says nothing of them (NoFatChain).
    pub row: bool,
    pub size: u64,
    /// Bytes ever written from its start; what is after reads as zeros.
    pub valid: u64,
}

/// One set as read from a folder.
#[derive(Debug, Clone)]
pub struct Set {
    pub name: Vec<u16>,
    pub attributes: u16,
    pub stream: Stream,
    pub modified: Time,
    /// Holds a secondary entry that matters and is not known: only looked at.
    pub strange: bool,
}

/// 6.3.3
pub fn set_checksum(b: &[u8]) -> u16 {
    let mut c = 0u16;
    for (i, &x) in b.iter().enumerate() {
        if i != 2 && i != 3 {
            c = c.rotate_right(1).wrapping_add(u16::from(x));
        }
    }
    c
}

/// 7.6.4, of the name in its upper case.
pub fn name_hash(up: &[u16]) -> u16 {
    up.iter().flat_map(|u| u.to_le_bytes()).fold(0u16, |c, x| c.rotate_right(1).wrapping_add(u16::from(x)))
}

/// A whole set, in use. None: it is none that can be.
pub fn parse(b: &[u8], minutes_east: i32) -> Option<Set> {
    if b.len() < 3 * SIZE || b[0] != FILE || b.len() != (usize::from(b[1]) + 1) * SIZE || u16_at(b, 2) != set_checksum(b) || b[SIZE] != STREAM {
        return None;
    }
    let s = &b[SIZE..2 * SIZE];
    let len = usize::from(s[3]);
    let pieces = len.div_ceil(15);
    if len == 0 || b.len() < (2 + pieces) * SIZE {
        return None;
    }
    let mut name = Vec::with_capacity(len);
    for e in b[2 * SIZE..].chunks_exact(SIZE).take(pieces) {
        if e[0] != NAME {
            return None;
        }
        name.extend(e[2..].chunks_exact(2).map(|c| u16_at(c, 0)));
    }
    name.truncate(len);
    // Not a name that could be asked for: it would never be found again, or name another place.
    if name.iter().any(|&c| c < 0x20 || c == u16::from(b'/') || c == u16::from(b'\\')) || name == [46] || name == [46, 46] {
        return None;
    }
    let attributes = u16_at(b, 4);
    let (first, size, mut valid) = (u32_at(s, 20), u64_at(s, 24), u64_at(s, 8));
    if attributes & DIRECTORY != 0 {
        valid = size;
    }
    if valid > size || (size > 0 && first == 0) {
        return None;
    }
    let strange = b[(2 + pieces) * SIZE..].chunks_exact(SIZE).any(|e| e[0] & 0x20 == 0);
    Some(Set {
        name,
        attributes,
        stream: Stream { first: if size == 0 { 0 } else { first }, row: s[1] & 2 != 0, size, valid },
        modified: time(u32_at(b, 12), b[21], b[23], minutes_east),
        strange,
    })
}

fn put_stream(b: &mut [u8], s: &Stream) {
    let e = &mut b[SIZE..2 * SIZE];
    e[1] = 1 | if s.row && s.first != 0 { 2 } else { 0 };
    e[8..16].copy_from_slice(&s.valid.to_le_bytes());
    e[20..24].copy_from_slice(&s.first.to_le_bytes());
    e[24..32].copy_from_slice(&s.size.to_le_bytes());
}

fn put_modified(b: &mut [u8], t: Time, minutes_east: i32) {
    let (v, ten, offset) = stamp(t, minutes_east);
    b[12..16].copy_from_slice(&v.to_le_bytes());
    b[16..20].copy_from_slice(&v.to_le_bytes());
    (b[21], b[23], b[24]) = (ten, offset, offset);
}

pub fn seal(b: &mut [u8]) {
    let c = set_checksum(b);
    b[2..4].copy_from_slice(&c.to_le_bytes());
}

/// A set changed in its bytes and time; all else of it stays.
pub fn change(b: &mut [u8], s: &Stream, t: Option<Time>, minutes_east: i32) {
    put_stream(b, s);
    if let Some(t) = t {
        put_modified(b, t, minutes_east);
    }
    seal(b);
}

/// A new set.
pub fn build(name: &[u16], up: &[u16], attributes: u16, s: &Stream, t: Time, minutes_east: i32) -> Vec<u8> {
    let pieces = name.len().div_ceil(15);
    let mut b = vec![0u8; (2 + pieces) * SIZE];
    b[0] = FILE;
    b[1] = (1 + pieces) as u8;
    b[4..6].copy_from_slice(&attributes.to_le_bytes());
    put_modified(&mut b, t, minutes_east);
    let (v, ten, offset) = stamp(t, minutes_east);
    b[8..12].copy_from_slice(&v.to_le_bytes());
    (b[20], b[22]) = (ten, offset);
    b[SIZE] = STREAM;
    put_stream(&mut b, s);
    renamed(&mut b, name, up);
    b
}

/// The name's part of a set as long as [`build`] makes it for that name, sealed.
fn renamed(b: &mut [u8], name: &[u16], up: &[u16]) {
    b[SIZE + 3] = name.len() as u8;
    b[SIZE + 4..SIZE + 6].copy_from_slice(&name_hash(up).to_le_bytes());
    for (e, piece) in b[2 * SIZE..].chunks_exact_mut(SIZE).zip(name.chunks(15)) {
        e.fill(0);
        e[0] = NAME;
        for (at, u) in e[2..].chunks_exact_mut(2).zip(piece) {
            at.copy_from_slice(&u.to_le_bytes());
        }
    }
    seal(b);
}

/// The set `b` under another name; a vendor's entries after the name go along.
pub fn rename(b: &[u8], name: &[u16], up: &[u16]) -> Vec<u8> {
    let was = usize::from(b[SIZE + 3]).div_ceil(15);
    let pieces = name.len().div_ceil(15);
    let mut n = b[..2 * SIZE].to_vec();
    n.resize((2 + pieces) * SIZE, 0);
    // One set has 19 entries at the most: 18 after the first is 2 + 17 of names, so a vendor's may not fit any more.
    n.extend_from_slice(&b[(2 + was) * SIZE..]);
    n.truncate(256 * SIZE);
    n[1] = (n.len() / SIZE - 1) as u8;
    let (len, rest) = (name.len(), n.split_off((2 + pieces) * SIZE));
    debug_assert!(len <= 255);
    renamed(&mut n, name, up);
    n.extend_from_slice(&rest);
    seal(&mut n);
    n
}
