//! Names by a pattern, as POSIX's shell has it: `*`, `?`, `[a-z]`, `[!x]`, `[[:digit:]]`, `\*`.

use crate::regex::{decode, Kind};

enum Part {
    Any,
    One,
    /// Not, and the ranges and classes.
    Set(bool, Vec<Item>),
    Char(u32),
}

enum Item {
    Range(u32, u32),
    Class(Kind),
}

pub struct Glob {
    parts: Vec<Part>,
    fold: bool,
}

fn low(c: u32) -> u32 {
    char::from_u32(c).and_then(|c| c.to_lowercase().next()).map_or(c, |c| c as u32)
}

impl Glob {
    pub fn new(pattern: &[u8], fold: bool) -> Glob {
        let s = decode(pattern);
        let is = |i: usize, c: char| s.get(i) == Some(&(c as u32));
        let mut parts = Vec::new();
        let mut i = 0;
        while i < s.len() {
            if is(i, '*') {
                if !matches!(parts.last(), Some(Part::Any)) {
                    parts.push(Part::Any);
                }
            } else if is(i, '?') {
                parts.push(Part::One);
            } else if is(i, '\\') && i + 1 < s.len() {
                i += 1;
                parts.push(Part::Char(s[i]));
            } else if is(i, '[') {
                if let Some((set, to)) = set(&s, i + 1) {
                    parts.push(set);
                    i = to;
                    continue;
                }
                // a [ without its ] is itself
                parts.push(Part::Char(s[i]));
            } else {
                parts.push(Part::Char(s[i]));
            }
            i += 1;
        }
        Glob { parts, fold }
    }

    /// The whole name, no more and no less.
    pub fn is(&self, name: &[u8]) -> bool {
        let t = decode(name);
        // at the last * met, and how much of the name it took: only the last one is ever tried again
        let (mut p, mut i, mut star) = (0, 0, None);
        loop {
            if let Some(Part::Any) = self.parts.get(p) {
                p += 1;
                star = Some((p, i));
                continue;
            }
            if i == t.len() {
                return p == self.parts.len();
            }
            if self.parts.get(p).is_some_and(|x| self.one(x, t[i])) {
                p += 1;
                i += 1;
                continue;
            }
            let Some((q, j)) = star else { return false };
            (p, i) = (q, j + 1);
            star = Some((q, j + 1));
        }
    }

    fn one(&self, p: &Part, c: u32) -> bool {
        match p {
            Part::Any => false,
            Part::One => true,
            Part::Char(x) => *x == c || self.fold && low(*x) == low(c),
            Part::Set(not, items) => {
                let has = |c: u32| {
                    items.iter().any(|i| match i {
                        Item::Range(a, b) => (*a..=*b).contains(&c),
                        Item::Class(k) => k.has(c),
                    })
                };
                let up = || char::from_u32(c).and_then(|c| c.to_uppercase().next()).map_or(c, |c| c as u32);
                (has(c) || self.fold && (has(low(c)) || has(up()))) != *not
            }
        }
    }
}

/// What stands in [ ] from `i` on, and where it ends.
fn set(s: &[u32], mut i: usize) -> Option<(Part, usize)> {
    let is = |i: usize, c: char| s.get(i) == Some(&(c as u32));
    let not = is(i, '!') || is(i, '^');
    i += usize::from(not);
    let from = i;
    let mut items = Vec::new();
    while i < s.len() {
        if is(i, ']') && i > from {
            return Some((Part::Set(not, items), i + 1));
        }
        if is(i, '[') && is(i + 1, ':') {
            if let Some(e) = (i + 2..s.len()).find(|&e| is(e, ':') && is(e + 1, ']')) {
                let n: Vec<u8> = s[i + 2..e].iter().map(|c| (*c).min(255) as u8).collect();
                items.push(Item::Class(Kind::named(&n)?));
                i = e + 2;
                continue;
            }
        }
        if is(i, '\\') && i + 1 < s.len() {
            i += 1;
        }
        let a = s[i];
        i += 1;
        if is(i, '-') && i + 1 < s.len() && !is(i + 1, ']') {
            i += 1;
            if is(i, '\\') && i + 1 < s.len() {
                i += 1;
            }
            items.push(Item::Range(a, s[i]));
            i += 1;
        } else {
            items.push(Item::Range(a, a));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_the_shell_has_them() {
        for (p, t, y) in [
            ("*", "", true),
            ("*.txt", "a.txt", true),
            ("*.txt", ".txt", true),
            ("*.txt", "a.txt2", false),
            ("a*b*c", "aXbYbZc", true),
            ("a*b*c", "aXbY", false),
            ("?", "ก", true),
            ("??", "ก", false),
            ("[a-c]x", "bx", true),
            ("[!a-c]x", "bx", false),
            ("[^a-c]x", "dx", true),
            ("[]a]", "]", true),
            ("[a-]", "-", true),
            ("[[:digit:]]*", "5a", true),
            ("[[:digit:]]*", "a5", false),
            ("\\*", "*", true),
            ("\\*", "a", false),
            ("[", "[", true),
            ("a[", "a[", true),
            ("[\\]]", "]", true),
            ("", "", true),
            ("", "a", false),
            ("ไผ่*", "ไผ่ตง", true),
        ] {
            assert_eq!(Glob::new(p.as_bytes(), false).is(t.as_bytes()), y, "{p} {t}");
        }
        assert!(Glob::new("A[b-d]É".as_bytes(), true).is("aCé".as_bytes()));
        // many stars: no more than the two lengths by each other
        assert!(!Glob::new("a*".repeat(200).as_bytes(), false).is(format!("{}b", "a".repeat(150)).as_bytes()));
    }
}
