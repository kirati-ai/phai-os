//! `mv`. On one disk a rename, whole or not at all. Between two: all of it copied beside the target under a name of its
//! own, put on the disk for good, given its name in one step, and only then taken away where it was: only what was copied,
//! and only if it is still as it was. Whenever it is stopped, the old is whole or the new is.

use crate::copy::{free_name, inside, sources, Copy, How};
use crate::rm;
use crate::steps::step;
use crate::util::*;
use crate::walk::{beside, walk, At, Go, Links, Met, Visit};
use phai_sys::at::{Dir, Time};
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{self, IsTerminal};

const HERE: Dir = Dir::HERE;

fn other(s: String) -> io::Error {
    io::Error::other(s)
}

/// Takes away what was copied, and only that.
struct Away<'a> {
    copied: &'a HashMap<(u64, u64), (u64, Time)>,
    code: i32,
    left: Vec<bool>,
}

impl Away<'_> {
    fn keep(&mut self, path: &[u8], words: &str) -> Go {
        say("mv", &format!("'{}' was left where it was: {words}", shown(path)));
        self.code = 1;
        if let Some(l) = self.left.last_mut() {
            *l = true;
        }
        Go::Kept
    }
}

impl Visit for Away<'_> {
    fn enter(&mut self, m: &Met) -> Go {
        if m.st.is_dir() {
            self.left.push(false);
            return Go::In;
        }
        match self.copied.get(&m.st.id()) {
            Some((size, time)) if (*size, *time) == (m.st.size, m.st.mtime) => match m.dir.remove(m.name, false) {
                Ok(()) => {
                    step("old file away");
                    Go::On
                }
                Err(e) => self.keep(m.path, &why(&e)),
            },
            _ => self.keep(m.path, "it was changed while it was moved"),
        }
    }
    fn leave(&mut self, m: &Met, _: bool) -> Go {
        if self.left.pop() == Some(true) {
            if let Some(l) = self.left.last_mut() {
                *l = true;
            }
            return Go::Kept;
        }
        match m.dir.remove(m.name, true) {
            Ok(()) => {
                step("old folder away");
                Go::On
            }
            Err(e) => self.keep(m.path, &why(&e)),
        }
    }
    fn trouble(&mut self, path: &[u8], _: At, e: io::Error) {
        self.keep(path, &why(&e));
    }
    fn takes_away(&self) -> bool {
        true
    }
}

/// Between two disks. The code, or why nothing was moved.
fn across(from: &OsStr, to: &OsStr, never: bool) -> io::Result<i32> {
    let st = HERE.stat(from, false)?;
    let (dir, name) = beside(to)?;
    if let Ok(t) = dir.stat(&name, false) {
        match (st.is_dir(), t.is_dir()) {
            (true, false) => return Err(io::Error::from_raw_os_error(20)),
            (false, true) => return Err(io::Error::from_raw_os_error(21)),
            (true, true) if !crate::walk::names(&dir.open_dir(&name, false)?)?.is_empty() => return Err(io::Error::from_raw_os_error(39)),
            _ => {}
        }
    }
    if st.is_dir() && inside(&dir, st.id()) {
        return Err(other("cannot be moved into itself".into()));
    }
    let new = free_name(&dir)?;
    let new_path = os(&join(folder_of(bytes(to)), bytes(&new)));
    let mut c = Copy::new("mv", How { recursive: true, keep: true, names: true, ..How::default() });
    c.record = Some(HashMap::new());
    c.run(from, Links::Never, &new_path);
    let undo = |e: io::Error| {
        if rm::quietly(&new_path) {
            e
        } else {
            other(format!("{}; its half-made copy '{}' could not be taken away", why(&e), shown(bytes(&new_path))))
        }
    };
    let copied = c.record.take().unwrap_or_default();
    if c.done() != 0 {
        return Err(undo(other("not all of it could be copied: nothing was moved".into())));
    }
    step("copied");
    let there = dir.open(OsStr::new("."), 0o200000, 0)?;
    phai_sys::procs::sync_file_system(&there).map_err(undo)?;
    step("on the disk");
    let r = if never { dir.rename_new(&new, &dir, &name) } else { dir.rename(&new, &dir, &name) };
    if let Err(e) = r {
        return Err(undo(e));
    }
    step("named");
    // the name on the disk too, before the old goes
    there.sync_all()?;
    step("name on the disk");
    let mut a = Away { copied: &copied, code: 0, left: Vec::new() };
    walk(from, Links::Never, &mut a);
    Ok(a.code)
}

pub fn run(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("force", 'f'), ("interactive", 'i'), ("no-clobber", 'n'), ("no-target-directory", 'T'), ("target-directory=", 't'), ("verbose", 'v')];
    let p = options("mv", args, &Spec { short: "finTt:v", long, first: false })?;
    let (files, to, into) = sources("mv", &p)?;
    let last = p.last_of("fin");
    let person = io::stdin().is_terminal();
    let mut out = Out::new("mv");
    let mut code = 0;
    for f in &files {
        let to = if into { os(&join(bytes(&to), last_name(bytes(f)))) } else { to.clone() };
        let r = (|| -> io::Result<Option<i32>> {
            let st = HERE.stat(f, false)?;
            if let Ok(t) = HERE.stat(&to, false) {
                // two names of one file, or one name twice: as it is wanted already
                if t.id() == st.id() {
                    return Ok(None);
                }
                if last == Some('n') {
                    return Ok(None);
                }
                let shut = last != Some('f') && person && !t.is_link() && !HERE.may(&to, 2);
                if (last == Some('i') || shut) && !ask("mv", &format!("overwrite '{}'", shown(bytes(&to)))) {
                    return Ok(None);
                }
            }
            let never = last == Some('n');
            let r = if never { HERE.rename_new(f, &HERE, &to) } else { HERE.rename(f, &HERE, &to) };
            match r {
                Ok(()) => Ok(Some(0)),
                Err(e) if never && e.kind() == io::ErrorKind::AlreadyExists => Ok(None),
                Err(e) if e.raw_os_error() == Some(18) => across(f, &to, never).map(Some),
                Err(e) if e.raw_os_error() == Some(22) && st.is_dir() => Err(other("cannot be moved into itself".into())),
                Err(e) => Err(e),
            }
        })();
        match r {
            Ok(Some(c)) => {
                code = code.max(c);
                if p.has('v') {
                    out.line(format!("'{}' -> '{}'", shown(bytes(f)), shown(bytes(&to))).as_bytes());
                }
            }
            Ok(None) => {}
            Err(e) => {
                say("mv", &format!("'{}' to '{}': {}", shown(bytes(f)), shown(bytes(&to)), why(&e)));
                code = 1;
            }
        }
    }
    Ok(out.done(code))
}
