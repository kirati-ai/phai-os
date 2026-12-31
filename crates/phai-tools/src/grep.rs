//! `grep`, `egrep`, `fgrep`: the lines a pattern is in.

use super::read::open;
use super::text::Lines;
use super::walk::{walk, At, Go, Links, Met, Visit};
use crate::regex::{next, How, Regex};
use crate::util::*;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{self, Read};

struct Grep {
    p: Parsed,
    patterns: Vec<Regex>,
    names: bool,
    max: u64,
    before: usize,
    after: usize,
    found: bool,
    failed: bool,
    /// A line was written before, by this file or another: `--` stands between two that are not next to each other.
    said: bool,
    out: Out,
}

impl Grep {
    fn fail(&mut self, path: &[u8], e: &str) {
        self.failed = true;
        if !self.p.has('s') {
            self.out.flush();
            say(CMD, &format!("{}: {e}", shown(path)));
        }
    }

    fn has(&mut self, line: &[u8]) -> Result<bool, String> {
        for r in &mut self.patterns {
            if r.is_match(line)? {
                return Ok(!self.p.has('v'));
            }
        }
        Ok(self.p.has('v'))
    }

    fn head(&mut self, name: &[u8], n: u64, sep: &[u8]) {
        if self.names {
            self.out.put(name);
            self.out.put(sep);
        }
        if self.p.has('n') {
            self.out.put(n.to_string().as_bytes());
            self.out.put(sep);
        }
    }

    /// Only what matched, each on a line.
    fn parts(&mut self, name: &[u8], n: u64, line: &[u8]) -> Result<(), String> {
        let mut at = 0;
        while at <= line.len() {
            let mut best: Option<(usize, usize)> = None;
            for r in &mut self.patterns {
                if let Some((a, b)) = r.find(line, at, true)?.and_then(|m| m[0]) {
                    if best.is_none_or(|(x, y)| a < x || a == x && b > y) {
                        best = Some((a, b));
                    }
                }
            }
            let Some((a, b)) = best else { break };
            if b == a {
                if a >= line.len() {
                    break;
                }
                at = a + next(&line[a..]).1;
                continue;
            }
            self.head(name, n, b":");
            self.out.line(&line[a..b]);
            at = b;
        }
        Ok(())
    }

    fn file(&mut self, h: std::fs::File, name: &[u8]) -> bool {
        let quiet = self.p.has('q');
        let lists = self.p.last_of("lL");
        let count = self.p.has('c');
        let mut from = Lines::new(h, b'\n');
        let mut line = Vec::new();
        let (mut n, mut hits) = (0u64, 0u64);
        let mut held: VecDeque<(u64, Vec<u8>)> = VecDeque::new();
        let mut follow = 0;
        let mut last = 0u64;
        while hits < self.max || follow > 0 {
            match from.next(&mut line) {
                Ok(true) => {}
                Ok(false) => break,
                Err(e) => {
                    self.fail(name, &why(&e));
                    break;
                }
            }
            n += 1;
            let hit = hits < self.max
                && match self.has(&line) {
                    Ok(h) => h,
                    Err(e) => {
                        self.fail(name, &e);
                        break;
                    }
                };
            if hit {
                hits += 1;
                self.found = true;
                if quiet {
                    // found: nothing more is needed, whatever else went wrong
                    std::process::exit(0);
                }
                if lists.is_some() {
                    break;
                }
                if count {
                    continue;
                }
                if (self.before > 0 || self.after > 0) && self.said && last + 1 < held.front().map_or(n, |h| h.0) {
                    self.out.put(b"--\n");
                }
                for (k, l) in std::mem::take(&mut held) {
                    self.head(name, k, b"-");
                    self.out.line(&l);
                }
                if self.p.has('o') {
                    if !self.p.has('v') {
                        if let Err(e) = self.parts(name, n, &line) {
                            self.fail(name, &e);
                            break;
                        }
                    }
                } else {
                    self.head(name, n, b":");
                    self.out.line(&line);
                }
                self.said = true;
                last = n;
                follow = self.after;
            } else if count || lists.is_some() || self.p.has('o') {
            } else if follow > 0 {
                follow -= 1;
                self.head(name, n, b"-");
                self.out.line(&line);
                last = n;
            } else if self.before > 0 {
                if held.len() == self.before {
                    held.pop_front();
                }
                held.push_back((n, std::mem::take(&mut line)));
            }
        }
        match lists {
            Some('l') if hits > 0 => self.out.line(name),
            Some('L') if hits == 0 => self.out.line(name),
            None if count => {
                if self.names {
                    self.out.put(name);
                    self.out.put(b":");
                }
                self.out.line(hits.to_string().as_bytes());
            }
            _ => {}
        }
        hits > 0
    }
}

struct Tree<'a>(&'a mut Grep);

impl Visit for Tree<'_> {
    fn enter(&mut self, m: &Met) -> Go {
        if m.st.is_dir() {
            return Go::In;
        }
        // of what is met in a tree only files are read: a device or a pipe would never end
        if m.st.is_file() || m.depth == 0 {
            match m.dir.open(m.name, phai_sys::at::O_RDONLY | phai_sys::at::O_NOCTTY, 0) {
                Ok(h) => {
                    let p = m.path.strip_prefix(b"./").filter(|_| self.0.p.rest.is_empty()).unwrap_or(m.path).to_vec();
                    self.0.file(h, &p);
                }
                Err(e) => self.0.fail(m.path, &why(&e)),
            }
        }
        Go::On
    }
    fn trouble(&mut self, path: &[u8], _: At, e: io::Error) {
        self.0.fail(path, &why(&e));
    }
}

const CMD: &str = "grep";

pub fn run(args: &[OsString]) -> Result<i32, i32> {
    grep(args, None)
}
pub fn egrep(args: &[OsString]) -> Result<i32, i32> {
    grep(args, Some('E'))
}
pub fn fgrep(args: &[OsString]) -> Result<i32, i32> {
    grep(args, Some('F'))
}

fn grep(args: &[OsString], kind: Option<char>) -> Result<i32, i32> {
    let long = &[
        ("with-filename", 'H'),
        ("no-filename", 'h'),
        ("line-number", 'n'),
        ("files-with-matches", 'l'),
        ("files-without-match", 'L'),
        ("count", 'c'),
        ("only-matching", 'o'),
        ("quiet", 'q'),
        ("silent", 'q'),
        ("invert-match", 'v'),
        ("no-messages", 's'),
        ("recursive", 'r'),
        ("dereference-recursive", 'R'),
        ("ignore-case", 'i'),
        ("word-regexp", 'w'),
        ("line-regexp", 'x'),
        ("fixed-strings", 'F'),
        ("extended-regexp", 'E'),
        ("basic-regexp", 'G'),
        ("max-count=", 'm'),
        ("after-context=", 'A'),
        ("before-context=", 'B'),
        ("context=", 'C'),
        ("regexp=", 'e'),
        ("file=", 'f'),
        ("text", 'a'),
        // the words are never coloured; asked for by many an alias, so taken and passed by
        ("color?", '-'),
        ("colour?", '-'),
    ];
    let mut p = options("grep", args, &Spec { short: "HhnlLcoqvsrRiywxFEGam:A:B:C:e:f:", long, first: false })?;
    let mut text: Vec<Vec<u8>> = Vec::new();
    let split = |t: &[u8]| t.split(|&b| b == b'\n').map(<[u8]>::to_vec).collect::<Vec<_>>();
    for (c, v) in &p.opts {
        match c {
            'e' => text.extend(split(v)),
            'f' => {
                let mut b = Vec::new();
                if let Err(e) = open(&os(v)).and_then(|mut h| h.read_to_end(&mut b)) {
                    say_of(CMD, v, &e);
                    return Ok(2);
                }
                // an empty file is no pattern at all, and nothing matches
                if !b.is_empty() {
                    text.extend(split(b.strip_suffix(b"\n").unwrap_or(&b)));
                }
            }
            _ => {}
        }
    }
    if p.last_of("ef").is_none() {
        if p.rest.is_empty() {
            return Err(missing(CMD));
        }
        text = split(bytes(&p.rest.remove(0)));
    }
    let kind = p.last_of("EFG").or(kind);
    let how = How { ere: kind == Some('E'), literal: kind == Some('F'), fold: p.last_of("iy").is_some(), whole: p.has('x'), words: p.has('w'), lines: false };
    let mut patterns = Vec::new();
    for t in &text {
        match Regex::new(t, how) {
            Ok(r) => patterns.push(r),
            Err(e) => {
                say(CMD, &format!("the pattern '{}': {e}", shown(t)));
                return Ok(2);
            }
        }
    }
    let num = |c: char| -> Result<Option<u64>, i32> {
        p.value(c).map_or(Ok(None), |v| {
            std::str::from_utf8(v).ok().and_then(|v| v.parse().ok()).map(Some).ok_or_else(|| {
                say(CMD, &format!("not a number: '{}'", shown(v)));
                2
            })
        })
    };
    let both = num('C')?.unwrap_or(0);
    let (after, before, max) = (num('A')?.unwrap_or(both) as usize, num('B')?.unwrap_or(both) as usize, num('m')?.unwrap_or(u64::MAX));
    let deep = p.last_of("rR");
    let files = p.rest.clone();
    let names = match p.last_of("Hh") {
        Some(c) => c == 'H',
        None => files.len() > 1 || deep.is_some(),
    };
    let mut g = Grep { p, patterns, names, max, before, after, found: false, failed: false, said: false, out: Out::new(CMD) };
    let mut without = false;
    if let (true, Some(_)) = (files.is_empty(), deep) {
        walk(std::ffi::OsStr::new("."), Links::First, &mut Tree(&mut g));
    } else if files.is_empty() {
        without |= !g.file(stdin_raw(), b"(standard input)");
    }
    for f in &files {
        if deep.is_some() && f != "-" {
            walk(f, if deep == Some('R') { Links::Always } else { Links::First }, &mut Tree(&mut g));
            continue;
        }
        match open(f) {
            Ok(h) => {
                let name = if f == "-" { b"(standard input)".to_vec() } else { bytes(f).to_vec() };
                without |= !g.file(h, &name);
            }
            Err(e) => g.fail(bytes(f), &why(&e)),
        }
    }
    let ok = if g.p.last_of("lL") == Some('L') { without } else { g.found };
    let code = if g.failed { 2 } else { i32::from(!ok) };
    Ok(g.out.done(code))
}
