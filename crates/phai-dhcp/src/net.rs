//! Linux: the socket on port 68, rtnetlink, what /sys says about an interface, /etc/resolv.conf.

use crate::client::{resolv, RESOLV_OURS};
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

/// Where a card's routes begin to count: 200, as ifupdown's numbers were; Wi-Fi's 100,000, so a cable is always used
/// first when both are there, plugged in later or not; a network on a USB cable (`usb0`: a phone that shares its
/// internet) 200,000. It costs the person's mobile data, and a stick that only says it is one must not
/// become the way out of a machine that has another.
pub fn rank(iface: &str) -> u32 {
    if on_usb(iface) {
        200_000
    } else if std::path::Path::new(&format!("/sys/class/net/{iface}/wireless")).exists() {
        100_000
    } else {
        200
    }
}

pub fn on_usb(iface: &str) -> bool {
    iface.strip_prefix("usb").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A route's metric: the rank and the kernel's number (it only grows as cards come and go, so the gaps are wide).
pub fn metric(index: u32, rank: u32) -> u32 {
    rank.saturating_add(index)
}

/// Puts a lease on the interface: the address (with its lifetime), then the routes.
pub fn configure(nl: &mut Netlink, index: u32, rank: u32, l: &Lease, valid: u32) -> io::Result<()> {
    nl.ask(|s| netlink::add_addr(s, index, l.addr, l.prefix, l.broadcast(), valid))?;
    let net = |a: Ipv4Addr| u32::from(a) >> (32 - l.prefix.clamp(1, 32) as u32);
    for r in &l.routes {
        // A router outside the subnet (a /32 lease, RFC 3442 shows these) needs a route to itself first.
        if !r.2.is_unspecified() && net(r.2) != net(l.addr) {
            nl.ask(|s| netlink::route(s, true, index, (r.2, 32, Ipv4Addr::UNSPECIFIED), l.addr, metric(index, rank)))?;
        }
        nl.ask(|s| netlink::route(s, true, index, *r, l.addr, metric(index, rank)))?;
    }
    Ok(())
}

/// Takes a lease off; what is already gone is not an error.
pub fn deconfigure(nl: &mut Netlink, index: u32, rank: u32, l: &Lease) {
    for r in &l.routes {
        let _ = nl.ask(|s| netlink::route(s, false, index, *r, l.addr, metric(index, rank)));
    }
    let _ = nl.ask(|s| netlink::del_addr(s, index, l.addr, l.prefix));
}

/// /etc/resolv.conf (resolv.conf(5)) from the leases of the cards that are there, written whole and moved
/// into place. `iface` and its lease: the one just set.
///
/// More than one card has a lease on a machine with a cable, Wi-Fi and a phone on USB. The name servers of the
/// card whose way out is used come first (its route's metric), the others' after them: names are asked where the
/// rest goes, and one card pulled out leaves the others' ([`forget_resolv`]).
pub fn write_resolv(iface: &str, l: &Lease) -> io::Result<()> {
    if l.dns.is_empty() {
        return Ok(());
    }
    let mut all = leases();
    all.retain(|(_, i, _)| i != iface);
    all.push((metric(index(iface)?, rank(iface)), iface.to_string(), l.clone()));
    put_resolv(all)
}

/// A card has no lease any more: a resolv.conf of ours is written again without it. One somebody else wrote stays.
pub fn forget_resolv(iface: &str) -> io::Result<()> {
    if !std::fs::read_to_string("/etc/resolv.conf")?.starts_with(RESOLV_OURS) {
        return Ok(());
    }
    let mut all = leases();
    all.retain(|(_, i, _)| i != iface);
    // with none left the file stays: its servers answer nobody now, and an empty one would mean 127.0.0.1
    if all.is_empty() { Ok(()) } else { put_resolv(all) }
}

fn put_resolv(mut all: Vec<(u32, String, Lease)>) -> io::Result<()> {
    all.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    let Some(s) = resolv(&all.iter().map(|(_, i, l)| (i.as_str(), l)).collect::<Vec<_>>()) else { return Ok(()) };
    // a name of this process's own: two clients may write at once
    let new = format!("/etc/resolv.conf.phai-dhcp.{}", std::process::id());
    std::fs::write(&new, s)?;
    std::fs::rename(&new, "/etc/resolv.conf")
}

/// The leases of the cards that are there and have a client running, each with its route's metric, and the cards
/// with a fixed address and name servers of their own.
fn leases() -> Vec<(u32, String, Lease)> {
    let mut v = Vec::new();
    for e in std::fs::read_dir("/run").into_iter().flatten().flatten().take(4096) {
        let name = e.file_name();
        let Some(i) = name.to_str().and_then(|n| n.strip_prefix("phai-dhcp.")).and_then(|n| n.strip_suffix(".lease")) else { continue };
        let Ok(n) = index(i) else { continue };
        let Some(l) = std::fs::read_to_string(e.path()).ok().and_then(|t| Lease::from_text(&t, 0.0, 0.0)) else { continue };
        v.push((metric(n, rank(i)), i.to_string(), l));
    }
    let file = std::fs::read_to_string("/etc/network/interfaces").unwrap_or_default();
    for s in phai_sys::ifaces::read(&file).into_iter().take(256) {
        let (Some(l), Ok(n)) = (s.way.as_ref().and_then(Lease::fixed), index(&s.card)) else { continue };
        if l.dns.is_empty() {
            continue;
        }
        v.retain(|(_, i, _)| *i != s.card);
        // first when it is the way out (ifupdown's route has metric 0); after the others' when it has no way out
        // or nothing at its other end now
        let far = if l.routes.is_empty() || !carrier(&s.card) { 1_000_000 } else { 0 };
        let near = if rank(&s.card) == 200 { 0 } else { metric(n, rank(&s.card)) };
        v.push((near.saturating_add(far), s.card, l));
    }
    v
}

/// The fixed setting of `iface` in /etc/network/interfaces, None when it has none.
pub fn fixed(iface: &str) -> Option<Lease> {
    let file = std::fs::read_to_string("/etc/network/interfaces").ok()?;
    phai_sys::ifaces::read(&file).into_iter().find(|s| s.card == iface).and_then(|s| s.way.as_ref().and_then(Lease::fixed))
}

/// /etc/resolv.conf from every card as it is set now: after a card was set to a fixed address or taken off one.
pub fn resolv_again() -> io::Result<()> {
    put_resolv(leases())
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
