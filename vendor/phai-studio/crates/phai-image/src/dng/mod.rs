//! DNG, the digital negative (Adobe's Digital Negative Specification 1.7.1.0, September 2023):
//! a camera's raw picture rendered as the file describes it. The raw IFD's samples (raw.rs);
//! OpcodeList1; linearization, black and white levels to linear values of 0 to 1 (chapter 5);
//! OpcodeList2; the colour filter array's mosaic made full colour (demosaic.rs); OpcodeList3
//! (opcode.rs); the default crop; the camera's colours to sRGB by its profile (colour.rs, chapter
//! 6); non-square pixels made square (DefaultScale). The orientation is IFD 0's (`orientation`),
//! for the caller to turn the picture, as with EXIF.
//!
//! What cannot be rendered here (JPEG XL, an opcode not read here and not optional, a staggered
//! CFA, a newer DNG than 1.7.1.0) shows the largest preview the file carries instead, as picture
//! viewers do. Every size is checked against the caller's limit before memory is taken; a broken
//! file gives an [`Error`], never a panic.

mod colour;
mod demosaic;
mod ifd;
mod opcode;
mod raw;

use crate::{Error, Image};
use ifd::{Reader, Tags};

/// A picture of `n` planes, 16 bits each (0 to 65535 for 0.0 to 1.0 once linear), chunky.
struct Planes {
    w: usize,
    h: usize,
    n: usize,
    v: Vec<u16>,
}

/// Whether `bytes` are a DNG: a TIFF whose IFD 0 has DNGVersion.
pub fn is_dng(bytes: &[u8]) -> bool {
    let Some(r) = Reader::new(bytes) else {
        return false;
    };
    r.u32(4)
        .and_then(|at| r.ifd(at as usize).ok())
        .is_some_and(|i| i.tags.contains_key(&50706))
}

/// IFD 0's Orientation (TIFF 6.0 tag 274, required by DNG), 1 to 8; 1 when it is none of them.
pub fn orientation(bytes: &[u8]) -> u8 {
    let Some(r) = Reader::new(bytes) else {
        return 1;
    };
    let Some(i) = r.u32(4).and_then(|at| r.ifd(at as usize).ok()) else {
        return 1;
    };
    let o = Tags { r: &r, ifd: i }.uint(274, 1);
    if (1..=8).contains(&o) {
        o as u8
    } else {
        1
    }
}

/// The picture: the raw rendered, or when that cannot be, the file's largest preview.
pub fn decode_with(bytes: &[u8], most_pixels: usize) -> Result<Image, Error> {
    match render(bytes, most_pixels) {
        Ok(img) => Ok(img),
        Err(e) => preview(bytes, most_pixels).map_err(|_| e),
    }
}

/// The raw picture rendered to sRGB (no preview in its place).
pub fn render(bytes: &[u8], most_pixels: usize) -> Result<Image, Error> {
    let r = Reader::new(bytes).ok_or(Error::Bad("not a TIFF"))?;
    let all = ifd::all(&r);
    let ifd0 = all.first().ok_or(Error::Bad("DNG without IFD 0"))?;
    let version = ifd0.uints(50706);
    if version.len() < 2 {
        return Err(Error::Bad("not a DNG"));
    }
    // a reader does not read a file meant only for a later specification (DNGBackwardVersion)
    let backward = ifd0.uints(50707);
    let back = if backward.len() == 4 {
        backward.clone()
    } else {
        vec![version[0], version[1], 0, 0]
    };
    if back.iter().take(4).fold(0u64, |a, &b| a << 8 | b.min(255)) > 0x0107_0100 {
        return Err(Error::Bad("DNG of a later version than 1.7.1.0"));
    }
    let dng_1_0 = version[0] == 1 && version[1] == 0;
    let raw_ifd = all
        .iter()
        .find(|t| t.uint(254, 0) == 0 && matches!(t.uint(262, 0), 32803 | 34892))
        .ok_or(Error::Bad("DNG without a raw picture"))?;
    let cfa = raw_ifd.uint(262, 0) == 32803;
    let raw = raw::read(raw_ifd, most_pixels, dng_1_0)?;

    // OpcodeList1 on the values as stored
    let list1 = raw_ifd.bytes(51008);
    let ints = match raw.s {
        raw::Samples::Int(v) => {
            let mut p = Planes {
                w: raw.w,
                h: raw.h,
                n: raw.spp,
                v,
            };
            opcode::apply(list1, &mut p, opcode::Stage::One)?;
            Some(p)
        }
        raw::Samples::Float(_) if !list1.is_empty() => {
            return Err(Error::Bad("DNG floating-point raw with OpcodeList1"))
        }
        raw::Samples::Float(f) => {
            let mut img = linear_float(raw_ifd, raw.w, raw.h, raw.spp, &f)?;
            return finish(ifd0, raw_ifd, &mut img, cfa, most_pixels);
        }
    };
    let Some(p) = ints else {
        return Err(Error::Bad("DNG raw"));
    };
    let mut img = linear(raw_ifd, &p, raw.bps)?;
    drop(p);
    finish(ifd0, raw_ifd, &mut img, cfa, most_pixels)
}

/// The active area (ActiveArea: top, left, bottom, right) within a stored picture of `w` × `h`.
fn active(t: &Tags, w: usize, h: usize) -> Result<(usize, usize, usize, usize), Error> {
    let a = t.uints(50829);
    if a.len() != 4 {
        return Ok((0, 0, h, w));
    }
    let (top, left, bottom, right) = (a[0] as usize, a[1] as usize, a[2] as usize, a[3] as usize);
    if top >= bottom || left >= right || bottom > h || right > w {
        return Err(Error::Bad("DNG ActiveArea outside the picture"));
    }
    Ok((top, left, bottom, right))
}

/// Black levels (BlackLevel's repeating pattern, BlackLevelDeltaH and V) and the scale each
/// plane's values take to reach 1.0 at WhiteLevel (chapter 5).
struct Levels {
    rows: usize,
    cols: usize,
    pattern: Vec<f64>,
    dh: Vec<f64>,
    dv: Vec<f64>,
    scale: Vec<f64>,
}

fn levels(t: &Tags, aw: usize, ah: usize, spp: usize, white_default: f64) -> Result<Levels, Error> {
    let dim = t.uints(50713);
    let (rows, cols) = if dim.len() == 2 {
        (
            (dim[0] as usize).clamp(1, 64),
            (dim[1] as usize).clamp(1, 64),
        )
    } else {
        (1, 1)
    };
    let bl = t.reals(50714);
    let need = rows * cols * spp;
    let pattern = if bl.len() == need {
        bl
    } else if bl.len() == spp && rows * cols > 1 {
        (0..need).map(|i| bl[i % spp]).collect()
    } else if let Some(&b) = bl.first() {
        vec![b; need]
    } else {
        vec![0.0; need]
    };
    let (rows, cols) = if pattern.len() == need {
        (rows, cols)
    } else {
        (1, 1)
    };
    let dh = t.reals(50715);
    let dh = if dh.len() == aw { dh } else { vec![0.0; aw] };
    let dv = t.reals(50716);
    let dv = if dv.len() == ah { dv } else { vec![0.0; ah] };
    let max = |v: &[f64]| v.iter().copied().fold(0.0f64, f64::max);
    let (mh, mv) = (max(&dh), max(&dv));
    let wl = t.reals(50717);
    let mut scale = Vec::with_capacity(spp);
    for s in 0..spp {
        let white = wl.get(s).or(wl.first()).copied().unwrap_or(white_default);
        let black = (0..rows * cols)
            .map(|k| pattern[k * spp + s])
            .fold(f64::MIN, f64::max)
            + mh
            + mv;
        if white - black <= 0.0 {
            return Err(Error::Bad("DNG white level at or under its black level"));
        }
        scale.push(65535.0 / (white - black));
    }
    Ok(Levels {
        rows,
        cols,
        pattern,
        dh,
        dv,
        scale,
    })
}

/// Chapter 5 on integer samples: the active area through LinearizationTable, less its black
/// level, scaled to 0 to 65535 (1.0) at the white level, clipped.
fn linear(t: &Tags, p: &Planes, bps: usize) -> Result<Planes, Error> {
    let (top, left, bottom, right) = active(t, p.w, p.h)?;
    let (aw, ah, n) = (right - left, bottom - top, p.n);
    let table: Vec<u16> = t
        .uints(50712)
        .into_iter()
        .take(65536)
        .map(|v| v.min(65535) as u16)
        .collect();
    let lv = levels(t, aw, ah, n, ((1u64 << bps) - 1) as f64)?;
    let mut v = vec![0u16; aw * ah * n];
    for y in 0..ah {
        for x in 0..aw {
            for s in 0..n {
                let raw = p.v[((top + y) * p.w + left + x) * n + s];
                let lin = if table.is_empty() {
                    raw
                } else {
                    table[(raw as usize).min(table.len() - 1)]
                } as f64;
                let black = lv.pattern[((y % lv.rows) * lv.cols + x % lv.cols) * n + s]
                    + lv.dh[x]
                    + lv.dv[y];
                v[(y * aw + x) * n + s] =
                    ((lin - black) * lv.scale[s]).round().clamp(0.0, 65535.0) as u16;
            }
        }
    }
    Ok(Planes { w: aw, h: ah, n, v })
}

/// Chapter 5 on floating-point samples (white 1.0 unless WhiteLevel says).
fn linear_float(t: &Tags, w: usize, h: usize, n: usize, f: &[f32]) -> Result<Planes, Error> {
    let (top, left, bottom, right) = active(t, w, h)?;
    let (aw, ah) = (right - left, bottom - top);
    let lv = levels(t, aw, ah, n, 1.0)?;
    let mut v = vec![0u16; aw * ah * n];
    for y in 0..ah {
        for x in 0..aw {
            for s in 0..n {
                let raw = f[((top + y) * w + left + x) * n + s] as f64;
                let black = lv.pattern[((y % lv.rows) * lv.cols + x % lv.cols) * n + s]
                    + lv.dh[x]
                    + lv.dv[y];
                v[(y * aw + x) * n + s] =
                    ((raw - black) * lv.scale[s]).round().clamp(0.0, 65535.0) as u16;
            }
        }
    }
    Ok(Planes { w: aw, h: ah, n, v })
}

/// From linear values to the finished picture: OpcodeList2, demosaicing, OpcodeList3, the
/// default crop, the colours, the default scale.
fn finish(
    ifd0: &Tags,
    t: &Tags,
    img: &mut Planes,
    cfa: bool,
    most_pixels: usize,
) -> Result<Image, Error> {
    opcode::apply(t.bytes(51009), img, opcode::Stage::Two)?;
    let mut full = if cfa {
        if img.n != 1 {
            return Err(Error::Bad("DNG CFA with more than one sample a pixel"));
        }
        if t.uint(50711, 1) != 1 {
            return Err(Error::Bad("DNG staggered CFA not read here"));
        }
        let dim = t.uints(33421);
        let (rows, cols) = if dim.len() == 2 {
            (dim[0] as usize, dim[1] as usize)
        } else {
            (0, 0)
        };
        let pattern = t.uints(33422);
        if !(1..=8).contains(&rows) || !(1..=8).contains(&cols) || pattern.len() != rows * cols {
            return Err(Error::Bad("DNG CFA pattern"));
        }
        let colours = {
            let c = t.uints(50710);
            if c.is_empty() {
                vec![0, 1, 2]
            } else {
                c
            }
        };
        if colours.len() > 4 {
            return Err(Error::Bad("DNG CFA with more than four colours"));
        }
        let plane: Vec<usize> = pattern
            .iter()
            .map(|c| colours.iter().position(|k| k == c))
            .collect::<Option<_>>()
            .ok_or(Error::Bad("DNG CFA colour not in CFAPlaneColor"))?;
        let cfa = demosaic::Cfa {
            rows,
            cols,
            plane,
            planes: colours.len(),
        };
        let mosaic = std::mem::replace(
            img,
            Planes {
                w: 0,
                h: 0,
                n: 0,
                v: Vec::new(),
            },
        );
        demosaic::demosaic(&mosaic, &cfa)
    } else {
        std::mem::replace(
            img,
            Planes {
                w: 0,
                h: 0,
                n: 0,
                v: Vec::new(),
            },
        )
    };
    opcode::apply(t.bytes(51022), &mut full, opcode::Stage::Three)?;
    // the default crop, within what is left
    let o = t.reals(50719);
    let s = t.reals(50720);
    let (cx, cy) = if o.len() == 2 {
        (o[0].max(0.0) as usize, o[1].max(0.0) as usize)
    } else {
        (0, 0)
    };
    let (cx, cy) = (cx.min(full.w - 1), cy.min(full.h - 1));
    let (cw, ch) = if s.len() == 2 && s[0] >= 1.0 && s[1] >= 1.0 {
        (s[0] as usize, s[1] as usize)
    } else {
        (full.w, full.h)
    };
    let (cw, ch) = (cw.min(full.w - cx), ch.min(full.h - cy));
    let whole = (full.w, full.h);
    let cropped = if (cx, cy, cw, ch) == (0, 0, full.w, full.h) {
        full
    } else {
        let n = full.n;
        let mut v = Vec::with_capacity(cw * ch * n);
        for y in cy..cy + ch {
            v.extend_from_slice(&full.v[(y * full.w + cx) * n..(y * full.w + cx + cw) * n]);
        }
        Planes { w: cw, h: ch, n, v }
    };
    if !matches!(cropped.n, 1 | 3 | 4) {
        return Err(Error::Bad("DNG with a number of colours not read here"));
    }
    let render = colour::render(ifd0, t, cropped.n)?;
    let rgba = render.to_srgb(&cropped, (cx, cy), whole);
    let img = Image {
        width: cropped.w,
        height: cropped.h,
        rgba,
    };
    // DefaultScale: pixels made square
    let sc = t.reals(50718);
    if sc.len() == 2 && sc[0] > 0.0 && sc[1] > 0.0 && (sc[0] - sc[1]).abs() > 1e-6 {
        let (sw, sh) = (
            (img.width as f64 * sc[0]).round() as usize,
            (img.height as f64 * sc[1]).round() as usize,
        );
        if sw > 0
            && sh > 0
            && sw
                .checked_mul(sh)
                .is_some_and(|n| n <= most_pixels.min(crate::MOST_PIXELS))
        {
            return Ok(crate::resize(&img, sw, sh));
        }
    }
    Ok(img)
}

/// The largest preview the file carries (NewSubFileType 1): a JPEG, or 8-bit RGB uncompressed;
/// its colours by PreviewColorSpace (sRGB unless it says grey 2.2, Adobe RGB or ProPhoto).
pub fn preview(bytes: &[u8], most_pixels: usize) -> Result<Image, Error> {
    let r = Reader::new(bytes).ok_or(Error::Bad("not a TIFF"))?;
    let all = ifd::all(&r);
    let mut best: Option<Image> = None;
    let mut space = 0;
    let mut cands: Vec<&Tags> = all.iter().filter(|t| t.uint(254, 0) == 1).collect();
    cands.sort_by_key(|t| std::cmp::Reverse(t.uint(256, 0).saturating_mul(t.uint(257, 0))));
    for t in cands {
        let (w, h) = (t.uint(256, 0) as usize, t.uint(257, 0) as usize);
        if w == 0
            || h == 0
            || w.checked_mul(h)
                .is_none_or(|n| n > most_pixels.min(crate::MOST_PIXELS))
        {
            continue;
        }
        let offsets = t.uints(273);
        let counts = t.uints(279);
        let compression = t.uint(259, 1);
        let got = match compression {
            6 | 7 | 34892 if offsets.len() == 1 && counts.len() == 1 => {
                let (o, c) = (offsets[0] as usize, counts[0] as usize);
                bytes
                    .get(o..o.saturating_add(c))
                    .and_then(|j| crate::jpeg::decode_with(j, most_pixels).ok())
            }
            1 if t.uint(262, 0) == 2 && t.uint(258, 8) == 8 && t.uint(277, 3) >= 3 => {
                let spp = t.uint(277, 3) as usize;
                let mut data = Vec::with_capacity(w * h * spp);
                for (o, c) in offsets.iter().zip(&counts) {
                    if let Some(s) =
                        bytes.get(*o as usize..(*o as usize).saturating_add(*c as usize))
                    {
                        data.extend_from_slice(s);
                    }
                }
                (data.len() >= w * h * spp).then(|| Image {
                    width: w,
                    height: h,
                    rgba: data
                        .chunks_exact(spp)
                        .take(w * h)
                        .flat_map(|p| [p[0], p[1], p[2], 255])
                        .collect(),
                })
            }
            _ => None,
        };
        if let Some(img) = got {
            space = t.uint(50970, 2);
            best = Some(img);
            break;
        }
    }
    let mut img = best.ok_or(Error::Bad("DNG without a preview read here"))?;
    let profile = match space {
        1 => crate::icc::Profile::from_primaries(
            [0.3127, 0.3290],
            [[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]],
            crate::icc::Transfer::Gamma(2.2),
            false,
        ),
        3 => crate::icc::Profile::from_primaries(
            [0.3127, 0.3290],
            [[0.64, 0.33], [0.21, 0.71], [0.15, 0.06]],
            crate::icc::Transfer::Gamma(563.0 / 256.0),
            false,
        ),
        4 => crate::icc::Profile::from_primaries(
            [0.3457, 0.3585],
            [[0.7347, 0.2653], [0.1596, 0.8404], [0.0366, 0.0001]],
            crate::icc::Transfer::Gamma(1.8),
            false,
        ),
        _ => None,
    };
    if let Some(p) = profile {
        crate::icc::Transform::new(&p).apply(&mut img.rgba);
    }
    Ok(img)
}
