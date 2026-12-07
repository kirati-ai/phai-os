//! The directory as Linux's own files on the Server (docs/directory.md, "ระบบไฟล์บังคับเองด้วย"):
//! each person a user, each group a group with every member at any depth (Linux's groups do not
//! nest), so the file system holds the line too. The directory's lines are those whose id is in
//! 19999-59999; every other line of the file is the system's and is kept as it is, in its place.
//!
//! - passwd: `login:x:uid:19999:display:/home/login:/sbin/nologin` (people sign in at a Desktop,
//!   not into the Server's shell; 19999 is `office`, everyone in the directory).
//! - group: `name:x:gid:a,b,c`, and `office:x:19999:` with everyone.
//! - shadow: `login:HASH:LASTCHANGE:0:99999:7::EXPIRE:`; a disabled account's hash starts with
//!   `!`; one that must change its password has LASTCHANGE 0.

use crate::{Directory, LAST_ID, OFFICE, OFFICE_GID};

const USERS_GID: u32 = OFFICE_GID;

fn ours_by_id(line: &str) -> bool {
    line.split(':').nth(2).and_then(|f| f.parse::<u32>().ok()).is_some_and(|id| (OFFICE_GID..=LAST_ID).contains(&id))
}

/// `old` with its directory lines taken out and `new` put at the end.
fn merge(old: &str, ours: impl Fn(&str) -> bool, new: Vec<String>) -> String {
    let mut out: String = old.lines().filter(|l| !ours(l)).map(|l| format!("{l}\n")).collect();
    for l in new {
        out += &l;
        out.push('\n');
    }
    out
}

/// A shown name as a passwd field: no ':' (the field's end) and no ',' (GECOS's).
fn gecos(display: &str) -> String {
    display.replace([':', ','], " ")
}

pub fn passwd(old: &str, d: &Directory) -> String {
    let lines = d.people.values().map(|p| format!("{}:x:{}:{USERS_GID}:{}:/home/{}:/sbin/nologin", p.login, p.uid, gecos(&p.display), p.login)).collect();
    merge(old, ours_by_id, lines)
}

pub fn group(old: &str, d: &Directory) -> String {
    let everyone = d.people.keys().map(String::as_str).collect::<Vec<_>>().join(",");
    let lines = std::iter::once(format!("{OFFICE}:x:{OFFICE_GID}:{everyone}")).chain(d.groups.values().map(|g| format!("{}:x:{}:{}", g.name, g.gid, d.people_in(&g.name).join(",")))).collect();
    merge(old, ours_by_id, lines)
}

/// `old_passwd` says which of `old`'s lines were the directory's (shadow has no ids).
pub fn shadow(old: &str, old_passwd: &str, d: &Directory, now: u64) -> String {
    let was_ours: std::collections::BTreeSet<&str> = old_passwd.lines().filter(|l| ours_by_id(l)).filter_map(|l| l.split(':').next()).collect();
    let today = now / 86400;
    let lines = d
        .people
        .values()
        .map(|p| {
            let hash = p.password.clone().unwrap_or_else(|| "*".into());
            let hash = if p.enabled { hash } else { format!("!{hash}") };
            let changed = if p.must_change { 0 } else { today };
            let expire = p.expires.map(|t| (t / 86400).to_string()).unwrap_or_default();
            format!("{}:{hash}:{changed}:0:99999:7::{expire}:", p.login)
        })
        .collect();
    merge(old, |l| l.split(':').next().is_some_and(|n| was_ours.contains(n) || d.people.contains_key(n)), lines)
}

/// Names the machine's own files hold (for [`Directory::reserve`]).
pub fn names(passwd: &str, group: &str) -> Vec<String> {
    passwd.lines().chain(group.lines()).filter(|l| !ours_by_id(l)).filter_map(|l| l.split(':').next()).filter(|n| !n.is_empty()).map(str::to_string).collect()
}
