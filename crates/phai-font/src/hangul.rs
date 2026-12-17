//! Hangul's shaper, as HarfBuzz shapes Korean (so that text looks as it does in Servo, Chrome and
//! Firefox): Unicode's conjoining jamo algorithm (The Unicode Standard, 3.12) where the font draws the
//! syllable, the jamo's own features where it does not.
//!
//! Before normalization, on the characters:
//! - a leading consonant, a vowel and an optional trailing consonant (L V T) become their precomposed
//!   syllable when the font has its glyph; otherwise they stay jamo, marked for `ljmo`, `vjmo`, `tjmo`;
//! - a precomposed LV syllable and a trailing consonant become the LVT syllable when the font has it;
//!   a syllable the font does not draw (or an LV with an old trailing consonant after it) is split into
//!   its jamo when the font draws those, marked likewise;
//! - a tone mark (U+302E, U+302F) moves before the syllable it follows when it has width (drawn to its
//!   left), the two one cluster; with no syllable before it, a dotted circle carries it.
//!
//! Then normalization leaves every character the font draws whole and composes nothing; `calt` is off
//! on jamo (Uniscribe applies it to no Hangul, and some fonts put all their jamo lookups in it); marks
//! keep their widths, and are placed by their boxes when the font has no GPOS.

use crate::Font;

const L_BASE: u32 = 0x1100;
const V_BASE: u32 = 0x1161;
const T_BASE: u32 = 0x11A7;
const L_COUNT: u32 = 19;
const V_COUNT: u32 = 21;
const T_COUNT: u32 = 28;
const N_COUNT: u32 = V_COUNT * T_COUNT;
const S_BASE: u32 = 0xAC00;
const S_COUNT: u32 = L_COUNT * N_COUNT;

/// The jamo's features: each its own mask bit (the joining forms have bits 0-6, syllables bit 8).
pub(crate) const M_LJMO: u32 = 1 << 9;
pub(crate) const M_VJMO: u32 = 1 << 10;
pub(crate) const M_TJMO: u32 = 1 << 11;
/// `calt`, on every glyph but jamo.
pub(crate) const M_CALT: u32 = 1 << 12;

fn combining_l(u: u32) -> bool {
    (L_BASE..L_BASE + L_COUNT).contains(&u)
}
fn combining_v(u: u32) -> bool {
    (V_BASE..V_BASE + V_COUNT).contains(&u)
}
fn combining_t(u: u32) -> bool {
    (T_BASE + 1..T_BASE + T_COUNT).contains(&u)
}
fn combined_s(u: u32) -> bool {
    (S_BASE..S_BASE + S_COUNT).contains(&u)
}
fn is_l(u: u32) -> bool {
    (0x1100..=0x115F).contains(&u) || (0xA960..=0xA97C).contains(&u)
}
fn is_v(u: u32) -> bool {
    (0x1160..=0x11A7).contains(&u) || (0xD7B0..=0xD7C6).contains(&u)
}
fn is_t(u: u32) -> bool {
    (0x11A8..=0x11FF).contains(&u) || (0xD7CB..=0xD7FB).contains(&u)
}
fn is_tone(u: u32) -> bool {
    (0x302E..=0x302F).contains(&u)
}

/// A jamo, old or modern (its `calt` is off).
pub(crate) fn is_jamo(c: char) -> bool {
    let u = c as u32;
    is_l(u) || is_v(u) || is_t(u)
}

fn ch(u: u32) -> char {
    char::from_u32(u).unwrap_or('\u{FFFD}')
}

/// The characters with syllables composed and split as the font draws them, and each one's jamo mask
/// (0, `M_LJMO`, `M_VJMO`, `M_TJMO`). Linear in the text.
pub(crate) fn preprocess(font: &Font, chars: &mut Vec<(char, usize)>) -> Vec<u32> {
    let has = |u: u32| font.has(ch(u));
    let zero_width = |c: char| {
        let g = font.glyph(c);
        g != 0 && font.varied_advance(g) == 0
    };
    let src = std::mem::take(chars);
    let n = src.len();
    let u = |i: usize| src[i].0 as u32;
    let mut out: Vec<(char, usize)> = Vec::with_capacity(n + 4);
    let mut tag: Vec<u32> = Vec::with_capacity(n + 4);
    let (mut start, mut end) = (0usize, 0usize);
    let mut i = 0;
    while i < n {
        let (c, cl) = src[i];
        if is_tone(c as u32) {
            if start < end && end == out.len() {
                // after a syllable: one cluster with it, before it when it has width
                out.push((c, cl));
                tag.push(0);
                i += 1;
                if !zero_width(c) {
                    let low = out[start..=end].iter().map(|x| x.1).min().unwrap_or(cl);
                    for x in &mut out[start..=end] {
                        x.1 = low;
                    }
                    out[start..=end].rotate_right(1);
                    tag[start..=end].rotate_right(1);
                }
            } else if has(0x25CC) {
                // alone: on a dotted circle, drawn after it when the mark has no width
                let (a, b) = if zero_width(c) { ('\u{25CC}', c) } else { (c, '\u{25CC}') };
                out.extend([(a, cl), (b, cl)]);
                tag.extend([0, 0]);
                i += 1;
            } else {
                out.push((c, cl));
                tag.push(0);
                i += 1;
            }
            start = out.len();
            end = out.len();
            continue;
        }
        start = out.len();
        let cu = c as u32;
        if is_l(cu) && i + 1 < n && is_v(u(i + 1)) {
            let (l, v) = (cu, u(i + 1));
            let t = if i + 2 < n && is_t(u(i + 2)) { u(i + 2) } else { 0 };
            let len = if t != 0 { 3 } else { 2 };
            if combining_l(l) && combining_v(v) && (t == 0 || combining_t(t)) {
                let tindex = if t != 0 { t - T_BASE } else { 0 };
                let s = S_BASE + (l - L_BASE) * N_COUNT + (v - V_BASE) * T_COUNT + tindex;
                if has(s) {
                    let low = src[i..i + len].iter().map(|x| x.1).min().unwrap_or(cl);
                    out.push((ch(s), low));
                    tag.push(0);
                    i += len;
                    end = start + 1;
                    continue;
                }
            }
            for (k, m) in [M_LJMO, M_VJMO, M_TJMO].into_iter().enumerate().take(len) {
                out.push(src[i + k]);
                tag.push(m);
            }
            i += len;
            end = start + len;
            continue;
        } else if combined_s(cu) {
            let s = cu;
            let has_s = has(s);
            let (lindex, nindex) = ((s - S_BASE) / N_COUNT, (s - S_BASE) % N_COUNT);
            let (vindex, tindex) = (nindex / T_COUNT, nindex % T_COUNT);
            let next = if i + 1 < n { u(i + 1) } else { 0 };
            if tindex == 0 && combining_t(next) {
                let ns = s + (next - T_BASE);
                if has(ns) {
                    out.push((ch(ns), cl.min(src[i + 1].1)));
                    tag.push(0);
                    i += 2;
                    end = start + 1;
                    continue;
                }
            }
            if !has_s || (tindex == 0 && is_t(next)) {
                let d = [L_BASE + lindex, V_BASE + vindex, T_BASE + tindex];
                if has(d[0]) && has(d[1]) && (tindex == 0 || has(d[2])) {
                    let mut len = if tindex != 0 { 3 } else { 2 };
                    out.extend(d[..len].iter().map(|&x| (ch(x), cl)));
                    i += 1;
                    if has_s && tindex == 0 {
                        // the old trailing consonant after it joins the split syllable
                        out.push(src[i]);
                        i += 1;
                        len += 1;
                    }
                    tag.extend([M_LJMO, M_VJMO, M_TJMO].into_iter().take(len));
                    end = start + len;
                    continue;
                }
            }
            if has_s {
                out.push((c, cl));
                tag.push(0);
                i += 1;
                end = start + 1;
                continue;
            }
        }
        out.push((c, cl));
        tag.push(0);
        i += 1;
    }
    *chars = out;
    tag
}

/// The masks of the characters after normalization (which keeps every jamo and its order: Hangul's
/// normalization composes nothing and decomposes only what the font does not draw): the jamo masks
/// found again in order, `calt` on all but jamo.
pub(crate) fn masks(before: &[(char, usize)], tags: &[u32], after: &[(char, usize)]) -> Vec<u32> {
    let mut tagged = before.iter().zip(tags).filter(|(_, &t)| t != 0).peekable();
    after
        .iter()
        .map(|&(c, cl)| {
            let mut m = if is_jamo(c) { 0 } else { M_CALT };
            if let Some(&(&(tc, tcl), &t)) = tagged.peek() {
                if (tc, tcl) == (c, cl) {
                    m |= t;
                    tagged.next();
                }
            }
            m
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn vorg_records_and_default() {
        // VORG 1.0, default 880, records: glyph 3 → 900, glyph 10 → -5, glyph 70 → 1000
        let mut v = vec![0, 1, 0, 0, 0x03, 0x70, 0, 3];
        for (g, y) in [(3u16, 900i16), (10, -5), (70, 1000)] {
            v.extend(g.to_be_bytes());
            v.extend(y.to_be_bytes());
        }
        let y = |g| crate::vorg_y(&v, g);
        assert_eq!((y(3), y(10), y(70), y(0), y(11), y(65535)), (900, -5, 1000, 880, 880, 880));
        // a count larger than the table: only the records there are
        let mut short = v.clone();
        short[7] = 200;
        assert_eq!(crate::vorg_y(&short, 70), 1000);
        for k in 0..v.len() {
            crate::vorg_y(&v[..k], 70);
        }
    }
}
