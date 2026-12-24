//! Who may print (blueprint 10.2, พม3): the people of Phai Directory's groups named by `allow` in
//! print-server.conf, signed in by HTTP Basic (RFC 7617) inside TLS only (RFC 8011 5.4.2, RFC 7472),
//! checked against /etc/shadow as phai-mail-server and phai-vpn check them. No `allow`: anyone on the
//! office's networks prints, with no sign-in, as before.

use std::path::PathBuf;

/// Where the people are; the real files, or a test's.
#[derive(Debug, Clone)]
pub struct Files {
    pub passwd: PathBuf,
    pub group: PathBuf,
    pub shadow: PathBuf,
}

impl Default for Files {
    fn default() -> Self {
        Files { passwd: "/etc/passwd".into(), group: "/etc/group".into(), shadow: "/etc/shadow".into() }
    }
}

/// Why a sign-in was not taken.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    /// No `Authorization: Basic` at all: asked for with 401.
    Missing,
    /// The name or the password is wrong, or the account is closed or expired.
    Wrong,
    /// Signed in right, but in none of the groups that may print.
    NotAllowed(String),
}

/// RFC 4648 4's base64 (padding optional), `None` for anything else.
pub fn base64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim().trim_end_matches('=');
    if text.len() > 4096 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for b in text.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The name and password of an `Authorization: Basic ...` header (RFC 7617 2: UTF-8, the first
/// colon splits them).
pub fn basic(header: &str) -> Option<(String, String)> {
    let (scheme, rest) = header.trim().split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("basic") {
        return None;
    }
    let raw = String::from_utf8(base64(rest)?).ok()?;
    let (login, pass) = raw.split_once(':')?;
    Some((login.to_string(), pass.to_string()))
}

/// Is `login` in one of the groups `allow`: named in a group's member list, or the group is its
/// primary group (passwd's fourth field).
pub fn member(passwd: &str, group: &str, login: &str, allow: &[String]) -> bool {
    let primary = passwd.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() > 3 && f[0] == login).then(|| f[3].to_string())
    });
    group.lines().any(|l| {
        let f: Vec<&str> = l.split(':').collect();
        f.len() > 3 && allow.iter().any(|a| a == f[0]) && (f[3].split(',').any(|m| m.trim() == login) || primary.as_deref() == Some(f[2]))
    })
}

/// Is `pass` the password of `login` on `today` (days since 1970)? Closed (`!`) and expired
/// accounts never are; an unknown name is checked against a stand-in hash, so it takes as long as
/// a known one.
pub fn password_ok(shadow: &str, login: &str, pass: &str, today: u64) -> bool {
    use phai_ssh::auth;
    let entry = if login.is_empty() || login.contains(':') { None } else { auth::shadow_entry(shadow, login) };
    let open = entry.as_ref().is_some_and(|e| !auth::locked(&e.hash) && !e.expired(today) && e.hash.starts_with("$6$"));
    let hash = entry.as_ref().filter(|_| open).map(|e| e.hash.as_str()).unwrap_or(auth::STAND_IN_HASH);
    let ok = phai_crypto::shacrypt::verify(pass.as_bytes(), hash);
    ok && open && hash != auth::STAND_IN_HASH
}

/// The person an `Authorization` header signs in, if they may print.
pub fn check(files: &Files, allow: &[String], authorization: Option<&str>, today: u64) -> Result<String, Refused> {
    let Some((login, pass)) = authorization.and_then(basic) else { return Err(Refused::Missing) };
    let read = |p: &PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let login = phai_ssh::auth::login_of(&read(&files.passwd), &login).unwrap_or_default();
    if !password_ok(&read(&files.shadow), &login, &pass, today) {
        return Err(Refused::Wrong);
    }
    if !member(&read(&files.passwd), &read(&files.group), &login, allow) {
        return Err(Refused::NotAllowed(login));
    }
    Ok(login)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn base64_and_basic() {
        // RFC 7617 2's example
        assert_eq!(basic("Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ=="), Some(("Aladdin".into(), "open sesame".into())));
        assert_eq!(basic("basic QWxhZGRpbjpvcGVuIHNlc2FtZQ"), Some(("Aladdin".into(), "open sesame".into())));
        assert_eq!(basic("Bearer QWxhZGRpbjpvcGVuIHNlc2FtZQ=="), None);
        assert_eq!(basic("Basic !!!"), None);
        assert_eq!(basic("Basic YWJj"), None, "no colon");
        // a Thai password, UTF-8 (RFC 7617 2.1)
        let thai = "สมชาย:รหัสผ่าน:มีโคลอน";
        let enc = crate::access::tests::encode(thai.as_bytes());
        assert_eq!(basic(&format!("Basic {enc}")), Some(("สมชาย".into(), "รหัสผ่าน:มีโคลอน".into())));
        assert_eq!(base64(&"A".repeat(5000)), None, "a header too long is refused");
    }

    pub fn encode(b: &[u8]) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in b.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= c.len() {
                    s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }

    #[test]
    fn who_is_in_a_group() {
        let passwd = "somchai:x:1000:1000::/home/somchai:/bin/sh\nnid:x:1001:2000::/home/nid:/bin/sh\nkob:x:1002:1002::/home/kob:/bin/sh\n";
        let group = "somchai:x:1000:\naccounting:x:2000:\noffice:x:2001:somchai, kob\n";
        let allow = |g: &[&str]| g.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(member(passwd, group, "somchai", &allow(&["office"])));
        assert!(member(passwd, group, "kob", &allow(&["office"])), "a member after a space");
        assert!(member(passwd, group, "nid", &allow(&["accounting"])), "by the primary group");
        assert!(!member(passwd, group, "nid", &allow(&["office"])));
        assert!(!member(passwd, group, "nobody", &allow(&["office", "accounting"])));
        assert!(!member(passwd, group, "somchai", &[]));
    }

    #[test]
    fn passwords_closed_and_expired() {
        let hash = phai_crypto::shacrypt::sha512_crypt(b"secret", b"saltsalt", None);
        let shadow = format!("somchai:{hash}:20000:0:99999:7:::\nclosed:!{hash}:20000:0:99999:7:::\nold:{hash}:20000:0:99999:7::20400:\n");
        assert!(password_ok(&shadow, "somchai", "secret", 20500));
        assert!(!password_ok(&shadow, "somchai", "Secret", 20500));
        assert!(!password_ok(&shadow, "closed", "secret", 20500), "a closed account");
        assert!(password_ok(&shadow, "old", "secret", 20399));
        assert!(!password_ok(&shadow, "old", "secret", 20400), "expired on its day");
        assert!(!password_ok(&shadow, "nobody", "secret", 20500));
        assert!(!password_ok(&shadow, "", "", 20500));
    }

    /// The one rule of names (docs/name-rules.md).
    #[test]
    fn a_name_is_read_by_the_one_rule() {
        let d = std::env::temp_dir().join(format!("phai-print-names-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let files = Files { passwd: d.join("passwd"), group: d.join("group"), shadow: d.join("shadow") };
        std::fs::write(&files.passwd, "kirati:x:1000:1000::/home/kirati:/bin/sh\n").unwrap();
        std::fs::write(&files.group, "office:x:2001:kirati\n").unwrap();
        std::fs::write(&files.shadow, format!("kirati:{}:20000::::::\n", phai_crypto::shacrypt::sha512_crypt(b"secret", b"saltsalt", None))).unwrap();
        for (given, is) in phai_sys::login::TRICKS {
            // Basic (RFC 7617) ends the name at the first colon: that one is a wrong password of kirati's
            let r = check(&files, &["office".into()], Some(&format!("Basic {}", encode(format!("{given}:secret").as_bytes()))), 20500);
            assert_eq!(r.ok().as_deref(), *is, "{given:?}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
