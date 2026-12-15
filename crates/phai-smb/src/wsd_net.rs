//! WS-Discovery's sockets on Linux (the messages are `phai_smb::wsd`): UDP 3702 on the group
//! 239.255.255.250 of every IPv4 address this machine has and on FF02::C of every interface with an
//! IPv6 link-local address (SOAP-over-UDP 2004/09, 3.1), and HTTP 5357 for the metadata on both.
//!
//! - Started with phai-smb: Hello from each IPv4 address and on each IPv6 link, sent twice as
//!   SOAP-over-UDP repeats a multicast message; an address or link that comes later (DHCP, SLAAC)
//!   says Hello too, and so does a link whose cable is plugged in again (its carrier changes
//!   counted: perhaps another network). Addresses and cables are looked at every 5 s. An IPv6
//!   Hello gives every address of its link as XAddrs.
//! - No IPv6 in the kernel: IPv4 alone, IPv6 tried again with the next look at the addresses.
//! - A Probe or Resolve that is ours: answered to its sender after a random wait of up to 500 ms
//!   (WS-Discovery's APP_MAX_DELAY), the XAddrs the address on the sender's network (from IPv6:
//!   every address of the link it came in on, IPv4 first), sent twice;
//!   each MessageID answered once (`Seen`). At most 64 answers wait at once: a flood is dropped,
//!   never queued without end.
//! - SIGTERM (phai-init stopping the service): Bye from each address, then the process ends.
//! - HTTP: one Get per connection, a body of 64 KB at most, 10 s to send it, 16 connections at once.

use phai_smb::wsd::{self, Asked, Device, Seen};
use std::io::BufReader;
use phai_discover::Here;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, TcpListener, UdpSocket};
use std::os::unix::io::AsRawFd;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    fn setsockopt(fd: i32, level: i32, name: i32, value: *const u8, len: u32) -> i32;
}
const SIGTERM: i32 = 15;
const SIGINT: i32 = 2;
/// Linux's IPPROTO_IP and IP_MULTICAST_IF (linux/in.h).
const IPPROTO_IP: i32 = 0;
const IP_MULTICAST_IF: i32 = 32;

extern "C" fn on_signal(_: i32) {
    STOP.store(true, Ordering::SeqCst);
}

/// Multicast leaves through the interface that holds `addr` (ip(7)).
fn multicast_from(s: &UdpSocket, addr: Ipv4Addr) {
    let o = addr.octets();
    // SAFETY: the kernel reads 4 bytes (a struct in_addr) from `o`, alive for the call; `s` keeps
    // the descriptor open.
    unsafe { setsockopt(s.as_raw_fd(), IPPROTO_IP, IP_MULTICAST_IF, o.as_ptr(), 4) };
}

/// SOAP-over-UDP's IPv6 group, link-local (3.1).
const GROUP6: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0xc);

/// A message waiting for its time: to `to` (an IPv4 group: multicast from `via`; an IPv6 group:
/// the link its scope id names).
struct Pending {
    due: Instant,
    to: SocketAddr,
    via: Ipv4Addr,
    text: String,
}

/// A random number of milliseconds below `n`.
fn ms(rng: fn(&mut [u8]), n: u64) -> Duration {
    let mut b = [0u8; 8];
    rng(&mut b);
    Duration::from_millis(u64::from_le_bytes(b) % n.max(1))
}

fn message_id(rng: fn(&mut [u8])) -> String {
    let mut b = [0u8; 16];
    rng(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40; // version 4 (RFC 4122 4.4)
    b[8] = (b[8] & 0x3f) | 0x80;
    wsd::urn(&b)
}

/// The address of ours on `from`'s network, else the first.
fn ours_for(mine: &[(Ipv4Addr, Ipv4Addr, u8)], from: Ipv4Addr) -> Option<Ipv4Addr> {
    let on = |(ip, net, len): &(Ipv4Addr, Ipv4Addr, u8)| {
        let mask = if *len == 0 { 0 } else { u32::MAX << (32 - u32::from((*len).min(32))) };
        (u32::from(from) & mask == u32::from(*net) & mask).then_some(*ip)
    };
    mine.iter().find_map(on).or_else(|| mine.first().map(|m| m.0))
}

/// Starts WS-Discovery on threads of its own; the SIGTERM handler is set here.
pub fn start(me: Device, rng: fn(&mut [u8])) {
    // SAFETY: the handler only stores to an atomic.
    unsafe {
        signal(SIGTERM, on_signal);
        signal(SIGINT, on_signal);
    }
    let me = Arc::new(me);
    for v6 in [false, true] {
        let m2 = me.clone();
        let _ = std::thread::Builder::new().name(if v6 { "wsd-http6" } else { "wsd-http" }.into()).spawn(move || {
            let mut said = String::new();
            loop {
                let l = if v6 { phai_discover::net::tcp6(wsd::HTTP_PORT) } else { TcpListener::bind(("0.0.0.0", wsd::HTTP_PORT)) };
                let e = match l {
                    Ok(l) => http(&m2, l),
                    Err(e) => e,
                };
                // the same trouble said once, not every 30 s (a kernel without IPv6)
                let text = format!("phai-smb: WS-Discovery's metadata on TCP {}{}: {e}; trying again every 30 s", if v6 { "(IPv6) " } else { "" }, wsd::HTTP_PORT);
                if text != said {
                    eprintln!("{text}");
                    said = text;
                }
                std::thread::sleep(Duration::from_secs(30));
            }
        });
    }
    let _ = std::thread::Builder::new().name("wsd".into()).spawn(move || loop {
        if let Err(e) = udp(&me, rng) {
            eprintln!("phai-smb: WS-Discovery on UDP {}: {e}; trying again in 30 s", wsd::PORT);
            // stopped while it could not run: nothing to say Bye on
            for _ in 0..30 {
                if STOP.load(Ordering::SeqCst) {
                    std::process::exit(0);
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    });
}

/// The IPv6 socket on [::]:3702, or why not.
fn open6() -> std::io::Result<UdpSocket> {
    let s = phai_discover::net::udp6(wsd::PORT)?;
    phai_discover::net::set_hops6(&s, 1)?; // SOAP-over-UDP: multicast stays on the link
    s.set_multicast_loop_v6(false)?;
    s.set_nonblocking(true)?;
    Ok(s)
}

fn udp(me: &Device, rng: fn(&mut [u8])) -> std::io::Result<()> {
    let s = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, wsd::PORT))?;
    // SOAP-over-UDP: multicast stays on the link
    s.set_multicast_ttl_v4(1)?;
    s.set_multicast_loop_v4(false)?;
    s.set_nonblocking(true)?;
    let mut s6: Option<UdpSocket> = None;
    let mut said6 = false;
    let group = Ipv4Addr::from(wsd::GROUP);
    let to_group = SocketAddr::V4(SocketAddrV4::new(group, wsd::PORT));
    let to_link = |index: u32| SocketAddr::V6(SocketAddrV6::new(GROUP6, wsd::PORT, 0, index));
    let number = AtomicU64::new(0);
    let next = || number.fetch_add(1, Ordering::SeqCst) + 1;
    let mut here = Here::default();
    let mut joined: Vec<Ipv4Addr> = Vec::new();
    let mut joined6: Vec<(u32, String)> = Vec::new();
    let mut pending: Vec<Pending> = Vec::new();
    let mut seen = Seen::default();
    let mut looked = Instant::now() - Duration::from_secs(60);
    let mut carriers = phai_discover::Carriers::default();
    let mut buf = vec![0u8; wsd::MAX_MESSAGE + 1];
    eprintln!("phai-smb: WS-Discovery as {} on UDP {} and TCP {}", me.address, wsd::PORT, wsd::HTTP_PORT);
    loop {
        if STOP.load(Ordering::SeqCst) {
            // Bye from every address and on every IPv6 link, twice (a repeat is the same message:
            // its MessageID and MessageNumber, SOAP-over-UDP 3.4), then the end
            let mut byes: Vec<(SocketAddr, Ipv4Addr, String)> = joined.iter().map(|ip| (to_group, *ip, wsd::bye(me, next(), &message_id(rng)))).collect();
            byes.extend(joined6.iter().map(|(i, _)| (to_link(*i), Ipv4Addr::UNSPECIFIED, wsd::bye(me, next(), &message_id(rng)))));
            for round in 0..2 {
                for (to, ip, text) in &byes {
                    send(&s, s6.as_ref(), to, *ip, text);
                }
                if round == 0 {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
            eprintln!("phai-smb: stopping; WS-Discovery said Bye");
            std::process::exit(0);
        }
        // addresses and cables looked at every 5 s (sooner when a question came from a link not
        // yet known): a new address joins the group and says Hello, as does a link back
        if looked.elapsed() >= Duration::from_secs(5) {
            looked = Instant::now();
            here = phai_discover::net::here();
            let back = carriers.step(&phai_discover::net::carriers());
            let now = Instant::now();
            let hello = |to: SocketAddr, via: Ipv4Addr, x: String, pending: &mut Vec<Pending>| {
                let text = wsd::hello(me, next(), &message_id(rng), &x);
                pending.push(Pending { due: now, to, via, text: text.clone() });
                pending.push(Pending { due: now + Duration::from_millis(50) + ms(rng, 200), to, via, text });
            };
            for (ip, _, _, link) in &here.v4 {
                if joined.contains(ip) {
                    if !back.contains(link) {
                        continue;
                    }
                } else if phai_discover::net::joined(s.join_multicast_v4(&group, ip)) {
                    joined.push(*ip);
                } else {
                    continue;
                }
                hello(to_group, *ip, wsd::xaddrs(me, &[IpAddr::V4(*ip)]), &mut pending);
            }
            joined.retain(|j| here.v4.iter().any(|m| m.0 == *j));
            if s6.is_none() {
                match open6() {
                    Ok(x) => s6 = Some(x),
                    Err(e) if !said6 => {
                        eprintln!("phai-smb: WS-Discovery on IPv6: {e}; IPv4 only, IPv6 tried again with the addresses");
                        said6 = true;
                    }
                    Err(_) => {}
                }
            }
            let links = here.links6();
            if let Some(s6) = &s6 {
                for l in &links {
                    if joined6.contains(l) {
                        if !back.contains(&l.1) {
                            continue;
                        }
                    } else if phai_discover::net::joined(s6.join_multicast_v6(&GROUP6, l.0)) {
                        joined6.push(l.clone());
                    } else {
                        continue;
                    }
                    hello(to_link(l.0), Ipv4Addr::UNSPECIFIED, wsd::xaddrs(me, &here.on_link(&l.1)), &mut pending);
                }
            }
            joined6.retain(|j| links.contains(j));
        }
        // what is due goes now
        let now = Instant::now();
        let mut i = 0;
        while i < pending.len() {
            if pending[i].due <= now {
                let p = pending.swap_remove(i);
                send(&s, s6.as_ref(), &p.to, p.via, &p.text);
            } else {
                i += 1;
            }
        }
        let wait = pending.iter().map(|p| p.due.saturating_duration_since(now)).min().unwrap_or(Duration::from_secs(1)).clamp(Duration::from_millis(5), Duration::from_secs(1));
        let socks: Vec<&UdpSocket> = std::iter::once(&s).chain(s6.as_ref()).collect();
        let ready = phai_discover::net::readable(&socks, wait)?;
        // one message from each socket that has one, so a flood on one family never starves the other
        for (k, sock) in socks.iter().enumerate() {
            if !ready[k] {
                continue;
            }
            let Ok((len, from)) = sock.recv_from(&mut buf) else { continue };
            if len > wsd::MAX_MESSAGE || pending.len() >= 64 {
                continue;
            }
            let Ok(text) = std::str::from_utf8(&buf[..len]) else { continue };
            let Some(a) = wsd::asked(text, me) else { continue };
            let id = match &a {
                Asked::Probe(id) | Asked::Resolve(id) => id.clone(),
            };
            // where to read more: from IPv4 the address on the asker's network (as before IPv6);
            // from IPv6 every address of the link it came in on
            let (via, x) = match from {
                SocketAddr::V4(f) => {
                    let Some(ip) = ours_for(&here.v4_nets(), *f.ip()) else { continue };
                    (ip, wsd::xaddrs(me, &[IpAddr::V4(ip)]))
                }
                SocketAddr::V6(f) => {
                    let addrs = here.for_peer(IpAddr::V6(*f.ip()), f.scope_id());
                    if addrs.is_empty() {
                        // a link not seen yet (an interface just come up): look again soon; the
                        // asker probes again, and is answered then
                        looked = looked.min(Instant::now() - Duration::from_secs(4));
                        continue;
                    }
                    (Ipv4Addr::UNSPECIFIED, wsd::xaddrs(me, &addrs))
                }
            };
            // each MessageID once: a Probe sent on IPv4 and IPv6 alike is answered on the first
            if !seen.first(&id) {
                continue;
            }
            let answer = match a {
                Asked::Probe(_) => wsd::probe_matches(me, next(), &message_id(rng), &id, &x),
                Asked::Resolve(_) => wsd::resolve_matches(me, next(), &message_id(rng), &id, &x),
            };
            let first = Instant::now() + ms(rng, 500);
            pending.push(Pending { due: first, to: from, via, text: answer.clone() });
            pending.push(Pending { due: first + Duration::from_millis(50) + ms(rng, 200), to: from, via, text: answer });
        }
    }
}

/// Sends `text` to `to`: an IPv4 group from the interface holding `via`; IPv6 on its own socket.
fn send(s: &UdpSocket, s6: Option<&UdpSocket>, to: &SocketAddr, via: Ipv4Addr, text: &str) {
    match to {
        SocketAddr::V4(a) => {
            if a.ip().is_multicast() {
                multicast_from(s, via);
            }
            let _ = s.send_to(text.as_bytes(), to);
        }
        SocketAddr::V6(_) => {
            if let Some(s6) = s6 {
                let _ = s6.send_to(text.as_bytes(), to);
            }
        }
    }
}

/// Answers Gets on `l` until it fails; what it failed with.
fn http(me: &Arc<Device>, l: TcpListener) -> std::io::Error {
    let live = Arc::new(AtomicUsize::new(0));
    for c in l.incoming() {
        let Ok(c) = c else {
            // out of descriptors or memory: a moment's rest, not a busy loop
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        if live.load(Ordering::SeqCst) >= 16 {
            continue;
        }
        let (me, live) = (me.clone(), live.clone());
        live.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            let _ = c.set_read_timeout(Some(Duration::from_secs(10)));
            let _ = c.set_write_timeout(Some(Duration::from_secs(10)));
            if let Ok(read) = c.try_clone() {
                let limits = phai_http::Limits { body: 64 * 1024, ..phai_http::Limits::default() };
                let res = match phai_http::read_request(&mut BufReader::new(phai_http::Within::new(read, Duration::from_secs(10))), &limits) {
                    Ok(Some(req)) if req.method == "POST" => match std::str::from_utf8(&req.body).ok().and_then(|b| wsd::get_request(b, &me)) {
                        Some(id) => phai_http::Response::new(200).with("Content-Type", "application/soap+xml; charset=utf-8").body(wsd::get_response(&me, &message_id(crate::random), &id).into_bytes()),
                        None => phai_http::Response::text(400, "not a WS-Transfer Get for this machine"),
                    },
                    Ok(Some(_)) => phai_http::Response::text(405, "POST a WS-Transfer Get"),
                    _ => phai_http::Response::text(400, "bad request"),
                };
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                let mut w = c;
                let _ = res.with("Connection", "close").write_to(&mut w, now, false);
                let _ = w.shutdown(std::net::Shutdown::Both);
            }
            live.fetch_sub(1, Ordering::SeqCst);
        });
    }
    std::io::Error::other("the listener ended")
}
