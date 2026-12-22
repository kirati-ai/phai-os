//! `phai-ntp`: Phai's clock (in place of chrony).
//!
//!   phai-ntp query HOST...      ask each server once; prints offset, delay, stratum (changes nothing)
//!   phai-ntp run [--conf FILE]  keep this machine's clock, and answer the office if the file says so
//!   phai-ntp once [--conf FILE] set the clock once and end (at boot, before services start)
//!   phai-ntp status             what the running phai-ntp knows (from /run/phai-ntp/status)
//!
//! `run` and `once` start as root, take port 123 (when the file says `serve on`), then become the
//! user `phai-ntp` keeping CAP_SYS_TIME alone (phai_sys::account; the user made when it is not
//! there): the clock is all they may change. Port 123 is bound once on 0.0.0.0 and [::], which
//! follow the LAN's addresses, so nothing is kept for binding again. If the drop fails they do not
//! run: the clock is never kept by a root that could do anything else.

use phai_ntp::{answer, pick_addresses, random_stamp, refid_for, sample, select, Candidate, Filter, Packet, Reject, Stamp, System, PORT, STEP};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::process::ExitCode;
use std::time::{Duration, Instant};

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const RUN_DIR: &str = "/run/phai-ntp";
const STATUS: &str = "/run/phai-ntp/status";
/// Where an older phai-ntp (root's) wrote its status.
#[cfg(target_os = "linux")]
const OLD_STATUS: &str = "/run/phai-ntp.status";
/// The user `run` and `once` become.
#[cfg(target_os = "linux")]
const USER: &str = "phai-ntp";
/// Our clock's precision, log2 s: Linux's clock reads in nanoseconds, its true grain ~1 µs.
const PRECISION: i8 = -20;
const MINPOLL: i8 = 6;
const MAXPOLL: i8 = 10;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let conf_path = args.iter().position(|a| a == "--conf").and_then(|i| args.get(i + 1)).cloned();
    let r = match args.first().map(String::as_str) {
        Some("query") if args.len() > 1 => query(&args[1..]),
        Some("run") => run(conf_path, false),
        Some("once") => run(conf_path, true),
        Some("status") => match std::fs::read_to_string(STATUS) {
            Ok(s) => {
                print!("{s}");
                Ok(())
            }
            Err(_) => Err(format!("phai-ntp is not running (no {STATUS})")),
        },
        _ => {
            eprintln!("usage: phai-ntp query HOST... | run [--conf FILE] | once [--conf FILE] | status");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-ntp: {e}");
            ExitCode::FAILURE
        }
    }
}

/// One server we ask.
struct Peer {
    name: String,
    addr: SocketAddr,
    /// The interface a link-local server was heard on (empty for any other).
    zone: String,
    filter: Filter,
    poll: i8,
    next: Instant,
    /// The last eight polls, a bit each: answered or not (RFC 5905 13, "reach").
    reach: u8,
    /// What we put in the request in flight, and our clock when it left.
    sent: Option<(Stamp, Stamp)>,
    /// The time of the newest sample handed to the clock already.
    used: Stamp,
    gone: bool,
}

impl Peer {
    fn new(name: String, addr: SocketAddr, zone: String) -> Peer {
        Peer {
            name,
            addr,
            zone,
            filter: Filter::default(),
            poll: MINPOLL,
            next: Instant::now(),
            reach: 0,
            sent: None,
            used: Stamp(0),
            gone: false,
        }
    }
}

fn resolve(name: &str, n: usize) -> Vec<SocketAddr> {
    match (name, PORT).to_socket_addrs() {
        Ok(addrs) => pick_addresses(addrs, n),
        Err(_) => Vec::new(),
    }
}

/// A name, how many of its addresses are asked at most, and those found now (each with its IPv6 zone).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
type Found = (String, usize, Vec<(SocketAddr, String)>);

/// The most servers asked, whatever the file, the names and the LAN say.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const MOST_PEERS: usize = 64;

/// Puts a name's addresses among the servers asked; true when one is new. A name keeps at most `n`:
/// the pool answers with others every hour, so a new one only takes the place of one that does not
/// answer, and the list never grows with time.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn add(peers: &mut Vec<Peer>, name: &str, n: usize, addrs: &[(SocketAddr, String)]) -> bool {
    let mut new = false;
    for (a, zone) in addrs {
        if peers.iter().any(|p| p.addr == *a) {
            continue;
        }
        let peer = Peer::new(name.to_string(), *a, zone.clone());
        if peers.iter().filter(|p| p.name == name).count() < n && peers.len() < MOST_PEERS {
            peers.push(peer);
        } else if let Some(old) = peers.iter_mut().find(|p| p.name == name && p.reach == 0 && !p.gone && !addrs.iter().any(|(b, _)| *b == p.addr)) {
            *old = peer;
        } else {
            continue;
        }
        new = true;
    }
    new
}

/// Looks every name up, and the LAN's Phai Servers when the file says so, sending each as it is found.
#[cfg(target_os = "linux")]
fn look(c: &phai_ntp::conf::Conf, to: &std::sync::mpsc::Sender<Found>) {
    for (name, n) in c.servers.iter().filter(|(name, _)| name.parse::<IpAddr>().is_err()) {
        let addrs = resolve(name, *n).into_iter().map(|a| (a, String::new())).collect();
        if to.send((name.clone(), *n, addrs)).is_err() {
            return;
        }
    }
    if !c.find {
        return;
    }
    let Ok(found) = phai_discover::net::browse("_phai._tcp", Duration::from_secs(2)) else { return };
    let here = phai_discover::net::here();
    let mine = here.ips();
    for f in found {
        // IPv4 first; a machine on this link by IPv6 alone by its IPv6 address (a link-local one
        // through the interface it answered on)
        let at = match (f.addr, f.addr6) {
            (Some(ip), _) => Some(SocketAddr::new(IpAddr::V4(ip), PORT)),
            (None, Some(ip)) => {
                let scope = if phai_discover::here::is_link_local(&ip) { here.links6().into_iter().find(|l| l.1 == f.link).map(|l| l.0) } else { Some(0) };
                scope.map(|s| SocketAddr::V6(std::net::SocketAddrV6::new(ip, PORT, 0, s)))
            }
            (None, None) => None,
        };
        if let Some(at) = at.filter(|a| !mine.contains(&a.ip())) {
            let zone = if at.is_ipv6() { f.link.clone() } else { String::new() };
            if to.send((f.host.clone(), 1, vec![(at, zone)])).is_err() {
                return;
            }
        }
    }
}

/// The asking sockets: IPv4, and IPv6 when the machine has it (None without).
struct Socks {
    v4: UdpSocket,
    v6: Option<UdpSocket>,
}

impl Socks {
    fn new() -> Result<Socks, String> {
        Ok(Socks { v4: UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?, v6: UdpSocket::bind("[::]:0").ok() })
    }

    fn for_addr(&self, a: SocketAddr) -> Option<&UdpSocket> {
        if a.is_ipv4() { Some(&self.v4) } else { self.v6.as_ref() }
    }
}

fn query(hosts: &[String]) -> Result<(), String> {
    let socks = Socks::new()?;
    for s in std::iter::once(&socks.v4).chain(socks.v6.as_ref()) {
        s.set_read_timeout(Some(Duration::from_secs(2))).map_err(|e| e.to_string())?;
    }
    println!("{:<28} {:>11} {:>9} {:>3}  refid", "server", "offset ms", "delay ms", "st");
    for h in hosts {
        let addrs = resolve(h, 4);
        if addrs.is_empty() {
            println!("{h:<28} (no address)");
        }
        for a in addrs {
            let sent = random_stamp();
            let t1 = Stamp::now();
            let Some(s) = socks.for_addr(a) else {
                println!("{a:<28} (no IPv6 on this machine)");
                continue;
            };
            if s.send_to(&Packet::request(sent, MINPOLL).to_bytes(), a).is_err() {
                println!("{a:<28} (cannot send)");
                continue;
            }
            let mut buf = [0u8; 512];
            let line = loop {
                match s.recv_from(&mut buf) {
                    Ok((n, from)) if from == a => {
                        let t4 = Stamp::now();
                        break match Packet::parse(&buf[..n]).map_err(|e| format!("{e:?}")).and_then(|p| {
                            sample(&p, sent, t1, t4, PRECISION).map_err(|e| format!("{e:?}"))
                        }) {
                            Ok(x) => format!(
                                "{:>11.3} {:>9.3} {:>3}  {}",
                                x.offset * 1e3,
                                x.delay * 1e3,
                                x.stratum,
                                refid(&x.refid, x.stratum)
                            ),
                            Err(e) => format!("(answer not used: {e})"),
                        };
                    }
                    Ok(_) => continue,
                    Err(_) => break "(no answer in 2 s)".to_string(),
                }
            };
            println!("{:<28} {line}", format!("{h} {}", phai_ntp::address_text(a, "")));
        }
    }
    Ok(())
}

fn refid(r: &[u8; 4], stratum: u8) -> String {
    if stratum <= 1 {
        String::from_utf8_lossy(r).trim_end_matches('\0').to_string()
    } else {
        Ipv4Addr::from(*r).to_string()
    }
}

#[cfg(not(target_os = "linux"))]
fn run(_conf: Option<String>, _once: bool) -> Result<(), String> {
    Err("keeping the clock is for Linux; `phai-ntp query` works here".into())
}

#[cfg(target_os = "linux")]
fn run(conf_path: Option<String>, once: bool) -> Result<(), String> {
    use phai_ntp::{clock, conf};
    use std::sync::{Arc, Mutex};

    let path = conf_path.unwrap_or_else(|| conf::PATH.to_string());
    let c = match std::fs::read_to_string(&path) {
        Ok(text) => conf::parse(&text).map_err(|e| format!("{path}: {e}"))?,
        Err(_) => conf::Conf::default(),
    };
    let start = Stamp::now();
    let sys = Arc::new(Mutex::new(if c.local_stratum.is_some() {
        System { stratum: c.local_stratum.unwrap_or(10), ..System::local(start) }
    } else {
        System { leap: 3, stratum: phai_ntp::MAXSTRAT, ..System::local(start) }
    }));

    // port 123 while still root; the threads that answer on it only after the drop (capabilities
    // belong to a thread: each made later starts with what the dropped one has)
    let mut office: Vec<UdpSocket> = Vec::new();
    if c.serve && !once {
        office.push(UdpSocket::bind(("0.0.0.0", PORT)).map_err(|e| format!("port {PORT}: {e}"))?);
        // the office over IPv6 too, on a socket of its own (IPv6 only, beside the IPv4 one); a
        // kernel without IPv6 answers over IPv4 alone
        match phai_discover::net::udp6(PORT) {
            Ok(s) => office.push(s),
            Err(e) => eprintln!("phai-ntp: port {PORT} on IPv6: {e}; IPv4 only"),
        }
    }
    {
        use phai_sys::account::{drop_to, names, own_dir, system_user, CAP_SYS_TIME};
        let who = system_user(USER, "/var/empty")?;
        own_dir(RUN_DIR, who, 0o755).map_err(|e| format!("{RUN_DIR}: {e}"))?;
        let _ = std::fs::remove_file(OLD_STATUS);
        drop_to(who, &[CAP_SYS_TIME]).map_err(|e| format!("could not become {USER}: {e}; not keeping the clock"))?;
        eprintln!("phai-ntp: running as {USER} ({}:{}) with {}", who.0, who.1, names(&[CAP_SYS_TIME]));
    }
    for s in office {
        let sys = Arc::clone(&sys);
        std::thread::spawn(move || serve(s, sys));
    }

    let socks = Socks::new()?;
    for s in std::iter::once(&socks.v4).chain(socks.v6.as_ref()) {
        s.set_nonblocking(true).map_err(|e| e.to_string())?;
    }
    let mut peers: Vec<Peer> = Vec::new();
    let mut resolved_at: Option<Instant> = None;
    let mut looking: Option<std::sync::mpsc::Receiver<Found>> = None;
    let mut stepped = false;
    let mut last_sync: Option<Instant> = None;
    let mut burst = 4; // iburst: the first four polls 2 s apart, so the clock is right soon after boot
    let begun = Instant::now();
    let mut buf = [0u8; 1024];

    loop {
        // Names again every hour, or while none answers (the network may have just come up).
        let none_reach = peers.iter().all(|p| p.reach == 0);
        if resolved_at.is_none_or(|t| t.elapsed() > Duration::from_secs(if none_reach { 30 } else { 3600 })) {
            // A server given by its number needs no name service: asked at once. Names are looked up
            // beside the loop: with no internet a lookup takes many seconds, and nothing waits for it.
            for (name, n) in &c.servers {
                if let Ok(ip) = name.parse::<IpAddr>() {
                    add(&mut peers, name, *n, &[(SocketAddr::new(ip, PORT), String::new())]);
                }
            }
            if looking.is_none() {
                let (to, from) = std::sync::mpsc::channel();
                let c = c.clone();
                std::thread::spawn(move || look(&c, &to));
                looking = Some(from);
            }
            resolved_at = Some(Instant::now());
        }
        while let Some(from) = &looking {
            match from.try_recv() {
                Ok((name, n, addrs)) => {
                    if add(&mut peers, &name, n, &addrs) && last_sync.is_none() {
                        burst = 4; // names found late are asked as quickly as at the start
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    peers.retain(|p| !p.gone);
                    looking = None;
                }
            }
        }
        // Until the clock is kept, what is being asked is said from the start, not after a minute.
        if !once && last_sync.is_none() {
            write_status(&peers, &[], None, &sys.lock().unwrap());
        }

        // Ask every peer that is due.
        let now = Instant::now();
        for p in peers.iter_mut().filter(|p| p.next <= now) {
            let sent = random_stamp();
            let t1 = Stamp::now();
            if socks.for_addr(p.addr).is_some_and(|s| s.send_to(&Packet::request(sent, p.poll).to_bytes(), p.addr).is_ok()) {
                p.sent = Some((sent, t1));
            }
            p.reach <<= 1;
            let wait = if burst > 0 { Duration::from_secs(2) } else { Duration::from_secs(1u64 << p.poll) };
            p.next = now + wait;
        }

        // Hear the answers for up to 2 s.
        let until = Instant::now() + Duration::from_secs(2);
        let both: Vec<&UdpSocket> = std::iter::once(&socks.v4).chain(socks.v6.as_ref()).collect();
        let mut heard: Vec<(usize, SocketAddr, Stamp)> = Vec::new();
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            heard.clear();
            let Ok(ready) = phai_discover::net::readable(&both, left.max(Duration::from_millis(1))) else { break };
            for (s, _) in both.iter().zip(&ready).filter(|(_, r)| **r) {
                if let Ok((n, from)) = s.recv_from(&mut buf) {
                    heard.push((n, from, Stamp::now()));
                    break; // one at a time: `buf` holds it
                }
            }
            let Some(&(n, from, t4)) = heard.first() else { continue };
            let Some(p) = peers.iter_mut().find(|p| p.addr == from) else { continue };
            let Some((sent, t1)) = p.sent else { continue };
            let Ok(pkt) = Packet::parse(&buf[..n]) else { continue };
            match sample(&pkt, sent, t1, t4, PRECISION) {
                Ok(s) => {
                    p.sent = None;
                    p.reach |= 1;
                    p.filter.add(s);
                }
                Err(Reject::Kiss(code)) if code == "RATE" => {
                    p.sent = None;
                    p.poll = (p.poll + 1).min(MAXPOLL + 2);
                }
                Err(Reject::Kiss(code)) if code == "DENY" || code == "RSTR" => {
                    eprintln!("phai-ntp: {} {} said {code}; not asked again", p.name, phai_ntp::address_text(p.addr, &p.zone));
                    p.gone = true;
                }
                Err(Reject::Bogus) => {} // not the answer to our request: keep waiting for it
                Err(_) => p.sent = None,
            }
        }
        if burst > 0 {
            burst -= 1;
        }

        // Choose, and keep the clock.
        let now_stamp = Stamp::now();
        let ready: Vec<usize> =
            (0..peers.len()).filter(|&i| peers[i].reach != 0 && !peers[i].gone && !peers[i].filter.is_empty()).collect();
        let cands: Vec<Candidate> = ready
            .iter()
            .map(|&i| Candidate {
                name: peers[i].name.clone(),
                sample: peers[i].filter.best(now_stamp).unwrap(),
                jitter: peers[i].filter.jitter(),
            })
            .collect();
        let choice = if burst == 0 || cands.len() >= 2 || (once && !cands.is_empty()) { select(&cands) } else { None };
        if let Some(ch) = choice {
            let peer_i = ready[ch.peer];
            let fresh = cands[ch.peer].sample.at != peers[peer_i].used;
            if fresh {
                for &k in &ch.kept {
                    peers[ready[k]].used = cands[k].sample.at;
                }
                let dist = cands[ch.peer].distance();
                if !stepped && ch.offset.abs() > STEP || ch.offset.abs() > 10.0 * STEP {
                    clock::step(ch.offset).map_err(|e| format!("setting the clock: {e}"))?;
                    eprintln!("phai-ntp: clock stepped by {:.3} s", ch.offset);
                    // The samples were taken on the old clock.
                    for p in peers.iter_mut() {
                        p.filter = Filter::default();
                        p.used = Stamp(0);
                    }
                } else {
                    let poll = peers[peer_i].poll;
                    clock::slew(ch.offset, poll, dist).map_err(|e| format!("adjtimex: {e}"))?;
                }
                stepped = true;
                last_sync = Some(Instant::now());
                *sys.lock().unwrap() = System::from_peer(&cands[ch.peer], refid_for(peers[peer_i].addr.ip()), Stamp::now());
                // Poll less often while the clock holds, more when it wanders (A.5.5.6, in short).
                for &k in &ch.kept {
                    let p = &mut peers[ready[k]];
                    // Up only once its filter holds four answers, so one lucky sample does not stretch it.
                    p.poll = if ch.offset.abs() < 0.002 && p.filter.len() >= 4 { (p.poll + 1).min(MAXPOLL) } else if ch.offset.abs() > 0.02 { MINPOLL } else { p.poll };
                }
                if once {
                    return Ok(());
                }
                write_status(&peers, &cands, Some(&ch), &sys.lock().unwrap());
            }
        } else if once && begun.elapsed() > Duration::from_secs(20) {
            return Err("no server answered in 20 s".into());
        }
        // Without a server for two hours, the office keeps one time: this machine's own.
        if last_sync.map_or(begun.elapsed() > Duration::from_secs(60), |t| t.elapsed() > Duration::from_secs(7200)) {
            let mut s = sys.lock().unwrap();
            *s = match c.local_stratum {
                Some(st) => System { stratum: st, ..System::local(Stamp::now()) },
                None => System { leap: 3, stratum: phai_ntp::MAXSTRAT, ..System::local(Stamp::now()) },
            };
            drop(s);
            write_status(&peers, &cands, None, &sys.lock().unwrap());
        }

        let next = peers.iter().map(|p| p.next).min().unwrap_or(Instant::now() + Duration::from_secs(30));
        if let Some(d) = next.checked_duration_since(Instant::now()) {
            std::thread::sleep(d.min(Duration::from_secs(if looking.is_some() { 1 } else { 30 })));
        }
    }
}

#[cfg(target_os = "linux")]
fn write_status(peers: &[Peer], cands: &[Candidate], ch: Option<&phai_ntp::Choice>, sys: &System) {
    let (freq, err, synced) = phai_ntp::clock::state().unwrap_or((0.0, 0.0, false));
    let mut s = String::new();
    s.push_str(&format!("synchronized {}\n", if ch.is_some() && synced { "yes" } else { "no" }));
    s.push_str(&format!("stratum {}\nrefid {}\n", sys.stratum, if &sys.refid == b"LOCL" { "LOCL".into() } else { refid(&sys.refid, sys.stratum) }));
    if let Some(ch) = ch {
        s.push_str(&format!("offset_ms {:.3}\n", ch.offset * 1e3));
        let c = &cands[ch.peer];
        s.push_str(&format!("peer {} delay_ms {:.3} jitter_ms {:.3}\n", c.name, c.sample.delay * 1e3, c.jitter * 1e3));
    }
    s.push_str(&format!("frequency_ppm {freq:.3}\nerror_ms {:.3}\n", err * 1e3));
    for p in peers {
        s.push_str(&format!("server {} {} reach {:o} poll {}\n", p.name, phai_ntp::address_text(p.addr, &p.zone), p.reach, 1u32 << p.poll));
    }
    let tmp = format!("{STATUS}.new");
    if std::fs::write(&tmp, s).is_ok() {
        let _ = std::fs::rename(tmp, STATUS);
    }
}

/// Answers the office on port 123 (RFC 5905 9.2). A client asking more than once a second is not
/// answered (RFC 8633 3.4: rate limiting, so the server cannot be used to flood someone).
#[cfg(target_os = "linux")]
fn serve(s: UdpSocket, sys: std::sync::Arc<std::sync::Mutex<System>>) {
    let mut limit = phai_ntp::Limiter::default();
    let mut buf = [0u8; 1024];
    loop {
        let Ok((n, from)) = s.recv_from(&mut buf) else { continue };
        let received = Stamp::now();
        let Ok(req) = Packet::parse(&buf[..n]) else { continue };
        if !limit.allow(from.ip(), Instant::now()) {
            continue;
        }
        let sys = sys.lock().unwrap().clone();
        if let Some(a) = answer(&req, &sys, received, Stamp::now()) {
            let _ = s.send_to(&a.to_bytes(), from);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(n: u32) -> (SocketAddr, String) {
        (SocketAddr::new(IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + n)), PORT), String::new())
    }

    /// The pool answers with four others every hour for a year: four are asked, never more; one that
    /// answers stays, one that does not gives its place.
    #[test]
    fn the_pool_does_not_grow() {
        let mut peers = Vec::new();
        assert!(add(&mut peers, "pool", 4, &[at(1), at(2), at(3), at(4)]));
        assert!(!add(&mut peers, "pool", 4, &[at(1), at(2)]), "the same ones are not new");
        peers[0].reach = 1;
        for h in 1..8760 {
            assert!(add(&mut peers, "pool", 4, &[at(h * 4 + 1), at(h * 4 + 2), at(h * 4 + 3), at(h * 4 + 4)]));
            assert_eq!(peers.len(), 4);
            assert_eq!(peers[0].addr, at(1).0, "the one that answers stays");
        }
        assert!(peers[1..].iter().all(|p| p.addr >= at(8759 * 4).0), "the newest took the silent ones' places");
        peers.iter_mut().for_each(|p| p.reach = 1);
        assert!(!add(&mut peers, "pool", 4, &[at(9)]), "all answer: nothing changes");
        // one that said it must not be asked again is not asked again under another hour's answer
        peers[1].gone = true;
        peers[1].reach = 0;
        let a = peers[1].addr;
        assert!(!add(&mut peers, "pool", 4, &[(a, String::new())]));
        // a LAN full of names: a limit
        for i in 0..1000 {
            add(&mut peers, &format!("h{i}"), 1, &[at(100_000 + i)]);
        }
        assert_eq!(peers.len(), MOST_PEERS);
    }
}
