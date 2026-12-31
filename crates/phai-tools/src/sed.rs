//! `sed`. With `-i` the new file is written whole beside the old, with its owner and rights, then put in its place.

use super::meta::near;
use super::read::open;
use super::text::Lines;
use super::walk::beside;
use crate::regex::{next, How, Regex, Spans};
use crate::util::*;
use phai_sys::at::{self, Dir};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::rc::Rc;

const CMD: &str = "sed";

type Re = Rc<RefCell<Regex>>;
type Sink = Rc<RefCell<Out>>;

enum Addr {
    Line(u64),
    Last,
    /// None: the last one used.
    Match(Option<Re>),
    /// `first~step`.
    Step(u64, u64),
    /// `0,/re/`: the range may end on the first line.
    Zero,
}

enum Until {
    At(Addr),
    More(u64),
    Multiple(u64),
}

enum Part {
    Text(Vec<u8>),
    Group(usize),
    /// `\U` `\L` `\u` `\l` `\E`.
    Case(u8),
}

enum Do {
    Open(usize),
    Close,
    Say(Vec<u8>),
    Insert(Vec<u8>),
    Change(Vec<u8>),
    Jump(Option<usize>),
    /// t, and T (false).
    JumpIf(bool, Option<usize>),
    Read(Vec<u8>),
    Write(Sink),
    Sub(Box<Sub>),
    Map(HashMap<u32, u32>),
    Quit(bool, i32),
    One(u8),
}

struct Sub {
    re: Option<Re>,
    with: Vec<Part>,
    nth: usize,
    all: bool,
    print: bool,
    write: Option<Sink>,
}

struct Cmd {
    from: Option<Addr>,
    to: Option<Until>,
    not: bool,
    what: Do,
    /// In a range: the line it ends on, or MAX until its end is found.
    inside: Option<u64>,
}

struct Reader<'a> {
    s: &'a [u8],
    at: usize,
    ere: bool,
    out: Sink,
    files: HashMap<Vec<u8>, Sink>,
    marks: HashMap<Vec<u8>, usize>,
    jumps: Vec<(usize, Vec<u8>)>,
    cmds: Vec<Cmd>,
}

type Said<T> = Result<T, String>;

fn bad<T>(s: impl Into<String>) -> Said<T> {
    Err(s.into())
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }
    fn blanks(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.at += 1;
        }
    }
    fn number(&mut self) -> Option<u64> {
        let n = self.s[self.at..].iter().take_while(|c| c.is_ascii_digit()).count();
        let v = std::str::from_utf8(&self.s[self.at..self.at + n]).ok()?.parse().ok();
        self.at += n;
        v
    }

    /// Up to the next `end` that is not escaped; in a pattern, one in `[ ]` is not it.
    fn until(&mut self, end: u8, pattern: bool) -> Said<Vec<u8>> {
        let mut v = Vec::new();
        let mut set = false;
        loop {
            let Some(c) = self.peek() else { return bad("a pattern without its end") };
            self.at += 1;
            if set {
                v.push(c);
                match c {
                    b'[' if matches!(self.peek(), Some(b':' | b'.' | b'=')) => {
                        // [: :] whole, its own ] with it
                        let k = self.s[self.at];
                        while let Some(c) = self.peek() {
                            self.at += 1;
                            v.push(c);
                            if c == k && self.peek() == Some(b']') && v.len() > 2 && v[v.len() - 2] != b'[' {
                                self.at += 1;
                                v.push(b']');
                                break;
                            }
                        }
                    }
                    b'\\' if self.peek() == Some(b'n') => {
                        self.at += 1;
                        v.pop();
                        v.push(b'\n');
                    }
                    b']' => set = false,
                    _ => {}
                }
                continue;
            }
            if c == end {
                return Ok(v);
            }
            if c == b'\n' && pattern {
                return bad("a pattern without its end");
            }
            if c == b'\\' {
                let Some(n) = self.peek() else { return bad("a \\ with nothing after it") };
                self.at += 1;
                if n == end {
                    // the separator itself, plain
                    v.push(n);
                } else if n == b'n' && pattern {
                    v.push(b'\n');
                } else {
                    v.extend_from_slice(&[b'\\', n]);
                }
                continue;
            }
            v.push(c);
            if pattern && c == b'[' {
                set = true;
                if self.peek() == Some(b'^') {
                    self.at += 1;
                    v.push(b'^');
                }
                if self.peek() == Some(b']') {
                    self.at += 1;
                    v.push(b']');
                }
            }
        }
    }

    fn regex(&self, s: &[u8], fold: bool, lines: bool) -> Said<Option<Re>> {
        if s.is_empty() {
            return Ok(None);
        }
        Regex::new(s, How { ere: self.ere, fold, lines, ..How::default() }).map(|r| Some(Rc::new(RefCell::new(r)))).map_err(|e| format!("the pattern '{}': {e}", shown(s)))
    }

    fn addr(&mut self) -> Said<Option<Addr>> {
        Ok(Some(match self.peek() {
            Some(b'0'..=b'9') => {
                let n = self.number().ok_or("a line's number is too large")?;
                if self.peek() == Some(b'~') {
                    self.at += 1;
                    let s = self.number().unwrap_or(0);
                    return Ok(Some(Addr::Step(n, s)));
                }
                if n == 0 {
                    Addr::Zero
                } else {
                    Addr::Line(n)
                }
            }
            Some(b'$') => {
                self.at += 1;
                Addr::Last
            }
            Some(c @ (b'/' | b'\\')) => {
                self.at += 1;
                let end = if c == b'/' {
                    b'/'
                } else {
                    let e = self.peek().ok_or("a \\ with nothing after it")?;
                    self.at += 1;
                    e
                };
                let s = self.until(end, true)?;
                let (mut fold, mut lines) = (false, false);
                loop {
                    match self.peek() {
                        Some(b'I') => fold = true,
                        Some(b'M') => lines = true,
                        _ => break,
                    }
                    self.at += 1;
                }
                Addr::Match(self.regex(&s, fold, lines)?)
            }
            _ => return Ok(None),
        }))
    }

    /// What stands to the end of the line: a file's name.
    fn line(&mut self) -> Vec<u8> {
        self.blanks();
        let n = self.s[self.at..].iter().take_while(|&&c| c != b'\n').count();
        let v = self.s[self.at..self.at + n].to_vec();
        self.at += n;
        v
    }

    fn label(&mut self) -> Vec<u8> {
        self.blanks();
        let n = self.s[self.at..].iter().take_while(|&&c| !matches!(c, b'\n' | b';' | b' ' | b'\t')).count();
        let v = self.s[self.at..self.at + n].to_vec();
        self.at += n;
        v
    }

    /// The text of a, i and c: on the next line after a `\`, or right here.
    fn text(&mut self) -> Said<Vec<u8>> {
        self.blanks();
        if self.peek() == Some(b'\\') {
            self.at += 1;
            let from = self.at;
            self.blanks();
            if self.peek() == Some(b'\n') {
                self.at += 1;
            } else {
                // one-line `a\  text`: the blanks after the \ are its own
                self.at = from;
            }
        } else if self.peek().is_none() || self.peek() == Some(b'\n') {
            return bad("a, i and c need a text");
        }
        let mut v = Vec::new();
        while let Some(c) = self.peek() {
            self.at += 1;
            match c {
                b'\n' => break,
                b'\\' => {
                    if let Some(n) = self.peek() {
                        self.at += 1;
                        v.push(n);
                    }
                }
                c => v.push(c),
            }
        }
        v.push(b'\n');
        Ok(v)
    }

    fn sink(&mut self, name: &[u8]) -> Said<Sink> {
        if name.is_empty() {
            return bad("the name of the file to write is missing");
        }
        if name == b"/dev/stdout" {
            return Ok(self.out.clone());
        }
        if let Some(s) = self.files.get(name) {
            return Ok(s.clone());
        }
        let f = Dir::HERE.open(&os(name), at::O_WRONLY | at::O_CREAT | at::O_TRUNC | at::O_NOCTTY, 0o666).map_err(|e| format!("{}: {}", shown(name), why(&e)))?;
        let s = Rc::new(RefCell::new(Out::to_file(CMD, f)));
        self.files.insert(name.to_vec(), s.clone());
        Ok(s)
    }

    fn with(&self, s: &[u8], groups: usize) -> Said<Vec<Part>> {
        let mut v = Vec::new();
        let mut t = Vec::new();
        let mut i = 0;
        while i < s.len() {
            let part = match (s[i], s.get(i + 1)) {
                (b'&', _) => {
                    i += 1;
                    Part::Group(0)
                }
                (b'\\', Some(d @ b'0'..=b'9')) => {
                    i += 2;
                    let g = usize::from(d - b'0');
                    if g > groups {
                        return bad(format!("\\{g} in the text, and no such group in the pattern"));
                    }
                    Part::Group(g)
                }
                (b'\\', Some(c @ (b'U' | b'L' | b'u' | b'l' | b'E'))) => {
                    i += 2;
                    Part::Case(*c)
                }
                (b'\\', Some(c)) => {
                    i += 2;
                    t.push(match c {
                        b'n' => b'\n',
                        b't' => b'\t',
                        b'r' => b'\r',
                        b'f' => 12,
                        b'v' => 11,
                        b'a' => 7,
                        c => *c,
                    });
                    continue;
                }
                (c, _) => {
                    t.push(c);
                    i += 1;
                    continue;
                }
            };
            if !t.is_empty() {
                v.push(Part::Text(std::mem::take(&mut t)));
            }
            v.push(part);
        }
        if !t.is_empty() {
            v.push(Part::Text(t));
        }
        Ok(v)
    }

    fn sub(&mut self) -> Said<Do> {
        let Some(end) = self.peek().filter(|c| !matches!(c, b'\n' | b'\\')) else { return bad("s needs a separator") };
        self.at += 1;
        let re = self.until(end, true)?;
        let with = self.until(end, false).map_err(|_| "s without its end".to_string())?;
        let mut s = Sub { re: None, with: Vec::new(), nth: 1, all: false, print: false, write: None };
        let (mut fold, mut lines) = (false, false);
        loop {
            match self.peek() {
                Some(b'g') => s.all = true,
                Some(b'p') => s.print = true,
                Some(b'i' | b'I') => fold = true,
                Some(b'm' | b'M') => lines = true,
                Some(b'0'..=b'9') => {
                    s.nth = self.number().filter(|&n| n > 0).ok_or("s///0 is no place")? as usize;
                    continue;
                }
                Some(b'w') => {
                    self.at += 1;
                    let n = self.line();
                    s.write = Some(self.sink(&n)?);
                    break;
                }
                _ => break,
            }
            self.at += 1;
        }
        s.re = self.regex(&re, fold, lines)?;
        s.with = self.with(&with, s.re.as_ref().map_or(9, |r| r.borrow().groups))?;
        Ok(Do::Sub(Box::new(s)))
    }

    fn all(&mut self) -> Said<()> {
        let mut open: Vec<usize> = Vec::new();
        loop {
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b';')) {
                self.at += 1;
            }
            if self.peek().is_none() {
                break;
            }
            let from = self.addr()?;
            let mut to = None;
            if from.is_some() {
                self.blanks();
                if self.peek() == Some(b',') {
                    self.at += 1;
                    self.blanks();
                    to = Some(match self.peek() {
                        Some(b'+') => {
                            self.at += 1;
                            Until::More(self.number().ok_or("a number must follow +")?)
                        }
                        Some(b'~') => {
                            self.at += 1;
                            Until::Multiple(self.number().ok_or("a number must follow ~")?)
                        }
                        _ => match self.addr()? {
                            Some(Addr::Zero) => Until::At(Addr::Line(0)),
                            Some(a) => Until::At(a),
                            None => return bad("an address must follow ,"),
                        },
                    });
                }
            }
            if matches!(from, Some(Addr::Zero)) && !matches!(to, Some(Until::At(Addr::Match(_)))) {
                return bad("line 0 stands only in 0,/pattern/");
            }
            self.blanks();
            let mut not = false;
            while self.peek() == Some(b'!') {
                self.at += 1;
                not = true;
                self.blanks();
            }
            let Some(c) = self.peek() else { return bad("a command is missing") };
            self.at += 1;
            let here = self.cmds.len();
            let mut ends = true;
            let what = match c {
                b'#' => {
                    if from.is_some() {
                        return bad("a # takes no address");
                    }
                    self.line();
                    continue;
                }
                b':' => {
                    if from.is_some() {
                        return bad("a : takes no address");
                    }
                    let l = self.label();
                    if l.is_empty() {
                        return bad("a : needs a name");
                    }
                    self.marks.insert(l, here);
                    continue;
                }
                b'{' => {
                    open.push(here);
                    ends = false;
                    Do::Open(0)
                }
                b'}' => {
                    let Some(o) = open.pop().filter(|_| from.is_none()) else { return bad("a } without {") };
                    self.cmds[o].what = Do::Open(here);
                    Do::Close
                }
                b'a' => Do::Say(self.text()?),
                b'i' => Do::Insert(self.text()?),
                b'c' => Do::Change(self.text()?),
                b'b' | b't' | b'T' => {
                    let l = self.label();
                    if !l.is_empty() {
                        self.jumps.push((here, l));
                    }
                    match c {
                        b'b' => Do::Jump(None),
                        c => Do::JumpIf(c == b't', None),
                    }
                }
                b'r' => Do::Read(self.line()),
                b'w' => {
                    let n = self.line();
                    Do::Write(self.sink(&n)?)
                }
                b's' => self.sub()?,
                b'y' => {
                    let Some(end) = self.peek().filter(|c| !matches!(c, b'\n' | b'\\')) else { return bad("y needs a separator") };
                    self.at += 1;
                    let mut two = Vec::new();
                    for _ in 0..2 {
                        let t = self.until(end, false).map_err(|_| "y without its end".to_string())?;
                        let mut v = Vec::new();
                        let mut i = 0;
                        while i < t.len() {
                            if t[i] == b'\\' && matches!(t.get(i + 1), Some(b'n' | b'\\' | b't' | b'r')) {
                                v.push(match t[i + 1] {
                                    b'n' => 10,
                                    b't' => 9,
                                    b'r' => 13,
                                    _ => 92,
                                });
                                i += 2;
                            } else {
                                let (s, n) = next(&t[i..]);
                                v.push(s);
                                i += n;
                            }
                        }
                        two.push(v);
                    }
                    if two[0].len() != two[1].len() {
                        return bad("y's two texts are not of one length");
                    }
                    let mut m = HashMap::new();
                    for (a, b) in two[0].iter().zip(&two[1]) {
                        m.entry(*a).or_insert(*b);
                    }
                    Do::Map(m)
                }
                b'q' | b'Q' => {
                    if to.is_some() {
                        return bad("q takes one address at most");
                    }
                    self.blanks();
                    Do::Quit(c == b'q', self.number().unwrap_or(0).min(255) as i32)
                }
                b'=' | b'd' | b'D' | b'g' | b'G' | b'h' | b'H' | b'l' | b'n' | b'N' | b'p' | b'P' | b'x' | b'z' | b'F' => Do::One(c),
                c => return bad(format!("no command '{}'", shown(&[c]))),
            };
            self.cmds.push(Cmd { from, to, not, what, inside: None });
            if ends {
                self.blanks();
                match self.peek() {
                    None | Some(b'\n' | b';' | b'}' | b'#') => {}
                    // the texts and names above ended their line
                    _ if self.s.get(self.at.wrapping_sub(1)) == Some(&b'\n') => {}
                    Some(c) => return bad(format!("'{}' after a command", shown(&[c]))),
                }
            }
        }
        if !open.is_empty() {
            return bad("a { without }");
        }
        for (i, l) in std::mem::take(&mut self.jumps) {
            let Some(&to) = self.marks.get(&l) else { return bad(format!("no :{} to go to", shown(&l))) };
            match &mut self.cmds[i].what {
                Do::Jump(t) | Do::JumpIf(_, t) => *t = Some(to),
                _ => {}
            }
        }
        Ok(())
    }
}

/// The files one after another as one text, with a line looked at ahead: `$` is the last of them all.
struct Input {
    files: std::vec::IntoIter<OsString>,
    now: Option<Lines>,
    name: Vec<u8>,
    ahead: Option<(Vec<u8>, bool)>,
    failed: bool,
}

impl Input {
    fn fill(&mut self) {
        while self.ahead.is_none() {
            if let Some(l) = &mut self.now {
                let mut v = Vec::new();
                match l.next(&mut v) {
                    Ok(true) => {
                        self.ahead = Some((v, l.ended));
                        return;
                    }
                    Ok(false) => {}
                    Err(e) => {
                        say_of(CMD, &self.name, &e);
                        self.failed = true;
                    }
                }
                self.now = None;
            }
            let Some(f) = self.files.next() else { return };
            self.name = bytes(&f).to_vec();
            match open(&f) {
                Ok(h) => self.now = Some(Lines::new(h, b'\n')),
                Err(e) => {
                    say_of(CMD, &self.name, &e);
                    self.failed = true;
                }
            }
        }
    }
    fn next(&mut self) -> Option<(Vec<u8>, bool)> {
        self.fill();
        self.ahead.take()
    }
    fn is_last(&mut self) -> bool {
        self.fill();
        self.ahead.is_none()
    }
}

struct Sed {
    cmds: Vec<Cmd>,
    quiet: bool,
    out: Sink,
    last_re: Option<Re>,
    hold: Vec<u8>,
    line: u64,
    /// Writing was held back a newline: the file read did not end with one.
    owed: bool,
}

enum End {
    Lines,
    Quit(i32),
}

impl Sed {
    /// `l` and, unless the input's last line had none, a newline; one that was left out before comes first.
    fn say(&mut self, l: &[u8], ended: bool) {
        let mut o = self.out.borrow_mut();
        if std::mem::take(&mut self.owed) {
            o.put(b"\n");
        }
        o.put(l);
        if ended {
            o.put(b"\n");
        } else {
            self.owed = true;
        }
    }

    fn matched(&mut self, re: &Option<Re>, text: &[u8]) -> Said<bool> {
        if let Some(r) = re {
            self.last_re = Some(r.clone());
        }
        let Some(r) = self.last_re.clone() else { return bad("an empty pattern, and none was used before") };
        let y = r.borrow_mut().is_match(text);
        y
    }

    fn at(&mut self, a: &Addr, text: &[u8], input: &mut Input) -> Said<bool> {
        Ok(match a {
            Addr::Line(n) => *n == self.line,
            Addr::Last => input.is_last(),
            Addr::Match(r) => self.matched(r, text)?,
            Addr::Step(f, 0) => *f == self.line,
            Addr::Step(f, s) => self.line >= *f && (self.line - f) % s == 0,
            Addr::Zero => self.line == 1,
        })
    }

    fn chosen(&mut self, i: usize, text: &[u8], input: &mut Input) -> Said<bool> {
        let (from, to, inside) = (self.cmds[i].from.take(), self.cmds[i].to.take(), self.cmds[i].inside);
        let r = self.is_chosen(&from, &to, inside, text, input);
        self.cmds[i].from = from;
        self.cmds[i].to = to;
        let (yes, inside) = r?;
        self.cmds[i].inside = inside;
        Ok(yes != self.cmds[i].not)
    }

    fn is_chosen(&mut self, from: &Option<Addr>, to: &Option<Until>, inside: Option<u64>, text: &[u8], input: &mut Input) -> Said<(bool, Option<u64>)> {
        let Some(from) = from else { return Ok((true, None)) };
        let Some(to) = to else { return Ok((self.at(from, text, input)?, None)) };
        if let Some(end) = inside {
            if end != u64::MAX {
                // by its number: one gone past already is not in it
                return Ok(if self.line >= end { (self.line == end, None) } else { (true, inside) });
            }
            let done = match to {
                Until::At(a) => self.at(a, text, input)?,
                _ => true,
            };
            return Ok((true, if done { None } else { inside }));
        }
        if !self.at(from, text, input)? {
            return Ok((false, None));
        }
        let end = match to {
            Until::At(Addr::Line(n)) => *n,
            Until::More(n) => self.line.saturating_add(*n),
            Until::Multiple(0) => self.line,
            Until::Multiple(n) => self.line.div_ceil(*n) * n,
            // 0,/re/: this very line may be its end
            Until::At(a @ Addr::Match(_)) if matches!(from, Addr::Zero) && self.at(a, text, input)? => self.line,
            Until::At(Addr::Last) if input.is_last() => self.line,
            _ => u64::MAX,
        };
        Ok((true, (end > self.line).then_some(end)))
    }

    fn substitute(&mut self, s: &Sub, text: &[u8]) -> Said<Option<Vec<u8>>> {
        if !self.matched(&s.re, text)? {
            return Ok(None);
        }
        let Some(re) = self.last_re.clone() else { return Ok(None) };
        let mut re = re.borrow_mut();
        let mut out = Vec::with_capacity(text.len() + 16);
        let (mut at, mut seen, mut done) = (0, 0, false);
        // where the last match ended: an empty one right there is no new one
        let mut last = usize::MAX;
        while at <= text.len() {
            let Some(m) = re.find(text, at, true)? else { break };
            let Some((a, b)) = m[0] else { break };
            if a == b && a == last {
                if a >= text.len() {
                    break;
                }
                let n = next(&text[a..]).1;
                out.extend_from_slice(&text[at..a + n]);
                at = a + n;
                last = usize::MAX;
                continue;
            }
            seen += 1;
            out.extend_from_slice(&text[at..a]);
            if seen >= s.nth {
                fill(&s.with, &m, text, &mut out);
                done = true;
            } else {
                out.extend_from_slice(&text[a..b]);
            }
            at = b;
            last = b;
            if done && !s.all {
                break;
            }
        }
        if !done {
            return Ok(None);
        }
        out.extend_from_slice(&text[at.min(text.len())..]);
        Ok(Some(out))
    }

    fn run(&mut self, input: &mut Input) -> Said<End> {
        let mut again: Option<(Vec<u8>, bool)> = None;
        loop {
            let (mut text, mut ended) = match again.take() {
                Some(t) => t,
                None => match input.next() {
                    Some(t) => {
                        self.line += 1;
                        t
                    }
                    None => return Ok(End::Lines),
                },
            };
            let mut after: Vec<(bool, Vec<u8>)> = Vec::new();
            let mut changed = false;
            let (mut print, mut quit) = (!self.quiet, None);
            let mut i = 0;
            while i < self.cmds.len() {
                if !self.chosen(i, &text, input)? {
                    i = match self.cmds[i].what {
                        Do::Open(end) => end + 1,
                        _ => i + 1,
                    };
                    continue;
                }
                i += 1;
                // taken out while it runs, and put back
                let mut what = std::mem::replace(&mut self.cmds[i - 1].what, Do::Close);
                let mut to = None;
                let mut stop = false;
                match &mut what {
                    Do::Open(_) | Do::Close => {}
                    Do::Say(t) => after.push((true, t.clone())),
                    Do::Read(f) => after.push((false, f.clone())),
                    Do::Insert(t) => self.say(&t[..t.len() - 1], true),
                    Do::Change(t) => {
                        // of a range, at its end
                        let c = &self.cmds[i - 1];
                        if c.to.is_none() || c.not || c.inside.is_none() {
                            self.say(&t[..t.len() - 1], true);
                        }
                        print = false;
                        stop = true;
                    }
                    Do::Jump(t) => to = Some(t.unwrap_or(self.cmds.len())),
                    Do::JumpIf(yes, t) => {
                        if changed == *yes {
                            to = Some(t.unwrap_or(self.cmds.len()));
                        }
                        changed = false;
                    }
                    Do::Write(s) => {
                        if Rc::ptr_eq(s, &self.out) {
                            self.say(&text, true);
                        } else {
                            s.borrow_mut().line(&text);
                        }
                    }
                    Do::Sub(s) => {
                        if let Some(t) = self.substitute(s, &text)? {
                            text = t;
                            changed = true;
                            if s.print {
                                self.say(&text, ended);
                            }
                            if let Some(w) = &s.write {
                                if Rc::ptr_eq(w, &self.out) {
                                    self.say(&text, true);
                                } else {
                                    w.borrow_mut().line(&text);
                                }
                            }
                        }
                    }
                    Do::Map(m) => {
                        let mut v = Vec::with_capacity(text.len());
                        for s in crate::regex::decode(&text) {
                            let s = m.get(&s).copied().unwrap_or(s);
                            match char::from_u32(s) {
                                Some(c) => v.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
                                None => v.push((s - 0x11_0000) as u8),
                            }
                        }
                        text = v;
                    }
                    Do::Quit(p, code) => {
                        print &= *p;
                        quit = Some(*code);
                        stop = true;
                    }
                    Do::One(c) => match c {
                        b'=' => {
                            let n = self.line.to_string();
                            self.say(n.as_bytes(), true);
                        }
                        b'd' => {
                            print = false;
                            stop = true;
                        }
                        b'D' => {
                            print = false;
                            stop = true;
                            if let Some(k) = text.iter().position(|&c| c == b'\n') {
                                again = Some((text[k + 1..].to_vec(), ended));
                            }
                        }
                        b'g' => text = self.hold.clone(),
                        b'G' => {
                            text.push(b'\n');
                            text.extend_from_slice(&self.hold);
                        }
                        b'h' => self.hold = text.clone(),
                        b'H' => {
                            self.hold.push(b'\n');
                            self.hold.extend_from_slice(&text);
                        }
                        b'x' => std::mem::swap(&mut self.hold, &mut text),
                        b'z' => text.clear(),
                        b'F' => {
                            let n = input.name.clone();
                            self.say(&n, true);
                        }
                        b'l' => {
                            let l = folded(&text);
                            self.say(&l, true);
                        }
                        b'p' => self.say(&text, true),
                        b'P' => {
                            let k = text.iter().position(|&c| c == b'\n').unwrap_or(text.len());
                            self.say(&text[..k], true);
                        }
                        b'n' | b'N' => {
                            if input.is_last() {
                                // no next line: what is in hand is written, and that is the end
                                quit = Some(0);
                                stop = true;
                            } else {
                                if *c == b'n' && print {
                                    self.say(&text, ended);
                                }
                                self.append(&mut after)?;
                                if let Some((t, e)) = input.next() {
                                    self.line += 1;
                                    ended = e;
                                    if *c == b'n' {
                                        text = t;
                                    } else {
                                        text.push(b'\n');
                                        text.extend_from_slice(&t);
                                    }
                                }
                            }
                        }
                        _ => {}
                    },
                }
                self.cmds[i - 1].what = what;
                if let Some(t) = to {
                    i = t;
                }
                if stop {
                    break;
                }
            }
            if print {
                self.say(&text, ended);
            }
            self.append(&mut after)?;
            if let Some(c) = quit {
                return Ok(End::Quit(c));
            }
        }
    }

    /// What a and r put after the line.
    fn append(&mut self, after: &mut Vec<(bool, Vec<u8>)>) -> Said<()> {
        for (text, t) in after.drain(..) {
            if text {
                self.say(&t[..t.len() - 1], true);
                continue;
            }
            // one that cannot be read is passed over, as POSIX has it
            let Ok(mut f) = open(&os(&t)) else { continue };
            let mut o = self.out.borrow_mut();
            let mut b = vec![0u8; 64 * 1024];
            let mut last = b'\n';
            while let Ok(n @ 1..) = super::read::piece(&mut f, &mut b) {
                if std::mem::take(&mut self.owed) {
                    o.put(b"\n");
                }
                o.put(&b[..n]);
                last = b[n - 1];
            }
            self.owed |= last != b'\n';
        }
        Ok(())
    }
}

/// The text of a replacement with the groups put in.
fn fill(with: &[Part], m: &Spans, text: &[u8], out: &mut Vec<u8>) {
    // the case all of it is written in, and that of the next character alone
    let (mut all, mut one) = (0, 0);
    let put = |b: &[u8], out: &mut Vec<u8>, all: u8, one: &mut u8| {
        if all == 0 && *one == 0 {
            out.extend_from_slice(b);
            return;
        }
        for c in b.utf8_chunks() {
            for ch in c.valid().chars() {
                match if *one != 0 { *one } else { all } {
                    b'U' | b'u' => out.extend_from_slice(ch.to_uppercase().collect::<String>().as_bytes()),
                    b'L' | b'l' => out.extend_from_slice(ch.to_lowercase().collect::<String>().as_bytes()),
                    _ => out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes()),
                }
                *one = 0;
            }
            out.extend_from_slice(c.invalid());
        }
    };
    for p in with {
        match p {
            Part::Text(t) => put(t, out, all, &mut one),
            Part::Group(g) => {
                if let Some((a, b)) = m.get(*g).copied().flatten() {
                    put(&text[a..b], out, all, &mut one);
                }
            }
            Part::Case(b'E') => all = 0,
            Part::Case(c @ (b'u' | b'l')) => one = *c,
            Part::Case(c) => all = *c,
        }
    }
}

/// `l`: what cannot be seen written out, lines of 70, `$` at the end.
fn folded(t: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    let mut col = 0;
    for &c in t {
        let s: Vec<u8> = match c {
            b'\\' => b"\\\\".to_vec(),
            7 => b"\\a".to_vec(),
            8 => b"\\b".to_vec(),
            12 => b"\\f".to_vec(),
            b'\n' => b"\\n".to_vec(),
            b'\r' => b"\\r".to_vec(),
            b'\t' => b"\\t".to_vec(),
            11 => b"\\v".to_vec(),
            32..=126 => vec![c],
            c => format!("\\{c:03o}").into_bytes(),
        };
        if col + s.len() > 69 {
            v.extend_from_slice(b"\\\n");
            col = 0;
        }
        col += s.len();
        v.extend(s);
    }
    v.push(b'$');
    v
}

pub fn run(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("expression=", 'e'), ("file=", 'f'), ("in-place?", 'i'), ("quiet", 'n'), ("silent", 'n'), ("regexp-extended", 'E'), ("separate", 's')];
    let mut p = options(CMD, args, &Spec { short: "e:f:i::nrEs", long, first: false })?;
    let mut script: Vec<u8> = Vec::new();
    let mut any = false;
    for (c, v) in &p.opts {
        if !matches!(c, 'e' | 'f') {
            continue;
        }
        if any {
            script.push(b'\n');
        }
        any = true;
        if *c == 'e' {
            script.extend_from_slice(v);
        } else {
            let mut t = Vec::new();
            if let Err(e) = open(&os(v)).and_then(|mut h| io::Read::read_to_end(&mut h, &mut t)) {
                say_of(CMD, v, &e);
                return Ok(1);
            }
            script.extend_from_slice(t.strip_suffix(b"\n").unwrap_or(&t));
        }
    }
    if !any {
        if p.rest.is_empty() {
            return Err(missing(CMD));
        }
        script = bytes(&p.rest.remove(0)).to_vec();
    }
    let place = p.has('i');
    let mut quiet = p.has('n');
    if script.starts_with(b"#n\n") || script == b"#n" {
        quiet = true;
    }
    let out: Sink = Rc::new(RefCell::new(Out::new(CMD)));
    let mut r = Reader { s: &script, at: 0, ere: p.last_of("rE").is_some(), out: out.clone(), files: HashMap::new(), marks: HashMap::new(), jumps: Vec::new(), cmds: Vec::new() };
    if let Err(e) = r.all() {
        say(CMD, &e);
        return Ok(1);
    }
    let (cmds, files) = (r.cmds, r.files);
    let mut sed = Sed { cmds, quiet, out: out.clone(), last_re: None, hold: Vec::new(), line: 0, owed: false };
    let mut code = 0;
    let given = if p.rest.is_empty() { vec!["-".into()] } else { p.rest.clone() };
    let each: Vec<Vec<OsString>> = if place || p.has('s') { given.into_iter().map(|f| vec![f]).collect() } else { vec![given] };
    if place && p.rest.is_empty() {
        return Err(usage(CMD, "-i needs a file", "-i ต้องบอกชื่อไฟล์"));
    }
    for f in each {
        let name = f[0].clone();
        let mut input = Input { files: f.into_iter(), now: None, name: Vec::new(), ahead: None, failed: false };
        if place {
            // each file has lines of its own
            sed.line = 0;
            sed.cmds.iter_mut().for_each(|c| c.inside = None);
            match in_place(&mut sed, &mut input, &name, p.value('i').unwrap_or_default()) {
                Ok(Some(c)) => code = c,
                Ok(None) => {}
                Err(e) => {
                    say(CMD, &format!("{}: {e}", shown(bytes(&name))));
                    code = 1;
                }
            }
        } else {
            match sed.run(&mut input) {
                Ok(End::Quit(c)) => {
                    code = c;
                    break;
                }
                Ok(End::Lines) => {}
                Err(e) => {
                    out.borrow_mut().flush();
                    say(CMD, &e);
                    return Ok(1);
                }
            }
        }
        if input.failed {
            code = code.max(1);
        }
    }
    files.values().for_each(|f| f.borrow_mut().flush());
    out.borrow_mut().flush();
    Ok(code)
}

fn in_place(sed: &mut Sed, input: &mut Input, name: &OsStr, suffix: &[u8]) -> Said<Option<i32>> {
    let w = |e: io::Error| why(&e);
    let old = open(name).map_err(w)?;
    let st = Dir::HERE.stat(name, true).map_err(w)?;
    if !st.is_file() {
        return bad("not a file: left as it is");
    }
    // a link's file is written, the link stays
    let real = std::fs::canonicalize(name).map_err(w)?;
    let (dir, last) = beside(real.as_os_str()).map_err(w)?;
    let made: RefCell<Option<File>> = RefCell::new(None);
    let new = near(|n| {
        *made.borrow_mut() = Some(dir.open(n, at::O_WRONLY | at::O_CREAT | at::O_EXCL, 0o600)?);
        Ok(())
    })
    .map_err(w)?;
    let Some(to) = made.into_inner() else { return bad("no file could be made beside it") };
    let undo = |e: String| {
        let _ = dir.remove(&new, false);
        e
    };
    let own = std::os::unix::fs::fchown(&to, Some(st.uid), Some(st.gid));
    // somebody else's, whom it cannot be given back to: left alone rather than taken over
    if own.is_err() && phai_sys::procs::who().1 != st.uid {
        return Err(undo("another's file: its owner could not be kept".into()));
    }
    for (k, v) in at::attributes(&old).unwrap_or_default() {
        let _ = at::set_attribute(&to, &k, &v);
    }
    at::set_rights(&to, st.rights()).map_err(|e| undo(why(&e)))?;
    let keep = phai_sys::procs::again(&to).map_err(|e| undo(why(&e)))?;
    let (d, n) = (dir.hold(OsStr::new(".")).map_err(|e| undo(why(&e)))?, new.clone());
    let half = Out::to_file(CMD, to).or(move || {
        let _ = d.remove(&n, false);
    });
    let main = std::mem::replace(&mut sed.out, Rc::new(RefCell::new(half)));
    sed.owed = false;
    let mut code = None;
    let r = sed.run(input).and_then(|e| {
        if let End::Quit(c) = e {
            // the rest of the file goes: what q wrote is all there is, as everybody's sed has it
            code = Some(c);
        }
        sed.out.borrow_mut().flush();
        Ok(())
    });
    sed.out = main;
    sed.owed = false;
    r.map_err(&undo)?;
    if input.failed {
        return Err(undo("could not be read to its end: left as it is".into()));
    }
    let _ = keep.sync_data();
    if !suffix.is_empty() {
        // `*` in it stands for the name; else it is put after it
        let n = bytes(&last);
        let b = if suffix.contains(&b'*') { suffix.split(|&c| c == b'*').collect::<Vec<_>>().join(n) } else { [n, suffix].concat() };
        dir.rename(&last, &dir, &os(&b)).map_err(|e| undo(why(&e)))?;
    }
    dir.rename(&new, &dir, &last).map_err(|e| undo(why(&e)))?;
    Ok(code)
}
