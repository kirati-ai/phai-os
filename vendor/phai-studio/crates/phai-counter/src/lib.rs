//! Counter styles: how a list's numbers and a page's numbers are written (๑ ๒ ๓, ก ข ค, i ii iii,
//! 一 二 三...), as CSS Counter Styles Level 3 defines them (W3C, sections 3 to 7) and with Thai's
//! own `thai-alpha` from the W3C's Ready-made Counter Styles note. Written from the specifications
//! (phai-browser's request, Phai Studio docs/requests.md, plan ว1): the same numbers in phai-ui's
//! lists, phai-report's page numbers and Phai Browser's pages.
//!
//! [`Styles`] holds the predefined styles and any `@counter-style` rules a page or a program adds
//! ([`Styles::parse`]); [`Styles::text`] gives a value's representation (CSS's `counter()`), and
//! [`Styles::marker`] the list marker (with its prefix and suffix: `๑. `).
//!
//! ```
//! let s = phai_counter::Styles::new();
//! assert_eq!(s.marker("thai", 12), "๑๒. ");
//! assert_eq!(s.text("thai-alpha", 3), "ค");
//! assert_eq!(s.text("upper-roman", 1999), "MCMXCIX");
//! ```

use std::collections::HashMap;

mod parse;
mod predefined;
mod spelled;
pub mod word;

pub use parse::ParseError;
pub use spelled::{spell, thai as thai_words, Spelling};

/// How a style makes its representation (CSS Counter Styles 3, section 3.1), and the two complex
/// algorithms of section 7.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum System {
    Cyclic,
    Numeric,
    Alphabetic,
    Symbolic,
    Additive,
    /// Its first symbol stands for this value.
    Fixed(i64),
    /// Another style's system and symbols, with this rule's descriptors over them.
    Extends(String),
    /// Chinese longhand (section 7.1): formal or informal, simplified or traditional.
    Chinese { formal: bool, simplified: bool },
    /// `ethiopic-numeric` (section 7.2).
    Ethiopic,
    /// Not CSS: the number in words (Word's `cardinalText`, `thaiCounting`...; see [`Spelling`]).
    Spelled(Spelling),
    /// Not CSS: Word's letters (`lowerLetter`, `chicago`, `thaiLetters`): the symbols in turn,
    /// each round written once more (a... z, aa... zz, aaa...), the number of times counted round
    /// 30 as Word counts it (the 31st round is one letter again).
    WordRepeat,
    /// Not CSS: Word's digits in a list (`thaiNumbers`, `hindiNumbers`...): numeric, a value past
    /// 32767 taken round 32767 first, as Word's lists do (`decimal` alone does not).
    WordNumeric,
    /// Not CSS: Word's Roman numerals: past 3999 one more M for each thousand; a value past
    /// 32767 taken round 32767 first (Word's numbers there are 15 bits).
    WordRoman { upper: bool },
}

/// One end of a range: a number, or none (infinite).
pub type Bound = Option<i64>;

/// A counter style with every descriptor known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Style {
    pub name: String,
    pub system: System,
    pub symbols: Vec<String>,
    /// `additive-symbols`: weights from the largest down.
    pub additive: Vec<(u64, String)>,
    /// Before and after a negative value.
    pub negative: (String, String),
    pub prefix: String,
    pub suffix: String,
    /// The values it represents; none: `auto` (the system's own).
    pub range: Option<Vec<(Bound, Bound)>>,
    /// At least this many letters, the symbol to make them up with.
    pub pad: (usize, String),
    /// The style used for a value out of range or not representable.
    pub fallback: String,
}

impl Style {
    /// A style of `system` with `symbols`, every other descriptor its initial value.
    pub fn new(name: &str, system: System, symbols: &[&str]) -> Style {
        Style {
            name: name.into(),
            system,
            symbols: symbols.iter().map(|s| s.to_string()).collect(),
            additive: Vec::new(),
            negative: ("-".into(), String::new()),
            prefix: String::new(),
            suffix: ". ".into(),
            range: None,
            pad: (0, String::new()),
            fallback: "decimal".into(),
        }
    }
    /// With additive symbols (weight, symbol), largest first.
    pub fn additive(mut self, tuples: &[(u64, &str)]) -> Style {
        self.additive = tuples.iter().map(|(w, s)| (*w, s.to_string())).collect();
        self
    }
    pub fn suffix(mut self, s: &str) -> Style {
        self.suffix = s.into();
        self
    }
    pub fn prefix(mut self, s: &str) -> Style {
        self.prefix = s.into();
        self
    }
    pub fn negative(mut self, before: &str, after: &str) -> Style {
        self.negative = (before.into(), after.into());
        self
    }
    pub fn range(mut self, lo: Bound, hi: Bound) -> Style {
        self.range = Some(vec![(lo, hi)]);
        self
    }
    pub fn pad(mut self, n: usize, s: &str) -> Style {
        self.pad = (n, s.into());
        self
    }

    /// Whether it puts a negative sign on negative values (section 3.3).
    fn uses_negative(&self) -> bool {
        matches!(self.system, System::Symbolic | System::Alphabetic | System::Numeric | System::Additive | System::Chinese { .. })
    }

    /// The range `auto` means for its system (section 3.5).
    fn auto_range(&self) -> (Bound, Bound) {
        match self.system {
            System::Alphabetic | System::Symbolic | System::Ethiopic | System::WordRepeat | System::WordRoman { .. } => (Some(1), None),
            System::WordNumeric => (Some(0), None),
            System::Spelled(_) => (Some(0), None),
            System::Additive => (Some(0), None),
            System::Chinese { .. } => (Some(-9999), Some(9999)),
            _ => (None, None),
        }
    }

    fn in_range(&self, v: i64) -> bool {
        let inside = |(lo, hi): (Bound, Bound)| lo.is_none_or(|l| v >= l) && hi.is_none_or(|h| v <= h);
        match &self.range {
            None => inside(self.auto_range()),
            Some(r) => r.iter().any(|b| inside(*b)),
        }
    }

    /// The system's own representation of `v` (already made positive where a sign is used), or
    /// none when the system cannot represent it (section 3.1).
    fn initial(&self, v: i64) -> Option<String> {
        let n = self.symbols.len() as i64;
        let sym = |i: i64| self.symbols[i as usize].clone();
        match &self.system {
            System::Cyclic => (n > 0).then(|| sym((v - 1).rem_euclid(n))),
            System::Fixed(first) => {
                let i = v.checked_sub(*first)?;
                (0..n).contains(&i).then(|| sym(i))
            }
            System::Symbolic => {
                if n == 0 || v < 1 {
                    return None;
                }
                let s = sym((v - 1) % n);
                Some(s.repeat(((v - 1) / n + 1) as usize))
            }
            System::Alphabetic => {
                if n < 2 || v < 1 {
                    return None;
                }
                let mut v = v;
                let mut out = Vec::new();
                while v > 0 {
                    v -= 1;
                    out.push(sym(v % n));
                    v /= n;
                }
                out.reverse();
                Some(out.concat())
            }
            System::Numeric | System::WordNumeric => {
                let v = if matches!(self.system, System::WordNumeric) && v > 32767 { v % 32767 } else { v };
                if n < 2 || v < 0 {
                    return None;
                }
                if v == 0 {
                    return Some(sym(0));
                }
                let mut v = v;
                let mut out = Vec::new();
                while v > 0 {
                    out.push(sym(v % n));
                    v /= n;
                }
                out.reverse();
                Some(out.concat())
            }
            System::Additive => additive(&self.additive, v),
            System::Chinese { formal, simplified } => Some(chinese(v, *formal, *simplified)),
            System::Ethiopic => (v >= 1).then(|| ethiopic(v as u64)),
            System::Spelled(how) => spell(v, *how),
            System::WordRepeat => {
                if n == 0 || v < 1 {
                    return None;
                }
                let times = ((v - 1) / n) % 30 + 1;
                Some(sym((v - 1) % n).repeat(times as usize))
            }
            System::WordRoman { upper } => {
                let v = if v > 32767 { v % 32767 } else { v };
                (v >= 1).then(|| word_roman(v, *upper))
            }
            System::Extends(_) => None,
        }
    }
}

/// Roman numerals with as many M's as there are thousands (Word writes 4000 as MMMM).
fn word_roman(v: i64, upper: bool) -> String {
    let mut out = "M".repeat((v / 1000) as usize);
    let table = [(900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"), (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")];
    let mut v = v % 1000;
    for (w, r) in table {
        while v >= w {
            out.push_str(r);
            v -= w;
        }
    }
    if upper {
        out
    } else {
        out.to_lowercase()
    }
}

/// The additive algorithm (section 3.1.6): from the largest weight down, each symbol as many times
/// as it fits; none when something is left over.
fn additive(tuples: &[(u64, String)], v: i64) -> Option<String> {
    if v < 0 {
        return None;
    }
    let mut value = v as u64;
    if value == 0 {
        return tuples.iter().find(|(w, _)| *w == 0).map(|(_, s)| s.clone());
    }
    let mut out = String::new();
    for (w, s) in tuples {
        if *w == 0 || *w > value {
            continue;
        }
        let reps = value / w;
        out.push_str(&s.repeat(reps as usize));
        value -= w * reps;
        if value == 0 {
            return Some(out);
        }
    }
    None
}

/// Chinese longhand (section 7.1.1): digits with 十 百 千 (拾 佰 仟 formal) after each non-zero one
/// but the last; informal 10 to 19 drop their leading 一; zeros at the end dropped and runs of zeros
/// within made one; 零 alone for zero. `v` is never negative here (the sign is the style's).
fn chinese(v: i64, formal: bool, simplified: bool) -> String {
    let digits: [&str; 10] = match (formal, simplified) {
        (false, _) => ["零", "一", "二", "三", "四", "五", "六", "七", "八", "九"],
        (true, true) => ["零", "壹", "贰", "叁", "肆", "伍", "陆", "柒", "捌", "玖"],
        (true, false) => ["零", "壹", "貳", "參", "肆", "伍", "陸", "柒", "捌", "玖"],
    };
    let markers: [&str; 4] = if formal { ["", "拾", "佰", "仟"] } else { ["", "十", "百", "千"] };
    if v == 0 {
        return digits[0].into();
    }
    // the four places, thousands first: (digit, marker)
    let place = |i: u32| ((v / 10i64.pow(i)) % 10) as usize;
    let mut parts: Vec<(usize, &str)> = (0..4).rev().map(|i| (place(i), if place(i) == 0 { "" } else { markers[i as usize] })).collect();
    // leading zeros are not written
    while parts.first().is_some_and(|p| p.0 == 0) {
        parts.remove(0);
    }
    // trailing zeros dropped, runs of zeros within made one
    while parts.last().is_some_and(|p| p.0 == 0) {
        parts.pop();
    }
    let mut out = String::new();
    let mut last_zero = false;
    let informal_teen = !formal && (10..=19).contains(&v);
    for (i, (d, m)) in parts.iter().enumerate() {
        if *d == 0 {
            if !last_zero {
                out.push_str(digits[0]);
            }
            last_zero = true;
            continue;
        }
        last_zero = false;
        if !(informal_teen && i == 0) {
            out.push_str(digits[*d]);
        }
        out.push_str(m);
    }
    out
}

/// `ethiopic-numeric` (section 7.2): the number in groups of two digits from the right; a group of
/// zero, the first group when it is 1, and an odd group of 1 lose their digits; odd groups (but
/// those that were zero) take ፻, even groups but the last take ፼.
fn ethiopic(v: u64) -> String {
    if v == 1 {
        return "፩".into();
    }
    const ONES: [&str; 10] = ["", "፩", "፪", "፫", "፬", "፭", "፮", "፯", "፰", "፱"];
    const TENS: [&str; 10] = ["", "፲", "፳", "፴", "፵", "፶", "፷", "፸", "፹", "፺"];
    let mut groups = Vec::new();
    let mut n = v;
    while n > 0 {
        groups.push(n % 100);
        n /= 100;
    }
    let last = groups.len() - 1;
    let mut out = Vec::new();
    for (i, g) in groups.iter().enumerate() {
        let mut s = String::new();
        let drop = *g == 0 || (i == last && *g == 1) || (i % 2 == 1 && *g == 1);
        if !drop {
            s.push_str(TENS[(*g / 10) as usize]);
            s.push_str(ONES[(*g % 10) as usize]);
        }
        if i % 2 == 1 && *g != 0 {
            s.push('፻');
        }
        if i % 2 == 0 && i != 0 {
            s.push('፼');
        }
        out.push(s);
    }
    out.reverse();
    out.concat()
}

/// How many letters `s` is to a reader: grapheme clusters, a base letter with its marks one
/// (Thai's vowels above and below and its tone marks, and the general combining marks).
pub fn letters(s: &str) -> usize {
    s.chars().filter(|c| !is_mark(*c)).count()
}

fn is_mark(c: char) -> bool {
    matches!(c as u32,
        0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x0610..=0x061A | 0x064B..=0x065F
        | 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x0EB1 | 0x0EB4..=0x0EBC | 0x0EC8..=0x0ECD
        | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F | 0x200D | 0xFE0F)
}

/// The counter styles known: the predefined ones and those added.
#[derive(Debug, Clone)]
pub struct Styles {
    rules: HashMap<String, parse::Rule>,
    resolved: HashMap<String, Style>,
}

impl Default for Styles {
    fn default() -> Self {
        Styles::new()
    }
}

/// How deep fallbacks and extends may go before decimal is used (a loop among rules).
const DEPTH: usize = 16;

impl Styles {
    /// The predefined styles of CSS Counter Styles 3 and Ready-made's `thai-alpha`.
    pub fn new() -> Styles {
        let mut s = Styles { rules: HashMap::new(), resolved: HashMap::new() };
        for st in predefined::all().into_iter().chain(word::styles()) {
            s.resolved.insert(st.name.clone(), st);
        }
        s
    }

    /// Adds the `@counter-style` rules in `css` (a style sheet; other rules are skipped). A rule
    /// for a name already known replaces it, except `decimal`, `disc`, `circle`, `square`,
    /// `disclosure-open` and `disclosure-closed`, and `none`, which cannot be redefined.
    pub fn parse(&mut self, css: &str) -> Result<usize, ParseError> {
        let rules = parse::rules(css)?;
        let n = rules.len();
        for r in rules {
            self.rules.insert(r.name.clone(), r);
        }
        self.resolve_all();
        Ok(n)
    }

    /// Adds one style made in code.
    pub fn add(&mut self, style: Style) {
        self.rules.remove(&style.name);
        self.resolved.insert(style.name.clone(), style);
    }

    fn resolve_all(&mut self) {
        let names: Vec<String> = self.rules.keys().cloned().collect();
        for n in names {
            if parse::FIXED_NAMES.contains(&n.as_str()) {
                continue;
            }
            if let Some(st) = self.resolve(&n, 0) {
                self.resolved.insert(n, st);
            }
        }
    }

    /// A rule's style, its `extends` followed (to a resolved style; a loop or a name not known
    /// makes it extend decimal, as the spec says).
    fn resolve(&self, name: &str, depth: usize) -> Option<Style> {
        let r = self.rules.get(name)?;
        let base: Style = match &r.system {
            Some(System::Extends(b)) if depth < DEPTH && b != name => {
                if self.rules.contains_key(b.as_str()) && !parse::FIXED_NAMES.contains(&b.as_str()) {
                    self.resolve(b, depth + 1).unwrap_or_else(|| self.get("decimal").clone())
                } else {
                    self.resolved.get(b).cloned().unwrap_or_else(|| self.get("decimal").clone())
                }
            }
            Some(System::Extends(_)) => self.get("decimal").clone(),
            Some(sys) => {
                let mut s = Style::new(name, sys.clone(), &[]);
                s.symbols = r.symbols.clone().unwrap_or_default();
                s.additive = r.additive.clone().unwrap_or_default();
                s
            }
            None => {
                let mut s = Style::new(name, System::Symbolic, &[]);
                s.symbols = r.symbols.clone().unwrap_or_default();
                s
            }
        };
        let mut s = base;
        s.name = name.to_string();
        if let Some(v) = &r.negative {
            s.negative = v.clone();
        }
        if let Some(v) = &r.prefix {
            s.prefix = v.clone();
        }
        if let Some(v) = &r.suffix {
            s.suffix = v.clone();
        }
        if let Some(v) = &r.range {
            s.range = v.clone();
        }
        if let Some(v) = &r.pad {
            s.pad = v.clone();
        }
        if let Some(v) = &r.fallback {
            s.fallback = v.clone();
        }
        // a rule whose symbols do not suit its system is not used (section 3.1)
        let ok = match &s.system {
            System::Cyclic | System::Fixed(_) | System::Symbolic => !s.symbols.is_empty(),
            System::Alphabetic | System::Numeric => s.symbols.len() >= 2,
            System::Additive => !s.additive.is_empty(),
            _ => true,
        };
        ok.then_some(s)
    }

    /// Style `name`, or decimal when it is not known.
    pub fn get(&self, name: &str) -> &Style {
        self.resolved.get(name).or_else(|| self.resolved.get("decimal")).expect("decimal is always there")
    }

    /// Whether `name` is known.
    pub fn has(&self, name: &str) -> bool {
        self.resolved.contains_key(name)
    }

    /// `value` in style `name`, without prefix or suffix (CSS's `counter(c, name)`). `none` gives
    /// nothing; a name not known is decimal.
    pub fn text(&self, name: &str, value: i64) -> String {
        if name == "none" {
            return String::new();
        }
        self.represent(name, value, 0)
    }

    /// The list marker: the prefix, the representation, the suffix (`๑. `).
    pub fn marker(&self, name: &str, value: i64) -> String {
        if name == "none" {
            return String::new();
        }
        let st = self.get(name);
        format!("{}{}{}", st.prefix, self.text(name, value), st.suffix)
    }

    /// Section 3.0's "generate a counter representation".
    fn represent(&self, name: &str, value: i64, depth: usize) -> String {
        let st = self.get(name);
        let fall = |s: &Self| if depth < DEPTH && st.fallback != name { s.represent(&st.fallback, value, depth + 1) } else { value.to_string() };
        if !st.in_range(value) {
            return fall(self);
        }
        let neg = value < 0 && st.uses_negative();
        let Some(mut out) = st.initial(if neg { value.checked_abs().unwrap_or(i64::MAX) } else { value }) else {
            return fall(self);
        };
        let (n, ref with) = st.pad;
        let mut have = letters(&out);
        if neg {
            have += letters(&st.negative.0) + letters(&st.negative.1);
        }
        if n > have && !with.is_empty() {
            out = with.repeat(n - have) + &out;
        }
        if neg {
            out = format!("{}{}{}", st.negative.0, out, st.negative.1);
        }
        out
    }
}

#[cfg(test)]
mod tests;
