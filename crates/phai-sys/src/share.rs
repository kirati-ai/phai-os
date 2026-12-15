//! A person's folders opened to the other people of the machine (docs/people-files.md 5, ฟ3; the
//! owner, 2026-12-14: "จะต้องมี บอกว่า folder นี้ เป็น public ให้คนอื่นที่ login เห็นได้").
//!
//! Every person who signs in at the screen is in the group [`GROUP`] for their session (phai-display
//! gives it). A folder is opened to that group by a POSIX ACL entry ([`crate::acl`]) on it and on
//! everything in it, and as its default ACL, so what is put there later is open too. The folders
//! between the home and an opened folder let the group pass (`--x`: go through, never list), and
//! everything beside that way says `---` to the group, so a name guessed beside it opens nothing
//! (a group's entry that does not allow denies: Linux does not go on to "other"). The home's default
//! ACL says `---` as well, so what is made in a passage later is closed to the group too.
//!
//! It is done **as the person** (ไฟล์ไผ่, and at login a ไฟล์ไผ่ started as them): the kernel lets
//! only the owner set an ACL, and nothing here runs as root on paths a person can change (a link put
//! in the way while root walks would open a system file). Each person's list of what they opened is
//! [`LIST`] at the top of their home, open to the group to read: ไฟล์ไผ่ of the others reads it to
//! show "คนในเครื่อง", and shows only what the kernel lets them open (access(2)), never the list's
//! word alone.
//!
//! What if...
//! - a folder inside an opened one is closed ([`Level::Hide`]): it stays in the list as hidden, so
//!   opening the outer one again later keeps it closed;
//! - an opened folder holds another opened one at another level: each keeps its own (the nearest
//!   word in the list wins);
//! - the folder is moved or renamed: its list line points nowhere; ไฟล์ไผ่ says nothing of it and
//!   the folder stays open where it went (its ACL moved with it), shown by its badge;
//! - something is moved in by another program, from a closed place: it would keep the ACL it had.
//!   For the whole session a ไฟล์ไผ่ started at login as the person watches ([`watch`]: inotify) the
//!   home, the folders on the way to an opened one and every folder inside one, and sets what is
//!   moved in, copied in with its ACL kept (`cp -a`), or has its ACL changed, by the list at once
//!   ([`arrived`]); ไฟล์ไผ่ also settles a folder after it moves or copies into it ([`settle`]), and
//!   each login settles the passages. What if: more than [`MOST_WATCHED`] folders inside opened ones
//!   (the rest are settled at the next login, and said in the log), the kernel's queue overflows (all
//!   settled again), the list changes (watched again by it), a second session of the same person (one
//!   watcher only: an abstract socket's name taken), a link moved in (never followed);
//! - an item is not the person's (root's file in their home), or the disk has no ACLs: it is
//!   counted in [`Done::failed`] and said, never passed over in silence; except another person's file
//!   they put in a folder opened to edit: only they may change it, and the folder around it decides;
//! - a link: never followed, never changed; another disk mounted inside: not walked into;
//! - thousands of files: one walk, each item once, a stop flag looked at between items; the list
//!   is small (a person's opened folders) and read once.

use std::path::{Component, Path, PathBuf};

/// The group of the people who sign in at the screen.
pub const GROUP: &str = "phai-people";
/// The list of what a person opened, at the top of their home: `view PATH`, `edit PATH` or
/// `hide PATH` a line, PATH from the home.
pub const LIST: &str = ".phai-shared";
/// ส่วนกลาง: the folder everyone may put things in, change and remove (as Windows' C:\Users\Public).
pub const COMMON: &str = "/home/Shared";
/// ส่วนกลาง's Thai name.
pub const COMMON_WORDS: &str = "ส่วนกลาง";

/// How far the people of the machine may go in a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Not seen at all.
    Hide,
    /// ดูได้อย่างเดียว: open, read and copy away.
    View,
    /// ดูและแก้ได้: put in, change and remove too.
    Edit,
}

impl Level {
    pub fn word(self) -> &'static str {
        match self {
            Level::Hide => "hide",
            Level::View => "view",
            Level::Edit => "edit",
        }
    }

    pub fn parse(w: &str) -> Option<Level> {
        match w {
            "hide" => Some(Level::Hide),
            "view" => Some(Level::View),
            "edit" => Some(Level::Edit),
            _ => None,
        }
    }

    /// What the people may do, in the words used everywhere (docs/people-files.md 6).
    pub fn thai(self) -> &'static str {
        match self {
            Level::Hide => "ไม่เห็น",
            Level::View => "ดูอย่างเดียว",
            Level::Edit => "ดูและแก้",
        }
    }

    fn open(self) -> bool {
        self != Level::Hide
    }
}

/// What the group gets on one item: its access entry, and for a folder its default entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Perms {
    pub access: u16,
    pub default: u16,
}

/// The id of [`GROUP`] in /etc/group's text.
pub fn gid_of(group_text: &str) -> Option<u32> {
    group_text.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() >= 3 && f[0] == GROUP).then(|| f[2].parse().ok()).flatten()
    })
}

/// A path from the home as the list keeps it: plain names only (no `..`, no root, not empty).
fn plain(rel: &Path) -> bool {
    !rel.as_os_str().is_empty() && rel.components().all(|c| matches!(c, Component::Normal(_)))
}

/// The list's lines: (path from the home, level), the first of a path kept, lines not understood
/// left out.
pub fn parse_list(text: &str) -> Vec<(PathBuf, Level)> {
    let mut out: Vec<(PathBuf, Level)> = Vec::new();
    for l in text.lines() {
        let Some((w, p)) = l.split_once(' ') else { continue };
        let (Some(level), rel) = (Level::parse(w), PathBuf::from(p)) else { continue };
        if plain(&rel) && !out.iter().any(|(q, _)| *q == rel) {
            out.push((rel, level));
        }
    }
    out
}

pub fn list_text(list: &[(PathBuf, Level)]) -> String {
    list.iter().map(|(p, l)| format!("{} {}\n", l.word(), p.display())).collect()
}

/// The level of `rel` by the list: the nearest line at or above it; None when no line covers it.
pub fn level_at(list: &[(PathBuf, Level)], rel: &Path) -> Option<Level> {
    list.iter().filter(|(p, _)| rel.starts_with(p)).max_by_key(|(p, _)| p.components().count()).map(|(_, l)| *l)
}

/// Whether a folder opened to the people lies below `rel` (strictly).
fn open_below(list: &[(PathBuf, Level)], rel: &Path) -> bool {
    list.iter().any(|(p, l)| l.open() && p != rel && p.starts_with(rel))
}

/// The level around `rel`: the nearest line strictly above it (none: closed).
fn around(list: &[(PathBuf, Level)], rel: &Path) -> Level {
    rel.parent().and_then(|q| level_at(list, q)).unwrap_or(Level::Hide)
}

/// The list with `rel` set to `level`, each line that says what is around it anyway dropped (a Hide
/// line stays only inside an opened folder: elsewhere closed is how things are).
pub fn with(list: &[(PathBuf, Level)], rel: &Path, level: Level) -> Vec<(PathBuf, Level)> {
    let mut all: Vec<(PathBuf, Level)> = list.iter().filter(|(p, _)| p != rel).cloned().collect();
    all.push((rel.to_path_buf(), level));
    // a line's place in the list depends only on the lines above it, so one pass is enough
    let mut out: Vec<(PathBuf, Level)> = all.iter().filter(|(p, l)| around(&all, p) != *l).cloned().collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// What the group gets on `rel` (a folder when `dir`): an opened level's rights, a passage's `--x`
/// to an opened folder below, else nothing.
pub fn perms(list: &[(PathBuf, Level)], rel: &Path, dir: bool) -> Perms {
    match level_at(list, rel).unwrap_or(Level::Hide) {
        Level::View => Perms { access: if dir { 5 } else { 4 }, default: 5 },
        Level::Edit => Perms { access: if dir { 7 } else { 6 }, default: 7 },
        Level::Hide if dir && open_below(list, rel) => Perms { access: 1, default: 0 },
        Level::Hide => Perms { access: 0, default: 0 },
    }
}

/// The folders a person opened to the people, the outermost of each (what "คนในเครื่อง" shows):
/// one inside an opened folder is reached through it; one inside a closed one is shown on its own.
pub fn opened(list: &[(PathBuf, Level)]) -> Vec<(PathBuf, Level)> {
    list.iter().filter(|(p, l)| l.open() && !around(list, p).open()).cloned().collect()
}

/// The list of `home` as it is on the disk, on any machine (none: empty).
pub fn read_list_text(home: &Path) -> Vec<(PathBuf, Level)> {
    parse_list(&std::fs::read_to_string(home.join(LIST)).unwrap_or_default())
}

/// The most folders watched at once by [`watch`] (each costs the kernel about 1 KiB).
pub const MOST_WATCHED: usize = 8192;

/// What [`watch`] watches, by the list: the folders on the way to an opened one (the home first,
/// as ""), where what is moved in is closed or a passage; and the opened folders, each watched with
/// every folder inside it. A folder inside an opened one is not given again.
pub fn watch_set(list: &[(PathBuf, Level)]) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let roots: Vec<PathBuf> = opened(list).into_iter().map(|(p, _)| p).collect();
    let mut ways: Vec<PathBuf> = vec![PathBuf::new()];
    for r in &roots {
        ways.extend(r.ancestors().skip(1).filter(|a| !a.as_os_str().is_empty()).map(Path::to_path_buf));
    }
    ways.sort();
    ways.dedup();
    ways.retain(|w| !roots.iter().any(|r| w.starts_with(r)));
    (ways, roots)
}

/// What a walk did.
#[derive(Debug, Default)]
pub struct Done {
    pub items: u64,
    /// What could not be set, and why.
    pub failed: Vec<(PathBuf, String)>,
    /// Stopped before the end.
    pub stopped: bool,
}

#[cfg(unix)]
mod fs {
    use super::*;
    use crate::acl;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::sync::atomic::{AtomicBool, Ordering};

    pub use super::read_list_text as read_list;

    /// The group's entries on one item, the rest of its ACL kept; nothing written when they are
    /// already so.
    pub fn put(path: &Path, meta: &std::fs::Metadata, gid: u32, p: Perms) -> std::io::Result<()> {
        let base = acl::get(path, acl::ACCESS)?.unwrap_or_else(|| acl::from_mode(meta.mode()));
        let new = acl::with_group(&base, gid, Some(p.access));
        if new != base {
            acl::set(path, acl::ACCESS, &new)?;
        }
        if meta.is_dir() {
            let had = acl::get(path, acl::DEFAULT)?;
            // a folder with no default ACL: the one it would have, made from its own entries
            let from = had.clone().unwrap_or_else(|| base.iter().copied().filter(|e| e.tag != acl::MASK && !(e.tag == acl::GROUP && e.id == gid)).collect());
            let new = acl::with_group(&from, gid, Some(p.default));
            if had.as_ref() != Some(&new) {
                acl::set(path, acl::DEFAULT, &new)?;
            }
        }
        Ok(())
    }

    /// The group's entry of an item (None: it has none, "other" speaks for the group).
    pub fn group_perm(path: &Path, gid: u32) -> Option<u16> {
        acl::get(path, acl::ACCESS).ok().flatten().and_then(|e| acl::group_perm(&e, gid))
    }

    fn me() -> u32 {
        extern "C" {
            fn geteuid() -> u32;
        }
        // SAFETY: geteuid(2) takes nothing and cannot fail.
        unsafe { geteuid() }
    }

    struct Walk<'a> {
        home: &'a Path,
        dev: u64,
        gid: u32,
        list: &'a [(PathBuf, Level)],
        stop: &'a AtomicBool,
        step: &'a mut dyn FnMut(u64),
        done: Done,
    }

    impl Walk<'_> {
        fn rel<'p>(&self, p: &'p Path) -> &'p Path {
            p.strip_prefix(self.home).unwrap_or(p)
        }

        /// One item set by the list; false when it is a link or on another disk (left alone).
        fn one(&mut self, path: &Path) -> Option<std::fs::Metadata> {
            let m = match std::fs::symlink_metadata(path) {
                Ok(m) => m,
                Err(e) => {
                    self.done.failed.push((path.to_path_buf(), e.to_string()));
                    return None;
                }
            };
            if m.file_type().is_symlink() || m.dev() != self.dev {
                return None;
            }
            let p = perms(self.list, self.rel(path), m.is_dir());
            if let Err(e) = put(path, &m, self.gid, p) {
                // another person's file in a folder opened to edit (they put it there): only they may
                // change its ACL; the folder around it says who reaches it, so it is left as it is
                let theirs = e.raw_os_error() == Some(1) && m.uid() != me() && m.uid() >= 1000;
                if !theirs {
                    self.done.failed.push((path.to_path_buf(), e.to_string()));
                }
            }
            self.done.items += 1;
            (self.step)(self.done.items);
            Some(m)
        }

        /// `top` and everything in it, without a stack that grows with the depth of the calls.
        fn all(&mut self, top: &Path) {
            let mut todo = vec![top.to_path_buf()];
            while let Some(p) = todo.pop() {
                if self.stop.load(Ordering::Relaxed) {
                    self.done.stopped = true;
                    return;
                }
                if self.one(&p).is_some_and(|m| m.is_dir()) {
                    match std::fs::read_dir(&p) {
                        Ok(rd) => todo.extend(rd.flatten().map(|e| e.path())),
                        Err(e) => self.done.failed.push((p.clone(), e.to_string())),
                    }
                }
            }
        }

        /// The items in `dir` that the group has no word on yet: set by the list (walked through
        /// when they are in an opened folder).
        fn unsettled(&mut self, dir: &Path) {
            let Ok(rd) = std::fs::read_dir(dir) else { return };
            for e in rd.flatten() {
                let p = e.path();
                if group_perm(&p, self.gid).is_some() {
                    continue;
                }
                let open = level_at(self.list, self.rel(&p)).is_some_and(Level::open);
                if open {
                    self.all(&p);
                } else {
                    self.one(&p);
                }
            }
        }
    }

    fn walk<'a>(home: &'a Path, gid: u32, list: &'a [(PathBuf, Level)], stop: &'a AtomicBool, step: &'a mut dyn FnMut(u64)) -> std::io::Result<Walk<'a>> {
        let m = std::fs::symlink_metadata(home)?;
        if !m.is_dir() {
            return Err(std::io::Error::other(format!("{} is not a folder", home.display())));
        }
        Ok(Walk { home, dev: m.dev(), gid, list, stop, step, done: Done::default() })
    }

    /// `changed` (in `home`) set to `level`: the list written, `changed` and all in it set, the
    /// folders from the home down to it made passages or closed again as the list now says, and
    /// what lies beside that way closed. Run as the person.
    pub fn apply(home: &Path, gid: u32, changed: &Path, level: Level, stop: &AtomicBool, step: &mut dyn FnMut(u64)) -> std::io::Result<Done> {
        let rel = changed.strip_prefix(home).map_err(|_| std::io::Error::other("not in the home"))?.to_path_buf();
        if !plain(&rel) {
            return Err(std::io::Error::other("not a folder in the home"));
        }
        let list = with(&read_list(home), &rel, level);
        write_list(home, gid, &list)?;
        let mut w = walk(home, gid, &list, stop, step)?;
        w.all(changed);
        // the way down: each folder from the home, and what lies beside it
        let mut up: Vec<PathBuf> = changed.ancestors().skip(1).take_while(|a| a.starts_with(home)).map(Path::to_path_buf).collect();
        up.reverse();
        for a in &up {
            w.one(a);
            w.unsettled(a);
        }
        Ok(w.done)
    }

    /// After something was moved or copied into `dir`: what in it has no word for the group yet is
    /// set by the list (inside an opened folder: opened with it; elsewhere: closed).
    pub fn settle(home: &Path, gid: u32, dir: &Path, stop: &AtomicBool) -> std::io::Result<Done> {
        let list = read_list(home);
        if !dir.starts_with(home) || list.is_empty() {
            return Ok(Done::default());
        }
        let mut none = |_| {};
        let mut w = walk(home, gid, &list, stop, &mut none)?;
        w.unsettled(dir);
        Ok(w.done)
    }

    /// `path` (in `home`) moved, copied or changed in a watched folder: set by the list, with all in
    /// it when it is in an opened folder. Its group's word already what the list says: left as it is
    /// (moved within one level, or our own change coming back as an event).
    pub fn arrived(home: &Path, gid: u32, path: &Path, stop: &AtomicBool) -> std::io::Result<Done> {
        let list = read_list(home);
        if !path.starts_with(home) || path == home || path == home.join(LIST) {
            return Ok(Done::default());
        }
        let m = std::fs::symlink_metadata(path)?;
        let mut none = |_| {};
        let mut w = walk(home, gid, &list, stop, &mut none)?;
        let rel = w.rel(path).to_path_buf();
        if group_perm(path, gid) == Some(perms(&list, &rel, m.is_dir()).access) {
            return Ok(w.done);
        }
        if m.is_dir() && level_at(&list, &rel).is_some_and(Level::open) {
            w.all(path);
        } else {
            w.one(path);
        }
        Ok(w.done)
    }

    /// The folders below `top` (itself first), no links, not onto another disk, at most `room`.
    fn folders(top: &Path, room: usize) -> (Vec<PathBuf>, bool) {
        let dev = std::fs::symlink_metadata(top).map(|m| m.dev()).ok();
        let (mut out, mut todo) = (vec![], vec![top.to_path_buf()]);
        while let Some(p) = todo.pop() {
            match std::fs::symlink_metadata(&p) {
                Ok(m) if m.is_dir() && Some(m.dev()) == dev => {}
                _ => continue,
            }
            if out.len() >= room {
                return (out, true);
            }
            if let Ok(rd) = std::fs::read_dir(&p) {
                todo.extend(rd.flatten().map(|e| e.path()));
            }
            out.push(p);
        }
        (out, false)
    }

    /// For the whole session, as the person (`phai-files --people-login`): what comes into the
    /// home's watched folders set by the list at once (see the module's "what if"). `log` is told
    /// what could not be set. Returns only when inotify cannot be had, or another watcher of this
    /// person runs already.
    #[cfg(target_os = "linux")]
    pub fn watch(home: &Path, gid: u32, stop: &AtomicBool, log: &mut dyn FnMut(&Path, &str)) -> std::io::Result<()> {
        use crate::notify::*;
        use std::collections::HashMap;
        // one watcher per person: a name only one process may hold, let go when it ends
        let name = format!("phai-share-watch-{}", me());
        let addr = <std::os::unix::net::SocketAddr as std::os::linux::net::SocketAddrExt>::from_abstract_name(name.as_bytes())?;
        let _one = match std::os::unix::net::UnixListener::bind_addr(&addr) {
            Ok(l) => l,
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => return Ok(()),
            Err(e) => return Err(e),
        };
        let mask = IN_MOVED_TO | IN_CREATE | IN_ATTRIB | IN_ONLYDIR | IN_DONT_FOLLOW | IN_EXCL_UNLINK;
        let tell = |d: &Done, log: &mut dyn FnMut(&Path, &str)| {
            for (p, why) in d.failed.iter().take(20) {
                log(p, why);
            }
        };
        while !stop.load(Ordering::Relaxed) {
            let ino = Inotify::new(true).ok_or_else(|| std::io::Error::other("inotify"))?;
            let list = read_list(home);
            let (ways, roots) = watch_set(&list);
            let mut wds: HashMap<i32, (PathBuf, bool)> = HashMap::new();
            for w in &ways {
                if let Some(wd) = ino.add(&home.join(w), mask) {
                    wds.insert(wd, (home.join(w), false));
                }
            }
            let mut full = false;
            for r in &roots {
                let (dirs, more) = folders(&home.join(r), MOST_WATCHED.saturating_sub(wds.len()));
                full |= more;
                for d in dirs {
                    if let Some(wd) = ino.add(&d, mask) {
                        wds.insert(wd, (d, true));
                    }
                }
            }
            if full {
                log(home, &format!("more than {MOST_WATCHED} folders opened to the people: the rest are settled at the next login"));
            }
            // what came in before the watches were there
            for (d, _) in wds.values() {
                tell(&settle(home, gid, d, stop)?, log);
            }
            'events: loop {
                let events = ino.read();
                if events.is_empty() {
                    break 'events;
                }
                for e in events {
                    if e.mask & IN_Q_OVERFLOW != 0 {
                        break 'events;
                    }
                    let Some((dir, inside)) = wds.get(&e.wd).cloned() else { continue };
                    if e.mask & IN_IGNORED != 0 {
                        wds.remove(&e.wd);
                        continue;
                    }
                    if e.name.is_empty() {
                        continue;
                    }
                    // the list changed (written by a rename): watched again by it
                    if dir == home && e.name == LIST && e.mask & (IN_MOVED_TO | IN_CREATE) != 0 {
                        break 'events;
                    }
                    let p = dir.join(&e.name);
                    match arrived(home, gid, &p, stop) {
                        Ok(d) => tell(&d, log),
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(err) => log(&p, &err.to_string()),
                    }
                    // a folder come into an opened one: watched with all in it
                    if inside && e.mask & IN_ISDIR != 0 && e.mask & (IN_MOVED_TO | IN_CREATE) != 0 {
                        let (dirs, more) = folders(&p, MOST_WATCHED.saturating_sub(wds.len()));
                        if more {
                            log(&p, &format!("more than {MOST_WATCHED} folders watched: the rest are settled at the next login"));
                        }
                        for d in dirs {
                            if let Some(wd) = ino.add(&d, mask) {
                                wds.insert(wd, (d.clone(), true));
                            }
                            if d != p {
                                tell(&settle(home, gid, &d, stop)?, log);
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// At login, as the person: the first time ([`LIST`] not there yet), สาธารณะ (Public) opened to
    /// look at, as on Windows; every time, the passages to what is opened settled.
    pub fn at_login(home: &Path, gid: u32, public: Option<&Path>, stop: &AtomicBool) -> std::io::Result<Done> {
        let mut none = |_| {};
        if std::fs::symlink_metadata(home.join(LIST)).is_err() {
            if let Some(p) = public.filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())) {
                return apply(home, gid, p, Level::View, stop, &mut none);
            }
            write_list(home, gid, &[])?;
            return Ok(Done::default());
        }
        let list = read_list(home);
        let mut w = walk(home, gid, &list, stop, &mut none)?;
        // the home and each passage below it, and what lies beside them
        let mut passages: Vec<PathBuf> = vec![home.to_path_buf()];
        for (p, l) in &list {
            if l.open() {
                passages.extend(p.ancestors().skip(1).filter(|a| !a.as_os_str().is_empty()).map(|a| home.join(a)));
            }
        }
        passages.sort();
        passages.dedup();
        for a in &passages {
            if level_at(&list, w.rel(a)).is_some_and(Level::open) {
                continue;
            }
            w.one(a);
            w.unsettled(a);
        }
        Ok(w.done)
    }

    /// The list written, open to the group to read (the home's default ACL would close it).
    pub fn write_list(home: &Path, gid: u32, list: &[(PathBuf, Level)]) -> std::io::Result<()> {
        let path = home.join(LIST);
        if std::fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
            return Err(std::io::Error::other(format!("{} is not a file", path.display())));
        }
        let tmp = home.join(format!("{LIST}.new"));
        let _ = std::fs::remove_file(&tmp);
        std::fs::write(&tmp, list_text(list))?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        let m = std::fs::symlink_metadata(&tmp)?;
        put(&tmp, &m, gid, Perms { access: 4, default: 0 })?;
        std::fs::rename(&tmp, &path)
    }

    /// ส่วนกลาง made (as root, at login): root's, the group's to put in, change and remove; what is
    /// made in it the group's too (setgid and a default ACL, which the person's umask does not cut).
    pub fn make_common(gid: u32) -> std::io::Result<()> {
        let p = Path::new(COMMON);
        match std::fs::symlink_metadata(p) {
            Ok(m) if m.file_type().is_symlink() || !m.is_dir() => return Err(std::io::Error::other(format!("{COMMON} is not a folder"))),
            Ok(_) => {}
            Err(_) => std::fs::create_dir(p)?,
        }
        std::os::unix::fs::lchown(p, Some(0), Some(gid))?;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o2770))?;
        acl::set(p, acl::DEFAULT, &acl::from_mode(0o770))
    }
}

#[cfg(unix)]
pub use fs::{apply, arrived, at_login, group_perm, make_common, put, read_list, settle, write_list};
#[cfg(target_os = "linux")]
pub use fs::watch;

#[cfg(test)]
mod tests {
    use super::*;

    fn l(v: &[(&str, Level)]) -> Vec<(PathBuf, Level)> {
        v.iter().map(|(p, l)| (PathBuf::from(p), *l)).collect()
    }

    #[test]
    fn the_list_read_and_written() {
        let t = "view Public\nedit Documents/งาน\nhide Documents/งาน/ลับ\nview /etc\nview ../x\nopen Music\nview Public\n";
        let v = parse_list(t);
        assert_eq!(v, l(&[("Public", Level::View), ("Documents/งาน", Level::Edit), ("Documents/งาน/ลับ", Level::Hide)]), "a root, .., a word not known and a second Public left out");
        assert_eq!(parse_list(&list_text(&v)), v);
        assert_eq!(gid_of("wheel:x:10:root\nphai-people:x:990:\n"), Some(990));
        assert_eq!(gid_of("phai-peoplex:x:991:\n"), None);
    }

    #[test]
    fn levels_nearest_first_and_the_way_down() {
        let v = l(&[("Documents/งาน", Level::Edit), ("Documents/งาน/ลับ", Level::Hide), ("Public", Level::View)]);
        assert_eq!(level_at(&v, Path::new("Documents/งาน/a/b.txt")), Some(Level::Edit));
        assert_eq!(level_at(&v, Path::new("Documents/งาน/ลับ/c")), Some(Level::Hide));
        assert_eq!(level_at(&v, Path::new("Documents/งานอื่น")), None, "a name that starts the same is not inside");
        // the home and Documents are passages; what is beside them closed
        assert_eq!(perms(&v, Path::new(""), true), Perms { access: 1, default: 0 });
        assert_eq!(perms(&v, Path::new("Documents"), true), Perms { access: 1, default: 0 });
        assert_eq!(perms(&v, Path::new("Documents/บัญชี"), true), Perms { access: 0, default: 0 });
        assert_eq!(perms(&v, Path::new(".ssh"), true), Perms { access: 0, default: 0 });
        assert_eq!(perms(&v, Path::new("Documents/งาน"), true), Perms { access: 7, default: 7 });
        assert_eq!(perms(&v, Path::new("Documents/งาน/a.txt"), false), Perms { access: 6, default: 7 });
        assert_eq!(perms(&v, Path::new("Public/a.txt"), false), Perms { access: 4, default: 5 });
        // closed inside an opened folder, with an opened one inside that again: a passage
        let v2 = with(&v, Path::new("Documents/งาน/ลับ/ให้ดู"), Level::View);
        assert_eq!(perms(&v2, Path::new("Documents/งาน/ลับ"), true), Perms { access: 1, default: 0 });
        assert_eq!(opened(&v2), l(&[("Documents/งาน", Level::Edit), ("Documents/งาน/ลับ/ให้ดู", Level::View), ("Public", Level::View)]), "one inside a closed one is shown on its own");
    }

    #[test]
    fn changing_the_list() {
        let v = l(&[("Documents/งาน", Level::Edit)]);
        // closing what was opened: no line left, nothing is a passage any more
        let closed = with(&v, Path::new("Documents/งาน"), Level::Hide);
        assert!(closed.is_empty());
        assert_eq!(perms(&closed, Path::new(""), true), Perms { access: 0, default: 0 });
        // closing a folder inside an opened one: kept as hidden
        let inner = with(&v, Path::new("Documents/งาน/ลับ"), Level::Hide);
        assert_eq!(inner, l(&[("Documents/งาน", Level::Edit), ("Documents/งาน/ลับ", Level::Hide)]));
        // opening the outer folder at the level it has inside: the inner line, saying the same, goes
        let v3 = with(&l(&[("Documents/งาน/a", Level::View)]), Path::new("Documents/งาน"), Level::View);
        assert_eq!(v3, l(&[("Documents/งาน", Level::View)]));
        // the same as around it: no line of its own
        assert_eq!(with(&v, Path::new("Documents/งาน/b"), Level::Edit), v);
    }

    /// What the session's watcher watches: the way to each opened folder, and the opened ones.
    #[test]
    fn what_is_watched() {
        let v = l(&[("Documents/งาน", Level::View), ("Documents/งาน/ลับ", Level::Hide), ("Pictures/ทริป/2026", Level::Edit), ("Music", Level::Hide)]);
        let (ways, roots) = watch_set(&v);
        let p = |s: &[&str]| s.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(ways, p(&["", "Documents", "Pictures", "Pictures/ทริป"]));
        assert_eq!(roots, p(&["Documents/งาน", "Pictures/ทริป/2026"]));
        let (ways, roots) = watch_set(&[]);
        assert_eq!((ways, roots), (p(&[""]), vec![]), "nothing opened: the home alone, for the list");
        // one opened inside another: through the outer one
        let (_, roots) = watch_set(&l(&[("A", Level::View), ("A/B", Level::Edit)]));
        assert_eq!(roots, p(&["A"]));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn on_the_disk() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::atomic::AtomicBool;
        let home = std::env::temp_dir().join(format!("phai-share-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        for d in ["Documents/งาน/ลึก", "Documents/บัญชี", ".ssh"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        std::fs::write(home.join("Documents/งาน/ลึก/a.txt"), "a").unwrap();
        std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
        // the user's own group: any gid works for an ACL entry
        let gid = 54321;
        let stop = AtomicBool::new(false);
        let mut n = 0;
        let done = match apply(&home, gid, &home.join("Documents/งาน"), Level::View, &stop, &mut |i| n = i) {
            Ok(d) => d,
            // a temporary folder on a disk without ACLs (tmpfs without them): nothing to check here
            Err(e) if e.raw_os_error() == Some(95) => return,
            Err(e) => panic!("{e}"),
        };
        if done.failed.iter().any(|(_, w)| w.contains("os error 95")) {
            let _ = std::fs::remove_dir_all(&home);
            return;
        }
        assert!(done.failed.is_empty(), "{:?}", done.failed);
        assert_eq!(group_perm(&home.join("Documents/งาน/ลึก/a.txt"), gid), Some(4));
        assert_eq!(group_perm(&home.join("Documents/งาน/ลึก"), gid), Some(5));
        assert_eq!(group_perm(&home.join("Documents"), gid), Some(1));
        assert_eq!(group_perm(&home, gid), Some(1));
        assert_eq!(group_perm(&home.join("Documents/บัญชี"), gid), Some(0), "beside the way: closed");
        assert_eq!(group_perm(&home.join(".ssh"), gid), Some(0));
        assert_eq!(group_perm(&home.join(LIST), gid), Some(4));
        // something new beside the way, then settled
        std::fs::write(home.join("Documents/new.txt"), "n").unwrap();
        settle(&home, gid, &home.join("Documents"), &stop).unwrap();
        assert_eq!(group_perm(&home.join("Documents/new.txt"), gid), Some(0));
        // moved in from a closed place keeping its ACL (as mv does), then arrived: set by the list
        std::fs::create_dir_all(home.join("ปิด/ใน")).unwrap();
        std::fs::write(home.join("ปิด/ใน/b.txt"), "b").unwrap();
        settle(&home, gid, &home, &stop).unwrap();
        assert_eq!(group_perm(&home.join("ปิด"), gid), Some(0));
        std::fs::rename(home.join("ปิด"), home.join("Documents/งาน/ปิด")).unwrap();
        assert_eq!(group_perm(&home.join("Documents/งาน/ปิด"), gid), Some(0), "mv keeps the ACL");
        arrived(&home, gid, &home.join("Documents/งาน/ปิด"), &stop).unwrap();
        assert_eq!(group_perm(&home.join("Documents/งาน/ปิด"), gid), Some(5));
        assert_eq!(group_perm(&home.join("Documents/งาน/ปิด/ใน/b.txt"), gid), Some(4), "all in it");
        // and out again into a passage: closed
        std::fs::rename(home.join("Documents/งาน/ปิด"), home.join("Documents/ปิด")).unwrap();
        arrived(&home, gid, &home.join("Documents/ปิด"), &stop).unwrap();
        assert_eq!(group_perm(&home.join("Documents/ปิด"), gid), Some(0));
        // closed again: no passage left
        apply(&home, gid, &home.join("Documents/งาน"), Level::Hide, &stop, &mut |_| {}).unwrap();
        assert_eq!(group_perm(&home, gid), Some(0));
        assert_eq!(group_perm(&home.join("Documents/งาน/ลึก/a.txt"), gid), Some(0));
        assert!(read_list(&home).is_empty());
        let _ = std::fs::remove_dir_all(&home);
    }
}
