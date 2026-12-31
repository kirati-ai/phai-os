//! Regular expressions from POSIX.1-2024 chapter 9, basic and extended: the leftmost match, and of those the longest.
//! Matched by characters of UTF-8 (a byte that is none stands for itself). What people type can never make it slow: a
//! pattern is a set of states followed all at once, its answers kept (a table grown as it is needed, with an end to it);
//! only a back-reference (`\1`) has to try one way after another, and that has a limit it says it met.
//!
//! Beside POSIX, as grep and sed on every Linux have them: `\+` `\?` `\|` in basic, `\<` `\>` `\b` `\B` `\w` `\W` `\s` `\S`.

use std::collections::HashMap;
use std::sync::Arc;

/// A character, or 0x11_0000 and up a byte that is not UTF-8.
type Sym = u32;
const RAW: u32 = 0x11_0000;

/// Tries a pattern with back-references may make on one line.
const TRIES: u32 = 20_000_000;
/// States kept of one pattern before they are forgotten and found again.
const STATES: usize = 4_000;
/// A pattern no longer than this, repeats written out.
const LONG: usize = 200_000;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Item {
    Range(u32, u32),
    Class(Kind),
    Not(Kind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Alpha,
    Digit,
    Alnum,
    Upper,
    Lower,
    Space,
    Blank,
    Punct,
    Print,
    Graph,
    Cntrl,
    Xdigit,
    Word,
}

impl Kind {
    pub fn named(n: &[u8]) -> Option<Kind> {
        Some(match n {
            b"alpha" => Kind::Alpha,
            b"digit" => Kind::Digit,
            b"alnum" => Kind::Alnum,
            b"upper" => Kind::Upper,
            b"lower" => Kind::Lower,
            b"space" => Kind::Space,
            b"blank" => Kind::Blank,
            b"punct" => Kind::Punct,
            b"print" => Kind::Print,
            b"graph" => Kind::Graph,
            b"cntrl" => Kind::Cntrl,
            b"xdigit" => Kind::Xdigit,
            _ => return None,
        })
    }

    pub fn has(self, s: u32) -> bool {
        let Some(c) = char::from_u32(s) else { return false };
        // Thai's tone marks and vowels above and below are part of its words
        let mark = matches!(s, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x0300..=0x036F);
        match self {
            Kind::Alpha => c.is_alphabetic() || mark,
            Kind::Digit => c.is_ascii_digit(),
            Kind::Alnum => c.is_alphabetic() || mark || c.is_ascii_digit() || (!c.is_ascii() && c.is_numeric()),
            Kind::Upper => c.is_uppercase(),
            Kind::Lower => c.is_lowercase(),
            Kind::Space => c.is_whitespace() && !matches!(s, 0xA0 | 0x2007 | 0x202F | 0x85),
            Kind::Blank => c == ' ' || c == '\t',
            Kind::Punct => c.is_ascii_punctuation() || (!c.is_ascii() && !c.is_alphanumeric() && !mark && !c.is_whitespace() && !c.is_control()),
            Kind::Print => !c.is_control(),
            Kind::Graph => !c.is_control() && !c.is_whitespace(),
            Kind::Cntrl => c.is_control(),
            Kind::Xdigit => c.is_ascii_hexdigit(),
            Kind::Word => c == '_' || Kind::Alnum.has(s),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Set {
    not: bool,
    items: Vec<Item>,
    fold: bool,
    /// `.`, `[^a]`: a newline too, unless the pattern was asked to stop there.
    newline: bool,
}

/// The other case of a letter, when it has one letter for it.
fn other_case(s: Sym) -> Sym {
    let Some(c) = char::from_u32(s) else { return s };
    let one = |mut i: Box<dyn Iterator<Item = char>>| match (i.next(), i.next()) {
        (Some(c), None) => c as u32,
        _ => s,
    };
    if c.is_uppercase() {
        one(Box::new(c.to_lowercase()))
    } else {
        one(Box::new(c.to_uppercase()))
    }
}

impl Set {
    fn has(&self, s: Sym) -> bool {
        if s == 10 && self.not && !self.newline {
            return false;
        }
        let one = |s: Sym| {
            self.items.iter().any(|i| match i {
                Item::Range(a, b) => (*a..=*b).contains(&s),
                Item::Class(k) => k.has(s),
                Item::Not(k) => !k.has(s),
            })
        };
        (one(s) || (self.fold && one(other_case(s)))) != self.not
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Edge {
    /// `^`, `$`.
    Start,
    End,
    WordStart,
    WordEnd,
    Word,
    NotWord,
    /// No letter of a word right before, right after: grep's -w.
    ClearBefore,
    ClearAfter,
}

#[derive(Clone, Debug)]
enum Node {
    Empty,
    One(Arc<Set>),
    Edge(Edge),
    Group(Box<Node>, usize),
    Back(usize),
    All(Vec<Node>),
    Any(Vec<Node>),
    Repeat(Box<Node>, u32, Option<u32>),
}

struct Reader {
    s: Vec<Sym>,
    at: usize,
    ere: bool,
    fold: bool,
    newline: bool,
    groups: usize,
    open: Vec<usize>,
    closed: Vec<bool>,
    back: bool,
    depth: usize,
}

type Said<T> = Result<T, String>;

fn bad<T>(s: &str) -> Said<T> {
    Err(s.to_string())
}

pub fn decode(b: &[u8]) -> Vec<u32> {
    let mut v = Vec::with_capacity(b.len());
    for c in b.utf8_chunks() {
        v.extend(c.valid().chars().map(|c| c as u32));
        v.extend(c.invalid().iter().map(|&b| RAW + u32::from(b)));
    }
    v
}

impl Reader {
    fn peek(&self, n: usize) -> Option<char> {
        self.s.get(self.at + n).and_then(|&c| char::from_u32(c))
    }
    fn looks(&self, w: &str) -> bool {
        w.chars().enumerate().all(|(i, c)| self.peek(i) == Some(c))
    }
    fn eat(&mut self, w: &str) -> bool {
        let y = self.looks(w);
        if y {
            self.at += w.chars().count();
        }
        y
    }

    fn one(&self, s: Sym) -> Node {
        Node::One(Arc::new(Set { not: false, items: vec![Item::Range(s, s)], fold: self.fold && other_case(s) != s, newline: true }))
    }
    fn class(&self, k: Kind, not: bool) -> Node {
        Node::One(Arc::new(Set { not: false, items: vec![if not { Item::Not(k) } else { Item::Class(k) }], fold: false, newline: true }))
    }

    /// Alternatives, up to the end or the group's closing.
    fn any(&mut self) -> Said<Node> {
        self.depth += 1;
        if self.depth > 250 {
            return bad("too many groups in groups");
        }
        let mut v = vec![self.all()?];
        while self.eat(if self.ere { "|" } else { "\\|" }) {
            v.push(self.all()?);
        }
        self.depth -= 1;
        Ok(if v.len() == 1 { v.remove(0) } else { Node::Any(v) })
    }

    fn all(&mut self) -> Said<Node> {
        let mut v: Vec<Node> = Vec::new();
        let mut first = true;
        loop {
            if self.at >= self.s.len() || self.looks(if self.ere { "|" } else { "\\|" }) {
                break;
            }
            if self.looks(if self.ere { ")" } else { "\\)" }) {
                if !self.open.is_empty() {
                    break;
                }
                if !self.ere {
                    return bad("\\) without \\(");
                }
                // `)` alone is itself in an extended pattern
            }
            let atom = self.atom(first)?;
            let anchor = matches!(atom, Node::Edge(Edge::Start));
            let atom = self.repeats(atom, first && anchor && !self.ere)?;
            v.push(atom);
            // in a basic pattern `*` after `^` or `\(` is itself
            first = anchor && !self.ere && v.len() == 1;
        }
        Ok(match v.len() {
            0 => Node::Empty,
            1 => v.remove(0),
            _ => Node::All(v),
        })
    }

    fn atom(&mut self, first: bool) -> Said<Node> {
        let Some(&s) = self.s.get(self.at) else { return Ok(Node::Empty) };
        self.at += 1;
        let Some(c) = char::from_u32(s) else { return Ok(self.one(s)) };
        match c {
            '\\' => {
                let Some(&n) = self.s.get(self.at) else { return bad("a \\ with nothing after it") };
                self.at += 1;
                Ok(match char::from_u32(n) {
                    Some('(') if !self.ere => return self.group("\\)"),
                    Some('{') if !self.ere && first => self.one(n),
                    Some('{') if !self.ere => return bad("\\{ with nothing before it"),
                    Some(d @ '1'..='9') => {
                        let g = d as usize - '0' as usize;
                        if !self.closed.get(g).copied().unwrap_or(false) {
                            return bad(&format!("\\{g} before its group is closed"));
                        }
                        self.back = true;
                        Node::Back(g)
                    }
                    Some('<') => Node::Edge(Edge::WordStart),
                    Some('>') => Node::Edge(Edge::WordEnd),
                    Some('b') => Node::Edge(Edge::Word),
                    Some('B') => Node::Edge(Edge::NotWord),
                    Some('w') => self.class(Kind::Word, false),
                    Some('W') => self.class(Kind::Word, true),
                    Some('s') => self.class(Kind::Space, false),
                    Some('S') => self.class(Kind::Space, true),
                    Some('n') => self.one(10),
                    Some('t') => self.one(9),
                    Some('r') => self.one(13),
                    Some('f') => self.one(12),
                    Some('v') => self.one(11),
                    _ => self.one(n),
                })
            }
            '.' => Ok(Node::One(Arc::new(Set { not: true, items: Vec::new(), fold: false, newline: self.newline }))),
            '[' => self.bracket(),
            '(' if self.ere => self.group(")"),
            '^' if self.ere || first => Ok(Node::Edge(Edge::Start)),
            // `$` ends a basic pattern, or a group of it
            '$' if self.ere || self.at >= self.s.len() || self.looks("\\)") || self.looks("\\|") => Ok(Node::Edge(Edge::End)),
            '*' | '+' | '?' if self.ere && first => Ok(self.one(s)),
            '{' if self.ere && first => Ok(self.one(s)),
            _ => Ok(self.one(s)),
        }
    }

    fn group(&mut self, end: &str) -> Said<Node> {
        self.groups += 1;
        let g = self.groups;
        self.open.push(g);
        self.closed.resize(g + 1, false);
        let n = self.any()?;
        if !self.eat(end) {
            return bad(if self.ere { "( without )" } else { "\\( without \\)" });
        }
        self.open.pop();
        self.closed[g] = true;
        Ok(Node::Group(Box::new(n), g))
    }

    fn repeats(&mut self, mut n: Node, itself: bool) -> Said<Node> {
        if itself {
            return Ok(n);
        }
        loop {
            let (a, b) = if self.looks("*") {
                self.at += 1;
                (0, None)
            } else if self.eat(if self.ere { "+" } else { "\\+" }) {
                (1, None)
            } else if self.eat(if self.ere { "?" } else { "\\?" }) {
                (0, Some(1))
            } else if self.looks(if self.ere { "{" } else { "\\{" }) {
                let from = self.at;
                self.at += if self.ere { 1 } else { 2 };
                match self.bounds()? {
                    Some(b) => b,
                    None => {
                        // `{` that begins no count is itself in an extended pattern
                        self.at = from;
                        return Ok(n);
                    }
                }
            } else {
                return Ok(n);
            };
            // a place cannot be repeated: once is as good
            n = match n {
                Node::Edge(_) if a == 0 => Node::Empty,
                Node::Edge(_) | Node::Empty => n,
                n => Node::Repeat(Box::new(n), a, b),
            };
        }
    }

    fn bounds(&mut self) -> Said<Option<(u32, Option<u32>)>> {
        let end = if self.ere { "}" } else { "\\}" };
        let from = self.at;
        let num = |r: &mut Self| {
            let at = r.at;
            let mut v = 0u32;
            while let Some(d) = r.peek(0).and_then(|c| c.to_digit(10)) {
                v = (v * 10 + d).min(1_000_000);
                r.at += 1;
            }
            (r.at > at).then_some(v)
        };
        let a = num(self);
        let (a, b) = if self.eat(",") {
            let b = num(self);
            if a.is_none() && b.is_none() && self.ere && !self.looks(end) {
                self.at = from;
                return Ok(None);
            }
            (a.unwrap_or(0), b)
        } else {
            match a {
                Some(a) => (a, Some(a)),
                None if self.ere => {
                    self.at = from;
                    return Ok(None);
                }
                None => return bad("a count is missing in \\{ \\}"),
            }
        };
        if !self.eat(end) {
            return bad(if self.ere { "{ without }" } else { "\\{ without \\}" });
        }
        if a > 32_767 || b.is_some_and(|b| b > 32_767 || b < a) {
            return bad("a count too large, or its two the wrong way round");
        }
        Ok(Some((a, b)))
    }

    fn bracket(&mut self) -> Said<Node> {
        let mut set = Set { not: false, items: Vec::new(), fold: self.fold, newline: self.newline };
        if self.eat("^") {
            set.not = true;
        }
        let mut first = true;
        loop {
            let Some(&s) = self.s.get(self.at) else { return bad("[ without ]") };
            if s == ']' as u32 && !first {
                self.at += 1;
                break;
            }
            first = false;
            if self.eat("[:") {
                let from = self.at;
                while self.at < self.s.len() && !self.looks(":]") {
                    self.at += 1;
                }
                let name: Vec<u8> = self.s[from..self.at].iter().map(|&c| c.min(255) as u8).collect();
                if !self.eat(":]") {
                    return bad("[: without :]");
                }
                let Some(k) = Kind::named(&name) else { return bad(&format!("no class [:{}:]", crate::util::shown(&name))) };
                // of either case when case is not looked at
                let k = if self.fold && matches!(k, Kind::Upper | Kind::Lower) { Kind::Alpha } else { k };
                set.items.push(Item::Class(k));
                continue;
            }
            let a = self.one_of_bracket()?;
            if self.peek(0) == Some('-') && self.s.get(self.at + 1).is_some_and(|&c| c != ']' as u32) {
                self.at += 1;
                let b = self.one_of_bracket()?;
                if b < a {
                    return bad("a range the wrong way round");
                }
                set.items.push(Item::Range(a, b));
            } else {
                set.items.push(Item::Range(a, a));
            }
        }
        Ok(Node::One(Arc::new(set)))
    }

    fn one_of_bracket(&mut self) -> Said<Sym> {
        for (a, b) in [("[.", ".]"), ("[=", "=]")] {
            if self.eat(a) {
                let Some(&s) = self.s.get(self.at) else { return bad("[ without ]") };
                self.at += 1;
                if !self.eat(b) {
                    return bad("only one character can stand between [. .] or [= =]");
                }
                return Ok(s);
            }
        }
        let Some(&s) = self.s.get(self.at) else { return bad("[ without ]") };
        self.at += 1;
        Ok(s)
    }
}

#[derive(Clone, Debug)]
enum Op {
    One(u16),
    Edge(Edge),
    Save(u16),
    Back(u16),
    Split(u32, u32),
    Jump(u32),
    /// A turn of a repeat that took nothing goes no further.
    Mark(u16),
    Moved(u16),
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct How {
    pub ere: bool,
    pub fold: bool,
    /// `^` and `$` at each line of the text, not only at its two ends.
    pub lines: bool,
    /// The pattern is its characters, nothing else.
    pub literal: bool,
    /// All of the text (grep's -x), or whole words of it (-w).
    pub whole: bool,
    pub words: bool,
}

pub struct Regex {
    ops: Vec<Op>,
    sets: Vec<Arc<Set>>,
    pub groups: usize,
    back: bool,
    marks: usize,
    /// The pattern looks round for words: the table of states cannot tell.
    words: bool,
    lines: bool,
    /// Every match begins with these bytes.
    lead: Vec<u8>,
    /// The pattern is `lead` and nothing else.
    plain: bool,
    table: Table,
    /// The same for a match that begins right where one looks, nowhere after.
    fixed: Table,
    classes: Classes,
}

/// Which sets a character is in, as one small number for all those that are in the same.
struct Classes {
    ascii: [u16; 128],
    more: HashMap<Sym, u16>,
    of: Vec<Vec<bool>>,
}

#[derive(Default)]
struct Table {
    states: Vec<(Vec<u32>, bool, bool)>,
    find: HashMap<Vec<u32>, u32>,
    next: Vec<u32>,
    start: [u32; 2],
    width: usize,
}

const NONE: u32 = u32::MAX;

/// For each step of the program the groups it was last gone through with; empty: not yet.
type Seen = Vec<Vec<usize>>;

/// Where a match is, and each group of it.
pub type Spans = Vec<Option<(usize, usize)>>;

impl Regex {
    pub fn new(pattern: &[u8], how: How) -> Said<Regex> {
        let mut r = Reader {
            s: decode(pattern),
            at: 0,
            ere: how.ere,
            fold: how.fold,
            newline: true,
            groups: 0,
            open: Vec::new(),
            closed: vec![false],
            back: false,
            depth: 0,
        };
        let mut n = if how.literal { Node::All(r.s.iter().map(|&s| r.one(s)).collect()) } else { r.any()? };
        if !how.literal && r.at < r.s.len() {
            return bad("\\) without \\(");
        }
        for (on, a, b) in [(how.words, Edge::ClearBefore, Edge::ClearAfter), (how.whole, Edge::Start, Edge::End)] {
            if on {
                n = Node::All(vec![Node::Edge(a), n, Node::Edge(b)]);
            }
        }
        let mut x = Regex {
            ops: Vec::new(),
            sets: Vec::new(),
            groups: r.groups,
            back: r.back,
            marks: 0,
            words: false,
            lines: how.lines,
            lead: Vec::new(),
            plain: false,
            table: Table::default(),
            fixed: Table::default(),
            classes: Classes { ascii: [NONE as u16; 128], more: HashMap::new(), of: Vec::new() },
        };
        let mut known = HashMap::new();
        x.write(&n, &mut known)?;
        x.push(Op::Done)?;
        let mut whole = true;
        let one = |s: &Set| match (&s.items[..], s.not, s.fold) {
            ([Item::Range(a, b)], false, false) if a == b => Some(*a),
            _ => None,
        };
        let items: Vec<&Node> = match &n {
            Node::All(v) => v.iter().collect(),
            n => vec![n],
        };
        for i in items {
            let c = match i {
                Node::One(s) => one(s),
                _ => None,
            };
            match c.and_then(char::from_u32) {
                Some(c) => x.lead.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
                None => {
                    whole = matches!(i, Node::Empty);
                    break;
                }
            }
        }
        x.plain = whole;
        Ok(x)
    }

    fn push(&mut self, o: Op) -> Said<usize> {
        if self.ops.len() >= LONG {
            return bad("too long with its repeats written out");
        }
        self.ops.push(o);
        Ok(self.ops.len() - 1)
    }

    fn write(&mut self, n: &Node, known: &mut HashMap<Arc<Set>, u16>) -> Said<()> {
        match n {
            Node::Empty => {}
            Node::One(s) => {
                let i = match known.get(s) {
                    Some(&i) => i,
                    None => {
                        let i = u16::try_from(self.sets.len()).map_err(|_| "too many different characters in it".to_string())?;
                        self.sets.push(s.clone());
                        known.insert(s.clone(), i);
                        i
                    }
                };
                self.push(Op::One(i))?;
            }
            Node::Edge(e) => {
                self.words |= !matches!(e, Edge::Start | Edge::End);
                self.push(Op::Edge(*e))?;
            }
            Node::Group(n, g) => {
                let g = *g as u16;
                self.push(Op::Save(g * 2))?;
                self.write(n, known)?;
                self.push(Op::Save(g * 2 + 1))?;
            }
            Node::Back(g) => {
                self.push(Op::Back(*g as u16))?;
            }
            Node::All(v) => {
                for n in v {
                    self.write(n, known)?;
                }
            }
            Node::Any(v) => {
                let mut ends = Vec::new();
                for (i, n) in v.iter().enumerate() {
                    if i + 1 < v.len() {
                        let s = self.push(Op::Split(0, 0))?;
                        self.write(n, known)?;
                        ends.push(self.push(Op::Jump(0))?);
                        self.ops[s] = Op::Split(s as u32 + 1, self.ops.len() as u32);
                    } else {
                        self.write(n, known)?;
                    }
                }
                let end = self.ops.len() as u32;
                for e in ends {
                    self.ops[e] = Op::Jump(end);
                }
            }
            Node::Repeat(n, a, b) => {
                for _ in 0..*a {
                    self.write(n, known)?;
                }
                match b {
                    None => {
                        let m = self.marks as u16;
                        self.marks += 1;
                        let s = self.push(Op::Split(0, 0))?;
                        self.push(Op::Mark(m))?;
                        self.write(n, known)?;
                        self.push(Op::Moved(m))?;
                        self.push(Op::Jump(s as u32))?;
                        self.ops[s] = Op::Split(s as u32 + 1, self.ops.len() as u32);
                    }
                    Some(b) => {
                        let mut skips = Vec::new();
                        for _ in *a..*b {
                            skips.push(self.push(Op::Split(0, 0))?);
                            self.write(n, known)?;
                        }
                        let end = self.ops.len() as u32;
                        for s in skips {
                            self.ops[s] = Op::Split(s as u32 + 1, end);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn class(&mut self, s: Sym) -> u16 {
        if let Some(&c) = self.classes.ascii.get(s as usize) {
            if c != NONE as u16 {
                return c;
            }
        } else if let Some(&c) = self.classes.more.get(&s) {
            return c;
        }
        let v: Vec<bool> = self.sets.iter().map(|x| x.has(s)).chain([s == 10]).collect();
        let c = match self.classes.of.iter().position(|x| *x == v) {
            Some(i) => i,
            None => {
                self.classes.of.push(v);
                self.classes.of.len() - 1
            }
        } as u16;
        if let Some(x) = self.classes.ascii.get_mut(s as usize) {
            *x = c;
        } else if self.classes.more.len() < 100_000 {
            self.classes.more.insert(s, c);
        }
        c
    }

    /// Every state that is reached without reading, from `from`, at a place that is a start or an end or neither.
    fn close(&self, from: &[u32], start: bool, end: bool, seen: &mut [bool], out: &mut Vec<u32>) {
        let mut todo: Vec<u32> = from.iter().rev().copied().collect();
        while let Some(p) = todo.pop() {
            if std::mem::replace(&mut seen[p as usize], true) {
                continue;
            }
            match &self.ops[p as usize] {
                Op::One(_) | Op::Done => out.push(p),
                Op::Edge(Edge::Start) if start => todo.push(p + 1),
                Op::Edge(Edge::End) => {
                    if end {
                        todo.push(p + 1);
                    } else {
                        // may be one yet: kept, to be asked at the end
                        out.push(p);
                    }
                }
                Op::Edge(_) => {}
                Op::Save(_) | Op::Mark(_) | Op::Moved(_) | Op::Back(_) => todo.push(p + 1),
                Op::Split(a, b) => {
                    todo.push(*b);
                    todo.push(*a);
                }
                Op::Jump(a) => todo.push(*a),
            }
        }
        out.sort_unstable();
    }

    fn state(&mut self, v: Vec<u32>) -> u32 {
        if let Some(&i) = self.table.find.get(&v) {
            return i;
        }
        let done = v.iter().any(|&p| matches!(self.ops[p as usize], Op::Done));
        // would it be done if the text ended here
        let at_end = done || {
            let mut o = Vec::new();
            self.close(&v, false, true, &mut vec![false; self.ops.len()], &mut o);
            o.iter().any(|&p| matches!(self.ops[p as usize], Op::Done))
        };
        let i = self.table.states.len() as u32;
        self.table.find.insert(v.clone(), i);
        self.table.states.push((v, done, at_end));
        self.table.next.resize(self.table.states.len() * self.table.width, NONE);
        i
    }

    fn step(&mut self, s: u32, class: u16, again: bool) -> u32 {
        let at = s as usize * self.table.width + class as usize;
        if let Some(&n) = self.table.next.get(at).filter(|n| **n != NONE) {
            return n;
        }
        let newline = self.lines && self.classes.of[class as usize].last() == Some(&true);
        let mut from: Vec<u32> = Vec::new();
        // `$` before a newline, when lines are looked at
        let here = if newline {
            let mut o = Vec::new();
            self.close(&self.table.states[s as usize].0, false, true, &mut vec![false; self.ops.len()], &mut o);
            o
        } else {
            self.table.states[s as usize].0.clone()
        };
        let mut done = false;
        for p in here {
            match self.ops[p as usize] {
                Op::One(x) if self.classes.of[class as usize][x as usize] => from.push(p + 1),
                Op::Done => done = true,
                _ => {}
            }
        }
        if again {
            // a match may begin at any place: what is done stays done
            if done {
                from.push(self.ops.len() as u32 - 1);
            }
            from.push(0);
        }
        let mut v = Vec::new();
        self.close(&from, newline, false, &mut vec![false; self.ops.len()], &mut v);
        if self.table.states.len() >= STATES {
            // forgotten, and found again as they are met
            self.table = Table { width: self.table.width, start: [NONE; 2], ..Table::default() };
            return self.state(v);
        }
        let n = self.state(v);
        self.table.next[at] = n;
        n
    }

    /// Is there a match anywhere?
    pub fn is_match(&mut self, text: &[u8]) -> Said<bool> {
        if self.plain {
            return Ok(find(text, &self.lead).is_some());
        }
        if !self.lead.is_empty() && find(text, &self.lead).is_none() {
            return Ok(false);
        }
        if self.back || self.words {
            return Ok(self.find(text, 0, true)?.is_some());
        }
        Ok(self.go(text, 0, true, true, &mut 0).is_some())
    }

    /// Through the table from `from` (`start`: `^` holds there). `any`: a match may begin at any place, and the first end
    /// of one is answered; else it begins at `from`, and the last end is. `steps` counts the characters looked at.
    fn go(&mut self, text: &[u8], from: usize, start: bool, any: bool, steps: &mut usize) -> Option<usize> {
        if !any {
            std::mem::swap(&mut self.table, &mut self.fixed);
        }
        let r = self.go_by(text, from, start, any, steps);
        if !any {
            std::mem::swap(&mut self.table, &mut self.fixed);
        }
        r
    }

    fn go_by(&mut self, text: &[u8], from: usize, start: bool, any: bool, steps: &mut usize) -> Option<usize> {
        if self.table.width == 0 {
            // as many classes as the sets can divide characters into, met so far; the table is laid out again when more come
            self.table = Table { width: 16, start: [NONE; 2], ..Table::default() };
        }
        let k = usize::from(!start);
        if self.table.start[k] == NONE {
            let mut v = Vec::new();
            self.close(&[0], start, false, &mut vec![false; self.ops.len()], &mut v);
            self.table.start[k] = self.state(v);
        }
        let mut s = self.table.start[k];
        let mut i = from;
        let mut last = None;
        while i < text.len() {
            let t = &self.table.states[s as usize];
            if t.1 {
                last = Some(i);
                if any {
                    return last;
                }
            }
            if t.0.is_empty() && !any {
                return last;
            }
            *steps += 1;
            let (c, n) = next(&text[i..]);
            i += n;
            let mut k = self.classes.ascii.get(c as usize).copied().unwrap_or(NONE as u16);
            if k == NONE as u16 {
                k = self.class(c);
            }
            if k as usize >= self.table.width {
                // laid out again, wider; where we are is kept
                let here = self.table.states[s as usize].0.clone();
                self.table = Table { width: (k as usize + 1).next_power_of_two() * 2, start: [NONE; 2], ..Table::default() };
                s = self.state(here);
            }
            s = self.step(s, k, any);
        }
        if self.table.states[s as usize].2 {
            last = Some(text.len());
        }
        last
    }

    /// The leftmost longest match from `from` on, and its groups. `begin`: the text's own beginning is before it (`^` holds
    /// at 0).
    pub fn find(&mut self, text: &[u8], from: usize, begin: bool) -> Said<Option<Spans>> {
        if self.plain {
            return Ok(find(&text[from..], &self.lead).map(|i| vec![Some((from + i, from + i + self.lead.len()))]));
        }
        if self.back {
            return self.find_back(text, from, begin);
        }
        let mut from = from;
        if !self.lead.is_empty() {
            match find(&text[from..], &self.lead) {
                Some(i) => from += i,
                None => return Ok(None),
            }
        }
        if self.lines || self.words {
            return Ok(self.follow(text, from, begin, None));
        }
        let mut steps = 0;
        let Some(end) = self.go(text, from, from == 0 && begin, true, &mut steps) else { return Ok(None) };
        // there is one, and none ends before `end`: from which place on, and how far
        let mut at = from;
        steps = 0;
        while at <= end && steps < 4 * (end - from) + 1000 {
            if let Some(b) = self.go(text, at, at == 0 && begin, false, &mut steps) {
                if self.groups == 0 {
                    return Ok(Some(vec![Some((at, b))]));
                }
                return Ok(self.follow(text, at, begin, Some(b)));
            }
            if at >= text.len() {
                break;
            }
            at += next(&text[at..]).1;
            if !self.lead.is_empty() {
                match find(&text[at..], &self.lead) {
                    Some(i) => at += i,
                    None => break,
                }
            }
        }
        // many places that begin well and end badly: all of them at once instead
        Ok(self.follow(text, at.min(text.len()), begin, None))
    }

    fn edge(&self, e: Edge, text: &[u8], at: usize, begin: bool) -> bool {
        let before = || at > 0 && Kind::Word.has(last(&text[..at]));
        let after = || at < text.len() && Kind::Word.has(next(&text[at..]).0);
        match e {
            Edge::Start => at == 0 && begin || self.lines && at > 0 && text[at - 1] == b'\n',
            Edge::End => at == text.len() || self.lines && text[at] == b'\n',
            Edge::WordStart => !before() && after(),
            Edge::WordEnd => before() && !after(),
            Edge::Word => before() != after(),
            Edge::NotWord => before() == after(),
            Edge::ClearBefore => !before(),
            Edge::ClearAfter => !after(),
        }
    }

    /// All states at once, each with where its groups are. `to`: the match is known to be from `from` to there.
    fn follow(&self, text: &[u8], from: usize, begin: bool, to: Option<usize>) -> Option<Spans> {
        let slots = self.groups * 2 + 2;
        let n = self.ops.len();
        let mut now: Vec<(u32, Vec<usize>)> = Vec::new();
        let mut then: Vec<(u32, Vec<usize>)> = Vec::new();
        let mut place = vec![NONE; n];
        let mut best: Option<Vec<usize>> = None;
        let mut at = from;
        let empty = vec![usize::MAX; slots];
        // it begins with ^: at no other place
        let only_first = to.is_some() || matches!(self.ops[0], Op::Edge(Edge::Start)) && !self.lines;
        let mut seen: Seen = vec![Vec::new(); n];
        loop {
            if best.is_none() && (to.is_none() || at == from) {
                let mut c = empty.clone();
                c[0] = at;
                self.add(&mut now, &mut place, &mut seen, 0, c, text, at, begin);
            }
            if now.is_empty() && only_first {
                break;
            }
            let (sym, len) = if at < text.len() { next(&text[at..]) } else { (NONE, 0) };
            for (p, _) in &now {
                place[*p as usize] = NONE;
            }
            let ready = std::mem::take(&mut now);
            for (p, c) in ready {
                match self.ops[p as usize] {
                    Op::Done => {
                        let mut c = c;
                        c[1] = at;
                        if best.as_ref().is_none_or(|b| c[0] < b[0] || c[0] == b[0] && (at > b[1] || at == b[1] && better(&c, b))) {
                            best = Some(c);
                        }
                    }
                    Op::One(x) if len > 0 && best.as_ref().is_none_or(|b| c[0] <= b[0]) && self.sets[x as usize].has(sym) => then.push((p + 1, c)),
                    _ => {}
                }
            }
            if len == 0 || to.is_some_and(|t| at >= t) {
                break;
            }
            at += len;
            for (p, c) in then.drain(..) {
                self.add(&mut now, &mut place, &mut seen, p, c, text, at, begin);
            }
            if now.is_empty() && best.is_some() {
                break;
            }
        }
        best.map(|b| b.chunks(2).map(|p| (p[0] != usize::MAX && p[1] != usize::MAX).then_some((p[0], p[1]))).collect())
    }

    #[allow(clippy::too_many_arguments)]
    fn add(&self, list: &mut Vec<(u32, Vec<usize>)>, place: &mut [u32], seen: &mut Seen, p: u32, c: Vec<usize>, text: &[u8], at: usize, begin: bool) {
        // place: where in the list a state that reads stands; a state gone through is not marked, its groups may differ
        let mut todo = vec![(p, c, 0u32)];
        let mut steps = 0u32;
        // those gone through this time: left empty again at the end
        let mut gone: Vec<u32> = Vec::new();
        while let Some((p, mut c, d)) = todo.pop() {
            steps += 1;
            match &self.ops[p as usize] {
                Op::One(_) | Op::Done => {
                    let i = place[p as usize];
                    if i == NONE {
                        place[p as usize] = list.len() as u32;
                        list.push((p, c));
                    } else if better(&c, &list[i as usize].1) {
                        list[i as usize].1 = c;
                    }
                }
                o => {
                    let old = &seen[p as usize];
                    if !old.is_empty() && !better(&c, old) {
                        continue;
                    }
                    if steps as usize > self.ops.len() * 8 + 64 {
                        continue;
                    }
                    if matches!(o, Op::Split(..) | Op::Jump(_)) {
                        // only where ways part and come together again is it worth the keeping
                        gone.push(p);
                        seen[p as usize].clone_from(&c);
                    }
                    match o {
                        Op::Edge(e) if self.edge(*e, text, at, begin) => todo.push((p + 1, c, d)),
                        Op::Edge(_) => {}
                        Op::Save(s) => {
                            c[*s as usize] = at;
                            if s % 2 == 0 {
                                c[*s as usize + 1] = usize::MAX;
                            }
                            todo.push((p + 1, c, d));
                        }
                        Op::Split(a, b) => {
                            todo.push((*b, c.clone(), d));
                            todo.push((*a, c, d));
                        }
                        Op::Jump(a) => todo.push((*a, c, d)),
                        _ => todo.push((p + 1, c, d)),
                    }
                }
            }
        }
        for p in gone {
            seen[p as usize].clear();
        }
    }

    /// With back-references: one way after another, the longest kept.
    fn find_back(&self, text: &[u8], from: usize, begin: bool) -> Said<Option<Spans>> {
        let mut tries = 0u32;
        let mut at = from;
        loop {
            let mut best: Option<Vec<usize>> = None;
            let mut c = vec![usize::MAX; self.groups * 2 + 2];
            c[0] = at;
            let mut todo = vec![(0u32, at, c, vec![usize::MAX; self.marks])];
            while let Some((p, i, mut c, mut m)) = todo.pop() {
                tries += 1;
                if tries > TRIES || todo.len() > 1_000_000 {
                    return bad("too many ways to try for a pattern with \\1 in it");
                }
                match &self.ops[p as usize] {
                    Op::Done => {
                        c[1] = i;
                        if best.as_ref().is_none_or(|b| i > b[1]) {
                            best = Some(c);
                        }
                        if i == text.len() {
                            break;
                        }
                    }
                    Op::One(x) => {
                        if i < text.len() {
                            let (s, n) = next(&text[i..]);
                            if self.sets[*x as usize].has(s) {
                                todo.push((p + 1, i + n, c, m));
                            }
                        }
                    }
                    Op::Edge(e) => {
                        if self.edge(*e, text, i, begin) {
                            todo.push((p + 1, i, c, m));
                        }
                    }
                    Op::Save(s) => {
                        c[*s as usize] = i;
                        todo.push((p + 1, i, c, m));
                    }
                    Op::Back(g) => {
                        let (a, b) = (c[*g as usize * 2], c[*g as usize * 2 + 1]);
                        if a != usize::MAX && b != usize::MAX && text[i..].starts_with(&text[a..b]) {
                            todo.push((p + 1, i + b - a, c, m));
                        }
                    }
                    Op::Split(a, b) => {
                        todo.push((*b, i, c.clone(), m.clone()));
                        todo.push((*a, i, c, m));
                    }
                    Op::Jump(a) => todo.push((*a, i, c, m)),
                    Op::Mark(k) => {
                        m[*k as usize] = i;
                        todo.push((p + 1, i, c, m));
                    }
                    Op::Moved(k) => {
                        if m[*k as usize] != i {
                            todo.push((p + 1, i, c, m));
                        }
                    }
                }
            }
            if let Some(b) = best {
                return Ok(Some(b.chunks(2).map(|p| (p[0] != usize::MAX && p[1] != usize::MAX).then_some((p[0], p[1]))).collect()));
            }
            if at >= text.len() {
                return Ok(None);
            }
            at += next(&text[at..]).1;
        }
    }
}

/// Of two ways to the same place, POSIX's: the match that begins first, then each group in turn beginning first and being
/// longest.
fn better(a: &[usize], b: &[usize]) -> bool {
    for (x, y) in a.chunks(2).zip(b.chunks(2)) {
        if x == y {
            continue;
        }
        if x[0] != y[0] {
            return x[0] < y[0];
        }
        // one still open is as long as may be
        return x[1] > y[1];
    }
    false
}

/// The character a text begins with and its bytes.
pub fn next(b: &[u8]) -> (u32, usize) {
    let a = b[0];
    if a < 0x80 {
        return (u32::from(a), 1);
    }
    let n = match a {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return (RAW + u32::from(a), 1),
    };
    match b.get(..n).and_then(|s| std::str::from_utf8(s).ok()).and_then(|s| s.chars().next()) {
        Some(c) => (c as u32, n),
        None => (RAW + u32::from(a), 1),
    }
}

/// The character a text ends with.
fn last(b: &[u8]) -> u32 {
    let mut i = b.len() - 1;
    while i > 0 && b.len() - i < 4 && b[i] & 0xC0 == 0x80 {
        i -= 1;
    }
    let (s, n) = next(&b[i..]);
    if i + n == b.len() {
        s
    } else {
        RAW + u32::from(b[b.len() - 1])
    }
}

/// Where `what` first is in `text`.
pub fn find(text: &[u8], what: &[u8]) -> Option<usize> {
    let Some((&first, rest)) = what.split_first() else { return Some(0) };
    let mut at = 0;
    while let Some(i) = text[at..].iter().position(|&b| b == first) {
        at += i + 1;
        if text[at..].starts_with(rest) {
            return Some(at - 1);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(p: &str, ere: bool, fold: bool, t: &str) -> Option<Vec<(i64, i64)>> {
        let mut r = Regex::new(p.as_bytes(), How { ere, fold, ..How::default() }).unwrap_or_else(|e| panic!("{p}: {e}"));
        let m = r.find(t.as_bytes(), 0, true).unwrap();
        assert_eq!(r.is_match(t.as_bytes()).unwrap(), m.is_some(), "{p} in {t}: the two ways differ");
        assert_eq!(r.is_match(t.as_bytes()).unwrap(), m.is_some(), "{p} in {t}: asked again");
        m.map(|v| v.iter().map(|s| s.map_or((-1, -1), |(a, b)| (a as i64, b as i64))).collect())
    }

    #[test]
    fn extended() {
        type C = (&'static str, &'static str, Option<&'static [(i64, i64)]>);
        let cases: &[C] = &[
            ("abc", "xabcy", Some(&[(1, 4)])),
            ("a|ab|abc", "xabcd", Some(&[(1, 4)])),
            ("(a|ab)(c|bcd)(d*)", "abcd", Some(&[(0, 4), (0, 2), (2, 3), (3, 4)])),
            ("(a|ab)(bcd|c)?(d*)", "abcd", Some(&[(0, 4), (0, 2), (2, 3), (3, 4)])),
            ("x*", "aaa", Some(&[(0, 0)])),
            ("(a*)*", "aaa", Some(&[(0, 3), (0, 3)])),
            ("(a*)+", "b", Some(&[(0, 0), (0, 0)])),
            ("(a|b)*c", "ababc", Some(&[(0, 5), (3, 4)])),
            ("^$", "", Some(&[(0, 0)])),
            ("^a.c$", "abc", Some(&[(0, 3)])),
            ("^b", "ab", None),
            ("a$", "ab", None),
            ("a{2,3}", "aaaa", Some(&[(0, 3)])),
            ("a{2}", "a", None),
            ("(ab){2,}", "xababab", Some(&[(1, 7), (5, 7)])),
            ("[^a-c]+", "abcxyz", Some(&[(3, 6)])),
            ("[]a]+", "x]a]", Some(&[(1, 4)])),
            ("[a-]+", "x-a-", Some(&[(1, 4)])),
            ("[[:digit:]]+", "ab12", Some(&[(2, 4)])),
            ("a+b?c", "aac", Some(&[(0, 3)])),
            ("(a)|b", "b", Some(&[(0, 1), (-1, -1)])),
            ("\\.", "a.b", Some(&[(1, 2)])),
            ("a{,2}b", "aaab", Some(&[(1, 4)])),
            ("a{x", "a{x", Some(&[(0, 3)])),
            ("()b", "ab", Some(&[(1, 2), (1, 1)])),
            ("a||b", "b", Some(&[(0, 1)])),
            ("(foo|foobar)(bar)?", "foobar", Some(&[(0, 6), (0, 6), (-1, -1)])),
            ("\\<b\\w*\\>", "abc bcd", Some(&[(4, 7)])),
            ("(a)\\1", "xaa", Some(&[(1, 3), (1, 2)])),
            ("([a-z]+) \\1", "the the cat", Some(&[(0, 7), (0, 3)])),
            ("(^|:)b(:|$)", "a:b", Some(&[(1, 3), (1, 2), (3, 3)])),
            ("[ก-ฮ]+", "abกขค", Some(&[(2, 11)])),
            ("ก.ข", "กาข", Some(&[(0, 9)])),
            ("[[:alpha:]]+", "1ที่นี่2", Some(&[(1, 19)])),
        ];
        for (p, t, want) in cases {
            assert_eq!(run(p, true, false, t).as_deref(), *want, "{p} in {t}");
        }
        for (p, t, want) in [("abC", "xABcy", (1, 4)), ("[a-c]+", "xABCy", (1, 4)), ("[[:upper:]]+", "ab", (0, 2)), ("É", "é", (0, 2))] {
            assert_eq!(run(p, true, true, t).unwrap()[0], want, "{p} in {t}");
        }
        for p in ["(", "a(", "[a", "[[:foo:]]", "[b-a]", "a{3,2}", "a{99999}", "\\", "(a)\\2", "a{2"] {
            assert!(Regex::new(p.as_bytes(), How { ere: true, fold: false, ..How::default() }).is_err(), "{p}");
        }
    }

    #[test]
    fn basic() {
        type C = (&'static str, &'static str, Option<&'static [(i64, i64)]>);
        let cases: &[C] = &[
            ("*a", "x*a", Some(&[(1, 3)])),
            ("\\(*a\\)", "*a", Some(&[(0, 2), (0, 2)])),
            ("^*a", "*a", Some(&[(0, 2)])),
            ("a+", "a+", Some(&[(0, 2)])),
            ("a\\+", "aaa", Some(&[(0, 3)])),
            ("a\\?b", "ab", Some(&[(0, 2)])),
            ("a\\|b", "xb", Some(&[(1, 2)])),
            ("\\(ab\\)*c", "ababc", Some(&[(0, 5), (2, 4)])),
            ("a\\{2\\}", "aaa", Some(&[(0, 2)])),
            ("a^b$c", "a^b$c", Some(&[(0, 5)])),
            ("(a)", "(a)", Some(&[(0, 3)])),
            ("\\(.*\\)-\\1", "ab-ab", Some(&[(0, 5), (0, 2)])),
            ("a{2}", "a{2}", Some(&[(0, 4)])),
            ("\\(a\\)$", "ba", Some(&[(1, 2), (1, 2)])),
        ];
        for (p, t, want) in cases {
            assert_eq!(run(p, false, false, t).as_deref(), *want, "{p} in {t}");
        }
        for p in ["\\(", "\\)", "a\\{1", "a\\{\\}", "a\\"] {
            assert!(Regex::new(p.as_bytes(), How { ere: false, fold: false, ..How::default() }).is_err(), "{p}");
        }
    }

    /// Patterns that take others for ever.
    #[test]
    fn never_slow() {
        let t = "a".repeat(5000);
        let from = std::time::Instant::now();
        assert!(run("(a*)*b", true, false, &t).is_none());
        assert!(run("(a|a)*$", true, false, &t).is_some());
        assert!(run("(a|aa)+c", true, false, &t[..1000]).is_none());
        assert!(run("(x+x+)+y", true, false, &"x".repeat(2000)).is_none());
        assert!(run("a{0,200}{0,2}b", true, false, &t[..500]).is_none());
        // every a begins well and none ends well, but for the last letter
        assert_eq!(run("a[^c]*d|c", true, false, &format!("{}c", "a".repeat(200_000))), Some(vec![(200_000, 200_001)]));
        assert!(from.elapsed().as_secs() < 20, "{:?}", from.elapsed());
        assert!(Regex::new(b"((a{1000}){1000}){1000}", How { ere: true, fold: false, ..How::default() }).is_err());
        let mut r = Regex::new(b"\\(a*\\)*\\1b", How { ere: false, fold: false, ..How::default() }).unwrap();
        assert!(r.find(t.as_bytes(), 0, true).is_err(), "said, not for ever");
    }

    #[test]
    fn any_bytes_and_any_pattern_never_panic() {
        // a small xorshift: the same every run
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let mut r = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as usize
        };
        let parts: Vec<&[u8]> = vec![b"a", b"b", b"(", b")", b"\\(", b"\\)", b"[", b"]", b"^", b"$", b"*", b"+", b"?", b"{1,2}", b"\\{2\\}", b"|", b".", b"\\1", b"\\<", b"\\b", "ก".as_bytes(), b"\xff", b"[:alpha:]", b"-", b"\\", b"\n"];
        for _ in 0..20_000 {
            let p: Vec<u8> = (0..r() % 9).flat_map(|_| parts[r() % parts.len()].to_vec()).collect();
            let t: Vec<u8> = (0..r() % 12).flat_map(|_| [&b"a"[..], b"b", "ก".as_bytes(), b"\xff", b"\n", b" ", b"(", b"^"][r() % 8].to_vec()).collect();
            let how = How { ere: r() % 2 == 0, fold: r() % 2 == 0, lines: r() % 2 == 0, ..How::default() };
            if let Ok(mut re) = Regex::new(&p, how) {
                let f = re.find(&t, 0, true);
                let m = re.is_match(&t);
                if let (Ok(f), Ok(m)) = (&f, &m) {
                    assert_eq!(f.is_some(), *m, "{how:?} {:?} in {:?}", String::from_utf8_lossy(&p), String::from_utf8_lossy(&t));
                }
                // by the table, and by all ways at once: the same place, the same groups
                if let (Ok(f), false) = (&f, re.back || re.plain) {
                    assert_eq!(*f, re.follow(&t, 0, true, None), "{how:?} {:?} in {:?}", String::from_utf8_lossy(&p), String::from_utf8_lossy(&t));
                }
                if let Ok(Some(s)) = f {
                    assert!(s[0].is_some_and(|(a, b)| a <= b && b <= t.len()));
                }
            }
        }
    }
}
