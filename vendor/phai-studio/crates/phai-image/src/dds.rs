//! DDS pictures (DirectDraw Surface, as Microsoft's Direct3D documentation gives the DDS_HEADER,
//! DDS_PIXELFORMAT and DDS_HEADER_DXT10, and its block compression BC1-BC3): the first picture
//! (the largest mipmap of the first face or array slice).
//!
//! Read: BC1 (DXT1), BC2 (DXT2, DXT3), BC3 (DXT4, DXT5), and uncompressed pixels given by masks
//! (RGB, with alpha, luminance) or by their DXGI format (R8G8B8A8, B8G8R8A8, B8G8R8X8) - the kinds
//! Windows' own DDS reader opens. DXT2 and DXT4 hold premultiplied colours, made straight here.

use crate::{Error, Image};

/// Whether `bytes` start as a DDS file.
pub fn is_dds(bytes: &[u8]) -> bool {
    bytes.len() >= 128 && bytes.starts_with(b"DDS ") && le32(&bytes[4..]) == 124
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn le16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

enum Kind {
    Bc1,
    Bc2 { premultiplied: bool },
    Bc3 { premultiplied: bool },
    /// bytes a pixel, then the R, G, B, A masks (A 0: opaque); `grey` takes R's for all three
    Masks { bytes: usize, m: [u32; 4], grey: bool },
}

/// The first picture of a DDS file.
pub fn decode_with(bytes: &[u8], most_pixels: usize) -> Result<Image, Error> {
    if !is_dds(bytes) {
        return Err(Error::Bad("not a DDS"));
    }
    let h = le32(&bytes[12..]) as usize;
    let w = le32(&bytes[16..]) as usize;
    if w == 0 || h == 0 || w.checked_mul(h).is_none_or(|n| n > most_pixels.min(crate::MOST_PIXELS)) {
        return Err(Error::Bad("DDS size past the limit"));
    }
    let pf = &bytes[76..108];
    let (flags, four) = (le32(&pf[4..]), &pf[8..12]);
    let mut at = 128;
    let kind = if flags & 4 != 0 {
        match four {
            b"DXT1" => Kind::Bc1,
            b"DXT2" => Kind::Bc2 { premultiplied: true },
            b"DXT3" => Kind::Bc2 { premultiplied: false },
            b"DXT4" => Kind::Bc3 { premultiplied: true },
            b"DXT5" => Kind::Bc3 { premultiplied: false },
            b"DX10" => {
                let dx = bytes.get(128..148).ok_or(Error::Short)?;
                at = 148;
                match le32(dx) {
                    70..=72 => Kind::Bc1,
                    73..=75 => Kind::Bc2 { premultiplied: false },
                    76..=78 => Kind::Bc3 { premultiplied: false },
                    27..=32 => Kind::Masks { bytes: 4, m: [0xFF, 0xFF00, 0xFF_0000, 0xFF00_0000], grey: false },
                    87 | 90 | 91 => Kind::Masks { bytes: 4, m: [0xFF_0000, 0xFF00, 0xFF, 0xFF00_0000], grey: false },
                    88 | 92 | 93 => Kind::Masks { bytes: 4, m: [0xFF_0000, 0xFF00, 0xFF, 0], grey: false },
                    _ => return Err(Error::Bad("DDS format not read here")),
                }
            }
            _ => return Err(Error::Bad("DDS compression not read here")),
        }
    } else {
        let bits = le32(&pf[12..]) as usize;
        if !matches!(bits, 8 | 16 | 24 | 32) {
            return Err(Error::Bad("DDS pixel size not read here"));
        }
        let alpha = flags & 3 != 0; // DDPF_ALPHAPIXELS or DDPF_ALPHA
        let a = if alpha { le32(&pf[28..]) } else { 0 };
        let grey = flags & 0x2_0000 != 0; // DDPF_LUMINANCE
        let only_alpha = flags & 2 != 0 && flags & 0x40 == 0 && !grey;
        let m = if only_alpha { [0, 0, 0, a] } else { [le32(&pf[16..]), le32(&pf[20..]), le32(&pf[24..]), a] };
        Kind::Masks { bytes: bits / 8, m, grey }
    };
    let data = bytes.get(at..).ok_or(Error::Short)?;
    let mut rgba = vec![0u8; w * h * 4];
    match kind {
        Kind::Masks { bytes: n, m, grey } => {
            let need = w.checked_mul(h).and_then(|p| p.checked_mul(n)).ok_or(Error::Short)?;
            if data.len() < need {
                return Err(Error::Short);
            }
            let get = |v: u32, mask: u32| -> u8 { if mask == 0 { 0 } else { crate::bmp::widen((v & mask) >> mask.trailing_zeros(), (mask >> mask.trailing_zeros()).count_ones()) } };
            for (i, px) in data[..need].chunks_exact(n).enumerate() {
                let mut b = [0u8; 4];
                b[..n].copy_from_slice(px);
                let v = u32::from_le_bytes(b);
                let (r, g, bl) = (get(v, m[0]), get(v, m[1]), get(v, m[2]));
                let a = if m[3] == 0 { 255 } else { get(v, m[3]) };
                let p = if grey { [r, r, r, a] } else { [r, g, bl, a] };
                rgba[i * 4..i * 4 + 4].copy_from_slice(&p);
            }
        }
        _ => {
            let block = if matches!(kind, Kind::Bc1) { 8 } else { 16 };
            let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
            let need = bw.checked_mul(bh).and_then(|n| n.checked_mul(block)).ok_or(Error::Short)?;
            if data.len() < need {
                return Err(Error::Short);
            }
            for by in 0..bh {
                for bx in 0..bw {
                    let b = &data[(by * bw + bx) * block..(by * bw + bx + 1) * block];
                    let mut px = [[0u8; 4]; 16];
                    match kind {
                        Kind::Bc1 => colours(b, true, &mut px),
                        Kind::Bc2 { .. } => {
                            colours(&b[8..], false, &mut px);
                            for (i, p) in px.iter_mut().enumerate() {
                                p[3] = ((b[i / 2] >> (4 * (i % 2))) & 15) * 17;
                            }
                        }
                        _ => {
                            colours(&b[8..], false, &mut px);
                            let a = alphas(&b[..8]);
                            for (p, a) in px.iter_mut().zip(a) {
                                p[3] = a;
                            }
                        }
                    }
                    if matches!(kind, Kind::Bc2 { premultiplied: true } | Kind::Bc3 { premultiplied: true }) {
                        for p in &mut px {
                            let a = p[3] as u32;
                            for c in &mut p[..3] {
                                *c = (*c as u32 * 255 + a / 2).checked_div(a).map_or(0, |v| v.min(255) as u8);
                            }
                        }
                    }
                    for (i, p) in px.iter().enumerate() {
                        let (x, y) = (bx * 4 + i % 4, by * 4 + i / 4);
                        if x < w && y < h {
                            rgba[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(p);
                        }
                    }
                }
            }
        }
    }
    Ok(Image { width: w, height: h, rgba })
}

/// A 5-6-5 colour's three parts and the largest each can be.
fn rgb565(c: u16) -> [u32; 3] {
    [(c >> 11) as u32 & 31, (c >> 5) as u32 & 63, c as u32 & 31]
}

const MOST565: [u32; 3] = [31, 63, 31];

/// `num / den` to the nearest whole number, halves down: Windows' DDS reader rounds so.
fn nearest(num: u32, den: u32) -> u8 {
    let (q, r) = (num / den, num % den);
    (if 2 * r > den { q + 1 } else { q }) as u8
}

/// BC1's colour block: two end colours and 2 bits a pixel. With `three` (BC1 itself) and the first
/// colour not above the second, the third is their middle and the fourth is see-through black.
/// Each colour is worked out from the 5-6-5 parts exactly, then rounded (matching WIC to the pixel).
fn colours(b: &[u8], three: bool, px: &mut [[u8; 4]; 16]) {
    let (c0, c1) = (le16(b), le16(&b[2..]));
    let (a, z) = (rgb565(c0), rgb565(c1));
    let mix = |p: u32, q: u32, d: u32| -> [u8; 4] {
        let c = |i: usize| nearest((a[i] * p + z[i] * q) * 255, d * MOST565[i]);
        [c(0), c(1), c(2), 255]
    };
    let table: [[u8; 4]; 4] = if c0 > c1 || !three {
        [mix(1, 0, 1), mix(0, 1, 1), mix(2, 1, 3), mix(1, 2, 3)]
    } else {
        [mix(1, 0, 1), mix(0, 1, 1), mix(1, 1, 2), [0, 0, 0, 0]]
    };
    let bits = le32(&b[4..]);
    for (i, p) in px.iter_mut().enumerate() {
        *p = table[(bits >> (2 * i) & 3) as usize];
    }
}

/// BC3's alpha block: two end values and 3 bits a pixel; eight steps when the first is above the
/// second, else six and then 0 and 255; the steps rounded to the nearest.
fn alphas(b: &[u8]) -> [u8; 16] {
    let (a0, a1) = (b[0] as u32, b[1] as u32);
    let mut t = [0u8; 8];
    t[0] = a0 as u8;
    t[1] = a1 as u8;
    if a0 > a1 {
        for i in 1..7 {
            t[i + 1] = (((7 - i as u32) * a0 + i as u32 * a1 + 3) / 7) as u8;
        }
    } else {
        for i in 1..5 {
            t[i + 1] = (((5 - i as u32) * a0 + i as u32 * a1 + 2) / 5) as u8;
        }
        t[6] = 0;
        t[7] = 255;
    }
    let mut bits = 0u64;
    for (i, &v) in b[2..8].iter().enumerate() {
        bits |= (v as u64) << (8 * i);
    }
    let mut out = [0u8; 16];
    for (i, o) in out.iter_mut().enumerate() {
        *o = t[(bits >> (3 * i) & 7) as usize];
    }
    out
}
