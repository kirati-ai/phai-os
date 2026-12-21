//! `@counter-style` rules read from a style sheet (CSS Counter Styles 3, sections 2 and 3): the
//! rule's name and its descriptors; other rules and descriptors not known are skipped, as CSS
//! skips them. Strings take CSS's escapes (`'\E50'` is ๐).

use crate::{Bound, System};

/// Names a rule cannot take (section 2: `none` and the CSS-wide keywords) or redefine (section 6:
/// the styles whose look the browser keeps).
pub const FIXED_NAMES: &[&str] = &["decimal", "disc", "circle", "square", "disclosure-open", "disclosure-closed"];

/// A rule as written: what it says, nothing more.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rule {
    pub name: String,
    pub system: Option<System>,
    pub symbols: Option<Vec<String>>,
    pub additive: Option<Vec<(u64, String)>>,
    pub negative: Option<(String, String)>,
    pub prefix: Option<String>,
    pub suffix: Option<String>,
    pub range: Option<Option<Vec<(Bound, Bound)>>>,
    pub pad: Option<(usize, String)>,
    pub fallback: Option<String>,
}

/// A style sheet that could not be read: where and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub at: usize,
    pub message: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "byte {}: {}", self.at, self.message)
    }
}

/// One token of a descriptor's value.
#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    Str(String),
    Num(i64),
    /// An `<image>` or anything else not used here.
    Other,
}

/// Removes comments.
fn uncomment(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("/*") {
        out.push_str(&rest[..i]);
        rest = rest[i + 2..].find("*/").map(|j| &rest[i + 2 + j + 2..]).unwrap_or("");
    }
    out.push_str(rest);
    out
}

/// A CSS escape after the backslash at `chars[i]`: the character, and where the escape ends.
fn escape(chars: &[char], i: usize) -> (Option<char>, usize) {
    let mut j = i + 1;
    let mut hex = String::new();
    while j < chars.len() && hex.len() < 6 && chars[j].is_ascii_hexdigit() {
        hex.push(chars[j]);
        j += 1;
    }
    if hex.is_empty() {
        return (chars.get(i + 1).copied(), i + 2);
    }
    // one white space after a hex escape belongs to it
    if j < chars.len() && chars[j].is_whitespace() {
        j += 1;
    }
    (u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).or(Some('\u{FFFD}')), j)
}

fn tokens(v: &str) -> Vec<Tok> {
    let c: Vec<char> = v.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() || ch == ',' {
            i += 1;
        } else if ch == '"' || ch == '\'' {
            let mut s = String::new();
            i += 1;
            while i < c.len() && c[i] != ch {
                if c[i] == '\\' {
                    let (e, j) = escape(&c, i);
                    s.extend(e);
                    i = j;
                } else {
                    s.push(c[i]);
                    i += 1;
                }
            }
            i += 1;
            out.push(Tok::Str(s));
        } else if ch.is_ascii_digit() || ((ch == '-' || ch == '+') && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let start = i;
            i += 1;
            while i < c.len() && c[i].is_ascii_digit() {
                i += 1;
            }
            let s: String = c[start..i].iter().collect();
            out.push(s.parse().map(Tok::Num).unwrap_or(Tok::Other));
        } else if ch == '(' {
            // a function's insides (an image): skipped
            let mut depth = 0;
            while i < c.len() {
                if c[i] == '(' {
                    depth += 1;
                } else if c[i] == ')' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                i += 1;
            }
            i += 1;
            out.pop();
            out.push(Tok::Other);
        } else {
            let mut s = String::new();
            while i < c.len() && !c[i].is_whitespace() && !matches!(c[i], ',' | '"' | '\'' | '(') {
                if c[i] == '\\' {
                    let (e, j) = escape(&c, i);
                    s.extend(e);
                    i = j;
                } else {
                    s.push(c[i]);
                    i += 1;
                }
            }
            out.push(Tok::Ident(s));
        }
    }
    out
}

/// A symbol: a string or an identifier.
fn symbol(t: &Tok) -> Option<String> {
    match t {
        Tok::Str(s) | Tok::Ident(s) => Some(s.clone()),
        _ => None,
    }
}

/// Reads one descriptor into the rule; a value that is not valid leaves it unset (CSS's way).
fn descriptor(r: &mut Rule, name: &str, value: &str) {
    let t = tokens(value);
    match name {
        "system" => {
            r.system = match t.as_slice() {
                [Tok::Ident(s)] => match s.to_ascii_lowercase().as_str() {
                    "cyclic" => Some(System::Cyclic),
                    "numeric" => Some(System::Numeric),
                    "alphabetic" => Some(System::Alphabetic),
                    "symbolic" => Some(System::Symbolic),
                    "additive" => Some(System::Additive),
                    "fixed" => Some(System::Fixed(1)),
                    _ => None,
                },
                [Tok::Ident(s), Tok::Num(n)] if s.eq_ignore_ascii_case("fixed") => Some(System::Fixed(*n)),
                [Tok::Ident(s), Tok::Ident(b)] if s.eq_ignore_ascii_case("extends") => Some(System::Extends(b.to_ascii_lowercase())),
                _ => None,
            }
        }
        "symbols" => {
            let s: Option<Vec<String>> = t.iter().map(symbol).collect();
            r.symbols = s.filter(|v| !v.is_empty());
        }
        "additive-symbols" => {
            // weight then symbol (or symbol then weight), weights falling, none negative
            let mut out = Vec::new();
            let mut it = t.iter();
            let mut ok = true;
            while let Some(a) = it.next() {
                let b = it.next();
                let pair = match (a, b) {
                    (Tok::Num(n), Some(s)) | (s, Some(Tok::Num(n))) => symbol(s).filter(|_| *n >= 0).map(|s| (*n as u64, s)),
                    _ => None,
                };
                match pair {
                    Some(p) if out.last().is_none_or(|l: &(u64, String)| l.0 > p.0) => out.push(p),
                    _ => ok = false,
                }
            }
            r.additive = (ok && !out.is_empty()).then_some(out);
        }
        "negative" => {
            r.negative = match t.as_slice() {
                [a] => symbol(a).map(|a| (a, String::new())),
                [a, b] => symbol(a).zip(symbol(b)),
                _ => None,
            }
        }
        "prefix" => r.prefix = t.first().and_then(symbol).filter(|_| t.len() == 1),
        "suffix" => r.suffix = t.first().and_then(symbol).filter(|_| t.len() == 1),
        "range" => {
            if matches!(t.as_slice(), [Tok::Ident(s)] if s.eq_ignore_ascii_case("auto")) {
                r.range = Some(None);
                return;
            }
            let bound = |t: &Tok| match t {
                Tok::Num(n) => Some(Some(*n)),
                Tok::Ident(s) if s.eq_ignore_ascii_case("infinite") => Some(None),
                _ => None,
            };
            let pairs: Option<Vec<(Bound, Bound)>> = t.chunks(2).map(|p| if p.len() == 2 { bound(&p[0]).zip(bound(&p[1])) } else { None }).collect();
            r.range = pairs.filter(|v| !v.is_empty() && v.iter().all(|(lo, hi)| !matches!((lo, hi), (Some(l), Some(h)) if l > h))).map(Some);
        }
        "pad" => {
            r.pad = match t.as_slice() {
                [Tok::Num(n), s] | [s, Tok::Num(n)] if *n >= 0 => symbol(s).map(|s| (*n as usize, s)),
                _ => None,
            }
        }
        "fallback" => r.fallback = match t.as_slice() {
            [Tok::Ident(s)] => Some(s.to_ascii_lowercase()),
            _ => None,
        },
        _ => {}
    }
}

/// Every `@counter-style` rule in `css`.
pub fn rules(css: &str) -> Result<Vec<Rule>, ParseError> {
    let css = uncomment(css);
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = css[at..].find("@counter-style") {
        let start = at + i + "@counter-style".len();
        let Some(open) = css[start..].find('{').map(|o| start + o) else {
            return Err(ParseError { at: start, message: "@counter-style without {".into() });
        };
        let Some(close) = css[open..].find('}').map(|c| open + c) else {
            return Err(ParseError { at: open, message: "@counter-style not closed with }".into() });
        };
        let name = css[start..open].trim().to_string();
        at = close + 1;
        let lower = name.to_ascii_lowercase();
        // a name that is not one identifier, or one CSS keeps, makes the rule invalid
        if name.is_empty() || name.contains(char::is_whitespace) || matches!(lower.as_str(), "none" | "inherit" | "initial" | "unset" | "default" | "revert" | "revert-layer") {
            continue;
        }
        let name = if crate::predefined::all().iter().any(|s| s.name == lower) { lower } else { name };
        let mut r = Rule { name, ..Rule::default() };
        for d in css[open + 1..close].split(';') {
            if let Some((k, v)) = d.split_once(':') {
                descriptor(&mut r, k.trim().to_ascii_lowercase().as_str(), v.trim());
            }
        }
        out.push(r);
    }
    Ok(out)
}
