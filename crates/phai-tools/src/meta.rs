//! `mkdir`, `rmdir`, `touch`, `ln`, `chmod`, `chown`, `chgrp`, `mknod`, `mkfifo`, `sync`, `fsync`, `truncate`, `link`,
//! `unlink`.

use crate::modes::{self, Mode};
use crate::names::Names;
use crate::time;
use crate::util::*;
use crate::walk::{beside, walk, At, Go, Links, Met, Visit};
use phai_sys::at::{self, current_umask, Dir, Stat, Time};
use std::ffi::{OsStr, OsString};
use std::io;

const HERE: Dir = Dir::HERE;

fn mode_of(cmd: &str, s: &[u8]) -> Result<Mode, i32> {
    Mode::read(s).ok_or_else(|| {
        say(cmd, &format!("not a mode: '{}'", shown(s)));
        1
    })
}

pub fn mkdir(args: &[OsString]) -> Result<i32, i32> {
    let p = options("mkdir", args, &Spec { short: "pm:v", long: &[("parents", 'p'), ("mode=", 'm'), ("verbose", 'v')], first: false })?;
    if p.rest.is_empty() {
        return Err(missing("mkdir"));
    }
    let mask = current_umask();
    // symbolic letters speak from a=rwx, as POSIX has it
    let mode = p.value('m').map(|m| mode_of("mkdir", m)).transpose()?.map(|m| m.on(0o777, false, mask));
    let mut out = Out::new("mkdir");
    let mut code = 0;
    for d in &p.rest {
        let mut made = |path: &[u8]| {
            if p.has('v') {
                out.line(format!("created directory: '{}'", shown(path)).as_bytes());
            }
        };
        if let Err((path, e)) = make(bytes(d), p.has('p'), mode, mask, &mut made) {
            say("mkdir", &format!("cannot make '{}': {}", shown(&path), why(&e)));
            code = 1;
        }
    }
    Ok(out.done(code))
}

/// A folder made, with those on the way (`parents`); its mode never wider for a moment than it ends.
pub fn make(path: &[u8], parents: bool, mode: Option<u32>, mask: u32, made: &mut dyn FnMut(&[u8])) -> Result<(), (Vec<u8>, io::Error)> {
    if parents {
        // each part in turn: those made on the way may be written and entered by their owner (u+wx)
        let mut i = 0;
        while i < path.len() {
            while path.get(i) == Some(&b'/') {
                i += 1;
            }
            while i < path.len() && path[i] != b'/' {
                i += 1;
            }
            if path[i..].iter().all(|&b| b == b'/') {
                break;
            }
            let part = &path[..i];
            let old = at::set_umask(mask & !0o300);
            let r = HERE.mkdir(&os(part), 0o777);
            at::set_umask(old);
            match r {
                Ok(()) => made(part),
                Err(_) if HERE.stat(&os(part), true).is_ok_and(|s| s.is_dir()) => {}
                Err(e) => return Err((part.to_vec(), e)),
            }
        }
    }
    let name = os(path);
    let r = match mode {
        // the umask set aside only for the bits asked for, so no moment is wider than the end
        Some(m) => {
            let old = at::set_umask(0);
            let r = HERE.mkdir(&name, m & 0o1777);
            at::set_umask(old);
            r.and_then(|()| if m & 0o6000 != 0 { HERE.chmod(&name, m) } else { Ok(()) })
        }
        None => HERE.mkdir(&name, 0o777),
    };
    match r {
        Ok(()) => {
            made(path);
            Ok(())
        }
        Err(e) if parents && e.kind() == io::ErrorKind::AlreadyExists && HERE.stat(&name, true).is_ok_and(|s| s.is_dir()) => Ok(()),
        Err(e) => Err((path.to_vec(), e)),
    }
}

pub fn rmdir(args: &[OsString]) -> Result<i32, i32> {
    let p = options("rmdir", args, &Spec { short: "p", long: &[("parents", 'p'), ("ignore-fail-on-non-empty", 'I')], first: false })?;
    if p.rest.is_empty() {
        return Err(missing("rmdir"));
    }
    let mut code = 0;
    for d in &p.rest {
        let mut path = bytes(d).to_vec();
        loop {
            if let Err(e) = HERE.remove(&os(&path), true) {
                if !(p.has('I') && matches!(e.raw_os_error(), Some(39 | 17))) {
                    say_of("rmdir", &path, &e);
                    code = 1;
                }
                break;
            }
            let up = folder_of(&path).to_vec();
            if !p.has('p') || up == b"." || up == b"/" {
                break;
            }
            path = up;
        }
    }
    Ok(code)
}

pub fn touch(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("no-create", 'c'), ("date=", 'd'), ("reference=", 'r'), ("no-dereference", 'h')];
    let p = options("touch", args, &Spec { short: "acfhmd:t:r:", long, first: false })?;
    if p.rest.is_empty() {
        return Err(missing("touch"));
    }
    let clock = time::Clock::here();
    let now = time::now();
    let bad = |s: &[u8]| {
        say("touch", &format!("not a date: '{}'", shown(s)));
        1
    };
    let (mut a, mut m) = (Time::NOW, Time::NOW);
    match p.last_of("dtr") {
        Some('r') => {
            let r = p.value('r').unwrap_or_default();
            let s = HERE.stat(&os(r), !p.has('h')).map_err(|e| {
                say_of("touch", r, &e);
                1
            })?;
            (a, m) = (s.atime, s.mtime);
        }
        Some('t') => {
            let v = p.value('t').unwrap_or_default();
            let c = time::stamp(v, &clock.civil(now.0)).ok_or_else(|| bad(v))?;
            a = Time { sec: clock.moment(&c), nsec: 0 };
            m = a;
        }
        Some(_) => {
            let v = p.value('d').unwrap_or_default();
            let t = time::read(v, &clock, now).ok_or_else(|| bad(v))?;
            a = Time { sec: t.0, nsec: i64::from(t.1) };
            m = a;
        }
        None => {}
    }
    if p.has('a') && !p.has('m') {
        m = Time::KEEP;
    }
    if p.has('m') && !p.has('a') {
        a = Time::KEEP;
    }
    let mut code = 0;
    for f in &p.rest {
        let mut r = HERE.set_times(f, a, m, !p.has('h'));
        if r.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
            if p.has('c') || p.has('h') {
                if p.has('c') {
                    continue;
                }
            } else {
                r = HERE.open(f, at::O_WRONLY | at::O_CREAT | at::O_NOCTTY | at::O_NONBLOCK, 0o666).and_then(|_| {
                    // made just now: only a time asked for is still to be set
                    if (a, m) == (Time::NOW, Time::NOW) {
                        Ok(())
                    } else {
                        HERE.set_times(f, a, m, true)
                    }
                });
            }
        }
        if let Err(e) = r {
            say_of("touch", bytes(f), &e);
            code = 1;
        }
    }
    Ok(code)
}

pub fn ln(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("symbolic", 's'), ("force", 'f'), ("no-dereference", 'n'), ("no-target-directory", 'T'), ("verbose", 'v'), ("target-directory=", 't')];
    let p = options("ln", args, &Spec { short: "sfnTvLPt:", long, first: false })?;
    let mut files = p.rest.clone();
    let (dest, into) = if let Some(t) = p.value('t') {
        if files.is_empty() {
            return Err(missing("ln"));
        }
        (os(t), true)
    } else {
        match files.len() {
            0 => return Err(missing("ln")),
            1 => (OsString::from("."), true),
            n => {
                let Some(d) = files.pop() else { return Err(missing("ln")) };
                if n > 2 && p.has('T') {
                    return Err(usage("ln", "-T takes two names", "-T ใช้กับสองชื่อเท่านั้น"));
                }
                // -n: a link to a folder is a name to take, not a folder to go into
                let into = !p.has('T') && HERE.stat(&d, !p.has('n')).is_ok_and(|s| s.is_dir());
                if n > 2 && !into {
                    say("ln", &format!("not a folder: '{}'", shown(bytes(&d))));
                    return Ok(1);
                }
                (d, into)
            }
        }
    };
    let mut out = Out::new("ln");
    let mut code = 0;
    for f in &files {
        let to = if into { os(&join(bytes(&dest), last_name(bytes(f)))) } else { dest.clone() };
        match link(f, &to, p.has('s'), p.has('f'), p.last_of("LP") == Some('L')) {
            Ok(()) => {
                if p.has('v') {
                    out.line(format!("'{}' -> '{}'", shown(bytes(&to)), shown(bytes(f))).as_bytes());
                }
            }
            Err(e) => {
                say("ln", &format!("{} -> {}: {}", shown(bytes(&to)), shown(bytes(f)), why(&e)));
                code = 1;
            }
        }
    }
    Ok(out.done(code))
}

/// `to` made a link. With `force` what is there goes only once the new link is made beside it: never a moment without
/// either, and nothing lost when the link cannot be made.
pub fn link(from: &OsStr, to: &OsStr, symbolic: bool, force: bool, follow: bool) -> io::Result<()> {
    let one = |dir: &Dir, name: &OsStr| if symbolic { dir.symlink(from, name) } else { dir.link(&HERE, from, name, follow) };
    match one(&HERE, to) {
        Err(e) if force && e.kind() == io::ErrorKind::AlreadyExists => {
            let there = HERE.stat(to, false)?;
            if there.is_dir() {
                return Err(io::Error::from_raw_os_error(21));
            }
            if !symbolic {
                let a = HERE.stat(from, follow)?;
                // the same file by two names already: done; by the same name: nothing to do, and nothing removed
                if a.id() == there.id() {
                    return if same_name(from, to) { Err(io::Error::other("the same file")) } else { Ok(()) };
                }
            }
            let (dir, name) = beside(to)?;
            let new = near(|n| one(&dir, n))?;
            let r = dir.rename(&new, &dir, &name);
            if r.is_err() {
                let _ = dir.remove(&new, false);
            }
            r
        }
        r => r,
    }
}

/// Two paths that are one name in one folder.
pub fn same_name(a: &OsStr, b: &OsStr) -> bool {
    let folder = |p: &OsStr| HERE.stat(&os(folder_of(bytes(p))), true).map(|s| s.id()).ok();
    last_name(bytes(a)) == last_name(bytes(b)) && folder(a).is_some() && folder(a) == folder(b)
}

/// Makes something under a name of our own (`make` is given it, and refuses with EEXIST one that is taken).
pub fn near(make: impl Fn(&OsStr) -> io::Result<()>) -> io::Result<OsString> {
    for n in 0..1000u32 {
        let name = own_name();
        match make(&name) {
            Ok(()) => return Ok(name),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && n < 999 => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::from_raw_os_error(17))
}

/// `.phai-` and 12 letters nobody can guess.
pub fn own_name() -> OsString {
    let r: [u8; 6] = phai_sys::random::bytes();
    os(format!(".phai-{}", r.iter().map(|b| format!("{b:02x}")).collect::<String>()).as_bytes())
}

/// What chmod, chown and chgrp share: a change made to operands, and with -R to all in them.
struct Change<'a> {
    cmd: &'static str,
    code: i32,
    quiet: bool,
    /// -v: every file said; -c: those changed.
    every: bool,
    changed: bool,
    out: Out,
    recursive: bool,
    /// A link is changed itself, not what it leads to.
    itself: bool,
    links: Links,
    what: What<'a>,
}

enum What<'a> {
    Mode(&'a Mode, u32),
    Owner(Option<u32>, Option<u32>),
}

impl Change<'_> {
    fn fail(&mut self, path: &[u8], e: &io::Error) {
        if !self.quiet {
            say_of(self.cmd, path, e);
        }
        self.code = 1;
    }

    fn told(&mut self, path: &[u8], st: &Stat, m: u32) {
        let (words, other) = match &self.what {
            What::Mode(..) => (format!("mode of '{}' changed to {:04o} ({})", shown(path), m, &modes::text(m)[1..]), m != st.rights()),
            What::Owner(u, g) => {
                (format!("changed ownership of '{}' to {}:{}", shown(path), u.unwrap_or(st.uid), g.unwrap_or(st.gid)), u.unwrap_or(st.uid) != st.uid || g.unwrap_or(st.gid) != st.gid)
            }
        };
        if self.every || (self.changed && other) {
            self.out.line(words.as_bytes());
        }
    }

    /// `name` in `dir`, looked at as `st`; `leads`: it is a link that is to be followed.
    fn one(&mut self, dir: &Dir, name: &OsStr, path: &[u8], st: &Stat, leads: bool) {
        let (r, m) = match &self.what {
            What::Mode(mode, mask) => {
                let m = mode.on(st.rights(), st.is_dir(), *mask);
                let r = if leads { std::fs::set_permissions(name, std::os::unix::fs::PermissionsExt::from_mode(m)) } else { dir.chmod(name, m) };
                (r, m)
            }
            What::Owner(u, g) => (dir.chown(name, *u, *g, leads), 0),
        };
        match r {
            Ok(()) => self.told(path, st, m),
            Err(e) => self.fail(path, &e),
        }
    }

    fn operand(&mut self, f: &OsStr) {
        let path = bytes(f).to_vec();
        if self.recursive {
            let links = self.links;
            walk(f, links, self);
            return;
        }
        match HERE.stat(f, !self.itself) {
            Ok(st) => self.one(&HERE, f, &path, &st, !self.itself),
            Err(e) => self.fail(&path, &e),
        }
    }

    /// A folder that is still to be read is changed before when that opens it, after when that shuts it.
    fn before(&self, st: &Stat) -> bool {
        match &self.what {
            What::Mode(m, mask) => m.on(st.rights(), true, *mask) & 0o500 == 0o500,
            What::Owner(..) => false,
        }
    }
}

impl Visit for Change<'_> {
    fn enter(&mut self, m: &Met) -> Go {
        if m.st.is_link() && matches!(self.what, What::Mode(..)) {
            return Go::On; // a link has no rights of its own
        }
        if m.st.is_dir() && !self.before(m.st) {
            return Go::In;
        }
        let leads = self.leads(m);
        self.one(m.dir, m.name, m.path, m.st, leads);
        Go::In
    }
    fn leave(&mut self, m: &Met, _: bool) -> Go {
        if !self.before(m.st) {
            let leads = self.leads(m);
            self.one(m.dir, m.name, m.path, m.st, leads);
        }
        Go::On
    }
    fn trouble(&mut self, path: &[u8], _: At, e: io::Error) {
        self.fail(path, &e);
    }
}

impl Change<'_> {
    /// Was it come to through a link that is followed? Then what it leads to is changed.
    fn leads(&self, m: &Met) -> bool {
        match self.links {
            Links::Never => false,
            Links::First if m.depth > 0 => false,
            _ => !m.st.is_link() && m.dir.stat(m.name, false).is_ok_and(|s| s.is_link()),
        }
    }
}

pub fn chmod(args: &[OsString]) -> Result<i32, i32> {
    // `chmod -x f`: a mode may begin with a minus, and then it is no option
    let mut args = args.to_vec();
    let like = |a: &[u8]| a.len() > 1 && a[0] == b'-' && a[1..].iter().next().is_some_and(|b| b"rwxXstugo".contains(b));
    if let Some(i) = args.iter().take_while(|a| bytes(a) != b"--").position(|a| !bytes(a).starts_with(b"-") || like(bytes(a))) {
        if like(bytes(&args[i])) {
            args.insert(i, "--".into());
            // what is an option after it still is one
            let (flags, rest): (Vec<_>, Vec<_>) = args[i + 2..].iter().cloned().partition(|a| matches!(bytes(a), [b'-', b @ ..] if !b.is_empty() && b.iter().all(|c| b"Rvcf".contains(c))));
            args.truncate(i + 2);
            args.extend(rest);
            for f in flags {
                args.insert(i, f);
            }
        }
    }
    let long = &[("recursive", 'R'), ("verbose", 'v'), ("changes", 'c'), ("silent", 'f'), ("quiet", 'f')];
    let p = options("chmod", &args, &Spec { short: "Rvcf", long, first: false })?;
    if p.rest.len() < 2 {
        return Err(missing("chmod"));
    }
    let mode = mode_of("chmod", bytes(&p.rest[0]))?;
    let mut c = Change {
        cmd: "chmod",
        code: 0,
        quiet: p.has('f'),
        every: p.has('v'),
        changed: p.has('c'),
        out: Out::new("chmod"),
        recursive: p.has('R'),
        itself: false,
        links: Links::First,
        what: What::Mode(&mode, current_umask()),
    };
    for f in &p.rest[1..] {
        c.operand(f);
    }
    Ok(c.out.done(c.code))
}

fn owner(cmd: &'static str, args: &[OsString]) -> Result<i32, i32> {
    let long = &[("recursive", 'R'), ("no-dereference", 'h'), ("verbose", 'v'), ("changes", 'c'), ("silent", 'f'), ("quiet", 'f')];
    let p = options(cmd, args, &Spec { short: "RhHLPvcf", long, first: false })?;
    if p.rest.len() < 2 {
        return Err(missing(cmd));
    }
    let names = Names::read();
    let spec = bytes(&p.rest[0]);
    let who = if cmd == "chgrp" { names.gid(spec).map(|g| (None, Some(g))).ok_or_else(|| format!("no group called '{}'", shown(spec))) } else { names.owner(spec) };
    let (u, g) = who.map_err(|e| {
        say(cmd, &e);
        1
    })?;
    let mut c = Change {
        cmd,
        code: 0,
        quiet: p.has('f'),
        every: p.has('v'),
        changed: p.has('c'),
        out: Out::new(cmd),
        recursive: p.has('R'),
        itself: p.has('h'),
        links: match p.last_of("HLP") {
            Some('H') => Links::First,
            Some('L') => Links::Always,
            _ => Links::Never,
        },
        what: What::Owner(u, g),
    };
    for f in &p.rest[1..] {
        c.operand(f);
    }
    Ok(c.out.done(c.code))
}

pub fn chown(args: &[OsString]) -> Result<i32, i32> {
    owner("chown", args)
}
pub fn chgrp(args: &[OsString]) -> Result<i32, i32> {
    owner("chgrp", args)
}

pub fn mknod(args: &[OsString]) -> Result<i32, i32> {
    let p = options("mknod", args, &Spec { short: "m:", long: &[("mode=", 'm')], first: false })?;
    let [name, kind, rest @ ..] = &p.rest[..] else { return Err(missing("mknod")) };
    let number = |s: &OsString| -> Option<u32> {
        let s = s.to_str()?;
        match s.strip_prefix("0x") {
            Some(h) => u32::from_str_radix(h, 16).ok(),
            None => s.parse().ok(),
        }
    };
    let kind = bytes(kind);
    let (k, dev) = match (kind, rest) {
        (b"p", []) => (at::S_IFIFO, 0),
        (b"b" | b"c" | b"u", [a, b]) => match (number(a), number(b)) {
            (Some(a), Some(b)) => (if kind == b"b" { at::S_IFBLK } else { at::S_IFCHR }, at::makedev(a, b)),
            _ => {
                say("mknod", "a device's two numbers are needed");
                return Ok(1);
            }
        },
        _ => return Err(usage("mknod", "NAME p, or NAME b|c MAJOR MINOR", "ชื่อ p หรือ ชื่อ b|c เลขหลัก เลขรอง")),
    };
    special("mknod", std::slice::from_ref(name), &p, k, dev)
}

pub fn mkfifo(args: &[OsString]) -> Result<i32, i32> {
    let p = options("mkfifo", args, &Spec { short: "m:", long: &[("mode=", 'm')], first: false })?;
    if p.rest.is_empty() {
        return Err(missing("mkfifo"));
    }
    special("mkfifo", &p.rest, &p, at::S_IFIFO, 0)
}

fn special(cmd: &str, names: &[OsString], p: &Parsed, kind: u32, dev: u64) -> Result<i32, i32> {
    let mask = current_umask();
    let mode = p.value('m').map(|m| mode_of(cmd, m)).transpose()?.map(|m| m.on(0o666, false, mask));
    let mut code = 0;
    for n in names {
        let old = mode.map(|_| at::set_umask(0));
        let r = HERE.mknod(n, kind | mode.unwrap_or(0o666), dev);
        if let Some(o) = old {
            at::set_umask(o);
        }
        if let Err(e) = r {
            say_of(cmd, bytes(n), &e);
            code = 1;
        }
    }
    Ok(code)
}

pub fn sync(args: &[OsString]) -> Result<i32, i32> {
    let p = options("sync", args, &Spec { short: "df", long: &[("data", 'd'), ("file-system", 'f')], first: false })?;
    if p.rest.is_empty() {
        phai_sys::procs::sync_all();
        return Ok(0);
    }
    Ok(flush("sync", &p))
}

pub fn fsync(args: &[OsString]) -> Result<i32, i32> {
    let p = options("fsync", args, &Spec { short: "d", long: &[], first: false })?;
    if p.rest.is_empty() {
        return Err(missing("fsync"));
    }
    Ok(flush("fsync", &p))
}

fn flush(cmd: &str, p: &Parsed) -> i32 {
    let mut code = 0;
    for f in &p.rest {
        let r = HERE.open(f, at::O_RDONLY | at::O_NONBLOCK | at::O_NOCTTY, 0).and_then(|h| {
            if p.has('f') {
                phai_sys::procs::sync_file_system(&h)
            } else if p.has('d') {
                h.sync_data()
            } else {
                h.sync_all()
            }
        });
        if let Err(e) = r {
            say_of(cmd, bytes(f), &e);
            code = 1;
        }
    }
    code
}

pub fn truncate(args: &[OsString]) -> Result<i32, i32> {
    let p = options("truncate", args, &Spec { short: "cs:", long: &[("size=", 's'), ("no-create", 'c')], first: false })?;
    let Some(s) = p.value('s') else { return Err(needs_size()) };
    if p.rest.is_empty() {
        return Err(missing("truncate"));
    }
    let (sign, digits) = match s.first() {
        Some(c @ (b'+' | b'-')) => (*c, &s[1..]),
        _ => (0, s),
    };
    let Some(n) = size(digits) else {
        say("truncate", &format!("not a size: '{}'", shown(s)));
        return Ok(1);
    };
    let mut code = 0;
    for f in &p.rest {
        let r = HERE.open(f, at::O_WRONLY | at::O_NONBLOCK | if p.has('c') { 0 } else { at::O_CREAT }, 0o666).and_then(|h| {
            let now = h.metadata()?.len();
            h.set_len(match sign {
                b'+' => now.saturating_add(n),
                b'-' => now.saturating_sub(n),
                _ => n,
            })
        });
        match r {
            Err(e) if p.has('c') && e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => {
                say_of("truncate", bytes(f), &e);
                code = 1;
            }
            Ok(()) => {}
        }
    }
    Ok(code)
}

fn needs_size() -> i32 {
    usage("truncate", "-s SIZE is needed", "ต้องบอกขนาดด้วย -s")
}

pub fn unlink(args: &[OsString]) -> Result<i32, i32> {
    let p = options("unlink", args, &Spec { short: "", long: &[], first: false })?;
    let [f] = &p.rest[..] else { return Err(missing("unlink")) };
    Ok(match HERE.remove(f, false) {
        Ok(()) => 0,
        Err(e) => {
            say_of("unlink", bytes(f), &e);
            1
        }
    })
}

pub fn link_cmd(args: &[OsString]) -> Result<i32, i32> {
    let p = options("link", args, &Spec { short: "", long: &[], first: false })?;
    let [a, b] = &p.rest[..] else { return Err(missing("link")) };
    Ok(match HERE.link(&HERE, a, b, false) {
        Ok(()) => 0,
        Err(e) => {
            say_of("link", bytes(b), &e);
            1
        }
    })
}
