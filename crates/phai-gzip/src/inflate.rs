//! The decompressor, streaming: [`InflateReader`] reads DEFLATE (RFC 1951) from any `Read` and is
//! a `Read` itself. Memory is fixed: a 64 KiB input buffer and a 128 KiB output buffer that keeps
//! the last 32 KiB as the window, however large the data is. Codes are read with a table of 10
//! bits and a canonical bit-by-bit walk for the longer ones (3.2.2). Broken data is an `Error`,
//! never a panic; `with_limit` stops a bomb.

use super::{Error, DIST_BASE, DIST_EXTRA, LEN_BASE, LEN_EXTRA};
use std::io::{self, Read};

const FAST: u32 = 10;
pub(crate) const IN_CAP: usize = 1 << 16;
const OUT_CAP: usize = 1 << 17;
const WINDOW: usize = 32768;

/// A canonical Huffman code (3.2.2) for decoding.
struct Table {
    fast: [u16; 1 << FAST],
    count: [u16; 16],
    symbol: [u16; 288],
}

impl Table {
    fn new() -> Box<Table> {
        Box::new(Table { fast: [0; 1 << FAST], count: [0; 16], symbol: [0; 288] })
    }

    fn build(&mut self, lengths: &[u8]) -> Result<(), Error> {
        self.fast.fill(0);
        self.count = [0; 16];
        for &l in lengths {
            self.count[l as usize] += 1;
        }
        self.count[0] = 0;
        // over-subscribed codes are refused; an incomplete code is allowed (one-code distances)
        let mut left: i32 = 1;
        for &c in self.count.iter().skip(1) {
            left = (left << 1) - c as i32;
            if left < 0 {
                return Err(Error::Bad("an over-subscribed Huffman code"));
            }
        }
        let mut offs = [0u16; 17];
        let mut next = [0u32; 17];
        let mut code = 0u32;
        for l in 1..16 {
            offs[l + 1] = offs[l] + self.count[l];
            code = (code + self.count[l - 1] as u32) << 1;
            next[l] = code;
        }
        for (s, &l) in lengths.iter().enumerate() {
            if l == 0 {
                continue;
            }
            let l = l as usize;
            self.symbol[offs[l] as usize] = s as u16;
            offs[l] += 1;
            if l as u32 <= FAST {
                let rev = ((next[l] as u16).reverse_bits() >> (16 - l)) as usize;
                let mut k = rev;
                while k < 1 << FAST {
                    self.fast[k] = (s as u16) << 4 | l as u16;
                    k += 1 << l;
                }
            }
            next[l] += 1;
        }
        Ok(())
    }

    /// (symbol, code length) from the next bits, the first one lowest.
    #[inline]
    fn decode(&self, bits: u64) -> Result<(u16, u32), Error> {
        let e = self.fast[(bits & ((1 << FAST) - 1)) as usize];
        if e != 0 {
            return Ok((e >> 4, (e & 15) as u32));
        }
        // longer codes (or none): codes are read from their highest bit
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16usize {
            code |= ((bits >> (len - 1)) & 1) as i32;
            let count = self.count[len] as i32;
            if code - count < first {
                return Ok((self.symbol[(index + (code - first)) as usize], len as u32));
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err(Error::Bad("a code not in its table"))
    }
}

/// The input side: a buffer filled from the source, and a bit buffer over it. Bits are read low
/// first (RFC 1951 3.1.1, RFC 7932 2); the bits above `nbits` are zero or the input's next bits.
/// Brotli, zlib and Zstandard read through it too.
pub(crate) struct Input<R> {
    pub(crate) src: R,
    buf: Box<[u8]>,
    at: usize,
    end: usize,
    /// Bytes taken from the source so far.
    fed: u64,
    eof: bool,
    pub(crate) io_err: Option<io::Error>,
    pub(crate) bitbuf: u64,
    pub(crate) nbits: u32,
}

impl<R: Read> Input<R> {
    pub(crate) fn new(src: R) -> Input<R> {
        Input { src, buf: vec![0; IN_CAP + 8].into_boxed_slice(), at: 0, end: 0, fed: 0, eof: false, io_err: None, bitbuf: 0, nbits: 0 }
    }

    /// Drops the bits up to the next byte boundary; true when they were all zero.
    pub(crate) fn align(&mut self) -> bool {
        let n = self.nbits % 8;
        let zero = self.bitbuf & ((1u64 << n) - 1) == 0;
        self.bitbuf >>= n;
        self.nbits -= n;
        zero
    }

    /// Fills `dst` with the next whole bytes; the bits read so far must end on a byte boundary.
    pub(crate) fn bytes(&mut self, dst: &mut [u8]) -> Result<(), Error> {
        debug_assert!(self.nbits % 8 == 0);
        let mut i = 0;
        while i < dst.len() && self.nbits >= 8 {
            dst[i] = self.bitbuf as u8;
            self.bitbuf >>= 8;
            self.nbits -= 8;
            i += 1;
        }
        if i == dst.len() {
            self.bitbuf &= (1u64 << self.nbits) - 1;
            return Ok(());
        }
        // the bit buffer is empty: what lies above its bits is input, taken from the buffer now
        self.bitbuf = 0;
        self.nbits = 0;
        while i < dst.len() {
            if self.at == self.end {
                self.more();
                if self.at == self.end {
                    return Err(Error::Short);
                }
            }
            let k = (dst.len() - i).min(self.end - self.at);
            dst[i..i + k].copy_from_slice(&self.buf[self.at..self.at + k]);
            self.at += k;
            i += k;
        }
        Ok(())
    }

    /// Skips `n` whole bytes (on a byte boundary), however many, in no more memory.
    pub(crate) fn skip(&mut self, mut n: u64) -> Result<(), Error> {
        let mut scratch = [0u8; 256];
        while n > 0 {
            let k = n.min(scratch.len() as u64) as usize;
            self.bytes(&mut scratch[..k])?;
            n -= k as u64;
        }
        Ok(())
    }

    /// True when nothing is left: no whole byte in the bit buffer and the source has ended.
    pub(crate) fn at_end(&mut self) -> bool {
        if self.nbits >= 8 {
            return false;
        }
        if self.at == self.end {
            self.more();
        }
        self.at == self.end
    }

    /// The next `n` (at most 8) bytes without taking them, fewer if the source ends first; the
    /// bits read so far must be none.
    pub(crate) fn peek(&mut self, n: usize) -> &[u8] {
        debug_assert!(self.nbits % 8 == 0 && n <= 8);
        self.unread();
        if self.end - self.at < n {
            self.more();
        }
        &self.buf[self.at..self.end.min(self.at + n)]
    }

    /// Puts the whole bytes of the bit buffer back in front of the input buffer (they came from
    /// just before `at`, so this writes them where they were).
    fn unread(&mut self) {
        let k = (self.nbits / 8) as usize;
        if k == 0 {
            return;
        }
        if self.at < k {
            self.buf.copy_within(self.at..self.end, k);
            self.end += k - self.at;
            self.at = k;
        }
        self.at -= k;
        for i in 0..k {
            self.buf[self.at + i] = (self.bitbuf >> (8 * i)) as u8;
        }
        self.bitbuf = 0;
        self.nbits = 0;
    }

    /// Moves what is left to the front and reads more, until 8 bytes are there or the source ends.
    pub(crate) fn more(&mut self) {
        self.buf.copy_within(self.at..self.end, 0);
        self.end -= self.at;
        self.at = 0;
        while self.end < 8 && !self.eof {
            match self.src.read(&mut self.buf[self.end..IN_CAP]) {
                Ok(0) => self.eof = true,
                Ok(n) => {
                    self.end += n;
                    self.fed += n as u64;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => {
                    self.io_err = Some(e);
                    self.eof = true;
                }
            }
        }
    }

    /// At least 56 bits in the bit buffer, unless the input has ended.
    #[inline]
    pub(crate) fn refill(&mut self) {
        if self.end - self.at < 8 {
            self.more();
        }
        if self.end - self.at >= 8 {
            let v = u64::from_le_bytes(self.buf[self.at..self.at + 8].try_into().unwrap());
            self.bitbuf |= v << self.nbits;
            self.at += ((63 - self.nbits) >> 3) as usize;
            self.nbits |= 56;
        } else {
            while self.nbits <= 56 && self.at < self.end {
                self.bitbuf |= (self.buf[self.at] as u64) << self.nbits;
                self.at += 1;
                self.nbits += 8;
            }
        }
    }

    #[inline]
    pub(crate) fn consume(&mut self, n: u32) -> Result<(), Error> {
        if n > self.nbits {
            return Err(Error::Short);
        }
        self.bitbuf >>= n;
        self.nbits -= n;
        Ok(())
    }

    /// `n` (at most 32) bits, the first one read the lowest (3.1.1).
    #[inline]
    pub(crate) fn get(&mut self, n: u32) -> Result<u32, Error> {
        if self.nbits < n {
            self.refill();
        }
        let v = (self.bitbuf & ((1u64 << n) - 1)) as u32;
        self.consume(n)?;
        Ok(v)
    }

    /// Bytes of the source not used yet (the whole bytes still in the bit buffer count as unused).
    pub(crate) fn unused(&self) -> u64 {
        (self.end - self.at) as u64 + (self.nbits / 8) as u64
    }

    /// Bytes taken from the source so far.
    pub(crate) fn fed(&self) -> u64 {
        self.fed
    }
}

#[derive(Clone, Copy)]
enum State {
    Header,
    Stored(usize),
    Codes,
    Done,
}

/// DEFLATE as a `Read`: the decompressed bytes of the stream in `src`.
pub struct InflateReader<R> {
    pub(crate) inp: Input<R>,
    out: Vec<u8>,
    pos: usize,
    len: usize,
    /// Total bytes decoded minus `len` (wraps): the place of `out[0]` in the whole output.
    origin: u64,
    limit: u64,
    /// The place in the whole output where this stream began: distances never reach before it
    /// (a gzip member after another one starts afresh).
    floor: u64,
    last: bool,
    state: State,
    lit: Box<Table>,
    dist: Box<Table>,
    failed: Option<Error>,
    /// Blocks seen of each kind (stored, fixed, dynamic), for the tests.
    #[cfg(test)]
    pub(crate) kinds: [usize; 3],
}

fn io_error(e: Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e)
}

impl<R: Read> InflateReader<R> {
    /// Reads the stream in `src`, with no limit on the output.
    pub fn new(src: R) -> InflateReader<R> {
        InflateReader::with_limit(src, u64::MAX)
    }

    /// As `new`, but more than `limit` bytes of output is `Error::TooBig` (a "zip bomb" stops here).
    pub fn with_limit(src: R, limit: u64) -> InflateReader<R> {
        InflateReader {
            inp: Input::new(src),
            out: vec![0; OUT_CAP],
            pos: 0,
            len: 0,
            origin: 0,
            limit,
            floor: 0,
            last: false,
            state: State::Header,
            lit: Table::new(),
            dist: Table::new(),
            failed: None,
            #[cfg(test)]
            kinds: [0; 3],
        }
    }

    /// True when the last block has been read and everything has been handed out.
    pub fn is_done(&self) -> bool {
        matches!(self.state, State::Done) && self.pos == self.len
    }

    /// How many bytes of the source the stream used (after the end of the stream: exactly its
    /// length; the source itself may have been read further).
    pub fn bytes_used(&self) -> u64 {
        self.inp.fed - self.inp.unused()
    }

    /// How many bytes have been decoded.
    pub fn total_out(&self) -> u64 {
        self.origin.wrapping_add(self.len as u64)
    }

    /// The source back.
    pub fn into_inner(self) -> R {
        self.inp.src
    }

    /// True when the last block has been decoded (some of it may not be handed out yet).
    pub(crate) fn ended(&self) -> bool {
        matches!(self.state, State::Done)
    }

    /// Starts another DEFLATE stream after this one, in the same output: its distances cannot
    /// reach into what came before.
    pub(crate) fn restart(&mut self) {
        self.floor = self.total_out();
        self.last = false;
        self.state = State::Header;
    }

    /// The bytes waiting to be handed out.
    pub(crate) fn pending(&self) -> &[u8] {
        &self.out[self.pos..self.len]
    }

    /// Marks `n` of the waiting bytes as handed out.
    pub(crate) fn handed_out(&mut self, n: usize) {
        self.pos += n;
    }

    /// Decodes until there is something to hand out or the stream is done; nothing may be waiting.
    pub(crate) fn step(&mut self) -> Result<(), Error> {
        debug_assert!(self.pos == self.len);
        self.advance()
    }

    /// Decodes until there is something to hand out or the stream is done. `pos == len` on entry.
    fn advance(&mut self) -> Result<(), Error> {
        if self.len + MAX_STEP > OUT_CAP {
            let keep = self.len.min(WINDOW);
            self.out.copy_within(self.len - keep..self.len, 0);
            self.origin = self.origin.wrapping_add((self.len - keep) as u64);
            self.len = keep;
            self.pos = keep;
        }
        let start = self.len;
        loop {
            match self.state {
                State::Done => return Ok(()),
                State::Header => self.header()?,
                State::Stored(left) => self.stored(left)?,
                State::Codes => self.codes()?,
            }
            if self.len > start {
                return Ok(());
            }
        }
    }

    fn after_block(&mut self) {
        self.state = if self.last { State::Done } else { State::Header };
    }

    fn header(&mut self) -> Result<(), Error> {
        self.last = self.inp.get(1)? == 1;
        let kind = self.inp.get(2)?;
        #[cfg(test)]
        if kind < 3 {
            self.kinds[kind as usize] += 1;
        }
        match kind {
            0 => {
                let drop = self.inp.nbits % 8;
                self.inp.consume(drop)?;
                let len = self.inp.get(16)? as u16;
                let nlen = self.inp.get(16)? as u16;
                if len != !nlen {
                    return Err(Error::Bad("a stored length and its complement differ"));
                }
                self.state = State::Stored(len as usize);
            }
            1 => {
                let mut l = [8u8; 288];
                l[144..256].fill(9);
                l[256..280].fill(7);
                self.lit.build(&l)?;
                self.dist.build(&[5u8; 30])?;
                self.state = State::Codes;
            }
            2 => {
                self.dynamic()?;
                self.state = State::Codes;
            }
            _ => return Err(Error::Bad("block type 3")),
        }
        Ok(())
    }

    /// The dynamic tables of a type-2 block (3.2.7).
    fn dynamic(&mut self) -> Result<(), Error> {
        let hlit = self.inp.get(5)? as usize + 257;
        let hdist = self.inp.get(5)? as usize + 1;
        let hclen = self.inp.get(4)? as usize + 4;
        if hlit > 286 || hdist > 30 {
            return Err(Error::Bad("too many lengths"));
        }
        const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
        let mut cl = [0u8; 19];
        for &o in ORDER.iter().take(hclen) {
            cl[o] = self.inp.get(3)? as u8;
        }
        let mut clh = Table::new();
        clh.build(&cl)?;
        let mut lengths = [0u8; 286 + 30];
        let total = hlit + hdist;
        let mut n = 0;
        while n < total {
            self.inp.refill();
            let (sym, l) = clh.decode(self.inp.bitbuf)?;
            self.inp.consume(l)?;
            let (value, repeat) = match sym {
                0..=15 => (sym as u8, 1),
                16 => {
                    if n == 0 {
                        return Err(Error::Bad("a repeat with nothing before it"));
                    }
                    (lengths[n - 1], 3 + self.inp.get(2)? as usize)
                }
                17 => (0, 3 + self.inp.get(3)? as usize),
                _ => (0, 11 + self.inp.get(7)? as usize),
            };
            if n + repeat > total {
                return Err(Error::Bad("lengths run past their count"));
            }
            lengths[n..n + repeat].fill(value);
            n += repeat;
        }
        if lengths[256] == 0 {
            return Err(Error::Bad("no end-of-block code"));
        }
        self.lit.build(&lengths[..hlit])?;
        self.dist.build(&lengths[hlit..total])?;
        Ok(())
    }

    fn stored(&mut self, mut left: usize) -> Result<(), Error> {
        let room = OUT_CAP - self.len;
        let want = left.min(room);
        if self.total_out().checked_add(want as u64).is_none_or(|t| t > self.limit) {
            return Err(Error::TooBig);
        }
        let mut n = want;
        while n > 0 {
            if self.inp.nbits >= 8 {
                self.out[self.len] = self.inp.bitbuf as u8;
                self.inp.bitbuf >>= 8;
                self.inp.nbits -= 8;
                self.len += 1;
                n -= 1;
            } else {
                // the bit buffer is empty of whole bytes: what lies above its bits is input
                self.inp.bitbuf = 0;
                self.inp.nbits = 0;
                if self.inp.at == self.inp.end {
                    self.inp.more();
                    if self.inp.at == self.inp.end {
                        return Err(Error::Short);
                    }
                }
                let k = n.min(self.inp.end - self.inp.at);
                self.out[self.len..self.len + k].copy_from_slice(&self.inp.buf[self.inp.at..self.inp.at + k]);
                self.inp.at += k;
                self.len += k;
                n -= k;
            }
        }
        left -= want;
        if left == 0 {
            // what lies above the bits of the buffer is input not taken yet: keep it out of it
            self.inp.bitbuf &= (1u64 << self.inp.nbits) - 1;
            self.after_block();
        } else {
            self.state = State::Stored(left);
        }
        Ok(())
    }

    /// Literals and matches of a Huffman block, until the buffer is nearly full or the block ends.
    fn codes(&mut self) -> Result<(), Error> {
        let Self { inp, out, len, origin, limit, floor, lit, dist, .. } = self;
        let mut end_of_block = false;
        while *len + MAX_STEP <= OUT_CAP {
            inp.refill();
            let (sym, l) = lit.decode(inp.bitbuf)?;
            inp.consume(l)?;
            if sym < 256 {
                if origin.wrapping_add(*len as u64) >= *limit {
                    return Err(Error::TooBig);
                }
                out[*len] = sym as u8;
                *len += 1;
                continue;
            }
            if sym == 256 {
                end_of_block = true;
                break;
            }
            let i = (sym - 257) as usize;
            if i >= 29 {
                return Err(Error::Bad("a length code over 285"));
            }
            let extra = LEN_EXTRA[i] as u32;
            let length = LEN_BASE[i] as usize + (inp.bitbuf & ((1 << extra) - 1)) as usize;
            inp.consume(extra)?;
            let (ds, l) = dist.decode(inp.bitbuf)?;
            inp.consume(l)?;
            let ds = ds as usize;
            if ds >= 30 {
                return Err(Error::Bad("a distance code over 29"));
            }
            let extra = DIST_EXTRA[ds] as u32;
            let d = DIST_BASE[ds] as usize + (inp.bitbuf & ((1 << extra) - 1)) as usize;
            inp.consume(extra)?;
            let so_far = origin.wrapping_add(*len as u64);
            if d as u64 > so_far.wrapping_sub(*floor) {
                return Err(Error::Bad("a distance before the start"));
            }
            if so_far.checked_add(length as u64).is_none_or(|t| t > *limit) {
                return Err(Error::TooBig);
            }
            // d <= so_far and d <= 32768, and 32 KiB of history is always kept: d <= len
            let from = *len - d;
            if d == 1 {
                let b = out[from];
                out[*len..*len + length].fill(b);
            } else if d >= length {
                out.copy_within(from..from + length, *len);
            } else {
                // overlapping: the pattern of d bytes repeats; copy it in doubling pieces
                let mut done = 0;
                let mut piece = d;
                while done < length {
                    let c = piece.min(length - done);
                    out.copy_within(from..from + c, *len + done);
                    done += c;
                    piece = done;
                }
            }
            *len += length;
        }
        if end_of_block {
            self.after_block();
        }
        Ok(())
    }
}

/// The most one step of `codes` adds to the output (a match of 258).
const MAX_STEP: usize = 258;

impl<R: Read> Read for InflateReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.pos < self.len {
                let n = buf.len().min(self.len - self.pos);
                buf[..n].copy_from_slice(&self.out[self.pos..self.pos + n]);
                self.pos += n;
                return Ok(n);
            }
            if let Some(e) = self.failed.clone() {
                return Err(self.inp.io_err.take().unwrap_or_else(|| io_error(e)));
            }
            if matches!(self.state, State::Done) {
                return Ok(0);
            }
            if let Err(e) = self.advance() {
                if let Some(io) = self.inp.io_err.take() {
                    self.failed = Some(e);
                    return Err(io);
                }
                self.failed = Some(e);
            }
        }
    }
}

/// Inflates raw DEFLATE data; also returns how many input bytes it used. At most `limit` bytes out.
pub fn inflate(data: &[u8], limit: usize) -> Result<(Vec<u8>, usize), Error> {
    let mut r = InflateReader::with_limit(data, limit as u64);
    let mut out = Vec::new();
    loop {
        if r.pos < r.len {
            out.extend_from_slice(&r.out[r.pos..r.len]);
            r.pos = r.len;
        }
        if matches!(r.state, State::Done) {
            return Ok((out, r.bytes_used() as usize));
        }
        r.advance()?;
    }
}
