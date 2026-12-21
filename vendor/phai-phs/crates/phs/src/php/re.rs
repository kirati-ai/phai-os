//! Regular expressions as PHP's `preg_*` read them (PCRE2's pattern syntax, the part PHP code
//! uses), written from PCRE2's documentation (pcre2pattern), not from its code.
//!
//! A pattern is compiled to a small program and run by a backtracking machine with its own stack
//! (no recursion for each character: a pattern over a whole PDF file does not use up the thread's
//! stack), and a step limit as PHP's `pcre.backtrack_limit`: a pattern that would take too long
//! fails (`preg_match` gives false), it does not hang the request.
//!
//! What it reads: literals, `.`, classes `[...]` with ranges and `\d\w\s\h\pX`, `\d\D\w\W\s\S\h\H`,
//! `\p{..}`/`\P{..}` (L, Lu, Ll, N, Nd, P, S, Z, Thai, Latin...), anchors `^ $ \A \z \Z \G \b \B`,
//! groups (capturing, `(?:)`, named `(?<n>)` `(?P<n>)` `(?'n')`, atomic `(?>)` read as `(?:)`),
//! `(?=) (?!) (?<=) (?<!)` (behind: each alternative a fixed length), back references `\1`
//! `\k<n>`, quantifiers `* + ? {n} {n,} {n,m}` greedy, lazy (`?`) and possessive (`+`, read as
//! greedy), inline flags `(?i)` `(?i:...)`, `\Q...\E`, and the flags `i m s x u D U A`.
//! Without `u` a subject is bytes (as PHP's); with it characters, and `\w \d \s \b` are Unicode's
//! (PHP's `u` turns on PCRE2's UCP). Offsets are bytes either way.

use std::collections::HashMap;

/// Steps one search may take (PHP's pcre.backtrack_limit is 1,000,000 backtracks; a step here
/// is smaller than one, so more of them), and as many more for each byte of the subject: a
/// pattern over a whole file has room in proportion to it, and the time stays in proportion too.
pub const STEP_LIMIT: u64 = 20_000_000;
pub const STEPS_PER_BYTE: u64 = 20;

/// Repeats written out at most this many times (`{1,80}` is 80 copies).
const MAX_REPEAT: u32 = 2000;
const MAX_PROGRAM: usize = 200_000;

#[derive(Clone, Debug)]
enum Node {
    Empty,
    Lit(u32),
    Any,
    Class(Class),
    Cat(Vec<Node>),
    Alt(Vec<Node>),
    Group(Option<usize>, Box<Node>),
    Repeat { node: Box<Node>, min: u32, max: Option<u32>, greedy: bool },
    Assert(Anchor),
    Look { ahead: bool, neg: bool, node: Box<Node> },
    Backref(usize),
    /// Flags that change how what follows is read (`(?i)` inside a group).
    Flags,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Anchor {
    Bol,
    Eol,
    StartText,
    EndText,
    EndTextZ,
    G,
    Word,
    NotWord,
}

/// One part of a class.
#[derive(Clone, Debug)]
enum Item {
    Range(u32, u32),
    Kind(Kind, bool),
}

/// `\d \w \s \h` and `\p{..}`.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Digit,
    Word,
    Space,
    HSpace,
    VSpace,
    Prop(Prop),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Prop {
    Any,
    L,
    Lu,
    Ll,
    N,
    Nd,
    P,
    S,
    Z,
    M,
    Thai,
    Latin,
    Han,
}

#[derive(Clone, Debug)]
struct Class {
    items: Vec<Item>,
    neg: bool,
    icase: bool,
}

#[derive(Clone, Debug)]
enum Inst {
    Lit(u32, bool),
    Any,
    Class(Box<Class>),
    Split(usize, usize),
    Jmp(usize),
    Save(usize),
    Assert(Anchor),
    /// A lookaround: its sub-programs (behind: one for each alternative, with its length).
    Look { neg: bool, subs: Vec<(usize, Option<usize>)> },
    Backref(usize),
    /// Keeps where a loop's turn started, to stop a turn that matched nothing (`(a*)*`).
    Mark(usize),
    Progress(usize),
    Match,
}

/// A compiled pattern.
#[derive(Debug)]
pub struct Regex {
    progs: Vec<Vec<Inst>>,
    /// Capturing groups (group 0 is the whole match).
    pub groups: usize,
    pub names: Vec<(String, usize)>,
    /// `/u`: the subject is read as UTF-8 (one that is not: PHP's PREG_BAD_UTF8_ERROR).
    pub utf: bool,
    anchored: bool,
    marks: usize,
    /// A first byte every match starts with, when there is one (a fast skip).
    first: Option<u8>,
    starts_at_text: bool,
}

#[derive(Clone, Copy)]
struct Flags {
    i: bool,
    m: bool,
    s: bool,
    x: bool,
    u: bool,
    d: bool,
    ungreedy: bool,
}

/// Why a pattern was refused, as PHP's warning says it.
#[derive(Debug, Clone)]
pub struct ReError(pub String);

/// Reads `/pattern/flags` (any delimiter PHP takes) and compiles it.
pub fn compile(full: &str) -> Result<Regex, ReError> {
    let t = full.trim_start();
    let mut cs = t.chars();
    let open = cs.next().ok_or_else(|| ReError("Empty regular expression".into()))?;
    if open.is_alphanumeric() || open == '\\' {
        return Err(ReError("Delimiter must not be alphanumeric, backslash, or NUL".into()));
    }
    let close = match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        c => c,
    };
    let body_start = open.len_utf8();
    let rest = &t[body_start..];
    // the closing delimiter: the first not escaped (bracket ones nest)
    let mut depth = 0;
    let mut end = None;
    let mut esc = false;
    for (i, c) in rest.char_indices() {
        if esc {
            esc = false;
            continue;
        }
        if c == '\\' {
            esc = true;
        } else if c == close && depth == 0 {
            end = Some(i);
            break;
        } else if close != open && c == open {
            depth += 1;
        } else if close != open && c == close {
            depth -= 1;
        }
    }
    let end = end.ok_or_else(|| ReError(format!("No ending delimiter '{close}' found")))?;
    let body = &rest[..end];
    let mods = &rest[end + close.len_utf8()..];
    let mut f = Flags { i: false, m: false, s: false, x: false, u: false, d: false, ungreedy: false };
    let mut anchored = false;
    for c in mods.chars() {
        match c {
            'i' => f.i = true,
            'm' => f.m = true,
            's' => f.s = true,
            'x' => f.x = true,
            'u' => f.u = true,
            'D' => f.d = true,
            'U' => f.ungreedy = true,
            'A' => anchored = true,
            'S' | 'X' | 'J' => {}
            '\n' | '\r' | ' ' => {}
            other => return Err(ReError(format!("Unknown modifier '{other}'"))),
        }
    }
    // the delimiter escaped inside is the delimiter itself
    let body = if open.is_ascii_punctuation() && !"()[]{}<>".contains(open) { body.replace(&format!("\\{open}"), &open.to_string()) } else { body.to_string() };
    let mut p = Parser { s: body.chars().collect(), i: 0, groups: 1, names: Vec::new(), f };
    let node = p.alt()?;
    if p.i < p.s.len() {
        return Err(ReError(format!("unmatched closing parenthesis at offset {}", p.i)));
    }
    let mut c = Compiler { progs: vec![Vec::new()], marks: 0 };
    c.emit_node(0, &node)?;
    c.progs[0].push(Inst::Match);
    let first = if anchored { None } else { first_byte(&node, f.u) };
    let starts_at_text = !f.m && starts_with_text(&node);
    Ok(Regex { progs: c.progs, groups: p.groups, names: p.names, utf: f.u, anchored, marks: c.marks, first, starts_at_text })
}

struct Parser {
    s: Vec<char>,
    i: usize,
    groups: usize,
    names: Vec<(String, usize)>,
    f: Flags,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn err<T>(&self, what: &str) -> Result<T, ReError> {
        Err(ReError(format!("{what} at offset {}", self.i)))
    }

    fn alt(&mut self) -> Result<Node, ReError> {
        let saved = self.f;
        let mut alts = vec![self.cat()?];
        while self.eat('|') {
            alts.push(self.cat()?);
        }
        self.f = saved;
        Ok(if alts.len() == 1 { alts.pop().unwrap_or(Node::Empty) } else { Node::Alt(alts) })
    }

    fn cat(&mut self) -> Result<Node, ReError> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            if self.f.x {
                if c.is_whitespace() {
                    self.i += 1;
                    continue;
                }
                if c == '#' {
                    while let Some(c) = self.peek() {
                        self.i += 1;
                        if c == '\n' {
                            break;
                        }
                    }
                    continue;
                }
            }
            // \Q...\E: all literal
            if c == '\\' && self.s.get(self.i + 1) == Some(&'Q') {
                self.i += 2;
                while self.i < self.s.len() && !(self.s[self.i] == '\\' && self.s.get(self.i + 1) == Some(&'E')) {
                    let ch = self.s[self.i];
                    self.i += 1;
                    items.push(self.lit(ch));
                }
                self.i = (self.i + 2).min(self.s.len());
                continue;
            }
            let atom = self.atom()?;
            if matches!(atom, Node::Flags) {
                continue;
            }
            let atom = self.quant(atom)?;
            items.push(atom);
        }
        Ok(match items.len() {
            0 => Node::Empty,
            1 => items.pop().unwrap_or(Node::Empty),
            _ => Node::Cat(items),
        })
    }

    /// A literal character as the flags say (`i`: either case).
    fn lit(&self, c: char) -> Node {
        if !self.f.u && c as u32 >= 0x80 {
            // without `u` the pattern is bytes: a character written in it is its UTF-8 bytes
            let mut b = [0u8; 4];
            return Node::Cat(c.encode_utf8(&mut b).bytes().map(|x| Node::Lit(x as u32)).collect());
        }
        if self.f.i && c.to_lowercase().ne(c.to_uppercase()) {
            Node::Class(Class { items: vec![Item::Range(c as u32, c as u32)], neg: false, icase: true })
        } else {
            Node::Lit(c as u32)
        }
    }

    fn quant(&mut self, atom: Node) -> Result<Node, ReError> {
        let (min, max) = match self.peek() {
            Some('*') => {
                self.i += 1;
                (0, None)
            }
            Some('+') => {
                self.i += 1;
                (1, None)
            }
            Some('?') => {
                self.i += 1;
                (0, Some(1))
            }
            Some('{') => match self.braces() {
                Some(mm) => mm,
                None => return Ok(atom),
            },
            _ => return Ok(atom),
        };
        if matches!(atom, Node::Assert(_) | Node::Empty) {
            return Ok(atom);
        }
        let mut greedy = !self.f.ungreedy;
        if self.eat('?') {
            greedy = !greedy;
        } else {
            // possessive: read as greedy
            self.eat('+');
        }
        if max.is_some_and(|m| m < min) {
            return self.err("numbers out of order in {} quantifier");
        }
        if min > MAX_REPEAT || max.is_some_and(|m| m > MAX_REPEAT) {
            return self.err("quantifier too large");
        }
        Ok(Node::Repeat { node: Box::new(atom), min, max, greedy })
    }

    /// `{n}`, `{n,}`, `{n,m}` (anything else is literal `{`).
    fn braces(&mut self) -> Option<(u32, Option<u32>)> {
        let start = self.i;
        self.i += 1;
        let num = |p: &mut Parser| -> Option<u32> {
            let st = p.i;
            while p.peek().is_some_and(|c| c.is_ascii_digit()) {
                p.i += 1;
            }
            if p.i == st {
                None
            } else {
                p.s[st..p.i].iter().collect::<String>().parse().ok()
            }
        };
        let min = num(self);
        let r = if self.eat(',') {
            let max = num(self);
            if self.eat('}') && (min.is_some() || max.is_some()) {
                Some((min.unwrap_or(0), max))
            } else {
                None
            }
        } else if self.eat('}') {
            min.map(|m| (m, Some(m)))
        } else {
            None
        };
        if r.is_none() {
            self.i = start;
        }
        r
    }

    fn atom(&mut self) -> Result<Node, ReError> {
        let Some(c) = self.peek() else { return Ok(Node::Empty) };
        self.i += 1;
        Ok(match c {
            '.' => {
                if self.f.s {
                    Node::Class(Class { items: vec![Item::Range(0, 0x10FFFF)], neg: false, icase: false })
                } else {
                    Node::Any
                }
            }
            '^' => Node::Assert(if self.f.m { Anchor::Bol } else { Anchor::StartText }),
            '$' => Node::Assert(if self.f.m {
                Anchor::Eol
            } else if self.f.d {
                Anchor::EndText
            } else {
                Anchor::EndTextZ
            }),
            '[' => Node::Class(self.class()?),
            '(' => self.group()?,
            '\\' => self.escape()?,
            '{' if self.peek().is_some_and(|c| c.is_ascii_digit()) => {
                // a quantifier with nothing before it
                return self.err("quantifier does not follow a repeatable item");
            }
            '*' | '+' | '?' => return self.err("quantifier does not follow a repeatable item"),
            c => self.lit(c),
        })
    }

    fn group(&mut self) -> Result<Node, ReError> {
        if self.eat('?') {
            let Some(c) = self.peek() else { return self.err("missing closing parenthesis") };
            match c {
                ':' | '>' => {
                    self.i += 1;
                    return self.close(None);
                }
                '=' | '!' => {
                    self.i += 1;
                    let n = self.alt()?;
                    if !self.eat(')') {
                        return self.err("missing closing parenthesis");
                    }
                    return Ok(Node::Look { ahead: true, neg: c == '!', node: Box::new(n) });
                }
                '<' if matches!(self.s.get(self.i + 1), Some('=') | Some('!')) => {
                    let neg = self.s[self.i + 1] == '!';
                    self.i += 2;
                    let n = self.alt()?;
                    if !self.eat(')') {
                        return self.err("missing closing parenthesis");
                    }
                    return Ok(Node::Look { ahead: false, neg, node: Box::new(n) });
                }
                '<' | 'P' | '\'' => {
                    if c == 'P' {
                        self.i += 1;
                        if self.peek() == Some('=') {
                            // (?P=name): a back reference
                            self.i += 1;
                            let name = self.name_until(')')?;
                            return self.named_backref(&name);
                        }
                    }
                    let end = if self.peek() == Some('\'') { '\'' } else { '>' };
                    self.i += 1;
                    let name = self.name_until(end)?;
                    let n = self.groups;
                    self.groups += 1;
                    self.names.push((name, n));
                    return self.close(Some(n));
                }
                _ => {
                    // inline flags: (?i) (?im-s) (?i:...)
                    let mut on = true;
                    let mut f = self.f;
                    loop {
                        match self.peek() {
                            Some('-') => on = false,
                            Some('i') => f.i = on,
                            Some('m') => f.m = on,
                            Some('s') => f.s = on,
                            Some('x') => f.x = on,
                            Some('U') => f.ungreedy = on,
                            Some('J') => {}
                            Some(')') => {
                                self.i += 1;
                                self.f = f;
                                return Ok(Node::Flags);
                            }
                            Some(':') => {
                                self.i += 1;
                                let saved = self.f;
                                self.f = f;
                                let r = self.close(None);
                                self.f = saved;
                                return r;
                            }
                            _ => return self.err("unrecognized character after (? or (?-"),
                        }
                        self.i += 1;
                    }
                }
            }
        }
        let n = self.groups;
        self.groups += 1;
        self.close(Some(n))
    }

    fn name_until(&mut self, end: char) -> Result<String, ReError> {
        let st = self.i;
        while self.peek().is_some_and(|c| c != end) {
            self.i += 1;
        }
        let name: String = self.s[st..self.i].iter().collect();
        if !self.eat(end) || name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return self.err("subpattern name expected");
        }
        Ok(name)
    }

    fn named_backref(&mut self, name: &str) -> Result<Node, ReError> {
        match self.names.iter().find(|(n, _)| n == name) {
            Some((_, g)) => Ok(Node::Backref(*g)),
            None => self.err("reference to non-existent subpattern"),
        }
    }

    fn close(&mut self, cap: Option<usize>) -> Result<Node, ReError> {
        let n = self.alt()?;
        if !self.eat(')') {
            return self.err("missing closing parenthesis");
        }
        Ok(Node::Group(cap, Box::new(n)))
    }

    /// After `\`.
    fn escape(&mut self) -> Result<Node, ReError> {
        let Some(c) = self.peek() else { return self.err("\\ at end of pattern") };
        self.i += 1;
        let kind = |k: Kind, neg: bool| Node::Class(Class { items: vec![Item::Kind(k, false)], neg, icase: false });
        Ok(match c {
            'd' => kind(Kind::Digit, false),
            'D' => kind(Kind::Digit, true),
            'w' => kind(Kind::Word, false),
            'W' => kind(Kind::Word, true),
            's' => kind(Kind::Space, false),
            'S' => kind(Kind::Space, true),
            'h' => kind(Kind::HSpace, false),
            'H' => kind(Kind::HSpace, true),
            'v' => kind(Kind::VSpace, false),
            'V' => kind(Kind::VSpace, true),
            'N' => Node::Any,
            'R' => Node::Alt(vec![Node::Cat(vec![Node::Lit(13), Node::Lit(10)]), kind(Kind::VSpace, false)]),
            'p' | 'P' => {
                let (p, neg) = self.prop()?;
                kind(Kind::Prop(p), (c == 'P') != neg)
            }
            'b' => Node::Assert(Anchor::Word),
            'B' => Node::Assert(Anchor::NotWord),
            'A' => Node::Assert(Anchor::StartText),
            'z' => Node::Assert(Anchor::EndText),
            'Z' => Node::Assert(Anchor::EndTextZ),
            'G' => Node::Assert(Anchor::G),
            'k' => {
                let end = match self.peek() {
                    Some('<') => '>',
                    Some('{') => '}',
                    Some('\'') => '\'',
                    _ => return self.err("\\k is not followed by a name"),
                };
                self.i += 1;
                let name = self.name_until(end)?;
                self.named_backref(&name)?
            }
            'g' => {
                let braced = self.eat('{');
                let st = self.i;
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.i += 1;
                }
                let n: usize = self.s[st..self.i].iter().collect::<String>().parse().map_err(|_| ReError("a numbered reference must not be zero".into()))?;
                if braced && !self.eat('}') {
                    return self.err("\\g is not followed by a number");
                }
                Node::Backref(n)
            }
            '1'..='9' => {
                // a back reference (`\1`), or octal when there are not that many groups and it reads as one
                let st = self.i - 1;
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.i += 1;
                }
                let n: usize = self.s[st..self.i].iter().collect::<String>().parse().unwrap_or(0);
                if n < 10 || n < self.groups {
                    Node::Backref(n)
                } else {
                    self.i = st;
                    let v = self.octal();
                    self.lit(char::from_u32(v).unwrap_or('\0'))
                }
            }
            _ => {
                let v = self.char_escape(c)?;
                match char::from_u32(v) {
                    Some(ch) if self.f.u || v < 0x80 => self.lit(ch),
                    _ => Node::Lit(v),
                }
            }
        })
    }

    fn octal(&mut self) -> u32 {
        let mut v = 0u32;
        let mut n = 0;
        while n < 3 && self.peek().is_some_and(|c| ('0'..='7').contains(&c)) {
            v = v * 8 + self.s[self.i] as u32 - '0' as u32;
            self.i += 1;
            n += 1;
        }
        v
    }

    /// A character written with `\`: `\n`, `\x41`, `\x{0E01}`, `\0`, `\/`...
    fn char_escape(&mut self, c: char) -> Result<u32, ReError> {
        Ok(match c {
            'n' => 10,
            'r' => 13,
            't' => 9,
            'f' => 12,
            'e' => 27,
            'a' => 7,
            '0' => {
                self.i -= 1;
                self.octal()
            }
            'o' if self.peek() == Some('{') => {
                self.i += 1;
                let st = self.i;
                while self.peek().is_some_and(|c| c != '}') {
                    self.i += 1;
                }
                let v = u32::from_str_radix(&self.s[st..self.i].iter().collect::<String>(), 8).map_err(|_| ReError("bad \\o{}".into()))?;
                self.i += 1;
                v
            }
            'x' => {
                if self.eat('{') {
                    let st = self.i;
                    while self.peek().is_some_and(|c| c != '}') {
                        self.i += 1;
                    }
                    let v = u32::from_str_radix(&self.s[st..self.i].iter().collect::<String>(), 16).map_err(|_| ReError("bad \\x{}".into()))?;
                    if !self.eat('}') {
                        return self.err("missing } after \\x{");
                    }
                    if !self.f.u && v > 0xFF {
                        return self.err("character code point value in \\x{} or \\o{} is too large");
                    }
                    v
                } else {
                    let st = self.i;
                    while self.i - st < 2 && self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                        self.i += 1;
                    }
                    u32::from_str_radix(&self.s[st..self.i].iter().collect::<String>(), 16).unwrap_or(0)
                }
            }
            'c' => {
                let Some(x) = self.peek() else { return self.err("\\c at end of pattern") };
                self.i += 1;
                (x.to_ascii_uppercase() as u32) ^ 0x40
            }
            c if c.is_ascii_alphanumeric() => return self.err(&format!("unrecognized character follows \\ ({c})")),
            c => c as u32,
        })
    }

    /// `\pL`, `\p{Lu}`, `\p{^L}`, `\p{Thai}`.
    fn prop(&mut self) -> Result<(Prop, bool), ReError> {
        let name: String = if self.eat('{') {
            let st = self.i;
            while self.peek().is_some_and(|c| c != '}') {
                self.i += 1;
            }
            let n = self.s[st..self.i].iter().collect();
            if !self.eat('}') {
                return self.err("malformed \\P or \\p sequence");
            }
            n
        } else {
            match self.peek() {
                Some(c) => {
                    self.i += 1;
                    c.to_string()
                }
                None => return self.err("malformed \\P or \\p sequence"),
            }
        };
        let (neg, name) = match name.strip_prefix('^') {
            Some(n) => (true, n.to_string()),
            None => (false, name),
        };
        let p = match name.trim() {
            "Any" => Prop::Any,
            "L" | "L&" => Prop::L,
            "Lu" => Prop::Lu,
            "Ll" => Prop::Ll,
            "N" => Prop::N,
            "Nd" => Prop::Nd,
            "P" => Prop::P,
            "S" => Prop::S,
            "Z" | "Zs" => Prop::Z,
            "M" | "Mn" | "Mc" => Prop::M,
            "Thai" => Prop::Thai,
            "Latin" => Prop::Latin,
            "Han" => Prop::Han,
            _ => return self.err("unknown property name after \\P or \\p"),
        };
        Ok((p, neg))
    }

    fn class(&mut self) -> Result<Class, ReError> {
        let neg = self.eat('^');
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let Some(c) = self.peek() else { return self.err("missing terminating ] for character class") };
            if c == ']' && !first {
                self.i += 1;
                break;
            }
            first = false;
            self.i += 1;
            // [:alpha:]
            if c == '[' && self.peek() == Some(':') {
                let st = self.i + 1;
                if let Some(end) = (st..self.s.len().saturating_sub(1)).find(|&k| self.s[k] == ':' && self.s[k + 1] == ']') {
                    let name: String = self.s[st..end].iter().collect();
                    self.i = end + 2;
                    let (k, n) = match name.trim_start_matches('^') {
                        "digit" => (Kind::Digit, false),
                        "space" => (Kind::Space, false),
                        "word" => (Kind::Word, false),
                        "alpha" => {
                            items.push(Item::Range('a' as u32, 'z' as u32));
                            items.push(Item::Range('A' as u32, 'Z' as u32));
                            continue;
                        }
                        "alnum" => {
                            items.push(Item::Range('a' as u32, 'z' as u32));
                            items.push(Item::Range('A' as u32, 'Z' as u32));
                            items.push(Item::Range('0' as u32, '9' as u32));
                            continue;
                        }
                        "upper" => {
                            items.push(Item::Range('A' as u32, 'Z' as u32));
                            continue;
                        }
                        "lower" => {
                            items.push(Item::Range('a' as u32, 'z' as u32));
                            continue;
                        }
                        "xdigit" => {
                            items.push(Item::Range('0' as u32, '9' as u32));
                            items.push(Item::Range('a' as u32, 'f' as u32));
                            items.push(Item::Range('A' as u32, 'F' as u32));
                            continue;
                        }
                        "punct" => {
                            for (a, b) in [(0x21, 0x2F), (0x3A, 0x40), (0x5B, 0x60), (0x7B, 0x7E)] {
                                items.push(Item::Range(a, b));
                            }
                            continue;
                        }
                        _ => return self.err("unknown POSIX class name"),
                    };
                    items.push(Item::Kind(k, n || name.starts_with('^')));
                    continue;
                }
            }
            let lo = if c == '\\' {
                let Some(e) = self.peek() else { return self.err("\\ at end of pattern") };
                self.i += 1;
                match e {
                    'd' => {
                        items.push(Item::Kind(Kind::Digit, false));
                        continue;
                    }
                    'D' => {
                        items.push(Item::Kind(Kind::Digit, true));
                        continue;
                    }
                    'w' => {
                        items.push(Item::Kind(Kind::Word, false));
                        continue;
                    }
                    'W' => {
                        items.push(Item::Kind(Kind::Word, true));
                        continue;
                    }
                    's' => {
                        items.push(Item::Kind(Kind::Space, false));
                        continue;
                    }
                    'S' => {
                        items.push(Item::Kind(Kind::Space, true));
                        continue;
                    }
                    'h' => {
                        items.push(Item::Kind(Kind::HSpace, false));
                        continue;
                    }
                    'v' => {
                        items.push(Item::Kind(Kind::VSpace, false));
                        continue;
                    }
                    'p' | 'P' => {
                        let (p, neg2) = self.prop()?;
                        items.push(Item::Kind(Kind::Prop(p), (e == 'P') != neg2));
                        continue;
                    }
                    'b' => 8,
                    _ => self.char_escape(e)?,
                }
            } else {
                c as u32
            };
            // a range a-z (a `-` last, or before `]`, is itself)
            if self.peek() == Some('-') && self.s.get(self.i + 1).is_some_and(|&n| n != ']') {
                self.i += 1;
                let Some(h) = self.peek() else { return self.err("missing terminating ] for character class") };
                self.i += 1;
                let hi = if h == '\\' {
                    let Some(e) = self.peek() else { return self.err("\\ at end of pattern") };
                    self.i += 1;
                    if matches!(e, 'd' | 'D' | 'w' | 'W' | 's' | 'S') {
                        // [a-\d]: `-` is itself
                        items.push(Item::Range(lo, lo));
                        items.push(Item::Range('-' as u32, '-' as u32));
                        self.i -= 2;
                        continue;
                    }
                    self.char_escape(e)?
                } else {
                    h as u32
                };
                if hi < lo {
                    return self.err("range out of order in character class");
                }
                self.push_range(&mut items, lo, hi);
            } else {
                self.push_range(&mut items, lo, lo);
            }
        }
        Ok(Class { items, neg, icase: self.f.i })
    }

    /// A range of the class; without `u` a character above 0x7F is its UTF-8 bytes (as PCRE reads
    /// a pattern's bytes).
    fn push_range(&self, items: &mut Vec<Item>, lo: u32, hi: u32) {
        if !self.f.u && hi > 0xFF {
            for c in [lo, hi] {
                if let Some(ch) = char::from_u32(c) {
                    let mut b = [0u8; 4];
                    for &x in ch.encode_utf8(&mut b).as_bytes() {
                        items.push(Item::Range(x as u32, x as u32));
                    }
                }
            }
            return;
        }
        items.push(Item::Range(lo, hi));
    }
}

struct Compiler {
    progs: Vec<Vec<Inst>>,
    marks: usize,
}

impl Compiler {
    fn emit(&mut self, p: usize, i: Inst) -> Result<usize, ReError> {
        let at = self.progs[p].len();
        if at > MAX_PROGRAM {
            return Err(ReError("regular expression is too large".into()));
        }
        self.progs[p].push(i);
        Ok(at)
    }

    fn emit_node(&mut self, p: usize, n: &Node) -> Result<(), ReError> {
        match n {
            Node::Empty | Node::Flags => {}
            Node::Lit(c) => {
                self.emit(p, Inst::Lit(*c, false))?;
            }
            Node::Any => {
                self.emit(p, Inst::Any)?;
            }
            Node::Class(c) => {
                if let ([Item::Range(a, b)], false, false) = (c.items.as_slice(), c.neg, c.icase) {
                    if a == b {
                        self.emit(p, Inst::Lit(*a, false))?;
                        return Ok(());
                    }
                }
                if let ([Item::Range(a, b)], false, true) = (c.items.as_slice(), c.neg, c.icase) {
                    if a == b {
                        self.emit(p, Inst::Lit(*a, true))?;
                        return Ok(());
                    }
                }
                self.emit(p, Inst::Class(Box::new(c.clone())))?;
            }
            Node::Cat(items) => {
                for i in items {
                    self.emit_node(p, i)?;
                }
            }
            Node::Alt(alts) => {
                let mut jumps = Vec::new();
                for (k, a) in alts.iter().enumerate() {
                    if k + 1 < alts.len() {
                        let split = self.emit(p, Inst::Split(0, 0))?;
                        self.emit_node(p, a)?;
                        jumps.push(self.emit(p, Inst::Jmp(0))?);
                        let next = self.progs[p].len();
                        self.progs[p][split] = Inst::Split(split + 1, next);
                    } else {
                        self.emit_node(p, a)?;
                    }
                }
                let end = self.progs[p].len();
                for j in jumps {
                    self.progs[p][j] = Inst::Jmp(end);
                }
            }
            Node::Group(cap, inner) => match cap {
                Some(g) => {
                    self.emit(p, Inst::Save(g * 2))?;
                    self.emit_node(p, inner)?;
                    self.emit(p, Inst::Save(g * 2 + 1))?;
                }
                None => self.emit_node(p, inner)?,
            },
            Node::Repeat { node, min, max, greedy } => {
                for _ in 0..*min {
                    self.emit_node(p, node)?;
                }
                match max {
                    None => {
                        // L: split(body, end); body; [progress]; jmp L
                        let empty = can_be_empty(node);
                        let mark = if empty {
                            self.marks += 1;
                            Some(self.marks - 1)
                        } else {
                            None
                        };
                        let l = self.emit(p, Inst::Split(0, 0))?;
                        if let Some(m) = mark {
                            self.emit(p, Inst::Mark(m))?;
                        }
                        self.emit_node(p, node)?;
                        if let Some(m) = mark {
                            self.emit(p, Inst::Progress(m))?;
                        }
                        self.emit(p, Inst::Jmp(l))?;
                        let end = self.progs[p].len();
                        self.progs[p][l] = if *greedy { Inst::Split(l + 1, end) } else { Inst::Split(end, l + 1) };
                    }
                    Some(m) => {
                        let mut splits = Vec::new();
                        for _ in *min..*m {
                            splits.push(self.emit(p, Inst::Split(0, 0))?);
                            self.emit_node(p, node)?;
                        }
                        let end = self.progs[p].len();
                        for s in splits {
                            self.progs[p][s] = if *greedy { Inst::Split(s + 1, end) } else { Inst::Split(end, s + 1) };
                        }
                    }
                }
            }
            Node::Assert(a) => {
                self.emit(p, Inst::Assert(*a))?;
            }
            Node::Look { ahead, neg, node } => {
                let mut subs = Vec::new();
                let alts: Vec<&Node> = match (&**node, ahead) {
                    (Node::Alt(a), false) => a.iter().collect(),
                    (n, _) => vec![n],
                };
                for a in alts {
                    let len = if *ahead {
                        None
                    } else {
                        Some(fixed_len(a).ok_or_else(|| ReError("lookbehind assertion is not fixed length".into()))?)
                    };
                    let sub = self.progs.len();
                    self.progs.push(Vec::new());
                    self.emit_node(sub, a)?;
                    self.emit(sub, Inst::Match)?;
                    subs.push((sub, len));
                }
                self.emit(p, Inst::Look { neg: *neg, subs })?;
            }
            Node::Backref(g) => {
                self.emit(p, Inst::Backref(*g))?;
            }
        }
        Ok(())
    }
}

fn can_be_empty(n: &Node) -> bool {
    match n {
        Node::Empty | Node::Flags | Node::Assert(_) | Node::Look { .. } | Node::Backref(_) => true,
        Node::Lit(_) | Node::Any | Node::Class(_) => false,
        Node::Cat(v) => v.iter().all(can_be_empty),
        Node::Alt(v) => v.iter().any(can_be_empty),
        Node::Group(_, n) => can_be_empty(n),
        Node::Repeat { node, min, .. } => *min == 0 || can_be_empty(node),
    }
}

/// How many characters a lookbehind's alternative takes (None: it varies).
fn fixed_len(n: &Node) -> Option<usize> {
    match n {
        Node::Empty | Node::Flags | Node::Assert(_) | Node::Look { .. } => Some(0),
        Node::Lit(_) | Node::Any | Node::Class(_) => Some(1),
        Node::Cat(v) => v.iter().map(fixed_len).sum(),
        Node::Alt(v) => {
            let lens: Option<Vec<usize>> = v.iter().map(fixed_len).collect();
            let lens = lens?;
            if lens.windows(2).all(|w| w[0] == w[1]) {
                lens.first().copied().or(Some(0))
            } else {
                None
            }
        }
        Node::Group(_, n) => fixed_len(n),
        Node::Repeat { node, min, max, .. } if Some(*min) == *max => fixed_len(node).map(|l| l * *min as usize),
        _ => None,
    }
}

/// A byte every match starts with (`/abc/` 'a'), for skipping ahead.
fn first_byte(n: &Node, utf: bool) -> Option<u8> {
    match n {
        Node::Lit(c) if *c < 0x80 => Some(*c as u8),
        Node::Lit(c) if utf => char::from_u32(*c).map(|ch| {
            let mut b = [0u8; 4];
            ch.encode_utf8(&mut b).as_bytes()[0]
        }),
        Node::Cat(v) => {
            for x in v {
                match x {
                    Node::Flags => continue,
                    Node::Group(_, inner) => return first_byte(inner, utf),
                    other => return first_byte(other, utf),
                }
            }
            None
        }
        Node::Group(_, inner) => first_byte(inner, utf),
        Node::Repeat { node, min, .. } if *min > 0 => first_byte(node, utf),
        _ => None,
    }
}

fn starts_with_text(n: &Node) -> bool {
    match n {
        Node::Assert(Anchor::StartText) => true,
        Node::Cat(v) => v.first().is_some_and(starts_with_text),
        Node::Group(_, inner) => starts_with_text(inner),
        Node::Alt(v) => v.iter().all(starts_with_text),
        _ => false,
    }
}

// ---- characters ---------------------------------------------------------------------------

/// The character at `at`: (its value, its length in bytes). Without `u` a byte.
#[inline]
fn char_at(t: &[u8], at: usize, utf: bool) -> Option<(u32, usize)> {
    let b = *t.get(at)?;
    if !utf || b < 0x80 {
        return Some((b as u32, 1));
    }
    let n = if b >= 0xF0 {
        4
    } else if b >= 0xE0 {
        3
    } else if b >= 0xC0 {
        2
    } else {
        return Some((b as u32, 1));
    };
    let s = std::str::from_utf8(t.get(at..at + n)?).ok()?;
    s.chars().next().map(|c| (c as u32, n))
}

/// The character before `at`.
fn char_before(t: &[u8], at: usize, utf: bool) -> Option<(u32, usize)> {
    if at == 0 {
        return None;
    }
    if !utf {
        return Some((t[at - 1] as u32, 1));
    }
    let mut st = at - 1;
    while st > 0 && at - st < 4 && (t[st] & 0xC0) == 0x80 {
        st -= 1;
    }
    char_at(t, st, utf).filter(|(_, n)| st + n == at).or(Some((t[at - 1] as u32, 1)))
}

/// Thai's block, letter by letter, as Unicode gives its categories.
fn thai(c: u32) -> Option<Prop> {
    Some(match c {
        0x0E01..=0x0E30 | 0x0E32 | 0x0E33 | 0x0E40..=0x0E46 => Prop::L,
        0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E => Prop::M,
        0x0E50..=0x0E59 => Prop::Nd,
        0x0E3F => Prop::S,
        0x0E4F | 0x0E5A | 0x0E5B => Prop::P,
        _ => return None,
    })
}

fn is_letter(c: u32) -> bool {
    if let Some(p) = thai(c) {
        return p == Prop::L;
    }
    char::from_u32(c).is_some_and(|ch| ch.is_alphabetic() && !is_mark(c))
}

fn is_mark(c: u32) -> bool {
    if let Some(p) = thai(c) {
        return p == Prop::M;
    }
    // the combining marks' main blocks
    matches!(c, 0x0300..=0x036F | 0x0483..=0x0489 | 0x0591..=0x05BD | 0x0610..=0x061A | 0x064B..=0x065F | 0x0900..=0x0903 | 0x093A..=0x094F | 0x0E31 | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

fn is_digit_u(c: u32) -> bool {
    if let Some(p) = thai(c) {
        return p == Prop::Nd;
    }
    char::from_u32(c).is_some_and(|ch| ch.is_ascii_digit() || (ch.is_numeric() && ch.to_digit(10).is_none() && matches!(c, 0x0660..=0x0669 | 0x06F0..=0x06F9 | 0x0966..=0x096F | 0x09E6..=0x09EF | 0x0ED0..=0x0ED9 | 0xFF10..=0xFF19)))
}

fn is_number(c: u32) -> bool {
    if let Some(p) = thai(c) {
        return p == Prop::Nd;
    }
    char::from_u32(c).is_some_and(|ch| ch.is_numeric())
}

fn is_space_u(c: u32) -> bool {
    matches!(c, 9..=13 | 0x20 | 0x85 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000)
}

fn kind_matches(k: Kind, c: u32, utf: bool) -> bool {
    match k {
        Kind::Digit => {
            if utf {
                is_digit_u(c)
            } else {
                (b'0' as u32..=b'9' as u32).contains(&c)
            }
        }
        Kind::Word => {
            if utf {
                c == '_' as u32 || is_letter(c) || is_number(c)
            } else {
                c < 0x80 && ((c as u8).is_ascii_alphanumeric() || c == '_' as u32)
            }
        }
        Kind::Space => {
            if utf {
                is_space_u(c)
            } else {
                matches!(c, 9..=13 | 0x20)
            }
        }
        Kind::HSpace => matches!(c, 9 | 0x20 | 0xA0 | 0x1680 | 0x180E | 0x2000..=0x200A | 0x202F | 0x205F | 0x3000),
        Kind::VSpace => matches!(c, 10..=13 | 0x85 | 0x2028 | 0x2029),
        Kind::Prop(p) => {
            let ch = char::from_u32(c);
            match p {
                Prop::Any => true,
                Prop::L => is_letter(c),
                Prop::Lu => ch.is_some_and(char::is_uppercase),
                Prop::Ll => ch.is_some_and(char::is_lowercase),
                Prop::N => is_number(c),
                Prop::Nd => is_digit_u(c),
                Prop::M => is_mark(c),
                Prop::Z => matches!(c, 0x20 | 0xA0 | 0x1680 | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000),
                Prop::P => thai(c) == Some(Prop::P) || ch.is_some_and(|x| x.is_ascii_punctuation() && !"$+<=>^`|~".contains(x)) || matches!(c, 0x2010..=0x2027 | 0x3001..=0x3003 | 0x00A1 | 0x00A7 | 0x00AB | 0x00B6 | 0x00B7 | 0x00BB | 0x00BF),
                Prop::S => thai(c) == Some(Prop::S) || ch.is_some_and(|x| "$+<=>^`|~".contains(x)) || matches!(c, 0x00A2..=0x00A6 | 0x00A8 | 0x00A9 | 0x00AC | 0x00AE..=0x00B1 | 0x00B4 | 0x00D7 | 0x00F7 | 0x20A0..=0x20CF | 0x2100..=0x214F | 0x2190..=0x23FF),
                Prop::Thai => matches!(c, 0x0E01..=0x0E3A | 0x0E40..=0x0E5B),
                Prop::Latin => ch.is_some_and(|x| x.is_ascii_alphabetic()) || matches!(c, 0xAA | 0xBA | 0xC0..=0xD6 | 0xD8..=0xF6 | 0xF8..=0x24F | 0x1E00..=0x1EFF),
                Prop::Han => matches!(c, 0x2E80..=0x2FDF | 0x3005 | 0x3007 | 0x3021..=0x3029 | 0x3038..=0x303B | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3134F),
            }
        }
    }
}

fn fold(c: u32, utf: bool) -> u32 {
    if c < 0x80 {
        return (c as u8).to_ascii_lowercase() as u32;
    }
    if !utf {
        return c;
    }
    char::from_u32(c).and_then(|ch| ch.to_lowercase().next()).map_or(c, |x| x as u32)
}

impl Class {
    fn matches(&self, c: u32, utf: bool) -> bool {
        let hit = |x: u32| {
            self.items.iter().any(|it| match it {
                Item::Range(a, b) => *a <= x && x <= *b,
                Item::Kind(k, neg) => kind_matches(*k, x, utf) != *neg,
            })
        };
        let mut r = hit(c);
        if !r && self.icase {
            let lo = fold(c, utf);
            r = hit(lo);
            if !r {
                let up = if c < 0x80 {
                    (c as u8).to_ascii_uppercase() as u32
                } else if utf {
                    char::from_u32(c).and_then(|ch| ch.to_uppercase().next()).map_or(c, |x| x as u32)
                } else {
                    c
                };
                r = hit(up);
            }
        }
        r != self.neg
    }
}

// ---- running ------------------------------------------------------------------------------

/// The search went past [`STEP_LIMIT`] (PHP: PREG_BACKTRACK_LIMIT_ERROR).
#[derive(Debug)]
pub struct TooLong;

enum Bt {
    Try(usize, usize),
    Slot(usize, Option<usize>),
    Mark(usize, Option<usize>),
}

/// Where groups matched: `caps[2g]`, `caps[2g+1]` byte offsets.
pub type Caps = Vec<Option<usize>>;

struct Run<'t> {
    re: &'t Regex,
    t: &'t [u8],
    /// Where the search started (`\G`).
    g: usize,
    steps: u64,
    limit: u64,
    /// The whole match may not be empty at this place (preg_match_all after an empty match).
    not_empty_at: Option<usize>,
}

impl Regex {
    /// The first match at or after `from` (and, with `anchored`, only at `from`).
    pub fn find_at(&self, t: &[u8], from: usize, anchored: bool, not_empty_at: Option<usize>) -> Result<Option<Caps>, TooLong> {
        let mut run = Run { re: self, t, g: from, steps: 0, limit: STEP_LIMIT + STEPS_PER_BYTE * t.len() as u64, not_empty_at };
        let mut caps: Caps = vec![None; self.groups * 2];
        let mut marks: Vec<Option<usize>> = vec![None; self.marks];
        let mut at = from;
        let only_once = anchored || self.anchored || (self.starts_at_text && from > 0);
        loop {
            if at > t.len() {
                return Ok(None);
            }
            if !only_once {
                if let Some(b) = self.first {
                    match t[at..].iter().position(|&x| x == b) {
                        Some(k) => at += k,
                        None => return Ok(None),
                    }
                }
            }
            for c in caps.iter_mut() {
                *c = None;
            }
            if let Some(end) = run.exec(0, at, &mut caps, &mut marks)? {
                caps[0] = Some(at);
                caps[1] = Some(end);
                return Ok(Some(caps));
            }
            if only_once || (self.starts_at_text && at == 0) {
                return Ok(None);
            }
            // the next character (with `u` a whole one)
            at += match char_at(t, at, self.utf) {
                Some((_, n)) => n,
                None => 1,
            };
        }
    }
}

impl Run<'_> {
    /// Runs program `p` from `pos`: where it ended, or None.
    fn exec(&mut self, p: usize, start: usize, caps: &mut Caps, marks: &mut [Option<usize>]) -> Result<Option<usize>, TooLong> {
        let prog = &self.re.progs[p];
        let utf = self.re.utf;
        let t = self.t;
        let mut stack: Vec<Bt> = Vec::new();
        let mut pc = 0usize;
        let mut pos = start;
        loop {
            self.steps += 1;
            if self.steps > self.limit {
                return Err(TooLong);
            }
            let ok = match &prog[pc] {
                Inst::Match => {
                    if p == 0 && self.not_empty_at == Some(start) && pos == start {
                        false
                    } else {
                        return Ok(Some(pos));
                    }
                }
                Inst::Lit(c, icase) => match char_at(t, pos, utf) {
                    Some((x, n)) if x == *c || (*icase && fold(x, utf) == fold(*c, utf)) => {
                        pos += n;
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Any => match char_at(t, pos, utf) {
                    Some((x, n)) if x != 10 => {
                        pos += n;
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Class(c) => match char_at(t, pos, utf) {
                    Some((x, n)) if c.matches(x, utf) => {
                        pos += n;
                        pc += 1;
                        true
                    }
                    _ => false,
                },
                Inst::Split(a, b) => {
                    stack.push(Bt::Try(*b, pos));
                    pc = *a;
                    true
                }
                Inst::Jmp(a) => {
                    pc = *a;
                    true
                }
                Inst::Save(s) => {
                    stack.push(Bt::Slot(*s, caps[*s]));
                    caps[*s] = Some(pos);
                    pc += 1;
                    true
                }
                Inst::Mark(m) => {
                    stack.push(Bt::Mark(*m, marks[*m]));
                    marks[*m] = Some(pos);
                    pc += 1;
                    true
                }
                Inst::Progress(m) => {
                    if marks[*m] == Some(pos) {
                        false
                    } else {
                        pc += 1;
                        true
                    }
                }
                Inst::Assert(a) => {
                    if self.assert(*a, pos) {
                        pc += 1;
                        true
                    } else {
                        false
                    }
                }
                Inst::Backref(g) => match (caps.get(g * 2).copied().flatten(), caps.get(g * 2 + 1).copied().flatten()) {
                    (Some(s), Some(e)) => {
                        let len = e - s;
                        if t.len() >= pos + len && t[s..e] == t[pos..pos + len] {
                            pos += len;
                            pc += 1;
                            true
                        } else {
                            false
                        }
                    }
                    _ => false,
                },
                Inst::Look { neg, subs } => {
                    let mut found = false;
                    let saved: Caps = caps.clone();
                    for (sub, len) in subs {
                        let from = match len {
                            None => Some(pos),
                            Some(l) => {
                                // `l` characters back
                                let mut at = pos;
                                let mut ok = true;
                                for _ in 0..*l {
                                    match char_before(t, at, utf) {
                                        Some((_, n)) => at -= n,
                                        None => {
                                            ok = false;
                                            break;
                                        }
                                    }
                                }
                                ok.then_some(at)
                            }
                        };
                        let Some(from) = from else { continue };
                        let saved_ne = self.not_empty_at.take();
                        let r = self.exec(*sub, from, caps, marks);
                        self.not_empty_at = saved_ne;
                        if let Some(end) = r? {
                            if len.is_none() || end == pos {
                                found = true;
                                break;
                            }
                        }
                    }
                    if *neg || !found {
                        // a negative look keeps no group; a failed one neither
                        *caps = saved;
                    }
                    if found != *neg {
                        pc += 1;
                        true
                    } else {
                        false
                    }
                }
            };
            if ok {
                continue;
            }
            // back to the last choice
            loop {
                match stack.pop() {
                    None => return Ok(None),
                    Some(Bt::Slot(s, old)) => caps[s] = old,
                    Some(Bt::Mark(m, old)) => marks[m] = old,
                    Some(Bt::Try(a, ps)) => {
                        pc = a;
                        pos = ps;
                        break;
                    }
                }
            }
        }
    }

    fn assert(&self, a: Anchor, pos: usize) -> bool {
        let t = self.t;
        let utf = self.re.utf;
        match a {
            Anchor::StartText => pos == 0,
            Anchor::Bol => pos == 0 || t[pos - 1] == b'\n',
            Anchor::Eol => pos == t.len() || t[pos] == b'\n',
            Anchor::EndText => pos == t.len(),
            Anchor::EndTextZ => pos == t.len() || (pos + 1 == t.len() && t[pos] == b'\n'),
            Anchor::G => pos == self.g,
            Anchor::Word | Anchor::NotWord => {
                let before = char_before(t, pos, utf).is_some_and(|(c, _)| kind_matches(Kind::Word, c, utf));
                let after = char_at(t, pos, utf).is_some_and(|(c, _)| kind_matches(Kind::Word, c, utf));
                (before != after) == (a == Anchor::Word)
            }
        }
    }
}

// ---- a cache of compiled patterns -----------------------------------------------------------

thread_local! {
    static CACHE: std::cell::RefCell<HashMap<String, std::rc::Rc<Result<Regex, ReError>>>> = std::cell::RefCell::new(HashMap::new());
}

/// A pattern compiled once for each thread (PHP keeps 4096; when full here, it starts again).
pub fn cached(pattern: &str) -> std::rc::Rc<Result<Regex, ReError>> {
    CACHE.with(|c| {
        if let Some(r) = c.borrow().get(pattern) {
            return r.clone();
        }
        let r = std::rc::Rc::new(compile(pattern));
        let mut c = c.borrow_mut();
        if c.len() >= 4096 {
            c.clear();
        }
        c.insert(pattern.to_string(), r.clone());
        r
    })
}
