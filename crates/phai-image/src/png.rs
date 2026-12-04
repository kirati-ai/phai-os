//! PNG, read from its specification (ISO/IEC 15948, W3C PNG Third Edition): the chunks, the zlib
//! stream (RFC 1950 around phai-gzip's DEFLATE), the five filters, Adam7 interlacing, every colour
//! type and bit depth, a palette's transparency (tRNS).

use crate::{Error, Image};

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

/// The Paeth predictor (PNG 9.4).
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i16 + b as i16 - c as i16;
    let (pa, pb, pc) = ((p - a as i16).abs(), (p - b as i16).abs(), (p - c as i16).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Undoes the filters of `h` rows of `stride` bytes (each row led by its filter type), `bpp`
/// bytes a pixel (at least 1).
fn unfilter(data: &[u8], h: usize, stride: usize, bpp: usize) -> Result<Vec<u8>, Error> {
    let mut out = vec![0u8; h * stride];
    for y in 0..h {
        let at = y * (stride + 1);
        let row = data.get(at + 1..at + 1 + stride).ok_or(Error::Short)?;
        let kind = data[at];
        let (done, rest) = out.split_at_mut(y * stride);
        let prev = if y > 0 { &done[(y - 1) * stride..] } else { &[][..] };
        let cur = &mut rest[..stride];
        for i in 0..stride {
            let a = if i >= bpp { cur[i - bpp] } else { 0 };
            let b = if y > 0 { prev[i] } else { 0 };
            let c = if y > 0 && i >= bpp { prev[i - bpp] } else { 0 };
            cur[i] = row[i].wrapping_add(match kind {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((a as u16 + b as u16) / 2) as u8,
                4 => paeth(a, b, c),
                _ => return Err(Error::Bad("PNG filter type")),
            });
        }
    }
    Ok(out)
}

/// Decodes a PNG to RGBA.
pub fn decode(bytes: &[u8]) -> Result<Image, Error> {
    if !is_png(bytes) {
        return Err(Error::Bad("not a PNG"));
    }
    let (mut w, mut h, mut depth, mut color, mut interlace) = (0usize, 0usize, 0u8, 0u8, 0u8);
    let mut palette: Vec<[u8; 4]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat = Vec::new();
    let mut at = 8;
    while at + 12 <= bytes.len() {
        let len = be32(&bytes[at..]) as usize;
        let kind = &bytes[at + 4..at + 8];
        let body = bytes.get(at + 8..at + 8 + len).ok_or(Error::Short)?;
        match kind {
            b"IHDR" => {
                if len < 13 {
                    return Err(Error::Short);
                }
                (w, h, depth, color, interlace) = (be32(body) as usize, be32(&body[4..]) as usize, body[8], body[9], body[12]);
            }
            b"PLTE" => palette = body.as_chunks::<3>().0.iter().map(|c| [c[0], c[1], c[2], 255]).collect(),
            b"tRNS" => trns = body.to_vec(),
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        at += 12 + len;
    }
    if w == 0 || h == 0 || w > 1 << 15 || h > 1 << 15 {
        return Err(Error::Bad("PNG size"));
    }
    if !matches!(depth, 1 | 2 | 4 | 8 | 16) {
        return Err(Error::Bad("PNG bit depth"));
    }
    for (i, a) in trns.iter().enumerate().filter(|_| color == 3) {
        if let Some(p) = palette.get_mut(i) {
            p[3] = *a;
        }
    }
    let ch = channels(color)?;
    let bits = ch * depth as usize;
    let bpp = bits.div_ceil(8).max(1);
    // zlib: a two-byte header, then DEFLATE (its Adler-32 after)
    let raw = phai_gzip::inflate(idat.get(2..).ok_or(Error::Short)?, w * h * 8 + h * 8 + 64).map_err(|_| Error::Bad("PNG data"))?.0;
    let mut rgba = vec![0u8; w * h * 4];
    // a sample at bit depth `depth`, scaled to 8 bits (16 bits: the high byte)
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
    let to8 = |v: u16| -> u8 {
        match depth {
            16 => (v >> 8) as u8,
            8 => v as u8,
            d => (v * 255 / ((1 << d) - 1)) as u8,
        }
    };
    let key: Option<[u16; 3]> = match (color, trns.len()) {
        (0, 2..) => Some([u16::from_be_bytes([trns[0], trns[1]]); 3]),
        (2, 6..) => Some([u16::from_be_bytes([trns[0], trns[1]]), u16::from_be_bytes([trns[2], trns[3]]), u16::from_be_bytes([trns[4], trns[5]])]),
        _ => None,
    };
    let mut put = |x: usize, y: usize, row: &[u8], i: usize| {
        let o = (y * w + x) * 4;
        let px: [u8; 4] = match color {
            0 => {
                let v = sample(row, i);
                let g = to8(v);
                [g, g, g, if key.is_some_and(|k| k[0] == v) { 0 } else { 255 }]
            }
            2 => {
                let (r, g, b) = (sample(row, i * 3), sample(row, i * 3 + 1), sample(row, i * 3 + 2));
                [to8(r), to8(g), to8(b), if key == Some([r, g, b]) { 0 } else { 255 }]
            }
            3 => palette.get(sample(row, i) as usize).copied().unwrap_or([0, 0, 0, 255]),
            4 => {
                let g = to8(sample(row, i * 2));
                [g, g, g, to8(sample(row, i * 2 + 1))]
            }
            _ => [to8(sample(row, i * 4)), to8(sample(row, i * 4 + 1)), to8(sample(row, i * 4 + 2)), to8(sample(row, i * 4 + 3))],
        };
        rgba[o..o + 4].copy_from_slice(&px);
    };
    // the passes: Adam7's seven, or the whole picture once
    let passes: &[(usize, usize, usize, usize)] = if interlace == 1 { &[(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)] } else { &[(0, 0, 1, 1)] };
    let mut at = 0;
    for &(x0, y0, dx, dy) in passes {
        let pw = (w + dx - 1 - x0) / dx;
        let ph = (h + dy - 1 - y0) / dy;
        if pw == 0 || ph == 0 || x0 >= w || y0 >= h {
            continue;
        }
        let stride = (pw * bits).div_ceil(8);
        let len = ph * (stride + 1);
        let rows = unfilter(raw.get(at..at + len).ok_or(Error::Short)?, ph, stride, bpp)?;
        at += len;
        for py in 0..ph {
            let row = &rows[py * stride..(py + 1) * stride];
            for px in 0..pw {
                put(x0 + px * dx, y0 + py * dy, row, px);
            }
        }
    }
    Ok(Image { width: w, height: h, rgba })
}
