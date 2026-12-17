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
//!    `calt`, `clig`, `liga`; top to bottom `vert`, `vrt2` instead of the ones for a horizontal line) and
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
//! each); Khmer (`khmer.rs`) and Myanmar (`myanmar.rs`); every other script as above. Indic, Khmer and
//! Myanmar marks keep their widths (Myanmar's are zeroed before GPOS). The stages and their lookups are
//! worked out once per font, script, language, direction and features (`Compiled`, kept in the font).
//! A letter and a variation selector take the font's variant glyph (`cmap` format 14).
//!
//! Offsets are HarfBuzz's: from the pen where the glyph is drawn, y up, in font units; a glyph's
//! advance moves the pen after it. Not done yet (written in HANDOFF): the Universal Shaping Engine (fonts
//! with `dev3`-style tags, Tibetan, Sinhala, Balinese and the rest go through the default shaper), Thai
//! fonts without GSUB (Windows' private-use forms), marks placed by their outlines when a font has no
//! GPOS, and variable fonts' instances.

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

const THAI_ABOVE: fn(char) -> bool = |c| matches!(c as u32, 0x0E31 | 0x0E34..=0x0E37 | 0x0E47..=0x0E4E);
const LAO_ABOVE: fn(char) -> bool = |c| matches!(c as u32, 0x0EB1 | 0x0EB4..=0x0EB7 | 0x0EBB | 0x0EC8..=0x0ECE);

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
    if !ucd::default_ignorable(c) {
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

/// Shapes one run of `text` in `font` (see the module's notes for what is done).
pub fn shape(font: &Font, text: &str, o: &ShapeOptions) -> Vec<ShapedGlyph> {
    if text.is_empty() {
        return vec![];
    }
    let iso = o.script.unwrap_or_else(|| script_of(text));
    let rtl = o.direction == Direction::RightToLeft;
    let vertical = o.direction == Direction::TopToBottom;
    // characters (2, 3)
    let mut chars: Vec<(char, usize)> = Vec::with_capacity(text.len());
    let am = match &iso {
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
    let plan = font.plan((iso, o.direction as u8, o.language, o.features.to_vec()), || compile(font, iso, rtl, vertical, o));
    let gdef = font.table(b"GDEF").unwrap_or(&[]);
    let gsub = font.table(b"GSUB").map(|t| Table::new(t, gdef, false).right_to_left(rtl));
    let rules = match &plan.complex {
        Complex::Indic(_) => {
            indic::vowel_constraints(&iso, &mut chars);
            NormRules { mode: NormMode::ComposedNoShortCircuit, arabic: false, decompose: |c| if indic::keep_whole(c) { None } else { ucd::decompose(c) }, compose: indic::compose }
        }
        Complex::Khmer(_) => NormRules { mode: NormMode::ComposedNoShortCircuit, arabic: false, decompose: khmer::decompose, compose: khmer::compose },
        Complex::Myanmar => NormRules { mode: NormMode::ComposedNoShortCircuit, arabic: false, decompose: ucd::decompose, compose: ucd::compose },
        Complex::None => NormRules { mode: NormMode::Composed, arabic: plan.joining, decompose: ucd::decompose, compose: ucd::compose },
    };
    let syllabic = !matches!(plan.complex, Complex::None);
    normalize(font, &mut chars, &rules);
    // a letter and the variation selector after it: the font's variant glyph for the pair, when its
    // cmap has one (format 14), else both kept (the selector hidden later)
    let mut variant: Vec<Option<u16>> = vec![None; chars.len()];
    if chars.iter().any(|c| is_variation_selector(c.0)) {
        let (mut out, mut vo) = (Vec::with_capacity(chars.len()), Vec::with_capacity(chars.len()));
        let mut k = 0;
        while k < chars.len() {
            if k + 1 < chars.len() && is_variation_selector(chars[k + 1].0) && !is_variation_selector(chars[k].0) {
                if let Some(g) = font.variation_glyph(chars[k].0, chars[k + 1].0) {
                    out.push((chars[k].0, chars[k].1.min(chars[k + 1].1)));
                    vo.push(Some(g));
                    k += 2;
                    continue;
                }
            }
            out.push(chars[k]);
            vo.push(None);
            k += 1;
        }
        chars = out;
        variant = vo;
    }
    // glyphs (4)
    let has_classes = crate::u16be(gdef, 4) != 0;
    let forms = if plan.joining { joining_forms(&chars) } else { vec![0; chars.len()] };
    let mut buf: Vec<Info> = chars
        .iter()
        .zip(&forms)
        .zip(&variant)
        .map(|((&(c, cl), &mask), &var)| {
            let id = var.unwrap_or_else(|| font.glyph(c));
            let class = if has_classes { crate::ot::Gdef(gdef).class(id) } else if ucd::nonspacing_mark(c) { 3 } else { 1 };
            // invisible glyphs skipped over by GPOS's matching, and by GSUB's but ZWJ and ZWNJ
            let ign = ignorable_bits(c);
            let (cat, ipos) = if syllabic { ucd::indic(c) } else { (0, 0) };
            Info { id, cluster: cl, class, mask, ign, cat, ipos, letter: ucd::letter_mark_or_format(c), ..Default::default() }
        })
        .collect();
    unhide_cgj(&chars, &mut buf);
    for (lookups, pause) in &plan.stages {
        if let Some(g) = &gsub {
            for &(l, v, feat) in lookups {
                g.substitute_value(l, &mut buf, v, &feat);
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
    let line = font.ascender as i32 - font.descender as i32;
    let mut pos: Vec<Pos> = buf
        .iter()
        .map(|g| if vertical { Pos { y_adv: -font.v_advance(g.id).map(i32::from).unwrap_or(line), ..Default::default() } } else { Pos { x_adv: font.advance(g.id) as i32, ..Default::default() } })
        .collect();
    // Myanmar's marks lose their widths before GPOS (moved back by their width when no GPOS places them)
    if matches!(plan.complex, Complex::Myanmar) && !vertical {
        let adjust = font.table(b"GPOS").is_none() && !rtl;
        for (g, p) in buf.iter().zip(pos.iter_mut()) {
            if g.class == 3 {
                if adjust {
                    p.x_off -= p.x_adv;
                }
                p.x_adv = 0;
            }
        }
    }
    if let Some(t) = font.table(b"GPOS") {
        let gpos = Table::new(t, gdef, true).right_to_left(rtl);
        for &l in &plan.gpos {
            gpos.position(l, &buf, &mut pos);
        }
    }
    // a font with no kerning in GPOS: its `kern` table, if kerning is on
    if !plan.gpos_kerns && plan.kern_on {
        if let Some(t) = font.table(b"kern") {
            kern_table(t, &buf, &mut pos, &|g: &Info| g.class == 3 || g.ign & crate::ot::IGN_DEFAULT != 0);
        }
    }
    // marks without advances (7); Indic's keep theirs
    for (g, p) in buf.iter().zip(pos.iter_mut()) {
        if g.class == 3 && !vertical && !syllabic {
            if p.attach.is_none() && !rtl {
                p.x_off -= p.x_adv;
            }
            p.x_adv = 0;
        }
    }
    // invisible characters: a glyph that is still one such character alone
    let space = font.glyph(' ');
    let mut keep = vec![true; buf.len()];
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
    let order: Vec<usize> = if rtl { (0..n).rev().collect() } else { (0..n).collect() };
    let mut pen = vec![(0i32, 0i32); n];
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
    let mut done = vec![false; n];
    for i in 0..n {
        cursive_y(&mut pos, &mut done, i, 0);
    }
    let mut abs = vec![(0i32, 0i32); n];
    for i in 0..n {
        abs[i] = match pos[i].attach {
            Some((j, dx, dy)) if j < i => (abs[j].0 + dx + pos[i].x_off, abs[j].1 + dy + pos[i].y_off),
            _ => (pen[i].0 + pos[i].x_off, pen[i].1 + pos[i].y_off),
        };
    }
    let half = |id: u16| font.advance(id) as i32 / 2;
    let asc = font.ascender as i32;
    order
        .into_iter()
        .filter(|&i| keep[i])
        .map(|i| {
            let (mut xo, mut yo) = (abs[i].0 - pen[i].0, abs[i].1 - pen[i].1);
            if vertical {
                // from the glyph's vertical origin (the middle of its width, the ascender above)
                xo -= half(buf[i].id);
                yo -= asc;
            }
            ShapedGlyph { id: buf[i].id, cluster: buf[i].cluster, x_advance: pos[i].x_adv, y_advance: pos[i].y_adv, x_offset: xo, y_offset: yo }
        })
        .collect()
}

/// A shaper's normalization: its mode, Arabic's mark reordering, and its own decomposition and
/// composition (Indic keeps some letters whole and never puts split matras together again).
pub(crate) struct NormRules {
    pub mode: NormMode,
    pub arabic: bool,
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
}

/// HarfBuzz's "modified" combining classes: Hebrew's points in the order of the SBL Hebrew manual,
/// Arabic's SHADDA first (Unicode's normalization FAQ 8, 9), Telugu's length marks before the virama,
/// Thai's SARA U and UU before PHINTHU, Tibetan's sign u before sign i. Others as Unicode says.
pub(crate) fn modified_class(c: char) -> u8 {
    const HEBREW_ARABIC: [u8; 27] = [22, 15, 16, 17, 23, 18, 19, 20, 21, 14, 24, 12, 25, 13, 10, 11, 26, 28, 29, 30, 31, 32, 33, 27, 34, 35, 36];
    match ucd::combining_class(c) {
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

/// One character being normalized: itself, its cluster, its (modified) combining class.
#[derive(Clone, Copy)]
struct Nc {
    c: char,
    cl: usize,
    cc: u8,
}

/// Decomposes `ab` into `out` the way HarfBuzz does: the second part must be in the font; the first is
/// taken whole when the font has it and `shortest`, else decomposed further if it can be. The parts
/// written, 0 for none.
fn decompose_into(font: &Font, dec: fn(char) -> Option<(char, Option<char>)>, ab: char, cl: usize, shortest: bool, out: &mut Vec<Nc>, depth: u32) -> usize {
    let Some((a, b)) = dec(ab).filter(|_| depth < 8) else { return 0 };
    if b.is_some_and(|b| !font.has(b)) {
        return 0;
    }
    let push = |out: &mut Vec<Nc>, c: char| out.push(Nc { c, cl, cc: modified_class(c) });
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
pub(crate) fn normalize(font: &Font, chars: &mut Vec<(char, usize)>, rules: &NormRules) {
    let (mode, arabic, dec) = (rules.mode, rules.arabic, rules.decompose);
    let n = chars.len();
    let is_mark = |i: usize| ucd::mark(chars[i].0);
    let mut v: Vec<Nc> = Vec::with_capacity(n + n / 4);
    let mut all_simple = true;
    let decompose_one = |v: &mut Vec<Nc>, (c, cl): (char, usize), shortest: bool| {
        if shortest && font.has(c) {
            v.push(Nc { c, cl, cc: modified_class(c) });
        } else if decompose_into(font, dec, c, cl, shortest, v, 0) == 0 {
            v.push(Nc { c, cl, cc: modified_class(c) });
        }
    };
    let short = mode == NormMode::Composed;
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
            decompose_one(&mut v, chars[idx], short);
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
            v.extend(chars[idx..end].iter().map(|&(c, cl)| Nc { c, cl, cc: modified_class(c) }));
        } else {
            for k in idx..end {
                decompose_one(&mut v, chars[k], false);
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
            }
            i = end + 1;
        }
        // compose: a mark with the letter before it, when nothing between blocks it
        let mut w = 0usize;
        let mut starter: Option<usize> = None;
        for r in 0..v.len() {
            let cur = v[r];
            if let Some(s) = starter.filter(|_| ucd::mark(cur.c)) {
                if s == w - 1 || v[w - 1].cc < cur.cc {
                    if let Some(k) = (rules.compose)(v[s].c, cur.c).filter(|&k| font.has(k)) {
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

/// What shaping a run needs that depends only on the font, the script, the language, the direction and
/// the features: the shaper, each GSUB stage's lookups and pause, GPOS's lookups. Worked out once and
/// kept with the font (`Font::plan`), as a browser shapes thousands of runs with few such keys.
pub(crate) struct Compiled {
    joining: bool,
    complex: Complex,
    stages: Vec<(Vec<(u16, u32, Feat)>, Pause)>,
    gpos: Vec<u16>,
    gpos_kerns: bool,
    kern_on: bool,
}

fn compile(font: &Font, iso: [u8; 4], rtl: bool, vertical: bool, o: &ShapeOptions) -> Compiled {
    let scripts = script_tags(iso);
    // joining scripts are joined when set horizontally, and (but Arabic) when the font knows the script
    let joining = JOINING_SCRIPTS.contains(&&iso) && !vertical && (iso == *b"Arab" || font_has_script(font, &scripts));
    let gdef = font.table(b"GDEF").unwrap_or(&[]);
    let gsub = font.table(b"GSUB").map(|t| Table::new(t, gdef, false).right_to_left(rtl));
    // Indic scripts take the Indic shaper unless the font was made for no script (DFLT, latn) or for
    // the Universal Shaping Engine (dev3...: not here yet, so shaped as other scripts)
    let chosen = gsub.as_ref().and_then(|g| g.chosen_script(&scripts));
    let complex = if indic::serves(&iso) && !chosen.is_some_and(|t| &t == b"DFLT" || &t == b"latn" || t[3] == b'3') {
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
    let (mut gpos, mut gpos_kerns) = (vec![], false);
    if let Some(t) = font.table(b"GPOS") {
        let g = Table::new(t, gdef, true);
        gpos_kerns = !g.lookups_for(&scripts, o.language, &[(*b"kern", 1)]).is_empty();
        gpos = g.lookups_for(&scripts, o.language, &gfeats).into_iter().map(|l| l.0).collect();
    }
    let kern_on = !vertical && gfeats.iter().rev().find(|f| &f.0 == b"kern").is_some_and(|f| f.1 != 0);
    Compiled { joining, complex, stages, gpos, gpos_kerns, kern_on }
}

/// The shapers that reorder syllables.
pub(crate) enum Complex {
    None,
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
            first.extend([g(b"vert"), g(b"vrt2")]);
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
    plan
}

/// The Myanmar shaper's stages: syllables found after the direction's features; `locl` and `ccmp`;
/// reordering; `rphf`, `pref`, `blwf` and `pstf` each alone within its syllable (ZWJ matched as written);
/// the presentation features with the common ones.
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
