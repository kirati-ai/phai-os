//! What the server asks of Linux beyond the standard library: descriptors it was given on its
//! command line, waiting on many of them, memory files, and System V shared memory. All of this
//! program's `unsafe` is here, each with its reason.

use phai_xserver::shm::{Mem, SysV};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::raw::{c_int, c_ulong, c_void};

/// poll(2)'s struct pollfd.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PollFd {
    pub fd: RawFd,
    pub events: i16,
    pub revents: i16,
}

pub const IN: i16 = 1;
pub const OUT: i16 = 4;
pub const GONE: i16 = 8 | 16 | 32;

extern "C" {
    fn poll(fds: *mut PollFd, n: c_ulong, ms: c_int) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, arg: c_int) -> c_int;
    fn memfd_create(name: *const u8, flags: u32) -> c_int;
    fn geteuid() -> u32;
    fn shmat(id: c_int, at: *const c_void, flags: c_int) -> *mut c_void;
    fn shmdt(at: *const c_void) -> c_int;
    fn shmctl(id: c_int, cmd: c_int, buf: *mut c_void) -> c_int;
}

/// Waits until one of `fds` has something, at most `ms` (-1: for ever).
pub fn wait(fds: &mut [PollFd], ms: i32) -> io::Result<()> {
    // SAFETY: the kernel reads and writes exactly `fds.len()` structures laid out as poll(2) says.
    let n = unsafe { poll(fds.as_mut_ptr(), fds.len() as c_ulong, ms) };
    if n < 0 {
        let e = io::Error::last_os_error();
        fds.iter_mut().for_each(|f| f.revents = 0);
        return if e.kind() == io::ErrorKind::Interrupted { Ok(()) } else { Err(e) };
    }
    Ok(())
}

/// A descriptor named on the command line, now this program's own and closed when it runs another.
pub fn given(fd: RawFd) -> io::Result<OwnedFd> {
    const F_SETFD: c_int = 2;
    const FD_CLOEXEC: c_int = 1;
    // SAFETY: fcntl on a number; one that is not open is an error, not undefined.
    if fd < 3 || unsafe { fcntl(fd, F_SETFD, FD_CLOEXEC) } < 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("descriptor {fd} is not open")));
    }
    // SAFETY: it is open (just checked) and whoever started this program gave it over; `main` takes
    // each number once.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// A descriptor that came beside a message.
pub fn came(fd: RawFd) -> File {
    // SAFETY: recvmsg has just made it for this program, and nothing else knows its number.
    unsafe { File::from_raw_fd(fd) }
}

/// Memory with a descriptor, `size` bytes of zeros (memfd_create(2)).
pub fn memory(size: u64) -> io::Result<File> {
    // SAFETY: a zero-terminated name; MFD_CLOEXEC (1).
    let fd = unsafe { memfd_create(c"phai-xserver".as_ptr().cast(), 1) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let f = came(fd);
    f.set_len(size)?;
    Ok(f)
}

pub struct Shared;

struct Attached {
    at: *mut u8,
    len: u64,
}

impl SysV for Shared {
    fn attach(&self, id: u32, read_only: bool) -> Option<Box<dyn Mem>> {
        const SHM_RDONLY: c_int = 0o10000;
        const IPC_STAT: c_int = 2;
        // the kernel looks at its rights as this program's person: the one who runs the clients
        // SAFETY: a null address lets the kernel choose the place; -1 is its error.
        let at = unsafe { shmat(id as c_int, std::ptr::null(), if read_only { SHM_RDONLY } else { 0 }) };
        if at as isize == -1 {
            return None;
        }
        // struct shmid64_ds of 64-bit Linux (x86_64 and aarch64 alike): 112 bytes, shm_segsz at 48
        let mut st = [0u64; 32];
        // SAFETY: the kernel (or musl) writes the structure, 112 bytes, into 256 aligned to 8.
        let ok = unsafe { shmctl(id as c_int, IPC_STAT, st.as_mut_ptr().cast()) } == 0;
        let a = Attached { at: at.cast(), len: if ok { st[6] } else { 0 } };
        ok.then(|| Box::new(a) as Box<dyn Mem>)
    }
    fn make(&self, size: u64) -> Option<File> {
        memory(size).ok()
    }
}

impl Mem for Attached {
    fn len(&self) -> u64 {
        self.len
    }
    fn read(&self, at: u64, to: &mut [u8]) -> bool {
        if at.checked_add(to.len() as u64).is_none_or(|e| e > self.len) {
            return false;
        }
        // SAFETY: the segment is attached while `self` lives, its size never changes (shmget(2)), and
        // the range was checked. Another program may write it meanwhile: plain bytes are copied out,
        // no reference to the shared memory is ever made, so only the picture can be torn.
        unsafe { std::ptr::copy_nonoverlapping(self.at.add(at as usize), to.as_mut_ptr(), to.len()) };
        true
    }
    fn write(&self, at: u64, from: &[u8]) -> bool {
        if at.checked_add(from.len() as u64).is_none_or(|e| e > self.len) {
            return false;
        }
        // SAFETY: as in `read`; phai_xserver::shm writes only to segments attached for writing.
        unsafe { std::ptr::copy_nonoverlapping(from.as_ptr(), self.at.add(at as usize), from.len()) };
        true
    }
}

impl Drop for Attached {
    fn drop(&mut self) {
        // SAFETY: the address shmat gave, let go once.
        unsafe { shmdt(self.at.cast()) };
    }
}

/// Whose program this is.
pub fn me() -> u32 {
    // SAFETY: no arguments, never fails.
    unsafe { geteuid() }
}

pub fn pollfd(f: &impl AsRawFd, events: i16) -> PollFd {
    PollFd { fd: f.as_raw_fd(), events, revents: 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_segment_read_and_written_within_its_size() {
        extern "C" {
            fn shmget(key: c_int, size: usize, flags: c_int) -> c_int;
        }
        // SAFETY (test): a private segment of one page, marked to go once nothing holds it.
        let id = unsafe { shmget(0, 5000, 0o1600) };
        if id < 0 {
            // Phai Kernel has none (2026-12-30): programs there send their pictures instead
            let e = std::io::Error::last_os_error();
            assert_eq!(e.raw_os_error(), Some(38), "{e}");
            eprintln!("passed over: this kernel has no System V shared memory");
            return;
        }
        let a = Shared.attach(id as u32, false).unwrap();
        let b = Shared.attach(id as u32, true).unwrap();
        // SAFETY (test): marks our own segment to go (IPC_RMID), which reads no buffer.
        unsafe { shmctl(id, 0, std::ptr::null_mut()) };
        assert_eq!(a.len(), 5000);
        assert!(a.write(4996, b"phai") && !a.write(4997, b"phai") && !a.write(u64::MAX, b"p"));
        let mut t = [0; 4];
        assert!(b.read(4996, &mut t) && &t == b"phai" && !b.read(4998, &mut t));
        assert!(Shared.attach(0x7fff_fff0, true).is_none());
    }

    #[test]
    fn descriptors_given() {
        assert!(given(1).is_err() && given(900).is_err());
        let f = memory(10).unwrap();
        assert_eq!(f.metadata().unwrap().len(), 10);
    }
}
