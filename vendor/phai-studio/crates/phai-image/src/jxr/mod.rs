//! JPEG XR (ITU-T T.832 | ISO/IEC 29199-2, the 06/2019 edition), read from the spec: the tag-based
//! file (Annex A) with its primary picture and an alpha picture interleaved or apart, the
//! codestream's headers (clause 8.3-8.6), spatial and frequency order, tiles hard and soft, every
//! band (DC, LP, HP, flexbits), 4:0:0, 4:2:0, 4:2:2, 4:4:4 and YUVK planes, the two levels of
//! transform and overlap (clause 9), and output to 8-bit RGBA from 1, 5, 5-6-5, 8, 10 and 16 bits
//! a sample, grey, RGB, CMYK and n components (9.10); high dynamic range (16-bit half and fixed
//! point, 32-bit float and fixed point, RGBE) as linear light (Annex C) put on the sRGB curve.
//! Checked against what Windows' own JPEG XR codec (WIC) decodes the same files to
//! (tests/jxr.rs; docs/jpeg-xr.md in Phai Studio).
//!
//! YCC output (Y, Cb, Cr as they are) is made RGB by the file's PTM_COLOR_INFO (A.7.21), BT.601
//! at full range when it says nothing. Not read: two components (no meaning given), YCC of
//! constant luminance and ICtCp (BT.2020, BT.2100); each gives an [`Error`].

mod bits;
mod coder;
mod recon;

use crate::hdr::{SrgbCurve, ToneMap};
#[cfg(test)]
use crate::hdr::KNEE;
use crate::{Error, Image};
use bits::Bits;
use coder::*;

/// Whether `bytes` begin as a JPEG XR file (Annex A: "II", 0xBC, version 1) or a bare
/// codestream ("WMPHOTO\0").
pub fn is_jxr(bytes: &[u8]) -> bool {
    (bytes.len() >= 8 && bytes[0] == b'I' && bytes[1] == b'I' && bytes[2] == 0xBC && bytes[3] <= 1) || bytes.starts_with(b"WMPHOTO\0")
}

/// OUTPUT_CLR_FMT (Table 22).
const OUT_YONLY: u32 = 0;
const OUT_YUV420: u32 = 1;
const OUT_YUV422: u32 = 2;
const OUT_YUV444: u32 = 3;
const OUT_CMYK: u32 = 4;
const OUT_CMYKDIRECT: u32 = 5;
const OUT_NCOMPONENT: u32 = 6;
const OUT_RGB: u32 = 7;
const OUT_RGBE: u32 = 8;
/// OUTPUT_BITDEPTH (Table 23).
const BD1WHITE1: u32 = 0;
const BD8: u32 = 1;
const BD16: u32 = 2;
const BD16S: u32 = 3;
const BD16F: u32 = 4;
const BD32S: u32 = 6;
const BD32F: u32 = 7;
const BD5: u32 = 8;
const BD10: u32 = 9;
const BD565: u32 = 10;
const BD1BLACK1: u32 = 15;

/// IMAGE_HEADER (Table 20).
struct Header {
    shape: Shape,
    frequency: bool,
    xfrm: u32,
    index_table: bool,
    trim_flexbits: bool,
    rb_not_swapped: bool,
    premultiplied: bool,
    alpha: bool,
    out_fmt: u32,
    out_bd: u32,
    width: usize,
    height: usize,
    top: usize,
    left: usize,
}

fn header(b: &mut Bits, max_pixels: usize, len: usize) -> Result<Header, Error> {
    if b.u(32)? != 0x574D_5048 || b.u(32)? != 0x4F54_4F00 {
        return Err(Error::Bad("JPEG XR: no WMPHOTO signature"));
    }
    b.u(4)?;
    let hard = b.bit()?;
    b.u(3)?;
    let tiling = b.bit()?;
    let frequency = b.bit()?;
    let xfrm = b.u(3)?;
    let index_table = b.bit()?;
    let overlap = b.u(2)? as u8;
    let short = b.bit()?;
    let _long_word = b.bit()?;
    let windowing = b.bit()?;
    let trim_flexbits = b.bit()?;
    b.u(1)?;
    let rb_not_swapped = b.bit()?;
    let premultiplied = b.bit()?;
    let alpha = b.bit()?;
    let out_fmt = b.u(4)?;
    let out_bd = b.u(4)?;
    let size = if short { 16 } else { 32 };
    let width = b.u(size)? as usize + 1;
    let height = b.u(size)? as usize + 1;
    if overlap == 3 {
        return Err(Error::Bad("JPEG XR: an overlap mode not in the spec"));
    }
    let (mut cols, mut rows) = (Vec::new(), Vec::new());
    if tiling {
        let (nc, nr) = (b.u(12)? as usize, b.u(12)? as usize);
        let tsize = if short { 8 } else { 16 };
        for _ in 0..nc {
            cols.push(b.u(tsize)? as usize);
        }
        for _ in 0..nr {
            rows.push(b.u(tsize)? as usize);
        }
    }
    let (mut top, mut left, mut bottom, mut right) = (0, 0, (16 - height % 16) % 16, (16 - width % 16) % 16);
    if windowing {
        top = b.u(6)? as usize;
        left = b.u(6)? as usize;
        bottom = b.u(6)? as usize;
        right = b.u(6)? as usize;
    }
    let (ew, eh) = (width + left + right, height + top + bottom);
    if ew % 16 != 0 || eh % 16 != 0 {
        return Err(Error::Bad("JPEG XR: a size that is not whole macroblocks"));
    }
    if width.saturating_mul(height) > max_pixels {
        return Err(Error::Bad("JPEG XR: larger than the limit"));
    }
    let (mbw, mbh) = (ew / 16, eh / 16);
    // every macroblock costs at least one bit of every plane, so a small file cannot ask for a
    // large one's memory
    if mbw.saturating_mul(mbh) > len.saturating_mul(8) + 64 {
        return Err(Error::Short);
    }
    let bounds = |sizes: Vec<usize>, total: usize| -> Result<Vec<usize>, Error> {
        let mut at = vec![0];
        for s in sizes {
            let next = at[at.len() - 1] + s;
            if s == 0 || next >= total {
                return Err(Error::Bad("JPEG XR: tiles that do not fit the picture"));
            }
            at.push(next);
        }
        at.push(total);
        Ok(at)
    };
    let shape = Shape { mbw, mbh, tile_x: bounds(cols, mbw)?, tile_y: bounds(rows, mbh)?, hard, overlap };
    Ok(Header { shape, frequency, xfrm, index_table, trim_flexbits, rb_not_swapped, premultiplied, alpha, out_fmt, out_bd, width, height, top, left })
}

/// VLW_ESC (Table 19).
fn vlw_esc(b: &mut Bits) -> Result<u64, Error> {
    let first = b.u(8)?;
    Ok(match first {
        0..=0xFA => (first as u64) << 8 | b.u(8)? as u64,
        0xFB => b.u(32)? as u64,
        0xFC => (b.u(32)? as u64) << 32 | b.u(32)? as u64,
        _ => 0,
    })
}

/// A decoded codestream: its header and planes, the samples in `px` of each.
struct Coded {
    h: Header,
    primary: Plane,
    alpha: Option<Plane>,
}

/// CODED_IMAGE (Table 18) and every tile packet (Tables 38-46).
fn decode_codestream(data: &[u8], max_pixels: usize) -> Result<Coded, Error> {
    let mut b = Bits::new(data);
    let h = header(&mut b, max_pixels, data.len())?;
    let shape = &h.shape;
    let mut p = Plane::header(&mut b, shape, h.out_bd, false)?;
    let mut a = if h.alpha { Some(Plane::header(&mut b, shape, h.out_bd, true)?) } else { None };
    let tiles = (shape.tile_x.len() - 1) * (shape.tile_y.len() - 1);
    let nb = if h.frequency { p.num_bands() } else { 1 };
    let mut offsets = Vec::new();
    if h.index_table {
        if b.u(16)? != 1 {
            return Err(Error::Bad("JPEG XR: no index table start code"));
        }
        for _ in 0..tiles * nb {
            offsets.push(vlw_esc(&mut b)?);
        }
    } else if tiles > 1 || h.frequency {
        return Err(Error::Bad("JPEG XR: tiles or frequency order without an index table"));
    }
    let more = vlw_esc(&mut b)?;
    let base = b.byte().checked_add(usize::try_from(more).map_err(|_| Error::Short)?).ok_or(Error::Short)?;
    b.seek(base)?;
    let cols = shape.tile_x.len() - 1;
    // go to packet `n` (the next one when there is no index table) past its start code
    let start = |b: &mut Bits, n: usize| -> Result<(), Error> {
        if let Some(&off) = offsets.get(n) {
            let at = usize::try_from(off).ok().and_then(|o| base.checked_add(o)).ok_or(Error::Short)?;
            b.seek(at)?;
        }
        if b.u(24)? != 1 {
            return Err(Error::Bad("JPEG XR: a tile packet without its start code"));
        }
        b.u(8)?;
        Ok(())
    };
    let mbs = |n: usize| {
        let (tx, ty) = (n % cols, n / cols);
        (shape.tile_y[ty]..shape.tile_y[ty + 1]).flat_map(move |y| (shape.tile_x[tx]..shape.tile_x[tx + 1]).map(move |x| (tx, ty, x, y)))
    };
    let planes = |p: &mut Plane, a: &mut Option<Plane>, f: &mut dyn FnMut(&mut Plane) -> Result<(), Error>| -> Result<(), Error> {
        f(p)?;
        if let Some(a) = a.as_mut() {
            f(a)?;
        }
        Ok(())
    };
    if !h.frequency {
        for n in 0..tiles {
            start(&mut b, n)?;
            let trim = if h.trim_flexbits { b.u(4)? } else { 0 };
            let tile = n;
            planes(&mut p, &mut a, &mut |q| {
                q.set_trim(trim);
                q.tile_dc(&mut b, tile)?;
                q.tile_lp(&mut b, tile)?;
                q.tile_hp(&mut b, tile)
            })?;
            for (tx, ty, x, y) in mbs(n) {
                let mb = y * shape.mbw + x;
                planes(&mut p, &mut a, &mut |q| {
                    q.lp_qp_index(&mut b, tile, mb)?;
                    q.hp_qp_index(&mut b, tile, mb)?;
                    q.mb_dc(&mut b, shape, tx, ty, x, y)?;
                    if q.bands != DCONLY {
                        q.mb_lp(&mut b, shape, tx, ty, x, y)?;
                        if q.bands != NOHIGHPASS {
                            q.mb_cbphp(&mut b, shape, tx, ty, x, y)?;
                            q.mb_hp(&mut b, shape, tx, ty, x, y, true)?;
                        }
                    }
                    Ok(())
                })?;
            }
            b.align();
        }
    } else {
        for n in 0..tiles {
            start(&mut b, n * nb)?;
            planes(&mut p, &mut a, &mut |q| q.tile_dc(&mut b, n))?;
            for (tx, ty, x, y) in mbs(n) {
                planes(&mut p, &mut a, &mut |q| q.mb_dc(&mut b, shape, tx, ty, x, y))?;
            }
        }
        if nb > 1 {
            for n in 0..tiles {
                start(&mut b, n * nb + 1)?;
                planes(&mut p, &mut a, &mut |q| q.tile_lp(&mut b, n))?;
                for (tx, ty, x, y) in mbs(n) {
                    let mb = y * shape.mbw + x;
                    planes(&mut p, &mut a, &mut |q| {
                        if q.bands != DCONLY {
                            q.lp_qp_index(&mut b, n, mb)?;
                            q.mb_lp(&mut b, shape, tx, ty, x, y)?;
                        }
                        Ok(())
                    })?;
                }
            }
        }
        if nb > 2 {
            for n in 0..tiles {
                start(&mut b, n * nb + 2)?;
                planes(&mut p, &mut a, &mut |q| q.tile_hp(&mut b, n))?;
                for (tx, ty, x, y) in mbs(n) {
                    let mb = y * shape.mbw + x;
                    planes(&mut p, &mut a, &mut |q| {
                        if q.bands != DCONLY && q.bands != NOHIGHPASS {
                            q.hp_qp_index(&mut b, n, mb)?;
                            q.mb_cbphp(&mut b, shape, tx, ty, x, y)?;
                            q.mb_hp(&mut b, shape, tx, ty, x, y, false)?;
                        }
                        Ok(())
                    })?;
                }
            }
        }
        if nb > 3 {
            for n in 0..tiles {
                start(&mut b, n * nb + 3)?;
                let trim = if h.trim_flexbits { b.u(4)? } else { 0 };
                for (_, _, x, y) in mbs(n) {
                    planes(&mut p, &mut a, &mut |q| {
                        q.set_trim(trim);
                        if q.bands == ALL {
                            q.mb_flex(&mut b, x, y)?;
                        }
                        Ok(())
                    })?;
                }
            }
        }
    }
    let flexed = |q: &Plane| !h.frequency || (q.bands == ALL && nb > 3);
    let done = flexed(&p);
    p.finish_hp(done);
    p.reconstruct(shape);
    if let Some(q) = a.as_mut() {
        let done = flexed(q);
        q.finish_hp(done);
        q.reconstruct(shape);
    }
    Ok(Coded { h, primary: p, alpha: a })
}

/// Chroma doubled along rows (`horizontal`) or columns of a `w` x `h` plane. The spec leaves the
/// filter to the decoder (9.10.3.2); Windows' codec, for chroma centred between luma samples
/// (CHROMA_CENTERING 2, what its encoder writes), uses four taps (-2, 9, 28, -3) / 32 and their
/// mirror, edges repeated, which is used here so the pictures are the same; any other centring
/// takes the spec's two taps (Table 180, 181). `shift` is the rounding: 5 for one pass, 0 for a
/// first pass kept at 32 times whose second pass takes 10.
fn upsample(v: &[i32], w: usize, h: usize, horizontal: bool, center: u8, shift: u32) -> Vec<i32> {
    const H: [[i64; 4]; 5] = [[4, 4, 0, 8], [5, 3, 1, 7], [6, 2, 2, 6], [7, 1, 3, 5], [8, 0, 4, 4]];
    let k = H[center.min(4) as usize];
    let (ow, oh) = if horizontal { (w * 2, h) } else { (w, h * 2) };
    let mut out = vec![0i32; ow * oh];
    let (len, lines) = if horizontal { (w, h) } else { (h, w) };
    let round: i64 = if shift == 0 { 0 } else { 1 << (shift - 1) };
    for line in 0..lines {
        let at = |i: isize| {
            let i = i.clamp(0, len as isize - 1) as usize;
            if horizontal {
                v[line * w + i] as i64
            } else {
                v[i * w + line] as i64
            }
        };
        for i in 0..len {
            let j = i as isize;
            let (a, b) = if center == 2 {
                (
                    (-2 * at(j - 2) + 9 * at(j - 1) + 28 * at(j) - 3 * at(j + 1) + round) >> shift,
                    (-3 * at(j - 1) + 28 * at(j) + 9 * at(j + 1) - 2 * at(j + 2) + round) >> shift,
                )
            } else {
                // the spec's filter is in eighths: as 32ths, the same rounding
                (((k[2] * at(j - 1) + k[3] * at(j)) * 4 + round) >> shift, ((k[0] * at(j) + k[1] * at(j + 1)) * 4 + round) >> shift)
            };
            let (a, b) = (a.clamp(i32::MIN as i64, i32::MAX as i64) as i32, b.clamp(i32::MIN as i64, i32::MAX as i64) as i32);
            if horizontal {
                out[line * ow + 2 * i] = a;
                out[line * ow + 2 * i + 1] = b;
            } else {
                out[2 * i * ow + line] = a;
                out[(2 * i + 1) * ow + line] = b;
            }
        }
    }
    out
}

/// The output formatting (9.10) of every sample of a plane's window, at the output's own
/// depth: grey (one channel), RGB (three), CMYK (four, from YUVK) or RGBE (three mantissas and
/// their exponent). Half, float and fixed point samples are their bits (a sign in the top one).
fn format(q: &mut Plane, h: &Header, out_fmt: u32, out_bd: u32) -> Result<Vec<Vec<u32>>, Error> {
    let supported = matches!(out_bd, BD1WHITE1 | BD8 | BD16 | BD16S | BD16F | BD32S | BD32F | BD5 | BD10 | BD565 | BD1BLACK1);
    if !supported || (out_fmt == OUT_RGBE && out_bd != BD8) {
        return Err(Error::Bad("JPEG XR: an output bit depth not in the spec"));
    }
    // 9.10.3: chroma to the size of luma, for RGB and for YCC too (shown as RGB in the end)
    let whole = matches!(out_fmt, OUT_RGB | OUT_RGBE | OUT_YUV420 | OUT_YUV422 | OUT_YUV444);
    if whole && (q.fmt == YUV420 || q.fmt == YUV422) {
        for c in [1, 2] {
            let (w, h) = (q.pw[c], q.ph[c]);
            if q.fmt == YUV420 {
                // vertically first (Table 178), kept at 32 times, rounded once after both
                let tall = upsample(&q.px[c], w, h, false, q.center_y, 0);
                q.px[c] = upsample(&tall, w, h * 2, true, q.center_x, 10);
                q.ph[c] = h * 2;
            } else {
                q.px[c] = upsample(&q.px[c], w, h, true, q.center_x, 5);
            }
            q.pw[c] = w * 2;
        }
    }
    let comps = match (out_fmt, q.fmt) {
        (OUT_YONLY, YONLY | YUV420 | YUV422 | YUV444) => 1,
        // YCC given as it is (Y, Cb, Cr; chroma 0 from grey), made RGB by PTM_COLOR_INFO
        (OUT_YUV420 | OUT_YUV422 | OUT_YUV444, YONLY | YUV420 | YUV422 | YUV444) => 3,
        (OUT_RGB, YONLY | YUV420 | YUV422 | YUV444) => 3,
        (OUT_RGBE, YUV420 | YUV422 | YUV444) => 4,
        (OUT_CMYK | OUT_CMYKDIRECT, YUVK) => 4,
        // n components without a profile (Annex C): one grey, three RGB, a fourth K (CMYK, as
        // Windows takes them); past four not shown
        (OUT_NCOMPONENT, NCOMPONENT) if q.nc != 2 => q.nc.min(4),
        _ => return Err(Error::Bad("JPEG XR: a colour format not read here (YCC or n-component output)")),
    };
    // RGB of 5, 5-6-5 and 10 bits is B, G, R unless the header says otherwise (Table 185)
    let swapped = out_fmt == OUT_RGB && matches!(out_bd, BD5 | BD565 | BD10) && !h.rb_not_swapped;
    // AddBias, ComputeScaling, PostscalingProcess, clipping (Tables 188-198), for each channel
    let scale = if q.scaled { 3 } else { 0 };
    // RGBE takes no bias (Table 188), the others 0 past 16 bits
    let mut bias: i64 = match out_bd {
        _ if out_fmt == OUT_RGBE => 0,
        BD5 => 1 << 4,
        BD565 => 1 << 5,
        BD8 => 1 << 7,
        BD10 => 1 << 9,
        BD16 => 1 << 15,
        _ => 0,
    };
    if out_bd == BD16 {
        bias >>= q.shift_bits;
    }
    let round = match (q.scaled, out_bd) {
        (false, _) => 0,
        (true, BD1WHITE1 | BD1BLACK1 | BD16) => 4,
        _ => 3,
    };
    let channel = |c: usize| -> (i64, u32, i64) {
        let add = match (out_fmt, c) {
            (OUT_CMYK, 3) => -((bias >> 1) << scale),
            (OUT_CMYK, _) => (bias >> 1) << scale,
            _ => bias << scale,
        };
        // after the swap channel 1 is still green, the 6 bits of 5-6-5
        let high = match out_bd {
            _ if out_fmt == OUT_RGBE => 255,
            BD1WHITE1 | BD1BLACK1 => 1,
            BD565 if c == 1 => 63,
            BD5 | BD565 => 31,
            BD8 => 255,
            BD10 => 1023,
            _ => 65535,
        };
        (add + round, scale + (out_bd == BD565 && c != 1) as u32, high)
    };
    let ch: Vec<(i64, u32, i64)> = (0..if out_fmt == OUT_RGBE { 3 } else { comps }).map(channel).collect();
    let w0 = q.pw[0];
    let mut result = vec![Vec::with_capacity(h.width * h.height); comps];
    for y in h.top..h.top + h.height {
        for x in h.left..h.left + h.width {
            let i = y * w0 + x;
            let s = |c: usize| q.px[c][i] as i64;
            let mut v: [i64; 4] = match (out_fmt, q.fmt) {
                (OUT_YONLY, _) => [s(0), 0, 0, 0],
                (OUT_YUV420 | OUT_YUV422 | OUT_YUV444, YONLY) => [s(0), 0, 0, 0],
                (OUT_YUV420 | OUT_YUV422 | OUT_YUV444, _) => [s(0), s(1), s(2), 0],
                (OUT_RGB, YONLY) => [s(0), s(0), s(0), 0],
                (OUT_RGB | OUT_RGBE, _) => {
                    // InvColorFmtConvert2 (Table 185)
                    let t = -s(1);
                    let g = s(0) - (t >> 1);
                    let r = t + g - ((s(2) + 1) >> 1);
                    [r, g, s(2) + r, 0]
                }
                (OUT_CMYK, _) => {
                    // InvColorFmtConvert3 (Table 186)
                    let k = s(3) + (s(0) >> 1);
                    let m = k - s(0) - (s(1) >> 1);
                    let c = s(1) + m + (s(2) >> 1);
                    [c, m, c - s(2), k]
                }
                (OUT_NCOMPONENT, _) => [s(0), if comps > 1 { s(1) } else { 0 }, if comps > 2 { s(2) } else { 0 }, if comps > 3 { s(3) } else { 0 }],
                _ => [s(1), s(2), s(3), s(0)],
            };
            if swapped {
                v.swap(0, 2);
            }
            if out_fmt == OUT_RGBE {
                let x: Vec<i64> = ch.iter().enumerate().map(|(c, &(add, shift, _))| (v[c] + add) >> shift).collect();
                for (c, e) in rgbe([x[0], x[1], x[2]]).into_iter().enumerate() {
                    result[c].push(e.clamp(0, 255) as u32);
                }
                continue;
            }
            for (c, &(add, shift, high)) in ch.iter().enumerate() {
                let x = (v[c] + add) >> shift;
                // PostscalingProcess and clipping (Tables 190-195)
                let out = match out_bd {
                    BD16 => (x << q.shift_bits).clamp(0, 65535) as u32,
                    BD16S => (x << q.shift_bits).clamp(-32768, 32767) as i16 as u16 as u32,
                    BD32S => (x << q.shift_bits).clamp(i32::MIN as i64, i32::MAX as i64) as i32 as u32,
                    BD16F => ((x < 0) as u32) << 15 | x.unsigned_abs().min(32767) as u32,
                    BD32F => float_bits(x, q.len_mantissa, q.exp_bias),
                    _ => x.clamp(0, high) as u32,
                };
                result[c].push(out);
            }
        }
    }
    // the samples are not needed again: their memory goes back before the caller's is taken
    q.px = Vec::new();
    Ok(result)
}

/// PostScalingFl for 32 bits (Table 192): a sample as the bits of an IEEE 754 single, from a
/// mantissa of `lm` bits (1 to 23) and an exponent biased by `bias`.
fn float_bits(x: i64, lm: u32, bias: i64) -> u32 {
    let sign = ((x < 0) as u32) << 31;
    let x = x.unsigned_abs().min(i64::MAX as u64) as i64;
    let one = 1i64 << lm;
    let mut e = x >> lm;
    let mut m = (x & (one - 1)) | one;
    if e == 0 {
        m ^= one;
        e = 1;
    }
    e = e - bias + 127;
    while m < one && e > 1 && m > 0 {
        e -= 1;
        m <<= 1;
    }
    if m < one {
        e = 0;
    } else {
        m ^= one;
    }
    // past what a single holds (a codestream may say so): infinity, or the smallest kept
    if e >= 255 {
        return sign | 0x7F80_0000;
    }
    if e < 0 {
        return sign;
    }
    sign | (e as u32) << 23 | (m as u32) << (23 - lm)
}

/// PostScalingF2 (Table 193): R, G, B as RGBE, three mantissas sharing the largest exponent.
fn rgbe(x: [i64; 3]) -> [i64; 4] {
    let mut out = [0i64; 4];
    let mut e = [0i64; 3];
    for c in 0..3 {
        (out[c], e[c]) = if x[c] <= 0 {
            (0, 0)
        } else if (x[c] >> 7) > 1 {
            ((x[c] & 0x7F) + 128, x[c] >> 7)
        } else {
            (x[c], 1)
        };
    }
    out[3] = e[0].max(e[1]).max(e[2]);
    for c in 0..3 {
        if out[3] > e[c] {
            // a shift past 63 leaves nothing
            let shift = (out[3] - e[c] + 1).min(63);
            out[c] = (2 * out[c] + 1) >> shift;
        }
    }
    out
}

/// How Y, Cb, Cr are made R', G', B' (A.7.21.3, A.7.21.5): MATRIX_COEFFICIENTS and
/// FULL_RANGE_FLAG of PTM_COLOR_INFO. Without them, or "unspecified": Rec. ITU-R BT.601 at full
/// range, as JPEG's JFIF. R', G', B' are shown as they are (no colour management).
#[derive(Clone, Copy)]
struct Matrix {
    kr: f32,
    kb: f32,
    cgco: bool,
    full: bool,
}

impl Matrix {
    fn of(ptm: Option<[u8; 4]>) -> Result<Matrix, Error> {
        let (m, full) = ptm.map_or((2, true), |p| (p[2], p[3] & 1 != 0));
        let (kr, kb) = match m {
            1 => (0.2126, 0.0722),
            4 => (0.30, 0.11),
            7 => (0.212, 0.087),
            9 => (0.2627, 0.0593),
            8 => (0.0, 0.0),
            10 | 14 => return Err(Error::Bad("JPEG XR: YCC of constant luminance or ICtCp (BT.2020, BT.2100), not shown here")),
            // 5 and 6 are BT.601; 2 unspecified, 0 not allowed, the rest reserved
            _ => (0.299, 0.114),
        };
        Ok(Matrix { kr, kb, cgco: m == 8, full })
    }

    /// Three planes of Y, Cb, Cr at `bd` as 8-bit R, G, B.
    fn rgb(self, s: &[Vec<u32>], bd: u32) -> Result<Vec<Vec<u8>>, Error> {
        let (white, signed) = match bd {
            BD8 => (256.0f32, false),
            BD10 => (1024.0, false),
            BD16 => (65536.0, false),
            BD16S => (65536.0, true),
            _ => return Err(Error::Bad("JPEG XR: YCC at a bit depth with no meaning given (A.7.21.5)")),
        };
        // as unsigned: BD16S's black is -white/2 and its chroma 0 (baseOffset, chromaOffset)
        let at = |v: u32| if signed { v as u16 as i16 as f32 + white / 2.0 } else { v as f32 };
        let full = self.full;
        // a sample of R', G', B' or Y as 0 to 1; a chroma sample as -0.5 to 0.5
        let light = |v: f32| if full { v / (white - 1.0) } else { (v * 256.0 / white - 16.0) / 219.0 };
        let colour = |v: f32| if full { (v - white / 2.0) / (white - 1.0) } else { (v * 256.0 / white - 128.0) / 224.0 };
        let to8 = |e: f32| (e.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let n = s[0].len();
        let mut out = vec![Vec::with_capacity(n), Vec::with_capacity(n), Vec::with_capacity(n)];
        for i in 0..n {
            let (y, cb, cr) = (at(s[0][i]), at(s[1][i]), at(s[2][i]));
            let (r, g, b) = if self.cgco {
                // the inverse A.7.21.5 gives for YCgCo, then each as R', G', B'
                let (cg, co) = (cb - white / 2.0, cr - white / 2.0);
                let t = y - cg;
                (light(t + co), light(y + cg), light(t - co))
            } else {
                let (ey, pb, pr) = (light(y), colour(cb), colour(cr));
                let r = ey + 2.0 * (1.0 - self.kr) * pr;
                let b = ey + 2.0 * (1.0 - self.kb) * pb;
                (r, (ey - self.kr * r - self.kb * b) / (1.0 - self.kr - self.kb), b)
            };
            out[0].push(to8(r));
            out[1].push(to8(g));
            out[2].push(to8(b));
        }
        Ok(out)
    }
}

fn is_hdr(bd: u32) -> bool {
    matches!(bd, BD16S | BD16F | BD32S | BD32F)
}

/// A high dynamic range sample's value (Annex C): fixed point s2.13 or s7.24, half or single.
fn linear(s: u32, bd: u32) -> f32 {
    match bd {
        BD16S => s as u16 as i16 as f32 / 8192.0,
        BD32S => s as i32 as f32 / 16_777_216.0,
        BD16F => half(s as u16),
        _ => f32::from_bits(s),
    }
}

/// IEEE 754 half precision as a single.
fn half(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let (e, m) = ((h >> 10) & 31, (h & 1023) as f32);
    sign * match e {
        0 => m * f32::powi(2.0, -24),
        31 if m == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1.0 + m / 1024.0) * f32::powi(2.0, e as i32 - 15),
    }
}

/// A sample of `out_bd` bits (green's of 5-6-5 when `green`) as 8 bits.
fn to8(v: u32, out_bd: u32, green: bool) -> u8 {
    match out_bd {
        BD1WHITE1 | BD1BLACK1 => (v * 255) as u8,
        BD565 if green => (v << 2 | v >> 4) as u8,
        BD5 | BD565 => (v << 3 | v >> 2) as u8,
        BD10 => (v >> 2) as u8,
        // the high byte, as Windows' codec gives it (checked: every sample of an RGB48 file)
        BD16 => (v >> 8) as u8,
        _ => v as u8,
    }
}

/// The samples of a JPEG XR picture at its own bit depth, before they are made 8 bits: one
/// list per channel (grey; R, G, B; or C, M, Y, K), the window only, alpha not included. For
/// tests that compare them with another decoder's (tests/jxr.rs).
#[doc(hidden)]
pub fn samples(bytes: &[u8]) -> Result<Vec<Vec<u32>>, Error> {
    let file = container(bytes)?;
    let (off, len) = file.image;
    let mut coded = decode_codestream(&bytes[off..off + len], crate::MOST_PIXELS)?;
    let (fmt, bd) = (coded.h.out_fmt, coded.h.out_bd);
    format(&mut coded.primary, &coded.h, fmt, bd)
}

/// The tags of the file's first IFD (Annex A) this reader uses.
struct Container {
    image: (usize, usize),
    alpha: Option<(usize, usize)>,
    premultiplied: bool,
    xfrm: Option<u32>,
    /// PTM_COLOR_INFO (A.7.21): primaries, transfer, matrix, full range
    ptm: Option<[u8; 4]>,
}

fn container(bytes: &[u8]) -> Result<Container, Error> {
    let u16le = |at: usize| bytes.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize).ok_or(Error::Short);
    let u32le = |at: usize| bytes.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize).ok_or(Error::Short);
    let ifd = u32le(4)?;
    let count = u16le(ifd)?;
    let (mut image, mut image_len, mut alpha, mut alpha_len) = (None, None, None, None);
    let (mut premultiplied, mut xfrm, mut ptm) = (false, None, None);
    for i in 0..count {
        let e = ifd + 2 + 12 * i;
        let (tag, kind, n) = (u16le(e)?, u16le(e + 2)?, u32le(e + 4)?);
        let value = match kind {
            1 | 6 | 7 if n <= 4 => bytes.get(e + 8).copied().ok_or(Error::Short)? as usize,
            3 | 8 => u16le(e + 8)?,
            _ => u32le(e + 8)?,
        };
        match tag {
            0xBC01 => {
                // PIXEL_FORMAT (Table A.6): its last byte names it; the premultiplied ones
                let at = value;
                let last = *bytes.get(at + 15).ok_or(Error::Short)?;
                premultiplied = matches!(last, 0x10 | 0x17 | 0x1A);
            }
            0xBC02 => xfrm = Some(value as u32),
            // four bytes, in the entry itself
            0xBC05 if kind == 1 && n == 4 => ptm = bytes.get(e + 8..e + 12).map(|p| [p[0], p[1], p[2], p[3]]),
            0xBCC0 => image = Some(value),
            0xBCC1 => image_len = Some(value),
            0xBCC2 => alpha = Some(value),
            0xBCC3 => alpha_len = Some(value),
            _ => {}
        }
    }
    let span = |off: Option<usize>, len: Option<usize>| -> Option<(usize, usize)> {
        let off = off?;
        let len = len.unwrap_or(bytes.len().saturating_sub(off));
        (off < bytes.len()).then(|| (off, len.min(bytes.len() - off)))
    };
    let image = span(image, image_len).ok_or(Error::Bad("JPEG XR: no picture in the file"))?;
    Ok(Container { image, alpha: span(alpha, alpha_len), premultiplied, xfrm, ptm })
}

/// The ICC profile of the file's first IFD (tag 0x8773, A.7.22), whole.
pub fn icc(bytes: &[u8]) -> Option<Vec<u8>> {
    if !is_jxr(bytes) {
        return None;
    }
    let u16le = |at: usize| bytes.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as usize);
    let u32le = |at: usize| bytes.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize);
    let ifd = u32le(4)?;
    (0..u16le(ifd)?).find_map(|i| {
        let e = ifd + 2 + 12 * i;
        if u16le(e)? != 0x8773 || !matches!(u16le(e + 2)?, 1 | 7) {
            return None;
        }
        let n = u32le(e + 4)?;
        let at = if n <= 4 { e + 8 } else { u32le(e + 8)? };
        bytes.get(at..at.checked_add(n)?).map(|p| p.to_vec())
    })
}

/// How light past white (high dynamic range) is made 8 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hdr {
    /// The highlights rolled off into white by the picture's own brightest ([`ToneMap`]); a
    /// picture no brighter than white is as [`Hdr::Clip`] gives it.
    ToneMap,
    /// Past white is white (as Windows shows grey, 3-channel half, fixed point and RGBE).
    Clip,
}

/// Reads a JPEG XR file (or a bare codestream) of at most `max_pixels` pixels, its high dynamic
/// range tone mapped.
pub fn decode_with(bytes: &[u8], max_pixels: usize) -> Result<Image, Error> {
    decode_hdr(bytes, max_pixels, Hdr::ToneMap)
}

/// [`decode_with`], high dynamic range made 8 bits as `hdr` says.
pub fn decode_hdr(bytes: &[u8], max_pixels: usize, hdr_as: Hdr) -> Result<Image, Error> {
    let bare = bytes.starts_with(b"WMPHOTO\0");
    let file = if bare {
        Container { image: (0, bytes.len()), alpha: None, premultiplied: false, xfrm: None, ptm: None }
    } else {
        container(bytes)?
    };
    let (off, len) = file.image;
    let mut coded = decode_codestream(&bytes[off..off + len], max_pixels)?;
    let ycc = matches!(coded.h.out_fmt, OUT_YUV420 | OUT_YUV422 | OUT_YUV444);
    let matrix = if ycc { Some(Matrix::of(file.ptm)?) } else { None };
    let h = &coded.h;
    let (w, ht) = (h.width, h.height);
    let bd = h.out_bd;
    let samples = format(&mut coded.primary, h, h.out_fmt, bd)?;
    // high dynamic range: linear light, 1.0 the white (scRGB, Annex C), made 8 bits at the end
    let hdr = !ycc && (is_hdr(bd) || h.out_fmt == OUT_RGBE);
    let (ch, light): (Vec<Vec<u8>>, Vec<Vec<f32>>) = if let Some(m) = matrix {
        (m.rgb(&samples, bd)?, Vec::new())
    } else if h.out_fmt == OUT_RGBE {
        let (r, g, b, e) = (&samples[0], &samples[1], &samples[2], &samples[3]);
        let unpack = |m: &Vec<u32>| m.iter().zip(e).map(|(&m, &e)| if e == 0 { 0.0 } else { m as f32 * f32::powi(2.0, e as i32 - 136) }).collect();
        (Vec::new(), vec![unpack(r), unpack(g), unpack(b)])
    } else if hdr {
        (Vec::new(), samples.into_iter().map(|v| v.into_iter().map(|s| linear(s, bd)).collect()).collect())
    } else {
        (samples.into_iter().enumerate().map(|(c, v)| v.into_iter().map(|s| to8(s, bd, c == 1)).collect()).collect(), Vec::new())
    };
    // alpha as 8 bits, and as it is (0 to 1) when it is HDR, to take premultiplied light apart
    let mut alpha = None;
    let mut alpha_light: Option<Vec<f32>> = None;
    let mut take_alpha = |a: Vec<u32>, bd: u32| {
        if is_hdr(bd) {
            let l: Vec<f32> = a.into_iter().map(|s| linear(s, bd).clamp(0.0, 1.0)).collect();
            alpha = Some(l.iter().map(|&v| (v * 255.0 + 0.5) as u8).collect::<Vec<u8>>());
            alpha_light = Some(l);
        } else {
            alpha = Some(a.into_iter().map(|s| to8(s, bd, false)).collect::<Vec<u8>>());
        }
    };
    if let Some(a) = coded.alpha.as_mut() {
        take_alpha(format(a, h, OUT_YONLY, bd)?.remove(0), bd);
    } else if let Some((aoff, alen)) = file.alpha {
        let mut ac = decode_codestream(&bytes[aoff..aoff + alen], max_pixels)?;
        if (ac.h.width, ac.h.height) != (w, ht) {
            return Err(Error::Bad("JPEG XR: an alpha picture of another size"));
        }
        let bd = ac.h.out_bd;
        take_alpha(format(&mut ac.primary, &ac.h, OUT_YONLY, bd)?.remove(0), bd);
    }
    let premultiplied = file.premultiplied || coded.h.premultiplied;
    let mut rgba = vec![0u8; w * ht * 4];
    if hdr {
        let mut light = light;
        if light.len() == 1 {
            light = vec![light[0].clone(), light[0].clone(), light.remove(0)];
        }
        // premultiplied light taken apart first: what is tone mapped is the colour itself
        if premultiplied {
            for i in 0..w * ht {
                let a = alpha.as_ref().map_or(255, |a| a[i]);
                let al = alpha_light.as_ref().map_or(a as f32 / 255.0, |l| l[i]);
                if a != 255 {
                    for p in light.iter_mut() {
                        p[i] = if al <= 0.0 { 0.0 } else { p[i] / al };
                    }
                }
            }
        }
        let map = match hdr_as {
            Hdr::ToneMap => ToneMap::of(&light),
            Hdr::Clip => None,
        };
        let curve = SrgbCurve::new();
        for i in 0..w * ht {
            let a = alpha.as_ref().map_or(255, |a| a[i]);
            let mut c = [light[0][i], light[1][i], light[2][i]];
            if let Some(m) = map {
                m.apply(&mut c);
            }
            rgba[i * 4..i * 4 + 4].copy_from_slice(&[curve.encode(c[0]), curve.encode(c[1]), curve.encode(c[2]), a]);
        }
        let img = Image { width: w, height: ht, rgba };
        let xfrm = if bare { coded.h.xfrm } else { file.xfrm.unwrap_or(0) };
        return Ok(orient(img, xfrm));
    }
    for i in 0..w * ht {
        let (r, g, b) = match ch.len() {
            1 => (ch[0][i], ch[0][i], ch[0][i]),
            3 => (ch[0][i], ch[1][i], ch[2][i]),
            _ => {
                // CMYK without a profile, as TIFF's: each colour taken from white, then black
                let k = 255 - ch[3][i] as u32;
                let f = |c: u8| (((255 - c as u32) * k + 127) / 255) as u8;
                (f(ch[0][i]), f(ch[1][i]), f(ch[2][i]))
            }
        };
        let a = alpha.as_ref().map_or(255, |a| a[i]);
        let un = |c: u8| -> u8 {
            if !premultiplied || a == 255 {
                c
            } else if a == 0 {
                0
            } else {
                // by a reciprocal, as Windows' codec does (every sample of a PBGRA file the same)
                ((c as u32 * ((255 << 16) / a as u32)) >> 16).min(255) as u8
            }
        };
        rgba[i * 4..i * 4 + 4].copy_from_slice(&[un(r), un(g), un(b), a]);
    }
    let img = Image { width: w, height: ht, rgba };
    // in a file only its SPATIAL_XFRM_PRIMARY counts, the codestream's is ignored (A.7.19)
    let xfrm = if bare { coded.h.xfrm } else { file.xfrm.unwrap_or(0) };
    Ok(orient(img, xfrm))
}

/// SPATIAL_XFRM (Table 21): turned a quarter clockwise, then flipped across and down.
fn orient(img: Image, xfrm: u32) -> Image {
    let (rcw, flip_h, flip_v) = (xfrm & 4 != 0, xfrm & 2 != 0, xfrm & 1 != 0);
    if xfrm == 0 || xfrm > 7 {
        return img;
    }
    let (w, h) = (img.width, img.height);
    let (ow, oh) = if rcw { (h, w) } else { (w, h) };
    let mut rgba = vec![0u8; img.rgba.len()];
    for y in 0..h {
        for x in 0..w {
            let (mut nx, mut ny) = if rcw { (h - 1 - y, x) } else { (x, y) };
            if flip_h {
                nx = ow - 1 - nx;
            }
            if flip_v {
                ny = oh - 1 - ny;
            }
            let (s, d) = ((y * w + x) * 4, (ny * ow + nx) * 4);
            rgba[d..d + 4].copy_from_slice(&img.rgba[s..s + 4]);
        }
    }
    Image { width: ow, height: oh, rgba }
}


#[cfg(test)]
mod ycc_tests {
    use super::*;

    fn one(m: Matrix, bd: u32, y: u32, cb: u32, cr: u32) -> [u8; 3] {
        let p = m.rgb(&[vec![y], vec![cb], vec![cr]], bd).unwrap();
        [p[0][0], p[1][0], p[2][0]]
    }

    #[test]
    fn ycc_as_rgb_by_its_matrix_and_range() {
        // no PTM_COLOR_INFO: BT.601, full range
        let jfif = Matrix::of(None).unwrap();
        assert_eq!(one(jfif, BD8, 255, 128, 128), [255, 255, 255]);
        assert_eq!(one(jfif, BD8, 0, 128, 128), [0, 0, 0]);
        // JFIF's red (Y 76, Cb 85, Cr 255)
        let red = one(jfif, BD8, 76, 85, 255);
        assert!(red[0] >= 253 && red[1] <= 1 && red[2] <= 1, "{red:?}");
        // BT.709 at limited range (matrix 1, flag 0): 16 is black, 235 white, 240 the most red
        let bt709 = Matrix::of(Some([1, 1, 1, 0])).unwrap();
        assert_eq!(one(bt709, BD8, 235, 128, 128), [255, 255, 255]);
        assert_eq!(one(bt709, BD8, 16, 128, 128), [0, 0, 0]);
        assert_eq!(one(bt709, BD10, 940, 512, 512), [255, 255, 255]);
        let red = one(bt709, BD8, 63, 102, 240);
        assert!(red[0] >= 253 && red[1] <= 2 && red[2] <= 2, "{red:?}");
        // YCgCo (matrix 8) of R 200, G 100, B 50 at full range: Y 113, Cg 116, Co 203
        assert_eq!(one(Matrix::of(Some([1, 1, 8, 1])).unwrap(), BD8, 113, 116, 203), [200, 101, 50]);
        // BD16S: black is -32768, chroma 0
        assert_eq!(one(jfif, BD16S, 32767u16 as u32, 0, 0), [255, 255, 255]);
        assert_eq!(one(jfif, BD16S, (-32768i16) as u16 as u32, 0, 0), [0, 0, 0]);
        // constant luminance and ICtCp are not shown; a depth with no meaning given is refused
        assert!(Matrix::of(Some([9, 14, 10, 0])).is_err() && Matrix::of(Some([9, 16, 14, 0])).is_err());
        assert!(jfif.rgb(&[vec![0], vec![0], vec![0]], BD5).is_err());
    }
}

#[cfg(test)]
mod tone_tests {
    use super::*;

    #[test]
    fn the_shoulder_is_smooth_rising_and_white_at_the_peak() {
        for peak in [1.2f32, 2.0, 4.0, 100.0, 65536.0] {
            let t = ToneMap { w: (peak - KNEE) / (1.0 - KNEE) };
            let at = |m: f32| {
                let mut c = [m, m * 0.5, 0.0];
                t.apply(&mut c);
                c
            };
            // below the knee nothing; just past it, slope 1 (no corner)
            assert_eq!(at(0.5), [0.5, 0.25, 0.0]);
            let d = (at(KNEE + 1e-3)[0] - KNEE) / 1e-3;
            assert!((d - 1.0).abs() < 0.01, "{peak}: slope {d}");
            // rising all the way, white at the peak and past it, hue kept
            let mut last = 0.0;
            for k in 0..2000 {
                let m = KNEE + (peak * 1.5 - KNEE) * k as f32 / 1999.0;
                let c = at(m);
                assert!(c[0] >= last - 1e-6 && c[0] <= 1.0, "{peak}: {m} -> {}", c[0]);
                assert!((c[1] - c[0] * 0.5).abs() < 1e-5);
                last = c[0];
            }
            assert!((at(peak)[0] - 1.0).abs() < 1e-4);
        }
        // infinity is white, NaN stays as it is (the curve then shows it as 0)
        let t = ToneMap { w: 10.0 };
        let mut c = [f32::INFINITY, 0.5, -1.0];
        t.apply(&mut c);
        assert_eq!(c, [1.0, 0.0, 0.0]);
        let mut c = [f32::NAN, 0.5, 0.2];
        t.apply(&mut c);
        assert!(c[0].is_nan() && c[1] == 0.5);
    }

    #[test]
    fn a_few_hot_pixels_do_not_set_the_peak() {
        // 10,000 pixels at 0.5 and 3.0 at half each, five at 1000: the peak is 3, not 1000
        let n = 10_000;
        let mut p: Vec<f32> = (0..n).map(|i| if i % 2 == 0 { 0.5 } else { 3.0 }).collect();
        for v in p.iter_mut().take(5) {
            *v = 1000.0;
        }
        let t = ToneMap::of(&[p.clone(), p.clone(), p]).unwrap();
        let peak = t.w * (1.0 - KNEE) + KNEE;
        assert!((3.0..3.1).contains(&peak), "{peak}");
        // a picture within white (and coding's overshoot) is not tone mapped
        let p: Vec<f32> = (0..n).map(|i| if i % 3 == 0 { 1.04 } else { 0.3 }).collect();
        assert!(ToneMap::of(&[p.clone(), p.clone(), p]).is_none());
        // nothing but NaN and below 0: nothing to do
        let p = vec![f32::NAN, -2.0, 0.0];
        assert!(ToneMap::of(&[p.clone(), p.clone(), p]).is_none());
    }
}
