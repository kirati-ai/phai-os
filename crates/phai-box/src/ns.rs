//! Namespaces (lifted from phai-win, where a /tmp of each box's own began; docs/blueprint.md 2.9,
//! "ความปลอดภัย": namespace and Landlock). `OwnTmp` for a child between fork and exec; `alone` for
//! a process that cuts itself off at its start (no network of the machine's, no IPC of others').
//!
//! Landlock's file rules do not cover connecting to a socket, and Wine keeps its server's socket
//! in /tmp (/tmp/.wine-UID/server-...): with one /tmp for all, a program could reach another
//! box's wineserver. So each box's programs get a mount namespace of their own, in a user
//! namespace of their own (no root needed), where the box's `tmp/` folder is mounted over /tmp.
//! From user_namespaces(7), mount_namespaces(7), mount(2) and unshare(2).
//!
//! As with the wall, everything is made ready in phai-win's own process; between fork and exec the
//! child only makes system calls on bytes made before (no allocation).

use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_long, c_ulong, c_void};
use std::path::Path;

extern "C" {
    fn unshare(flags: c_int) -> c_int;
    fn mount(source: *const c_char, target: *const c_char, fstype: *const c_char, flags: c_ulong, data: *const c_void) -> c_int;
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn write(fd: c_int, buf: *const c_void, n: usize) -> isize;
    fn close(fd: c_int) -> c_int;
    fn getuid() -> u32;
    fn getgid() -> u32;
}

const CLONE_NEWNS: c_int = 0x0002_0000;
const CLONE_NEWUSER: c_int = 0x1000_0000;
const MS_BIND: c_ulong = 4096;
const MS_REC: c_ulong = 16384;
const MS_PRIVATE: c_ulong = 1 << 18;
const O_WRONLY: c_int = 1;
const O_CLOEXEC: c_int = 0o2000000;

/// What the child needs, made ready: paths and the id maps' lines.
pub struct OwnTmp {
    root: CString,
    tmp: CString,
    boxtmp: CString,
    x11: Option<(CString, CString)>,
    setgroups: CString,
    uid_map: CString,
    gid_map: CString,
    deny: Vec<u8>,
    uids: Vec<u8>,
    gids: Vec<u8>,
}

impl OwnTmp {
    /// For the box at `boxdir`: its `tmp/` made, and the X server's socket folder made ready to
    /// be carried in when there is one (Wine's X11 driver, when the person chose it).
    pub fn new(boxdir: &std::path::Path) -> Option<OwnTmp> {
        let bt = boxdir.join("tmp");
        std::fs::create_dir_all(&bt).ok()?;
        let c = |s: &str| CString::new(s).ok();
        let x11 = if std::path::Path::new("/tmp/.X11-unix").is_dir() {
            let inside = bt.join(".X11-unix");
            std::fs::create_dir_all(&inside).ok()?;
            Some((c("/tmp/.X11-unix")?, c(&inside.to_string_lossy())?))
        } else {
            None
        };
        // SAFETY: plain getters
        let (uid, gid) = unsafe { (getuid(), getgid()) };
        Some(OwnTmp {
            root: c("/")?,
            tmp: c("/tmp")?,
            boxtmp: c(&bt.to_string_lossy())?,
            x11,
            setgroups: c("/proc/self/setgroups")?,
            uid_map: c("/proc/self/uid_map")?,
            gid_map: c("/proc/self/gid_map")?,
            deny: b"deny".to_vec(),
            // the same ids inside as outside: the person stays who they are
            uids: format!("{uid} {uid} 1\n").into_bytes(),
            gids: format!("{gid} {gid} 1\n").into_bytes(),
        })
    }

    /// Between fork and exec: the namespaces, the ids, then the box's tmp over /tmp. Err with the
    /// errno of the first step that failed.
    ///
    /// # Safety
    /// Only from a `pre_exec` closure: it changes the calling process's namespaces and mounts.
    pub unsafe fn enter(&self) -> std::io::Result<()> {
        let fail = || Err(std::io::Error::last_os_error());
        if unshare(CLONE_NEWUSER | CLONE_NEWNS) != 0 {
            return fail();
        }
        for (path, bytes) in [(&self.setgroups, &self.deny), (&self.uid_map, &self.uids), (&self.gid_map, &self.gids)] {
            let fd = open(path.as_ptr(), O_WRONLY | O_CLOEXEC);
            if fd < 0 {
                return fail();
            }
            let n = write(fd, bytes.as_ptr() as *const c_void, bytes.len());
            close(fd);
            if n != bytes.len() as isize {
                return fail();
            }
        }
        // mounts made here stay here (mount_namespaces(7): shared propagation would carry them out)
        if mount(std::ptr::null(), self.root.as_ptr(), std::ptr::null(), MS_REC | MS_PRIVATE, std::ptr::null()) != 0 {
            return fail();
        }
        if let Some((src, dst)) = &self.x11 {
            if mount(src.as_ptr(), dst.as_ptr(), std::ptr::null(), MS_BIND, std::ptr::null()) != 0 {
                return fail();
            }
        }
        if mount(self.boxtmp.as_ptr(), self.tmp.as_ptr(), std::ptr::null(), MS_BIND | MS_REC, std::ptr::null()) != 0 {
            return fail();
        }
        Ok(())
    }
}

const CLONE_NEWNET: c_int = 0x4000_0000;
const CLONE_NEWIPC: c_int = 0x0800_0000;

/// This process in a user namespace of its own (the same ids inside), with a network namespace
/// of its own (no interface but a loopback that is down: nowhere to connect) and an IPC namespace
/// of its own. Only while the process has one thread (unshare(2): a user namespace needs it).
/// Err when the kernel does not let users make namespaces (a sysctl may forbid it): the other
/// walls still stand.
pub fn alone() -> Result<(), String> {
    leave(CLONE_NEWNET | CLONE_NEWIPC)
}

fn leave(more: c_int) -> Result<(), String> {
    // SAFETY: plain getters
    let (uid, gid) = unsafe { (getuid(), getgid()) };
    // SAFETY: unshare changes only this process
    if unsafe { unshare(CLONE_NEWUSER | more) } != 0 {
        return Err(format!("unshare: {}", std::io::Error::last_os_error()));
    }
    let write = |path: &str, text: String| std::fs::write(path, text).map_err(|e| format!("{path}: {e}"));
    write("/proc/self/setgroups", "deny".into())?;
    write("/proc/self/uid_map", format!("{uid} {uid} 1\n"))?;
    write("/proc/self/gid_map", format!("{gid} {gid} 1\n"))?;
    Ok(())
}

extern "C" {
    fn chroot(path: *const c_char) -> c_int;
    fn syscall(n: c_long, ...) -> c_long;
}

fn name(p: &Path) -> Result<CString, String> {
    use std::os::unix::ffi::OsStrExt;
    CString::new(p.as_os_str().as_bytes()).map_err(|_| format!("{p:?}: not a name"))
}

/// As [`alone`], with a tree of mounts of its own too, whose changes stay in it, and the machine's network when `network`.
pub(crate) fn apart(network: bool) -> Result<(), String> {
    leave(CLONE_NEWNS | CLONE_NEWIPC | if network { 0 } else { CLONE_NEWNET })?;
    // SAFETY: a name that ends in NUL; nothing else is read
    if unsafe { mount(std::ptr::null(), c"/".as_ptr(), std::ptr::null(), MS_REC | MS_PRIVATE, std::ptr::null()) } != 0 {
        return Err(format!("mounts of its own: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

/// What is at `from`, with all that is mounted in it, seen at `to` as well.
pub(crate) fn bind(from: &Path, to: &Path) -> Result<(), String> {
    let (f, t) = (name(from)?, name(to)?);
    // SAFETY: two names that end in NUL, alive over the call
    if unsafe { mount(f.as_ptr(), t.as_ptr(), std::ptr::null(), MS_BIND | MS_REC, std::ptr::null()) } != 0 {
        return Err(format!("{} at {}: {}", from.display(), to.display(), std::io::Error::last_os_error()));
    }
    Ok(())
}

/// `to` is `/` from now on, and where this process works.
pub(crate) fn change_root(to: &Path) -> Result<(), String> {
    let t = name(to)?;
    // SAFETY: a name that ends in NUL; it changes only this process
    if unsafe { chroot(t.as_ptr()) } != 0 {
        return Err(format!("chroot: {}", std::io::Error::last_os_error()));
    }
    std::env::set_current_dir("/").map_err(|e| format!("/: {e}"))
}

/// Every descriptor but the first three closes when the program begins: none leads out of the room.
pub(crate) fn close_at_exec() -> Result<(), String> {
    const CLOSE_RANGE: c_long = 436; // the same on x86_64 and aarch64
    const AT_EXEC: c_long = 4;
    // SAFETY: only a flag of descriptors is changed
    if unsafe { syscall(CLOSE_RANGE, 3 as c_long, u32::MAX as c_long, AT_EXEC) } == 0 {
        return Ok(());
    }
    // A kernel without it: those there are, by their list; close-on-exec by fcntl(2).
    extern "C" {
        fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    }
    let all: Vec<c_int> = std::fs::read_dir("/proc/self/fd").map_err(|e| format!("/proc/self/fd: {e}"))?.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect();
    for fd in all.into_iter().filter(|fd| *fd > 2) {
        // SAFETY: F_SETFD with FD_CLOEXEC; the list's own descriptor, closed by now, is refused
        unsafe { fcntl(fd, 2, 1 as c_int) };
    }
    Ok(())
}
