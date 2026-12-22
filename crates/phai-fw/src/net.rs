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
/// Past the machine's own limit, with CAP_NET_ADMIN (which the rules need anyway).
const SO_SNDBUFFORCE: i32 = 32;
const SO_RCVBUFFORCE: i32 = 33;
const NLMSG_ERROR: u16 = 2;

struct Nl(i32);

impl Drop for Nl {
    fn drop(&mut self) {
        // SAFETY: ours, closed once.
        unsafe { close(self.0) };
    }
}

impl Nl {
    fn open() -> io::Result<Nl> {
        // SAFETY: plain socket(2).
        let fd = unsafe { socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, nft::NETLINK_NETFILTER) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let nl = Nl(fd);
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
        Ok(nl)
    }

    fn room(&self, which: i32, bytes: usize) {
        let n = i32::try_from(bytes).unwrap_or(i32::MAX / 2);
        // SAFETY: the kernel reads the 4 bytes of an int.
        unsafe { setsockopt(self.0, SOL_SOCKET, which, n.to_ne_bytes().as_ptr(), 4) };
    }

    fn send(&self, b: &[u8]) -> io::Result<()> {
        // SAFETY: the kernel reads `b.len()` bytes.
        if unsafe { send(self.0, b.as_ptr(), b.len(), 0) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn recv<'a>(&self, buf: &'a mut [u8]) -> io::Result<&'a [u8]> {
        // SAFETY: the kernel writes at most `buf.len()` bytes.
        let n = unsafe { recv(self.0, buf.as_mut_ptr(), buf.len(), 0) };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(&buf[..n as usize])
    }
}

/// Why a batch did not go in, or may not have.
pub enum Failed {
    /// The kernel took none of it.
    Refused(io::Error),
    /// Sent, and its answer did not come: only the table itself tells.
    Unsure(io::Error),
}

/// Sends one batch and waits for the answer to its last message, `ack`. An error to any other is the
/// whole batch's: the kernel then applies nothing of it.
pub fn send_batch(batch: &[u8], ack: u32) -> Result<(), Failed> {
    let nl = Nl::open().map_err(Failed::Refused)?;
    // a batch is one datagram, and thousands of rules are more than a socket's usual room; where the kernel gives no
    // more, the send itself fails and nothing is changed
    nl.room(SO_SNDBUFFORCE, batch.len() + 4096);
    nl.room(SO_RCVBUFFORCE, 1 << 20);
    nl.send(batch).map_err(Failed::Refused)?;
    let mut buf = vec![0u8; 65536];
    loop {
        for (seq, err) in errors(nl.recv(&mut buf).map_err(Failed::Unsure)?) {
            if err != 0 {
                return Err(Failed::Refused(io::Error::from_raw_os_error(err)));
            }
            if seq == ack {
                return Ok(());
            }
        }
    }
}

/// Table inet `name` as the kernel holds it now. Changed while it was read: read again.
pub fn table(name: &str) -> io::Result<crate::seen::Table> {
    for _ in 0..5 {
        let mut all = Vec::new();
        let mut whole = true;
        for (k, kind) in [nft::NFT_MSG_GETTABLE, nft::NFT_MSG_GETCHAIN, nft::NFT_MSG_GETRULE].into_iter().enumerate() {
            whole &= dump(kind, k as u32 + 1, &mut all)?;
        }
        if whole {
            return Ok(crate::seen::table(name, &all));
        }
    }
    Err(io::Error::other("the rules keep changing while they are read"))
}

/// One kind's messages added to `out`; false when they changed on the way.
fn dump(kind: u16, seq: u32, out: &mut Vec<(u16, Vec<u8>)>) -> io::Result<bool> {
    let nl = Nl::open()?;
    nl.send(&nft::ask_all(kind, seq))?;
    let mut buf = vec![0u8; 65536];
    let mut whole = true;
    loop {
        let (more, same) = crate::seen::dumped(nl.recv(&mut buf)?, out)?;
        whole &= same;
        if !more {
            return Ok(whole);
        }
    }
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
