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
    /// An invisible character's glyph not yet substituted (Unicode's Default_Ignorable_Code_Point):
    /// bit 1 skipped by GPOS's matching and hidden at the end, bit 2 also by GSUB's (all but ZWJ and
    /// ZWNJ, which ligatures and joining read). A substitution clears it.
    pub ign: u8,
}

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
}

pub fn coverage(t: &[u8], g: u16) -> Option<usize> {
    match u16be(t, 0) {
        1 => {
            let n = u16be(t, 2) as usize;
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let m = (lo + hi) / 2;
                let v = u16be(t, 4 + m * 2);
                if g < v {
                    hi = m;
                } else if g > v {
                    lo = m + 1;
                } else {
                    return Some(m);
                }
            }
            None
        }
        2 => {
            let n = u16be(t, 2) as usize;
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let m = (lo + hi) / 2;
                let r = 4 + m * 6;
                let (s, e) = (u16be(t, r), u16be(t, r + 2));
                if g < s {
                    hi = m;
                } else if g > e {
                    lo = m + 1;
                } else {
                    return Some(u16be(t, r + 4) as usize + (g - s) as usize);
                }
            }
            None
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
            let n = u16be(t, 2) as usize;
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let m = (lo + hi) / 2;
                let r = 4 + m * 6;
                let (s, e) = (u16be(t, r), u16be(t, r + 2));
                if g < s {
                    hi = m;
                } else if g > e {
                    lo = m + 1;
                } else {
                    return u16be(t, r + 4);
                }
            }
            0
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
    fn attach_class(&self, g: u16) -> u16 {
        let o = u16be(self.0, 10) as usize;
        if o == 0 { 0 } else { class_of(from(self.0, o), g) }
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
    subs: Vec<&'a [u8]>,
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
}

/// Steps and growth one shaping may take per glyph of text, and at least (the factors HarfBuzz
/// settled on: far past what any real font needs).
const OPS_PER_GLYPH: usize = 1024;
const LEN_PER_GLYPH: usize = 64;
const LEAST: usize = 16384;

impl<'a> Table<'a> {
    pub fn new(t: &'a [u8], gdef: &'a [u8], gpos: bool) -> Table<'a> {
        Table { t, gdef: Gdef(gdef), gpos, ops: std::cell::Cell::new(usize::MAX), max_len: std::cell::Cell::new(usize::MAX), alt: std::cell::Cell::new(1), rtl: false, lig_ids: std::cell::Cell::new(0) }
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
    /// `scripts` the font has (else DFLT, `latn`, its first script), language system `lang` when the
    /// script has it (else its default), in the order the lookup list gives them. A feature asked
    /// twice takes the last value; value 0 is off.
    pub fn lookups_for(&self, scripts: &[[u8; 4]], lang: Option<[u8; 4]>, features: &[([u8; 4], u32)]) -> Vec<(u16, u32)> {
        let sl = from(self.t, u16be(self.t, 4) as usize);
        let fl = from(self.t, u16be(self.t, 6) as usize);
        let n = u16be(sl, 0) as usize;
        let mut pick = None;
        for want in scripts.iter().chain([b"DFLT", b"latn"]) {
            for i in 0..n {
                if sl.get(2 + i * 6..6 + i * 6) == Some(&want[..]) {
                    pick = Some(u16be(sl, 6 + i * 6) as usize);
                    break;
                }
            }
            if pick.is_some() {
                break;
            }
        }
        let Some(so) = pick.or(if n > 0 { Some(u16be(sl, 6) as usize) } else { None }) else { return vec![] };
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
        if ls_off == 0 {
            return vec![];
        }
        let ls = from(script_t, ls_off);
        let mut idx: Vec<u16> = (0..u16be(ls, 4) as usize).map(|i| u16be(ls, 6 + i * 2)).collect();
        let req = u16be(ls, 2);
        if req != 0xFFFF {
            idx.push(req);
        }
        // each feature, and each feature table, read once: a broken font may name one feature
        // 65535 times or point every feature at one long table (found by phai-fuzz), so the work
        // stays within the table's own bytes
        let mut seen_feature = std::collections::HashSet::new();
        let mut seen_table = std::collections::HashSet::new();
        let mut wanted: std::collections::BTreeMap<u16, u32> = std::collections::BTreeMap::new();
        let swapped = self.feature_variations(&[]);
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
            subs.push(s);
        }
        Some(Lookup { kind, flag, filter, subs })
    }

    /// Skipped over while matching the glyphs after (or before) the first: the lookup's flags, and
    /// invisible characters, as if not there (a soft hyphen between a kerning pair).
    fn skip(&self, l: &Lookup, g: &Info) -> bool {
        g.ign & if self.gpos { 1 } else { 2 } != 0 || self.skip_props(l, g)
    }

    /// Left out by the lookup's flags (the glyph a lookup starts at is only checked by these).
    fn skip_props(&self, l: &Lookup, g: &Info) -> bool {
        let c = g.class;
        (l.flag & 2 != 0 && c == 1)
            || (l.flag & 4 != 0 && c == 2)
            || (l.flag & 8 != 0 && c == 3)
            || (c == 3 && l.flag & 0xFF00 != 0 && self.gdef.attach_class(g.id) != l.flag >> 8)
            || (c == 3 && l.flag & 0x10 != 0 && !self.gdef.in_set(l.filter, g.id))
    }

    fn next(&self, l: &Lookup, buf: &[Info], mut i: usize) -> Option<usize> {
        i += 1;
        while i < buf.len() {
            if !self.skip(l, &buf[i]) {
                return Some(i);
            }
            i += 1;
        }
        None
    }

    fn prev(&self, l: &Lookup, buf: &[Info], mut i: usize) -> Option<usize> {
        while i > 0 {
            i -= 1;
            if !self.skip(l, &buf[i]) {
                return Some(i);
            }
        }
        None
    }

    /// `old` become glyph `id`: its class from GDEF (kept when GDEF has none), the rest kept.
    fn swap(&self, old: &Info, id: u16) -> Info {
        let class = if u16be(self.gdef.0, 4) == 0 { old.class } else { self.gdef.class(id) };
        Info { id, class, ign: 0, ..*old }
    }

    /// A context or chained context subtable (GSUB 5/6, GPOS 7/8, formats 1-3) at `i`: the input
    /// glyphs matched and the nested lookups to run (sequence index, lookup index).
    fn context(&self, l: &Lookup, chained: bool, s: &[u8], buf: &[Info], i: usize) -> Option<(Vec<usize>, Vec<(u16, u16)>)> {
        let fmt = u16be(s, 0);
        let g = buf[i].id;
        // reads a rule: backtrack, input (first glyph already matched), lookahead, records
        let run = |back: &dyn Fn(usize, u16) -> bool, nb: usize, input: &dyn Fn(usize, u16) -> bool, ni: usize, ahead: &dyn Fn(usize, u16) -> bool, na: usize| -> Option<Vec<usize>> {
            let mut pos = vec![i];
            for k in 1..ni {
                let j = self.next(l, buf, *pos.last()?)?;
                if !input(k, buf[j].id) {
                    return None;
                }
                pos.push(j);
            }
            let mut j = i;
            for k in 0..nb {
                j = self.prev(l, buf, j)?;
                if !back(k, buf[j].id) {
                    return None;
                }
            }
            let mut j = *pos.last()?;
            for k in 0..na {
                j = self.next(l, buf, j)?;
                if !ahead(k, buf[j].id) {
                    return None;
                }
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

    /// Runs a substitution lookup over the whole buffer.
    pub fn substitute(&self, li: u16, buf: &mut Vec<Info>) {
        self.substitute_value(li, buf, 1, &|_| true);
    }

    /// The same with the feature's value (an alternate substitution takes alternate `value`, counted
    /// from 1), on the glyphs `on` lets it touch (a feature for some glyphs only: Arabic's joining forms).
    pub fn substitute_value(&self, li: u16, buf: &mut Vec<Info>, value: u32, on: &dyn Fn(&Info) -> bool) {
        self.budget(buf.len());
        let Some(l) = self.lookup(li) else { return };
        self.alt.set(value.max(1));
        if l.kind == 8 {
            // reverse chaining single substitution: from the end to the start, one glyph each
            let mut i = buf.len();
            while i > 0 && self.ops.get() > 0 {
                i -= 1;
                if !self.skip_props(&l, &buf[i]) && on(&buf[i]) {
                    self.subst_at(&l, buf, i, 0);
                }
            }
            return;
        }
        let mut i = 0;
        while i < buf.len() && self.ops.get() > 0 {
            if self.skip_props(&l, &buf[i]) || !on(&buf[i]) {
                i += 1;
                continue;
            }
            i = self.subst_at(&l, buf, i, 0).unwrap_or(i + 1);
        }
    }

    /// One substitution at `i`; the index to go on from, or None if nothing applied.
    fn subst_at(&self, l: &Lookup, buf: &mut Vec<Info>, i: usize, depth: u32) -> Option<usize> {
        if !self.step() {
            return None;
        }
        let g = buf[i].id;
        for s in &l.subs {
            if !self.step() {
                return None;
            }
            let fmt = u16be(s, 0);
            match l.kind {
                1 => {
                    let Some(ci) = coverage(from(s, u16be(s, 2) as usize), g) else { continue };
                    let ng = if fmt == 1 { g.wrapping_add(i16be(s, 4) as u16) } else { u16be(s, 6 + ci * 2) };
                    buf[i] = self.swap(&buf[i], ng);
                    return Some(i + 1);
                }
                3 => {
                    // alternate substitution: the alternate the feature's value names (1 the first)
                    let Some(ci) = coverage(from(s, u16be(s, 2) as usize), g) else { continue };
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
                        match self.prev(l, buf, j) {
                            Some(p) if cov(6 + k * 2, buf[p].id) => j = p,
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
                        match self.next(l, buf, j) {
                            Some(p) if cov(ab + 2 + k * 2, buf[p].id) => j = p,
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
                    let Some(ci) = coverage(from(s, u16be(s, 2) as usize), g) else { continue };
                    let seq = from(s, u16be(s, 6 + ci * 2) as usize);
                    let n = u16be(seq, 0) as usize;
                    if buf.len() + n > self.max_len.get() {
                        return None;
                    }
                    let old = buf[i];
                    let new: Vec<Info> = (0..n).map(|k| self.swap(&old, u16be(seq, 2 + k * 2))).collect();
                    buf.splice(i..i + 1, new);
                    return Some(i + n);
                }
                4 => {
                    let Some(ci) = coverage(from(s, u16be(s, 2) as usize), g) else { continue };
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
                            let Some(n) = self.next(l, buf, j) else { continue 'lig };
                            if buf[n].id != u16be(lig, 4 + (c - 1) * 2) {
                                continue 'lig;
                            }
                            pos.push(n);
                            j = n;
                        }
                        // a new ligature: the marks between its components remember which one they sit on
                        let id = self.lig_ids.get().wrapping_add(1).max(1);
                        self.lig_ids.set(id);
                        let last = pos.last().copied().unwrap_or(i);
                        let mut comp = 1u8;
                        let mut next_comp = pos.iter().peekable();
                        for k in i + 1..last {
                            if next_comp.peek() == Some(&&k) {
                                next_comp.next();
                                comp = comp.saturating_add(1);
                            } else if buf[k].class == 3 {
                                buf[k].lig_id = id;
                                buf[k].lig_comp = comp;
                            }
                        }
                        merge_clusters(buf, i, last + 1);
                        let mut lig = self.swap(&buf[i], lg);
                        lig.lig_id = id;
                        lig.lig_comp = 0;
                        buf[i] = lig;
                        // marks right after the last component sit on it
                        let mut k = last + 1;
                        while k < buf.len() && buf[k].class == 3 && buf[k].lig_id == 0 {
                            buf[k].lig_id = id;
                            buf[k].lig_comp = nc.min(255) as u8;
                            k += 1;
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
        self.budget(buf.len());
        let Some(l) = self.lookup(li) else { return };
        for i in 0..buf.len() {
            if self.ops.get() == 0 {
                break;
            }
            if !self.skip_props(&l, &buf[i]) {
                self.pos_at(&l, buf, pos, i, 0);
            }
        }
    }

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
    }

    fn anchor(t: &[u8]) -> (i32, i32) {
        (i16be(t, 2) as i32, i16be(t, 4) as i32)
    }

    fn pos_at(&self, l: &Lookup, buf: &[Info], pos: &mut [Pos], i: usize, depth: u32) -> bool {
        if !self.step() {
            return false;
        }
        let g = buf[i].id;
        for s in &l.subs {
            if !self.step() {
                return false;
            }
            let fmt = u16be(s, 0);
            match l.kind {
                1 => {
                    let Some(ci) = coverage(from(s, u16be(s, 2) as usize), g) else { continue };
                    let vf = u16be(s, 4);
                    let at = if fmt == 1 { 6 } else { 8 + ci * vf.count_ones() as usize * 2 };
                    self.value(s, at, vf, &mut pos[i]);
                    return true;
                }
                2 => {
                    let Some(ci) = coverage(from(s, u16be(s, 2) as usize), g) else { continue };
                    let Some(j) = self.next(l, buf, i) else { return false };
                    let (vf1, vf2) = (u16be(s, 4), u16be(s, 6));
                    let (s1, s2) = (vf1.count_ones() as usize * 2, vf2.count_ones() as usize * 2);
                    if fmt == 1 {
                        let set = from(s, u16be(s, 10 + ci * 2) as usize);
                        let n = u16be(set, 0) as usize;
                        let rec = 2 + s1 + s2;
                        for k in 0..n {
                            let r = 2 + k * rec;
                            if u16be(set, r) == buf[j].id {
                                self.value(set, r + 2, vf1, &mut pos[i]);
                                self.value(set, r + 2 + s1, vf2, &mut pos[j]);
                                return true;
                            }
                        }
                    } else {
                        let (c1, c2) = (class_of(from(s, u16be(s, 8) as usize), g) as usize, class_of(from(s, u16be(s, 10) as usize), buf[j].id) as usize);
                        let n2 = u16be(s, 14) as usize;
                        let r = 16 + (c1 * n2 + c2) * (s1 + s2);
                        self.value(s, r, vf1, &mut pos[i]);
                        self.value(s, r + s1, vf2, &mut pos[j]);
                        return true;
                    }
                }
                3 => {
                    // cursive attachment: the glyph before's exit anchor meets this one's entry anchor
                    let cov = from(s, u16be(s, 2) as usize);
                    let Some(ci) = coverage(cov, g) else { continue };
                    let n = u16be(s, 4) as usize;
                    let rec = |k: usize, entry: bool| -> Option<(i32, i32)> {
                        if k >= n {
                            return None;
                        }
                        let o = u16be(s, 6 + k * 4 + if entry { 0 } else { 2 }) as usize;
                        (o != 0).then(|| Self::anchor(from(s, o)))
                    };
                    let Some((nx, ny)) = rec(ci, true) else { return false };
                    let Some(p) = self.prev(l, buf, i) else { return false };
                    let Some((ex, ey)) = coverage(cov, buf[p].id).and_then(|pc| rec(pc, false)) else { return false };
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
                    let Some(mi) = coverage(from(s, u16be(s, 2) as usize), g) else { continue };
                    // the glyph it attaches to: the base before any marks (4, 5), or the mark just before (6)
                    let j = if l.kind == 6 {
                        let Some(j) = self.prev(l, buf, i) else { continue };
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
                            if buf[j].class != 3 && buf[j].ign & 1 == 0 {
                                break Some(j);
                            }
                        }
                        .unwrap_or(usize::MAX)
                    };
                    if j == usize::MAX {
                        continue;
                    }
                    let Some(bi) = coverage(from(s, u16be(s, 4) as usize), buf[j].id) else { continue };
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
                        Self::anchor(from(la, o))
                    } else {
                        let o = u16be(ba, 2 + (bi * nclass + mclass) * 2) as usize;
                        if o == 0 {
                            continue;
                        }
                        Self::anchor(from(ba, o))
                    };
                    let m = Self::anchor(from(ma, manchor));
                    pos[i].attach = Some((j, base_anchor.0 - m.0, base_anchor.1 - m.1));
                    pos[i].x_adv = 0;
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
