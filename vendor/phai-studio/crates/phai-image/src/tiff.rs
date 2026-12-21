//! TIFF pictures (TIFF 6.0, Adobe 1992, and its technical notes): the first page.
//!
//! Read: either byte order; strips or tiles; chunky or planar samples; 1, 2, 4, 8 and 16 bits a
//! sample; bilevel and grey (WhiteIsZero, BlackIsZero), palette, RGB, CMYK, YCbCr inside JPEG;
//! an extra sample as alpha (associated alpha made straight, unassociated kept); compression none,
//! CCITT Modified Huffman, Group 3 and Group 4 fax ([`crate::fax`]), LZW, JPEG (TIFF technical
//! note 2, with JPEGTables), Deflate and PackBits; the horizontal predictor. 16-bit samples and
//! the palette's 16-bit colours are rounded to 8 bits (Windows' reader cuts them, one lower).
//!
//! Every count and offset is checked against the file, every size against the pixel limit
//! before memory is taken; a strip that cannot be read leaves its rows empty rather than failing
//! the picture, as viewers do, unless no strip can be read at all.

use crate::{Error, Image};

/// Whether `bytes` start as a TIFF file (II*\0 or MM\0*).
pub fn is_tiff(bytes: &[u8]) -> bool {
    bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*")
}

struct File<'a> {
    b: &'a [u8],
    big: bool,
}

impl File<'_> {
    fn u16(&self, at: usize) -> Option<u32> {
        let s = self.b.get(at..at + 2)?;
        Some(if self.big { u16::from_be_bytes([s[0], s[1]]) } else { u16::from_le_bytes([s[0], s[1]]) } as u32)
    }
    fn u32(&self, at: usize) -> Option<u32> {
        let s = self.b.get(at..at + 4)?;
        let a = [s[0], s[1], s[2], s[3]];
        Some(if self.big { u32::from_be_bytes(a) } else { u32::from_le_bytes(a) })
    }
}

/// A tag's values (SHORT or LONG, or BYTE), and where its bytes are.
#[derive(Default, Clone)]
struct Tag {
    values: Vec<u32>,
    at: usize,
    len: usize,
}

const MOST_VALUES: usize = 1 << 22;

fn tags(f: &File, ifd: usize) -> Result<std::collections::BTreeMap<u16, Tag>, Error> {
    let n = f.u16(ifd).ok_or(Error::Short)? as usize;
    let mut out = std::collections::BTreeMap::new();
    for i in 0..n {
        let e = ifd + 2 + 12 * i;
        let (Some(tag), Some(kind), Some(count)) = (f.u16(e), f.u16(e + 2), f.u32(e + 4)) else { break };
        let count = count as usize;
        let size = match kind {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 13 => 4,
            5 | 10 | 12 => 8,
            _ => continue,
        };
        let Some(len) = count.checked_mul(size).filter(|l| *l <= MOST_VALUES * 4) else { continue };
        let at = if len <= 4 { e + 8 } else { f.u32(e + 8).ok_or(Error::Short)? as usize };
        if at.checked_add(len).is_none_or(|end| end > f.b.len()) {
            continue;
        }
        let mut values = Vec::new();
        if matches!(kind, 1 | 3 | 4 | 7 | 13) && count <= MOST_VALUES {
            values.reserve(count);
            for k in 0..count {
                values.push(match size {
                    1 => f.b[at + k] as u32,
                    2 => f.u16(at + 2 * k).unwrap_or(0),
                    _ => f.u32(at + 4 * k).unwrap_or(0),
                });
            }
        }
        out.insert(tag as u16, Tag { values, at, len });
    }
    Ok(out)
}

/// The first page of a TIFF file.
pub fn decode_with(bytes: &[u8], most_pixels: usize) -> Result<Image, Error> {
    decode_cmyk(bytes, most_pixels, None)
}

/// The ICC profile of the first page (tag 34675, ICC.1 B.3), whole.
pub fn icc(bytes: &[u8]) -> Option<Vec<u8>> {
    if !is_tiff(bytes) {
        return None;
    }
    let f = File { b: bytes, big: bytes[0] == b'M' };
    let t = tags(&f, f.u32(4)? as usize).ok()?;
    let tag = t.get(&34675)?;
    bytes.get(tag.at..tag.at + tag.len).map(|p| p.to_vec())
}

/// [`decode_with`], a CMYK page's colours by `profile` (a CMYK profile's transform) when given.
pub fn decode_cmyk(bytes: &[u8], most_pixels: usize, profile: Option<&crate::icc::Transform>) -> Result<Image, Error> {
    if !is_tiff(bytes) {
        return Err(Error::Bad("not a TIFF"));
    }
    let f = File { b: bytes, big: bytes[0] == b'M' };
    let ifd = f.u32(4).ok_or(Error::Short)? as usize;
    let t = tags(&f, ifd)?;
    let one = |tag: u16, or: u32| t.get(&tag).and_then(|v| v.values.first().copied()).unwrap_or(or);
    let w = one(256, 0) as usize;
    let h = one(257, 0) as usize;
    if w == 0 || h == 0 || w.checked_mul(h).is_none_or(|n| n > most_pixels.min(crate::MOST_PIXELS)) {
        return Err(Error::Bad("TIFF size past the limit"));
    }
    let spp = one(277, 1).clamp(1, 8) as usize;
    let bps = one(258, 1) as usize;
    if !matches!(bps, 1 | 2 | 4 | 8 | 16) {
        return Err(Error::Bad("TIFF bits a sample not read here"));
    }
    if t.get(&258).is_some_and(|v| v.values.iter().any(|&b| b as usize != bps)) {
        return Err(Error::Bad("TIFF with samples of different sizes"));
    }
    let compression = one(259, 1);
    let photometric = one(262, if compression == 2 || compression == 3 || compression == 4 { 0 } else { 1 });
    let planar = one(284, 1) == 2 && spp > 1;
    let predictor = one(317, 1);
    let fill_reversed = one(266, 1) == 2;
    let extra = t.get(&338).and_then(|v| v.values.first().copied());
    // colour samples, then the rest
    let colour = match photometric {
        0 | 1 | 3 | 4 => 1,
        2 | 6 => 3,
        5 => 4,
        _ => return Err(Error::Bad("TIFF colour kind not read here")),
    };
    if spp < colour {
        return Err(Error::Bad("TIFF with fewer samples than its colours"));
    }
    if photometric == 6 && compression != 7 {
        return Err(Error::Bad("TIFF YCbCr outside JPEG not read here"));
    }
    if predictor == 3 || (predictor == 2 && bps < 8) {
        return Err(Error::Bad("TIFF predictor not read here"));
    }
    // strips or tiles: each a rectangle of the page
    let tiled = t.contains_key(&322);
    let (tw, th) = if tiled { (one(322, 0) as usize, one(323, 0) as usize) } else { (w, (one(278, h as u32) as usize).clamp(1, h)) };
    if tw == 0 || th == 0 || tw > 1 << 16 || th > 1 << 20 || (tiled && tw.checked_mul(th).is_none_or(|n| n > 1 << 26)) {
        return Err(Error::Bad("TIFF tile size"));
    }
    let (offsets, counts) = if tiled { (324, 325) } else { (273, 279) };
    let offsets = t.get(&offsets).map(|v| v.values.clone()).unwrap_or_default();
    let mut counts = t.get(&counts).map(|v| v.values.clone()).unwrap_or_default();
    let across = w.div_ceil(tw);
    let down = h.div_ceil(th);
    let per_plane = across * down;
    let pieces = if planar { per_plane * spp } else { per_plane };
    if offsets.len() < pieces {
        return Err(Error::Bad("TIFF with too few strips"));
    }
    if counts.len() < pieces {
        // no byte counts (some old writers): each to the next offset, or the end of the file
        counts = (0..pieces).map(|i| offsets.get(i + 1).map_or(bytes.len() as u32, |&n| n).saturating_sub(offsets[i])).collect();
    }
    let jpeg_tables = t.get(&347).map(|v| &bytes[v.at..v.at + v.len]);
    // a piece's samples as stored: a row of `tw` pixels, `per` samples each
    let per = if planar { 1 } else { spp };
    let row_bytes = (tw * per * bps).div_ceil(8);
    let mut samples = vec![0u8; w * h * spp]; // 8 bits a sample, chunky
    let mut read_any = false;
    for piece in 0..pieces {
        let (plane, p) = (piece / per_plane, piece % per_plane);
        let (px, py) = ((p % across) * tw, (p / across) * th);
        let rows = th.min(h - py.min(h));
        let cols = tw.min(w - px.min(w));
        if rows == 0 || cols == 0 {
            continue;
        }
        let (o, n) = (offsets[piece] as usize, counts[piece] as usize);
        let Some(data) = bytes.get(o..o.saturating_add(n)).or_else(|| bytes.get(o..)) else { continue };
        let need = row_bytes * th; // a tile is whole; a strip may be cut at the page's end
        if compression == 7 {
            let Ok(img) = jpeg_piece(jpeg_tables, data, photometric, most_pixels) else { continue };
            // the piece decoded to RGBA: its samples
            for y in 0..rows.min(img.height) {
                for x in 0..cols.min(img.width) {
                    let s = &img.rgba[(y * img.width + x) * 4..];
                    let d = ((py + y) * w + px + x) * spp;
                    if colour == 1 {
                        samples[d] = s[0];
                    } else {
                        samples[d..d + 3].copy_from_slice(&s[..3]);
                    }
                }
            }
            read_any = true;
            continue;
        }
        let raw: Vec<u8> = match compression {
            1 => data.to_vec(),
            2..=4 => {
                if bps != 1 || spp != 1 {
                    continue;
                }
                let t4 = one(292, 0);
                let kind = match compression {
                    2 => crate::fax::Kind::Rle,
                    3 => crate::fax::Kind::G3 { two_d: t4 & 1 == 1, aligned: t4 & 4 == 4 },
                    _ => crate::fax::Kind::G4,
                };
                let src: Vec<u8> = if fill_reversed { data.iter().map(|b| b.reverse_bits()).collect() } else { data.to_vec() };
                let mut px1 = vec![0u8; tw * rows];
                crate::fax::decode(&src, tw, rows, kind, &mut px1);
                // to bytes of 1 bit a pixel, as stored
                let mut out = vec![0u8; row_bytes * rows];
                for y in 0..rows {
                    for x in 0..tw {
                        if px1[y * tw + x] == 1 {
                            out[y * row_bytes + x / 8] |= 0x80 >> (x % 8);
                        }
                    }
                }
                read_any = true;
                place(&out, &mut samples, Place { w, spp, plane, planar, px, py, cols, rows, row_bytes, bps, big: f.big });
                continue;
            }
            5 => lzw(data, need),
            8 | 32946 => phai_gzip::unzlib(data, need).unwrap_or_else(|_| Vec::new()),
            32773 => packbits(data, need),
            _ => return Err(Error::Bad("TIFF compression not read here")),
        };
        if raw.is_empty() {
            continue;
        }
        let mut raw = raw;
        if raw.len() < row_bytes * rows {
            raw.resize(row_bytes * rows, 0);
        }
        if fill_reversed && bps < 8 {
            raw.iter_mut().for_each(|b| *b = b.reverse_bits());
        }
        if predictor == 2 {
            unpredict(&mut raw, row_bytes, rows, per, bps, f.big);
        }
        place(&raw, &mut samples, Place { w, spp, plane, planar, px, py, cols, rows, row_bytes, bps, big: f.big });
        read_any = true;
    }
    if !read_any {
        return Err(Error::Bad("TIFF with no strip read"));
    }
    // samples to RGBA
    let bits_max = if bps >= 8 { 255u32 } else { (1u32 << bps) - 1 };
    let palette: Vec<[u8; 3]> = if photometric == 3 {
        let map = t.get(&320).map(|v| v.values.clone()).unwrap_or_default();
        let n = 1usize << bps.min(16);
        if map.len() < 3 * n {
            return Err(Error::Bad("TIFF palette too short"));
        }
        let c = |v: u32| ((v.min(65535) * 255 + 32767) / 65535) as u8;
        (0..n).map(|i| [c(map[i]), c(map[n + i]), c(map[2 * n + i])]).collect()
    } else {
        Vec::new()
    };
    // the extra sample that is alpha: the first after the colours, when ExtraSamples says 1 or 2
    let alpha = (spp > colour && matches!(extra, Some(1) | Some(2))).then_some(colour);
    let associated = extra == Some(1);
    let mut rgba = vec![0u8; w * h * 4];
    for i in 0..w * h {
        let s = &samples[i * spp..i * spp + spp];
        let scale = |v: u8| if bps >= 8 { v } else { ((v as u32 * 255 + bits_max / 2) / bits_max) as u8 };
        let mut p = match photometric {
            0 => {
                let g = 255 - scale(s[0]);
                [g, g, g, 255]
            }
            1 => {
                let g = scale(s[0]);
                [g, g, g, 255]
            }
            3 => {
                let c = palette.get(s[0] as usize).copied().unwrap_or([0, 0, 0]);
                [c[0], c[1], c[2], 255]
            }
            5 if profile.is_some_and(|t| t.cmyk([0; 4]).is_some()) => {
                let ink = [scale(s[0]), scale(s[1]), scale(s[2]), scale(s[3])];
                let c = profile.and_then(|t| t.cmyk(ink)).unwrap_or([0; 3]);
                [c[0], c[1], c[2], 255]
            }
            5 => {
                // CMYK to RGB without a profile: each colour taken from white, then black
                let k = 255 - s[3] as u32;
                let f = |c: u8| (((255 - c as u32) * k + 127) / 255) as u8;
                [f(s[0]), f(s[1]), f(s[2]), 255]
            }
            _ => [s[0], s[1], s[2], 255],
        };
        if let Some(a) = alpha {
            let a = scale(s[a]);
            p[3] = a;
            if associated && a > 0 && a < 255 {
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8;
                }
            } else if associated && a == 0 {
                p[..3].fill(0);
            }
        }
        rgba[i * 4..i * 4 + 4].copy_from_slice(&p);
    }
    Ok(Image { width: w, height: h, rgba })
}

struct Place {
    w: usize,
    spp: usize,
    plane: usize,
    planar: bool,
    px: usize,
    py: usize,
    cols: usize,
    rows: usize,
    row_bytes: usize,
    bps: usize,
    big: bool,
}

/// A piece's stored rows into the page's 8-bit chunky samples.
fn place(raw: &[u8], samples: &mut [u8], p: Place) {
    let per = if p.planar { 1 } else { p.spp };
    for y in 0..p.rows {
        let row = &raw[y * p.row_bytes..(y + 1) * p.row_bytes];
        for x in 0..p.cols {
            for s in 0..per {
                let k = x * per + s;
                let v = match p.bps {
                    8 => row[k],
                    16 => {
                        let v = if p.big { u16::from_be_bytes([row[2 * k], row[2 * k + 1]]) } else { u16::from_le_bytes([row[2 * k], row[2 * k + 1]]) };
                        ((v as u32 * 255 + 32767) / 65535) as u8
                    }
                    b => {
                        let bit = k * b;
                        (row[bit / 8] >> (8 - b - bit % 8)) & ((1 << b) - 1) as u8
                    }
                };
                let d = ((p.py + y) * p.w + p.px + x) * p.spp + if p.planar { p.plane } else { s };
                samples[d] = v;
            }
        }
    }
}

/// TIFF 6.0 section 14's horizontal differencing undone, row by row (8 and 16 bits).
fn unpredict(raw: &mut [u8], row_bytes: usize, rows: usize, per: usize, bps: usize, big: bool) {
    for y in 0..rows {
        let row = &mut raw[y * row_bytes..(y + 1) * row_bytes];
        if bps == 8 {
            for i in per..row.len() {
                row[i] = row[i].wrapping_add(row[i - per]);
            }
        } else {
            let n = row.len() / 2;
            let get = |r: &[u8], i: usize| if big { u16::from_be_bytes([r[2 * i], r[2 * i + 1]]) } else { u16::from_le_bytes([r[2 * i], r[2 * i + 1]]) };
            for i in per..n {
                let v = get(row, i).wrapping_add(get(row, i - per));
                let b = if big { v.to_be_bytes() } else { v.to_le_bytes() };
                row[2 * i..2 * i + 2].copy_from_slice(&b);
            }
        }
    }
}

/// PackBits (TIFF 6.0 section 9), at most `most` bytes out.
fn packbits(data: &[u8], most: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(most.min(data.len() * 4));
    let mut i = 0;
    while i < data.len() && out.len() < most {
        let n = data[i] as i8;
        i += 1;
        if n >= 0 {
            let k = n as usize + 1;
            let Some(lit) = data.get(i..i + k) else {
                out.extend_from_slice(&data[i..]);
                break;
            };
            out.extend_from_slice(lit);
            i += k;
        } else if n != -128 {
            let Some(&v) = data.get(i) else { break };
            let k = (1 - n as isize) as usize; // -1..-127: the next byte 2..128 times
            out.extend(std::iter::repeat_n(v, k.min(most - out.len())));
            i += 1;
        }
    }
    out.truncate(most);
    out
}

/// TIFF's LZW (TIFF 6.0 section 13): codes most significant bit first, 9 to 12 bits, clear 256,
/// end 257, the width growing one code early. At most `most` bytes out; broken data ends it.
fn lzw(data: &[u8], most: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(most.min(1 << 24));
    // the table: each entry its previous entry and its last byte
    let mut prev = vec![0u16; 4096];
    let mut last = vec![0u8; 4096];
    let mut first = vec![0u8; 4096];
    let mut len = vec![0u16; 4096];
    for i in 0..256 {
        last[i] = i as u8;
        first[i] = i as u8;
        len[i] = 1;
    }
    let (mut next, mut width) = (258usize, 9usize);
    let mut old: Option<usize> = None;
    let (mut bit, total) = (0usize, data.len() * 8);
    let mut buf = Vec::new();
    while bit + width <= total && out.len() < most {
        let mut code = 0usize;
        for k in 0..width {
            let p = bit + k;
            code = code << 1 | ((data[p / 8] >> (7 - p % 8)) & 1) as usize;
        }
        bit += width;
        if code == 257 {
            break;
        }
        if code == 256 {
            next = 258;
            width = 9;
            old = None;
            continue;
        }
        let Some(o) = old else {
            if code > 255 {
                break;
            }
            out.push(code as u8);
            old = Some(code);
            continue;
        };
        let known = code < next;
        if !known && code != next {
            break; // a code past the table: broken
        }
        // the string of `code`, or (not yet known) old's string and its own first byte
        let s = if known { code } else { o };
        buf.clear();
        let mut c = s;
        loop {
            buf.push(last[c]);
            if len[c] <= 1 {
                break;
            }
            c = prev[c] as usize;
        }
        buf.reverse();
        if !known {
            buf.push(first[o]);
        }
        out.extend_from_slice(&buf);
        if next < 4096 {
            prev[next] = o as u16;
            last[next] = buf[0];
            first[next] = first[o];
            len[next] = len[o].saturating_add(1);
            next += 1;
        }
        // the width grows when the next code would need it, one code early (TIFF's LZW)
        if next + 1 >= 1 << width && width < 12 {
            width += 1;
        }
        old = Some(code);
    }
    out.truncate(most);
    out
}

/// One JPEG strip or tile (TIFF technical note 2): the shared tables (JPEGTables, its own SOI
/// and EOI) put before the piece's own frame and scan.
fn jpeg_piece(tables: Option<&[u8]>, data: &[u8], photometric: u32, most_pixels: usize) -> Result<Image, Error> {
    let mut whole = Vec::with_capacity(data.len() + tables.map_or(0, |t| t.len()));
    match tables {
        Some(t) if t.len() >= 4 && data.len() >= 2 => {
            whole.extend_from_slice(&t[..t.len() - 2]); // without its EOI
            whole.extend_from_slice(&data[2..]); // without its SOI
        }
        _ => whole.extend_from_slice(data),
    }
    // an RGB photometric means the JPEG's three components are R, G, B, not YCbCr
    crate::jpeg::decode_as(&whole, most_pixels, photometric == 2, None)
}
