//! Phai Server's admin pages at `/phai/` (docs/admin.md): plain HTML in Thai, no JavaScript, for
//! any phone. [`Admin::handle`] turns a request into a page; the work behind the pages (the
//! machine's status, backups, the installer, power) is a [`Work`] that `phaid` gives, so every
//! page and every rule here is tested with a stand-in.

use phai_http::{Request, Response};
use phai_json::Value;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Mutex;
use std::time::Duration;

/// ทางเข้าออฟฟิศ, Phai VPN's gate page (gate.phf), answered by phai-vpn inside the tunnel
pub mod gate;
pub mod ca;
mod ca_ui;
mod gate_ui;
mod grove;
mod icons;
pub mod thanks;
mod look;
mod backup;
#[allow(clippy::single_match)] // Studio writes a one-button form's click as a match
mod backup_ui;
mod confirm_ui;
mod install;
#[allow(clippy::single_match)] // Studio writes a one-button form's click as a match
mod install_ui;
mod login;
mod login_ui;
mod two_step;
mod spare;
mod spare_ui;
mod two_step_ui;
mod power;
mod power_ui;
mod progress;
#[allow(clippy::single_match)] // Studio writes a one-button form's click as a match
mod progress_ui;
mod recover;
mod status;
#[allow(clippy::single_match)] // Studio writes a one-button form's click as a match
mod status_ui;
mod message_ui;
pub mod people_ui;
mod recover_ui;
mod shares_ui;
mod ssh;
mod ssh_ui;
pub use icons::{icon, FAVICON_SVG};
pub use look::STYLE;

/// The 3D layer of the look (WebGL; the pages work without it).
pub const GLASS_JS: &str = include_str!("glass.js");

/// The machine now, for the status page.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub machine: phai_sys::Machine,
    pub phaid_rss_kib: u64,
    /// The disk Phai Server is installed on, or `None` when it runs from the CD.
    pub installed_on: Option<String>,
}

/// A backup file in the backup folder.
#[derive(Debug, Clone, PartialEq)]
pub struct BackupFile {
    pub name: String,
    pub bytes: u64,
}

/// A backup just made.
#[derive(Debug, Clone, PartialEq)]
pub struct BackupDone {
    pub name: String,
    pub files: u64,
    pub bytes: u64,
    pub ms: u64,
}

/// The person the installer makes (programs run as them, not as root), asked after the disk and
/// this machine, as the screen's installer asks on both editions.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Person {
    pub full_name: String,
    pub login: String,
    /// as typed: `phaid` makes its hash and lets it go
    pub password: String,
}

/// The password never printed, not even in a test's failure.
impl std::fmt::Debug for Person {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Person").field("full_name", &self.full_name).field("login", &self.login).field("password", &"(hidden)").finish()
    }
}

/// A disk Phai Server could be installed on.
#[derive(Debug, Clone, PartialEq)]
pub struct Disk {
    /// `/dev/sda`
    pub path: String,
    pub bytes: u64,
    pub model: String,
}

/// How an install is going (from `phai-install disk`'s output, [`parse_install_log`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub step: usize,
    pub steps: usize,
    /// `None` while it runs; `Some(Ok(seconds))` when it finished, `Some(Err(()))` when it stopped.
    pub finished: Option<Result<u64, ()>>,
}

/// Restart or shut down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    Restart,
    ShutDown,
}

/// Someone whose own name and password were right (docs/admin.md 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signed {
    pub login: String,
    pub display: String,
    /// In the office's ผู้ดูแลออฟฟิศ (group `admins`), or one of this machine's own owners (group
    /// `wheel`, as the installer makes its person): the only people the pages let in.
    pub admin: bool,
}

/// Why a name and password were refused. A name that is not there and a wrong password are the
/// same answer, so a guesser learns no names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    Wrong,
    /// The password was right, but the account is turned off or has expired.
    Off,
    /// Too many wrong passwords for this name just now (phaid counts them for each name, with
    /// the Desktops' sign-ins).
    TooFast,
}

impl Refused {
    pub fn thai(self) -> &'static str {
        match self {
            Refused::Wrong => "ชื่อหรือรหัสผ่านไม่ถูกต้อง",
            Refused::Off => "บัญชีนี้ถูกปิดอยู่",
            Refused::TooFast => "ลองผิดหลายครั้งเกินไป รอสักครู่แล้วลองใหม่",
        }
    }
}

/// What the pages ask of the machine. Errors are English, for the log; the pages say in Thai.
pub trait Work: Send + Sync {
    fn status(&self) -> Result<Status, String>;
    fn backups(&self) -> Vec<BackupFile>;
    fn backup(&self) -> Result<BackupDone, String>;
    /// Whether the backups have a recovery key (docs/backup-format.md 6.1); None: not known.
    fn backup_recovery(&self) -> Option<bool> {
        None
    }
    fn disks(&self) -> Vec<Disk>;
    fn start_install(&self, disk: &str, hostname: &str, person: &Person) -> Result<(), String>;
    fn install_progress(&self) -> Option<Progress>;
    fn power(&self, what: Power) -> Result<(), String>;
    /// `apk list --installed`'s text, for the thanks page.
    fn packages(&self) -> String;
    /// The office's authority (DER), for /phai/ca (blueprint 10.3 บร3); None where there is none.
    fn ca(&self) -> Option<Vec<u8>> {
        None
    }
    /// Whether the pages are served over HTTPS too (phaid: unless /etc/phai/no-https): the status
    /// page's address and its QR are then https:// (the owner, 2026-12-21).
    fn https(&self) -> bool {
        false
    }
    /// The authority's revocation list (DER), for /phai/ca.crl (บร4).
    fn crl(&self) -> Option<Vec<u8>> {
        None
    }
    /// บร5ข: while the office prepares to move to a new authority, the one that still signs (the
    /// page then gives the new one from `ca`, and Apple's profile carries both).
    fn ca_still(&self) -> Option<Vec<u8>> {
        None
    }
    /// 16 bytes from the kernel's random source.
    fn random(&self) -> [u8; 16];
    /// The 1 s of a PIN try (docs/admin.md 3); a test does not wait.
    fn pause(&self, d: Duration);
    fn log(&self, line: &str);
    /// The office's directory as `phaid`'s `dir-show` gives it (docs/ipc.md 5).
    fn directory(&self) -> Result<phai_json::Value, String> {
        Err("no directory here".into())
    }
    /// One change (a change's JSON, docs/directory.md) by `by`: what was done, or why not
    /// (`refused (English) | Thai`).
    fn directory_change(&self, _change: &str, _by: &str) -> Result<String, String> {
        Err("no directory here".into())
    }
    /// เพิ่มบริการ's roles as `phaid`'s `services` gives them (docs/ipc.md 5).
    fn services(&self) -> Result<phai_json::Value, String> {
        Err("no services here".into())
    }
    /// A role (`files`) turned on or off, as `service-on` / `service-off` do.
    fn service_switch(&self, _name: &str, _on: bool) -> Result<(), String> {
        Err("no services here".into())
    }
    /// Checks a name and password: the office's directory first, then this machine's own people.
    fn sign_in(&self, _login: &str, _password: &str) -> Result<Signed, Refused> {
        Err(Refused::Wrong)
    }
    /// The people who may run the pages now, (login, shown name): the office's admins who are
    /// turned on, and this machine's owners.
    fn admins(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    /// The second step of `login` (docs/decisions.md 2026-12-16): its TOTP secret and the step used last (a code
    /// counts once); None: not set up yet.
    fn two_step(&self, _login: &str) -> Option<(Vec<u8>, Option<u64>)> {
        None
    }
    /// Keeps `login`'s second step: its secret and the step used last; None clears it (set up again at the next
    /// sign-in: a new password with the PIN does this, for a lost phone).
    fn two_step_keep(&self, _login: &str, _kept: Option<(&[u8], u64)>) -> Result<(), String> {
        Err("no accounts here".into())
    }
    /// `typed` as `login`'s code: the phone's, or a recovery code; either counts once and is kept as used first.
    fn code(&self, _login: &str, _typed: &str, _now: u64) -> Result<phai_second::Was, String> {
        Err("no accounts here".into())
    }
    /// How many recovery codes `login` has left; None: never given any.
    fn spares_left(&self, _login: &str) -> Option<usize> {
        None
    }
    /// Keeps `login`'s new recovery codes (their tags alone).
    fn spares_keep(&self, _login: &str, _codes: &[String]) -> Result<(), String> {
        Err("no accounts here".into())
    }
    /// A new password for one of [`Work::admins`], set at the machine with the PIN.
    fn reset_password(&self, _login: &str, _password: &str) -> Result<(), String> {
        Err("no accounts here".into())
    }
    /// Whether `ip` is in the office (docs/admin.md 1): [`office_address`], and on a phai machine
    /// also the networks of its own links and those `/etc/phai/admin-from` adds.
    fn office(&self, ip: IpAddr) -> bool {
        office_address(ip)
    }
    /// SSH access (docs/ssh-access.md): phaid's `ssh-*` command `cmd` for the admin `login` the pages
    /// signed in (and asked again for their password, when it lets someone in): its answer, or why not
    /// (`refused (English) | Thai`).
    fn ssh(&self, _cmd: &str, _login: &str, _args: Vec<(String, phai_json::Value)>) -> Result<phai_json::Value, String> {
        Err("no SSH access here".into())
    }
    /// The admin pages' PHS site (docs/admin.md 6): `ask` passed to it on this machine, its answer as it
    /// came (filtered by [`Admin`] before anyone sees it); None: no site, or it did not answer.
    fn site(&self, _ask: &SiteAsk) -> Option<Response> {
        None
    }
}

/// A request for the admin pages' site (docs/admin.md 6), as phaid passes it on: what was asked, and the
/// session phaid gave (`Phai-Session`), which the site shows phaid back on its socket for each thing it
/// asks; the site never learns who someone is from anything else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteAsk {
    pub method: String,
    /// The path and query, `/phai/dash...` as asked.
    pub target: String,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
    pub session: String,
}

/// Where the site's pages are, under phaid's own.
pub const SITE_PREFIX: &str = "/phai/dash";
/// The most a site's answer may hold.
pub const SITE_MOST: usize = 8 << 20;

/// Every answer's guard (docs/admin.md 4): its own files only, no script or style written in the page, no
/// other site may frame it (clickjacking) or be posted to; a site's pages get the same, whatever they say.
pub const GUARDS: [(&str, &str); 4] = [
    ("Content-Security-Policy", "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'"),
    ("X-Content-Type-Options", "nosniff"),
    ("X-Frame-Options", "DENY"),
    ("Referrer-Policy", "same-origin"),
];

/// The site's answer as the asker gets it: its status if a plain one (else 502), and only the fields that
/// cannot reach beyond its pages: a type of the kinds a page has, Cache-Control, a Location under
/// [`SITE_PREFIX`]. A cookie, a script's way out, a header of phaid's own: dropped.
fn from_site(got: Response) -> Response {
    let status = match got.status {
        200 | 201 | 204 | 303 | 304 | 400 | 403 | 404 | 409 | 413 | 422 | 500 | 503 => got.status,
        _ => 502,
    };
    if status == 502 {
        return Response::text(502, "the site's answer was not one phaid passes on");
    }
    let mut out = Response::new(status);
    for (n, v) in &got.headers {
        let kept = match n.to_ascii_lowercase().as_str() {
            "content-type" => {
                let t = v.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
                matches!(t.as_str(), "text/html" | "text/plain" | "text/css" | "application/json" | "image/svg+xml" | "image/png" | "image/jpeg" | "image/webp")
            }
            "cache-control" => true,
            "location" => v == SITE_PREFIX || v.starts_with(&format!("{SITE_PREFIX}/")) || v.starts_with(&format!("{SITE_PREFIX}?")),
            _ => false,
        };
        if kept && !v.contains(['\r', '\n']) {
            out = out.with(n, v);
        }
    }
    if status == 303 && out.header("location").is_none() {
        return Response::text(502, "the site sent the asker elsewhere");
    }
    out.body = got.body;
    out
}

/// The addresses of an office's own networks, whatever the machine's links: loopback, IPv4's
/// private networks (RFC 1918) and link-local (RFC 3927), IPv6's unique local (RFC 4193) and
/// link-local (RFC 4291 2.5.6). An IPv4 address written in IPv6 (`::ffff:a.b.c.d`) is the IPv4 one.
pub fn office_address(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_loopback() || a.is_private() || a.is_link_local(),
        IpAddr::V6(a) => match a.to_ipv4_mapped() {
            Some(v4) => office_address(IpAddr::V4(v4)),
            None => a.is_loopback() || a.segments()[0] & 0xfe00 == 0xfc00 || a.segments()[0] & 0xffc0 == 0xfe80,
        },
    }
}

/// The networks of `/etc/phai/admin-from` (docs/admin.md 1): one `ADDRESS/BITS` a line (a bare
/// address is that address alone), `#` to the line's end a comment. What cannot be read is said
/// (line, English) and left out; at most 256 networks are kept.
pub fn parse_networks(text: &str) -> (Vec<(IpAddr, u8)>, Vec<String>) {
    let (mut nets, mut bad) = (Vec::new(), Vec::new());
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (addr, bits) = line.split_once('/').map(|(a, b)| (a.trim(), Some(b.trim()))).unwrap_or((line, None));
        let Ok(ip) = addr.parse::<IpAddr>() else {
            bad.push(format!("line {}: {addr:?} is not an address", n + 1));
            continue;
        };
        let most = if ip.is_ipv4() { 32 } else { 128 };
        let bits = match bits.map(str::parse::<u8>) {
            None => most,
            Some(Ok(b)) if b <= most => b,
            Some(_) => {
                bad.push(format!("line {}: the prefix is 0 to {most}", n + 1));
                continue;
            }
        };
        if nets.len() >= 256 {
            bad.push(format!("line {}: more than 256 networks", n + 1));
            break;
        }
        nets.push((ip, bits));
    }
    (nets, bad)
}

/// Whether `ip` is in one of `nets` (an IPv4 address written in IPv6 counts as the IPv4 one).
pub fn in_networks(ip: IpAddr, nets: &[(IpAddr, u8)]) -> bool {
    let ip = match ip {
        IpAddr::V6(a) => a.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    };
    nets.iter().any(|&(net, bits)| match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(n)) => {
            let mask = if bits == 0 { 0 } else { u32::MAX << (32 - u32::from(bits.min(32))) };
            u32::from(a) & mask == u32::from(n) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(n)) => {
            let mask = if bits == 0 { 0 } else { u128::MAX << (128 - u32::from(bits.min(128))) };
            u128::from(a) & mask == u128::from(n) & mask
        }
        _ => false,
    })
}

/// Who asked: the connection's own address, or, when it came from this machine (Phai Web passing
/// `/phai/` on, docs/web.md), the one its `X-Forwarded-For` names (Phai Web drops any the asker
/// sent and writes its own). A forwarded address that cannot be read is no address
/// (`0.0.0.0`, never in the office).
pub fn asker(peer: IpAddr, req: &Request) -> IpAddr {
    if !peer.is_loopback() {
        return peer;
    }
    match req.header("x-forwarded-for") {
        None => peer,
        Some(v) => {
            let last = v.rsplit(',').next().unwrap_or("").trim().trim_start_matches('[').trim_end_matches(']');
            last.parse().unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
        }
    }
}

/// How a request came to the pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    /// HTTPS (phaid's own, or through the web role's, which says so).
    Https,
    /// HTTP on a machine that has HTTPS too.
    Http,
    /// HTTP on a machine with no HTTPS (/etc/phai/no-https): nowhere to send it.
    HttpOnly,
}

/// Where a request over HTTP goes over HTTPS: the name or address it was sent to, without the
/// port HTTP had, else `server`; then the same target. A Host field that is neither a name nor an
/// address is never repeated (it could send the asker anywhere).
pub fn https_location(host: Option<&str>, server: &str, target: &str) -> String {
    let h = host.unwrap_or("").trim();
    let h = if let Some(rest) = h.strip_prefix('[') { rest.split(']').next().map(|v| format!("[{v}]")).unwrap_or_default() } else { h.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).map(|(h, _)| h).unwrap_or(h).to_string() };
    let h = h.trim_end_matches('.').to_ascii_lowercase();
    let ok = match h.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
        Some(v6) => v6.parse::<std::net::Ipv6Addr>().is_ok(),
        None => h.parse::<Ipv4Addr>().is_ok() || (!h.is_empty() && h.len() <= 253 && h.split('.').all(|l| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))),
    };
    let h = if ok { h } else if server.is_empty() { "localhost".into() } else { server.to_string() };
    let t = if target.starts_with('/') { target } else { "/phai/" };
    format!("https://{h}{t}")
}

/// A 6-digit PIN from 16 random bytes.
pub fn new_pin(random: [u8; 16]) -> String {
    let n = u64::from_le_bytes(random[..8].try_into().unwrap_or([0; 8]));
    format!("{:06}", n % 1_000_000)
}

/// docs/admin.md 3.
pub const SESSION_SECONDS: u64 = 8 * 3600;
pub const WRONG_TRIES: u32 = 10;
pub const LOCK_SECONDS: u64 = 600;
const COOKIE: &str = "phai_session";

/// The most sessions kept at once: the oldest goes when another begins.
pub const MAX_SESSIONS: usize = 256;
/// A new password set with the PIN is at least this long.
pub const RESET_MIN: usize = 8;

/// What a session may do.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Role {
    /// An admin who signed in with their own password: every page.
    Admin(String),
    /// Someone with the PIN of the machine's screen: on the CD every page (there are no accounts
    /// yet); on an installed machine only a new password for an admin, or the first admin.
    Pin,
    /// An admin whose password was right, waiting for the code of their phone (`tries` wrong ones so far).
    Code { login: String, tries: u8 },
    /// An admin whose password was right and who has no code yet: setting it up with `secret`.
    Enrol { login: String, secret: Vec<u8>, tries: u8 },
    /// An admin whose code was right and who has no recovery codes: `codes` to write down, the `ask`th typed back.
    Spare { login: String, codes: Vec<String>, ask: usize },
}

impl Role {
    /// The admin it is about, if any.
    fn login(&self) -> Option<&str> {
        match self {
            Role::Admin(l) | Role::Code { login: l, .. } | Role::Enrol { login: l, .. } | Role::Spare { login: l, .. } => Some(l),
            Role::Pin => None,
        }
    }
}

/// How long the step between a right password and a right code may take.
pub const STEP_SECONDS: u64 = 300;
/// How long writing the recovery codes down may take.
pub const SPARE_SECONDS: u64 = 1800;
/// Wrong codes before that step ends (the password is asked again).
pub const CODE_TRIES: u8 = 5;

/// How long a password typed again counts for the big things (docs/security.md 4 ข้อ 10), as on the screen.
pub const CONFIRM_SECONDS: u64 = 15 * 60;

struct State {
    pin: String,
    sessions: Vec<(String, u64, Role)>,
    /// Sessions whose admin typed their password again, and when (CONFIRM_SECONDS): forgotten when
    /// the session ends.
    confirmed: Vec<(String, u64)>,
    wrong: u32,
    locked_until: u64,
}

/// The pages, with the PIN and the sessions.
pub struct Admin<W: Work> {
    work: W,
    state: Mutex<State>,
    /// One PIN try at a time for the whole machine.
    trying: Mutex<()>,
}

/// `&<>"'` as entities.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            '\'' => out += "&#39;",
            c => out.push(c),
        }
    }
    out
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Two secrets compared whole, in the same time wherever they differ.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Bytes for people: `1.2 GB`, `350 MB`, `12 KB` (decimal, as disks are sold).
pub fn size_text(bytes: u64) -> String {
    match bytes {
        b if b >= 1_000_000_000 => format!("{:.1} GB", b as f64 / 1e9),
        b if b >= 1_000_000 => format!("{:.0} MB", b as f64 / 1e6),
        b if b >= 1_000 => format!("{:.0} KB", b as f64 / 1e3),
        b => format!("{b} ไบต์"),
    }
}

const MONTHS_TH: [&str; 12] = ["ม.ค.", "ก.พ.", "มี.ค.", "เม.ย.", "พ.ค.", "มิ.ย.", "ก.ค.", "ส.ค.", "ก.ย.", "ต.ค.", "พ.ย.", "ธ.ค."];

/// Days from 1970-01-01 to a calendar date (the inverse of `phai_http::date::civil_from_days`).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Thailand's time (UTC+7, no summer time): what the pages show, as Phai Server's default zone.
pub fn thai_time(unix: u64) -> String {
    let t = unix + 7 * 3600;
    let (y, m, d) = phai_http::date::civil_from_days((t / 86_400) as i64);
    let s = t % 86_400;
    format!("{d} {} {} {:02}:{:02}", MONTHS_TH[m as usize - 1], y + 543, s / 3600, s / 60 % 60)
}

/// When a backup was made, from its name (`phai-backup-HOST-20261201-201500[-pre-restore][-2].tar`,
/// or `.tar.sealed`,
/// the time in UTC, docs/backup-format.md), in Thailand's time, and whether it is the backup
/// made before a restore. `None` for a name not of that shape.
pub fn backup_time(name: &str) -> Option<(String, bool)> {
    let stem = name.strip_suffix(".tar.sealed").or_else(|| name.strip_suffix(".tar"))?;
    let b = stem.as_bytes();
    // the last "-YYYYMMDD-HHMMSS"
    let at = (0..b.len().saturating_sub(15)).rev().find(|&i| {
        b[i] == b'-' && b[i + 9] == b'-' && b[i + 1..i + 9].iter().all(u8::is_ascii_digit) && b[i + 10..i + 16].iter().all(u8::is_ascii_digit)
    })?;
    let num = |from: usize, len: usize| stem[from..from + len].parse::<u32>().ok();
    let (y, mo, d) = (num(at + 1, 4)?, num(at + 5, 2)?, num(at + 7, 2)?);
    let (h, mi, sec) = (num(at + 10, 2)?, num(at + 12, 2)?, num(at + 14, 2)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let unix = days_from_civil(y as i64, mo, d) * 86_400 + (h * 3600 + mi * 60 + sec) as i64;
    let before_restore = stem[at + 16..].starts_with("-pre-restore");
    Some((thai_time(unix.max(0) as u64), before_restore))
}

/// How far `phai-install disk` has got: its `[k/n] ...` lines, and its last line when it ended
/// (`exited`: `Some(true)` with success).
pub fn parse_install_log(text: &str, exited: Option<bool>) -> Progress {
    let mut p = Progress { step: 0, steps: 0, finished: None };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix('[') {
            if let Some((k, rest)) = rest.split_once('/') {
                if let Some((n, _)) = rest.split_once(']') {
                    if let (Ok(k), Ok(n)) = (k.parse(), n.parse()) {
                        p.step = k;
                        p.steps = n;
                    }
                }
            }
        }
    }
    p.finished = match exited {
        None => None,
        Some(false) => Some(Err(())),
        Some(true) => {
            // "Phai Server 0.1.0 is on /dev/sda (1 min 14 s). ..."
            let secs = text.lines().rev().find(|l| l.contains(" is on ")).and_then(|l| {
                let inside = l.split_once('(')?.1.split_once(')')?.0;
                let mut total = 0u64;
                let words: Vec<&str> = inside.split_whitespace().collect();
                for pair in words.chunks(2) {
                    let n: u64 = pair.first()?.parse().ok()?;
                    total += if pair.get(1) == Some(&"min") { n * 60 } else { n };
                }
                Some(total)
            });
            Some(Ok(secs.unwrap_or(0)))
        }
    };
    p
}

/// A host name the installer accepts: letters, digits and `-`, 1 to 63, not starting or ending
/// with `-` (RFC 1123 2.1).
pub fn good_hostname(s: &str) -> bool {
    !s.is_empty() && s.len() <= 63 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && !s.starts_with('-') && !s.ends_with('-')
}

/// What a page needs to know about who asks.
struct Who {
    /// May do the machine's work (an admin; with the PIN on the CD).
    signed_in: bool,
    /// Signed in with the PIN on an installed machine: only /phai/recover.
    recovering: bool,
    on_cd: bool,
    /// The admin's shown name, in the header.
    name: String,
}

/// A whole page: the head, the menu, `body`; `refresh` seconds for pages that keep themselves current.
fn page(title: &str, here: &str, who: &Who, body: &str, refresh: Option<u32>) -> String {
    let mut nav = vec![("/phai/", "สถานะ", "ok"), ("/phai/ca", "ใบรับรอง", "key")];
    if who.recovering {
        nav.push(("/phai/recover", "ตั้งรหัสผ่านใหม่", "key"));
    }
    if who.signed_in {
        nav.push(("/phai/people", "ผู้ใช้และกลุ่ม", "user"));
        nav.push(("/phai/shares", "แชร์ไฟล์", "folder"));
        nav.push(("/phai/backup", "สำรองข้อมูล", "backup"));
        nav.push(("/phai/ssh", "SSH", "key"));
        if who.on_cd {
            nav.push(("/phai/install", "ติดตั้ง", "install"));
        }
        nav.push(("/phai/power", "เปิดปิดเครื่อง", "power"));
    }
    let mut links = String::new();
    for (href, name, ic) in nav {
        let cls = if href == here { " class=\"here\"" } else { "" };
        links += &format!("<a href=\"{href}\"{cls} title=\"{name}\">{}<span>{name}</span></a>", icon(ic, 22));
    }
    let sign = if who.signed_in || who.recovering {
        // the button's words on one line, a phone's too: who is signed in is its tooltip, not its words
        let name = if who.name.is_empty() { String::new() } else { format!(" title=\"เข้าระบบอยู่ในชื่อ {}\"", escape(&who.name)) };
        format!("<form method=\"post\" action=\"/phai/logout\" class=\"sign\"><button{name}>{}ออกจากระบบ</button></form>", icon("close", 16))
    } else {
        format!("<a href=\"/phai/login\" class=\"sign{}\">{}เข้าสู่ระบบ</a>", if here == "/phai/login" { " here" } else { "" }, icon("key", 16))
    };
    let meta = refresh.map(|s| format!("<meta http-equiv=\"refresh\" content=\"{s}\">")).unwrap_or_default();
    format!(
        "<!DOCTYPE html>\n<html lang=\"th\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">{meta}\
<title>{t}</title><link rel=\"icon\" href=\"/phai/favicon.svg\" type=\"image/svg+xml\"><link rel=\"icon\" href=\"/phai/icon-32.png\" sizes=\"32x32\">\
<link rel=\"apple-touch-icon\" href=\"/phai/icon-180.png\"><meta name=\"theme-color\" content=\"#000000\"><link rel=\"stylesheet\" href=\"/phai/style.css?v={v}\"></head>\
<body><div class=\"sky\" aria-hidden=\"true\"></div><header><a class=\"brand\" href=\"/phai/\"><img src=\"/phai/favicon.svg\" alt=\"\" width=\"30\" height=\"30\"><b>เซิร์ฟเวอร์ไผ่</b></a>{sign}</header><nav>{links}</nav><main>{body}</main><script src=\"/phai/glass.js?v={v}\" defer></script></body></html>\n",
        t = escape(title),
        v = look_version()
    )
}

/// A short hash of the stylesheet and the 3D layer, in their links, so a phone takes the new ones
/// at once after an update (they are cached for an hour).
fn look_version() -> String {
    let mut h: u32 = 0x811c_9dc5;
    for b in STYLE.bytes().chain(GLASS_JS.bytes()) {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    format!("{h:08x}")
}

/// The answer to an address outside the office (docs/admin.md 1).
fn outside_body() -> String {
    done_body("หน้าจัดการเครื่องเปิดได้จากเครือข่ายในออฟฟิศเท่านั้น")
}

/// Thai for what went wrong with a backup (the English goes to the log).
fn backup_failed(e: &str) -> String {
    let why = if e.starts_with("busy") {
        "กำลังสำรองหรือกู้คืนอยู่แล้ว รอให้เสร็จก่อน"
    } else if e.contains("not enough room") || e.contains("is full") {
        "ที่ว่างในดิสก์ไม่พอ ไม่ได้เขียนอะไรไว้"
    } else {
        "สำรองไม่สำเร็จ ดูรายละเอียดได้ใน /var/log/phaid.log"
    };
    why.to_string()
}

/// A page of one message: the form message.phf (Studio's), its words `text`.
fn done_body(text: &str) -> String {
    let mut live = message_ui::FORM.live();
    live.set_text("words", text);
    phai_surface::html::page_with_icons(&message_ui::FORM, &live, "", &[], |n| icons::icon(n, 20))
}

impl<W: Work> Admin<W> {
    pub fn new(work: W, pin: String) -> Admin<W> {
        Admin { work, state: Mutex::new(State { pin, sessions: Vec::new(), confirmed: Vec::new(), wrong: 0, locked_until: 0 }), trying: Mutex::new(()) }
    }

    pub fn work(&self) -> &W {
        &self.work
    }

    /// The session's role, if the cookie names one still alive. An admin's session ends at once
    /// when they are no longer an admin (taken out of the group, turned off, removed).
    fn session(&self, req: &Request, now: u64) -> Option<Role> {
        let token = req.cookie(COOKIE)?;
        let role = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.sessions.retain(|(_, until, _)| *until > now);
            st.sessions.iter().find(|(t, _, _)| same(t, &token)).map(|(_, _, r)| r.clone())?
        };
        if let Some(login) = role.login() {
            if !self.work.admins().iter().any(|(l, _)| l == login) {
                self.work.log(&format!("phaid: {login} is no longer an admin; their session on the pages ended"));
                self.end(&token);
                return None;
            }
        }
        Some(role)
    }

    /// The admin a session token belongs to (login, the name shown), when it is a whole one: the password and
    /// the phone's code both given, still alive, the person still an admin. phaid's socket for the site asks
    /// this before each answer (docs/admin.md 6); a half session (the code not yet given) or the PIN's is none.
    pub fn admin_of(&self, token: &str, now: u64) -> Option<(String, String)> {
        if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let login = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.sessions.retain(|(_, until, _)| *until > now);
            match st.sessions.iter().find(|(t, _, _)| same(t, token)).map(|(_, _, r)| r.clone())? {
                Role::Admin(l) => l,
                _ => return None,
            }
        };
        match self.work.admins().into_iter().find(|(l, _)| *l == login) {
            Some((l, d)) => Some((l, d)),
            None => {
                self.work.log(&format!("phaid: {login} is no longer an admin; their session on the pages ended"));
                self.end(token);
                None
            }
        }
    }

    /// A new session for `role`: its token.
    fn begin(&self, role: Role, now: u64) -> String {
        self.begin_for(role, now, SESSION_SECONDS)
    }

    /// A new session for `role` lasting `secs`.
    fn begin_for(&self, role: Role, now: u64, secs: u64) -> String {
        let token = hex(&self.work.random());
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.sessions.retain(|(_, until, _)| *until > now);
        if st.sessions.len() >= MAX_SESSIONS {
            st.sessions.remove(0);
        }
        st.sessions.push((token.clone(), now + secs, role));
        token
    }

    /// The session `token` given `role` (a wrong code counted), its time unchanged.
    fn set_role(&self, token: &str, role: Role) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = st.sessions.iter_mut().find(|(t, _, _)| same(t, token)) {
            s.2 = role;
        }
    }

    /// The step after a right password: the code's page when `login` has one, else setting one up (its secret, 20
    /// bytes from the kernel). The session's token, and where to go.
    fn after_password(&self, login: String, now: u64) -> (String, &'static str) {
        if self.work.two_step(&login).is_some() {
            (self.begin_for(Role::Code { login, tries: 0 }, now, STEP_SECONDS), "/phai/login")
        } else {
            (self.enrol(login, now), "/phai/two-step")
        }
    }

    /// A session of `login`, whose password was right, setting the phone up with a new secret (20 bytes from the kernel).
    fn enrol(&self, login: String, now: u64) -> String {
        let mut secret = self.work.random().to_vec();
        secret.extend_from_slice(&self.work.random()[..4]);
        self.begin_for(Role::Enrol { login, secret, tries: 0 }, now, STEP_SECONDS)
    }

    /// The code was right: every page, or first the recovery codes when `login` has none.
    fn after_code(&self, login: String, now: u64) -> (String, &'static str) {
        if self.work.spares_left(&login).is_some_and(|n| n > 0) {
            return (self.begin(Role::Admin(login), now), "/phai/");
        }
        let rnd: Vec<u8> = (0..6).flat_map(|_| self.work.random()).collect();
        let ask = usize::from(self.work.random()[8]) % phai_second::spare::MANY;
        (self.begin_for(Role::Spare { login, codes: phai_second::spare::codes(&rnd), ask }, now, SPARE_SECONDS), "/phai/spare")
    }

    /// A code typed in session `token` (`role`, Code or Enrol): one try at a time for the whole machine, each 1 s; a
    /// right one counted once (kept as used) and the admin's session begun (its token, and where to go); a
    /// recovery code leads to setting up the new phone; a wrong one counted, the step ended at [`CODE_TRIES`] (Err's
    /// bool: ended).
    fn try_code(&self, token: &str, role: Role, typed: &str, now: u64) -> Result<(String, &'static str), (bool, String)> {
        let _one = self.trying.lock().unwrap_or_else(|e| e.into_inner());
        self.work.pause(Duration::from_secs(1));
        // kept as used before anyone is let in: a code that cannot be kept could be used again
        let (login, tries, was) = match &role {
            Role::Code { login, tries } => match self.work.two_step(login) {
                Some(_) => (login.clone(), *tries, self.work.code(login, typed, now)),
                None => return Err((true, "ยังไม่ได้ตั้งรหัส 6 หลัก เข้าสู่ระบบใหม่อีกครั้ง".into())),
            },
            Role::Enrol { login, secret, tries } => {
                let was = match phai_crypto::otp::check(secret, typed, now, None) {
                    Some(step) => self.work.two_step_keep(login, Some((secret, step))).map(|_| phai_second::Was::Phone),
                    None => Ok(phai_second::Was::Wrong),
                };
                (login.clone(), *tries, was)
            }
            _ => return Err((true, "ต้องเข้าสู่ระบบก่อน".into())),
        };
        match was {
            Err(e) => {
                self.work.log(&format!("phaid: the second step of {login} could not be kept: {e}"));
                return Err((false, "บันทึกรหัส 6 หลักไม่สำเร็จ ดูรายละเอียดได้ใน /var/log/phaid.log".into()));
            }
            Ok(phai_second::Was::Phone) => {
                self.end(token);
                let set_up = matches!(role, Role::Enrol { .. });
                self.work.log(&format!("phaid: {login} signed in to the admin pages{}", if set_up { " (the second step set up)" } else { "" }));
                return Ok(self.after_code(login, now));
            }
            // the phone is lost: the old one's codes are right until the new one is set up in its place
            Ok(phai_second::Was::Spare(left)) => {
                self.end(token);
                self.work.log(&format!("phaid: {login} used a recovery code in place of the phone ({left} left); the new phone is set up"));
                return Ok((self.enrol(login, now), "/phai/two-step"));
            }
            // the phone's codes rest a while: the step goes on, nothing counted
            Ok(phai_second::Was::Wait(s)) => return Err((false, phai_second::wait_words(s))),
            Ok(phai_second::Was::Wrong) => {}
        }
        let tries = tries.saturating_add(1);
        if tries >= CODE_TRIES {
            self.end(token);
            self.work.log(&format!("phaid: {CODE_TRIES} wrong codes for {login}; the password is asked again"));
            return Err((true, format!("ใส่รหัสผิด {CODE_TRIES} ครั้ง เข้าสู่ระบบใหม่ด้วยรหัสผ่าน")));
        }
        self.set_role(token, match role {
            Role::Code { login, .. } => Role::Code { login, tries },
            Role::Enrol { login, secret, .. } => Role::Enrol { login, secret, tries },
            r => r,
        });
        Err((false, "รหัสไม่ถูกต้อง หรือหมดเวลาแล้ว ดูรหัสใหม่ในแอปแล้วลองอีกครั้ง".into()))
    }

    /// The PIN alone does not pass the second key (docs/phai-security-draft.md 10): who stands at the machine shows the phone's
    /// code or a recovery code of `login` too. True: the phone is lost, to be set up again. A person with neither
    /// set up yet, or whose phone was set up before there were recovery codes, has nothing on paper to show: the PIN
    /// is enough, until their next sign-in gives them the codes.
    fn by_paper(&self, login: &str, typed: &str, now: u64) -> Result<bool, String> {
        let (phone, spares) = (self.work.two_step(login).is_some(), self.work.spares_left(login));
        if !phone && spares.is_none() || typed.trim().is_empty() && spares.is_none() {
            return Ok(true);
        }
        let _one = self.trying.lock().unwrap_or_else(|e| e.into_inner());
        self.work.pause(Duration::from_secs(1));
        match self.work.code(login, typed, now) {
            Ok(phai_second::Was::Phone) => Ok(false),
            Ok(phai_second::Was::Spare(left)) => {
                self.work.log(&format!("phaid: {login} used a recovery code at the machine ({left} left)"));
                Ok(true)
            }
            Ok(phai_second::Was::Wait(s)) => Err(phai_second::wait_words(s)),
            Ok(phai_second::Was::Wrong) => {
                self.work.log(&format!("phaid: a new password for {login} refused: no right recovery code or phone's code with the PIN"));
                Err("ต้องใส่รหัสกู้คืนที่จดไว้หนึ่งชุด หรือเลข 6 หลักจากมือถือของผู้ดูแลคนนี้".into())
            }
            Err(e) => {
                self.work.log(&format!("phaid: the second key of {login} could not be kept: {e}"));
                Err("บันทึกรหัสไม่สำเร็จ ดูรายละเอียดได้ใน /var/log/phaid.log".into())
            }
        }
    }

    fn end(&self, token: &str) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.sessions.retain(|(t, _, _)| !same(t, token));
        st.confirmed.retain(|(t, _)| !same(t, token));
    }

    /// `login`'s own password typed again, right, and they are still an admin: one try at a time for the
    /// whole machine, each 1 s, as signing in.
    fn recheck(&self, login: &str, password: &str) -> bool {
        let _one = self.trying.lock().unwrap_or_else(|e| e.into_inner());
        self.work.pause(Duration::from_secs(1));
        let right = !login.is_empty() && password.len() <= 1024 && self.work.sign_in(login, password).is_ok_and(|s| s.admin && s.login == login);
        if !right {
            self.work.log(&format!("phaid: {login}'s password asked again was wrong"));
        }
        right
    }

    /// The session `token`'s admin typed their password again less than 15 minutes ago.
    fn confirmed(&self, token: &str, now: u64) -> bool {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.confirmed.retain(|(_, at)| now < at + CONFIRM_SECONDS);
        st.confirmed.iter().any(|(t, _)| same(t, token))
    }

    /// The session `token`'s admin just typed their password again, and it was right.
    fn confirm(&self, token: &str, now: u64) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.confirmed.retain(|(t, at)| !same(t, token) && now < at + CONFIRM_SECONDS);
        if st.confirmed.len() >= MAX_SESSIONS {
            st.confirmed.remove(0);
        }
        st.confirmed.push((token.to_string(), now));
    }

    /// Checks an admin's name and password (docs/admin.md 3): one try at a time for the whole
    /// machine, each taking 1 s; the count of wrong ones for each name is phaid's.
    fn try_password(&self, login: &str, password: &str) -> Result<String, String> {
        let _one = self.trying.lock().unwrap_or_else(|e| e.into_inner());
        self.work.pause(Duration::from_secs(1));
        let login = phai_sys::login::typed(login).unwrap_or_default();
        if password.is_empty() || password.len() > 1024 {
            return Err(Refused::Wrong.thai().into());
        }
        // a name that is nobody's goes on too: it takes as long to refuse as a wrong password
        match self.work.sign_in(&login, password) {
            Ok(s) if s.admin => {
                self.work.log(&format!("phaid: {login}'s password was right; the second step is asked"));
                Ok(s.login)
            }
            Ok(_) => {
                self.work.log(&format!("phaid: {login} is not an admin; not let in to the admin pages"));
                Err("บัญชีนี้ไม่ได้เป็นผู้ดูแลเครื่องนี้".into())
            }
            Err(r) => Err(r.thai().into()),
        }
    }

    /// A POST from a page on another host (docs/admin.md 4).
    fn foreign(req: &Request) -> bool {
        match (req.header("origin"), req.header("host")) {
            (Some(origin), Some(host)) => {
                let o = origin.split_once("://").map(|(_, rest)| rest).unwrap_or(origin);
                !o.eq_ignore_ascii_case(host)
            }
            (Some(_), None) => true,
            _ => false,
        }
    }

    /// Checks a PIN (docs/admin.md 3): the session token when right, the Thai reason when not.
    fn try_pin(&self, pin: &str, now: u64) -> Result<String, String> {
        let _one = self.trying.lock().unwrap_or_else(|e| e.into_inner());
        {
            let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.locked_until > now {
                let mins = (st.locked_until - now).div_ceil(60);
                return Err(format!("ใส่ PIN ผิดหลายครั้ง ปิดการเข้าสู่ระบบไว้ อีก {mins} นาทีลองใหม่ได้"));
            }
        }
        self.work.pause(Duration::from_secs(1));
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let right = same(pin, &st.pin);
        if !right {
            st.wrong += 1;
            if st.wrong >= WRONG_TRIES {
                st.wrong = 0;
                st.locked_until = now + LOCK_SECONDS;
                self.work.log("phaid: 10 wrong PINs in a row; signing in is closed for 10 minutes");
                return Err("ใส่ PIN ผิดหลายครั้ง ปิดการเข้าสู่ระบบไว้ 10 นาที".into());
            }
            return Err("PIN ไม่ถูกต้อง".into());
        }
        st.wrong = 0;
        drop(st);
        self.work.log("phaid: the PIN was used on the admin pages");
        Ok(self.begin(Role::Pin, now))
    }

    /// The machine's own name for the addresses people type (the Host header's name, without a
    /// port or `.local`, when phaid cannot say).
    fn machine_name(&self, host: &str) -> String {
        self.work.status().map(|s| s.machine.hostname).ok().filter(|h| good_hostname(h)).unwrap_or_else(|| host.split(':').next().unwrap_or("").trim_end_matches(".local").to_string())
    }

    /// ดาวน์โหลดใบรับรองของเครื่องนี้ (status page, sign-in page): the authority's public certificate
    /// (DER), the same bytes as /phai/phai-ca.crt; never a key (Work::ca gives a certificate only).
    fn this_machine_ca(&self) -> Response {
        match self.work.ca() {
            Some(der) => Response::new(200).with("Content-Type", ca::THIS_MACHINE.0).with("Content-Disposition", &format!("attachment; filename=\"{}\"", ca::THIS_MACHINE.1)).with("Cache-Control", "no-store").body(der),
            None => Response::new(404),
        }
    }

    /// The address of `path` on this machine as people should open it: HTTPS on an installed machine
    /// that has it (the owner, 2026-12-21: the status page's QR and the line under it said http://, and
    /// HTTP only sends people on), the name as asked and checked as [`https_location`] does, without
    /// HTTP's port; HTTP on the CD (a phone installs from it before anything trusts the machine) and
    /// where HTTPS is off.
    fn here(&self, host: &str, on_cd: bool, path: &str) -> String {
        if !on_cd && self.work.https() {
            https_location(Some(host), &self.machine_name(host), path)
        } else {
            format!("http://{host}{path}")
        }
    }

    /// The answer to one request that came [`Over`] HTTP or HTTPS (docs/admin.md, decision 52,
    /// after ว4): on an installed machine a page asked over HTTP is sent to the same page over
    /// HTTPS (301 for a page, 308 for a form, which keeps its method), except the authority's
    /// certificate, which a browser needs before it trusts HTTPS; on the CD everything stays on
    /// HTTP (a phone installs from it before anything trusts the machine). Over HTTPS the session
    /// cookie is `Secure`, so it is never sent over HTTP.
    pub fn handle_over(&self, req: &Request, now: u64, from: IpAddr, over: Over) -> Response {
        // the authority and its page stay on HTTP: a phone takes it there before it trusts HTTPS
        // (with what the page itself loads: its look, its script and its pictures, nothing private)
        let for_trust = matches!(req.path.as_str(), "/phai/phai-ca.crt" | "/phai/ca.crl" | "/phai/ca" | "/phai/ca-qr.svg" | "/phai/style.css" | "/phai/glass.js" | "/phai/favicon.svg" | "/phai/grove.svg") || (req.path.starts_with("/phai/icon-") && req.path.ends_with(".png"));
        if over == Over::Http && !for_trust && !matches!(self.work.status(), Ok(Status { installed_on: None, .. })) {
            let get = req.method == "GET" || req.method == "HEAD";
            return Response::new(if get { 301 } else { 308 }).with("Location", &https_location(req.header("host"), &self.machine_name(""), &req.target));
        }
        let mut res = self.handle_from(req, now, from);
        if over == Over::Https {
            for (n, v) in res.headers.iter_mut() {
                if n.eq_ignore_ascii_case("set-cookie") && !v.contains("; Secure") {
                    v.push_str("; Secure");
                }
            }
        }
        res
    }

    /// The answer to one request at `now` (seconds since 1970), asked on this machine (tests).
    pub fn handle(&self, req: &Request, now: u64) -> Response {
        self.handle_from(req, now, IpAddr::V4(Ipv4Addr::LOCALHOST))
    }

    /// The answer to one request from `from` ([`asker`]) at `now`. Only the look's files are
    /// answered to an address outside the office (docs/admin.md 1).
    pub fn handle_from(&self, req: &Request, now: u64, from: IpAddr) -> Response {
        let mut res = self.answer(req, now, from);
        for (n, v) in GUARDS {
            res.headers.retain(|(h, _)| !h.eq_ignore_ascii_case(n));
            res.headers.push((n.to_string(), v.to_string()));
        }
        res
    }

    /// [`Admin::handle_from`]'s answer before its guards.
    fn answer(&self, req: &Request, now: u64, from: IpAddr) -> Response {
        let method = req.method.as_str();
        let path = req.path.as_str();
        let look = matches!(path, "/phai/style.css" | "/phai/glass.js" | "/phai/grove.svg" | "/phai/favicon.svg" | "/phai/logo.svg" | "/phai/icon-32.png" | "/phai/icon-180.png" | "/phai/icon-192.png");
        if !look && !self.work.office(from) {
            let who = Who { signed_in: false, recovering: false, on_cd: false, name: String::new() };
            return Response::html(403, page("ไม่อนุญาต", "", &who, &outside_body(), None));
        }
        let host = req.header("host").unwrap_or("phai.local").chars().filter(|c| c.is_ascii_graphic()).take(100).collect::<String>();
        let on_cd = matches!(self.work.status(), Ok(Status { installed_on: None, .. }));
        let role = self.session(req, now);
        // with the PIN: everything on the CD; on an installed machine only /phai/recover
        let signed_in = matches!(role, Some(Role::Admin(_))) || (role == Some(Role::Pin) && on_cd);
        let recovering = role == Some(Role::Pin) && !on_cd;
        // the password was right, the code not yet (docs/decisions.md 2026-12-16)
        let coding = matches!(role, Some(Role::Code { .. }));
        let enrolling = matches!(role, Some(Role::Enrol { .. }));
        let writing = matches!(role, Some(Role::Spare { .. }));
        let name = match &role {
            Some(Role::Admin(login)) => self.work.admins().into_iter().find(|(l, _)| l == login).map(|(l, d)| if d.is_empty() { l } else { d }).unwrap_or_default(),
            _ => String::new(),
        };
        let by = match &role {
            Some(Role::Admin(login)) => format!("{login}(page)"),
            _ => "pin(page)".to_string(),
        };
        let who = Who { signed_in, recovering, on_cd, name };
        let get = method == "GET" || method == "HEAD";
        let html = |title: &str, here: &str, body: String, refresh: Option<u32>| Response::html(200, page(title, here, &who, &body, refresh));
        if method == "POST" && Self::foreign(req) {
            return Response::html(403, page("ไม่อนุญาต", "", &who, &done_body("ไม่รับคำสั่งจากหน้าเว็บอื่น"), None));
        }
        // pages that need a session send the asker to sign in first; the PIN's session on an
        // installed machine goes to its one page
        let to_site = path == SITE_PREFIX || path.starts_with(&format!("{SITE_PREFIX}/"));
        // the site: an admin's whole session only (the PIN's on the CD is no person to show it to)
        if to_site && matches!(role, Some(Role::Admin(_))) {
            let token = req.cookie(COOKIE).unwrap_or_default();
            let ask = SiteAsk { method: method.to_string(), target: req.target.clone(), content_type: req.header("content-type").map(str::to_string), body: req.body.clone(), session: token };
            return match self.work.site(&ask) {
                Some(got) => from_site(got),
                None => Response::html(503, page("ภาพรวม", "", &who, &done_body("หน้าภาพรวมยังไม่พร้อม ลองใหม่อีกครั้งในอีกสักครู่"), None)),
            };
        }
        let needs_session = to_site || matches!(path, "/phai/people" | "/phai/shares" | "/phai/backup" | "/phai/install" | "/phai/install/progress" | "/phai/power" | "/phai/ssh");
        if needs_session && !signed_in {
            let to = if recovering {
                "/phai/recover"
            } else if enrolling {
                "/phai/two-step"
            } else if writing {
                "/phai/spare"
            } else {
                "/phai/login"
            };
            return if get { Response::see_other(to) } else { Response::html(403, page("ไม่อนุญาต", "", &who, &done_body("ต้องเข้าสู่ระบบก่อน"), None)) };
        }
        if (path == "/phai/recover" && !recovering) || (path == "/phai/logout" && role.is_none()) {
            return if get { Response::see_other("/phai/login?pin") } else { Response::html(403, page("ไม่อนุญาต", "", &who, &done_body("ต้องเข้าสู่ระบบก่อน"), None)) };
        }
        match (path, get, method) {
            ("/", true, _) | ("/phai", true, _) => Response::see_other("/phai/"),
            ("/phai/style.css", true, _) => Response::new(200).with("Content-Type", "text/css; charset=utf-8").with("Cache-Control", "max-age=3600").body(STYLE.as_bytes().to_vec()),
            ("/phai/grove.svg", true, _) => Response::new(200).with("Content-Type", "image/svg+xml").with("Cache-Control", "max-age=86400").body(grove::svg().into_bytes()),
            ("/phai/glass.js", true, _) => Response::new(200).with("Content-Type", "text/javascript; charset=utf-8").with("Cache-Control", "max-age=3600").body(GLASS_JS.as_bytes().to_vec()),
            ("/phai/favicon.svg", true, _) | ("/phai/logo.svg", true, _) => Response::new(200).with("Content-Type", "image/svg+xml").with("Cache-Control", "max-age=3600").body(FAVICON_SVG.as_bytes().to_vec()),
            ("/phai/icon-32.png", true, _) | ("/phai/icon-180.png", true, _) | ("/phai/icon-192.png", true, _) => {
                let px = path.trim_start_matches("/phai/icon-").trim_end_matches(".png").parse().unwrap_or(32);
                Response::new(200).with("Content-Type", "image/png").with("Cache-Control", "max-age=3600").body(icons::favicon_png(px))
            }
            ("/phai/ca", true, _) => html("ใบรับรองของออฟฟิศ", "/phai/ca", ca::body(self.work.ca().as_deref(), self.work.ca_still().is_some(), &host, None), None),
            ("/phai/ca", false, "POST") => match (ca::asked(&String::from_utf8_lossy(&req.body)), self.work.ca()) {
                (Some(kind), Some(der)) => {
                    let (kind_type, name, bytes) = ca::file(kind, &der, self.work.ca_still().as_deref(), &self.machine_name(""));
                    Response::new(200).with("Content-Type", kind_type).with("Content-Disposition", &format!("attachment; filename=\"{name}\"")).body(bytes)
                }
                (_, der) => html("ใบรับรองของออฟฟิศ", "/phai/ca", ca::body(der.as_deref(), self.work.ca_still().is_some(), &host, Some("กดปุ่มดาวน์โหลดของเครื่องที่ใช้อยู่")), None),
            },
            // บร4: the revocation list, over plain HTTP as RFC 5280 4.2.1.13 expects of a CRL
            ("/phai/ca.crl", true, _) => match self.work.crl() {
                Some(der) => Response::new(200).with("Content-Type", "application/pkix-crl").with("Cache-Control", "max-age=60").body(der),
                None => Response::new(404),
            },
            ("/phai/ca-qr.svg", true, _) => match phai_qr::encode(format!("http://{host}/phai/ca").as_bytes(), phai_qr::Level::M) {
                Ok(c) => Response::new(200).with("Content-Type", "image/svg+xml").body(c.to_svg(4).into_bytes()),
                Err(_) => Response::new(404),
            },
            ("/phai/qr.svg", true, _) => match phai_qr::encode(self.here(&host, on_cd, "/phai/").as_bytes(), phai_qr::Level::M) {
                Ok(c) => Response::new(200).with("Content-Type", "image/svg+xml").body(c.to_svg(4).into_bytes()),
                Err(_) => Response::new(404),
            },
            ("/phai/", true, _) => match self.work.status() {
                Ok(s) => html(&format!("สถานะ {}", s.machine.hostname), "/phai/", status::body(&s, &self.here(&host, on_cd, "/phai/"), self.work.ca().as_deref()), Some(30)),
                Err(e) => {
                    self.work.log(&format!("phaid: status for the page: {e}"));
                    Response::html(500, page("สถานะ", "/phai/", &who, &done_body("อ่านสถานะเครื่องไม่ได้"), Some(30)))
                }
            },
            // the status page's ขอบคุณ (a form's button) posts here: the page is a GET
            // ดาวน์โหลดใบรับรองของเครื่องนี้ on the status page: the authority's public certificate alone
            ("/phai/thanks", false, "POST") if status::cert_pressed(&String::from_utf8_lossy(&req.body)) => self.this_machine_ca(),
            ("/phai/thanks", false, "POST") => Response::see_other("/phai/thanks"),
            ("/phai/thanks", true, _) => html("ขอบคุณ", "", thanks::body(&thanks::parse_apk_list(&self.work.packages()), &phai_sys::clean::phai_programs_here()), None),
            ("/phai/login", true, _) => {
                if signed_in {
                    Response::see_other("/phai/")
                } else if recovering {
                    Response::see_other("/phai/recover")
                } else if enrolling {
                    Response::see_other("/phai/two-step")
                } else if writing {
                    Response::see_other("/phai/spare")
                } else if coding && !req.query.split('&').any(|p| p == "pin" || p == "again") {
                    html("เข้าสู่ระบบ", "/phai/login", login::body(self.work.ca().as_deref(), login::Way::Code, None, ""), None)
                } else {
                    let with_pin = req.query.split('&').any(|p| p == "pin" || p.starts_with("pin="));
                    let way = if with_pin || on_cd { login::Way::Pin { on_cd } } else { login::Way::Password };
                    html("เข้าสู่ระบบ", "/phai/login", login::body(self.work.ca().as_deref(), way, None, ""), None)
                }
            }
            ("/phai/login", false, "POST") => {
                let form = req.form();
                match login::asked(&form, &String::from_utf8_lossy(&req.body), on_cd) {
                    login::Asked::Page(way) => return html("เข้าสู่ระบบ", "/phai/login", login::body(self.work.ca().as_deref(), way, None, ""), None),
                    // the certificate before anything typed is read: no PIN or password tried, none counted
                    login::Asked::Cert => return self.this_machine_ca(),
                    login::Asked::SignIn => {}
                }
                let raw = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
                let cookie = |token: &str| format!("{COOKIE}={token}; Path=/phai/; Max-Age={SESSION_SECONDS}; HttpOnly; SameSite=Strict");
                // the PIN's form, or the CD's (there are no accounts on it)
                if let Some(pin) = raw("pin").or_else(|| on_cd.then(String::new)) {
                    return match self.try_pin(pin.trim(), now) {
                        Ok(token) => Response::see_other(if on_cd { "/phai/" } else { "/phai/recover" }).with("Set-Cookie", &cookie(&token)),
                        Err(why) => Response::html(403, page("เข้าสู่ระบบ", "/phai/login", &who, &login::body(self.work.ca().as_deref(), login::Way::Pin { on_cd }, Some((false, &why)), ""), None)),
                    };
                }
                // the second step: the code of the phone, in the session the password began
                let way = if raw("spare").is_some() { login::Way::Spare } else { login::Way::Code };
                if let (Some(typed), Some(r @ Role::Code { .. }), Some(token)) = (raw("spare").or_else(|| raw("code")), role.clone(), req.cookie(COOKIE)) {
                    return match self.try_code(&token, r, &typed, now) {
                        Ok((token, to)) => Response::see_other(to).with("Set-Cookie", &cookie(&token)),
                        Err((true, why)) => Response::html(403, page("เข้าสู่ระบบ", "/phai/login", &who, &login::body(self.work.ca().as_deref(), login::Way::Password, Some((false, &why)), ""), None)),
                        Err((false, why)) => Response::html(403, page("เข้าสู่ระบบ", "/phai/login", &who, &login::body(self.work.ca().as_deref(), way, Some((false, &why)), ""), None)),
                    };
                }
                let login = raw("login").unwrap_or_default().trim().to_string();
                match self.try_password(&login, &raw("password").unwrap_or_default()) {
                    Ok(login) => {
                        // a session of before (a code not typed, a setup left) ends with this new start
                        if let Some(t) = req.cookie(COOKIE) {
                            self.end(&t);
                        }
                        let (token, to) = self.after_password(login, now);
                        Response::see_other(to).with("Set-Cookie", &cookie(&token))
                    }
                    Err(why) => Response::html(403, page("เข้าสู่ระบบ", "/phai/login", &who, &login::body(self.work.ca().as_deref(), login::Way::Password, Some((false, &why)), &login), None)),
                }
            }
            ("/phai/two-step", true, _) => match &role {
                Some(Role::Enrol { secret, .. }) => html("ตั้งรหัส 6 หลัก", "", two_step::body(secret, "/phai/two-step.svg", None), None),
                _ => Response::see_other("/phai/login"),
            },
            // the QR of the secret: for its own session only, never kept by a cache
            ("/phai/two-step.svg", true, _) => match &role {
                Some(Role::Enrol { login, secret, .. }) => match phai_qr::encode(two_step::uri(&self.machine_name(&host), login, secret).as_bytes(), phai_qr::Level::M) {
                    Ok(c) => Response::new(200).with("Content-Type", "image/svg+xml").with("Cache-Control", "no-store").body(c.to_svg(4).into_bytes()),
                    Err(_) => Response::new(404),
                },
                _ => Response::new(404),
            },
            ("/phai/two-step", false, "POST") => {
                let form = req.form();
                let typed = form.iter().find(|(n, _)| n == "code").map(|(_, v)| v.clone()).unwrap_or_default();
                let cookie = |token: &str| format!("{COOKIE}={token}; Path=/phai/; Max-Age={SESSION_SECONDS}; HttpOnly; SameSite=Strict");
                match (role.clone(), req.cookie(COOKIE)) {
                    (Some(r @ Role::Enrol { .. }), Some(token)) => {
                        let secret = match &r {
                            Role::Enrol { secret, .. } => secret.clone(),
                            _ => Vec::new(),
                        };
                        match self.try_code(&token, r, &typed, now) {
                            Ok((token, to)) => Response::see_other(to).with("Set-Cookie", &cookie(&token)),
                            Err((true, why)) => Response::html(403, page("เข้าสู่ระบบ", "/phai/login", &who, &login::body(self.work.ca().as_deref(), login::Way::Password, Some((false, &why)), ""), None)),
                            Err((false, why)) => Response::html(403, page("ตั้งรหัส 6 หลัก", "", &who, &two_step::body(&secret, "/phai/two-step.svg", Some(&why)), None)),
                        }
                    }
                    _ => Response::see_other("/phai/login"),
                }
            }
            // the recovery codes, for the session they were made for only, never kept by a cache
            ("/phai/spare", true, _) => match &role {
                Some(Role::Spare { codes, ask, .. }) => html("รหัสกู้คืน", "", spare::body(codes, *ask, None), None).with("Cache-Control", "no-store"),
                _ => Response::see_other("/phai/login"),
            },
            ("/phai/spare", false, "POST") => match (role.clone(), req.cookie(COOKIE)) {
                (Some(Role::Spare { login, codes, ask }), Some(token)) => {
                    let typed = req.form().iter().find(|(n, _)| n == "typed").map(|(_, v)| v.clone()).unwrap_or_default();
                    let wrong = |why: &str| Response::html(403, page("รหัสกู้คืน", "", &who, &spare::body(&codes, ask, Some(why)), None)).with("Cache-Control", "no-store");
                    if phai_second::spare::plain(&typed).is_none() || phai_second::spare::plain(&typed) != codes.get(ask).and_then(|c| phai_second::spare::plain(c)) {
                        return wrong(&format!("ไม่ตรงกับชุดที่ {} ดูในกระดาษแล้วพิมพ์อีกครั้ง", ask + 1));
                    }
                    if let Err(e) = self.work.spares_keep(&login, &codes) {
                        self.work.log(&format!("phaid: the recovery codes of {login} could not be kept: {e}"));
                        return wrong("บันทึกรหัสกู้คืนไม่สำเร็จ ดูรายละเอียดได้ใน /var/log/phaid.log");
                    }
                    self.end(&token);
                    self.work.log(&format!("phaid: {login} wrote down {} recovery codes", codes.len()));
                    Response::see_other("/phai/").with("Set-Cookie", &format!("{COOKIE}={}; Path=/phai/; Max-Age={SESSION_SECONDS}; HttpOnly; SameSite=Strict", self.begin(Role::Admin(login), now)))
                }
                _ => Response::see_other("/phai/login"),
            },
            ("/phai/logout", false, "POST") => {
                if let Some(t) = req.cookie(COOKIE) {
                    self.end(&t);
                }
                Response::see_other("/phai/").with("Set-Cookie", &format!("{COOKIE}=; Path=/phai/; Max-Age=0; HttpOnly; SameSite=Strict"))
            }
            ("/phai/recover", true, _) => html("ตั้งรหัสผ่านใหม่", "/phai/recover", recover::body(&self.work.admins(), None, &[]), None),
            ("/phai/recover", false, "POST") => {
                let form = req.form();
                let field = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
                let raw = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
                let (password, again) = (raw("password"), raw("again"));
                let admins = self.work.admins();
                let login = phai_sys::login::typed(&field("login")).unwrap_or_else(|| field("login"));
                let problem = if password.chars().count() < RESET_MIN {
                    Some(format!("รหัสผ่านอย่างน้อย {RESET_MIN} ตัว"))
                } else if password != again {
                    Some("รหัสผ่านสองช่องไม่ตรงกัน".to_string())
                } else {
                    None
                };
                let done = match (problem, field("op").as_str()) {
                    (Some(p), _) => Err(p),
                    (None, "reset") if admins.iter().any(|(l, _)| *l == login) => self.by_paper(&login, &field("spare"), now).and_then(|lost| {
                        self.work.reset_password(&login, &password).map(|_| lost).map_err(|e| {
                            self.work.log(&format!("phaid: a new password for {login} from the page: {e}"));
                            e.split_once(" | ").map(|(_, th)| th.to_string()).unwrap_or_else(|| "ตั้งรหัสผ่านไม่สำเร็จ ดูรายละเอียดได้ใน /var/log/phaid.log".into())
                        })
                    }),
                    (None, "reset") => Err("เลือกผู้ดูแลก่อน".to_string()),
                    // the first admin only while there is none: an office person in admins
                    (None, "first") if admins.is_empty() => {
                        let person = Value::object([("op", Value::from("add-person")), ("display", Value::from(field("display").as_str())), ("login", Value::from(login.as_str())), ("password", Value::from(password.as_str()))]);
                        let member = Value::object([("op", Value::from("add-member")), ("group", Value::from("admins")), ("member", Value::from(login.as_str()))]);
                        let made = self.work.directory_change(&person.to_json(), &by).and_then(|_| {
                            // not an admin after all: the person made a moment ago goes again, so the form can be sent once more
                            self.work.directory_change(&member.to_json(), &by).inspect_err(|_| {
                                let undo = Value::object([("op", Value::from("remove-person")), ("login", Value::from(login.as_str()))]);
                                let _ = self.work.directory_change(&undo.to_json(), &by);
                            })
                        });
                        made.map(|_| true).map_err(|e| {
                            self.work.log(&format!("phaid: the first admin from the page: {e}"));
                            e.split_once(" | ").map(|(_, th)| th.to_string()).unwrap_or_else(|| "สร้างผู้ดูแลไม่สำเร็จ ดูรายละเอียดได้ใน /var/log/phaid.log".into())
                        })
                    }
                    _ => Err("มีผู้ดูแลแล้ว เลือกผู้ดูแลแล้วตั้งรหัสผ่านใหม่".to_string()),
                };
                match done {
                    Ok(lost) => {
                        // the PIN did its work: its session ends, the admin signs in with the new password
                        self.work.log(&format!("phaid: a new password for {login}, set with the PIN at the machine"));
                        // a lost phone: the code is set up again at the next sign-in
                        if lost {
                            if let Err(e) = self.work.two_step_keep(&login, None) {
                                self.work.log(&format!("phaid: clearing the second step of {login}: {e}"));
                            }
                        }
                        if let Some(t) = req.cookie(COOKIE) {
                            self.end(&t);
                        }
                        let who = Who { signed_in: false, recovering: false, on_cd, name: String::new() };
                        let body = login::body(self.work.ca().as_deref(), login::Way::Password, Some((true, &format!("ตั้งรหัสผ่านแล้ว เข้าสู่ระบบด้วยชื่อ {login} และรหัสผ่านใหม่"))), &login);
                        Response::html(200, page("เข้าสู่ระบบ", "/phai/login", &who, &body, None)).with("Set-Cookie", &format!("{COOKIE}=; Path=/phai/; Max-Age=0; HttpOnly; SameSite=Strict"))
                    }
                    Err(why) => html("ตั้งรหัสผ่านใหม่", "/phai/recover", recover::body(&self.work.admins(), Some((false, &why)), &form), None),
                }
            }
            ("/phai/backup", true, _) => html("สำรองข้อมูล", "/phai/backup", backup::body(&self.work.backups(), None, self.work.backup_recovery()), None),
            ("/phai/backup", false, "POST") => {
                let done = match self.work.backup() {
                    Ok(d) => (true, format!("สำรองเสร็จแล้ว {} ไฟล์ {} ใช้เวลา {:.1} วินาที", d.files, size_text(d.bytes), d.ms as f64 / 1000.0)),
                    Err(e) => {
                        self.work.log(&format!("phaid: backup from the page: {e}"));
                        (false, backup_failed(&e))
                    }
                };
                html("สำรองข้อมูล", "/phai/backup", backup::body(&self.work.backups(), Some((done.0, &done.1)), self.work.backup_recovery()), None)
            }
            ("/phai/install", _, _) | ("/phai/install/progress", _, _) if !on_cd => html("ติดตั้ง", "", done_body("เครื่องนี้ติดตั้งลงดิสก์แล้ว"), None),
            ("/phai/install", true, _) => match self.work.install_progress() {
                Some(Progress { finished: None, .. }) => Response::see_other("/phai/install/progress"),
                _ => html("ติดตั้ง", "/phai/install", install::body(&self.work.disks(), None, &[]), None),
            },
            ("/phai/install", false, "POST") => {
                let form = req.form();
                let field = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
                let (disk, hostname) = (field("disk"), field("hostname"));
                let disks = self.work.disks();
                // in the page's order: the disk, this machine, the person (the passwords as typed, not trimmed)
                let raw = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
                let (password, again) = (raw("password"), raw("again"));
                let problem = if !disks.iter().any(|d| d.path == disk) {
                    Some("เลือกดิสก์ก่อน")
                } else if !matches!(field("erase").as_str(), "yes" | "on") {
                    Some("ติ๊กยืนยันก่อนว่าเข้าใจว่าทุกอย่างในดิสก์จะถูกลบ")
                } else if let Some((th, _)) = phai_install::answers::machine_problem(&hostname) {
                    Some(th)
                } else {
                    phai_install::answers::person_problem(&field("full_name"), &field("login"), &password, &again).map(|(_, th, _)| th)
                };
                if let Some(p) = problem {
                    return html("ติดตั้ง", "/phai/install", install::body(&disks, Some(p), &form), None);
                }
                let person = Person { full_name: field("full_name"), login: field("login"), password };
                match self.work.start_install(&disk, &hostname, &person) {
                    Ok(()) => Response::see_other("/phai/install/progress"),
                    Err(e) => {
                        self.work.log(&format!("phaid: install from the page: {e}"));
                        html("ติดตั้ง", "/phai/install", install::body(&disks, Some("เริ่มติดตั้งไม่ได้ ดูรายละเอียดได้ใน /var/log/phaid.log"), &form), None)
                    }
                }
            }
            ("/phai/install/progress", true, _) => match self.work.install_progress() {
                None => Response::see_other("/phai/install"),
                Some(p) => {
                    let refresh = if p.finished.is_none() { Some(2) } else { None };
                    html("กำลังติดตั้ง", "/phai/install", progress::body(&p), refresh)
                }
            },
            ("/phai/people", true, _) => match self.work.directory() {
                Ok(d) => html("ผู้ใช้และกลุ่ม", "/phai/people", people::body(&d, None), None),
                Err(e) => {
                    self.work.log(&format!("phaid: the directory: {e}"));
                    html("ผู้ใช้และกลุ่ม", "/phai/people", done_body("อ่านข้อมูลของผู้ใช้และกลุ่มไผ่ไม่ได้ ดูรายละเอียดได้ใน /var/log/phaid.log"), None)
                }
            },
            ("/phai/people", false, "POST") => {
                let form = req.form();
                let dir = match self.work.directory() {
                    Ok(d) => d,
                    Err(_) => return html("ผู้ใช้และกลุ่ม", "/phai/people", done_body("อ่านข้อมูลของผู้ใช้และกลุ่มไผ่ไม่ได้ ดูรายละเอียดได้ใน /var/log/phaid.log"), None),
                };
                let button = form.iter().find(|(k, _)| k == "button").map(|(_, v)| v.as_str());
                // the delete's question: ไม่ลบ goes back; ลบ is `sure`
                if button == Some("cancel") {
                    return Response::see_other("/phai/people");
                }
                let sure = form.iter().any(|(k, v)| k == "sure" && v == "yes") || button == Some("sure");
                // the Studio form's press, as the one-button form of before (op and its keys)
                let form = match (form.iter().any(|(k, _)| k == "op"), button) {
                    (false, Some(_)) => match people::asked(&dir, &String::from_utf8_lossy(&req.body)) {
                        people::Asked::Change(pairs) => pairs,
                        people::Asked::Problem(p) => return html("ผู้ใช้และกลุ่ม", "/phai/people", people::body(&dir, Some((false, p))), None),
                        people::Asked::Page => return Response::see_other("/phai/people"),
                    },
                    _ => form,
                };
                // a new administrator: a big thing, the admin's own password once in 15 minutes (docs/security.md 4 ข้อ 10)
                if people::makes_admin(&form) {
                    if let Some(Role::Admin(login)) = &role {
                        let token = req.cookie(COOKIE).unwrap_or_default();
                        if !self.confirmed(&token, now) {
                            let password = form.iter().find(|(k, _)| k == "password").map(|(_, v)| v.as_str()).unwrap_or("");
                            if !sure || password.is_empty() {
                                return html("ผู้ใช้และกลุ่ม", "/phai/people", people::admin_body(&dir, &form, None), None);
                            }
                            if !self.recheck(login, password) {
                                return html("ผู้ใช้และกลุ่ม", "/phai/people", people::admin_body(&dir, &form, Some("รหัสผ่านไม่ถูกต้อง")), None);
                            }
                            self.confirm(&token, now);
                        }
                    }
                }
                // the admin's own password asked again is never part of the change
                let form: Vec<(String, String)> = if people::makes_admin(&form) { form.iter().filter(|(k, _)| k != "password").cloned().collect() } else { form.clone() };
                let op = form.iter().find(|(k, _)| k == "op").map(|(_, v)| v.as_str()).unwrap_or("");
                if people::DELETES.contains(&op) && !sure {
                    return html("ผู้ใช้และกลุ่ม", "/phai/people", people::confirm_body(&dir, &form), None);
                }
                let result = people::change_json(&form).and_then(|c| self.work.directory_change(&c, &by));
                let message = match &result {
                    Ok(_) => (true, "บันทึกแล้ว".to_string()),
                    // the Thai half of `refused (English) | Thai`, or a plain reason
                    Err(e) => (false, e.split_once(" | ").map(|(_, th)| th.to_string()).unwrap_or_else(|| format!("ทำไม่ได้: {e}"))),
                };
                let dir = self.work.directory().unwrap_or(dir);
                html("ผู้ใช้และกลุ่ม", "/phai/people", people::body(&dir, Some((message.0, &message.1))), None)
            }
            ("/phai/shares", true, _) => html("แชร์ไฟล์", "/phai/shares", shares::body(self.work.services().ok().as_ref(), self.work.directory().ok().as_ref(), &self.machine_name(&host), None, None), None),
            ("/phai/shares", false, "POST") => {
                let (services, dir) = (self.work.services().ok(), self.work.directory().ok());
                // turning off is asked again: people with files open lose them
                let on = match shares::asked(&req.form(), &String::from_utf8_lossy(&req.body), shares::files_on(services.as_ref())) {
                    shares::Asked::Switch(on) => on,
                    shares::Asked::Page(true) => return html("แชร์ไฟล์", "/phai/shares", shares::body(services.as_ref(), dir.as_ref(), &self.machine_name(&host), Some(true), None), None),
                    shares::Asked::Page(false) => return Response::see_other("/phai/shares"),
                };
                let said = match self.work.service_switch("files", on) {
                    Ok(()) => (true, if on { "เปิดแชร์ไฟล์แล้ว" } else { "ปิดแชร์ไฟล์แล้ว" }.to_string()),
                    Err(e) => {
                        self.work.log(&format!("phaid: shared folders from the page: {e}"));
                        (false, "ทำไม่สำเร็จ ดูรายละเอียดได้ใน /var/log/phaid.log".to_string())
                    }
                };
                html("แชร์ไฟล์", "/phai/shares", shares::body(self.work.services().ok().as_ref(), dir.as_ref(), &self.machine_name(&host), None, Some((said.0, &said.1))), None)
            }
            ("/phai/ssh", _, _) if !matches!(role, Some(Role::Admin(_))) => Response::html(403, page("ไม่อนุญาต", "", &who, &done_body("เฉพาะผู้ดูแลที่เข้าระบบด้วยชื่อของตัวเอง"), None)),
            ("/phai/ssh", true, _) => {
                let token = req.cookie(COOKIE).unwrap_or_default();
                let state = self.work.ssh("ssh-state", "", vec![]).ok();
                html("การเข้าดูแลเครื่องทาง SSH", "/phai/ssh", ssh::body(state.as_ref(), !self.confirmed(&token, now), None), None)
            }
            ("/phai/ssh", false, "POST") => {
                let token = req.cookie(COOKIE).unwrap_or_default();
                let login = role.as_ref().and_then(Role::login).unwrap_or_default().to_string();
                let state = self.work.ssh("ssh-state", "", vec![]).ok();
                let fresh = self.confirmed(&token, now);
                let (asked, password, pasted) = ssh::asked(&String::from_utf8_lossy(&req.body), state.as_ref(), !fresh);
                let page_now = |said: Option<(bool, &str)>| {
                    let state = self.work.ssh("ssh-state", "", vec![]).ok();
                    // refused or asked for more: the key pasted stays in its box; done: the box is empty again
                    let pasted = match (&asked, said) {
                        (ssh::Asked::Add(_), Some((true, _))) => "",
                        _ => pasted.trim(),
                    };
                    html("การเข้าดูแลเครื่องทาง SSH", "/phai/ssh", ssh::body_keeping(state.as_ref(), !self.confirmed(&token, now), said, pasted), None)
                };
                if let ssh::Asked::Tell(t) = &asked {
                    return page_now(Some((false, t)));
                }
                // letting someone in: the admin's own password, once, then 15 minutes for this session
                if asked.lets_in() && !fresh {
                    if password.is_empty() {
                        return page_now(Some((false, "ใส่รหัสผ่านของคุณ แล้วกดยืนยันรหัสผ่าน")));
                    }
                    if !self.recheck(&login, &password) {
                        return page_now(Some((false, "รหัสผ่านไม่ถูกต้อง")));
                    }
                    self.confirm(&token, now);
                }
                if asked == ssh::Asked::Confirm {
                    return page_now(Some((true, "ยืนยันแล้ว ทำขั้นต่อไปได้เลย ไม่ถามรหัสผ่านอีก 15 นาที")));
                }
                let Some((cmd, mut args)) = asked.command() else { return page_now(None) };
                args.retain(|(k, _)| k != "login");
                let r = self.work.ssh(cmd, &login, args);
                match r {
                    Ok(done) => {
                        self.work.log(&format!("phaid: SSH access from the page by {login}: {cmd}"));
                        page_now(Some((true, &ssh::said(&asked, &done))))
                    }
                    Err(e) => page_now(Some((false, &ssh::refusal(&e)))),
                }
            }
            ("/phai/power", true, _) => html("เปิดปิดเครื่อง", "/phai/power", power::body(None), None),
            ("/phai/power", false, "POST") => {
                let what = match power::asked(&req.form(), &String::from_utf8_lossy(&req.body)) {
                    power::Asked::Page(ask) => return html("เปิดปิดเครื่อง", "/phai/power", power::body(ask), None),
                    power::Asked::Do(p) => p,
                };
                match self.work.power(what) {
                    Ok(()) => html("เปิดปิดเครื่อง", "", done_body(if what == Power::Restart { "กำลังเริ่มเครื่องใหม่ รอสักครู่แล้วเปิดหน้านี้อีกครั้ง" } else { "กำลังปิดเครื่อง" }), None),
                    Err(e) => {
                        self.work.log(&format!("phaid: power from the page: {e}"));
                        html("เปิดปิดเครื่อง", "/phai/power", done_body("ทำไม่สำเร็จ ดูรายละเอียดได้ใน /var/log/phaid.log"), None)
                    }
                }
            }
            (p, _, _) if p.starts_with("/phai/") || p == "/" => {
                if get || method == "POST" {
                    Response::html(404, page("ไม่พบหน้านี้", "", &who, &done_body("ไม่พบหน้านี้"), None))
                } else {
                    Response::new(405).with("Allow", "GET, HEAD, POST")
                }
            }
            _ => Response::html(404, page("ไม่พบหน้านี้", "", &who, &done_body("ไม่พบหน้านี้"), None)),
        }
    }
}

pub mod people;
mod shares;
#[cfg(test)]
mod tests;
