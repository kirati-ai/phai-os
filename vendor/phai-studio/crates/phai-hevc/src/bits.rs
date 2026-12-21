//! Reading bits (H.265 7.2, 7.3.1.1, 9.2): the RBSP taken out of a NAL unit with its emulation
//! prevention bytes removed, then u(n), ue(v), se(v) read from it, most significant first.
//! Lifted from phai-video's H.264 reader (the same rules in both specs).
//! Past the end of the data the reader gives zeros and remembers that it went past; every caller
//! that loops checks `overrun` so that a cut-off slice is an error, never a hang.

use crate::Error;

/// The RBSP of a NAL unit's payload (7.3.1.1): every 0x000003 has its 0x03 removed.
pub fn unescape(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len());
    let mut zeros = 0usize;
    for &b in payload {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        if b == 0 {
            zeros += 1;
        } else {
            zeros = 0;
        }
        out.push(b);
    }
    out
}

/// Bits of an RBSP, most significant first.
#[derive(Clone)]
pub struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    end: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        BitReader { data, pos: 0, end: data.len() * 8 }
    }

    /// The bit position from the start.
    pub fn pos(&self) -> usize {
        self.pos
    }

    /// Whether more bits were read than there are.
    pub fn overrun(&self) -> bool {
        self.pos > self.end
    }

    /// The next 32 bits without taking them (zeros past the end).
    #[inline]
    pub fn peek32(&self) -> u32 {
        let byte = self.pos >> 3;
        let mut w = [0u8; 8];
        if byte + 8 <= self.data.len() {
            w.copy_from_slice(&self.data[byte..byte + 8]);
        } else if byte < self.data.len() {
            let n = self.data.len() - byte;
            w[..n].copy_from_slice(&self.data[byte..]);
        }
        let v = u64::from_be_bytes(w);
        ((v << (self.pos & 7)) >> 32) as u32
    }

    #[inline]
    pub fn skip(&mut self, n: usize) {
        self.pos += n;
    }

    /// u(n), n <= 32.
    #[inline]
    pub fn u(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let v = self.peek32() >> (32 - n);
        self.pos += n as usize;
        v
    }

    #[inline]
    pub fn flag(&mut self) -> bool {
        self.u(1) == 1
    }

    /// ue(v) (9.2): an error when the code is longer than 32 bits or runs past the end.
    #[inline]
    pub fn ue(&mut self) -> Result<u32, Error> {
        let p = self.peek32();
        let lz = p.leading_zeros();
        if lz < 16 {
            // the whole code is in the 32 bits seen
            let len = 2 * lz + 1;
            self.pos += len as usize;
            if self.pos > self.end {
                return Err(Error::Bad("hevc: a code runs past the end"));
            }
            return Ok((p >> (32 - len)) - 1);
        }
        if lz >= 32 {
            return Err(Error::Bad("hevc: an Exp-Golomb code too long"));
        }
        self.pos += lz as usize + 1;
        let rest = self.u(lz);
        if self.pos > self.end {
            return Err(Error::Bad("hevc: a code runs past the end"));
        }
        Ok(((1u64 << lz) - 1 + rest as u64).min(u32::MAX as u64) as u32)
    }

    /// se(v) (9.2.2).
    #[inline]
    pub fn se(&mut self) -> Result<i32, Error> {
        let k = self.ue()? as i64;
        Ok(if k & 1 == 1 { ((k + 1) / 2) as i32 } else { (-(k / 2)) as i32 })
    }

    pub fn align(&mut self) {
        self.pos = (self.pos + 7) & !7;
    }

    /// The byte where the reading stands (after `align`).
    pub fn byte_pos(&self) -> usize {
        self.pos >> 3
    }
}
