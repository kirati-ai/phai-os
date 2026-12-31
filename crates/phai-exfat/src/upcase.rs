//! The up-case table (7.2): how names are compared.

use crate::{Error, Result, u16_at};
use alloc::vec;
use alloc::vec::Vec;

pub struct Upcase(Vec<u16>);

/// 7.2.2: the same turning sum as the boot region's.
pub fn checksum(b: &[u8]) -> u32 {
    b.iter().fold(0u32, |c, &x| c.rotate_right(1).wrapping_add(u32::from(x)))
}

impl Upcase {
    /// From the table on the disk: 0xFFFF and a count stand for that many letters that are their own upper case (7.2.5).
    pub fn read(b: &[u8], sum: u32) -> Result<Upcase> {
        if checksum(b) != sum || !b.len().is_multiple_of(2) {
            return Err(Error::NotExfat("the checksum of its table of letters"));
        }
        let mut t: Vec<u16> = (0..=0xFFFF).collect();
        let (mut at, mut i) = (0usize, 0);
        while i + 1 < b.len() && at < t.len() {
            let v = u16_at(b, i);
            i += 2;
            if v == 0xFFFF && i + 1 < b.len() {
                at += usize::from(u16_at(b, i));
                i += 2;
            } else {
                t[at] = v;
                at += 1;
            }
        }
        Ok(Upcase(t))
    }

    pub fn up(&self, name: &[u16]) -> Vec<u16> {
        name.iter().map(|&c| self.0[usize::from(c)]).collect()
    }
}

/// A table for a new volume: Unicode's simple upper case, one unit for one, packed.
pub fn packed() -> Vec<u8> {
    let up = |c: u16| {
        let Some(l) = char::from_u32(u32::from(c)) else { return c };
        let mut u = l.to_uppercase();
        match (u.next(), u.next()) {
            (Some(x), None) if (x as u32) < 0xFFFF => x as u32 as u16,
            _ => c,
        }
    };
    let mut out = vec![];
    let mut put = |v: u16| out.extend_from_slice(&v.to_le_bytes());
    let mut c = 0u32;
    while c <= 0xFFFF {
        let mut same = 0u32;
        while c + same <= 0xFFFF && up((c + same) as u16) == (c + same) as u16 {
            same += 1;
        }
        // The first 128 letters are written out, as 7.2.5 has them.
        if same > 2 && c >= 128 {
            let n = same.min(0xFFFF);
            put(0xFFFF);
            put(n as u16);
            c += n;
        } else {
            put(up(c as u16));
            c += 1;
        }
    }
    out
}
