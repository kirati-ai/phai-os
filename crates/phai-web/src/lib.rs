//! Phai Server's เว็บเซิร์ฟเวอร์ role (blueprint 7.1 decision 50; docs/web.md): what is shared by the
//! daemon (`phai-web serve`) and its program (Phai Web, `phai-roles web`): the settings and how they
//! are changed, which site a request is for, how a file is answered (ranges, 304), the day's numbers,
//! and the pages the server gives itself. Everything here takes text and numbers and is tested on
//! any machine; the sockets are in main.rs.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

pub const SETTINGS: &str = "/etc/phai/web.conf";
/// The status, the day's numbers and the names for Phai DNS (written by `nobody`).
pub const RUN: &str = "/run/phai-web";
pub const STATUS: &str = "/run/phai-web/status";
pub const STATS: &str = "/run/phai-web/stats.json";
pub const NAMES: &str = "/run/phai-web/names";
pub const LOGS: &str = "/var/log/phai-web";
/// Where Phai Web makes a new site's folder.
pub const SITES_HOME: &str = "/srv/web";
/// phaid's admin pages on the loopback, where `/phai/` is passed while this role has port 80.
pub const PHAID: &str = "127.0.0.1:8180";
/// A log is moved to `NAME.log.1` past this.
pub const LOG_MAX: u64 = 1 << 20;
/// Paths counted per site per day; a new one past this is not counted on its own.
pub const TOP_MAX: usize = 200;

/// What a site answers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// Names of its own (`intranet`, `erp.example.com`).
    Names(Vec<String>),
    /// A path under this server's own name (`/wiki`).
    Path(String),
    /// This server's own first page.
    Home,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    /// The section's name: a label, also its log's name.
    pub id: String,
    pub kind: Kind,
    pub folder: String,
    pub on: bool,
}

/// A line of the settings that is wrong, in English (the log) and Thai (Phai Web).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub en: String,
    pub th: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    pub sites: Vec<Site>,
}

/// A DNS label as Phai DNS takes it.
pub fn label_ok(l: &str) -> bool {
    phai_dns::label_ok(l)
}

/// A name of labels joined by dots, at most 253 bytes.
pub fn name_ok(n: &str) -> bool {
    !n.is_empty() && n.len() <= 253 && n.split('.').all(label_ok)
}

/// A folder a site may serve: a whole path, no `..`, not the root and not inside the system's
/// own folders (whose files would then be on the network).
pub fn folder_ok(f: &str) -> bool {
    const SYSTEM: [&str; 12] = ["/etc", "/root", "/proc", "/sys", "/dev", "/run", "/boot", "/usr", "/bin", "/sbin", "/lib", "/var/lib"];
    if !f.starts_with('/') || f.contains('\0') || f.contains('\\') || f.split('/').any(|p| p == ".." || p == ".") {
        return false;
    }
    let f = f.trim_end_matches('/');
    if f.is_empty() || f == "/home" || f == "/var" || f == "/srv" {
        return false;
    }
    !SYSTEM.iter().any(|s| f == *s || f.starts_with(&format!("{s}/")))
}

/// A site's path: `/` and one label (`/wiki`), never `/phai`.
pub fn path_ok(p: &str) -> bool {
    p.strip_prefix('/').is_some_and(|l| label_ok(l) && l != "phai")
}

fn yes_no(v: &str) -> Option<bool> {
    match v.to_ascii_lowercase().as_str() {
        "yes" | "on" | "true" => Some(true),
        "no" | "off" | "false" => Some(false),
        _ => None,
    }
}

/// The section a line opens (`[site NAME]`), if it opens one.
fn section(line: &str) -> Option<&str> {
    let t = line.split('#').next()?.trim();
    let inner = t.strip_prefix('[')?.strip_suffix(']')?.trim();
    Some(inner.strip_prefix("site").map(str::trim).unwrap_or("\u{0}"))
}

impl Settings {
    /// Reads `/etc/phai/web.conf`'s text; every wrong line is said, none is skipped quietly.
    pub fn parse(text: &str) -> Result<Settings, Vec<Problem>> {
        struct Open {
            id: String,
            line: usize,
            names: Option<Vec<String>>,
            path: Option<String>,
            home: bool,
            folder: Option<String>,
            on: bool,
        }
        let mut problems = Vec::new();
        let mut bad = |line: usize, en: String, th: String| problems.push(Problem { line, en, th });
        let mut open: Vec<Open> = Vec::new();
        for (i, raw) in text.lines().enumerate() {
            let n = i + 1;
            if let Some(id) = section(raw) {
                if !label_ok(id) {
                    bad(n, format!("a site's name must be small letters, digits and -: [site {id}]"), format!("ชื่อเว็บต้องเป็นตัวอังกฤษเล็ก ตัวเลข หรือ - : {id}"));
                } else if open.iter().any(|o| o.id == id) {
                    bad(n, format!("site {id} twice"), format!("มีเว็บ {id} สองครั้ง"));
                }
                open.push(Open { id: id.to_string(), line: n, names: None, path: None, home: false, folder: None, on: true });
                continue;
            }
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                bad(n, format!("not KEY = VALUE: {line}"), format!("ต้องเป็น ชื่อ = ค่า: {line}"));
                continue;
            };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            let Some(o) = open.last_mut() else {
                bad(n, format!("{k} before any [site NAME]"), format!("{k} อยู่ก่อน [site ชื่อ]"));
                continue;
            };
            match k.as_str() {
                "name" => {
                    let names: Vec<String> = v.split_whitespace().map(|s| s.trim_end_matches('.').to_ascii_lowercase()).collect();
                    if names.is_empty() || names.iter().any(|x| !name_ok(x)) {
                        bad(n, format!("not a name: {v}"), format!("ชื่อนี้ใช้ไม่ได้: {v} (ตัวอังกฤษเล็ก ตัวเลข - และจุด)"));
                    } else {
                        o.names = Some(names);
                    }
                }
                "path" => {
                    let p = v.trim_end_matches('/').to_ascii_lowercase();
                    if path_ok(&p) {
                        o.path = Some(p);
                    } else {
                        bad(n, format!("not a path: {v} (/ and a name, not /phai)"), format!("ทางนี้ใช้ไม่ได้: {v} (/ ตามด้วยชื่อ และไม่ใช่ /phai)"));
                    }
                }
                "default" => match yes_no(v) {
                    Some(b) => o.home = b,
                    None => bad(n, format!("default is yes or no: {v}"), format!("default ต้องเป็น yes หรือ no: {v}")),
                },
                "on" => match yes_no(v) {
                    Some(b) => o.on = b,
                    None => bad(n, format!("on is yes or no: {v}"), format!("on ต้องเป็น yes หรือ no: {v}")),
                },
                "folder" => {
                    if folder_ok(v) {
                        o.folder = Some(v.trim_end_matches('/').to_string());
                    } else {
                        bad(n, format!("this folder cannot be a site: {v}"), format!("โฟลเดอร์นี้เป็นเว็บไม่ได้: {v} (ต้องเป็นทางเต็ม และไม่ใช่โฟลเดอร์ของระบบ)"));
                    }
                }
                _ => bad(n, format!("no setting {k}"), format!("ไม่มีค่าชื่อ {k}")),
            }
        }
        let mut s = Settings::default();
        for o in open {
            let kinds = o.names.is_some() as u8 + o.path.is_some() as u8 + o.home as u8;
            let kind = match (o.names, o.path, o.home) {
                _ if kinds > 1 => {
                    bad(o.line, format!("site {} has more than one of name, path, default", o.id), format!("เว็บ {} มีได้แบบเดียว: ชื่อ ทาง หรือหน้าแรก", o.id));
                    continue;
                }
                (Some(v), _, _) => Kind::Names(v),
                (_, Some(p), _) => Kind::Path(p),
                (_, _, true) => Kind::Home,
                _ => {
                    bad(o.line, format!("site {} needs a name, a path or default = yes", o.id), format!("เว็บ {} ยังไม่มีชื่อ ทาง หรือเป็นหน้าแรก", o.id));
                    continue;
                }
            };
            let Some(folder) = o.folder else {
                bad(o.line, format!("site {} has no folder", o.id), format!("เว็บ {} ยังไม่มีโฟลเดอร์", o.id));
                continue;
            };
            // a name, a path or the first page belongs to one site only
            for other in &s.sites {
                let clash = match (&kind, &other.kind) {
                    (Kind::Names(a), Kind::Names(b)) => a.iter().find(|x| b.contains(x)).cloned(),
                    (Kind::Path(a), Kind::Path(b)) if a == b => Some(a.clone()),
                    (Kind::Home, Kind::Home) => Some("default".into()),
                    _ => None,
                };
                if let Some(c) = clash {
                    bad(o.line, format!("site {} has {c} as site {} does", o.id, other.id), format!("เว็บ {} ใช้ {c} ซ้ำกับเว็บ {}", o.id, other.id));
                }
            }
            s.sites.push(Site { id: o.id, kind, folder, on: o.on });
        }
        if problems.is_empty() {
            Ok(s)
        } else {
            problems.sort_by_key(|p| p.line);
            Err(problems)
        }
    }

    pub fn site(&self, id: &str) -> Option<&Site> {
        self.sites.iter().find(|s| s.id == id)
    }
}

/// The office's domain, as Phai DNS takes it: dns.conf's, else dhcp.conf's, else `home.arpa`.
pub fn office_domain(dns_conf: &str, dhcp_conf: &str) -> String {
    let find = |t: &str| {
        t.lines().find_map(|l| {
            let (k, v) = l.split('#').next()?.split_once('=')?;
            (k.trim() == "domain" && !v.trim().is_empty()).then(|| v.trim().trim_end_matches('.').to_ascii_lowercase())
        })
    };
    find(dns_conf).or_else(|| find(dhcp_conf)).unwrap_or_else(|| "home.arpa".into())
}

/// The names Phai DNS answers with this server's address: the labels of the sites with names of
/// their own that are on (`intranet`, and `intranet` of `intranet.DOMAIN`). Names in other
/// domains belong to that domain's own servers.
pub fn dns_names(s: &Settings, domain: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for site in s.sites.iter().filter(|s| s.on) {
        if let Kind::Names(ns) = &site.kind {
            for n in ns {
                let label = if !n.contains('.') { Some(n.as_str()) } else { n.strip_suffix(&format!(".{domain}")).filter(|l| !l.contains('.')) };
                if let Some(l) = label {
                    if !out.iter().any(|o| o == l) {
                        out.push(l.to_string());
                    }
                }
            }
        }
    }
    out
}

/// The path of a request made plain: percent-decoded, `//` as `/`, the trailing `/` kept. `None`
/// for one that is not UTF-8 or holds NUL, `\`, `.` or `..` as a part (never let out of a folder).
pub fn clean_path(raw: &str) -> Option<String> {
    if !raw.starts_with('/') {
        return None;
    }
    let bytes = phai_http::url::percent_decode(raw.as_bytes());
    let s = String::from_utf8(bytes).ok()?;
    if s.contains('\0') || s.contains('\\') {
        return None;
    }
    let parts: Vec<&str> = s.split('/').filter(|p| !p.is_empty()).collect();
    if parts.iter().any(|p| *p == "." || *p == "..") {
        return None;
    }
    let mut out = String::from("/");
    out += &parts.join("/");
    if s.ends_with('/') && !parts.is_empty() {
        out.push('/');
    }
    Some(out)
}

/// The name a request was sent to (its Host field), small letters, without a port or a last dot.
pub fn host_of(field: Option<&str>) -> Option<String> {
    let h = field?.trim();
    let h = if let Some(rest) = h.strip_prefix('[') {
        format!("[{}]", rest.split(']').next()?)
    } else {
        h.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).map(|(h, _)| h).unwrap_or(h).to_string()
    };
    let h = h.trim_end_matches('.').to_ascii_lowercase();
    (!h.is_empty()).then_some(h)
}

/// What a request is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route<'a> {
    /// The admin pages: passed to phaid.
    Phai,
    /// A file of a site: the path inside its folder (begins with `/`).
    File(&'a Site, String),
    /// A site that is stopped.
    Off(&'a Site),
    /// The same with a `/` added (a site's path given without it).
    Slash(String),
    /// The list of this server's sites.
    Welcome,
    NotFound,
    /// A path that is not allowed (`..`, NUL): 400.
    Bad,
}

/// Which site answers `path` (still percent-encoded) sent to `host`.
pub fn route<'a>(s: &'a Settings, domain: &str, host: Option<&str>, path: &str) -> Route<'a> {
    let Some(p) = clean_path(path) else { return Route::Bad };
    if p == "/phai" || p.starts_with("/phai/") {
        return Route::Phai;
    }
    let on = |site: &'a Site, rest: String| if site.on { Route::File(site, rest) } else { Route::Off(site) };
    if let Some(h) = host {
        let named = s.sites.iter().find(|site| match &site.kind {
            Kind::Names(ns) => ns.iter().any(|n| h == n || (!n.contains('.') && h.strip_suffix(domain).and_then(|x| x.strip_suffix('.')) == Some(n.as_str()))),
            _ => false,
        });
        if let Some(site) = named {
            return on(site, p);
        }
    }
    // this server's own name, its addresses and any other name: the paths, then the first page
    let first = p.split('/').nth(1).unwrap_or("");
    for site in &s.sites {
        if let Kind::Path(sp) = &site.kind {
            if sp[1..] == *first {
                let rest = &p[sp.len()..];
                if rest.is_empty() {
                    return Route::Slash(format!("{sp}/"));
                }
                return on(site, rest.to_string());
            }
        }
    }
    if let Some(site) = s.sites.iter().find(|s| s.kind == Kind::Home) {
        return on(site, p);
    }
    if p == "/" {
        Route::Welcome
    } else {
        Route::NotFound
    }
}

/// What a path inside a folder is on the disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    File(PathBuf),
    /// A folder asked for without its `/`.
    Slash,
    NotFound,
}

/// The file `rest` (from [`route`]) names inside `folder`: a folder's `index.html` (or
/// `index.htm`); nothing whose part begins with a dot; nothing a link takes outside the folder.
pub fn find(folder: &Path, rest: &str) -> Found {
    if rest.split('/').any(|p| p.starts_with('.')) {
        return Found::NotFound;
    }
    let Ok(root) = folder.canonicalize() else { return Found::NotFound };
    let mut p = root.clone();
    for part in rest.split('/').filter(|x| !x.is_empty()) {
        p.push(part);
    }
    let Ok(real) = p.canonicalize() else { return Found::NotFound };
    if !real.starts_with(&root) {
        return Found::NotFound;
    }
    if real.is_dir() {
        if !rest.ends_with('/') {
            return Found::Slash;
        }
        for index in ["index.html", "index.htm"] {
            let f = real.join(index);
            if f.is_file() && f.canonicalize().is_ok_and(|c| c.starts_with(&root)) {
                return Found::File(f);
            }
        }
        return Found::NotFound;
    }
    if real.is_file() {
        Found::File(real)
    } else {
        Found::NotFound
    }
}

/// A file's type by its ending; text in UTF-8.
pub fn mime(path: &str) -> &'static str {
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "txt" | "md" => "text/plain; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "xml" => "application/xml",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/vnd.microsoft.icon",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// An IMF-fixdate (RFC 9110 5.6.7, `Sun, 06 Nov 1994 08:49:37 GMT`) as Unix seconds; the obsolete
/// forms are not taken (a date not read is as no date: the whole file is sent).
pub fn parse_http_date(s: &str) -> Option<u64> {
    let f: Vec<&str> = s.split_whitespace().collect();
    if f.len() != 6 || f[5] != "GMT" || !f[0].ends_with(',') {
        return None;
    }
    let day: i64 = f[1].parse().ok()?;
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = MONTHS.iter().position(|m| *m == f[2])? as i64 + 1;
    let year: i64 = f[3].parse().ok()?;
    let t: Vec<i64> = f[4].split(':').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    if t.len() != 3 || !(1..=31).contains(&day) || t[0] > 23 || t[1] > 59 || t[2] > 60 || year < 1970 {
        return None;
    }
    let days = phai_sys::tz::days_from_civil(year, month, day);
    Some((days * 86400 + t[0] * 3600 + t[1] * 60 + t[2]) as u64)
}

/// How a file is answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// The bytes of the file sent: from `start`, `len` of them (none for 304 and 416).
    pub start: u64,
    pub len: u64,
}

/// The answer to a GET or HEAD of a file of `size` bytes changed at `mtime`: 304 when the asker
/// has it (If-None-Match, else If-Modified-Since: RFC 9110 13.2.2), one range (206) when asked
/// and still the same file (If-Range), 416 for a range past its end, else the whole file.
pub fn plan(header: &dyn Fn(&str) -> Option<String>, path: &str, size: u64, mtime: u64) -> Plan {
    let etag = format!("\"{size:x}-{mtime:x}\"");
    let modified = phai_http::date::imf_fixdate(mtime);
    let mut headers = vec![
        ("Content-Type".to_string(), mime(path).to_string()),
        ("Last-Modified".to_string(), modified.clone()),
        ("ETag".to_string(), etag.clone()),
        ("Accept-Ranges".to_string(), "bytes".to_string()),
        ("X-Content-Type-Options".to_string(), "nosniff".to_string()),
    ];
    let not_modified = match header("if-none-match") {
        Some(inm) => inm.split(',').map(|t| t.trim().trim_start_matches("W/")).any(|t| t == "*" || t == etag),
        None => header("if-modified-since").and_then(|d| parse_http_date(&d)).is_some_and(|since| mtime <= since),
    };
    if not_modified {
        return Plan { status: 304, headers, start: 0, len: 0 };
    }
    let same = header("if-range").is_none_or(|r| {
        let r = r.trim().to_string();
        r == etag || r == modified
    });
    if let (Some(range), true) = (header("range"), same) {
        match byte_range(&range, size) {
            Some(Ok((a, b))) => {
                headers.push(("Content-Range".into(), format!("bytes {a}-{b}/{size}")));
                return Plan { status: 206, headers, start: a, len: b - a + 1 };
            }
            Some(Err(())) => {
                headers.retain(|(n, _)| n == "Accept-Ranges");
                headers.push(("Content-Range".into(), format!("bytes */{size}")));
                return Plan { status: 416, headers, start: 0, len: 0 };
            }
            None => {}
        }
    }
    Plan { status: 200, headers, start: 0, len: size }
}

/// One byte range (RFC 9110 14.1.2): `Some(Ok((first, last)))`, `Some(Err)` when none of it is in
/// the file (416), `None` when the field is not one range of bytes (then it is not heeded: several
/// ranges are answered with the whole file, which 14.2 allows).
pub fn byte_range(field: &str, size: u64) -> Option<Result<(u64, u64), ()>> {
    let spec = field.trim().strip_prefix("bytes=")?.trim();
    if spec.contains(',') {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if a.is_empty() {
        // the last N bytes
        if !digits(b) {
            return None;
        }
        let n: u64 = b.parse().ok()?;
        if n == 0 || size == 0 {
            return Some(Err(()));
        }
        return Some(Ok((size.saturating_sub(n), size - 1)));
    }
    if !digits(a) || !(b.is_empty() || digits(b)) {
        return None;
    }
    let first: u64 = a.parse().ok()?;
    let last: u64 = if b.is_empty() { u64::MAX } else { b.parse().ok()? };
    if last < first {
        return None;
    }
    if first >= size {
        return Some(Err(()));
    }
    Some(Ok((first, last.min(size - 1))))
}

/// One site's numbers for one day.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Day {
    pub requests: u64,
    /// Answered 404.
    pub missing: u64,
    /// Answered 5xx, or another 4xx.
    pub errors: u64,
    pub bytes: u64,
    /// The slowest answer (until it began: a large file's sending is the asker's line) and its path.
    pub slow_ms: u64,
    pub slow_path: String,
    /// Paths and how often each was asked, at most [`TOP_MAX`] of them.
    pub top: HashMap<String, u64>,
}

/// Every site's numbers for today (the machine's own day): kept by the daemon, written to
/// [`STATS`] and read by Phai Web.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stats {
    /// Days since 1970 by the machine's clock: a new day starts the numbers again.
    pub day: i64,
    pub sites: BTreeMap<String, Day>,
}

impl Stats {
    pub fn record(&mut self, day: i64, site: &str, path: &str, status: u16, bytes: u64, ms: u64) {
        if day != self.day {
            self.day = day;
            self.sites.clear();
        }
        let d = self.sites.entry(site.to_string()).or_default();
        d.requests += 1;
        d.bytes += bytes;
        if status == 404 {
            d.missing += 1;
        } else if status >= 400 && status != 416 {
            d.errors += 1;
        }
        if ms >= d.slow_ms && status < 400 {
            d.slow_ms = ms;
            d.slow_path = path.to_string();
        }
        if status < 400 {
            let path: String = path.chars().take(200).collect();
            if let Some(n) = d.top.get_mut(&path) {
                *n += 1;
            } else if d.top.len() < TOP_MAX {
                d.top.insert(path, 1);
            }
        }
    }

    /// The ten paths asked most, most first (the same count by path).
    pub fn top(d: &Day, n: usize) -> Vec<(String, u64)> {
        let mut v: Vec<(String, u64)> = d.top.iter().map(|(p, c)| (p.clone(), *c)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v.truncate(n);
        v
    }

    pub fn to_json(&self) -> String {
        use phai_json::Value;
        let sites = self.sites.iter().map(|(id, d)| {
            let top = Stats::top(d, 10).into_iter().map(|(p, c)| Value::Array(vec![Value::from(p.as_str()), Value::from(c as f64)]));
            (
                id.clone(),
                Value::object([
                    ("requests", Value::from(d.requests as f64)),
                    ("missing", Value::from(d.missing as f64)),
                    ("errors", Value::from(d.errors as f64)),
                    ("bytes", Value::from(d.bytes as f64)),
                    ("slow_ms", Value::from(d.slow_ms as f64)),
                    ("slow_path", Value::from(d.slow_path.as_str())),
                    ("top", Value::Array(top.collect())),
                ]),
            )
        });
        Value::object([("day", Value::from(self.day as f64)), ("sites", Value::object(sites))]).to_json()
    }

    /// What [`Stats::to_json`] wrote (`top` as its ten); nothing for text that is not it.
    pub fn from_json(text: &str) -> Stats {
        let mut s = Stats::default();
        let Ok(v) = phai_json::parse(text) else { return s };
        s.day = v.get("day").and_then(|d| d.as_f64()).unwrap_or(0.0) as i64;
        for (id, d) in v.get("sites").and_then(|x| x.as_object()).unwrap_or(&[]) {
            let n = |k: &str| d.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
            let mut day = Day { requests: n("requests"), missing: n("missing"), errors: n("errors"), bytes: n("bytes"), slow_ms: n("slow_ms"), slow_path: d.get("slow_path").and_then(|x| x.as_str()).unwrap_or("").into(), top: HashMap::new() };
            for t in d.get("top").and_then(|x| x.as_array()).unwrap_or(&[]) {
                if let Some([p, c]) = t.as_array().map(|a| a.to_vec()).as_deref() {
                    day.top.insert(p.as_str().unwrap_or("").into(), c.as_u64().unwrap_or(0));
                }
            }
            s.sites.insert(id.clone(), day);
        }
        s
    }
}

/// The machine's local time for `unix`: (days since 1970, `YYYY-MM-DD HH:MM:SS`).
pub fn local(unix: u64, offset: i32) -> (i64, String) {
    let t = unix as i64 + offset as i64;
    let (days, secs) = (t.div_euclid(86400), t.rem_euclid(86400));
    let (y, m, d) = phai_sys::tz::civil_from_days(days);
    (days, format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60))
}

/// One line of a site's log: when, who, what, the answer, its bytes and how long it took. The
/// target as sent, cut to 300 characters, without spaces or control characters (one line, six
/// fields, whatever was asked).
pub fn log_line(when: &str, from: &str, method: &str, target: &str, status: u16, bytes: u64, ms: u64) -> String {
    let clean = |s: &str, n: usize| -> String { s.chars().take(n).map(|c| if c.is_control() || c == ' ' { '_' } else { c }).collect() };
    format!("{when} {} {} {} {status} {bytes} {ms}ms\n", clean(from, 64), clean(method, 16), clean(target, 300))
}

/// Text for HTML.
pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

const STYLE: &str = "body{font-family:'IBM Plex Sans Thai','Noto Sans Thai',sans-serif;background:#0b1f17;color:#e8f5ee;margin:0;padding:48px 24px}main{max-width:640px;margin:auto}h1{font-size:26px;margin:0 0 6px}p{color:#9fc4b2}a{color:#6ee7b7;text-decoration:none}a:hover{text-decoration:underline}li{margin:10px 0;list-style:none}.dim{color:#7ea594;font-size:14px}";

fn page(title: &str, body: &str) -> String {
    format!("<!DOCTYPE html>\n<html lang=\"th\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title><style>{STYLE}</style></head><body><main>{body}</main></body></html>\n", esc(title))
}

/// This server's own first page when no site is its first page: its sites, and its admin pages.
pub fn welcome(server: &str, domain: &str, s: &Settings) -> String {
    let mut list = String::new();
    for site in s.sites.iter().filter(|s| s.on) {
        let href = match &site.kind {
            Kind::Names(ns) => {
                let n = &ns[0];
                if n.contains('.') {
                    format!("http://{n}/")
                } else {
                    format!("http://{n}.{domain}/")
                }
            }
            Kind::Path(p) => format!("{p}/"),
            Kind::Home => continue,
        };
        list += &format!("<li><a href=\"{}\">{}</a> <span class=\"dim\">{}</span></li>", esc(&href), esc(&site.id), esc(&href));
    }
    if list.is_empty() {
        list = "<li class=\"dim\">ยังไม่มีเว็บไซต์ เพิ่มได้ในโปรแกรม Phai Web ของเครื่องนี้</li>".into();
    }
    page(server, &format!("<h1>{}</h1><p>เว็บไซต์ในเครื่องนี้</p><ul style=\"padding:0\">{list}</ul><p class=\"dim\"><a href=\"/phai/\">หน้าจัดการเครื่อง</a></p>", esc(server)))
}

/// A short page for an answer that is not a file.
pub fn error_page(status: u16) -> String {
    let (title, said) = match status {
        400 => ("คำขอไม่ถูกต้อง", "ที่อยู่นี้มีตัวอักษรที่ใช้ไม่ได้"),
        403 => ("เปิดไม่ได้", "หน้านี้ไม่ได้เปิดให้ดู"),
        404 => ("ไม่พบหน้านี้", "ตรวจที่อยู่อีกครั้ง หรือกลับไปหน้าแรก"),
        405 => ("ทำแบบนี้ไม่ได้", "เว็บนี้ให้เปิดดูอย่างเดียว"),
        416 => ("ช่วงที่ขอเกินไฟล์", "ขอส่วนของไฟล์ที่ไม่มี"),
        502 => ("หน้าจัดการเครื่องยังไม่ตอบ", "ลองอีกครั้งในอีกครู่"),
        503 => ("เว็บนี้ปิดอยู่", "ผู้ดูแลหยุดเว็บนี้ไว้ เปิดได้ในโปรแกรม Phai Web"),
        _ => ("เกิดข้อผิดพลาด", "ลองอีกครั้งในอีกครู่"),
    };
    page(title, &format!("<h1>{title}</h1><p>{said}</p><p class=\"dim\">{status} · <a href=\"/\">หน้าแรก</a></p>"))
}

/// The first page Phai Web puts in a new site's folder.
pub fn starter_page(id: &str) -> String {
    page(id, &format!("<h1>{}</h1><p>เว็บนี้พร้อมแล้ว วางไฟล์ของเว็บแทนไฟล์ index.html นี้ในโฟลเดอร์ของมันได้เลย</p>", esc(id)))
}

// ---- changing the settings (Phai Web) ----

/// The lines of the section `[site id]`: (its first line, one past its last).
fn span(lines: &[&str], id: &str) -> Option<(usize, usize)> {
    let start = lines.iter().position(|l| section(l) == Some(id))?;
    let end = lines[start + 1..].iter().position(|l| section(l).is_some()).map(|i| start + 1 + i).unwrap_or(lines.len());
    Some((start, end))
}

fn join(lines: &[String]) -> String {
    let mut t = lines.join("\n");
    t.push('\n');
    t
}

/// `site` written in place of its section (or after the others): the comments in it kept, its
/// kind, folder and on written again; a header comment for a new file.
pub fn set_site(text: &str, site: &Site) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut body = vec![format!("[site {}]", site.id)];
    match &site.kind {
        Kind::Names(n) => body.push(format!("name = {}", n.join(" "))),
        Kind::Path(p) => body.push(format!("path = {p}")),
        Kind::Home => body.push("default = yes".into()),
    }
    body.push(format!("folder = {}", site.folder));
    if !site.on {
        body.push("on = no".into());
    }
    let mut out: Vec<String> = Vec::new();
    match span(&lines, &site.id) {
        Some((a, b)) => {
            out.extend(lines[..a].iter().map(|l| l.to_string()));
            // the section's own comments stay, after its keys
            let comments: Vec<String> = lines[a + 1..b].iter().filter(|l| l.trim().starts_with('#')).map(|l| l.to_string()).collect();
            out.extend(body);
            out.extend(comments);
            if b < lines.len() {
                out.push(String::new());
            }
            out.extend(lines[b..].iter().map(|l| l.to_string()));
        }
        None => {
            if lines.iter().all(|l| l.trim().is_empty()) {
                out.push("# Phai Web: the office's web sites (phai-web serve; docs/web.md)".into());
            } else {
                out.extend(lines.iter().map(|l| l.to_string()));
                while out.last().is_some_and(|l| l.trim().is_empty()) {
                    out.pop();
                }
            }
            out.push(String::new());
            out.extend(body);
        }
    }
    // never two empty lines in a row where a section was
    out.dedup_by(|a, b| a.trim().is_empty() && b.trim().is_empty());
    join(&out)
}

/// The text without the section `[site id]`.
pub fn remove_site(text: &str, id: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let Some((a, b)) = span(&lines, id) else { return text.to_string() };
    let mut out: Vec<String> = lines[..a].iter().chain(lines[b..].iter()).map(|l| l.to_string()).collect();
    out.dedup_by(|a, b| a.trim().is_empty() && b.trim().is_empty());
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    join(&out)
}

#[cfg(test)]
mod tests;
