//! WS-Discovery's sockets on Linux (the messages are `phai_smb::wsd`): UDP 3702 on the group
//! 239.255.255.250 of every IPv4 address this machine has, and HTTP 5357 for the metadata.
//!
//! - Started with phai-smb: Hello from each address, sent twice as SOAP-over-UDP repeats a
//!   multicast message; an address that comes later (DHCP, a cable plugged in) says Hello too.
//! - A Probe or Resolve that is ours: answered to its sender after a random wait of up to 500 ms
//!   (WS-Discovery's APP_MAX_DELAY), the XAddrs the address on the sender's network, sent twice;
//!   each MessageID answered once (`Seen`). At most 64 answers wait at once: a flood is dropped,
//!   never queued without end.
//! - SIGTERM (phai-init stopping the service): Bye from each address, then the process ends.
//! - HTTP: one Get per connection, a body of 64 KB at most, 10 s to send it, 16 connections at once.

use phai_smb::wsd::{self, Asked, Device, Seen};
use std::io::BufReader;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, UdpSocket};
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

/// A message waiting for its time: to `to` (multicast from `via` when it is the group).
struct Pending {
    due: Instant,
    to: SocketAddrV4,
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
    let m2 = me.clone();
    let _ = std::thread::Builder::new().name("wsd-http".into()).spawn(move || loop {
        if let Err(e) = http(&m2) {
            eprintln!("phai-smb: WS-Discovery's metadata on TCP {}: {e}; trying again in 30 s", wsd::HTTP_PORT);
        }
        std::thread::sleep(Duration::from_secs(30));
    });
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

fn udp(me: &Device, rng: fn(&mut [u8])) -> std::io::Result<()> {
    let s = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, wsd::PORT))?;
    // SOAP-over-UDP: multicast stays on the link
    s.set_multicast_ttl_v4(1)?;
    s.set_multicast_loop_v4(false)?;
    let group = Ipv4Addr::from(wsd::GROUP);
    let to_group = SocketAddrV4::new(group, wsd::PORT);
    let number = AtomicU64::new(0);
    let next = || number.fetch_add(1, Ordering::SeqCst) + 1;
    let mut mine: Vec<(Ipv4Addr, Ipv4Addr, u8)> = Vec::new();
    let mut joined: Vec<Ipv4Addr> = Vec::new();
    let mut pending: Vec<Pending> = Vec::new();
    let mut seen = Seen::default();
    let mut looked = Instant::now() - Duration::from_secs(60);
    let mut buf = vec![0u8; wsd::MAX_MESSAGE + 1];
    eprintln!("phai-smb: WS-Discovery as {} on UDP {} and TCP {}", me.address, wsd::PORT, wsd::HTTP_PORT);
    loop {
        if STOP.load(Ordering::SeqCst) {
            // Bye from every address, twice (a repeat is the same message: its MessageID and
            // MessageNumber, SOAP-over-UDP 3.4), then the end
            let byes: Vec<(Ipv4Addr, String)> = mine.iter().map(|(ip, _, _)| (*ip, wsd::bye(me, next(), &message_id(rng)))).collect();
            for round in 0..2 {
                for (ip, text) in &byes {
                    multicast_from(&s, *ip);
                    let _ = s.send_to(text.as_bytes(), to_group);
                }
                if round == 0 {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
            eprintln!("phai-smb: stopping; WS-Discovery said Bye");
            std::process::exit(0);
        }
        // addresses read again every 30 s: a new one joins the group and says Hello
        if looked.elapsed() >= Duration::from_secs(30) {
            looked = Instant::now();
            mine = phai_discover::net::addresses();
            for &(ip, _, _) in &mine {
                if joined.contains(&ip) || s.join_multicast_v4(&group, &ip).is_err() {
                    continue;
                }
                joined.push(ip);
                let hello = wsd::hello(me, next(), &message_id(rng), &wsd::xaddrs(me, ip));
                let now = Instant::now();
                pending.push(Pending { due: now, to: to_group, via: ip, text: hello.clone() });
                pending.push(Pending { due: now + Duration::from_millis(50) + ms(rng, 200), to: to_group, via: ip, text: hello });
            }
            joined.retain(|j| mine.iter().any(|m| m.0 == *j));
        }
        // what is due goes now
        let now = Instant::now();
        let mut i = 0;
        while i < pending.len() {
            if pending[i].due <= now {
                let p = pending.swap_remove(i);
                if p.to.ip().is_multicast() {
                    multicast_from(&s, p.via);
                }
                let _ = s.send_to(p.text.as_bytes(), p.to);
            } else {
                i += 1;
            }
        }
        let wait = pending.iter().map(|p| p.due.saturating_duration_since(now)).min().unwrap_or(Duration::from_secs(1)).clamp(Duration::from_millis(5), Duration::from_secs(1));
        s.set_read_timeout(Some(wait))?;
        let Ok((len, SocketAddr::V4(from))) = s.recv_from(&mut buf) else { continue };
        if len > wsd::MAX_MESSAGE || pending.len() >= 64 {
            continue;
        }
        let Ok(text) = std::str::from_utf8(&buf[..len]) else { continue };
        let Some(a) = wsd::asked(text, me) else { continue };
        let id = match &a {
            Asked::Probe(id) | Asked::Resolve(id) => id.clone(),
        };
        if !seen.first(&id) {
            continue;
        }
        let Some(ip) = ours_for(&mine, *from.ip()) else { continue };
        let x = wsd::xaddrs(me, ip);
        let answer = match a {
            Asked::Probe(_) => wsd::probe_matches(me, next(), &message_id(rng), &id, &x),
            Asked::Resolve(_) => wsd::resolve_matches(me, next(), &message_id(rng), &id, &x),
        };
        let first = Instant::now() + ms(rng, 500);
        pending.push(Pending { due: first, to: from, via: ip, text: answer.clone() });
        pending.push(Pending { due: first + Duration::from_millis(50) + ms(rng, 200), to: from, via: ip, text: answer });
    }
}

fn http(me: &Arc<Device>) -> std::io::Result<()> {
    let l = TcpListener::bind(("0.0.0.0", wsd::HTTP_PORT))?;
    let live = Arc::new(AtomicUsize::new(0));
    for c in l.incoming() {
        let Ok(c) = c else { continue };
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
                let res = match phai_http::read_request(&mut BufReader::new(read), &limits) {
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
    Ok(())
}
