//! The sockets of mDNS on Linux: the responder `phaid` runs ([`serve`]) and the asking side
//! ([`browse`], `phai find`); and the IPv6 sockets other discovery (phai-smb's WS-Discovery)
//! shares: [`udp6`], [`tcp6`], [`readable`].
//!
//! The responder listens on IPv4 (224.0.0.251) and IPv6 (FF02::FB on every interface with a
//! link-local address) at once, each a socket of its own (IPv6 only, so neither takes the other's
//! port). A machine whose kernel has no IPv6 answers on IPv4 and tries IPv6 again once a minute.

use crate::{dns, found_in, parse_addresses, query, Found, Here, Responder, GROUP, GROUP6, PORT};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, SocketAddrV6, TcpListener, UdpSocket};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::io::AsRawFd;
use std::time::{Duration, Instant};

#[repr(C)]
struct SockAddrIn6 {
    family: u16,
    port: u16,
    flowinfo: u32,
    addr: [u8; 16],
    scope_id: u32,
}

#[repr(C)]
struct SockAddrIn {
    family: u16,
    port: u16,
    addr: [u8; 4],
    zero: [u8; 8],
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

extern "C" {
    fn setsockopt(fd: i32, level: i32, name: i32, value: *const u8, len: u32) -> i32;
    fn socket(domain: i32, kind: i32, protocol: i32) -> i32;
    /// `addr` a whole sockaddr_in or sockaddr_in6, `len` its size.
    fn bind(fd: i32, addr: *const u8, len: u32) -> i32;
    fn listen(fd: i32, backlog: i32) -> i32;
    fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
}

/// Linux's values (linux/in.h, linux/in6.h, asm-generic/socket.h, bits/socket_type.h): the same
/// on x86_64 and aarch64.
const IPPROTO_IP: i32 = 0;
const IP_MULTICAST_IF: i32 = 32;
const AF_INET: i32 = 2;
const AF_INET6: i32 = 10;
const SOCK_STREAM: i32 = 1;
const SOCK_DGRAM: i32 = 2;
const SOCK_CLOEXEC: i32 = 0o2000000;
const SOL_SOCKET: i32 = 1;
const SO_REUSEADDR: i32 = 2;
const IPPROTO_IPV6: i32 = 41;
const IPV6_MULTICAST_HOPS: i32 = 18;
const IPV6_V6ONLY: i32 = 26;
const POLLIN: i16 = 1;

fn set_int(fd: i32, level: i32, name: i32, value: i32) -> io::Result<()> {
    // SAFETY: the kernel reads 4 bytes (an int) from `value`, alive for the call.
    let r = unsafe { setsockopt(fd, level, name, (&value as *const i32).cast(), 4) };
    if r != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// A socket of `kind` on [::]:`port`, IPv6 only (IPV6_V6ONLY), so an IPv4 socket on the same port
/// lives beside it whatever net.ipv6.bindv6only says.
fn bound6(kind: i32, port: u16) -> io::Result<OwnedFd> {
    // SAFETY: plain system calls; the descriptor is owned at once, so it is closed on every path.
    let fd = unsafe { socket(AF_INET6, kind | SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fd` is a new descriptor no one else owns.
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    set_int(fd, IPPROTO_IPV6, IPV6_V6ONLY, 1)?;
    set_int(fd, SOL_SOCKET, SO_REUSEADDR, 1)?;
    let sa = SockAddrIn6 { family: AF_INET6 as u16, port: port.to_be(), flowinfo: 0, addr: [0; 16], scope_id: 0 };
    // SAFETY: `sa` is a whole sockaddr_in6, alive for the call.
    if unsafe { bind(fd, (&sa as *const SockAddrIn6).cast(), std::mem::size_of::<SockAddrIn6>() as u32) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(owned)
}

/// A UDP socket on 0.0.0.0:`port` that others may share (SO_REUSEADDR): mDNS's port, held by the
/// responder and, for a moment, by [`who_has`] asking from it (RFC 6762 15.1: more than one
/// program on a machine may use 5353; each gets every multicast datagram).
fn udp4_shared(port: u16) -> io::Result<UdpSocket> {
    // SAFETY: plain system calls; the descriptor is owned at once, so it is closed on every path.
    let fd = unsafe { socket(AF_INET, SOCK_DGRAM | SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fd` is a new descriptor no one else owns.
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    set_int(fd, SOL_SOCKET, SO_REUSEADDR, 1)?;
    let sa = SockAddrIn { family: AF_INET as u16, port: port.to_be(), addr: [0; 4], zero: [0; 8] };
    // SAFETY: `sa` is a whole sockaddr_in, alive for the call.
    if unsafe { bind(fd, (&sa as *const SockAddrIn).cast(), std::mem::size_of::<SockAddrIn>() as u32) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(UdpSocket::from(owned))
}

/// Every interface's carrier changes and whether its link is up now, from /sys/class/net (loopback
/// left out, at most 64 interfaces; one that cannot be read is left out): for
/// [`crate::Carriers::step`]. Every interface, not only those with an address: an interface turned
/// off loses its addresses, and must still be known when it comes back.
pub fn carriers() -> Vec<(String, u64, bool)> {
    let Ok(dir) = std::fs::read_dir("/sys/class/net") else { return Vec::new() };
    dir.flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|l| l != "lo")
        .take(64)
        .filter_map(|l| {
            let read = |f: &str| std::fs::read_to_string(format!("/sys/class/net/{l}/{f}")).ok();
            let count = read("carrier_changes")?.trim().parse().ok()?;
            let up = read("carrier").is_some_and(|c| c.trim() == "1");
            Some((l, count, up))
        })
        .collect()
}

/// Joining a group the socket is already in (an interface turned off and on keeps the socket's
/// membership) is joined.
pub fn joined(r: io::Result<()>) -> bool {
    match r {
        Ok(()) => true,
        Err(e) => e.kind() == io::ErrorKind::AddrInUse,
    }
}

/// A UDP socket on [::]:`port`, IPv6 only.
pub fn udp6(port: u16) -> io::Result<UdpSocket> {
    Ok(UdpSocket::from(bound6(SOCK_DGRAM, port)?))
}

/// A TCP listener on [::]:`port`, IPv6 only.
pub fn tcp6(port: u16) -> io::Result<TcpListener> {
    let fd = bound6(SOCK_STREAM, port)?;
    // SAFETY: a plain system call on a descriptor `fd` owns.
    if unsafe { listen(fd.as_raw_fd(), 128) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(TcpListener::from(fd))
}

/// The hop limit of IPv6 multicast sent from `s` (RFC 6762 11 asks 255 of mDNS).
pub fn set_hops6(s: &UdpSocket, hops: i32) -> io::Result<()> {
    set_int(s.as_raw_fd(), IPPROTO_IPV6, IPV6_MULTICAST_HOPS, hops)
}

/// Which of `socks` have something to read, waiting at most `wait` (all false when it ran out).
pub fn readable(socks: &[&UdpSocket], wait: Duration) -> io::Result<Vec<bool>> {
    let mut fds: Vec<PollFd> = socks.iter().map(|s| PollFd { fd: s.as_raw_fd(), events: POLLIN, revents: 0 }).collect();
    let ms = wait.as_millis().min(i32::MAX as u128) as i32;
    // SAFETY: `fds` is a live array of `fds.len()` pollfd records.
    let n = unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, ms) };
    if n < 0 {
        let e = io::Error::last_os_error();
        if e.kind() == io::ErrorKind::Interrupted {
            return Ok(vec![false; socks.len()]);
        }
        return Err(e);
    }
    Ok(fds.iter().map(|f| f.revents != 0).collect())
}

/// Multicast from now on leaves through the interface that holds `addr` (ip(7)), so an answer goes
/// back on the network the question came from.
fn multicast_from(s: &UdpSocket, addr: Ipv4Addr) -> io::Result<()> {
    let octets = addr.octets();
    // SAFETY: the kernel reads 4 bytes (a struct in_addr, network order) from `octets`, which
    // lives for the whole call; `s` keeps the descriptor open.
    let r = unsafe { setsockopt(s.as_raw_fd(), IPPROTO_IP, IP_MULTICAST_IF, octets.as_ptr(), 4) };
    if r != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// This machine's addresses and networks, read now.
pub fn addresses() -> Vec<(Ipv4Addr, Ipv4Addr, u8)> {
    let fib = std::fs::read_to_string("/proc/net/fib_trie").unwrap_or_default();
    let route = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    parse_addresses(&fib, &route)
}

/// This machine's IPv4 and IPv6 addresses with the interface of each, read now (no IPv6 in the
/// kernel: no if_inet6, no IPv6 addresses).
pub fn here() -> Here {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    Here::parse(&read("/proc/net/fib_trie"), &read("/proc/net/route"), &read("/proc/net/if_inet6"))
}

/// Where a multicast message leaves: the IPv4 interface that holds an address, or an IPv6
/// interface by its index.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Via {
    V4(Ipv4Addr),
    V6(u32),
}

/// The responder's two sockets and the groups joined on them.
struct Sockets {
    s4: UdpSocket,
    s6: Option<UdpSocket>,
    /// when IPv6 was last tried, if it is not there
    tried6: Instant,
    joined4: Vec<Ipv4Addr>,
    joined6: Vec<(u32, String)>,
    /// the socket read first next time, so a flood on one family never starves the other
    turn: usize,
}

impl Sockets {
    fn new() -> io::Result<Sockets> {
        // shared, so `who_has` can ask from 5353 beside it
        let s4 = udp4_shared(PORT)?;
        s4.set_multicast_ttl_v4(255)?; // RFC 6762 11
        s4.set_multicast_loop_v4(true)?; // so `phai find` on this machine hears it too
        s4.set_nonblocking(true)?;
        let mut me = Sockets { s4, s6: None, tried6: Instant::now(), joined4: Vec::new(), joined6: Vec::new(), turn: 0 };
        me.open6();
        Ok(me)
    }

    fn open6(&mut self) {
        self.tried6 = Instant::now();
        let s6 = udp6(PORT).and_then(|s| {
            set_hops6(&s, 255)?;
            s.set_multicast_loop_v6(true)?;
            s.set_nonblocking(true)?;
            Ok(s)
        });
        match s6 {
            Ok(s) => self.s6 = Some(s),
            Err(e) => eprintln!("phaid: mDNS on IPv6: {e}; IPv4 only, IPv6 tried again in a minute"),
        }
    }

    /// Joins the groups on every address and interface `here` has, and forgets those gone (an
    /// interface back with a new index is joined again).
    fn join(&mut self, here: &Here) {
        if self.s6.is_none() && self.tried6.elapsed() > Duration::from_secs(60) {
            self.open6();
        }
        for (ip, _, _, _) in &here.v4 {
            if !self.joined4.contains(ip) && joined(self.s4.join_multicast_v4(&GROUP, ip)) {
                self.joined4.push(*ip);
            }
        }
        self.joined4.retain(|j| here.v4.iter().any(|a| a.0 == *j));
        let links = here.links6();
        if let Some(s6) = &self.s6 {
            for l in &links {
                if !self.joined6.contains(l) && joined(s6.join_multicast_v6(&GROUP6, l.0)) {
                    self.joined6.push(l.clone());
                }
            }
        }
        self.joined6.retain(|j| links.contains(j));
    }

    fn send_group(&self, bytes: &[u8], via: Via) {
        match via {
            Via::V4(ip) => {
                if multicast_from(&self.s4, ip).is_ok() {
                    let _ = self.s4.send_to(bytes, SocketAddrV4::new(GROUP, PORT));
                }
            }
            Via::V6(index) => {
                if let Some(s6) = &self.s6 {
                    // FF02::FB is link-local: the scope id says which link
                    let _ = s6.send_to(bytes, SocketAddrV6::new(GROUP6, PORT, 0, index));
                }
            }
        }
    }

    fn send_to(&self, bytes: &[u8], to: SocketAddr) {
        match (to, &self.s6) {
            (SocketAddr::V4(_), _) => {
                let _ = self.s4.send_to(bytes, to);
            }
            (SocketAddr::V6(_), Some(s6)) => {
                let _ = s6.send_to(bytes, to);
            }
            _ => {}
        }
    }

    /// One message from either socket, waiting at most `wait`; None when none came.
    fn recv(&mut self, buf: &mut [u8], wait: Duration) -> io::Result<Option<(usize, SocketAddr)>> {
        let socks: Vec<&UdpSocket> = std::iter::once(&self.s4).chain(self.s6.as_ref()).collect();
        let ready = readable(&socks, wait)?;
        let n = socks.len();
        let Some(i) = (0..n).map(|k| (self.turn + k) % n).find(|&i| ready[i]) else { return Ok(None) };
        self.turn = (i + 1) % n;
        match socks[i].recv_from(buf) {
            Ok(x) => Ok(Some(x)),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(None),
            // an ICMP error queued on the socket (a port unreachable) is not the end of answering
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => Ok(None),
            Err(e) => Err(e),
        }
    }
}

/// Every way out: each IPv4 address, each IPv6 interface.
fn vias(here: &Here) -> Vec<Via> {
    here.v4.iter().map(|a| Via::V4(a.0)).chain(here.links6().into_iter().map(|(i, _)| Via::V6(i))).collect()
}

/// The addresses of the link `via` leaves on (only its own address when its interface is not known).
fn addresses_via(here: &Here, via: Via) -> Vec<IpAddr> {
    let link = match via {
        Via::V4(ip) => here.v4.iter().find(|a| a.0 == ip).map(|a| a.3.clone()).unwrap_or_default(),
        Via::V6(i) => here.links6().into_iter().find(|l| l.0 == i).map(|l| l.1).unwrap_or_default(),
    };
    match (via, here.on_link(&link)) {
        (Via::V4(ip), on) if on.is_empty() => vec![IpAddr::V4(ip)],
        (_, on) => on,
    }
}

/// Probing (RFC 6762 8.1): three probes 250 ms apart on every link; anyone answering for the name
/// with other data wins it, and this machine takes `<host>-2`, `-3`... (9).
/// `base` is the name the machine was given, `n` the number last taken (1: none).
fn probe(socks: &mut Sockets, me: &mut Responder, here: &Here, buf: &mut [u8], base: &str, n: &mut u32) -> io::Result<()> {
    'probe: loop {
        for _ in 0..3 {
            let probe = me.probe(&here.ips()).to_bytes();
            for v in vias(here) {
                socks.send_group(&probe, v);
            }
            let until = Instant::now() + Duration::from_millis(250);
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                let Some((len, _)) = socks.recv(buf, left.max(Duration::from_millis(1)))? else { continue };
                if let Ok(m) = dns::parse(&buf[..len]) {
                    if me.conflicts(&m, &here.ips()) {
                        *n += 1;
                        me.host = format!("{base}-{n}");
                        me.instance = format!("Phai Server {}", me.host);
                        eprintln!("phaid: {base}.local is taken on this network; this machine is {}.local", me.host);
                        continue 'probe;
                    }
                }
            }
        }
        break;
    }
    Ok(())
}

/// Answers for `me` until the process ends: joins the group on every interface (again as
/// addresses come and go), probes the host name and takes `<host>-2`, `-3`... on a conflict
/// (RFC 6762 8.1, 9), announces twice (8.3), then answers each query (6, 6.7).
pub fn serve(me: Responder) -> io::Result<()> {
    serve_watching(me, &|| None)
}

/// [`serve`], and every 2 s `services()` may give the services offered now (None: unchanged): a
/// new one is announced, one gone is said goodbye to (RFC 6762 10.1), as a service is turned on
/// or off while this runs.
pub fn serve_watching(mut me: Responder, services: &dyn Fn() -> Option<Vec<crate::Service>>) -> io::Result<()> {
    let mut socks = Sockets::new()?;
    let mut here = here();
    socks.join(&here);
    let mut buf = vec![0u8; 9000];

    let (base, mut n) = (me.host.clone(), 1);
    probe(&mut socks, &mut me, &here, &mut buf, &base, &mut n)?;
    // each link announces its own addresses, once a link (two IPv4 addresses on one interface
    // announce the same records)
    let announce = |socks: &Sockets, me: &Responder, here: &Here| {
        let mut done: Vec<String> = Vec::new();
        for v in vias(here) {
            if let Via::V4(ip) = v {
                let link = here.v4.iter().find(|a| a.0 == ip).map(|a| a.3.clone()).unwrap_or_default();
                if !link.is_empty() {
                    if done.contains(&link) {
                        continue;
                    }
                    done.push(link);
                }
            }
            let m = dns::Message { flags: dns::FLAG_RESPONSE | dns::FLAG_AUTHORITATIVE, answers: me.all_records(&addresses_via(here, v)), ..Default::default() };
            socks.send_group(&m.to_bytes(), v);
        }
    };
    announce(&socks, &me, &here);
    std::thread::sleep(Duration::from_secs(1));
    announce(&socks, &me, &here);
    eprintln!("phaid: answering for {}.local on {:?}", me.host, here.ips());

    let mut last_refresh = Instant::now();
    let mut recent: Vec<(Instant, Via, Vec<u8>)> = Vec::new();
    let mut carriers = crate::Carriers::default();
    carriers.step(&self::carriers());
    loop {
        // three small files in /proc: cheap enough to look every 2 s, so a new address is answered soon
        if last_refresh.elapsed() > Duration::from_secs(2) {
            let before = here.ips();
            here = self::here();
            socks.join(&here);
            let mut changed = here.ips() != before;
            // a cable plugged in again (perhaps into another network): probe and announce anew
            let back = carriers.step(&self::carriers());
            if !back.is_empty() {
                eprintln!("phaid: {} back on its network: probing {}.local again", back.join(", "), me.host);
                probe(&mut socks, &mut me, &here, &mut buf, &base, &mut n)?;
                changed = true;
            }
            if let Some(now) = services().filter(|n| *n != me.services) {
                let gone: Vec<crate::Service> = me.services.iter().filter(|s| !now.contains(s)).cloned().collect();
                if !gone.is_empty() {
                    let bye = dns::Message { flags: dns::FLAG_RESPONSE | dns::FLAG_AUTHORITATIVE, answers: me.goodbye(&gone), ..Default::default() };
                    for v in vias(&here) {
                        socks.send_group(&bye.to_bytes(), v);
                    }
                }
                me.services = now;
                changed = true;
            }
            if changed {
                announce(&socks, &me, &here);
            }
            last_refresh = Instant::now();
        }
        let Some((len, from)) = socks.recv(&mut buf, Duration::from_secs(2))? else { continue };
        let Ok(q) = dns::parse(&buf[..len]) else { continue };
        let legacy = from.port() != PORT;
        let (peer, scope) = match from {
            SocketAddr::V4(f) => (IpAddr::V4(*f.ip()), 0),
            SocketAddr::V6(f) => (IpAddr::V6(*f.ip()), f.scope_id()),
        };
        // A question from a link none of our addresses is on: an address may have just come
        // (DHCP or SLAAC finishing after phaid started), so look again before answering, at most
        // 5 times a second.
        let mut addrs = here.for_peer(peer, scope);
        if addrs.is_empty() && last_refresh.elapsed() > Duration::from_millis(200) {
            let before = here.ips();
            here = self::here();
            socks.join(&here);
            if here.ips() != before {
                announce(&socks, &me, &here);
            }
            last_refresh = Instant::now();
            addrs = here.for_peer(peer, scope);
        }
        let Some(reply) = me.answer(&q, &addrs, legacy) else { continue };
        let bytes = reply.to_bytes();
        if legacy || q.questions.iter().all(|x| x.unicast) {
            socks.send_to(&bytes, from);
            continue;
        }
        // multicast on the asker's link: from each IPv4 address of its network, or its IPv6 interface
        let out: Vec<Via> = match peer {
            IpAddr::V4(_) => addrs.iter().filter_map(|a| match a {
                IpAddr::V4(ip) => Some(Via::V4(*ip)),
                IpAddr::V6(_) => None,
            }).collect(),
            IpAddr::V6(_) => {
                let link = here.link_of(peer, scope).unwrap_or_default();
                here.links6().into_iter().filter(|l| l.1 == link).map(|l| Via::V6(l.0)).collect()
            }
        };
        // RFC 6762 6: the same answer at most once a second on one link
        recent.retain(|(t, _, _)| t.elapsed() < Duration::from_secs(1));
        for v in out {
            if recent.iter().any(|(_, w, b)| *w == v && *b == bytes) {
                continue;
            }
            if recent.len() >= 256 {
                recent.remove(0); // a flood of different questions: the oldest goes, never without end
            }
            socks.send_group(&bytes, v);
            recent.push((Instant::now(), v, bytes.clone()));
        }
    }
}

/// Sends `m` to the IPv4 group from each of `from`.
fn multicast(s: &UdpSocket, m: &dns::Message, from: &[Ipv4Addr]) {
    let bytes = m.to_bytes();
    for &a in from {
        if multicast_from(s, a).is_ok() {
            let _ = s.send_to(&bytes, SocketAddrV4::new(GROUP, PORT));
        }
    }
}

/// Asks the LAN for services of kind `kind` (`_phai._tcp`) and gathers the answers for `wait`:
/// on IPv4 from each address (224.0.0.251), and on IPv6 on each link (FF02::FB with that link's
/// scope id), so a machine reached only over IPv6 is found too; a machine heard over both is one
/// [`Found`] with both addresses ([`crate::gather`]). The query goes from a port other than 5353,
/// so responders answer it straight back (6.7). A kernel without IPv6: IPv4 alone, as before.
pub fn browse(kind: &str, wait: Duration) -> io::Result<Vec<Found>> {
    let mut out: Vec<Found> = Vec::new();
    ask_lan(&query(&format!("{kind}.local"), dns::TYPE_PTR), wait, |m, link, here| {
        for mut f in found_in(m, kind) {
            f.heard_on(link, here);
            crate::gather(&mut out, f);
        }
    })?;
    Ok(out)
}

/// The addresses machines on the LAN give for `host.local` within `wait` (A and AAAA), this
/// machine's own among them when it answers for that name; at most [`crate::MAX_FOUND`]. Asked
/// before taking a name, so a name another machine has is not taken.
///
/// Asked from port 5353 itself (shared with the responder, [`udp4_shared`]), not from a port of
/// its own as [`browse`] asks: the answers then come multicast to 5353 (RFC 6762 5.2, 6), which a
/// firewall that lets mDNS in lets in. A legacy question's answers come straight back to a port
/// of its own, and a firewall that only keeps state for what it sent (Phai Server's: the query
/// went to the group, the answer comes from a machine) drops them, so the Server heard nobody
/// (found on QEMU, 2026-12-10).
pub fn who_has(host: &str, wait: Duration) -> io::Result<Vec<IpAddr>> {
    let name = format!("{host}.local");
    let mut q = query(&name, dns::TYPE_A);
    q.questions.push(crate::dns::Question { name: crate::dns::Name::new(&name), qtype: dns::TYPE_AAAA, unicast: false });
    let here = here();
    let s4 = udp4_shared(PORT)?;
    s4.set_multicast_ttl_v4(255)?;
    s4.set_multicast_loop_v4(true)?;
    s4.set_nonblocking(true)?;
    let mine: Vec<Ipv4Addr> = here.v4.iter().map(|a| a.0).collect();
    for ip in &mine {
        let _ = s4.join_multicast_v4(&GROUP, ip);
    }
    let links = here.links6();
    let s6 = if links.is_empty() {
        None
    } else {
        udp6(PORT)
            .and_then(|s| {
                set_hops6(&s, 255)?;
                s.set_multicast_loop_v6(true)?;
                s.set_nonblocking(true)?;
                for (index, _) in &links {
                    let _ = s.join_multicast_v6(&GROUP6, *index);
                }
                Ok(s)
            })
            .ok()
    };
    // a multicast question's id is 0 (RFC 6762 18.1)
    multicast(&s4, &q, &mine);
    if let Some(s6) = &s6 {
        let bytes = q.to_bytes();
        for (index, _) in &links {
            let _ = s6.send_to(&bytes, SocketAddrV6::new(GROUP6, PORT, 0, *index));
        }
    }
    let socks: Vec<&UdpSocket> = std::iter::once(&s4).chain(s6.as_ref()).collect();
    let mut out: Vec<IpAddr> = Vec::new();
    hear(&socks, &here, wait, |m, _, _| {
        for ip in crate::addresses_named(m, &name) {
            if !out.contains(&ip) && out.len() < crate::MAX_FOUND {
                out.push(ip);
            }
        }
    })?;
    Ok(out)
}

/// Sends `q` on every IPv4 address and IPv6 link from a port of its own, and gives each answer
/// heard within `wait` to `heard` with the link it came on.
fn ask_lan(q: &dns::Message, wait: Duration, heard: impl FnMut(&dns::Message, &str, &Here)) -> io::Result<()> {
    let here = here();
    let s4 = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))?;
    s4.set_multicast_loop_v4(true)?;
    s4.set_nonblocking(true)?;
    let mut q = q.clone();
    q.id = std::process::id() as u16;
    let mine: Vec<Ipv4Addr> = here.v4.iter().map(|a| a.0).collect();
    multicast(&s4, &q, &mine);
    let links = here.links6();
    let s6 = if links.is_empty() {
        None
    } else {
        udp6(0)
            .and_then(|s| {
                set_hops6(&s, 255)?;
                s.set_multicast_loop_v6(true)?;
                s.set_nonblocking(true)?;
                Ok(s)
            })
            .ok()
    };
    if let Some(s6) = &s6 {
        let bytes = q.to_bytes();
        for (index, _) in &links {
            let _ = s6.send_to(&bytes, SocketAddrV6::new(GROUP6, PORT, 0, *index));
        }
    }
    let socks: Vec<&UdpSocket> = std::iter::once(&s4).chain(s6.as_ref()).collect();
    hear(&socks, &here, wait, heard)
}

/// Every message `socks` receive within `wait`, given to `heard` with the link it came on.
fn hear(socks: &[&UdpSocket], here: &Here, wait: Duration, mut heard: impl FnMut(&dns::Message, &str, &Here)) -> io::Result<()> {
    let until = Instant::now() + wait;
    let mut buf = vec![0u8; 9000];
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        let ready = readable(socks, left.max(Duration::from_millis(1)))?;
        for (s, _) in socks.iter().zip(&ready).filter(|(_, r)| **r) {
            let Ok((len, from)) = s.recv_from(&mut buf) else { continue };
            let Ok(m) = dns::parse(&buf[..len]) else { continue };
            // the link it came in on: a link-local address is reached only through it
            let link = match from {
                SocketAddr::V4(f) => here.link_of(IpAddr::V4(*f.ip()), 0),
                SocketAddr::V6(f) => here.link_of(IpAddr::V6(*f.ip()), f.scope_id()),
            }
            .unwrap_or_default();
            heard(&m, &link, here);
        }
    }
    Ok(())
}
