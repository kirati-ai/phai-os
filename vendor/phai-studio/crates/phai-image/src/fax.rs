//! Fax pictures inside TIFF (TIFF 6.0 section 10, ITU-T T.4 and T.6): Modified Huffman runs
//! (TIFF compression 2, rows byte-aligned, no EOL), Group 3 one- and two-dimensional (T.4,
//! compression 3, with EOLs, optionally byte-aligned) and Group 4 (T.6, compression 4). The
//! output is one byte a pixel: 1 for a black pixel, 0 for white (TIFF then reads it by its
//! photometric interpretation, as libtiff does).
//!
//! The code tables are T.4's tables 2 and 3 (terminating and make-up codes) and 4 (2D modes). A
//! broken row ends the picture there: what was read stays, the rest is white.

/// (run, code length, code) for white, then black: terminating codes 0-63, make-up codes 64-1728,
/// and the make-up codes 1792-2560 both colours share.
const WHITE: &[(u16, u8, u16)] = &[
    (0, 8, 0b00110101), (1, 6, 0b000111), (2, 4, 0b0111), (3, 4, 0b1000), (4, 4, 0b1011), (5, 4, 0b1100), (6, 4, 0b1110), (7, 4, 0b1111),
    (8, 5, 0b10011), (9, 5, 0b10100), (10, 5, 0b00111), (11, 5, 0b01000), (12, 6, 0b001000), (13, 6, 0b000011), (14, 6, 0b110100), (15, 6, 0b110101),
    (16, 6, 0b101010), (17, 6, 0b101011), (18, 7, 0b0100111), (19, 7, 0b0001100), (20, 7, 0b0001000), (21, 7, 0b0010111), (22, 7, 0b0000011), (23, 7, 0b0000100),
    (24, 7, 0b0101000), (25, 7, 0b0101011), (26, 7, 0b0010011), (27, 7, 0b0100100), (28, 7, 0b0011000), (29, 8, 0b00000010), (30, 8, 0b00000011), (31, 8, 0b00011010),
    (32, 8, 0b00011011), (33, 8, 0b00010010), (34, 8, 0b00010011), (35, 8, 0b00010100), (36, 8, 0b00010101), (37, 8, 0b00010110), (38, 8, 0b00010111), (39, 8, 0b00101000),
    (40, 8, 0b00101001), (41, 8, 0b00101010), (42, 8, 0b00101011), (43, 8, 0b00101100), (44, 8, 0b00101101), (45, 8, 0b00000100), (46, 8, 0b00000101), (47, 8, 0b00001010),
    (48, 8, 0b00001011), (49, 8, 0b01010010), (50, 8, 0b01010011), (51, 8, 0b01010100), (52, 8, 0b01010101), (53, 8, 0b00100100), (54, 8, 0b00100101), (55, 8, 0b01011000),
    (56, 8, 0b01011001), (57, 8, 0b01011010), (58, 8, 0b01011011), (59, 8, 0b01001010), (60, 8, 0b01001011), (61, 8, 0b00110010), (62, 8, 0b00110011), (63, 8, 0b00110100),
    (64, 5, 0b11011), (128, 5, 0b10010), (192, 6, 0b010111), (256, 7, 0b0110111), (320, 8, 0b00110110), (384, 8, 0b00110111), (448, 8, 0b01100100), (512, 8, 0b01100101),
    (576, 8, 0b01101000), (640, 8, 0b01100111), (704, 9, 0b011001100), (768, 9, 0b011001101), (832, 9, 0b011010010), (896, 9, 0b011010011), (960, 9, 0b011010100), (1024, 9, 0b011010101),
    (1088, 9, 0b011010110), (1152, 9, 0b011010111), (1216, 9, 0b011011000), (1280, 9, 0b011011001), (1344, 9, 0b011011010), (1408, 9, 0b011011011), (1472, 9, 0b010011000), (1536, 9, 0b010011001),
    (1600, 9, 0b010011010), (1664, 6, 0b011000), (1728, 9, 0b010011011),
];

const BLACK: &[(u16, u8, u16)] = &[
    (0, 10, 0b0000110111), (1, 3, 0b010), (2, 2, 0b11), (3, 2, 0b10), (4, 3, 0b011), (5, 4, 0b0011), (6, 4, 0b0010), (7, 5, 0b00011),
    (8, 6, 0b000101), (9, 6, 0b000100), (10, 7, 0b0000100), (11, 7, 0b0000101), (12, 7, 0b0000111), (13, 8, 0b00000100), (14, 8, 0b00000111), (15, 9, 0b000011000),
    (16, 10, 0b0000010111), (17, 10, 0b0000011000), (18, 10, 0b0000001000), (19, 11, 0b00001100111), (20, 11, 0b00001101000), (21, 11, 0b00001101100), (22, 11, 0b00000110111), (23, 11, 0b00000101000),
    (24, 11, 0b00000010111), (25, 11, 0b00000011000), (26, 12, 0b000011001010), (27, 12, 0b000011001011), (28, 12, 0b000011001100), (29, 12, 0b000011001101), (30, 12, 0b000001101000), (31, 12, 0b000001101001),
    (32, 12, 0b000001101010), (33, 12, 0b000001101011), (34, 12, 0b000011010010), (35, 12, 0b000011010011), (36, 12, 0b000011010100), (37, 12, 0b000011010101), (38, 12, 0b000011010110), (39, 12, 0b000011010111),
    (40, 12, 0b000001101100), (41, 12, 0b000001101101), (42, 12, 0b000011011010), (43, 12, 0b000011011011), (44, 12, 0b000001010100), (45, 12, 0b000001010101), (46, 12, 0b000001010110), (47, 12, 0b000001010111),
    (48, 12, 0b000001100100), (49, 12, 0b000001100101), (50, 12, 0b000001010010), (51, 12, 0b000001010011), (52, 12, 0b000000100100), (53, 12, 0b000000110111), (54, 12, 0b000000111000), (55, 12, 0b000000100111),
    (56, 12, 0b000000101000), (57, 12, 0b000001011000), (58, 12, 0b000001011001), (59, 12, 0b000000101011), (60, 12, 0b000000101100), (61, 12, 0b000001011010), (62, 12, 0b000001100110), (63, 12, 0b000001100111),
    (64, 10, 0b0000001111), (128, 12, 0b000011001000), (192, 12, 0b000011001001), (256, 12, 0b000001011011), (320, 12, 0b000000110011), (384, 12, 0b000000110100), (448, 12, 0b000000110101), (512, 13, 0b0000001101100),
    (576, 13, 0b0000001101101), (640, 13, 0b0000001001010), (704, 13, 0b0000001001011), (768, 13, 0b0000001001100), (832, 13, 0b0000001001101), (896, 13, 0b0000001110010), (960, 13, 0b0000001110011), (1024, 13, 0b0000001110100),
    (1088, 13, 0b0000001110101), (1152, 13, 0b0000001110110), (1216, 13, 0b0000001110111), (1280, 13, 0b0000001010010), (1344, 13, 0b0000001010011), (1408, 13, 0b0000001010100), (1472, 13, 0b0000001010101), (1536, 13, 0b0000001011010),
    (1600, 13, 0b0000001011011), (1664, 13, 0b0000001100100), (1728, 13, 0b0000001100101),
];

const BOTH: &[(u16, u8, u16)] = &[
    (1792, 11, 0b00000001000), (1856, 11, 0b00000001100), (1920, 11, 0b00000001101), (1984, 12, 0b000000010010), (2048, 12, 0b000000010011), (2112, 12, 0b000000010100), (2176, 12, 0b000000010101),
    (2240, 12, 0b000000010110), (2304, 12, 0b000000010111), (2368, 12, 0b000000011100), (2432, 12, 0b000000011101), (2496, 12, 0b000000011110), (2560, 12, 0b000000011111),
];

/// A table looked up by the next 13 bits: (run, length) or none.
struct Table(Vec<(u16, u8)>);

impl Table {
    fn new(own: &[(u16, u8, u16)]) -> Table {
        let mut t = vec![(0u16, 0u8); 1 << 13];
        for &(run, len, code) in own.iter().chain(BOTH) {
            let shift = 13 - len as usize;
            let first = (code as usize) << shift;
            for e in &mut t[first..first + (1 << shift)] {
                *e = (run, len);
            }
        }
        Table(t)
    }
}

fn tables() -> &'static (Table, Table) {
    static T: std::sync::OnceLock<(Table, Table)> = std::sync::OnceLock::new();
    T.get_or_init(|| (Table::new(WHITE), Table::new(BLACK)))
}

/// Bits, most significant first (TIFF FillOrder 1; FillOrder 2 is reversed before).
struct Bits<'a> {
    b: &'a [u8],
    at: usize, // in bits
}

impl Bits<'_> {
    /// The next `n` bits (at most 24), zeros past the end.
    fn peek(&self, n: usize) -> u32 {
        let byte = self.at / 8;
        let mut w = 0u32;
        for k in 0..4 {
            w = w << 8 | *self.b.get(byte + k).unwrap_or(&0) as u32;
        }
        (w << (self.at % 8)) >> (32 - n)
    }
    fn skip(&mut self, n: usize) {
        self.at += n;
    }
    fn bit(&mut self) -> u32 {
        let v = self.peek(1);
        self.at += 1;
        v
    }
    fn done(&self) -> bool {
        self.at >= self.b.len() * 8
    }
    fn align(&mut self) {
        self.at = self.at.div_ceil(8) * 8;
    }
    /// Past an EOL (eleven or more 0 bits, then a 1), if one is next; whether it was.
    fn eol(&mut self) -> bool {
        let start = self.at;
        let mut zeros = 0;
        while !self.done() && self.peek(1) == 0 {
            self.at += 1;
            zeros += 1;
        }
        if zeros >= 11 && !self.done() {
            self.at += 1;
            return true;
        }
        self.at = start;
        false
    }
}

/// One run of `black` or white: make-up codes until a terminating one. None when the bits are no code.
fn run(bits: &mut Bits, black: bool) -> Option<usize> {
    let (w, b) = tables();
    let t = if black { b } else { w };
    let mut total = 0usize;
    loop {
        if bits.done() {
            return None;
        }
        let (r, len) = t.0[bits.peek(13) as usize];
        if len == 0 {
            return None;
        }
        bits.skip(len as usize);
        total += r as usize;
        if r < 64 {
            return Some(total);
        }
        if total > 1 << 20 {
            return None;
        }
    }
}

/// How rows are coded.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    /// TIFF compression 2: Modified Huffman, each row starting on a byte, no EOLs.
    Rle,
    /// Group 3 (T.4): `two_d` when T4Options bit 0 is set, `aligned` when EOLs end on a byte (bit 2).
    G3 { two_d: bool, aligned: bool },
    /// Group 4 (T.6).
    G4,
}

/// The changing elements of a row (where its colour flips), from the left; the row starts white.
type Changes = Vec<usize>;

/// One row coded in one dimension: runs white, black, white... to the width.
fn row_1d(bits: &mut Bits, w: usize) -> Option<Changes> {
    let mut ch = Vec::new();
    let (mut x, mut black) = (0usize, false);
    while x < w {
        let r = run(bits, black)?;
        x = (x + r).min(w);
        ch.push(x);
        black = !black;
    }
    Some(ch)
}

/// One row coded against the row above (T.4 4.2, T.6 2.2): pass, horizontal and vertical modes.
fn row_2d(bits: &mut Bits, w: usize, above: &[usize]) -> Option<Changes> {
    let mut ch: Changes = Vec::new();
    let mut a0: isize = -1;
    let mut black = false;
    // b1: the first changing element above, right of a0, of the colour opposite to a0's
    let b1_of = |a0: isize, black: bool| -> (usize, usize) {
        // above's changes alternate white->black (even index) and black->white (odd index);
        // a changing element "of colour opposite a0" starts a run of !colour(a0): white a0 wants
        // an even index (to black), black a0 an odd one
        let mut i = 0;
        while i < above.len() && (above[i] as isize <= a0 || (i % 2 == 1) != black) {
            i += 1;
        }
        let b1 = above.get(i).copied().unwrap_or(w);
        let b2 = above.get(i + 1).copied().unwrap_or(w);
        (b1, b2)
    };
    while (a0 as i64) < w as i64 {
        let (b1, b2) = b1_of(a0, black);
        if bits.done() {
            return None;
        }
        let start = a0.max(0) as usize;
        if bits.peek(1) == 1 {
            bits.skip(1); // V0
            ch.push(b1);
            a0 = b1 as isize;
            black = !black;
        } else if bits.peek(3) == 0b011 || bits.peek(3) == 0b010 {
            let right = bits.peek(3) == 0b011;
            bits.skip(3);
            let a1 = if right { b1 + 1 } else { b1.checked_sub(1)? };
            ch.push(a1.min(w));
            a0 = a1 as isize;
            black = !black;
        } else if bits.peek(3) == 0b001 {
            bits.skip(3); // horizontal: two runs, this colour then the other
            let r1 = run(bits, black)?;
            let r2 = run(bits, !black)?;
            let a1 = (start + r1).min(w);
            let a2 = (a1 + r2).min(w);
            ch.push(a1);
            ch.push(a2);
            a0 = a2 as isize;
        } else if bits.peek(4) == 0b0001 {
            bits.skip(4); // pass: a0 moves under b2, the colour stays
            a0 = b2 as isize;
        } else if bits.peek(6) == 0b000011 || bits.peek(6) == 0b000010 {
            let right = bits.peek(6) == 0b000011;
            bits.skip(6);
            let a1 = if right { b1 + 2 } else { b1.checked_sub(2)? };
            ch.push(a1.min(w));
            a0 = a1 as isize;
            black = !black;
        } else if bits.peek(7) == 0b0000011 || bits.peek(7) == 0b0000010 {
            let right = bits.peek(7) == 0b0000011;
            bits.skip(7);
            let a1 = if right { b1 + 3 } else { b1.checked_sub(3)? };
            ch.push(a1.min(w));
            a0 = a1 as isize;
            black = !black;
        } else {
            return None; // EOL, an extension or broken
        }
        // changes go left to right; one that goes back is broken
        if ch.len() >= 2 && ch[ch.len() - 1] < ch[ch.len() - 2] {
            return None;
        }
        if a0 >= w as isize {
            break;
        }
    }
    Some(ch)
}

/// `h` rows of `w` pixels from `data`, one byte a pixel (1 black, 0 white).
pub(crate) fn decode(data: &[u8], w: usize, h: usize, kind: Kind, out: &mut [u8]) {
    let mut bits = Bits { b: data, at: 0 };
    let mut above: Changes = Vec::new();
    for y in 0..h {
        let row = match kind {
            Kind::Rle => {
                let r = row_1d(&mut bits, w);
                bits.align();
                r
            }
            Kind::G4 => row_2d(&mut bits, w, &above),
            Kind::G3 { two_d, aligned } => {
                // an EOL (byte-aligned when asked) may lead each row
                if aligned {
                    let save = bits.at;
                    // fill bits: zeros until the EOL ends on a byte
                    let mut probe = Bits { b: data, at: bits.at };
                    if probe.eol() && probe.at.is_multiple_of(8) {
                        bits.at = probe.at;
                    } else {
                        bits.at = save;
                        bits.eol();
                    }
                } else {
                    bits.eol();
                }
                if two_d {
                    if bits.bit() == 1 {
                        row_1d(&mut bits, w)
                    } else {
                        row_2d(&mut bits, w, &above)
                    }
                } else {
                    row_1d(&mut bits, w)
                }
            }
        };
        let Some(row) = row else { return };
        let line = &mut out[y * w..(y + 1) * w];
        let mut x = 0usize;
        for (i, &c) in row.iter().enumerate() {
            let c = c.min(w);
            if i % 2 == 1 {
                line[x..c.max(x)].fill(1);
            }
            x = c.max(x);
        }
        above = row;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T.4's tables are prefix codes: no code is the start of another of the same colour.
    #[test]
    fn the_tables_are_prefix_codes() {
        for own in [WHITE, BLACK] {
            let all: Vec<_> = own.iter().chain(BOTH).collect();
            assert_eq!(all.len(), 64 + 27 + 13);
            for (i, a) in all.iter().enumerate() {
                for b in &all[i + 1..] {
                    let n = a.1.min(b.1);
                    assert_ne!(a.2 >> (a.1 - n), b.2 >> (b.1 - n), "{a:?} {b:?}");
                }
            }
        }
    }
}
