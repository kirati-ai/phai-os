//! The compressor: LZ77 with a hash of three bytes, chains of earlier places in a 32 KiB window
//! (memory bounded by the window, not the input), lazy matching on the higher levels, written as
//! one block with the fixed codes of RFC 1951 3.2.6, or as stored blocks (3.2.4) when that is
//! smaller. Every match is checked byte by byte against the input, so a stale table entry can only
//! cost time, never correctness.

use super::{DIST_BASE, DIST_EXTRA, LEN_BASE, LEN_EXTRA};

const WINDOW: usize = 32768;
const HASH_BITS: u32 = 15;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
const SKIP_AFTER: usize = 128;

/// The fixed literal/length code of 3.2.6 for every symbol: (code written from its highest bit, so
/// already reversed for the low-bit-first stream, length).
const fn fixed_table() -> [(u16, u8); 288] {
    let mut t = [(0u16, 0u8); 288];
    let mut s = 0;
    while s < 288 {
        let (code, len): (u32, u32) = if s < 144 {
            (0x30 + s as u32, 8)
        } else if s < 256 {
            (0x190 + s as u32 - 144, 9)
        } else if s < 280 {
            (s as u32 - 256, 7)
        } else {
            (0xc0 + s as u32 - 280, 8)
        };
        let rev = (code.reverse_bits() >> (32 - len)) as u16;
        t[s] = (rev, len as u8);
        s += 1;
    }
    t
}
pub(crate) static FIXED: [(u16, u8); 288] = fixed_table();

/// The length symbol (0..29, from 257) of each match length 3..=258.
const fn len_symbols() -> [u8; 259] {
    let mut t = [0u8; 259];
    let mut l = 3;
    while l <= 258 {
        let mut i = 28;
        while LEN_BASE[i] as usize > l {
            i -= 1;
        }
        t[l] = i as u8;
        l += 1;
    }
    t
}
static LEN_SYM: [u8; 259] = len_symbols();

/// The distance code of `dist` (1..=32768): 3.2.5's table by arithmetic.
#[inline]
fn dist_symbol(dist: usize) -> usize {
    let d = dist - 1;
    if d < 4 {
        d
    } else {
        let n = (usize::BITS - d.leading_zeros()) as usize; // bits of d
        2 * (n - 1) + ((d >> (n - 2)) & 1)
    }
}

pub(crate) struct Writer {
    pub(crate) out: Vec<u8>,
    pub(crate) bit: u64,
    pub(crate) bits: u32,
}

impl Writer {
    /// `n` bits (at most 32), the first one written the lowest.
    #[inline]
    pub(crate) fn put(&mut self, v: u32, n: u32) {
        self.bit |= (v as u64) << self.bits;
        self.bits += n;
        if self.bits >= 32 {
            self.out.extend_from_slice(&(self.bit as u32).to_le_bytes());
            self.bit >>= 32;
            self.bits -= 32;
        }
    }

    /// A Huffman code, written from its highest bit.
    #[cfg(test)]
    pub(crate) fn code(&mut self, code: u32, len: u32) {
        self.put(code.reverse_bits() >> (32 - len), len);
    }

    pub(crate) fn literal(&mut self, sym: u32) {
        let (c, l) = FIXED[sym as usize];
        self.put(c as u32, l as u32);
    }

    pub(crate) fn finish(mut self) -> Vec<u8> {
        while self.bits > 0 {
            self.out.push(self.bit as u8);
            self.bit >>= 8;
            self.bits = self.bits.saturating_sub(8);
        }
        self.out
    }
}

/// How hard a level looks: chain length, a match this long is taken at once, lazy matching is
/// tried for matches shorter than `lazy` (0 = greedy), matches longer than `insert` are not
/// entered into the tables.
struct Params {
    chain: u32,
    nice: usize,
    lazy: usize,
    insert: usize,
}

fn params(level: u32) -> Params {
    let (chain, nice, lazy, insert) = match level {
        1 => (1, 8, 0, 8),
        2 => (2, 16, 0, 16),
        3 => (4, 16, 0, 32),
        4 => (8, 32, 0, 64),
        5 => (16, 64, 0, 128),
        6 => (4, 16, 8, 258),
        7 => (8, 32, 16, 258),
        8 => (32, 128, 64, 258),
        _ => (128, 258, 258, 258),
    };
    Params { chain, nice, lazy, insert }
}

#[inline]
fn hash3(d: &[u8], i: usize) -> usize {
    let v = match d.get(i..i + 4) {
        Some(b) => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) & 0xff_ffff,
        None => d[i] as u32 | (d[i + 1] as u32) << 8 | (d[i + 2] as u32) << 16,
    };
    (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

#[inline]
fn match_len(d: &[u8], a: usize, b: usize, max: usize) -> usize {
    let mut l = 0;
    while l + 8 <= max {
        let x = u64::from_le_bytes(d[a + l..a + l + 8].try_into().unwrap()) ^ u64::from_le_bytes(d[b + l..b + l + 8].try_into().unwrap());
        if x != 0 {
            return l + (x.trailing_zeros() / 8) as usize;
        }
        l += 8;
    }
    while l < max && d[a + l] == d[b + l] {
        l += 1;
    }
    l
}

struct Finder<'a> {
    d: &'a [u8],
    /// The latest place of each hash (as u32: wraps on inputs over 4 GiB, which only costs hits).
    head: Vec<u32>,
    /// The place before it with the same hash, by place modulo the window.
    prev: Vec<u32>,
}

impl Finder<'_> {
    #[inline]
    fn insert(&mut self, i: usize) {
        if i + MIN_MATCH <= self.d.len() {
            let h = hash3(self.d, i);
            self.prev[i & (WINDOW - 1)] = self.head[h];
            self.head[h] = i as u32;
        }
    }

    /// The longest earlier match at `i` (length, distance), looking at `chain` places at most.
    /// `have` is a length to beat (a match already in hand).
    fn find(&self, i: usize, have: usize, p: &Params) -> (usize, usize) {
        let d = self.d;
        let max = (d.len() - i).min(MAX_MATCH);
        if max < MIN_MATCH {
            return (0, 0);
        }
        let (mut best, mut best_d) = (have.max(MIN_MATCH - 1), 0);
        if best >= max {
            return (0, 0);
        }
        let mut cand = self.head[hash3(d, i)];
        let mut last = 0usize;
        let mut chain = p.chain;
        loop {
            let dist = (i as u32).wrapping_sub(cand) as usize;
            // the chain must only go back in time (a slot of the ring may have been reused)
            if dist <= last || dist > WINDOW || dist > i {
                break;
            }
            let c = i - dist;
            if d[c + best] == d[i + best] {
                let l = match_len(d, c, i, max);
                if l > best {
                    best = l;
                    best_d = dist;
                    if l >= p.nice || l >= max {
                        break;
                    }
                }
            }
            last = dist;
            chain -= 1;
            if chain == 0 {
                break;
            }
            cand = self.prev[c & (WINDOW - 1)];
        }
        if best_d == 0 || (best == MIN_MATCH && best_d > 4096) {
            (0, 0)
        } else {
            (best, best_d)
        }
    }
}

#[inline]
fn put_match(w: &mut Writer, len: usize, dist: usize) {
    let ls = LEN_SYM[len] as usize;
    let (c, l) = FIXED[257 + ls];
    let (l, ex) = (l as u32, LEN_EXTRA[ls] as u32);
    let ds = dist_symbol(dist);
    let dex = DIST_EXTRA[ds] as u32;
    let drev = (ds as u32).reverse_bits() >> 27;
    // at most 9 + 5 + 5 + 13 = 32 bits in one go
    let v = c as u64 | ((len - LEN_BASE[ls] as usize) as u64) << l | (drev as u64) << (l + ex) | ((dist - DIST_BASE[ds] as usize) as u64) << (l + ex + 5);
    let n = l + ex + 5 + dex;
    w.bit |= v << w.bits;
    w.bits += n;
    if w.bits >= 32 {
        w.out.extend_from_slice(&(w.bit as u32).to_le_bytes());
        w.bit >>= 32;
        w.bits -= 32;
    }
}

/// Stored blocks (3.2.4): the data as it is, 5 bytes more for every 65535.
fn stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 65535 * 5 + 5);
    let mut chunks = data.chunks(65535).peekable();
    if chunks.peek().is_none() {
        out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    while let Some(c) = chunks.next() {
        out.push(chunks.peek().is_none() as u8);
        out.extend_from_slice(&(c.len() as u16).to_le_bytes());
        out.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        out.extend_from_slice(c);
    }
    out
}

/// Deflates `data` at a level 0 (stored), 1 (fastest) to 9 (smallest); 6 is what [`deflate`] uses.
pub fn deflate_level(data: &[u8], level: u32) -> Vec<u8> {
    if level == 0 {
        return stored(data);
    }
    let p = params(level.min(9));
    let n = data.len();
    let mut w = Writer { out: Vec::with_capacity(n / 3 + 64), bit: 0, bits: 0 };
    w.put(1, 1); // the last block
    w.put(1, 2); // fixed codes
    let mut f = Finder { d: data, head: vec![0; 1 << HASH_BITS], prev: vec![0; WINDOW] };
    let mut i = 0;
    // a match found at `i` while looking ahead from `i - 1`
    let mut carried: Option<(usize, usize)> = None;
    // literals in a row since the last match: after SKIP_AFTER the data looks incompressible and
    // the finder looks at fewer places, as more of them go by (up to one in 33)
    let mut miss = 0usize;
    while i < n {
        if miss >= SKIP_AFTER && carried.is_none() {
            let run = ((miss - SKIP_AFTER) / 32 + 1).min(32).min(n - i);
            for &b in &data[i..i + run] {
                w.literal(b as u32);
            }
            i += run;
            miss += run;
            continue;
        }
        let (len, dist) = match carried.take() {
            Some(m) => m,
            None => f.find(i, 0, &p),
        };
        f.insert(i);
        if len >= MIN_MATCH {
            if p.lazy > 0 && len < p.lazy && i + 1 < n {
                let nxt = f.find(i + 1, len, &p);
                if nxt.0 > len {
                    w.literal(data[i] as u32);
                    carried = Some(nxt);
                    i += 1;
                    continue;
                }
            }
            miss = 0;
            put_match(&mut w, len, dist);
            if len <= p.insert {
                for k in i + 1..i + len {
                    f.insert(k);
                }
            }
            i += len;
        } else {
            w.literal(data[i] as u32);
            miss += 1;
            i += 1;
        }
    }
    w.literal(256);
    let out = w.finish();
    if n > 0 && out.len() > n + n / 65535 * 5 + 5 {
        return stored(data);
    }
    out
}
