//! The bytes of the protocol: a request read field by field, a reply and an event written the same
//! way. Little-endian only: a client of the other order is refused when it connects (X.Org's own
//! server refuses it by default too), so nothing here swaps.

/// A core or extension error: its code and the value it is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XErr(pub u8, pub u32);
pub type R<T = ()> = Result<T, XErr>;

pub const REQUEST: u8 = 1;
pub const VALUE: u8 = 2;
pub const WINDOW: u8 = 3;
pub const PIXMAP: u8 = 4;
pub const ATOM: u8 = 5;
pub const CURSOR: u8 = 6;
pub const FONT: u8 = 7;
pub const MATCH: u8 = 8;
pub const DRAWABLE: u8 = 9;
pub const ACCESS: u8 = 10;
pub const ALLOC: u8 = 11;
pub const COLORMAP: u8 = 12;
pub const GCONTEXT: u8 = 13;
pub const IDCHOICE: u8 = 14;
pub const NAME: u8 = 15;
pub const LENGTH: u8 = 16;
pub const IMPLEMENTATION: u8 = 17;

pub fn bad<T>(code: u8, value: u32) -> R<T> {
    Err(XErr(code, value))
}

pub fn pad4(n: usize) -> usize {
    n.div_ceil(4) * 4
}

/// A request's bytes, read from the front; a field past the end is BadLength.
#[derive(Clone, Copy)]
pub struct Rd<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Rd<'a> {
    pub fn new(b: &'a [u8]) -> Rd<'a> {
        Rd { b, at: 0 }
    }
    pub fn take(&mut self, n: usize) -> R<&'a [u8]> {
        let v = self.at.checked_add(n).and_then(|e| self.b.get(self.at..e)).ok_or(XErr(LENGTH, 0))?;
        self.at += n;
        Ok(v)
    }
    pub fn skip(&mut self, n: usize) -> R {
        self.take(n).map(|_| ())
    }
    pub fn peek(&self, n: usize) -> R<&'a [u8]> {
        Rd { ..*self }.take(n)
    }
    pub fn u8(&mut self) -> R<u8> {
        Ok(self.take(1)?[0])
    }
    pub fn i8(&mut self) -> R<i8> {
        Ok(self.u8()? as i8)
    }
    pub fn u16(&mut self) -> R<u16> {
        let v = self.take(2)?;
        Ok(u16::from_le_bytes([v[0], v[1]]))
    }
    pub fn i16(&mut self) -> R<i32> {
        Ok(self.u16()? as i16 as i32)
    }
    pub fn u32(&mut self) -> R<u32> {
        let v = self.take(4)?;
        Ok(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
    }
    pub fn i32(&mut self) -> R<i32> {
        Ok(self.u32()? as i32)
    }
    pub fn left(&self) -> usize {
        self.b.len() - self.at
    }
    pub fn rest(&mut self) -> &'a [u8] {
        let v = &self.b[self.at..];
        self.at = self.b.len();
        v
    }
    /// `n` bytes and the padding after them.
    pub fn padded(&mut self, n: usize) -> R<&'a [u8]> {
        let v = self.take(n)?;
        self.skip(pad4(n) - n)?;
        Ok(v)
    }
    /// Nothing may be left.
    pub fn end(&self) -> R {
        if self.left() == 0 {
            Ok(())
        } else {
            bad(LENGTH, 0)
        }
    }
    pub fn u32s(&mut self) -> R<Vec<u32>> {
        if self.left() % 4 != 0 {
            return bad(LENGTH, 0);
        }
        Ok(self.rest().chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
    }
    /// The rest as (i16, i16) pairs.
    pub fn points(&mut self) -> R<Vec<(i32, i32)>> {
        if self.left() % 4 != 0 {
            return bad(LENGTH, 0);
        }
        Ok(self.rest().chunks_exact(4).map(|c| (i16::from_le_bytes([c[0], c[1]]) as i32, i16::from_le_bytes([c[2], c[3]]) as i32)).collect())
    }
    /// The rest as rectangles (x, y, w, h).
    pub fn rects(&mut self) -> R<Vec<(i32, i32, i32, i32)>> {
        if self.left() % 8 != 0 {
            return bad(LENGTH, 0);
        }
        let mut v = Vec::with_capacity(self.left() / 8);
        while self.left() > 0 {
            v.push((self.i16()?, self.i16()?, self.u16()? as i32, self.u16()? as i32));
        }
        Ok(v)
    }
}

/// Bytes being written.
#[derive(Debug, Clone, Default)]
pub struct Wr(pub Vec<u8>);

impl Wr {
    pub fn u8(mut self, v: u8) -> Wr {
        self.0.push(v);
        self
    }
    pub fn u16(mut self, v: u16) -> Wr {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    /// A signed 16-bit field; what does not fit is held at its end.
    pub fn i16(self, v: i32) -> Wr {
        self.u16(v.clamp(-32768, 32767) as i16 as u16)
    }
    pub fn u32(mut self, v: u32) -> Wr {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn bytes(mut self, v: &[u8]) -> Wr {
        self.0.extend_from_slice(v);
        self
    }
    pub fn zeros(mut self, n: usize) -> Wr {
        self.0.resize(self.0.len() + n, 0);
        self
    }
    pub fn pad(mut self) -> Wr {
        self.0.resize(pad4(self.0.len()), 0);
        self
    }
}

/// An event of 32 bytes: its code and detail, the sequence number put in when it is sent.
pub fn ev(code: u8, detail: u8) -> Wr {
    Wr(vec![code, detail, 0, 0])
}
