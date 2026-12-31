//! The box: a folder that archives are unpacked into, and out of which nothing they say can reach.
//!
//! Every name is walked from the box's root as chroot(2) would walk it: a link met on the way is followed inside the box, `/` is the box's
//! root and `..` stops at it. So a file goes where the package means it (through `lib` -> `usr/lib` too), and no chain of links leads out: a
//! check of the links' words alone does not hold (`up` -> `a/b/../..`, then `out` -> `up/..`). What is written is made new, never opened
//! through a link that stands there.
//!
//! What if: a device or a pipe (refused); set-user-ID (taken off); a file over a folder (refused); a hard link to nothing or to a link
//! (refused); links in a ring (refused); more files, bytes or folders in folders than allowed (refused). Whatever fails, the half-made
//! folder goes and the target was never there.
//!
//! **The pool** ([`Place::pool`]): programs of one family carry the same libraries, so a file's bytes are kept once, under their SHA-256, and each
//! box has a hard link to them; a package unpacked once is laid down again from its list ([`Entry`]) without being brought again. A program
//! cannot write in its box (run.rs), so none can change another's. What if: a disk without hard links, or a file with all the links it may have (the box
//! gets a copy of its own); a pool from which a file is gone or cut short (the list is not used, the package is brought again).

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use crate::BundleError;
use phai_tar::Kind;

/// In every box, so that `remove` takes away nothing else.
pub const MARK: &str = ".phai-bundle";

/// Names that packages share, and whose file each may be, the best first: without libblas.so.3 nothing that counts with matrices starts (mpv, 2026-12-30).
const CHOICES: [(&str, &[&str]); 3] = [
    ("usr/lib/LIB/libblas.so.3", &["usr/lib/LIB/openblas-pthread/libblas.so.3", "usr/lib/LIB/openblas-openmp/libblas.so.3", "usr/lib/LIB/openblas-serial/libblas.so.3", "usr/lib/LIB/blas/libblas.so.3"]),
    ("usr/lib/LIB/liblapack.so.3", &["usr/lib/LIB/openblas-pthread/liblapack.so.3", "usr/lib/LIB/openblas-openmp/liblapack.so.3", "usr/lib/LIB/openblas-serial/liblapack.so.3", "usr/lib/LIB/lapack/liblapack.so.3"]),
    ("usr/bin/awk", &["usr/bin/gawk", "usr/bin/mawk", "usr/bin/original-awk"]),
];

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub entries: usize,
    pub file: u64,
    pub total: u64,
    pub depth: usize,
}

impl Default for Limits {
    /// LibreOffice with all it needs is about 2 GiB.
    fn default() -> Limits {
        Limits { entries: 200_000, file: 2 << 30, total: 6 << 30, depth: 40 }
    }
}

/// A box being made; it is there under its name only after [`Place::done`].
pub struct Place {
    making: PathBuf,
    target: PathBuf,
    pub limits: Limits,
    pub entries: usize,
    pub bytes: u64,
    /// Where files' bytes are kept for all boxes of this person.
    pub pool: Option<PathBuf>,
    /// What was laid down since it was last taken away, in order.
    pub log: Vec<Entry>,
    finished: bool,
}

/// One thing laid down in a box, as a package's list keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Folder(String),
    /// Its name, its bytes' name in the pool (`SHA256-MODE`) and how many they are.
    File(String, String, u64),
    /// Its name, and the name it is the same file as.
    Same(String, String),
    Link(String, String),
}

/// A list as text, one thing a line, its parts between tabs; None when a name has a tab or a line's end in it.
pub fn write_list(all: &[Entry]) -> Option<String> {
    let mut out = String::new();
    for e in all {
        let line = match e {
            Entry::Folder(n) => ["d", n, "", ""].map(str::to_owned),
            Entry::File(n, key, size) => ["f".into(), n.clone(), key.clone(), size.to_string()],
            Entry::Same(n, to) => ["h", n, to, ""].map(str::to_owned),
            Entry::Link(n, to) => ["l", n, to, ""].map(str::to_owned),
        };
        if line.iter().any(|p| p.contains(['\t', '\n'])) {
            return None;
        }
        out.push_str(&line.join("\t"));
        out.push('\n');
    }
    Some(out)
}

/// The list written by [`write_list`]; None when it is not whole.
pub fn read_list(text: &str) -> Option<Vec<Entry>> {
    if !text.is_empty() && !text.ends_with('\n') {
        return None;
    }
    text.lines()
        .map(|l| match l.split('\t').collect::<Vec<_>>()[..] {
            ["d", n, "", ""] => Some(Entry::Folder(n.into())),
            ["f", n, key, size] if key.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') && !key.is_empty() => Some(Entry::File(n.into(), key.into(), size.parse().ok()?)),
            ["h", n, to, ""] => Some(Entry::Same(n.into(), to.into())),
            ["l", n, to, ""] => Some(Entry::Link(n.into(), to.into())),
            _ => None,
        })
        .collect()
}

/// Whether the pool still has every file of a list, whole.
pub fn in_pool(pool: &Path, all: &[Entry]) -> bool {
    all.iter().all(|e| !matches!(e, Entry::File(_, key, size) if !pool.join(key).symlink_metadata().is_ok_and(|m| m.is_file() && m.len() == *size)))
}

/// A path's parts, for the walk. A name with a backslash or a colon is an ordinary one on Linux and none on Windows.
fn parts(p: &str) -> Result<Vec<OsString>, BundleError> {
    if p.contains('\0') || (cfg!(windows) && p.contains(['\\', ':'])) {
        return Err(BundleError::Unsafe(format!("the name {p:?}")));
    }
    Ok(p.split('/').filter(|c| !c.is_empty() && *c != ".").map(OsString::from).collect())
}

impl Place {
    pub fn new(target: &Path, limits: Limits) -> Result<Place, BundleError> {
        let name = target.file_name().ok_or_else(|| BundleError::Unsafe("a folder with no name".into()))?;
        if target.symlink_metadata().is_ok() {
            return Err(BundleError::Io(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} is there already", target.display()))));
        }
        let making = target.with_file_name(format!(".{}.{}", name.to_string_lossy(), std::process::id()));
        // Made new: were one there, left by a run that was killed or put there by another, it is not gone into.
        fs::create_dir(&making)?;
        Ok(Place { making, target: target.to_owned(), limits, entries: 0, bytes: 0, pool: None, log: vec![], finished: false })
    }

    /// Where a name is, walked inside the box; what is not there yet is taken as written.
    fn walk(&self, name: &[OsString]) -> Result<PathBuf, BundleError> {
        let (mut left, mut at, mut links) = (VecDeque::from(name.to_vec()), PathBuf::new(), 0);
        while let Some(c) = left.pop_front() {
            if c == ".." {
                at.pop();
                continue;
            }
            at.push(&c);
            let real = self.making.join(&at);
            if real.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
                links += 1;
                if links > 40 {
                    return Err(BundleError::Unsafe(format!("links in a ring at {}", at.display())));
                }
                let to = fs::read_link(&real)?;
                at.pop();
                if to.has_root() {
                    at.clear();
                }
                for c in to.components().rev() {
                    match c {
                        Component::Normal(c) => left.push_front(c.to_owned()),
                        Component::ParentDir => left.push_front("..".into()),
                        _ => {}
                    }
                }
            }
            if at.components().count() > self.limits.depth {
                return Err(BundleError::Limit("folders in folders"));
            }
        }
        Ok(at)
    }

    /// Folders down to this one, those that are missing made.
    fn folder(&self, name: &[OsString]) -> Result<PathBuf, BundleError> {
        let at = self.walk(name)?;
        let mut real = self.making.clone();
        for c in at.components() {
            real.push(c);
            match real.symlink_metadata() {
                Ok(m) if m.is_dir() => {}
                Ok(_) => return Err(BundleError::Unsafe(format!("{} is not a folder", at.display()))),
                Err(_) => fs::create_dir(&real)?,
            }
        }
        Ok(at)
    }

    /// Where a new thing goes: its folder made, and what stands there under its name taken away, unless it is a folder.
    fn fresh(&self, name: &str) -> Result<(PathBuf, PathBuf), BundleError> {
        let mut all = parts(name)?;
        let last = all.pop().filter(|l| l != "..").ok_or_else(|| BundleError::Unsafe(format!("the name {name:?}")))?;
        let folder = self.folder(&all)?;
        let real = self.making.join(&folder).join(last);
        match real.symlink_metadata() {
            Ok(m) if m.is_dir() => return Err(BundleError::Unsafe(format!("{name} over a folder"))),
            Ok(_) => fs::remove_file(&real)?,
            Err(_) => {}
        }
        Ok((folder, real))
    }

    /// One archive, over what is there already: a package and those it needs share one box.
    pub fn tar<R: Read>(&mut self, mut tar: phai_tar::Reader<R>) -> Result<(), BundleError> {
        while let Some(h) = tar.next_header()? {
            let text = |b: Vec<u8>| String::from_utf8(b).map_err(|_| BundleError::BadFormat("a name that is not UTF-8"));
            let (name, link) = (text(h.path)?, text(h.link)?);
            self.entry(h.kind, &name, &link, h.mode, h.size, &mut tar)?;
        }
        Ok(())
    }

    /// One thing of a package's archive, whatever kind of archive it is.
    pub fn entry(&mut self, kind: Kind, name: &str, link: &str, mode: u32, size: u64, from: &mut impl Read) -> Result<(), BundleError> {
        self.entries += 1;
        if self.entries > self.limits.entries {
            return Err(BundleError::Limit("the number of files"));
        }
        // `..` in a package's own name has no honest use.
        if name.split('/').any(|c| c == "..") {
            return Err(BundleError::Unsafe(format!("the name {name:?}")));
        }
        match kind {
            Kind::Directory => self.made(name),
            Kind::File => self.file(name, mode, size, from),
            Kind::HardLink => self.same(name, link),
            Kind::Symlink => self.link(name, link),
            Kind::Other(k) => Err(BundleError::Unsafe(format!("{name}: a device, a pipe or another thing no box holds ({})", k as char))),
        }
    }

    /// A package laid down again from its list, its files out of the pool.
    pub fn again(&mut self, all: &[Entry]) -> Result<(), BundleError> {
        let pool = self.pool.clone().ok_or(BundleError::BadFormat("no pool"))?;
        for e in all {
            self.entries += 1;
            if self.entries > self.limits.entries {
                return Err(BundleError::Limit("the number of files"));
            }
            match e {
                Entry::Folder(n) => self.made(n)?,
                Entry::File(n, key, size) => {
                    self.room_for(*size)?;
                    let (_, real) = self.fresh(n)?;
                    put(&pool.join(key), &real)?;
                    self.log.push(e.clone());
                }
                Entry::Same(n, to) => self.same(n, to)?,
                Entry::Link(n, to) => self.link(n, to)?,
            }
        }
        Ok(())
    }

    fn made(&mut self, name: &str) -> Result<(), BundleError> {
        self.folder(&parts(name)?)?;
        self.log.push(Entry::Folder(name.into()));
        Ok(())
    }

    fn same(&mut self, name: &str, link: &str) -> Result<(), BundleError> {
        let mut to = parts(link)?;
        let last = to.pop().filter(|l| l != "..").ok_or_else(|| BundleError::Unsafe(format!("a link to {link:?}")))?;
        let to = self.making.join(self.walk(&to)?).join(last);
        if !to.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err(BundleError::Unsafe(format!("{name}: a link to {link}, which is no file here")));
        }
        let (_, real) = self.fresh(name)?;
        // Its own file under its own name again: taken away just now, had it been.
        if !to.exists() {
            return Err(BundleError::Unsafe(format!("{name}: a link to itself")));
        }
        put(&to, &real)?;
        self.log.push(Entry::Same(name.into(), link.into()));
        Ok(())
    }

    fn room_for(&mut self, size: u64) -> Result<(), BundleError> {
        self.bytes = self.bytes.saturating_add(size);
        if size > self.limits.file || self.bytes > self.limits.total {
            return Err(BundleError::Limit("the files' size"));
        }
        Ok(())
    }

    fn file(&mut self, name: &str, mode: u32, size: u64, from: &mut impl Read) -> Result<(), BundleError> {
        self.room_for(size)?;
        let (_, real) = self.fresh(name)?;
        // Its owner reads and writes; no set-user-ID, set-group-ID, nor others writing.
        let mode = mode & 0o755 | 0o600;
        // Into the pool under a name nobody else has, then under its bytes' own.
        let first = self.pool.as_ref().map_or(real.clone(), |p| p.join(format!(".new-{}", std::process::id())));
        if self.pool.is_some() {
            let _ = fs::remove_file(&first);
        }
        let mut f = fs::File::options().write(true).create_new(true).open(&first)?;
        let mut sum = Summed { to: &mut f, sum: phai_crypto::Sha256::new() };
        let copied = io::copy(from, &mut sum);
        let sum = sum.sum.finish();
        if copied? != size {
            return Err(BundleError::BadFormat("a file cut short"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(fs::Permissions::from_mode(mode))?;
        }
        drop(f);
        let key = format!("{}-{mode:o}", crate::pgp::hex(&sum));
        if let Some(pool) = &self.pool {
            let kept = pool.join(&key);
            if kept.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() == size) {
                fs::remove_file(&first)?;
            } else {
                fs::rename(&first, &kept)?;
            }
            put(&kept, &real)?;
        }
        self.log.push(Entry::File(name.into(), key, size));
        Ok(())
    }

    /// A link to `/etc/x` is written as one to `../../etc/x`: right in the box, whether it is made the root for the program or not.
    fn link(&mut self, name: &str, to: &str) -> Result<(), BundleError> {
        if to.is_empty() || to.len() > 4095 {
            return Err(BundleError::BadFormat("a link to nothing"));
        }
        parts(to)?;
        self.log.push(Entry::Link(name.into(), to.into()));
        let (folder, real) = self.fresh(name)?;
        let to = match to.strip_prefix('/') {
            Some(rest) => format!("{}{}", "../".repeat(folder.components().count()), rest.trim_start_matches('/')),
            None => to.to_owned(),
        };
        let to = if to.is_empty() { ".".to_owned() } else { to };
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, real)?;
        #[cfg(not(unix))]
        fs::write(real, to)?;
        Ok(())
    }

    /// What each package's own script would have linked by update-alternatives(1), which no box runs: of `CHOICES`, the first that is there.
    pub fn choose(&mut self) -> Result<(), BundleError> {
        for (name, of) in CHOICES {
            for lib in ["x86_64-linux-gnu", "aarch64-linux-gnu"] {
                let there = |b: &Place, n: &str| parts(n).and_then(|mut p| {
                    let last = p.pop().unwrap_or_default();
                    Ok(b.making.join(b.walk(&p)?).join(last).symlink_metadata().is_ok_and(|m| !m.is_dir()))
                }).unwrap_or(false);
                let name = name.replace("LIB", lib);
                if there(self, &name) {
                    continue;
                }
                if let Some(to) = of.iter().map(|o| o.replace("LIB", lib)).find(|o| there(self, o)) {
                    self.link(&name, &format!("/{to}"))?;
                }
            }
        }
        Ok(())
    }

    /// The box is whole: marked, and put under its name.
    pub fn done(mut self) -> Result<(), BundleError> {
        let (_, mark) = self.fresh(MARK)?;
        fs::File::options().write(true).create_new(true).open(mark)?;
        fs::rename(&self.making, &self.target)?;
        self.finished = true;
        Ok(())
    }
}

/// `from` under the name `to` too: a hard link, or a copy where there can be none.
fn put(from: &Path, to: &Path) -> io::Result<()> {
    match fs::hard_link(from, to) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => fs::copy(from, to).map(drop),
        r => r,
    }
}

/// What is written, and its SHA-256.
struct Summed<'a> {
    to: &'a mut fs::File,
    sum: phai_crypto::Sha256,
}

impl io::Write for Summed<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let n = self.to.write(b)?;
        self.sum.update(&b[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.to.flush()
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if !self.finished {
            let _ = fs::remove_dir_all(&self.making);
        }
    }
}

/// Takes a box away, and nothing that is not one.
pub fn remove(dir: &Path) -> Result<(), BundleError> {
    let real = |p: &Path, folder: bool| p.symlink_metadata().is_ok_and(|m| if folder { m.is_dir() } else { m.is_file() });
    if !real(dir, true) || !real(&dir.join(MARK), false) {
        return Err(BundleError::Unsafe(format!("{} is not a program's box", dir.display())));
    }
    Ok(fs::remove_dir_all(dir)?)
}
