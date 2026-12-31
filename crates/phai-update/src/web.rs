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

    fn same(&self, o: &Site) -> bool {
        (self.tls, &self.host, self.port) == (o.tls, &o.host, o.port)
    }

    /// Where `location` (RFC 9110, 10.2.2) sends for a file: only a whole address, never from TLS to a plain line, and to another machine only by a name of the internet
    /// (a sender must not have this machine ask those beside it).
    fn sent(&self, location: &str) -> Option<(Site, String)> {
        let l = location.trim();
        if l.len() > 4096 || !l.bytes().all(|b| b.is_ascii_graphic() && !b"\"<>\\^`{|}#".contains(&b)) {
            return None;
        }
        let (folder, file) = l.rsplit_once('/')?;
        let (tls, rest) = folder.strip_prefix("https://").map(|r| (true, r)).or_else(|| folder.strip_prefix("http://").map(|r| (false, r)))?;
        let (at, path) = rest.split_once('/').unwrap_or((rest, ""));
        if file.is_empty() || path.split('/').any(|p| p == "..") || path.contains('?') {
            return None;
        }
        // its host and port, read as a site's own are
        let s = Site::parse(&format!("{}://{at}/", if tls { "https" } else { "http" }))?;
        let s = Site { path: if path.is_empty() { "/".into() } else { format!("/{path}/") }, ..s };
        let named = s.host.rsplit_once('.').is_some_and(|(n, end)| !n.is_empty() && end.len() > 1 && (end.starts_with("xn--") || end.bytes().all(|b| b.is_ascii_alphabetic())) && !["local", "localhost", "internal", "lan", "home", "arpa"].contains(&&end.to_ascii_lowercase()[..]));
        (s.same(self) || named && (tls || !self.tls)).then(|| (s, file.into()))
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
        std::fs::create_dir_all(dir).map_err(disk(dir))?;
        let (whole, part) = (dir.join(&r.file), dir.join(format!("{}.part", r.file)));
        // older ones, and what is left of them, go: the folder holds one update
        if !good(&whole, r.size, &r.sha256) {
            for e in std::fs::read_dir(dir).map_err(disk(dir))?.flatten() {
                if e.path() != part && matches!(e.path().extension().and_then(|x| x.to_str()), Some("phu" | "part")) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        self.bring(&mut Way::default(), &Wanted { file: &r.file, size: r.size, sum: &r.sha256 }, &whole, said, stop)?;
        Ok(whole)
    }

    /// A small file whose size nobody has said yet (a signed list): `most` bytes at most, believed only for its signature.
    pub fn small(&self, way: &mut Way, file: &str, most: usize) -> Result<Vec<u8>, Trouble> {
        let mut last = None;
        for _ in 0..2 {
            // a line kept open since the last file may have been closed over there
            let mut c = match way.line.take() {
                Some(c) if last.is_none() => c,
                _ => self.open(most)?,
            };
            match self.get(&mut c, file, &[("Cache-Control", "no-cache")]) {
                Ok(a) if a.status == 200 && a.body.len() <= most => {
                    way.line = c.reusable().then_some(c);
                    return Ok(a.body);
                }
                Ok(a) => return Err(Trouble::Nothing(format!("{} answers {} for {file}", self.host, a.status))),
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or(Trouble::Stopped))
    }

    /// `w` into the file `whole`, checked; beside it `whole.part` while it comes, gone on from the next time. `way` is kept open for
    /// the next file. `said` and `stop` as [`Site::fetch`]'s.
    pub fn bring(&self, way: &mut Way, w: &Wanted, whole: &Path, said: &dyn Fn(u64, u64), stop: &AtomicBool) -> Result<(), Trouble> {
        if good(whole, w.size, w.sum) {
            return Ok(());
        }
        let part = PathBuf::from(format!("{}.part", whole.display()));
        let mut f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&part).map_err(disk(&part))?;
        let mut have = f.metadata().map_err(disk(&part))?.len();
        if have > w.size {
            have = 0;
        }
        let (mut tries, mut again) = (0, false);
        // where the site sends for this file, when it does and may
        let (mut to, mut hops): (Option<(Site, String)>, u32) = (None, 0);
        loop {
            said(have, w.size);
            if have == w.size {
                f.set_len(have).and_then(|_| f.sync_all()).map_err(disk(&part))?;
                if good(&part, w.size, w.sum) {
                    return std::fs::rename(&part, whole).map_err(disk(whole));
                }
                // an old part of another file, or bytes changed on the way: once more from the start
                if again {
                    let _ = std::fs::remove_file(&part);
                    return Err(Trouble::Forged(format!("{} is not the file that was signed", w.file)));
                }
                (again, have) = (true, 0);
                continue;
            }
            if stop.load(Ordering::Relaxed) {
                return Err(Trouble::Stopped);
            }
            let last = (have + PART).min(w.size) - 1;
            let room = PART.max(w.size.min(MOST)) as usize;
            let (site, file) = to.as_ref().map_or((self, w.file), |(s, f)| (s, &f[..]));
            let line = if to.is_some() { way.sent.take().filter(|(s, _)| s.same(site)).map(|(_, c)| c) } else { way.line.take() };
            let kept = line.is_some();
            let got = line.map_or_else(|| site.open(room), Ok).and_then(|mut c| site.get(&mut c, file, &[("Range", &format!("bytes={have}-{last}"))]).map(|a| (c, a)));
            let (c, a) = match got {
                Ok(x) => x,
                // a line that was kept open, and closed over there since: a new one, at once
                Err(_) if kept => continue,
                Err(e) => {
                    tries += 1;
                    if tries >= TRIES {
                        return Err(e);
                    }
                    // the place it was sent to does not answer: asked again where it was sent from
                    (to, hops) = (None, 0);
                    std::thread::sleep(Duration::from_millis(500 << tries));
                    continue;
                }
            };
            if way.follow && matches!(a.status, 301 | 302 | 303 | 307 | 308) {
                let next = header(&a, "location").and_then(|l| site.sent(l));
                hops += 1;
                let Some(next) = next.filter(|_| hops <= HOPS) else {
                    return Err(Trouble::Nothing(format!("{} sends elsewhere for {file}, and not to a place to be asked", site.host)));
                };
                if to.is_none() {
                    way.line = c.reusable().then_some(c);
                }
                to = Some(next);
                continue;
            }
            // one of many places that has not the file (yet), where others have
            if to.is_some() && !matches!(a.status, 200 | 206) {
                tries += 1;
                if tries >= TRIES {
                    return Err(Trouble::Nothing(format!("{} answers {} for {file}, not the file", site.host, a.status)));
                }
                (to, hops) = (None, 0);
                std::thread::sleep(Duration::from_millis(500 << tries));
                continue;
            }
            // RFC 9110 14: 206 is the part asked for; 200 the whole file from a server with no ranges
            let at = match a.status {
                206 if range_start(&a) == Some(have) && a.body.len() as u64 <= last + 1 - have && !a.body.is_empty() => have,
                200 if a.body.len() as u64 == w.size => 0,
                404 | 410 => return Err(Trouble::Nothing(format!("{} has no {}", self.host, w.file))),
                n => return Err(Trouble::Nothing(format!("{} answers {n} for {}, not the file", self.host, w.file))),
            };
            f.seek(SeekFrom::Start(at)).and_then(|_| f.write_all(&a.body)).map_err(disk(&part))?;
            have = at + a.body.len() as u64;
            tries = 0;
            match &to {
                Some((s, _)) => way.sent = c.reusable().then(|| (s.clone(), c)),
                None => way.line = c.reusable().then_some(c),
            }
        }
    }
}

/// The most taken at once from a server that knows no parts.
const MOST: u64 = 1 << 30;

/// The most times one file is sent on for.
const HOPS: u32 = 4;

/// The lines to a site, kept open from one file to the next.
#[derive(Default)]
pub struct Way {
    line: Option<Conn<Box<dyn Line>>>,
    /// To the place it last sent on to.
    sent: Option<(Site, Conn<Box<dyn Line>>)>,
    follow: bool,
}

impl Way {
    /// For a site that has its files given out by others (mirrors): what comes is believed for its signed sum alone, so who gives it does not matter.
    pub fn sent_on() -> Way {
        Way { follow: true, ..Way::default() }
    }
}

/// A file asked for: its name under the site's path, and what a signed list says of it.
#[derive(Debug, Clone, Copy)]
pub struct Wanted<'a> {
    pub file: &'a str,
    pub size: u64,
    /// SHA-256 or SHA-512, by its length.
    pub sum: &'a [u8],
}

fn disk(p: &Path) -> impl Fn(std::io::Error) -> Trouble {
    let p = p.display().to_string();
    move |e| Trouble::Disk(format!("{p}: {e}"))
}

fn header<'a>(a: &'a Response, name: &str) -> Option<&'a str> {
    a.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| &v[..])
}

/// `Content-Range: bytes START-END/SIZE`'s start.
fn range_start(a: &Response) -> Option<u64> {
    let v = header(a, "content-range")?.trim();
    v.strip_prefix("bytes ")?.split_once('-')?.0.trim().parse().ok()
}

/// Whether the file at `p` is the one asked for, byte for byte.
pub fn good(p: &Path, size: u64, sum: &[u8]) -> bool {
    let Ok(mut f) = std::fs::File::open(p) else { return false };
    if f.metadata().map(|m| m.len()).ok() != Some(size) {
        return false;
    }
    let (mut short, mut long, mut b) = (phai_crypto::Sha256::new(), phai_crypto::sha512::Sha512::new(), vec![0; 1 << 16]);
    loop {
        match f.read(&mut b) {
            Ok(0) => return match sum.len() { 32 => short.finish() == *sum, 64 => long.finish() == *sum, _ => false },
            Ok(n) if sum.len() == 64 => long.update(&b[..n]),
            Ok(n) => short.update(&b[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return false,
        }
    }
}

/// A connection, plain or TLS.
trait Line: Read + Write + Send {}
impl<T: Read + Write + Send> Line for T {}

#[cfg(test)]
#[path = "web_tests.rs"]
mod tests;
