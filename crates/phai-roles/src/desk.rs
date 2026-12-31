//! Desk: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in desk_ui.rs, which Phai Studio writes from desk.phf.
//!
//! ศูนย์รีโมทไผ่ · Phai Desk Centre, the management program of Phai Server's Phai Desk role: Phai Desk's relay
//! (`phai-desk-relay`, from ../phai-desk/relay-rs), which pairs an agent with a technician who cannot reach it
//! directly and carries their bytes, encrypted end to end between the two (the relay cannot read them). Turning it on
//! and off is phaid's (`service-on name=desk`, crates/phaid/src/desk_centre.rs), which also makes the role's user,
//! its secret and its firewall line.
//!
//! What it bears:
//! - The role off or never turned on: the window says so; nothing is read from the relay.
//! - On but the relay not listening (no secret, the port taken, it stopped): said, with where its log is.
//! - Thousands of agents waiting: the count is read from /proc/net/tcp and tcp6 (one line a connection, the
//!   kernel's own), at most every 2 s while the window is open, at most [`MAX_READ`] bytes of each.
//! - The secret is never read here, never shown: only whether its file is there, and where.
//! - No network card with a gateway: the machine's name is given instead of an address.

#![cfg_attr(not(unix), allow(dead_code))]

use crate::desk_ui::{clicked, DeskEvents, FORM};
use phai_surface::{Control, Form, Live};
use phai_ui::drawn::Program;
use std::time::{Duration, Instant, SystemTime};

pub const PORT: u16 = 5601;
const SECRET: &str = "/etc/phai/desk/agent-secret";
const LOG: &str = "/var/log/phai-desk-relay.log";
const PROGRAM: &str = "/usr/local/bin/phai-desk-relay";
/// The role is on: its runlevel link (the link itself; it points at /etc/init.d).
const ON: &str = "/etc/runlevels/default/phai-desk-relay";
const DNS_SETTINGS: &str = "/etc/phai/dns.conf";
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// At most this much of /proc/net/tcp (and of tcp6) is read: about 25,000 connections.
pub const MAX_READ: u64 = 4 << 20;

/// What the window knows of the machine (or given, in tests and pictures).
#[derive(Debug, Clone, Default)]
pub struct Seen {
    /// The relay's program is on this machine (a CD built before it came has none: an update brings it).
    pub program: bool,
    pub on: bool,
    /// Something listens on 5601 (the relay is up).
    pub listening: bool,
    /// Connections to 5601 now: agents waiting, technicians, each session's two ends.
    pub connected: usize,
    pub secret: bool,
    pub host: String,
    pub domain: String,
    /// This server's address toward its gateway.
    pub addr: Option<[u8; 4]>,
}

/// The kernel's TCP table (/proc/net/tcp or tcp6): how many sockets on local `port` listen, and how many are
/// connected (ESTABLISHED, state 01). Lines that do not read are skipped.
pub fn count(table: &str, port: u16) -> (usize, usize) {
    let want = format!("{port:04X}");
    let (mut listen, mut est) = (0, 0);
    for l in table.lines().skip(1) {
        let mut w = l.split_whitespace();
        let (Some(_), Some(local), Some(_), Some(st)) = (w.next(), w.next(), w.next(), w.next()) else { continue };
        if local.rsplit_once(':').map(|(_, p)| p) != Some(want.as_str()) {
            continue;
        }
        match st {
            "0A" => listen += 1,
            "01" => est += 1,
            _ => {}
        }
    }
    (listen, est)
}

fn value(text: &str, key: &str) -> Option<String> {
    text.lines().filter_map(|l| l.split('#').next()?.split_once('=')).filter(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().to_string()).next_back()
}

#[cfg(unix)]
fn read_capped(p: &str) -> String {
    use std::io::Read;
    let mut s = String::new();
    if let Ok(f) = std::fs::File::open(p) {
        let _ = f.take(MAX_READ).read_to_string(&mut s);
    }
    s
}

/// This server's address toward its default gateway (a UDP socket connected, nothing sent), as phaid's VPN does.
#[cfg(unix)]
fn lan_addr() -> Option<[u8; 4]> {
    let text = std::fs::read_to_string("/proc/net/route").ok()?;
    let (_, gw) = phai_vpn::rtnetlink::default_gateway(&text)?;
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect((std::net::Ipv4Addr::from(gw), 9)).ok()?;
    match s.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(a) => Some(a.octets()),
        _ => None,
    }
}

impl Seen {
    #[cfg(unix)]
    pub fn read() -> Seen {
        let on = std::fs::symlink_metadata(ON).is_ok();
        let (mut listening, mut connected) = (false, 0);
        if on {
            for t in ["/proc/net/tcp", "/proc/net/tcp6"] {
                let (l, e) = count(&read_capped(t), PORT);
                listening |= l > 0;
                connected += e;
            }
        }
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        Seen {
            program: std::path::Path::new(PROGRAM).is_file(),
            on,
            listening,
            connected,
            secret: std::fs::symlink_metadata(SECRET).is_ok_and(|m| m.is_file()),
            host: read("/etc/hostname").trim().to_string(),
            domain: value(&read(DNS_SETTINGS), "domain").filter(|d| !d.is_empty()).unwrap_or_else(|| "home.arpa".into()).trim_end_matches('.').to_ascii_lowercase(),
            addr: lan_addr(),
        }
    }

    /// An office's Server as an example (a picture of the window on Windows).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn example() -> Seen {
        Seen { program: true, on: true, listening: true, connected: 37, secret: true, host: "office-srv".into(), domain: "home.arpa".into(), addr: Some([192, 168, 1, 10]) }
    }
}

/// How the role is, in Thai.
pub fn state_words(s: &Seen) -> String {
    if !s.program && !s.on {
        return "ยังไม่มีโปรแกรมของศูนย์บนเครื่องนี้ มากับอัปเดตของไผ่".into();
    }
    match (s.on, s.listening) {
        (false, _) => "ปิดอยู่ กด เปิดใช้ ให้ช่างเข้าถึงเครื่องในออฟฟิศผ่านเครื่องนี้ด้วยเลข ID".into(),
        (true, true) => format!("ทำงานอยู่ รอเครื่องลูกข่ายที่พอร์ต {PORT}"),
        (true, false) => format!("เปิดแล้ว แต่ยังไม่รับที่พอร์ต {PORT} ดูสาเหตุใน {LOG}"),
    }
}

/// Where technicians and agents point their settings.
pub fn where_words(s: &Seen) -> String {
    let name = if s.host.is_empty() { String::new() } else { format!("{}.{}", s.host, s.domain) };
    match (s.addr, name.is_empty()) {
        (Some(a), false) => format!("{}.{}.{}.{} พอร์ต {PORT} · หรือชื่อ {name}", a[0], a[1], a[2], a[3]),
        (Some(a), true) => format!("{}.{}.{}.{} พอร์ต {PORT}", a[0], a[1], a[2], a[3]),
        (None, false) => format!("{name} พอร์ต {PORT}"),
        (None, true) => format!("ที่อยู่ของเครื่องนี้ พอร์ต {PORT}"),
    }
}

/// Where the secret is (never the secret itself).
pub fn secret_words(s: &Seen) -> String {
    if s.secret {
        format!("ไฟล์ {SECRET} (อ่านได้เฉพาะผู้ดูแลเครื่อง)")
    } else {
        "ยังไม่มี: สร้างให้เองเมื่อเปิดใช้".into()
    }
}

/// How many are connected now, in Thai.
pub fn now_words(s: &Seen) -> String {
    if !s.on || !s.listening {
        return "-".into();
    }
    match s.connected {
        0 => "ยังไม่มีเครื่องใดเชื่อมต่อ".into(),
        n => format!("{n} การเชื่อมต่อ (เครื่องที่รออยู่ และช่างที่กำลังดูแลเครื่อง)"),
    }
}

#[cfg(unix)]
fn stamps() -> [Option<SystemTime>; 2] {
    let m = |p: &str| std::fs::symlink_metadata(p).and_then(|m| m.modified()).ok();
    [m(ON), m(SECRET)]
}

#[cfg(not(unix))]
fn stamps() -> [Option<SystemTime>; 2] {
    [None; 2]
}

pub struct Desk {
    live: Live,
    pub seen: Seen,
    real: bool,
    looked: Instant,
    stamps: [Option<SystemTime>; 2],
    job: Option<std::sync::mpsc::Receiver<String>>,
    confirm: bool,
}

impl Desk {
    pub fn new(seen: Seen, real: bool) -> Desk {
        let mut live = Live::default();
        // in the language the desktop shows (desk.en.phs) and its look: the form's sheet over Phai OS's own (Phai Studio)
        crate::desk_ui::set_language(&mut live, &phai_surface::words::language());
        live.css = crate::desk_ui::sheet();
        let mut d = Desk { live, seen, real, looked: Instant::now(), stamps: stamps(), job: None, confirm: false };
        d.show();
        d
    }

    fn show(&mut self) {
        let s = &self.seen;
        let (state, wh, secret, now) = (state_words(s), where_words(s), secret_words(s), now_words(s));
        self.live.set_text("state", state);
        self.live.set_text("address", wh);
        self.live.set_text("secret", secret);
        self.live.set_text("now", now);
        self.live.set_text("toggle", if self.confirm { "ยืนยันปิด" } else if self.seen.on { "ปิดใช้" } else { "เปิดใช้" });
    }

    fn say(&mut self, s: impl Into<String>) {
        self.live.set_text("said", s);
    }

    fn read_again(&mut self) {
        #[cfg(unix)]
        if self.real {
            self.seen = Seen::read();
        }
        self.show();
    }
}

impl DeskEvents for Desk {
    fn toggle(&mut self, _sender: &Control) {
        if self.job.is_some() {
            self.say("กำลังทำอยู่ รอสักครู่");
            return;
        }
        let on = !self.seen.on;
        if on && !self.seen.program {
            self.say("เปิดใช้ไม่ได้: ยังไม่มีโปรแกรมของศูนย์บนเครื่องนี้");
            return;
        }
        if !on && !self.confirm {
            self.confirm = true;
            self.say("กด ยืนยันปิด ช่างที่กำลังดูแลเครื่องผ่านศูนย์นี้จะหลุด รหัสลับยังเก็บไว้");
            self.show();
            return;
        }
        self.confirm = false;
        self.say(if on { "กำลังเปิดใช้: ทำผู้ใช้ รหัสลับ และไฟร์วอลล์…" } else { "กำลังปิดใช้…" });
        let (tx, rx) = std::sync::mpsc::channel();
        self.job = Some(rx);
        let real = self.real;
        std::thread::spawn(move || {
            let _ = tx.send(if real { turn(on) } else { String::new() });
        });
        self.show();
    }
}

/// phaid turns the role on or off (as จัดการเซิร์ฟเวอร์ does): its answer in Thai.
#[cfg(unix)]
fn turn(on: bool) -> String {
    let cmd = if on { "service-on" } else { "service-off" };
    match phai_ipc::call_with(cmd, vec![("name".into(), phai_json::Value::from("desk"))], Some(Duration::from_secs(60))) {
        Ok(_) if on => format!("เปิดใช้แล้ว เครื่องลูกข่ายตั้ง relay เป็นเครื่องนี้ พอร์ต {PORT}"),
        Ok(_) => "ปิดใช้แล้ว รหัสลับยังเก็บไว้ เปิดอีกครั้งได้โดยไม่ต้องตั้งเครื่องลูกข่ายใหม่".into(),
        Err(e) => format!("ทำไม่สำเร็จ: {e}"),
    }
}

#[cfg(not(unix))]
fn turn(_: bool) -> String {
    String::new()
}

impl Program for Desk {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::desk_ui::OWN_SIZE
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
                self.read_again();
                if !words.is_empty() {
                    self.say(words);
                }
                again = true;
            }
        }
        if self.real && self.looked.elapsed() >= LOOK_EVERY {
            self.looked = Instant::now();
            // the count changes without any file changing: read again while the role is on, or when a file moved
            let s = stamps();
            if s != self.stamps || self.seen.on {
                self.stamps = s;
                let before = (self.seen.on, self.seen.listening, self.seen.connected, self.seen.secret);
                self.read_again();
                again = before != (self.seen.on, self.seen.listening, self.seen.connected, self.seen.secret);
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

    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000:15E1 00000000:0000 0A 00000000:00000000 00:00000000 00000000   101        0 1 1 0000000000000000 100 0 0 10 0
   1: 0A01A8C0:15E1 0B01A8C0:C350 01 00000000:00000000 02:000A7D8A 00000000   101        0 2 2 0000000000000000 20 4 30 10 -1
   2: 0A01A8C0:15E1 0C01A8C0:C351 01 00000000:00000000 02:000A7D8A 00000000   101        0 3 2 0000000000000000 20 4 30 10 -1
   3: 0A01A8C0:15E1 0C01A8C0:C352 06 00000000:00000000 03:00000F8D 00000000     0        0 0 3 0000000000000000
   4: 0A01A8C0:0016 0B01A8C0:D000 01 00000000:00000000 02:000A7D8A 00000000     0        0 4 2 0000000000000000 20 4 30 10 -1
   5: 0A01A8C0:C350 0B01A8C0:15E1 01 00000000:00000000 02:000A7D8A 00000000     0        0 5 2 0000000000000000 20 4 30 10 -1
broken line
";

    #[test]
    fn the_connections_are_counted_from_the_kernels_table() {
        // the listener, two established, one in TIME_WAIT (not counted), SSH's, and an outgoing one to 5601 elsewhere
        assert_eq!(count(TCP, PORT), (1, 2));
        assert_eq!(count(TCP, 22), (0, 1));
        assert_eq!(count("", PORT), (0, 0));
        let six = "  sl  local_address                         remote_address                        st\n   0: 00000000000000000000000000000000:15E1 00000000000000000000000000000000:0000 0A\n   1: 0000000000000000FFFF00000A01A8C0:15E1 0000000000000000FFFF00000B01A8C0:C350 01\n";
        assert_eq!(count(six, PORT), (1, 1));
        // thousands of lines: one pass
        let many: String = std::iter::once("header\n".to_string()).chain((0..5000).map(|i| format!("{i}: 0A01A8C0:15E1 0B01A8C0:{:04X} 01 x\n", i))).collect();
        assert_eq!(count(&many, PORT), (0, 5000));
    }

    #[test]
    fn the_window_says_how_it_is() {
        let w = Desk::new(Seen::example(), false);
        assert_eq!(w.live.text["state"], "ทำงานอยู่ รอเครื่องลูกข่ายที่พอร์ต 5601");
        assert_eq!(w.live.text["address"], "192.168.1.10 พอร์ต 5601 · หรือชื่อ office-srv.home.arpa");
        assert!(w.live.text["secret"].contains("/etc/phai/desk/agent-secret"));
        assert_eq!(w.live.text["now"], "37 การเชื่อมต่อ (เครื่องที่รออยู่ และช่างที่กำลังดูแลเครื่อง)");
        assert_eq!(w.live.text["toggle"], "ปิดใช้");
        let off = Seen { on: false, listening: false, connected: 0, secret: false, ..Seen::example() };
        assert!(state_words(&off).starts_with("ปิดอยู่"));
        assert_eq!(now_words(&off), "-");
        assert_eq!(secret_words(&off), "ยังไม่มี: สร้างให้เองเมื่อเปิดใช้");
        let stuck = Seen { listening: false, ..Seen::example() };
        assert!(state_words(&stuck).contains("/var/log/phai-desk-relay.log"));
        assert_eq!(now_words(&Seen { connected: 0, ..Seen::example() }), "ยังไม่มีเครื่องใดเชื่อมต่อ");
        assert_eq!(where_words(&Seen { addr: None, ..Seen::example() }), "office-srv.home.arpa พอร์ต 5601");
        assert_eq!(where_words(&Seen { addr: None, host: String::new(), ..Seen::example() }), "ที่อยู่ของเครื่องนี้ พอร์ต 5601");
    }

    #[test]
    fn off_is_asked_twice() {
        let mut w = Desk::new(Seen::example(), false);
        DeskEvents::toggle(&mut w, FORM.get("toggle").unwrap());
        assert_eq!(w.live.text["toggle"], "ยืนยันปิด");
        assert!(w.job.is_none());
        DeskEvents::toggle(&mut w, FORM.get("toggle").unwrap());
        assert!(w.job.is_some());
        // turning on is one press
        let mut w = Desk::new(Seen { on: false, ..Seen::example() }, false);
        assert_eq!(w.live.text["toggle"], "เปิดใช้");
        DeskEvents::toggle(&mut w, FORM.get("toggle").unwrap());
        assert!(w.job.is_some());
        // a machine whose CD came before the relay: said, and nothing is asked of phaid
        let mut w = Desk::new(Seen { program: false, on: false, ..Seen::example() }, false);
        assert!(w.live.text["state"].starts_with("ยังไม่มีโปรแกรม"));
        DeskEvents::toggle(&mut w, FORM.get("toggle").unwrap());
        assert!(w.job.is_none() && w.live.text["said"].starts_with("เปิดใช้ไม่ได้"));
    }
}
