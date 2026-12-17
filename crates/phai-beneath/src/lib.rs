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
//! - Elsewhere than Linux the same calls work on joined paths. Each part on the way is looked
//!   at first and a link (an NTFS junction too) refused with ELOOP's number.
//! - On Windows the gap between that look and the open is closed too (PHAI-BENEATH-01): the
//!   folder holding the name (the folder itself, to list it) is opened and held, the junction
//!   itself when it is one (FILE_FLAG_OPEN_REPARSE_POINT: refused, ELOOP), and the system is asked
//!   where that handle really is (GetFinalPathNameByHandleW, every junction on the way followed);
//!   unless that is the share's own real path or beneath it (compared part by part, without
//!   case, `\\?\` and `\\?\UNC\` made one with `C:` and `\\server\share`), EXDEV's number.
//!   The call then works on that real path while the handle lives: the handle has no
//!   FILE_SHARE_DELETE, and Windows renames or removes neither that folder nor any above it
//!   while it is open, so no part can be swapped until the call is done (a test swaps one at
//!   that very moment, and tries again once the folder is held). A file opened is checked the same
//!   way, from its own handle, without following a link at its end. What is left: names are
//!   folded with Unicode's lower case, not NTFS's own table (a name that
//!   differs only there is refused, never let out), so in a folder marked case-sensitive a
//!   sibling named as the share in another case would pass: the share's parent must be the
//!   administrator's alone.
//! - Elsewhere again (not Linux, not Windows: macOS for a preview) only the looks before and
//!   after: a part swapped for a link and back between the two is not seen; no share is served
//!   from there.
//! - A hard link: a second name, inside the share, of a file that may be outside it (made by
//!   someone who may write in the share and can reach that file, e.g. /etc/shadow on the same
//!   file system). No path shows it (its real path is the inside name, and RESOLVE_BENEATH does
//!   not refuse hard links), so a regular file is asked, from the very descriptor or handle opened
//!   (fstat's st_nlink; GetFileInformationByHandle's nNumberOfLinks on Windows), how many names it
//!   has: more than one, and it is refused with EMLINK's number (31, as Linux says it, on every
//!   system), whatever the other names are, inside or out (where they are cannot be asked
//!   safely). Refused so: `open` for reading or writing (a file to be emptied is emptied only after
//!   that look, never by O_TRUNC at the open), `stat` (its size and times are the outside file's),
//!   `may` (false) and `set_times` (it would change the outside file's; on Linux the times are
//!   set through the descriptor so checked, as `/proc/self/fd/N`). Folders have no hard links and
//!   are not asked. Left as they are: `remove` and `rename` of such a name (unlinkat and renameat
//!   take or move only that one name; the file and its other names are not touched), so a share's
//!   owner can still take a planted link away; and `list`, which shows the name with its size and
//!   times as any listing does (never its content). A site's own files have one name (a file
//!   written to a temporary name and renamed keeps one); a backup tool that hard-links copies
//!   (rsync --link-dest, cp -al) gives each two, and those are refused here until copied plainly.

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
            Component::Normal(n) => {
                // on Windows a name may reach another one: `secret.txt::$DATA` (a stream of the
                // file), `SECRET~1.TXT` (its short name), past every check made on the long one
                // (Fable's review F-20)
                if cfg!(windows) && n.to_str().is_none_or(|s| s.contains(':') || short_name(s)) {
                    return Err(invalid());
                }
                v.push(n)
            }
            Component::CurDir => {}
            _ => return Err(invalid()),
        }
    }
    Ok(v)
}

/// A Windows 8.3 short name: `~` and a digit (`PROGRA~1`, `ENV~1`).
pub fn short_name(s: &str) -> bool {
    s.as_bytes().windows(2).any(|w| w[0] == b'~' && w[1].is_ascii_digit())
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

/// The share's own entry, for where a name is needed: "." in the folder itself.
#[cfg_attr(all(target_os = "linux", not(test)), allow(dead_code))]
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

    const AT_FDCWD_INT: c_int = -100;

    extern "C" {
        fn syscall(n: c_long, ...) -> c_long;
        fn unlinkat(dirfd: c_int, path: *const c_char, flags: c_int) -> c_int;
        fn mkdirat(dirfd: c_int, path: *const c_char, mode: u32) -> c_int;
        fn renameat(olddir: c_int, old: *const c_char, newdir: c_int, new: *const c_char) -> c_int;
        fn utimensat(dirfd: c_int, path: *const c_char, times: *const Timespec, flags: c_int) -> c_int;
    }

    // the same numbers on x86_64 and aarch64 (asm-generic)
    // Linux numbers its newer calls the same on every architecture (the common table, 5.1 on),
    // except those that add a base of their own: there these numbers are other calls, so a build
    // for one stops here rather than call the wrong one (Fable's review F-24)
    #[cfg(any(target_arch = "mips", target_arch = "mips64", target_arch = "mips32r6", target_arch = "mips64r6"))]
    compile_error!("phai-beneath: openat2/faccessat2 are numbered from a base on MIPS: add its numbers");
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
    const O_NONBLOCK: u64 = 0o4000;
    const O_PATH: u64 = 0o10000000;
    const AT_FDCWD: c_long = -100;
    const AT_REMOVEDIR: c_int = 0x200;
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
        // O_NONBLOCK: opening a FIFO put under the folder would wait for a writer for ever and hold
        // the caller's thread (Fable's review F-24); on a file or a folder it changes nothing
        let nonblock = if how.path_only { 0 } else { O_NONBLOCK };
        let how = OpenHow { flags: flags | O_CLOEXEC | nonblock, mode, resolve: RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS };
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

    /// The times of the very file `f` (opened beneath the share, O_PATH), set through its magic
    /// link `/proc/self/fd/N`: utimensat cannot be given an O_PATH descriptor itself, and by its
    /// name in the folder the name could be swapped (for a hard link) after `f` was checked.
    pub fn set_times(f: &File, t: [Timespec; 2]) -> io::Result<()> {
        let p = CString::new(format!("/proc/self/fd/{}", f.as_raw_fd())).map_err(|_| invalid())?;
        // SAFETY: a NUL-ended path and two timespecs living through the call
        done(unsafe { utimensat(AT_FDCWD_INT, p.as_ptr(), t.as_ptr(), 0) })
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

/// EMLINK's number, as Linux says it: a regular file with more than one name (a hard link).
const EMLINK: i32 = 31;

/// How many names the file opened as `f` has (its hard links), asked of the open file itself.
#[cfg(unix)]
fn links(_f: &File, m: &Metadata) -> io::Result<u64> {
    Ok(std::os::unix::fs::MetadataExt::nlink(m))
}

#[cfg(windows)]
fn links(f: &File, _m: &Metadata) -> io::Result<u64> {
    win::links(f)
}

#[cfg(not(any(unix, windows)))]
fn links(_f: &File, _m: &Metadata) -> io::Result<u64> {
    Ok(1) // nothing to ask with: no share is served from there
}

/// `f`'s attributes, from the open file; a regular file with more than one name refused (EMLINK).
fn one_name(f: &File) -> io::Result<Metadata> {
    let m = f.metadata()?;
    if m.is_file() && links(f, &m)? > 1 {
        return Err(io::Error::from_raw_os_error(EMLINK));
    }
    Ok(m)
}

/// `rel` under the folder `root`, never out of it; a regular file with more than one name
/// (a hard link, perhaps to a file outside) is refused with EMLINK's number.
#[cfg(target_os = "linux")]
pub fn open(root: &Path, rel: &Path, how: How) -> io::Result<File> {
    // emptied only once it is known to have one name: never by O_TRUNC at the open
    let empty = how.truncate && how.write && !how.path_only && !how.create_new;
    let f = sys::open(root, &joined(rel)?, How { truncate: false, ..how })?;
    let m = one_name(&f)?;
    if empty && m.is_file() {
        f.set_len(0)?;
    }
    Ok(f)
}

/// `rel` under `root` with no link on the way (and, with `last`, none at its end either): each
/// part that is there is looked at, not followed; the first that is not ends the look (it is
/// made, or the call fails). ELOOP's number, as Linux says it.
#[cfg(not(target_os = "linux"))]
fn no_link(root: &Path, rel: &Path, last: bool) -> io::Result<PathBuf> {
    let parts = plain(rel)?;
    let mut at = root.to_path_buf();
    for (i, part) in parts.iter().enumerate() {
        if i + 1 == parts.len() && !last {
            break;
        }
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => return Err(io::Error::from_raw_os_error(ELOOP)),
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => return Err(e),
        }
    }
    Ok(root.join(joined(rel)?))
}

/// A file opened without following a link at its end: on Windows the link (or junction) itself
/// is opened, and refused below.
#[cfg(not(target_os = "linux"))]
fn options() -> std::fs::OpenOptions {
    #[allow(unused_mut)]
    let mut o = std::fs::OpenOptions::new();
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(&mut o, win::OPEN_REPARSE_POINT);
    o
}

/// ELOOP's and EXDEV's numbers, as Linux says them.
#[cfg(not(target_os = "linux"))]
const ELOOP: i32 = 40;
#[cfg(not(target_os = "linux"))]
const EXDEV: i32 = 18;

// Where a test steps in between the look and the open (to swap a folder for a junction there).
#[cfg(all(test, not(target_os = "linux")))]
thread_local! {
    static BETWEEN: std::cell::RefCell<std::collections::VecDeque<Box<dyn FnOnce()>>> = Default::default();
}

#[cfg(not(target_os = "linux"))]
fn between() {
    #[cfg(test)]
    if let Some(f) = BETWEEN.with(|b| b.borrow_mut().pop_front()) {
        f();
    }
}

/// Windows: where an open handle really is, and folders held so they cannot be swapped.
#[cfg(windows)]
mod win {
    use std::ffi::{c_void, OsString};
    use std::fs::File;
    use std::io;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::{Component, Path, PathBuf, Prefix};

    pub const OPEN_REPARSE_POINT: u32 = 0x0020_0000; // FILE_FLAG_OPEN_REPARSE_POINT
    const BACKUP_SEMANTICS: u32 = 0x0200_0000; // FILE_FLAG_BACKUP_SEMANTICS: a folder's handle
    const SHARE_READ_WRITE: u32 = 0x1 | 0x2; // FILE_SHARE_READ | FILE_SHARE_WRITE, not DELETE

    #[link(name = "kernel32")]
    extern "system" {
        // fileapi.h; flags 0: FILE_NAME_NORMALIZED | VOLUME_NAME_DOS
        fn GetFinalPathNameByHandleW(file: *mut c_void, path: *mut u16, len: u32, flags: u32) -> u32;
    }

    /// The path the system itself gives for an open handle (every junction and link on the way
    /// already followed), as `\\?\C:\...` or `\\?\UNC\server\share\...`.
    pub fn final_path(f: &File) -> io::Result<PathBuf> {
        let mut buf = vec![0u16; 512];
        loop {
            // SAFETY: an open handle that lives through the call and a buffer of `buf.len()`
            // UTF-16 units, its length given; the function writes at most that many
            let n = unsafe { GetFinalPathNameByHandleW(f.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, 0) } as usize;
            if n == 0 {
                return Err(io::Error::last_os_error());
            }
            if n < buf.len() {
                return Ok(PathBuf::from(OsString::from_wide(&buf[..n])));
            }
            if buf.len() >= 1 << 16 {
                return Err(io::Error::from_raw_os_error(36)); // ENAMETOOLONG's number
            }
            buf.resize(n + 1, 0); // n: the length needed, its NUL counted
        }
    }

    /// A path's parts to compare: the `\\?\` and `\\?\UNC\` prefixes made one with `C:` and
    /// `\\server\share`, each part folded to lower case (NTFS names compare without case).
    pub fn parts(p: &Path) -> Vec<String> {
        let mut v = Vec::new();
        for c in p.components() {
            match c {
                Component::Prefix(x) => v.push(match x.kind() {
                    Prefix::VerbatimDisk(d) | Prefix::Disk(d) => format!("{}:", (d as char).to_ascii_lowercase()),
                    Prefix::VerbatimUNC(a, b) | Prefix::UNC(a, b) => format!("\\\\{}\\{}", a.to_string_lossy(), b.to_string_lossy()).to_lowercase(),
                    _ => x.as_os_str().to_string_lossy().to_lowercase(),
                }),
                Component::RootDir | Component::CurDir => {}
                Component::ParentDir => v.push("..".into()),
                Component::Normal(n) => v.push(n.to_string_lossy().to_lowercase()),
            }
        }
        v
    }

    /// Whether `p` is `root` or beneath it, part by part (C:\share is not beneath C:\sha).
    pub fn inside(root: &Path, p: &Path) -> bool {
        let (r, p) = (parts(root), parts(p));
        p.len() >= r.len() && p[..r.len()] == r[..]
    }

    /// The share's own folder as the system names it (the administrator's links followed).
    pub fn real_root(root: &Path) -> io::Result<PathBuf> {
        std::fs::canonicalize(root)
    }

    #[repr(C)]
    #[derive(Default)]
    struct ByHandleFileInformation {
        attributes: u32,
        times: [u32; 6], // creation, last access, last write: FILETIMEs
        volume_serial: u32,
        size_high: u32,
        size_low: u32,
        number_of_links: u32,
        index_high: u32,
        index_low: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        // fileapi.h: BY_HANDLE_FILE_INFORMATION
        fn GetFileInformationByHandle(file: *mut c_void, info: *mut ByHandleFileInformation) -> i32;
    }

    /// How many names (hard links) the file open as `f` has.
    pub fn links(f: &File) -> io::Result<u64> {
        let mut info = ByHandleFileInformation::default();
        // SAFETY: an open handle that lives through the call and a BY_HANDLE_FILE_INFORMATION
        // the function fills
        if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info.number_of_links as u64)
    }

    /// A file or folder opened only for its attributes (FILE_READ_ATTRIBUTES), a link or
    /// junction at its end itself, shared with everyone (it is held only for the look).
    pub fn attributes(p: &Path) -> io::Result<File> {
        std::fs::OpenOptions::new().access_mode(0x80).share_mode(0x7).custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT).open(p)
    }

    /// Where `f` really is, refused with EXDEV unless beneath the share's real folder.
    pub fn check(root: &Path, f: &File) -> io::Result<PathBuf> {
        let (r, real) = (real_root(root)?, final_path(f)?);
        if inside(&r, &real) { Ok(real) } else { Err(io::Error::from_raw_os_error(super::EXDEV)) }
    }

    /// A folder opened and held: the junction itself when it is one, read access (so its share
    /// mode counts) and no FILE_SHARE_DELETE, so while the handle lives the folder cannot be
    /// renamed or removed, and Windows renames no folder above it either (it refuses to move a
    /// folder with something open beneath it).
    pub fn hold_dir(p: &Path) -> io::Result<File> {
        std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ_WRITE).custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT).open(p)
    }
}

/// The folder `up` (relative; "." the share) found with no link on the way, and the path to
/// work on in it. On Windows the folder is opened and held first: no link at its end, its real
/// path (the system's own, from the handle) beneath the share's (EXDEV otherwise), and that real
/// path is what is returned, unchanging while the handle lives. Elsewhere the joined path, after
/// the look.
#[cfg(not(target_os = "linux"))]
fn held(root: &Path, up: &Path) -> io::Result<(Option<File>, PathBuf)> {
    let p = if plain(up)?.is_empty() { root.to_path_buf() } else { no_link(root, up, true)? };
    between(); // the look done, the open to come: where a part may be swapped for a junction
    #[cfg(windows)]
    {
        let f = win::hold_dir(&p)?;
        let m = f.metadata()?;
        if m.file_type().is_symlink() {
            return Err(io::Error::from_raw_os_error(ELOOP));
        }
        if !m.is_dir() {
            return Err(io::Error::from_raw_os_error(20)); // ENOTDIR's number
        }
        let real = win::check(root, &f)?;
        between(); // held: a swap now is refused by the system
        Ok((Some(f), real))
    }
    #[cfg(not(windows))]
    {
        Ok((None, p))
    }
}

/// `held` for the folder holding `rel`, and `rel`'s own path in it (the folder itself for the
/// share, which has no name above it).
#[cfg(not(target_os = "linux"))]
fn held_name(root: &Path, rel: &Path) -> io::Result<(Option<File>, PathBuf)> {
    let (up, name) = split_or_self(rel)?;
    let (f, dir) = held(root, &up)?;
    Ok((f, if name == "." { dir } else { dir.join(name) }))
}

#[cfg(not(target_os = "linux"))]
pub fn open(root: &Path, rel: &Path, how: How) -> io::Result<File> {
    no_link(root, rel, true)?;
    // the folder it is in held (on Windows): a file is made or emptied only where it should be
    let (_dir, p) = held_name(root, rel)?;
    let f = if how.path_only || how.dir {
        let m = std::fs::metadata(&p)?;
        if how.dir && !m.is_dir() {
            return Err(io::Error::from_raw_os_error(20)); // ENOTDIR's number, as Linux says it
        }
        // Windows opens a folder only with backup semantics: the folder's metadata is what is
        // asked of it here, so a file handle is had where one can be
        if m.is_dir() {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "a folder is not opened as a file here"));
        }
        options().read(true).open(&p)?
    } else {
        // emptied only after the looks below, never at the open
        options().read(how.read || !how.write).write(how.write).create_new(how.create_new).open(&p)?
    };
    // what was opened is no link, and it is where the system says, beneath the share (Windows);
    // the way to it still has no link; a regular file has one name only
    if f.metadata()?.file_type().is_symlink() {
        return Err(io::Error::from_raw_os_error(ELOOP));
    }
    #[cfg(windows)]
    win::check(root, &f)?;
    no_link(root, rel, true)?;
    let m = one_name(&f)?;
    if how.truncate && how.write && !how.path_only && !how.create_new && m.is_file() {
        f.set_len(0)?;
    }
    Ok(f)
}

/// The attributes of `rel` (a link is never followed: ELOOP on Linux; a regular file with more
/// than one name: EMLINK, its attributes may be an outside file's).
#[cfg(target_os = "linux")]
pub fn stat(root: &Path, rel: &Path) -> io::Result<Metadata> {
    open(root, rel, How::PATH)?.metadata()
}

#[cfg(windows)]
pub fn stat(root: &Path, rel: &Path) -> io::Result<Metadata> {
    no_link(root, rel, true)?;
    let (_dir, p) = held_name(root, rel)?;
    // asked of a handle, not the name: the names it has, and where it really is
    let f = win::attributes(&p)?;
    if f.metadata()?.file_type().is_symlink() {
        return Err(io::Error::from_raw_os_error(ELOOP));
    }
    win::check(root, &f)?;
    one_name(&f)
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn stat(root: &Path, rel: &Path) -> io::Result<Metadata> {
    no_link(root, rel, true)?;
    let (_dir, p) = held_name(root, rel)?;
    let m = std::fs::symlink_metadata(p)?;
    if m.file_type().is_symlink() {
        return Err(io::Error::from_raw_os_error(ELOOP));
    }
    #[cfg(unix)]
    if m.is_file() && std::os::unix::fs::MetadataExt::nlink(&m) > 1 {
        return Err(io::Error::from_raw_os_error(EMLINK));
    }
    Ok(m)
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
    // the folder itself held while it is read (Windows)
    let (dir, p) = held(root, rel)?;
    Ok(List { entries: std::fs::read_dir(p)?, _dir: dir })
}

/// The folder `rel` made, with `mode`.
#[cfg(target_os = "linux")]
pub fn mkdir(root: &Path, rel: &Path, mode: u32) -> io::Result<()> {
    let (up, name) = split(rel)?;
    sys::mkdir(&open(root, &up, How { dir: true, ..How::PATH })?, &name, mode & 0o7777)
}

#[cfg(not(target_os = "linux"))]
pub fn mkdir(root: &Path, rel: &Path, _mode: u32) -> io::Result<()> {
    let (up, name) = split(rel)?;
    let (_dir, p) = held(root, &up)?;
    std::fs::create_dir(p.join(name))
}

/// `rel` removed: a file, or (`dir`) an empty folder.
#[cfg(target_os = "linux")]
pub fn remove(root: &Path, rel: &Path, dir: bool) -> io::Result<()> {
    let (up, name) = split(rel)?;
    sys::unlink(&open(root, &up, How { dir: true, ..How::PATH })?, &name, dir)
}

#[cfg(not(target_os = "linux"))]
pub fn remove(root: &Path, rel: &Path, dir: bool) -> io::Result<()> {
    let (up, name) = split(rel)?;
    let (_held, p) = held(root, &up)?;
    // a link at the end is taken away itself, as unlinkat does
    let p = p.join(name);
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
    let ((ua, a), (ub, b)) = (split(from)?, split(to)?);
    let ((_ha, pa), (_hb, pb)) = (held(root, &ua)?, held(root, &ub)?);
    std::fs::rename(pa.join(a), pb.join(b))
}

/// The last access and last write times of `rel` (seconds and nanoseconds since 1970; None: left
/// as it is). On Linux only the owner (or root) may set a time of their choosing. A regular file
/// with more than one name is refused (EMLINK): its times may be an outside file's.
#[cfg(target_os = "linux")]
pub fn set_times(root: &Path, rel: &Path, accessed: Option<(i64, i64)>, modified: Option<(i64, i64)>) -> io::Result<()> {
    let ts = |t: Option<(i64, i64)>| t.map_or(sys::Timespec { sec: 0, nsec: sys::UTIME_OMIT }, |(sec, nsec)| sys::Timespec { sec, nsec });
    // the very file opened (and checked) beneath the share, not its name again
    sys::set_times(&open(root, rel, How::PATH)?, [ts(accessed), ts(modified)])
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
    no_link(root, rel, true)?;
    let (_dir, p) = held_name(root, rel)?;
    // a folder opens for its times only with backup semantics on Windows: left as it is there
    match options().write(true).open(&p) {
        Ok(f) => {
            one_name(&f)?;
            f.set_times(t)
        }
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
    stat(root, rel).is_ok()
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
