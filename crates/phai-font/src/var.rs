//! A variable font's instance, from OpenType 1.9's "Font Variations Overview" and "OpenType Font
//! Variations Common Table Formats": user coordinates normalized by `fvar` and mapped by `avar`
//! (versions 1 and 2), the item variation store's deltas (by region scalars), the delta-set index maps,
//! and HVAR's advance deltas.
//!
//! Coordinates are F2Dot14 (one per axis, in `fvar`'s order). The arithmetic is 16.16 fixed point with
//! the rounding FreeType, HarfBuzz and HarfRust use, so an instance's advances and positions are theirs
//! to the unit: a region's scalar by `mul_div`, the deltas summed in 48.16 and rounded once by the
//! caller.
//!
//! Every reader distrusts the font: offsets past the end read as zero, counts are bounded by the bytes
//! there are, an index out of range gives no delta.

use crate::{from, i16be, u16be, u32be};

const ONE: i32 = 1 << 16;

/// `a * b / c` in 16.16, rounded to nearest (FreeType's FT_MulDiv); a zero divisor gives the largest value.
fn mul_div(s: i32, a: i32, b: i32) -> i32 {
    let neg = (s < 0) ^ (a < 0) ^ (b < 0);
    let (su, au, bu) = (s.unsigned_abs() as u64, a.unsigned_abs() as u64, b.unsigned_abs() as u64);
    let r = if bu > 0 { su.wrapping_mul(au).wrapping_add(bu >> 1) / bu } else { 0x7FFF_FFFF };
    if neg { (r as i32).wrapping_neg() } else { r as i32 }
}

/// `a / b` in 16.16, rounded to nearest (FreeType's FT_DivFix).
fn div(a: i32, b: i32) -> i32 {
    let neg = (a < 0) ^ (b < 0);
    let (au, bu) = (a.unsigned_abs() as u64, b.unsigned_abs() as u64);
    let q = if bu == 0 { 0x7FFF_FFFF } else { (((au << 16) + (bu >> 1)) / bu) as u32 };
    if neg { (q as i32).wrapping_neg() } else { q as i32 }
}

/// 16.16 to F2Dot14, rounded.
fn to_f2dot14(f: i32) -> i16 {
    (f.wrapping_add(2) >> 2) as i16
}

/// A float to 16.16, rounded half away from zero.
fn fixed(v: f64) -> i32 {
    let r = v * 65536.0 + if v.is_sign_positive() { 0.5 } else { -0.5 };
    r as i32
}

/// An item variation store (GDEF, HVAR, avar 2...).
#[derive(Clone, Copy)]
pub(crate) struct Store<'a>(pub &'a [u8]);

impl Store<'_> {
    /// The delta of item (`outer`, `inner`) at `coords`, in 16.16: no delta for the default instance,
    /// for (0xFFFF, 0xFFFF), for an item or a region the store does not have.
    pub(crate) fn delta(&self, outer: u16, inner: u16, coords: &[i16]) -> i64 {
        let s = self.0;
        if coords.is_empty() || (outer, inner) == (0xFFFF, 0xFFFF) || u16be(s, 0) != 1 {
            return 0;
        }
        if outer >= u16be(s, 6) {
            return 0;
        }
        let d = from(s, u32be(s, 8 + outer as usize * 4) as usize);
        let (items, words, nregions) = (u16be(d, 0), u16be(d, 2), u16be(d, 4) as usize);
        if inner >= items {
            return 0;
        }
        let long = words & 0x8000 != 0;
        let nwords = ((words & 0x7FFF) as usize).min(nregions);
        let (wsize, ssize) = if long { (4, 2) } else { (2, 1) };
        let row = nwords * wsize + (nregions - nwords) * ssize;
        let base = 6 + nregions * 2 + row * inner as usize;
        if d.len() < base + row {
            return 0;
        }
        let list = from(s, u32be(s, 2) as usize);
        let (axes, count) = (u16be(list, 0) as usize, u16be(list, 2));
        let mut sum = 0i64;
        let mut at = base;
        for k in 0..nregions {
            let delta = if k < nwords {
                at += wsize;
                if long { u32be(d, at - 4) as i32 } else { i16be(d, at - 2) as i32 }
            } else {
                at += ssize;
                if long { i16be(d, at - 2) as i32 } else { d[at - 1] as i8 as i32 }
            };
            let r = u16be(d, 6 + k * 2);
            if r >= count {
                // a region the list does not have: the item is broken, it moves nothing
                return 0;
            }
            if delta == 0 {
                continue;
            }
            let scalar = region_scalar(from(list, 4 + r as usize * axes * 6), axes, coords);
            sum += scalar as i64 * delta as i64;
        }
        sum
    }
}

impl Store<'_> {
    /// The regions item variation data `outer` uses (CFF2's `vsindex`): how many.
    pub(crate) fn region_count(&self, outer: u16) -> usize {
        let s = self.0;
        if u16be(s, 0) != 1 || outer >= u16be(s, 6) {
            return 0;
        }
        u16be(from(s, u32be(s, 8 + outer as usize * 4) as usize), 4) as usize
    }

    /// The scalar (16.16) of each region item variation data `outer` uses, at `coords`, in its
    /// order (CFF2's `blend`); 0 for a region the list does not have.
    pub(crate) fn scalars(&self, outer: u16, coords: &[i16]) -> Vec<i32> {
        let s = self.0;
        let n = self.region_count(outer);
        if n == 0 {
            return Vec::new();
        }
        let d = from(s, u32be(s, 8 + outer as usize * 4) as usize);
        let list = from(s, u32be(s, 2) as usize);
        let (axes, count) = (u16be(list, 0) as usize, u16be(list, 2));
        (0..n).map(|k| {
            let r = u16be(d, 6 + k * 2);
            if r >= count { 0 } else { region_scalar(from(list, 4 + r as usize * axes * 6), axes, coords) }
        }).collect()
    }
}

/// How much a region counts at `coords`, in 16.16 (1 at its peak, 0 outside it); an axis whose peak
/// is 0, or whose start, peak and end are out of order or cross zero, does not narrow it.
fn region_scalar(r: &[u8], axes: usize, coords: &[i16]) -> i32 {
    let mut scalar = ONE;
    for i in 0..axes {
        let (start, peak, end) = (i16be(r, i * 6), i16be(r, i * 6 + 2), i16be(r, i * 6 + 4));
        let at = coords.get(i).copied().unwrap_or(0);
        if peak == 0 || at == peak {
            continue;
        }
        let (start, peak, end, at) = (start as i32 * 4, peak as i32 * 4, end as i32 * 4, at as i32 * 4);
        if start > peak || peak > end || (start < 0 && end > 0) {
            continue;
        }
        if at < start || at > end {
            return 0;
        }
        scalar = if at < peak { mul_div(scalar, at - start, peak - start) } else { mul_div(scalar, end - at, end - peak) };
    }
    scalar
}

/// A delta-set index map's entry for `i` (the last one for an index past the end; with no entries,
/// `i` itself split into outer and inner).
pub(crate) fn map_index(m: &[u8], i: u32) -> (u16, u16) {
    let format = m.first().copied().unwrap_or(0);
    let entry_format = m.get(1).copied().unwrap_or(0);
    let (count, data) = if format == 0 { (u16be(m, 2) as u32, from(m, 4)) } else { (u32be(m, 2), from(m, 6)) };
    if count == 0 {
        return ((i >> 16) as u16, i as u16);
    }
    let size = ((entry_format >> 4) & 3) as usize + 1;
    let at = i.min(count - 1) as usize * size;
    let Some(b) = data.get(at..at + size) else { return (0xFFFF, 0xFFFF) };
    let entry = b.iter().fold(0u32, |v, &x| v << 8 | x as u32);
    let bits = (entry_format & 0x0F) as u32 + 1;
    ((entry >> bits) as u16, (entry & ((1 << bits) - 1)) as u16)
}

/// A delta in 16.16 as HarfRust carries it to the rounding: f64, then f32.
pub(crate) fn to_f32(d: i64) -> f32 {
    (d as f64 / 65536.0) as f32
}

/// HVAR's change to glyph `g`'s advance, in 16.16 (an implicit map for a font with no advance map).
pub(crate) fn hvar_delta(hvar: &[u8], g: u16, coords: &[i16]) -> i64 {
    metrics_delta(hvar, g, coords, 8, true)
}

/// A delta of `HVAR` or `VVAR` (OpenType 1.9: their store at 4, then their maps' offsets) for glyph
/// `g`, by the map whose offset is at `map_at`: with none, the glyph's own row of the first set when
/// `implicit` (the advances), else nothing (VVAR's vertical origins).
pub(crate) fn metrics_delta(t: &[u8], g: u16, coords: &[i16], map_at: usize, implicit: bool) -> i64 {
    if coords.is_empty() || u16be(t, 0) != 1 {
        return 0;
    }
    let store = Store(from(t, u32be(t, 4) as usize));
    let (outer, inner) = match u32be(t, map_at) as usize {
        0 if !implicit => return 0,
        0 => (0, g),
        map => map_index(from(t, map), g as u32),
    };
    store.delta(outer, inner, coords)
}

/// A value of `units` with a 16.16 `delta`, as HarfRust scales it: a whole number as it is, a fraction
/// rounded half away from zero by way of f32.
pub(crate) fn varied_value(units: i32, delta: i64) -> i32 {
    let v = ((units as i64) << 16).saturating_add(delta);
    if v & 0xFFFF == 0 {
        (v >> 16) as i32
    } else {
        to_f32(v).round() as i32
    }
}

/// An advance of `units` with a 16.16 `delta`, as HarfRust gives it: never below zero, a whole number
/// as it is, a fraction rounded half away from zero by way of f32.
pub(crate) fn varied_advance(units: i32, delta: i64) -> i32 {
    let v = ((units as i64) << 16).saturating_add(delta).max(0);
    if v & 0xFFFF == 0 {
        (v >> 16) as i32
    } else {
        to_f32(v).round() as i32
    }
}

/// User coordinates (`wght` 700...) to normalized ones, by `fvar`'s axes and `avar`'s maps, in `fvar`'s
/// axis order: an axis not named stays at its default; a tag named twice takes its last value; a tag
/// several axes share sets them all. Empty when every axis is at its default (the default instance).
pub(crate) fn normalize(fvar: &[u8], avar: Option<&[u8]>, user: &[([u8; 4], f32)]) -> Vec<i16> {
    if u16be(fvar, 0) != 1 {
        return vec![];
    }
    let (axes_at, count, size) = (u16be(fvar, 4) as usize, u16be(fvar, 8) as usize, u16be(fvar, 10) as usize);
    if size < 20 {
        return vec![];
    }
    let count = count.min(fvar.len().saturating_sub(axes_at) / size);
    let mut f = vec![0i32; count];
    for &(tag, value) in user {
        for (i, c) in f.iter_mut().enumerate() {
            let a = from(fvar, axes_at + i * size);
            if a.get(0..4) != Some(&tag[..]) {
                continue;
            }
            let (min, def) = (u32be(a, 4) as i32, u32be(a, 8) as i32);
            let max = (u32be(a, 12) as i32).max(min);
            let v = fixed(value as f64).clamp(min, max);
            let n = match v.cmp(&def) {
                std::cmp::Ordering::Less => -div(def.saturating_sub(v), def.saturating_sub(min)),
                std::cmp::Ordering::Greater => div(v.saturating_sub(def), max.saturating_sub(def)),
                std::cmp::Ordering::Equal => 0,
            };
            *c = n.clamp(-ONE, ONE);
        }
    }
    if let Some(avar) = avar {
        segment_maps(avar, &mut f);
        if u16be(avar, 0) == 2 {
            let at: Vec<i16> = f.iter().map(|&c| to_f2dot14(c)).collect();
            let (map, store) = (u32be(avar, 8 + segment_len(avar)) as usize, u32be(avar, 12 + segment_len(avar)) as usize);
            if store != 0 {
                let store = Store(from(avar, store));
                for (i, c) in f.iter_mut().enumerate() {
                    let (o, n) = if map == 0 { (0, i as u16) } else { map_index(from(avar, map), i as u32) };
                    let d = store.delta(o, n, &at);
                    // HarfBuzz's: the delta in 2.14 units made 16.16 by four, rounded, added to the
                    // first map's answer in 16.16
                    let add = (to_f64(d) * 4.0).round() as i32;
                    *c = c.wrapping_add(add).clamp(-ONE, ONE);
                }
            }
        }
    }
    let coords: Vec<i16> = f.iter().map(|&c| to_f2dot14(c)).collect();
    if coords.iter().all(|&c| c == 0) { vec![] } else { coords }
}

fn to_f64(d: i64) -> f64 {
    d as f64 / 65536.0
}

/// The bytes of avar's segment maps (after its 8-byte header).
fn segment_len(avar: &[u8]) -> usize {
    let n = u16be(avar, 6) as usize;
    let mut at = 8;
    for _ in 0..n {
        at += 2 + u16be(avar, at) as usize * 4;
        if at > avar.len() {
            break;
        }
    }
    at - 8
}

/// avar's segment maps applied, each to its axis (HarfBuzz's way with maps that break the rules).
fn segment_maps(avar: &[u8], f: &mut [i32]) {
    if !matches!(u16be(avar, 0), 1 | 2) {
        return;
    }
    let n = u16be(avar, 6) as usize;
    let mut at = 8;
    for (i, c) in f.iter_mut().enumerate() {
        if i >= n || at + 2 > avar.len() {
            break;
        }
        let count = (u16be(avar, at) as usize).min((avar.len() - at - 2) / 4);
        let maps: Vec<(i32, i32)> = (0..count).map(|k| (i16be(avar, at + 2 + k * 4) as i32 * 4, i16be(avar, at + 4 + k * 4) as i32 * 4)).collect();
        at += 2 + count * 4;
        *c = map_one(&maps, *c);
    }
}

fn map_one(m: &[(i32, i32)], c: i32) -> i32 {
    let len = m.len();
    if len < 2 {
        return if len == 0 { c } else { c - m[0].0 + m[0].1 };
    }
    let (mut start, mut end) = (0, len);
    if m[0] == (-ONE, -ONE) && m[1].0 == -ONE {
        start += 1;
    }
    if m[end - 1] == (ONE, ONE) && m[end - 2].0 == ONE {
        end -= 1;
    }
    if let Some(i) = (start..end).find(|&i| m[i].0 == c) {
        let mut j = i;
        while j + 1 < end && m[j + 1].0 == c {
            j += 1;
        }
        if i == j {
            return m[i].1;
        }
        if i + 2 == j {
            return m[i + 1].1;
        }
        if c < 0 {
            return m[j].1;
        }
        if c > 0 {
            return m[i].1;
        }
        let (ti, tj) = (m[i].1, m[j].1);
        return if ti.abs() < tj.abs() { ti } else { tj };
    }
    let k = (start..end).find(|&k| c < m[k].0).unwrap_or(end);
    if k == start {
        return c - m[start].0 + m[start].1;
    }
    if k == end {
        return c - m[end - 1].0 + m[end - 1].1;
    }
    let ((bf, bt), (af, at)) = (m[k - 1], m[k]);
    bt + mul_div(at - bt, c - bf, af - bf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_point_as_freetype() {
        assert_eq!(mul_div(ONE, ONE / 2, ONE), ONE / 2);
        assert_eq!(mul_div(ONE, 1, 3), 21845);
        assert_eq!(mul_div(-ONE, 1, 3), -21845);
        assert_eq!(div(ONE, 3 * ONE), 21845);
        assert_eq!(div(-ONE, 3 * ONE), -21845);
        assert_eq!(to_f2dot14(ONE), 16384);
        assert_eq!(to_f2dot14(-ONE / 2), -8192);
        assert_eq!(fixed(0.5), 32768);
        assert_eq!(fixed(-0.5), -32768);
        assert_eq!(varied_advance(500, 0x8000), 501);
        assert_eq!(varied_advance(500, -0x8000), 500);
        assert_eq!(varied_advance(10, -(20 << 16)), 0);
    }

    #[test]
    fn avar_segments() {
        // -1→-1, -0.5→-0.25, 0→0, 1→1 (in 16.16)
        let m = [(-ONE, -ONE), (-ONE / 2, -ONE / 4), (0, 0), (ONE, ONE)];
        assert_eq!(map_one(&m, -ONE / 2), -ONE / 4);
        assert_eq!(map_one(&m, -ONE * 3 / 4), -ONE * 5 / 8);
        assert_eq!(map_one(&m, ONE / 2), ONE / 2);
        assert_eq!(map_one(&[], 123), 123);
    }

    #[test]
    fn user_coordinates_normalized() {
        // fvar 1.0: one axis wght 100..400..900; avar: -1→-1, 0→0, 0.5→0.25, 1→1
        let mut fvar = vec![0, 1, 0, 0, 0, 16, 0, 2, 0, 1, 0, 20, 0, 0, 0, 0];
        fvar.extend(b"wght");
        for v in [100i32, 400, 900] {
            fvar.extend((v << 16).to_be_bytes());
        }
        fvar.extend([0, 0, 1, 0]);
        let mut avar = vec![0, 1, 0, 0, 0, 0, 0, 1, 0, 4];
        for (a, b) in [(-16384i16, -16384i16), (0, 0), (8192, 4096), (16384, 16384)] {
            avar.extend(a.to_be_bytes());
            avar.extend(b.to_be_bytes());
        }
        let n = |v: f32, avar: Option<&[u8]>| normalize(&fvar, avar, &[(*b"wght", v)]);
        assert_eq!(n(400.0, None), Vec::<i16>::new());
        assert_eq!(n(900.0, None), [16384]);
        assert_eq!(n(2000.0, None), [16384]);
        assert_eq!(n(250.0, None), [-8192]);
        assert_eq!(n(650.0, None), [8192]);
        assert_eq!(n(650.0, Some(&avar)), [4096]);
        assert_eq!(n(775.0, Some(&avar)), [10240]);
        assert_eq!(normalize(&fvar, None, &[(*b"wdth", 50.0)]), Vec::<i16>::new());
        // short or broken tables read no further than their bytes
        for k in 0..fvar.len() {
            normalize(&fvar[..k], Some(&avar), &[(*b"wght", 700.0)]);
        }
        for k in 0..avar.len() {
            normalize(&fvar, Some(&avar[..k]), &[(*b"wght", 700.0)]);
        }
    }

    #[test]
    fn a_store_from_bytes() {
        // one axis, two regions (0..1 peak 1; -1..0 peak -1), one data block with 2 regions, 1 item:
        // deltas 100 (word) and -40 (byte)
        let mut s = vec![0, 1, 0, 0, 0, 12, 0, 1, 0, 0, 0, 28];
        s.extend([0, 1, 0, 2, 0, 0, 0x40, 0, 0x40, 0, 0xC0, 0, 0xC0, 0, 0, 0]);
        s.extend([0, 1, 0, 1, 0, 2, 0, 0, 0, 1, 0, 100, 0xD8]);
        let st = Store(&s);
        assert_eq!(st.delta(0, 0, &[]), 0);
        assert_eq!(st.delta(0, 0, &[16384]), 100 << 16);
        assert_eq!(st.delta(0, 0, &[8192]), 50 << 16);
        assert_eq!(st.delta(0, 0, &[-16384]), -40 << 16);
        assert_eq!(st.delta(0, 1, &[16384]), 0);
        assert_eq!(st.delta(1, 0, &[16384]), 0);
        assert_eq!(st.delta(0xFFFF, 0xFFFF, &[16384]), 0);
        // a short or broken store reads no further than its bytes
        for n in 0..s.len() {
            Store(&s[..n]).delta(0, 0, &[16384]);
        }
        // a VVAR around it (header 24 bytes, the store at 24): with no maps, the advance is glyph 0's own
        // row and the vertical origin has none
        let mut vvar = vec![0, 1, 0, 0, 0, 0, 0, 24];
        vvar.extend([0u8; 16]);
        vvar.extend(&s);
        assert_eq!(metrics_delta(&vvar, 0, &[16384], 8, true), 100 << 16);
        assert_eq!(metrics_delta(&vvar, 0, &[16384], 20, false), 0);
        assert_eq!(metrics_delta(&vvar, 1, &[16384], 8, true), 0);
        assert_eq!(metrics_delta(&vvar, 0, &[], 8, true), 0);
        // a map for the origins (format 0, entry format 0 = one byte, inner bits 1: glyph 0 → (0, 0))
        let mut with_map = vvar.clone();
        with_map[20..24].copy_from_slice(&((24 + s.len()) as u32).to_be_bytes());
        with_map.extend([0, 0, 0, 1, 0]);
        assert_eq!(metrics_delta(&with_map, 0, &[16384], 20, false), 100 << 16);
        for n in 0..with_map.len() {
            metrics_delta(&with_map[..n], 0, &[16384], 20, false);
        }
        // values: whole as they are, fractions rounded by way of f32, below zero kept
        assert_eq!((varied_value(880, 20 << 16), varied_value(880, ONE as i64 / 2), varied_value(0, -(3 << 15))), (900, 881, -2));
    }
}
