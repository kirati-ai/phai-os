//! A file the person opens in a program that does not see where it stands: lent to it, alone, in the program's own home, and what the program saves written back.
//!
//! Most programs save by writing a new file beside the old one and giving it the old one's name (rename(2)). Of a file let in alone as a mount that cannot be done (EBUSY),
//! and the folder it stands in is not the program's to see. So the file gets a second name in the program's home (a hard link: no bytes copied, what is written in place is
//! written to it), or a copy where it is on another disk. While the program is open its name there is looked at: when another file stands under it, that is what was saved.
//!
//! The program may do as it likes in its home, so a name there is never followed: it is opened by phai-beneath (no link, nothing above), as a plain file with that one name.
//! Where a saved file goes is written down in a place of ours, never read back from there: so a start that was cut off (the person left, the power went) is finished by the next.

use phai_beneath::How;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The most a file is copied when it cannot be given a second name.
const MOST: u64 = 512 << 20;
/// The folder in the program's home.
pub const LENT: &str = ".phai-lent";

/// How a file stood: size, when written.
type State = (u64, Option<SystemTime>);

struct One {
    /// The person's file.
    file: PathBuf,
    /// Its name in the program's home, from there.
    name: PathBuf,
    /// How the person's file stood when the two were last the same, and how the lent one did.
    there: State,
    lent: State,
    /// How the lent one was seen the last time: it is written back once it stands still.
    seen: State,
}

pub struct Lent {
    home: PathBuf,
    /// The program's name, for a file saved beside one that changed meanwhile.
    program: String,
    all: Vec<One>,
    /// This start's own folder.
    mine: PathBuf,
    /// Where it is written down what is lent.
    note: PathBuf,
}

fn of(m: &std::fs::Metadata) -> State {
    (m.len(), m.modified().ok())
}

fn state(p: &Path) -> io::Result<State> {
    std::fs::metadata(p).map(|m| of(&m))
}

fn told(s: State) -> [String; 2] {
    [s.0.to_string(), s.1.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(String::new(), |d| d.as_nanos().to_string())]
}

fn heard(len: &str, at: &str) -> Option<State> {
    Some((len.parse().ok()?, at.parse().ok().map(|n: u64| SystemTime::UNIX_EPOCH + std::time::Duration::from_nanos(n))))
}

fn names(home: &Path, at: &Path) -> Vec<std::ffi::OsString> {
    phai_beneath::list(home, at).map(|l| l.flatten().map(|e| e.file_name()).collect()).unwrap_or_default()
}

const READ: How = How { read: true, write: false, truncate: false, create_new: false, dir: false, path_only: false, mode: 0 };
const NEW: How = How { read: false, write: true, truncate: false, create_new: true, dir: false, path_only: false, mode: 0o600 };

/// Lends those of `files` that are plain files and not under `seen`, and says the names all have in the room, whose home is `inside`.
/// One that can be neither linked nor copied keeps its own name: it is let in as it stands.
/// `notes`: a folder of ours for this program, that no program sees.
pub fn lend(home: &Path, notes: &Path, inside: &str, program: &str, files: &[String], seen: &[String]) -> (Lent, Vec<String>) {
    let _ = std::fs::create_dir_all(notes);
    finish(home, notes, program);
    let mut l = Lent::new(home, notes, program, &std::process::id().to_string());
    let mut names = vec![];
    for (n, f) in files.iter().enumerate() {
        let at = Path::new(f);
        let free = !seen.iter().any(|s| at.starts_with(s)) && std::fs::symlink_metadata(at).is_ok_and(|m| m.is_file());
        match free.then(|| l.one(n, at)) {
            Some(Ok(name)) => names.push(format!("{inside}/{}", name.to_string_lossy().replace('\\', "/"))),
            _ => names.push(f.clone()),
        }
    }
    l.write_down();
    (l, names)
}

/// Starts that are no more: what they had not written back is, and their folders are taken away.
pub fn finish(home: &Path, notes: &Path, program: &str) {
    for n in names(home, Path::new(LENT)) {
        let Some(n) = n.to_str().filter(|n| n.parse::<u32>().is_ok()) else { continue };
        if n == std::process::id().to_string() || !Path::new("/proc").join(n).exists() {
            let mut l = Lent::new(home, notes, program, n);
            l.read_back();
            l.end();
        }
    }
}

impl Lent {
    fn new(home: &Path, notes: &Path, program: &str, pid: &str) -> Lent {
        Lent { home: home.into(), program: program.into(), all: vec![], mine: Path::new(LENT).join(pid), note: notes.join(pid) }
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    fn one(&mut self, n: usize, file: &Path) -> io::Result<PathBuf> {
        let name = file.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let folder = self.mine.join(n.to_string());
        for d in [Path::new(LENT), &self.mine, &folder] {
            match phai_beneath::mkdir(&self.home, d, 0o700) {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                _ => {}
            }
        }
        let to = folder.join(name);
        let there = state(file)?;
        if self.link(file, &folder, name).is_err() {
            if there.0 > MOST {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            let mut f = phai_beneath::open(&self.home, &to, NEW)?;
            io::copy(&mut File::open(file)?, &mut f)?;
        }
        let lent = phai_beneath::open(&self.home, &to, READ).and_then(|f| f.metadata()).map_or(there, |m| of(&m));
        self.all.push(One { file: file.into(), name: to.clone(), there, lent, seen: lent });
        Ok(to)
    }

    /// A second name for `file` in our folder there, the folder held open meanwhile.
    fn link(&self, file: &Path, folder: &Path, name: &std::ffi::OsStr) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            let d = phai_beneath::open(&self.home, folder, How { read: true, dir: true, ..How::default() })?;
            std::fs::hard_link(file, Path::new("/proc/self/fd").join(d.as_raw_fd().to_string()).join(name))
        }
        #[cfg(not(target_os = "linux"))]
        std::fs::hard_link(file, self.home.join(folder).join(name))
    }

    /// Writes back what was saved. `last`: the program has ended, nothing more comes.
    pub fn sync(&mut self, last: bool) {
        let mut changed = false;
        for o in &mut self.all {
            // more than one name: it is still the person's file itself, and what was written in place is in it
            let f = match phai_beneath::open(&self.home, &o.name, READ) {
                Ok(f) => f,
                Err(_) => {
                    if let Ok(s) = state(&o.file) {
                        let linked = std::fs::symlink_metadata(self.home.join(&o.name)).is_ok_and(|m| m.is_file() && of(&m) == s);
                        if linked && o.lent != s {
                            (o.there, o.lent, o.seen) = (s, s, s);
                            changed = true;
                        }
                    }
                    continue;
                }
            };
            let Ok(m) = f.metadata() else { continue };
            let now = of(&m);
            let still = now == o.seen;
            o.seen = now;
            if !m.is_file() || now == o.lent || !(still || last) {
                continue;
            }
            // the person's file changed by another meanwhile: that is kept, this goes beside it
            if state(&o.file).is_ok_and(|s| s != o.there) {
                o.file = beside(&o.file, &self.program);
            }
            if back(f, &o.file).is_ok() {
                o.lent = now;
                if let Ok(s) = state(&o.file) {
                    o.there = s;
                }
                changed = true;
            }
        }
        if changed {
            self.write_down();
        }
    }

    /// The program has ended: the last of it written back, and what was lent taken away.
    pub fn end(mut self) {
        self.sync(true);
        self.away(&self.mine);
        let _ = std::fs::remove_file(&self.note);
    }

    /// What is lent and how it stands, in our own place: fields parted by a zero, which no name holds.
    fn write_down(&self) {
        if self.all.is_empty() {
            return;
        }
        let mut t = String::new();
        for o in &self.all {
            let ([a, b], [c, d]) = (told(o.there), told(o.lent));
            for f in [&o.file.to_string_lossy(), &o.name.to_string_lossy(), &a[..], &b, &c, &d] {
                t.push_str(f);
                t.push('\0');
            }
        }
        let new = self.note.with_extension("new");
        let _ = std::fs::write(&new, t).and_then(|()| std::fs::rename(&new, &self.note));
    }

    fn read_back(&mut self) {
        let t = std::fs::read_to_string(&self.note).unwrap_or_default();
        let f: Vec<&str> = t.split('\0').collect();
        for o in f.chunks_exact(6) {
            if let (Some(there), Some(lent)) = (heard(o[2], o[3]), heard(o[4], o[5])) {
                self.all.push(One { file: o[0].into(), name: o[1].into(), there, lent, seen: lent });
            }
        }
    }

    /// Takes a start's folder away: folders of files, no deeper by us.
    fn away(&self, at: &Path) {
        for a in names(&self.home, at) {
            let a = at.join(a);
            for b in names(&self.home, &a) {
                let _ = phai_beneath::remove(&self.home, &a.join(b), false);
            }
            let _ = phai_beneath::remove(&self.home, &a, true);
        }
        let _ = phai_beneath::remove(&self.home, at, true);
    }
}

/// `a/x.txt` as `a/x (แก้ใน Mousepad).txt`, or the next number when that is there.
fn beside(p: &Path, program: &str) -> PathBuf {
    let part = |o: Option<&std::ffi::OsStr>| o.map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
    let (stem, dot) = (part(p.file_stem()), p.extension().map(|x| format!(".{}", x.to_string_lossy())).unwrap_or_default());
    let program: String = program.chars().filter(|c| !c.is_control() && *c != '/' && *c != '\\').take(40).collect();
    let at = |n: u32| p.with_file_name(if n == 1 { format!("{stem} (แก้ใน {program}){dot}") } else { format!("{stem} (แก้ใน {program} {n}){dot}") });
    (1..1000).map(at).find(|p| p.symlink_metadata().is_err()).unwrap_or_else(|| at(1000))
}

/// The bytes of `f` in place of `to`: whole or not at all where the folder may be written in, else over the file as it stands.
fn back(mut f: File, to: &Path) -> io::Result<()> {
    let name = to.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy().into_owned();
    let new = to.with_file_name(format!(".{name}.{}.phai", std::process::id()));
    match File::options().write(true).create_new(true).open(&new) {
        Ok(mut n) => {
            let go = || {
                io::copy(&mut f, &mut n)?;
                if let Ok(m) = std::fs::metadata(to) {
                    n.set_permissions(m.permissions())?;
                }
                n.sync_all()?;
                drop(n);
                std::fs::rename(&new, to)
            };
            let r = go();
            if r.is_err() {
                let _ = std::fs::remove_file(&new);
            }
            r
        }
        Err(_) => {
            let mut n = File::options().write(true).truncate(true).open(to)?;
            io::copy(&mut f, &mut n)?;
            n.sync_all()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(n: &str) -> (PathBuf, PathBuf) {
        let t = std::env::temp_dir().join(format!("phai-lend-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let home = t.join("program");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(t.join("Documents")).unwrap();
        (t, home)
    }

    fn text(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap()
    }

    #[test]
    fn saved_by_a_new_file_and_in_place() {
        let (t, home) = place("saved");
        let (a, b) = (t.join("a.txt"), t.join("Documents/b.txt"));
        std::fs::write(&a, "one").unwrap();
        std::fs::write(&b, "b").unwrap();
        let files = [a.to_str().unwrap().to_owned(), b.to_str().unwrap().to_owned()];
        let (mut l, names) = lend(&home, &t.join("notes"), "/home/x", "Mousepad", &files, &[t.join("Documents").to_str().unwrap().into()]);
        assert_eq!(names[1], files[1], "what it sees already is not lent");
        assert!(names[0].starts_with("/home/x/.phai-lent/") && names[0].ends_with("/0/a.txt"), "{}", names[0]);
        let there = home.join(names[0].strip_prefix("/home/x/").unwrap());
        // in place
        std::fs::write(&there, "two!").unwrap();
        l.sync(false);
        assert_eq!(text(&a), "two!");
        // as most do: a new one given the name of the old
        std::fs::write(there.with_extension("tmp"), "three").unwrap();
        std::fs::rename(there.with_extension("tmp"), &there).unwrap();
        l.sync(false);
        l.sync(false);
        assert_eq!(text(&a), "three");
        // again, and closed at once
        std::fs::write(there.with_extension("tmp"), "four and more").unwrap();
        std::fs::rename(there.with_extension("tmp"), &there).unwrap();
        l.end();
        assert_eq!(text(&a), "four and more");
        assert!(names_in(&home).is_empty(), "{:?}", names_in(&home));
        assert_eq!((std::fs::read_dir(&t).unwrap().count(), std::fs::read_dir(t.join("notes")).unwrap().count()), (4, 0), "nothing left beside the file");
        std::fs::remove_dir_all(&t).unwrap();
    }

    /// The start is cut off after the program saved: the next one finishes it.
    #[test]
    fn a_start_cut_off_is_finished_by_the_next() {
        let (t, home) = place("cut");
        let (a, b) = (t.join("a.txt"), t.join("b.txt"));
        std::fs::write(&a, "one").unwrap();
        std::fs::write(&b, "b").unwrap();
        let (l, names) = lend(&home, &t.join("notes"), "/h", "p", &[a.to_str().unwrap().to_owned()], &[]);
        let there = home.join(names[0].strip_prefix("/h/").unwrap());
        std::fs::write(there.with_extension("tmp"), "saved at the last moment").unwrap();
        std::fs::rename(there.with_extension("tmp"), &there).unwrap();
        drop(l);
        let (l, _) = lend(&home, &t.join("notes"), "/h", "p", &[b.to_str().unwrap().to_owned()], &[]);
        assert_eq!(text(&a), "saved at the last moment");
        l.end();
        assert_eq!((text(&b), names_in(&home).len()), ("b".into(), 0));
        std::fs::remove_dir_all(&t).unwrap();
    }

    fn names_in(home: &Path) -> Vec<std::ffi::OsString> {
        names(home, Path::new(LENT))
    }

    #[test]
    fn changed_by_another_meanwhile_both_are_kept() {
        let (t, home) = place("both");
        let a = t.join("a.txt");
        std::fs::write(&a, "one").unwrap();
        let (mut l, names) = lend(&home, &t.join("notes"), "/h", "Mouse/pad", &[a.to_str().unwrap().to_owned()], &[]);
        let there = home.join(names[0].strip_prefix("/h/").unwrap());
        // another program saves the person's file, by a new one too: nothing was saved by ours
        std::fs::write(t.join("n"), "another's").unwrap();
        std::fs::rename(t.join("n"), &a).unwrap();
        l.sync(false);
        l.sync(false);
        assert_eq!(text(&a), "another's");
        for (n, words) in ["ours, longer", "ours, longer still"].iter().enumerate() {
            std::fs::write(there.with_extension("tmp"), words).unwrap();
            std::fs::rename(there.with_extension("tmp"), &there).unwrap();
            l.sync(true);
            assert_eq!((text(&a), text(&t.join("a (แก้ใน Mousepad).txt"))), ("another's".into(), words.to_string()), "{n}");
        }
        l.end();
        std::fs::remove_dir_all(&t).unwrap();
    }

    /// The program puts a link to another of the person's files where its own was: that one's words go nowhere.
    #[cfg(unix)]
    #[test]
    fn a_link_put_there_is_not_followed() {
        let (t, home) = place("link");
        let (a, secret) = (t.join("a.txt"), t.join("secret"));
        std::fs::write(&a, "one").unwrap();
        std::fs::write(&secret, "secret words").unwrap();
        let (mut l, names) = lend(&home, &t.join("notes"), "/h", "p", &[a.to_str().unwrap().to_owned()], &[]);
        let there = home.join(names[0].strip_prefix("/h/").unwrap());
        std::fs::remove_file(&there).unwrap();
        std::os::unix::fs::symlink(&secret, &there).unwrap();
        l.sync(true);
        assert_eq!(text(&a), "one");
        // the whole folder put elsewhere: neither read nor taken away through it
        std::fs::create_dir_all(t.join("else/0")).unwrap();
        std::fs::write(t.join("else/0/a.txt"), "planted").unwrap();
        let mine = home.join(LENT).join(std::process::id().to_string());
        std::fs::rename(&mine, home.join("old")).unwrap();
        std::os::unix::fs::symlink(t.join("else"), &mine).unwrap();
        l.end();
        assert_eq!((text(&a), text(&t.join("else/0/a.txt"))), ("one".into(), "planted".into()));
        std::fs::remove_dir_all(&t).unwrap();
    }
}
