//! `phai-dns`: Phai Server's ชื่อเครื่องในออฟฟิศ role (blueprint 7.1 decision 50).
//!
//!   phai-dns serve    answer on port 53 in the foreground (supervise-daemon runs it)
//!
//! Files: `/etc/phai/dns.conf` (the settings, read again on SIGHUP), `/run/phai-dhcp-server/names`
//! (the names DHCP gave, read again when it changes), `/run/phai-dns/status` (how it is, for its
//! program and `phaid`), `/var/lib/phai-dns/upstreams` (the last servers asked, for when
//! resolv.conf names only this machine).
//!
//! It starts as root for port 53, then becomes its own user `phai-dns` with no capability at all
//! (phai_sys::account; made when it is not there); its two folders are that user's. If it cannot
//! become it, it does not serve.
//!
//! UDP is served by one thread with poll(2): a query for a name of the office or one in the cache
//! is answered at once; any other goes to the internet's server from a socket of its own (a new
//! random port and id each time, RFC 5452), and the same question asked again meanwhile waits
//! for that answer instead of being asked twice. TCP (RFC 7766; clients use it after an answer
//! came back truncated) is served by a thread for each connection, at most 64, each closed after
//! 10 s without a query.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("serve") if args.len() == 1 => linux::serve(),
        _ => {
            eprintln!("usage: phai-dns serve");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-dns: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod linux {
    pub fn serve() -> Result<(), String> {
        Err("phai-dns runs on Linux".into())
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use phai_dns::{accept, for_client, handle, servfail, udp_limit, upstream_query, upstreams, Cache, Key, Outcome, Settings, Zone, CACHE_MAX, PORT};
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
    use std::os::unix::io::AsRawFd;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    const SETTINGS: &str = "/etc/phai/dns.conf";
    const DHCP_SETTINGS: &str = "/etc/phai/dhcp.conf";
    const NAMES: &str = phai_dhcp::SERVER_NAMES;
    /// The web role's sites' names (docs/web.md), answered as this server.
    const WEB_NAMES: &str = "/run/phai-web/names";
    /// The web role is turned on (its runlevel link): its names count only then (a phai-web
    /// that was killed leaves its file behind).
    const WEB_ON: &str = "/etc/runlevels/default/phai-web";
    /// The mail role is turned on: the domain's MX is this server (docs/mail.md ม4).
    const MAIL_ON: &str = "/etc/runlevels/default/phai-mail-server";
    /// The mail role's DKIM records, written by phai-mail-server (docs/mail.md ม5).
    const MAIL_DKIM: &str = "/run/phai-mail-server/dkim";
    use phai_dns::{SAVED, STATUS};
    /// Where an older phai-dns (root's) wrote its status.
    const OLD_STATUS: &str = "/run/phai-dns.status";
    /// How long one server elsewhere is given before the next is asked.
    const UPSTREAM_WAIT: Duration = Duration::from_secs(2);
    /// Questions out at once, and clients waiting on one question.
    const PENDING_MAX: usize = 1000;
    const WAITERS_MAX: usize = 64;
    const TCP_MAX: usize = 64;
    const TCP_IDLE: Duration = Duration::from_secs(10);

    static STOP: AtomicBool = AtomicBool::new(false);
    static RELOAD: AtomicBool = AtomicBool::new(false);
    static TCP_OPEN: AtomicUsize = AtomicUsize::new(0);

    extern "C" {
        fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
        fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
    }
    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }
    const POLLIN: i16 = 1;

    extern "C" fn on_stop(_: i32) {
        STOP.store(true, Ordering::SeqCst);
    }
    extern "C" fn on_hup(_: i32) {
        RELOAD.store(true, Ordering::SeqCst);
    }

    fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
    }

    fn log(s: &str) {
        eprintln!("{} {s}", phai_dhcp::stamp(now()));
    }

    /// Query ids from the kernel's random bytes (getrandom(2), phai-sys), 64 drawn at a time.
    /// An id a stranger can foretell lets them answer for the internet's servers (cache
    /// poisoning, RFC 5452 9.2); xorshift64* could be worked back from the ids it gave, and fell
    /// back to a fixed seed without /dev/urandom (the audit of 2026-12-10, MEDIUM-09). Each query
    /// also goes from a port of its own the kernel picks at random (`send_out`).
    struct Rng {
        buf: [u8; 128],
        at: usize,
    }
    impl Rng {
        fn new() -> Rng {
            Rng { buf: [0; 128], at: 128 }
        }
        fn id(&mut self) -> u16 {
            if self.at + 2 > self.buf.len() {
                // without the kernel's random bytes the role stops (and is started again) rather
                // than ask with ids anyone could guess
                self.buf = phai_sys::random::bytes();
                self.at = 0;
            }
            let v = u16::from_ne_bytes([self.buf[self.at], self.buf[self.at + 1]]);
            self.at += 2;
            v
        }
    }

    /// Everything the role knows now: what it answers for, where it asks, what it has kept.
    struct Known {
        zone: Zone,
        upstreams: Vec<Ipv4Addr>,
        cache: Cache,
        answered: u64,
    }

    /// The zone and the servers elsewhere, from the settings, the DHCP role's names and this
    /// machine's own name and networks.
    fn load() -> Result<(Zone, Vec<Ipv4Addr>), String> {
        let dhcp_domain = std::fs::read_to_string(DHCP_SETTINGS).ok().and_then(|t| {
            t.lines().find_map(|l| {
                let (k, v) = l.split('#').next()?.split_once('=')?;
                (k.trim() == "domain").then(|| v.trim().to_ascii_lowercase())
            })
        });
        let text = std::fs::read_to_string(SETTINGS).unwrap_or_default();
        let s = Settings::parse(&text, dhcp_domain.as_deref().unwrap_or("home.arpa")).map_err(|p| p.iter().map(|p| format!("{SETTINGS} line {}: {}", p.line, p.message)).collect::<Vec<_>>().join("; "))?;
        let here = phai_discover::net::here();
        let mine: Vec<Ipv4Addr> = here.v4.iter().map(|v| v.0).collect();
        let nets: Vec<(Ipv4Addr, u8)> = here.v4.iter().map(|v| (v.1, v.2)).collect();
        let route = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
        let main_link = route.lines().skip(1).find_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.get(1) == Some(&"00000000")).then(|| f[0].to_string())
        });
        let me = here.v4.iter().find(|v| Some(&v.3) == main_link.as_ref()).or(here.v4.first()).map(|v| v.0).unwrap_or(Ipv4Addr::LOCALHOST);
        let hostname = std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_ascii_lowercase();
        let hostname = if phai_dns::label_ok(&hostname) { hostname } else { "phai-server".to_string() };
        let mut hosts = s.hosts.clone();
        for l in std::fs::read_to_string(NAMES).unwrap_or_default().lines() {
            if let Some((n, a)) = l.split_once(' ') {
                if let Ok(a) = a.trim().parse::<Ipv4Addr>() {
                    hosts.push((n.to_string(), a));
                }
            }
        }
        let own: Vec<(Ipv4Addr, u8)> = here.v4.iter().map(|v| (v.0, v.2)).collect();
        let web: Vec<String> = if std::fs::symlink_metadata(WEB_ON).is_ok() { std::fs::read_to_string(WEB_NAMES).unwrap_or_default().lines().map(str::to_string).collect() } else { Vec::new() };
        let zone = Zone::new(&s.domain, (&hostname, me), &hosts, &nets).with_own(&own).with_aliases(&web).with_mail(std::fs::symlink_metadata(MAIL_ON).is_ok()).with_dkim(&std::fs::read_to_string(MAIL_DKIM).unwrap_or_default());
        let ups = if !s.forward.is_empty() {
            s.forward.clone()
        } else {
            let from_resolv = upstreams(&std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default(), &mine);
            if from_resolv.is_empty() {
                upstreams(&std::fs::read_to_string(SAVED).unwrap_or_default(), &mine)
            } else {
                let _ = std::fs::create_dir_all(phai_dns::STATE_DIR);
                let _ = std::fs::write(SAVED, from_resolv.iter().map(|a| format!("nameserver {a}\n")).collect::<String>());
                from_resolv
            }
        };
        Ok((zone, ups))
    }

    fn write_status(k: &Known, problem: &str) {
        let mut out = format!(
            "state = {}\nsince = {}\ndomain = {}\nserver = {} {}\nnames = {}\nforward = {}\ncached = {}\nanswered = {}\n",
            if problem.is_empty() { "serving" } else { "settings" },
            now(),
            k.zone.domain.join("."),
            k.zone.server.0,
            k.zone.server.1,
            k.zone.names(),
            k.upstreams.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(" "),
            k.cache.len(),
            k.answered
        );
        if !problem.is_empty() {
            out += &format!("reason = {problem}\n");
        }
        if k.upstreams.is_empty() {
            out += "warning = no server elsewhere to ask: only the office's names are answered\n";
        }
        let _ = std::fs::write(format!("{STATUS}.new"), out);
        let _ = std::fs::rename(format!("{STATUS}.new"), STATUS);
    }

    fn mtime(p: &str) -> Option<SystemTime> {
        std::fs::metadata(p).and_then(|m| m.modified()).ok()
    }

    /// A question out to a server elsewhere, and the clients waiting for its answer.
    struct Pending {
        sock: UdpSocket,
        id: u16,
        sent: Vec<u8>,
        key: Key,
        waiters: Vec<(SocketAddr, Vec<u8>)>,
        upstream: usize,
        deadline: Instant,
    }

    fn send_out(p: &mut Pending, ups: &[Ipv4Addr], rng: &mut Rng) -> bool {
        while p.upstream < ups.len() {
            let to = SocketAddrV4::new(ups[p.upstream], PORT);
            // a new socket each time: a new random port (RFC 5452 9.2)
            let sock = UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect(to).map(|_| s));
            if let Ok(sock) = sock {
                let _ = sock.set_nonblocking(true);
                p.id = rng.id();
                p.sent = upstream_query(&p.waiters[0].1, p.id);
                if sock.send(&p.sent).is_ok() {
                    p.sock = sock;
                    p.deadline = Instant::now() + UPSTREAM_WAIT;
                    return true;
                }
            }
            p.upstream += 1;
        }
        false
    }

    pub fn serve() -> Result<(), String> {
        // SAFETY: the handlers only store to atomics.
        unsafe {
            signal(15, on_stop);
            signal(2, on_stop);
            signal(1, on_hup);
        }
        let udp = UdpSocket::bind(("0.0.0.0", PORT)).map_err(|e| format!("UDP port 53: {e}"))?;
        udp.set_nonblocking(true).map_err(|e| e.to_string())?;
        let tcp = TcpListener::bind(("0.0.0.0", PORT)).map_err(|e| format!("TCP port 53: {e}"))?;
        tcp.set_nonblocking(true).map_err(|e| e.to_string())?;
        // root no longer: its own user, no capability (it never binds again), before any thread
        let who = phai_sys::account::system_user(phai_dns::USER, phai_dns::STATE_DIR)?;
        for (dir, mode) in [(phai_dns::RUN_DIR, 0o755), (phai_dns::STATE_DIR, 0o755)] {
            phai_sys::account::own_dir(dir, who, mode).map_err(|e| format!("{dir}: {e}"))?;
        }
        let _ = std::fs::remove_file(OLD_STATUS);
        phai_sys::account::drop_to(who, &[]).map_err(|e| format!("could not become {}: {e}; not serving", phai_dns::USER))?;
        log(&format!("port 53 bound; running as {} ({}:{}) with no capabilities", phai_dns::USER, who.0, who.1));
        let (zone, ups) = load()?;
        let known = Arc::new(Mutex::new(Known { zone, upstreams: ups, cache: Cache::new(CACHE_MAX), answered: 0 }));
        {
            let k = known.lock().unwrap();
            log(&format!("answering for {} ({} names), asking {:?}", k.zone.domain.join("."), k.zone.names(), k.upstreams));
            write_status(&k, "");
        }
        let mut rng = Rng::new();
        let mut pending: Vec<Pending> = Vec::new();
        let mut by_key: HashMap<Key, usize> = HashMap::new();
        let looked = || (mtime(NAMES), mtime(WEB_NAMES), std::fs::symlink_metadata(WEB_ON).is_ok(), std::fs::symlink_metadata(MAIL_ON).is_ok(), mtime(MAIL_DKIM));
        let mut names_seen = looked();
        let mut last_look = Instant::now();
        let mut buf = vec![0u8; 65536];
        let mut problem = String::new();

        while !STOP.load(Ordering::SeqCst) {
            // the settings on SIGHUP, the DHCP and web roles' names when they change, the status now and then
            if RELOAD.swap(false, Ordering::SeqCst) || (last_look.elapsed() >= Duration::from_secs(2) && looked() != names_seen) {
                names_seen = looked();
                match load() {
                    Ok((zone, ups)) => {
                        let mut k = known.lock().unwrap();
                        k.zone = zone;
                        k.upstreams = ups;
                        problem.clear();
                        write_status(&k, "");
                    }
                    Err(e) => {
                        log(&e);
                        problem = e;
                        write_status(&known.lock().unwrap(), &problem);
                    }
                }
            }
            if last_look.elapsed() >= Duration::from_secs(2) {
                last_look = Instant::now();
                write_status(&known.lock().unwrap(), &problem);
            }

            let mut fds = vec![PollFd { fd: udp.as_raw_fd(), events: POLLIN, revents: 0 }, PollFd { fd: tcp.as_raw_fd(), events: POLLIN, revents: 0 }];
            fds.extend(pending.iter().map(|p| PollFd { fd: p.sock.as_raw_fd(), events: POLLIN, revents: 0 }));
            // SAFETY: `fds` is a live array of `fds.len()` pollfd structures.
            unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, 200) };

            // TCP: a thread for each connection
            while let Ok((conn, from)) = tcp.accept() {
                if TCP_OPEN.load(Ordering::SeqCst) >= TCP_MAX {
                    continue; // dropped: the client tries again
                }
                TCP_OPEN.fetch_add(1, Ordering::SeqCst);
                let known = known.clone();
                std::thread::spawn(move || {
                    tcp_client(conn, from, &known);
                    TCP_OPEN.fetch_sub(1, Ordering::SeqCst);
                });
            }

            // UDP queries
            while let Ok((n, from)) = udp.recv_from(&mut buf) {
                let SocketAddr::V4(f4) = from else { continue };
                let q = buf[..n].to_vec();
                let mut k = known.lock().unwrap();
                let Known { zone, cache, .. } = &mut *k;
                match handle(&q, *f4.ip(), zone, cache, now()) {
                    Outcome::Drop => {}
                    Outcome::Reply(r) => {
                        k.answered += 1;
                        let _ = udp.send_to(&r, from);
                    }
                    Outcome::Forward(key) => {
                        if let Some(&i) = by_key.get(&key) {
                            if pending[i].waiters.len() < WAITERS_MAX {
                                pending[i].waiters.push((from, q));
                            }
                            continue;
                        }
                        if pending.len() >= PENDING_MAX || k.upstreams.is_empty() {
                            let _ = udp.send_to(&servfail(&q), from);
                            continue;
                        }
                        let Ok(placeholder) = UdpSocket::bind("0.0.0.0:0") else { continue };
                        let mut p = Pending { sock: placeholder, id: 0, sent: Vec::new(), key: key.clone(), waiters: vec![(from, q)], upstream: 0, deadline: Instant::now() };
                        if send_out(&mut p, &k.upstreams, &mut rng) {
                            by_key.insert(key, pending.len());
                            pending.push(p);
                        } else {
                            let _ = udp.send_to(&servfail(&p.waiters[0].1), from);
                        }
                    }
                }
            }

            // answers from elsewhere, and questions that waited too long
            let mut i = 0;
            while i < pending.len() {
                let mut done: Option<Vec<u8>> = None;
                let mut next = false;
                while let Ok(n) = pending[i].sock.recv(&mut buf) {
                    if !accept(&buf[..n], pending[i].id, &pending[i].sent) {
                        continue; // a spoofed or late answer
                    }
                    let rcode = (buf[3] & 0x0F) as u16;
                    if rcode == phai_dns::RCODE_SERVFAIL || rcode == phai_dns::RCODE_REFUSED {
                        next = true;
                    } else {
                        done = Some(buf[..n].to_vec());
                    }
                    break;
                }
                if done.is_none() && (next || Instant::now() >= pending[i].deadline) {
                    let ups = known.lock().unwrap().upstreams.clone();
                    pending[i].upstream += 1;
                    if !send_out(&mut pending[i], &ups, &mut rng) {
                        done = Some(Vec::new()); // nobody answered: SERVFAIL
                    }
                }
                let Some(resp) = done else {
                    i += 1;
                    continue;
                };
                let p = pending.swap_remove(i);
                by_key.remove(&p.key);
                if i < pending.len() {
                    by_key.insert(pending[i].key.clone(), i);
                }
                let mut k = known.lock().unwrap();
                if !resp.is_empty() {
                    k.cache.put(p.key.clone(), &resp, now());
                }
                for (to, q) in &p.waiters {
                    let out = if resp.is_empty() { servfail(q) } else { for_client(&resp, q, udp_limit(q)) };
                    k.answered += 1;
                    let _ = udp.send_to(&out, to);
                }
            }
        }
        let _ = std::fs::remove_file(STATUS);
        log("stopped");
        Ok(())
    }

    /// One TCP connection (RFC 7766): two-byte lengths, as many queries as it sends, closed after
    /// TCP_IDLE without one. A question for elsewhere is asked over TCP too.
    fn tcp_client(mut conn: TcpStream, from: SocketAddr, known: &Arc<Mutex<Known>>) {
        let SocketAddr::V4(f4) = from else { return };
        let _ = conn.set_read_timeout(Some(TCP_IDLE));
        let _ = conn.set_write_timeout(Some(TCP_IDLE));
        let mut rng = Rng::new();
        loop {
            let mut len = [0u8; 2];
            if conn.read_exact(&mut len).is_err() {
                return;
            }
            let mut q = vec![0u8; u16::from_be_bytes(len) as usize];
            if conn.read_exact(&mut q).is_err() {
                return;
            }
            let outcome = {
                let mut k = known.lock().unwrap();
                let Known { zone, cache, .. } = &mut *k;
                handle(&q, *f4.ip(), zone, cache, now())
            };
            let out = match outcome {
                Outcome::Drop => return,
                Outcome::Reply(r) => for_client(&r, &q, usize::MAX),
                Outcome::Forward(key) => {
                    let ups = known.lock().unwrap().upstreams.clone();
                    let mut answer = None;
                    for up in ups {
                        let id = rng.id();
                        let sent = upstream_query(&q, id);
                        if let Some(r) = tcp_ask(up, &sent).filter(|r| accept(r, id, &sent)) {
                            answer = Some(r);
                            break;
                        }
                    }
                    match answer {
                        Some(r) => {
                            known.lock().unwrap().cache.put(key, &r, now());
                            for_client(&r, &q, usize::MAX)
                        }
                        None => servfail(&q),
                    }
                }
            };
            known.lock().unwrap().answered += 1;
            let mut framed = (out.len() as u16).to_be_bytes().to_vec();
            framed.extend_from_slice(&out);
            if conn.write_all(&framed).is_err() {
                return;
            }
        }
    }

    fn tcp_ask(up: Ipv4Addr, q: &[u8]) -> Option<Vec<u8>> {
        let mut s = TcpStream::connect_timeout(&SocketAddr::V4(SocketAddrV4::new(up, PORT)), Duration::from_secs(2)).ok()?;
        s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
        let mut framed = (q.len() as u16).to_be_bytes().to_vec();
        framed.extend_from_slice(q);
        s.write_all(&framed).ok()?;
        let mut len = [0u8; 2];
        s.read_exact(&mut len).ok()?;
        let mut r = vec![0u8; u16::from_be_bytes(len) as usize];
        s.read_exact(&mut r).ok()?;
        Some(r)
    }
}
