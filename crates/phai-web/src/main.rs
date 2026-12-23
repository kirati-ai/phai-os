//! `phai-web`: Phai Server's เว็บเซิร์ฟเวอร์ role (blueprint 7.1 decision 50; docs/web.md).
//!
//!   phai-web serve    answer on ports 80 and 443 in the foreground (phai-init runs it)
//!
//! It starts as root only to hold ports 80 and 443 (waiting while phaid gives them up), then
//! becomes its own user `phai-web` (`nobody` where there is none) before the first request.
//! HTTPS (stage ว4): TLS 1.3 from phai-tls with the certificate phaid makes for every site's name
//! (/etc/phai/tls/web.der, read again when it changes); each connection's TLS is turned into plain
//! bytes by a relay thread beside the one that answers, so both ways answer the same. A thread per connection, at most 256 at once, each request read
//! within 10 s; a file is sent from the disk a piece at a time. `/phai/` goes to phaid's pages on
//! the loopback with the request's own Host (their check of Origin needs it).
//! A site with `php = yes` (stage ว3) has its `.php` files run by PHP-FPM over FastCGI (`phai_web::fastcgi`).

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("serve") if args.len() == 1 => linux::serve(),
        Some("--version") => {
            println!("phai-web {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("usage: phai-web serve");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-web: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod linux {
    pub fn serve() -> Result<(), String> {
        Err("phai-web runs on Linux".into())
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use phai_http::{Request, Response};
    use phai_web::places::{No, Places, Seat, PER_ADDRESS};
    use phai_web::*;
    use std::collections::HashMap;
    use std::fs::File;
    use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
    use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
    use std::os::unix::net::UnixStream;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, RwLock};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    const DNS_SETTINGS: &str = "/etc/phai/dns.conf";
    const DHCP_SETTINGS: &str = "/etc/phai/dhcp.conf";
    /// A request waits this long for a place when all are held, then the page of a full server.
    const PLACE_SECONDS: u64 = 10;
    const REQUEST_SECONDS: u64 = 10;
    /// One write of a file's piece may wait this long for a slow reader.
    const WRITE_SECONDS: u64 = 30;
    const SERVER: &str = "Phai Web";
    /// The log and numbers of what the server answers itself (its list of sites, a name it has
    /// no site for).
    const OWN: &str = "_server";

    static RELOAD: AtomicBool = AtomicBool::new(false);
    static STOP: AtomicBool = AtomicBool::new(false);

    /// What a connection is, to the code that answers it: a TCP stream (HTTP), or the plain end
    /// of a TLS connection's relay (HTTPS).
    trait Conn: Read + Write + Send + Sized + 'static {
        fn dup(&self) -> io::Result<Self>;
        fn read_timeout(&self, d: Option<Duration>) -> io::Result<()>;
        fn write_timeout(&self, d: Option<Duration>) -> io::Result<()>;
        fn close(&self, how: Shutdown) -> io::Result<()>;
    }
    impl Conn for TcpStream {
        fn dup(&self) -> io::Result<Self> {
            self.try_clone()
        }
        fn read_timeout(&self, d: Option<Duration>) -> io::Result<()> {
            self.set_read_timeout(d)
        }
        fn write_timeout(&self, d: Option<Duration>) -> io::Result<()> {
            self.set_write_timeout(d)
        }
        fn close(&self, how: Shutdown) -> io::Result<()> {
            self.shutdown(how)
        }
    }
    impl Conn for UnixStream {
        fn dup(&self) -> io::Result<Self> {
            self.try_clone()
        }
        fn read_timeout(&self, d: Option<Duration>) -> io::Result<()> {
            self.set_read_timeout(d)
        }
        fn write_timeout(&self, d: Option<Duration>) -> io::Result<()> {
            self.set_write_timeout(d)
        }
        fn close(&self, how: Shutdown) -> io::Result<()> {
            self.shutdown(how)
        }
    }

    extern "C" {
        fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
        fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
        fn setgroups(n: usize, list: *const u32) -> i32;
        fn setgid(gid: u32) -> i32;
        fn setuid(uid: u32) -> i32;
        fn getuid() -> u32;
        fn setrlimit(what: i32, limit: *const [u64; 2]) -> i32;
    }
    const RLIMIT_NOFILE: i32 = 7;
    /// Open files at most: every place held (320) with what each opens (HTTPS and a program
    /// behind it: about 10), where Linux's usual 1024 would be used up first.
    const OPEN_FILES: u64 = 8192;
    const SIGHUP: i32 = 1;
    const SIGINT: i32 = 2;
    const SIGPIPE: i32 = 13;
    const SIGTERM: i32 = 15;

    extern "C" fn on_hup(_: i32) {
        RELOAD.store(true, Ordering::SeqCst);
    }
    extern "C" fn on_stop(_: i32) {
        STOP.store(true, Ordering::SeqCst);
    }
    extern "C" fn ignore(_: i32) {}

    fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
    }

    fn log(s: &str) {
        eprintln!("{} {s}", phai_dhcp::stamp(now()));
    }

    /// What every connection reads: the sites, the office's domain, this server's name.
    struct Known {
        settings: Settings,
        domain: String,
        server: String,
    }

    struct Shared {
        known: RwLock<Arc<Known>>,
        /// HTTPS's certificate, when phaid has made one and it can be read.
        tls: RwLock<Option<Arc<phai_tls::server::ServerConfig>>>,
        stats: Mutex<(Stats, bool)>,
        logs: Mutex<HashMap<String, (File, u64)>>,
        places: Arc<Places>,
        /// When an address held back was last said in the log, and how many since.
        said: Mutex<(Option<Instant>, u64)>,
        offset: AtomicI32,
    }
    use std::sync::atomic::AtomicI32;

    /// The settings as they are now; with the reason when they could not be used (then `last`, or
    /// no sites at first).
    fn load(last: Option<&Settings>) -> (Settings, Option<String>) {
        let text = std::fs::read_to_string(SETTINGS).unwrap_or_default();
        match Settings::parse(&text) {
            Ok(s) => (s, None),
            Err(p) => {
                let said = p.iter().map(|p| format!("line {}: {}", p.line, p.en)).collect::<Vec<_>>().join("; ");
                (last.cloned().unwrap_or_default(), Some(said))
            }
        }
    }

    fn known(settings: Settings) -> Known {
        let domain = office_domain(&std::fs::read_to_string(DNS_SETTINGS).unwrap_or_default(), &std::fs::read_to_string(DHCP_SETTINGS).unwrap_or_default());
        let server = std::fs::read_to_string("/etc/hostname").unwrap_or_default().trim().to_string();
        Known { settings, domain, server: if server.is_empty() { "phai-server".into() } else { server } }
    }

    /// A file written whole, then renamed into place (a reader never sees half of it).
    fn put(path: &str, text: &str) {
        let tmp = format!("{path}.new");
        if std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    fn status(state: &str, k: &Known, reason: Option<&str>) {
        let on = k.settings.sites.iter().filter(|s| s.on).count();
        let mut t = format!("state = {state}\nsites = {}\non = {on}\ndomain = {}\npid = {}\n", k.settings.sites.len(), k.domain, std::process::id());
        if let Some(r) = reason {
            t += &format!("reason = {}\n", r.replace('\n', " "));
        }
        put(STATUS, &t);
    }

    /// A user's uid and gid from /etc/passwd.
    fn user(name: &str) -> Option<(u32, u32)> {
        let t = std::fs::read_to_string("/etc/passwd").ok()?;
        t.lines().find_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.len() > 3 && f[0] == name).then(|| Some((f[2].parse().ok()?, f[3].parse().ok()?)))?
        })
    }

    /// Who phai-web becomes: its own user `phai-web` (phaid makes it when the role is turned on;
    /// its group may read HTTPS's key and no one else's), else `nobody` (HTTP only then).
    fn who() -> Option<((u32, u32), &'static str)> {
        user(WEB_USER).map(|u| (u, WEB_USER)).or_else(|| user("nobody").map(|u| (u, "nobody")))
    }

    /// HTTPS's certificate and key, with the office's authority after it (a browser told to
    /// trust the authority then needs nothing else). `None` while phaid has not made them, or they
    /// cannot be read (then HTTPS answers no one and the status says why).
    fn load_tls() -> Result<phai_tls::server::ServerConfig, String> {
        let cert = std::fs::read(TLS_CERT).map_err(|e| format!("{TLS_CERT}: {e}"))?;
        let key = std::fs::read(TLS_KEY).map_err(|e| format!("{TLS_KEY}: {e}"))?;
        let key = <[u8; 32]>::try_from(key.as_slice()).map_err(|_| format!("{TLS_KEY}: not a P-256 key"))?;
        let c = phai_tls::cert::Cert::parse(&cert).ok_or_else(|| format!("{TLS_CERT}: not a certificate"))?;
        // phaid writes the key, then the certificate: read between the two, they do not match
        // (the next look, 2 s on, has both)
        let public = phai_crypto::p256::public_key(&key).ok_or_else(|| format!("{TLS_KEY}: not a P-256 key"))?;
        if !matches!(&c.key, phai_tls::cert::Key::P256(k) if k[..] == public[..]) {
            return Err(format!("{TLS_CERT} and {TLS_KEY} do not match (being made?)"));
        }
        let mut chain = vec![cert];
        if let Ok(ca) = std::fs::read(TLS_CA) {
            chain.push(ca);
        }
        Ok(phai_tls::server::ServerConfig { chain, key, alpn: vec!["http/1.1".into()] })
    }

    /// A folder of the role's own, owned by the user it becomes (who writes in it after the start).
    fn own_dir(path: &str, who: (u32, u32), mode: u32) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path)?;
        std::os::unix::fs::chown(path, Some(who.0), Some(who.1))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }

    /// `port` on every IPv4 address, and IPv6 beside it when the kernel has it. While phaid
    /// still has it (it gives both up when the role is turned on), tried again every second; for
    /// `give_up` seconds at most (`None`: never given up).
    fn bind(k: &Known, port: u16, give_up: Option<u64>) -> Option<(TcpListener, Option<TcpListener>)> {
        let mut said = String::new();
        let began = Instant::now();
        loop {
            match TcpListener::bind(("0.0.0.0", port)) {
                Ok(l) => {
                    let v6 = phai_discover::net::tcp6(port).map_err(|e| log(&format!("[::]:{port}: {e}; IPv4 only"))).ok();
                    return Some((l, v6));
                }
                Err(e) => {
                    let now = e.to_string();
                    if now != said {
                        log(&format!("port {port}: {now}; waiting for it"));
                        status("waiting", k, Some(&format!("port {port}: {now}")));
                        said = now;
                    }
                    if give_up.is_some_and(|s| began.elapsed() >= Duration::from_secs(s)) {
                        return None;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        }
    }

    pub fn serve() -> Result<(), String> {
        // SAFETY: handlers that only store to an atomic; a closed connection is an error to write,
        // not a signal that ends the server.
        unsafe {
            signal(SIGHUP, on_hup);
            signal(SIGPIPE, ignore);
            signal(SIGTERM, on_stop);
            signal(SIGINT, on_stop);
            if setrlimit(RLIMIT_NOFILE, &[OPEN_FILES, OPEN_FILES]) != 0 {
                log(&format!("the limit of open files stays as it was: {}", io::Error::last_os_error()));
            }
        }
        let (who, name) = who().ok_or("neither phai-web nor nobody in /etc/passwd")?;
        own_dir(RUN, who, 0o755).map_err(|e| format!("{RUN}: {e}"))?;
        own_dir(LOGS, who, 0o750).map_err(|e| format!("{LOGS}: {e}"))?;
        // the logs an earlier phai-web wrote as nobody are this user's now (each opened to add a
        // line); a link is left alone, never followed
        if let Ok(dir) = std::fs::read_dir(LOGS) {
            for e in dir.flatten() {
                if e.file_type().is_ok_and(|t| t.is_file()) {
                    let _ = std::os::unix::fs::lchown(e.path(), Some(who.0), Some(who.1));
                }
            }
        }
        let (settings, reason) = load(None);
        if let Some(r) = &reason {
            log(&format!("{SETTINGS}: {r}; serving no sites until it is right"));
        }
        let k = known(settings);
        let Some((v4, v6)) = bind(&k, 80, None) else { return Err("port 80".into()) };
        // phaid lets 443 go with 80; one it keeps (/etc/phai/no-https: then it has none) or a
        // port held by something else leaves this server HTTP only, said in its status
        let tls_ports = bind(&k, 443, Some(10));
        // root no longer: groups, then gid, then uid, so it cannot come back
        // SAFETY: plain system calls on values read above.
        unsafe {
            if setgroups(0, std::ptr::null()) != 0 || setgid(who.1) != 0 || setuid(who.0) != 0 {
                return Err(format!("could not become {name}: {}", io::Error::last_os_error()));
            }
            if getuid() == 0 || setuid(0) == 0 {
                return Err("still root after setuid".into());
            }
        }
        let tls = match (&tls_ports, load_tls()) {
            (None, _) => None,
            (Some(_), Ok(c)) => Some(Arc::new(c)),
            (Some(_), Err(e)) => {
                log(&format!("HTTPS waits for its certificate: {e}"));
                None
            }
        };
        log(&format!(
            "serving {} sites on port 80{} as {name} ({})",
            k.settings.sites.len(),
            if tls_ports.is_some() { " and 443" } else { " (443 not had: HTTP only)" },
            if v6.is_some() { "IPv4 and IPv6" } else { "IPv4" }
        ));
        status(if reason.is_some() { "settings" } else { "serving" }, &k, reason.as_deref());
        put(NAMES, &dns_names(&k.settings, &k.domain).iter().map(|n| format!("{n}\n")).collect::<String>());
        let shared = Arc::new(Shared {
            known: RwLock::new(Arc::new(k)),
            tls: RwLock::new(tls),
            stats: Mutex::new((Stats::from_json(&std::fs::read_to_string(STATS).unwrap_or_default()), false)),
            logs: Mutex::new(HashMap::new()),
            places: Arc::new(Places::default()),
            said: Mutex::new((None, 0)),
            offset: AtomicI32::new(phai_sys::tz::local_offset(now() as i64)),
        });
        let plain = std::iter::once(v4).chain(v6).map(|l| (l, false));
        let secure = tls_ports.into_iter().flat_map(|(a, b)| std::iter::once(a).chain(b)).map(|l| (l, true));
        for (l, https) in plain.chain(secure) {
            let sh = shared.clone();
            std::thread::Builder::new().name(if https { "accept-tls" } else { "accept" }.into()).spawn(move || accept(l, sh, https)).map_err(|e| e.to_string())?;
        }
        watch(shared)
    }

    fn mtime(p: &str) -> Option<SystemTime> {
        std::fs::metadata(p).and_then(|m| m.modified()).ok()
    }

    /// Every 2 s: the settings again when they changed or SIGHUP came; the day's numbers written
    /// when they changed; the time zone looked at again. Stopped (SIGTERM): the names Phai DNS
    /// answers for the sites taken away first, and the day's numbers kept.
    fn watch(shared: Arc<Shared>) -> Result<(), String> {
        let files = [SETTINGS, DNS_SETTINGS, DHCP_SETTINGS, "/etc/hostname"];
        let mut seen: Vec<Option<SystemTime>> = files.iter().map(|f| mtime(f)).collect();
        let mut names = String::new();
        let tls_files = [TLS_CERT, TLS_KEY, TLS_CA];
        let mut tls_seen: Vec<Option<SystemTime>> = tls_files.iter().map(|f| mtime(f)).collect();
        let mut tls_said = String::new();
        loop {
            for _ in 0..20 {
                if STOP.load(Ordering::SeqCst) {
                    put(NAMES, "");
                    put(STATUS, "state = stopped\n");
                    let json = shared.stats.lock().unwrap_or_else(|e| e.into_inner()).0.to_json();
                    put(STATS, &json);
                    log("stopped");
                    std::process::exit(0);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let now_seen: Vec<Option<SystemTime>> = files.iter().map(|f| mtime(f)).collect();
            if RELOAD.swap(false, Ordering::SeqCst) || now_seen != seen {
                seen = now_seen;
                let last = shared.known.read().unwrap_or_else(|e| e.into_inner()).settings.clone();
                let (settings, reason) = load(Some(&last));
                match &reason {
                    Some(r) => log(&format!("{SETTINGS}: {r}; keeping the sites as they were")),
                    None => log(&format!("settings read: {} sites", settings.sites.len())),
                }
                let k = known(settings);
                status(if reason.is_some() { "settings" } else { "serving" }, &k, reason.as_deref());
                *shared.known.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(k);
                // a removed site's log is closed
                shared.logs.lock().unwrap_or_else(|e| e.into_inner()).clear();
            }
            // HTTPS's certificate made again by phaid (a site's new name, the year's renewal):
            // the next connection takes it, those open keep theirs
            let tls_now: Vec<Option<SystemTime>> = tls_files.iter().map(|f| mtime(f)).collect();
            if tls_now != tls_seen {
                tls_seen = tls_now;
                match load_tls() {
                    Ok(c) => {
                        *shared.tls.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(c));
                        log("HTTPS: the certificate read again");
                        tls_said.clear();
                    }
                    Err(e) if e != tls_said => {
                        log(&format!("HTTPS: {e}; keeping the certificate it had"));
                        tls_said = e;
                    }
                    Err(_) => {}
                }
            }
            let k = shared.known.read().unwrap_or_else(|e| e.into_inner()).clone();
            let n: String = dns_names(&k.settings, &k.domain).iter().map(|n| format!("{n}\n")).collect();
            if n != names {
                put(NAMES, &n);
                names = n;
            }
            let json = {
                let mut st = shared.stats.lock().unwrap_or_else(|e| e.into_inner());
                std::mem::replace(&mut st.1, false).then(|| st.0.to_json())
            };
            if let Some(j) = json {
                put(STATS, &j);
            }
            shared.offset.store(phai_sys::tz::local_offset(now() as i64), Ordering::Relaxed);
        }
    }

    fn accept(l: TcpListener, shared: Arc<Shared>, https: bool) {
        loop {
            let (s, peer) = match l.accept() {
                Ok(x) => x,
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            };
            // every place held: this one waits here, those after it in the kernel's queue
            let seat = loop {
                match shared.places.come(peer.ip()) {
                    Err(No::Full) => std::thread::sleep(Duration::from_millis(20)),
                    x => break x,
                }
            };
            let Ok(seat) = seat else {
                refuse(s, https);
                crowded(&shared, &peer);
                continue;
            };
            let sh = shared.clone();
            // the place goes back when the thread ends, or was never begun
            let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(move || {
                let seat = Arc::new(seat);
                if https {
                    secure(s, peer, &sh, &seat);
                } else {
                    answer(s, peer, &sh, false, &seat);
                }
            });
        }
    }

    /// Tells a connection that gets no place, never waiting for it: over HTTP the page of a full
    /// server when it fits in the socket, over HTTPS only the end (a handshake is work).
    fn refuse(mut s: TcpStream, https: bool) {
        if !https && s.set_nonblocking(true).is_ok() {
            let _ = busy().write_to(&mut s, now(), false);
            let _ = s.shutdown(Shutdown::Write);
            // what it had sent, read: closing with it unread would take our page back (a reset)
            let _ = s.read(&mut [0u8; 8192]);
        }
    }

    fn busy() -> Response {
        page(503, busy_page()).with("Retry-After", "10")
    }

    /// Says in the log which address was held back, at most once a minute.
    fn crowded(shared: &Shared, peer: &SocketAddr) {
        let mut m = shared.said.lock().unwrap_or_else(|e| e.into_inner());
        m.1 += 1;
        if m.0.is_none_or(|t| t.elapsed() >= Duration::from_secs(60)) {
            log(&format!("crowded: {} holds {PER_ADDRESS} connections or more and gets no more now ({} refused since the last line)", peer_ip(peer), m.1));
            *m = (Some(Instant::now()), 0);
        }
    }

    /// A reader that gives up when the whole request has taken too long: each read may wait only
    /// for what is left of the time (a byte now and then would otherwise hold a thread for ever,
    /// and a read begun just before the end could wait a whole timeout more), and at most `idle`.
    /// A body passed on to a program is given a day, each piece `idle` (a large upload).
    struct Deadline<C: Conn> {
        inner: C,
        until: Instant,
        idle: Duration,
    }

    impl<C: Conn> Read for Deadline<C> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let left = self.until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "the request took too long"));
            }
            self.inner.read_timeout(Some(left.min(self.idle)))?;
            self.inner.read(buf)
        }
    }

    fn page(status: u16, html: String) -> Response {
        Response::html(status, html).with("Server", SERVER)
    }

    fn peer_ip(p: &SocketAddr) -> String {
        match p {
            SocketAddr::V6(v) => v.ip().to_ipv4_mapped().map(|a| a.to_string()).unwrap_or_else(|| v.ip().to_string()),
            SocketAddr::V4(v) => v.ip().to_string(),
        }
    }

    /// One request on `s` (`https`: the plain end of a TLS connection's relay) and its answer.
    fn answer<C: Conn>(s: C, peer: SocketAddr, shared: &Shared, https: bool, seat: &Seat) {
        let started = Instant::now();
        let _ = s.read_timeout(Some(Duration::from_secs(REQUEST_SECONDS)));
        let _ = s.write_timeout(Some(Duration::from_secs(WRITE_SECONDS)));
        let Ok(read_half) = s.dup() else { return };
        let mut r = BufReader::new(Deadline { inner: read_half, until: started + Duration::from_secs(REQUEST_SECONDS), idle: Duration::from_secs(REQUEST_SECONDS) });
        let mut w = s;
        // the head first: a site that passes requests on takes the body a piece at a time
        let mut req = match phai_http::read_request_head(&mut r, &phai_http::Limits::default()) {
            Ok(Some(req)) => req,
            Ok(None) => return,
            Err(e) => {
                if let Some(res) = phai_http::error_response(&e) {
                    let _ = res.with("Server", SERVER).write_to(&mut w, now(), false);
                }
                let _ = w.close(Shutdown::Both);
                return;
            }
        };
        let k = shared.known.read().unwrap_or_else(|e| e.into_inner()).clone();
        let head = req.method == "HEAD";
        let host = host_of(req.header("host"));
        let route = route(&k.settings, &k.domain, host.as_deref(), &req.path);
        // all places held: this one was let in to be heard, and only /phai/ is answered from there
        if !matches!(route, Route::Phai) && !seat.settle(Duration::from_secs(PLACE_SECONDS)) {
            let _ = busy().write_to(&mut w, now(), head);
            let _ = w.close(Shutdown::Both);
            return;
        }
        // its body has its whole time from here, not what the wait for a place left of it
        r.get_mut().until = Instant::now() + Duration::from_secs(REQUEST_SECONDS);
        // a site that is HTTPS only sends HTTP there (while this server has HTTPS to give):
        // 301 for a page, 308 for anything else, which keeps the method and the body
        if !https && route.site().is_some_and(|s| s.https_only) && shared.tls.read().unwrap_or_else(|e| e.into_inner()).is_some() {
            let to = https_location(host.as_deref(), &k.server, &req.target);
            let res = Response::new(if req.method == "GET" || head { 301 } else { 308 }).with("Location", &to).with("Server", SERVER);
            let site = route.site().map(|s| s.id.clone()).unwrap_or_default();
            let st = send(&mut w, res, head);
            let _ = w.close(Shutdown::Both);
            let (_, when) = local(now(), shared.offset.load(Ordering::Relaxed));
            write_log(shared, &site, &log_line(&when, &peer_ip(&peer), &req.method, &req.target, st, 0, started.elapsed().as_millis() as u64));
            return;
        }
        // a site that passes on, and a PHP site, take the body a piece at a time
        let streams = matches!(route, Route::Pass(..)) || matches!(route, Route::File(site, _) if site.php);
        if !streams {
            // every other answer reads the body whole, at most Limits::default's
            if let Err(e) = phai_http::read_request_body(&mut r, &mut req, &phai_http::Limits::default()) {
                if let Some(res) = phai_http::error_response(&e) {
                    let _ = res.with("Server", SERVER).write_to(&mut w, now(), false);
                }
                let _ = w.close(Shutdown::Both);
                return;
            }
        }
        // when the answer began (a file's head written): the day's slowest page is by this
        let mut began: Option<Instant> = None;
        let get = req.method == "GET" || head;
        let (site, status, bytes) = match route {
            Route::Pass(site, rest) => {
                let (st, n) = pass(&mut r, &mut w, &req, &peer, site, &rest, &k, host.as_deref(), &mut began, https);
                (site.id.clone(), st, n)
            }
            Route::Phai => {
                let turn = seat.phai(Duration::from_secs(PLACE_SECONDS));
                let res = if turn.is_none() { Ok(busy()) } else { to_phaid(&req, &peer, https) }.unwrap_or_else(|_| page(502, error_page(502)));
                let _ = res.write_to(&mut w, now(), head);
                let _ = w.close(Shutdown::Both);
                return;
            }
            Route::File(site, rest) if site.php => {
                let (st, n) = php(&mut r, &mut w, &req, &peer, site, &rest, &k, host.as_deref(), &mut began, https);
                (site.id.clone(), st, n)
            }
            Route::File(site, _) if !get => (site.id.clone(), send(&mut w, page(405, error_page(405)).with("Allow", "GET, HEAD"), head), 0),
            Route::File(site, rest) => {
                let (st, n) = file(&mut w, &req, site, &rest, head, &mut began);
                (site.id.clone(), st, n)
            }
            Route::Off(site) => (site.id.clone(), send(&mut w, page(503, error_page(503)), head), 0),
            Route::Slash(to) => (OWN.into(), send(&mut w, redirect(&to, &req.query), head), 0),
            Route::Welcome if get => (OWN.into(), send(&mut w, page(200, welcome(&k.server, &k.domain, &k.settings)), head), 0),
            Route::Welcome => (OWN.into(), send(&mut w, page(405, error_page(405)).with("Allow", "GET, HEAD"), head), 0),
            Route::NotFound => (OWN.into(), send(&mut w, page(404, error_page(404)), head), 0),
            Route::Bad => (OWN.into(), send(&mut w, page(400, error_page(400)), head), 0),
        };
        let _ = w.close(Shutdown::Both);
        let ms = started.elapsed().as_millis() as u64;
        let (day, when) = local(now(), shared.offset.load(Ordering::Relaxed));
        write_log(shared, &site, &log_line(&when, &peer_ip(&peer), &req.method, &req.target, status, bytes, ms));
        let mut st = shared.stats.lock().unwrap_or_else(|e| e.into_inner());
        let path = req.path.chars().take(200).collect::<String>();
        let first = began.map(|b| b.duration_since(started).as_millis() as u64).unwrap_or(ms);
        st.0.record(day, &site, &path, status, bytes, first);
        st.1 = true;
    }

    /// Writes a small answer; its status.
    fn send<C: Conn>(w: &mut C, res: Response, head: bool) -> u16 {
        let _ = res.write_to(w, now(), head);
        res.status
    }

    /// 301 to `to` with the request's query kept.
    fn redirect(to: &str, query: &str) -> Response {
        let loc = if query.is_empty() { to.to_string() } else { format!("{to}?{query}") };
        Response::new(301).with("Location", &loc).with("Server", SERVER)
    }

    /// A file of a site: its status and the bytes of the file sent.
    fn file<C: Conn>(w: &mut C, req: &Request, site: &Site, rest: &str, head: bool, began: &mut Option<Instant>) -> (u16, u64) {
        let path = match find(Path::new(&site.folder), rest) {
            Found::File(p) => p,
            Found::Slash => {
                let to = phai_web::folder_location(&req.path);
                return (send(w, redirect(&to, &req.query), head), 0);
            }
            Found::NotFound => return (send(w, page(404, error_page(404)), head), 0),
        };
        let opened = File::open(&path).and_then(|f| f.metadata().map(|m| (f, m)));
        let Ok((mut f, meta)) = opened else {
            // there but not readable by nobody (0600, a folder closed to others)
            return (send(w, page(403, error_page(403)), head), 0);
        };
        let mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
        let ask = |n: &str| req.header(n).map(str::to_string);
        let p = plan(&ask, &path.to_string_lossy(), meta.len(), mtime);
        let mut res = Response::new(p.status).with("Server", SERVER);
        res.headers.extend(p.headers);
        let head_written = w.write_all(&res.head_bytes(now(), p.len));
        *began = Some(Instant::now());
        if head_written.is_err() || head || p.len == 0 {
            return (p.status, 0);
        }
        if f.seek(SeekFrom::Start(p.start)).is_err() {
            return (500, 0);
        }
        // a piece at a time: a film is never all in memory
        let mut left = p.len;
        let mut sent = 0;
        let mut buf = vec![0u8; 64 << 10];
        while left > 0 {
            let want = buf.len().min(left as usize);
            let n = match f.read(&mut buf[..want]) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            if w.write_all(&buf[..n]).is_err() {
                break;
            }
            sent += n as u64;
            left -= n as u64;
        }
        (p.status, sent)
    }

    /// How long a site's program may take to begin its answer, and to send each piece after.
    const ANSWER_SECONDS: u64 = 60;
    /// A tunnel (WebSocket) with nothing passing either way this long is closed; WebSocket's
    /// pings keep a live one open.
    const TUNNEL_IDLE: u64 = 600;

    /// Bytes from one side to the other in pieces of 64 KiB: how many, and which side failed
    /// (`Some(true)`: reading, `Some(false)`: writing), `None` when the reader ended.
    fn copy(from: &mut dyn Read, to: &mut dyn Write) -> (u64, Option<bool>) {
        let mut buf = vec![0u8; 64 << 10];
        let mut n = 0u64;
        loop {
            let k = match from.read(&mut buf) {
                Ok(0) => return (n, None),
                Ok(k) => k,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return (n, Some(true)),
            };
            if to.write_all(&buf[..k]).is_err() {
                return (n, Some(false));
            }
            n += k as u64;
        }
    }

    /// A site that passes requests on (stage ว2): the request to its program (docs/web.md), the
    /// body a piece at a time as it comes (an upload of any size, `Expect: 100-continue`
    /// answered here), the program's answer back a piece at a time (chunked again for an HTTP/1.1
    /// asker when its length is not known), and an upgrade (WebSocket) the program agrees to
    /// carried both ways until either side ends or it is idle [`TUNNEL_IDLE`]. Its status and the
    /// bytes of its body sent back.
    #[allow(clippy::too_many_arguments)]
    fn pass<C: Conn>(r: &mut BufReader<Deadline<C>>, w: &mut C, req: &Request, peer: &SocketAddr, site: &Site, rest: &str, k: &Known, host: Option<&str>, began: &mut Option<Instant>, https: bool) -> (u16, u64) {
        use phai_http::{Chunked, ChunkedWriter, Framing};
        let head = req.method == "HEAD";
        let to = site.pass.clone().unwrap_or_default();
        let fail = |w: &mut C, st: u16| (send(w, page(st, pass_error_page(st, &to)), head), 0);
        // CONNECT would make this a tunnel to anywhere; TRACE echoes cookies back
        if req.method == "CONNECT" || req.method == "TRACE" {
            return (send(w, page(405, error_page(405)), head), 0);
        }
        let Ok(body) = phai_http::request_framing(req) else { return (send(w, page(400, error_page(400)), head), 0) };
        let websocket = wants_websocket(req);
        let target = pass_target(site, &req.path, &req.query, rest);
        let text = match pass_head(&req.method, &target, &req.headers, &peer_ip(peer), host, site, &k.server, body, https, websocket) {
            Ok(t) => t,
            Err(st) => return fail(w, st),
        };
        let Ok(addr) = to.parse::<SocketAddr>() else { return fail(w, 502) };
        let Ok(mut up) = TcpStream::connect_timeout(&addr, Duration::from_secs(5)) else { return fail(w, 502) };
        let _ = up.set_write_timeout(Some(Duration::from_secs(WRITE_SECONDS)));
        let _ = up.set_read_timeout(Some(Duration::from_secs(ANSWER_SECONDS)));
        // the body may take as long as it takes, each piece within WRITE_SECONDS
        {
            let d = r.get_mut();
            d.until = Instant::now() + Duration::from_secs(86400);
            d.idle = Duration::from_secs(WRITE_SECONDS);
        }
        if body != Framing::None && req.header("expect").is_some_and(|e| e.eq_ignore_ascii_case("100-continue")) {
            let _ = w.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        }
        if up.write_all(text.as_bytes()).is_err() {
            return fail(w, 502);
        }
        let (got, failed) = match body {
            Framing::Length(n) => {
                let (c, f) = copy(&mut (&mut *r).take(n), &mut up);
                (c, if f.is_none() && c < n { Some(true) } else { f })
            }
            Framing::Chunked => {
                let mut cw = ChunkedWriter::new(&mut up);
                let (c, f) = copy(&mut Chunked::new(r), &mut cw);
                if f.is_none() && cw.finish().is_err() {
                    (c, Some(false))
                } else {
                    (c, f)
                }
            }
            _ => (0, None),
        };
        match failed {
            // the asker stopped sending, or sent a body that breaks its framing
            Some(true) => {
                log(&format!("{}: the request's body ended after {got} bytes", site.id));
                return (send(w, page(400, error_page(400)), head), 0);
            }
            Some(false) => return fail(w, 502),
            None => {}
        }
        let Ok(clone) = up.try_clone() else { return fail(w, 502) };
        let mut ur = BufReader::new(clone);
        // the answer's head; 100 and 103 are not passed back (Expect was answered here)
        let mut res = None;
        for _ in 0..8 {
            match phai_http::read_response_head(&mut ur) {
                Ok(x) if x.status != 101 && x.status < 200 => continue,
                Ok(x) => {
                    res = Some(x);
                    break;
                }
                Err(phai_http::Error::Io(e)) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => return fail(w, 504),
                Err(_) => return fail(w, 502),
            }
        }
        let Some(res) = res else { return fail(w, 502) };
        let mut back = Response::new(res.status);
        back.headers = pass_back(&res.headers);
        if back.header("Server").is_none() {
            back.headers.push(("Server".into(), SERVER.into()));
        }
        if res.status == 101 {
            // a 101 not asked for, or to something else than was asked, is the program's mistake
            if !websocket || !agreed(&res.headers) {
                return fail(w, 502);
            }
            back.headers.push(("Upgrade".into(), WEBSOCKET.into()));
            back.headers.push(("Connection".into(), "Upgrade".into()));
            if w.write_all(&back.head_framed(now(), Framing::None)).is_err() {
                return (101, 0);
            }
            *began = Some(Instant::now());
            return (101, tunnel(r, w, ur, up));
        }
        let Ok(framing) = phai_http::response_framing(&res, head) else { return fail(w, 502) };
        let out = match framing {
            Framing::Length(n) => Framing::Length(n),
            Framing::None => Framing::None,
            _ if req.minor >= 1 => Framing::Chunked,
            _ => Framing::Close,
        };
        if w.write_all(&back.head_framed(now(), out)).is_err() {
            return (res.status, 0);
        }
        *began = Some(Instant::now());
        let (sent, _) = match (framing, out) {
            (Framing::None, _) => (0, None),
            (Framing::Length(n), _) => copy(&mut (&mut ur).take(n), w),
            (Framing::Chunked, Framing::Chunked) | (Framing::Close, Framing::Chunked) => {
                let mut cw = ChunkedWriter::new(w);
                let (c, f) = if framing == Framing::Chunked { copy(&mut Chunked::new(&mut ur), &mut cw) } else { copy(&mut ur, &mut cw) };
                // the last chunk only after the whole body: an asker sees a cut one as cut
                if f.is_none() {
                    let _ = cw.finish();
                }
                (c, f)
            }
            (Framing::Chunked, _) => copy(&mut Chunked::new(&mut ur), w),
            (Framing::Close, _) => copy(&mut ur, w),
        };
        (res.status, sent)
    }

    /// PHP-FPM's socket (stage ว3): phaid's service phai-php, its group phai-web (docs/web.md).
    const PHP_SOCKET: &str = "/run/phai-php/php.sock";
    /// How long a PHP script may take to begin its answer, and each piece after (a report of a
    /// year in Phai ERP); PHP's own max_execution_time ends it before.
    const PHP_SECONDS: u64 = 300;
    /// An answer of PHP's at most this long is sent with its length; a longer one is chunked.
    const PHP_HELD: usize = 256 << 10;
    /// The CGI head of PHP's answer at most this long.
    const PHP_HEAD_MAX: usize = 64 << 10;

    /// A site of PHP (stage ว3, `php = yes`): a `.php` file (or the site's `index.php` for a
    /// path that is no file) run by PHP-FPM over FastCGI ([`phai_web::fastcgi`]), the body
    /// to it a piece at a time (a body of unknown length: 411, as PHP needs CONTENT_LENGTH), its
    /// answer back with its length when short, chunked when long; any other file sent as it is.
    /// What PHP writes to its STDERR goes to phai-web's log (the first lines). Its status and the
    /// bytes of the body sent back.
    #[allow(clippy::too_many_arguments)]
    fn php<C: Conn>(r: &mut BufReader<Deadline<C>>, w: &mut C, req: &Request, peer: &SocketAddr, site: &Site, rest: &str, k: &Known, host: Option<&str>, began: &mut Option<Instant>, https: bool) -> (u16, u64) {
        use phai_http::{ChunkedWriter, Framing};
        use phai_web::fastcgi::{self as cgi, Php};
        let head = req.method == "HEAD";
        let get = req.method == "GET" || head;
        if req.method == "CONNECT" || req.method == "TRACE" {
            return (send(w, page(405, error_page(405)), head), 0);
        }
        let (file, name, info) = match cgi::php_target(Path::new(&site.folder), rest) {
            Php::Script { file, name, info } => (file, name, info),
            Php::File(_) | Php::Slash if get => return file(w, req, site, rest, head, began),
            Php::File(_) | Php::Slash => return (send(w, page(405, error_page(405)).with("Allow", "GET, HEAD"), head), 0),
            Php::NotFound => return (send(w, page(404, error_page(404)), head), 0),
        };
        let length = match phai_http::request_framing(req) {
            Ok(Framing::Length(n)) => n,
            Ok(Framing::None) => 0,
            Ok(_) => return (send(w, page(411, php_error_page(411)), head), 0),
            Err(_) => return (send(w, page(400, error_page(400)), head), 0),
        };
        let Ok(mut up) = UnixStream::connect(PHP_SOCKET) else {
            log(&format!("{}: PHP is not running ({PHP_SOCKET})", site.id));
            return (send(w, page(503, php_error_page(503)), head), 0);
        };
        let _ = up.set_write_timeout(Some(Duration::from_secs(WRITE_SECONDS)));
        let _ = up.set_read_timeout(Some(Duration::from_secs(PHP_SECONDS)));
        let prefix = match &site.kind {
            Kind::Path(p) => p.as_str(),
            _ => "",
        };
        let script_name = format!("{prefix}{name}");
        let peer_ip = peer_ip(peer);
        let server = host.map(str::to_string).unwrap_or_else(|| k.server.clone());
        let call = cgi::Call {
            method: &req.method,
            target: &req.target,
            query: &req.query,
            minor: req.minor,
            headers: &req.headers,
            file: &file,
            name: &script_name,
            info: &info,
            root: &site.folder,
            server: &server,
            peer: &peer_ip,
            peer_port: peer.port(),
            https,
            length: (length > 0 || !get).then_some(length),
        };
        let mut start = cgi::begin();
        start.extend(cgi::stream(cgi::PARAMS, &cgi::pairs(&cgi::params(&call))));
        start.extend(cgi::record(cgi::PARAMS, &[]));
        if up.write_all(&start).is_err() {
            return (send(w, page(502, php_error_page(502)), head), 0);
        }
        // the body: each piece within WRITE_SECONDS, as long as it takes in all
        {
            let d = r.get_mut();
            d.until = Instant::now() + Duration::from_secs(86400);
            d.idle = Duration::from_secs(WRITE_SECONDS);
        }
        if length > 0 && req.header("expect").is_some_and(|e| e.eq_ignore_ascii_case("100-continue")) {
            let _ = w.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        }
        let mut left = length;
        let mut buf = vec![0u8; 32 << 10];
        while left > 0 {
            let want = buf.len().min(left as usize);
            let n = match r.read(&mut buf[..want]) {
                Ok(0) | Err(_) => {
                    log(&format!("{}: the request's body ended after {} bytes", site.id, length - left));
                    let _ = up.write_all(&cgi::record(cgi::ABORT_REQUEST, &[]));
                    return (send(w, page(400, error_page(400)), head), 0);
                }
                Ok(n) => n,
            };
            if up.write_all(&cgi::record(cgi::STDIN, &buf[..n])).is_err() {
                return (send(w, page(502, php_error_page(502)), head), 0);
            }
            left -= n as u64;
        }
        if up.write_all(&cgi::record(cgi::STDIN, &[])).is_err() {
            return (send(w, page(502, php_error_page(502)), head), 0);
        }
        // the answer: STDOUT's head first, STDERR to the log, END_REQUEST at the end
        let mut ur = BufReader::new(up);
        let mut out: Vec<u8> = Vec::new();
        let mut said = 0;
        let mut ended = None;
        let next = |ur: &mut BufReader<UnixStream>, said: &mut usize| -> Result<Vec<u8>, u16> {
            loop {
                match cgi::read_record(ur) {
                    Ok((cgi::STDOUT, b)) => return Ok(b),
                    Ok((cgi::STDERR, b)) => {
                        if *said < 10 && !b.is_empty() {
                            *said += 1;
                            let t: String = String::from_utf8_lossy(&b).chars().map(|c| if c.is_control() { ' ' } else { c }).take(500).collect();
                            log(&format!("{}: PHP: {t}", site.id));
                        }
                    }
                    Ok((cgi::END_REQUEST, b)) => return Err(match cgi::end_of(&b).1 {
                        0 => 0,
                        _ => 503,
                    }),
                    Ok(_) => {}
                    Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => return Err(504),
                    Err(_) => return Err(502),
                }
            }
        };
        let (status, fields, used) = loop {
            match next(&mut ur, &mut said) {
                Ok(b) => out.extend_from_slice(&b),
                Err(e) => {
                    ended = Some(e);
                    if out.is_empty() || e != 0 {
                        let st = if e == 0 { 502 } else { e };
                        return (send(w, page(st, php_error_page(st)), head), 0);
                    }
                }
            }
            match cgi::cgi_head(&out) {
                Some(Ok(h)) => break h,
                Some(Err(())) => {
                    log(&format!("{}: PHP's answer has no head that can be read", site.id));
                    return (send(w, page(502, php_error_page(502)), head), 0);
                }
                None if out.len() > PHP_HEAD_MAX || ended.is_some() => return (send(w, page(502, php_error_page(502)), head), 0),
                None => {}
            }
        };
        out.drain(..used);
        // hold a short answer whole, to send it with its length
        while ended.is_none() && out.len() <= PHP_HELD {
            match next(&mut ur, &mut said) {
                Ok(b) => out.extend_from_slice(&b),
                Err(e) => ended = Some(e),
            }
        }
        if let Some(e) = ended.filter(|e| *e != 0) {
            // PHP stopped before its answer's end, and nothing is sent yet
            return (send(w, page(e, php_error_page(e)), head), 0);
        }
        let mut back = Response::new(status);
        back.headers = fields.into_iter().filter(|(n, _)| !cgi::dropped_field(n) && !n.eq_ignore_ascii_case("content-length")).collect();
        if back.header("Server").is_none() {
            back.headers.push(("Server".into(), SERVER.into()));
        }
        let no_body = head || status == 204 || status == 304;
        let framing = if no_body {
            Framing::None
        } else if ended.is_some() {
            Framing::Length(out.len() as u64)
        } else if req.minor >= 1 {
            Framing::Chunked
        } else {
            Framing::Close
        };
        if w.write_all(&back.head_framed(now(), framing)).is_err() {
            return (status, 0);
        }
        *began = Some(Instant::now());
        if no_body {
            return (status, 0);
        }
        let mut sent = 0u64;
        match framing {
            Framing::Length(_) | Framing::Close => {
                if w.write_all(&out).is_err() {
                    return (status, 0);
                }
                sent += out.len() as u64;
                if framing == Framing::Close {
                    while let Ok(b) = next(&mut ur, &mut said) {
                        if w.write_all(&b).is_err() {
                            break;
                        }
                        sent += b.len() as u64;
                    }
                }
            }
            _ => {
                let mut cw = ChunkedWriter::new(&mut *w);
                if cw.write_all(&out).is_err() {
                    return (status, 0);
                }
                sent += out.len() as u64;
                let whole = loop {
                    match next(&mut ur, &mut said) {
                        Ok(b) => {
                            if b.is_empty() {
                                continue;
                            }
                            if cw.write_all(&b).is_err() {
                                break false;
                            }
                            sent += b.len() as u64;
                        }
                        Err(e) => break e == 0,
                    }
                };
                // the last chunk only after the whole answer: an asker sees a cut one as cut
                if whole {
                    let _ = cw.finish();
                }
            }
        }
        (status, sent)
    }

    /// An upgraded connection (WebSocket): the asker's bytes to the program in a thread of its
    /// own, the program's back here, what each had sent with its head first. When the program
    /// ends, both connections close; when the asker stops sending, the program is told (its
    /// writing half closed) and may still answer. Either side quiet for [`TUNNEL_IDLE`]: closed.
    /// The bytes the program sent.
    fn tunnel<C: Conn>(r: &mut BufReader<Deadline<C>>, w: &mut C, mut ur: BufReader<TcpStream>, up: TcpStream) -> u64 {
        let idle = Some(Duration::from_secs(TUNNEL_IDLE));
        let early_c = r.buffer().to_vec();
        let early_u = ur.buffer().to_vec();
        let (Ok(mut from_c), Ok(mut to_u)) = (w.dup(), up.try_clone()) else { return 0 };
        let _ = from_c.read_timeout(idle);
        let _ = ur.get_mut().set_read_timeout(idle);
        if to_u.write_all(&early_c).is_err() || w.write_all(&early_u).is_err() {
            return 0;
        }
        let ahead = std::thread::Builder::new().stack_size(64 << 10).spawn(move || {
            copy(&mut from_c, &mut to_u);
            let _ = to_u.shutdown(Shutdown::Write);
        });
        let (n, _) = copy(ur.get_mut(), w);
        let _ = w.close(Shutdown::Both);
        let _ = up.shutdown(Shutdown::Both);
        if let Ok(t) = ahead {
            let _ = t.join();
        }
        n + early_u.len() as u64
    }

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }
    const POLLIN: i16 = 0x1;
    const POLLOUT: i16 = 0x4;
    const POLLERR: i16 = 0x8;
    const POLLHUP: i16 = 0x10;
    /// The most of the client's bytes held for the answering side before its records wait.
    const RELAY_HELD: usize = 1 << 20;

    /// The TCP stream under TLS. During the handshake each read waits only for what is left of
    /// [`REQUEST_SECONDS`] in all (a client sending a byte now and then is cut, as over HTTP);
    /// after it, the socket's own timeout ([`WRITE_SECONDS`]) is for a record begun to come whole.
    struct Wire {
        s: TcpStream,
        until: std::rc::Rc<std::cell::Cell<Option<Instant>>>,
    }

    impl Read for Wire {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if let Some(u) = self.until.get() {
                let left = u.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "the handshake took too long"));
                }
                self.s.set_read_timeout(Some(left))?;
            }
            self.s.read(buf)
        }
    }

    impl Write for Wire {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.s.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.s.flush()
        }
    }

    /// An HTTPS connection: the TLS handshake, then a relay between the TLS records and a plain
    /// socket pair, whose other end is answered by [`answer`] in a thread of its own exactly as
    /// HTTP is. No certificate yet: the connection is closed.
    fn secure(s: TcpStream, peer: SocketAddr, shared: &Arc<Shared>, seat: &Arc<Seat>) {
        use std::os::fd::AsRawFd;
        let cfg = shared.tls.read().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(cfg) = cfg else {
            let _ = s.shutdown(Shutdown::Both);
            return;
        };
        let _ = s.set_write_timeout(Some(Duration::from_secs(WRITE_SECONDS)));
        let Ok(raw) = s.try_clone() else { return };
        let until = std::rc::Rc::new(std::cell::Cell::new(Some(Instant::now() + Duration::from_secs(REQUEST_SECONDS))));
        let mut tls = match phai_tls::Tls::accept(Wire { s, until: until.clone() }, &cfg) {
            Ok(t) => t,
            Err(_) => {
                let _ = raw.shutdown(Shutdown::Both);
                return;
            }
        };
        until.set(None);
        let _ = raw.set_read_timeout(Some(Duration::from_secs(WRITE_SECONDS)));
        let Ok((mine, theirs)) = UnixStream::pair() else { return };
        let (sh, seat) = (shared.clone(), seat.clone());
        let Ok(inner) = std::thread::Builder::new().stack_size(256 << 10).spawn(move || answer(theirs, peer, &sh, true, &seat)) else { return };
        relay(&mut tls, raw.as_raw_fd(), &mine);
        drop(mine);
        let _ = tls.close();
        let _ = raw.shutdown(Shutdown::Both);
        let _ = inner.join();
    }

    /// Bytes both ways between the client's TLS records and `mine`, the plain end that is
    /// answered, in one thread: poll says which side has something, one record is read at a
    /// time (never waiting for a second one while the answer has bytes to send). The client's
    /// bytes are held at most [`RELAY_HELD`] before its records wait (an upload faster than the
    /// answer reads). It ends when the answering side closes, or nothing passes for
    /// [`TUNNEL_IDLE`]; the client's close_notify closes the answering side's reading half.
    fn relay(tls: &mut phai_tls::Tls<Wire>, raw_fd: i32, mine: &UnixStream) {
        use std::os::fd::AsRawFd;
        if mine.set_nonblocking(true).is_err() {
            return;
        }
        let mut held: Vec<u8> = Vec::new();
        let mut buf = vec![0u8; 16 << 10];
        let mut client_open = true;
        let mut told_end = false;
        let mut quiet = Instant::now();
        loop {
            let want_client = client_open && held.len() < RELAY_HELD;
            // a side not waited on is left out (-1): its hang-up would wake poll again and again
            let mut fds = [
                PollFd { fd: if want_client { raw_fd } else { -1 }, events: POLLIN, revents: 0 },
                PollFd { fd: mine.as_raw_fd(), events: POLLIN | if held.is_empty() { 0 } else { POLLOUT }, revents: 0 },
            ];
            // SAFETY: two pollfd records that live through the call.
            let n = unsafe { poll(fds.as_mut_ptr(), 2, 1000) };
            if n < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return;
            }
            if n == 0 {
                if quiet.elapsed() >= Duration::from_secs(TUNNEL_IDLE) {
                    return;
                }
                continue;
            }
            quiet = Instant::now();
            // the answer first: it may have finished and closed, with its last bytes still to read
            if fds[1].revents & (POLLIN | POLLHUP | POLLERR) != 0 {
                loop {
                    match (&*mine).read(&mut buf) {
                        Ok(0) => return,
                        Ok(k) => {
                            if tls.write_all(&buf[..k]).is_err() {
                                return;
                            }
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                        Err(_) => return,
                    }
                }
            }
            if want_client && fds[0].revents & (POLLIN | POLLHUP | POLLERR) != 0 {
                match tls.read_one() {
                    Ok(open) => {
                        while tls.buffered() > 0 {
                            match tls.read(&mut buf) {
                                Ok(k) if k > 0 => held.extend_from_slice(&buf[..k]),
                                _ => break,
                            }
                        }
                        client_open = open;
                    }
                    Err(_) => return,
                }
            }
            if !held.is_empty() {
                match (&*mine).write(&held) {
                    Ok(k) => {
                        held.drain(..k);
                    }
                    Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                    // the answering side reads no more: what the client still sends goes nowhere
                    Err(_) => held.clear(),
                }
            }
            if !client_open && held.is_empty() && !told_end {
                let _ = mine.shutdown(Shutdown::Write);
                told_end = true;
            }
        }
    }

    /// `/phai/`: the request as it came, to phaid's pages on the loopback (its Host kept: the
    /// pages check a form's Origin against it), and phaid's answer back.
    fn to_phaid(req: &Request, peer: &SocketAddr, https: bool) -> io::Result<Response> {
        let mut s = TcpStream::connect_timeout(&PHAID.parse().map_err(|_| io::Error::other("PHAID"))?, Duration::from_secs(5))?;
        s.set_read_timeout(Some(Duration::from_secs(60)))?;
        s.set_write_timeout(Some(Duration::from_secs(REQUEST_SECONDS)))?;
        let mut out = format!("{} {} HTTP/1.1\r\n", req.method, req.target);
        for (n, v) in &req.headers {
            if !["connection", "content-length", "transfer-encoding", "keep-alive", "x-forwarded-for", "x-forwarded-proto"].contains(&n.as_str()) {
                out += &format!("{n}: {v}\r\n");
            }
        }
        // phaid believes these from this machine only: who asked, and over what (its pages send
        // HTTP to HTTPS and mark their cookie Secure by it)
        let proto = if https { "https" } else { "http" };
        out += &format!("X-Forwarded-For: {}\r\nX-Forwarded-Proto: {proto}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", peer_ip(peer), req.body.len());
        s.write_all(out.as_bytes())?;
        s.write_all(&req.body)?;
        let mut r = BufReader::new(s);
        let mut res = phai_http::read_response(&mut r, req.method == "HEAD").map_err(|e| io::Error::other(e.to_string()))?;
        // what is said again for this connection (date, length, close) is not passed twice; the
        // names as phaid wrote them (read back in small letters: `content-type` → `Content-Type`)
        res.headers.retain(|(n, _)| !["date", "content-length", "connection", "transfer-encoding", "keep-alive"].contains(&n.to_ascii_lowercase().as_str()));
        for (n, _) in res.headers.iter_mut() {
            *n = n.split('-').map(|w| w[..w.len().min(1)].to_ascii_uppercase() + &w[w.len().min(1)..]).collect::<Vec<_>>().join("-");
        }
        let _ = r.fill_buf();
        Ok(res)
    }

    /// One line in the site's log; past [`LOG_MAX`] the log is moved to `.1` (the older `.1` gone).
    fn write_log(shared: &Shared, site: &str, line: &str) {
        let mut logs = shared.logs.lock().unwrap_or_else(|e| e.into_inner());
        let path = format!("{LOGS}/{site}.log");
        if !logs.contains_key(site) {
            let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) else { return };
            let size = f.metadata().map(|m| m.len()).unwrap_or(0);
            logs.insert(site.to_string(), (f, size));
        }
        let Some((f, size)) = logs.get_mut(site) else { return };
        if *size + line.len() as u64 > LOG_MAX {
            let _ = std::fs::rename(&path, format!("{path}.1"));
            let Ok(nf) = std::fs::OpenOptions::new().create(true).append(true).open(&path) else {
                logs.remove(site);
                return;
            };
            *f = nf;
            *size = 0;
        }
        if f.write_all(line.as_bytes()).is_ok() {
            *size += line.len() as u64;
        }
    }
}
