//! The page "แชร์ไฟล์" (`/phai/shares`; docs/smb.md ส6): the shared folders' service on or off
//! (off asked again: people with files open lose them), the address to type on each kind of
//! computer, and the shares with who may use each, as จัดการเซิร์ฟเวอร์'s page of the same name
//! shows them. Rights are changed on ผู้ใช้และกลุ่ม.

use crate::escape;
use crate::icons::icon;
use phai_json::Value;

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

/// The page: `asking` true when turning off is asked again; `said` what was just done.
pub fn body(services: Option<&Value>, dir: Option<&Value>, host: &str, asking: Option<bool>, said: Option<(bool, &str)>) -> String {
    let host = escape(host);
    let mut out = String::from("<h1>แชร์ไฟล์</h1>");
    if let Some((ok, text)) = said {
        out += &format!("<p class=\"{}\">{}{}</p>", if ok { "ok" } else { "bad" }, icon(if ok { "yes" } else { "warning" }, 20), escape(text));
    }
    let button = |what: &str, label: &str, ic: &str, class: &str, sure: bool| {
        let sure = if sure { "<input type=\"hidden\" name=\"sure\" value=\"yes\">" } else { "" };
        format!("<form method=\"post\" action=\"/phai/shares\"><input type=\"hidden\" name=\"do\" value=\"{what}\">{sure}<button class=\"{class}\">{}{label}</button></form>", icon(ic, 20))
    };
    match files_on(services) {
        None => out += "<p>เครื่องนี้ยังไม่มีบริการแชร์ไฟล์</p>",
        Some(true) if asking == Some(true) => {
            out += "<p>ปิดแชร์ไฟล์ไหม คนที่เปิดไฟล์อยู่จะหลุด</p>";
            out += &button("off", "ปิดแชร์ไฟล์เลย", "close", "danger", true);
            out += "<p><a href=\"/phai/shares\">ยกเลิก</a></p>";
            return out;
        }
        Some(true) => {
            out += &format!(
                "<p class=\"ok\">{}เปิดอยู่ เครื่องในออฟฟิศเปิดโฟลเดอร์ด้วยชื่อและรหัสผ่านของแต่ละคน</p><div class=\"panel\">\
<div class=\"label\">Windows</div><p>พิมพ์ <b>\\\\{host}</b> ในช่องที่อยู่ของ File Explorer</p>\
<div class=\"label\">Mac และ Linux</div><p><b>smb://{host}.local</b></p></div>",
                icon("ok", 20)
            );
            out += &button("off", "ปิดแชร์ไฟล์", "close", "", false);
        }
        Some(false) => {
            out += "<p>ปิดอยู่ เปิดแล้วเครื่อง Windows, Mac และ Linux ในออฟฟิศเปิดโฟลเดอร์เหล่านี้ได้ เฉพาะในวงแลนของออฟฟิศ</p>";
            out += &button("on", "เปิดแชร์ไฟล์", "folder", "", false);
        }
    }
    let shares = dir.map(|d| list(d, "shares")).unwrap_or(&[]);
    out += "<h2>โฟลเดอร์ที่แชร์</h2>";
    if shares.is_empty() {
        out += "<p>ยังไม่มีโฟลเดอร์ที่แชร์</p>";
    } else {
        out += "<table><tr><th>แชร์</th><th>ใครใช้ได้</th><th>โฟลเดอร์</th></tr>";
        for sh in shares {
            let (name, display) = (s(sh, "name"), s(sh, "display"));
            let n = if display.is_empty() || display == name { escape(name) } else { format!("{} ({})", escape(display), escape(name)) };
            out += &format!("<tr><td>{}{n}</td><td>{}</td><td>{}</td></tr>", icon("folder", 16), escape(&who(dir.unwrap_or(&Value::Null), sh)), escape(s(sh, "dir")));
        }
        out += "</table>";
    }
    out += "<p class=\"note\">ตั้งแชร์และสิทธิ์ได้ที่ <a href=\"/phai/people\">ผู้ใช้และกลุ่ม</a></p>";
    out
}
