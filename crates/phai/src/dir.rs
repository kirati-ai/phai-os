//! `phai dir`: the directory through `phaid` (docs/directory.md, docs/ipc.md 5).
//!
//!   phai dir                         who and what is in it
//!   phai dir OP key=value ...        one change: add-person login=somchai display="สมชาย" password=-
//!                                    (`-` reads the password from standard input), grant share=Docs
//!                                    path=sales who=sales level=read-write, ...
//!   phai dir access LOGIN SHARE [PATH]

use phai_json::Value;
use std::process::ExitCode;

/// `key=value` words as a change's JSON: true/false and null as themselves, digits as a number
/// (for `expires`), anything else as text; `password=-` from `stdin`.
pub fn change_json(op: &str, words: &[&str], stdin: &mut dyn FnMut() -> String) -> Result<String, String> {
    let mut m = vec![("op".to_string(), Value::from(op))];
    for w in words {
        let (k, v) = w.split_once('=').ok_or_else(|| format!("{w:?} is not key=value"))?;
        let v = match v {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            "null" => Value::Null,
            "-" if k == "password" => Value::from(stdin().trim_end_matches(['\r', '\n'])),
            n if matches!(k, "expires" | "password_min" | "lock_minutes") && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => Value::from(n.parse::<u64>().map_err(|e| e.to_string())?),
            // programs as one word: foot,firefox
            n if k == "deny_programs" => Value::Array(n.split(',').map(str::trim).filter(|p| !p.is_empty()).map(Value::from).collect()),
            s => Value::from(s),
        };
        m.push((k.to_string(), v));
    }
    Ok(Value::Object(m).to_json())
}

/// A refusal says it twice, `English | Thai`: the console's half.
pub fn half(message: &str, thai: bool) -> &str {
    match message.split_once(" | ") {
        Some((_, th)) if thai => th,
        Some((en, _)) => en,
        None => message,
    }
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn names(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_array).unwrap_or(&[]).iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
}

/// The directory as lines.
pub fn lines(v: &Value, thai: bool) -> Vec<String> {
    let list = |k: &str| v.get(k).and_then(Value::as_array).unwrap_or(&[]).to_vec();
    let mut out = vec![];
    let (people, groups, shares) = (list("people"), list("groups"), list("shares"));
    out.push(if thai { format!("คน {} · กลุ่ม {} · แชร์ {} · ผู้ดูแล: {}", people.len(), groups.len(), shares.len(), names(v, "admins")) } else { format!("{} people, {} groups, {} shares; admins: {}", people.len(), groups.len(), shares.len(), names(v, "admins")) });
    for p in &people {
        let state = match (p.get("active").and_then(Value::as_bool) == Some(true), p.get("has_password").and_then(Value::as_bool) == Some(true), thai) {
            (false, _, true) => " (ปิด)",
            (false, _, false) => " (off)",
            (true, false, true) => " (ยังไม่มีรหัสผ่าน)",
            (true, false, false) => " (no password yet)",
            _ => "",
        };
        out.push(format!("  {:<20} {}{state}  [{}]", s(p, "login"), s(p, "display"), names(p, "in")));
    }
    for g in &groups {
        let mut members = names(g, "people");
        let inner = names(g, "groups");
        if !inner.is_empty() {
            members = if members.is_empty() { format!("+{inner}") } else { format!("{members}, +{inner}") };
        }
        out.push(format!("  @{:<19} {}  [{members}]", s(g, "name"), s(g, "display")));
    }
    for p in list("policies") {
        let mut parts = vec![];
        if let Some(n) = p.get("password_min").and_then(Value::as_u64) {
            parts.push(if thai { format!("รหัสผ่านอย่างน้อย {n} ตัว") } else { format!("passwords at least {n}") });
        }
        if let Some(n) = p.get("lock_minutes").and_then(Value::as_u64) {
            parts.push(if thai { format!("ล็อกจอเมื่อไม่ใช้ {n} นาที") } else { format!("lock after {n} min") });
        }
        let denied = names(&p, "deny_programs");
        if !denied.is_empty() {
            parts.push(if thai { format!("ห้ามใช้ {denied}") } else { format!("programs denied: {denied}") });
        }
        out.push(format!("  !{:<19} {}", s(&p, "who"), parts.join(", ")));
    }
    for sh in &shares {
        out.push(format!("  //{:<18} {}  {}", s(sh, "name"), s(sh, "display"), s(sh, "dir")));
        for r in sh.get("rules").and_then(Value::as_array).unwrap_or(&[]) {
            out.push(format!("      /{:<16} {:<12} {}", s(r, "path"), s(r, "who"), s(r, "level")));
        }
    }
    out
}

#[cfg(unix)]
fn call(cmd: &str, args: Vec<(String, Value)>) -> Result<Value, String> {
    phai_ipc::call_with(cmd, args, Some(std::time::Duration::from_secs(30))).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn call(_cmd: &str, _args: Vec<(String, Value)>) -> Result<Value, String> {
    Err("phaid runs on Linux".into())
}

fn done(r: Result<Value, String>, thai: bool, json: bool, show: impl Fn(&Value) -> Vec<String>) -> ExitCode {
    match r {
        Ok(v) if json => {
            println!("{}", v.to_json());
            ExitCode::SUCCESS
        }
        Ok(v) => {
            for l in show(&v) {
                println!("{l}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("phai: {}", half(&e, thai));
            ExitCode::FAILURE
        }
    }
}

pub fn run(words: &[&str], thai: bool, json: bool) -> ExitCode {
    let t = |x: &str| Value::from(x);
    match words {
        [] => done(call("dir-show", vec![]), thai, json, |v| lines(v, thai)),
        ["access", login, share, rest @ ..] if rest.len() <= 1 => {
            let mut a = vec![("login".into(), t(login)), ("share".into(), t(share))];
            if let [p] = rest {
                a.push(("path".into(), t(p)));
            }
            done(call("dir-access", a), thai, json, |v| vec![s(v, if thai { "thai" } else { "level" }).to_string()])
        }
        [op, kv @ ..] => {
            let mut stdin = || {
                let mut l = String::new();
                let _ = std::io::stdin().read_line(&mut l);
                l
            };
            match change_json(op, kv, &mut stdin) {
                Ok(change) => done(call("dir-change", vec![("change".into(), Value::from(change.as_str()))]), thai, json, |v| {
                    let mut l = vec![s(v, "done").to_string()];
                    if let Some(w) = v.get("system").and_then(Value::as_str) {
                        l.push(w.to_string());
                    }
                    l
                }),
                Err(e) => {
                    eprintln!("phai: {e}");
                    ExitCode::from(2)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_to_a_change() {
        let mut stdin = || "ความลับ12345\n".to_string();
        assert_eq!(change_json("add-person", &["login=somchai", "display=สมชาย ใจดี", "password=-"], &mut stdin).unwrap(), r#"{"op":"add-person","login":"somchai","display":"สมชาย ใจดี","password":"ความลับ12345"}"#);
        assert_eq!(change_json("set-person", &["login=a", "enabled=false", "expires=1800000000"], &mut stdin).unwrap(), r#"{"op":"set-person","login":"a","enabled":false,"expires":1800000000}"#);
        assert_eq!(change_json("set-person", &["login=a", "expires=null"], &mut stdin).unwrap(), r#"{"op":"set-person","login":"a","expires":null}"#);
        assert_eq!(change_json("set-policy", &["who=staff", "password_min=12", "lock_minutes=10", "deny_programs=foot, firefox"], &mut stdin).unwrap(), r#"{"op":"set-policy","who":"staff","password_min":12,"lock_minutes":10,"deny_programs":["foot","firefox"]}"#);
        assert_eq!(change_json("set-policy", &["who=*", "deny_programs="], &mut stdin).unwrap(), r#"{"op":"set-policy","who":"*","deny_programs":[]}"#);
        assert!(change_json("grant", &["share"], &mut stdin).is_err());
        assert_eq!(half("refused (x) | ทำไม่ได้", true), "ทำไม่ได้");
        assert_eq!(half("refused (x) | ทำไม่ได้", false), "refused (x)");
        let v = phai_json::parse(r#"{"people":[{"login":"somchai","display":"สมชาย","active":true,"has_password":true,"in":["admins"]}],"groups":[{"name":"admins","display":"ผู้ดูแล","people":["somchai"],"groups":["it"]}],"shares":[{"name":"Docs","display":"เอกสาร","dir":"/srv/share/Docs","rules":[{"path":"","who":"*","level":"read"}]}],"admins":["somchai"]}"#).unwrap();
        let l = lines(&v, false);
        assert_eq!(l[0], "1 people, 1 groups, 1 shares; admins: somchai");
        assert!(l[1].contains("somchai") && l[1].ends_with("[admins]"));
        assert!(l[2].ends_with("[somchai, +it]"));
        assert!(l[4].contains("read"));
    }
}
