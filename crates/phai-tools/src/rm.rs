//! `rm`. Never `/`, `.` or `..`, by whatever name, and no option turns that off. Walks by open folders (walk.rs), so a link
//! put in a folder's place while it works is taken away as a link, never followed.

use crate::util::*;
use crate::walk::{walk, At, Go, Links, Met, Visit};
use phai_sys::at::Dir;
use std::ffi::{OsStr, OsString};
use std::io::{self, IsTerminal};

struct Rm {
    recursive: bool,
    force: bool,
    ask: bool,
    empty: bool,
    said: bool,
    /// What a person sits at: a file that may not be written is asked about, as POSIX has it.
    person: bool,
    root: Option<(u64, u64)>,
    code: i32,
    out: Out,
    /// Folders something was left in: to say once, not for each above.
    kept: Vec<bool>,
    quiet: bool,
}

impl Rm {
    fn new(recursive: bool, force: bool) -> Rm {
        Rm {
            recursive,
            force,
            ask: false,
            empty: false,
            said: false,
            person: io::stdin().is_terminal(),
            root: Dir::HERE.stat(OsStr::new("/"), true).ok().map(|s| s.id()),
            code: 0,
            out: Out::new("rm"),
            kept: Vec::new(),
            quiet: false,
        }
    }

    fn left(&mut self) -> Go {
        if let Some(k) = self.kept.last_mut() {
            *k = true;
        }
        Go::Kept
    }

    fn fail(&mut self, path: &[u8], e: &io::Error) -> Go {
        if self.force && e.kind() == io::ErrorKind::NotFound {
            return Go::On;
        }
        if !self.quiet {
            say("rm", &format!("cannot remove '{}': {}", shown(path), why(e)));
        }
        self.code = 1;
        self.left()
    }

    fn away(&mut self, m: &Met, dir: bool) -> Go {
        match m.dir.remove(m.name, dir) {
            Ok(()) => {
                if self.said {
                    self.out.line(format!("removed '{}'", shown(m.path)).as_bytes());
                }
                Go::On
            }
            Err(e) => self.fail(m.path, &e),
        }
    }

    fn agreed(&mut self, m: &Met, what: &str) -> bool {
        let shut = !self.force && self.person && !m.st.is_link() && !m.dir.may(m.name, 2);
        !(self.ask || shut) || ask("rm", &format!("{what} '{}'{}", shown(m.path), if shut { ", which may not be written" } else { "" }))
    }

    fn away_if(&mut self, m: &Met, what: &str, dir: bool) -> Go {
        if self.agreed(m, what) {
            self.away(m, dir)
        } else {
            self.left()
        }
    }
}

impl Visit for Rm {
    fn enter(&mut self, m: &Met) -> Go {
        if !m.st.is_dir() {
            return self.away_if(m, "remove", false);
        }
        // the root by another way: a mount of it, a folder it was put on
        if self.root.is_none() || self.root == Some(m.st.id()) {
            say("rm", &format!("'{}' is the whole machine: never removed", shown(m.path)));
            self.code = 1;
            return self.left();
        }
        if !self.recursive {
            if self.empty {
                return self.away_if(m, "remove directory", true);
            }
            say("rm", &format!("'{}' is a directory (-r removes it and all in it)", shown(m.path)));
            self.code = 1;
            return Go::Kept;
        }
        if self.ask && !self.agreed(m, "descend into directory") {
            return self.left();
        }
        self.kept.push(false);
        Go::In
    }

    fn leave(&mut self, m: &Met, _: bool) -> Go {
        if self.kept.pop() == Some(true) {
            // something in it was kept, and that was said; those above keep it too
            return self.left();
        }
        if self.ask {
            return self.away_if(m, "remove directory", true);
        }
        self.away(m, true)
    }

    fn trouble(&mut self, path: &[u8], at: At, e: io::Error) {
        // a folder that cannot be read may still be empty: the removal after says
        if at != At::Open || e.kind() != io::ErrorKind::PermissionDenied {
            self.fail(path, &e);
        }
    }

    fn takes_away(&self) -> bool {
        true
    }
}

/// A tree of our own making (mv's half-made copy) taken away without a word; false when something of it is left.
pub fn quietly(path: &OsStr) -> bool {
    let mut rm = Rm::new(true, true);
    rm.quiet = true;
    walk(path, Links::Never, &mut rm);
    rm.code == 0
}

/// `.` or `..` at its end, or nothing but slashes: refused before anything is looked at.
fn never(p: &[u8]) -> bool {
    matches!(last_name(p), b"." | b".." | b"/" | b"")
}

pub fn run(args: &[OsString]) -> Result<i32, i32> {
    let long = &[("force", 'f'), ("recursive", 'r'), ("dir", 'd'), ("verbose", 'v')];
    let p = options("rm", args, &Spec { short: "firRdv", long, first: false })?;
    if p.rest.is_empty() {
        return if p.has('f') { Ok(0) } else { Err(missing("rm")) };
    }
    let last = p.last_of("fi");
    let mut rm = Rm::new(p.has('r') || p.has('R'), last == Some('f'));
    rm.ask = last == Some('i');
    rm.empty = p.has('d');
    rm.said = p.has('v');
    for f in &p.rest {
        let path = bytes(f);
        if path.is_empty() {
            rm.fail(path, &io::Error::from_raw_os_error(2));
        } else if never(path) {
            say("rm", &format!("'{}' is never removed", shown(path)));
            rm.code = 1;
        } else {
            walk(f, Links::Never, &mut rm);
        }
    }
    Ok(rm.out.done(rm.code))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn rm(a: &[&str]) -> i32 {
        run(&a.iter().map(OsString::from).collect::<Vec<_>>()).unwrap_or_else(|c| c)
    }
    fn tree(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("phai-rm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("a/b/f"), b"x").unwrap();
        root
    }
    fn s(p: &Path) -> &str {
        p.to_str().unwrap()
    }

    #[test]
    fn the_whole_machine_is_refused() {
        for p in ["/", "//", "///", "/.", "/..", ".", "..", "./", "../", "/tmp/..", "/tmp/.", "//tmp/../", "/proc/self/root/."] {
            assert_eq!(rm(&["-rf", p]), 1, "{p:?}");
            assert_eq!(rm(&["-rf", "--", p]), 1, "{p:?}");
        }
        // links that lead to it: with a slash after they are it
        assert_eq!(rm(&["-rf", "/proc/self/root/"]), 1);
        assert!(Path::new("/proc").exists());
    }

    #[test]
    fn links_are_never_followed() {
        let root = tree("links");
        let out = tree("outside");
        std::os::unix::fs::symlink(&out, root.join("a/out")).unwrap();
        std::os::unix::fs::symlink("/", root.join("a/root")).unwrap();
        assert_eq!(rm(&["-r", s(&root.join("a/out"))]), 0);
        std::os::unix::fs::symlink(&out, root.join("a/out")).unwrap();
        assert_eq!(rm(&["-r", s(&root)]), 0);
        assert!(!root.exists() && out.join("a/b/f").exists());
        assert_eq!(rm(&["-r", s(&out)]), 0);
    }

    #[test]
    fn many_names_in_one_folder() {
        let root = tree("many");
        for i in 0..5000 {
            std::fs::write(root.join(format!("name-{i}")), b"").unwrap();
        }
        assert_eq!(rm(&["-r", s(&root)]), 0);
        assert!(!root.exists());
    }

    /// A folder changed for a link to somewhere else, over and over, while rm walks: what is outside stays.
    #[test]
    fn a_folder_swapped_for_a_link_leads_nowhere() {
        let out = tree("swap-out");
        for round in 0..40 {
            let root = tree("swap");
            for i in 0..30 {
                std::fs::create_dir_all(root.join(format!("d{i}/x"))).unwrap();
                std::fs::write(root.join(format!("d{i}/x/keep")), b"").unwrap();
            }
            std::fs::create_dir_all(out.join("x")).unwrap();
            std::fs::write(out.join("x/keep"), b"outside").unwrap();
            let (r, o) = (root.clone(), out.clone());
            let t = std::thread::spawn(move || {
                for i in (0..30).rev() {
                    let d = r.join(format!("d{i}"));
                    if std::fs::rename(&d, r.join(format!("moved{i}"))).is_ok() {
                        let _ = std::os::unix::fs::symlink(&o, &d);
                    }
                }
            });
            rm(&["-rf", s(&root)]);
            t.join().unwrap();
            assert_eq!(std::fs::read(out.join("x/keep")).unwrap(), b"outside", "round {round}");
            assert!(out.join("a/b/f").exists());
            rm(&["-rf", s(&root)]);
        }
        rm(&["-r", s(&out)]);
    }
}
