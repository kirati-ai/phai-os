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
//! Offsets are HarfBuzz's: from the pen where the glyph is drawn, y up, in font units; a glyph's
//! advance moves the pen after it. Not done yet (written in HANDOFF): Arabic joining (`init`, `medi`,
//! `fina`, `isol`) and cursive attachment, the Indic and Khmer reordering shapers, Thai fonts without
//! GSUB (Windows' private-use forms), marks placed by their outlines when a font has no GPOS, and
//! variable fonts' instances.

use crate::ot::{Info, Pos, Table};
use crate::{ucd, Font};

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
        v.push(*n);
    }
    v.push(ucd::opentype_script(iso));
    v
}

/// Invisible characters GSUB still matches (HarfBuzz's): ZWNJ and ZWJ, which joining and ligatures
/// read; Mongolian's free variation selectors; tag characters; the combining grapheme joiner.
fn visible_to_gsub(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}' | '\u{180B}'..='\u{180D}' | '\u{180F}' | '\u{E0020}'..='\u{E007F}' | '\u{034F}')
}

/// A combining grapheme joiner that keeps no marks apart (the class before it no more than the one
/// after, or no mark after) is skipped by GSUB like any invisible character.
fn unhide_cgj(chars: &[(char, usize)], buf: &mut [Info]) {
    for i in 1..chars.len().saturating_sub(1) {
        if chars[i].0 == '\u{034F}' {
            let (last, next) = (modified_class(chars[i - 1].0), modified_class(chars[i + 1].0));
            if next == 0 || last <= next {
                buf[i].ign = 3;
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
    let scripts = script_tags(iso);
    // joining scripts are joined when set horizontally, and (but Arabic) when the font knows the script
    let joining = JOINING_SCRIPTS.contains(&&iso) && !vertical && (iso == *b"Arab" || font_has_script(font, &scripts));
    normalize(font, &mut chars, NormMode::Composed, joining);
    // glyphs (4)
    let gdef = font.table(b"GDEF").unwrap_or(&[]);
    let has_classes = crate::u16be(gdef, 4) != 0;
    let forms = if joining { joining_forms(&chars) } else { vec![0; chars.len()] };
    let mut buf: Vec<Info> = chars
        .iter()
        .zip(&forms)
        .map(|(&(c, cl), &mask)| {
            let id = font.glyph(c);
            let class = if has_classes { crate::ot::Gdef(gdef).class(id) } else if ucd::nonspacing_mark(c) { 3 } else { 1 };
            // invisible glyphs skipped over by GPOS's matching, and by GSUB's but ZWJ and ZWNJ
            let ign = if !ucd::default_ignorable(c) { 0 } else if visible_to_gsub(c) { 1 } else { 3 };
            Info { id, cluster: cl, class, mask, ign, ..Default::default() }
        })
        .collect();
    unhide_cgj(&chars, &mut buf);
    let plan = gsub_plan(joining, rtl, vertical, o.features);
    if let Some(t) = font.table(b"GSUB") {
        let gsub = Table::new(t, gdef, false).right_to_left(rtl);
        apply_stages(&gsub, &scripts, o.language, &plan, &mut buf);
    }
    // positions (6)
    let line = font.ascender as i32 - font.descender as i32;
    let mut pos: Vec<Pos> = buf
        .iter()
        .map(|g| if vertical { Pos { y_adv: -font.v_advance(g.id).map(i32::from).unwrap_or(line), ..Default::default() } } else { Pos { x_adv: font.advance(g.id) as i32, ..Default::default() } })
        .collect();
    let on = |t: &[u8; 4]| (*t, 1u32);
    let mut gfeats: Vec<([u8; 4], u32)> = [b"abvm", b"blwm", b"mark", b"mkmk"].map(on).to_vec();
    if vertical {
        gfeats.push(on(b"vkrn"));
    } else {
        gfeats.extend([b"kern", b"dist", b"curs"].map(on));
    }
    gfeats.extend_from_slice(o.features);
    let mut gpos_kerns = false;
    if let Some(t) = font.table(b"GPOS") {
        let gpos = Table::new(t, gdef, true).right_to_left(rtl);
        gpos_kerns = !gpos.lookups_for(&scripts, o.language, &[(*b"kern", 1)]).is_empty();
        for (l, _) in gpos.lookups_for(&scripts, o.language, &gfeats) {
            gpos.position(l, &buf, &mut pos);
        }
    }
    // a font with no kerning in GPOS: its `kern` table, if kerning is on
    let kern_on = !vertical && gfeats.iter().rev().find(|f| &f.0 == b"kern").is_some_and(|f| f.1 != 0);
    if !gpos_kerns && kern_on {
        if let Some(t) = font.table(b"kern") {
            kern_table(t, &buf, &mut pos, &|g: &Info| g.class == 3 || g.ign & 1 != 0);
        }
    }
    // marks without advances (7)
    for (g, p) in buf.iter().zip(pos.iter_mut()) {
        if g.class == 3 && !vertical {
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
        if g.ign & 1 != 0 {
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
fn decompose_into(font: &Font, ab: char, cl: usize, shortest: bool, out: &mut Vec<Nc>, depth: u32) -> usize {
    let Some((a, b)) = ucd::decompose(ab).filter(|_| depth < 8) else { return 0 };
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
    let n = decompose_into(font, a, cl, shortest, out, depth + 1);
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
pub(crate) fn normalize(font: &Font, chars: &mut Vec<(char, usize)>, mode: NormMode, arabic: bool) {
    let n = chars.len();
    let is_mark = |i: usize| ucd::mark(chars[i].0);
    let mut v: Vec<Nc> = Vec::with_capacity(n + n / 4);
    let mut all_simple = true;
    let decompose_one = |v: &mut Vec<Nc>, (c, cl): (char, usize), shortest: bool| {
        if shortest && font.has(c) {
            v.push(Nc { c, cl, cc: modified_class(c) });
        } else if decompose_into(font, c, cl, shortest, v, 0) == 0 {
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
                    if let Some(k) = ucd::compose(v[s].c, cur.c).filter(|&k| font.has(k)) {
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

/// A stage of GSUB features: (tag, value, the forms it applies to: 0 all glyphs).
type Stage = Vec<([u8; 4], u32, u32)>;

/// GSUB's features in the stages HarfBuzz applies them (OpenType's "Shaping and layout" order): `rvrn`
/// alone first; then the run's direction; for joining scripts `ccmp`, `locl`, each joining form in its own
/// stage, `rlig`; then the rest with the caller's. A feature named again stays in its first stage; the
/// caller's value is the one kept.
fn gsub_plan(joining: bool, rtl: bool, vertical: bool, user: &[([u8; 4], u32)]) -> Vec<Stage> {
    let g = |t: &[u8; 4]| (*t, 1u32, 0u32);
    let mut plan: Vec<Stage> = vec![vec![g(b"rvrn")]];
    let mut first = if rtl { vec![g(b"rtla"), g(b"rtlm")] } else { vec![g(b"ltra"), g(b"ltrm")] };
    if joining {
        first.push(g(b"stch"));
        plan.push(first);
        plan.push(vec![g(b"ccmp"), g(b"locl")]);
        for (t, m) in FORM_FEATURES {
            plan.push(vec![(*t, 1, m)]);
        }
        plan.push(vec![g(b"rlig")]);
        plan.push(vec![g(b"calt"), g(b"rclt"), g(b"liga"), g(b"clig"), g(b"mset")]);
    } else {
        first.extend([g(b"ccmp"), g(b"locl"), g(b"rlig")]);
        if vertical {
            first.extend([g(b"vert"), g(b"vrt2")]);
        } else {
            first.extend([g(b"rclt"), g(b"calt"), g(b"clig"), g(b"liga")]);
        }
        plan.push(first);
    }
    for &(t, v) in user {
        match plan.iter_mut().flatten().find(|f| f.0 == t) {
            Some(f) => f.1 = v,
            None => plan.last_mut().unwrap().push((t, v, 0)),
        }
    }
    plan
}

/// Runs each stage's lookups, in the lookup list's order within the stage, each on the glyphs its
/// features' forms allow.
fn apply_stages(gsub: &Table, scripts: &[[u8; 4]], lang: Option<[u8; 4]>, plan: &[Stage], buf: &mut Vec<Info>) {
    for stage in plan {
        // lookup -> (value, forms: 0 all)
        let mut lookups: std::collections::BTreeMap<u16, (u32, u32)> = std::collections::BTreeMap::new();
        for &(tag, value, forms) in stage {
            if value == 0 {
                continue;
            }
            for (l, v) in gsub.lookups_for(scripts, lang, &[(tag, value)]) {
                let e = lookups.entry(l).or_insert((v, forms));
                e.0 = e.0.max(v);
                e.1 = if e.1 == 0 || forms == 0 { 0 } else { e.1 | forms };
            }
        }
        for (l, (v, forms)) in lookups {
            if forms == 0 {
                gsub.substitute_value(l, buf, v, &|_| true);
            } else {
                gsub.substitute_value(l, buf, v, &|g: &Info| g.mask & forms != 0);
            }
        }
    }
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
