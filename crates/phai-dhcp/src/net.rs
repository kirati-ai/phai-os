//! Linux: the socket on port 68, rtnetlink, what /sys says about an interface, /etc/resolv.conf.

use crate::{netlink, Lease, CLIENT_PORT, SERVER_PORT};
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::os::unix::io::FromRawFd;

extern "C" {
    fn socket(domain: i32, kind: i32, proto: i32) -> i32;
    fn setsockopt(fd: i32, level: i32, name: i32, value: *const u8, len: u32) -> i32;
    fn bind(fd: i32, addr: *const u8, len: u32) -> i32;
    fn send(fd: i32, buf: *const u8, len: usize, flags: i32) -> isize;
    fn recv(fd: i32, buf: *mut u8, len: usize, flags: i32) -> isize;
    fn close(fd: i32) -> i32;
}

const AF_INET: i32 = 2;
const AF_NETLINK: i32 = 16;
const SOCK_DGRAM: i32 = 2;
const SOCK_RAW: i32 = 3;
const SOCK_CLOEXEC: i32 = 0o2000000;
const NETLINK_ROUTE: i32 = 0;
const SOL_SOCKET: i32 = 1;
const SO_REUSEADDR: i32 = 2;
const SO_BROADCAST: i32 = 6;
const SO_BINDTODEVICE: i32 = 25;
const SO_RCVTIMEO: i32 = 20;

fn check(r: i32) -> io::Result<i32> {
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

fn opt(fd: i32, name: i32, value: &[u8]) -> io::Result<()> {
    // SAFETY: the kernel reads `value.len()` bytes from `value`, which outlives the call.
    check(unsafe { setsockopt(fd, SOL_SOCKET, name, value.as_ptr(), value.len() as u32) }).map(|_| ())
}

/// UDP port 68 on this interface only (SO_BINDTODEVICE), able to broadcast. Bound before the
/// interface has an address: the server's broadcast answers (flag B, RFC 2131 4.1) still come in.
pub fn dhcp_socket(iface: &str) -> io::Result<UdpSocket> {
    udp_socket(iface, CLIENT_PORT)
}

/// A UDP port on this interface only, able to broadcast: 68 for the client, 67 for the server
/// (whose DISCOVERs come to 255.255.255.255, which a socket bound to 0.0.0.0 hears).
pub fn udp_socket(iface: &str, port: u16) -> io::Result<UdpSocket> {
    // SAFETY: plain socket(2); the descriptor goes into a UdpSocket that closes it.
    let fd = check(unsafe { socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0) })?;
    let one = 1i32.to_ne_bytes();
    let setup = || -> io::Result<()> {
        opt(fd, SO_REUSEADDR, &one)?;
        opt(fd, SO_BROADCAST, &one)?;
        opt(fd, SO_BINDTODEVICE, iface.as_bytes())?;
        // struct sockaddr_in: family, port (network order), 0.0.0.0, zero.
        let mut sa = [0u8; 16];
        sa[0..2].copy_from_slice(&(AF_INET as u16).to_ne_bytes());
        sa[2..4].copy_from_slice(&port.to_be_bytes());
        // SAFETY: the kernel reads 16 bytes of `sa`.
        check(unsafe { bind(fd, sa.as_ptr(), 16) })?;
        Ok(())
    };
    if let Err(e) = setup() {
        // SAFETY: `fd` is ours and not yet owned by anything else.
        unsafe { close(fd) };
        return Err(e);
    }
    // SAFETY: `fd` is a bound UDP socket nobody else owns.
    Ok(unsafe { UdpSocket::from_raw_fd(fd) })
}

pub fn send_to(s: &UdpSocket, b: &[u8], to: Option<Ipv4Addr>) -> io::Result<()> {
    let dst = to.unwrap_or(Ipv4Addr::BROADCAST);
    s.send_to(b, SocketAddrV4::new(dst, SERVER_PORT)).map(|_| ())
}

/// A netlink socket to the kernel's routing (RFC 3549).
pub struct Netlink {
    fd: i32,
    seq: u32,
}

impl Netlink {
    pub fn open() -> io::Result<Netlink> {
        // SAFETY: plain socket(2).
        let fd = check(unsafe { socket(AF_NETLINK, SOCK_RAW | SOCK_CLOEXEC, NETLINK_ROUTE) })?;
        let mut sa = [0u8; 12]; // struct sockaddr_nl: family, pad, pid 0 (the kernel picks), groups 0
        sa[0..2].copy_from_slice(&(AF_NETLINK as u16).to_ne_bytes());
        // SAFETY: the kernel reads 12 bytes of `sa`.
        if let Err(e) = check(unsafe { bind(fd, sa.as_ptr(), 12) }) {
            // SAFETY: ours.
            unsafe { close(fd) };
            return Err(e);
        }
        // Two seconds at most for an answer.
        let mut tv = [0u8; 16];
        tv[0..8].copy_from_slice(&2i64.to_ne_bytes());
        opt(fd, SO_RCVTIMEO, &tv)?;
        Ok(Netlink { fd, seq: 1 })
    }

    /// Sends a request made by `make(seq)` and waits for the kernel's ACK.
    pub fn ask(&mut self, make: impl FnOnce(u32) -> Vec<u8>) -> io::Result<()> {
        self.seq += 1;
        let seq = self.seq;
        let msg = make(seq);
        // SAFETY: the kernel reads `msg.len()` bytes of `msg`.
        if unsafe { send(self.fd, msg.as_ptr(), msg.len(), 0) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0u8; 8192];
        loop {
            // SAFETY: the kernel writes at most `buf.len()` bytes into `buf`.
            let n = unsafe { recv(self.fd, buf.as_mut_ptr(), buf.len(), 0) };
            if n < 0 {
                return Err(io::Error::last_os_error());
            }
            match netlink::ack(&buf[..n as usize], seq) {
                Some(Ok(())) => return Ok(()),
                Some(Err(errno)) => return Err(io::Error::from_raw_os_error(errno)),
                None => continue,
            }
        }
    }
}

impl Drop for Netlink {
    fn drop(&mut self) {
        // SAFETY: the descriptor is ours.
        unsafe { close(self.fd) };
    }
}

fn sys(iface: &str, what: &str) -> io::Result<String> {
    Ok(std::fs::read_to_string(format!("/sys/class/net/{iface}/{what}"))?.trim().to_string())
}

pub fn index(iface: &str) -> io::Result<u32> {
    sys(iface, "ifindex")?.parse().map_err(|_| io::Error::other("ifindex"))
}

pub fn mac(iface: &str) -> io::Result<[u8; 6]> {
    let s = sys(iface, "address")?;
    let mut m = [0u8; 6];
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 6 {
        return Err(io::Error::other(format!("{iface} has no Ethernet address")));
    }
    for (i, p) in parts.iter().enumerate() {
        m[i] = u8::from_str_radix(p, 16).map_err(|_| io::Error::other("address"))?;
    }
    Ok(m)
}

/// The cable is in (or the radio joined): /sys's carrier is 1. An interface that is down reads
/// as an error there, which counts as no carrier.
pub fn carrier(iface: &str) -> bool {
    sys(iface, "carrier").map(|s| s == "1").unwrap_or(false)
}

/// A route's metric for this interface: 200 + its index, as ifupdown's numbers were; Wi-Fi's from
/// 100,000 up, so a cable is always used first when both are there, plugged in later or not (an index only
/// grows as cards come and go, so the gap is wide).
pub fn metric(index: u32, wireless: bool) -> u32 {
    (if wireless { 100_000u32 } else { 200 }).saturating_add(index)
}

/// The interface is a radio: the kernel gives it a `wireless` folder.
pub fn wireless(iface: &str) -> bool {
    std::path::Path::new(&format!("/sys/class/net/{iface}/wireless")).exists()
}

/// Puts a lease on the interface: the address (with its lifetime), then the routes.
pub fn configure(nl: &mut Netlink, index: u32, wireless: bool, l: &Lease, valid: u32) -> io::Result<()> {
    nl.ask(|s| netlink::add_addr(s, index, l.addr, l.prefix, l.broadcast(), valid))?;
    let net = |a: Ipv4Addr| u32::from(a) >> (32 - l.prefix.clamp(1, 32) as u32);
    for r in &l.routes {
        // A router outside the subnet (a /32 lease, RFC 3442 shows these) needs a route to itself first.
        if !r.2.is_unspecified() && net(r.2) != net(l.addr) {
            nl.ask(|s| netlink::route(s, true, index, (r.2, 32, Ipv4Addr::UNSPECIFIED), l.addr, metric(index, wireless)))?;
        }
        nl.ask(|s| netlink::route(s, true, index, *r, l.addr, metric(index, wireless)))?;
    }
    Ok(())
}

/// Takes a lease off; what is already gone is not an error.
pub fn deconfigure(nl: &mut Netlink, index: u32, wireless: bool, l: &Lease) {
    for r in &l.routes {
        let _ = nl.ask(|s| netlink::route(s, false, index, *r, l.addr, metric(index, wireless)));
    }
    let _ = nl.ask(|s| netlink::del_addr(s, index, l.addr, l.prefix));
}

/// /etc/resolv.conf from the lease (resolv.conf(5)), written whole and moved into place.
pub fn write_resolv(iface: &str, l: &Lease) -> io::Result<()> {
    if l.dns.is_empty() {
        return Ok(());
    }
    let mut s = format!("# Written by phai-dhcp from {iface}'s lease\n");
    if let Some(d) = &l.domain {
        s.push_str(&format!("search {d}\n"));
    }
    for d in l.dns.iter().take(3) {
        s.push_str(&format!("nameserver {d}\n"));
    }
    std::fs::write("/etc/resolv.conf.phai-dhcp", s)?;
    std::fs::rename("/etc/resolv.conf.phai-dhcp", "/etc/resolv.conf")
}

extern "C" {
    fn sendto(fd: i32, buf: *const u8, len: usize, flags: i32, addr: *const u8, alen: u32) -> isize;
}

const AF_PACKET: i32 = 17;
pub const ETH_P_IP: u16 = 0x0800;
pub const ETH_P_ARP: u16 = 0x0806;

/// A packet socket (packet(7), SOCK_DGRAM: frames without their Ethernet header) on one
/// interface, for one protocol: IPv4, how DHCP is heard before the interface has an address,
/// or ARP, how the server checks an address is free.
pub struct Packet {
    fd: i32,
    index: u32,
    proto: u16,
}

impl Packet {
    /// IPv4, sending and receiving.
    pub fn open(index: u32) -> io::Result<Packet> {
        Packet::bound(index, ETH_P_IP)
    }

    /// Sending and receiving `proto`.
    pub fn bound(index: u32, proto: u16) -> io::Result<Packet> {
        // SAFETY: plain socket(2); the protocol is in network order.
        let fd = check(unsafe { socket(AF_PACKET, SOCK_DGRAM | SOCK_CLOEXEC, proto.to_be() as i32) })?;
        let p = Packet { fd, index, proto };
        let sa = p.sockaddr(&[0; 6]);
        // SAFETY: the kernel reads the 20 bytes of a struct sockaddr_ll.
        // on failure `p` is dropped, which closes the descriptor
        check(unsafe { bind(fd, sa.as_ptr(), sa.len() as u32) })?;
        Ok(p)
    }

    /// Sending `proto` only: protocol 0 and no bind, so nothing queues on it (a socket that took
    /// every IPv4 packet of the interface would fill with what it never reads).
    pub fn sender(index: u32, proto: u16) -> io::Result<Packet> {
        // SAFETY: plain socket(2).
        let fd = check(unsafe { socket(AF_PACKET, SOCK_DGRAM | SOCK_CLOEXEC, 0) })?;
        Ok(Packet { fd, index, proto })
    }

    /// struct sockaddr_ll: family, protocol (network order), ifindex, hatype, pkttype, halen, addr[8].
    fn sockaddr(&self, mac: &[u8; 6]) -> [u8; 20] {
        let mut sa = [0u8; 20];
        sa[0..2].copy_from_slice(&(AF_PACKET as u16).to_ne_bytes());
        sa[2..4].copy_from_slice(&self.proto.to_be_bytes());
        sa[4..8].copy_from_slice(&(self.index as i32).to_ne_bytes());
        sa[11] = 6;
        sa[12..18].copy_from_slice(mac);
        sa
    }

    /// Sends a packet to every machine on the link (ff:ff:ff:ff:ff:ff).
    pub fn broadcast(&self, packet: &[u8]) -> io::Result<()> {
        self.send(packet, &[0xff; 6])
    }

    /// Sends a packet in a frame to one hardware address: a reply to a client that has no address
    /// yet, which the kernel's own routing could not deliver (RFC 2131 4.1).
    pub fn send(&self, packet: &[u8], mac: &[u8; 6]) -> io::Result<()> {
        let sa = self.sockaddr(mac);
        // SAFETY: the kernel reads `packet` and the 20-byte address.
        let n = unsafe { sendto(self.fd, packet.as_ptr(), packet.len(), 0, sa.as_ptr(), sa.len() as u32) };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// The next IPv4 packet, waiting at most `wait`.
    pub fn recv(&self, buf: &mut [u8], wait: std::time::Duration) -> Option<usize> {
        let mut tv = [0u8; 16];
        tv[0..8].copy_from_slice(&(wait.as_secs() as i64).to_ne_bytes());
        tv[8..16].copy_from_slice(&(wait.subsec_micros().max(1) as i64).to_ne_bytes());
        opt(self.fd, SO_RCVTIMEO, &tv).ok()?;
        // SAFETY: the kernel writes at most `buf.len()` bytes into `buf`.
        let n = unsafe { recv(self.fd, buf.as_mut_ptr(), buf.len(), 0) };
        (n > 0).then_some(n as usize)
    }
}

impl Drop for Packet {
    fn drop(&mut self) {
        // SAFETY: the descriptor is ours.
        unsafe { close(self.fd) };
    }
}

/// Does a machine on the link answer for `target`? An ARP request from this server, then
/// whatever ARP comes back within `wait` (RFC 2131 4.4.1's check before an address is offered).
pub fn arp_in_use(index: u32, mac: &[u8; 6], me: std::net::Ipv4Addr, target: std::net::Ipv4Addr, wait: std::time::Duration) -> io::Result<bool> {
    let p = Packet::bound(index, ETH_P_ARP)?;
    p.broadcast(&crate::server::arp_request(mac, me, target))?;
    let end = std::time::Instant::now() + wait;
    let mut buf = [0u8; 64];
    loop {
        let left = end.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Ok(false);
        }
        if let Some(n) = p.recv(&mut buf, left) {
            if crate::server::arp_sender(&buf[..n]) == Some(target) {
                return Ok(true);
            }
        }
    }
}
