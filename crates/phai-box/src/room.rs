//! A room of its own for a program that is not Phai's (docs/blueprint.md 2.9, "กล่องละโปรแกรม"): another root, in which there is only
//! what [`Room`] names. The rest of the machine is not refused in it: it is not there.
//!
//! [`Room::enter`] turns this process into one that lives there: namespaces (mounts, IPC, and the network unless it is let in), each
//! thing shown bound to its place, chroot(2), then Landlock and the system calls' filter, and nothing of it can be undone. All of it
//! without root. What runs next is the program.
//!
//! What if a wall cannot stand (an old kernel, user namespaces turned off)? Then the program does not start: unlike [`crate::enter`],
//! which walls in what Phai wrote, this is for what a stranger wrote. What if something to be shown is not there? A thing asked for with
//! [`Shown::may_lack`] is passed over, any other stops the start. What if the program, the last time, left a link where a folder is to
//! be shown? Places in what it may write are made only after the root is changed: a link leads nowhere but into the room.

use crate::rules::{Access, Rule};
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;

/// Something of the machine's, and where it is in the room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub from: PathBuf,
    /// From the room's root, `/` first.
    pub to: String,
    pub access: Access,
    pub may_lack: bool,
}

impl Shown {
    pub fn new(from: impl Into<PathBuf>, to: impl Into<String>, access: Access) -> Shown {
        Shown { from: from.into(), to: to.into(), access, may_lack: false }
    }
    pub fn may_lack(mut self) -> Shown {
        self.may_lack = true;
        self
    }
}

/// The whole of what a program sees.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Room {
    /// An empty folder of the person's own (mode 700) to build it on, kept from one start to the next.
    pub ground: PathBuf,
    pub shown: Vec<Shown>,
    /// Shown at a place inside something the program may write (its home): put there after the root is changed.
    pub inside: Vec<Shown>,
    /// Folders with nothing in them, and what the program may do there.
    pub folders: Vec<(String, Access)>,
    /// Links, and where they lead.
    pub links: Vec<(String, String)>,
    /// Files written for it.
    pub files: Vec<(String, Vec<u8>)>,
    /// Where it begins to work.
    pub works_in: String,
    /// Where the program stands when it starts, when that is there: what it saves goes there unless told where. Empty: `works_in`.
    pub starts_in: String,
    /// The machine's network is let in.
    pub network: bool,
}

#[cfg(unix)]
/// Where a thing of `inside` waits until the root is changed. A file and a folder have names of their own: the ground stays from one start to the next, and
/// what is the first of them now (the fonts, when there is no screen) may be the second then.
fn waiting(i: usize, folder: bool) -> String {
    format!("/.shown/{i}{}", if folder { "d" } else { "f" })
}

impl Room {
    /// What the kernel is told of the paths: all that is in the room may be read, and more only where it is said.
    pub fn rules(&self) -> Vec<Rule> {
        let shown = self.shown.iter().chain(&self.inside).map(|s| Rule::new(s.to.clone(), s.access));
        let folders = self.folders.iter().map(|(f, a)| Rule::new(f.clone(), *a));
        std::iter::once(Rule::new("/", Access::Read)).chain(shown).chain(folders).collect()
    }

    /// Every place named is a plain one from the room's root: no `..`, no empty part.
    pub fn sound(&self) -> Result<(), String> {
        let places = self.shown.iter().chain(&self.inside).map(|s| &s.to);
        let places = places.chain(self.folders.iter().map(|f| &f.0)).chain(self.links.iter().map(|l| &l.0)).chain(self.files.iter().map(|f| &f.0));
        for p in places.chain([&self.works_in]) {
            let plain = p.strip_prefix('/').is_some_and(|r| !r.is_empty() && r.split('/').all(|c| !matches!(c, "" | "." | "..")) && !r.contains('\0'));
            if !plain {
                return Err(format!("not a place in a room: {p:?}"));
            }
        }
        Ok(())
    }

    /// The ground made ready: folders, links, files, and an empty file or folder under each thing to be shown.
    #[cfg(unix)]
    fn lay(&self) -> Result<Vec<(PathBuf, PathBuf)>, String> {
        use std::fs;
        use std::os::unix::fs::{symlink, DirBuilderExt, MetadataExt};
        let said = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        if self.ground.symlink_metadata().is_err() {
            fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.ground).map_err(|e| said(&self.ground, e))?;
        }
        let m = self.ground.symlink_metadata().map_err(|e| said(&self.ground, e))?;
        let me = fs::metadata("/proc/self").map_err(|e| format!("/proc/self: {e}"))?.uid();
        if !m.is_dir() || m.uid() != me || m.mode() & 0o077 != 0 {
            return Err(format!("{}: not a folder of this person's alone", self.ground.display()));
        }
        let at = |to: &str| self.ground.join(to.trim_start_matches('/'));
        let folder = |to: &Path| fs::create_dir_all(to).map_err(|e| said(to, e));
        let above = |to: &Path| to.parent().map_or(Ok(()), folder);
        for (f, _) in &self.folders {
            folder(&at(f))?;
        }
        for (name, to) in &self.links {
            let p = at(name);
            above(&p)?;
            // Two starts at once lay the same: the other's is as good.
            if fs::read_link(&p).is_ok_and(|l| l == Path::new(to)) {
                continue;
            }
            let _ = fs::remove_file(&p);
            if let Err(e) = symlink(to, &p) {
                if !fs::read_link(&p).is_ok_and(|l| l == Path::new(to)) {
                    return Err(said(&p, e));
                }
            }
        }
        for (name, bytes) in &self.files {
            let p = at(name);
            above(&p)?;
            if fs::read(&p).is_ok_and(|b| b == *bytes) {
                continue;
            }
            let new = p.with_file_name(format!(".new-{}", std::process::id()));
            fs::write(&new, bytes).and_then(|()| fs::rename(&new, &p)).map_err(|e| said(&p, e))?;
        }
        let mut binds = vec![];
        let later = self.inside.iter().enumerate().map(|(i, s)| (s, Some(i)));
        for (s, wait) in self.shown.iter().map(|s| (s, None)).chain(later) {
            let there = match s.from.metadata() {
                Ok(m) => m,
                Err(_) if s.may_lack => continue,
                Err(e) => return Err(said(&s.from, e)),
            };
            let p = at(&wait.map_or_else(|| s.to.clone(), |i| waiting(i, there.is_dir())));
            // The last time it was the other kind: an empty one of ours, else it stays and is told of below.
            if wait.is_none() && p.symlink_metadata().is_ok_and(|m| m.is_dir() != there.is_dir()) {
                let _ = if there.is_dir() { fs::remove_file(&p) } else { fs::remove_dir(&p) };
            }
            if there.is_dir() {
                folder(&p)?;
            } else {
                above(&p)?;
                fs::OpenOptions::new().append(true).create(true).open(&p).map_err(|e| said(&p, e))?;
            }
            binds.push((s.from.clone(), p));
        }
        Ok(binds)
    }

    /// This process in the room for the rest of its life, and all it starts. Only while it has one thread. On an Err it may stand half
    /// in: the caller says why and ends.
    #[cfg(target_os = "linux")]
    pub fn enter(&self) -> Result<(), String> {
        use crate::{landlock, ns, seccomp};
        self.sound()?;
        let arch = seccomp::Arch::this().ok_or("no filter of system calls for this processor")?;
        let binds = self.lay()?;
        ns::apart(self.network)?;
        for (from, to) in &binds {
            ns::bind(from, to)?;
        }
        ns::change_root(&self.ground)?;
        for (i, s) in self.inside.iter().enumerate() {
            // only what was shown this time: another start's empty place may stand beside it
            let Some(from) = [true, false].map(|d| waiting(i, d)).into_iter().find(|w| binds.iter().any(|b| b.1 == self.ground.join(w.trim_start_matches('/')))) else { continue };
            let from = PathBuf::from(from);
            let Ok(there) = from.metadata() else { continue };
            let to = Path::new(&s.to);
            // The program's own doing, the last time; taken away, what is meant to be there is there again.
            if to.is_symlink() {
                let _ = std::fs::remove_file(to);
            }
            let made = if there.is_dir() {
                std::fs::create_dir_all(to)
            } else {
                to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::OpenOptions::new().append(true).create(true).open(to).map(drop))
            };
            match made.map_err(|e| format!("{}: {e}", s.to)).and_then(|()| ns::bind(&from, to)) {
                Err(_) if s.may_lack => {}
                r => r?,
            }
        }
        std::env::set_current_dir(&self.works_in).map_err(|e| format!("{}: {e}", self.works_in))?;
        if !self.starts_in.is_empty() {
            let _ = std::env::set_current_dir(&self.starts_in);
        }
        ns::close_at_exec()?;
        landlock::Wall::with(&self.rules(), !self.network, true)?.restrict_self()?;
        seccomp::install(&seccomp::program(arch, seccomp::Deny { programs: false, network: !self.network }))
    }
}

/// The folders of a person's that a stranger's program is shown: where work is kept. Not the desktop (a file laid there may start a
/// program), nor what others may read or new files are made from.
const WORK: [(&str, &str); 5] =
    [("XDG_DOCUMENTS_DIR", "Documents"), ("XDG_DOWNLOAD_DIR", "Downloads"), ("XDG_MUSIC_DIR", "Music"), ("XDG_PICTURES_DIR", "Pictures"), ("XDG_VIDEOS_DIR", "Videos")];

/// Those folders by the names the person's desktop gives them (`~/.config/user-dirs.dirs`, `text`; the usual names without it). A line
/// that names the home itself, something above it, something hidden in it or something outside it is passed over: it would show more
/// than work.
pub fn work_folders(home: &str, text: &str) -> Vec<String> {
    works(home, text).into_iter().map(|w| w.1).collect()
}

/// `user-dirs.dirs` for the room's own home: those folders and no other, so a program's own window of files names them and saves there.
/// The desktop is said to be the home itself, which is how that file says there is none.
pub fn user_dirs(home: &str, text: &str) -> String {
    let home = home.trim_end_matches('/');
    // a name with a sign the file has a meaning for is left out: it would name another place
    let told = works(home, text).into_iter().filter(|(_, at)| !at.contains(['"', '$', '`', '\n']));
    told.fold("XDG_DESKTOP_DIR=\"$HOME\"\n".to_owned(), |all, (key, at)| all + &format!("{key}=\"$HOME{}\"\n", &at[home.len()..]))
}

fn works(home: &str, text: &str) -> Vec<(&'static str, String)> {
    let home = home.trim_end_matches('/');
    let mut out: Vec<(&'static str, String)> = Vec::new();
    for (key, usual) in WORK {
        let named = text.lines().rev().find_map(|l| l.trim().strip_prefix(key)?.trim_start().strip_prefix('=')).map(|v| v.trim().trim_matches('"'));
        let rest = match named {
            Some(v) => v.strip_prefix("$HOME").or_else(|| v.strip_prefix(home)).and_then(|r| r.strip_prefix('/')),
            None => Some(usual),
        };
        let Some(rest) = rest.map(|r| r.trim_matches('/')) else { continue };
        let plain = !rest.is_empty() && rest.split('/').all(|c| !c.is_empty() && !c.starts_with('.')) && !rest.contains(['\\', '\0']);
        let path = format!("{home}/{rest}");
        if plain && !out.iter().any(|o| o.1 == path) {
            out.push((key, path));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::allowed;

    #[test]
    fn the_folders_of_work_and_no_more() {
        let usual = ["Documents", "Downloads", "Music", "Pictures", "Videos"].map(|d| format!("/home/rung/{d}"));
        assert_eq!(work_folders("/home/rung/", ""), usual);
        let th = "# written by xdg\nXDG_DESKTOP_DIR=\"$HOME/โต๊ะ\"\nXDG_DOCUMENTS_DIR=\"$HOME/เอกสาร\"\nXDG_MUSIC_DIR=\"$HOME/\"\nXDG_PICTURES_DIR=\"/\"\nXDG_VIDEOS_DIR=\"$HOME/.ssh\"\nXDG_DOWNLOAD_DIR=\"$HOME/../other\"\n";
        assert_eq!(work_folders("/home/rung", th), ["/home/rung/เอกสาร"]);
        assert_eq!(user_dirs("/home/rung/", th), "XDG_DESKTOP_DIR=\"$HOME\"\nXDG_DOCUMENTS_DIR=\"$HOME/เอกสาร\"\n");
        assert_eq!(user_dirs("/home/rung", "").lines().count(), 6);
        assert_eq!(work_folders("/home/rung", "XDG_DOCUMENTS_DIR=\"/home/rungnapa/x\"").len(), 4, "another whose name begins the same");
        assert_eq!(work_folders("/home/rung", "XDG_DOCUMENTS_DIR=\"$HOME/Downloads\"").len(), 4, "each once");
    }

    #[test]
    fn what_may_be_done_where() {
        let room = Room {
            shown: vec![Shown::new("/opt/box/a/usr", "/usr", Access::ReadRun), Shown::new("/home/rung/.x", "/home/rung", Access::Write)],
            inside: vec![Shown::new("/home/rung/เอกสาร", "/home/rung/เอกสาร", Access::Write)],
            folders: vec![("/tmp".into(), Access::Write)],
            works_in: "/home/rung".into(),
            ..Room::default()
        };
        room.sound().unwrap();
        let r = room.rules();
        assert_eq!(allowed(&r, "/usr/bin/a"), Some(Access::ReadRun));
        assert_eq!(allowed(&r, "/tmp/x"), Some(Access::Write), "written, never run");
        assert_eq!(allowed(&r, "/home/rung/เอกสาร/งบ.ods"), Some(Access::Write));
        assert_eq!(allowed(&r, "/etc/passwd"), Some(Access::Read), "the room's own");
    }

    #[test]
    fn a_place_is_a_plain_one() {
        for bad in ["", "/", "tmp", "/a/../b", "/a//b", "/./a", "/a/", "/a\0b"] {
            let room = Room { works_in: "/a".into(), folders: vec![(bad.into(), Access::Read)], ..Room::default() };
            assert!(room.sound().is_err(), "{bad:?}");
        }
    }
}
