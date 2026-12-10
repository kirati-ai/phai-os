//! The Server's shared folders over phai-link (docs/link.md, "โฟลเดอร์ที่แชร์ผ่าน phai-link"):
//! a Desktop's `{"do":"files","token"}` turns its link into a file session for one person.
//!
//! - The link's thread becomes that person for the file system (setgroups, setfsgid, setfsuid:
//!   the raw system calls, which change only this thread; libc's wrappers would change every
//!   thread of phaid). So the kernel checks each request against the POSIX ACLs the directory
//!   wrote, and a file made is the person's. The thread is the link's own and ends with it; it
//!   does nothing as root after this.
//! - Every path is opened with openat2 from the share's folder, RESOLVE_BENEATH and
//!   RESOLVE_NO_SYMLINKS: the kernel refuses a way out of the share, by `..` or by a link.
//! - Before each request: is the account still active? Turned off, the session ends at once.
//! - A folder's listing is read and sorted once; its pages come from that copy.

#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

use phai_json::Value;
use phai_link::files::{self, Attr, Op, Reply, EACCES, EINVAL, EIO, ENOENT, EXDEV};
use std::fs::File;
use std::path::PathBuf;

/// One person's file session.
pub struct Session {
    pub login: String,
    pub uid: u32,
    pub gids: Vec<u32>,
    /// (name, shown name, folder)
    pub shares: Vec<(String, String, PathBuf)>,
    listing: Option<(String, Vec<(String, Attr)>)>,
}

/// The token's person and their shares, or the answer that refuses.
pub fn open(token: &str, machine: &str) -> Result<Session, Value> {
    let (place, now) = (crate::dir::place(), crate::link::now());
    let no = |why: &str| Value::object([("ok", Value::from(false)), ("why", Value::from(why))]);
    let login = crate::dir::token_owner(&place, token, machine, now).ok_or_else(|| no("token"))?;
    let (uid, gids, shares) = crate::dir::for_files(&place, &login, now).ok_or_else(|| no("off"))?;
    Ok(Session { login, uid, gids, shares, listing: None })
}

impl Session {
    /// The answer that opens the session: the shares.
    pub fn welcome(&self) -> Value {
        let list = self.shares.iter().map(|(n, d, _)| Value::object([("name", Value::from(n.as_str())), ("display", Value::from(d.as_str()))])).collect();
        Value::object([("ok", Value::from(true)), ("login", Value::from(self.login.as_str())), ("shares", Value::Array(list))])
    }

    /// The share's folder and the path in it ("." for the share itself).
    fn resolve(&self, path: &str) -> Result<(PathBuf, String), i32> {
        let p = files::parts(path).ok_or(EINVAL)?;
        let dir = self.shares.iter().find(|s| s.0 == p[0]).map(|s| s.2.clone()).ok_or(ENOENT)?;
        let rest = if p.len() == 1 { ".".to_string() } else { p[1..].join("/") };
        Ok((dir, rest))
    }
}

fn errno(e: std::io::Error) -> i32 {
    e.raw_os_error().unwrap_or(EIO)
}

#[cfg(unix)]
mod sys {
    use std::ffi::CString;
    use std::fs::File;
    use std::os::raw::{c_char, c_int, c_long};
    use std::os::unix::io::{AsRawFd, FromRawFd};
    use std::path::Path;

    extern "C" {
        fn syscall(n: c_long, ...) -> c_long;
        fn unlinkat(dirfd: c_int, path: *const c_char, flags: c_int) -> c_int;
        fn mkdirat(dirfd: c_int, path: *const c_char, mode: u32) -> c_int;
        fn renameat(olddir: c_int, old: *const c_char, newdir: c_int, new: *const c_char) -> c_int;
        fn __errno_location() -> *mut c_int;
    }

    const SYS_OPENAT2: c_long = 437;
    #[cfg(target_arch = "x86_64")]
    const SYS: (c_long, c_long, c_long) = (116, 123, 122); // setgroups, setfsgid, setfsuid
    #[cfg(target_arch = "aarch64")]
    const SYS: (c_long, c_long, c_long) = (159, 152, 151);

    pub const O_RDONLY: u64 = 0;
    pub const O_WRONLY: u64 = 1;
    pub const O_CREAT: u64 = 0o100;
    pub const O_EXCL: u64 = 0o200;
    pub const O_DIRECTORY: u64 = 0o200000;
    pub const O_CLOEXEC: u64 = 0o2000000;
    pub const O_PATH: u64 = 0o10000000;
    const AT_FDCWD: c_int = -100;
    const AT_REMOVEDIR: c_int = 0x200;
    const RESOLVE_NO_MAGICLINKS: u64 = 0x02;
    const RESOLVE_NO_SYMLINKS: u64 = 0x04;
    const RESOLVE_BENEATH: u64 = 0x08;

    fn err() -> i32 {
        // SAFETY: errno is this thread's own int.
        unsafe { *__errno_location() }
    }

    /// This thread becomes `uid` with `gids` for the file system (the first gid its own).
    pub fn become_person(uid: u32, gids: &[u32]) -> Result<(), i32> {
        let g: Vec<u32> = gids.to_vec();
        // SAFETY: setgroups reads `g.len()` gids from `g`, which lives through the call; the
        // others take plain numbers. Each changes only the calling thread (the kernel's own calls).
        unsafe {
            if syscall(SYS.0, g.len() as c_long, g.as_ptr()) != 0 {
                return Err(err());
            }
            let gid = gids.first().copied().unwrap_or(65534);
            syscall(SYS.1, gid as c_long);
            syscall(SYS.2, uid as c_long);
            // setfsgid and setfsuid answer the old value; asking again (-1) answers the one in
            // force: the group is checked as the person is (the audit of 2026-12-10, HIGH-04)
            if syscall(SYS.2, -1 as c_long) as u32 != uid || syscall(SYS.1, -1 as c_long) as u32 != gid {
                return Err(super::EACCES);
            }
        }
        Ok(())
    }

    /// `rel` under the folder `root`, never out of it.
    pub fn open_beneath(root: &Path, rel: &str, flags: u64, mode: u64) -> Result<File, i32> {
        let r = CString::new(root.as_os_str().as_encoded_bytes()).map_err(|_| super::EINVAL)?;
        let p = CString::new(rel).map_err(|_| super::EINVAL)?;
        #[repr(C)]
        struct How {
            flags: u64,
            mode: u64,
            resolve: u64,
        }
        // the share's own folder: its path is the directory's, not the person's
        let how_root = How { flags: O_PATH | O_DIRECTORY | O_CLOEXEC, mode: 0, resolve: 0 };
        let how = How { flags: flags | O_CLOEXEC, mode, resolve: RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS };
        // SAFETY: the paths are NUL-terminated and live through the calls; `How` is
        // struct open_how (linux/openat2.h), its size passed with it.
        unsafe {
            let rfd = syscall(SYS_OPENAT2, AT_FDCWD as c_long, r.as_ptr(), &how_root as *const How, std::mem::size_of::<How>());
            if rfd < 0 {
                return Err(err());
            }
            let root = File::from_raw_fd(rfd as c_int);
            let fd = syscall(SYS_OPENAT2, root.as_raw_fd() as c_long, p.as_ptr(), &how as *const How, std::mem::size_of::<How>());
            if fd < 0 {
                return Err(err());
            }
            Ok(File::from_raw_fd(fd as c_int))
        }
    }

    fn name(n: &str) -> Result<CString, i32> {
        CString::new(n).map_err(|_| super::EINVAL)
    }

    pub fn unlink(parent: &File, n: &str, dir: bool) -> Result<(), i32> {
        let c = name(n)?;
        // SAFETY: a NUL-terminated name relative to an open folder.
        (unsafe { unlinkat(parent.as_raw_fd(), c.as_ptr(), if dir { AT_REMOVEDIR } else { 0 }) } == 0).then_some(()).ok_or_else(err)
    }

    pub fn mkdir(parent: &File, n: &str, mode: u32) -> Result<(), i32> {
        let c = name(n)?;
        // SAFETY: as above.
        (unsafe { mkdirat(parent.as_raw_fd(), c.as_ptr(), mode) } == 0).then_some(()).ok_or_else(err)
    }

    pub fn rename(from: &File, a: &str, to: &File, b: &str) -> Result<(), i32> {
        let (a, b) = (name(a)?, name(b)?);
        // SAFETY: as above, two folders and two names.
        (unsafe { renameat(from.as_raw_fd(), a.as_ptr(), to.as_raw_fd(), b.as_ptr()) } == 0).then_some(()).ok_or_else(err)
    }
}

#[cfg(unix)]
fn attr_of(m: &std::fs::Metadata) -> Attr {
    use std::os::unix::fs::MetadataExt;
    Attr { dir: m.is_dir(), size: if m.is_dir() { 0 } else { m.len() }, mtime: m.mtime(), mode: (m.mode() & 0o7777) as u16 }
}

#[cfg(unix)]
impl Session {
    /// This thread becomes the person: call once, on the link's own thread.
    pub fn become_person(&self) -> Result<(), i32> {
        sys::become_person(self.uid, &self.gids)
    }

    fn open(&self, path: &str, flags: u64, mode: u64) -> Result<File, i32> {
        let (dir, rel) = self.resolve(path)?;
        sys::open_beneath(&dir, &rel, flags, mode)
    }

    /// The folder holding `path` and its last name (not the share itself).
    fn parent(&self, path: &str) -> Result<(File, String), i32> {
        let p = files::parts(path).ok_or(EINVAL)?;
        if p.len() < 2 {
            return Err(EACCES);
        }
        let (up, last) = path.rsplit_once('/').ok_or(EINVAL)?;
        Ok((self.open(up, sys::O_PATH | sys::O_DIRECTORY, 0)?, last.to_string()))
    }

    /// One request, as the person.
    pub fn answer(&mut self, op: &Op) -> Reply {
        match self.run(op) {
            Ok(r) => r,
            Err(e) => Reply::Err(e),
        }
    }

    fn run(&mut self, op: &Op) -> Result<Reply, i32> {
        use std::os::unix::fs::FileExt;
        use std::os::unix::io::AsRawFd;
        Ok(match op {
            Op::Stat { path } => Reply::Attr(attr_of(&self.open(path, sys::O_PATH, 0)?.metadata().map_err(errno)?)),
            Op::List { path, from } => {
                if *from == 0 || self.listing.as_ref().is_none_or(|l| l.0 != *path) {
                    let f = self.open(path, sys::O_RDONLY | sys::O_DIRECTORY, 0)?;
                    let mut all: Vec<(String, Attr)> = Vec::new();
                    for e in std::fs::read_dir(format!("/proc/self/fd/{}", f.as_raw_fd())).map_err(errno)? {
                        let e = e.map_err(errno)?;
                        let Ok(n) = e.file_name().into_string() else { continue };
                        if let Ok(m) = e.metadata() {
                            all.push((n, attr_of(&m)));
                        }
                    }
                    all.sort_by(|a, b| a.0.cmp(&b.0));
                    self.listing = Some((path.clone(), all));
                }
                let all = &self.listing.as_ref().unwrap().1;
                let (entries, more) = files::page(all, *from as usize);
                Reply::List { entries, more }
            }
            Op::Read { path, at, len } => {
                let f = self.open(path, sys::O_RDONLY, 0)?;
                let mut buf = vec![0u8; (*len as usize).min(files::MAX_DATA)];
                let mut got = 0;
                while got < buf.len() {
                    match f.read_at(&mut buf[got..], at + got as u64).map_err(errno)? {
                        0 => break,
                        n => got += n,
                    }
                }
                buf.truncate(got);
                Reply::Data(buf)
            }
            Op::Write { path, at, data } => {
                let f = self.open(path, sys::O_WRONLY, 0)?;
                f.write_all_at(data, *at).map_err(errno)?;
                self.listing = None;
                Reply::Wrote(data.len() as u32)
            }
            Op::Create { path, mode } => {
                self.parent(path)?;
                self.open(path, sys::O_WRONLY | sys::O_CREAT | sys::O_EXCL, (*mode & 0o777) as u64)?;
                self.listing = None;
                Reply::Done
            }
            Op::Mkdir { path, mode } => {
                let (p, n) = self.parent(path)?;
                sys::mkdir(&p, &n, (*mode & 0o777) as u32)?;
                self.listing = None;
                Reply::Done
            }
            Op::Unlink { path } | Op::Rmdir { path } => {
                let (p, n) = self.parent(path)?;
                sys::unlink(&p, &n, matches!(op, Op::Rmdir { .. }))?;
                self.listing = None;
                Reply::Done
            }
            Op::Rename { from, to } => {
                let (a, b) = (files::parts(from).ok_or(EINVAL)?, files::parts(to).ok_or(EINVAL)?);
                if a[0] != b[0] {
                    return Err(EXDEV);
                }
                let ((pa, na), (pb, nb)) = (self.parent(from)?, self.parent(to)?);
                sys::rename(&pa, &na, &pb, &nb)?;
                self.listing = None;
                Reply::Done
            }
            Op::Truncate { path, size } => {
                self.open(path, sys::O_WRONLY, 0)?.set_len(*size).map_err(errno)?;
                self.listing = None;
                Reply::Done
            }
            Op::Touch { path, mtime } => {
                let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs((*mtime).max(0) as u64);
                self.open(path, sys::O_RDONLY, 0)?.set_modified(t).map_err(errno)?;
                Reply::Done
            }
        })
    }
}

/// The session on `link`, request by request, until it closes or the account is turned off.
#[cfg(unix)]
pub fn serve<S: std::io::Read + std::io::Write>(link: &mut phai_link::office::Link<S>, mut s: Session, machine: &str) {
    if let Err(e) = s.become_person() {
        eprintln!("phaid: files for {}: could not become them ({e})", s.login);
        return;
    }
    eprintln!("phaid: files: {} at {machine}, {} share(s)", s.login, s.shares.len());
    let place = crate::dir::place();
    while let Ok(m) = link.recv() {
        if !crate::dir::still_active(&place, &s.login, crate::link::now()) {
            let _ = link.send(&Reply::Err(EACCES).encode());
            eprintln!("phaid: files: {} is turned off; their session at {machine} ends", s.login);
            return;
        }
        let r = match Op::decode(&m) {
            Some(op) => s.answer(&op),
            None => Reply::Err(EINVAL),
        };
        if link.send(&r.encode()).is_err() {
            return;
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// As root on Linux (Alpine): a share and a person who may read only part of it.
    #[test]
    fn a_person_in_a_share_as_the_kernel_lets_them() {
        if std::fs::metadata("/proc/self").map(|m| std::os::unix::fs::MetadataExt::uid(&m)).unwrap_or(1) != 0 {
            eprintln!("skipped: needs root on Linux");
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!("phaid-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let docs = root.join("Docs");
        std::fs::create_dir_all(docs.join("งาน")).unwrap();
        std::fs::create_dir_all(docs.join("ลับ")).unwrap();
        std::fs::write(docs.join("งาน/a.txt"), "สวัสดี").unwrap();
        std::fs::write(docs.join("ลับ/b.txt"), "x").unwrap();
        std::os::unix::fs::symlink("/etc", docs.join("ทางออก")).unwrap();
        // the share: group 20500 may read and write; ลับ is root's alone
        for d in [&root, &docs, &docs.join("งาน")] {
            std::os::unix::fs::chown(d, Some(0), Some(20500)).unwrap();
        }
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&docs, std::fs::Permissions::from_mode(0o770)).unwrap();
        std::fs::set_permissions(docs.join("งาน"), std::fs::Permissions::from_mode(0o770)).unwrap();
        std::fs::set_permissions(docs.join("ลับ"), std::fs::Permissions::from_mode(0o700)).unwrap();

        let shares = vec![("Docs".to_string(), "เอกสาร".to_string(), docs.clone())];
        let person = Session { login: "somchai".into(), uid: 20050, gids: vec![19999, 20500], shares: shares.clone(), listing: None };
        let stranger = Session { login: "mana".into(), uid: 20051, gids: vec![19999], shares, listing: None };
        let run = |mut s: Session, ops: Vec<Op>| std::thread::spawn(move || {
            s.become_person().unwrap();
            ops.iter().map(|o| s.answer(o)).collect::<Vec<Reply>>()
        }).join().unwrap();

        let r = run(person, vec![
            Op::List { path: "Docs".into(), from: 0 },
            Op::Read { path: "Docs/งาน/a.txt".into(), at: 0, len: 100 },
            Op::Read { path: "Docs/ลับ/b.txt".into(), at: 0, len: 100 },
            Op::Stat { path: "Docs/ทางออก/passwd".into() },
            Op::Read { path: "Docs/../../etc/passwd".into(), at: 0, len: 100 },
            Op::Create { path: "Docs/งาน/ใหม่.txt".into(), mode: 0o644 },
            Op::Write { path: "Docs/งาน/ใหม่.txt".into(), at: 0, data: "ไผ่".as_bytes().to_vec() },
            Op::Mkdir { path: "Docs/งาน/โฟลเดอร์".into(), mode: 0o755 },
            Op::Rename { from: "Docs/งาน/ใหม่.txt".into(), to: "Docs/งาน/โฟลเดอร์/ย้าย.txt".into() },
            Op::Stat { path: "Docs/งาน/โฟลเดอร์/ย้าย.txt".into() },
            Op::Rename { from: "Docs/งาน/a.txt".into(), to: "Other/a.txt".into() },
            Op::Unlink { path: "Docs".into() },
            Op::Stat { path: "Nope/a".into() },
        ]);
        let names: Vec<String> = match &r[0] {
            Reply::List { entries, .. } => entries.iter().map(|e| e.0.clone()).collect(),
            other => panic!("{other:?}"),
        };
        assert_eq!(names, ["งาน", "ทางออก", "ลับ"]);
        assert_eq!(r[1], Reply::Data("สวัสดี".as_bytes().to_vec()));
        assert_eq!(r[2], Reply::Err(EACCES), "ลับ is root's: the kernel says no");
        assert_eq!(r[3], Reply::Err(40), "a link out of the share: ELOOP");
        assert_eq!(r[4], Reply::Err(EINVAL), "..");
        assert_eq!(r[5], Reply::Done);
        assert_eq!(r[6], Reply::Wrote(9));
        assert_eq!(r[7], Reply::Done);
        assert_eq!(r[8], Reply::Done);
        assert!(matches!(r[9], Reply::Attr(Attr { size: 9, dir: false, .. })), "{:?}", r[9]);
        assert_eq!(r[10], Reply::Err(EXDEV));
        assert_eq!(r[11], Reply::Err(EACCES), "the share itself stays");
        assert_eq!(r[12], Reply::Err(ENOENT));
        // what the person made is theirs
        use std::os::unix::fs::MetadataExt;
        assert_eq!(std::fs::metadata(docs.join("งาน/โฟลเดอร์/ย้าย.txt")).unwrap().uid(), 20050);

        // someone without the group: nothing
        let r = run(stranger, vec![Op::List { path: "Docs".into(), from: 0 }, Op::Read { path: "Docs/งาน/a.txt".into(), at: 0, len: 10 }]);
        assert_eq!(r, [Reply::Err(EACCES), Reply::Err(EACCES)]);
        // and this thread is still root
        assert!(std::fs::read_dir(docs.join("ลับ")).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }
}
