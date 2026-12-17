//! Myanmar shaping, as Microsoft's "Developing OpenType Fonts for Myanmar Script" describes it (fonts for
//! `mym2`), with HarfBuzz's choices where Windows differs (so that text looks as it does in Servo, Chrome
//! and Firefox). Fonts made for the old `mymr` tag, or for no script, are shaped as other scripts.
//!
//! The run is cut into syllables (`GRAMMAR`); in each, the base is found (after a kinzi: NGA, ASAT,
//! VIRAMA), the medial RA and the pre-base vowel move before it and everything is sorted by position,
//! the clusters of what moved made one. Then `rphf`, `pref`, `blwf` and `pstf`, each within its
//! syllable, then the presentation features. Marks lose their widths before GPOS.

use crate::indic::{cat, insert_dotted_circles, pos, syllable_ranges};
use crate::ot::{merge_clusters, Info, LIGATED};
use crate::syllable::Machine;
use std::sync::OnceLock;

const VABV: u8 = 20;
const VBLW: u8 = 21;
const VPRE: u8 = 22;
const VPST: u8 = 23;
const AS: u8 = 32;
const MH: u8 = 35;
const MR: u8 = 36;
const MW: u8 = 37;
const MY: u8 = 38;
const PT: u8 = 39;
const VS: u8 = 40;
const ML: u8 = 41;

/// The syllables of Myanmar text (HarfBuzz's myanmar machine). IV is an independent vowel, DB the dot
/// below, GB a generic base, As the asat, M* the medials, PT Pwo tones, VS variation selectors.
const GRAMMAR: &str = "
    j = ZWJ | ZWNJ;
    k = Ra As H;
    sm = SM | SMPst;
    c = C | Ra;
    medial_group = MY? As? MR? ((MW MH? ML? | MH ML? | ML) As?)?;
    main_vowel_group = (VPre VS?)* VAbv* VBlw* A* (DB As?)?;
    post_vowel_group = VPst MH? ML? As* VAbv* A* (DB As?)?;
    tone_group = sm | PT A* DB? As?;
    complex_syllable_tail = As* medial_group main_vowel_group post_vowel_group* tone_group* j?;
    syllable_tail = (H (c | IV) VS?)* (H | complex_syllable_tail);
    consonant_syllable = (k | CS)? (c | IV | GB | DOTTEDCIRCLE) VS? syllable_tail;
    broken_cluster = k? VS? syllable_tail;
";

pub(crate) mod kind {
    pub const CONSONANT: u8 = 0;
    pub const BROKEN: u8 = 2;
    pub const OTHER: u8 = 3;
}

pub(crate) fn machine() -> &'static Machine {
    static M: OnceLock<Machine> = OnceLock::new();
    M.get_or_init(|| {
        Machine::new(
            GRAMMAR,
            &[("consonant_syllable", kind::CONSONANT), ("j | SMPst", kind::OTHER), ("broken_cluster", kind::BROKEN)],
            &[
                ("C", cat::C),
                ("IV", cat::V),
                ("DB", cat::N),
                ("H", cat::H),
                ("ZWNJ", cat::ZWNJ),
                ("ZWJ", cat::ZWJ),
                ("SM", cat::SM),
                ("GB", cat::PLACEHOLDER),
                ("DOTTEDCIRCLE", cat::DOTTEDCIRCLE),
                ("A", cat::A),
                ("Ra", cat::RA),
                ("CS", cat::CS),
                ("SMPst", cat::SMPST),
                ("VAbv", VABV),
                ("VBlw", VBLW),
                ("VPre", VPRE),
                ("VPst", VPST),
                ("As", AS),
                ("MH", MH),
                ("MR", MR),
                ("MW", MW),
                ("MY", MY),
                ("PT", PT),
                ("VS", VS),
                ("ML", ML),
            ],
            kind::OTHER,
        )
    })
}

/// The features after reordering, each alone and within its syllable.
pub(crate) const BASIC: [&[u8; 4]; 4] = [b"rphf", b"pref", b"blwf", b"pstf"];
/// Then for every glyph.
pub(crate) const PRESENTATION: [&[u8; 4]; 4] = [b"pres", b"abvs", b"blws", b"psts"];

fn is_consonant(g: &Info) -> bool {
    g.done & LIGATED == 0 && matches!(g.cat, cat::C | cat::CS | cat::RA | cat::CM | cat::V | cat::PLACEHOLDER | cat::DOTTEDCIRCLE)
}

/// Dotted circles for broken syllables, then each syllable reordered.
pub(crate) fn reorder(font: &crate::Font, buf: &mut Vec<Info>) {
    insert_dotted_circles(font, buf, kind::BROKEN, cat::DOTTEDCIRCLE, None, None);
    for (s, e) in syllable_ranges(buf) {
        if matches!(buf[s].syllable & 0x0F, kind::CONSONANT | kind::BROKEN) {
            reorder_syllable(buf, s, e);
        }
    }
}

fn reorder_syllable(buf: &mut [Info], start: usize, end: usize) {
    // a kinzi (Ra, asat, virama) is not the base; the base is the first consonant after it
    let has_kinzi = start + 3 <= end && buf[start].cat == cat::RA && buf[start + 1].cat == AS && buf[start + 2].cat == cat::H;
    let limit = if has_kinzi { start + 3 } else { start };
    let mut base = if has_kinzi { start } else { limit };
    if let Some(i) = (limit..end).find(|&i| is_consonant(&buf[i])) {
        base = i;
    }
    let mut i = start;
    while i < limit {
        buf[i].ipos = pos::AFTER_MAIN;
        i += 1;
    }
    while i < base {
        buf[i].ipos = pos::PRE_C;
        i += 1;
    }
    if i < end {
        buf[i].ipos = pos::BASE_C;
        i += 1;
    }
    let mut p = pos::AFTER_MAIN;
    for k in i..end {
        let c = buf[k].cat;
        let np = match c {
            MR => pos::PRE_C,
            VPRE => pos::PRE_M,
            VS => buf[k - 1].ipos,
            VBLW if p == pos::AFTER_MAIN => {
                p = pos::BELOW_C;
                p
            }
            cat::A if p == pos::BELOW_C => pos::BEFORE_SUB,
            VBLW if p == pos::BELOW_C => p,
            _ if p == pos::BELOW_C => {
                p = pos::AFTER_SUB;
                p
            }
            _ => p,
        };
        buf[k].ipos = np;
    }
    // by position, stably: each glyph moved back merges the clusters it passed
    for k in start + 1..end {
        let item = buf[k];
        let mut j = k;
        while j > start && buf[j - 1].ipos > item.ipos {
            j -= 1;
        }
        if j != k {
            merge_clusters(buf, j, k + 1);
            buf[j..=k].rotate_right(1);
        }
    }
    // a run of pre-base vowels turned round, each with its variation selector after it
    let mut first = end;
    let mut last = end;
    for k in start..end {
        if buf[k].ipos == pos::PRE_M {
            if first == end {
                first = k;
            }
            last = k;
        }
    }
    if first < last {
        buf[first..=last].reverse();
        let mut s = first;
        for k in first..=last {
            if buf[k].cat == VPRE {
                buf[s..=k].reverse();
                s = k + 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syllables() {
        let m = machine();
        // KA, MEDIAL RA, VOWEL SIGN E
        assert_eq!(m.syllables(&[cat::C, MR, VPRE]), [(0, 3, kind::CONSONANT)]);
        // a kinzi on KA
        assert_eq!(m.syllables(&[cat::RA, AS, cat::H, cat::C]), [(0, 4, kind::CONSONANT)]);
        // a vowel sign alone: broken; a joiner alone: other
        assert_eq!(m.syllables(&[VPST]), [(0, 1, kind::BROKEN)]);
        assert_eq!(m.syllables(&[cat::ZWJ]), [(0, 1, kind::OTHER)]);
    }
}
