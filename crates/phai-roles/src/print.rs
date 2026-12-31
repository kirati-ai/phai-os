//! Print: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in print_ui.rs, which Phai Studio writes from print.phf.
//!
//! งานพิมพ์ไผ่ · Phai Print, the management program of Phai Server's เครื่องพิมพ์กลาง role
//! (`phai-print serve`, blueprint 10.2 พม4; decision 50). Lifted from Phai VPN's window (vpn.rs) and
//! changed for printing. It says how the role is; lists the printers it shares (written in
//! print-server.conf, or found on the network) with the jobs waiting at each; adds one by its address and
//! takes one away; prints the Thai test page through the server; says who may print (`allow`: groups of
//! Phai Directory, signed in by ipps); lists the jobs, and cancels anyone's; and counts who printed how
//! many pages this month. It writes only `/etc/phai/print-server.conf`, through phai-print's own reader
//! and writer; phaid turns the role off and on again so phai-print reads it (the jobs wait on its disk
//! meanwhile). Cancel and the test page go to the server as its administrator (the token in its spool,
//! from this machine only).
//!
//! What it bears:
//! - The role off or never turned on (no file yet): the window says so; turning it on writes one.
//! - A print-server.conf with a mistake made by hand: the window says which line and writes nothing.
//! - Wrong things typed (an address that is not one, an ipps:// printer behind the server, a group that
//!   is not in the directory, a sign-in asked with no group): refused with why in Thai, nothing written.
//! - A printer shared because it was found: taken away by turning finding off, said so.
//! - Thousands of finished jobs (the spool keeps 1000 at most): the list shows the waiting ones first
//!   and the newest 200 finished; the month's count reads each record once per change of the spool.

#![cfg_attr(not(unix), allow(dead_code))]

use crate::print_ui::{clicked, PrintEvents, FORM};
use phai_print::server::{queue_name_for, Config, Queue};
use phai_print::spool::{Job, State};
use phai_surface::{Control, Form, List, Live, Row};
use phai_ui::drawn::Program;
use std::time::{Duration, Instant, SystemTime};

pub const CONF: &str = phai_print::server::CONFIG;
const SPOOL: &str = "/var/spool/phai-print";
/// The role is on: its runlevel link (the link itself; it points at /etc/init.d).
const ON: &str = "/etc/runlevels/default/phai-print";
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// Finished jobs shown in the list, newest first (the waiting ones are all shown).
const FINISHED_SHOWN: usize = 200;

/// A printer the server says it shares now (its spool's `announce`, a line each).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shared {
    pub name: String,
    pub title: String,
}

pub fn shared(announce: &str) -> Vec<Shared> {
    announce
        .lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let name = f.next()?.to_string();
            let title = f.next().unwrap_or("").to_string();
            (!name.is_empty()).then_some(Shared { name, title })
        })
        .collect()
}

/// What the window knows of the machine, from its files (or given, in tests and pictures).
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub conf: String,
    pub on: bool,
    /// What phai-print shares now; None when it is not running (no `announce`).
    pub shared: Option<Vec<Shared>>,
    pub jobs: Vec<Job>,
    /// The groups of /etc/group, by name.
    pub groups: Vec<String>,
    /// Now, seconds since 1970.
    pub now: u64,
}

fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Seen {
    #[cfg(unix)]
    pub fn read() -> Seen {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        let mut jobs = Vec::new();
        if let Ok(rd) = std::fs::read_dir(SPOOL) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if let Some(id) = name.strip_suffix(".job").and_then(|n| n.parse::<u32>().ok()) {
                    if let Some(j) = std::fs::read_to_string(e.path()).ok().and_then(|t| Job::parse(id, &t)) {
                        jobs.push(j);
                    }
                }
            }
        }
        let on = std::fs::symlink_metadata(ON).is_ok();
        Seen {
            conf: read(CONF),
            on,
            shared: if on { std::fs::read_to_string(format!("{SPOOL}/announce")).ok().map(|t| shared(&t)) } else { None },
            jobs,
            groups: read("/etc/group").lines().filter_map(|l| l.split(':').next()).filter(|g| !g.is_empty()).map(String::from).collect(),
            now: now(),
        }
    }

    /// An office's Server as an example (a picture of the window on Windows).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn example(now: u64) -> Seen {
        let job = |id: u32, q: &str, user: &str, name: &str, state: State, pages: u32, ago: u64| {
            let mut j = Job::new(id, q, user, name, "image/pwg-raster", 180_000 * (pages.max(1) as u64), now - ago);
            j.state = state;
            j.pages = pages;
            j.signed = true;
            if state.finished() {
                j.done = now - ago + 30;
            }
            j
        };
        Seen {
            conf: "listen = 0.0.0.0:631\nspool = /var/spool/phai-print\nfind = yes\nallow = office\n\n[queue]\nname = floor-2\ntitle = เครื่องพิมพ์ชั้น 2\nuri = ipp://192.168.1.40/ipp/print\n".into(),
            on: true,
            shared: Some(vec![Shared { name: "floor-2".into(), title: "เครื่องพิมพ์ชั้น 2".into() }, Shared { name: "hp-color-m479".into(), title: "HP Color M479 ห้องบัญชี".into() }]),
            jobs: vec![
                job(41, "floor-2", "somchai", "ใบเสนอราคา บริษัท สยาม.pdf", State::Completed, 3, 3 * 86400),
                job(42, "hp-color-m479", "suda", "รายงานประจำเดือน.pdf", State::Completed, 12, 86400),
                job(43, "floor-2", "somchai", "สัญญาเช่า.pdf", State::Completed, 4, 7200),
                job(44, "floor-2", "suda", "ใบแจ้งหนี้ 2569-118.pdf", State::Processing, 0, 60),
                job(45, "floor-2", "boss", "หนังสือเวียน.pdf", State::Pending, 0, 20),
            ],
            groups: vec!["office".into(), "admins".into(), "vpn".into()],
            now,
        }
    }
}

/// print-server.conf as the role takes it, or what is wrong in Thai.
pub fn parsed(text: &str) -> Result<Config, String> {
    Config::parse(text).map_err(|e| format!("ไฟล์ตั้งค่า {CONF} ไม่ถูก: {e}"))
}

/// A month as a number (year × 12 + month), for "this month" in the machine's clock (UTC).
fn month_of(secs: u64) -> i64 {
    let (y, m, _) = phai_sys::tz::civil_from_days((secs / 86400) as i64);
    y * 12 + m as i64
}

/// How the role is, in Thai.
pub fn state_words(s: &Seen, cfg: &Result<Config, String>) -> String {
    if !s.on {
        return "ปิดอยู่ กด เปิดใช้ ให้ทุกเครื่องในออฟฟิศพิมพ์ผ่านเซิร์ฟเวอร์นี้".into();
    }
    if let Err(why) = cfg {
        return why.clone();
    }
    let Some(shared) = &s.shared else { return "เปิดแล้ว กำลังเริ่มทำงาน…".into() };
    let waiting = s.jobs.iter().filter(|j| !j.state.finished()).count();
    let mut w = format!("ทำงานอยู่ · เครื่องพิมพ์ {} · งานรอ {waiting}", shared.len());
    if let Ok(c) = cfg {
        w += if c.allow.is_empty() { " · ใครในออฟฟิศก็พิมพ์ได้" } else { " · ลงชื่อก่อนพิมพ์ (ipps)" };
    }
    w
}

fn job_state(j: &Job) -> &'static str {
    match j.state {
        State::Pending if j.reason.starts_with("printer-") => "รอเครื่องพิมพ์ (ปิดหรือไม่ว่าง)",
        State::Pending => "รอคิว",
        State::Processing => "กำลังพิมพ์",
        State::Completed => "พิมพ์แล้ว",
        State::Canceled => "ยกเลิกแล้ว",
        State::Aborted => "พิมพ์ไม่สำเร็จ",
    }
}

fn size_words(b: u64) -> String {
    if b >= 1 << 20 {
        format!("{:.1} MB", b as f64 / (1 << 20) as f64)
    } else {
        format!("{} kB", b.div_ceil(1024))
    }
}

/// The printers, a row each: those written in the file, then those the server found itself.
pub fn printer_rows(cfg: &Config, s: &Seen) -> Vec<Row> {
    let waiting = |q: &str| s.jobs.iter().filter(|j| j.queue == q && !j.state.finished()).count();
    let mut rows: Vec<Row> = cfg
        .queues
        .iter()
        .map(|q| {
            let title = if q.title.is_empty() { q.name.as_str() } else { q.title.as_str() };
            let now = match &s.shared {
                Some(sh) if sh.iter().any(|x| x.name == q.name) => format!("งานรอ {}", waiting(&q.name)),
                Some(_) => "ยังไม่ได้แชร์ (เริ่มใหม่เมื่อบันทึก)".into(),
                None => "แชร์เมื่อเปิดใช้".into(),
            };
            Row::new(format!("q:{}", q.name), title.to_string()).more(format!("{} · {now}", q.uri)).icon("printer")
        })
        .collect();
    for x in s.shared.iter().flatten().filter(|x| !cfg.queues.iter().any(|q| q.name == x.name)) {
        let title = if x.title.is_empty() { x.name.as_str() } else { x.title.as_str() };
        rows.push(Row::new(format!("f:{}", x.name), title.to_string()).more(format!("เจอในวงเอง · งานรอ {}", waiting(&x.name))).icon("printer"));
    }
    rows
}

/// The jobs: the waiting ones, oldest first, then the newest finished.
pub fn job_rows(s: &Seen, titles: &dyn Fn(&str) -> String) -> Vec<Row> {
    let mut waiting: Vec<&Job> = s.jobs.iter().filter(|j| !j.state.finished()).collect();
    waiting.sort_by_key(|j| j.id);
    let mut done: Vec<&Job> = s.jobs.iter().filter(|j| j.state.finished()).collect();
    done.sort_by_key(|j| std::cmp::Reverse(j.id));
    waiting
        .into_iter()
        .chain(done.into_iter().take(FINISHED_SHOWN))
        .map(|j| {
            let pages = if j.pages > 0 { format!(" · {} หน้า", j.pages) } else { String::new() };
            Row::new(format!("j:{}", j.id), format!("{} · ของ {}", j.name, j.user)).more(format!("{} · {} · {}{pages}", job_state(j), titles(&j.queue), size_words(j.size))).icon(if j.state.finished() { "ok" } else { "clock" })
        })
        .collect()
}

/// Who printed how much this month: pages the printers said, and the jobs sent (printed ones).
pub fn page_rows(s: &Seen) -> Vec<Row> {
    let month = month_of(s.now);
    let mut by: Vec<(String, u64, u64)> = Vec::new();
    for j in s.jobs.iter().filter(|j| j.state == State::Completed && month_of(j.created) == month) {
        match by.iter_mut().find(|b| b.0 == j.user) {
            Some(b) => {
                b.1 += j.pages as u64;
                b.2 += 1;
            }
            None => by.push((j.user.clone(), j.pages as u64, 1)),
        }
    }
    by.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then(a.0.cmp(&b.0)));
    by.into_iter()
        .map(|(user, pages, jobs)| {
            let p = if pages > 0 { format!("{pages} หน้า") } else { "เครื่องพิมพ์ไม่ได้บอกจำนวนหน้า".into() };
            Row::new(format!("u:{user}"), user.clone()).more(format!("{p} · {jobs} งาน")).icon("user")
        })
        .collect()
}

/// The groups typed: a-z, 0-9, `_ - .`, each one in the directory.
pub fn typed_groups(typed: &str, known: &[String]) -> Result<Vec<String>, String> {
    let groups: Vec<String> = typed.split([',', ' ']).map(str::trim).filter(|g| !g.is_empty()).map(String::from).collect();
    for g in &groups {
        if !known.contains(g) {
            return Err(format!("ไม่มีกลุ่ม {g} ในไดเรกทอรี (ตั้งที่ ผู้ใช้ไผ่)"));
        }
    }
    Ok(groups)
}

#[cfg(unix)]
fn stamps() -> [Option<SystemTime>; 4] {
    let m = |p: &str| std::fs::symlink_metadata(p).and_then(|m| m.modified()).ok();
    [m(CONF), m(ON), m(SPOOL), m(&format!("{SPOOL}/announce"))]
}

#[cfg(not(unix))]
fn stamps() -> [Option<SystemTime>; 4] {
    [None; 4]
}

pub struct Print {
    live: Live,
    pub seen: Seen,
    pub cfg: Result<Config, String>,
    real: bool,
    looked: Instant,
    stamps: [Option<SystemTime>; 4],
    job: Option<std::sync::mpsc::Receiver<String>>,
    confirm: bool,
    confirm_remove: Option<String>,
    confirm_cancel: Option<u32>,
}

impl Print {
    pub fn new(seen: Seen, real: bool) -> Print {
        let mut live = Live::default();
        // in the language the desktop shows (print.en.phs) and its look: the form's sheet over Phai OS's own (Phai Studio)
        crate::print_ui::set_language(&mut live, &phai_surface::words::language());
        live.css = crate::print_ui::sheet();
        let cfg = parsed(&seen.conf);
        let mut p = Print { live, seen, cfg, real, looked: Instant::now(), stamps: stamps(), job: None, confirm: false, confirm_remove: None, confirm_cancel: None };
        p.show(true);
        p
    }

    /// The settings as they are: the file's, or the first one phaid writes when there is none.
    fn settings(&self) -> Result<Config, String> {
        if self.seen.conf.trim().is_empty() {
            return Ok(Config::default());
        }
        self.cfg.clone()
    }

    fn show(&mut self, boxes: bool) {
        let cfg = self.settings();
        self.live.set_text("state", state_words(&self.seen, &cfg));
        self.live.set_text("toggle", if self.confirm { "ยืนยันปิด" } else if self.seen.on { "ปิดใช้" } else { "เปิดใช้" });
        self.live.set_text("remove", if self.confirm_remove.is_some() { "ยืนยันเอาออก" } else { "เอาออก" });
        self.live.set_text("cancel", if self.confirm_cancel.is_some() { "ยืนยันยกเลิก" } else { "ยกเลิกงาน" });
        let titles = |q: &str| {
            let from_conf = cfg.as_ref().ok().and_then(|c| c.queues.iter().find(|x| x.name == q)).map(|x| x.title.clone());
            let from_shared = self.seen.shared.iter().flatten().find(|x| x.name == q).map(|x| x.title.clone());
            from_conf.or(from_shared).filter(|t| !t.is_empty()).unwrap_or_else(|| q.to_string())
        };
        let lists = [
            ("printers", cfg.as_ref().map(|c| printer_rows(c, &self.seen)).unwrap_or_default()),
            ("jobs", job_rows(&self.seen, &titles)),
            ("pages", page_rows(&self.seen)),
        ];
        for (id, rows) in lists {
            let chosen = self.live.chosen(id).map(|r| r.id.clone());
            let mut list = List::new(rows);
            list.chosen = chosen.and_then(|c| list.rows.iter().position(|r| r.id == c));
            self.live.lists.insert(id.into(), list);
        }
        if boxes {
            if let Ok(c) = &cfg {
                self.live.edits.insert("groups".into(), phai_surface::edit::Edit::new(c.allow.join(", ")));
                for (id, on) in [("find", c.find), ("signin", !c.allow.is_empty())] {
                    if on {
                        self.live.checked.insert(id.into());
                    } else {
                        self.live.checked.remove(id);
                    }
                }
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
        self.cfg = parsed(&self.seen.conf);
        self.show(boxes);
    }

    /// print-server.conf written whole, then renamed into place (root's, 0644 as phaid writes it).
    fn write(&mut self, cfg: &Config) -> Result<(), String> {
        let text = cfg.to_text();
        parsed(&text)?;
        if self.real {
            let tmp = format!("{CONF}.new");
            std::fs::write(&tmp, &text).and_then(|_| std::fs::rename(&tmp, CONF)).map_err(|e| format!("บันทึกไม่ได้: {e}"))?;
        } else {
            self.seen.conf = text;
        }
        Ok(())
    }

    /// phaid turns the role off and on again in the background, so phai-print reads the file again;
    /// the jobs wait on its disk meanwhile.
    fn restart(&mut self, done: &'static str) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.job = Some(rx);
        let real = self.real;
        std::thread::spawn(move || {
            let w = if real {
                match turn(false) {
                    w if w.starts_with("ทำไม่สำเร็จ") => w,
                    _ => turn(true),
                }
            } else {
                String::new()
            };
            let _ = tx.send(if w.starts_with("ทำไม่สำเร็จ") { w } else { done.into() });
        });
    }

    /// Written, then the server started again when it is on.
    fn written(&mut self, cfg: &Config, done: &'static str) {
        if let Err(why) = self.write(cfg) {
            return self.say(why);
        }
        if self.seen.on {
            self.say("กำลังเริ่มงานพิมพ์ใหม่ให้เป็นไปตามที่ตั้ง งานที่รออยู่ไม่หาย…");
            self.restart(done);
        } else {
            self.say("บันทึกแล้ว จะใช้เมื่อเปิดใช้");
        }
        self.read_again(false);
    }

    fn chosen(&self, list: &str) -> Option<String> {
        self.live.chosen(list).map(|r| r.id.clone())
    }

    /// A thing to do in the background, its words said when it ends.
    fn background(&mut self, work: impl FnOnce() -> String + Send + 'static) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.job = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
    }
}

impl Print {
    /// Every button asking for its confirm at once (`--confirm`, for a picture: their longest words).
    pub fn confirming(&mut self) {
        self.confirm = true;
        self.confirm_remove = Some(String::new());
        self.confirm_cancel = Some(0);
        self.show(false);
    }
}

impl PrintEvents for Print {
    fn toggle(&mut self, _sender: &Control) {
        if self.job.is_some() {
            return self.say("กำลังทำอยู่ รอสักครู่");
        }
        let on = !self.seen.on;
        if !on && !self.confirm {
            self.confirm = true;
            self.say("กด ยืนยันปิด เพื่อปิดงานพิมพ์ งานที่รออยู่เก็บไว้ พิมพ์ต่อเมื่อเปิดอีกครั้ง");
            return self.show(false);
        }
        self.confirm = false;
        self.say(if on { "กำลังเปิดใช้: ทำผู้ใช้ ใบรับรอง ค่าที่ตั้ง และไฟร์วอลล์…" } else { "กำลังปิดใช้…" });
        let real = self.real;
        self.background(move || if real { turn(on) } else { String::new() });
        self.show(false);
    }

    fn test(&mut self, _sender: &Control) {
        if self.job.is_some() {
            return self.say("กำลังทำอยู่ รอสักครู่");
        }
        let Some(id) = self.chosen("printers") else { return self.say("เลือกเครื่องพิมพ์ในรายการก่อน") };
        if !self.seen.on || self.seen.shared.is_none() {
            return self.say("เปิดใช้ก่อน หน้าทดสอบส่งผ่านเซิร์ฟเวอร์นี้");
        }
        let name = id[2..].to_string();
        self.say("กำลังส่งหน้าทดสอบภาษาไทย…");
        let real = self.real;
        self.background(move || {
            if !real {
                return "ส่งหน้าทดสอบแล้ว ดูที่ งานพิมพ์".into();
            }
            // phai-print itself draws the page (its fonts) and sends it as the administrator
            match std::process::Command::new("phai-print").args(["test", &format!("ipp://127.0.0.1:631/printers/{name}"), "--admin"]).output() {
                Ok(o) if o.status.success() => "ส่งหน้าทดสอบแล้ว ดูที่ งานพิมพ์".into(),
                Ok(o) => format!("ส่งไม่ได้: {}", String::from_utf8_lossy(&o.stderr).trim().trim_start_matches("phai-print: ")),
                Err(e) => format!("ส่งไม่ได้: phai-print: {e}"),
            }
        });
    }

    fn remove(&mut self, _sender: &Control) {
        if self.job.is_some() {
            return self.say("กำลังทำอยู่ รอสักครู่");
        }
        let Some(id) = self.chosen("printers") else { return self.say("เลือกเครื่องพิมพ์ในรายการก่อน") };
        if id.starts_with("f:") {
            return self.say("เครื่องนี้แชร์เพราะเจอในวงเอง: เอาเครื่องหมายที่ แชร์เครื่องพิมพ์ที่เจอในวงเองด้วย ออกแล้วบันทึก");
        }
        let name = id[2..].to_string();
        if self.confirm_remove.as_deref() != Some(name.as_str()) {
            self.confirm_remove = Some(name);
            self.say("กด ยืนยันเอาออก งานที่รอเครื่องนี้อยู่จะไม่ได้พิมพ์");
            return self.show(false);
        }
        self.confirm_remove = None;
        let Ok(mut cfg) = self.settings() else { return self.say(self.cfg.clone().err().unwrap_or_default()) };
        cfg.queues.retain(|q| q.name != name);
        self.written(&cfg, "เอาเครื่องพิมพ์ออกแล้ว");
    }

    fn add(&mut self, _sender: &Control) {
        if self.job.is_some() {
            return self.say("กำลังทำอยู่ รอสักครู่");
        }
        let typed = self.text("uri");
        if typed.trim().is_empty() {
            return self.say("พิมพ์ที่อยู่ของเครื่องพิมพ์ก่อน เช่น 192.168.1.40");
        }
        // behind the server the printer is reached by plain ipp (its own certificate is no one's)
        let Some(uri) = phai_print::printers::address_from(&typed).filter(|u| phai_print::split_uri(u).is_some()) else {
            return self.say("ที่อยู่นี้ใช้ไม่ได้ ใส่ IP หรือชื่อของเครื่องพิมพ์ เช่น 192.168.1.40 หรือ ipp://…");
        };
        let Ok(mut cfg) = self.settings() else { return self.say(self.cfg.clone().err().unwrap_or_default()) };
        if cfg.queues.iter().any(|q| q.uri == uri) {
            return self.say("เครื่องพิมพ์นี้แชร์อยู่แล้ว");
        }
        let title = phai_print::spool::one_line(&self.text("ptitle"), 120).replace('#', " ");
        let title = if title.trim().is_empty() { typed.trim().to_string() } else { title.trim().to_string() };
        let mut taken: Vec<String> = cfg.queues.iter().map(|q| q.name.clone()).collect();
        taken.extend(self.seen.shared.iter().flatten().map(|s| s.name.clone()));
        let name = queue_name_for(&title, &taken);
        cfg.queues.push(Queue { name, title, uri });
        self.live.edits.insert("uri".into(), phai_surface::edit::Edit::new(""));
        self.live.edits.insert("ptitle".into(), phai_surface::edit::Edit::new(""));
        self.written(&cfg, "เพิ่มเครื่องพิมพ์แล้ว ทุกเครื่องในออฟฟิศเห็นแล้ว");
    }

    fn cancel(&mut self, _sender: &Control) {
        if self.job.is_some() {
            return self.say("กำลังทำอยู่ รอสักครู่");
        }
        let Some(id) = self.chosen("jobs").and_then(|r| r[2..].parse::<u32>().ok()) else { return self.say("เลือกงานในรายการก่อน") };
        let Some(job) = self.seen.jobs.iter().find(|j| j.id == id).cloned() else { return self.say("ไม่มีงานนี้แล้ว") };
        if job.state.finished() {
            return self.say("งานนี้จบไปแล้ว");
        }
        if self.confirm_cancel != Some(id) {
            self.confirm_cancel = Some(id);
            self.say(format!("กด ยืนยันยกเลิก เพื่อยกเลิกงาน {} ของ {}", job.name, job.user));
            return self.show(false);
        }
        self.confirm_cancel = None;
        let real = self.real;
        self.background(move || {
            if !real {
                return "ยกเลิกงานแล้ว".into();
            }
            let token = match std::fs::read_to_string(format!("{SPOOL}/admin-token")) {
                Ok(t) => t,
                Err(_) => return "ยกเลิกไม่ได้: งานพิมพ์ไม่ได้ทำงานอยู่".into(),
            };
            let uri = format!("ipp://127.0.0.1:631/printers/{}", job.queue);
            let mut m = phai_print::ipp::Message::request(phai_print::ipp::CANCEL_JOB, 1, &uri);
            m.op(phai_print::ipp::Attr::int_value(phai_print::ipp::INTEGER, "job-id", id as i32)).op(phai_print::ipp::Attr::new(phai_print::ipp::NAME, "requesting-user-name", b"root"));
            match phai_print::send_admin(&uri, &m, &token) {
                Ok(r) if r.ok() => "ยกเลิกงานแล้ว".into(),
                Ok(r) => format!("ยกเลิกไม่ได้: {}", r.attr("status-message").map(|a| a.text().join(" ")).unwrap_or_else(|| format!("0x{:04x}", r.code))),
                Err(e) => format!("ยกเลิกไม่ได้: {e}"),
            }
        });
    }

    fn save(&mut self, _sender: &Control) {
        if self.job.is_some() {
            return self.say("กำลังทำอยู่ รอสักครู่");
        }
        let Ok(old) = self.settings() else { return self.say(self.cfg.clone().err().unwrap_or_default()) };
        let mut cfg = old.clone();
        cfg.find = self.live.checked.contains("find");
        cfg.allow = if self.live.checked.contains("signin") {
            match typed_groups(&self.text("groups"), &self.seen.groups) {
                Ok(g) if g.is_empty() => return self.say("บอกกลุ่มที่พิมพ์ได้ด้วย เช่น office"),
                Ok(g) => g,
                Err(why) => return self.say(why),
            }
        } else {
            Vec::new()
        };
        if cfg.to_text() == old.to_text() && !self.seen.conf.trim().is_empty() {
            return self.say("ไม่มีอะไรเปลี่ยน");
        }
        self.written(&cfg, "บันทึกแล้ว เริ่มงานพิมพ์ใหม่แล้ว");
    }
}

/// phaid turns the role on or off (as จัดการเซิร์ฟเวอร์ does): its answer in Thai.
#[cfg(unix)]
fn turn(on: bool) -> String {
    let cmd = if on { "service-on" } else { "service-off" };
    match phai_ipc::call_with(cmd, vec![("name".into(), phai_json::Value::from("print"))], Some(Duration::from_secs(60))) {
        Ok(_) if on => "เปิดใช้แล้ว ทุกเครื่องในออฟฟิศหาเครื่องพิมพ์เจอเอง".into(),
        Ok(_) => "ปิดใช้แล้ว งานที่รออยู่และค่าที่ตั้งยังเก็บไว้".into(),
        Err(e) => format!("ทำไม่สำเร็จ: {e}"),
    }
}

#[cfg(not(unix))]
fn turn(_: bool) -> String {
    String::new()
}

impl Program for Print {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::print_ui::OWN_SIZE
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        // a confirm is for the very next press only: another press takes the button's words back
        let was = (self.confirm, self.confirm_remove.is_some(), self.confirm_cancel.is_some());
        if c.id != "remove" {
            self.confirm_remove = None;
        }
        if c.id != "cancel" {
            self.confirm_cancel = None;
        }
        if c.id != "toggle" {
            self.confirm = false;
        }
        if was != (self.confirm, self.confirm_remove.is_some(), self.confirm_cancel.is_some()) {
            self.show(false);
        }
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

    const NOW: u64 = 1_797_000_000; // 2026-12-12

    fn click(w: &mut Print, id: &str) {
        let c = FORM.controls.iter().find(|c| c.id == id).unwrap();
        Program::clicked(w, c);
    }

    fn choose(w: &mut Print, list: &str, row: &str) {
        let l = w.live.lists.get_mut(list).unwrap();
        l.chosen = l.rows.iter().position(|r| r.id == row);
        assert!(l.chosen.is_some(), "{row}");
    }

    fn wait(w: &mut Print) {
        let t = Instant::now();
        while w.job.is_some() {
            w.tick();
            assert!(t.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_window_says_how_it_is() {
        let w = Print::new(Seen::example(NOW), false);
        assert_eq!(w.live.text["state"], "ทำงานอยู่ · เครื่องพิมพ์ 2 · งานรอ 2 · ลงชื่อก่อนพิมพ์ (ipps)");
        let printers = &w.live.lists["printers"].rows;
        assert_eq!(printers.len(), 2);
        assert_eq!((printers[0].words.as_str(), printers[0].more.as_str()), ("เครื่องพิมพ์ชั้น 2", "ipp://192.168.1.40/ipp/print · งานรอ 2"));
        assert_eq!(printers[1].id, "f:hp-color-m479");
        assert!(printers[1].more.starts_with("เจอในวงเอง"));
        let jobs = &w.live.lists["jobs"].rows;
        // the waiting first, oldest first; then the newest finished
        assert_eq!(jobs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["j:44", "j:45", "j:43", "j:42", "j:41"]);
        assert!(jobs[0].more.starts_with("กำลังพิมพ์ · เครื่องพิมพ์ชั้น 2"));
        assert!(jobs[3].more.contains("HP Color M479 ห้องบัญชี") && jobs[3].more.ends_with("12 หน้า"));
        let pages = &w.live.lists["pages"].rows;
        assert_eq!(pages.iter().map(|r| (r.words.as_str(), r.more.as_str())).collect::<Vec<_>>(), [("suda", "12 หน้า · 1 งาน"), ("somchai", "7 หน้า · 2 งาน")]);
        assert!(w.live.checked.contains("signin") && w.live.checked.contains("find"));
        assert_eq!(w.text("groups"), "office");
        // off, never turned on: no file is no mistake
        let off = Print::new(Seen::default(), false);
        assert!(off.live.text["state"].starts_with("ปิดอยู่"));
        assert_eq!(off.live.text["toggle"], "เปิดใช้");
        assert!(off.live.lists["printers"].rows.is_empty());
    }

    #[test]
    fn a_mistake_in_the_file_is_said_and_nothing_written() {
        let mut s = Seen::example(NOW);
        s.conf = "listen = 0.0.0.0:631\ncolour = yes\n".into();
        let mut w = Print::new(s, false);
        assert!(w.live.text["state"].contains("line 2"), "{}", w.live.text["state"]);
        click(&mut w, "save");
        assert!(w.live.text["said"].contains("line 2"));
        assert!(w.seen.conf.contains("colour"), "not written over");
    }

    #[test]
    fn add_remove_and_save() {
        let mut w = Print::new(Seen::example(NOW), false);
        // what is typed is checked
        w.live.edits.insert("uri".into(), phai_surface::edit::Edit::new("two words"));
        click(&mut w, "add");
        assert!(w.live.text["said"].starts_with("ที่อยู่นี้ใช้ไม่ได้"));
        w.live.edits.insert("uri".into(), phai_surface::edit::Edit::new("ipps://10.0.0.5/ipp/print"));
        click(&mut w, "add");
        assert!(w.live.text["said"].starts_with("ที่อยู่นี้ใช้ไม่ได้"), "no ipps behind the server");
        w.live.edits.insert("uri".into(), phai_surface::edit::Edit::new("192.168.1.40"));
        click(&mut w, "add");
        assert_eq!(w.live.text["said"], "เครื่องพิมพ์นี้แชร์อยู่แล้ว");
        // a new one, named from its Thai title
        w.live.edits.insert("uri".into(), phai_surface::edit::Edit::new("192.168.1.41"));
        w.live.edits.insert("ptitle".into(), phai_surface::edit::Edit::new("ห้องประชุม # ชั้น 3"));
        click(&mut w, "add");
        wait(&mut w);
        let c = parsed(&w.seen.conf).unwrap();
        assert_eq!(c.queues.len(), 2);
        assert_eq!((c.queues[1].title.as_str(), c.queues[1].uri.as_str()), ("ห้องประชุม   ชั้น 3", "ipp://192.168.1.41/ipp/print"));
        assert!(!c.queues[1].name.is_empty() && c.queues[1].name != "floor-2");
        assert_eq!(w.text("uri"), "", "the boxes emptied");
        // a found one is not taken away here; one in the file is, after a confirm
        choose(&mut w, "printers", "f:hp-color-m479");
        click(&mut w, "remove");
        assert!(w.live.text["said"].contains("เจอในวงเอง"));
        choose(&mut w, "printers", "q:floor-2");
        click(&mut w, "remove");
        assert_eq!(w.live.text["remove"], "ยืนยันเอาออก");
        assert_eq!(parsed(&w.seen.conf).unwrap().queues.len(), 2, "not yet");
        click(&mut w, "remove");
        wait(&mut w);
        let c = parsed(&w.seen.conf).unwrap();
        assert_eq!(c.queues.iter().map(|q| q.uri.as_str()).collect::<Vec<_>>(), ["ipp://192.168.1.41/ipp/print"]);
        // who may print: a group not in the directory, none at all, then one that is
        w.live.edits.insert("groups".into(), phai_surface::edit::Edit::new("office, บัญชี"));
        click(&mut w, "save");
        assert!(w.live.text["said"].starts_with("ไม่มีกลุ่ม บัญชี"));
        w.live.edits.insert("groups".into(), phai_surface::edit::Edit::new(" "));
        click(&mut w, "save");
        assert!(w.live.text["said"].starts_with("บอกกลุ่มที่พิมพ์ได้"));
        w.live.edits.insert("groups".into(), phai_surface::edit::Edit::new("office admins"));
        w.live.checked.remove("find");
        click(&mut w, "save");
        wait(&mut w);
        let c = parsed(&w.seen.conf).unwrap();
        assert_eq!((c.allow.clone(), c.find), (vec!["office".to_string(), "admins".into()], false));
        // anyone again
        w.live.checked.remove("signin");
        click(&mut w, "save");
        wait(&mut w);
        assert!(parsed(&w.seen.conf).unwrap().allow.is_empty());
        click(&mut w, "save");
        assert_eq!(w.live.text["said"], "ไม่มีอะไรเปลี่ยน");
    }

    #[test]
    fn cancel_asks_first_and_a_finished_job_is_left() {
        let mut w = Print::new(Seen::example(NOW), false);
        click(&mut w, "cancel");
        assert_eq!(w.live.text["said"], "เลือกงานในรายการก่อน");
        choose(&mut w, "jobs", "j:41");
        click(&mut w, "cancel");
        assert_eq!(w.live.text["said"], "งานนี้จบไปแล้ว");
        choose(&mut w, "jobs", "j:45");
        click(&mut w, "cancel");
        assert_eq!(w.live.text["cancel"], "ยืนยันยกเลิก");
        // another press takes the confirm back
        click(&mut w, "test");
        assert_eq!(w.live.text["cancel"], "ยกเลิกงาน");
        wait(&mut w);
        click(&mut w, "cancel");
        click(&mut w, "cancel");
        wait(&mut w);
        assert_eq!(w.live.text["said"], "ยกเลิกงานแล้ว");
    }

    #[test]
    fn this_month_only() {
        let mut s = Seen::example(NOW);
        // a job of last month is not counted
        let mut old = Job::new(9, "floor-2", "boss", "เก่า", "image/pwg-raster", 1, NOW - 40 * 86400);
        old.state = State::Completed;
        old.pages = 99;
        s.jobs.push(old);
        let rows = page_rows(&s);
        assert!(!rows.iter().any(|r| r.words == "boss"));
    }
}
