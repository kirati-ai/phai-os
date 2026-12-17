//! Finding syllables: a run of characters, each given a category by its script's shaper, is cut into
//! syllables by a grammar of regular expressions over the categories (the Indic, Khmer and Myanmar
//! shaping specifications describe their syllables so; HarfBuzz writes the same grammars for Ragel).
//!
//! A grammar is written as text: rules `name = expression;` and the syllable kinds in order. An
//! expression is category names and rule names joined by `.` (or a space), `|`, `?`, `*`, `+` and
//! brackets. It is compiled once into a Thompson automaton; at each place the longest match of any
//! kind wins, the earlier kind on a tie, and where none matches one character is a syllable of the
//! last kind ("other"). The automaton is made deterministic once, when the grammar is compiled, so
//! each character is one table step: no backtracking, nothing that grows with the text but the text.

use std::collections::HashMap;

/// One state: a category set to step over (bits of categories 0..63), a fork, or a kind's end.
#[derive(Clone, Copy, Debug)]
enum St {
    Tok(u64, usize),
    Split(usize, usize),
    Accept(u8),
}

/// A compiled grammar.
pub(crate) struct Machine {
    states: Vec<St>,
    start: usize,
    other: u8,
    /// The kind each accepting rule gives.
    kinds: Vec<u8>,
    /// Each category's column in the table (categories the grammar never names share the last).
    class: [u8; 64],
    classes: usize,
    /// The deterministic table: state × class → state (0 is dead; 1 the start).
    next: Vec<u32>,
    /// The kind a state accepts (the earliest rule's), if any.
    accept: Vec<Option<u8>>,
}

/// More states than this and the grammar is refused (it is written in this crate; a bound all the same).
const MAX_DFA: usize = 8192;

#[derive(Debug)]
enum Ast {
    Set(u64),
    Cat(Vec<Ast>),
    Alt(Vec<Ast>),
    Opt(Box<Ast>),
    Star(Box<Ast>),
    Plus(Box<Ast>),
}

struct Parser<'a> {
    toks: Vec<&'a str>,
    at: usize,
    rules: &'a HashMap<&'a str, &'a str>,
    cats: &'a HashMap<&'a str, u8>,
    depth: u32,
}

fn tokenize(s: &str) -> Vec<&str> {
    let mut v = vec![];
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() || c == b'.' {
            i += 1;
        } else if b"|?*+()".contains(&c) {
            v.push(&s[i..i + 1]);
            i += 1;
        } else {
            let st = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            assert!(i > st, "bad grammar at {}", &s[st..]);
            v.push(&s[st..i]);
        }
    }
    v
}

impl<'a> Parser<'a> {
    fn alt(&mut self) -> Ast {
        let mut v = vec![self.seq()];
        while self.toks.get(self.at) == Some(&"|") {
            self.at += 1;
            v.push(self.seq());
        }
        if v.len() == 1 { v.pop().unwrap() } else { Ast::Alt(v) }
    }

    fn seq(&mut self) -> Ast {
        let mut v = vec![];
        while let Some(&t) = self.toks.get(self.at) {
            if t == "|" || t == ")" {
                break;
            }
            v.push(self.post());
        }
        Ast::Cat(v)
    }

    fn post(&mut self) -> Ast {
        let mut a = self.atom();
        while let Some(&t) = self.toks.get(self.at) {
            a = match t {
                "?" => Ast::Opt(Box::new(a)),
                "*" => Ast::Star(Box::new(a)),
                "+" => Ast::Plus(Box::new(a)),
                _ => break,
            };
            self.at += 1;
        }
        a
    }

    fn atom(&mut self) -> Ast {
        let t = self.toks[self.at];
        self.at += 1;
        if t == "(" {
            let a = self.alt();
            assert_eq!(self.toks.get(self.at), Some(&")"));
            self.at += 1;
            return a;
        }
        if let Some(&c) = self.cats.get(t) {
            return Ast::Set(1u64 << c);
        }
        if t == "any" {
            return Ast::Set(u64::MAX);
        }
        let body = self.rules.get(t).unwrap_or_else(|| panic!("unknown name {t}"));
        assert!(self.depth < 32, "rules nest too deep");
        let mut p = Parser { toks: tokenize(body), at: 0, rules: self.rules, cats: self.cats, depth: self.depth + 1 };
        let a = p.alt();
        assert_eq!(p.at, p.toks.len(), "trailing text in {t}");
        a
    }
}

impl Machine {
    /// Compiles `rules` ("name = expr;" each) with the syllable kinds `kinds` (an expression and the
    /// kind it gives, in order of preference), over the categories `cats` (name, number below 64);
    /// `other` is the kind of a lone character no kind matches.
    pub(crate) fn new(rules: &str, kinds: &[(&str, u8)], cats: &[(&str, u8)], other: u8) -> Machine {
        let mut map: HashMap<&str, &str> = HashMap::new();
        for r in rules.split(';') {
            let r = r.trim();
            if r.is_empty() {
                continue;
            }
            let (n, e) = r.split_once('=').expect("rule without =");
            map.insert(n.trim(), e.trim());
        }
        let cat_list = cats;
        let cats: HashMap<&str, u8> = cats.iter().copied().collect();
        let mut class = [0u8; 64];
        let mut classes = 0usize;
        for &(_, c) in cat_list {
            class[c as usize] = classes as u8;
            classes += 1;
        }
        let named: u64 = cat_list.iter().fold(0, |b, &(_, c)| b | 1 << c);
        for c in 0..64 {
            if named & 1 << c == 0 {
                class[c] = classes as u8;
            }
        }
        // one category standing for each class, to step the automaton with
        let mut rep: Vec<u8> = cat_list.iter().map(|c| c.1).collect();
        rep.push((0..64u8).find(|&c| named & 1 << c == 0).unwrap_or(63));
        classes += 1;
        let mut m = Machine { states: vec![], start: 0, other, kinds: kinds.iter().map(|k| k.1).collect(), class, classes, next: vec![], accept: vec![] };
        let mut starts = vec![];
        for (k, &(name, _)) in kinds.iter().enumerate() {
            let mut p = Parser { toks: tokenize(name), at: 0, rules: &map, cats: &cats, depth: 0 };
            let ast = p.alt();
            let acc = m.push(St::Accept(k as u8));
            let s = m.build(&ast, acc);
            starts.push(s);
        }
        // one start forking to every kind
        let mut start = starts.pop().unwrap();
        while let Some(s) = starts.pop() {
            start = m.push(St::Split(s, start));
        }
        m.start = start;
        m.determinize(&rep);
        m
    }

    /// Subset construction: each set of automaton states reached becomes one row of the table.
    fn determinize(&mut self, rep: &[u8]) {
        let n = self.states.len();
        let mut mark = vec![0u32; n];
        let mut gen = 1u32;
        let mut first = vec![];
        self.close(self.start, &mut first, &mut mark, gen);
        first.sort_unstable();
        let mut sets: Vec<Vec<usize>> = vec![vec![], first.clone()];
        let mut index: HashMap<Vec<usize>, u32> = HashMap::from([(vec![], 0), (first, 1)]);
        self.next = vec![0; 2 * self.classes];
        self.accept = vec![None, None];
        let mut row = 1;
        while row < sets.len() {
            let set = sets[row].clone();
            self.accept[row] = set.iter().filter_map(|&s| if let St::Accept(k) = self.states[s] { Some(k) } else { None }).min();
            for (cl, &c) in rep.iter().enumerate() {
                gen += 1;
                let mut to = vec![];
                for &s in &set {
                    if let St::Tok(b, t) = self.states[s] {
                        if b & 1u64 << c != 0 {
                            self.close(t, &mut to, &mut mark, gen);
                        }
                    }
                }
                to.sort_unstable();
                let id = match index.get(&to) {
                    Some(&i) => i,
                    None => {
                        assert!(sets.len() < MAX_DFA, "syllable grammar too large");
                        let i = sets.len() as u32;
                        index.insert(to.clone(), i);
                        sets.push(to);
                        self.next.extend(std::iter::repeat_n(0, self.classes));
                        self.accept.push(None);
                        i
                    }
                };
                self.next[row * self.classes + cl] = id;
            }
            row += 1;
        }
    }

    fn push(&mut self, s: St) -> usize {
        self.states.push(s);
        self.states.len() - 1
    }

    /// The states of `a` that lead on to `next`; its first state.
    fn build(&mut self, a: &Ast, next: usize) -> usize {
        match a {
            Ast::Set(b) => self.push(St::Tok(*b, next)),
            Ast::Cat(v) => {
                let mut n = next;
                for x in v.iter().rev() {
                    n = self.build(x, n);
                }
                n
            }
            Ast::Alt(v) => {
                let firsts: Vec<usize> = v.iter().map(|x| self.build(x, next)).collect();
                let mut s = *firsts.last().unwrap();
                for &f in firsts.iter().rev().skip(1) {
                    s = self.push(St::Split(f, s));
                }
                s
            }
            Ast::Opt(x) => {
                let f = self.build(x, next);
                self.push(St::Split(f, next))
            }
            Ast::Star(x) => {
                // a fork that tries x then comes back, or goes on
                let fork = self.push(St::Split(usize::MAX, next));
                let f = self.build(x, fork);
                self.states[fork] = St::Split(f, next);
                fork
            }
            Ast::Plus(x) => {
                let fork = self.push(St::Split(usize::MAX, next));
                let f = self.build(x, fork);
                self.states[fork] = St::Split(f, next);
                f
            }
        }
    }

    fn close(&self, s: usize, set: &mut Vec<usize>, mark: &mut [u32], gen: u32) {
        let mut stack = vec![s];
        while let Some(s) = stack.pop() {
            if mark[s] == gen {
                continue;
            }
            mark[s] = gen;
            match self.states[s] {
                St::Split(a, b) => {
                    stack.push(b);
                    stack.push(a);
                }
                _ => set.push(s),
            }
        }
    }

    /// Cuts `cats` into syllables: (start, end, kind) in order, covering everything.
    pub(crate) fn syllables(&self, cats: &[u8]) -> Vec<(usize, usize, u8)> {
        let mut out = vec![];
        let mut p = 0;
        while p < cats.len() {
            let mut best: Option<(usize, u8)> = None;
            let mut st = 1usize;
            let mut i = p;
            while i < cats.len() {
                st = self.next[st * self.classes + self.class[cats[i].min(63) as usize] as usize] as usize;
                if st == 0 {
                    break;
                }
                i += 1;
                if let Some(k) = self.accept[st] {
                    best = Some((i, self.kinds[k as usize]));
                }
            }
            let (end, kind) = best.unwrap_or((p + 1, self.other));
            out.push((p, end, kind));
            p = end;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longest_match_and_ties() {
        let m = Machine::new("ab = A B; a = A;", &[("ab", 0), ("a B*", 1), ("B", 2)], &[("A", 1), ("B", 2)], 9);
        // "A B B": kind 1 is longer than kind 0
        assert_eq!(m.syllables(&[1, 2, 2]), [(0, 3, 1)]);
        // "A B": both match 2; the earlier kind wins
        assert_eq!(m.syllables(&[1, 2]), [(0, 2, 0)]);
        // a category no kind takes: one character of "other"
        assert_eq!(m.syllables(&[0, 1]), [(0, 1, 9), (1, 2, 1)]);
        assert_eq!(m.syllables(&[]), []);
        let plus = Machine::new("", &[("A+", 0)], &[("A", 1)], 9);
        assert_eq!(plus.syllables(&[1, 1, 1, 0]), [(0, 3, 0), (3, 4, 9)]);
    }
}
