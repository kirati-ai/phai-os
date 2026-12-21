//! The Brotli compressor. The format is written from RFC 7932, which says what a stream means and
//! not how to find a good one. These choices follow Google's Brotli reference encoder (MIT,
//! Copyright (c) 2009, 2010, 2013-2016 by the Brotli Authors; the credit and the licence are in
//! Phai Studio's NOTICE and LICENSES/Brotli-MIT.txt): how a match is weighed (`LIT_SCORE`,
//! `BASE_SCORE`, `MIN_SCORE`, `RING_PENALTY`, the 15 more for the last distance; `DIST_PENALTY` was
//! its 30 and is tuned here to 40), the lazy look (175 better, at most four places on), the hash
//! multipliers and the buckets of recent places with a count each, and how runs of code lengths are
//! split (`repeat_zeros`, `repeat_value`, step for step). The brotli crate's choice of hasher by
//! quality and window (9.1.3, `ChooseHasher`) was read while tuning. No code was copied. The rest
//! (the table sized to a short input, the clustering of contexts, package-merge code lengths, the
//! dictionary's index, meta-blocks of 4 MiB) is Phai's own.
//!
//! LZ77 over a window of 2^22 bytes by default
//! (9.1; 2^10 to 2^24 may be asked for): places found by a hash of the next four or five bytes in
//! buckets of recent places (one a bucket for qualities 0-2, 4 for 3-4, 16 for 5, 32 for 6 and
//! above; the table sized to the input when the input ends within the first meta-block), the four
//! last distances tried first (4), on qualities 5 and above a lazy look up to four places on and,
//! where no match is found, the words of the static dictionary (8: whole, or without their last
//! 1-9 bytes). Matches are weighed as bits saved: each byte copied, less the bits of its distance.
//! The commands are gathered into meta-blocks (9.2) of at most 4 MiB of input; each is written
//! with prefix codes made for it (3.5: lengths at most 15 bits by package-merge, the code length
//! code at most 5, the lengths' runs with 16 and 17, repeats multiplied): its literals by context
//! on qualities 5 and above (7: the 64 UTF-8 contexts, clustered while joining two saves bits),
//! its insert-and-copy commands (5), and its distances by their copy-length context (7.2; the
//! sixteen short codes over the distance ring, then the direct ones with no postfix bits); or
//! stored when that is smaller (ISUNCOMPRESSED). One block type of each kind (6).
//!
//! Memory is bounded by the window, one meta-block and the hash table, never by the input:
//! [`BrotliEncoder`] takes the input in pieces and keeps at most twice the window and a
//! meta-block of it (12 MiB with the default window), the table at most 4 MiB (quality 5) or
//! 8 MiB (6 and above). Every match is checked byte by byte against the input, so a stale table
//! entry costs only time, never correctness; no distance reaches past the bytes written or past
//! the window, except a dictionary word's, which is meant to.

use super::{omit_last, DICTIONARY, DOFFSET, MODE_LUT, NDBITS, CL_FIXED, CL_ORDER, COPY_BASE, COPY_EXTRA, INS_BASE, INS_EXTRA, SHORT_ADD, SHORT_RING};
use crate::deflate::{code_lengths_in, codes_of, Writer};

/// The window: 2^22 bytes, less the 16 RFC 7932 keeps back (9.1).
const LGWIN: u32 = 22;
/// Input bytes in one meta-block at most.
const META: usize = 1 << 22;
/// The longest copy looked for.
const MAX_LEN: usize = 1 << 16;
/// Bytes a place needs after it to be looked up: the hash reads eight.
const TAIL: usize = 8;
/// The command alphabet; the distance alphabet with no direct codes and no postfix bits (4).
const NCMD: usize = 704;
const NDIST: usize = 16 + 48;
/// How a match is weighed (bits saved, scaled): each byte copied, less the bits of its distance.
/// The numbers are the Brotli reference encoder's, but `DIST_PENALTY` (30 there).
const LIT_SCORE: i64 = 135;
const DIST_PENALTY: i64 = 40;
const BASE_SCORE: i64 = 30 * 64;
const MIN_SCORE: i64 = BASE_SCORE + 100;
/// What a ring distance other than the last costs in score, by its place (the reference's).
const RING_PENALTY: [i64; 4] = [0, 39, 43, 43];

/// How hard one quality looks.
#[derive(Clone, Copy)]
struct Params {
    bucket_bits: u32,
    ways: usize,
    /// Bytes hashed: 4 or 5.
    hash_len: u32,
    /// Look one place on before taking a match.
    lazy: bool,
    /// Literal codes by context (7): the 64 UTF-8 contexts gathered into clusters.
    contexts: bool,
}

impl Params {
    fn of(quality: u32) -> Params {
        match quality {
            0..=2 => Params { bucket_bits: 16, ways: 1, hash_len: 5, lazy: false, contexts: false },
            3..=4 => Params { bucket_bits: 15, ways: 4, hash_len: 5, lazy: false, contexts: false },
            5 => Params { bucket_bits: 16, ways: 16, hash_len: 4, lazy: true, contexts: true },
            _ => Params { bucket_bits: 16, ways: 32, hash_len: 4, lazy: true, contexts: true },
        }
    }
}

/// One command (5): `insert` literals from `lit`, then `copy` bytes from `dist` back (no copy for
/// the last command of a meta-block that ends in literals: `copy` 0).
#[derive(Clone, Copy)]
struct Cmd {
    lit: u32,
    insert: u32,
    copy: u32,
    /// The command symbol.
    code: u16,
    /// The distance symbol and its extra bits; `u16::MAX` when none is written.
    dcode: u16,
    dextra: u32,
    dbits: u8,
}

/// A match found: the bytes it makes, its distance and score, and for a word of the static
/// dictionary (8) the word's length (what the command's copy length says), else 0.
#[derive(Clone, Copy)]
struct Found {
    len: usize,
    dist: usize,
    score: i64,
    word: usize,
}

const NONE: Found = Found { len: 0, dist: 0, score: 0, word: 0 };

/// The static dictionary's words (8) by a hash of their first four bytes, `DICT_WAYS` a bucket,
/// the longest first: each `len << 16 | index` (0 an empty place). Built once, from the RFC's
/// dictionary itself.
const DICT_BITS: u32 = 15;
const DICT_WAYS: usize = 4;

fn dict_table() -> &'static [u32] {
    static TABLE: std::sync::OnceLock<Vec<u32>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = vec![0u32; DICT_WAYS << DICT_BITS];
        for len in (4..=24).rev() {
            for idx in 0..1usize << NDBITS[len] {
                let at = DOFFSET[len] as usize + idx * len;
                let h = dict_hash(&DICTIONARY[at..at + 4]);
                if let Some(slot) = t[h * DICT_WAYS..(h + 1) * DICT_WAYS].iter_mut().find(|x| **x == 0) {
                    *slot = (len as u32) << 16 | idx as u32;
                }
            }
        }
        t
    })
}

/// The transforms that leave off the last 1-9 bytes (by how many), found once.
fn omit_last_ids() -> &'static [Option<usize>; 10] {
    static IDS: std::sync::OnceLock<[Option<usize>; 10]> = std::sync::OnceLock::new();
    IDS.get_or_init(|| std::array::from_fn(|n| if n == 0 { Some(0) } else { omit_last(n) }))
}

#[inline(always)]
fn dict_hash(b: &[u8]) -> usize {
    let v = u32::from_le_bytes(b[..4].try_into().unwrap());
    (v.wrapping_mul(0x1e35_a7bd) >> (32 - DICT_BITS)) as usize
}

/// A Brotli stream compressed as its input comes, in pieces.
pub struct BrotliEncoder {
    p: Params,
    /// The window's bits (9.1), the farthest distance it allows, and the input of one meta-block.
    lgwin: u32,
    max_dist: usize,
    meta: usize,
    /// The input not yet dropped: `buf[..done]` compressed, the rest waiting.
    buf: Vec<u8>,
    done: usize,
    /// The stream place of `buf[0]`.
    base: u64,
    /// Places (stream places, low 32 bits) by hash bucket, and how many each bucket has taken.
    table: Vec<u32>,
    num: Vec<u32>,
    /// The four last distances, the latest first (4), as a reader keeps them.
    ring: [u32; 4],
    w: Writer,
    cmds: Vec<Cmd>,
    started: bool,
}

impl BrotliEncoder {
    /// An encoder at `quality` (0 fastest ... 11; 5 as the reference's default for streams).
    pub fn new(quality: u32) -> BrotliEncoder {
        BrotliEncoder::with_window(quality, LGWIN)
    }

    /// An encoder at `quality` with a window of 2^`lgwin` bytes (10 to 24; 22 by default): less
    /// memory for a smaller one (its meta-blocks no longer than its window, at most 4 MiB).
    pub fn with_window(quality: u32, lgwin: u32) -> BrotliEncoder {
        let p = Params::of(quality.min(11));
        let lgwin = lgwin.clamp(10, 24);
        BrotliEncoder {
            p,
            lgwin,
            max_dist: (1 << lgwin) - 16,
            meta: META.min(1 << lgwin),
            buf: Vec::new(),
            done: 0,
            base: 0,
            table: Vec::new(),
            num: Vec::new(),
            ring: [4, 11, 15, 16],
            w: Writer { out: Vec::new(), bit: 0, bits: 0 },
            cmds: Vec::new(),
            started: false,
        }
    }

    fn start(&mut self) {
        if !self.started {
            self.started = true;
            // WBITS (9.1): 22 is "1" then 22 - 17 in three bits
            match self.lgwin {
                16 => self.w.put(0, 1),
                17 => {
                    self.w.put(1, 1);
                    self.w.put(0, 6);
                }
                18.. => {
                    self.w.put(1, 1);
                    self.w.put(self.lgwin - 17, 3);
                }
                _ => {
                    self.w.put(1, 1);
                    self.w.put(0, 3);
                    self.w.put(self.lgwin - 8, 3);
                }
            }
        }
    }

    /// Takes the next piece; appends to `out` what is ready (nothing until a meta-block's worth
    /// has come).
    pub fn write(&mut self, data: &[u8], out: &mut Vec<u8>) {
        self.start();
        let mut data = data;
        while !data.is_empty() {
            let room = self.meta - (self.buf.len() - self.done);
            let k = room.min(data.len());
            self.buf.extend_from_slice(&data[..k]);
            data = &data[k..];
            if self.buf.len() - self.done == self.meta {
                self.meta_block(self.buf.len());
                self.drop_old();
            }
        }
        self.w.drain_into(out);
    }

    /// The end of the input: the rest of the stream appended to `out`.
    pub fn finish(mut self, out: &mut Vec<u8>) {
        self.start();
        if self.buf.len() > self.done {
            self.meta_block(self.buf.len());
        }
        // ISLAST, ISLASTEMPTY, then zeros to the byte (9.2)
        self.w.put(1, 1);
        self.w.put(1, 1);
        self.w.pad();
        self.w.drain_into(out);
    }

    /// The window kept, and no more: what lies further back than the window is dropped once it is
    /// as long again as the window (so each byte moves at most once).
    fn drop_old(&mut self) {
        if self.done > 2 * self.max_dist {
            let k = self.done - self.max_dist;
            self.buf.drain(..k);
            self.base += k as u64;
            self.done -= k;
        }
    }

    #[inline(always)]
    fn hash(&self, i: usize) -> usize {
        let v = u64::from_le_bytes(self.buf[i..i + 8].try_into().unwrap());
        let v = if self.p.hash_len == 4 { v << 32 } else { v << 24 };
        (v.wrapping_mul(0x1fe3_5a7b_d357_9bd3) >> (64 - self.p.bucket_bits)) as usize
    }

    #[inline(always)]
    fn insert(&mut self, i: usize) {
        let h = self.hash(i);
        let n = self.num[h] as usize;
        self.table[h * self.p.ways + (n & (self.p.ways - 1))] = (self.base + i as u64) as u32;
        self.num[h] = n.wrapping_add(1) as u32;
    }

    /// The best match at `i` (bytes up to `end`), ring distances first.
    fn find(&self, i: usize, end: usize) -> Found {
        let d = &self.buf;
        let max = (end - i).min(MAX_LEN);
        let reach = i.min(self.max_dist);
        let mut best = NONE;
        for (k, &r) in self.ring.iter().enumerate() {
            let r = r as usize;
            if r == 0 || r > reach || (k > 0 && self.ring[..k].contains(&(r as u32))) {
                continue;
            }
            let len = match_len(d, i - r, i, max);
            if len >= 3 {
                let score = LIT_SCORE * len as i64 + BASE_SCORE + 15 - RING_PENALTY[k];
                if score > best.score {
                    best = Found { len, dist: r, score, word: 0 };
                }
            }
        }
        let h = self.hash(i);
        let n = self.num[h] as usize;
        let ways = self.p.ways;
        let cur = (self.base + i as u64) as u32;
        for k in 0..ways.min(n) {
            let cand = self.table[h * ways + ((n - 1 - k) & (ways - 1))];
            let dist = cur.wrapping_sub(cand) as usize;
            if dist == 0 || dist > reach {
                continue;
            }
            // a byte past the best so far must match first
            if best.len >= max || d[i - dist + best.len] != d[i + best.len] {
                continue;
            }
            let len = match_len(d, i - dist, i, max);
            if len >= 4 {
                let score = LIT_SCORE * len as i64 + BASE_SCORE - DIST_PENALTY * (usize::BITS - 1 - dist.leading_zeros()) as i64;
                if score > best.score {
                    best = Found { len, dist, score, word: 0 };
                }
            }
        }
        if best.score < MIN_SCORE {
            best = NONE;
        }
        if best.len == 0 && self.p.lazy {
            best = self.find_word(i, end);
        }
        best
    }

    /// A word of the static dictionary (8) at `i`: whole, or without its last 1-9 bytes.
    fn find_word(&self, i: usize, end: usize) -> Found {
        let d = &self.buf;
        let max = end - i;
        let t = dict_table();
        let h = dict_hash(&d[i..i + 4]);
        // the distance past the window and the bytes so far, where the dictionary's words start
        let past = (self.base + i as u64).min(self.max_dist as u64) as usize + 1;
        let mut best = NONE;
        for &e in &t[h * DICT_WAYS..(h + 1) * DICT_WAYS] {
            if e == 0 {
                break;
            }
            let (len, idx) = ((e >> 16) as usize, (e & 0xffff) as usize);
            let at = DOFFSET[len] as usize + idx * len;
            let word = &DICTIONARY[at..at + len];
            let k = word.iter().zip(&d[i..i + max.min(len)]).take_while(|(a, b)| a == b).count();
            if k < 4 || k <= best.len {
                continue;
            }
            let tr = if k == len {
                0
            } else if len - k <= 9 {
                match omit_last_ids()[len - k] {
                    Some(tr) => tr,
                    None => continue,
                }
            } else {
                continue;
            };
            let dist = past + (tr << NDBITS[len] | idx);
            let score = LIT_SCORE * k as i64 + BASE_SCORE - DIST_PENALTY * (usize::BITS - 1 - dist.leading_zeros()) as i64 - if tr == 0 { 0 } else { 20 };
            if score >= MIN_SCORE && score > best.score {
                best = Found { len: k, dist, score, word: len };
            }
        }
        best
    }

    /// The input `buf[done..end]` as one meta-block.
    fn meta_block(&mut self, end: usize) {
        let start = self.done;
        if self.table.is_empty() {
            // the table made for the input: a stream that ends within its first meta-block gets
            // one about its size (a short input pays no more than it needs), a longer one the
            // quality's whole
            let bits = if end - start < self.meta { (usize::BITS - end.leading_zeros()).saturating_sub(2).clamp(8, self.p.bucket_bits) } else { self.p.bucket_bits };
            self.p.bucket_bits = bits;
            self.table = vec![0; self.p.ways << bits];
            self.num = vec![0; 1 << bits];
        }
        let ring_before = self.ring;
        self.cmds.clear();
        let mut i = start;
        let mut lit = start;
        let mut misses = 0usize;
        while i + TAIL <= end {
            let mut f = self.find(i, end);
            if f.len == 0 {
                self.insert(i);
                // a long run of no matches: look less often (incompressible input)
                misses += 1;
                i += 1 + if self.p.lazy { 0 } else { misses >> 6 };
                continue;
            }
            misses = 0;
            if self.p.lazy {
                // take the next place's match instead when it is clearly better
                let mut tries = 0;
                while tries < 4 && i + 1 + TAIL <= end {
                    let g = self.find(i + 1, end);
                    if g.score <= f.score + 175 {
                        break;
                    }
                    self.insert(i);
                    i += 1;
                    f = g;
                    tries += 1;
                }
            }
            self.command(lit, i - lit, if f.word > 0 { f.word } else { f.len }, f.dist, f.word > 0);
            // the places inside the match go into the table (every one for short matches)
            let stop = (i + f.len).min(end.saturating_sub(TAIL - 1));
            let step = if f.len > 64 && !self.p.lazy { 4 } else { 1 };
            let mut k = i;
            while k < stop {
                self.insert(k);
                k += step;
            }
            i += f.len;
            lit = i;
        }
        if end > lit {
            self.command(lit, end - lit, 0, 0, false);
        }
        let mut tmp = Writer { out: Vec::new(), bit: 0, bits: 0 };
        self.write_compressed(&mut tmp, start, end);
        let len = end - start;
        if tmp.out.len() * 8 + tmp.bits as usize > len * 8 + 8 {
            // stored is smaller: the ring as it was, for the reader takes no distances from a
            // stored meta-block
            self.ring = ring_before;
            mlen_header(&mut self.w, len);
            self.w.put(1, 1);
            self.w.pad();
            let mut bytes = Vec::new();
            self.w.drain_into(&mut bytes);
            self.w.out = bytes;
            self.w.out.extend_from_slice(&self.buf[start..end]);
        } else {
            self.w.append(&tmp);
        }
        self.done = end;
    }

    /// A command into `cmds`, its distance coded against the ring (which it updates as a reader
    /// would).
    fn command(&mut self, lit: usize, insert: usize, copy: usize, dist: usize, word: bool) {
        let ic = len_code(&INS_BASE, insert);
        let (code, dcode, dextra, dbits) = if copy == 0 {
            // the meta-block ends in these literals: the copy is never read, nor its distance
            let g = if ic < 8 { 0 } else { group(ic & !7, 0) };
            ((g << 6 | (ic & 7) << 3) as u16, u16::MAX, 0, 0)
        } else {
            let cc = len_code(&COPY_BASE, copy);
            // a word of the dictionary takes no short code, and the ring does not take it (4)
            let short = (0..16).filter(|_| !word).find(|&c| {
                let r = self.ring[SHORT_RING[c]] as i64 + SHORT_ADD[c];
                r == dist as i64
            });
            let (dcode, dextra, dbits) = match short {
                Some(c) => (c as u16, 0, 0),
                None => {
                    // 4: with no postfix bits and no direct codes, distance d is 16 + x, where
                    // d + 3 = (2 + (x & 1)) << nbits plus nbits extra bits, nbits = 1 + (x >> 1)
                    let v = dist + 3;
                    let top = (usize::BITS - 1 - v.leading_zeros()) as usize;
                    let nbits = top - 1;
                    let b = (v >> nbits) & 1;
                    let x = 2 * (nbits - 1) + b;
                    ((16 + x) as u16, (v - ((2 + b) << nbits)) as u32, nbits as u8)
                }
            };
            if dcode != 0 && !word {
                self.ring = [dist as u32, self.ring[0], self.ring[1], self.ring[2]];
            }
            let implicit = dcode == 0 && ic < 8 && cc < 16;
            let g = if implicit { cc >> 3 } else { group(ic & !7, cc & !7) };
            let code = (g << 6 | (ic & 7) << 3 | (cc & 7)) as u16;
            (code, if implicit { u16::MAX } else { dcode }, dextra, dbits)
        };
        self.cmds.push(Cmd { lit: lit as u32, insert: insert as u32, copy: copy as u32, code, dcode, dextra, dbits });
    }

    /// The meta-block's header, codes and commands.
    fn write_compressed(&self, w: &mut Writer, start: usize, end: usize) {
        let d = &self.buf;
        let mut cmd_f = [0u32; NCMD];
        // the distances' counts by their context, the copy length (7.2: 2, 3, 4, 5 or more)
        let mut dist_h = vec![[0u32; NDIST]; 4];
        let mut nlit = 0usize;
        for c in &self.cmds {
            cmd_f[c.code as usize] += 1;
            nlit += c.insert as usize;
            if c.dcode != u16::MAX {
                dist_h[dist_ctx(c.copy)][c.dcode as usize] += 1;
            }
        }
        let (dmap, dclusters) = cluster(&dist_h);
        // the literals' counts by context (UTF-8 mode, 7.1: the two bytes before each), when
        // there are enough of them for codes by context to pay
        let by_context = self.p.contexts && nlit >= 4096;
        let lut = &MODE_LUT[2];
        let ctx_of = |j: usize| -> usize {
            let p1 = if j >= 1 { d[j - 1] } else { 0 };
            let p2 = if j >= 2 { d[j - 2] } else { 0 };
            (lut[0][p1 as usize] | lut[1][p2 as usize]) as usize
        };
        let mut hist = vec![[0u32; 256]; if by_context { 64 } else { 1 }];
        for c in &self.cmds {
            for j in c.lit as usize..(c.lit + c.insert) as usize {
                let k = if by_context { ctx_of(j) } else { 0 };
                hist[k][d[j] as usize] += 1;
            }
        }
        let (map, clusters) = if by_context { cluster(&hist) } else { (vec![0u8; 64], hist) };
        mlen_header(w, end - start);
        w.put(0, 1); // ISUNCOMPRESSED
        // one block type each for literals, commands, distances (NBLTYPES 1: a zero bit each)
        w.put(0, 3);
        // NPOSTFIX 0, NDIRECT 0; the literal context mode (UTF-8)
        w.put(0, 2);
        w.put(0, 4);
        w.put(2, 2);
        // NTREESL and the literal context map (7.3); NTREESD and the distance context map
        let k = clusters.len();
        var_u8(w, k as u32 - 1);
        if k > 1 {
            context_map(w, &map, k);
        }
        let kd = dclusters.len();
        var_u8(w, kd as u32 - 1);
        if kd > 1 {
            context_map(w, &dmap, kd);
        }
        let lit_c: Vec<Vec<(u16, u8)>> = clusters.iter().map(|h| prefix_code(w, h, 8)).collect();
        let cmd_c = prefix_code(w, &cmd_f, 10);
        let dist_c: Vec<Vec<(u16, u8)>> = dclusters.iter().map(|h| prefix_code(w, h, 6)).collect();
        for c in &self.cmds {
            let (cc, cl) = cmd_c[c.code as usize];
            w.put(cc as u32, cl as u32);
            let code = c.code as usize;
            let (ib, cb) = super::CMD_GROUP[code >> 6];
            let ic = ib as usize + ((code >> 3) & 7);
            let ccode = cb as usize + (code & 7);
            w.put(c.insert - INS_BASE[ic], INS_EXTRA[ic] as u32);
            if c.copy > 0 {
                w.put(c.copy - COPY_BASE[ccode], COPY_EXTRA[ccode] as u32);
            } else {
                // the copy of the last command is read but not made
                w.put(0, COPY_EXTRA[ccode] as u32);
            }
            for j in c.lit as usize..(c.lit + c.insert) as usize {
                let t = if k > 1 { map[ctx_of(j)] as usize } else { 0 };
                let (lc, ll) = lit_c[t][d[j] as usize];
                w.put(lc as u32, ll as u32);
            }
            if c.dcode != u16::MAX {
                let (dc, dl) = dist_c[dmap[dist_ctx(c.copy)] as usize][c.dcode as usize];
                w.put(dc as u32, dl as u32);
                w.put(c.dextra, c.dbits as u32);
            }
        }
    }
}

impl std::fmt::Debug for BrotliEncoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrotliEncoder").field("in", &(self.base + self.buf.len() as u64)).finish_non_exhaustive()
    }
}

/// Bytes `a..` and `b..` alike, up to `max`.
#[inline(always)]
fn match_len(d: &[u8], a: usize, b: usize, max: usize) -> usize {
    let mut n = 0;
    while n + 8 <= max {
        let x = u64::from_le_bytes(d[a + n..a + n + 8].try_into().unwrap()) ^ u64::from_le_bytes(d[b + n..b + n + 8].try_into().unwrap());
        if x != 0 {
            return n + (x.trailing_zeros() / 8) as usize;
        }
        n += 8;
    }
    while n < max && d[a + n] == d[b + n] {
        n += 1;
    }
    n
}

/// The code (0..24) of a length in an insert or copy table (5): the last whose base is not above it.
fn len_code(base: &[u32; 24], n: usize) -> usize {
    if n < 6 && base[0] == 0 {
        // inserts of 0-5 bytes: the code is the length
        return n;
    }
    if (2..10).contains(&n) && base[0] == 2 {
        // copies of 2-9 bytes: the length less 2
        return n - 2;
    }
    base.partition_point(|&b| b as usize <= n) - 1
}

/// The cell of the command table (5) whose insert and copy codes start at `ib` and `cb` (2..11).
fn group(ib: usize, cb: usize) -> usize {
    (2..11).find(|&g| super::CMD_GROUP[g] == (ib as u8, cb as u8)).unwrap()
}

/// The distance context of a copy length (7.2).
fn dist_ctx(copy: u32) -> usize {
    (copy.min(5) - 2) as usize
}

/// A number 0-255 as 9.2's VarLenUint8.
fn var_u8(w: &mut Writer, v: u32) {
    if v == 0 {
        w.put(0, 1);
    } else {
        let n = 31 - v.leading_zeros();
        w.put(1, 1);
        w.put(n, 3);
        w.put(v - (1 << n), n);
    }
}

/// A context map of `k` codes (7.3): no run lengths, no move-to-front.
fn context_map(w: &mut Writer, map: &[u8], k: usize) {
    w.put(0, 1); // RLEMAX 0
    let mut f = vec![0u32; k];
    for &m in map {
        f[m as usize] += 1;
    }
    let codes = prefix_code(w, &f, 32 - (k as u32 - 1).leading_zeros());
    for &m in map {
        let (c, l) = codes[m as usize];
        w.put(c as u32, l as u32);
    }
    w.put(0, 1); // IMTF 0
}

/// Bits a code made for `h` costs its symbols (Shannon's bound), and a little for each symbol the
/// code has to write down.
fn cost<const N: usize>(h: &[u32; N]) -> f32 {
    let mut total = 0u32;
    let mut sum = 0.0;
    let mut used = 0;
    for &f in h {
        if f > 0 {
            total += f;
            sum += nlogn(f);
            used += 1;
        }
    }
    if total == 0 {
        return 0.0;
    }
    nlogn(total) - sum + 5.0 * used as f32 + 40.0
}

/// n log2 n, from a table for the counts most are.
#[inline(always)]
fn nlogn(n: u32) -> f32 {
    static TABLE: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| (0..4096u32).map(|i| if i == 0 { 0.0 } else { i as f32 * (i as f32).log2() }).collect());
    match t.get(n as usize) {
        Some(&v) => v,
        None => n as f32 * (n as f32).log2(),
    }
}

/// The cost of `a` and `b` joined, without making the join.
fn cost_joined<const N: usize>(a: &[u32; N], b: &[u32; N]) -> f32 {
    let mut total = 0u32;
    let mut sum = 0.0;
    let mut used = 0;
    for s in 0..N {
        let f = a[s] + b[s];
        if f > 0 {
            total += f;
            sum += nlogn(f);
            used += 1;
        }
    }
    if total == 0 {
        return 0.0;
    }
    nlogn(total) - sum + 5.0 * used as f32 + 40.0
}

/// The contexts' counts gathered into clusters that cost the least together: each context its own
/// cluster, then the two whose joining costs least joined while that saves bits (or while more than
/// `MAX_CLUSTERS` are left). Each context's cluster, and each cluster's counts.
fn cluster<const N: usize>(hist: &[[u32; N]]) -> (Vec<u8>, Vec<[u32; N]>) {
    const MAX_CLUSTERS: usize = 64;
    let mut cl: Vec<[u32; N]> = Vec::new();
    let mut of: Vec<usize> = vec![usize::MAX; hist.len()];
    for (i, h) in hist.iter().enumerate() {
        if h.iter().any(|&f| f > 0) {
            of[i] = cl.len();
            cl.push(*h);
        }
    }
    if cl.is_empty() {
        return (vec![0; hist.len()], vec![[0; N]]);
    }
    let mut costs: Vec<f32> = cl.iter().map(cost).collect();
    let mut alive = vec![true; cl.len()];
    let join = |a: &[u32; N], b: &[u32; N]| -> [u32; N] { std::array::from_fn(|s| a[s] + b[s]) };
    // the saving of each pair, kept and updated as clusters join
    let n = cl.len();
    let mut delta = vec![f32::INFINITY; n * n];
    for a in 0..n {
        for b in a + 1..n {
            delta[a * n + b] = cost_joined(&cl[a], &cl[b]) - costs[a] - costs[b];
        }
    }
    let mut left = n;
    while left > 1 {
        let (mut best, mut ba, mut bb) = (f32::INFINITY, 0, 0);
        for a in 0..n {
            if !alive[a] {
                continue;
            }
            for b in a + 1..n {
                if alive[b] && delta[a * n + b] < best {
                    (best, ba, bb) = (delta[a * n + b], a, b);
                }
            }
        }
        if best >= 0.0 && left <= MAX_CLUSTERS {
            break;
        }
        cl[ba] = join(&cl[ba], &cl[bb]);
        costs[ba] = cost(&cl[ba]);
        alive[bb] = false;
        left -= 1;
        for o in of.iter_mut() {
            if *o == bb {
                *o = ba;
            }
        }
        for (c, &on) in alive.iter().enumerate() {
            if c != ba && on {
                let (x, y) = (ba.min(c), ba.max(c));
                delta[x * n + y] = cost_joined(&cl[x], &cl[y]) - costs[x] - costs[y];
            }
        }
    }
    // the clusters left, numbered in the order the contexts first name them
    let mut number = vec![usize::MAX; n];
    let mut out = Vec::new();
    let mut map = vec![0u8; hist.len()];
    for (i, &o) in of.iter().enumerate() {
        if o == usize::MAX {
            continue;
        }
        if number[o] == usize::MAX {
            number[o] = out.len();
            out.push(cl[o]);
        }
        map[i] = number[o] as u8;
    }
    (map, out)
}

/// ISLAST 0, MNIBBLES and MLEN - 1 (9.2).
fn mlen_header(w: &mut Writer, len: usize) {
    let m = len - 1;
    let nibbles = if m < 1 << 16 {
        4
    } else if m < 1 << 20 {
        5
    } else {
        6
    };
    w.put(0, 1);
    w.put(nibbles - 4, 2);
    w.put(m as u32, 4 * nibbles);
}

/// A prefix code for counts `freq` (3.4, 3.5) written to `w`; each symbol's code (reversed for the
/// low-bit-first stream) and length.
fn prefix_code(w: &mut Writer, freq: &[u32], abits: u32) -> Vec<(u16, u8)> {
    let n = freq.len();
    let mut codes = vec![(0u16, 0u8); n];
    let used: Vec<usize> = (0..n).filter(|&s| freq[s] > 0).collect();
    if used.len() <= 2 {
        // a simple code (3.4): HSKIP 1, NSYM - 1, the symbols
        let syms: Vec<usize> = match used.len() {
            0 => vec![0],
            _ => used.clone(),
        };
        w.put(1, 2);
        w.put(syms.len() as u32 - 1, 2);
        for &s in &syms {
            w.put(s as u32, abits);
        }
        if syms.len() == 2 {
            // lengths 1 and 1: the smaller symbol 0
            codes[syms[0].min(syms[1])] = (0, 1);
            codes[syms[0].max(syms[1])] = (1, 1);
        }
        return codes;
    }
    let mut lens = vec![0u8; n];
    if n <= 288 {
        code_lengths_in::<288, 576>(freq, 15, &mut lens);
    } else {
        code_lengths_in::<NCMD, { 2 * NCMD }>(freq, 15, &mut lens);
    }
    codes_of(&lens, &mut codes);
    // the lengths as code length symbols (0-15 a length, 16 repeat the last length that was not
    // zero, 17 repeat zero; repeats one after another multiply, 3.5), up to the last length not zero
    let last = lens.iter().rposition(|&l| l != 0).unwrap();
    let mut toks: Vec<(u8, u8)> = Vec::new();
    let mut prev = 8u8;
    let mut i = 0;
    while i <= last {
        let v = lens[i];
        let mut r = 1;
        while i + r <= last && lens[i + r] == v {
            r += 1;
        }
        i += r;
        if v == 0 {
            repeat_zeros(&mut toks, r);
        } else {
            repeat_value(&mut toks, v, prev, r);
            prev = v;
        }
    }
    let mut cl_f = [0u32; 18];
    for &(s, _) in &toks {
        cl_f[s as usize] += 1;
    }
    let mut cl = [0u8; 18];
    code_lengths_in::<18, 36>(&cl_f, 5, &mut cl);
    let mut cl_codes = [(0u16, 0u8); 18];
    codes_of(&cl, &mut cl_codes);
    // HSKIP 0, then the code length code's lengths in their order until its space is full
    w.put(0, 2);
    let mut space = 32i32;
    for &idx in &CL_ORDER {
        let v = cl[idx];
        let k = CL_FIXED.iter().position(|&(x, l)| x == v && l > 0).unwrap();
        let l = CL_FIXED[k].1 as u32;
        w.put(k as u32 & ((1 << l) - 1), l);
        if v != 0 {
            space -= 32 >> v;
            if space <= 0 {
                break;
            }
        }
    }
    for &(s, x) in &toks {
        let (c, l) = cl_codes[s as usize];
        w.put(c as u32, l as u32);
        match s {
            16 => w.put(x as u32, 2),
            17 => w.put(x as u32, 3),
            _ => {}
        }
    }
    codes
}

/// `r` zero lengths: as they are when fewer than 3, else 17s whose counts multiply (3.5: each 17
/// after a 17 makes the count (count - 2) * 8 + 3 + its bits). Split as the reference encoder does
/// (11 as one zero and a run of 10).
fn repeat_zeros(toks: &mut Vec<(u8, u8)>, mut r: usize) {
    if r == 11 {
        toks.push((0, 0));
        r -= 1;
    }
    if r < 3 {
        toks.extend(std::iter::repeat_n((0, 0), r));
        return;
    }
    let from = toks.len();
    r -= 3;
    loop {
        toks.push((17, (r & 7) as u8));
        r >>= 3;
        if r == 0 {
            break;
        }
        r -= 1;
    }
    toks[from..].reverse();
}

/// `r` lengths `v`, the last length not zero before them `prev`: one written as itself unless it
/// is `prev`, then 16s whose counts multiply (each 16 after a 16: (count - 2) * 4 + 3 + its bits).
/// Split as the reference encoder does (7 as one length and a run of 6).
fn repeat_value(toks: &mut Vec<(u8, u8)>, v: u8, prev: u8, mut r: usize) {
    if v != prev {
        toks.push((v, 0));
        r -= 1;
    }
    if r == 7 {
        toks.push((v, 0));
        r -= 1;
    }
    if r < 3 {
        toks.extend(std::iter::repeat_n((v, 0), r));
        return;
    }
    let from = toks.len();
    r -= 3;
    loop {
        toks.push((16, (r & 3) as u8));
        r >>= 2;
        if r == 0 {
            break;
        }
        r -= 1;
    }
    toks[from..].reverse();
}

/// `data` compressed whole at `quality`.
pub fn brotli_level(data: &[u8], quality: u32) -> Vec<u8> {
    let mut e = BrotliEncoder::new(quality);
    let mut out = Vec::new();
    e.write(data, &mut out);
    e.finish(&mut out);
    out
}
