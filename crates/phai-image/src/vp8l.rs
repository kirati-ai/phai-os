//! WebP's lossless format (VP8L), read from its specification (RFC 9649 section 3, "WebP Lossless
//! Bitstream"): canonical prefix codes in two levels, the four transforms (predictor, colour,
//! subtract green, colour indexing), backward references with the 120 short distances, the
//! colour cache and meta prefix codes. Pixels are ARGB words as the specification has them.
//!
//! What a broken file can ask for is bounded before memory is taken: the picture's size against
//! the caller's limit, the prefix codes' tables against how many there can be.

use crate::Error;

/// Bits read least significant first (RFC 9649 3.3).
pub(crate) struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    buf: u64,
    n: u32,
    /// asked for more bits than the data has
    pub over: bool,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Bits<'a> {
        let mut b = Bits { data, at: 0, buf: 0, n: 0, over: false };
        b.fill();
        b
    }

    #[inline]
    fn fill(&mut self) {
        while self.n <= 56 {
            let Some(&byte) = self.data.get(self.at) else { return };
            self.buf |= (byte as u64) << self.n;
            self.at += 1;
            self.n += 8;
        }
    }

    #[inline]
    fn peek(&mut self, n: u32) -> u32 {
        if self.n < n {
            self.fill();
        }
        (self.buf & ((1u64 << n) - 1)) as u32
    }

    #[inline]
    fn skip(&mut self, n: u32) {
        if self.n < n {
            self.over = true;
            self.buf = 0;
            self.n = 0;
            return;
        }
        self.buf >>= n;
        self.n -= n;
    }

    #[inline]
    pub fn read(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let v = self.peek(n);
        self.skip(n);
        v
    }
}

/// A prefix code as a two-level table: `root` indexed by the next `bits` bits; an entry is
/// (length << 16 | symbol), or for a longer code (0x8000_0000 | sub-table bits << 24 | offset).
#[derive(Default)]
struct Code {
    bits: u32,
    table: Vec<u32>,
    /// a code of one symbol takes no bits (RFC 9649 3.7.2.1.1)
    single: Option<u16>,
}

const LONG: u32 = 0x8000_0000;

impl Code {
    /// The canonical code of these code lengths (0 = the symbol is not used), complete or of one
    /// symbol, as the specification requires.
    fn new(lengths: &[u8], budget: &mut usize) -> Result<Code, Error> {
        let mut count = [0u32; 16];
        for &l in lengths {
            count[l as usize] += 1;
        }
        count[0] = 0;
        let used: u32 = count.iter().sum();
        if used == 0 {
            return Err(Error::Bad("WebP prefix code with no symbol"));
        }
        if used == 1 {
            let s = lengths.iter().position(|&l| l > 0).unwrap_or(0);
            return Ok(Code { single: Some(s as u16), ..Default::default() });
        }
        // complete: the codes fill the whole space, no more and no less
        let mut left = 1i64;
        for c in &count[1..] {
            left = left * 2 - *c as i64;
            if left < 0 {
                return Err(Error::Bad("WebP prefix code over-full"));
            }
        }
        if left != 0 {
            return Err(Error::Bad("WebP prefix code incomplete"));
        }
        let longest = (1..16).rev().find(|&l| count[l] > 0).unwrap_or(1) as u32;
        let bits = longest.min(8);
        // each code, canonical order, bit-reversed since the stream is read low bit first
        let mut next = [0u32; 16];
        let mut code = 0u32;
        for l in 1..16 {
            code = (code + count[l - 1]) << 1;
            next[l] = code;
        }
        let mut codes: Vec<(u32, u32, u16)> = Vec::with_capacity(used as usize);
        for (s, &l) in lengths.iter().enumerate() {
            if l > 0 {
                let c = next[l as usize];
                next[l as usize] += 1;
                codes.push((c.reverse_bits() >> (32 - l as u32), l as u32, s as u16));
            }
        }
        // how long a sub-table each root slot needs
        let mut sub = vec![0u32; 1 << bits];
        for &(c, l, _) in &codes {
            if l > bits {
                let slot = (c & ((1 << bits) - 1)) as usize;
                sub[slot] = sub[slot].max(l - bits);
            }
        }
        let size = (1usize << bits) + sub.iter().filter(|&&b| b > 0).map(|&b| 1usize << b).sum::<usize>();
        *budget = budget.checked_sub(size).ok_or(Error::Bad("WebP lossless: too many prefix codes"))?;
        let mut table = vec![0u32; size];
        let mut at = 1usize << bits;
        for (slot, &b) in sub.iter().enumerate() {
            if b > 0 {
                table[slot] = LONG | (b << 24) | at as u32;
                at += 1 << b;
            }
        }
        for &(c, l, s) in &codes {
            if l <= bits {
                let mut i = c as usize;
                while i < 1 << bits {
                    table[i] = (l << 16) | s as u32;
                    i += 1 << l;
                }
            } else {
                let e = table[(c & ((1 << bits) - 1)) as usize];
                let (sb, off) = ((e >> 24) & 0x7F, (e & 0xFF_FFFF) as usize);
                let mut i = (c >> bits) as usize;
                while i < 1 << sb {
                    table[off + i] = ((l - bits) << 16) | s as u32;
                    i += 1 << (l - bits);
                }
            }
        }
        Ok(Code { bits, table, single: None })
    }

    #[inline]
    fn read(&self, b: &mut Bits) -> u32 {
        if let Some(s) = self.single {
            return s as u32;
        }
        let e = self.table[b.peek(self.bits) as usize];
        if e & LONG == 0 {
            b.skip(e >> 16);
            return e & 0xFFFF;
        }
        b.skip(self.bits);
        let sb = (e >> 24) & 0x7F;
        let e2 = self.table[(e & 0xFF_FFFF) as usize + b.peek(sb) as usize];
        b.skip(e2 >> 16);
        e2 & 0xFFFF
    }
}

/// The order code-length code lengths come in (RFC 9649 3.7.2.1.2).
const CL_ORDER: [usize; 19] = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

/// The 120 short distances as (x, y) offsets (RFC 9649 3.6.2.3).
#[rustfmt::skip]
const DISTANCES: [(i8, i8); 120] = [
    (0, 1), (1, 0), (1, 1), (-1, 1), (0, 2), (2, 0), (1, 2), (-1, 2), (2, 1), (-2, 1), (2, 2), (-2, 2),
    (0, 3), (3, 0), (1, 3), (-1, 3), (3, 1), (-3, 1), (2, 3), (-2, 3), (3, 2), (-3, 2), (0, 4), (4, 0),
    (1, 4), (-1, 4), (4, 1), (-4, 1), (3, 3), (-3, 3), (2, 4), (-2, 4), (4, 2), (-4, 2), (0, 5), (3, 4),
    (-3, 4), (4, 3), (-4, 3), (5, 0), (1, 5), (-1, 5), (5, 1), (-5, 1), (2, 5), (-2, 5), (5, 2), (-5, 2),
    (4, 4), (-4, 4), (3, 5), (-3, 5), (5, 3), (-5, 3), (0, 6), (6, 0), (1, 6), (-1, 6), (6, 1), (-6, 1),
    (2, 6), (-2, 6), (6, 2), (-6, 2), (4, 5), (-4, 5), (5, 4), (-5, 4), (3, 6), (-3, 6), (6, 3), (-6, 3),
    (0, 7), (7, 0), (1, 7), (-1, 7), (5, 5), (-5, 5), (7, 1), (-7, 1), (4, 6), (-4, 6), (6, 4), (-6, 4),
    (2, 7), (-2, 7), (7, 2), (-7, 2), (3, 7), (-3, 7), (7, 3), (-7, 3), (5, 6), (-5, 6), (6, 5), (-6, 5),
    (8, 0), (4, 7), (-4, 7), (7, 4), (-7, 4), (8, 1), (8, 2), (6, 6), (-6, 6), (8, 3), (5, 7), (-5, 7),
    (7, 5), (-7, 5), (8, 4), (6, 7), (-6, 7), (7, 6), (-7, 6), (8, 5), (7, 7), (-7, 7), (8, 6), (8, 7),
];

/// Reads one prefix code of `alphabet` symbols (RFC 9649 3.7.2.1).
fn read_code(b: &mut Bits, alphabet: usize, budget: &mut usize) -> Result<Code, Error> {
    let mut lengths = vec![0u8; alphabet];
    if b.read(1) == 1 {
        // simple: one or two symbols
        let n = b.read(1) + 1;
        let first_bits = if b.read(1) == 1 { 8 } else { 1 };
        let s0 = b.read(first_bits) as usize;
        *lengths.get_mut(s0).ok_or(Error::Bad("WebP symbol past its alphabet"))? = 1;
        if n == 2 {
            let s1 = b.read(8) as usize;
            *lengths.get_mut(s1).ok_or(Error::Bad("WebP symbol past its alphabet"))? = 1;
        }
        if b.over {
            return Err(Error::Short);
        }
        // two symbols of the same value are one symbol
        return Code::new(&lengths, budget);
    }
    let mut cl = [0u8; 19];
    let n = 4 + b.read(4) as usize;
    for &i in &CL_ORDER[..n] {
        cl[i] = b.read(3) as u8;
    }
    let mut small = usize::MAX;
    let cl_code = Code::new(&cl, &mut small)?;
    let mut max_symbol = alphabet;
    if b.read(1) == 1 {
        let nbits = 2 + 2 * b.read(3);
        max_symbol = 2 + b.read(nbits) as usize;
        if max_symbol > alphabet {
            return Err(Error::Bad("WebP code lengths past the alphabet"));
        }
    }
    let (mut s, mut prev) = (0usize, 8u8);
    while s < alphabet {
        if max_symbol == 0 {
            break;
        }
        max_symbol -= 1;
        let c = cl_code.read(b);
        if b.over {
            return Err(Error::Short);
        }
        match c {
            0..=15 => {
                lengths[s] = c as u8;
                s += 1;
                if c != 0 {
                    prev = c as u8;
                }
            }
            _ => {
                let (n, v) = match c {
                    16 => (3 + b.read(2) as usize, prev),
                    17 => (3 + b.read(3) as usize, 0),
                    _ => (11 + b.read(7) as usize, 0),
                };
                if s + n > alphabet {
                    return Err(Error::Bad("WebP code lengths past the alphabet"));
                }
                lengths[s..s + n].fill(v);
                s += n;
            }
        }
    }
    Code::new(&lengths, budget)
}

/// The five codes of one prefix code group.
struct Group {
    green: Code,
    red: Code,
    blue: Code,
    alpha: Code,
    dist: Code,
}

#[inline]
fn copy_distance(prefix: u32, b: &mut Bits) -> usize {
    if prefix < 4 {
        return prefix as usize + 1;
    }
    let extra = (prefix - 2) >> 1;
    let offset = (2 + (prefix & 1)) << extra;
    (offset + b.read(extra)) as usize + 1
}

/// Reads an entropy-coded image of `w` x `h` (RFC 9649 3.7): the colour cache, for the main
/// image the meta prefix codes, then the pixels.
fn read_coded(b: &mut Bits, w: usize, h: usize, main: bool, budget: &mut usize) -> Result<Vec<u32>, Error> {
    let cache_bits = if b.read(1) == 1 {
        let c = b.read(4);
        if !(1..=11).contains(&c) {
            return Err(Error::Bad("WebP colour cache size"));
        }
        c
    } else {
        0
    };
    let mut meta_bits = 0;
    let mut meta: Vec<u32> = Vec::new();
    let mut meta_w = 0;
    if main && b.read(1) == 1 {
        meta_bits = b.read(3) + 2;
        meta_w = w.div_ceil(1 << meta_bits);
        meta = read_coded(b, meta_w, h.div_ceil(1 << meta_bits), false, budget)?;
        for m in meta.iter_mut() {
            *m = (*m >> 8) & 0xFFFF;
        }
    }
    // the groups: as many as the largest meta code says, but only those used are built (the
    // rest are read and dropped), so a few bytes cannot ask for 65536 groups' tables
    let count = meta.iter().max().map_or(1, |m| *m as usize + 1);
    let mut used = vec![false; count];
    if meta.is_empty() {
        used[0] = true;
    }
    for &m in &meta {
        used[m as usize] = true;
    }
    let cache_size = if cache_bits > 0 { 1usize << cache_bits } else { 0 };
    let mut groups: Vec<Option<Group>> = Vec::with_capacity(count.min(1 << 16));
    for &u in &used {
        let mut scratch = 1usize << 20;
        let bud: &mut usize = if u { budget } else { &mut scratch };
        let g = Group {
            green: read_code(b, 256 + 24 + cache_size, bud)?,
            red: read_code(b, 256, bud)?,
            blue: read_code(b, 256, bud)?,
            alpha: read_code(b, 256, bud)?,
            dist: read_code(b, 40, bud)?,
        };
        groups.push(u.then_some(g));
    }
    let n = w * h;
    let mut px = vec![0u32; n];
    let mut cache = vec![0u32; cache_size];
    let shift = 32 - cache_bits;
    let mut cached = 0usize; // pixels before this are in the cache
    let mut i = 0usize;
    let mask = if meta_bits > 0 { (1usize << meta_bits) - 1 } else { usize::MAX };
    let mut g = groups[0].as_ref();
    while i < n {
        if meta_bits > 0 {
            let (x, y) = (i % w, i / w);
            if x & mask == 0 || g.is_none() {
                g = groups[meta[(y >> meta_bits) * meta_w + (x >> meta_bits)] as usize].as_ref();
            }
        }
        let gr = g.ok_or(Error::Bad("WebP group"))?;
        let s = gr.green.read(b);
        if s < 256 {
            let r = gr.red.read(b);
            let bl = gr.blue.read(b);
            let a = gr.alpha.read(b);
            px[i] = (a << 24) | (r << 16) | (s << 8) | bl;
            i += 1;
        } else if s < 256 + 24 {
            let len = copy_distance(s - 256, b);
            let ds = gr.dist.read(b);
            let code = copy_distance(ds, b);
            let dist = if code > 120 {
                code - 120
            } else {
                let (dx, dy) = DISTANCES[code - 1];
                let d = dy as isize * w as isize + dx as isize;
                if d < 1 { 1 } else { d as usize }
            };
            if dist > i || len > n - i {
                return Err(Error::Bad("WebP backward reference out of the picture"));
            }
            for k in i..i + len {
                px[k] = px[k - dist];
            }
            i += len;
            // a copy may cross into another meta block or row: look the group up again
            if meta_bits > 0 {
                g = None;
            }
        } else {
            let key = (s - 280) as usize;
            // bring the cache up to date with every pixel before this one
            while cached < i {
                cache[(px[cached].wrapping_mul(0x1e35a7bd) >> shift) as usize] = px[cached];
                cached += 1;
            }
            px[i] = *cache.get(key).ok_or(Error::Bad("WebP colour cache key"))?;
            i += 1;
        }
        if b.over {
            return Err(Error::Short);
        }
    }
    Ok(px)
}

enum Transform {
    Predictor { bits: u32, w: usize, data: Vec<u32> },
    Colour { bits: u32, w: usize, data: Vec<u32> },
    SubtractGreen,
    Index { bits: u32, w: usize, table: Vec<u32> },
}

#[inline]
fn add(a: u32, b: u32) -> u32 {
    (((a & 0xFF00_FF00).wrapping_add(b & 0xFF00_FF00)) & 0xFF00_FF00) | (((a & 0x00FF_00FF).wrapping_add(b & 0x00FF_00FF)) & 0x00FF_00FF)
}

#[inline]
fn avg2(a: u32, b: u32) -> u32 {
    (((a ^ b) & 0xFEFE_FEFE) >> 1).wrapping_add(a & b)
}

#[inline]
fn byte(v: u32, s: u32) -> i32 {
    ((v >> s) & 0xFF) as i32
}

fn select(l: u32, t: u32, tl: u32) -> u32 {
    let mut pl = 0;
    let mut pt = 0;
    for s in [24, 16, 8, 0] {
        pl += (byte(t, s) - byte(tl, s)).abs();
        pt += (byte(l, s) - byte(tl, s)).abs();
    }
    if pl < pt { l } else { t }
}

fn clamp_full(a: u32, b: u32, c: u32) -> u32 {
    let mut out = 0;
    for s in [24, 16, 8, 0] {
        out |= ((byte(a, s) + byte(b, s) - byte(c, s)).clamp(0, 255) as u32) << s;
    }
    out
}

fn clamp_half(a: u32, b: u32) -> u32 {
    let mut out = 0;
    for s in [24, 16, 8, 0] {
        let (x, y) = (byte(a, s), byte(b, s));
        out |= ((x + (x - y) / 2).clamp(0, 255) as u32) << s;
    }
    out
}

fn predict(mode: u32, l: u32, t: u32, tr: u32, tl: u32) -> u32 {
    match mode {
        1 => l,
        2 => t,
        3 => tr,
        4 => tl,
        5 => avg2(avg2(l, tr), t),
        6 => avg2(l, tl),
        7 => avg2(l, t),
        8 => avg2(tl, t),
        9 => avg2(t, tr),
        10 => avg2(avg2(l, tl), avg2(t, tr)),
        11 => select(l, t, tl),
        12 => clamp_full(l, t, tl),
        13 => clamp_half(avg2(l, t), tl),
        _ => 0xFF00_0000, // 0, and 14 and 15 which the specification leaves black too
    }
}

fn delta(t: u32, c: u32) -> u32 {
    (((t as u8 as i8 as i32) * (c as u8 as i8 as i32)) >> 5) as u32
}

impl Transform {
    /// Undoes the transform on `px`, `h` rows; gives the pixels (wider after colour indexing).
    fn undo(&self, mut px: Vec<u32>, h: usize) -> Vec<u32> {
        match self {
            Transform::SubtractGreen => {
                for p in px.iter_mut() {
                    let g = (*p >> 8) & 0xFF;
                    *p = (*p & 0xFF00_FF00) | ((*p).wrapping_add(g << 16) & 0x00FF_0000) | ((*p).wrapping_add(g) & 0xFF);
                }
                px
            }
            Transform::Predictor { bits, w, data } => {
                let w = *w;
                let bw = w.div_ceil(1 << bits);
                for y in 0..h {
                    for x in 0..w {
                        let i = y * w + x;
                        let p = if y == 0 {
                            if x == 0 { 0xFF00_0000 } else { px[i - 1] }
                        } else if x == 0 {
                            px[i - w]
                        } else {
                            let mode = (data[(y >> bits) * bw + (x >> bits)] >> 8) & 0xF;
                            // the top-right of the last column is this row's first pixel
                            predict(mode, px[i - 1], px[i - w], px[i - w + 1], px[i - w - 1])
                        };
                        px[i] = add(px[i], p);
                    }
                }
                px
            }
            Transform::Colour { bits, w, data } => {
                let w = *w;
                let bw = w.div_ceil(1 << bits);
                for y in 0..h {
                    for x in 0..w {
                        let e = data[(y >> bits) * bw + (x >> bits)];
                        let (g2r, g2b, r2b) = (e & 0xFF, (e >> 8) & 0xFF, (e >> 16) & 0xFF);
                        let p = px[y * w + x];
                        let g = (p >> 8) & 0xFF;
                        let r = ((p >> 16).wrapping_add(delta(g2r, g))) & 0xFF;
                        let b = (p.wrapping_add(delta(g2b, g)).wrapping_add(delta(r2b, r))) & 0xFF;
                        px[y * w + x] = (p & 0xFF00_FF00) | (r << 16) | b;
                    }
                }
                px
            }
            Transform::Index { bits, w, table } => {
                let w = *w;
                let packed_w = w.div_ceil(1 << bits);
                let mut colours = [0u32; 256];
                colours[..table.len()].copy_from_slice(table);
                let per = 1usize << bits;
                let bpp = 8 >> bits;
                let mask = (1u32 << bpp) - 1;
                let mut out = vec![0u32; w * h];
                for y in 0..h {
                    for x in 0..w {
                        let v = (px[y * packed_w + x / per] >> 8) & 0xFF;
                        let k = (v >> (bpp * (x % per))) & mask;
                        out[y * w + x] = colours[k as usize];
                    }
                }
                out
            }
        }
    }
}

/// Reads an image stream: the transforms, then the main entropy-coded image, and undoes the
/// transforms (RFC 9649 3.5-3.7). Used for VP8L itself and for WebP's compressed alpha.
pub(crate) fn read_stream(b: &mut Bits, w: usize, h: usize) -> Result<Vec<u32>, Error> {
    let mut transforms = Vec::new();
    let mut seen = [false; 4];
    let mut xs = w;
    // the prefix codes' tables may take this many entries in all (4 bytes each): far more than
    // any encoder makes, far less than a broken file could otherwise ask for
    let mut budget = (w * h * 2).clamp(1 << 22, 1 << 26);
    while b.read(1) == 1 {
        let kind = b.read(2) as usize;
        if seen[kind] {
            return Err(Error::Bad("WebP transform used twice"));
        }
        seen[kind] = true;
        transforms.push(match kind {
            0 | 1 => {
                let bits = b.read(3) + 2;
                let data = read_coded(b, xs.div_ceil(1 << bits), h.div_ceil(1 << bits), false, &mut budget)?;
                if kind == 0 { Transform::Predictor { bits, w: xs, data } } else { Transform::Colour { bits, w: xs, data } }
            }
            2 => Transform::SubtractGreen,
            _ => {
                let n = b.read(8) as usize + 1;
                let mut table = read_coded(b, n, 1, false, &mut budget)?;
                for i in 1..n {
                    table[i] = add(table[i], table[i - 1]);
                }
                let bits = match n {
                    0..=2 => 3,
                    3..=4 => 2,
                    5..=16 => 1,
                    _ => 0,
                };
                let t = Transform::Index { bits, w: xs, table };
                xs = xs.div_ceil(1 << bits);
                t
            }
        });
        if b.over {
            return Err(Error::Short);
        }
    }
    let mut px = read_coded(b, xs, h, true, &mut budget)?;
    for t in transforms.iter().rev() {
        px = t.undo(px, h);
    }
    Ok(px)
}

/// The size a VP8L bitstream says it is, and whether it uses alpha (RFC 9649 3.2).
pub(crate) fn header(data: &[u8]) -> Result<(usize, usize, bool), Error> {
    if data.len() < 5 {
        return Err(Error::Short);
    }
    if data[0] != 0x2F {
        return Err(Error::Bad("not a WebP lossless bitstream"));
    }
    let v = u32::from_le_bytes([data[1], data[2], data[3], data[4]]);
    if v >> 29 != 0 {
        return Err(Error::Bad("WebP lossless version"));
    }
    Ok(((v & 0x3FFF) as usize + 1, ((v >> 14) & 0x3FFF) as usize + 1, (v >> 28) & 1 == 1))
}

/// Decodes a VP8L bitstream to RGBA, refusing more than `most_pixels`.
pub(crate) fn decode(data: &[u8], most_pixels: usize) -> Result<(usize, usize, Vec<u8>), Error> {
    let (w, h, _) = header(data)?;
    if w * h > most_pixels.min(crate::MOST_PIXELS) {
        return Err(Error::Bad("WebP larger than allowed"));
    }
    let mut b = Bits::new(&data[5..]);
    let px = read_stream(&mut b, w, h)?;
    let mut rgba = Vec::with_capacity(w * h * 4);
    for p in px {
        rgba.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8]);
    }
    Ok((w, h, rgba))
}
