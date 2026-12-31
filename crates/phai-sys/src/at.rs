//! Files and folders by an open folder and one name (openat(2) and the calls beside it): what `std` has no way to say, for
//! programs that walk trees people own (`phai-tools`: rm, cp, mv, chmod, chown, find, du). A name is looked up in the folder
//! held open, never by its whole path again: a folder on the way changed for a link leads nowhere else, and a tree deeper
//! than PATH_MAX (4,096 bytes) is walked as any other. Linux on x86-64 and ARM64; no `struct` of libc's is read but `stat`,
//! written out here from the kernel's own (asm/stat.h).

use std::ffi::{c_char, c_int, c_long, c_void, CString, OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

extern "C" {
    fn openat(dir: c_int, path: *const c_char, flags: c_int, ...) -> c_int;
    fn fstatat(dir: c_int, path: *const c_char, st: *mut RawStat, flags: c_int) -> c_int;
    fn unlinkat(dir: c_int, path: *const c_char, flags: c_int) -> c_int;
    fn mkdirat(dir: c_int, path: *const c_char, mode: u32) -> c_int;
    fn symlinkat(target: *const c_char, dir: c_int, path: *const c_char) -> c_int;
    fn linkat(a: c_int, from: *const c_char, b: c_int, to: *const c_char, flags: c_int) -> c_int;
    fn renameat(a: c_int, from: *const c_char, b: c_int, to: *const c_char) -> c_int;
    fn mknodat(dir: c_int, path: *const c_char, mode: u32, dev: u64) -> c_int;
    fn fchownat(dir: c_int, path: *const c_char, uid: u32, gid: u32, flags: c_int) -> c_int;
    fn fchmod(fd: c_int, mode: u32) -> c_int;
    fn chmod(path: *const c_char, mode: u32) -> c_int;
    fn utimensat(dir: c_int, path: *const c_char, times: *const [Time; 2], flags: c_int) -> c_int;
    fn readlinkat(dir: c_int, path: *const c_char, buf: *mut c_char, len: usize) -> isize;
    fn faccessat(dir: c_int, path: *const c_char, mode: c_int, flags: c_int) -> c_int;
    fn lseek(fd: c_int, off: i64, whence: c_int) -> i64;
    fn umask(mask: u32) -> u32;
    fn syscall(n: c_long, ...) -> c_long;
    fn flistxattr(fd: c_int, list: *mut c_char, size: usize) -> isize;
    fn fgetxattr(fd: c_int, name: *const c_char, value: *mut c_void, size: usize) -> isize;
    fn fsetxattr(fd: c_int, name: *const c_char, value: *const c_void, size: usize, flags: c_int) -> c_int;
}

const AT_FDCWD: c_int = -100;
const AT_NOFOLLOW: c_int = 0x100;
const AT_REMOVEDIR: c_int = 0x200;
const AT_FOLLOW: c_int = 0x400;

pub const O_RDONLY: c_int = 0;
pub const O_WRONLY: c_int = 1;
pub const O_RDWR: c_int = 2;
pub const O_CREAT: c_int = 0o100;
pub const O_EXCL: c_int = 0o200;
pub const O_NOCTTY: c_int = 0o400;
pub const O_TRUNC: c_int = 0o1000;
pub const O_APPEND: c_int = 0o2000;
pub const O_NONBLOCK: c_int = 0o4000;
const O_CLOEXEC: c_int = 0o2000000;
const O_PATH: c_int = 0o10000000;
// these two are numbered another way on ARM64 (asm/fcntl.h)
#[cfg(target_arch = "aarch64")]
const O_DIRECTORY: c_int = 0o40000;
#[cfg(target_arch = "aarch64")]
pub const O_NOFOLLOW: c_int = 0o100000;
#[cfg(not(target_arch = "aarch64"))]
const O_DIRECTORY: c_int = 0o200000;
#[cfg(not(target_arch = "aarch64"))]
pub const O_NOFOLLOW: c_int = 0o400000;

#[cfg(target_arch = "x86_64")]
const SYS_GETDENTS64: c_long = 217;
#[cfg(target_arch = "x86_64")]
const SYS_RENAMEAT2: c_long = 316;
#[cfg(target_arch = "aarch64")]
const SYS_GETDENTS64: c_long = 61;
#[cfg(target_arch = "aarch64")]
const SYS_RENAMEAT2: c_long = 276;
const SYS_FCHMODAT2: c_long = 452;

/// The kinds in a mode (S_IFMT and its values).
pub const S_IFMT: u32 = 0o170000;
pub const S_IFSOCK: u32 = 0o140000;
pub const S_IFLNK: u32 = 0o120000;
pub const S_IFREG: u32 = 0o100000;
pub const S_IFBLK: u32 = 0o060000;
pub const S_IFDIR: u32 = 0o040000;
pub const S_IFCHR: u32 = 0o020000;
pub const S_IFIFO: u32 = 0o010000;

/// A time: seconds since 1970 (before it, negative) and the nanoseconds after them.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Time {
    pub sec: i64,
    pub nsec: i64,
}

impl Time {
    /// The moment the call is made (UTIME_NOW): whoever may write a file may say this, only its owner any other time.
    pub const NOW: Time = Time { sec: 0, nsec: (1 << 30) - 1 };
    /// Left as it is (UTIME_OMIT).
    pub const KEEP: Time = Time { sec: 0, nsec: (1 << 30) - 2 };
}

#[cfg(target_arch = "x86_64")]
#[repr(C)]
#[derive(Default)]
struct RawStat {
    dev: u64,
    ino: u64,
    nlink: u64,
    mode: u32,
    uid: u32,
    gid: u32,
    pad: u32,
    rdev: u64,
    size: i64,
    blksize: i64,
    blocks: i64,
    atime: Time,
    mtime: Time,
    ctime: Time,
    unused: [i64; 3],
}

#[cfg(target_arch = "aarch64")]
#[repr(C)]
#[derive(Default)]
struct RawStat {
    dev: u64,
    ino: u64,
    mode: u32,
    nlink: u32,
    uid: u32,
    gid: u32,
    rdev: u64,
    pad: u64,
    size: i64,
    blksize: i32,
    pad2: i32,
    blocks: i64,
    atime: Time,
    mtime: Time,
    ctime: Time,
    unused: [u32; 2],
}

/// What stat(2) says of a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stat {
    pub dev: u64,
    pub ino: u64,
    pub nlink: u64,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub rdev: u64,
    pub size: u64,
    pub blksize: u64,
    /// Of 512 bytes each.
    pub blocks: u64,
    pub atime: Time,
    pub mtime: Time,
    pub ctime: Time,
}

impl Stat {
    pub fn kind(&self) -> u32 {
        self.mode & S_IFMT
    }
    pub fn is_dir(&self) -> bool {
        self.kind() == S_IFDIR
    }
    pub fn is_link(&self) -> bool {
        self.kind() == S_IFLNK
    }
    pub fn is_file(&self) -> bool {
        self.kind() == S_IFREG
    }
    /// The rights alone, set-user-id, set-group-id and sticky among them.
    pub fn rights(&self) -> u32 {
        self.mode & 0o7777
    }
    /// Which file this is, whatever name led to it.
    pub fn id(&self) -> (u64, u64) {
        (self.dev, self.ino)
    }
}

/// A device's number in its two parts, as makedev(3) puts them together.
pub fn major(dev: u64) -> u32 {
    (((dev >> 8) & 0xfff) | ((dev >> 32) & !0xfff)) as u32
}
pub fn minor(dev: u64) -> u32 {
    ((dev & 0xff) | ((dev >> 12) & !0xff)) as u32
}
pub fn makedev(major: u32, minor: u32) -> u64 {
    let (a, i) = (u64::from(major), u64::from(minor));
    ((a & 0xfff) << 8) | ((a & !0xfff) << 32) | (i & 0xff) | ((i & !0xff) << 12)
}

fn c(name: &OsStr) -> io::Result<CString> {
    CString::new(name.as_bytes()).map_err(|_| io::Error::from_raw_os_error(22))
}

fn done(r: c_int) -> io::Result<()> {
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// A folder held open, or the one the program stands in.
#[derive(Debug)]
pub struct Dir(Option<OwnedFd>);

impl AsRawFd for Dir {
    fn as_raw_fd(&self) -> RawFd {
        self.0.as_ref().map_or(AT_FDCWD, |f| f.as_raw_fd())
    }
}

impl Dir {
    /// The folder the program stands in: names (whole paths too) are looked up as the program's own.
    pub const HERE: Dir = Dir(None);

    /// The folder `name` in this one. Without `follow`, a link in its place is refused (ELOOP or ENOTDIR).
    pub fn open_dir(&self, name: &OsStr, follow: bool) -> io::Result<Dir> {
        let f = self.open(name, O_RDONLY | O_DIRECTORY | O_NONBLOCK | if follow { 0 } else { O_NOFOLLOW }, 0)?;
        Ok(Dir(Some(f.into())))
    }

    /// The folder `name` held only to look names up in it: it need not be one that may be read.
    pub fn hold(&self, name: &OsStr) -> io::Result<Dir> {
        Ok(Dir(Some(self.open(name, O_PATH | O_DIRECTORY, 0)?.into())))
    }

    /// A file opened with open(2)'s flags; closed when the program becomes another (O_CLOEXEC).
    pub fn open(&self, name: &OsStr, flags: c_int, mode: u32) -> io::Result<File> {
        let n = c(name)?;
        loop {
            // SAFETY: a NUL-ended name living through the call; the descriptor answered is new and ours alone
            let fd = unsafe { openat(self.as_raw_fd(), n.as_ptr(), flags | O_CLOEXEC, mode) };
            if fd >= 0 {
                // SAFETY: as above
                return Ok(unsafe { File::from_raw_fd(fd) });
            }
            let e = io::Error::last_os_error();
            if e.kind() != io::ErrorKind::Interrupted {
                return Err(e);
            }
        }
    }

    pub fn stat(&self, name: &OsStr, follow: bool) -> io::Result<Stat> {
        let n = c(name)?;
        let mut s = RawStat::default();
        // SAFETY: a NUL-ended name and a whole `struct stat` of this processor's kind, both living through the call
        done(unsafe { fstatat(self.as_raw_fd(), n.as_ptr(), &mut s, if follow { 0 } else { AT_NOFOLLOW }) })?;
        #[allow(clippy::unnecessary_cast)]
        Ok(Stat {
            dev: s.dev,
            ino: s.ino,
            nlink: s.nlink as u64,
            mode: s.mode,
            uid: s.uid,
            gid: s.gid,
            rdev: s.rdev,
            size: s.size.max(0) as u64,
            blksize: s.blksize.max(0) as u64,
            blocks: s.blocks.max(0) as u64,
            atime: s.atime,
            mtime: s.mtime,
            ctime: s.ctime,
        })
    }

    /// The name taken away: a file's (a link's own, never what it leads to), or an empty folder's.
    pub fn remove(&self, name: &OsStr, dir: bool) -> io::Result<()> {
        let n = c(name)?;
        // SAFETY: a NUL-ended name relative to an open folder
        done(unsafe { unlinkat(self.as_raw_fd(), n.as_ptr(), if dir { AT_REMOVEDIR } else { 0 }) })
    }

    /// A new folder with `mode`, less the umask.
    pub fn mkdir(&self, name: &OsStr, mode: u32) -> io::Result<()> {
        let n = c(name)?;
        // SAFETY: as above
        done(unsafe { mkdirat(self.as_raw_fd(), n.as_ptr(), mode) })
    }

    pub fn symlink(&self, target: &OsStr, name: &OsStr) -> io::Result<()> {
        let (t, n) = (c(target)?, c(name)?);
        // SAFETY: two NUL-ended names
        done(unsafe { symlinkat(t.as_ptr(), self.as_raw_fd(), n.as_ptr()) })
    }

    /// A second name, `name` in this folder, for `from` in `from_dir` (for what a link there leads to, with `follow`).
    pub fn link(&self, from_dir: &Dir, from: &OsStr, name: &OsStr, follow: bool) -> io::Result<()> {
        let (f, n) = (c(from)?, c(name)?);
        // SAFETY: two folders and two NUL-ended names
        done(unsafe { linkat(from_dir.as_raw_fd(), f.as_ptr(), self.as_raw_fd(), n.as_ptr(), if follow { AT_FOLLOW } else { 0 }) })
    }

    pub fn rename(&self, from: &OsStr, to_dir: &Dir, to: &OsStr) -> io::Result<()> {
        let (f, t) = (c(from)?, c(to)?);
        // SAFETY: two folders and two NUL-ended names
        done(unsafe { renameat(self.as_raw_fd(), f.as_ptr(), to_dir.as_raw_fd(), t.as_ptr()) })
    }

    /// As `rename`, refused with EEXIST when `to` is there (renameat2(2), RENAME_NOREPLACE): no moment between a look and the
    /// rename. A file system or a kernel without it says EINVAL or ENOSYS.
    pub fn rename_new(&self, from: &OsStr, to_dir: &Dir, to: &OsStr) -> io::Result<()> {
        let (f, t) = (c(from)?, c(to)?);
        // SAFETY: as above; 1 is RENAME_NOREPLACE
        let r = unsafe { syscall(SYS_RENAMEAT2, self.as_raw_fd() as c_long, f.as_ptr(), to_dir.as_raw_fd() as c_long, t.as_ptr(), 1 as c_long) };
        done(if r == 0 { 0 } else { -1 })
    }

    /// A pipe with a name, a socket's name or a device (its number `dev`): the kind is in `mode`.
    pub fn mknod(&self, name: &OsStr, mode: u32, dev: u64) -> io::Result<()> {
        let n = c(name)?;
        // SAFETY: a NUL-ended name
        done(unsafe { mknodat(self.as_raw_fd(), n.as_ptr(), mode, dev) })
    }

    /// Another owner, group or both; None leaves it.
    pub fn chown(&self, name: &OsStr, uid: Option<u32>, gid: Option<u32>, follow: bool) -> io::Result<()> {
        let n = c(name)?;
        // SAFETY: a NUL-ended name; -1 is "leave it" (chown(2))
        done(unsafe { fchownat(self.as_raw_fd(), n.as_ptr(), uid.unwrap_or(u32::MAX), gid.unwrap_or(u32::MAX), if follow { 0 } else { AT_NOFOLLOW }) })
    }

    /// The rights of `name` itself, never of what a link put in its place leads to: fchmodat2(2) (Linux 6.6), or on an older
    /// kernel through a descriptor that only says where the file is.
    pub fn chmod(&self, name: &OsStr, mode: u32) -> io::Result<()> {
        let n = c(name)?;
        // SAFETY: a NUL-ended name
        let r = unsafe { syscall(SYS_FCHMODAT2, self.as_raw_fd() as c_long, n.as_ptr(), mode as c_long, AT_NOFOLLOW as c_long) };
        if r == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(38) {
            return Err(e);
        }
        let f = self.open(name, O_PATH | O_NOFOLLOW, 0)?;
        if f.metadata()?.file_type().is_symlink() {
            return Err(io::Error::from_raw_os_error(95));
        }
        let p = CString::new(format!("/proc/self/fd/{}", f.as_raw_fd())).map_err(|_| io::Error::from_raw_os_error(22))?;
        // SAFETY: a NUL-ended path of our own descriptor
        done(unsafe { chmod(p.as_ptr(), mode) })
    }

    pub fn set_times(&self, name: &OsStr, access: Time, change: Time, follow: bool) -> io::Result<()> {
        let n = c(name)?;
        // SAFETY: a NUL-ended name and two times living through the call
        done(unsafe { utimensat(self.as_raw_fd(), n.as_ptr(), &[access, change], if follow { 0 } else { AT_NOFOLLOW }) })
    }

    /// What a link says, byte for byte.
    pub fn read_link(&self, name: &OsStr) -> io::Result<OsString> {
        let n = c(name)?;
        let mut b = vec![0u8; 512];
        loop {
            // SAFETY: a NUL-ended name and a buffer of the length given
            let r = unsafe { readlinkat(self.as_raw_fd(), n.as_ptr(), b.as_mut_ptr().cast(), b.len()) };
            if r < 0 {
                return Err(io::Error::last_os_error());
            }
            if (r as usize) < b.len() {
                b.truncate(r as usize);
                return Ok(OsString::from_vec(b));
            }
            b.resize(b.len() * 4, 0);
        }
    }

    /// May the person running this do it (4 read, 2 write, 1 run; added together)? Asked as the effective person.
    pub fn may(&self, name: &OsStr, mode: i32) -> bool {
        let Ok(n) = c(name) else { return false };
        // SAFETY: a NUL-ended name; 0x200 is AT_EACCESS
        unsafe { faccessat(self.as_raw_fd(), n.as_ptr(), mode, 0x200) == 0 }
    }

    /// What is in the folder, piece by piece as the kernel gives it (`.` and `..` left out): never the whole list at once.
    pub fn read(&self, more: &mut Vec<Entry>) -> io::Result<bool> {
        let mut b = [0u8; 32 * 1024];
        // SAFETY: a buffer of the length given
        let n = unsafe { syscall(SYS_GETDENTS64, self.as_raw_fd() as c_long, b.as_mut_ptr(), b.len() as c_long) };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        entries(&b[..n as usize], more);
        Ok(n > 0)
    }

    /// Read again from its beginning.
    pub fn rewind(&self) -> io::Result<()> {
        // SAFETY: an open folder
        if unsafe { lseek(self.as_raw_fd(), 0, 0) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Its names on the disk for good (fsync(2)).
    pub fn sync(&self) -> io::Result<()> {
        self.open(OsStr::new("."), O_RDONLY | O_DIRECTORY, 0)?.sync_all()
    }
}

/// A name in a folder, its number, and its kind when the file system tells it (DT_*; 0 when it does not).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: OsString,
    pub ino: u64,
    pub kind: u8,
}

/// The entries in a getdents64(2) answer: ino, offset, length, kind, the name ended by a NUL.
fn entries(b: &[u8], out: &mut Vec<Entry>) {
    let mut at = 0;
    while let Some(head) = b.get(at..at + 19) {
        let len = u16::from_ne_bytes([head[16], head[17]]) as usize;
        if len < 20 || at + len > b.len() {
            return;
        }
        let name = &b[at + 19..at + len];
        let name = &name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())];
        if name != b"." && name != b".." && !name.is_empty() {
            let mut ino = [0; 8];
            ino.copy_from_slice(&head[..8]);
            out.push(Entry { name: OsStr::from_bytes(name).to_os_string(), ino: u64::from_ne_bytes(ino), kind: head[18] });
        }
        at += len;
    }
}

/// The rights a new file is not given: read by setting it and putting it back (umask(2) has no other way). For programs
/// of one thread.
pub fn current_umask() -> u32 {
    // SAFETY: two calls that cannot fail
    unsafe {
        let m = umask(0o077);
        umask(m);
        m
    }
}

pub fn set_umask(mask: u32) -> u32 {
    // SAFETY: a call that cannot fail
    unsafe { umask(mask & 0o777) }
}

/// An open file's rights, set-user-id among them (File::set_permissions does the same; this one takes a folder too).
pub fn set_rights(f: &impl AsRawFd, mode: u32) -> io::Result<()> {
    // SAFETY: an open descriptor
    done(unsafe { fchmod(f.as_raw_fd(), mode) })
}

/// Where the next data or the next hole of a file is, from `at` on; None past the last (ENXIO), an error where the file
/// system does not tell (EINVAL). The place read from next is moved: the caller seeks again.
pub fn next_data(f: &File, at: u64) -> io::Result<Option<u64>> {
    next(f, at, 3)
}
pub fn next_hole(f: &File, at: u64) -> io::Result<Option<u64>> {
    next(f, at, 4)
}
fn next(f: &File, at: u64, whence: c_int) -> io::Result<Option<u64>> {
    // SAFETY: an open descriptor
    let r = unsafe { lseek(f.as_raw_fd(), at as i64, whence) };
    if r >= 0 {
        return Ok(Some(r as u64));
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() == Some(6) {
        return Ok(None);
    }
    Err(e)
}

/// What is kept beside a file (ACLs, attributes: xattr(7)), each with its value; none where the file system has none.
pub fn attributes(f: &File) -> io::Result<Vec<(OsString, Vec<u8>)>> {
    let mut list = vec![0u8; 4096];
    let n = loop {
        // SAFETY: a buffer of the length given
        let r = unsafe { flistxattr(f.as_raw_fd(), list.as_mut_ptr().cast(), list.len()) };
        if r >= 0 {
            break r as usize;
        }
        let e = io::Error::last_os_error();
        match e.raw_os_error() {
            Some(34) if list.len() < 1 << 20 => list.resize(list.len() * 4, 0),
            Some(95 | 38) => return Ok(Vec::new()),
            _ => return Err(e),
        }
    };
    let mut out = Vec::new();
    for name in list[..n].split(|&b| b == 0).filter(|n| !n.is_empty()) {
        let cn = CString::new(name).map_err(|_| io::Error::from_raw_os_error(22))?;
        let mut v = vec![0u8; 1024];
        loop {
            // SAFETY: a NUL-ended name and a buffer of the length given
            let r = unsafe { fgetxattr(f.as_raw_fd(), cn.as_ptr(), v.as_mut_ptr().cast(), v.len()) };
            if r >= 0 {
                v.truncate(r as usize);
                out.push((OsStr::from_bytes(name).to_os_string(), v));
                break;
            }
            let e = io::Error::last_os_error();
            match e.raw_os_error() {
                Some(34) if v.len() < 1 << 17 => v.resize(v.len() * 8, 0),
                Some(61) => break, // gone between the two calls
                _ => return Err(e),
            }
        }
    }
    Ok(out)
}

pub fn set_attribute(f: &File, name: &OsStr, value: &[u8]) -> io::Result<()> {
    let n = c(name)?;
    // SAFETY: a NUL-ended name and a value of the length given
    done(unsafe { fsetxattr(f.as_raw_fd(), n.as_ptr(), value.as_ptr().cast(), value.len(), 0) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    fn os(s: &str) -> &OsStr {
        OsStr::new(s)
    }

    #[test]
    fn a_folder_by_its_descriptor() {
        let root = std::env::temp_dir().join(format!("phai-at-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir(&root).unwrap();
        let d = Dir::HERE.open_dir(root.as_os_str(), false).unwrap();
        d.mkdir(os("sub"), 0o700).unwrap();
        std::fs::write(root.join("f"), b"hello").unwrap();
        d.symlink(os("sub"), os("to-sub")).unwrap();
        d.link(&d, os("f"), os("g"), false).unwrap();
        d.mknod(os("pipe"), S_IFIFO | 0o600, 0).unwrap();
        let s = d.stat(os("f"), false).unwrap();
        let m = std::fs::metadata(root.join("f")).unwrap();
        assert_eq!((s.dev, s.ino, s.nlink, s.mode, s.uid, s.gid, s.size), (m.dev(), m.ino(), 2, m.mode(), m.uid(), m.gid(), 5));
        assert_eq!((s.mtime.sec, s.mtime.nsec, s.blocks), (m.mtime(), m.mtime_nsec(), m.blocks()));
        assert!(d.stat(os("to-sub"), false).unwrap().is_link() && d.stat(os("to-sub"), true).unwrap().is_dir());
        assert!(d.open_dir(os("to-sub"), false).is_err() && d.open_dir(os("to-sub"), true).is_ok());
        assert_eq!(d.read_link(os("to-sub")).unwrap(), os("sub"));
        assert_eq!(d.rename_new(os("f"), &d, os("g")).unwrap_err().raw_os_error(), Some(17));
        let mut names = Vec::new();
        while d.read(&mut names).unwrap() {}
        let mut names: Vec<_> = names.into_iter().map(|e| e.name).collect();
        names.sort();
        assert_eq!(names, ["f", "g", "pipe", "sub", "to-sub"]);
        d.chmod(os("sub"), 0o711).unwrap();
        assert_eq!(d.stat(os("sub"), false).unwrap().rights(), 0o711);
        assert!(d.chmod(os("to-sub"), 0o700).is_err(), "a link's own rights cannot be changed, nor what it leads to");
        d.set_times(os("f"), Time::KEEP, Time { sec: -5, nsec: 7 }, false).unwrap();
        assert_eq!(d.stat(os("g"), false).unwrap().mtime, Time { sec: -5, nsec: 7 });
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_devices_two_numbers() {
        for (a, i) in [(1, 3), (8, 17), (259, 0), (4095, 1048575), (5000, 300)] {
            let d = makedev(a, i);
            assert_eq!((major(d), minor(d)), (a, i));
        }
        assert_eq!(makedev(1, 3), 0x103);
    }

    #[test]
    fn a_cut_answer_ends_the_list() {
        let mut out = Vec::new();
        entries(&[1; 18], &mut out);
        entries(&[0; 64], &mut out);
        assert!(out.is_empty());
    }
}
