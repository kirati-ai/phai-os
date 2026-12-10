//! Phai Server's admin pages at `/phai/` (docs/admin.md): plain HTML in Thai, no JavaScript, for
//! any phone. [`Admin::handle`] turns a request into a page; the work behind the pages (the
//! machine's status, backups, the installer, power) is a [`Work`] that `phaid` gives, so every
//! page and every rule here is tested with a stand-in.

use phai_http::{Request, Response};
use phai_json::Value;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Mutex;
use std::time::Duration;

mod grove;
mod icons;
pub mod thanks;
mod look;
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
    fn disks(&self) -> Vec<Disk>;
    fn start_install(&self, disk: &str, hostname: &str, person: &Person) -> Result<(), String>;
    fn install_progress(&self) -> Option<Progress>;
    fn power(&self, what: Power) -> Result<(), String>;
    /// `apk list --installed`'s text, for the thanks page.
    fn packages(&self) -> String;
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
    /// A new password for one of [`Work::admins`], set at the machine with the PIN.
    fn reset_password(&self, _login: &str, _password: &str) -> Result<(), String> {
        Err("no accounts here".into())
    }
    /// Whether `ip` is in the office (docs/admin.md 1): [`office_address`], and on a phai machine
    /// also the networks of its own links and those `/etc/phai/admin-from` adds.
    fn office(&self, ip: IpAddr) -> bool {
        office_address(ip)
    }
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
}

struct State {
    pin: String,
    sessions: Vec<(String, u64, Role)>,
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
/// the time in UTC, docs/backup-format.md), in Thailand's time, and whether it is the backup
/// made before a restore. `None` for a name not of that shape.
pub fn backup_time(name: &str) -> Option<(String, bool)> {
    let stem = name.strip_suffix(".tar")?;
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
    let mut nav = vec![("/phai/", "สถานะ", "ok")];
    if who.recovering {
        nav.push(("/phai/recover", "ตั้งรหัสผ่านใหม่", "key"));
    }
    if who.signed_in {
        nav.push(("/phai/people", "ผู้ใช้และกลุ่ม", "user"));
        nav.push(("/phai/shares", "แชร์ไฟล์", "folder"));
        nav.push(("/phai/backup", "สำรองข้อมูล", "backup"));
        if who.on_cd {
            nav.push(("/phai/install", "ติดตั้ง", "install"));
        }
        nav.push(("/phai/power", "เปิดปิดเครื่อง", "power"));
    }
    let mut links = String::new();
    for (href, name, ic) in nav {
        let cls = if href == here { " class=\"here\"" } else { "" };
        links += &format!("<a href=\"{href}\"{cls}>{}<span>{name}</span></a>", icon(ic, 22));
    }
    let sign = if who.signed_in || who.recovering {
        let name = if who.name.is_empty() { String::new() } else { format!("{} · ", escape(&who.name)) };
        format!("<form method=\"post\" action=\"/phai/logout\" class=\"sign\"><button>{}{name}ออกจากระบบ</button></form>", icon("close", 16))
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

/// The status page's big word: ปกติ, or เตือน and why.
fn verdict(s: &Status) -> (&'static str, Vec<&'static str>) {
    let mut why = Vec::new();
    if s.machine.memory.used_percent() >= 90 {
        why.push("หน่วยความจำใกล้เต็ม");
    }
    if s.machine.load[1] > 4.0 {
        why.push("เครื่องทำงานหนักมาตลอด 5 นาที");
    }
    (if why.is_empty() { "ปกติ" } else { "เตือน" }, why)
}

fn status_body(s: &Status, host: &str) -> String {
    let m = &s.machine;
    let (word, why) = verdict(s);
    let (cls, ic) = if why.is_empty() { ("ok", "ok") } else { ("warn", "warning") };
    let mut out = format!("<p class=\"big {cls}\">{}{word}</p>", icon(ic, 64));
    for w in why {
        out += &format!("<p class=\"why\">{w}</p>");
    }
    let mib = |k: u64| k / 1024;
    let rows = [
        ("ชื่อเครื่อง", escape(&m.hostname)),
        ("ระบบ", escape(&phai_sys::thai_first(&m.os.name))),
        ("ติดตั้งอยู่ที่", match &s.installed_on {
            Some(d) => format!("ดิสก์ {}", escape(d)),
            None => "รันจากแผ่น ยังไม่ได้ติดตั้ง".to_string(),
        }),
        ("เปิดมาแล้ว", phai_sys::duration_th(m.uptime_seconds)),
        ("หน่วยความจำ", format!("ใช้ {} จาก {} MiB ({}%)", mib(m.memory.used_kib()), mib(m.memory.total_kib), m.memory.used_percent())),
        ("ภาระเครื่อง", format!("{:.2} · {:.2} · {:.2} (1, 5, 15 นาที)", m.load[0], m.load[1], m.load[2])),
        ("ตัวดูแลระบบ", format!("ทำงานอยู่ ใช้ {} KiB", s.phaid_rss_kib)),
    ];
    out += "<table>";
    for (k, v) in rows {
        let ic = match k {
            "ชื่อเครื่อง" => "office",
            "ติดตั้งอยู่ที่" => "disk",
            "เปิดมาแล้ว" => "clock",
            "หน่วยความจำ" => "memory",
            "ภาระเครื่อง" => "network",
            "ระบบ" => "settings",
            "ตัวดูแลระบบ" => "user",
            _ => "help",
        };
        out += &format!("<tr><th>{}{k}</th><td>{v}</td></tr>", icon(ic, 20));
    }
    out += "</table>";
    out += &format!(
        "<div class=\"qr\"><img src=\"/phai/qr.svg\" alt=\"\" width=\"160\" height=\"160\"><p>สแกนเพื่อเปิดหน้านี้บนมือถือ<br><small>http://{}/phai/</small></p></div><p class=\"note\">หน้านี้ปรับเองทุก 30 วินาที · <a href=\"/phai/thanks\">ขอบคุณ</a></p>",
        escape(host)
    );
    out
}

/// The sign-in page: an admin's name and password; the PIN of the machine's screen on the CD
/// (there are no accounts yet) or when asked for (`?pin`: a forgotten password).
fn login_body(message: Option<&str>, with_pin: bool, on_cd: bool, login: &str) -> String {
    let msg = message.map(|m| format!("<p class=\"bad\">{}{m}</p>", icon("warning", 20))).unwrap_or_default();
    let key = icon("key", 20);
    if with_pin || on_cd {
        let why = if on_cd { "ติดตั้งเครื่องนี้ด้วย PIN 6 หลักที่แสดงบนจอของเครื่อง" } else { "ลืมรหัสผ่าน: ใช้ PIN 6 หลักที่แสดงบนจอของเครื่อง เพื่อตั้งรหัสผ่านใหม่ให้ผู้ดูแล" };
        let back = if on_cd { String::new() } else { "<p><a href=\"/phai/login\">เข้าสู่ระบบด้วยชื่อและรหัสผ่าน</a></p>".to_string() };
        return format!(
            "<h1>เข้าสู่ระบบ</h1>{msg}<p>{why}</p><form method=\"post\" action=\"/phai/login\"><label>PIN<br>\
<input name=\"pin\" inputmode=\"numeric\" pattern=\"[0-9]*\" maxlength=\"6\" autocomplete=\"off\" autofocus></label><button>{key}เข้าสู่ระบบ</button></form>\
<p class=\"note\">PIN เปลี่ยนทุกครั้งที่เปิดเครื่อง เห็นได้ที่จอของเครื่องเท่านั้น</p>{back}"
        );
    }
    format!(
        "<h1>เข้าสู่ระบบ</h1>{msg}<form method=\"post\" action=\"/phai/login\">\
<label>ชื่อเข้าระบบ<br><input name=\"login\" value=\"{}\" maxlength=\"32\" autocapitalize=\"none\" autocomplete=\"username\" autofocus></label>\
<label>รหัสผ่าน<br><input type=\"password\" name=\"password\" autocomplete=\"current-password\"></label><button>{key}เข้าสู่ระบบ</button></form>\
<p class=\"note\">สำหรับผู้ดูแลออฟฟิศ และผู้ใช้ที่ติดตั้งเครื่องนี้</p><p><a href=\"/phai/login?pin\">ลืมรหัสผ่าน</a></p>",
        escape(login)
    )
}

/// /phai/recover: a new password for an admin, or, on a machine with none, the first admin.
fn recover_body(admins: &[(String, String)], message: Option<(bool, &str)>, typed: &[(String, String)]) -> String {
    let field = |k: &str| typed.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
    let mut out = String::from("<h1>ตั้งรหัสผ่านใหม่</h1>");
    if let Some((good, m)) = message {
        out += &format!("<p class=\"{}\">{}{}</p>", if good { "good" } else { "bad" }, icon(if good { "yes" } else { "warning" }, 20), escape(m));
    }
    let passwords = "<label>รหัสผ่านใหม่<br><input type=\"password\" name=\"password\" placeholder=\"อย่างน้อย 8 ตัว\" autocomplete=\"new-password\"></label>\
<label>รหัสผ่านใหม่อีกครั้ง<br><input type=\"password\" name=\"again\" placeholder=\"ให้ตรงกับช่องบน\" autocomplete=\"new-password\"></label>";
    if admins.is_empty() {
        out += &format!(
            "<p>เครื่องนี้ยังไม่มีผู้ดูแล สร้างผู้ดูแลออฟฟิศคนแรก แล้วเข้าสู่ระบบด้วยชื่อนี้</p><form method=\"post\" action=\"/phai/recover\"><input type=\"hidden\" name=\"op\" value=\"first\">\
<label>ชื่อ<br><input name=\"display\" value=\"{}\" maxlength=\"64\"></label>\
<label>ชื่อเข้าระบบ<br><input name=\"login\" value=\"{}\" maxlength=\"32\" placeholder=\"ภาษาอังกฤษตัวเล็ก\" autocapitalize=\"none\" autocomplete=\"username\"></label>{passwords}<button>{}สร้างผู้ดูแล</button></form>",
            escape(&field("display")),
            escape(&field("login")),
            icon("user", 20)
        );
        return out;
    }
    let chosen = field("login");
    out += "<form method=\"post\" action=\"/phai/recover\"><input type=\"hidden\" name=\"op\" value=\"reset\"><div class=\"panel\"><div class=\"label\">ผู้ดูแล</div>";
    for (i, (login, display)) in admins.iter().enumerate() {
        let checked = if *login == chosen || (chosen.is_empty() && i == 0) { " checked" } else { "" };
        let shown = if display.is_empty() || display == login { escape(login) } else { format!("{} ({})", escape(display), escape(login)) };
        out += &format!("<label class=\"pick\"><input type=\"radio\" name=\"login\" value=\"{}\"{checked}> {shown}</label>", escape(login));
    }
    out += &format!("</div>{passwords}<button>{}ตั้งรหัสผ่านใหม่</button></form><p class=\"note\">ทำได้เฉพาะคนที่เห็นจอของเครื่อง ตั้งแล้วเข้าสู่ระบบด้วยรหัสผ่านใหม่</p>", icon("key", 20));
    out
}

/// The answer to an address outside the office (docs/admin.md 1).
fn outside_body() -> String {
    done_body("หน้าจัดการเครื่องเปิดได้จากเครือข่ายในออฟฟิศเท่านั้น")
}

fn backup_body(files: &[BackupFile], done: Option<&str>) -> String {
    let mut out = String::from("<h1>สำรองข้อมูล</h1>");
    if let Some(d) = done {
        out += d;
    }
    out += &format!("<form method=\"post\" action=\"/phai/backup\"><button>{}สำรองตอนนี้</button></form>", icon("backup", 20));
    if files.is_empty() {
        out += "<p>ยังไม่มีไฟล์สำรองในเครื่องนี้</p>";
    } else {
        out += "<table><tr><th>เมื่อ</th><th>ขนาด</th></tr>";
        for f in files {
            let when = match backup_time(&f.name) {
                Some((t, false)) => t,
                Some((t, true)) => format!("{t} (ก่อนกู้คืน)"),
                None => escape(&f.name),
            };
            out += &format!("<tr><td>{when}</td><td>{}</td></tr>", size_text(f.bytes));
        }
        out += "</table>";
    }
    out += "<p class=\"note\">เก็บไว้ที่ /var/backups/phai ในเครื่องนี้ กู้คืนด้วยคำสั่ง phai restore</p>";
    out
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
    format!("<p class=\"bad\">{}{why}</p>", icon("warning", 20))
}

/// The install page for phones, in the screen installer's order (the owner, 2026-12-09: the same
/// on both editions): the disk, then this machine, then the person. What was typed stays after a
/// problem, except the passwords.
fn install_body(disks: &[Disk], message: Option<&str>, typed: &[(String, String)]) -> String {
    let field = |k: &str| typed.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_string());
    let mut out = String::from("<h1>ติดตั้งเซิร์ฟเวอร์ไผ่ลงดิสก์</h1>");
    if let Some(m) = message {
        out += &format!("<p class=\"bad\">{}{m}</p>", icon("warning", 20));
    }
    if disks.is_empty() {
        return out + "<p>ไม่พบดิสก์ที่ติดตั้งได้</p>";
    }
    let chosen = field("disk").filter(|d| disks.iter().any(|x| &x.path == d)).unwrap_or_else(|| disks[0].path.clone());
    out += "<form method=\"post\" action=\"/phai/install\"><div class=\"panel\"><div class=\"label\">ดิสก์</div>";
    for d in disks {
        let checked = if d.path == chosen { " checked" } else { "" };
        let model = if d.model.is_empty() { String::new() } else { format!(" · {}", escape(&d.model)) };
        out += &format!("<label class=\"pick\"><input type=\"radio\" name=\"disk\" value=\"{p}\"{checked}> {p} · {s}{model}</label>", p = escape(&d.path), s = size_text(d.bytes));
    }
    let agreed = if field("erase").as_deref() == Some("yes") { " checked" } else { "" };
    out += &format!("<label class=\"pick\"><input type=\"checkbox\" name=\"erase\" value=\"yes\"{agreed}> ฉันเข้าใจว่าทุกอย่างในดิสก์นี้จะถูกลบ</label></div>");
    let host = field("hostname").unwrap_or_else(|| "phai-server".into());
    out += &format!("<div class=\"panel\"><div class=\"label\">เครื่องนี้</div><label>ชื่อเครื่อง (ตัวอักษรอังกฤษ ตัวเลข และ - )<br><input name=\"hostname\" value=\"{}\" maxlength=\"63\" autocapitalize=\"none\"></label></div>", escape(&host));
    out += &format!(
        "<div class=\"panel\"><div class=\"label\">ผู้ใช้เครื่องนี้</div><p class=\"note\">โปรแกรมทั้งหมดทำงานในชื่อนี้ ไม่ใช่ผู้ดูแลระบบ (root)</p>\
<label>ชื่อ<br><input name=\"full_name\" value=\"{}\" maxlength=\"64\"></label>\
<label>ชื่อเข้าระบบ<br><input name=\"login\" value=\"{}\" maxlength=\"32\" placeholder=\"ภาษาอังกฤษตัวเล็ก\" autocapitalize=\"none\" autocomplete=\"username\"></label>\
<label>รหัสผ่าน<br><input type=\"password\" name=\"password\" placeholder=\"อย่างน้อย 4 ตัว\" autocomplete=\"new-password\"></label>\
<label>รหัสผ่านอีกครั้ง<br><input type=\"password\" name=\"again\" placeholder=\"ให้ตรงกับช่องบน\" autocomplete=\"new-password\"></label></div>",
        escape(&field("full_name").unwrap_or_default()),
        escape(&field("login").unwrap_or_default())
    );
    out += "<button>__INSTALL__ติดตั้ง</button></form><p class=\"note\">ไม่ต้องต่ออินเทอร์เน็ต ใช้เวลาไม่กี่นาที</p>";
    out = out.replace("__INSTALL__", &icon("install", 20));
    out
}

fn progress_body(p: &Progress) -> String {
    match p.finished {
        None => {
            let pct = if p.steps == 0 { 0 } else { p.step * 100 / p.steps };
            format!("<h1>กำลังติดตั้ง</h1><p class=\"big\">ขั้นที่ {} จาก {}</p><div class=\"bar\"><div style=\"width:{pct}%\"></div></div><p class=\"note\">อย่าปิดเครื่อง หน้านี้ปรับเองทุก 2 วินาที</p>", p.step, p.steps.max(1))
        }
        Some(Ok(secs)) => format!(
            "<h1>ติดตั้งเสร็จแล้ว</h1><p class=\"big ok\">เสร็จ</p><p>ใช้เวลา {} นาที {} วินาที เอาแผ่นออก แล้วกดเริ่มเครื่องใหม่</p>\
<form method=\"post\" action=\"/phai/power\"><input type=\"hidden\" name=\"do\" value=\"restart\"><input type=\"hidden\" name=\"sure\" value=\"yes\"><button>เริ่มเครื่องใหม่</button></form>",
            secs / 60,
            secs % 60
        ),
        Some(Err(())) => "<h1>ติดตั้งไม่สำเร็จ</h1><p class=\"bad\">การติดตั้งหยุดกลางทาง ดูรายละเอียดได้ใน /run/phai/install.log</p><p><a href=\"/phai/install\">ติดตั้งใหม่</a> ระบบจะเริ่มใหม่ทั้งหมด</p>".to_string(),
    }
}

fn power_body(ask: Option<Power>) -> String {
    match ask {
        None => format!("<h1>เปิดปิดเครื่อง</h1><form method=\"post\" action=\"/phai/power\"><input type=\"hidden\" name=\"do\" value=\"restart\"><button>{}เริ่มเครื่องใหม่</button></form>\
<form method=\"post\" action=\"/phai/power\"><input type=\"hidden\" name=\"do\" value=\"shutdown\"><button class=\"danger\">{}ปิดเครื่อง</button></form>", icon("restart", 20), icon("power", 20)),
        Some(p) => {
            let (what, value) = match p {
                Power::Restart => ("เริ่มเครื่องใหม่", "restart"),
                Power::ShutDown => ("ปิดเครื่อง", "shutdown"),
            };
            format!(
                "<h1>{what}</h1><p>แน่ใจไหม ทุกคนที่ใช้เครื่องนี้อยู่จะหลุด</p><form method=\"post\" action=\"/phai/power\"><input type=\"hidden\" name=\"do\" value=\"{value}\">\
<input type=\"hidden\" name=\"sure\" value=\"yes\"><button class=\"danger\">{what}เลย</button></form><p><a href=\"/phai/power\">ยกเลิก</a></p>"
            )
        }
    }
}

fn done_body(text: &str) -> String {
    format!("<p class=\"big\">{text}</p>")
}

impl<W: Work> Admin<W> {
    pub fn new(work: W, pin: String) -> Admin<W> {
        Admin { work, state: Mutex::new(State { pin, sessions: Vec::new(), wrong: 0, locked_until: 0 }), trying: Mutex::new(()) }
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
        if let Role::Admin(login) = &role {
            if !self.work.admins().iter().any(|(l, _)| l == login) {
                self.work.log(&format!("phaid: {login} is no longer an admin; their session on the pages ended"));
                self.end(&token);
                return None;
            }
        }
        Some(role)
    }

    /// A new session for `role`: its token.
    fn begin(&self, role: Role, now: u64) -> String {
        let token = hex(&self.work.random());
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.sessions.retain(|(_, until, _)| *until > now);
        if st.sessions.len() >= MAX_SESSIONS {
            st.sessions.remove(0);
        }
        st.sessions.push((token.clone(), now + SESSION_SECONDS, role));
        token
    }

    fn end(&self, token: &str) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).sessions.retain(|(t, _, _)| !same(t, token));
    }

    /// Checks an admin's name and password (docs/admin.md 3): one try at a time for the whole
    /// machine, each taking 1 s; the count of wrong ones for each name is phaid's.
    fn try_password(&self, login: &str, password: &str, now: u64) -> Result<(String, String), String> {
        let _one = self.trying.lock().unwrap_or_else(|e| e.into_inner());
        self.work.pause(Duration::from_secs(1));
        if login.is_empty() || login.len() > 32 || password.is_empty() || password.len() > 1024 {
            return Err(Refused::Wrong.thai().into());
        }
        match self.work.sign_in(login, password) {
            Ok(s) if s.admin => {
                self.work.log(&format!("phaid: {login} signed in to the admin pages"));
                Ok((self.begin(Role::Admin(s.login), now), s.display))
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

    /// The answer to one request that came [`Over`] HTTP or HTTPS (docs/admin.md, decision 52,
    /// after ว4): on an installed machine a page asked over HTTP is sent to the same page over
    /// HTTPS (301 for a page, 308 for a form, which keeps its method), except the authority's
    /// certificate, which a browser needs before it trusts HTTPS; on the CD everything stays on
    /// HTTP (a phone installs from it before anything trusts the machine). Over HTTPS the session
    /// cookie is `Secure`, so it is never sent over HTTP.
    pub fn handle_over(&self, req: &Request, now: u64, from: IpAddr, over: Over) -> Response {
        if over == Over::Http && req.path != "/phai/phai-ca.crt" && !matches!(self.work.status(), Ok(Status { installed_on: None, .. })) {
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
        let needs_session = matches!(path, "/phai/people" | "/phai/shares" | "/phai/backup" | "/phai/install" | "/phai/install/progress" | "/phai/power");
        if needs_session && !signed_in {
            let to = if recovering { "/phai/recover" } else { "/phai/login" };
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
            ("/phai/qr.svg", true, _) => match phai_qr::encode(format!("http://{host}/phai/").as_bytes(), phai_qr::Level::M) {
                Ok(c) => Response::new(200).with("Content-Type", "image/svg+xml").body(c.to_svg(4).into_bytes()),
                Err(_) => Response::new(404),
            },
            ("/phai/", true, _) => match self.work.status() {
                Ok(s) => html(&format!("สถานะ {}", s.machine.hostname), "/phai/", status_body(&s, &host), Some(30)),
                Err(e) => {
                    self.work.log(&format!("phaid: status for the page: {e}"));
                    Response::html(500, page("สถานะ", "/phai/", &who, &done_body("อ่านสถานะเครื่องไม่ได้"), Some(30)))
                }
            },
            ("/phai/thanks", true, _) => html("ขอบคุณ", "", thanks::body(&thanks::parse_apk_list(&self.work.packages()), &phai_sys::clean::phai_programs_here()), None),
            ("/phai/login", true, _) => {
                if signed_in {
                    Response::see_other("/phai/")
                } else if recovering {
                    Response::see_other("/phai/recover")
                } else {
                    let with_pin = req.query.split('&').any(|p| p == "pin" || p.starts_with("pin="));
                    html("เข้าสู่ระบบ", "/phai/login", login_body(None, with_pin, on_cd, ""), None)
                }
            }
            ("/phai/login", false, "POST") => {
                let form = req.form();
                let raw = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
                let cookie = |token: &str| format!("{COOKIE}={token}; Path=/phai/; Max-Age={SESSION_SECONDS}; HttpOnly; SameSite=Strict");
                // the PIN's form, or the CD's (there are no accounts on it)
                if let Some(pin) = raw("pin").or_else(|| on_cd.then(String::new)) {
                    return match self.try_pin(pin.trim(), now) {
                        Ok(token) => Response::see_other(if on_cd { "/phai/" } else { "/phai/recover" }).with("Set-Cookie", &cookie(&token)),
                        Err(why) => Response::html(403, page("เข้าสู่ระบบ", "/phai/login", &who, &login_body(Some(&why), true, on_cd, ""), None)),
                    };
                }
                let login = raw("login").unwrap_or_default().trim().to_string();
                match self.try_password(&login, &raw("password").unwrap_or_default(), now) {
                    Ok((token, _)) => Response::see_other("/phai/").with("Set-Cookie", &cookie(&token)),
                    Err(why) => Response::html(403, page("เข้าสู่ระบบ", "/phai/login", &who, &login_body(Some(&why), false, on_cd, &login), None)),
                }
            }
            ("/phai/logout", false, "POST") => {
                if let Some(t) = req.cookie(COOKIE) {
                    self.end(&t);
                }
                Response::see_other("/phai/").with("Set-Cookie", &format!("{COOKIE}=; Path=/phai/; Max-Age=0; HttpOnly; SameSite=Strict"))
            }
            ("/phai/recover", true, _) => html("ตั้งรหัสผ่านใหม่", "/phai/recover", recover_body(&self.work.admins(), None, &[]), None),
            ("/phai/recover", false, "POST") => {
                let form = req.form();
                let field = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
                let raw = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
                let (password, again) = (raw("password"), raw("again"));
                let admins = self.work.admins();
                let login = field("login");
                let problem = if password.chars().count() < RESET_MIN {
                    Some(format!("รหัสผ่านอย่างน้อย {RESET_MIN} ตัว"))
                } else if password != again {
                    Some("รหัสผ่านสองช่องไม่ตรงกัน".to_string())
                } else {
                    None
                };
                let done = match (problem, field("op").as_str()) {
                    (Some(p), _) => Err(p),
                    (None, "reset") if admins.iter().any(|(l, _)| *l == login) => self.work.reset_password(&login, &password).map_err(|e| {
                        self.work.log(&format!("phaid: a new password for {login} from the page: {e}"));
                        e.split_once(" | ").map(|(_, th)| th.to_string()).unwrap_or_else(|| "ตั้งรหัสผ่านไม่สำเร็จ ดูรายละเอียดได้ใน /var/log/phaid.log".into())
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
                        made.map(|_| ()).map_err(|e| {
                            self.work.log(&format!("phaid: the first admin from the page: {e}"));
                            e.split_once(" | ").map(|(_, th)| th.to_string()).unwrap_or_else(|| "สร้างผู้ดูแลไม่สำเร็จ ดูรายละเอียดได้ใน /var/log/phaid.log".into())
                        })
                    }
                    _ => Err("มีผู้ดูแลแล้ว เลือกผู้ดูแลแล้วตั้งรหัสผ่านใหม่".to_string()),
                };
                match done {
                    Ok(()) => {
                        // the PIN did its work: its session ends, the admin signs in with the new password
                        self.work.log(&format!("phaid: a new password for {login}, set with the PIN at the machine"));
                        if let Some(t) = req.cookie(COOKIE) {
                            self.end(&t);
                        }
                        let who = Who { signed_in: false, recovering: false, on_cd, name: String::new() };
                        let body = login_body(None, false, on_cd, &login).replacen("<form", &format!("<p class=\"good\">{}ตั้งรหัสผ่านแล้ว เข้าสู่ระบบด้วยชื่อ {} และรหัสผ่านใหม่</p><form", icon("yes", 20), escape(&login)), 1);
                        Response::html(200, page("เข้าสู่ระบบ", "/phai/login", &who, &body, None)).with("Set-Cookie", &format!("{COOKIE}=; Path=/phai/; Max-Age=0; HttpOnly; SameSite=Strict"))
                    }
                    Err(why) => html("ตั้งรหัสผ่านใหม่", "/phai/recover", recover_body(&self.work.admins(), Some((false, &why)), &form), None),
                }
            }
            ("/phai/backup", true, _) => html("สำรองข้อมูล", "/phai/backup", backup_body(&self.work.backups(), None), None),
            ("/phai/backup", false, "POST") => {
                let done = match self.work.backup() {
                    Ok(d) => format!("<p class=\"good\">{}สำรองเสร็จแล้ว {} ไฟล์ {} ใช้เวลา {:.1} วินาที</p>", icon("yes", 20), d.files, size_text(d.bytes), d.ms as f64 / 1000.0),
                    Err(e) => {
                        self.work.log(&format!("phaid: backup from the page: {e}"));
                        backup_failed(&e)
                    }
                };
                html("สำรองข้อมูล", "/phai/backup", backup_body(&self.work.backups(), Some(&done)), None)
            }
            ("/phai/install", _, _) | ("/phai/install/progress", _, _) if !on_cd => html("ติดตั้ง", "", done_body("เครื่องนี้ติดตั้งลงดิสก์แล้ว"), None),
            ("/phai/install", true, _) => match self.work.install_progress() {
                Some(Progress { finished: None, .. }) => Response::see_other("/phai/install/progress"),
                _ => html("ติดตั้ง", "/phai/install", install_body(&self.work.disks(), None, &[]), None),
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
                } else if field("erase") != "yes" {
                    Some("ติ๊กยืนยันก่อนว่าเข้าใจว่าทุกอย่างในดิสก์จะถูกลบ")
                } else if let Some((th, _)) = phai_install::answers::machine_problem(&hostname) {
                    Some(th)
                } else {
                    phai_install::answers::person_problem(&field("full_name"), &field("login"), &password, &again).map(|(_, th, _)| th)
                };
                if let Some(p) = problem {
                    return html("ติดตั้ง", "/phai/install", install_body(&disks, Some(p), &form), None);
                }
                let person = Person { full_name: field("full_name"), login: field("login"), password };
                match self.work.start_install(&disk, &hostname, &person) {
                    Ok(()) => Response::see_other("/phai/install/progress"),
                    Err(e) => {
                        self.work.log(&format!("phaid: install from the page: {e}"));
                        html("ติดตั้ง", "/phai/install", install_body(&disks, Some("เริ่มติดตั้งไม่ได้ ดูรายละเอียดได้ใน /var/log/phaid.log"), &form), None)
                    }
                }
            }
            ("/phai/install/progress", true, _) => match self.work.install_progress() {
                None => Response::see_other("/phai/install"),
                Some(p) => {
                    let refresh = if p.finished.is_none() { Some(2) } else { None };
                    html("กำลังติดตั้ง", "/phai/install", progress_body(&p), refresh)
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
                let op = form.iter().find(|(k, _)| k == "op").map(|(_, v)| v.as_str()).unwrap_or("");
                let sure = form.iter().any(|(k, v)| k == "sure" && v == "yes");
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
                let form = req.form();
                let field = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or("");
                let on = match field("do") {
                    "on" => true,
                    "off" => false,
                    _ => return Response::see_other("/phai/shares"),
                };
                let (services, dir) = (self.work.services().ok(), self.work.directory().ok());
                // turning off is asked again: people with files open lose them
                if !on && field("sure") != "yes" {
                    return html("แชร์ไฟล์", "/phai/shares", shares::body(services.as_ref(), dir.as_ref(), &self.machine_name(&host), Some(true), None), None);
                }
                let said = match self.work.service_switch("files", on) {
                    Ok(()) => (true, if on { "เปิดแชร์ไฟล์แล้ว" } else { "ปิดแชร์ไฟล์แล้ว" }.to_string()),
                    Err(e) => {
                        self.work.log(&format!("phaid: shared folders from the page: {e}"));
                        (false, "ทำไม่สำเร็จ ดูรายละเอียดได้ใน /var/log/phaid.log".to_string())
                    }
                };
                html("แชร์ไฟล์", "/phai/shares", shares::body(self.work.services().ok().as_ref(), dir.as_ref(), &self.machine_name(&host), None, Some((said.0, &said.1))), None)
            }
            ("/phai/power", true, _) => html("เปิดปิดเครื่อง", "/phai/power", power_body(None), None),
            ("/phai/power", false, "POST") => {
                let form = req.form();
                let field = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or("");
                let what = match field("do") {
                    "restart" => Power::Restart,
                    "shutdown" => Power::ShutDown,
                    _ => return html("เปิดปิดเครื่อง", "/phai/power", power_body(None), None),
                };
                if field("sure") != "yes" {
                    return html("เปิดปิดเครื่อง", "/phai/power", power_body(Some(what)), None);
                }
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

mod people;
mod shares;
#[cfg(test)]
mod tests;
