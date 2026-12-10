//! `phai-directory`: Phai Directory, Phai Server's directory (docs/directory.md, blueprint 7.1 decision 49):
//! people, groups (nested, never in a loop), the office's admins, shared folders and who may do
//! what in them. Every change is a [`Change`], checked as a whole before it is kept, and written
//! as one line of the audit log. Kept as one JSON file by `phaid`.
//!
//! The rules:
//! - A name (a person's login or a group's) is one namespace, as Linux's own names: a-z, 0-9,
//!   '_' and '-', starting with a letter or '_', at most 32. A shown name may be Thai.
//! - Ids (Linux uid and gid) come from 20000 up and are never given twice, even after a delete.
//! - A group in a group is fine; a loop is refused when it would be made.
//! - Rights on a share or a folder in it: deny, read, read-write, manage, for a person, a group or
//!   everyone. Deny wins; otherwise the most any rule gives, the folder's own and those above it.
//! - The group `admins` (ผู้ดูแลออฟฟิศ) is always there; no change may leave it with no one enabled.
//! - Deleting a person or a group takes every membership and right of theirs with it: nothing is
//!   left pointing at a name that is gone (or at the next one given that name).
//! - A policy ([`policy`]) is for a group or for everyone; a person gets the strictest of theirs.

use phai_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub mod acl;
pub mod linux;
pub mod policy;
pub mod sign;
pub use policy::Policy;
#[cfg(test)]
mod tests;

/// The admins' group, always there.
pub const ADMINS: &str = "admins";
/// Everyone with an enabled account, in a rule.
pub const EVERYONE: &str = "*";
/// The group of everyone in the directory (`office`): each person's own group, so a right for
/// everyone (`*`) reaches them and not the Server's local users.
pub const OFFICE_GID: u32 = 19999;
pub const OFFICE: &str = "office";
/// The first id given.
pub const FIRST_ID: u32 = 20000;
/// The last (then the directory is full).
pub const LAST_ID: u32 = 59999;
/// Rules one share may hold.
pub const MAX_RULES: usize = 1000;
/// The file's version.
pub const VERSION: u64 = 1;

/// Why a change was refused (English for the console and the log; the pages say it in Thai).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    BadName(String),
    BadDisplay,
    BadPath(String),
    Taken(String),
    Reserved(String),
    NoSuch(String),
    Builtin(String),
    Loop { group: String, member: String },
    LastAdmin,
    Full,
    TooManyRules,
    BadFile(String),
    BadPolicy(String),
    /// A password shorter than the person's policy allows.
    Short(usize),
    /// A share's folder that is the system's, or holds one of the system's ([`SYSTEM_FOLDERS`]).
    SystemFolder(String),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::BadName(n) => write!(f, "{n:?} is not a name (a-z, 0-9, _ and -, starting with a letter, at most 32)"),
            Refused::BadDisplay => write!(f, "a shown name is 1 to 128 letters, with no control characters"),
            Refused::BadPath(p) => write!(f, "{p:?} is not a folder in a share"),
            Refused::Taken(n) => write!(f, "{n:?} is taken"),
            Refused::Reserved(n) => write!(f, "{n:?} belongs to the system"),
            Refused::NoSuch(n) => write!(f, "no {n:?}"),
            Refused::Builtin(n) => write!(f, "{n:?} is built in and stays"),
            Refused::Loop { group, member } => write!(f, "{member} already holds {group}: a loop"),
            Refused::LastAdmin => write!(f, "that would leave the office with no admin"),
            Refused::Full => write!(f, "no ids left"),
            Refused::TooManyRules => write!(f, "a share holds at most {MAX_RULES} rules"),
            Refused::BadFile(w) => write!(f, "the directory's file: {w}"),
            Refused::BadPolicy(w) => write!(f, "a policy: {w}"),
            Refused::Short(n) => write!(f, "a password is at least {n} letters here"),
            Refused::SystemFolder(p) => write!(f, "{p:?} is the system's or holds the system's folders: it is not shared"),
        }
    }
}

impl Refused {
    /// The words a person reads.
    pub fn thai(&self) -> String {
        match self {
            Refused::BadName(n) => format!("“{n}” ใช้เป็นชื่อไม่ได้ (a-z 0-9 _ - ขึ้นต้นด้วยตัวอักษร ยาวไม่เกิน 32)"),
            Refused::BadDisplay => "ชื่อที่แสดงยาว 1-128 ตัว และไม่มีอักขระควบคุม".into(),
            Refused::BadPath(p) => format!("“{p}” ไม่ใช่โฟลเดอร์ในแชร์"),
            Refused::SystemFolder(p) => format!("“{p}” เป็นโฟลเดอร์ของระบบ หรือมีโฟลเดอร์ของระบบอยู่ข้างใน แชร์ไม่ได้"),
            Refused::Taken(n) => format!("ชื่อ “{n}” มีอยู่แล้ว"),
            Refused::Reserved(n) => format!("ชื่อ “{n}” เป็นของระบบ"),
            Refused::NoSuch(n) => format!("ไม่มี “{n}”"),
            Refused::Builtin(n) => format!("“{n}” เป็นของที่มีมากับระบบ ลบหรือเปลี่ยนไม่ได้"),
            Refused::Loop { group, member } => format!("ใส่ไม่ได้: “{member}” มี “{group}” อยู่ข้างในแล้ว จะวนกัน"),
            Refused::LastAdmin => "ทำไม่ได้: ออฟฟิศจะไม่เหลือผู้ดูแลเลย".into(),
            Refused::Full => "เลขประจำตัวหมดแล้ว".into(),
            Refused::TooManyRules => format!("แชร์หนึ่งมีสิทธิ์ได้ไม่เกิน {MAX_RULES} รายการ"),
            Refused::BadFile(w) => format!("ไฟล์ directory เสีย: {w}"),
            Refused::BadPolicy(w) => format!("นโยบายไม่ถูกต้อง: {w}"),
            Refused::Short(n) => format!("รหัสผ่านต้องยาวอย่างน้อย {n} ตัว"),
        }
    }
}

/// What a rule gives. `Deny` takes away whatever any other rule gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    None,
    Read,
    ReadWrite,
    Manage,
    Deny,
}

impl Level {
    pub fn word(self) -> &'static str {
        match self {
            Level::None => "none",
            Level::Read => "read",
            Level::ReadWrite => "read-write",
            Level::Manage => "manage",
            Level::Deny => "deny",
        }
    }

    pub fn from_word(w: &str) -> Option<Level> {
        [Level::None, Level::Read, Level::ReadWrite, Level::Manage, Level::Deny].into_iter().find(|l| l.word() == w)
    }

    pub fn thai(self) -> &'static str {
        match self {
            Level::None => "ไม่มีสิทธิ์",
            Level::Read => "อ่าน",
            Level::ReadWrite => "อ่านเขียน",
            Level::Manage => "จัดการ",
            Level::Deny => "ห้าม",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub login: String,
    pub display: String,
    pub uid: u32,
    pub enabled: bool,
    /// The account ends at this time (seconds since 1970).
    pub expires: Option<u64>,
    /// Asked for a new password at the next sign-in.
    pub must_change: bool,
    /// SHA-512 crypt (`$6$...`), or none yet (cannot sign in).
    pub password: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub name: String,
    pub display: String,
    pub gid: u32,
    /// People in it, by login.
    pub people: BTreeSet<String>,
    /// Groups in it, by name.
    pub groups: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// The folder in the share ("" for the share itself), as "a/b".
    pub path: String,
    /// A login, a group's name, or [`EVERYONE`].
    pub who: String,
    pub level: Level,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Share {
    pub name: String,
    pub display: String,
    /// Where it is on the Server (`/srv/share/NAME` unless set).
    pub dir: String,
    pub rules: Vec<Rule>,
}

/// One change, as the pages and `phai dir` ask for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    AddPerson { login: String, display: String, password: Option<String> },
    SetPerson { login: String, display: Option<String>, enabled: Option<bool>, expires: Option<Option<u64>>, must_change: Option<bool> },
    SetPassword { login: String, hash: String },
    RemovePerson { login: String },
    AddGroup { name: String, display: String },
    SetGroup { name: String, display: String },
    RemoveGroup { name: String },
    AddMember { group: String, member: String },
    RemoveMember { group: String, member: String },
    AddShare { name: String, display: String, dir: Option<String> },
    RemoveShare { name: String },
    /// Sets the rule for `who` on `path` (replacing theirs there); `Level::None` removes it.
    Grant { share: String, path: String, who: String, level: Level },
    /// Sets the policy of a group or of everyone (`*`), replacing theirs; an empty one removes it.
    SetPolicy { who: String, policy: Policy },
}

impl Change {
    /// One line for the audit log; never a password or its hash.
    pub fn describe(&self) -> String {
        match self {
            Change::AddPerson { login, display, password } => format!("add person {login} ({display}){}", if password.is_some() { " with a password" } else { "" }),
            Change::SetPerson { login, display, enabled, expires, must_change } => {
                let mut s = format!("set person {login}:");
                if let Some(d) = display {
                    s += &format!(" display {d:?}");
                }
                if let Some(e) = enabled {
                    s += if *e { " enabled" } else { " disabled" };
                }
                if let Some(x) = expires {
                    s += &match x {
                        Some(t) => format!(" expires {t}"),
                        None => " never expires".into(),
                    };
                }
                if let Some(m) = must_change {
                    s += if *m { " must change password" } else { " need not change password" };
                }
                s
            }
            Change::SetPassword { login, .. } => format!("new password for {login}"),
            Change::RemovePerson { login } => format!("remove person {login}"),
            Change::AddGroup { name, display } => format!("add group {name} ({display})"),
            Change::SetGroup { name, display } => format!("set group {name}: display {display:?}"),
            Change::RemoveGroup { name } => format!("remove group {name}"),
            Change::AddMember { group, member } => format!("put {member} in {group}"),
            Change::RemoveMember { group, member } => format!("take {member} out of {group}"),
            Change::AddShare { name, display, dir } => format!("add share {name} ({display}) at {}", dir.clone().unwrap_or_else(|| default_dir(name))),
            Change::RemoveShare { name } => format!("remove share {name}"),
            Change::Grant { share, path, who, level } => format!("{who} on {share}/{path}: {}", level.word()),
            Change::SetPolicy { who, policy } => format!("policy of {who}: {}", policy.describe()),
        }
    }
}

pub fn default_dir(share: &str) -> String {
    format!("/srv/share/{share}")
}

/// The system's folders no share may be, be inside, or hold (the audit of 2026-12-10, HIGH-04):
/// a share at /etc, /var (it holds /var/backups) or /root would put the password hashes, the
/// keys or the backups within reach of whoever the share's rules let in.
pub const SYSTEM_FOLDERS: &[&str] = &[
    "/bin", "/boot", "/dev", "/etc", "/lib", "/lib64", "/proc", "/root", "/run", "/sbin", "/sys", "/usr",
    "/var/backups", "/var/lib/phai", "/var/lib/phai-dns", "/var/lib/phai-dhcp", "/var/log", "/var/spool", "/var/cache/apk", "/var/lib/apk",
];

/// Whether a share may be at `dir` (absolute, made plain by [`good_path`]): not one of
/// [`SYSTEM_FOLDERS`], nor inside one, nor above one.
pub fn shareable(dir: &str) -> bool {
    let d = dir.trim_end_matches('/');
    !d.is_empty() && !SYSTEM_FOLDERS.iter().any(|s| covers(&s[1..], &d[1..]) || covers(&d[1..], &s[1..]))
}

/// A login or a group's name.
pub fn good_name(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty() && b.len() <= 32 && (b[0].is_ascii_lowercase() || b[0] == b'_') && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_' || *c == b'-')
}

/// A share's name: letters, digits, '_', '-' and '.', starting with a letter or digit, at most 32
/// (Windows sees it too, through phai-smb; no two differ only in case).
pub fn good_share(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty() && b.len() <= 32 && b[0].is_ascii_alphanumeric() && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.'))
}

pub(crate) fn good_display(d: &str) -> bool {
    let n = d.chars().count();
    (1..=128).contains(&n) && !d.chars().any(char::is_control) && d.trim() == d
}

/// A folder in a share: "" or "a/b", no "." or "..", no empty part, each part at most 255 bytes.
pub fn good_path(p: &str) -> bool {
    p.is_empty() || p.split('/').all(|c| !c.is_empty() && c != "." && c != ".." && c.len() <= 255 && !c.contains('\0'))
}

/// `a` is `b` or a folder above it.
fn covers(a: &str, b: &str) -> bool {
    a.is_empty() || a == b || (b.len() > a.len() && b.starts_with(a) && b.as_bytes()[a.len()] == b'/')
}

/// The Linux names a directory name may not take (Alpine's own accounts and groups, and the
/// usual ones), on top of those `phaid` finds in /etc/passwd and /etc/group.
pub const SYSTEM_NAMES: &[&str] = &[
    OFFICE, "root", "bin", "daemon", "adm", "lp", "sync", "shutdown", "halt", "mail", "news", "uucp", "operator", "man", "postmaster", "cron", "ftp", "sshd", "at", "squid", "xfs", "games", "cyrus", "vpopmail", "ntp", "smmsp", "guest", "nobody", "nogroup", "wheel", "users", "sys", "tty", "disk", "mem", "kmem", "floppy", "audio", "cdrom", "dialout", "tape", "video", "netdev", "kvm", "input", "render", "readproc", "abuild", "utmp", "ping", "shadow", "www-data", "messagebus", "polkitd", "dhcp", "chrony", "nginx", "apache", "mysql", "postgres", "plugdev", "lpadmin", "scanner", "sgx", "seat",
];

/// The directory.
#[derive(Debug, Clone)]
pub struct Directory {
    pub people: BTreeMap<String, Person>,
    pub groups: BTreeMap<String, Group>,
    pub shares: BTreeMap<String, Share>,
    /// Policies, by group or [`EVERYONE`].
    pub policies: BTreeMap<String, Policy>,
    next_id: u32,
    /// Names the system has (not saved): refused for people and groups.
    reserved: BTreeSet<String>,
    /// Each person's groups, every level of nesting: made again after each change, never on a
    /// question (docs/directory.md: once per change).
    groups_of: BTreeMap<String, BTreeSet<String>>,
}

impl Default for Directory {
    fn default() -> Directory {
        Directory::new()
    }
}

impl Directory {
    /// A new directory: only the admins' group.
    pub fn new() -> Directory {
        let mut d = Directory { people: BTreeMap::new(), groups: BTreeMap::new(), shares: BTreeMap::new(), policies: BTreeMap::new(), next_id: FIRST_ID + 1, reserved: SYSTEM_NAMES.iter().map(|s| s.to_string()).collect(), groups_of: BTreeMap::new() };
        d.groups.insert(ADMINS.into(), Group { name: ADMINS.into(), display: "ผู้ดูแลออฟฟิศ".into(), gid: FIRST_ID, people: BTreeSet::new(), groups: BTreeSet::new() });
        d
    }

    /// Adds names the machine's own /etc/passwd and /etc/group hold. Names the directory has
    /// already are not reserved (they are its own, written there by phaid).
    pub fn reserve<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        for n in names {
            if !self.people.contains_key(n) && !self.groups.contains_key(n) {
                self.reserved.insert(n.to_string());
            }
        }
    }

    fn name_free(&self, n: &str) -> Result<(), Refused> {
        if !good_name(n) {
            return Err(Refused::BadName(n.into()));
        }
        if self.reserved.contains(n) {
            return Err(Refused::Reserved(n.into()));
        }
        if self.people.contains_key(n) || self.groups.contains_key(n) {
            return Err(Refused::Taken(n.into()));
        }
        Ok(())
    }

    fn take_id(&mut self) -> Result<u32, Refused> {
        if self.next_id > LAST_ID {
            return Err(Refused::Full);
        }
        self.next_id += 1;
        Ok(self.next_id - 1)
    }

    /// The groups `login` is in, at any depth.
    pub fn groups_of(&self, login: &str) -> impl Iterator<Item = &str> {
        self.groups_of.get(login).into_iter().flatten().map(String::as_str)
    }

    /// Everyone in `group`, at any depth.
    pub fn people_in(&self, group: &str) -> Vec<&str> {
        self.groups_of.iter().filter(|(_, gs)| gs.contains(group)).map(|(p, _)| p.as_str()).collect()
    }

    /// `outer` holds `inner` at some depth (or is it).
    pub fn holds(&self, outer: &str, inner: &str) -> bool {
        let mut seen = BTreeSet::new();
        let mut stack = vec![outer];
        while let Some(g) = stack.pop() {
            if g == inner {
                return true;
            }
            if seen.insert(g) {
                if let Some(grp) = self.groups.get(g) {
                    stack.extend(grp.groups.iter().map(String::as_str));
                }
            }
        }
        false
    }

    /// Each person's groups, made once: each group's people at every depth, memoized, then
    /// turned around. O(groups + memberships + the people they come to).
    fn rebuild(&mut self) {
        fn all<'a>(g: &'a str, d: &'a Directory, memo: &mut BTreeMap<&'a str, BTreeSet<&'a str>>, on_path: &mut BTreeSet<&'a str>) -> BTreeSet<&'a str> {
            if let Some(m) = memo.get(g) {
                return m.clone();
            }
            let mut out = BTreeSet::new();
            if let Some(grp) = d.groups.get(g) {
                // a loop cannot be made by a change; a hand-edited file could hold one: stopped here
                if on_path.insert(g) {
                    out.extend(grp.people.iter().map(String::as_str));
                    for c in &grp.groups {
                        out.extend(all(c, d, memo, on_path));
                    }
                    on_path.remove(g);
                }
            }
            memo.insert(g, out.clone());
            out
        }
        let mut memo = BTreeMap::new();
        let mut groups_of: BTreeMap<String, BTreeSet<String>> = self.people.keys().map(|p| (p.clone(), BTreeSet::new())).collect();
        for g in self.groups.keys() {
            for p in all(g, self, &mut memo, &mut BTreeSet::new()) {
                if let Some(set) = groups_of.get_mut(p) {
                    set.insert(g.clone());
                }
            }
        }
        self.groups_of = groups_of;
    }

    /// May this person sign in at `now`?
    pub fn active(&self, login: &str, now: u64) -> bool {
        self.people.get(login).is_some_and(|p| p.enabled && p.expires.is_none_or(|t| now < t))
    }

    /// Enabled people who are admins (at any depth).
    pub fn admins(&self, now: u64) -> Vec<&str> {
        self.people_in(ADMINS).into_iter().filter(|p| self.active(p, now)).collect()
    }

    /// What `login` may do in `path` of `share` at `now`.
    pub fn access(&self, login: &str, share: &str, path: &str, now: u64) -> Level {
        let (Some(s), true) = (self.shares.get(share), self.active(login, now)) else { return Level::None };
        let mine = |who: &str| who == login || who == EVERYONE || self.groups_of.get(login).is_some_and(|g| g.contains(who));
        let mut best = Level::None;
        for r in s.rules.iter().filter(|r| covers(&r.path, path) && mine(&r.who)) {
            if r.level == Level::Deny {
                return Level::None;
            }
            best = best.max(r.level);
        }
        best
    }

    /// The policy `login` works under: everyone's and their groups' at every depth, the
    /// strictest of each. A name not (yet) in the directory gets everyone's.
    pub fn policy_for(&self, login: &str) -> Policy {
        let mut p = self.policies.get(EVERYONE).cloned().unwrap_or_default();
        for g in self.groups_of(login) {
            if let Some(q) = self.policies.get(g) {
                p.merge(q);
            }
        }
        p
    }

    /// Whether `password` (as typed) is long enough for `login`'s policy.
    pub fn password_ok(&self, login: &str, password: &str) -> Result<(), Refused> {
        let least = self.policy_for(login).least_password();
        if password.chars().count() < least {
            return Err(Refused::Short(least));
        }
        Ok(())
    }

    /// Where `name` (a person or a group) is used: groups it is in, rights it has. Shown before
    /// a delete, which takes them all away together.
    pub fn uses(&self, name: &str) -> Vec<String> {
        let mut out: Vec<String> = self.groups.values().filter(|g| g.people.contains(name) || g.groups.contains(name)).map(|g| format!("member of {}", g.name)).collect();
        if let Some(p) = self.policies.get(name) {
            out.push(format!("policy: {}", p.describe()));
        }
        for s in self.shares.values() {
            for r in s.rules.iter().filter(|r| r.who == name) {
                out.push(format!("{} on {}/{}", r.level.word(), s.name, r.path));
            }
        }
        out
    }

    /// Makes the change if it is right; on refusal nothing has changed. `now` is for the
    /// admins' rule (an account that has run out is not an admin).
    pub fn apply(&mut self, c: &Change, now: u64) -> Result<(), Refused> {
        let mut next = self.clone();
        next.change(c)?;
        next.rebuild();
        if !self.admins(now).is_empty() && next.admins(now).is_empty() {
            return Err(Refused::LastAdmin);
        }
        *self = next;
        Ok(())
    }

    fn person(&mut self, login: &str) -> Result<&mut Person, Refused> {
        self.people.get_mut(login).ok_or_else(|| Refused::NoSuch(login.into()))
    }

    fn share(&mut self, name: &str) -> Result<&mut Share, Refused> {
        self.shares.get_mut(name).ok_or_else(|| Refused::NoSuch(name.into()))
    }

    fn change(&mut self, c: &Change) -> Result<(), Refused> {
        match c {
            Change::AddPerson { login, display, password } => {
                self.name_free(login)?;
                if !good_display(display) {
                    return Err(Refused::BadDisplay);
                }
                let uid = self.take_id()?;
                self.people.insert(login.clone(), Person { login: login.clone(), display: display.clone(), uid, enabled: true, expires: None, must_change: password.is_none(), password: password.clone() });
            }
            Change::SetPerson { login, display, enabled, expires, must_change } => {
                if display.as_deref().is_some_and(|d| !good_display(d)) {
                    return Err(Refused::BadDisplay);
                }
                let p = self.person(login)?;
                if let Some(d) = display {
                    p.display = d.clone();
                }
                if let Some(e) = enabled {
                    p.enabled = *e;
                }
                if let Some(x) = expires {
                    p.expires = *x;
                }
                if let Some(m) = must_change {
                    p.must_change = *m;
                }
            }
            Change::SetPassword { login, hash } => {
                if !hash.starts_with("$6$") || hash.contains([':', '\n']) {
                    return Err(Refused::BadFile("a password hash is SHA-512 crypt".into()));
                }
                self.person(login)?.password = Some(hash.clone());
            }
            Change::RemovePerson { login } => {
                self.people.remove(login).ok_or_else(|| Refused::NoSuch(login.clone()))?;
                self.forget(login);
            }
            Change::AddGroup { name, display } => {
                self.name_free(name)?;
                if !good_display(display) {
                    return Err(Refused::BadDisplay);
                }
                let gid = self.take_id()?;
                self.groups.insert(name.clone(), Group { name: name.clone(), display: display.clone(), gid, people: BTreeSet::new(), groups: BTreeSet::new() });
            }
            Change::SetGroup { name, display } => {
                if !good_display(display) {
                    return Err(Refused::BadDisplay);
                }
                self.groups.get_mut(name).ok_or_else(|| Refused::NoSuch(name.clone()))?.display = display.clone();
            }
            Change::RemoveGroup { name } => {
                if name == ADMINS {
                    return Err(Refused::Builtin(name.clone()));
                }
                self.groups.remove(name).ok_or_else(|| Refused::NoSuch(name.clone()))?;
                self.forget(name);
            }
            Change::AddMember { group, member } => {
                if !self.groups.contains_key(group) {
                    return Err(Refused::NoSuch(group.clone()));
                }
                if self.people.contains_key(member) {
                    self.groups.get_mut(group).unwrap().people.insert(member.clone());
                } else if self.groups.contains_key(member) {
                    if self.holds(member, group) {
                        return Err(Refused::Loop { group: group.clone(), member: member.clone() });
                    }
                    self.groups.get_mut(group).unwrap().groups.insert(member.clone());
                } else {
                    return Err(Refused::NoSuch(member.clone()));
                }
            }
            Change::RemoveMember { group, member } => {
                let g = self.groups.get_mut(group).ok_or_else(|| Refused::NoSuch(group.clone()))?;
                if !g.people.remove(member) && !g.groups.remove(member) {
                    return Err(Refused::NoSuch(format!("{member} in {group}")));
                }
            }
            Change::AddShare { name, display, dir } => {
                if !good_share(name) {
                    return Err(Refused::BadName(name.clone()));
                }
                if self.shares.keys().any(|s| s.eq_ignore_ascii_case(name)) {
                    return Err(Refused::Taken(name.clone()));
                }
                if !good_display(display) {
                    return Err(Refused::BadDisplay);
                }
                let dir = dir.clone().unwrap_or_else(|| default_dir(name));
                if !dir.starts_with('/') || !good_path(&dir[1..]) || dir == "/" {
                    return Err(Refused::BadPath(dir));
                }
                if !shareable(&dir) {
                    return Err(Refused::SystemFolder(dir));
                }
                self.shares.insert(name.clone(), Share { name: name.clone(), display: display.clone(), dir, rules: vec![] });
            }
            Change::RemoveShare { name } => {
                self.shares.remove(name).ok_or_else(|| Refused::NoSuch(name.clone()))?;
            }
            Change::Grant { share, path, who, level } => {
                if !good_path(path) {
                    return Err(Refused::BadPath(path.clone()));
                }
                if who != EVERYONE && !self.people.contains_key(who) && !self.groups.contains_key(who) {
                    return Err(Refused::NoSuch(who.clone()));
                }
                let s = self.share(share)?;
                s.rules.retain(|r| !(r.path == *path && r.who == *who));
                if *level != Level::None {
                    if s.rules.len() >= MAX_RULES {
                        return Err(Refused::TooManyRules);
                    }
                    s.rules.push(Rule { path: path.clone(), who: who.clone(), level: *level });
                }
            }
            Change::SetPolicy { who, policy } => {
                if who != EVERYONE && !self.groups.contains_key(who) {
                    return Err(if self.people.contains_key(who) { Refused::BadPolicy("a policy is for a group or everyone (*), not one person".into()) } else { Refused::NoSuch(who.clone()) });
                }
                policy.check()?;
                if policy.is_empty() {
                    self.policies.remove(who);
                } else {
                    self.policies.insert(who.clone(), policy.clone());
                }
            }
        }
        Ok(())
    }

    /// Takes away every membership and right of a name that is gone.
    fn forget(&mut self, name: &str) {
        for g in self.groups.values_mut() {
            g.people.remove(name);
            g.groups.remove(name);
        }
        for s in self.shares.values_mut() {
            s.rules.retain(|r| r.who != name);
        }
        self.policies.remove(name);
    }

    // ------------------------------------------------------------ the file

    pub fn to_value(&self) -> Value {
        let names = |s: &BTreeSet<String>| Value::Array(s.iter().map(|n| Value::from(n.as_str())).collect());
        let people = self.people.values().map(|p| {
            let mut m = vec![
                ("login", Value::from(p.login.as_str())),
                ("display", Value::from(p.display.as_str())),
                ("uid", Value::from(p.uid as u64)),
                ("enabled", Value::from(p.enabled)),
                ("must_change", Value::from(p.must_change)),
            ];
            if let Some(t) = p.expires {
                m.push(("expires", Value::from(t)));
            }
            if let Some(h) = &p.password {
                m.push(("password", Value::from(h.as_str())));
            }
            Value::object(m)
        });
        let groups = self.groups.values().map(|g| Value::object([("name", Value::from(g.name.as_str())), ("display", Value::from(g.display.as_str())), ("gid", Value::from(g.gid as u64)), ("people", names(&g.people)), ("groups", names(&g.groups))]));
        let shares = self.shares.values().map(|s| {
            let rules = s.rules.iter().map(|r| Value::object([("path", Value::from(r.path.as_str())), ("who", Value::from(r.who.as_str())), ("level", Value::from(r.level.word()))])).collect();
            Value::object([("name", Value::from(s.name.as_str())), ("display", Value::from(s.display.as_str())), ("dir", Value::from(s.dir.as_str())), ("rules", Value::Array(rules))])
        });
        Value::object([
            ("v", Value::from(VERSION)),
            ("next_id", Value::from(self.next_id as u64)),
            ("people", Value::Array(people.collect())),
            ("groups", Value::Array(groups.collect())),
            ("shares", Value::Array(shares.collect())),
            ("policies", Value::Array(self.policies.iter().map(|(who, p)| {
                let mut v = p.to_value();
                if let Value::Object(m) = &mut v {
                    m.insert(0, ("who".into(), Value::from(who.as_str())));
                }
                v
            }).collect())),
        ])
    }

    /// Reads the file. Everything is checked as a change would be: a file edited by hand that
    /// breaks a rule (a bad name, two of one id, a member that is not there, a loop) is refused
    /// whole, with what is wrong, and `phaid` keeps the last good one.
    pub fn from_value(v: &Value) -> Result<Directory, Refused> {
        let bad = |w: &str| Refused::BadFile(w.into());
        if v.get("v").and_then(Value::as_u64) != Some(VERSION) {
            return Err(bad("not version 1"));
        }
        let s = |o: &Value, k: &str| o.get(k).and_then(Value::as_str).map(str::to_string).ok_or_else(|| bad(&format!("no {k}")));
        let list = |o: &Value, k: &str| o.get(k).and_then(Value::as_array).map(|a| a.to_vec()).unwrap_or_default();
        let id = |o: &Value, k: &str| o.get(k).and_then(Value::as_u64).filter(|n| (FIRST_ID as u64..=LAST_ID as u64).contains(n)).map(|n| n as u32).ok_or_else(|| bad(&format!("{k} out of range")));
        let mut d = Directory::new();
        d.groups.clear();
        d.next_id = v.get("next_id").and_then(Value::as_u64).filter(|n| *n > FIRST_ID as u64 && *n <= LAST_ID as u64 + 1).ok_or_else(|| bad("next_id"))? as u32;
        let mut ids = BTreeSet::new();
        let mut fresh = |n: u32, d: &Directory| if n >= d.next_id || !ids.insert(n) { Err(bad(&format!("id {n} given twice or not yet given"))) } else { Ok(n) };
        for p in list(v, "people") {
            let login = s(&p, "login")?;
            d.name_free(&login)?;
            let display = s(&p, "display")?;
            if !good_display(&display) {
                return Err(Refused::BadDisplay);
            }
            let uid = fresh(id(&p, "uid")?, &d)?;
            let password = p.get("password").and_then(Value::as_str).map(str::to_string);
            if password.as_deref().is_some_and(|h| !h.starts_with("$6$") || h.contains([':', '\n'])) {
                return Err(bad("a password that is not SHA-512 crypt"));
            }
            d.people.insert(login.clone(), Person { login, display, uid, enabled: p.get("enabled").and_then(Value::as_bool).unwrap_or(false), expires: p.get("expires").and_then(Value::as_u64), must_change: p.get("must_change").and_then(Value::as_bool).unwrap_or(true), password });
        }
        let mut nested = vec![];
        for g in list(v, "groups") {
            let name = s(&g, "name")?;
            if name != ADMINS {
                d.name_free(&name)?;
            } else if d.groups.contains_key(ADMINS) {
                return Err(Refused::Taken(name));
            }
            let display = s(&g, "display")?;
            if !good_display(&display) {
                return Err(Refused::BadDisplay);
            }
            let gid = if name == ADMINS { FIRST_ID } else { fresh(id(&g, "gid")?, &d)? };
            let names = |k: &str| list(&g, k).iter().map(|x| x.as_str().map(str::to_string).ok_or_else(|| bad(k))).collect::<Result<BTreeSet<_>, _>>();
            let people = names("people")?;
            if let Some(p) = people.iter().find(|p| !d.people.contains_key(*p)) {
                return Err(Refused::NoSuch(p.clone()));
            }
            nested.push((name.clone(), names("groups")?));
            d.groups.insert(name.clone(), Group { name, display, gid, people, groups: BTreeSet::new() });
        }
        if !d.groups.contains_key(ADMINS) {
            return Err(bad("no admins group"));
        }
        // groups in groups, each through the same loop check as a change
        for (g, inner) in nested {
            for m in inner {
                if !d.groups.contains_key(&m) {
                    return Err(Refused::NoSuch(m));
                }
                d.change(&Change::AddMember { group: g.clone(), member: m })?;
            }
        }
        for sh in list(v, "shares") {
            let name = s(&sh, "name")?;
            d.change(&Change::AddShare { name: name.clone(), display: s(&sh, "display")?, dir: Some(s(&sh, "dir")?) })?;
            for r in list(&sh, "rules") {
                let level = r.get("level").and_then(Value::as_str).and_then(Level::from_word).filter(|l| *l != Level::None).ok_or_else(|| bad("a rule's level"))?;
                d.change(&Change::Grant { share: name.clone(), path: s(&r, "path")?, who: s(&r, "who")?, level })?;
            }
        }
        for p in list(v, "policies") {
            let policy = Policy::from_value(&p, true).map_err(|e| bad(&format!("policy: {e}")))?;
            d.change(&Change::SetPolicy { who: s(&p, "who")?, policy })?;
        }
        d.rebuild();
        Ok(d)
    }

    pub fn parse(text: &str) -> Result<Directory, Refused> {
        Directory::from_value(&phai_json::parse(text).map_err(|e| Refused::BadFile(e.to_string()))?)
    }

    pub fn to_text(&self) -> String {
        self.to_value().to_json() + "\n"
    }
}

/// A change as JSON, as `phai dir` and the pages send it: `{"op": "add-person", "login": ...}`.
/// A password comes as text and leaves as `hash(text)`: the text is never kept.
pub fn change_from_value(v: &Value, hash: &dyn Fn(&str) -> String) -> Result<Change, String> {
    let t = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string).ok_or_else(|| format!("{k} is needed (text)"));
    let maybe = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let flag = |k: &str| v.get(k).and_then(Value::as_bool);
    let op = t("op")?;
    // every member must be one the op takes: a misspelt one is an error, never ignored
    let takes: &[&str] = match op.as_str() {
        "add-person" => &["login", "display", "password"],
        "set-person" => &["login", "display", "enabled", "expires", "must_change"],
        "set-password" => &["login", "password"],
        "remove-person" => &["login"],
        "add-group" | "set-group" => &["name", "display"],
        "remove-group" | "remove-share" => &["name"],
        "add-member" | "remove-member" => &["group", "member"],
        "add-share" => &["name", "display", "dir"],
        "grant" => &["share", "path", "who", "level"],
        "set-policy" => &["who", "password_min", "lock_minutes", "deny_programs"],
        other => return Err(format!("no op {other:?}")),
    };
    if let Some((k, _)) = v.as_object().unwrap_or(&[]).iter().find(|(k, _)| k != "op" && !takes.contains(&k.as_str())) {
        return Err(format!("{op} takes no {k:?}"));
    }
    let password = |k: &str| -> Result<Option<String>, String> {
        match maybe(k) {
            None => Ok(None),
            Some(p) if p.chars().count() < 8 => Err("a password is at least 8 letters".into()),
            Some(p) => Ok(Some(hash(&p))),
        }
    };
    Ok(match op.as_str() {
        "add-person" => Change::AddPerson { login: t("login")?, display: t("display")?, password: password("password")? },
        "set-person" => Change::SetPerson {
            login: t("login")?,
            display: maybe("display"),
            enabled: flag("enabled"),
            expires: match v.get("expires") {
                None => None,
                Some(Value::Null) => Some(None),
                Some(x) => Some(Some(x.as_u64().ok_or("expires is seconds since 1970, or null")?)),
            },
            must_change: flag("must_change"),
        },
        "set-password" => Change::SetPassword { login: t("login")?, hash: password("password")?.ok_or("password is needed")? },
        "remove-person" => Change::RemovePerson { login: t("login")? },
        "add-group" => Change::AddGroup { name: t("name")?, display: t("display")? },
        "set-group" => Change::SetGroup { name: t("name")?, display: t("display")? },
        "remove-group" => Change::RemoveGroup { name: t("name")? },
        "add-member" => Change::AddMember { group: t("group")?, member: t("member")? },
        "remove-member" => Change::RemoveMember { group: t("group")?, member: t("member")? },
        "add-share" => Change::AddShare { name: t("name")?, display: t("display")?, dir: maybe("dir") },
        "remove-share" => Change::RemoveShare { name: t("name")? },
        "grant" => Change::Grant { share: t("share")?, path: maybe("path").unwrap_or_default(), who: t("who")?, level: Level::from_word(&t("level")?).ok_or("level is none, read, read-write, manage or deny")? },
        "set-policy" => Change::SetPolicy { who: t("who")?, policy: Policy::from_value(v, true)? },
        _ => unreachable!("every op was matched above"),
    })
}

/// The directory as the pages show it: no password hashes, and each person's groups at every
/// depth and whether they may sign in.
pub fn shown(d: &Directory, now: u64) -> Value {
    let mut v = d.to_value();
    if let Value::Object(top) = &mut v {
        for (k, people) in top.iter_mut() {
            if k != "people" {
                continue;
            }
            if let Value::Array(list) = people {
                for p in list {
                    if let Value::Object(m) = p {
                        let login = m.iter().find(|(k, _)| k == "login").and_then(|(_, v)| v.as_str()).unwrap_or("").to_string();
                        let had = m.iter().any(|(k, _)| k == "password");
                        m.retain(|(k, _)| k != "password");
                        m.push(("has_password".into(), Value::from(had)));
                        m.push(("active".into(), Value::from(d.active(&login, now))));
                        m.push(("in".into(), Value::Array(d.groups_of(&login).map(Value::from).collect())));
                    }
                }
            }
        }
        top.push(("admins".into(), Value::Array(d.admins(now).into_iter().map(Value::from).collect())));
    }
    v
}
