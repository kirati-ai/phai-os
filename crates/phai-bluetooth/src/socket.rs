//! The mgmt control channel (mgmt-api.txt, "Overview"): a raw Bluetooth HCI socket
//! (AF_BLUETOOTH 31, BTPROTO_HCI 1) bound to no device (HCI_DEV_NONE 0xffff) on
//! HCI_CHANNEL_CONTROL (3). Each write is one command, each read one event. Without blocking: the
//! caller polls its descriptor.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::io::{AsRawFd, FromRawFd, RawFd};

extern "C" {
    fn socket(domain: i32, kind: i32, proto: i32) -> i32;
    fn bind(fd: i32, addr: *const u8, len: u32) -> i32;
    fn close(fd: i32) -> i32;
    fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

const AF_BLUETOOTH: i32 = 31;
const SOCK_RAW: i32 = 3;
const SOCK_NONBLOCK: i32 = 0o4000;
const SOCK_CLOEXEC: i32 = 0o2000000;
const BTPROTO_HCI: i32 = 1;
const HCI_DEV_NONE: u16 = 0xffff;
const HCI_CHANNEL_CONTROL: u16 = 3;
const POLLIN: i16 = 1;
/// errno: the address family is not supported (a kernel without Bluetooth).
const EAFNOSUPPORT: i32 = 97;
const EPROTONOSUPPORT: i32 = 93;

pub struct Socket {
    file: File,
}

impl Socket {
    /// The control channel. Err with EAFNOSUPPORT: the kernel has no Bluetooth.
    pub fn open() -> io::Result<Socket> {
        // SAFETY: plain socket(2); the descriptor goes into a File that closes it.
        let fd = unsafe { socket(AF_BLUETOOTH, SOCK_RAW | SOCK_CLOEXEC | SOCK_NONBLOCK, BTPROTO_HCI) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // struct sockaddr_hci: family, device, channel (16 bits each, the machine's order).
        let mut sa = [0u8; 6];
        sa[0..2].copy_from_slice(&(AF_BLUETOOTH as u16).to_ne_bytes());
        sa[2..4].copy_from_slice(&HCI_DEV_NONE.to_ne_bytes());
        sa[4..6].copy_from_slice(&HCI_CHANNEL_CONTROL.to_ne_bytes());
        // SAFETY: the kernel reads 6 bytes of `sa`.
        if unsafe { bind(fd, sa.as_ptr(), 6) } < 0 {
            let e = io::Error::last_os_error();
            // SAFETY: `fd` is ours and owned by nothing else.
            unsafe { close(fd) };
            return Err(e);
        }
        // SAFETY: `fd` is a bound socket nobody else owns.
        Ok(Socket { file: unsafe { File::from_raw_fd(fd) } })
    }

    /// Whether an error from [`Socket::open`] means the kernel has no Bluetooth at all.
    pub fn no_bluetooth(e: &io::Error) -> bool {
        matches!(e.raw_os_error(), Some(EAFNOSUPPORT) | Some(EPROTONOSUPPORT))
    }

    pub fn fd(&self) -> RawFd {
        self.file.as_raw_fd()
    }

    /// One packet written. Ok(false): the socket cannot take it now.
    pub fn send(&mut self, p: &[u8]) -> io::Result<bool> {
        match self.file.write(p) {
            Ok(n) if n == p.len() => Ok(true),
            Ok(_) => Err(io::Error::other("mgmt: a command written in part")),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(false),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// One packet read into `buf`. Ok(None): nothing waiting.
    pub fn recv(&mut self, buf: &mut [u8]) -> io::Result<Option<usize>> {
        loop {
            match self.file.read(buf) {
                Ok(0) => return Err(io::Error::other("mgmt: the socket closed")),
                Ok(n) => return Ok(Some(n)),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }

    /// Waits until a packet can be read or `ms` pass (-1: forever). True: one can.
    pub fn wait(&self, ms: i32) -> io::Result<bool> {
        let mut p = PollFd { fd: self.fd(), events: POLLIN, revents: 0 };
        // SAFETY: one valid pollfd.
        let r = unsafe { poll(&mut p, 1, ms) };
        if r < 0 {
            let e = io::Error::last_os_error();
            return if e.kind() == io::ErrorKind::Interrupted { Ok(false) } else { Err(e) };
        }
        Ok(r > 0)
    }
}
