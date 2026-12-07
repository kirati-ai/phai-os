//! The page "ผู้ใช้และกลุ่ม" (`/phai/people`; docs/directory.md, docs/admin.md): the office's
//! people, groups, shared folders and their rights, from `phaid`'s directory (`dir-show`), and
//! every change through `dir-change`. Each form posts `op` and the change's own keys; a delete is
//! asked again on a page that lists what goes with it (docs/directory.md: "แสดงรายการที่ผูกอยู่ก่อน").

use crate::escape;
use crate::icons::icon;
use phai_json::Value;

/// Keys a form may send for a change (anything else is dropped, never passed on).
const KEYS: &[&str] = &["login", "display", "password", "enabled", "must_change", "name", "group", "member", "dir", "share", "path", "who", "level", "password_min", "lock_minutes", "deny_programs"];
/// The changes that delete, asked again first.
pub const DELETES: &[&str] = &["remove-person", "remove-group", "remove-share"];

/// A form as a change's JSON: `enabled` and `must_change` as true/false, a policy's minutes and
/// letters as numbers and its programs as a list (by spaces or commas), empty fields left out (a
/// blank `dir` means the usual place), the rest as text.
pub fn change_json(form: &[(String, String)]) -> Result<String, String> {
    let op = form.iter().find(|(k, _)| k == "op").map(|(_, v)| v.as_str()).ok_or("no op")?;
    let mut m = vec![("op".to_string(), Value::from(op))];
    for (k, v) in form.iter().filter(|(k, v)| KEYS.contains(&k.as_str()) && !v.is_empty()) {
        let v = match (k.as_str(), v.as_str()) {
            ("enabled" | "must_change", "true") => Value::Bool(true),
            ("enabled" | "must_change", "false") => Value::Bool(false),
            ("enabled" | "must_change", _) => return Err(format!("{k} is true or false")),
            ("password_min" | "lock_minutes", n) => Value::from(n.trim().parse::<u64>().map_err(|_| format!("{k} is a number"))?),
            ("deny_programs", list) => Value::Array(list.split([' ', ',']).filter(|p| !p.is_empty()).map(|p| Value::from(p.to_ascii_lowercase().as_str())).collect()),
            (_, v) => Value::from(v),
        };
        m.retain(|(n, _)| n != k);
        m.push((k.clone(), v));
    }
    Ok(Value::Object(m).to_json())
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).and_then(Value::as_array).unwrap_or(&[])
}

fn strs<'a>(v: &'a Value, k: &str) -> Vec<&'a str> {
    list(v, k).iter().filter_map(Value::as_str).collect()
}

/// A small form of one button: `op` and hidden fields.
fn button(op: &str, fields: &[(&str, &str)], label: &str, ic: &str, class: &str) -> String {
    let hidden: String = fields.iter().map(|(k, v)| format!("<input type=\"hidden\" name=\"{k}\" value=\"{}\">", escape(v))).collect();
    format!("<form method=\"post\" action=\"/phai/people\" class=\"inline\"><input type=\"hidden\" name=\"op\" value=\"{op}\">{hidden}<button class=\"{class}\">{}{label}</button></form>", icon(ic, 16))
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

/// Who a name is, as the page says it: "ทุกคน" for `*`, else the shown name and the name.
fn who_text(dir: &Value, who: &str) -> String {
    if who == "*" {
        return "ทุกคน".into();
    }
    let shown = list(dir, "people").iter().find(|p| s(p, "login") == who).map(|p| s(p, "display")).or_else(|| list(dir, "groups").iter().find(|g| s(g, "name") == who).map(|g| s(g, "display")));
    match shown {
        Some(d) => format!("{} <small>{}</small>", escape(d), escape(who)),
        None => escape(who),
    }
}

/// What a person or group is part of: the groups that hold it and its rights.
pub fn uses(dir: &Value, name: &str) -> Vec<String> {
    let mut out: Vec<String> = list(dir, "groups").iter().filter(|g| strs(g, "people").contains(&name) || strs(g, "groups").contains(&name)).map(|g| format!("เป็นสมาชิกของ {}", escape(s(g, "display")))).collect();
    for sh in list(dir, "shares") {
        for r in list(sh, "rules").iter().filter(|r| s(r, "who") == name) {
            out.push(format!("สิทธิ์{} ใน {}/{}", level_thai(s(r, "level")), escape(s(sh, "name")), escape(s(r, "path"))));
        }
    }
    if list(dir, "policies").iter().any(|p| s(p, "who") == name) {
        out.push("นโยบายของกลุ่มนี้".into());
    }
    out
}

/// The page, with `message` (done or refused) on top.
pub fn body(dir: &Value, message: Option<(bool, &str)>) -> String {
    let mut out = format!("<h1>{}ผู้ใช้และกลุ่ม</h1>", icon("user", 28));
    if let Some((ok, m)) = message {
        out += &format!("<p class=\"{}\">{}{}</p>", if ok { "good" } else { "bad" }, icon(if ok { "yes" } else { "warning" }, 20), escape(m));
    }
    let people = list(dir, "people");
    let groups = list(dir, "groups");
    let shares = list(dir, "shares");
    let admins = strs(dir, "admins");
    if admins.is_empty() {
        out += &format!("<p class=\"bad\">{}ยังไม่มีผู้ดูแลออฟฟิศ: เพิ่มคน แล้วใส่ในกลุ่ม “ผู้ดูแลออฟฟิศ”</p>", icon("warning", 20));
    }

    // people
    out += &format!("<h2>คน ({})</h2>", people.len());
    if !people.is_empty() {
        out += "<table class=\"cards\"><tr><th>ชื่อ</th><th>กลุ่ม</th><th>สถานะ</th><th></th></tr>";
        for p in people {
            let login = s(p, "login");
            let active = p.get("active").and_then(Value::as_bool) == Some(true);
            let state = match (active, p.get("has_password").and_then(Value::as_bool) == Some(true)) {
                (false, _) => "<span class=\"bad\">ปิดอยู่</span>",
                (true, false) => "ยังไม่มีรหัสผ่าน",
                _ => "ใช้งานได้",
            };
            let groups_in: Vec<String> = strs(p, "in").iter().map(|g| groups.iter().find(|x| s(x, "name") == *g).map(|x| escape(s(x, "display"))).unwrap_or_else(|| escape(g))).collect();
            let toggle = if active { button("set-person", &[("login", login), ("enabled", "false")], "ปิดบัญชี", "cancel", "flat") } else { button("set-person", &[("login", login), ("enabled", "true")], "เปิดบัญชี", "yes", "flat") };
            out += &format!(
                "<tr><td>{} <small>{}</small></td><td>{}</td><td class=\"one\">{state}</td><td class=\"acts\">{toggle}{}</td></tr>",
                escape(s(p, "display")),
                escape(login),
                groups_in.join(", "),
                button("remove-person", &[("login", login)], "ลบ", "delete", "flat")
            );
        }
        out += "</table>";
        // a new password for someone
        let options: String = people.iter().map(|p| format!("<option value=\"{}\">{}</option>", escape(s(p, "login")), escape(s(p, "display")))).collect();
        out += &format!("<form method=\"post\" action=\"/phai/people\" class=\"row\"><input type=\"hidden\" name=\"op\" value=\"set-password\"><select name=\"login\" aria-label=\"คน\">{options}</select><input type=\"password\" name=\"password\" minlength=\"8\" required placeholder=\"รหัสผ่านใหม่ อย่างน้อย 8 ตัว\" autocomplete=\"new-password\"><button>{}ตั้งรหัสผ่าน</button></form>", icon("key", 16));
    }
    out += &format!(
        "<form method=\"post\" action=\"/phai/people\" class=\"row\"><input type=\"hidden\" name=\"op\" value=\"add-person\">\
<input name=\"display\" required maxlength=\"128\" placeholder=\"ชื่อที่แสดง เช่น สมชาย ใจดี\">\
<input name=\"login\" required pattern=\"[a-z_][a-z0-9_\\-]{{0,31}}\" placeholder=\"ชื่อเข้าระบบ a-z 0-9\" autocapitalize=\"none\" spellcheck=\"false\">\
<input type=\"password\" name=\"password\" minlength=\"8\" placeholder=\"รหัสผ่าน (เว้นไว้ได้)\" autocomplete=\"new-password\"><button>{}เพิ่มคน</button></form>",
        icon("add", 16)
    );

    // groups
    out += &format!("<h2>กลุ่ม ({})</h2>", groups.len());
    let names: String = people.iter().map(|p| format!("<option value=\"{}\">{}</option>", escape(s(p, "login")), escape(s(p, "display")))).chain(groups.iter().map(|g| format!("<option value=\"{}\">กลุ่ม {}</option>", escape(s(g, "name")), escape(s(g, "display"))))).collect();
    out += "<table class=\"cards\"><tr><th>กลุ่ม</th><th>สมาชิก</th><th></th></tr>";
    for g in groups {
        let name = s(g, "name");
        let members: Vec<String> = strs(g, "people").iter().chain(strs(g, "groups").iter()).map(|m| format!("{}{}", who_text(dir, m), button("remove-member", &[("group", name), ("member", m)], "", "close", "flat tiny"))).collect();
        let remove = if name == "admins" { String::new() } else { button("remove-group", &[("name", name)], "ลบ", "delete", "flat") };
        out += &format!(
            "<tr><td>{} <small>{}</small></td><td>{}<form method=\"post\" action=\"/phai/people\" class=\"inline\"><input type=\"hidden\" name=\"op\" value=\"add-member\"><input type=\"hidden\" name=\"group\" value=\"{}\"><select name=\"member\" aria-label=\"ใส่ในกลุ่ม\">{names}</select><button class=\"flat\">{}ใส่</button></form></td><td class=\"acts\">{remove}</td></tr>",
            escape(s(g, "display")),
            escape(name),
            members.join(" "),
            escape(name),
            icon("add", 16)
        );
    }
    out += "</table>";
    out += &format!("<form method=\"post\" action=\"/phai/people\" class=\"row\"><input type=\"hidden\" name=\"op\" value=\"add-group\"><input name=\"display\" required maxlength=\"128\" placeholder=\"ชื่อกลุ่ม เช่น ฝ่ายขาย\"><input name=\"name\" required pattern=\"[a-z_][a-z0-9_\\-]{{0,31}}\" placeholder=\"ชื่อในระบบ เช่น sales\" autocapitalize=\"none\" spellcheck=\"false\"><button>{}เพิ่มกลุ่ม</button></form>", icon("add", 16));

    // policies (docs/directory.md, นโยบาย): for a group or everyone; the strictest of a person's holds
    let policies = list(dir, "policies");
    out += &format!("<h2>นโยบาย ({})</h2>", policies.len());
    if policies.is_empty() {
        out += "<p class=\"note\">ยังไม่มีนโยบาย: รหัสผ่านอย่างน้อย 8 ตัว ไม่ล็อกจอเอง และใช้ได้ทุกโปรแกรม</p>";
    } else {
        out += "<table class=\"cards\"><tr><th>ใคร</th><th>นโยบาย</th><th></th></tr>";
        for p in policies {
            let mut parts = vec![];
            if let Some(n) = p.get("password_min").and_then(Value::as_u64) {
                parts.push(format!("รหัสผ่านอย่างน้อย {n} ตัว"));
            }
            if let Some(n) = p.get("lock_minutes").and_then(Value::as_u64) {
                parts.push(format!("ล็อกจอเมื่อไม่ใช้ {n} นาที"));
            }
            let denied = strs(p, "deny_programs");
            if !denied.is_empty() {
                parts.push(format!("ห้ามใช้ {}", escape(&denied.join(" "))));
            }
            out += &format!("<tr><td>{}</td><td>{}</td><td class=\"acts\">{}</td></tr>", who_text(dir, s(p, "who")), parts.join("<br>"), button("set-policy", &[("who", s(p, "who"))], "เอาออก", "close", "flat"));
        }
        out += "</table>";
    }
    let group_whos: String = groups.iter().map(|g| format!("<option value=\"{}\">กลุ่ม {}</option>", escape(s(g, "name")), escape(s(g, "display")))).collect();
    out += &format!(
        "<form method=\"post\" action=\"/phai/people\" class=\"row\"><input type=\"hidden\" name=\"op\" value=\"set-policy\"><select name=\"who\" aria-label=\"ใคร\"><option value=\"*\">ทุกคน</option>{group_whos}</select>\
<input type=\"number\" name=\"password_min\" min=\"8\" max=\"64\" placeholder=\"รหัสผ่านอย่างน้อย (8-64 ตัว)\"><input type=\"number\" name=\"lock_minutes\" min=\"1\" max=\"1440\" placeholder=\"ล็อกจอเมื่อไม่ใช้ (นาที)\">\
<input name=\"deny_programs\" placeholder=\"โปรแกรมที่ห้ามใช้ เช่น foot\" autocapitalize=\"none\" spellcheck=\"false\"><button>{}ตั้งนโยบาย</button></form>",
        icon("settings", 16)
    );
    out += "<p class=\"note\">ตั้งใหม่แทนนโยบายเดิมของกลุ่มนั้นทั้งหมด คนที่อยู่หลายกลุ่มได้ข้อที่เข้มที่สุด (รหัสยาวที่สุด ล็อกเร็วที่สุด ห้ามทุกโปรแกรมที่กลุ่มใดห้าม) เครื่อง Phai Desktop ได้นโยบายตอนลงชื่อ</p>";

    // shares
    out += &format!("<h2>โฟลเดอร์ที่แชร์ ({})</h2>", shares.len());
    let whos = format!("<option value=\"*\">ทุกคน</option>{names}");
    for sh in shares {
        let name = s(sh, "name");
        out += &format!("<h3>{} <small>{} · {}</small> {}</h3>", escape(s(sh, "display")), escape(name), escape(s(sh, "dir")), button("remove-share", &[("name", name)], "เลิกแชร์", "delete", "flat"));
        let rules = list(sh, "rules");
        if rules.is_empty() {
            out += "<p class=\"note\">ยังไม่มีใครมีสิทธิ์ในโฟลเดอร์นี้</p>";
        } else {
            out += "<table class=\"cards\"><tr><th>โฟลเดอร์</th><th>ใคร</th><th>สิทธิ์</th><th></th></tr>";
            for r in rules {
                let path = s(r, "path");
                out += &format!(
                    "<tr><td>/{}</td><td>{}</td><td class=\"one\">{}</td><td class=\"acts\">{}</td></tr>",
                    escape(path),
                    who_text(dir, s(r, "who")),
                    level_thai(s(r, "level")),
                    button("grant", &[("share", name), ("path", path), ("who", s(r, "who")), ("level", "none")], "เอาออก", "close", "flat")
                );
            }
            out += "</table>";
        }
        out += &format!(
            "<form method=\"post\" action=\"/phai/people\" class=\"row\"><input type=\"hidden\" name=\"op\" value=\"grant\"><input type=\"hidden\" name=\"share\" value=\"{}\">\
<input name=\"path\" placeholder=\"โฟลเดอร์ย่อย (เว้นไว้ = ทั้งแชร์)\" spellcheck=\"false\"><select name=\"who\" aria-label=\"ใคร\">{whos}</select>\
<select name=\"level\" aria-label=\"สิทธิ์\"><option value=\"read\">อ่าน</option><option value=\"read-write\">อ่านเขียน</option><option value=\"manage\">จัดการ</option><option value=\"deny\">ห้าม</option></select><button>{}ให้สิทธิ์</button></form>",
            escape(name),
            icon("key", 16)
        );
    }
    out += &format!("<form method=\"post\" action=\"/phai/people\" class=\"row\"><input type=\"hidden\" name=\"op\" value=\"add-share\"><input name=\"display\" required maxlength=\"128\" placeholder=\"ชื่อที่แสดง เช่น เอกสารบริษัท\"><input name=\"name\" required pattern=\"[A-Za-z0-9][A-Za-z0-9_.\\-]{{0,31}}\" placeholder=\"ชื่อแชร์ เช่น Docs\" spellcheck=\"false\"><button>{}เพิ่มโฟลเดอร์ที่แชร์</button></form>", icon("add", 16));
    out += "<p class=\"note\">“ห้าม” ชนะทุกสิทธิ์ โฟลเดอร์ย่อยได้สิทธิ์ของโฟลเดอร์ข้างบนด้วย ระบบไฟล์ของเครื่องบังคับตามนี้อีกชั้น ทุกการเปลี่ยนถูกบันทึกไว้ใน /var/lib/phai/directory.log</p>";
    out
}

/// "Sure?" before a delete: what it is, what goes with it, and the button that does it.
pub fn confirm_body(dir: &Value, form: &[(String, String)]) -> String {
    let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or("");
    let op = get("op");
    let (key, name, what) = match op {
        "remove-person" => ("login", get("login"), "คน"),
        "remove-group" => ("name", get("name"), "กลุ่ม"),
        _ => ("name", get("name"), "การแชร์โฟลเดอร์"),
    };
    let mut out = format!("<h1>{}ลบ{what} “{}” ?</h1>", icon("warning", 28), who_text(dir, name));
    let goes = uses(dir, name);
    if op == "remove-share" {
        out += "<p>เลิกแชร์และลบสิทธิ์ทั้งหมดของโฟลเดอร์นี้ ไฟล์ในโฟลเดอร์ไม่ถูกลบ ยังอยู่ในเครื่อง</p>";
    } else if goes.is_empty() {
        out += "<p>ไม่ได้ผูกอยู่กับกลุ่มหรือสิทธิ์ใด</p>";
    } else {
        out += "<p>สิ่งที่จะหายไปพร้อมกัน:</p><ul>";
        for g in goes {
            out += &format!("<li>{g}</li>");
        }
        out += "</ul>";
    }
    out += &format!(
        "<form method=\"post\" action=\"/phai/people\" class=\"row\"><input type=\"hidden\" name=\"op\" value=\"{}\"><input type=\"hidden\" name=\"{key}\" value=\"{}\"><input type=\"hidden\" name=\"sure\" value=\"yes\"><button class=\"danger\">{}ลบ</button><a href=\"/phai/people\" class=\"button flat\">ไม่ลบ</a></form>",
        escape(op),
        escape(name),
        icon("delete", 16)
    );
    out
}
