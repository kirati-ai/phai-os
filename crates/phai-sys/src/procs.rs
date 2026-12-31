//! Calls about processes, the machine and its mounts that `std` has no way to say, for the basic commands (`phai-tools`:
//! kill, uname, id, df, mount, sync...). Linux on x86-64 and ARM64.

use std::ffi::{c_char, c_int, c_ulong, CString, OsStr};
use std::fs::File;
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;

extern "C" {
    fn sync();
    fn syncfs(fd: c_int) -> c_int;

    fn raise(sig: c_int) -> c_int;
    fn kill(pid: c_int, sig: c_int) -> c_int;
    fn uname(b: *mut u8) -> c_int;
    fn sethostname(name: *const c_char, len: usize) -> c_int;
    fn setsid() -> c_int;
    fn getuid() -> u32;
    fn geteuid() -> u32;
    fn getgid() -> u32;
    fn getegid() -> u32;
    fn getgroups(n: c_int, list: *mut u32) -> c_int;
    fn ioctl(fd: c_int, req: c_ulong, ...) -> c_int;
    fn statfs(path: *const c_char, b: *mut RawStatfs) -> c_int;
    fn mount(from: *const c_char, at: *const c_char, kind: *const c_char, flags: c_ulong, data: *const c_char) -> c_int;
    fn umount2(at: *const c_char, flags: c_int) -> c_int;
    fn clock_settime(clock: c_int, t: *const crate::at::Time) -> c_int;
    fn nice(by: c_int) -> c_int;
    fn chroot(path: *const c_char) -> c_int;
    fn getpgid(pid: c_int) -> c_int;
    fn setpgid(pid: c_int, group: c_int) -> c_int;
    fn getpriority(which: c_int, who: u32) -> c_int;
    fn setpriority(which: c_int, who: u32, value: c_int) -> c_int;
    fn flock(fd: c_int, how: c_int) -> c_int;
    fn klogctl(what: c_int, b: *mut u8, len: c_int) -> c_int;
}

fn done(r: c_int) -> io::Result<()> {
    if r == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn c(s: &OsStr) -> io::Result<CString> {
    CString::new(s.as_bytes()).map_err(|_| io::Error::from_raw_os_error(22))
}

/// All that is still to be written, written to every disk.
pub fn sync_all() {
    // SAFETY: a call without arguments
    unsafe { sync() }
}

/// All of the file system `f` is on, written to its disk; an error of its disk is told.
pub fn sync_file_system(f: &impl AsRawFd) -> io::Result<()> {
    // SAFETY: an open descriptor
    done(unsafe { syncfs(f.as_raw_fd()) })
}

/// A pipe whose reader has gone ends the program quietly, as every command of a pipeline does (Rust's own start has the
/// signal ignored).
pub fn pipe_ends_it() {
    // SAFETY: SIGPIPE to its default, 0
    unsafe {
        crate::signal::linux::signal(13, 0);
    }
}

/// This signal ignored from here on, by the programs started from here too.
pub fn ignore(sig: i32) {
    // SAFETY: SIG_IGN is 1
    unsafe {
        crate::signal::linux::signal(sig, 1);
    }
}

/// Dead on the spot, nothing put in order: what a power cut leaves. For tests.
pub fn die_now() -> ! {
    // SAFETY: SIGKILL to this process
    unsafe {
        raise(9);
    }
    std::process::abort()
}

/// `pid` as kill(2) has it: 0 this group, -1 everybody, below that a group. Signal 0 only asks if it is there.
pub fn send(pid: i32, sig: i32) -> io::Result<()> {
    // SAFETY: two numbers
    done(unsafe { kill(pid, sig) })
}

pub fn group_of(pid: i32) -> io::Result<i32> {
    // SAFETY: a number
    let r = unsafe { getpgid(pid) };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(r)
}

/// The kernel's name, this machine's, the kernel's release, its version, the processor: uname(2)'s first five.
pub fn names() -> io::Result<[Vec<u8>; 5]> {
    let mut b = [0u8; 65 * 6];
    // SAFETY: `struct utsname` on Linux is six fields of 65 bytes
    done(unsafe { uname(b.as_mut_ptr()) })?;
    Ok(std::array::from_fn(|i| b[i * 65..(i + 1) * 65].split(|&x| x == 0).next().unwrap_or(&[]).to_vec()))
}

pub fn set_host_name(name: &[u8]) -> io::Result<()> {
    // SAFETY: a buffer of the length given
    done(unsafe { sethostname(name.as_ptr().cast(), name.len()) })
}

/// This process the first of a session of its own.
pub fn new_session() -> io::Result<()> {
    // SAFETY: a call without arguments
    if unsafe { setsid() } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// This terminal the one of this process's session.
pub fn take_terminal(f: &impl AsRawFd) -> io::Result<()> {
    // SAFETY: TIOCSCTTY takes a number, 0: not from another session
    done(unsafe { ioctl(f.as_raw_fd(), 0x540E, 0 as c_int) })
}

/// flock(2) on a descriptor given by its number, as a shell hands one over: 1 with others, 2 alone, 8 let go, 4 besides:
/// no waiting.
pub fn lock(fd: i32, how: i32) -> io::Result<()> {
    // SAFETY: two numbers; one that is not open is refused
    done(unsafe { flock(fd, how) })
}

/// Who runs this: the person and the one in effect, the group and the one in effect.
pub fn who() -> (u32, u32, u32, u32) {
    // SAFETY: calls that cannot fail
    unsafe { (getuid(), geteuid(), getgid(), getegid()) }
}

/// The groups this process is in beside its own.
pub fn groups() -> io::Result<Vec<u32>> {
    let mut v = vec![0u32; 65_536];
    // SAFETY: a buffer of the count given (NGROUPS_MAX)
    let n = unsafe { getgroups(v.len() as c_int, v.as_mut_ptr()) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    v.truncate(n as usize);
    Ok(v)
}

/// A terminal's rows and columns; None when it is not one, or does not know.
pub fn terminal(f: &impl AsRawFd) -> Option<(u16, u16)> {
    let mut w = [0u16; 4];
    // SAFETY: TIOCGWINSZ writes a `struct winsize`, four u16
    let r = unsafe { ioctl(f.as_raw_fd(), 0x5413, w.as_mut_ptr()) };
    (r == 0 && w[1] > 0).then_some((w[0], w[1]))
}

#[repr(C)]
#[derive(Default)]
struct RawStatfs {
    kind: i64,
    bsize: i64,
    blocks: u64,
    bfree: u64,
    bavail: u64,
    files: u64,
    ffree: u64,
    fsid: [i32; 2],
    namelen: i64,
    frsize: i64,
    flags: i64,
    spare: [i64; 4],
}

/// What a file system holds, in blocks of `block` bytes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Space {
    /// The file system's magic number.
    pub kind: i64,
    pub block: u64,
    pub fragment: u64,
    pub blocks: u64,
    pub free: u64,
    /// Free for those who are not root.
    pub avail: u64,
    pub files: u64,
    pub files_free: u64,
    pub name_max: u64,
    /// The file system's own number.
    pub id: u64,
}

pub fn space(path: &OsStr) -> io::Result<Space> {
    let p = c(path)?;
    let mut s = RawStatfs::default();
    // SAFETY: a NUL-ended path and a whole `struct statfs` of a 64-bit Linux (asm-generic/statfs.h)
    done(unsafe { statfs(p.as_ptr(), &mut s) })?;
    let n = |v: i64| v.max(0) as u64;
    Ok(Space { kind: s.kind, block: n(s.bsize), fragment: if s.frsize > 0 { n(s.frsize) } else { n(s.bsize) }, blocks: s.blocks, free: s.bfree, avail: s.bavail, files: s.files, files_free: s.ffree, name_max: n(s.namelen), id: u64::from(s.fsid[0] as u32) << 32 | u64::from(s.fsid[1] as u32) })
}

/// mount(2).
pub fn mount_on(from: &OsStr, at: &OsStr, kind: &str, flags: u64, data: &str) -> io::Result<()> {
    let (f, a, k, d) = (c(from)?, c(at)?, c(OsStr::new(kind))?, c(OsStr::new(data))?);
    // SAFETY: NUL-ended strings living through the call
    done(unsafe { mount(f.as_ptr(), a.as_ptr(), k.as_ptr(), flags as c_ulong, d.as_ptr()) })
}

/// umount2(2): flags 1 by force, 2 as soon as nobody uses it, 8 a link not followed.
pub fn unmount(at: &OsStr, flags: i32) -> io::Result<()> {
    let a = c(at)?;
    // SAFETY: a NUL-ended path
    done(unsafe { umount2(a.as_ptr(), flags) })
}

/// The number of a loop device nobody uses now (linux/loop.h); another may take it first.
pub fn free_loop(control: &File) -> io::Result<u32> {
    // SAFETY: LOOP_CTL_GET_FREE takes nothing and answers a number
    let n = unsafe { ioctl(control.as_raw_fd(), 0x4C82) };
    u32::try_from(n).map_err(|_| io::Error::last_os_error())
}

/// `dev`, a loop device, shows `file` from byte `offset` on, and lets go of it by itself when its last user has.
pub fn loop_shows(dev: &File, file: &File, name: &[u8], offset: u64, read_only: bool) -> io::Result<()> {
    // struct loop_config: the file, the block size (0 the usual), struct loop_info64, eight words to come
    let mut b = [0u8; 304];
    b[..4].copy_from_slice(&file.as_raw_fd().to_ne_bytes());
    b[8 + 24..8 + 32].copy_from_slice(&offset.to_ne_bytes());
    let flags = 4 | u32::from(read_only);
    b[8 + 52..8 + 56].copy_from_slice(&flags.to_ne_bytes());
    let n = name.len().min(63);
    b[8 + 56..8 + 56 + n].copy_from_slice(&name[..n]);
    // SAFETY: LOOP_CONFIGURE reads a whole struct loop_config
    let r = done(unsafe { ioctl(dev.as_raw_fd(), 0x4C0A, b.as_ptr()) });
    match r {
        Err(e) if matches!(e.raw_os_error(), Some(22 | 25)) => {}
        r => return r,
    }
    // before Linux 5.8: in two steps
    // SAFETY: LOOP_SET_FD takes a descriptor, LOOP_SET_STATUS64 reads a whole struct loop_info64 (232 bytes)
    unsafe {
        done(ioctl(dev.as_raw_fd(), 0x4C00, file.as_raw_fd()))?;
        let r = done(ioctl(dev.as_raw_fd(), 0x4C04, b[8..].as_ptr()));
        if r.is_err() {
            ioctl(dev.as_raw_fd(), 0x4C01, 0);
        }
        r
    }
}

pub fn loop_lets_go(dev: &File) -> io::Result<()> {
    // SAFETY: LOOP_CLR_FD takes nothing
    done(unsafe { ioctl(dev.as_raw_fd(), 0x4C01, 0) })
}

pub fn set_clock(sec: i64, nsec: u32) -> io::Result<()> {
    let t = crate::at::Time { sec, nsec: i64::from(nsec) };
    // SAFETY: a `struct timespec` of a 64-bit Linux; clock 0 is the one people read
    done(unsafe { clock_settime(0, &t) })
}

/// Less (above 0) or more of the processor's time for this process.
pub fn be_nice(by: i32) {
    // SAFETY: a number; refused, it stays as it was
    unsafe {
        nice(by);
    }
}

/// A process (0), a group (1) or a person (2) as setpriority(2) counts them, and how nice they are: -20 to 19.
pub fn nice_of(which: i32, who: u32) -> io::Result<i32> {
    // -1 is an answer too, so whether it is there is asked of /proc or kill first; the kernel's own -1 for "none" is told
    // from a niceness of -1 by errno, which a call that works leaves alone
    // SAFETY: two numbers; errno is this thread's own
    unsafe {
        *errno() = 0;
        let v = getpriority(which, who);
        if v == -1 && *errno() != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(v)
    }
}

extern "C" {
    // musl's and glibc's name for this thread's errno
    #[link_name = "__errno_location"]
    fn errno() -> *mut c_int;
}

pub fn set_nice(which: i32, who: u32, value: i32) -> io::Result<()> {
    // SAFETY: three numbers
    done(unsafe { setpriority(which, who, value) })
}

/// This process the first of a group of its own.
pub fn own_group() -> io::Result<()> {
    // SAFETY: two numbers
    done(unsafe { setpgid(0, 0) })
}

/// What the kernel has said, the last of it; `clear`: and forgotten after.
pub fn kernel_said(clear: bool) -> io::Result<Vec<u8>> {
    // SAFETY: SYSLOG_ACTION_SIZE_BUFFER, 10, takes no buffer
    let n = unsafe { klogctl(10, std::ptr::null_mut(), 0) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut b = vec![0u8; (n as usize).clamp(4096, 64 << 20)];
    // SAFETY: a buffer of the length given; 3 reads all, 4 reads all and clears
    let n = unsafe { klogctl(if clear { 4 } else { 3 }, b.as_mut_ptr(), b.len() as c_int) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    b.truncate(n as usize);
    Ok(b)
}

/// klogctl's other calls without a buffer: 5 clear, 6 nothing on the console, 7 again, 8 the level given.
pub fn kernel_log(what: i32, value: i32) -> io::Result<()> {
    // SAFETY: no buffer is read or written by these
    if !matches!(what, 5..=8) || unsafe { klogctl(what, std::ptr::null_mut(), value) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn root_at(path: &OsStr) -> io::Result<()> {
    let p = c(path)?;
    // SAFETY: a NUL-ended path
    done(unsafe { chroot(p.as_ptr()) })?;
    std::env::set_current_dir("/")
}

/// A file opened twice over: the descriptor as a File of its own.
pub fn again(f: &impl std::os::fd::AsFd) -> io::Result<File> {
    Ok(File::from(f.as_fd().try_clone_to_owned()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_machine_says() {
        let n = names().unwrap();
        assert_eq!(n[0], b"Linux");
        assert!(!n[2].is_empty() && !n[4].is_empty());
        assert!(send(std::process::id() as i32, 0).is_ok());
        assert_eq!(send(i32::MAX - 3, 0).unwrap_err().raw_os_error(), Some(3));
        let s = space(OsStr::new("/")).unwrap();
        assert!(s.block >= 512 && s.name_max >= 255, "{s:?}");
        assert!(groups().unwrap().len() < 65_536);
        assert!(terminal(&File::open("/proc/self/stat").unwrap()).is_none());
    }
}
