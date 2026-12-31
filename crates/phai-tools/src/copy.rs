//! `cp`, and the copying `mv` does between two disks. What is there already keeps its rights, its owner and its other names,
//! as POSIX has it; a device or a FIFO is written to, never replaced. A plain file is written whole beside the old one and
//! put in its place in one step, so a full disk or a power cut never leaves half of it where the old one was; where that
//! cannot be (another's file, a file of several names) it is written in place.

use crate::meta::{near, own_name};
use crate::steps::step;
use crate::util::*;
use crate::walk::{beside, walk, At, Go, Links, Met, Trail, Visit};
use phai_sys::acl;
use phai_sys::at::{self, current_umask, Dir, Stat, Time};
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};

const HERE: Dir = Dir::HERE;

/// What stands at the target already.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Old {
    /// Written over; what cannot be opened is an error.
    #[default]
    Over,
    /// -f: what cannot be opened is taken away first.
    Force,
    /// -i.
    Ask,
    /// -n.
    Leave,
}

#[derive(Default)]
pub struct How {
    pub recursive: bool,
    /// Rights, owner, times, ACLs and attributes too.
    pub keep: bool,
    /// Files of several names among those copied are one file again.
    pub names: bool,
    pub old: Old,
    /// -l and -s: a name for the file instead of a copy.
    pub hard: bool,
    pub soft: bool,
    pub newer: bool,
    pub said: bool,
}

pub struct Copy {
    cmd: &'static str,
    how: How,
    umask: u32,
    pub code: i32,
    out: Out,
    /// The target: the folder it is in, its name there, and what to call it.
    top: Dir,
    name: OsString,
    path: Vec<u8>,
    trail: Option<Trail>,
    /// Folders made by this run: one met again on the way is our own work, not to be copied.
    made: HashSet<(u64, u64)>,
    /// A file of several names, where it was copied to and what that is.
    several: HashMap<(u64, u64), (Vec<u8>, (u64, u64))>,
    /// For mv: every name copied, as it was then.
    pub record: Option<HashMap<(u64, u64), (u64, Time)>>,
    source: usize,
    links: Links,
    /// For each folder being filled: was it made here, or was it there.
    ours: Vec<bool>,
}

fn e(n: i32) -> io::Error {
    io::Error::from_raw_os_error(n)
}

impl Copy {
    pub fn new(cmd: &'static str, how: How) -> Copy {
        Copy {
            cmd,
            how,
            umask: current_umask(),
            code: 0,
            out: Out::new(cmd),
            top: HERE,
            name: OsString::new(),
            path: Vec::new(),
            trail: None,
            made: HashSet::new(),
            several: HashMap::new(),
            record: None,
            source: 0,
            links: Links::Never,
            ours: Vec::new(),
        }
    }

    pub fn done(self) -> i32 {
        self.out.done(self.code)
    }

    /// `from` copied to be `to`.
    pub fn run(&mut self, from: &OsStr, links: Links, to: &OsStr) {
        let r = beside(to);
        let (top, name) = match r {
            Ok(v) => v,
            Err(x) => return self.fail(bytes(to), &x),
        };
        // `a/` is a folder, whatever is copied to it
        let slash = bytes(to).ends_with(b"/") && bytes(to).iter().any(|&b| b != b'/');
        if slash && !HERE.stat(from, links != Links::Never).is_ok_and(|s| s.is_dir()) && !HERE.stat(to, true).is_ok_and(|s| s.is_dir()) {
            return self.fail(bytes(to), &e(20));
        }
        self.source = bytes(from).len();
        self.links = links;
        (self.top, self.name) = (top, name);
        self.path = bytes(to).to_vec();
        self.trail = None;
        self.ours.clear();
        walk(from, links, self);
    }

    fn fail(&mut self, path: &[u8], x: &io::Error) {
        say_of(self.cmd, path, x);
        self.code = 1;
    }

    fn target(&self, m: &Met) -> Vec<u8> {
        if m.depth == 0 {
            return self.path.clone();
        }
        let mut p = self.path.clone();
        if !p.ends_with(b"/") {
            p.push(b'/');
        }
        let mut rest = &m.path[self.source..];
        while rest.first() == Some(&b'/') {
            rest = &rest[1..];
        }
        p.extend_from_slice(rest);
        p
    }

    fn one(&mut self, m: &Met) -> io::Result<bool> {
        let hold;
        let name;
        let dir = match (&self.trail, m.depth) {
            (Some(t), 1..) => {
                name = m.name.to_os_string();
                t.here()
            }
            (_, 0) => {
                hold = self.top.hold(OsStr::new("."))?;
                name = self.name.clone();
                &hold
            }
            // the folder above could not be made: said already
            _ => return Ok(false),
        };
        let there = match dir.stat(&name, false) {
            Ok(s) => Some(s),
            Err(x) if x.kind() == io::ErrorKind::NotFound => None,
            Err(x) => return Err(x),
        };
        // what it leads to when it is a link; None when that is nothing
        let real = match &there {
            Some(s) if s.is_link() => dir.stat(&name, true).ok(),
            s => s.clone(),
        };
        let target = self.target(m);
        if let Some(t) = &there {
            if real.as_ref().is_some_and(|r| r.is_dir()) && !(t.is_link() && m.st.is_link()) {
                return Err(io::Error::other(format!("cannot take the place of the folder '{}'", shown(&target))));
            }
            let same = if m.st.is_link() || self.how.hard || self.how.soft { t.id() == m.st.id() } else { real.as_ref().is_some_and(|r| r.id() == m.st.id()) };
            if same {
                return Err(io::Error::other(format!("'{}' is the same file", shown(&target))));
            }
            if self.how.old == Old::Leave {
                return Ok(false);
            }
            if self.how.newer && real.as_ref().unwrap_or(t).mtime >= m.st.mtime {
                return Ok(false);
            }
            if self.how.old == Old::Ask && !ask(self.cmd, &format!("overwrite '{}'", shown(&target))) {
                return Ok(false);
            }
        }
        let force = there.is_some();
        if self.how.hard || self.how.soft {
            let from = os(m.path);
            let make = |n: &OsStr| if self.how.soft { dir.symlink(&from, n) } else { dir.link(m.dir, m.name, n, false) };
            put(dir, &name, force, make)?;
            return Ok(true);
        }
        let several = self.how.names && m.st.nlink > 1;
        if several {
            if let Some((first, id)) = self.several.get(&m.st.id()) {
                let first = os(first);
                let r = put(dir, &name, force, |n| dir.link(&HERE, &first, n, false));
                // a path too long to say, or somebody changed it: a copy of its own
                if r.is_ok() && dir.stat(&name, false).is_ok_and(|s| s.id() == *id) {
                    return Ok(true);
                }
            }
        }
        match m.st.kind() {
            at::S_IFLNK => {
                let to = m.dir.read_link(m.name)?;
                put(dir, &name, force, |n| dir.symlink(&to, n))?;
                step("link made");
                if self.how.keep {
                    let r = dir.chown(&name, Some(m.st.uid), Some(m.st.gid), false);
                    let r = r.or_else(mine_only).and_then(|()| dir.set_times(&name, m.st.atime, m.st.mtime, false));
                    if let Err(x) = r {
                        self.fail(&target, &x);
                    }
                }
            }
            at::S_IFREG => self.file(m, dir, &name, &target, there.as_ref(), real.as_ref())?,
            _ if self.how.recursive => {
                let mode = if self.how.keep { 0o600 } else { m.st.rights() & 0o777 };
                put(dir, &name, force, |n| dir.mknod(n, m.st.kind() | mode, m.st.rdev))?;
                step("special file made");
                if self.how.keep {
                    let own = dir.chown(&name, Some(m.st.uid), Some(m.st.gid), false);
                    let rights = if own.is_err() { m.st.rights() & 0o1777 } else { m.st.rights() };
                    let r = own.or_else(mine_only).and_then(|()| dir.set_times(&name, m.st.atime, m.st.mtime, false)).and_then(|()| dir.chmod(&name, rights));
                    if let Err(x) = r {
                        self.fail(&target, &x);
                    }
                }
            }
            // without -R a device or a FIFO is read, and what comes out is copied
            _ => self.file(m, dir, &name, &target, there.as_ref(), real.as_ref())?,
        }
        if several {
            if let Ok(s) = self.trail.as_ref().filter(|_| m.depth > 0).map_or(&self.top, |t| t.here()).stat(&name, false) {
                self.several.insert(m.st.id(), (target, s.id()));
            }
        }
        Ok(true)
    }

    fn file(&self, m: &Met, dir: &Dir, name: &OsStr, target: &[u8], there: Option<&Stat>, real: Option<&Stat>) -> io::Result<()> {
        let mut from = m.dir.open(m.name, at::O_RDONLY | at::O_NOCTTY | if m.st.is_file() { at::O_NONBLOCK } else { 0 }, 0)?;
        let new_mode = if self.how.keep { 0o600 } else { m.st.rights() & 0o777 };
        let flags = at::O_WRONLY | at::O_NOCTTY;
        match (there, real) {
            (None, _) => {
                let to = dir.open(name, flags | at::O_CREAT | at::O_EXCL, new_mode)?;
                step("file made");
                let r = self.fill(m, &mut from, &to, None);
                // half a copy under the name of a whole one is worse than none
                if r.is_err() {
                    let _ = dir.remove(name, false);
                }
                r
            }
            (Some(_), None) => {
                // a link that leads nowhere: written through when it was named, never when it was only met in a tree
                if m.depth > 0 {
                    return Err(io::Error::other(format!("'{}' is a link that leads nowhere", shown(target))));
                }
                let to = dir.open(name, flags | at::O_CREAT, new_mode)?;
                self.fill(m, &mut from, &to, None)
            }
            (Some(t), Some(r)) => {
                if r.is_file() && !t.is_link() && r.nlink == 1 && m.st.is_file() {
                    match self.replace(m, &mut from, dir, name, r) {
                        Some(done) => return done,
                        None => from.seek(SeekFrom::Start(0))?,
                    };
                }
                let open = dir.open(name, flags | if r.is_file() { at::O_TRUNC } else { 0 }, 0);
                let to = match open {
                    Err(_) if self.how.old == Old::Force && r.is_file() => {
                        dir.remove(name, false)?;
                        dir.open(name, flags | at::O_CREAT | at::O_EXCL, new_mode)?
                    }
                    o => o?,
                };
                self.fill(m, &mut from, &to, Some(r))
            }
        }
    }

    /// The new one whole beside the old, with the old one's owner, rights and attributes, then in its place. None when that
    /// cannot be, and it is to be written in place.
    fn replace(&self, m: &Met, from: &mut File, dir: &Dir, name: &OsStr, old: &Stat) -> Option<io::Result<()>> {
        // one may write in a folder and not to a file in it: the file's own rights say
        if !dir.may(name, 2) {
            return None;
        }
        let hold = dir.open(name, at::O_RDONLY | at::O_NOFOLLOW | at::O_NONBLOCK, 0).ok()?;
        let kept = at::attributes(&hold).ok()?;
        let made = std::cell::RefCell::new(None);
        let new = near(|n| {
            *made.borrow_mut() = Some(dir.open(n, at::O_WRONLY | at::O_CREAT | at::O_EXCL, 0o600)?);
            Ok(())
        })
        .ok()?;
        let to = made.into_inner()?;
        step("new file beside the old");
        let as_old = (|| -> io::Result<()> {
            std::os::unix::fs::fchown(&to, Some(old.uid), Some(old.gid))?;
            for (k, v) in &kept {
                at::set_attribute(&to, k, v)?;
            }
            at::set_rights(&to, old.rights())
        })();
        if as_old.is_err() {
            let _ = dir.remove(&new, false);
            return None;
        }
        let r = self.fill(m, from, &to, Some(old)).and_then(|()| {
            step("new file whole");
            dir.rename(&new, dir, name)
        });
        if r.is_err() {
            let _ = dir.remove(&new, false);
        }
        step("in its place");
        Some(r)
    }

    /// What is in `from` put in `to`, its holes left holes, then what is kept beside it.
    fn fill(&self, m: &Met, from: &mut File, to: &File, old: Option<&Stat>) -> io::Result<()> {
        if m.st.is_file() && m.st.blocks * 512 < m.st.size {
            sparse(from, to, m.st.size)?;
        } else {
            io::copy(from, &mut &*to)?;
        }
        step("filled");
        if self.how.keep {
            dress(from, to, m.st)?;
        } else if old.is_some_and(|o| o.mode & 0o6000 != 0) {
            // written over: it runs as its owner no more
            let _ = at::set_rights(to, old.map_or(0, |o| o.rights() & 0o1777));
        }
        step("dressed");
        Ok(())
    }

    fn folder(&mut self, m: &Met) -> io::Result<bool> {
        let target = self.target(m);
        if !self.how.recursive {
            return Err(io::Error::other("is a folder (-r copies it and all in it)"));
        }
        if self.made.contains(&m.st.id()) {
            return Err(io::Error::other("is what is being made: not copied into itself"));
        }
        if m.depth == 0 && inside(&self.top, m.st.id()) {
            return Err(io::Error::other(format!("cannot be copied into itself ('{}')", shown(&target))));
        }
        let name = if m.depth == 0 { self.name.clone() } else { m.name.to_os_string() };
        let top;
        let dir = match (&self.trail, m.depth) {
            (Some(t), 1..) => t.here(),
            (_, 0) => {
                top = self.top.hold(OsStr::new("."))?;
                &top
            }
            _ => return Ok(false),
        };
        let ours = match dir.mkdir(&name, 0o700) {
            Ok(()) => true,
            // a folder there, or a link to one, is filled as it is
            Err(x) if x.kind() == io::ErrorKind::AlreadyExists => match dir.stat(&name, true) {
                Ok(s) if s.is_dir() => false,
                _ => return Err(io::Error::other(format!("cannot take the place of the file '{}'", shown(&target)))),
            },
            Err(x) => return Err(x),
        };
        step("folder made");
        let id = dir.stat(&name, !ours)?.id();
        if m.depth == 0 {
            self.trail = Some(Trail::new(dir.open_dir(&name, !ours)?)?);
        } else if let Some(t) = &mut self.trail {
            t.down(&name, Some(id), !ours)?;
        }
        if ours {
            self.made.insert(id);
        }
        self.ours.push(ours);
        Ok(true)
    }
}

/// Somebody who may not give files away keeps them: not an error (chown(2) is root's).
fn mine_only(x: io::Error) -> io::Result<()> {
    if x.raw_os_error() == Some(1) && phai_sys::procs::who().1 != 0 {
        Ok(())
    } else {
        Err(x)
    }
}

/// `name` made by `make`; with `there` made beside it and put in its place.
fn put(dir: &Dir, name: &OsStr, there: bool, make: impl Fn(&OsStr) -> io::Result<()>) -> io::Result<()> {
    if !there {
        return make(name);
    }
    let new = near(&make)?;
    let r = dir.rename(&new, dir, name);
    // renaming a file onto another name of itself does nothing, and leaves both
    if r.is_err() || dir.stat(&new, false).is_ok() {
        let _ = dir.remove(&new, false);
    }
    r
}

/// Is `dir` the folder `id`, or in it?
pub fn inside(dir: &Dir, id: (u64, u64)) -> bool {
    let dot = OsStr::new(".");
    let Ok(mut d) = dir.hold(dot) else { return false };
    let mut last = None;
    loop {
        let Ok(s) = d.stat(dot, false) else { return false };
        if s.id() == id {
            return true;
        }
        if last == Some(s.id()) {
            return false;
        }
        last = Some(s.id());
        match d.hold(OsStr::new("..")) {
            Ok(u) => d = u,
            Err(_) => return false,
        }
    }
}

/// Data copied piece by piece, what lies between left a hole.
fn sparse(from: &mut File, to: &File, size: u64) -> io::Result<()> {
    let mut at = 0;
    let mut to = to;
    loop {
        let data = match at::next_data(from, at) {
            Ok(Some(d)) => d,
            Ok(None) => break,
            Err(_) => {
                // the file system does not say where: all of it
                from.seek(SeekFrom::Start(at))?;
                to.seek(SeekFrom::Start(at))?;
                io::copy(from, &mut to)?;
                return Ok(());
            }
        };
        let end = at::next_hole(from, data)?.unwrap_or(size).max(data + 1);
        from.seek(SeekFrom::Start(data))?;
        to.seek(SeekFrom::Start(data))?;
        let n = io::copy(&mut io::Read::take(&mut *from, end - data), &mut to)?;
        if n < end - data {
            break;
        }
        at = end;
    }
    let long = from.metadata()?.len();
    if to.metadata()?.len() < long {
        to.set_len(long)?;
    }
    to.flush()
}

/// What is kept beside a file or a folder given to the copy: owner, attributes, ACLs, times, rights. Set-id bits only
/// when the owner is the same; an ACL the disk cannot keep never leaves more rights than it gave.
fn dress(from: &File, to: &File, st: &Stat) -> io::Result<()> {
    let own = std::os::unix::fs::fchown(to, Some(st.uid), Some(st.gid));
    let mut mode = if own.is_err() { st.rights() & 0o1777 } else { st.rights() };
    own.or_else(mine_only)?;
    let mut lost = None;
    for (k, v) in at::attributes(from)? {
        if let Err(x) = at::set_attribute(to, &k, &v) {
            if k == acl::ACCESS {
                // the group's rights shown by the mode are the mask's: without the list, the group's own
                if let Some(a) = acl::from_xattr(&v) {
                    let perm = |tag| a.iter().find(|e| e.tag == tag).map_or(7, |e| u32::from(e.perm));
                    mode = mode & !0o070 | (perm(acl::GROUP_OBJ) & perm(acl::MASK)) << 3;
                }
            }
            if bytes(&k).starts_with(b"user.") || bytes(&k).starts_with(b"system.posix_acl") {
                lost = Some((k, x));
            }
        }
    }
    let t = |t: Time| std::time::UNIX_EPOCH + std::time::Duration::new(t.sec.max(0) as u64, t.nsec as u32);
    let r = if st.atime.sec >= 0 && st.mtime.sec >= 0 {
        to.set_times(std::fs::FileTimes::new().set_accessed(t(st.atime)).set_modified(t(st.mtime)))
    } else {
        // before 1970: by its name in /proc, as std's times begin there
        use std::os::fd::AsRawFd;
        HERE.set_times(OsStr::new(&format!("/proc/self/fd/{}", to.as_raw_fd())), st.atime, st.mtime, true)
    };
    r?;
    at::set_rights(to, mode)?;
    match lost {
        Some((k, x)) => Err(io::Error::other(format!("'{}' could not be kept: {}", shown(bytes(&k)), why(&x)))),
        None => Ok(()),
    }
}

impl Visit for Copy {
    fn enter(&mut self, m: &Met) -> Go {
        let dir = m.st.is_dir() && !self.how.soft;
        let followed = self.links == Links::Always || self.links == Links::First && m.depth == 0;
        let r = if followed && m.st.is_link() && !self.how.soft {
            // to be followed, and it leads nowhere
            Err(e(2))
        } else if dir { self.folder(m) } else { self.one(m) };
        match r {
            Ok(done) => {
                if let (true, false, Some(r)) = (done, dir, &mut self.record) {
                    r.insert(m.st.id(), (m.st.size, m.st.mtime));
                }
                if self.how.said && done {
                    let t = self.target(m);
                    self.out.line(format!("'{}' -> '{}'", shown(m.path), shown(&t)).as_bytes());
                }
                if dir && done {
                    Go::In
                } else {
                    Go::On
                }
            }
            Err(x) => {
                self.fail(m.path, &x);
                Go::On
            }
        }
    }

    fn leave(&mut self, m: &Met, whole: bool) -> Go {
        let ours = self.ours.pop();
        let left = match &mut self.trail {
            Some(t) if m.depth > 0 => t.up(),
            _ => self.trail.take().map_or(Ok(None), |mut t| t.up()),
        };
        let r = left.and_then(|d| {
            let Some(d) = d else { return Ok(()) };
            let to = d.open(OsStr::new("."), at::O_RDONLY | 0o200000, 0)?;
            if self.how.keep {
                let from = m.dir.open_dir(m.name, true).and_then(|f| f.open(OsStr::new("."), at::O_RDONLY | 0o200000, 0));
                match from {
                    Ok(f) => dress(&f, &to, m.st),
                    // one that could not be read was said; its copy is shut as it was
                    Err(_) if !whole => at::set_rights(&to, m.st.rights() & 0o1777),
                    Err(x) => Err(x),
                }
            } else if ours == Some(true) {
                at::set_rights(&to, m.st.rights() & 0o1777 & !self.umask)
            } else {
                Ok(())
            }
        });
        step("folder dressed");
        if let Err(x) = r {
            let t = self.target(m);
            self.fail(&t, &x);
        }
        Go::On
    }

    fn trouble(&mut self, path: &[u8], at: At, x: io::Error) {
        if at == At::Back {
            // nothing more can be told of what is above
            self.trail = None;
        }
        self.fail(path, &x);
    }
}

/// The last operand is a folder to go into, or the one name to take. The sources, the target, and which.
pub fn sources(cmd: &str, p: &Parsed) -> Result<(Vec<OsString>, OsString, bool), i32> {
    let mut files = p.rest.clone();
    if let Some(t) = p.value('t') {
        if files.is_empty() {
            return Err(missing(cmd));
        }
        if !HERE.stat(&os(t), true).is_ok_and(|s| s.is_dir()) {
            say(cmd, &format!("not a folder: '{}'", shown(t)));
            return Err(1);
        }
        return Ok((files, os(t), true));
    }
    let Some(to) = files.pop().filter(|_| !files.is_empty()) else { return Err(missing(cmd)) };
    let dir = HERE.stat(&to, true).is_ok_and(|s| s.is_dir());
    if p.has('T') {
        if files.len() > 1 {
            return Err(usage(cmd, "-T takes two names", "-T ใช้กับสองชื่อเท่านั้น"));
        }
        return Ok((files, to, false));
    }
    if files.len() > 1 && !dir {
        say(cmd, &format!("not a folder: '{}'", shown(bytes(&to))));
        return Err(1);
    }
    Ok((files, to, dir))
}

pub fn run(args: &[OsString]) -> Result<i32, i32> {
    let long = &[
        ("archive", 'a'),
        ("recursive", 'R'),
        ("force", 'f'),
        ("interactive", 'i'),
        ("no-clobber", 'n'),
        ("dereference", 'L'),
        ("no-dereference", 'P'),
        ("link", 'l'),
        ("symbolic-link", 's'),
        ("no-target-directory", 'T'),
        ("target-directory=", 't'),
        ("update", 'u'),
        ("verbose", 'v'),
        ("preserve", 'p'),
    ];
    let p = options("cp", args, &Spec { short: "arRdPLHpfinlsTt:uv", long, first: false })?;
    let (files, to, into) = sources("cp", &p)?;
    let all = p.has('a');
    let recursive = all || p.has('r') || p.has('R');
    let links = match p.last_of("LHPda") {
        Some('L') => Links::Always,
        Some('H') if recursive => Links::First,
        Some('P' | 'd' | 'a') => Links::Never,
        _ if recursive => Links::Never,
        _ => Links::Always,
    };
    let how = How {
        recursive,
        keep: all || p.has('p'),
        names: all || p.has('d') || p.has('P'),
        old: match p.last_of("fin") {
            Some('i') => Old::Ask,
            Some('n') => Old::Leave,
            Some('f') => Old::Force,
            _ => Old::Over,
        },
        hard: p.has('l'),
        soft: p.has('s'),
        newer: p.has('u'),
        said: p.has('v'),
    };
    let mut c = Copy::new("cp", how);
    for f in &files {
        let t = if into {
            let l = last_name(bytes(f));
            // `cp -r .. d` and `cp -r . d` fill the folder itself
            if matches!(l, b"." | b".." | b"/") {
                to.clone()
            } else {
                os(&join(bytes(&to), l))
            }
        } else {
            to.clone()
        };
        c.run(f, links, &t);
    }
    Ok(c.done())
}

/// A name in `dir` nothing has yet.
pub fn free_name(dir: &Dir) -> io::Result<OsString> {
    for _ in 0..100 {
        let n = own_name();
        if dir.stat(&n, false).is_err_and(|x| x.kind() == io::ErrorKind::NotFound) {
            return Ok(n);
        }
    }
    Err(e(17))
}
