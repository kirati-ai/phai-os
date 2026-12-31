//! Dns: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in dns_ui.rs, which Phai Studio writes from dns.phf.
//!
//! Phai DNS, the management program of Phai Server's ชื่อเครื่องในออฟฟิศ role (`phai-dns serve`,
//! blueprint 7.1 decision 50). It shows the names the role answers - this server, the names
//! people added, the names Phai DHCP's machines gave - and writes only the role's settings,
//! `/etc/phai/dns.conf`, a line at a time: a name added or removed, where other names are asked.
//! The domain is not written here (the role takes Phai DHCP's, so both say the same); SIGHUP tells
//! the role to read the settings again. Turning it on and off is phaid's (`service-on name=dns`),
//! which also tells Phai DHCP to give machines this server as their name server.
//!
//! What it bears:
//! - The role off or never turned on: the window says so, names can still be made ready.
//! - A settings file made by hand with a mistake: the window says which line and writes nothing
//!   the role's own parser would refuse.
//! - A name typed in Thai, in capitals, with a dot, or this server's own: refused or made right
//!   (capitals made small), with why in Thai; a name added again moves to its new address.
//! - Thousands of names from DHCP: the files are read again only when they change, looked at
//!   every two seconds.

#![cfg_attr(not(unix), allow(dead_code))]

use crate::dns_ui::{clicked, DnsEvents, FORM};
use phai_ui::drawn::Program;
use phai_dns::{label_ok, Settings};
use phai_surface::{Control, Form, List, Live, Row};
use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant, SystemTime};

pub const SETTINGS: &str = "/etc/phai/dns.conf";
const STATUS: &str = phai_dns::STATUS;
const NAMES: &str = phai_dhcp::SERVER_NAMES;
/// The web role's sites' names, answered as this server (docs/web.md).
const WEB_NAMES: &str = "/run/phai-web/names";
/// The web role is on: its names are answered only then (as the role does).
const WEB_ON: &str = "/etc/runlevels/default/phai-web";
const DHCP_SETTINGS: &str = "/etc/phai/dhcp.conf";
/// The role is on: its runlevel link (the link itself; it points at /etc/init.d).
const ON: &str = "/etc/runlevels/default/phai-dns";
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// What the window knows of the machine, from its files (or given, in tests and pictures).
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub settings: String,
    /// The status file's fields; None when the role is not running.
    pub status: Option<BTreeMap<String, String>>,
    /// Phai DHCP's names file: `NAME ADDRESS` a line.
    pub dhcp_names: String,
    /// Phai Web's names file: a name a line.
    pub web_names: String,
    /// The domain when the settings name none (Phai DHCP's, else home.arpa).
    pub domain: String,
    pub on: bool,
    /// This machine's name.
    pub host: String,
}

impl Seen {
    #[cfg(unix)]
    pub fn read() -> Seen {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        let dhcp = read(DHCP_SETTINGS);
        let domain = dhcp.lines().find_map(|l| {
            let (k, v) = l.split('#').next()?.split_once('=')?;
            (k.trim() == "domain" && !v.trim().is_empty()).then(|| v.trim().to_ascii_lowercase())
        });
        Seen {
            settings: read(SETTINGS),
            status: std::fs::read_to_string(STATUS).ok().map(|t| phai_sys::parse_status(&t)),
            dhcp_names: read(NAMES),
            web_names: if std::fs::symlink_metadata(WEB_ON).is_ok() { read(WEB_NAMES) } else { String::new() },
            domain: domain.unwrap_or_else(|| "home.arpa".into()),
            on: std::fs::symlink_metadata(ON).is_ok(),
            host: read("/etc/hostname").trim().to_string(),
        }
    }

    /// An office's Server as an example (a picture of the window on Windows).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn example() -> Seen {
        Seen {
            settings: "host = printer 192.168.50.20\nhost = nas 192.168.50.30\n".into(),
            status: Some(phai_sys::parse_status("state = serving\ndomain = home.arpa\nserver = office-srv 192.168.50.1\nnames = 6\nforward = 1.1.1.1 8.8.8.8\ncached = 120\nanswered = 4210\n")),
            dhcp_names: "phai-desktop 192.168.50.100\naccounts-pc 192.168.50.101\n".into(),
            web_names: "intranet\n".into(),
            domain: "home.arpa".into(),
            on: true,
            host: "office-srv".into(),
        }
    }
}

/// The settings as the role takes them, or what is wrong in Thai.
pub fn parsed(text: &str, domain: &str) -> Result<Settings, String> {
    Settings::parse(text, domain).map_err(|p| format!("ไฟล์ตั้งค่า {SETTINGS} บรรทัด {} ไม่ถูก: {}", p[0].line, p[0].message))
}

/// The settings with name `name`'s line removed, then, when `addr` is given, `host = NAME ADDR`
/// added at the end; everything else as it was.
pub fn set_host(text: &str, name: &str, addr: Option<Ipv4Addr>) -> String {
    let mut out = String::new();
    for l in text.lines() {
        let body = l.split('#').next().unwrap_or("");
        let same = body.split_once('=').is_some_and(|(k, v)| k.trim() == "host" && v.split_whitespace().next().map(str::to_ascii_lowercase).as_deref() == Some(name));
        if !same {
            out += l;
            out.push('\n');
        }
    }
    if let Some(a) = addr {
        out += &format!("host = {name} {a}\n");
    }
    out
}

/// The settings with `forward = ...` in place of its line, or without one when `addrs` is empty
/// (the role then asks where this server itself asks).
pub fn set_forward(text: &str, addrs: &[Ipv4Addr]) -> String {
    let mut out = String::new();
    let mut done = addrs.is_empty();
    for l in text.lines() {
        let body = l.split('#').next().unwrap_or("");
        if body.split_once('=').is_some_and(|(k, _)| k.trim() == "forward") {
            if !done {
                out += &format!("forward = {}\n", addrs.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(" "));
                done = true;
            }
            continue;
        }
        out += l;
        out.push('\n');
    }
    if !done {
        out += &format!("forward = {}\n", addrs.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(" "));
    }
    out
}

/// A name and address typed: the name made small, both checked. Err: why not, in Thai.
pub fn typed_host(name: &str, addr: &str, server: &str) -> Result<(String, Ipv4Addr), String> {
    let n = name.trim().to_ascii_lowercase();
    if n.is_empty() {
        return Err("ใส่ชื่อเครื่อง".into());
    }
    if !label_ok(&n) {
        return Err("ชื่อเครื่อง: อังกฤษตัวเล็ก ตัวเลข และ - ไม่เกิน 63 ตัว ไม่มีจุด เช่น printer".into());
    }
    if n == server {
        return Err("ชื่อนี้เป็นชื่อของเครื่องนี้เอง".into());
    }
    let Ok(a) = addr.trim().parse::<Ipv4Addr>() else {
        return Err("IP ต้องเป็นตัวเลขสี่ชุด เช่น 192.168.1.20".into());
    };
    if a.is_unspecified() || a.is_broadcast() || a.is_loopback() || a.is_multicast() {
        return Err(format!("{a} ใช้เป็นที่อยู่ของเครื่องไม่ได้"));
    }
    Ok((n, a))
}

/// Where other names are asked, as typed (spaces or commas between): up to four addresses.
pub fn typed_forward(t: &str) -> Result<Vec<Ipv4Addr>, String> {
    let words: Vec<&str> = t.split([' ', ',']).filter(|w| !w.is_empty()).collect();
    if words.len() > 4 {
        return Err("ถามต่อได้ไม่เกิน 4 ที่".into());
    }
    words
        .iter()
        .map(|w| match w.parse::<Ipv4Addr>() {
            Ok(a) if a.is_loopback() || a.is_unspecified() => Err(format!("{a} คือเครื่องนี้เอง ถามต่อที่ตัวเองไม่ได้")),
            Ok(a) => Ok(a),
            Err(_) => Err(format!("{w} ไม่ใช่ IP เช่น 1.1.1.1")),
        })
        .collect()
}

/// The names the role answers, as rows: this server first, then every other name by name, each
/// with where it comes from. A name both added and from DHCP shows once, as added (the role
/// answers the added one: it comes first in its zone); a web site's name that is a machine's is
/// that machine's (the role answers so).
pub fn rows(s: &Settings, server: Option<(&str, &str)>, dhcp_names: &str, web_names: &str) -> Vec<Row> {
    let d = &s.domain;
    let mut v: Vec<Row> = Vec::new();
    if let Some((n, a)) = server {
        v.push(Row::new("self", n).more(format!("{a} · {n}.{d} · เครื่องนี้")).icon("office"));
    }
    let mut others: BTreeMap<String, Row> = BTreeMap::new();
    let me = server.map(|(_, a)| a).unwrap_or("ที่อยู่ของเครื่องนี้");
    for n in web_names.lines().map(str::trim).filter(|n| label_ok(n)) {
        others.insert(n.to_string(), Row::new(format!("web:{n}"), n).more(format!("{me} · {n}.{d} · จากเว็บเซิร์ฟเวอร์ไผ่")).icon("web"));
    }
    for l in dhcp_names.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        if let [n, a] = w.as_slice() {
            others.insert(n.to_string(), Row::new(format!("dhcp:{n}"), *n).more(format!("{a} · {n}.{d} · จากโปรแกรมแจกที่อยู่ไผ่")).icon("network"));
        }
    }
    for (n, a) in &s.hosts {
        others.insert(n.clone(), Row::new(format!("host:{n}"), n.as_str()).more(format!("{a} · {n}.{d} · เพิ่มเอง")).icon("pin"));
    }
    if let Some((n, _)) = server {
        others.remove(n);
    }
    v.extend(others.into_values());
    v
}

/// How the role is, in Thai.
pub fn state_words(on: bool, status: Option<&BTreeMap<String, String>>) -> String {
    let get = |k: &str| status.and_then(|s| s.get(k)).map(String::as_str).unwrap_or("");
    if !on {
        return "ปิดอยู่ กด เปิดใช้ เพื่อให้เครื่องในออฟฟิศหาชื่อกันเจอ".into();
    }
    if status.is_none() {
        return "เปิดแล้ว กำลังเริ่มทำงาน…".into();
    }
    match get("state") {
        "serving" if get("forward").is_empty() => format!("ตอบชื่อใน {} · ไม่มีที่ถามต่อ ตอบได้เฉพาะชื่อในออฟฟิศ", get("domain")),
        "serving" => format!("ตอบชื่อใน {} · ชื่ออื่นถามต่อที่ {} · ตอบไปแล้ว {} ครั้ง", get("domain"), get("forward").replace(' ', ", "), get("answered")),
        "settings" => format!("ตั้งค่าไม่ถูก: {}", get("reason")),
        s => format!("{s}: {}", get("reason")),
    }
}

#[cfg(unix)]
fn stamps() -> [Option<SystemTime>; 5] {
    let m = |p: &str| std::fs::symlink_metadata(p).and_then(|m| m.modified()).ok();
    [m(SETTINGS), m(STATUS), m(NAMES), m(ON), m(WEB_NAMES).or(m(WEB_ON))]
}

#[cfg(not(unix))]
fn stamps() -> [Option<SystemTime>; 5] {
    [None; 5]
}

pub struct Dns {
    live: Live,
    pub seen: Seen,
    pub settings: Result<Settings, String>,
    real: bool,
    looked: Instant,
    stamps: [Option<SystemTime>; 5],
    on_link: bool,
    job: Option<std::sync::mpsc::Receiver<String>>,
    confirm: bool,
}

impl Dns {
    pub fn new(seen: Seen, real: bool) -> Dns {
        let mut live = Live::default();
        // its look: the form's sheet (the project's theme and its controls' own) over Phai OS's own (Phai Studio)
        live.css = crate::dns_ui::sheet();
        let settings = parsed(&seen.settings, &seen.domain);
        let on_link = seen.on;
        let mut d = Dns { live, seen, settings, real, looked: Instant::now(), stamps: stamps(), on_link, job: None, confirm: false };
        d.show(true);
        d
    }

    /// This server's name and address: the role's own word for them, else its host name alone.
    fn server(&self) -> Option<(String, String)> {
        let from_status = self.seen.status.as_ref().and_then(|s| s.get("server")).and_then(|v| v.split_once(' ')).map(|(n, a)| (n.to_string(), a.to_string()));
        from_status.or_else(|| (!self.seen.host.is_empty()).then(|| (self.seen.host.clone(), "ที่อยู่ของเครื่องนี้".to_string())))
    }

    fn show(&mut self, boxes: bool) {
        let state = match &self.settings {
            Err(why) => why.clone(),
            Ok(_) => state_words(self.seen.on, self.seen.status.as_ref()),
        };
        self.live.set_text("state", state);
        self.live.set_text("toggle", if self.confirm { "ยืนยันปิด" } else if self.seen.on { "ปิดใช้" } else { "เปิดใช้" });
        let empty = Settings { domain: self.seen.domain.clone(), ..Settings::default() };
        let server = self.server();
        let rows = rows(self.settings.as_ref().unwrap_or(&empty), server.as_ref().map(|(n, a)| (n.as_str(), a.as_str())), &self.seen.dhcp_names, &self.seen.web_names);
        let chosen = self.live.chosen("names").map(|r| r.id.clone());
        let mut list = List::new(rows);
        list.chosen = chosen.and_then(|id| list.rows.iter().position(|r| r.id == id));
        self.live.lists.insert("names".into(), list);
        if boxes {
            if let Ok(s) = &self.settings {
                let f = s.forward.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(" ");
                self.live.edits.insert("forward".into(), phai_surface::edit::Edit::new(f));
            }
        }
        self.buttons();
    }

    /// ลบชื่อนี้ only for a name added here (the others come from this server and from DHCP).
    fn buttons(&mut self) {
        self.live.off.clear();
        if !self.live.chosen("names").is_some_and(|r| r.id.starts_with("host:")) {
            self.live.off.insert("remove".into());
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
        self.settings = parsed(&self.seen.settings, &self.seen.domain);
        self.show(boxes);
    }

    /// The settings written (whole, then renamed into place) and the role told to read them.
    fn write(&mut self, text: &str, done: &str) {
        if let Err(why) = parsed(text, &self.seen.domain) {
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
                phai_sys::hup("phai-dns serve");
                self.read_again(false);
                self.say(if self.seen.on { done.to_string() } else { format!("{done} จะใช้เมื่อเปิดใช้") });
            }
            Err(e) => self.say(format!("บันทึกไม่ได้: {e}")),
        }
    }
}

impl DnsEvents for Dns {
    fn toggle(&mut self, _sender: &Control) {
        if self.job.is_some() {
            self.say("กำลังทำอยู่ รอสักครู่");
            return;
        }
        let on = !self.seen.on;
        if !on && !self.confirm {
            self.confirm = true;
            self.say("กด ยืนยันปิด เพื่อหยุดตอบชื่อ เครื่องในออฟฟิศจะหาชื่อกันไม่เจอ");
            self.show(false);
            return;
        }
        self.confirm = false;
        self.say(if on { "กำลังเปิดใช้…" } else { "กำลังปิดใช้…" });
        let (tx, rx) = std::sync::mpsc::channel();
        self.job = Some(rx);
        let real = self.real;
        std::thread::spawn(move || {
            let _ = tx.send(if real { turn(on) } else { String::new() });
        });
        self.show(false);
    }

    fn remove(&mut self, _sender: &Control) {
        let Some(name) = self.live.chosen("names").and_then(|r| r.id.strip_prefix("host:")).map(str::to_string) else { return };
        let text = set_host(&self.seen.settings, &name, None);
        self.write(&text, &format!("ลบ {name} แล้ว"));
    }

    fn add(&mut self, _sender: &Control) {
        let server = self.server().map(|s| s.0).unwrap_or_default();
        match typed_host(&self.text("name"), &self.text("addr"), &server) {
            Ok((n, a)) => {
                let again = self.settings.as_ref().is_ok_and(|s| s.hosts.iter().any(|h| h.0 == n));
                let text = set_host(&self.seen.settings, &n, Some(a));
                self.write(&text, &if again { format!("เปลี่ยน {n} เป็น {a} แล้ว") } else { format!("เพิ่ม {n} ({a}) แล้ว") });
                for id in ["name", "addr"] {
                    self.live.edits.insert(id.into(), phai_surface::edit::Edit::new(""));
                }
            }
            Err(why) => self.say(why),
        }
    }

    fn save(&mut self, _sender: &Control) {
        match typed_forward(&self.text("forward")) {
            Ok(addrs) => {
                let text = set_forward(&self.seen.settings, &addrs);
                self.write(&text, if addrs.is_empty() { "บันทึกแล้ว ชื่ออื่นถามที่ที่เครื่องนี้ถามอยู่" } else { "บันทึกแล้ว" });
            }
            Err(why) => self.say(why),
        }
    }
}

/// phaid turns the role on or off (as จัดการเซิร์ฟเวอร์ does): its answer in Thai.
#[cfg(unix)]
fn turn(on: bool) -> String {
    let cmd = if on { "service-on" } else { "service-off" };
    match phai_ipc::call_with(cmd, vec![("name".into(), phai_json::Value::from("dns"))], Some(Duration::from_secs(30))) {
        Ok(_) if on => "เปิดใช้แล้ว เครื่องที่ได้ที่อยู่จากโปรแกรมแจกที่อยู่ไผ่ จะถามชื่อที่เครื่องนี้".into(),
        Ok(_) => "ปิดใช้แล้ว".into(),
        Err(e) => format!("ทำไม่สำเร็จ: {e}"),
    }
}

#[cfg(not(unix))]
fn turn(_: bool) -> String {
    String::new()
}

impl Program for Dns {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::dns_ui::OWN_SIZE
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

    fn chose(&mut self, _id: &str, _index: usize) {
        self.buttons();
    }

    /// Enter in the address box adds the name.
    fn key(&mut self, k: phai_ui::drawn::Key) {
        if k == phai_ui::drawn::Key::Enter && self.live.focus.as_deref() == Some("addr") {
            if let Some(c) = FORM.get("add") {
                DnsEvents::add(self, c);
            }
        }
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
            #[cfg(unix)]
            let on = std::fs::symlink_metadata(ON).is_ok();
            #[cfg(not(unix))]
            let on = self.on_link;
            if s != self.stamps || on != self.on_link {
                self.stamps = s;
                self.on_link = on;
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

    #[test]
    fn a_name_is_added_moved_and_removed_and_the_rest_kept() {
        let t = "# mine\ndomain = office.lan\nhost = printer 192.168.50.20\nhost = nas 192.168.50.30\n";
        assert_eq!(set_host(t, "printer", Some(Ipv4Addr::new(192, 168, 50, 21))), "# mine\ndomain = office.lan\nhost = nas 192.168.50.30\nhost = printer 192.168.50.21\n");
        assert_eq!(set_host(t, "nas", None), "# mine\ndomain = office.lan\nhost = printer 192.168.50.20\n");
        assert_eq!(set_host("", "nas", Some(Ipv4Addr::new(10, 0, 0, 5))), "host = nas 10.0.0.5\n");
        // a line made by hand in capitals is the same name
        assert_eq!(set_host("host = NAS 10.0.0.5\n", "nas", None), "");
    }

    #[test]
    fn where_other_names_are_asked() {
        let one = [Ipv4Addr::new(1, 1, 1, 1)];
        assert_eq!(set_forward("domain = x.lan\nforward = 9.9.9.9\n", &one), "domain = x.lan\nforward = 1.1.1.1\n");
        assert_eq!(set_forward("forward = 9.9.9.9\nhost = a 10.0.0.1\n", &[]), "host = a 10.0.0.1\n");
        assert_eq!(set_forward("", &one), "forward = 1.1.1.1\n");
        assert_eq!(typed_forward(" 1.1.1.1, 8.8.8.8 ").unwrap(), [Ipv4Addr::new(1, 1, 1, 1), Ipv4Addr::new(8, 8, 8, 8)]);
        assert!(typed_forward("").unwrap().is_empty());
        assert!(typed_forward("127.0.0.1").is_err());
        assert!(typed_forward("dns.google").is_err());
        assert!(typed_forward("1.1.1.1 1.0.0.1 8.8.8.8 8.8.4.4 9.9.9.9").is_err());
    }

    #[test]
    fn a_name_typed_is_checked() {
        assert_eq!(typed_host(" Printer ", "192.168.50.20", "office-srv").unwrap(), ("printer".to_string(), Ipv4Addr::new(192, 168, 50, 20)));
        assert!(typed_host("เครื่องพิมพ์", "192.168.50.20", "office-srv").is_err());
        assert!(typed_host("printer.home.arpa", "192.168.50.20", "office-srv").is_err());
        assert!(typed_host("-a", "192.168.50.20", "office-srv").is_err());
        assert!(typed_host("office-srv", "192.168.50.20", "office-srv").unwrap_err().contains("เครื่องนี้เอง"));
        assert!(typed_host("printer", "192.168.50", "office-srv").is_err());
        assert!(typed_host("printer", "0.0.0.0", "office-srv").is_err());
        assert!(typed_host("", "1.2.3.4", "office-srv").is_err());
    }

    /// This server first, then the rest by name with where each comes from; only a name added
    /// here can be removed.
    #[test]
    fn the_names_and_where_each_comes_from() {
        let mut d = Dns::new(Seen::example(), false);
        let rows = &d.live.lists["names"].rows;
        let names: Vec<&str> = rows.iter().map(|r| r.words.as_str()).collect();
        assert_eq!(names, ["office-srv", "accounts-pc", "intranet", "nas", "phai-desktop", "printer"]);
        assert!(rows[0].more.starts_with("192.168.50.1 · office-srv.home.arpa"));
        assert!(rows[3].more.ends_with("เพิ่มเอง") && rows[1].more.ends_with("แจกที่อยู่ไผ่"));
        assert_eq!(rows[2].more, "192.168.50.1 · intranet.home.arpa · จากเว็บเซิร์ฟเวอร์ไผ่");
        assert!(d.live.off.contains("remove"));
        d.live.lists.get_mut("names").unwrap().chosen = Some(3);
        d.buttons();
        assert!(!d.live.off.contains("remove"));
        DnsEvents::remove(&mut d, FORM.get("remove").unwrap());
        assert!(!d.seen.settings.contains("nas"));
        assert_eq!(d.live.text["said"], "ลบ nas แล้ว");
    }

    #[test]
    fn adding_a_name_from_the_boxes() {
        let mut d = Dns::new(Seen::example(), false);
        d.live.edits.insert("name".into(), phai_surface::edit::Edit::new("Scanner"));
        d.live.edits.insert("addr".into(), phai_surface::edit::Edit::new("192.168.50.40"));
        d.live.focus = Some("addr".into());
        Program::key(&mut d, phai_ui::drawn::Key::Enter);
        assert!(d.seen.settings.ends_with("host = scanner 192.168.50.40\n"));
        assert!(d.live.lists["names"].rows.iter().any(|r| r.words == "scanner"));
        assert_eq!(d.text("name"), "", "the boxes emptied for the next");
        d.live.edits.insert("name".into(), phai_surface::edit::Edit::new("printer"));
        d.live.edits.insert("addr".into(), phai_surface::edit::Edit::new("192.168.50.21"));
        DnsEvents::add(&mut d, FORM.get("add").unwrap());
        assert_eq!(d.live.text["said"], "เปลี่ยน printer เป็น 192.168.50.21 แล้ว");
        assert_eq!(d.seen.settings.matches("printer").count(), 1);
    }

    #[test]
    fn the_state_in_words() {
        let st = Seen::example().status.unwrap();
        assert_eq!(state_words(true, Some(&st)), "ตอบชื่อใน home.arpa · ชื่ออื่นถามต่อที่ 1.1.1.1, 8.8.8.8 · ตอบไปแล้ว 4210 ครั้ง");
        assert!(state_words(false, Some(&st)).starts_with("ปิดอยู่"));
        let none = phai_sys::parse_status("state = serving\ndomain = home.arpa\nforward = \n");
        assert!(state_words(true, Some(&none)).contains("ไม่มีที่ถามต่อ"));
        // a file made by hand with a mistake: the window says the line
        let d = Dns::new(Seen { settings: "host = printer\n".into(), ..Seen::example() }, false);
        assert!(d.live.text["state"].contains("บรรทัด 1"));
    }
}
