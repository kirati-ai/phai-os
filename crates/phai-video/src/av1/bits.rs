//! Plain bits (spec 4.10 and 8.1): f(n), leb128, su, ns, uvlc and le, most significant bit
//! first. Reading past the end is an error, never a panic: the headers are read this way, and a
//! header that runs past its OBU is a broken stream.

use super::Error;

const CUT: Error = Error::Bad("an AV1 header runs past its data");

pub struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        BitReader { data, pos: 0 }
    }
    /// get_position(): bits read so far.
    pub fn position(&self) -> usize {
        self.pos
    }
    pub fn bit(&mut self) -> Result<u32, Error> {
        let byte = *self.data.get(self.pos >> 3).ok_or(CUT)?;
        let b = (byte >> (7 - (self.pos & 7))) & 1;
        self.pos += 1;
        Ok(b as u32)
    }
    pub fn flag(&mut self) -> Result<bool, Error> {
        Ok(self.bit()? == 1)
    }
    /// f(n), n <= 32 (8.1).
    pub fn f(&mut self, n: u32) -> Result<u32, Error> {
        let mut x = 0u64;
        for _ in 0..n {
            x = (x << 1) | self.bit()? as u64;
        }
        Ok(x as u32)
    }
    /// su(n) (4.10.6): n bits holding a two's complement number.
    pub fn su(&mut self, n: u32) -> Result<i32, Error> {
        let v = self.f(n)? as i64;
        let sign = 1i64 << (n - 1);
        Ok(if v & sign != 0 { (v - 2 * sign) as i32 } else { v as i32 })
    }
    /// ns(n) (4.10.7): a number below n, one bit shorter for the smaller values.
    pub fn ns(&mut self, n: u32) -> Result<u32, Error> {
        if n <= 1 {
            return Ok(0);
        }
        let w = 32 - n.leading_zeros(); // FloorLog2(n) + 1
        let m = (1u32 << w) - n;
        let v = self.f(w - 1)?;
        if v < m {
            return Ok(v);
        }
        let extra = self.bit()?;
        Ok((v << 1) - m + extra)
    }
    /// uvlc() (4.10.3): leading zeros, then that many bits.
    pub fn uvlc(&mut self) -> Result<u32, Error> {
        let mut zeros = 0u32;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros >= 32 {
                return Ok(u32::MAX);
            }
        }
        let v = self.f(zeros)? as u64;
        Ok((v + (1u64 << zeros) - 1).min(u32::MAX as u64) as u32)
    }
    /// le(n) (4.10.4): n little-endian bytes, the reader on a byte boundary.
    pub fn le(&mut self, n: u32) -> Result<u64, Error> {
        let mut t = 0u64;
        for i in 0..n {
            t += (self.f(8)? as u64) << (i * 8);
        }
        Ok(t)
    }
    /// byte_alignment() (5.3.5).
    pub fn byte_align(&mut self) {
        self.pos = self.pos.div_ceil(8) * 8;
    }
    /// The byte the reader is in (after byte_align: the next one to read).
    pub fn byte_pos(&self) -> usize {
        self.pos >> 3
    }
}

/// leb128() (4.10.5) at the start of `data`: the value and how many bytes it took.
pub fn leb128(data: &[u8]) -> Result<(u64, usize), Error> {
    let mut value = 0u64;
    for i in 0..8 {
        let b = *data.get(i).ok_or(Error::Bad("an AV1 OBU size cut short"))?;
        value |= ((b & 0x7f) as u64) << (i * 7);
        if b & 0x80 == 0 {
            return Ok((value, i + 1));
        }
    }
    Err(Error::Bad("an AV1 OBU size longer than eight bytes"))
}
