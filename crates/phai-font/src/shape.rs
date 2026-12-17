//! Text to placed glyphs, Thai first (Microsoft, "Developing OpenType Fonts for Thai Script";
//! Unicode 15 chapter 16.4): SARA AM split into NIKHAHIT and SARA AA with NIKHAHIT moved before the
//! tone marks, the font's GSUB (`ccmp`, `locl`, `rlig`, `liga`, `clig`, `calt`) and GPOS (`kern`,
//! `mark`, `mkmk`, `abvm`, `blwm`, `dist`) for script `thai`; a font for each run from a list
//! (fallback); where the caret may stop (never inside a letter with its vowels and tone marks);
//! and where a line may break between Thai words (a dictionary, longest match with fewest unknown
//! letters).

use crate::ot::{Info, Pos, Table};
use crate::raster::{rasterize, Bitmap};
use crate::{Cmd, Font};
use std::collections::HashMap;

/// Thai marks that sit above or below a letter (no width of their own).
pub fn is_thai_mark(c: char) -> bool {
    matches!(c as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)
}

fn above_mark(c: char) -> bool {
    matches!(c as u32, 0x0E31 | 0x0E34..=0x0E37 | 0x0E47..=0x0E4E)
}

/// A glyph placed: which font, which glyph, where (pixels; x right, y up from the baseline), and
/// the byte offset of the text it came from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub font: usize,
    pub id: u16,
    pub x: f32,
    pub y: f32,
    pub cluster: usize,
}

const GSUB_FEATURES: [&[u8; 4]; 6] = [b"ccmp", b"locl", b"rlig", b"liga", b"clig", b"calt"];
const GPOS_FEATURES: [&[u8; 4]; 6] = [b"kern", b"mark", b"mkmk", b"abvm", b"blwm", b"dist"];

/// Shapes one run in one font: glyphs with positions in font units.
pub fn shape_run(font: &Font, text: &str, base: usize) -> Vec<(Info, Pos)> {
    // characters, SARA AM split and NIKHAHIT moved before the above marks
    let mut chars: Vec<(char, usize)> = Vec::new();
    for (i, c) in text.char_indices() {
        if c == '\u{0E33}' {
            let mut at = chars.len();
            while at > 0 && above_mark(chars[at - 1].0) {
                at -= 1;
            }
            chars.insert(at, ('\u{0E4D}', base + i));
            chars.push(('\u{0E32}', base + i));
        } else {
            chars.push((c, base + i));
        }
    }
    let gdef = font.table(b"GDEF").unwrap_or(&[]);
    let class = |g: u16| crate::ot::Gdef(gdef).class(g);
    let mut buf: Vec<Info> = chars
        .iter()
        .map(|&(c, cl)| {
            let id = font.glyph(c);
            // no GDEF: a Thai mark is still a mark
            let k = class(id);
            Info { id, cluster: cl, class: if k == 0 && is_thai_mark(c) { 3 } else { k }, ..Default::default() }
        })
        .collect();
    let script = if text.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c)) { b"thai" } else { b"latn" };
    if let Some(t) = font.table(b"GSUB") {
        let gsub = Table::new(t, gdef, false).with_coords(font.coords());
        for l in gsub.lookups(script, &GSUB_FEATURES) {
            gsub.substitute(l, &mut buf);
        }
    }
    let mut pos: Vec<Pos> = buf.iter().map(|g| Pos { x_adv: if g.class == 3 { 0 } else { font.varied_advance(g.id) }, ..Default::default() }).collect();
    if let Some(t) = font.table(b"GPOS") {
        let gpos = Table::new(t, gdef, true).with_coords(font.coords());
        for l in gpos.lookups(script, &GPOS_FEATURES) {
            gpos.position(l, &buf, &mut pos);
        }
    }
    buf.into_iter().zip(pos).collect()
}

/// Lays out a line: each character in the first font that has it (marks stay with their letter's
/// font), at `px` pixels per em. The glyphs and the line's width.
pub fn layout(fonts: &[&Font], text: &str, px: f32) -> (Vec<Placed>, f32) {
    let mut runs: Vec<(usize, usize, usize)> = Vec::new(); // font, start, end (bytes)
    for (i, c) in text.char_indices() {
        let f = if is_thai_mark(c) || c == '\u{0E33}' {
            runs.last().map(|r| r.0).unwrap_or(0)
        } else {
            fonts.iter().position(|f| f.has(c)).unwrap_or(0)
        };
        match runs.last_mut() {
            Some(r) if r.0 == f => r.2 = i + c.len_utf8(),
            _ => runs.push((f, i, i + c.len_utf8())),
        }
    }
    let mut out = Vec::new();
    let mut pen = 0.0f32;
    for (fi, s, e) in runs {
        let Some(font) = fonts.get(fi) else { continue };
        let k = px / font.units_per_em as f32;
        let shaped = shape_run(font, &text[s..e], s);
        let mut origin: Vec<(f32, f32)> = Vec::with_capacity(shaped.len());
        let mut x = 0.0f32;
        for (g, p) in &shaped {
            let (ox, oy) = match p.attach {
                Some((j, dx, dy)) if j < origin.len() => (origin[j].0 + dx as f32 + p.x_off as f32, origin[j].1 + dy as f32 + p.y_off as f32),
                _ => (x + p.x_off as f32, p.y_off as f32),
            };
            origin.push((ox, oy));
            out.push(Placed { font: fi, id: g.id, x: pen + ox * k, y: oy * k, cluster: g.cluster });
            x += p.x_adv as f32;
        }
        pen += x * k;
    }
    (out, pen)
}

/// Byte offsets where a caret may stand: never between a letter and its marks.
pub fn caret_stops(text: &str) -> Vec<usize> {
    let mut v = vec![0];
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        let next_mark = text[end..].chars().next().is_some_and(is_thai_mark);
        if !next_mark {
            v.push(end);
        }
    }
    v.dedup();
    v
}

/// The dictionary for line breaks (one word a line), and words a program adds.
///
/// The default is Phai's own list (`words.txt`, about 980 words) with ICU's Thai dictionary (`thaidict.txt`,
/// 26,390 words, Unicode License V3: `thaidict-LICENSE.txt`), read once and shared: a `Words::default()` costs a
/// pointer, however often a program asks for one.
#[derive(Clone)]
pub struct Words {
    set: std::sync::Arc<std::collections::HashSet<String>>,
    longest: usize,
}

impl Default for Words {
    fn default() -> Self {
        static SHARED: std::sync::OnceLock<Words> = std::sync::OnceLock::new();
        SHARED.get_or_init(|| Words::from_list(&[include_str!("words.txt"), include_str!("thaidict.txt")].join("\n"))).clone()
    }
}

fn thai(c: char) -> bool {
    ('\u{0E01}'..='\u{0E5B}').contains(&c)
}

/// Letters a word cannot start with: marks, following vowels, and the repeat sign.
fn no_start(c: char) -> bool {
    is_thai_mark(c) || matches!(c, '\u{0E30}' | '\u{0E32}' | '\u{0E33}' | '\u{0E45}' | '\u{0E46}' | '\u{0E2F}')
}

/// A word cannot end with a leading vowel.
fn no_end(c: char) -> bool {
    matches!(c, '\u{0E40}'..='\u{0E44}')
}

impl Words {
    pub fn from_list(list: &str) -> Words {
        let mut set = std::collections::HashSet::new();
        let mut longest = 0;
        // a byte-order mark at a list's start is not a letter; lines with `#` are notes
        for w in list.lines().map(|l| l.trim_start_matches('\u{FEFF}').trim()).filter(|w| !w.is_empty() && !w.starts_with('#')) {
            longest = longest.max(w.chars().count());
            set.insert(w.to_string());
        }
        Words { set: std::sync::Arc::new(set), longest }
    }

    /// Byte offsets inside `text` where a line may break (between words; after spaces).
    pub fn breaks(&self, text: &str) -> Vec<usize> {
        let mut out = Vec::new();
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut i = 0;
        while i < chars.len() {
            if thai(chars[i].1) {
                let mut j = i;
                while j < chars.len() && thai(chars[j].1) {
                    j += 1;
                }
                for b in self.thai_breaks(&chars[i..j]) {
                    out.push(chars[i + b].0);
                }
                if j < chars.len() {
                    out.push(chars[j].0);
                }
                i = j;
            } else {
                if chars[i].1 == ' ' && i + 1 < chars.len() {
                    out.push(chars[i + 1].0);
                }
                i += 1;
            }
        }
        out.retain(|&b| b > 0 && b < text.len());
        out.dedup();
        out
    }

    /// Break points (char indices, inside the run) of one run of Thai letters.
    fn thai_breaks(&self, run: &[(usize, char)]) -> Vec<usize> {
        let n = run.len();
        let s: Vec<char> = run.iter().map(|c| c.1).collect();
        let ok_cut = |k: usize| k == 0 || k == n || (!no_start(s[k]) && !no_end(s[k - 1]));
        // best[k] = (unknown letters, words, came from, known word?)
        let mut best: Vec<Option<(usize, usize, usize, bool)>> = vec![None; n + 1];
        best[0] = Some((0, 0, 0, true));
        for k in 0..n {
            let Some((u, w, _, _)) = best[k] else { continue };
            let mut better = |to: usize, cand: (usize, usize, usize, bool)| {
                if best[to].is_none_or(|b| (cand.0, cand.1) < (b.0, b.1)) {
                    best[to] = Some(cand);
                }
            };
            let mut word = String::new();
            for (e, &ch) in s.iter().enumerate().skip(k).take(self.longest) {
                word.push(ch);
                if self.set.contains(&word) && ok_cut(e + 1) {
                    better(e + 1, (u, w + 1, k, true));
                }
            }
            // one unknown letter (with its marks), joined to the next
            let mut e = k + 1;
            while e < n && !ok_cut(e) {
                e += 1;
            }
            better(e, (u + (e - k), w + 1, k, false));
        }
        let mut cuts = Vec::new();
        let mut k = n;
        let mut prev_known = true;
        while k > 0 {
            let Some((_, _, from, known)) = best[k] else { break };
            // unknown pieces side by side stay one piece
            if k < n && (known || prev_known) {
                cuts.push(k);
            }
            prev_known = known;
            k = from;
        }
        cuts.reverse();
        cuts
    }
}

/// Glyphs drawn once and kept, by font, glyph, size and made-up style.
#[derive(Default)]
pub struct Cache {
    map: HashMap<(usize, u16, u32, u8, u8), Bitmap>,
}

/// How far a made-up italic leans: x moves right by this much for each unit up (tan 12 degrees,
/// about the slant of the italic faces Windows ships).
pub const OBLIQUE: f32 = 0.2126;

/// An outline leaned right as a made-up italic ([`OBLIQUE`]), for a family with no italic face.
pub fn oblique(cmds: &[Cmd]) -> Vec<Cmd> {
    let k = OBLIQUE;
    cmds.iter()
        .map(|c| match *c {
            Cmd::Move(x, y) => Cmd::Move(x + k * y, y),
            Cmd::Line(x, y) => Cmd::Line(x + k * y, y),
            Cmd::Quad(a, b, x, y) => Cmd::Quad(a + k * b, b, x + k * y, y),
            Cmd::Close => Cmd::Close,
        })
        .collect()
}

/// A glyph's coverage made heavier as a made-up bold, for a family with no bold face: each row
/// spread right by `by` pixels (the stems thicken, the letters keep their places). `by` is kept
/// between 0 and 8.
pub fn embolden(b: &Bitmap, by: f32) -> Bitmap {
    let by = by.clamp(0.0, 8.0);
    if by <= 0.0 || b.w == 0 {
        return b.clone();
    }
    let whole = by.floor() as usize;
    let part = by - whole as f32;
    let w = b.w + whole + 1;
    let mut cov = vec![0u8; w * b.h];
    for r in 0..b.h {
        for x in 0..w {
            let at = |c: isize| -> f32 { if c >= 0 && (c as usize) < b.w { b.cov[r * b.w + c as usize] as f32 } else { 0.0 } };
            let mut m: f32 = 0.0;
            for k in 0..=whole {
                m = m.max(at(x as isize - k as isize));
            }
            m = m.max(at(x as isize - whole as isize - 1) * part);
            cov[r * w + x] = m.round().min(255.0) as u8;
        }
    }
    Bitmap { left: b.left, top: b.top, w, h: b.h, cov }
}

/// How much a made-up bold spreads a glyph at `px` pixels per em (a twenty-fourth of the em, at
/// least half a pixel).
pub fn bold_spread(px: f32) -> f32 {
    (px / 24.0).max(0.5)
}

impl Cache {
    /// The coverage of a placed glyph at `px`, a quarter-pixel step for its x.
    pub fn glyph(&mut self, fonts: &[&Font], g: &Placed, px: f32) -> (&Bitmap, i32) {
        self.glyph_styled(fonts, g, px, false, false)
    }

    /// The same, leaned (`slant`: a made-up italic) or made heavier (`bold`: a made-up bold) when
    /// the face itself is not.
    pub fn glyph_styled(&mut self, fonts: &[&Font], g: &Placed, px: f32, slant: bool, bold: bool) -> (&Bitmap, i32) {
        let xi = g.x.floor();
        let frac = ((g.x - xi) * 4.0).round() as u8 % 4;
        let key = (g.font, g.id, px.to_bits(), frac, u8::from(slant) | u8::from(bold) << 1);
        if self.map.len() > 20_000 {
            // a long session drawing many sizes: let the glyphs go and draw them again when asked
            self.map.clear();
        }
        let b = self.map.entry(key).or_insert_with(|| {
            let f = fonts[g.font.min(fonts.len() - 1)];
            let outline = f.outline(g.id);
            let outline = if slant { oblique(&outline) } else { outline };
            let b = rasterize(&outline, px / f.units_per_em as f32, frac as f32 / 4.0);
            if bold {
                embolden(&b, bold_spread(px))
            } else {
                b
            }
        });
        (b, xi as i32)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// Draws `text` with its baseline at (`x`, `y`) by calling `put(x, y, coverage)` for every pixel a
/// glyph touches. The width drawn.
pub fn draw(fonts: &[&Font], cache: &mut Cache, text: &str, px: f32, x: i32, y: i32, mut put: impl FnMut(i32, i32, u8)) -> f32 {
    let (glyphs, w) = layout(fonts, text, px);
    for g in &glyphs {
        let gy = g.y.round() as i32;
        let (b, xi) = cache.glyph(fonts, g, px);
        for r in 0..b.h {
            for c in 0..b.w {
                let v = b.cov[r * b.w + c];
                if v != 0 {
                    put(x + xi + b.left + c as i32, y - gy + b.top + r as i32, v);
                }
            }
        }
    }
    w
}
