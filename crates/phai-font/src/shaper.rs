//! Text to glyphs for a browser engine or any layout: the shaping a page asks of HarfBuzz, written
//! from OpenType 1.9 and HarfBuzz's documented output (not its code): one run of one font, script and
//! direction in; glyph ids, the byte offset each came from, advances and offsets out.
//!
//! What it does, in order:
//! 1. the script (the caller's, or the run's first letter that has one, UAX #24) picks the font's
//!    script table (Indic scripts their new `dev2`-style tag first), the language its language system;
//! 2. right to left, a character that has a mirror (`(` for `)`, Bidi_Mirroring_Glyph) takes it;
//! 3. Thai and Lao SARA AM split into NIKHAHIT and SARA AA, NIKHAHIT moved before the tone marks
//!    (Microsoft, "Developing OpenType Fonts for Thai Script"), their clusters merged as HarfBuzz does;
//! 4. each character its glyph (`cmap`); with no GDEF glyph classes a nonspacing mark (Mn, Me) is a mark;
//! 5. GSUB's default features (`rvrn`, `ltra`/`rtla`, `ltrm`/`rtlm`, `ccmp`, `locl`, `rlig`, `rclt`,
//!    `calt`, `clig`, `liga`; top to bottom `vert` (from any script, as HarfBuzz) instead of the ones for a horizontal line) and
//!    the caller's (`liga` 0 turns ligatures off, `salt` 2 takes the second alternate), every lookup in
//!    the lookup list's order;
//! 6. advances from `hmtx` (top to bottom `vmtx`, else the line's height), then GPOS's default
//!    features (`abvm`, `blwm`, `mark`, `mkmk`, `kern`, `dist`; `vkrn` top to bottom) and the caller's;
//! 7. marks have no advance (a mark not hung on a letter moves back by its own width, as HarfBuzz's
//!    late zeroing does), and invisible characters (ZWJ, ZWNJ, soft hyphen, variation selectors) are the
//!    space glyph with no width, or gone when the font has no space;
//! 8. right to left, the glyphs come out in the order they are drawn (left to right), clusters descending.
//!
//! The shaper is chosen by script and font as HarfBuzz chooses it: Arabic and the joining scripts
//! (joining forms by Unicode's state machine, each form its own GSUB stage, cursive attachment); the nine
//! Indic scripts (`indic.rs`: syllables, initial and final reordering, the basic features one stage
//! each); Khmer (`khmer.rs`) and Myanmar (`myanmar.rs`); the Universal Shaping Engine (`use_shaper.rs`)
//! for Tibetan, Javanese, Balinese, Mongolian and its other scripts, and Indic in fonts made for it
//! (`dev3`...); Thai and Lao fonts without Thai GSUB by Apple's `morx` or Windows' private-use forms
//! (`thai.rs`); Korean by Hangul's shaper (`hangul.rs`: syllables composed or split as the font draws them,
//! the jamo's features); every other script as above. Indic and Khmer marks keep their widths (Myanmar's and the
//! USE's are zeroed before GPOS); with no GPOS, marks are placed by their outlines (`fallback.rs`). The stages and their lookups are
//! worked out once per font, script, language, direction and features (`Compiled`, kept in the font).
//! A letter and a variation selector take the font's variant glyph (`cmap` format 14).
//!
//! Offsets are HarfBuzz's: from the pen where the glyph is drawn, y up, in font units; a glyph's
//! advance moves the pen after it. A variable font's instance (`Font::set_variations`) takes HVAR's
//! advances, GDEF's deltas in GPOS and its feature variations. Not done yet (written in HANDOFF, and
//! [`can_shape`] says no to them): the advances `gvar` alone changes, and VVAR.

use crate::ot::{Feat, Info, Pos, Table};
use crate::{indic, khmer, myanmar, ucd, Font};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Direction {
    #[default]
    LeftToRight,
    RightToLeft,
    /// Upright glyphs down a vertical line.
    TopToBottom,
}

/// How to shape a run.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShapeOptions<'a> {
    pub direction: Direction,
    /// The run's script as its ISO 15924 code (`*b"Thai"`); None takes it from the text.
    pub script: Option<[u8; 4]>,
    /// The OpenType language system tag (`*b"THA "`, `*b"TRK "`); None the script's default.
    pub language: Option<[u8; 4]>,
    /// Features asked for (CSS `font-feature-settings`, `font-variant-*`): tag and value, 0 off.
    pub features: &'a [([u8; 4], u32)],
}

/// One glyph out of the shaper, in font units.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShapedGlyph {
    pub id: u16,
    /// The byte offset in the text of the first character it came from.
    pub cluster: usize,
    pub x_advance: i32,
    /// Top to bottom: negative, the pen moving down (y up).
    pub y_advance: i32,
    pub x_offset: i32,
    pub y_offset: i32,
}

const THAI_ABOVE: fn(char) -> bool = |c| matches!(c as u32, 0x0E31 | 0x0E34..=0x0E37 | 0x0E3B | 0x0E47..=0x0E4E);
const LAO_ABOVE: fn(char) -> bool = |c| matches!(c as u32, 0x0EB1 | 0x0EB4..=0x0EB7 | 0x0EBB | 0x0EC7..=0x0ECE);

/// The OpenType script tags to try for a script, newest first.
fn script_tags(iso: [u8; 4]) -> Vec<[u8; 4]> {
    let new: Option<&[u8; 4]> = match &iso {
        b"Deva" => Some(b"dev2"),
        b"Beng" => Some(b"bng2"),
        b"Guru" => Some(b"gur2"),
        b"Gujr" => Some(b"gjr2"),
        b"Orya" => Some(b"ory2"),
        b"Taml" => Some(b"tml2"),
        b"Telu" => Some(b"tel2"),
        b"Knda" => Some(b"knd2"),
        b"Mlym" => Some(b"mlm2"),
        b"Mymr" => Some(b"mym2"),
        _ => None,
    };
    let mut v = Vec::new();
    if let Some(n) = new {
        // the Universal Shaping Engine's tag (dev3...) before the second Indic specification's
        if n != b"mym2" {
            v.push([n[0], n[1], n[2], b'3']);
        }
        v.push(*n);
    }
    v.push(ucd::opentype_script(iso));
    v
}

/// An invisible character's `IGN_*` bits: ZWNJ and ZWJ (passed over or not as the feature says);
/// those GSUB still matches (HarfBuzz's "hidden"): Mongolian's free variation selectors, tag characters,
/// the combining grapheme joiner.
pub(crate) fn ignorable_bits(c: char) -> u8 {
    use crate::ot::{IGN_DEFAULT, IGN_HIDDEN, IGN_ZWJ, IGN_ZWNJ};
    if !ucd::shaping_ignorable(c) {
        return 0;
    }
    IGN_DEFAULT
        | match c {
            '\u{200C}' => IGN_ZWNJ,
            '\u{200D}' => IGN_ZWJ,
            '\u{180B}'..='\u{180D}' | '\u{180F}' | '\u{E0020}'..='\u{E007F}' | '\u{034F}' => IGN_HIDDEN,
            _ => 0,
        }
}

/// A combining grapheme joiner that keeps no marks apart (the class before it no more than the one
/// after, or no mark after) is skipped by GSUB like any invisible character.
fn unhide_cgj(chars: &[(char, usize)], buf: &mut [Info]) {
    for i in 1..chars.len().saturating_sub(1) {
        if chars[i].0 == '\u{034F}' {
            let (last, next) = (modified_class(chars[i - 1].0), modified_class(chars[i + 1].0));
            if next == 0 || last <= next {
                buf[i].ign &= !crate::ot::IGN_HIDDEN;
            }
        }
    }
}

/// The font's GSUB names one of these scripts.
fn font_has_script(font: &Font, tags: &[[u8; 4]]) -> bool {
    let Some(t) = font.table(b"GSUB") else { return false };
    let list = crate::from(t, crate::u16be(t, 4) as usize);
    (0..crate::u16be(list, 0) as usize).any(|k| list.get(2 + k * 6..6 + k * 6).is_some_and(|tag| tags.iter().any(|w| w[..] == *tag)))
}

/// The run's script: the first character with a script of its own (not common or inherited).
pub fn script_of(text: &str) -> [u8; 4] {
    text.chars().map(ucd::script).find(|s| !matches!(s, b"Zyyy" | b"Zinh" | b"Zzzz")).unwrap_or(*b"Zyyy")
}

/// Whether `shape` gives what HarfBuzz gives for runs of `script` (ISO 15924, as `*b"Thai"`) in `font`,
/// with no features asked: a caller with another shaper uses it for the runs this says no to. See
/// [`can_shape_with`].
pub fn can_shape(font: &Font, script: [u8; 4]) -> bool {
    can_shape_with(font, &ShapeOptions { script: Some(script), ..Default::default() })
}

/// [`can_shape`] for a run's own options (its script, direction, language and features). No for what is
/// not written yet:
/// - a variable font's instance (`Font::set_variations`) whose advances only `gvar` changes (no HVAR or,
///   top to bottom, no VVAR), whose vertical origins come from its outlines (gvar's top phantom point,
///   the ink at an instance) or whose line `MVAR` changes, or with marks placed by their boxes;
/// - top to bottom, a font with neither `VORG` nor outlines (`glyf`, `CFF `, `CFF2`) to find its origins by;
/// - Apple's older `mort`, `kerx`, and
///   `trak` (applied by HarfBuzz when the font has `STAT`);
/// - a font shaped by `morx` with language settings (`ltag`);
/// - marks placed by their boxes in a font with no outlines to measure them by.
/// - Arabic in a font without `isol`, `fina`, `medi` and `init` but with presentation forms (HarfBuzz
///   joins it by them).
pub fn can_shape_with(font: &Font, o: &ShapeOptions) -> bool {
    let has = |t: &[u8; 4]| font.table(t).is_some();
    // a variable font's instance: advances by HVAR and VVAR (not yet by gvar's phantom points), marks
    // not placed by their boxes (gvar's outlines)
    let varied = !font.coords().is_empty();
    let moved = |t: &[u8; 4]| varied && has(t);
    if moved(b"gvar") && !has(b"HVAR") {
        return false;
    }
    if o.direction == Direction::TopToBottom {
        let vmtx = has(b"vmtx") && has(b"vhea");
        // down the line: vmtx (VVAR at an instance), else the line's height
        let advances = if vmtx { !moved(b"gvar") || has(b"VVAR") } else { !moved(b"MVAR") };
        // the origins: VORG (VVAR's delta), else glyf's top phantom point (vmtx) or its ink in the line
        let glyf = has(b"glyf") && has(b"loca") && !moved(b"gvar");
        // CFF's ink from the charstrings (CFF2 at the instance), centred in the line with vmtx too
        let cff = !has(b"glyf") && font.has_outlines();
        let origins = has(b"VORG") || (glyf && (vmtx || !moved(b"MVAR"))) || (cff && !moved(b"MVAR"));
        if !advances || !origins {
            return false;
        }
    }
    if has(b"kerx") || (has(b"mort") && !has(b"morx")) || (has(b"trak") && has(b"STAT")) {
        return false;
    }
    let iso = o.script.unwrap_or(*b"Zyyy");
    let rtl = o.direction == Direction::RightToLeft;
    let vertical = o.direction == Direction::TopToBottom;
    let plan = font.plan((iso, o.direction as u8, o.language, o.features), || compile(font, iso, rtl, vertical, o));
    // Arabic joined by presentation forms (HarfBuzz's fallback shaping), not written yet
    if plan.arabic_fallback {
        return false;
    }
    // a morx font's language settings (`ltag`) are not read yet
    if plan.morx && has(b"ltag") {
        return false;
    }
    // marks placed by their boxes: glyf's (not yet at a gvar instance), or CFF's charstrings
    if plan.fallback_marks && ((has(b"glyf") && varied) || !font.has_outlines()) {
        return false;
    }
    true
}

/// Shapes one run of `text` in `font` (see the module's notes for what is done).
pub fn shape(font: &Font, text: &str, o: &ShapeOptions) -> Vec<ShapedGlyph> {
    let mut out = Vec::new();
    shape_into(font, text, o, &mut out);
    out
}

/// [`shape`] into `out`, emptied first: a caller shaping run after run keeps one vector and allocates
/// nothing per run (Servo's text runs).
pub fn shape_into(font: &Font, text: &str, o: &ShapeOptions, out: &mut Vec<ShapedGlyph>) {
    out.clear();
    if text.is_empty() {
        return;
    }
    let iso = o.script.unwrap_or_else(|| script_of(text));
    let rtl = o.direction == Direction::RightToLeft;
    let vertical = o.direction == Direction::TopToBottom;
    let plan = font.plan((iso, o.direction as u8, o.language, o.features), || compile(font, iso, rtl, vertical, o));
    // the vectors of this thread's last call, reused (allocating them each time cost more than shaping a word)
    let mut sc = SCRATCH.with(|c| c.take()).unwrap_or_default();
    // characters (2, 3)
    let mut chars = reuse(&mut sc.chars);
    chars.reserve(text.len());
    let am = match &iso {
        _ if !plan.thai => None,
        b"Thai" => Some(('\u{0E33}', '\u{0E4D}', '\u{0E32}', THAI_ABOVE)),
        b"Laoo" => Some(('\u{0EB3}', '\u{0ECD}', '\u{0EB2}', LAO_ABOVE)),
        _ => None,
    };
    for (i, c) in text.char_indices() {
        let c = if rtl { ucd::mirror(c).filter(|&m| font.has(m)).unwrap_or(c) } else { c };
        match am {
            Some((sara_am, nikhahit, sara_aa, above)) if c == sara_am => {
                chars.push((nikhahit, i));
                chars.push((sara_aa, i));
                let end = chars.len();
                let mut start = end - 2;
                while start > 0 && above(chars[start - 1].0) {
                    start -= 1;
                }
                if start + 2 < end {
                    // NIKHAHIT before the tone marks; their clusters made one
                    let low = chars[start..end].iter().map(|c| c.1).min().unwrap_or(i);
                    for ch in &mut chars[start..end] {
                        ch.1 = low;
                    }
                    let t = chars.remove(end - 2);
                    chars.insert(start, t);
                }
            }
            _ => chars.push((c, i)),
        }
    }
    let gdef = font.table(b"GDEF").unwrap_or(&[]);
    let gsub = font.table(b"GSUB").map(|t| Table::new(t, gdef, false).with_coords(font.coords()).with_lookups(font.lookups(false)).with_classes(font.gdef_classes()).right_to_left(rtl));
    let rules = match &plan.complex {
        Complex::Indic(_) => {
            indic::vowel_constraints(&iso, &mut chars);
            NormRules { mode: NormMode::ComposedNoShortCircuit, arabic: false, hebrew: false, decompose: |c| if indic::keep_whole(c) { None } else { ucd::decompose(c) }, compose: indic::compose }
        }
        Complex::Khmer(_) => NormRules { mode: NormMode::ComposedNoShortCircuit, arabic: false, hebrew: false, decompose: khmer::decompose, compose: khmer::compose },
        Complex::Myanmar => NormRules { mode: NormMode::ComposedNoShortCircuit, arabic: false, hebrew: false, decompose: ucd::decompose, compose: ucd::compose },
        Complex::Use { .. } => {
            indic::vowel_constraints(&iso, &mut chars);
            NormRules { mode: NormMode::ComposedNoShortCircuit, arabic: false, hebrew: false, decompose: ucd::decompose, compose: crate::use_shaper::compose }
        }
        Complex::None if plan.kind == Kind::Hangul => NormRules { mode: NormMode::None, arabic: false, hebrew: false, decompose: ucd::decompose, compose: ucd::compose },
        Complex::None => NormRules { mode: NormMode::Composed, arabic: plan.joining, hebrew: plan.hebrew, decompose: ucd::decompose, compose: if plan.hebrew_forms { hebrew_compose } else { ucd::compose } },
    };
    let syllabic = !matches!(plan.complex, Complex::None);
    // Thai in a font whose GSUB has no Thai: the font's private-use forms (thai.rs), before normalization
    let mut mapped: Vec<bool> = vec![];
    if plan.thai && &iso == b"Thai" && !font_has_script(font, &[*b"thai"]) {
        crate::thai::pua_shape(font, &mut chars, &mut mapped);
    }
    // Hangul: syllables composed and split as the font draws them, the jamo marked for their features
    let hangul = (plan.kind == Kind::Hangul).then(|| {
        let tags = crate::hangul::preprocess(font, &mut chars);
        (chars.clone(), tags)
    });
    normalize(font, &mut chars, &mut mapped, &rules, &mut sc.norm, &mut sc.gids);
    // a letter and the variation selector after it: the font's variant glyph for the pair, when its
    // cmap has one (format 14), else both kept (the selector hidden later)
    let mut variant = reuse(&mut sc.variant);
    variant.resize(chars.len(), None);
    if chars.iter().any(|c| is_variation_selector(c.0)) {
        sc.gids.clear();
        let (mut out, mut vo, mut mo) = (Vec::with_capacity(chars.len()), Vec::with_capacity(chars.len()), vec![]);
        let mut k = 0;
        while k < chars.len() {
            let m = mapped.get(k).copied().unwrap_or(false);
            if k + 1 < chars.len() && is_variation_selector(chars[k + 1].0) && !is_variation_selector(chars[k].0) {
                if let Some(g) = font.variation_glyph(chars[k].0, chars[k + 1].0) {
                    out.push((chars[k].0, chars[k].1.min(chars[k + 1].1)));
                    vo.push(Some(g));
                    mo.push(m);
                    k += 2;
                    continue;
                }
            }
            out.push(chars[k]);
            vo.push(None);
            mo.push(m);
            k += 1;
        }
        chars = out;
        variant = vo;
        if !mapped.is_empty() {
            mapped = mo;
        }
    }
    // glyphs (4)
    let has_classes = crate::u16be(gdef, 4) != 0;
    let forms = match &hangul {
        Some((pre, tags)) => crate::hangul::masks(pre, tags, &chars),
        None if plan.joining => joining_forms(&chars),
        None => {
            let mut f = reuse(&mut sc.forms);
            f.resize(chars.len(), 0);
            f
        }
    };
    // what each character is, for its kind and class: a private-use form is the Thai one it stands for
    let mut props = reuse(&mut sc.props);
    props.extend(chars.iter().enumerate().map(|(k, &(c, cl))| (props_of(c, mapped.get(k).copied().unwrap_or(false)), cl)));
    let mut buf = reuse(&mut sc.buf);
    // the glyphs normalization found, for the characters as they are now (0: look it up)
    if sc.gids.len() != chars.len() {
        sc.gids.clear();
    }
    buf.extend(chars
        .iter()
        .zip(&props)
        .zip(&forms)
        .zip(&variant)
        .zip(sc.gids.iter().copied().chain(std::iter::repeat(0)))
        .map(|((((&(g, cl), &(c, _)), &mask), &var), found)| {
            let (id, space) = match var {
                Some(v) => (v, 0),
                None if found != 0 => (found, 0),
                None => glyph_or_stand_in(font, g),
            };
            let (umark, mn, letter) = ucd::mark_mn_letter(c);
            let class = if has_classes { font.glyph_class(id) } else if mn && !ucd::shaping_ignorable(c) { 3 } else { 1 };
            // invisible glyphs skipped over by GPOS's matching, and by GSUB's but ZWJ and ZWNJ
            let ign = ignorable_bits(c);
            let (cat, ipos) = match &plan.complex {
                Complex::Use { .. } => (ucd::use_category(c), 0),
                _ if syllabic => ucd::indic(c),
                _ => (0, 0),
            };
            // a mark's class for placing it by its box (none for what is not a mark)
            let cc = if !umark { 0 } else if plan.fallback_marks && mn { crate::fallback::recategorize(c, modified_class(c)) } else { modified_class(c) };
            Info { id, cluster: cl, class, mask, ign, cat, ipos, letter, cc, umark, mn, space, ..Default::default() }
        }));
    unhide_cgj(&props, &mut buf);
    // a font with Apple's `morx` is shaped by it, GSUB left alone (as HarfBuzz and Core Text)
    if plan.morx {
        if let Some(t) = font.table(b"morx") {
            let classes = has_classes.then_some(crate::ot::Gdef(gdef));
            crate::morx::apply(t, &mut buf, font.num_glyphs, rtl, vertical, classes, &plan.morx_asked);
            crate::morx::remove_deleted(&mut buf);
        }
    }
    for (lookups, pause) in &plan.stages {
        if let Some(g) = &gsub {
            // the glyphs' digest, made again after a lookup that ran (the pauses come after)
            let mut held = None;
            for &(l, v, feat) in lookups {
                if g.may_apply(l, held.get_or_insert_with(|| crate::ot::buffer_digest(&buf))) {
                    g.substitute_in(l, &mut buf, v, &feat, &mut held);
                }
            }
        }
        // the pauses run with no GSUB too (syllables, reordering, dotted circles)
        match (pause, &plan.complex) {
            (Pause::Syllables, Complex::Indic(_)) => {
                indic::find_syllables(indic::machine(), &mut buf);
            }
            (Pause::Syllables, Complex::Khmer(_)) => {
                indic::find_syllables(khmer::machine(), &mut buf);
            }
            (Pause::Syllables, Complex::Myanmar) => {
                indic::find_syllables(myanmar::machine(), &mut buf);
            }
            (Pause::Reorder, Complex::Myanmar) => myanmar::reorder(font, &mut buf),
            (Pause::Syllables, Complex::Use { topographical }) => {
                crate::use_shaper::find_syllables(&mut buf);
                crate::use_shaper::setup_masks(&mut buf, topographical.then_some([ISOL, INIT, MEDI, FINA]));
            }
            (Pause::ClearSubst, _) => crate::use_shaper::clear_substituted(&mut buf),
            (Pause::RecordRphf, _) => crate::use_shaper::record_rphf(&mut buf),
            (Pause::RecordPref, _) => crate::use_shaper::record_pref(&mut buf),
            (Pause::Reorder, Complex::Use { .. }) => crate::use_shaper::reorder(font, &mut buf),
            (Pause::Initial, Complex::Indic(ip)) => ip.initial_reordering(font, gsub.as_ref(), &mut buf),
            (Pause::Final, Complex::Indic(ip)) => ip.final_reordering(&mut buf),
            (Pause::Reorder, Complex::Khmer(kp)) => kp.reorder(font, &mut buf),
            (Pause::Clear, _) => {
                for g in buf.iter_mut() {
                    g.syllable = 0;
                }
            }
            _ => {}
        }
    }
    // positions (6)
    // down the line without vmtx: the line HarfBuzz sets glyphs against (OS/2's typographic line with
    // USE_TYPO_METRICS, else hhea's), as the vertical origins take it
    let line = {
        let (a, d) = font.shaping_line();
        a - d
    };
    let mut pos = reuse(&mut sc.pos);
    pos.extend(buf.iter().map(|g| if vertical { Pos { y_adv: -font.varied_v_advance(g.id).unwrap_or(line), ..Default::default() } } else { Pos { x_adv: font.varied_advance(g.id), ..Default::default() } }));
    // spaces drawn with the space glyph take their own widths (not a ligature's)
    if buf.iter().any(|g| g.space != 0) {
        fallback_spaces(font, &buf, &mut pos, vertical, line);
    }
    // marks lose their widths before GPOS (Myanmar, USE) or after it (most), or keep them (Indic, Khmer,
    // morx's scripts); moved back by their width when nothing else places them, as HarfBuzz does
    let adjust = plan.adjust && !rtl;
    let zero = |buf: &[Info], pos: &mut [Pos]| {
        for (g, p) in buf.iter().zip(pos.iter_mut()) {
            if g.class == 3 {
                if adjust {
                    p.x_off -= p.x_adv;
                    p.y_off -= p.y_adv;
                }
                p.x_adv = 0;
                p.y_adv = 0;
            }
        }
    };
    if plan.zero == Zero::Early {
        zero(&buf, &mut pos);
    }
    if let Some(t) = font.table(b"GPOS") {
        let gpos = Table::new(t, gdef, true).with_coords(font.coords()).with_lookups(font.lookups(true)).with_classes(font.gdef_classes()).right_to_left(rtl);
        let held = crate::ot::buffer_digest(&buf);
        for &l in &plan.gpos {
            if gpos.may_apply(l, &held) {
                gpos.position_in(l, &buf, &mut pos, &crate::ot::Feat::default(), &held);
            }
        }
    }
    // a font with no kerning in GPOS: its `kern` table, if kerning is on
    if plan.kern {
        if let Some(t) = font.table(b"kern") {
            kern_table(t, &buf, &mut pos, &|g: &Info| g.class == 3 || g.ign & crate::ot::IGN_DEFAULT != 0);
        }
    }
    if plan.zero == Zero::Late {
        zero(&buf, &mut pos);
    }
    // invisible characters take no room (before the marks around them are placed)
    for (g, p) in buf.iter().zip(pos.iter_mut()) {
        if g.ign & crate::ot::IGN_DEFAULT != 0 {
            *p = Pos { attach: p.attach, ..Default::default() };
        }
    }
    // no GPOS: marks placed by their boxes
    if plan.fallback_marks {
        let lig_rtl = if vertical { RTL_SCRIPTS.contains(&&iso) } else { rtl };
        crate::fallback::position_marks(font, &buf, &mut pos, crate::fallback::Dir { backward: rtl, horizontal: !vertical, lig_rtl, adjust });
    }
    // invisible characters: a glyph that is still one such character alone
    let space = font.glyph(' ');
    let mut keep = reuse(&mut sc.keep);
    keep.resize(buf.len(), true);
    for (k, g) in buf.iter_mut().enumerate() {
        if g.ign & crate::ot::IGN_DEFAULT != 0 {
            if space != 0 {
                g.id = space;
                pos[k] = Pos { attach: None, ..Default::default() };
            } else {
                keep[k] = false;
            }
        }
    }
    // draw order (8) and offsets from the pen
    let n = buf.len();
    // across, nothing attached to anything and no cursive chain (most Latin, Cyrillic, Greek): each
    // glyph's offset is its own, in the order drawn; the rest below gives the same then
    if !vertical && pos.iter().all(|p| p.attach.is_none() && p.cursive.is_none()) {
        let one = |i: usize| ShapedGlyph { id: buf[i].id, cluster: buf[i].cluster, x_advance: pos[i].x_adv, y_advance: pos[i].y_adv, x_offset: pos[i].x_off, y_offset: pos[i].y_off };
        if rtl {
            out.extend((0..n).rev().filter(|&i| keep[i]).map(one));
        } else {
            out.extend((0..n).filter(|&i| keep[i]).map(one));
        }
    } else {
        offsets(font, &buf, &mut pos, &keep, rtl, vertical, &mut sc, out);
    }
    // the vectors kept for the next call, but none grown past a long text's (`give_back`)
    give_back(&mut sc.chars, chars);
    give_back(&mut sc.variant, variant);
    if plan.kind != Kind::Hangul && !plan.joining {
        give_back(&mut sc.forms, forms);
    }
    give_back(&mut sc.props, props);
    give_back(&mut sc.buf, buf);
    give_back(&mut sc.pos, pos);
    give_back(&mut sc.keep, keep);
    if sc.gids.capacity() > SCRATCH_MAX {
        sc.gids = Vec::new();
    }
    if sc.norm.capacity() > SCRATCH_MAX {
        sc.norm = Vec::new();
    }
    SCRATCH.with(|c| c.set(Some(sc)));
}

/// The glyphs out, in the order drawn, with their offsets from the pen: marks on what they attach to,
/// cursive chains, and top to bottom each glyph's vertical origin taken away (`shape_into`'s last step).
#[allow(clippy::too_many_arguments)]
fn offsets(font: &Font, buf: &[Info], pos: &mut [Pos], keep: &[bool], rtl: bool, vertical: bool, sc: &mut Scratch, out: &mut Vec<ShapedGlyph>) {
    let n = buf.len();
    let mut order = reuse(&mut sc.order);
    if rtl {
        order.extend((0..n).rev());
    } else {
        order.extend(0..n);
    }
    let mut pen = reuse(&mut sc.pen);
    pen.resize(n, (0, 0));
    let (mut x, mut y) = (0i32, 0i32);
    for &i in &order {
        if !keep[i] {
            continue;
        }
        pen[i] = (x, y);
        x += pos[i].x_adv;
        y += pos[i].y_adv;
    }
    // cursive chains: each glyph's y rides on its parent's
    let mut done = reuse(&mut sc.done);
    done.resize(n, false);
    for i in 0..n {
        cursive_y(pos, &mut done, i, 0);
    }
    let mut abs = reuse(&mut sc.abs);
    abs.resize(n, (0, 0));
    for i in 0..n {
        abs[i] = match pos[i].attach {
            Some((j, dx, dy)) if j < i => (abs[j].0 + dx + pos[i].x_off, abs[j].1 + dy + pos[i].y_off),
            _ => (pen[i].0 + pos[i].x_off, pen[i].1 + pos[i].y_off),
        };
    }
    let half = |id: u16| font.varied_advance(id) / 2;
    // top to bottom, from each glyph's vertical origin (the middle of its width; VORG, its top phantom
    // point, or its ink centred in the line); an invisible character has none (HarfBuzz zeroes it after
    // taking the origins away). A mark attached to a glyph takes that glyph's origin, not its own: its
    // offset is the anchors' difference from the glyph it sits on (HarfBuzz sets it so, over the mark's
    // own origin, then adds the base's offset); a mark placed by its box stands from its base's origin
    let mut origin = reuse(&mut sc.origin);
    origin.resize(if vertical { n } else { 0 }, (0, 0));
    if vertical {
        for i in 0..n {
            origin[i] = match pos[i].attach {
                Some((j, _, _)) if j < i => origin[j],
                _ if buf[i].ign & crate::ot::IGN_DEFAULT != 0 || pos[i].boxed => (0, 0),
                _ => (half(buf[i].id), font.v_origin(buf[i].id)),
            };
        }
    }
    out.extend(order.iter().copied().filter(|&i| keep[i]).map(|i| {
        let (mut xo, mut yo) = (abs[i].0 - pen[i].0, abs[i].1 - pen[i].1);
        if vertical {
            xo -= origin[i].0;
            yo -= origin[i].1;
        }
        ShapedGlyph { id: buf[i].id, cluster: buf[i].cluster, x_advance: pos[i].x_adv, y_advance: pos[i].y_adv, x_offset: xo, y_offset: yo }
    }));
    give_back(&mut sc.order, order);
    give_back(&mut sc.pen, pen);
    give_back(&mut sc.done, done);
    give_back(&mut sc.abs, abs);
    give_back(&mut sc.origin, origin);
}

/// Each thread's vectors for shaping, kept from one call to the next.
#[derive(Default)]
struct Scratch {
    chars: Vec<(char, usize)>,
    variant: Vec<Option<u16>>,
    forms: Vec<u32>,
    props: Vec<(char, usize)>,
    buf: Vec<Info>,
    pos: Vec<Pos>,
    keep: Vec<bool>,
    order: Vec<usize>,
    pen: Vec<(i32, i32)>,
    done: Vec<bool>,
    abs: Vec<(i32, i32)>,
    origin: Vec<(i32, i32)>,
    norm: Vec<Nc>,
    /// The characters' glyphs as normalization's quick path found them (empty when it did not run, or
    /// the characters changed after it)
    gids: Vec<u16>,
}

thread_local! {
    /// Taken by a call and given back at its end (a call inside a call, which does not happen, would
    /// find none and make its own).
    static SCRATCH: std::cell::Cell<Option<Box<Scratch>>> = const { std::cell::Cell::new(None) };
}

/// Elements a kept vector may hold room for: one that grew past this (a huge text) is dropped, so a
/// thread does not hold a long text's memory for good.
const SCRATCH_MAX: usize = 1 << 16;

/// A kept vector, emptied.
fn reuse<T>(v: &mut Vec<T>) -> Vec<T> {
    let mut x = std::mem::take(v);
    x.clear();
    x
}

/// Keeps `v` for the next call, unless it grew past `SCRATCH_MAX`.
fn give_back<T>(slot: &mut Vec<T>, v: Vec<T>) {
    if v.capacity() <= SCRATCH_MAX {
        *slot = v;
    }
}

/// A shaper's normalization: its mode, Arabic's mark reordering, and its own decomposition and
/// composition (Indic keeps some letters whole and never puts split matras together again).
pub(crate) struct NormRules {
    pub mode: NormMode,
    pub arabic: bool,
    /// Hebrew's patah or qamats, sheva or hiriq, meteg: the last two swapped (HarfBuzz's Hebrew shaper).
    pub hebrew: bool,
    pub decompose: fn(char) -> Option<(char, Option<char>)>,
    pub compose: fn(char, char) -> Option<char>,
}

/// How marks are normalized (HarfBuzz's modes, which Servo's text expects).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum NormMode {
    /// A letter the font draws is kept whole unless marks follow it (most scripts).
    Composed,
    /// Every letter is decomposed when the font draws its parts (Indic, Khmer, Myanmar, USE).
    ComposedNoShortCircuit,
    /// What the font draws is kept whole, marks too, and nothing is composed (Hangul).
    None,
}

/// HarfBuzz's "modified" combining classes: Hebrew's points in the order of the SBL Hebrew manual,
/// Arabic's SHADDA first (Unicode's normalization FAQ 8, 9), Telugu's length marks before the virama,
/// Thai's SARA U and UU before PHINTHU, Tibetan's sign u before sign i. Others as Unicode says.
pub(crate) fn modified_class(c: char) -> u8 {
    modify_class(ucd::combining_class(c))
}

/// `modified_class` of a combining class.
pub(crate) fn modify_class(ccc: u8) -> u8 {
    const HEBREW_ARABIC: [u8; 27] = [22, 15, 16, 17, 23, 18, 19, 20, 21, 14, 24, 12, 25, 13, 10, 11, 26, 28, 29, 30, 31, 32, 33, 27, 34, 35, 36];
    match ccc {
        k @ 10..=36 => HEBREW_ARABIC[(k - 10) as usize],
        84 => 4,
        91 => 5,
        103 => 3,
        130 => 132,
        132 => 131,
        k => k,
    }
}

/// Arabic's modifier combining marks (UAX #53 table 1): moved before the other marks of their class.
const ARABIC_MCM: [char; 14] = ['\u{0654}', '\u{0655}', '\u{0658}', '\u{06DC}', '\u{06E3}', '\u{06E7}', '\u{06E8}', '\u{08CA}', '\u{08CB}', '\u{08CD}', '\u{08CE}', '\u{08CF}', '\u{08D3}', '\u{08F3}'];

fn is_variation_selector(c: char) -> bool {
    matches!(c, '\u{180B}'..='\u{180D}' | '\u{180F}' | '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}')
}

/// One character being normalized: itself, its cluster, its (modified) combining class, and whether it
/// stands for another (a Thai private-use form: its class and kind are the other's).
#[derive(Clone, Copy)]
struct Nc {
    c: char,
    cl: usize,
    cc: u8,
    m: bool,
}

/// The character whose properties `c` has: itself, or for a Thai private-use form put there by the
/// shaper (`mapped`), the Thai character it stands for.
pub(crate) fn props_of(c: char, mapped: bool) -> char {
    if mapped {
        crate::thai::origin(c).unwrap_or(c)
    } else {
        c
    }
}

/// Decomposes `ab` into `out` the way HarfBuzz does: the second part must be in the font; the first is
/// taken whole when the font has it and `shortest`, else decomposed further if it can be. The parts
/// written, 0 for none.
fn decompose_into(font: &Font, dec: fn(char) -> Option<(char, Option<char>)>, ab: char, cl: usize, shortest: bool, out: &mut Vec<Nc>, depth: u32) -> usize {
    let Some((a, b)) = dec(ab).filter(|_| depth < 8) else { return 0 };
    if b.is_some_and(|b| !font.has(b)) {
        return 0;
    }
    let push = |out: &mut Vec<Nc>, c: char| out.push(Nc { c, cl, cc: modified_class(c), m: false });
    let has_a = font.has(a);
    if shortest && has_a {
        push(out, a);
        b.map(|b| push(out, b));
        return 1 + b.is_some() as usize;
    }
    let mark = out.len();
    let n = decompose_into(font, dec, a, cl, shortest, out, depth + 1);
    if n > 0 {
        b.map(|b| push(out, b));
        return n + b.is_some() as usize;
    }
    out.truncate(mark);
    if has_a {
        push(out, a);
        b.map(|b| push(out, b));
        return 1 + b.is_some() as usize;
    }
    0
}

/// HarfBuzz's normalization for fonts (UAX #15 shaped for what a font draws): a letter is decomposed
/// when the font draws its parts (when marks follow it, or always in `ComposedNoShortCircuit`; alone
/// only when the font lacks it); runs of marks are put in (modified) combining-class order, the
/// clusters of what moved made one; Arabic's modifier marks go first (UAX #53); then a mark is composed
/// with its letter when the font draws the composite, the clusters between made one. Linear: a run of
/// more than 32 marks is left as it is.
///
/// `mapped` (empty, or one flag per character) marks Thai private-use forms the shaper put there: they
/// keep their place by their origin's class (`props_of`); it is reordered with the characters.
/// `gids`: when every character is kept as it is (the quick path), each one's glyph (0 for a private-use
/// form), so the glyphs need not be looked up again; else empty.
fn normalize(font: &Font, chars: &mut Vec<(char, usize)>, mapped: &mut Vec<bool>, rules: &NormRules, kept: &mut Vec<Nc>, gids: &mut Vec<u16>) {
    let (mode, arabic, dec) = (rules.mode, rules.arabic, rules.decompose);
    let n = chars.len();
    let tagged = mapped.len() == n && mapped.iter().any(|&m| m);
    let m_at = |i: usize| tagged && mapped[i];
    let is_mark = |i: usize| ucd::mark(props_of(chars[i].0, m_at(i)));
    let short = mode != NormMode::ComposedNoShortCircuit;
    // no marks, and every character in the font (or a private-use form, never decomposed): each is
    // kept as it is (below, `decompose_one` with `short`), nothing to reorder or compose
    gids.clear();
    if short
        && (0..n).all(|i| {
            let g = if m_at(i) { 0 } else { font.glyph(chars[i].0) };
            gids.push(g);
            !is_mark(i) && (m_at(i) || g != 0)
        })
    {
        if !tagged {
            mapped.clear();
        }
        return;
    }
    gids.clear();
    let mut v = reuse(kept);
    v.reserve(n + n / 4);
    let mut all_simple = true;
    let decompose_one = |v: &mut Vec<Nc>, (c, cl): (char, usize), m: bool, shortest: bool| {
        if m {
            // a private-use form: never decomposed, its origin's class
            v.push(Nc { c, cl, cc: modified_class(props_of(c, true)), m: true });
        } else if shortest && font.has(c) {
            v.push(Nc { c, cl, cc: modified_class(c), m: false });
        } else if decompose_into(font, dec, c, cl, shortest, v, 0) == 0 {
            v.push(Nc { c, cl, cc: modified_class(c), m: false });
        }
    };
    let always = mode == NormMode::None;
    let mut idx = 0;
    while idx < n {
        // letters with no marks after them, but the last (the marks' letter)
        let mut end = idx + 1;
        while end < n && !is_mark(end) {
            end += 1;
        }
        if end < n {
            end -= 1;
        }
        while idx < end {
            decompose_one(&mut v, chars[idx], m_at(idx), short);
            idx += 1;
        }
        if idx == n {
            break;
        }
        all_simple = false;
        // a letter and its marks: decomposed so the marks can find their places
        end = idx + 1;
        while end < n && is_mark(end) {
            end += 1;
        }
        if chars[idx..end].iter().any(|c| is_variation_selector(c.0)) {
            v.extend((idx..end).map(|k| Nc { c: chars[k].0, cl: chars[k].1, cc: modified_class(props_of(chars[k].0, m_at(k))), m: m_at(k) }));
        } else {
            for k in idx..end {
                decompose_one(&mut v, chars[k], m_at(k), always);
            }
        }
        idx = end;
    }
    if !all_simple {
        let cl: fn(&mut Nc) -> &mut usize = |x| &mut x.cl;
        let mut i = 0;
        while i < v.len() {
            if v[i].cc == 0 {
                i += 1;
                continue;
            }
            let mut end = i + 1;
            while end < v.len() && v[end].cc != 0 {
                end += 1;
            }
            if end - i <= 32 {
                // a stable insertion sort; what moves takes the clusters it passed into its own
                for k in i + 1..end {
                    let item = v[k];
                    let mut j = k;
                    while j > i && v[j - 1].cc > item.cc {
                        j -= 1;
                    }
                    if j != k {
                        crate::ot::merge_by(&mut v, j, k + 1, cl);
                        v[j..=k].rotate_right(1);
                    }
                }
                if arabic {
                    reorder_arabic_mcm(&mut v, i, end);
                }
                if rules.hebrew {
                    reorder_hebrew(&mut v, i, end);
                }
            }
            i = end + 1;
        }
        // compose: a mark with the letter before it, when nothing between blocks it
        if always {
            chars.clear();
            chars.extend(v.iter().map(|x| (x.c, x.cl)));
            if tagged {
                *mapped = v.iter().map(|x| x.m).collect();
            }
            *kept = v;
            return;
        }
        let mut w = 0usize;
        let mut starter: Option<usize> = None;
        for r in 0..v.len() {
            let cur = v[r];
            if let Some(s) = starter.filter(|_| ucd::mark(props_of(cur.c, cur.m)) && !cur.m) {
                if s == w - 1 || v[w - 1].cc < cur.cc {
                    if let Some(k) = (rules.compose)(v[s].c, cur.c).filter(|&k| !v[s].m && font.has(k)) {
                        v[w] = cur;
                        merge_out(&mut v, s, w + 1, r + 1);
                        v[s].c = k;
                        v[s].cc = modified_class(k);
                        continue;
                    }
                }
            }
            v[w] = cur;
            w += 1;
            if cur.cc == 0 {
                starter = Some(w - 1);
            }
        }
        v.truncate(w);
    }
    chars.clear();
    chars.extend(v.iter().map(|x| (x.c, x.cl)));
    if tagged {
        mapped.clear();
        mapped.extend(v.iter().map(|x| x.m));
    } else {
        mapped.clear();
    }
    *kept = v;
}

/// While composing: the written `v[start..end]` (the last being the mark composed away) made one
/// cluster, reaching into the unread `v[rest..]` and back over the written ones that share an end's.
fn merge_out(v: &mut [Nc], mut start: usize, end: usize, rest: usize) {
    let low = v[start..end].iter().map(|x| x.cl).min().unwrap_or(0);
    let last = v[end - 1].cl;
    let mut k = rest;
    while k < v.len() && v[k].cl == last {
        v[k].cl = low;
        k += 1;
    }
    if v[start].cl != low {
        while start > 0 && v[start - 1].cl == v[start].cl {
            start -= 1;
        }
    }
    for x in &mut v[start..end] {
        x.cl = low;
    }
}

/// Arabic's modifier combining marks of class 220 or 230 moved to the front of the run of marks
/// (UAX #53, "Arabic Mark Rendering"), their clusters made one with what they passed; the marks before
/// them take classes 25 and 26 (HarfBuzz's) so the run is still in order.
/// Hebrew points in old fonts' order: a patah or qamats, then a sheva or hiriq, then a meteg or another
/// mark below: the meteg goes before the sheva or hiriq (the first such three only), their clusters one.
fn reorder_hebrew(v: &mut [Nc], start: usize, end: usize) {
    let m = modify_class;
    let found = (start..end.saturating_sub(2)).find(|&k| {
        [m(17), m(18)].contains(&v[k].cc) && [m(10), m(14)].contains(&v[k + 1].cc) && [m(22), 220].contains(&v[k + 2].cc)
    });
    if let Some(k) = found {
        crate::ot::merge_by(v, k + 1, k + 3, |x| &mut x.cl);
        v.swap(k + 1, k + 2);
    }
}

/// Hebrew's composition for fonts whose GPOS cannot place the points: Unicode's, and then the
/// presentation forms Unicode leaves out of composition (letters with dagesh, yod with hiriq, alef with
/// patah or qamats, vav with holam, the rafe letters, shin and sin with their dots), as old fonts draw them.
fn hebrew_compose(a: char, b: char) -> Option<char> {
    if let Some(c) = ucd::compose(a, b) {
        return Some(c);
    }
    // the letters with dagesh, alef to tav (none for het, final mem, final nun, ayin, final tsadi)
    const DAGESH: [u32; 27] = [
        0xFB30, 0xFB31, 0xFB32, 0xFB33, 0xFB34, 0xFB35, 0xFB36, 0, 0xFB38, 0xFB39, 0xFB3A, 0xFB3B, 0xFB3C, 0, 0xFB3E, 0, 0xFB40, 0xFB41, 0, 0xFB43,
        0xFB44, 0, 0xFB46, 0xFB47, 0xFB48, 0xFB49, 0xFB4A,
    ];
    let r = match (b as u32, a as u32) {
        (0x05B4, 0x05D9) => 0xFB1D,
        // Yiddish yod-yod with patah (Unicode: FB1F = 05F2 05B7)
        (0x05B7, 0x05F2) => 0xFB1F,
        (0x05B7, 0x05D0) => 0xFB2E,
        (0x05B8, 0x05D0) => 0xFB2F,
        (0x05B9, 0x05D5) => 0xFB4B,
        (0x05BC, a @ 0x05D0..=0x05EA) => DAGESH[(a - 0x05D0) as usize],
        (0x05BC, 0xFB2A) => 0xFB2C,
        (0x05BC, 0xFB2B) => 0xFB2D,
        (0x05BF, 0x05D1) => 0xFB4C,
        (0x05BF, 0x05DB) => 0xFB4D,
        (0x05BF, 0x05E4) => 0xFB4E,
        (0x05C1, 0x05E9) => 0xFB2A,
        (0x05C1, 0xFB49) => 0xFB2C,
        (0x05C2, 0x05E9) => 0xFB2B,
        (0x05C2, 0xFB49) => 0xFB2D,
        _ => 0,
    };
    char::from_u32(r).filter(|_| r != 0)
}

fn reorder_arabic_mcm(v: &mut [Nc], mut start: usize, end: usize) {
    let mut i = start;
    for cc in [220u8, 230] {
        while i < end && v[i].cc < cc {
            i += 1;
        }
        if i == end {
            break;
        }
        if v[i].cc > cc {
            continue;
        }
        let mut j = i;
        while j < end && v[j].cc == cc && ARABIC_MCM.contains(&v[j].c) {
            j += 1;
        }
        if i == j {
            continue;
        }
        crate::ot::merge_by(v, start, j, |x: &mut Nc| &mut x.cl);
        v[start..j].rotate_left(i - start);
        let new_start = start + j - i;
        let new_cc = if cc == 220 { 25 } else { 26 };
        for x in &mut v[start..new_start] {
            x.cc = new_cc;
        }
        start = new_start;
        i = j;
    }
}

/// The `kern` table (OpenType 1.9, Microsoft's version 0; subtables of format 0, horizontal, not
/// cross-stream) between neighbours, marks and invisible glyphs skipped; each pair's value split as
/// HarfBuzz does: half on the first glyph's advance, the rest on the second's advance and offset.
fn kern_table(t: &[u8], buf: &[Info], pos: &mut [Pos], skip: &dyn Fn(&Info) -> bool) {
    use crate::{i16be, u16be};
    if u16be(t, 0) != 0 {
        return; // Apple's version 1 is not read
    }
    let mut at = 4;
    for _ in 0..u16be(t, 2).min(64) {
        let (len, coverage) = (u16be(t, at + 2) as usize, u16be(t, at + 4));
        let st = crate::from(t, at);
        at += len.max(6);
        // format 0, horizontal, not minimum, not cross-stream
        if coverage >> 8 != 0 || coverage & 1 == 0 || coverage & 6 != 0 {
            continue;
        }
        let n = (u16be(st, 6) as usize).min(st.len().saturating_sub(14) / 6);
        let pair = |l: u16, r: u16| -> i32 {
            let key = (l as u32) << 16 | r as u32;
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let m = (lo + hi) / 2;
                let k = u32::from_be_bytes([st[14 + m * 6], st[15 + m * 6], st[16 + m * 6], st[17 + m * 6]]);
                match k.cmp(&key) {
                    std::cmp::Ordering::Less => lo = m + 1,
                    std::cmp::Ordering::Greater => hi = m,
                    std::cmp::Ordering::Equal => return i16be(st, 18 + m * 6) as i32,
                }
            }
            0
        };
        let mut prev: Option<usize> = None;
        for i in 0..buf.len() {
            if skip(&buf[i]) {
                continue;
            }
            if let Some(p) = prev {
                let k = pair(buf[p].id, buf[i].id);
                if k != 0 {
                    let k1 = k >> 1;
                    let k2 = k - k1;
                    pos[p].x_adv += k1;
                    pos[i].x_adv += k2;
                    pos[i].x_off += k2;
                }
            }
            prev = Some(i);
        }
    }
}

/// The OpenType language system tag (OpenType's language tag registry) for a BCP 47 language (`th`,
/// `zh-Hant`, `tr-TR`), for [`ShapeOptions::language`]: the languages whose fonts commonly carry `locl`
/// forms. None for others (the script's default forms are used).
pub fn language_tag(bcp47: &str) -> Option<[u8; 4]> {
    let lower = bcp47.trim().to_ascii_lowercase().replace('_', "-");
    let mut parts = lower.split('-');
    let lang = parts.next()?;
    let rest: Vec<&str> = parts.collect();
    if lang == "zh" {
        let t = if rest.iter().any(|p| matches!(*p, "hant" | "tw")) {
            b"ZHT "
        } else if rest.iter().any(|p| matches!(*p, "hk" | "mo")) {
            b"ZHH "
        } else {
            b"ZHS "
        };
        return Some(*t);
    }
    let t: &[u8; 4] = match lang {
        "th" => b"THA ",
        "lo" => b"LAO ",
        "km" => b"KHM ",
        "my" => b"BRM ",
        "en" => b"ENG ",
        "de" => b"DEU ",
        "fr" => b"FRA ",
        "es" => b"ESP ",
        "pt" => b"PTG ",
        "it" => b"ITA ",
        "nl" => b"NLD ",
        "ca" => b"CAT ",
        "ro" => b"ROM ",
        "mo" => b"MOL ",
        "tr" => b"TRK ",
        "az" => b"AZE ",
        "crh" => b"CRT ",
        "tt" => b"TAT ",
        "kk" => b"KAZ ",
        "ky" => b"KIR ",
        "pl" => b"PLK ",
        "cs" => b"CSY ",
        "sk" => b"SKY ",
        "hu" => b"HUN ",
        "sl" => b"SLV ",
        "hr" => b"HRV ",
        "sr" => b"SRB ",
        "mk" => b"MKD ",
        "bg" => b"BGR ",
        "ru" => b"RUS ",
        "uk" => b"UKR ",
        "be" => b"BEL ",
        "el" => b"ELL ",
        "lt" => b"LTH ",
        "lv" => b"LVI ",
        "et" => b"ETI ",
        "fi" => b"FIN ",
        "sv" => b"SVE ",
        "da" => b"DAN ",
        "no" | "nb" | "nn" => b"NOR ",
        "is" => b"ISL ",
        "sq" => b"SQI ",
        "ka" => b"KAT ",
        "hy" => b"HYE ",
        "he" | "iw" => b"IWR ",
        "ar" => b"ARA ",
        "fa" => b"FAR ",
        "ur" => b"URD ",
        "ug" => b"UYG ",
        "hi" => b"HIN ",
        "mr" => b"MAR ",
        "ne" => b"NEP ",
        "sa" => b"SAN ",
        "bn" => b"BEN ",
        "ta" => b"TAM ",
        "ja" => b"JAN ",
        "ko" => b"KOR ",
        "vi" => b"VIT ",
        "ms" => b"MLY ",
        "id" => b"IND ",
        "mn" => b"MNG ",
        _ => return None,
    };
    Some(*t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_to_opentype_tags() {
        assert_eq!(language_tag("th"), Some(*b"THA "));
        assert_eq!(language_tag("th-TH"), Some(*b"THA "));
        assert_eq!(language_tag("zh-Hant-TW"), Some(*b"ZHT "));
        assert_eq!(language_tag("zh-CN"), Some(*b"ZHS "));
        assert_eq!(language_tag("tr_TR"), Some(*b"TRK "));
        // Uyghur: Microsoft Uighur's local forms (its heh goal) come with it, as with HarfBuzz
        assert_eq!(language_tag("ug-Arab-CN"), Some(*b"UYG "));
        assert_eq!(language_tag("xx"), None);
        assert_eq!(language_tag(""), None);
        assert_eq!(&script_of("12 ไผ่"), b"Thai");
        assert_eq!(&script_of("12 !"), b"Zyyy");
    }

    fn forms(t: &str) -> Vec<u32> {
        joining_forms(&t.char_indices().map(|(i, c)| (c, i)).collect::<Vec<_>>())
    }

    #[test]
    fn joining_forms_by_the_state_machine() {
        // Arabic: BEH alone, two, three; a mark passed over; ALEF joins back only; LAM-ALEF; ZWNJ breaks
        assert_eq!(forms("ب"), [ISOL]);
        assert_eq!(forms("بب"), [INIT, FINA]);
        assert_eq!(forms("ببب"), [INIT, MEDI, FINA]);
        assert_eq!(forms("بَب"), [INIT, 0, FINA]);
        assert_eq!(forms("ابا"), [ISOL, INIT, FINA]);
        assert_eq!(forms("ب\u{200C}ب"), [ISOL, 0, ISOL]);
        assert_eq!(forms("ب\u{200D}"), [INIT, FINA]);
        assert_eq!(forms("b ب"), [0, 0, ISOL]);
        // Syriac ALAPH (Unicode 9.3): after a joining letter final then MED2, alone FIN2, after DALATH FIN3
        assert_eq!(forms("ܐ"), [ISOL]);
        assert_eq!(forms("ܒܐ"), [INIT, FINA]);
        assert_eq!(forms("ܒܐܒ"), [INIT, MED2, ISOL]);
        assert_eq!(forms("ܐܐ"), [ISOL, FIN2]);
        assert_eq!(forms("ܕܐ"), [ISOL, FIN3]);
        // Mongolian: a free variation selector takes its letter's form
        assert_eq!(forms("ᠭ\u{180B}ᠠ"), [INIT, INIT, FINA]);
    }
}

/// Scripts whose letters join (HarfBuzz's Arabic shaper serves them): Arabic, Syriac, Mongolian, N'Ko,
/// Phags-pa, Mandaic, Manichaean, Psalter Pahlavi, Adlam, Hanifi Rohingya, Sogdian, Chorasmian, Old Uyghur.
const JOINING_SCRIPTS: [&[u8; 4]; 13] = [b"Arab", b"Syrc", b"Mong", b"Nkoo", b"Phag", b"Mand", b"Mani", b"Phlp", b"Adlm", b"Rohg", b"Sogd", b"Chrs", b"Ougr"];

/// The joining forms' masks, one bit a feature.
const ISOL: u32 = 1;
const FINA: u32 = 2;
const FIN2: u32 = 4;
const FIN3: u32 = 8;
const MEDI: u32 = 16;
const MED2: u32 = 32;
const INIT: u32 = 64;
const FORM_FEATURES: [(&[u8; 4], u32); 7] = [(b"isol", ISOL), (b"fina", FINA), (b"fin2", FIN2), (b"fin3", FIN3), (b"medi", MEDI), (b"med2", MED2), (b"init", INIT)];

/// Each character's joining form (Unicode 9.2, "Cursive Joining", and 9.3's Syriac ALAPH forms), by
/// the state machine HarfBuzz uses: a letter joins the one before it when that one joins forward
/// (D, L, C) and it joins back (D, R, C); marks (T) are passed over. The bit of the form's feature, 0
/// for none.
fn joining_forms(chars: &[(char, usize)]) -> Vec<u32> {
    use ucd::jt;
    const NONE: u32 = 0;
    // [state][column] = (the previous letter's form, this one's, next state); columns: U, L, R, D,
    // ALAPH, DALATH/RISH; C counts as D
    #[rustfmt::skip]
    const TABLE: [[(u32, u32, u8); 6]; 7] = [
        // 0: the letter before does not join
        [(NONE, NONE, 0), (NONE, ISOL, 2), (NONE, ISOL, 1), (NONE, ISOL, 2), (NONE, ISOL, 1), (NONE, ISOL, 6)],
        // 1: R, ALAPH or DALATH/RISH, not joining forward
        [(NONE, NONE, 0), (NONE, ISOL, 2), (NONE, ISOL, 1), (NONE, ISOL, 2), (NONE, FIN2, 5), (NONE, ISOL, 6)],
        // 2: D or L, isolated so far, joining forward
        [(NONE, NONE, 0), (NONE, ISOL, 2), (INIT, FINA, 1), (INIT, FINA, 3), (INIT, FINA, 4), (INIT, FINA, 6)],
        // 3: D, final so far, joining forward
        [(NONE, NONE, 0), (NONE, ISOL, 2), (MEDI, FINA, 1), (MEDI, FINA, 3), (MEDI, FINA, 4), (MEDI, FINA, 6)],
        // 4: a final ALAPH
        [(NONE, NONE, 0), (NONE, ISOL, 2), (MED2, ISOL, 1), (MED2, ISOL, 2), (MED2, FIN2, 5), (MED2, ISOL, 6)],
        // 5: an ALAPH of form FIN2 or FIN3
        [(NONE, NONE, 0), (NONE, ISOL, 2), (ISOL, ISOL, 1), (ISOL, ISOL, 2), (ISOL, FIN2, 5), (ISOL, ISOL, 6)],
        // 6: DALATH or RISH
        [(NONE, NONE, 0), (NONE, ISOL, 2), (NONE, ISOL, 1), (NONE, ISOL, 2), (NONE, FIN3, 5), (NONE, ISOL, 6)],
    ];
    let mut forms = vec![NONE; chars.len()];
    let mut state = 0usize;
    let mut prev: Option<usize> = None;
    for (i, &(c, _)) in chars.iter().enumerate() {
        let col = match (ucd::joining_type(c), ucd::joining_group(c)) {
            (jt::T, _) => continue,
            (_, 1) => 4,
            (_, 2) => 5,
            (jt::L, _) => 1,
            (jt::R, _) => 2,
            (jt::D | jt::C, _) => 3,
            _ => 0,
        };
        let (before, this, next) = TABLE[state][col];
        if let (Some(p), true) = (prev, before != NONE) {
            forms[p] = before;
        }
        forms[i] = this;
        prev = Some(i);
        state = next as usize;
    }
    // Mongolian's free variation selectors take the form of the letter before them
    for i in 1..chars.len() {
        if matches!(chars[i].0, '\u{180B}'..='\u{180D}' | '\u{180F}') {
            forms[i] = forms[i - 1];
        }
    }
    forms
}

/// A shaping plan's key: script, direction, language, the caller's features.
pub(crate) type PlanKey = ([u8; 4], u8, Option<[u8; 4]>, Vec<([u8; 4], u32)>);
/// A plan's key as asked, the features borrowed (copied only when a plan is made).
pub(crate) type PlanAsk<'a> = ([u8; 4], u8, Option<[u8; 4]>, &'a [([u8; 4], u32)]);

/// What shaping a run needs that depends only on the font, the script, the language, the direction and
/// the features: the shaper, each GSUB stage's lookups and pause, GPOS's lookups. Worked out once and
/// kept with the font (`Font::plan`), as a browser shapes thousands of runs with few such keys.
pub(crate) struct Compiled {
    joining: bool,
    complex: Complex,
    stages: Vec<(Vec<(u16, u32, Feat)>, Pause)>,
    gpos: Vec<u16>,
    /// The `kern` table is applied (no kerning in GPOS, kerning on, a shaper that places by fallback).
    kern: bool,
    /// Shaped by `morx` (GSUB and the script's own shaper off), with the features asked as `feat`'s settings.
    morx: bool,
    morx_asked: Vec<crate::morx::Setting>,
    /// HarfBuzz's Thai shaper: SARA AM split, the private-use forms of a font without Thai GSUB.
    thai: bool,
    zero: Zero,
    /// Marks moved back by their width when zeroed (nothing else places them).
    adjust: bool,
    /// Marks placed by their boxes (no GPOS).
    fallback_marks: bool,
    /// Hebrew's shaper: its mark order, and its presentation forms when GPOS has no `mark`.
    hebrew: bool,
    hebrew_forms: bool,
    kind: Kind,
    /// Arabic in a font with none of `isol`, `fina`, `medi`, `init` but with presentation forms in its
    /// cmap: HarfBuzz joins it by those forms (its fallback shaping), not written here yet.
    arabic_fallback: bool,
}

/// When marks lose their widths.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Zero {
    None,
    Early,
    Late,
}

/// HarfBuzz's shapers, for what each does around GSUB and GPOS.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Default,
    Arabic,
    Thai,
    Hebrew,
    Hangul,
    Indic,
    Khmer,
    Myanmar,
    Use,
    /// What a script's own shaper becomes when `morx` shapes it.
    Dumber,
}

/// The scripts of the Universal Shaping Engine.
const USE_SCRIPTS: [&[u8; 4]; 87] = [
    b"Tibt", b"Mong", b"Sinh", b"Buhd", b"Hano", b"Tglg", b"Tagb", b"Limb", b"Tale", b"Bugi", b"Khar", b"Sylo", b"Tfng", b"Bali", b"Nkoo",
    b"Phag", b"Cham", b"Kali", b"Lepc", b"Rjng", b"Saur", b"Sund", b"Egyp", b"Java", b"Kthi", b"Mtei", b"Lana", b"Tavt", b"Batk", b"Brah",
    b"Mand", b"Cakm", b"Plrd", b"Shrd", b"Takr", b"Dupl", b"Gran", b"Khoj", b"Sind", b"Mahj", b"Mani", b"Modi", b"Hmng", b"Phlp", b"Sidd",
    b"Tirh", b"Ahom", b"Mult", b"Adlm", b"Bhks", b"Marc", b"Newa", b"Gonm", b"Soyo", b"Zanb", b"Dogr", b"Gong", b"Rohg", b"Maka", b"Medf",
    b"Sogo", b"Sogd", b"Elym", b"Nand", b"Hmnp", b"Wcho", b"Chrs", b"Diak", b"Kits", b"Yezi", b"Cpmn", b"Ougr", b"Tnsa", b"Toto", b"Vith",
    b"Kawi", b"Nagm", b"Gara", b"Gukh", b"Krai", b"Onao", b"Sunu", b"Todr", b"Tutg", b"Berf", b"Sidt", b"Tayo",
];
/// The rest of them (Unicode 17 and 18).
const USE_SCRIPTS_2: [&[u8; 4]; 4] = [b"Tols", b"Jurc", b"Pcun", b"Seal"];

/// Scripts written right to left: for a ligature's components in a vertical run.
const RTL_SCRIPTS: [&[u8; 4]; 34] = [
    b"Arab", b"Hebr", b"Syrc", b"Thaa", b"Cprt", b"Khar", b"Phnx", b"Nkoo", b"Lydi", b"Avst", b"Armi", b"Phli", b"Prti", b"Sarb", b"Orkh",
    b"Samr", b"Mand", b"Merc", b"Mero", b"Mani", b"Mend", b"Nbat", b"Narb", b"Palm", b"Phlp", b"Hatr", b"Adlm", b"Rohg", b"Sogo", b"Sogd",
    b"Elym", b"Chrs", b"Yezi", b"Ougr",
];

/// The `kern` table's subtables: (any a state machine, any across the line).
fn kern_kinds(t: &[u8]) -> (bool, bool) {
    use crate::u16be;
    let (mut machine, mut cross) = (false, false);
    if u16be(t, 0) == 0 {
        let mut at = 4;
        for _ in 0..u16be(t, 2).min(64) {
            let (len, coverage) = (u16be(t, at + 2) as usize, u16be(t, at + 4));
            machine |= coverage >> 8 == 1;
            cross |= coverage & 4 != 0;
            at += len.max(6);
        }
    } else if crate::u32be(t, 0) == 0x0001_0000 {
        let mut at = 8;
        for _ in 0..crate::u32be(t, 4).min(64) {
            let (len, coverage) = (crate::u32be(t, at) as usize, u16be(t, at + 4));
            machine |= coverage & 0xFF == 1;
            cross |= coverage & 0x4000 != 0;
            at += len.max(8);
        }
    }
    (machine, cross)
}

fn compile(font: &Font, iso: [u8; 4], rtl: bool, vertical: bool, o: &ShapeOptions) -> Compiled {
    let scripts = script_tags(iso);
    let gdef = font.table(b"GDEF").unwrap_or(&[]);
    let gsub_t = font.table(b"GSUB");
    // Apple's `morx` shapes the font when it has one, horizontally (or with no GSUB); one broken font's
    // table is passed over (HarfBuzz's list: AALMAGHRIBI.ttf, by the lengths of its morx, GSUB and GDEF)
    let morx = font.table(b"morx").is_some_and(|m| (m.len(), gsub_t.map_or(0, |t| t.len()), gdef.len()) != (19892, 2794, 340)) && (!vertical || gsub_t.is_none());
    let gsub = gsub_t.filter(|_| !morx).map(|t| Table::new(t, gdef, false).with_coords(font.coords()).right_to_left(rtl));
    // Indic scripts take the Indic shaper unless the font was made for no script (DFLT, latn) or for
    // the Universal Shaping Engine (dev3...)
    let chosen = gsub_t.map(|t| Table::new(t, gdef, false).with_coords(font.coords())).and_then(|g| g.chosen_script(&scripts));
    let generic = chosen.is_some_and(|t| &t == b"DFLT" || &t == b"latn");
    let kind = match &iso {
        b"Arab" if !vertical => Kind::Arabic,
        b"Syrc" if !vertical && chosen != Some(*b"DFLT") => Kind::Arabic,
        b"Thai" | b"Laoo" => Kind::Thai,
        b"Hang" => Kind::Hangul,
        b"Hebr" => Kind::Hebrew,
        b"Khmr" => Kind::Khmer,
        b"Mymr" if generic || chosen.is_some_and(|t| &t == b"mymr") => Kind::Default,
        b"Mymr" => Kind::Myanmar,
        s if indic::serves(s) && generic => Kind::Default,
        s if indic::serves(s) && chosen.is_some_and(|t| t[3] == b'3') => Kind::Use,
        s if indic::serves(s) => Kind::Indic,
        s if (USE_SCRIPTS.contains(&s) || USE_SCRIPTS_2.contains(&s)) && !generic => Kind::Use,
        _ => Kind::Default,
    };
    // the scripts that join as Arabic does are joined by Arabic's shaper and the USE's
    let joining = !morx && JOINING_SCRIPTS.contains(&&iso) && matches!(kind, Kind::Arabic | Kind::Use);
    let complex = if morx {
        Complex::None
    } else if kind == Kind::Use {
        Complex::Use { topographical: !joining }
    } else if indic::serves(&iso) && !chosen.is_some_and(|t| &t == b"DFLT" || &t == b"latn" || t[3] == b'3') {
        Complex::Indic(indic::Plan::new(font, gsub.as_ref(), iso, &scripts, o.language))
    } else if iso == *b"Khmr" {
        Complex::Khmer(khmer::Plan::new(gsub.as_ref(), &scripts, o.language))
    } else if iso == *b"Mymr" && !chosen.is_some_and(|t| &t == b"DFLT" || &t == b"latn" || &t == b"mymr") {
        Complex::Myanmar
    } else {
        Complex::None
    };
    let plan = match &complex {
        Complex::Indic(_) => indic_plan(o.features),
        Complex::Khmer(_) => khmer_plan(o.features),
        Complex::Myanmar => myanmar_plan(o.features),
        Complex::Use { .. } => use_plan(rtl, vertical, o.features),
        Complex::None if kind == Kind::Hangul => hangul_plan(rtl, vertical, o.features),
        Complex::None => gsub_plan(joining, rtl, vertical, o.features),
    };
    let stages = match &gsub {
        Some(g) => stage_lookups(g, &scripts, o.language, &plan),
        None => plan.iter().map(|st| (vec![], st.pause)).collect(),
    };
    let on = |t: &[u8; 4]| (*t, 1u32);
    let mut gfeats: Vec<([u8; 4], u32)> = [b"abvm", b"blwm", b"mark", b"mkmk"].map(on).to_vec();
    if vertical {
        gfeats.push(on(b"vkrn"));
    } else {
        gfeats.extend([b"kern", b"dist", b"curs"].map(on));
    }
    gfeats.extend_from_slice(o.features);
    let (mut gpos, mut gpos_kerns, mut gpos_mark, mut gpos_off) = (vec![], false, false, false);
    if let Some(t) = font.table(b"GPOS") {
        let g = Table::new(t, gdef, true).with_coords(font.coords());
        gpos_kerns = !g.lookups_for(&scripts, o.language, &[(*b"kern", 1)]).is_empty();
        gpos_mark = !g.lookups_for(&scripts, o.language, &[(*b"mark", 1)]).is_empty();
        // Hebrew's shaper uses GPOS only when it was made for Hebrew (HarfBuzz)
        gpos_off = kind == Kind::Hebrew && g.chosen_script(&scripts) != Some(*b"hebr");
        if !gpos_off {
            gpos = g.lookups_for(&scripts, o.language, &gfeats).into_iter().map(|l| l.0).collect();
        }
    }
    let kern_on = !vertical && gfeats.iter().rev().find(|f| &f.0 == b"kern").is_some_and(|f| f.1 != 0);
    // which of HarfBuzz's shapers, and what it does around the tables
    let kind = if morx && kind != Kind::Default { Kind::Dumber } else { kind };
    let (zero, fallback_position) = match kind {
        Kind::Default | Kind::Arabic | Kind::Hebrew => (Zero::Late, true),
        Kind::Thai => (Zero::Late, false),
        Kind::Hangul => (Zero::None, true),
        Kind::Myanmar | Kind::Use => (Zero::Early, false),
        Kind::Indic | Kind::Khmer | Kind::Dumber => (Zero::None, false),
    };
    let apply_gpos = font.table(b"GPOS").is_some() && !gpos_off;
    let kern_t = font.table(b"kern");
    let (machine, cross) = kern_t.map(kern_kinds).unwrap_or((false, false));
    let apply_kern = kern_t.is_some() && !(gpos_kerns && apply_gpos) && fallback_position;
    let zero = if apply_kern && machine { Zero::None } else { zero };
    let adjust = !apply_gpos && (!apply_kern || !cross);
    let fallback_marks = adjust && fallback_position;
    // (Apple Color Emoji's sequences: no moving back when morx shapes)
    let adjust = adjust && !morx;
    let morx_asked = if morx { crate::morx::requested(font.table(b"feat"), o.features) } else { vec![] };
    let arabic_fallback = kind == Kind::Arabic && iso == *b"Arab" && !morx && {
        let forms = [(*b"isol", 1), (*b"fina", 1), (*b"medi", 1), (*b"init", 1)];
        gsub.as_ref().is_none_or(|g| g.lookups_for(&scripts, o.language, &forms).is_empty())
            && (0xFB50..=0xFDFF).chain(0xFE70..=0xFEFC).filter_map(char::from_u32).any(|c| font.glyph(c) != 0)
    };
    Compiled { joining, complex, stages, gpos, kern: apply_kern && kern_on, morx, morx_asked, thai: kind == Kind::Thai, zero, adjust, fallback_marks, hebrew: kind == Kind::Hebrew, hebrew_forms: kind == Kind::Hebrew && !gpos_mark, kind, arabic_fallback }
}

/// The shapers that reorder syllables.
pub(crate) enum Complex {
    None,
    /// The Universal Shaping Engine; `topographical`: joining forms by the clusters' places (a script
    /// that does not join as Arabic does).
    Use { topographical: bool },
    Indic(indic::Plan),
    Khmer(khmer::Plan),
    Myanmar,
}

/// One feature in a stage: its value, the glyphs it is on (`mask`: u32::MAX all), and how it matches.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spec {
    tag: [u8; 4],
    value: u32,
    feat: Feat,
}

fn spec(tag: &[u8; 4], mask: u32) -> Spec {
    Spec { tag: *tag, value: 1, feat: Feat { mask, ..Default::default() } }
}

/// What a shaper does to the glyphs between two stages.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Pause {
    None,
    /// Indic: the syllables found.
    Syllables,
    /// Indic: initial reordering.
    Initial,
    /// Indic: final reordering.
    Final,
    /// Khmer: dotted circles, COENG RO and pre-base vowels to the front.
    Reorder,
    /// Syllables forgotten.
    Clear,
    /// USE: which glyphs were changed, forgotten.
    ClearSubst,
    /// USE: a glyph `rphf` changed is a repha.
    RecordRphf,
    /// USE: a glyph `pref` changed is drawn before the base.
    RecordPref,
}

/// A stage of GSUB features, and what runs after it.
pub(crate) struct Stage {
    feats: Vec<Spec>,
    pause: Pause,
}

fn stage(feats: Vec<Spec>) -> Stage {
    Stage { feats, pause: Pause::None }
}

/// The caller's features: a feature already planned takes the caller's value (0 turns it off), one not
/// planned goes in the last stage. A feature named twice stays in its first stage, as first planned.
fn add_user(plan: &mut [Stage], user: &[([u8; 4], u32)]) {
    for &(t, v) in user {
        match plan.iter_mut().flat_map(|s| s.feats.iter_mut()).find(|f| f.tag == t) {
            Some(f) => f.value = v,
            None => plan.last_mut().unwrap().feats.push(Spec { tag: t, value: v, feat: Feat::default() }),
        }
    }
}

/// The glyph for character `c`, or HarfBuzz's stand-in when the font has none (and nothing decomposed
/// it): a space (Zs) with a width of its own drawn with the font's space glyph, its kind returned for
/// [`fallback_spaces`]; U+2011 NON-BREAKING HYPHEN drawn with U+2010 HYPHEN's glyph.
fn glyph_or_stand_in(font: &Font, c: char) -> (u16, u8) {
    let id = font.glyph(c);
    if id != 0 {
        return (id, 0);
    }
    let kind = ucd::space_fallback(c);
    if kind != 0 {
        let space = font.glyph(' ');
        if space != 0 {
            return (space, kind);
        }
    }
    if c == '\u{2011}' {
        return (font.glyph('\u{2010}'), 0);
    }
    (0, 0)
}

/// The widths of spaces drawn with the space glyph (HarfBuzz's `fallback_spaces`): a fraction of the em,
/// 4/18 em, a digit's width, a full stop's (or a comma's), half the space; the space itself as it is.
fn fallback_spaces(font: &Font, buf: &[Info], pos: &mut [Pos], vertical: bool, line: i32) {
    use ucd::space_kind as k;
    let em = font.units_per_em as i32;
    let width_of = |g: u16| if vertical { -font.varied_v_advance(g).unwrap_or(line) } else { font.varied_advance(g) };
    for (g, p) in buf.iter().zip(pos.iter_mut()) {
        if g.space == 0 || g.done & crate::ot::LIGATED != 0 {
            continue;
        }
        let set = |p: &mut Pos, length: i32| if vertical { p.y_adv = -length } else { p.x_adv = length };
        match g.space {
            k::EM | k::EM_2 | k::EM_3 | k::EM_4 | k::EM_5 | k::EM_6 | k::EM_16 => set(p, (em + g.space as i32 / 2) / g.space as i32),
            k::EM_4_18 => set(p, (em as i64 * 4 / 18) as i32),
            k::FIGURE => {
                if let Some(d) = ('0'..='9').map(|d| font.glyph(d)).find(|&d| d != 0) {
                    let w = width_of(d);
                    if vertical { p.y_adv = w } else { p.x_adv = w }
                }
            }
            k::PUNCTUATION => {
                let d = Some(font.glyph('.')).filter(|&d| d != 0).or(Some(font.glyph(',')).filter(|&d| d != 0));
                if let Some(d) = d {
                    let w = width_of(d);
                    if vertical { p.y_adv = w } else { p.x_adv = w }
                }
            }
            k::NARROW => {
                if vertical { p.y_adv /= 2 } else { p.x_adv /= 2 }
            }
            _ => {}
        }
    }
}

/// A shaper's own value for feature `t`, over the caller's (HarfBuzz's `override_features`): set where
/// the plan has it, added to the last stage when it has not and the value turns it on.
fn force(plan: &mut [Stage], t: &[u8; 4], value: u32) {
    let mut found = false;
    for f in plan.iter_mut().flat_map(|s| s.feats.iter_mut()).filter(|f| &f.tag == t) {
        f.value = value;
        found = true;
    }
    if !found && value != 0 {
        plan.last_mut().unwrap().feats.push(Spec { tag: *t, value, feat: Feat::default() });
    }
}

/// GSUB's features in the stages HarfBuzz applies them (OpenType's "Shaping and layout" order): `rvrn`
/// alone first; then the run's direction; for joining scripts `ccmp`, `locl`, each joining form in its own
/// stage, `rlig`; then the rest with the caller's. A feature named again stays in its first stage; the
/// caller's value is the one kept.
fn gsub_plan(joining: bool, rtl: bool, vertical: bool, user: &[([u8; 4], u32)]) -> Vec<Stage> {
    let g = |t: &[u8; 4]| spec(t, u32::MAX);
    let mut plan: Vec<Stage> = vec![stage(vec![g(b"rvrn")])];
    let mut first = if rtl { vec![g(b"rtla"), g(b"rtlm")] } else { vec![g(b"ltra"), g(b"ltrm")] };
    if joining {
        first.push(g(b"stch"));
        plan.push(stage(first));
        plan.push(stage(vec![g(b"ccmp"), g(b"locl")]));
        for (t, m) in FORM_FEATURES {
            plan.push(stage(vec![spec(t, m)]));
        }
        plan.push(stage(vec![g(b"rlig")]));
        plan.push(stage(vec![g(b"calt"), g(b"rclt"), g(b"liga"), g(b"clig"), g(b"mset")]));
    } else {
        first.extend([g(b"ccmp"), g(b"locl"), g(b"rlig")]);
        if vertical {
            // `vert` alone (HarfBuzz leaves `vrt2` to be asked for), found in any script
            first.push(g(b"vert"));
        } else {
            first.extend([g(b"rclt"), g(b"calt"), g(b"clig"), g(b"liga")]);
        }
        plan.push(stage(first));
    }
    add_user(&mut plan, user);
    plan
}

/// The Indic shaper's stages: syllables found after the direction's features; `locl` and `ccmp`; initial
/// reordering; each basic feature alone, within its syllable (those for some glyphs only on the glyphs
/// reordering marked, ZWJ and ZWNJ matched as written); final reordering; the presentation features
/// with the common ones (no `liga`).
fn indic_plan(user: &[([u8; 4], u32)]) -> Vec<Stage> {
    let syl = |t: &[u8; 4], mask: u32, manual: bool| Spec { tag: *t, value: 1, feat: Feat { mask, auto_zwj: !manual, auto_zwnj: !manual, per_syllable: true } };
    let g = |t: &[u8; 4]| spec(t, u32::MAX);
    let mut plan = vec![stage(vec![g(b"rvrn")]), Stage { feats: vec![g(b"ltra"), g(b"ltrm")], pause: Pause::Syllables }, Stage { feats: vec![syl(b"locl", u32::MAX, false), syl(b"ccmp", u32::MAX, false)], pause: Pause::Initial }];
    for (t, m) in indic::BASIC {
        plan.push(stage(vec![syl(t, m, true)]));
    }
    plan.last_mut().unwrap().pause = Pause::Final;
    let mut last: Vec<Spec> = indic::PRESENTATION.iter().map(|&(t, m)| syl(t, m, true)).collect();
    last.extend([g(b"rlig"), g(b"calt"), g(b"clig"), g(b"rclt")]);
    plan.push(Stage { feats: last, pause: Pause::Clear });
    add_user(&mut plan, user);
    // HarfBuzz's override, after the caller's: no `liga` (a caller's `liga=1`, as a browser always
    // asks, is not applied)
    force(&mut plan, b"liga", 0);
    plan
}

/// The Myanmar shaper's stages: syllables found after the direction's features; `locl` and `ccmp`;
/// reordering; `rphf`, `pref`, `blwf` and `pstf` each alone within its syllable (ZWJ matched as written);
/// the presentation features with the common ones.
/// Hangul's stages: the jamo's features (`ljmo`, `vjmo`, `tjmo`, each on the jamo the shaper marked) with
/// the common ones, `calt` on all but jamo.
fn hangul_plan(rtl: bool, vertical: bool, user: &[([u8; 4], u32)]) -> Vec<Stage> {
    use crate::hangul::{M_CALT, M_LJMO, M_TJMO, M_VJMO};
    let mut plan = gsub_plan(false, rtl, vertical, &[]);
    let first = &mut plan[1].feats;
    first.splice(2..2, [spec(b"ljmo", M_LJMO), spec(b"vjmo", M_VJMO), spec(b"tjmo", M_TJMO)]);
    for f in first.iter_mut().filter(|f| &f.tag == b"calt") {
        f.feat.mask = M_CALT;
    }
    if vertical {
        first.push(spec(b"calt", M_CALT));
    }
    add_user(&mut plan, user);
    plan
}

/// The USE's stages (HarfBuzz's): clusters found after the direction's features; `locl`, `ccmp`,
/// `nukt`, `akhn` within the cluster; `rphf` on its first glyphs, the reph recorded; `pref`, recorded;
/// the basic features; the reordering; the joining forms; the presentation features with the common ones.
fn use_plan(rtl: bool, vertical: bool, user: &[([u8; 4], u32)]) -> Vec<Stage> {
    let g = |t: &[u8; 4]| spec(t, u32::MAX);
    let syl = |t: &[u8; 4], mask: u32, manual: bool| Spec { tag: *t, value: 1, feat: Feat { mask, auto_zwj: !manual, auto_zwnj: true, per_syllable: true } };
    let manual = |t: &[u8; 4]| Spec { tag: *t, value: 1, feat: Feat { mask: u32::MAX, auto_zwj: false, auto_zwnj: true, per_syllable: false } };
    let first = if rtl { vec![g(b"rtla"), g(b"rtlm")] } else { vec![g(b"ltra"), g(b"ltrm")] };
    let mut last: Vec<Spec> = crate::use_shaper::OTHER.iter().map(|t| manual(t)).collect();
    last.push(g(b"rlig"));
    if vertical {
        last.push(g(b"vert"));
    } else {
        last.extend([g(b"calt"), g(b"clig"), g(b"liga"), g(b"rclt")]);
    }
    let forms = [ISOL, INIT, MEDI, FINA];
    let mut plan = vec![
        stage(vec![g(b"rvrn")]),
        Stage { feats: first, pause: Pause::Syllables },
        Stage { feats: vec![syl(b"locl", u32::MAX, false), syl(b"ccmp", u32::MAX, false), syl(b"nukt", u32::MAX, false), syl(b"akhn", u32::MAX, true)], pause: Pause::ClearSubst },
        Stage { feats: vec![syl(b"rphf", crate::use_shaper::M_RPHF, true)], pause: Pause::RecordRphf },
        Stage { feats: vec![], pause: Pause::ClearSubst },
        Stage { feats: vec![syl(b"pref", u32::MAX, true)], pause: Pause::RecordPref },
        Stage { feats: crate::use_shaper::BASIC.iter().map(|t| syl(t, u32::MAX, true)).collect(), pause: Pause::Reorder },
        Stage { feats: vec![], pause: Pause::Clear },
        stage(crate::use_shaper::TOPOGRAPHICAL.iter().zip(forms).map(|(t, m)| spec(t, m)).collect()),
        stage(last),
    ];
    add_user(&mut plan, user);
    plan
}

fn myanmar_plan(user: &[([u8; 4], u32)]) -> Vec<Stage> {
    let g = |t: &[u8; 4]| spec(t, u32::MAX);
    let zwj = |t: &[u8; 4], per_syllable: bool| Spec { tag: *t, value: 1, feat: Feat { auto_zwj: false, per_syllable, ..Default::default() } };
    let syl = |t: &[u8; 4]| Spec { tag: *t, value: 1, feat: Feat { per_syllable: true, ..Default::default() } };
    let mut plan = vec![stage(vec![g(b"rvrn")]), Stage { feats: vec![g(b"ltra"), g(b"ltrm")], pause: Pause::Syllables }, Stage { feats: vec![syl(b"locl"), syl(b"ccmp")], pause: Pause::Reorder }];
    for t in myanmar::BASIC {
        plan.push(stage(vec![zwj(t, true)]));
    }
    plan.last_mut().unwrap().pause = Pause::Clear;
    let mut last: Vec<Spec> = myanmar::PRESENTATION.iter().map(|t| zwj(t, false)).collect();
    last.extend([g(b"rlig"), g(b"calt"), g(b"clig"), g(b"liga"), g(b"rclt")]);
    plan.push(stage(last));
    add_user(&mut plan, user);
    plan
}

/// The Khmer shaper's stages: syllables found after the direction's features; reordering; `locl`,
/// `ccmp` and the masked features together, within each syllable; the presentation features with the
/// common ones (`clig`, no `liga`).
fn khmer_plan(user: &[([u8; 4], u32)]) -> Vec<Stage> {
    let g = |t: &[u8; 4]| spec(t, u32::MAX);
    let manual = |t: &[u8; 4], mask: u32, per_syllable: bool| Spec { tag: *t, value: 1, feat: Feat { mask, auto_zwj: false, auto_zwnj: false, per_syllable } };
    let mut third = vec![manual(b"locl", u32::MAX, true), manual(b"ccmp", u32::MAX, true)];
    for f in &mut third {
        f.feat.auto_zwj = true;
        f.feat.auto_zwnj = true;
    }
    third.extend(khmer::BASIC.iter().map(|&(t, m)| manual(t, m, true)));
    let mut last: Vec<Spec> = khmer::PRESENTATION.iter().map(|t| manual(t, u32::MAX, false)).collect();
    last.extend([g(b"rlig"), g(b"calt"), g(b"clig"), g(b"rclt")]);
    let mut plan = vec![
        stage(vec![g(b"rvrn")]),
        Stage { feats: vec![g(b"ltra"), g(b"ltrm")], pause: Pause::Syllables },
        Stage { feats: vec![], pause: Pause::Reorder },
        Stage { feats: third, pause: Pause::Clear },
        stage(last),
    ];
    add_user(&mut plan, user);
    // HarfBuzz's overrides, after the caller's: `clig` always (the Khmer specification's required
    // ligatures, also when a browser turns ligatures off for letter-spacing), `liga` never
    force(&mut plan, b"clig", 1);
    force(&mut plan, b"liga", 0);
    plan
}

/// Each stage's lookups, in the lookup list's order within the stage (a lookup two features share runs
/// once, on the glyphs of both), and its pause. The language system's required feature runs in the
/// stage of its tag, else the first.
fn stage_lookups(gsub: &Table, scripts: &[[u8; 4]], lang: Option<[u8; 4]>, plan: &[Stage]) -> Vec<(Vec<(u16, u32, Feat)>, Pause)> {
    let required = gsub.required_feature(scripts, lang);
    let req_stage = required.as_ref().and_then(|(t, _)| plan.iter().position(|s| s.feats.iter().any(|f| &f.tag == t))).unwrap_or(0);
    let mut seen: Vec<[u8; 4]> = vec![];
    let mut out = vec![];
    for (k, st) in plan.iter().enumerate() {
        // lookup -> (value, how)
        let mut lookups: std::collections::BTreeMap<u16, (u32, Feat)> = std::collections::BTreeMap::new();
        if k == req_stage {
            for &l in required.iter().flat_map(|r| r.1.iter()) {
                lookups.insert(l, (1, Feat::default()));
            }
        }
        for f in &st.feats {
            if seen.contains(&f.tag) {
                continue;
            }
            seen.push(f.tag);
            if f.value == 0 {
                continue;
            }
            for (l, v) in gsub.lookups_with(scripts, lang, &[(f.tag, f.value)], false) {
                let e = lookups.entry(l).or_insert((v, f.feat));
                e.0 = e.0.max(v);
                e.1.mask |= f.feat.mask;
                e.1.auto_zwj &= f.feat.auto_zwj;
                e.1.auto_zwnj &= f.feat.auto_zwnj;
            }
        }
        out.push((lookups.into_iter().map(|(l, (v, f))| (l, v, f)).collect(), st.pause));
    }
    out
}

/// A glyph's y offset with its cursive parents' added (once each; a chain longer than 64 or a loop stops).
fn cursive_y(pos: &mut [Pos], done: &mut [bool], i: usize, depth: u32) {
    if done[i] || depth > 64 {
        return;
    }
    done[i] = true;
    if let Some(p) = pos[i].cursive.filter(|&p| p < pos.len() && p != i) {
        cursive_y(pos, done, p, depth + 1);
        pos[i].y_off += pos[p].y_off;
    }
}
