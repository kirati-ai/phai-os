//! The server of a site: phai-http reads each request, a fixed number of threads answer
//! (docs/blueprint.md 4 and 6). What it bears: a queue with an end (full: 503 at once), time
//! limits on reading and writing, a page that panics (500, that request only), a page that never
//! ends (its connection gets 503 and is closed, a new thread takes its place), long runs (nothing
//! kept per request).
//!
//! A thread is given a connection only when the head of its request is all there: a connection
//! whose head is still coming, or kept (keep-alive) and quiet, waits in the lobby ([`lobby`]),
//! which holds hundreds without a thread each. One address may have at most a quarter of the
//! threads reading bodies at once, and all uploads together at most half (Fable's review F-02,
//! 2026-12-13: 32 quiet connections, or 8 slow uploads, from one address held every thread).

use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::out::{Out, Wire};
use crate::request::{Body, NotFound, Reply, Request, Result};
use crate::route::{self, Route};

/// A site, as `phs build` writes it into `src/phs_site.rs`.
pub struct Site<D: 'static> {
    pub name: &'static str,
    pub routes: &'static [Route],
    /// Answers route `i`.
    pub call: fn(usize, &mut Request, &D, &mut Answer) -> Result<()>,
    /// Opens the site's database, once for each thread.
    pub open_db: fn() -> Result<D>,
    /// What phs-compile says of PHS's signature (crate::sign): whether the site has it on (its
    /// `Cargo.toml` `[package.metadata.phs] signature`), and the scheme its code was compiled by
    /// (another scheme is not served: [`serve`]). [`crate::sign::Seal::CODE`] for a site written in
    /// code, [`crate::sign::Seal::OFF`] for one without the line.
    pub sign: crate::sign::Seal,
}

impl<D> Clone for Site<D> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<D> Copy for Site<D> {}

/// How the server runs.
#[derive(Debug, Clone)]
pub struct Config {
    pub listen: String,
    /// Threads that answer; each holds its own database connection.
    pub threads: usize,
    /// Connections waiting for a thread; more get 503 at once.
    pub queue: usize,
    /// Connections the system holds before they are taken (the listen backlog; 4096, at most
    /// 65535, 0: the standard library's 128). Past it they are refused before the server can even
    /// answer 503. The system may hold fewer (Linux: `net.core.somaxconn`; said at the start).
    pub backlog: u32,
    /// The site's folder (`public/` is in it).
    pub root: PathBuf,
    /// `phs dev`: pages reload themselves, `<?debug ?>` shows, errors are shown in full.
    pub dev: bool,
    /// How long a page may take before its connection is answered 503 and the thread replaced.
    pub page_limit: Duration,
    pub read_timeout: Duration,
    pub write_timeout: Duration,
    pub limits: phai_http::Limits,
    /// `listen` speaks FastCGI, for nginx or Apache in front (as php-fpm), not HTTP.
    pub fastcgi: bool,
    /// A session unused this long ends (2 hours).
    pub session_idle: Duration,
    /// The most sessions kept at once (100,000); past it the one unused the longest goes.
    pub session_max: usize,
    /// Where sessions are kept as files (`$PHS_DATA/.sessions`, else `data/.sessions`); `None`:
    /// in memory (tests).
    pub session_dir: Option<PathBuf>,
    /// When this file appears, stop taking connections, finish those taken and end
    /// (`phs serve` starts the new version of a site, then stops the old one this way).
    pub stop_file: Option<PathBuf>,
    /// Stop as the stop file does when standard input ends (`--until-stdin-closes`): for a
    /// program that starts the site and holds a pipe to it, as Apache does with a piped log
    /// (`CustomLog "|site.exe --until-stdin-closes ..."`), so the site starts and stops with it.
    /// What comes in on the pipe is read and thrown away.
    pub until_stdin_closes: bool,
    /// The address is still held (by the version before): try again for this long.
    pub bind_wait: Duration,
    /// Proxies whose `X-Forwarded-Proto` is believed (the TLS in front of PHS); from anyone else
    /// it is dropped at the door, so a visitor cannot say "this came over HTTPS". Loopback by
    /// default (nginx or Caddy on the same machine); `--trust-proxy none` believes no one.
    pub trust_proxy: Vec<std::net::IpAddr>,
    /// The whole head of a request must come within this (10 s): a visitor who sends a byte
    /// now and then (slowloris) no longer holds a thread for ever (p5).
    pub head_timeout: Duration,
    /// The body must come at least this fast, after `body_grace` (16 KB/s).
    pub min_body_rate: u64,
    /// The grace before `min_body_rate` holds (10 s).
    pub body_grace: Duration,
    /// Connections open at once from one address (32); more get 503. 0: no limit (the rate holds).
    /// Behind a trusted proxy: requests under way at once from each visitor it names.
    pub max_per_ip: usize,
    /// Requests a second from one address after its first `burst` (100 and 200); more get 429.
    /// 0: no limit (the connections at once still hold). An IPv6 address counts by its /64.
    pub rate_per_ip: f64,
    pub burst_per_ip: f64,
    /// How long a connection is kept for its next request (HTTP/1.1 keep-alive; 5 s, 0: never).
    /// It waits in the lobby, not on a thread, so a quiet visitor never keeps others out.
    pub keep_alive: Duration,
    /// The most requests on one connection (1,000); the last is answered `Connection: close`.
    pub keep_alive_requests: usize,
    /// The most a `multipart/form-data` body may hold, files and all (64 MiB; 0: no uploads).
    /// It is read as it comes, the files straight to disk: only its text fields are held in
    /// memory, within `limits.body` (`--max-body`), which every other body is read whole within.
    pub max_upload: u64,
    /// The most memory one request's page may take, in bytes (256 MiB, `--max-memory` in
    /// megabytes; 0: no budget). Past it the page is stopped at its next write (`Out`) and
    /// answered 500; an allocation past half as much again is never made: the thread is frozen,
    /// the request answered 500 by the watch and a thread started in its place (phai-alloc's
    /// `Watch` says why this is the sound way). Counted on the worker's own thread only.
    pub max_memory: usize,
}

/// `127.0.0.1,::1` or `none`, as `--trust-proxy` and `PHS_TRUST_PROXY` take it.
pub fn parse_trust(v: &str) -> std::result::Result<Vec<std::net::IpAddr>, String> {
    if v.trim().eq_ignore_ascii_case("none") {
        return Ok(Vec::new());
    }
    v.split(',').filter(|p| !p.trim().is_empty()).map(|p| p.trim().parse().map_err(|_| format!("--trust-proxy: {p} is not an IP address"))).collect()
}

impl Default for Config {
    fn default() -> Self {
        let threads = std::thread::available_parallelism().map(|n| n.get() * 2).unwrap_or(4).clamp(2, 64);
        Config {
            listen: "127.0.0.1:8080".into(),
            threads,
            queue: threads * 64,
            backlog: 4096,
            root: PathBuf::from("."),
            dev: false,
            page_limit: Duration::from_secs(30),
            read_timeout: Duration::from_secs(10),
            write_timeout: Duration::from_secs(30),
            limits: phai_http::Limits::default(),
            fastcgi: false,
            session_idle: Duration::from_secs(2 * 3600),
            session_max: 100_000,
            session_dir: None,
            stop_file: None,
            until_stdin_closes: false,
            bind_wait: Duration::ZERO,
            trust_proxy: vec![std::net::Ipv4Addr::LOCALHOST.into(), std::net::Ipv6Addr::LOCALHOST.into()],
            head_timeout: Duration::from_secs(10),
            min_body_rate: 16 * 1024,
            body_grace: Duration::from_secs(10),
            max_per_ip: 32,
            rate_per_ip: 100.0,
            burst_per_ip: 200.0,
            keep_alive: Duration::from_secs(5),
            keep_alive_requests: 1000,
            max_upload: 64 << 20,
            max_memory: 256 << 20,
        }
    }
}

impl Config {
    /// From the command line and the environment: `--listen 0.0.0.0:80`, `--threads 8`,
    /// `--root DIR`, `--dev`, `--page-limit 30`, `--fastcgi`; `PHS_LISTEN`, `PHS_ROOT`, `PHS_DEV=1`,
    /// `PHS_FASTCGI=1`.
    pub fn from_args() -> std::result::Result<Config, String> {
        Config::from_args_over(Config::default())
    }

    /// As [`Config::from_args`], over `c` (a kind of site's own defaults: [`run_php`]'s).
    pub fn from_args_over(mut c: Config) -> std::result::Result<Config, String> {
        if let Ok(v) = std::env::var("PHS_LISTEN") {
            c.listen = v;
        }
        if let Ok(v) = std::env::var("PHS_ROOT") {
            c.root = v.into();
        }
        if std::env::var("PHS_DEV").is_ok_and(|v| v == "1") {
            c.dev = true;
        }
        if std::env::var("PHS_FASTCGI").is_ok_and(|v| v == "1") {
            c.fastcgi = true;
        }
        c.session_dir = Some(std::env::var_os("PHS_DATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("data")).join(".sessions"));
        if let Ok(v) = std::env::var("PHS_STOP_FILE") {
            c.stop_file = Some(v.into());
        }
        if std::env::var("PHS_UNTIL_STDIN_CLOSES").is_ok_and(|v| v == "1") {
            c.until_stdin_closes = true;
        }
        if let Ok(v) = std::env::var("PHS_TRUST_PROXY") {
            c.trust_proxy = parse_trust(&v)?;
        }
        let mut args = std::env::args().skip(1);
        while let Some(a) = args.next() {
            let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
            match a.as_str() {
                "--listen" => c.listen = value("--listen")?,
                "--root" => c.root = value("--root")?.into(),
                "--backlog" => c.backlog = value("--backlog")?.parse().map_err(|_| "--backlog takes a number (0: the system's default 128)")?,
                "--threads" => c.threads = value("--threads")?.parse().map_err(|_| "--threads takes a number")?,
                "--page-limit" => c.page_limit = Duration::from_secs(value("--page-limit")?.parse().map_err(|_| "--page-limit takes seconds")?),
                "--dev" => c.dev = true,
                "--fastcgi" => c.fastcgi = true,
                "--stop-file" => c.stop_file = Some(value("--stop-file")?.into()),
                "--until-stdin-closes" => c.until_stdin_closes = true,
                "--bind-wait" => c.bind_wait = Duration::from_secs(value("--bind-wait")?.parse().map_err(|_| "--bind-wait takes seconds")?),
                "--max-body" => c.limits.body = value("--max-body")?.parse::<usize>().map_err(|_| "--max-body takes megabytes")?.max(1) << 20,
                "--max-upload" => c.max_upload = value("--max-upload")?.parse::<u64>().map_err(|_| "--max-upload takes megabytes (0: no uploads)")?.saturating_mul(1 << 20),
                "--max-memory" => c.max_memory = value("--max-memory")?.parse::<usize>().map_err(|_| "--max-memory takes megabytes (0: no budget)")?.saturating_mul(1 << 20),
                "--trust-proxy" => c.trust_proxy = parse_trust(&value("--trust-proxy")?)?,
                "--max-per-ip" => c.max_per_ip = value("--max-per-ip")?.parse().map_err(|_| "--max-per-ip takes a number (0: no limit)")?,
                "--rate-per-ip" => {
                    c.rate_per_ip = value("--rate-per-ip")?.parse().map_err(|_| "--rate-per-ip takes requests a second (0: no limit)")?;
                    c.burst_per_ip = (c.rate_per_ip * 2.0).max(1.0);
                }
                "--keep-alive" => c.keep_alive = Duration::from_secs(value("--keep-alive")?.parse().map_err(|_| "--keep-alive takes seconds (0: never)")?),
                "--session-idle" => c.session_idle = Duration::from_secs(value("--session-idle")?.parse().map_err(|_| "--session-idle takes seconds")?),
                other => return Err(format!("unknown argument {other} (--listen ADDR --root DIR --threads N --backlog N --page-limit SECONDS --dev --fastcgi --stop-file FILE --until-stdin-closes --bind-wait SECONDS --session-idle SECONDS --keep-alive SECONDS --max-body MB --max-upload MB --max-memory MB --trust-proxy IPS|none --max-per-ip N --rate-per-ip N)")),
            }
        }
        c.threads = c.threads.max(1);
        c.queue = c.queue.max(c.threads);
        Ok(c)
    }
}

/// What a route's code answers through: a page, or a [`Reply`].
pub struct Answer<'a> {
    wire: &'a mut dyn Wire,
    dev: bool,
    root: &'a std::path::Path,
    /// Fields the request asked for (cookies), added to whatever is answered.
    set: Option<std::rc::Rc<std::cell::RefCell<Vec<(String, String)>>>>,
    /// The request's CSP nonce, and whether it came over HTTPS (for HSTS).
    nonce: Option<String>,
    https: bool,
}

impl<'a> Answer<'a> {
    pub fn new(wire: &'a mut dyn Wire, dev: bool, root: &'a std::path::Path) -> Answer<'a> {
        Answer { wire, dev, root, set: None, nonce: None, https: false }
    }

    /// The answer to `req`: it carries the cookies `req` set.
    pub fn for_request(wire: &'a mut dyn Wire, dev: bool, root: &'a std::path::Path, req: &Request) -> Answer<'a> {
        Answer { wire, dev, root, set: Some(req.set.clone()), nonce: Some(req.nonce.clone()), https: crate::secure::is_https(&req.http) }
    }

    fn extra(&self) -> Vec<(String, String)> {
        self.set.as_ref().map(|s| s.borrow().clone()).unwrap_or_default()
    }

    /// A page made by `render`, sent as it is made.
    pub fn page(&mut self, status: u16, render: impl FnOnce(&mut Out<'_>) -> io::Result<()>) -> Result<()> {
        // a safe point of the memory budget, as every write is
        if phai_alloc::over() {
            return Err(crate::out::past_budget().into());
        }
        let extra = self.extra();
        let mut fields: Vec<(String, String)> = page_fields(self.dev, self.nonce.as_deref(), self.https)
            .into_iter()
            .filter(|(n, _)| !extra.iter().any(|(m, _)| m.eq_ignore_ascii_case(n)))
            .collect();
        fields.extend(extra);
        let mut out = Out::new(&mut *self.wire, status, fields, self.dev);
        render(&mut out)?;
        out.finish()?;
        Ok(())
    }

    pub fn reply(&mut self, mut r: Reply) -> Result<()> {
        if phai_alloc::over() {
            return Err(crate::out::past_budget().into());
        }
        r.fields.extend(self.extra());
        send_reply(self.wire, r, self.root)?;
        Ok(())
    }
}

/// The 403 page of a refused change, in Thai and English.
fn refusal(why: crate::secure::Refusal, set: Vec<(String, String)>) -> Reply {
    let body = format!(
        "<!DOCTYPE html><meta charset=\"utf-8\"><title>403</title><h1>403 {}</h1><p>{}</p>",
        crate::esc::text(why.th()),
        crate::esc::text(why.en())
    );
    let mut r = Reply::html(body);
    r.status = 403;
    r.fields.extend(set);
    r
}

/// Fields every page carries: safe by default (docs/blueprint.md 6).
fn page_fields(dev: bool, nonce: Option<&str>, https: bool) -> Vec<(String, String)> {
    let mut f = vec![
        ("Content-Type".to_string(), "text/html; charset=utf-8".to_string()),
        ("X-Content-Type-Options".to_string(), "nosniff".to_string()),
        ("Referrer-Policy".to_string(), "strict-origin-when-cross-origin".to_string()),
        ("X-Frame-Options".to_string(), "SAMEORIGIN".to_string()),
        // what a page may use of the device: nothing until it says so (req.set_header)
        ("Permissions-Policy".to_string(), "camera=(), microphone=(), geolocation=(), payment=(), usb=(), interest-cohort=()".to_string()),
    ];
    // scripts only from this site or written in the page (which carry the nonce): a value that
    // escaped its place still cannot run (docs/blueprint.md 6.1, p1)
    if let Some(n) = nonce {
        f.push((
            "Content-Security-Policy".to_string(),
            format!(
                "default-src 'self'; script-src 'self' 'nonce-{n}' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
                 font-src 'self' data:; object-src 'none'; base-uri 'self'; form-action 'self' https:; frame-ancestors 'self'"
            ),
        ));
    }
    if https {
        f.push(("Strict-Transport-Security".to_string(), "max-age=31536000".to_string()));
    }
    if dev {
        f.push(("Cache-Control".to_string(), "no-store".to_string()));
    }
    f
}

fn send_reply(wire: &mut dyn Wire, r: Reply, root: &std::path::Path) -> io::Result<()> {
    let mut fields = r.fields;
    let as_php = fields.iter().any(|(n, _)| n == crate::request::AS_PHP);
    fields.retain(|(n, _)| n != crate::request::AS_PHP);
    let has = |fields: &[(String, String)], name: &str| fields.iter().any(|(n, _)| n.eq_ignore_ascii_case(name));
    if !has(&fields, "x-content-type-options") && !as_php {
        fields.push(("X-Content-Type-Options".into(), "nosniff".into()));
    }
    // HTML made by Reply::html (and phs's own 403, 404, 500) is a page too: the same fields as
    // a page, scripts only from the site's files since it has no nonce (the audit of 2026-12-12)
    let html = fields.iter().any(|(n, v)| n.eq_ignore_ascii_case("content-type") && v.to_ascii_lowercase().starts_with("text/html"));
    if html && !as_php {
        for (n, v) in page_fields(false, None, false) {
            if !has(&fields, &n) {
                fields.push((n, v));
            }
        }
        if !has(&fields, "content-security-policy") {
            fields.push((
                "Content-Security-Policy".into(),
                "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; object-src 'none'; base-uri 'self'; form-action 'self' https:; frame-ancestors 'self'".into(),
            ));
        }
    }
    let mut body = r.body;
    // a web app's pages carry its manifest and worker (web_app.rs)
    if html && r.status == 200 && !has(&fields, "content-encoding") && crate::web_app::on(root) {
        if let Body::Bytes(b) = &mut body {
            crate::web_app::inject(b);
        }
    }
    // a whole page made in code (Reply::html, a page converted from PHP, phs's own 403 and 404)
    // carries PHS's signature as a compiled page does (crate::sign); a file sent as it is never
    if let Body::Bytes(b) = &mut body {
        let took = wire.began().map(|t| t.elapsed()).unwrap_or_default();
        crate::sign::into_body(wire.signs(), r.status, &fields, b, took);
    }
    match body {
        Body::Bytes(b) => {
            wire.head(r.status, &fields, Some(b.len() as u64))?;
            wire.body(&b)?;
            wire.end()
        }
        Body::File(path) => send_beneath(wire, r.status, &fields, root, &path, true),
        Body::DataFile(path) => {
            let data = std::env::var_os("PHS_DATA").map(std::path::PathBuf::from).unwrap_or_else(|| root.join("data"));
            send_beneath(wire, r.status, &fields, &data, &path, false)
        }
        Body::AnyFile(path) => {
            let path = if path.is_relative() { root.join(path) } else { path };
            send_file(wire, r.status, &fields, std::fs::File::open(&path)?)
        }
    }
}

/// What `Reply::file` never sends though it is beneath the site's folder: the site's code, build and
/// settings (`data/ src/ pages/ parts/ layouts/ target/`, `*.phs *.rs *.phj`, `Cargo.toml`, the
/// program); and, beneath the data folder too, a database or a key (`*.phdb`, `*.db`, `*.sqlite`
/// with their `-wal`, `-shm`, `-journal`; `*.key`, `*.pem`). A name from a visitor
/// (`Reply::file(name)`) could otherwise have sent the whole database (the audit of 2026-12-12).
fn internal_file(rel: &str, site: bool) -> bool {
    let lower = rel.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('/').filter(|p| !p.is_empty()).collect();
    let name = parts.last().copied().unwrap_or("");
    let stem_ext = |e: &str| name.ends_with(e) || name.contains(&format!("{e}-"));
    if [".phdb", ".db", ".sqlite", ".sqlite3", ".key", ".pem"].iter().any(|e| stem_ext(e)) {
        return true;
    }
    site && (matches!(parts.first().copied(), Some("data" | "src" | "pages" | "parts" | "layouts" | "target"))
        || matches!(name, "cargo.toml" | "cargo.lock" | "site" | "site.exe" | "phsa.toml" | "phsa.sig")
        || [".phs", ".rs", ".phj"].iter().any(|e| name.ends_with(e))
        // a Windows short name (`CARGO~1.TOM`) is another name of the same file
        || parts.iter().any(|p| p.split('~').skip(1).any(|t| t.starts_with(|c: char| c.is_ascii_digit()))))
}

/// A file beneath `base`, opened as public files are (`files::file_beneath`), or 404. `site`: the
/// site's folder (`Reply::file`), else the data folder.
fn send_beneath(wire: &mut dyn Wire, status: u16, fields: &[(String, String)], base: &std::path::Path, path: &std::path::Path, site: bool) -> io::Result<()> {
    let rel = path.to_str().filter(|_| path.is_relative()).map(|p| p.replace('\\', "/")).filter(|p| !internal_file(p, site));
    match rel.and_then(|p| crate::files::public_file(base, &p)) {
        Some((f, _)) => send_file(wire, status, fields, f),
        None => {
            eprintln!("phs: Reply::file refused {} (outside {}, a hidden part, or the site's own code or data)", path.display(), base.display());
            send_reply(wire, not_found_page(), base)
        }
    }
}

/// An opened file, sent a piece at a time.
fn send_file(wire: &mut dyn Wire, status: u16, fields: &[(String, String)], mut f: std::fs::File) -> io::Result<()> {
    let len = f.metadata()?.len();
    wire.head(status, fields, Some(len))?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut left = len;
    while left > 0 {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break; // the file got shorter while sent: the connection ends short
        }
        let n = n.min(left as usize);
        wire.body(&buf[..n])?;
        left -= n as u64;
    }
    wire.end()
}

/// HTTP/1.1 through phai-http: the length when known, chunks otherwise (`Close` for HTTP/1.0).
struct HttpWire<'a> {
    w: BufWriter<&'a TcpStream>,
    /// The connection is kept for the next request (no `Connection: close`); false once a body
    /// is framed by the connection's end.
    keep: bool,
    head_only: bool,
    minor: u8,
    chunked: bool,
    started: bool,
    slot: Option<&'a Slot>,
    /// When the request was ready for the page: its head says how long the answer took
    /// (`Server-Timing`, [`crate::out::server_timing`]).
    began: Option<Instant>,
    /// The site has PHS's signature on ([`crate::sign::Seal::on`]).
    signs: bool,
}

/// Where an answer is written. A page whose body is all here goes out by [`HttpWire::whole`].
fn answer_writer(conn: &TcpStream) -> BufWriter<&TcpStream> {
    BufWriter::new(conn)
}

/// Every byte of `parts` to `w`, by `writev` (a short write goes on from where it stopped).
fn write_all_vectored(mut w: impl Write, parts: &mut [io::IoSlice<'_>]) -> io::Result<()> {
    let mut parts = parts;
    while !parts.is_empty() {
        match w.write_vectored(parts) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::WriteZero, "the connection took nothing")),
            Ok(n) => io::IoSlice::advance_slices(&mut parts, n),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl HttpWire<'_> {
    /// The head, as [`Wire::head`] sends it, onto the end of `out`.
    fn head_into(&mut self, status: u16, fields: &[(String, String)], len: Option<u64>, out: &mut Vec<u8>) -> io::Result<()> {
        let framing = match len {
            Some(n) => phai_http::Framing::Length(n),
            None if self.minor >= 1 => phai_http::Framing::Chunked,
            None => phai_http::Framing::Close,
        };
        // 204, 304 and 1xx have no body (RFC 9112 6.3): one a page wrote anyway would be read as
        // the start of the next answer on a kept connection (Fable's review F-19)
        let framing = if status == 204 || status == 304 || (100..200).contains(&status) {
            self.head_only = true;
            phai_http::Framing::Length(0)
        } else {
            framing
        };
        self.chunked = matches!(framing, phai_http::Framing::Chunked);
        if matches!(framing, phai_http::Framing::Close) {
            self.keep = false;
        }
        // the page's fields as they are, borrowed (out::clean_fields's rules: phai-http leaves out
        // a name that is not a token, the framing and Date, and controls in values; never
        // `Status` or `Connection`, which only the server says), then Server unless the page set
        // one, then how long it took: nothing copied, nothing allocated (it runs for every answer)
        let timing = self.began.map(|t| crate::out::ServerTiming::new(t.elapsed()));
        // the watch may have given up on this page and answered 503 itself: then not a byte more
        if self.slot.is_some_and(|s| !s.claim()) {
            self.keep = false;
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the page ran past its time limit"));
        }
        self.started = true;
        head_of(status, fields, timing.as_ref().map(|t| t.as_str()), now_unix(), framing, self.keep, out);
        Ok(())
    }
}

/// The head of an answer over HTTP, written onto `out` (see [`HttpWire::head_into`]).
fn head_of(status: u16, fields: &[(String, String)], timing: Option<&str>, now: u64, framing: phai_http::Framing, keep: bool, out: &mut Vec<u8>) {
    let page = fields
        .iter()
        .filter(|(n, _)| !n.eq_ignore_ascii_case("status") && !n.eq_ignore_ascii_case("connection"))
        .map(|(n, v)| (n.as_str(), v.as_str()));
    let server = (!page.clone().any(|(n, _)| n.eq_ignore_ascii_case("Server"))).then_some(("Server", "phs"));
    let all = page
        .chain(server)
        .chain(timing.map(|t| ("Server-Timing", t)))
        .chain(timing.map(|_| ("Timing-Allow-Origin", crate::out::TIMING_ORIGIN)));
    phai_http::head_fields_into(status, all, now, framing, keep, out);
}

#[cfg(test)]
mod head_tests {
    use phai_http::Framing;

    /// How the head was made until 2026-12-13: the fields copied clean, then a Response.
    fn before(status: u16, fields: &[(String, String)], timing: Option<&str>, now: u64, framing: Framing, keep: bool) -> Vec<u8> {
        let mut r = phai_http::Response::new(status);
        r.headers = crate::out::clean_fields(fields);
        if r.header("Server").is_none() {
            r.headers.push(("Server".into(), "phs".into()));
        }
        if let Some(t) = timing {
            r.headers.push(("Server-Timing".into(), t.into()));
            r.headers.push(("Timing-Allow-Origin".into(), crate::out::TIMING_ORIGIN.into()));
        }
        let mut out = Vec::new();
        r.head_framed_kept_into(now, framing, keep, &mut out);
        out
    }

    #[test]
    fn the_head_is_written_as_before() {
        let f = |v: &[(&str, &str)]| v.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect::<Vec<_>>();
        let cases = [
            f(&[]),
            f(&[("Content-Type", "text/html; charset=utf-8"), ("Content-Security-Policy", "default-src 'self'; script-src 'nonce-abc'")]),
            f(&[("server", "mine"), ("X-A", "1")]),
            f(&[("SERVER", "mine")]),
            f(&[("Content-Length", "5"), ("transfer-encoding", "chunked"), ("Connection", "keep-alive"), ("Status", "200"), ("Date", "x"), ("STATUS", "1")]),
            f(&[("Bad Name", "x"), ("Bad:Name", "y"), ("", "z"), ("X-Ok", "a\r\nSet-Cookie: evil\0b\tc")]),
            f(&[("Set-Cookie", "a=1"), ("Set-Cookie", "b=2"), ("X-Thai", "ไผ่")]),
        ];
        for fields in &cases {
            for status in [200u16, 204, 304, 404, 101, 999, 0] {
                for timing in [None, Some("phs;dur=0.412")] {
                    for framing in [Framing::Length(10), Framing::Chunked, Framing::Close, Framing::None] {
                        for keep in [true, false] {
                            let mut now = Vec::new();
                            super::head_of(status, fields, timing, 1_797_000_000, framing, keep, &mut now);
                            let was = before(status, fields, timing, 1_797_000_000, framing, keep);
                            assert_eq!(String::from_utf8_lossy(&now), String::from_utf8_lossy(&was), "{fields:?} {status} {timing:?} {keep}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn server_timing_on_the_stack() {
        use std::time::Duration;
        for us in [0u64, 1, 999, 1000, 412, 1_234_567, u64::MAX] {
            let d = Duration::from_micros(us);
            let u = d.as_micros();
            assert_eq!(crate::out::ServerTiming::new(d).as_str(), format!("phs;dur={}.{:03}", u / 1000, u % 1000));
        }
        let most = Duration::MAX;
        let u = most.as_micros();
        assert_eq!(crate::out::server_timing(most), format!("phs;dur={}.{:03}", u / 1000, u % 1000));
    }
}

impl Wire for HttpWire<'_> {
    fn head(&mut self, status: u16, fields: &[(String, String)], len: Option<u64>) -> io::Result<()> {
        let mut head = Vec::with_capacity(512);
        self.head_into(status, fields, len, &mut head)?;
        self.w.write_all(&head)
    }

    fn whole(&mut self, status: u16, fields: &[(String, String)], body: &[u8]) -> io::Result<()> {
        let mut head = Vec::with_capacity(512);
        self.head_into(status, fields, Some(body.len() as u64), &mut head)?;
        // a HEAD request, 204 or 304: the head alone (head_into has said so)
        let body = if self.head_only { &[][..] } else { body };
        // anything already waiting in the buffer goes first, then head and page in one writev
        self.w.flush()?;
        write_all_vectored(*self.w.get_ref(), &mut [io::IoSlice::new(&head), io::IoSlice::new(body)])
    }


    fn body(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.head_only || bytes.is_empty() {
            return Ok(());
        }
        if self.chunked {
            write!(self.w, "{:x}\r\n", bytes.len())?;
            self.w.write_all(bytes)?;
            self.w.write_all(b"\r\n")
        } else {
            self.w.write_all(bytes)
        }
    }

    fn end(&mut self) -> io::Result<()> {
        if self.chunked && !self.head_only {
            self.w.write_all(b"0\r\n\r\n")?;
        }
        self.w.flush()
    }

    fn started(&self) -> bool {
        self.started
    }

    fn began(&self) -> Option<Instant> {
        self.began
    }

    fn signs(&self) -> bool {
        self.signs
    }
}

/// What a thread is doing, for the watch over pages that never end. One word, `(since << 2) |
/// state`, changed only by compare-and-swap: the thread claims the connection before the first
/// byte of its answer, the watch claims it before its 503, and only one of them can (the audit of
/// 2026-12-12, v3 HIGH-03: the two could write on the connection at once, their bytes mixed).
/// `since`: milliseconds since the server began when the request began (never 0).
struct Slot {
    work: AtomicU64,
    /// The page panicked: its database connection may be inside a transaction, so it is let go.
    panicked: AtomicBool,
    conn: Mutex<Option<TcpStream>>,
    page: Mutex<&'static str>,
    /// The page's own time limit in ms (PHP's `set_time_limit`), 0 = the server's `--page-limit`.
    limit_ms: AtomicU64,
    /// The page's memory budget as the watch sees it (`--max-memory`).
    mem: Arc<phai_alloc::Watch>,
}

thread_local! {
    /// The worker's slot and the server's clock, for the page's `set_time_limit`.
    static CLOCK: std::cell::RefCell<Option<(Arc<Slot>, Instant)>> = const { std::cell::RefCell::new(None) };
}

/// PHP's `set_time_limit($secs)` for the page running on this thread: its clock starts again and
/// it may run `secs` seconds from now (0: no limit). False off a server's worker (a test, a tool).
pub fn set_time_limit(secs: u64) -> bool {
    CLOCK.with(|c| {
        let Some((slot, epoch)) = c.borrow().clone() else { return false };
        slot.limit_ms.store(if secs == 0 { u64::MAX } else { secs.saturating_mul(1000).max(1) }, Ordering::SeqCst);
        let now = epoch.elapsed().as_millis() as u64 + 1;
        // the clock starts again unless the watch has given up on the page already
        slot.work
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |w| matches!(w & 3, WORKING | SENT).then_some((now << 2) | (w & 3)))
            .is_ok()
    })
}

/// The watch's question: has the request `w` (a slot's work as seen) run past its limit?
fn past(w: u64, own_ms: u64, now: u64, server_ms: u64) -> bool {
    let limit = if own_ms == 0 { server_ms } else { own_ms };
    matches!(w & 3, WORKING | SENT) && now.saturating_sub(w >> 2) > limit
}

/// No request (waiting for one).
const IDLE: u64 = 0;
/// A request under way, nothing sent yet.
const WORKING: u64 = 1;
/// The thread has begun its answer: the watch only closes the connection.
const SENT: u64 = 2;
/// The watch gave up on the request: the thread writes nothing more and ends when its page does.
const GIVEN_UP: u64 = 3;

impl Slot {
    fn new() -> Slot {
        Slot { work: AtomicU64::new(IDLE), panicked: AtomicBool::new(false), conn: Mutex::new(None), page: Mutex::new(""), limit_ms: AtomicU64::new(0), mem: Arc::new(phai_alloc::Watch::new()) }
    }

    /// A request begins (`since` as above).
    fn begin(&self, since: u64) {
        self.limit_ms.store(0, Ordering::SeqCst);
        self.work.store((since.max(1) << 2) | WORKING, Ordering::SeqCst);
    }

    /// The thread is about to write: yes unless the watch has given up on it.
    fn claim(&self) -> bool {
        let w = self.work.load(Ordering::SeqCst);
        if w & 3 != WORKING {
            return w & 3 != GIVEN_UP;
        }
        // only the watch changes it meanwhile, and only to GIVEN_UP
        match self.work.compare_exchange(w, (w & !3) | SENT, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => true,
            Err(now) => now & 3 != GIVEN_UP,
        }
    }

    /// The request is done (waiting for the next is no page at work): no when the watch gave up.
    fn finish(&self) -> bool {
        let mut w = self.work.load(Ordering::SeqCst);
        loop {
            if w & 3 == GIVEN_UP {
                return false;
            }
            match self.work.compare_exchange(w, IDLE, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => return true,
                Err(now) => w = now,
            }
        }
    }

    fn given_up(&self) -> bool {
        self.work.load(Ordering::SeqCst) & 3 == GIVEN_UP
    }
}

/// A running server.
pub struct Server {
    pub addr: std::net::SocketAddr,
    stop: Arc<AtomicBool>,
    pub served: Arc<AtomicU64>,
    pub replaced: Arc<AtomicUsize>,
    /// Connections taken and waiting for a thread.
    pub waiting: Arc<AtomicUsize>,
    /// Connections a thread is answering now.
    pub busy: Arc<AtomicUsize>,
    /// Connections in the lobby: their request still coming, or kept and quiet.
    pub arriving: Arc<AtomicUsize>,
    /// The listening socket is phs serve's, shared with the version after this one.
    shared: bool,
    /// The thread that takes connections still may.
    taking: Arc<AtomicBool>,
}

impl Server {
    /// Stops taking connections (those under way finish).
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        // wakes the thread waiting for one; on a shared socket the next version would get this
        // connection, and the thread looks at `stop` by itself
        if !self.shared {
            let _ = TcpStream::connect(self.addr);
        }
    }

    /// Whether anyone taken is still to be answered (after [`Server::stop`]).
    fn unfinished(&self) -> bool {
        // in the order a connection goes: taken, waiting, with a thread, in the lobby
        (self.shared && self.taking.load(Ordering::SeqCst)) || [&self.waiting, &self.busy, &self.arriving, &self.waiting, &self.busy].iter().any(|n| n.load(Ordering::SeqCst) > 0)
    }
}

struct Shared<D: 'static> {
    site: Site<D>,
    cfg: Config,
    epoch: Instant,
    build_id: String,
    served: Arc<AtomicU64>,
    replaced: Arc<AtomicUsize>,
    slots: Mutex<Vec<Arc<Slot>>>,
    rx: Mutex<Receiver<Visit>>,
    /// Connections whose next head is still to come go to the lobby this way.
    lobby: Sender<Visit>,
    /// Uploads (multipart bodies) being read now, by every thread.
    uploads: AtomicUsize,
    waiting: Arc<AtomicUsize>,
    busy: Arc<AtomicUsize>,
    arriving: Arc<AtomicUsize>,
    sessions: Arc<crate::secure::Sessions>,
    router: route::Router,
    backoff: Arc<crate::guard::Backoff>,
    /// Set when the server stops: a kept connection waiting for its next request ends.
    stop: Arc<AtomicBool>,
    /// Each visitor behind a trusted proxy (and behind FastCGI) is counted request by request.
    door: Arc<crate::guard::Door>,
    /// Threads given up on and still running their page.
    stuck: AtomicUsize,
    /// Threads frozen for good past their memory budget (counted in `stuck` too; never fewer).
    frozen: AtomicUsize,
    /// Threads not started in place of stuck ones (past the most stuck at once): one is started
    /// when a stuck one ends.
    owed: AtomicUsize,
    /// Connections answered and to be closed gently (see [`closer`]).
    closer: SyncSender<(TcpStream, u16)>,
}

/// Starts serving `site` and returns at once.
pub fn serve<D: 'static>(site: Site<D>, mut cfg: Config) -> io::Result<Server> {
    // a site compiled by a PHS of another scheme is not served: its code and this runtime would
    // not agree (crate::sign). Whether its pages carry the signature is the site's own setting.
    if let Err(why) = site.sign.check() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, why));
    }
    // FastCGI believes what the web server says of the visitor (its address, HTTPS): only the
    // web servers in --trust-proxy may speak it (Fable's review F-05)
    if cfg.fastcgi && cfg.trust_proxy.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "FastCGI ต้องบอกที่อยู่ของ web server ข้างหน้าใน --trust-proxy (trust_proxy) / FastCGI needs the web server in front named in --trust-proxy",
        ));
    }
    // every connection waiting holds a file (two in the lobby's and the queue's worth, two for each
    // thread, the closer's): past the process's limit the site could open nothing, not even its
    // database (Fable's review F-06)
    if let Some(files) = open_files_limit() {
        let room = files.saturating_sub(4 * cfg.threads + 300) / 2;
        if room < cfg.queue {
            eprintln!("phs: เปิดไฟล์ได้ {files} ตัว: คิวลดจาก {} เหลือ {} (ตั้ง LimitNOFILE / ulimit -n ให้สูงขึ้น) / open files limited to {files}: queue {} cut to {}", cfg.queue, room.max(1), cfg.queue, room.max(1));
            cfg.queue = room.max(1);
        }
    }
    // a site converted from PHP: its `__DIR__`s, `require`s and files are under the site's folder
    // (php::rt::site_path), wherever the program was started from; a whole path, as PHP's
    // `__DIR__` is (a page hands it to another program: a browser's file:/// link, a working folder)
    let whole = std::path::absolute(&cfg.root).unwrap_or_else(|_| cfg.root.clone());
    crate::php::rt::set_root(&whole.to_string_lossy().replace('\\', "/"));
    // the site's data (sessions, uploads, its database) must never be a file the world can ask for
    let public = cfg.root.join("public");
    let data = std::env::var_os("PHS_DATA").map(PathBuf::from);
    for d in [data.as_deref(), cfg.session_dir.as_deref(), Some(crate::upload::folder().as_path())].into_iter().flatten() {
        if public.exists() && crate::secure::is_within(d, &public) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{}: โฟลเดอร์ข้อมูลอยู่ใต้ public/ ซึ่งใครก็ขอได้ ย้ายออก / the data folder is inside public/, where anyone may fetch it", d.display()),
            ));
        }
    }
    // files a process killed while reading an upload left behind (F-12)
    crate::upload::sweep_left(UPLOAD_LEFT);
    // a site whose public/ files could never be served does not start silently (F-10)
    crate::files::can_serve(&cfg.root).map_err(|why| io::Error::new(io::ErrorKind::Unsupported, why))?;
    let given = given_listener()?;
    let is_shared = given.is_some();
    let listener = match given {
        Some(l) => l,
        None => bind(&cfg.listen, cfg.backlog, cfg.bind_wait)?,
    };
    if let Some(cap) = phai_sys::listen::effective_cap().filter(|&c| c < cfg.backlog) {
        eprintln!("phs: ระบบรับคิวรอเชื่อมต่อได้ {cap} ไม่ถึง {} (ตั้ง sysctl net.core.somaxconn ให้สูงขึ้น) / the system holds {cap} waiting connections, not {} (raise net.core.somaxconn)", cfg.backlog, cfg.backlog);
    }
    let addr = listener.local_addr()?;
    let (tx, rx) = sync_channel::<Visit>(cfg.queue);
    let (lobby_tx, lobby_rx) = channel::<Visit>();
    let door = crate::guard::Door::new(cfg.max_per_ip, cfg.rate_per_ip, cfg.burst_per_ip, if cfg.fastcgi { Vec::new() } else { cfg.trust_proxy.clone() });
    let stop = Arc::new(AtomicBool::new(false));
    let served = Arc::new(AtomicU64::new(0));
    let replaced = Arc::new(AtomicUsize::new(0));
    let router = route::Router::new(site.routes);
    let waiting = Arc::new(AtomicUsize::new(0));
    let busy = Arc::new(AtomicUsize::new(0));
    let arriving = Arc::new(AtomicUsize::new(0));
    let taking = Arc::new(AtomicBool::new(true));
    let shared = Arc::new(Shared {
        site,
        cfg: cfg.clone(),
        epoch: Instant::now(),
        build_id: format!("{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)),
        served: served.clone(),
        replaced: replaced.clone(),
        slots: Mutex::new(Vec::new()),
        rx: Mutex::new(rx),
        lobby: lobby_tx,
        uploads: AtomicUsize::new(0),
        waiting: waiting.clone(),
        busy: busy.clone(),
        arriving: arriving.clone(),
        sessions: Arc::new(match &cfg.session_dir {
            Some(d) => crate::secure::Sessions::in_dir(d, cfg.session_idle, cfg.session_max),
            None => crate::secure::Sessions::new(cfg.session_idle, cfg.session_max),
        }),
        router,
        backoff: Arc::new(crate::guard::Backoff::default()),
        stop: stop.clone(),
        door: door.clone(),
        stuck: AtomicUsize::new(0),
        frozen: AtomicUsize::new(0),
        owed: AtomicUsize::new(0),
        closer: closer(),
    });
    for _ in 0..cfg.threads {
        start_worker(shared.clone());
    }
    {
        let shared = shared.clone();
        let stop = stop.clone();
        std::thread::Builder::new().name("phs-watch".into()).spawn(move || watch(shared, stop))?;
    }
    if !cfg.fastcgi {
        let shared = shared.clone();
        let tx = tx.clone();
        std::thread::Builder::new().name("phs-lobby".into()).spawn(move || lobby(shared, lobby_rx, tx))?;
    }
    {
        let stop = stop.clone();
        let fastcgi = cfg.fastcgi;
        let waiting = waiting.clone();
        let closer = shared.closer.clone();
        let head_timeout = cfg.head_timeout;
        let web_servers = cfg.trust_proxy.clone();
        let taking = taking.clone();
        std::thread::Builder::new().name("phs-accept".into()).spawn(move || {
            accept(listener, is_shared, tx, stop, fastcgi, waiting, door, closer, head_timeout, web_servers);
            taking.store(false, Ordering::SeqCst);
        })?;
    }
    Ok(Server { addr, stop, served, replaced, waiting, busy, arriving, shared: is_shared, taking })
}

/// Serves until the process ends: what a site's `main` calls.
pub fn run<D: 'static>(site: Site<D>) {
    run_over(site, Config::default())
}

/// [`run`] for a site converted from PHP: PHP's own defaults where they differ from phs's, so the
/// site takes what it took under PHP (a body up to `post_max_size`, 8 MB: a logo or a file sent
/// as a data URL in JSON). `--max-body` still says otherwise.
pub fn run_php<D: 'static>(site: Site<D>) {
    let mut base = Config::default();
    base.limits.body = base.limits.body.max(PHP_POST_MAX);
    run_over(site, base)
}

/// PHP's `post_max_size` as it comes (8M).
pub const PHP_POST_MAX: usize = 8 << 20;

fn run_over<D: 'static>(site: Site<D>, base: Config) {
    let cfg = match Config::from_args_over(base) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("phs: {e}");
            std::process::exit(2);
        }
    };
    // the wall goes up before the first thread (Landlock and seccomp hold for this thread and
    // those it starts after)
    crate::wall::enter_if_asked(&cfg.root);
    let dev = cfg.dev;
    let fastcgi = cfg.fastcgi;
    let stop_file = cfg.stop_file.clone();
    let stdin_closed = std::sync::Arc::new(AtomicBool::new(false));
    if cfg.until_stdin_closes {
        let closed = stdin_closed.clone();
        std::thread::spawn(move || {
            // whatever comes (a piped log's lines) is read and dropped; the end or an error of the
            // pipe means whoever started this has gone
            let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
            closed.store(true, Ordering::SeqCst);
        });
    }
    let page_limit = cfg.page_limit + Duration::from_secs(1);
    // started by a program that holds a pipe to it: Apache on Windows reads its config in two
    // processes, and each starts the piped log, so a second copy finds the address taken (found
    // 2026-12-13: "cannot listen" over and over, as Apache starts a piped log again each time it
    // ends). That copy stays and waits for the address, reading its pipe, and ends with the pipe;
    // if the first one ends, it takes the address over
    if cfg.until_stdin_closes {
        let mut said = false;
        loop {
            match TcpListener::bind(&cfg.listen) {
                Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
                    if !said {
                        eprintln!("phs: {} is taken: waiting for it until stdin closes", cfg.listen);
                        said = true;
                    }
                    if stdin_closed.load(Ordering::SeqCst) {
                        std::process::exit(0);
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
                _ => break,
            }
        }
    }
    match serve(site, cfg) {
        Ok(s) => {
            let how = if fastcgi { "fastcgi://" } else { "http://" };
            eprintln!("phs: {} at {how}{}/{}", site.name, s.addr, if dev { " (dev)" } else { "" });
            // the stop file, or SIGTERM/SIGINT (Fable's review F-21): either ends it gently
            phai_sys::signal::catch_term();
            while !phai_sys::signal::term_asked()
                && !stop_file.as_ref().is_some_and(|f| f.exists())
                && !stdin_closed.load(Ordering::SeqCst)
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            s.stop();
            let t = Instant::now();
            while s.unfinished() && t.elapsed() < page_limit {
                std::thread::sleep(Duration::from_millis(10));
            }
            eprintln!("phs: {} stopped ({} served)", site.name, s.served.load(Ordering::SeqCst));
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("phs: cannot listen: {e}");
            std::process::exit(1);
        }
    }
}

/// An upload file this old is left from a process that ended mid-upload (the slowest a 64 MiB
/// upload may come is about 70 minutes): swept at the start and every minute after.
const UPLOAD_LEFT: Duration = Duration::from_secs(3 * 3600);

/// The most files this process may have open (its soft limit), where the system says
/// (`/proc/self/limits` on Linux).
fn open_files_limit() -> Option<usize> {
    let text = std::fs::read_to_string("/proc/self/limits").ok()?;
    let line = text.lines().find(|l| l.starts_with("Max open files"))?;
    line["Max open files".len()..].split_whitespace().next()?.parse().ok()
}

/// `phs serve` (Linux) holds a site's listening socket itself and gives it to each version as its
/// standard input, saying so with this in the environment. Old and new take from one queue, so a
/// visitor who comes while versions change waits in it and is answered by one of them. phs serve
/// looks for this name in a site's program: one built by an older PHS does not have it, and binds
/// its address itself as before.
pub const LISTENER_ENV: &str = "PHS_LISTENER_ON_STDIN";

#[cfg(target_os = "linux")]
fn given_listener() -> io::Result<Option<TcpListener>> {
    // black_box: the name stays whole in the program, where phs serve looks for it
    if std::env::var_os(std::hint::black_box(LISTENER_ENV)).is_none() {
        return Ok(None);
    }
    phs_keep::listener_on_stdin().map(Some)
}

#[cfg(not(target_os = "linux"))]
fn given_listener() -> io::Result<Option<TcpListener>> {
    Ok(None)
}

/// The next connection on a socket shared with another version; `None` once told to stop, with
/// none taken after: those still in the queue are the other version's.
#[cfg(target_os = "linux")]
fn next_shared(l: &TcpListener, stop: &AtomicBool) -> Option<io::Result<TcpStream>> {
    while !stop.load(Ordering::SeqCst) {
        match l.accept() {
            // none now, or another version took it
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                let _ = phs_keep::wait_ready(l, 50);
            }
            other => return Some(other.map(|(c, _)| c)),
        }
    }
    None
}

#[cfg(not(target_os = "linux"))]
fn next_shared(_: &TcpListener, _: &AtomicBool) -> Option<io::Result<TcpStream>> {
    None
}

/// Binds with `backlog` connections waiting at most ([`phai_sys::listen`]), trying again while
/// the address is held, for at most `wait`.
fn bind(addr: &str, backlog: u32, wait: Duration) -> io::Result<TcpListener> {
    let until = Instant::now() + wait;
    loop {
        match phai_sys::listen::bind(addr, backlog) {
            Err(e) if e.kind() == io::ErrorKind::AddrInUse && Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            other => return other,
        }
    }
}

/// Most connections the closer holds at once; its queue is as long. Past it the oldest is let go
/// (it has had the longest to read its answer).
const CLOSING_MOST: usize = 4096;

/// How long a turned-away connection is held for its answer to be read and its request drained.
const CLOSING_FOR: Duration = Duration::from_secs(1);

/// What is read off a turned-away connection at most, so the close is not a reset.
const CLOSING_READ: usize = 64 * 1024;

/// One connection being turned away.
struct Closing {
    conn: TcpStream,
    /// The answer's bytes still to write.
    out: Vec<u8>,
    sent: usize,
    shut: bool,
    read: usize,
    until: Instant,
}

impl Closing {
    fn new(conn: TcpStream, status: u16) -> Closing {
        let out = if status != 0 { turned_away(status).to_bytes(now_unix(), false) } else { Vec::new() };
        let _ = conn.set_nonblocking(true);
        Closing { conn, out, sent: 0, shut: false, read: 0, until: Instant::now() + CLOSING_FOR }
    }

    /// Goes on as far as it can without waiting: the answer written, the sending side closed, then
    /// what the visitor sent read off. True: done with (closed when dropped).
    fn step(&mut self, buf: &mut [u8], now: Instant) -> (bool, bool) {
        let mut moved = false;
        while self.sent < self.out.len() {
            match (&self.conn).write(&self.out[self.sent..]) {
                Ok(0) => return (true, moved),
                Ok(n) => {
                    self.sent += n;
                    moved = true;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return (now >= self.until, moved),
                Err(_) => return (true, moved),
            }
        }
        if !self.shut {
            self.shut = true;
            self.out = Vec::new();
            let _ = self.conn.shutdown(std::net::Shutdown::Write);
        }
        while self.read < CLOSING_READ {
            match (&self.conn).read(buf) {
                Ok(0) => return (true, moved),
                Ok(n) => {
                    self.read += n;
                    moved = true;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return (now >= self.until, moved),
                Err(_) => return (true, moved),
            }
        }
        (true, moved)
    }
}

/// Answers the connections turned away (every thread busy, the queue or the lobby full, an upload
/// refused) off the accept loop and off the threads: the answer (429 or 503 with Retry-After) written
/// at once, the sending side closed, then what the visitor sent read off until it closes (at most
/// [`CLOSING_READ`] or [`CLOSING_FOR`]), so the answer is not lost to a reset (a socket closed with
/// unread data resets, and a reset throws away what the visitor had not read yet). Status 0:
/// answered already, only closed so. What if:
/// - thousands are turned away at once: one thread holds them all, none blocking it (each without
///   waiting, as the lobby does), at most [`CLOSING_MOST`], each for at most [`CLOSING_FOR`]; past
///   that the oldest is let go. Once one thread took them in turn, waiting on each, and its queue
///   of 256 filled within a second of a flood: the rest were dropped with their request unread, a
///   reset, and the 503 never arrived (load test of 2026-12-15);
/// - its queue is full all the same: [`turn_away_at_once`] answers on the spot.
fn closer() -> SyncSender<(TcpStream, u16)> {
    let (tx, rx) = sync_channel::<(TcpStream, u16)>(CLOSING_MOST);
    let _ = std::thread::Builder::new().name("phs-closer".into()).spawn(move || {
        let mut held: std::collections::VecDeque<Closing> = std::collections::VecDeque::new();
        let mut buf = vec![0u8; 8192];
        let mut nap = Duration::from_millis(1);
        let take = |held: &mut std::collections::VecDeque<Closing>, buf: &mut [u8], (conn, status): (TcpStream, u16)| {
            if held.len() >= CLOSING_MOST {
                held.pop_front();
            }
            let mut c = Closing::new(conn, status);
            if !c.step(buf, Instant::now()).0 {
                held.push_back(c);
            }
        };
        loop {
            // nothing held: wait for the next one; held: wait no longer than the nap
            let first = if held.is_empty() { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { rx.recv_timeout(nap) };
            match first {
                Ok(x) => take(&mut held, &mut buf, x),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    if held.is_empty() {
                        return;
                    }
                    std::thread::sleep(nap);
                }
            }
            while let Ok(x) = rx.try_recv() {
                take(&mut held, &mut buf, x);
            }
            let now = Instant::now();
            let mut moved = false;
            held.retain_mut(|c| {
                let (done, m) = c.step(&mut buf, now);
                moved |= m;
                !done
            });
            nap = if moved { Duration::from_millis(1) } else { (nap * 2).min(Duration::from_millis(10)) };
        }
    });
    tx
}

/// Hands a turned-away connection to the closer; its queue full, answers it here without waiting
/// (the answer written if the socket takes it, the sending side closed) and lets it go.
fn turn_away(closer: &SyncSender<(TcpStream, u16)>, conn: TcpStream, status: u16) {
    if let Err(TrySendError::Full((conn, status)) | TrySendError::Disconnected((conn, status))) = closer.try_send((conn, status)) {
        turn_away_at_once(conn, status);
    }
}

/// The closer's work without the waiting: for when it has no room.
fn turn_away_at_once(conn: TcpStream, status: u16) {
    let mut c = Closing::new(conn, status);
    let mut buf = [0u8; 1024];
    let _ = c.step(&mut buf, Instant::now());
}

#[allow(clippy::too_many_arguments)]
fn accept(listener: TcpListener, shared: bool, tx: SyncSender<Visit>, stop: Arc<AtomicBool>, fastcgi: bool, waiting: Arc<AtomicUsize>, door: Arc<crate::guard::Door>, turned_away: SyncSender<(TcpStream, u16)>, head_timeout: Duration, web_servers: Vec<std::net::IpAddr>) {
    let mut nap = Duration::from_millis(1);
    let mut own = listener.incoming();
    while let Some(conn) = if shared { next_shared(&listener, &stop) } else { own.next() } {
        // one taken from a shared socket is answered as any other: the stop is seen before the next
        let stopping = !shared && stop.load(Ordering::SeqCst);
        let Ok(conn) = conn else {
            if stopping {
                break;
            }
            // out of files (EMFILE) or memory: the same error at once, again and again, would keep
            // a core busy for nothing; a pause, longer each time, lets connections end (F-06)
            std::thread::sleep(nap);
            nap = (nap * 2).min(Duration::from_millis(200));
            continue;
        };
        nap = Duration::from_millis(1);
        // FastCGI from anyone but the web servers named: refused, as it says who the visitor is (F-05)
        if fastcgi && !stopping && !conn.peer_addr().is_ok_and(|a| web_servers.contains(&a.ip().to_canonical())) {
            crate::log::refused(0, "FastCGI from an address not in trust_proxy", conn.peer_addr().ok().map(|a| a.ip()), "");
            drop(conn);
            continue;
        }
        if stopping {
            // a real one taken just as the stop came (or the stop's own wake-up): answer it
            waiting.fetch_add(1, Ordering::SeqCst);
            if tx.try_send(Visit::new(conn, crate::guard::Ticket::none(), head_timeout)).is_err() {
                waiting.fetch_sub(1, Ordering::SeqCst);
            }
            break;
        }
        // one address may not take the site for itself (p5): not for FastCGI, where the one
        // connected is the web server in front
        let ticket = if fastcgi {
            crate::guard::Ticket::none()
        } else {
            match conn.peer_addr().map(|a| door.admit(a.ip())) {
                Ok(Ok(t)) => t,
                Ok(Err(why)) => {
                    let status = if why == crate::guard::TurnedAway::TooFast { 429 } else { 503 };
                    crate::log::refused(status, why_text(why), conn.peer_addr().ok().map(|a| a.ip()), "");
                    turn_away(&turned_away, conn, status);
                    continue;
                }
                Err(_) => crate::guard::Ticket::none(),
            }
        };
        // counted before it is sent, so a thread never takes away more than was counted
        waiting.fetch_add(1, Ordering::SeqCst);
        match tx.try_send(Visit::new(conn, ticket, head_timeout)) {
            Ok(()) => {}
            Err(e) => {
                waiting.fetch_sub(1, Ordering::SeqCst);
                match e {
            TrySendError::Full(v) if fastcgi => drop(v), // the web server in front answers 502
            TrySendError::Full(Visit { conn, .. }) => {
                // every thread busy and the queue full: say so now rather than keep them waiting
                crate::log::refused(503, "busy", conn.peer_addr().ok().map(|a| a.ip()), "");
                turn_away(&turned_away, conn, 503);
            }
            TrySendError::Disconnected(_) => break,
                }
            }
        }
    }
}

/// The answer to one turned away at the door: 429 (too fast) or 503 (too many at once).
fn turned_away(status: u16) -> phai_http::Response {
    if status == 429 {
        phai_http::Response::text(429, "429 ขอถี่เกินไป ช้าลงหน่อย (too many requests)\n").with("Retry-After", "1")
    } else {
        phai_http::Response::text(503, "503 ไม่ว่าง ลองใหม่อีกครู่ (busy, try again shortly)\n").with("Retry-After", "2")
    }
}

/// The visitor's address. From anyone but a proxy the site trusts (`--trust-proxy`): the address
/// connected. From such a proxy: `X-Forwarded-For` read from its right end (every line of it, the
/// last last), past the trusted proxies, to the first address that is not one; that one is the
/// visitor, as the nearest proxy saw it. What stands left of it the visitor may have written
/// itself, so it is never read. A part that is not an address stops the reading, and no
/// `X-Forwarded-For` at all gives `None` (not known): the proxy's own address for everyone would
/// make every visitor one, sharing one rate and one wait after wrong passwords, so one attacker
/// could keep everyone from logging in (the audit of 2026-12-12, v3 HIGH-01). A proxy trusted must
/// set the field (nginx: `proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for`).
pub fn client_ip(peer: Option<std::net::IpAddr>, http: &phai_http::Request, trust: &[std::net::IpAddr]) -> Option<std::net::IpAddr> {
    let peer = peer?.to_canonical();
    if !trust.contains(&peer) {
        return Some(peer);
    }
    let lines: Vec<&str> = http.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("x-forwarded-for")).map(|(_, v)| v.as_str()).collect();
    // at most 32 hops: a field padded with thousands of proxies is read no further
    for part in lines.iter().rev().flat_map(|l| l.rsplit(',')).take(32) {
        let part = part.trim();
        let ip = part.parse::<std::net::IpAddr>().ok().or_else(|| part.parse::<std::net::SocketAddr>().ok().map(|a| a.ip()))?.to_canonical();
        if !trust.contains(&ip) {
            return Some(ip);
        }
    }
    None
}

/// A proxy in front that does not say who the visitor is, or that the visit came over HTTPS,
/// leaves PHS without a limit for each visitor, or with cookies and HSTS for plain HTTP: said in
/// the log once each, so it is seen (Fable's review F-22).
/// (A visit straight from the proxy's own address, such as a check from the same machine, looks
/// the same: the log says so.)
fn proxy_says_too_little(http: &phai_http::Request, peer: Option<std::net::IpAddr>) {
    let from = peer.map(|p| p.to_string()).unwrap_or_default();
    use std::sync::atomic::AtomicBool;
    static NO_FOR: AtomicBool = AtomicBool::new(false);
    static NO_PROTO: AtomicBool = AtomicBool::new(false);
    if http.header("x-forwarded-for").is_none() && !NO_FOR.swap(true, Ordering::Relaxed) {
        eprintln!("phs: a request from {from} (in trust_proxy) has no X-Forwarded-For: if a proxy is in front, every visitor counts as it, with no limit for each (nginx: proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for); a visit straight from that address is fine (said once)");
    }
    if http.header("x-forwarded-proto").is_none() && !NO_PROTO.swap(true, Ordering::Relaxed) {
        eprintln!("phs: a request from {from} (in trust_proxy) has no X-Forwarded-Proto: if HTTPS ends at a proxy in front, cookies are not Secure and no HSTS is sent (nginx: proxy_set_header X-Forwarded-Proto $scheme) (said once)");
    }
}

fn why_text(why: crate::guard::TurnedAway) -> &'static str {
    match why {
        crate::guard::TurnedAway::TooFast => "too many requests from one address",
        crate::guard::TurnedAway::TooMany => "too many connections from one address",
    }
}

/// The thread's database connection, opened when first needed (again after a failure).
fn ensure_db<'d, D: 'static>(shared: &Shared<D>, db: &'d mut Option<D>) -> Option<&'d D> {
    if db.is_none() {
        match (shared.site.open_db)() {
            Ok(d) => *db = Some(d),
            Err(e) => eprintln!("phs: database: {e}"),
        }
    }
    db.as_ref()
}

/// After a request: a page that panicked may have left a transaction open, holding the database's
/// lock for every thread; its connection is let go and a new one opened for the next request
/// (the audit of 2026-12-12).
fn after_panic<D>(slot: &Slot, db: &mut Option<D>) {
    if slot.panicked.swap(false, Ordering::SeqCst) {
        *db = None;
    }
}

/// Milliseconds since the server began (never 0), for [`Slot::begin`].
fn since<D: 'static>(shared: &Shared<D>) -> u64 {
    shared.epoch.elapsed().as_millis() as u64 + 1
}

fn start_worker<D: 'static>(shared: Arc<Shared<D>>) {
    let slot = Arc::new(Slot::new());
    shared.slots.lock().unwrap().push(slot.clone());
    let _ = std::thread::Builder::new().name("phs-worker".into()).spawn(move || worker(shared, slot));
}

fn worker<D: 'static>(shared: Arc<Shared<D>>, slot: Arc<Slot>) {
    let mut db: Option<D> = None;
    CLOCK.with(|c| *c.borrow_mut() = Some((slot.clone(), shared.epoch)));
    loop {
        // the ticket stays until the connection is done: its address's count goes down then
        let visit = {
            let rx = shared.rx.lock().unwrap();
            match rx.recv() {
                Ok(c) => c,
                Err(_) => return,
            }
        };
        shared.waiting.fetch_sub(1, Ordering::SeqCst);
        shared.busy.fetch_add(1, Ordering::SeqCst);
        *slot.conn.lock().unwrap() = visit.conn.try_clone().ok();
        slot.begin(since(&shared));
        // a panic outside the page's own catch (opening the database, reading the request) would
        // end this thread for good and leave `busy` counted: caught here too, the database let go
        // (Fable's review F-18)
        let back = match catch_unwind(AssertUnwindSafe(|| handle(&shared, visit, &mut db, &slot))) {
            Ok(b) => b,
            Err(_) => {
                eprintln!("phs: a request panicked outside its page; the thread goes on");
                db = None;
                None
            }
        };
        if back.is_some() {
            shared.arriving.fetch_add(1, Ordering::SeqCst);
        }
        shared.busy.fetch_sub(1, Ordering::SeqCst);
        *slot.conn.lock().unwrap() = None;
        if shared.cfg.fastcgi {
            shared.served.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(v) = back {
            // its next head is still coming: it waits in the lobby, not on this thread
            if shared.lobby.send(v).is_err() {
                shared.arriving.fetch_sub(1, Ordering::SeqCst);
            }
        }
        if !slot.finish() {
            // another thread took this one's place while it was stuck (or the watch starts one
            // now that this one ends)
            shared.stuck.fetch_sub(1, Ordering::SeqCst);
            return;
        }
    }
}

/// Every half second: a page past its time limit gets 503 on its connection, and a new thread
/// takes its place (a thread cannot be stopped from outside; the stuck one ends when its page does).
/// At most `threads * 2` (at least 4) stuck at once are replaced: past that the site works on with
/// fewer threads until a stuck one ends, rather than start threads without end for a page that
/// never ends (the audit of 2026-12-12).
fn watch<D: 'static>(shared: Arc<Shared<D>>, stop: Arc<AtomicBool>) {
    let limit = shared.cfg.page_limit.as_millis() as u64;
    let most_stuck = (shared.cfg.threads * 2).max(4);
    let mut last_sweep = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(500));
        if last_sweep.elapsed() >= Duration::from_secs(60) {
            shared.sessions.sweep();
            crate::upload::sweep_left(UPLOAD_LEFT);
            last_sweep = Instant::now();
        }
        let now = shared.epoch.elapsed().as_millis() as u64;
        let stuck: Vec<(Arc<Slot>, u64)> = shared
            .slots
            .lock()
            .unwrap()
            .iter()
            .map(|s| (s.clone(), s.work.load(Ordering::SeqCst)))
            .filter(|(s, w)| past(*w, s.limit_ms.load(Ordering::SeqCst), now, limit) || frozen(*w, &s.mem))
            .collect();
        for (s, w) in stuck {
            // the very request seen: if it ended (or another began) meanwhile, it is not stuck
            if s.work.compare_exchange(w, (w & !3) | GIVEN_UP, Ordering::SeqCst, Ordering::SeqCst).is_err() {
                continue;
            }
            let page = *s.page.lock().unwrap();
            let memory = s.mem.state() == phai_alloc::FROZEN;
            if let Some(c) = s.conn.lock().unwrap().take() {
                if w & 3 == WORKING && !shared.cfg.fastcgi {
                    let r = if memory {
                        phai_http::Response::text(500, "500 หน้านี้ใช้หน่วยความจำเกินงบ (the page took too much memory)\n")
                    } else {
                        phai_http::Response::text(503, "503 หน้านี้ใช้เวลานานเกินไป (the page took too long)\n")
                    };
                    let _ = (&c).write_all(&r.to_bytes(now_unix(), false));
                }
                let _ = c.shutdown(std::net::Shutdown::Both);
            }
            shared.replaced.fetch_add(1, Ordering::Relaxed);
            let mut slots = shared.slots.lock().unwrap();
            slots.retain(|x| !Arc::ptr_eq(x, &s));
            drop(slots);
            shared.stuck.fetch_add(1, Ordering::SeqCst);
            shared.owed.fetch_add(1, Ordering::SeqCst);
            if memory {
                shared.frozen.fetch_add(1, Ordering::SeqCst);
                eprintln!("phs: {page} ใช้หน่วยความจำเกินงบ {} MB: ตอบ 500, thread นั้นหยุดไว้ถาวร และเริ่ม thread ใหม่แทน (a page passed its memory budget; its thread is frozen, replaced)", shared.cfg.max_memory.saturating_add(shared.cfg.max_memory / 2) >> 20);
                pay_owed(&shared, most_stuck);
            } else if pay_owed(&shared, most_stuck) {
                eprintln!("phs: {page} ทำงานเกิน {} วินาที: ตอบ 503 และเริ่ม thread ใหม่แทน (a page ran past its limit; replaced)", limit / 1000);
            } else {
                eprintln!("phs: {page} ทำงานเกิน {} วินาที: ตอบ 503; thread ค้างครบ {most_stuck} แล้ว รอตัวที่ค้างจบก่อนจึงเริ่มใหม่ (a page ran past its limit; {most_stuck} stuck already, replaced when one ends)", limit / 1000);
            }
        }
        // stuck ones that ended make room for those owed
        let room = pay_owed(&shared, most_stuck);
        let frozen = shared.frozen.load(Ordering::SeqCst);
        if must_end(frozen, room, shared.cfg.threads) {
            // the memory of a frozen thread comes back only when the process ends: before frozen
            // ones add up (or one holds what the others wait for), the process ends and `phs serve`
            // starts it again (lesson 4: down for a moment, never taken)
            eprintln!("phs: thread ที่ใช้หน่วยความจำเกินงบหยุดค้างไว้ {frozen} ตัว: ปิด process ให้ phs serve เปิดใหม่ (frozen threads hold memory only an end gives back: exiting to be started again)");
            std::process::exit(MEMORY_EXIT);
        }
    }
}

/// The exit status of a server that ended itself for its frozen threads (`EX_SOFTWARE`).
pub const MEMORY_EXIT: i32 = 70;

/// Whether a request's thread, seen as `w`, is frozen past its memory budget.
fn frozen(w: u64, mem: &phai_alloc::Watch) -> bool {
    matches!(w & 3, WORKING | SENT) && mem.state() == phai_alloc::FROZEN
}

/// The watch's question after each round: must the process end for its `frozen` threads? Yes once
/// they are as many as the threads (they hold at most `threads` x the hard line, as many as the
/// working threads may), or when any is frozen and no thread can be started in place of the stuck
/// (`room` false: a frozen one may hold a lock the others wait on, and the site would stand still).
fn must_end(frozen: usize, room: bool, threads: usize) -> bool {
    frozen > 0 && (frozen >= threads.max(1) || !room)
}

#[cfg(test)]
mod memory_tests {
    #[test]
    fn frozen_threads_end_the_process_before_they_add_up() {
        use super::must_end;
        assert!(!must_end(0, false, 4), "none frozen: the site works on as before");
        assert!(!must_end(1, true, 4));
        assert!(!must_end(3, true, 4));
        assert!(must_end(4, true, 4), "as many as the threads");
        assert!(must_end(1, false, 4), "one frozen and no room for the stuck: it may hold a lock");
        assert!(must_end(1, true, 0));
    }
}

/// Starts the threads owed while the stuck ones beside the started ones stay at most `most_stuck`
/// (threads running: `threads + most_stuck` at most). Only the watch calls it. Whether none is owed.
fn pay_owed<D: 'static>(shared: &Arc<Shared<D>>, most_stuck: usize) -> bool {
    loop {
        let owed = shared.owed.load(Ordering::SeqCst);
        if owed == 0 {
            return true;
        }
        if shared.stuck.load(Ordering::SeqCst) as i64 - owed as i64 >= most_stuck as i64 {
            return false;
        }
        shared.owed.fetch_sub(1, Ordering::SeqCst);
        start_worker(shared.clone());
    }
}

const DEV_JS: &str = "// phs dev: reload when the site is built again\n(function(){var id=null;function tick(){fetch('/__phs/id',{cache:'no-store'}).then(function(r){return r.text()}).then(function(t){if(id===null)id=t;else if(t!==id){location.reload();return}setTimeout(tick,300)}).catch(function(){setTimeout(tick,300)})}tick()})();\n";

/// A connection read against a deadline: each read waits at most until it, and none starts
/// after it. What a trickle of bytes cannot stretch.
struct Paced<'a> {
    conn: &'a TcpStream,
    /// What came before and is not read yet (from the lobby, or after the last request): read first.
    pre: Vec<u8>,
    at: usize,
    until: Instant,
    idle: Duration,
}

impl Paced<'_> {
    /// Puts `left` back in front of what is still to be read.
    fn put_back(&mut self, mut left: Vec<u8>) {
        left.extend_from_slice(&self.pre[self.at..]);
        self.pre = left;
        self.at = 0;
    }

    /// What came and is not read yet, taken away.
    fn take_rest(&mut self) -> Vec<u8> {
        let rest = self.pre.split_off(self.at);
        self.pre = Vec::new();
        self.at = 0;
        rest
    }
}

impl Read for Paced<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.at < self.pre.len() {
            let n = buf.len().min(self.pre.len() - self.at);
            buf[..n].copy_from_slice(&self.pre[self.at..self.at + n]);
            self.at += n;
            if self.at == self.pre.len() {
                self.pre = Vec::new();
                self.at = 0;
            }
            return Ok(n);
        }
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the request came too slowly"));
        }
        let _ = self.conn.set_read_timeout(Some(left.min(self.idle).max(Duration::from_millis(1))));
        (&*self.conn).read(buf)
    }
}

/// Whether the asker lets the connection be kept: HTTP/1.1 without `Connection: close` (RFC 9112
/// 9.3). HTTP/1.0 is always closed: its keep-alive is an old extension not worth a second way.
fn asks_to_keep(http: &phai_http::Request) -> bool {
    http.minor >= 1 && !http.header("connection").is_some_and(|v| v.split(',').any(|t| t.trim().eq_ignore_ascii_case("close")))
}

/// More connections wait for a thread than there are threads free: a thread then hands a kept
/// connection to the lobby at once rather than wait for its next request. (It once closed it:
/// a visitor opening its connection again made one wait for a moment, every thread finishing then
/// let its own go, and those opened again in turn: 32 visitors on 44 threads, 15,732 connections
/// closed in 5 s, 2026-12-12.)
fn crowded<D: 'static>(shared: &Shared<D>) -> bool {
    let free = shared.cfg.threads.saturating_sub(shared.busy.load(Ordering::SeqCst));
    shared.waiting.load(Ordering::SeqCst) > free
}

/// A connection on its way: to a thread when the head of its next request is all there, to the
/// lobby while it is not.
struct Visit {
    conn: TcpStream,
    /// Its address's count, given back when the connection ends.
    ticket: crate::guard::Ticket,
    /// What came already and is not read yet: the start of its next request.
    pre: Vec<u8>,
    /// Requests answered on it before.
    count: usize,
    /// When the head of its first request must be all there.
    head_until: Instant,
}

impl Visit {
    fn new(conn: TcpStream, ticket: crate::guard::Ticket, head_timeout: Duration) -> Visit {
        Visit { conn, ticket, pre: Vec::new(), count: 0, head_until: Instant::now() + head_timeout }
    }
}

/// How long a thread waits itself for a head before it hands the connection to the lobby: a new
/// connection's request comes with it or right after; a kept one's next request comes at once
/// from a program, later from a person.
const FIRST_WAIT: Duration = Duration::from_millis(100);
const KEPT_WAIT: Duration = Duration::from_millis(50);

/// The most a head may be (the request line and the header fields with their line ends): one
/// longer is handed on as it is, and phai-http answers 414 or 431.
fn head_most(limits: &phai_http::Limits) -> usize {
    limits.line + limits.header_bytes + 2 * limits.headers + 16
}

/// Whether `b` holds a whole head: an empty line after its request line (CRLF or LF, as phai-http
/// reads them), the empty lines before the request line not counted (RFC 9112 2.2). `from`: where
/// to look again, so a head coming a byte at a time is not read over and over.
fn head_ends(b: &[u8], from: usize) -> bool {
    let first = b.iter().position(|&c| c != b'\r' && c != b'\n').unwrap_or(b.len());
    let start = first.max(from.saturating_sub(3));
    let b = &b[start.min(b.len())..];
    b.windows(2).any(|w| w == b"\n\n") || b.windows(3).any(|w| w == b"\n\r\n")
}

enum Gather {
    /// The head is all there (or more than a head may be, or the visitor stopped sending): read it.
    Ready,
    /// Not yet, after `wait`: to the lobby.
    Pending,
    /// Closed, or broken, with nothing of a request.
    Closed,
}

/// Reads until the head of the next request is all there, waiting at most `wait`; what is read
/// stays in `p` for the head and body to be read from.
fn gather(p: &mut Paced<'_>, limits: &phai_http::Limits, wait: Duration) -> Gather {
    let until = Instant::now() + wait;
    let most = head_most(limits);
    let mut buf = [0u8; 4096];
    let mut looked = 0;
    loop {
        let have = &p.pre[p.at..];
        if head_ends(have, looked) || have.len() >= most {
            return Gather::Ready;
        }
        looked = have.len();
        let left = until.saturating_duration_since(Instant::now());
        let _ = p.conn.set_read_timeout(Some(left.max(Duration::from_millis(1))));
        match (&*p.conn).read(&mut buf) {
            Ok(0) => return if p.pre.len() > p.at { Gather::Ready } else { Gather::Closed },
            Ok(n) => p.pre.extend_from_slice(&buf[..n]),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                if left.is_zero() || Instant::now() >= until {
                    return Gather::Pending;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Gather::Closed,
        }
    }
}

/// Whether the head at the start of `b` has a line ended by LF alone (up to its empty line).
fn bare_lf_in_head(b: &[u8]) -> bool {
    for (i, &c) in b.iter().enumerate() {
        if c == b'\n' {
            if i == 0 || b[i - 1] != b'\r' {
                return true;
            }
            if i >= 3 && &b[i - 3..=i] == b"\r\n\r\n" {
                return false;
            }
        }
    }
    false
}

/// One connection in the lobby.
struct Waiting {
    visit: Visit,
    /// Kept and quiet: ends at this unless a byte comes (then its head has `head_timeout`).
    idle_until: Option<Instant>,
    looked: usize,
}

/// The lobby: connections whose next head is still coming (a slow sender, a kept connection
/// between requests) wait here, read a little at a time without blocking, so none holds a thread;
/// each goes to the threads' queue when its head is all there. What if:
/// - a head never ends: `head_timeout` from when the connection came (or from the first byte of a
///   kept one's next request), then closed; a kept connection quiet for `keep_alive`: closed;
/// - thousands come: at most `queue` wait here (the rest get 503 at once, a kept one with nothing
///   asked closed gently instead), each holding at most a head's bytes ([`head_most`]); the
///   lobby looks at each about every 1-10 ms, more often while bytes are coming;
/// - the threads' queue is full when a head is ready: 503 and closed, as at the door;
/// - the server stops: a kept connection with nothing asked is closed; one whose request is still
///   coming keeps its time and is answered (a site's new version once cut it off, 2026-12-19).
fn lobby<D: 'static>(shared: Arc<Shared<D>>, rx: Receiver<Visit>, tx: SyncSender<Visit>) {
    let cfg = &shared.cfg;
    let most = cfg.queue.max(1);
    let head_most = head_most(&cfg.limits);
    let mut room: Vec<Waiting> = Vec::new();
    let mut buf = vec![0u8; 8192];
    let mut nap = Duration::from_millis(1);
    let come_in = |room: &mut Vec<Waiting>, v: Visit| {
        let ip = v.conn.peer_addr().ok().map(|a| a.ip());
        if room.len() >= most || v.conn.set_nonblocking(true).is_err() {
            // a kept connection with nothing more asked has no request to answer: it is closed
            // gently, as a server may close a kept connection at any time (RFC 9112 9.3), never
            // sent a 503 no one asked for (a client reads that as the answer to its next request);
            // one whose request is coming gets the 503
            let idle = v.count > 0 && v.pre.is_empty();
            if idle {
                crate::log::refused(0, "a kept connection closed: the lobby is full", ip, "");
            } else {
                crate::log::refused(503, "the lobby is full", ip, "");
            }
            turn_away(&shared.closer, v.conn, if idle { 0 } else { 503 });
            shared.arriving.fetch_sub(1, Ordering::SeqCst);
            return;
        }
        let now = Instant::now();
        let (idle_until, head_until) = match (v.count, v.pre.is_empty()) {
            (0, _) => (None, v.head_until),
            (_, true) => (Some(now + cfg.keep_alive), v.head_until),
            (_, false) => (None, now + cfg.head_timeout),
        };
        room.push(Waiting { visit: Visit { head_until, ..v }, idle_until, looked: 0 });
    };
    loop {
        if room.is_empty() {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(v) => come_in(&mut room, v),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        while let Ok(v) = rx.try_recv() {
            come_in(&mut room, v);
        }
        let stopping = shared.stop.load(Ordering::SeqCst);
        let now = Instant::now();
        let mut moved = false;
        let mut i = 0;
        while i < room.len() {
            let w = &mut room[i];
            let mut gone = false;
            match (&w.visit.conn).read(&mut buf) {
                Ok(0) => gone = true,
                Ok(n) => {
                    moved = true;
                    w.visit.pre.extend_from_slice(&buf[..n]);
                    if w.idle_until.take().is_some() {
                        w.visit.head_until = now + cfg.head_timeout;
                    }
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                Err(_) => gone = true,
            }
            let ready = !gone && (head_ends(&w.visit.pre, w.looked) || w.visit.pre.len() >= head_most);
            w.looked = w.visit.pre.len();
            let late = match w.idle_until {
                Some(t) => stopping || now >= t,
                None => now >= w.visit.head_until,
            };
            if gone || ready || late {
                let w = room.swap_remove(i);
                let ip = w.visit.conn.peer_addr().ok().map(|a| a.ip());
                if ready {
                    let _ = w.visit.conn.set_nonblocking(false);
                    shared.waiting.fetch_add(1, Ordering::SeqCst);
                    match tx.try_send(w.visit) {
                        Ok(()) => {}
                        Err(e) => {
                            shared.waiting.fetch_sub(1, Ordering::SeqCst);
                            if let TrySendError::Full(v) = e {
                                crate::log::refused(503, "busy", ip, "");
                                turn_away(&shared.closer, v.conn, 503);
                            }
                        }
                    }
                } else if late && w.idle_until.is_none() {
                    // a head that did not come in time (slowloris): closed at once, as the thread
                    // did, so the sender's next byte fails
                    crate::log::refused(0, "a broken or slow head", ip, "");
                    let _ = w.visit.conn.shutdown(std::net::Shutdown::Both);
                }
                shared.arriving.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            i += 1;
        }
        nap = if moved { Duration::from_millis(1) } else { (nap * 2).min(Duration::from_millis(10)) };
        std::thread::sleep(nap);
    }
}

/// Answers 503 to a request whose body is still coming, then closes gently (the body unread).
fn refuse_now(shared: &Shared<impl Sized>, conn: &TcpStream, slot: &Slot, why: &str, ip: Option<std::net::IpAddr>, path: &str) {
    crate::log::refused(503, why, ip, path);
    if slot.claim() {
        let _ = turned_away(503).write_to(&mut &*conn, now_unix(), false);
    }
    if let Ok(c) = conn.try_clone() {
        turn_away(&shared.closer, c, 0);
    }
}

/// Bodies at once from one address: a quarter of the threads, at least 2.
fn bodies_per_ip(cfg: &Config) -> usize {
    (cfg.threads / 4).max(2)
}

/// Uploads at once from everyone: half the threads, at least 1, so the rest answer pages.
fn uploads_at_once(cfg: &Config) -> usize {
    (cfg.threads / 2).max(1)
}

/// An upload being read, counted in [`Shared::uploads`] until dropped.
struct Uploading<'a>(&'a AtomicUsize);

impl<'a> Uploading<'a> {
    fn take(n: &'a AtomicUsize, most: usize) -> Option<Uploading<'a>> {
        n.try_update(Ordering::SeqCst, Ordering::SeqCst, |u| (u < most).then_some(u + 1)).ok().map(|_| Uploading(n))
    }
}

impl Drop for Uploading<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Answers the requests on one connection while their heads come; gives the connection back
/// (for the lobby) when the head of its next request is not there within [`KEPT_WAIT`].
fn handle<D: 'static>(shared: &Shared<D>, visit: Visit, db: &mut Option<D>, slot: &Slot) -> Option<Visit> {
    let cfg = &shared.cfg;
    let Visit { conn, ticket, pre, mut count, head_until } = visit;
    let _ = conn.set_read_timeout(Some(cfg.read_timeout));
    let _ = conn.set_write_timeout(Some(cfg.write_timeout));
    let _ = conn.set_nodelay(true);
    if cfg.fastcgi {
        fastcgi_conn(shared, &conn, db, slot);
        return None;
    }
    let rest = serve_http(shared, &conn, &ticket, pre, &mut count, head_until, db, slot)?;
    Some(Visit { conn, ticket, pre: rest, count, head_until })
}

/// The requests of one HTTP connection, one after another; `Some(what came)` when the next head
/// is still coming and the connection goes to the lobby.
#[allow(clippy::too_many_arguments)]
fn serve_http<D: 'static>(shared: &Shared<D>, conn: &TcpStream, ticket: &crate::guard::Ticket, pre: Vec<u8>, count: &mut usize, head_until: Instant, db: &mut Option<D>, slot: &Slot) -> Option<Vec<u8>> {
    let cfg = &shared.cfg;
    let mut reader = BufReader::new(Paced { conn, pre, at: 0, until: head_until, idle: cfg.read_timeout });
    let peer = conn.peer_addr().map(|a| a.ip().to_canonical()).ok();
    let proxied = peer.is_some_and(|ip| cfg.trust_proxy.contains(&ip));
    // an answer written here and not through a page's wire: only when the watch has not given up
    // on this request and written its own 503 (v3 HIGH-03)
    let say = |r: phai_http::Response| {
        if slot.claim() {
            let _ = r.write_to(&mut &*conn, now_unix(), false);
        }
    };
    let mut first = true;
    loop {
        if !first {
            // waiting is no page at work: the watcher does not count it
            if !slot.finish() {
                return None;
            }
            // what came after the last request is the start of the next
            let left = reader.buffer().to_vec();
            reader.consume(left.len());
            reader.get_mut().put_back(left);
        }
        // the head all there, or the connection to the lobby: a thread never waits long on a
        // visitor (Fable's review F-02). Others waiting: at once.
        let wait = if crowded(shared) { Duration::ZERO } else if *count == 0 { FIRST_WAIT } else { KEPT_WAIT };
        match gather(reader.get_mut(), &cfg.limits, wait) {
            Gather::Ready => {}
            Gather::Closed => return None,
            Gather::Pending => return Some(reader.get_mut().take_rest()),
        }
        // a line ended by LF alone: allowed by RFC 9112 2.2, read differently by proxies in front,
        // and how a request is smuggled past one (Fable's review F-19); no browser sends it
        if bare_lf_in_head(&reader.get_ref().pre[reader.get_ref().at..]) {
            crate::log::refused(400, "a line ended by LF alone", peer, "");
            say(phai_http::Response::text(400, "400 บรรทัดต้องจบด้วย CRLF (lines end with CRLF)\n"));
            return None;
        }
        if *count > 0 && ticket.again().is_err() {
            // one more request than the address may send a second: as for a new connection
            crate::log::refused(429, why_text(crate::guard::TurnedAway::TooFast), peer, "");
            say(phai_http::Response::text(429, "429 ขอถี่เกินไป ช้าลงหน่อย (too many requests)\n").with("Retry-After", "1"));
            return None;
        }
        if !first {
            slot.begin(since(shared));
        }
        first = false;
        *count += 1;
        let _ = conn.set_read_timeout(Some(cfg.read_timeout));
        reader.get_mut().until = Instant::now() + cfg.head_timeout;
        let mut http = match phai_http::read_request_head(&mut reader, &cfg.limits) {
            Ok(Some(r)) => r,
            Ok(None) => return None,
            Err(e) => {
                if let Some(r) = phai_http::error_response(&e) {
                    crate::log::refused(r.status, "a broken or slow head", peer, "");
                    say(r);
                } else {
                    crate::log::refused(0, "a broken or slow head", peer, "");
                }
                return None;
            }
        };
        // "it came over HTTPS" and "for this address" are believed only from a proxy that was set
        // (blueprint 6.1, p1)
        if !proxied {
            http.headers.retain(|(n, _)| !n.eq_ignore_ascii_case("x-forwarded-proto") && !n.eq_ignore_ascii_case("x-forwarded-for"));
        }
        if proxied && !cfg.dev {
            proxy_says_too_little(&http, peer);
        }
        let visitor = client_ip(peer, &http, &cfg.trust_proxy);
        // behind the proxy every visitor came on the proxy's connections, which the door let by:
        // each is counted here, request by request, by its own address (v3 HIGH-01)
        let _visit = match visitor.filter(|_| proxied).map(|v| shared.door.admit(v)) {
            Some(Err(why)) => {
                let status = if why == crate::guard::TurnedAway::TooFast { 429 } else { 503 };
                crate::log::refused(status, why_text(why), visitor, &http.path);
                say(turned_away(status));
                return None; // the body is still unread: the connection ends
            }
            Some(Ok(t)) => Some(t),
            None => None,
        };
        // the body: 10 s, and its length at the slowest rate allowed (the limit's, when chunked).
        // A multipart form is read as it comes, its files straight to disk (`stream_form`);
        // any other body whole, within --max-body
        let pace = |n: u64| Instant::now() + cfg.body_grace + Duration::from_secs(n / cfg.min_body_rate.max(1));
        let mut form = None;
        let mut body_read = true;
        let framing = phai_http::request_framing(&http);
        // a body still to come holds this thread at the visitor's pace: one address has a quarter
        // of the threads for that, uploads together half (Fable's review F-02)
        let has_body = match framing {
            Ok(phai_http::Framing::Length(n)) => n > 0,
            Ok(phai_http::Framing::Chunked) => true,
            _ => false,
        };
        // `Expect: 100-continue`: the sender waits for this before the body (curl a second,
        // others for ever; Fable's review F-19). Said only once the request may go on.
        let continue_first = has_body && http.minor >= 1 && http.header("expect").is_some_and(|v| v.trim().eq_ignore_ascii_case("100-continue"));
        let _work = if has_body {
            match visitor.or(peer).map(|ip| shared.door.work(ip, bodies_per_ip(cfg))) {
                Some(None) => {
                    refuse_now(shared, conn, slot, "too many bodies at once from one address", visitor, &http.path);
                    return None;
                }
                w => w.flatten(),
            }
        } else {
            None
        };
        if continue_first && slot.claim() {
            let _ = (&*conn).write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        }
        if let (Some(b), Ok(f @ (phai_http::Framing::Length(_) | phai_http::Framing::Chunked))) = (http.header("content-type").and_then(crate::upload::boundary), &framing) {
            let Some(_uploading) = Uploading::take(&shared.uploads, uploads_at_once(cfg)) else {
                refuse_now(shared, conn, slot, "too many uploads at once", visitor, &http.path);
                return None;
            };
            let got = match *f {
                phai_http::Framing::Length(n) => {
                    reader.get_mut().until = pace(n.min(cfg.max_upload));
                    stream_form(shared, slot, &http, &b, &mut Framed::new(&mut reader, Some(n)), Some(n), visitor)
                }
                _ => {
                    reader.get_mut().until = pace(cfg.max_upload);
                    stream_form(shared, slot, &http, &b, &mut Framed::new(phai_http::Chunked::new(&mut reader), None), None, visitor)
                }
            };
            match got {
                Streamed::Parts(p, ended) => {
                    form = Some(p);
                    body_read = ended;
                }
                Streamed::Refused(r) => {
                    // the rest of the body is still on the way: answer, then close gently
                    let mut wire = HttpWire { w: answer_writer(conn), keep: false, head_only: http.method == "HEAD", minor: http.minor, chunked: false, started: false, slot: Some(slot), began: None, signs: shared.site.sign.on };
                    let _ = send_reply(&mut wire, r, &cfg.root);
                    drop(wire);
                    if let Ok(c) = conn.try_clone() {
                        turn_away(&shared.closer, c, 0);
                    }
                    return None;
                }
                Streamed::Gone => return None,
            }
        } else if let Err(e) = {
            let len = http.header("content-length").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(cfg.limits.body as u64).min(cfg.limits.body as u64);
            reader.get_mut().until = pace(len);
            phai_http::read_request_body(&mut reader, &mut http, &cfg.limits)
        } {
            if let Some(r) = phai_http::error_response(&e) {
                crate::log::refused(r.status, "a broken, large or slow body", visitor, &http.path);
                say(r);
            } else {
                crate::log::refused(0, "a broken, large or slow body", visitor, &http.path);
            }
            return None;
        }
        // kept only when the asker lets it, the connection has not served its most, the server
        // is not stopping, and a streamed body was read to
        // its very end (else the next request would begin inside it)
        let keep = !cfg.keep_alive.is_zero()
            && body_read
            && *count < cfg.keep_alive_requests
            && asks_to_keep(&http)
            && !shared.stop.load(Ordering::SeqCst);
        let head_only = http.method == "HEAD";
        let mut wire = HttpWire { w: answer_writer(conn), keep, head_only, minor: http.minor, chunked: false, started: false, slot: Some(slot), began: Some(Instant::now()), signs: shared.site.sign.on };
        let whole = answer(shared, http, form, &mut wire, ensure_db(shared, db), slot, visitor);
        after_panic(slot, db);
        shared.served.fetch_add(1, Ordering::Relaxed);
        // a page the watcher gave up on has had its 503: the connection is done
        if !whole || !wire.keep || wire.w.flush().is_err() || slot.given_up() {
            return None;
        }
    }
}

/// Both halves of a connection, for FastCGI's records both ways.
struct Duplex<'a> {
    r: BufReader<&'a TcpStream>,
    w: BufWriter<&'a TcpStream>,
}

impl Read for Duplex<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.r.read(b)
    }
}

impl Write for Duplex<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.w.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.w.flush()
    }
}

/// FastCGI from nginx or Apache: requests one after another on the connection while the web
/// server keeps it (`fastcgi_keep_conn on`), each answered as a CGI response.
fn fastcgi_conn<D: 'static>(shared: &Shared<D>, conn: &TcpStream, db: &mut Option<D>, slot: &Slot) {
    use crate::fastcgi::{self, Refused};
    let cfg = &shared.cfg;
    let mut d = Duplex { r: BufReader::new(conn), w: BufWriter::new(conn) };
    let mut first = true;
    loop {
        if !first {
            // waiting for the next request on a kept connection is not a page at work: the
            // watcher must not count it against the page's time limit (the audit of 2026-12-12)
            if !slot.finish() {
                return;
            }
        }
        match fastcgi::read_head(&mut d, cfg.limits.header_bytes * 4) {
            Ok(None) => return,
            Ok(Some(mut inc)) => {
                if !first {
                    slot.begin(since(shared));
                }
                first = false;
                let head_only = inc.request.method == "HEAD";
                let mut keep = inc.keep;
                // REMOTE_ADDR is the visitor as the web server saw it; when that is a proxy the
                // site trusts (another one in front of it), the visitor is in X-Forwarded-For
                let proxied = inc.remote.is_some_and(|ip| cfg.trust_proxy.contains(&ip.to_canonical()));
                if !proxied {
                    inc.request.headers.retain(|(n, _)| n != "x-forwarded-for");
                }
                let visitor = client_ip(inc.remote, &inc.request, &cfg.trust_proxy);
                // the web server's connection was let by at the door: each visitor is counted
                // here, request by request (v3 HIGH-01)
                let visit = visitor.map(|v| shared.door.admit(v));
                if let Some(Err(why)) = visit {
                    let status = if why == crate::guard::TurnedAway::TooFast { 429 } else { 503 };
                    crate::log::refused(status, why_text(why), visitor, &inc.request.path);
                    let mut r = text_reply(status, if status == 429 { "ขอถี่เกินไป ช้าลงหน่อย (too many requests)" } else { "ไม่ว่าง ลองใหม่อีกครู่ (busy, try again shortly)" });
                    r.fields.push(("Retry-After".into(), if status == 429 { "1" } else { "2" }.into()));
                    // its body read off (never into a form, never a file), up to --max-body: past
                    // that the connection ends
                    let mut stdin = fastcgi::Stdin::new(&mut d, inc.id);
                    let drained = io::copy(&mut (&mut stdin).take(cfg.limits.body as u64 + 1), &mut io::sink()).is_ok() && stdin.done();
                    let sent = send_reply(&mut fastcgi::FcgiWire::new(&mut d.w, inc.id, head_only).signing(shared.site.sign.on), r, &cfg.root).is_ok();
                    if d.w.flush().is_err() || !sent || !drained || !keep {
                        return;
                    }
                    shared.served.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                // the body, in STDIN records: a multipart form read as it comes, its files
                // straight to disk (`stream_form`); any other body whole, within --max-body
                let mut form = None;
                if let Some(b) = inc.request.header("content-type").and_then(crate::upload::boundary) {
                    let declared = inc.request.header("content-length").and_then(|v| v.trim().parse::<u64>().ok());
                    let got = {
                        let mut body = Framed::new(fastcgi::Stdin::new(&mut d, inc.id), None);
                        stream_form(shared, slot, &inc.request, &b, &mut body, declared, visitor)
                    };
                    match got {
                        Streamed::Parts(p, ended) => {
                            form = Some(p);
                            keep &= ended;
                        }
                        Streamed::Refused(r) => {
                            let _ = send_reply(&mut fastcgi::FcgiWire::new(&mut d.w, inc.id, head_only).signing(shared.site.sign.on), r, &cfg.root);
                            let _ = d.w.flush();
                            return;
                        }
                        Streamed::Gone => return,
                    }
                } else {
                    let mut body = Vec::new();
                    match fastcgi::Stdin::new(&mut d, inc.id).take(cfg.limits.body as u64 + 1).read_to_end(&mut body) {
                        Err(_) => return,
                        Ok(n) if n > cfg.limits.body => {
                            // the rest of the body is still on the way: answer, then end the connection
                            let _ = send_reply(&mut fastcgi::FcgiWire::new(&mut d.w, inc.id, false).signing(shared.site.sign.on), text_reply(413, "ส่งมาใหญ่เกินไป (too large)"), &cfg.root);
                            let _ = d.w.flush();
                            return;
                        }
                        Ok(_) => inc.request.body = body,
                    }
                }
                let whole = {
                    let mut wire = fastcgi::FcgiWire::new(&mut d.w, inc.id, head_only).signing(shared.site.sign.on).timed(Instant::now());
                    answer(shared, inc.request, form, &mut wire, ensure_db(shared, db), slot, visitor)
                };
                after_panic(slot, db);
                if d.w.flush().is_err() || !whole || !keep {
                    return;
                }
                shared.served.fetch_add(1, Ordering::Relaxed);
            }
            Err(Refused::Gone(_)) => return,
            Err(Refused::TooLarge(id, _)) => {
                // the rest of the body is still on the way: answer, then end the connection
                let mut wire = fastcgi::FcgiWire::new(&mut d.w, id, false).signing(shared.site.sign.on);
                let _ = send_reply(&mut wire, text_reply(413, "ส่งมาใหญ่เกินไป (too large)"), &cfg.root);
                let _ = d.w.flush();
                return;
            }
            Err(Refused::Role(id, status)) => {
                let _ = fastcgi::end_request(&mut d.w, id, 0, status);
                return;
            }
        }
    }
}

fn text_reply(status: u16, th: &str) -> Reply {
    let mut r = Reply::text(format!("{status} {th}\n"));
    r.status = status;
    r
}

/// What [`stream_form`] came to.
enum Streamed {
    /// The form, and whether its body was read to its very end (else the connection must end).
    Parts(crate::upload::Form, bool),
    /// Refused before or while it was read: this answer, then the connection ends.
    Refused(Reply),
    /// The sender went away, or a time limit passed: no answer.
    Gone,
}

/// A body that says when it ended: `Ok(0)` only where its framing ends it. With `left` (its
/// `Content-Length`) the connection ending before is an error, where `take` would give a short
/// body as whole; chunks and FCGI_STDIN say so themselves. With `pace` (when it began, the grace,
/// the slowest rate allowed) it must keep coming: by `grace + got / rate` after it began it must
/// have sent `got` bytes, else it is ended (TimedOut). This, not the page's time limit, holds a
/// slow sender, so a large upload that keeps pace may take longer than a page may.
struct Framed<R> {
    r: R,
    left: Option<u64>,
    ended: bool,
    pace: Option<(Instant, Duration, u64)>,
    got: u64,
}

impl<R> Framed<R> {
    fn new(r: R, left: Option<u64>) -> Framed<R> {
        Framed { r, left, ended: false, pace: None, got: 0 }
    }
}

impl<R: Read> Read for Framed<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let want = match self.left {
            Some(0) => {
                self.ended = true;
                return Ok(0);
            }
            Some(l) => buf.len().min(l.min(usize::MAX as u64) as usize),
            None => buf.len(),
        };
        if let Some((from, grace, rate)) = self.pace {
            if Instant::now() > from + grace + Duration::from_secs_f64(self.got as f64 / rate.max(1) as f64) {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "the body came too slowly"));
            }
        }
        let n = self.r.read(&mut buf[..want])?;
        self.got += n as u64;
        match &mut self.left {
            Some(_) if n == 0 => Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the connection ended inside the body")),
            Some(l) => {
                *l -= n as u64;
                Ok(n)
            }
            None => {
                self.ended |= n == 0;
                Ok(n)
            }
        }
    }
}

/// Whether a multipart form's files may stay, from its head alone, as [`answer`] will check it:
/// no page takes the request (404, 308, 400): none is written; a route open to others, or a
/// request that changes nothing: all; else by the visitor's CSRF token ([`crate::upload::Gate`]).
/// `Err`: the head is refused already (another site, another origin).
fn upload_gate<D: 'static>(shared: &Shared<D>, http: &phai_http::Request) -> std::result::Result<crate::upload::Gate, (crate::secure::Refusal, &'static str)> {
    use crate::upload::Gate;
    let found = route::decode_path(&http.path)
        .filter(|p| String::from_utf8_lossy(&phai_http::url::percent_decode(http.path.as_bytes())) == p.as_str())
        .and_then(|p| shared.router.find(&p));
    let Some((i, _)) = found else { return Ok(Gate::Shut) };
    let r = &shared.site.routes[i];
    match http.method.as_str() {
        "POST" | "PUT" | "PATCH" | "DELETE" if !r.open => {}
        "POST" | "PUT" | "PATCH" | "DELETE" => return Ok(Gate::Open),
        // a request that changes nothing has no files to keep: anyone's GET with a multipart body
        // wrote them to disk (Fable's review F-12); its fields are still read
        "GET" | "HEAD" | "OPTIONS" => return Ok(Gate::Shut),
        _ => return Ok(Gate::Shut), // 501
    }
    match crate::secure::check_origin(http) {
        Ok(token) => Ok(Gate::new(Some(&token), http.header("x-csrf-token"))),
        Err(crate::secure::Refusal::NoToken) => Ok(Gate::Shut),
        Err(why) => Err((why, r.file)),
    }
}

/// A multipart form read off the connection as it comes ([`crate::upload::parse_stream`]): the
/// thread holds a piece of it at a time, whatever the files' size. The head is checked first, so a
/// request from another site is refused before a byte of its body is read, and a file is written
/// only where it may stay (`upload_gate`). `declared`: the length the head gave, refused at once
/// past `max_upload`.
fn stream_form<D: 'static, R: Read>(shared: &Shared<D>, slot: &Slot, http: &phai_http::Request, boundary: &str, body: &mut Framed<R>, declared: Option<u64>, ip: Option<std::net::IpAddr>) -> Streamed {
    let cfg = &shared.cfg;
    let too_large = || {
        crate::log::refused(413, "an upload too large", ip, &http.path);
        Streamed::Refused(text_reply(413, "ส่งมาใหญ่เกินไป (too large)"))
    };
    if cfg.max_upload == 0 || declared.is_some_and(|n| n > cfg.max_upload) {
        return too_large();
    }
    let gate = match upload_gate(shared, http) {
        Ok(g) => g,
        Err((why, file)) => {
            crate::log::refused(403, why.en(), ip, &format!("{} ({file})", http.path));
            return Streamed::Refused(refusal(why, Vec::new()));
        }
    };
    let caps = crate::upload::Caps { total: cfg.max_upload, field: cfg.limits.body, fields: cfg.limits.body };
    // reading the body is no page at work: the watch leaves it to its own pace (`Framed`), and
    // the page's clock starts when the page does
    if !slot.finish() {
        return Streamed::Gone;
    }
    body.pace = Some((Instant::now(), cfg.body_grace, cfg.min_body_rate));
    let got = crate::upload::parse_stream(body, boundary, &crate::upload::folder(), gate, &caps);
    slot.begin(since(shared));
    match got {
        Ok(form) => Streamed::Parts(form, true),
        Err(crate::upload::StreamError::TooLarge) => too_large(),
        // not a form: an empty one, as a form read whole gives (the connection ends unless the
        // body was read to its end)
        Err(crate::upload::StreamError::Malformed) => Streamed::Parts((Vec::new(), Vec::new()), body.ended),
        Err(crate::upload::StreamError::Io(e)) => {
            crate::log::refused(0, &format!("an upload cut short ({e})"), ip, &http.path);
            Streamed::Gone
        }
        // what was written is deleted already (each file an Upload): the visitor hears why
        Err(crate::upload::StreamError::Disk(e)) => {
            eprintln!("phs: {}: an upload could not be written to {}: {e}", http.path, crate::upload::folder().display());
            Streamed::Refused(text_reply(500, "เก็บไฟล์ที่ส่งมาไม่ได้ (the upload could not be stored)"))
        }
    }
}

/// Answers one request on any wire; `form`: its multipart form, read already. `false` when the
/// answer was cut short (the connection must end, so the other side does not take a half page for
/// a whole one).
fn answer<D: 'static>(shared: &Shared<D>, http: phai_http::Request, form: Option<crate::upload::Form>, wire: &mut dyn Wire, db: Option<&D>, slot: &Slot, ip: Option<std::net::IpAddr>) -> bool {
    let cfg = &shared.cfg;
    let plain = |wire: &mut dyn Wire, status: u16, th: &str| send_reply(wire, text_reply(status, th), &cfg.root).is_ok();
    if !matches!(http.method.as_str(), "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS") {
        return plain(wire, 501, "ไม่รู้จักคำสั่งนี้ (method not implemented)");
    }
    if cfg.dev && http.path == "/__phs/id" {
        return send_reply(wire, Reply::text(shared.build_id.clone()).with("Cache-Control", "no-store"), &cfg.root).is_ok();
    }
    // the signature's look (crate::sign): every site serves it, a year in the cache
    if http.path == crate::sign::CSS_PATH && matches!(http.method.as_str(), "GET" | "HEAD") {
        let r = Reply {
            status: 200,
            fields: vec![("Content-Type".into(), "text/css; charset=utf-8".into()), ("Cache-Control".into(), "public, max-age=31536000, immutable".into())],
            body: Body::Bytes(crate::sign::CSS.as_bytes().to_vec()),
        };
        return send_reply(wire, r, &cfg.root).is_ok();
    }
    if cfg.dev && http.path == "/__phs/dev.js" {
        return send_reply(wire, Reply::text(DEV_JS).with("Content-Type", "text/javascript; charset=utf-8").with("Cache-Control", "no-store"), &cfg.root).is_ok();
    }
    let Some(path) = route::decode_path(&http.path) else {
        return plain(wire, 400, "ที่อยู่นี้ใช้ไม่ได้ (bad path)");
    };
    // one URL for each page: `/shop/` and `//shop` go to `/shop`
    let as_sent = String::from_utf8_lossy(&phai_http::url::percent_decode(http.path.as_bytes())).into_owned();
    if as_sent != path {
        let mut to = route::encode_path(&path);
        if !http.query.is_empty() {
            to.push('?');
            to.push_str(&http.query);
        }
        return send_reply(wire, Reply::status(308).with("Location", &to), &cfg.root).is_ok();
    }
    if matches!(http.method.as_str(), "GET" | "HEAD") {
        if let Some((f, file)) = crate::files::public_file(&cfg.root.join("public"), &path) {
            let mut fields = vec![
                ("Content-Type".to_string(), crate::files::content_type(&file).to_string()),
                ("X-Content-Type-Options".to_string(), "nosniff".to_string()),
            ];
            // asked again only when changed: an ETag, and a 304 with no body for one the browser
            // has; a year without asking for an address with ?v= (docs/phs.md 1)
            let tag = f.metadata().map(|m| crate::files::etag(&m)).ok();
            fields.push(("Cache-Control".to_string(), if cfg.dev { "no-cache" } else { crate::files::cache_control(&http.query) }.to_string()));
            if let Some(tag) = tag {
                fields.push(("ETag".to_string(), tag.clone()));
                if http.header("if-none-match").is_some_and(|h| crate::files::none_match(h, &tag)) {
                    return wire.head(304, &fields, None).and_then(|_| wire.end()).is_ok();
                }
            }
            return send_file(wire, 200, &fields, f).is_ok();
        }
    }
    let Some((i, params)) = shared.router.find(&path) else {
        crate::log::refused(404, "no such page", ip, &path);
        return send_reply(wire, not_found_page(), &cfg.root).is_ok();
    };
    let file = shared.site.routes[i].file;
    *slot.page.lock().unwrap() = file;
    let Some(db) = db else {
        return plain(wire, 503, "ฐานข้อมูลยังเปิดไม่ได้ (the database cannot be opened)");
    };
    let changes = matches!(http.method.as_str(), "POST" | "PUT" | "PATCH" | "DELETE");
    let guarded = changes && !shared.site.routes[i].open;
    // the head first: a request from another site is refused before its body becomes a form,
    // so it never writes a file (docs/blueprint.md 6.1, p1)
    let mut gate = None;
    if guarded {
        match crate::secure::check_origin(&http) {
            Ok(token) => gate = Some(token),
            Err(why) if why != crate::secure::Refusal::NoToken => {
                crate::log::refused(403, why.en(), ip, &format!("{path} ({file})"));
                return send_reply(wire, refusal(why, Vec::new()), &cfg.root).is_ok();
            }
            // no cookie yet: no token can open the gate (a fresh random one stands in), and the
            // check below refuses with a cookie to use next time
            Err(_) => gate = Some(crate::secure::token()),
        }
    }
    let mut req = match form {
        Some((fields, files)) => Request::new_with_parts(http, path, cfg.dev, fields, files),
        None => Request::new_gated(http, path, cfg.dev, gate.as_deref()),
    };
    req.params = params;
    req.sessions = Some(shared.sessions.clone());
    req.ip = ip;
    req.backoff = Some(shared.backoff.clone());
    if guarded {
        if let Err(why) = crate::secure::check_csrf(&req.http, &req.form) {
            crate::log::refused(403, why.en(), ip, &format!("{} ({file})", req.path()));
            return send_reply(wire, refusal(why, req.set.borrow().clone()), &cfg.root).is_ok();
        }
    }
    crate::lang::remember(&req);
    // the page's own memory is counted from here (`--max-memory`): what came before it (the
    // request, its body) is bounded by the other limits
    phai_alloc::arm(cfg.max_memory, cfg.max_memory.saturating_add(cfg.max_memory / 2), &slot.mem);
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut ans = Answer::for_request(&mut *wire, cfg.dev, &cfg.root, &req);
        (shared.site.call)(i, &mut req, db, &mut ans)
    }));
    phai_alloc::disarm();
    let past_budget = slot.mem.state() != phai_alloc::WITHIN;
    let failure = match result {
        Ok(Ok(())) => return true,
        Ok(Err(e)) => {
            if e.is::<NotFound>() {
                if !wire.started() {
                    return send_reply(wire, not_found_page(), &cfg.root).is_ok();
                }
                return false;
            }
            if e.downcast_ref::<io::Error>().is_some() && wire.started() {
                return false; // the other side went away while the page was sent
            }
            format!("{e}")
        }
        Err(p) => {
            slot.panicked.store(true, Ordering::SeqCst);
            let msg = p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_default();
            format!("panic: {msg}")
        }
    };
    let failure = if past_budget { format!("ใช้หน่วยความจำเกินงบ {} MB (past its memory budget): {failure}", cfg.max_memory >> 20) } else { failure };
    eprintln!("phs: {file} {}: {failure}", req.path());
    if wire.started() {
        // the head went out: the connection ends with the page cut short, which the browser
        // (or the web server in front) shows as an error, never as a whole page
        return false;
    }
    let body = if cfg.dev {
        format!("<!DOCTYPE html><meta charset=\"utf-8\"><title>500</title><h1>500 หน้านี้ผิดพลาด</h1><p>{}</p><pre>{}</pre>", crate::esc::text(file), crate::esc::text(&failure))
    } else {
        "<!DOCTYPE html><meta charset=\"utf-8\"><title>500</title><h1>500 ขออภัย หน้านี้ผิดพลาด</h1><p>Sorry, this page failed.</p>".to_string()
    };
    let mut r = Reply::html(body);
    r.status = 500;
    send_reply(wire, r, &cfg.root).is_ok()
}

fn not_found_page() -> Reply {
    let mut r = Reply::html("<!DOCTYPE html><html lang=\"th\"><meta charset=\"utf-8\"><title>404</title><h1>404 ไม่พบหน้านี้</h1><p>Not found.</p></html>");
    r.status = 404;
    r
}

#[cfg(test)]
mod reply_tests {
    use super::*;
    use crate::out::MemoryWire;

    fn sent(r: Reply, root: &std::path::Path) -> MemoryWire {
        let mut w = MemoryWire::default();
        send_reply(&mut w, r, root).unwrap();
        w
    }

    #[test]
    fn a_file_reply_stays_inside_the_site() {
        // the audit of 2026-12-12: Reply::file opened whatever path it was given
        let dir = std::env::temp_dir().join(format!("phs-reply-file-{}", std::process::id()));
        let site = dir.join("site");
        std::fs::create_dir_all(site.join("files")).unwrap();
        std::fs::create_dir_all(site.join(".sessions")).unwrap();
        std::fs::write(site.join("files/a.txt"), "a").unwrap();
        std::fs::write(site.join(".sessions/s"), "secret").unwrap();
        std::fs::write(dir.join("outside.txt"), "outside").unwrap();
        let ok = sent(Reply::file("files/a.txt"), &site);
        assert_eq!((ok.status, ok.body.as_slice()), (200, &b"a"[..]));
        for bad in ["../outside.txt", "files/../../outside.txt", ".sessions/s", "files/./a.txt"] {
            let w = sent(Reply::file(bad), &site);
            assert_eq!(w.status, 404, "{bad}");
        }
        let abs = dir.join("outside.txt");
        assert_eq!(sent(Reply::file(&abs), &site).status, 404, "an absolute path");
        assert_eq!(sent(Reply::file_anywhere(&abs), &site).body, b"outside", "only when said on purpose");
        // the site's own code, build and database are beneath it too, and never sent (the audit
        // of 2026-12-12, v2 HIGH-03)
        for d in ["data", "src", "Pages"] {
            std::fs::create_dir_all(site.join(d)).unwrap();
        }
        for f in ["data/shop.phdb", "data/invoice.pdf", "src/site.rs", "Cargo.toml", "files/shop.phdb-wal", "files/x.sqlite3", "files/a.phs", "Pages/x.txt", "files/tls.key"] {
            std::fs::write(site.join(f), "secret").unwrap();
        }
        for internal in ["data/shop.phdb", "data/invoice.pdf", "src/site.rs", "Cargo.toml", "CARGO.TOML", "files/shop.phdb-wal", "files/x.sqlite3", "files/a.phs", "Pages/x.txt", "files\\..\\Cargo.toml", "files/tls.key", "CARGO~1.TOM"] {
            assert_eq!(sent(Reply::file(internal), &site).status, 404, "{internal}");
        }
        // beneath the data folder: what was uploaded, never the database
        let data = |name: &str| {
            let mut w = MemoryWire::default();
            send_beneath(&mut w, 200, &[], &site.join("data"), std::path::Path::new(name), false).unwrap();
            w
        };
        assert_eq!(data("shop.phdb").status, 404);
        assert_eq!(data("invoice.pdf").body, b"secret");
        assert_eq!(sent(Reply::file("files/a.txt"), &site).status, 200, "the rest as before");
        let _ = std::fs::remove_dir_all(dir);
    }

    fn req(headers: &[(&str, &str)]) -> phai_http::Request {
        phai_http::Request {
            method: "GET".into(),
            target: "/".into(),
            path: "/".into(),
            query: String::new(),
            minor: 1,
            headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            body: Vec::new(),
        }
    }

    #[test]
    fn the_visitor_behind_a_proxy() {
        // the audit of 2026-12-12 (v3 HIGH-01)
        let ip = |s: &str| s.parse::<std::net::IpAddr>().unwrap();
        let proxy = ip("127.0.0.1");
        let trust = vec![proxy, ip("10.0.0.2")];
        let xff = |v: &[&str]| req(&v.iter().map(|v| ("x-forwarded-for", *v)).collect::<Vec<_>>());
        // not a proxy: the address connected, whatever it says
        assert_eq!(client_ip(Some(ip("203.0.113.5")), &xff(&["1.2.3.4"]), &trust), Some(ip("203.0.113.5")));
        assert_eq!(client_ip(Some(ip("::ffff:203.0.113.5")), &req(&[]), &trust), Some(ip("203.0.113.5")));
        // a proxy without the field: not known, never the proxy itself for everyone
        assert_eq!(client_ip(Some(proxy), &req(&[]), &trust), None);
        // from the right, past the trusted ones; what the visitor wrote on the left is not read
        assert_eq!(client_ip(Some(proxy), &xff(&["1.2.3.4, 203.0.113.9, 10.0.0.2"]), &trust), Some(ip("203.0.113.9")));
        // a visitor's own field on a line before the proxy's: the proxy's line, the last, counts
        assert_eq!(client_ip(Some(proxy), &xff(&["1.2.3.4", "203.0.113.9"]), &trust), Some(ip("203.0.113.9")));
        // with a port, IPv6, IPv4 through IPv6
        assert_eq!(client_ip(Some(proxy), &xff(&["203.0.113.9:4711"]), &trust), Some(ip("203.0.113.9")));
        assert_eq!(client_ip(Some(proxy), &xff(&["[2001:db8::1]:80"]), &trust), Some(ip("2001:db8::1")));
        assert_eq!(client_ip(Some(proxy), &xff(&["::ffff:203.0.113.9"]), &trust), Some(ip("203.0.113.9")));
        // not an address: what is left of it cannot be believed
        assert_eq!(client_ip(Some(proxy), &xff(&["1.2.3.4, unknown, 10.0.0.2"]), &trust), None);
        // only trusted ones, or thousands of hops: not known
        assert_eq!(client_ip(Some(proxy), &xff(&["10.0.0.2, 127.0.0.1"]), &trust), None);
        let long = vec!["10.0.0.2"; 5000].join(",") + ",1.2.3.4";
        assert_eq!(client_ip(Some(proxy), &xff(&[&format!("9.9.9.9,{long}")]), &trust), Some(ip("1.2.3.4")));
        assert_eq!(client_ip(Some(proxy), &xff(&[&format!("9.9.9.9,{}", vec!["10.0.0.2"; 5000].join(","))]), &trust), None);
        // X-Real-IP is never read: a proxy that does not set it passes the visitor's own
        assert_eq!(client_ip(Some(proxy), &req(&[("x-real-ip", "1.2.3.4")]), &trust), None);
        // no proxy trusted: the field means nothing
        assert_eq!(client_ip(Some(proxy), &xff(&["1.2.3.4"]), &[]), Some(proxy));
    }

    /// A connection's two ends on loopback.
    fn pair() -> (TcpStream, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let a = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (b, _) = l.accept().unwrap();
        (a, b)
    }

    #[test]
    fn the_watch_and_the_thread_never_both_write() {
        // the audit of 2026-12-12 (v3 HIGH-03): the watch saw "nothing sent" and wrote its 503
        // while the thread began its 200 on the same connection
        let (server, client) = pair();
        client.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let slot = Slot::new();
        // the watch first: the page's answer then writes not a byte
        slot.begin(5);
        let w = slot.work.load(Ordering::SeqCst);
        assert!(slot.work.compare_exchange(w, (w & !3) | GIVEN_UP, Ordering::SeqCst, Ordering::SeqCst).is_ok());
        let mut wire = HttpWire { w: BufWriter::new(&server), keep: true, head_only: false, minor: 1, chunked: false, started: false, slot: Some(&slot), began: None, signs: true };
        assert!(wire.head(200, &[], Some(2)).is_err());
        assert!(!wire.started() && !wire.keep);
        let _ = wire.end();
        drop(wire);
        let mut buf = [0u8; 64];
        assert!((&client).read(&mut buf).is_err(), "nothing was written");
        assert!(!slot.finish(), "the thread learns it was given up on");
        // the thread first: the watch's claim on what it saw fails, so no 503 goes out
        let slot = Slot::new();
        slot.begin(5);
        let seen = slot.work.load(Ordering::SeqCst);
        let mut wire = HttpWire { w: BufWriter::new(&server), keep: true, head_only: false, minor: 1, chunked: false, started: false, slot: Some(&slot), began: None, signs: true };
        wire.head(200, &[], Some(2)).unwrap();
        assert!(slot.work.compare_exchange(seen, (seen & !3) | GIVEN_UP, Ordering::SeqCst, Ordering::SeqCst).is_err());
        // a request over and the next begun: what the watch saw of the one before is no claim
        assert!(slot.finish());
        slot.begin(9);
        assert!(slot.work.compare_exchange(seen, (seen & !3) | GIVEN_UP, Ordering::SeqCst, Ordering::SeqCst).is_err());
        assert!(slot.claim() && !slot.given_up());
    }

    /// PHP's `set_time_limit`: the page's clock starts again with its own limit (0 = none); the
    /// next request has the server's again; a page given up on stays given up.
    #[test]
    fn a_page_sets_its_own_time_limit() {
        assert!(!set_time_limit(5), "no worker on this thread");
        let slot = Arc::new(Slot::new());
        let epoch = Instant::now() - Duration::from_secs(100);
        CLOCK.with(|c| *c.borrow_mut() = Some((slot.clone(), epoch)));
        slot.begin(1000);
        let now = epoch.elapsed().as_millis() as u64;
        assert!(past(slot.work.load(Ordering::SeqCst), slot.limit_ms.load(Ordering::SeqCst), now, 30_000), "100 s on a 30 s limit");
        assert!(set_time_limit(300));
        let w = slot.work.load(Ordering::SeqCst);
        assert_eq!(w & 3, WORKING);
        assert!(!past(w, slot.limit_ms.load(Ordering::SeqCst), now + 299_000, 30_000), "300 s from now");
        assert!(past(w, slot.limit_ms.load(Ordering::SeqCst), now + 301_000, 30_000));
        assert!(set_time_limit(0));
        assert!(!past(slot.work.load(Ordering::SeqCst), slot.limit_ms.load(Ordering::SeqCst), u64::MAX >> 3, 30_000), "no limit");
        slot.begin(5);
        assert_eq!(slot.limit_ms.load(Ordering::SeqCst), 0, "the next request has the server's limit");
        let w = slot.work.load(Ordering::SeqCst);
        slot.work.store((w & !3) | GIVEN_UP, Ordering::SeqCst);
        assert!(!set_time_limit(60), "given up on: not started again");
        assert_eq!(slot.work.load(Ordering::SeqCst) & 3, GIVEN_UP);
        CLOCK.with(|c| *c.borrow_mut() = None);
    }

    #[test]
    fn html_replies_carry_a_page_s_fields() {
        let w = sent(Reply::html("<p>x</p>"), std::path::Path::new("."));
        let field = |n: &str| w.fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v.clone());
        assert_eq!(field("X-Frame-Options").as_deref(), Some("SAMEORIGIN"));
        assert!(field("Content-Security-Policy").is_some_and(|v| v.contains("script-src 'self' 'wasm-unsafe-eval';")));
        assert!(field("Referrer-Policy").is_some());
        let w = sent(Reply::text("x"), std::path::Path::new("."));
        assert!(!w.fields.iter().any(|(k, _)| k == "Content-Security-Policy"), "not on plain text");
    }

    #[test]
    fn a_page_from_php_answers_with_its_own_fields_alone() {
        // PHP sends no Content-Security-Policy: Phai ERP's inline `window.PHAI_LANG` must run
        let o = crate::php::sapi::Outgoing { status: 200, fields: vec![("Content-Type".into(), "text/html; charset=UTF-8".into()), ("X-Mine".into(), "1".into())], body: b"<script>x=1</script>".to_vec() };
        let w = sent(Reply::from(o), std::path::Path::new("."));
        let names: Vec<&str> = w.fields.iter().map(|(k, _)| k.as_str()).collect();
        assert!(!names.iter().any(|k| k.eq_ignore_ascii_case("Content-Security-Policy") || k.eq_ignore_ascii_case("Permissions-Policy")), "{names:?}");
        assert!(!names.iter().any(|k| k.contains('\0')), "the mark is never sent: {names:?}");
        assert!(names.contains(&"X-Mine"));
        // a site that sets its own policy keeps it
        let o = crate::php::sapi::Outgoing { status: 200, fields: vec![("Content-Type".into(), "text/html".into()), ("Content-Security-Policy".into(), "default-src 'none'".into())], body: Vec::new() };
        let w = sent(Reply::from(o), std::path::Path::new("."));
        assert_eq!(w.fields.iter().filter(|(k, _)| k == "Content-Security-Policy").map(|(_, v)| v.as_str()).collect::<Vec<_>>(), ["default-src 'none'"]);
    }
}
