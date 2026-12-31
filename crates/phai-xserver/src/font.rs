//! The core protocol's fonts, which the server draws: old programs name them by X's long names
//! (`-misc-fixed-medium-r-normal--13-...`) or short ones (`fixed`, `9x15`). They are made from the
//! machine's own fonts by phai-font, smooth, and Thai is in every one of them: a string in one
//! request is shaped (vowels and tone marks where they belong). Two small fonts are inside the
//! program for a machine with none.

use crate::draw::{blend, depth_mask, rop, Buf};
use crate::region::{Rect, Region};
use crate::server::*;
use crate::wire::*;
use phai_font::raster::{draw_glyph, Bitmap, GlyphStyle};
use phai_font::shape;
use phai_font::system::{find_face, installed_faces, FaceName};
use phai_font::Font;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

const LATIN: &[u8] = include_bytes!("../../../assets/fonts/IBMPlexSansThai-Latin-Regular.ttf");
const THAI: &[u8] = include_bytes!("../../../assets/fonts/NotoSansThai-Regular.ttf");
/// The largest a font is made.
const LARGEST: i32 = 200;
/// Glyphs kept drawn a font.
const MOST_GLYPHS: usize = 4096;
/// Fonts kept made.
const MOST_FONTS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Enc {
    Unicode,
    Latin1,
    Thai,
    Symbol,
}

/// Adobe's Symbol encoding (Greek and signs, as Unicode's own table of it says), 0x20 to 0x7e and 0xa1 to 0xef; a space where there is none.
const SYMBOL: [&str; 2] = [" !∀#∃%&∋()∗+,−./0123456789:;<=>?≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_‾αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼", "ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂•÷≠≡≈…⏐⎯↵ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓◊⟨®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪"];

impl Enc {
    fn char(self, c: u16) -> char {
        if self == Enc::Symbol {
            let (t, i) = if c < 0xa1 { (SYMBOL[0], c.wrapping_sub(0x20)) } else { (SYMBOL[1], c - 0xa1) };
            return t.chars().nth(i as usize).unwrap_or(' ');
        }
        let u = match self {
            Enc::Thai if (0xa1..=0xfb).contains(&c) => 0x0e01 + c as u32 - 0xa1,
            _ => c as u32,
        };
        char::from_u32(u).unwrap_or('\u{fffd}')
    }
    /// (first and last high byte, first and last low byte) with metrics of their own.
    fn range(self) -> (u8, u8, u8, u8) {
        match self {
            Enc::Unicode => (0, 0x26, 0, 255),
            _ => (0, 0, 32, 255),
        }
    }
    fn name(self) -> &'static str {
        match self {
            Enc::Unicode => "iso10646-1",
            Enc::Latin1 => "iso8859-1",
            Enc::Thai => "iso8859-11",
            Enc::Symbol => "adobe-fontspecific",
        }
    }
}

pub struct XFont {
    pub name: String,
    pub ascent: i32,
    pub descent: i32,
    /// Every character this wide.
    cell: Option<i32>,
    em: f32,
    enc: Enc,
    bold: bool,
    slant: bool,
    faces: Vec<Rc<Font>>,
    /// The font of pointers' shapes, which only cursors are made from.
    pub pointers: bool,
    widths: RefCell<HashMap<u16, i32>>,
    drawn: RefCell<HashMap<(usize, u16), Rc<Bitmap>>>,
    said: RefCell<Said>,
}

/// The Thai letters drawn last on one line of one drawable, each where its pen was, with the marks
/// they have had: a terminal draws a cell's marks one by one after its letter, and a mark's place
/// depends on what is under it.
#[derive(Default)]
struct Said {
    on: u32,
    y: i32,
    letters: BTreeMap<i32, String>,
}

/// Letters remembered of a line, and marks on one letter.
const MOST_SAID: usize = 1024;
const MOST_MARKS: usize = 8;

#[derive(Default)]
pub struct Fonts {
    faces: Option<Vec<FaceName>>,
    files: HashMap<String, Rc<Font>>,
    made: HashMap<String, Rc<XFont>>,
    pub path: Vec<u8>,
}

/// A name's parts: what kind of face, how large.
struct Ask {
    mono: bool,
    serif: bool,
    bold: bool,
    slant: bool,
    px: i32,
    cell: Option<i32>,
    enc: Enc,
}

const SHORT: [(&str, i32, i32); 22] = [
    ("fixed", 6, 13), ("variable", 0, 12), ("5x7", 5, 7), ("5x8", 5, 8), ("6x9", 6, 9), ("6x10", 6, 10), ("6x12", 6, 12), ("6x13", 6, 13), ("6x13bold", 6, 13), ("7x13", 7, 13), ("7x13bold", 7, 13),
    ("7x14", 7, 14), ("7x14bold", 7, 14), ("8x13", 8, 13), ("8x13bold", 8, 13), ("8x16", 8, 16), ("9x15", 9, 15), ("9x15bold", 9, 15), ("9x18", 9, 18), ("10x20", 10, 20), ("12x24", 12, 24), ("nil2", 1, 2),
];

/// A name in small letters matched against a pattern of `*` and `?`.
pub fn matches(pat: &[u8], s: &[u8]) -> bool {
    let (mut p, mut i, mut star) = (0, 0, None);
    while i < s.len() {
        if p < pat.len() && (pat[p] == b'?' || pat[p] == s[i]) && pat[p] != b'*' {
            p += 1;
            i += 1;
        } else if p < pat.len() && pat[p] == b'*' {
            star = Some((p, i));
            p += 1;
        } else if let Some((a, b)) = star {
            p = a + 1;
            i = b + 1;
            star = Some((a, i));
        } else {
            return false;
        }
    }
    pat[p..].iter().all(|c| *c == b'*')
}

/// A name or a pattern understood; None for a font there is not.
fn read(name: &str) -> Option<Ask> {
    let n = name.to_ascii_lowercase();
    if let Some((s, w, h)) = SHORT.iter().find(|s| s.0 == n) {
        return Some(Ask { mono: *w > 0, serif: false, bold: s.ends_with("bold"), slant: false, px: *h, cell: (*w > 0).then_some(*w), enc: Enc::Latin1 });
    }
    if !n.starts_with('-') && !n.starts_with('*') || !n.contains('*') && n.split('-').count() != 15 {
        return None;
    }
    // the long name's fourteen parts; a pattern's `*` may stand for several, so the parts of a
    // short pattern are found by what they look like
    let f: Vec<&str> = n.trim_start_matches('-').split('-').collect();
    let full = n.starts_with('-') && f.len() == 14;
    let at = |i: usize| if full { f[i] } else { "" };
    let any = |v: &[&str]| f.iter().any(|p| v.contains(p));
    let family = if full { f[1].to_string() } else { f.iter().find(|p| FAMILIES.iter().any(|(n, ..)| n == *p)).map_or(String::new(), |p| p.to_string()) };
    let known = FAMILIES.iter().find(|(n, ..)| *n == family);
    if known.is_none() && !family.is_empty() && family != "*" {
        return None;
    }
    let num = |s: &str| s.parse::<i32>().ok().filter(|v| (0..=4000).contains(v));
    let mut px = 0;
    let mut cell = None;
    if full {
        px = num(at(6)).unwrap_or(0);
        if px == 0 {
            // tenths of a point, at the resolution asked
            px = num(at(7)).map_or(0, |p| p * num(at(9)).filter(|d| *d > 0).unwrap_or(96) / 720);
        }
        cell = num(at(11)).filter(|v| *v > 0).map(|v| (v + 5) / 10);
    } else {
        // the first number is the pixels, a larger one after it tenths of a point
        for v in f.iter().filter_map(|s| num(s)).filter(|v| *v > 0) {
            if px == 0 {
                px = if v >= 60 { v * 96 / 720 } else { v };
            }
        }
    }
    let enc = match (at(12), at(13), n.as_str()) {
        ("" | "*" | "adobe", "" | "*" | "fontspecific", _) if family == "symbol" => Enc::Symbol,
        ("iso10646", ..) => Enc::Unicode,
        ("tis620" | "tis620.2529" | "tis620.2533", ..) | ("iso8859", "11", _) => Enc::Thai,
        ("" | "*" | "iso8859", "" | "*" | "1" | "15", s) if s.ends_with("iso10646-1") => Enc::Unicode,
        ("" | "*" | "iso8859", "" | "*" | "1" | "15", s) if s.ends_with("iso8859-11") || s.contains("tis620") => Enc::Thai,
        ("" | "*" | "iso8859", "" | "*" | "1" | "15", _) => Enc::Latin1,
        _ => return None,
    };
    let spacing = at(10);
    let mono = known.map_or(matches!(spacing, "m" | "c"), |k| k.1) || matches!(spacing, "m" | "c");
    Some(Ask { mono, serif: known.is_some_and(|k| k.2), bold: any(&["bold", "demibold", "black"]), slant: any(&["i", "o"]), px: if px == 0 { 13 } else { px }.clamp(2, LARGEST), cell: cell.filter(|_| mono), enc })
}

/// The families told: name, every character as wide, with serifs, its maker.
const FAMILIES: [(&str, bool, bool, &str); 11] = [
    ("fixed", true, false, "misc"),
    ("courier", true, false, "adobe"),
    ("lucidatypewriter", true, false, "b&h"),
    ("terminal", true, false, "dec"),
    ("clean", true, false, "schumacher"),
    ("helvetica", false, false, "adobe"),
    ("lucida", false, false, "b&h"),
    ("times", false, true, "adobe"),
    ("new century schoolbook", false, true, "adobe"),
    ("charter", false, true, "bitstream"),
    ("symbol", false, true, "adobe"),
];

/// Every name ListFonts knows.
fn all_names() -> Vec<String> {
    let mut v: Vec<String> = SHORT.iter().map(|s| s.0.to_string()).collect();
    v.push("cursor".into());
    for (fam, mono, _, maker) in FAMILIES {
        for w in ["medium", "bold"] {
            for s in if fam == "fixed" { &["r"][..] } else { &["r", "o"][..] } {
                for px in [0, 8, 10, 11, 12, 13, 14, 15, 17, 18, 20, 24, 34] {
                    for e in if fam == "symbol" { &[Enc::Symbol][..] } else { &[Enc::Latin1, Enc::Unicode, Enc::Thai][..] } {
                        let wide = if mono { px * 6 } else { 0 };
                        v.push(format!("-{maker}-{fam}-{w}-{s}-normal--{px}-{}-{r}-{r}-{}-{wide}-{}", px * 720 / 96, if mono { "c" } else { "p" }, e.name(), r = if px == 0 { 0 } else { 96 }));
                    }
                }
            }
        }
    }
    v
}

impl Fonts {
    /// Whether the machine's own fonts are looked for (a test does without).
    pub fn without_system(&mut self) {
        self.faces = Some(vec![]);
    }

    fn file(&mut self, key: String, data: impl FnOnce() -> Option<(Vec<u8>, u32)>) -> Option<Rc<Font>> {
        if let Some(f) = self.files.get(&key) {
            return Some(f.clone());
        }
        let (d, i) = data()?;
        let f = Rc::new(Font::parse_index(d, i).ok()?);
        self.files.insert(key, f.clone());
        Some(f)
    }

    fn face(&mut self, names: &[&str], bold: bool, slant: bool) -> Option<Rc<Font>> {
        let faces = self.faces.get_or_insert_with(installed_faces);
        let f = names.iter().find_map(|n| find_face(faces, n, bold, slant)).cloned()?;
        self.file(format!("{}#{}", f.path.display(), f.index), || std::fs::read(&f.path).ok().map(|d| (d, f.index)))
    }

    /// A font by its name or a pattern of one.
    pub fn open(&mut self, name: &str) -> Option<Rc<XFont>> {
        let key = name.to_ascii_lowercase();
        if let Some(f) = self.made.get(&key) {
            return Some(f.clone());
        }
        let pointers = key == "cursor";
        let mut a = read(if pointers { "fixed" } else { &key })?;
        a.px = a.px.clamp(2, LARGEST);
        let list: &[&str] = match (a.mono, a.serif) {
            (true, _) => &["Noto Sans Mono", "DejaVu Sans Mono", "Liberation Mono", "Cousine", "Courier New"],
            (_, true) => &["Liberation Serif", "Tinos", "Noto Serif", "Trirong", "Taviraj"],
            _ => &["Liberation Sans", "Arimo", "Noto Sans", "Sarabun"],
        };
        let mut faces: Vec<Rc<Font>> = self.face(list, a.bold, a.slant).into_iter().collect();
        let own_bold = faces.first().is_some_and(|f| f.weight() >= 600);
        let own_slant = faces.first().is_some_and(|f| f.italic());
        faces.extend(self.file("latin".into(), || Some((LATIN.to_vec(), 0))));
        faces.extend(self.face(&["Noto Sans Thai"], a.bold, false));
        if a.enc == Enc::Symbol {
            for n in ["DejaVu Sans", "Noto Sans Math", "Noto Sans Symbols", "Noto Sans Symbols 2"] {
                faces.extend(self.face(&[n], a.bold, false));
            }
        }
        faces.extend(self.file("thai".into(), || Some((THAI.to_vec(), 0))));
        let first = faces.first()?;
        let up = first.units_per_em as f32;
        let wide = first.advance(first.glyph('0')) as f32 / up;
        // a cell of so many pixels: the letters as large as fit both ways
        let (em, cell, ascent, descent) = if a.mono {
            let cell = a.cell.unwrap_or((a.px as f32 * 0.6).round() as i32).max(1);
            let em = (cell as f32 / wide.max(0.3)).min(a.px as f32 / 1.12);
            let descent = (a.px as f32 * 0.22).round() as i32;
            (em, Some(cell), a.px - descent, descent)
        } else {
            let em = a.px as f32;
            (em, None, (em * 0.95).round() as i32, (em * 0.25).round() as i32)
        };
        let f = Rc::new(XFont {
            name: name.to_string(),
            ascent,
            descent,
            cell,
            em,
            enc: a.enc,
            bold: a.bold && !own_bold,
            slant: a.slant && !own_slant,
            faces,
            pointers,
            widths: RefCell::default(),
            drawn: RefCell::default(),
            said: RefCell::default(),
        });
        if self.made.len() >= MOST_FONTS {
            self.made.retain(|_, f| Rc::strong_count(f) > 1);
        }
        if self.made.len() < 4 * MOST_FONTS {
            self.made.insert(key, f.clone());
        }
        Some(f)
    }
}

impl XFont {
    fn face(&self, c: char) -> usize {
        self.faces.iter().position(|f| f.has(c)).unwrap_or(0)
    }

    fn one(&self, code: u16) -> i32 {
        if let Some(c) = self.cell {
            return c;
        }
        *self.widths.borrow_mut().entry(code).or_insert_with(|| {
            let c = self.enc.char(code);
            if shape::is_thai_mark(c) || c.is_control() {
                return 0;
            }
            let f = &self.faces[self.face(c)];
            (f.advance(f.glyph(c)) as f32 * self.em / f.units_per_em.max(1) as f32).round() as i32
        })
    }

    pub fn width(&self, v: &[u16]) -> i32 {
        v.iter().fold(0i32, |a, c| a.saturating_add(self.one(*c)))
    }

    /// (left, right, width, ascent, descent) of a character's ink and room.
    fn metrics(&self, code: u16) -> [i32; 5] {
        let c = self.enc.char(code);
        let w = self.one(code);
        if self.cell.is_some() {
            return [0, w, w, self.ascent, self.descent];
        }
        let f = &self.faces[self.face(c)];
        let k = self.em / f.units_per_em.max(1) as f32;
        match f.extents(f.glyph(c)) {
            Some((x, y, dx, dy)) if !c.is_control() => {
                // x, y the ink's left and top, dx right, dy down (negative)
                let (l, t, r, b) = (x as f32 * k, y as f32 * k, (x + dx) as f32 * k, (y + dy) as f32 * k);
                [l.floor() as i32, r.ceil() as i32, w, t.ceil() as i32, -(b.floor() as i32)]
            }
            _ => [0, 0, w, 0, 0],
        }
    }

    fn glyph(&self, font: usize, id: u16) -> Rc<Bitmap> {
        let mut m = self.drawn.borrow_mut();
        if let Some(b) = m.get(&(font, id)) {
            return b.clone();
        }
        if m.len() >= MOST_GLYPHS {
            m.clear();
        }
        let mut s = GlyphStyle::new(self.em);
        if self.slant {
            s.matrix[2] = shape::OBLIQUE;
        }
        let mut b = draw_glyph(&self.faces[font], id, &s);
        if self.bold {
            b = shape::embolden(&b, shape::bold_spread(self.em));
        }
        let b = Rc::new(b);
        m.insert((font, id), b.clone());
        b
    }

    /// Each glyph of a string and where its picture's corner goes, the pen beginning at (x, y) of
    /// the drawable `on`.
    fn place(&self, on: u32, v: &[u16], x: i32, y: i32) -> Vec<(Rc<Bitmap>, i32, i32)> {
        if self.pointers {
            return vec![];
        }
        let mut out = Vec::with_capacity(v.len());
        let chars: Vec<char> = v.iter().map(|c| self.enc.char(*c)).collect();
        let mut pens = Vec::with_capacity(v.len());
        let mut pen = x;
        for c in v {
            pens.push(pen);
            pen = pen.saturating_add(self.one(*c));
        }
        // where a glyph sits in its cell
        let centre = |font: usize, id: u16| self.cell.map_or(0.0, |c| (c as f32 - self.faces[font].advance(id) as f32 * self.em / self.faces[font].units_per_em.max(1) as f32) / 2.0);
        let mut put = |font: usize, id: u16, x: f32, y: f32| {
            let b = self.glyph(font, id);
            if b.w > 0 {
                out.push((b.clone(), x.round() as i32 + b.left, y.round() as i32 + b.top));
            }
        };
        if !chars.iter().any(|c| ('\u{0e00}'..='\u{0e7f}').contains(c)) {
            for (c, pen) in chars.iter().zip(&pens) {
                if !c.is_control() && *c != ' ' {
                    let f = self.face(*c);
                    let id = self.faces[f].glyph(*c);
                    put(f, id, *pen as f32 + centre(f, id), y as f32);
                }
            }
            return out;
        }
        let text: String = chars.iter().collect();
        let at: HashMap<usize, usize> = text.char_indices().enumerate().map(|(i, (b, _))| (b, i)).collect();
        let fonts: Vec<&Font> = self.faces.iter().map(|f| &**f).collect();
        let (glyphs, _) = shape::layout(&fonts, &text, self.em);
        let mut said = self.said.borrow_mut();
        if (said.on, said.y) != (on, y) || said.letters.len() > MOST_SAID {
            *said = Said { on, y, letters: BTreeMap::new() };
        }
        // the last letter: where it was drawn, where the shaper had it, and where its pen was
        let mut base: Option<(f32, f32, i32)> = None;
        let mut am = None;
        for g in glyphs {
            let Some(&i) = at.get(&g.cluster) else { continue };
            let c = chars[i];
            // SARA AM is two glyphs, its circle over the letter before it
            let mark = shape::is_thai_mark(c) || c == '\u{0e33}' && am.replace(i) != Some(i);
            if !mark {
                let px = pens[i] as f32 + if c == '\u{0e33}' { 0.0 } else { centre(g.font, g.id) };
                base = Some((px, g.x, pens[i]));
                if c != '\u{0e33}' {
                    said.letters.insert(pens[i], c.to_string());
                }
                if !c.is_control() && c != ' ' {
                    put(g.font, g.id, px, y as f32 - g.y);
                }
                continue;
            }
            // SARA AM's circle counts as a mark of the letter's: a tone goes over it
            let own = if c == '\u{0e33}' { '\u{0e4d}' } else { c };
            if let Some((drawn, had, pen)) = base {
                if let Some(t) = said.letters.get_mut(&pen).filter(|t| t.chars().count() <= MOST_MARKS) {
                    t.push(own);
                }
                put(g.font, g.id, drawn + g.x - had, y as f32 - g.y);
                continue;
            }
            // a mark alone. Over a letter drawn before, where the two shaped as one have it
            if let Some(t) = said.letters.get_mut(&pens[i]).filter(|t| t.chars().count() <= MOST_MARKS) {
                let from = t.len();
                t.push(own);
                let (whole, _) = shape::layout(&fonts, t, self.em);
                if let (Some(first), Some(last)) = (whole.first(), whole.iter().rfind(|g| g.cluster >= from)) {
                    let drawn = pens[i] as f32 + centre(first.font, first.id);
                    put(last.font, last.id, drawn + last.x - first.x, y as f32 - last.y);
                    continue;
                }
            }
            // over nothing known: its ink ends where the letter's room does
            let font = self.face(own);
            let id = self.faces[font].glyph(own);
            let b = self.glyph(font, id);
            put(font, id, (pens[i] + self.cell.unwrap_or(0) - b.left - b.w as i32) as f32, y as f32);
        }
        out
    }

    /// A string drawn; the box of what was.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, on: u32, d: &mut Buf, clip: &Region, v: &[u16], x: i32, y: i32, fg: u32, func: u8, planes: u32) -> Rect {
        let mut all = Rect::default();
        let planes = planes & depth_mask(d.depth);
        let smooth = func == 3 && d.depth >= 24 && planes == depth_mask(d.depth);
        let fg = fg & depth_mask(d.depth);
        for (b, gx, gy) in self.place(on, v, x, y) {
            let r = Rect::new(gx, gy, b.w as i32, b.h as i32);
            let seen = r.and(&d.rect());
            if seen.empty() {
                continue;
            }
            all = all.or(&r);
            for c in clip.near(seen.y0, seen.y1) {
                let i = c.and(&seen);
                if i.empty() {
                    continue;
                }
                for py in i.y0..i.y1 {
                    let o = (py - gy) as usize * b.w;
                    let s = &b.cov[o + (i.x0 - gx) as usize..o + (i.x1 - gx) as usize];
                    for (q, cov) in d.row_mut(py, i.x0, i.x1).iter_mut().zip(s) {
                        if smooth {
                            if *cov > 0 {
                                *q = blend(*q, fg, *cov as u32);
                            }
                        } else if *cov >= 112 {
                            *q = (*q & !planes) | (rop(func, fg, *q) & planes);
                        }
                    }
                }
            }
        }
        all
    }

    /// A string's pixels as rectangles (for a tiled or stippled ink, and cursors).
    pub fn rects(&self, on: u32, v: &[u16], x: i32, y: i32) -> Vec<Rect> {
        let mut out = vec![];
        for (b, gx, gy) in self.place(on, v, x, y) {
            for (j, row) in b.cov.chunks_exact(b.w.max(1)).enumerate() {
                for (i, c) in row.iter().enumerate() {
                    if *c >= 112 {
                        out.push(Rect::new(gx + i as i32, gy + j as i32, 1, 1));
                    }
                }
            }
        }
        out
    }

    /// The part QueryFont and ListFontsWithInfo share, up to the number of properties; `infos`: how
    /// many characters' metrics follow.
    fn info(&self, font_atom: u32, name: u32, infos: Option<&[[i32; 5]]>) -> Wr {
        let put = |w: Wr, m: &[i32; 5]| w.i16(m[0]).i16(m[1]).i16(m[2]).i16(m[3]).i16(m[4]).u16(0);
        let (r0, r1, c0, c1) = match self.cell {
            Some(_) if self.enc == Enc::Unicode => (0, 255, 0, 255),
            _ => self.enc.range(),
        };
        let one = [self.metrics('M' as u16)];
        let some = infos.filter(|v| !v.is_empty()).unwrap_or(&one);
        let min = some.iter().fold(some[0], |a, m| std::array::from_fn(|i| a[i].min(m[i])));
        let max = some.iter().fold(some[0], |a, m| std::array::from_fn(|i| a[i].max(m[i])));
        let w = put(put(Wr::default(), &min).u32(0), &max).u32(0);
        w.u16(c0 as u16).u16(c1 as u16).u16(32).u16(1).u8(0).u8(r0).u8(r1).u8(1).i16(self.ascent).i16(self.descent).u32(infos.map_or(0, |v| v.len() as u32)).u32(font_atom).u32(name)
    }

    fn infos(&self) -> Vec<[i32; 5]> {
        if self.cell.is_some() {
            return vec![];
        }
        let (r0, r1, c0, c1) = self.enc.range();
        (r0..=r1).flat_map(|r| (c0..=c1).map(move |c| (r as u16) << 8 | c as u16)).map(|c| self.metrics(c)).collect()
    }
}

impl Server {
    pub fn fonts_core(&mut self, c: usize, op: u8, data: u8, mut r: Rd) -> R {
        match op {
            45 => {
                let id = self.new_id(c, r.u32()?)?;
                let n = r.u16()? as usize;
                r.skip(2)?;
                let name = String::from_utf8_lossy(r.padded(n)?).into_owned();
                r.end()?;
                let Some(f) = self.fonts.open(&name) else { return bad(NAME, id) };
                self.add(id, Res::Font(f));
            }
            46 => {
                let id = r.u32()?;
                if !matches!(self.res.get(&id), Some(Res::Font(_))) {
                    return bad(FONT, id);
                }
                self.free(id);
            }
            47 | 48 => {
                let id = r.u32()?;
                let f = match self.res.get(&id) {
                    Some(Res::Font(f)) => f.clone(),
                    // a context's font may be asked by the context
                    Some(Res::Gc(g)) => match g.font.clone().or_else(|| self.fonts.open("fixed")) {
                        Some(f) => f,
                        None => return bad(FONT, id),
                    },
                    _ => return bad(FONT, id),
                };
                if op == 47 {
                    let v = f.infos();
                    let (a, b) = (self.atom(b"FONT"), self.atom(f.name.as_bytes()));
                    let mut w = f.info(a, b, Some(&v));
                    for m in &v {
                        w = w.i16(m[0]).i16(m[1]).i16(m[2]).i16(m[3]).i16(m[4]).u16(0);
                    }
                    self.reply(c, 0, w);
                    return Ok(());
                }
                let mut v: Vec<u16> = r.rest().chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                if data != 0 {
                    v.pop();
                }
                let (mut pen, mut m) = (0i32, [i32::MAX, 0, 0, 0, 0]);
                for k in &v {
                    let q = f.metrics(*k);
                    m = [m[0].min(pen.saturating_add(q[0])), m[1].max(pen.saturating_add(q[1])), 0, m[3].max(q[3]), m[4].max(q[4])];
                    pen = pen.saturating_add(q[2]);
                }
                if v.is_empty() {
                    m[0] = 0;
                }
                let w = Wr::default().i16(f.ascent).i16(f.descent).i16(m[3]).i16(m[4]).u32(pen as u32).u32(m[0] as u32).u32(m[1] as u32);
                self.reply(c, 0, w);
            }
            49 | 50 => {
                let most = r.u16()? as usize;
                let n = r.u16()? as usize;
                let pat = r.padded(n)?.to_ascii_lowercase();
                r.end()?;
                let mut v: Vec<String> = all_names().into_iter().filter(|s| matches(&pat, s.as_bytes())).take(most.min(4096)).collect();
                if v.is_empty() && most > 0 {
                    // a name of any size is there though it is not in the list
                    let p = String::from_utf8_lossy(&pat).into_owned();
                    if !p.contains(['*', '?']) && self.fonts.open(&p).is_some() {
                        v.push(p);
                    }
                }
                if op == 49 {
                    let w = v.iter().fold(Wr::default().u16(v.len() as u16).zeros(22), |w, s| w.u8(s.len() as u8).bytes(s.as_bytes()));
                    self.reply(c, 0, w);
                    return Ok(());
                }
                v.truncate(256);
                for (i, s) in v.iter().enumerate() {
                    let Some(f) = self.fonts.open(s) else { continue };
                    let (a, b) = (self.atom(b"FONT"), self.atom(s.as_bytes()));
                    let mut w = f.info(a, b, None);
                    // here the count of metrics is how many replies may follow
                    let at = w.0.len() - 12;
                    w.0[at..at + 4].copy_from_slice(&((v.len() - i - 1) as u32).to_le_bytes());
                    self.reply(c, s.len() as u8, w.bytes(s.as_bytes()));
                }
                self.reply(c, 0, Wr::default().zeros(52));
            }
            51 => {
                r.u16()?;
                r.skip(2)?;
                self.fonts.path = r.rest().to_vec();
            }
            _ => self.reply(c, 0, Wr::default().u16(0)),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        // Symbol: xcalc's root and pi
        let a = read("-adobe-symbol-*-*-*-*-*-120-*-*-*-*-*-*").unwrap();
        assert_eq!((a.enc.char(0xd6), a.enc.char(b'p' as u16), a.enc.char(0xef), a.enc.char(0xa0), a.enc.char(5)), ('√', 'π', '⎪', ' ', ' '));
        assert!(!matches(b"-*-fixed-*-10646-1", b"-misc-fixed-medium-r-normal--13-120-75-75-c-70-iso10646-1"));
        assert!(matches(b"*fixed*iso10646-1", b"-misc-fixed-medium-r-normal--13-120-75-75-c-70-iso10646-1"));
        assert!(matches(b"a?c*", b"abc") && !matches(b"a?c", b"abcd") && matches(b"*", b""));
        let a = read("-misc-fixed-bold-r-normal--13-120-75-75-c-70-iso10646-1").unwrap();
        assert!(a.mono && a.bold && !a.slant && a.px == 13 && a.cell == Some(7) && a.enc == Enc::Unicode);
        let a = read("-adobe-helvetica-medium-r-normal--*-120-*-*-*-*-iso8859-1").unwrap();
        assert!(!a.mono && a.px == 16);
        assert!(read("-*-helvetica-*-r-*-*-14-*-*-*-*-*-*-*").is_some_and(|a| a.px == 14));
        assert!(read("*-times-*-14-*").is_some_and(|a| a.px == 14 && a.serif));
        assert!(read("no-such-font").is_none() && read("-a-b-c").is_none());
        assert!(all_names().iter().all(|n| n == "cursor" || read(n).is_some()));
    }

    #[test]
    fn thai_marks_have_their_places() {
        let mut fonts = Fonts::default();
        fonts.without_system();
        let f = fonts.open("-misc-fixed-medium-r-normal--20-0-0-0-c-100-iso10646-1").unwrap();
        // "ที่": the letter, then both marks over the same letter, the tone above the vowel
        let v: Vec<u16> = "ที่".encode_utf16().collect();
        let g = f.place(0, &v, 0, 30);
        assert_eq!(g.len(), 3);
        assert_eq!(f.width(&v), 30, "a terminal's cells");
        let (letter, vowel, tone) = (&g[0], &g[1], &g[2]);
        assert!(vowel.1 >= letter.1 - 3 && vowel.1 < 12 && tone.1 < 12, "over the letter: {} {} {}", letter.1, vowel.1, tone.1);
        assert!(tone.2 + tone.0.h as i32 <= vowel.2 + vowel.0.h as i32 - 2, "the tone is higher");
        // a terminal draws the letters of a line, then each cell's marks one by one: the same places
        let places = |g: &[(Rc<Bitmap>, i32, i32)]| g.iter().map(|g| (g.1, g.2)).collect::<Vec<_>>();
        for (line, marks, whole) in [("ทบ", &[(0, 'ี'), (0, '่')][..], "ที่"), ("ปบ", &[(0, 'ู'), (0, '้')], "ปู้"), ("นำ", &[(0, '้')], "น้ำ")] {
            let u = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
            let mut got = places(&f.place(7, &u(line), 40, 30)[..if line.contains('ำ') { 3 } else { 1 }]);
            for (i, m) in marks {
                got.extend(places(&f.place(7, &[*m as u16], 40 + i * 10, 30)));
            }
            // SARA AM is drawn in its own cell, so only the letter's own things are the same
            let want = places(&f.place(8, &u(whole), 40, 30));
            if line.contains('ำ') {
                assert!(got[3].1 < got[1].1, "the tone over the circle: {got:?}");
            } else {
                assert_eq!(got, want, "{whole}");
            }
        }
        // a mark alone is drawn inside its own cell, to the left of the pen after it
        let m = f.place(9, &['\u{0e35}' as u16], 0, 30);
        assert!(m[0].1 >= -4 && m[0].1 + m[0].0.w as i32 <= 14, "{}", m[0].1);
        let p = fonts.open("-adobe-helvetica-medium-r-normal--20-*-*-*-p-*-iso8859-11").unwrap();
        assert_eq!(p.width(&[0xb7, 0xd5, 0xe8]), p.width(&[0xb7]), "marks take no room");
        assert_eq!(p.place(0, &[0xb7, 0xd5, 0xe8], 0, 30).len(), 3);
    }
}
