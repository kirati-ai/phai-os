//! What a person saved where they do not look. A program's own home (`~/.local/share/phai-boxes/NAME/home`) is hidden from the person, and some programs
//! offer it for a new file whatever they were told (FeatherPad, 2026-12-31): a file saved there would seem lost, and went when the program was taken off.
//! So it is moved to their documents, when the program is closed and before it is taken away.
//!
//! The program writes in both places and may still run behind our back: every step is taken beneath the disk's root by names that no link can turn
//! elsewhere, a file is moved by its name and never followed, and nothing that is there is written over.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use phai_beneath::How;

const READ: How = How { read: true, write: false, truncate: false, create_new: false, dir: false, path_only: false, mode: 0 };
const NEW: How = How { read: false, write: true, truncate: false, create_new: true, dir: false, path_only: false, mode: 0o600 };

/// The files saved loose in `own`, a program's home, into `docs`: only files, for a folder there may be one the program works with. What was moved, by its new name.
pub fn files(own: &Path, docs: &Path) -> io::Result<Vec<PathBuf>> {
    let loose = loose(own, &[], false);
    if loose.is_empty() {
        return Ok(Vec::new());
    }
    std::fs::create_dir_all(docs)?;
    let said = docs;
    let (root, own, docs) = beneath(own, docs)?;
    let mut moved = Vec::new();
    for n in loose {
        let to = free(&root, &docs, &n)?;
        carry(&root, &own.join(&n), &to, 0)?;
        moved.push(said.join(to.file_name().unwrap_or_default()));
    }
    Ok(moved)
}

/// All that is not the program's in `own`, folders too, into a new folder `title` of `docs`: that folder, when there was any. `works`: the names in `own`
/// where the folders of work are laid, which hold nothing of their own.
pub fn all(own: &Path, docs: &Path, works: &[&str], title: &str) -> io::Result<Option<PathBuf>> {
    let loose = loose(own, works, true);
    if loose.is_empty() {
        return Ok(None);
    }
    std::fs::create_dir_all(docs)?;
    let said = docs;
    let (root, own, docs) = beneath(own, docs)?;
    let plain: String = title.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { ' ' } else { c }).take(60).collect();
    let plain = match plain.trim().trim_start_matches('.') {
        "" => "files",
        t => t,
    };
    let to = free(&root, &docs, OsStr::new(plain))?;
    phai_beneath::mkdir(&root, &to, 0o700)?;
    for n in loose {
        carry(&root, &own.join(&n), &to.join(&n), 0)?;
    }
    Ok(Some(said.join(to.file_name().unwrap_or_default())))
}

/// Not hidden, not empty, and a file, or a folder when `folders`.
fn loose(own: &Path, works: &[&str], folders: bool) -> Vec<std::ffi::OsString> {
    let there = std::fs::read_dir(own).into_iter().flatten().flatten().map(|e| e.file_name());
    let person = |n: &std::ffi::OsString| n.to_str().is_none_or(|n| !n.starts_with('.') && !works.contains(&n));
    let holds = |p: &Path| p.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() > 0 || folders && m.is_dir() && std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_some()));
    let mut all: Vec<_> = there.filter(|n| person(n) && holds(&own.join(n))).collect();
    all.sort();
    all
}

/// Both as names beneath the root of their disk, every link on the way resolved now and none after.
fn beneath(own: &Path, docs: &Path) -> io::Result<(PathBuf, PathBuf, PathBuf)> {
    let (own, docs) = (own.canonicalize()?, docs.canonicalize()?);
    let root = docs.ancestors().last().unwrap_or(&docs).to_path_buf();
    let rel = |p: &Path| p.strip_prefix(&root).map(Path::to_path_buf).map_err(|_| io::Error::from(io::ErrorKind::CrossesDevices));
    Ok((root.clone(), rel(&own)?, rel(&docs)?))
}

/// `name` in the folder `at`, or `name (2)` and on while something is there by that name.
fn free(root: &Path, at: &Path, name: &OsStr) -> io::Result<PathBuf> {
    let (stem, dot) = match Path::new(name).extension() {
        Some(x) => (Path::new(name).file_stem().unwrap_or_default().to_string_lossy(), format!(".{}", x.to_string_lossy())),
        None => (name.to_string_lossy(), String::new()),
    };
    let all = (1..10_000).map(|n| at.join(if n == 1 { name.to_owned() } else { format!("{stem} ({n}){dot}").into() }));
    all.into_iter().find(|p| root.join(p).symlink_metadata().is_err()).ok_or_else(|| io::ErrorKind::AlreadyExists.into())
}

/// Moved; copied and then taken away where the two are on two disks.
fn carry(root: &Path, from: &Path, to: &Path, deep: usize) -> io::Result<()> {
    match phai_beneath::rename(root, from, to) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => across(root, from, to, deep),
        r => r,
    }
}

fn across(root: &Path, from: &Path, to: &Path, deep: usize) -> io::Result<()> {
    let m = root.join(from).symlink_metadata()?;
    if m.is_dir() {
        if deep > 64 {
            return Err(io::Error::other("too many folders one in another"));
        }
        phai_beneath::mkdir(root, to, 0o700)?;
        let names: Vec<_> = phai_beneath::list(root, from)?.flatten().map(|e| e.file_name()).collect();
        for n in names {
            across(root, &from.join(&n), &to.join(&n), deep + 1)?;
        }
        return phai_beneath::remove(root, from, true);
    }
    if m.is_file() {
        let mut out = phai_beneath::open(root, to, NEW)?;
        io::copy(&mut phai_beneath::open(root, from, READ)?, &mut out)?;
        out.sync_all()?;
    }
    // a link, a pipe: nothing of the person's
    phai_beneath::remove(root, from, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(n: &str) -> (PathBuf, PathBuf, PathBuf) {
        let d = std::env::temp_dir().join(format!("phai-rescue-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (own, docs) = (d.join("own"), d.join("เอกสาร"));
        std::fs::create_dir_all(&own).unwrap();
        (d, own, docs)
    }

    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<_> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    }

    #[test]
    fn loose_files_go_to_the_documents() {
        let (d, own, docs) = place("files");
        assert!(files(&own, &docs).unwrap().is_empty() && !docs.exists());
        for (n, t) in [("งาน.txt", "ใหม่"), ("gaan", "b"), (".rc", "x"), ("empty.txt", "")] {
            std::fs::write(own.join(n), t).unwrap();
        }
        std::fs::create_dir_all(own.join("lib/a")).unwrap();
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(docs.join("งาน.txt"), "เดิม").unwrap();
        assert_eq!(files(&own, &docs).unwrap().len(), 2);
        assert_eq!(names(&docs), ["gaan", "งาน (2).txt", "งาน.txt"]);
        assert_eq!(std::fs::read_to_string(docs.join("งาน.txt")).unwrap(), "เดิม", "nothing is written over");
        assert_eq!(names(&own), [".rc", "empty.txt", "lib"]);
        // another disk: by copying, a folder whole
        std::fs::write(own.join("lib/a/b.txt"), "ลึก").unwrap();
        let (root, o, t) = beneath(&own, &docs).unwrap();
        across(&root, &o.join("lib"), &t.join("lib"), 0).unwrap();
        assert_eq!(std::fs::read_to_string(docs.join("lib/a/b.txt")).unwrap(), "ลึก");
        assert_eq!(names(&own), [".rc", "empty.txt"]);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_leads_nowhere() {
        use std::os::unix::fs::symlink;
        let (d, own, docs) = place("links");
        let secret = d.join("secret");
        std::fs::create_dir_all(&secret).unwrap();
        std::fs::write(secret.join("key"), "k").unwrap();
        std::fs::create_dir_all(&docs).unwrap();
        // a link in the program's home is no file, nor a folder, of the person's
        symlink(secret.join("key"), own.join("key.txt")).unwrap();
        symlink(&secret, own.join("folder")).unwrap();
        assert!(files(&own, &docs).unwrap().is_empty() && all(&own, &docs, &[], "X").unwrap().is_none());
        // copied across, what is a link by then is not read
        std::fs::create_dir_all(own.join("f")).unwrap();
        symlink(secret.join("key"), own.join("f/key")).unwrap();
        let (root, o, t) = beneath(&own, &docs).unwrap();
        across(&root, &o.join("f"), &t.join("f"), 0).unwrap();
        assert!(names(&docs.join("f")).is_empty() && secret.join("key").exists());
        // the folder it goes to turned into a link on the way: nothing is put there
        std::fs::write(own.join("g.txt"), "g").unwrap();
        symlink(&secret, docs.join("turned")).unwrap();
        assert!(carry(&root, &o.join("g.txt"), &t.join("turned/g.txt"), 0).is_err());
        assert_eq!(names(&secret), ["key"]);
        std::fs::remove_dir_all(d).unwrap();
    }
}
