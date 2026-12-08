//! The sockets of mDNS on Linux: the responder `phaid` runs ([`serve`]) and the asking side
//! ([`browse`], `phai find`).

use crate::{addresses_for, dns, found_in, parse_addresses, query, Found, Responder, GROUP, PORT};
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::os::unix::io::AsRawFd;
use std::time::{Duration, Instant};

extern "C" {
    fn setsockopt(fd: i32, level: i32, name: i32, value: *const u8, len: u32) -> i32;
}

/// Linux's `IPPROTO_IP` and `IP_MULTICAST_IF` (linux/in.h).
const IPPROTO_IP: i32 = 0;
const IP_MULTICAST_IF: i32 = 32;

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

/// Sends `m` to the group from each of `from`.
fn multicast(s: &UdpSocket, m: &dns::Message, from: &[Ipv4Addr]) {
    let bytes = m.to_bytes();
    for &a in from {
        if multicast_from(s, a).is_ok() {
            let _ = s.send_to(&bytes, SocketAddrV4::new(GROUP, PORT));
        }
    }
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
    let s = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, PORT))?;
    s.set_multicast_ttl_v4(255)?; // RFC 6762 11
    s.set_multicast_loop_v4(true)?; // so `phai find` on this machine hears it too
    let mut joined: Vec<Ipv4Addr> = Vec::new();
    let mut mine = Vec::new();
    let refresh = |s: &UdpSocket, joined: &mut Vec<Ipv4Addr>, mine: &mut Vec<(Ipv4Addr, Ipv4Addr, u8)>| {
        *mine = addresses();
        for (ip, _, _) in mine.iter() {
            if !joined.contains(ip) && s.join_multicast_v4(&GROUP, ip).is_ok() {
                joined.push(*ip);
            }
        }
    };
    refresh(&s, &mut joined, &mut mine);
    let ips = |mine: &[(Ipv4Addr, Ipv4Addr, u8)]| mine.iter().map(|(ip, _, _)| *ip).collect::<Vec<_>>();
    let mut buf = vec![0u8; 9000];

    // Probing: three probes 250 ms apart; anyone answering for the name with other data wins it.
    let base = me.host.clone();
    let mut n = 1;
    'probe: loop {
        for _ in 0..3 {
            multicast(&s, &me.probe(&ips(&mine)), &ips(&mine));
            let until = Instant::now() + Duration::from_millis(250);
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                s.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
                let Ok((len, _)) = s.recv_from(&mut buf) else { break };
                if let Ok(m) = dns::parse(&buf[..len]) {
                    if me.conflicts(&m, &ips(&mine)) {
                        n += 1;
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
    let announce = |me: &Responder, mine: &[(Ipv4Addr, Ipv4Addr, u8)]| {
        let m = dns::Message { flags: dns::FLAG_RESPONSE | dns::FLAG_AUTHORITATIVE, answers: me.all_records(&ips(mine)), ..Default::default() };
        // each interface announces its own address
        for &(ip, _, _) in mine {
            let one = dns::Message { answers: m.answers.iter().filter(|r| !matches!(r.data, dns::Data::A(a) if a != ip)).cloned().collect(), ..m.clone() };
            multicast(&s, &one, &[ip]);
        }
    };
    announce(&me, &mine);
    std::thread::sleep(Duration::from_secs(1));
    announce(&me, &mine);
    eprintln!("phaid: answering for {}.local on {:?}", me.host, ips(&mine));

    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    let mut last_refresh = Instant::now();
    let mut recent: Vec<(Instant, Ipv4Addr, Vec<u8>)> = Vec::new();
    loop {
        // two small files in /proc: cheap enough to look every 2 s, so a new address is answered soon
        if last_refresh.elapsed() > Duration::from_secs(2) {
            let before = ips(&mine);
            refresh(&s, &mut joined, &mut mine);
            let mut changed = ips(&mine) != before;
            if let Some(now) = services().filter(|n| *n != me.services) {
                let gone: Vec<crate::Service> = me.services.iter().filter(|s| !now.contains(s)).cloned().collect();
                if !gone.is_empty() {
                    let bye = dns::Message { flags: dns::FLAG_RESPONSE | dns::FLAG_AUTHORITATIVE, answers: me.goodbye(&gone), ..Default::default() };
                    multicast(&s, &bye, &ips(&mine));
                }
                me.services = now;
                changed = true;
            }
            if changed {
                announce(&me, &mine);
            }
            last_refresh = Instant::now();
        }
        let (len, from) = match s.recv_from(&mut buf) {
            Ok(x) => x,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => continue,
            Err(e) => return Err(e),
        };
        let std::net::SocketAddr::V4(from) = from else { continue };
        let Ok(q) = dns::parse(&buf[..len]) else { continue };
        let legacy = from.port() != PORT;
        // A question from a network none of our addresses is on: an address may have just come
        // (DHCP finishing after phaid started), so look again before answering, at most 5 times a second.
        let known = mine.iter().any(|(_, net, bits)| {
            let mask = if *bits == 0 { 0 } else { u32::MAX << (32 - *bits as u32) };
            u32::from(*from.ip()) & mask == u32::from(*net)
        });
        if !known && last_refresh.elapsed() > Duration::from_millis(200) {
            let before = ips(&mine);
            refresh(&s, &mut joined, &mut mine);
            if ips(&mine) != before {
                announce(&me, &mine);
            }
            last_refresh = Instant::now();
        }
        let addrs = addresses_for(&mine, *from.ip());
        let Some(reply) = me.answer(&q, &addrs, legacy) else { continue };
        let bytes = reply.to_bytes();
        if legacy || q.questions.iter().all(|x| x.unicast) {
            let _ = s.send_to(&bytes, from);
            continue;
        }
        // RFC 6762 6: the same answer at most once a second on one network
        recent.retain(|(t, _, _)| t.elapsed() < Duration::from_secs(1));
        for ip in addrs {
            if recent.iter().any(|(_, i, b)| *i == ip && *b == bytes) {
                continue;
            }
            multicast(&s, &reply, &[ip]);
            recent.push((Instant::now(), ip, bytes.clone()));
        }
    }
}

/// Asks the LAN for services of kind `kind` (`_phai._tcp`) and gathers the answers for `wait`.
/// The query goes from a port other than 5353, so responders answer it straight back (6.7).
pub fn browse(kind: &str, wait: Duration) -> io::Result<Vec<Found>> {
    let s = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))?;
    s.set_multicast_loop_v4(true)?;
    let mut q = query(&format!("{kind}.local"), dns::TYPE_PTR);
    q.id = std::process::id() as u16;
    let mine: Vec<Ipv4Addr> = addresses().iter().map(|(ip, _, _)| *ip).collect();
    multicast(&s, &q, &mine);
    let mut out: Vec<Found> = Vec::new();
    let until = Instant::now() + wait;
    let mut buf = vec![0u8; 9000];
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        s.set_read_timeout(Some(left.max(Duration::from_millis(1))))?;
        let Ok((len, _)) = s.recv_from(&mut buf) else { break };
        if let Ok(m) = dns::parse(&buf[..len]) {
            for f in found_in(&m, kind) {
                if !out.iter().any(|o| o.instance == f.instance) {
                    out.push(f);
                }
            }
        }
    }
    Ok(out)
}
