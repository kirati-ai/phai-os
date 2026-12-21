//! zlib (RFC 1950) and gzip (RFC 1952) as streams: [`ZlibReader`] and [`GzipReader`] are a `Read`
//! of the data inside, read from any `Read` (an HTTP body as it arrives), over the same
//! [`InflateReader`](crate::InflateReader). The header is checked before anything is handed out and
//! the check at the end (Adler-32, or CRC-32 and length) before the reader says it is done: a
//! damaged stream ends with an error, never with a quiet "that was all".

use super::inflate::{would_block, InflateReader, Input};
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

/// A zlib stream's two header bytes for `level`: deflate, a 32 KiB window, no dictionary, FLEVEL
/// saying roughly which level, the check bits making it a multiple of 31.
pub(crate) fn zlib_header(level: u32) -> [u8; 2] {
    let flevel = match level {
        0..=1 => 0u8,
        2..=5 => 1,
        6 => 2,
        _ => 3,
    };
    let cmf = 0x78u8;
    let mut flg = flevel << 6;
    flg += (31 - ((cmf as u16) << 8 | flg as u16) % 31) as u8 % 31;
    [cmf, flg]
}

/// A zlib stream at `level` (0 stored ... 9 smallest); FLEVEL says roughly which.
pub fn zlib_level(data: &[u8], level: u32) -> Vec<u8> {
    let mut out = zlib_header(level).to_vec();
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
    b0 & 0x0f == 8 && b0 >> 4 <= 7 && ((b0 as u16) << 8 | b1 as u16).is_multiple_of(31)
}

/// The next two bytes without taking them, and how many there are (fewer at the end, or when the
/// source has nothing yet).
fn peek2<R: Read>(inp: &mut Input<R>) -> ([u8; 2], usize) {
    let p = inp.peek(2);
    let mut b = [0u8; 2];
    b[..p.len()].copy_from_slice(p);
    (b, p.len())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ZState {
    /// HTTP's "deflate": zlib or raw DEFLATE, told by the first two bytes once they have come.
    Detect,
    Header,
    Body,
    Done,
}

/// What `fill` found.
#[derive(PartialEq, Eq)]
enum Fill {
    /// Bytes to hand out.
    Data,
    /// The end.
    End,
    /// The source has nothing yet.
    Starved,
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
    /// zlib header (RFC 9110 8.4.1.2 says zlib; servers that send raw DEFLATE are met too). The
    /// bytes are looked at when they come, so a source that has nothing yet is no different.
    pub fn http(src: R, limit: u64) -> ZlibReader<R> {
        let mut z = ZlibReader::with_limit(src, limit);
        z.state = ZState::Detect;
        z
    }

    /// Raw DEFLATE (RFC 1951) with no wrapper and no check: the Compression Streams' "deflate-raw".
    pub fn raw(src: R, limit: u64) -> ZlibReader<R> {
        let mut z = ZlibReader::with_limit(src, limit);
        z.raw = true;
        z.state = ZState::Body;
        z
    }

    /// True when the stream and its check have been read and everything handed out.
    pub fn is_done(&self) -> bool {
        self.state == ZState::Done
    }

    /// How many bytes of the source the stream used (after its end: exactly its length).
    pub fn bytes_used(&self) -> u64 {
        self.inf.bytes_used()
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
        if !((h[0] as u16) << 8 | h[1] as u16).is_multiple_of(31) {
            return Err(Error::Bad("the header's check bits"));
        }
        if h[1] & 0x20 != 0 {
            return Err(Error::Bad("a preset dictionary is needed"));
        }
        self.state = ZState::Body;
        Ok(())
    }

    /// The Adler-32 after the data (none for raw DEFLATE).
    fn trailer(&mut self) -> Result<(), Error> {
        if !self.raw {
            self.inf.inp.align();
            let mut t = [0u8; 4];
            self.inf.inp.bytes(&mut t)?;
            if u32::from_be_bytes(t) != self.sum.value() {
                return Err(Error::Check("Adler-32"));
            }
        }
        self.state = ZState::Done;
        Ok(())
    }

    /// Something to hand out, the end, or nothing yet.
    fn fill(&mut self) -> Result<Fill, Error> {
        loop {
            // what is decoded goes out before anything waits for input
            if self.state == ZState::Body && !self.inf.pending().is_empty() {
                return Ok(Fill::Data);
            }
            if !self.inf.inp.ready() {
                return Ok(Fill::Starved);
            }
            match self.state {
                ZState::Done => return Ok(Fill::End),
                ZState::Detect => {
                    let (head, n) = peek2(&mut self.inf.inp);
                    if n < 2 && self.inf.inp.starved && !self.inf.inp.eof() {
                        self.inf.inp.stalled = true;
                        return Ok(Fill::Starved);
                    }
                    if n == 2 && !is_zlib_header(head[0], head[1]) {
                        self.raw = true;
                        self.state = ZState::Body;
                    } else {
                        self.state = ZState::Header;
                    }
                }
                ZState::Header => {
                    let cp = self.inf.inp.checkpoint();
                    let r = self.header();
                    if self.inf.inp.settle(cp, r, None)?.is_none() {
                        return Ok(Fill::Starved);
                    }
                }
                ZState::Body => {
                    if !self.inf.pending().is_empty() {
                        return Ok(Fill::Data);
                    }
                    if self.inf.ended() {
                        let cp = self.inf.inp.checkpoint();
                        let r = self.trailer();
                        if self.inf.inp.settle(cp, r, None)?.is_none() {
                            return Ok(Fill::Starved);
                        }
                        continue;
                    }
                    self.inf.step()?;
                    if self.inf.pending().is_empty() && self.inf.inp.stalled {
                        return Ok(Fill::Starved);
                    }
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
        self.inf.inp.begin();
        match self.fill() {
            Ok(Fill::Data) => {
                let p = self.inf.pending();
                let n = buf.len().min(p.len());
                buf[..n].copy_from_slice(&p[..n]);
                self.sum.update(&p[..n]);
                self.inf.handed_out(n);
                Ok(n)
            }
            Ok(Fill::End) => Ok(0),
            Ok(Fill::Starved) => Err(would_block()),
            Err(e) => {
                self.failed = Some(e.clone());
                Err(self.inf.inp.io_err.take().unwrap_or_else(|| to_io(e)))
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GState {
    /// The ten bytes every member begins with.
    Header,
    /// FEXTRA's length, then its bytes.
    ExtraLen,
    Extra(u16),
    /// FNAME and FCOMMENT, each to its zero byte (no limit is needed: nothing is kept).
    Name,
    Comment,
    /// FHCRC.
    HeaderCrc,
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
    /// One member only: the end comes right after it, and what follows is not read.
    single: bool,
    /// The member header's flags, and the CRC of the header so far (for FHCRC).
    flg: u8,
    hcrc: Crc32,
    failed: Option<Error>,
}

impl<R: Read> GzipReader<R> {
    pub fn new(src: R) -> GzipReader<R> {
        GzipReader::with_limit(src, u64::MAX)
    }

    /// As `new`, but more than `limit` bytes of output is `Error::TooBig`.
    pub fn with_limit(src: R, limit: u64) -> GzipReader<R> {
        GzipReader { inf: InflateReader::with_limit(src, limit), state: GState::Header, crc: Crc32::new(), member_out: 0, single: false, flg: 0, hcrc: Crc32::new(), failed: None }
    }

    /// One gzip member and nothing after it is read (the Compression Streams' "gzip": what follows
    /// the member is the caller's to refuse).
    pub fn single(src: R, limit: u64) -> GzipReader<R> {
        let mut g = GzipReader::with_limit(src, limit);
        g.single = true;
        g
    }

    /// How many bytes of the source the stream used (after its end: exactly its length).
    pub fn bytes_used(&self) -> u64 {
        self.inf.bytes_used()
    }

    pub fn is_done(&self) -> bool {
        self.state == GState::Done
    }

    pub fn total_out(&self) -> u64 {
        self.inf.total_out()
    }

    /// The state after the header field `after` (RFC 1952 2.3: FEXTRA, FNAME, FCOMMENT, FHCRC).
    fn next_field(&self, after: GState) -> GState {
        let order = [(GState::ExtraLen, 4u8), (GState::Name, 8), (GState::Comment, 16), (GState::HeaderCrc, 2)];
        let from = match after {
            GState::Header => 0,
            GState::ExtraLen | GState::Extra(_) => 1,
            GState::Name => 2,
            GState::Comment => 3,
            _ => 4,
        };
        order[from..].iter().find(|(_, f)| self.flg & f != 0).map_or(GState::Body, |(s, _)| *s)
    }

    /// One piece of the member header (RFC 1952 2.3), every field read and none kept; the header
    /// CRC checked. Each piece is a few bytes, so a header of any length is read as it comes.
    fn header_piece(&mut self) -> Result<(), Error> {
        let inp = &mut self.inf.inp;
        match self.state {
            GState::Header => {
                let mut h = [0u8; 10];
                inp.bytes(&mut h)?;
                if h[0] != 0x1f || h[1] != 0x8b {
                    return Err(Error::Bad("not gzip (no 1f 8b)"));
                }
                if h[2] != 8 {
                    return Err(Error::Bad("a compression method other than deflate"));
                }
                if h[3] & 0xe0 != 0 {
                    return Err(Error::Bad("reserved flag bits set"));
                }
                self.flg = h[3];
                self.hcrc = Crc32::new();
                self.hcrc.update(&h);
            }
            GState::ExtraLen => {
                let mut x = [0u8; 2];
                inp.bytes(&mut x)?;
                self.hcrc.update(&x);
                self.state = GState::Extra(u16::from_le_bytes(x));
                return Ok(());
            }
            GState::Extra(left) => {
                if left > 0 {
                    let mut piece = [0u8; 256];
                    let k = (left as usize).min(piece.len()).min(inp.available().max(1));
                    inp.bytes(&mut piece[..k])?;
                    self.hcrc.update(&piece[..k]);
                    self.state = GState::Extra(left - k as u16);
                    return Ok(());
                }
            }
            GState::Name | GState::Comment => {
                let mut b = [0u8];
                inp.bytes(&mut b)?;
                self.hcrc.update(&b);
                if b[0] != 0 {
                    return Ok(());
                }
            }
            GState::HeaderCrc => {
                let mut x = [0u8; 2];
                inp.bytes(&mut x)?;
                if u16::from_le_bytes(x) != (self.hcrc.value() & 0xffff) as u16 {
                    return Err(Error::Check("header CRC"));
                }
            }
            _ => unreachable!("header_piece outside the header"),
        }
        self.state = self.next_field(self.state);
        if self.state == GState::Body {
            self.crc = Crc32::new();
            self.member_out = 0;
        }
        Ok(())
    }

    /// The CRC-32 and length after a member's data.
    fn trailer(&mut self) -> Result<(), Error> {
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
        Ok(())
    }

    fn fill(&mut self) -> Result<Fill, Error> {
        loop {
            // what is decoded goes out before anything waits for input
            if self.state == GState::Body && !self.inf.pending().is_empty() {
                return Ok(Fill::Data);
            }
            if !self.inf.inp.ready() {
                return Ok(Fill::Starved);
            }
            match self.state {
                GState::Done => return Ok(Fill::End),
                GState::Header | GState::ExtraLen | GState::Extra(_) | GState::Name | GState::Comment | GState::HeaderCrc => {
                    let cp = self.inf.inp.checkpoint();
                    let r = self.header_piece();
                    if self.inf.inp.settle(cp, r, None)?.is_none() {
                        return Ok(Fill::Starved);
                    }
                }
                GState::Body => {
                    if !self.inf.pending().is_empty() {
                        return Ok(Fill::Data);
                    }
                    if self.inf.ended() {
                        let cp = self.inf.inp.checkpoint();
                        let r = self.trailer();
                        if self.inf.inp.settle(cp, r, None)?.is_none() {
                            return Ok(Fill::Starved);
                        }
                        continue;
                    }
                    self.inf.step()?;
                    if self.inf.pending().is_empty() && self.inf.inp.stalled {
                        return Ok(Fill::Starved);
                    }
                }
                GState::Between if self.single => {
                    self.state = GState::Done;
                    return Ok(Fill::End);
                }
                GState::Between => {
                    // another member, or the end (padding after the last member is ignored, as
                    // gzip and gunzip() do); on a source with nothing yet, wait to see which
                    let (next, n) = peek2(&mut self.inf.inp);
                    if n < 2 && self.inf.inp.starved && !self.inf.inp.eof() {
                        self.inf.inp.stalled = true;
                        return Ok(Fill::Starved);
                    }
                    if n == 2 && next[0] == 0x1f && next[1] == 0x8b {
                        self.inf.restart();
                        self.state = GState::Header;
                    } else {
                        self.state = GState::Done;
                        return Ok(Fill::End);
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
        self.inf.inp.begin();
        match self.fill() {
            Ok(Fill::Data) => {
                let p = self.inf.pending();
                let n = buf.len().min(p.len());
                buf[..n].copy_from_slice(&p[..n]);
                self.crc.update(&p[..n]);
                self.member_out += n as u64;
                self.inf.handed_out(n);
                Ok(n)
            }
            Ok(Fill::End) => Ok(0),
            Ok(Fill::Starved) => Err(would_block()),
            Err(e) => {
                self.failed = Some(e.clone());
                Err(self.inf.inp.io_err.take().unwrap_or_else(|| to_io(e)))
            }
        }
    }
}
