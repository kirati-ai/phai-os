//! A DNG raw IFD's samples as stored (DNG 1.7.1.0 chapter 3): strips or tiles, chunky or planar;
//! unsigned integers of 8 to 16 bits (other widths packed big-endian first), or IEEE floating
//! point of 16, 24 or 32 bits; uncompressed, lossless JPEG (7), Deflate (8) with its predictors,
//! or lossy JPEG (34892). Not read here (the file's preview is shown instead): JPEG XL (52546),
//! integers wider than 16 bits, RowInterleaveFactor, ColumnInterleaveFactor and SubTileBlockSize
//! other than 1.

use super::ifd::Tags;
use crate::Error;

pub(super) enum Samples {
    Int(Vec<u16>),
    Float(Vec<f32>),
}

pub(super) struct Raw {
    pub w: usize,
    pub h: usize,
    pub spp: usize,
    pub bps: usize,
    pub s: Samples,
}

/// The raw IFD's samples, chunky (each pixel's samples together), row by row.
pub(super) fn read(t: &Tags, most_pixels: usize, dng_1_0: bool) -> Result<Raw, Error> {
    let w = t.uint(256, 0) as usize;
    let h = t.uint(257, 0) as usize;
    let spp = t.uint(277, 1) as usize;
    let bps = t.uint(258, 8) as usize;
    let float = t.uint(339, 1) == 3;
    if w == 0
        || h == 0
        || w.checked_mul(h)
            .is_none_or(|n| n > most_pixels.min(crate::MOST_PIXELS))
    {
        return Err(Error::Bad("DNG raw size past the limit"));
    }
    if !(1..=4).contains(&spp) {
        return Err(Error::Bad("DNG raw with more than four samples a pixel"));
    }
    if t.uints(258).iter().any(|&b| b as usize != bps) {
        return Err(Error::Bad("DNG raw with samples of different sizes"));
    }
    if (float && !matches!(bps, 16 | 24 | 32)) || (!float && !(1..=16).contains(&bps)) {
        return Err(Error::Bad("DNG raw bits a sample not read here"));
    }
    if t.uint(50975, 1) != 1 || t.uint(52547, 1) != 1 || t.uints(50974).iter().any(|&v| v != 1) {
        return Err(Error::Bad(
            "DNG raw stored interleaved or in sub-tile blocks",
        ));
    }
    let compression = t.uint(259, 1);
    let predictor = t.uint(317, 1);
    let planar = t.uint(284, 1) == 2 && spp > 1;
    let tiled = t.has(322);
    let (tw, th) = if tiled {
        (t.uint(322, 0) as usize, t.uint(323, 0) as usize)
    } else {
        (w, (t.uint(278, h as u64) as usize).clamp(1, h))
    };
    if tw == 0
        || th == 0
        || tw > 1 << 16
        || th > 1 << 20
        || tw.checked_mul(th).is_none_or(|n| n > 1 << 26)
    {
        return Err(Error::Bad("DNG tile size"));
    }
    let (offsets, counts) = if tiled {
        (t.uints(324), t.uints(325))
    } else {
        (t.uints(273), t.uints(279))
    };
    let across = w.div_ceil(tw);
    let down = h.div_ceil(th);
    let per_plane = across * down;
    let pieces = if planar { per_plane * spp } else { per_plane };
    if offsets.len() < pieces || counts.len() < pieces {
        return Err(Error::Bad("DNG raw with too few strips or tiles"));
    }
    let per = if planar { 1 } else { spp };
    let n = w * h * spp;
    let mut s = if float {
        Samples::Float(vec![0.0; n])
    } else {
        Samples::Int(vec![0; n])
    };
    let mut read_any = false;
    for piece in 0..pieces {
        let (plane, p) = (piece / per_plane, piece % per_plane);
        let (px, py) = ((p % across) * tw, (p / across) * th);
        // a strip at the bottom may hold fewer rows than the others
        let rows = if tiled { th } else { th.min(h - py) };
        let (o, c) = (offsets[piece] as usize, counts[piece] as usize);
        let Some(data) = t.r.b.get(o..o.saturating_add(c)) else {
            continue;
        };
        let want = tw * rows * per;
        let got: Result<Samples, Error> = match compression {
            1 => Ok(unpack(data, tw, rows, per, bps, float, t.r.big)),
            7 => crate::ljpeg::decode(data, want, dng_1_0).map(|l| {
                let mut v = l.samples;
                v.resize(want, 0);
                Samples::Int(v)
            }),
            8 | 32946 => {
                let bytes = if float { bps / 8 } else { bps.div_ceil(8) };
                let row_bytes = if bps < 8 || (!float && !bps.is_multiple_of(8)) {
                    (tw * per * bps).div_ceil(8)
                } else {
                    tw * per * bytes
                };
                let need = row_bytes * rows;
                match phai_gzip::unzlib(data, need) {
                    Ok(mut raw) => {
                        raw.resize(need, 0);
                        unpredict(&mut raw, row_bytes, per, bytes, predictor, float, t.r.big)?;
                        // a float predictor leaves the bytes most significant first
                        let big = if matches!(predictor, 3 | 34894 | 34895) {
                            true
                        } else {
                            t.r.big
                        };
                        Ok(unpack(&raw, tw, rows, per, bps, float, big))
                    }
                    Err(_) => continue,
                }
            }
            34892 if !float && bps == 8 => {
                crate::jpeg::decode_as(data, want, false, None).map(|img| {
                    let mut v = Vec::with_capacity(want);
                    for y in 0..rows {
                        for x in 0..tw {
                            for k in 0..per {
                                let px = img
                                    .rgba
                                    .get((y * img.width + x) * 4..)
                                    .filter(|_| x < img.width && y < img.height);
                                v.push(px.map_or(0, |p| p[k.min(2)] as u16));
                            }
                        }
                    }
                    Samples::Int(v)
                })
            }
            _ => return Err(Error::Bad("DNG raw compression not read here")),
        };
        let Ok(got) = got else { continue };
        place(
            &got,
            &mut s,
            Place {
                w,
                h,
                spp,
                per,
                plane,
                planar,
                px,
                py,
                tw,
                rows,
            },
        );
        read_any = true;
    }
    if !read_any {
        return Err(Error::Bad("DNG raw with no strip or tile read"));
    }
    Ok(Raw { w, h, spp, bps, s })
}

struct Place {
    w: usize,
    h: usize,
    spp: usize,
    per: usize,
    plane: usize,
    planar: bool,
    px: usize,
    py: usize,
    tw: usize,
    rows: usize,
}

/// A piece's samples (`tw` × `rows` × `per`) into the picture, what lies past its edges left out.
fn place(piece: &Samples, s: &mut Samples, p: Place) {
    let cols = p.tw.min(p.w.saturating_sub(p.px));
    let rows = p.rows.min(p.h.saturating_sub(p.py));
    for y in 0..rows {
        for x in 0..cols {
            for k in 0..p.per {
                let from = (y * p.tw + x) * p.per + k;
                let to = ((p.py + y) * p.w + p.px + x) * p.spp + if p.planar { p.plane } else { k };
                match (piece, &mut *s) {
                    (Samples::Int(a), Samples::Int(b)) => b[to] = a.get(from).copied().unwrap_or(0),
                    (Samples::Float(a), Samples::Float(b)) => {
                        b[to] = a.get(from).copied().unwrap_or(0.0)
                    }
                    (Samples::Int(a), Samples::Float(b)) => {
                        b[to] = a.get(from).copied().unwrap_or(0) as f32
                    }
                    (Samples::Float(_), Samples::Int(_)) => {}
                }
            }
        }
    }
}

/// Stored rows to samples: each row starts on a byte; widths other than 8 and 16 bits (integers)
/// are packed most significant bit first, whatever the file's byte order (DNG 1.7.1.0 chapter 3,
/// BitsPerSample).
fn unpack(
    data: &[u8],
    tw: usize,
    rows: usize,
    per: usize,
    bps: usize,
    float: bool,
    big: bool,
) -> Samples {
    let n = tw * per;
    if float {
        let b = bps / 8;
        let row_bytes = n * b;
        let mut v = Vec::with_capacity(n * rows);
        for y in 0..rows {
            for i in 0..n {
                let at = y * row_bytes + i * b;
                let Some(s) = data.get(at..at + b) else {
                    v.push(0.0);
                    continue;
                };
                let mut u = 0u32;
                for k in 0..b {
                    let byte = if big { s[k] } else { s[b - 1 - k] };
                    u = u << 8 | byte as u32;
                }
                v.push(match b {
                    2 => half(u as u16),
                    3 => float24(u),
                    _ => f32::from_bits(u),
                });
            }
        }
        return Samples::Float(
            v.into_iter()
                .map(|f| if f.is_finite() { f } else { 0.0 })
                .collect(),
        );
    }
    let mut v = Vec::with_capacity(n * rows);
    match bps {
        8 => {
            for y in 0..rows {
                v.extend((0..n).map(|i| data.get(y * n + i).copied().unwrap_or(0) as u16));
            }
        }
        16 => {
            for y in 0..rows {
                for i in 0..n {
                    let at = (y * n + i) * 2;
                    v.push(match data.get(at..at + 2) {
                        Some(s) if big => u16::from_be_bytes([s[0], s[1]]),
                        Some(s) => u16::from_le_bytes([s[0], s[1]]),
                        None => 0,
                    });
                }
            }
        }
        _ => {
            let row_bytes = (n * bps).div_ceil(8);
            for y in 0..rows {
                let row = data.get(y * row_bytes..).unwrap_or(&[]);
                let mut bit = 0usize;
                for _ in 0..n {
                    let mut u = 0u32;
                    for _ in 0..bps {
                        let b = row.get(bit / 8).map_or(0, |b| (b >> (7 - bit % 8)) & 1);
                        u = u << 1 | b as u32;
                        bit += 1;
                    }
                    v.push(u as u16);
                }
            }
        }
    }
    Samples::Int(v)
}

/// IEEE 754 binary16.
pub(super) fn half(h: u16) -> f32 {
    let s = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let e = (h >> 10) & 31;
    let m = (h & 1023) as f32;
    s * match e {
        0 => m * 2f32.powi(-24),
        31 => 0.0, // infinity and NaN read as nothing
        _ => (1.0 + m / 1024.0) * 2f32.powi(e as i32 - 15),
    }
}

/// Adobe's 24-bit float (Photoshop TIFF technical note 3): sign, 7 exponent bits (bias 63), 16
/// fraction bits.
fn float24(u: u32) -> f32 {
    let s = if u & 0x80_0000 != 0 { -1.0 } else { 1.0 };
    let e = (u >> 16) & 127;
    let m = (u & 0xFFFF) as f32;
    s * match e {
        0 => m * 2f32.powi(-62 - 16),
        127 => 0.0,
        _ => (1.0 + m / 65536.0) * 2f32.powi(e as i32 - 63),
    }
}

/// The Deflate predictors undone (DNG 1.7.1.0 chapter 3, Predictor): horizontal differences of
/// samples one, two or four pixels to the left (2, 34892, 34893); for floats, the bytes of each
/// row put back from their planes after the byte differences are added (3, 34894, 34895; Adobe's
/// TIFF technical note 3).
fn unpredict(
    raw: &mut [u8],
    row_bytes: usize,
    per: usize,
    bytes: usize,
    predictor: u64,
    float: bool,
    big: bool,
) -> Result<(), Error> {
    let step = match predictor {
        1 => return Ok(()),
        2 | 3 => 1,
        34892 | 34894 => 2,
        34893 | 34895 => 4,
        _ => return Err(Error::Bad("DNG predictor not read here")),
    };
    let fp = matches!(predictor, 3 | 34894 | 34895);
    if fp != float || row_bytes == 0 {
        return Err(Error::Bad("DNG predictor for another kind of sample"));
    }
    for row in raw.chunks_exact_mut(row_bytes) {
        if fp {
            // bytes differenced across the whole row, the distance being the pixels' samples
            let d = step * per;
            for i in d..row.len() {
                row[i] = row[i].wrapping_add(row[i - d]);
            }
            // the row holds each byte plane after the other: byte k of value i is at k*n + i
            let n = row.len() / bytes;
            let planes = row.to_vec();
            for i in 0..n {
                for k in 0..bytes {
                    row[i * bytes + k] = planes[k * n + i];
                }
            }
        } else if bytes == 1 {
            let d = step * per;
            for i in d..row.len() {
                row[i] = row[i].wrapping_add(row[i - d]);
            }
        } else if bytes == 2 {
            let d = step * per;
            let n = row.len() / 2;
            for i in d..n {
                let get = |r: &[u8], k: usize| {
                    if big {
                        u16::from_be_bytes([r[2 * k], r[2 * k + 1]])
                    } else {
                        u16::from_le_bytes([r[2 * k], r[2 * k + 1]])
                    }
                };
                let v = get(row, i).wrapping_add(get(row, i - d));
                let b = if big {
                    v.to_be_bytes()
                } else {
                    v.to_le_bytes()
                };
                row[2 * i..2 * i + 2].copy_from_slice(&b);
            }
        } else {
            return Err(Error::Bad("DNG predictor for packed samples"));
        }
    }
    Ok(())
}
