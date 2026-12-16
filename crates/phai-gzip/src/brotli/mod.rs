//! Brotli (RFC 7932), the decoder, streaming: [`BrotliReader`] reads a Brotli stream from any
//! `Read` and is a `Read` itself. Every part of the format: the window size (9.1), meta-blocks
//! compressed, uncompressed and of metadata (9.2), simple and complex prefix codes (3.4, 3.5), block
//! types and counts for literals, commands and distances (6), context modes and context maps with
//! run lengths and move-to-front (7), the distance ring and its short codes (4), and the static
//! dictionary of RFC 7932 Appendix A with its 121 transforms (8, Appendix B).
//!
//! Memory: the window (`window.rs`: at most the stream's window plus as much again, 32 MiB for the
//! largest, grown only as output comes), the 64 KiB input buffer, and one meta-block's prefix codes.
//! Broken data is an `Error`, never a panic; a limit given by the caller stops a bomb.

use super::huffman::Huffman;
use super::inflate::Input;
use super::window::{copy_match, Window};
use super::zlib::to_io;
use super::Error;
use std::io::{self, Read};

/// RFC 7932 Appendix A: 122,784 bytes; its SHA-256 is checked by the tests.
pub(crate) static DICTIONARY: &[u8; 122_784] = include_bytes!("dictionary.bin");

/// Appendix A: log2 of how many words there are of each length (4 to 24).
const NDBITS: [u8; 25] = [0, 0, 0, 0, 10, 10, 11, 11, 10, 10, 10, 10, 10, 9, 9, 8, 7, 7, 8, 7, 7, 6, 6, 5, 5];

const fn dict_offsets() -> [u32; 26] {
    let mut o = [0u32; 26];
    let mut l = 4;
    while l < 25 {
        o[l + 1] = o[l] + (l as u32) * (1 << NDBITS[l]);
        l += 1;
    }
    o
}
/// Where the words of each length start in the dictionary; `[25]` is its size.
pub(crate) const DOFFSET: [u32; 26] = dict_offsets();

#[derive(Clone, Copy)]
enum Kind {
    Id,
    OmitLast(u8),
    OmitFirst(u8),
    UpperFirst,
    UpperAll,
}
const ID: Kind = Kind::Id;
const UF: Kind = Kind::UpperFirst;
const UA: Kind = Kind::UpperAll;
const OL1: Kind = Kind::OmitLast(1);
const OL2: Kind = Kind::OmitLast(2);
const OL3: Kind = Kind::OmitLast(3);
const OL4: Kind = Kind::OmitLast(4);
const OL5: Kind = Kind::OmitLast(5);
const OL6: Kind = Kind::OmitLast(6);
const OL7: Kind = Kind::OmitLast(7);
const OL8: Kind = Kind::OmitLast(8);
const OL9: Kind = Kind::OmitLast(9);
const OF1: Kind = Kind::OmitFirst(1);
const OF2: Kind = Kind::OmitFirst(2);
const OF3: Kind = Kind::OmitFirst(3);
const OF4: Kind = Kind::OmitFirst(4);
const OF5: Kind = Kind::OmitFirst(5);
const OF6: Kind = Kind::OmitFirst(6);
const OF7: Kind = Kind::OmitFirst(7);
const OF9: Kind = Kind::OmitFirst(9);

/// Appendix B: the 121 word transforms (prefix, transform, suffix).
static TRANSFORMS: [(&[u8], Kind, &[u8]); 121] = [
    (b"", ID, b""), // 0
    (b"", ID, b" "), // 1
    (b" ", ID, b" "), // 2
    (b"", OF1, b""), // 3
    (b"", UF, b" "), // 4
    (b"", ID, b" the "), // 5
    (b" ", ID, b""), // 6
    (b"s ", ID, b" "), // 7
    (b"", ID, b" of "), // 8
    (b"", UF, b""), // 9
    (b"", ID, b" and "), // 10
    (b"", OF2, b""), // 11
    (b"", OL1, b""), // 12
    (b", ", ID, b" "), // 13
    (b"", ID, b", "), // 14
    (b" ", UF, b" "), // 15
    (b"", ID, b" in "), // 16
    (b"", ID, b" to "), // 17
    (b"e ", ID, b" "), // 18
    (b"", ID, b"\""), // 19
    (b"", ID, b"."), // 20
    (b"", ID, b"\">"), // 21
    (b"", ID, b"\n"), // 22
    (b"", OL3, b""), // 23
    (b"", ID, b"]"), // 24
    (b"", ID, b" for "), // 25
    (b"", OF3, b""), // 26
    (b"", OL2, b""), // 27
    (b"", ID, b" a "), // 28
    (b"", ID, b" that "), // 29
    (b" ", UF, b""), // 30
    (b"", ID, b". "), // 31
    (b".", ID, b""), // 32
    (b" ", ID, b", "), // 33
    (b"", OF4, b""), // 34
    (b"", ID, b" with "), // 35
    (b"", ID, b"'"), // 36
    (b"", ID, b" from "), // 37
    (b"", ID, b" by "), // 38
    (b"", OF5, b""), // 39
    (b"", OF6, b""), // 40
    (b" the ", ID, b""), // 41
    (b"", OL4, b""), // 42
    (b"", ID, b". The "), // 43
    (b"", UA, b""), // 44
    (b"", ID, b" on "), // 45
    (b"", ID, b" as "), // 46
    (b"", ID, b" is "), // 47
    (b"", OL7, b""), // 48
    (b"", OL1, b"ing "), // 49
    (b"", ID, b"\n\t"), // 50
    (b"", ID, b":"), // 51
    (b" ", ID, b". "), // 52
    (b"", ID, b"ed "), // 53
    (b"", OF9, b""), // 54
    (b"", OF7, b""), // 55
    (b"", OL6, b""), // 56
    (b"", ID, b"("), // 57
    (b"", UF, b", "), // 58
    (b"", OL8, b""), // 59
    (b"", ID, b" at "), // 60
    (b"", ID, b"ly "), // 61
    (b" the ", ID, b" of "), // 62
    (b"", OL5, b""), // 63
    (b"", OL9, b""), // 64
    (b" ", UF, b", "), // 65
    (b"", UF, b"\""), // 66
    (b".", ID, b"("), // 67
    (b"", UA, b" "), // 68
    (b"", UF, b"\">"), // 69
    (b"", ID, b"=\""), // 70
    (b" ", ID, b"."), // 71
    (b".com/", ID, b""), // 72
    (b" the ", ID, b" of the "), // 73
    (b"", UF, b"'"), // 74
    (b"", ID, b". This "), // 75
    (b"", ID, b","), // 76
    (b".", ID, b" "), // 77
    (b"", UF, b"("), // 78
    (b"", UF, b"."), // 79
    (b"", ID, b" not "), // 80
    (b" ", ID, b"=\""), // 81
    (b"", ID, b"er "), // 82
    (b" ", UA, b" "), // 83
    (b"", ID, b"al "), // 84
    (b" ", UA, b""), // 85
    (b"", ID, b"='"), // 86
    (b"", UA, b"\""), // 87
    (b"", UF, b". "), // 88
    (b" ", ID, b"("), // 89
    (b"", ID, b"ful "), // 90
    (b" ", UF, b". "), // 91
    (b"", ID, b"ive "), // 92
    (b"", ID, b"less "), // 93
    (b"", UA, b"'"), // 94
    (b"", ID, b"est "), // 95
    (b" ", UF, b"."), // 96
    (b"", UA, b"\">"), // 97
    (b" ", ID, b"='"), // 98
    (b"", UF, b","), // 99
    (b"", ID, b"ize "), // 100
    (b"", UA, b"."), // 101
    (b"\xc2\xa0", ID, b""), // 102
    (b" ", ID, b","), // 103
    (b"", UF, b"=\""), // 104
    (b"", UA, b"=\""), // 105
    (b"", ID, b"ous "), // 106
    (b"", UA, b", "), // 107
    (b"", UF, b"='"), // 108
    (b" ", UF, b","), // 109
    (b" ", UA, b"=\""), // 110
    (b" ", UA, b", "), // 111
    (b"", UA, b","), // 112
    (b"", UA, b"("), // 113
    (b"", UA, b". "), // 114
    (b" ", UA, b"."), // 115
    (b"", UA, b"='"), // 116
    (b" ", UA, b". "), // 117
    (b" ", UF, b"=\""), // 118
    (b" ", UA, b"='"), // 119
    (b" ", UF, b"='"), // 120
];

/// The longest a transformed word can be, with room to spare: the longest prefix and suffix
/// around 24 bytes.
const WORD_MAX: usize = 64;

/// 7.1: the context of a literal from the two bytes before it, for each context mode.
const fn luts() -> [[u8; 256]; 3] {
    let mut t = [[0u8; 256]; 3];
    // Lut0: what p1 says, in UTF-8 text
    let row2: [u8; 16] = [8, 12, 16, 12, 12, 20, 12, 16, 24, 28, 12, 12, 32, 12, 36, 12];
    let row3: [u8; 16] = [44, 44, 44, 44, 44, 44, 44, 44, 44, 44, 32, 32, 24, 40, 28, 12];
    let row4: [u8; 16] = [12, 48, 52, 52, 52, 48, 52, 52, 52, 48, 52, 52, 52, 52, 52, 48];
    let row5: [u8; 16] = [52, 52, 52, 52, 52, 48, 52, 52, 52, 52, 52, 24, 12, 28, 12, 12];
    let row6: [u8; 16] = [12, 56, 60, 60, 60, 56, 60, 60, 60, 56, 60, 60, 60, 60, 60, 56];
    let row7: [u8; 16] = [60, 60, 60, 60, 60, 56, 60, 60, 60, 60, 60, 24, 12, 28, 12, 0];
    let mut i = 0;
    while i < 256 {
        t[0][i] = match i {
            9 | 10 | 13 => 4,
            0..=31 => 0,
            32..=47 => row2[i - 32],
            48..=63 => row3[i - 48],
            64..=79 => row4[i - 64],
            80..=95 => row5[i - 80],
            96..=111 => row6[i - 96],
            112..=127 => row7[i - 112],
            128..=191 => (i & 1) as u8,
            _ => 2 + (i & 1) as u8,
        };
        // Lut1: what p2 says
        t[1][i] = match i {
            0..=32 => 0,
            33..=47 => 1,
            48..=57 => 2,
            58..=64 => 1,
            65..=90 => 2,
            91..=96 => 1,
            97..=122 => 3,
            123..=126 => 1,
            // a continuation byte, or the lead byte of two bytes: the next is ASCII or a lead byte
            127..=207 => 0,
            // the lead byte of three or four bytes: the next is a continuation byte
            _ => 2,
        };
        // Lut2: the signed mode's classes
        t[2][i] = match i {
            0 => 0,
            1..=15 => 1,
            16..=63 => 2,
            64..=127 => 3,
            128..=191 => 4,
            192..=239 => 5,
            240..=254 => 6,
            _ => 7,
        };
        i += 1;
    }
    t
}
static LUT: [[u8; 256]; 3] = luts();

#[inline]
fn context(mode: u8, p1: u8, p2: u8) -> usize {
    (match mode {
        0 => p1 & 0x3f,
        1 => p1 >> 2,
        2 => LUT[0][p1 as usize] | LUT[1][p2 as usize],
        _ => LUT[2][p1 as usize] << 3 | LUT[2][p2 as usize],
    }) as usize
}

// 5: insert and copy lengths
const INS_BASE: [u32; 24] = [0, 1, 2, 3, 4, 5, 6, 8, 10, 14, 18, 26, 34, 50, 66, 98, 130, 194, 322, 578, 1090, 2114, 6210, 22594];
const INS_EXTRA: [u8; 24] = [0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 12, 14, 24];
const COPY_BASE: [u32; 24] = [2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 14, 18, 22, 30, 38, 54, 70, 102, 134, 198, 326, 582, 1094, 2118];
const COPY_EXTRA: [u8; 24] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 7, 8, 9, 10, 24];
/// For each 64 command codes: (first insert code, first copy code).
const CMD_GROUP: [(u8, u8); 11] = [(0, 0), (0, 8), (0, 0), (0, 8), (8, 0), (8, 8), (0, 16), (16, 0), (8, 16), (16, 8), (16, 16)];

// 6: block counts
const BLOCK_BASE: [u32; 26] = [1, 5, 9, 13, 17, 25, 33, 41, 49, 65, 81, 97, 113, 145, 177, 209, 241, 305, 369, 497, 753, 1265, 2289, 4337, 8433, 16625];
const BLOCK_EXTRA: [u8; 26] = [2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 7, 8, 9, 10, 11, 12, 13, 24];

// 4: the short distance codes (which of the last distances, and what is added to it)
const SHORT_RING: [usize; 16] = [0, 1, 2, 3, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1];
const SHORT_ADD: [i64; 16] = [0, 0, 0, 0, -1, 1, -2, 2, -3, 3, -1, 1, -2, 2, -3, 3];

/// 3.5: the order the code length code lengths come in.
const CL_ORDER: [usize; 18] = [1, 2, 3, 4, 0, 5, 17, 6, 16, 7, 8, 9, 10, 11, 12, 13, 14, 15];
/// 3.5: the fixed code of the code length code lengths, by the next 4 bits: (length of the code
/// length code, bits it takes). Its canonical codes are 0:00 3:01 4:10 2:110 1:1110 5:1111.
const CL_FIXED: [(u8, u8); 16] = [(0, 2), (4, 2), (3, 2), (2, 3), (0, 2), (4, 2), (3, 2), (1, 4), (0, 2), (4, 2), (3, 2), (2, 3), (0, 2), (4, 2), (3, 2), (5, 4)];

fn bad<T>(why: &'static str) -> Result<T, Error> {
    Err(Error::Bad(why))
}

/// One symbol of `h` from the input.
#[inline]
fn sym<R: Read>(inp: &mut Input<R>, h: &Huffman) -> Result<u32, Error> {
    if inp.nbits < 15 {
        inp.refill();
    }
    let (s, l) = h.decode(inp.bitbuf)?;
    inp.consume(l)?;
    Ok(s as u32)
}

/// 9.2: a number 0 to 255 in one to 11 bits.
fn var_u8<R: Read>(inp: &mut Input<R>) -> Result<u32, Error> {
    if inp.get(1)? == 0 {
        return Ok(0);
    }
    let n = inp.get(3)?;
    if n == 0 {
        return Ok(1);
    }
    Ok((1 << n) + inp.get(n)?)
}

/// A prefix code over `alphabet` symbols (3.4 simple, 3.5 complex).
fn prefix_code<R: Read>(inp: &mut Input<R>, alphabet: usize) -> Result<Huffman, Error> {
    let hskip = inp.get(2)? as usize;
    if hskip == 1 {
        let nsym = inp.get(2)? as usize + 1;
        let abits = usize::BITS - (alphabet - 1).leading_zeros();
        let mut s = [0u16; 4];
        for i in 0..nsym {
            let v = inp.get(abits)? as usize;
            if v >= alphabet {
                return bad("a simple code's symbol outside its alphabet");
            }
            if s[..i].contains(&(v as u16)) {
                return bad("a simple code's symbol twice");
            }
            s[i] = v as u16;
        }
        if nsym == 1 {
            return Ok(Huffman::single(s[0]));
        }
        let lens: &[u8] = match nsym {
            2 => &[1, 1],
            3 => &[1, 2, 2],
            _ => {
                if inp.get(1)? == 0 {
                    &[2, 2, 2, 2]
                } else {
                    &[1, 2, 3, 3]
                }
            }
        };
        let mut lengths = vec![0u8; alphabet];
        for i in 0..nsym {
            lengths[s[i] as usize] = lens[i];
        }
        return Huffman::build(&lengths);
    }
    // the code length code
    let mut cl = [0u8; 18];
    let mut space = 32i32;
    let mut num = 0;
    for &idx in &CL_ORDER[hskip..] {
        if inp.nbits < 4 {
            inp.refill();
        }
        let (v, l) = CL_FIXED[(inp.bitbuf & 15) as usize];
        inp.consume(l as u32)?;
        cl[idx] = v;
        if v != 0 {
            space -= 32 >> v;
            num += 1;
            if space <= 0 {
                break;
            }
        }
    }
    if !(num == 1 || space == 0) {
        return bad("a code length code that is not complete");
    }
    let clh = if num == 1 { Huffman::single(cl.iter().position(|&x| x != 0).unwrap_or(0) as u16) } else { Huffman::build(&cl)? };
    // the code lengths of the alphabet
    let mut lengths = vec![0u8; alphabet];
    let mut n = 0usize;
    let mut prev = 8u8;
    let mut repeat = 0usize;
    let mut repeat_len = 0u8;
    let mut space = 32768i32;
    while n < alphabet && space > 0 {
        let c = sym(inp, &clh)? as u8;
        if c < 16 {
            repeat = 0;
            lengths[n] = c;
            n += 1;
            if c != 0 {
                prev = c;
                space -= 32768 >> c;
            }
        } else {
            let (extra, new_len) = if c == 16 { (2, prev) } else { (3, 0) };
            if repeat_len != new_len {
                repeat = 0;
                repeat_len = new_len;
            }
            let old = repeat;
            if repeat > 0 {
                repeat = (repeat - 2) << extra;
            }
            repeat += inp.get(extra)? as usize + 3;
            let delta = repeat - old;
            if n + delta > alphabet {
                return bad("code lengths run past their alphabet");
            }
            lengths[n..n + delta].fill(repeat_len);
            n += delta;
            if repeat_len != 0 {
                space -= (delta as i32) * (32768 >> repeat_len);
            }
        }
    }
    if space != 0 {
        return bad("a prefix code that is not complete");
    }
    Huffman::build(&lengths)
}

/// 7.3: a context map of `size` entries over `ntrees` prefix codes.
fn context_map<R: Read>(inp: &mut Input<R>, size: usize, ntrees: usize) -> Result<Vec<u8>, Error> {
    let mut map = vec![0u8; size];
    if ntrees < 2 {
        return Ok(map);
    }
    let rlemax = if inp.get(1)? == 1 { inp.get(4)? as usize + 1 } else { 0 };
    let h = prefix_code(inp, ntrees + rlemax)?;
    let mut i = 0;
    while i < size {
        let code = sym(inp, &h)? as usize;
        if code == 0 {
            map[i] = 0;
            i += 1;
        } else if code <= rlemax {
            let run = (1usize << code) + inp.get(code as u32)? as usize;
            if i + run > size {
                return bad("a context map's run of zeros runs past it");
            }
            i += run; // already zero
        } else {
            if code - rlemax >= ntrees {
                return bad("a context map entry past its codes");
            }
            map[i] = (code - rlemax) as u8;
            i += 1;
        }
    }
    if inp.get(1)? == 1 {
        // the inverse move-to-front transform (the first ntrees places always hold 0..ntrees, so
        // the values stay below ntrees)
        let mut mtf: [u8; 256] = std::array::from_fn(|i| i as u8);
        for v in map.iter_mut() {
            let idx = *v as usize;
            let value = mtf[idx];
            *v = value;
            mtf.copy_within(0..idx, 1);
            mtf[0] = value;
        }
    }
    Ok(map)
}

/// The block types of one category (6): how many, the codes to switch, and where it stands.
struct Blocks {
    ntypes: u32,
    types: Option<Huffman>,
    counts: Option<Huffman>,
    cur: u32,
    prev: u32,
    left: u32,
}

fn block_count<R: Read>(inp: &mut Input<R>, h: &Huffman) -> Result<u32, Error> {
    let c = sym(inp, h)? as usize;
    Ok(BLOCK_BASE[c] + inp.get(BLOCK_EXTRA[c] as u32)?)
}

impl Blocks {
    fn read<R: Read>(inp: &mut Input<R>) -> Result<Blocks, Error> {
        let ntypes = var_u8(inp)? + 1;
        if ntypes < 2 {
            return Ok(Blocks { ntypes, types: None, counts: None, cur: 0, prev: 1, left: u32::MAX });
        }
        let types = prefix_code(inp, ntypes as usize + 2)?;
        let counts = prefix_code(inp, 26)?;
        let left = block_count(inp, &counts)?;
        Ok(Blocks { ntypes, types: Some(types), counts: Some(counts), cur: 0, prev: 1, left })
    }

    /// One more symbol of this category: switches block when the count is used up.
    #[inline]
    fn next<R: Read>(&mut self, inp: &mut Input<R>) -> Result<(), Error> {
        if self.left == 0 {
            let (Some(types), Some(counts)) = (self.types.as_ref(), self.counts.as_ref()) else { return bad("a block count with no block types") };
            let t = match sym(inp, types)? {
                0 => self.prev,
                1 => (self.cur + 1) % self.ntypes,
                n => n - 2,
            };
            self.prev = self.cur;
            self.cur = t;
            self.left = block_count(inp, counts)?;
        }
        self.left -= 1;
        Ok(())
    }
}

/// What one compressed meta-block says before its commands (9.2).
struct Meta {
    lit: Blocks,
    cmd: Blocks,
    dist: Blocks,
    npostfix: u32,
    ndirect: u32,
    modes: Vec<u8>,
    lit_map: Vec<u8>,
    dist_map: Vec<u8>,
    lit_codes: Vec<Huffman>,
    cmd_codes: Vec<Huffman>,
    dist_codes: Vec<Huffman>,
}

impl Meta {
    fn read<R: Read>(inp: &mut Input<R>) -> Result<Meta, Error> {
        let lit = Blocks::read(inp)?;
        let cmd = Blocks::read(inp)?;
        let dist = Blocks::read(inp)?;
        let npostfix = inp.get(2)?;
        let ndirect = inp.get(4)? << npostfix;
        let mut modes = vec![0u8; lit.ntypes as usize];
        for m in modes.iter_mut() {
            *m = inp.get(2)? as u8;
        }
        let ntrees_l = var_u8(inp)? as usize + 1;
        let lit_map = context_map(inp, 64 * lit.ntypes as usize, ntrees_l)?;
        let ntrees_d = var_u8(inp)? as usize + 1;
        let dist_map = context_map(inp, 4 * dist.ntypes as usize, ntrees_d)?;
        let mut lit_codes = Vec::with_capacity(ntrees_l);
        for _ in 0..ntrees_l {
            lit_codes.push(prefix_code(inp, 256)?);
        }
        let mut cmd_codes = Vec::with_capacity(cmd.ntypes as usize);
        for _ in 0..cmd.ntypes {
            cmd_codes.push(prefix_code(inp, 704)?);
        }
        let dist_alphabet = 16 + ndirect as usize + (48 << npostfix);
        let mut dist_codes = Vec::with_capacity(ntrees_d);
        for _ in 0..ntrees_d {
            dist_codes.push(prefix_code(inp, dist_alphabet)?);
        }
        Ok(Meta { lit, cmd, dist, npostfix, ndirect, modes, lit_map, dist_map, lit_codes, cmd_codes, dist_codes })
    }
}

#[derive(Clone, Copy)]
enum Step {
    Command,
    Insert { left: u32, copy: u32, implicit: bool },
    Copy { left: u32, distance: usize },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum St {
    Stream,
    Header,
    Uncompressed(u32),
    Compressed,
    Done,
}

/// Brotli as a `Read`: the data of the stream in `src`.
pub struct BrotliReader<R> {
    inp: Input<R>,
    win: Window,
    limit: u64,
    st: St,
    /// The largest distance back (9.1: 2^WBITS - 16).
    window: usize,
    last: bool,
    meta_left: u32,
    meta: Option<Box<Meta>>,
    step: Step,
    /// The last four distances, the latest first (4).
    ring: [u32; 4],
    failed: Option<Error>,
}

/// Room asked for at a time.
const ROOM: usize = 1 << 16;

impl<R: Read> BrotliReader<R> {
    pub fn new(src: R) -> BrotliReader<R> {
        BrotliReader::with_limit(src, u64::MAX)
    }

    /// As `new`, but more than `limit` bytes of output is `Error::TooBig`.
    pub fn with_limit(src: R, limit: u64) -> BrotliReader<R> {
        BrotliReader { inp: Input::new(src), win: Window::new(), limit, st: St::Stream, window: 0, last: false, meta_left: 0, meta: None, step: Step::Command, ring: [4, 11, 15, 16], failed: None }
    }

    /// True when the last meta-block has been read and everything handed out.
    pub fn is_done(&self) -> bool {
        self.st == St::Done && self.win.pos == self.win.len
    }

    pub fn total_out(&self) -> u64 {
        self.win.total()
    }

    /// How many bytes of the source the stream used (after its end: exactly its length).
    pub fn bytes_used(&self) -> u64 {
        self.inp.fed() - self.inp.unused()
    }

    /// The end of what may be written now: the buffer's end, or sooner where the limit is; and
    /// whether it is the limit.
    fn end(win: &Window, limit: u64) -> (usize, bool) {
        let room = win.buf.len() - win.len;
        let allowed = limit.saturating_sub(win.total());
        if allowed < room as u64 {
            (win.len + allowed as usize, true)
        } else {
            (win.buf.len(), false)
        }
    }

    /// Decodes until the buffer is full or the stream is done.
    fn advance(&mut self) -> Result<(), Error> {
        self.win.room(ROOM)?;
        let start = self.win.total();
        loop {
            match self.st {
                St::Done => return Ok(()),
                St::Stream => self.stream_header()?,
                St::Header => self.meta_header()?,
                St::Uncompressed(left) => {
                    let (end, limited) = Self::end(&self.win, self.limit);
                    let n = (left as usize).min(end - self.win.len);
                    if n == 0 {
                        if limited {
                            return Err(Error::TooBig);
                        }
                        return Ok(());
                    }
                    let at = self.win.len;
                    self.inp.bytes(&mut self.win.buf[at..at + n])?;
                    self.win.len += n;
                    self.st = if left as usize == n { self.after_meta()? } else { St::Uncompressed(left - n as u32) };
                }
                St::Compressed => {
                    if !self.commands()? {
                        return Ok(());
                    }
                    self.meta = None;
                    self.st = self.after_meta()?;
                }
            }
            if self.win.total() > start && self.win.len == self.win.buf.len() {
                return Ok(());
            }
        }
    }

    /// 9.1: WBITS.
    fn stream_header(&mut self) -> Result<(), Error> {
        let inp = &mut self.inp;
        let wbits = if inp.get(1)? == 0 {
            16
        } else {
            match inp.get(3)? {
                0 => match inp.get(3)? {
                    0 => 17,
                    1 => return bad("a large-window stream (not RFC 7932)"),
                    n => 8 + n,
                },
                n => 17 + n,
            }
        };
        self.window = (1usize << wbits) - 16;
        self.win.set_keep(self.window, ROOM);
        self.st = St::Header;
        Ok(())
    }

    fn after_meta(&mut self) -> Result<St, Error> {
        if !self.last {
            return Ok(St::Header);
        }
        if !self.inp.align() {
            return bad("the bits after the last meta-block are not zero");
        }
        Ok(St::Done)
    }

    /// 9.2: one meta-block header.
    fn meta_header(&mut self) -> Result<(), Error> {
        self.last = self.inp.get(1)? == 1;
        if self.last && self.inp.get(1)? == 1 {
            self.st = self.after_meta()?;
            return Ok(());
        }
        let inp = &mut self.inp;
        let nibbles = inp.get(2)?;
        if nibbles == 3 {
            if self.last {
                return bad("metadata in the last meta-block");
            }
            if inp.get(1)? != 0 {
                return bad("a reserved bit set");
            }
            let nbytes = inp.get(2)?;
            let mut skip = 0u32;
            for i in 0..nbytes {
                let b = inp.get(8)?;
                if i + 1 == nbytes && nbytes > 1 && b == 0 {
                    return bad("a metadata length with a needless zero byte");
                }
                skip |= b << (8 * i);
            }
            if nbytes > 0 {
                skip += 1;
            }
            if !inp.align() {
                return bad("the padding before metadata is not zero");
            }
            inp.skip(skip as u64)?;
            return Ok(());
        }
        let nibbles = nibbles + 4;
        let mut mlen = 0u32;
        for i in 0..nibbles {
            let n = inp.get(4)?;
            if i + 1 == nibbles && nibbles > 4 && n == 0 {
                return bad("a meta-block length with a needless zero nibble");
            }
            mlen |= n << (4 * i);
        }
        let mlen = mlen + 1;
        if !self.last && inp.get(1)? == 1 {
            if !inp.align() {
                return bad("the padding before an uncompressed meta-block is not zero");
            }
            self.st = St::Uncompressed(mlen);
            return Ok(());
        }
        self.meta = Some(Box::new(Meta::read(inp)?));
        self.meta_left = mlen;
        self.step = Step::Command;
        self.st = St::Compressed;
        Ok(())
    }

    /// The commands of a compressed meta-block (5) until it ends (`true`) or the buffer is full.
    fn commands(&mut self) -> Result<bool, Error> {
        let (end, limited) = Self::end(&self.win, self.limit);
        let Self { inp, win, meta, step, ring, meta_left, window, .. } = self;
        let Some(m) = meta.as_deref_mut() else { return bad("no meta-block") };
        loop {
            match *step {
                Step::Command => {
                    if *meta_left == 0 {
                        return Ok(true);
                    }
                    if win.len + WORD_MAX > win.buf.len() {
                        return Ok(false);
                    }
                    m.cmd.next(inp)?;
                    let code = sym(inp, &m.cmd_codes[m.cmd.cur as usize])? as usize;
                    let (ib, cb) = CMD_GROUP[code >> 6];
                    let ic = ib as usize + ((code >> 3) & 7);
                    let cc = cb as usize + (code & 7);
                    let insert = INS_BASE[ic] + inp.get(INS_EXTRA[ic] as u32)?;
                    let copy = COPY_BASE[cc] + inp.get(COPY_EXTRA[cc] as u32)?;
                    if insert > *meta_left {
                        return bad("an insert past the meta-block's end");
                    }
                    *step = Step::Insert { left: insert, copy, implicit: code < 128 };
                }
                Step::Insert { mut left, copy, implicit } => {
                    let stop = end.min(win.buf.len() - WORD_MAX);
                    while left > 0 {
                        if win.len >= stop {
                            *step = Step::Insert { left, copy, implicit };
                            if limited && win.len >= end {
                                return Err(Error::TooBig);
                            }
                            return Ok(false);
                        }
                        m.lit.next(inp)?;
                        let t = m.lit.cur as usize;
                        let total = win.origin + win.len as u64;
                        let p1 = if total >= 1 { win.buf[win.len - 1] } else { 0 };
                        let p2 = if total >= 2 { win.buf[win.len - 2] } else { 0 };
                        let tree = m.lit_map[64 * t + context(m.modes[t], p1, p2)] as usize;
                        let b = sym(inp, &m.lit_codes[tree])?;
                        win.buf[win.len] = b as u8;
                        win.len += 1;
                        left -= 1;
                        *meta_left -= 1;
                    }
                    if *meta_left == 0 {
                        *step = Step::Command;
                        continue;
                    }
                    // the distance
                    let dcode = if implicit {
                        0
                    } else {
                        m.dist.next(inp)?;
                        let ctx = (copy.min(5) - 2) as usize;
                        let tree = m.dist_map[4 * m.dist.cur as usize + ctx] as usize;
                        sym(inp, &m.dist_codes[tree])?
                    };
                    let distance: u64 = if dcode < 16 {
                        let d = ring[SHORT_RING[dcode as usize]] as i64 + SHORT_ADD[dcode as usize];
                        if d <= 0 {
                            return bad("a distance of zero or less");
                        }
                        d as u64
                    } else if dcode < 16 + m.ndirect {
                        (dcode - 15) as u64
                    } else {
                        let x = dcode - m.ndirect - 16;
                        let nbits = 1 + (x >> (m.npostfix + 1));
                        let hcode = x >> m.npostfix;
                        let lcode = x & ((1 << m.npostfix) - 1);
                        let offset = ((2 + (hcode & 1) as u64) << nbits) - 4;
                        ((offset + inp.get(nbits)? as u64) << m.npostfix) + lcode as u64 + m.ndirect as u64 + 1
                    };
                    let total = win.origin + win.len as u64;
                    let max = (*window as u64).min(total);
                    if distance > max {
                        // a word of the static dictionary (8)
                        let len = copy as usize;
                        if !(4..=24).contains(&len) {
                            return bad("a dictionary word of a length it does not have");
                        }
                        let id = distance - max - 1;
                        let nb = NDBITS[len] as u32;
                        let index = (id & ((1 << nb) - 1)) as usize;
                        let t = (id >> nb) as usize;
                        if t >= TRANSFORMS.len() {
                            return bad("a dictionary word with no such transform");
                        }
                        let off = DOFFSET[len] as usize + index * len;
                        let n = transform(&mut win.buf[win.len..], &DICTIONARY[off..off + len], t);
                        if n as u32 > *meta_left {
                            return bad("a dictionary word past the meta-block's end");
                        }
                        if limited && win.len + n > end {
                            return Err(Error::TooBig);
                        }
                        win.len += n;
                        *meta_left -= n as u32;
                        *step = Step::Command;
                    } else {
                        if dcode != 0 {
                            *ring = [distance as u32, ring[0], ring[1], ring[2]];
                        }
                        if copy > *meta_left {
                            return bad("a copy past the meta-block's end");
                        }
                        *step = Step::Copy { left: copy, distance: distance as usize };
                    }
                }
                Step::Copy { left, distance } => {
                    let n = (left as usize).min(end.saturating_sub(win.len));
                    if n == 0 {
                        if limited {
                            return Err(Error::TooBig);
                        }
                        return Ok(false);
                    }
                    copy_match(&mut win.buf, win.len, distance, n);
                    win.len += n;
                    *meta_left -= n as u32;
                    *step = if left as usize == n { Step::Command } else { Step::Copy { left: left - n as u32, distance } };
                }
            }
        }
    }
}

/// Appendix B: `word` through transform `t`, into the front of `out`; its length.
fn transform(out: &mut [u8], word: &[u8], t: usize) -> usize {
    let (prefix, kind, suffix) = TRANSFORMS[t];
    let mut o = prefix.len();
    out[..o].copy_from_slice(prefix);
    let w = match kind {
        Kind::OmitFirst(k) => word.get(k as usize..).unwrap_or(&[]),
        Kind::OmitLast(k) => &word[..word.len().saturating_sub(k as usize)],
        _ => word,
    };
    let at = o;
    out[o..o + w.len()].copy_from_slice(w);
    o += w.len();
    match kind {
        Kind::UpperFirst => {
            upper(&mut out[at..o], 0);
        }
        Kind::UpperAll => {
            let mut i = 0;
            while i < o - at {
                i += upper(&mut out[at..o], i);
            }
        }
        _ => {}
    }
    out[o..o + suffix.len()].copy_from_slice(suffix);
    o + suffix.len()
}

/// Appendix B's ToUpperCase: the character of `w` at `i` made upper case in its simple way; how
/// many bytes it stepped over.
fn upper(w: &mut [u8], i: usize) -> usize {
    let Some(&c) = w.get(i) else { return 1 };
    if c < 0xc0 {
        if c.is_ascii_lowercase() {
            w[i] ^= 32;
        }
        return 1;
    }
    if c < 0xe0 {
        if let Some(x) = w.get_mut(i + 1) {
            *x ^= 32;
        }
        return 2;
    }
    if let Some(x) = w.get_mut(i + 2) {
        *x ^= 5;
    }
    3
}

impl<R: Read> Read for BrotliReader<R> {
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
            if let Err(e) = self.advance() {
                self.failed = Some(e);
                if let Some(io) = self.inp.io_err.take() {
                    return Err(io);
                }
            }
        }
    }
}

/// The data of a Brotli stream, at most `limit` bytes; bytes after the stream are refused.
pub fn unbrotli(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let mut r = BrotliReader::with_limit(data, limit as u64);
    let out = super::zlib::read_all(&mut r, limit)?;
    if r.bytes_used() != data.len() as u64 {
        return bad("bytes after the end of the stream");
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) fn transform_for_tests(word: &[u8], t: usize) -> Vec<u8> {
    let mut out = [0u8; WORD_MAX];
    let n = transform(&mut out, word, t);
    out[..n].to_vec()
}
