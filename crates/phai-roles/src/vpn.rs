//! Vpn: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in vpn_ui.rs, which Phai Studio writes from vpn.phf.
//!
//! Phai VPN (ทางเข้าออฟฟิศ), the management program of Phai Server's VPN role (`phai-vpn serve`,
//! docs/vpn.md วพ4; blueprint 7.1 decision 50, role 8). It says how the role is, sets where devices
//! dial, whether they reach the office's other machines and whether people sign in with a 6-digit code
//! too, lists the devices with who is connected and signed in, adds a device (its file shown once and
//! kept in the person's home folder) and takes one away. It writes only `/etc/phai/vpn.conf`, through
//! phai-vpn's own reader and writer (phai-vpn reads it again within 2 s). Turning the role on and off
//! is phaid's (`service-on name=vpn`), which also makes the user, the first vpn.conf and the firewall.
//!
//! What it bears:
//! - The role off or never turned on (no vpn.conf yet): the window says so; turning it on writes one.
//! - A vpn.conf with a mistake made by hand: the window says which line and writes nothing.
//! - Wrong things typed (Thai in a name, a port of 70000, a user who is not a person here, a device
//!   name taken): refused with why in Thai, nothing written.
//! - The 6-digit code turned on while people have no secret yet: each person with a device gets one
//!   made, shown once to put in their phone's code app, before anyone is locked out unknowingly.
//! - Reaching the office's machines turned on or off while running: phaid turns the role off and on,
//!   so the firewall's forwarding and phai-vpn's routes follow (they are set before it drops root).
//! - Hundreds of devices: the list is made from the file and the peers' file, each read once per change.

#![cfg_attr(not(unix), allow(dead_code))]

use crate::vpn_ui::{clicked, VpnEvents, FORM};
use phai_surface::{Control, Form, List, Live, Row};
use phai_ui::drawn::Program;
use phai_vpn::conf::{format_ipv4, AuthMode, Reach, VpnConfig};
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime};

pub const CONF: &str = "/etc/phai/vpn.conf";
const STATUS: &str = "/run/phai-vpn/status";
const PEERS: &str = "/run/phai-vpn/peers.json";
/// The role is on: its runlevel link (the link itself; it points at /etc/init.d).
const ON: &str = "/etc/runlevels/default/phai-vpn";
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// A device as phai-vpn sees it now (/run/phai-vpn/peers.json).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Peer {
    pub device: String,
    pub connected: bool,
    pub unlocked: bool,
    pub endpoint: String,
}

/// The peers' file, read; anything it cannot read is left out.
pub fn peers(json: &str) -> Vec<Peer> {
    let Ok(v) = phai_json::parse(json) else { return Vec::new() };
    v.as_array()
        .unwrap_or(&[])
        .iter()
        .map(|p| Peer {
            device: p.get("device").and_then(|x| x.as_str()).unwrap_or("").to_string(),
            connected: p.get("connected").and_then(|x| x.as_bool()).unwrap_or(false),
            unlocked: p.get("auth").and_then(|x| x.as_str()) == Some("unlocked"),
            endpoint: p.get("endpoint").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        })
        .collect()
}

/// A person of this machine: (login, uid, gid, home), from /etc/passwd (uid 1000 to 59999).
#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    pub login: String,
    pub uid: u32,
    pub gid: u32,
    pub home: String,
}

pub fn people(passwd: &str) -> Vec<Person> {
    passwd
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            let (uid, gid) = (f.get(2)?.parse::<u32>().ok()?, f.get(3)?.parse::<u32>().ok()?);
            (1000..60000).contains(&uid).then(|| Person { login: f[0].to_string(), uid, gid, home: f.get(5).unwrap_or(&"").to_string() })
        })
        .collect()
}

/// What the window knows of the machine, from its files (or given, in tests and pictures).
#[derive(Debug, Clone, Default)]
pub struct Seen {
    pub conf: String,
    /// The status file's fields; None when phai-vpn is not running.
    pub status: Option<BTreeMap<String, String>>,
    pub peers: Vec<Peer>,
    pub on: bool,
    pub people: Vec<Person>,
}

impl Seen {
    #[cfg(unix)]
    pub fn read() -> Seen {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        Seen {
            conf: read(CONF),
            status: std::fs::read_to_string(STATUS).ok().map(|t| phai_sys::parse_status(&t)),
            peers: peers(&read(PEERS)),
            on: std::fs::symlink_metadata(ON).is_ok(),
            people: people(&read("/etc/passwd")),
        }
    }

    /// An office's Server as an example (a picture of the window on Windows).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn example() -> Seen {
        // keys of the example only (32 bytes of 1, 2, 3): a real one is never shown here
        let dev = |name: &str, user: &str, ip: &str, key: &str| format!("\n[device {name}]\nuser = {user}\npublic-key = {key}\nip = {ip}\n");
        Seen {
            conf: format!(
                "port = 51820\nendpoint = office.example.co.th:51820\nsubnet = 10.99.0.1/24\nreach = office-lan\nallow-groups = vpn admins\nauth = password\n{}{}{}",
                dev("somchai-laptop", "somchai", "10.99.0.10", &format!("{}AQE=", "AQEB".repeat(10))),
                dev("suda-phone", "suda", "10.99.0.11", &format!("{}AgI=", "AgIC".repeat(10))),
                dev("boss-home", "boss", "10.99.0.12", &format!("{}AwM=", "AwMD".repeat(10)))
            ),
            status: Some(phai_sys::parse_status("state = serving\nport = 51820\nsubnet = 10.99.0.1/24\nreach = office-lan\nauth = password\ndevices = 3\nconnected = 2\nunlocked = 1\n")),
            peers: vec![
                Peer { device: "somchai-laptop".into(), connected: true, unlocked: true, endpoint: "203.0.113.7:40835".into() },
                Peer { device: "suda-phone".into(), connected: true, unlocked: false, endpoint: "198.51.100.20:51001".into() },
            ],
            on: true,
            people: ["somchai", "suda", "boss"].iter().enumerate().map(|(i, l)| Person { login: (*l).into(), uid: 20001 + i as u32, gid: 20000, home: format!("/home/{l}") }).collect(),
        }
    }
}

/// vpn.conf as the role takes it, or what is wrong in Thai.
pub fn parsed(text: &str) -> Result<VpnConfig, String> {
    VpnConfig::parse(text).map_err(|e| format!("ไฟล์ตั้งค่า {CONF} บรรทัด {} ไม่ถูก: {}", e.line, e.reason))
}

/// How the role is, in Thai.
pub fn state_words(on: bool, status: Option<&BTreeMap<String, String>>) -> String {
    let get = |k: &str| status.and_then(|s| s.get(k)).map(String::as_str).unwrap_or("");
    if !on {
        return "ปิดอยู่ กด เปิดใช้ ให้คนในออฟฟิศเข้ามาจากที่บ้านผ่านท่อที่เข้ารหัส".into();
    }
    if status.is_none() {
        return "เปิดแล้ว กำลังเริ่มทำงาน…".into();
    }
    match get("state") {
        "serving" => {
            let mut w = format!("ทำงานอยู่ · พอร์ต UDP {} · อุปกรณ์ {} · ต่ออยู่ {} · ลงชื่อแล้ว {}", get("port"), get("devices"), get("connected"), get("unlocked"));
            if !get("reason").is_empty() {
                w += &format!(" · {}", get("reason"));
            }
            w
        }
        "settings" => format!("ตั้งค่าไม่ถูก: {}", get("reason")),
        s => format!("{s}: {}", get("reason")),
    }
}

/// The devices, a row each: its name and whose, then its address and whether it is in now.
pub fn rows(cfg: &VpnConfig, peers: &[Peer]) -> Vec<Row> {
    cfg.devices
        .iter()
        .map(|d| {
            let p = peers.iter().find(|p| p.device == d.name);
            let now = match p {
                Some(p) if p.connected && (p.unlocked || cfg.effective_auth(d) == AuthMode::KeyOnly) => format!("ต่ออยู่ ลงชื่อแล้ว · จาก {}", p.endpoint),
                Some(p) if p.connected => format!("ต่ออยู่ ยังไม่ได้ลงชื่อ · จาก {}", p.endpoint),
                _ => "ไม่ได้ต่ออยู่".to_string(),
            };
            Row::new(format!("d:{}", d.name), format!("{} · ของ {}", d.name, d.user)).more(format!("{} · {now}", format_ipv4(d.ip))).icon("user")
        })
        .collect()
}

fn host_ok(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && h.split('.').all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'))
}

/// Where devices dial, as typed: `NAME` or `NAME:PORT` (the role's port when none), or None when
/// empty; why not in Thai.
pub fn typed_endpoint(s: &str, port: u16) -> Result<Option<String>, String> {
    let s = s.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Ok(None);
    }
    let (host, p) = match s.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().ok().filter(|p| *p > 0).ok_or("พอร์ตเป็นตัวเลข 1 ถึง 65535 เช่น office.example.co.th:51820")?),
        None => (s.clone(), port),
    };
    let host = host.trim_end_matches('.').to_string();
    if !host.is_ascii() {
        return Err(format!("{host}: ชื่อภาษาไทยใส่แบบที่ขึ้นต้นด้วย xn-- (ตามที่จดโดเมนไว้)"));
    }
    if !host_ok(&host) {
        return Err(format!("{host} ไม่ใช่ชื่อหรือ IP เช่น office.example.co.th หรือ 203.0.113.7"));
    }
    Ok(Some(format!("{host}:{p}")))
}

/// A new device's name: as typed (checked as vpn.conf takes it), or the person's name and the first
/// free number; why not in Thai.
pub fn device_name(typed: &str, user: &str, cfg: &VpnConfig) -> Result<String, String> {
    let taken = |n: &str| cfg.devices.iter().any(|d| d.name == n);
    let typed = typed.trim().to_ascii_lowercase();
    let name = if typed.is_empty() {
        let base: String = user.chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-' || *c == '_').take(40).collect();
        let base = if base.is_empty() { "device".to_string() } else { base };
        (1..10_000).map(|n| format!("{base}-{n}")).find(|n| !taken(n)).ok_or("ชื่ออุปกรณ์เต็มแล้ว")?
    } else {
        typed
    };
    let ok = name.len() <= 48 && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') && name.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_');
    if !ok {
        return Err(format!("{name}: ชื่ออุปกรณ์ใช้ a-z 0-9 และ - เท่านั้น เช่น somchai-laptop"));
    }
    if taken(&name) {
        return Err(format!("มีอุปกรณ์ชื่อ {name} แล้ว"));
    }
    Ok(name)
}

/// A device's file as a QR code (phai-qr, level L: the largest modules) with four light modules
/// round it: its side in pixels and its pixels (R G B A), one pixel a module; the screen draws it
/// at its own size by the nearest pixel, so the edges stay sharp. None when it does not fit.
pub fn qr_picture(text: &str) -> Option<(usize, Vec<u8>)> {
    let code = phai_qr::encode(text.as_bytes(), phai_qr::Level::L).ok()?;
    let quiet = 4;
    let side = code.size + 2 * quiet;
    let mut rgba = vec![255u8; side * side * 4];
    for y in 0..code.size {
        for x in 0..code.size {
            if code.get(x, y) {
                let i = ((y + quiet) * side + x + quiet) * 4;
                rgba[i..i + 3].fill(0);
            }
        }
    }
    Some((side, rgba))
}

/// The secret in an otpauth URI (`...?secret=BASE32&...`), for typing into a code app.
pub fn otp_secret(uri: &str) -> Option<String> {
    uri.split(['?', '&']).find_map(|p| p.strip_prefix("secret=")).map(str::to_string)
}

#[cfg(unix)]
fn stamps() -> [Option<SystemTime>; 4] {
    let m = |p: &str| std::fs::symlink_metadata(p).and_then(|m| m.modified()).ok();
    [m(CONF), m(STATUS), m(PEERS), m(ON)]
}

#[cfg(not(unix))]
fn stamps() -> [Option<SystemTime>; 4] {
    [None; 4]
}

pub struct Vpn {
    live: Live,
    pub seen: Seen,
    pub cfg: Result<VpnConfig, String>,
    real: bool,
    looked: Instant,
    stamps: [Option<SystemTime>; 4],
    job: Option<std::sync::mpsc::Receiver<String>>,
    confirm: bool,
    confirm_remove: Option<String>,
}

impl Vpn {
    pub fn new(seen: Seen, real: bool) -> Vpn {
        let mut live = Live::default();
        // in the language the desktop shows (vpn.en.phs) and its look: the form's sheet over Phai OS's own (Phai Studio)
        crate::vpn_ui::set_language(&mut live, &phai_surface::words::language());
        live.css = crate::vpn_ui::sheet();
        let cfg = parsed(&seen.conf);
        let mut v = Vpn { live, seen, cfg, real, looked: Instant::now(), stamps: stamps(), job: None, confirm: false, confirm_remove: None };
        v.show(true);
        v
    }

    fn show(&mut self, boxes: bool) {
        let state = if self.seen.conf.is_empty() && !self.seen.on {
            state_words(false, None)
        } else {
            match &self.cfg {
                Err(why) => why.clone(),
                Ok(_) => state_words(self.seen.on, self.seen.status.as_ref()),
            }
        };
        self.live.set_text("state", state);
        self.live.set_text("toggle", if self.confirm { "ยืนยันปิด" } else if self.seen.on { "ปิดใช้" } else { "เปิดใช้" });
        self.live.set_text("remove", if self.confirm_remove.is_some() { "ยืนยันลบ" } else { "ลบอุปกรณ์" });
        let chosen = self.live.chosen("devices").map(|r| r.id.clone());
        let mut list = List::new(self.cfg.as_ref().map(|c| rows(c, &self.seen.peers)).unwrap_or_default());
        list.chosen = chosen.and_then(|id| list.rows.iter().position(|r| r.id == id));
        self.live.lists.insert("devices".into(), list);
        if boxes {
            if let Ok(c) = &self.cfg {
                self.live.edits.insert("endpoint".into(), phai_surface::edit::Edit::new(c.endpoint.clone()));
                for (id, on) in [("office_lan", c.reach == Reach::OfficeLan), ("totp", c.auth == AuthMode::PasswordTotp)] {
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

    /// The file box: words shown once, read from their start.
    fn show_file(&mut self, text: String) {
        let mut e = phai_surface::edit::Edit::new(text);
        e.caret = 0;
        e.top = 0;
        self.live.edits.insert("file".into(), e);
    }

    fn read_again(&mut self, boxes: bool) {
        #[cfg(unix)]
        if self.real {
            self.seen = Seen::read();
        }
        self.cfg = parsed(&self.seen.conf);
        self.show(boxes);
    }

    /// vpn.conf written through phai-vpn's writer (root:phai-vpn 0640, whole, then renamed).
    fn write(&mut self, cfg: &VpnConfig) -> Result<(), String> {
        let text = cfg.to_text();
        parsed(&text)?;
        if self.real {
            #[cfg(unix)]
            phai_vpn::write_secret(CONF, text.as_bytes(), 0o640, phai_vpn::vpn_group()).map_err(|e| format!("บันทึกไม่ได้: {e}"))?;
        } else {
            self.seen.conf = text;
        }
        Ok(())
    }

    /// phaid turns the role off and on again in the background (the firewall and routes follow).
    fn restart(&mut self) {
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
            let _ = tx.send(if w.starts_with("ทำไม่สำเร็จ") { w } else { "บันทึกแล้ว เริ่มทางเข้าใหม่แล้ว".into() });
        });
    }

    /// The person's code-app secret (made when missing): `phai-vpn totp --user LOGIN`.
    fn totp_secret(&self, login: &str) -> Result<String, String> {
        if !self.real {
            return Ok("JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP".into());
        }
        let o = std::process::Command::new("phai-vpn").args(["totp", "--user", login]).output().map_err(|e| format!("phai-vpn: {e}"))?;
        if !o.status.success() {
            return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
        }
        otp_secret(String::from_utf8_lossy(&o.stdout).trim()).ok_or_else(|| "phai-vpn totp said no secret".to_string())
    }
}

impl VpnEvents for Vpn {
    fn toggle(&mut self, _sender: &Control) {
        if self.job.is_some() {
            return self.say("กำลังทำอยู่ รอสักครู่");
        }
        let on = !self.seen.on;
        if !on && !self.confirm {
            self.confirm = true;
            self.say("กด ยืนยันปิด เพื่อปิดทางเข้า คนที่ต่ออยู่จะหลุด อุปกรณ์และค่าที่ตั้งยังเก็บไว้");
            return self.show(false);
        }
        self.confirm = false;
        self.say(if on { "กำลังเปิดใช้: ทำผู้ใช้ ค่าที่ตั้ง และไฟร์วอลล์…" } else { "กำลังปิดใช้…" });
        let (tx, rx) = std::sync::mpsc::channel();
        self.job = Some(rx);
        let real = self.real;
        std::thread::spawn(move || {
            let _ = tx.send(if real { turn(on) } else { String::new() });
        });
        self.show(false);
    }

    fn save(&mut self, _sender: &Control) {
        if self.job.is_some() {
            return self.say("กำลังทำอยู่ รอสักครู่");
        }
        let Ok(old) = self.cfg.clone() else { return self.say(self.cfg.clone().err().unwrap_or_default()) };
        let endpoint = match typed_endpoint(&self.text("endpoint"), old.port) {
            Ok(e) => e,
            Err(why) => return self.say(why),
        };
        let mut cfg = old.clone();
        cfg.endpoint = endpoint.unwrap_or_default();
        cfg.reach = if self.live.checked.contains("office_lan") { Reach::OfficeLan } else { Reach::ServerOnly };
        // key-only (branches) is left as it is: the box speaks of people's sign-in only
        if cfg.auth != AuthMode::KeyOnly {
            cfg.auth = if self.live.checked.contains("totp") { AuthMode::PasswordTotp } else { AuthMode::Password };
        }
        if cfg.to_text() == old.to_text() {
            return self.say("ไม่มีอะไรเปลี่ยน");
        }
        // the code turned on: every person with a device gets a secret now, shown once
        let mut secrets = Vec::new();
        if cfg.auth == AuthMode::PasswordTotp && old.auth != AuthMode::PasswordTotp {
            let mut users: Vec<&str> = cfg.devices.iter().filter(|d| cfg.effective_auth(d) == AuthMode::PasswordTotp).map(|d| d.user.as_str()).collect();
            users.sort();
            users.dedup();
            for u in users {
                match self.totp_secret(u) {
                    Ok(s) => secrets.push(format!("{u}: {s}")),
                    Err(e) => return self.say(format!("ทำรหัสลับของ {u} ไม่ได้: {e}")),
                }
            }
        }
        if let Err(why) = self.write(&cfg) {
            return self.say(why);
        }
        if !secrets.is_empty() {
            self.live.set_text("l_file", "รหัสลับของแอปรหัส 6 หลัก: ให้แต่ละคนใส่ในแอปบนมือถือ");
            self.live.clear_image("qr");
            self.show_file(secrets.join("\n"));
        }
        if cfg.reach != old.reach && self.seen.on {
            self.say("กำลังเริ่มทางเข้าใหม่ ให้การเข้าถึงเป็นไปตามที่ตั้ง…");
            self.restart();
        } else {
            self.say(if self.seen.on { "บันทึกแล้ว" } else { "บันทึกแล้ว จะใช้เมื่อเปิดใช้" });
        }
        self.read_again(false);
    }

    fn add(&mut self, _sender: &Control) {
        let Ok(cfg) = self.cfg.clone() else { return self.say(self.cfg.clone().err().unwrap_or_default()) };
        if cfg.endpoint.is_empty() {
            return self.say("ใส่ที่อยู่ให้อุปกรณ์ต่อเข้ามา แล้วกด บันทึก ก่อน");
        }
        let login = self.text("user").trim().to_string();
        let Some(person) = self.seen.people.iter().find(|p| p.login == login).cloned() else {
            return self.say(if login.is_empty() { "ใส่ชื่อผู้ใช้ของคนที่จะใช้อุปกรณ์นี้".to_string() } else { format!("ไม่มีผู้ใช้ชื่อ {login} ในเครื่องนี้") });
        };
        let name = match device_name(&self.text("device"), &login, &cfg) {
            Ok(n) => n,
            Err(why) => return self.say(why),
        };
        let file = if self.real {
            let o = match std::process::Command::new("phai-vpn").args(["add-device", "--user", &login, "--name", &name]).output() {
                Ok(o) => o,
                Err(e) => return self.say(format!("phai-vpn: {e}")),
            };
            if !o.status.success() {
                return self.say(format!("เพิ่มไม่ได้: {}", String::from_utf8_lossy(&o.stderr).trim()));
            }
            String::from_utf8_lossy(&o.stdout).to_string()
        } else {
            format!("[Interface]\nPrivateKey = (กุญแจของอุปกรณ์)\nAddress = 10.99.0.13/32\n\n[Peer]\nPublicKey = (กุญแจของ Server)\nEndpoint = {}\nAllowedIPs = 10.99.0.0/24\n", cfg.endpoint)
        };
        // a copy in the person's home folder, theirs alone, for them to take to the device
        let kept = format!("{}/phai-vpn-{name}.conf", person.home.trim_end_matches('/'));
        #[cfg(unix)]
        let kept_ok = self.real && keep_for(&kept, &file, person.uid, person.gid).is_ok();
        #[cfg(not(unix))]
        let kept_ok = false;
        // the QR is the file alone (a phone's VPN program reads it); the code's secret is said in words
        match qr_picture(&file) {
            Some((side, rgba)) => self.live.set_image("qr", side, side, rgba),
            None => self.live.clear_image("qr"),
        }
        let mut shown = file;
        if cfg.auth == AuthMode::PasswordTotp {
            match self.totp_secret(&login) {
                Ok(s) => shown += &format!("\n# รหัสลับของแอปรหัส 6 หลักของ {login}: {s}\n"),
                Err(e) => self.say(format!("ทำรหัสลับไม่ได้: {e}")),
            }
        }
        self.live.set_text("l_file", format!("ไฟล์ของ {name}: สแกน QR หรือใส่ไฟล์ในแอป VPN"));
        self.show_file(shown);
        self.live.edits.insert("device".into(), phai_surface::edit::Edit::new(String::new()));
        self.read_again(false);
        self.say(if kept_ok { format!("เพิ่ม {name} แล้ว ไฟล์อยู่ที่ {kept} ด้วย") } else { format!("เพิ่ม {name} แล้ว") });
    }

    fn remove(&mut self, _sender: &Control) {
        let Some(id) = self.live.chosen("devices").map(|r| r.id.clone()) else { return self.say("เลือกอุปกรณ์ในรายการก่อน") };
        let name = id.trim_start_matches("d:").to_string();
        if self.confirm_remove.as_deref() != Some(name.as_str()) {
            self.confirm_remove = Some(name.clone());
            self.say(format!("กด ยืนยันลบ เพื่อลบ {name} อุปกรณ์นี้จะต่อเข้ามาไม่ได้อีก"));
            return self.show(false);
        }
        self.confirm_remove = None;
        let Ok(mut cfg) = self.cfg.clone() else { return };
        let gone: Vec<(String, String)> = cfg.devices.iter().filter(|d| d.name == name).map(|d| (d.user.clone(), d.name.clone())).collect();
        cfg.devices.retain(|d| d.name != name);
        if let Err(why) = self.write(&cfg) {
            return self.say(why);
        }
        // its file in the person's home is no use any more: taken away too
        #[cfg(unix)]
        if self.real {
            for (user, dev) in gone {
                if let Some(p) = self.seen.people.iter().find(|p| p.login == user) {
                    let _ = std::fs::remove_file(format!("{}/phai-vpn-{dev}.conf", p.home.trim_end_matches('/')));
                }
            }
        }
        #[cfg(not(unix))]
        let _ = gone;
        self.read_again(false);
        // a file shown before may be the one just taken away: nothing of it is left on the screen
        self.show_file(String::new());
        self.live.clear_image("qr");
        self.live.set_text("l_file", "ไฟล์ของอุปกรณ์ใหม่จะขึ้นที่นี่ครั้งเดียว");
        self.say(format!("ลบ {name} แล้ว"));
    }
}

/// The device's file into the person's home: theirs, 0600, never through a link left there.
#[cfg(unix)]
fn keep_for(path: &str, text: &str, uid: u32, gid: u32) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = format!("{path}.new");
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).custom_flags(0o400000 /* O_NOFOLLOW */).open(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    std::os::unix::fs::chown(&tmp, Some(uid), Some(gid))?;
    std::fs::rename(&tmp, path)
}

/// phaid turns the role on or off (as จัดการเซิร์ฟเวอร์ does): its answer in Thai.
#[cfg(unix)]
fn turn(on: bool) -> String {
    let cmd = if on { "service-on" } else { "service-off" };
    match phai_ipc::call_with(cmd, vec![("name".into(), phai_json::Value::from("vpn"))], Some(Duration::from_secs(60))) {
        Ok(_) if on => "เปิดใช้แล้ว เพิ่มอุปกรณ์ของแต่ละคนได้เลย".into(),
        Ok(_) => "ปิดใช้แล้ว อุปกรณ์และค่าที่ตั้งยังเก็บไว้".into(),
        Err(e) => format!("ทำไม่สำเร็จ: {e}"),
    }
}

#[cfg(not(unix))]
fn turn(_: bool) -> String {
    String::new()
}

impl Program for Vpn {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        // a confirm is for the very next press only: another press takes the button's words back
        let was = (self.confirm, self.confirm_remove.is_some());
        if c.id != "remove" {
            self.confirm_remove = None;
        }
        if c.id != "toggle" {
            self.confirm = false;
        }
        if was != (self.confirm, self.confirm_remove.is_some()) {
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

impl Vpn {
    /// A new device for `login`, as typing the name and pressing เพิ่มอุปกรณ์ does (`--add`, for a
    /// picture of the window with a device's file and its QR shown).
    pub fn add_for(&mut self, login: &str) {
        self.live.edits.insert("user".into(), phai_surface::edit::Edit::new(login));
        if let Some(c) = FORM.controls.iter().find(|c| c.id == "add") {
            Program::clicked(self, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn click(w: &mut Vpn, id: &str) {
        let c = FORM.controls.iter().find(|c| c.id == id).unwrap();
        Program::clicked(w, c);
    }

    #[test]
    fn the_window_says_how_it_is() {
        let w = Vpn::new(Seen::example(), false);
        assert_eq!(w.live.text["state"], "ทำงานอยู่ · พอร์ต UDP 51820 · อุปกรณ์ 3 · ต่ออยู่ 2 · ลงชื่อแล้ว 1");
        assert_eq!(w.text("endpoint"), "office.example.co.th:51820");
        assert!(w.live.checked.contains("office_lan") && !w.live.checked.contains("totp"));
        let rows = &w.live.lists["devices"].rows;
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].words, "somchai-laptop · ของ somchai");
        assert!(rows[0].more.contains("ลงชื่อแล้ว") && rows[0].more.contains("203.0.113.7"));
        assert!(rows[1].more.contains("ยังไม่ได้ลงชื่อ"));
        assert!(rows[2].more.ends_with("ไม่ได้ต่ออยู่"));
        // off, never turned on: no vpn.conf is no mistake
        let off = Vpn::new(Seen::default(), false);
        assert!(off.live.text["state"].starts_with("ปิดอยู่"));
        assert_eq!(off.live.text["toggle"], "เปิดใช้");
    }

    #[test]
    fn a_device_file_fits_a_qr() {
        // a device's file as phai-vpn writes it (about 350 bytes; more with branches' networks)
        let file = format!(
            "[Interface]\nPrivateKey = {k}\nAddress = 10.99.0.10/32\nDNS = 10.99.0.1\nMTU = 1420\n\n[Peer]\nPublicKey = {k}\nPresharedKey = {k}\nEndpoint = office.example.co.th:51820\nAllowedIPs = 10.99.0.0/24, 192.168.50.0/24, 192.168.60.0/24\nPersistentKeepalive = 25\n",
            k = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE="
        );
        let (side, rgba) = qr_picture(&file).unwrap();
        assert_eq!(rgba.len(), side * side * 4);
        let version = (side - 8 - 17) / 4;
        assert!((11..=15).contains(&version), "version {version} for {} bytes", file.len());
        assert!(rgba.chunks(4).all(|p| p == [0, 0, 0, 255] || p == [255, 255, 255, 255]), "black and white only");
    }

    #[test]
    fn what_is_typed_is_checked() {
        assert_eq!(typed_endpoint(" Office.Example.co.th ", 51820), Ok(Some("office.example.co.th:51820".into())));
        assert_eq!(typed_endpoint("203.0.113.7:4500", 51820), Ok(Some("203.0.113.7:4500".into())));
        assert_eq!(typed_endpoint("", 51820), Ok(None));
        assert!(typed_endpoint("ออฟฟิศ.ไทย", 51820).unwrap_err().contains("xn--"));
        assert!(typed_endpoint("a.example:70000", 51820).is_err());
        assert!(typed_endpoint("a b", 51820).is_err());
        let cfg = parsed(&Seen::example().conf).unwrap();
        assert_eq!(device_name("", "somchai", &cfg), Ok("somchai-1".into()));
        assert_eq!(device_name(" Somchai-Phone ", "somchai", &cfg), Ok("somchai-phone".into()));
        assert!(device_name("somchai-laptop", "somchai", &cfg).unwrap_err().contains("แล้ว"), "taken");
        assert!(device_name("โน้ตบุ๊ก", "somchai", &cfg).is_err());
        assert!(device_name("-x", "somchai", &cfg).is_err());
        assert_eq!(otp_secret("otpauth://totp/Phai%20VPN:somchai?secret=ABC234&issuer=Phai%20VPN").as_deref(), Some("ABC234"));
        assert_eq!(peers("[{\"device\":\"a\",\"connected\":true,\"auth\":\"unlocked\",\"endpoint\":\"1.2.3.4:5\"}]")[0], Peer { device: "a".into(), connected: true, unlocked: true, endpoint: "1.2.3.4:5".into() });
        assert!(peers("not json").is_empty());
        let p = people("root:x:0:0::/root:/bin/sh\nphai-vpn:x:104:105::/var/empty:/sbin/nologin\nsomchai:x:20501:1001:สมชาย:/home/somchai:/bin/sh\n");
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].home, "/home/somchai");
    }

    #[test]
    fn save_add_and_remove() {
        let mut w = Vpn::new(Seen::example(), false);
        // a wrong address: said, nothing written
        let before = w.seen.conf.clone();
        w.live.edits.insert("endpoint".into(), phai_surface::edit::Edit::new("a b"));
        click(&mut w, "save");
        assert_eq!(w.seen.conf, before);
        assert!(w.live.text["said"].contains("ไม่ใช่ชื่อ"));
        // server-only and the 6-digit code: written as phai-vpn reads them; each person's secret shown
        w.live.edits.insert("endpoint".into(), phai_surface::edit::Edit::new("vpn.example.co.th"));
        w.live.checked.remove("office_lan");
        w.live.checked.insert("totp".into());
        click(&mut w, "save");
        let c = parsed(&w.seen.conf).unwrap();
        assert_eq!((c.endpoint.as_str(), c.reach, c.auth), ("vpn.example.co.th:51820", Reach::ServerOnly, AuthMode::PasswordTotp));
        assert_eq!(w.text("file").lines().count(), 3, "boss, somchai, suda: {}", w.text("file"));
        // the reach changed while on: phaid turns it off and on (here at once); saving waits for it
        click(&mut w, "save");
        assert_eq!(w.live.text["said"], "กำลังทำอยู่ รอสักครู่");
        for _ in 0..500 {
            if !w.busy() {
                break;
            }
            w.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!w.busy());
        click(&mut w, "save");
        assert_eq!(w.live.text["said"], "ไม่มีอะไรเปลี่ยน");

        // add: someone who is not here refused; a person's device gets the next name and its file
        w.live.edits.insert("user".into(), phai_surface::edit::Edit::new("nobody"));
        click(&mut w, "add");
        assert!(w.live.text["said"].contains("ไม่มีผู้ใช้ชื่อ nobody"));
        w.live.edits.insert("user".into(), phai_surface::edit::Edit::new("suda"));
        click(&mut w, "add");
        assert!(w.live.text["said"].starts_with("เพิ่ม suda-1 แล้ว"), "{}", w.live.text["said"]);
        assert!(w.text("file").contains("Endpoint = vpn.example.co.th:51820"));
        assert!(w.text("file").contains("รหัสลับของแอปรหัส 6 หลักของ suda"));
        let pic = &w.live.images["qr"];
        assert_eq!(pic.w, pic.h);
        assert!(pic.w >= 21 + 8 && pic.w <= 177 + 8, "a QR of 21 to 177 modules and its quiet zone");
        assert_eq!(&pic.rgba[..4], &[255, 255, 255, 255], "the quiet zone is light");

        // remove: asked once, then gone
        let at = w.live.lists["devices"].rows.iter().position(|r| r.id == "d:somchai-laptop").unwrap();
        w.live.lists.get_mut("devices").unwrap().chosen = Some(at);
        click(&mut w, "remove");
        assert_eq!(w.live.text["remove"], "ยืนยันลบ");
        assert!(parsed(&w.seen.conf).unwrap().devices.iter().any(|d| d.name == "somchai-laptop"), "not yet");
        click(&mut w, "remove");
        assert!(!parsed(&w.seen.conf).unwrap().devices.iter().any(|d| d.name == "somchai-laptop"));
        assert_eq!(w.live.text["remove"], "ลบอุปกรณ์");
        assert!(!w.live.images.contains_key("qr") && w.text("file").is_empty(), "nothing of a shown file stays");
        // turning off asks first too
        click(&mut w, "toggle");
        assert_eq!(w.live.text["toggle"], "ยืนยันปิด");
        click(&mut w, "save");
        assert_eq!(w.live.text["toggle"], "ปิดใช้", "a confirm is for the very next press only");
    }
}
