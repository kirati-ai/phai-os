//! การเข้าดูแลเครื่องทาง SSH (`/phai/ssh`; docs/ssh-access.md): the same work as แผงควบคุม › ระบบ's page on
//! the screen, through phaid's `ssh-*`. The page is the form ssh.phf, designed in Phai Studio, written as
//! plain HTML by phai_surface::html (ssh_ui.rs is Studio's); this file says what its buttons do.
//!
//! The rule of both editions (docs/security.md 4 ข้อ 10): turning it off and removing a key only close the
//! door and ask nothing more of a signed-in administrator; turning it on, adding a key and making one let
//! someone in and ask the person's own password once, remembered 15 minutes for the session (lib.rs).
//! What a POST may press is what the page shows: turning on is not there while it is on, and so on.

use crate::ssh_ui::{self, SshEvents, FORM};
use phai_json::Value;
use phai_surface::{html, Control, Live, Row};

/// What a POST asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Page,
    On,
    Off,
    /// The key of this fingerprint taken out.
    Remove(String),
    /// A public key's line pasted.
    Add(String),
    /// A key made onto this drive (a mount point), sealed with this passphrase.
    Make { drive: String, passphrase: String },
    /// The person's password alone, for the next 15 minutes.
    Confirm,
    /// Something the page says to the person (a box left empty, passphrases not the same).
    Tell(String),
}

impl Asked {
    /// It lets someone in: the password is asked (or was, in the last 15 minutes).
    pub fn lets_in(&self) -> bool {
        matches!(self, Asked::On | Asked::Add(_) | Asked::Make { .. } | Asked::Confirm)
    }

    /// phaid's command and its arguments (besides `login`).
    pub fn command(&self) -> Option<(&'static str, Vec<(String, Value)>)> {
        Some(match self {
            Asked::On => ("ssh-on", vec![]),
            Asked::Off => ("ssh-off", vec![]),
            Asked::Remove(fp) => ("ssh-key-remove", vec![("fingerprint".into(), Value::from(fp.as_str()))]),
            Asked::Add(t) => ("ssh-key-add", vec![("text".into(), Value::from(t.as_str()))]),
            Asked::Make { drive, passphrase } => ("ssh-key-make", vec![("to".into(), Value::from(drive.as_str())), ("passphrase".into(), Value::from(passphrase.as_str()))]),
            Asked::Page | Asked::Tell(_) | Asked::Confirm => return None,
        })
    }
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).and_then(Value::as_array).unwrap_or(&[])
}

/// The form showing `state` (phaid's `ssh-state`; None: it did not answer); `ask_password`: the box for
/// the person's password is shown.
fn live(state: Option<&Value>, ask_password: bool, said: Option<(bool, &str)>) -> Live {
    let mut l = FORM.live();
    let Some(v) = state else {
        for id in ["host", "turn_on", "turn_off", "sec_keys", "keys", "remove", "sec_add", "pub_text", "add", "sec_make", "drive", "phrase", "phrase2", "make", "sec_you", "password", "confirm", "sec_switch"] {
            l.hidden.insert(id.into());
        }
        l.set_text("state", "ยังอ่านสถานะ SSH ไม่ได้ ลองเปิดหน้านี้อีกครั้ง");
        return l;
    };
    let on = v.get("on").and_then(Value::as_bool).unwrap_or(false);
    let password = v.get("password").and_then(Value::as_bool).unwrap_or(false);
    l.set_text("state", if on && password { "เปิดอยู่ เข้าได้ด้วยกุญแจหรือรหัสผ่าน พอร์ต 22 เปิด" } else if on { "เปิดอยู่ เข้าได้ด้วยกุญแจเท่านั้น พอร์ต 22 เปิด" } else { "ปิดอยู่ ไม่มีใครเข้าเครื่องนี้ทาง SSH ได้" });
    let host = s(v, "host");
    l.set_text("host", if host.is_empty() { "ลายนิ้วมือของเครื่อง: จะมีเมื่อเปิดครั้งแรก".to_string() } else { format!("ลายนิ้วมือของเครื่อง: {host}") });
    l.hidden.insert(if on { "turn_on" } else { "turn_off" }.into());
    let keys = list(v, "keys");
    let max = v.get("max").and_then(Value::as_u64).unwrap_or(16);
    l.set_text("sec_keys", format!("กุญแจที่เข้าเครื่องได้ ({} จาก {max})", keys.len()));
    let rows = keys
        .iter()
        .map(|k| {
            let (fp, name, kind) = (s(k, "fingerprint"), s(k, "name"), s(k, "kind_words"));
            let words = if name.is_empty() { kind.to_string() } else { format!("{name} · {kind}") };
            Row::new(fp, &words).more(fp).icon("key")
        })
        .collect();
    l.lists.entry("keys".into()).or_default().rows = rows;
    if keys.is_empty() {
        l.hidden.insert("remove".into());
    }
    let drives: Vec<String> = list(v, "drives").iter().filter_map(|d| d.as_str().map(str::to_string)).collect();
    if drives.is_empty() {
        for id in ["drive", "phrase", "phrase2", "make"] {
            l.hidden.insert(id.into());
        }
        l.set_text("sec_make", "ไม่บังคับ: เสียบ USB แล้วเปิดหน้านี้ใหม่ เพื่อสร้างกุญแจใหม่");
    } else {
        l.set_items("drive", drives);
        l.choose("drive", Some(0));
    }
    if !ask_password {
        l.hidden.insert("sec_you".into());
        l.hidden.insert("password".into());
        l.hidden.insert("confirm".into());
    }
    match said {
        Some((_, words)) => l.set_text("note", words),
        None => {
            l.hidden.insert("note".into());
        }
    }
    l
}

/// The page's body.
pub fn body(state: Option<&Value>, ask_password: bool, said: Option<(bool, &str)>) -> String {
    body_keeping(state, ask_password, said, "")
}

/// The same with the public key pasted before still in its box: a password missing or wrong asks for the password
/// alone, not the key again (2026-12-23, the first real machine). Only what looks like a public key is written back.
pub fn body_keeping(state: Option<&Value>, ask_password: bool, said: Option<(bool, &str)>, pasted: &str) -> String {
    let mut l = live(state, ask_password, said);
    if ["ssh-", "ecdsa-"].iter().any(|k| pasted.starts_with(k)) && pasted.len() <= 16 * 1024 {
        l.edits.insert("pub_text".into(), phai_surface::edit::Edit::new(pasted));
    }
    html::page_with_icons(&FORM, &l, "/phai/ssh", &[], |n| crate::icons::icon(n, 20))
}

/// A button of the page, as Studio's events name it.
#[derive(Clone, Copy)]
enum Pressed {
    On,
    Off,
    Remove,
    Add,
    Make,
    Confirm,
}

struct Step {
    then: Option<Pressed>,
}

impl SshEvents for Step {
    fn confirm(&mut self, _: &Control) {
        self.then = Some(Pressed::Confirm);
    }
    fn turn_on(&mut self, _: &Control) {
        self.then = Some(Pressed::On);
    }
    fn turn_off(&mut self, _: &Control) {
        self.then = Some(Pressed::Off);
    }
    fn remove(&mut self, _: &Control) {
        self.then = Some(Pressed::Remove);
    }
    fn add(&mut self, _: &Control) {
        self.then = Some(Pressed::Add);
    }
    fn make(&mut self, _: &Control) {
        self.then = Some(Pressed::Make);
    }
}

/// A POST of the page read against the page as it is now (`state`): what it asks, and the person's
/// password and the public key pasted, when typed (empty when not).
pub fn asked(raw: &str, state: Option<&Value>, ask_password: bool) -> (Asked, String, String) {
    let mut l = live(state, ask_password, None);
    let Some(c) = html::post(&FORM, &mut l, raw) else { return (Asked::Page, String::new(), String::new()) };
    let mut step = Step { then: None };
    ssh_ui::clicked(&mut step, c);
    let typed = |id: &str| l.edits.get(id).map(|e| e.text.clone()).unwrap_or_default();
    let password = typed("password");
    let a = match step.then {
        Some(Pressed::On) => Asked::On,
        Some(Pressed::Off) => Asked::Off,
        Some(Pressed::Confirm) => Asked::Confirm,
        Some(Pressed::Remove) => match l.chosen("keys") {
            Some(r) => Asked::Remove(r.id.clone()),
            None => Asked::Tell("เลือกกุญแจที่จะเอาออกก่อน".into()),
        },
        Some(Pressed::Add) => match typed("pub_text").trim() {
            "" => Asked::Tell("วางบรรทัดกุญแจสาธารณะของผู้ช่วยก่อน".into()),
            t => Asked::Add(t.to_string()),
        },
        Some(Pressed::Make) => {
            let (p1, p2) = (typed("phrase"), typed("phrase2"));
            let drive = l.combos.get("drive").and_then(|c| c.chosen_item().map(str::to_string));
            if p1.chars().count() < phai_ssh_min() {
                Asked::Tell("รหัสผ่านของกุญแจต้องยาวอย่างน้อย 8 ตัว".into())
            } else if p1 != p2 {
                Asked::Tell("รหัสผ่านของกุญแจสองช่องไม่ตรงกัน".into())
            } else if !password.is_empty() && p1 == password {
                Asked::Tell("ตั้งรหัสผ่านของกุญแจให้ต่างจากรหัสผ่านของคุณ".into())
            } else {
                match drive {
                    Some(d) => Asked::Make { drive: d, passphrase: p1 },
                    None => Asked::Tell("ไม่พบ USB เสียบ USB แล้วลองอีกครั้ง".into()),
                }
            }
        }
        None => Asked::Page,
    };
    (a, password, typed("pub_text"))
}

/// The key's passphrase's least length (phai_ssh::access::PASSPHRASE_MIN, which phaid checks again).
fn phai_ssh_min() -> usize {
    8
}

/// What the person is told after phaid did it (`done`: its answer).
pub fn said(a: &Asked, done: &Value) -> String {
    match a {
        Asked::On => "เปิดแล้ว ผู้ช่วยตรวจลายนิ้วมือของเครื่องให้ตรงก่อนเข้าครั้งแรก".into(),
        Asked::Off => "ปิดแล้ว พอร์ต 22 ปิด".into(),
        Asked::Remove(_) => format!("เอาออกแล้ว {} {}", s(done, "name"), s(done, "fingerprint")),
        Asked::Add(_) => format!("เพิ่มแล้ว {} {}", s(done, "name"), s(done, "fingerprint")),
        Asked::Make { .. } => format!("สร้างแล้ว {} บันทึกลง {} ส่ง USB ให้ผู้ช่วย และบอกรหัสผ่านของกุญแจแยกกัน", s(done, "fingerprint"), s(done, "private")),
        Asked::Confirm | Asked::Page | Asked::Tell(_) => String::new(),
    }
}

/// phaid's refusal (`refused (English) | Thai`) in Thai.
pub fn refusal(e: &str) -> String {
    e.split_once(" | ").map(|(_, th)| th.to_string()).unwrap_or_else(|| "ทำไม่สำเร็จ ดูรายละเอียดได้ใน /var/log/phaid.log".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(on: bool) -> Value {
        phai_json::parse(&format!(
            r#"{{"on":{on},"here":true,"host":"SHA256:h","keys":[{{"kind":"ssh-ed25519","kind_words":"Ed25519","name":"ช่าง","fingerprint":"SHA256:aa","works":true}}],"max":16,"drives":["/media/usb"],"pubs":[]}}"#
        ))
        .unwrap()
    }

    #[test]
    fn the_page_presses_only_what_it_shows() {
        let off = state(false);
        let b = body(Some(&off), true, None);
        assert!(b.contains("value=\"turn_on\"") && !b.contains("value=\"turn_off\""));
        assert!(b.contains("SHA256:h") && b.contains("SHA256:aa") && b.contains("(1 จาก 16)"));
        assert!(b.contains("name=\"password\"") && !b.contains("<script"));
        assert_eq!(asked("button=turn_on&password=x", Some(&off), true), (Asked::On, "x".into(), String::new()));
        assert_eq!(asked("button=turn_off", Some(&off), true).0, Asked::Page, "off is not on the page while it is off");
        let on = state(true);
        assert_eq!(asked("button=turn_off", Some(&on), false).0, Asked::Off);
        assert!(!Asked::Off.lets_in() && !Asked::Remove("x".into()).lets_in() && Asked::On.lets_in());
        // remembered: no box for the password
        assert!(!body(Some(&on), false, None).contains("name=\"password\""));
        assert_eq!(asked("button=remove&keys=SHA256%3Aaa", Some(&on), false).0, Asked::Remove("SHA256:aa".into()));
        assert_eq!(asked("button=remove&keys=SHA256%3Anone", Some(&on), false).0, Asked::Tell("เลือกกุญแจที่จะเอาออกก่อน".into()));
        assert!(matches!(asked("button=add&pub_text=", Some(&on), false).0, Asked::Tell(_)));
        assert_eq!(asked("button=add&pub_text=ssh-ed25519+AAAA+x", Some(&on), false).0, Asked::Add("ssh-ed25519 AAAA x".into()));
        assert!(matches!(asked("button=make&drive=0&phrase=short&phrase2=short", Some(&on), false).0, Asked::Tell(t) if t.contains("8 ตัว")));
        assert!(matches!(asked("button=make&drive=0&phrase=long-enough&phrase2=other-one", Some(&on), false).0, Asked::Tell(t) if t.contains("ไม่ตรงกัน")));
        assert!(matches!(asked("button=make&drive=0&phrase=same-as-mine&phrase2=same-as-mine&password=same-as-mine", Some(&on), true).0, Asked::Tell(t) if t.contains("ต่างจาก")));
        assert_eq!(asked("button=make&drive=0&phrase=long-enough&phrase2=long-enough", Some(&on), false).0, Asked::Make { drive: "/media/usb".into(), passphrase: "long-enough".into() });
        // phaid did not answer: nothing to press
        assert_eq!(asked("button=turn_on", None, true).0, Asked::Page);
        assert_eq!(refusal("refused (Wrong password) | รหัสผ่านไม่ถูก"), "รหัสผ่านไม่ถูก");
    }
}
