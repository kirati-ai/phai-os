//! Mail: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in mail_ui.rs, which Phai Studio writes from mail.phf.
//!
//! Phai Mail (จดหมายไผ่), the management program of Phai Server's อีเมล role (`phai-mail-server serve`,
//! docs/mail.md ม4; blueprint 7.1 decision 55, role 1). It says how the role is and what people put
//! in their mail programs, shows the mail waiting to go out of the office, and writes only the
//! role's settings, `/etc/phai/mail.conf`, a line at a time (phai-mail-server reads it again within 2 s).
//! Turning it on and off is phaid's (`service-on name=mail`), which also makes the role's user, its
//! certificate and its firewall lines, and tells Phai DNS to answer the domain's MX.
//!
//! What it bears:
//! - The role off or never turned on: the window says so; the settings can still be made ready.
//! - A settings file made by hand with a mistake: the window says which line and writes nothing
//!   the role's own parser would refuse; lines it does not set (comments, the owner's own) stay.
//! - Typed values that are wrong (Thai in a domain, a size of 0 or 500, a port of 70000): refused
//!   with why in Thai, nothing written.
//! - Thousands of messages waiting: the queue's folder is read again only when it changes, the
//!   first [`QUEUE_SHOWN`] are listed and the rest counted.
//! - A domain or server name changed while the role is on: phaid is asked again, so the
//!   certificate gets the new names.

#![cfg_attr(not(unix), allow(dead_code))]

use crate::mail_ui::{clicked, MailEvents, FORM};
use phai_mail_server::queue::{Entry, State};
use phai_mail_server::settings::{Settings, MAX_MIB};
use phai_surface::{Control, Form, List, Live, Row};
use phai_ui::drawn::Program;
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime};

pub const SETTINGS: &str = "/etc/phai/mail.conf";
const STATUS: &str = "/run/phai-mail-server/status";
const DKIM: &str = "/run/phai-mail-server/dkim";
/// The role is on: its runlevel link (the link itself; it points at /etc/init.d).
const ON: &str = "/etc/runlevels/default/phai-mail-server";
const QUEUE: &str = "/var/lib/phai-mail/.queue";
const DNS_SETTINGS: &str = "/etc/phai/dns.conf";
const DHCP_SETTINGS: &str = "/etc/phai/dhcp.conf";
/// At most this many messages read and listed; the rest are counted.
pub const QUEUE_SHOWN: usize = 200;
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// The settings' keys the window writes, in the order a new file gets them.
const KEYS: [&str; 5] = ["domain", "hostname", "max-size", "send-out", "send-via"];

/// What the window knows of the machine, from its files (or given, in tests and pictures).
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub settings: String,
    /// The status file's fields; None when the role is not running.
    pub status: Option<BTreeMap<String, String>>,
    pub on: bool,
    /// This machine's name.
    pub host: String,
    /// The office's domain (Phai DNS's, else Phai DHCP's, else home.arpa).
    pub domain: String,
    /// The first messages waiting, oldest first, and how many there are in all.
    pub queue: Vec<Entry>,
    pub queued: usize,
    /// When it was read (seconds since 1970).
    pub now: u64,
    /// phai-mail-server's /run/phai-mail-server/dkim: `NAME TXT VALUE` for each domain (ม5).
    pub dkim: String,
}

fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A settings file's value for `key` (the last line with it), as written.
fn value(text: &str, key: &str) -> Option<String> {
    text.lines().filter_map(|l| l.split('#').next()?.split_once('=')).filter(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().to_string()).next_back()
}

impl Seen {
    #[cfg(unix)]
    pub fn read() -> Seen {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        let domain = [DNS_SETTINGS, DHCP_SETTINGS].iter().find_map(|f| value(&read(f), "domain").filter(|d| !d.is_empty())).unwrap_or_else(|| "home.arpa".into());
        let now = now();
        let (queue, queued) = read_queue(std::path::Path::new(QUEUE), now);
        Seen {
            settings: read(SETTINGS),
            status: std::fs::read_to_string(STATUS).ok().map(|t| phai_sys::parse_status(&t)),
            on: std::fs::symlink_metadata(ON).is_ok(),
            host: read("/etc/hostname").trim().to_string(),
            domain: domain.trim_end_matches('.').to_ascii_lowercase(),
            queue,
            queued,
            now,
            dkim: read(DKIM),
        }
    }

    /// An office's Server as an example (a picture of the window on Windows).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn example(now: u64) -> Seen {
        let q = |id: &str, from: &str, to: &[(&str, State, &str)], made: u64, tries: u32, next: u64| Entry {
            id: id.into(),
            from: from.into(),
            made,
            tries,
            next,
            warned: false,
            to: to.iter().map(|(a, s, said)| phai_mail_server::queue::Rcpt { addr: (*a).into(), state: *s, said: (*said).into() }).collect(),
        };
        Seen {
            settings: "send-out = yes\n".into(),
            status: Some(phai_sys::parse_status("state = serving\ndomains = home.arpa\nhostname = office-srv.home.arpa\nports = 25 143 465 587 993\nstarttls = yes\nsend-out = yes\npeople = 24\ngroups = 5\nqueue = 2\n")),
            on: true,
            host: "office-srv".into(),
            domain: "home.arpa".into(),
            queue: vec![
                q("1", "somchai@home.arpa", &[("sales@customer.example", State::Waiting, "451 4.7.1 greylisted, try again later"), ("boss@customer.example", State::Done, "250 ok")], now - 1800, 2, now + 840),
                q("2", "suda@home.arpa", &[("สมศรี@ร้านค้า.example", State::Waiting, "")], now - 60, 0, now),
            ],
            queued: 2,
            now,
            dkim: "# example\nphai._domainkey.home.arpa TXT v=DKIM1; k=rsa; p=MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAx3m1t0hQ5pEJ8g0fB2kq7yL9oQ1rN4sV6uW8xZ0aC2eG4iK6mO8qS0uY2wA4cE6gI8kM0oQ2sU4wY6aC8eG0iK2mO4qS6uW8yA0cE2gI4kM6oQ8sU0wY2aC4eG6iK8mO0qS2uW4yA6cE8gI0kM2oQ4sU6wY8aC0eG2iK4mO6qS8uW0yA2cE4gI6kM8oQ0sU2wY4aC6eG8iK0mO2qS4uW6yA8cE0gI2kM4oQ6sU8wY0aC2eG4iK6mO8qS0uW2yA4cE6gI8kM0oQ2sU4wY6aC8eG0iK2mO4qS6uW8yA0cE2gI4kM6oQ8sU0wIDAQAB\n".into(),
        }
    }
}

/// The queue's envelopes (`ID.env`), the first [`QUEUE_SHOWN`] by name (their names begin with
/// the time they came), and how many there are. Nothing in the folder is changed or removed.
pub fn read_queue(dir: &std::path::Path, now: u64) -> (Vec<Entry>, usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return (Vec::new(), 0) };
    let mut ids: Vec<String> = rd.filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".env").map(str::to_string)).collect();
    let all = ids.len();
    if ids.len() > QUEUE_SHOWN {
        ids.select_nth_unstable(QUEUE_SHOWN);
        ids.truncate(QUEUE_SHOWN);
    }
    ids.sort();
    let list = ids.iter().filter_map(|id| Entry::parse(id, &std::fs::read_to_string(dir.join(format!("{id}.env"))).ok()?, now)).collect();
    (list, all)
}

/// The settings as the role takes them, or what is wrong in Thai.
pub fn parsed(text: &str, domain: &str, host: &str) -> Result<Settings, String> {
    Settings::parse(text, domain, host).map_err(|w| format!("ไฟล์ตั้งค่า {SETTINGS} บรรทัด {} ไม่ถูก: {}", w[0].line, w[0].message))
}

/// The settings with `key`'s lines removed, then, when `v` is given, `key = v` where its first
/// line was (or at the end); everything else as it was.
pub fn set_key(text: &str, key: &str, v: Option<&str>) -> String {
    let mut out = String::new();
    let mut put = v.is_none();
    for l in text.lines() {
        let body = l.split('#').next().unwrap_or("");
        if body.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            if !put {
                out += &format!("{key} = {}\n", v.unwrap_or(""));
                put = true;
            }
            continue;
        }
        out += l;
        out.push('\n');
    }
    if !put {
        out += &format!("{key} = {}\n", v.unwrap_or(""));
    }
    out
}

fn name_ok(d: &str) -> bool {
    d.len() <= 253 && !d.is_empty() && d.split('.').all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'))
}

/// What the boxes ask, checked: the values to write (None: the line taken away), or why not in Thai.
#[derive(Debug, PartialEq)]
pub struct Typed {
    pub domain: Option<String>,
    pub hostname: Option<String>,
    pub max_size: Option<u64>,
    pub send_out: bool,
    pub send_via: Option<String>,
}

pub fn typed(domain: &str, hostname: &str, max_size: &str, send_out: bool, send_via: &str) -> Result<Typed, String> {
    let domains: Vec<String> = domain.split([' ', ',']).filter(|w| !w.is_empty()).map(|d| d.trim_end_matches('.').to_ascii_lowercase()).collect();
    if domains.len() > 16 {
        return Err("โดเมนของเมลได้ไม่เกิน 16 โดเมน".into());
    }
    for d in &domains {
        if !d.is_ascii() {
            return Err(format!("{d}: โดเมนภาษาไทยใส่แบบที่ขึ้นต้นด้วย xn-- (ตามที่จดโดเมนไว้)"));
        }
        if !name_ok(d) || !d.contains('.') {
            return Err(format!("{d} ไม่ใช่ชื่อโดเมน เช่น example.co.th"));
        }
    }
    let h = hostname.trim().trim_end_matches('.').to_ascii_lowercase();
    if !h.is_empty() && !name_ok(&h) {
        return Err(format!("{h} ไม่ใช่ชื่อเครื่อง เช่น mail.example.co.th"));
    }
    let size = max_size.trim();
    let max_size = if size.is_empty() {
        None
    } else {
        match size.parse::<u64>() {
            Ok(m) if (1..=MAX_MIB).contains(&m) => Some(m),
            _ => return Err(format!("ขนาดต่อฉบับเป็นตัวเลข 1 ถึง {MAX_MIB} MiB")),
        }
    };
    let via = send_via.trim().to_ascii_lowercase();
    if !via.is_empty() {
        let (host, port) = match via.rsplit_once(':') {
            Some((h, p)) => (h, p.parse::<u16>().ok().filter(|p| *p > 0)),
            None => (via.as_str(), Some(25)),
        };
        if port.is_none() {
            return Err("พอร์ตของเซิร์ฟเวอร์ที่ส่งผ่าน เป็นตัวเลข 1 ถึง 65535 เช่น smtp.isp.example:25".into());
        }
        if !name_ok(host.trim_end_matches('.')) {
            return Err(format!("{host} ไม่ใช่ชื่อเซิร์ฟเวอร์ เช่น smtp.isp.example"));
        }
    }
    Ok(Typed {
        domain: (!domains.is_empty()).then(|| domains.join(" ")),
        hostname: (!h.is_empty()).then_some(h),
        max_size,
        send_out,
        send_via: (!via.is_empty()).then_some(via),
    })
}

/// The settings' text with what was typed; every other line as it was.
pub fn with_typed(text: &str, t: &Typed) -> String {
    let size = t.max_size.map(|m| m.to_string());
    let values = [t.domain.as_deref(), t.hostname.as_deref(), size.as_deref(), Some(if t.send_out { "yes" } else { "no" }), t.send_via.as_deref()];
    KEYS.iter().zip(values).fold(text.to_string(), |acc, (k, v)| set_key(&acc, k, v))
}

/// "in 14 minutes" in Thai, from seconds.
fn after(secs: u64) -> String {
    match secs {
        0..=59 => "ภายในหนึ่งนาที".into(),
        60..=3599 => format!("อีก {} นาที", secs / 60),
        _ => format!("อีก {} ชั่วโมง", secs.div_ceil(3600)),
    }
}

/// The messages waiting, a row each: who it is still going to, then from whom, how many tries,
/// when the next is, and what the other side said last.
pub fn rows(queue: &[Entry], queued: usize, now: u64) -> Vec<Row> {
    let mut v: Vec<Row> = queue
        .iter()
        .filter(|e| e.waiting().next().is_some())
        .map(|e| {
            let waiting: Vec<&str> = e.waiting().map(|r| r.addr.as_str()).collect();
            let mut words = waiting.iter().take(2).copied().collect::<Vec<_>>().join(", ");
            if waiting.len() > 2 {
                words += &format!(" และอีก {} คน", waiting.len() - 2);
            }
            let mut more = format!("จาก {}", e.from);
            more += &if e.tries == 0 { " · ยังไม่ได้ลอง".to_string() } else { format!(" · ลองแล้ว {} ครั้ง", e.tries) };
            more += &format!(" · ครั้งต่อไป{}", if e.next <= now { "ตอนนี้".to_string() } else { format!(" {}", after(e.next - now)) });
            if let Some(said) = e.waiting().map(|r| r.said.as_str()).find(|s| !s.is_empty()) {
                more += &format!(" · {}", said.chars().take(80).collect::<String>());
            }
            Row::new(format!("q:{}", e.id), words).more(more).icon("mail")
        })
        .collect();
    if queued > queue.len() {
        v.push(Row::new("more", format!("และอีก {} ฉบับ", queued - queue.len())).more("แสดงเฉพาะ 200 ฉบับแรก"));
    }
    v
}

/// How the role is, in Thai.
pub fn state_words(on: bool, status: Option<&BTreeMap<String, String>>) -> String {
    let get = |k: &str| status.and_then(|s| s.get(k)).map(String::as_str).unwrap_or("");
    if !on {
        return "ปิดอยู่ กด เปิดใช้ ให้ทุกคนในออฟฟิศมีกล่องเมล ชื่อผู้ใช้@โดเมน".into();
    }
    if status.is_none() {
        return "เปิดแล้ว กำลังเริ่มทำงาน…".into();
    }
    match get("state") {
        "serving" => {
            let mut w = format!("รับเมลของ {} · คน {} กลุ่ม {}", get("domains").replace(' ', ", "), get("people"), get("groups"));
            w += if get("send-out") == "yes" { " · ส่งออกนอกออฟฟิศได้" } else { " · ใช้กันในออฟฟิศ ไม่ส่งออก" };
            if get("starttls") != "yes" {
                w += " · ยังไม่มีใบรับรอง: รับเมลได้ อ่านและส่งยังไม่ได้";
            }
            w
        }
        "settings" => format!("ตั้งค่าไม่ถูก: {}", get("reason")),
        s => format!("{s}: {}", get("reason")),
    }
}

/// What people put in their mail program: the server's name, its ports, their login and address.
/// What the DKIM box says: each domain's record (its name, then the TXT text), or why there is none.
pub fn dkim_words(file: &str, on: bool) -> String {
    let lines: Vec<String> = file
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let (name, txt) = l.split_once(" TXT ")?;
            Some(format!("{}  TXT\n\"{}\"", name.trim(), txt.trim()))
        })
        .take(20)
        .collect();
    if !lines.is_empty() {
        lines.join("\n\n")
    } else if on {
        "กำลังสร้างกุญแจลายเซ็นของโดเมน (ครั้งแรกใช้ไม่กี่วินาที)".into()
    } else {
        "เปิดใช้แล้ว ระบบจะสร้างกุญแจลายเซ็นให้แต่ละโดเมนเอง".into()
    }
}

pub fn how_words(s: &Settings, status: Option<&BTreeMap<String, String>>) -> (String, String) {
    let host = status.and_then(|s| s.get("hostname")).filter(|h| !h.is_empty()).cloned().unwrap_or_else(|| s.hostname.clone());
    (
        format!("ตั้งโปรแกรมเมล: เซิร์ฟเวอร์ {host} · รับ IMAP พอร์ต 993 · ส่งพอร์ต 587"),
        format!("ชื่อผู้ใช้และรหัสผ่านเดียวกับที่เข้าเครื่อง · ที่อยู่เมล ชื่อผู้ใช้@{}", s.domains[0]),
    )
}

#[cfg(unix)]
fn stamps() -> [Option<SystemTime>; 4] {
    let m = |p: &str| std::fs::symlink_metadata(p).and_then(|m| m.modified()).ok();
    [m(SETTINGS), m(STATUS), m(ON), m(QUEUE)]
}

#[cfg(not(unix))]
fn stamps() -> [Option<SystemTime>; 4] {
    [None; 4]
}

pub struct Mail {
    live: Live,
    pub seen: Seen,
    pub settings: Result<Settings, String>,
    real: bool,
    looked: Instant,
    stamps: [Option<SystemTime>; 4],
    job: Option<std::sync::mpsc::Receiver<String>>,
    confirm: bool,
}

impl Mail {
    pub fn new(seen: Seen, real: bool) -> Mail {
        let mut live = Live::default();
        // in the language the desktop shows (mail.en.phs) and its look: the form's sheet over Phai OS's own (Phai Studio)
        crate::mail_ui::set_language(&mut live, &phai_surface::words::language());
        live.css = crate::mail_ui::sheet();
        let settings = parsed(&seen.settings, &seen.domain, &seen.host);
        let mut m = Mail { live, seen, settings, real, looked: Instant::now(), stamps: stamps(), job: None, confirm: false };
        m.show(true);
        m
    }

    fn show(&mut self, boxes: bool) {
        let state = match &self.settings {
            Err(why) => why.clone(),
            Ok(_) => state_words(self.seen.on, self.seen.status.as_ref()),
        };
        self.live.set_text("state", state);
        self.live.set_text("toggle", if self.confirm { "ยืนยันปิด" } else if self.seen.on { "ปิดใช้" } else { "เปิดใช้" });
        if let Ok(s) = &self.settings {
            let (a, b) = how_words(s, self.seen.status.as_ref());
            self.live.set_text("how", a);
            self.live.set_text("how2", b);
        }
        let dkim = dkim_words(&self.seen.dkim, self.seen.on);
        if self.live.edits.get("dkim").map(|e| e.text.as_str()) != Some(dkim.as_str()) {
            // read from its start: the record's name first
            let mut e = phai_surface::edit::Edit::new(dkim);
            e.caret = 0;
            e.top = 0;
            self.live.edits.insert("dkim".into(), e);
        }
        let chosen = self.live.chosen("queue").map(|r| r.id.clone());
        let mut list = List::new(rows(&self.seen.queue, self.seen.queued, self.seen.now));
        list.chosen = chosen.and_then(|id| list.rows.iter().position(|r| r.id == id));
        self.live.lists.insert("queue".into(), list);
        if boxes {
            // the file's own words: an empty box follows the office (its domain, the machine's name)
            let t = &self.seen.settings;
            for (id, key) in [("domain", "domain"), ("hostname", "hostname"), ("max_size", "max-size"), ("send_via", "send-via")] {
                self.live.edits.insert(id.into(), phai_surface::edit::Edit::new(value(t, key).unwrap_or_default()));
            }
            if self.settings.as_ref().is_ok_and(|s| s.send_out) {
                self.live.checked.insert("send_out".into());
            } else {
                self.live.checked.remove("send_out");
            }
        }
    }

    fn text(&self, id: &str) -> String {
        self.live.edits.get(id).map(|e| e.text.clone()).unwrap_or_default()
    }

    fn say(&mut self, s: impl Into<String>) {
        self.live.set_text("said", s);
    }

    fn read_again(&mut self, boxes: bool) {
        #[cfg(unix)]
        if self.real {
            self.seen = Seen::read();
        }
        self.settings = parsed(&self.seen.settings, &self.seen.domain, &self.seen.host);
        self.show(boxes);
    }

    /// The settings written (whole, then renamed into place); phai-mail-server reads them within 2 s.
    /// `names`: a domain or the server's name changed, so the certificate is made again (phaid).
    fn write(&mut self, text: &str, done: &str, names: bool) {
        if let Err(why) = parsed(text, &self.seen.domain, &self.seen.host) {
            self.say(why);
            return;
        }
        if !self.real {
            self.seen.settings = text.to_string();
            self.read_again(false);
            self.say(done);
            return;
        }
        let r = std::fs::create_dir_all("/etc/phai").and_then(|_| std::fs::write(format!("{SETTINGS}.new"), text)).and_then(|_| std::fs::rename(format!("{SETTINGS}.new"), SETTINGS));
        match r {
            Ok(()) => {
                if names && self.seen.on && self.job.is_none() {
                    // the certificate gets the new names: phaid makes it again (the role stays on)
                    let (tx, rx) = std::sync::mpsc::channel();
                    self.job = Some(rx);
                    std::thread::spawn(move || {
                        let _ = tx.send(match turn(true) {
                            w if w.starts_with("ทำไม่สำเร็จ") => w,
                            _ => "บันทึกแล้ว ใบรับรองมีชื่อใหม่แล้ว".into(),
                        });
                    });
                }
                self.read_again(false);
                self.say(if self.seen.on { done.to_string() } else { format!("{done} จะใช้เมื่อเปิดใช้") });
            }
            Err(e) => self.say(format!("บันทึกไม่ได้: {e}")),
        }
    }
}

impl MailEvents for Mail {
    fn toggle(&mut self, _sender: &Control) {
        if self.job.is_some() {
            self.say("กำลังทำอยู่ รอสักครู่");
            return;
        }
        let on = !self.seen.on;
        if !on && !self.confirm {
            self.confirm = true;
            self.say("กด ยืนยันปิด เพื่อหยุดรับและส่งเมล เมลที่มีอยู่ยังเก็บไว้");
            self.show(false);
            return;
        }
        self.confirm = false;
        self.say(if on { "กำลังเปิดใช้: ทำผู้ใช้ ใบรับรอง และไฟร์วอลล์…" } else { "กำลังปิดใช้…" });
        let (tx, rx) = std::sync::mpsc::channel();
        self.job = Some(rx);
        let real = self.real;
        std::thread::spawn(move || {
            let _ = tx.send(if real { turn(on) } else { String::new() });
        });
        self.show(false);
    }

    fn save(&mut self, _sender: &Control) {
        let t = match typed(&self.text("domain"), &self.text("hostname"), &self.text("max_size"), self.live.checked.contains("send_out"), &self.text("send_via")) {
            Ok(t) => t,
            Err(why) => return self.say(why),
        };
        let names = value(&self.seen.settings, "domain") != t.domain || value(&self.seen.settings, "hostname") != t.hostname;
        let text = with_typed(&self.seen.settings, &t);
        if text == self.seen.settings {
            return self.say("ไม่มีอะไรเปลี่ยน");
        }
        let done = if t.send_out { "บันทึกแล้ว เมลถึงคนนอกออฟฟิศจะส่งออกไป" } else { "บันทึกแล้ว เมลใช้กันในออฟฟิศ ไม่ส่งออกไปข้างนอก" };
        self.write(&text, done, names);
    }
}

/// phaid turns the role on or off (as จัดการเซิร์ฟเวอร์ does): its answer in Thai.
#[cfg(unix)]
fn turn(on: bool) -> String {
    let cmd = if on { "service-on" } else { "service-off" };
    match phai_ipc::call_with(cmd, vec![("name".into(), phai_json::Value::from("mail"))], Some(Duration::from_secs(60))) {
        Ok(v) if on => {
            let note = v.get("note").and_then(|n| n.as_str()).unwrap_or("");
            if note.contains("certificate") {
                format!("เปิดใช้แล้ว แต่ทำใบรับรองไม่ได้ ({note}): รับเมลได้ อ่านและส่งยังไม่ได้")
            } else {
                "เปิดใช้แล้ว ทุกคนในออฟฟิศมีกล่องเมลแล้ว".into()
            }
        }
        Ok(_) => "ปิดใช้แล้ว เมลที่มีอยู่ยังเก็บไว้".into(),
        Err(e) => format!("ทำไม่สำเร็จ: {e}"),
    }
}

#[cfg(not(unix))]
fn turn(_: bool) -> String {
    String::new()
}

impl Program for Mail {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::mail_ui::OWN_SIZE
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        clicked(self, c);
    }

    fn tick(&mut self) -> bool {
        let mut again = false;
        if let Some(rx) = &self.job {
            if let Ok(words) = rx.try_recv() {
                self.job = None;
                self.read_again(true);
                if !words.is_empty() {
                    self.say(words);
                }
                again = true;
            }
        }
        if self.real && self.looked.elapsed() >= LOOK_EVERY {
            self.looked = Instant::now();
            let s = stamps();
            if s != self.stamps {
                self.stamps = s;
                // the boxes as they were: what is being typed is not taken away
                self.read_again(false);
                again = true;
            }
        }
        again
    }

    fn busy(&self) -> bool {
        self.job.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    #[test]
    fn a_setting_is_set_moved_and_removed_and_the_rest_kept() {
        let t = "# mine\ndomain = a.example\nmax-size = 10 # small\nsend-out = no\n";
        assert_eq!(set_key(t, "send-out", Some("yes")), "# mine\ndomain = a.example\nmax-size = 10 # small\nsend-out = yes\n");
        assert_eq!(set_key(t, "max-size", None), "# mine\ndomain = a.example\nsend-out = no\n");
        assert_eq!(set_key(t, "send-via", Some("smtp.isp.example")), format!("{t}send-via = smtp.isp.example\n"));
        // two lines of one key made by hand: one is left, where the first was
        assert_eq!(set_key("domain = a.example\nx\ndomain = b.example\n", "domain", Some("c.example")), "domain = c.example\nx\n");
        assert_eq!(value("domain = a.example # first\n", "domain").as_deref(), Some("a.example"));
    }

    #[test]
    fn what_is_typed_is_checked() {
        let t = typed(" Example.co.th, office.example.co.th ", "", "30", true, "SMTP.isp.example:587").unwrap();
        assert_eq!(t, Typed { domain: Some("example.co.th office.example.co.th".into()), hostname: None, max_size: Some(30), send_out: true, send_via: Some("smtp.isp.example:587".into()) });
        assert!(typed("ร้าน.com", "", "", false, "").unwrap_err().contains("xn--"));
        assert!(typed("localhost", "", "", false, "").is_err(), "a domain has a dot");
        assert!(typed("", "mail_server", "", false, "").is_err());
        assert!(typed("", "", "0", false, "").is_err() && typed("", "", "500", false, "").is_err() && typed("", "", "ยี่สิบ", false, "").is_err());
        assert!(typed("", "", "", false, "smtp.isp.example:70000").is_err());
        assert!(typed("", "", "", false, "smtp isp").is_err());
        let many = (0..17).map(|i| format!("d{i}.example")).collect::<Vec<_>>().join(" ");
        assert!(typed(&many, "", "", false, "").is_err());
        // every value typed is one phai-mail-server's own parser takes
        let t = typed("example.co.th", "mx1.example.co.th", "100", true, "relay.example:2525").unwrap();
        let s = Settings::parse(&with_typed("", &t), "home.arpa", "srv").unwrap();
        assert_eq!((s.hostname.as_str(), s.max_size, s.send_out, s.send_via), ("mx1.example.co.th", 100 << 20, true, Some(("relay.example".to_string(), 2525))));
        // all empty and off: only send-out = no is written
        assert_eq!(with_typed("", &typed("", "", "", false, "").unwrap()), "send-out = no\n");
    }

    #[test]
    fn the_window_and_its_queue() {
        let w = Mail::new(Seen::example(NOW), false);
        assert_eq!(w.live.text["state"], "รับเมลของ home.arpa · คน 24 กลุ่ม 5 · ส่งออกนอกออฟฟิศได้");
        assert_eq!(w.live.text["how"], "ตั้งโปรแกรมเมล: เซิร์ฟเวอร์ office-srv.home.arpa · รับ IMAP พอร์ต 993 · ส่งพอร์ต 587");
        assert!(w.live.text["how2"].ends_with("ชื่อผู้ใช้@home.arpa"));
        assert!(w.live.checked.contains("send_out"));
        let rows = &w.live.lists["queue"].rows;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].words, "sales@customer.example", "the one already sent is not waiting");
        assert_eq!(rows[0].more, "จาก somchai@home.arpa · ลองแล้ว 2 ครั้ง · ครั้งต่อไป อีก 14 นาที · 451 4.7.1 greylisted, try again later");
        assert_eq!(rows[1].more, "จาก suda@home.arpa · ยังไม่ได้ลอง · ครั้งต่อไปตอนนี้");
        // more than are read: counted
        let r = rows_of(&Seen { queued: 900, ..Seen::example(NOW) });
        assert_eq!(r.last().unwrap().words, "และอีก 898 ฉบับ");
    }

    fn rows_of(s: &Seen) -> Vec<Row> {
        rows(&s.queue, s.queued, s.now)
    }

    #[test]
    fn saving_and_turning() {
        let mut w = Mail::new(Seen::example(NOW), false);
        w.live.edits.insert("max_size".into(), phai_surface::edit::Edit::new("40"));
        w.live.checked.remove("send_out");
        MailEvents::save(&mut w, FORM.get("save").unwrap());
        assert_eq!(w.seen.settings, "send-out = no\nmax-size = 40\n");
        assert!(w.live.text["said"].contains("ไม่ส่งออก"));
        MailEvents::save(&mut w, FORM.get("save").unwrap());
        assert_eq!(w.live.text["said"], "ไม่มีอะไรเปลี่ยน");
        w.live.edits.insert("max_size".into(), phai_surface::edit::Edit::new("0"));
        MailEvents::save(&mut w, FORM.get("save").unwrap());
        assert!(w.live.text["said"].contains("1 ถึง 100") && w.seen.settings.contains("max-size = 40"));
        // off is asked twice
        MailEvents::toggle(&mut w, FORM.get("toggle").unwrap());
        assert_eq!(w.live.text["toggle"], "ยืนยันปิด");
        assert!(w.job.is_none());
        MailEvents::toggle(&mut w, FORM.get("toggle").unwrap());
        assert!(w.job.is_some());
    }

    #[test]
    fn the_state_in_words() {
        let st = Seen::example(NOW).status.unwrap();
        assert!(state_words(false, Some(&st)).starts_with("ปิดอยู่"));
        assert_eq!(state_words(true, None), "เปิดแล้ว กำลังเริ่มทำงาน…");
        let no_cert = phai_sys::parse_status("state = serving\ndomains = home.arpa example.co.th\nstarttls = no\nsend-out = no\npeople = 3\ngroups = 1\n");
        assert_eq!(state_words(true, Some(&no_cert)), "รับเมลของ home.arpa, example.co.th · คน 3 กลุ่ม 1 · ใช้กันในออฟฟิศ ไม่ส่งออก · ยังไม่มีใบรับรอง: รับเมลได้ อ่านและส่งยังไม่ได้");
        // a file made by hand with a mistake: the window says the line
        let w = Mail::new(Seen { settings: "max-size = lots\n".into(), ..Seen::example(NOW) }, false);
        assert!(w.live.text["state"].contains("บรรทัด 1"));
    }

    #[test]
    fn the_queue_folder_is_read_and_left_alone() {
        let dir = std::env::temp_dir().join(format!("phai-roles-mail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..(QUEUE_SHOWN + 5) {
            let e = Entry::new(&format!("{:05}", i), "a@home.arpa", &["b@far.example".to_string()], NOW);
            std::fs::write(dir.join(format!("{:05}.env", i)), e.text()).unwrap();
        }
        std::fs::write(dir.join("broken.env"), "not an envelope").unwrap();
        std::fs::write(dir.join("00000"), "the message").unwrap();
        let (list, all) = read_queue(&dir, NOW);
        assert_eq!(all, QUEUE_SHOWN + 6);
        assert_eq!(list.len(), QUEUE_SHOWN);
        assert_eq!(list[0].id, "00000", "the oldest first");
        assert!(dir.join("broken.env").exists(), "nothing changed");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(read_queue(&dir, NOW), (Vec::new(), 0));
    }

    #[test]
    fn the_dkim_records_words() {
        let file = "# comment\nphai._domainkey.home.arpa TXT v=DKIM1; k=rsa; p=AAAA\nphai._domainkey.office.co.th TXT v=DKIM1; k=rsa; p=BBBB\nbroken line\n";
        assert_eq!(dkim_words(file, true), "phai._domainkey.home.arpa  TXT\n\"v=DKIM1; k=rsa; p=AAAA\"\n\nphai._domainkey.office.co.th  TXT\n\"v=DKIM1; k=rsa; p=BBBB\"");
        assert!(dkim_words("", true).starts_with("กำลังสร้าง"));
        assert!(dkim_words("", false).starts_with("เปิดใช้แล้ว"));
        let w = Mail::new(Seen::example(NOW), false);
        let e = &w.live.edits["dkim"];
        assert!(e.text.starts_with("phai._domainkey.home.arpa  TXT\n\"v=DKIM1;"));
        assert_eq!((e.caret, e.top), (0, 0), "read from its start");
    }
}
