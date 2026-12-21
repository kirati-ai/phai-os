//! BMP pictures (Microsoft's device-independent bitmap: BITMAPFILEHEADER, then BITMAPCOREHEADER,
//! BITMAPINFOHEADER or its V4/V5 growths, as Windows' GDI documentation gives them), and the DIBs
//! inside ICO and CUR files ([`crate::ico`]).
//!
//! Read: 1, 2, 4 and 8 bits through a colour table, 16 bits (5-5-5 or by masks), 24 bits, 32 bits
//! (B, G, R and an unused byte, or by masks); BI_RLE8 and BI_RLE4; BI_BITFIELDS and
//! BI_ALPHABITFIELDS; rows bottom-up or top-down; a PNG or JPEG kept whole inside (BI_PNG,
//! BI_JPEG). Alpha comes only from an alpha mask (V4/V5, BI_ALPHABITFIELDS): a 32-bit BI_RGB
//! picture's fourth byte is unused, as Windows reads it.
//!
//! Every size is checked against the limit before memory is taken; a cut or broken file is an
//! error, or (RLE) shows what it held, never a fault.

use crate::{Error, Image};

/// Whether `bytes` start as a BMP file.
pub fn is_bmp(bytes: &[u8]) -> bool {
    bytes.len() >= 18 && bytes.starts_with(b"BM") && matches!(le32(&bytes[14..]), 12 | 40 | 52 | 56 | 64 | 108 | 124)
}

fn le16(b: &[u8]) -> u32 {
    u16::from_le_bytes([b[0], b[1]]) as u32
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// A BMP file.
pub fn decode_with(bytes: &[u8], most_pixels: usize) -> Result<Image, Error> {
    if !is_bmp(bytes) {
        return Err(Error::Bad("not a BMP"));
    }
    let off = le32(&bytes[10..]) as usize;
    let dib = &bytes[14..];
    // the pixels start where the file header says; a broken offset falls back to just after the
    // header and its colours, as most readers do
    dib_at(dib, bytes.get(off..).filter(|_| off >= 14).map(|_| off - 14), most_pixels, false)
}

/// A DIB as an ICO or CUR file holds it: the height counts the colour rows and the AND mask's
/// rows together, and the AND mask (1 bit a pixel, 1 = see-through) follows the colours.
pub(crate) fn decode_icon_dib(dib: &[u8], most_pixels: usize) -> Result<Image, Error> {
    dib_at(dib, None, most_pixels, true)
}

struct Masks {
    m: [u32; 4],
}

impl Masks {
    /// Each channel of a pixel `v` by its mask, made 8 bits as Windows makes it: its bits repeated
    /// (5 bits abcde: abcdeabc), or its top 8 bits when it has more.
    fn get(&self, v: u32, i: usize) -> u8 {
        let m = self.m[i];
        if m == 0 {
            return if i == 3 { 255 } else { 0 };
        }
        widen((v & m) >> m.trailing_zeros(), (m >> m.trailing_zeros()).count_ones())
    }
}

fn dib_at(dib: &[u8], pixels_at: Option<usize>, most_pixels: usize, icon: bool) -> Result<Image, Error> {
    if dib.len() < 12 {
        return Err(Error::Short);
    }
    let size = le32(dib) as usize;
    let (w, h, planes, bits, compression, used) = if size == 12 {
        (le16(&dib[4..]) as i64, le16(&dib[6..]) as i64, le16(&dib[8..]), le16(&dib[10..]), 0, 0)
    } else if size >= 40 && dib.len() >= 40 {
        (le32(&dib[4..]) as i32 as i64, le32(&dib[8..]) as i32 as i64, le16(&dib[12..]), le16(&dib[14..]), le32(&dib[16..]), le32(&dib[32..]) as usize)
    } else {
        return Err(Error::Bad("BMP header"));
    };
    if planes != 1 && planes != 0 {
        return Err(Error::Bad("BMP planes"));
    }
    let top_down = h < 0;
    let mut h = h.unsigned_abs();
    if icon {
        h /= 2; // the colour rows, then the AND mask's
    }
    let w = usize::try_from(w).map_err(|_| Error::Bad("BMP width"))?;
    let h = usize::try_from(h).map_err(|_| Error::Bad("BMP height"))?;
    if w == 0 || h == 0 || w.checked_mul(h).is_none_or(|n| n > most_pixels.min(crate::MOST_PIXELS)) {
        return Err(Error::Bad("BMP size past the limit"));
    }
    // a PNG or a JPEG kept whole (BI_JPEG 4, BI_PNG 5)
    if compression == 4 || compression == 5 {
        let at = pixels_at.unwrap_or(size);
        let inner = dib.get(at..).ok_or(Error::Short)?;
        let limits = crate::Limits { pixels: most_pixels, ..Default::default() };
        let img = crate::decode_with(inner, &limits)?;
        return Ok(img);
    }
    // the colour masks: BI_BITFIELDS (3) and BI_ALPHABITFIELDS (6) in V4/V5 or after a 40-byte header
    let mut masks = match bits {
        16 => Masks { m: [0x7C00, 0x03E0, 0x001F, 0] },
        _ => Masks { m: [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0] },
    };
    let mut table_at = size;
    if compression == 3 || compression == 6 {
        if size >= 52 {
            // a header that says 52 bytes or more but is cut before its masks is short
            let m = dib.get(40..52).ok_or(Error::Short)?;
            masks.m[..3].copy_from_slice(&[le32(m), le32(&m[4..]), le32(&m[8..])]);
            if size >= 56 {
                masks.m[3] = le32(dib.get(52..56).ok_or(Error::Short)?);
            }
        } else {
            let n = if compression == 6 { 4 } else { 3 };
            let m = dib.get(40..40 + 4 * n).ok_or(Error::Short)?;
            for i in 0..n {
                masks.m[i] = le32(&m[4 * i..]);
            }
            table_at += 4 * n;
        }
    }
    if icon && bits == 32 && compression == 0 {
        // an icon's 32-bit DIB carries alpha in its fourth byte
        masks.m[3] = 0xFF00_0000;
    }
    // the colour table: 3 bytes an entry after a core header, 4 after the others
    let entry = if size == 12 { 3 } else { 4 };
    let mut palette = Vec::new();
    if bits <= 8 {
        let n = if used == 0 || used > 1 << bits { 1usize << bits } else { used };
        let end = table_at.checked_add(n * entry).ok_or(Error::Short)?;
        let t = dib.get(table_at..end).or_else(|| dib.get(table_at..)).ok_or(Error::Short)?;
        for c in t.chunks_exact(entry) {
            palette.push([c[2], c[1], c[0], 255]);
        }
        if palette.is_empty() {
            return Err(Error::Bad("BMP with no colours"));
        }
        table_at += n * entry;
    }
    let at = pixels_at.unwrap_or(table_at);
    let data = dib.get(at..).ok_or(Error::Short)?;
    let mut rgba = vec![0u8; w * h * 4];
    // the row a stored row goes to
    let row_of = |r: usize| if top_down { r } else { h - 1 - r };
    match (compression, bits) {
        (1, 8) | (2, 4) => {
            // RLE8 / RLE4: what is not drawn stays see-through (Windows leaves it the background)
            rle(data, w, h, bits, &palette, &mut rgba, &row_of);
        }
        (0, 1 | 2 | 4 | 8) | (0, 16 | 24 | 32) | (3 | 6, 16 | 32) => {
            let stride = (w * bits as usize).div_ceil(32) * 4;
            let need = stride.checked_mul(h).ok_or(Error::Short)?;
            if data.len() < need {
                return Err(Error::Short);
            }
            for r in 0..h {
                let src = &data[r * stride..r * stride + stride];
                let dst = &mut rgba[row_of(r) * w * 4..(row_of(r) + 1) * w * 4];
                match bits {
                    1 | 2 | 4 | 8 => {
                        let per = 8 / bits as usize;
                        for x in 0..w {
                            let byte = src[x / per];
                            let shift = 8 - bits as usize * (x % per + 1);
                            let i = ((byte >> shift) as usize) & ((1 << bits) - 1);
                            // an index past the table: black, as Windows draws it
                            dst[x * 4..x * 4 + 4].copy_from_slice(palette.get(i).unwrap_or(&[0, 0, 0, 255]));
                        }
                    }
                    24 => {
                        for x in 0..w {
                            let p = &src[x * 3..x * 3 + 3];
                            dst[x * 4..x * 4 + 4].copy_from_slice(&[p[2], p[1], p[0], 255]);
                        }
                    }
                    _ => {
                        let n = bits as usize / 8;
                        for x in 0..w {
                            let v = if n == 2 { le16(&src[x * 2..]) } else { le32(&src[x * 4..]) };
                            dst[x * 4..x * 4 + 4].copy_from_slice(&[masks.get(v, 0), masks.get(v, 1), masks.get(v, 2), masks.get(v, 3)]);
                        }
                    }
                }
            }
            // an icon of 32 bits whose alpha is all 0 was made before alpha: its AND mask says
            let no_alpha = icon && bits == 32 && rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
            if no_alpha {
                rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
            }
            if icon && (bits < 32 || no_alpha) {
                // the AND mask: 1 bit a pixel, rows padded to 4 bytes, 1 = see-through
                let mstride = w.div_ceil(32) * 4;
                if let Some(mask) = data.get(need..need + mstride * h) {
                    for r in 0..h {
                        let y = row_of(r);
                        for x in 0..w {
                            if mask[r * mstride + x / 8] >> (7 - x % 8) & 1 == 1 {
                                rgba[(y * w + x) * 4 + 3] = 0;
                            }
                        }
                    }
                }
            }
        }
        _ => return Err(Error::Bad("BMP kind not read here")),
    }
    Ok(Image { width: w, height: h, rgba })
}

/// A value of `bits` bits made 8 bits: repeated when fewer (WIC's BMP and DDS readers do this, so
/// 5-6-5 pixels show as Windows shows them), its top 8 when more.
pub(crate) fn widen(x: u32, bits: u32) -> u8 {
    match bits {
        0 => 0,
        8.. => (x >> (bits - 8)) as u8,
        _ => {
            let (mut out, mut have) = (0u32, 0u32);
            while have < 8 {
                out = out << bits | x;
                have += bits;
            }
            (out >> (have - 8)) as u8
        }
    }
}

/// BI_RLE8 and BI_RLE4 (GDI's run-length encoding): runs of one index (RLE4: two alternating),
/// literal runs padded to 16 bits, end of line, end of bitmap, and a jump. Stops quietly at the
/// end of the data or of the picture.
fn rle(data: &[u8], w: usize, h: usize, bits: u32, palette: &[[u8; 4]], rgba: &mut [u8], row_of: &dyn Fn(usize) -> usize) {
    let (mut x, mut r, mut i) = (0usize, 0usize, 0usize);
    let mut put = |x: usize, r: usize, idx: u8| {
        if x < w && r < h {
            let o = (row_of(r) * w + x) * 4;
            rgba[o..o + 4].copy_from_slice(palette.get(idx as usize).unwrap_or(&[0, 0, 0, 255]));
        }
    };
    while i + 1 < data.len() && r < h {
        let (n, v) = (data[i] as usize, data[i + 1]);
        i += 2;
        if n > 0 {
            for k in 0..n {
                let idx = if bits == 8 { v } else if k % 2 == 0 { v >> 4 } else { v & 15 };
                put(x, r, idx);
                x += 1;
            }
            continue;
        }
        match v {
            0 => {
                x = 0;
                r += 1;
            }
            1 => break,
            2 => {
                let (Some(&dx), Some(&dy)) = (data.get(i), data.get(i + 1)) else { break };
                i += 2;
                x += dx as usize;
                r += dy as usize;
            }
            n => {
                let n = n as usize;
                let bytes = if bits == 8 { n } else { n.div_ceil(2) };
                let Some(lit) = data.get(i..i + bytes) else { break };
                for k in 0..n {
                    let idx = if bits == 8 { lit[k] } else if k % 2 == 0 { lit[k / 2] >> 4 } else { lit[k / 2] & 15 };
                    put(x, r, idx);
                    x += 1;
                }
                i += bytes.div_ceil(2) * 2;
            }
        }
    }
}
