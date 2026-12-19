//! Updates from Phai's website (docs/update-format.md 7): the signed list of releases, then the update a person
//! chose, a part at a time so a line that drops goes on from where it was. Run as the person who asked, never as
//! root; what came is believed for its signature and its SHA-256, never for where it came from. Nothing here runs
//! unless a person asks (docs/blueprint.md: no machine calls out by itself).

use crate::releases::{Release, Releases, LIST, MAX_LIST};
use phai_http::client::{ClientLimits, Conn};
use phai_http::Response;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Where Phai's updates are (the owner, 2026-12-19: "จะต้องมี update ผ่าน phai-os.monrak.net ด้วยนะ").
pub const URL: &str = "https://phai-os.monrak.net/updates/stable/";
/// `url = ...` here names another place (an office's own server); root's file.
pub const CONF: &str = "/etc/phai/update.conf";
/// A part asked for at a time.
const PART: u64 = 2 << 20;
/// Times a dropped line is taken up again with nothing new having come.
const TRIES: u32 = 5;

/// Why it did not come.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// No network, no such host, or a line that dropped for good.
    Offline(String),
    /// The site answers, and has no list of releases (or no such file).
    Nothing(String),
    /// What came is not what Phai signed.
    Forged(String),
    /// The disk.
    Disk(String),
    /// The person stopped it.
    Stopped,
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Trouble::Offline(m) => write!(f, "cannot reach the site: {m}"),
            Trouble::Nothing(m) => write!(f, "no updates there: {m}"),
            Trouble::Forged(m) => write!(f, "refused: {m}"),
            Trouble::Disk(m) => write!(f, "{m}"),
            Trouble::Stopped => write!(f, "stopped"),
        }
    }
}

/// A place updates come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub tls: bool,
    pub host: String,
    pub port: u16,
    /// Starts and ends with `/`.
    pub path: String,
}

impl Site {
    /// `https://host[:port]/path/`; `http://` too (an office's own server: the signatures are what is believed).
    pub fn parse(url: &str) -> Option<Site> {
        let (tls, rest) = match url.strip_prefix("https://") {
            Some(r) => (true, r),
            None => (false, url.strip_prefix("http://")?),
        };
        let (at, path) = rest.split_once('/').unwrap_or((rest, ""));
        let (host, port) = match at.split_once(':') {
            Some((h, p)) => (h, p.parse().ok().filter(|p| *p != 0)?),
            None => (at, if tls { 443 } else { 80 }),
        };
        let word = |s: &str, more: &[u8]| s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || more.contains(&b));
        if host.is_empty() || !word(host, b"") || !word(path, b"/_~") || path.split('/').any(|p| p == "..") {
            return None;
        }
        let path = path.trim_end_matches('/');
        Some(Site { tls, host: host.into(), port, path: if path.is_empty() { "/".into() } else { format!("/{path}/") } })
    }

    /// The machine's: `url` in [`CONF`], else Phai's own.
    pub fn of_machine() -> Option<Site> {
        let conf = std::fs::read_to_string(CONF).unwrap_or_default();
        Site::parse(conf.lines().find_map(|l| l.split_once('=').filter(|(k, _)| k.trim() == "url").map(|(_, v)| v.trim())).unwrap_or(URL))
    }

    fn name(&self) -> String {
        if self.port == if self.tls { 443 } else { 80 } {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    fn open(&self, body: usize) -> Result<Conn<Box<dyn Line>>, Trouble> {
        let off = |e: std::io::Error| Trouble::Offline(format!("{}: {e}", self.host));
        let mut last = None;
        for a in (self.host.as_str(), self.port).to_socket_addrs().map_err(off)?.take(8) {
            match TcpStream::connect_timeout(&a, Duration::from_secs(10)) {
                Ok(s) => {
                    s.set_read_timeout(Some(Duration::from_secs(30))).map_err(off)?;
                    s.set_write_timeout(Some(Duration::from_secs(30))).map_err(off)?;
                    let line: Box<dyn Line> = if self.tls { Box::new(phai_tls::connect(s, &self.host, &phai_tls::Config::default()).map_err(off)?) } else { Box::new(s) };
                    return Ok(Conn::with_limits(line, ClientLimits { body, ..ClientLimits::default() }));
                }
                Err(e) => last = Some(e),
            }
        }
        Err(last.map_or_else(|| Trouble::Offline(format!("{}: no address", self.host)), off))
    }

    fn get(&self, c: &mut Conn<Box<dyn Line>>, file: &str, headers: &[(&str, &str)]) -> Result<Response, Trouble> {
        c.exchange("GET", &format!("{}{file}", self.path), &self.name(), headers, b"").map(|a| a.response).map_err(|e| Trouble::Offline(format!("{}: {e:?}", self.host)))
    }

    /// The list of releases, its signature checked.
    pub fn releases(&self, trusted: &[[u8; 32]]) -> Result<Releases, Trouble> {
        let mut c = self.open(MAX_LIST)?;
        let r = self.get(&mut c, LIST, &[("Cache-Control", "no-cache")])?;
        if r.status != 200 || !crate::sealed(&r.body) {
            // a site that is closed, or has no updates yet, answers a page
            return Err(Trouble::Nothing(format!("{} answers {} and no list of releases", self.host, r.status)));
        }
        Releases::read(&r.body, trusted).map_err(|e| Trouble::Forged(e.to_string()))
    }

    /// `r`'s file into `dir`, whole and checked; what is already there of it is gone on from. `said` hears the
    /// bytes there of how many; `stop` ends it (what came is kept for the next time).
    pub fn fetch(&self, r: &Release, dir: &Path, said: &dyn Fn(u64, u64), stop: &AtomicBool) -> Result<PathBuf, Trouble> {
        let disk = |p: &Path| { let p = p.display().to_string(); move |e: std::io::Error| Trouble::Disk(format!("{p}: {e}")) };
        std::fs::create_dir_all(dir).map_err(disk(dir))?;
        let (whole, part) = (dir.join(&r.file), dir.join(format!("{}.part", r.file)));
        if good(&whole, r) {
            return Ok(whole);
        }
        // older ones, and what is left of them, go: the folder holds one update
        for e in std::fs::read_dir(dir).map_err(disk(dir))?.flatten() {
            if e.path() != part && matches!(e.path().extension().and_then(|x| x.to_str()), Some("phu" | "part")) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let mut f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&part).map_err(disk(&part))?;
        let mut have = f.metadata().map_err(disk(&part))?.len();
        if have > r.size {
            have = 0;
        }
        let (mut conn, mut tries, mut again) = (None, 0, false);
        loop {
            said(have, r.size);
            if have == r.size {
                f.set_len(have).and_then(|_| f.sync_all()).map_err(disk(&part))?;
                if good(&part, r) {
                    std::fs::rename(&part, &whole).map_err(disk(&whole))?;
                    return Ok(whole);
                }
                // an old part of another file, or bytes changed on the way: once more from the start
                if again {
                    let _ = std::fs::remove_file(&part);
                    return Err(Trouble::Forged(format!("{} is not the file that was signed", r.file)));
                }
                (again, have) = (true, 0);
                continue;
            }
            if stop.load(Ordering::Relaxed) {
                return Err(Trouble::Stopped);
            }
            let last = (have + PART).min(r.size) - 1;
            let got = match conn.take() {
                Some(c) => Ok(c),
                None => self.open(r.size as usize),
            }
            .and_then(|mut c| self.get(&mut c, &r.file, &[("Range", &format!("bytes={have}-{last}"))]).map(|a| (c, a)));
            let (c, a) = match got {
                Ok(x) => x,
                Err(e) => {
                    tries += 1;
                    if tries >= TRIES {
                        return Err(e);
                    }
                    std::thread::sleep(Duration::from_millis(500 << tries));
                    continue;
                }
            };
            // RFC 9110 14: 206 is the part asked for; 200 the whole file from a server with no ranges
            let at = match a.status {
                206 if range_start(&a) == Some(have) && a.body.len() as u64 <= last + 1 - have && !a.body.is_empty() => have,
                200 if a.body.len() as u64 == r.size => 0,
                404 | 410 => return Err(Trouble::Nothing(format!("{} has no {}", self.host, r.file))),
                n => return Err(Trouble::Nothing(format!("{} answers {n} for {}, not the file", self.host, r.file))),
            };
            f.seek(SeekFrom::Start(at)).and_then(|_| f.write_all(&a.body)).map_err(disk(&part))?;
            have = at + a.body.len() as u64;
            tries = 0;
            conn = c.reusable().then_some(c);
        }
    }
}

/// `Content-Range: bytes START-END/SIZE`'s start.
fn range_start(a: &Response) -> Option<u64> {
    let v = a.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("content-range"))?.1.trim();
    v.strip_prefix("bytes ")?.split_once('-')?.0.trim().parse().ok()
}

/// Whether the file at `p` is the release's, byte for byte.
fn good(p: &Path, r: &Release) -> bool {
    let Ok(mut f) = std::fs::File::open(p) else { return false };
    if f.metadata().map(|m| m.len()).ok() != Some(r.size) {
        return false;
    }
    let mut data = Vec::new();
    f.read_to_end(&mut data).is_ok() && phai_crypto::Sha256::digest(&data) == r.sha256
}

/// A connection, plain or TLS.
trait Line: Read + Write + Send {}
impl<T: Read + Write + Send> Line for T {}

#[cfg(test)]
#[path = "web_tests.rs"]
mod tests;
