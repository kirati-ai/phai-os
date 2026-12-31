//! `tar`: archives made, listed and unpacked, by phai-tar (POSIX's ustar, with the long names other tars write), small by gzip.
//! An archive is somebody else's word: nothing of it leads out of the folder it is unpacked in, neither a name with `..` nor
//! a link the archive itself made and then goes through.

use super::gzip::Small;
use super::meta::own_name;
use super::read::{open, piece};
use super::walk::{walk, At, Go, Links, Met, Visit};
use crate::glob::Glob;
use crate::modes;
use crate::names::Names;
use crate::time::{format, Clock};
use crate::util::*;
use phai_gzip::{GzipReader, ZstdReader};
use phai_sys::at::{current_umask, major, makedev, minor, set_rights, Dir, Time, O_CREAT, O_EXCL, O_NOFOLLOW, O_NONBLOCK, O_RDONLY, O_WRONLY, S_IFBLK, S_IFCHR, S_IFIFO, S_IFMT, S_IFREG};
use phai_sys::procs;
use phai_tar::{Header, Kind, Reader, Writer};
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::io::{self, IsTerminal, Read, Write};

/// Names left out, wherever in the path they stand: `*.o`, `sub`, `dir/sub`.
struct Without(Vec<Glob>);

impl Without {
    fn has(&self, path: &[u8]) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let p = path.strip_suffix(b"/").unwrap_or(path);
        let cut = |i: &usize| p[*i] == b'/';
        let from: Vec<usize> = std::iter::once(0).chain((0..p.len()).filter(cut).map(|i| i + 1)).collect();
        // up to the last name alone: a folder above has been asked about already when an archive is made, but a list is read
        // name by name
        let to: Vec<usize> = (0..p.len()).filter(cut).chain([p.len()]).collect();
        self.0.iter().any(|g| from.iter().any(|a| to.iter().any(|b| a < b && g.is(&p[*a..*b]))))
    }
}

/// The name as it stands in the archive: never from the root, nor above where it is unpacked.
fn inside(path: &[u8]) -> &[u8] {
    let mut p = path;
    let mut i = 0;
    for part in path.split(|c| *c == b'/') {
        i += part.len() + 1;
        if part == b".." {
            p = path.get(i..).unwrap_or_default();
        }
    }
    let n = p.iter().position(|c| *c != b'/').unwrap_or(p.len());
    &p[n..]
}

enum Sink {
    Plain(Out),
    Gz(Box<Small<Out>>),
}

impl Write for Sink {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match self {
            Sink::Plain(o) => o.write(b),
            Sink::Gz(o) => o.write(b),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Make {
    w: Writer<Sink>,
    /// The archive's own number, not to put it into itself.
    me: Option<(u64, u64)>,
    names: Option<Names>,
    without: Without,
    deep: bool,
    /// -v, to stdout or (when the archive goes there) stderr.
    say: Option<Out>,
    linked: HashMap<(u64, u64), Vec<u8>>,
    cut_told: bool,
    code: i32,
    b: Vec<u8>,
}

impl Make {
    fn fail(&mut self, path: &[u8], e: &io::Error) {
        say_of("tar", path, e);
        self.code = 1;
    }

    fn one(&mut self, m: &Met) -> io::Result<()> {
        let st = m.st;
        let mut name = inside(m.path).to_vec();
        if name.is_empty() {
            name = b"./".to_vec();
        }
        if m.path.starts_with(b"/") && !self.cut_told {
            self.cut_told = true;
            say("tar", "the / at the beginning of names is left out");
        }
        let kind = match st.mode & S_IFMT {
            _ if st.is_dir() => Kind::Directory,
            _ if st.is_link() => Kind::Symlink,
            S_IFREG => Kind::File,
            S_IFCHR => Kind::Other(b'3'),
            S_IFBLK => Kind::Other(b'4'),
            S_IFIFO => Kind::Other(b'6'),
            _ => return Err(io::Error::other("a socket: left out")),
        };
        if st.is_dir() && !name.ends_with(b"/") {
            name.push(b'/');
        }
        let mut h = Header::new(name, kind);
        (h.mode, h.uid, h.gid, h.mtime) = (st.rights(), st.uid, st.gid, st.mtime.sec.max(0) as u64);
        if let Some(n) = &self.names {
            h.uname = n.person(st.uid).unwrap_or_default().to_vec();
            h.gname = n.group(st.gid).unwrap_or_default().to_vec();
        }
        if matches!(kind, Kind::Other(b'3' | b'4')) {
            h.dev = (major(st.rdev), minor(st.rdev));
        }
        if st.is_link() {
            h.link = bytes(&m.dir.read_link(m.name)?).to_vec();
        }
        let mut f = None;
        if st.is_file() {
            if self.me == Some(st.id()) {
                say("tar", &format!("{}: is the archive itself: left out", shown(m.path)));
                return Ok(());
            }
            if let Some(first) = self.linked.get(&st.id()).filter(|_| st.nlink > 1) {
                (h.kind, h.link) = (Kind::HardLink, first.clone());
            } else {
                // looked at and opened are two moments: what is opened must be the same file
                let o = m.dir.open(m.name, O_RDONLY | O_NONBLOCK, 0)?;
                let now = o.metadata()?;
                use std::os::unix::fs::MetadataExt;
                if (now.dev(), now.ino()) != st.id() {
                    return Err(io::Error::other("changed while it was read"));
                }
                h.size = now.len();
                f = Some(o);
                if st.nlink > 1 {
                    self.linked.insert(st.id(), h.path.clone());
                }
            }
        }
        if let Some(o) = &mut self.say {
            o.line(&plain_to_terminal(&h.path));
        }
        let gone = |e| io::Error::other(format!("cannot write the archive: {e}"));
        self.w.header_for_others(&h).map_err(gone)?;
        let mut left = h.size;
        while let Some(f) = f.as_mut().filter(|_| left > 0) {
            let want = left.min(self.b.len() as u64) as usize;
            let n = match piece(f, &mut self.b[..want]) {
                Ok(n) => n,
                Err(e) => {
                    self.fail(m.path, &e);
                    0
                }
            };
            if n == 0 {
                // its size is said already: the rest is zeros
                say("tar", &format!("{}: {left} bytes shorter than it was: zeros in their place", shown(m.path)));
                self.code = 1;
                self.b.fill(0);
                while left > 0 {
                    let n = left.min(self.b.len() as u64) as usize;
                    self.w.write_all(&self.b[..n]).map_err(gone)?;
                    left -= n as u64;
                }
                break;
            }
            self.w.write_all(&self.b[..n]).map_err(gone)?;
            left -= n as u64;
        }
        Ok(())
    }
}

impl Visit for Make {
    fn enter(&mut self, m: &Met) -> Go {
        if self.without.has(m.path) {
            return Go::On;
        }
        match self.one(m) {
            Ok(()) if self.deep => Go::In,
            Ok(()) => Go::On,
            Err(e) => {
                self.fail(m.path, &e);
                Go::On
            }
        }
    }
    fn trouble(&mut self, path: &[u8], _: At, e: io::Error) {
        self.fail(path, &e);
    }
}

fn plain_to_terminal(n: &[u8]) -> Vec<u8> {
    if io::stdout().is_terminal() { plain(n) } else { n.to_vec() }
}

/// What a folder is given when all in it is there.
struct Later {
    path: Vec<u8>,
    h: Header,
}

/// How what is made is dressed.
struct Style {
    own: bool,
    /// All its rights, set-user-id among them; else less the umask.
    exact: bool,
    now: bool,
    mask: u32,
    names: Option<Names>,
}

struct Unpack {
    style: Style,
    keep: bool,
    /// Links this archive made, by their number.
    made: HashSet<(u64, u64)>,
    /// The last folder unpacked into.
    last: Option<(Vec<u8>, Dir)>,
    later: Vec<Later>,
    b: Vec<u8>,
}

fn no(n: i32) -> io::Error {
    io::Error::from_raw_os_error(n)
}

impl Unpack {
    /// Into the folder `path`, a name at a time. Links that were there are followed by hand; one the archive made only when it
    /// stays inside, for a hostile archive makes `a -> /etc` and then writes `a/passwd`.
    fn go(&self, path: &[u8], make: bool) -> io::Result<Dir> {
        let mut todo: Vec<Vec<u8>> = path.split(|c| *c == b'/').rev().map(<[u8]>::to_vec).collect();
        let mut at = Dir::HERE.open_dir(OsStr::new("."), true)?;
        let mut links = 0;
        while let Some(c) = todo.pop() {
            if c.is_empty() || c == b"." {
                continue;
            }
            let n = os(&c);
            let e = match at.open_dir(&n, false) {
                Ok(d) => {
                    at = d;
                    continue;
                }
                Err(e) => e,
            };
            let st = match at.stat(&n, false) {
                Err(e) if e.kind() == io::ErrorKind::NotFound && make => {
                    match at.mkdir(&n, 0o777) {
                        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                        _ => {}
                    }
                    at = at.open_dir(&n, false)?;
                    continue;
                }
                s => s?,
            };
            if st.is_dir() {
                // one that may be gone through but not read
                let d = at.hold(&n)?;
                if d.stat(OsStr::new("."), false)?.id() != st.id() {
                    return Err(e);
                }
                at = d;
                continue;
            }
            if !st.is_link() {
                return Err(no(20));
            }
            links += 1;
            if links > 40 {
                return Err(no(40));
            }
            let to = bytes(&at.read_link(&n)?).to_vec();
            let up = to.starts_with(b"/") || to.split(|c| *c == b'/').any(|p| p == b"..");
            if up && self.made.contains(&st.id()) {
                return Err(io::Error::other("through a link of this archive's own that leads out: refused"));
            }
            if to.starts_with(b"/") {
                at = Dir::HERE.open_dir(OsStr::new("/"), true)?;
            }
            todo.extend(to.split(|c| *c == b'/').rev().map(<[u8]>::to_vec));
        }
        Ok(at)
    }

    /// One member, its name `path` (clean: no `..`, no / at either end; empty: the folder itself).
    fn one(&mut self, path: &[u8], h: &Header, link: &[u8], mut data: &mut dyn Read) -> io::Result<()> {
        if h.kind == Kind::Directory || path.is_empty() {
            if h.kind != Kind::Directory {
                return Err(no(21));
            }
            if !path.is_empty() {
                let made = self.go(folder(path), true)?.mkdir(&os(last_name(path)), 0o700);
                match made {
                    // a link to a folder that was there stays: the archive's folder is that one
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => drop(self.go(path, false)?),
                    r => r?,
                }
            }
            self.later.push(Later { path: path.to_vec(), h: h.clone() });
            return Ok(());
        }
        let dir = match self.last.take() {
            Some((p, d)) if p == folder(path) => d,
            _ => self.go(folder(path), true)?,
        };
        let name = os(last_name(path));
        let old = match dir.stat(&name, false) {
            Ok(s) if s.is_dir() => return Err(no(21)),
            Ok(_) if self.keep => return Err(no(17)),
            Ok(s) => Some(s),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        // in the place of something: made beside it and renamed over it, so that what was there is whole until then
        let at = if old.is_some() { own_name() } else { name.clone() };
        let mut f = None;
        match h.kind {
            Kind::File | Kind::Other(b'7') => f = Some(dir.open(&at, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, 0o600)?),
            Kind::Symlink => {
                dir.symlink(&os(&h.link), &at)?;
                self.made.insert(dir.stat(&at, false)?.id());
            }
            Kind::HardLink => {
                let (d, n) = (self.go(folder(link), false)?, os(last_name(link)));
                let st = d.stat(&n, false)?;
                if old.is_some_and(|o| o.id() == st.id()) {
                    return Ok(());
                }
                dir.link(&d, &n, &at, false)?;
            }
            Kind::Other(k @ (b'3' | b'4' | b'6')) => {
                let kind = if k == b'3' { S_IFCHR } else if k == b'4' { S_IFBLK } else { S_IFIFO };
                dir.mknod(&at, kind | 0o600, makedev(h.dev.0, h.dev.1))?;
            }
            Kind::Other(k) => return Err(io::Error::other(format!("a kind not known here ('{}'): left out", char::from(k).escape_default()))),
            Kind::Directory => {}
        }
        let r = (|| {
            if let Some(f) = &mut f {
                loop {
                    let n = piece(&mut data, &mut self.b)?;
                    if n == 0 {
                        break;
                    }
                    f.write_all(&self.b[..n])?;
                }
            }
            if h.kind != Kind::HardLink {
                self.style.dress(&dir, &at, h, f.as_ref())?;
            }
            if old.is_some() { dir.rename(&at, &dir, &name) } else { Ok(()) }
        })();
        if r.is_err() {
            // never half a file
            let _ = dir.remove(&at, false);
        } else if let Some(o) = old {
            self.made.remove(&o.id());
        }
        self.last = Some((folder(path).to_vec(), dir));
        r
    }

    /// The folders, the inmost first: a time or a right set before they are filled would not last.
    fn end(&mut self) -> i32 {
        let mut code = 0;
        for l in std::mem::take(&mut self.later).iter().rev() {
            let r = if l.path.is_empty() {
                self.style.dress(&Dir::HERE, OsStr::new("."), &l.h, None)
            } else {
                // by the folder itself, whichever way it was come to
                self.go(&l.path, false).and_then(|d| self.style.dress(&d, OsStr::new("."), &l.h, None))
            };
            if let Err(e) = r {
                say_of("tar", &l.h.path, &e);
                code = 1;
            }
        }
        code
    }
}

impl Style {
    /// Owner, rights and time of what was made.
    fn dress(&self, dir: &Dir, name: &OsStr, h: &Header, f: Option<&std::fs::File>) -> io::Result<()> {
        let mut mode = h.mode & if self.exact { 0o7777 } else { 0o777 & !self.mask };
        if self.own {
            let (u, g) = match &self.names {
                Some(n) => (n.person_named(&h.uname).map(|p| p.uid), if h.gname.is_empty() { None } else { n.gid(&h.gname) }),
                None => (None, None),
            };
            if let Err(e) = dir.chown(name, Some(u.unwrap_or(h.uid)), Some(g.unwrap_or(h.gid)), false) {
                say_of("tar", &h.path, &e);
                mode &= 0o777;
            }
        }
        if h.kind != Kind::Symlink {
            match f {
                Some(f) => set_rights(f, mode)?,
                None => dir.chmod(name, mode)?,
            }
        }
        if !self.now {
            let t = Time { sec: h.mtime.min(i64::MAX as u64) as i64, nsec: 0 };
            dir.set_times(name, t, t, false)?;
        }
        Ok(())
    }
}

/// The folder a clean name is in: nothing for one with no /.
fn folder(p: &[u8]) -> &[u8] {
    p.iter().rposition(|c| *c == b'/').map_or(&p[..0], |i| &p[..i])
}

/// `name` made ready to unpack: no / before it, `strip` names less; None when nothing is left, an error when it leads out.
fn clean(name: &[u8], strip: usize) -> Result<Option<Vec<u8>>, ()> {
    let parts: Vec<&[u8]> = name.split(|c| *c == b'/').filter(|p| !p.is_empty() && *p != b".").collect();
    if parts.contains(&&b".."[..]) {
        return Err(());
    }
    if strip > 0 && parts.len() <= strip {
        return Ok(None);
    }
    Ok(Some(parts[strip..].join(&b'/')))
}

/// An archive as it is read, made whole again when it is small: told by its first bytes.
fn whole(mut f: Box<dyn Read>) -> Result<Box<dyn Read>, String> {
    let mut head = Vec::new();
    f.by_ref().take(6).read_to_end(&mut head).map_err(|e| why(&e))?;
    let kind = head.clone();
    let all = io::Cursor::new(head).chain(f);
    Ok(if kind.starts_with(&[0x1f, 0x8b]) {
        Box::new(GzipReader::new(all))
    } else if kind.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        Box::new(ZstdReader::new(all))
    } else if kind == [0xfd, b'7', b'z', b'X', b'Z', 0] || kind.starts_with(b"BZh") {
        return Err(format!("made small by {}: not known here (gzip and zstd are)", if kind[0] == b'B' { "bzip2" } else { "xz" }));
    } else {
        Box::new(all)
    })
}

/// `-rw-r--r-- somchai/staff        31 2023-11-14 22:13:20 a.txt`
fn long(h: &Header, numeric: bool, clock: &Clock) -> Vec<u8> {
    let kind = match h.kind {
        Kind::Directory => 0o040_000,
        Kind::Symlink => 0o120_000,
        Kind::Other(b'3') => S_IFCHR,
        Kind::Other(b'4') => S_IFBLK,
        Kind::Other(b'6') => S_IFIFO,
        _ => S_IFREG,
    };
    let who = |n: &[u8], id: u32| if n.is_empty() || numeric { id.to_string() } else { shown(n) };
    let size = if matches!(h.kind, Kind::Other(b'3' | b'4')) { format!("{},{}", h.dev.0, h.dev.1) } else { h.size.to_string() };
    let mut l = format!("{} {}/{} {size:>9} ", modes::text(kind | h.mode & 0o7777), who(&h.uname, h.uid), who(&h.gname, h.gid)).into_bytes();
    l.extend(format(b"%Y-%m-%d %H:%M:%S ", h.mtime.min(1 << 40) as i64, 0, clock));
    l.extend_from_slice(&h.path);
    if matches!(h.kind, Kind::Symlink | Kind::HardLink) {
        l.extend_from_slice(b" -> ");
        l.extend_from_slice(&h.link);
    }
    l
}

/// The first word without a - as tar has it since 1979: letters, then what those that need something need, in their order.
fn old_words(args: &[OsString]) -> Vec<OsString> {
    let Some(first) = args.first().map(|a| bytes(a)).filter(|a| !a.is_empty() && a[0] != b'-') else { return args.to_vec() };
    let mut v = Vec::new();
    let mut rest = args[1..].iter();
    for c in first {
        v.push(os(&[b'-', *c]));
        if b"fCTX".contains(c) {
            v.extend(rest.next().cloned());
        }
    }
    v.extend(rest.cloned());
    v
}

/// Names out of a file, a line each.
fn listed(f: &[u8]) -> Result<Vec<OsString>, i32> {
    let mut t = Vec::new();
    open(&os(f)).and_then(|mut h| h.read_to_end(&mut t)).map_err(|e| {
        say_of("tar", f, &e);
        1
    })?;
    Ok(t.split(|c| *c == b'\n').filter(|l| !l.is_empty()).map(os).collect())
}

pub fn run(args: &[OsString]) -> Result<i32, i32> {
    let long_names = &[
        ("create", 'c'), ("extract", 'x'), ("get", 'x'), ("list", 't'), ("file=", 'f'), ("directory=", 'C'), ("gzip", 'z'), ("gunzip", 'z'), ("ungzip", 'z'), ("verbose", 'v'),
        ("to-stdout", 'O'), ("keep-old-files", 'k'), ("touch", 'm'), ("preserve-permissions", 'p'), ("same-permissions", 'p'), ("no-same-permissions", 'N'),
        ("same-owner", 's'), ("no-same-owner", 'o'), ("dereference", 'h'), ("files-from=", 'T'), ("exclude-from=", 'X'), ("exclude=", 'E'), ("strip-components=", 'S'),
        ("numeric-owner", 'n'), ("no-recursion", 'R'),
    ];
    let p = options("tar", &old_words(args), &Spec { short: "cxtf:C:zvOkmpohT:X:", long: long_names, first: false })?;
    let doing: HashSet<char> = p.opts.iter().map(|o| o.0).filter(|c| matches!(c, 'c' | 'x' | 't')).collect();
    let [doing] = doing.into_iter().collect::<Vec<_>>()[..] else {
        return Err(usage("tar", "one of c (make), x (unpack), t (list)", "ต้องบอกอย่างเดียว: c (สร้าง) x (แตก) t (ดูรายชื่อ)"));
    };
    let mut names = p.rest.clone();
    let mut without = Vec::new();
    for (c, v) in &p.opts {
        match c {
            'T' => {
                let mut l = listed(v)?;
                l.append(&mut names);
                names = l;
            }
            'X' => without.extend(listed(v)?.iter().map(|g| Glob::new(bytes(g), false))),
            'E' => without.push(Glob::new(v.strip_suffix(b"/").unwrap_or(v), false)),
            _ => {}
        }
    }
    let without = Without(without);
    let strip = match p.value('S') {
        None => 0,
        Some(v) => std::str::from_utf8(v).ok().and_then(|v| v.parse().ok()).ok_or_else(|| usage("tar", "--strip-components needs a number", "--strip-components ต้องเป็นตัวเลข"))?,
    };
    let file = p.value('f').filter(|f| *f != b"-");
    let trouble = |n: &[u8], e: &io::Error| {
        say_of("tar", n, e);
        1
    };
    let there = |p: &Parsed| -> Result<(), i32> {
        for d in p.opts.iter().filter(|o| o.0 == 'C') {
            std::env::set_current_dir(os(&d.1)).map_err(|e| trouble(&d.1, &e))?;
        }
        Ok(())
    };
    if doing == 'c' {
        if names.is_empty() {
            return Err(usage("tar", "no file is named: an empty archive is not made", "ไม่ได้บอกไฟล์ ไม่สร้างไฟล์เปล่า"));
        }
        let (mut out, mut me) = (Out::new("tar"), None);
        if let Some(f) = file {
            let o = Dir::HERE.open(&os(f), O_WRONLY | O_CREAT | phai_sys::at::O_TRUNC, 0o666).map_err(|e| trouble(f, &e))?;
            use std::os::unix::fs::MetadataExt;
            me = o.metadata().ok().filter(|m| m.is_file()).map(|m| (m.dev(), m.ino()));
            out = Out::to_file("tar", o);
        } else if io::stdout().is_terminal() {
            return Err(usage("tar", "an archive is not written to a terminal: -f FILE", "ไม่เขียนลงจอ: ใส่ -f ไฟล์"));
        } else if let Ok(s) = Dir::HERE.stat(OsStr::new("/proc/self/fd/1"), true) {
            me = Some(s.id()).filter(|_| s.is_file());
        }
        there(&p)?;
        let sink = if p.has('z') { Sink::Gz(Box::new(Small::new(out, 6).map_err(|e| trouble(b"gzip", &e))?)) } else { Sink::Plain(out) };
        let say_to = p.has('v').then(|| {
            use std::os::fd::AsFd;
            let e = io::stderr().as_fd().try_clone_to_owned();
            match e {
                Ok(e) if file.is_none() => Out::to_file("tar", e.into()),
                _ => Out::new("tar"),
            }
        });
        let mut m = Make {
            w: Writer::new(sink),
            me,
            names: (!p.has('n')).then(Names::read),
            without,
            deep: !p.has('R'),
            say: say_to,
            linked: HashMap::new(),
            cut_told: false,
            code: 0,
            b: vec![0; 128 * 1024],
        };
        for n in &names {
            walk(n, if p.has('h') { Links::Always } else { Links::Never }, &mut m);
        }
        let mut code = m.code;
        if let Some(o) = m.say {
            code = o.done(code);
        }
        let ended = m.w.finish().and_then(|s| match s {
            Sink::Plain(o) => Ok(o),
            Sink::Gz(z) => z.end(),
        });
        return ended.map_err(|e| trouble(file.unwrap_or(b"archive"), &e)).map(|o| o.done(code));
    }
    let from: Box<dyn Read> = match file {
        Some(f) => Box::new(open(&os(f)).map_err(|e| trouble(f, &e))?),
        None => Box::new(stdin_raw()),
    };
    let arch = file.map_or("stdin".to_string(), shown);
    let from = whole(from).map_err(|e| {
        say("tar", &format!("{arch}: {e}"));
        1
    })?;
    there(&p)?;
    let root = procs::who().1 == 0;
    let mut u = Unpack {
        style: Style { own: root && p.last_of("os") != Some('o'), exact: p.last_of("pN").map_or(root, |c| c == 'p'), now: p.has('m'), mask: current_umask(), names: (!p.has('n')).then(Names::read) },
        keep: p.has('k'),
        made: HashSet::new(),
        last: None,
        later: Vec::new(),
        b: vec![0; 128 * 1024],
    };
    struct Asked {
        name: Vec<u8>,
        /// As a pattern too: `dir/*.c`.
        glob: Glob,
        met: bool,
    }
    let ask = |n: &OsString| {
        let name = bytes(n).strip_suffix(b"/").unwrap_or(bytes(n)).to_vec();
        Asked { glob: Glob::new(&name, false), name, met: false }
    };
    let mut asked: Vec<Asked> = names.iter().map(ask).collect();
    let clock = Clock::here();
    let mut out = Out::new("tar");
    let (mut code, mut cut_told, mut any) = (0, false, false);
    let mut r = Reader::of_others(from);
    loop {
        let h = match r.next_header() {
            Ok(Some(h)) => h,
            Ok(None) => {
                // what is left is read to its end: whoever writes it into a pipe is not stopped, and gzip's sum is checked
                let mut rest = r.into_inner();
                if let Err(e) = io::copy(&mut rest, &mut io::sink()) {
                    // something after the archive's end that is no gzip is no harm
                    if !why(&e).contains("not gzip") {
                        out.flush();
                        say("tar", &format!("{arch}: {}", why(&e)));
                        code = 1;
                    }
                }
                break;
            }
            Err(e) => {
                out.flush();
                say("tar", &format!("{arch}: {}{}", why(&e), if any { "" } else { " (is it a tar?)" }));
                code = 1;
                break;
            }
        };
        any = true;
        let bare = h.path.strip_suffix(b"/").unwrap_or(&h.path);
        if !asked.is_empty() {
            let mut hit = false;
            for a in &mut asked {
                let under = |i: usize| i == bare.len() || bare[i] == b'/';
                let n = a.name.len();
                if bare.starts_with(&a.name) && under(n) || (1..=bare.len()).any(|i| under(i) && a.glob.is(&bare[..i])) {
                    (hit, a.met) = (true, true);
                }
            }
            if !hit {
                continue;
            }
        }
        if without.has(&h.path) {
            continue;
        }
        if doing == 't' {
            let l = if p.has('v') { long(&h, p.has('n'), &clock) } else { h.path.clone() };
            out.line(&plain_to_terminal(&l));
            continue;
        }
        let told = |out: &mut Out| {
            if p.has('v') && p.has('O') {
                let _ = io::stderr().write_all(&[&h.path[..], b"\n"].concat());
            } else if p.has('v') {
                out.line(&plain_to_terminal(&h.path));
            }
        };
        if p.has('O') {
            if matches!(h.kind, Kind::File | Kind::Other(b'7')) {
                told(&mut out);
                let mut b = vec![0; 64 * 1024];
                loop {
                    match piece(&mut r, &mut b) {
                        Ok(0) => break,
                        Ok(n) => out.put(&b[..n]),
                        Err(e) => {
                            out.flush();
                            return Err(trouble(&h.path, &e));
                        }
                    }
                }
            }
            continue;
        }
        let refused = |out: &mut Out, n: &[u8]| {
            out.flush();
            say("tar", &format!("{}: leads out of the folder (..): left out", shown(n)));
            1
        };
        let path = match clean(&h.path, strip) {
            Ok(Some(n)) => n,
            Ok(None) => continue,
            Err(()) => {
                code = refused(&mut out, &h.path);
                continue;
            }
        };
        let link = match clean(&h.link, strip) {
            _ if h.kind != Kind::HardLink => Vec::new(),
            Ok(n) => n.unwrap_or_default(),
            Err(()) => {
                code = refused(&mut out, &h.link);
                continue;
            }
        };
        if h.path.starts_with(b"/") && !cut_told {
            cut_told = true;
            out.flush();
            say("tar", "the / at the beginning of names is left out");
        }
        told(&mut out);
        if let Err(e) = u.one(&path, &h, &link, &mut r) {
            out.flush();
            code = trouble(&h.path, &e);
            // a file that cannot be written is one; an archive that cannot be read ends
            if matches!(e.kind(), io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData) {
                break;
            }
        }
    }
    code |= u.end();
    for a in asked.iter().filter(|a| !a.met) {
        out.flush();
        say("tar", &format!("{}: not in the archive", shown(&a.name)));
        code = 1;
    }
    Ok(out.done(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_inside() {
        for (a, b) in [("/etc/x", "etc/x"), ("../../x", "x"), ("a/../b/c", "b/c"), ("..", ""), ("a/..", ""), ("//a//b", "a//b"), ("a/b..", "a/b.."), ("./a", "./a"), ("../a/../b", "b")] {
            assert_eq!(inside(a.as_bytes()), b.as_bytes(), "{a}");
        }
        assert_eq!(clean(b"/a//./b/", 0), Ok(Some(b"a/b".to_vec())));
        assert_eq!(clean(b"a/b/c", 2), Ok(Some(b"c".to_vec())));
        assert_eq!([clean(b"a/b", 2), clean(b"./", 0), clean(b"a", 9)], [Ok(None), Ok(Some(vec![])), Ok(None)]);
        assert_eq!([clean(b"../a", 0), clean(b"a/../../b", 0), clean(b"a/../b", 1)], [Err(()), Err(()), Err(())]);
        let w = Without(["*.o", "sub", "d/e"].iter().map(|g| Glob::new(g.as_bytes(), false)).collect());
        assert_eq!(["a.o", "x/a.o", "x/sub/y", "sub/", "d/e/f", "x/d/e"].map(|n| w.has(n.as_bytes())), [true; 6]);
        assert_eq!(["a.oo", "subs", "e/d", "d"].map(|n| w.has(n.as_bytes())), [false; 4]);
    }

    fn archive(members: &[(&str, Kind, &str, &str)]) -> Vec<u8> {
        let mut w = Writer::new(Vec::new());
        for (n, k, link, data) in members {
            let mut h = Header::new(n.as_bytes(), *k);
            (h.link, h.mode) = (link.as_bytes().to_vec(), if *k == Kind::Directory { 0o755 } else { 0o644 });
            h.size = data.len() as u64;
            w.header_for_others(&h).unwrap();
            w.write_all(data.as_bytes()).unwrap();
        }
        w.finish().unwrap()
    }

    /// Whatever an archive says, only the folder it is unpacked in changes.
    #[test]
    fn hostile_archives_stay_inside() {
        let root = std::env::temp_dir().join(format!("phai-tar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (into, out) = (root.join("into"), root.join("outside"));
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("keep"), "mine").unwrap();
        let o = out.to_str().unwrap();
        use Kind::{Directory as D, File as F, HardLink as H, Symlink as S};
        let up = "../outside";
        let cases: &[&[(&str, Kind, &str, &str)]] = &[
            &[("../outside/keep", F, "", "bad")],
            &[("a/../../outside/keep", F, "", "bad")],
            &[("l", S, o, ""), ("l/keep", F, "", "bad")],
            &[("l", S, up, ""), ("l/keep", F, "", "bad")],
            &[("l", S, up, ""), ("l/new/x", F, "", "bad")],
            &[("l", S, up, ""), ("l", D, "", "")],
            &[("m", S, "l", ""), ("l", S, o, ""), ("m/keep", F, "", "bad")],
            &[("d/", D, "", ""), ("d/l", S, "../..", ""), ("d/l/outside/keep", F, "", "bad")],
            &[("l", S, "../outside/keep", ""), ("l", F, "", "new")],
            &[("l", S, "../outside/keep", ""), ("h", H, "l", ""), ("h", F, "", "new")],
            &[("h", H, "../outside/keep", ""), ("h", F, "", "bad")],
            &[("l", S, up, ""), ("h", H, "l/keep", ""), ("h", F, "", "bad")],
            &[("l", S, "l", ""), ("l/x", F, "", "bad")],
        ];
        let here = std::env::current_dir().unwrap();
        for (i, c) in cases.iter().enumerate() {
            let _ = std::fs::remove_dir_all(&into);
            std::fs::create_dir_all(&into).unwrap();
            std::fs::write(root.join("a.tar"), archive(c)).unwrap();
            run(&["xf".into(), root.join("a.tar").into(), "-C".into(), into.clone().into()]).unwrap_or_default();
            assert_eq!(std::fs::read_to_string(out.join("keep")).unwrap(), "mine", "{i}");
            assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1, "{i}");
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(out.join("keep")).unwrap().permissions().mode() & 0o777, 0o644, "{i}");
        }
        std::env::set_current_dir(here).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }
}
