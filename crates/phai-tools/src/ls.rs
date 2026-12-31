//! `ls`. To a pipe names go out as their bytes are, one a line, as POSIX has it; on a terminal what would move its caret is
//! `?`, and Thai stands in the columns it takes.

use crate::modes;
use crate::names::Names;
use crate::time::{self, Clock};
use crate::util::*;
use crate::walk::{names, Trail};
use phai_sys::at::{self, Dir, Stat, Time};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, IsTerminal};

const HERE: Dir = Dir::HERE;

#[derive(Clone, Copy, PartialEq)]
enum Form {
    One,
    Down,
    Across,
    Long,
}

struct Ls {
    p: Parsed,
    form: Form,
    sort: Option<char>,
    reverse: bool,
    dirs_first: bool,
    colour: bool,
    full: bool,
    wide: usize,
    terminal: bool,
    clock: Clock,
    now: i64,
    names: Names,
    known: (HashMap<u32, Vec<u8>>, HashMap<u32, Vec<u8>>),
    out: Out,
    code: i32,
}

struct One {
    name: Vec<u8>,
    st: Option<Stat>,
    link: Option<Vec<u8>>,
}

fn time_of(s: &Stat, which: char) -> Time {
    match which {
        'c' => s.ctime,
        'u' => s.atime,
        _ => s.mtime,
    }
}

/// Names with numbers in them in the order people count: `a2` before `a10`.
pub fn by_version(a: &[u8], b: &[u8]) -> Ordering {
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let run = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
            let (m, n) = (run(&a[i..]), run(&b[j..]));
            let bare = |s: &[u8]| s.iter().position(|&c| c != b'0').unwrap_or(s.len());
            let (x, y) = (&a[i..i + m], &b[j..j + n]);
            let (x, y) = (&x[bare(x)..], &y[bare(y)..]);
            let o = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            if o != Ordering::Equal {
                return o;
            }
            i += m;
            j += n;
        } else if a[i] != b[j] {
            return a[i].cmp(&b[j]);
        } else {
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j)).then_with(|| a.cmp(b))
}

impl Ls {
    fn show(&self, name: &[u8]) -> Vec<u8> {
        if self.terminal || self.p.has('q') {
            plain(name)
        } else {
            name.to_vec()
        }
    }

    fn fail(&mut self, path: &[u8], e: &io::Error) {
        // what was listed before is said first
        self.out.flush();
        say_of("ls", path, e);
        self.code = 1;
    }

    fn order(&self, v: &mut [One]) {
        let zero = Time { sec: 0, nsec: 0 };
        v.sort_by(|a, b| {
            let by_name = || a.name.cmp(&b.name);
            let o = match self.sort {
                Some('S') => b.st.map_or(0, |s| s.size).cmp(&a.st.map_or(0, |s| s.size)).then_with(by_name),
                Some('X') => {
                    let ext = |n: &[u8]| n.iter().rposition(|&c| c == b'.').map_or(Vec::new(), |i| n[i..].to_vec());
                    ext(&a.name).cmp(&ext(&b.name)).then_with(by_name)
                }
                Some('v') => by_version(&a.name, &b.name),
                Some(w @ ('t' | 'c' | 'u')) => {
                    let t = |x: &One| x.st.map_or(zero, |s| time_of(&s, w));
                    let (x, y) = (t(a), t(b));
                    (y.sec, y.nsec).cmp(&(x.sec, x.nsec)).then_with(by_name)
                }
                _ => by_name(),
            };
            let o = if self.reverse { o.reverse() } else { o };
            if self.dirs_first {
                let d = |x: &One| !x.st.is_some_and(|s| s.is_dir());
                return d(a).cmp(&d(b)).then(o);
            }
            o
        });
    }

    fn who(&mut self, st: &Stat) -> (Vec<u8>, Vec<u8>) {
        if self.p.has('n') {
            return (st.uid.to_string().into_bytes(), st.gid.to_string().into_bytes());
        }
        let n = &self.names;
        let u = self.known.0.entry(st.uid).or_insert_with(|| n.person_or_number(st.uid)).clone();
        let g = self.known.1.entry(st.gid).or_insert_with(|| n.group_or_number(st.gid)).clone();
        (u, g)
    }

    /// The name with what is asked round it: its number, its blocks, its colour, its mark.
    fn cell(&self, o: &One) -> (Vec<u8>, usize) {
        let mut b = Vec::new();
        if self.p.has('i') {
            b.extend_from_slice(format!("{:>7} ", o.st.map_or(0, |s| s.ino)).as_bytes());
        }
        if self.p.has('s') {
            let k = o.st.map_or(0, |s| s.blocks);
            let s = if self.p.has('h') { human(k * 512) } else { k.div_ceil(2).to_string() };
            b.extend_from_slice(format!("{s:>6} ").as_bytes());
        }
        if self.form == Form::Long {
            return (b, 0);
        }
        let mut n = b.len();
        n += self.name(o, &mut b);
        (b, n)
    }

    fn name(&self, o: &One, b: &mut Vec<u8>) -> usize {
        let shown = self.show(&o.name);
        let mut n = width(&shown);
        let colour = if self.colour { o.st.as_ref().map_or("0", colour_of) } else { "" };
        if !colour.is_empty() {
            b.extend_from_slice(format!("\x1b[{colour}m").as_bytes());
        }
        b.extend_from_slice(&shown);
        if !colour.is_empty() {
            b.extend_from_slice(b"\x1b[m");
        }
        if let (Some(m), true) = (o.st.as_ref().and_then(|s| self.mark(s)), self.form != Form::Long || !o.st.is_some_and(|s| s.is_link())) {
            b.push(m);
            n += 1;
        }
        n
    }

    fn mark(&self, s: &Stat) -> Option<u8> {
        let full = self.p.has('F');
        match s.kind() {
            at::S_IFDIR if full || self.p.has('p') => Some(b'/'),
            _ if !full => None,
            at::S_IFLNK => Some(b'@'),
            at::S_IFIFO => Some(b'|'),
            at::S_IFSOCK => Some(b'='),
            at::S_IFREG if s.mode & 0o111 != 0 => Some(b'*'),
            _ => None,
        }
    }

    fn long(&mut self, o: &One) {
        let (mut b, _) = self.cell(o);
        let Some(st) = o.st else { return };
        let (u, g) = self.who(&st);
        b.extend_from_slice(format!("{} {:>4} ", modes::text(st.mode), st.nlink).as_bytes());
        // -g: not whose it is, only the group (POSIX)
        for n in [(!self.p.has('g')).then_some(u), Some(g)].into_iter().flatten() {
            let w = width(&n);
            b.extend_from_slice(&n);
            b.resize(b.len() + 8usize.saturating_sub(w) + 1, b' ');
        }
        if matches!(st.kind(), at::S_IFBLK | at::S_IFCHR) {
            b.extend_from_slice(format!("{:>4}, {:>3} ", at::major(st.rdev), at::minor(st.rdev)).as_bytes());
        } else if self.p.has('h') {
            b.extend_from_slice(format!("{:>7} ", human(st.size)).as_bytes());
        } else {
            b.extend_from_slice(format!("{:>9} ", st.size).as_bytes());
        }
        let t = time_of(&st, self.p.last_of("cu").unwrap_or('t'));
        let form: &[u8] = if self.full {
            b"%Y-%m-%d %H:%M:%S %z "
        } else if t.sec > self.now + 3600 || t.sec < self.now - 86_400 * 365 / 2 {
            b"%b %e  %Y "
        } else {
            b"%b %e %H:%M "
        };
        b.extend(time::format(form, t.sec, t.nsec as u32, &self.clock));
        self.name(o, &mut b);
        if let Some(l) = &o.link {
            b.extend_from_slice(b" -> ");
            b.extend(self.show(l));
        }
        self.out.line(&b);
    }

    fn print(&mut self, v: &[One]) {
        match self.form {
            Form::Long => v.iter().for_each(|o| self.long(o)),
            Form::One => {
                for o in v {
                    let (b, _) = self.cell(o);
                    self.out.line(&b);
                }
            }
            _ => {
                let cells: Vec<_> = v.iter().map(|o| self.cell(o)).collect();
                let w = cells.iter().map(|c| c.1).max().unwrap_or(0) + 2;
                let cols = (self.wide / w).max(1);
                let rows = cells.len().div_ceil(cols);
                for r in 0..rows {
                    let mut pad = 0;
                    for c in 0..cols {
                        let i = if self.form == Form::Down { c * rows + r } else { r * cols + c };
                        let Some((b, n)) = cells.get(i) else { break };
                        self.out.put(&vec![b' '; pad]);
                        self.out.put(b);
                        pad = w - n;
                    }
                    self.out.put(b"\n");
                }
            }
        }
    }

    fn look(&mut self, dir: &Dir, name: &OsStr, path: &[u8], follow: bool) -> Option<One> {
        let bare = !(self.form == Form::Long || self.sort.is_some_and(|s| "Stcu".contains(s)) || self.dirs_first || self.colour || ["i", "s", "F", "p", "R"].iter().any(|o| self.p.last_of(o).is_some()));
        if bare {
            return Some(One { name: bytes(name).to_vec(), st: None, link: None });
        }
        let r = dir.stat(name, follow).or_else(|e| if follow { dir.stat(name, false).map_err(|_| e) } else { Err(e) });
        match r {
            Ok(st) => {
                let link = if self.form == Form::Long && st.is_link() { dir.read_link(name).ok().map(|l| bytes(&l).to_vec()) } else { None };
                Some(One { name: bytes(name).to_vec(), st: Some(st), link })
            }
            Err(e) => {
                self.fail(path, &e);
                None
            }
        }
    }

    /// One folder; with -R the names of those in it, in the order listed.
    fn folder(&mut self, dir: &Dir, path: &[u8], again: bool) -> Vec<OsString> {
        let mut list = match names(dir) {
            Ok(v) => v.into_iter().map(|e| e.name).collect::<Vec<_>>(),
            Err(e) => {
                self.fail(path, &e);
                return Vec::new();
            }
        };
        if self.p.has('a') {
            list.push(".".into());
            list.push("..".into());
        } else if !self.p.has('A') {
            list.retain(|n| !bytes(n).starts_with(b"."));
        }
        let follow = self.p.has('L');
        let mut v: Vec<One> = Vec::with_capacity(list.len());
        for n in &list {
            v.extend(self.look(dir, n, &join(path, bytes(n)), follow));
        }
        self.order(&mut v);
        if self.form == Form::Long || self.p.has('s') {
            let k: u64 = v.iter().map(|o| o.st.map_or(0, |s| s.blocks)).sum();
            let t = if self.p.has('h') { human(k * 512) } else { k.div_ceil(2).to_string() };
            self.out.line(format!("total {t}").as_bytes());
        }
        self.print(&v);
        if !again {
            return Vec::new();
        }
        v.into_iter().filter(|o| o.st.is_some_and(|s| s.is_dir()) && o.name != b"." && o.name != b"..").map(|o| os(&o.name)).collect()
    }

    fn head(&mut self, path: &[u8], first: &mut bool) {
        if !*first {
            self.out.put(b"\n");
        }
        *first = false;
        let mut b = self.show(path);
        b.push(b':');
        self.out.line(&b);
    }

    fn tree(&mut self, top: &OsStr, named: bool, first: &mut bool) {
        let again = self.p.has('R');
        let mut path = bytes(top).to_vec();
        if named {
            self.head(&path, first);
        }
        let mut trail = match HERE.open_dir(top, true).and_then(Trail::new) {
            Ok(t) => t,
            Err(e) => return self.fail(&path, &e),
        };
        let mut todo = vec![(path.len(), self.folder(trail.here(), &path, again).into_iter())];
        while let Some((at, names)) = todo.last_mut() {
            path.truncate(*at);
            let Some(n) = names.next() else {
                todo.pop();
                if let Err(e) = trail.up() {
                    return self.fail(&path, &e);
                }
                continue;
            };
            path = join(&path, bytes(&n));
            self.head(&path, first);
            let links = self.p.has('L');
            let id = trail.here().stat(&n, links).map(|s| s.id());
            match id.and_then(|id| if links && trail.holds(id) { Err(io::Error::other("a link back into a folder being read")) } else { trail.down(&n, Some(id), links) }) {
                Ok(()) => todo.push((path.len(), self.folder(trail.here(), &path, true).into_iter())),
                Err(e) => self.fail(&path, &e),
            }
        }
    }
}

fn colour_of(s: &Stat) -> &'static str {
    match s.kind() {
        at::S_IFDIR => "1;34",
        at::S_IFLNK => "1;36",
        at::S_IFIFO => "33",
        at::S_IFSOCK => "1;35",
        at::S_IFBLK | at::S_IFCHR => "1;33",
        _ if s.mode & 0o111 != 0 => "1;32",
        _ => "0",
    }
}

pub fn run(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("all", 'a'), ("almost-all", 'A')];
    // --full-time and --color with or without a word: read here, since no letter stands for them
    let (mut full, mut colour, mut dirs_first, mut rest) = (false, None, false, Vec::new());
    let mut ended = false;
    for a in args {
        match bytes(a) {
            b"--" => {
                ended = true;
                rest.push(a.clone());
            }
            b"--full-time" if !ended => full = true,
            b"--group-directories-first" if !ended => dirs_first = true,
            b"--color" | b"--color=always" | b"--color=yes" | b"--color=force" if !ended => colour = Some(true),
            b"--color=never" | b"--color=no" | b"--color=none" if !ended => colour = Some(false),
            b"--color=auto" | b"--color=tty" | b"--color=if-tty" if !ended => colour = Some(io::stdout().is_terminal()),
            _ => rest.push(a.clone()),
        }
    }
    let p = options("ls", &rest, &Spec { short: "1AaCxdLHRFplinshrSXvctugqfw:T:", long, first: false })?;
    let terminal = io::stdout().is_terminal();
    let form = match p.last_of("1Cxlgn") {
        _ if full => Form::Long,
        Some('l' | 'g' | 'n') => Form::Long,
        // -1 after -l leaves it long
        Some('1') if p.last_of("lgn").is_some() => Form::Long,
        Some('1') => Form::One,
        Some('C') => Form::Down,
        Some('x') => Form::Across,
        _ if terminal => Form::Down,
        _ => Form::One,
    };
    let wide = match p.value('w') {
        Some(w) => match std::str::from_utf8(w).ok().and_then(|w| w.parse::<usize>().ok()) {
            Some(w) => w,
            None => {
                say("ls", &format!("not a width: '{}'", shown(w)));
                return Ok(1);
            }
        },
        None => phai_sys::procs::terminal(&io::stdout()).map(|t| usize::from(t.1)).or_else(|| std::env::var("COLUMNS").ok()?.parse().ok()).unwrap_or(80),
    };
    let sort = match p.last_of("StXvf") {
        Some('t') => Some(p.last_of("cu").unwrap_or('t')),
        Some('f') => None,
        Some(c) => Some(c),
        // -c and -u without -l order by that time, as POSIX has it
        None if form != Form::Long => p.last_of("cu"),
        None => None,
    };
    let mut ls = Ls {
        form,
        sort,
        reverse: p.has('r'),
        dirs_first,
        colour: colour.unwrap_or(false),
        full,
        wide,
        terminal,
        clock: Clock::here(),
        now: time::now().0,
        names: if form == Form::Long && !p.has('n') { Names::read() } else { Names::default() },
        known: Default::default(),
        out: Out::new("ls"),
        code: 0,
        p,
    };
    let given = if ls.p.rest.is_empty() { vec![OsString::from(".")] } else { ls.p.rest.clone() };
    // a link named is listed as what it leads to, but not with -l, -d or -F (POSIX)
    let itself = !ls.p.has('L') && !ls.p.has('H') && (form == Form::Long || ls.p.has('d') || ls.p.has('F'));
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    for f in &given {
        let st = HERE.stat(f, !itself).or_else(|e| if itself { Err(e) } else { HERE.stat(f, false).map_err(|_| e) });
        match st {
            Err(e) => ls.fail(bytes(f), &e),
            Ok(s) => {
                let link = if s.is_link() { HERE.read_link(f).ok().map(|l| bytes(&l).to_vec()) } else { None };
                let o = One { name: bytes(f).to_vec(), st: Some(s), link };
                if s.is_dir() && !ls.p.has('d') { &mut dirs } else { &mut files }.push(o);
            }
        }
    }
    ls.order(&mut files);
    ls.order(&mut dirs);
    let mut first = files.is_empty();
    ls.print(&files);
    let named = given.len() > 1 || ls.p.has('R');
    for d in dirs {
        ls.tree(&os(&d.name), named, &mut first);
    }
    let code = ls.code;
    Ok(ls.out.done(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        let mut v = ["a10", "a2", "a1", "b", "a02", "a", "1.10", "1.9"];
        v.sort_by(|a, b| by_version(a.as_bytes(), b.as_bytes()));
        assert_eq!(v, ["1.9", "1.10", "a", "a1", "a02", "a2", "a10", "b"]);
    }
}
