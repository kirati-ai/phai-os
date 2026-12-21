//! PNG, read from its specification (ISO/IEC 15948, W3C PNG Third Edition): the chunks, the zlib
//! stream (RFC 1950 around phai-gzip's DEFLATE), the five filters, Adam7 interlacing, every colour
//! type and bit depth, a palette's transparency (tRNS), and APNG's frames (acTL, fcTL, fdAT; part
//! of PNG since the Third Edition). An APNG whose frames are broken shows its still picture, as
//! browsers do.

use crate::anim::{Blend, Dispose, Patch};
use crate::{Error, Image, Limits};

mod write;
pub use write::{encode, encode_with};

const SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

pub fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(&SIGNATURE)
}

/// Samples per pixel of a colour type.
fn channels(color: u8) -> Result<usize, Error> {
    Ok(match color {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => return Err(Error::Bad("PNG colour type")),
    })
}

/// The Paeth predictor (PNG 9.4), in the form with the fewest steps after `a` is known (each
/// pixel's `a` is the one before it, so these steps are a row's whole time): with t = 3c - (a + b),
/// the larger of a and b when t is at most the smaller, else the smaller when the larger is at
/// most t, else c. The same as PNG 9.4's for every a, b, c (`paeth_is_png_9_4`, all 2^24).
#[inline(always)]
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let t = 3 * c as i16 - (a as i16 + b as i16);
    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
    let t0 = if hi as i16 <= t { lo } else { c };
    if t <= lo as i16 { hi } else { t0 }
}

#[cfg(test)]
#[test]
fn paeth_is_png_9_4() {
    // PNG 9.4 as it is written: p = a + b - c, the nearest of a, b, c to p, ties in that order
    for a in 0..=255u8 {
        for b in 0..=255u8 {
            for c in 0..=255u8 {
                let p = a as i16 + b as i16 - c as i16;
                let (pa, pb, pc) = ((p - a as i16).abs(), (p - b as i16).abs(), (p - c as i16).abs());
                let want = if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c };
                assert_eq!(paeth(a, b, c), want, "{a} {b} {c}");
            }
        }
    }
}

/// Undoes the filters of `h` rows of `stride` bytes (each row led by its filter type), `bpp`
/// bytes a pixel (at least 1).
fn unfilter(data: &[u8], h: usize, stride: usize, bpp: usize) -> Result<Vec<u8>, Error> {
    let mut out = vec![0u8; h * stride];
    unfilter_into(data, h, stride, bpp, &mut out, 0)?;
    Ok(out)
}

/// The rows unfiltered into `out` (`h * stride` bytes after `above` rows), as [`unfilter`]. With
/// `above` 1 the first row of `out` is the row above the first of `data` (rows decoded a batch at a
/// time); with 0 the first row has zeros above it (PNG 9.2).
fn unfilter_into(data: &[u8], h: usize, stride: usize, bpp: usize, out: &mut [u8], above: usize) -> Result<(), Error> {
    let zeros = vec![0u8; if above == 0 { stride } else { 0 }];
    for y in 0..h {
        let at = y * (stride + 1);
        let row = data.get(at + 1..at + 1 + stride).ok_or(Error::Short)?;
        let kind = data[at];
        let (done, rest) = out.split_at_mut((above + y) * stride);
        // the row above, zeros above the picture's first
        let prev = if above + y > 0 { &done[(above + y - 1) * stride..] } else { &zeros[..] };
        let cur = &mut rest[..stride];
        // the filter chosen once a row; the first pixel's bytes have no left neighbour (0)
        let first = bpp.min(stride);
        // Sub, Average and Paeth a pixel at a time, its bytes' left and upper-left neighbours
        // kept in registers (the same arithmetic as the byte loop below)
        if matches!(kind, 1 | 3 | 4) && stride.is_multiple_of(bpp) {
            match bpp {
                1 => by_pixel::<1>(kind, row, prev, cur),
                2 => by_pixel::<2>(kind, row, prev, cur),
                3 => by_pixel::<3>(kind, row, prev, cur),
                4 => by_pixel::<4>(kind, row, prev, cur),
                6 => by_pixel::<6>(kind, row, prev, cur),
                _ => by_pixel::<8>(kind, row, prev, cur),
            }
            continue;
        }
        match kind {
            0 => cur.copy_from_slice(row),
            1 => {
                cur[..first].copy_from_slice(&row[..first]);
                for i in first..stride {
                    cur[i] = row[i].wrapping_add(cur[i - bpp]);
                }
            }
            2 => {
                for ((c, r), p) in cur.iter_mut().zip(row).zip(prev) {
                    *c = r.wrapping_add(*p);
                }
            }
            3 => {
                for i in 0..first {
                    cur[i] = row[i].wrapping_add(prev[i] / 2);
                }
                for i in first..stride {
                    cur[i] = row[i].wrapping_add(((cur[i - bpp] as u16 + prev[i] as u16) / 2) as u8);
                }
            }
            4 => {
                for i in 0..first {
                    cur[i] = row[i].wrapping_add(paeth(0, prev[i], 0));
                }
                for i in first..stride {
                    cur[i] = row[i].wrapping_add(paeth(cur[i - bpp], prev[i], prev[i - bpp]));
                }
            }
            _ => return Err(Error::Bad("PNG filter type")),
        }
    }
    Ok(())
}

/// One row's Sub (1), Average (3) or Paeth (4) filter undone, `B` bytes a pixel (PNG 9.2-9.4): for
/// each byte, `a` the byte a pixel to the left (0 for the first), `b` the byte above, `c` above `a`.
/// One loop for each filter (the filter is the row's, not the byte's), so each is a run of the same
/// arithmetic on a pixel's `B` bytes side by side.
fn by_pixel<const B: usize>(kind: u8, row: &[u8], prev: &[u8], cur: &mut [u8]) {
    let rows = cur.as_chunks_mut::<B>().0.iter_mut().zip(row.as_chunks::<B>().0).zip(prev.as_chunks::<B>().0);
    let mut a = [0u8; B];
    match kind {
        1 => {
            for ((out, r), _) in rows {
                for k in 0..B {
                    a[k] = r[k].wrapping_add(a[k]);
                }
                *out = a;
            }
        }
        3 => {
            for ((out, r), up) in rows {
                for k in 0..B {
                    a[k] = r[k].wrapping_add(((a[k] as u16 + up[k] as u16) >> 1) as u8);
                }
                *out = a;
            }
        }
        _ => {
            let mut c = [0u8; B];
            for ((out, r), up) in rows {
                for k in 0..B {
                    a[k] = r[k].wrapping_add(paeth(a[k], up[k], c[k]));
                }
                c = *up;
                *out = a;
            }
        }
    }
}

/// What the header and the colour chunks say: everything needed to turn image data into RGBA.
struct Format {
    depth: u8,
    color: u8,
    interlace: u8,
    palette: Vec<[u8; 4]>,
    key: Option<[u16; 3]>,
    /// High dynamic range by cICP (PQ or HLG, RGB): its primaries, PQ (else HLG), full range.
    /// Its samples are kept at 16 bits and made sRGB by hdr.rs, as AVIF's and JPEG XR's.
    hdr: Option<(u8, bool, bool)>,
    /// cLLI's MaxCLL in cd/m2 (PNG 11.3.2.8), when given: the brightest the content is, so an HDR
    /// picture is tone mapped by it and not by its pixels (the same whether all of it has come
    /// or only some rows: PNG 13.4).
    max_cll: Option<f32>,
}

impl Format {
    /// The RGBA of a `w` x `h` picture from its zlib stream (the IDAT or one frame's fdAT data).
    fn pixels(&self, zlib: &[u8], w: usize, h: usize) -> Result<Vec<u8>, Error> {
        let (depth, color) = (self.depth, self.color);
        let ch = channels(color)?;
        let bits = ch * depth as usize;
        let bpp = bits.div_ceil(8).max(1);
        // zlib: a two-byte header, then DEFLATE (its Adler-32 after); no more than the largest
        // picture of this size can take (8 bytes a pixel, a filter byte a row, Adam7's extra rows)
        // A stream cut short (a file still loading, or cut: WPT png/progressive) or broken gives the
        // rows it holds, as browsers show them (PNG 13.4 Progressive display: the pixels received
        // so far, with their final values); the rest stays transparent.
        let data = zlib.get(2..).ok_or(Error::Short)?;
        let limit = w * h * 8 + h * 8 + 64;
        let hdr = self.hdr;
        if self.interlace != 1 && hdr.is_none() {
            return self.rows_as_they_come(data, w, h, bits, bpp, limit);
        }
        let raw = match phai_gzip::inflate(data, limit) {
            Ok(r) => r.0,
            Err(_) => inflate_what_is_there(data, limit),
        };
        let mut rgba = vec![0u8; w * h * 4];
        // a sample at bit depth `depth` (16 bits whole)
        let sample = |row: &[u8], i: usize| -> u16 {
            match depth {
                16 => u16::from_be_bytes([row[i * 2], row[i * 2 + 1]]),
                8 => row[i] as u16,
                d => {
                    let per = 8 / d as usize;
                    ((row[i / per] >> (8 - d as usize * (i % per + 1))) & ((1 << d) - 1)) as u16
                }
            }
        };
        // a sample made 16 bits (8 bits by its high byte: the same as 255 / (2^d - 1) for every depth)
        let to16 = |v: u16| -> u16 {
            match depth {
                16 => v,
                8 => v * 257,
                d => (v as u32 * 65535 / ((1u32 << d) - 1)) as u16,
            }
        };
        let key = self.key;
        let palette = &self.palette;
        let mut wide: Vec<[u16; 4]> = if hdr.is_some() { vec![[0; 4]; w * h] } else { Vec::new() };
        let mut put = |x: usize, y: usize, row: &[u8], i: usize| {
            let o = y * w + x;
            let px: [u16; 4] = match color {
                0 => {
                    let v = sample(row, i);
                    let g = to16(v);
                    [g, g, g, if key.is_some_and(|k| k[0] == v) { 0 } else { 65535 }]
                }
                2 => {
                    let (r, g, b) = (sample(row, i * 3), sample(row, i * 3 + 1), sample(row, i * 3 + 2));
                    [to16(r), to16(g), to16(b), if key == Some([r, g, b]) { 0 } else { 65535 }]
                }
                3 => palette.get(sample(row, i) as usize).copied().unwrap_or([0, 0, 0, 255]).map(|c| c as u16 * 257),
                4 => {
                    let g = to16(sample(row, i * 2));
                    [g, g, g, to16(sample(row, i * 2 + 1))]
                }
                _ => [to16(sample(row, i * 4)), to16(sample(row, i * 4 + 1)), to16(sample(row, i * 4 + 2)), to16(sample(row, i * 4 + 3))],
            };
            // only an HDR picture comes here (row_rgba turns the others)
            wide[o] = px;
        };
        // the passes: Adam7's seven, or the whole picture once
        let passes: &[(usize, usize, usize, usize)] = if self.interlace == 1 { &[(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)] } else { &[(0, 0, 1, 1)] };
        let mut at = 0;
        for &(x0, y0, dx, dy) in passes {
            if x0 >= w || y0 >= h {
                continue;
            }
            let pw = (w + dx - 1 - x0) / dx;
            let ph = (h + dy - 1 - y0) / dy;
            let stride = (pw * bits).div_ceil(8);
            let len = ph * (stride + 1);
            // the whole rows of this pass the data holds (all of them unless it was cut)
            let rest = raw.get(at..).unwrap_or(&[]);
            let have = (rest.len() / (stride + 1)).min(ph);
            let rows = unfilter(&rest[..have * (stride + 1)], have, stride, bpp)?;
            at += len;
            if hdr.is_none() {
                // a row at a time, each sample's high byte made 16 bits as `put` makes it
                for py in 0..have {
                    let row = &rows[py * stride..(py + 1) * stride];
                    let y = y0 + py * dy;
                    let out = &mut rgba[y * w * 4..(y + 1) * w * 4];
                    match depth {
                        1 => row_rgba::<1>(self, row, pw, out, x0, dx),
                        2 => row_rgba::<2>(self, row, pw, out, x0, dx),
                        4 => row_rgba::<4>(self, row, pw, out, x0, dx),
                        8 => row_rgba::<8>(self, row, pw, out, x0, dx),
                        _ => row_rgba::<16>(self, row, pw, out, x0, dx),
                    }
                }
                continue;
            }
            for py in 0..have {
                let row = &rows[py * stride..(py + 1) * stride];
                for px in 0..pw {
                    put(x0 + px * dx, y0 + py * dy, row, px);
                }
            }
        }
        if let Some((primaries, pq, full)) = hdr {
            // narrow range (cICP's flag 0): 16 to 235 of 255, at 16 bits
            let e = |v: u16| if full { v as f32 / 65535.0 } else { (v as f32 / 256.0 - 16.0) / 219.0 };
            crate::hdr::to_srgb(&mut rgba, w, primaries, pq, self.max_cll, |i| [e(wide[i][0]), e(wide[i][1]), e(wide[i][2])], |i| (wide[i][3] >> 8) as u8)?;
        }
        Ok(rgba)
    }
}

impl Format {
    /// A picture not interlaced, not HDR: its rows inflated a batch at a time (phai-gzip's reader)
    /// and each batch unfiltered and made RGBA while it is still in the cache, never the whole
    /// inflated picture at once (116 MB for a 7675 x 3806 RGBA PNG on WPT). 8-bit RGBA is unfiltered
    /// straight into the picture; the other kinds a batch into `rows`, then a row at a time by
    /// `row_rgba`. A stream cut short or broken gives the whole rows it holds (PNG 13.4), the rest
    /// transparent, as [`Format::pixels`] says.
    fn rows_as_they_come(&self, data: &[u8], w: usize, h: usize, bits: usize, bpp: usize, limit: usize) -> Result<Vec<u8>, Error> {
        use std::io::Read;
        let stride = (w * bits).div_ceil(8);
        let direct = self.depth == 8 && self.color == 6;
        let mut rgba = vec![0u8; w * h * 4];
        let mut rd = phai_gzip::InflateReader::with_limit(data, limit as u64);
        // whole rows a batch, about 256 KiB of them
        let per = ((1usize << 18) / (stride + 1)).clamp(1, h);
        let mut inbuf = vec![0u8; per * (stride + 1)];
        // the batch unfiltered, after the last row of the batch before (the row above its first)
        let mut rows = if direct { Vec::new() } else { vec![0u8; (per + 1) * stride] };
        let (mut filled, mut y) = (0usize, 0usize);
        while y < h {
            let ended = match rd.read(&mut inbuf[filled..]) {
                Ok(0) | Err(_) => true,
                Ok(n) => {
                    filled += n;
                    false
                }
            };
            let n = (filled / (stride + 1)).min(h - y);
            if n > 0 && (filled == inbuf.len() || ended) {
                let batch = &inbuf[..n * (stride + 1)];
                if direct {
                    let above = (y > 0) as usize;
                    unfilter_into(batch, n, stride, bpp, &mut rgba[(y - above) * stride..(y + n) * stride], above)?;
                } else {
                    unfilter_into(batch, n, stride, bpp, &mut rows[..(n + 1) * stride], (y > 0) as usize)?;
                    let first = if y > 0 { 1 } else { 0 };
                    for r in 0..n {
                        let row = &rows[(first + r) * stride..(first + r + 1) * stride];
                        let out = &mut rgba[(y + r) * w * 4..(y + r + 1) * w * 4];
                        match self.depth {
                            1 => row_rgba::<1>(self, row, w, out, 0, 1),
                            2 => row_rgba::<2>(self, row, w, out, 0, 1),
                            4 => row_rgba::<4>(self, row, w, out, 0, 1),
                            8 => row_rgba::<8>(self, row, w, out, 0, 1),
                            _ => row_rgba::<16>(self, row, w, out, 0, 1),
                        }
                    }
                    // the batch's last row is the next batch's row above
                    let last = (first + n - 1) * stride;
                    rows.copy_within(last..last + stride, 0);
                }
                y += n;
                inbuf.copy_within(n * (stride + 1)..filled, 0);
                filled -= n * (stride + 1);
            }
            if ended {
                break;
            }
        }
        Ok(rgba)
    }
}

/// What a broken or cut DEFLATE stream gives before it stops (at most `limit` bytes): its whole
/// blocks and symbols up to the point it cannot go on.
fn inflate_what_is_there(data: &[u8], limit: usize) -> Vec<u8> {
    use std::io::Read;
    let mut r = phai_gzip::InflateReader::with_limit(data, limit as u64);
    let mut out = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    while out.len() < limit {
        match r.read(&mut buf) {
            Ok(n) if n > 0 => out.extend_from_slice(&buf[..n]),
            _ => break,
        }
    }
    out.truncate(limit);
    out
}

/// One row of `pw` pixels of depth `D` made RGBA in `out` (the picture's row), pixel `px` at
/// column `x0 + px * dx` (Adam7's passes step across): the values `Format::pixels`'s `put` gives,
/// each sample made 16 bits (`v * 65535 / (2^D - 1)`) and its high byte kept, a tRNS key
/// compared with the samples as stored.
fn row_rgba<const D: u32>(f: &Format, row: &[u8], pw: usize, out: &mut [u8], x0: usize, dx: usize) {
    if D == 8 && f.color == 6 && dx == 1 {
        out[x0 * 4..(x0 + pw) * 4].copy_from_slice(&row[..pw * 4]);
        return;
    }
    // 8 bits, a row of whole pixels side by side (not an Adam7 pass): the kinds the web has most,
    // a pixel at a time with nothing to decide per pixel (the same values as the loop below)
    if D == 8 && dx == 1 {
        let to = out[x0 * 4..(x0 + pw) * 4].as_chunks_mut::<4>().0.iter_mut();
        match (f.color, f.key) {
            (2, None) => {
                for (o, p) in to.zip(row.as_chunks::<3>().0) {
                    *o = [p[0], p[1], p[2], 255];
                }
                return;
            }
            (0, None) => {
                for (o, &g) in to.zip(row) {
                    *o = [g, g, g, 255];
                }
                return;
            }
            (4, _) => {
                for (o, p) in to.zip(row.as_chunks::<2>().0) {
                    *o = [p[0], p[0], p[0], p[1]];
                }
                return;
            }
            (3, _) => {
                // every index a colour: those past the palette's end black and opaque
                let mut table = [[0u8, 0, 0, 255]; 256];
                for (t, c) in table.iter_mut().zip(&f.palette) {
                    *t = *c;
                }
                for (o, &i) in to.zip(row) {
                    *o = table[i as usize];
                }
                return;
            }
            _ => {}
        }
    }
    let per = (8 / D.min(8)) as usize;
    let mask = ((1u32 << D.min(8)) - 1) as u8;
    let sample = |i: usize| -> u16 {
        if D == 16 {
            u16::from_be_bytes([row[i * 2], row[i * 2 + 1]])
        } else if D == 8 {
            row[i] as u16
        } else {
            ((row[i / per] >> (8 - D as usize * (i % per + 1))) & mask) as u16
        }
    };
    let hi = |v: u16| -> u8 {
        if D == 16 {
            (v >> 8) as u8
        } else if D == 8 {
            v as u8
        } else {
            ((v as u32 * 65535 / ((1u32 << D) - 1)) >> 8) as u8
        }
    };
    for px in 0..pw {
        let p: [u8; 4] = match f.color {
            0 => {
                let v = sample(px);
                let g = hi(v);
                [g, g, g, if f.key.is_some_and(|k| k[0] == v) { 0 } else { 255 }]
            }
            2 => {
                let (r, g, b) = (sample(px * 3), sample(px * 3 + 1), sample(px * 3 + 2));
                [hi(r), hi(g), hi(b), if f.key == Some([r, g, b]) { 0 } else { 255 }]
            }
            3 => f.palette.get(sample(px) as usize).copied().unwrap_or([0, 0, 0, 255]),
            4 => {
                let g = hi(sample(px * 2));
                [g, g, g, hi(sample(px * 2 + 1))]
            }
            _ => [hi(sample(px * 4)), hi(sample(px * 4 + 1)), hi(sample(px * 4 + 2)), hi(sample(px * 4 + 3))],
        };
        let o = (x0 + px * dx) * 4;
        out[o..o + 4].copy_from_slice(&p);
    }
}

/// One APNG frame's control (fcTL) and its data (IDAT or fdAT, zlib bytes gathered).
struct FrameAt {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    delay_ms: u32,
    dispose: Dispose,
    blend: Blend,
    data: Vec<u8>,
}

/// A PNG read: its still picture's data, its frames' and what the chunks say.
pub(crate) struct Png<'a> {
    pub width: usize,
    pub height: usize,
    pub loops: u32,
    format: Format,
    idat: Vec<u8>,
    frames: Vec<FrameAt>,
    next: usize,
    pub icc: Option<Vec<u8>>,
    pub exif: Option<&'a [u8]>,
}

/// What a PNG says of its colours (11.3.2), before its pictures: cICP, iCCP, sRGB, gAMA, cHRM.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Colours {
    /// H.273's colour primaries, transfer function, matrix coefficients, full range
    pub cicp: Option<[u8; 4]>,
    pub icc: Option<Vec<u8>>,
    pub srgb: bool,
    /// the image gamma times 100000
    pub gamma: Option<u32>,
    /// white x, y, red x, y, green x, y, blue x, y, each times 100000
    pub chrm: Option<[u32; 8]>,
}

/// The colour chunks of a PNG (they come before IDAT), read without its pictures.
pub fn colours(bytes: &[u8]) -> Colours {
    let mut c = Colours::default();
    if !is_png(bytes) {
        return c;
    }
    let mut at = 8;
    while at + 12 <= bytes.len() {
        let len = be32(&bytes[at..]) as usize;
        let kind = &bytes[at + 4..at + 8];
        let Some(body) = bytes.get(at + 8..(at + 8).saturating_add(len)) else { break };
        match kind {
            b"IDAT" | b"IEND" => break,
            b"cICP" if body.len() == 4 => c.cicp = Some([body[0], body[1], body[2], body[3]]),
            b"iCCP" => c.icc = iccp(body),
            b"sRGB" => c.srgb = true,
            b"gAMA" if body.len() == 4 => c.gamma = Some(be32(body)),
            b"cHRM" if body.len() == 32 => {
                let mut v = [0u32; 8];
                for (i, x) in v.iter_mut().enumerate() {
                    *x = be32(&body[4 * i..]);
                }
                c.chrm = Some(v);
            }
            _ => {}
        }
        at += 12 + len;
    }
    c
}

/// An iCCP chunk's profile: a name, a zero, the method (0: zlib), the profile (at most 16 MiB).
fn iccp(body: &[u8]) -> Option<Vec<u8>> {
    let z = body.iter().position(|&c| c == 0)?;
    if body.get(z + 1) != Some(&0) {
        return None;
    }
    // past the zlib header's two bytes: the DEFLATE stream
    body.get(z + 4..).and_then(|d| phai_gzip::inflate(d, 1 << 24).ok()).map(|r| r.0)
}

impl<'a> Png<'a> {
    pub fn new(bytes: &'a [u8], limits: &Limits) -> Result<Png<'a>, Error> {
        if !is_png(bytes) {
            return Err(Error::Bad("not a PNG"));
        }
        let (mut w, mut h, mut depth, mut color, mut interlace) = (0usize, 0usize, 0u8, 0u8, 0u8);
        let mut palette: Vec<[u8; 4]> = Vec::new();
        let mut trns: Vec<u8> = Vec::new();
        let mut idat = Vec::new();
        let (mut icc, mut exif) = (None, None);
        let mut cicp = None;
        let mut max_cll = None;
        // APNG: the frame count and plays, the controls in order, and whether they hold
        let (mut actl, mut loops) = (None::<usize>, 1u32);
        let mut frames: Vec<FrameAt> = Vec::new();
        let mut apng_ok = true;
        let mut seq_next = 0u32;
        let mut seen_idat = false;
        let mut at = 8;
        // a chunk's CRC is not checked (as browsers: WPT png/errors), so one cut in its CRC is whole
        while at + 8 <= bytes.len() {
            let len = be32(&bytes[at..]) as usize;
            let kind = &bytes[at + 4..at + 8];
            // a file cut inside a chunk (still loading, or cut): an IDAT gives the bytes there (the
            // rows they hold are shown, PNG 13.4), any other chunk ends the reading there
            let body = match bytes.get(at + 8..(at + 8).saturating_add(len)) {
                Some(b) => b,
                None if kind == b"IDAT" => &bytes[at + 8..],
                None => break,
            };
            match kind {
                b"IHDR" => {
                    if len < 13 {
                        return Err(Error::Short);
                    }
                    (w, h, depth, color, interlace) = (be32(body) as usize, be32(&body[4..]) as usize, body[8], body[9], body[12]);
                }
                b"PLTE" => palette = body.as_chunks::<3>().0.iter().map(|c| [c[0], c[1], c[2], 255]).collect(),
                b"tRNS" => trns = body.to_vec(),
                b"IDAT" => {
                    idat.extend_from_slice(body);
                    // IDAT is the first frame only when its fcTL came before it (else the still
                    // picture is not one of the frames, and the first comes in fdAT)
                    if frames.len() == 1 {
                        frames[0].data.extend_from_slice(body);
                    }
                    seen_idat = true;
                }
                b"acTL" if body.len() >= 8 && !seen_idat => {
                    actl = Some(be32(body) as usize);
                    loops = be32(&body[4..]);
                }
                // before acTL too: only IDAT orders them (PNG 5.6; WPT png/apng/fcTL-acTL-ordering)
                b"fcTL" => {
                    if body.len() < 26 || be32(body) != seq_next {
                        apng_ok = false;
                    } else {
                        seq_next += 1;
                        let (fw, fh, fx, fy) = (be32(&body[4..]) as usize, be32(&body[8..]) as usize, be32(&body[12..]) as usize, be32(&body[16..]) as usize);
                        let (num, den) = (u16::from_be_bytes([body[20], body[21]]) as u32, u16::from_be_bytes([body[22], body[23]]) as u32);
                        let den = if den == 0 { 100 } else { den };
                        let dispose = match body[24] {
                            0 => Dispose::Keep,
                            1 => Dispose::Clear,
                            2 => Dispose::Previous,
                            _ => {
                                apng_ok = false;
                                Dispose::Keep
                            }
                        };
                        let blend = match body[25] {
                            0 => Blend::Replace,
                            1 => Blend::Over,
                            _ => {
                                apng_ok = false;
                                Blend::Replace
                            }
                        };
                        frames.push(FrameAt { x: fx, y: fy, w: fw, h: fh, delay_ms: (num * 1000).checked_div(den).unwrap_or(0), dispose, blend, data: Vec::new() });
                    }
                }
                b"fdAT" => {
                    if body.len() < 4 || be32(body) != seq_next {
                        apng_ok = false;
                    } else {
                        seq_next += 1;
                        match frames.last_mut() {
                            Some(f) => f.data.extend_from_slice(&body[4..]),
                            None => apng_ok = false,
                        }
                    }
                }
                b"iCCP" => icc = iccp(body),
                b"cICP" if body.len() == 4 && !seen_idat => cicp = Some([body[0], body[1], body[2], body[3]]),
                // MaxCLL in 0.0001 cd/m2; 0 is "not known"
                b"cLLI" if body.len() == 8 && !seen_idat => max_cll = Some(be32(body)).filter(|v| *v > 0).map(|v| v as f32 / 10_000.0),
                // after the picture's data it is not used (PNG 3rd edition 11.3.6.1, as browsers; WPT
                // css-images image-orientation-exif-png: "late EXIF data is ignored")
                b"eXIf" if !seen_idat => exif = Some(body),
                b"IEND" => break,
                _ => {}
            }
            at += 12 + len;
        }
        if w == 0 || h == 0 {
            return Err(Error::Bad("PNG size"));
        }
        if w.checked_mul(h).is_none_or(|n| n > limits.pixels.min(crate::MOST_PIXELS)) {
            return Err(Error::Bad("PNG larger than allowed"));
        }
        if !matches!(depth, 1 | 2 | 4 | 8 | 16) {
            return Err(Error::Bad("PNG bit depth"));
        }
        for (i, a) in trns.iter().enumerate().filter(|_| color == 3) {
            if let Some(p) = palette.get_mut(i) {
                p[3] = *a;
            }
        }
        let key: Option<[u16; 3]> = match (color, trns.len()) {
            (0, 2..) => Some([u16::from_be_bytes([trns[0], trns[1]]); 3]),
            (2, 6..) => Some([u16::from_be_bytes([trns[0], trns[1]]), u16::from_be_bytes([trns[2], trns[3]]), u16::from_be_bytes([trns[4], trns[5]])]),
            _ => None,
        };
        // a key's sample has the picture's bit depth: the bits above it are not compared
        // (PNG 11.3.2.1; WPT png/trns-chunk: an 8-bit key of 0xFFFF is 255)
        let key = key.map(|k| if depth < 16 { k.map(|v| v & ((1u16 << depth) - 1)) } else { k });
        // the frames must be what acTL says, inside the canvas, the first one the whole canvas
        // (the specification's rules; a browser shows the still picture when they are broken)
        let frames_ok = apng_ok
            && actl.is_some_and(|n| n == frames.len() && n > 0)
            && frames.iter().all(|f| f.w > 0 && f.h > 0 && f.x.checked_add(f.w).is_some_and(|r| r <= w) && f.y.checked_add(f.h).is_some_and(|b| b <= h) && !f.data.is_empty())
            && frames.first().is_some_and(|f| (f.x, f.y, f.w, f.h) == (0, 0, w, h));
        if !frames_ok {
            frames.clear();
            loops = 1;
        }
        Ok(Png { width: w, height: h, loops, format: Format { depth, color, interlace, palette, key, hdr: cicp.filter(|c| matches!(c[1], 16 | 18) && c[2] == 0).map(|c| (c[0], c[1] == 16, c[3] == 1)), max_cll }, idat, frames, next: 0, icc, exif })
    }

    /// The still picture (the IDAT): what a program that knows no animation shows.
    pub fn still(&self) -> Result<Image, Error> {
        Ok(Image { width: self.width, height: self.height, rgba: self.format.pixels(&self.idat, self.width, self.height)? })
    }

    /// Whether its APNG chunks hold (an acTL, its frames as the specification asks).
    pub fn is_animated(&self) -> bool {
        !self.frames.is_empty()
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len().max(1)
    }

    /// The next frame; a PNG that is not animated has its still picture as its one frame.
    pub fn next_patch(&mut self) -> Option<Result<Patch, Error>> {
        if self.frames.is_empty() {
            if self.next > 0 {
                return None;
            }
            self.next = 1;
            return Some(self.still().map(|i| Patch { x: 0, y: 0, w: i.width, h: i.height, rgba: i.rgba, blend: Blend::Replace, dispose: Dispose::Keep, delay_ms: 0 }));
        }
        let i = self.next;
        let f = self.frames.get(i)?;
        self.next += 1;
        // the first frame's "previous" is the empty canvas, as "clear" (APNG's rule)
        let dispose = if i == 0 && f.dispose == Dispose::Previous { Dispose::Clear } else { f.dispose };
        Some(self.format.pixels(&f.data, f.w, f.h).map(|rgba| Patch { x: f.x, y: f.y, w: f.w, h: f.h, rgba, blend: f.blend, dispose, delay_ms: f.delay_ms }))
    }
}

/// Decodes a PNG to RGBA (its still picture), refusing more than [`crate::MOST_PIXELS`].
pub fn decode(bytes: &[u8]) -> Result<Image, Error> {
    decode_with(bytes, &Limits::default())
}

/// Decodes a PNG's still picture to RGBA within `limits`.
pub fn decode_with(bytes: &[u8], limits: &Limits) -> Result<Image, Error> {
    Png::new(bytes, limits)?.still()
}
