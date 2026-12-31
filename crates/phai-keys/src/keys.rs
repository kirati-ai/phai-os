//! Keys: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in keys_ui.rs, which Phai Studio writes from keys.phf.
//!
//! กุญแจของฉัน: the person's Ed25519 pair (store::make), its fingerprint and public line, คัดลอก to
//! the clipboard. กุญแจที่เข้าเครื่องนี้ได้: ~/.ssh/authorized_keys listed (name, kind, fingerprint,
//! whether phai-ssh lets it in), เพิ่มกุญแจ (pasted, checked, a name asked when it has none) and
//! เอาออก (asked first). As root (phai-display opens it so after the owner's password, from
//! จัดการเซิร์ฟเวอร์ and the program panel): root's keys, said so at the top.

use crate::keys_ui::{clicked, KeysEvents, FORM};
use crate::store;
use phai_ui::drawn::Program;
use phai_surface::{Column, Control, Dialog, Form, List, Live, Row, View};
use std::path::PathBuf;

/// What a dialog that is open asks.
#[derive(Debug, Clone, PartialEq)]
enum Ask {
    /// The pasted key.
    Paste,
    /// A name for this pasted key, which has none.
    Name(String),
    /// Take line N away.
    Remove(usize),
    /// Only to read.
    Nothing,
}

pub struct Keys {
    live: Live,
    /// The home whose keys these are.
    home: PathBuf,
    /// Who logs in with them (the login), and whether that is root.
    login: String,
    root: bool,
    /// The machine's name, for a new key's comment (login@host).
    host: String,
    keys: Vec<store::Key>,
    ask: Option<Ask>,
    copy: Option<String>,
}

impl Keys {
    pub fn open(home: PathBuf, login: &str, host: &str) -> Keys {
        let mut live = Live::default();
        live.css = crate::keys_ui::sheet();
        let mut k = Keys { live, home, root: login == "root", login: login.to_string(), host: host.to_string(), keys: vec![], ask: None, copy: None };
        k.fill();
        k
    }

    /// Every part of the window from the disk as it is now.
    fn fill(&mut self) {
        if self.root {
            self.live.set_text("mine_title", "กุญแจของผู้ดูแลเครื่อง (root)");
        }
        match store::own_key(&self.home) {
            Some((line, fp)) => {
                self.live.set_text("v_mine", fp);
                // the same line as a QR code (version 5-6 for an Ed25519 line; a longer one has none)
                match phai_qr::encode(line.as_bytes(), phai_qr::Level::L) {
                    Ok(code) => {
                        let (side, rgba) = code.to_rgba(4);
                        self.live.set_image("qr", side, side, rgba);
                    }
                    Err(_) => self.live.clear_image("qr"),
                }
                self.live.set_text("v_public", line);
                // one in the place of the other: สร้างกุญแจ until there is one, then คัดลอก
                self.live.hidden.insert("make".into());
                self.live.hidden.remove("copy");
            }
            None => {
                self.live.set_text("v_mine", "ยังไม่มีกุญแจ");
                self.live.clear_image("qr");
                self.live.set_text("v_public", "กด สร้างกุญแจ ไผ่สร้างให้ทันที (Ed25519)");
                self.live.hidden.remove("make");
                self.live.hidden.insert("copy".into());
            }
        }
        let who = if self.root { "ผู้ดูแลเครื่อง (root)".to_string() } else { self.login.clone() };
        self.live.set_text("allowed_note", format!("คนที่ถือกุญแจส่วนตัวคู่กับกุญแจเหล่านี้ เข้าเครื่องนี้ทาง SSH ในชื่อ {who} ได้โดยไม่ต้องใช้รหัสผ่าน เพิ่มเฉพาะกุญแจของคนที่ไว้ใจ"));
        self.keys = store::list(&store::read_allowed(&self.home));
        let rows = self
            .keys
            .iter()
            .map(|k| {
                let name = if k.name.is_empty() { "(ไม่มีชื่อ)".to_string() } else { k.name.clone() };
                let kind = if k.works { store::kind_words(&k.kind).to_string() } else { format!("{} (ไผ่ไม่ใช้)", store::kind_words(&k.kind)) };
                Row::new(k.line.to_string(), name).cells([kind, k.fingerprint.clone()])
            })
            .collect();
        let mut l = List::new(rows);
        l.view = View::Details;
        l.columns = vec![Column::new("ชื่อ", 0), Column::new("ชนิด", 90), Column::new("ลายนิ้วมือ", 400)];
        let chosen = self.live.lists.get("allowed").and_then(|l| l.chosen).filter(|&i| i < self.keys.len());
        l.chosen = chosen;
        self.live.lists.insert("allowed".into(), l);
        self.quiet();
    }

    /// สร้างกุญแจ, as its button does.
    pub fn make_now(&mut self) {
        KeysEvents::make(self, &FORM.controls[0]);
    }

    /// เอาออก only with a key chosen.
    fn quiet(&mut self) {
        if self.live.lists.get("allowed").and_then(|l| l.chosen).is_some() {
            self.live.off.remove("remove");
        } else {
            self.live.off.insert("remove".into());
        }
    }

    fn say(&mut self, title: &str, words: &str) {
        self.ask = Some(Ask::Nothing);
        self.live.dialog = Some(Dialog::alert(title, words, "ตกลง"));
    }

    /// The pasted key added under `name`, written, the list read again.
    fn add_key(&mut self, pasted: &str, name: &str) {
        let text = store::read_allowed(&self.home);
        match store::add(&text, pasted, name) {
            Ok(new) => match store::write_allowed(&self.home, &new) {
                Ok(()) => self.fill(),
                Err(e) => self.say("เพิ่มกุญแจไม่ได้", &phai_sys::words::io(&e)),
            },
            Err(why) => self.say("เพิ่มกุญแจไม่ได้", why),
        }
    }
}

impl KeysEvents for Keys {
    fn make(&mut self, _sender: &Control) {
        let comment = format!("{}@{}", self.login, self.host);
        let seed = phai_sys::random::bytes::<32>();
        let check = u32::from_le_bytes(phai_sys::random::bytes::<4>());
        match store::make(&self.home, &comment, seed, check) {
            Ok(_) => self.fill(),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                self.fill();
                self.say("มีกุญแจอยู่แล้ว", "เครื่องนี้มีกุญแจของคุณอยู่แล้ว ไผ่ไม่สร้างทับ เพราะเครื่องอื่นที่รู้จักกุญแจเดิมจะเข้าไม่ได้");
            }
            Err(e) => self.say("สร้างกุญแจไม่ได้", &phai_sys::words::io(&e)),
        }
    }

    fn copy(&mut self, _sender: &Control) {
        if let Some((line, _)) = store::own_key(&self.home) {
            self.copy = Some(line);
            self.live.set_text("v_public", "คัดลอกแล้ว วางในข้อความหรืออีเมลถึงเจ้าของเครื่องที่จะเข้าได้เลย");
        }
    }

    fn add(&mut self, _sender: &Control) {
        self.ask = Some(Ask::Paste);
        self.live.dialog = Some(Dialog::prompt("เพิ่มกุญแจ", "วางกุญแจสาธารณะ บรรทัดที่ขึ้นต้นด้วย ssh-ed25519 หรือ ssh-rsa", "", "ยกเลิก", "เพิ่ม"));
    }

    fn remove(&mut self, _sender: &Control) {
        let Some(i) = self.live.lists.get("allowed").and_then(|l| l.chosen) else { return };
        let Some(k) = self.keys.get(i).cloned() else { return };
        let name = if k.name.is_empty() { k.fingerprint.clone() } else { k.name.clone() };
        self.ask = Some(Ask::Remove(k.line));
        self.live.dialog = Some(Dialog::confirm("เอากุญแจออก", &format!("เอา “{name}” ออก คนที่ถือกุญแจนี้จะเข้าเครื่องนี้ไม่ได้อีก"), "ยกเลิก", "เอาออก"));
    }
}

impl Program for Keys {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::keys_ui::OWN_SIZE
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
    fn chose(&mut self, _id: &str, _i: usize) {
        self.quiet();
    }
    fn clipboard_out(&mut self) -> Option<String> {
        self.copy.take()
    }
    fn dialog(&mut self, id: &str, typed: Option<String>) {
        let Some(ask) = self.ask.take() else { return };
        if id != "ok" {
            return;
        }
        match ask {
            Ask::Paste => {
                let pasted = typed.unwrap_or_default();
                match store::check(&pasted) {
                    // a key with no name: one is asked for, so the list says whose it is
                    Ok((_, _, own)) if own.trim().is_empty() => {
                        self.ask = Some(Ask::Name(pasted));
                        self.live.dialog = Some(Dialog::prompt("ตั้งชื่อกุญแจ", "กุญแจนี้ของใคร หรือของเครื่องไหน เช่น โน้ตบุ๊กของสมชาย", "", "ยกเลิก", "เพิ่ม"));
                    }
                    Ok(_) => self.add_key(&pasted, ""),
                    Err(why) => self.say("เพิ่มกุญแจไม่ได้", why),
                }
            }
            Ask::Name(pasted) => self.add_key(&pasted, typed.as_deref().unwrap_or("")),
            Ask::Remove(line) => {
                let text = store::remove(&store::read_allowed(&self.home), line);
                match store::write_allowed(&self.home, &text) {
                    Ok(()) => {
                        if let Some(l) = self.live.lists.get_mut("allowed") {
                            l.chosen = None;
                        }
                        self.fill();
                    }
                    Err(e) => self.say("เอาออกไม่ได้", &phai_sys::words::io(&e)),
                }
            }
            Ask::Nothing => {}
        }
    }
    fn title(&self) -> Option<String> {
        Some(if self.root { "กุญแจ SSH ไผ่ · ผู้ดูแลเครื่อง".into() } else { "กุญแจ SSH ไผ่ · Phai SSH Keys".into() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_ssh::keys::{base64_encode, HostKey};

    #[test]
    fn made_copied_added_and_taken_away() {
        let home = std::env::temp_dir().join(format!("phai-keys-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let mut k = Keys::open(home.clone(), "tester", "phai");
        assert_eq!(k.live.text["v_mine"], "ยังไม่มีกุญแจ");
        assert!(!k.live.images.contains_key("qr"));
        assert!(k.live.hidden.contains("copy") && k.live.off.contains("remove"));
        k.make(&FORM.controls[0]);
        assert!(k.live.text["v_mine"].starts_with("SHA256:"));
        assert!(k.live.hidden.contains("make") && !k.live.hidden.contains("copy"), "made: no second one, คัดลอก in its place");
        assert!(k.live.images["qr"].w >= 37, "its QR code");
        k.copy(&FORM.controls[0]);
        assert!(k.clipboard_out().unwrap().ends_with(" tester@phai"));
        assert_eq!(k.clipboard_out(), None, "copied once");
        // a key pasted with no name: its name asked, then listed
        let key = format!("ssh-ed25519 {}", base64_encode(&HostKey::from_seed([5u8; 32]).blob()));
        k.add(&FORM.controls[0]);
        k.dialog("ok", Some(key.clone()));
        assert!(matches!(k.ask, Some(Ask::Name(_))));
        k.dialog("ok", Some("โน้ตบุ๊กของสมชาย".into()));
        assert_eq!(k.live.lists["allowed"].rows[0].words, "โน้ตบุ๊กของสมชาย");
        // the same again: refused, said why
        k.add(&FORM.controls[0]);
        k.dialog("ok", Some(format!("{key} again")));
        assert_eq!(k.live.dialog.as_ref().unwrap().message, "มีกุญแจนี้อยู่แล้ว");
        k.dialog("ok", None);
        // taken away after asking
        k.live.lists.get_mut("allowed").unwrap().chosen = Some(0);
        k.chose("allowed", 0);
        assert!(!k.live.off.contains("remove"));
        k.remove(&FORM.controls[0]);
        k.dialog("ok", None);
        assert!(k.live.lists["allowed"].rows.is_empty());
        assert!(k.live.off.contains("remove"));
        std::fs::remove_dir_all(&home).unwrap();
    }
}
