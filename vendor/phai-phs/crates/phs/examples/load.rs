//! When does PHS's own HTTP server get busy? K connections open at once against a trivial page.
//! `cargo run -p phs --example load -- [seconds per level, default 2] [--levels 10,200,10000]
//! [--close] [--door] [--threads N]`
//!
//! The server runs in this process on 127.0.0.1 (port chosen by the system), with
//! `Config::default()` (threads = 2 per core, queue 64 per thread). All load comes from one
//! address, so the door's per-address limits (32 connections at once, 100/s after a burst of 200)
//! would turn nearly all of it away: by default they are off here (`max_per_ip = 0`,
//! `rate_per_ip = 0`) to measure the server itself; `--door` keeps them as shipped.
//!
//! The load: at most 250 client threads (a thread per connection up to 250), each holding K/250
//! connections. First every thread connects its share and asks once on each (not counted), and the
//! clock starts only when all have (or after 30 s): connecting is not counted. A round: each thread connects again what the server
//! closed, then sends one `GET /` on each of its connections, then reads the answers in turn (a
//! read waits at most 5 s). Rounds repeat for the given seconds. Keep-alive by default; `--close`
//! sends `Connection: close` (a new connection each request). Latency: from the request written
//! to its answer read whole; a round's connects come before its writes, so they are not in it
//! (until 2026-12-15 a request was written right after its own connect, and the time to connect
//! the rest of the thread's share was counted in it).
//!
//! Counted: connections made and the most open at once, answers by status (200, 429, 503, other),
//! connects refused or failed (the first error's text kept), resets, timeouts. At the end a fresh
//! `GET /` must still answer 200 ("stayed up").
//!
//! Every run appends one row per level to `docs/load-history.csv` (date UTC, commit, machine,
//! numbers, build), never overwriting; `--history PATH` / `PHAI_LOAD_HISTORY` for another file,
//! `--no-history` for none.

use phs::{Answer, Config, Request, Result, Route, Site};
use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

static ROUTES: &[Route] = &[Route { segs: &[], file: "pages/index.phs", open: false }];

fn call(_i: usize, _req: &mut Request, _db: &(), ans: &mut Answer) -> Result<()> {
    ans.page(200, |out| out.text("<p>ไผ่ ok</p>"))
}

fn site() -> Site<()> {
    Site { name: "load", routes: ROUTES, call, open_db: || Ok(()), sign: phs::sign::Seal::CODE }
}

#[derive(Default)]
struct Tally {
    connected: u64,
    s200: u64,
    s429: u64,
    s503: u64,
    other_status: u64,
    refused: u64,
    connect_failed: u64,
    reset: u64,
    timeouts: u64,
    other_err: u64,
    first_err: Option<String>,
    lat_us: Vec<u64>,
}

impl Tally {
    fn add(&mut self, o: Tally) {
        self.connected += o.connected;
        self.s200 += o.s200;
        self.s429 += o.s429;
        self.s503 += o.s503;
        self.other_status += o.other_status;
        self.refused += o.refused;
        self.connect_failed += o.connect_failed;
        self.reset += o.reset;
        self.timeouts += o.timeouts;
        self.other_err += o.other_err;
        if self.first_err.is_none() {
            self.first_err = o.first_err;
        }
        self.lat_us.extend(o.lat_us);
    }
    fn err(&mut self, e: &std::io::Error, at: &str) {
        match e.kind() {
            ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof => self.reset += 1,
            ErrorKind::WouldBlock | ErrorKind::TimedOut => self.timeouts += 1,
            _ => self.other_err += 1,
        }
        if self.first_err.is_none() {
            self.first_err = Some(format!("{at}: {e} ({:?}, os {:?})", e.kind(), e.raw_os_error()));
        }
    }
}

static OPEN: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

struct Conn(TcpStream);
impl Conn {
    fn new(s: TcpStream) -> Conn {
        let n = OPEN.fetch_add(1, Ordering::Relaxed) + 1;
        PEAK.fetch_max(n, Ordering::Relaxed);
        Conn(s)
    }
}
impl Drop for Conn {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Reads one answer: its status and whether the server closes after it.
fn read_answer(s: &mut TcpStream, buf: &mut Vec<u8>) -> std::io::Result<(u16, bool)> {
    buf.clear();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        let n = s.read(&mut chunk)?;
        if n == 0 {
            return Err(std::io::Error::new(ErrorKind::UnexpectedEof, "closed before the answer's head"));
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
    let status: u16 = head.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let len: usize = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
    let close = head.lines().any(|l| l.starts_with("connection:") && l.contains("close"));
    let mut have = buf.len() - head_end;
    while have < len {
        let n = s.read(&mut chunk)?;
        if n == 0 {
            return Err(std::io::Error::new(ErrorKind::UnexpectedEof, "closed inside the body"));
        }
        have += n;
    }
    Ok((status, close))
}

/// Client threads that have connected their share.
static READY: AtomicUsize = AtomicUsize::new(0);

fn client(addr: std::net::SocketAddr, conns: usize, close: bool, go: Arc<AtomicBool>, stop: Arc<AtomicBool>) -> Tally {
    let mut t = Tally::default();
    let mut cs: Vec<Option<Conn>> = (0..conns).map(|_| None).collect();
    let mut sent: Vec<Option<Instant>> = vec![None; conns];
    let req: &[u8] = if close { b"GET / HTTP/1.1\r\nHost: load\r\nConnection: close\r\n\r\n" } else { b"GET / HTTP/1.1\r\nHost: load\r\n\r\n" };
    let mut buf = Vec::with_capacity(8192);
    let mut first = true;
    while !stop.load(Ordering::Relaxed) {
        for c in cs.iter_mut() {
            if c.is_none() {
                match TcpStream::connect_timeout(&addr, Duration::from_secs(5)) {
                    Ok(s) => {
                        let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
                        let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
                        let _ = s.set_nodelay(true);
                        t.connected += 1;
                        *c = Some(Conn::new(s));
                    }
                    Err(e) => {
                        if e.kind() == ErrorKind::ConnectionRefused {
                            t.refused += 1;
                        } else {
                            t.connect_failed += 1;
                        }
                        if t.first_err.is_none() {
                            t.first_err = Some(format!("connect: {e} ({:?}, os {:?})", e.kind(), e.raw_os_error()));
                        }
                    }
                }
            }
        }
        if first {
            // before the clock starts: every connection made and asked once (a visitor already
            // there, kept), its answer not counted
            first = false;
            for c in cs.iter_mut() {
                let Some(s) = c.as_mut() else { continue };
                if s.0.write_all(req).and_then(|_| read_answer(&mut s.0, &mut buf)).map_or(true, |(_, closes)| closes || close) {
                    *c = None;
                }
            }
            READY.fetch_add(1, Ordering::SeqCst);
            while !go.load(Ordering::Relaxed) && !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(1));
            }
            if stop.load(Ordering::Relaxed) {
                break;
            }
        }
        for (i, c) in cs.iter_mut().enumerate() {
            let Some(s) = c.as_mut() else { continue };
            match s.0.write_all(req) {
                Ok(()) => sent[i] = Some(Instant::now()),
                Err(e) => {
                    t.err(&e, "write");
                    *c = None;
                }
            }
        }
        for (i, c) in cs.iter_mut().enumerate() {
            let Some(at) = sent[i].take() else { continue };
            let Some(s) = c.as_mut() else { continue };
            match read_answer(&mut s.0, &mut buf) {
                Ok((status, closes)) => {
                    t.lat_us.push(at.elapsed().as_micros() as u64);
                    match status {
                        200 => t.s200 += 1,
                        429 => t.s429 += 1,
                        503 => t.s503 += 1,
                        _ => t.other_status += 1,
                    }
                    if closes || close {
                        *c = None;
                    }
                }
                Err(e) => {
                    t.err(&e, "read");
                    *c = None;
                }
            }
        }
    }
    t
}

fn pct(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

fn ms(us: u64) -> String {
    format!("{:.1}", us as f64 / 1000.0)
}

fn now_utc() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // Howard Hinnant's civil_from_days.
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rem / 3600, rem % 3600 / 60)
}

fn commit() -> String {
    std::process::Command::new("git")
        .args(["-C", env!("CARGO_MANIFEST_DIR"), "rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "?".into())
}

fn machine() -> String {
    let host = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "?".into());
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
    format!("{} {host} {cpus} threads", std::env::consts::OS)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let val = |name: &str| args.iter().position(|a| a == name).map(|i| args[i + 1].clone());
    let close = args.iter().any(|a| a == "--close");
    let door = args.iter().any(|a| a == "--door");
    let secs: f64 = args.first().and_then(|a| a.parse().ok()).unwrap_or(2.0);
    let levels: Vec<usize> = val("--levels").map(|v| v.split(',').map(|x| x.trim().parse().unwrap()).collect()).unwrap_or(vec![10, 200, 10_000]);
    let history: Option<PathBuf> = if args.iter().any(|a| a == "--no-history") {
        None
    } else {
        val("--history").or_else(|| std::env::var("PHAI_LOAD_HISTORY").ok()).map(PathBuf::from).or_else(|| Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/load-history.csv")))
    };

    let mut cfg = Config { listen: "127.0.0.1:0".into(), root: std::env::temp_dir(), ..Config::default() };
    if let Some(n) = val("--threads") {
        cfg.threads = n.parse().unwrap();
        cfg.queue = cfg.threads * 64;
    }
    if !door {
        cfg.max_per_ip = 0;
        cfg.rate_per_ip = 0.0;
    }
    let (threads, queue) = (cfg.threads, cfg.queue);
    let server = phs::serve(site(), cfg).unwrap();
    let addr = server.addr;
    let build = if cfg!(debug_assertions) { "debug" } else { "release" };
    let config = format!("{}{}", if close { "close" } else { "keepalive" }, if door { "+door" } else { "" });
    println!("PHS load: server threads {threads}, queue {queue}, {config}, {secs} s per level, {build} build, server and load in one process");
    println!("K | conns made | peak open | req/s | 200 | 429 | 503 | other | refused | conn failed | reset | timeout | other err | p50 ms | p99 ms | max ms | up");
    let head = format!("{},{},{}", now_utc(), commit(), machine());
    for k in levels {
        OPEN.store(0, Ordering::Relaxed);
        PEAK.store(0, Ordering::Relaxed);
        let nt = k.min(250);
        let stop = Arc::new(AtomicBool::new(false));
        let go = Arc::new(AtomicBool::new(false));
        READY.store(0, Ordering::SeqCst);
        let hs: Vec<_> = (0..nt)
            .map(|i| {
                let share = k / nt + usize::from(i < k % nt);
                let (g, s) = (go.clone(), stop.clone());
                std::thread::Builder::new().stack_size(256 << 10).spawn(move || client(addr, share, close, g, s)).unwrap()
            })
            .collect();
        let c0 = Instant::now();
        while READY.load(Ordering::SeqCst) < nt && c0.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let connecting = c0.elapsed();
        let open_at_start = OPEN.load(Ordering::Relaxed);
        go.store(true, Ordering::SeqCst);
        let t0 = Instant::now();
        std::thread::sleep(Duration::from_secs_f64(secs));
        stop.store(true, Ordering::Relaxed);
        let mut all = Tally::default();
        for h in hs {
            all.add(h.join().unwrap());
        }
        let el = t0.elapsed().as_secs_f64();
        all.lat_us.sort_unstable();
        let answered = all.lat_us.len() as u64;
        // still up: a fresh request answers 200 within 5 s
        let up = (|| -> std::io::Result<bool> {
            let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(5))?;
            s.set_read_timeout(Some(Duration::from_secs(5)))?;
            s.write_all(b"GET / HTTP/1.1\r\nHost: load\r\nConnection: close\r\n\r\n")?;
            Ok(read_answer(&mut s, &mut Vec::new())?.0 == 200)
        })()
        .unwrap_or(false);
        println!(
            "{k} | {} | {} | {:.0} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {}",
            all.connected,
            PEAK.load(Ordering::Relaxed),
            answered as f64 / el,
            all.s200,
            all.s429,
            all.s503,
            all.other_status,
            all.refused,
            all.connect_failed,
            all.reset,
            all.timeouts,
            all.other_err,
            ms(pct(&all.lat_us, 0.5)),
            ms(pct(&all.lat_us, 0.99)),
            ms(*all.lat_us.last().unwrap_or(&0)),
            if up { "yes" } else { "NO" }
        );
        println!("    connecting first (each asked once): {open_at_start} of {k} open after {:.1} s (not counted)", connecting.as_secs_f64());
        if let Some(e) = &all.first_err {
            println!("    first error: {e}");
        }
        if let Some(p) = &history {
            let new = !p.exists();
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(p).unwrap();
            if new {
                writeln!(f, "date_utc,commit,machine,test,config,k,conns_made,peak_open,req_per_s,s200,s429,s503,other_status,refused,connect_failed,reset,timeouts,other_err,p50_ms,p99_ms,max_ms,stayed_up,server_threads,seconds,build,first_error").unwrap();
            }
            writeln!(
                f,
                "{head},phs_http,{config},{k},{},{},{:.0},{},{},{},{},{},{},{},{},{},{},{},{},{},{threads},{secs},{build},\"{}\"",
                all.connected,
                PEAK.load(Ordering::Relaxed),
                answered as f64 / el,
                all.s200,
                all.s429,
                all.s503,
                all.other_status,
                all.refused,
                all.connect_failed,
                all.reset,
                all.timeouts,
                all.other_err,
                ms(pct(&all.lat_us, 0.5)),
                ms(pct(&all.lat_us, 0.99)),
                ms(*all.lat_us.last().unwrap_or(&0)),
                if up { "yes" } else { "no" },
                all.first_err.as_deref().unwrap_or("").replace('"', "'")
            )
            .unwrap();
        }
        // let the server's lobby and closer settle before the next level
        std::thread::sleep(Duration::from_millis(500));
    }
    server.stop();
}
