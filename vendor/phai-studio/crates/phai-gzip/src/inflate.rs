//! The decompressor, streaming: [`InflateReader`] reads DEFLATE (RFC 1951) from any `Read` and is
//! a `Read` itself. Memory is fixed: a 64 KiB input buffer and a 128 KiB output buffer that keeps
//! the last 32 KiB as the window, however large the data is. Codes are read with a table of 10
//! bits and a canonical bit-by-bit walk for the longer ones (3.2.2). Broken data is an `Error`,
//! never a panic; `with_limit` stops a bomb.

use super::{Error, DIST_BASE, DIST_EXTRA, LEN_BASE, LEN_EXTRA};
use std::io::{self, Read};

const FAST: u32 = 10;
pub(crate) const IN_CAP: usize = 1 << 16;
/// The input buffer a stream starts with: a small body never pays for a large one; each read that
/// fills it doubles it, up to `IN_CAP`.
const IN_START: usize = 1 << 12;
const OUT_CAP: usize = 1 << 17;
/// The output buffer a stream starts with; it doubles as output comes, up to `OUT_CAP`.
const OUT_START: usize = 1 << 13;
const WINDOW: usize = 32768;

/// A canonical Huffman code (3.2.2) for decoding, in two levels: the first `FAST` bits look up
/// an entry, either the symbol and its length (`symbol << 4 | length`), or for a longer code a
/// second table (`SUB | offset << 4 | its bits`) indexed by the bits after them. Every lookup is
/// one or two loads; an entry of 0 is a code the table does not have (an incomplete code).
struct Table {
    /// The first level's bits: the longest code, at most `FAST` (a short code's table is small,
    /// and small to clear).
    bits: u32,
    fast: Vec<u32>,
    sub: Vec<u32>,
    /// For the literal/length code: two literals at once where both codes fit in `PAIR_BITS`
    /// bits (`first | second << 8 | both lengths << 16`), else 0. Empty for other codes.
    pair: Vec<u32>,
}

const SUB: u32 = 1 << 31;
/// The bits the pairs of literals are looked up by: two codes of up to 12 bits together (most
/// literal codes of data that does not shrink much are 8 or 9 bits long).
const PAIR_BITS: u32 = 12;
/// The pairs table (4096 entries) is made once a block has decoded this many literals one by one:
/// a small block never pays for it.
const PAIRS_AFTER: u32 = 2048;

/// Each byte with its bits in the other order (a code is read low bit first).
static REV8: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = (i as u8).reverse_bits();
        i += 1;
    }
    t
};

impl Table {
    fn new() -> Table {
        Table { bits: 0, fast: Vec::new(), sub: Vec::new(), pair: Vec::new() }
    }

    fn build(&mut self, lengths: &[u8]) -> Result<(), Error> {
        self.pair.clear();
        self.sub.clear();
        let mut count = [0u16; 16];
        for &l in lengths {
            count[l as usize & 15] += 1;
        }
        count[0] = 0;
        let max = (1..16).rev().find(|&l| count[l] > 0).unwrap_or(0) as u32;
        let bits = max.min(FAST);
        self.bits = bits;
        self.fast.clear();
        self.fast.resize(1 << bits, 0);
        // over-subscribed codes are refused; an incomplete code is allowed (one-code distances)
        let mut left: i32 = 1;
        for &c in count.iter().skip(1) {
            left = (left << 1) - c as i32;
            if left < 0 {
                return Err(Error::Bad("an over-subscribed Huffman code"));
            }
        }
        let mut next = [0u32; 17];
        let mut code = 0u32;
        for l in 1..16 {
            code = (code + count[l - 1] as u32) << 1;
            next[l] = code;
        }
        // each symbol's code, bit-reversed (read low bit first)
        let mut codes = [0u16; 320];
        let mut sub_bits = [0u8; 1 << FAST];
        for (s, &l) in lengths.iter().enumerate() {
            if l == 0 {
                continue;
            }
            let l = l as u32;
            let c = next[l as usize] as usize;
            let rev = ((REV8[c & 0xff] as u16) << 8 | REV8[(c >> 8) & 0xff] as u16) >> (16 - l);
            next[l as usize] += 1;
            codes[s] = rev;
            if l <= bits {
                let mut k = rev as usize;
                while k < 1 << bits {
                    self.fast[k] = (s as u32) << 4 | l;
                    k += 1 << l;
                }
            } else {
                let prefix = rev as usize & ((1 << bits) - 1);
                sub_bits[prefix] = sub_bits[prefix].max((l - bits) as u8);
            }
        }
        // the second tables, one for each first-level prefix that longer codes share
        if max <= bits {
            return Ok(());
        }
        for (prefix, &b) in sub_bits.iter().enumerate() {
            if b > 0 {
                let off = self.sub.len() as u32;
                self.sub.resize(self.sub.len() + (1 << b), 0);
                self.fast[prefix] = SUB | off << 4 | b as u32;
            }
        }
        for (s, &l) in lengths.iter().enumerate() {
            let l = l as u32;
            if l <= bits {
                continue;
            }
            let e = self.fast[codes[s] as usize & ((1 << bits) - 1)];
            let (off, b) = ((e & !SUB) >> 4, e & 15);
            let mut k = (codes[s] >> bits) as usize;
            while k < 1 << b {
                self.sub[off as usize + k] = (s as u32) << 4 | l;
                k += 1 << (l - bits);
            }
        }
        Ok(())
    }

    /// The pairs of literals (`pair`), from the first level as built: a literal of length `l1`
    /// whose following bits begin a literal of length at most `PAIR_BITS - l1` (whose entry the
    /// first level repeats for every value of the bits above it, so the bits the index does not
    /// have do not matter); a code longer than the first level makes no pair.
    fn build_pairs(&mut self) {
        let mask = (1usize << self.bits) - 1;
        self.pair.clear();
        self.pair.resize(1 << PAIR_BITS, 0);
        for i in 0..1usize << PAIR_BITS {
            let e1 = self.fast[i & mask];
            let (s1, l1) = (e1 >> 4, e1 & 15);
            if e1 == 0 || e1 & SUB != 0 || s1 >= 256 || l1 >= PAIR_BITS {
                continue;
            }
            let e2 = self.fast[(i >> l1) & mask];
            let (s2, l2) = (e2 >> 4, e2 & 15);
            if e2 == 0 || e2 & SUB != 0 || s2 >= 256 || l2 > PAIR_BITS - l1 {
                continue;
            }
            self.pair[i] = s1 | s2 << 8 | (l1 + l2) << 16;
        }
    }

    /// (symbol, code length) from the next bits, the first one lowest.
    #[inline(always)]
    fn decode(&self, bits: u64) -> Result<(u16, u32), Error> {
        let mut e = self.fast[(bits & ((1 << self.bits) - 1)) as usize];
        if e & SUB != 0 {
            let (off, n) = (((e & !SUB) >> 4) as usize, e & 15);
            e = self.sub[off + ((bits >> self.bits) & ((1 << n) - 1)) as usize];
        }
        if e == 0 {
            return Err(Error::Bad("a code not in its table"));
        }
        Ok(((e >> 4) as u16, e & 15))
    }
}

/// The input side: a buffer filled from the source, and a bit buffer over it. Bits are read low
/// first (RFC 1951 3.1.1, RFC 7932 2); the bits above `nbits` are zero or the input's next bits.
/// Brotli, zlib and Zstandard read through it too.
///
/// A source may also say "nothing yet" (`io::ErrorKind::WouldBlock`: input pushed in pieces as it
/// arrives, [`crate::PushDecoder`]). Then the input is `starved`, not ended: a reader takes a
/// [`Checkpoint`] before each step that may need more than is there, and when the step runs short
/// it goes back to it, says "would block", and tries the step again once more has come (`wait_for`).
/// While a checkpoint is held the bytes after it stay in the buffer, which grows for them up to
/// `MAX_HOLD` (the largest step: a Brotli meta-block's codes, a Zstandard block).
pub(crate) struct Input<R> {
    pub(crate) src: R,
    buf: Vec<u8>,
    /// Bytes of `buf` filled from the source at most (`buf` has 8 more, for `unread`).
    cap: usize,
    at: usize,
    end: usize,
    /// Bytes taken from the source so far.
    fed: u64,
    eof: bool,
    pub(crate) io_err: Option<io::Error>,
    pub(crate) bitbuf: u64,
    pub(crate) nbits: u32,
    /// The source said "nothing yet" since `starved` was last cleared.
    pub(crate) starved: bool,
    /// A step stopped for want of input (it was undone, or did what it could): the reader goes
    /// no further until more has come.
    pub(crate) stalled: bool,
    /// Where the held checkpoint's bytes begin (kept in the buffer until released).
    mark: Option<usize>,
    /// After a step ran short: the bytes that must be there before it is tried again.
    wait_for: usize,
}

/// Where a step began: what [`Input::rewind`] goes back to.
#[derive(Clone, Copy)]
pub(crate) struct Checkpoint {
    bitbuf: u64,
    nbits: u32,
}

/// The most input held for one step (a Brotli meta-block header with its 256 + 256 + 256 prefix
/// codes and context maps is a few hundred KiB at worst; a Zstandard block 128 KiB).
pub(crate) const MAX_HOLD: usize = 1 << 21;

impl<R: Read> Input<R> {
    pub(crate) fn new(src: R) -> Input<R> {
        Input { src, buf: vec![0; IN_START + 8], cap: IN_START, at: 0, end: 0, fed: 0, eof: false, io_err: None, bitbuf: 0, nbits: 0, starved: false, stalled: false, mark: None, wait_for: 0 }
    }

    /// Bytes there to read now: the whole bytes of the bit buffer and the buffer's.
    #[inline]
    pub(crate) fn available(&self) -> usize {
        (self.end - self.at) + (self.nbits / 8) as usize
    }

    /// Fewer than `n` bytes are there and the source has not ended: a step should be careful
    /// (take a checkpoint) as it may run short.
    #[inline(always)]
    pub(crate) fn low(&self, n: usize) -> bool {
        self.end - self.at < n && !self.eof
    }

    /// Holds the place a step begins at.
    pub(crate) fn checkpoint(&mut self) -> Checkpoint {
        debug_assert!(self.mark.is_none());
        self.mark = Some(self.at);
        Checkpoint { bitbuf: self.bitbuf, nbits: self.nbits }
    }

    /// The step went well: its bytes need not be kept.
    #[inline]
    pub(crate) fn release(&mut self) {
        self.mark = None;
    }

    /// Back to where the step began (the bytes read since are read again).
    pub(crate) fn rewind(&mut self, cp: Checkpoint) {
        let m = self.mark.take().expect("a checkpoint is held");
        // the bytes after `m` are still in the buffer (`fed` counts what came from the source,
        // so it stays)
        self.at = m;
        self.bitbuf = cp.bitbuf;
        self.nbits = cp.nbits;
    }

    /// Clears what one `read` learnt about the source; called as each `read` begins.
    #[inline]
    pub(crate) fn begin(&mut self) {
        self.starved = false;
        self.stalled = false;
    }

    /// True when `e` is only the want of input a source has not given yet.
    #[inline]
    pub(crate) fn wants_more(&self, e: &Error) -> bool {
        matches!(e, Error::Short) && self.starved && !self.eof && self.io_err.is_none()
    }

    /// Undoes a step that ran short for want of input, to be tried again once more has come: an
    /// eighth more for a long step (so a step fed a byte at a time costs a few passes over it, not
    /// one per byte), or `hint` bytes from its start when the step knows what it needs.
    pub(crate) fn back_and_wait(&mut self, cp: Checkpoint, hint: Option<usize>) {
        self.rewind(cp);
        let span = self.available();
        let grow = if span < 4096 { 1 } else { span / 8 };
        self.wait_for = hint.unwrap_or(0).max(span + grow).min(MAX_HOLD);
        self.stalled = true;
    }

    /// The end of a step taken under `cp`: `Ok(Some)` when it went well; `Ok(None)` when it ran
    /// short on a source that has not ended (it is undone, `back_and_wait`); its error otherwise.
    pub(crate) fn settle<T>(&mut self, cp: Checkpoint, r: Result<T, Error>, hint: Option<usize>) -> Result<Option<T>, Error> {
        match r {
            Err(e) if self.wants_more(&e) => {
                self.back_and_wait(cp, hint);
                Ok(None)
            }
            r => {
                self.release();
                r.map(Some)
            }
        }
    }

    /// True when a step that ran short may be tried again: as much has come as it waits for, or
    /// the source has ended. Reads what the source has meanwhile.
    pub(crate) fn ready(&mut self) -> bool {
        if self.wait_for == 0 {
            return true;
        }
        while self.available() < self.wait_for && !self.eof {
            let before = self.end;
            self.fill(self.wait_for);
            if self.end == before {
                break;
            }
        }
        if self.available() >= self.wait_for || self.eof {
            self.wait_for = 0;
            return true;
        }
        self.stalled = true;
        false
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
        debug_assert!(self.nbits.is_multiple_of(8));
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

    /// True when nothing is left: no whole byte in the bit buffer and the source has ended (a
    /// source with nothing yet has not: false, and `starved`).
    pub(crate) fn at_end(&mut self) -> bool {
        if self.nbits >= 8 {
            return false;
        }
        if self.at == self.end {
            self.more();
        }
        self.at == self.end && self.eof
    }

    /// The source has ended (or failed) and everything taken from it is in the buffers.
    pub(crate) fn eof(&self) -> bool {
        self.eof
    }

    /// The next `n` (at most 8) bytes without taking them, fewer if the source ends first; the
    /// bits read so far must be none.
    pub(crate) fn peek(&mut self, n: usize) -> &[u8] {
        debug_assert!(self.nbits.is_multiple_of(8) && n <= 8);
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
            let shift = k - self.at;
            self.buf.copy_within(self.at..self.end, k);
            self.end += shift;
            self.at = k;
            if let Some(m) = self.mark.as_mut() {
                *m += shift;
            }
        }
        self.at -= k;
        for i in 0..k {
            self.buf[self.at + i] = (self.bitbuf >> (8 * i)) as u8;
        }
        self.bitbuf = 0;
        self.nbits = 0;
    }

    /// Moves what is left (from the held checkpoint, if any) to the front and reads more, until 8
    /// bytes are there or the source ends or has nothing yet.
    pub(crate) fn more(&mut self) {
        self.fill(8);
    }

    /// As `more`, until `want` bytes are there to read; the buffer grows for them while a
    /// checkpoint is held (up to `MAX_HOLD`: past that the step is too large, an error).
    fn fill(&mut self, want: usize) {
        let keep = self.mark.unwrap_or(self.at);
        if keep > 0 {
            self.buf.copy_within(keep..self.end, 0);
            self.end -= keep;
            self.at -= keep;
            if let Some(m) = self.mark.as_mut() {
                *m = 0;
            }
        }
        let room_for = self.at + want.saturating_sub((self.nbits / 8) as usize);
        if room_for > self.cap {
            let cap = room_for.max(self.cap * 2).min(MAX_HOLD);
            if cap > self.cap {
                if self.buf.try_reserve_exact(cap + 8 - self.buf.len()).is_err() {
                    self.io_err = Some(io::Error::new(io::ErrorKind::InvalidData, Error::TooBig));
                    self.eof = true;
                    return;
                }
                self.buf.resize(cap + 8, 0);
                self.cap = cap;
            } else if self.end == self.cap {
                // one step needs more than MAX_HOLD bytes: no stream made by an encoder does
                self.io_err = Some(io::Error::new(io::ErrorKind::InvalidData, Error::Bad("a step larger than the input held for it")));
                self.eof = true;
                return;
            }
        }
        while self.end - self.at < want.min(self.cap - self.at) && self.end < self.cap && !self.eof {
            match self.src.read(&mut self.buf[self.end..self.cap]) {
                Ok(0) => self.eof = true,
                Ok(n) => {
                    self.end += n;
                    self.fed += n as u64;
                    if self.end == self.cap && self.cap < IN_CAP && self.buf.try_reserve_exact(self.cap).is_ok() {
                        // the source fills what it is given: a large body, read in larger pieces
                        self.cap = (self.cap * 2).min(IN_CAP);
                        self.buf.resize(self.cap + 8, 0);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    self.starved = true;
                    break;
                }
                Err(e) => {
                    self.io_err = Some(e);
                    self.eof = true;
                }
            }
        }
    }

    /// At least 56 bits in the bit buffer, unless the input has ended.
    #[inline(always)]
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

    /// At least `n` bytes in the buffer not yet in the bit buffer.
    #[inline(always)]
    pub(crate) fn has(&self, n: usize) -> bool {
        self.end - self.at >= n
    }

    /// `consume` when `n` bits are known to be in the bit buffer.
    #[inline(always)]
    pub(crate) fn consume_known(&mut self, n: u32) {
        debug_assert!(n <= self.nbits);
        self.bitbuf >>= n;
        self.nbits -= n;
    }

    /// `refill` when 8 bytes are known to be in the buffer (`!low(8)`): one load, no branch.
    #[inline(always)]
    pub(crate) fn refill_fast(&mut self) {
        debug_assert!(self.end - self.at >= 8);
        let v = u64::from_le_bytes(self.buf[self.at..self.at + 8].try_into().unwrap());
        self.bitbuf |= v << self.nbits;
        self.at += ((63 - self.nbits) >> 3) as usize;
        self.nbits |= 56;
    }

    #[inline(always)]
    pub(crate) fn consume(&mut self, n: u32) -> Result<(), Error> {
        if n > self.nbits {
            return Err(Error::Short);
        }
        self.bitbuf >>= n;
        self.nbits -= n;
        Ok(())
    }

    /// `n` (at most 32) bits, the first one read the lowest (3.1.1).
    #[inline(always)]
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
    lit: Table,
    dist: Table,
    /// The code lengths' code of a dynamic block (kept: its table is made again each block).
    clh: Table,
    /// `inflate()`: the output is the whole of it, never slid (no 32 KiB window kept apart).
    whole: bool,
    /// `lit` and `dist` hold the fixed codes (3.2.6): a fixed block after one needs no new tables.
    fixed: bool,
    /// Literals this block has decoded one by one, until its pairs table is made (`PAIRS_AFTER`).
    singles: u32,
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
            out: vec![0; OUT_START],
            pos: 0,
            len: 0,
            origin: 0,
            limit,
            floor: 0,
            last: false,
            state: State::Header,
            lit: Table::new(),
            dist: Table::new(),
            clh: Table::new(),
            whole: false,
            fixed: false,
            singles: 0,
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
    /// On a source with nothing yet it may return with nothing new (`inp.starved`).
    fn advance(&mut self) -> Result<(), Error> {
        if self.whole && self.len + MAX_STEP > self.out.len() {
            // all of the output in one buffer: within what is reserved it is cleared 256 KiB at a
            // time (no move, nothing cleared far ahead of use); past that the reservation doubles
            // (as far as the limit and a step past it)
            let most = (self.limit as usize).saturating_add(MAX_STEP).max(self.len + MAX_STEP);
            if self.len + MAX_STEP > self.out.capacity() {
                let n = (self.out.capacity() * 2).max(self.len + MAX_STEP).min(most);
                self.out.try_reserve_exact(n - self.out.len()).map_err(|_| Error::TooBig)?;
            }
            let n = (self.out.len() + WHOLE_STEP).max(self.len + MAX_STEP).min(self.out.capacity());
            self.out.resize(n, 0);
        }
        if self.len + MAX_STEP > self.out.len() && self.out.len() < OUT_CAP {
            // more output than the buffer has held so far: it grows (the history stays where it is)
            let n = (self.out.len() * 2).min(OUT_CAP);
            self.out.try_reserve_exact(n - self.out.len()).map_err(|_| Error::TooBig)?;
            self.out.resize(n, 0);
        }
        if self.len + MAX_STEP > self.out.len() {
            let keep = self.len.min(WINDOW);
            self.out.copy_within(self.len - keep..self.len, 0);
            self.origin = self.origin.wrapping_add((self.len - keep) as u64);
            self.len = keep;
            self.pos = keep;
        }
        let start = self.len;
        loop {
            if !self.inp.ready() {
                return Ok(());
            }
            match self.state {
                State::Done => return Ok(()),
                State::Header => {
                    // a block's header (with its code lengths: a few hundred bytes) is read whole
                    // or not at all
                    let cp = self.inp.checkpoint();
                    let r = self.header();
                    if self.inp.settle(cp, r, None)?.is_none() {
                        return Ok(());
                    }
                }
                State::Stored(left) => self.stored(left)?,
                State::Codes => self.codes()?,
            }
            if self.len > start || self.inp.stalled {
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
                if !self.fixed {
                    let mut l = [8u8; 288];
                    l[144..256].fill(9);
                    l[256..280].fill(7);
                    self.lit.build(&l)?;
                    self.dist.build(&[5u8; 30])?;
                    self.fixed = true;
                }
                self.singles = 0;
                self.state = State::Codes;
            }
            2 => {
                self.fixed = false;
                self.dynamic()?;
                self.singles = 0;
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
        let clh = &mut self.clh;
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
        let room = self.out.len() - self.len;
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
                        if self.inp.starved && !self.inp.eof {
                            // nothing yet: what was copied stays, the rest waits
                            self.state = State::Stored(left - (want - n));
                            self.inp.stalled = true;
                            return Ok(());
                        }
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
        let Self { inp, out, len, origin, limit, floor, lit, dist, singles, .. } = self;
        let mut end_of_block = false;
        let mut pairs = !lit.pair.is_empty();
        'outer: while *len + MAX_STEP <= out.len() {
            if inp.low(8) {
                // near the end of what has come: one symbol (at most 48 bits) is taken whole or
                // not at all, so a source with nothing yet leaves the block where it was
                let cp = inp.checkpoint();
                let r = one_code(inp, out, len, *origin, *limit, *floor, lit, dist);
                match inp.settle(cp, r, None)? {
                    None => return Ok(()),
                    Some(true) => {
                        end_of_block = true;
                        break;
                    }
                    Some(false) => continue,
                }
            }
            if inp.end - inp.at < 8 {
                // the source has ended with fewer than 8 bytes left: one symbol at a time
                if one_code(inp, out, len, *origin, *limit, *floor, lit, dist)? {
                    end_of_block = true;
                    break;
                }
                continue;
            }
            // the fast way: 8 bytes in the buffer, so after one refill the bit buffer holds 56 bits;
            // literals (two at a time where both codes fit in the first level) while 15 bits are
            // left for the next code; a length goes on only with 48 bits for it and its distance,
            // else the bits are loaded again first
            inp.refill_fast();
            // how many literals may come before a check: the room before the buffer is full and
            // before the limit
            let so_far = origin.wrapping_add(*len as u64);
            let cap = (out.len() - MAX_STEP - *len + 1) as u64;
            let mut room = if so_far >= *limit { 0 } else { (*limit - so_far).min(cap) as usize };
            let (sym, l) = loop {
                if pairs && room >= 2 {
                    let p = lit.pair[(inp.bitbuf & ((1 << PAIR_BITS) - 1)) as usize];
                    if p != 0 {
                        out[*len..*len + 2].copy_from_slice(&(p as u16).to_le_bytes());
                        *len += 2;
                        room -= 2;
                        let n = (p >> 16) & 31;
                        inp.bitbuf >>= n;
                        inp.nbits -= n;
                        if inp.nbits < 15 {
                            continue 'outer;
                        }
                        continue;
                    }
                }
                let (sym, l) = lit.decode(inp.bitbuf)?;
                if sym >= 256 {
                    break (sym, l);
                }
                if room == 0 {
                    if origin.wrapping_add(*len as u64) >= *limit {
                        return Err(Error::TooBig);
                    }
                    // the buffer is full
                    continue 'outer;
                }
                out[*len] = sym as u8;
                *len += 1;
                room -= 1;
                if !pairs {
                    *singles += 1;
                    if *singles == PAIRS_AFTER {
                        lit.build_pairs();
                        pairs = true;
                    }
                }
                inp.bitbuf >>= l;
                inp.nbits -= l;
                if inp.nbits < 15 {
                    continue 'outer;
                }
            };
            if inp.nbits < 48 {
                continue;
            }
            inp.bitbuf >>= l;
            inp.nbits -= l;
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
            inp.bitbuf >>= extra;
            inp.nbits -= extra;
            let (ds, l) = dist.decode(inp.bitbuf)?;
            inp.bitbuf >>= l;
            inp.nbits -= l;
            let ds = ds as usize;
            if ds >= 30 {
                return Err(Error::Bad("a distance code over 29"));
            }
            let extra = DIST_EXTRA[ds] as u32;
            let d = DIST_BASE[ds] as usize + (inp.bitbuf & ((1 << extra) - 1)) as usize;
            inp.bitbuf >>= extra;
            inp.nbits -= extra;
            let so_far = origin.wrapping_add(*len as u64);
            if d as u64 > so_far.wrapping_sub(*floor) {
                return Err(Error::Bad("a distance before the start"));
            }
            if so_far.checked_add(length as u64).is_none_or(|t| t > *limit) {
                return Err(Error::TooBig);
            }
            copy_back(out, *len, d, length);
            *len += length;
        }
        if end_of_block {
            self.after_block();
        }
        Ok(())
    }
}

/// A match: `length` bytes from `d` back, to `at` (d <= at: 32 KiB of history is always kept and
/// d <= the output so far).
#[inline(always)]
fn copy_back(out: &mut [u8], at: usize, d: usize, length: usize) {
    let from = at - d;
    if d >= 8 && at + length + 8 <= out.len() {
        // eight bytes at a time: each piece reads only bytes written before it (d >= 8); up to 7
        // bytes past the match are written and then written over
        let (mut f, mut t, end) = (from, at, at + length);
        while t < end {
            let v: [u8; 8] = out[f..f + 8].try_into().unwrap();
            out[t..t + 8].copy_from_slice(&v);
            f += 8;
            t += 8;
        }
    } else if d == 1 {
        let b = out[from];
        out[at..at + length].fill(b);
    } else if d >= length {
        out.copy_within(from..from + length, at);
    } else {
        // overlapping: the pattern of d bytes repeats; copy it in doubling pieces
        let mut done = 0;
        let mut piece = d;
        while done < length {
            let c = piece.min(length - done);
            out.copy_within(from..from + c, at + done);
            done += c;
            piece = done;
        }
    }
}

/// One literal, match or end of block of a Huffman block (3.2.5): `Ok(true)` at the end of the
/// block. Every bit is taken before anything is written, so when it runs short nothing has changed
/// but the input's place (which a checkpoint puts back).
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn one_code<R: Read>(inp: &mut Input<R>, out: &mut [u8], len: &mut usize, origin: u64, limit: u64, floor: u64, lit: &Table, dist: &Table) -> Result<bool, Error> {
    inp.refill();
    let (sym, l) = lit.decode(inp.bitbuf)?;
    inp.consume(l)?;
    if sym < 256 {
        if origin.wrapping_add(*len as u64) >= limit {
            return Err(Error::TooBig);
        }
        out[*len] = sym as u8;
        *len += 1;
        return Ok(false);
    }
    if sym == 256 {
        return Ok(true);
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
    if d as u64 > so_far.wrapping_sub(floor) {
        return Err(Error::Bad("a distance before the start"));
    }
    if so_far.checked_add(length as u64).is_none_or(|t| t > limit) {
        return Err(Error::TooBig);
    }
    copy_back(out, *len, d, length);
    *len += length;
    Ok(false)
}

/// The most one step of `codes` adds to the output (a match of 258).
const MAX_STEP: usize = 258;
/// How much more of `inflate()`'s output buffer is cleared at a time.
const WHOLE_STEP: usize = 1 << 18;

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
            self.inp.begin();
            if let Err(e) = self.advance() {
                if let Some(io) = self.inp.io_err.take() {
                    self.failed = Some(e);
                    return Err(io);
                }
                self.failed = Some(e);
            } else if self.pos == self.len && self.inp.stalled {
                return Err(would_block());
            }
        }
    }
}

/// What a reader says when its source has nothing yet and it has nothing to hand out.
pub(crate) fn would_block() -> io::Error {
    io::Error::new(io::ErrorKind::WouldBlock, "more input is needed")
}

/// Inflates raw DEFLATE data; also returns how many input bytes it used. At most `limit` bytes out.
pub fn inflate(data: &[u8], limit: usize) -> Result<(Vec<u8>, usize), Error> {
    let mut r = InflateReader::with_limit(data, limit as u64);
    // decoded straight into the buffer that is given back: no copy out, no window slid. It starts
    // at four times the input (as far as the limit), and doubles from there
    r.whole = true;
    // reserved (not yet cleared: `advance` clears it as it is reached) for 64 times the input, at
    // least 64 KiB, as far as the limit: a picture of one colour may need more, and the
    // reservation doubles then
    let first = data.len().saturating_mul(64).max(1 << 16).min(limit.saturating_add(MAX_STEP).max(OUT_START));
    r.out.try_reserve_exact(first.saturating_sub(r.out.len())).map_err(|_| Error::TooBig)?;
    loop {
        r.pos = r.len;
        if matches!(r.state, State::Done) {
            let used = r.bytes_used() as usize;
            let mut out = r.out;
            out.truncate(r.len);
            return Ok((out, used));
        }
        r.advance()?;
    }
}
