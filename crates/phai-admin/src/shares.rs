//! The page "แชร์ไฟล์" (`/phai/shares`; docs/smb.md ส6): the shared folders' service on or off
//! (off asked again: people with files open lose them), the address to type on each kind of
//! computer, and the shares with who may use each, as จัดการเซิร์ฟเวอร์'s page of the same name
//! shows them. Rights are changed on ผู้ใช้และกลุ่ม.
//!
//! The page is the form shares.phf, designed in Phai Studio, written as plain HTML by
//! phai_surface::html (shares_ui.rs is Studio's). The step (`do`) is a hidden field: only the step
//! that asks again shows ปิดแชร์ไฟล์เลย, so a crafted POST presses nothing else. `do=on`, `do=off`
//! and `do=off&sure=yes` (the page before it was a form) are still read the same.

use crate::shares_ui::{self, SharesEvents, FORM};
use phai_json::Value;
use phai_surface::{html, Control, List, Row};

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).and_then(Value::as_array).unwrap_or(&[])
}

/// The role `files` from `services`: Some(on) when this machine has it.
pub fn files_on(services: Option<&Value>) -> Option<bool> {
    let f = list(services?, "services").iter().find(|r| s(r, "name") == "files")?;
    if f.get("here").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    f.get("on").and_then(Value::as_bool)
}

fn level_thai(w: &str) -> &'static str {
    match w {
        "read" => "อ่าน",
        "read-write" => "อ่านเขียน",
        "manage" => "จัดการ",
        "deny" => "ห้าม",
        _ => "ไม่มีสิทธิ์",
    }
}

/// Who may use a share, in Thai: the whole share's rules (deny first, as it wins), by the names
/// people see; rules of folders inside it counted.
fn who(dir: &Value, share: &Value) -> String {
    let shown = |w: &str| -> String {
        if w == "*" {
            return "ทุกคน".into();
        }
        let g = list(dir, "groups").iter().find(|g| s(g, "name") == w);
        let p = list(dir, "people").iter().find(|p| s(p, "login") == w);
        match g.or(p).map(|x| s(x, "display")) {
            Some(d) if !d.is_empty() => d.to_string(),
            _ => w.to_string(),
        }
    };
    let rules = list(share, "rules");
    let mut whole: Vec<(bool, String)> = rules.iter().filter(|r| s(r, "path").is_empty()).map(|r| (s(r, "level") != "deny", format!("{} {}", shown(s(r, "who")), level_thai(s(r, "level"))))).collect();
    whole.sort_by_key(|p| p.0);
    let inner = rules.len() - whole.len();
    let mut out: Vec<String> = whole.into_iter().map(|p| p.1).collect();
    if out.is_empty() {
        out.push("ยังไม่มีใครใช้ได้".into());
    }
    if inner > 0 {
        out.push(format!("สิทธิ์ของโฟลเดอร์ย่อย {inner} ข้อ"));
    }
    out.join(" · ")
}

/// What a POST asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// The page again; `true`: asking whether to turn off.
    Page(bool),
    /// Turn the service on (true) or off.
    Switch(bool),
}

struct Step {
    asking: bool,
    then: Asked,
}

impl SharesEvents for Step {
    fn turn_on(&mut self, _sender: &Control) {
        self.then = Asked::Switch(true);
    }
    fn turn_off(&mut self, _sender: &Control) {
        self.then = Asked::Page(true);
    }
    fn sure(&mut self, _sender: &Control) {
        if self.asking {
            self.then = Asked::Switch(false);
        }
    }
    fn cancel(&mut self, _sender: &Control) {
        self.then = Asked::Page(false);
    }
}

/// A POST of the page read, with whether the service is on now (`on`: None, there is none).
pub fn asked(form: &[(String, String)], raw: &str, on: Option<bool>) -> Asked {
    let field = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    let asking = field("do") == Some("off");
    if field("button").is_none() {
        // the page before it was a form
        return match field("do") {
            Some("on") => Asked::Switch(true),
            Some("off") if field("sure") == Some("yes") => Asked::Switch(false),
            Some("off") => Asked::Page(true),
            _ => Asked::Page(false),
        };
    }
    let mut step = Step { asking, then: Asked::Page(false) };
    let mut live = live(on, asking, "", None, None);
    if let Some(c) = html::post(&FORM, &mut live, raw) {
        shares_ui::clicked(&mut step, c);
    }
    step.then
}

fn live(on: Option<bool>, asking: bool, host: &str, dir: Option<&Value>, said: Option<(bool, &str)>) -> phai_surface::Live {
    let mut live = FORM.live();
    if let Some((good, words)) = said {
        let id = if good { "done" } else { "said" };
        live.hidden.remove(id);
        live.set_text(id, words);
    }
    match on {
        None => {}
        Some(true) if asking => {
            live.set_text("state", "ปิดแชร์ไฟล์ไหม คนที่เปิดไฟล์อยู่จะหลุด");
            live.hidden.remove("sure");
            live.hidden.remove("cancel");
            for id in ["l_shares", "shares", "note"] {
                live.hidden.insert(id.into());
            }
        }
        Some(true) => {
            live.set_text("state", "เปิดอยู่ เครื่องในออฟฟิศเปิดโฟลเดอร์ด้วยชื่อและรหัสผ่านของแต่ละคน");
            for id in ["l_windows", "windows", "l_mac", "mac", "turn_off"] {
                live.hidden.remove(id);
            }
            live.set_text("windows", format!("พิมพ์ \\\\{host} ในช่องที่อยู่ของ File Explorer"));
            live.set_text("mac", format!("smb://{host}.local"));
        }
        Some(false) => {
            live.set_text("state", "ปิดอยู่ เปิดแล้วเครื่อง Windows, Mac และ Linux ในออฟฟิศเปิดโฟลเดอร์เหล่านี้ได้ เฉพาะในวงแลนของออฟฟิศ");
            live.hidden.remove("turn_on");
        }
    }
    let shares = dir.map(|d| list(d, "shares")).unwrap_or(&[]);
    let rows: Vec<Row> = shares
        .iter()
        .map(|sh| {
            let (name, display) = (s(sh, "name"), s(sh, "display"));
            let n = if display.is_empty() || display == name { name.to_string() } else { format!("{display} ({name})") };
            Row { id: name.to_string(), words: n, more: format!("{} · {}", who(dir.unwrap_or(&Value::Null), sh), s(sh, "dir")), ..Row::default() }
        })
        .collect();
    live.lists.insert("shares".into(), List::new(rows));
    live.off.insert("shares".into());
    live
}

/// The page: `asking` true when turning off is asked again; `said` what was just done.
pub fn body(services: Option<&Value>, dir: Option<&Value>, host: &str, asking: Option<bool>, said: Option<(bool, &str)>) -> String {
    let on = files_on(services);
    let asking = asking == Some(true) && on == Some(true);
    let fields: &[(&str, &str)] = if asking { &[("do", "off")] } else { &[] };
    html::page_with_icons(&FORM, &live(on, asking, host, dir, said), "/phai/shares", fields, |n| crate::icons::icon(n, 20))
}
