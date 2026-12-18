//! OpenType layout (OpenType 1.9, "OpenType Layout Common Table Formats", GSUB, GPOS, GDEF): the
//! script and feature lists, lookups with their flags, coverage and class tables, and the lookup
//! types a Thai font uses: substitutions (single, multiple, ligature, context, chained context,
//! extension) and positions (single, pair, mark to base, mark to ligature, mark to mark, context,
//! chained context, extension).

use crate::{from, i16be, u16be, u32be};

/// A glyph being shaped.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Info {
    pub id: u16,
    /// Where its text starts (a byte offset).
    pub cluster: usize,
    /// GDEF class: 1 base, 2 ligature, 3 mark, 4 component; 0 unknown.
    pub class: u16,
    /// Which glyph-specific features apply to it (Arabic's joining forms: the shaper's bits); kept
    /// through substitutions.
    pub mask: u32,
    /// The ligature it is part of (0 none) and, for a mark inside one, the component it sits on (1 the
    /// first; 0 the ligature itself): mark-to-ligature takes that component's anchor.
    pub lig_id: u16,
    pub lig_comp: u8,
    /// A ligature's number of components (0: not a ligature a GSUB lookup made).
    pub lig_n: u8,
    /// An invisible character's glyph not yet substituted: `IGN_*` bits (Unicode's
    /// Default_Ignorable_Code_Point, and which one it is). A substitution clears them.
    pub ign: u8,
    /// The syllable it belongs to (Indic, Khmer, Myanmar: a feature applied per syllable matches
    /// within it); 0 none.
    pub syllable: u8,
    /// A space the font has no glyph for, drawn with its space glyph: which width it takes
    /// (`ucd::space_fallback`); 0 none.
    pub space: u8,
    /// What GSUB did to it: `SUBSTITUTED`, `LIGATED`, `MULTIPLIED` (a ligature's glyph, one of a
    /// multiple substitution's).
    pub done: u8,
    /// The shaper's own: Indic's category and position of its character.
    pub cat: u8,
    pub ipos: u8,
    /// Its character is a letter, a mark or a format character (`ucd::letter_mark_or_format`).
    pub letter: bool,
    /// Its character's (modified) combining class, and whether it is a combining mark (Mn, Mc, Me): for
    /// placing marks by their boxes when the font has no GPOS.
    pub cc: u8,
    pub umark: bool,
    /// Its character is a nonspacing mark (General_Category Mn).
    pub mn: bool,
}

pub const SUBSTITUTED: u8 = 1;
pub const LIGATED: u8 = 2;
pub const MULTIPLIED: u8 = 4;

/// A default ignorable character: skipped over while matching, hidden at the end.
pub const IGN_DEFAULT: u8 = 1;
/// ... and it is ZWNJ, ZWJ, or one GSUB still sees (Mongolian's variation selectors, tags, CGJ).
pub const IGN_ZWNJ: u8 = 2;
pub const IGN_ZWJ: u8 = 4;
pub const IGN_HIDDEN: u8 = 8;

/// How a feature's lookups apply (HarfBuzz's feature flags): the glyphs it is on (`Info::mask` bits;
/// `u32::MAX` all), whether ZWJ and ZWNJ are passed over by themselves, whether matching stays in one
/// syllable.
#[derive(Debug, Clone, Copy)]
pub struct Feat {
    pub mask: u32,
    pub auto_zwj: bool,
    pub auto_zwnj: bool,
    pub per_syllable: bool,
}

impl Default for Feat {
    fn default() -> Feat {
        Feat { mask: u32::MAX, auto_zwj: true, auto_zwnj: true, per_syllable: false }
    }
}

/// Features looked for in the whole feature list when the language system has none (HarfBuzz's
/// F_GLOBAL_SEARCH, which it gives `vert` alone).
const GLOBAL_SEARCH: [[u8; 4]; 1] = [*b"vert"];

/// A glyph's placement, in font units.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pos {
    pub x_adv: i32,
    pub y_adv: i32,
    pub x_off: i32,
    pub y_off: i32,
    /// Attached to an earlier glyph: (its index, dx, dy) from that glyph's origin.
    pub attach: Option<(usize, i32, i32)>,
    /// Joined by cursive attachment (GPOS 3) to this glyph: its y offset rides on that glyph's.
    pub cursive: Option<usize>,
    /// A mark placed by its box on its base's (no GPOS): top to bottom its offset already stands
    /// from its base's vertical origin, and no origin of its own is taken away (as HarfBuzz).
    pub boxed: bool,
}

pub fn coverage(t: &[u8], g: u16) -> Option<usize> {
    let n = u16be(t, 2) as usize;
    let body = t.get(4..).unwrap_or(&[]);
    match u16be(t, 0) {
        1 => {
            // the glyphs, as many as the table holds, sorted: found by halves
            let (a, _) = body.as_chunks::<2>();
            a[..n.min(a.len())].binary_search_by(|e| u16::from_be_bytes(*e).cmp(&g)).ok()
        }
        2 => {
            // ranges (start, end, first index), sorted: the first ending at or after g
            let (r, _) = body.as_chunks::<6>();
            let r = &r[..n.min(r.len())];
            let e = r.get(r.partition_point(|e| u16::from_be_bytes([e[2], e[3]]) < g))?;
            let start = u16::from_be_bytes([e[0], e[1]]);
            (g >= start).then(|| u16::from_be_bytes([e[4], e[5]]) as usize + (g - start) as usize)
        }
        _ => None,
    }
}

pub fn class_of(t: &[u8], g: u16) -> u16 {
    match u16be(t, 0) {
        1 => {
            let (start, n) = (u16be(t, 2), u16be(t, 4));
            if g >= start && g - start < n {
                u16be(t, 6 + (g - start) as usize * 2)
            } else {
                0
            }
        }
        2 => {
            // ranges (start, end, class), sorted: the first ending at or after g
            let n = u16be(t, 2) as usize;
            let (r, _) = t.get(4..).unwrap_or(&[]).as_chunks::<6>();
            let r = &r[..n.min(r.len())];
            match r.get(r.partition_point(|e| u16::from_be_bytes([e[2], e[3]]) < g)) {
                Some(e) if g >= u16::from_be_bytes([e[0], e[1]]) => u16::from_be_bytes([e[4], e[5]]),
                _ => 0,
            }
        }
        _ => 0,
    }
}

/// GDEF: glyph classes, mark attachment classes, mark glyph sets.
#[derive(Clone, Copy)]
pub struct Gdef<'a>(pub &'a [u8]);

impl Gdef<'_> {
    pub fn class(&self, g: u16) -> u16 {
        let o = u16be(self.0, 4) as usize;
        if o == 0 { 0 } else { class_of(from(self.0, o), g) }
    }
    pub(crate) fn attach_class(&self, g: u16) -> u16 {
        let o = u16be(self.0, 10) as usize;
        if o == 0 { 0 } else { class_of(from(self.0, o), g) }
    }
    /// The item variation store (GDEF 1.3).
    fn store(&self) -> Option<crate::var::Store<'_>> {
        if u32be(self.0, 0) < 0x0001_0003 {
            return None;
        }
        let o = u32be(self.0, 14) as usize;
        (o != 0).then(|| crate::var::Store(from(self.0, o)))
    }
    fn in_set(&self, set: u16, g: u16) -> bool {
        if u32be(self.0, 0) < 0x0001_0002 {
            return false;
        }
        let o = u16be(self.0, 12) as usize;
        if o == 0 {
            return false;
        }
        let sets = from(self.0, o);
        if set >= u16be(sets, 2) {
            return false;
        }
        coverage(from(sets, u32be(sets, 4 + set as usize * 4) as usize), g).is_some()
    }
}

/// A lookup, extension subtables already followed.
pub struct Lookup<'a> {
    pub kind: u16,
    flag: u16,
    filter: u16,
    /// The table the subtables' offsets count from.
    t: &'a [u8],
    /// Its subtables: read once for the font, with digests and coverage tables, or read now (each
    /// digest everything, no tables).
    subs: std::borrow::Cow<'a, [Sub]>,
    /// The coverage tables of the subtables (`Sub::dense`).
    pool: &'a [u16],
}

/// A coverage as a table indexed by glyph (`dense`): index `g - lo` holds the coverage index, or
/// `u16::MAX` for a glyph not covered. Empty: not made, the coverage itself is searched.
#[derive(Clone, Copy, Default)]
pub(crate) struct Dense<'a> {
    lo: u16,
    idx: &'a [u16],
}

impl Dense<'_> {
    /// The coverage index of `g` in the coverage `t` (whose table this is, when there is one).
    #[inline]
    fn find(self, t: &[u8], g: u16) -> Option<usize> {
        if self.idx.is_empty() {
            return coverage(t, g);
        }
        match self.idx.get(g.wrapping_sub(self.lo) as usize) {
            Some(&k) if k != u16::MAX => Some(k as usize),
            _ => None,
        }
    }

    /// The coverage index of `g` in the coverage at offset `at` of subtable `s` (whose table this is,
    /// when there is one: then the subtable is not read).
    #[inline]
    fn find_at(self, s: &[u8], at: usize, g: u16) -> Option<usize> {
        if self.idx.is_empty() {
            return coverage(from(s, u16be(s, at) as usize), g);
        }
        match self.idx.get(g.wrapping_sub(self.lo) as usize) {
            Some(&k) if k != u16::MAX => Some(k as usize),
            _ => None,
        }
    }

    /// The class of `g` in the class definitions at offset `at` of subtable `s`, as `find_at`.
    #[inline]
    fn class_at(self, s: &[u8], at: usize, g: u16) -> u16 {
        if self.idx.is_empty() {
            return class_of(from(s, u16be(s, at) as usize), g);
        }
        self.idx.get(g.wrapping_sub(self.lo) as usize).copied().unwrap_or(0)
    }

    /// The class of `g` in the class definitions `t` (whose table this is, when there is one).
    #[cfg(test)]
    fn class(self, t: &[u8], g: u16) -> u16 {
        if self.idx.is_empty() {
            return class_of(t, g);
        }
        self.idx.get(g.wrapping_sub(self.lo) as usize).copied().unwrap_or(0)
    }
}

/// The widest coverage or class definition made a table (glyphs from the first to the last), and the
/// most entries of all a GSUB's or GPOS's tables together: four for each byte of the table, at least
/// `DENSE_LEAST` (a small table's marks need them all) and at most `DENSE_ALL` (512 KB).
const DENSE_SPAN: usize = 8192;
const DENSE_LEAST: usize = 1 << 16;
const DENSE_ALL: usize = 1 << 18;

/// Coverage `t` as a table (`Dense`) appended to `pool`: (lo, len, start), or None when it is not well
/// formed (glyphs or ranges not strictly rising), spans more than `DENSE_SPAN` glyphs, or the pool would
/// pass `room` entries. A well-formed coverage's table answers every glyph as the binary search over it
/// does.
fn make_dense(t: &[u8], pool: &mut Vec<u16>, room: usize, work: &mut usize) -> Option<(u16, u16, u32)> {
    let n = u16be(t, 2) as usize;
    let mut set: Vec<(u16, u16, usize)> = Vec::new(); // (first, last, index of first)
    match u16be(t, 0) {
        1 => {
            let n = n.min(t.len().saturating_sub(4) / 2);
            for k in 0..n {
                let g = u16be(t, 4 + k * 2);
                set.push((g, g, k));
            }
        }
        2 => set = ranges(t)?,
        _ => return None,
    }
    // an index past u16 (a lying count) cannot be kept: searched instead
    if set.iter().any(|&(a, b, i)| i + (b - a) as usize >= u16::MAX as usize) {
        return None;
    }
    fill(&set, u16::MAX, |(a, _, i), g| (i + (g - a) as usize) as u16, pool, room, work)
}

/// Class definitions `t` of format 2 as a table (`Dense::class`), as `make_dense` (format 1 is a table
/// already, read as it is).
fn make_dense_classes(t: &[u8], pool: &mut Vec<u16>, room: usize, work: &mut usize) -> Option<(u16, u16, u32)> {
    if u16be(t, 0) != 2 {
        return None;
    }
    fill(&ranges(t)?, 0, |(_, _, class), _| class as u16, pool, room, work)
}

/// The ranges (first, last, value) of a coverage or class definitions of format 2, as many as the table
/// holds; None when one runs backwards.
fn ranges(t: &[u8]) -> Option<Vec<(u16, u16, usize)>> {
    let n = (u16be(t, 2) as usize).min(t.len().saturating_sub(4) / 6);
    (0..n)
        .map(|k| {
            let (a, b, v) = (u16be(t, 4 + k * 6), u16be(t, 6 + k * 6), u16be(t, 8 + k * 6) as usize);
            (a <= b).then_some((a, b, v))
        })
        .collect()
}

/// The table of `set` (rising, not overlapping: else None) in `pool`, `none` for the glyphs between.
fn fill(set: &[(u16, u16, usize)], none: u16, value: impl Fn((u16, u16, usize), u16) -> u16, pool: &mut Vec<u16>, room: usize, work: &mut usize) -> Option<(u16, u16, u32)> {
    // rising first, so the last ends after the first starts
    if set.windows(2).any(|w| w[1].0 <= w[0].1) {
        return None;
    }
    let (&(lo, _, _), &(_, hi, _)) = (set.first()?, set.last()?);
    let span = (hi - lo) as usize + 1;
    if span > DENSE_SPAN || pool.len() + span > room || *work < span {
        return None;
    }
    *work -= span;
    let start = pool.len();
    pool.resize(start + span, none);
    for &r in set {
        for g in r.0..=r.1 {
            pool[start + (g - lo) as usize] = value(r, g);
        }
    }
    Some((lo, span as u16, start as u32))
}

/// One subtable of a lookup: where it is in the table (after an extension), and the glyphs it can start at.
#[derive(Debug, Clone, Copy)]
pub struct Sub {
    /// Where it is in the table (u32::MAX: nowhere, read as empty).
    off: u32,
    digest: Digest,
    /// The coverage at offset 2 and, for mark attachment, the one at 4 (the bases'), or for pairs of
    /// format 2 their two class definitions (at 8 and 10, the second here third), as tables in the
    /// lookup's pool: (lo, len, start); len 0 none.
    dense: [(u16, u16, u32); 3],
}

impl<'a> Lookup<'a> {
    /// The subtables.
    fn subtables(&self) -> impl Iterator<Item = &'a [u8]> + '_ {
        self.subs.iter().map(|sub| from(self.t, sub.off as usize))
    }

    /// Subtable `sub`'s data.
    #[inline]
    fn data(&self, sub: &Sub) -> &'a [u8] {
        from(self.t, sub.off as usize)
    }

    /// Subtable `sub`'s coverage table `k` (`Sub::dense`; none: empty).
    #[inline]
    fn dense(&self, sub: &Sub, k: usize) -> Dense<'a> {
        let (lo, len, at) = sub.dense[k];
        Dense { lo, idx: self.pool.get(at as usize..at as usize + len as usize).unwrap_or(&[]) }
    }
}

/// A lookup read once for a font (`lookup_infos`): its kind, flags, digest and subtables.
#[derive(Debug, Clone)]
pub struct LookupInfo {
    kind: u16,
    flag: u16,
    filter: u16,
    digest: Digest,
    /// For mark attachment, the glyphs a mark can attach to (the union of the bases', ligatures' or
    /// marks' coverages at 4): a run with none of them has nothing for the lookup to do. Everything for
    /// other kinds.
    second: Digest,
    subs: Vec<Sub>,
    /// The coverage tables of its subtables (`Sub::dense`).
    pool: Box<[u16]>,
}

/// GSUB or GPOS.
pub struct Table<'a> {
    t: &'a [u8],
    gdef: Gdef<'a>,
    gpos: bool,
    /// What one shaping may still do: lookup steps left, and the most glyphs the buffer may
    /// grow to. Set from the first buffer seen (`budget`); a broken font whose lookups nest or
    /// multiply without end stops here instead of running for ever (found by phai-fuzz).
    ops: std::cell::Cell<usize>,
    max_len: std::cell::Cell<usize>,
    /// The alternate an alternate substitution takes (the feature's value, 1 the first).
    alt: std::cell::Cell<u32>,
    /// The run goes right to left (cursive attachment adjusts the other side).
    rtl: bool,
    /// The last ligature id given.
    lig_ids: std::cell::Cell<u16>,
    /// Where a pair that applied leaves the lookup to go on (`usize::MAX`: the next glyph): its second
    /// glyph, or the one after when the pair moved that one too, as HarfBuzz (a second glyph moved is not
    /// the first of another pair).
    resume: std::cell::Cell<usize>,
    /// The feature being applied, and the syllable of the glyph its lookup started at (0: any).
    feat: std::cell::Cell<Feat>,
    syl: std::cell::Cell<u8>,
    /// A variable font's instance (normalized, `fvar`'s order; empty: the default instance).
    coords: &'a [i16],
    /// Each lookup read once (`lookup_infos`; empty or None: read when asked, every subtable tried).
    infos: &'a [Option<LookupInfo>],
    /// GDEF's classes of each glyph (`Font::gdef_classes`; empty: asked of GDEF).
    classes: &'a [[u8; 2]],
}

/// Which glyphs a set may hold, as HarfBuzz's set digest: three 64-bit masks over the glyph id shifted by
/// 4, 0 and 9 bits; a glyph whose three bits are all set may be in it, any other is surely not. Made
/// from the coverage tables, asked before a lookup is tried, so most are passed over at once.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Digest([u64; 3]);

const DIGEST_SHIFTS: [u32; 3] = [4, 0, 9];

impl Digest {
    /// Everything (a table that could not be read).
    pub const ALL: Digest = Digest([u64::MAX; 3]);

    pub fn add(&mut self, g: u16) {
        for (m, s) in self.0.iter_mut().zip(DIGEST_SHIFTS) {
            *m |= 1u64 << ((g as u32 >> s) & 63);
        }
    }

    /// Glyphs `a` to `b` (inclusive).
    pub fn add_range(&mut self, a: u16, b: u16) {
        if b < a {
            return;
        }
        for (m, s) in self.0.iter_mut().zip(DIGEST_SHIFTS) {
            let (lo, hi) = (a as u32 >> s, b as u32 >> s);
            if hi - lo >= 63 {
                *m = u64::MAX;
            } else {
                let (lo, hi) = (lo & 63, hi & 63);
                // the bits from lo to hi, around the end of the mask when hi < lo
                let upto = |k: u32| if k == 63 { u64::MAX } else { (1u64 << (k + 1)) - 1 };
                *m |= if lo <= hi { upto(hi) & !((1u64 << lo) - 1) } else { upto(hi) | !((1u64 << lo) - 1) };
            }
        }
    }

    pub fn may_have(&self, g: u16) -> bool {
        self.0.iter().zip(DIGEST_SHIFTS).all(|(m, s)| m & (1u64 << ((g as u32 >> s) & 63)) != 0)
    }

    /// Whether the two may hold a glyph in common.
    pub fn may_meet(&self, o: &Digest) -> bool {
        self.0.iter().zip(o.0).all(|(a, b)| a & b != 0)
    }

    pub fn union(&mut self, o: &Digest) {
        for (a, b) in self.0.iter_mut().zip(o.0) {
            *a |= b;
        }
    }

    /// A coverage table's glyphs (formats 1 and 2); everything for another format.
    fn add_coverage(&mut self, t: &[u8], work: &mut usize) {
        let n = u16be(t, 2) as usize;
        match u16be(t, 0) {
            1 => {
                let n = n.min(t.len().saturating_sub(4) / 2);
                *work = work.saturating_sub(n);
                for k in 0..n {
                    self.add(u16be(t, 4 + k * 2));
                }
            }
            2 => {
                let n = n.min(t.len().saturating_sub(4) / 6);
                *work = work.saturating_sub(n);
                for k in 0..n {
                    self.add_range(u16be(t, 4 + k * 6), u16be(t, 6 + k * 6));
                }
            }
            _ => *self = Digest::ALL,
        }
    }
}

/// For tests: every coverage table made for `t`'s lookups answers every glyph as the search over the
/// coverage itself; the number of tables checked.
#[cfg(test)]
pub(crate) fn check_dense(t: &[u8], gpos: bool) -> usize {
    let mut n = 0;
    for info in lookup_infos(t, gpos).iter().flatten() {
        for sub in &info.subs {
            let s = from(t, sub.off as usize);
            for (k, &(lo, len, at)) in sub.dense.iter().enumerate() {
                if len == 0 {
                    continue;
                }
                let d = Dense { lo, idx: &info.pool[at as usize..at as usize + len as usize] };
                // its span and a little either side (past those both say no), and the ends
                let span = lo.saturating_sub(3)..=lo.saturating_add(len).saturating_add(3);
                // a pair table of format 2 keeps its class definitions second and third
                if gpos && info.kind == 2 && u16be(s, 0) == 2 && k > 0 {
                    let cd = from(s, u16be(s, if k == 1 { 8 } else { 10 }) as usize);
                    for g in span.chain([0, u16::MAX]) {
                        assert_eq!(d.class(cd, g), class_of(cd, g), "glyph {g}");
                    }
                } else {
                    let cov = from(s, u16be(s, 2 + k * 2) as usize);
                    for g in span.chain([0, u16::MAX]) {
                        assert_eq!(d.find(cov, g), coverage(cov, g), "glyph {g}");
                    }
                }
                n += 1;
            }
        }
    }
    n
}

/// For tests: the table `make_dense_classes` makes of class definitions `t`, asked for every glyph.
#[cfg(test)]
pub(crate) fn dense_classes_of(t: &[u8]) -> Option<Vec<u16>> {
    let mut pool = vec![];
    let (lo, len, at) = make_dense_classes(t, &mut pool, DENSE_ALL, &mut usize::MAX.clone())?;
    let d = Dense { lo, idx: &pool[at as usize..at as usize + len as usize] };
    Some((0..=u16::MAX).map(|g| d.class(t, g)).collect())
}

/// For tests: the table `make_dense` makes of coverage `t` (empty: none), searched for every glyph.
#[cfg(test)]
pub(crate) fn dense_of(t: &[u8]) -> Option<Vec<Option<usize>>> {
    let mut pool = vec![];
    let (lo, len, at) = make_dense(t, &mut pool, DENSE_ALL, &mut usize::MAX.clone())?;
    let d = Dense { lo, idx: &pool[at as usize..at as usize + len as usize] };
    Some((0..=u16::MAX).map(|g| d.find(t, g)).collect())
}

/// Each lookup of a GSUB or GPOS table read once: its subtables (extensions followed) and the glyphs
/// each can start at (its coverage; a context's first input coverage), the lookup's digest their union.
/// What cannot be read is everything. Past a budget of work proportional to the table's size (a hostile
/// font sharing one huge coverage, or one lookup's thousands of subtables, between thousands of
/// lookups), the lookups left are None: read when asked, as without this.
pub fn lookup_infos(t: &[u8], gpos: bool) -> Vec<Option<LookupInfo>> {
    let ll = from(t, u16be(t, 8) as usize);
    let n = (u16be(ll, 0) as usize).min(ll.len().saturating_sub(2) / 2);
    let mut work = t.len().max(1 << 16) * 4;
    let ext = if gpos { 9 } else { 7 };
    let (context, chained) = if gpos { (7, 8) } else { (5, 6) };
    let base = ll.as_ptr() as usize - t.as_ptr() as usize;
    let mut out = Vec::with_capacity(n);
    let mut dense_all = 0usize;
    for i in 0..n {
        let lo = u16be(ll, 2 + i * 2) as usize;
        let l = from(ll, lo);
        let (mut kind, flag, listed) = (u16be(l, 0), u16be(l, 2), u16be(l, 4) as usize);
        let filter = if flag & 0x10 != 0 { u16be(l, 6 + listed * 2) } else { 0 };
        // offsets past the lookup's end are not read (`lookup` reads them as 0: the lookup itself)
        let subs = listed.min(l.len().saturating_sub(6) / 2);
        if work < subs + 1 {
            work = 0;
            out.push(None);
            continue;
        }
        work -= subs + 1;
        let is_ext = kind == ext;
        let mut info = LookupInfo { kind, flag, filter, digest: Digest::default(), second: Digest::default(), subs: Vec::with_capacity(subs), pool: Box::new([]) };
        let mut pool = Vec::new();
        for k in 0..subs {
            let mut off = base + lo + u16be(l, 6 + k * 2) as usize;
            let mut real = kind;
            if is_ext {
                let e = from(t, off);
                real = u16be(e, 2);
                off = off.saturating_add(u32be(e, 4) as usize);
                if k == 0 {
                    kind = real;
                    info.kind = real;
                } else if real != kind {
                    continue; // as `lookup`: the spec says they are all one kind
                }
            }
            if off > t.len() || off > u32::MAX as usize {
                continue;
            }
            let s = from(t, off);
            let cov = match (real, u16be(s, 0)) {
                (k, 3) if k == context => u16be(s, 6),
                (k, 3) if k == chained => u16be(s, 6 + u16be(s, 2) as usize * 2),
                (k, 1 | 2) if (1..=8).contains(&k) && k != ext => u16be(s, 2),
                _ => 0,
            };
            let mut d = Digest::default();
            if cov == 0 || work == 0 {
                d = Digest::ALL;
            } else {
                d.add_coverage(from(s, cov as usize), &mut work);
            }
            info.digest.union(&d);
            if gpos && (4..=6).contains(&real) && work > 0 {
                let mut d2 = Digest::default();
                d2.add_coverage(from(s, u16be(s, 4) as usize), &mut work);
                info.second.union(&d2);
            } else {
                info.second = Digest::ALL;
            }
            // the coverages read at every glyph as tables: the first (at 2) of the kinds that have it there,
            // and the bases' (at 4) of mark attachment
            let mut dense = [(0, 0, 0); 3];
            let first_at_2 = match (real, u16be(s, 0)) {
                (k, 3) if k == context || k == chained => false,
                (k, 1 | 2) if k == context || k == chained => true,
                (k, _) => (1..=if gpos { 6 } else { 4 }).contains(&k),
            };
            let room = (t.len().saturating_mul(4)).clamp(DENSE_LEAST, DENSE_ALL).saturating_sub(dense_all);
            if first_at_2 {
                if let Some(d) = make_dense(from(s, u16be(s, 2) as usize), &mut pool, room, &mut work) {
                    dense[0] = d;
                }
                if gpos && (4..=6).contains(&real) {
                    if let Some(d) = make_dense(from(s, u16be(s, 4) as usize), &mut pool, room, &mut work) {
                        dense[1] = d;
                    }
                }
                if gpos && real == 2 && u16be(s, 0) == 2 {
                    for (k, at) in [(1, 8), (2, 10)] {
                        if let Some(d) = make_dense_classes(from(s, u16be(s, at) as usize), &mut pool, room, &mut work) {
                            dense[k] = d;
                        }
                    }
                }
            }
            info.subs.push(Sub { off: off as u32, digest: d, dense });
        }
        dense_all += pool.len();
        info.pool = pool.into_boxed_slice();
        out.push(Some(info));
    }
    out
}

/// The digest of the glyphs in `buf`.
pub(crate) fn buffer_digest(buf: &[Info]) -> Digest {
    let mut d = Digest::default();
    for g in buf {
        d.add(g.id);
    }
    d
}

/// Steps and growth one shaping may take per glyph of text, and at least (the factors HarfBuzz
/// settled on: far past what any real font needs).
const OPS_PER_GLYPH: usize = 1024;
const LEN_PER_GLYPH: usize = 64;
const LEAST: usize = 16384;

impl<'a> Table<'a> {
    pub fn new(t: &'a [u8], gdef: &'a [u8], gpos: bool) -> Table<'a> {
        Table { t, gdef: Gdef(gdef), gpos, ops: std::cell::Cell::new(usize::MAX), max_len: std::cell::Cell::new(usize::MAX), alt: std::cell::Cell::new(1), rtl: false, lig_ids: std::cell::Cell::new(0), resume: std::cell::Cell::new(usize::MAX), feat: std::cell::Cell::new(Feat::default()), syl: std::cell::Cell::new(0), coords: &[], infos: &[], classes: &[] }
    }

    /// At a variable font's instance: its feature variations, and GPOS's deltas from GDEF's item
    /// variation store.
    /// With each lookup read once (`Font::lookups`): lookups and subtables passed over for the glyphs
    /// they cannot apply to. `infos` must have been read from this same table.
    pub fn with_lookups(mut self, infos: &'a [Option<LookupInfo>]) -> Self {
        self.infos = infos;
        self
    }

    /// With GDEF's classes of each glyph read once (`Font::gdef_classes`, from this table's GDEF).
    pub fn with_classes(mut self, classes: &'a [[u8; 2]]) -> Self {
        self.classes = classes;
        self
    }

    /// GDEF's glyph class of `g`.
    fn glyph_class(&self, g: u16) -> u16 {
        match self.classes.get(g as usize) {
            Some(&[c, _]) if c != 255 => c as u16,
            _ => self.gdef.class(g),
        }
    }

    /// GDEF's mark attachment class of `g`.
    fn mark_class(&self, g: u16) -> u16 {
        match self.classes.get(g as usize) {
            Some(&[_, c]) if c != 255 => c as u16,
            _ => self.gdef.attach_class(g),
        }
    }

    /// Whether lookup `li` may apply to glyphs whose digest is `held`: asked before calling
    /// `substitute_in` or `position_in`, so the many lookups with none of a short run's glyphs cost one
    /// test each.
    #[inline]
    pub fn may_apply(&self, li: u16, held: &Digest) -> bool {
        match self.infos.get(li as usize) {
            Some(Some(l)) => l.digest.may_meet(held) && l.second.may_meet(held),
            _ => true,
        }
    }

    /// The digest of lookup `li` (everything when it was not read before).
    #[inline]
    fn digest(&self, li: u16) -> Digest {
        match self.infos.get(li as usize) {
            Some(Some(l)) => l.digest,
            _ => Digest::ALL,
        }
    }

    pub fn with_coords(mut self, coords: &'a [i16]) -> Self {
        self.coords = coords;
        self
    }

    /// The delta of a ValueRecord's or an anchor's device offset `o` (from `base`), in font units: only
    /// a VariationIndex table moves anything (device tables are for hinting, which shaping does not do).
    fn var_delta(&self, base: &[u8], o: usize) -> f32 {
        if o == 0 || self.coords.is_empty() {
            return 0.0;
        }
        let d = from(base, o);
        if u16be(d, 4) != 0x8000 {
            return 0.0;
        }
        match self.gdef.store() {
            Some(st) => crate::var::to_f32(st.delta(u16be(d, 0), u16be(d, 2), self.coords)),
            None => 0.0,
        }
    }

    /// A run right to left.
    pub fn right_to_left(mut self, rtl: bool) -> Self {
        self.rtl = rtl;
        self
    }

    /// The limits set from the text's glyphs, the first time a buffer is seen.
    fn budget(&self, glyphs: usize) {
        if self.ops.get() == usize::MAX {
            self.ops.set((glyphs * OPS_PER_GLYPH).max(LEAST));
            self.max_len.set((glyphs * LEN_PER_GLYPH).max(LEAST));
        }
    }

    /// One lookup step taken; false when none is left.
    #[inline]
    fn step(&self) -> bool {
        let n = self.ops.get();
        if n == 0 || n == usize::MAX {
            return n == usize::MAX;
        }
        self.ops.set(n - 1);
        true
    }

    /// The lookups that the `features` of `script` (or DFLT, or the first script) use, in the
    /// order the lookup list gives them.
    pub fn lookups(&self, script: &[u8; 4], features: &[&[u8; 4]]) -> Vec<u16> {
        let f: Vec<([u8; 4], u32)> = features.iter().map(|t| (**t, 1)).collect();
        self.lookups_for(&[*script], None, &f).into_iter().map(|l| l.0).collect()
    }

    /// The lookups that `features` use (each with its value: 1 on, n the n-th alternate) in the first of
    /// `scripts` the font has (else DFLT, dflt, `latn`; else none), language system `lang` when the
    /// script has it (else its default), in the order the lookup list gives them. A feature asked
    /// twice takes the last value; value 0 is off.
    pub fn lookups_for(&self, scripts: &[[u8; 4]], lang: Option<[u8; 4]>, features: &[([u8; 4], u32)]) -> Vec<(u16, u32)> {
        self.lookups_with(scripts, lang, features, true)
    }

    /// `lookups_for`, the language system's required feature taken (`required`) or not: a staged plan
    /// takes it once, in its first stage.
    pub fn lookups_with(&self, scripts: &[[u8; 4]], lang: Option<[u8; 4]>, features: &[([u8; 4], u32)], required: bool) -> Vec<(u16, u32)> {
        let fl = from(self.t, u16be(self.t, 6) as usize);
        let ls = self.langsys(scripts, lang).unwrap_or(&[]);
        let mut idx: Vec<u16> = (0..u16be(ls, 4) as usize).map(|i| u16be(ls, 6 + i * 2)).collect();
        let req = if required && ls.len() >= 4 { u16be(ls, 2) } else { 0xFFFF };
        if req != 0xFFFF {
            idx.push(req);
        }
        // `vert` wanted anywhere in the font: when the language system (or the script) has none, the
        // first `vert` of the feature list, under whatever script it is listed or under none (HarfBuzz's
        // global search, for fonts that list it under one script alone)
        for tag in GLOBAL_SEARCH {
            let wanted = features.iter().rev().find(|f| f.0 == tag).is_some_and(|f| f.1 != 0);
            let tag_of = |fi: u16| fl.get(2 + fi as usize * 6..6 + fi as usize * 6);
            if wanted && !idx.iter().any(|&fi| tag_of(fi) == Some(&tag[..])) {
                if let Some(fi) = (0..u16be(fl, 0)).find(|&fi| tag_of(fi) == Some(&tag[..])) {
                    idx.push(fi);
                }
            }
        }
        // each feature, and each feature table, read once: a broken font may name one feature
        // 65535 times or point every feature at one long table (found by phai-fuzz), so the work
        // stays within the table's own bytes
        let mut seen_feature = std::collections::HashSet::new();
        let mut seen_table = std::collections::HashSet::new();
        let mut wanted: std::collections::BTreeMap<u16, u32> = std::collections::BTreeMap::new();
        let swapped = self.feature_variations(self.coords);
        for fi in idx {
            if !seen_feature.insert(fi) {
                continue;
            }
            let r = 2 + fi as usize * 6;
            let Some(tag) = fl.get(r..r + 4) else { continue };
            let value = if req == fi { 1 } else { features.iter().rev().find(|f| &f.0[..] == tag).map(|f| f.1).unwrap_or(0) };
            if value == 0 {
                continue;
            }
            let off = u16be(fl, r + 4) as usize;
            let ft = match swapped.iter().find(|s| s.0 == fi) {
                Some(s) => s.1,
                None => from(fl, off),
            };
            if !seen_table.insert(ft.as_ptr() as usize) {
                continue;
            }
            for k in 0..u16be(ft, 2) as usize {
                let w = wanted.entry(u16be(ft, 4 + k * 2)).or_insert(0);
                *w = (*w).max(value);
            }
        }
        wanted.into_iter().collect()
    }


    /// FeatureVariations (GSUB and GPOS 1.1): the feature tables a variable font's instance takes in place
    /// of the default ones. `coords` are the instance's normalized coordinates (F2Dot14, by axis; missing
    /// ones 0: the default instance). The first record whose conditions all hold wins.
    fn feature_variations(&self, coords: &[i16]) -> Vec<(u16, &'a [u8])> {
        if u16be(self.t, 0) != 1 || u16be(self.t, 2) < 1 {
            return vec![];
        }
        let fv = u32be(self.t, 10) as usize;
        if fv == 0 {
            return vec![];
        }
        let v = from(self.t, fv);
        // records at most as many as the table can hold (8 bytes each)
        let n = (u32be(v, 4) as usize).min(v.len() / 8);
        for k in 0..n {
            let (cs, fs) = (u32be(v, 8 + k * 8) as usize, u32be(v, 12 + k * 8) as usize);
            let holds = cs == 0 || {
                let c = from(v, cs);
                (0..u16be(c, 0) as usize).all(|j| {
                    let t = from(c, u32be(c, 2 + 4 * j) as usize);
                    // format 1: an axis's range; another format is not understood, so not met
                    let at = coords.get(u16be(t, 2) as usize).copied().unwrap_or(0);
                    u16be(t, 0) == 1 && i16be(t, 4) <= at && at <= i16be(t, 6)
                })
            };
            if !holds {
                continue;
            }
            if fs == 0 {
                return vec![];
            }
            let st = from(v, fs);
            return (0..u16be(st, 4) as usize).map(|j| (u16be(st, 6 + 6 * j), from(st, u32be(st, 8 + 6 * j) as usize))).collect();
        }
        vec![]
    }

    pub fn lookup(&self, i: u16) -> Option<Lookup<'a>> {
        if let Some(Some(l)) = self.infos.get(i as usize) {
            // the steps reading it would have taken, so a broken font's budget runs out as before
            let n = self.ops.get();
            if n != usize::MAX {
                self.ops.set(n.saturating_sub(l.subs.len()));
            }
            return Some(Lookup { kind: l.kind, flag: l.flag, filter: l.filter, t: self.t, subs: std::borrow::Cow::Borrowed(&l.subs), pool: &l.pool });
        }
        let ll = from(self.t, u16be(self.t, 8) as usize);
        if i >= u16be(ll, 0) {
            return None;
        }
        let l = from(ll, u16be(ll, 2 + i as usize * 2) as usize);
        let (mut kind, flag, n) = (u16be(l, 0), u16be(l, 2), u16be(l, 4) as usize);
        let filter = if flag & 0x10 != 0 { u16be(l, 6 + n * 2) } else { 0 };
        // an extension lookup (GPOS 9, GSUB 7): every subtable is one, each pointing at a subtable
        // of the real kind (Cambria's kerning is three of them: the second and third were read as
        // pair tables before, and their pairs lost)
        let is_ext = kind == if self.gpos { 9 } else { 7 };
        let mut subs = Vec::new();
        for k in 0..n {
            // each subtable read is a step too: a broken font may list 65535 of them
            if !self.step() {
                break;
            }
            let mut s = from(l, u16be(l, 6 + k * 2) as usize);
            if is_ext {
                let real = u16be(s, 2);
                s = from(s, u32be(s, 4) as usize);
                if k == 0 {
                    kind = real;
                } else if real != kind {
                    continue; // the spec says they are all one kind; one that is not is left out
                }
            }
            // as an offset into the table (`from` gives every subtable up to the table's end)
            let off = if s.is_empty() { u32::MAX } else { (s.as_ptr() as usize - self.t.as_ptr() as usize) as u32 };
            subs.push(Sub { off, digest: Digest::ALL, dense: [(0, 0, 0); 3] });
        }
        Some(Lookup { kind, flag, filter, t: self.t, subs: std::borrow::Cow::Owned(subs), pool: &[] })
    }

    /// Whether a glyph is passed over while matching after (or before) the first: 2 yes (the lookup's
    /// flags leave it out), 1 maybe (an invisible character: taken if it is the one wanted), 0 no.
    /// `context`: the backtrack or lookahead, where ZWJ (and with auto ZWNJ, ZWNJ) are passed over too.
    #[inline]
    fn may_skip(&self, l: &Lookup, g: &Info, context: bool) -> u8 {
        if self.skip_props(l, g) {
            return 2;
        }
        if g.ign & IGN_DEFAULT != 0 {
            let f = self.feat.get();
            let zwnj = self.gpos || (context && f.auto_zwnj) || g.ign & IGN_ZWNJ == 0;
            let zwj = context || f.auto_zwj || g.ign & IGN_ZWJ == 0;
            let hidden = self.gpos || g.ign & IGN_HIDDEN == 0;
            if zwnj && zwj && hidden {
                return 1;
            }
        }
        0
    }

    /// Left out by the lookup's flags (the glyph a lookup starts at is only checked by these).
    #[inline]
    fn skip_props(&self, l: &Lookup, g: &Info) -> bool {
        // no flag that skips glyphs (bases, ligatures, marks, a mark class or set): none skipped
        if l.flag & 0xFF1E == 0 {
            return false;
        }
        // the classes base, ligature and mark (1, 2, 3) are skipped by the flag bits 2, 4 and 8: one test
        let c = g.class as u32;
        if !(1..=3).contains(&c) {
            return false;
        }
        l.flag as u32 & (1 << c) != 0
            || (c == 3 && l.flag & 0xFF00 != 0 && self.mark_class(g.id) != l.flag >> 8)
            || (c == 3 && l.flag & 0x10 != 0 && !self.gdef.in_set(l.filter, g.id))
    }

    /// The feature's glyphs: on its mask and, applied per syllable, in the first glyph's syllable.
    #[inline]
    fn on(&self, g: &Info) -> bool {
        let f = self.feat.get();
        (f.mask == u32::MAX || g.mask & f.mask != 0) && (self.syl.get() == 0 || g.syllable == self.syl.get())
    }

    /// The next (or previous) glyph from `i` that matches `want` (None: any not passed over), passing
    /// over what the lookup leaves out (HarfBuzz's skipping iterator). The input is held to the
    /// feature's glyphs; the backtrack and lookahead (`context`) are not.
    fn find(&self, l: &Lookup, buf: &[Info], mut i: usize, forward: bool, context: bool, want: Option<&dyn Fn(u16) -> bool>) -> Option<usize> {
        loop {
            if forward {
                i += 1;
                if i >= buf.len() {
                    return None;
                }
            } else {
                if i == 0 {
                    return None;
                }
                i -= 1;
            }
            let g = &buf[i];
            let skip = self.may_skip(l, g, context);
            if skip == 2 {
                continue;
            }
            let fits = context || self.on(g);
            let matched = fits && want.map_or(skip == 0, |w| w(g.id));
            if matched {
                return Some(i);
            }
            if skip == 0 {
                return None;
            }
        }
    }

    /// The next glyph the lookup does not skip (`find` forward, outside a context, any glyph): on its
    /// own for the pair and mark lookups that ask it at nearly every glyph.
    #[inline]
    fn next(&self, l: &Lookup, buf: &[Info], mut i: usize) -> Option<usize> {
        loop {
            i += 1;
            let g = buf.get(i)?;
            // skipped, or may be (an invisible glyph): passed over; any other is the one if the feature is on it
            if self.may_skip(l, g, false) == 0 {
                return self.on(g).then_some(i);
            }
        }
    }

    #[inline]
    fn prev(&self, l: &Lookup, buf: &[Info], i: usize) -> Option<usize> {
        self.find(l, buf, i, false, false, None)
    }

    /// `old` become glyph `id`: its class from GDEF (kept when GDEF has none), the rest kept.
    fn swap(&self, old: &Info, id: u16) -> Info {
        let class = if u16be(self.gdef.0, 4) == 0 { old.class } else { self.glyph_class(id) };
        Info { id, class, ign: 0, done: old.done | SUBSTITUTED, ..*old }
    }

    /// A context or chained context subtable (GSUB 5/6, GPOS 7/8, formats 1-3) at `i`: the input
    /// glyphs matched and the nested lookups to run (sequence index, lookup index).
    fn context(&self, l: &Lookup, chained: bool, s: &[u8], buf: &[Info], i: usize) -> Option<(Vec<usize>, Vec<(u16, u16)>)> {
        let fmt = u16be(s, 0);
        let g = buf[i].id;
        // reads a rule: backtrack, input (first glyph already matched), lookahead, records
        let run = |back: &dyn Fn(usize, u16) -> bool, nb: usize, input: &dyn Fn(usize, u16) -> bool, ni: usize, ahead: &dyn Fn(usize, u16) -> bool, na: usize| -> Option<Vec<usize>> {
            // matched first, the input's places kept only when the whole rule matches (most rules tried do
            // not: no allocation for them); `find` gives the same places the second time
            let mut last = i;
            for k in 1..ni {
                last = self.find(l, buf, last, true, false, Some(&|g| input(k, g)))?;
            }
            let mut j = i;
            for k in 0..nb {
                j = self.find(l, buf, j, false, true, Some(&|g| back(k, g)))?;
            }
            let mut j = last;
            for k in 0..na {
                j = self.find(l, buf, j, true, true, Some(&|g| ahead(k, g)))?;
            }
            let mut pos = Vec::with_capacity(ni.max(1));
            pos.push(i);
            for k in 1..ni {
                let j = self.find(l, buf, *pos.last()?, true, false, Some(&|g| input(k, g)))?;
                pos.push(j);
            }
            Some(pos)
        };
        let recs = |r: &[u8], n: usize| -> Vec<(u16, u16)> { (0..n).map(|k| (u16be(r, k * 4), u16be(r, k * 4 + 2))).collect() };
        match (chained, fmt) {
            (false, 1) | (false, 2) => {
                let ci = coverage(from(s, u16be(s, 2) as usize), g)?;
                let cd = from(s, u16be(s, 4) as usize);
                let set_at = if fmt == 1 { 6 + ci * 2 } else { 8 + class_of(cd, g) as usize * 2 };
                let so = u16be(s, set_at) as usize;
                if so == 0 {
                    return None;
                }
                let set = from(s, so);
                for r in 0..u16be(set, 0) as usize {
                    if !self.step() {
                        return None;
                    }
                    let rule = from(set, u16be(set, 2 + r * 2) as usize);
                    let (ni, nr) = (u16be(rule, 0) as usize, u16be(rule, 2) as usize);
                    let want = |k: usize, gg: u16| {
                        let v = u16be(rule, 4 + (k - 1) * 2);
                        if fmt == 1 { gg == v } else { class_of(cd, gg) == v }
                    };
                    if let Some(p) = run(&|_, _| true, 0, &want, ni, &|_, _| true, 0) {
                        return Some((p, recs(from(rule, 4 + (ni.max(1) - 1) * 2), nr)));
                    }
                }
                None
            }
            (false, 3) => {
                let (ni, nr) = (u16be(s, 2) as usize, u16be(s, 4) as usize);
                let cov = |k: usize, gg: u16| coverage(from(s, u16be(s, 6 + k * 2) as usize), gg).is_some();
                if !cov(0, g) {
                    return None;
                }
                let p = run(&|_, _| true, 0, &cov, ni, &|_, _| true, 0)?;
                Some((p, recs(from(s, 6 + ni * 2), nr)))
            }
            (true, 1) | (true, 2) => {
                let ci = coverage(from(s, u16be(s, 2) as usize), g)?;
                let (bcd, icd, acd) = (from(s, u16be(s, 4) as usize), from(s, u16be(s, 6) as usize), from(s, u16be(s, 8) as usize));
                let so = if fmt == 1 { u16be(s, 6 + ci * 2) } else { u16be(s, 12 + class_of(icd, g) as usize * 2) } as usize;
                if so == 0 {
                    return None;
                }
                let set = from(s, so);
                for r in 0..u16be(set, 0) as usize {
                    if !self.step() {
                        return None;
                    }
                    let rule = from(set, u16be(set, 2 + r * 2) as usize);
                    let nb = u16be(rule, 0) as usize;
                    let ib = 2 + nb * 2;
                    let ni = u16be(rule, ib) as usize;
                    let ab = ib + 2 + ni.max(1).saturating_sub(1) * 2;
                    let na = u16be(rule, ab) as usize;
                    let rb = ab + 2 + na * 2;
                    let nr = u16be(rule, rb) as usize;
                    let m = |cd: &[u8], v: u16, gg: u16| if fmt == 1 { gg == v } else { class_of(cd, gg) == v };
                    let back = |k: usize, gg: u16| m(bcd, u16be(rule, 2 + k * 2), gg);
                    let input = |k: usize, gg: u16| m(icd, u16be(rule, ib + 2 + (k - 1) * 2), gg);
                    let ahead = |k: usize, gg: u16| m(acd, u16be(rule, ab + 2 + k * 2), gg);
                    if let Some(p) = run(&back, nb, &input, ni, &ahead, na) {
                        return Some((p, recs(from(rule, rb + 2), nr)));
                    }
                }
                None
            }
            (true, 3) => {
                let nb = u16be(s, 2) as usize;
                let ib = 4 + nb * 2;
                let ni = u16be(s, ib) as usize;
                let ab = ib + 2 + ni * 2;
                let na = u16be(s, ab) as usize;
                let rb = ab + 2 + na * 2;
                let nr = u16be(s, rb) as usize;
                let cov = |at: usize, gg: u16| coverage(from(s, u16be(s, at) as usize), gg).is_some();
                if ni == 0 || !cov(ib + 2, g) {
                    return None;
                }
                let p = run(&|k, gg| cov(2 + 2 + k * 2, gg), nb, &|k, gg| cov(ib + 2 + k * 2, gg), ni, &|k, gg| cov(ab + 2 + k * 2, gg), na)?;
                Some((p, recs(from(s, rb + 2), nr)))
            }
            _ => None,
        }
    }

    /// Whether substitution lookup `li` would apply to exactly `glyphs` (HarfBuzz's `would_apply`: Indic
    /// asks whether a feature would form a reph, a below-base form...). With `zero_context`, chained rules
    /// that need a backtrack or lookahead do not count. The first glyph must be in the subtable's
    /// coverage, as the specification says (HarfBuzz asks a looser filter for formats 2 and 3: a glyph
    /// the filter lets through by chance makes it say yes where this says no).
    pub fn would_apply(&self, li: u16, glyphs: &[u16], zero_context: bool) -> bool {
        let Some(l) = self.lookup(li) else { return false };
        let Some(&g0) = glyphs.first() else { return false };
        let n = glyphs.len();
        let cov = |s: &[u8], at: usize, g: u16| coverage(from(s, u16be(s, at) as usize), g).is_some();
        let any = l.subtables().any(|s| {
            let fmt = u16be(s, 0);
            match (l.kind, fmt) {
                (1..=3, _) | (8, _) => n == 1 && cov(s, 2, g0),
                (4, _) => {
                    let Some(ci) = coverage(from(s, u16be(s, 2) as usize), g0) else { return false };
                    let set = from(s, u16be(s, 6 + ci * 2) as usize);
                    (0..u16be(set, 0) as usize).any(|k| {
                        let lig = from(set, u16be(set, 2 + k * 2) as usize);
                        u16be(lig, 2) as usize == n && (1..n).all(|c| u16be(lig, 4 + (c - 1) * 2) == glyphs[c])
                    })
                }
                (5, 1) | (5, 2) | (6, 1) | (6, 2) => {
                    let chained = l.kind == 6;
                    let set_at = match (chained, fmt) {
                        (false, 1) => coverage(from(s, u16be(s, 2) as usize), g0).map(|ci| 6 + ci * 2),
                        (false, _) => cov(s, 2, g0).then(|| 8 + class_of(from(s, u16be(s, 4) as usize), g0) as usize * 2),
                        (true, 1) => coverage(from(s, u16be(s, 2) as usize), g0).map(|ci| 6 + ci * 2),
                        (true, _) => cov(s, 2, g0).then(|| 12 + class_of(from(s, u16be(s, 6) as usize), g0) as usize * 2),
                    };
                    let Some(set_at) = set_at else { return false };
                    if set_at + 2 > s.len() || u16be(s, set_at) == 0 {
                        return false;
                    }
                    let icd = if chained { from(s, u16be(s, 6) as usize) } else { from(s, u16be(s, 4) as usize) };
                    let set = from(s, u16be(s, set_at) as usize);
                    (0..u16be(set, 0) as usize).any(|r| {
                        let rule = from(set, u16be(set, 2 + r * 2) as usize);
                        let (nb, ib) = if chained { (u16be(rule, 0) as usize, 2 + u16be(rule, 0) as usize * 2) } else { (0, 0) };
                        let ni = u16be(rule, ib) as usize;
                        let na = if chained { u16be(rule, ib + 2 + ni.saturating_sub(1) * 2) as usize } else { 0 };
                        let first = if chained { ib + 2 } else { 4 };
                        (!zero_context || (nb == 0 && na == 0))
                            && ni == n
                            && (1..n).all(|k| {
                                let v = u16be(rule, first + (k - 1) * 2);
                                if fmt == 1 { glyphs[k] == v } else { class_of(icd, glyphs[k]) == v }
                            })
                    })
                }
                (5, 3) => u16be(s, 2) as usize == n && (0..n).all(|k| cov(s, 6 + k * 2, glyphs[k])),
                (6, 3) => {
                    let nb = u16be(s, 2) as usize;
                    let ib = 4 + nb * 2;
                    let ni = u16be(s, ib) as usize;
                    let na = u16be(s, ib + 2 + ni * 2) as usize;
                    (!zero_context || (nb == 0 && na == 0)) && ni == n && (0..n).all(|k| cov(s, ib + 2 + k * 2, glyphs[k]))
                }
                _ => false,
            }
        });
        any
    }

    /// The language system the font's table has for the first of `scripts` it knows (else DFLT, dflt,
    /// `latn`; none of them: none, as HarfBuzz), language `lang` when the script has it, else its default.
    fn langsys(&self, scripts: &[[u8; 4]], lang: Option<[u8; 4]>) -> Option<&'a [u8]> {
        let sl = from(self.t, u16be(self.t, 4) as usize);
        let n = u16be(sl, 0) as usize;
        let so = scripts.iter().chain([b"DFLT", b"dflt", b"latn"]).find_map(|want| (0..n).find(|&i| sl.get(2 + i * 6..6 + i * 6) == Some(&want[..])).map(|i| u16be(sl, 6 + i * 6) as usize))?;
        let script_t = from(sl, so);
        let mut ls_off = u16be(script_t, 0) as usize;
        if let Some(lang) = lang {
            for i in 0..u16be(script_t, 2) as usize {
                if script_t.get(4 + i * 6..8 + i * 6) == Some(&lang[..]) {
                    ls_off = u16be(script_t, 8 + i * 6) as usize;
                    break;
                }
            }
        }
        (ls_off != 0).then(|| from(script_t, ls_off))
    }

    /// The language system's required feature: its tag and its lookups.
    pub fn required_feature(&self, scripts: &[[u8; 4]], lang: Option<[u8; 4]>) -> Option<([u8; 4], Vec<u16>)> {
        let fl = from(self.t, u16be(self.t, 6) as usize);
        let ls = self.langsys(scripts, lang)?;
        let req = u16be(ls, 2);
        let r = 2 + req as usize * 6;
        let tag: [u8; 4] = fl.get(r..r + 4).filter(|_| req != 0xFFFF)?.try_into().ok()?;
        Some((tag, self.lookups_with(scripts, lang, &[], true).into_iter().map(|l| l.0).collect()))
    }

    /// The language system lists a feature `tag` (with lookups or none).
    pub fn has_feature(&self, scripts: &[[u8; 4]], lang: Option<[u8; 4]>, tag: &[u8; 4]) -> bool {
        let fl = from(self.t, u16be(self.t, 6) as usize);
        let Some(ls) = self.langsys(scripts, lang) else { return false };
        (0..u16be(ls, 4) as usize).map(|i| u16be(ls, 6 + i * 2)).chain([u16be(ls, 2)]).any(|fi| fi != 0xFFFF && fl.get(2 + fi as usize * 6..6 + fi as usize * 6) == Some(&tag[..]))
    }

    /// The script tag the font's table has of `scripts` (else DFLT, `latn`), as `lookups_for` picks it;
    /// None when it falls back to the table's first script or has none.
    pub fn chosen_script(&self, scripts: &[[u8; 4]]) -> Option<[u8; 4]> {
        let sl = from(self.t, u16be(self.t, 4) as usize);
        let n = u16be(sl, 0) as usize;
        scripts.iter().chain([b"DFLT", b"dflt", b"latn"]).find(|want| (0..n).any(|i| sl.get(2 + i * 6..6 + i * 6) == Some(&want[..]))).copied()
    }

    /// Runs a substitution lookup over the whole buffer.
    pub fn substitute(&self, li: u16, buf: &mut Vec<Info>) {
        self.substitute_value(li, buf, 1, &Feat::default());
    }

    /// The same with the feature's value (an alternate substitution takes alternate `value`, counted
    /// from 1), applied as `feat` says (the glyphs it is on: Arabic's joining forms, Indic's half forms...).
    pub fn substitute_value(&self, li: u16, buf: &mut Vec<Info>, value: u32, feat: &Feat) {
        self.substitute_in(li, buf, value, feat, &mut None);
    }

    /// `substitute_value` with the buffer's digest kept between lookups: made when None, cleared when
    /// this lookup ran (its glyphs may have changed). Whoever changes `buf` otherwise clears it too.
    pub fn substitute_in(&self, li: u16, buf: &mut Vec<Info>, value: u32, feat: &Feat, held: &mut Option<Digest>) {
        self.budget(buf.len());
        let digest = self.digest(li);
        if !digest.may_meet(held.get_or_insert_with(|| buffer_digest(buf))) {
            return;
        }
        let Some(l) = self.lookup(li) else { return };
        self.alt.set(value.max(1));
        self.feat.set(*feat);
        let f = *feat;
        let on = |g: &Info| f.mask == u32::MAX || g.mask & f.mask != 0;
        if l.kind == 8 {
            // reverse chaining single substitution: from the end to the start, one glyph each
            let mut i = buf.len();
            while i > 0 && self.ops.get() > 0 {
                i -= 1;
                if digest.may_have(buf[i].id) && !self.skip_props(&l, &buf[i]) && on(&buf[i]) && self.subst_at(&l, buf, i, 0).is_some() {
                    *held = None; // the glyphs changed: their digest made again when next asked
                }
            }
            return;
        }
        let mut i = 0;
        while i < buf.len() && self.ops.get() > 0 {
            if !on(&buf[i]) || !digest.may_have(buf[i].id) || self.skip_props(&l, &buf[i]) {
                i += 1;
                continue;
            }
            i = match self.subst_at(&l, buf, i, 0) {
                Some(next) => {
                    *held = None; // the glyphs changed: their digest made again when next asked
                    next
                }
                None => i + 1,
            };
        }
    }

    /// One substitution at `i`; the index to go on from, or None if nothing applied.
    fn subst_at(&self, l: &Lookup, buf: &mut Vec<Info>, i: usize, depth: u32) -> Option<usize> {
        if !self.step() {
            return None;
        }
        self.syl.set(if self.feat.get().per_syllable { buf[i].syllable } else { 0 });
        let g = buf[i].id;
        for sub in l.subs.iter() {
            if !sub.digest.may_have(g) {
                continue;
            }
            let (s, c1) = (l.data(sub), l.dense(sub, 0));
            if !self.step() {
                return None;
            }
            let fmt = u16be(s, 0);
            match l.kind {
                1 => {
                    let Some(ci) = c1.find_at(s, 2, g) else { continue };
                    let ng = if fmt == 1 { g.wrapping_add(i16be(s, 4) as u16) } else { u16be(s, 6 + ci * 2) };
                    buf[i] = self.swap(&buf[i], ng);
                    return Some(i + 1);
                }
                3 => {
                    // alternate substitution: the alternate the feature's value names (1 the first)
                    let Some(ci) = c1.find_at(s, 2, g) else { continue };
                    let set = from(s, u16be(s, 6 + ci * 2) as usize);
                    let n = u16be(set, 0) as u32;
                    let k = self.alt.get();
                    if n == 0 || k > n {
                        return Some(i + 1);
                    }
                    buf[i] = self.swap(&buf[i], u16be(set, 2 + (k as usize - 1) * 2));
                    return Some(i + 1);
                }
                8 => {
                    // reverse chaining contextual single substitution (format 1)
                    let Some(ci) = coverage(from(s, u16be(s, 2) as usize), g) else { continue };
                    let nb = u16be(s, 4) as usize;
                    let ab = 6 + nb * 2;
                    let na = u16be(s, ab) as usize;
                    let sb = ab + 2 + na * 2;
                    let ns = u16be(s, sb) as usize;
                    let cov = |at: usize, gg: u16| coverage(from(s, u16be(s, at) as usize), gg).is_some();
                    let mut j = i;
                    let mut ok = true;
                    for k in 0..nb {
                        match self.find(l, buf, j, false, true, Some(&|gg| cov(6 + k * 2, gg))) {
                            Some(p) => j = p,
                            _ => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    let mut j = i;
                    for k in 0..na {
                        if !ok {
                            break;
                        }
                        match self.find(l, buf, j, true, true, Some(&|gg| cov(ab + 2 + k * 2, gg))) {
                            Some(p) => j = p,
                            _ => ok = false,
                        }
                    }
                    if !ok || ci >= ns {
                        continue;
                    }
                    buf[i] = self.swap(&buf[i], u16be(s, sb + 2 + ci * 2));
                    return Some(i + 1);
                }
                2 => {
                    let Some(ci) = c1.find_at(s, 2, g) else { continue };
                    let seq = from(s, u16be(s, 6 + ci * 2) as usize);
                    let n = u16be(seq, 0) as usize;
                    if buf.len() + n > self.max_len.get() {
                        return None;
                    }
                    let old = buf[i];
                    let new: Vec<Info> = (0..n)
                        .map(|k| {
                            let mut g = self.swap(&old, u16be(seq, 2 + k * 2));
                            if n > 1 {
                                // one of several: remembers it was, and which (as a ligature's component)
                                g.done |= MULTIPLIED;
                                g.lig_id = 0;
                                g.lig_comp = k.min(15) as u8;
                                g.lig_n = 0;
                            }
                            g
                        })
                        .collect();
                    buf.splice(i..i + 1, new);
                    return Some(i + n);
                }
                4 => {
                    let Some(ci) = c1.find_at(s, 2, g) else { continue };
                    let set = from(s, u16be(s, 6 + ci * 2) as usize);
                    'lig: for k in 0..u16be(set, 0) as usize {
                        if !self.step() {
                            return None;
                        }
                        let lig = from(set, u16be(set, 2 + k * 2) as usize);
                        let (lg, nc) = (u16be(lig, 0), u16be(lig, 2) as usize);
                        let mut pos = vec![];
                        let mut j = i;
                        for c in 1..nc {
                            let want = u16be(lig, 4 + (c - 1) * 2);
                            let Some(n) = self.find(l, buf, j, true, false, Some(&|gg| gg == want)) else { continue 'lig };
                            pos.push(n);
                            j = n;
                        }
                        // HarfBuzz's ligate_input: a ligature of a base and marks, or of marks only, takes no
                        // ligature id; otherwise the marks between its components remember which one they sit
                        // on (counting a component that is itself a ligature by its components), and marks
                        // after it that sat on its last component, if that was a ligature, move onto it
                        let last = pos.last().copied().unwrap_or(i);
                        let is_mark = |g: &Info| g.class == 3;
                        let all_marks = pos.iter().all(|&p| is_mark(&buf[p]));
                        let base_lig = buf[i].class == 1 && all_marks;
                        let mark_lig = is_mark(&buf[i]) && all_marks;
                        let is_lig = !base_lig && !mark_lig;
                        let comps = |g: &Info| if g.lig_n > 0 && g.lig_comp == 0 { g.lig_n as usize } else { 1 };
                        let total: usize = comps(&buf[i]) + pos.iter().map(|&p| comps(&buf[p])).sum::<usize>();
                        let id = if is_lig {
                            let id = self.lig_ids.get().wrapping_add(1).max(1);
                            self.lig_ids.set(id);
                            id
                        } else {
                            0
                        };
                        let (mut last_id, mut last_n) = (buf[i].lig_id, comps(&buf[i]));
                        let mut so_far = last_n;
                        let mut next_comp = pos.iter().peekable();
                        for k in i + 1..=last {
                            if next_comp.peek() == Some(&&k) {
                                next_comp.next();
                                last_id = buf[k].lig_id;
                                last_n = comps(&buf[k]);
                                so_far += last_n;
                            } else if is_lig {
                                let this = if buf[k].lig_comp == 0 { last_n } else { buf[k].lig_comp as usize };
                                buf[k].lig_id = id;
                                buf[k].lig_comp = (so_far - last_n + this.min(last_n)).min(255) as u8;
                                buf[k].lig_n = 0;
                            }
                        }
                        merge_clusters(buf, i, last + 1);
                        let mut lig = self.swap(&buf[i], lg);
                        if is_lig {
                            lig.lig_id = id;
                            lig.lig_comp = 0;
                            lig.lig_n = total.min(255) as u8;
                        }
                        lig.done = (lig.done | LIGATED) & !MULTIPLIED;
                        buf[i] = lig;
                        if !mark_lig && last_id != 0 {
                            let mut k = last + 1;
                            while k < buf.len() && buf[k].lig_id == last_id && buf[k].lig_comp != 0 {
                                let this = buf[k].lig_comp as usize;
                                buf[k].lig_id = id;
                                buf[k].lig_comp = (so_far - last_n + this.min(last_n)).min(255) as u8;
                                k += 1;
                            }
                        }
                        for &p in pos.iter().rev() {
                            buf.remove(p);
                        }
                        return Some(i + 1);
                    }
                }
                5 | 6 => {
                    if depth > 6 {
                        return None;
                    }
                    let Some((pos, recs)) = self.context(l, l.kind == 6, s, buf, i) else { continue };
                    let mut pos = pos;
                    for (seq, lk) in recs {
                        if !self.step() {
                            break;
                        }
                        let Some(&at) = pos.get(seq as usize) else { continue };
                        let Some(nl) = self.lookup(lk) else { continue };
                        let before = buf.len();
                        if at < buf.len() && !self.skip_props(&nl, &buf[at]) {
                            self.subst_at(&nl, buf, at, depth + 1);
                        }
                        let grew = buf.len() as isize - before as isize;
                        if grew != 0 {
                            for p in pos.iter_mut() {
                                if *p > at {
                                    *p = (*p as isize + grew).max(at as isize) as usize;
                                }
                            }
                        }
                    }
                    return Some(pos.last().map(|p| p + 1).unwrap_or(i + 1).min(buf.len()).max(i + 1));
                }
                _ => {}
            }
        }
        None
    }

    /// Runs a positioning lookup over the whole buffer.
    pub fn position(&self, li: u16, buf: &[Info], pos: &mut [Pos]) {
        self.position_with(li, buf, pos, &Feat::default());
    }

    /// The same applied as `feat` says.
    pub fn position_with(&self, li: u16, buf: &[Info], pos: &mut [Pos], feat: &Feat) {
        self.position_in(li, buf, pos, feat, &buffer_digest(buf));
    }

    /// `position_with` given the digest of `buf`'s glyphs (positioning does not change them).
    pub fn position_in(&self, li: u16, buf: &[Info], pos: &mut [Pos], feat: &Feat, held: &Digest) {
        self.budget(buf.len());
        let digest = self.digest(li);
        if !digest.may_meet(held) {
            return;
        }
        let Some(l) = self.lookup(li) else { return };
        self.feat.set(*feat);
        let f = *feat;
        if l.kind == 2 {
            self.pairs_in(&l, buf, pos, f, &digest);
            return;
        }
        let mut i = 0;
        while i < buf.len() {
            if self.ops.get() == 0 {
                break;
            }
            let g = &buf[i];
            if (f.mask == u32::MAX || g.mask & f.mask != 0) && digest.may_have(g.id) && !self.skip_props(&l, g) {
                self.resume.set(usize::MAX);
                if self.pos_at(&l, buf, pos, i, 0) {
                    let r = self.resume.get();
                    if r != usize::MAX && r > i {
                        i = r;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }

    #[inline]
    fn value(&self, s: &[u8], at: usize, vf: u16, p: &mut Pos) {
        let mut o = at;
        let mut take = |bit: u16| -> i32 {
            if vf & bit != 0 {
                o += 2;
                i16be(s, o - 2) as i32
            } else {
                0
            }
        };
        p.x_off += take(1);
        p.y_off += take(2);
        p.x_adv += take(4);
        p.y_adv += take(8);
        if vf & 0xF0 == 0 || self.coords.is_empty() {
            return;
        }
        // the device offsets, each delta rounded alone (HarfBuzz's)
        let mut dev = |bit: u16| -> i32 {
            if vf & bit != 0 {
                o += 2;
                self.var_delta(s, u16be(s, o - 2) as usize).round() as i32
            } else {
                0
            }
        };
        p.x_off += dev(0x10);
        p.y_off += dev(0x20);
        p.x_adv += dev(0x40);
        p.y_adv += dev(0x80);
    }

    /// An anchor's point, with its deltas at the instance (format 3), not rounded.
    fn anchor_f(&self, t: &[u8]) -> (f32, f32) {
        let (mut x, mut y) = (i16be(t, 2) as f32, i16be(t, 4) as f32);
        if u16be(t, 0) == 3 && !self.coords.is_empty() {
            x += self.var_delta(t, u16be(t, 6) as usize);
            y += self.var_delta(t, u16be(t, 8) as usize);
        }
        (x, y)
    }

    /// An anchor's point, rounded.
    fn anchor(&self, t: &[u8]) -> (i32, i32) {
        let (x, y) = self.anchor_f(t);
        (x.round() as i32, y.round() as i32)
    }

    /// A pair lookup (GPOS 2) along the line: as `pos_at` at every glyph, with the second glyph looked
    /// for once for all the subtables, and the lookup going on where the pair leaves it (`pair`).
    fn pairs_in(&self, l: &Lookup, buf: &[Info], pos: &mut [Pos], f: Feat, digest: &Digest) {
        let mut i = 0;
        while i < buf.len() {
            if self.ops.get() == 0 {
                break;
            }
            let g = &buf[i];
            if !((f.mask == u32::MAX || g.mask & f.mask != 0) && digest.may_have(g.id) && !self.skip_props(l, g)) {
                i += 1;
                continue;
            }
            if !self.step() {
                break;
            }
            self.syl.set(if f.per_syllable { g.syllable } else { 0 });
            // the second glyph: not looked for yet (None), none (Some(None)), or where
            let mut second: Option<Option<usize>> = None;
            let mut on = i + 1;
            for sub in l.subs.iter() {
                if !sub.digest.may_have(g.id) {
                    continue;
                }
                if !self.step() {
                    break;
                }
                let Some(j) = *second.get_or_insert_with(|| self.next(l, buf, i)) else { break };
                if let Some(at) = self.pair(l, sub, buf, pos, i, j) {
                    on = at;
                    break;
                }
            }
            i = on;
        }
    }

    /// Pair subtable `sub` on glyph `i` and its second `j`: where the lookup goes on when it applied (the
    /// second glyph, or past it when the pair moved that glyph too, as HarfBuzz), else None.
    #[inline]
    fn pair(&self, l: &Lookup, sub: &Sub, buf: &[Info], pos: &mut [Pos], i: usize, j: usize) -> Option<usize> {
        let s = l.data(sub);
        let ci = l.dense(sub, 0).find_at(s, 2, buf[i].id)?;
        let (vf1, vf2) = (u16be(s, 4), u16be(s, 6));
        let (s1, s2) = (vf1.count_ones() as usize * 2, vf2.count_ones() as usize * 2);
        // the records' device offsets count from the pair set (format 1), or the subtable (format 2)
        let (base, r) = if u16be(s, 0) == 1 {
            // the pair set's records are in the order of their second glyphs (the spec): searched by
            // halves, as HarfBuzz (a set out of order finds what halving finds); no more records than
            // the set's bytes hold
            let set = from(s, u16be(s, 10 + ci * 2) as usize);
            let rec = 2 + s1 + s2;
            let (mut lo, mut hi) = (0, (u16be(set, 0) as usize).min(set.len().saturating_sub(2) / rec));
            let want = buf[j].id;
            loop {
                if lo >= hi {
                    return None;
                }
                let mid = (lo + hi) / 2;
                let r = 2 + mid * rec;
                match u16be(set, r).cmp(&want) {
                    std::cmp::Ordering::Less => lo = mid + 1,
                    std::cmp::Ordering::Greater => hi = mid,
                    std::cmp::Ordering::Equal => break (set, r + 2),
                }
            }
        } else {
            let (c1, c2) = (l.dense(sub, 1).class_at(s, 8, buf[i].id) as usize, l.dense(sub, 2).class_at(s, 10, buf[j].id) as usize);
            // a class past the counts: not this subtable's (HarfBuzz goes on to the next)
            let (n1, n2) = (u16be(s, 12) as usize, u16be(s, 14) as usize);
            if c1 >= n1 || c2 >= n2 {
                return None;
            }
            (s, 16 + (c1 * n2 + c2) * (s1 + s2))
        };
        self.value(base, r, vf1, &mut pos[i]);
        self.value(base, r + s1, vf2, &mut pos[j]);
        Some(if vf2 != 0 { j + 1 } else { j })
    }

    fn pos_at(&self, l: &Lookup, buf: &[Info], pos: &mut [Pos], i: usize, depth: u32) -> bool {
        if !self.step() {
            return false;
        }
        self.syl.set(if self.feat.get().per_syllable { buf[i].syllable } else { 0 });
        let g = buf[i].id;
        for sub in l.subs.iter() {
            if !sub.digest.may_have(g) {
                continue;
            }
            let (s, c1) = (l.data(sub), l.dense(sub, 0));
            if !self.step() {
                return false;
            }
            let fmt = u16be(s, 0);
            match l.kind {
                1 => {
                    let Some(ci) = c1.find_at(s, 2, g) else { continue };
                    let vf = u16be(s, 4);
                    let at = if fmt == 1 { 6 } else { 8 + ci * vf.count_ones() as usize * 2 };
                    self.value(s, at, vf, &mut pos[i]);
                    return true;
                }
                2 => {
                    if c1.find_at(s, 2, g).is_none() {
                        continue;
                    }
                    let Some(j) = self.next(l, buf, i) else { return false };
                    if let Some(at) = self.pair(l, sub, buf, pos, i, j) {
                        self.resume.set(at);
                        return true;
                    }
                }
                3 => {
                    // cursive attachment: the glyph before's exit anchor meets this one's entry anchor
                    let cov = from(s, u16be(s, 2) as usize);
                    let Some(ci) = c1.find(cov, g) else { continue };
                    let n = u16be(s, 4) as usize;
                    let rec = |k: usize, entry: bool| -> Option<(i32, i32)> {
                        if k >= n {
                            return None;
                        }
                        let o = u16be(s, 6 + k * 4 + if entry { 0 } else { 2 }) as usize;
                        (o != 0).then(|| self.anchor(from(s, o)))
                    };
                    let Some((nx, ny)) = rec(ci, true) else { return false };
                    let Some(p) = self.prev(l, buf, i) else { return false };
                    let Some((ex, ey)) = c1.find(cov, buf[p].id).and_then(|pc| rec(pc, false)) else { return false };
                    if self.rtl {
                        let d = ex + pos[p].x_off;
                        pos[p].x_adv -= d;
                        pos[p].x_off -= d;
                        pos[i].x_adv = nx + pos[i].x_off;
                    } else {
                        pos[p].x_adv = ex + pos[p].x_off;
                        let d = nx + pos[i].x_off;
                        pos[i].x_adv -= d;
                        pos[i].x_off -= d;
                    }
                    // across the line: the child sits on its parent (right to left lookups: the glyph before
                    // on this one, else this one on the glyph before)
                    let (child, parent, dy) = if l.flag & 1 != 0 { (p, i, ny - ey) } else { (i, p, ey - ny) };
                    // a chain the other way between the two is undone first (no loops)
                    if pos[parent].cursive == Some(child) {
                        pos[parent].cursive = None;
                        pos[parent].y_off = 0;
                    }
                    pos[child].cursive = Some(parent);
                    pos[child].y_off = dy;
                    return true;
                }
                4 | 5 | 6 => {
                    let Some(mi) = c1.find_at(s, 2, g) else { continue };
                    // the glyph it attaches to: the base before any marks (4, 5), or the mark just before (6)
                    let j = if l.kind == 6 {
                        // the mark before, searched without the lookup's ignore-flags (bases, ligatures,
                        // marks), as HarfBuzz: a base between ends the search, so a mark never reaches
                        // back over its own letter to the mark of the letter before
                        let back = Lookup { kind: l.kind, flag: l.flag & !0x000E, filter: l.filter, t: l.t, subs: std::borrow::Cow::Borrowed(&[]), pool: &[] };
                        let Some(j) = self.prev(&back, buf, i) else { continue };
                        if buf[j].class != 3 {
                            continue;
                        }
                        // two marks join only on the same component of a ligature (or one being a ligature)
                        let (a, b) = (&buf[i], &buf[j]);
                        let same = if a.lig_id == b.lig_id { a.lig_id == 0 || a.lig_comp == b.lig_comp } else { (a.lig_id > 0 && a.lig_comp == 0) || (b.lig_id > 0 && b.lig_comp == 0) };
                        if !same {
                            continue;
                        }
                        j
                    } else {
                        let mut j = i;
                        loop {
                            if j == 0 {
                                break None;
                            }
                            j -= 1;
                            // the letter before: not a mark, nor an invisible character between
                            if buf[j].class != 3 && buf[j].ign & IGN_DEFAULT == 0 {
                                break Some(j);
                            }
                        }
                        .unwrap_or(usize::MAX)
                    };
                    if j == usize::MAX {
                        continue;
                    }
                    let Some(bi) = l.dense(sub, 1).find_at(s, 4, buf[j].id) else { continue };
                    let nclass = u16be(s, 6) as usize;
                    let ma = from(s, u16be(s, 8) as usize);
                    let ba = from(s, u16be(s, 10) as usize);
                    let (mclass, manchor) = (u16be(ma, 2 + mi * 4) as usize, u16be(ma, 4 + mi * 4) as usize);
                    let base_anchor = if l.kind == 5 {
                        // a ligature: the anchor of the component the mark sits on (the last when not known)
                        let la = from(ba, u16be(ba, 2 + bi * 2) as usize);
                        let comps = u16be(la, 0) as usize;
                        if comps == 0 {
                            continue;
                        }
                        let (m, b) = (&buf[i], &buf[j]);
                        let comp = if b.lig_id != 0 && m.lig_id == b.lig_id && m.lig_comp > 0 { (m.lig_comp as usize).min(comps) - 1 } else { comps - 1 };
                        let o = u16be(la, 2 + (comp * nclass + mclass) * 2) as usize;
                        if o == 0 {
                            continue;
                        }
                        self.anchor_f(from(la, o))
                    } else {
                        let o = u16be(ba, 2 + (bi * nclass + mclass) * 2) as usize;
                        if o == 0 {
                            continue;
                        }
                        self.anchor_f(from(ba, o))
                    };
                    let m = self.anchor_f(from(ma, manchor));
                    // the mark keeps its advance (zeroed or not by the shaper, as HarfBuzz); the
                    // difference rounded once
                    pos[i].attach = Some((j, (base_anchor.0 - m.0).round() as i32, (base_anchor.1 - m.1).round() as i32));
                    return true;
                }
                7 | 8 => {
                    if depth > 6 {
                        return false;
                    }
                    let Some((p, recs)) = self.context(l, l.kind == 8, s, buf, i) else { continue };
                    for (seq, lk) in recs {
                        if !self.step() {
                            break;
                        }
                        let (Some(&at), Some(nl)) = (p.get(seq as usize), self.lookup(lk)) else { continue };
                        if !self.skip_props(&nl, &buf[at]) {
                            self.pos_at(&nl, buf, pos, at, depth + 1);
                        }
                    }
                    // a pair applied inside leaves the outer lookup where it was
                    self.resume.set(usize::MAX);
                    return true;
                }
                _ => {}
            }
        }
        false
    }
}

/// The glyphs `start..end` made one cluster, the lowest of theirs; neighbours that shared a cluster
/// with either end go with it (HarfBuzz's cluster merging, which Servo's text runs read).
pub fn merge_clusters(buf: &mut [Info], start: usize, end: usize) {
    merge_by(buf, start, end, |g| &mut g.cluster);
}

/// `merge_clusters` for any item with a cluster.
pub fn merge_by<T>(v: &mut [T], mut start: usize, mut end: usize, cl: fn(&mut T) -> &mut usize) {
    end = end.min(v.len());
    if end <= start + 1 {
        return;
    }
    let low = v[start..end].iter_mut().map(|g| *cl(g)).min().unwrap_or(0);
    if *cl(&mut v[end - 1]) != low {
        while end < v.len() && *cl(&mut v[end - 1]) == *cl(&mut v[end]) {
            end += 1;
        }
    }
    if *cl(&mut v[start]) != low {
        while start > 0 && *cl(&mut v[start - 1]) == *cl(&mut v[start]) {
            start -= 1;
        }
    }
    for g in &mut v[start..end] {
        *cl(g) = low;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A GSUB whose scripts `kana` and `latn` each have one feature (`kana`'s is `vert`, `latn`'s `liga`;
    /// `both` gives `latn` the `vert` too, a second one, at lookup 2).
    fn gsub(both: bool) -> Vec<u8> {
        let mut t = vec![0, 1, 0, 0, 0, 10, 0, 0, 0, 0];
        let lsys = |fs: &[u16]| {
            let mut s = vec![0, 4, 0, 0, 0, 0, 0xFF, 0xFF];
            s.extend((fs.len() as u16).to_be_bytes());
            fs.iter().for_each(|f| s.extend(f.to_be_bytes()));
            s
        };
        let (kana, latn) = (lsys(&[1]), lsys(if both { &[0, 2] } else { &[0] }));
        // the script list
        t.extend([0, 2]);
        t.extend(b"kana");
        t.extend(14u16.to_be_bytes());
        t.extend(b"latn");
        t.extend((14 + kana.len() as u16).to_be_bytes());
        t.extend(&kana);
        t.extend(&latn);
        // the feature list: liga (lookup 0), vert (1), vert (2)
        let fl = t.len() as u16;
        t[6..8].copy_from_slice(&fl.to_be_bytes());
        t.extend([0, 3]);
        for (k, tag) in [b"liga", b"vert", b"vert"].iter().enumerate() {
            t.extend(*tag);
            t.extend((20 + 6 * k as u16).to_be_bytes());
        }
        for k in 0..3u16 {
            t.extend([0, 0, 0, 1]);
            t.extend(k.to_be_bytes());
        }
        let ll = t.len() as u16;
        t[8..10].copy_from_slice(&ll.to_be_bytes());
        t.extend([0, 0]);
        t
    }

    #[test]
    fn vert_is_found_under_any_script() {
        let t = gsub(false);
        let g = Table::new(&t, &[], false);
        let vert = [(*b"vert", 1)];
        // latn has no vert: the font's first (HarfBuzz's global search), as kana lists it
        assert_eq!(g.lookups_for(&[*b"latn"], None, &vert), vec![(1, 1)]);
        assert_eq!(g.lookups_for(&[*b"kana"], None, &vert), vec![(1, 1)]);
        // a script the font does not have: still found
        assert_eq!(g.lookups_for(&[*b"thai"], None, &vert), vec![(1, 1)]);
        // turned off: nothing; other features are not looked for so
        assert!(g.lookups_for(&[*b"latn"], None, &[(*b"vert", 0)]).is_empty());
        assert!(g.lookups_for(&[*b"kana"], None, &[(*b"liga", 1)]).is_empty());
        // a language system with its own vert keeps it
        let t = gsub(true);
        let g = Table::new(&t, &[], false);
        assert_eq!(g.lookups_for(&[*b"latn"], None, &vert), vec![(2, 1)]);
    }
}
