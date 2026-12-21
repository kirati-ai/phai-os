//! Zstandard (RFC 8878), the decoder, streaming: [`ZstdReader`] reads frames from any `Read` and is
//! a `Read` itself. Frames one after another, skippable frames (3.1.2), raw, RLE and compressed
//! blocks; literals raw, RLE or Huffman-coded in one or four streams (4.2); sequences with
//! predefined, RLE, FSE-described or repeated tables (4.1, 3.1.1.3.2); repeat offsets
//! (3.1.1.5); the content size and the XXH64 checksum checked. Dictionaries are refused (a frame
//! that needs one says so).
//!
//! What it holds: one compressed block (at most 128 KiB), its literals, and the window (see
//! `window.rs`), which grows only as output comes and is at most the frame's window size plus as
//! much again. The window size a frame may ask for is capped (8 MiB unless the caller allows more,
//! as RFC 9659 does for HTTP); a block is decoded whole before any of it is handed out, so a damaged
//! block gives an error and none of its bytes.

use super::inflate::{would_block, Input};
use super::window::{copy_match_ring, Window};
use super::xxhash::Xxh64;
use super::zlib::to_io;
use super::Error;
use std::io::{self, Read};

const MAGIC: u32 = 0xFD2F_B528;
const BLOCK_MAX: usize = 128 << 10;
/// The window a frame may ask for unless the caller allows more (RFC 9659 3: 8 MiB for HTTP).
pub const DEFAULT_MAX_WINDOW: u64 = 8 << 20;

// 3.1.1.3.2.1.1: literals length and match length codes, their baselines and extra bits
const LL_BASE: [u32; 36] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 18, 20, 22, 24, 28, 32, 40, 48, 64, 128, 256, 512, 1024, 2048, 4096, 8192, 16384, 32768, 65536];
const LL_BITS: [u8; 36] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
const ML_BASE: [u32; 53] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 37, 39, 41, 43, 47, 51, 59, 67, 83, 99, 131, 259, 515, 1027, 2051, 4099, 8195, 16387, 32771,
    65539,
];
const ML_BITS: [u8; 53] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 4, 4, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];

// 3.1.1.3.2.2: the predefined distributions
const LL_DEFAULT: [i16; 36] = [4, 3, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 2, 1, 1, 1, 1, 1, -1, -1, -1, -1];
const ML_DEFAULT: [i16; 53] = [1, 4, 3, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1, -1, -1];
const OF_DEFAULT: [i16; 29] = [1, 1, 1, 1, 1, 1, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, -1, -1, -1, -1, -1];

fn bad<T>(why: &'static str) -> Result<T, Error> {
    Err(Error::Bad(why))
}

/// Bits read forward, low first (the FSE table descriptions, 4.1.1).
struct Fwd<'a> {
    d: &'a [u8],
    pos: usize,
}

impl Fwd<'_> {
    fn peek(&self, n: u32) -> u32 {
        let b = self.pos / 8;
        let mut v = 0u64;
        for (i, &x) in self.d.iter().skip(b).take(8).enumerate() {
            v |= (x as u64) << (8 * i);
        }
        ((v >> (self.pos % 8)) & ((1u64 << n) - 1)) as u32
    }

    fn consume(&mut self, n: u32) -> Result<(), Error> {
        if self.pos + n as usize > self.d.len() * 8 {
            return bad("a table description runs past its block");
        }
        self.pos += n as usize;
        Ok(())
    }

    fn read(&mut self, n: u32) -> Result<u32, Error> {
        let v = self.peek(n);
        self.consume(n)?;
        Ok(v)
    }
}

/// Bits read backward (4.1: the FSE and Huffman bitstreams start at their last byte's highest set
/// bit and go down). `pos` is how many bits are left; below zero the stream has been overrun.
struct Back<'a> {
    d: &'a [u8],
    pos: isize,
}

impl<'a> Back<'a> {
    fn new(d: &'a [u8]) -> Result<Back<'a>, Error> {
        let Some(&last) = d.last() else { return bad("an empty bitstream") };
        if last == 0 {
            return bad("a bitstream without its end mark");
        }
        Ok(Back { d, pos: ((d.len() - 1) * 8 + 7 - last.leading_zeros() as usize) as isize })
    }

    /// `n` (at most 56) bits from bit `start` up, low first.
    #[inline]
    fn extract(&self, start: usize, n: u32) -> u64 {
        let b = start / 8;
        let v = if b + 8 <= self.d.len() {
            u64::from_le_bytes(self.d[b..b + 8].try_into().unwrap())
        } else {
            let mut v = 0u64;
            for (i, &x) in self.d[b.min(self.d.len())..].iter().enumerate() {
                v |= (x as u64) << (8 * i);
            }
            v
        };
        (v >> (start % 8)) & ((1u64 << n) - 1)
    }

    /// The next `n` bits as a number (the first bit read is the highest); zeros past the start.
    #[inline]
    fn peek(&self, n: u32) -> u64 {
        if self.pos >= n as isize {
            self.extract((self.pos - n as isize) as usize, n)
        } else if self.pos > 0 {
            self.extract(0, self.pos as u32) << (n - self.pos as u32)
        } else {
            0
        }
    }

    #[inline]
    fn read(&mut self, n: u32) -> u64 {
        if n == 0 {
            return 0;
        }
        let v = self.peek(n);
        self.pos -= n as isize;
        v
    }
}

/// [`Back`] for the sequences, where it is read most: the bits in a word loaded from the stream
/// (`c`, its highest bit the next to read after the `used` before it), loaded again from where
/// reading has got to (`reload`), so a read is two shifts. Reading past the stream's start gives
/// what `remaining` says is less than nothing, as `Back`'s `pos`.
struct Rev<'a> {
    d: &'a [u8],
    /// Where `c` was loaded from (its lowest byte).
    ptr: usize,
    c: u64,
    used: u32,
}

impl<'a> Rev<'a> {
    fn new(d: &'a [u8]) -> Result<Rev<'a>, Error> {
        let Some(&last) = d.last() else { return bad("an empty bitstream") };
        if last == 0 {
            return bad("a bitstream without its end mark");
        }
        // the end mark and the zeros above it are used
        let mark = last.leading_zeros() + 1;
        if d.len() >= 8 {
            let ptr = d.len() - 8;
            Ok(Rev { d, ptr, c: u64::from_le_bytes(d[ptr..].try_into().unwrap()), used: mark })
        } else {
            // a short stream: its bytes at the bottom of the word, the empty bytes above them
            // counted as used
            let mut c = 0u64;
            for (i, &x) in d.iter().enumerate() {
                c |= (x as u64) << (8 * i);
            }
            Ok(Rev { d, ptr: 0, c, used: mark + 8 * (8 - d.len() as u32) })
        }
    }

    /// Bits not read yet (below zero: read past the start).
    #[inline(always)]
    fn remaining(&self) -> isize {
        (self.ptr * 8) as isize + 64 - self.used as isize
    }

    /// At least 57 bits ready, or all the stream has left.
    #[inline(always)]
    fn reload(&mut self) {
        if self.used > 64 {
            return;
        }
        if self.ptr >= 8 {
            self.ptr -= (self.used >> 3) as usize;
            self.used &= 7;
        } else if self.ptr > 0 {
            let n = ((self.used >> 3) as usize).min(self.ptr);
            self.ptr -= n;
            self.used -= 8 * n as u32;
        } else {
            return;
        }
        self.c = u64::from_le_bytes(self.d[self.ptr..self.ptr + 8].try_into().unwrap());
    }

    /// The next `n` (at most 56, and no more than `reload` made ready) bits, the first read the
    /// highest.
    #[inline(always)]
    fn read(&mut self, n: u32) -> u64 {
        let v = self.peek(n);
        self.used += n;
        v
    }

    /// `read` without moving on: past the stream's start come zeros (the last code of a stream may
    /// be shorter than the bits looked at).
    #[inline(always)]
    fn peek(&self, n: u32) -> u64 {
        ((self.c << (self.used & 63)) >> 1) >> ((63 - n) & 63)
    }
}

#[derive(Clone, Copy, Default)]
struct Cell {
    sym: u8,
    nbits: u8,
    base: u16,
}

/// An FSE decoding table (4.1.1).
#[derive(Clone)]
struct Fse {
    log: u32,
    cells: Vec<Cell>,
    /// For a sequences table: each cell with its symbol's value and extra bits looked up already
    /// (made once for the table, kept while it is repeated).
    seq: Vec<SeqCell>,
    /// The format's predefined table (3.1.1.3.2.2): a block asking for it again keeps it.
    predefined: bool,
}

/// A cell of a sequences table, ready to decode: the symbol's base value and extra bits, and the
/// next state's base and bits.
#[derive(Clone, Copy, Default)]
struct SeqCell {
    value: u32,
    next: u16,
    nbits: u8,
    extra: u8,
}

impl Fse {
    fn rle(sym: u8) -> Fse {
        Fse { log: 0, cells: vec![Cell { sym, nbits: 0, base: 0 }], seq: Vec::new(), predefined: false }
    }

    /// The table of a distribution (each count, -1 for "less than 1") at accuracy `log`.
    fn build(probs: &[i16], log: u32) -> Result<Fse, Error> {
        let size = 1usize << log;
        if probs.len() > 256 || probs.iter().map(|&p| p.unsigned_abs() as usize).sum::<usize>() != size || probs.iter().any(|&p| p < -1) {
            return bad("an FSE distribution that does not fill its table");
        }
        let mut cells = vec![Cell::default(); size];
        let mut high = size as isize - 1;
        let mut next = [0u32; 256];
        for (s, &p) in probs.iter().enumerate() {
            if p == -1 {
                if high < 0 {
                    return bad("an FSE table with too many symbols");
                }
                cells[high as usize].sym = s as u8;
                high -= 1;
                next[s] = 1;
            } else {
                next[s] = p as u32;
            }
        }
        let step = (size >> 1) + (size >> 3) + 3;
        let mask = size - 1;
        let mut pos = 0usize;
        for (s, &p) in probs.iter().enumerate() {
            for _ in 0..p.max(0) {
                cells[pos].sym = s as u8;
                loop {
                    pos = (pos + step) & mask;
                    if pos as isize <= high {
                        break;
                    }
                }
            }
        }
        if pos != 0 {
            return bad("an FSE distribution that does not fill its table");
        }
        for c in cells.iter_mut() {
            let x = next[c.sym as usize];
            next[c.sym as usize] += 1;
            let nb = log - (31 - x.leading_zeros());
            c.nbits = nb as u8;
            c.base = ((x << nb) - size as u32) as u16;
        }
        Ok(Fse { log, cells, seq: Vec::new(), predefined: false })
    }

    /// A table description (4.1.1) from the front of `src`: the table and the bytes it took.
    fn read(src: &[u8], max_log: u32, max_sym: usize) -> Result<(Fse, usize), Error> {
        let mut br = Fwd { d: src, pos: 0 };
        let log = br.read(4)? + 5;
        if log > max_log {
            return bad("an FSE accuracy over the format's");
        }
        let mut probs = [0i16; 256];
        let mut sym = 0usize;
        let mut remaining: i32 = (1 << log) + 1;
        let mut threshold: i32 = 1 << log;
        let mut nbits = log + 1;
        let mut prev0 = false;
        while remaining > 1 {
            if prev0 {
                loop {
                    let r = br.read(2)? as usize;
                    sym += r;
                    if r != 3 {
                        break;
                    }
                    if sym > max_sym {
                        return bad("an FSE distribution with too many symbols");
                    }
                }
            }
            if sym > max_sym {
                return bad("an FSE distribution with too many symbols");
            }
            let max = (2 * threshold - 1) - remaining;
            let v = br.peek(nbits) as i32;
            let mut count;
            if (v & (threshold - 1)) < max {
                count = v & (threshold - 1);
                br.consume(nbits - 1)?;
            } else {
                count = v & (2 * threshold - 1);
                if count >= threshold {
                    count -= max;
                }
                br.consume(nbits)?;
            }
            count -= 1;
            probs[sym] = count as i16;
            sym += 1;
            remaining -= count.abs();
            prev0 = count == 0;
            while remaining < threshold && threshold > 1 {
                nbits -= 1;
                threshold >>= 1;
            }
        }
        if remaining != 1 {
            return bad("an FSE distribution that does not add up");
        }
        Ok((Fse::build(&probs[..sym], log)?, br.pos.div_ceil(8)))
    }

    #[inline]
    fn init(&self, b: &mut Back) -> usize {
        b.read(self.log) as usize
    }

    #[inline]
    fn sym(&self, state: usize) -> u8 {
        self.cells[state].sym
    }

    #[inline]
    fn update(&self, state: usize, b: &mut Back) -> usize {
        let c = self.cells[state];
        c.base as usize + b.read(c.nbits as u32) as usize
    }
}

/// A Huffman table for literals (4.2.1): `bits` bits looked up at once.
struct Huf {
    bits: u32,
    /// symbol << 8 | code length
    table: Vec<u16>,
}

impl Huf {
    /// The tree description at the front of `src` (4.2.1.1-4.2.1.3) and the bytes it took.
    fn read(src: &[u8]) -> Result<(Huf, usize), Error> {
        let Some(&hb) = src.first() else { return bad("no Huffman tree description") };
        let mut w = [0u8; 256];
        let mut n = 0usize;
        let used = if hb < 128 {
            let data = src.get(1..1 + hb as usize).ok_or(Error::Bad("a Huffman description runs past its block"))?;
            let (fse, k) = Fse::read(data, 6, 12)?;
            let mut b = Back::new(&data[k..])?;
            let mut push = |s: u8, n: &mut usize| -> Result<(), Error> {
                if *n == 255 {
                    return bad("too many Huffman weights");
                }
                w[*n] = s;
                *n += 1;
                Ok(())
            };
            let (mut s1, mut s2) = (fse.init(&mut b), fse.init(&mut b));
            loop {
                push(fse.sym(s1), &mut n)?;
                s1 = fse.update(s1, &mut b);
                if b.pos < 0 {
                    push(fse.sym(s2), &mut n)?;
                    break;
                }
                push(fse.sym(s2), &mut n)?;
                s2 = fse.update(s2, &mut b);
                if b.pos < 0 {
                    push(fse.sym(s1), &mut n)?;
                    break;
                }
            }
            1 + hb as usize
        } else {
            n = hb as usize - 127;
            let data = src.get(1..1 + n.div_ceil(2)).ok_or(Error::Bad("a Huffman description runs past its block"))?;
            for (i, x) in w.iter_mut().take(n).enumerate() {
                *x = if i % 2 == 0 { data[i / 2] >> 4 } else { data[i / 2] & 15 };
            }
            1 + n.div_ceil(2)
        };
        let mut total = 0u32;
        for &x in &w[..n] {
            if x > 11 {
                return bad("a Huffman weight over 11");
            }
            if x > 0 {
                total += 1 << (x - 1);
            }
        }
        if total == 0 {
            return bad("a Huffman tree with no weights");
        }
        let bits = 32 - total.leading_zeros();
        if bits > 11 {
            return bad("a Huffman code longer than 11 bits");
        }
        let rest = (1u32 << bits) - total;
        if !rest.is_power_of_two() {
            return bad("the last Huffman weight is not a power of two");
        }
        w[n] = rest.trailing_zeros() as u8 + 1;
        let syms = n + 1;
        let mut table = vec![0u16; 1 << bits];
        // weight by weight, symbols in order within each (4.2.1.3): where each weight's codes
        // start, then one pass over the symbols
        let mut start = [0usize; 13];
        for &x in &w[..syms] {
            if x > 0 {
                start[x as usize + 1] += 1 << (x - 1);
            }
        }
        for k in 2..13 {
            start[k] += start[k - 1];
        }
        for (s, &x) in w[..syms].iter().enumerate() {
            if x > 0 {
                let k = 1usize << (x - 1);
                let at = start[x as usize];
                table[at..at + k].fill((s as u16) << 8 | (bits as u16 + 1 - x as u16));
                start[x as usize] += k;
            }
        }
        Ok((Huf { bits, table }, used))
    }

    /// One stream (4.2.2) into `out`, every bit of it used.
    fn stream(&self, data: &[u8], out: &mut [u8]) -> Result<(), Error> {
        let mut b = Rev::new(data)?;
        self.rest(&mut b, out)
    }

    /// The symbols of `out` from `b`, then the stream must be used up.
    fn rest(&self, b: &mut Rev, out: &mut [u8]) -> Result<(), Error> {
        // a code is at most 11 bits: four after each load
        let (chunks, rest) = out.as_chunks_mut::<4>();
        for c in chunks {
            b.reload();
            for o in c {
                *o = self.one(b);
            }
        }
        for o in rest {
            b.reload();
            *o = self.one(b);
        }
        if b.remaining() != 0 {
            return bad("a literals stream whose bits are not all used");
        }
        Ok(())
    }

    #[inline(always)]
    fn one(&self, b: &mut Rev) -> u8 {
        let e = self.table[b.peek(self.bits) as usize];
        b.used += (e & 0xff) as u32;
        (e >> 8) as u8
    }

    /// Four streams side by side (4.2.2: the same table, each its own bits): one symbol from each
    /// in turn, so the four chains of loads overlap, while each has four or more to go; then each
    /// finished alone.
    fn streams4(&self, data: [&[u8]; 4], out: [&mut [u8]; 4]) -> Result<(), Error> {
        let [d1, d2, d3, d4] = data;
        let [o1, o2, o3, o4] = out;
        let (mut b1, mut b2, mut b3, mut b4) = (Rev::new(d1)?, Rev::new(d2)?, Rev::new(d3)?, Rev::new(d4)?);
        let n = o1.len().min(o2.len()).min(o3.len()).min(o4.len()) / 4 * 4;
        let mut k = 0;
        while k < n {
            b1.reload();
            b2.reload();
            b3.reload();
            b4.reload();
            for i in k..k + 4 {
                o1[i] = self.one(&mut b1);
                o2[i] = self.one(&mut b2);
                o3[i] = self.one(&mut b3);
                o4[i] = self.one(&mut b4);
            }
            k += 4;
        }
        self.rest(&mut b1, &mut o1[n..])?;
        self.rest(&mut b2, &mut o2[n..])?;
        self.rest(&mut b3, &mut o3[n..])?;
        self.rest(&mut b4, &mut o4[n..])
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum St {
    Magic,
    /// Bytes of a skippable frame (3.1.2) still to skip.
    Skip(u32),
    Block,
    Check,
    Done,
}

/// Zstandard as a `Read`: the data of every frame in `src`, joined.
pub struct ZstdReader<R> {
    inp: Input<R>,
    win: Window,
    limit: u64,
    max_window: u64,
    st: St,
    frames: u64,
    // the frame being read
    window: u64,
    block_max: usize,
    checksum: bool,
    content_size: Option<u64>,
    frame_start: u64,
    hash: Xxh64,
    reps: [u64; 3],
    huf: Option<Huf>,
    ll: Option<Fse>,
    of: Option<Fse>,
    ml: Option<Fse>,
    block: Vec<u8>,
    lits: Vec<u8>,
    /// The bytes the block being read needs, from its header on (known once its header is read).
    need: Option<usize>,
    failed: Option<Error>,
}

impl<R: Read> ZstdReader<R> {
    /// Reads the frames in `src`, with no limit on the output and windows up to 8 MiB.
    pub fn new(src: R) -> ZstdReader<R> {
        ZstdReader::with_limit(src, u64::MAX)
    }

    /// As `new`, but more than `limit` bytes of output is `Error::TooBig`.
    pub fn with_limit(src: R, limit: u64) -> ZstdReader<R> {
        ZstdReader {
            inp: Input::new(src),
            win: Window::new(),
            limit,
            max_window: DEFAULT_MAX_WINDOW,
            st: St::Magic,
            frames: 0,
            window: 0,
            block_max: 0,
            checksum: false,
            content_size: None,
            frame_start: 0,
            hash: Xxh64::new(0),
            reps: [1, 4, 8],
            huf: None,
            ll: None,
            of: None,
            ml: None,
            block: Vec::new(),
            lits: Vec::new(),
            need: None,
            failed: None,
        }
    }

    /// Allows frames with a window up to `max` bytes (memory is up to about twice that); a frame
    /// that asks for more is `Error::TooBig`. Files made by `zstd --ultra -22` ask for 128 MiB.
    pub fn with_max_window(mut self, max: u64) -> ZstdReader<R> {
        self.max_window = max.min(1 << 31);
        self
    }

    /// True when every frame has been read and checked and everything handed out.
    pub fn is_done(&self) -> bool {
        self.st == St::Done && self.win.pos == self.win.len
    }

    pub fn total_out(&self) -> u64 {
        self.win.total()
    }

    /// How many bytes of the source were used (after the end: all of it).
    pub fn bytes_used(&self) -> u64 {
        self.inp.fed() - self.inp.unused()
    }

    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut b = [0u8; N];
        self.inp.bytes(&mut b)?;
        Ok(b)
    }

    /// Decodes until there is something to hand out or the last frame is done.
    fn advance(&mut self) -> Result<(), Error> {
        let start = self.win.total();
        while self.win.total() == start {
            if !self.inp.ready() {
                return Ok(());
            }
            // each step (a frame's magic number and header, a block, a checksum) is read whole or
            // not at all: a source with nothing yet leaves it to be tried again
            let cp = self.inp.checkpoint();
            let r = match self.st {
                St::Done => {
                    self.inp.release();
                    return Ok(());
                }
                St::Magic => self.magic(),
                St::Skip(left) => self.skip(left),
                St::Block => self.block(),
                St::Check => self.check(),
            };
            let hint = self.need.take();
            if self.inp.settle(cp, r, hint)?.is_none() {
                return Ok(());
            }
        }
        Ok(())
    }

    /// The start of a frame: its magic number and header, or a skippable frame's length; or the
    /// end of the stream after a frame.
    fn magic(&mut self) -> Result<(), Error> {
        if self.frames > 0 && self.inp.at_end() {
            self.st = St::Done;
            return Ok(());
        }
        let m = u32::from_le_bytes(self.bytes::<4>()?);
        if m == MAGIC {
            self.frame_header()
        } else if m & 0xFFFF_FFF0 == 0x184D_2A50 {
            let n = u32::from_le_bytes(self.bytes::<4>()?);
            self.st = St::Skip(n);
            Ok(())
        } else {
            bad("not Zstandard (no magic number)")
        }
    }

    /// Some of a skippable frame's bytes, as many as are there (at least one).
    fn skip(&mut self, left: u32) -> Result<(), Error> {
        if left == 0 {
            self.frames += 1;
            self.st = St::Magic;
            return Ok(());
        }
        let mut scratch = [0u8; 256];
        let k = (left as usize).min(scratch.len()).min(self.inp.available().max(1));
        self.inp.bytes(&mut scratch[..k])?;
        self.st = St::Skip(left - k as u32);
        Ok(())
    }

    /// The XXH64 at the end of a frame (its low 32 bits).
    fn check(&mut self) -> Result<(), Error> {
        let c = u32::from_le_bytes(self.bytes::<4>()?);
        if c != self.hash.value() as u32 {
            return Err(Error::Check("XXH64"));
        }
        self.end_frame();
        Ok(())
    }

    /// The frame header (3.1.1.1).
    fn frame_header(&mut self) -> Result<(), Error> {
        let [d] = self.bytes::<1>()?;
        if d & 8 != 0 {
            return bad("a reserved bit set in the frame header");
        }
        let single = d & 0x20 != 0;
        let mut window = 0u64;
        if !single {
            let [wd] = self.bytes::<1>()?;
            let base = 1u64 << (10 + (wd >> 3));
            window = base + (base / 8) * (wd & 7) as u64;
        }
        let dict_len = [0, 1, 2, 4][(d & 3) as usize];
        let mut dict = [0u8; 4];
        self.inp.bytes(&mut dict[..dict_len])?;
        if u32::from_le_bytes(dict) != 0 {
            return bad("the frame needs a dictionary");
        }
        let fcs_len = match d >> 6 {
            0 => single as usize,
            1 => 2,
            2 => 4,
            _ => 8,
        };
        let mut f = [0u8; 8];
        self.inp.bytes(&mut f[..fcs_len])?;
        let mut size = u64::from_le_bytes(f);
        if fcs_len == 2 {
            size += 256;
        }
        self.content_size = (fcs_len > 0).then_some(size);
        if single {
            window = size;
        }
        if window > self.max_window {
            return Err(Error::TooBig);
        }
        self.window = window;
        self.block_max = (window as usize).min(BLOCK_MAX);
        self.win.set_keep(window as usize, BLOCK_MAX);
        self.checksum = d & 4 != 0;
        self.frame_start = self.win.total();
        self.hash = Xxh64::new(0);
        self.reps = [1, 4, 8];
        self.huf = None;
        self.ll = None;
        self.of = None;
        self.ml = None;
        self.st = St::Block;
        Ok(())
    }

    fn end_frame(&mut self) {
        self.frames += 1;
        self.st = St::Magic;
    }

    /// One block (3.1.1.2), decoded whole into the window.
    fn block(&mut self) -> Result<(), Error> {
        let h = self.bytes::<3>()?;
        let h = u32::from_le_bytes([h[0], h[1], h[2], 0]);
        let last = h & 1 != 0;
        let size = (h >> 3) as usize;
        self.need = Some(3 + if (h >> 1) & 3 == 1 { 1 } else { size });
        self.win.room(self.block_max.max(1))?;
        let at = self.win.len;
        let n = match (h >> 1) & 3 {
            0 => {
                self.fits(size)?;
                self.inp.bytes(&mut self.win.buf[at..at + size])?;
                size
            }
            1 => {
                self.fits(size)?;
                let [b] = self.bytes::<1>()?;
                self.win.buf[at..at + size].fill(b);
                size
            }
            2 => {
                if size > self.block_max {
                    return bad("a block larger than the frame allows");
                }
                let mut block = std::mem::take(&mut self.block);
                block.resize(size, 0);
                let r = self.inp.bytes(&mut block).and_then(|_| self.compressed(&block));
                self.block = block;
                let n = r?;
                self.fits(n)?;
                n
            }
            _ => return bad("block type 3"),
        };
        if self.checksum {
            self.hash.update(&self.win.buf[at..at + n]);
        }
        self.win.len += n;
        if let Some(c) = self.content_size {
            if self.win.total() - self.frame_start > c {
                return bad("more data than the frame's content size");
            }
        }
        if last {
            if let Some(c) = self.content_size {
                if self.win.total() - self.frame_start != c {
                    return bad("less data than the frame's content size");
                }
            }
            if self.checksum {
                self.st = St::Check;
            } else {
                self.end_frame();
            }
        }
        Ok(())
    }

    /// `n` bytes of output are allowed: within a block and within the caller's limit.
    fn fits(&self, n: usize) -> Result<(), Error> {
        if n > self.block_max {
            return bad("a block larger than the frame allows");
        }
        if self.win.total() + n as u64 > self.limit {
            return Err(Error::TooBig);
        }
        Ok(())
    }

    /// A compressed block (3.1.1.3) into the window after `len`; how many bytes it made.
    fn compressed(&mut self, data: &[u8]) -> Result<usize, Error> {
        let at = self.literals(data)?;
        self.sequences(&data[at..])
    }

    /// The literals section (3.1.1.3.1) into `lits`; where the sequences section starts.
    fn literals(&mut self, data: &[u8]) -> Result<usize, Error> {
        const SHORT: Error = Error::Bad("a block ends inside its literals");
        let b0 = *data.first().ok_or(SHORT)?;
        let kind = b0 & 3;
        let sf = (b0 >> 2) & 3;
        let byte = |i: usize| data.get(i).copied().map(|x| x as usize).ok_or(SHORT);
        if kind < 2 {
            let (regen, hl) = match sf {
                0 | 2 => ((b0 >> 3) as usize, 1),
                1 => ((b0 >> 4) as usize | byte(1)? << 4, 2),
                _ => ((b0 >> 4) as usize | byte(1)? << 4 | byte(2)? << 12, 3),
            };
            if regen > self.block_max {
                return bad("more literals than a block holds");
            }
            self.lits.clear();
            if kind == 0 {
                self.lits.extend_from_slice(data.get(hl..hl + regen).ok_or(SHORT)?);
                return Ok(hl + regen);
            }
            self.lits.resize(regen, byte(hl)? as u8);
            return Ok(hl + 1);
        }
        let (hl, streams, bits) = match sf {
            0 => (3, 1, 10),
            1 => (3, 4, 10),
            2 => (4, 4, 14),
            _ => (5, 4, 18),
        };
        let mut h = 0u64;
        for i in 0..hl {
            h |= (byte(i)? as u64) << (8 * i);
        }
        let mask = (1u64 << bits) - 1;
        let regen = ((h >> 4) & mask) as usize;
        let csize = ((h >> (4 + bits)) & mask) as usize;
        if regen > self.block_max {
            return bad("more literals than a block holds");
        }
        let mut src = data.get(hl..hl + csize).ok_or(SHORT)?;
        if kind == 2 {
            let (huf, k) = Huf::read(src)?;
            self.huf = Some(huf);
            src = &src[k..];
        }
        let Some(huf) = self.huf.as_ref() else { return bad("treeless literals with no tree before") };
        self.lits.clear();
        self.lits.resize(regen, 0);
        if streams == 1 {
            huf.stream(src, &mut self.lits)?;
        } else {
            if src.len() < 6 {
                return bad("no jump table for four literals streams");
            }
            let s1 = u16::from_le_bytes([src[0], src[1]]) as usize;
            let s2 = u16::from_le_bytes([src[2], src[3]]) as usize;
            let s3 = u16::from_le_bytes([src[4], src[5]]) as usize;
            let rest = &src[6..];
            if s1 + s2 + s3 > rest.len() {
                return bad("literals streams longer than their section");
            }
            let seg = regen.div_ceil(4);
            if 3 * seg > regen {
                return bad("too few literals for four streams");
            }
            let (o1, o) = self.lits.split_at_mut(seg);
            let (o2, o) = o.split_at_mut(seg);
            let (o3, o4) = o.split_at_mut(seg);
            huf.streams4([&rest[..s1], &rest[s1..s1 + s2], &rest[s1 + s2..s1 + s2 + s3], &rest[s1 + s2 + s3..]], [o1, o2, o3, o4])?;
        }
        Ok(hl + csize)
    }

    /// One of the three tables of the sequences section (3.1.1.3.2.1): its mode and, for FSE,
    /// its description at the front of `src`; the bytes it took.
    fn table(slot: &mut Option<Fse>, mode: u8, src: &[u8], default: &[i16], default_log: u32, max_log: u32) -> Result<usize, Error> {
        let max_sym = default.len() - 1;
        match mode {
            0 => {
                if !slot.as_ref().is_some_and(|t| t.predefined) {
                    let mut t = Fse::build(default, default_log)?;
                    t.predefined = true;
                    *slot = Some(t);
                }
                Ok(0)
            }
            1 => {
                let &s = src.first().ok_or(Error::Bad("a block ends inside its sequences header"))?;
                if s as usize > max_sym {
                    return bad("an RLE code over the format's");
                }
                *slot = Some(Fse::rle(s));
                Ok(1)
            }
            2 => {
                let (t, k) = Fse::read(src, max_log, max_sym)?;
                *slot = Some(t);
                Ok(k)
            }
            _ => {
                if slot.is_none() {
                    return bad("a repeated table with no table before");
                }
                Ok(0)
            }
        }
    }

    /// The sequences section (3.1.1.3.2), run into the window; how many bytes the block made.
    fn sequences(&mut self, data: &[u8]) -> Result<usize, Error> {
        const SHORT: Error = Error::Bad("a block ends inside its sequences header");
        let b0 = *data.first().ok_or(SHORT)? as usize;
        let byte = |i: usize| data.get(i).copied().map(|x| x as usize).ok_or(SHORT);
        let (nseq, mut p) = match b0 {
            0 => (0, 1),
            1..=127 => (b0, 1),
            128..=254 => (((b0 - 128) << 8) + byte(1)?, 2),
            _ => (byte(1)? + (byte(2)? << 8) + 0x7F00, 3),
        };
        let at = self.win.len;
        let end = at + self.block_max;
        if nseq == 0 {
            if p != data.len() {
                return bad("bytes after a block with no sequences");
            }
            let n = self.lits.len();
            if n > self.block_max {
                return bad("a block larger than the frame allows");
            }
            self.win.buf[at..at + n].copy_from_slice(&self.lits);
            return Ok(n);
        }
        let modes = byte(p)? as u8;
        p += 1;
        if modes & 3 != 0 {
            return bad("reserved bits set in the sequences header");
        }
        p += Self::table(&mut self.ll, modes >> 6, &data[p..], &LL_DEFAULT, 6, 9)?;
        p += Self::table(&mut self.of, (modes >> 4) & 3, &data[p..], &OF_DEFAULT, 5, 8)?;
        p += Self::table(&mut self.ml, (modes >> 2) & 3, &data[p..], &ML_DEFAULT, 6, 9)?;
        let (Some(ll), Some(of), Some(ml)) = (self.ll.as_mut(), self.of.as_mut(), self.ml.as_mut()) else {
            return bad("a sequences table missing");
        };
        // each table's cells with their values (an offset code's value is 1 << code; RFC 8878
        // 3.1.1.3.2.1.1-2): made once a table
        for (t, base, bits) in [(&mut *ll, &LL_BASE[..], &LL_BITS[..]), (&mut *ml, &ML_BASE[..], &ML_BITS[..])] {
            if t.seq.is_empty() {
                t.seq = t.cells.iter().map(|c| SeqCell { value: base[c.sym as usize], next: c.base, nbits: c.nbits, extra: bits[c.sym as usize] }).collect();
            }
        }
        if of.seq.is_empty() {
            if of.cells.iter().any(|c| c.sym > 31) {
                return bad("an offset code over 31");
            }
            of.seq = of.cells.iter().map(|c| SeqCell { value: 1 << c.sym, next: c.base, nbits: c.nbits, extra: c.sym }).collect();
        }
        let (ll, of, ml) = (&*ll, &*of, &*ml);
        let mut b = Rev::new(data.get(p..).ok_or(SHORT)?)?;
        // the three states: at most 9 + 8 + 9 bits
        let mut ls = b.read(ll.log) as usize;
        let mut os = b.read(of.log) as usize;
        let mut ms = b.read(ml.log) as usize;
        let frame_before = self.win.total() - self.frame_start;
        let window = self.window;
        let lits = &self.lits;
        let ring = self.win.ring;
        let buf = &mut self.win.buf;
        let mut reps = self.reps;
        let mut o = at;
        let mut lit = 0usize;
        for i in 0..nseq {
            let (oc, lc, mc) = (of.seq[os], ll.seq[ls], ml.seq[ms]);
            // at most 31 + 16 bits, then 16 + 26 (the next states): a load before each
            b.reload();
            let of_value = oc.value as u64 + b.read(oc.extra as u32);
            let mlen = (mc.value as u64 + b.read(mc.extra as u32)) as usize;
            b.reload();
            let llen = (lc.value as u64 + b.read(lc.extra as u32)) as usize;
            let offset = if of_value > 3 {
                let x = of_value - 3;
                reps = [x, reps[0], reps[1]];
                x
            } else {
                match of_value - 1 + (llen == 0) as u64 {
                    0 => reps[0],
                    1 => {
                        let x = reps[1];
                        reps = [x, reps[0], reps[2]];
                        x
                    }
                    2 => {
                        let x = reps[2];
                        reps = [x, reps[0], reps[1]];
                        x
                    }
                    _ => {
                        let x = reps[0] - 1;
                        if x == 0 {
                            return bad("a repeat offset of zero");
                        }
                        reps = [x, reps[0], reps[1]];
                        x
                    }
                }
            };
            if i + 1 < nseq {
                ls = lc.next as usize + b.read(lc.nbits as u32) as usize;
                ms = mc.next as usize + b.read(mc.nbits as u32) as usize;
                os = oc.next as usize + b.read(oc.nbits as u32) as usize;
            }
            if b.remaining() < 0 {
                return bad("the sequences run past their bits");
            }
            if lit + llen > lits.len() {
                return bad("a sequence takes more literals than there are");
            }
            if o + llen + mlen > end {
                return bad("a block larger than the frame allows");
            }
            if llen <= 16 && lit + 16 <= lits.len() && o + 16 <= buf.len() {
                // a short run (most are): sixteen bytes in one go; the bytes past it are written
                // over by the match that follows or by the next sequence
                let v: [u8; 16] = lits[lit..lit + 16].try_into().unwrap();
                buf[o..o + 16].copy_from_slice(&v);
            } else {
                buf[o..o + llen].copy_from_slice(&lits[lit..lit + llen]);
            }
            lit += llen;
            o += llen;
            let made = frame_before + (o - at) as u64;
            if offset > made || offset > window {
                return bad("an offset before the start of the frame or the window");
            }
            copy_match_ring(buf, ring, o, offset as usize, mlen);
            o += mlen;
        }
        if b.remaining() != 0 {
            return bad("the sequences' bits are not all used");
        }
        let rest = lits.len() - lit;
        if o + rest > end {
            return bad("a block larger than the frame allows");
        }
        buf[o..o + rest].copy_from_slice(&lits[lit..]);
        o += rest;
        self.reps = reps;
        Ok(o - at)
    }
}

impl<R: Read> Read for ZstdReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.win.pos < self.win.len {
                return Ok(self.win.hand_out(buf));
            }
            if let Some(e) = self.failed.clone() {
                return Err(to_io(e));
            }
            if self.st == St::Done {
                return Ok(0);
            }
            self.inp.begin();
            if let Err(e) = self.advance() {
                self.failed = Some(e.clone());
                if let Some(io) = self.inp.io_err.take() {
                    return Err(io);
                }
            } else if self.win.pos == self.win.len && self.inp.stalled {
                return Err(would_block());
            }
        }
    }
}

/// The data of every frame in `data`, at most `limit` bytes, windows up to 8 MiB.
pub fn unzstd(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    super::zlib::read_all(ZstdReader::with_limit(data, limit as u64), limit)
}
