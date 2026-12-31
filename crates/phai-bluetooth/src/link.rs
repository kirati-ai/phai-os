//! The sockets and devices HID needs, on Linux, as thin as they can be (every byte layout is
//! `hidp.rs`'s and `uhid.rs`'s, tested on any machine): L2CAP channels (connect without
//! blocking, listen, accept) with their security level, HIDPCONNADD, /dev/uhid, the control
//! socket's peer, and poll(2). libc through `extern "C"`, as the rest of the crate.

use crate::hidp::{self, parse_sockaddr_l2, sockaddr_l2, SOCKADDR_L2_LEN};
use crate::{Address, AddressType};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::io::{AsRawFd, FromRawFd, RawFd};

extern "C" {
    fn socket(domain: i32, kind: i32, proto: i32) -> i32;
    fn bind(fd: i32, addr: *const u8, len: u32) -> i32;
    fn connect(fd: i32, addr: *const u8, len: u32) -> i32;
    fn listen(fd: i32, backlog: i32) -> i32;
    fn accept4(fd: i32, addr: *mut u8, len: *mut u32, flags: i32) -> i32;
    fn getsockname(fd: i32, addr: *mut u8, len: *mut u32) -> i32;
    fn setsockopt(fd: i32, level: i32, name: i32, val: *const u8, len: u32) -> i32;
    fn getsockopt(fd: i32, level: i32, name: i32, val: *mut u8, len: *mut u32) -> i32;
    fn ioctl(fd: i32, req: u64, arg: *mut u8) -> i32;
    fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
    fn umask(mask: u32) -> u32;
    fn geteuid() -> u32;
}

const AF_BLUETOOTH: i32 = 31;
const SOCK_RAW: i32 = 3;
const SOCK_SEQPACKET: i32 = 5;
const SOCK_NONBLOCK: i32 = 0o4000;
const SOCK_CLOEXEC: i32 = 0o2000000;
const BTPROTO_L2CAP: i32 = 0;
const SOL_SOCKET: i32 = 1;
const SO_ERROR: i32 = 4;
const SO_PEERCRED: i32 = 17;
const AF_UNIX: i32 = 1;
const SOL_L2CAP: i32 = 6;
const L2CAP_OPTIONS: i32 = 1;
/// L2CAP's default MTU (Vol 3 Part A 5.1), when the kernel does not say.
const DEFAULT_MTU: usize = 672;
const EINPROGRESS: i32 = 115;
const O_NONBLOCK: i32 = 0o4000;
const O_CLOEXEC: i32 = 0o2000000;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PollFd {
    pub fd: i32,
    pub events: i16,
    pub revents: i16,
}

pub const POLLIN: i16 = 0x01;
pub const POLLOUT: i16 = 0x04;
pub const POLLERR: i16 = 0x08;
pub const POLLHUP: i16 = 0x10;
pub const POLLNVAL: i16 = 0x20;

/// poll(2) on all of `fds`, waiting up to `ms` (-1: for ever). An interruption is no error.
pub fn poll_all(fds: &mut [PollFd], ms: i32) -> io::Result<usize> {
    // SAFETY: `fds` is a valid array of pollfd of its length.
    let r = unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, ms) };
    if r < 0 {
        let e = io::Error::last_os_error();
        return if e.kind() == io::ErrorKind::Interrupted { Ok(0) } else { Err(e) };
    }
    Ok(r as usize)
}

fn check(r: i32) -> io::Result<i32> {
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

/// An L2CAP channel (SOCK_SEQPACKET: one read is one packet).
pub struct L2cap {
    file: File,
}

impl L2cap {
    fn new() -> io::Result<L2cap> {
        // SAFETY: plain socket(2); the descriptor goes straight into a File that closes it.
        let fd = check(unsafe { socket(AF_BLUETOOTH, SOCK_SEQPACKET | SOCK_NONBLOCK | SOCK_CLOEXEC, BTPROTO_L2CAP) })?;
        // SAFETY: a new descriptor nobody else owns.
        Ok(L2cap { file: unsafe { File::from_raw_fd(fd) } })
    }

    pub fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }

    /// BT_SECURITY: the link encrypted (medium) or with an authenticated key (high) before the
    /// channel opens; on an open LE channel, the kernel starts encryption or pairing.
    pub fn set_security(&self, level: u8) -> io::Result<()> {
        let v = [level, 0u8];
        // SAFETY: the kernel reads 2 bytes of `v` (struct bt_security).
        check(unsafe { setsockopt(self.fd(), hidp::SOL_BLUETOOTH, hidp::BT_SECURITY, v.as_ptr(), 2) })?;
        Ok(())
    }

    /// A channel from adapter `local` to `peer` on `psm` (classic) or fixed channel `cid` (LE),
    /// begun without waiting: it is open when poll says writable and [`L2cap::connect_result`] is Ok.
    pub fn connect(local: Address, peer: Address, peer_type: AddressType, psm: u16, cid: u16, security: u8) -> io::Result<L2cap> {
        let s = L2cap::new()?;
        s.set_security(security)?;
        // the adapter chosen by its address; LE binds as LE public (the kernel uses the
        // adapter's own LE address)
        let local_type = if peer_type == AddressType::BrEdr { 0 } else { 1 };
        let src = sockaddr_l2(0, local, cid, local_type);
        // SAFETY: the kernel reads SOCKADDR_L2_LEN bytes of `src`.
        check(unsafe { bind(s.fd(), src.as_ptr(), SOCKADDR_L2_LEN as u32) })?;
        let dst = sockaddr_l2(psm, peer, cid, peer_type as u8);
        // SAFETY: the same for `dst`.
        if unsafe { connect(s.fd(), dst.as_ptr(), SOCKADDR_L2_LEN as u32) } < 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(EINPROGRESS) {
                return Err(e);
            }
        }
        Ok(s)
    }

    /// Whether a connection begun has opened (SO_ERROR).
    pub fn connect_result(&self) -> io::Result<()> {
        let mut v = 0i32;
        let mut len = 4u32;
        // SAFETY: the kernel writes at most `len` (4) bytes into `v`.
        check(unsafe { getsockopt(self.fd(), SOL_SOCKET, SO_ERROR, &mut v as *mut i32 as *mut u8, &mut len) })?;
        if v == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(v))
        }
    }

    /// The longest packet the other side takes (`omtu` of struct l2cap_options).
    pub fn mtu(&self) -> usize {
        let mut v = [0u8; 16];
        let mut len = v.len() as u32;
        // SAFETY: the kernel writes at most `len` bytes into `v`.
        match unsafe { getsockopt(self.fd(), SOL_L2CAP, L2CAP_OPTIONS, v.as_mut_ptr(), &mut len) } {
            0 if len >= 2 => usize::from(u16::from_ne_bytes([v[0], v[1]])),
            _ => DEFAULT_MTU,
        }
    }

    /// A classic channel listened for on `psm` of every adapter.
    pub fn listen(psm: u16, security: u8) -> io::Result<L2cap> {
        let s = L2cap::new()?;
        s.set_security(security)?;
        let src = sockaddr_l2(psm, Address::ANY, 0, 0);
        // SAFETY: the kernel reads SOCKADDR_L2_LEN bytes of `src`.
        check(unsafe { bind(s.fd(), src.as_ptr(), SOCKADDR_L2_LEN as u32) })?;
        // SAFETY: plain listen(2) on our socket.
        check(unsafe { listen(s.fd(), 4) })?;
        Ok(s)
    }

    /// A channel a device opened: it, the device's address and the adapter's. None: none waits.
    pub fn accept(&self) -> io::Result<Option<(L2cap, Address, Address)>> {
        let mut sa = [0u8; 32];
        let mut len = sa.len() as u32;
        // SAFETY: the kernel writes at most `len` bytes into `sa`.
        let fd = unsafe { accept4(self.fd(), sa.as_mut_ptr(), &mut len, SOCK_NONBLOCK | SOCK_CLOEXEC) };
        if fd < 0 {
            let e = io::Error::last_os_error();
            return match e.kind() {
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted => Ok(None),
                _ => Err(e),
            };
        }
        // SAFETY: a new descriptor nobody else owns.
        let s = L2cap { file: unsafe { File::from_raw_fd(fd) } };
        let peer = parse_sockaddr_l2(&sa[..len as usize]).map(|p| p.1).ok_or_else(|| io::Error::other("accept: not an L2CAP address"))?;
        let mut la = [0u8; 32];
        let mut llen = la.len() as u32;
        // SAFETY: as above, for getsockname(2).
        check(unsafe { getsockname(s.fd(), la.as_mut_ptr(), &mut llen) })?;
        let local = parse_sockaddr_l2(&la[..llen as usize]).map(|p| p.1).ok_or_else(|| io::Error::other("accept: no local address"))?;
        Ok(Some((s, peer, local)))
    }

    /// One packet sent. Ok(false): the socket cannot take it now.
    pub fn send(&mut self, p: &[u8]) -> io::Result<bool> {
        match self.file.write(p) {
            Ok(_) => Ok(true),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// One packet read. Ok(None): nothing waits; Err: closed or failed.
    pub fn recv(&mut self, buf: &mut [u8]) -> io::Result<Option<usize>> {
        loop {
            match self.file.read(buf) {
                Ok(0) => return Err(io::Error::other("the channel closed")),
                Ok(n) => return Ok(Some(n)),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }
}

/// HIDPCONNADD: both channels given to the kernel's HID host (it keeps its own hold on them;
/// ours stay open only to see when the session ends).
pub fn hidp_add(ctrl: &L2cap, intr: &L2cap, req: &hidp::ConnAdd) -> io::Result<()> {
    // SAFETY: plain socket(2) into a File.
    let fd = check(unsafe { socket(AF_BLUETOOTH, SOCK_RAW | SOCK_CLOEXEC, hidp::BTPROTO_HIDP) })?;
    // SAFETY: a new descriptor nobody else owns.
    let s = unsafe { File::from_raw_fd(fd) };
    let mut r = req.clone();
    r.ctrl_sock = ctrl.fd();
    r.intr_sock = intr.fd();
    let mut b = r.encode(r.descriptor.as_ptr() as u64, std::mem::size_of::<usize>());
    // SAFETY: `b` is struct hidp_connadd_req as hidp.rs lays it out; its rd_data points into
    // `r.descriptor`, alive and unmoved until the ioctl returns.
    check(unsafe { ioctl(s.as_raw_fd(), hidp::HIDPCONNADD as u64, b.as_mut_ptr()) })?;
    Ok(())
}

/// One /dev/uhid device (closing it destroys the device).
pub struct Uhid {
    file: File,
}

impl Uhid {
    pub fn open() -> io::Result<Uhid> {
        use std::os::unix::fs::OpenOptionsExt;
        let file = std::fs::OpenOptions::new().read(true).write(true).custom_flags(O_NONBLOCK | O_CLOEXEC).open("/dev/uhid")?;
        Ok(Uhid { file })
    }

    pub fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }

    /// One event, whole.
    pub fn write(&mut self, ev: &[u8]) -> io::Result<()> {
        let n = self.file.write(ev)?;
        if n != ev.len() {
            return Err(io::Error::other("uhid: an event written in part"));
        }
        Ok(())
    }

    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<Option<usize>> {
        match self.file.read(buf) {
            Ok(n) => Ok(Some(n)),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// A Unix socket whose packets stay whole (SOCK_SEQPACKET), listened on or accepted: std has none.
pub struct Seq {
    file: File,
}

impl Seq {
    /// Listened on at `path`, its file made with the bits `mode` takes away already gone.
    pub fn listen(path: &std::path::Path, mask: u32) -> io::Result<Seq> {
        use std::os::unix::ffi::OsStrExt;
        let p = path.as_os_str().as_bytes();
        // struct sockaddr_un: the family, then the path and a 0
        if p.len() > 107 || p.contains(&0) {
            return Err(io::Error::other("a socket's path is at most 107 bytes"));
        }
        let mut sa = (AF_UNIX as u16).to_ne_bytes().to_vec();
        sa.extend_from_slice(p);
        sa.push(0);
        // SAFETY: plain socket(2); the descriptor goes straight into a File that closes it.
        let fd = check(unsafe { socket(AF_UNIX, SOCK_SEQPACKET | SOCK_NONBLOCK | SOCK_CLOEXEC, 0) })?;
        // SAFETY: a new descriptor nobody else owns.
        let s = Seq { file: unsafe { File::from_raw_fd(fd) } };
        // SAFETY: the kernel reads `sa.len()` bytes of `sa`.
        with_umask(mask, || check(unsafe { bind(s.fd(), sa.as_ptr(), sa.len() as u32) }))?;
        // SAFETY: plain listen(2) on our socket.
        check(unsafe { listen(s.fd(), 4) })?;
        Ok(s)
    }

    pub fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }

    pub fn accept(&self) -> io::Result<Option<Seq>> {
        // SAFETY: accept4(2) with no address asked for.
        let fd = unsafe { accept4(self.fd(), std::ptr::null_mut(), std::ptr::null_mut(), SOCK_NONBLOCK | SOCK_CLOEXEC) };
        if fd < 0 {
            let e = io::Error::last_os_error();
            return if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) { Ok(None) } else { Err(e) };
        }
        // SAFETY: a new descriptor nobody else owns.
        Ok(Some(Seq { file: unsafe { File::from_raw_fd(fd) } }))
    }

    /// One packet sent; false: it cannot take it now.
    pub fn send(&mut self, p: &[u8]) -> io::Result<bool> {
        match self.file.write(p) {
            Ok(_) => Ok(true),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// One packet read; None: nothing waits; Err: the other side is gone.
    pub fn recv(&mut self, buf: &mut [u8]) -> io::Result<Option<usize>> {
        match self.file.read(buf) {
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => Ok(Some(n)),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// The number of the group `name` in /etc/group; None: no such group.
pub fn group(name: &str) -> Option<u32> {
    let t = std::fs::read_to_string("/etc/group").ok()?;
    t.lines().find_map(|l| {
        let mut f = l.split(':');
        (f.next()? == name).then(|| f.nth(1)?.parse().ok())?
    })
}

/// The uid of the program at the other end of a Unix socket (SO_PEERCRED's struct ucred: pid,
/// uid, gid).
pub fn peer_uid(fd: RawFd) -> Option<u32> {
    let mut c = [0u8; 12];
    let mut len = 12u32;
    // SAFETY: the kernel writes at most `len` bytes into `c`.
    if unsafe { getsockopt(fd, SOL_SOCKET, SO_PEERCRED, c.as_mut_ptr(), &mut len) } < 0 || len < 8 {
        return None;
    }
    Some(u32::from_ne_bytes([c[4], c[5], c[6], c[7]]))
}

pub fn euid() -> u32 {
    // SAFETY: geteuid(2) cannot fail.
    unsafe { geteuid() }
}

/// Runs `f` with the file mode creation mask set to `mask`, put back after.
pub fn with_umask<T>(mask: u32, f: impl FnOnce() -> T) -> T {
    // SAFETY: umask(2) cannot fail.
    let old = unsafe { umask(mask) };
    let r = f();
    // SAFETY: as above.
    unsafe { umask(old) };
    r
}
