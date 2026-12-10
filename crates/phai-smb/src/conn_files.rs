//! A signed-in session's shares and files (docs/smb.md ส3; MS-SMB2 3.3.5.7-3.3.5.21): TREE_CONNECT
//! and DISCONNECT, CREATE, CLOSE, READ, WRITE, FLUSH, QUERY_DIRECTORY, QUERY_INFO, SET_INFO,
//! LOCK, IOCTL (VALIDATE_NEGOTIATE_INFO). A child of `conn`, so it keeps its trees and open files
//! in the connection. Every file operation runs as the person signed in ([`as_person`]), so the
//! kernel holds each folder's rights (the POSIX ACLs phaid writes) and what is made is theirs.

use super::{Connection, Session};
use crate::share::{self, class, Access, Info};
use crate::wire::{cmd, status, u16_at, u32_at, u64_at, HEADER};
use std::fs::File;
use std::path::PathBuf;

/// More status codes (MS-ERREF 2.3).
const INVALID_INFO_CLASS: u32 = 0xc000_0003;
const NO_SUCH_FILE: u32 = 0xc000_000f;
const UNEXPECTED_IO_ERROR: u32 = 0xc000_00e9;
const FS_DRIVER_REQUIRED: u32 = 0xc000_019c;
const FILE_LOCK_CONFLICT: u32 = 0xc000_0054;
const LOCK_NOT_GRANTED: u32 = 0xc000_0055;
const RANGE_NOT_LOCKED: u32 = 0xc000_007e;
const INVALID_LOCK_RANGE: u32 = 0xc000_01a1;
/// CHANGE_NOTIFY's own (MS-ERREF 2.3.1): the folder closed under a waiting request; more
/// changed than the answer could hold (the client reads the folder again).
const NOTIFY_CLEANUP: u32 = 0x0000_010b;
const NOTIFY_ENUM_DIR: u32 = 0x0000_010c;
/// CHANGE_NOTIFY requests waiting at once on one connection, and changes kept for one folder
/// before they are given up for NOTIFY_ENUM_DIR: nothing grows without end.
const MAX_PENDING: usize = 256;
const MAX_QUEUED: usize = 512;
/// Folders one connection watches at most (WATCH_TREE's subfolders included); past it, deeper
/// changes are not told, and the log says so.
const MAX_WATCHED: usize = 8192;

/// Trees one connection may hold, and open files: a client with thousands is broken or hostile.
const MAX_TREES: usize = 64;
const MAX_OPENS: usize = 4096;

/// What may be done in a share, as the access mask a client is told (MS-SMB2 2.2.13.1).
const READ_ACCESS: u32 = 0x0012_00a9;
const ALL_ACCESS: u32 = 0x001f_01ff;
/// The access bits that change something.
const WRITE_BITS: u32 = 0x2 | 0x4 | 0x10 | 0x40 | 0x100 | 0x1_0000 | 0x4_0000 | 0x8_0000 | 0x4000_0000 | 0x1000_0000;
const MAXIMUM_ALLOWED: u32 = 0x0200_0000;

/// The pipe share (IPC$): the share list comes through its `srvsvc` pipe (ส4, rpc.rs).
const IPC: usize = usize::MAX;

/// Pipes one connection may hold open.
const MAX_PIPES: usize = 16;

/// FSCTL_PIPE_TRANSCEIVE ([MS-FSCC] 2.3.49): a write and a read in one IOCTL.
const PIPE_TRANSCEIVE: u32 = 0x0011_c017;
const PIPE_EMPTY: u32 = 0xc000_00d9;
const PIPE_BROKEN: u32 = 0xc000_014b;

/// An open of the `srvsvc` pipe.
pub(super) struct PipeOpen {
    tree: u32,
    session: u64,
    pipe: crate::rpc::Pipe,
}

pub(super) struct Tree {
    share: usize,
    write: bool,
    session: u64,
}

pub(super) struct Open {
    tree: u32,
    session: u64,
    path: PathBuf,
    /// From the share's root, as `a\b`.
    name: String,
    dir: bool,
    file: Option<File>,
    access: u32,
    delete: bool,
    /// A folder's listing: the names that match, and how many were given.
    scan: Option<(Vec<String>, usize)>,
    /// A file's place in the byte-range locks (None: a folder); let go with the open.
    held: Option<crate::lock::Held>,
    /// A folder watched for CHANGE_NOTIFY: from its first request until it closes.
    notify: Option<Notify>,
}

/// A watched folder's filter and the changes not yet given to a request.
pub(super) struct Notify {
    filter: u32,
    /// WATCH_TREE: the subfolders too, each watched (inotify is one folder deep); `subs` are the
    /// ones this open asked for, let go with it.
    tree: bool,
    subs: Vec<PathBuf>,
    queue: Vec<(u32, String)>,
    overflow: bool,
}

/// A CHANGE_NOTIFY answered STATUS_PENDING (3.3.4.2): answered again, by its async id, when its
/// folder changes, it is cancelled, or the folder closes.
pub(super) struct Pending {
    fid: u64,
    session: u64,
    message_id: u64,
    async_id: u64,
    /// Asked sealed: answered sealed.
    sealed: bool,
    room: u32,
}

/// An io error as NTSTATUS.
fn ntstatus(e: &std::io::Error) -> u32 {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::NotFound => status::OBJECT_NAME_NOT_FOUND,
        K::PermissionDenied => status::ACCESS_DENIED,
        K::AlreadyExists => status::OBJECT_NAME_COLLISION,
        _ => match e.raw_os_error() {
            Some(39) => status::DIRECTORY_NOT_EMPTY,
            Some(28) => status::DISK_FULL,
            Some(21) => status::FILE_IS_A_DIRECTORY,
            Some(20) => status::NOT_A_DIRECTORY,
            Some(1) => status::ACCESS_DENIED,
            _ => UNEXPECTED_IO_ERROR,
        },
    }
}

/// The calling thread's file-system identity, as `person` (uid, gid, groups), by raw system
/// calls: the kernel keeps fsuid, fsgid and the groups for each thread, and one connection is
/// one thread, so nothing else changes. Root again with (0, 0, []).
#[cfg(target_os = "linux")]
pub fn as_person(uid: u32, gid: u32, groups: &[u32]) -> bool {
    extern "C" {
        fn syscall(n: std::os::raw::c_long, ...) -> std::os::raw::c_long;
    }
    #[cfg(target_arch = "x86_64")]
    const N: (i64, i64, i64) = (116, 123, 122); // setgroups, setfsgid, setfsuid
    #[cfg(target_arch = "aarch64")]
    const N: (i64, i64, i64) = (159, 152, 151);
    // SAFETY: system calls on this thread's own credentials, with a live slice
    unsafe {
        let g = syscall(N.0 as _, groups.len().min(65536) as std::os::raw::c_long, groups.as_ptr());
        syscall(N.1 as _, gid as std::os::raw::c_long);
        syscall(N.2 as _, uid as std::os::raw::c_long);
        // setfsgid and setfsuid answer the old value whether or not they changed it (setfsuid(2)):
        // asked again with -1, never an id, they answer the one in force. Without this check a
        // thread that stayed fsuid 0 would go on as root (the audit of 2026-12-10, HIGH-04).
        let fsgid = syscall(N.1 as _, -1 as std::os::raw::c_long) as u32;
        let fsuid = syscall(N.2 as _, -1 as std::os::raw::c_long) as u32;
        g == 0 && fsgid == gid && fsuid == uid
    }
}

#[cfg(not(target_os = "linux"))]
pub fn as_person(_uid: u32, _gid: u32, _groups: &[u32]) -> bool {
    true
}

/// Not root, a thread cannot become another person: as_person says so, never true (HIGH-04).
/// As root it becomes the person and root again, each checked.
#[cfg(all(test, target_os = "linux"))]
#[test]
fn becoming_a_person_is_checked() {
    let root = std::fs::read_to_string("/proc/self/status").unwrap_or_default().lines().any(|l| l.starts_with("Uid:") && l.split_whitespace().nth(1) == Some("0"));
    let r = std::thread::spawn(move || {
        let became = as_person(4242, 4242, &[4242]);
        let back = as_person(0, 0, &[]);
        (became, back)
    })
    .join()
    .unwrap();
    if root {
        assert_eq!(r, (true, true));
    } else {
        assert!(!r.0, "an ordinary user's thread did not become 4242, and as_person says so");
    }
}

/// A Windows time (100 ns since 1601) as Unix seconds and nanoseconds; before 1970 is 1970.
fn unix_time(w: u64) -> (i64, i64) {
    ((w / 10_000_000).saturating_sub(11_644_473_600) as i64, (w % 10_000_000) as i64 * 100)
}

#[cfg(target_os = "linux")]
mod utimes {
    #[repr(C)]
    pub struct Timespec {
        pub sec: i64,
        pub nsec: i64,
    }
    pub const OMIT: i64 = (1 << 30) - 2;
    extern "C" {
        fn utimensat(dirfd: i32, path: *const std::os::raw::c_char, times: *const Timespec, flags: i32) -> i32;
    }
    /// utimensat(2) on a path, never following a link at its end.
    pub fn set(path: &std::path::Path, t: [Timespec; 2]) -> std::io::Result<()> {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| std::io::ErrorKind::InvalidInput)?;
        // SAFETY: a NUL-ended path and two timespecs that live through the call
        match unsafe { utimensat(-100, c.as_ptr(), t.as_ptr(), 0x100) } {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        }
    }
}

/// A file's or folder's last access and last write times (None: left as they are).
#[cfg(target_os = "linux")]
fn set_times(path: &std::path::Path, a: Option<u64>, w: Option<u64>) -> std::io::Result<()> {
    let ts = |t: Option<u64>| t.map_or(utimes::Timespec { sec: 0, nsec: utimes::OMIT }, |w| {
        let (sec, nsec) = unix_time(w);
        utimes::Timespec { sec, nsec }
    });
    utimes::set(path, [ts(a), ts(w)])
}

/// What `may` asks: to read, to write, and to go into (a folder).
const R_OK: i32 = 4;
const W_OK: i32 = 2;
const X_OK: i32 = 1;

/// Whether this thread's person may `mode` the file or folder at `path`, as the kernel says:
/// faccessat2(2) with AT_EACCESS checks as the thread's fsuid, fsgid and groups (the folders'
/// ACLs included). By raw system call: musl drops AT_EACCESS when the real and effective ids are
/// the same (root's), and plain access(2) asks as the real id, root.
#[cfg(target_os = "linux")]
fn may(path: &std::path::Path, mode: i32) -> bool {
    use std::os::unix::ffi::OsStrExt;
    extern "C" {
        fn syscall(n: std::os::raw::c_long, ...) -> std::os::raw::c_long;
    }
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
    // SAFETY: faccessat2 (439 on x86_64 and aarch64) with a NUL-ended path living through it
    unsafe { syscall(439, -100 as std::os::raw::c_long, c.as_ptr(), mode as std::os::raw::c_long, 0x200 as std::os::raw::c_long) == 0 }
}

/// Whether the person may delete `path`: write and go into the folder it is in.
fn may_delete(path: &std::path::Path) -> bool {
    path.parent().is_some_and(|d| may(d, W_OK | X_OK))
}

#[cfg(not(target_os = "linux"))]
fn set_times(path: &std::path::Path, a: Option<u64>, w: Option<u64>) -> std::io::Result<()> {
    let at = |w: u64| {
        let (s, n) = unix_time(w);
        std::time::UNIX_EPOCH + std::time::Duration::new(s as u64, n as u32)
    };
    let mut t = std::fs::FileTimes::new();
    if let Some(a) = a {
        t = t.set_accessed(at(a));
    }
    if let Some(w) = w {
        t = t.set_modified(at(w));
    }
    // a folder opens for its times only with backup semantics on Windows: left as it is there
    match std::fs::OpenOptions::new().write(true).open(path) {
        Ok(f) => f.set_times(t),
        Err(_) if path.is_dir() => Ok(()),
        Err(e) => Err(e),
    }
}

/// On Windows (tests only) the file system's own checks are all there is.
#[cfg(not(target_os = "linux"))]
fn may(_path: &std::path::Path, _mode: i32) -> bool {
    true
}

fn read_at(f: &File, buf: &mut [u8], off: u64) -> std::io::Result<usize> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        f.read_at(buf, off)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        f.seek_read(buf, off)
    }
}

fn write_at(f: &File, mut buf: &[u8], mut off: u64) -> std::io::Result<()> {
    while !buf.is_empty() {
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::write_at(f, buf, off)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_write(f, buf, off)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        buf = &buf[n..];
        off += n as u64;
    }
    Ok(())
}

fn file_id(b: &[u8], at: usize) -> Option<u64> {
    let p = u64_at(b, at)?;
    let v = u64_at(b, at + 8)?;
    Some(if p == u64::MAX && v == u64::MAX { u64::MAX } else { v })
}

fn id_bytes(id: u64) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[..8].copy_from_slice(&id.to_le_bytes());
    b[8..].copy_from_slice(&id.to_le_bytes());
    b
}

/// A body of StructureSize 9 with a buffer (QUERY_DIRECTORY, QUERY_INFO answers): from 72.
fn buffer_body(data: &[u8]) -> Vec<u8> {
    let mut b = 9u16.to_le_bytes().to_vec();
    b.extend_from_slice(&((HEADER + 8) as u16).to_le_bytes());
    b.extend_from_slice(&(data.len() as u32).to_le_bytes());
    b.extend_from_slice(data);
    b
}

fn times_of(i: &Info, b: &mut Vec<u8>) {
    for t in [i.created, i.accessed, i.written, i.changed] {
        b.extend_from_slice(&t.to_le_bytes());
    }
    b.extend_from_slice(&i.alloc.to_le_bytes());
    b.extend_from_slice(&i.size.to_le_bytes());
    b.extend_from_slice(&i.attrs.to_le_bytes());
}

/// What a handler answers: the status, the body, and for TREE_CONNECT the new tree's id.
pub(super) type Answer = (u32, Vec<u8>, Option<u32>);

fn no(s: u32) -> Answer {
    (s, Vec::new(), None)
}

impl Connection {
    /// The person of a signed-in session.
    fn user_of(&self, session: u64) -> Option<String> {
        match self.sessions.get(&session) {
            Some(Session::Valid { user, .. }) => Some(user.to_lowercase()),
            _ => None,
        }
    }

    /// This thread's file identity set to the session's person (kept until another's is needed).
    fn become_user(&mut self, session: u64) -> bool {
        let Some(user) = self.user_of(session) else { return false };
        if self.acting.as_deref() == Some(user.as_str()) {
            return true;
        }
        let Some((uid, gid, groups)) = (self.cfg.ids)(&user) else { return false };
        if !as_person(uid, gid, &groups) {
            // the thread may be half changed: nobody's identity is taken as in force, so the
            // next request sets it again whole (and is refused again if it cannot)
            self.acting = None;
            return false;
        }
        self.acting = Some(user);
        true
    }

    /// The trees and files of a session that ended.
    pub(super) fn forget_session(&mut self, session: u64) {
        self.trees.retain(|_, t| t.session != session);
        self.pipes.retain(|_, p| p.session != session);
        self.let_go(|o| o.session == session);
    }

    /// Opens dropped without a CLOSE (their tree or session ended): their watches and waiting
    /// requests go with them (no answer: the session or tree they would be answered in is gone).
    fn let_go(&mut self, gone: impl Fn(&Open) -> bool) {
        let fids: Vec<u64> = self.opens.iter().filter(|(_, o)| gone(o)).map(|(f, _)| *f).collect();
        for f in fids {
            if let Some(o) = self.opens.remove(&f) {
                if let Some(n) = &o.notify {
                    self.watcher.remove(&o.path);
                    for d in &n.subs {
                        self.watcher.remove(d);
                    }
                }
            }
            self.pending.retain(|p| p.fid != f);
        }
    }

    /// CHANGE_NOTIFY (2.2.35, 3.3.5.19): the folder watched from now on (with WATCH_TREE, every
    /// folder under it too); answered at once when changes wait, else parked for `one` to answer
    /// STATUS_PENDING.
    fn change_notify(&mut self, fid: u64, b: &[u8]) -> Answer {
        let (room, filter) = (u32_at(b, 4).unwrap_or(0).min(crate::wire::MAX_IO), u32_at(b, 24).unwrap_or(0));
        let tree = u16_at(b, 2).unwrap_or(0) & 1 != 0;
        let Some(o) = self.opens.get_mut(&fid) else { return no(status::FILE_CLOSED) };
        if !o.dir || filter == 0 {
            return no(status::INVALID_PARAMETER);
        }
        let path = o.path.clone();
        let below = match &mut o.notify {
            Some(n) => {
                n.filter = filter;
                let more = tree && !n.tree;
                n.tree |= tree;
                more
            }
            None => {
                // watched as the person (this thread's identity): a folder they may not read is refused
                if !self.watcher.add(&o.path) {
                    return no(status::ACCESS_DENIED);
                }
                o.notify = Some(Notify { filter, tree, subs: Vec::new(), queue: Vec::new(), overflow: false });
                tree
            }
        };
        if below {
            self.watch_below(fid, &path);
        }
        // what changed just now counts too
        let r = self.watcher.read();
        self.take(r);
        if self.opens[&fid].notify.as_ref().is_some_and(|n| n.overflow || !n.queue.is_empty()) {
            return self.notify_answer(fid, room);
        }
        if self.pending.len() >= MAX_PENDING {
            return no(status::INSUFFICIENT_RESOURCES);
        }
        self.parked = Some((fid, room));
        no(status::PENDING)
    }

    /// The changes kept for `fid`, as CHANGE_NOTIFY's answer in `room` bytes (or
    /// NOTIFY_ENUM_DIR: too many, or the kernel lost some).
    fn notify_answer(&mut self, fid: u64, room: u32) -> Answer {
        let Some(n) = self.opens.get_mut(&fid).and_then(|o| o.notify.as_mut()) else { return no(NOTIFY_CLEANUP) };
        let (queue, overflow) = (std::mem::take(&mut n.queue), std::mem::replace(&mut n.overflow, false));
        match crate::watch::entries(&queue, room as usize) {
            Some(buf) if !overflow => {
                let mut r = 9u16.to_le_bytes().to_vec();
                r.extend_from_slice(&((HEADER + 8) as u16).to_le_bytes());
                r.extend_from_slice(&(buf.len() as u32).to_le_bytes());
                r.extend_from_slice(&buf);
                (status::SUCCESS, r, None)
            }
            _ => no(NOTIFY_ENUM_DIR),
        }
    }

    /// Every folder under `dir` watched for the open `fid` (WATCH_TREE), as its person, breadth
    /// first, never past MAX_WATCHED; links are not followed (a link to a folder is a name).
    fn watch_below(&mut self, fid: u64, dir: &std::path::Path) {
        let Some(session) = self.opens.get(&fid).map(|o| o.session) else { return };
        if !self.become_user(session) {
            return;
        }
        let mut todo = std::collections::VecDeque::from([dir.to_path_buf()]);
        let mut added = Vec::new();
        while let Some(d) = todo.pop_front() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                if !e.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                if self.watcher.len() >= MAX_WATCHED {
                    self.events.push(format!("more than {MAX_WATCHED} folders watched: changes under {} not told", e.path().display()));
                    todo.clear();
                    break;
                }
                if self.watcher.add(&e.path()) {
                    added.push(e.path());
                    todo.push_back(e.path());
                }
            }
        }
        if let Some(n) = self.opens.get_mut(&fid).and_then(|o| o.notify.as_mut()) {
            n.subs.extend(added);
        }
    }

    /// What the kernel said, given to the watched folders it is about: a folder's own names, and
    /// with WATCH_TREE the names under it, as `sub\name`. A folder made or moved in under a
    /// tree-watched one is watched too; one moved away or renamed is let go (its watches would
    /// name the old place; the new name is watched again).
    pub(super) fn take(&mut self, r: crate::watch::Read) {
        use crate::watch::{action, filter};
        let mut grow: Vec<(u64, PathBuf)> = Vec::new();
        let mut moved: Vec<PathBuf> = Vec::new();
        for (fid, o) in self.opens.iter_mut() {
            let Some(n) = o.notify.as_mut() else { continue };
            if r.overflow {
                n.overflow = true;
            }
            for c in &r.changes {
                let name = if c.dir == o.path {
                    c.name.clone()
                } else if n.tree && c.dir.starts_with(&o.path) {
                    let Ok(rel) = c.dir.strip_prefix(&o.path) else { continue };
                    let mut s: Vec<String> = rel.components().map(|p| p.as_os_str().to_string_lossy().into_owned()).collect();
                    s.push(c.name.clone());
                    s.join("\\")
                } else {
                    continue;
                };
                if n.tree && c.filter == filter::DIR_NAME {
                    match c.action {
                        action::ADDED | action::RENAMED_NEW_NAME => grow.push((*fid, c.dir.join(&c.name))),
                        action::RENAMED_OLD_NAME => moved.push(c.dir.join(&c.name)),
                        _ => {}
                    }
                }
                if c.filter & n.filter == 0 {
                    continue;
                }
                if n.queue.len() >= MAX_QUEUED {
                    n.overflow = true;
                    n.queue.clear();
                }
                if !n.overflow {
                    n.queue.push((c.action, name));
                }
            }
        }
        // a folder moved away: the watches tree-watching opens took for it and under it let go
        // (by count: an open watching that folder itself keeps its own)
        for d in moved {
            let mut gone = Vec::new();
            for o in self.opens.values_mut() {
                if let Some(n) = o.notify.as_mut() {
                    gone.extend(n.subs.extract_if(.., |s| s.starts_with(&d)));
                }
            }
            for g in gone {
                self.watcher.remove(&g);
            }
        }
        for (fid, d) in grow {
            if self.watcher.len() >= MAX_WATCHED {
                self.events.push(format!("more than {MAX_WATCHED} folders watched: changes under {} not told", d.display()));
                break;
            }
            let Some(session) = self.opens.get(&fid).map(|o| o.session) else { continue };
            if self.become_user(session) && self.watcher.add(&d) {
                if let Some(n) = self.opens.get_mut(&fid).and_then(|o| o.notify.as_mut()) {
                    n.subs.push(d.clone());
                }
                self.watch_below(fid, &d);
            }
        }
    }

    /// Waiting requests whose folders have changes: answered now.
    pub(super) fn fire(&mut self) {
        let mut i = 0;
        while i < self.pending.len() {
            let fid = self.pending[i].fid;
            if self.opens.get(&fid).and_then(|o| o.notify.as_ref()).is_some_and(|n| n.overflow || !n.queue.is_empty()) {
                let p = self.pending.remove(i);
                let (st, body, _) = self.notify_answer(fid, p.room);
                self.finish(&p, st, &body);
            } else {
                i += 1;
            }
        }
    }

    /// The final answer of a waiting request (2.2.1.2's async header, no credits: the interim
    /// answer granted them), signed, or sealed when it was asked sealed; to `outbox`.
    pub(super) fn finish(&mut self, p: &Pending, st: u32, body: &[u8]) {
        let a = crate::wire::Header { command: cmd::CHANGE_NOTIFY, status: st, flags: crate::wire::flags::SERVER_TO_REDIR | crate::wire::flags::ASYNC_COMMAND, message_id: p.message_id, async_id: p.async_id, session_id: p.session, ..Default::default() };
        let mut m = crate::wire::message(&a, &super::body_of(st, body));
        if p.sealed {
            self.outbox.push((m, Some(p.session)));
        } else if let Some(s) = self.signer(p.session) {
            s.sign(&mut m);
            self.outbox.push((m, None));
        }
    }

    /// The parked CHANGE_NOTIFY made a waiting request; its async id.
    pub(super) fn park(&mut self, session: u64, message_id: u64) -> Option<u64> {
        let (fid, room) = self.parked.take()?;
        self.next_async += 1;
        let async_id = self.next_async;
        self.pending.push(Pending { fid, session, message_id, async_id, sealed: self.sealed_in.is_some(), room });
        Some(async_id)
    }

    /// CANCEL (2.2.30, 3.3.5.16): the waiting request it names (by async id, or by message id
    /// in the sync form) answered STATUS_CANCELLED; nothing when none waits.
    pub(super) fn cancel(&mut self, h: &crate::wire::Header) {
        let by_async = h.flags & crate::wire::flags::ASYNC_COMMAND != 0;
        if let Some(i) = self.pending.iter().position(|p| p.session == h.session_id && if by_async { p.async_id == h.async_id } else { p.message_id == h.message_id }) {
            let p = self.pending.remove(i);
            self.finish(&p, status::CANCELLED, &[]);
        }
    }

    /// One command on files, for the session `sid`, tree `tid`; `last` is the related compound's
    /// last opened file.
    pub(super) fn files(&mut self, command: u16, sid: u64, tid: u32, msg: &[u8], last: Option<u64>) -> Option<Answer> {
        let b = &msg[HEADER..];
        if command == cmd::TREE_CONNECT {
            return Some(self.tree_connect(sid, msg));
        }
        // everything else is in a tree of this session
        let Some(tree) = self.trees.get(&tid).filter(|t| t.session == sid).map(|t| (t.share, t.write)) else { return Some(no(status::NETWORK_NAME_DELETED)) };
        if command == cmd::TREE_DISCONNECT {
            self.trees.remove(&tid);
            self.pipes.retain(|_, p| p.tree != tid);
            self.let_go(|o| o.tree == tid);
            return Some((status::SUCCESS, vec![4, 0, 0, 0], None));
        }
        if command == cmd::IOCTL && !(tree.0 == IPC && u32_at(b, 4) == Some(PIPE_TRANSCEIVE)) {
            return self.ioctl(b, msg);
        }
        if tree.0 == IPC {
            return Some(self.pipe_command(command, sid, tid, b, msg, last));
        }
        if !self.become_user(sid) {
            self.events.push(format!("session {sid:#x}: its person has no account on this machine"));
            return Some(no(status::ACCESS_DENIED));
        }
        if command == cmd::CREATE {
            return Some(self.create(sid, tid, tree, msg));
        }
        // the rest name an open file
        let at = match command {
            cmd::CLOSE | cmd::FLUSH => 8,
            cmd::READ | cmd::WRITE => 16,
            cmd::QUERY_DIRECTORY => 8,
            cmd::QUERY_INFO => 24,
            cmd::SET_INFO => 16,
            cmd::LOCK => 8,
            cmd::CHANGE_NOTIFY => 8,
            _ => return Some(no(status::NOT_SUPPORTED)),
        };
        let fid = match file_id(b, at) {
            Some(u64::MAX) => last?,
            Some(f) => f,
            None => return Some(no(status::INVALID_PARAMETER)),
        };
        if !self.opens.get(&fid).is_some_and(|o| o.session == sid && o.tree == tid) {
            return Some(no(status::FILE_CLOSED));
        }
        Some(match command {
            cmd::CLOSE => self.close(fid, b),
            cmd::FLUSH => {
                let o = &self.opens[&fid];
                match &o.file {
                    Some(f) if tree.1 => f.sync_data().map_or_else(|e| no(ntstatus(&e)), |_| (status::SUCCESS, vec![4, 0, 0, 0], None)),
                    _ => (status::SUCCESS, vec![4, 0, 0, 0], None),
                }
            }
            cmd::READ => self.read(fid, b),
            cmd::WRITE => self.write(fid, tree.1, b, msg),
            cmd::QUERY_DIRECTORY => self.query_directory(fid, b, msg),
            cmd::QUERY_INFO => self.query_info(fid, tree.0, b),
            cmd::SET_INFO => self.set_info(fid, tree, b, msg),
            cmd::LOCK => self.lock(fid, b, msg),
            cmd::CHANGE_NOTIFY => self.change_notify(fid, b),
            _ => no(status::NOT_SUPPORTED),
        })
    }

    /// A command in IPC$: only the `srvsvc` pipe is there ([MS-SRVS] 2.1), and FSCTL_PIPE_TRANSCEIVE
    /// on it (other IOCTLs, VALIDATE_NEGOTIATE_INFO among them, as in any tree).
    fn pipe_command(&mut self, command: u16, sid: u64, tid: u32, b: &[u8], msg: &[u8], last: Option<u64>) -> Answer {
        let fid_at = |at: usize| match file_id(b, at) {
            Some(u64::MAX) => last,
            f => f,
        };
        let mine = |s: &Self, fid: Option<u64>| fid.filter(|f| s.pipes.get(f).is_some_and(|p| p.session == sid && p.tree == tid));
        match command {
            cmd::IOCTL if u32_at(b, 4) == Some(PIPE_TRANSCEIVE) => {
                let Some(fid) = mine(self, fid_at(8)) else { return no(status::FILE_CLOSED) };
                let (ioff, ilen, max) = (u32_at(b, 24).unwrap_or(0) as usize, u32_at(b, 28).unwrap_or(0) as usize, u32_at(b, 44).unwrap_or(0) as usize);
                let Some(input) = msg.get(ioff..ioff + ilen) else { return no(status::INVALID_PARAMETER) };
                let Some(host) = self.host_for(sid) else { return no(status::USER_SESSION_DELETED) };
                let p = &mut self.pipes.get_mut(&fid).unwrap().pipe;
                if p.write(input, &host).is_err() {
                    return no(PIPE_BROKEN);
                }
                let Some((out, more)) = p.read(max.min(crate::wire::MAX_IO as usize)) else { return no(PIPE_EMPTY) };
                let mut r = 49u16.to_le_bytes().to_vec();
                r.extend_from_slice(&[0; 2]);
                r.extend_from_slice(&PIPE_TRANSCEIVE.to_le_bytes());
                r.extend_from_slice(&id_bytes(fid));
                r.extend_from_slice(&((HEADER + 48) as u32).to_le_bytes()); // input: none given back
                r.extend_from_slice(&0u32.to_le_bytes());
                r.extend_from_slice(&((HEADER + 48) as u32).to_le_bytes());
                r.extend_from_slice(&(out.len() as u32).to_le_bytes());
                r.extend_from_slice(&[0; 8]);
                r.extend_from_slice(&out);
                (if more { status::BUFFER_OVERFLOW } else { status::SUCCESS }, r, None)
            }
            cmd::CREATE => {
                let (Some(noff), Some(nlen)) = (u16_at(b, 44), u16_at(b, 46)) else { return no(status::INVALID_PARAMETER) };
                let name = msg.get(noff as usize..noff as usize + nlen as usize).and_then(share::utf16_text).unwrap_or_default();
                if !name.trim_start_matches('\\').eq_ignore_ascii_case("srvsvc") {
                    return no(status::OBJECT_NAME_NOT_FOUND);
                }
                if self.pipes.iter().filter(|(_, p)| p.session == sid).count() >= MAX_PIPES {
                    return no(status::INSUFFICIENT_RESOURCES);
                }
                let fid = self.new_file_id();
                self.pipes.insert(fid, PipeOpen { tree: tid, session: sid, pipe: crate::rpc::Pipe::new() });
                let mut r = 89u16.to_le_bytes().to_vec();
                r.extend_from_slice(&[0, 0]);
                r.extend_from_slice(&1u32.to_le_bytes()); // FILE_OPENED
                r.extend_from_slice(&[0; 32]); // no times
                r.extend_from_slice(&4096u64.to_le_bytes());
                r.extend_from_slice(&0u64.to_le_bytes());
                r.extend_from_slice(&0x80u32.to_le_bytes()); // FILE_ATTRIBUTE_NORMAL
                r.extend_from_slice(&[0; 4]);
                r.extend_from_slice(&id_bytes(fid));
                r.extend_from_slice(&[0; 8]);
                (status::SUCCESS, r, None)
            }
            cmd::WRITE => {
                let Some(fid) = mine(self, fid_at(16)) else { return no(status::FILE_CLOSED) };
                let (doff, len) = (u16_at(b, 2).unwrap_or(0) as usize, u32_at(b, 4).unwrap_or(0) as usize);
                let Some(data) = msg.get(doff..doff + len) else { return no(status::INVALID_PARAMETER) };
                let Some(host) = self.host_for(sid) else { return no(status::USER_SESSION_DELETED) };
                if self.pipes.get_mut(&fid).unwrap().pipe.write(data, &host).is_err() {
                    return no(PIPE_BROKEN);
                }
                let mut r = 17u16.to_le_bytes().to_vec();
                r.extend_from_slice(&[0; 2]);
                r.extend_from_slice(&(len as u32).to_le_bytes());
                r.extend_from_slice(&[0; 8]);
                (status::SUCCESS, r, None)
            }
            cmd::READ => {
                let Some(fid) = mine(self, fid_at(16)) else { return no(status::FILE_CLOSED) };
                let len = u32_at(b, 4).unwrap_or(0).min(crate::wire::MAX_IO) as usize;
                let Some((out, more)) = self.pipes.get_mut(&fid).unwrap().pipe.read(len) else { return no(PIPE_EMPTY) };
                let mut r = 17u16.to_le_bytes().to_vec();
                r.push((HEADER + 16) as u8);
                r.push(0);
                r.extend_from_slice(&(out.len() as u32).to_le_bytes());
                r.extend_from_slice(&[0; 8]);
                r.extend_from_slice(&out);
                (if more { status::BUFFER_OVERFLOW } else { status::SUCCESS }, r, None)
            }
            cmd::CLOSE => {
                let Some(fid) = mine(self, fid_at(8)) else { return no(status::FILE_CLOSED) };
                self.pipes.remove(&fid);
                let mut r = 60u16.to_le_bytes().to_vec();
                r.resize(60, 0);
                (status::SUCCESS, r, None)
            }
            cmd::FLUSH => match mine(self, fid_at(8)) {
                Some(_) => (status::SUCCESS, vec![4, 0, 0, 0], None),
                None => no(status::FILE_CLOSED),
            },
            _ => no(status::NOT_SUPPORTED),
        }
    }

    /// What srvsvc answers a session's person: the machine's name, and the shares they may open.
    fn host_for(&self, sid: u64) -> Option<crate::rpc::Host> {
        let user = self.user_of(sid)?;
        let shares = self.cfg.shares.iter().filter(|s| (self.cfg.access)(&user, &s.name) != Access::None).map(|s| crate::rpc::ShareEntry { name: s.name.clone(), kind: crate::rpc::STYPE_DISKTREE, remark: s.remark.clone() }).collect();
        Some(crate::rpc::Host { name: self.cfg.name.clone(), comment: String::new(), shares })
    }

    /// A file id no open and no pipe has.
    fn new_file_id(&mut self) -> u64 {
        let mut fid = self.next_file;
        while fid == 0 || fid == u64::MAX || self.opens.contains_key(&fid) || self.pipes.contains_key(&fid) {
            fid = fid.wrapping_add(1);
        }
        self.next_file = fid.wrapping_add(1);
        fid
    }

    /// TREE_CONNECT (2.2.9, 3.3.5.7): `\\server\share`; IPC$ as a pipe share.
    fn tree_connect(&mut self, sid: u64, msg: &[u8]) -> Answer {
        let b = &msg[HEADER..];
        let (Some(off), Some(len)) = (u16_at(b, 4), u16_at(b, 6)) else { return no(status::INVALID_PARAMETER) };
        let Some(path) = msg.get(off as usize..off as usize + len as usize).and_then(share::utf16_text) else { return no(status::INVALID_PARAMETER) };
        let name = path.trim_start_matches('\\').split_once('\\').map(|(_, s)| s).unwrap_or("").to_string();
        if self.trees.len() >= MAX_TREES {
            return no(status::INSUFFICIENT_RESOURCES);
        }
        let Some(user) = self.user_of(sid) else { return no(status::USER_SESSION_DELETED) };
        let (share, write, kind) = if name.eq_ignore_ascii_case("IPC$") {
            (IPC, false, 2u8)
        } else {
            let Some(i) = self.cfg.shares.iter().position(|s| s.name.eq_ignore_ascii_case(&name)) else { return no(status::BAD_NETWORK_NAME) };
            match (self.cfg.access)(&user, &self.cfg.shares[i].name) {
                Access::None => {
                    self.events.push(format!("{user}: no right to share {name}"));
                    return no(status::ACCESS_DENIED);
                }
                a => (i, a == Access::Write, 1u8),
            }
        };
        let mut tid = self.next_tree;
        while tid == 0 || tid == u32::MAX || self.trees.contains_key(&tid) {
            tid = tid.wrapping_add(1);
        }
        self.next_tree = tid.wrapping_add(1);
        self.trees.insert(tid, Tree { share, write, session: sid });
        self.events.push(format!("{user} opened share {name}{}", if share == IPC { "" } else if write { " (read-write)" } else { " (read)" }));
        let mut r = 16u16.to_le_bytes().to_vec();
        r.push(kind);
        r.push(0);
        r.extend_from_slice(&0u32.to_le_bytes()); // ShareFlags: manual caching
        r.extend_from_slice(&0u32.to_le_bytes()); // Capabilities
        r.extend_from_slice(&(if write { ALL_ACCESS } else { READ_ACCESS }).to_le_bytes());
        (status::SUCCESS, r, Some(tid))
    }

    /// CREATE (2.2.13, 3.3.5.9): open or make a file or folder.
    fn create(&mut self, sid: u64, tid: u32, tree: (usize, bool), msg: &[u8]) -> Answer {
        let b = &msg[HEADER..];
        if u16_at(b, 0) != Some(57) {
            return no(status::INVALID_PARAMETER);
        }
        let (want, disposition, options) = (u32_at(b, 24).unwrap_or(0), u32_at(b, 36).unwrap_or(9), u32_at(b, 40).unwrap_or(0));
        let (Some(off), Some(len)) = (u16_at(b, 44), u16_at(b, 46)) else { return no(status::INVALID_PARAMETER) };
        let name = if len == 0 { Some(String::new()) } else { msg.get(off as usize..off as usize + len as usize).and_then(share::utf16_text) };
        let Some(name) = name else { return no(status::OBJECT_NAME_INVALID) };
        if self.opens.len() >= MAX_OPENS {
            return no(status::INSUFFICIENT_RESOURCES);
        }
        let root = self.cfg.shares[tree.0].dir.clone();
        let (path, exists) = match share::resolve(&root, &name) {
            Ok(x) => x,
            Err(s) => return no(s),
        };
        let (want_dir, want_file, delete) = (options & 0x1 != 0, options & 0x40 != 0, options & 0x1000 != 0);
        let makes = matches!(disposition, 0 | 2 | 4 | 5) || (disposition == 3 && !exists);
        if disposition > 5 || (want_dir && want_file) {
            return no(status::INVALID_PARAMETER);
        }
        if !tree.1 && (want & WRITE_BITS != 0 || makes || delete) {
            return no(status::ACCESS_DENIED);
        }
        let is_dir = exists && path.is_dir();
        if exists && want_dir && !is_dir {
            return no(status::NOT_A_DIRECTORY);
        }
        if exists && want_file && is_dir {
            return no(status::FILE_IS_A_DIRECTORY);
        }
        if name.is_empty() && (disposition != 1 && disposition != 3 || delete) {
            return no(status::ACCESS_DENIED); // the share itself is never made, emptied or deleted
        }
        // DELETE asked (to delete or rename it) where the person may not take it out of its
        // folder: refused at the open, as Windows does
        if exists && (delete || want & 0x1_0000 != 0) && !may_delete(&path) {
            return no(status::ACCESS_DENIED);
        }
        let action;
        match (disposition, exists) {
            (1 | 4, false) => return no(status::OBJECT_NAME_NOT_FOUND),
            (2, true) => return no(status::OBJECT_NAME_COLLISION),
            (0 | 4 | 5, true) if is_dir => return no(status::INVALID_PARAMETER),
            (1 | 3, true) => action = 1,
            (_, true) => {
                // overwritten (0: superseded): emptied
                if let Err(e) = std::fs::OpenOptions::new().write(true).truncate(true).open(&path) {
                    return no(ntstatus(&e));
                }
                action = if disposition == 0 { 0 } else { 3 };
            }
            (_, false) => {
                let made = if want_dir { std::fs::create_dir(&path) } else { std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map(|_| ()) };
                if let Err(e) = made {
                    return no(ntstatus(&e));
                }
                action = 2;
            }
        }
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) => return no(ntstatus(&e)),
        };
        let dir = meta.is_dir();
        // a folder opened to be listed (FILE_LIST_DIRECTORY, GENERIC_READ, GENERIC_ALL) by a person
        // who may not read it: refused at the open, as Windows does, not listed empty later
        if dir && want & (0x1 | 0x8000_0000 | 0x1000_0000) != 0 && !may(&path, R_OK | X_OK) {
            return no(status::ACCESS_DENIED);
        }
        // a file is opened as the person: the kernel says whether they may read or write it
        let wants_write = tree.1 && want & (WRITE_BITS | MAXIMUM_ALLOWED) & !0x1_0000 != 0;
        let file = if dir {
            None
        } else {
            let open = |w: bool| std::fs::OpenOptions::new().read(true).write(w).open(&path);
            match open(wants_write) {
                Ok(f) => Some(f),
                // MAXIMUM_ALLOWED: what can be had
                Err(_) if want & MAXIMUM_ALLOWED != 0 && want & WRITE_BITS == 0 => match open(false) {
                    Ok(f) => Some(f),
                    Err(e) => return no(ntstatus(&e)),
                },
                Err(e) => return no(ntstatus(&e)),
            }
        };
        let info = Info::of(&meta, path.file_name().and_then(|n| n.to_str()).unwrap_or(""));
        let access = if want & MAXIMUM_ALLOWED != 0 || want == 0 { if tree.1 { ALL_ACCESS } else { READ_ACCESS } } else { want };
        let fid = self.new_file_id();
        let shown = share::parts(&name).map(|p| p.join("\\")).unwrap_or_default();
        let held = (!dir).then(|| crate::lock::Held { locks: self.cfg.locks.clone(), key: crate::lock::key_of(&meta, &path), owner: crate::lock::owner() });
        self.opens.insert(fid, Open { tree: tid, session: sid, path, name: shown, dir, file, access, delete, scan: None, held, notify: None });
        let mut r = 89u16.to_le_bytes().to_vec();
        r.push(0); // no oplock
        r.push(0);
        r.extend_from_slice(&(action as u32).to_le_bytes());
        times_of(&info, &mut r);
        r.extend_from_slice(&[0; 4]);
        r.extend_from_slice(&id_bytes(fid));
        r.extend_from_slice(&[0; 8]); // no create contexts
        (status::SUCCESS, r, None)
    }

    /// CLOSE (2.2.15): the file let go; deleted if asked; its last attributes if asked.
    fn close(&mut self, fid: u64, b: &[u8]) -> Answer {
        let Some(o) = self.opens.remove(&fid) else { return no(status::FILE_CLOSED) };
        // its waiting CHANGE_NOTIFYs end (3.3.5.10), and its watch
        let waiting: Vec<Pending> = self.pending.extract_if(.., |p| p.fid == fid).collect();
        for p in waiting {
            self.finish(&p, NOTIFY_CLEANUP, &[]);
        }
        if let Some(n) = &o.notify {
            self.watcher.remove(&o.path);
            for d in &n.subs {
                self.watcher.remove(d);
            }
        }
        let post = u16_at(b, 2).unwrap_or(0) & 1 != 0;
        drop(o.file);
        let mut r = 60u16.to_le_bytes().to_vec();
        r.extend_from_slice(&(post as u16).to_le_bytes());
        r.extend_from_slice(&[0; 4]);
        if o.delete {
            // the last open of it: removed (a folder only if empty, as Windows)
            let gone = if o.dir { std::fs::remove_dir(&o.path) } else { std::fs::remove_file(&o.path) };
            if let Err(e) = gone {
                self.events.push(format!("{}: not deleted ({e})", o.name));
            }
        }
        match std::fs::symlink_metadata(&o.path) {
            Ok(m) if post => times_of(&Info::of(&m, &o.name), &mut r),
            _ => r.resize(60, 0),
        }
        (status::SUCCESS, r, None)
    }

    /// READ (2.2.19): at most what was negotiated (8 MiB), never the whole file at once.
    fn read(&mut self, fid: u64, b: &[u8]) -> Answer {
        let (len, off, min) = (u32_at(b, 4).unwrap_or(0).min(crate::wire::MAX_IO), u64_at(b, 8).unwrap_or(0), u32_at(b, 32).unwrap_or(0));
        let o = &self.opens[&fid];
        let Some(f) = &o.file else { return no(status::INVALID_DEVICE_REQUEST) };
        if !o.held.as_ref().is_none_or(|h| h.locks.may(h.key, h.owner, off, len as u64, false)) {
            return no(FILE_LOCK_CONFLICT);
        }
        let mut buf = vec![0u8; len as usize];
        let mut n = 0;
        while n < buf.len() {
            match read_at(f, &mut buf[n..], off + n as u64) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return no(ntstatus(&e)),
            }
        }
        if (n == 0 && len > 0) || (n as u32) < min {
            return no(status::END_OF_FILE);
        }
        buf.truncate(n);
        let mut r = 17u16.to_le_bytes().to_vec();
        r.push((HEADER + 16) as u8);
        r.push(0);
        r.extend_from_slice(&(n as u32).to_le_bytes());
        r.extend_from_slice(&[0; 8]);
        r.extend_from_slice(&buf);
        (status::SUCCESS, r, None)
    }

    /// LOCK (2.2.26, 3.3.5.14): ranges taken or let go, all of one kind in one request. A lock
    /// that would have to wait (no FAIL_IMMEDIATELY) is refused at once as well: the client tries
    /// again (Windows' and Linux's both do), and nothing waits in the server without end.
    fn lock(&mut self, fid: u64, b: &[u8], msg: &[u8]) -> Answer {
        let count = u16_at(b, 2).unwrap_or(0) as usize;
        let Some(h) = self.opens.get(&fid).and_then(|o| o.held.as_ref()) else { return no(status::INVALID_PARAMETER) };
        // the elements, 24 bytes each, from byte 24 of the body (2.2.26.1)
        let Some(els) = msg.get(HEADER + 24..HEADER + 24 + count * 24).filter(|_| (1..=64).contains(&count)) else { return no(status::INVALID_PARAMETER) };
        let el = |i: usize| (u64_at(els, i * 24).unwrap_or(0), u64_at(els, i * 24 + 8).unwrap_or(0), u32_at(els, i * 24 + 16).unwrap_or(0));
        let unlocking = el(0).2 & 0x4 != 0;
        let refused = |e| no(match e {
            crate::lock::Refused::Conflict | crate::lock::Refused::TooMany => LOCK_NOT_GRANTED,
            crate::lock::Refused::NotLocked => RANGE_NOT_LOCKED,
            crate::lock::Refused::BadRange => INVALID_LOCK_RANGE,
        });
        let ok = (status::SUCCESS, vec![4, 0, 0, 0], None);
        if unlocking {
            // only UNLOCK in it (3.3.5.14.1)
            if (0..count).any(|i| el(i).2 != 0x4) {
                return no(status::INVALID_PARAMETER);
            }
            let ranges: Vec<(u64, u64)> = (0..count).map(|i| (el(i).0, el(i).1)).collect();
            return h.locks.unlock(h.key, h.owner, &ranges).map_or_else(refused, |_| ok);
        }
        // shared or exclusive, never both, never UNLOCK; FAIL_IMMEDIATELY may be with either
        let mut ranges = Vec::with_capacity(count);
        for i in 0..count {
            let (off, len, f) = el(i);
            match f & !0x10 {
                0x1 => ranges.push((off, len, false)),
                0x2 => ranges.push((off, len, true)),
                _ => return no(status::INVALID_PARAMETER),
            }
        }
        h.locks.lock(h.key, h.owner, &ranges).map_or_else(refused, |_| ok)
    }

    /// WRITE (2.2.21).
    fn write(&mut self, fid: u64, tree_write: bool, b: &[u8], msg: &[u8]) -> Answer {
        let (doff, len, off) = (u16_at(b, 2).unwrap_or(0) as usize, u32_at(b, 4).unwrap_or(0) as usize, u64_at(b, 8).unwrap_or(0));
        let Some(data) = msg.get(doff..doff + len) else { return no(status::INVALID_PARAMETER) };
        let o = &self.opens[&fid];
        let Some(f) = &o.file else { return no(status::INVALID_DEVICE_REQUEST) };
        if !tree_write || o.access & (0x2 | 0x4 | 0x1000_0000 | 0x4000_0000) == 0 {
            return no(status::ACCESS_DENIED);
        }
        if !o.held.as_ref().is_none_or(|h| h.locks.may(h.key, h.owner, off, len as u64, true)) {
            return no(FILE_LOCK_CONFLICT);
        }
        if let Err(e) = write_at(f, data, off) {
            return no(ntstatus(&e));
        }
        let mut r = 17u16.to_le_bytes().to_vec();
        r.extend_from_slice(&[0; 2]);
        r.extend_from_slice(&(len as u32).to_le_bytes());
        r.extend_from_slice(&[0; 8]);
        (status::SUCCESS, r, None)
    }

    /// QUERY_DIRECTORY (2.2.33, 3.3.5.18): the names read once per scan, given in pages of what
    /// the client's buffer holds; `.` and `..` first, as Windows' own servers.
    fn query_directory(&mut self, fid: u64, b: &[u8], msg: &[u8]) -> Answer {
        let (cls, fl, out_len) = (b[2], b[3], u32_at(b, 28).unwrap_or(0).min(crate::wire::MAX_IO) as usize);
        let (Some(noff), Some(nlen)) = (u16_at(b, 24), u16_at(b, 26)) else { return no(status::INVALID_PARAMETER) };
        let pattern = msg.get(noff as usize..noff as usize + nlen as usize).and_then(share::utf16_text).unwrap_or_else(|| "*".into());
        let o = self.opens.get_mut(&fid).unwrap();
        if !o.dir {
            return no(status::INVALID_PARAMETER);
        }
        let first = o.scan.is_none() || fl & 0x11 != 0;
        if first {
            let rd = match std::fs::read_dir(&o.path) {
                Ok(r) => r,
                Err(e) => return no(ntstatus(&e)),
            };
            let mut names: Vec<String> = vec![".".into(), "..".into()];
            // names that are not UTF-8 cannot be said in UTF-16: left out (docs/smb.md "ชื่อภาษาไทย")
            names.extend(rd.flatten().filter(|e| e.file_type().is_ok_and(|t| !t.is_symlink())).filter_map(|e| e.file_name().into_string().ok()));
            names.retain(|n| share::matches(&pattern, n));
            o.scan = Some((names, 0));
        }
        let (names, at) = o.scan.as_mut().unwrap();
        if *at >= names.len() {
            return no(if first { NO_SUCH_FILE } else { status::NO_MORE_FILES });
        }
        let mut out: Vec<u8> = Vec::new();
        let mut last_start = None;
        while *at < names.len() {
            let n = &names[*at];
            let p = match n.as_str() {
                "." => o.path.clone(),
                ".." => o.path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| o.path.clone()),
                _ => o.path.join(n),
            };
            let Ok(m) = std::fs::symlink_metadata(&p) else {
                *at += 1; // gone since the names were read
                continue;
            };
            let Some(e) = share::dir_entry(cls, &Info::of(&m, n), n) else { return no(INVALID_INFO_CLASS) };
            let start = out.len().next_multiple_of(8);
            if start + e.len() > out_len {
                if last_start.is_none() {
                    return no(status::INFO_LENGTH_MISMATCH);
                }
                break;
            }
            out.resize(start, 0);
            if let Some(ls) = last_start {
                let next = (start - ls) as u32;
                out[ls..ls + 4].copy_from_slice(&next.to_le_bytes());
            }
            out.extend_from_slice(&e);
            last_start = Some(start);
            *at += 1;
            if fl & 0x02 != 0 {
                break; // one entry asked
            }
        }
        (status::SUCCESS, buffer_body(&out), None)
    }

    /// QUERY_INFO (2.2.37): a file's classes, the file system's; security not yet.
    fn query_info(&mut self, fid: u64, share_i: usize, b: &[u8]) -> Answer {
        let (kind, cls, out_len) = (b[2], b[3], u32_at(b, 4).unwrap_or(0) as usize);
        let o = &self.opens[&fid];
        let data = match kind {
            1 => {
                let m = match std::fs::symlink_metadata(&o.path) {
                    Ok(m) => m,
                    Err(e) => return no(ntstatus(&e)),
                };
                match share::file_info(cls, &Info::of(&m, &o.name), &o.name, o.access, o.delete) {
                    Some(d) => d,
                    None => return no(INVALID_INFO_CLASS),
                }
            }
            2 => {
                let s = &self.cfg.shares[share_i];
                let (total, free) = share::space(&s.dir);
                let serial = s.name.bytes().fold(0x5048_4149u32, |h, c| h.rotate_left(5) ^ c as u32);
                match share::fs_info(cls, total, free, &s.name, serial, 0) {
                    Some(d) => d,
                    None => return no(INVALID_INFO_CLASS),
                }
            }
            _ => return no(status::NOT_SUPPORTED),
        };
        if data.len() > out_len {
            // the variable classes say as much as fits; the fixed ones are refused
            return if matches!(cls, class::ALL | class::NAME | class::STREAM) && kind == 1 || kind == 2 && cls == 1 {
                (status::BUFFER_OVERFLOW, buffer_body(&data[..out_len]), None)
            } else {
                no(status::INFO_LENGTH_MISMATCH)
            };
        }
        (status::SUCCESS, buffer_body(&data), None)
    }

    /// SET_INFO (2.2.39): times, the end of file, delete, rename.
    fn set_info(&mut self, fid: u64, tree: (usize, bool), b: &[u8], msg: &[u8]) -> Answer {
        let (kind, cls, len, off) = (b[2], b[3], u32_at(b, 4).unwrap_or(0) as usize, u16_at(b, 8).unwrap_or(0) as usize);
        let Some(data) = msg.get(off..off + len) else { return no(status::INVALID_PARAMETER) };
        if kind != 1 {
            return no(status::NOT_SUPPORTED);
        }
        if !tree.1 {
            return no(status::ACCESS_DENIED);
        }
        let ok = (status::SUCCESS, vec![2, 0], None);
        let o = self.opens.get_mut(&fid).unwrap();
        match cls {
            class::BASIC => {
                // the last access and last write times, when given (0, -1 and -2 leave them)
                let given = |at: usize| u64_at(data, at).filter(|w| *w != 0 && *w < u64::MAX - 1);
                let (a, w) = (given(8), given(16));
                if a.is_none() && w.is_none() {
                    return ok;
                }
                let (path, session) = (o.path.clone(), o.session);
                match set_times(&path, a, w) {
                    Ok(()) => ok,
                    // Linux lets only the owner set a time of their choosing, Windows anyone who may
                    // write the file (Explorer and Office set them on others' files): the kernel is
                    // asked as the person whether they may write it, and only then the time asked
                    // for is set as root, for that one call
                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && may(&path, W_OK) => {
                        self.acting = None;
                        let r = if as_person(0, 0, &[]) { set_times(&path, a, w) } else { Err(e) };
                        if !self.become_user(session) {
                            return no(status::ACCESS_DENIED);
                        }
                        r.map_or_else(|e| no(ntstatus(&e)), |_| ok)
                    }
                    Err(e) => no(ntstatus(&e)),
                }
            }
            class::END_OF_FILE => {
                let Some(f) = &o.file else { return no(status::INVALID_PARAMETER) };
                match f.set_len(u64_at(data, 0).unwrap_or(0)) {
                    Ok(()) => ok,
                    Err(e) => no(ntstatus(&e)),
                }
            }
            class::ALLOCATION => ok,
            class::DISPOSITION | class::DISPOSITION_EX => {
                let del = if cls == class::DISPOSITION { data.first().is_some_and(|x| *x != 0) } else { u32_at(data, 0).unwrap_or(0) & 1 != 0 };
                if del && o.name.is_empty() {
                    return no(status::ACCESS_DENIED);
                }
                // refused now, as Windows does, never only at the CLOSE that cannot say so
                if del && !may_delete(&o.path) {
                    return no(status::ACCESS_DENIED);
                }
                if del && o.dir {
                    match std::fs::read_dir(&o.path).map(|mut r| r.next().is_some()) {
                        Ok(true) => return no(status::DIRECTORY_NOT_EMPTY),
                        Ok(false) => {}
                        // a folder the person may not see into is not known to be empty
                        Err(e) => return no(ntstatus(&e)),
                    }
                }
                o.delete = del;
                ok
            }
            class::RENAME => {
                let (replace, nlen) = (data.first().is_some_and(|x| *x != 0), u32_at(data, 16).unwrap_or(0) as usize);
                let Some(new) = data.get(20..20 + nlen).and_then(share::utf16_text) else { return no(status::OBJECT_NAME_INVALID) };
                if o.name.is_empty() {
                    return no(status::ACCESS_DENIED);
                }
                let root = self.cfg.shares[tree.0].dir.clone();
                let (to, there) = match share::resolve(&root, &new) {
                    Ok(x) => x,
                    Err(s) => return no(s),
                };
                let o = self.opens.get_mut(&fid).unwrap();
                let same = to == o.path || to.to_string_lossy().to_lowercase() == o.path.to_string_lossy().to_lowercase();
                if there && !same {
                    if !replace {
                        return no(status::OBJECT_NAME_COLLISION);
                    }
                    if to.is_dir() {
                        return no(status::ACCESS_DENIED);
                    }
                }
                if let Err(e) = std::fs::rename(&o.path, &to) {
                    return no(ntstatus(&e));
                }
                o.path = to;
                o.name = share::parts(&new).map(|p| p.join("\\")).unwrap_or_default();
                ok
            }
            _ => no(INVALID_INFO_CLASS),
        }
    }

    /// IOCTL (2.2.31): FSCTL_VALIDATE_NEGOTIATE_INFO (3.3.5.15.12), which a 3.0 client asks to
    /// see that nobody changed the NEGOTIATE on the way; a mismatch ends the connection.
    fn ioctl(&mut self, b: &[u8], msg: &[u8]) -> Option<Answer> {
        let code = u32_at(b, 4).unwrap_or(0);
        match code {
            0x0014_0204 => {
                let (ioff, ilen) = (u32_at(b, 24)? as usize, u32_at(b, 28)? as usize);
                let input = msg.get(ioff..ioff + ilen)?;
                let a = self.agreed.as_ref()?;
                let count = u16_at(input, 22)? as usize;
                let dialects: Vec<u16> = (0..count.min(64)).filter_map(|i| u16_at(input, 24 + 2 * i)).collect();
                if u32_at(input, 0)? != a.client_capabilities || input.get(4..20)? != a.client_guid || u16_at(input, 20)? != a.client_security_mode || !dialects.contains(&a.dialect) {
                    self.events.push("VALIDATE_NEGOTIATE_INFO did not match the NEGOTIATE: closed".into());
                    return None;
                }
                // the capabilities exactly as NEGOTIATE gave them, ENCRYPTION included (3.0's CCM)
                let d = a.dialect;
                let enc = (d == crate::negotiate::dialect::SMB30 || d == crate::negotiate::dialect::SMB302) && a.cipher != 0;
                let caps: u32 = if d >= crate::negotiate::dialect::SMB21 { crate::negotiate::cap::LARGE_MTU } else { 0 } | if enc { crate::negotiate::cap::ENCRYPTION } else { 0 };
                let mut out = caps.to_le_bytes().to_vec();
                out.extend_from_slice(&self.cfg.guid);
                out.extend_from_slice(&3u16.to_le_bytes()); // signing enabled and required
                out.extend_from_slice(&a.dialect.to_le_bytes());
                let mut r = 49u16.to_le_bytes().to_vec();
                r.extend_from_slice(&[0; 2]);
                r.extend_from_slice(&code.to_le_bytes());
                r.extend_from_slice(b.get(8..24)?);
                r.extend_from_slice(&((HEADER + 48) as u32).to_le_bytes()); // input: none
                r.extend_from_slice(&0u32.to_le_bytes());
                r.extend_from_slice(&((HEADER + 48) as u32).to_le_bytes());
                r.extend_from_slice(&(out.len() as u32).to_le_bytes());
                r.extend_from_slice(&[0; 8]);
                r.extend_from_slice(&out);
                Some((status::SUCCESS, r, None))
            }
            // no DFS here
            0x0006_0194 | 0x0006_01b0 => Some(no(FS_DRIVER_REQUIRED)),
            _ => Some(no(status::NOT_SUPPORTED)),
        }
    }
}
