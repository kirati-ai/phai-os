//! Landlock, from the Linux kernel's documentation (Documentation/userspace-api/landlock.rst and
//! include/uapi/linux/landlock.h, read for the numbers only): the rules of `crate::rules` handed
//! to the kernel. Lifted from phai-win (สะพานไผ่'s boxes), where it began.
//!
//! The ruleset is made in the parent's own process (an fd); a child that becomes another program
//! calls only prctl(PR_SET_NO_NEW_PRIVS) and landlock_restrict_self between fork and exec, two
//! system calls (`put_on`). A process may also wall itself in (`restrict_self`), as a browser's
//! site process does at its start.
//!
//! Beyond files: with ABI 4 the kernel can refuse TCP (binding and connecting), with ABI 6 signals
//! to processes outside the wall. An older kernel lacks them: the rest of the wall still stands,
//! and `abi` says which.

use crate::rules::{Access, Rule};
use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_long};
use std::os::unix::io::{AsRawFd, FromRawFd};

// every argument of syscall(2) is passed as a long: musl reads them so
extern "C" {
    fn syscall(n: c_long, ...) -> c_long;
    fn prctl(option: c_int, ...) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
}

/// `path` by its name alone: nothing of it is opened, no device's or terminal's own open is run. Not by std: on musl its `custom_flags` takes
/// O_PATH away without a word (O_PATH is among musl's O_ACCMODE), and a terminal was opened in earnest until 2026-12-30.
fn by_name(path: &str) -> Option<std::fs::File> {
    let path = CString::new(path).ok()?;
    // SAFETY: a NUL-ended path; the descriptor, when there is one, is this File's alone
    unsafe {
        let fd = open(path.as_ptr(), O_PATH | O_CLOEXEC);
        (fd >= 0).then(|| std::fs::File::from_raw_fd(fd))
    }
}

// the same numbers on x86_64 and aarch64 (the kernel's generic table)
const SYS_CREATE_RULESET: c_long = 444;
const SYS_ADD_RULE: c_long = 445;
const SYS_RESTRICT_SELF: c_long = 446;
const CREATE_RULESET_VERSION: u32 = 1;
const RULE_PATH_BENEATH: c_int = 1;
const PR_SET_NO_NEW_PRIVS: c_int = 38;
const O_PATH: c_int = 0o10000000;
const O_CLOEXEC: c_int = 0o2000000;

// LANDLOCK_ACCESS_FS_*: what a rule can allow
const EXECUTE: u64 = 1 << 0;
const WRITE_FILE: u64 = 1 << 1;
const READ_FILE: u64 = 1 << 2;
const READ_DIR: u64 = 1 << 3;
const REMOVE_DIR: u64 = 1 << 4;
const REMOVE_FILE: u64 = 1 << 5;
const MAKE_CHAR: u64 = 1 << 6;
const MAKE_DIR: u64 = 1 << 7;
const MAKE_REG: u64 = 1 << 8;
const MAKE_SOCK: u64 = 1 << 9;
const MAKE_FIFO: u64 = 1 << 10;
const MAKE_BLOCK: u64 = 1 << 11;
const MAKE_SYM: u64 = 1 << 12;
/// ABI 2: linking or renaming a file into another folder.
const REFER: u64 = 1 << 13;
/// ABI 3: truncating a file.
const TRUNCATE: u64 = 1 << 14;
/// ABI 5: ioctl on devices.
const IOCTL_DEV: u64 = 1 << 15;
/// The rights that mean something on a file (not a folder).
const FILE_RIGHTS: u64 = EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE | IOCTL_DEV;

/// ABI 4: binding and connecting TCP ports.
const NET_BIND_TCP: u64 = 1 << 0;
const NET_CONNECT_TCP: u64 = 1 << 1;
/// ABI 6: signals to processes outside the domain.
const SCOPE_SIGNAL: u64 = 1 << 1;
/// ABI 6: abstract unix sockets made outside the domain (a desktop's D-Bus, X11): with the signals
/// (Fable's review F-13, 2026-12-13).
const SCOPE_ABSTRACT_UNIX_SOCKET: u64 = 1 << 0;

/// landlock_ruleset_attr, as long as the kernel's ABI knows it (it is given its size).
#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
    handled_access_net: u64,
    scoped: u64,
}

#[repr(C, packed)]
struct PathBeneathAttr {
    allowed_access: u64,
    parent_fd: i32,
}

/// The rights this kernel knows, by its Landlock ABI version. With ABI 1 a file can never be
/// renamed into another folder under Landlock (REFER is not there to allow it), which breaks
/// installers: such a kernel is treated as having no Landlock.
fn handled(abi: c_long) -> u64 {
    let mut h = EXECUTE | WRITE_FILE | READ_FILE | READ_DIR | REMOVE_DIR | REMOVE_FILE | MAKE_CHAR | MAKE_DIR | MAKE_REG | MAKE_SOCK | MAKE_FIFO | MAKE_BLOCK | MAKE_SYM | REFER;
    if abi >= 3 {
        h |= TRUNCATE;
    }
    if abi >= 5 {
        h |= IOCTL_DEV;
    }
    h
}

fn rights(a: Access, handled: u64) -> u64 {
    let r = match a {
        Access::Read => READ_FILE | READ_DIR,
        Access::ReadRun => READ_FILE | READ_DIR | EXECUTE,
        Access::Write => !(EXECUTE | MAKE_CHAR | MAKE_BLOCK),
        Access::All => u64::MAX,
    };
    r & handled
}

/// A ruleset ready to be put on a child: its fd (the kernel makes it close-on-exec), closed when
/// the Wall is dropped (the audit of 2026-12-10, MEDIUM-10: a ruleset made and walled in stayed
/// open in the walled process). A Wall given to [`Wall::put_on`] must live until the command is
/// spawned.
pub struct Wall {
    fd: c_int,
    pub abi: c_long,
}

impl Drop for Wall {
    fn drop(&mut self) {
        // SAFETY: the ruleset's own descriptor, closed once
        unsafe { close(self.fd) };
    }
}

/// The kernel's Landlock version: None when it has none (not built in, or not in `lsm=`).
pub fn abi() -> Option<c_long> {
    // SAFETY: the documented way to ask the version: no attribute, size 0, the VERSION flag
    let v = unsafe { syscall(SYS_CREATE_RULESET, 0 as c_long, 0 as c_long, CREATE_RULESET_VERSION as c_long) };
    (v > 0).then_some(v)
}

impl Wall {
    /// The ruleset for these rules. A path that is not there is skipped (a person may have no
    /// Music folder). Err when the kernel has no usable Landlock.
    pub fn new(rules: &[Rule]) -> Result<Wall, String> {
        Wall::with(rules, false, false)
    }

    /// As `new`, and with `no_tcp` no TCP port bound or connected to (ABI 4 and later), and with
    /// `own_signals` no signal sent, and no abstract unix socket reached, outside the wall (ABI 6
    /// and later).
    pub fn with(rules: &[Rule], no_tcp: bool, own_signals: bool) -> Result<Wall, String> {
        let abi = abi().ok_or("this kernel has no Landlock")?;
        if abi < 2 {
            return Err(format!("Landlock ABI {abi}: files cannot move between folders"));
        }
        let h = handled(abi);
        let net = if no_tcp && abi >= 4 { NET_BIND_TCP | NET_CONNECT_TCP } else { 0 };
        let scoped = if own_signals && abi >= 6 { SCOPE_SIGNAL | SCOPE_ABSTRACT_UNIX_SOCKET } else { 0 };
        let attr = RulesetAttr { handled_access_fs: h, handled_access_net: net, scoped };
        // the size this kernel knows (an older one refuses fields it does not)
        let size = if abi >= 6 { 24 } else if abi >= 4 { 16 } else { 8 };
        // SAFETY: attr is a valid landlock_ruleset_attr at least the size given
        let fd = unsafe { syscall(SYS_CREATE_RULESET, &attr as *const RulesetAttr as c_long, size as c_long, 0 as c_long) } as c_int;
        if fd < 0 {
            return Err(format!("landlock_create_ruleset: {}", std::io::Error::last_os_error()));
        }
        let wall = Wall { fd, abi };
        for r in rules {
            // opened once, by its name alone, and what it
            // is asked of that very descriptor: a path swapped between a look and the open
            // cannot give a file a folder's rights (PHAI-BOX-01)
            let Some(file) = by_name(&r.path) else { continue };
            let Ok(meta) = file.metadata() else { continue };
            let mut allowed = rights(r.access, h);
            if !meta.is_dir() {
                allowed &= FILE_RIGHTS;
            }
            let attr = PathBeneathAttr { allowed_access: allowed, parent_fd: file.as_raw_fd() };
            // SAFETY: attr is a valid landlock_path_beneath_attr; the fds are ours
            let rc = unsafe { syscall(SYS_ADD_RULE, wall.fd as c_long, RULE_PATH_BENEATH as c_long, &attr as *const PathBeneathAttr as c_long, 0 as c_long) };
            let err = std::io::Error::last_os_error();
            drop(file);
            if rc != 0 {
                return Err(format!("landlock_add_rule {}: {err}", r.path));
            }
        }
        Ok(wall)
    }

    /// Walls this process in (and all it starts); no way back. NO_NEW_PRIVS is set first.
    pub fn restrict_self(&self) -> Result<(), String> {
        // SAFETY: plain system calls on this process
        unsafe {
            if prctl(PR_SET_NO_NEW_PRIVS, 1 as c_long, 0 as c_long, 0 as c_long, 0 as c_long) != 0 {
                return Err(format!("no_new_privs: {}", std::io::Error::last_os_error()));
            }
            if syscall(SYS_RESTRICT_SELF, self.fd as c_long, 0 as c_long) != 0 {
                return Err(format!("landlock_restrict_self: {}", std::io::Error::last_os_error()));
            }
        }
        Ok(())
    }

    /// Puts the wall on `cmd`'s process just before it becomes the program.
    pub fn put_on(&self, cmd: &mut std::process::Command) {
        use std::os::unix::process::CommandExt;
        let fd = self.fd;
        // SAFETY: between fork and exec only two system calls, no allocation, no locks
        unsafe {
            cmd.pre_exec(move || {
                if prctl(PR_SET_NO_NEW_PRIVS, 1 as c_long, 0 as c_long, 0 as c_long, 0 as c_long) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if syscall(SYS_RESTRICT_SELF, fd as c_long, 0 as c_long) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A FIFO nobody writes makes an open in earnest wait for ever; its name is there at once, and nothing is read by it.
    #[test]
    fn a_place_is_named_not_opened() {
        extern "C" {
            fn mkfifo(path: *const c_char, mode: u32) -> c_int;
        }
        let p = std::env::temp_dir().join(format!("phai-box-fifo-{}", std::process::id()));
        let c = CString::new(p.to_str().unwrap()).unwrap();
        // SAFETY: a NUL-ended path
        assert_eq!(unsafe { mkfifo(c.as_ptr(), 0o600) }, 0);
        let (tell, told) = std::sync::mpsc::channel();
        let at = p.to_str().unwrap().to_owned();
        std::thread::spawn(move || tell.send(by_name(&at)));
        let named = told.recv_timeout(std::time::Duration::from_secs(5));
        std::fs::remove_file(&p).unwrap();
        let mut file = named.expect("opened in earnest: it waits for a writer").expect("not found");
        assert_eq!(std::io::Read::read(&mut file, &mut [0; 1]).unwrap_err().raw_os_error(), Some(9), "EBADF: only a name");
    }
}
