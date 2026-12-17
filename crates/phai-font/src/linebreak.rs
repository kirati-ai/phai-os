//! Where a line may break, for any text: Unicode's line breaking algorithm (UAX #14, Unicode 18, rules
//! LB1-LB31) with CSS Text 3's `line-break` and `word-break`, and Thai (class SA) broken between its
//! words by the dictionary ([`Words`]) instead of never.
//!
//! One pass over the text, a few units of look-behind and look-ahead each: the work grows with the
//! text's length, never its square, and a page of a million letters is broken in one go.
//!
//! ```
//! use phai_font::linebreak::{line_breaks, LineBreakOptions};
//! let s = "ระบบติดตั้งเสร็จ ok";
//! let b = line_breaks(s, &LineBreakOptions::default());
//! assert_eq!(b.iter().map(|b| b.at).collect::<Vec<_>>(), vec!["ระบบ".len(), "ระบบติดตั้ง".len(), "ระบบติดตั้งเสร็จ ".len(), s.len()]);
//! ```

use crate::shape::Words;
use crate::ucd::{self, lb::*};

/// CSS `line-break` (CSS Text 3, 5.3): how strictly breaks around CJK punctuation and small kana are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Strictness {
    /// Fewer rules: breaks also before iteration marks and some Japanese punctuation.
    Loose,
    /// The usual: breaks before small kana (CJ) allowed.
    #[default]
    Normal,
    /// No break before small kana (CJ as NS, UAX #14's default).
    Strict,
    /// A break between any two typographic letters (grapheme clusters), spaces and punctuation included.
    Anywhere,
}

/// CSS `word-break` (CSS Text 3, 5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WordOption {
    #[default]
    Normal,
    /// Letters and digits may break anywhere, as CJK does.
    BreakAll,
    /// CJK letters keep together as words do.
    KeepAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineBreakOptions {
    pub strictness: Strictness,
    pub word: WordOption,
    /// Thai broken between its words by the dictionary (true), or never inside a run of Thai letters as
    /// UAX #14 does without one (false: the conformance tests' way).
    pub dictionary: bool,
}

impl Default for LineBreakOptions {
    fn default() -> Self {
        LineBreakOptions { strictness: Strictness::Normal, word: WordOption::Normal, dictionary: true }
    }
}

/// A place a line may break: before the byte `at` of the text (never 0; the text's end is the last).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineBreak {
    pub at: usize,
    /// It must break here (after a line feed, a paragraph separator...), not only may.
    pub hard: bool,
}

/// One unit of UAX #14 after LB9: a character and the combining marks that hang on it.
#[derive(Clone, Copy)]
struct Unit {
    /// Byte offset where it starts.
    at: usize,
    class: u8,
    /// Its first character, for rules that look at the character itself (quotation marks, East Asian width).
    base: char,
    /// Its last character (LB8a looks at a ZWJ that ends it).
    last: char,
    /// Thai letters (SA) the dictionary breaks.
    thai: bool,
}

/// LB1 and CSS's options: the class a character is broken by.
fn resolve(c: char, o: &LineBreakOptions) -> u8 {
    let k = ucd::line_break(c);
    let k = match k {
        AI | SG | XX => AL,
        SA => {
            if ucd::mark(c) {
                CM
            } else {
                AL
            }
        }
        CJ => {
            if o.strictness == Strictness::Strict {
                NS
            } else {
                ID
            }
        }
        _ => k,
    };
    // CSS line-break: loose lets lines break before iteration marks and the kana prolonged sound marks
    let k = if o.strictness == Strictness::Loose && matches!(c, '\u{3005}' | '\u{303B}' | '\u{309D}' | '\u{309E}' | '\u{30FD}' | '\u{30FE}' | '\u{301C}' | '\u{30A0}') { ID } else { k };
    match o.word {
        // break-all: letters and digits as ideographs (marks still hang on their letter)
        WordOption::BreakAll if matches!(k, AL | HL | NU) => ID,
        // keep-all: ideographs and Hangul keep together as letters do
        WordOption::KeepAll if matches!(k, ID | H2 | H3 | JL | JV | JT) => AL,
        _ => k,
    }
}

fn is_ea(c: char) -> bool {
    ucd::east_asian_wide(c)
}

/// The places `text` may break a line, in order; the text's end (when not empty) is the last, hard.
pub fn line_breaks(text: &str, o: &LineBreakOptions) -> Vec<LineBreak> {
    if text.is_empty() {
        return vec![];
    }
    if o.strictness == Strictness::Anywhere {
        return anywhere(text);
    }
    // LB9 and LB10: units of a character and the marks (CM, ZWJ) that hang on it
    let mut units: Vec<Unit> = Vec::with_capacity(text.len() / 2 + 1);
    for (i, c) in text.char_indices() {
        let k = resolve(c, o);
        let thai = ucd::line_break(c) == SA && ('\u{0E00}'..='\u{0E7F}').contains(&c);
        if matches!(k, CM | ZWJ) {
            if let Some(u) = units.last_mut().filter(|u| !matches!(u.class, BK | CR | LF | NL | SP | ZW)) {
                u.last = c;
                u.thai &= thai;
                continue;
            }
            units.push(Unit { at: i, class: AL, base: c, last: c, thai });
            continue;
        }
        units.push(Unit { at: i, class: k, base: c, last: c, thai });
    }
    let n = units.len();
    // look-behind kept as we go: the last unit before k that is not a space, and whether the units
    // before k are NU (SY | IS)* (LB25); the run of regional indicators (LB30a)
    let mut out = Vec::new();
    let mut nonsp: Option<usize> = None; // the last non-SP unit before the boundary
    let mut nu_run = vec![false; n];
    let mut ri_run = 0usize;
    let cls = |j: usize| units[j].class;
    let next = |k: usize| units.get(k + 1).map(|u| u.class);
    for k in 0..n {
        nu_run[k] = cls(k) == NU || (matches!(cls(k), SY | IS) && k > 0 && nu_run[k - 1]);
        if k == 0 {
            continue;
        }
        let (a, b) = (cls(k - 1), cls(k));
        if a != SP {
            nonsp = Some(k - 1);
        }
        if a == RI {
            ri_run += 1;
        } else {
            ri_run = 0;
        }
        let before_sp = nonsp.map(cls);
        let br = rule(&units, k, a, b, before_sp, nonsp, &nu_run, ri_run, &next);
        match br {
            Some(Break::Hard) => out.push(LineBreak { at: units[k].at, hard: true }),
            Some(Break::Soft) => out.push(LineBreak { at: units[k].at, hard: false }),
            None => {}
        }
    }
    // Thai: the dictionary's word boundaries inside each run of Thai letters
    if o.dictionary {
        let words = Words::default();
        let mut extra = Vec::new();
        let mut k = 0;
        while k < n {
            if !units[k].thai {
                k += 1;
                continue;
            }
            let mut e = k;
            while e < n && units[e].thai {
                e += 1;
            }
            let end = units.get(e).map(|u| u.at).unwrap_or(text.len());
            let run = &text[units[k].at..end];
            for b in words.breaks(run) {
                extra.push(LineBreak { at: units[k].at + b, hard: false });
            }
            k = e;
        }
        if !extra.is_empty() {
            out.extend(extra);
            out.sort_by_key(|b| b.at);
            out.dedup_by_key(|b| b.at);
        }
    }
    // break-all makes letters break as ideographs do, but never inside one letter (a grapheme cluster:
    // ก and its SARA AM, a letter and its accent)
    if o.word == WordOption::BreakAll {
        let g = crate::grapheme::boundaries(text);
        out.retain(|b| b.hard || g.binary_search(&b.at).is_ok());
    }
    out.push(LineBreak { at: text.len(), hard: true });
    out
}

enum Break {
    Hard,
    Soft,
}

/// The rules LB4-LB31 at the boundary before unit `k`: a break (hard or soft), or none.
#[allow(clippy::too_many_arguments)]
fn rule(u: &[Unit], k: usize, a: u8, b: u8, before_sp: Option<u8>, nonsp: Option<usize>, nu_run: &[bool], ri_run: usize, next: &dyn Fn(usize) -> Option<u8>) -> Option<Break> {
    let soft = Some(Break::Soft);
    let ua = &u[k - 1];
    let ub = &u[k];
    // LB4, LB5: after a hard line end
    if a == BK || (a == CR && b != LF) || a == LF || a == NL {
        return Some(Break::Hard);
    }
    if a == CR && b == LF {
        return None;
    }
    // LB6, LB7
    if matches!(b, BK | CR | LF | NL | SP | ZW) {
        return None;
    }
    // LB8: ZW SP* ÷
    if before_sp == Some(ZW) {
        return soft;
    }
    // LB8a: ZWJ ×
    if ua.last == '\u{200D}' {
        return None;
    }
    // LB11, LB12, LB12a ([^SP HY HH] × GL: Unicode 18 keeps BA with GL)
    if a == WJ || b == WJ || a == GL {
        return None;
    }
    if b == GL && !matches!(a, SP | HY | HH) {
        return None;
    }
    // LB13
    if matches!(b, CL | CP | EX | SY) {
        return None;
    }
    // LB14: OP SP* ×
    if before_sp == Some(OP) {
        return None;
    }
    // LB15a: (sot | BK | CR | LF | NL | OP | QU | GL | SP | ZW) [\p{Pi}&QU] SP* ×
    if before_sp == Some(QU) {
        let q = nonsp.unwrap();
        if ucd::initial_punctuation(u[q].base) && (q == 0 || matches!(u[q - 1].class, BK | CR | LF | NL | OP | QU | GL | SP | ZW)) {
            return None;
        }
    }
    // LB15b: × [\p{Pf}&QU] ( SP | GL | WJ | CL | QU | CP | EX | IS | SY | BK | CR | LF | NL | ZW | eot )
    if b == QU && ucd::final_punctuation(ub.base) && next(k).is_none_or(|c| matches!(c, SP | GL | WJ | CL | QU | CP | EX | IS | SY | BK | CR | LF | NL | ZW)) {
        return None;
    }
    // LB15c: SP ÷ IS NU; LB15d: × IS
    if a == SP && b == IS && next(k) == Some(NU) {
        return soft;
    }
    if b == IS {
        return None;
    }
    // LB16: (CL | CP) SP* × NS; LB17: B2 SP* × B2
    if b == NS && matches!(before_sp, Some(CL | CP)) {
        return None;
    }
    if b == B2 && before_sp == Some(B2) {
        return None;
    }
    // LB18
    if a == SP {
        return soft;
    }
    // LB19: × [QU - Pi]; [QU - Pf] ×
    if b == QU && !ucd::initial_punctuation(ub.base) {
        return None;
    }
    if a == QU && !ucd::final_punctuation(ua.base) {
        return None;
    }
    // LB19a: quotation marks in text that is not East Asian
    if b == QU && (!is_ea(ua.base) || u.get(k + 1).is_none_or(|n| !is_ea(n.base))) {
        return None;
    }
    if a == QU && (!is_ea(ub.base) || k < 2 || !is_ea(u[k - 2].base)) {
        return None;
    }
    // LB20
    if a == CB || b == CB {
        return soft;
    }
    // LB20a: (sot | BK | CR | LF | NL | SP | ZW | CB | GL) (HY | HH) × (AL | HL)
    if matches!(a, HY | HH) && matches!(b, AL | HL) && (k < 2 || matches!(u[k - 2].class, BK | CR | LF | NL | SP | ZW | CB | GL)) {
        return None;
    }
    // LB21, LB21a: HL (HY | HH) × [^HL], LB21b
    if matches!(b, BA | HH | HY | NS) || a == BB {
        return None;
    }
    if k >= 2 && u[k - 2].class == HL && matches!(a, HY | HH) && b != HL {
        return None;
    }
    if a == SY && b == HL {
        return None;
    }
    // LB22
    if b == IN {
        return None;
    }
    // LB23, LB23a, LB24
    if (matches!(a, AL | HL) && b == NU) || (a == NU && matches!(b, AL | HL)) {
        return None;
    }
    if (a == PR && matches!(b, ID | EB | EM)) || (matches!(a, ID | EB | EM) && b == PO) {
        return None;
    }
    if (matches!(a, PR | PO) && matches!(b, AL | HL)) || (matches!(a, AL | HL) && matches!(b, PR | PO)) {
        return None;
    }
    // LB25: numbers with their signs and separators
    if matches!(b, PO | PR) && (nu_run[k - 1] || (matches!(a, CL | CP) && k >= 2 && nu_run[k - 2])) {
        return None;
    }
    if b == NU && nu_run[k - 1] {
        return None;
    }
    if matches!(a, PO | PR) && (b == NU || (b == OP && (next(k) == Some(NU) || (next(k) == Some(IS) && u.get(k + 2).map(|x| x.class) == Some(NU))))) {
        return None;
    }
    if matches!(a, HY | IS) && b == NU {
        return None;
    }
    // LB26, LB27: Korean syllables
    if (a == JL && matches!(b, JL | JV | H2 | H3)) || (matches!(a, JV | H2) && matches!(b, JV | JT)) || (matches!(a, JT | H3) && b == JT) {
        return None;
    }
    if (matches!(a, JL | JV | JT | H2 | H3) && b == PO) || (a == PR && matches!(b, JL | JV | JT | H2 | H3)) {
        return None;
    }
    // LB28
    if matches!(a, AL | HL) && matches!(b, AL | HL) {
        return None;
    }
    // LB28a: Brahmic orthographic syllables (U+25CC DOTTED CIRCLE stands for a letter)
    let aks = |x: &Unit| matches!(x.class, AK | AS) || x.base == '\u{25CC}';
    let ak = |x: &Unit| x.class == AK || x.base == '\u{25CC}';
    if a == AP && aks(ub) {
        return None;
    }
    if aks(ua) && matches!(b, VF | VI) {
        return None;
    }
    if a == VI && k >= 2 && aks(&u[k - 2]) && ak(ub) {
        return None;
    }
    if aks(ua) && aks(ub) && next(k) == Some(VF) {
        return None;
    }
    // LB29, LB30
    if a == IS && matches!(b, AL | HL) {
        return None;
    }
    if matches!(a, AL | HL | NU) && b == OP && !is_ea(ub.base) {
        return None;
    }
    if a == CP && !is_ea(ua.base) && matches!(b, AL | HL | NU) {
        return None;
    }
    // LB30a: regional indicators in pairs
    if a == RI && b == RI && ri_run % 2 == 1 {
        return None;
    }
    // LB30b
    if b == EM && (a == EB || (ucd::extended_pictographic(ua.base) && ucd::unassigned(ua.base))) {
        return None;
    }
    // LB31
    soft
}

/// `line-break: anywhere`: between every two grapheme clusters, and hard after line ends.
fn anywhere(text: &str) -> Vec<LineBreak> {
    let mut out: Vec<LineBreak> = crate::grapheme::boundaries(text)
        .into_iter()
        .filter(|&b| b > 0)
        .map(|b| {
            let prev = text[..b].chars().next_back().unwrap_or(' ');
            let hard = matches!(ucd::line_break(prev), BK | LF | NL) || (prev == '\r' && !text[b..].starts_with('\n'));
            LineBreak { at: b, hard: hard || b == text.len() }
        })
        .collect();
    out.dedup_by_key(|b| b.at);
    out
}
