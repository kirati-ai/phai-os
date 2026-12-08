//! Phai Server's admin pages at `/phai/` (docs/admin.md): plain HTML in Thai, no JavaScript, for
//! any phone. [`Admin::handle`] turns a request into a page; the work behind the pages (the
//! machine's status, backups, the installer, power) is a [`Work`] that `phaid` gives, so every
//! page and every rule here is tested with a stand-in.

use phai_http::{Request, Response};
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

struct State {
    pin: String,
    sessions: Vec<(String, u64)>,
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
    signed_in: bool,
    on_cd: bool,
}

/// A whole page: the head, the menu, `body`; `refresh` seconds for pages that keep themselves current.
fn page(title: &str, here: &str, who: &Who, body: &str, refresh: Option<u32>) -> String {
    let mut nav = vec![("/phai/", "สถานะ", "ok")];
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
    let sign = if who.signed_in {
        format!("<form method=\"post\" action=\"/phai/logout\" class=\"sign\"><button>{}ออกจากระบบ</button></form>", icon("close", 16))
    } else {
        format!("<a href=\"/phai/login\" class=\"sign{}\">{}เข้าสู่ระบบ</a>", if here == "/phai/login" { " here" } else { "" }, icon("key", 16))
    };
    let meta = refresh.map(|s| format!("<meta http-equiv=\"refresh\" content=\"{s}\">")).unwrap_or_default();
    format!(
        "<!DOCTYPE html>\n<html lang=\"th\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">{meta}\
<title>{t}</title><link rel=\"icon\" href=\"/phai/favicon.svg\" type=\"image/svg+xml\"><link rel=\"icon\" href=\"/phai/icon-32.png\" sizes=\"32x32\">\
<link rel=\"apple-touch-icon\" href=\"/phai/icon-180.png\"><meta name=\"theme-color\" content=\"#000000\"><link rel=\"stylesheet\" href=\"/phai/style.css?v={v}\"></head>\
<body><div class=\"sky\" aria-hidden=\"true\"></div><header><a class=\"brand\" href=\"/phai/\"><img src=\"/phai/favicon.svg\" alt=\"\" width=\"30\" height=\"30\"><b>ไผ่</b></a>{sign}</header><nav>{links}</nav><main>{body}</main><script src=\"/phai/glass.js?v={v}\" defer></script></body></html>\n",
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
        ("ระบบ", escape(&m.os.name)),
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

fn login_body(message: Option<&str>) -> String {
    let msg = message.map(|m| format!("<p class=\"bad\">{}{m}</p>", icon("warning", 20))).unwrap_or_default();
    format!(
        "<h1>เข้าสู่ระบบ</h1>{msg}<form method=\"post\" action=\"/phai/login\"><label>PIN 6 หลักที่แสดงบนจอของเครื่อง<br>\
<input name=\"pin\" inputmode=\"numeric\" pattern=\"[0-9]*\" maxlength=\"6\" autocomplete=\"off\" autofocus></label><button>{key}เข้าสู่ระบบ</button></form>\
<p class=\"note\">PIN เปลี่ยนทุกครั้งที่เปิดเครื่อง</p>",
        key = icon("key", 20)
    )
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
    let mut out = String::from("<h1>ติดตั้ง Phai Server ลงดิสก์</h1>");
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

    fn signed_in(&self, req: &Request, now: u64) -> bool {
        let Some(token) = req.cookie(COOKIE) else { return false };
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.sessions.retain(|(_, until)| *until > now);
        st.sessions.iter().any(|(t, _)| *t == token)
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
        let right = pin.len() == st.pin.len() && pin.bytes().zip(st.pin.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0;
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
        let token = hex(&self.work.random());
        st.sessions.push((token.clone(), now + SESSION_SECONDS));
        Ok(token)
    }

    /// The machine's own name for the addresses people type (the Host header's name, without a
    /// port or `.local`, when phaid cannot say).
    fn machine_name(&self, host: &str) -> String {
        self.work.status().map(|s| s.machine.hostname).ok().filter(|h| good_hostname(h)).unwrap_or_else(|| host.split(':').next().unwrap_or("").trim_end_matches(".local").to_string())
    }

    /// The answer to one request at `now` (seconds since 1970).
    pub fn handle(&self, req: &Request, now: u64) -> Response {
        let method = req.method.as_str();
        let host = req.header("host").unwrap_or("phai.local").chars().filter(|c| c.is_ascii_graphic()).take(100).collect::<String>();
        let signed_in = self.signed_in(req, now);
        let on_cd = matches!(self.work.status(), Ok(Status { installed_on: None, .. }));
        let who = Who { signed_in, on_cd };
        let get = method == "GET" || method == "HEAD";
        let html = |title: &str, here: &str, body: String, refresh: Option<u32>| Response::html(200, page(title, here, &who, &body, refresh));
        if method == "POST" && Self::foreign(req) {
            return Response::html(403, page("ไม่อนุญาต", "", &who, &done_body("ไม่รับคำสั่งจากหน้าเว็บอื่น"), None));
        }
        let path = req.path.as_str();
        // pages that need a session send the asker to sign in first
        let needs_session = matches!(path, "/phai/people" | "/phai/shares" | "/phai/backup" | "/phai/install" | "/phai/install/progress" | "/phai/power" | "/phai/logout");
        if needs_session && !signed_in {
            return if get { Response::see_other("/phai/login") } else { Response::html(403, page("ไม่อนุญาต", "", &who, &done_body("ต้องเข้าสู่ระบบก่อน"), None)) };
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
                } else {
                    html("เข้าสู่ระบบ", "/phai/login", login_body(None), None)
                }
            }
            ("/phai/login", false, "POST") => {
                let pin = req.form().into_iter().find(|(k, _)| k == "pin").map(|(_, v)| v).unwrap_or_default();
                match self.try_pin(pin.trim(), now) {
                    Ok(token) => Response::see_other("/phai/").with("Set-Cookie", &format!("{COOKIE}={token}; Path=/phai/; Max-Age={SESSION_SECONDS}; HttpOnly; SameSite=Strict")),
                    Err(why) => Response::html(403, page("เข้าสู่ระบบ", "/phai/login", &who, &login_body(Some(&why)), None)),
                }
            }
            ("/phai/logout", false, "POST") => {
                if let Some(t) = req.cookie(COOKIE) {
                    self.state.lock().unwrap_or_else(|e| e.into_inner()).sessions.retain(|(s, _)| *s != t);
                }
                Response::see_other("/phai/").with("Set-Cookie", &format!("{COOKIE}=; Path=/phai/; Max-Age=0; HttpOnly; SameSite=Strict"))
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
                    html("ผู้ใช้และกลุ่ม", "/phai/people", done_body("อ่าน Phai Directory ไม่ได้ ดูรายละเอียดได้ใน /var/log/phaid.log"), None)
                }
            },
            ("/phai/people", false, "POST") => {
                let form = req.form();
                let dir = match self.work.directory() {
                    Ok(d) => d,
                    Err(_) => return html("ผู้ใช้และกลุ่ม", "/phai/people", done_body("อ่าน Phai Directory ไม่ได้ ดูรายละเอียดได้ใน /var/log/phaid.log"), None),
                };
                let op = form.iter().find(|(k, _)| k == "op").map(|(_, v)| v.as_str()).unwrap_or("");
                let sure = form.iter().any(|(k, v)| k == "sure" && v == "yes");
                if people::DELETES.contains(&op) && !sure {
                    return html("ผู้ใช้และกลุ่ม", "/phai/people", people::confirm_body(&dir, &form), None);
                }
                let result = people::change_json(&form).and_then(|c| self.work.directory_change(&c, "page"));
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
