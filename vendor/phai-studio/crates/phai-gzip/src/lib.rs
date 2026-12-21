//! Phai's compression, written from the RFCs: DEFLATE (RFC 1951), zlib (RFC 1950), gzip
//! (RFC 1952), Brotli (RFC 7932) and Zstandard (RFC 8878).
//!
//! [`inflate`] and [`InflateReader`] read every DEFLATE block type (stored, fixed and dynamic
//! Huffman codes); [`deflate`], [`deflate_level`] and [`Deflater`] write LZ77 matches in blocks,
//! each stored, with the fixed codes or with codes of its own, whichever is smallest; [`Crc32`] sums
//! in pieces; [`gunzip`] / [`gzip`] add the gzip member around them (header, CRC-32, length), and
//! [`zlib`] / [`unzlib`] the zlib wrapper (Adler-32). Updates (docs/update-format.md) are gzip
//! files; PNG, ZIP (Phai Office) and apk use the same code. [`BrotliEncoder`] and [`brotli_level`]
//! write Brotli (qualities 0-11, the window 2^10 to 2^24). [`PushEncoder`] writes gzip, zlib, raw
//! DEFLATE or Brotli from pieces pushed one by one (a page's `CompressionStream`).
//!
//! The readers are streams: [`GzipReader`], [`ZlibReader`], [`BrotliReader`] and [`ZstdReader`]
//! read from any `Read` (an HTTP body as it arrives, in pieces of any size) and are a `Read`
//! themselves, in fixed memory (the format's window and a buffer), each with a limit on the output
//! the caller gives. [`Coding`] and [`decoder`] pick the reader for HTTP's Content-Encoding.
//! [`PushDecoder`] is the same for a caller that cannot wait for input: it pushes the pieces as they
//! come and pulls what they decode to (a source may say "nothing yet", `WouldBlock`, and every
//! reader takes up again where it was when more comes).
//! Broken input is an [`Error`], never a panic.
//!
//! In place of `miniz_oxide`: `compress_to_vec(data, level)` is [`deflate_level`]`(data, level)`, and
//! `decompress_to_vec_with_limit(packed, max)` is [`inflate`]`(packed, max)` (it also says how many
//! bytes of `packed` it used; more than `max` is [`Error::TooBig`]).

#![forbid(unsafe_code)]

mod brotli;
mod coding;
mod deflate;
mod encode;
mod huffman;
mod inflate;
mod push;
mod window;
mod xxhash;
mod zlib;
mod zstd;

pub use brotli::{brotli_level, unbrotli, BrotliEncoder, BrotliReader};
pub use coding::{decoder, Coding};
pub use deflate::{deflate_level, Deflater};
pub use encode::PushEncoder;
pub use inflate::{inflate, InflateReader};
pub use push::{PushDecoder, Pulled, StreamFormat};
pub use xxhash::{xxh64, Xxh64};
pub use zlib::{adler32, is_zlib_header, unzlib, zlib, zlib_level, Adler32, GzipReader, ZlibReader};
pub use zstd::{unzstd, ZstdReader, DEFAULT_MAX_WINDOW};
#[cfg(test)]
use deflate::{code_lengths, run_lengths, Writer};

/// Deflates `data` at the default level (6): LZ77 matches found with a hash of three bytes and
/// chains in a 32 KiB window, lazy matching; blocks of up to 16384 symbols, each written with codes
/// made for it (3.2.7), the fixed codes (3.2.6) or stored (3.2.4), whichever is smallest. Memory is
/// the window and one block, not the input.
pub fn deflate(data: &[u8]) -> Vec<u8> {
    deflate_level(data, 6)
}

/// Why data could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The data ends inside a block or a member.
    Short,
    /// A block type of 3, a stored length that does not match its complement, a code that is not
    /// in its table, a distance before the start of the output, too many lengths.
    Bad(&'static str),
    /// More than the limit given: a "zip bomb" stops here.
    TooBig,
    /// A check of the data does not match: gzip's CRC-32 or length, zlib's Adler-32,
    /// Zstandard's XXH64.
    Check(&'static str),
}

impl std::error::Error for Error {}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Short => f.write_str("the compressed data ends too soon"),
            Error::Bad(why) => write!(f, "bad compressed data: {why}"),
            Error::TooBig => f.write_str("the data would be larger than allowed"),
            Error::Check(why) => write!(f, "the data's check failed: {why}"),
        }
    }
}

pub(crate) static LEN_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
pub(crate) static LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
pub(crate) static DIST_BASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
pub(crate) static DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

const fn crc_tables() -> [[u32; 256]; 16] {
    let mut t = [[0u32; 256]; 16];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        t[0][n] = c;
        n += 1;
    }
    // table j: the CRC of a byte followed by j zero bytes, so 16 bytes are folded in one step
    n = 0;
    while n < 256 {
        let mut j = 1;
        while j < 16 {
            let p = t[j - 1][n];
            t[j][n] = t[0][(p & 0xff) as usize] ^ (p >> 8);
            j += 1;
        }
        n += 1;
    }
    t
}
static CRC: [[u32; 256]; 16] = crc_tables();

/// CRC-32 of ISO 3309 / ITU-T V.42, as gzip uses it (RFC 1952 8), eight bytes at a time.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut c = Crc32::new();
    c.update(bytes);
    c.value()
}

/// [`crc32`] in pieces: `update` with each piece in turn, `value` at any point is the CRC-32 of
/// everything so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crc32(u32);

impl Default for Crc32 {
    fn default() -> Crc32 {
        Crc32::new()
    }
}

impl Crc32 {
    pub fn new() -> Crc32 {
        Crc32(0xFFFF_FFFF)
    }

    pub fn value(&self) -> u32 {
        !self.0
    }

    pub fn update(&mut self, bytes: &[u8]) {
        self.0 = crc_update(self.0, bytes);
    }
}

fn crc_update(mut c: u32, bytes: &[u8]) -> u32 {
    let (chunks, rest) = bytes.as_chunks::<16>();
    for ch in chunks {
        let w = |i: usize| u32::from_le_bytes([ch[i], ch[i + 1], ch[i + 2], ch[i + 3]]);
        let (a, b, d, e) = (w(0) ^ c, w(4), w(8), w(12));
        let t = |k: usize, v: u32, s: u32| CRC[k][(v >> s & 0xff) as usize];
        c = t(15, a, 0) ^ t(14, a, 8) ^ t(13, a, 16) ^ t(12, a, 24)
            ^ t(11, b, 0) ^ t(10, b, 8) ^ t(9, b, 16) ^ t(8, b, 24)
            ^ t(7, d, 0) ^ t(6, d, 8) ^ t(5, d, 16) ^ t(4, d, 24)
            ^ t(3, e, 0) ^ t(2, e, 8) ^ t(1, e, 16) ^ t(0, e, 24);
    }
    for &b in rest {
        c = CRC[0][((c ^ b as u32) & 0xff) as usize] ^ (c >> 8);
    }
    c
}

/// A gzip file (RFC 1952 2.3): one member, no name, the time 0 so the same data gives the same file.
pub fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3]; // OS 3: Unix
    out.extend(deflate(data));
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// Every member of a gzip file, joined (RFC 1952 2.2), at most `limit` bytes.
pub fn gunzip(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let mut at = 0;
    loop {
        let h = data.get(at..at + 10).ok_or(Error::Short)?;
        if h[0] != 0x1f || h[1] != 0x8b {
            return Err(Error::Bad("not gzip (no 1f 8b)"));
        }
        if h[2] != 8 {
            return Err(Error::Bad("a compression method other than deflate"));
        }
        let flg = h[3];
        if flg & 0xe0 != 0 {
            return Err(Error::Bad("reserved flag bits set"));
        }
        let mut p = at + 10;
        if flg & 4 != 0 {
            let x = data.get(p..p + 2).ok_or(Error::Short)?;
            p += 2 + u16::from_le_bytes([x[0], x[1]]) as usize;
        }
        for flag in [8u8, 16] {
            if flg & flag != 0 {
                while *data.get(p).ok_or(Error::Short)? != 0 {
                    p += 1;
                }
                p += 1;
            }
        }
        if flg & 2 != 0 {
            let x = data.get(p..p + 2).ok_or(Error::Short)?;
            if u16::from_le_bytes([x[0], x[1]]) != (crc32(&data[at..p]) & 0xffff) as u16 {
                return Err(Error::Check("header CRC"));
            }
            p += 2;
        }
        let (body, used) = inflate(data.get(p..).ok_or(Error::Short)?, limit - out.len())?;
        p += used;
        let t = data.get(p..p + 8).ok_or(Error::Short)?;
        if u32::from_le_bytes([t[0], t[1], t[2], t[3]]) != crc32(&body) {
            return Err(Error::Check("CRC-32"));
        }
        if u32::from_le_bytes([t[4], t[5], t[6], t[7]]) != body.len() as u32 {
            return Err(Error::Check("length"));
        }
        out.extend(body);
        at = p + 8;
        // padding after the last member is ignored, as gzip does
        if data.len() < at + 2 || data[at] != 0x1f || data[at + 1] != 0x8b {
            return Ok(out);
        }
    }
}

#[cfg(test)]
mod tests;
