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
/// The user phai-web becomes after taking its ports (made by phaid when the role is turned on):
/// its group alone may read HTTPS's key.
pub const WEB_USER: &str = "phai-web";
/// HTTPS's certificate for every site's name and this server's own (stage ว4), its key (0640,
/// root and the group `phai-web`) and the office's authority that signed it: all made by phaid.
pub const TLS_CERT: &str = "/etc/phai/tls/web.der";
pub const TLS_KEY: &str = "/etc/phai/tls/web.key";
pub const TLS_CA: &str = "/etc/phai/tls/ca.der";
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
    /// The folder whose files it answers with; empty when it passes requests on.
    pub folder: String,
    /// The program it passes every request on to (stage ว2: `127.0.0.1:3000`, `[::1]:8080`,
    /// `192.168.1.20:8080`), in place of a folder.
    pub pass: Option<String>,
    pub on: bool,
    /// HTTPS only (stage ว4, `https = only`): a request over HTTP is sent to the same address
    /// over HTTPS. Every site answers over HTTPS either way; the default answers both, since a
    /// machine that has not been told to trust the office's authority yet still opens HTTP.
    pub https_only: bool,
    /// Its `.php` files run by PHP (stage ว3, `php = yes`; a folder site only): through PHP-FPM
    /// over FastCGI, and a path that is no file goes to its `index.php` when it has one.
    pub php: bool,
}

/// Where a site may pass requests on to, written as it is kept: `ADDRESS:PORT` (IPv4),
/// `[ADDRESS]:PORT` (IPv6), with `http://` and a last `/` taken off and `localhost` read as
/// 127.0.0.1. No names: phai-web looks nothing up, so a site never waits on a name server. Not
/// this machine's port 80 (its own requests would come back to it), 443 and 8180 (phaid's), nor an
/// address that is no one machine (0.0.0.0, broadcast, multicast). `None`: not one of those.
pub fn pass_ok(v: &str) -> Option<String> {
    use std::net::{IpAddr, SocketAddr};
    let v = v.trim();
    let v = v.strip_prefix("http://").unwrap_or(v);
    let v = v.strip_suffix('/').unwrap_or(v);
    let v = match v.strip_prefix("localhost:") {
        Some(port) => format!("127.0.0.1:{port}"),
        None => v.to_string(),
    };
    let a: SocketAddr = v.parse().ok()?;
    let ip = a.ip();
    let no_one = match ip {
        IpAddr::V4(x) => x.is_unspecified() || x.is_broadcast() || x.is_multicast(),
        IpAddr::V6(x) => x.is_unspecified() || x.is_multicast(),
    };
    if a.port() == 0 || no_one || (ip.is_loopback() && [80, 443, 8180].contains(&a.port())) {
        return None;
    }
    Some(match a {
        SocketAddr::V4(x) => x.to_string(),
        SocketAddr::V6(x) => format!("[{}]:{}", x.ip(), x.port()),
    })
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
            pass: Option<String>,
            on: bool,
            https_only: bool,
            php: bool,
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
                open.push(Open { id: id.to_string(), line: n, names: None, path: None, home: false, folder: None, pass: None, on: true, https_only: false, php: false });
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
                "https" => match v.to_ascii_lowercase().as_str() {
                    "yes" => o.https_only = false,
                    "only" => o.https_only = true,
                    _ => bad(n, format!("https is yes (HTTP and HTTPS) or only (HTTP sent to HTTPS): {v}"), format!("https ต้องเป็น yes (ทั้ง http และ https) หรือ only (http พาไป https): {v}")),
                },
                "php" => match yes_no(v) {
                    Some(b) => o.php = b,
                    None => bad(n, format!("php is yes or no: {v}"), format!("php ต้องเป็น yes หรือ no: {v}")),
                },
                "pass" => match pass_ok(v) {
                    Some(a) => o.pass = Some(a),
                    None => bad(n, format!("cannot pass requests on to {v}: an address and a port, as 127.0.0.1:3000"), format!("ส่งต่อให้ {v} ไม่ได้: เขียนเป็นที่อยู่กับพอร์ต เช่น 127.0.0.1:3000 (ไม่ใช่พอร์ต 80 ของเครื่องนี้)")),
                },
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
            let (folder, pass) = match (o.folder, o.pass) {
                (Some(f), None) => (f, None),
                (None, Some(_)) if o.php => {
                    bad(o.line, format!("site {} passes requests on: php is for a folder", o.id), format!("เว็บ {} ส่งต่อให้โปรแกรม: PHP ใช้ได้กับเว็บแบบโฟลเดอร์เท่านั้น", o.id));
                    continue;
                }
                (None, Some(p)) => (String::new(), Some(p)),
                (Some(_), Some(_)) => {
                    bad(o.line, format!("site {} has both a folder and pass", o.id), format!("เว็บ {} มีได้อย่างเดียว: โฟลเดอร์ หรือส่งต่อให้โปรแกรม", o.id));
                    continue;
                }
                (None, None) => {
                    bad(o.line, format!("site {} has no folder (or pass)", o.id), format!("เว็บ {} ยังไม่มีโฟลเดอร์ หรือโปรแกรมที่ส่งต่อให้", o.id));
                    continue;
                }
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
            s.sites.push(Site { id: o.id, kind, folder, pass, on: o.on, https_only: o.https_only, php: o.php });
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

/// Where a folder asked for without its `/` is sent (301): the path as asked, still
/// percent-encoded, with one `/` before it and one after. A path that starts `//` would be a
/// Location naming another host (`//evil.example/x/` is `http://evil.example/x/`): an open
/// redirect (the audit of 2026-12-10, 11).
pub fn folder_location(path: &str) -> String {
    format!("/{}/", path.trim_start_matches('/'))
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

/// Is a PHP site on (stage ว3)? PHP-FPM runs only then (phaid looks; docs/web.md).
pub fn wants_php(s: &Settings) -> bool {
    s.sites.iter().any(|x| x.on && x.php)
}

/// Where a request that came over HTTP goes over HTTPS (stage ว4): the name it was sent to
/// (without the port HTTP had: HTTPS is 443), else this server's name, then the same target.
/// A Host field that is not a name or an address is not repeated (it could make the answer send
/// the asker anywhere): this server's name then.
pub fn https_location(host: Option<&str>, server: &str, target: &str) -> String {
    let ok = |h: &str| {
        let bare = h.strip_prefix('[').and_then(|x| x.strip_suffix(']'));
        match bare {
            Some(v6) => v6.parse::<std::net::Ipv6Addr>().is_ok(),
            None => name_ok(h) || h.parse::<std::net::Ipv4Addr>().is_ok(),
        }
    };
    let h = host.filter(|h| ok(h)).unwrap_or(server);
    let t = if target.starts_with('/') { target } else { "/" };
    format!("https://{h}{t}")
}

impl Route<'_> {
    /// The site a request is for, when it is for one.
    pub fn site(&self) -> Option<&Site> {
        match self {
            Route::Pass(s, _) | Route::File(s, _) | Route::Off(s) => Some(s),
            _ => None,
        }
    }
}

/// What a request is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route<'a> {
    /// The admin pages: passed to phaid.
    Phai,
    /// A file of a site: the path inside its folder (begins with `/`).
    File(&'a Site, String),
    /// A site that passes requests on: the path below the site's own (begins with `/`).
    Pass(&'a Site, String),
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
    let on = |site: &'a Site, rest: String| match (site.on, &site.pass) {
        (false, _) => Route::Off(site),
        (true, Some(_)) => Route::Pass(site, rest),
        (true, None) => Route::File(site, rest),
    };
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

// ---- passing requests on (stage ว2) ----

/// Fields that belong to one connection, never passed on (RFC 9110 7.6.1), with those a request's
/// own Connection names; and those phai-web writes itself (the body's framing, Expect, which it
/// answers, and who asked, which only it knows).
const HOP: [&str; 10] = ["http2-settings", "connection", "keep-alive", "proxy-connection", "te", "trailer", "transfer-encoding", "upgrade", "proxy-authorization", "proxy-authenticate"];
const OWN_FIELDS: [&str; 9] = ["content-length", "expect", "x-forwarded-for", "x-forwarded-host", "x-forwarded-proto", "x-forwarded-prefix", "forwarded", "via", "host"];

/// The names a message's Connection field lists (they go no further either), in small letters.
fn connection_names(headers: &[(String, String)]) -> Vec<String> {
    headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("connection")).flat_map(|(_, v)| v.split(',')).map(|t| t.trim().to_ascii_lowercase()).filter(|t| !t.is_empty()).collect()
}

/// The one protocol a connection may change to through this server.
pub const WEBSOCKET: &str = "websocket";

/// Whether a request asks to change to WebSocket as RFC 6455 4.1 says it must: `Upgrade: websocket`
/// alone with `Connection: upgrade`, a GET of HTTP/1.1 (RFC 9110 7.8: an Upgrade in HTTP/1.0 is
/// ignored) without a body. The connection then goes on as a tunnel once the program agrees
/// ([`agreed`]). Any other Upgrade is not passed on and the request is an ordinary one: in a tunnel
/// of another protocol (h2c: HTTP/2 without TLS) the asker could send requests this server never
/// sees, to any path of the program and with an X-Forwarded-For of its own.
pub fn wants_websocket(req: &phai_http::Request) -> bool {
    let up: Vec<&str> = req.headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("upgrade")).map(|(_, v)| v.trim()).collect();
    let bare = matches!(phai_http::request_framing(req), Ok(phai_http::Framing::None | phai_http::Framing::Length(0)));
    req.method == "GET" && req.minor >= 1 && bare && matches!(up.as_slice(), [u] if u.eq_ignore_ascii_case(WEBSOCKET)) && connection_names(&req.headers).iter().any(|t| t == "upgrade")
}

/// Whether a program's 101 changes to WebSocket: it must name that one protocol (RFC 9110 7.8:
/// never one that was not asked for). Anything else is no tunnel.
pub fn agreed(headers: &[(String, String)]) -> bool {
    let up: Vec<&str> = headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("upgrade")).map(|(_, v)| v.trim()).collect();
    matches!(up.as_slice(), [u] if u.eq_ignore_ascii_case(WEBSOCKET))
}

/// A field that a program reading names as CGI does (`-` and other signs as `_`) would take for
/// one this server alone may say, or for one of the connection: `X_Forwarded_For`,
/// `Transfer_Encoding`. And Proxy, which there becomes HTTP_PROXY (httpoxy). `name` in small letters.
fn passes_for_ours(name: &str) -> bool {
    let plain: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    name == "proxy" || (plain != name && (HOP.contains(&plain.as_str()) || OWN_FIELDS.contains(&plain.as_str())))
}

/// This server's own mark in Via: a request that already carries it has come round (508).
pub fn via_mark(server: &str) -> String {
    format!("1.1 {server} (Phai Web)")
}

/// Bytes of a path made safe for a request line: what is not unreserved, a sub-delimiter, `:`,
/// `@` or `/` percent-encoded (RFC 3986 3.3).
fn encode_path(p: &str) -> String {
    let mut out = String::new();
    for b in p.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/".contains(&b) {
            out.push(b as char);
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

/// The target asked of the program: the request's own (its encoding kept), without the site's
/// path for a path site (`/desk/api?x` → `/api?x`; the program is told it in X-Forwarded-Prefix).
pub fn pass_target(site: &Site, path: &str, query: &str, rest: &str) -> String {
    let p = match &site.kind {
        Kind::Path(sp) => match path.strip_prefix(sp.as_str()).filter(|r| r.starts_with('/')) {
            Some(r) => r.to_string(),
            // the site's path was sent percent-encoded: the cleaned path below it, encoded again
            None => encode_path(rest),
        },
        _ => path.to_string(),
    };
    let p = if p.starts_with('/') { p } else { format!("/{p}") };
    if query.is_empty() {
        p
    } else {
        format!("{p}?{query}")
    }
}

/// The head of a request passed on to a site's program: its method and target, its fields
/// without those of this connection, Host as it was asked (the program's own links and checks of
/// Origin need it), who asked (X-Forwarded-For/-Host/-Proto, Forwarded of RFC 7239: those the
/// asker sent are dropped, it could say anything), the site's path (X-Forwarded-Prefix), Via with
/// this server's mark, the body's framing, and the change to WebSocket when `websocket`
/// ([`wants_websocket`]). `Err(508)`: the request has passed here before,
/// or through more than eight such servers (a loop of sites passing to each other).
#[allow(clippy::too_many_arguments)]
pub fn pass_head(method: &str, target: &str, headers: &[(String, String)], peer: &str, host: Option<&str>, site: &Site, server: &str, body: phai_http::Framing, https: bool, websocket: bool) -> Result<String, u16> {
    let vias: Vec<String> = headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("via")).flat_map(|(_, v)| v.split(',')).map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
    let mark = via_mark(server);
    if vias.iter().any(|v| *v == mark) || vias.len() >= 8 {
        return Err(508);
    }
    let named = connection_names(headers);
    let mut out = format!("{method} {target} HTTP/1.1\r\n");
    let host_field = headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("host")).map(|(_, v)| v.as_str()).unwrap_or(server);
    out += &format!("Host: {host_field}\r\n");
    for (n, v) in headers {
        let l = n.to_ascii_lowercase();
        if HOP.contains(&l.as_str()) || OWN_FIELDS.contains(&l.as_str()) || named.contains(&l) || passes_for_ours(&l) {
            continue;
        }
        out += &format!("{}: {v}\r\n", capitals(n));
    }
    let host = host.unwrap_or(server);
    let for_ = if peer.contains(':') { format!("\"[{peer}]\"") } else { peer.to_string() };
    let proto = if https { "https" } else { "http" };
    out += &format!("X-Forwarded-For: {peer}\r\nX-Forwarded-Host: {host}\r\nX-Forwarded-Proto: {proto}\r\n");
    out += &format!("Forwarded: for={for_};host=\"{}\";proto={proto}\r\n", host.replace(['"', '\\'], ""));
    if let Kind::Path(sp) = &site.kind {
        out += &format!("X-Forwarded-Prefix: {sp}\r\n");
    }
    let via = vias.into_iter().chain(std::iter::once(mark)).collect::<Vec<_>>().join(", ");
    out += &format!("Via: {via}\r\n");
    match body {
        phai_http::Framing::Length(n) => out += &format!("Content-Length: {n}\r\n"),
        phai_http::Framing::Chunked => out += "Transfer-Encoding: chunked\r\n",
        _ => {}
    }
    if websocket {
        out += &format!("Upgrade: {WEBSOCKET}\r\nConnection: Upgrade\r\n");
    } else {
        out += "Connection: close\r\n";
    }
    out += "\r\n";
    Ok(out)
}

/// A program's answer's fields as they go back to the asker: without those of its connection and
/// its framing (phai-web frames the body itself) and its Date (written again).
pub fn pass_back(headers: &[(String, String)]) -> Vec<(String, String)> {
    let named = connection_names(headers);
    headers
        .iter()
        .filter(|(n, _)| {
            let l = n.to_ascii_lowercase();
            !HOP.contains(&l.as_str()) && !named.contains(&l) && l != "content-length" && l != "date"
        })
        .map(|(n, v)| (capitals(n), v.clone()))
        .collect()
}

/// A field's name as names are usually written (read back in small letters: `content-type` →
/// `Content-Type`); names are the same in any case (RFC 9110 5.1), some programs are not.
fn capitals(n: &str) -> String {
    n.split('-').map(|w| w[..w.len().min(1)].to_ascii_uppercase() + &w[w.len().min(1)..]).collect::<Vec<_>>().join("-")
}

/// A short page for when a site's program does not answer as it should.
pub fn pass_error_page(status: u16, to: &str) -> String {
    let (title, said) = match status {
        502 => ("โปรแกรมของเว็บนี้ไม่ตอบ", format!("เว็บนี้ส่งต่อให้โปรแกรมที่ {} แต่โปรแกรมไม่ตอบ หรือตอบผิดแบบ ผู้ดูแลดูได้ในโปรแกรมเว็บเซิร์ฟเวอร์ไผ่", esc(to))),
        504 => ("โปรแกรมของเว็บนี้ตอบช้าเกินไป", "รอเกินหนึ่งนาทีแล้วยังไม่ได้คำตอบ ลองอีกครั้งในอีกครู่".to_string()),
        508 => ("เว็บส่งต่อวนกลับมา", "เว็บนี้ส่งต่อให้โปรแกรมที่ส่งกลับมาที่เครื่องนี้อีก ผู้ดูแลต้องแก้ที่ที่ส่งต่อในเว็บเซิร์ฟเวอร์ไผ่".to_string()),
        _ => return error_page(status),
    };
    page(title, &format!("<h1>{title}</h1><p>{said}</p><p class=\"dim\">{status} · <a href=\"/\">หน้าแรก</a></p>"))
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
        "heic" => "image/heic",
        "heif" => "image/heif",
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

/// The page of a server whose places are all held (503, [`places`]).
pub fn busy_page() -> String {
    page("เว็บนี้มีคนใช้เต็ม", "<h1>เว็บนี้มีคนใช้เต็ม</h1><p>รอสักครู่แล้วเปิดใหม่อีกครั้ง</p><p class=\"dim\">503</p>")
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
        list = "<li class=\"dim\">ยังไม่มีเว็บไซต์ เพิ่มได้ในโปรแกรมเว็บเซิร์ฟเวอร์ไผ่ของเครื่องนี้</li>".into();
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
        503 => ("เว็บนี้ปิดอยู่", "ผู้ดูแลหยุดเว็บนี้ไว้ เปิดได้ในโปรแกรมเว็บเซิร์ฟเวอร์ไผ่"),
        _ => ("เกิดข้อผิดพลาด", "ลองอีกครั้งในอีกครู่"),
    };
    page(title, &format!("<h1>{title}</h1><p>{said}</p><p class=\"dim\">{status} · <a href=\"/\">หน้าแรก</a></p>"))
}

/// The page of a PHP site's request that PHP could not answer (stage ว3).
pub fn php_error_page(status: u16) -> String {
    let (title, said) = match status {
        411 => ("ต้องบอกขนาดของข้อมูล", "ส่งข้อมูลมาพร้อมขนาดของมัน (Content-Length)"),
        502 => ("PHP ตอบไม่ถูกต้อง", "ผู้ดูแลดูบันทึกของ phai-web ได้ใน /var/log/phai-web.log"),
        503 => ("PHP ยังไม่พร้อม", "PHP ยังไม่ทำงานหรือมีงานเต็ม ลองอีกครั้งในอีกครู่"),
        504 => ("PHP ตอบช้าเกินไป", "หน้านี้ใช้เวลานานเกินห้านาที"),
        _ => return error_page(status),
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
    match &site.pass {
        Some(p) => body.push(format!("pass = {p}")),
        None => body.push(format!("folder = {}", site.folder)),
    }
    if !site.on {
        body.push("on = no".into());
    }
    if site.php {
        body.push("php = yes".into());
    }
    if site.https_only {
        body.push("https = only".into());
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

pub mod fastcgi;
pub mod places;

#[cfg(test)]
mod tests;
