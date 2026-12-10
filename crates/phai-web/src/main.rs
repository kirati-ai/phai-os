//! `phai-web`: Phai Server's เว็บเซิร์ฟเวอร์ role (blueprint 7.1 decision 50; docs/web.md).
//!
//!   phai-web serve    answer on port 80 in the foreground (phai-init runs it)
//!
//! It starts as root only to hold port 80 (waiting while phaid gives it up), then becomes `nobody`
//! before the first request. A thread per connection, at most 256 at once, each request read
//! within 10 s; a file is sent from the disk a piece at a time. `/phai/` goes to phaid's pages on
//! the loopback with the request's own Host (their check of Origin needs it).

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
    use phai_web::*;
    use std::collections::HashMap;
    use std::fs::File;
    use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, RwLock};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    const DNS_SETTINGS: &str = "/etc/phai/dns.conf";
    const DHCP_SETTINGS: &str = "/etc/phai/dhcp.conf";
    const MAX_CONNECTIONS: usize = 256;
    const REQUEST_SECONDS: u64 = 10;
    /// One write of a file's piece may wait this long for a slow reader.
    const WRITE_SECONDS: u64 = 30;
    const SERVER: &str = "Phai Web";
    /// The log and numbers of what the server answers itself (its list of sites, a name it has
    /// no site for).
    const OWN: &str = "_server";

    static RELOAD: AtomicBool = AtomicBool::new(false);
    static STOP: AtomicBool = AtomicBool::new(false);

    extern "C" {
        fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
        fn setgroups(n: usize, list: *const u32) -> i32;
        fn setgid(gid: u32) -> i32;
        fn setuid(uid: u32) -> i32;
        fn getuid() -> u32;
    }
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
        stats: Mutex<(Stats, bool)>,
        logs: Mutex<HashMap<String, (File, u64)>>,
        active: AtomicUsize,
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

    /// `nobody`'s uid and gid from /etc/passwd.
    fn nobody() -> Option<(u32, u32)> {
        let t = std::fs::read_to_string("/etc/passwd").ok()?;
        t.lines().find_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.len() > 3 && f[0] == "nobody").then(|| Some((f[2].parse().ok()?, f[3].parse().ok()?)))?
        })
    }

    /// A folder of the role's own, owned by `nobody` (who writes in it after the start).
    fn own_dir(path: &str, who: (u32, u32), mode: u32) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path)?;
        std::os::unix::fs::chown(path, Some(who.0), Some(who.1))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }

    /// Port 80 on every IPv4 address, and IPv6 beside it when the kernel has it. While phaid
    /// still has it (it gives it up when the role is turned on), tried again every second.
    fn bind(k: &Known) -> (TcpListener, Option<TcpListener>) {
        let mut said = String::new();
        loop {
            match TcpListener::bind("0.0.0.0:80") {
                Ok(l) => {
                    let v6 = phai_discover::net::tcp6(80).map_err(|e| log(&format!("[::]:80: {e}; IPv4 only"))).ok();
                    return (l, v6);
                }
                Err(e) => {
                    let now = e.to_string();
                    if now != said {
                        log(&format!("port 80: {now}; waiting for it"));
                        status("waiting", k, Some(&format!("port 80: {now}")));
                        said = now;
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
        }
        let who = nobody().ok_or("no nobody in /etc/passwd")?;
        own_dir(RUN, who, 0o755).map_err(|e| format!("{RUN}: {e}"))?;
        own_dir(LOGS, who, 0o750).map_err(|e| format!("{LOGS}: {e}"))?;
        let (settings, reason) = load(None);
        if let Some(r) = &reason {
            log(&format!("{SETTINGS}: {r}; serving no sites until it is right"));
        }
        let k = known(settings);
        let (v4, v6) = bind(&k);
        // root no longer: groups, then gid, then uid, so it cannot come back
        // SAFETY: plain system calls on values read above.
        unsafe {
            if setgroups(0, std::ptr::null()) != 0 || setgid(who.1) != 0 || setuid(who.0) != 0 {
                return Err(format!("could not become nobody: {}", io::Error::last_os_error()));
            }
            if getuid() == 0 || setuid(0) == 0 {
                return Err("still root after setuid".into());
            }
        }
        log(&format!("serving {} sites on port 80 as nobody ({})", k.settings.sites.len(), if v6.is_some() { "IPv4 and IPv6" } else { "IPv4" }));
        status(if reason.is_some() { "settings" } else { "serving" }, &k, reason.as_deref());
        put(NAMES, &dns_names(&k.settings, &k.domain).iter().map(|n| format!("{n}\n")).collect::<String>());
        let shared = Arc::new(Shared {
            known: RwLock::new(Arc::new(k)),
            stats: Mutex::new((Stats::from_json(&std::fs::read_to_string(STATS).unwrap_or_default()), false)),
            logs: Mutex::new(HashMap::new()),
            active: AtomicUsize::new(0),
            offset: AtomicI32::new(phai_sys::tz::local_offset(now() as i64)),
        });
        for l in std::iter::once(v4).chain(v6) {
            let sh = shared.clone();
            std::thread::Builder::new().name("accept".into()).spawn(move || accept(l, sh)).map_err(|e| e.to_string())?;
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

    fn accept(l: TcpListener, shared: Arc<Shared>) {
        loop {
            while shared.active.load(Ordering::SeqCst) >= MAX_CONNECTIONS {
                std::thread::sleep(Duration::from_millis(20));
            }
            let (s, peer) = match l.accept() {
                Ok(x) => x,
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            };
            shared.active.fetch_add(1, Ordering::SeqCst);
            let sh = shared.clone();
            let spawned = std::thread::Builder::new().stack_size(256 << 10).spawn(move || {
                answer(s, peer, &sh);
                sh.active.fetch_sub(1, Ordering::SeqCst);
            });
            if spawned.is_err() {
                shared.active.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }

    /// A reader that gives up when the whole request has taken too long: each read may wait only
    /// for what is left of the time (a byte now and then would otherwise hold a thread for ever,
    /// and a read begun just before the end could wait a whole timeout more), and at most `idle`.
    /// A body passed on to a program is given a day, each piece `idle` (a large upload).
    struct Deadline {
        inner: TcpStream,
        until: Instant,
        idle: Duration,
    }

    impl Read for Deadline {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let left = self.until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "the request took too long"));
            }
            self.inner.set_read_timeout(Some(left.min(self.idle)))?;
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

    fn answer(s: TcpStream, peer: SocketAddr, shared: &Shared) {
        let started = Instant::now();
        let _ = s.set_read_timeout(Some(Duration::from_secs(REQUEST_SECONDS)));
        let _ = s.set_write_timeout(Some(Duration::from_secs(WRITE_SECONDS)));
        let Ok(read_half) = s.try_clone() else { return };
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
                let _ = w.shutdown(std::net::Shutdown::Both);
                return;
            }
        };
        let k = shared.known.read().unwrap_or_else(|e| e.into_inner()).clone();
        let head = req.method == "HEAD";
        let host = host_of(req.header("host"));
        let route = route(&k.settings, &k.domain, host.as_deref(), &req.path);
        if !matches!(route, Route::Pass(..)) {
            // every other answer reads the body whole, at most Limits::default's
            if let Err(e) = phai_http::read_request_body(&mut r, &mut req, &phai_http::Limits::default()) {
                if let Some(res) = phai_http::error_response(&e) {
                    let _ = res.with("Server", SERVER).write_to(&mut w, now(), false);
                }
                let _ = w.shutdown(std::net::Shutdown::Both);
                return;
            }
        }
        // when the answer began (a file's head written): the day's slowest page is by this
        let mut began: Option<Instant> = None;
        let get = req.method == "GET" || head;
        let (site, status, bytes) = match route {
            Route::Pass(site, rest) => {
                let (st, n) = pass(&mut r, &mut w, &req, &peer, site, &rest, &k, host.as_deref(), &mut began);
                (site.id.clone(), st, n)
            }
            Route::Phai => {
                let res = to_phaid(&req, &peer).unwrap_or_else(|_| page(502, error_page(502)));
                let _ = res.write_to(&mut w, now(), head);
                let _ = w.shutdown(std::net::Shutdown::Both);
                return;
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
        let _ = w.shutdown(std::net::Shutdown::Both);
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
    fn send(w: &mut TcpStream, res: Response, head: bool) -> u16 {
        let _ = res.write_to(w, now(), head);
        res.status
    }

    /// 301 to `to` with the request's query kept.
    fn redirect(to: &str, query: &str) -> Response {
        let loc = if query.is_empty() { to.to_string() } else { format!("{to}?{query}") };
        Response::new(301).with("Location", &loc).with("Server", SERVER)
    }

    /// A file of a site: its status and the bytes of the file sent.
    fn file(w: &mut TcpStream, req: &Request, site: &Site, rest: &str, head: bool, began: &mut Option<Instant>) -> (u16, u64) {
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
    fn pass(r: &mut BufReader<Deadline>, w: &mut TcpStream, req: &Request, peer: &SocketAddr, site: &Site, rest: &str, k: &Known, host: Option<&str>, began: &mut Option<Instant>) -> (u16, u64) {
        use phai_http::{Chunked, ChunkedWriter, Framing};
        let head = req.method == "HEAD";
        let to = site.pass.clone().unwrap_or_default();
        let fail = |w: &mut TcpStream, st: u16| (send(w, page(st, pass_error_page(st, &to)), head), 0);
        // CONNECT would make this a tunnel to anywhere; TRACE echoes cookies back
        if req.method == "CONNECT" || req.method == "TRACE" {
            return (send(w, page(405, error_page(405)), head), 0);
        }
        let Ok(body) = phai_http::request_framing(req) else { return (send(w, page(400, error_page(400)), head), 0) };
        let upgrade = upgrade_of(&req.headers);
        let target = pass_target(site, &req.path, &req.query, rest);
        let text = match pass_head(&req.method, &target, &req.headers, &peer_ip(peer), host, site, &k.server, body) {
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
            // a 101 not asked for is the program's mistake
            let Some(asked) = upgrade else { return fail(w, 502) };
            let proto = res.header("upgrade").map(str::to_string).unwrap_or(asked);
            back.headers.push(("Upgrade".into(), proto));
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

    /// An upgraded connection (WebSocket): the asker's bytes to the program in a thread of its
    /// own, the program's back here, what each had sent with its head first. When the program
    /// ends, both connections close; when the asker stops sending, the program is told (its
    /// writing half closed) and may still answer. Either side quiet for [`TUNNEL_IDLE`]: closed.
    /// The bytes the program sent.
    fn tunnel(r: &mut BufReader<Deadline>, w: &mut TcpStream, mut ur: BufReader<TcpStream>, up: TcpStream) -> u64 {
        let idle = Some(Duration::from_secs(TUNNEL_IDLE));
        let early_c = r.buffer().to_vec();
        let early_u = ur.buffer().to_vec();
        let (Ok(mut from_c), Ok(mut to_u)) = (w.try_clone(), up.try_clone()) else { return 0 };
        let _ = from_c.set_read_timeout(idle);
        let _ = ur.get_mut().set_read_timeout(idle);
        if to_u.write_all(&early_c).is_err() || w.write_all(&early_u).is_err() {
            return 0;
        }
        let ahead = std::thread::Builder::new().stack_size(64 << 10).spawn(move || {
            copy(&mut from_c, &mut to_u);
            let _ = to_u.shutdown(std::net::Shutdown::Write);
        });
        let (n, _) = copy(ur.get_mut(), w);
        let _ = w.shutdown(std::net::Shutdown::Both);
        let _ = up.shutdown(std::net::Shutdown::Both);
        if let Ok(t) = ahead {
            let _ = t.join();
        }
        n + early_u.len() as u64
    }

    /// `/phai/`: the request as it came, to phaid's pages on the loopback (its Host kept: the
    /// pages check a form's Origin against it), and phaid's answer back.
    fn to_phaid(req: &Request, peer: &SocketAddr) -> io::Result<Response> {
        let mut s = TcpStream::connect_timeout(&PHAID.parse().map_err(|_| io::Error::other("PHAID"))?, Duration::from_secs(5))?;
        s.set_read_timeout(Some(Duration::from_secs(60)))?;
        s.set_write_timeout(Some(Duration::from_secs(REQUEST_SECONDS)))?;
        let mut out = format!("{} {} HTTP/1.1\r\n", req.method, req.target);
        for (n, v) in &req.headers {
            if !["connection", "content-length", "transfer-encoding", "keep-alive", "x-forwarded-for"].contains(&n.as_str()) {
                out += &format!("{n}: {v}\r\n");
            }
        }
        out += &format!("X-Forwarded-For: {}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", peer_ip(peer), req.body.len());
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
