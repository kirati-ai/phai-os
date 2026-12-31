//! A tree walked by its open folders, never by whole paths: a folder changed for a link while it is walked leads nowhere
//! else, a tree deeper than PATH_MAX is walked as any other, and nothing grows with the depth but a line a level. A folder's
//! names are read piece by piece; the folders far above are closed and opened again by `..`, checked to be the same.

use crate::util::os;
use phai_sys::at::{Dir, Entry, Stat};
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io;

/// Folders held open at once (a program may have 1,024 files open).
const OPEN: usize = 100;

struct Level {
    dir: Option<Dir>,
    id: (u64, u64),
    /// Come into through a link: `..` would not lead back, so the folder above stays open.
    by_link: bool,
    waiting: Vec<Entry>,
    more: bool,
}

/// The folders from where a walk began to where it is.
pub struct Trail {
    levels: Vec<Level>,
}

fn changed() -> io::Error {
    io::Error::other("changed while it was read")
}

impl Trail {
    pub fn new(dir: Dir) -> io::Result<Trail> {
        let id = dir.stat(OsStr::new("."), false)?.id();
        Ok(Trail { levels: vec![Level { dir: Some(dir), id, by_link: false, waiting: Vec::new(), more: true }] })
    }

    /// The folder it is in now, always open.
    pub fn here(&self) -> &Dir {
        self.levels.last().and_then(|l| l.dir.as_ref()).unwrap_or(&Dir::HERE)
    }

    pub fn holds(&self, id: (u64, u64)) -> bool {
        self.levels.iter().any(|l| l.id == id)
    }

    /// Into `name`, which must be the folder `id` that was looked at (None: whichever is there).
    pub fn down(&mut self, name: &OsStr, id: Option<(u64, u64)>, follow: bool) -> io::Result<()> {
        let dir = self.here().open_dir(name, follow)?;
        let real = dir.stat(OsStr::new("."), false)?.id();
        if id.is_some_and(|i| i != real) {
            return Err(changed());
        }
        self.levels.push(Level { dir: Some(dir), id: real, by_link: follow, waiting: Vec::new(), more: true });
        // the oldest still open is closed, its names not read yet read first
        let open = self.levels.iter().filter(|l| l.dir.is_some()).count();
        if open > OPEN {
            let below = self.levels.iter().skip(1).map(|l| l.by_link).chain([true]).collect::<Vec<_>>();
            if let Some(l) = self.levels.iter_mut().zip(below).find(|(l, by_link)| l.dir.is_some() && !by_link).map(|(l, _)| l) {
                if let Some(d) = l.dir.take() {
                    let mut rest = Vec::new();
                    while l.more {
                        l.more = d.read(&mut rest)?;
                    }
                    rest.reverse();
                    rest.append(&mut l.waiting);
                    l.waiting = rest;
                }
            }
        }
        Ok(())
    }

    /// Back to the folder above; the one left is given, still open.
    pub fn up(&mut self) -> io::Result<Option<Dir>> {
        let Some(from) = self.levels.pop() else { return Ok(None) };
        if let (Some(l), Some(d)) = (self.levels.last_mut(), &from.dir) {
            if l.dir.is_none() {
                let above = d.open_dir(OsStr::new(".."), false)?;
                if above.stat(OsStr::new("."), false)?.id() != l.id {
                    return Err(changed());
                }
                l.dir = Some(above);
            }
        }
        Ok(from.dir)
    }

    /// The next name in the folder it is in; None when there is no more.
    fn next(&mut self) -> io::Result<Option<Entry>> {
        let Some(l) = self.levels.last_mut() else { return Ok(None) };
        while l.waiting.is_empty() && l.more {
            let Some(d) = &l.dir else { break };
            match d.read(&mut l.waiting) {
                Ok(m) => l.more = m,
                Err(e) => {
                    l.more = false;
                    return Err(e);
                }
            }
            l.waiting.reverse();
        }
        Ok(l.waiting.pop())
    }

    fn again(&mut self) -> io::Result<()> {
        if let Some(l) = self.levels.last_mut() {
            if let Some(d) = &l.dir {
                d.rewind()?;
                l.more = true;
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Go {
    /// Into the folder.
    In,
    /// On to the next.
    On,
    /// The same, and it is still there though names are being taken away.
    Kept,
    /// No further at all.
    Stop,
}

/// What could not be done of a walk.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum At {
    Look,
    Open,
    Read,
    /// The folder above could not be come back to: the walk ends.
    Back,
    /// A link leads back into a folder being walked.
    Round,
}

/// One name met: the folder it is in, its name there, the path to say, and what it is.
pub struct Met<'a> {
    pub dir: &'a Dir,
    pub name: &'a OsStr,
    pub path: &'a [u8],
    pub st: &'a Stat,
    pub depth: usize,
}

pub trait Visit {
    /// Met: a folder before what is in it.
    fn enter(&mut self, m: &Met) -> Go;
    /// A folder gone into, after what is in it; `whole` when all of it was read.
    fn leave(&mut self, _m: &Met, _whole: bool) -> Go {
        Go::On
    }
    fn trouble(&mut self, path: &[u8], at: At, e: io::Error);
    /// Names are taken away while they are walked (rm): a folder is read again until nothing new is found in it.
    fn takes_away(&self) -> bool {
        false
    }
}

/// How links are taken.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Links {
    /// As themselves.
    Never,
    /// The operand's own followed, those inside not (-H).
    First,
    /// All followed (-L).
    Always,
}

struct Open {
    name: OsString,
    /// How much of the path is this folder's.
    path: usize,
    st: Stat,
    whole: bool,
    met: HashSet<OsString>,
    found: bool,
}

/// Walks `top` and all in it. False when a visitor stopped it.
pub fn walk(top: &OsStr, links: Links, v: &mut dyn Visit) -> bool {
    // one path, grown and cut back: a line a level, not a whole path a level
    let mut path = crate::util::bytes(top).to_vec();
    let follow = links != Links::Never;
    let st = match Dir::HERE.stat(top, follow) {
        Ok(s) => s,
        // -L and -H: a link that leads nowhere is itself
        Err(e) => match Dir::HERE.stat(top, false) {
            Ok(s) if follow && s.is_link() => s,
            _ => {
                v.trouble(&path, At::Look, e);
                return true;
            }
        },
    };
    match v.enter(&Met { dir: &Dir::HERE, name: top, path: &path, st: &st, depth: 0 }) {
        Go::Stop => return false,
        Go::In if st.is_dir() => {}
        _ => return true,
    }
    let opened = Dir::HERE.open_dir(top, follow).and_then(Trail::new).and_then(|t| if t.holds(st.id()) { Ok(t) } else { Err(changed()) });
    let mut trail = match opened {
        Ok(t) => t,
        Err(e) => {
            v.trouble(&path, At::Open, e);
            return v.leave(&Met { dir: &Dir::HERE, name: top, path: &path, st: &st, depth: 0 }, false) != Go::Stop;
        }
    };
    let taking = v.takes_away();
    let mut stack = vec![Open { name: top.to_os_string(), path: path.len(), st, whole: true, met: HashSet::new(), found: false }];
    while let Some(o) = stack.last_mut() {
        path.truncate(o.path);
        let next = match trail.next() {
            Ok(n) => n,
            Err(e) => {
                o.whole = false;
                v.trouble(&path, At::Read, e);
                None
            }
        };
        let Some(e) = next else {
            // read again when something was taken away: a file system may pass over a name then
            if taking && o.found && o.whole {
                o.found = false;
                if trail.again().is_ok() {
                    continue;
                }
            }
            let depth = stack.len() - 1;
            if let Err(e) = trail.up() {
                v.trouble(&path, At::Back, e);
                return true;
            }
            let Some(o) = stack.pop() else { break };
            let at = if depth == 0 { &Dir::HERE } else { trail.here() };
            match v.leave(&Met { dir: at, name: &o.name, path: &path, st: &o.st, depth }, o.whole) {
                Go::Stop => return false,
                Go::Kept if taking => {
                    if let Some(above) = stack.last_mut() {
                        above.met.insert(o.name);
                    }
                }
                _ => {}
            }
            continue;
        };
        if taking {
            if o.met.contains(&e.name) {
                continue;
            }
            o.found = true;
        }
        if !path.ends_with(b"/") {
            path.push(b'/');
        }
        path.extend_from_slice(crate::util::bytes(&e.name));
        let depth = stack.len();
        let mut by_link = false;
        let st = match trail.here().stat(&e.name, false) {
            Ok(s) if links == Links::Always && s.is_link() => match trail.here().stat(&e.name, true) {
                Ok(t) => {
                    by_link = true;
                    t
                }
                Err(_) => s,
            },
            Ok(s) => s,
            Err(x) => {
                v.trouble(&path, At::Look, x);
                keep(&mut stack, e.name, taking);
                continue;
            }
        };
        match v.enter(&Met { dir: trail.here(), name: &e.name, path: &path, st: &st, depth }) {
            Go::Stop => return false,
            Go::In if st.is_dir() => {}
            Go::Kept => {
                keep(&mut stack, e.name, taking);
                continue;
            }
            _ => continue,
        }
        let down = if by_link && trail.holds(st.id()) {
            v.trouble(&path, At::Round, io::Error::other("a link back into a folder being read"));
            false
        } else {
            match trail.down(&e.name, Some(st.id()), by_link) {
                Ok(()) => true,
                Err(x) => {
                    v.trouble(&path, At::Open, x);
                    false
                }
            }
        };
        if down {
            stack.push(Open { name: e.name, path: path.len(), st, whole: true, met: HashSet::new(), found: false });
        } else {
            match v.leave(&Met { dir: trail.here(), name: &e.name, path: &path, st: &st, depth }, false) {
                Go::Stop => return false,
                Go::Kept => keep(&mut stack, e.name, taking),
                _ => {}
            }
        }
    }
    true
}

fn keep(stack: &mut [Open], name: OsString, taking: bool) {
    if let (true, Some(o)) = (taking, stack.last_mut()) {
        o.met.insert(name);
    }
}

/// All the names in a folder, in the order of their bytes.
pub fn names(d: &Dir) -> io::Result<Vec<Entry>> {
    let mut v = Vec::new();
    while d.read(&mut v)? {}
    v.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(v)
}

/// A path's folder held and its last name, for what is made, renamed or taken away there.
pub fn beside(path: &OsStr) -> io::Result<(Dir, OsString)> {
    let p = crate::util::bytes(path);
    let dir = Dir::HERE.hold(&os(crate::util::folder_of(p)))?;
    Ok((dir, os(crate::util::last_name(p))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::bytes;

    #[derive(Default)]
    struct Count {
        met: Vec<String>,
        left: usize,
        trouble: Vec<At>,
        deepest: usize,
    }
    impl Visit for Count {
        fn enter(&mut self, m: &Met) -> Go {
            self.deepest = self.deepest.max(m.depth);
            self.met.push(String::from_utf8_lossy(bytes(m.name)).into_owned());
            Go::In
        }
        fn leave(&mut self, _: &Met, _: bool) -> Go {
            self.left += 1;
            Go::On
        }
        fn trouble(&mut self, _: &[u8], at: At, _: io::Error) {
            self.trouble.push(at);
        }
    }

    pub fn deep(root: &std::path::Path, n: usize) {
        let _ = std::fs::remove_dir_all(root);
        std::fs::create_dir(root).unwrap();
        let mut d = Dir::HERE.open_dir(root.as_os_str(), false).unwrap();
        for i in 0..n {
            d.mkdir(OsStr::new("d"), 0o755).unwrap();
            if i % 100 == 0 {
                d.symlink(OsStr::new(".."), OsStr::new("up")).unwrap();
            }
            d = d.open_dir(OsStr::new("d"), false).unwrap();
        }
    }

    #[test]
    fn a_tree_deeper_than_a_path_can_say() {
        let root = std::env::temp_dir().join(format!("phai-walk-{}", std::process::id()));
        deep(&root, 5000);
        let mut c = Count::default();
        assert!(walk(root.as_os_str(), Links::Never, &mut c));
        assert_eq!((c.deepest, c.left, c.trouble.len(), c.met.len()), (5000, 5001, 0, 5051));
        // links back up are followed once and told, never round for ever
        let short = root.join("d/d");
        let mut c = Count::default();
        std::fs::create_dir(short.join("x")).unwrap();
        std::os::unix::fs::symlink("..", short.join("x/round")).unwrap();
        assert!(walk(short.join("x").as_os_str(), Links::Never, &mut c));
        assert_eq!(c.met.len(), 2);
        assert_eq!(crate::rm::run(&["-r".into(), root.clone().into_os_string()]), Ok(0));
        assert!(!root.exists());
    }

    #[test]
    fn a_link_round_is_told_once() {
        let root = std::env::temp_dir().join(format!("phai-round-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::os::unix::fs::symlink("../..", root.join("a/b/up")).unwrap();
        let mut c = Count::default();
        walk(root.as_os_str(), Links::Always, &mut c);
        assert!(c.trouble == [At::Round]);
        assert_eq!(c.left, 4);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
