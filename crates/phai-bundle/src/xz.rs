//! `.xz` read as a stream: the container from "The .xz File Format" 1.2.1, LZMA2 and LZMA from the LZMA specification.
//!
//! One LZMA2 filter (what `dpkg-deb` and `xz` write; no BCJ or delta); one stream; any number of blocks. Everything the file says of itself
//! is checked: the headers' CRC-32, each block's own check, the padding, the index against the blocks met, the footer.
//! What if: a dictionary larger than allowed (refused before a byte of it is taken), an output without end (`out_limit`), a distance before the
//! beginning, a chunk that ends early or late, a file cut anywhere: each an error, never a panic and never fewer bytes said to be all.

use std::io::{self, Read};

/// The dictionary allowed: `xz -9` asks for 64 MiB.
pub const DICTIONARY: usize = 64 << 20;

const fn table32() -> [u32; 256] {
    let (mut t, mut n) = ([0u32; 256], 0);
    while n < 256 {
        let (mut c, mut k) = (n as u32, 0);
        while k < 8 {
            c = if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 };
            k += 1;
        }
        t[n] = c;
        n += 1;
    }
    t
}

const fn table64() -> [u64; 256] {
    let (mut t, mut n) = ([0u64; 256], 0);
    while n < 256 {
        let (mut c, mut k) = (n as u64, 0);
        while k < 8 {
            c = if c & 1 != 0 { c >> 1 ^ 0xC96C_5795_D787_0F42 } else { c >> 1 };
            k += 1;
        }
        t[n] = c;
        n += 1;
    }
    t
}

static T32: [u32; 256] = table32();
static T64: [u64; 256] = table64();

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |c, &b| T32[(c as u8 ^ b) as usize] ^ c >> 8)
}

fn bad(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// The reader below, its bytes counted.
struct Counted<R> {
    inner: R,
    at: u64,
}

impl<R: Read> Counted<R> {
    fn take<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut b = [0; N];
        self.fill(&mut b)?;
        Ok(b)
    }

    fn fill(&mut self, b: &mut [u8]) -> io::Result<()> {
        self.inner.read_exact(b)?;
        self.at += b.len() as u64;
        Ok(())
    }
}

/// A number of 7 bits a byte, 63 at most, never written longer than it need be (1.2).
fn number(mut next: impl FnMut() -> io::Result<u8>) -> io::Result<u64> {
    let mut n = 0;
    for i in 0..9 {
        let b = next()?;
        n |= u64::from(b & 0x7F) << (7 * i);
        if b & 0x80 == 0 {
            return if b == 0 && i > 0 { Err(bad("xz: a number written too long")) } else { Ok(n) };
        }
    }
    Err(bad("xz: a number too large"))
}

const HALF: u16 = 1024;

/// The range decoder over one chunk.
struct Range<'a> {
    data: &'a [u8],
    at: usize,
    range: u32,
    code: u32,
}

impl<'a> Range<'a> {
    fn new(data: &'a [u8]) -> io::Result<Range<'a>> {
        match data {
            [0, a, b, c, d, ..] => Ok(Range { data, at: 5, range: !0, code: u32::from_be_bytes([*a, *b, *c, *d]) }),
            _ => Err(bad("xz: a chunk's beginning")),
        }
    }

    #[inline]
    fn more(&mut self) {
        if self.range < 1 << 24 {
            self.range <<= 8;
            // Past the end zeros come, and `at` tells it: the chunk is refused when it ends.
            self.code = self.code << 8 | u32::from(self.data.get(self.at).copied().unwrap_or(0));
            self.at += 1;
        }
    }

    #[inline]
    fn bit(&mut self, p: &mut u16) -> usize {
        self.more();
        let bound = (self.range >> 11) * u32::from(*p);
        if self.code < bound {
            self.range = bound;
            *p += (2048 - *p) >> 5;
            0
        } else {
            self.range -= bound;
            self.code -= bound;
            *p -= *p >> 5;
            1
        }
    }

    fn straight(&mut self, bits: u32) -> usize {
        (0..bits).fold(0, |n, _| {
            self.more();
            self.range >>= 1;
            let one = self.code >= self.range;
            if one {
                self.code -= self.range;
            }
            n << 1 | usize::from(one)
        })
    }

    fn tree(&mut self, p: &mut [u16], bits: u32) -> usize {
        (0..bits).fold(1, |m, _| m << 1 | self.bit(&mut p[m])) - (1 << bits)
    }

    /// The lowest bit first. `p[0]` is node 1.
    fn tree_back(&mut self, p: &mut [u16], bits: u32) -> usize {
        let (mut m, mut n) = (1, 0);
        for i in 0..bits {
            let b = self.bit(&mut p[m - 1]);
            m = m << 1 | b;
            n |= b << i;
        }
        n
    }
}

struct Lengths {
    choice: [u16; 2],
    low: [[u16; 8]; 16],
    middle: [[u16; 8]; 16],
    high: [u16; 256],
}

impl Lengths {
    const NEW: Lengths = Lengths { choice: [HALF; 2], low: [[HALF; 8]; 16], middle: [[HALF; 8]; 16], high: [HALF; 256] };

    fn read(&mut self, r: &mut Range, place: usize) -> usize {
        2 + if r.bit(&mut self.choice[0]) == 0 {
            r.tree(&mut self.low[place], 3)
        } else if r.bit(&mut self.choice[1]) == 0 {
            8 + r.tree(&mut self.middle[place], 3)
        } else {
            16 + r.tree(&mut self.high, 8)
        }
    }
}

/// The probabilities, all even at a reset.
struct Odds {
    state: usize,
    rep: [usize; 4],
    is_match: [[u16; 16]; 12],
    is_rep: [u16; 12],
    rep_which: [[u16; 12]; 3],
    rep_long: [[u16; 16]; 12],
    slot: [[u16; 64]; 4],
    distance: [u16; 115],
    align: [u16; 15],
    length: Lengths,
    rep_length: Lengths,
}

impl Odds {
    const NEW: Odds = Odds {
        state: 0,
        rep: [0; 4],
        is_match: [[HALF; 16]; 12],
        is_rep: [HALF; 12],
        rep_which: [[HALF; 12]; 3],
        rep_long: [[HALF; 16]; 12],
        slot: [[HALF; 64]; 4],
        distance: [HALF; 115],
        align: [HALF; 15],
        length: Lengths::NEW,
        rep_length: Lengths::NEW,
    };
}

struct Lzma {
    /// lc, lp, pb; none until a chunk gives them.
    shape: Option<(u32, u32, u32)>,
    odds: Box<Odds>,
    literal: Vec<[u16; 0x300]>,
    /// The last bytes given out, round and round; grown as they come, `most` long at the most.
    window: Vec<u8>,
    most: usize,
    /// Bytes since the dictionary was last begun anew: what the places' low bits are taken from, over chunks of either kind.
    total: u64,
}

impl Lzma {
    fn new(most: usize) -> Lzma {
        Lzma { shape: None, odds: Box::new(Odds::NEW), literal: Vec::new(), window: Vec::new(), most, total: 0 }
    }

    fn begin_dictionary(&mut self) {
        self.window.clear();
        self.total = 0;
    }

    fn begin_state(&mut self) {
        *self.odds = Odds::NEW;
        let (lc, lp, _) = self.shape.unwrap_or_default();
        self.literal.clear();
        self.literal.resize(1 << (lc + lp), [HALF; 0x300]);
    }

    #[inline]
    fn put(&mut self, b: u8, out: &mut Vec<u8>) {
        if self.window.len() < self.most {
            self.window.push(b);
        } else {
            let at = (self.total % self.most as u64) as usize;
            self.window[at] = b;
        }
        self.total += 1;
        out.push(b);
    }

    #[inline]
    fn back(&self, distance: usize) -> io::Result<u8> {
        if distance >= self.window.len() {
            return Err(bad("xz: a distance before the beginning"));
        }
        let at = if self.window.len() < self.most { self.window.len() - 1 - distance } else { ((self.total - 1 - distance as u64) % self.most as u64) as usize };
        Ok(self.window[at])
    }

    fn chunk(&mut self, packed: &[u8], length: usize, out: &mut Vec<u8>) -> io::Result<()> {
        let (lc, lp, pb) = self.shape.ok_or(bad("xz: a chunk before its properties"))?;
        if self.literal.is_empty() {
            return Err(bad("xz: a chunk before its state"));
        }
        let mut r = Range::new(packed)?;
        let end = out.len() + length;
        while out.len() < end {
            let place = self.total as usize & ((1 << pb) - 1);
            let s = self.odds.state;
            if r.bit(&mut self.odds.is_match[s][place]) == 0 {
                let before = if self.total == 0 { 0 } else { self.back(0)? };
                let which = (self.total as usize & ((1 << lp) - 1)) << lc | usize::from(before) >> (8 - lc);
                let mut n = 1;
                if s >= 7 {
                    let mut like = usize::from(self.back(self.odds.rep[0])?);
                    while n < 0x100 {
                        let want = like >> 7 & 1;
                        like <<= 1;
                        let b = r.bit(&mut self.literal[which][(1 + want) << 8 | n]);
                        n = n << 1 | b;
                        if b != want {
                            break;
                        }
                    }
                }
                while n < 0x100 {
                    n = n << 1 | r.bit(&mut self.literal[which][n]);
                }
                self.put(n as u8, out);
                self.odds.state = match s {
                    0..=3 => 0,
                    4..=9 => s - 3,
                    _ => s - 6,
                };
                continue;
            }
            let length;
            let o = &mut *self.odds;
            if r.bit(&mut o.is_rep[s]) == 0 {
                length = o.length.read(&mut r, place);
                o.state = if s < 7 { 7 } else { 10 };
                let slot = r.tree(&mut o.slot[(length - 2).min(3)], 6);
                let distance = if slot < 4 {
                    slot
                } else {
                    let bits = (slot >> 1) as u32 - 1;
                    let from = (2 | slot & 1) << bits;
                    if slot < 14 {
                        from + r.tree_back(&mut o.distance[from - slot..], bits)
                    } else {
                        // Slot 63 and all ones is LZMA's end mark, which LZMA2 has not: the distance is then past any dictionary, and refused.
                        from + (r.straight(bits - 4) << 4) + r.tree_back(&mut o.align, 4)
                    }
                };
                o.rep = [distance, o.rep[0], o.rep[1], o.rep[2]];
            } else {
                if r.bit(&mut o.rep_which[0][s]) == 0 {
                    if r.bit(&mut o.rep_long[s][place]) == 0 {
                        o.state = if s < 7 { 9 } else { 11 };
                        let b = self.back(self.odds.rep[0])?;
                        self.put(b, out);
                        continue;
                    }
                } else {
                    let n = if r.bit(&mut o.rep_which[1][s]) == 0 {
                        1
                    } else {
                        2 + r.bit(&mut o.rep_which[2][s])
                    };
                    o.rep[..=n].rotate_right(1);
                }
                length = o.rep_length.read(&mut r, place);
                o.state = if s < 7 { 8 } else { 11 };
            }
            if length > end - out.len() {
                return Err(bad("xz: a match past its chunk"));
            }
            let distance = self.odds.rep[0];
            for _ in 0..length {
                let b = self.back(distance)?;
                self.put(b, out);
            }
        }
        r.more();
        if r.at != packed.len() || r.code != 0 {
            return Err(bad("xz: a chunk that does not end where it says"));
        }
        Ok(())
    }
}

enum Check {
    None,
    Crc32(u32),
    Crc64(u64),
    Sha256(Box<phai_crypto::Sha256>),
}

/// The bytes inside an `.xz` stream.
pub struct XzReader<R: Read> {
    from: Counted<R>,
    dictionary: usize,
    left: u64,
    /// The stream's flags once its header was read.
    flags: Option<[u8; 2]>,
    block: Option<Block>,
    /// Of each block: its size without padding, and how much came out of it.
    met: Vec<(u64, u64)>,
    buf: Vec<u8>,
    at: usize,
    ended: bool,
}

struct Block {
    lzma: Lzma,
    check: Check,
    began: u64,
    came: u64,
    /// What its header says of the packed and unpacked size, and how long that header is.
    says: (Option<u64>, Option<u64>),
    header: u64,
}

impl<R: Read> XzReader<R> {
    /// `out_limit`: a file that unpacks to more is refused.
    pub fn new(from: R, dictionary: usize, out_limit: u64) -> XzReader<R> {
        XzReader { from: Counted { inner: from, at: 0 }, dictionary, left: out_limit, flags: None, block: None, met: Vec::new(), buf: Vec::new(), at: 0, ended: false }
    }

    fn begin(&mut self) -> io::Result<[u8; 2]> {
        let h: [u8; 12] = self.from.take()?;
        if h[..6] != [0xFD, b'7', b'z', b'X', b'Z', 0] {
            return Err(bad("xz: not an .xz file"));
        }
        if crc32(&h[6..8]).to_le_bytes() != h[8..] {
            return Err(bad("xz: the header is damaged"));
        }
        if h[6] != 0 || !matches!(h[7], 0 | 1 | 4 | 10) {
            return Err(bad("xz: a kind of check not known"));
        }
        self.flags = Some([h[6], h[7]]);
        Ok([h[6], h[7]])
    }

    /// The next block's header; none when the index comes in its place.
    fn block(&mut self, check: u8) -> io::Result<Option<Block>> {
        let began = self.from.at;
        let [size] = self.from.take()?;
        if size == 0 {
            return Ok(None);
        }
        let mut h = vec![size; (usize::from(size) + 1) * 4];
        self.from.fill(&mut h[1..])?;
        let (h, crc) = h.split_at(h.len() - 4);
        if crc32(h).to_le_bytes() != crc {
            return Err(bad("xz: a block's header is damaged"));
        }
        if h[1] & 0x3F != 0 {
            return Err(bad("xz: a filter besides LZMA2"));
        }
        let mut rest = h[2..].iter().copied();
        let mut next = || rest.next().ok_or(bad("xz: a block's header too short"));
        let packed = if h[1] & 0x40 != 0 { Some(number(&mut next)?) } else { None };
        let whole = if h[1] & 0x80 != 0 { Some(number(&mut next)?) } else { None };
        if number(&mut next)? != 0x21 || number(&mut next)? != 1 {
            return Err(bad("xz: a filter besides LZMA2"));
        }
        let d = next()?;
        if rest.any(|b| b != 0) {
            return Err(bad("xz: a block's header padding"));
        }
        let size = match d {
            0..=39 => (2 | u64::from(d) & 1) << (d / 2 + 11),
            40 => u64::from(u32::MAX),
            _ => return Err(bad("xz: a dictionary's size not known")),
        };
        if size > self.dictionary as u64 {
            return Err(bad("xz: a dictionary larger than allowed"));
        }
        let check = match check {
            0 => Check::None,
            1 => Check::Crc32(!0),
            4 => Check::Crc64(!0),
            _ => Check::Sha256(Box::new(phai_crypto::Sha256::new())),
        };
        let header = self.from.at - began;
        Ok(Some(Block { lzma: Lzma::new(size as usize), check, began: self.from.at, came: 0, says: (packed, whole), header }))
    }

    /// The end of a block (3.2 to 3.4): what it said of its size, the padding, its check.
    fn end_block(&mut self, b: Block) -> io::Result<()> {
        let packed = self.from.at - b.began;
        if b.says.0.is_some_and(|n| n != packed) || b.says.1.is_some_and(|n| n != b.came) {
            return Err(bad("xz: a block of another size than it says"));
        }
        while self.from.at % 4 != 0 {
            if self.from.take()? != [0] {
                return Err(bad("xz: a block's padding"));
            }
        }
        let (long, right) = match b.check {
            Check::None => (0, true),
            Check::Crc32(c) => (4, self.from.take()? == (!c).to_le_bytes()),
            Check::Crc64(c) => (8, self.from.take()? == (!c).to_le_bytes()),
            Check::Sha256(h) => (32, self.from.take::<32>()? == h.finish()),
        };
        if !right {
            return Err(bad("xz: the contents are damaged"));
        }
        self.met.push((b.header + packed + long, b.came));
        Ok(())
    }

    /// The index and the footer (4 and 2.1.2), and nothing after them.
    fn end(&mut self, flags: [u8; 2]) -> io::Result<()> {
        let mut index = vec![0u8];
        let from = &mut self.from;
        let mut next = || {
            let [b] = from.take()?;
            index.push(b);
            Ok(b)
        };
        if number(&mut next)? != self.met.len() as u64 {
            return Err(bad("xz: the index names other blocks"));
        }
        for m in &self.met {
            if (number(&mut next)?, number(&mut next)?) != *m {
                return Err(bad("xz: the index names other blocks"));
            }
        }
        while index.len() % 4 != 0 {
            let [b] = from.take()?;
            if b != 0 {
                return Err(bad("xz: the index's padding"));
            }
            index.push(b);
        }
        let crc: [u8; 4] = from.take()?;
        let f: [u8; 12] = from.take()?;
        let back = (u64::from(u32::from_le_bytes([f[4], f[5], f[6], f[7]])) + 1) * 4;
        if crc != crc32(&index).to_le_bytes() || crc32(&f[4..10]).to_le_bytes() != f[..4] || back != index.len() as u64 + 4 || f[8..10] != flags || &f[10..] != b"YZ" {
            return Err(bad("xz: the end is damaged"));
        }
        if from.inner.read(&mut [0])? != 0 {
            return Err(bad("xz: something after the end"));
        }
        self.ended = true;
        Ok(())
    }

    /// The next piece into `buf`; it stays empty at the end.
    fn more(&mut self) -> io::Result<()> {
        self.buf.clear();
        self.at = 0;
        while self.buf.is_empty() && !self.ended {
            let flags = match self.flags {
                Some(f) => f,
                None => self.begin()?,
            };
            let mut b = match self.block.take() {
                Some(b) => b,
                None => match self.block(flags[1])? {
                    Some(b) => b,
                    None => return self.end(flags),
                },
            };
            let [control] = self.from.take()?;
            if control == 0 {
                self.end_block(b)?;
                continue;
            }
            let [h, l] = self.from.take()?;
            let mut long = usize::from(h) << 8 | usize::from(l);
            let mut packed = 0;
            if control >= 0x80 {
                long |= usize::from(control & 0x1F) << 16;
                let two: [u8; 2] = self.from.take()?;
                packed = usize::from(u16::from_be_bytes(two)) + 1;
            } else if control > 2 {
                return Err(bad("xz: a chunk of no known kind"));
            }
            long += 1;
            self.left = self.left.checked_sub(long as u64).ok_or(bad("xz: it unpacks to more than is allowed"))?;
            let fresh = control == 1 || control >= 0xE0;
            if fresh {
                b.lzma.begin_dictionary();
            } else if b.came == 0 {
                return Err(bad("xz: a block that does not begin its dictionary"));
            }
            if control >= 0x80 {
                if control >= 0xC0 {
                    let [p] = self.from.take()?;
                    let (lc, lp, pb) = (u32::from(p % 9), u32::from(p / 9 % 5), u32::from(p / 45));
                    if p >= 225 || lc + lp > 4 {
                        return Err(bad("xz: properties not allowed"));
                    }
                    b.lzma.shape = Some((lc, lp, pb));
                }
                if control >= 0xA0 {
                    b.lzma.begin_state();
                }
                let mut p = vec![0; packed];
                self.from.fill(&mut p)?;
                self.buf.reserve(long);
                b.lzma.chunk(&p, long, &mut self.buf)?;
            } else {
                let mut plain = vec![0; long];
                self.from.fill(&mut plain)?;
                plain.iter().for_each(|&c| b.lzma.put(c, &mut self.buf));
            }
            b.came += long as u64;
            match &mut b.check {
                Check::None => {}
                Check::Crc32(c) => *c = self.buf.iter().fold(*c, |c, &b| T32[(c as u8 ^ b) as usize] ^ c >> 8),
                Check::Crc64(c) => *c = self.buf.iter().fold(*c, |c, &b| T64[(c as u8 ^ b) as usize] ^ c >> 8),
                Check::Sha256(h) => h.update(&self.buf),
            }
            self.block = Some(b);
        }
        Ok(())
    }
}

impl<R: Read> Read for XzReader<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.at == self.buf.len() && !out.is_empty() {
            self.more()?;
        }
        let n = out.len().min(self.buf.len() - self.at);
        out[..n].copy_from_slice(&self.buf[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}
