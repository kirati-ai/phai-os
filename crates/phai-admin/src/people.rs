//! The page "ผู้ใช้และกลุ่ม" (`/phai/people`; docs/directory.md, docs/admin.md): the office's
//! people, groups, shared folders and their rights, from `phaid`'s directory (`dir-show`), and
//! every change through `dir-change`. Each form posts `op` and the change's own keys; a delete is
//! asked again on a page that lists what goes with it (docs/directory.md: "แสดงรายการที่ผูกอยู่ก่อน").
//!
//! The page is the form people.phf (the delete's question confirm.phf), designed in Phai Studio,
//! written as plain HTML by phai_surface::html (people_ui.rs and confirm_ui.rs are Studio's). Each
//! list is chosen, then a button under it acts on that row: [`asked`] turns the press into the same
//! `op` and keys a one-button form sent before, so phaid checks and changes exactly as it did, and a
//! POST in the old way (`op=...`) is still read.

use crate::confirm_ui;
use crate::people_ui::FORM;
use phai_json::Value;
use phai_surface::{html, List, Live, Row};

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
        Some(d) if !d.is_empty() && d != who => format!("{d} ({who})"),
        _ => who.to_string(),
    }
}

/// What a person or group is part of: the groups that hold it and its rights.
pub fn uses(dir: &Value, name: &str) -> Vec<String> {
    let mut out: Vec<String> = list(dir, "groups").iter().filter(|g| strs(g, "people").contains(&name) || strs(g, "groups").contains(&name)).map(|g| format!("เป็นสมาชิกของ {}", s(g, "display"))).collect();
    for sh in list(dir, "shares") {
        for r in list(sh, "rules").iter().filter(|r| s(r, "who") == name) {
            out.push(format!("สิทธิ์{} ใน {}/{}", level_thai(s(r, "level")), s(sh, "name"), s(r, "path")));
        }
    }
    if list(dir, "policies").iter().any(|p| s(p, "who") == name) {
        out.push("นโยบายของกลุ่มนี้".into());
    }
    out
}

const LEVELS: [&str; 4] = ["read", "read-write", "manage", "deny"];

/// The names behind a combo's items, in the same order.
struct Names {
    member: Vec<String>,
    policy_who: Vec<String>,
    rule_share: Vec<String>,
    rule_who: Vec<String>,
}

fn combo(live: &mut Live, id: &str, items: Vec<String>) {
    let k = live.combos.entry(id.into()).or_default();
    k.items = items;
    k.chosen = if k.items.is_empty() { None } else { Some(0) };
}

/// The form filled from the directory `dir`.
fn live(dir: &Value) -> (Live, Names) {
    let mut live = FORM.live();
    // a button's words on one line at 200 % on a phone: the whole of them its tooltip
    live.set_tooltip("remove_policy", "เอานโยบายที่เลือกออก");
    live.set_tooltip("add_share", "เพิ่มโฟลเดอร์ที่แชร์");
    let people = list(dir, "people");
    let groups = list(dir, "groups");
    let shares = list(dir, "shares");
    let policies = list(dir, "policies");
    if strs(dir, "admins").is_empty() {
        live.hidden.remove("no_admin");
    }
    live.set_text("l_people", format!("คน ({})", people.len()));
    live.set_text("l_groups", format!("กลุ่ม ({})", groups.len()));
    live.set_text("l_policies", format!("นโยบาย ({})", policies.len()));
    live.set_text("l_shares", format!("โฟลเดอร์ที่แชร์ ({})", shares.len()));
    let group_name = |g: &str| groups.iter().find(|x| s(x, "name") == g).map(|x| s(x, "display").to_string()).unwrap_or_else(|| g.to_string());
    let rows: Vec<Row> = people
        .iter()
        .map(|p| {
            let active = p.get("active").and_then(Value::as_bool) == Some(true);
            let state = match (active, p.get("has_password").and_then(Value::as_bool) == Some(true)) {
                (false, _) => "ปิดอยู่",
                (true, false) => "ยังไม่มีรหัสผ่าน",
                _ => "ใช้งานได้",
            };
            let ins: Vec<String> = strs(p, "in").iter().map(|g| group_name(g)).collect();
            let more = if ins.is_empty() { state.to_string() } else { format!("{state} · กลุ่ม {}", ins.join(", ")) };
            Row { id: s(p, "login").into(), words: format!("{} ({})", s(p, "display"), s(p, "login")), more, ..Row::default() }
        })
        .collect();
    live.lists.insert("people".into(), List::new(rows));
    let rows: Vec<Row> = groups
        .iter()
        .map(|g| {
            let members: Vec<String> = strs(g, "people").iter().chain(strs(g, "groups").iter()).map(|m| who_text(dir, m)).collect();
            let more = if members.is_empty() { "ยังไม่มีสมาชิก".to_string() } else { format!("สมาชิก {}", members.join(", ")) };
            Row { id: s(g, "name").into(), words: format!("{} ({})", s(g, "display"), s(g, "name")), more, ..Row::default() }
        })
        .collect();
    live.lists.insert("groups".into(), List::new(rows));
    let rows: Vec<Row> = policies
        .iter()
        .map(|p| {
            let mut parts = vec![];
            if let Some(n) = p.get("password_min").and_then(Value::as_u64) {
                parts.push(format!("รหัสผ่านอย่างน้อย {n} ตัว"));
            }
            if let Some(n) = p.get("lock_minutes").and_then(Value::as_u64) {
                parts.push(format!("ล็อกจอเมื่อไม่ใช้ {n} นาที"));
            }
            let denied = strs(p, "deny_programs");
            if !denied.is_empty() {
                parts.push(format!("ห้ามใช้ {}", denied.join(" ")));
            }
            Row { id: s(p, "who").into(), words: who_text(dir, s(p, "who")), more: parts.join(" · "), ..Row::default() }
        })
        .collect();
    live.lists.insert("policies".into(), List::new(rows));
    let mut rows = Vec::new();
    for sh in shares {
        for r in list(sh, "rules") {
            let (name, path, who) = (s(sh, "name"), s(r, "path"), s(r, "who"));
            rows.push(Row { id: format!("{name}\t{path}\t{who}"), words: format!("{}/{path}", s(sh, "display")), more: format!("{} · {}", who_text(dir, who), level_thai(s(r, "level"))), ..Row::default() });
        }
    }
    live.lists.insert("rules".into(), List::new(rows));
    let person_names = people.iter().map(|p| (s(p, "login").to_string(), s(p, "display").to_string()));
    let group_names = groups.iter().map(|g| (s(g, "name").to_string(), format!("กลุ่ม {}", s(g, "display"))));
    let both: Vec<(String, String)> = person_names.chain(group_names.clone()).collect();
    let everyone = std::iter::once(("*".to_string(), "ทุกคน".to_string()));
    let policy: Vec<(String, String)> = everyone.clone().chain(group_names).collect();
    let rule_who: Vec<(String, String)> = everyone.chain(both.iter().cloned()).collect();
    let share_names: Vec<(String, String)> = shares.iter().map(|sh| (s(sh, "name").to_string(), format!("{} ({})", s(sh, "display"), s(sh, "name")))).collect();
    let mut names = Names { member: vec![], policy_who: vec![], rule_share: vec![], rule_who: vec![] };
    for (id, items, keep) in [("member", both, &mut names.member), ("policy_who", policy, &mut names.policy_who), ("rule_share", share_names, &mut names.rule_share), ("rule_who", rule_who, &mut names.rule_who)] {
        combo(&mut live, id, items.iter().map(|(_, w)| w.clone()).collect());
        *keep = items.into_iter().map(|(n, _)| n).collect();
    }
    combo(&mut live, "rule_level", ["อ่าน", "อ่านเขียน", "จัดการ", "ห้าม"].iter().map(|w| w.to_string()).collect());
    if shares.is_empty() {
        for id in ["rules", "remove_rule", "rule_share", "rule_path", "rule_who", "rule_level", "grant", "remove_share"] {
            live.hidden.insert(id.into());
        }
    }
    (live, names)
}

/// The form filled from the directory `dir`: the page's, and the window's (ไดเรกทอรีไผ่, `phai-roles
/// dir`), which shows the same form on the Server's screen.
pub fn filled(dir: &Value) -> Live {
    live(dir).0
}

/// `words` on top of the form: done (`good`) or refused; the other line hidden.
pub fn say(live: &mut Live, good: bool, words: &str) {
    let (id, other) = if good { ("done", "said") } else { ("said", "done") };
    live.hidden.remove(id);
    live.hidden.insert(other.into());
    live.set_text(id, words);
}

/// The page, with `message` (done or refused) on top.
pub fn body(dir: &Value, message: Option<(bool, &str)>) -> String {
    let (mut live, _) = live(dir);
    if let Some((good, words)) = message {
        say(&mut live, good, words);
    }
    html::page_with_icons(&FORM, &live, "/phai/people", &[], |n| crate::icons::icon(n, 20))
}

/// What a press of the page asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// A change, as the form of one button sent it before the page was a Studio form (`op` and its
    /// keys); a delete is asked again first.
    Change(Vec<(String, String)>),
    /// Something to choose or type first.
    Problem(&'static str),
    /// Nothing pressed: the page again.
    Page,
}

/// A POST of the page read back into the form filled from `dir`: the button pressed and the rows,
/// choices and words it acts on.
pub fn asked(dir: &Value, raw: &str) -> Asked {
    let (mut live, _) = live(dir);
    let Some(c) = html::post(&FORM, &mut live, raw) else { return Asked::Page };
    act(dir, &live, c.on_click)
}

/// What the button whose `on_click` is given asks of the form as it is (`live`: filled from `dir`,
/// then chosen and typed in, on the page or in the window): the same `op` and keys either way.
pub fn act(dir: &Value, live: &Live, on_click: &str) -> Asked {
    let names = self::live(dir).1;
    let chosen = |live: &Live, id: &str| live.lists.get(id).and_then(|l| l.chosen.map(|i| l.rows[i].id.clone()));
    let picked = |id: &str, names: &[String]| live.combos.get(id).and_then(|k| k.chosen).and_then(|i| names.get(i).cloned());
    let typed = |id: &str| live.edits.get(id).map(|e| e.text.clone()).unwrap_or_default();
    let trimmed = |id: &str| typed(id).trim().to_string();
    let change = |pairs: &[(&str, String)]| Asked::Change(pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect());
    let person = chosen(live, "people");
    let group = chosen(live, "groups");
    match on_click {
        "enable" | "disable" | "remove_person" | "set_password" => {
            let Some(login) = person else { return Asked::Problem("เลือกคนในรายการก่อน") };
            match on_click {
                "enable" => change(&[("op", "set-person".into()), ("login", login), ("enabled", "true".into())]),
                "disable" => change(&[("op", "set-person".into()), ("login", login), ("enabled", "false".into())]),
                "remove_person" => change(&[("op", "remove-person".into()), ("login", login)]),
                _ => change(&[("op", "set-password".into()), ("login", login), ("password", typed("new_password"))]),
            }
        }
        "add_person" => change(&[("op", "add-person".into()), ("display", trimmed("person_display")), ("login", trimmed("person_login")), ("password", typed("person_password"))]),
        "add_member" | "remove_member" | "remove_group" => {
            let Some(group) = group else { return Asked::Problem("เลือกกลุ่มในรายการก่อน") };
            if on_click == "remove_group" {
                return change(&[("op", "remove-group".into()), ("name", group)]);
            }
            let Some(member) = picked("member", &names.member) else { return Asked::Problem("เลือกคนหรือกลุ่มที่จะใส่ก่อน") };
            change(&[("op", on_click.replace('_', "-")), ("group", group), ("member", member)])
        }
        "add_group" => change(&[("op", "add-group".into()), ("display", trimmed("group_display")), ("name", trimmed("group_name"))]),
        "remove_policy" => match chosen(live, "policies") {
            Some(who) => change(&[("op", "set-policy".into()), ("who", who)]),
            None => Asked::Problem("เลือกนโยบายในรายการก่อน"),
        },
        "set_policy" => {
            let who = picked("policy_who", &names.policy_who).unwrap_or_else(|| "*".into());
            change(&[("op", "set-policy".into()), ("who", who), ("password_min", trimmed("policy_min")), ("lock_minutes", trimmed("policy_lock")), ("deny_programs", trimmed("policy_deny"))])
        }
        "remove_rule" => match chosen(live, "rules").and_then(|id| <[String; 3]>::try_from(id.split('\t').map(str::to_string).collect::<Vec<String>>()).ok()) {
            Some([share, path, who]) => change(&[("op", "grant".into()), ("share", share), ("path", path), ("who", who), ("level", "none".into())]),
            None => Asked::Problem("เลือกสิทธิ์ในรายการก่อน"),
        },
        "grant" | "remove_share" => {
            let Some(share) = picked("rule_share", &names.rule_share) else { return Asked::Problem("เพิ่มโฟลเดอร์ที่แชร์ก่อน") };
            if on_click == "remove_share" {
                return change(&[("op", "remove-share".into()), ("name", share)]);
            }
            let who = picked("rule_who", &names.rule_who).unwrap_or_else(|| "*".into());
            let level = live.combos.get("rule_level").and_then(|k| k.chosen).and_then(|i| LEVELS.get(i)).unwrap_or(&"read").to_string();
            change(&[("op", "grant".into()), ("share", share), ("path", trimmed("rule_path")), ("who", who), ("level", level)])
        }
        "add_share" => change(&[("op", "add-share".into()), ("display", trimmed("share_display")), ("name", trimmed("share_name"))]),
        _ => Asked::Page,
    }
}

/// A delete's question, for the page's confirm.phf and the window: its title ("ลบคน “...” ?"), what
/// it does, and what goes with it (none for a share: its folder's files stay).
pub fn sure(dir: &Value, form: &[(String, String)]) -> (String, &'static str, Vec<String>) {
    let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or("");
    let op = get("op");
    let (name, what) = match op {
        "remove-person" => (get("login"), "คน"),
        "remove-group" => (get("name"), "กลุ่ม"),
        _ => (get("name"), "การแชร์โฟลเดอร์"),
    };
    let title = format!("ลบ{what} “{}” ?", who_text(dir, name));
    let goes = if op == "remove-share" { vec![] } else { uses(dir, name) };
    let words = if op == "remove-share" {
        "เลิกแชร์และลบสิทธิ์ทั้งหมดของโฟลเดอร์นี้ ไฟล์ในโฟลเดอร์ไม่ถูกลบ ยังอยู่ในเครื่อง"
    } else if goes.is_empty() {
        "ไม่ได้ผูกอยู่กับกลุ่มหรือสิทธิ์ใด"
    } else {
        "สิ่งที่จะหายไปพร้อมกัน:"
    };
    (title, words, goes)
}

/// "Sure?" before a delete: what it is, what goes with it, and the button that does it; the
/// change rides in hidden fields, pressed with `sure` (or `sure=yes`, as before the form).
pub fn confirm_body(dir: &Value, form: &[(String, String)]) -> String {
    let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or("");
    let op = get("op");
    let (key, name) = match op {
        "remove-person" => ("login", get("login")),
        _ => ("name", get("name")),
    };
    let mut live = confirm_ui::FORM.live();
    let (title, words, goes) = sure(dir, form);
    live.set_text("title", title);
    live.set_text("what", words);
    if goes.is_empty() {
        live.hidden.insert("goes".into());
    } else {
        let rows = goes.into_iter().enumerate().map(|(i, g)| Row { id: i.to_string(), words: g, ..Row::default() }).collect();
        live.lists.insert("goes".into(), List::new(rows));
        live.off.insert("goes".into());
    }
    html::page_with_icons(&confirm_ui::FORM, &live, "/phai/people", &[("op", op), (key, name)], |n| crate::icons::icon(n, 20))
}
/// A person or group put in ผู้ดูแลออฟฟิศ (the group `admins`): a big thing (docs/security.md 4 ข้อ 10).
pub fn makes_admin(form: &[(String, String)]) -> bool {
    let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or("");
    get("op") == "add-member" && get("group") == "admins"
}

/// Asked before a person or group becomes an administrator: the admin's own password, once in 15
/// minutes; the change rides in hidden fields, pressed with `sure`. `note`: why it is asked again.
pub fn admin_body(dir: &Value, form: &[(String, String)], note: Option<&str>) -> String {
    let get = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str()).unwrap_or("");
    let member = get("member");
    let _ = dir;
    let shown = member.to_string();
    let mut live = confirm_ui::FORM.live();
    live.set_text("title", "เพิ่มผู้ดูแล");
    live.set_text("what", format!("{shown} จะจัดการเครื่องและออฟฟิศได้ทั้งหมด ใส่รหัสผ่านของคุณเพื่อยืนยัน{}", note.map(|n| format!(" ({n})")).unwrap_or_default()));
    live.hidden.insert("goes".into());
    live.hidden.remove("password");
    live.set_text("sure", "เพิ่มผู้ดูแล");
    live.set_text("cancel", "ไม่เพิ่ม");
    html::page_with_icons(&confirm_ui::FORM, &live, "/phai/people", &[("op", "add-member"), ("group", "admins"), ("member", member)], |n| crate::icons::icon(n, 20))
}


