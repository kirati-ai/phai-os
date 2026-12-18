//! `gvar`: how a TrueType glyph's points move at an instance of a variable font (OpenType 1.9,
//! "gvar - Glyph Variations Table" and "OpenType Font Variations Common Table Formats": tuple
//! variation store, packed point numbers, packed deltas, and the interpolation of the points a
//! tuple leaves out).
//!
//! Every count and offset is read from the font and distrusted: a table cut short or pointing past
//! its end gives no deltas (or the deltas read before it), never a panic; the work is the tuples
//! times the points at most (each tuple reads each of its deltas once, the points it leaves out are
//! interpolated in one pass a contour).

use crate::{i16be, u16be, u32be};

/// 1 in 16.16.
const ONE: i64 = 1 << 16;

/// `a * b` in 16.16, rounded (FreeType's FT_MulFix).
fn mul_fix(a: i64, b: i64) -> i64 {
    let ab = a.wrapping_mul(b);
    (ab + 0x8000 - (ab < 0) as i64) >> 16
}

/// `a * b / c`, rounded, by magnitudes (FreeType's FT_MulDiv); 0 for a zero divisor.
fn mul_div(a: i64, b: i64, c: i64) -> i64 {
    if c == 0 {
        return 0;
    }
    let neg = (a < 0) ^ (b < 0) ^ (c < 0);
    let (a, b, c) = (a.unsigned_abs() as u128, b.unsigned_abs() as u128, c.unsigned_abs() as u128);
    let r = ((a * b + c / 2) / c) as i64;
    if neg { -r } else { r }
}

/// `a / b` in 16.16, rounded, by magnitudes (FreeType's FT_DivFix); 0 for a zero divisor.
fn div_fix(a: i64, b: i64) -> i64 {
    mul_div(a, ONE, b)
}

/// How much a tuple counts at `coords`, in 16.16: 1 at its peak, 0 outside it (the spec's algorithm,
/// axis by axis, in FreeType's arithmetic so points round as the platform's; an intermediate region
/// out of order, or crossing zero, does not narrow it).
fn scalar(peak: &[i16], region: Option<(&[i16], &[i16])>, coords: &[i16]) -> i64 {
    let mut s = ONE;
    for (i, &p) in peak.iter().enumerate() {
        let c = coords.get(i).copied().unwrap_or(0) as i64 * 4;
        let p = p as i64 * 4;
        if p == 0 || c == p {
            continue;
        }
        if c == 0 {
            return 0;
        }
        match region {
            Some((start, end)) => {
                let (a, b) = (start.get(i).copied().unwrap_or(0) as i64 * 4, end.get(i).copied().unwrap_or(0) as i64 * 4);
                if a > p || p > b || (a < 0 && b > 0) {
                    continue;
                }
                if c <= a || c >= b {
                    return 0;
                }
                s = if c < p { mul_div(s, c - a, p - a) } else { mul_div(s, b - c, b - p) };
            }
            None => {
                if c < p.min(0) || c > p.max(0) {
                    return 0;
                }
                s = mul_div(s, c, p);
            }
        }
    }
    s
}

/// Packed point numbers at `d[*p..]` (None: all points); `*p` moves past them. Point numbers past
/// `n` are kept out (a font may name them; nothing moves for them).
fn points(d: &[u8], p: &mut usize, n: usize) -> Option<Vec<u16>> {
    let first = *d.get(*p)? as usize;
    *p += 1;
    if first == 0 {
        return None;
    }
    let count = if first & 0x80 != 0 {
        let c = ((first & 0x7F) << 8) | *d.get(*p).unwrap_or(&0) as usize;
        *p += 1;
        c
    } else {
        first
    };
    let mut out = Vec::with_capacity(count.min(n + 1));
    let mut at = 0u32;
    while out.len() < count && *p < d.len() {
        let control = d[*p];
        *p += 1;
        let run = (control & 0x7F) as usize + 1;
        for _ in 0..run.min(count - out.len()) {
            let step = if control & 0x80 != 0 {
                *p += 2;
                u16be(d, *p - 2) as u32
            } else {
                *p += 1;
                *d.get(*p - 1).unwrap_or(&0) as u32
            };
            at = at.wrapping_add(step) & 0xFFFF;
            out.push(at as u16);
        }
    }
    Some(out)
}

/// `count` packed deltas at `d[*p..]` (zeros, bytes, words or 32-bit longs by each run's control
/// byte); `*p` moves past them. A table cut short gives zeros for the rest.
fn deltas(d: &[u8], p: &mut usize, count: usize) -> Vec<i32> {
    let mut out = Vec::with_capacity(count);
    while out.len() < count && *p < d.len() {
        let control = d[*p];
        *p += 1;
        let run = ((control & 0x3F) as usize + 1).min(count - out.len());
        match control & 0xC0 {
            0x80 => out.extend(std::iter::repeat(0).take(run)),
            0x40 => {
                for _ in 0..run {
                    out.push(i16be(d, *p) as i32);
                    *p += 2;
                }
            }
            0xC0 => {
                for _ in 0..run {
                    out.push(u32be(d, *p) as i32);
                    *p += 4;
                }
            }
            _ => {
                for _ in 0..run {
                    out.push(*d.get(*p).unwrap_or(&0) as i8 as i32);
                    *p += 1;
                }
            }
        }
    }
    out.resize(count, 0);
    out
}

/// The control values at the font's instance, in 26.6 font units: `cvt`'s values times 64 plus `cvar`'s
/// deltas (OpenType 1.9 "cvar": tuple variation headers with embedded peaks, packed CVT numbers and one
/// delta a value), summed in 16.16 and rounded to 26.6 (as FreeType). Without coordinates or `cvar`,
/// the values times 64.
pub(crate) fn cvt_deltas(font: &crate::Font, cvt: &[i32]) -> Vec<i32> {
    let mut out: Vec<i32> = cvt.iter().map(|v| v * 64).collect();
    let (Some(cvar), Some(fvar)) = (font.table(b"cvar"), font.table(b"fvar")) else { return out };
    let coords = &font.coords;
    if coords.is_empty() || cvar.len() < 8 || fvar.len() < 10 {
        return out;
    }
    let axes = u16be(fvar, 8) as usize;
    let n = cvt.len();
    let tuples = (u16be(cvar, 4) & 0x0FFF) as usize;
    let mut serial = u16be(cvar, 6) as usize;
    let shared = if u16be(cvar, 4) & 0x8000 != 0 { points(cvar, &mut serial, n) } else { None };
    let axis_list = |at: usize| -> Vec<i16> { (0..axes).map(|k| i16be(cvar, at + k * 2)).collect() };
    let mut sum = vec![0i64; n];
    let mut h = 8;
    for _ in 0..tuples {
        if h + 4 > cvar.len() {
            break;
        }
        let size = u16be(cvar, h) as usize;
        let index = u16be(cvar, h + 2);
        h += 4;
        // cvar has no shared tuples: a peak not given here is passed over
        let peak = (index & 0x8000 != 0).then(|| axis_list(h));
        if index & 0x8000 != 0 {
            h += axes * 2;
        }
        let region = if index & 0x4000 != 0 {
            h += axes * 4;
            Some((axis_list(h - axes * 4), axis_list(h - axes * 2)))
        } else {
            None
        };
        let this = serial;
        serial = serial.saturating_add(size);
        let Some(peak) = peak else { continue };
        let s = scalar(&peak, region.as_ref().map(|(a, b)| (&a[..], &b[..])), coords);
        if s == 0 {
            continue;
        }
        let Some(body) = cvar.get(this..serial.min(cvar.len())) else { continue };
        let mut p = 0;
        let own;
        let list = if index & 0x2000 != 0 {
            own = points(body, &mut p, n);
            own.as_deref()
        } else {
            shared.as_deref()
        };
        match list {
            None => {
                for (i, d) in deltas(body, &mut p, n).into_iter().enumerate() {
                    sum[i] += mul_fix((d as i64) << 16, s);
                }
            }
            Some(list) => {
                for (k, d) in deltas(body, &mut p, list.len()).into_iter().enumerate() {
                    if let Some(v) = sum.get_mut(list[k] as usize) {
                        *v += mul_fix((d as i64) << 16, s);
                    }
                }
            }
        }
    }
    for (o, s) in out.iter_mut().zip(sum) {
        *o = o.wrapping_add(((s + 0x200) >> 10) as i32);
    }
    out
}

/// Glyph `g`'s point deltas at `coords`, one a point of `orig` (its outline's points, or one a
/// component's offset, then the four phantom points), in whole font units rounded as FreeType and
/// skrifa leave them (so a glyph at an instance draws the platform's pixels); None when nothing moves
/// it (no table, no data for the glyph, the default instance). `ends` are the contours' last points
/// (empty for a composite glyph): a tuple that names only some points moves the others of a contour
/// by the interpolation the spec gives ("Inferred deltas for un-referenced point numbers").
pub(crate) fn glyph_deltas(gvar: &[u8], g: u16, coords: &[i16], orig: &[(i32, i32)], ends: &[usize]) -> Option<Vec<(i32, i32)>> {
    let round = |v: i64| ((v + 0x8000) >> 16) as i32;
    glyph_deltas_fine(gvar, g, coords, orig, ends).map(|d| d.iter().map(|&(x, y)| (round(x), round(y))).collect())
}

/// The same deltas before rounding, in 16.16 font units (the hinter scales them as they are).
pub(crate) fn glyph_deltas_fine(gvar: &[u8], g: u16, coords: &[i16], orig: &[(i32, i32)], ends: &[usize]) -> Option<Vec<(i64, i64)>> {
    if coords.is_empty() || gvar.len() < 20 {
        return None;
    }
    let axes = u16be(gvar, 4) as usize;
    let (shared_count, shared_at) = (u16be(gvar, 6) as usize, u32be(gvar, 8) as usize);
    let glyphs = u16be(gvar, 12) as usize;
    let long = u16be(gvar, 14) & 1 != 0;
    let data_at = u32be(gvar, 16) as usize;
    let g = g as usize;
    if g >= glyphs || axes == 0 {
        return None;
    }
    let (a, b) = if long {
        (u32be(gvar, 20 + g * 4) as usize, u32be(gvar, 24 + g * 4) as usize)
    } else {
        (u16be(gvar, 20 + g * 2) as usize * 2, u16be(gvar, 22 + g * 2) as usize * 2)
    };
    let d = gvar.get(data_at.checked_add(a)?..data_at.checked_add(b)?)?;
    if d.len() < 4 {
        return None;
    }
    let n = orig.len();
    let tuples = (u16be(d, 0) & 0x0FFF) as usize;
    let mut serial = u16be(d, 2) as usize;
    let shared = if u16be(d, 0) & 0x8000 != 0 { points(d, &mut serial, n) } else { None };
    let axis_list = |at: usize| -> Vec<i16> { (0..axes).map(|k| i16be(d, at + k * 2)).collect() };
    // in 16.16: the sum of every tuple's deltas; a tuple's points where it leaves them (`pos`)
    let mut sum = vec![(0i64, 0i64); n];
    let org: Vec<(i64, i64)> = orig.iter().map(|&(x, y)| ((x as i64) << 16, (y as i64) << 16)).collect();
    let mut pos = org.clone();
    let mut has = vec![false; n];
    let mut moved = false;
    let mut h = 4;
    for _ in 0..tuples {
        if h + 4 > d.len() {
            break;
        }
        let size = u16be(d, h) as usize;
        let index = u16be(d, h + 2);
        h += 4;
        let peak = if index & 0x8000 != 0 {
            h += axes * 2;
            Some(axis_list(h - axes * 2))
        } else if ((index & 0x0FFF) as usize) < shared_count {
            Some((0..axes).map(|k| i16be(gvar, shared_at + ((index & 0x0FFF) as usize * axes + k) * 2)).collect())
        } else {
            None // a shared tuple past the list: the tuple is passed over
        };
        let region = if index & 0x4000 != 0 {
            h += axes * 4;
            Some((axis_list(h - axes * 4), axis_list(h - axes * 2)))
        } else {
            None
        };
        let this = serial;
        serial = serial.saturating_add(size);
        let Some(peak) = peak else { continue };
        let s = scalar(&peak, region.as_ref().map(|(a, b)| (&a[..], &b[..])), coords);
        if s == 0 {
            continue;
        }
        let Some(body) = d.get(this..serial.min(d.len())) else { continue };
        let mut p = 0;
        let own;
        let list = if index & 0x2000 != 0 {
            own = points(body, &mut p, n);
            own.as_deref()
        } else {
            shared.as_deref()
        };
        match list {
            None => {
                // every point, the phantom ones too
                let dx = deltas(body, &mut p, n);
                let dy = deltas(body, &mut p, n);
                for i in 0..n {
                    sum[i].0 += mul_fix((dx[i] as i64) << 16, s);
                    sum[i].1 += mul_fix((dy[i] as i64) << 16, s);
                }
            }
            Some(list) => {
                let dx = deltas(body, &mut p, list.len());
                let dy = deltas(body, &mut p, list.len());
                pos.copy_from_slice(&org);
                has.iter_mut().for_each(|h| *h = false);
                for (k, &i) in list.iter().enumerate() {
                    let i = i as usize;
                    if i < n {
                        // a point named twice moves twice (as FreeType)
                        pos[i].0 += mul_fix((dx[k] as i64) << 16, s);
                        pos[i].1 += mul_fix((dy[k] as i64) << 16, s);
                        has[i] = true;
                    }
                }
                infer(&org, ends, &has, &mut pos);
                // (a point neither named nor in a contour, as a phantom point, stays: 0)
                for i in 0..n {
                    sum[i].0 += pos[i].0 - org[i].0;
                    sum[i].1 += pos[i].1 - org[i].1;
                }
            }
        }
        moved = true;
    }
    moved.then_some(sum)
}

/// Where each contour's points a tuple leaves out (`has` false) go, from the two it names on either
/// side along the contour (`pos`, where the tuple put them; `org`, where they were; 16.16): between
/// them by their original coordinates, moved as the nearer one outside them, not moved when the two
/// share a coordinate but not a delta; a contour with one point named moves all its points with it,
/// one with none stays. x and y each on their own (FreeType's tt_interpolate_deltas, the IUP
/// instruction's rule).
fn infer(org: &[(i64, i64)], ends: &[usize], has: &[bool], pos: &mut [(i64, i64)]) {
    let mut first = 0;
    for &end in ends {
        if end < first || end >= org.len() {
            break;
        }
        let Some(first_named) = (first..=end).find(|&i| has[i]) else {
            first = end + 1;
            continue;
        };
        let mut cur = first_named;
        for p in first_named + 1..=end {
            if has[p] {
                between(org, pos, cur + 1, p - 1, cur, p);
                cur = p;
            }
        }
        if cur == first_named {
            let d = (pos[cur].0 - org[cur].0, pos[cur].1 - org[cur].1);
            for p in first..=end {
                if p != cur {
                    pos[p] = (org[p].0 + d.0, org[p].1 + d.1);
                }
            }
        } else {
            between(org, pos, cur + 1, end, cur, first_named);
            if first_named > first {
                between(org, pos, first, first_named - 1, cur, first_named);
            }
        }
        first = end + 1;
    }
}

/// Points `p1..=p2` placed from the named points `r1` and `r2`, on each axis.
fn between(org: &[(i64, i64)], pos: &mut [(i64, i64)], p1: usize, p2: usize, r1: usize, r2: usize) {
    if p1 > p2 {
        return;
    }
    for axis in 0..2 {
        let get = |v: (i64, i64)| if axis == 0 { v.0 } else { v.1 };
        let (mut a, mut b) = (r1, r2);
        if get(org[a]) > get(org[b]) {
            std::mem::swap(&mut a, &mut b);
        }
        let (in1, in2, out1, out2) = (get(org[a]), get(org[b]), get(pos[a]), get(pos[b]));
        if in1 == in2 && out1 != out2 {
            continue;
        }
        let (d1, d2) = (out1 - in1, out2 - in2);
        let scale = if in1 != in2 { div_fix(out2 - out1, in2 - in1) } else { 0 };
        for p in p1..=p2 {
            let c = get(org[p]);
            let v = if c <= in1 {
                c + d1
            } else if c >= in2 {
                c + d2
            } else {
                out1 + mul_fix(c - in1, scale)
            };
            if axis == 0 {
                pos[p].0 = v;
            } else {
                pos[p].1 = v;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_points_and_deltas_from_the_spec() {
        // the spec's examples: points 2 (byte run of 2: +2, +1 -> 2, 3), then a word run
        let d = [0x03, 0x01, 0x02, 0x01, 0x80, 0x01, 0x00];
        let mut p = 0;
        assert_eq!(points(&d, &mut p, 1000), Some(vec![2, 3, 259]));
        // "all points"
        let mut p = 0;
        assert_eq!(points(&[0], &mut p, 10), None);
        // deltas: 2 bytes, 3 zeros, 1 word, 1 long
        let d = [0x01, 0x05, 0xFB, 0x82, 0x40, 0x01, 0x00, 0xC0, 0x00, 0x01, 0x00, 0x00];
        let mut p = 0;
        assert_eq!(deltas(&d, &mut p, 7), vec![5, -5, 0, 0, 0, 256, 65536]);
        // cut short: zeros for the rest, no panic
        let mut p = 0;
        assert_eq!(deltas(&[0x05, 0x01], &mut p, 4), vec![1, 0, 0, 0]);
        let mut p = 0;
        assert_eq!(points(&[0x83], &mut p, 5), Some(vec![]));
    }

    #[test]
    fn tuple_scalars() {
        // peak 1 on one axis: linear from 0
        assert_eq!(scalar(&[16384], None, &[8192]), ONE / 2);
        assert_eq!(scalar(&[16384], None, &[-8192]), 0);
        assert_eq!(scalar(&[16384, 0], None, &[16384, 5000]), ONE);
        assert_eq!(scalar(&[16384, 16384], None, &[8192, 0]), 0);
        // intermediate 0.25-0.5-1: 0 at 0.25, 1 at 0.5, 0.5 at 0.75
        let r = Some((&[4096i16][..], &[16384i16][..]));
        assert_eq!(scalar(&[8192], r, &[4096]), 0);
        assert_eq!(scalar(&[8192], r, &[8192]), ONE);
        assert_eq!(scalar(&[8192], r, &[12288]), ONE / 2);
        // FreeType's rounding: a third
        assert_eq!(scalar(&[16384], None, &[5461]), 21844);
        assert_eq!((mul_fix(-3 * ONE, ONE / 2), mul_fix(3 * ONE, ONE / 2)), (-98304, 98304));
    }

    #[test]
    fn left_out_points_are_inferred() {
        // a contour 0..4 with points 0 (0,0) and 2 (100,100) named; 1 (50,0) between on x, at 0
        // (lo) on y; 3 (0,100) at lo on x, at hi on y; 4 past 2 wraps to 0
        let f = |v: &[(i64, i64)]| -> Vec<(i64, i64)> { v.iter().map(|&(x, y)| (x * ONE, y * ONE)).collect() };
        let org = f(&[(0, 0), (50, 0), (100, 100), (0, 100), (200, 50)]);
        let has = [true, false, true, false, false];
        let mut pos = org.clone();
        pos[0] = (10 * ONE, -4 * ONE);
        pos[2] = (120 * ONE, 106 * ONE);
        infer(&org, &[4], &has, &mut pos);
        let moved: Vec<(i64, i64)> = pos.iter().zip(&org).map(|(p, o)| ((p.0 - o.0) / ONE, (p.1 - o.1) / ONE)).collect();
        assert_eq!(moved, [(10, -4), (15, -4), (20, 6), (10, 6), (20, 1)]);
        // one point named: the whole contour moves with it; a contour of none stays
        let org = f(&[(0, 0), (5, 5), (9, 1), (3, 3)]);
        let mut pos = org.clone();
        pos[1] = (12 * ONE, 2 * ONE);
        infer(&org, &[2, 3], &[false, true, false, false], &mut pos);
        assert_eq!(pos, f(&[(7, -3), (12, 2), (16, -2), (3, 3)]));
        // the same coordinate at both ends: their delta when they agree, else not moved
        let org = f(&[(10, 0), (5, 0), (10, 0)]);
        let mut pos = org.clone();
        pos[0].0 += 3 * ONE;
        pos[2].0 += 4 * ONE;
        infer(&org, &[2], &[true, false, true], &mut pos);
        assert_eq!(pos[1].0, 5 * ONE);
        pos[2].0 = 13 * ONE;
        infer(&org, &[2], &[true, false, true], &mut pos);
        assert_eq!(pos[1].0, 8 * ONE);
    }

    #[test]
    fn broken_tables_give_nothing_or_what_was_read() {
        let orig = [(0, 0); 8];
        // every length of a made-up table, every glyph: no panic
        let mut t = vec![0u8; 64];
        t[4..6].copy_from_slice(&1u16.to_be_bytes()); // one axis
        t[12..14].copy_from_slice(&2u16.to_be_bytes()); // two glyphs
        t[16..20].copy_from_slice(&26u32.to_be_bytes()); // data at 26
        t[22..24].copy_from_slice(&10u16.to_be_bytes()); // glyph 0: 20 bytes
        t[24..26].copy_from_slice(&10u16.to_be_bytes());
        // glyph 0: one tuple, embedded peak 1, all points: x deltas 8 of +1, y zeros
        let g0 = [0x00, 0x01, 0x00, 0x0A, 0x00, 0x0A, 0x80, 0x00, 0x40, 0x00, 0x07, 1, 1, 1, 1, 1, 1, 1, 1, 0x87];
        t[26..26 + g0.len()].copy_from_slice(&g0);
        let full = glyph_deltas(&t, 0, &[16384], &orig, &[3]).unwrap();
        assert_eq!(full[0], (1, 0));
        // half a unit: rounded up, as FreeType
        assert_eq!(glyph_deltas(&t, 0, &[8192], &orig, &[3]).unwrap()[7], (1, 0));
        assert_eq!(glyph_deltas(&t, 0, &[-8192], &orig, &[3]), None); // the tuple counts nothing there
        assert!(glyph_deltas(&t, 1, &[16384], &orig, &[3]).is_none());
        for cut in 0..t.len() {
            let _ = glyph_deltas(&t[..cut], 0, &[16384], &orig, &[3]);
            let _ = glyph_deltas(&t[..cut], 0, &[16384], &orig[..2], &[1, 0, 9]);
        }
    }
}
