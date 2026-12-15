//! QR codes, written from ISO/IEC 18004:2015 (docs/blueprint.md 2.3): byte mode (8.4.4), versions
//! 1 to 40 (up to 2331 bytes at level M: an address, or a VPN device's whole settings), the four error correction levels,
//! Reed-Solomon over GF(2^8) with x^8 + x^4 + x^3 + x^2 + 1 (7.5.2), the eight masks and their
//! penalty scores (7.8), format information (7.9) and version information (7.10).
//!
//! [`encode`] gives a [`Code`]: a square of dark and light modules, drawn by [`Code::to_svg`] for a
//! page or [`Code::to_console`] for the Linux text console (light modules as blocks, so the code
//! reads light-on-dark as the console shows it).

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6)
#![forbid(unsafe_code)]

/// Error correction level (7.5.1): how much of the code may be lost and still read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// about 7%
    L,
    /// about 15%
    M,
    /// about 25%
    Q,
    /// about 30%
    H,
}

impl Level {
    /// The two bits of format information (Table 12).
    fn bits(self) -> u32 {
        match self {
            Level::L => 0b01,
            Level::M => 0b00,
            Level::Q => 0b11,
            Level::H => 0b10,
        }
    }

    fn index(self) -> usize {
        match self {
            Level::L => 0,
            Level::M => 1,
            Level::Q => 2,
            Level::H => 3,
        }
    }
}

/// The highest version written here (all of ISO/IEC 18004).
pub const MAX_VERSION: u8 = 40;

/// Table 9: the error correction codewords per block, for L, M, Q and H, versions 1 to 40.
const EC_PER_BLOCK: [[u8; 40]; 4] = [
    [7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28, 30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28],
    [13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30, 28, 30, 30, 30, 30, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28, 30, 24, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
];

/// Table 9: how many blocks, for L, M, Q and H, versions 1 to 40.
const BLOCK_COUNT: [[u8; 40]; 4] = [
    [1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25],
    [1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49],
    [1, 1, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 12, 16, 12, 17, 16, 18, 21, 20, 23, 23, 25, 27, 29, 34, 34, 35, 38, 40, 43, 45, 48, 51, 53, 56, 59, 62, 65, 68],
    [1, 1, 2, 4, 4, 4, 5, 6, 8, 8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25, 25, 34, 30, 32, 35, 37, 40, 42, 45, 48, 51, 54, 57, 60, 63, 66, 70, 74, 77, 81],
];

/// The modules a version leaves for data and error correction (Table 1's "data modules"): the
/// symbol less its finder patterns with separators, timing, alignment patterns, format and
/// version information and the dark module. Its whole bytes are the codewords, the rest the
/// remainder bits.
pub fn data_modules(version: u8) -> usize {
    let v = version as usize;
    let mut m = (16 * v + 128) * v + 64;
    if v >= 2 {
        let align = v / 7 + 2;
        m -= (25 * align - 10) * align - 55;
        if v >= 7 {
            m -= 36;
        }
    }
    m
}

/// Table 9 for a version and level: the error correction codewords per block, then (blocks, data
/// codewords per block) for the first group and the second (one more data codeword each). The
/// codewords are shared out over the blocks as the standard's table has them: the longer last.
pub fn blocks(version: u8, level: Level) -> (usize, (usize, usize), (usize, usize)) {
    let ec = EC_PER_BLOCK[level.index()][version as usize - 1] as usize;
    let n = BLOCK_COUNT[level.index()][version as usize - 1] as usize;
    let total = data_modules(version) / 8;
    let long = total % n;
    let short_len = total / n - ec;
    (ec, (n - long, short_len), (long, if long > 0 { short_len + 1 } else { 0 }))
}

/// Annex E: the centres of the alignment patterns, rows and columns alike: 6, then evenly spaced
/// (by an even step) to the far side's 7th module from the edge; none for version 1.
pub fn align(version: u8) -> Vec<usize> {
    if version == 1 {
        return Vec::new();
    }
    let v = version as usize;
    let count = v / 7 + 2;
    let last = 17 + 4 * v - 7;
    let step = if v == 32 { 26 } else { (v * 4 + count * 2 + 1) / (count * 2 - 2) * 2 };
    let mut out: Vec<usize> = (0..count - 1).map(|i| last - i * step).collect();
    out.push(6);
    out.reverse();
    out
}

/// How many data codewords a version and level hold.
pub fn data_capacity(version: u8, level: Level) -> usize {
    let (_, (b1, d1), (b2, d2)) = blocks(version, level);
    b1 * d1 + b2 * d2
}

/// How many bytes of data fit (byte mode: 4 bits of mode, 8 or 16 bits of count).
pub fn byte_capacity(version: u8, level: Level) -> usize {
    let count_bits = if version < 10 { 8 } else { 16 };
    (data_capacity(version, level) * 8 - 4 - count_bits) / 8
}

/// Arithmetic in GF(2^8) with the field's polynomial 0x11D (7.5.2), by tables of powers of α = 2.
mod gf {
    pub struct Tables {
        pub exp: [u8; 512],
        pub log: [u8; 256],
    }

    pub const fn tables() -> Tables {
        let mut exp = [0u8; 512];
        let mut log = [0u8; 256];
        let mut x: u16 = 1;
        let mut i = 0;
        while i < 255 {
            exp[i] = x as u8;
            log[x as usize] = i as u8;
            x <<= 1;
            if x & 0x100 != 0 {
                x ^= 0x11D;
            }
            i += 1;
        }
        while i < 512 {
            exp[i] = exp[i - 255];
            i += 1;
        }
        Tables { exp, log }
    }

    pub static T: Tables = tables();

    pub fn mul(a: u8, b: u8) -> u8 {
        if a == 0 || b == 0 {
            0
        } else {
            T.exp[T.log[a as usize] as usize + T.log[b as usize] as usize]
        }
    }
}

/// The generator polynomial of degree `n`: (x - α^0)(x - α^1)...(x - α^(n-1)), highest power first,
/// without its leading 1.
fn generator(n: usize) -> Vec<u8> {
    let mut g = vec![1u8];
    for i in 0..n {
        let a = gf::T.exp[i];
        let mut next = vec![0u8; g.len() + 1];
        for (j, &c) in g.iter().enumerate() {
            next[j] ^= c;
            next[j + 1] ^= gf::mul(c, a);
        }
        g = next;
    }
    g.remove(0);
    g
}

/// The `n` error correction codewords of `data` (7.5.2): the remainder of data(x)·x^n ÷ g(x).
pub fn reed_solomon(data: &[u8], n: usize) -> Vec<u8> {
    let g = generator(n);
    let mut rem = vec![0u8; n];
    for &d in data {
        let factor = d ^ rem[0];
        rem.remove(0);
        rem.push(0);
        for (r, &c) in rem.iter_mut().zip(&g) {
            *r ^= gf::mul(c, factor);
        }
    }
    rem
}

/// The 15 bits of format information (7.9): level and mask, BCH(15,5) with 0x537, XOR 0x5412.
pub fn format_bits(level: Level, mask: u8) -> u32 {
    let data = level.bits() << 3 | mask as u32;
    let mut rem = data << 10;
    for i in (10..15).rev() {
        if rem >> i & 1 == 1 {
            rem ^= 0x537 << (i - 10);
        }
    }
    (data << 10 | rem) ^ 0x5412
}

/// The 18 bits of version information (7.10), versions 7 and up: BCH(18,6) with 0x1F25.
pub fn version_bits(version: u8) -> u32 {
    let data = version as u32;
    let mut rem = data << 12;
    for i in (12..18).rev() {
        if rem >> i & 1 == 1 {
            rem ^= 0x1F25 << (i - 12);
        }
    }
    data << 12 | rem
}

/// Why nothing was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// More bytes than version 40 holds at this level.
    TooLong { bytes: usize, most: usize },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::TooLong { bytes, most } => write!(f, "{bytes} bytes do not fit in a QR code here (at most {most})"),
        }
    }
}

/// A QR code: `size` × `size` modules, `true` dark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    pub version: u8,
    pub level: Level,
    pub mask: u8,
    pub size: usize,
    modules: Vec<bool>,
    function: Vec<bool>,
}

impl Code {
    fn blank(version: u8, level: Level) -> Code {
        let size = 17 + 4 * version as usize;
        Code { version, level, mask: 0, size, modules: vec![false; size * size], function: vec![false; size * size] }
    }

    /// The module at column `x`, row `y`: dark is `true`.
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.size + x]
    }

    /// Whether the module belongs to a function pattern or the format and version areas.
    pub fn is_function(&self, x: usize, y: usize) -> bool {
        self.function[y * self.size + x]
    }

    fn set(&mut self, x: usize, y: usize, dark: bool) {
        self.modules[y * self.size + x] = dark;
        self.function[y * self.size + x] = true;
    }

    /// Finder patterns with their separators (6.3.3), timing (6.3.5), alignment (6.3.6), the dark
    /// module, and the format and version areas reserved (filled in later).
    fn draw_function_patterns(&mut self) {
        let n = self.size;
        for i in 0..n {
            self.set(6, i, i % 2 == 0);
            self.set(i, 6, i % 2 == 0);
        }
        for (cx, cy) in [(3, 3), (n - 4, 3), (3, n - 4)] {
            for dy in -4i32..=4 {
                for dx in -4i32..=4 {
                    let (x, y) = (cx as i32 + dx, cy as i32 + dy);
                    if x < 0 || y < 0 || x >= n as i32 || y >= n as i32 {
                        continue;
                    }
                    let d = dx.abs().max(dy.abs());
                    self.set(x as usize, y as usize, d != 2 && d != 4);
                }
            }
        }
        let centres = align(self.version);
        for &cy in &centres {
            for &cx in &centres {
                let on_finder = (cx == 6 && cy == 6) || (cx == 6 && cy == n - 7) || (cx == n - 7 && cy == 6);
                if on_finder {
                    continue;
                }
                for dy in -2i32..=2 {
                    for dx in -2i32..=2 {
                        self.set((cx as i32 + dx) as usize, (cy as i32 + dy) as usize, dx.abs().max(dy.abs()) != 1);
                    }
                }
            }
        }
        self.draw_format(0);
        self.draw_version();
    }

    /// Format information in its two copies (7.9.1, Figure 25) and the dark module at (8, 4V + 9).
    fn draw_format(&mut self, bits: u32) {
        let n = self.size;
        let bit = |i: u32| bits >> i & 1 == 1;
        for i in 0..=5 {
            self.set(8, i as usize, bit(i));
        }
        self.set(8, 7, bit(6));
        self.set(8, 8, bit(7));
        self.set(7, 8, bit(8));
        for i in 9..15 {
            self.set(14 - i as usize, 8, bit(i));
        }
        for i in 0..8 {
            self.set(n - 1 - i as usize, 8, bit(i));
        }
        for i in 8..15 {
            self.set(8, n - 15 + i as usize, bit(i));
        }
        self.set(8, n - 8, true);
    }

    /// Version information, versions 7 and up (7.10, Figure 27): two 6 × 3 blocks.
    fn draw_version(&mut self) {
        if self.version < 7 {
            return;
        }
        let bits = version_bits(self.version);
        let n = self.size;
        for i in 0..18 {
            let dark = bits >> i & 1 == 1;
            let (a, b) = (n - 11 + i % 3, i / 3);
            self.set(a, b, dark);
            self.set(b, a, dark);
        }
    }

    /// The codewords into the modules that are not function modules (7.7.3): two-module-wide
    /// columns from the right, upwards then downwards, skipping the vertical timing pattern.
    fn place(&mut self, codewords: &[u8]) {
        let n = self.size;
        let mut i = 0;
        let mut right = n as i32 - 1;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            for vert in 0..n {
                for j in 0..2 {
                    let x = (right - j) as usize;
                    let upward = (right + 1) & 2 == 0;
                    let y = if upward { n - 1 - vert } else { vert };
                    if !self.function[y * n + x] && i < codewords.len() * 8 {
                        self.modules[y * n + x] = codewords[i >> 3] >> (7 - (i & 7)) & 1 == 1;
                        i += 1;
                    }
                }
            }
            right -= 2;
        }
    }

    /// Mask `m` turned over every module that is not a function module (7.8.2, Table 10).
    fn apply_mask(&mut self, m: u8) {
        let n = self.size;
        for y in 0..n {
            for x in 0..n {
                if !self.function[y * n + x] && mask_bit(m, y, x) {
                    self.modules[y * n + x] ^= true;
                }
            }
        }
    }

    /// The penalty score of 7.8.3 (N1 = 3, N2 = 3, N3 = 40, N4 = 10).
    fn penalty(&self) -> u32 {
        let n = self.size;
        let mut score = 0;
        let line = |k: usize, along_rows: bool| -> Vec<bool> { (0..n).map(|t| if along_rows { self.get(t, k) } else { self.get(k, t) }).collect() };
        for k in 0..n {
            for along_rows in [true, false] {
                let l = line(k, along_rows);
                // runs of five or more of one colour
                let mut run = 1;
                for t in 1..=n {
                    if t < n && l[t] == l[t - 1] {
                        run += 1;
                    } else {
                        if run >= 5 {
                            score += 3 + (run - 5) as u32;
                        }
                        run = 1;
                    }
                }
                // 1:1:3:1:1 with four light modules on one side, light beyond the edge
                let at = |t: i32| t >= 0 && (t as usize) < n && l[t as usize];
                for t in -4..n as i32 {
                    let core = [true, false, true, true, true, false, true];
                    if (0..7).all(|i| at(t + i) == core[i as usize]) {
                        let before = (1..=4).all(|i| !at(t - i));
                        let after = (7..11).all(|i| !at(t + i));
                        if before || after {
                            score += 40;
                        }
                    }
                }
            }
        }
        for y in 0..n - 1 {
            for x in 0..n - 1 {
                let c = self.get(x, y);
                if c == self.get(x + 1, y) && c == self.get(x, y + 1) && c == self.get(x + 1, y + 1) {
                    score += 3;
                }
            }
        }
        let dark = self.modules.iter().filter(|&&d| d).count() as i64;
        let total = (n * n) as i64;
        let k = ((dark * 20 - total * 10).abs() + total - 1) / total - 1;
        score + 10 * k.max(0) as u32
    }

    /// An SVG picture: one unit per module, `quiet` modules of light margin (the standard asks for 4).
    pub fn to_svg(&self, quiet: usize) -> String {
        let w = self.size + 2 * quiet;
        let mut path = String::new();
        for y in 0..self.size {
            for x in 0..self.size {
                if self.get(x, y) {
                    path += &format!("M{},{}h1v1h-1z", x + quiet, y + quiet);
                }
            }
        }
        format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {w}\" shape-rendering=\"crispEdges\"><rect width=\"{w}\" height=\"{w}\" fill=\"#fff\"/><path d=\"{path}\" fill=\"#000\"/></svg>")
    }

    /// Pixels (R G B A), one pixel a module, `quiet` light modules round it: its side and its
    /// pixels. A screen draws it at its own size by the nearest pixel, so the edges stay sharp
    /// (lifted from phai-roles' VPN window, 2026-12-15, for กุญแจ SSH ไผ่ too).
    pub fn to_rgba(&self, quiet: usize) -> (usize, Vec<u8>) {
        let side = self.size + 2 * quiet;
        let mut rgba = vec![255u8; side * side * 4];
        for y in 0..self.size {
            for x in 0..self.size {
                if self.get(x, y) {
                    let i = ((y + quiet) * side + x + quiet) * 4;
                    rgba[i..i + 3].fill(0);
                }
            }
        }
        (side, rgba)
    }

    /// Lines for the Linux text console: two rows of modules per line with ▀ ▄ █, light modules
    /// drawn and dark ones left as the console's black, `quiet` light modules around.
    pub fn to_console(&self, quiet: usize) -> Vec<String> {
        let w = self.size + 2 * quiet;
        let light = |x: usize, y: usize| -> bool {
            if x < quiet || y < quiet || x >= quiet + self.size || y >= quiet + self.size {
                true
            } else {
                !self.get(x - quiet, y - quiet)
            }
        };
        let mut lines = Vec::new();
        let mut y = 0;
        while y < w {
            let mut s = String::new();
            for x in 0..w {
                let top = light(x, y);
                let bottom = y + 1 < w && light(x, y + 1);
                s.push(match (top, bottom) {
                    (true, true) => '█',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    (false, false) => ' ',
                });
            }
            lines.push(s);
            y += 2;
        }
        lines
    }
}

/// Table 10: whether mask `m` turns the module at row `i`, column `j`.
pub fn mask_bit(m: u8, i: usize, j: usize) -> bool {
    match m {
        0 => (i + j) % 2 == 0,
        1 => i % 2 == 0,
        2 => j % 3 == 0,
        3 => (i + j) % 3 == 0,
        4 => (i / 2 + j / 3) % 2 == 0,
        5 => (i * j) % 2 + (i * j) % 3 == 0,
        6 => ((i * j) % 2 + (i * j) % 3) % 2 == 0,
        _ => ((i + j) % 2 + (i * j) % 3) % 2 == 0,
    }
}

/// The data codewords of `data` in byte mode for `version` and `level` (7.4): mode 0100, the
/// count, the bytes, up to four 0 bits of terminator, 0 bits to a whole byte, then 0xEC 0x11...
pub fn data_codewords(data: &[u8], version: u8, level: Level) -> Vec<u8> {
    let cap = data_capacity(version, level);
    let mut bits: Vec<bool> = Vec::with_capacity(cap * 8);
    let push = |v: u32, n: u32, bits: &mut Vec<bool>| (0..n).rev().for_each(|i| bits.push(v >> i & 1 == 1));
    push(0b0100, 4, &mut bits);
    push(data.len() as u32, if version < 10 { 8 } else { 16 }, &mut bits);
    for &b in data {
        push(b as u32, 8, &mut bits);
    }
    let term = (cap * 8 - bits.len()).min(4);
    push(0, term as u32, &mut bits);
    while bits.len() % 8 != 0 {
        bits.push(false);
    }
    let mut out: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0u8, |a, &b| a << 1 | b as u8)).collect();
    let mut pad = [0xEC, 0x11].into_iter().cycle();
    while out.len() < cap {
        out.push(pad.next().unwrap_or(0xEC));
    }
    out
}

/// Data and error correction codewords, split into blocks and interleaved (7.6).
pub fn final_codewords(data: &[u8], version: u8, level: Level) -> Vec<u8> {
    let (ec, (b1, d1), (b2, d2)) = self::blocks(version, level);
    let mut blocks: Vec<&[u8]> = Vec::new();
    let mut at = 0;
    for (count, len) in [(b1, d1), (b2, d2)] {
        for _ in 0..count {
            blocks.push(&data[at..at + len]);
            at += len;
        }
    }
    let ecs: Vec<Vec<u8>> = blocks.iter().map(|b| reed_solomon(b, ec)).collect();
    let mut out = Vec::new();
    let longest = blocks.iter().map(|b| b.len()).max().unwrap_or(0);
    for i in 0..longest {
        for b in &blocks {
            if let Some(&c) = b.get(i) {
                out.push(c);
            }
        }
    }
    for i in 0..ec {
        for e in &ecs {
            out.push(e[i]);
        }
    }
    out
}

/// The smallest code at `level` that holds `data`, with the mask of the lowest penalty.
pub fn encode(data: &[u8], level: Level) -> Result<Code, Error> {
    let version = (1..=MAX_VERSION).find(|&v| byte_capacity(v, level) >= data.len()).ok_or(Error::TooLong { bytes: data.len(), most: byte_capacity(MAX_VERSION, level) })?;
    let codewords = final_codewords(&data_codewords(data, version, level), version, level);
    let mut base = Code::blank(version, level);
    base.draw_function_patterns();
    base.place(&codewords);
    let mut best: Option<(u32, Code)> = None;
    for m in 0..8 {
        let mut c = base.clone();
        c.apply_mask(m);
        c.draw_format(format_bits(level, m));
        c.mask = m;
        let p = c.penalty();
        if best.as_ref().map_or(true, |(bp, _)| p < *bp) {
            best = Some((p, c));
        }
    }
    Ok(best.map(|(_, c)| c).unwrap_or(base))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reed_solomon_against_the_standards_example() {
        // ISO/IEC 18004 Annex I: "01234567" as 1-M, its 16 data codewords and 10 EC codewords
        let data = [0b00010000, 0b00100000, 0b00001100, 0b01010110, 0b01100001, 0b10000000, 0b11101100, 0b00010001, 0b11101100, 0b00010001, 0b11101100, 0b00010001, 0b11101100, 0b00010001, 0b11101100, 0b00010001];
        let ec = [0b10100101, 0b00100100, 0b11010100, 0b11000001, 0b11101101, 0b00110110, 0b11000111, 0b10000111, 0b00101100, 0b01010101];
        assert_eq!(reed_solomon(&data, 10), ec);
    }

    #[test]
    fn reed_solomon_hello_world() {
        // "HELLO WORLD" in alphanumeric mode as 1-M, the worked example most decoders are tested with
        let data = [32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17];
        assert_eq!(reed_solomon(&data, 10), [196, 35, 39, 119, 235, 215, 231, 226, 93, 23]);
    }

    #[test]
    fn field_and_generator() {
        assert_eq!(gf::T.exp[8], 0x1D, "α^8 = x^4 + x^3 + x^2 + 1");
        assert_eq!(gf::T.exp[255], 1);
        // Annex A: the generator of degree 7 is x^7 + α^87 x^6 + α^229 x^5 + α^146 x^4 + α^149 x^3 + α^238 x^2 + α^102 x + α^21
        let g: Vec<u8> = generator(7).iter().map(|&c| gf::T.log[c as usize]).collect();
        assert_eq!(g, [87, 229, 146, 149, 238, 102, 21]);
    }

    #[test]
    fn format_and_version_information() {
        // Annex C: every format information value of Table C.1 that this checks by hand
        assert_eq!(format_bits(Level::M, 0), 0b101010000010010);
        assert_eq!(format_bits(Level::L, 0), 0b111011111000100);
        assert_eq!(format_bits(Level::Q, 0), 0b011010101011111);
        assert_eq!(format_bits(Level::H, 0), 0b001011010001001);
        assert_eq!(format_bits(Level::M, 5), 0b100000011001110);
        // Annex D: version 7 is 000111110010010100, version 10 001010010011010011
        assert_eq!(version_bits(7), 0b000111110010010100);
        assert_eq!(version_bits(10), 0b001010010011010011);
    }

    #[test]
    fn table_9_fits_the_symbol() {
        // the codewords of Table 9 fill exactly the modules that are not function modules,
        // leaving the remainder bits of Table 1 (0 for version 1, 7 for 2-6, 0 for 7-13)
        for v in 1..=MAX_VERSION {
            let mut c = Code::blank(v, Level::M);
            c.draw_function_patterns();
            let free = c.function.iter().filter(|&&f| !f).count();
            // Table 1's remainder bits
            let remainder = match v {
                2..=6 => 7,
                14..=20 | 28..=34 => 3,
                21..=27 => 4,
                _ => 0,
            };
            for level in [Level::L, Level::M, Level::Q, Level::H] {
                let (ec, (b1, _), (b2, _)) = blocks(v, level);
                let total = data_capacity(v, level) + ec * (b1 + b2);
                assert_eq!(total * 8 + remainder, free, "version {v} {level:?}");
            }
        }
        // Table 9 as written by hand for versions 1 to 10 (before version 40): the formula gives it back
        let by_hand: [[(u8, (u8, u8), (u8, u8)); 4]; 10] = [
            [(7, (1, 19), (0, 0)), (10, (1, 16), (0, 0)), (13, (1, 13), (0, 0)), (17, (1, 9), (0, 0))],
            [(10, (1, 34), (0, 0)), (16, (1, 28), (0, 0)), (22, (1, 22), (0, 0)), (28, (1, 16), (0, 0))],
            [(15, (1, 55), (0, 0)), (26, (1, 44), (0, 0)), (18, (2, 17), (0, 0)), (22, (2, 13), (0, 0))],
            [(20, (1, 80), (0, 0)), (18, (2, 32), (0, 0)), (26, (2, 24), (0, 0)), (16, (4, 9), (0, 0))],
            [(26, (1, 108), (0, 0)), (24, (2, 43), (0, 0)), (18, (2, 15), (2, 16)), (22, (2, 11), (2, 12))],
            [(18, (2, 68), (0, 0)), (16, (4, 27), (0, 0)), (24, (4, 19), (0, 0)), (28, (4, 15), (0, 0))],
            [(20, (2, 78), (0, 0)), (18, (4, 31), (0, 0)), (18, (2, 14), (4, 15)), (26, (4, 13), (1, 14))],
            [(24, (2, 97), (0, 0)), (22, (2, 38), (2, 39)), (22, (4, 18), (2, 19)), (26, (4, 14), (2, 15))],
            [(30, (2, 116), (0, 0)), (22, (3, 36), (2, 37)), (20, (4, 16), (4, 17)), (24, (4, 12), (4, 13))],
            [(18, (2, 68), (2, 69)), (26, (4, 43), (1, 44)), (24, (6, 19), (2, 20)), (28, (6, 15), (2, 16))],
        ];
        for (v, row) in by_hand.iter().enumerate() {
            for (level, &(ec, (b1, d1), (b2, d2))) in [Level::L, Level::M, Level::Q, Level::H].into_iter().zip(row) {
                let want = (ec as usize, (b1 as usize, d1 as usize), (b2 as usize, d2 as usize));
                let got = blocks(v as u8 + 1, level);
                // a second group of none has no length
                assert_eq!((got.0, got.1, got.2 .0), (want.0, want.1, want.2 .0), "version {} {level:?}", v + 1);
                if want.2 .0 > 0 {
                    assert_eq!(got.2 .1, want.2 .1);
                }
            }
        }
        // Annex E as written by hand for versions 1 to 10, and two from its table beyond
        let by_hand: [&[usize]; 10] = [&[], &[6, 18], &[6, 22], &[6, 26], &[6, 30], &[6, 34], &[6, 22, 38], &[6, 24, 42], &[6, 26, 46], &[6, 28, 50]];
        for (v, a) in by_hand.iter().enumerate() {
            assert_eq!(align(v as u8 + 1), a.to_vec());
        }
        assert_eq!(align(32), [6, 34, 60, 86, 112, 138]);
        assert_eq!(align(40), [6, 30, 58, 86, 114, 142, 170]);
        // the byte capacities of Table 7 (11-H: 140 data codewords, less 20 bits of mode and count)
        for (v, l, m, q, h) in [(11, 321, 251, 177, 137), (20, 858, 666, 482, 382), (40, 2953, 2331, 1663, 1273)] {
            assert_eq!([Level::L, Level::M, Level::Q, Level::H].map(|lv| byte_capacity(v, lv)), [l, m, q, h], "version {v}");
        }
        assert_eq!(byte_capacity(1, Level::M), 14);
        assert_eq!(byte_capacity(10, Level::M), 213);
        assert_eq!(byte_capacity(2, Level::L), 32);
    }

    /// A reader written apart from the writer: format information read and checked by BCH
    /// distance, the mask taken off, the codewords collected, Reed-Solomon checked by syndromes,
    /// blocks put back, byte mode read.
    fn read(c: &Code) -> Vec<u8> {
        let n = c.size;
        let mut bits = 0u32;
        let pick = [(8, 0), (8, 1), (8, 2), (8, 3), (8, 4), (8, 5), (8, 7), (8, 8), (7, 8), (5, 8), (4, 8), (3, 8), (2, 8), (1, 8), (0, 8)];
        for (i, &(x, y)) in pick.iter().enumerate() {
            bits |= (c.get(x, y) as u32) << i;
        }
        let (level, mask) = [Level::L, Level::M, Level::Q, Level::H].iter().flat_map(|&l| (0..8).map(move |m| (l, m))).min_by_key(|&(l, m)| (format_bits(l, m) ^ bits).count_ones()).unwrap();
        assert_eq!(format_bits(level, mask), bits, "format information read back exactly");
        let mut raw = Vec::new();
        let mut col = n as i32 - 1;
        let mut up = true;
        while col > 0 {
            if col == 6 {
                col -= 1;
            }
            for k in 0..n {
                let y = if up { n - 1 - k } else { k };
                for x in [col as usize, col as usize - 1] {
                    if !c.is_function(x, y) {
                        raw.push(c.get(x, y) ^ mask_bit(mask, y, x));
                    }
                }
            }
            up = !up;
            col -= 2;
        }
        let words: Vec<u8> = raw.chunks_exact(8).map(|b| b.iter().fold(0u8, |a, &x| a << 1 | x as u8)).collect();
        let (ec, (b1, d1), (b2, d2)) = blocks(c.version, level);
        let lens: Vec<usize> = std::iter::repeat_n(d1, b1).chain(std::iter::repeat_n(d2, b2)).collect();
        let mut blocks: Vec<Vec<u8>> = vec![Vec::new(); lens.len()];
        let mut it = words.iter();
        for i in 0..*lens.iter().max().unwrap() {
            for (b, &len) in blocks.iter_mut().zip(&lens) {
                if i < len {
                    b.push(*it.next().unwrap());
                }
            }
        }
        for _ in 0..ec {
            for b in blocks.iter_mut() {
                b.push(*it.next().unwrap());
            }
        }
        // every syndrome S_i = block(α^i) is zero for a codeword without errors
        for b in &blocks {
            for i in 0..ec {
                let s = b.iter().fold(0u8, |acc, &w| gf::mul(acc, gf::T.exp[i]) ^ w);
                assert_eq!(s, 0, "syndrome {i}");
            }
        }
        let data: Vec<u8> = blocks.iter().zip(&lens).flat_map(|(b, &l)| b[..l].to_vec()).collect();
        let bit = |i: usize| data[i / 8] >> (7 - i % 8) & 1;
        let num = |from: usize, n: usize| (from..from + n).fold(0usize, |a, i| a << 1 | bit(i) as usize);
        assert_eq!(num(0, 4), 0b0100, "byte mode");
        let cb = if c.version < 10 { 8 } else { 16 };
        let len = num(4, cb);
        (0..len).map(|k| num(4 + cb + 8 * k, 8) as u8).collect()
    }

    #[test]
    fn written_codes_read_back() {
        for (text, level) in [
            ("http://192.168.56.101/phai/", Level::M),
            ("http://phai.local/phai/install", Level::M),
            ("a", Level::H),
            ("ไผ่ Phai Server 0.1.0 – ติดตั้งจากมือถือ", Level::Q),
            (&"x".repeat(213)[..], Level::M),
            (&"y".repeat(154)[..], Level::L),
            // beyond version 10: a VPN device's file (about 350 bytes), and the largest of all
            (&"[Interface]\nPrivateKey = x\n".repeat(14)[..], Level::L),
            (&"z".repeat(1000)[..], Level::Q),
            (&"w".repeat(2331)[..], Level::M),
        ] {
            let c = encode(text.as_bytes(), level).unwrap();
            assert_eq!(read(&c), text.as_bytes(), "{text:?} as version {} {:?} mask {}", c.version, level, c.mask);
        }
    }

    #[test]
    fn versions_are_the_smallest_that_fit() {
        assert_eq!(encode(&[b'a'; 14], Level::M).unwrap().version, 1);
        assert_eq!(encode(&[b'a'; 15], Level::M).unwrap().version, 2);
        let c = encode(b"http://192.168.56.101/phai/", Level::M).unwrap();
        assert_eq!((c.version, c.size), (3, 29), "27 bytes: version 2-M holds 26");
        assert_eq!(encode(&[0; 214], Level::M).unwrap().version, 11);
        assert_eq!(encode(&[0; 2332], Level::M), Err(Error::TooLong { bytes: 2332, most: 2331 }));
    }

    #[test]
    fn finder_patterns_and_timing() {
        let c = encode(b"phai", Level::M).unwrap();
        let row: String = (0..9).map(|x| if c.get(x, 0) { '#' } else { '.' }).collect();
        assert_eq!(&row[..8], "#######.");
        let mid: String = (0..7).map(|x| if c.get(x, 2) { '#' } else { '.' }).collect();
        assert_eq!(mid, "#.###.#");
        let timing: String = (8..c.size - 8).map(|x| if c.get(x, 6) { '#' } else { '.' }).collect();
        assert_eq!(timing, "#.#.#");
        assert!(c.get(8, c.size - 8), "the dark module");
    }

    #[test]
    fn drawings() {
        let c = encode(b"phai", Level::M).unwrap();
        let svg = c.to_svg(4);
        assert!(svg.starts_with("<svg") && svg.contains("viewBox=\"0 0 29 29\""));
        let lines = c.to_console(2);
        assert_eq!(lines.len(), 13, "21 + 4 modules, two rows a line");
        assert!(lines.iter().all(|l| l.chars().count() == 25));
        assert!(lines[0].chars().all(|ch| ch == '█'), "the quiet zone is light");
    }
}
