//! Dhcp: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in dhcp_ui.rs, which Phai Studio writes from dhcp.phf.
//!
//! Phai DHCP, the management program of Phai Server's แจกที่อยู่ IP role (`phai-dhcp serve`,
//! blueprint 7.1 decision 50). It reads what the role writes (its status, its leases and their
//! journal) and writes only the role's settings, `/etc/phai/dhcp.conf`, a key at a time, so what a
//! person did not change stays as it was (the name servers given, `others`, comments); then
//! SIGHUP tells the role to read them again. Turning the role on and off is phaid's
//! (`service-on name=dhcp`), as จัดการเซิร์ฟเวอร์ does it: phaid also fixes this server's own
//! address first.
//!
//! What it bears:
//! - The role off, never turned on, or not on this machine: no status file; the window says so
//!   and its settings can still be made ready.
//! - No settings file: the role's own defaults for the interface it would serve.
//! - A settings file made by hand with a mistake: the window says which line, and saves nothing
//!   that would make it worse (every save is read back by the role's own parser first).
//! - Thousands of leases: the files are read again only when they change (looked at every two
//!   seconds), and the rows made once per change, in address order.
//! - An address kept twice, for one machine twice, outside the network or this server's own: the
//!   role's parser refuses it, and the window says why in Thai.
//! - Clicks while phaid is still turning the role on (it can take seconds): one job at a time.

#![cfg_attr(not(unix), allow(dead_code))]

use crate::dhcp_ui::{clicked, DhcpEvents, FORM};
use phai_ui::drawn::Program;
use phai_dhcp::server::{self, Binding, Config, Server};
use phai_surface::{Control, Form, List, Live, Row};
use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant, SystemTime};

pub const SETTINGS: &str = "/etc/phai/dhcp.conf";
const LEASES: &str = phai_dhcp::SERVER_LEASES;
const JOURNAL: &str = phai_dhcp::SERVER_JOURNAL;
const STATUS: &str = phai_dhcp::SERVER_STATUS;
/// The role is on: its runlevel link (the link itself; it points at /etc/init.d).
const ON: &str = "/etc/runlevels/default/phai-dhcp-server";
/// How often the files are looked at.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// An interface that has an IPv4 address: its name, the address, the prefix length.
pub type Iface = (String, Ipv4Addr, u8);

/// What the window knows of the machine, read from its files (or given, in tests and pictures).
#[derive(Debug, Clone, Default)]
pub struct Seen {
    /// The settings file's text ("" when there is none).
    pub settings: String,
    /// The status file's fields; None when the role is not running.
    pub status: Option<BTreeMap<String, String>>,
    /// The leases file and its journal, one after the other.
    pub leases: String,
    pub on: bool,
    pub ifaces: Vec<Iface>,
    /// The interface with the default route and its gateway.
    pub route: Option<(String, Ipv4Addr)>,
}

impl Seen {
    #[cfg(unix)]
    pub fn read() -> Seen {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        let status = std::fs::read_to_string(STATUS).ok().map(|t| phai_sys::parse_status(&t));
        let here = phai_discover::net::here();
        Seen {
            settings: read(SETTINGS),
            status,
            leases: format!("{}\n{}", read(LEASES), read(JOURNAL)),
            on: std::fs::symlink_metadata(ON).is_ok(),
            ifaces: ifaces(&here.v4),
            route: server::default_route(&read("/proc/net/route")),
        }
    }

    /// An office's Server as an example (a picture of the window on Windows).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn example(now: u64) -> Seen {
        let line = |ip: &str, mac: &str, left: u64, name: &str| format!("{ip} {mac} - {} bound {name}\n", now + left);
        Seen {
            settings: "interface = eth1\nreserve = 52:54:00:12:34:20 192.168.50.20 printer\n".into(),
            status: Some(phai_sys::parse_status("state = serving\ninterface = eth1\nserver = 192.168.50.1/24\npool = 192.168.50.100 192.168.50.199 100\nleases = 3\n")),
            leases: [line("192.168.50.100", "52:54:00:50:00:02", 3 * 3600 + 600, "phai-desktop"), line("192.168.50.101", "3c:52:82:aa:10:01", 7 * 3600, "accounts-pc"), line("192.168.50.102", "f0:9f:c2:10:20:30", 1500, "-")].concat(),
            on: true,
            ifaces: vec![("eth0".into(), Ipv4Addr::new(10, 0, 2, 15), 24), ("eth1".into(), Ipv4Addr::new(192, 168, 50, 1), 24)],
            route: Some(("eth0".into(), Ipv4Addr::new(10, 0, 2, 2))),
        }
    }
}

/// The interfaces with an IPv4 address, loopback left out, each once (its first address).
pub fn ifaces(v4: &[(Ipv4Addr, Ipv4Addr, u8, String)]) -> Vec<Iface> {
    let mut v: Vec<Iface> = Vec::new();
    for (a, _, p, link) in v4 {
        if !a.is_loopback() && !link.is_empty() && !v.iter().any(|i| &i.0 == link) {
            v.push((link.clone(), *a, *p));
        }
    }
    v
}

/// The settings as the role would take them: the file over the defaults of the interface it
/// names (or the one with the default route). Err: why not, in Thai.
pub fn effective(settings: &str, ifaces: &[Iface], route: Option<&(String, Ipv4Addr)>) -> Result<Config, String> {
    let name = server::interface_of(settings).or_else(|| route.map(|r| r.0.clone()));
    let Some(name) = name else {
        return Err("ยังไม่มีเครือข่าย: ไม่มีการ์ดเครือข่ายที่ต่ออินเทอร์เน็ตหรือเราเตอร์อยู่".into());
    };
    let Some((_, addr, prefix)) = ifaces.iter().find(|i| i.0 == name) else {
        return Err(format!("การ์ดเครือข่าย {name} ยังไม่มีที่อยู่ IP: ตั้งที่อยู่คงที่ให้การ์ดนี้ในเครือข่ายไผ่ (จัดการเซิร์ฟเวอร์ไผ่ > เครือข่าย)"));
    };
    let router = route.filter(|r| r.0 == name).map(|r| r.1);
    Config::parse(settings, Config::defaults(&name, *addr, *prefix, router)).map_err(|p| {
        let first = &p[0];
        if first.line == 0 {
            format!("ตั้งค่าไม่ถูก: {}", first.message)
        } else {
            format!("ไฟล์ตั้งค่า {SETTINGS} บรรทัด {} ไม่ถูก: {}", first.line, first.message)
        }
    })
}

/// The settings with `key = value` in place of the key's line (its first; the others of the same
/// key removed), or added at the end; comments and other keys as they were.
pub fn set_key(text: &str, key: &str, value: &str) -> String {
    let mut out = String::new();
    let mut done = false;
    for l in text.lines() {
        let k = l.split('#').next().unwrap_or("").split_once('=').map(|(k, _)| k.trim());
        if k == Some(key) {
            if !done {
                out += &format!("{key} = {value}\n");
                done = true;
            }
            continue;
        }
        out += l;
        out.push('\n');
    }
    if !done {
        out += &format!("{key} = {value}\n");
    }
    out
}

/// The settings without `key`'s lines (the role's default for it then).
#[cfg_attr(unix, allow(dead_code))]
pub fn drop_key(text: &str, key: &str) -> String {
    text.lines().filter(|l| l.split('#').next().unwrap_or("").split_once('=').map(|(k, _)| k.trim()) != Some(key)).map(|l| format!("{l}\n")).collect()
}

/// The settings with machine `mac`'s kept address removed, and also any kept for `ip`; then, when
/// `ip` is given, kept for it with `name` (a DNS label, may be empty).
pub fn set_reserve(text: &str, mac: &[u8; 6], ip: Option<Ipv4Addr>, name: &str) -> String {
    let mut out = String::new();
    for l in text.lines() {
        let body = l.split('#').next().unwrap_or("");
        if let Some((k, v)) = body.split_once('=') {
            if k.trim() == "reserve" {
                let w: Vec<&str> = v.split_whitespace().collect();
                let same_mac = w.first().and_then(|m| server::parse_mac(m)) == Some(*mac);
                let same_ip = ip.is_some() && w.get(1).and_then(|a| a.parse::<Ipv4Addr>().ok()) == ip;
                if same_mac || same_ip {
                    continue;
                }
            }
        }
        out += l;
        out.push('\n');
    }
    if let Some(ip) = ip {
        let name = server::label(name);
        out += &format!("reserve = {} {ip}{}\n", server::mac_text(mac), if name.is_empty() { String::new() } else { format!(" {name}") });
    }
    out
}

/// What a person typed in the settings, as the settings file says it: Ok(new text), or what is
/// wrong in Thai. The new text is read by the role's own parser before it is given back.
pub fn edited(text: &str, iface: Option<&str>, from: &str, to: &str, hours: &str, ifaces: &[Iface], route: Option<&(String, Ipv4Addr)>) -> Result<String, String> {
    let (Ok(a), Ok(b)) = (from.trim().parse::<Ipv4Addr>(), to.trim().parse::<Ipv4Addr>()) else {
        return Err("ที่อยู่ที่แจกต้องเป็นตัวเลขสี่ชุด เช่น 192.168.1.100".into());
    };
    let h: u32 = match hours.trim().parse() {
        Ok(h) if (1..=720).contains(&h) => h,
        _ => return Err("เวลาที่เครื่องหนึ่งใช้ได้: 1 ถึง 720 ชั่วโมง".into()),
    };
    let mut t = text.to_string();
    if let Some(i) = iface {
        t = set_key(&t, "interface", i);
    }
    t = set_key(&t, "range", &format!("{a} {b}"));
    t = set_key(&t, "lease", &format!("{h}h"));
    if !t.starts_with('#') {
        t = format!("# Phai Server: แจกที่อยู่ IP (DHCP); written by Phai DHCP, read by phai-dhcp serve\n{t}");
    }
    let cfg = effective(&t, ifaces, route)?;
    if u32::from(a) > u32::from(b) {
        return Err(format!("ที่อยู่แรก {a} ต้องมาก่อนที่อยู่สุดท้าย {b}"));
    }
    let _ = cfg;
    Ok(t)
}

/// The rows of the leases list: each machine that has an address now, in address order, and each
/// address kept for a machine that has not asked for it.
pub fn rows(leases: &[&Binding], cfg: Option<&Config>, now: u64) -> Vec<Row> {
    let kept = |mac: &[u8; 6]| cfg.and_then(|c| c.reserved.iter().find(|r| r.mac == *mac));
    let mut v: Vec<(u32, Row)> = leases
        .iter()
        .map(|b| {
            let mac = server::mac_text(&b.mac);
            let left = phai_sys::duration_th(b.until.saturating_sub(now));
            let name = if b.name.is_empty() { mac.clone() } else { b.name.clone() };
            let more = match kept(&b.mac) {
                Some(r) if r.ip == b.ip => format!("{} · {mac} · จองไว้ · เหลือ {left}", b.ip),
                _ => format!("{} · {mac} · เหลือ {left}", b.ip),
            };
            (u32::from(b.ip), Row::new(mac, name).more(more).icon(if kept(&b.mac).is_some() { "pin" } else { "network" }))
        })
        .collect();
    if let Some(c) = cfg {
        for r in &c.reserved {
            if !leases.iter().any(|b| b.mac == r.mac) {
                let mac = server::mac_text(&r.mac);
                let name = if r.name.is_empty() { mac.clone() } else { r.name.clone() };
                v.push((u32::from(r.ip), Row::new(mac.clone(), name).more(format!("{} · {mac} · จองไว้ ยังไม่ได้มาขอ", r.ip)).icon("pin")));
            }
        }
    }
    v.sort_by_key(|(ip, _)| *ip);
    v.into_iter().map(|(_, r)| r).collect()
}

/// How the role is, in Thai, from whether it is on and its status file.
pub fn state_words(on: bool, status: Option<&BTreeMap<String, String>>) -> String {
    let get = |k: &str| status.and_then(|s| s.get(k)).map(String::as_str).unwrap_or("");
    if !on {
        return "ปิดอยู่ กด เปิดใช้ เพื่อแจกที่อยู่ให้เครื่องในออฟฟิศ".into();
    }
    if status.is_none() {
        return "เปิดแล้ว กำลังเริ่มทำงาน…".into();
    }
    match get("state") {
        "serving" => {
            let pool: Vec<&str> = get("pool").split_whitespace().collect();
            match pool.as_slice() {
                [a, b, n] => format!("กำลังแจกทาง {}: {a} ถึง {b} · ใช้ไป {} จาก {n}", get("interface"), get("leases")),
                _ => format!("กำลังแจกทาง {}", get("interface")),
            }
        }
        "refused" => format!("ไม่ได้แจก: มีอีกเครื่องแจกที่อยู่อยู่แล้ว ({}) มักเป็นเราเตอร์ ปิด DHCP ของเครื่องนั้นก่อน", get("others")),
        "dynamic" => "ไม่ได้แจก: ที่อยู่ของเครื่องนี้เองได้มาจาก DHCP ปิดใช้แล้วเปิดใช้อีกครั้ง เพื่อให้เป็นที่อยู่คงที่".into(),
        "waiting" => waiting_words(get("reason")),
        "settings" => format!("ตั้งค่าไม่ถูก: {}", get("reason")),
        s => format!("{s}: {}", get("reason")),
    }
}

/// Why the role waits (phai-dhcp serve's reason), in Thai, with where to set it right.
pub fn waiting_words(reason: &str) -> String {
    let set = "ตั้งที่อยู่คงที่ให้การ์ดนี้ในเครือข่ายไผ่ (จัดการเซิร์ฟเวอร์ไผ่ > เครือข่าย)";
    if let Some(card) = reason.strip_prefix("there is no card ") {
        format!("ไม่มีการ์ด {card} ในเครื่องนี้ เลือกการ์ดอื่นข้างล่าง แล้วกด บันทึก")
    } else if let Some(card) = reason.strip_suffix(" is down") {
        format!("การ์ด {card} ปิดอยู่: {set}")
    } else if let Some(card) = reason.strip_suffix(" has no IPv4 address yet") {
        format!("การ์ด {card} ยังไม่มีที่อยู่ IP: {set}")
    } else {
        format!("รอเครือข่าย: {reason}")
    }
}

/// When each file was last changed: they are read again only when one changed.
#[cfg(unix)]
fn stamps() -> [Option<SystemTime>; 4] {
    let m = |p: &str| std::fs::symlink_metadata(p).and_then(|m| m.modified()).ok();
    [m(SETTINGS), m(STATUS), m(LEASES), m(JOURNAL)]
}

#[cfg(not(unix))]
fn stamps() -> [Option<SystemTime>; 4] {
    [None; 4]
}

fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs()
}

pub struct Dhcp {
    live: Live,
    pub seen: Seen,
    /// The settings as the role takes them now, or why they cannot be.
    pub cfg: Result<Config, String>,
    /// Whether the files are the machine's (false: given, as in a picture).
    real: bool,
    looked: Instant,
    stamps: [Option<SystemTime>; 4],
    on_link: bool,
    /// phaid's answer to turning the role on or off, while it works.
    job: Option<std::sync::mpsc::Receiver<String>>,
    /// ปิดใช้ pressed once: pressed again, it turns the role off.
    confirm: bool,
    /// The interface chosen in the combo when the boxes were last filled.
    shown_iface: Option<usize>,
}

impl Dhcp {
    pub fn new(seen: Seen, real: bool) -> Dhcp {
        let mut live = Live::default();
        // its look: the form's sheet (the project's theme and its controls' own) over Phai OS's own (Phai Studio)
        live.css = crate::dhcp_ui::sheet();
        let cfg = effective(&seen.settings, &seen.ifaces, seen.route.as_ref());
        let mut d = Dhcp { live, seen, cfg, real, looked: Instant::now(), stamps: stamps(), on_link: false, job: None, confirm: false, shown_iface: None };
        d.on_link = d.seen.on;
        d.show(true);
        d
    }

    /// The window from what it knows: the state, the toggle's words, the list; `boxes`: the
    /// settings' boxes filled again too (not while a person may be typing in them).
    fn show(&mut self, boxes: bool) {
        let mut state = state_words(self.seen.on, self.seen.status.as_ref());
        if let Err(why) = &self.cfg {
            if self.seen.status.as_ref().and_then(|s| s.get("state")).map(String::as_str) != Some("settings") {
                state = why.clone();
            }
        }
        self.live.set_text("state", state);
        self.live.set_text("toggle", if self.confirm { "ยืนยันปิด" } else if self.seen.on { "ปิดใช้" } else { "เปิดใช้" });
        let t = now();
        let all = server::parse_leases(&self.seen.leases);
        let s = Server::new(Config::defaults("", Ipv4Addr::UNSPECIFIED, 24, None), all);
        let active = s.active(t);
        let chosen = self.live.chosen("leases").map(|r| r.id.clone());
        let rows = rows(&active, self.cfg.as_ref().ok(), t);
        let mut list = List::new(rows);
        list.chosen = chosen.and_then(|id| list.rows.iter().position(|r| r.id == id));
        self.live.lists.insert("leases".into(), list);
        let names: Vec<String> = self.seen.ifaces.iter().map(|i| format!("{}  {}/{}", i.0, i.1, i.2)).collect();
        self.live.set_items("iface", names);
        if boxes {
            let serving = self.cfg.as_ref().ok().map(|c| c.interface.clone()).or_else(|| server::interface_of(&self.seen.settings)).or_else(|| self.seen.route.as_ref().map(|r| r.0.clone()));
            let i = serving.and_then(|n| self.seen.ifaces.iter().position(|x| x.0 == n));
            self.live.choose("iface", i);
            self.shown_iface = i;
            if let Ok(c) = self.cfg.clone() {
                self.set_box("from", &c.start.to_string());
                self.set_box("to", &c.end.to_string());
                self.set_box("lease", &(c.lease_secs / 3600).max(1).to_string());
            }
        }
        self.buttons();
    }

    /// จอง for a machine with an address not kept for it; เลิกจอง for one kept.
    fn buttons(&mut self) {
        let kept = self.chosen_mac().and_then(|m| self.cfg.as_ref().ok().map(|c| c.reserved.iter().any(|r| r.mac == m)));
        self.live.off.clear();
        if kept != Some(false) {
            self.live.off.insert("reserve".into());
        }
        if kept != Some(true) {
            self.live.off.insert("unreserve".into());
        }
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

    fn chosen_mac(&self) -> Option<[u8; 6]> {
        self.live.chosen("leases").and_then(|r| server::parse_mac(&r.id))
    }

    /// The machine's files read again (when they are the machine's).
    fn read_again(&mut self, boxes: bool) {
        #[cfg(unix)]
        if self.real {
            self.seen = Seen::read();
        }
        self.cfg = effective(&self.seen.settings, &self.seen.ifaces, self.seen.route.as_ref());
        self.show(boxes);
    }

    /// The settings written (whole, then renamed into place) and the role told to read them.
    fn write(&mut self, text: &str, done: &str) {
        if !self.real {
            self.seen.settings = text.to_string();
            self.read_again(false);
            self.say(done);
            return;
        }
        let r = std::fs::create_dir_all("/etc/phai").and_then(|_| std::fs::write(format!("{SETTINGS}.new"), text)).and_then(|_| std::fs::rename(format!("{SETTINGS}.new"), SETTINGS));
        match r {
            Ok(()) => {
                phai_sys::hup("phai-dhcp serve");
                self.read_again(false);
                self.say(if self.seen.on { done.to_string() } else { format!("{done} จะใช้เมื่อเปิดใช้") });
            }
            Err(e) => self.say(format!("บันทึกไม่ได้: {e}")),
        }
    }
}

impl DhcpEvents for Dhcp {
    fn toggle(&mut self, _sender: &Control) {
        if self.job.is_some() {
            self.say("กำลังทำอยู่ รอสักครู่");
            return;
        }
        let on = !self.seen.on;
        if !on && !self.confirm {
            // pressed once: asked again (machines keep their addresses until their time ends)
            self.confirm = true;
            self.say("กด ยืนยันปิด เพื่อหยุดแจกที่อยู่ เครื่องที่ได้ไปแล้วใช้ต่อได้จนหมดเวลา");
            self.show(false);
            return;
        }
        self.confirm = false;
        self.say(if on { "กำลังเปิดใช้…" } else { "กำลังปิดใช้…" });
        let (tx, rx) = std::sync::mpsc::channel();
        self.job = Some(rx);
        let real = self.real;
        std::thread::spawn(move || {
            let words = if real { turn(on) } else { String::new() };
            let _ = tx.send(words);
        });
        self.show(false);
    }

    fn reserve(&mut self, _sender: &Control) {
        let Some(mac) = self.chosen_mac() else { return };
        let all = server::parse_leases(&self.seen.leases);
        let Some(b) = all.iter().rev().find(|b| b.mac == mac) else { return };
        let text = set_reserve(&self.seen.settings, &mac, Some(b.ip), &b.name);
        match effective(&text, &self.seen.ifaces, self.seen.route.as_ref()) {
            Ok(_) => {
                let words = format!("จอง {} ไว้ให้ {} แล้ว", b.ip, if b.name.is_empty() { server::mac_text(&mac) } else { b.name.clone() });
                self.write(&text, &words);
            }
            Err(why) => self.say(why),
        }
    }

    fn unreserve(&mut self, _sender: &Control) {
        let Some(mac) = self.chosen_mac() else { return };
        let text = set_reserve(&self.seen.settings, &mac, None, "");
        self.write(&text, "เลิกจองแล้ว");
    }

    fn save(&mut self, _sender: &Control) {
        let iface = self.live.chosen_index("iface").and_then(|i| self.seen.ifaces.get(i)).map(|i| i.0.clone());
        if iface.is_none() && self.seen.ifaces.is_empty() {
            self.say("ยังไม่มีการ์ดเครือข่ายที่มีที่อยู่ IP");
            return;
        }
        match edited(&self.seen.settings, iface.as_deref(), &self.text("from"), &self.text("to"), &self.text("lease"), &self.seen.ifaces, self.seen.route.as_ref()) {
            Ok(t) => self.write(&t, "บันทึกแล้ว"),
            Err(why) => self.say(why),
        }
    }
}

/// phaid turns the role on or off (the same as จัดการเซิร์ฟเวอร์ does): its answer in Thai.
#[cfg(unix)]
fn turn(on: bool) -> String {
    let cmd = if on { "service-on" } else { "service-off" };
    match phai_ipc::call_with(cmd, vec![("name".into(), phai_json::Value::from("dhcp"))], Some(Duration::from_secs(60))) {
        Ok(v) => {
            let note = v.get("note").and_then(|n| n.as_str()).unwrap_or("").to_string();
            let base = if on { "เปิดใช้แล้ว" } else { "ปิดใช้แล้ว" };
            if note.is_empty() {
                base.into()
            } else {
                format!("{base} ({note})")
            }
        }
        Err(e) => format!("ทำไม่สำเร็จ: {e}"),
    }
}

#[cfg(not(unix))]
fn turn(_: bool) -> String {
    String::new()
}

impl Program for Dhcp {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::dhcp_ui::OWN_SIZE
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

    /// The files looked at every two seconds and read again when one changed; phaid's answer
    /// taken when it comes; another interface chosen fills the boxes with its own defaults.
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
        let chosen = self.live.chosen_index("iface");
        if chosen != self.shown_iface {
            self.shown_iface = chosen;
            if let Some((name, _, _)) = chosen.and_then(|i| self.seen.ifaces.get(i)).cloned() {
                // the range of the network chosen: the file's when it is inside it, else the role's defaults there
                let t = set_key(&self.seen.settings, "interface", &name);
                let (start, end) = match effective(&t, &self.seen.ifaces, self.seen.route.as_ref()) {
                    Ok(c) => (c.start, c.end),
                    Err(_) => {
                        let (_, a, p) = self.seen.ifaces.iter().find(|i| i.0 == name).cloned().unwrap_or((name.clone(), Ipv4Addr::UNSPECIFIED, 24));
                        let c = Config::defaults(&name, a, p, None);
                        (c.start, c.end)
                    }
                };
                self.set_box("from", &start.to_string());
                self.set_box("to", &end.to_string());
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

    /// The role's three reasons for waiting, as phai-dhcp serve writes them, said in Thai with where
    /// to set the card (Phai Network); any other reason as it is.
    #[test]
    fn why_it_waits() {
        assert_eq!(waiting_words("eth1 is down"), "การ์ด eth1 ปิดอยู่: ตั้งที่อยู่คงที่ให้การ์ดนี้ในเครือข่ายไผ่ (จัดการเซิร์ฟเวอร์ไผ่ > เครือข่าย)");
        assert!(waiting_words("eth1 has no IPv4 address yet").starts_with("การ์ด eth1 ยังไม่มีที่อยู่ IP: ตั้งที่อยู่คงที่"));
        assert!(waiting_words("there is no card eth9").starts_with("ไม่มีการ์ด eth9 ในเครื่องนี้"));
        assert_eq!(waiting_words("no network yet: no interface named and no default route"), "รอเครือข่าย: no network yet: no interface named and no default route");
    }

    fn eth() -> Vec<Iface> {
        vec![("eth0".into(), Ipv4Addr::new(10, 0, 2, 15), 24), ("eth1".into(), Ipv4Addr::new(192, 168, 50, 1), 24)]
    }

    fn route() -> Option<(String, Ipv4Addr)> {
        Some(("eth0".into(), Ipv4Addr::new(10, 0, 2, 2)))
    }

    #[test]
    fn a_key_is_set_in_place_and_the_rest_kept() {
        let t = "# mine\ninterface = eth0\nrange = 1.1.1.1 1.1.1.2\ndns = 9.9.9.9\nrange = 2.2.2.2 2.2.2.3 # again\n";
        let n = set_key(t, "range", "10.0.2.100 10.0.2.199");
        assert_eq!(n, "# mine\ninterface = eth0\nrange = 10.0.2.100 10.0.2.199\ndns = 9.9.9.9\n");
        assert_eq!(set_key("", "lease", "8h"), "lease = 8h\n");
        // a comment that names the key is not the key
        assert_eq!(set_key("# range = old\n", "range", "a b"), "# range = old\nrange = a b\n");
    }

    #[test]
    fn an_address_kept_for_one_machine_once() {
        let mac = [0x52, 0x54, 0, 0x12, 0x34, 0x20];
        let t = "reserve = 52:54:00:12:34:20 192.168.50.20 printer\nreserve = aa:bb:cc:dd:ee:ff 192.168.50.30\n";
        // kept again with another address: the old line goes
        let n = set_reserve(t, &mac, Some(Ipv4Addr::new(192, 168, 50, 21)), "Printer 2");
        assert_eq!(n, "reserve = aa:bb:cc:dd:ee:ff 192.168.50.30\nreserve = 52:54:00:12:34:20 192.168.50.21 printer-2\n");
        // an address another machine had kept moves to this one
        let n = set_reserve(t, &mac, Some(Ipv4Addr::new(192, 168, 50, 30)), "");
        assert_eq!(n, "reserve = 52:54:00:12:34:20 192.168.50.30\n");
        assert_eq!(set_reserve(t, &mac, None, ""), "reserve = aa:bb:cc:dd:ee:ff 192.168.50.30\n");
    }

    #[test]
    fn the_settings_as_the_role_takes_them() {
        let c = effective("", &eth(), route().as_ref()).unwrap();
        assert_eq!((c.interface.as_str(), c.start, c.end), ("eth0", Ipv4Addr::new(10, 0, 2, 100), Ipv4Addr::new(10, 0, 2, 199)));
        assert_eq!(c.router, Some(Ipv4Addr::new(10, 0, 2, 2)));
        let c = effective("interface = eth1\n", &eth(), route().as_ref()).unwrap();
        assert_eq!((c.start, c.router), (Ipv4Addr::new(192, 168, 50, 100), None));
        assert!(effective("interface = eth9\n", &eth(), route().as_ref()).unwrap_err().contains("eth9"));
        assert!(effective("", &eth(), None).is_err(), "no interface named and no route");
        assert!(effective("lease = forever\n", &eth(), route().as_ref()).unwrap_err().contains("บรรทัด 1"));
    }

    #[test]
    fn what_is_typed_is_checked_before_it_is_written() {
        let t = "# kept\ndns = 10.0.2.15\n";
        let n = edited(t, Some("eth1"), "192.168.50.50", " 192.168.50.60 ", "12", &eth(), route().as_ref()).unwrap();
        assert_eq!(n, "# kept\ndns = 10.0.2.15\ninterface = eth1\nrange = 192.168.50.50 192.168.50.60\nlease = 12h\n");
        assert!(edited("", None, "192.168.50.50", "192.168.50.60", "8", &eth(), route().as_ref()).unwrap_err().contains("ไม่ถูก"), "eth0's network");
        assert!(edited("", Some("eth1"), "192.168.50.60", "192.168.50.50", "8", &eth(), route().as_ref()).is_err(), "backwards");
        assert!(edited("", Some("eth1"), "192.168.50", "192.168.50.60", "8", &eth(), route().as_ref()).is_err());
        assert!(edited("", Some("eth1"), "192.168.50.50", "192.168.50.60", "0", &eth(), route().as_ref()).is_err());
        assert!(edited("", Some("eth1"), "192.168.50.50", "192.168.50.60", "ไผ่", &eth(), route().as_ref()).is_err());
        // a file of the role's own written new gets its line at the top
        assert!(edited("", Some("eth1"), "192.168.50.50", "192.168.50.60", "8", &eth(), route().as_ref()).unwrap().starts_with("# Phai Server"));
    }

    #[test]
    fn the_state_in_words() {
        let st = phai_sys::parse_status("state = serving\ninterface = eth1\npool = 192.168.50.100 192.168.50.199 100\nleases = 3\n");
        assert_eq!(state_words(true, Some(&st)), "กำลังแจกทาง eth1: 192.168.50.100 ถึง 192.168.50.199 · ใช้ไป 3 จาก 100");
        let st = phai_sys::parse_status("state = refused\nothers = 10.0.2.2\n");
        assert!(state_words(true, Some(&st)).contains("10.0.2.2"));
        assert!(state_words(false, Some(&st)).starts_with("ปิดอยู่"), "off says off whatever an old file says");
        assert!(state_words(true, None).contains("กำลังเริ่ม"));
    }

    /// The machines in address order, the kept ones marked, a kept one that has not asked too;
    /// a thousand leases make a thousand rows.
    #[test]
    fn the_machines_with_an_address() {
        let seen = Seen::example(now());
        let d = Dhcp::new(seen, false);
        let rows = &d.live.lists["leases"].rows;
        let order: Vec<&str> = rows.iter().map(|r| r.more.split(' ').next().unwrap()).collect();
        assert_eq!(order, ["192.168.50.20", "192.168.50.100", "192.168.50.101", "192.168.50.102"]);
        assert_eq!((rows[0].words.as_str(), rows[0].icon.as_str()), ("printer", "pin"));
        assert!(rows[0].more.contains("ยังไม่ได้มาขอ"));
        assert_eq!(rows[3].words, "f0:9f:c2:10:20:30", "no name: its hardware address");
        let many: Vec<Binding> = (0..1000u32).map(|i| Binding { client: vec![], mac: [2, 0, 0, 0, (i >> 8) as u8, i as u8], ip: Ipv4Addr::from(0x0a00_0000 + 1000 - i), name: String::new(), until: 2_000_000, state: server::State::Bound }).collect();
        let refs: Vec<&Binding> = many.iter().collect();
        let r = rows_of(&refs);
        assert_eq!(r.len(), 1000);
        assert!(r[0].more.starts_with("10.0.0.1 "));
    }

    fn rows_of(b: &[&Binding]) -> Vec<Row> {
        rows(b, None, 1_000_000)
    }

    /// จอง writes the machine's address into the settings, เลิกจอง takes it out; each button only
    /// where it means something; turning off asks twice.
    #[test]
    fn keep_and_stop_keeping_an_address() {
        let mut d = Dhcp::new(Seen::example(now()), false);
        let i = d.live.lists["leases"].rows.iter().position(|r| r.words == "accounts-pc").unwrap();
        d.live.lists.get_mut("leases").unwrap().chosen = Some(i);
        d.buttons();
        assert!(d.live.off.contains("unreserve") && !d.live.off.contains("reserve"));
        DhcpEvents::reserve(&mut d, FORM.get("reserve").unwrap());
        assert!(d.seen.settings.contains("reserve = 3c:52:82:aa:10:01 192.168.50.101 accounts-pc"), "{}", d.seen.settings);
        assert!(d.live.off.contains("reserve") && !d.live.off.contains("unreserve"));
        DhcpEvents::unreserve(&mut d, FORM.get("unreserve").unwrap());
        assert!(!d.seen.settings.contains("3c:52:82"));
        DhcpEvents::toggle(&mut d, FORM.get("toggle").unwrap());
        assert_eq!(d.live.text["toggle"], "ยืนยันปิด");
    }

    /// The boxes show the settings as the role takes them; another card chosen shows its network.
    #[test]
    fn the_boxes_follow_the_card_chosen() {
        let mut d = Dhcp::new(Seen::example(now()), false);
        assert_eq!(d.text("from"), "192.168.50.100");
        assert_eq!(d.live.chosen_index("iface"), Some(1));
        d.live.choose("iface", Some(0));
        d.tick();
        assert_eq!((d.text("from").as_str(), d.text("to").as_str()), ("10.0.2.100", "10.0.2.199"));
        // the printer's address is kept on eth1's network: eth0 is refused until it is let go
        DhcpEvents::save(&mut d, FORM.get("save").unwrap());
        assert!(d.live.text["said"].contains("192.168.50.20"), "{}", d.live.text["said"]);
        assert!(!d.seen.settings.contains("eth0"));
        d.seen.settings = drop_key(&d.seen.settings, "reserve");
        DhcpEvents::save(&mut d, FORM.get("save").unwrap());
        assert!(d.seen.settings.contains("interface = eth0\nrange = 10.0.2.100 10.0.2.199"), "{}", d.seen.settings);
    }
}
