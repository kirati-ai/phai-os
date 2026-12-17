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
    normalize(font, &mut chars);
    // glyphs (4)
    let gdef = font.table(b"GDEF").unwrap_or(&[]);
    let has_classes = crate::u16be(gdef, 4) != 0;
    let mut hidden_clusters: Vec<usize> = chars.iter().filter(|c| ucd::default_ignorable(c.0)).map(|c| c.1).collect();
    hidden_clusters.sort_unstable();
    // invisible glyphs skipped over by GSUB's matching (but ZWJ and ZWNJ, which ligatures and joining read)
    // and by GPOS's (all)
    let hide_gsub: Vec<(usize, u16)> = chars.iter().filter(|c| ucd::default_ignorable(c.0) && !matches!(c.0, '\u{200C}' | '\u{200D}')).map(|c| (c.1, font.glyph(c.0))).collect();
    let mut buf: Vec<Info> = chars
        .iter()
        .map(|&(c, cl)| {
            let id = font.glyph(c);
            let class = if has_classes { crate::ot::Gdef(gdef).class(id) } else if ucd::nonspacing_mark(c) { 3 } else { 1 };
            Info { id, cluster: cl, class }
        })
        .collect();
    // the glyph each character had, to know a hidden one still stands alone after GSUB
    let scripts = script_tags(iso);
    let mut feats: Vec<([u8; 4], u32)> = Vec::new();
    let on = |t: &[u8; 4]| (*t, 1u32);
    feats.extend([b"rvrn", b"ccmp", b"locl", b"rlig"].map(on));
    if rtl {
        feats.extend([b"rtla", b"rtlm"].map(on));
    } else {
        feats.extend([b"ltra", b"ltrm"].map(on));
    }
    if vertical {
        feats.extend([b"vert", b"vrt2"].map(on));
    } else {
        feats.extend([b"rclt", b"calt", b"clig", b"liga"].map(on));
    }
    feats.extend_from_slice(o.features);
    if let Some(t) = font.table(b"GSUB") {
        let gsub = Table::new(t, gdef, false).with_hidden(hide_gsub);
        for (l, v) in gsub.lookups_for(&scripts, o.language, &feats) {
            gsub.substitute_value(l, &mut buf, v, &|_| true);
        }
    }
    // positions (6)
    let line = font.ascender as i32 - font.descender as i32;
    let mut pos: Vec<Pos> = buf
        .iter()
        .map(|g| if vertical { Pos { y_adv: -font.v_advance(g.id).map(i32::from).unwrap_or(line), ..Default::default() } } else { Pos { x_adv: font.advance(g.id) as i32, ..Default::default() } })
        .collect();
    let mut gfeats: Vec<([u8; 4], u32)> = [b"abvm", b"blwm", b"mark", b"mkmk"].map(on).to_vec();
    if vertical {
        gfeats.push(on(b"vkrn"));
    } else {
        gfeats.extend([b"kern", b"dist"].map(on));
    }
    gfeats.extend_from_slice(o.features);
    let hide_gpos: Vec<(usize, u16)> = buf.iter().filter(|g| is_hidden(g, &hidden_clusters, text, font)).map(|g| (g.cluster, g.id)).collect();
    let mut gpos_kerns = false;
    if let Some(t) = font.table(b"GPOS") {
        let gpos = Table::new(t, gdef, true).with_hidden(hide_gpos.clone());
        gpos_kerns = !gpos.lookups_for(&scripts, o.language, &[(*b"kern", 1)]).is_empty();
        for (l, _) in gpos.lookups_for(&scripts, o.language, &gfeats) {
            gpos.position(l, &buf, &mut pos);
        }
    }
    // a font with no kerning in GPOS: its `kern` table, if kerning is on
    let kern_on = !vertical && gfeats.iter().rev().find(|f| &f.0 == b"kern").is_some_and(|f| f.1 != 0);
    if !gpos_kerns && kern_on {
        if let Some(t) = font.table(b"kern") {
            kern_table(t, &buf, &mut pos, &|g: &Info| g.class == 3 || hide_gpos.binary_search(&(g.cluster, g.id)).is_ok());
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
        if is_hidden(g, &hidden_clusters, text, font) {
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

/// A glyph that is still an invisible character alone: its cluster is one, and it is the glyph the font's
/// `cmap` gives that character (not taken into a ligature).
fn is_hidden(g: &Info, hidden_clusters: &[usize], text: &str, font: &Font) -> bool {
    hidden_clusters.binary_search(&g.cluster).is_ok() && text.get(g.cluster..).and_then(|t| t.chars().next()).is_some_and(|c| ucd::default_ignorable(c) && font.glyph(c) == g.id)
}

/// Canonical decomposition all the way down (at most 8 steps: Unicode's are 4 at most).
fn full_decompose(c: char, out: &mut Vec<char>, depth: u32) {
    match ucd::decompose(c) {
        Some((a, b)) if depth < 8 => {
            full_decompose(a, out, depth + 1);
            if let Some(b) = b {
                full_decompose(b, out, depth + 1);
            }
        }
        _ => out.push(c),
    }
}

/// HarfBuzz's normalization for fonts (its "composed diacritics" mode, from UAX #15): a character the
/// font cannot draw is decomposed when the font draws all its parts; marks are put in combining-class
/// order (their clusters made one when they move); a mark is composed with its letter when the font
/// draws the composite. Linear: a run of marks is sorted only when out of order, at most 32 at a time.
fn normalize(font: &Font, chars: &mut Vec<(char, usize)>) {
    let mut out: Vec<(char, usize)> = Vec::with_capacity(chars.len());
    let mut parts = Vec::new();
    for &(c, cl) in chars.iter() {
        if font.has(c) || ucd::decompose(c).is_none() {
            out.push((c, cl));
            continue;
        }
        parts.clear();
        full_decompose(c, &mut parts, 0);
        if parts.iter().all(|&p| font.has(p)) {
            out.extend(parts.iter().map(|&p| (p, cl)));
        } else {
            out.push((c, cl));
        }
    }
    let mut i = 0;
    while i < out.len() {
        if ucd::combining_class(out[i].0) == 0 {
            i += 1;
            continue;
        }
        let mut e = i;
        while e < out.len() && e - i < 32 && ucd::combining_class(out[e].0) != 0 {
            e += 1;
        }
        if out[i..e].windows(2).any(|w| ucd::combining_class(w[0].0) > ucd::combining_class(w[1].0)) {
            out[i..e].sort_by_key(|c| ucd::combining_class(c.0));
            let low = out[i..e].iter().map(|c| c.1).min().unwrap_or(0);
            for c in &mut out[i..e] {
                c.1 = low;
            }
        }
        i = e.max(i + 1);
    }
    let mut res: Vec<(char, usize)> = Vec::with_capacity(out.len());
    let mut starter: Option<usize> = None;
    for (c, cl) in out {
        let cc = ucd::combining_class(c);
        if let Some(si) = starter {
            let last = res.len() - 1;
            let unblocked = last == si || ucd::combining_class(res[last].0) < cc;
            if ucd::mark(c) && unblocked {
                if let Some(k) = ucd::compose(res[si].0, c).filter(|&k| font.has(k)) {
                    res[si].0 = k;
                    res[si].1 = res[si].1.min(cl);
                    continue;
                }
            }
        }
        if cc == 0 {
            starter = Some(res.len());
        }
        res.push((c, cl));
    }
    *chars = res;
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
}
