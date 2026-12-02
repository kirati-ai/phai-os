//! The Wayland socket (Linux): a Unix stream socket at `$XDG_RUNTIME_DIR/wayland-0` that carries
//! file descriptors beside the bytes (SCM_RIGHTS, unix(7) and cmsg(3)): shared memory pools and
//! keymaps travel this way. sendmsg/recvmsg are called directly (no `libc` crate); the structures
//! are laid out as the kernel reads them on 64-bit Linux, which musl's match on little-endian
//! machines (x86_64, aarch64): its `int` lengths are followed by zero padding.

use std::io;
use std::os::unix::io::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;

#[repr(C)]
struct IoVec {
    base: *mut u8,
    len: usize,
}

#[repr(C)]
struct MsgHdr {
    name: *mut u8,
    namelen: u32,
    iov: *mut IoVec,
    iovlen: usize,
    control: *mut u8,
    controllen: usize,
    flags: i32,
}

extern "C" {
    fn sendmsg(fd: i32, msg: *const MsgHdr, flags: i32) -> isize;
    fn recvmsg(fd: i32, msg: *mut MsgHdr, flags: i32) -> isize;
    fn close(fd: i32) -> i32;
}

const SOL_SOCKET: i32 = 1;
const SCM_RIGHTS: i32 = 1;
const MSG_CMSG_CLOEXEC: i32 = 0x4000_0000;
const MSG_NOSIGNAL: i32 = 0x4000;
/// The most file descriptors one Wayland message batch carries (libwayland's limit is 28).
pub const MAX_FDS: usize = 28;
/// A control message header: length (8 bytes), level, type; data aligned to 8 (cmsg(3)).
const CMSG_HDR: usize = 16;

fn space(n_fds: usize) -> usize {
    CMSG_HDR + (n_fds * 4).div_ceil(8) * 8
}

/// Sends `bytes` with `fds` beside them; the bytes written.
pub fn send(s: &UnixStream, bytes: &[u8], fds: &[RawFd]) -> io::Result<usize> {
    if fds.len() > MAX_FDS {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "more than 28 file descriptors"));
    }
    let mut control = vec![0u8; if fds.is_empty() { 0 } else { space(fds.len()) }];
    if !fds.is_empty() {
        control[0..8].copy_from_slice(&((CMSG_HDR + fds.len() * 4) as u64).to_ne_bytes());
        control[8..12].copy_from_slice(&SOL_SOCKET.to_ne_bytes());
        control[12..16].copy_from_slice(&SCM_RIGHTS.to_ne_bytes());
        for (i, fd) in fds.iter().enumerate() {
            control[CMSG_HDR + i * 4..CMSG_HDR + i * 4 + 4].copy_from_slice(&fd.to_ne_bytes());
        }
    }
    let mut iov = IoVec { base: bytes.as_ptr() as *mut u8, len: bytes.len() };
    let msg = MsgHdr { name: std::ptr::null_mut(), namelen: 0, iov: &mut iov, iovlen: 1, control: if control.is_empty() { std::ptr::null_mut() } else { control.as_mut_ptr() }, controllen: control.len(), flags: 0 };
    // SAFETY: every pointer in `msg` points into `bytes`, `iov` or `control`, which outlive the
    // call; the kernel only reads them. `s` keeps the descriptor open.
    let n = unsafe { sendmsg(s.as_raw_fd(), &msg, MSG_NOSIGNAL) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(n as usize)
}

/// Receives into `buf`; descriptors that came with the bytes are appended to `fds` (close-on-exec
/// set). `Ok(0)`: the other end closed.
pub fn recv(s: &UnixStream, buf: &mut [u8], fds: &mut Vec<RawFd>) -> io::Result<usize> {
    let mut control = vec![0u8; space(MAX_FDS)];
    let mut iov = IoVec { base: buf.as_mut_ptr(), len: buf.len() };
    let mut msg = MsgHdr { name: std::ptr::null_mut(), namelen: 0, iov: &mut iov, iovlen: 1, control: control.as_mut_ptr(), controllen: control.len(), flags: 0 };
    // SAFETY: the kernel writes at most `buf.len()` bytes into `buf` and at most `control.len()`
    // into `control` (it sets `controllen` to what it wrote); both live through the call.
    let n = unsafe { recvmsg(s.as_raw_fd(), &mut msg, MSG_CMSG_CLOEXEC) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    // walk the control messages the kernel wrote
    let mut at = 0;
    let end = msg.controllen.min(control.len());
    while at + CMSG_HDR <= end {
        let len = u64::from_ne_bytes(control[at..at + 8].try_into().unwrap_or([0; 8])) as usize;
        let level = i32::from_ne_bytes(control[at + 8..at + 12].try_into().unwrap_or([0; 4]));
        let kind = i32::from_ne_bytes(control[at + 12..at + 16].try_into().unwrap_or([0; 4]));
        if len < CMSG_HDR || at + len > end {
            break;
        }
        if level == SOL_SOCKET && kind == SCM_RIGHTS {
            for c in control[at + CMSG_HDR..at + len].chunks_exact(4) {
                fds.push(i32::from_ne_bytes([c[0], c[1], c[2], c[3]]));
            }
        }
        at += len.div_ceil(8) * 8;
    }
    Ok(n as usize)
}

/// Closes a descriptor that came in a message and is not wanted.
pub fn close_fd(fd: RawFd) {
    // SAFETY: closing a descriptor this program owns; errors are of no use here.
    unsafe {
        close(fd);
    }
}

/// The path of display `name` (`wayland-0`) under `$XDG_RUNTIME_DIR`.
pub fn display_path(name: &str) -> Option<std::path::PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(|d| std::path::Path::new(&d).join(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::os::unix::io::FromRawFd;

    #[test]
    fn bytes_and_a_file_descriptor_cross() {
        let (a, b) = UnixStream::pair().unwrap();
        // a file standing in for a shared memory pool
        // read and write: what is read back below goes through the received descriptor
        let mut f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(std::env::temp_dir().join(format!("phai-wl-{}", std::process::id()))).unwrap();
        f.write_all(b"pixels").unwrap();
        let sent = send(&a, b"\x01\x00\x00\x00\x0c\x00\x01\x00abcd", &[f.as_raw_fd()]).unwrap();
        assert_eq!(sent, 12);
        let mut buf = [0u8; 64];
        let mut fds = Vec::new();
        let n = recv(&b, &mut buf, &mut fds).unwrap();
        assert_eq!(&buf[..n], b"\x01\x00\x00\x00\x0c\x00\x01\x00abcd");
        assert_eq!(fds.len(), 1, "one descriptor came");
        assert_ne!(fds[0], f.as_raw_fd(), "a new number in the receiver");
        // SAFETY (test): the descriptor came from recv and nothing else owns it
        let mut g = unsafe { std::fs::File::from_raw_fd(fds[0]) };
        g.seek(SeekFrom::Start(0)).unwrap();
        let mut s = String::new();
        g.read_to_string(&mut s).unwrap();
        assert_eq!(s, "pixels", "the same open file");
    }

    #[test]
    fn many_descriptors_and_none() {
        let (a, b) = UnixStream::pair().unwrap();
        let files: Vec<std::fs::File> = (0..5).map(|_| std::fs::File::open("/dev/null").unwrap()).collect();
        let raw: Vec<RawFd> = files.iter().map(|f| f.as_raw_fd()).collect();
        send(&a, b"x", &raw).unwrap();
        send(&a, b"y", &[]).unwrap();
        let mut buf = [0u8; 8];
        let mut fds = Vec::new();
        recv(&b, &mut buf, &mut fds).unwrap();
        assert_eq!(fds.len(), 5);
        for fd in fds.drain(..) {
            close_fd(fd);
        }
        assert_eq!(recv(&b, &mut buf, &mut fds).unwrap(), 1);
        assert!(fds.is_empty());
        assert!(send(&a, b"z", &vec![raw[0]; 29]).is_err(), "over 28");
        drop(a);
        assert_eq!(recv(&b, &mut buf, &mut fds).unwrap(), 0, "closed");
    }
}
