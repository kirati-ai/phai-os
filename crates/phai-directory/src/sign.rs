//! Signing in at a Phai Desktop with an office account (docs/directory.md, step 3).
//!
//! - **On the Server** ([`Directory::sign_in`]): the password is checked against the directory;
//!   the answer is the person's [`Account`] (their name, uid and groups), never a hash. A name
//!   that is not there and a wrong password are the same answer, and take the same time, so a
//!   guesser learns no names; "turned off" is said only to someone who knew the password.
//! - **On the Desktop** ([`remember`], [`lock`]): a person who signed in is written into the
//!   Desktop's own passwd, group and shadow (ids 19999-59999 are the office's, as on the
//!   Server), with a hash the Desktop makes itself of the password just typed, so the person can
//!   sign in there again while the Server is away. The Server's answer is checked before a line
//!   is written: a name, a uid or a shown name that does not fit is refused, so no answer can add
//!   a line of its own making, or take a local account's name.

use crate::{good_display, good_name, Directory, Policy, FIRST_ID, LAST_ID, OFFICE, OFFICE_GID};
use phai_json::Value;

/// A person as a Desktop needs them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub login: String,
    pub display: String,
    pub uid: u32,
    /// Their groups at every depth: (name, gid, shown name).
    pub groups: Vec<(String, u32, String)>,
    /// They must set a new password before they work.
    pub must_change: bool,
    /// The office's policy for them, the strictest of their groups' (crate::policy).
    pub policy: Policy,
}

/// Why a sign-in is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum No {
    /// No such person, no password set, or a wrong one: one answer for all three.
    Wrong,
    /// The password was right, but the account is turned off or has expired.
    Off,
    /// Too many wrong tries for this name just now.
    TooFast,
}

impl No {
    pub fn word(self) -> &'static str {
        match self {
            No::Wrong => "wrong",
            No::Off => "off",
            No::TooFast => "too-fast",
        }
    }

    pub fn from_word(w: &str) -> Option<No> {
        [No::Wrong, No::Off, No::TooFast].into_iter().find(|n| n.word() == w)
    }

    pub fn thai(self) -> &'static str {
        match self {
            No::Wrong => "ชื่อหรือรหัสผ่านไม่ถูกต้อง",
            No::Off => "บัญชีนี้ถูกปิดอยู่ ติดต่อผู้ดูแลออฟฟิศ",
            No::TooFast => "ลองผิดหลายครั้งเกินไป รอสักครู่แล้วลองใหม่",
        }
    }
}

/// Checked against when there is no hash to check, so a missing name costs the same time.
pub const NOBODY: &str = "$6$phaiphaiphaiphai$Ue3kD6/2GbxiZ.HYzuqOELpNnPNMRvN0Ks3rTz4mY9PlAAD2/ahBi1dPQS9P8Yb0ACQ9aL7/kvK3yd5xEbdM51";

impl Directory {
    /// Checks `login`'s `password` at `now`.
    pub fn sign_in(&self, login: &str, password: &str, now: u64) -> Result<Account, No> {
        let p = self.people.get(login);
        let hash = p.and_then(|p| p.password.as_deref());
        let right = phai_crypto::shacrypt::verify(password.as_bytes(), hash.unwrap_or(NOBODY)) && hash.is_some();
        if !right {
            return Err(No::Wrong);
        }
        if !self.active(login, now) {
            return Err(No::Off);
        }
        Ok(self.account(login).expect("a person found above"))
    }

    /// `login`'s account as a Desktop is told it.
    pub fn account(&self, login: &str) -> Option<Account> {
        let p = self.people.get(login)?;
        let groups = self.groups_of(login).filter_map(|g| self.groups.get(g)).map(|g| (g.name.clone(), g.gid, g.display.clone())).collect();
        Some(Account { login: p.login.clone(), display: p.display.clone(), uid: p.uid, groups, must_change: p.must_change, policy: self.policy_for(login) })
    }
}

impl Account {
    pub fn to_value(&self) -> Value {
        let groups = self.groups.iter().map(|(n, g, d)| Value::object([("name", Value::from(n.as_str())), ("gid", Value::from(*g as u64)), ("display", Value::from(d.as_str()))])).collect();
        Value::object([
            ("login", Value::from(self.login.as_str())),
            ("display", Value::from(self.display.as_str())),
            ("uid", Value::from(self.uid as u64)),
            ("groups", Value::Array(groups)),
            ("must_change", Value::from(self.must_change)),
            ("policy", self.policy.to_value()),
        ])
    }

    /// Reads an account from a Server's answer, refusing anything that does not fit (a name
    /// Linux does not take, an id outside the office's, a shown name with a control character,
    /// more than 1000 groups).
    pub fn from_value(v: &Value) -> Result<Account, String> {
        let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string).ok_or_else(|| format!("{k} is missing"));
        let id = |v: &Value, k: &str| v.get(k).and_then(Value::as_u64).filter(|n| (FIRST_ID as u64..=LAST_ID as u64).contains(n)).map(|n| n as u32).ok_or_else(|| format!("{k} is not an office id"));
        let login = text(v, "login")?;
        let display = text(v, "display")?;
        if !good_name(&login) || login == OFFICE {
            return Err(format!("{login:?} is not a name"));
        }
        if !good_display(&display) {
            return Err("a shown name that does not fit".into());
        }
        let list = v.get("groups").and_then(Value::as_array).ok_or("groups is missing")?;
        if list.len() > 1000 {
            return Err("more than 1000 groups".into());
        }
        let mut groups = Vec::new();
        for g in list {
            let (name, gid, display) = (text(g, "name")?, id(g, "gid")?, text(g, "display")?);
            if !good_name(&name) || name == OFFICE || name == login || !good_display(&display) {
                return Err(format!("group {name:?} does not fit"));
            }
            if groups.iter().any(|(n, i, _)| *n == name || *i == gid) {
                return Err(format!("group {name:?} twice"));
            }
            groups.push((name, gid, display));
        }
        // an older Server sends none; a newer one may send settings this Desktop does not know yet
        let policy = match v.get("policy") {
            None | Some(Value::Null) => Policy::default(),
            Some(p) => Policy::from_value(p, false).map_err(|e| format!("policy: {e}"))?,
        };
        Ok(Account { uid: id(v, "uid")?, login, display, groups, must_change: v.get("must_change").and_then(Value::as_bool).unwrap_or(false), policy })
    }
}

// ---------------------------------------------------------------- on the Desktop

fn id_of(line: &str) -> Option<u32> {
    line.split(':').nth(2)?.parse().ok()
}

fn office_line(line: &str) -> bool {
    id_of(line).is_some_and(|id| (OFFICE_GID..=LAST_ID).contains(&id))
}

fn name_of(line: &str) -> &str {
    line.split(':').next().unwrap_or("")
}

/// A shown name as a passwd field (as on the Server).
fn gecos(display: &str) -> String {
    display.replace([':', ',', '\n'], " ")
}

/// Why a person cannot be remembered on this Desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Clash {
    /// A local account or group (not the office's) already has this name.
    Name(String),
}

impl Clash {
    pub fn thai(&self) -> String {
        match self {
            Clash::Name(n) => format!("เครื่องนี้มีบัญชีหรือกลุ่มชื่อ {n} ของตัวเองอยู่แล้ว ติดต่อผู้ดูแลออฟฟิศ"),
        }
    }
}

/// The Desktop's passwd, group and shadow with `a` in them, signed in with a password whose
/// Desktop-made hash is `hash`, on day `today`. Others remembered before stay; `a`'s old lines
/// (by name or by uid) and old group memberships are replaced by the Server's word.
pub fn remember(passwd: &str, group: &str, shadow: &str, a: &Account, hash: &str, today: u64) -> Result<(String, String, String), Clash> {
    // a local name is never taken over
    for l in passwd.lines().chain(group.lines()).filter(|l| !office_line(l)) {
        let n = name_of(l);
        if n == a.login || n == OFFICE || a.groups.iter().any(|g| g.0 == n) {
            return Err(Clash::Name(n.to_string()));
        }
    }
    // passwd: this person's old line out (by name or uid), the new one at the end
    let mut p: String = passwd.lines().filter(|l| !(office_line(l) && (name_of(l) == a.login || id_of(l) == Some(a.uid)))).map(|l| format!("{l}\n")).collect();
    p += &format!("{}:x:{}:{OFFICE_GID}:{}:/home/{}:/bin/sh\n", a.login, a.uid, gecos(&a.display), a.login);

    // group: every office line loses this person, a group of theirs gets them (and the Server's
    // name and gid for it), groups left with nobody go
    let mut kept: Vec<(String, u32, Vec<String>)> = Vec::new();
    let mut out = String::new();
    for l in group.lines() {
        if !office_line(l) {
            out += l;
            out.push('\n');
            continue;
        }
        let f: Vec<&str> = l.split(':').collect();
        let members: Vec<String> = f.get(3).unwrap_or(&"").split(',').map(str::trim).filter(|m| !m.is_empty() && *m != a.login).map(str::to_string).collect();
        let gid = id_of(l).unwrap_or(0);
        // a line the Server now names otherwise (same name another gid, or same gid another name) is the Server's to say
        if a.groups.iter().any(|g| (g.0 == f[0]) != (g.1 == gid)) {
            continue;
        }
        kept.push((f[0].to_string(), gid, members));
    }
    let mut want: Vec<(String, u32)> = vec![(OFFICE.to_string(), OFFICE_GID)];
    want.extend(a.groups.iter().map(|g| (g.0.clone(), g.1)));
    for (n, gid) in want {
        match kept.iter_mut().find(|k| k.0 == n && k.1 == gid) {
            Some(k) => k.2.push(a.login.clone()),
            None => kept.push((n, gid, vec![a.login.clone()])),
        }
    }
    for (n, gid, members) in kept {
        if members.is_empty() && gid != OFFICE_GID {
            continue;
        }
        out += &format!("{n}:x:{gid}:{}\n", members.join(","));
    }

    // shadow: the line whose name is this person's, if passwd says it was the office's or it
    // is new; a local line of that name cannot be (refused above)
    let mut s: String = shadow.lines().filter(|l| name_of(l) != a.login).map(|l| format!("{l}\n")).collect();
    s += &format!("{}:{}:{today}:0:99999:7:::\n", a.login, hash.replace([':', '\n'], ""));
    Ok((p, out, s))
}

/// The shadow with `login`'s office password made unusable (the Server said the account is
/// off): `!` before the hash, as `passwd -l` does. Only an office person's line, by passwd.
pub fn lock(passwd: &str, shadow: &str, login: &str) -> String {
    let office = passwd.lines().any(|l| office_line(l) && name_of(l) == login);
    shadow
        .lines()
        .map(|l| {
            let f: Vec<&str> = l.splitn(3, ':').collect();
            if office && f.len() == 3 && f[0] == login && !f[1].starts_with('!') {
                format!("{}:!{}:{}\n", f[0], f[1], f[2])
            } else {
                format!("{l}\n")
            }
        })
        .collect()
}

/// The office's people remembered in `passwd` (a machine leaving its office locks them all).
pub fn office_people(passwd: &str) -> Vec<String> {
    passwd.lines().filter(|l| office_line(l)).map(|l| name_of(l).to_string()).filter(|n| !n.is_empty()).collect()
}

/// `login`'s own group (the fourth field of its passwd line).
pub fn primary_gid(passwd: &str, login: &str) -> Option<u32> {
    passwd.lines().find(|l| name_of(l) == login).and_then(|l| l.split(':').nth(3)).and_then(|g| g.parse().ok())
}

/// Whether `login` is an office person on this machine (their passwd line is in the office's ids).
pub fn is_office(passwd: &str, login: &str) -> bool {
    passwd.lines().any(|l| office_line(l) && name_of(l) == login)
}
