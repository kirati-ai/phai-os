//! Indic shaping: Devanagari, Bengali, Gurmukhi, Gujarati, Oriya, Tamil, Telugu, Kannada and Malayalam,
//! as Microsoft's "Developing OpenType Fonts for Devanagari Script" and its sister specifications
//! describe it, with the choices HarfBuzz made where they are silent or Windows differs (so that text
//! looks as it does in Servo, Chrome and Firefox).
//!
//! 1. Each character has a category (consonant, matra, halant...) and a position (pre-base, below...),
//!    from Unicode's Indic_Syllabic_Category and Indic_Positional_Category (`ucd::indic`).
//! 2. The run is cut into syllables by a grammar (`GRAMMAR`).
//! 3. Initial reordering, per syllable: the base consonant is found, a reph (Ra + halant) is marked,
//!    pre-base matras move to the front, everything is sorted by position; each glyph is told which
//!    basic features (`rphf`, `half`, `blwf`...) may touch it.
//! 4. The basic features run one by one, each within its syllable.
//! 5. Final reordering: a pre-base matra moves to after the half forms, the reph to its place, a pre-base
//!    reordering Ra before the base.
//! 6. The presentation features run, then GPOS. Marks keep their widths (no zeroing).

use crate::ot::{merge_clusters, Info, Table, LIGATED, MULTIPLIED, SUBSTITUTED};
use crate::syllable::Machine;
use crate::Font;
use std::sync::OnceLock;

/// Categories (HarfBuzz's numbers, so the tables read the same).
#[allow(dead_code)]
pub(crate) mod cat {
    pub const X: u8 = 0;
    pub const C: u8 = 1;
    pub const V: u8 = 2;
    pub const N: u8 = 3;
    pub const H: u8 = 4;
    pub const ZWNJ: u8 = 5;
    pub const ZWJ: u8 = 6;
    pub const M: u8 = 7;
    pub const SM: u8 = 8;
    pub const A: u8 = 9;
    pub const PLACEHOLDER: u8 = 10;
    pub const DOTTEDCIRCLE: u8 = 11;
    pub const RS: u8 = 12;
    pub const MPST: u8 = 13;
    pub const REPHA: u8 = 14;
    pub const RA: u8 = 15;
    pub const CM: u8 = 16;
    pub const SYMBOL: u8 = 17;
    pub const CS: u8 = 18;
    pub const SMPST: u8 = 57;
}

/// Positions in a syllable, in the order the reordering sorts them.
#[allow(dead_code)]
pub(crate) mod pos {
    pub const START: u8 = 0;
    pub const RA_TO_BECOME_REPH: u8 = 1;
    pub const PRE_M: u8 = 2;
    pub const PRE_C: u8 = 3;
    pub const BASE_C: u8 = 4;
    pub const AFTER_MAIN: u8 = 5;
    pub const ABOVE_C: u8 = 6;
    pub const BEFORE_SUB: u8 = 7;
    pub const BELOW_C: u8 = 8;
    pub const AFTER_SUB: u8 = 9;
    pub const BEFORE_POST: u8 = 10;
    pub const POST_C: u8 = 11;
    pub const AFTER_POST: u8 = 12;
    pub const SMVD: u8 = 13;
    pub const END: u8 = 14;
}

const fn flag(c: u8) -> u64 {
    1u64 << c
}

const CONSONANT: u64 = flag(cat::C) | flag(cat::CS) | flag(cat::RA) | flag(cat::CM) | flag(cat::V) | flag(cat::PLACEHOLDER) | flag(cat::DOTTEDCIRCLE);
const JOINER: u64 = flag(cat::ZWJ) | flag(cat::ZWNJ);
const MATRA: u64 = flag(cat::M) | flag(cat::MPST);

/// A glyph's category is one of `flags` (a glyph a ligature made is none of them).
fn is_one_of(g: &Info, flags: u64) -> bool {
    g.done & LIGATED == 0 && flag(g.cat.min(63)) & flags != 0
}
fn is_consonant(g: &Info) -> bool {
    is_one_of(g, CONSONANT)
}
fn is_joiner(g: &Info) -> bool {
    is_one_of(g, JOINER)
}
fn is_halant(g: &Info) -> bool {
    is_one_of(g, flag(cat::H))
}

/// The syllables of Indic text (HarfBuzz's indic machine, from the specifications' syllable rules).
const GRAMMAR: &str = "
    c = C | Ra;
    n = ((ZWNJ? RS)? (N N?)?);
    z = ZWJ | ZWNJ;
    reph = Ra H | Repha;
    sm = SM | SMPst;
    cn = c ZWJ? n?;
    symbol = Symbol N?;
    matra_group = z* (M | sm? MPst) N? H?;
    syllable_tail = (z? sm sm? ZWNJ?)? A*;
    halant_group = z? H (ZWJ N?)?;
    final_halant_group = halant_group | H ZWNJ;
    medial_group = CM?;
    halant_or_matra_group = final_halant_group | matra_group*;
    complex_syllable_tail = (halant_group cn)* medial_group halant_or_matra_group syllable_tail;
    consonant_syllable = (Repha | CS)? cn complex_syllable_tail;
    vowel_syllable = reph? V n? (ZWJ | complex_syllable_tail);
    standalone_cluster = ((Repha | CS)? PLACEHOLDER | reph? DOTTEDCIRCLE) n? complex_syllable_tail;
    symbol_cluster = symbol syllable_tail;
    broken_cluster = reph? n? complex_syllable_tail;
";

/// Syllable kinds, in the grammar's order of preference.
pub(crate) mod kind {
    pub const CONSONANT: u8 = 0;
    pub const VOWEL: u8 = 1;
    pub const STANDALONE: u8 = 2;
    pub const SYMBOL: u8 = 3;
    pub const BROKEN: u8 = 4;
    pub const OTHER: u8 = 5;
}

pub(crate) fn machine() -> &'static Machine {
    static M: OnceLock<Machine> = OnceLock::new();
    M.get_or_init(|| {
        Machine::new(
            GRAMMAR,
            // a superscript digit alone is not a broken syllable (no dotted circle)
            &[
                ("consonant_syllable", kind::CONSONANT),
                ("vowel_syllable", kind::VOWEL),
                ("standalone_cluster", kind::STANDALONE),
                ("symbol_cluster", kind::SYMBOL),
                ("SMPst", kind::OTHER),
                ("broken_cluster", kind::BROKEN),
            ],
            &[
                ("C", cat::C),
                ("V", cat::V),
                ("N", cat::N),
                ("H", cat::H),
                ("ZWNJ", cat::ZWNJ),
                ("ZWJ", cat::ZWJ),
                ("M", cat::M),
                ("SM", cat::SM),
                ("A", cat::A),
                ("PLACEHOLDER", cat::PLACEHOLDER),
                ("DOTTEDCIRCLE", cat::DOTTEDCIRCLE),
                ("RS", cat::RS),
                ("MPst", cat::MPST),
                ("Repha", cat::REPHA),
                ("Ra", cat::RA),
                ("CM", cat::CM),
                ("Symbol", cat::SYMBOL),
                ("CS", cat::CS),
                ("SMPst", cat::SMPST),
            ],
            kind::OTHER,
        )
    })
}

/// Marks each glyph with its syllable: (serial << 4) | kind, the serial counting 1..15 round.
pub(crate) fn find_syllables(m: &Machine, buf: &mut [Info]) -> bool {
    let cats: Vec<u8> = buf.iter().map(|g| g.cat).collect();
    let mut serial = 1u8;
    let mut broken = false;
    for (s, e, k) in m.syllables(&cats) {
        for g in &mut buf[s..e] {
            g.syllable = (serial << 4) | k;
        }
        broken |= k == kind::BROKEN;
        serial = if serial == 15 { 1 } else { serial + 1 };
    }
    broken
}

/// The ranges of glyphs that share a syllable.
pub(crate) fn syllable_ranges(buf: &[Info]) -> Vec<(usize, usize)> {
    let mut v = vec![];
    let mut s = 0;
    while s < buf.len() {
        let mut e = s + 1;
        while e < buf.len() && buf[e].syllable == buf[s].syllable {
            e += 1;
        }
        v.push((s, e));
        s = e;
    }
    v
}

/// U+25CC DOTTED CIRCLE put before the marks of a broken syllable (after a leading repha), as the
/// font's glyph for it, when the font has one.
pub(crate) fn insert_dotted_circles(font: &Font, buf: &mut Vec<Info>, broken: u8, dc_cat: u8, repha: Option<u8>, dc_pos: Option<u8>) {
    let dc = font.glyph('\u{25CC}');
    if dc == 0 || !buf.iter().any(|g| g.syllable & 0x0F == broken) {
        return;
    }
    let mut out = Vec::with_capacity(buf.len() + 8);
    let mut last = 0u8;
    let mut i = 0;
    while i < buf.len() {
        let g = buf[i];
        if g.syllable != last && g.syllable & 0x0F == broken {
            last = g.syllable;
            // as HarfBuzz's: no glyph class (GSUB set the classes before), no character properties
            let mut d = Info { id: dc, cluster: g.cluster, mask: g.mask, syllable: g.syllable, cat: dc_cat, class: 0, letter: false, ..Default::default() };
            if let Some(p) = dc_pos {
                d.ipos = p;
            }
            if let Some(r) = repha {
                while i < buf.len() && buf[i].syllable == last && buf[i].cat == r {
                    out.push(buf[i]);
                    i += 1;
                }
            }
            out.push(d);
        } else {
            out.push(g);
            i += 1;
        }
    }
    *buf = out;
}

#[derive(Clone, Copy, PartialEq)]
enum RephPos {
    AfterMain,
    BeforeSub,
    AfterSub,
    BeforePost,
    AfterPost,
}

#[derive(Clone, Copy, PartialEq)]
enum RephMode {
    /// Ra, halant.
    Implicit,
    /// Ra, halant, ZWJ.
    Explicit,
    /// An encoded repha character, moved.
    LogRepha,
}

#[derive(Clone, Copy)]
struct Config {
    old_spec: bool,
    virama: char,
    reph_pos: RephPos,
    reph_mode: RephMode,
    /// `blwf` on pre-base consonants too (else post-base only).
    blwf_pre: bool,
}

fn config(iso: &[u8; 4]) -> Config {
    use RephMode::*;
    use RephPos::*;
    let c = |old_spec, virama, reph_pos, reph_mode, blwf_pre| Config { old_spec, virama, reph_pos, reph_mode, blwf_pre };
    match iso {
        b"Deva" => c(true, '\u{094D}', BeforePost, Implicit, true),
        b"Beng" => c(true, '\u{09CD}', AfterSub, Implicit, true),
        b"Guru" => c(true, '\u{0A4D}', BeforeSub, Implicit, true),
        b"Gujr" => c(true, '\u{0ACD}', BeforePost, Implicit, true),
        b"Orya" => c(true, '\u{0B4D}', AfterMain, Implicit, true),
        b"Taml" => c(true, '\u{0BCD}', AfterPost, Implicit, true),
        b"Telu" => c(true, '\u{0C4D}', AfterPost, Explicit, false),
        b"Knda" => c(true, '\u{0CCD}', AfterPost, Implicit, false),
        b"Mlym" => c(true, '\u{0D4D}', AfterMain, LogRepha, true),
        b"Sinh" => c(false, '\u{0DCA}', AfterPost, Explicit, true),
        _ => c(false, '\0', BeforePost, Implicit, true),
    }
}

/// The scripts this shaper serves.
pub(crate) fn serves(iso: &[u8; 4]) -> bool {
    matches!(iso, b"Deva" | b"Beng" | b"Guru" | b"Gujr" | b"Orya" | b"Taml" | b"Telu" | b"Knda" | b"Mlym")
}

/// Mask bits of the features applied to some glyphs only.
pub(crate) const M_RPHF: u32 = 1 << 8;
pub(crate) const M_PREF: u32 = 1 << 9;
pub(crate) const M_BLWF: u32 = 1 << 10;
pub(crate) const M_ABVF: u32 = 1 << 11;
pub(crate) const M_HALF: u32 = 1 << 12;
pub(crate) const M_PSTF: u32 = 1 << 13;
pub(crate) const M_INIT: u32 = 1 << 14;

/// The basic features, one stage each, after initial reordering: (tag, its mask; MAX all glyphs).
pub(crate) const BASIC: [(&[u8; 4], u32); 11] = [
    (b"nukt", u32::MAX),
    (b"akhn", u32::MAX),
    (b"rphf", M_RPHF),
    (b"rkrf", u32::MAX),
    (b"pref", M_PREF),
    (b"blwf", M_BLWF),
    (b"abvf", M_ABVF),
    (b"half", M_HALF),
    (b"pstf", M_PSTF),
    (b"vatu", u32::MAX),
    (b"cjct", u32::MAX),
];

/// The presentation features, together after final reordering.
pub(crate) const PRESENTATION: [(&[u8; 4], u32); 6] = [(b"init", M_INIT), (b"pres", u32::MAX), (b"abvs", u32::MAX), (b"blws", u32::MAX), (b"psts", u32::MAX), (b"haln", u32::MAX)];

/// What one run's shaping knows: the script's rules, the font's features.
pub(crate) struct Plan {
    iso: [u8; 4],
    cfg: Config,
    old_spec: bool,
    zero_context: bool,
    virama: u16,
    rphf: Vec<u16>,
    pref: Vec<u16>,
    blwf: Vec<u16>,
    pstf: Vec<u16>,
    vatu: Vec<u16>,
    has_rphf: bool,
    has_pref: bool,
    /// Consonants' positions as the font's features say, each glyph asked once.
    positions: std::sync::Mutex<std::collections::HashMap<u16, u8>>,
}

impl Plan {
    pub(crate) fn new(font: &Font, gsub: Option<&Table>, iso: [u8; 4], scripts: &[[u8; 4]], lang: Option<[u8; 4]>) -> Plan {
        let cfg = config(&iso);
        let chosen = gsub.and_then(|g| g.chosen_script(scripts));
        // a font for the second Indic specification has a script tag ending in '2' (dev2...)
        let old_spec = cfg.old_spec && chosen.is_none_or(|t| t[3] != b'2');
        let lk = |tag: &[u8; 4]| -> Vec<u16> { gsub.map(|g| g.lookups_with(scripts, lang, &[(*tag, 1)], false).into_iter().map(|l| l.0).collect()).unwrap_or_default() };
        let virama = if cfg.virama == '\0' { 0 } else { font.glyph(cfg.virama) };
        let rphf = lk(b"rphf");
        let pref = lk(b"pref");
        Plan {
            iso,
            cfg,
            old_spec,
            // Windows matches the features' rules with no context for the old specification (but
            // Malayalam), with context for the new
            zero_context: old_spec && iso != *b"Mlym",
            virama,
            has_rphf: !rphf.is_empty() || gsub.is_some_and(|g| g.has_feature(scripts, lang, b"rphf")),
            has_pref: !pref.is_empty() || gsub.is_some_and(|g| g.has_feature(scripts, lang, b"pref")),
            rphf,
            pref,
            blwf: lk(b"blwf"),
            pstf: lk(b"pstf"),
            vatu: lk(b"vatu"),
            positions: Default::default(),
        }
    }

    fn would(&self, gsub: Option<&Table>, lookups: &[u16], glyphs: &[u16]) -> bool {
        let Some(t) = gsub else { return false };
        lookups.iter().any(|&l| t.would_apply(l, glyphs, self.zero_context))
    }

    /// A consonant's position from the font: below-base if `blwf` or `vatu` would make its below form
    /// with the virama (either order: some fonts copied old-specification rules), post-base if `pstf` or
    /// `pref` would; else a base.
    fn consonant_position(&self, gsub: Option<&Table>, c: u16) -> u8 {
        let v = self.virama;
        let both = |l: &[u16]| self.would(gsub, l, &[v, c]) || self.would(gsub, l, &[c, v]);
        if both(&self.blwf) || both(&self.vatu) {
            pos::BELOW_C
        } else if both(&self.pstf) || both(&self.pref) {
            pos::POST_C
        } else {
            pos::BASE_C
        }
    }

    /// After `ccmp` and `locl`: positions of consonants from the font, dotted circles for broken
    /// syllables, and each syllable reordered.
    pub(crate) fn initial_reordering(&self, font: &Font, gsub: Option<&Table>, buf: &mut Vec<Info>) {
        if self.virama != 0 {
            let mut seen = self.positions.lock().unwrap_or_else(|e| e.into_inner());
            for g in buf.iter_mut() {
                if g.ipos == pos::BASE_C {
                    g.ipos = *seen.entry(g.id).or_insert_with(|| self.consonant_position(gsub, g.id));
                }
            }
        }
        insert_dotted_circles(font, buf, kind::BROKEN, cat::DOTTEDCIRCLE, Some(cat::REPHA), Some(pos::END));
        for (s, e) in syllable_ranges(buf) {
            match buf[s].syllable & 0x0F {
                kind::CONSONANT | kind::VOWEL | kind::STANDALONE | kind::BROKEN => self.reorder_syllable(gsub, buf, s, e),
                _ => {}
            }
        }
    }

    /// Initial reordering of one syllable (the specification's steps 1 to 3, and the masks).
    fn reorder_syllable(&self, gsub: Option<&Table>, buf: &mut [Info], start: usize, end: usize) {
        // Kannada: Ra, halant, ZWJ behaves as Ra, ZWJ, halant (older text)
        if self.iso == *b"Knda" && start + 3 <= end && is_one_of(&buf[start], flag(cat::RA)) && is_one_of(&buf[start + 1], flag(cat::H)) && is_one_of(&buf[start + 2], flag(cat::ZWJ)) {
            merge_clusters(buf, start + 1, start + 3);
            buf.swap(start + 1, start + 2);
        }
        // 1. the base consonant: from the end, the last consonant without a below-base or post-base
        // form; a syllable starting with Ra + halant (a reph) leaves the Ra out
        let mut base = end;
        let mut has_reph = false;
        let mut limit = start;
        let mode = self.cfg.reph_mode;
        if self.has_rphf && start + 3 <= end && ((mode == RephMode::Implicit && !is_joiner(&buf[start + 2])) || (mode == RephMode::Explicit && buf[start + 2].cat == cat::ZWJ)) {
            let glyphs = [buf[start].id, buf[start + 1].id, if mode == RephMode::Explicit { buf[start + 2].id } else { 0 }];
            if self.would(gsub, &self.rphf, &glyphs[..2]) || (mode == RephMode::Explicit && self.would(gsub, &self.rphf, &glyphs)) {
                limit += 2;
                while limit < end && is_joiner(&buf[limit]) {
                    limit += 1;
                }
                base = start;
                has_reph = true;
            }
        } else if mode == RephMode::LogRepha && buf[start].cat == cat::REPHA {
            limit += 1;
            while limit < end && is_joiner(&buf[limit]) {
                limit += 1;
            }
            base = start;
            has_reph = true;
        }
        let mut i = end;
        let mut seen_below = false;
        loop {
            i -= 1;
            let g = buf[i];
            if is_consonant(&g) {
                if g.ipos != pos::BELOW_C && (g.ipos != pos::POST_C || seen_below) {
                    base = i;
                    break;
                }
                if g.ipos == pos::BELOW_C {
                    seen_below = true;
                }
                base = i;
            } else if start < i && g.cat == cat::ZWJ && buf[i - 1].cat == cat::H {
                // a ZWJ after a halant asks for a half form: the search stops
                break;
            }
            if i <= limit {
                break;
            }
        }
        // a reph needs another consonant: alone, the Ra is the base
        if has_reph && base == start && limit - base <= 2 {
            has_reph = false;
        }
        // 2, 3. matras were split and marks put in order by normalization; now positions
        for g in &mut buf[start..base] {
            g.ipos = g.ipos.min(pos::PRE_C);
        }
        if base < end {
            buf[base].ipos = pos::BASE_C;
        }
        if has_reph {
            buf[start].ipos = pos::RA_TO_BECOME_REPH;
        }
        // old specification: the first post-base halant moves after the last consonant (not Kannada's
        // when a halant is already there)
        if self.old_spec {
            let no_double = self.iso == *b"Knda";
            for i in base + 1..end {
                if buf[i].cat == cat::H {
                    let mut j = end - 1;
                    while j > i {
                        if is_consonant(&buf[j]) || (no_double && buf[j].cat == cat::H) {
                            break;
                        }
                        j -= 1;
                    }
                    if buf[j].cat != cat::H && j > i {
                        buf[i..=j].rotate_left(1);
                    }
                    break;
                }
            }
        }
        // small marks move with what is before them
        let mut last_pos = pos::START;
        for i in start..end {
            let g = buf[i];
            if flag(g.cat.min(63)) & (flag(cat::ZWJ) | flag(cat::ZWNJ) | flag(cat::N) | flag(cat::RS) | flag(cat::CM) | flag(cat::H)) != 0 {
                let mut p = last_pos;
                if g.cat == cat::H && p == pos::PRE_M {
                    // a halant does not go with a left matra (as Uniscribe)
                    for j in (start + 1..=i).rev() {
                        if buf[j - 1].ipos != pos::PRE_M {
                            p = buf[j - 1].ipos;
                            break;
                        }
                    }
                }
                buf[i].ipos = p;
            } else if g.ipos != pos::SMVD {
                if g.cat == cat::MPST && i > start && buf[i - 1].cat == cat::SM {
                    buf[i - 1].ipos = g.ipos;
                }
                last_pos = g.ipos;
            }
        }
        // post-base consonants take what is before them since the last consonant or matra
        let mut last = base;
        for i in base + 1..end {
            if is_consonant(&buf[i]) {
                let p = buf[i].ipos;
                for g in &mut buf[last + 1..i] {
                    if g.ipos < pos::SMVD {
                        g.ipos = p;
                    }
                }
                last = i;
            } else if flag(buf[i].cat.min(63)) & MATRA != 0 {
                last = i;
            }
        }
        // sort by position, stably; each glyph's old place kept to know what moved
        let syllable = buf[start].syllable;
        let mut order: Vec<(Info, usize)> = buf[start..end].iter().copied().zip(0..).collect();
        order.sort_by_key(|(g, _)| g.ipos);
        let old_at: Vec<usize> = order.iter().map(|o| o.1).collect();
        for (k, (g, _)) in order.into_iter().enumerate() {
            buf[start + k] = g;
        }
        // the base again; a run of left matras turned round (their nuktas and halants kept after them)
        let mut first_left = end;
        let mut last_left = end;
        base = end;
        for i in start..end {
            if buf[i].ipos == pos::BASE_C {
                base = i;
                break;
            } else if buf[i].ipos == pos::PRE_M {
                if first_left == end {
                    first_left = i;
                }
                last_left = i;
            }
        }
        let mut old_at = old_at;
        if first_left < last_left {
            buf[first_left..=last_left].reverse();
            old_at[first_left - start..=last_left - start].reverse();
            let mut i = first_left;
            for j in first_left..=last_left {
                if flag(buf[j].cat.min(63)) & MATRA != 0 {
                    buf[i..=j].reverse();
                    old_at[i - start..=j - start].reverse();
                    i = j + 1;
                }
            }
        }
        // clusters after the base made one with what moved across them (old specification: all)
        if self.old_spec || end - start > 127 {
            merge_clusters(buf, base, end);
        } else {
            // each cycle of the permutation from its old places to its new ones
            let mut done = vec![false; end - start];
            for i in base..end {
                if done[i - start] {
                    continue;
                }
                let (mut min, mut max) = (i, i);
                let mut j = start + old_at[i - start];
                while j != i && !done[j - start] {
                    min = min.min(j);
                    max = max.max(j);
                    done[j - start] = true;
                    j = start + old_at[j - start];
                }
                done[i - start] = true;
                if min != max {
                    merge_clusters(buf, base.max(min), max + 1);
                }
            }
        }
        for g in &mut buf[start..end] {
            g.syllable = syllable;
        }
        // masks: the reph, the pre-base consonants (half, and blwf in the new specification), the
        // post-base ones (blwf, abvf, pstf)
        for g in &mut buf[start..end] {
            if g.ipos != pos::RA_TO_BECOME_REPH {
                break;
            }
            g.mask |= M_RPHF;
        }
        let mut pre = M_HALF;
        if !self.old_spec && self.cfg.blwf_pre {
            pre |= M_BLWF;
        }
        for g in &mut buf[start..base] {
            g.mask |= pre;
        }
        for g in &mut buf[(base + 1).min(end)..end] {
            g.mask |= M_BLWF | M_ABVF | M_PSTF;
        }
        // old-specification Devanagari: Ra, halant before the base takes blwf (the eyelash Ra) unless a
        // ZWJ asks otherwise
        if self.old_spec && self.iso == *b"Deva" {
            for i in start..base.saturating_sub(1) {
                if buf[i].cat == cat::RA && buf[i + 1].cat == cat::H && (i + 2 == base || buf[i + 2].cat != cat::ZWJ) {
                    buf[i].mask |= M_BLWF;
                    buf[i + 1].mask |= M_BLWF;
                }
            }
        }
        // a halant, Ra the font reorders before the base (pref)
        if self.has_pref && base + 2 < end {
            for i in base + 1..end - 1 {
                if self.would(gsub, &self.pref, &[buf[i].id, buf[i + 1].id]) {
                    buf[i].mask |= M_PREF;
                    buf[i + 1].mask |= M_PREF;
                    break;
                }
            }
        }
        // ZWNJ stops half forms before it
        for i in start + 1..end {
            if is_joiner(&buf[i]) {
                let non_joiner = buf[i].cat == cat::ZWNJ;
                let mut j = i;
                loop {
                    j -= 1;
                    if non_joiner {
                        buf[j].mask &= !M_HALF;
                    }
                    if j <= start || is_consonant(&buf[j]) {
                        break;
                    }
                }
            }
        }
    }

    /// After the basic features: matras, reph and pre-base Ra to their final places.
    pub(crate) fn final_reordering(&self, buf: &mut [Info]) {
        for (s, e) in syllable_ranges(buf) {
            self.final_syllable(buf, s, e);
        }
    }

    fn final_syllable(&self, buf: &mut [Info], start: usize, end: usize) {
        // a virama a ligature or multiple substitution lost its category to is a halant again
        if self.virama != 0 {
            for g in &mut buf[start..end] {
                if g.id == self.virama && g.done & LIGATED != 0 && g.done & MULTIPLIED != 0 {
                    g.cat = cat::H;
                    g.done &= !(LIGATED | MULTIPLIED);
                }
            }
        }
        let lig_only = |g: &Info| g.done & LIGATED != 0 && g.done & MULTIPLIED == 0;
        let mut try_pref = self.has_pref;
        let mut base = start;
        while base < end {
            if buf[base].ipos >= pos::BASE_C {
                if try_pref && base + 1 < end {
                    for i in base + 1..end {
                        if buf[i].mask & M_PREF != 0 {
                            if !(buf[i].done & SUBSTITUTED != 0 && lig_only(&buf[i])) {
                                // pref did not form: the base is around here
                                base = i;
                                while base < end && is_halant(&buf[base]) {
                                    base += 1;
                                }
                                if base < end {
                                    buf[base].ipos = pos::BASE_C;
                                }
                                try_pref = false;
                            }
                            break;
                        }
                    }
                }
                // Malayalam: unformed below forms (not post) are passed over
                if self.iso == *b"Mlym" {
                    let mut i = base + 1;
                    while i < end {
                        while i < end && is_joiner(&buf[i]) {
                            i += 1;
                        }
                        if i == end || !is_halant(&buf[i]) {
                            break;
                        }
                        i += 1;
                        while i < end && is_joiner(&buf[i]) {
                            i += 1;
                        }
                        if i < end && is_consonant(&buf[i]) && buf[i].ipos == pos::BELOW_C {
                            base = i;
                            buf[base].ipos = pos::BASE_C;
                        }
                        i += 1;
                    }
                }
                if start < base && buf[base].ipos > pos::BASE_C {
                    base -= 1;
                }
                break;
            }
            base += 1;
        }
        if base == end && start < base && is_one_of(&buf[base - 1], flag(cat::ZWJ)) {
            base -= 1;
        }
        if base < end {
            while start < base && is_one_of(&buf[base], flag(cat::N) | flag(cat::H)) {
                base -= 1;
            }
        }
        // a pre-base matra: after the last halant before the base that is not its own (a ZWJ after the
        // halant keeps it before; Malayalam and Tamil have no half forms)
        if start + 1 < end && start < base {
            let mut new_pos = if base == end { base - 2 } else { base - 1 };
            if self.iso != *b"Mlym" && self.iso != *b"Taml" {
                loop {
                    while new_pos > start && !is_one_of(&buf[new_pos], MATRA | flag(cat::H)) {
                        new_pos -= 1;
                    }
                    if is_halant(&buf[new_pos]) && buf[new_pos].ipos != pos::PRE_M {
                        if new_pos + 1 < end && buf[new_pos + 1].cat == cat::ZWJ && new_pos > start {
                            new_pos -= 1;
                            continue;
                        }
                    } else {
                        new_pos = start;
                    }
                    break;
                }
            }
            if start < new_pos && buf[new_pos].ipos != pos::PRE_M {
                let mut i = new_pos;
                while i > start {
                    if buf[i - 1].ipos == pos::PRE_M {
                        let old = i - 1;
                        if old < base && base <= new_pos {
                            base -= 1;
                        }
                        buf[old..=new_pos].rotate_left(1);
                        merge_clusters(buf, new_pos, end.min(base + 1));
                        new_pos -= 1;
                    }
                    i -= 1;
                }
            } else {
                for i in start..base {
                    if buf[i].ipos == pos::PRE_M {
                        merge_clusters(buf, i, end.min(base + 1));
                        break;
                    }
                }
            }
        }
        // the reph: a Ra, halant moves only if it became a reph glyph; an encoded repha only if it did not
        if start + 1 < end && buf[start].ipos == pos::RA_TO_BECOME_REPH && ((buf[start].cat == cat::REPHA) ^ lig_only(&buf[start])) {
            let new_pos = self.reph_target(buf, start, end, base);
            merge_clusters(buf, start, new_pos + 1);
            buf[start..=new_pos].rotate_left(1);
            if start < base && base <= new_pos {
                base -= 1;
            }
        }
        // a pre-base reordering consonant (that pref made into one glyph) before the base
        if try_pref && base + 1 < end {
            for i in base + 1..end {
                if buf[i].mask & M_PREF != 0 {
                    if lig_only(&buf[i]) {
                        let mut new_pos = base;
                        if self.iso != *b"Mlym" && self.iso != *b"Taml" {
                            while new_pos > start && !is_one_of(&buf[new_pos - 1], MATRA | flag(cat::H)) {
                                new_pos -= 1;
                            }
                        }
                        if new_pos > start && is_halant(&buf[new_pos - 1]) && new_pos < end && is_joiner(&buf[new_pos]) {
                            new_pos += 1;
                        }
                        merge_clusters(buf, new_pos, i + 1);
                        buf[new_pos..=i].rotate_right(1);
                    }
                    break;
                }
            }
        }
        // a left matra at a word's start takes init
        if buf[start].ipos == pos::PRE_M && (start == 0 || !buf[start - 1].letter) {
            buf[start].mask |= M_INIT;
        }
    }

    /// Where the reph goes (the specification's steps 1 to 6 as HarfBuzz reads them).
    fn reph_target(&self, buf: &[Info], start: usize, end: usize, base: usize) -> usize {
        let after_halant = |buf: &[Info]| -> Option<usize> {
            let mut p = start + 1;
            while p < base && !is_halant(&buf[p]) {
                p += 1;
            }
            if p < base && is_halant(&buf[p]) {
                if p + 1 < base && is_joiner(&buf[p + 1]) {
                    p += 1;
                }
                return Some(p);
            }
            None
        };
        let rp = self.cfg.reph_pos;
        if rp != RephPos::AfterPost {
            // 2. after the first explicit halant between the first post-reph consonant and the base
            if let Some(p) = after_halant(buf) {
                return p;
            }
            // 3. after the main consonant
            if rp == RephPos::AfterMain {
                let mut p = base;
                while p + 1 < end && buf[p + 1].ipos <= pos::AFTER_MAIN {
                    p += 1;
                }
                if p < end {
                    return p;
                }
            }
            // 4. before post-base consonants
            if rp == RephPos::AfterSub {
                let mut p = base;
                while p + 1 < end && flag(buf[p + 1].ipos) & (flag(pos::POST_C) | flag(pos::AFTER_POST) | flag(pos::SMVD)) == 0 {
                    p += 1;
                }
                if p < end {
                    return p;
                }
            }
        }
        // 5. as step 2
        if let Some(p) = after_halant(buf) {
            return p;
        }
        // 6. the end of the syllable, before its modifiers; before a final halant that follows a matra
        let mut p = end - 1;
        while p > start && buf[p].ipos == pos::SMVD {
            p -= 1;
        }
        if is_halant(&buf[p]) {
            for g in buf.get(base + 1..p).unwrap_or(&[]) {
                if flag(g.cat.min(63)) & MATRA != 0 {
                    p -= 1;
                }
            }
        }
        p
    }
}

/// Characters not decomposed for Indic (their decompositions would break fonts that draw them whole).
pub(crate) fn keep_whole(c: char) -> bool {
    matches!(c, '\u{0931}' | '\u{09DC}' | '\u{09DD}' | '\u{0B94}')
}

/// Indic's composition: split matras are never put back together; BENGALI YA + NUKTA becomes YYA (a
/// composition exclusion).
pub(crate) fn compose(a: char, b: char) -> Option<char> {
    if crate::ucd::mark(a) {
        return None;
    }
    if a == '\u{09AF}' && b == '\u{09BC}' {
        return Some('\u{09DF}');
    }
    crate::ucd::compose(a, b)
}

/// Vowel sequences that look like another vowel get a dotted circle between them, so that nobody reads
/// one for the other (Microsoft's Universal Shaping Engine specification, IndicShapingInvalidCluster).
/// (first, seconds) for each script.
const LOOKALIKES: &[(&[u8; 4], &[(u32, &[u32])])] = &[
    (b"Deva", &[(0x0905, &[0x093A, 0x093B, 0x093E, 0x0945, 0x0946, 0x0949, 0x094A, 0x094B, 0x094C, 0x094F, 0x0956, 0x0957]), (0x0906, &[0x093A, 0x0945, 0x0946, 0x0947, 0x0948]), (0x0909, &[0x0941]), (0x090F, &[0x0945, 0x0946, 0x0947])]),
    (b"Beng", &[(0x0985, &[0x09BE]), (0x098B, &[0x09C3]), (0x098C, &[0x09E2])]),
    (b"Guru", &[(0x0A05, &[0x0A3E, 0x0A48, 0x0A4C]), (0x0A72, &[0x0A3F, 0x0A40, 0x0A47]), (0x0A73, &[0x0A41, 0x0A42, 0x0A4B])]),
    (b"Gujr", &[(0x0A85, &[0x0ABE, 0x0AC5, 0x0AC7, 0x0AC8, 0x0AC9, 0x0ACB, 0x0ACC]), (0x0AC5, &[0x0ABE])]),
    (b"Orya", &[(0x0B05, &[0x0B3E]), (0x0B0F, &[0x0B57]), (0x0B13, &[0x0B57])]),
    (b"Taml", &[(0x0B85, &[0x0BC2])]),
    (b"Telu", &[(0x0C12, &[0x0C4C, 0x0C55]), (0x0C3F, &[0x0C55]), (0x0C46, &[0x0C55]), (0x0C4A, &[0x0C55])]),
    (b"Knda", &[(0x0C89, &[0x0CBE]), (0x0C8B, &[0x0CBE]), (0x0C92, &[0x0CCC])]),
    (b"Mlym", &[(0x0D07, &[0x0D57]), (0x0D09, &[0x0D57]), (0x0D0E, &[0x0D46]), (0x0D12, &[0x0D3E, 0x0D57])]),
    (b"Sinh", &[(0x0D85, &[0x0DCF, 0x0DD0, 0x0DD1]), (0x0D8B, &[0x0DDF]), (0x0D8F, &[0x0DDF]), (0x0D94, &[0x0DDF]), (0x0D8D, &[0x0DD8]), (0x0D91, &[0x0DCA, 0x0DD9, 0x0DDA, 0x0DDC, 0x0DDD, 0x0DDE])]),
    (b"Brah", &[(0x11005, &[0x11038]), (0x1100B, &[0x1103E]), (0x1100F, &[0x11042])]),
    (b"Khoj", &[(0x11200, &[0x1122C, 0x11231, 0x11233]), (0x11206, &[0x1122C]), (0x1122C, &[0x11230, 0x11231]), (0x11240, &[0x1122E])]),
    (b"Sind", &[(0x112B0, &[0x112E0, 0x112E5, 0x112E6, 0x112E7, 0x112E8])]),
    (b"Tirh", &[(0x11481, &[0x114B0]), (0x1148B, &[0x114BA]), (0x1148D, &[0x114BA]), (0x114AA, &[0x114B5, 0x114B6])]),
    (b"Modi", &[(0x11600, &[0x11639, 0x1163A]), (0x11601, &[0x11639, 0x1163A])]),
    (b"Takr", &[(0x11680, &[0x116AD, 0x116B4, 0x116B5]), (0x11686, &[0x116B2])]),
];

/// Puts the dotted circles of `LOOKALIKES` into `chars` (each with the cluster of the character after
/// it). Also Devanagari Ra, virama, I and Tamil A, UU, which take one before their last character.
pub(crate) fn vowel_constraints(iso: &[u8; 4], chars: &mut Vec<(char, usize)>) {
    let Some(&(_, rules)) = LOOKALIKES.iter().find(|r| r.0 == iso) else { return };
    let dc = '\u{25CC}';
    let n = chars.len();
    let mut out = Vec::with_capacity(n + 4);
    let mut i = 0;
    while i + 1 < n {
        let (a, b) = (chars[i].0 as u32, chars[i + 1].0 as u32);
        if iso == b"Deva" && a == 0x0930 && b == 0x094D && i + 2 < n && chars[i + 2].0 as u32 == 0x0907 {
            out.push(chars[i]);
            out.push(chars[i + 1]);
            out.push((dc, chars[i + 2].1));
            i += 2;
            continue;
        }
        if iso == b"Taml" && a == 0x0B85 && b == 0x0BC2 {
            out.push(chars[i]);
            out.push((dc, chars[i + 1].1));
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        out.push(chars[i]);
        i += 1;
        if rules.iter().any(|&(f, s)| f == a && s.contains(&b)) {
            out.push((dc, chars[i].1));
            out.push(chars[i]);
            i += 1;
        }
    }
    out.extend_from_slice(&chars[i.min(n)..]);
    *chars = out;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cuts(cats: &[u8]) -> Vec<(usize, usize, u8)> {
        machine().syllables(cats)
    }

    #[test]
    fn syllables_of_known_sequences() {
        use cat::*;
        // KA, VIRAMA, SSA, I: one consonant syllable
        assert_eq!(cuts(&[C, H, C, M]), [(0, 4, kind::CONSONANT)]);
        // Ra, halant, KA: a reph on KA
        assert_eq!(cuts(&[RA, H, C]), [(0, 3, kind::CONSONANT)]);
        // a matra alone: broken
        assert_eq!(cuts(&[M]), [(0, 1, kind::BROKEN)]);
        // KA, ZWNJ after halant ends the syllable
        assert_eq!(cuts(&[C, H, ZWNJ, C]), [(0, 3, kind::CONSONANT), (3, 4, kind::CONSONANT)]);
        // a vowel with a bindu
        assert_eq!(cuts(&[V, SM]), [(0, 2, kind::VOWEL)]);
        // not Indic
        assert_eq!(cuts(&[X, X]), [(0, 1, kind::OTHER), (1, 2, kind::OTHER)]);
    }

    #[test]
    fn lookalike_vowels_get_a_dotted_circle() {
        let mut v: Vec<(char, usize)> = "अा".char_indices().map(|(i, c)| (c, i)).collect();
        vowel_constraints(b"Deva", &mut v);
        assert_eq!(v.iter().map(|c| c.0).collect::<String>(), "अ\u{25CC}ा");
        assert_eq!(v[1].1, 3);
        let mut v: Vec<(char, usize)> = "र्इ".char_indices().map(|(i, c)| (c, i)).collect();
        vowel_constraints(b"Deva", &mut v);
        assert_eq!(v.iter().map(|c| c.0).collect::<String>(), "र्\u{25CC}इ");
        let mut v: Vec<(char, usize)> = "कि".char_indices().map(|(i, c)| (c, i)).collect();
        vowel_constraints(b"Deva", &mut v);
        assert_eq!(v.len(), 2);
    }
}

/// Compares the grammar with a reference outside this repository: lines of categories read from
/// PHAI_SYL_IN, each line's syllable values (as `find_syllables` sets them) written to PHAI_SYL_OUT.
#[test]
#[ignore]
fn syllables_for_a_reference() {
    let (Ok(i), Ok(o)) = (std::env::var("PHAI_SYL_IN"), std::env::var("PHAI_SYL_OUT")) else { return };
    let mut out = String::new();
    for line in std::fs::read_to_string(i).unwrap().lines() {
        let mut buf: Vec<Info> = line.split_whitespace().map(|c| Info { cat: c.parse().unwrap(), ..Default::default() }).collect();
        find_syllables(machine(), &mut buf);
        out.push_str(&buf.iter().map(|g| g.syllable.to_string()).collect::<Vec<_>>().join(" "));
        out.push('\n');
    }
    std::fs::write(o, out).unwrap();
}
