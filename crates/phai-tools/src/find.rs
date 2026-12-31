//! `find` and `xargs`: names met in folders, and a command given many of them.

use super::walk::{walk, At, Go, Links, Met, Visit};
use crate::glob::Glob;
use crate::modes::Mode;
use crate::names::Names;
use crate::regex::{How, Regex};
use crate::util::*;
use phai_sys::at::{self, Dir, Stat, Time};
use std::cell::RefCell;
use std::cmp::Ordering;
use std::ffi::{OsStr, OsString};
use std::io::{self, IsTerminal, Read};
use std::process::{Command, Stdio};

/// How much of names one command is given: well under what Linux takes, with room for its surroundings.
const ROOM: usize = 128 * 1024 - 2048;

struct Count(Ordering, u64);

impl Count {
    /// `+3`, `-3`, `3`.
    fn read(s: &[u8]) -> Option<Count> {
        let (o, d) = match s.first()? {
            b'+' => (Ordering::Greater, &s[1..]),
            b'-' => (Ordering::Less, &s[1..]),
            _ => (Ordering::Equal, s),
        };
        if d.is_empty() || !d.iter().all(u8::is_ascii_digit) {
            return None;
        }
        Some(Count(o, std::str::from_utf8(d).ok()?.parse().ok()?))
    }
    fn is(&self, n: u64) -> bool {
        n.cmp(&self.1) == self.0
    }
    /// An age: what lies ahead of now is less than any.
    fn age(&self, secs: i64, by: i64) -> bool {
        if secs < 0 {
            return self.0 == Ordering::Less;
        }
        self.is((secs / by) as u64)
    }
}

enum X {
    True,
    False,
    Not(Box<X>),
    And(Box<X>, Box<X>),
    Or(Box<X>, Box<X>),
    /// `a , b`: both, and the second's answer.
    Both(Box<X>, Box<X>),
    Name(Glob),
    Path(Glob),
    Link(Glob),
    Regex(RefCell<Regex>),
    Type(Vec<u32>),
    /// All of these, any of these, just these.
    Perm(u8, u32),
    /// Which time: a c m; how many; of how many seconds.
    Age(u8, Count, i64),
    Newer(Time),
    Size(Count, u64),
    Links(Count),
    Ino(Count),
    User(u32),
    Group(u32),
    NoUser,
    NoGroup,
    Same((u64, u64)),
    Empty,
    May(i32),
    Prune,
    Print(u8),
    Exec(Vec<Vec<u8>>, bool),
    /// Many at once: which of the waiting ones it is.
    Many(usize),
    Delete,
    Quit,
}

#[derive(Default)]
struct Reader {
    w: Vec<OsString>,
    at: usize,
    acts: bool,
    depth: bool,
    delete: bool,
    prune: bool,
    /// Something was asked before a -delete.
    asks: bool,
    one_disk: bool,
    follow: bool,
    least: usize,
    most: Option<usize>,
    many: Vec<Batch>,
    names: Option<Names>,
    deep: usize,
}

struct Batch {
    cmd: Vec<Vec<u8>>,
    held: Vec<OsString>,
    size: usize,
}

type Said<T> = Result<T, String>;

impl Reader {
    fn now(&self) -> &[u8] {
        self.w.get(self.at).map_or(b"", |w| bytes(w))
    }

    fn any(&mut self) -> Said<X> {
        self.deep += 1;
        if self.deep > 1000 {
            return Err("too many ( inside each other".into());
        }
        let mut a = self.or()?;
        while self.now() == b"," {
            self.at += 1;
            a = X::Both(Box::new(a), Box::new(self.or()?));
        }
        self.deep -= 1;
        Ok(a)
    }

    fn or(&mut self) -> Said<X> {
        let mut a = self.and()?;
        while matches!(self.now(), b"-o" | b"-or") {
            self.at += 1;
            a = X::Or(Box::new(a), Box::new(self.and()?));
        }
        Ok(a)
    }

    fn and(&mut self) -> Said<X> {
        let mut a = self.one()?;
        loop {
            if self.at >= self.w.len() || matches!(self.now(), b"-o" | b"-or" | b"," | b")") {
                return Ok(a);
            }
            if matches!(self.now(), b"-a" | b"-and") {
                self.at += 1;
            }
            a = X::And(Box::new(a), Box::new(self.one()?));
        }
    }

    fn one(&mut self) -> Said<X> {
        let Some(w) = self.w.get(self.at) else { return Err("something is missing at the end".into()) };
        let w = bytes(w).to_vec();
        self.at += 1;
        let acts = matches!(&w[..], b"-print" | b"-print0" | b"-exec" | b"-ok" | b"-delete");
        self.acts |= acts;
        if !acts && !matches!(&w[..], b"(" | b")" | b"!" | b"-not" | b"-depth" | b"-xdev" | b"-mount" | b"-maxdepth" | b"-mindepth" | b"-follow" | b"-true") {
            self.asks = true;
        }
        match &w[..] {
            b"(" => {
                let x = self.any()?;
                if self.now() != b")" {
                    return Err("a ( without )".into());
                }
                self.at += 1;
                return Ok(x);
            }
            b"!" | b"-not" => {
                // each ! goes one deeper, as ( does
                self.deep += 1;
                if self.deep > 1000 {
                    return Err("too many ! after each other".into());
                }
                let x = self.one()?;
                self.deep -= 1;
                return Ok(X::Not(Box::new(x)));
            }
            b"-exec" | b"-ok" => {
                let mut v: Vec<Vec<u8>> = Vec::new();
                loop {
                    let Some(a) = self.w.get(self.at) else { return Err(format!("{} without its ;", shown(&w))) };
                    self.at += 1;
                    let a = bytes(a).to_vec();
                    if a == b";" {
                        break;
                    }
                    if a == b"+" && w == b"-exec" && v.last().is_some_and(|l| l == b"{}") {
                        v.pop();
                        if v.is_empty() {
                            return Err("-exec needs a command".into());
                        }
                        if v.iter().any(|a| crate::regex::find(a, b"{}").is_some()) {
                            return Err("only one {} with -exec ... +".into());
                        }
                        self.many.push(Batch { cmd: v, held: Vec::new(), size: 0 });
                        return Ok(X::Many(self.many.len() - 1));
                    }
                    v.push(a);
                }
                if v.is_empty() {
                    return Err(format!("{} needs a command", shown(&w)));
                }
                return Ok(X::Exec(v, w == b"-ok"));
            }
            _ => {}
        }
        let flag = match &w[..] {
            b"-print" => X::Print(b'\n'),
            b"-print0" => X::Print(0),
            b"-prune" => {
                self.prune = true;
                X::Prune
            }
            b"-delete" => {
                self.delete = true;
                self.depth = true;
                X::Delete
            }
            b"-quit" => X::Quit,
            b"-depth" => {
                self.depth = true;
                X::True
            }
            b"-xdev" | b"-mount" => {
                self.one_disk = true;
                X::True
            }
            b"-follow" => {
                self.follow = true;
                X::True
            }
            b"-true" => X::True,
            b"-false" => X::False,
            b"-empty" => X::Empty,
            b"-nouser" => X::NoUser,
            b"-nogroup" => X::NoGroup,
            b"-readable" => X::May(4),
            b"-writable" => X::May(2),
            b"-executable" => X::May(1),
            _ => return self.with(&w),
        };
        Ok(flag)
    }

    /// Those that take a word after them.
    fn with(&mut self, w: &[u8]) -> Said<X> {
        const TAKES: [&[u8]; 27] = [
            b"-name", b"-iname", b"-path", b"-wholename", b"-ipath", b"-lname", b"-ilname", b"-regex", b"-iregex", b"-type", b"-perm", b"-mtime", b"-atime", b"-ctime", b"-mmin", b"-amin", b"-cmin", b"-newer", b"-size", b"-links", b"-inum", b"-user",
            b"-group", b"-samefile", b"-maxdepth", b"-mindepth", b"-newermt",
        ];
        if !TAKES.contains(&w) {
            return Err(format!("'{}' is not known here", shown(w)));
        }
        let Some(a) = self.w.get(self.at).cloned() else { return Err(format!("{} needs a value", shown(w))) };
        self.at += 1;
        let v = bytes(&a);
        let wrong = || format!("{}: not a value for it: '{}'", shown(w), shown(v));
        let count = || Count::read(v).ok_or_else(wrong);
        Ok(match w {
            b"-name" => X::Name(Glob::new(v, false)),
            b"-iname" => X::Name(Glob::new(v, true)),
            b"-path" | b"-wholename" => X::Path(Glob::new(v, false)),
            b"-ipath" => X::Path(Glob::new(v, true)),
            b"-lname" => X::Link(Glob::new(v, false)),
            b"-ilname" => X::Link(Glob::new(v, true)),
            b"-regex" | b"-iregex" => X::Regex(RefCell::new(Regex::new(v, How { fold: w == b"-iregex", whole: true, ..How::default() }).map_err(|e| format!("the pattern '{}': {e}", shown(v)))?)),
            b"-type" => {
                let mut k = Vec::new();
                for c in v.split(|c| *c == b',') {
                    k.push(match c {
                        b"f" => 0o100_000,
                        b"d" => 0o040_000,
                        b"l" => 0o120_000,
                        b"b" => 0o060_000,
                        b"c" => 0o020_000,
                        b"p" => 0o010_000,
                        b"s" => 0o140_000,
                        _ => return Err(wrong()),
                    });
                }
                X::Type(k)
            }
            b"-perm" => {
                let (k, m) = match v.first() {
                    Some(b'-') => (b'-', &v[1..]),
                    Some(b'/') => (b'/', &v[1..]),
                    // BusyBox's and the old way to write /
                    Some(b'+') if v.get(1).is_some_and(u8::is_ascii_digit) => (b'/', &v[1..]),
                    _ => (b'=', v),
                };
                X::Perm(k, Mode::read(m).ok_or_else(wrong)?.on(0, false, 0))
            }
            b"-mtime" | b"-atime" | b"-ctime" => X::Age(w[1], count()?, 86_400),
            b"-mmin" | b"-amin" | b"-cmin" => X::Age(w[1], count()?, 60),
            b"-newer" | b"-samefile" => {
                let st = Dir::HERE.stat(&a, w == b"-samefile" || !self.follow).or_else(|_| Dir::HERE.stat(&a, false)).map_err(|e| format!("{}: {}", shown(v), why(&e)))?;
                if w == b"-newer" {
                    X::Newer(st.mtime)
                } else {
                    X::Same(st.id())
                }
            }
            b"-newermt" => {
                let (s, n) = crate::time::read(v, &crate::time::Clock::here(), crate::time::now()).ok_or_else(wrong)?;
                X::Newer(Time { sec: s, nsec: i64::from(n) })
            }
            b"-size" => {
                let (n, by) = match v.last() {
                    Some(b'c') => (&v[..v.len() - 1], 1),
                    Some(b'w') => (&v[..v.len() - 1], 2),
                    Some(b'b') => (&v[..v.len() - 1], 512),
                    Some(b'k') => (&v[..v.len() - 1], 1 << 10),
                    Some(b'M') => (&v[..v.len() - 1], 1 << 20),
                    Some(b'G') => (&v[..v.len() - 1], 1 << 30),
                    _ => (v, 512),
                };
                X::Size(Count::read(n).ok_or_else(wrong)?, by)
            }
            b"-links" => X::Links(count()?),
            b"-inum" => X::Ino(count()?),
            b"-user" => X::User(self.names.get_or_insert_with(Names::read).uid(v).ok_or_else(|| format!("no such person: '{}'", shown(v)))?),
            b"-group" => X::Group(self.names.get_or_insert_with(Names::read).gid(v).ok_or_else(|| format!("no such group: '{}'", shown(v)))?),
            _ => {
                let n = std::str::from_utf8(v).ok().and_then(|v| v.parse().ok()).ok_or_else(wrong)?;
                if w == b"-maxdepth" {
                    self.most = Some(n);
                } else {
                    self.least = n;
                }
                X::True
            }
        })
    }
}

struct Find {
    x: X,
    r: Reader,
    now: (i64, u32),
    out: Out,
    tty: bool,
    code: i32,
    top: u64,
    /// Said by what was asked of the one looked at now.
    prune: bool,
    quit: bool,
    gone: bool,
}

impl Find {
    fn fail(&mut self, path: &[u8], e: &str) {
        self.code = 1;
        self.out.flush();
        say("find", &format!("{}: {e}", shown(path)));
    }

    fn ask(&mut self, x: &X, m: &Met) -> bool {
        let st: &Stat = m.st;
        match x {
            X::True => true,
            X::False => false,
            X::Not(a) => !self.ask(a, m),
            X::And(a, b) => self.ask(a, m) && !self.quit && self.ask(b, m),
            X::Or(a, b) => self.ask(a, m) || !self.quit && self.ask(b, m),
            X::Both(a, b) => {
                self.ask(a, m);
                !self.quit && self.ask(b, m)
            }
            X::Name(g) => g.is(if m.depth == 0 { last_name(m.path) } else { bytes(m.name) }),
            X::Path(g) => g.is(m.path),
            X::Link(g) => st.is_link() && m.dir.read_link(m.name).is_ok_and(|t| g.is(bytes(&t))),
            X::Regex(r) => match r.borrow_mut().is_match(m.path) {
                Ok(y) => y,
                Err(e) => {
                    self.fail(m.path, &e);
                    false
                }
            },
            X::Type(k) => k.contains(&st.kind()),
            X::Perm(k, p) => match k {
                b'-' => st.rights() & p == *p,
                b'/' => *p == 0 || st.rights() & p != 0,
                _ => st.rights() == *p,
            },
            X::Age(k, n, by) => {
                let t = match k {
                    b'a' => st.atime,
                    b'c' => st.ctime,
                    _ => st.mtime,
                };
                // a part of a second not yet over counts as gone by no more than it is
                let mut secs = self.now.0 - t.sec;
                if i64::from(self.now.1) < t.nsec {
                    secs -= 1;
                }
                n.age(secs, *by)
            }
            X::Newer(t) => (st.mtime.sec, st.mtime.nsec) > (t.sec, t.nsec),
            X::Size(n, by) => n.is(st.size.div_ceil(*by)),
            X::Links(n) => n.is(st.nlink),
            X::Ino(n) => n.is(st.ino),
            X::User(u) => st.uid == *u,
            X::Group(g) => st.gid == *g,
            X::NoUser => self.r.names.get_or_insert_with(Names::read).person(st.uid).is_none(),
            X::NoGroup => self.r.names.get_or_insert_with(Names::read).group(st.gid).is_none(),
            X::Same(id) => st.id() == *id,
            X::Empty => {
                if st.is_file() {
                    return st.size == 0;
                }
                if !st.is_dir() {
                    return false;
                }
                match m.dir.open_dir(m.name, true).and_then(|d| {
                    let mut v = Vec::new();
                    while v.is_empty() && d.read(&mut v)? {}
                    Ok(v.is_empty())
                }) {
                    Ok(y) => y,
                    Err(e) => {
                        self.fail(m.path, &why(&e));
                        false
                    }
                }
            }
            X::May(k) => m.dir.may(m.name, *k),
            X::Prune => {
                self.prune = true;
                true
            }
            X::Print(end) => {
                // on a screen a name says nothing to the terminal but its letters
                if self.tty && *end != 0 {
                    self.out.put(&plain(m.path));
                } else {
                    self.out.put(m.path);
                }
                self.out.put(&[*end]);
                if self.tty {
                    self.out.flush();
                }
                true
            }
            X::Exec(c, first) => {
                self.out.flush();
                let v: Vec<OsString> = c.iter().map(|a| os(&replaced(a, b"{}", m.path))).collect();
                if *first && !ask("find", &format!("run {}?", v.iter().map(|a| shown(bytes(a))).collect::<Vec<_>>().join(" "))) {
                    return false;
                }
                match Command::new(&v[0]).args(&v[1..]).status() {
                    Ok(s) => s.success(),
                    Err(e) => {
                        self.fail(bytes(&v[0]), &why(&e));
                        false
                    }
                }
            }
            X::Many(i) => {
                let b = &mut self.r.many[*i];
                b.size += m.path.len() + 1;
                b.held.push(os(m.path));
                if b.size >= ROOM - 8192 {
                    self.many(*i);
                }
                true
            }
            X::Delete => {
                if m.depth == 0 && matches!(m.path, b"." | b"./") {
                    return true;
                }
                match m.dir.remove(m.name, st.is_dir()) {
                    Ok(()) => {
                        self.gone = true;
                        true
                    }
                    Err(e) => {
                        self.fail(m.path, &format!("not removed: {}", why(&e)));
                        false
                    }
                }
            }
            X::Quit => {
                self.quit = true;
                true
            }
        }
    }

    fn many(&mut self, i: usize) {
        self.out.flush();
        let b = &mut self.r.many[i];
        if b.held.is_empty() {
            return;
        }
        b.size = 0;
        let names = std::mem::take(&mut b.held);
        let c: Vec<OsString> = b.cmd.iter().map(|c| os(c)).collect();
        match Command::new(&c[0]).args(&c[1..]).args(names).status() {
            Ok(s) if s.success() => {}
            Ok(_) => self.code = 1,
            Err(e) => self.fail(bytes(&c[0]), &why(&e)),
        }
    }

    /// Asks all of it of this one; false when the walk is to end.
    fn look(&mut self, m: &Met) -> bool {
        self.prune = false;
        self.gone = false;
        if m.depth >= self.r.least {
            let x = std::mem::replace(&mut self.x, X::True);
            self.ask(&x, m);
            self.x = x;
        }
        !self.quit
    }

    fn after(&self) -> Go {
        if self.r.delete && !self.gone {
            Go::Kept
        } else {
            Go::On
        }
    }
}

impl Visit for Find {
    fn enter(&mut self, m: &Met) -> Go {
        if m.depth == 0 {
            self.top = m.st.dev;
        }
        let into = m.st.is_dir() && self.r.most.is_none_or(|n| m.depth < n) && !(self.r.one_disk && m.st.dev != self.top);
        if into && self.r.depth {
            return Go::In;
        }
        if !self.look(m) {
            return Go::Stop;
        }
        if into && !self.prune {
            return Go::In;
        }
        self.after()
    }

    fn leave(&mut self, m: &Met, _: bool) -> Go {
        if !self.r.depth {
            return Go::On;
        }
        if !self.look(m) {
            return Go::Stop;
        }
        self.after()
    }

    fn trouble(&mut self, path: &[u8], at: At, e: io::Error) {
        let s = if at == At::Round { "a link leads back into a folder being walked: not followed".to_string() } else { why(&e) };
        self.fail(path, &s);
    }

    fn takes_away(&self) -> bool {
        self.r.delete
    }
}

fn replaced(s: &[u8], what: &[u8], with: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    let mut rest = s;
    while let Some(i) = crate::regex::find(rest, what) {
        v.extend_from_slice(&rest[..i]);
        v.extend_from_slice(with);
        rest = &rest[i + what.len()..];
    }
    v.extend_from_slice(rest);
    v
}

pub fn find(args: &[OsString]) -> Result<i32, i32> {
    // -H -L -P stand first, then the places, then what is asked: a word that begins with - or is ( ) ! ,
    let mut links = Links::Never;
    let mut i = 0;
    while let Some(a) = args.get(i) {
        match bytes(a) {
            b"-H" => links = Links::First,
            b"-L" => links = Links::Always,
            b"-P" => links = Links::Never,
            b"--th" => set_thai(),
            b"--help" => {
                options("find", &args[i..args.len().min(i + 2)], &Spec { short: "", long: &[], first: true })?;
            }
            b"--" => {
                i += 1;
                break;
            }
            _ => break,
        }
        i += 1;
    }
    let from = i;
    while args.get(i).is_some_and(|a| !(bytes(a).starts_with(b"-") && a.len() > 1 || matches!(bytes(a), b"(" | b")" | b"!" | b","))) {
        i += 1;
    }
    let mut tops: Vec<OsString> = args[from..i].to_vec();
    if tops.is_empty() {
        tops.push(".".into());
    }
    let mut r = Reader { w: args[i..].to_vec(), ..Reader::default() };
    let x = if r.w.is_empty() {
        X::True
    } else {
        let wrong = |e: String| usage("find", &e, &e);
        let x = r.any().map_err(wrong)?;
        if r.at < r.w.len() {
            return Err(wrong(format!("'{}' does not belong here", shown(r.now()))));
        }
        x
    };
    if r.delete && r.prune {
        // by -delete a folder is looked at after what is in it: what -prune should keep would be gone
        say("find", "-delete looks into a folder first, so -prune would keep nothing: use ! -path instead");
        return Ok(2);
    }
    if r.follow {
        links = Links::Always;
    }
    let x = if r.acts { x } else { X::And(Box::new(x), Box::new(X::Print(b'\n'))) };
    let root = at::Dir::HERE.stat(OsStr::new("/"), true).map(|s| s.id()).ok();
    let mut f = Find { x, r, now: crate::time::now(), out: Out::new("find"), tty: io::stdout().is_terminal(), code: 0, top: 0, prune: false, quit: false, gone: false };
    for t in &tops {
        if f.r.delete && !f.r.asks && root.is_some() && Dir::HERE.stat(t, true).map(|s| s.id()).ok() == root {
            say("find", "all of / is never removed");
            f.code = 1;
            continue;
        }
        walk(t, links, &mut f);
        if f.quit {
            break;
        }
    }
    for i in 0..f.r.many.len() {
        f.many(i);
    }
    let code = f.code;
    Ok(f.out.done(code))
}

// ---- xargs

struct Items {
    from: std::fs::File,
    held: Vec<u8>,
    at: usize,
    ended: bool,
    /// One byte between them, and nothing else means anything.
    by: Option<u8>,
    /// A line is one item (-I).
    lines: bool,
    stop: Option<Vec<u8>>,
}

impl Items {
    fn byte(&mut self) -> io::Result<Option<u8>> {
        while self.at == self.held.len() && !self.ended {
            self.held.resize(64 * 1024, 0);
            let n = super::read::piece(&mut self.from, &mut self.held)?;
            self.held.truncate(n);
            self.at = 0;
            self.ended = n == 0;
        }
        let b = self.held.get(self.at).copied();
        self.at += usize::from(b.is_some());
        Ok(b)
    }

    /// The next one, and whether a line ended with it.
    fn next(&mut self) -> Result<Option<(Vec<u8>, bool)>, String> {
        let mut v = Vec::new();
        let mut any = false;
        let mut quote = 0u8;
        let line;
        loop {
            let b = self.byte().map_err(|e| why(&e))?;
            if let Some(sep) = self.by {
                match b {
                    Some(b) if b != sep => {
                        v.push(b);
                        any = true;
                    }
                    Some(_) => return Ok(Some((v, true))),
                    None => return Ok(any.then_some((v, true))),
                }
                continue;
            }
            match b {
                None if quote != 0 => return Err(format!("a {} without its end", char::from(quote))),
                None => {
                    line = true;
                    break;
                }
                Some(b'\n') if quote != 0 => return Err(format!("a {} without its end on the line", char::from(quote))),
                Some(b) if quote != 0 => {
                    if b == quote {
                        quote = 0;
                    } else {
                        v.push(b);
                    }
                }
                Some(b'\n') => {
                    if any {
                        line = true;
                        break;
                    }
                }
                Some(b' ' | b'\t') if !self.lines || !any => {
                    if any {
                        line = false;
                        break;
                    }
                }
                Some(b @ (b'"' | b'\'')) => {
                    quote = b;
                    any = true;
                }
                Some(b'\\') => {
                    any = true;
                    match self.byte().map_err(|e| why(&e))? {
                        Some(b) => v.push(b),
                        None => return Err("a \\ with nothing after it".into()),
                    }
                }
                Some(b) => {
                    v.push(b);
                    any = true;
                }
            }
            if v.len() > 1 << 20 {
                return Err("one of them is longer than any command takes".into());
            }
        }
        if !any || self.stop.as_ref() == Some(&v) {
            self.ended = true;
            self.held.clear();
            self.at = 0;
            return Ok(None);
        }
        Ok(Some((v, line)))
    }
}

struct Runs {
    most: usize,
    going: usize,
    tell: std::sync::mpsc::Sender<i32>,
    hear: std::sync::mpsc::Receiver<i32>,
    show: bool,
    ask: bool,
    tty: bool,
    code: i32,
    stop: bool,
}

impl Runs {
    fn wait(&mut self) {
        let Ok(c) = self.hear.recv() else { return };
        self.going -= 1;
        // a command that says 255 stops it all; the rest is remembered
        let (code, stop) = match c {
            0 => (0, false),
            255 => (124, true),
            256.. => (125, true),
            _ => (123, false),
        };
        if stop && !self.stop {
            say("xargs", if code == 124 { "the command ended with 255: stopped" } else { "the command was killed: stopped" });
        }
        self.stop |= stop;
        self.code = self.code.max(code);
    }

    fn run(&mut self, c: &[Vec<u8>]) {
        if self.show || self.ask {
            let s = c.iter().map(|a| shown(a)).collect::<Vec<_>>().join(" ");
            if self.ask {
                eprint!("{s}?...");
                let mut a = [0u8; 256];
                let n = std::fs::File::open("/dev/tty").and_then(|mut t| t.read(&mut a)).unwrap_or(0);
                if !matches!(a[..n].first(), Some(b'y' | b'Y')) {
                    return;
                }
            } else {
                eprintln!("{s}");
            }
        }
        while self.going >= self.most {
            self.wait();
        }
        if self.stop {
            return;
        }
        let v: Vec<OsString> = c.iter().map(|a| os(a)).collect();
        let stdin = if self.tty { std::fs::File::open("/dev/tty").map_or_else(|_| Stdio::null(), Stdio::from) } else { Stdio::null() };
        match Command::new(&v[0]).args(&v[1..]).stdin(stdin).spawn() {
            Ok(mut k) => {
                self.going += 1;
                let tell = self.tell.clone();
                let mut wait = move || {
                    use std::os::unix::process::ExitStatusExt;
                    let c = k.wait().map_or(1, |s| s.code().unwrap_or_else(|| 256 + s.signal().unwrap_or(0)));
                    let _ = tell.send(c);
                };
                if self.most == 1 {
                    wait();
                    self.wait();
                } else {
                    std::thread::spawn(wait);
                }
            }
            Err(e) => {
                say_of("xargs", &c[0], &e);
                self.code = if e.kind() == io::ErrorKind::NotFound { 127 } else { 126 };
                self.stop = true;
            }
        }
    }
}

pub fn xargs(args: &[OsString]) -> Result<i32, i32> {
    let long = &[
        ("null", '0'),
        ("arg-file=", 'a'),
        ("delimiter=", 'd'),
        ("max-args=", 'n'),
        ("max-lines=", 'L'),
        ("max-chars=", 's'),
        ("max-procs=", 'P'),
        ("replace=", 'I'),
        ("no-run-if-empty", 'r'),
        ("verbose", 't'),
        ("interactive", 'p'),
        ("open-tty", 'o'),
        ("exit", 'x'),
    ];
    let p = options("xargs", args, &Spec { short: "0a:d:n:L:s:P:I:E:rtpox", long, first: true })?;
    let num = |c: char| -> Result<Option<usize>, i32> {
        p.value(c).map_or(Ok(None), |v| {
            std::str::from_utf8(v).ok().and_then(|v| v.parse().ok()).filter(|n| *n > 0 || c == 'P').map(Some).ok_or_else(|| {
                say("xargs", &format!("-{c}: not a number above 0: '{}'", shown(v)));
                1
            })
        })
    };
    let (most, lines, procs) = (num('n')?, num('L')?, num('P')?.unwrap_or(1));
    let size = num('s')?;
    let room = size.unwrap_or(ROOM).min(ROOM);
    let by = match p.last_of("0d") {
        Some('0') => Some(0),
        Some(_) => match p.value('d').unwrap_or_default() {
            [c] => Some(*c),
            b"\\n" => Some(b'\n'),
            b"\\t" => Some(b'\t'),
            b"\\0" => Some(0),
            v => {
                say("xargs", &format!("the separator is one byte, not '{}'", shown(v)));
                return Ok(1);
            }
        },
        None => None,
    };
    let from = match p.value('a') {
        None => stdin_raw(),
        Some(f) => super::read::open(&os(f)).map_err(|e| {
            say_of("xargs", f, &e);
            1
        })?,
    };
    let place = p.value('I').map(<[u8]>::to_vec);
    if place.as_ref().is_some_and(Vec::is_empty) {
        return Err(usage("xargs", "-I needs what it stands for", "-I ต้องบอกคำที่จะแทน"));
    }
    let mut cmd: Vec<Vec<u8>> = p.rest.iter().map(|a| bytes(a).to_vec()).collect();
    if cmd.is_empty() {
        cmd.push(b"echo".to_vec());
    }
    let mut items = Items { from, held: Vec::new(), at: 0, ended: false, by, lines: place.is_some(), stop: p.value('E').filter(|e| !e.is_empty()).map(<[u8]>::to_vec) };
    let (tell, hear) = std::sync::mpsc::channel();
    // 0: as many as there are
    let mut r = Runs { most: if procs == 0 { 1000 } else { procs }, going: 0, tell, hear, show: p.has('t'), ask: p.has('p'), tty: p.has('o'), code: 0, stop: false };
    let own: usize = cmd.iter().map(|a| a.len() + 1).sum();
    let (mut v, mut long, mut ends, mut ran) = (cmd.clone(), own, 0, false);
    let mut code = 0;
    while !r.stop {
        let (item, line) = match items.next() {
            Ok(Some(i)) => i,
            Ok(None) => break,
            Err(e) => {
                say("xargs", &e);
                code = 1;
                break;
            }
        };
        if let Some(w) = &place {
            let c: Vec<Vec<u8>> = cmd.iter().map(|a| replaced(a, w, &item)).collect();
            if c.iter().map(|a| a.len() + 1).sum::<usize>() > room {
                say("xargs", "a command would be too long");
                code = 1;
                break;
            }
            ran = true;
            r.run(&c);
            continue;
        }
        if long + item.len() + 1 > room {
            if v.len() == cmd.len() || p.has('x') && (most.is_some() || lines.is_some()) {
                say("xargs", "a command would be too long");
                code = 1;
                break;
            }
            ran = true;
            r.run(&v);
            v.truncate(cmd.len());
            (long, ends) = (own, 0);
            if long + item.len() + 1 > room {
                say("xargs", "one of them is too long for a command");
                code = 1;
                break;
            }
        }
        long += item.len() + 1;
        v.push(item);
        ends += usize::from(line);
        if most.is_some_and(|m| v.len() - cmd.len() >= m) || lines.is_some_and(|l| ends >= l) {
            ran = true;
            r.run(&v);
            v.truncate(cmd.len());
            (long, ends) = (own, 0);
        }
    }
    if !r.stop && code == 0 && (v.len() > cmd.len() || !ran && !p.has('r') && place.is_none()) {
        r.run(&v);
    }
    while r.going > 0 {
        r.wait();
    }
    Ok(code.max(r.code))
}
