//! PNG, read from its specification (ISO/IEC 15948, W3C PNG Third Edition): the chunks, the zlib
//! stream (RFC 1950 around phai-gzip's DEFLATE), the five filters, Adam7 interlacing, every colour
//! type and bit depth, a palette's transparency (tRNS), and APNG's frames (acTL, fcTL, fdAT; part
//! of PNG since the Third Edition). An APNG whose frames are broken shows its still picture, as
//! browsers do.

use crate::anim::{Blend, Dispose, Patch};
use crate::{Error, Image, Limits};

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

/// What the header and the colour chunks say: everything needed to turn image data into RGBA.
struct Format {
    depth: u8,
    color: u8,
    interlace: u8,
    palette: Vec<[u8; 4]>,
    key: Option<[u16; 3]>,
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
        let raw = phai_gzip::inflate(zlib.get(2..).ok_or(Error::Short)?, w * h * 8 + h * 8 + 64).map_err(|_| Error::Bad("PNG data"))?.0;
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
        let to8 = |v: u16| -> u8 {
            match depth {
                16 => (v >> 8) as u8,
                8 => v as u8,
                d => (v * 255 / ((1 << d) - 1)) as u8,
            }
        };
        let key = self.key;
        let palette = &self.palette;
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
            let rows = unfilter(raw.get(at..at + len).ok_or(Error::Short)?, ph, stride, bpp)?;
            at += len;
            for py in 0..ph {
                let row = &rows[py * stride..(py + 1) * stride];
                for px in 0..pw {
                    put(x0 + px * dx, y0 + py * dy, row, px);
                }
            }
        }
        Ok(rgba)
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
        // APNG: the frame count and plays, the controls in order, and whether they hold
        let (mut actl, mut loops) = (None::<usize>, 1u32);
        let mut frames: Vec<FrameAt> = Vec::new();
        let mut apng_ok = true;
        let mut seq_next = 0u32;
        let mut seen_idat = false;
        let mut at = 8;
        while at + 12 <= bytes.len() {
            let len = be32(&bytes[at..]) as usize;
            let kind = &bytes[at + 4..at + 8];
            let body = bytes.get(at + 8..(at + 8).saturating_add(len)).ok_or(Error::Short)?;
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
                b"fcTL" if actl.is_some() => {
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
                b"fdAT" if actl.is_some() => {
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
                b"iCCP" => {
                    // a name, a zero, the method (0: zlib), the profile (at most 16 MiB here)
                    if let Some(z) = body.iter().position(|&c| c == 0) {
                        if body.get(z + 1) == Some(&0) {
                            icc = body.get(z + 4..).and_then(|d| phai_gzip::inflate(d, 1 << 24).ok()).map(|r| r.0);
                        }
                    }
                }
                b"eXIf" => exif = Some(body),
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
        Ok(Png { width: w, height: h, loops, format: Format { depth, color, interlace, palette, key }, idat, frames, next: 0, icc, exif })
    }

    /// The still picture (the IDAT): what a program that knows no animation shows.
    pub fn still(&self) -> Result<Image, Error> {
        Ok(Image { width: self.width, height: self.height, rgba: self.format.pixels(&self.idat, self.width, self.height)? })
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
