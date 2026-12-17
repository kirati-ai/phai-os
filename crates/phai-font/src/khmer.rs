//! Khmer shaping, as Microsoft's "Developing OpenType Fonts for Khmer Script" describes it, with HarfBuzz's
//! choices where Windows differs (so that text looks as it does in Servo, Chrome and Firefox).
//!
//! The run is cut into syllables (`GRAMMAR`, what Uniscribe accepts); in each, a COENG + RO (the subscript
//! RO drawn to the left) moves to the front with its `pref` mask, and a pre-base vowel too; the split
//! vowels were split by normalization into U+17C1 and themselves. Then `pref`, `blwf`, `abvf`, `pstf` and
//! `cfar` within the syllable, then the presentation features. Marks keep their widths.

use crate::indic::{cat, insert_dotted_circles, syllable_ranges};
use crate::ot::{merge_clusters, Info};
use crate::syllable::Machine;
use std::sync::OnceLock;

const VABV: u8 = 20;
const VBLW: u8 = 21;
const VPRE: u8 = 22;
const VPST: u8 = 23;
const ROBATIC: u8 = 25;
const XGROUP: u8 = 26;
const YGROUP: u8 = 27;

/// The syllables of Khmer text (HarfBuzz's khmer machine; H is the specification's Coeng).
const GRAMMAR: &str = "
    c = C | Ra | V;
    cn = c ((ZWJ | ZWNJ)? Robatic)?;
    joiner = ZWJ | ZWNJ;
    xgroup = (joiner* Xgroup)*;
    ygroup = Ygroup*;
    matra_group = VPre? xgroup VBlw? xgroup (joiner? VAbv)? xgroup VPst?;
    syllable_tail = xgroup matra_group xgroup (H c)? ygroup;
    broken_cluster = Robatic? (H cn)* (H | syllable_tail);
    consonant_syllable = (cn | PLACEHOLDER | DOTTEDCIRCLE) broken_cluster;
";

pub(crate) mod kind {
    pub const CONSONANT: u8 = 0;
    pub const BROKEN: u8 = 1;
    pub const OTHER: u8 = 2;
}

pub(crate) fn machine() -> &'static Machine {
    static M: OnceLock<Machine> = OnceLock::new();
    M.get_or_init(|| {
        Machine::new(
            GRAMMAR,
            &[("consonant_syllable", kind::CONSONANT), ("broken_cluster", kind::BROKEN)],
            &[
                ("C", cat::C),
                ("V", cat::V),
                ("H", cat::H),
                ("ZWNJ", cat::ZWNJ),
                ("ZWJ", cat::ZWJ),
                ("PLACEHOLDER", cat::PLACEHOLDER),
                ("DOTTEDCIRCLE", cat::DOTTEDCIRCLE),
                ("Ra", cat::RA),
                ("VAbv", VABV),
                ("VBlw", VBLW),
                ("VPre", VPRE),
                ("VPst", VPST),
                ("Robatic", ROBATIC),
                ("Xgroup", XGROUP),
                ("Ygroup", YGROUP),
            ],
            kind::OTHER,
        )
    })
}

/// Mask bits of Khmer's features for some glyphs only (0 when the font lacks the feature).
pub(crate) const M_PREF: u32 = 1 << 8;
pub(crate) const M_BLWF: u32 = 1 << 9;
pub(crate) const M_ABVF: u32 = 1 << 10;
pub(crate) const M_PSTF: u32 = 1 << 11;
pub(crate) const M_CFAR: u32 = 1 << 12;

/// The features after reordering, within the syllable: (tag, mask).
pub(crate) const BASIC: [(&[u8; 4], u32); 5] = [(b"pref", M_PREF), (b"blwf", M_BLWF), (b"abvf", M_ABVF), (b"pstf", M_PSTF), (b"cfar", M_CFAR)];
/// Then for every glyph.
pub(crate) const PRESENTATION: [&[u8; 4]; 4] = [b"pres", b"abvs", b"blws", b"psts"];

/// Khmer splits these vowels into U+17C1 (drawn before) and themselves (drawn after).
pub(crate) fn decompose(c: char) -> Option<(char, Option<char>)> {
    match c {
        '\u{17BE}' | '\u{17BF}' | '\u{17C0}' | '\u{17C4}' | '\u{17C5}' => Some(('\u{17C1}', Some(c))),
        _ => crate::ucd::decompose(c),
    }
}

/// No composition after a mark (split vowels stay split).
pub(crate) fn compose(a: char, b: char) -> Option<char> {
    if crate::ucd::mark(a) {
        return None;
    }
    crate::ucd::compose(a, b)
}

/// Which of the masked features the font has (their bits; a feature it lacks marks nothing).
pub(crate) struct Plan {
    has: u32,
}

impl Plan {
    pub(crate) fn new(gsub: Option<&crate::ot::Table>, scripts: &[[u8; 4]], lang: Option<[u8; 4]>) -> Plan {
        let has = BASIC.iter().filter(|(t, _)| gsub.is_some_and(|g| g.has_feature(scripts, lang, t))).fold(0, |a, (_, m)| a | m);
        Plan { has }
    }

    /// Dotted circles for broken syllables, then each syllable reordered.
    pub(crate) fn reorder(&self, font: &crate::Font, buf: &mut Vec<Info>) {
        insert_dotted_circles(font, buf, kind::BROKEN, cat::DOTTEDCIRCLE, Some(cat::REPHA), None);
        for (s, e) in syllable_ranges(buf) {
            if matches!(buf[s].syllable & 0x0F, kind::CONSONANT | kind::BROKEN) {
                self.reorder_syllable(buf, s, e);
            }
        }
    }

    fn reorder_syllable(&self, buf: &mut [Info], start: usize, end: usize) {
        // everything after the first glyph may take a below, above or post form
        let m = self.has & (M_BLWF | M_ABVF | M_PSTF);
        for g in &mut buf[start + 1..end] {
            g.mask |= m;
        }
        let mut coengs = 0;
        let mut i = start + 1;
        while i < end {
            let c = buf[i].cat;
            if c == cat::H && coengs <= 2 && i + 1 < end {
                coengs += 1;
                if buf[i + 1].cat == cat::RA {
                    // COENG + RO: to the front, with pref; what follows may take cfar
                    buf[i].mask |= self.has & M_PREF;
                    buf[i + 1].mask |= self.has & M_PREF;
                    merge_clusters(buf, start, i + 2);
                    buf[start..i + 2].rotate_right(2);
                    if self.has & M_CFAR != 0 {
                        for g in &mut buf[i + 2..end] {
                            g.mask |= M_CFAR;
                        }
                    }
                    coengs = 2;
                }
            } else if c == VPRE {
                merge_clusters(buf, start, i + 1);
                buf[start..=i].rotate_right(1);
            }
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syllables() {
        let m = machine();
        // KA, COENG, RO, VOWEL SIGN E (pre-base)
        assert_eq!(m.syllables(&[cat::C, cat::H, cat::RA, VPRE]), [(0, 4, kind::CONSONANT)]);
        // a vowel sign alone: broken
        assert_eq!(m.syllables(&[VPST]), [(0, 1, kind::BROKEN)]);
        assert_eq!(m.syllables(&[0]), [(0, 1, kind::OTHER)]);
    }
}
