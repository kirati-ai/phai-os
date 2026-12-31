//! Fw: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in fw_ui.rs, which Phai Studio writes from fw.phf.
//!
//! Phai Firewall, the ports Phai Server opens to the network (/etc/phai/firewall.conf, read and
//! applied by phai-fw; everything else coming in is dropped). Each open port is listed with what it
//! is for in Thai; a port is opened by hand (to the office's own networks first), and one opened by
//! hand is closed again. The ports the system and the roles open are closed by turning the role
//! off in จัดการเซิร์ฟเวอร์, never here: closing 80 or 22 by mistake would lock the owner out.
//!
//! What it bears:
//! - No file: phai-fw keeps every port closed; the list is empty, said, and the one button brings back the file
//!   Phai Server comes with.
//! - A file phai-fw cannot read: shown as it is, the reason said, nothing changed from here.
//! - The VPN's `forward` and `masquerade` lines, comments, the order: kept as they are; a change
//!   adds or removes one line only.
//! - A port open already (either protocol's same number counted apart), a number outside 1-65535,
//!   words that would break the line (`#`, a new line), very long words: refused before writing.
//! - phai-fw refusing the new file (the kernel says no): the old file put back and applied again,
//!   so the machine is never left with a file it does not run.
//! - The file changed by another program since it was read here: said, nothing written over it.
//! - Hundreds of ports: the list scrolls; at most [`MOST_BY_HAND`] opened by hand.
//! - Closing is asked twice; one job at a time; another program changing the file: read again
//!   every two seconds.

#![cfg_attr(not(unix), allow(dead_code))]

use crate::fw_ui::{clicked, FwEvents, FORM};
use phai_fw::{Port, TCP, UDP};
use phai_surface::{Control, Form, List, Live, Row};
use phai_ui::drawn::Program;
use std::time::{Duration, Instant};

const LOOK_EVERY: Duration = Duration::from_secs(2);
/// A line this window wrote: its comment starts with this, and only such lines are closed here.
pub const HAND: &str = "[by hand]";
/// The most ports opened by hand.
pub const MOST_BY_HAND: usize = 200;
/// The most characters of what a port is for.
const MOST_WORDS: usize = 60;
pub const PROTOS: [&str; 2] = ["TCP", "UDP"];
pub const WHO: [&str; 2] = ["เฉพาะวงแลนของออฟฟิศ", "ทุกเครือข่าย รวมอินเทอร์เน็ต"];

/// What the window knows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    /// firewall.conf; empty when there is none.
    pub text: String,
    /// The file is there (false: every port is closed).
    pub file: bool,
    /// It is there and cannot be read: why.
    pub unread: Option<String>,
}

impl Seen {
    #[cfg(unix)]
    pub fn read() -> Seen {
        match std::fs::read_to_string(phai_fw::conf::PATH) {
            // phai-fw takes one of no bytes for none
            Ok(text) if text.is_empty() => Seen::default(),
            Ok(text) => Seen { text, file: true, unread: None },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Seen::default(),
            Err(e) => Seen { file: true, unread: Some(e.to_string()), ..Seen::default() },
        }
    }

    /// The CD's firewall, a VPN and a port opened by hand (a picture on Windows).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn example() -> Seen {
        let mut text = phai_fw::conf::DEFAULT.to_string();
        text.push_str("lan tcp 631  the office's printers by IPP (phai-print), from the office's own networks only\n");
        text.push_str("udp 51820 the VPN's devices come in, from anywhere: the router sends this port here (phai-vpn)\n");
        text.push_str("forward phai-vpn0 what comes in by the VPN may go on (phai-vpn)\nmasquerade phai-vpn0 (phai-vpn)\n");
        text.push_str(&format!("lan tcp 8080 {HAND} โปรแกรมบัญชีของร้าน\n"));
        Seen { text, file: true, unread: None }
    }

    fn ports(&self) -> Result<Vec<Port>, String> {
        match &self.unread {
            Some(why) => Err(why.clone()),
            None => phai_fw::conf::parse(&self.text),
        }
    }
}

/// A port's protocol in words.
fn proto_word(p: u8) -> &'static str {
    if p == UDP {
        "UDP"
    } else {
        "TCP"
    }
}

/// What a port is for, in Thai: the system's and the roles' by their number (and the VPN's by its
/// mark), one opened by hand by its own words, anything else by the file's comment.
pub fn purpose(p: &Port) -> String {
    if let Some(w) = p.comment.strip_prefix(HAND) {
        let w = w.trim();
        return if w.is_empty() { "เปิดเอง".into() } else { w.into() };
    }
    if p.comment.contains("(phai-vpn)") {
        return if p.proto == UDP { "ทางเข้าออฟฟิศ: อุปกรณ์จากข้างนอกเข้ามา (VPN)".into() } else { "ทางเข้าออฟฟิศ: หน้าลงชื่อ (เฉพาะในอุโมงค์)".into() };
    }
    let w = match (p.proto, p.port) {
        (TCP, 22) => "เข้าเครื่องจากระยะไกล (SSH)",
        (TCP, 80) => "หน้าจัดการ /phai/ และเว็บของออฟฟิศ (HTTP)",
        (TCP, 443) => "หน้าจัดการและเว็บแบบเข้ารหัส (HTTPS)",
        (UDP, 5353) => "หาเครื่องนี้เจอด้วยชื่อ .local (mDNS)",
        (TCP, 7419) => "เครื่องในออฟฟิศเข้าร่วมและคุยกับเซิร์ฟเวอร์",
        (UDP, 123) => "นาฬิกาของออฟฟิศ (NTP)",
        (TCP, 445) => "แชร์ไฟล์ให้ Windows และ Linux (SMB)",
        (UDP, 3702) | (TCP, 5357) => "ให้ Windows หาแชร์ไฟล์ของเครื่องนี้เจอ",
        (UDP, 67) => "แจกที่อยู่ IP (DHCP)",
        (UDP, 53) | (TCP, 53) => "ชื่อเครื่องในออฟฟิศ (DNS)",
        (TCP, 3306) => "ฐานข้อมูลไผ่",
        (TCP, 25) => "รับเมลจากเซิร์ฟเวอร์เมลข้างนอก (SMTP)",
        (TCP, 143) | (TCP, 993) => "อ่านเมล (IMAP)",
        (TCP, 587) | (TCP, 465) => "ส่งเมลของคนในออฟฟิศ",
        (TCP, 631) => "เครื่องพิมพ์ของออฟฟิศ (IPP)",
        (TCP, 5601) => "ศูนย์รีโมทไผ่: เครื่องลูกและช่างจากข้างนอก",
        _ => "",
    };
    if w.is_empty() {
        // a line written by hand in the file: its own comment, else its number
        if p.comment.trim().is_empty() {
            "ไม่ได้บอกว่าใช้ทำอะไร".into()
        } else {
            p.comment.trim().into()
        }
    } else {
        w.into()
    }
}

/// The list's rows: each port, what it is for, its number, who may reach it, whose it is.
pub fn rows(ports: &[Port]) -> Vec<Row> {
    ports
        .iter()
        .map(|p| {
            let who = if p.lan_only { "เฉพาะวงแลนของออฟฟิศ" } else { "ทุกเครือข่าย" };
            let whose = if p.comment.starts_with(HAND) { "เปิดเอง" } else { "ของระบบ" };
            // `on SERVICE`: open only while that service is turned on (SSH: docs/security.md)
            let when = p.service.as_deref().map(|s| format!(" · เฉพาะเมื่อเปิดบริการ {s}")).unwrap_or_default();
            Row::new(format!("{}-{}", proto_word(p.proto), p.port), purpose(p)).more(format!("{} {} · {who} · {whose}{when}", proto_word(p.proto), p.port)).icon(if p.lan_only { "lock" } else { "web" })
        })
        .collect()
}

/// The line under the title.
pub fn state_words(s: &Seen) -> String {
    if !s.file {
        return "ไม่มีไฟล์ตั้งค่า ทุกช่องจึงปิดหมด กด คืนค่าเริ่มต้น เพื่อเปิดช่องของระบบ".into();
    }
    match s.ports() {
        Err(e) => format!("อ่านไฟล์ {} ไม่ได้ ({e}) จึงยังเปลี่ยนจากที่นี่ไม่ได้", phai_fw::conf::PATH),
        Ok(ports) => {
            let all = ports.iter().filter(|p| !p.lan_only).count();
            let mut w = format!("เปิด {} ช่อง (รับจากทุกเครือข่าย {all} ช่อง) ช่องอื่นปิดหมด", ports.len());
            if phai_fw::conf::links(&s.text).is_ok_and(|l| !l.forward.is_empty()) {
                w.push_str(" · ส่งต่อให้ทางเข้าออฟฟิศ");
            }
            w
        }
    }
}

/// A port to open, from what was typed: Err in Thai.
pub fn typed(port: &str, proto: usize, who: usize, what: &str) -> Result<Port, String> {
    let port: u16 = match port.trim().parse::<u32>() {
        Ok(n) if (1..=65535).contains(&n) => n as u16,
        _ => return Err("พอร์ตเป็นตัวเลข 1 ถึง 65535".into()),
    };
    let what = what.trim();
    if what.contains(['#', '\n', '\r']) || what.chars().any(char::is_control) {
        return Err("คำอธิบายใช้ # หรือขึ้นบรรทัดใหม่ไม่ได้".into());
    }
    if what.chars().count() > MOST_WORDS {
        return Err(format!("คำอธิบายยาวได้ไม่เกิน {MOST_WORDS} ตัว"));
    }
    let comment = if what.is_empty() { HAND.to_string() } else { format!("{HAND} {what}") };
    Ok(Port { proto: if proto == 1 { UDP } else { TCP }, port, comment, lan_only: who == 0, service: None })
}

/// The file's text with `p` opened (its line added at the end): Err in Thai when it is open
/// already or too many are open by hand.
pub fn with_open(text: &str, p: &Port) -> Result<String, String> {
    let ports = phai_fw::conf::parse(text).map_err(|e| format!("อ่านไฟล์ไม่ได้: {e}"))?;
    if let Some(o) = ports.iter().find(|o| o.proto == p.proto && o.port == p.port) {
        return Err(format!("{} {} เปิดอยู่แล้ว ({})", proto_word(p.proto), p.port, purpose(o)));
    }
    if ports.iter().filter(|o| o.comment.starts_with(HAND)).count() >= MOST_BY_HAND {
        return Err(format!("เปิดเองได้ไม่เกิน {MOST_BY_HAND} ช่อง"));
    }
    let mut t = text.to_string();
    if !t.is_empty() && !t.ends_with('\n') {
        t.push('\n');
    }
    t.push_str(&format!("{}{} {} {}\n", if p.lan_only { "lan " } else { "" }, proto_word(p.proto).to_ascii_lowercase(), p.port, p.comment));
    Ok(t)
}

/// The file's text with the hand-opened line of `proto`/`port` removed (every other line as it
/// was): Err in Thai when the port is the system's or not open.
pub fn with_closed(text: &str, proto: u8, port: u16) -> Result<String, String> {
    let mut found = false;
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let this = phai_fw::conf::parse(line).ok().and_then(|v| v.into_iter().next()).filter(|p| p.proto == proto && p.port == port);
        match this {
            Some(p) if p.comment.starts_with(HAND) => found = true,
            Some(_) => return Err(format!("{} {} เป็นช่องของระบบ ปิดได้ด้วยการปิดบริการนั้นในจัดการเซิร์ฟเวอร์", proto_word(proto), port)),
            None => out.push_str(line),
        }
    }
    if found {
        Ok(out)
    } else {
        Err(format!("{} {} ไม่ได้เปิดอยู่", proto_word(proto), port))
    }
}

pub struct Fw {
    live: Live,
    pub seen: Seen,
    real: bool,
    looked: Instant,
    job: Option<std::sync::mpsc::Receiver<(Result<String, String>, String)>>,
    /// ปิดช่องนี้ pressed once for this row: pressed again, it is done.
    confirm: Option<String>,
    shown_row: Option<String>,
}

impl Fw {
    pub fn new(seen: Seen, real: bool) -> Fw {
        let mut live = Live::default();
        live.css = crate::fw_ui::sheet();
        live.set_items("proto", PROTOS.iter().map(|w| w.to_string()).collect());
        live.set_items("who", WHO.iter().map(|w| w.to_string()).collect());
        live.choose("proto", Some(0));
        live.choose("who", Some(0));
        let mut f = Fw { live, seen, real, looked: Instant::now(), job: None, confirm: None, shown_row: None };
        f.set_box("port", "");
        f.set_box("what", "");
        f.show();
        f
    }

    /// The state, the list and the close button from what it knows.
    fn show(&mut self) {
        self.live.set_text("state", state_words(&self.seen));
        let chosen = self.chosen_row();
        let mut list = List::new(rows(&self.seen.ports().unwrap_or_default()));
        list.chosen = chosen.and_then(|id| list.rows.iter().position(|r| r.id == id));
        let top = self.live.lists.get("ports").map(|l| l.top).unwrap_or(0);
        list.top = top.min(list.rows.len().saturating_sub(1));
        self.live.lists.insert("ports".into(), list);
        self.buttons();
    }

    fn chosen_row(&self) -> Option<String> {
        self.live.chosen("ports").map(|r| r.id.clone())
    }

    /// The chosen row's port, when it was opened by hand.
    fn chosen_hand(&self) -> Option<Port> {
        let id = self.chosen_row()?;
        self.seen.ports().ok()?.into_iter().find(|p| format!("{}-{}", proto_word(p.proto), p.port) == id && p.comment.starts_with(HAND))
    }

    /// ปิดช่องนี้ only for a port opened by hand; the words under the list say why not.
    fn buttons(&mut self) {
        self.live.off.clear();
        let broken = self.seen.ports().is_err();
        let hint = match (self.chosen_row(), self.chosen_hand()) {
            _ if !self.seen.file => "เครื่องนี้ใช้งานที่หน้าจอได้ตามปกติ",
            _ if broken => "แก้ไฟล์ให้ถูกก่อน แล้วเปิดหน้าต่างนี้ใหม่",
            (None, _) => "เลือกช่องที่เปิดเองในรายการเพื่อปิด",
            (Some(_), None) => "ช่องของระบบปิดได้ด้วยการปิดบริการนั้น",
            (Some(_), Some(_)) => "ช่องนี้เปิดเอง ปิดได้",
        };
        self.live.set_text("close_hint", hint);
        if broken || self.chosen_hand().is_none() {
            self.live.off.insert("close".into());
        }
        if broken || !self.seen.file {
            self.live.off.extend(["port", "proto", "who", "what"].map(String::from));
        }
        if broken {
            self.live.off.insert("open".into());
        }
        self.live.set_text("open", if self.seen.file { "เปิดช่อง" } else { "คืนค่าเริ่มต้น" });
        self.live.set_text("close", if self.confirm.is_some() { "ยืนยันปิดช่อง" } else { "ปิดช่องนี้" });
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

    /// The new text written and applied, beside the window: the answer and the text now.
    fn change(&mut self, new: String, done: String) {
        let (real, old) = (self.real, self.seen.text.clone());
        self.beside("กำลังใช้กฎใหม่…", new, done, move |new| if real { apply(&old, new) } else { Ok(()) });
    }

    /// The file Phai Server comes with, where there is none.
    fn bring_back(&mut self) {
        let real = self.real;
        self.beside("กำลังคืนค่าเริ่มต้น…", phai_fw::conf::DEFAULT.into(), "คืนค่าเริ่มต้นแล้ว ช่องของระบบเปิดตามเดิม".into(), move |_| if real { restore() } else { Ok(()) });
    }

    fn beside(&mut self, now: &str, new: String, done: String, work: impl FnOnce(&str) -> Result<(), String> + Send + 'static) {
        self.say(now);
        let (tx, rx) = std::sync::mpsc::channel();
        self.job = Some(rx);
        let old = self.seen.text.clone();
        std::thread::spawn(move || {
            let _ = tx.send(match work(&new) {
                Ok(()) => (Ok(done), new),
                Err(e) => (Err(e), old),
            });
        });
    }

    /// The boxes and choices as a port this window would open (for a picture).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn typing(&mut self, port: &str, what: &str) {
        self.set_box("port", port);
        self.set_box("what", what);
    }
}

/// phai-fw run; its own words when it did not end well.
#[cfg(unix)]
fn run(what: &str) -> Result<(), String> {
    let o = std::process::Command::new("phai-fw").arg(what).output().map_err(|e| e.to_string())?;
    if o.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&o.stderr).trim().to_string())
    }
}

#[cfg(unix)]
fn restore() -> Result<(), String> {
    run("restore").map_err(|e| format!("คืนค่าเริ่มต้นไม่ได้: {e}"))
}

#[cfg(not(unix))]
fn restore() -> Result<(), String> {
    Ok(())
}

/// `new` written over firewall.conf by phai-fw's own writer, when it still says `old`, and phai-fw applied; when phai-fw
/// refuses it, `old` is put back and applied again. Err in Thai.
#[cfg(unix)]
fn apply(old: &str, new: &str) -> Result<(), String> {
    let swap = |from: &str, to: &str| {
        let mut same = true;
        let change = |now: &str| {
            same = now == from;
            same.then(|| to.to_string())
        };
        phai_fw::file::File::default().change(change).map(|_| same)
    };
    match swap(old, new) {
        Ok(true) => {}
        Ok(false) => return Err("มีโปรแกรมอื่นแก้ไฟล์นี้ไปแล้ว ดูรายการแล้วลองใหม่".into()),
        Err(e) => return Err(format!("บันทึกไม่ได้: {e}")),
    }
    if let Err(e) = run("apply") {
        let back = match swap(new, old) {
            // changed since by another program: that one's own apply tells it
            Ok(false) => return Err(format!("ใช้กฎใหม่ไม่ได้ ({e}) และมีโปรแกรมอื่นแก้ไฟล์นี้ต่อไปแล้ว ดูรายการแล้วลองใหม่")),
            r => r.and_then(|_| run("apply")),
        };
        return Err(match back {
            Ok(()) => format!("ใช้กฎใหม่ไม่ได้ ({e}) จึงกลับไปใช้กฎเดิม"),
            Err(b) => format!("ใช้กฎใหม่ไม่ได้ ({e}) และกลับไปใช้กฎเดิมไม่ได้ ({b})"),
        });
    }
    Ok(())
}

#[cfg(not(unix))]
fn apply(_: &str, _: &str) -> Result<(), String> {
    Ok(())
}

impl FwEvents for Fw {
    fn open(&mut self, _sender: &Control) {
        if self.job.is_some() {
            return self.say("กำลังทำอยู่ รอสักครู่");
        }
        if !self.seen.file {
            return self.bring_back();
        }
        let p = match typed(&self.text("port"), self.live.chosen_index("proto").unwrap_or(0), self.live.chosen_index("who").unwrap_or(0), &self.text("what")) {
            Ok(p) => p,
            Err(e) => return self.say(e),
        };
        let new = match with_open(&self.seen.text, &p) {
            Ok(t) => t,
            Err(e) => return self.say(e),
        };
        let who = if p.lan_only { "เฉพาะวงแลนของออฟฟิศ" } else { "ทุกเครือข่าย" };
        self.confirm = None;
        self.change(new, format!("เปิด {} {} ให้{who}แล้ว", proto_word(p.proto), p.port));
        self.shown_row = Some(format!("{}-{}", proto_word(p.proto), p.port));
    }

    fn close(&mut self, _sender: &Control) {
        if self.job.is_some() {
            return self.say("กำลังทำอยู่ รอสักครู่");
        }
        let Some(p) = self.chosen_hand() else { return };
        let id = format!("{}-{}", proto_word(p.proto), p.port);
        if self.confirm.as_deref() != Some(id.as_str()) {
            self.confirm = Some(id);
            self.say(format!("ปิด {} {} แล้วเครื่องอื่นจะเข้าช่องนี้ไม่ได้ กด ยืนยันปิดช่อง", proto_word(p.proto), p.port));
            return self.buttons();
        }
        self.confirm = None;
        match with_closed(&self.seen.text, p.proto, p.port) {
            Ok(t) => self.change(t, format!("ปิด {} {} แล้ว", proto_word(p.proto), p.port)),
            Err(e) => self.say(e),
        }
        self.buttons();
    }
}

impl Program for Fw {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::fw_ui::OWN_SIZE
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
        if id == "ports" {
            self.confirm = None;
            self.say("");
            self.buttons();
        }
    }

    /// The answer taken; the row chosen changed; the file looked at every two seconds.
    fn tick(&mut self) -> bool {
        let mut again = false;
        if let Some(rx) = &self.job {
            if let Ok((r, text)) = rx.try_recv() {
                self.job = None;
                let opened = r.is_ok() && self.shown_row.is_some();
                self.seen.text = text;
                self.seen.file = self.seen.file || r.is_ok();
                self.show();
                if opened {
                    // the new port chosen and shown in the list (its rows are the new file's now)
                    let id = self.shown_row.take();
                    if let Some(l) = self.live.lists.get_mut("ports") {
                        l.chosen = id.and_then(|id| l.rows.iter().position(|r| r.id == id));
                        if let Some(c) = l.chosen {
                            l.top = c.saturating_sub(4);
                        }
                    }
                    self.set_box("port", "");
                    self.set_box("what", "");
                    self.buttons();
                }
                self.shown_row = None;
                match r {
                    Ok(w) | Err(w) => self.say(w),
                }
                again = true;
            }
        }
        let row = self.chosen_row();
        if self.confirm.is_some() && self.confirm != row {
            self.confirm = None;
            self.buttons();
            again = true;
        }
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

    fn wait(f: &mut Fw) {
        // a pause each round: spinning would starve the job's thread on a one-CPU machine
        while f.busy() {
            f.tick();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn choose(f: &mut Fw, id: &str) {
        let i = f.live.lists["ports"].rows.iter().position(|r| r.id == id).unwrap();
        f.live.lists.get_mut("ports").unwrap().chosen = Some(i);
        f.chose("ports", i);
    }

    /// Every port of the CD's file and the roles' has Thai words; by hand, its own.
    /// Every port of the Server CD's own file is said in Thai (5601 was shown by its English comment, 2026-12-23).
    #[test]
    fn the_cds_ports_are_all_in_thai() {
        let text = include_str!("../../../server/iso/overlay/etc/phai/firewall.conf");
        let ports = phai_fw::conf::parse(text).unwrap();
        assert!(ports.len() >= 20, "{}", ports.len());
        for p in &ports {
            let w = purpose(p);
            assert!(w.chars().any(|c| ('\u{0E01}'..='\u{0E5B}').contains(&c)) && w != p.comment.trim(), "{} {w}", p.port);
        }
    }

    #[test]
    fn every_port_says_what_it_is_for() {
        let s = Seen::example();
        let ports = s.ports().unwrap();
        for p in &ports {
            let w = purpose(p);
            assert!(w.chars().any(|c| ('\u{0e00}'..='\u{0e7f}').contains(&c)), "{}: {w}", p.port);
        }
        let r = rows(&ports);
        let hand = r.iter().find(|r| r.id == "TCP-8080").unwrap();
        assert_eq!(hand.words, "โปรแกรมบัญชีของร้าน");
        assert_eq!(hand.more, "TCP 8080 · เฉพาะวงแลนของออฟฟิศ · เปิดเอง");
        assert_eq!(r.iter().find(|r| r.id == "TCP-22").unwrap().more, "TCP 22 · ทุกเครือข่าย · ของระบบ · เฉพาะเมื่อเปิดบริการ phai-ssh");
        assert!(r.iter().find(|r| r.id == "UDP-51820").unwrap().words.contains("ทางเข้าออฟฟิศ"));
        let st = state_words(&s);
        assert!(st.starts_with(&format!("เปิด {} ช่อง", ports.len())) && st.contains("ส่งต่อให้ทางเข้าออฟฟิศ"), "{st}");
    }

    #[test]
    fn what_is_typed_is_checked() {
        assert!(typed("0", 0, 0, "").unwrap_err().contains("1 ถึง 65535"));
        assert!(typed("65536", 0, 0, "").is_err());
        assert!(typed("http", 0, 0, "").is_err());
        assert!(typed("8080", 0, 0, "a # b").unwrap_err().contains("#"));
        assert!(typed("8080", 0, 0, &"ก".repeat(61)).unwrap_err().contains("60"));
        let p = typed(" 8443 ", 1, 1, " เกม ").unwrap();
        assert_eq!((p.proto, p.port, p.lan_only, p.comment.as_str()), (UDP, 8443, false, "[by hand] เกม"));
        // open already: either way it was opened
        let s = Seen::example();
        assert!(with_open(&s.text, &typed("22", 0, 0, "").unwrap()).unwrap_err().contains("เปิดอยู่แล้ว"));
        assert!(with_open(&s.text, &typed("22", 1, 0, "").unwrap()).is_ok(), "UDP 22 is another port");
    }

    /// A line added and taken away again leaves the file byte for byte as it was; the system's are refused.
    #[test]
    fn opened_and_closed_leaves_the_rest() {
        let s = Seen::example();
        let p = typed("9000", 0, 0, "กล้องวงจรปิด").unwrap();
        let opened = with_open(&s.text, &p).unwrap();
        assert!(opened.ends_with("lan tcp 9000 [by hand] กล้องวงจรปิด\n"));
        let back = phai_fw::conf::parse(&opened).unwrap();
        assert!(back.iter().any(|q| q.port == 9000 && q.lan_only && q.comment.starts_with(HAND)), "phai-fw reads it");
        assert_eq!(phai_fw::conf::links(&opened).unwrap(), phai_fw::conf::links(&s.text).unwrap(), "the VPN's lines kept");
        assert_eq!(with_closed(&opened, TCP, 9000).unwrap(), s.text);
        assert!(with_closed(&s.text, TCP, 22).unwrap_err().contains("ของระบบ"));
        assert!(with_closed(&s.text, TCP, 9000).unwrap_err().contains("ไม่ได้เปิด"));
        // a file without its last new line
        let t = "tcp 22 SSH";
        assert!(with_open("tcp 22 SSH\ntcp 80", &p).is_err(), "cut within its port: a new line would finish it");
        assert_eq!(with_open(t, &p).unwrap(), "tcp 22 SSH\nlan tcp 9000 [by hand] กล้องวงจรปิด\n");
        // the limit
        let many: String = (0..MOST_BY_HAND).map(|i| format!("tcp {} {HAND}\n", 10_000 + i)).collect();
        assert!(with_open(&many, &p).unwrap_err().contains("ไม่เกิน"));
    }

    /// On a Phai Server, as root (`--ignored`): the window opens TCP 9000 to the office's networks,
    /// the kernel's rules take it, and closing it leaves firewall.conf byte for byte as it was.
    #[cfg(unix)]
    #[test]
    #[ignore]
    fn on_the_machine() {
        let rules = || String::from_utf8_lossy(&std::process::Command::new("nft").args(["list", "ruleset"]).output().unwrap().stdout).into_owned();
        let before = Seen::read();
        assert!(!rules().contains("dport 9000"), "9000 closed first");
        let mut f = Fw::new(before.clone(), true);
        let (open, close) = (FORM.get("open").unwrap(), FORM.get("close").unwrap());
        f.typing("9000", "ลองจากหน้าต่าง");
        f.clicked(open);
        wait(&mut f);
        assert_eq!(f.live.text["said"], "เปิด TCP 9000 ให้เฉพาะวงแลนของออฟฟิศแล้ว");
        assert!(Seen::read().text.contains("lan tcp 9000 [by hand] ลองจากหน้าต่าง"));
        let r = rules();
        let line = r.lines().find(|l| l.contains("dport 9000")).expect("the kernel has 9000");
        println!("kernel: {}", line.trim());
        f.clicked(close);
        f.clicked(close);
        wait(&mut f);
        assert_eq!(f.live.text["said"], "ปิด TCP 9000 แล้ว");
        assert_eq!(Seen::read(), before, "the file as it was");
        assert!(!rules().contains("dport 9000"), "the kernel closed it");
    }

    /// On a Phai Server, with a phai-fw first in PATH that refuses any file naming 9000
    /// (`--ignored`): the old file is put back and applied, and the window says so.
    #[cfg(unix)]
    #[test]
    #[ignore]
    fn refused_puts_back() {
        let before = Seen::read();
        let mut f = Fw::new(before.clone(), true);
        f.typing("9000", "");
        f.clicked(FORM.get("open").unwrap());
        wait(&mut f);
        assert!(f.live.text["said"].contains("จึงกลับไปใช้กฎเดิม"), "{}", f.live.text["said"]);
        assert_eq!(Seen::read(), before);
        assert_eq!(f.seen, before);
    }

    /// The window: open a port, then close it with a second press; the system's cannot be closed.
    #[test]
    fn the_window() {
        let mut f = Fw::new(Seen::example(), false);
        let (open, close) = (FORM.get("open").unwrap(), FORM.get("close").unwrap());
        assert!(f.live.off.contains("close"), "nothing chosen");
        choose(&mut f, "TCP-22");
        assert!(f.live.off.contains("close"));
        assert_eq!(f.live.text["close_hint"], "ช่องของระบบปิดได้ด้วยการปิดบริการนั้น");
        f.typing("abc", "");
        f.clicked(open);
        assert!(f.job.is_none() && f.live.text["said"].contains("1 ถึง 65535"));
        f.typing("9000", "กล้องวงจรปิด");
        f.clicked(open);
        wait(&mut f);
        assert_eq!(f.live.text["said"], "เปิด TCP 9000 ให้เฉพาะวงแลนของออฟฟิศแล้ว");
        assert_eq!(f.chosen_row().as_deref(), Some("TCP-9000"), "the new port chosen");
        assert!(f.text("port").is_empty(), "the boxes emptied");
        assert!(!f.live.off.contains("close"));
        f.clicked(close);
        assert!(f.job.is_none() && f.live.text["close"] == "ยืนยันปิดช่อง");
        f.clicked(close);
        wait(&mut f);
        assert_eq!(f.live.text["said"], "ปิด TCP 9000 แล้ว");
        assert_eq!(f.seen.text, Seen::example().text);
        // a file phai-fw cannot read: shown, nothing changed from here
        let broken = Fw::new(Seen { text: "tcp eighty x\n".into(), file: true, unread: None }, false);
        assert!(broken.live.text["state"].starts_with("อ่านไฟล์"));
        assert!(broken.live.off.contains("open"));
        let unread = Fw::new(Seen { file: true, unread: Some("denied".into()), ..Seen::default() }, false);
        assert!(unread.live.text["state"].contains("denied") && unread.live.off.contains("open"), "never the default in its place");
    }

    /// No file: every port closed, said, nothing to open one by one; one press brings the system's back.
    #[test]
    fn no_file_is_all_closed_and_brought_back() {
        let mut f = Fw::new(Seen::default(), false);
        assert!(f.live.text["state"].contains("ปิดหมด") && f.live.lists["ports"].rows.is_empty());
        assert!(f.live.off.contains("port") && !f.live.off.contains("open"));
        assert_eq!(f.live.text["open"], "คืนค่าเริ่มต้น");
        f.clicked(FORM.get("open").unwrap());
        wait(&mut f);
        assert_eq!((f.seen.file, f.seen.text.as_str()), (true, phai_fw::conf::DEFAULT));
        assert_eq!(f.live.text["open"], "เปิดช่อง");
        assert!(!f.live.off.contains("port") && !f.live.lists["ports"].rows.is_empty());
    }
}
