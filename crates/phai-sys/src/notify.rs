//! The kernel's inotify(7) by raw calls into the C library (no crate), lifted from phai-smb's
//! watch.rs (CHANGE_NOTIFY) so that ไฟล์ไผ่'s watch on opened folders (share::watch) uses the same.
//! Elsewhere than Linux nothing is watched: `new` gives None.
//!
//! What if: the kernel's queue overflows (IN_Q_OVERFLOW: an event with wd -1, the caller looks
//! again at all it watches), a folder goes (IN_IGNORED: its watch with it), thousands of events at
//! once (read in passes of a 64 KiB buffer until none are left), an event's name not UTF-8 (read
//! lossily: a name is only a hint here, the folder is read again).

use std::path::Path;

pub const IN_MODIFY: u32 = 0x2;
pub const IN_ATTRIB: u32 = 0x4;
pub const IN_CLOSE_WRITE: u32 = 0x8;
pub const IN_MOVED_FROM: u32 = 0x40;
pub const IN_MOVED_TO: u32 = 0x80;
pub const IN_CREATE: u32 = 0x100;
pub const IN_DELETE: u32 = 0x200;
pub const IN_ONLYDIR: u32 = 0x0100_0000;
pub const IN_DONT_FOLLOW: u32 = 0x0200_0000;
pub const IN_EXCL_UNLINK: u32 = 0x0400_0000;
pub const IN_Q_OVERFLOW: u32 = 0x4000;
pub const IN_IGNORED: u32 = 0x8000;
pub const IN_ISDIR: u32 = 0x4000_0000;

/// One event: the watch it came from, what happened, the name in the folder ("" for the folder).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub wd: i32,
    pub mask: u32,
    pub name: String,
}

/// The events in `buf` (struct inotify_event: wd, mask, cookie, len, then len bytes of name
/// ended by NULs); a cut-off last one is left out.
pub fn parse(buf: &[u8]) -> Vec<Event> {
    let mut out = vec![];
    let mut at = 0usize;
    while at + 16 <= buf.len() {
        let wd = i32::from_ne_bytes(buf[at..at + 4].try_into().unwrap());
        let mask = u32::from_ne_bytes(buf[at + 4..at + 8].try_into().unwrap());
        let len = u32::from_ne_bytes(buf[at + 12..at + 16].try_into().unwrap()) as usize;
        let Some(raw) = buf.get(at + 16..at + 16 + len) else { break };
        let name = String::from_utf8_lossy(raw.split(|&b| b == 0).next().unwrap_or(&[])).into_owned();
        at += 16 + len;
        out.push(Event { wd, mask, name });
    }
    out
}

#[cfg(target_os = "linux")]
mod sys {
    extern "C" {
        pub fn inotify_init1(flags: i32) -> i32;
        pub fn inotify_add_watch(fd: i32, path: *const std::os::raw::c_char, mask: u32) -> i32;
        pub fn inotify_rm_watch(fd: i32, wd: i32) -> i32;
        pub fn read(fd: i32, buf: *mut std::ffi::c_void, n: usize) -> isize;
        pub fn close(fd: i32) -> i32;
    }
}

/// An inotify descriptor, closed when dropped.
pub struct Inotify {
    fd: i32,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    blocking: bool,
}

impl Inotify {
    /// A new descriptor; `blocking` false: `read` never waits (IN_NONBLOCK). Always IN_CLOEXEC.
    #[cfg(target_os = "linux")]
    pub fn new(blocking: bool) -> Option<Inotify> {
        let flags = if blocking { 0o2000000 } else { 0o4000 | 0o2000000 };
        // SAFETY: no pointers
        let fd = unsafe { sys::inotify_init1(flags) };
        (fd >= 0).then_some(Inotify { fd, blocking })
    }

    #[cfg(not(target_os = "linux"))]
    pub fn new(_blocking: bool) -> Option<Inotify> {
        None
    }

    pub fn fd(&self) -> i32 {
        self.fd
    }

    /// `path` watched for `mask`; None when the kernel refuses (no right, too many watches, gone).
    #[cfg(target_os = "linux")]
    pub fn add(&self, path: &Path, mask: u32) -> Option<i32> {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        // SAFETY: a NUL-ended path living through the call
        let wd = unsafe { sys::inotify_add_watch(self.fd, c.as_ptr(), mask) };
        (wd >= 0).then_some(wd)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn add(&self, _path: &Path, _mask: u32) -> Option<i32> {
        None
    }

    /// A watch taken away.
    pub fn remove(&self, wd: i32) {
        #[cfg(target_os = "linux")]
        // SAFETY: no pointers
        unsafe {
            sys::inotify_rm_watch(self.fd, wd)
        };
        let _ = wd;
    }

    /// The events the kernel has now (a blocking descriptor: waits for the first).
    #[cfg(target_os = "linux")]
    pub fn read(&self) -> Vec<Event> {
        let mut out = vec![];
        let mut buf = vec![0u8; 65536];
        loop {
            // SAFETY: a buffer of buf.len() bytes
            let n = unsafe { sys::read(self.fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                break;
            }
            out.extend(parse(&buf[..n as usize]));
            // a blocking descriptor: what one read gave (the next would wait)
            if self.blocking {
                break;
            }
        }
        out
    }

    #[cfg(not(target_os = "linux"))]
    pub fn read(&self) -> Vec<Event> {
        vec![]
    }
}

impl Drop for Inotify {
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        // SAFETY: our own descriptor, closed once
        unsafe {
            sys::close(self.fd)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(wd: i32, mask: u32, name: &str, pad: usize) -> Vec<u8> {
        let mut v = vec![];
        v.extend(wd.to_ne_bytes());
        v.extend(mask.to_ne_bytes());
        v.extend(0u32.to_ne_bytes());
        v.extend(((name.len() + pad) as u32).to_ne_bytes());
        v.extend(name.as_bytes());
        v.extend(std::iter::repeat_n(0u8, pad));
        v
    }

    #[test]
    fn events_read_from_the_kernel_s_bytes() {
        let mut b = ev(3, IN_MOVED_TO | IN_ISDIR, "งาน", 3);
        b.extend(ev(-1, IN_Q_OVERFLOW, "", 0));
        b.extend(ev(4, IN_CREATE, "a.txt", 11));
        let e = parse(&b);
        assert_eq!(e.len(), 3);
        assert_eq!((e[0].wd, e[0].name.as_str()), (3, "งาน"));
        assert_eq!((e[1].wd, e[1].mask, e[1].name.as_str()), (-1, IN_Q_OVERFLOW, ""));
        assert_eq!(e[2].name, "a.txt");
        // cut off in the middle: the whole ones only
        assert_eq!(parse(&b[..b.len() - 5]).len(), 2);
        assert!(parse(&[1, 2, 3]).is_empty());
    }
}
