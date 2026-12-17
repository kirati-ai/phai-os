//! The Universal Shaping Engine, as Microsoft's "Creating and supporting OpenType fonts for the Universal
//! Shaping Engine" describes it, with HarfBuzz's choices where Windows differs (so that text looks as it
//! does in Servo, Chrome and Firefox): Tibetan, Javanese, Balinese, Mongolian, Tai Tham and the other
//! scripts of its list (`shaper::USE_SCRIPTS`), and Indic fonts made for it (`dev3`...).
//!
//! Each character has a USE category (`use_table.rs`); the run is cut into clusters by `GRAMMAR` (CGJ, and a
//! ZWNJ before a mark, are passed over and belong to the cluster before them). Then, each feature within
//! its cluster: `locl`, `ccmp`, `nukt`, `akhn`; `rphf` on the cluster's first glyphs (a glyph it changed is
//! a repha); `pref` (a glyph it changed is drawn before); `rkrf`, `abvf`, `blwf`, `half`, `pstf`, `vatu`,
//! `cjct`. Then the reordering: dotted circles in broken clusters, a repha to after the base, pre-base
//! vowels and vowel modifiers to the front of their half of the cluster. Then the joining forms (Arabic's
//! joining for the scripts that join, else each cluster's place in a run of clusters), then `abvs`,
//! `blws`, `haln`, `pres`, `psts` with the common features. Marks lose their widths before GPOS.

use crate::indic::insert_dotted_circles;
use crate::ot::{merge_clusters, Info, LIGATED, SUBSTITUTED};
use crate::syllable::Machine;
use std::sync::OnceLock;

/// The categories (HarfBuzz's numbering).
pub(crate) mod cat {
    pub const O: u8 = 0;
    pub const B: u8 = 1;
    pub const N: u8 = 4;
    pub const GB: u8 = 5;
    pub const CGJ: u8 = 6;
    pub const SUB: u8 = 11;
    pub const H: u8 = 12;
    pub const HN: u8 = 13;
    pub const ZWNJ: u8 = 14;
    pub const R: u8 = 18;
    pub const VPRE: u8 = 22;
    pub const VMPRE: u8 = 23;
    pub const FABV: u8 = 24;
    pub const FBLW: u8 = 25;
    pub const FPST: u8 = 26;
    pub const MABV: u8 = 27;
    pub const MBLW: u8 = 28;
    pub const MPST: u8 = 29;
    pub const MPRE: u8 = 30;
    pub const CMABV: u8 = 31;
    pub const CMBLW: u8 = 32;
    pub const VABV: u8 = 33;
    pub const VBLW: u8 = 34;
    pub const VPST: u8 = 35;
    pub const VMABV: u8 = 37;
    pub const VMBLW: u8 = 38;
    pub const VMPST: u8 = 39;
    pub const SMABV: u8 = 41;
    pub const SMBLW: u8 = 42;
    pub const CS: u8 = 43;
    pub const IS: u8 = 44;
    pub const FMABV: u8 = 45;
    pub const FMBLW: u8 = 46;
    pub const FMPST: u8 = 47;
    pub const SK: u8 = 48;
    pub const G: u8 = 49;
    pub const J: u8 = 50;
    pub const SB: u8 = 51;
    pub const SE: u8 = 52;
    pub const HVM: u8 = 53;
    pub const HM: u8 = 54;
    pub const HR: u8 = 55;
    pub const RK: u8 = 56;
}

/// The cluster kinds (HarfBuzz's numbering).
pub(crate) mod kind {
    pub const VIRAMA_TERMINATED: u8 = 1;
    pub const SAKOT_TERMINATED: u8 = 2;
    pub const STANDARD: u8 = 3;
    pub const NUMBER_JOINER_TERMINATED: u8 = 4;
    pub const NUMERAL: u8 = 5;
    pub const SYMBOL: u8 = 6;
    pub const HIEROGLYPH: u8 = 7;
    pub const BROKEN: u8 = 8;
    pub const NON_CLUSTER: u8 = 9;
}

/// The clusters of USE text (HarfBuzz's use machine, from the specification's cluster grammar).
const GRAMMAR: &str = "
    h = H | HVM | IS | Sk;
    consonant_modifiers = CMAbv* CMBlw* ((h B | SUB) CMAbv* CMBlw*)*;
    medial_consonants = MPre? MAbv? MBlw? MPst?;
    dependent_vowels = VPre* VAbv* VBlw* VPst* | H;
    vowel_modifiers = HVM? VMPre* VMAbv* VMBlw* VMPst*;
    final_consonants = FAbv* FBlw* FPst*;
    final_modifiers = FMAbv* FMBlw* | FMPst?;
    complex_syllable_start = (R | CS)? (B | GB);
    complex_syllable_middle = consonant_modifiers medial_consonants dependent_vowels vowel_modifiers (Sk B)*;
    complex_syllable_tail = complex_syllable_middle final_consonants final_modifiers;
    number_joiner_terminated_cluster_tail = (HN N)* HN;
    numeral_cluster_tail = (HN N)+;
    symbol_cluster_tail = SMAbv+ SMBlw* | SMBlw+;
    virama_terminated_cluster_tail = consonant_modifiers (IS | RK);
    virama_terminated_cluster = complex_syllable_start virama_terminated_cluster_tail;
    sakot_terminated_cluster_tail = complex_syllable_middle Sk;
    sakot_terminated_cluster = complex_syllable_start sakot_terminated_cluster_tail;
    standard_cluster = complex_syllable_start complex_syllable_tail;
    tail = complex_syllable_tail | sakot_terminated_cluster_tail | symbol_cluster_tail | virama_terminated_cluster_tail;
    broken_cluster = R? (tail | number_joiner_terminated_cluster_tail | numeral_cluster_tail);
    number_joiner_terminated_cluster = N number_joiner_terminated_cluster_tail;
    numeral_cluster = N numeral_cluster_tail?;
    symbol_cluster = (O | GB | SB) tail?;
    hieroglyph_cluster = SB* G HR? HM? SE* (J SB* (G HR? HM? SE*)?)*;
    k_virama = virama_terminated_cluster ZWNJ?;
    k_sakot = sakot_terminated_cluster ZWNJ?;
    k_standard = standard_cluster ZWNJ?;
    k_number_joiner = number_joiner_terminated_cluster ZWNJ?;
    k_numeral = numeral_cluster ZWNJ?;
    k_symbol = symbol_cluster ZWNJ?;
    k_hieroglyph = hieroglyph_cluster ZWNJ?;
    k_fmpst = FMPst;
    k_broken = broken_cluster ZWNJ?;
";

pub(crate) fn machine() -> &'static Machine {
    static M: OnceLock<Machine> = OnceLock::new();
    M.get_or_init(|| {
        use cat::*;
        Machine::new(
            GRAMMAR,
            &[
                ("k_virama", kind::VIRAMA_TERMINATED),
                ("k_sakot", kind::SAKOT_TERMINATED),
                ("k_standard", kind::STANDARD),
                ("k_number_joiner", kind::NUMBER_JOINER_TERMINATED),
                ("k_numeral", kind::NUMERAL),
                ("k_symbol", kind::SYMBOL),
                ("k_hieroglyph", kind::HIEROGLYPH),
                ("k_fmpst", kind::NON_CLUSTER),
                ("k_broken", kind::BROKEN),
            ],
            &[
                ("O", O), ("B", B), ("N", N), ("GB", GB), ("SUB", SUB), ("H", H), ("HN", HN), ("ZWNJ", ZWNJ), ("R", R),
                ("CS", CS), ("IS", IS), ("Sk", SK), ("G", G), ("J", J), ("SB", SB), ("SE", SE), ("HVM", HVM), ("HM", HM),
                ("HR", HR), ("RK", RK), ("FAbv", FABV), ("FBlw", FBLW), ("FPst", FPST), ("MAbv", MABV), ("MBlw", MBLW),
                ("MPst", MPST), ("MPre", MPRE), ("CMAbv", CMABV), ("CMBlw", CMBLW), ("VAbv", VABV), ("VBlw", VBLW),
                ("VPst", VPST), ("VPre", VPRE), ("VMAbv", VMABV), ("VMBlw", VMBLW), ("VMPst", VMPST), ("VMPre", VMPRE),
                ("SMAbv", SMABV), ("SMBlw", SMBLW), ("FMAbv", FMABV), ("FMBlw", FMBLW), ("FMPst", FMPST),
            ],
            kind::NON_CLUSTER,
        )
    })
}

/// The `rphf` mask (the shaper's bit; the joining forms have bits 0-6).
pub(crate) const M_RPHF: u32 = 1 << 8;

/// The run cut into clusters. The machine sees neither CGJ nor a ZWNJ followed (past CGJs) by a mark;
/// such a glyph belongs to the cluster before it (none at the run's start).
pub(crate) fn find_syllables(buf: &mut [Info]) {
    let seen = |g: &Info| g.cat != cat::CGJ;
    let n = buf.len();
    let mut idx: Vec<usize> = Vec::with_capacity(n);
    for i in 0..n {
        if !seen(&buf[i]) {
            continue;
        }
        if buf[i].cat == cat::ZWNJ {
            if let Some(next) = buf[i + 1..].iter().find(|g| seen(g)) {
                if next.umark {
                    continue;
                }
            }
        }
        idx.push(i);
    }
    let cats: Vec<u8> = idx.iter().map(|&i| buf[i].cat).collect();
    for g in buf.iter_mut() {
        g.syllable = 0;
    }
    let mut serial = 1u8;
    for (s, e, k) in machine().syllables(&cats) {
        let (from, to) = (idx[s], if e < idx.len() { idx[e] } else { n });
        for g in &mut buf[from..to] {
            g.syllable = (serial << 4) | k;
        }
        serial = if serial == 15 { 1 } else { serial + 1 };
    }
}

/// The ranges of glyphs that share a cluster.
fn clusters(buf: &[Info]) -> Vec<(usize, usize)> {
    crate::indic::syllable_ranges(buf)
}

/// After the clusters are found: `rphf` on each cluster's first three glyphs (the first alone when it is a
/// repha), and, for a script that does not join as Arabic does, the joining forms by the clusters' places:
/// a cluster after a cluster joins it (`init` then `medi`... `fina`), one alone is `isol`; hieroglyphs and
/// what is no cluster break the chain. `forms` are the masks of `isol`, `init`, `medi`, `fina`.
pub(crate) fn setup_masks(buf: &mut [Info], topographical: Option<[u32; 4]>) {
    let ranges = clusters(buf);
    for &(s, e) in &ranges {
        let limit = if buf[s].cat == cat::R { 1 } else { (e - s).min(3) };
        for g in &mut buf[s..s + limit] {
            g.mask |= M_RPHF;
        }
    }
    let Some([isol, init, medi, fina]) = topographical else { return };
    let all = isol | init | medi | fina;
    let mut last: Option<(usize, usize, u32)> = None;
    for &(s, e) in &ranges {
        let k = buf[s].syllable & 0x0F;
        if k == kind::HIEROGLYPH || k == kind::NON_CLUSTER {
            last = None;
            continue;
        }
        let join = last.is_some_and(|l| l.2 == fina || l.2 == isol);
        if let (true, Some((ls, le, lf))) = (join, last) {
            let form = if lf == fina { medi } else { init };
            for g in &mut buf[ls..le] {
                g.mask = (g.mask & !all) | form;
            }
        }
        let form = if join { fina } else { isol };
        for g in &mut buf[s..e] {
            g.mask = (g.mask & !all) | form;
        }
        last = Some((s, e, form));
    }
}

/// After `rphf`: in each cluster, the first glyph it changed among those it was on is a repha.
pub(crate) fn record_rphf(buf: &mut [Info]) {
    for (s, e) in clusters(buf) {
        for g in &mut buf[s..e] {
            if g.mask & M_RPHF == 0 {
                break;
            }
            if g.done & SUBSTITUTED != 0 {
                g.cat = cat::R;
                break;
            }
        }
    }
}

/// After `pref`: in each cluster, the first glyph it changed is drawn before the base.
pub(crate) fn record_pref(buf: &mut [Info]) {
    for (s, e) in clusters(buf) {
        if let Some(g) = buf[s..e].iter_mut().find(|g| g.done & SUBSTITUTED != 0) {
            g.cat = cat::VPRE;
        }
    }
}

/// Forgets which glyphs were changed (before `rphf`, and before `pref`).
pub(crate) fn clear_substituted(buf: &mut [Info]) {
    for g in buf.iter_mut() {
        g.done &= !SUBSTITUTED;
    }
}

fn halant(g: &Info) -> bool {
    matches!(g.cat, cat::H | cat::HVM | cat::IS) && g.done & LIGATED == 0
}

const fn bit(c: u8) -> u64 {
    1 << c
}

/// The categories after the base.
const POST_BASE: u64 = bit(cat::FABV) | bit(cat::FBLW) | bit(cat::FPST) | bit(cat::FMABV) | bit(cat::FMBLW) | bit(cat::FMPST) | bit(cat::MABV) | bit(cat::MBLW) | bit(cat::MPST) | bit(cat::MPRE) | bit(cat::VABV) | bit(cat::VBLW) | bit(cat::VPST) | bit(cat::VPRE) | bit(cat::VMABV) | bit(cat::VMBLW) | bit(cat::VMPST) | bit(cat::VMPRE);

/// The reordering: dotted circles in broken clusters (after a repha), then each cluster's repha to just
/// before the first glyph after the base (or to the end), its pre-base vowels and vowel modifiers to just
/// after the last halant before them (or the cluster's start), their clusters made one.
pub(crate) fn reorder(font: &crate::Font, buf: &mut Vec<Info>) {
    insert_dotted_circles(font, buf, kind::BROKEN, cat::B, Some(cat::R), None);
    for (s, e) in clusters(buf) {
        let k = buf[s].syllable & 0x0F;
        if !matches!(k, kind::VIRAMA_TERMINATED | kind::SAKOT_TERMINATED | kind::STANDARD | kind::SYMBOL | kind::BROKEN) {
            continue;
        }
        if buf[s].cat == cat::R && e - s > 1 {
            for i in s + 1..e {
                let post = (buf[i].cat < 64 && bit(buf[i].cat) & POST_BASE != 0) || halant(&buf[i]);
                if post || i == e - 1 {
                    let i = if post { i - 1 } else { i };
                    merge_clusters(buf, s, i + 1);
                    buf[s..=i].rotate_left(1);
                    break;
                }
            }
        }
        let mut j = s;
        for i in s..e {
            if halant(&buf[i]) {
                j = i + 1;
            } else if matches!(buf[i].cat, cat::VPRE | cat::VMPRE) && buf[i].lig_comp == 0 && j < i {
                merge_clusters(buf, j, i + 1);
                buf[j..=i].rotate_right(1);
            }
        }
    }
}

/// USE's composition: never a mark with a mark before it (split vowels stay split).
pub(crate) fn compose(a: char, b: char) -> Option<char> {
    if crate::ucd::mark(a) {
        return None;
    }
    crate::ucd::compose(a, b)
}

/// The stages of features (tag, mask, manual ZWJ, within the cluster) and what runs after each.
pub(crate) const BASIC: [&[u8; 4]; 7] = [b"rkrf", b"abvf", b"blwf", b"half", b"pstf", b"vatu", b"cjct"];
pub(crate) const TOPOGRAPHICAL: [&[u8; 4]; 4] = [b"isol", b"init", b"medi", b"fina"];
pub(crate) const OTHER: [&[u8; 4]; 5] = [b"abvs", b"blws", b"haln", b"pres", b"psts"];
