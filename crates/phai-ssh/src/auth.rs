//! Who may log in, and how (RFC 4252), decided on text: /etc/passwd, /etc/shadow, sshd_config's
//! PermitRootLogin and PasswordAuthentication (so an admin's settings for OpenSSH still hold).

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

/// The password hash of a user in /etc/shadow (shadow(5)).
pub fn shadow_hash(shadow: &str, name: &str) -> Option<String> {
    shadow.lines().find_map(|l| {
        let mut f = l.split(':');
        (f.next()? == name).then(|| f.next().unwrap_or("").to_string())
    })
}

/// An account locked the way passwd -l locks it ("!" first), as OpenSSH treats it without PAM:
/// no login at all, not even by key.
pub fn locked(hash: &str) -> bool {
    hash.starts_with('!')
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RootLogin {
    Yes,
    /// OpenSSH's default: keys only.
    ProhibitPassword,
    No,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Policy {
    pub root: RootLogin,
    pub password: bool,
    pub pubkey: bool,
    /// AuthorizedKeysFile, relative to the home.
    pub authorized_keys: String,
}

impl Default for Policy {
    fn default() -> Policy {
        Policy { root: RootLogin::ProhibitPassword, password: true, pubkey: true, authorized_keys: ".ssh/authorized_keys".into() }
    }
}

/// The settings of sshd_config(5) Phai honours; the first value of a keyword wins, as in sshd.
pub fn policy(sshd_config: &str) -> Policy {
    let mut p = Policy::default();
    let mut seen: Vec<String> = Vec::new();
    for l in sshd_config.lines() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let mut w = l.split_whitespace();
        let (Some(k), Some(v)) = (w.next(), w.next()) else { continue };
        let k = k.to_ascii_lowercase();
        if k == "match" {
            break; // Match blocks are not read: their settings never loosen the defaults here
        }
        if seen.contains(&k) {
            continue;
        }
        seen.push(k.clone());
        let yes = v.eq_ignore_ascii_case("yes");
        match k.as_str() {
            "permitrootlogin" => {
                p.root = match v {
                    "yes" => RootLogin::Yes,
                    "no" => RootLogin::No,
                    _ => RootLogin::ProhibitPassword, // prohibit-password, without-password, forced-commands-only
                }
            }
            "passwordauthentication" => p.password = yes,
            "pubkeyauthentication" => p.pubkey = yes,
            "authorizedkeysfile" => p.authorized_keys = v.to_string(),
            _ => {}
        }
    }
    p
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
        if self.password && !(user.uid == 0 && self.root == RootLogin::ProhibitPassword) {
            m.push("password");
        }
        m
    }
}

/// What a client signs for publickey authentication (RFC 4252 7).
pub fn signed_data(session_id: &[u8], user: &str, service: &str, alg: &str, blob: &[u8]) -> Vec<u8> {
    let mut w = Writer::default();
    w.string(session_id).byte(50).text(user).text(service).text("publickey").boolean(true).text(alg).string(blob);
    w.0
}
