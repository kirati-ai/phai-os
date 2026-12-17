//! A TCP listener with a backlog of the caller's choosing. The standard library's listens with
//! 128 waiting connections at most: a server that thousands connect to at once (a load test of
//! PHS's own server, 2026-12-15: 10,000 keep-alive connections) overflows it, and the rest are
//! refused at the door (os error 10061 on Windows, SYNs dropped on Linux) before the server can
//! even answer them 503.
//!
//! What if:
//! - Linux and the other Unixes: the standard library binds (SO_REUSEADDR as it sets it), then
//!   `listen(2)` is called again with the larger backlog, which these kernels allow on a listening
//!   socket. The kernel caps it at `net.core.somaxconn` (4096 since Linux 5.4, 128 before) without
//!   saying so: [`effective_cap`] reads it, so a server can tell its owner to raise it.
//! - Windows: a second `listen` on a listening socket keeps the first backlog, so the socket is
//!   made here (`WSASocketW` with the flags the standard library uses, bound, `listen` with
//!   `SOMAXCONN_HINT(n)`, which Windows takes between 200 and 65535) and handed to
//!   `TcpListener`. Winsock is started first (`WSAStartup` counts, so this is harmless after the
//!   standard library's own).
//! - the address taken: `AddrInUse`, as the standard library says it, so a caller waiting for
//!   the address goes on waiting.
//! - an address that names a host (`localhost:8080`): each address it resolves to is tried in turn.
//! - a backlog of 0 or less: the standard library's own (128); more than 65535: 65535.

use std::io;
use std::net::{SocketAddr, TcpListener, ToSocketAddrs};

/// The most this asks for.
pub const MOST: u32 = 65535;

/// Binds to `addr` and listens with `backlog` connections waiting at most (see the module).
pub fn bind(addr: impl ToSocketAddrs, backlog: u32) -> io::Result<TcpListener> {
    let mut last = None;
    for a in addr.to_socket_addrs()? {
        match bind_one(a, backlog) {
            Ok(l) => return Ok(l),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the address resolved to nothing")))
}

/// What the system lets a backlog be at most, where it says: Linux's `net.core.somaxconn`.
pub fn effective_cap() -> Option<u32> {
    if cfg!(target_os = "linux") {
        std::fs::read_to_string("/proc/sys/net/core/somaxconn").ok()?.trim().parse().ok()
    } else {
        None
    }
}

fn bind_one(a: SocketAddr, backlog: u32) -> io::Result<TcpListener> {
    if backlog == 0 {
        return TcpListener::bind(a);
    }
    imp::bind_one(a, backlog.min(MOST))
}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::os::fd::AsRawFd;

    pub fn bind_one(a: SocketAddr, backlog: u32) -> io::Result<TcpListener> {
        extern "C" {
            fn listen(fd: i32, backlog: i32) -> i32;
        }
        let l = TcpListener::bind(a)?;
        // SAFETY: listen(2) on the socket `l` owns, which is open and bound.
        if unsafe { listen(l.as_raw_fd(), backlog as i32) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(l)
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::io::FromRawSocket;

    type Socket = usize;
    const INVALID_SOCKET: Socket = !0;
    const AF_INET: i32 = 2;
    const AF_INET6: i32 = 23;
    const SOCK_STREAM: i32 = 1;
    const IPPROTO_TCP: i32 = 6;
    const WSA_FLAG_OVERLAPPED: u32 = 0x01;
    const WSA_FLAG_NO_HANDLE_INHERIT: u32 = 0x80;

    #[repr(C)]
    struct WsaData {
        // WSADATA on 64-bit is 408 bytes; on 32-bit 400: room for both
        _bytes: [u8; 512],
    }

    #[repr(C)]
    struct SockaddrIn {
        family: u16,
        port: [u8; 2],
        addr: [u8; 4],
        zero: [u8; 8],
    }

    #[repr(C)]
    struct SockaddrIn6 {
        family: u16,
        port: [u8; 2],
        flowinfo: u32,
        addr: [u8; 16],
        scope_id: u32,
    }

    #[link(name = "ws2_32")]
    extern "system" {
        fn WSAStartup(version: u16, data: *mut WsaData) -> i32;
        fn WSASocketW(af: i32, ty: i32, protocol: i32, info: *mut u8, group: u32, flags: u32) -> Socket;
        fn bind(s: Socket, name: *const u8, len: i32) -> i32;
        fn listen(s: Socket, backlog: i32) -> i32;
        fn closesocket(s: Socket) -> i32;
        fn WSAGetLastError() -> i32;
    }

    pub fn bind_one(a: SocketAddr, backlog: u32) -> io::Result<TcpListener> {
        let mut data = WsaData { _bytes: [0; 512] };
        // SAFETY: WSAStartup writes at most sizeof(WSADATA) bytes into `data`, which is larger.
        let r = unsafe { WSAStartup(0x0202, &mut data) };
        if r != 0 {
            return Err(io::Error::from_raw_os_error(r));
        }
        let af = if a.is_ipv4() { AF_INET } else { AF_INET6 };
        // SAFETY: plain arguments; no protocol info.
        let s = unsafe { WSASocketW(af, SOCK_STREAM, IPPROTO_TCP, std::ptr::null_mut(), 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT) };
        if s == INVALID_SOCKET {
            // SAFETY: no arguments.
            return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
        }
        let fail = |s: Socket| {
            // SAFETY: no arguments; then the socket made above, closed once.
            let e = io::Error::from_raw_os_error(unsafe { WSAGetLastError() });
            unsafe { closesocket(s) };
            e
        };
        let r = match a {
            SocketAddr::V4(v4) => {
                let sa = SockaddrIn { family: AF_INET as u16, port: v4.port().to_be_bytes(), addr: v4.ip().octets(), zero: [0; 8] };
                // SAFETY: `sa` is a whole sockaddr_in, its length given.
                unsafe { bind(s, &sa as *const SockaddrIn as *const u8, std::mem::size_of::<SockaddrIn>() as i32) }
            }
            SocketAddr::V6(v6) => {
                let sa = SockaddrIn6 { family: AF_INET6 as u16, port: v6.port().to_be_bytes(), flowinfo: v6.flowinfo(), addr: v6.ip().octets(), scope_id: v6.scope_id() };
                // SAFETY: `sa` is a whole sockaddr_in6, its length given.
                unsafe { bind(s, &sa as *const SockaddrIn6 as *const u8, std::mem::size_of::<SockaddrIn6>() as i32) }
            }
        };
        if r != 0 {
            return Err(fail(s));
        }
        // SOMAXCONN_HINT(n) is -n: Windows takes it between 200 and 65535
        // SAFETY: the socket made and bound above.
        if unsafe { listen(s, -(backlog as i32)) } != 0 {
            return Err(fail(s));
        }
        // SAFETY: `s` is an open socket this function made and owns; the listener takes it.
        Ok(unsafe { TcpListener::from_raw_socket(s as u64) })
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    use super::*;
    pub fn bind_one(a: SocketAddr, _backlog: u32) -> io::Result<TcpListener> {
        TcpListener::bind(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpStream;
    use std::time::Duration;

    #[test]
    fn more_wait_than_the_standard_library_lets() {
        // 600 connect while nobody accepts: past 128 the standard library's listener refuses
        // (Windows) or drops them; this one holds them all
        let l = bind("127.0.0.1:0", 4096).unwrap();
        let a = l.local_addr().unwrap();
        let mut held = Vec::new();
        for i in 0..600 {
            match TcpStream::connect_timeout(&a, Duration::from_secs(3)) {
                Ok(s) => held.push(s),
                Err(e) => panic!("connection {i} refused: {e}"),
            }
        }
        // each is there to be taken
        l.set_nonblocking(true).unwrap();
        let mut taken = 0;
        let t = std::time::Instant::now();
        while taken < 600 && t.elapsed() < Duration::from_secs(5) {
            match l.accept() {
                Ok(_) => taken += 1,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(1)),
                Err(e) => panic!("{e}"),
            }
        }
        assert_eq!(taken, 600);
    }

    #[test]
    fn a_taken_address_says_so() {
        let l = bind("127.0.0.1:0", 1024).unwrap();
        let e = bind(l.local_addr().unwrap(), 1024).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AddrInUse, "{e}");
        let v6 = bind("[::1]:0", 1024);
        if let Ok(l6) = v6 {
            assert!(l6.local_addr().unwrap().is_ipv6());
        }
        assert!(bind("127.0.0.1:0", 0).is_ok(), "0: the standard library's own");
    }
}
