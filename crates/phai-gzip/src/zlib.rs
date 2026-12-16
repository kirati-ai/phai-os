//! zlib (RFC 1950) and gzip (RFC 1952) as streams: [`ZlibReader`] and [`GzipReader`] are a `Read`
//! of the data inside, read from any `Read` (an HTTP body as it arrives), over the same
//! [`InflateReader`](crate::InflateReader). The header is checked before anything is handed out and
//! the check at the end (Adler-32, or CRC-32 and length) before the reader says it is done: a
//! damaged stream ends with an error, never with a quiet "that was all".

use super::inflate::InflateReader;
use super::{deflate_level, Crc32, Error};
use std::io::{self, Read};

/// Adler-32 (RFC 1950 8.2), in pieces: `update` with each piece, `value` at any point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Adler32 {
    a: u32,
    b: u32,
}

impl Default for Adler32 {
    fn default() -> Adler32 {
        Adler32::new()
    }
}

const BASE: u32 = 65521;
/// The most bytes summed before `b` could pass 2^32 (RFC 1950's NMAX).
const NMAX: usize = 5552;

impl Adler32 {
    pub fn new() -> Adler32 {
        Adler32 { a: 1, b: 0 }
    }

    pub fn update(&mut self, bytes: &[u8]) {
        let (mut a, mut b) = (self.a, self.b);
        for piece in bytes.chunks(NMAX) {
            for &x in piece {
                a += x as u32;
                b += a;
            }
            a %= BASE;
            b %= BASE;
        }
        self.a = a;
        self.b = b;
    }

    pub fn value(&self) -> u32 {
        self.b << 16 | self.a
    }
}

/// Adler-32 of `bytes`.
pub fn adler32(bytes: &[u8]) -> u32 {
    let mut s = Adler32::new();
    s.update(bytes);
    s.value()
}

/// A zlib stream (RFC 1950) at the default level: header, DEFLATE, Adler-32.
pub fn zlib(data: &[u8]) -> Vec<u8> {
    zlib_level(data, 6)
}

/// A zlib stream at `level` (0 stored ... 9 smallest); FLEVEL says roughly which.
pub fn zlib_level(data: &[u8], level: u32) -> Vec<u8> {
    let flevel = match level {
        0..=1 => 0u8,
        2..=5 => 1,
        6 => 2,
        _ => 3,
    };
    let cmf = 0x78u8; // deflate, 32 KiB window
    let mut flg = flevel << 6;
    flg += (31 - ((cmf as u16) << 8 | flg as u16) % 31) as u8 % 31;
    let mut out = vec![cmf, flg];
    out.extend(deflate_level(data, level));
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// The data of a zlib stream, at most `limit` bytes; bytes after the stream are refused.
pub fn unzlib(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    read_all(ZlibReader::with_limit(data, limit as u64), limit)
}

/// Reads a reader of this crate to its end; its error back as an `Error`.
pub(crate) fn read_all<R: Read>(mut r: R, limit: usize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        match r.read(&mut buf) {
            Ok(0) => return Ok(out),
            Ok(n) => {
                if out.len() + n > limit {
                    return Err(Error::TooBig);
                }
                out.try_reserve(n).map_err(|_| Error::TooBig)?;
                out.extend_from_slice(&buf[..n]);
            }
            Err(e) => return Err(from_io(e)),
        }
    }
}

pub(crate) fn from_io(e: io::Error) -> Error {
    match e.get_ref().and_then(|x| x.downcast_ref::<Error>()) {
        Some(e) => e.clone(),
        None if e.kind() == io::ErrorKind::UnexpectedEof => Error::Short,
        None => Error::Bad("the source could not be read"),
    }
}

pub(crate) fn to_io(e: Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e)
}

/// True when `b0 b1` begin a zlib stream (RFC 1950 2.2: method 8, window at most 32 KiB, the check
/// bits right); HTTP's "deflate" is zlib, but some servers send raw DEFLATE.
pub fn is_zlib_header(b0: u8, b1: u8) -> bool {
    b0 & 0x0f == 8 && b0 >> 4 <= 7 && ((b0 as u16) << 8 | b1 as u16) % 31 == 0
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ZState {
    Header,
    Body,
    Done,
}

/// zlib as a `Read`: the data of the stream in `src`.
pub struct ZlibReader<R> {
    inf: InflateReader<R>,
    state: ZState,
    /// Raw DEFLATE without the zlib wrapper (HTTP's "deflate" as some servers send it).
    raw: bool,
    sum: Adler32,
    failed: Option<Error>,
}

impl<R: Read> ZlibReader<R> {
    pub fn new(src: R) -> ZlibReader<R> {
        ZlibReader::with_limit(src, u64::MAX)
    }

    /// As `new`, but more than `limit` bytes of output is `Error::TooBig`.
    pub fn with_limit(src: R, limit: u64) -> ZlibReader<R> {
        ZlibReader { inf: InflateReader::with_limit(src, limit), state: ZState::Header, raw: false, sum: Adler32::new(), failed: None }
    }

    /// HTTP's Content-Encoding "deflate": zlib, or raw DEFLATE when the first two bytes are not a
    /// zlib header (RFC 9110 8.4.1.2 says zlib; servers that send raw DEFLATE are met too).
    pub fn http(src: R, limit: u64) -> ZlibReader<R> {
        let mut z = ZlibReader::with_limit(src, limit);
        let head = z.inf.inp.peek(2);
        if head.len() == 2 && !is_zlib_header(head[0], head[1]) {
            z.raw = true;
            z.state = ZState::Body;
        }
        z
    }

    /// True when the stream and its check have been read and everything handed out.
    pub fn is_done(&self) -> bool {
        self.state == ZState::Done
    }

    /// How many bytes have been decoded.
    pub fn total_out(&self) -> u64 {
        self.inf.total_out()
    }

    fn header(&mut self) -> Result<(), Error> {
        let mut h = [0u8; 2];
        self.inf.inp.bytes(&mut h)?;
        if h[0] & 0x0f != 8 {
            return Err(Error::Bad("a compression method other than deflate"));
        }
        if h[0] >> 4 > 7 {
            return Err(Error::Bad("a window over 32 KiB"));
        }
        if ((h[0] as u16) << 8 | h[1] as u16) % 31 != 0 {
            return Err(Error::Bad("the header's check bits"));
        }
        if h[1] & 0x20 != 0 {
            return Err(Error::Bad("a preset dictionary is needed"));
        }
        self.state = ZState::Body;
        Ok(())
    }

    /// Something to hand out, or the end; `Ok(false)` at the end.
    fn fill(&mut self) -> Result<bool, Error> {
        loop {
            match self.state {
                ZState::Done => return Ok(false),
                ZState::Header => self.header()?,
                ZState::Body => {
                    if !self.inf.pending().is_empty() {
                        return Ok(true);
                    }
                    if self.inf.ended() {
                        if !self.raw {
                            self.inf.inp.align();
                            let mut t = [0u8; 4];
                            self.inf.inp.bytes(&mut t)?;
                            if u32::from_be_bytes(t) != self.sum.value() {
                                return Err(Error::Check("Adler-32"));
                            }
                        }
                        self.state = ZState::Done;
                        return Ok(false);
                    }
                    self.inf.step()?;
                }
            }
        }
    }
}

impl<R: Read> Read for ZlibReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if let Some(e) = self.failed.clone() {
            return Err(to_io(e));
        }
        match self.fill() {
            Ok(true) => {
                let p = self.inf.pending();
                let n = buf.len().min(p.len());
                buf[..n].copy_from_slice(&p[..n]);
                self.sum.update(&p[..n]);
                self.inf.handed_out(n);
                Ok(n)
            }
            Ok(false) => Ok(0),
            Err(e) => {
                self.failed = Some(e.clone());
                Err(self.inf.inp.io_err.take().unwrap_or_else(|| to_io(e)))
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GState {
    Header,
    Body,
    /// After a member: another one, padding, or the end.
    Between,
    Done,
}

/// gzip as a `Read`: every member of the file in `src`, joined (RFC 1952 2.2).
pub struct GzipReader<R> {
    inf: InflateReader<R>,
    state: GState,
    crc: Crc32,
    member_out: u64,
    failed: Option<Error>,
}

impl<R: Read> GzipReader<R> {
    pub fn new(src: R) -> GzipReader<R> {
        GzipReader::with_limit(src, u64::MAX)
    }

    /// As `new`, but more than `limit` bytes of output is `Error::TooBig`.
    pub fn with_limit(src: R, limit: u64) -> GzipReader<R> {
        GzipReader { inf: InflateReader::with_limit(src, limit), state: GState::Header, crc: Crc32::new(), member_out: 0, failed: None }
    }

    pub fn is_done(&self) -> bool {
        self.state == GState::Done
    }

    pub fn total_out(&self) -> u64 {
        self.inf.total_out()
    }

    /// The member header (RFC 1952 2.3), every field read and none kept; the header CRC checked.
    fn header(&mut self) -> Result<(), Error> {
        let inp = &mut self.inf.inp;
        let mut h = [0u8; 10];
        inp.bytes(&mut h)?;
        if h[0] != 0x1f || h[1] != 0x8b {
            return Err(Error::Bad("not gzip (no 1f 8b)"));
        }
        if h[2] != 8 {
            return Err(Error::Bad("a compression method other than deflate"));
        }
        let flg = h[3];
        if flg & 0xe0 != 0 {
            return Err(Error::Bad("reserved flag bits set"));
        }
        let mut crc = Crc32::new();
        crc.update(&h);
        if flg & 4 != 0 {
            let mut x = [0u8; 2];
            inp.bytes(&mut x)?;
            crc.update(&x);
            let mut n = u16::from_le_bytes(x) as usize;
            let mut piece = [0u8; 256];
            while n > 0 {
                let k = n.min(piece.len());
                inp.bytes(&mut piece[..k])?;
                crc.update(&piece[..k]);
                n -= k;
            }
        }
        for flag in [8u8, 16] {
            if flg & flag != 0 {
                // a name or a comment, to its zero byte (no limit is needed: nothing is kept)
                loop {
                    let mut b = [0u8];
                    inp.bytes(&mut b)?;
                    crc.update(&b);
                    if b[0] == 0 {
                        break;
                    }
                }
            }
        }
        if flg & 2 != 0 {
            let mut x = [0u8; 2];
            inp.bytes(&mut x)?;
            if u16::from_le_bytes(x) != (crc.value() & 0xffff) as u16 {
                return Err(Error::Check("header CRC"));
            }
        }
        self.crc = Crc32::new();
        self.member_out = 0;
        self.state = GState::Body;
        Ok(())
    }

    fn fill(&mut self) -> Result<bool, Error> {
        loop {
            match self.state {
                GState::Done => return Ok(false),
                GState::Header => self.header()?,
                GState::Body => {
                    if !self.inf.pending().is_empty() {
                        return Ok(true);
                    }
                    if self.inf.ended() {
                        self.inf.inp.align();
                        let mut t = [0u8; 8];
                        self.inf.inp.bytes(&mut t)?;
                        if u32::from_le_bytes([t[0], t[1], t[2], t[3]]) != self.crc.value() {
                            return Err(Error::Check("CRC-32"));
                        }
                        if u32::from_le_bytes([t[4], t[5], t[6], t[7]]) != self.member_out as u32 {
                            return Err(Error::Check("length"));
                        }
                        self.state = GState::Between;
                        continue;
                    }
                    self.inf.step()?;
                }
                GState::Between => {
                    // another member, or the end (padding after the last member is ignored, as
                    // gzip and gunzip() do)
                    let next = self.inf.inp.peek(2);
                    if next.len() == 2 && next[0] == 0x1f && next[1] == 0x8b {
                        self.inf.restart();
                        self.state = GState::Header;
                    } else {
                        self.state = GState::Done;
                        return Ok(false);
                    }
                }
            }
        }
    }
}

impl<R: Read> Read for GzipReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if let Some(e) = self.failed.clone() {
            return Err(to_io(e));
        }
        match self.fill() {
            Ok(true) => {
                let p = self.inf.pending();
                let n = buf.len().min(p.len());
                buf[..n].copy_from_slice(&p[..n]);
                self.crc.update(&p[..n]);
                self.member_out += n as u64;
                self.inf.handed_out(n);
                Ok(n)
            }
            Ok(false) => Ok(0),
            Err(e) => {
                self.failed = Some(e.clone());
                Err(self.inf.inp.io_err.take().unwrap_or_else(|| to_io(e)))
            }
        }
    }
}
