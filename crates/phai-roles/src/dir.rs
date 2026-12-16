//! **ไดเรกทอรีไผ่ · Phai Directory** (`phai-roles dir`): the office's people, groups, policies and
//! shared folders' rights on the Server's screen. It is the admin pages' form people.phf
//! (`/phai/people`, phai-admin), the same form and the same reading of its buttons
//! (`phai_admin::people::act`), shown in a window that scrolls as the page does in a browser
//! (Phai Studio's `Live::scroll_form`): one form for the window and the web, mended in one place.
//!
//! Every change goes to phaid's directory (`dir-change`, by "phai-roles dir"), which checks it, keeps
//! it, and makes the system follow (the Linux accounts, the shared folders' sign-in); the window then
//! reads the directory again (`dir-show`). A delete is asked twice: the first press says what goes
//! with it (the groups and rights that hold the person), the second deletes. On Windows and in tests
//! the directory is phai-directory's own, in memory, changed by the same `apply` phaid uses.

use phai_admin::people::{self, Asked};
use phai_admin::people_ui::FORM;
use phai_json::Value;
use phai_surface::scrollform::ScrollForm;
use phai_surface::{Control, Form, Live};
use phai_ui::drawn::Program;

/// Who phaid's log says changed it.
const BY: &str = "phai-roles dir";

/// Where the directory is: phaid's, or one in memory (Windows, tests).
enum Store {
    #[cfg_attr(not(unix), allow(dead_code))]
    Phaid,
    Here(Box<phai_directory::Directory>),
}

pub struct Dir {
    live: Live,
    dir: Value,
    store: Store,
    /// A delete asked once: its op and keys, done when the same is asked again.
    confirm: Option<Vec<(String, String)>>,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// An office for pictures and tests: two groups, three people (one closed), a shared folder with
/// rights, a policy; made by the same changes the window sends.
pub fn example() -> phai_directory::Directory {
    let mut d = phai_directory::Directory::new();
    for c in [
        r#"{"op":"add-person","login":"somchai","display":"สมชาย ใจดี","password":"รหัสผ่านยาวพอ"}"#,
        r#"{"op":"add-person","login":"suda","display":"สุดา รักงาน","password":"รหัสผ่านยาวพอ"}"#,
        r#"{"op":"add-person","login":"wichai","display":"วิชัย มั่นคง","password":"รหัสผ่านยาวพอ"}"#,
        r#"{"op":"set-person","login":"wichai","enabled":false}"#,
        r#"{"op":"add-group","name":"sales","display":"ฝ่ายขาย"}"#,
        r#"{"op":"add-group","name":"acct","display":"ฝ่ายบัญชี"}"#,
        r#"{"op":"add-member","group":"admins","member":"somchai"}"#,
        r#"{"op":"add-member","group":"sales","member":"suda"}"#,
        r#"{"op":"add-member","group":"acct","member":"somchai"}"#,
        r#"{"op":"add-share","name":"sales","display":"งานขาย"}"#,
        r#"{"op":"grant","share":"sales","path":"","who":"sales","level":"read-write"}"#,
        r#"{"op":"grant","share":"sales","path":"ราคา","who":"*","level":"read"}"#,
        r#"{"op":"set-policy","who":"*","password_min":12,"lock_minutes":15}"#,
    ] {
        let v = phai_json::parse(c).expect("the example's change");
        let c = phai_directory::change_from_value(&v, &|p| format!("hash:{}", p.len())).expect("the example's change");
        d.apply(&c, 0).expect("the example applies");
    }
    d
}

impl Dir {
    /// The window over phaid's directory (Phai Server).
    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn phaid() -> Dir {
        Dir::with(Store::Phaid)
    }

    /// The window over a directory in memory (pictures on Windows, tests).
    pub fn here(d: phai_directory::Directory) -> Dir {
        Dir::with(Store::Here(Box::new(d)))
    }

    fn with(store: Store) -> Dir {
        let mut w = Dir { live: Live::default(), dir: Value::Null, store, confirm: None };
        match w.read() {
            Ok(d) => w.dir = d,
            Err(e) => {
                w.fill();
                return w.said(false, format!("อ่านข้อมูลผู้ใช้และกลุ่มไม่ได้: {e}"));
            }
        }
        w.fill();
        w
    }

    fn said(mut self, good: bool, words: String) -> Dir {
        self.say(good, &words);
        self
    }

    /// The directory as phaid shows it (`dir-show`).
    fn read(&self) -> Result<Value, String> {
        match &self.store {
            Store::Phaid => ask("dir-show", vec![]),
            Store::Here(d) => Ok(phai_directory::shown(d, now())),
        }
    }

    /// One change (the page's JSON) kept: phaid's answer, or its Thai reason.
    fn change(&mut self, json: &str) -> Result<(), String> {
        match &mut self.store {
            Store::Phaid => ask("dir-change", vec![("change", json), ("by", BY)]).map(|_| ()).map_err(|e| e.split_once(" | ").map(|(_, th)| th.to_string()).unwrap_or(e)),
            Store::Here(d) => {
                let v = phai_json::parse(json).map_err(|e| e.to_string())?;
                if let (Some("add-person" | "set-password"), Some(login), Some(pw)) = (v.get("op").and_then(Value::as_str), v.get("login").and_then(Value::as_str), v.get("password").and_then(Value::as_str)) {
                    d.password_ok(login, pw).map_err(|e| e.thai())?;
                }
                let c = phai_directory::change_from_value(&v, &|p| format!("hash:{}", p.len()))?;
                d.apply(&c, now()).map_err(|e| e.thai())
            }
        }
    }

    /// The form filled again from the directory, kept scrolled where it was.
    fn fill(&mut self) {
        let at = self.live.scroll_form;
        self.live = if matches!(self.dir, Value::Null) { FORM.live() } else { people::filled(&self.dir) };
        self.live.css = phai_admin::people_ui::sheet();
        self.live.scroll_form = Some(at.unwrap_or_default());
    }

    /// Words on top of the form, brought into view.
    fn say(&mut self, good: bool, words: &str) {
        people::say(&mut self.live, good, words);
        self.live.scroll_to = Some(if good { "done" } else { "said" }.into());
    }

    fn press(&mut self, on_click: &str) {
        let pairs = match people::act(&self.dir, &self.live, on_click) {
            Asked::Change(p) => p,
            Asked::Problem(p) => return self.say(false, p),
            Asked::Page => return,
        };
        let op = pairs.iter().find(|(k, _)| k == "op").map(|(_, v)| v.clone()).unwrap_or_default();
        if people::DELETES.contains(&op.as_str()) && self.confirm.as_ref() != Some(&pairs) {
            let (title, words, goes) = people::sure(&self.dir, &pairs);
            let goes = if goes.is_empty() { String::new() } else { format!(" {}", goes.join(", ")) };
            self.confirm = Some(pairs);
            return self.say(false, &format!("{title} {words}{goes} กดปุ่มเดิมอีกครั้งเพื่อลบ"));
        }
        self.confirm = None;
        let done = people::change_json(&pairs).and_then(|j| self.change(&j));
        match done {
            Ok(()) => {
                match self.read() {
                    Ok(d) => self.dir = d,
                    Err(e) => return self.say(false, &format!("บันทึกแล้ว แต่อ่านข้อมูลอีกครั้งไม่ได้: {e}")),
                }
                self.fill();
                self.say(true, "บันทึกแล้ว");
            }
            // what was typed and chosen stays, to mend and press again
            Err(e) => self.say(false, &e),
        }
    }

    /// Chooses a row of a list and types in a box (tests).
    #[cfg(test)]
    pub fn choose(&mut self, list: &str, id: &str) {
        if let Some(l) = self.live.lists.get_mut(list) {
            l.chosen = l.rows.iter().position(|r| r.id == id);
        }
    }

    #[cfg(test)]
    pub fn typed(&mut self, id: &str, words: &str) {
        self.live.edits.insert(id.into(), phai_surface::edit::Edit::new(words));
    }

    /// Scrolled `y` pixels down (pictures).
    pub fn scroll(&mut self, y: i32) {
        self.live.scroll_form = Some(ScrollForm { y, held: None });
    }
}

#[cfg(unix)]
fn ask(cmd: &str, args: Vec<(&str, &str)>) -> Result<Value, String> {
    phai_ipc::call_with(cmd, args.into_iter().map(|(k, v)| (k.to_string(), Value::from(v))).collect(), Some(std::time::Duration::from_secs(30))).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn ask(cmd: &str, _args: Vec<(&str, &str)>) -> Result<Value, String> {
    Err(format!("{cmd}: phaid is on Phai Server"))
}

impl Program for Dir {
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
        self.press(c.on_click);
    }

    fn chose(&mut self, _id: &str, _index: usize) {
        // another row: a delete asked of the one before is not done
        self.confirm = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(w: &Dir, list: &str) -> Vec<String> {
        w.live.lists[list].rows.iter().map(|r| format!("{} | {}", r.words, r.more)).collect()
    }

    fn click(w: &mut Dir, id: &str) {
        let c = FORM.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no {id}"));
        w.clicked(c);
    }

    #[test]
    fn the_office_as_the_page_shows_it() {
        let w = Dir::here(example());
        assert!(w.live.scroll_form.is_some(), "the window scrolls the page's form");
        assert_eq!(w.live.text["l_people"], "คน (3)");
        let people = rows(&w, "people");
        assert!(people.iter().any(|r| r.starts_with("สมชาย ใจดี (somchai) | ใช้งานได้ · กลุ่ม") && r.contains("ฝ่ายบัญชี")), "{people:?}");
        assert!(people.iter().any(|r| r == "วิชัย มั่นคง (wichai) | ปิดอยู่"), "{people:?}");
        assert!(rows(&w, "rules").iter().any(|r| r == "งานขาย/ราคา | ทุกคน · อ่าน"), "{:?}", rows(&w, "rules"));
        assert!(w.live.hidden.contains("no_admin"), "somchai is an admin");
    }

    #[test]
    fn a_person_added_closed_and_removed_asked_twice() {
        let mut w = Dir::here(example());
        w.typed("person_display", "มานี มีนา");
        w.typed("person_login", "manee");
        w.typed("person_password", "สั้น");
        click(&mut w, "add_person");
        assert!(w.live.text["said"].contains("อย่างน้อย 12 ตัว"), "the policy's length: {}", w.live.text["said"]);
        assert_eq!(w.live.scroll_to.as_deref(), Some("said"), "the message brought into view");
        assert_eq!(w.live.edits["person_login"].text, "manee", "what was typed stays");
        w.typed("person_password", "รหัสผ่านของมานี");
        click(&mut w, "add_person");
        assert_eq!(w.live.text["done"], "บันทึกแล้ว");
        assert_eq!(w.live.text["l_people"], "คน (4)");
        assert!(w.live.hidden.contains("said"));
        // closed, then removed: asked once, done the second time
        w.choose("people", "manee");
        click(&mut w, "disable");
        assert!(rows(&w, "people").iter().any(|r| r == "มานี มีนา (manee) | ปิดอยู่"));
        w.choose("people", "manee");
        click(&mut w, "remove_person");
        assert!(w.live.text["said"].starts_with("ลบคน “มานี มีนา (manee)” ?"), "{}", w.live.text["said"]);
        assert_eq!(w.live.text["l_people"], "คน (4)", "not yet");
        click(&mut w, "remove_person");
        assert_eq!(w.live.text["l_people"], "คน (3)");
        // a delete asked, then another row chosen: the first press again asks again
        w.choose("people", "suda");
        click(&mut w, "remove_person");
        assert!(w.live.text["said"].contains("เป็นสมาชิกของ ฝ่ายขาย"), "what goes with her: {}", w.live.text["said"]);
        w.chose("people", 0);
        w.choose("people", "suda");
        click(&mut w, "remove_person");
        assert_eq!(w.live.text["l_people"], "คน (3)", "asked again, not deleted");
    }

    #[test]
    fn rights_on_a_shared_folder() {
        let mut w = Dir::here(example());
        click(&mut w, "enable");
        assert_eq!(w.live.text["said"], "เลือกคนในรายการก่อน");
        // อ่าน for ฝ่ายบัญชี on งานขาย/รายงาน
        let who = w.live.combos["rule_who"].items.iter().position(|i| i == "กลุ่ม ฝ่ายบัญชี").unwrap();
        w.live.choose("rule_who", Some(who));
        w.typed("rule_path", "รายงาน");
        click(&mut w, "grant");
        assert_eq!(w.live.text["done"], "บันทึกแล้ว", "{:?}", w.live.text.get("said"));
        assert!(rows(&w, "rules").iter().any(|r| r == "งานขาย/รายงาน | ฝ่ายบัญชี (acct) · อ่าน"), "{:?}", rows(&w, "rules"));
        // the share removed (asked twice): its rights go with it, the list hides
        click(&mut w, "remove_share");
        assert!(w.live.text["said"].contains("ไฟล์ในโฟลเดอร์ไม่ถูกลบ"));
        click(&mut w, "remove_share");
        assert!(w.live.hidden.contains("rules"), "no shares: no rights to show");
        assert_eq!(w.live.text["l_shares"], "โฟลเดอร์ที่แชร์ (0)");
    }

    /// On Phai Server, as root (`--ignored`): a person added through the window is in phaid's
    /// directory, removed (asked twice) is gone, and the directory reads as before.
    #[cfg(unix)]
    #[test]
    #[ignore]
    fn on_the_machine() {
        // all but next_id: a number once given is never given again (a new person never gets a gone one's files)
        let shown = || {
            let v = ask("dir-show", vec![]).expect("phaid's directory");
            ["people", "groups", "shares", "policies", "admins"].map(|k| v.get(k).map(Value::to_json).unwrap_or_default())
        };
        let before = shown();
        let mut w = Dir::phaid();
        assert!(w.live.hidden.contains("said"), "read: {:?}", w.live.text.get("said"));
        w.typed("person_display", "ลองจากหน้าต่าง");
        w.typed("person_login", "t-window");
        w.typed("person_password", "รหัสผ่านยาวพอสำหรับลอง-2026");
        click(&mut w, "add_person");
        assert_eq!(w.live.text["done"], "บันทึกแล้ว", "{:?}", w.live.text.get("said"));
        assert!(shown()[0].contains("\"t-window\""));
        w.choose("people", "t-window");
        click(&mut w, "remove_person");
        assert!(w.live.text["said"].starts_with("ลบคน"));
        click(&mut w, "remove_person");
        assert_eq!(w.live.text["done"], "บันทึกแล้ว", "{:?}", w.live.text.get("said"));
        assert_eq!(shown(), before, "as before");
    }

    #[test]
    fn phaid_not_there() {
        // on Windows, phaid is not there: the window says so instead of an empty office
        #[cfg(not(unix))]
        {
            let w = Dir::phaid();
            assert!(w.live.text["said"].starts_with("อ่านข้อมูลผู้ใช้และกลุ่มไม่ได้"));
            assert!(!w.live.hidden.contains("said"));
        }
    }
}
