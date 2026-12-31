//! Time: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in time_ui.rs, which Phai Studio writes from time.phf.
//!
//! Phai Clock, the machine's clock kept by phai-ntp: the time now, how well it is kept and from
//! whom (/run/phai-ntp/status), the time servers asked (/etc/phai/ntp.conf: added and removed
//! here), whether the office's machines set their clocks from this one (`serve`) and whether the
//! other Phai Servers on the LAN are asked too (`find`). A change is written, then phai-ntp is
//! restarted (`phai-init restart phai-ntp`).
//!
//! What it bears:
//! - No settings file: phai-ntp's default (pool.ntp.org, serving the office) shown; the first change writes it.
//! - A file phai-ntp cannot read: shown, the reason said, nothing changed from here.
//! - No status yet (phai-ntp not running, or just started): said so; the rows say "ยังไม่ได้ถาม".
//! - No server at all: allowed (the machine's own clock, served to the office with local-stratum),
//!   said in the state line.
//! - A name with spaces, `#`, a scheme or a path, too long, the same twice, more than [`MOST`]: refused.
//! - phai-ntp failing to start with the new file: the old file put back and phai-ntp started again.
//! - One job at a time; the status and the file read again every two seconds, the clock every second.

#![cfg_attr(not(unix), allow(dead_code))]

use crate::time_ui::{clicked, TimeEvents, FORM};
use phai_ntp::conf::Conf;
use phai_surface::{Control, Form, List, Live, Row};
use phai_ui::drawn::Program;
use std::time::{Duration, Instant};

const LOOK_EVERY: Duration = Duration::from_secs(2);
const STATUS: &str = "/run/phai-ntp/status";
/// The most time servers asked.
pub const MOST: usize = 8;

/// What the window knows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    /// ntp.conf, or empty when there is none (phai-ntp's default then).
    pub text: String,
    pub file: bool,
    /// /run/phai-ntp/status, empty when there is none.
    pub status: String,
}

impl Seen {
    #[cfg(unix)]
    pub fn read() -> Seen {
        let (text, file) = match std::fs::read_to_string(phai_ntp::conf::PATH) {
            Ok(t) => (t, true),
            Err(_) => (String::new(), false),
        };
        Seen { text, file, status: std::fs::read_to_string(STATUS).unwrap_or_default() }
    }

    /// A Server keeping time from the pool and a server of the office's ISP (a picture on Windows).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn example() -> Seen {
        Seen {
            text: "pool pool.ntp.org\nserver time.navy.mi.th\nserve on\nlocal-stratum 10\n".into(),
            file: true,
            status: "synchronized yes\nstratum 2\nrefid 162.159.200.1\noffset_ms 0.412\npeer pool.ntp.org delay_ms 18.250 jitter_ms 0.311\nfrequency_ppm -3.120\nerror_ms 0.900\nserver pool.ntp.org 162.159.200.1 reach 377 poll 64\nserver pool.ntp.org 203.150.19.26 reach 377 poll 64\nserver time.navy.mi.th 203.158.118.2 reach 0 poll 64\n".into(),
        }
    }

    /// The settings: phai-ntp's default when there is no file.
    pub fn conf(&self) -> Result<Conf, String> {
        if self.file {
            phai_ntp::conf::parse(&self.text)
        } else {
            Ok(Conf::default())
        }
    }

    fn line(&self, key: &str) -> Option<&str> {
        self.status.lines().find_map(|l| l.strip_prefix(key).and_then(|r| r.strip_prefix(' ')))
    }
}

/// The file's text for `c` (phai-ntp's own words, its reader takes them back).
pub fn render(c: &Conf) -> String {
    let mut t = String::from("# Phai's clock (phai-ntp), written by นาฬิกาไผ่ · Phai Clock\n");
    for (name, n) in &c.servers {
        t.push_str(&format!("{} {name}\n", if *n > 1 { "pool" } else { "server" }));
    }
    t.push_str(&format!("find {}\nserve {}\n", if c.find { "on" } else { "off" }, if c.serve { "on" } else { "off" }));
    match c.local_stratum {
        Some(s) => t.push_str(&format!("local-stratum {s}\n")),
        None => t.push_str("local-stratum off\n"),
    }
    t
}

/// A time server typed: a host name or an address, checked. Err in Thai.
pub fn typed(name: &str, c: &Conf) -> Result<(String, usize), String> {
    let name = name.trim().trim_end_matches('.').to_ascii_lowercase();
    if name.is_empty() {
        return Err("พิมพ์ชื่อหรือที่อยู่ของเซิร์ฟเวอร์เวลา".into());
    }
    let ok = name.len() <= 253 && name.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | ':' | '%')) && !name.starts_with(['-', '.']);
    if !ok {
        return Err("ชื่อเซิร์ฟเวอร์ใช้ได้แค่ a-z 0-9 . - หรือเป็นที่อยู่ IP (ไม่มี http:// หรือ /)".into());
    }
    if c.servers.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name)) {
        return Err(format!("{name} อยู่ในรายการแล้ว"));
    }
    if c.servers.len() >= MOST {
        return Err(format!("ถามได้ไม่เกิน {MOST} เซิร์ฟเวอร์"));
    }
    // a pool's name gives several servers: up to four of its addresses asked
    let n = if name.split('.').any(|p| p == "pool") { 4 } else { 1 };
    Ok((name, n))
}

/// The rows: each server, whether it is the one the clock follows, answering or not.
pub fn rows(c: &Conf, s: &Seen) -> Vec<Row> {
    let peer = s.line("peer").and_then(|l| l.split_whitespace().next());
    c.servers
        .iter()
        .map(|(name, n)| {
            let reach: Vec<u32> = s.status.lines().filter_map(|l| l.strip_prefix("server ")).filter(|l| l.split_whitespace().next() == Some(name.as_str())).filter_map(|l| l.split_whitespace().nth(3).and_then(|r| u32::from_str_radix(r, 8).ok())).collect();
            let kind = if *n > 1 { format!("กลุ่มเซิร์ฟเวอร์ ใช้ได้ถึง {n} เครื่อง") } else { "เซิร์ฟเวอร์".into() };
            let how = if peer == Some(name.as_str()) {
                let off = s.line("offset_ms").and_then(|o| o.parse::<f64>().ok()).unwrap_or(0.0);
                format!("นาฬิกาตามเครื่องนี้อยู่ ต่างกัน {:.1} ms", off.abs())
            } else if s.status.is_empty() {
                "ยังไม่ได้ถาม".into()
            } else if reach.iter().any(|r| *r != 0) {
                "ตอบอยู่".into()
            } else if reach.is_empty() {
                "ยังหาที่อยู่ไม่เจอ".into()
            } else {
                "ยังไม่ตอบ".into()
            };
            Row::new(name.clone(), name.clone()).more(format!("{kind} · {how}")).icon("clock")
        })
        .collect()
}

/// The line under the clock.
pub fn state_words(s: &Seen) -> String {
    let c = match s.conf() {
        Ok(c) => c,
        Err(e) => return format!("อ่านไฟล์ {} ไม่ได้ ({e}) จึงยังเปลี่ยนจากที่นี่ไม่ได้", phai_ntp::conf::PATH),
    };
    let mut w = if s.status.is_empty() {
        "phai-ntp ยังไม่ทำงาน นาฬิกาเดินเองไปก่อน".to_string()
    } else if s.line("synchronized") == Some("yes") {
        let off = s.line("offset_ms").and_then(|o| o.parse::<f64>().ok()).unwrap_or(0.0);
        let peer = s.line("peer").and_then(|l| l.split_whitespace().next()).unwrap_or("?");
        format!("เวลาตรงแล้ว ตาม {peer} ต่างกัน {:.1} ms", off.abs())
    } else if s.line("refid") == Some("LOCL") {
        "ไม่มีเซิร์ฟเวอร์ตอบ ใช้นาฬิกาของเครื่องเอง".into()
    } else {
        "กำลังตั้งเวลา…".into()
    };
    if c.servers.is_empty() {
        w = "ไม่ได้ถามเซิร์ฟเวอร์ไหน ใช้นาฬิกาของเครื่องเอง".into();
    }
    if c.serve {
        w.push_str(" · เครื่องในออฟฟิศตั้งเวลาจากที่นี่");
    }
    w
}

/// The time now on this machine's clock, in its time zone: 16 ธ.ค. 2569 16:45:12 (UTC+7).
pub fn now_words(unix: i64, offset: i32) -> String {
    let local = unix + i64::from(offset);
    let t = local.rem_euclid(86_400);
    let (h, m) = (offset / 3600, (offset.abs() % 3600) / 60);
    let zone = if m == 0 { format!("UTC{h:+}") } else { format!("UTC{h:+}:{m:02}") };
    format!("{} {:02}:{:02}:{:02} ({zone})", crate::cert::thai_date(local), t / 3600, t / 60 % 60, t % 60)
}

pub struct Time {
    live: Live,
    pub seen: Seen,
    real: bool,
    looked: Instant,
    shown_second: i64,
    job: Option<std::sync::mpsc::Receiver<(Result<String, String>, String)>>,
    /// The boxes' state as last shown (a click on one is a change to make).
    shown_checks: (bool, bool),
    /// A fixed time for pictures and tests.
    pub fixed_now: Option<i64>,
}

impl Time {
    pub fn new(seen: Seen, real: bool) -> Time {
        let mut live = Live::default();
        live.css = crate::time_ui::sheet();
        let mut t = Time { live, seen, real, looked: Instant::now(), shown_second: -1, job: None, shown_checks: (false, false), fixed_now: None };
        t.set_box("");
        t.show();
        t
    }

    fn now(&self) -> i64 {
        self.fixed_now.unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0))
    }

    fn show(&mut self) {
        self.live.set_text("state", state_words(&self.seen));
        let c = self.seen.conf();
        let chosen = self.live.chosen("servers").map(|r| r.id.clone());
        let mut list = List::new(c.as_ref().map(|c| rows(c, &self.seen)).unwrap_or_default());
        list.chosen = chosen.and_then(|id| list.rows.iter().position(|r| r.id == id));
        self.live.lists.insert("servers".into(), list);
        let (serve, find) = c.as_ref().map(|c| (c.serve, c.find)).unwrap_or((false, false));
        for (id, on) in [("serve", serve), ("find", find)] {
            if on {
                self.live.checked.insert(id.into());
            } else {
                self.live.checked.remove(id);
            }
        }
        self.shown_checks = (serve, find);
        self.live.off.clear();
        if c.is_err() {
            self.live.off.extend(["server", "add", "remove", "serve", "find"].map(String::from));
        } else if self.live.chosen("servers").is_none() {
            self.live.off.insert("remove".into());
        }
        self.clock();
    }

    fn clock(&mut self) {
        let now = self.now();
        if now != self.shown_second {
            self.shown_second = now;
            self.live.set_text("now", now_words(now, phai_sys::tz::local_offset(now)));
        }
    }

    fn set_box(&mut self, s: &str) {
        self.live.edits.insert("server".into(), phai_surface::edit::Edit::new(s));
    }

    fn say(&mut self, s: impl Into<String>) {
        self.live.set_text("said", s);
    }

    /// `c` written and phai-ntp restarted, beside the window.
    fn change(&mut self, c: &Conf, done: String) {
        let new = render(c);
        self.say("กำลังบันทึกและเริ่ม phai-ntp ใหม่…");
        let (tx, rx) = std::sync::mpsc::channel();
        self.job = Some(rx);
        let (real, old, had) = (self.real, self.seen.text.clone(), self.seen.file);
        std::thread::spawn(move || {
            let r = if real { apply(had.then_some(old.as_str()), &new) } else { Ok(()) };
            let _ = tx.send(match r {
                Ok(()) => (Ok(done), new),
                Err(e) => (Err(e), old),
            });
        });
    }

    /// A name typed in the box (for a picture).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn typing(&mut self, s: &str) {
        self.set_box(s);
    }
}

/// `new` written over ntp.conf (whole, then renamed) and phai-ntp restarted; when it does not
/// start, `old` put back (or the file removed, when there was none) and phai-ntp started again.
#[cfg(unix)]
fn apply(old: Option<&str>, new: &str) -> Result<(), String> {
    use std::io::Write;
    let path = std::path::Path::new(phai_ntp::conf::PATH);
    let write = |text: &str| -> std::io::Result<()> {
        std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new("/")))?;
        let tmp = path.with_extension("conf.new");
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    };
    // phai-ntp's line in phai-init's status: (state, pid, restarts)
    let line = || -> Option<(String, String, String)> {
        let o = std::process::Command::new("phai-init").arg("status").output().ok()?;
        let text = String::from_utf8_lossy(&o.stdout).into_owned();
        let l = text.lines().find(|l| l.split_whitespace().next() == Some("phai-ntp"))?.to_string();
        let w: Vec<&str> = l.split_whitespace().collect();
        Some((w.get(1)?.to_string(), w.get(4)?.to_string(), w.get(6)?.to_string()))
    };
    // phai-init restarts in the background: a new phai-ntp running, still the same one a second
    // later (a file it refuses ends it at once), within 15 s
    let restart = || -> Result<(), String> {
        let old = line().map(|l| l.1);
        let o = std::process::Command::new("phai-init").args(["restart", "phai-ntp"]).output().map_err(|e| e.to_string())?;
        if !o.status.success() {
            return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
        }
        let until = Instant::now() + Duration::from_secs(15);
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(250));
            if let Some(now) = line().filter(|l| l.0 == "running" && Some(&l.1) != old.as_ref()) {
                std::thread::sleep(Duration::from_secs(1));
                if line().as_ref() == Some(&now) {
                    return Ok(());
                }
            }
        }
        Err("phai-ntp ไม่ทำงานต่อ".into())
    };
    write(new).map_err(|e| format!("บันทึก {} ไม่ได้: {e}", phai_ntp::conf::PATH))?;
    if let Err(e) = restart() {
        let back = match old {
            Some(o) => write(o),
            None => std::fs::remove_file(path),
        };
        let again = back.map_err(|e| e.to_string()).and_then(|_| restart());
        return Err(match again {
            Ok(()) => format!("ใช้ค่าใหม่ไม่ได้ ({e}) จึงกลับไปใช้ค่าเดิม"),
            Err(b) => format!("ใช้ค่าใหม่ไม่ได้ ({e}) และกลับไปใช้ค่าเดิมไม่ได้ ({b})"),
        });
    }
    Ok(())
}

#[cfg(not(unix))]
fn apply(_: Option<&str>, _: &str) -> Result<(), String> {
    Ok(())
}

impl TimeEvents for Time {
    fn add(&mut self, _sender: &Control) {
        if self.job.is_some() {
            return self.say("กำลังทำอยู่ รอสักครู่");
        }
        let Ok(mut c) = self.seen.conf() else { return };
        let typed_now = self.live.edits.get("server").map(|e| e.text.clone()).unwrap_or_default();
        match typed(&typed_now, &c) {
            Ok((name, n)) => {
                c.servers.push((name.clone(), n));
                self.change(&c, format!("เพิ่ม {name} แล้ว"));
            }
            Err(e) => self.say(e),
        }
    }

    fn remove(&mut self, _sender: &Control) {
        if self.job.is_some() {
            return self.say("กำลังทำอยู่ รอสักครู่");
        }
        let (Ok(mut c), Some(id)) = (self.seen.conf(), self.live.chosen("servers").map(|r| r.id.clone())) else { return };
        c.servers.retain(|(n, _)| *n != id);
        let left = if c.servers.is_empty() { " ตอนนี้ใช้นาฬิกาของเครื่องเอง" } else { "" };
        self.change(&c, format!("ลบ {id} ออกแล้ว{left}"));
    }
}

impl Program for Time {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::time_ui::OWN_SIZE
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
        if id == "servers" && self.job.is_none() {
            self.live.off.remove("remove");
            self.say("");
        }
    }

    /// The answer taken; a box clicked made into a change; the clock each second; the files every two.
    fn tick(&mut self) -> bool {
        let mut again = false;
        if let Some(rx) = &self.job {
            if let Ok((r, text)) = rx.try_recv() {
                self.job = None;
                if r.is_ok() {
                    self.seen.file = true;
                    self.set_box("");
                }
                self.seen.text = text;
                self.show();
                match r {
                    Ok(w) | Err(w) => self.say(w),
                }
                again = true;
            }
        }
        let now = (self.live.checked.contains("serve"), self.live.checked.contains("find"));
        if self.job.is_none() && now != self.shown_checks {
            if let Ok(mut c) = self.seen.conf() {
                let words = if now.0 != self.shown_checks.0 {
                    if now.0 { "เครื่องในออฟฟิศตั้งเวลาจากเครื่องนี้ได้แล้ว" } else { "เครื่องนี้ไม่ตอบเวลาให้ออฟฟิศแล้ว" }
                } else if now.1 {
                    "ถาม Phai Server เครื่องอื่นในวงแลนด้วยแล้ว"
                } else {
                    "ไม่ถาม Phai Server เครื่องอื่นแล้ว"
                };
                (c.serve, c.find) = now;
                self.shown_checks = now;
                self.change(&c, words.into());
                again = true;
            }
        }
        let before = self.shown_second;
        self.clock();
        again |= before != self.shown_second;
        #[cfg(unix)]
        if self.real && self.job.is_none() && self.looked.elapsed() >= LOOK_EVERY {
            self.looked = Instant::now();
            let s = Seen::read();
            if s != self.seen {
                self.seen = s;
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

    fn wait(t: &mut Time) {
        // a pause each round: spinning would starve the job's thread on a one-CPU machine
        while t.busy() {
            t.tick();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn what_it_says() {
        let s = Seen::example();
        let c = s.conf().unwrap();
        let r = rows(&c, &s);
        assert_eq!(r[0].more, "กลุ่มเซิร์ฟเวอร์ ใช้ได้ถึง 4 เครื่อง · นาฬิกาตามเครื่องนี้อยู่ ต่างกัน 0.4 ms");
        assert_eq!(r[1].more, "เซิร์ฟเวอร์ · ยังไม่ตอบ");
        assert_eq!(state_words(&s), "เวลาตรงแล้ว ตาม pool.ntp.org ต่างกัน 0.4 ms · เครื่องในออฟฟิศตั้งเวลาจากที่นี่");
        let none = Seen::default();
        assert!(state_words(&none).starts_with("phai-ntp ยังไม่ทำงาน"), "no status, the default file");
        assert_eq!(rows(&none.conf().unwrap(), &none)[0].more, "กลุ่มเซิร์ฟเวอร์ ใช้ได้ถึง 4 เครื่อง · ยังไม่ได้ถาม");
        let local = Seen { status: "synchronized no\nstratum 10\nrefid LOCL\n".into(), ..Seen::example() };
        assert!(state_words(&local).starts_with("ไม่มีเซิร์ฟเวอร์ตอบ"));
        assert_eq!(now_words(1_797_414_312, 7 * 3600), "16 ธ.ค. 2569 16:45:12 (UTC+7)");
        assert_eq!(now_words(0, 19800), "1 ม.ค. 2513 05:30:00 (UTC+5:30)");
        let broken = Seen { text: "serve maybe\n".into(), file: true, status: String::new() };
        assert!(state_words(&broken).starts_with("อ่านไฟล์"));
    }

    #[test]
    fn what_is_typed_is_checked() {
        let c = Seen::example().conf().unwrap();
        assert_eq!(typed(" Time.Example.com. ", &c).unwrap(), ("time.example.com".into(), 1));
        assert_eq!(typed("th.pool.ntp.org", &c).unwrap().1, 4);
        assert_eq!(typed("192.168.1.1", &c).unwrap().1, 1);
        assert!(typed("", &c).is_err());
        assert!(typed("http://x.org/", &c).unwrap_err().contains("http://"));
        assert!(typed("a b", &c).is_err());
        assert!(typed("x # y", &c).is_err());
        assert!(typed("-x", &c).is_err());
        assert!(typed("POOL.ntp.org", &c).unwrap_err().contains("อยู่ในรายการแล้ว"));
        let full = Conf { servers: (0..MOST).map(|i| (format!("t{i}.org"), 1)).collect(), ..Conf::default() };
        assert!(typed("t9.org", &full).unwrap_err().contains("ไม่เกิน"));
    }

    /// What is written is read back by phai-ntp the same.
    #[test]
    fn written_is_read_back() {
        for c in [Seen::example().conf().unwrap(), Conf::default(), Conf { servers: vec![], find: true, serve: false, local_stratum: None }] {
            assert_eq!(phai_ntp::conf::parse(&render(&c)).unwrap(), c);
        }
    }

    /// On a Phai Server, as root (`--ignored`): a server added from the window reaches phai-ntp
    /// (restarted, asking it), then removed; ntp.conf as it was (or gone, if it was not there).
    #[cfg(unix)]
    #[test]
    #[ignore]
    fn on_the_machine() {
        let before = Seen::read();
        let mut t = Time::new(before.clone(), true);
        t.typing("127.0.0.1");
        t.clicked(FORM.get("add").unwrap());
        wait(&mut t);
        assert_eq!(t.live.text["said"], "เพิ่ม 127.0.0.1 แล้ว");
        // phai-ntp asks it within a few seconds: its status names it
        let asked = (0..20).any(|_| {
            std::thread::sleep(Duration::from_millis(500));
            Seen::read().status.lines().any(|l| l.starts_with("server 127.0.0.1 "))
        });
        assert!(asked, "phai-ntp asks the new server");
        println!("status: {}", Seen::read().status.lines().find(|l| l.starts_with("server 127.0.0.1 ")).unwrap_or(""));
        let i = t.live.lists["servers"].rows.iter().position(|r| r.id == "127.0.0.1").unwrap();
        t.live.lists.get_mut("servers").unwrap().chosen = Some(i);
        t.chose("servers", i);
        t.clicked(FORM.get("remove").unwrap());
        wait(&mut t);
        assert_eq!(t.live.text["said"], "ลบ 127.0.0.1 ออกแล้ว");
        let after = Seen::read();
        assert_eq!(after.conf().unwrap(), before.conf().unwrap(), "the same settings");
        // put the file back as it was, comments and all
        if before.file {
            std::fs::write(phai_ntp::conf::PATH, &before.text).unwrap();
        } else {
            std::fs::remove_file(phai_ntp::conf::PATH).unwrap();
        }
    }

    #[test]
    fn the_window() {
        let mut t = Time::new(Seen::example(), false);
        let (add, remove) = (FORM.get("add").unwrap(), FORM.get("remove").unwrap());
        assert!(t.live.off.contains("remove"), "nothing chosen");
        assert!(t.live.checked.contains("serve") && !t.live.checked.contains("find"));
        t.typing("http://bad");
        t.clicked(add);
        assert!(t.job.is_none() && t.live.text["said"].contains("http://"));
        t.typing("clock.office.lan");
        t.clicked(add);
        wait(&mut t);
        assert_eq!(t.live.text["said"], "เพิ่ม clock.office.lan แล้ว");
        assert!(t.seen.text.contains("server clock.office.lan\n"));
        // remove the pool
        t.live.lists.get_mut("servers").unwrap().chosen = Some(0);
        t.chose("servers", 0);
        assert!(!t.live.off.contains("remove"));
        t.clicked(remove);
        wait(&mut t);
        assert_eq!(t.live.text["said"], "ลบ pool.ntp.org ออกแล้ว");
        assert!(!t.seen.text.contains("pool.ntp.org"));
        // a box clicked: written
        t.live.checked.insert("find".into());
        t.tick();
        wait(&mut t);
        assert_eq!(t.live.text["said"], "ถาม Phai Server เครื่องอื่นในวงแลนด้วยแล้ว");
        assert!(t.seen.text.contains("find on\n") && t.seen.text.contains("serve on\n"));
        t.live.checked.remove("serve");
        t.tick();
        wait(&mut t);
        assert_eq!(t.live.text["said"], "เครื่องนี้ไม่ตอบเวลาให้ออฟฟิศแล้ว");
        assert!(t.seen.text.contains("serve off\n"));
        // a file phai-ntp cannot read: nothing to change from here
        let b = Time::new(Seen { text: "serve maybe\n".into(), file: true, status: String::new() }, false);
        assert!(b.live.off.contains("add") && b.live.off.contains("serve"));
    }
}
