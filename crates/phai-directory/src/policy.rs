//! Policies (docs/directory.md, "นโยบาย", step 4): settings the office puts on a group of people,
//! or on everyone (`*`), that reach each Desktop with the person's account when they sign in.
//!
//! - **รหัสผ่านยาวอย่างน้อย** (`password_min`, 8-64 letters): the Server refuses a new password
//!   shorter than this, from the pages, `phai dir` or a Desktop's login page.
//! - **ล็อกจอเมื่อไม่ใช้** (`lock_minutes`, 1-1440): the Desktop locks the screen after this long
//!   with no key, mouse or touch.
//! - **โปรแกรมที่ห้ามใช้** (`deny_programs`, commands such as `foot`, at most 256): the Desktop does
//!   not open them for the person.
//!
//! A person in several groups gets the strictest of each: the longest password, the shortest wait,
//! every program any of them denies (as a deny wins in a share's rights).

use crate::Refused;
use phai_json::Value;
use std::collections::BTreeSet;

/// The shortest password any policy may ask for, and what holds with none.
pub const PASSWORD_MIN: u32 = 8;
pub const PASSWORD_MAX: u32 = 64;
pub const LOCK_MAX: u32 = 1440;
pub const MAX_DENIED: usize = 256;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    pub password_min: Option<u32>,
    pub lock_minutes: Option<u32>,
    pub deny_programs: BTreeSet<String>,
}

/// A program as the Desktop starts it: the first word of its command, a-z 0-9 . _ - and +, at
/// most 64, starting with a letter or digit.
pub fn good_program(p: &str) -> bool {
    let b = p.as_bytes();
    !b.is_empty() && b.len() <= 64 && b[0].is_ascii_alphanumeric() && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-' | b'+'))
}

/// The program a command line starts: its first word, without a folder (`/usr/bin/foot -e x` is
/// `foot`), lower case.
pub fn program_of(cmd: &str) -> String {
    let first = cmd.split_whitespace().next().unwrap_or("");
    first.rsplit('/').next().unwrap_or("").to_ascii_lowercase()
}

impl Policy {
    pub fn is_empty(&self) -> bool {
        self.password_min.is_none() && self.lock_minutes.is_none() && self.deny_programs.is_empty()
    }

    /// Each setting in its range.
    pub fn check(&self) -> Result<(), Refused> {
        if self.password_min.is_some_and(|n| !(PASSWORD_MIN..=PASSWORD_MAX).contains(&n)) {
            return Err(Refused::BadPolicy(format!("password_min is {PASSWORD_MIN} to {PASSWORD_MAX}")));
        }
        if self.lock_minutes.is_some_and(|n| !(1..=LOCK_MAX).contains(&n)) {
            return Err(Refused::BadPolicy(format!("lock_minutes is 1 to {LOCK_MAX}")));
        }
        if self.deny_programs.len() > MAX_DENIED {
            return Err(Refused::BadPolicy(format!("at most {MAX_DENIED} programs")));
        }
        if let Some(p) = self.deny_programs.iter().find(|p| !good_program(p)) {
            return Err(Refused::BadPolicy(format!("{p:?} is not a program's name")));
        }
        Ok(())
    }

    /// The strictest of this and `o`.
    pub fn merge(&mut self, o: &Policy) {
        self.password_min = self.password_min.max(o.password_min);
        self.lock_minutes = match (self.lock_minutes, o.lock_minutes) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.deny_programs.extend(o.deny_programs.iter().cloned());
    }

    /// The shortest password this allows.
    pub fn least_password(&self) -> usize {
        self.password_min.unwrap_or(PASSWORD_MIN).max(PASSWORD_MIN) as usize
    }

    /// Whether the program `cmd` starts is denied.
    pub fn denies(&self, cmd: &str) -> bool {
        !self.deny_programs.is_empty() && self.deny_programs.contains(&program_of(cmd))
    }

    /// Only what is set.
    pub fn to_value(&self) -> Value {
        let mut m = vec![];
        if let Some(n) = self.password_min {
            m.push(("password_min", Value::from(n as u64)));
        }
        if let Some(n) = self.lock_minutes {
            m.push(("lock_minutes", Value::from(n as u64)));
        }
        if !self.deny_programs.is_empty() {
            m.push(("deny_programs", Value::Array(self.deny_programs.iter().map(|p| Value::from(p.as_str())).collect())));
        }
        Value::object(m)
    }

    /// Reads a policy. `strict` (the directory's file, a change): a member that is not one of
    /// these is refused. Not strict (a Server's answer to a Desktop): one this Desktop does not
    /// know yet is passed over, so a newer Server is still understood; those it knows are checked.
    pub fn from_value(v: &Value, strict: bool) -> Result<Policy, String> {
        let Some(members) = v.as_object() else { return Err("a policy is an object".into()) };
        const KEYS: [&str; 3] = ["password_min", "lock_minutes", "deny_programs"];
        if strict {
            if let Some((k, _)) = members.iter().find(|(k, _)| !KEYS.contains(&k.as_str()) && k != "who" && k != "op") {
                return Err(format!("a policy has no {k:?}"));
            }
        }
        let num = |k: &str| -> Result<Option<u32>, String> {
            match v.get(k) {
                None | Some(Value::Null) => Ok(None),
                Some(x) => x.as_u64().filter(|n| *n <= u32::MAX as u64).map(|n| Some(n as u32)).ok_or_else(|| format!("{k} is a number")),
            }
        };
        let mut deny = BTreeSet::new();
        match v.get("deny_programs") {
            None | Some(Value::Null) => {}
            Some(Value::Array(a)) => {
                if a.len() > MAX_DENIED {
                    return Err(format!("at most {MAX_DENIED} programs"));
                }
                for p in a {
                    deny.insert(p.as_str().ok_or("deny_programs holds names")?.to_string());
                }
            }
            Some(_) => return Err("deny_programs is a list".into()),
        }
        let p = Policy { password_min: num("password_min")?, lock_minutes: num("lock_minutes")?, deny_programs: deny };
        p.check().map_err(|e| e.to_string())?;
        Ok(p)
    }

    /// One line for the audit log and the console.
    pub fn describe(&self) -> String {
        if self.is_empty() {
            return "none".into();
        }
        let mut parts = vec![];
        if let Some(n) = self.password_min {
            parts.push(format!("passwords at least {n}"));
        }
        if let Some(n) = self.lock_minutes {
            parts.push(format!("lock after {n} min"));
        }
        if !self.deny_programs.is_empty() {
            parts.push(format!("programs denied: {}", self.deny_programs.iter().cloned().collect::<Vec<_>>().join(" ")));
        }
        parts.join(", ")
    }

    /// The same, as people read it.
    pub fn thai(&self) -> Vec<String> {
        let mut out = vec![];
        if let Some(n) = self.password_min {
            out.push(format!("รหัสผ่านยาวอย่างน้อย {n} ตัว"));
        }
        if let Some(n) = self.lock_minutes {
            out.push(format!("ล็อกจอเมื่อไม่ใช้ {n} นาที"));
        }
        if !self.deny_programs.is_empty() {
            out.push(format!("ห้ามใช้ {}", self.deny_programs.iter().cloned().collect::<Vec<_>>().join(" ")));
        }
        out
    }
}
