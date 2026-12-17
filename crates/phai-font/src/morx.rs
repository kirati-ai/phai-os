//! Apple's extended glyph metamorphosis table, `morx` (Apple's TrueType Reference Manual, "The 'morx'
//! table", versions 2 and 3; the lookup tables and extended state tables of "AAT special tables"). A
//! font with one is shaped by it instead of GSUB, as HarfBuzz and Core Text do: its chains of subtables,
//! each on when the chain's flags (its defaults) meet the subtable's, run in order over the glyphs:
//! rearrangement (0), contextual substitution (1), ligatures (2), one-for-one substitution (4) and
//! insertion (5), each a finite-state machine over glyph classes but the fourth.
//!
//! Distrusted: every offset and count is checked against the table; a state machine that goes nowhere
//! (`DONT_ADVANCE` forever) stops after a budget of steps, insertions after a limit on the run's length.
//! Features asked by their OpenType tags are mapped to the font's own types and settings, as HarfBuzz
//! does: [`requested`] turns them into the `feat` table's settings, and each chain's feature entries
//! then turn its default flags on and off. Not done yet: the `ltag` language settings, the older
//! `mort` table.

use crate::ot::{merge_clusters, Gdef, Info};
use crate::{u16be, u32be};

/// A glyph the machine deleted: kept, as class 2, until every subtable has run.
pub(crate) const DELETED: u16 = 0xFFFF;

const END_OF_TEXT: u16 = 0;
const OUT_OF_BOUNDS: u16 = 1;
const DELETED_GLYPH: u16 = 2;

/// An AAT lookup table (formats 0, 2, 4, 6, 8, 10): the value for glyph `g`, None when it has none.
fn lookup(t: &[u8], g: u16, num_glyphs: u16) -> Option<u16> {
    let fmt = u16be(t, 0);
    // a binary search header: unit size, units (a last 0xFFFF unit ends the list)
    let units = |unit: usize| -> (usize, usize) {
        let (size, mut n) = (u16be(t, 2) as usize, u16be(t, 4) as usize);
        if size < unit {
            return (unit, 0);
        }
        n = n.min(t.len().saturating_sub(12) / size);
        if n > 0 && u16be(t, 12 + (n - 1) * size) == 0xFFFF && u16be(t, 12 + (n - 1) * size + 2) == 0xFFFF {
            n -= 1;
        }
        (size, n)
    };
    match fmt {
        0 => (g < num_glyphs && 2 + g as usize * 2 + 2 <= t.len()).then(|| u16be(t, 2 + g as usize * 2)),
        2 | 4 => {
            let (size, n) = units(6);
            // segments sorted by their last glyph
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let m = (lo + hi) / 2;
                let at = 12 + m * size;
                let (last, first) = (u16be(t, at), u16be(t, at + 2));
                if g > last {
                    lo = m + 1;
                } else if g < first {
                    hi = m;
                } else {
                    let v = u16be(t, at + 4);
                    if fmt == 2 {
                        return Some(v);
                    }
                    let o = v as usize + (g - first) as usize * 2;
                    return (o + 2 <= t.len()).then(|| u16be(t, o));
                }
            }
            None
        }
        6 => {
            let (size, n) = units(4);
            let (mut lo, mut hi) = (0, n);
            while lo < hi {
                let m = (lo + hi) / 2;
                let at = 12 + m * size;
                let k = u16be(t, at);
                if g > k {
                    lo = m + 1;
                } else if g < k {
                    hi = m;
                } else {
                    return Some(u16be(t, at + 2));
                }
            }
            None
        }
        8 => {
            let (first, count) = (u16be(t, 2), u16be(t, 4) as usize);
            let k = g.checked_sub(first)? as usize;
            (k < count && 6 + k * 2 + 2 <= t.len()).then(|| u16be(t, 6 + k * 2))
        }
        10 => {
            let (size, first, count) = (u16be(t, 2) as usize, u16be(t, 4), u16be(t, 6) as usize);
            let k = g.checked_sub(first)? as usize;
            if k >= count || !(1..=4).contains(&size) || 8 + (k + 1) * size > t.len() {
                return None;
            }
            let v = t[8 + k * size..8 + (k + 1) * size].iter().fold(0u32, |a, &b| a << 8 | b as u32);
            Some(v as u16)
        }
        _ => None,
    }
}

/// An extended state table (`STXHeader`) inside a subtable's data `d` (after its 12-byte header).
struct Machine<'a> {
    d: &'a [u8],
    classes: usize,
    class_table: &'a [u8],
    states: &'a [u8],
    entries: &'a [u8],
    num_glyphs: u16,
}

impl<'a> Machine<'a> {
    fn new(d: &'a [u8], num_glyphs: u16) -> Option<Machine<'a>> {
        let classes = u32be(d, 0) as usize;
        let at = |k: usize| d.get(u32be(d, k) as usize..);
        Some(Machine { d, classes, class_table: at(4)?, states: at(8)?, entries: at(12)?, num_glyphs })
    }
    fn class(&self, g: u16) -> u16 {
        if g == DELETED {
            return DELETED_GLYPH;
        }
        lookup(self.class_table, g, self.num_glyphs).unwrap_or(OUT_OF_BOUNDS)
    }
    /// The entry for (state, class): its new state, flags, and the rest (`size` bytes in all); None when the
    /// table has no such state.
    fn entry(&self, state: u16, class: u16, size: usize) -> Option<(u16, u16, &'a [u8])> {
        let class = if (class as usize) < self.classes { class as usize } else { OUT_OF_BOUNDS as usize };
        let k = (state as usize).checked_mul(self.classes)?.checked_add(class)?;
        let e = u16be(self.states.get(k * 2..k * 2 + 2)?, 0) as usize;
        let rec = self.entries.get(e * size..e * size + size)?;
        Some((u16be(rec, 0), u16be(rec, 2), &rec[4..]))
    }
    /// An array at the offset (32 bits) found at `k` in the header.
    fn table(&self, k: usize) -> &'a [u8] {
        self.d.get(u32be(self.d, k) as usize..).unwrap_or(&[])
    }
}

const DONT_ADVANCE: u16 = 0x4000;

/// The run being changed: the glyphs, where the machine is, and its budgets.
struct Run<'a> {
    buf: &'a mut Vec<Info>,
    p: usize,
    ops: i64,
    max_len: usize,
    gdef: Option<Gdef<'a>>,
}

impl Run<'_> {
    /// The glyph at `i` becomes `g`, its class the font's (GDEF), or the deleted mark.
    fn set(&mut self, i: usize, g: u16) {
        let Some(x) = self.buf.get_mut(i) else { return };
        x.id = g;
        x.done |= crate::ot::SUBSTITUTED;
        if g != DELETED {
            if let Some(d) = &self.gdef {
                x.class = d.class(g);
            }
        }
    }
}

/// Runs the font's `morx` over `buf` (in the run's logical order); `rtl` for a right-to-left run.
/// Deleted glyphs are left with the id `DELETED` for `remove_deleted`.
/// OpenType's feature tags and the AAT feature each turns on or off: tag, type, setting to turn it on,
/// setting to turn it off. HarfBuzz's table (`hb-aat-layout.cc`, by way of HarfRust 0.15, MIT; see
/// NOTICE), sorted by tag.
#[rustfmt::skip]
const FEATURE_MAP: &[([u8; 4], u16, u16, u16)] = &[(*b"afrc", 11, 1, 0), (*b"c2pc", 38, 2, 0), (*b"c2sc", 38, 1, 0), (*b"calt", 36, 0, 1), (*b"case", 33, 0, 1), (*b"clig", 1, 18, 19), (*b"cpsp", 33, 2, 3), (*b"cswh", 36, 4, 5), (*b"dlig", 1, 4, 5), (*b"expt", 20, 10, 16), (*b"frac", 11, 2, 0), (*b"fwid", 22, 1, 7), (*b"halt", 22, 6, 7), (*b"hist", 40, 0, 1), (*b"hkna", 34, 0, 1), (*b"hlig", 1, 20, 21), (*b"hngl", 23, 1, 0), (*b"hojo", 20, 12, 16), (*b"hwid", 22, 2, 7), (*b"ital", 32, 2, 3), (*b"jp04", 20, 11, 16), (*b"jp78", 20, 2, 16), (*b"jp83", 20, 3, 16), (*b"jp90", 20, 4, 16), (*b"liga", 1, 2, 3), (*b"lnum", 21, 1, 2), (*b"mgrk", 15, 10, 11), (*b"nlck", 20, 13, 16), (*b"onum", 21, 0, 2), (*b"ordn", 10, 3, 0), (*b"palt", 22, 5, 7), (*b"pcap", 37, 2, 0), (*b"pkna", 22, 0, 7), (*b"pnum", 6, 1, 4), (*b"pwid", 22, 0, 7), (*b"qwid", 22, 4, 7), (*b"rlig", 1, 0, 1), (*b"ruby", 28, 2, 3), (*b"sinf", 10, 4, 0), (*b"smcp", 37, 1, 0), (*b"smpl", 20, 1, 16), (*b"ss01", 35, 2, 3), (*b"ss02", 35, 4, 5), (*b"ss03", 35, 6, 7), (*b"ss04", 35, 8, 9), (*b"ss05", 35, 10, 11), (*b"ss06", 35, 12, 13), (*b"ss07", 35, 14, 15), (*b"ss08", 35, 16, 17), (*b"ss09", 35, 18, 19), (*b"ss10", 35, 20, 21), (*b"ss11", 35, 22, 23), (*b"ss12", 35, 24, 25), (*b"ss13", 35, 26, 27), (*b"ss14", 35, 28, 29), (*b"ss15", 35, 30, 31), (*b"ss16", 35, 32, 33), (*b"ss17", 35, 34, 35), (*b"ss18", 35, 36, 37), (*b"ss19", 35, 38, 39), (*b"ss20", 35, 40, 41), (*b"subs", 10, 2, 0), (*b"sups", 10, 1, 0), (*b"swsh", 36, 2, 3), (*b"titl", 19, 4, 0), (*b"tnam", 20, 14, 16), (*b"tnum", 6, 0, 4), (*b"trad", 20, 0, 16), (*b"twid", 22, 3, 7), (*b"unic", 3, 14, 15), (*b"valt", 22, 5, 7), (*b"vert", 4, 0, 1), (*b"vhal", 22, 6, 7), (*b"vkna", 34, 2, 3), (*b"vpal", 22, 5, 7), (*b"vrt2", 4, 0, 1), (*b"vrtr", 4, 2, 3), (*b"zero", 14, 4, 5)];

const CHARACTER_ALTERNATIVES: u16 = 17;
const LOWER_CASE: u16 = 37;
const LOWER_CASE_SMALL_CAPS: u16 = 1;
const LETTER_CASE: u16 = 3;
const SMALL_CAPS: u16 = 3;

/// A setting asked of the font's `feat`: its type, its setting, and whether the type is exclusive (one
/// setting of it at a time) or a pair of on (even) and off (odd).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Setting {
    pub kind: u16,
    pub setting: u16,
    pub exclusive: bool,
}

/// `feat`'s record for a feature type (sorted by type, found by halves): its settings' count and flags.
fn feat_find(feat: &[u8], kind: u16) -> Option<(u16, u16)> {
    let n = (u16be(feat, 4) as usize).min(feat.len().saturating_sub(12) / 12);
    let (mut lo, mut hi) = (0, n);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let r = 12 + mid * 12;
        let k = u16be(feat, r);
        if k == kind {
            return Some((u16be(feat, r + 2), u16be(feat, r + 8)));
        }
        if k < kind {
            lo = mid + 1
        } else {
            hi = mid
        }
    }
    None
}

/// The features asked (tag and value, 0 off) as the font's settings, as HarfBuzz's AAT map: each tag
/// the font's `feat` has a type for (Lower Case's small capitals falling back to Letter Case's), `aalt`
/// as a Character Alternatives setting by number; then sorted by type and setting, and the same type
/// (an exclusive one) or the same pair kept once, the first asked.
pub(crate) fn requested(feat: Option<&[u8]>, features: &[([u8; 4], u32)]) -> Vec<Setting> {
    let Some(feat) = feat.filter(|f| f.len() >= 12) else { return vec![] };
    let mut out = vec![];
    for &(tag, value) in features.iter().take(4096) {
        if &tag == b"aalt" {
            if feat_find(feat, CHARACTER_ALTERNATIVES).is_some_and(|(n, _)| n != 0) {
                out.push(Setting { kind: CHARACTER_ALTERNATIVES, setting: value.min(0xFFFF) as u16, exclusive: true });
            }
            continue;
        }
        let Ok(i) = FEATURE_MAP.binary_search_by(|m| m.0.cmp(&tag)) else { continue };
        let (_, kind, on, off) = FEATURE_MAP[i];
        let mut name = feat_find(feat, kind).filter(|&(n, _)| n != 0);
        if name.is_none() && kind == LOWER_CASE && on == LOWER_CASE_SMALL_CAPS {
            name = feat_find(feat, LETTER_CASE);
        }
        if let Some((_, flags)) = name.filter(|&(n, _)| n != 0) {
            out.push(Setting { kind, setting: if value != 0 { on } else { off }, exclusive: flags & 0x8000 != 0 });
        }
    }
    // a stable sort: a type, then (not exclusive) a pair of settings
    out.sort_by_key(|s| (s.kind, if s.exclusive { 0 } else { s.setting & !1 }));
    let mut kept: Vec<Setting> = vec![];
    for s in out {
        match kept.last() {
            Some(j) if j.kind == s.kind && !(!s.exclusive && (s.setting & !1) != (j.setting & !1)) => {}
            _ => kept.push(s),
        }
    }
    kept
}

/// A chain's flags with the settings asked: its defaults, then each of its feature entries that is
/// asked (Letter Case's small capitals by Lower Case's) taking its flags off and on, in the chain's order.
fn chain_flags(chain: &[u8], nfeat: usize, asked: &[Setting]) -> u32 {
    let mut flags = u32be(chain, 0);
    if asked.is_empty() {
        return flags;
    }
    let has = |kind: u16, setting: u16| asked.binary_search_by(|p| p.kind.cmp(&kind).then(p.setting.cmp(&setting))).is_ok();
    for k in 0..nfeat.min(chain.len().saturating_sub(16) / 12) {
        let e = 16 + k * 12;
        let (kind, setting) = (u16be(chain, e), u16be(chain, e + 2));
        if has(kind, setting) || (kind == LETTER_CASE && setting == SMALL_CAPS && has(LOWER_CASE, LOWER_CASE_SMALL_CAPS)) {
            flags = (flags & u32be(chain, e + 8)) | u32be(chain, e + 4);
        }
    }
    flags
}

pub(crate) fn apply(morx: &[u8], buf: &mut Vec<Info>, num_glyphs: u16, rtl: bool, vertical: bool, gdef: Option<Gdef>, asked: &[Setting]) {
    let version = u16be(morx, 0);
    if !(2..=3).contains(&version) || buf.is_empty() {
        return;
    }
    let ops = (buf.len() as i64 * 4096).max(65536);
    let max_len = (buf.len() * 256).max(65536);
    let mut run = Run { buf, p: 0, ops, max_len, gdef };
    let mut reversed = false;
    let mut at = 8usize;
    for _ in 0..u32be(morx, 4).min(1024) {
        let Some(chain) = morx.get(at..) else { break };
        let (len, nfeat, nsub) = (u32be(chain, 4) as usize, u32be(chain, 8) as usize, u32be(chain, 12) as usize);
        if len < 16 || len > chain.len() {
            break;
        }
        let chain = &chain[..len];
        let flags = chain_flags(chain, nfeat, asked);
        let mut s = 16usize.saturating_add(nfeat.saturating_mul(12));
        for _ in 0..nsub {
            let Some(sub) = chain.get(s..) else { break };
            let (slen, coverage, sflags) = (u32be(sub, 0) as usize, u32be(sub, 4), u32be(sub, 8));
            if slen < 12 || slen > sub.len() {
                break;
            }
            s += slen;
            if flags & sflags == 0 {
                continue;
            }
            let (any_dir, vert) = (coverage & 0x2000_0000 != 0, coverage & 0x8000_0000 != 0);
            if !any_dir && vertical != vert {
                continue;
            }
            let (logical, backwards) = (coverage & 0x1000_0000 != 0, coverage & 0x4000_0000 != 0);
            let reverse = if logical { backwards } else { backwards != rtl };
            if reverse != reversed {
                run.buf.reverse();
                reversed = reverse;
            }
            let d = &sub[12..slen];
            if !starts(coverage & 0xFF, d, run.buf, num_glyphs) {
                continue;
            }
            match coverage & 0xFF {
                0 => rearrangement(d, &mut run, num_glyphs),
                1 => contextual(d, &mut run, num_glyphs),
                2 => ligature(d, &mut run, num_glyphs),
                4 => noncontextual(d, &mut run, num_glyphs),
                5 => insertion(d, &mut run, num_glyphs),
                _ => {}
            }
        }
        // each chain starts in the run's own order
        if reversed {
            run.buf.reverse();
            reversed = false;
        }
        at += len;
    }
}

/// Whether a glyph of the run can start the subtable's work (HarfBuzz skips the subtable otherwise, which
/// is more than speed: a glyph the class table does not name, class 1, cannot start it even when the
/// machine would leave its first state on class 1): a glyph the class table gives a class whose entry
/// from the first state changes the state, marks or acts; for the one-for-one table, a glyph it names.
fn starts(kind: u32, d: &[u8], buf: &[Info], num_glyphs: u16) -> bool {
    if kind == 4 {
        return buf.iter().any(|g| g.id != DELETED && lookup(d, g.id, num_glyphs).is_some());
    }
    let Some(m) = Machine::new(d, num_glyphs) else { return false };
    let (size, initiable, actionable): (usize, u16, fn(u16, &[u8]) -> bool) = match kind {
        0 => (4, 0x8000, |f, _| f & 0xF != 0),
        1 => (8, 0x8000, |_, e| u16be(e, 0) != 0xFFFF || u16be(e, 2) != 0xFFFF),
        2 => (6, 0x8000, |f, _| f & 0x2000 != 0),
        5 => (8, 0x8000, |f, e| f & 0x03FF != 0 && (u16be(e, 0) != 0xFFFF || u16be(e, 2) != 0xFFFF)),
        _ => return false,
    };
    // only the classes the run has are read (each at most once a glyph)
    let starts_from = |c: u16| m.entry(0, c, size).is_some_and(|(next, flags, e)| next != 0 || flags & initiable != 0 || actionable(flags, e));
    buf.iter().any(|g| if g.id == DELETED { starts_from(DELETED_GLYPH) } else { lookup(m.class_table, g.id, num_glyphs).is_some_and(|c| (c as usize) < m.classes && starts_from(c)) })
}

/// The state machine's walk (HarfBuzz's driver): the class of the glyph at the place (end of text past
/// the last), the entry, the action, the new state; the place moves on unless the entry says not to
/// (then a step of the budget is spent, and when it runs out it moves on anyway).
fn drive(m: &Machine, size: usize, run: &mut Run, mut act: impl FnMut(&mut Run, u16, &[u8])) {
    run.p = 0;
    let mut state = 0u16;
    loop {
        let class = if run.p < run.buf.len() { m.class(run.buf[run.p].id) } else { END_OF_TEXT };
        let Some((next, flags, data)) = m.entry(state, class, size) else { break };
        act(run, flags, data);
        state = next;
        if run.p >= run.buf.len() {
            break;
        }
        if flags & DONT_ADVANCE == 0 || {
            run.ops -= 1;
            run.ops < 0
        } {
            run.p += 1;
        }
    }
}

fn rearrangement(d: &[u8], run: &mut Run, num_glyphs: u16) {
    let Some(m) = Machine::new(d, num_glyphs) else { return };
    let (mut start, mut end) = (0usize, 0usize);
    drive(&m, 4, run, |run, flags, _| {
        if flags & 0x8000 != 0 {
            start = run.p;
        }
        if flags & 0x2000 != 0 {
            end = (run.p + 1).min(run.buf.len());
        }
        // the verb: how many glyphs move from each end (3: two, swapped)
        const MAP: [u8; 16] = [0x00, 0x10, 0x01, 0x11, 0x20, 0x02, 0x12, 0x21, 0x30, 0x03, 0x13, 0x31, 0x22, 0x32, 0x23, 0x33];
        let verb = flags & 0xF;
        if verb == 0 || start >= end || end > run.buf.len() {
            return;
        }
        let v = MAP[verb as usize];
        let (l, r) = (((v >> 4) as usize).min(2), ((v & 0xF) as usize).min(2));
        let (rev_l, rev_r) = (v >> 4 == 3, v & 0xF == 3);
        if end - start < l + r || end - start > 64 {
            return;
        }
        let upto = (run.p + 1).min(run.buf.len());
        merge_clusters(run.buf, start, upto);
        merge_clusters(run.buf, start, end);
        let g = &mut run.buf[start..end];
        let n = g.len();
        let (left, right): (Vec<Info>, Vec<Info>) = (g[..l].to_vec(), g[n - r..].to_vec());
        g.copy_within(l..n - r, r);
        g[..r].copy_from_slice(&right);
        g[n - l..].copy_from_slice(&left);
        if rev_l {
            g.swap(n - 1, n - 2);
        }
        if rev_r {
            g.swap(0, 1);
        }
    });
}

fn contextual(d: &[u8], run: &mut Run, num_glyphs: u16) {
    let Some(m) = Machine::new(d, num_glyphs) else { return };
    let subs = m.table(16);
    let sub = |k: u16| -> Option<&[u8]> {
        if k == 0xFFFF {
            return None;
        }
        let o = u32be(subs.get(k as usize * 4..)?, 0) as usize;
        subs.get(o..)
    };
    let (mut mark, mut mark_set) = (0usize, false);
    drive(&m, 8, run, |run, flags, e| {
        let len = run.buf.len();
        // at the end, nothing unless a mark was set (as Core Text)
        if run.p == len && !mark_set {
            return;
        }
        let (mi, ci) = (u16be(e, 0), u16be(e, 2));
        if let (Some(t), Some(g)) = (sub(mi), run.buf.get(mark).map(|x| x.id)) {
            if let Some(r) = lookup(t, g, num_glyphs) {
                run.set(mark, r);
            }
        }
        let cur = run.p.min(len - 1);
        if let Some(t) = sub(ci) {
            if let Some(r) = lookup(t, run.buf[cur].id, num_glyphs) {
                run.set(cur, r);
            }
        }
        if flags & 0x8000 != 0 {
            mark_set = true;
            mark = run.p;
        }
    });
}

fn noncontextual(d: &[u8], run: &mut Run, num_glyphs: u16) {
    for i in 0..run.buf.len() {
        let g = run.buf[i].id;
        if g == DELETED {
            continue;
        }
        if let Some(r) = lookup(d, g, num_glyphs) {
            run.set(i, r);
        }
    }
}

fn ligature(d: &[u8], run: &mut Run, num_glyphs: u16) {
    let Some(m) = Machine::new(d, num_glyphs) else { return };
    let (actions, components, ligatures) = (m.table(16), m.table(20), m.table(24));
    const MAX: usize = 64;
    let mut stack = [0usize; MAX];
    let mut depth = 0usize;
    drive(&m, 6, run, |run, flags, e| {
        if flags & 0x8000 != 0 {
            // never the same place twice (after DONT_ADVANCE)
            if depth > 0 && stack[(depth - 1) % MAX] == run.p {
                depth -= 1;
            }
            stack[depth % MAX] = run.p;
            depth += 1;
        }
        if flags & 0x2000 == 0 || depth == 0 || run.p >= run.buf.len() {
            return;
        }
        let end = run.p;
        let mut k = u16be(e, 0) as usize;
        let mut cursor = depth;
        let mut lig_idx = 0u32;
        loop {
            if cursor == 0 {
                depth = 0;
                break;
            }
            cursor -= 1;
            let at = stack[cursor % MAX];
            if at >= run.buf.len() {
                break;
            }
            let Some(a) = actions.get(k * 4..k * 4 + 4).map(|b| u32be(b, 0)) else { break };
            let mut off = a & 0x3FFF_FFFF;
            if off & 0x2000_0000 != 0 {
                off |= 0xC000_0000;
            }
            let ci = (run.buf[at].id as u32).wrapping_add(off) as usize;
            let Some(c) = components.get(ci.wrapping_mul(2)..ci.wrapping_mul(2).wrapping_add(2)).map(|b| u16be(b, 0)) else { break };
            let Some(next) = lig_idx.checked_add(c as u32) else { break };
            lig_idx = next;
            if a & 0xC000_0000 != 0 {
                let li = lig_idx as usize;
                let Some(lig) = ligatures.get(li * 2..li * 2 + 2).map(|b| u16be(b, 0)) else { break };
                run.set(at, lig);
                let lig_end = stack[(depth - 1) % MAX] + 1;
                // the components after the first are deleted
                while depth - 1 > cursor {
                    depth -= 1;
                    let d = stack[depth % MAX];
                    run.set(d, DELETED);
                }
                let lig_end = lig_end.min(run.buf.len());
                merge_clusters(run.buf, at, lig_end);
            }
            k += 1;
            if a & 0x8000_0000 != 0 {
                break;
            }
        }
        run.p = end;
    });
}

fn insertion(d: &[u8], run: &mut Run, num_glyphs: u16) {
    let Some(m) = Machine::new(d, num_glyphs) else { return };
    let glyphs = m.table(16);
    let mut mark = 0usize;
    // the glyphs `start..start + count` of the insertion list put at `q`: after the glyph there, or before
    // it (`before`, or at the end); each a copy of that glyph (at the end, of the last); how many went in
    let insert = |run: &mut Run, q: usize, start: u16, count: usize, before: bool| -> usize {
        let list: Vec<u16> = (0..count).map_while(|k| glyphs.get((start as usize + k) * 2..(start as usize + k) * 2 + 2).map(|b| u16be(b, 0))).collect();
        if list.len() != count {
            return 0;
        }
        // the glyph copied: the one at `q`, or at the end the last
        let Some(src) = run.buf.get(q).or_else(|| q.checked_sub(1).and_then(|k| run.buf.get(k))).copied() else { return 0 };
        let at = if q < run.buf.len() && !before { q + 1 } else { q };
        let mut n = 0;
        for &g in &list {
            if run.buf.len() >= run.max_len {
                break;
            }
            let mut x = src;
            x.id = g;
            x.done |= crate::ot::SUBSTITUTED;
            if let Some(d) = &run.gdef {
                x.class = d.class(g);
            }
            run.buf.insert(at + n, x);
            n += 1;
        }
        n
    };
    drive(&m, 8, run, |run, flags, e| {
        let (cur_i, marked_i) = (u16be(e, 0), u16be(e, 2));
        let mark_here = run.p;
        if marked_i != 0xFFFF {
            let count = (flags & 0x1F) as usize;
            run.ops -= count as i64;
            if run.ops <= 0 {
                return;
            }
            let end = run.p;
            let n = insert(run, mark.min(run.buf.len()), marked_i, count, flags & 0x0400 != 0);
            run.p = end + n;
        }
        if flags & 0x8000 != 0 {
            mark = mark_here;
        }
        if cur_i != 0xFFFF {
            let count = ((flags & 0x03E0) >> 5) as usize;
            run.ops -= count as i64;
            if run.ops < 0 {
                return;
            }
            let end = run.p;
            let n = insert(run, end, cur_i, count, flags & 0x0800 != 0);
            run.p = if flags & DONT_ADVANCE != 0 { end } else { end + n };
        }
    });
}

/// Takes the deleted glyphs out, their clusters given to their neighbours (HarfBuzz's
/// `delete_glyphs_inplace`).
pub(crate) fn remove_deleted(buf: &mut Vec<Info>) {
    if !buf.iter().any(|g| g.id == DELETED) {
        return;
    }
    let mut out: Vec<Info> = Vec::with_capacity(buf.len());
    let n = buf.len();
    for i in 0..n {
        let g = buf[i];
        if g.id != DELETED {
            out.push(g);
            continue;
        }
        let cl = g.cluster;
        if i + 1 < n && buf[i + 1].cluster == cl {
            continue;
        }
        if let Some(last) = out.last().map(|x| x.cluster) {
            if cl < last {
                for x in out.iter_mut().rev().take_while(|x| x.cluster == last) {
                    x.cluster = cl;
                }
            }
            continue;
        }
        if i + 1 < n {
            merge_clusters(buf, i, i + 2);
        }
    }
    *buf = out;
}

#[cfg(test)]
mod feature_tests {
    use super::*;

    /// A `feat` table with records (type, settings, flags), sorted by type.
    fn feat(records: &[(u16, u16, u16)]) -> Vec<u8> {
        let mut t = vec![0, 1, 0, 0, 0, records.len() as u8, 0, 0, 0, 0, 0, 0];
        for &(k, n, f) in records {
            for v in [k, n, 0, 0, f, 256] {
                t.extend(v.to_be_bytes());
            }
        }
        t
    }

    #[test]
    fn tags_become_settings() {
        // Ligatures (1, pairs), Letter Case (3, exclusive), Character Alternatives (17, exclusive)
        let f = feat(&[(1, 4, 0), (3, 2, 0x8000), (17, 3, 0x8000)]);
        let s = |k, v, e| Setting { kind: k, setting: v, exclusive: e };
        // liga off and dlig on: two pairs of one type, sorted by setting; liga's second ask dropped
        assert_eq!(requested(Some(&f), &[(*b"dlig", 1), (*b"liga", 0), (*b"liga", 1)]), [s(1, 3, false), s(1, 4, false)]);
        // smcp by Letter Case when there is no Lower Case; aalt by number; a tag with no type: nothing
        assert_eq!(requested(Some(&f), &[(*b"smcp", 1), (*b"aalt", 2), (*b"onum", 1)]), [s(17, 2, true), s(37, 1, true)]);
        // an exclusive type kept once: the first asked
        assert_eq!(requested(Some(&f), &[(*b"aalt", 1), (*b"aalt", 2)]), [s(17, 1, true)]);
        // no feat, or one too short: nothing asked
        assert!(requested(None, &[(*b"liga", 0)]).is_empty() && requested(Some(&f[..8]), &[(*b"liga", 0)]).is_empty());
        // a count larger than the table: only the records there
        let mut long = f.clone();
        long[5] = 200;
        assert_eq!(requested(Some(&long), &[(*b"aalt", 1)]), [s(17, 1, true)]);
        for k in 0..f.len() {
            requested(Some(&f[..k]), &[(*b"liga", 0), (*b"smcp", 1), (*b"aalt", 9)]);
        }
        // every tag in the map, sorted for the search
        assert!(FEATURE_MAP.windows(2).all(|w| w[0].0 < w[1].0) && FEATURE_MAP.len() == 78);
    }

    #[test]
    fn chain_flags_turn_on_and_off() {
        // defaults 0b0111; entries: (1, 3) takes bit 1 off; (3, 3) sets bit 3; (1, 2) sets bit 1
        let mut c = vec![];
        c.extend(0b0111u32.to_be_bytes());
        c.extend([0u8; 12]);
        for (k, v, on, off) in [(1u16, 3u16, 0u32, !0b10u32), (3, 3, 0b1000, !0), (1, 2, 0b10, !0)] {
            c.extend(k.to_be_bytes());
            c.extend(v.to_be_bytes());
            c.extend(on.to_be_bytes());
            c.extend(off.to_be_bytes());
        }
        let s = |k, v| Setting { kind: k, setting: v, exclusive: false };
        assert_eq!(chain_flags(&c, 3, &[]), 0b0111);
        assert_eq!(chain_flags(&c, 3, &[s(1, 3)]), 0b0101);
        // Letter Case's small capitals by Lower Case's
        assert_eq!(chain_flags(&c, 3, &[s(1, 3), s(37, 1)]), 0b1101);
        // entries past the chain are not read
        assert_eq!(chain_flags(&c, 300, &[s(1, 3)]), 0b0101);
        assert_eq!(chain_flags(&c[..40], 3, &[s(1, 3)]), 0b0101);
    }
}
