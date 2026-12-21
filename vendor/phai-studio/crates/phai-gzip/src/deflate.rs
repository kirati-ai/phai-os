//! The compressor, written from RFC 1951. LZ77: a hash of three bytes, chains of earlier places in
//! a 32 KiB window, a chain length bounded per level, lazy matching on levels 4-9. The symbols are
//! gathered into blocks (at most `SYM_MAX` symbols, `RAW_MAX` bytes of input), and each block is
//! written the smallest of three ways (3.2.3): stored (3.2.4), the fixed codes (3.2.6), or codes
//! made for it (3.2.7): code lengths from the block's own counts, at most 15 bits (7 for the code
//! of the code lengths), by package-merge; the lengths run-length coded with 16, 17 and 18.
//!
//! Memory is bounded by the window and one block, never by the input: [`Deflater`] takes the input
//! in pieces and keeps about 800 KiB of it; [`deflate_level`] reads a whole slice in place. Both
//! give the same bytes for the same input (inputs of 32 KiB or more; smaller ones get smaller
//! tables). Every match is checked byte by byte against the input, so a stale table entry (a chain
//! slot reused, a place that wrapped past 4 GiB) costs only time, never correctness.

use super::{DIST_BASE, DIST_EXTRA, LEN_BASE, LEN_EXTRA};

const WINDOW: usize = 32768;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
/// Symbols in one block at most: a block's codes are fitted to them.
const SYM_MAX: usize = 16384;
/// Input bytes in one block at most: four whole stored blocks, so a block that does not shrink is
/// stored in 65535-byte pieces, and a stream keeps at most this much behind the place it looks at.
const RAW_MAX: usize = 4 * 65535;
/// What must follow a place before it is looked at: the 258 bytes of a match at the next place
/// (lazy matching) and the 4 bytes the hash reads.
const LOOK: usize = MAX_MATCH + 1 + 8;
/// The order the code length code's lengths are written in (3.2.7).
const CL_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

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

/// The fixed distance code: five bits, reversed.
const fn fixed_dist() -> [(u16, u8); 30] {
    let mut t = [(0u16, 0u8); 30];
    let mut s = 0;
    while s < 30 {
        t[s] = (((s as u32).reverse_bits() >> 27) as u16, 5);
        s += 1;
    }
    t
}
static FIXED_DIST: [(u16, u8); 30] = fixed_dist();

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

    #[cfg(test)]
    pub(crate) fn literal(&mut self, sym: u32) {
        let (c, l) = FIXED[sym as usize];
        self.put(c as u32, l as u32);
    }

    /// Zero bits to the next byte, and every whole byte out (before a stored block's length).
    fn align(&mut self) {
        self.put(0, (8 - self.bits % 8) % 8);
        while self.bits > 0 {
            self.out.push(self.bit as u8);
            self.bit >>= 8;
            self.bits -= 8;
        }
    }

    /// The whole bytes written so far moved to the end of `out` (the bits of a byte not yet whole
    /// stay).
    pub(crate) fn drain_into(&mut self, out: &mut Vec<u8>) {
        while self.bits >= 8 {
            self.out.push(self.bit as u8);
            self.bit >>= 8;
            self.bits -= 8;
        }
        out.append(&mut self.out);
    }

    /// Zero bits to the next byte boundary.
    pub(crate) fn pad(&mut self) {
        self.put(0, (8 - self.bits % 8) % 8);
    }

    /// Every bit `other` holds, after this writer's.
    pub(crate) fn append(&mut self, other: &Writer) {
        let (chunks, rest) = other.out.as_chunks::<4>();
        for c in chunks {
            self.put(u32::from_le_bytes(*c), 32);
        }
        for &b in rest {
            self.put(b as u32, 8);
        }
        if other.bits > 0 {
            self.put((other.bit & ((1u64 << other.bits) - 1)) as u32, other.bits);
        }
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

/// Code lengths for symbols counted `freq` times, none longer than `limit` bits, the code complete
/// (Kraft's sum exactly 1): package-merge (Larmore and Hirschberg), which gives the smallest total
/// among codes so limited. Symbols not counted get 0. When fewer than two symbols are counted, two
/// get length 1 (the one counted and a neighbour), so every code a block writes is complete: some
/// readers refuse an incomplete one.
pub(crate) fn code_lengths(freq: &[u32], limit: u32, lens: &mut [u8]) {
    code_lengths_in::<288, 576>(freq, limit, lens)
}

/// [`code_lengths`] for alphabets of up to `MAXN` symbols (Brotli's commands have 704).
pub(crate) fn code_lengths_in<const MAXN: usize, const MAXN2: usize>(freq: &[u32], limit: u32, lens: &mut [u8]) {
    // every list on the stack: a block asks for three codes, and a small stream is mostly blocks'
    // fixed costs (no allocation here)
    const MAXL: usize = 15;
    assert!(freq.len() <= MAXN && (1..=MAXL as u32).contains(&limit));
    lens.fill(0);
    let mut leaves = [(0u64, 0usize); MAXN];
    let mut n = 0;
    for (s, &f) in freq.iter().enumerate() {
        if f > 0 {
            leaves[n] = (f as u64, s);
            n += 1;
        }
    }
    if n < 2 {
        let s = if n == 1 { leaves[0].1 } else { 0 };
        lens[s] = 1;
        lens[if s == 0 { 1 } else { s - 1 }] = 1;
        return;
    }
    let leaves = &mut leaves[..n];
    leaves.sort_unstable();
    debug_assert!(n <= 1 << limit);
    // a Huffman code first (Moffat and Katajainen's in-place way, linear on sorted counts): when it
    // stays within the limit it is the shortest code, which is what package-merge would give in
    // total; only a deeper one needs package-merge
    let mut depth = [0u64; MAXN];
    for (d, l) in depth.iter_mut().zip(leaves.iter()) {
        *d = l.0;
    }
    huffman_depths(&mut depth[..n]);
    if depth[..n].iter().all(|&d| d <= limit as u64) {
        for (l, &d) in leaves.iter().zip(depth.iter()) {
            lens[l.1] = d as u8;
        }
        return;
    }
    // the lists, from the deepest level up: which items are leaves (true) or packages (false); a
    // list holds the n leaves and at most n - 1 packages
    let mut kinds = [[false; MAXN2]; MAXL];
    kinds[0][..n].fill(true);
    let (mut weights, mut merged) = ([0u64; MAXN2], [0u64; MAXN2]);
    for (w, l) in weights.iter_mut().zip(leaves.iter()) {
        *w = l.0;
    }
    let mut len = n;
    for kind in kinds.iter_mut().take(limit as usize).skip(1) {
        let packages = len / 2;
        let (mut a, mut b, mut m) = (0, 0, 0);
        while a < n || b < packages {
            let pkg = if b < packages { weights[2 * b] + weights[2 * b + 1] } else { u64::MAX };
            if b == packages || (a < n && leaves[a].0 <= pkg) {
                merged[m] = leaves[a].0;
                kind[m] = true;
                a += 1;
            } else {
                merged[m] = pkg;
                b += 1;
            }
            m += 1;
        }
        std::mem::swap(&mut weights, &mut merged);
        len = m;
    }
    // the first 2n - 2 items of the top list; each leaf among them adds one to its length, each
    // package brings in two items of the list below
    let mut take = 2 * n - 2;
    for kind in kinds[..limit as usize].iter().rev() {
        let leaves_in = kind[..take].iter().filter(|&&k| k).count();
        for l in &leaves[..leaves_in] {
            lens[l.1] += 1;
        }
        take = 2 * (take - leaves_in);
    }
}

/// Huffman code lengths in place: `a` holds the counts in rising order (two or more), and gets each
/// one's length (A. Moffat, J. Katajainen, "In-place calculation of minimum-redundancy codes", 1995).
fn huffman_depths(a: &mut [u64]) {
    let n = a.len();
    // phase 1: the tree's inner nodes, each pointing at its parent
    a[0] += a[1];
    let (mut root, mut leaf) = (0usize, 2usize);
    for next in 1..n - 1 {
        // the smaller of the next leaf and the next inner node, twice
        if leaf >= n || a[root] < a[leaf] {
            a[next] = a[root];
            a[root] = next as u64;
            root += 1;
        } else {
            a[next] = a[leaf];
            leaf += 1;
        }
        if leaf >= n || (root < next && a[root] < a[leaf]) {
            a[next] += a[root];
            a[root] = next as u64;
            root += 1;
        } else {
            a[next] += a[leaf];
            leaf += 1;
        }
    }
    // phase 2: each inner node's depth
    a[n - 2] = 0;
    for next in (0..n - 2).rev() {
        a[next] = a[a[next] as usize] + 1;
    }
    // phase 3: the leaves' depths, from the deepest
    let (mut avbl, mut used, mut dpth) = (1usize, 0usize, 0u64);
    let mut root = n as isize - 2;
    let mut next = n as isize - 1;
    while avbl > 0 {
        while root >= 0 && a[root as usize] == dpth {
            used += 1;
            root -= 1;
        }
        while avbl > used {
            a[next as usize] = dpth;
            next -= 1;
            avbl -= 1;
        }
        avbl = 2 * used;
        dpth += 1;
        used = 0;
    }
}

/// Canonical codes (3.2.2) from lengths, each reversed for the low-bit-first stream.
pub(crate) fn codes_of(lens: &[u8], out: &mut [(u16, u8)]) {
    let mut count = [0u16; 16];
    for &l in lens {
        count[l as usize] += 1;
    }
    count[0] = 0;
    let mut next = [0u16; 16];
    let mut code = 0u16;
    for b in 1..16 {
        code = (code + count[b - 1]) << 1;
        next[b] = code;
    }
    for (s, &l) in lens.iter().enumerate() {
        if l > 0 {
            out[s] = (next[l as usize].reverse_bits() >> (16 - l), l);
            next[l as usize] += 1;
        } else {
            out[s] = (0, 0);
        }
    }
}

/// The code lengths of 3.2.7 run-length coded: (symbol 0..18, the value of its extra bits).
pub(crate) fn run_lengths(lens: &[u8], out: &mut Vec<(u8, u8)>) {
    out.clear();
    let mut i = 0;
    while i < lens.len() {
        let v = lens[i];
        let mut r = 1;
        while i + r < lens.len() && lens[i + r] == v {
            r += 1;
        }
        i += r;
        if v == 0 {
            while r >= 11 {
                let k = r.min(138);
                out.push((18, (k - 11) as u8));
                r -= k;
            }
            if r >= 3 {
                out.push((17, (r - 3) as u8));
                r = 0;
            }
        } else {
            out.push((v, 0));
            r -= 1;
            while r >= 3 {
                let k = r.min(6);
                out.push((16, (k - 3) as u8));
                r -= k;
            }
        }
        for _ in 0..r {
            out.push((v, 0));
        }
    }
}

const fn cl_extra(sym: u8) -> u32 {
    match sym {
        16 => 2,
        17 => 3,
        18 => 7,
        _ => 0,
    }
}

/// How hard a level looks: places looked at along a chain; a match this long is taken at once;
/// lazy matching is tried for matches shorter than `lazy` (0 = greedy); when the match in hand is
/// `good` long, the lazy look goes a quarter as far; matches longer than `insert` are not entered
/// into the tables; after `skip` literals in a row the data looks incompressible and fewer places
/// are looked at.
struct Params {
    chain: u32,
    nice: usize,
    lazy: usize,
    good: usize,
    insert: usize,
    skip: usize,
}

fn params(level: u32) -> Params {
    let (chain, nice, lazy, good, insert, skip) = match level {
        1 => (2, 8, 0, 0, 8, 64),
        2 => (4, 16, 0, 0, 16, 96),
        3 => (8, 32, 0, 0, 32, 128),
        4 => (16, 32, 8, 8, 258, 256),
        5 => (32, 64, 16, 8, 258, 512),
        6 => (96, 128, 24, 12, 258, 1024),
        7 => (256, 192, 64, 32, 258, 4096),
        8 => (1024, 258, 128, 64, 258, usize::MAX),
        _ => (4096, 258, 258, 258, 258, usize::MAX),
    };
    Params { chain, nice, lazy, good, insert, skip }
}

/// The match finder, the block being gathered, and where the input stands. Places are absolute
/// (counted from the start of the stream, u64); `d[k]` is place `base + k`.
struct Core {
    level: u32,
    p: Params,
    /// The latest place of each hash, plus one (0: none yet; as u32: wraps on inputs over 4 GiB,
    /// which only costs hits).
    head: Vec<u32>,
    /// The place before it with the same hash, by place modulo the window (or less, for small inputs).
    prev: Vec<u32>,
    shift: u32,
    pmask: usize,
    /// The block's symbols: a literal byte, or `distance << 9 | length` for a match.
    syms: Vec<u32>,
    lit_freq: [u32; 286],
    dist_freq: [u32; 30],
    /// The extra bits of the block's matches.
    extra: u64,
    block_start: u64,
    pos: u64,
    /// A match found at `pos` while looking ahead from `pos - 1`.
    carried: Option<(usize, usize)>,
    /// Literals in a row since the last match.
    miss: usize,
    /// After a run of literals not looked at: look at the next place.
    probe: bool,
    scratch: Scratch,
}

/// What writing a block needs, kept from block to block.
struct Scratch {
    lit_len: [u8; 286],
    dist_len: [u8; 30],
    lit_code: [(u16, u8); 286],
    dist_code: [(u16, u8); 30],
    runs: Vec<(u8, u8)>,
    all: Vec<u8>,
}

thread_local! {
    /// The match finder's tables of the last stream this thread finished, kept for the next: a
    /// page compressing many small bodies does not ask the system for (and zero) fresh pages each
    /// time. Two at most (a stream's two), so at most 2 x 128 KiB stay per thread.
    static TABLES: std::cell::RefCell<Vec<Vec<u32>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A table of `n` entries, every one 0: kept from an earlier stream when one is there (zeroed
/// again: the output must not depend on what came before), else new.
fn table(n: usize) -> Vec<u32> {
    let kept = TABLES.with(|t| {
        let mut t = t.borrow_mut();
        let k = t.iter().position(|v| v.len() == n)?;
        Some(t.swap_remove(k))
    });
    match kept {
        Some(mut v) => {
            v.fill(0);
            v
        }
        None => vec![0; n],
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        let (head, prev) = (std::mem::take(&mut self.head), std::mem::take(&mut self.prev));
        let _ = TABLES.try_with(|t| {
            let mut t = t.borrow_mut();
            for v in [head, prev] {
                if !v.is_empty() && t.len() < 2 {
                    t.push(v);
                }
            }
        });
    }
}

#[inline(always)]
fn load4(d: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(d[i..i + 4].try_into().unwrap())
}

#[inline(always)]
fn load3(d: &[u8], i: usize) -> u32 {
    d[i] as u32 | (d[i + 1] as u32) << 8 | (d[i + 2] as u32) << 16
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

impl Core {
    /// `size`: the whole input's length when it is known, for smaller tables on small inputs.
    fn new(level: u32, size: Option<usize>) -> Core {
        let level = level.min(9);
        let (bits, slots) = match size {
            Some(n) if n < WINDOW => ((usize::BITS - n.max(256).leading_zeros()).clamp(9, 15), n.max(1).next_power_of_two()),
            _ => (15, WINDOW),
        };
        let tables = level > 0;
        Core {
            level,
            p: params(level),
            head: if tables { table(1 << bits) } else { vec![] },
            prev: if tables { table(slots) } else { vec![] },
            shift: 32 - bits,
            pmask: slots - 1,
            // a small input needs room for its own symbols only (one per byte at most)
            syms: Vec::with_capacity(if tables { (SYM_MAX + 64).min(size.map_or(usize::MAX, |n| n + 64)) } else { 0 }),
            lit_freq: [0; 286],
            dist_freq: [0; 30],
            extra: 0,
            block_start: 0,
            pos: 0,
            carried: None,
            miss: 0,
            probe: false,
            scratch: Scratch { lit_len: [0; 286], dist_len: [0; 30], lit_code: [(0, 0); 286], dist_code: [(0, 0); 30], runs: Vec::new(), all: Vec::new() },
        }
    }

    #[inline]
    fn hash(&self, d: &[u8], i: usize) -> usize {
        let v = match d.get(i..i + 4) {
            Some(b) => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) & 0xff_ffff,
            None => d[i] as u32 | (d[i + 1] as u32) << 8 | (d[i + 2] as u32) << 16,
        };
        (v.wrapping_mul(0x9E37_79B1) >> self.shift) as usize
    }

    #[inline]
    fn insert(&mut self, d: &[u8], i: usize, at: u64) {
        if i + MIN_MATCH <= d.len() {
            let h = self.hash(d, i);
            self.prev[at as usize & self.pmask] = self.head[h];
            self.head[h] = (at as u32).wrapping_add(1);
        }
    }

    /// The longest earlier match at `d[i]` (place `at`): (length, distance), or (0, 0). `have` is a
    /// length to beat (a match already in hand).
    fn find(&self, d: &[u8], i: usize, at: u64, have: usize) -> (usize, usize) {
        let max = (d.len() - i).min(MAX_MATCH);
        if max < MIN_MATCH {
            return (0, 0);
        }
        let (mut best, mut best_d) = (have.max(MIN_MATCH - 1), 0);
        if best >= max {
            return (0, 0);
        }
        let p = &self.p;
        let mut chain = if have >= p.good { (p.chain >> 2).max(1) } else { p.chain };
        let mut cand = self.head[self.hash(d, i)];
        let mut last = 0usize;
        // best is 2 or more here: the four bytes at best - 3 (from 0) take in the byte at best
        let mut tail = best.saturating_sub(3);
        let mut tail_ok = i + tail + 4 <= d.len();
        let mut want = if tail_ok { load4(d, i + tail) } else { 0 };
        let head3 = load3(d, i);
        loop {
            // 0: no place (an empty bucket, or the start of a chain): nothing to look at
            if cand == 0 {
                break;
            }
            let dist = (at as u32).wrapping_add(1).wrapping_sub(cand) as usize;
            // the chain must only go back in time (a slot of the ring may have been reused), and
            // stay inside the window and the bytes at hand
            if dist <= last || dist > WINDOW || dist > i {
                break;
            }
            let c = i - dist;
            // four bytes ending at the one to beat, then the first three (the hash may collide),
            // before the whole is measured: most places in a chain fail one of them
            // (the last few bytes of the input: the byte to beat alone)
            let maybe = if tail_ok { load4(d, c + tail) == want && load3(d, c) == head3 } else { d[c + best] == d[i + best] };
            if maybe {
                let l = match_len(d, c, i, max);
                if l > best {
                    best = l;
                    best_d = dist;
                    if l >= p.nice || l >= max {
                        break;
                    }
                    tail = best - 3;
                    tail_ok = i + tail + 4 <= d.len();
                    if tail_ok {
                        want = load4(d, i + tail);
                    }
                }
            }
            last = dist;
            chain -= 1;
            if chain == 0 {
                break;
            }
            cand = self.prev[(at - dist as u64) as usize & self.pmask];
        }
        // a match of three a long way back costs more than its three literals
        if best_d == 0 || (best == MIN_MATCH && best_d > 4096) {
            (0, 0)
        } else {
            (best, best_d)
        }
    }

    #[inline]
    fn literal(&mut self, b: u8) {
        self.syms.push(b as u32);
        self.lit_freq[b as usize] += 1;
    }

    #[inline]
    fn matched(&mut self, len: usize, dist: usize) {
        self.syms.push((dist as u32) << 9 | len as u32);
        let ls = LEN_SYM[len] as usize;
        let ds = dist_symbol(dist);
        self.lit_freq[257 + ls] += 1;
        self.dist_freq[ds] += 1;
        self.extra += (LEN_EXTRA[ls] + DIST_EXTRA[ds]) as u64;
    }

    /// Looks at the input in `d` (place `base` onwards) from `pos`: up to its end when `last`, else
    /// up to `LOOK` before it (what follows a place must be there). Blocks are written to `w` as
    /// they fill; when `last`, the last block too.
    fn run(&mut self, d: &[u8], base: u64, last: bool, w: &mut Writer) {
        let end = d.len();
        let limit = if last { end } else { end.saturating_sub(LOOK) };
        let mut i = (self.pos - base) as usize;
        let mut bs = (self.block_start - base) as usize;
        let lazy = self.p.lazy;
        while i < limit {
            if self.syms.len() >= SYM_MAX || i - bs >= RAW_MAX {
                self.block(&d[bs..i], false, w);
                bs = i;
            }
            if self.level == 0 {
                i += (limit - i).min(RAW_MAX - (i - bs));
                continue;
            }
            if self.miss >= self.p.skip && self.carried.is_none() && !self.probe {
                // incompressible so far: literals without looking, then one place looked at (the
                // next turn), one in 2, 3, ... up to 33 as the misses go on; a match ends it
                let run = ((self.miss - self.p.skip) / 32 + 1).min(32).min(end - i);
                for &b in &d[i..i + run] {
                    self.literal(b);
                }
                i += run;
                self.miss += run;
                self.probe = true;
                continue;
            }
            self.probe = false;
            let at = base + i as u64;
            let (len, dist) = match self.carried.take() {
                Some(m) => m,
                None => self.find(d, i, at, 0),
            };
            self.insert(d, i, at);
            if len >= MIN_MATCH {
                if lazy > 0 && len < lazy && i + 1 < end {
                    let next = self.find(d, i + 1, at + 1, len);
                    if next.0 > len {
                        self.literal(d[i]);
                        self.carried = Some(next);
                        i += 1;
                        continue;
                    }
                }
                self.miss = 0;
                self.matched(len, dist);
                if len <= self.p.insert {
                    for k in i + 1..i + len {
                        self.insert(d, k, base + k as u64);
                    }
                }
                i += len;
            } else {
                self.literal(d[i]);
                self.miss += 1;
                i += 1;
            }
        }
        self.pos = base + i as u64;
        self.block_start = base + bs as u64;
        if last {
            self.block(&d[bs..i], true, w);
            self.block_start = self.pos;
        }
    }

    /// Writes the block gathered so far (its input is `raw`) the smallest way, and starts a new one.
    fn block(&mut self, raw: &[u8], last: bool, w: &mut Writer) {
        if self.level == 0 {
            stored_block(w, raw, last);
            self.reset();
            return;
        }
        let pieces = raw.len().div_ceil(65535).max(1) as u64;
        let pad = ((8 - (w.bits + 3) % 8) % 8) as u64;
        let stored_bits = 3 + pad + 32 + (pieces - 1) * 40 + 8 * raw.len() as u64;
        self.lit_freq[256] += 1;
        let s = &mut self.scratch;
        // the fixed codes
        let mut fixed_bits = 3 + self.extra;
        for (f, c) in self.lit_freq.iter().zip(FIXED.iter()) {
            fixed_bits += *f as u64 * c.1 as u64;
        }
        fixed_bits += self.dist_freq.iter().map(|&f| f as u64 * 5).sum::<u64>();
        // codes of its own
        code_lengths(&self.lit_freq, 15, &mut s.lit_len);
        code_lengths(&self.dist_freq, 15, &mut s.dist_len);
        let hlit = 257 + s.lit_len[257..].iter().rposition(|&l| l > 0).map_or(0, |k| k + 1);
        let hdist = 1 + s.dist_len.iter().rposition(|&l| l > 0).unwrap_or(0);
        s.all.clear();
        s.all.extend_from_slice(&s.lit_len[..hlit]);
        s.all.extend_from_slice(&s.dist_len[..hdist]);
        run_lengths(&s.all, &mut s.runs);
        let mut cl_freq = [0u32; 19];
        for &(sym, _) in &s.runs {
            cl_freq[sym as usize] += 1;
        }
        let mut cl_len = [0u8; 19];
        code_lengths(&cl_freq, 7, &mut cl_len);
        let hclen = 4.max(1 + CL_ORDER.iter().rposition(|&o| cl_len[o] > 0).unwrap_or(0));
        let mut dyn_bits = 3 + 14 + 3 * hclen as u64 + self.extra;
        for &(sym, _) in &s.runs {
            dyn_bits += (cl_len[sym as usize] as u32 + cl_extra(sym)) as u64;
        }
        for (f, &l) in self.lit_freq.iter().zip(s.lit_len.iter()) {
            dyn_bits += *f as u64 * l as u64;
        }
        for (f, &l) in self.dist_freq.iter().zip(s.dist_len.iter()) {
            dyn_bits += *f as u64 * l as u64;
        }

        if stored_bits < fixed_bits.min(dyn_bits) {
            stored_block(w, raw, last);
        } else if fixed_bits <= dyn_bits {
            w.put(last as u32, 1);
            w.put(1, 2);
            put_symbols(w, &self.syms, &FIXED[..286], &FIXED_DIST);
        } else {
            w.put(last as u32, 1);
            w.put(2, 2);
            w.put((hlit - 257) as u32, 5);
            w.put((hdist - 1) as u32, 5);
            w.put((hclen - 4) as u32, 4);
            for &o in &CL_ORDER[..hclen] {
                w.put(cl_len[o] as u32, 3);
            }
            let mut cl_code = [(0u16, 0u8); 19];
            codes_of(&cl_len, &mut cl_code);
            for &(sym, x) in &s.runs {
                let (c, l) = cl_code[sym as usize];
                w.put(c as u32 | (x as u32) << l, l as u32 + cl_extra(sym));
            }
            codes_of(&s.lit_len, &mut s.lit_code);
            codes_of(&s.dist_len, &mut s.dist_code);
            put_symbols(w, &self.syms, &s.lit_code, &s.dist_code);
        }
        self.reset();
    }

    fn reset(&mut self) {
        self.syms.clear();
        self.lit_freq = [0; 286];
        self.dist_freq = [0; 30];
        self.extra = 0;
    }
}

/// A block's symbols and its end, in the codes given.
fn put_symbols(w: &mut Writer, syms: &[u32], lit: &[(u16, u8)], dist: &[(u16, u8)]) {
    for &s in syms {
        if s < 256 {
            let (c, l) = lit[s as usize];
            w.put(c as u32, l as u32);
        } else {
            let len = (s & 511) as usize;
            let d = (s >> 9) as usize;
            let ls = LEN_SYM[len] as usize;
            let (c, l) = lit[257 + ls];
            w.put(c as u32 | ((len - LEN_BASE[ls] as usize) as u32) << l, l as u32 + LEN_EXTRA[ls] as u32);
            let ds = dist_symbol(d);
            let (c, l) = dist[ds];
            w.put(c as u32 | ((d - DIST_BASE[ds] as usize) as u32) << l, l as u32 + DIST_EXTRA[ds] as u32);
        }
    }
    let (c, l) = lit[256];
    w.put(c as u32, l as u32);
}

/// Stored blocks (3.2.4) for `raw`, in pieces of 65535; only the last piece may be the last block.
fn stored_block(w: &mut Writer, raw: &[u8], last: bool) {
    let mut pieces = raw.chunks(65535).peekable();
    if pieces.peek().is_none() {
        w.put(last as u32, 1);
        w.put(0, 2);
        w.align();
        w.out.extend_from_slice(&[0, 0, 0xff, 0xff]);
        return;
    }
    while let Some(c) = pieces.next() {
        w.put((last && pieces.peek().is_none()) as u32, 1);
        w.put(0, 2);
        w.align();
        w.out.extend_from_slice(&(c.len() as u16).to_le_bytes());
        w.out.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        w.out.extend_from_slice(c);
    }
}

/// Deflates `data` at a level 0 (stored), 1 (fastest) to 9 (smallest); 6 is what
/// [`deflate`](crate::deflate) uses. Each block is written the smallest of stored, the fixed codes
/// and codes of its own.
pub fn deflate_level(data: &[u8], level: u32) -> Vec<u8> {
    let mut core = Core::new(level, Some(data.len()));
    let mut w = Writer { out: Vec::with_capacity(data.len() / 4 + 64), bit: 0, bits: 0 };
    core.run(data, 0, true, &mut w);
    w.finish()
}

/// The streaming buffer: what a block and the window keep behind the place looked at (a block may
/// run a match past `RAW_MAX`), what must follow it, and room for new input.
const CAP: usize = RAW_MAX + MAX_MATCH + 64 + LOOK + (1 << 18);

/// DEFLATE in pieces: give the input with [`Deflater::write`] as it comes, then
/// [`Deflater::finish`]; the compressed bytes are appended to `out` as they are ready. At most
/// about 512 KiB of input is kept (the buffer grows with the input, so a short stream holds little),
/// and 256 KiB of tables (less for a stream shorter than 32 KiB), however long the stream. The
/// bytes are those [`deflate_level`] gives for the whole input at once, however it was cut.
pub struct Deflater {
    level: u32,
    /// Made when the first block is written: a stream that ends before its buffer fills gets
    /// tables sized for its length, as [`deflate_level`] does (a short stream zeroes little).
    core: Option<Core>,
    buf: Vec<u8>,
    base: u64,
    w: Writer,
}

impl Deflater {
    pub fn new(level: u32) -> Deflater {
        Deflater { level, core: None, buf: Vec::new(), base: 0, w: Writer { out: Vec::new(), bit: 0, bits: 0 } }
    }

    /// Input bytes taken so far.
    pub fn total_in(&self) -> u64 {
        self.base + self.buf.len() as u64
    }

    /// Takes more input; appends to `out` what is ready.
    pub fn write(&mut self, mut data: &[u8], out: &mut Vec<u8>) {
        while !data.is_empty() {
            if self.buf.len() == CAP {
                let core = self.core.get_or_insert_with(|| Core::new(self.level, None));
                core.run(&self.buf, self.base, false, &mut self.w);
                // keep the window and the block being gathered; drop the rest
                let at = (core.pos - self.base) as usize;
                let from = at.saturating_sub(WINDOW).min((core.block_start - self.base) as usize);
                self.buf.drain(..from);
                self.base += from as u64;
            }
            let k = (CAP - self.buf.len()).min(data.len());
            // grow by doubling, never past CAP: a short stream keeps a short buffer
            let need = self.buf.len() + k;
            if need > self.buf.capacity() {
                let to = need.max(self.buf.capacity() * 2).clamp(16 << 10, CAP);
                self.buf.reserve_exact(to - self.buf.len());
            }
            self.buf.extend_from_slice(&data[..k]);
            data = &data[k..];
        }
        out.append(&mut self.w.out);
    }

    /// The end of the input: the rest, and the last block, appended to `out`.
    pub fn finish(mut self, out: &mut Vec<u8>) {
        let (level, len) = (self.level, self.buf.len());
        let core = self.core.get_or_insert_with(|| Core::new(level, Some(len)));
        core.run(&self.buf, self.base, true, &mut self.w);
        out.extend_from_slice(&self.w.finish());
    }
}
