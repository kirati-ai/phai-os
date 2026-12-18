//! Fonts as Phai reads them (desktop/docs/plan.md stage 4), from the OpenType specification
//! (ISO/IEC 14496-22, Microsoft's OpenType 1.9): the table directory, `head`, `hhea`, `maxp`,
//! `hmtx`, `cmap` (formats 4 and 12), `loca` and `glyf` (simple and composite glyphs, quadratic
//! curves), `GDEF`, and the layout tables `GSUB` and `GPOS` (ot.rs) that put Thai vowels and tone
//! marks in their places (shape.rs). Glyphs are drawn to coverage maps (raster.rs). A malformed
//! font never panics: reads past the end give zero.
//!
//! For any text, as a browser engine needs it: Unicode's properties (ucd.rs), where lines may break
//! (linebreak.rs, UAX #14 with Thai by its dictionary), grapheme clusters (grapheme.rs, UAX #29), and
//! shaping in HarfBuzz's form for any script, direction and features (shaper.rs).

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6)
#![forbid(unsafe_code)]

pub mod ot;
pub mod raster;
pub mod shape;
pub mod private;
pub mod substitute;
pub mod system;
pub mod install;
pub mod ucd;
pub mod linebreak;
pub mod grapheme;
pub mod shaper;
pub(crate) mod syllable;
mod fallback;
mod morx;
mod thai;
pub(crate) mod indic;
pub(crate) mod khmer;
pub(crate) mod myanmar;
mod indic_table;
mod hangul;
mod use_shaper;
mod use_table;
mod var;
mod gvar;
mod cff;
pub mod hint;


pub(crate) fn u16be(d: &[u8], o: usize) -> u16 {
    d.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]])).unwrap_or(0)
}
pub(crate) fn i16be(d: &[u8], o: usize) -> i16 {
    u16be(d, o) as i16
}
pub(crate) fn u32be(d: &[u8], o: usize) -> u32 {
    d.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
}
/// `VORG`'s vertical origin for glyph `g`: its own record (sorted by glyph, found by halves), else the
/// table's default. Records past the table's end are not read.
pub(crate) fn vorg_y(v: &[u8], g: u16) -> i32 {
    let n = (u16be(v, 6) as usize).min(v.len().saturating_sub(8) / 4);
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let id = u16be(v, 8 + mid * 4);
        if id == g {
            return i16be(v, 10 + mid * 4) as i32;
        }
        if id < g {
            lo = mid + 1
        } else {
            hi = mid
        }
    }
    i16be(v, 4) as i32
}

/// The part of `d` from `o` on (empty when past the end).
pub(crate) fn from(d: &[u8], o: usize) -> &[u8] {
    d.get(o..).unwrap_or(&[])
}

/// One step of a glyph's outline, in font units (y up).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cmd {
    Move(f32, f32),
    Line(f32, f32),
    /// A quadratic curve: control point, end point.
    Quad(f32, f32, f32, f32),
    /// A cubic curve (CFF and CFF2 outlines): first control point, second, end point.
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

impl Cmd {
    /// The command with every point (x, y) given to `f`.
    pub fn map(self, mut f: impl FnMut(f32, f32) -> (f32, f32)) -> Cmd {
        match self {
            Cmd::Move(x, y) => {
                let (x, y) = f(x, y);
                Cmd::Move(x, y)
            }
            Cmd::Line(x, y) => {
                let (x, y) = f(x, y);
                Cmd::Line(x, y)
            }
            Cmd::Quad(a, b, x, y) => {
                let ((a, b), (x, y)) = (f(a, b), f(x, y));
                Cmd::Quad(a, b, x, y)
            }
            Cmd::Cubic(a, b, c, d, x, y) => {
                let ((a, b), (c, d), (x, y)) = (f(a, b), f(c, d), f(x, y));
                Cmd::Cubic(a, b, c, d, x, y)
            }
            Cmd::Close => Cmd::Close,
        }
    }

    /// The end point (None for Close).
    pub fn end(&self) -> Option<(f32, f32)> {
        match *self {
            Cmd::Move(x, y) | Cmd::Line(x, y) | Cmd::Quad(_, _, x, y) | Cmd::Cubic(_, _, _, _, x, y) => Some((x, y)),
            Cmd::Close => None,
        }
    }
}

/// A line's room in a font, in fractions of the em ([`Font::line_metrics`]): above the baseline,
/// below it, and the extra space a line takes besides (Windows' external leading).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LineMetrics {
    pub ascent: f32,
    pub descent: f32,
    pub gap: f32,
}

impl LineMetrics {
    /// A line of single spacing, in fractions of the em.
    pub fn height(&self) -> f32 {
        self.ascent + self.descent + self.gap
    }
}

/// A font's measures, in font units, as its tables give them ([`Font::metrics`]); None where the font
/// does not say (a caller takes CSS's fallbacks: x-height half the em, the strike-out through the middle).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Metrics {
    pub units_per_em: u16,
    /// `hhea`'s ascender (above the baseline), descender (below: negative) and line gap.
    pub ascender: i16,
    pub descender: i16,
    pub line_gap: i16,
    /// `OS/2`'s typographic ascender, descender, line gap.
    pub typo: Option<(i16, i16, i16)>,
    /// `OS/2` fsSelection USE_TYPO_METRICS: the typographic ones are the font's line.
    pub use_typo_metrics: bool,
    /// `OS/2`'s usWinAscent, usWinDescent (both positive).
    pub win: Option<(u16, u16)>,
    pub x_height: Option<i16>,
    pub cap_height: Option<i16>,
    /// `post`: where the underline's top is (negative: below the baseline) and how thick.
    pub underline_position: Option<i16>,
    pub underline_thickness: Option<i16>,
    /// `OS/2`: where the strike-out's top is, and how thick.
    pub strikeout_position: Option<i16>,
    pub strikeout_size: Option<i16>,
    /// `hhea` advanceWidthMax.
    pub max_advance: u16,
    /// `OS/2` xAvgCharWidth.
    pub average_advance: Option<i16>,
}

#[derive(Debug)]
pub enum Error {
    NotAFont,
    Missing(&'static str),
}

pub struct Font {
    data: Vec<u8>,
    /// The table directory: tag (as a big-endian number), offset, length; sorted by tag, each once (the
    /// last listed). Looked up on every glyph, so by halves on numbers rather than hashed.
    tables: Vec<(u32, usize, usize)>,
    pub units_per_em: u16,
    pub ascender: i16,
    pub descender: i16,
    pub line_gap: i16,
    pub num_glyphs: u16,
    num_hmetrics: u16,
    /// Where `hmtx` is (offset, length; empty: none): asked for every glyph's advance.
    hmtx: (usize, usize),
    loca_long: bool,
    cmap: (usize, usize),
    cmap_format: u16,
    /// The cmap's Unicode Variation Sequences subtable (format 14), as (start, length); length 0 none.
    uvs: (usize, usize),
    /// Which font and instance this is: a number no other font or instance has had in this process (a
    /// thread's last plan is kept by it, `plan`; an address could be a dropped font's again).
    id: u64,
    /// Shaping plans made for this font, the latest last (`plan`).
    plans: std::sync::Mutex<Vec<(shaper::PlanKey, std::sync::Arc<shaper::Compiled>)>>,
    /// A variable font's instance: normalized coordinates (F2Dot14, `fvar`'s axis order); empty for
    /// the default instance (`set_variations`).
    coords: Vec<i16>,
    /// GSUB's and GPOS's lookups read once, with the glyphs each subtable can start at, the first time
    /// they are needed (`lookups`).
    lookups: [std::sync::OnceLock<Vec<Option<ot::LookupInfo>>>; 2],
    /// The cmap's last answers (`glyph`): shaping asks each character's glyph several times.
    glyph_cache: Box<[std::sync::atomic::AtomicU64]>,
    /// GDEF's classes of each glyph, made once (`gdef_classes`).
    gdef_classes: std::sync::OnceLock<Box<[[u8; 2]]>>,
    /// The `CFF ` or `CFF2` table read once, for a font without `glyf` (`cff`).
    cff: std::sync::OnceLock<Option<cff::Cff>>,
}

/// The next font's or instance's `id`.
fn next_font_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

thread_local! {
    /// The plan this thread shaped with last, with its font's `id` and its key: a line after a line in the
    /// same font, script and features (most of a page) takes it without the font's lock, so threads
    /// shaping with one font do not wait on each other.
    /// One plan a thread at most: a dropped font's last plan stays only until the thread shapes again.
    static LAST_PLAN: std::cell::RefCell<Option<(u64, shaper::PlanKey, std::sync::Arc<shaper::Compiled>)>> = const { std::cell::RefCell::new(None) };
}

/// Slots in a font's cache of characters' glyphs (8 KB).
const GLYPH_CACHE: usize = 1024;

/// A glyph's points as `glyf` gives them (`Font::glyph_shape`), in font units.
pub(crate) enum GlyphShape<'a> {
    Empty,
    Simple(SimpleGlyph<'a>),
    Composite(CompositeGlyph<'a>),
}

/// A simple glyph: its points, which are on the curve, each contour's last point, its instructions
/// and its four phantom points (left, right, top, bottom).
pub(crate) struct SimpleGlyph<'a> {
    pub pts: Vec<(i32, i32)>,
    pub on: Vec<bool>,
    pub ends: Vec<usize>,
    pub ins: &'a [u8],
    pub phantom: [(i32, i32); 4],
    /// At a variable font's instance, every point (the phantom ones last) in 26.6 font units, its
    /// delta not rounded to a whole unit (what the hinter scales).
    pub fine: Option<Vec<(i32, i32)>>,
}

/// A composite glyph: its components, its instructions, its phantom points.
pub(crate) struct CompositeGlyph<'a> {
    pub parts: Vec<Component>,
    pub ins: &'a [u8],
    pub phantom: [(i32, i32); 4],
}

/// One component: its flags (`glyf`'s), glyph, its two arguments (an offset with ARGS_ARE_XY_VALUES,
/// else the points to match: the parent's, then the component's) and its matrix in 16.16 (xx, yx, xy,
/// yy: x' = m0 x + m2 y, y' = m1 x + m3 y).
pub(crate) struct Component {
    pub flags: u16,
    pub glyph: u16,
    pub args: (i32, i32),
    pub matrix: [i32; 4],
}

/// A composite glyph's components read at most (a font may say "more" forever).
const MAX_COMPONENTS: usize = 1024;

/// At most this many shaping plans are kept per font (scripts × languages × feature sets a page uses).
const MAX_PLANS: usize = 32;

impl Font {
    /// Makes this font the instance at user coordinates (CSS `font-variation-settings`, `font-weight`
    /// on a variable font: `(*b"wght", 700.0)`), by `fvar` and `avar`; axes not named take their
    /// defaults, and an empty list is the default instance. Nothing for a font with no `fvar`. Shaping
    /// then takes the instance's advances (HVAR), GPOS positions (the item variation store in GDEF) and
    /// feature variations; see `shaper::can_shape` for what is not done yet.
    pub fn set_variations(&mut self, user: &[([u8; 4], f32)]) {
        let coords = match self.table(b"fvar") {
            Some(fvar) => var::normalize(fvar, self.table(b"avar"), user),
            None => vec![],
        };
        self.set_coords(&coords);
    }

    /// Makes this font the instance at normalized coordinates (F2Dot14, -16384 to 16384, in `fvar`'s
    /// axis order; missing ones 0, extra ones dropped).
    pub fn set_coords(&mut self, coords: &[i16]) {
        let n = self.table(b"fvar").map_or(0, |f| u16be(f, 8) as usize);
        let mut c: Vec<i16> = coords.iter().take(n).map(|&v| v.clamp(-16384, 16384)).collect();
        if c.iter().all(|&v| v == 0) {
            c.clear();
        }
        if c != self.coords {
            self.coords = c;
            // another instance: plans kept anywhere for the old one are not its
            self.id = next_font_id();
            self.plans.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }

    /// The instance's normalized coordinates (empty: the default instance).
    pub fn coords(&self) -> &[i16] {
        &self.coords
    }

    /// Glyph `g`'s advance at this instance, in font units: `hmtx`'s, moved by HVAR.
    pub fn varied_advance(&self, g: u16) -> i32 {
        let units = self.advance(g) as i32;
        if self.coords.is_empty() {
            return units; // the default instance: the table not looked for, glyph after glyph
        }
        match self.table(b"HVAR") {
            Some(h) if !self.coords.is_empty() && g < self.num_glyphs => var::varied_advance(units, var::hvar_delta(h, g, &self.coords)),
            _ => units,
        }
    }

    /// GDEF's glyph class and mark attachment class of every glyph, two bytes a glyph (255: past a byte,
    /// asked of the table), made the first time they are needed: shaping asks them of every glyph in every
    /// lookup, each a search of the class definitions. Empty for a font without GDEF.
    pub(crate) fn gdef_classes(&self) -> &[[u8; 2]] {
        self.gdef_classes.get_or_init(|| match self.table(b"GDEF") {
            Some(t) => {
                let g = ot::Gdef(t);
                (0..self.num_glyphs).map(|i| [g.class(i).min(255) as u8, g.attach_class(i).min(255) as u8]).collect()
            }
            None => Box::new([]),
        })
    }

    /// GDEF's class of glyph `g` (1 base, 2 ligature, 3 mark, 4 component; 0 none).
    pub(crate) fn glyph_class(&self, g: u16) -> u16 {
        match self.gdef_classes().get(g as usize) {
            Some(&[c, _]) if c != 255 => c as u16,
            _ => self.table(b"GDEF").map_or(0, |t| ot::Gdef(t).class(g)),
        }
    }

    /// `GSUB`'s (`gpos` false) or `GPOS`'s lookups, read once (`ot::lookup_infos`).
    pub(crate) fn lookups(&self, gpos: bool) -> &[Option<ot::LookupInfo>] {
        self.lookups[gpos as usize].get_or_init(|| match self.table(if gpos { b"GPOS" } else { b"GSUB" }) {
            Some(t) => ot::lookup_infos(t, gpos),
            None => vec![],
        })
    }

    /// The shaping plan for `key`, made by `make` the first time; the oldest is let go when more than
    /// `MAX_PLANS` are kept. Made outside the lock, so a slow plan never holds other threads.
    pub(crate) fn plan(&self, key: shaper::PlanAsk<'_>, make: impl FnOnce() -> shaper::Compiled) -> std::sync::Arc<shaper::Compiled> {
        let lock = || self.plans.lock().unwrap_or_else(|e| e.into_inner());
        let same = |k: &shaper::PlanKey| k.0 == key.0 && k.1 == key.1 && k.2 == key.2 && k.3 == key.3;
        // (a thread being torn down has no thread-local any more: the lock then, as before)
        let last = LAST_PLAN.try_with(|l| l.borrow().as_ref().filter(|l| l.0 == self.id && same(&l.1)).map(|l| l.2.clone())).ok().flatten();
        if let Some(p) = last {
            return p;
        }
        let keep = |p: &std::sync::Arc<shaper::Compiled>| {
            let k: shaper::PlanKey = (key.0, key.1, key.2, key.3.to_vec());
            let _ = LAST_PLAN.try_with(|l| *l.borrow_mut() = Some((self.id, k, p.clone())));
        };
        let found = lock().iter().find(|p| same(&p.0)).map(|p| p.1.clone());
        if let Some(p) = found {
            keep(&p);
            return p;
        }
        let key: shaper::PlanKey = (key.0, key.1, key.2, key.3.to_vec());
        let made = std::sync::Arc::new(make());
        let mut plans = lock();
        if plans.len() >= MAX_PLANS {
            plans.remove(0);
        }
        plans.push((key, made.clone()));
        drop(plans);
        keep(&made);
        made
    }

    /// The font file's bytes, as given to [`Font::parse`].
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn parse(data: Vec<u8>) -> Result<Font, Error> {
        Font::parse_index(data, 0)
    }

    /// Font `index` of a TrueType or OpenType collection (`.ttc`, `.otc`: a `ttcf` header whose
    /// offsets lead to each font's table directory; the tables' offsets count from the file's
    /// start); a file of one font is index 0. A wrong index is not a font.
    pub fn parse_index(data: Vec<u8>, index: u32) -> Result<Font, Error> {
        let dir = if u32be(&data, 0) == u32::from_be_bytes(*b"ttcf") {
            if index >= u32be(&data, 8) {
                return Err(Error::NotAFont);
            }
            u32be(&data, 12 + 4 * index as usize) as usize
        } else if index == 0 {
            0
        } else {
            return Err(Error::NotAFont);
        };
        let v = u32be(&data, dir);
        if v != 0x0001_0000 && v != u32::from_be_bytes(*b"true") && v != u32::from_be_bytes(*b"OTTO") {
            return Err(Error::NotAFont);
        }
        let n = u16be(&data, dir + 4) as usize;
        let mut tables = Vec::with_capacity(n.min(64));
        for i in 0..n {
            let r = dir + 12 + i * 16;
            if data.len() < r + 16 {
                break;
            }
            let (off, len) = (u32be(&data, r + 8) as usize, u32be(&data, r + 12) as usize);
            if off.checked_add(len).is_some_and(|e| e <= data.len()) {
                tables.push((u32be(&data, r), off, len));
            }
        }
        // a tag listed twice: the last one, as before
        tables.reverse();
        tables.sort_by_key(|t| t.0);
        tables.dedup_by_key(|t| t.0);
        let mut f = Font { data, tables, units_per_em: 1000, ascender: 0, descender: 0, line_gap: 0, num_glyphs: 0, num_hmetrics: 0, hmtx: (0, 0), loca_long: false, cmap: (0, 0), cmap_format: 0, uvs: (0, 0), id: next_font_id(), plans: Default::default(), coords: vec![], lookups: Default::default(), glyph_cache: (0..GLYPH_CACHE).map(|_| std::sync::atomic::AtomicU64::new(0)).collect(), gdef_classes: Default::default(), cff: Default::default() };
        let (upem, long) = f.table(b"head").map(|h| (u16be(h, 18).max(16), i16be(h, 50) == 1)).ok_or(Error::Missing("head"))?;
        (f.units_per_em, f.loca_long) = (upem, long);
        let m = f.table(b"hhea").map(|h| (i16be(h, 4), i16be(h, 6), i16be(h, 8), u16be(h, 34))).ok_or(Error::Missing("hhea"))?;
        (f.ascender, f.descender, f.line_gap, f.num_hmetrics) = m;
        f.hmtx = f.table_at(b"hmtx").unwrap_or((0, 0));
        f.num_glyphs = f.table(b"maxp").map(|t| u16be(t, 4)).ok_or(Error::Missing("maxp"))?;
        // cmap: Unicode full (3,10) format 12, else BMP (3,1) or (0,x) format 4
        let (coff, clen) = f.table_at(b"cmap").ok_or(Error::Missing("cmap"))?;
        let cmap = f.data[coff..coff + clen].to_vec();
        let cmap = &cmap[..];
        let mut best: Option<(u32, usize)> = None;
        for i in 0..u16be(cmap, 2) as usize {
            let r = 4 + i * 8;
            let (pid, eid, off) = (u16be(cmap, r), u16be(cmap, r + 2), u32be(cmap, r + 4) as usize);
            let fmt = u16be(cmap, off);
            if (pid, eid, fmt) == (0, 5, 14) && off < cmap.len() {
                let len = (u32be(cmap, off + 2) as usize).min(cmap.len() - off);
                f.uvs = (coff + off, len);
            }
            let score = match (pid, eid, fmt) {
                (3, 10, 12) | (0, 4, 12) | (0, 6, 12) => 3,
                (3, 1, 4) | (0, _, 4) => 2,
                _ => 0,
            };
            if score > 0 && best.is_none_or(|b| score > b.0) {
                best = Some((score, off));
            }
        }
        let (_, off) = best.ok_or(Error::Missing("a Unicode cmap"))?;
        f.cmap_format = u16be(cmap, off);
        f.cmap = (coff + off, cmap.len().saturating_sub(off));
        Ok(f)
    }

    pub fn table(&self, tag: &[u8; 4]) -> Option<&[u8]> {
        self.table_at(tag).map(|(o, l)| &self.data[o..o + l])
    }

    /// Where table `tag` is in the file: offset and length.
    fn table_at(&self, tag: &[u8; 4]) -> Option<(usize, usize)> {
        let t = u32::from_be_bytes(*tag);
        self.tables.binary_search_by_key(&t, |e| e.0).ok().map(|k| (self.tables[k].1, self.tables[k].2))
    }

    /// The glyph for a character followed by a variation selector (U+FE00..FE0F, U+E0100..E01EF, Mongolian's
    /// FVS), from the cmap's format 14 subtable: its own glyph for the pair, or the character's usual
    /// glyph when the font says the pair is drawn so; None when the font knows nothing of the pair.
    pub fn variation_glyph(&self, c: char, vs: char) -> Option<u16> {
        let t = &self.data[self.uvs.0..self.uvs.0 + self.uvs.1];
        let u24 = |o: usize| -> u32 { t.get(o..o + 3).map(|b| (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32).unwrap_or(u32::MAX) };
        let n = (u32be(t, 6) as usize).min(t.len().saturating_sub(10) / 11);
        // the selector's record, by binary search (records are sorted by selector)
        let (mut lo, mut hi) = (0, n);
        let rec = loop {
            if lo >= hi {
                return None;
            }
            let m = (lo + hi) / 2;
            let v = u24(10 + m * 11);
            if (vs as u32) < v {
                hi = m;
            } else if (vs as u32) > v {
                lo = m + 1;
            } else {
                break 10 + m * 11;
            }
        };
        let (def, non) = (u32be(t, rec + 3) as usize, u32be(t, rec + 7) as usize);
        let c = c as u32;
        if non != 0 && non < t.len() {
            let k = (u32be(t, non) as usize).min((t.len() - non).saturating_sub(4) / 5);
            let (mut lo, mut hi) = (0, k);
            while lo < hi {
                let m = (lo + hi) / 2;
                let v = u24(non + 4 + m * 5);
                if c < v {
                    hi = m;
                } else if c > v {
                    lo = m + 1;
                } else {
                    return Some(u16be(t, non + 4 + m * 5 + 3)).filter(|&g| g != 0);
                }
            }
        }
        if def != 0 && def < t.len() {
            let k = (u32be(t, def) as usize).min((t.len() - def).saturating_sub(4) / 4);
            let (mut lo, mut hi) = (0, k);
            while lo < hi {
                let m = (lo + hi) / 2;
                let start = u24(def + 4 + m * 4);
                let extra = t.get(def + 4 + m * 4 + 3).copied().unwrap_or(0) as u32;
                if c < start {
                    hi = m;
                } else if c > start + extra {
                    lo = m + 1;
                } else {
                    return Some(self.glyph(char::from_u32(c)?)).filter(|&g| g != 0);
                }
            }
        }
        None
    }

    /// The glyph for a character (0, the missing glyph, if none).
    pub fn glyph(&self, c: char) -> u16 {
        // the last characters asked, each in a slot of its own by a hash of the code point: (c + 1) << 16 |
        // glyph in one atomic word, so threads sharing the font read a whole entry or none
        let slot = &self.glyph_cache[(c as usize ^ (c as usize >> 7)) % GLYPH_CACHE];
        let seen = slot.load(std::sync::atomic::Ordering::Relaxed);
        if seen >> 16 == c as u64 + 1 {
            return seen as u16;
        }
        let g = self.cmap_glyph(c);
        slot.store((c as u64 + 1) << 16 | g as u64, std::sync::atomic::Ordering::Relaxed);
        g
    }

    /// The glyph for `c` from the cmap itself.
    fn cmap_glyph(&self, c: char) -> u16 {
        let t = &self.data[self.cmap.0..self.cmap.0 + self.cmap.1];
        let c = c as u32;
        match self.cmap_format {
            12 => {
                let (mut lo, mut hi) = (0usize, u32be(t, 12) as usize);
                while lo < hi {
                    let m = (lo + hi) / 2;
                    let g = 16 + m * 12;
                    let (s, e) = (u32be(t, g), u32be(t, g + 4));
                    if c < s {
                        hi = m;
                    } else if c > e {
                        lo = m + 1;
                    } else {
                        return (u32be(t, g + 8) + (c - s)) as u16;
                    }
                }
                0
            }
            4 => {
                if c > 0xFFFF {
                    return 0;
                }
                let seg2 = u16be(t, 6) as usize;
                // the first segment ending at or after c, by halves over endCode (sorted, as the spec says;
                // a font that lies gets some segment, read within the table)
                let (mut lo, mut hi) = (0usize, seg2 / 2);
                while lo < hi {
                    let m = (lo + hi) / 2;
                    if (u16be(t, 14 + m * 2) as u32) < c {
                        lo = m + 1;
                    } else {
                        hi = m;
                    }
                }
                if let Some(i) = (lo < seg2 / 2).then_some(lo) {
                    let start = u16be(t, 16 + seg2 + i * 2) as u32;
                    if start > c {
                        return 0;
                    }
                    let delta = u16be(t, 16 + seg2 * 2 + i * 2) as u32;
                    let ro_at = 16 + seg2 * 3 + i * 2;
                    let ro = u16be(t, ro_at) as usize;
                    if ro == 0 {
                        return ((c + delta) & 0xFFFF) as u16;
                    }
                    let g = u16be(t, ro_at + ro + 2 * (c - start) as usize) as u32;
                    return if g == 0 { 0 } else { ((g + delta) & 0xFFFF) as u16 };
                }
                0
            }
            _ => 0,
        }
    }

    pub fn has(&self, c: char) -> bool {
        self.glyph(c) != 0
    }

    /// The advance width of a glyph, in font units (0 for a glyph past the font's count, which a
    /// broken cmap can name: as HarfRust gives it; WPT's ahem-visible-zwnj maps A to glyph 35 of 3).
    pub fn advance(&self, g: u16) -> u16 {
        if g >= self.num_glyphs {
            return 0;
        }
        let h = &self.data[self.hmtx.0..self.hmtx.0 + self.hmtx.1];
        let n = self.num_hmetrics.max(1) as usize;
        u16be(h, 4 * (g as usize).min(n - 1))
    }

    fn glyph_data(&self, g: u16) -> &[u8] {
        let (Some(loca), Some(glyf)) = (self.table(b"loca"), self.table(b"glyf")) else { return &[] };
        let g = g as usize;
        let (a, b) = if self.loca_long { (u32be(loca, g * 4) as usize, u32be(loca, g * 4 + 4) as usize) } else { (u16be(loca, g * 2) as usize * 2, u16be(loca, g * 2 + 2) as usize * 2) };
        if a >= b || b > glyf.len() {
            return &[];
        }
        &glyf[a..b]
    }

    /// The font's CFF or CFF2 outlines, read the first time (None: a `glyf` font, or one whose
    /// CFF cannot be read).
    fn cff(&self) -> Option<(&cff::Cff, &[u8])> {
        let (table, cff2) = match (self.table(b"glyf"), self.table(b"CFF2"), self.table(b"CFF ")) {
            (Some(_), _, _) => return None,
            (None, Some(t), _) => (t, true),
            (None, None, Some(t)) => (t, false),
            _ => return None,
        };
        self.cff.get_or_init(|| cff::Cff::parse(table, cff2, self.units_per_em)).as_ref().map(|c| (c, table))
    }

    /// Does the font have outlines it can draw (`glyf`, or a CFF or CFF2 table that reads)?
    pub fn has_outlines(&self) -> bool {
        (self.table(b"glyf").is_some() && self.table(b"loca").is_some()) || self.cff().is_some()
    }

    /// The glyph's outline in font units: quadratic curves from `glyf`, cubic ones from CFF and
    /// CFF2 (at the font's instance).
    pub fn outline(&self, g: u16) -> Vec<Cmd> {
        let mut out = Vec::new();
        if let Some((c, table)) = self.cff() {
            if g < self.num_glyphs {
                c.outline(table, g as u32, &self.coords, &mut out);
            }
            return out;
        }
        // the origin is the left phantom point (xMin less hmtx's side bearing; 0 in most fonts), as
        // every rasterizer places a glyph
        let left = self.outline_into(g, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], 0, &mut out);
        if left != 0 {
            let dx = left as f32;
            for c in &mut out {
                *c = c.map(|x, y| (x - dx, y));
            }
        }
        out
    }

    /// Draws glyph `g` under `m`; gives its left phantom point's x (a part marked USE_MY_METRICS gives
    /// its own).
    fn outline_into(&self, g: u16, m: [f32; 6], depth: u32, out: &mut Vec<Cmd>) -> i32 {
        if depth > 8 {
            return 0;
        }
        let tf = |x: f32, y: f32| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
        match self.glyph_shape(g) {
            GlyphShape::Empty => 0,
            GlyphShape::Simple(s) => {
                let mut start = 0;
                for &e in &s.ends {
                    let pts: Vec<(f32, f32, bool)> = (start..=e).map(|i| {
                        let (x, y) = tf(s.pts[i].0 as f32, s.pts[i].1 as f32);
                        (x, y, s.on[i])
                    }).collect();
                    contour(&pts, out);
                    start = e + 1;
                }
                s.phantom[0].0
            }
            GlyphShape::Composite(c) => {
                let mut left = c.phantom[0].0;
                for p in &c.parts {
                    // component matrix, then this glyph's; a component placed by matching points is not
                    // moved here (the hinter places it)
                    let cm = p.matrix.map(|v| v as f32 / 65536.0);
                    let (dx, dy) = if p.flags & 2 != 0 { (p.args.0 as f32, p.args.1 as f32) } else { (0.0, 0.0) };
                    let mm = [
                        m[0] * cm[0] + m[2] * cm[1],
                        m[1] * cm[0] + m[3] * cm[1],
                        m[0] * cm[2] + m[2] * cm[3],
                        m[1] * cm[2] + m[3] * cm[3],
                        m[0] * dx + m[2] * dy + m[4],
                        m[1] * dx + m[3] * dy + m[5],
                    ];
                    let l = self.outline_into(p.glyph, mm, depth + 1, out);
                    if p.flags & 0x200 != 0 {
                        left = l;
                    }
                }
                left
            }
        }
    }

    /// Glyph `g`'s points as `glyf` gives them, moved by gvar at the font's instance: a simple glyph's
    /// points, on-curve flags, contours and instructions, or a composite's components (their offsets
    /// moved) and instructions; each with its four phantom points (moved). Nothing for a glyph with no
    /// data, a font with no `glyf`, or a count past the data (a glyph cut short gives the points read).
    pub(crate) fn glyph_shape(&self, g: u16) -> GlyphShape<'_> {
        let d = self.glyph_data(g);
        if d.len() < 10 {
            return GlyphShape::Empty;
        }
        let varied = (!self.coords.is_empty()).then(|| self.table(b"gvar")).flatten();
        let nc = i16be(d, 0);
        if nc >= 0 {
            let nc = nc as usize;
            let mut ends: Vec<usize> = (0..nc).map(|i| u16be(d, 10 + i * 2) as usize).collect();
            let npts = ends.last().map(|e| e + 1).unwrap_or(0);
            let mut p = 10 + nc * 2;
            let ins_len = u16be(d, p) as usize;
            let ins = d.get(p + 2..(p + 2 + ins_len).min(d.len())).unwrap_or(&[]);
            p += 2 + ins_len;
            let mut flags = Vec::with_capacity(npts.min(d.len()));
            while flags.len() < npts && p < d.len() {
                let f = d[p];
                p += 1;
                flags.push(f);
                if f & 8 != 0 {
                    let r = *d.get(p).unwrap_or(&0);
                    p += 1;
                    for _ in 0..r {
                        flags.push(f);
                    }
                }
            }
            flags.truncate(npts);
            let coords = |short: u8, same: u8, p: &mut usize| -> Vec<i32> {
                let mut v = 0i32;
                flags
                    .iter()
                    .map(|&f| {
                        if f & short != 0 {
                            let b = *d.get(*p).unwrap_or(&0) as i32;
                            *p += 1;
                            v += if f & same != 0 { b } else { -b };
                        } else if f & same == 0 {
                            v += i16be(d, *p) as i32;
                            *p += 2;
                        }
                        v
                    })
                    .collect()
            };
            let xs = coords(2, 16, &mut p);
            let ys = coords(4, 32, &mut p);
            let mut pts: Vec<(i32, i32)> = xs.iter().zip(&ys).map(|(&x, &y)| (x, y)).collect();
            // contours in order and within the points read; the rest let go
            let mut last = None;
            let keep = ends.iter().take_while(|&&e| { let ok = e < pts.len() && last.is_none_or(|l| e >= l); last = Some(e); ok }).count();
            ends.truncate(keep);
            pts.truncate(ends.last().map_or(0, |e| e + 1));
            let on: Vec<bool> = flags.iter().take(pts.len()).map(|f| f & 1 != 0).collect();
            let mut phantom = self.phantom(g, d);
            let mut fine = None;
            if let Some(gv) = varied {
                let mut orig = pts.clone();
                orig.extend(phantom);
                let dd = gvar::glyph_deltas_fine(gv, g, &self.coords, &orig, &ends).unwrap_or_else(|| vec![(0, 0); orig.len()]);
                // 26.6 font units: the point plus its delta in 16.16, rounded to 1/64 (every glyph at an
                // instance, with deltas or not, so all are scaled alike)
                let to26 = |o: i32, d: i64| ((o as i64) << 6).wrapping_add((d + 0x200) >> 10) as i32;
                fine = Some(orig.iter().zip(&dd).map(|(o, d)| (to26(o.0, d.0), to26(o.1, d.1))).collect());
                let round = |v: i64| ((v + 0x8000) >> 16) as i32;
                for (p, d) in pts.iter_mut().chain(phantom.iter_mut()).zip(&dd) {
                    *p = (p.0.saturating_add(round(d.0)), p.1.saturating_add(round(d.1)));
                }
            }
            GlyphShape::Simple(SimpleGlyph { pts, on, ends, ins, phantom, fine })
        } else {
            // composite (glyf: component flags)
            let mut parts: Vec<Component> = Vec::new();
            let mut p = 10;
            let mut has_ins = false;
            loop {
                let fl = u16be(d, p);
                let gi = u16be(d, p + 2);
                p += 4;
                let args = match (fl & 1 != 0, fl & 2 != 0) {
                    (true, true) => (i16be(d, p) as i32, i16be(d, p + 2) as i32),
                    (true, false) => (u16be(d, p) as i32, u16be(d, p + 2) as i32),
                    (false, true) => (*d.get(p).unwrap_or(&0) as i8 as i32, *d.get(p + 1).unwrap_or(&0) as i8 as i32),
                    (false, false) => (*d.get(p).unwrap_or(&0) as i32, *d.get(p + 1).unwrap_or(&0) as i32),
                };
                p += if fl & 1 != 0 { 4 } else { 2 };
                let f2 = |o: usize| i16be(d, o) as i32 * 4;
                let matrix = if fl & 8 != 0 {
                    p += 2;
                    [f2(p - 2), 0, 0, f2(p - 2)]
                } else if fl & 0x40 != 0 {
                    p += 4;
                    [f2(p - 4), 0, 0, f2(p - 2)]
                } else if fl & 0x80 != 0 {
                    p += 8;
                    [f2(p - 8), f2(p - 6), f2(p - 4), f2(p - 2)]
                } else {
                    [65536, 0, 0, 65536]
                };
                has_ins |= fl & 0x100 != 0;
                parts.push(Component { flags: fl, glyph: gi, args, matrix });
                if fl & 0x20 == 0 || p >= d.len() || parts.len() > MAX_COMPONENTS {
                    break;
                }
            }
            let ins = if has_ins {
                let n = u16be(d, p) as usize;
                d.get(p + 2..(p + 2 + n).min(d.len())).unwrap_or(&[])
            } else {
                &[]
            };
            let mut phantom = self.phantom(g, d);
            let mut moved = vec![(0, 0); parts.len()];
            if let Some(gv) = varied {
                // one point a component (its offset), then the phantom points
                let mut orig: Vec<(i32, i32)> = parts.iter().map(|q| q.args).collect();
                orig.extend(phantom);
                if let Some(dd) = gvar::glyph_deltas(gv, g, &self.coords, &orig, &[]) {
                    moved.iter_mut().zip(&dd).for_each(|(m, d)| *m = *d);
                    for (p, d) in phantom.iter_mut().zip(&dd[parts.len().min(dd.len())..]) {
                        *p = (p.0.saturating_add(d.0), p.1.saturating_add(d.1));
                    }
                }
            }
            for (q, d) in parts.iter_mut().zip(moved) {
                // only an offset given as x and y moves (not one given as two points to match)
                if q.flags & 2 == 0 {
                    continue;
                }
                // SCALED_COMPONENT_OFFSET without UNSCALED_COMPONENT_OFFSET: the offset is scaled with the
                // part, each axis by the length of its column, taken as the longer side plus 3/8 of the
                // shorter (as FreeType and skrifa, so parts land where theirs do)
                if q.flags & 0xC8 != 0 && q.flags & 0x1800 == 0x800 {
                    let len = |a: i32, b: i32| {
                        let (a, b) = (a.unsigned_abs() as i64, b.unsigned_abs() as i64);
                        if a > b { a + (3 * b >> 3) } else { b + (3 * a >> 3) }
                    };
                    let mul = |v: i32, m: i64| {
                        let p = v as i64 * m;
                        ((p + 0x8000 - (p < 0) as i64) >> 16) as i32
                    };
                    let m = q.matrix;
                    q.args = (mul(q.args.0, len(m[0], m[2])), mul(q.args.1, len(m[3], m[1])));
                }
                q.args = (q.args.0.saturating_add(d.0), q.args.1.saturating_add(d.1));
            }
            GlyphShape::Composite(CompositeGlyph { parts, ins, phantom })
        }
    }

    /// Glyph `g`'s four phantom points (TrueType: left, right, top, bottom), in font units, from its box
    /// (`d`, its `glyf` data) and its metrics: the left at xMin less the left side bearing, the right an
    /// advance after it; the top at yMax plus the top side bearing (`vmtx`; without it the shaping
    /// line's top), the bottom a vertical advance under it (without one, the line's height).
    fn phantom(&self, g: u16, d: &[u8]) -> [(i32, i32); 4] {
        let (xmin, ymax) = if d.len() >= 10 { (i16be(d, 2) as i32, i16be(d, 8) as i32) } else { (0, 0) };
        let left = xmin - self.left_bearing(g) as i32;
        let right = left + self.advance(g) as i32;
        let (asc, desc) = self.shaping_line();
        let top = match (self.table(b"vhea"), self.table(b"vmtx")) {
            (Some(vhea), Some(vmtx)) if g < self.num_glyphs => {
                let n = (u16be(vhea, 34) as usize).max(1);
                let at = if (g as usize) < n { 4 * g as usize + 2 } else { 4 * n + 2 * (g as usize - n) };
                ymax + i16be(vmtx, at) as i32
            }
            _ => asc,
        };
        let bottom = top - self.v_advance(g).map_or(asc - desc, |v| v as i32);
        [(left, 0), (right, 0), (0, top), (0, bottom)]
    }

    /// How tall a line of this font is, as Word on Windows sets a line of single spacing (in
    /// fractions of the em; multiply by the size): with `OS/2`'s USE_TYPO_METRICS (fsSelection bit
    /// 7) the typographic ascender, descender and line gap; else Windows' `usWinAscent` and
    /// `usWinDescent` with the external leading GDI gives (`hhea`'s line gap less what the Windows
    /// metrics already add over `hhea`'s ascender and descender, never below 0). A font with no
    /// `OS/2` (or a broken one) takes `hhea`'s. Measured against Word 16 (2026-12-08, Phai Office's
    /// tests/files/word/lines): Aptos 12 pt is 14.648 pt (typographic), Cordia New 15 pt 20.79 pt
    /// (Windows'), Calibri and Times New Roman as GDI gives them.
    pub fn line_metrics(&self) -> LineMetrics {
        let em = self.units_per_em.max(16) as f32;
        let hhea = LineMetrics { ascent: self.ascender.max(0) as f32 / em, descent: (-(self.descender as i32)).max(0) as f32 / em, gap: self.line_gap.max(0) as f32 / em };
        let Some(t) = self.table(b"OS/2").filter(|t| t.len() >= 78) else { return hhea };
        let sel = u16be(t, 62);
        let (ta, td, tg) = (i16be(t, 68) as i32, i16be(t, 70) as i32, i16be(t, 72) as i32);
        let (wa, wd) = (u16be(t, 74) as i32, u16be(t, 76) as i32);
        if sel & 0x80 != 0 && ta > 0 {
            return LineMetrics { ascent: ta as f32 / em, descent: (-td).max(0) as f32 / em, gap: tg.max(0) as f32 / em };
        }
        if wa + wd <= 0 {
            return hhea;
        }
        let extra = (wa + wd) - (self.ascender as i32 - self.descender as i32);
        LineMetrics { ascent: wa as f32 / em, descent: wd as f32 / em, gap: (self.line_gap as i32 - extra).max(0) as f32 / em }
    }

    /// The glyph for a character, or None when the font has none (the missing glyph, 0).
    pub fn glyph_index(&self, c: char) -> Option<u16> {
        Some(self.glyph(c)).filter(|&g| g != 0)
    }

    /// A glyph's advance down a vertical line (`vmtx`), in font units; None when the font has no
    /// vertical metrics (a caller takes the line's height).
    pub fn v_advance(&self, g: u16) -> Option<u16> {
        let vhea = self.table(b"vhea")?;
        let vmtx = self.table(b"vmtx")?;
        let n = u16be(vhea, 34).max(1) as usize;
        let at = 4 * (g as usize).min(n - 1);
        (vmtx.len() >= at + 2).then(|| u16be(vmtx, at))
    }

    /// The line HarfBuzz sets glyphs against (HarfRust's, by read-fonts' rule), each end read by its
    /// size alone (some fonts store the descender above zero): `OS/2`'s typographic line with
    /// USE_TYPO_METRICS; else `hhea`'s if either end is not zero; else the typographic line if either end
    /// is not zero; else `OS/2`'s clipping line (usWinAscent, usWinDescent); else `hhea`'s zeros.
    pub fn shaping_line(&self) -> (i32, i32) {
        let os2 = self.table(b"OS/2").filter(|t| t.len() >= 78);
        let hhea = (self.ascender as i32, self.descender as i32);
        let typo = os2.map(|t| (i16be(t, 68) as i32, i16be(t, 70) as i32));
        let sized = |(a, d): (i32, i32)| (a.abs(), -d.abs());
        match (os2, typo) {
            (Some(t), Some(typo)) if u16be(t, 62) & 0x80 != 0 => sized(typo),
            _ if hhea != (0, 0) => sized(hhea),
            (_, Some(typo)) if typo != (0, 0) => sized(typo),
            (Some(t), _) => (u16be(t, 74) as i32, -(u16be(t, 76) as i32)),
            _ => hhea,
        }
    }

    /// Glyph `g`'s vertical origin's height, in font units: what `VORG` says; with `vmtx` and `glyf`,
    /// the glyph's top (its box's yMax, 0 with no outline) and its top side bearing (TrueType's top
    /// phantom point); else its ink centred in the line, or the ascender for a glyph the font does not
    /// have.
    pub fn v_origin(&self, g: u16) -> i32 {
        if let Some(v) = self.table(b"VORG") {
            // at an instance, with VVAR's vertical origin delta (none without its map)
            return match self.table(b"VVAR") {
                Some(vv) if !self.coords.is_empty() => var::varied_value(vorg_y(v, g), var::metrics_delta(vv, g, &self.coords, 20, false)),
                _ => vorg_y(v, g),
            };
        }
        let glyf = self.table(b"glyf").is_some() && self.table(b"loca").is_some();
        if let (Some(vhea), Some(vmtx), true) = (self.table(b"vhea"), self.table(b"vmtx"), glyf) {
            if g < self.num_glyphs {
                let n = (u16be(vhea, 34) as usize).max(1);
                let at = if (g as usize) < n { 4 * g as usize + 2 } else { 4 * n + 2 * (g as usize - n) };
                let d = self.glyph_data(g);
                let top = if d.len() >= 10 { i16be(d, 8) as i32 } else { 0 };
                return top + i16be(vmtx, at) as i32;
            }
        }
        let (asc, desc) = self.shaping_line();
        match self.extents(g) {
            // top + (line height - ink height) / 2, the half rounded down (HarfBuzz's whole units)
            Some((_, top, _, h)) => top.saturating_add((asc - desc).saturating_add(h) >> 1),
            None => asc,
        }
    }

    /// [`Font::v_advance`] at the font's instance: `vmtx` and `VVAR`'s delta.
    pub fn varied_v_advance(&self, g: u16) -> Option<i32> {
        let units = self.v_advance(g)? as i32;
        if self.coords.is_empty() {
            return Some(units);
        }
        Some(match self.table(b"VVAR") {
            Some(v) if !self.coords.is_empty() && g < self.num_glyphs => var::varied_advance(units, var::metrics_delta(v, g, &self.coords, 8, true)),
            _ => units,
        })
    }

    /// A glyph's box (`glyf`'s xMin, yMin, xMax, yMax), in font units; None for a glyph with no
    /// outline (a space) or a font whose outlines are not `glyf` (CFF).
    pub fn glyph_bounds(&self, g: u16) -> Option<[i16; 4]> {
        let d = self.glyph_data(g);
        if d.len() < 10 {
            return None;
        }
        let b = [i16be(d, 2), i16be(d, 4), i16be(d, 6), i16be(d, 8)];
        (b[0] <= b[2] && b[1] <= b[3]).then_some(b)
    }

    /// A glyph's left side bearing from `hmtx` (0 when the table has none for it).
    pub fn left_bearing(&self, g: u16) -> i16 {
        let Some(h) = self.table(b"hmtx") else { return 0 };
        let n = self.num_hmetrics as usize;
        let g = g as usize;
        if g < n {
            i16be(h, 4 * g + 2)
        } else {
            i16be(h, 4 * n + 2 * (g - n))
        }
    }

    /// Where a glyph's ink is, as HarfBuzz gives it: (x bearing, y bearing, width, height), y up, height
    /// below zero; the x bearing is `hmtx`'s left side bearing, the rest the `glyf` header's box. A glyph
    /// with no outline has zero extents; None for a glyph the font does not have or a font without `glyf`.
    pub fn extents(&self, g: u16) -> Option<(i32, i32, i32, i32)> {
        if g >= self.num_glyphs {
            return None;
        }
        if self.cff().is_some() {
            return Some(self.cff_extents(g));
        }
        if self.table(b"glyf").is_none() || self.table(b"loca").is_none() {
            return None;
        }
        let d = self.glyph_data(g);
        if d.len() < 10 || i16be(d, 0) == 0 {
            return Some((0, 0, 0, 0));
        }
        let (x0, y0, x1, y1) = (i16be(d, 2) as i32, i16be(d, 4) as i32, i16be(d, 6) as i32, i16be(d, 8) as i32);
        Some((self.left_bearing(g) as i32, y0.max(y1), (x1 - x0).abs(), y0.min(y1) - y0.max(y1)))
    }

    /// A CFF or CFF2 glyph's extents as HarfBuzz takes them from the charstring (at the font's
    /// instance): the box of every point drawn, control points too (a moveto alone is not drawn), each
    /// side rounded half away from zero (x bearing, then the width from it; y bearing, then the height);
    /// zeros for a glyph with no outline.
    fn cff_extents(&self, g: u16) -> (i32, i32, i32, i32) {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for c in self.outline(g) {
            let _ = c.map(|x, y| {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                (x, y)
            });
        }
        let (mut xb, mut w, mut yb, mut h) = (0, 0, 0, 0);
        if x0 < x1 {
            xb = x0.round() as i32;
            w = (x1 - xb as f32).round() as i32;
        }
        if y0 < y1 {
            yb = y1.round() as i32;
            h = (y0 - yb as f32).round() as i32;
        }
        (xb, yb, w, h)
    }

    /// Everything a page's layout reads of a font's size, in font units ([`Metrics`]).
    pub fn metrics(&self) -> Metrics {
        let os2 = self.table(b"OS/2").unwrap_or(&[]);
        let post = self.table(b"post").unwrap_or(&[]);
        let hhea = self.table(b"hhea").unwrap_or(&[]);
        let has = |n: usize| os2.len() >= n;
        let nonzero = |v: i16| (v != 0).then_some(v);
        Metrics {
            units_per_em: self.units_per_em,
            ascender: self.ascender,
            descender: self.descender,
            line_gap: self.line_gap,
            typo: has(74).then(|| (i16be(os2, 68), i16be(os2, 70), i16be(os2, 72))),
            use_typo_metrics: has(64) && u16be(os2, 62) & 0x80 != 0,
            win: has(78).then(|| (u16be(os2, 74), u16be(os2, 76))),
            x_height: if has(88) && u16be(os2, 0) >= 2 { nonzero(i16be(os2, 86)) } else { None },
            cap_height: if has(90) && u16be(os2, 0) >= 2 { nonzero(i16be(os2, 88)) } else { None },
            underline_position: if post.len() >= 12 { nonzero(i16be(post, 8)) } else { None },
            underline_thickness: if post.len() >= 12 { nonzero(i16be(post, 10)) } else { None },
            strikeout_position: if has(30) { nonzero(i16be(os2, 28)) } else { None },
            strikeout_size: if has(30) { nonzero(i16be(os2, 26)) } else { None },
            max_advance: u16be(hhea, 10),
            average_advance: if has(4) { nonzero(i16be(os2, 2)) } else { None },
        }
    }

    /// The face's weight (`OS/2` usWeightClass: 400 regular, 700 bold; 400 when it does not say).
    pub fn weight(&self) -> u16 {
        self.table(b"OS/2").map(|t| u16be(t, 4)).filter(|&w| (1..=1000).contains(&w)).unwrap_or(400)
    }

    /// The face's width (`OS/2` usWidthClass: 1 ultra-condensed to 9 ultra-expanded, 5 normal; 5 when it does
    /// not say), for CSS `font-stretch` (50 % to 200 %: [`width_percent`](Font::width_percent)).
    pub fn width_class(&self) -> u16 {
        self.table(b"OS/2").filter(|t| t.len() >= 8).map(|t| u16be(t, 6)).filter(|w| (1..=9).contains(w)).unwrap_or(5)
    }

    /// The width as CSS's `font-stretch` percentage (OpenType's usWidthClass table: 50, 62.5, 75, 87.5, 100,
    /// 112.5, 125, 150, 200).
    pub fn width_percent(&self) -> f32 {
        [50.0, 62.5, 75.0, 87.5, 100.0, 112.5, 125.0, 150.0, 200.0][self.width_class() as usize - 1]
    }

    /// Whether the face is slanted (`OS/2` fsSelection ITALIC or OBLIQUE, else `head` macStyle italic).
    pub fn italic(&self) -> bool {
        match self.table(b"OS/2").filter(|t| t.len() >= 64) {
            Some(t) => u16be(t, 62) & 0x201 != 0,
            None => self.table(b"head").is_some_and(|h| u16be(h, 44) & 2 != 0),
        }
    }

    /// The font's name (name ID 4, full name) as written in its Windows Unicode record.
    pub fn name(&self, id: u16) -> Option<String> {
        let t = self.table(b"name")?;
        let (count, strings) = (u16be(t, 2) as usize, u16be(t, 4) as usize);
        for i in 0..count {
            let r = 6 + i * 12;
            if u16be(t, r) == 3 && u16be(t, r + 6) == id {
                let (len, off) = (u16be(t, r + 8) as usize, u16be(t, r + 10) as usize);
                let b = t.get(strings + off..strings + off + len)?;
                let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                return String::from_utf16(&u).ok();
            }
        }
        None
    }
}

/// One closed contour of on- and off-curve points (TrueType: two off-curve points in a row have
/// an on-curve point between them).
fn contour(pts: &[(f32, f32, bool)], out: &mut Vec<Cmd>) {
    let n = pts.len();
    if n == 0 {
        return;
    }
    let mid = |a: (f32, f32, bool), b: (f32, f32, bool)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    // where to start (as FreeType and skrifa, so outlines are the same command for command): the first
    // point when it is on the curve, else the last when it is, else the middle of the two
    let (first, begin, count) = if pts[0].2 {
        ((pts[0].0, pts[0].1), 1, n - 1)
    } else if pts[n - 1].2 {
        ((pts[n - 1].0, pts[n - 1].1), 0, n - 1)
    } else {
        (mid(pts[n - 1], pts[0]), 0, n)
    };
    out.push(Cmd::Move(first.0, first.1));
    let mut ctrl: Option<(f32, f32)> = None;
    for k in 0..count {
        let p = pts[(begin + k) % n];
        if p.2 {
            match ctrl.take() {
                Some(c) => out.push(Cmd::Quad(c.0, c.1, p.0, p.1)),
                None => out.push(Cmd::Line(p.0, p.1)),
            }
        } else {
            if let Some(c) = ctrl {
                let m = ((c.0 + p.0) / 2.0, (c.1 + p.1) / 2.0);
                out.push(Cmd::Quad(c.0, c.1, m.0, m.1));
            }
            ctrl = Some((p.0, p.1));
        }
    }
    if let Some(c) = ctrl {
        out.push(Cmd::Quad(c.0, c.1, first.0, first.1));
    }
    out.push(Cmd::Close);
}

#[cfg(test)]
mod tests;
