//! `awk`, from POSIX: the program read into a tree, the tree run line by line.

use super::read::{open, piece};
use super::say::{number, Spec as Form};
use crate::regex::{decode, next, How, Regex};
use crate::util::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;

const CMD: &str = "awk";
/// Fields a line may be given, calls inside calls, and ( in (.
const FIELDS: usize = 10_000_000;
const CALLS: usize = 10_000;
const DEEP: usize = 500;

type Bytes = Rc<Vec<u8>>;
type Said<T> = Result<T, String>;

fn bad<T>(s: impl Into<String>) -> Said<T> {
    Err(s.into())
}

#[derive(Clone, Debug)]
enum V {
    /// Never given a value: 0 and "".
    None,
    Num(f64),
    Str(Bytes),
    /// From outside, and a number by its looks.
    Both(Bytes, f64),
}

#[derive(Default)]
struct Array {
    of: HashMap<Bytes, (u64, V)>,
    /// The order they came in: `for (k in a)` goes by it.
    n: u64,
}

impl Array {
    fn set(&mut self, k: Bytes, v: V) {
        self.n += 1;
        let n = self.n;
        self.of.entry(k).and_modify(|e| e.1 = v.clone()).or_insert((n, v));
    }
    fn get(&mut self, k: Bytes) -> V {
        // looked at is made, as POSIX has it
        self.n += 1;
        self.of.entry(k).or_insert((self.n, V::None)).1.clone()
    }
    fn keys(&self) -> Vec<Bytes> {
        let mut v: Vec<_> = self.of.iter().map(|(k, e)| (e.0, k.clone())).collect();
        v.sort_unstable_by_key(|e| e.0);
        v.into_iter().map(|e| e.1).collect()
    }
}

type Arr = Rc<RefCell<Array>>;

#[derive(Clone)]
enum Slot {
    V(V),
    A(Arr),
}

// ---- the words of a program

#[derive(Clone, PartialEq, Debug)]
enum T {
    Num(f64),
    Str(Vec<u8>),
    /// A name, and whether a ( follows it at once.
    Name(String, bool),
    Built(&'static str),
    Key(&'static str),
    Op(&'static str),
    Line,
    End,
}

const KEYS: &[&str] = &["BEGIN", "END", "function", "func", "if", "else", "while", "for", "do", "break", "continue", "next", "nextfile", "exit", "return", "delete", "in", "getline", "print", "printf", "switch", "case", "default"];
const BUILT: &[&str] = &[
    "length", "substr", "index", "split", "sub", "gsub", "match", "sprintf", "sin", "cos", "atan2", "exp", "log", "sqrt", "int", "rand", "srand", "tolower", "toupper", "system", "close", "fflush", "and", "or", "xor", "compl", "lshift", "rshift", "strftime",
    "systime", "mktime",
];
/// Longest first.
const OPS: &[&str] = &[
    "**=", "&&", "||", "**", "++", "--", "+=", "-=", "*=", "/=", "%=", "^=", "==", "<=", ">=", "!=", ">>", "!~", "{", "}", "(", ")", "[", "]", ";", ",", "+", "-", "*", "/", "%", "^", "!", ">", "<", "|", "?", ":", "~", "$", "=",
];

fn hex(c: u8) -> Option<u8> {
    char::from(c).to_digit(16).map(|d| d as u8)
}

/// What a backslash and what follows it are, and how many bytes that took; None for one that means nothing.
fn escape(s: &[u8]) -> Option<(u8, usize)> {
    Some(match s.first()? {
        b'n' => (b'\n', 1),
        b't' => (b'\t', 1),
        b'r' => (b'\r', 1),
        b'a' => (7, 1),
        b'b' => (8, 1),
        b'f' => (12, 1),
        b'v' => (11, 1),
        b'0'..=b'7' => {
            let n = s.iter().take(3).take_while(|c| (b'0'..=b'7').contains(c)).count();
            (s[..n].iter().fold(0u32, |a, c| a * 8 + u32::from(c - b'0')) as u8, n)
        }
        b'x' if s.get(1).copied().and_then(hex).is_some() => {
            let n = s[1..].iter().take(2).take_while(|c| hex(**c).is_some()).count();
            (s[1..=n].iter().fold(0, |a, c| a * 16 + hex(*c).unwrap_or(0)), n + 1)
        }
        _ => return None,
    })
}

/// A text's escapes read: `awk -v`, `NAME=value` and what stands in "".
fn unescape(s: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] != b'\\' || i + 1 == s.len() {
            v.push(s[i]);
            i += 1;
        } else if s[i + 1] == b'\n' {
            i += 2;
        } else if let Some((c, n)) = escape(&s[i + 1..]) {
            v.push(c);
            i += 1 + n;
        } else {
            v.push(s[i + 1]);
            i += 2;
        }
    }
    v
}

struct Words<'a> {
    s: &'a [u8],
    at: usize,
    line: usize,
}

impl Words<'_> {
    fn next(&mut self) -> Said<T> {
        let s = self.s;
        loop {
            match s.get(self.at) {
                Some(b' ' | b'\t' | b'\r') => self.at += 1,
                Some(b'\\') if s.get(self.at + 1) == Some(&b'\n') => {
                    self.at += 2;
                    self.line += 1;
                }
                Some(b'\\') if s[self.at..].starts_with(b"\\\r\n") => {
                    self.at += 3;
                    self.line += 1;
                }
                Some(b'#') => self.at += s[self.at..].iter().take_while(|&&c| c != b'\n').count(),
                _ => break,
            }
        }
        let Some(&c) = s.get(self.at) else { return Ok(T::End) };
        if c == b'\n' {
            self.at += 1;
            self.line += 1;
            return Ok(T::Line);
        }
        let rest = &s[self.at..];
        if c.is_ascii_digit() || c == b'.' && rest.get(1).is_some_and(u8::is_ascii_digit) {
            let n = number_long(rest);
            self.at += n;
            return Ok(T::Num(to_number(&rest[..n])));
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            let n = rest.iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_').count();
            self.at += n;
            let w = String::from_utf8_lossy(&rest[..n]).into_owned();
            if let Some(k) = KEYS.iter().find(|k| **k == w) {
                return Ok(T::Key(if *k == "func" { "function" } else { k }));
            }
            if let Some(b) = BUILT.iter().find(|b| **b == w) {
                return Ok(T::Built(b));
            }
            return Ok(T::Name(w, rest.get(n) == Some(&b'(')));
        }
        if c == b'"' {
            let mut i = 1;
            while rest.get(i).is_some_and(|&c| c != b'"') {
                if rest[i] == b'\\' {
                    i += 1;
                }
                if rest.get(i) == Some(&b'\n') {
                    if rest[i - 1] != b'\\' {
                        return bad("a text without its \"");
                    }
                    self.line += 1;
                }
                i += 1;
            }
            if i >= rest.len() {
                return bad("a text without its \"");
            }
            self.at += i + 1;
            return Ok(T::Str(unescape(&rest[1..i])));
        }
        for o in OPS {
            if rest.starts_with(o.as_bytes()) {
                self.at += o.len();
                return Ok(T::Op(match *o {
                    "**" => "^",
                    "**=" => "^=",
                    o => o,
                }));
            }
        }
        bad(format!("'{}' does not belong here", shown(&rest[..next(rest).1])))
    }

    /// The rest of a pattern, its first / read already.
    fn regex(&mut self) -> Said<Vec<u8>> {
        let mut v = Vec::new();
        let mut set = 0;
        loop {
            let Some(&c) = self.s.get(self.at).filter(|c| **c != b'\n') else { return bad("a pattern without its /") };
            self.at += 1;
            match c {
                b'/' if set == 0 => return Ok(v),
                b'\\' => {
                    let Some(&n) = self.s.get(self.at) else { return bad("a pattern without its /") };
                    self.at += 1;
                    if n != b'/' {
                        v.push(b'\\');
                    }
                    v.push(n);
                    if set > 0 {
                        set += 1;
                    }
                }
                _ => {
                    // in [ ] a / is itself; a ] right after the [ too
                    if set == 0 && c == b'[' {
                        set = 1;
                    } else if set > 0 && !(set == 1 && c == b'^' && v.last() == Some(&b'[')) {
                        if c == b'[' && matches!(self.s.get(self.at), Some(b':' | b'.' | b'=')) {
                            let k = self.s[self.at];
                            v.push(c);
                            while let Some(&d) = self.s.get(self.at).filter(|c| **c != b'\n') {
                                self.at += 1;
                                v.push(d);
                                if d == b']' && v[v.len() - 2] == k && v[v.len() - 3] != b'[' {
                                    break;
                                }
                            }
                            set += 1;
                            continue;
                        }
                        set = if c == b']' && set > 1 { 0 } else { set + 1 };
                    }
                    v.push(c);
                }
            }
        }
    }
}

/// How many bytes of it a number takes: `12`, `.5`, `1e3`, `0x1f`.
fn number_long(s: &[u8]) -> usize {
    let d = |i: usize| s[i.min(s.len())..].iter().take_while(|c| c.is_ascii_digit()).count();
    let sign = usize::from(matches!(s.first(), Some(b'+' | b'-')));
    if s.get(sign) == Some(&b'0') && matches!(s.get(sign + 1), Some(b'x' | b'X')) {
        let n = s[sign + 2..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
        if n > 0 {
            return sign + 2 + n;
        }
    }
    let a = d(sign);
    let mut i = sign + a;
    if s.get(i) == Some(&b'.') {
        let b = d(i + 1);
        if a + b == 0 {
            return 0;
        }
        i += 1 + b;
    } else if a == 0 {
        return 0;
    }
    if matches!(s.get(i), Some(b'e' | b'E')) {
        let g = usize::from(matches!(s.get(i + 1), Some(b'+' | b'-')));
        let n = d(i + 1 + g);
        if n > 0 {
            i += 1 + g + n;
        }
    }
    i
}

fn trim(s: &[u8]) -> &[u8] {
    let w = |c: &u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 11 | 12);
    &s[s.iter().take_while(|c| w(c)).count()..]
}

fn to_number(s: &[u8]) -> f64 {
    let s = trim(s);
    let n = &s[..number_long(s)];
    if n.is_empty() {
        return 0.0;
    }
    if n.len() < 16 && n.iter().all(u8::is_ascii_digit) {
        return n.iter().fold(0u64, |a, c| a * 10 + u64::from(c - b'0')) as f64;
    }
    let (minus, u) = match n[0] {
        b'-' => (true, &n[1..]),
        b'+' => (false, &n[1..]),
        _ => (false, n),
    };
    let v = if u.len() > 2 && matches!(u[1], b'x' | b'X') { u[2..].iter().fold(0.0, |a, c| a * 16.0 + f64::from(hex(*c).unwrap_or(0))) } else { std::str::from_utf8(u).ok().and_then(|t| t.parse().ok()).unwrap_or(0.0) };
    if minus {
        -v
    } else {
        v
    }
}

/// What comes from outside: a number too if it looks like one.
fn outside(s: Bytes) -> V {
    let t = trim(&s);
    let n = number_long(t);
    if n > 0 && trim(&t[n..]).is_empty() {
        let v = to_number(t);
        V::Both(s, v)
    } else {
        V::Str(s)
    }
}

// ---- the tree

#[derive(Clone, Debug, PartialEq)]
enum N {
    Num(f64),
    Str(Bytes),
    Re(usize),
    Global(usize),
    Local(usize),
    Field(Box<N>),
    Item(Box<N>, Vec<N>),
    Set(Box<N>, Box<N>),
    /// `+=` and the like.
    Change(u8, Box<N>, Box<N>),
    /// ++x --x (true) x++ x--
    Step(bool, f64, Box<N>),
    Two(u8, Box<N>, Box<N>),
    Compare(&'static str, Box<N>, Box<N>),
    Join(Vec<N>),
    Match(bool, Box<N>, Box<N>),
    And(Box<N>, Box<N>),
    Or(Box<N>, Box<N>),
    Not(Box<N>),
    Minus(Box<N>),
    Plus(Box<N>),
    If(Box<N>, Box<N>, Box<N>),
    In(Vec<N>, Box<N>),
    /// ( a, b ): what print takes, or stands before `in`.
    List(Vec<N>),
    Call(usize, Vec<N>),
    Built(&'static str, Vec<N>),
    /// The one it goes to, and where it comes from: the input, a file (<), a command (|).
    Getline(Option<Box<N>>, u8, Option<Box<N>>),
}

#[derive(Debug)]
enum S {
    Expr(N),
    /// What, and where to: 0 here, > >> |.
    Print(Vec<N>, &'static str, Option<N>),
    Printf(Vec<N>, &'static str, Option<N>),
    If(N, Box<S>, Option<Box<S>>),
    While(N, Box<S>),
    Do(Box<S>, N),
    For(Option<Box<S>>, Option<N>, Option<Box<S>>, Box<S>),
    Each(N, N, Box<S>),
    Block(Vec<S>),
    Break,
    Continue,
    Next,
    NextFile,
    Exit(Option<N>),
    Return(Option<N>),
    Delete(N, Option<Vec<N>>),
    Nothing,
}

struct Func {
    name: String,
    params: Vec<String>,
    arrays: Vec<bool>,
    body: S,
    made: bool,
    line: usize,
}

enum When {
    Always,
    If(N),
    Range(N, N),
}

struct Rule {
    when: When,
    /// None: print it.
    body: Option<S>,
}

const SPECIAL: [&str; 16] = ["NF", "NR", "FNR", "FS", "OFS", "ORS", "RS", "SUBSEP", "CONVFMT", "OFMT", "RSTART", "RLENGTH", "FILENAME", "ENVIRON", "ARGC", "ARGV"];
const NF: usize = 0;
const NR: usize = 1;
const FNR: usize = 2;
const FS: usize = 3;
const OFS: usize = 4;
const ORS: usize = 5;
const RS: usize = 6;
const SUBSEP: usize = 7;
const CONVFMT: usize = 8;
const OFMT: usize = 9;
const RSTART: usize = 10;
const RLENGTH: usize = 11;
const FILENAME: usize = 12;
const ENVIRON: usize = 13;
const ARGC: usize = 14;
const ARGV: usize = 15;

struct Reader<'a> {
    w: Words<'a>,
    t: T,
    names: HashMap<String, usize>,
    global_arrays: Vec<bool>,
    funcs: Vec<Func>,
    regexes: Vec<Vec<u8>>,
    /// The parameters of the function being read.
    params: Vec<String>,
    /// It.
    here: Option<usize>,
    /// Who calls whom with which bare names: arrays are found by it.
    calls: Vec<(Option<usize>, usize, Vec<Option<N>>)>,
    /// In print's words a > is where they go; in `for (` an `in` is the loop's.
    no_more: bool,
    deep: usize,
    loops: usize,
}

type B<T> = Said<T>;

fn b(n: N) -> Box<N> {
    Box::new(n)
}

impl Reader<'_> {
    fn go(&mut self) -> B<T> {
        let t = self.w.next()?;
        Ok(std::mem::replace(&mut self.t, t))
    }
    fn is(&self, o: &str) -> bool {
        matches!(&self.t, T::Op(x) if *x == o)
    }
    fn key(&self, o: &str) -> bool {
        matches!(&self.t, T::Key(x) if *x == o)
    }
    fn take(&mut self, o: &str) -> B<bool> {
        let y = self.is(o);
        if y {
            self.go()?;
        }
        Ok(y)
    }
    fn need(&mut self, o: &str) -> B<()> {
        if self.take(o)? {
            return Ok(());
        }
        bad(format!("{o} is missing before {}", self.now()))
    }
    fn now(&self) -> String {
        match &self.t {
            T::Num(n) => n.to_string(),
            T::Str(s) => format!("\"{}\"", shown(s)),
            T::Name(n, _) => n.clone(),
            T::Built(k) | T::Key(k) | T::Op(k) => (*k).to_string(),
            T::Line => "the end of the line".into(),
            T::End => "the end".into(),
        }
    }
    fn lines(&mut self) -> B<()> {
        while self.t == T::Line {
            self.go()?;
        }
        Ok(())
    }
    fn ends(&mut self) -> B<()> {
        while self.t == T::Line || self.is(";") {
            self.go()?;
        }
        Ok(())
    }

    fn program(&mut self) -> B<Vec<(u8, Rule)>> {
        let mut rules = Vec::new();
        self.ends()?;
        while self.t != T::End {
            if self.key("function") {
                self.function()?;
                self.ends()?;
                continue;
            }
            let kind = if self.key("BEGIN") {
                b'B'
            } else if self.key("END") {
                b'E'
            } else {
                b'M'
            };
            let mut when = When::Always;
            if kind != b'M' {
                self.go()?;
                if !self.is("{") {
                    return bad("BEGIN and END need their { on the same line");
                }
            } else if !self.is("{") {
                let a = self.expr()?;
                when = if self.take(",")? {
                    self.lines()?;
                    When::Range(a, self.expr()?)
                } else {
                    When::If(a)
                };
            }
            let body = if self.is("{") { Some(self.block()?) } else { None };
            rules.push((kind, Rule { when, body }));
            if !(self.t == T::Line || self.is(";") || self.t == T::End) && !matches!(rules.last(), Some((_, Rule { body: Some(_), .. }))) {
                return bad(format!("{} does not belong here", self.now()));
            }
            self.ends()?;
        }
        if let Some(f) = self.funcs.iter().find(|f| !f.made) {
            self.w.line = f.line;
            return bad(format!("no function {}", f.name));
        }
        self.spread()?;
        Ok(rules)
    }

    fn func(&mut self, name: &str) -> usize {
        if let Some(i) = self.funcs.iter().position(|f| f.name == name) {
            return i;
        }
        self.funcs.push(Func { name: name.into(), params: Vec::new(), arrays: Vec::new(), body: S::Nothing, made: false, line: self.w.line });
        self.funcs.len() - 1
    }

    fn function(&mut self) -> B<()> {
        self.go()?;
        let T::Name(name, _) = self.go()? else { return bad("a function needs a name of its own") };
        if SPECIAL.contains(&name.as_str()) {
            return bad(format!("{name} cannot be a function"));
        }
        self.need("(")?;
        let mut params = Vec::new();
        while !self.is(")") {
            let T::Name(p, _) = self.go()? else { return bad("a name is missing") };
            if params.contains(&p) || p == name {
                return bad(format!("{p} stands twice"));
            }
            params.push(p);
            if !self.take(",")? && !self.is(")") {
                return bad(") is missing");
            }
            self.lines()?;
        }
        self.go()?;
        self.lines()?;
        let i = self.func(&name);
        if self.funcs[i].made {
            return bad(format!("two functions {name}"));
        }
        self.funcs[i].made = true;
        self.funcs[i].arrays = vec![false; params.len()];
        self.params = params;
        self.here = Some(i);
        let body = self.block()?;
        self.here = None;
        self.funcs[i].params = std::mem::take(&mut self.params);
        self.funcs[i].body = body;
        Ok(())
    }

    fn block(&mut self) -> B<S> {
        self.need("{")?;
        self.deeper()?;
        let mut v = Vec::new();
        self.ends()?;
        while !self.is("}") {
            if self.t == T::End {
                return bad("a { without }");
            }
            v.push(self.stmt()?);
            self.ends()?;
        }
        self.go()?;
        self.deep -= 1;
        Ok(S::Block(v))
    }

    fn deeper(&mut self) -> B<()> {
        self.deep += 1;
        if self.deep > DEEP {
            return bad("too many ( and { inside each other");
        }
        Ok(())
    }

    /// The end of a simple statement.
    fn end(&mut self) -> B<()> {
        if self.t == T::Line || self.is(";") {
            self.go()?;
            return Ok(());
        }
        if self.is("}") || self.t == T::End {
            return Ok(());
        }
        bad(format!("{} does not belong here", self.now()))
    }

    /// What an if, a while or a for does: a statement, or nothing for a lone ;
    fn body(&mut self) -> B<Box<S>> {
        self.lines()?;
        self.deeper()?;
        let s = if self.take(";")? { S::Nothing } else { self.stmt()? };
        self.deep -= 1;
        Ok(Box::new(s))
    }

    fn stmt(&mut self) -> B<S> {
        if self.is("{") {
            return self.block();
        }
        let T::Key(k) = self.t else {
            let s = self.simple()?;
            self.end()?;
            return Ok(s);
        };
        let s = match k {
            "if" => {
                self.go()?;
                self.need("(")?;
                let c = self.expr()?;
                self.need(")")?;
                let yes = self.body()?;
                // an else may stand after a ; and lines: if there is none, they end the if
                let (at, line, t) = (self.w.at, self.w.line, self.t.clone());
                self.ends()?;
                if self.key("else") {
                    self.go()?;
                    return Ok(S::If(c, yes, Some(self.body()?)));
                }
                (self.w.at, self.w.line, self.t) = (at, line, t);
                return Ok(S::If(c, yes, None));
            }
            "while" => {
                self.go()?;
                self.need("(")?;
                let c = self.expr()?;
                self.need(")")?;
                self.loops += 1;
                let s = self.body()?;
                self.loops -= 1;
                return Ok(S::While(c, s));
            }
            "do" => {
                self.go()?;
                self.loops += 1;
                let s = self.body()?;
                self.loops -= 1;
                self.ends()?;
                if !self.key("while") {
                    return bad("do needs its while");
                }
                self.go()?;
                self.need("(")?;
                let c = self.expr()?;
                self.need(")")?;
                S::Do(s, c)
            }
            "for" => return self.each(),
            "break" | "continue" => {
                self.go()?;
                if self.loops == 0 {
                    return bad(format!("{k} stands in no loop"));
                }
                if k == "break" {
                    S::Break
                } else {
                    S::Continue
                }
            }
            "next" | "nextfile" => {
                self.go()?;
                if k == "next" {
                    S::Next
                } else {
                    S::NextFile
                }
            }
            "exit" | "return" => {
                self.go()?;
                if k == "return" && self.here.is_none() {
                    return bad("return stands in no function");
                }
                let e = if self.t == T::Line || self.t == T::End || self.is(";") || self.is("}") { None } else { Some(self.expr()?) };
                if k == "exit" {
                    S::Exit(e)
                } else {
                    S::Return(e)
                }
            }
            "switch" | "case" | "default" | "BEGIN" | "END" | "function" | "else" | "in" => return bad(format!("{k} does not belong here")),
            _ => self.simple()?,
        };
        self.end()?;
        Ok(s)
    }

    fn each(&mut self) -> B<S> {
        self.go()?;
        self.need("(")?;
        // for (k in a), looked at ahead
        let (at, line, t) = (self.w.at, self.w.line, self.t.clone());
        if let T::Name(k, false) = &t {
            self.go()?;
            if self.key("in") {
                self.go()?;
                if let T::Name(a, _) = self.go()? {
                    if self.is(")") {
                        self.go()?;
                        let (k, a) = (self.name(k)?, self.array(&a)?);
                        self.loops += 1;
                        let s = self.body()?;
                        self.loops -= 1;
                        return Ok(S::Each(k, a, s));
                    }
                }
            }
            (self.w.at, self.w.line, self.t) = (at, line, t);
        }
        let first = if self.is(";") { None } else { Some(Box::new(self.simple()?)) };
        self.need(";")?;
        self.lines()?;
        let c = if self.is(";") { None } else { Some(self.expr()?) };
        self.need(";")?;
        self.lines()?;
        let step = if self.is(")") { None } else { Some(Box::new(self.simple()?)) };
        self.need(")")?;
        self.loops += 1;
        let s = self.body()?;
        self.loops -= 1;
        Ok(S::For(first, c, step, s))
    }

    fn simple(&mut self) -> B<S> {
        if self.key("delete") {
            self.go()?;
            let T::Name(a, _) = self.go()? else { return bad("delete needs an array") };
            let a = self.array(&a)?;
            let i = if self.take("[")? {
                let i = self.list("]")?;
                self.need("]")?;
                Some(i)
            } else {
                None
            };
            return Ok(S::Delete(a, i));
        }
        let f = self.key("printf");
        if f || self.key("print") {
            self.go()?;
            let was = std::mem::replace(&mut self.no_more, true);
            let mut v = Vec::new();
            if !(self.t == T::Line || self.t == T::End || [";", "}", ">", ">>", "|"].iter().any(|o| self.is(o))) {
                v.push(self.expr()?);
                while self.take(",")? {
                    self.lines()?;
                    v.push(self.expr()?);
                }
            }
            if let [N::List(l)] = &mut v[..] {
                v = std::mem::take(l);
            }
            let mut to = "";
            for o in [">>", ">", "|"] {
                if self.is(o) {
                    to = o;
                }
            }
            let mut file = None;
            if !to.is_empty() {
                self.go()?;
                file = Some(self.join()?);
            }
            self.no_more = was;
            if f && v.is_empty() {
                return bad("printf needs its form");
            }
            return Ok(if f { S::Printf(v, to, file) } else { S::Print(v, to, file) });
        }
        Ok(S::Expr(self.expr()?))
    }

    fn list(&mut self, end: &str) -> B<Vec<N>> {
        let was = std::mem::replace(&mut self.no_more, false);
        let mut v = Vec::new();
        self.lines()?;
        while !self.is(end) {
            v.push(self.expr()?);
            self.lines()?;
            if !self.take(",")? {
                break;
            }
            self.lines()?;
            if self.is(end) {
                return bad("something is missing after ,");
            }
        }
        self.no_more = was;
        Ok(v)
    }

    fn name(&mut self, n: &str) -> B<N> {
        if let Some(i) = self.params.iter().position(|p| p == n) {
            return Ok(N::Local(i));
        }
        if self.funcs.iter().any(|f| f.made && f.name == n) {
            return bad(format!("{n} is a function"));
        }
        let k = self.names.len();
        let i = *self.names.entry(n.to_string()).or_insert(k);
        if i == k {
            self.global_arrays.push(false);
        }
        Ok(N::Global(i))
    }

    fn array(&mut self, n: &str) -> B<N> {
        let v = self.name(n)?;
        self.mark(self.here, &v);
        Ok(v)
    }

    /// `v` of that function is an array; whether that is new.
    fn mark(&mut self, f: Option<usize>, v: &N) -> bool {
        let a = match (v, f) {
            (N::Global(i), _) => &mut self.global_arrays[*i],
            (N::Local(i), Some(f)) => &mut self.funcs[f].arrays[*i],
            _ => return false,
        };
        !std::mem::replace(a, true)
    }

    fn marked(&self, f: Option<usize>, v: &N) -> bool {
        match (v, f) {
            (N::Global(i), _) => self.global_arrays[*i],
            (N::Local(i), Some(f)) => self.funcs[f].arrays[*i],
            _ => false,
        }
    }

    /// An array given to a function makes its parameter one, and the other way.
    fn spread(&mut self) -> B<()> {
        let calls = std::mem::take(&mut self.calls);
        for (_, f, a) in &calls {
            let f = &self.funcs[*f];
            if a.len() > f.params.len() {
                return bad(format!("{} takes {} here", f.name, f.params.len()));
            }
        }
        loop {
            let mut new = false;
            for (from, to, a) in &calls {
                for (j, v) in a.iter().enumerate() {
                    let Some(v) = v else { continue };
                    let p = N::Local(j);
                    match (self.marked(*from, v), self.marked(Some(*to), &p)) {
                        (true, false) => new |= self.mark(Some(*to), &p),
                        (false, true) => new |= self.mark(*from, v),
                        _ => {}
                    }
                }
            }
            if !new {
                return Ok(());
            }
        }
    }

    // ---- what is worked out, from the loosest

    fn expr(&mut self) -> B<N> {
        self.deeper()?;
        let c = self.or()?;
        let r = if self.take("?")? {
            self.lines()?;
            let x = self.expr()?;
            self.lines()?;
            self.need(":")?;
            self.lines()?;
            N::If(b(c), b(x), b(self.expr()?))
        } else {
            c
        };
        self.deep -= 1;
        Ok(r)
    }

    fn or(&mut self) -> B<N> {
        let mut a = self.and()?;
        while self.take("||")? {
            self.lines()?;
            a = N::Or(b(a), b(self.and()?));
        }
        Ok(a)
    }

    fn and(&mut self) -> B<N> {
        let mut a = self.within()?;
        while self.take("&&")? {
            self.lines()?;
            a = N::And(b(a), b(self.within()?));
        }
        Ok(a)
    }

    fn within(&mut self) -> B<N> {
        let mut a = self.matching()?;
        while self.key("in") {
            self.go()?;
            let T::Name(n, _) = self.go()? else { return bad("in needs an array") };
            let arr = self.array(&n)?;
            let i = match a {
                N::List(l) => l,
                a => vec![a],
            };
            a = N::In(i, b(arr));
        }
        Ok(a)
    }

    fn matching(&mut self) -> B<N> {
        let mut a = self.compare()?;
        loop {
            let yes = self.is("~");
            if !yes && !self.is("!~") {
                return Ok(a);
            }
            self.go()?;
            a = N::Match(yes, b(a), b(self.compare()?));
        }
    }

    fn compare(&mut self) -> B<N> {
        let mut a = self.join()?;
        loop {
            if self.is("|") {
                let (at, line) = (self.w.at, self.w.line);
                self.go()?;
                if !self.key("getline") {
                    (self.w.at, self.w.line, self.t) = (at, line, T::Op("|"));
                    return Ok(a);
                }
                self.go()?;
                let to = self.target()?;
                a = N::Getline(to, b'|', Some(b(a)));
                continue;
            }
            let T::Op(o) = self.t else { return Ok(a) };
            if !matches!(o, "<" | "<=" | "==" | "!=" | ">" | ">=") || o == ">" && self.no_more {
                return Ok(a);
            }
            self.go()?;
            a = N::Compare(o, b(a), b(self.join()?));
        }
    }

    fn join(&mut self) -> B<N> {
        let a = self.sum()?;
        let mut v = vec![a];
        loop {
            let more = match &self.t {
                T::Num(_) | T::Str(_) | T::Name(..) | T::Built(_) => true,
                T::Op(o) => matches!(*o, "$" | "(" | "++" | "--" | "!"),
                _ => false,
            };
            if !more {
                break;
            }
            v.push(self.sum()?);
        }
        Ok(if v.len() == 1 { v.remove(0) } else { N::Join(v) })
    }

    fn sum(&mut self) -> B<N> {
        let mut a = self.product()?;
        loop {
            let o = if self.is("+") {
                b'+'
            } else if self.is("-") {
                b'-'
            } else {
                return Ok(a);
            };
            self.go()?;
            a = N::Two(o, b(a), b(self.product()?));
        }
    }

    fn product(&mut self) -> B<N> {
        let mut a = self.unary()?;
        loop {
            let T::Op(o @ ("*" | "/" | "%")) = self.t else { return Ok(a) };
            self.go()?;
            a = N::Two(o.as_bytes()[0], b(a), b(self.unary()?));
        }
    }

    fn unary(&mut self) -> B<N> {
        for (o, f) in [("!", N::Not as fn(Box<N>) -> N), ("-", N::Minus), ("+", N::Plus)] {
            if self.take(o)? {
                self.deeper()?;
                let r = f(b(self.unary()?));
                self.deep -= 1;
                return Ok(r);
            }
        }
        self.power()
    }

    fn power(&mut self) -> B<N> {
        let a = self.stepped(true)?;
        if self.take("^")? {
            self.deeper()?;
            // to the right, and -2 may stand there
            let e = if self.is("-") || self.is("+") || self.is("!") { self.unary()? } else { self.power()? };
            self.deep -= 1;
            return Ok(N::Two(b'^', b(a), b(e)));
        }
        Ok(a)
    }

    /// `x`, `x++`, `++x`, and with `set` also `x = ...`.
    fn stepped(&mut self, set: bool) -> B<N> {
        for (o, by) in [("++", 1.0), ("--", -1.0)] {
            if self.take(o)? {
                let n = self.stepped(false)?;
                if !left(&n) {
                    return bad(format!("{o} needs a variable"));
                }
                return Ok(N::Step(true, by, b(n)));
            }
        }
        let n = self.one()?;
        if !left(&n) {
            return Ok(n);
        }
        for (o, by) in [("++", 1.0), ("--", -1.0)] {
            if self.take(o)? {
                return Ok(N::Step(false, by, b(n)));
            }
        }
        if set {
            let T::Op(o) = self.t else { return Ok(n) };
            if matches!(o, "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "^=") {
                self.go()?;
                self.lines()?;
                let v = b(self.expr()?);
                return Ok(if o == "=" { N::Set(b(n), v) } else { N::Change(o.as_bytes()[0], b(n), v) });
            }
        }
        Ok(n)
    }

    /// Where getline puts the line, if it says.
    fn target(&mut self) -> B<Option<Box<N>>> {
        let name = matches!(&self.t, T::Name(_, false));
        if !name && !self.is("$") {
            return Ok(None);
        }
        Ok(Some(b(self.one()?)))
    }

    fn one(&mut self) -> B<N> {
        if self.is("/") || self.is("/=") {
            // a pattern: read on from right after its /, before any word is made of it
            let mut s = if self.is("/=") { b"=".to_vec() } else { Vec::new() };
            s.extend(self.w.regex()?);
            self.go()?;
            self.regexes.push(s);
            return Ok(N::Re(self.regexes.len() - 1));
        }
        match self.go()? {
            T::Num(n) => Ok(N::Num(n)),
            T::Str(s) => Ok(N::Str(Rc::new(s))),
            T::Op("$") => {
                self.deeper()?;
                let n = if self.is("-") || self.is("+") || self.is("!") { self.unary()? } else { self.dollar()? };
                self.deep -= 1;
                Ok(N::Field(b(n)))
            }
            T::Op("(") => {
                let mut l = self.list(")")?;
                self.need(")")?;
                match l.len() {
                    0 => bad("( ) with nothing in it"),
                    // (x) is x worked out, no variable to be given a value; but $(x)++ and the like need none of it
                    1 => Ok(match l.remove(0) {
                        n if left(&n) => N::List(vec![n]),
                        n => n,
                    }),
                    _ => Ok(N::List(l)),
                }
            }
            T::Key("getline") => {
                let to = self.target()?;
                if self.take("<")? {
                    let f = self.stepped(false)?;
                    return Ok(N::Getline(to, b'<', Some(b(f))));
                }
                Ok(N::Getline(to, 0, None))
            }
            T::Built(k) => {
                if k == "length" && !self.is("(") {
                    return Ok(N::Built(k, Vec::new()));
                }
                self.need("(")?;
                let a = self.list(")")?;
                self.need(")")?;
                self.check(k, a)
            }
            T::Name(n, true) => {
                self.go()?;
                let a = self.list(")")?;
                self.need(")")?;
                let f = self.func(&n);
                let bare = |n: &N| matches!(n, N::Global(_) | N::Local(_)).then(|| n.clone());
                self.calls.push((self.here, f, a.iter().map(bare).collect()));
                Ok(N::Call(f, a))
            }
            T::Name(n, false) => {
                if self.take("[")? {
                    let i = self.list("]")?;
                    self.need("]")?;
                    if i.is_empty() {
                        return bad("[ ] with nothing in it");
                    }
                    let a = self.array(&n)?;
                    return Ok(N::Item(b(a), i));
                }
                self.name(&n)
            }
            t => {
                self.t = t;
                bad(format!("something is missing before {}", self.now()))
            }
        }
    }

    /// What $ takes: $i++ is ($i)++, $++i is $(++i).
    fn dollar(&mut self) -> B<N> {
        if self.is("++") || self.is("--") {
            return self.stepped(false);
        }
        self.one()
    }

    fn check(&mut self, k: &'static str, mut a: Vec<N>) -> B<N> {
        let (least, most) = match k {
            "length" | "srand" | "fflush" => (0, 1),
            "rand" | "systime" => (0, 0),
            "substr" => (2, 3),
            "split" => (2, 3),
            "sub" | "gsub" => (2, 3),
            "index" | "match" | "atan2" | "lshift" | "rshift" => (2, 2),
            "and" | "or" | "xor" => (2, 20),
            "sprintf" => (1, usize::MAX),
            "strftime" => (0, 3),
            _ => (1, 1),
        };
        if a.len() < least || a.len() > most {
            return bad(format!("{k} takes {least}{} here", if most == least { String::new() } else { " or more".into() }));
        }
        if k == "split" {
            if !matches!(a[1], N::Global(_) | N::Local(_)) {
                return bad("split needs an array");
            }
            let v = a[1].clone();
            self.mark(self.here, &v);
        }
        if let ("sub" | "gsub", Some(t)) = (k, a.get_mut(2)) {
            if let N::List(l) = t {
                if l.len() == 1 {
                    *t = l.remove(0);
                }
            }
        }
        Ok(N::Built(k, a))
    }
}

fn left(n: &N) -> bool {
    matches!(n, N::Global(_) | N::Local(_) | N::Field(_) | N::Item(..))
}

// ---- running it

type Re = Rc<RefCell<Regex>>;

enum Stop {
    Break,
    Continue,
    Next,
    NextFile,
    Exit,
    Return(V),
    Wrong(String),
}

impl From<String> for Stop {
    fn from(s: String) -> Stop {
        Stop::Wrong(s)
    }
}

type Run<T> = Result<T, Stop>;

fn wrong<T>(s: impl Into<String>) -> Run<T> {
    Err(Stop::Wrong(s.into()))
}

/// How a line is cut into fields, or the input into lines.
#[derive(Clone)]
enum Cut {
    Blanks,
    Byte(u8),
    /// Each character by itself; for lines, by empty ones.
    Empty,
    By(Re),
}

struct Source {
    from: std::fs::File,
    held: Vec<u8>,
    at: usize,
    ended: bool,
    child: Option<Child>,
}

impl Source {
    fn new(from: std::fs::File, child: Option<Child>) -> Source {
        Source { from, held: Vec::new(), at: 0, ended: false, child }
    }

    fn more(&mut self) -> std::io::Result<()> {
        self.held.drain(..self.at);
        self.at = 0;
        let n = self.held.len();
        // as much again: looked through again and again it stays cheap
        self.held.resize(n + n.clamp(64 * 1024, 16 << 20), 0);
        let r = piece(&mut self.from, &mut self.held[n..]);
        self.held.truncate(n + *r.as_ref().unwrap_or(&0));
        self.ended = r? == 0;
        Ok(())
    }

    fn line(&mut self, cut: &Cut) -> Said<Option<Vec<u8>>> {
        let mut seen = 0;
        loop {
            if matches!(cut, Cut::Empty) && seen == 0 {
                self.at += self.held[self.at..].iter().take_while(|&&c| c == b'\n').count();
            }
            let h = &self.held[self.at..];
            let found = match cut {
                Cut::Byte(c) => h[seen..].iter().position(|x| x == c).map(|i| (seen + i, seen + i + 1)),
                Cut::Empty if !h.is_empty() => crate::regex::find(&h[seen..], b"\n\n").map(|i| (seen + i, seen + i + 2)),
                Cut::By(r) if !h.is_empty() => r.borrow_mut().find(h, 0, true)?.and_then(|m| m[0]).filter(|m| m.1 > m.0 && (m.1 < h.len() || self.ended)),
                _ => None,
            };
            if let Some((a, b)) = found {
                let l = h[..a].to_vec();
                self.at += b;
                return Ok(Some(l));
            }
            if self.ended {
                if h.is_empty() {
                    return Ok(None);
                }
                let l = if matches!(cut, Cut::Empty) { h.strip_suffix(b"\n").unwrap_or(h) } else { h }.to_vec();
                self.at = self.held.len();
                return Ok(Some(l));
            }
            // a \n at the end may be half of an empty line
            seen = if matches!(cut, Cut::Empty) { h.len().saturating_sub(1) } else { h.len() };
            self.more().map_err(|e| why(&e))?;
        }
    }
}

struct Sink {
    out: Out,
    child: Option<Child>,
    /// Seen by a person, or by whoever reads the same place: nothing is held back.
    at_once: bool,
}

struct Awk {
    funcs: &'static [Func],
    names: HashMap<String, usize>,
    vars: Vec<Slot>,
    stack: Vec<Slot>,
    base: usize,
    calls: usize,
    literal: Vec<Re>,
    made: HashMap<Bytes, Re>,

    whole: V,
    /// $0 is as its fields are; else it is put together when asked for.
    is_whole: bool,
    fields: Vec<V>,
    is_cut: bool,
    cut: Cut,
    /// The FS that held when the line was read.
    cut_now: Cut,
    lines: Cut,
    para: bool,

    input: Option<Source>,
    arg: usize,
    any_file: bool,

    out: Out,
    tty: bool,
    sinks: HashMap<Bytes, Sink>,
    sources: HashMap<(bool, Bytes), Source>,
    seed: f64,
    random: u64,
    code: i32,
    clock: Option<Clock>,
}

use crate::time::{self, Civil, Clock};

fn text(b: &[u8]) -> V {
    V::Str(Rc::new(b.to_vec()))
}

fn truth(v: &V) -> bool {
    match v {
        V::None => false,
        V::Num(n) | V::Both(_, n) => *n != 0.0,
        V::Str(s) => !s.is_empty(),
    }
}

fn num(v: &V) -> f64 {
    match v {
        V::None => 0.0,
        V::Num(n) | V::Both(_, n) => *n,
        V::Str(s) => to_number(s),
    }
}

fn yes(b: bool) -> V {
    V::Num(f64::from(u8::from(b)))
}

/// The bytes the first `n` characters of it take.
fn chars_long(s: &[u8], n: usize) -> usize {
    if s.is_ascii() {
        return n.min(s.len());
    }
    let mut i = 0;
    for _ in 0..n {
        if i >= s.len() {
            break;
        }
        i += next(&s[i..]).1;
    }
    i
}

fn count(s: &[u8]) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        decode(s).len()
    }
}

/// A pattern as awk writes it, for the engine: `\033`, `[\]\t]` and the like made plain.
fn as_pattern(s: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'\\' && i + 1 < s.len() {
            let c = s[i + 1];
            let octal = s[i + 1..].iter().take(3).take_while(|c| (b'0'..=b'7').contains(c)).count();
            if octal > 1 || c == b'0' || c == b'a' || c == b'x' {
                if let Some((c, n)) = escape(&s[i + 1..]) {
                    if c.is_ascii_punctuation() {
                        v.push(b'\\');
                    }
                    v.push(c);
                    i += 1 + n;
                    continue;
                }
            }
            v.push(b'\\');
            v.push(if c == b'y' { b'b' } else { c });
            i += 2;
            continue;
        }
        if s[i] != b'[' {
            v.push(s[i]);
            i += 1;
            continue;
        }
        // in [ ] awk's \ works; for the engine it is itself there
        let from = i;
        i += 1;
        let not = s.get(i) == Some(&b'^');
        i += usize::from(not);
        let (mut body, mut close, mut dash, mut caret) = (Vec::new(), false, false, false);
        let mut first = true;
        let mut done = false;
        while i < s.len() {
            let c = s[i];
            if c == b']' && !first {
                i += 1;
                done = true;
                break;
            }
            first = false;
            if c == b']' {
                close = true;
                i += 1;
            } else if c == b'[' && matches!(s.get(i + 1), Some(b':' | b'.' | b'=')) {
                let e = crate::regex::find(&s[i + 2..], &[s[i + 1], b']']).map_or(s.len(), |e| i + 2 + e + 2);
                body.extend_from_slice(&s[i..e]);
                i = e;
            } else if c == b'\\' && i + 1 < s.len() {
                let (c, n) = escape(&s[i + 1..]).unwrap_or((s[i + 1], 1));
                i += 1 + n;
                match c {
                    b']' => close = true,
                    b'-' => dash = true,
                    b'^' => caret = true,
                    c => body.push(c),
                }
            } else {
                body.push(c);
                i += 1;
            }
        }
        if !done {
            v.extend_from_slice(&s[from..]);
            break;
        }
        if caret && !not && !close && !dash && body.is_empty() {
            v.extend_from_slice(b"\\^");
            continue;
        }
        v.push(b'[');
        if not {
            v.push(b'^');
        }
        if close {
            v.push(b']');
        }
        v.extend(body);
        if caret {
            v.push(b'^');
        }
        if dash {
            v.push(b'-');
        }
        v.push(b']');
    }
    v
}

impl Awk {
    fn regex(&mut self, s: &Bytes) -> Said<Re> {
        if let Some(r) = self.made.get(s) {
            return Ok(r.clone());
        }
        let r = make(s)?;
        if self.made.len() > 500 {
            self.made.clear();
        }
        self.made.insert(s.clone(), r.clone());
        Ok(r)
    }

    fn cut_of(&mut self, s: &Bytes) -> Said<Cut> {
        Ok(match &s[..] {
            b" " => Cut::Blanks,
            b"" => Cut::Empty,
            [c] => Cut::Byte(*c),
            _ => Cut::By(self.regex(s)?),
        })
    }

    fn parts(&mut self, s: &Bytes, cut: &Cut, para: bool) -> Said<Vec<V>> {
        let mut v = Vec::new();
        if s.is_empty() {
            return Ok(v);
        }
        let part = |a: &[u8]| outside(Rc::new(a.to_vec()));
        match cut {
            Cut::Blanks => v.extend(s.split(|c| matches!(c, b' ' | b'\t' | b'\n')).filter(|p| !p.is_empty()).map(part)),
            Cut::Byte(c) => v.extend(s.split(|x| x == c || para && *x == b'\n').map(part)),
            Cut::Empty => {
                let mut i = 0;
                while i < s.len() {
                    let n = next(&s[i..]).1;
                    v.push(part(&s[i..i + n]));
                    i += n;
                }
            }
            Cut::By(r) => {
                let pieces: Vec<&[u8]> = if para { s.split(|c| *c == b'\n').collect() } else { vec![s] };
                let mut r = r.borrow_mut();
                for p in pieces {
                    let (mut from, mut at) = (0, 0);
                    while let Some((a, b)) = r.find(p, at, true)?.and_then(|m| m[0]) {
                        if a == b {
                            // nothing cuts nothing
                            if a >= p.len() {
                                break;
                            }
                            at = a + next(&p[a..]).1;
                            continue;
                        }
                        v.push(part(&p[from..a]));
                        (from, at) = (b, b);
                    }
                    v.push(part(&p[from..]));
                }
            }
        }
        if v.len() > FIELDS {
            return bad("too many fields");
        }
        Ok(v)
    }

    // ---- $0 and its fields

    fn set_line(&mut self, l: V) {
        self.whole = l;
        self.is_whole = true;
        self.is_cut = false;
        self.cut_now = self.cut.clone();
    }

    fn need_cut(&mut self) -> Said<()> {
        if !self.is_cut {
            self.is_cut = true;
            let (V::Str(s) | V::Both(s, _)) = self.whole.clone() else {
                self.fields.clear();
                self.vars[NF] = Slot::V(V::Num(0.0));
                return Ok(());
            };
            let cut = self.cut_now.clone();
            self.fields = self.parts(&s, &cut, self.para)?;
            self.vars[NF] = Slot::V(V::Num(self.fields.len() as f64));
        }
        Ok(())
    }

    fn line(&mut self) -> Said<V> {
        if !self.is_whole {
            let sep = self.special(OFS)?;
            let mut v = Vec::new();
            for i in 0..self.fields.len() {
                if i > 0 {
                    v.extend_from_slice(&sep);
                }
                let f = self.fields[i].clone();
                v.extend_from_slice(&self.text(&f)?);
            }
            self.whole = outside(Rc::new(v));
            self.is_whole = true;
        }
        Ok(self.whole.clone())
    }

    fn field(&mut self, n: f64) -> Said<V> {
        if n < 0.0 || n.is_nan() {
            return bad(format!("${n}: fields are counted from 0"));
        }
        if n < 1.0 {
            return self.line();
        }
        self.need_cut()?;
        Ok(self.fields.get(n as usize - 1).cloned().unwrap_or(V::None))
    }

    fn set_field(&mut self, n: f64, v: V) -> Said<()> {
        if n < 0.0 || n.is_nan() || n > FIELDS as f64 {
            return bad(format!("${n}: there is no such field"));
        }
        if n < 1.0 {
            let s = self.text(&v)?;
            self.set_line(outside(s));
            return Ok(());
        }
        self.need_cut()?;
        let n = n as usize;
        if n > self.fields.len() {
            self.fields.resize(n, V::None);
            self.vars[NF] = Slot::V(V::Num(n as f64));
        }
        self.fields[n - 1] = v;
        self.is_whole = false;
        Ok(())
    }

    fn special(&mut self, i: usize) -> Said<Bytes> {
        match &self.vars[i] {
            Slot::V(V::Str(s) | V::Both(s, _)) => Ok(s.clone()),
            Slot::V(v) => {
                let v = v.clone();
                self.text(&v)
            }
            Slot::A(_) => bad(format!("{} is not an array", SPECIAL[i])),
        }
    }

    fn set_var(&mut self, i: usize, v: V) -> Said<()> {
        if i > RS {
            self.vars[i] = Slot::V(v);
            return Ok(());
        }
        match i {
            NF => {
                self.need_cut()?;
                let n = num(&v);
                if n < 0.0 || n.is_nan() || n > FIELDS as f64 {
                    return bad(format!("NF cannot be {n}"));
                }
                self.fields.resize(n as usize, V::None);
                self.is_whole = false;
                self.vars[NF] = Slot::V(V::Num(n.trunc()));
            }
            FS => {
                let s = self.text(&v)?;
                self.cut = self.cut_of(&s)?;
                self.vars[FS] = Slot::V(v);
            }
            RS => {
                let s = self.text(&v)?;
                self.para = s.is_empty();
                self.lines = if s.len() == 1 { Cut::Byte(s[0]) } else { self.cut_of(&s)? };
                self.vars[RS] = Slot::V(v);
            }
            _ => self.vars[i] = Slot::V(v),
        }
        Ok(())
    }

    // ---- numbers and texts

    fn written(&mut self, n: f64, form: usize) -> Said<Bytes> {
        if n == n.trunc() && n.abs() < 9.2e18 {
            return Ok(Rc::new((n as i64).to_string().into_bytes()));
        }
        if n.is_nan() || n.is_infinite() {
            return Ok(Rc::new(if n.is_nan() { "nan" } else if n > 0.0 { "inf" } else { "-inf" }.as_bytes().to_vec()));
        }
        let f = match &self.vars[form] {
            Slot::V(V::Str(s)) if s[..] == b"%.6g"[..] => {
                let s = number(n.abs(), b'g', Some(6), false);
                return Ok(Rc::new(if n < 0.0 { format!("-{s}") } else { s }.into_bytes()));
            }
            Slot::V(V::Str(s) | V::Both(s, _)) => s.clone(),
            _ => return Ok(Rc::new(n.to_string().into_bytes())),
        };
        Ok(Rc::new(self.formed(&f, &[V::Num(n)])?))
    }

    fn text(&mut self, v: &V) -> Said<Bytes> {
        match v {
            V::None => Ok(Rc::new(Vec::new())),
            V::Num(n) => self.written(*n, CONVFMT),
            V::Str(s) | V::Both(s, _) => Ok(s.clone()),
        }
    }

    fn formed(&mut self, f: &[u8], a: &[V]) -> Said<Vec<u8>> {
        let mut v = Vec::with_capacity(f.len() + 16);
        let mut a = a.iter();
        let mut i = 0;
        while i < f.len() {
            if f[i] != b'%' {
                v.push(f[i]);
                i += 1;
                continue;
            }
            let from = i;
            i += 1;
            if f.get(i) == Some(&b'%') {
                v.push(b'%');
                i += 1;
                continue;
            }
            let mut s = Form::default();
            while let Some(c) = f.get(i) {
                match c {
                    b'-' => s.left = true,
                    b'+' => s.plus = true,
                    b' ' => s.space = true,
                    b'#' => s.alt = true,
                    b'0' => s.zero = true,
                    _ => break,
                }
                i += 1;
            }
            for precision in [false, true] {
                if precision {
                    if f.get(i) != Some(&b'.') {
                        break;
                    }
                    i += 1;
                }
                let mut n = 0i64;
                if f.get(i) == Some(&b'*') {
                    i += 1;
                    n = (a.next().map_or(0.0, num) as i64).clamp(-1_000_000, 1_000_000);
                }
                while let Some(d) = f.get(i).filter(|c| c.is_ascii_digit()) {
                    n = (n * 10 + i64::from(d - b'0')).min(1_000_000);
                    i += 1;
                }
                if precision {
                    s.precision = usize::try_from(n).ok();
                } else {
                    s.left |= n < 0;
                    s.width = n.unsigned_abs() as usize;
                }
            }
            while f.get(i).is_some_and(|c| b"hlLqjzt".contains(c)) {
                i += 1;
            }
            let Some(&k) = f.get(i) else {
                v.extend_from_slice(&f[from..]);
                break;
            };
            i += 1;
            match k {
                b'c' => {
                    let x = a.next().cloned().unwrap_or(V::None);
                    let c = match &x {
                        V::Num(n) | V::Both(_, n) => match *n as i64 {
                            n @ 0..=255 => vec![n as u8],
                            n => u32::try_from(n).ok().and_then(char::from_u32).map(|c| c.to_string().into_bytes()).unwrap_or_default(),
                        },
                        x => {
                            let s = self.text(x)?;
                            s[..chars_long(&s, 1)].to_vec()
                        }
                    };
                    v.extend(padded(&s, &c));
                }
                b's' => {
                    let x = a.next().cloned().unwrap_or(V::None);
                    let x = self.text(&x)?;
                    let n = s.precision.map_or(x.len(), |p| chars_long(&x, p));
                    v.extend(padded(&s, &x[..n]));
                }
                b'd' | b'i' | b'o' | b'x' | b'X' | b'u' | b'e' | b'E' | b'f' | b'F' | b'g' | b'G' => {
                    let n = a.next().map_or(0.0, num);
                    if !n.is_finite() {
                        s.zero = false;
                        let t = if n.is_nan() { "nan" } else { "inf" };
                        v.extend(s.pad(s.sign(n < 0.0), t.as_bytes(), false));
                    } else if matches!(k, b'd' | b'i') {
                        v.extend(s.int(b'd', n as i128));
                    } else if matches!(k, b'o' | b'x' | b'X' | b'u') {
                        // below 0: as 64 bits hold it
                        let n = n as i128;
                        v.extend(s.int(k, if n < 0 { i128::from(n as i64 as u64) } else { n }));
                    } else {
                        v.extend(s.float(k, n));
                    }
                }
                _ => v.extend_from_slice(&f[from..i]),
            }
        }
        Ok(v)
    }

    // ---- what is worked out

    fn slot(&mut self, n: &N) -> &mut Slot {
        match n {
            N::Local(i) => {
                let b = self.base;
                &mut self.stack[b + i]
            }
            N::Global(i) => &mut self.vars[*i],
            _ => &mut self.vars[ENVIRON],
        }
    }

    fn arr(&mut self, n: &N) -> Run<Arr> {
        match self.slot(n) {
            Slot::A(a) => Ok(a.clone()),
            Slot::V(_) => wrong("one name is used for an array and for a value"),
        }
    }

    fn index(&mut self, i: &'static [N]) -> Run<Bytes> {
        if let [n] = i {
            let v = self.val(n)?;
            return Ok(self.text(&v)?);
        }
        let mut v = Vec::new();
        for (k, n) in i.iter().enumerate() {
            if k > 0 {
                v.extend_from_slice(&self.special(SUBSEP)?);
            }
            let x = self.val(n)?;
            v.extend_from_slice(&self.text(&x)?);
        }
        Ok(Rc::new(v))
    }

    fn set(&mut self, to: &'static N, v: V) -> Run<()> {
        match to {
            N::Global(i) => {
                if matches!(self.vars[*i], Slot::A(_)) {
                    return wrong("an array cannot be given a value");
                }
                self.set_var(*i, v)?;
            }
            N::Local(i) => {
                let s = self.base + i;
                if matches!(self.stack[s], Slot::A(_)) {
                    return wrong("an array cannot be given a value");
                }
                self.stack[s] = Slot::V(v);
            }
            N::Field(n) => {
                let n = num(&self.val(n)?);
                self.set_field(n, v)?;
            }
            N::Item(a, i) => {
                let i = self.index(i)?;
                self.arr(a)?.borrow_mut().set(i, v);
            }
            _ => return wrong("a value was given to what is no variable"),
        }
        Ok(())
    }

    fn string(&mut self, n: &'static N) -> Run<Bytes> {
        let v = self.val(n)?;
        Ok(self.text(&v)?)
    }

    fn pattern(&mut self, n: &'static N) -> Run<Re> {
        if let N::Re(i) = n {
            return Ok(self.literal[*i].clone());
        }
        let s = self.string(n)?;
        Ok(self.regex(&s)?)
    }

    fn val(&mut self, n: &'static N) -> Run<V> {
        Ok(match n {
            N::Num(n) => V::Num(*n),
            N::Str(s) => V::Str(s.clone()),
            N::Re(i) => {
                let l = self.line()?;
                let s = self.text(&l)?;
                let r = self.literal[*i].clone();
                let y = r.borrow_mut().is_match(&s)?;
                yes(y)
            }
            N::Global(_) | N::Local(_) => {
                if matches!(n, N::Global(NF)) {
                    self.need_cut()?;
                }
                match self.slot(n) {
                    Slot::V(v) => v.clone(),
                    Slot::A(_) => return wrong("an array is used as a value"),
                }
            }
            N::Field(n) => {
                let n = num(&self.val(n)?);
                self.field(n)?
            }
            N::Item(a, i) => {
                let i = self.index(i)?;
                let a = self.arr(a)?;
                let v = a.borrow_mut().get(i);
                v
            }
            N::Set(to, v) => {
                let v = self.val(v)?;
                self.set(to, v.clone())?;
                v
            }
            N::Change(o, to, by) => {
                let by = num(&self.val(by)?);
                let v = V::Num(work(*o, num(&self.val(to)?), by)?);
                self.set(to, v.clone())?;
                v
            }
            N::Step(first, by, to) => {
                let was = num(&self.val(to)?);
                self.set(to, V::Num(was + by))?;
                V::Num(if *first { was + by } else { was })
            }
            N::Two(o, a, b) => {
                let a = num(&self.val(a)?);
                V::Num(work(*o, a, num(&self.val(b)?))?)
            }
            N::Compare(o, a, b) => {
                let (a, b) = (self.val(a)?, self.val(b)?);
                let order = if matches!(a, V::Str(_)) || matches!(b, V::Str(_)) { Some(self.text(&a)?.cmp(&self.text(&b)?)) } else { num(&a).partial_cmp(&num(&b)) };
                yes(match *o {
                    "<" => order.is_some_and(|o| o.is_lt()),
                    "<=" => order.is_some_and(|o| o.is_le()),
                    ">" => order.is_some_and(|o| o.is_gt()),
                    ">=" => order.is_some_and(|o| o.is_ge()),
                    "==" => order.is_some_and(|o| o.is_eq()),
                    _ => order.is_none_or(|o| o.is_ne()),
                })
            }
            N::Join(l) => {
                let mut v = Vec::new();
                for n in l {
                    let x = self.val(n)?;
                    match &x {
                        V::Str(s) | V::Both(s, _) => v.extend_from_slice(s),
                        x => v.extend_from_slice(&self.text(x)?),
                    }
                }
                V::Str(Rc::new(v))
            }
            N::Match(is, a, r) => {
                let s = self.string(a)?;
                let r = self.pattern(r)?;
                let y = r.borrow_mut().is_match(&s)?;
                yes(y == *is)
            }
            N::And(a, b) => yes(truth(&self.val(a)?) && truth(&self.val(b)?)),
            N::Or(a, b) => yes(truth(&self.val(a)?) || truth(&self.val(b)?)),
            N::Not(a) => yes(!truth(&self.val(a)?)),
            N::Minus(a) => V::Num(-num(&self.val(a)?)),
            N::Plus(a) => V::Num(num(&self.val(a)?)),
            N::If(c, a, b) => {
                if truth(&self.val(c)?) {
                    self.val(a)?
                } else {
                    self.val(b)?
                }
            }
            N::In(i, a) => {
                let i = self.index(i)?;
                let a = self.arr(a)?;
                let y = a.borrow().of.contains_key(&i);
                yes(y)
            }
            N::List(l) => match &l[..] {
                [n] => self.val(n)?,
                _ => return wrong("( , ) stands only before in, or after print"),
            },
            N::Call(f, a) => self.call(*f, a)?,
            N::Built(k, a) => self.built(k, a)?,
            N::Getline(to, kind, from) => self.getline(to.as_deref(), *kind, from.as_deref())?,
        })
    }

    fn call(&mut self, f: usize, args: &'static [N]) -> Run<V> {
        let func = &self.funcs[f];
        if self.calls >= CALLS {
            return wrong(format!("{} calls itself too deep", func.name));
        }
        let mut new = Vec::with_capacity(func.params.len());
        for j in 0..func.params.len() {
            new.push(match args.get(j) {
                Some(n) if func.arrays[j] => Slot::A(self.arr(n)?),
                Some(n) => Slot::V(self.val(n)?),
                None if func.arrays[j] => Slot::A(Arr::default()),
                None => Slot::V(V::None),
            });
        }
        let was = self.base;
        self.base = self.stack.len();
        self.stack.extend(new);
        self.calls += 1;
        let r = self.run(&func.body);
        self.calls -= 1;
        self.stack.truncate(self.base);
        self.base = was;
        match r {
            Ok(()) => Ok(V::None),
            Err(Stop::Return(v)) => Ok(v),
            Err(e) => Err(e),
        }
    }

    fn built(&mut self, k: &'static str, a: &'static [N]) -> Run<V> {
        let n = |s: &mut Self, i: usize| -> Run<f64> { Ok(num(&s.val(&a[i])?)) };
        // whole numbers for and, or and the rest
        let whole = |s: &mut Self, i: usize| -> Run<u64> {
            let x = num(&s.val(&a[i])?);
            Ok(if x < 0.0 { x as i64 as u64 } else { x as u64 })
        };
        Ok(V::Num(match k {
            "length" => match a.first() {
                None => {
                    let l = self.line()?;
                    count(&self.text(&l)?) as f64
                }
                Some(v) => {
                    if matches!(v, N::Global(_) | N::Local(_)) {
                        if let Slot::A(a) = self.slot(v) {
                            return Ok(V::Num(a.borrow().of.len() as f64));
                        }
                    }
                    count(&self.string(v)?) as f64
                }
            },
            "substr" => {
                let s = self.string(&a[0])?;
                let from = even(n(self, 1)?);
                let to = if a.len() > 2 { from + even(n(self, 2)?) } else { f64::INFINITY };
                // from the first place on, up to but not with `to`; places before 1 count and are empty
                if from.is_nan() || to.is_nan() {
                    return Ok(text(b""));
                }
                let (x, y) = (from.max(1.0) - 1.0, to.max(1.0) - 1.0);
                if y <= x {
                    return Ok(text(b""));
                }
                let x = chars_long(&s, x.min(1e18) as usize);
                let y = if y > 1e18 { s.len() } else { x + chars_long(&s[x..], (y - (from.max(1.0) - 1.0)) as usize) };
                return Ok(text(&s[x..y]));
            }
            "index" => {
                let (s, t) = (self.string(&a[0])?, self.string(&a[1])?);
                if t.is_empty() {
                    0.0
                } else {
                    crate::regex::find(&s, &t).map_or(0.0, |i| count(&s[..i]) as f64 + 1.0)
                }
            }
            "split" => {
                let s = self.string(&a[0])?;
                let cut = match a.get(2) {
                    None => self.cut.clone(),
                    Some(N::Re(i)) => Cut::By(self.literal[*i].clone()),
                    Some(f) => {
                        let f = self.string(f)?;
                        self.cut_of(&f)?
                    }
                };
                let p = self.parts(&s, &cut, self.para && a.len() < 3)?;
                let arr = self.arr(&a[1])?;
                let mut arr = arr.borrow_mut();
                arr.of.clear();
                let n = p.len();
                for (i, v) in p.into_iter().enumerate() {
                    arr.set(Rc::new((i + 1).to_string().into_bytes()), v);
                }
                n as f64
            }
            "sub" | "gsub" => {
                let r = self.pattern(&a[0])?;
                let with = self.string(&a[1])?;
                let s = match a.get(2) {
                    None => {
                        let l = self.line()?;
                        self.text(&l)?
                    }
                    Some(t) => self.string(t)?,
                };
                let (new, n) = replaced(&mut r.borrow_mut(), &s, &with, k == "gsub")?;
                if n > 0 {
                    let new = V::Str(Rc::new(new));
                    match a.get(2) {
                        None => self.set_field(0.0, new)?,
                        Some(t) if left(t) => self.set(t, new)?,
                        Some(_) => {}
                    }
                }
                n as f64
            }
            "match" => {
                let s = self.string(&a[0])?;
                let r = self.pattern(&a[1])?;
                let m = r.borrow_mut().find(&s, 0, true)?.and_then(|m| m[0]);
                let (at, long) = m.map_or((0.0, -1.0), |(x, y)| (count(&s[..x]) as f64 + 1.0, count(&s[x..y]) as f64));
                self.vars[RSTART] = Slot::V(V::Num(at));
                self.vars[RLENGTH] = Slot::V(V::Num(long));
                at
            }
            "sprintf" => {
                let f = self.string(&a[0])?;
                let mut v = Vec::with_capacity(a.len());
                for x in &a[1..] {
                    v.push(self.val(x)?);
                }
                return Ok(V::Str(Rc::new(self.formed(&f, &v)?)));
            }
            "sin" => n(self, 0)?.sin(),
            "cos" => n(self, 0)?.cos(),
            "atan2" => {
                let y = n(self, 0)?;
                y.atan2(n(self, 1)?)
            }
            "exp" => n(self, 0)?.exp(),
            "log" => n(self, 0)?.ln(),
            "sqrt" => n(self, 0)?.sqrt(),
            "int" => n(self, 0)?.trunc(),
            "rand" => {
                self.random ^= self.random << 13;
                self.random ^= self.random >> 7;
                self.random ^= self.random << 17;
                (self.random >> 11) as f64 / (1u64 << 53) as f64
            }
            "srand" => {
                let new = if a.is_empty() { time::now().0 as f64 } else { n(self, 0)? };
                self.random = seeded(new);
                std::mem::replace(&mut self.seed, new)
            }
            "tolower" | "toupper" => {
                let s = self.string(&a[0])?;
                let mut v = Vec::with_capacity(s.len());
                for c in s.utf8_chunks() {
                    for ch in c.valid().chars() {
                        // one for one: a letter that would become two stays
                        let one = |mut i: Box<dyn Iterator<Item = char>>| match (i.next(), i.next()) {
                            (Some(c), None) => c,
                            _ => ch,
                        };
                        let c = match (ch.is_ascii(), k) {
                            (true, "tolower") => ch.to_ascii_lowercase(),
                            (true, _) => ch.to_ascii_uppercase(),
                            (_, "tolower") => one(Box::new(ch.to_lowercase())),
                            _ => one(Box::new(ch.to_uppercase())),
                        };
                        v.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                    }
                    v.extend_from_slice(c.invalid());
                }
                return Ok(V::Str(Rc::new(v)));
            }
            "system" => {
                let c = self.string(&a[0])?;
                self.flush();
                let s = shell(&c).status().map_err(|e| format!("sh: {}", why(&e)))?;
                f64::from(ended(s))
            }
            "close" => {
                let c = self.string(&a[0])?;
                f64::from(self.close(&c))
            }
            "fflush" => {
                self.flush();
                0.0
            }
            "and" | "or" | "xor" => {
                let mut v = whole(self, 0)?;
                for i in 1..a.len() {
                    let x = whole(self, i)?;
                    v = match k {
                        "and" => v & x,
                        "or" => v | x,
                        _ => v ^ x,
                    };
                }
                v as f64
            }
            "compl" => !whole(self, 0)? as f64,
            "lshift" | "rshift" => {
                let (x, by) = (whole(self, 0)?, whole(self, 1)?);
                let by = u32::try_from(by).unwrap_or(64);
                if k == "lshift" { x.checked_shl(by) } else { x.checked_shr(by) }.unwrap_or(0) as f64
            }
            "systime" => time::now().0 as f64,
            "strftime" => {
                let f = if a.is_empty() { Rc::new(b"%a %b %e %H:%M:%S %Z %Y".to_vec()) } else { self.string(&a[0])? };
                let at = if a.len() > 1 { n(self, 1)? } else { time::now().0 as f64 };
                let utc = a.len() > 2 && truth(&self.val(&a[2])?);
                let at = at.clamp(-6e13, 6e13) as i64;
                let c = self.clock.get_or_insert_with(Clock::here);
                return Ok(V::Str(Rc::new(time::format(&f, at, 0, if utc { &Clock::Utc } else { c }))));
            }
            _ => {
                // mktime("year month day hour minute second")
                let s = self.string(&a[0])?;
                let v: Vec<i64> = s.split(|c| *c == b' ').filter(|p| !p.is_empty()).map_while(|p| std::str::from_utf8(p).ok()?.parse().ok()).collect();
                let [y, m, d, h, i, s, ..] = v[..] else { return Ok(V::Num(-1.0)) };
                if [y, m, d, h, i, s].iter().any(|x| x.abs() > 100_000_000) || y.abs() > 100_000 {
                    return Ok(V::Num(-1.0));
                }
                let first = Civil { year: y + (m - 1).div_euclid(12), month: (m - 1).rem_euclid(12) as u32 + 1, day: 1, hour: 0, min: 0, sec: 0 };
                let wall = first.wall() + (d - 1) * 86_400 + h * 3600 + i * 60 + s;
                self.clock.get_or_insert_with(Clock::here).moment(&Civil::of(wall)) as f64
            }
        }))
    }

    // ---- files and commands

    fn flush(&mut self) {
        self.out.flush();
        self.sinks.values_mut().for_each(|s| s.out.flush());
    }

    fn close(&mut self, name: &Bytes) -> i32 {
        let mut code = -1;
        if let Some(mut s) = self.sinks.remove(name) {
            self.out.flush();
            s.out.flush();
            drop(s.out);
            code = s.child.map_or(0, |mut c| c.wait().map_or(-1, ended));
        }
        for command in [false, true] {
            if let Some(s) = self.sources.remove(&(command, name.clone())) {
                drop(s.from);
                code = s.child.map_or(0, |mut c| c.wait().map_or(-1, ended));
            }
        }
        code
    }

    fn sink(&mut self, name: &Bytes, how: &str) -> Run<&mut Sink> {
        if !self.sinks.contains_key(name) {
            let s = if how == "|" {
                self.flush();
                let mut c = shell(name).stdin(Stdio::piped()).spawn().map_err(|e| format!("sh: {}", why(&e)))?;
                let Some(i) = c.stdin.take() else { return wrong("no pipe") };
                Sink { out: Out::to_file(CMD, std::os::fd::OwnedFd::from(i).into()), child: Some(c), at_once: false }
            } else {
                use phai_sys::at::{Dir, O_APPEND, O_CREAT, O_TRUNC, O_WRONLY};
                let f = Dir::HERE.open(&os(name), O_WRONLY | O_CREAT | if how == ">" { O_TRUNC } else { O_APPEND }, 0o666).map_err(|e| format!("{}: {}", shown(name), why(&e)))?;
                Sink { out: Out::to_file(CMD, f), child: None, at_once: name.starts_with(b"/dev/") }
            };
            self.sinks.insert(name.clone(), s);
        }
        self.sinks.get_mut(name).ok_or(Stop::Next)
    }

    fn put(&mut self, b: &[u8], how: &'static str, to: Option<&'static N>) -> Run<()> {
        let Some(to) = to else {
            self.out.put(b);
            if self.tty {
                self.out.flush();
            }
            return Ok(());
        };
        let name = self.string(to)?;
        if how != "|" && matches!(&name[..], b"/dev/stdout" | b"-") {
            self.out.put(b);
            return Ok(());
        }
        if how != "|" && name[..] == b"/dev/stderr"[..] {
            self.out.flush();
        }
        let s = self.sink(&name, how)?;
        s.out.put(b);
        if s.at_once {
            s.out.flush();
        }
        Ok(())
    }

    /// The next line of the files named after the program; None at the end of them all.
    fn next_line(&mut self) -> Run<Option<Vec<u8>>> {
        loop {
            if self.input.is_none() && !self.next_file()? {
                return Ok(None);
            }
            let cut = self.lines.clone();
            let Some(i) = &mut self.input else { return Ok(None) };
            match i.line(&cut) {
                Ok(Some(l)) => return Ok(Some(l)),
                Ok(None) => {}
                Err(e) => {
                    let f = self.special(FILENAME)?;
                    self.out.flush();
                    say(CMD, &format!("{}: {e}", shown(&f)));
                    self.code = 2;
                }
            }
            self.input = None;
        }
    }

    fn next_file(&mut self) -> Run<bool> {
        loop {
            let n = match &self.vars[ARGC] {
                Slot::V(v) => num(v),
                Slot::A(_) => 0.0,
            };
            if self.arg as f64 >= n {
                if self.any_file {
                    return Ok(false);
                }
                self.any_file = true;
                self.input = Some(Source::new(stdin_raw(), None));
                return Ok(true);
            }
            let k = Rc::new(self.arg.to_string().into_bytes());
            self.arg += 1;
            let v = match &self.vars[ARGV] {
                Slot::A(a) => a.borrow().of.get(&k).map(|e| e.1.clone()),
                Slot::V(_) => None,
            };
            let Some(v) = v else { continue };
            let name = self.text(&v)?;
            if name.is_empty() {
                continue;
            }
            if self.assigned(&name)? {
                continue;
            }
            self.any_file = true;
            match open(&os(&name)) {
                Ok(f) => {
                    self.input = Some(Source::new(f, None));
                    self.vars[FILENAME] = Slot::V(V::Str(name));
                    self.vars[FNR] = Slot::V(V::Num(0.0));
                    return Ok(true);
                }
                Err(e) => {
                    self.out.flush();
                    say_of(CMD, &name, &e);
                    self.code = 2;
                }
            }
        }
    }

    /// `NAME=value`: given, if NAME is one of the program's (or one of awk's own).
    fn assigned(&mut self, s: &[u8]) -> Run<bool> {
        let Some(e) = s.iter().position(|&c| c == b'=') else { return Ok(false) };
        let n = &s[..e];
        if n.is_empty() || n[0].is_ascii_digit() || !n.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_') {
            return Ok(false);
        }
        let v = outside(Rc::new(unescape(&s[e + 1..])));
        let n = String::from_utf8_lossy(n);
        if let Some(&i) = self.names.get(&*n) {
            if matches!(self.vars[i], Slot::A(_)) {
                return wrong(format!("{n} is an array"));
            }
            self.set_var(i, v)?;
        }
        Ok(true)
    }

    fn count_up(&mut self, i: usize) {
        if let Slot::V(v) = &self.vars[i] {
            self.vars[i] = Slot::V(V::Num(num(v) + 1.0));
        }
    }

    fn getline(&mut self, to: Option<&'static N>, kind: u8, from: Option<&'static N>) -> Run<V> {
        let line = match from {
            None => {
                let l = self.next_line()?;
                if l.is_some() {
                    self.count_up(NR);
                    self.count_up(FNR);
                }
                l
            }
            Some(f) => {
                let name = self.string(f)?;
                let key = (kind == b'|', name.clone());
                if !self.sources.contains_key(&key) {
                    let s = if kind == b'|' {
                        self.flush();
                        let mut c = shell(&name).stdout(Stdio::piped()).spawn().map_err(|e| format!("sh: {}", why(&e)))?;
                        let Some(o) = c.stdout.take() else { return wrong("no pipe") };
                        Source::new(std::os::fd::OwnedFd::from(o).into(), Some(c))
                    } else {
                        match open(&os(&name)) {
                            Ok(f) => Source::new(f, None),
                            Err(_) => return Ok(V::Num(-1.0)),
                        }
                    };
                    self.sources.insert(key.clone(), s);
                }
                let cut = self.lines.clone();
                let l = match self.sources.get_mut(&key).map(|s| s.line(&cut)) {
                    Some(Ok(l)) => l,
                    _ => return Ok(V::Num(-1.0)),
                };
                if l.is_some() && kind == b'|' {
                    self.count_up(NR);
                }
                l
            }
        };
        let Some(l) = line else { return Ok(V::Num(0.0)) };
        let v = outside(Rc::new(l));
        match to {
            Some(t) => self.set(t, v)?,
            None => self.set_line(v),
        }
        Ok(V::Num(1.0))
    }

    // ---- what is done

    fn run(&mut self, s: &'static S) -> Run<()> {
        match s {
            S::Nothing => {}
            S::Expr(n) => {
                self.val(n)?;
            }
            S::Block(v) => {
                for s in v {
                    self.run(s)?;
                }
            }
            S::Print(v, how, to) => {
                let mut o = Vec::new();
                if v.is_empty() {
                    let l = self.line()?;
                    o.extend_from_slice(&self.text(&l)?);
                }
                for (i, n) in v.iter().enumerate() {
                    if i > 0 {
                        o.extend_from_slice(&self.special(OFS)?);
                    }
                    match self.val(n)? {
                        V::Num(n) => o.extend_from_slice(&self.written(n, OFMT)?),
                        v => o.extend_from_slice(&self.text(&v)?),
                    }
                }
                o.extend_from_slice(&self.special(ORS)?);
                self.put(&o, how, to.as_ref())?;
            }
            S::Printf(v, how, to) => {
                let f = self.string(&v[0])?;
                let mut a = Vec::with_capacity(v.len());
                for n in &v[1..] {
                    a.push(self.val(n)?);
                }
                let o = self.formed(&f, &a)?;
                self.put(&o, how, to.as_ref())?;
            }
            S::If(c, a, b) => {
                if truth(&self.val(c)?) {
                    self.run(a)?;
                } else if let Some(b) = b {
                    self.run(b)?;
                }
            }
            S::While(c, s) => {
                while truth(&self.val(c)?) {
                    if !self.round(s)? {
                        break;
                    }
                }
            }
            S::Do(s, c) => {
                while self.round(s)? && truth(&self.val(c)?) {}
            }
            S::For(a, c, step, s) => {
                if let Some(a) = a {
                    self.run(a)?;
                }
                loop {
                    if let Some(c) = c {
                        if !truth(&self.val(c)?) {
                            break;
                        }
                    }
                    if !self.round(s)? {
                        break;
                    }
                    if let Some(t) = step {
                        self.run(t)?;
                    }
                }
            }
            S::Each(k, a, s) => {
                let a = self.arr(a)?;
                let keys = a.borrow().keys();
                for x in keys {
                    // one taken away meanwhile is not met
                    if !a.borrow().of.contains_key(&x) {
                        continue;
                    }
                    self.set(k, outside(x))?;
                    if !self.round(s)? {
                        break;
                    }
                }
            }
            S::Break => return Err(Stop::Break),
            S::Continue => return Err(Stop::Continue),
            S::Next => return Err(Stop::Next),
            S::NextFile => return Err(Stop::NextFile),
            S::Exit(n) => {
                if let Some(n) = n {
                    self.code = (num(&self.val(n)?) as i64 & 255) as i32;
                }
                return Err(Stop::Exit);
            }
            S::Return(n) => {
                let v = match n {
                    Some(n) => self.val(n)?,
                    None => V::None,
                };
                return Err(Stop::Return(v));
            }
            S::Delete(a, i) => {
                let i = match i {
                    Some(i) => Some(self.index(i)?),
                    None => None,
                };
                let a = self.arr(a)?;
                match i {
                    Some(i) => {
                        a.borrow_mut().of.remove(&i);
                    }
                    None => a.borrow_mut().of.clear(),
                }
            }
        }
        Ok(())
    }

    /// Once round a loop; false to leave it.
    fn round(&mut self, s: &'static S) -> Run<bool> {
        match self.run(s) {
            Ok(()) | Err(Stop::Continue) => Ok(true),
            Err(Stop::Break) => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn rule(&mut self, r: &'static Rule, inside: &mut bool) -> Run<()> {
        let y = match &r.when {
            When::Always => true,
            When::If(n) => truth(&self.val(n)?),
            When::Range(a, b) => {
                if !*inside && !truth(&self.val(a)?) {
                    false
                } else {
                    *inside = !truth(&self.val(b)?);
                    true
                }
            }
        };
        if !y {
            return Ok(());
        }
        match &r.body {
            Some(s) => self.run(s),
            None => {
                let l = self.line()?;
                let mut o = self.text(&l)?.to_vec();
                o.extend_from_slice(&self.special(ORS)?);
                self.put(&o, "", None)
            }
        }
    }

    fn all(&mut self, rules: &'static [(u8, Rule)]) -> Run<()> {
        let of = |k: u8| rules.iter().filter(move |r| r.0 == k).map(|r| &r.1);
        let mut go = || -> Run<()> {
            for r in of(b'B') {
                self.rule(r, &mut false)?;
            }
            if of(b'M').next().is_none() && of(b'E').next().is_none() {
                return Ok(());
            }
            let main: Vec<&'static Rule> = of(b'M').collect();
            let mut inside = vec![false; main.len()];
            while let Some(l) = self.next_line()? {
                self.count_up(NR);
                self.count_up(FNR);
                self.set_line(outside(Rc::new(l)));
                for (r, i) in main.iter().zip(&mut inside) {
                    match self.rule(r, i) {
                        Ok(()) => {}
                        Err(Stop::Next) => break,
                        Err(Stop::NextFile) => {
                            self.input = None;
                            break;
                        }
                        Err(e) => return Err(e),
                    }
                }
            }
            Ok(())
        };
        match go() {
            Ok(()) | Err(Stop::Exit) => {}
            Err(e) => return Err(e),
        }
        for r in of(b'E') {
            self.rule(r, &mut false)?;
        }
        Ok(())
    }
}

fn padded(s: &Form, b: &[u8]) -> Vec<u8> {
    // as wide as asked in characters, not in bytes
    let fill = s.width.saturating_sub(count(b));
    let mut v = if s.left { Vec::new() } else { vec![b' '; fill] };
    v.extend_from_slice(b);
    if s.left {
        v.resize(v.len() + fill, b' ');
    }
    v
}

fn seeded(n: f64) -> u64 {
    // spread over all the bits, and never 0
    let mut x = n.to_bits().wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (x ^ (x >> 31)) | 1
}

/// To the nearest whole number, a half to the even one.
fn even(x: f64) -> f64 {
    x.round_ties_even()
}

fn work(o: u8, a: f64, b: f64) -> Said<f64> {
    Ok(match o {
        b'+' => a + b,
        b'-' => a - b,
        b'*' => a * b,
        b'^' => a.powf(b),
        _ if b == 0.0 => return bad("division by zero"),
        b'/' => a / b,
        _ => a % b,
    })
}

fn shell(c: &[u8]) -> Command {
    let mut s = Command::new("/bin/sh");
    s.arg("-c").arg(os(c));
    s
}

fn ended(s: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    s.code().unwrap_or_else(|| 256 + s.signal().unwrap_or(0))
}

/// What sub and gsub make of it, and how many were changed.
fn replaced(r: &mut Regex, s: &[u8], with: &[u8], all: bool) -> Said<(Vec<u8>, usize)> {
    let mut out = Vec::with_capacity(s.len() + 16);
    let (mut at, mut n, mut last) = (0, 0, usize::MAX);
    while at <= s.len() {
        let Some((a, b)) = r.find(s, at, true)?.and_then(|m| m[0]) else { break };
        if a == b && a == last {
            // an empty one right after another is no new one
            if a >= s.len() {
                break;
            }
            let k = next(&s[a..]).1;
            out.extend_from_slice(&s[at..a + k]);
            at = a + k;
            last = usize::MAX;
            continue;
        }
        n += 1;
        out.extend_from_slice(&s[at..a]);
        let mut i = 0;
        while i < with.len() {
            match (with[i], with.get(i + 1)) {
                (b'\\', Some(c @ (b'&' | b'\\'))) => {
                    out.push(*c);
                    i += 1;
                }
                (b'&', _) => out.extend_from_slice(&s[a..b]),
                (c, _) => out.push(c),
            }
            i += 1;
        }
        at = b;
        last = b;
        if !all {
            break;
        }
    }
    out.extend_from_slice(&s[at.min(s.len())..]);
    Ok((out, n))
}

fn make(s: &[u8]) -> Said<Re> {
    Regex::new(&as_pattern(s), How { ere: true, ..How::default() }).map(|r| Rc::new(RefCell::new(r))).map_err(|e| format!("the pattern '{}': {e}", shown(s)))
}

pub fn run(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("field-separator=", 'F'), ("assign=", 'v'), ("file=", 'f'), ("source=", 'e')];
    let p = options(CMD, args, &Spec { short: "F:v:f:e:", long, first: true })?;
    // calls inside calls take room: a stack of its own, used only as far as it is needed
    let t = std::thread::Builder::new().stack_size(256 << 20).spawn(move || start(p)).map_err(|e| {
        say(CMD, &why(&e));
        2
    })?;
    t.join().unwrap_or(Ok(2))
}

fn start(mut p: Parsed) -> Result<i32, i32> {
    let mut text: Vec<u8> = Vec::new();
    let mut any = false;
    for (c, v) in &p.opts {
        if !matches!(c, 'f' | 'e') {
            continue;
        }
        any = true;
        if *c == 'e' {
            text.extend_from_slice(v);
        } else if let Err(e) = open(&os(v)).and_then(|mut h| h.read_to_end(&mut text)) {
            say_of(CMD, v, &e);
            return Ok(2);
        }
        text.push(b'\n');
    }
    if !any {
        if p.rest.is_empty() {
            return Err(missing(CMD));
        }
        text = bytes(&p.rest.remove(0)).to_vec();
    }
    let w = Words { s: &text, at: 0, line: 1 };
    let names: HashMap<String, usize> = SPECIAL.iter().enumerate().map(|(i, n)| ((*n).to_string(), i)).collect();
    let mut arrays = vec![false; SPECIAL.len()];
    arrays[ENVIRON] = true;
    arrays[ARGV] = true;
    let mut r = Reader { w, t: T::Line, names, global_arrays: arrays, funcs: Vec::new(), regexes: Vec::new(), params: Vec::new(), here: None, calls: Vec::new(), no_more: false, deep: 0, loops: 0 };
    let rules = match r.program() {
        Ok(p) => p,
        Err(e) => {
            say(CMD, &format!("line {}: {e}", r.w.line));
            return Ok(2);
        }
    };
    let mut literal = Vec::new();
    for s in &r.regexes {
        match make(s) {
            Ok(x) => literal.push(x),
            Err(e) => {
                say(CMD, &e);
                return Ok(2);
            }
        }
    }
    let vars = r.global_arrays.iter().map(|a| if *a { Slot::A(Arr::default()) } else { Slot::V(V::None) }).collect();
    let names = r.names;
    // the program lives as long as the command does
    let (rules, funcs): (&'static [_], &'static [_]) = (Box::leak(rules.into_boxed_slice()), Box::leak(r.funcs.into_boxed_slice()));
    let mut a = Awk {
        funcs,
        names,
        vars,
        stack: Vec::new(),
        base: 0,
        calls: 0,
        literal,
        made: HashMap::new(),
        whole: V::None,
        is_whole: true,
        fields: Vec::new(),
        is_cut: true,
        cut: Cut::Blanks,
        cut_now: Cut::Blanks,
        lines: Cut::Byte(b'\n'),
        para: false,
        input: None,
        arg: 1,
        any_file: false,
        out: Out::new(CMD),
        tty: std::io::IsTerminal::is_terminal(&std::io::stdout()),
        sinks: HashMap::new(),
        sources: HashMap::new(),
        seed: 0.0,
        random: seeded(0.0),
        code: 0,
        clock: None,
    };
    for (i, v) in [(NF, V::Num(0.0)), (NR, V::Num(0.0)), (FNR, V::Num(0.0)), (RSTART, V::Num(0.0)), (RLENGTH, V::Num(-1.0)), (ARGC, V::Num(p.rest.len() as f64 + 1.0))] {
        a.vars[i] = Slot::V(v);
    }
    for (i, v) in [(FS, &b" "[..]), (OFS, b" "), (ORS, b"\n"), (RS, b"\n"), (SUBSEP, b"\x1c"), (CONVFMT, b"%.6g"), (OFMT, b"%.6g"), (FILENAME, b"")] {
        a.vars[i] = Slot::V(self::text(v));
    }
    if let Slot::A(v) = &a.vars[ARGV] {
        let mut v = v.borrow_mut();
        v.set(Rc::new(b"0".to_vec()), self::text(b"awk"));
        for (i, x) in p.rest.iter().enumerate() {
            v.set(Rc::new((i + 1).to_string().into_bytes()), outside(Rc::new(bytes(x).to_vec())));
        }
    }
    if let Slot::A(v) = &a.vars[ENVIRON] {
        let mut v = v.borrow_mut();
        for (k, x) in std::env::vars_os() {
            v.set(Rc::new(bytes(&k).to_vec()), outside(Rc::new(bytes(&x).to_vec())));
        }
    }
    let mut r = Ok(());
    for (c, v) in &p.opts {
        r = match c {
            'F' => a.set_var(FS, V::Str(Rc::new(unescape(v)))).map_err(Stop::Wrong),
            'v' => match a.assigned(v) {
                Ok(false) => wrong(format!("not NAME=value: '{}'", shown(v))),
                Ok(true) => Ok(()),
                Err(e) => Err(e),
            },
            _ => Ok(()),
        };
        if r.is_err() {
            break;
        }
    }
    if r.is_ok() {
        r = a.all(rules);
    }
    a.flush();
    match r {
        Ok(()) | Err(Stop::Exit) => {}
        Err(Stop::Wrong(e)) => {
            let n = match &a.vars[NR] {
                Slot::V(v) => num(v),
                Slot::A(_) => 0.0,
            };
            say(CMD, &if n > 0.0 { format!("{e} (line {n} of the input)") } else { e });
            a.code = 2;
        }
        Err(Stop::Next | Stop::NextFile) => {
            say(CMD, "next stands in BEGIN or END");
            a.code = 2;
        }
        Err(_) => {}
    }
    let open: Vec<Bytes> = a.sinks.keys().cloned().collect();
    for n in open {
        a.close(&n);
    }
    // a command still writing is told by its closed pipe
    for (_, s) in a.sources.drain() {
        drop(s.from);
        if let Some(mut c) = s.child {
            let _ = c.wait();
        }
    }
    Ok(a.code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_texts() {
        for (s, n) in [("12", 12.0), (" -3.5e2x", -350.0), (".5", 0.5), ("1e", 1.0), ("0x1F", 31.0), ("abc", 0.0), ("", 0.0), ("+7", 7.0), ("nan", 0.0), ("inf", 0.0), (".", 0.0), ("0x", 0.0)] {
            assert_eq!(to_number(s.as_bytes()), n, "{s}");
        }
        assert!(matches!(outside(Rc::new(b" 12 ".to_vec())), V::Both(_, n) if n == 12.0));
        assert!(matches!(outside(Rc::new(b"12a".to_vec())), V::Str(_)));
    }

    #[test]
    fn patterns_made_plain() {
        for (a, b) in [(r"\033x", "\x1bx"), (r"[\]a]", "[]a]"), (r"[\^]", r"\^"), (r"[a\-z]", "[az-]"), (r"[\t ]", "[\t ]"), (r"\.", r"\."), ("[[:alpha:]_]", "[[:alpha:]_]"), (r"[^\\]", r"[^\]"), (r"\056", r"\."), ("[a", "[a")] {
            assert_eq!(String::from_utf8(as_pattern(a.as_bytes())).unwrap(), b);
        }
    }
}
