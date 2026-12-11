//! Files and folders under a shared folder, never out of it.
//!
//! A program that checks a path and then opens it leaves a moment between the two: someone who
//! may write in the share can put a link (or move a folder) in its place, and the open follows it
//! out of the share. Here nothing is checked first and opened after. On Linux every path is
//! opened with openat2(2) from the share's folder with RESOLVE_BENEATH, RESOLVE_NO_SYMLINKS and
//! RESOLVE_NO_MAGICLINKS (linux/openat2.h), so the kernel itself refuses, at every step of the
//! walk and at the moment of the open, a `..` that would leave the folder and any link. What
//! changes a name (make, remove, rename, times, may-I) does it through the folder holding it,
//! opened the same way, with the *at(2) calls: never by a whole path again.
//!
//! - The share's own folder is opened by its path (the administrator's, not the person's).
//! - Paths are relative and plain: an absolute one, a `..` or a prefix is refused before the
//!   kernel is asked (EINVAL); `.` parts are left out; "" or "." is the share itself.
//! - A link, anywhere on the way or at the end: ELOOP. A way out: EXDEV. A kernel older than 5.6
//!   (no openat2): ENOSYS, and nothing is opened (never a weaker open in its place).
//! - The checks are the calling thread's: a thread that became a person (setfsuid) is checked
//!   as that person, ACLs included.
//! - Elsewhere than Linux (Windows, for the tests and the preview) the same calls work on joined
//!   paths: no guard, as there is no share served there.

use std::ffi::OsString;
use std::fs::{File, Metadata, ReadDir};
use std::io;
use std::path::{Component, Path, PathBuf};

/// How a file is opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct How {
    pub read: bool,
    pub write: bool,
    /// Emptied when opened (with `write`).
    pub truncate: bool,
    /// Made, and refused if it is there (with `write`); its mode is `mode`.
    pub create_new: bool,
    /// Only a folder.
    pub dir: bool,
    /// Neither read nor written: only to say where it is (O_PATH), for its attributes.
    pub path_only: bool,
    /// The new file's mode (the umask and the folder's default ACL still apply).
    pub mode: u32,
}

impl How {
    pub const READ: How = How { read: true, write: false, truncate: false, create_new: false, dir: false, path_only: false, mode: 0 };
    pub const WRITE: How = How { read: false, write: true, truncate: false, create_new: false, dir: false, path_only: false, mode: 0 };
    pub const READ_WRITE: How = How { read: true, write: true, truncate: false, create_new: false, dir: false, path_only: false, mode: 0 };
    pub const PATH: How = How { read: false, write: false, truncate: false, create_new: false, dir: false, path_only: true, mode: 0 };

    /// A new file, refused if the name is taken.
    pub const fn create_new(mode: u32) -> How {
        How { read: false, write: true, truncate: false, create_new: true, dir: false, path_only: false, mode }
    }
}

fn invalid() -> io::Error {
    io::Error::from_raw_os_error(22) // EINVAL
}

/// `rel`'s parts, each a plain name: nothing absolute, no `..`, no prefix; `.` left out.
pub fn plain(rel: &Path) -> io::Result<Vec<&std::ffi::OsStr>> {
    let mut v = Vec::new();
    for c in rel.components() {
        match c {
            Component::Normal(n) => v.push(n),
            Component::CurDir => {}
            _ => return Err(invalid()),
        }
    }
    Ok(v)
}

/// `rel` as one plain relative path ("." for the share itself).
fn joined(rel: &Path) -> io::Result<PathBuf> {
    let p = plain(rel)?;
    Ok(if p.is_empty() { PathBuf::from(".") } else { p.iter().collect() })
}

/// The folder holding `rel` (relative, "." at the top) and its last name; the share itself has
/// none (EINVAL: it is never made, removed or renamed).
fn split(rel: &Path) -> io::Result<(PathBuf, OsString)> {
    let mut p = plain(rel)?;
    let last = p.pop().ok_or_else(invalid)?.to_os_string();
    Ok((if p.is_empty() { PathBuf::from(".") } else { p.iter().collect() }, last))
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
/// The share's own entry, for where a name is needed: "." in the folder itself.
fn split_or_self(rel: &Path) -> io::Result<(PathBuf, OsString)> {
    if plain(rel)?.is_empty() {
        return Ok((PathBuf::from("."), OsString::from(".")));
    }
    split(rel)
}

#[cfg(target_os = "linux")]
mod sys {
    use super::{How, invalid};
    use std::ffi::{CString, OsStr};
    use std::fs::File;
    use std::io;
    use std::os::raw::{c_char, c_int, c_long};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::{AsRawFd, FromRawFd};
    use std::path::Path;

    extern "C" {
        fn syscall(n: c_long, ...) -> c_long;
        fn unlinkat(dirfd: c_int, path: *const c_char, flags: c_int) -> c_int;
        fn mkdirat(dirfd: c_int, path: *const c_char, mode: u32) -> c_int;
        fn renameat(olddir: c_int, old: *const c_char, newdir: c_int, new: *const c_char) -> c_int;
        fn utimensat(dirfd: c_int, path: *const c_char, times: *const Timespec, flags: c_int) -> c_int;
    }

    // the same numbers on x86_64 and aarch64 (asm-generic)
    const SYS_OPENAT2: c_long = 437;
    const SYS_FACCESSAT2: c_long = 439;

    const O_RDONLY: u64 = 0;
    const O_WRONLY: u64 = 1;
    const O_RDWR: u64 = 2;
    const O_CREAT: u64 = 0o100;
    const O_EXCL: u64 = 0o200;
    const O_TRUNC: u64 = 0o1000;
    const O_DIRECTORY: u64 = 0o200000;
    const O_CLOEXEC: u64 = 0o2000000;
    const O_PATH: u64 = 0o10000000;
    const AT_FDCWD: c_long = -100;
    const AT_REMOVEDIR: c_int = 0x200;
    const AT_SYMLINK_NOFOLLOW: c_int = 0x100;
    const AT_EACCESS: c_long = 0x200;
    const AT_EMPTY_PATH: c_long = 0x1000;
    const RESOLVE_NO_MAGICLINKS: u64 = 0x02;
    const RESOLVE_NO_SYMLINKS: u64 = 0x04;
    const RESOLVE_BENEATH: u64 = 0x08;
    pub const UTIME_OMIT: i64 = (1 << 30) - 2;

    #[repr(C)]
    pub struct Timespec {
        pub sec: i64,
        pub nsec: i64,
    }

    /// struct open_how (linux/openat2.h); its size is passed with it.
    #[repr(C)]
    struct OpenHow {
        flags: u64,
        mode: u64,
        resolve: u64,
    }

    fn c(s: &OsStr) -> io::Result<CString> {
        CString::new(s.as_bytes()).map_err(|_| invalid())
    }

    fn openat2(dirfd: c_long, path: &CString, how: &OpenHow) -> io::Result<File> {
        // SAFETY: a NUL-ended path and a struct open_how that live through the call, its size
        // given; the descriptor answered is new and ours alone
        let fd = unsafe { syscall(SYS_OPENAT2, dirfd, path.as_ptr(), how as *const OpenHow, std::mem::size_of::<OpenHow>()) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: as above
        Ok(unsafe { File::from_raw_fd(fd as c_int) })
    }

    /// The share's folder itself, by its path (the administrator's: links in it are theirs).
    fn root(root: &Path) -> io::Result<File> {
        openat2(AT_FDCWD, &c(root.as_os_str())?, &OpenHow { flags: O_PATH | O_DIRECTORY | O_CLOEXEC, mode: 0, resolve: 0 })
    }

    pub fn open(root_dir: &Path, rel: &Path, how: How) -> io::Result<File> {
        let r = root(root_dir)?;
        let mut flags = if how.path_only {
            O_PATH
        } else if how.read && how.write {
            O_RDWR
        } else if how.write {
            O_WRONLY
        } else {
            O_RDONLY
        };
        if how.dir {
            flags |= O_DIRECTORY;
        }
        if how.truncate && !how.path_only {
            flags |= O_TRUNC;
        }
        if how.create_new && !how.path_only {
            flags |= O_CREAT | O_EXCL;
        }
        let mode = if how.create_new { (how.mode & 0o7777) as u64 } else { 0 };
        let how = OpenHow { flags: flags | O_CLOEXEC, mode, resolve: RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS };
        openat2(r.as_raw_fd() as c_long, &c(rel.as_os_str())?, &how)
    }

    fn done(r: c_int) -> io::Result<()> {
        if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub fn unlink(parent: &File, name: &OsStr, dir: bool) -> io::Result<()> {
        let n = c(name)?;
        // SAFETY: a NUL-ended name relative to an open folder
        done(unsafe { unlinkat(parent.as_raw_fd(), n.as_ptr(), if dir { AT_REMOVEDIR } else { 0 }) })
    }

    pub fn mkdir(parent: &File, name: &OsStr, mode: u32) -> io::Result<()> {
        let n = c(name)?;
        // SAFETY: as above
        done(unsafe { mkdirat(parent.as_raw_fd(), n.as_ptr(), mode) })
    }

    pub fn rename(from: &File, a: &OsStr, to: &File, b: &OsStr) -> io::Result<()> {
        let (a, b) = (c(a)?, c(b)?);
        // SAFETY: two folders and two NUL-ended names
        done(unsafe { renameat(from.as_raw_fd(), a.as_ptr(), to.as_raw_fd(), b.as_ptr()) })
    }

    pub fn set_times(parent: &File, name: &OsStr, t: [Timespec; 2]) -> io::Result<()> {
        let n = c(name)?;
        // SAFETY: a NUL-ended name and two timespecs living through the call; a link at the end
        // is never followed
        done(unsafe { utimensat(parent.as_raw_fd(), n.as_ptr(), t.as_ptr(), AT_SYMLINK_NOFOLLOW) })
    }

    /// faccessat2(2) with AT_EACCESS on the opened file itself (AT_EMPTY_PATH): asked as the
    /// thread's fsuid, fsgid and groups, ACLs included. By raw system call: musl drops AT_EACCESS
    /// when the real and effective ids are the same (root's), and access(2) asks as the real id.
    pub fn may(f: &File, mode: i32) -> bool {
        let empty = c"";
        // SAFETY: an open descriptor and an empty NUL-ended path
        unsafe { syscall(SYS_FACCESSAT2, f.as_raw_fd() as c_long, empty.as_ptr(), mode as c_long, AT_EACCESS | AT_EMPTY_PATH) == 0 }
    }
}

/// `rel` under the folder `root`, never out of it.
#[cfg(target_os = "linux")]
pub fn open(root: &Path, rel: &Path, how: How) -> io::Result<File> {
    sys::open(root, &joined(rel)?, how)
}

#[cfg(not(target_os = "linux"))]
pub fn open(root: &Path, rel: &Path, how: How) -> io::Result<File> {
    let p = root.join(joined(rel)?);
    if how.path_only || how.dir {
        let m = std::fs::metadata(&p)?;
        if how.dir && !m.is_dir() {
            return Err(io::Error::from_raw_os_error(20)); // ENOTDIR's number, as Linux says it
        }
        // Windows opens a folder only with backup semantics: the folder's metadata is what is
        // asked of it here, so a file handle is had where one can be
        if m.is_dir() {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "a folder is not opened as a file here"));
        }
        return File::open(&p);
    }
    std::fs::OpenOptions::new().read(how.read || !how.write).write(how.write).truncate(how.truncate && how.write).create_new(how.create_new).open(&p)
}

/// The attributes of `rel` (a link is never followed: ELOOP on Linux).
#[cfg(target_os = "linux")]
pub fn stat(root: &Path, rel: &Path) -> io::Result<Metadata> {
    open(root, rel, How::PATH)?.metadata()
}

#[cfg(not(target_os = "linux"))]
pub fn stat(root: &Path, rel: &Path) -> io::Result<Metadata> {
    std::fs::symlink_metadata(root.join(joined(rel)?))
}

/// A folder's entries being read (without `.` and `..`), as read_dir gives them.
///
/// Use each entry's `file_name`, `file_type` and `metadata` (a link not followed) while the
/// `List` lives: on Linux the folder is read through the descriptor opened beneath the share,
/// as `/proc/self/fd/N`, and musl's std asks an entry's metadata (and its type, where the file
/// system does not say it) by that path, so the descriptor is kept until the `List` is dropped.
/// An entry's `path` is therefore not a path in the share.
pub struct List {
    entries: ReadDir,
    _dir: Option<File>,
}

impl Iterator for List {
    type Item = io::Result<std::fs::DirEntry>;
    fn next(&mut self) -> Option<Self::Item> {
        self.entries.next()
    }
}

/// The folder `rel`'s entries.
#[cfg(target_os = "linux")]
pub fn list(root: &Path, rel: &Path) -> io::Result<List> {
    use std::os::unix::io::AsRawFd;
    let f = open(root, rel, How { read: true, dir: true, ..How::default() })?;
    // opendir of the descriptor's own folder: the magic link names that very folder, whatever
    // has been moved or linked since
    let entries = std::fs::read_dir(format!("/proc/self/fd/{}", f.as_raw_fd()))?;
    Ok(List { entries, _dir: Some(f) })
}

#[cfg(not(target_os = "linux"))]
pub fn list(root: &Path, rel: &Path) -> io::Result<List> {
    Ok(List { entries: std::fs::read_dir(root.join(joined(rel)?))?, _dir: None })
}

/// The folder `rel` made, with `mode`.
#[cfg(target_os = "linux")]
pub fn mkdir(root: &Path, rel: &Path, mode: u32) -> io::Result<()> {
    let (up, name) = split(rel)?;
    sys::mkdir(&open(root, &up, How { dir: true, ..How::PATH })?, &name, mode & 0o7777)
}

#[cfg(not(target_os = "linux"))]
pub fn mkdir(root: &Path, rel: &Path, _mode: u32) -> io::Result<()> {
    split(rel)?;
    std::fs::create_dir(root.join(joined(rel)?))
}

/// `rel` removed: a file, or (`dir`) an empty folder.
#[cfg(target_os = "linux")]
pub fn remove(root: &Path, rel: &Path, dir: bool) -> io::Result<()> {
    let (up, name) = split(rel)?;
    sys::unlink(&open(root, &up, How { dir: true, ..How::PATH })?, &name, dir)
}

#[cfg(not(target_os = "linux"))]
pub fn remove(root: &Path, rel: &Path, dir: bool) -> io::Result<()> {
    split(rel)?;
    let p = root.join(joined(rel)?);
    if dir { std::fs::remove_dir(p) } else { std::fs::remove_file(p) }
}

/// `from` renamed to `to`, both in the share (one taken by the other's name is replaced, as
/// rename(2) does).
#[cfg(target_os = "linux")]
pub fn rename(root: &Path, from: &Path, to: &Path) -> io::Result<()> {
    let ((ua, a), (ub, b)) = (split(from)?, split(to)?);
    let dir = How { dir: true, ..How::PATH };
    sys::rename(&open(root, &ua, dir)?, &a, &open(root, &ub, dir)?, &b)
}

#[cfg(not(target_os = "linux"))]
pub fn rename(root: &Path, from: &Path, to: &Path) -> io::Result<()> {
    split(from)?;
    split(to)?;
    std::fs::rename(root.join(joined(from)?), root.join(joined(to)?))
}

/// The last access and last write times of `rel` (seconds and nanoseconds since 1970; None: left
/// as it is). On Linux only the owner (or root) may set a time of their choosing.
#[cfg(target_os = "linux")]
pub fn set_times(root: &Path, rel: &Path, accessed: Option<(i64, i64)>, modified: Option<(i64, i64)>) -> io::Result<()> {
    let (up, name) = split_or_self(rel)?;
    let ts = |t: Option<(i64, i64)>| t.map_or(sys::Timespec { sec: 0, nsec: sys::UTIME_OMIT }, |(sec, nsec)| sys::Timespec { sec, nsec });
    sys::set_times(&open(root, &up, How { dir: true, ..How::PATH })?, &name, [ts(accessed), ts(modified)])
}

#[cfg(not(target_os = "linux"))]
pub fn set_times(root: &Path, rel: &Path, accessed: Option<(i64, i64)>, modified: Option<(i64, i64)>) -> io::Result<()> {
    let at = |(s, n): (i64, i64)| std::time::UNIX_EPOCH + std::time::Duration::new(s.max(0) as u64, n.clamp(0, 999_999_999) as u32);
    let mut t = std::fs::FileTimes::new();
    if let Some(a) = accessed {
        t = t.set_accessed(at(a));
    }
    if let Some(m) = modified {
        t = t.set_modified(at(m));
    }
    let p = root.join(joined(rel)?);
    // a folder opens for its times only with backup semantics on Windows: left as it is there
    match std::fs::OpenOptions::new().write(true).open(&p) {
        Ok(f) => f.set_times(t),
        Err(_) if p.is_dir() => Ok(()),
        Err(e) => Err(e),
    }
}

/// What `may` asks: to read, to write, and to go into (a folder).
pub const R_OK: i32 = 4;
pub const W_OK: i32 = 2;
pub const X_OK: i32 = 1;

/// Whether this thread's person may `mode` (R_OK, W_OK, X_OK) the file or folder `rel`, as the
/// kernel says; false for what cannot be reached beneath the share.
#[cfg(target_os = "linux")]
pub fn may(root: &Path, rel: &Path, mode: i32) -> bool {
    open(root, rel, How::PATH).is_ok_and(|f| sys::may(&f, mode))
}

#[cfg(not(target_os = "linux"))]
pub fn may(root: &Path, rel: &Path, _mode: i32) -> bool {
    joined(rel).is_ok_and(|r| root.join(r).exists())
}

/// Whether the person may take `rel` out of its folder: write and go into the folder it is in.
pub fn may_delete(root: &Path, rel: &Path) -> bool {
    split(rel).is_ok_and(|(up, _)| may(root, &up, W_OK | X_OK))
}

/// `path` (inside `root`) as a path relative to it; None if it is not inside.
pub fn relative<'a>(root: &Path, path: &'a Path) -> Option<&'a Path> {
    path.strip_prefix(root).ok()
}

#[cfg(test)]
mod tests;
