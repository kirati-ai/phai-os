//! Who may log in, and how (RFC 4252), decided on text: /etc/passwd, /etc/shadow, /etc/group and
//! sshd_config (so an admin's settings for OpenSSH still hold). Pure: text in, answers out; the
//! connection (server.rs) reads the files.
//!
//! Where Phai does less than OpenSSH it says no rather than yes (fail closed):
//! - a `Match` block's settings are not matched per user: those that tighten (PermitRootLogin,
//!   PasswordAuthentication or PubkeyAuthentication no, DenyUsers, DenyGroups, MaxAuthTries)
//!   are taken for everyone, those that would loosen are left out;
//! - PermitRootLogin forced-commands-only is `no` (authorized_keys options such as command= are
//!   never carried out, and lines with options are skipped);
//! - an AllowUsers/DenyUsers pattern with `@host` is matched against the client's address;
//! - a way through to a host and port (direct-tcpip, RFC 4254 7.2) only where `AllowTcpForwarding`
//!   is yes, local or all AND `PermitOpen` names that very host:port (OpenSSH's default `any`, and
//!   `any` itself, open nothing here); these two are matched per user in a `Match User` or
//!   `Match Group` block (nothing else there loosens), so ฐานข้อมูลไผ่'s block (phaid writes it)
//!   reads the same in OpenSSH's sshd:
//!
//!   ```text
//!   Match Group phai-sql-ssh
//!       AllowTcpForwarding local
//!       PermitOpen 127.0.0.1:3306 localhost:3306
//!   ```

use crate::wire::Writer;

#[derive(Debug, Clone, PartialEq)]
pub struct User {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: String,
    pub shell: String,
}

/// A line of /etc/passwd (passwd(5)).
pub fn find_user(passwd: &str, name: &str) -> Option<User> {
    if name.is_empty() || name.len() > 64 {
        return None;
    }
    passwd.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() >= 7 && f[0] == name).then(|| User {
            name: f[0].to_string(),
            uid: f[2].parse().unwrap_or(u32::MAX),
            gid: f[3].parse().unwrap_or(u32::MAX),
            home: f[5].to_string(),
            shell: if f[6].is_empty() { "/bin/sh".into() } else { f[6].to_string() },
        })
    })
}

/// The account of /etc/passwd that `given`, as a client sent it, names (`phai_sys::login`). None: nobody's.
pub fn login_of(passwd: &str, given: &str) -> Option<String> {
    phai_sys::login::account(given, |n| find_user(passwd, n).is_some())
}

/// The password hash of a user in /etc/shadow (shadow(5)).
pub fn shadow_hash(shadow: &str, name: &str) -> Option<String> {
    shadow_entry(shadow, name).map(|e| e.hash)
}

/// A user's line of /etc/shadow: the hash and the day the account expires (field 8, days since
/// 1970-01-01; none when empty).
#[derive(Debug, Clone, PartialEq)]
pub struct Shadow {
    pub hash: String,
    pub expires: Option<u64>,
}

pub fn shadow_entry(shadow: &str, name: &str) -> Option<Shadow> {
    if name.is_empty() {
        return None;
    }
    shadow.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.first() == Some(&name)).then(|| Shadow {
            hash: f.get(1).unwrap_or(&"").to_string(),
            // a field that is there but not a number: the account is taken as expired
            expires: f.get(7).filter(|x| !x.is_empty()).map(|x| x.parse().unwrap_or(0)),
        })
    })
}

impl Shadow {
    /// Expired on `today` (days since 1970-01-01), as shadow(5) says: on and after that day.
    pub fn expired(&self, today: u64) -> bool {
        self.expires.is_some_and(|d| today >= d)
    }
}

/// An account locked the way passwd -l locks it ("!" first), as OpenSSH treats it without PAM:
/// no login at all, not even by key.
pub fn locked(hash: &str) -> bool {
    hash.starts_with('!')
}

/// A sha512-crypt hash of nothing anyone knows, checked when there is no real one (no such user,
/// a locked or expired account, a hash of another kind), so a wrong name takes as long to refuse
/// as a wrong password: the time does not tell which names are real.
pub const STAND_IN_HASH: &str = "$6$phaissh.standin$Qk1nW0k0dS9sZ2V0Lmp2b2xqZ2xxV0ZtYnR6R1RyQ0x2bnRqZ3J0d1h1YzBmYk9JU0pWZWdvR2tL";

/// The groups a user is in (group(5)): its primary group's name and every group naming it.
pub fn groups_of(group: &str, user: &User) -> Vec<String> {
    let mut out = Vec::new();
    for l in group.lines() {
        let f: Vec<&str> = l.split(':').collect();
        if f.len() < 4 {
            continue;
        }
        let primary = f[2].parse::<u32>().ok() == Some(user.gid);
        if primary || f[3].split(',').any(|m| m == user.name) {
            out.push(f[0].to_string());
        }
    }
    out
}

/// The group ids a session takes (group(5)): the user's own first, then every group naming it,
/// each once. Worked out before the fork, so the child calls setgroups(2) alone: initgroups
/// reads /etc/group through the C library, which may wait on a lock another thread held at the
/// fork and never let go (the audit of 2026-12-10, MEDIUM-08).
pub fn group_ids(group: &str, user: &User) -> Vec<u32> {
    let mut out = vec![user.gid];
    for l in group.lines() {
        let f: Vec<&str> = l.split(':').collect();
        if f.len() < 4 {
            continue;
        }
        let Ok(gid) = f[2].parse::<u32>() else { continue };
        if f[3].split(',').any(|m| m.trim() == user.name) && !out.contains(&gid) {
            out.push(gid);
        }
    }
    // setgroups takes at most NGROUPS_MAX (65536)
    out.truncate(65536);
    out
}

/// The `tty` group's id (Alpine's is 5), which a session's terminal belongs to.
pub fn tty_gid(group: &str) -> Option<u32> {
    group.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|f| f.len() >= 3 && f[0] == "tty").and_then(|f| f[2].parse().ok())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RootLogin {
    No,
    /// OpenSSH's default: keys only.
    ProhibitPassword,
    Yes,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Policy {
    pub root: RootLogin,
    pub password: bool,
    pub pubkey: bool,
    /// AuthorizedKeysFile, relative to the home.
    pub authorized_keys: String,
    /// AllowUsers, DenyUsers, AllowGroups, DenyGroups (sshd_config(5)): patterns.
    pub allow_users: Vec<String>,
    pub deny_users: Vec<String>,
    pub allow_groups: Vec<String>,
    pub deny_groups: Vec<String>,
    /// MaxAuthTries, never more than 6.
    pub max_tries: u32,
    /// StrictModes: authorized_keys and the folders above it may be changed only by the user
    /// or root (on unless the config says `no`).
    pub strict_modes: bool,
    /// AllowTcpForwarding and PermitOpen outside any Match block, then each `Match User|Group`
    /// block's own (in the file's order): who may go through to where.
    pub forward: Forward,
    pub forward_blocks: Vec<(Criteria, Forward)>,
}

/// One place's AllowTcpForwarding and PermitOpen (None: not said there).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Forward {
    pub allow: Option<bool>,
    pub open: Option<Vec<(String, u16)>>,
}

/// What a `Match` line asks of the user; `other` when it asks anything Phai does not match
/// (Address, Host, LocalPort, a negation...): such a block loosens nothing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Criteria {
    pub users: Vec<String>,
    pub groups: Vec<String>,
    pub other: bool,
}

impl Criteria {
    fn parse(words: &[&str]) -> Criteria {
        let mut c = Criteria::default();
        let mut i = 0;
        while i < words.len() {
            let k = words[i].to_ascii_lowercase();
            let Some(v) = words.get(i + 1) else {
                c.other = true;
                break;
            };
            let list = v.split(',').map(String::from);
            match k.as_str() {
                "user" => c.users.extend(list),
                "group" => c.groups.extend(list),
                _ => c.other = true,
            }
            i += 2;
        }
        if c.users.iter().chain(c.groups.iter()).any(|p| p.starts_with('!')) || (c.users.is_empty() && c.groups.is_empty()) {
            c.other = true;
        }
        c
    }

    /// Every criterion given holds for the user (sshd: all must match).
    pub fn matches(&self, user: &str, groups: &[String]) -> bool {
        !self.other
            && (self.users.is_empty() || self.users.iter().any(|p| pattern_matches(p, user)))
            && (self.groups.is_empty() || self.groups.iter().any(|p| groups.iter().any(|g| pattern_matches(p, g))))
    }
}

/// PermitOpen's words: `host:port` each (an IPv6 address in brackets); `any`, `none`, a port
/// `*` or what cannot be read open nothing.
fn permit_open(values: &[&str]) -> Vec<(String, u16)> {
    values
        .iter()
        .filter_map(|v| {
            let (h, p) = v.rsplit_once(':')?;
            let h = h.trim_start_matches('[').trim_end_matches(']');
            let port: u16 = p.parse().ok().filter(|&p| p > 0)?;
            (!h.is_empty() && !h.contains('*') && !h.contains('?')).then(|| (h.to_ascii_lowercase(), port))
        })
        .collect()
}

fn allow_forward(v: &str) -> bool {
    // remote alone opens no way in this direction; yes/all/local do
    matches!(v.to_ascii_lowercase().as_str(), "yes" | "all" | "local")
}

/// The most failed tries on one connection, whatever the config says.
pub const MAX_TRIES: u32 = 6;

impl Default for Policy {
    fn default() -> Policy {
        Policy {
            root: RootLogin::ProhibitPassword,
            password: true,
            pubkey: true,
            authorized_keys: ".ssh/authorized_keys".into(),
            allow_users: Vec::new(),
            deny_users: Vec::new(),
            allow_groups: Vec::new(),
            deny_groups: Vec::new(),
            max_tries: MAX_TRIES,
            strict_modes: true,
            forward: Forward::default(),
            forward_blocks: Vec::new(),
        }
    }
}

fn root_login(v: &str) -> RootLogin {
    match v.to_ascii_lowercase().as_str() {
        "yes" => RootLogin::Yes,
        "prohibit-password" | "without-password" => RootLogin::ProhibitPassword,
        // forced-commands-only: Phai carries out no forced command, so no root at all; anything
        // else not understood: no
        _ => RootLogin::No,
    }
}

/// The settings of sshd_config(5) Phai honours; the first value of a keyword wins, as in sshd
/// (AllowUsers and the like add up, as in sshd). After the first `Match`, only what tightens.
pub fn policy(sshd_config: &str) -> Policy {
    let mut p = Policy::default();
    let mut seen: Vec<String> = Vec::new();
    let mut in_match = false;
    for l in sshd_config.lines().take(10_000) {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        // "Keyword value", or "Keyword=value"
        let (k, rest) = match l.find(|c: char| c.is_whitespace() || c == '=') {
            Some(i) => (&l[..i], l[i + 1..].trim_start_matches(|c: char| c.is_whitespace() || c == '=')),
            None => (l, ""),
        };
        let k = k.to_ascii_lowercase();
        let values: Vec<&str> = rest.split_whitespace().collect();
        let Some(&v) = values.first() else { continue };
        if k == "match" {
            in_match = true;
            p.forward_blocks.push((Criteria::parse(&values), Forward::default()));
            continue;
        }
        // the way through, first value of each place wins
        if k == "allowtcpforwarding" || k == "permitopen" {
            let f = if in_match { &mut p.forward_blocks.last_mut().unwrap().1 } else { &mut p.forward };
            if k == "allowtcpforwarding" && f.allow.is_none() {
                f.allow = Some(allow_forward(v));
            }
            if k == "permitopen" && f.open.is_none() {
                f.open = Some(permit_open(&values));
            }
            continue;
        }
        let no = v.eq_ignore_ascii_case("no");
        let list = |into: &mut Vec<String>| into.extend(values.iter().map(|x| x.to_string()));
        if in_match {
            match k.as_str() {
                "permitrootlogin" => p.root = p.root.min(root_login(v)),
                "passwordauthentication" if no => p.password = false,
                "pubkeyauthentication" if no => p.pubkey = false,
                "denyusers" => list(&mut p.deny_users),
                "denygroups" => list(&mut p.deny_groups),
                "maxauthtries" => p.max_tries = p.max_tries.min(v.parse().unwrap_or(MAX_TRIES)).max(1),
                _ => {}
            }
            continue;
        }
        match k.as_str() {
            "allowusers" => list(&mut p.allow_users),
            "denyusers" => list(&mut p.deny_users),
            "allowgroups" => list(&mut p.allow_groups),
            "denygroups" => list(&mut p.deny_groups),
            _ if seen.contains(&k) => {}
            _ => {
                seen.push(k.clone());
                match k.as_str() {
                    "permitrootlogin" => p.root = root_login(v),
                    "passwordauthentication" => p.password = !no && v.eq_ignore_ascii_case("yes"),
                    "pubkeyauthentication" => p.pubkey = !no && v.eq_ignore_ascii_case("yes"),
                    "authorizedkeysfile" => p.authorized_keys = v.to_string(),
                    "maxauthtries" => p.max_tries = v.parse::<u32>().unwrap_or(MAX_TRIES).clamp(1, MAX_TRIES),
                    "strictmodes" => p.strict_modes = !no,
                    _ => {}
                }
            }
        }
    }
    p
}

/// sshd_config's patterns (ssh_config(5) PATTERNS): `*` any run, `?` one character.
pub fn pattern_matches(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    // iterative glob with one backtrack point: linear in practice, no recursion to blow up
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// A user pattern (`name` or `name@address`) against a user and the client's address.
fn user_pattern(pattern: &str, user: &str, address: &str) -> bool {
    match pattern.split_once('@') {
        Some((u, host)) => pattern_matches(u, user) && pattern_matches(host, address),
        None => pattern_matches(pattern, user),
    }
}

impl Policy {
    /// The methods a user may still try (RFC 4252 5.1's name-list).
    pub fn methods(&self, user: &User) -> Vec<&'static str> {
        let mut m = Vec::new();
        if user.uid == 0 && self.root == RootLogin::No {
            return m;
        }
        if self.pubkey {
            m.push("publickey");
        }
        if self.password && !(user.uid == 0 && self.root != RootLogin::Yes) {
            m.push("password");
        }
        m
    }

    /// Whether this user may go through to `host`:`port` (direct-tcpip): each setting from the
    /// first Match block that is the user's and says it (sshd: a Match block's value over the
    /// file's), else the file's; both must open it. Fail closed: nothing said is no.
    pub fn may_open(&self, user: &str, groups: &[String], host: &str, port: u16) -> bool {
        let mine: Vec<&Forward> = self.forward_blocks.iter().filter(|(c, _)| c.matches(user, groups)).map(|(_, f)| f).collect();
        let allow = mine.iter().find_map(|f| f.allow).or(self.forward.allow).unwrap_or(false);
        let open = mine.iter().find_map(|f| f.open.as_ref()).or(self.forward.open.as_ref());
        let host = host.to_ascii_lowercase();
        allow && open.is_some_and(|o| o.iter().any(|(h, p)| *h == host && *p == port))
    }

    /// AllowUsers, DenyUsers, AllowGroups and DenyGroups, in sshd's order: Deny first, then
    /// Allow (when an Allow list is given, only those in it).
    pub fn allowed(&self, user: &User, groups: &[String], address: &str) -> bool {
        if self.deny_users.iter().any(|p| user_pattern(p, &user.name, address)) {
            return false;
        }
        if !self.allow_users.is_empty() && !self.allow_users.iter().any(|p| user_pattern(p, &user.name, address)) {
            return false;
        }
        if self.deny_groups.iter().any(|p| groups.iter().any(|g| pattern_matches(p, g))) {
            return false;
        }
        if !self.allow_groups.is_empty() && !self.allow_groups.iter().any(|p| groups.iter().any(|g| pattern_matches(p, g))) {
            return false;
        }
        true
    }
}

/// StrictModes for one path (a file, or a folder above it): owned by the user or root, and no
/// one else may write it (no group or other write bit).
pub fn safe_owner_and_mode(owner: u32, mode: u32, user_uid: u32) -> bool {
    (owner == user_uid || owner == 0) && mode & 0o022 == 0
}

/// What a client signs for publickey authentication (RFC 4252 7).
pub fn signed_data(session_id: &[u8], user: &str, service: &str, alg: &str, blob: &[u8]) -> Vec<u8> {
    let mut w = Writer::default();
    w.string(session_id).byte(50).text(user).text(service).text("publickey").boolean(true).text(alg).string(blob);
    w.0
}

/// Text a client sent, made safe for one line of the log: no control characters (a name with a
/// line break could write a false line), at most 64 characters.
pub fn for_log(s: &str) -> String {
    phai_sys::login::for_log(s)
}
