//! Linux: the batch sent to nf_tables over NETLINK_NETFILTER, and the kernel's answers read.

use crate::nft;
use std::io;

extern "C" {
    fn socket(domain: i32, kind: i32, proto: i32) -> i32;
    fn bind(fd: i32, addr: *const u8, len: u32) -> i32;
    fn send(fd: i32, buf: *const u8, len: usize, flags: i32) -> isize;
    fn recv(fd: i32, buf: *mut u8, len: usize, flags: i32) -> isize;
    fn setsockopt(fd: i32, level: i32, name: i32, value: *const u8, len: u32) -> i32;
    fn close(fd: i32) -> i32;
}

const AF_NETLINK: i32 = 16;
const SOCK_RAW: i32 = 3;
const SOCK_CLOEXEC: i32 = 0o2000000;
const SOL_SOCKET: i32 = 1;
const SO_RCVTIMEO: i32 = 20;
const NLMSG_ERROR: u16 = 2;

/// Sends one batch and waits until every message in `seqs` is acknowledged. The first error the
/// kernel gives back is returned (the kernel then applies nothing of the batch).
pub fn send_batch(batch: &[u8], seqs: &[u32]) -> io::Result<()> {
    // SAFETY: plain socket(2).
    let fd = unsafe { socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, nft::NETLINK_NETFILTER) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let r = (|| {
        let mut sa = [0u8; 12];
        sa[0..2].copy_from_slice(&(AF_NETLINK as u16).to_ne_bytes());
        // SAFETY: the kernel reads the 12 bytes of a struct sockaddr_nl.
        if unsafe { bind(fd, sa.as_ptr(), 12) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut tv = [0u8; 16];
        tv[0..8].copy_from_slice(&3i64.to_ne_bytes());
        // SAFETY: the kernel reads a 16-byte struct timeval.
        unsafe { setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, tv.as_ptr(), 16) };
        // SAFETY: the kernel reads `batch.len()` bytes.
        if unsafe { send(fd, batch.as_ptr(), batch.len(), 0) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut left: Vec<u32> = seqs.to_vec();
        let mut buf = vec![0u8; 65536];
        while !left.is_empty() {
            // SAFETY: the kernel writes at most `buf.len()` bytes.
            let n = unsafe { recv(fd, buf.as_mut_ptr(), buf.len(), 0) };
            if n < 0 {
                return Err(io::Error::last_os_error());
            }
            for (seq, err) in errors(&buf[..n as usize]) {
                if err != 0 {
                    return Err(io::Error::from_raw_os_error(err));
                }
                left.retain(|s| *s != seq);
            }
        }
        Ok(())
    })();
    // SAFETY: ours.
    unsafe { close(fd) };
    r
}

/// The (sequence, errno) of each NLMSG_ERROR in what the kernel sent (0 is an ACK).
pub fn errors(b: &[u8]) -> Vec<(u32, i32)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 20 <= b.len() {
        let len = u32::from_ne_bytes(b[i..i + 4].try_into().unwrap()) as usize;
        let kind = u16::from_ne_bytes(b[i + 4..i + 6].try_into().unwrap());
        let seq = u32::from_ne_bytes(b[i + 8..i + 12].try_into().unwrap());
        if len < 16 {
            break;
        }
        if kind == NLMSG_ERROR {
            out.push((seq, -i32::from_ne_bytes(b[i + 16..i + 20].try_into().unwrap())));
        }
        i += (len + 3) & !3;
    }
    out
}
