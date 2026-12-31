//! ใบรับรองไผ่ · Phai Certificates (`phai-roles cert`, blueprint 10.3 บร5): the window of Phai Server's
//! ศูนย์ใบรับรองภายใน role. It reads phaid's files (`/etc/phai/tls`: the authority, the register `issued` and the
//! list `revoked`) and asks phaid to revoke (`cert-revoke`) and to make a certificate from a device's request
//! (`cert-issue`), so every certificate is made, written down and revoked in one place. The form is cert.phf,
//! designed in Phai Studio; Studio writes cert_ui.rs.

#![cfg_attr(not(unix), allow(dead_code))]

use crate::cert_ui::{clicked, CertEvents, FORM};
use phai_surface::{Control, Form, List, Live, Row};
use phai_ui::drawn::Program;
use std::time::{Duration, Instant, SystemTime};

const DIR: &str = "/etc/phai/tls";
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// Rows shown at once, newest first (the register only grows: years of renewals).
const SHOWN: usize = 500;
/// "Near its end": this many days or fewer left.
const NEAR_DAYS: i64 = 30;
const DAY: i64 = 86400;

/// What the window shows, as read.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub issued: String,
    pub revoked: String,
    /// The authority's common name and its end.
    pub ca: Option<(String, i64)>,
    pub now: i64,
    /// บร5ข: where the move to a new authority stands, the other one's name, and how many of the
    /// office's machines took the new one (of how many).
    pub phase: Phase,
    pub other: Option<String>,
    pub taken: usize,
    pub machines: usize,
    /// The SHA-256 of the authority the admin pages give people (the new one while the office moves
    /// to it, as phaid's Work::ca), shown so it can be compared with the pages' before it is trusted.
    pub print: Option<[u8; 32]>,
}

/// The move between authorities, as phaid's files say (crates/phaid/src/ca_move.rs).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    One,
    Prepared,
    Moved,
}

impl Phase {
    /// The step that comes next, as phaid's `ca-step` names it, and its button's words.
    fn step(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Phase::One => ("prepare", "เตรียม CA ใหม่", "ยืนยันเตรียม CA ใหม่"),
            Phase::Prepared => ("switch", "ใช้ CA ใหม่", "ยืนยันใช้ CA ใหม่"),
            Phase::Moved => ("retire", "เลิกใช้ CA เก่า", "ยืนยันเลิกใช้ CA เก่า"),
        }
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn ca_name(c: &phai_tls::cert::Cert) -> String {
    let subj = c.subject();
    let at = subj.windows(5).position(|w| w == [0x06, 0x03, 0x55, 0x04, 0x03]);
    at.and_then(|a| {
        let len = *subj.get(a + 6)? as usize;
        Some(String::from_utf8_lossy(subj.get(a + 7..a + 7 + len)?).into_owned())
    })
    .unwrap_or_default()
}

/// What the window reads, by size and time: looked at every 2 s, read only when one changed (a
/// register of thousands of lines is not read again while nothing is added).
fn stamp() -> Vec<Option<(u64, SystemTime)>> {
    ["issued", "revoked", "ca.der", "ca-next.der", "ca-old.der", "ca-next-taken"]
        .iter()
        .map(|f| format!("{DIR}/{f}"))
        .chain(std::iter::once("/etc/phai/link/machines".to_string()))
        .map(|f| std::fs::metadata(f).ok().and_then(|m| Some((m.len(), m.modified().ok()?))))
        .collect()
}

impl Seen {
    pub fn read() -> Seen {
        let cert = |f: &str| std::fs::read(format!("{DIR}/{f}")).ok().and_then(|d| phai_tls::cert::Cert::parse(&d));
        let ca = cert("ca.der").map(|c| (ca_name(&c), c.not_after));
        let (phase, other) = match (cert("ca-next.der"), cert("ca-old.der")) {
            (Some(n), _) => (Phase::Prepared, Some(ca_name(&n))),
            (None, Some(o)) => (Phase::Moved, Some(ca_name(&o))),
            _ => (Phase::One, None),
        };
        let given = std::fs::read(format!("{DIR}/ca-next.der")).or_else(|_| std::fs::read(format!("{DIR}/ca.der"))).ok();
        let lines = |f: &str| std::fs::read_to_string(f).unwrap_or_default().lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')).count();
        Seen {
            issued: std::fs::read_to_string(format!("{DIR}/issued")).unwrap_or_default(),
            revoked: std::fs::read_to_string(format!("{DIR}/revoked")).unwrap_or_default(),
            ca,
            now: now(),
            phase,
            other,
            taken: lines(&format!("{DIR}/ca-next-taken")),
            machines: lines("/etc/phai/link/machines"),
            print: given.map(|d| phai_crypto::Sha256::digest(&d)),
        }
    }

    /// A register to draw and test with (Windows, `--picture`).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn example(now: i64) -> Seen {
        let issued = [
            format!("a6cf328de17ebf67271463e6a6164f5e\t{}\tadmin pages\tphai-server,phai-server.local,192.168.1.10", now - 80 * DAY),
            format!("b1\t{}\tadmin pages\tphai-server,phai-server.local,192.168.1.10", now + 85 * DAY),
            format!("c3050a98ea993ce26dfc7288cf31ded6\t{}\tprint\tphai-server,phai-server.local", now + 20 * DAY),
            format!("d4\t{}\tmail\tmail.office.home.arpa", now + 70 * DAY),
            format!("e5\t{}\tmachine\tdesk-01.local", now + 60 * DAY),
            format!("f6\t{}\tmachine\tdesk-02.local", now + 75 * DAY),
            format!("a7\t{}\tby hand\tnas.office.home.arpa,192.168.1.20", now + 300 * DAY),
        ]
        .join("\n");
        Seen { issued, revoked: format!("e5\t{}\tleft the office\n", now - DAY), ca: Some(("Phai Server CA phai-server".into(), now + 3600 * DAY)), now, machines: 5, print: Some(phai_crypto::Sha256::digest(b"example")), ..Seen::default() }
    }
}

/// A day as Thai people write it: 14 ธ.ค. 2569 (the Buddhist year).
pub fn thai_date(unix: i64) -> String {
    const M: [&str; 12] = ["ม.ค.", "ก.พ.", "มี.ค.", "เม.ย.", "พ.ค.", "มิ.ย.", "ก.ค.", "ส.ค.", "ก.ย.", "ต.ค.", "พ.ย.", "ธ.ค."];
    let z = unix.div_euclid(DAY) + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{d} {} {}", M[(m - 1) as usize], y + 543)
}

/// How long is left, in words.
fn left_words(secs: i64) -> String {
    let days = secs.div_euclid(DAY);
    if days >= 365 {
        let (y, m) = (days / 365, days % 365 / 30);
        if m > 0 { format!("อีก {y} ปี {m} เดือน") } else { format!("อีก {y} ปี") }
    } else if days >= 60 {
        format!("อีก {} เดือน", days / 30)
    } else {
        format!("อีก {days} วัน")
    }
}

/// What a certificate is for, in Thai.
fn role_words(role: &str) -> String {
    match role {
        "admin pages" => "หน้าจัดการและฐานข้อมูล".into(),
        "web" => "เว็บไซต์".into(),
        "mail" => "อีเมล".into(),
        "print" => "งานพิมพ์".into(),
        "vpn gate" => "ทางเข้าออฟฟิศ".into(),
        "machine" => "เครื่องในออฟฟิศ".into(),
        "by hand" => "ออกด้วยมือ".into(),
        "acme" => "ขอเองผ่าน ACME".into(),
        other => other.to_string(),
    }
}

/// One line of the register, and where it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub serial: String,
    pub until: i64,
    pub role: String,
    pub names: String,
    pub state: State,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Good,
    Near,
    Expired,
    Replaced,
    Revoked,
}

/// The register read, newest first: each line's state, a role's older certificate `Replaced` by its newer one
/// (phaid makes a role's again before its end), a machine's or a device's kept apart by its names.
pub fn entries(s: &Seen) -> Vec<Entry> {
    let revoked: std::collections::HashSet<&str> = s.revoked.lines().filter_map(|l| l.split('\t').next()).filter(|x| !x.is_empty()).collect();
    let mut seen_keys = std::collections::HashSet::new();
    let mut out = Vec::new();
    for l in s.issued.lines().rev() {
        let f: Vec<&str> = l.split('\t').collect();
        let (Some(serial), Some(until), Some(role)) = (f.first(), f.get(1).and_then(|u| u.parse::<i64>().ok()), f.get(2)) else { continue };
        let names = f.get(3).copied().unwrap_or("");
        // a role is one certificate at a time; a machine or a device is one per name
        let key = if matches!(*role, "machine" | "by hand" | "acme") { format!("{role}\t{names}") } else { role.to_string() };
        let newest = seen_keys.insert(key);
        let state = if revoked.contains(serial) {
            State::Revoked
        } else if until <= s.now {
            State::Expired
        } else if !newest {
            State::Replaced
        } else if until - s.now <= NEAR_DAYS * DAY {
            State::Near
        } else {
            State::Good
        };
        out.push(Entry { serial: serial.to_string(), until, role: role.to_string(), names: names.to_string(), state });
    }
    out
}

/// The rows the list shows: those matching `find` (names, what it is for, the serial), those near their end only
/// when `near`; at most SHOWN.
pub fn rows(s: &Seen, find: &str, near: bool) -> (Vec<Row>, usize) {
    let find = find.trim().to_lowercase();
    let all: Vec<Entry> = entries(s)
        .into_iter()
        .filter(|e| !near || e.state == State::Near)
        .filter(|e| find.is_empty() || e.names.to_lowercase().contains(&find) || role_words(&e.role).contains(&find) || e.role.contains(&find) || e.serial.starts_with(&find))
        .collect();
    let count = all.len();
    let rows = all
        .into_iter()
        .take(SHOWN)
        .map(|e| {
            let (icon, state) = match e.state {
                State::Good => ("ok", format!("ใช้ได้ถึง {} ({})", thai_date(e.until), left_words(e.until - s.now))),
                State::Near => ("warning", format!("ใกล้หมด {} ({})", thai_date(e.until), left_words(e.until - s.now))),
                State::Expired => ("error", format!("หมดอายุแล้ว {}", thai_date(e.until))),
                State::Replaced => ("restart", "มีใบใหม่แทนแล้ว".to_string()),
                State::Revoked => ("cancel", "เพิกถอนแล้ว".to_string()),
            };
            let first = e.names.split(',').next().unwrap_or("").to_string();
            let mut r = Row::new(&e.serial, &format!("{} · {}", if first.is_empty() { "-" } else { &first }, role_words(&e.role)));
            r.more = format!("{state} · {}", &e.serial[..e.serial.len().min(16)]);
            r.icon = icon.into();
            r
        })
        .collect();
    (rows, count)
}

/// The authority's line and, a year or less before its end, the warning.
pub fn ca_words(s: &Seen) -> (String, Option<String>) {
    match &s.ca {
        None => ("ยังไม่มีใบรับรองกลาง phaid ทำให้เมื่อเปิดบริการที่ใช้ HTTPS".into(), None),
        Some((name, end)) => {
            let line = format!("ใบรับรองกลาง {name} · หมดอายุ {} ({})", thai_date(*end), left_words(end - s.now));
            let warn = (end - s.now <= 365 * DAY).then(|| {
                format!("ใบรับรองกลางจะหมดอายุใน {} วัน ทุกใบที่ออกจะใช้ไม่ได้พร้อมกัน ให้ทำใบรับรองกลางใหม่และแจกให้ทุกเครื่องก่อนวันนั้น", (end - s.now).max(0) / DAY)
            });
            (line, warn)
        }
    }
}

/// The fingerprint as the admin pages write it (pairs of hex digits, a colon between), 16 pairs a
/// line here; nothing where there is no authority.
pub fn print_words(s: &Seen) -> String {
    let Some(h) = s.print else { return String::new() };
    let pairs: Vec<String> = h.iter().map(|b| format!("{b:02X}")).collect();
    let lines: Vec<String> = pairs.chunks(16).map(|c| c.join(":")).collect();
    format!("ลายนิ้วมือ SHA-256 ของใบที่หน้าเว็บแจก (เทียบก่อนติดตั้ง):\n{}", lines.join("\n"))
}

/// Where the move stands, in words, and the line's kind (a warning while the authority nears its end).
pub fn move_words(s: &Seen) -> String {
    let other = s.other.as_deref().unwrap_or("");
    match s.phase {
        Phase::One => "เปลี่ยน CA ได้ 3 ขั้น โดยออฟฟิศทำงานต่อได้ตลอด ทำเมื่อกุญแจ CA อาจหลุด หรือ CA ใกล้หมดอายุ".into(),
        Phase::Prepared => format!("ขั้น 1 จาก 3 เสร็จ: แจก {other} แล้ว เครื่องในออฟฟิศรับแล้ว {} จาก {} มือถือและ Windows ให้ลงจากหน้า /phai/ca", s.taken.min(s.machines.max(s.taken)), s.machines.max(s.taken)),
        Phase::Moved => format!("ขั้น 2 จาก 3 เสร็จ: CA ใหม่ออกใบอยู่ ใบจาก {other} ยังใช้ได้จนกว่าจะเลิกใช้"),
    }
}

pub struct Cert {
    live: Live,
    seen: Seen,
    real: bool,
    looked: Instant,
    stamped: Vec<Option<(u64, SystemTime)>>,
    shown_for: (String, bool),
    confirm: Option<String>,
    /// the move's step pressed once, waiting for its confirm
    step_confirm: bool,
    job: Option<std::sync::mpsc::Receiver<(String, Option<String>)>>,
}

impl Cert {
    pub fn new(seen: Seen, real: bool) -> Cert {
        let mut live = Live::default();
        crate::cert_ui::set_language(&mut live, &phai_surface::words::language());
        live.css = crate::cert_ui::sheet();
        let stamped = if real { stamp() } else { vec![] };
        let mut c = Cert { live, seen, real, looked: Instant::now(), stamped, shown_for: (String::new(), false), confirm: None, step_confirm: false, job: None };
        c.show();
        c
    }

    fn text(&self, id: &str) -> String {
        self.live.edits.get(id).map(|e| e.text.clone()).unwrap_or_default()
    }

    fn say(&mut self, s: impl Into<String>) {
        self.live.set_text("said", s);
    }

    fn show(&mut self) {
        let (line, warn) = ca_words(&self.seen);
        self.live.set_text("state", line);
        self.live.set_text("print", print_words(&self.seen));
        // the warning takes the move's place only before a move has begun
        match warn.filter(|_| self.seen.phase == Phase::One) {
            Some(w) => {
                self.live.hidden.remove("warn");
                self.live.hidden.insert("moving".into());
                self.live.set_text("warn", w);
            }
            None => {
                self.live.hidden.insert("warn".into());
                self.live.hidden.remove("moving");
                self.live.set_text("moving", move_words(&self.seen));
            }
        }
        let (_, words, sure) = self.seen.phase.step();
        self.live.set_text("ca_step", if self.step_confirm { sure } else { words });
        if self.seen.ca.is_none() {
            self.live.hidden.insert("ca_step".into());
        } else {
            self.live.hidden.remove("ca_step");
        }
        self.live.set_text("revoke", if self.confirm.is_some() { "ยืนยันเพิกถอน" } else { "เพิกถอน" });
        let find = self.text("search");
        let near = self.live.checked.contains("near");
        let (rows, count) = rows(&self.seen, &find, near);
        let chosen = self.live.chosen("certs").map(|r| r.id.clone());
        let mut list = List::new(rows);
        list.chosen = chosen.and_then(|c| list.rows.iter().position(|r| r.id == c));
        self.live.lists.insert("certs".into(), list);
        self.live.set_text("l_list", if count > SHOWN { format!("ใบที่ออกแล้ว ({SHOWN} จาก {count})") } else { format!("ใบที่ออกแล้ว ({count})") });
        self.shown_for = (find, near);
    }

    fn read_again(&mut self) {
        if self.real {
            self.stamped = stamp();
            self.seen = Seen::read();
        } else {
            self.seen.now = now().max(self.seen.now);
        }
        self.show();
    }

    fn background(&mut self, work: impl FnOnce() -> (String, Option<String>) + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.job = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
    }

    /// The revoke button asking for its confirm (`--confirm`, for a picture: its longest words).
    pub fn confirming(&mut self) {
        self.confirm = Some(String::new());
        self.step_confirm = true;
        self.show();
    }

    /// The move at a phase (`--phase prepared|moved`, for a picture).
    pub fn at_phase(&mut self, p: &str) {
        self.seen.phase = match p {
            "prepared" => Phase::Prepared,
            "moved" => Phase::Moved,
            _ => Phase::One,
        };
        self.seen.other = Some(if self.seen.phase == Phase::Prepared { "Phai Server CA phai-server 2" } else { "Phai Server CA phai-server" }.into());
        self.seen.taken = 3;
        self.show();
    }
}

#[cfg(unix)]
fn ask(cmd: &str, args: Vec<(&str, &str)>) -> Result<phai_json::Value, String> {
    phai_ipc::call_with(cmd, args.into_iter().map(|(k, v)| (k.to_string(), phai_json::Value::from(v))).collect(), Some(Duration::from_secs(30))).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn ask(cmd: &str, args: Vec<(&str, &str)>) -> Result<phai_json::Value, String> {
    // drawn on Windows: as phaid would answer, from the request's own reading
    match cmd {
        "cert-issue" => {
            let csr = args.iter().find(|(k, _)| *k == "csr").map(|(_, v)| *v).unwrap_or("");
            let r = phai_tls::cert::Request::from_pem(csr).ok_or("not a certificate request, or its signature does not hold")?;
            Ok(phai_json::Value::object([("pem", phai_json::Value::from(format!("-----BEGIN CERTIFICATE-----\n({})\n-----END CERTIFICATE-----\n", r.common_name.unwrap_or_default()).as_str())), ("serial", phai_json::Value::from("99"))]))
        }
        "ca-step" => Ok(phai_json::Value::object([("phase", phai_json::Value::from("prepared"))])),
        _ => Ok(phai_json::Value::object([("revoked", phai_json::Value::from(1u64))])),
    }
}

impl CertEvents for Cert {
    fn revoke(&mut self, _sender: &Control) {
        let Some(serial) = self.live.chosen("certs").map(|r| r.id.clone()) else {
            return self.say("เลือกใบในรายการก่อน");
        };
        let e = entries(&self.seen).into_iter().find(|e| e.serial == serial);
        if e.as_ref().is_some_and(|e| e.state == State::Revoked) {
            return self.say("ใบนี้เพิกถอนไปแล้ว");
        }
        if self.confirm.as_deref() != Some(serial.as_str()) {
            self.confirm = Some(serial);
            self.show();
            return self.say("กดอีกครั้งเพื่อเพิกถอน ใบที่เพิกถอนแล้วใช้ต่อไม่ได้ และเอากลับไม่ได้");
        }
        self.confirm = None;
        self.show();
        self.say("กำลังเพิกถอน…");
        self.background(move || match ask("cert-revoke", vec![("serial", &serial), ("why", "revoked in Phai Certificates")]) {
            Ok(_) => ("เพิกถอนแล้ว บริการของออฟฟิศปฏิเสธใบนี้ตั้งแต่ครั้งต่อไป".into(), None),
            Err(e) => (format!("เพิกถอนไม่สำเร็จ: {e}"), None),
        });
    }

    /// บร5ข: the move's next step, pressed twice; what each does said before it is done.
    fn ca_step(&mut self, _sender: &Control) {
        let phase = self.seen.phase;
        let (step, _, _) = phase.step();
        if !self.step_confirm {
            self.step_confirm = true;
            self.show();
            return self.say(match phase {
                Phase::One => "กดอีกครั้งเพื่อทำ CA ใหม่ไว้คู่กับ CA เดิม แจกให้เครื่องในออฟฟิศเอง ใบที่ใช้อยู่ยังใช้ต่อได้",
                Phase::Prepared => "กดอีกครั้งเพื่อให้ CA ใหม่ออกใบทั้งหมด ทุกบริการได้ใบใหม่ทันที มือถือที่ยังไม่ลง CA ใหม่จะเตือนเมื่อเปิดหน้าของออฟฟิศ",
                Phase::Moved => "กดอีกครั้งเพื่อเลิกเชื่อ CA เก่า ใบที่ CA เก่าออกจะใช้ไม่ได้อีก",
            });
        }
        self.step_confirm = false;
        self.show();
        self.say("กำลังทำ…");
        self.background(move || match ask("ca-step", vec![("step", step)]) {
            Ok(_) => (
                match phase {
                    Phase::One => "ทำ CA ใหม่แล้ว เครื่องในออฟฟิศรับเองภายในชั่วโมง ลงในมือถือและ Windows จากหน้า /phai/ca แล้วกด ใช้ CA ใหม่",
                    Phase::Prepared => "CA ใหม่ออกใบแล้ว ทุกบริการได้ใบใหม่ เครื่องในออฟฟิศได้ใบเครื่องใหม่ภายในชั่วโมง เมื่อทุกเครื่องได้แล้ว กด เลิกใช้ CA เก่า",
                    Phase::Moved => "เลิกใช้ CA เก่าแล้ว การเปลี่ยน CA เสร็จ",
                }
                .into(),
                None,
            ),
            Err(e) => (format!("ทำไม่สำเร็จ: {e}"), None),
        });
    }

    fn issue(&mut self, _sender: &Control) {
        let csr = self.text("csr");
        if !csr.contains("CERTIFICATE REQUEST-----") {
            return self.say("วางคำขอใบรับรอง (CSR) จากหน้าตั้งค่าของอุปกรณ์ในกล่องก่อน");
        }
        self.say("กำลังออกใบ…");
        self.background(move || match ask("cert-issue", vec![("csr", &csr)]) {
            Ok(v) => {
                let pem = v.get("pem").and_then(phai_json::Value::as_str).unwrap_or("").to_string();
                ("ออกใบแล้ว คัดลอกทั้งหมดในกล่องล่าง (ใบของอุปกรณ์ ตามด้วยใบรับรองกลาง) ไปใส่ในหน้าตั้งค่าของอุปกรณ์".into(), Some(pem))
            }
            Err(e) => (format!("ออกใบไม่ได้: {e}"), None),
        });
    }
}

impl Program for Cert {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::cert_ui::OWN_SIZE
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        // a confirm is for the very next press only
        if c.id != "revoke" && self.confirm.take().is_some() {
            self.show();
        }
        if c.id != "ca_step" && std::mem::take(&mut self.step_confirm) {
            self.show();
        }
        clicked(self, c);
        if c.id == "near" {
            self.show();
        }
    }

    fn tick(&mut self) -> bool {
        let mut again = false;
        if let Some(rx) = &self.job {
            if let Ok((words, pem)) = rx.try_recv() {
                self.job = None;
                if let Some(p) = pem {
                    self.live.edits.insert("out".into(), phai_surface::edit::Edit::new(p));
                }
                self.read_again();
                self.say(words);
                again = true;
            }
        }
        // the search and the near box followed as they change
        let now_for = (self.text("search"), self.live.checked.contains("near"));
        if now_for != self.shown_for {
            self.show();
            again = true;
        }
        if self.real && self.looked.elapsed() >= LOOK_EVERY {
            self.looked = Instant::now();
            let now_stamp = stamp();
            // and once an hour, for the days left to count down in a window left open
            if now_stamp != self.stamped || self.seen.now + 3600 <= now() {
                self.stamped = now_stamp;
                self.seen = Seen::read();
                self.show();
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

    const NOW: i64 = 1_797_000_000; // 2026-12-11, 07:20 UTC

    #[test]
    fn the_register_as_people_read_it() {
        assert_eq!(thai_date(NOW), "11 ธ.ค. 2569");
        assert_eq!(thai_date(0), "1 ม.ค. 2513");
        let s = Seen::example(NOW);
        let e = entries(&s);
        let state = |serial: &str| e.iter().find(|x| x.serial == serial).unwrap().state;
        assert_eq!(state("a6cf328de17ebf67271463e6a6164f5e"), State::Expired);
        assert_eq!(state("b1"), State::Good);
        assert_eq!(state("c3050a98ea993ce26dfc7288cf31ded6"), State::Near);
        assert_eq!(state("e5"), State::Revoked);
        assert_eq!(state("f6"), State::Good, "another machine is not replaced by the first");
        assert_eq!(e[0].serial, "a7", "newest first");
        let (all, n) = rows(&s, "", false);
        assert_eq!((all.len(), n), (7, 7));
        let (near, _) = rows(&s, "", true);
        assert_eq!(near.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["c3050a98ea993ce26dfc7288cf31ded6"]);
        assert_eq!(rows(&s, "desk", false).1, 2);
        assert_eq!(rows(&s, "อีเมล", false).1, 1, "by what it is for, in Thai");
        assert_eq!(rows(&s, "NAS", false).1, 1, "any case");
        assert!(all[0].words.starts_with("nas.office.home.arpa · ออกด้วยมือ"));
        // a role made again: the older one is replaced, not near
        let mut s2 = s.clone();
        s2.issued.push_str(&format!("\nc9\t{}\tprint\tphai-server", NOW + 89 * DAY));
        assert_eq!(entries(&s2).iter().find(|x| x.serial == "c3050a98ea993ce26dfc7288cf31ded6").unwrap().state, State::Replaced);
        // damaged lines are passed over; thousands are shown 500 at a time
        let mut big = Seen { now: NOW, ..Seen::default() };
        big.issued = (0..3000).map(|i| format!("{i:x}\t{}\tmachine\td{i}.local\n", NOW + 50 * DAY)).collect::<String>() + "junk\n\t\t\n";
        let (r, n) = rows(&big, "", false);
        assert_eq!((r.len(), n), (SHOWN, 3000));
    }

    #[test]
    fn the_authority_warns_a_year_before() {
        let mut s = Seen::example(NOW);
        assert!(ca_words(&s).1.is_none());
        s.ca = Some(("CA".into(), NOW + 200 * DAY));
        assert!(ca_words(&s).1.unwrap().contains("200 วัน"));
        s.ca = None;
        assert!(ca_words(&s).0.contains("ยังไม่มี"));
        // the fingerprint as the admin pages write it, 16 pairs a line (the pages: 8), so the two compare
        let p = print_words(&Seen::example(NOW));
        let h = phai_crypto::Sha256::digest(b"example");
        let all: Vec<String> = h.iter().map(|b| format!("{b:02X}")).collect();
        assert!(p.contains(&all[..16].join(":")) && p.contains(&all[16..].join(":")) && p.lines().count() == 3, "{p}");
        assert_eq!(print_words(&Seen { print: None, ..Seen::example(NOW) }), "");
    }

    /// บร5ข: the move's button says the next step, asks once more, and a press elsewhere takes the
    /// confirm back; the authority's warning gives way to the move once it has begun.
    #[test]
    fn the_move_to_a_new_authority_step_by_step() {
        let mut w = Cert::new(Seen::example(NOW), false);
        let click = |w: &mut Cert, id: &str| {
            let c = FORM.controls.iter().find(|c| c.id == id).unwrap();
            Program::clicked(w, c);
        };
        assert_eq!(w.live.text["ca_step"], "เตรียม CA ใหม่");
        click(&mut w, "ca_step");
        assert_eq!(w.live.text["ca_step"], "ยืนยันเตรียม CA ใหม่");
        assert!(w.live.text["said"].starts_with("กดอีกครั้ง"));
        click(&mut w, "near");
        assert_eq!(w.live.text["ca_step"], "เตรียม CA ใหม่", "another press takes the confirm back");
        click(&mut w, "ca_step");
        click(&mut w, "ca_step");
        assert!(w.busy(), "asked phaid in the background");
        w.at_phase("prepared");
        assert_eq!(w.live.text["ca_step"], "ใช้ CA ใหม่");
        assert!(w.live.text["moving"].contains("รับแล้ว 3 จาก 5"), "{}", w.live.text["moving"]);
        w.at_phase("moved");
        assert_eq!(w.live.text["ca_step"], "เลิกใช้ CA เก่า");
        // near its end: the warning shows before a move, the move's line after
        let mut s = Seen::example(NOW);
        s.ca = Some(("Phai Server CA phai-server".into(), NOW + 100 * DAY));
        let mut w = Cert::new(s.clone(), false);
        assert!(!w.live.hidden.contains("warn") && w.live.hidden.contains("moving"));
        w.at_phase("prepared");
        assert!(w.live.hidden.contains("warn") && !w.live.hidden.contains("moving"));
        // no authority yet: nothing to move
        let w = Cert::new(Seen { ca: None, ..s }, false);
        assert!(w.live.hidden.contains("ca_step"));
    }

    #[test]
    fn revoke_asks_once_more_and_issue_reads_the_request() {
        let mut w = Cert::new(Seen::example(NOW), false);
        let click = |w: &mut Cert, id: &str| {
            let c = FORM.controls.iter().find(|c| c.id == id).unwrap();
            Program::clicked(w, c);
        };
        click(&mut w, "revoke");
        assert_eq!(w.live.text["said"], "เลือกใบในรายการก่อน");
        let l = w.live.lists.get_mut("certs").unwrap();
        l.chosen = l.rows.iter().position(|r| r.id == "d4");
        click(&mut w, "revoke");
        assert_eq!(w.live.text["revoke"], "ยืนยันเพิกถอน");
        click(&mut w, "issue");
        assert_eq!(w.live.text["revoke"], "เพิกถอน", "another press takes the confirm back");
        w.live.edits.insert("csr".into(), phai_surface::edit::Edit::new(include_str!("../../phai-tls/tests/csr/p256.pem").to_string()));
        click(&mut w, "issue");
        let t = Instant::now();
        while w.job.is_some() {
            w.tick();
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(w.live.text["said"].starts_with("ออกใบแล้ว"), "{}", w.live.text["said"]);
        assert!(w.text("out").contains("camera-1.local"));
    }
}
