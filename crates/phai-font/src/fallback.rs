//! Marks placed by their boxes when a font has no GPOS to place them, as HarfBuzz does for the default,
//! Arabic and Hebrew shapers: each mark goes above, below or beside its base by its (modified) combining
//! class (Unicode's classes 200-234: attached or not, left, centred or right; HarfBuzz's own for the
//! Hebrew, Arabic, Thai, Lao and Tibetan points), stacked on the marks of the same class before it, a
//! small gap (1/16 em) between; on a ligature, over the component it belongs to.
//!
//! Linear in the run: each mark is placed once against its base cluster's running box.

use crate::ot::{Info, Pos};
use crate::Font;

const ATTACHED_BELOW_LEFT: u8 = 200;
const ATTACHED_BELOW: u8 = 202;
const ATTACHED_ABOVE: u8 = 214;
const ATTACHED_ABOVE_RIGHT: u8 = 216;
const BELOW_LEFT: u8 = 218;
const BELOW: u8 = 220;
const BELOW_RIGHT: u8 = 222;
const ABOVE_LEFT: u8 = 228;
const ABOVE: u8 = 230;
const ABOVE_RIGHT: u8 = 232;
const DOUBLE_BELOW: u8 = 233;
const DOUBLE_ABOVE: u8 = 234;

/// HarfBuzz's modified class for a Unicode combining class (`shaper::modified_class`'s table).
fn m(ccc: u8) -> u8 {
    crate::shaper::modify_class(ccc)
}

/// A nonspacing mark's class for placing it: the positional classes kept, the Thai and Lao vowels and
/// tone marks given theirs, the Hebrew, Arabic, Thai, Lao and Tibetan points their places.
pub(crate) fn recategorize(c: char, class: u8) -> u8 {
    if class >= 200 {
        return class;
    }
    let u = c as u32;
    let mut class = class;
    if u & !0xFF == 0x0E00 {
        if class == 0 {
            match u {
                0x0E31 | 0x0E34..=0x0E37 | 0x0E47 | 0x0E4C..=0x0E4E => class = ABOVE_RIGHT,
                0x0EB1 | 0x0EB4..=0x0EB7 | 0x0EBB | 0x0ECC | 0x0ECD => class = ABOVE,
                0x0EBC => class = BELOW,
                _ => {}
            }
        } else if u == 0x0E3A {
            class = BELOW_RIGHT;
        }
    }
    let below = [10, 11, 12, 13, 14, 15, 16, 17, 18, 20, 22, 29, 32, 118, 129, 132];
    let above = [26, 27, 28, 30, 31, 33, 34, 35, 36, 122, 130];
    if below.iter().any(|&k| m(k) == class) {
        BELOW
    } else if above.iter().any(|&k| m(k) == class) {
        ABOVE
    } else if class == m(23) {
        ATTACHED_ABOVE
    } else if class == m(24) {
        ABOVE_RIGHT
    } else if class == m(25) || class == m(19) {
        ABOVE_LEFT
    } else if class == m(103) {
        BELOW_RIGHT
    } else if class == m(107) {
        ABOVE_RIGHT
    } else {
        class
    }
}

/// A glyph's box: x bearing, y bearing (its top), width, height (below zero).
#[derive(Clone, Copy)]
struct Ext {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

/// Whether the mark had a box to place it by (without one it stays where it was).
fn place(font: &Font, d: Dir, glyph: u16, p: &mut Pos, base: &mut Ext, class: u8) -> bool {
    let Some((mx, my, mw, mh)) = font.extents(glyph) else { return false };
    let y_gap = font.units_per_em as i32 / 16;
    p.x_off = 0;
    p.y_off = 0;
    p.x_off = match class {
        DOUBLE_BELOW | DOUBLE_ABOVE if d.horizontal => base.x + if d.backward { 0 } else { base.w } - mw / 2 - mx,
        ATTACHED_BELOW_LEFT | BELOW_LEFT | ABOVE_LEFT => base.x - mx,
        ATTACHED_ABOVE_RIGHT | BELOW_RIGHT | ABOVE_RIGHT => base.x + base.w - mw - mx,
        _ => base.x + (base.w - mw) / 2 - mx,
    };
    let attached = matches!(class, ATTACHED_BELOW_LEFT | ATTACHED_BELOW | ATTACHED_ABOVE | ATTACHED_ABOVE_RIGHT);
    match class {
        DOUBLE_BELOW | BELOW_LEFT | BELOW | BELOW_RIGHT | ATTACHED_BELOW_LEFT | ATTACHED_BELOW => {
            if !attached {
                base.h -= y_gap;
            }
            p.y_off = base.y + base.h - my;
            // never shift a below mark up
            if (y_gap > 0) == (p.y_off > 0) {
                base.h -= p.y_off;
                p.y_off = 0;
            }
            base.h += mh;
        }
        DOUBLE_ABOVE | ABOVE_LEFT | ABOVE | ABOVE_RIGHT | ATTACHED_ABOVE | ATTACHED_ABOVE_RIGHT => {
            if !attached {
                base.y += y_gap;
                base.h -= y_gap;
            }
            p.y_off = base.y - (my + mh);
            // nor an above mark down too far
            if (y_gap > 0) != (p.y_off > 0) {
                let correction = -(p.y_off / 2);
                base.y += correction;
                base.h -= correction;
                p.y_off += correction;
            }
            base.y -= mh;
            base.h += mh;
        }
        _ => {}
    }
    true
}

/// The marks after the base at `base` up to `end` placed around it.
fn around(font: &Font, buf: &[Info], pos: &mut [Pos], base: usize, end: usize, d: Dir) {
    let b = buf[base];
    let Some((_, by, _, bh)) = font.extents(b.id) else {
        // no box to go by: the marks only moved back, if they are to be
        for k in base + 1..end {
            if buf[k].mn && d.adjust {
                pos[k].x_off -= pos[k].x_adv;
                pos[k].y_off -= pos[k].y_adv;
            }
        }
        return;
    };
    // the base's advance for its width (works for glyphs with no ink too), its box from x = 0
    // top to bottom, from the base's vertical origin (HarfBuzz has taken it from the base's offset by now)
    let origin = if d.horizontal { 0 } else { font.v_origin(b.id) };
    let base_ext = Ext { x: 0, y: by + pos[base].y_off - origin, w: font.varied_advance(b.id), h: bh };
    let comps = (b.lig_n as i32).max(1);
    let rtl = d.backward;
    let (mut x_off, mut y_off) = if rtl { (0, 0) } else { (-pos[base].x_adv, -pos[base].y_adv) };
    let mut last_comp: i32 = -1;
    let mut last_class: u8 = 255;
    let mut comp_ext = base_ext;
    let mut cluster_ext = base_ext;
    for k in base + 1..end {
        if buf[k].cc != 0 {
            if comps > 1 {
                let mut this = buf[k].lig_comp as i32 - 1;
                if b.lig_id == 0 || b.lig_id != buf[k].lig_id || this >= comps {
                    this = comps - 1;
                }
                if last_comp != this {
                    last_comp = this;
                    last_class = 255;
                    comp_ext = base_ext;
                    let component = if d.lig_rtl { comps - 1 - this } else { this };
                    comp_ext.x += (component as i64 * comp_ext.w as i64 / comps as i64) as i32;
                    comp_ext.w /= comps;
                }
            }
            let class = buf[k].cc;
            if last_class != class {
                last_class = class;
                cluster_ext = comp_ext;
            }
            pos[k].boxed = place(font, d, buf[k].id, &mut pos[k], &mut cluster_ext, class);
            pos[k].x_adv = 0;
            pos[k].y_adv = 0;
            pos[k].x_off += x_off;
            pos[k].y_off += y_off;
        } else if rtl {
            x_off += pos[k].x_adv;
            y_off += pos[k].y_adv;
        } else {
            x_off -= pos[k].x_adv;
            y_off -= pos[k].y_adv;
        }
    }
}

/// The run's direction: right to left (or bottom to top), horizontal, and which way a ligature's
/// components go (the run's, or for a vertical run its script's).
#[derive(Clone, Copy)]
pub(crate) struct Dir {
    pub backward: bool,
    pub horizontal: bool,
    pub lig_rtl: bool,
    /// Marks moved back by their width when zeroed.
    pub adjust: bool,
}

/// Places every mark of the run (glyphs in logical order) that follows a base in its cluster.
pub(crate) fn position_marks(font: &Font, buf: &[Info], pos: &mut [Pos], d: Dir) {
    let n = buf.len();
    let skip = |g: &Info| g.umark || g.ign & crate::ot::IGN_DEFAULT != 0;
    let mut start = 0;
    for i in 1..=n {
        if i < n && skip(&buf[i]) {
            continue;
        }
        // one cluster of a base and its marks: start..i
        if i - start >= 2 {
            let mut k = start;
            while k < i {
                if !buf[k].umark {
                    let mut j = k + 1;
                    while j < i && skip(&buf[j]) {
                        j += 1;
                    }
                    around(font, buf, pos, k, j, d);
                    k = j;
                } else {
                    k += 1;
                }
            }
        }
        start = i;
    }
}
