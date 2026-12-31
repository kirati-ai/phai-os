//! Cron: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in cron_ui.rs, which Phai Studio writes from cron.phf.
//!
//! Phai Schedule (ตั้งเวลาไผ่), the jobs this machine runs by itself: every job of /etc/crontabs
//! (read with phai-cron's own reader, so the window lists what phai-cron runs) with when it runs in
//! Thai, whose it is, how its last run ended (/run/phai-cron.status) and when the next is
//! (phai-cron's own planner, by this machine's time zone). A job is added to root's crontab,
//! marked by a comment line `# [by hand] WORDS` above it, and only such a job is removed here
//! (asked twice): the system's jobs (the daily backups, Alpine's periodic folders) are not
//! touched. phai-cron reads the files again when they change, so nothing restarts.
//!
//! What it bears:
//! - No crontab, no status (phai-cron not running): said; the first job writes root's file (0600).
//! - A crontab line phai-cron cannot read: shown as a row saying so, the file still changed only
//!   by whole lines (the rest kept byte for byte).
//! - A command with `%` (cron's new line), a new line, too long; a time not HH:MM: refused.
//! - The same time and command twice; more than [`MOST_BY_HAND`] jobs by hand: refused.
//! - Thousands of jobs: one pass each; the list scrolls. Files read again every 2 s.

#![cfg_attr(not(unix), allow(dead_code))]

use crate::cron_ui::{clicked, CronEvents, FORM};
use phai_cron::tab::{self, When};
use phai_surface::{Control, Form, List, Live, Row};
use phai_ui::drawn::Program;
use std::time::{Duration, Instant};

const LOOK_EVERY: Duration = Duration::from_secs(2);
const STATUS: &str = "/run/phai-cron.status";
/// The comment above a job this window added.
pub const HAND: &str = "# [by hand]";
pub const MOST_BY_HAND: usize = 100;
const MOST_COMMAND: usize = 1000;
pub const WHEN: [&str; 5] = ["ทุกวัน", "ทุกชั่วโมง", "ทุกวันจันทร์", "ทุกวันที่ 1 ของเดือน", "ทุกครั้งที่เครื่องเปิด"];

/// What the window knows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    /// Each crontab: its person and its text, by name.
    pub tabs: Vec<(String, String)>,
    /// /run/phai-cron.status, empty when there is none.
    pub status: String,
}

impl Seen {
    #[cfg(unix)]
    pub fn read() -> Seen {
        let mut tabs: Vec<(String, String)> = std::fs::read_dir(phai_cron::CRONTABS)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let small = e.metadata().is_ok_and(|m| m.is_file() && m.len() <= phai_cron::MAX_FILE);
                (phai_cron::person_name(&name) && small).then(|| (name, std::fs::read_to_string(e.path()).unwrap_or_default()))
            })
            .take(10_000)
            .collect();
        tabs.sort();
        Seen { tabs, status: std::fs::read_to_string(STATUS).unwrap_or_default() }
    }

    /// root's crontab as the CD writes it, a job added here, a person's own (a picture on Windows).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn example() -> Seen {
        Seen {
            tabs: vec![
                ("root".into(), format!("# do daily/weekly/monthly maintenance\n# min\thour\tday\tmonth\tweekday\tcommand\n*/15\t*\t*\t*\t*\trun-parts /etc/periodic/15min\n0\t*\t*\t*\t*\trun-parts /etc/periodic/hourly\n0\t2\t*\t*\t*\trun-parts /etc/periodic/daily\n0\t3\t*\t*\t6\trun-parts /etc/periodic/weekly\n0\t5\t1\t*\t*\trun-parts /etc/periodic/monthly\n{HAND} ส่งรายงานยอดขายให้บัญชี\n30 18 * * * /root/sales-report.sh\n")),
                ("somchai".into(), "@reboot /home/somchai/start-camera.sh\n".into()),
            ],
            status: "# person\ttime\tlast start\tlast end\tcommand\nroot\t0 2 * * *\t2026-12-16 02:00\texit 0\trun-parts /etc/periodic/daily\nroot\t30 18 * * *\t2026-12-15 18:30\texit 1\t/root/sales-report.sh\n".into(),
        }
    }

    fn root(&self) -> &str {
        self.tabs.iter().find(|(p, _)| p == "root").map(|(_, t)| t.as_str()).unwrap_or("")
    }
}

/// One job as the window shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub id: String,
    pub person: String,
    pub spec: String,
    pub command: String,
    /// The words of the `# [by hand]` line above it: a job added here.
    pub hand: Option<String>,
    /// A line phai-cron cannot read: why.
    pub problem: Option<String>,
}

/// Every job of every crontab, and every line phai-cron cannot read.
pub fn jobs(s: &Seen) -> Vec<Shown> {
    let mut out = Vec::new();
    for (person, text) in &s.tabs {
        let lines: Vec<&str> = text.lines().collect();
        let (js, problems) = tab::parse(text);
        for j in js {
            let above = j.line.checked_sub(2).and_then(|i| lines.get(i)).map(|l| l.trim());
            let hand = above.and_then(|l| l.strip_prefix(HAND)).map(|w| w.trim().to_string());
            out.push(Shown { id: format!("{person}:{}", j.line), person: person.clone(), spec: j.spec, command: j.command, hand, problem: None });
        }
        for p in problems {
            out.push(Shown { id: format!("{person}:{}", p.line), person: person.clone(), spec: String::new(), command: lines.get(p.line - 1).unwrap_or(&"").trim().into(), hand: None, problem: Some(p.message) });
        }
    }
    out
}

const DAYS: [&str; 7] = ["วันอาทิตย์", "วันจันทร์", "วันอังคาร", "วันพุธ", "วันพฤหัสบดี", "วันศุกร์", "วันเสาร์"];

/// A schedule in Thai, for the forms people use; else the five fields as they are.
pub fn when_words(spec: &str) -> String {
    match spec {
        "@reboot" => return "ทุกครั้งที่เครื่องเปิด".into(),
        "@hourly" => return "ทุกชั่วโมง ตรงชั่วโมง".into(),
        "@daily" | "@midnight" => return "ทุกวัน 00:00".into(),
        "@weekly" => return "ทุกวันอาทิตย์ 00:00".into(),
        "@monthly" => return "ทุกวันที่ 1 ของเดือน 00:00".into(),
        "@yearly" | "@annually" => return "ทุกวันที่ 1 มกราคม 00:00".into(),
        _ => {}
    }
    let f: Vec<&str> = spec.split_whitespace().collect();
    let num = |s: &str| s.parse::<u32>().ok();
    if f.len() == 5 {
        if let Some(n) = f[0].strip_prefix("*/").and_then(num) {
            if f[1..] == ["*", "*", "*", "*"] {
                return format!("ทุก {n} นาที");
            }
        }
        if let (Some(m), true) = (num(f[0]), f[1..] == ["*", "*", "*", "*"]) {
            return format!("ทุกชั่วโมง นาทีที่ {m}");
        }
        if let (Some(m), Some(h)) = (num(f[0]), num(f[1])) {
            let at = format!("{h:02}:{m:02}");
            match (f[2], f[3], f[4]) {
                ("*", "*", "*") => return format!("ทุกวัน {at}"),
                ("*", "*", d) => {
                    if let Some(d) = num(d).filter(|d| *d <= 7) {
                        return format!("ทุก{} {at}", DAYS[(d % 7) as usize]);
                    }
                }
                (d, "*", "*") => {
                    if let Some(d) = num(d) {
                        return format!("ทุกวันที่ {d} ของเดือน {at}");
                    }
                }
                _ => {}
            }
        }
    }
    format!("เวลาแบบ cron: {spec}")
}

/// What a job does, in Thai for the system's own; else the words given here, else the command.
pub fn what_words(j: &Shown) -> String {
    if let Some(w) = j.hand.as_deref().filter(|w| !w.is_empty()) {
        return w.into();
    }
    match tab::run_parts(&j.command) {
        Some("/etc/periodic/daily") => "งานประจำวันของระบบ (รวมการสำรองข้อมูล)".into(),
        Some("/etc/periodic/weekly") => "งานประจำสัปดาห์ของระบบ".into(),
        Some("/etc/periodic/monthly") => "งานประจำเดือนของระบบ".into(),
        Some("/etc/periodic/hourly") => "งานรายชั่วโมงของระบบ".into(),
        Some("/etc/periodic/15min") => "งานทุก 15 นาทีของระบบ".into(),
        _ => j.command.clone(),
    }
}

/// A wall-clock minute (local) as Thai people write it: 16 ธ.ค. 2569 02:00.
fn minute_words(m: i64) -> String {
    let t = m.rem_euclid(1440);
    format!("{} {:02}:{:02}", crate::cert::thai_date(m * 60), t / 60, t % 60)
}

/// How the last run ended, from phai-cron's status line for this job.
fn last_words(s: &Seen, j: &Shown) -> Option<String> {
    let l = s.status.lines().filter(|l| !l.starts_with('#')).find(|l| {
        let f: Vec<&str> = l.splitn(5, '\t').collect();
        f.len() == 5 && f[0] == j.person && f[1] == j.spec && f[4] == j.command
    })?;
    let f: Vec<&str> = l.splitn(5, '\t').collect();
    let when = f[2];
    let how = match f[3] {
        "-" => return None,
        "running" => "กำลังทำอยู่".to_string(),
        "exit 0" => "จบปกติ".to_string(),
        e => format!("ไม่สำเร็จ ({e})"),
    };
    // phai-cron writes `YYYY-MM-DD HH:MM`, its own local time
    let d: Vec<i64> = when.split(['-', ' ', ':']).filter_map(|x| x.parse().ok()).collect();
    let when = if d.len() == 5 { minute_words(phai_sys::tz::days_from_civil(d[0], d[1], d[2]) * 1440 + d[3] * 60 + d[4]) } else { when.to_string() };
    Some(format!("ครั้งล่าสุด {when} {how}"))
}

/// The rows: what each job does, when, whose, the last run and the next.
pub fn rows(s: &Seen, now_local_minute: i64) -> Vec<Row> {
    jobs(s)
        .iter()
        .map(|j| {
            if let Some(p) = &j.problem {
                return Row::new(j.id.clone(), j.command.clone()).more(format!("phai-cron อ่านบรรทัดนี้ไม่ได้ ({p}) · {}", j.person)).icon("warning");
            }
            let mut more = vec![when_words(&j.spec), if j.person == "root" { "ของระบบ (root)".to_string() } else { format!("ของ {}", j.person) }];
            if j.hand.is_some() {
                more[1] = "เพิ่มเอง".into();
            }
            if let Some(l) = last_words(s, j) {
                more.push(l);
            }
            let (parsed, _) = tab::parse(&format!("{} {}\n", j.spec, j.command));
            if let Some(When::At(sch)) = parsed.first().map(|p| &p.when) {
                if let Some(n) = phai_cron::plan::next(sch, now_local_minute) {
                    more.push(format!("ครั้งถัดไป {}", minute_words(n)));
                }
            }
            Row::new(j.id.clone(), what_words(j)).more(more.join(" · ")).icon("clock")
        })
        .collect()
}

pub fn state_words(s: &Seen) -> String {
    let all = jobs(s);
    let bad = all.iter().filter(|j| j.problem.is_some()).count();
    let n = all.len() - bad;
    let mut w = if s.status.is_empty() { format!("{n} งาน · phai-cron ยังไม่ทำงาน") } else { format!("{n} งาน") };
    let running = s.status.lines().filter(|l| l.split('\t').nth(3) == Some("running")).count();
    if running > 0 {
        w.push_str(&format!(" · กำลังทำอยู่ {running} งาน"));
    }
    if bad > 0 {
        w.push_str(&format!(" · อ่านไม่ได้ {bad} บรรทัด"));
    }
    w
}

/// A job from what was typed: its line (schedule and command), or Err in Thai.
pub fn typed(when: usize, at: &str, command: &str, what: &str) -> Result<(String, String), String> {
    let command = command.trim();
    if command.is_empty() {
        return Err("พิมพ์คำสั่งที่จะให้ทำ".into());
    }
    if command.contains('%') {
        return Err("คำสั่งใช้ % ไม่ได้ (cron ถือว่าเป็นการขึ้นบรรทัดใหม่) ใส่ไว้ในสคริปต์แทน".into());
    }
    if command.chars().any(char::is_control) || what.chars().any(char::is_control) {
        return Err("คำสั่งและคำอธิบายขึ้นบรรทัดใหม่ไม่ได้".into());
    }
    if command.chars().count() > MOST_COMMAND {
        return Err(format!("คำสั่งยาวได้ไม่เกิน {MOST_COMMAND} ตัว ใส่ไว้ในสคริปต์แทน"));
    }
    if what.trim().chars().count() > 60 {
        return Err("คำอธิบายยาวได้ไม่เกิน 60 ตัว".into());
    }
    let hm = || -> Option<(u32, u32)> {
        let (h, m) = at.trim().split_once(':')?;
        let (h, m) = (h.parse().ok()?, m.parse().ok()?);
        (h < 24 && m < 60).then_some((h, m))
    };
    let spec = match when {
        4 => "@reboot".to_string(),
        1 => {
            let m = hm().map(|x| x.1).or_else(|| at.trim().parse().ok().filter(|m| *m < 60)).ok_or("ทุกชั่วโมง: บอกนาที เช่น 15 หรือ 00:15")?;
            format!("{m} * * * *")
        }
        _ => {
            let (h, m) = hm().ok_or("เวลาเป็น ชั่วโมง:นาที เช่น 02:30")?;
            match when {
                2 => format!("{m} {h} * * 1"),
                3 => format!("{m} {h} 1 * *"),
                _ => format!("{m} {h} * * *"),
            }
        }
    };
    let (ok, problems) = tab::parse(&format!("{spec} {command}\n"));
    if ok.len() != 1 || !problems.is_empty() {
        return Err("phai-cron อ่านงานนี้ไม่ได้".into());
    }
    Ok((spec, command.to_string()))
}

/// root's crontab with the job added at the end (its comment above it): Err in Thai when it is there already or too many.
pub fn with_job(root: &str, spec: &str, command: &str, what: &str, all: &[Shown]) -> Result<String, String> {
    if all.iter().any(|j| j.person == "root" && j.command == command && j.spec == spec) {
        return Err("มีงานนี้ในเวลานี้อยู่แล้ว".into());
    }
    if all.iter().filter(|j| j.hand.is_some()).count() >= MOST_BY_HAND {
        return Err(format!("เพิ่มเองได้ไม่เกิน {MOST_BY_HAND} งาน"));
    }
    let mut t = root.to_string();
    if !t.is_empty() && !t.ends_with('\n') {
        t.push('\n');
    }
    let what = what.trim();
    t.push_str(&if what.is_empty() { format!("{HAND}\n") } else { format!("{HAND} {what}\n") });
    t.push_str(&format!("{spec} {command}\n"));
    Ok(t)
}

/// root's crontab without the job at `line` (1-based) and its comment above: Err when it was not added here.
pub fn without_job(root: &str, line: usize) -> Result<String, String> {
    let lines: Vec<&str> = root.split_inclusive('\n').collect();
    let above = line.checked_sub(2).and_then(|i| lines.get(i));
    if line == 0 || line > lines.len() || !above.is_some_and(|l| l.trim().starts_with(HAND)) {
        return Err("ลบได้เฉพาะงานที่เพิ่มจากหน้าต่างนี้".into());
    }
    Ok(lines.iter().enumerate().filter(|(i, _)| *i + 2 != line && *i + 1 != line).map(|(_, l)| *l).collect())
}

pub struct Cron {
    live: Live,
    pub seen: Seen,
    real: bool,
    looked: Instant,
    confirm: Option<String>,
    /// A fixed minute for pictures and tests (local wall minute).
    pub fixed_now: Option<i64>,
}

impl Cron {
    pub fn new(seen: Seen, real: bool) -> Cron {
        let mut live = Live::default();
        live.css = crate::cron_ui::sheet();
        live.set_items("when", WHEN.iter().map(|w| w.to_string()).collect());
        live.choose("when", Some(0));
        let mut c = Cron { live, seen, real, looked: Instant::now(), confirm: None, fixed_now: None };
        for id in ["at", "command", "what"] {
            c.set_box(id, "");
        }
        c.show();
        c
    }

    fn now_minute(&self) -> i64 {
        self.fixed_now.unwrap_or_else(|| {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
            (t + i64::from(phai_sys::tz::local_offset(t))).div_euclid(60)
        })
    }

    fn show(&mut self) {
        self.live.set_text("state", state_words(&self.seen));
        let chosen = self.chosen_id();
        let top = self.live.lists.get("jobs").map(|l| l.top).unwrap_or(0);
        let mut list = List::new(rows(&self.seen, self.now_minute()));
        list.chosen = chosen.and_then(|id| list.rows.iter().position(|r| r.id == id));
        list.top = top.min(list.rows.len().saturating_sub(1));
        self.live.lists.insert("jobs".into(), list);
        self.buttons();
    }

    fn chosen_id(&self) -> Option<String> {
        self.live.chosen("jobs").map(|r| r.id.clone())
    }

    fn chosen_hand(&self) -> Option<Shown> {
        let id = self.chosen_id()?;
        jobs(&self.seen).into_iter().find(|j| j.id == id && j.person == "root" && j.hand.is_some())
    }

    fn buttons(&mut self) {
        let hint = match (self.chosen_id(), self.chosen_hand()) {
            (None, _) => "เลือกงานที่เพิ่มเองในรายการเพื่อลบ",
            (Some(_), None) => "งานของระบบและของแต่ละคนลบจากที่นี่ไม่ได้",
            (Some(_), Some(_)) => "งานนี้เพิ่มเอง ลบได้",
        };
        self.live.set_text("remove_hint", hint);
        if self.chosen_hand().is_some() {
            self.live.off.remove("remove");
        } else {
            self.live.off.insert("remove".into());
        }
        self.live.set_text("remove", if self.confirm.is_some() { "ยืนยันลบงาน" } else { "ลบงานนี้" });
    }

    fn set_box(&mut self, id: &str, s: &str) {
        self.live.edits.insert(id.into(), phai_surface::edit::Edit::new(s));
    }

    fn text(&self, id: &str) -> String {
        self.live.edits.get(id).map(|e| e.text.clone()).unwrap_or_default()
    }

    fn say(&mut self, s: impl Into<String>) {
        self.live.set_text("said", s);
    }

    /// root's crontab written; the window's copy changed when it is.
    fn write_root(&mut self, text: String) -> Result<(), String> {
        if self.real {
            write(&text)?;
        }
        match self.seen.tabs.iter_mut().find(|(p, _)| p == "root") {
            Some(t) => t.1 = text,
            None => {
                self.seen.tabs.push(("root".into(), text));
                self.seen.tabs.sort();
            }
        }
        Ok(())
    }

    /// What is being typed (for a picture).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn typing(&mut self, at: &str, command: &str, what: &str) {
        self.set_box("at", at);
        self.set_box("command", command);
        self.set_box("what", what);
    }
}

/// /etc/crontabs/root written whole (0600, root's: phai-cron refuses one others can write), then renamed.
#[cfg(unix)]
fn write(text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let go = || -> std::io::Result<()> {
        let dir = std::path::Path::new(phai_cron::CRONTABS);
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(".root.new");
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, dir.join("root"))
    };
    go().map_err(|e| format!("บันทึก {}/root ไม่ได้: {e}", phai_cron::CRONTABS))
}

#[cfg(not(unix))]
fn write(_: &str) -> Result<(), String> {
    Ok(())
}

impl CronEvents for Cron {
    fn add(&mut self, _sender: &Control) {
        let (spec, command) = match typed(self.live.chosen_index("when").unwrap_or(0), &self.text("at"), &self.text("command"), &self.text("what")) {
            Ok(x) => x,
            Err(e) => return self.say(e),
        };
        let what = self.text("what");
        let new = match with_job(self.seen.root(), &spec, &command, &what, &jobs(&self.seen)) {
            Ok(t) => t,
            Err(e) => return self.say(e),
        };
        match self.write_root(new) {
            Ok(()) => {
                let line = self.seen.root().lines().count();
                for id in ["command", "what"] {
                    self.set_box(id, "");
                }
                self.show();
                if let Some(l) = self.live.lists.get_mut("jobs") {
                    l.chosen = l.rows.iter().position(|r| r.id == format!("root:{line}"));
                    if let Some(c) = l.chosen {
                        l.top = c.saturating_sub(3);
                    }
                }
                self.buttons();
                self.say(format!("เพิ่มงานแล้ว: {}", when_words(&spec)));
            }
            Err(e) => self.say(e),
        }
    }

    fn remove(&mut self, _sender: &Control) {
        let Some(j) = self.chosen_hand() else { return };
        if self.confirm.as_deref() != Some(j.id.as_str()) {
            self.confirm = Some(j.id.clone());
            self.say("ลบแล้วงานนี้จะไม่ทำอีก กด ยืนยันลบงาน");
            return self.buttons();
        }
        self.confirm = None;
        let line: usize = j.id.rsplit(':').next().and_then(|n| n.parse().ok()).unwrap_or(0);
        let r = without_job(self.seen.root(), line).and_then(|t| self.write_root(t));
        match r {
            Ok(()) => {
                self.show();
                self.say(format!("ลบงานแล้ว: {}", what_words(&j)));
            }
            Err(e) => self.say(e),
        }
        self.buttons();
    }
}

impl Program for Cron {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::cron_ui::OWN_SIZE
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

    fn chose(&mut self, id: &str, _index: usize) {
        if id == "jobs" {
            self.confirm = None;
            self.say("");
            self.buttons();
        }
    }

    fn tick(&mut self) -> bool {
        #[cfg(unix)]
        if self.real && self.looked.elapsed() >= LOOK_EVERY {
            self.looked = Instant::now();
            let s = Seen::read();
            if s != self.seen {
                self.seen = s;
                self.confirm = None;
                self.show();
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 16 ธ.ค. 2569 16:45, local.
    fn now() -> i64 {
        phai_sys::tz::days_from_civil(2026, 12, 16) * 1440 + 16 * 60 + 45
    }

    fn row(c: &Cron, id: &str) -> Row {
        c.live.lists["jobs"].rows.iter().find(|r| r.id == id).unwrap().clone()
    }

    #[test]
    fn every_job_in_thai() {
        assert_eq!(when_words("0 2 * * *"), "ทุกวัน 02:00");
        assert_eq!(when_words("*/15 * * * *"), "ทุก 15 นาที");
        assert_eq!(when_words("0 * * * *"), "ทุกชั่วโมง นาทีที่ 0");
        assert_eq!(when_words("0 3 * * 6"), "ทุกวันเสาร์ 03:00");
        assert_eq!(when_words("30 4 * * 7"), "ทุกวันอาทิตย์ 04:30");
        assert_eq!(when_words("0 5 1 * *"), "ทุกวันที่ 1 ของเดือน 05:00");
        assert_eq!(when_words("@reboot"), "ทุกครั้งที่เครื่องเปิด");
        assert_eq!(when_words("1-5 2 * 3 *"), "เวลาแบบ cron: 1-5 2 * 3 *");
        let mut c = Cron::new(Seen::example(), false);
        c.fixed_now = Some(now());
        c.show();
        assert_eq!(minute_words(now()), "16 ธ.ค. 2569 16:45");
        let daily = row(&c, "root:5");
        assert_eq!(daily.words, "งานประจำวันของระบบ (รวมการสำรองข้อมูล)");
        assert_eq!(daily.more, "ทุกวัน 02:00 · ของระบบ (root) · ครั้งล่าสุด 16 ธ.ค. 2569 02:00 จบปกติ · ครั้งถัดไป 17 ธ.ค. 2569 02:00");
        let mine = row(&c, "root:9");
        assert_eq!(mine.words, "ส่งรายงานยอดขายให้บัญชี");
        assert_eq!(mine.more, "ทุกวัน 18:30 · เพิ่มเอง · ครั้งล่าสุด 15 ธ.ค. 2569 18:30 ไม่สำเร็จ (exit 1) · ครั้งถัดไป 16 ธ.ค. 2569 18:30");
        assert_eq!(row(&c, "somchai:1").more, "ทุกครั้งที่เครื่องเปิด · ของ somchai");
        assert_eq!(state_words(&c.seen), "7 งาน");
        let broken = Seen { tabs: vec![("root".into(), "61 * * * * x\n".into())], status: String::new() };
        assert!(state_words(&broken).contains("อ่านไม่ได้ 1 บรรทัด"));
        assert!(rows(&broken, now())[0].more.starts_with("phai-cron อ่านบรรทัดนี้ไม่ได้"));
    }

    #[test]
    fn what_is_typed_is_checked() {
        assert_eq!(typed(0, "2:30", " /root/a.sh ", "").unwrap(), ("30 2 * * *".into(), "/root/a.sh".into()));
        assert_eq!(typed(1, "15", "x", "").unwrap().0, "15 * * * *");
        assert_eq!(typed(2, "08:00", "x", "").unwrap().0, "0 8 * * 1");
        assert_eq!(typed(3, "23:59", "x", "").unwrap().0, "59 23 1 * *");
        assert_eq!(typed(4, "", "x", "").unwrap().0, "@reboot");
        assert!(typed(0, "24:00", "x", "").unwrap_err().contains("ชั่วโมง:นาที"));
        assert!(typed(0, "02:00", "", "").is_err());
        assert!(typed(0, "02:00", "date +%F", "").unwrap_err().contains("%"));
        assert!(typed(0, "02:00", "a\nb", "").is_err());
        assert!(typed(0, "02:00", &"x".repeat(1001), "").is_err());
    }

    /// Added at the end with its comment; removed leaves root's file byte for byte; the system's refused.
    #[test]
    fn added_and_removed_leaves_the_rest() {
        let s = Seen::example();
        let root = s.root().to_string();
        let t = with_job(&root, "0 1 * * *", "/root/x.sh", "ทดลอง", &jobs(&s)).unwrap();
        assert!(t.ends_with(&format!("{HAND} ทดลอง\n0 1 * * * /root/x.sh\n")));
        let line = t.lines().count();
        assert_eq!(without_job(&t, line).unwrap(), root);
        assert!(without_job(&root, 5).unwrap_err().contains("เฉพาะงานที่เพิ่ม"), "the daily job");
        assert!(with_job(&root, "30 18 * * *", "/root/sales-report.sh", "", &jobs(&s)).unwrap_err().contains("อยู่แล้ว"));
        assert_eq!(with_job("", "@reboot", "x", "", &[]).unwrap(), format!("{HAND}\n@reboot x\n"));
    }

    /// On a Phai Server, as root (`--ignored`): a daily job at the next minute added from the
    /// window, run by phai-cron (its file made, its status `exit 0`), removed again; root's
    /// crontab byte for byte as it was.
    #[cfg(unix)]
    #[test]
    #[ignore]
    fn on_the_machine() {
        let _ = std::fs::remove_file("/root/cron-ran");
        let before = Seen::read();
        let mut c = Cron::new(before.clone(), true);
        // at least 20 s ahead, so phai-cron sees the file before that minute
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 + 80;
        let m = (t + i64::from(phai_sys::tz::local_offset(t))).div_euclid(60).rem_euclid(1440);
        let at = format!("{:02}:{:02}", m / 60, m % 60);
        c.typing(&at, "date > /root/cron-ran", "ลองจากหน้าต่าง");
        c.clicked(FORM.get("add").unwrap());
        assert!(c.live.text["said"].starts_with("เพิ่มงานแล้ว"), "{}", c.live.text["said"]);
        let ran = (0..200).any(|_| {
            std::thread::sleep(Duration::from_secs(1));
            std::path::Path::new("/root/cron-ran").exists()
        });
        assert!(ran, "phai-cron ran it");
        std::thread::sleep(Duration::from_secs(2));
        let status = std::fs::read_to_string(STATUS).unwrap_or_default();
        let line = status.lines().find(|l| l.ends_with("date > /root/cron-ran")).unwrap_or("").to_string();
        println!("status: {line}");
        assert!(line.contains("exit 0"));
        c.tick();
        let id = c.live.lists["jobs"].rows.iter().position(|r| r.words == "ลองจากหน้าต่าง").unwrap();
        c.live.lists.get_mut("jobs").unwrap().chosen = Some(id);
        c.chose("jobs", id);
        c.clicked(FORM.get("remove").unwrap());
        c.clicked(FORM.get("remove").unwrap());
        assert_eq!(c.live.text["said"], "ลบงานแล้ว: ลองจากหน้าต่าง");
        assert_eq!(Seen::read().root(), before.root());
        let _ = std::fs::remove_file("/root/cron-ran");
    }

    #[test]
    fn the_window() {
        let mut c = Cron::new(Seen::example(), false);
        c.fixed_now = Some(now());
        let (add, remove) = (FORM.get("add").unwrap(), FORM.get("remove").unwrap());
        assert!(c.live.off.contains("remove"));
        c.typing("25:00", "/root/x.sh", "");
        c.clicked(add);
        assert!(c.live.text["said"].contains("ชั่วโมง:นาที"));
        c.typing("01:00", "/root/x.sh", "ทดลอง");
        c.clicked(add);
        assert_eq!(c.live.text["said"], "เพิ่มงานแล้ว: ทุกวัน 01:00");
        assert_eq!(c.chosen_id().as_deref(), Some("root:11"), "the new job chosen");
        assert!(!c.live.off.contains("remove"));
        c.clicked(remove);
        assert_eq!(c.live.text["remove"], "ยืนยันลบงาน");
        c.clicked(remove);
        assert_eq!(c.live.text["said"], "ลบงานแล้ว: ทดลอง");
        assert_eq!(c.seen, Seen::example());
        // a system job chosen: not removed
        let i = c.live.lists["jobs"].rows.iter().position(|r| r.id == "root:5").unwrap();
        c.live.lists.get_mut("jobs").unwrap().chosen = Some(i);
        c.chose("jobs", i);
        assert!(c.live.off.contains("remove"));
        assert_eq!(c.live.text["remove_hint"], "งานของระบบและของแต่ละคนลบจากที่นี่ไม่ได้");
    }
}
