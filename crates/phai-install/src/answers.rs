//! The installer's answers file: what to install where, so the console, the phone page (ก5) and
//! the Desktop's graphical installer (ด7) all hand the same core the same answers.
//!
//! One `key = value` a line, `#` comments, UTF-8. Keys a person may write:
//!
//! | key | value | if absent |
//! |---|---|---|
//! | `disk` | the whole disk to install on, `/dev/sda`, `/dev/vda`, `/dev/nvme0n1` | required |
//! | `erase` | `yes`: everything on `disk` is erased | required, so nothing is erased by default |
//! | `keep` | `yes`, in place of `erase`: the Phai on `disk` is installed again, its people, their files and its settings kept; no `user`, `full_name`, `password`, `hostname` or `timezone` then (Phai Kernel's installer) | |
//! | `hostname` | the machine's name, RFC 1123: letters, digits and `-`, 1-63 characters | `phai` |
//! | `timezone` | a zone of the tz database | `Asia/Bangkok` |
//! | `boot` | `auto` (as the machine started), `bios` or `uefi` | `auto` |
//! | `ssh_key` | one OpenSSH public key for root | none |
//! | `user` | the person's login name: a-z first, then a-z, 0-9, `-`, `_`; 1-32 characters | none (Server) |
//! | `full_name` | the person's name as people write it, Thai welcome; no `:` | the login name |
//! | `password` | the person's password **as a `$6$` hash** (SHA-512 crypt), never the password itself | locked |
//! | `two_step` | the person's phone: `BASE32-SECRET LAST-STEP`, a code from it already checked (phai-second) | none: set at the first sign-in to the admin pages |
//! | `recovery` | the tags of the person's recovery codes, `SALT TAG TAG...`, never the codes themselves; only with `two_step` | none |
//!
//! The Desktop's installer always gives `user` and `password`: programs run as that person, not
//! as root (desktop/docs/blueprint.md 3).

use phai_second::spare::Spares;

/// Answers that passed every check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answers {
    pub disk: String,
    /// The people and files there stay, and only the system is new.
    pub keep: bool,
    pub hostname: String,
    pub timezone: String,
    pub boot: Boot,
    pub ssh_key: Option<String>,
    pub user: Option<User>,
}

/// The person who uses the machine: an account of their own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub name: String,
    pub full_name: String,
    /// A `$6$` hash for /etc/shadow, or None: the account has no password that logs in.
    pub password: Option<String>,
    /// The phone's secret and the step of the code it was set up with.
    pub phone: Option<(Vec<u8>, u64)>,
    /// The recovery codes' tags.
    pub spares: Option<Spares>,
}

/// `two_step`'s value: a secret of at least 128 bits (RFC 4226 4, R6) and a step.
fn phone(v: &str) -> Option<(Vec<u8>, u64)> {
    let (secret, step) = v.split_once(' ')?;
    let secret = phai_crypto::otp::from_base32(secret).filter(|s| (16..=64).contains(&s.len()))?;
    Some((secret, step.trim().parse().ok()?))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boot {
    Auto,
    Bios,
    Uefi,
}

/// What is wrong, with its line (0 when the problem is a key that is missing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line == 0 {
            write!(f, "{}", self.message)
        } else {
            write!(f, "line {}: {}", self.line, self.message)
        }
    }
}

const KEYS: [&str; 12] = ["disk", "erase", "keep", "hostname", "timezone", "boot", "ssh_key", "user", "full_name", "password", "two_step", "recovery"];

/// A new person's login (POSIX's portable user names, lowercase only; `phai_sys::login`): a letter first, then letters, digits,
/// `-` or `_`, 1-32 characters, and not one of the system's own, nor the office's two groups (a person's own group has their
/// name).
pub fn user_ok(u: &str) -> bool {
    phai_sys::login::good(u) && !u.starts_with('_') && !phai_sys::login::RESERVED.contains(&u) && u != "office" && u != "admins"
}

/// A name for /etc/passwd's comment field: up to 64 characters, no `:`, `,` or control characters.
pub fn full_name_ok(n: &str) -> bool {
    (1..=64).contains(&n.chars().count()) && !n.chars().any(|c| c == ':' || c == ',' || c.is_control())
}

/// A SHA-512 crypt hash as /etc/shadow keeps it: `$6$[rounds=N$]SALT$HASH`, crypt's alphabet.
pub fn password_hash_ok(h: &str) -> bool {
    let Some(rest) = h.strip_prefix("$6$") else { return false };
    let rest = match rest.strip_prefix("rounds=") {
        Some(r) => match r.split_once('$') {
            Some((n, r)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => r,
            _ => return false,
        },
        None => rest,
    };
    let Some((salt, hash)) = rest.split_once('$') else { return false };
    let abc = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '/';
    (1..=16).contains(&salt.len()) && salt.chars().all(abc) && hash.len() == 86 && hash.chars().all(abc)
}

/// A disk name the installer accepts: a whole disk under /dev, never a partition.
fn whole_disk(d: &str) -> bool {
    let Some(name) = d.strip_prefix("/dev/") else { return false };
    let sd = |p: &str| name.strip_prefix(p).is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_lowercase()));
    let nvme = name.strip_prefix("nvme").and_then(|r| r.split_once('n')).is_some_and(|(c, n)| !c.is_empty() && c.chars().all(|x| x.is_ascii_digit()) && !n.is_empty() && n.chars().all(|x| x.is_ascii_digit()));
    let mmc = name.strip_prefix("mmcblk").is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()));
    sd("sd") || sd("vd") || sd("hd") || sd("xvd") || nvme || mmc
}

/// RFC 1123 section 2.1: a host name label of letters, digits and hyphens, not starting or ending
/// with a hyphen, 1 to 63 characters.
pub fn hostname_ok(h: &str) -> bool {
    (1..=63).contains(&h.len()) && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !h.starts_with('-') && !h.ends_with('-')
}

/// What is wrong with this machine's name, as every installer says it (the screen's on both editions
/// and the Server's page for phones): (Thai, English); None: good.
pub fn machine_problem(name: &str) -> Option<(&'static str, &'static str)> {
    if name.is_empty() {
        return Some(("ตั้งชื่อเครื่องก่อน", "Give the computer a name first"));
    }
    if !hostname_ok(name) {
        return Some(("ชื่อเครื่อง: ภาษาอังกฤษ ตัวเลข และ - ไม่เกิน 63 ตัว ไม่ขึ้นหรือลงท้ายด้วย -", "Computer name: English letters, digits and -, at most 63, not starting or ending with -"));
    }
    None
}

/// What is wrong with the person the installer makes, as every installer says it: the field
/// (0 the name, 1 the login, 2 the password, 3 the password again) and (Thai, English); None: ready.
pub fn person_problem(full_name: &str, login: &str, password: &str, again: &str) -> Option<(usize, &'static str, &'static str)> {
    let full_name = full_name.trim();
    if full_name.is_empty() {
        return Some((0, "ใส่ชื่อก่อน", "Type a name first"));
    }
    if !full_name_ok(full_name) {
        return Some((0, "ชื่อยาวไม่เกิน 64 ตัว และไม่มี : หรือ ,", "A name of at most 64 characters, without : or ,"));
    }
    if !user_ok(login) {
        return Some((1, "ชื่อเข้าระบบ: ภาษาอังกฤษตัวเล็ก ขึ้นต้นด้วยตัวอักษร (ไม่ใช่ root หรือชื่อของระบบ)", "User name: small English letters, a letter first (not root or a system name)"));
    }
    if password.chars().count() < 4 {
        return Some((2, "รหัสผ่านอย่างน้อย 4 ตัว", "A password of at least 4 characters"));
    }
    if password != again {
        return Some((3, "รหัสผ่านสองช่องไม่ตรงกัน", "The two passwords are not the same"));
    }
    None
}

/// A tz database name: `Area/Location` parts of letters, digits, `_`, `-` and `+`, no `..`.
fn timezone_ok(t: &str) -> bool {
    t == "UTC" || (t.contains('/') && t.split('/').all(|p| !p.is_empty() && p != ".." && p != "." && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+'))))
}

/// An OpenSSH public key line: a known type, then base64.
fn ssh_key_ok(k: &str) -> bool {
    let mut parts = k.split_whitespace();
    let kind = parts.next().unwrap_or("");
    let body = parts.next().unwrap_or("");
    ["ssh-ed25519", "ssh-rsa", "ecdsa-sha2-nistp256", "ecdsa-sha2-nistp384", "ecdsa-sha2-nistp521"].contains(&kind) && body.len() > 16 && body.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
}

/// Reads an answers file; every problem is reported, not only the first.
pub fn parse(text: &str) -> Result<Answers, Vec<Problem>> {
    let mut problems = Vec::new();
    let mut seen: Vec<(&str, String, usize)> = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let n = i + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            problems.push(Problem { line: n, message: "expected key = value".into() });
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        let Some(key) = KEYS.iter().find(|x| **x == k) else {
            problems.push(Problem { line: n, message: format!("no key {k:?} (keys: {})", KEYS.join(", ")) });
            continue;
        };
        if seen.iter().any(|(s, _, _)| s == key) {
            problems.push(Problem { line: n, message: format!("{k} is given twice") });
            continue;
        }
        seen.push((key, v.to_string(), n));
    }
    let get = |k: &str| seen.iter().find(|(s, _, _)| *s == k).map(|(_, v, n)| (v.as_str(), *n));
    let disk = match get("disk") {
        None => {
            problems.push(Problem { line: 0, message: "disk is required (the whole disk to install on)".into() });
            String::new()
        }
        Some((d, n)) if !whole_disk(d) => {
            problems.push(Problem { line: n, message: format!("{d:?} is not a whole disk under /dev (a partition, like /dev/sda1, is not)") });
            String::new()
        }
        Some((d, _)) => d.to_string(),
    };
    let keep = match get("keep") {
        None => false,
        Some(("yes", n)) => {
            for k in ["erase", "user", "full_name", "password", "two_step", "recovery", "hostname", "timezone"] {
                if get(k).is_some() {
                    problems.push(Problem { line: n, message: format!("keep = yes keeps the disk's own: {k} is not given with it") });
                }
            }
            true
        }
        Some((v, n)) => {
            problems.push(Problem { line: n, message: format!("keep must be yes, not {v:?}") });
            false
        }
    };
    match get("erase") {
        _ if keep => {}
        Some(("yes", _)) => {}
        Some((v, n)) => problems.push(Problem { line: n, message: format!("erase must be yes, not {v:?}") }),
        None => problems.push(Problem { line: 0, message: "erase = yes is required: everything on the disk is erased".into() }),
    }
    let hostname = match get("hostname") {
        None => "phai".to_string(),
        Some((h, n)) if !hostname_ok(h) => {
            problems.push(Problem { line: n, message: format!("{h:?} is not a host name (letters, digits and -, 1-63 characters)") });
            String::new()
        }
        Some((h, _)) => h.to_string(),
    };
    let timezone = match get("timezone") {
        None => "Asia/Bangkok".to_string(),
        Some((t, n)) if !timezone_ok(t) => {
            problems.push(Problem { line: n, message: format!("{t:?} is not a time zone like Asia/Bangkok") });
            String::new()
        }
        Some((t, _)) => t.to_string(),
    };
    let boot = match get("boot") {
        None | Some(("auto", _)) => Boot::Auto,
        Some(("bios", _)) => Boot::Bios,
        Some(("uefi", _)) => Boot::Uefi,
        Some((v, n)) => {
            problems.push(Problem { line: n, message: format!("boot is auto, bios or uefi, not {v:?}") });
            Boot::Auto
        }
    };
    let ssh_key = match get("ssh_key") {
        None => None,
        Some((k, n)) if !ssh_key_ok(k) => {
            problems.push(Problem { line: n, message: "ssh_key is not an OpenSSH public key line".into() });
            None
        }
        Some((k, _)) => Some(k.to_string()),
    };
    let user = match get("user") {
        None => {
            for k in ["full_name", "password", "two_step", "recovery"] {
                if let Some((_, n)) = get(k) {
                    problems.push(Problem { line: n, message: format!("{k} belongs to a user: give user too") });
                }
            }
            None
        }
        Some((u, n)) if !user_ok(u) => {
            problems.push(Problem { line: n, message: format!("{u:?} is not a login name (a-z first, then a-z, 0-9, - or _; 1-32; not a system name)") });
            None
        }
        Some((u, _)) => {
            let full_name = match get("full_name") {
                None => u.to_string(),
                Some((f, n)) if !full_name_ok(f) => {
                    problems.push(Problem { line: n, message: "full_name is 1-64 characters without : or ,".into() });
                    String::new()
                }
                Some((f, _)) => f.to_string(),
            };
            let password = match get("password") {
                None => None,
                Some((h, n)) if !password_hash_ok(h) => {
                    problems.push(Problem { line: n, message: "password must be a $6$ hash (SHA-512 crypt), never the password itself".into() });
                    None
                }
                Some((h, _)) => Some(h.to_string()),
            };
            let phone = get("two_step").and_then(|(v, n)| {
                let got = phone(v);
                if got.is_none() {
                    problems.push(Problem { line: n, message: "two_step is a secret in base32 (16 bytes or more) and the step of its first code".into() });
                }
                got
            });
            let spares = get("recovery").and_then(|(v, n)| {
                let got = Spares::parse(v).filter(|s| !s.tags.is_empty());
                if got.is_none() {
                    problems.push(Problem { line: n, message: "recovery is a salt and the codes' tags in base32, never the codes themselves".into() });
                } else if get("two_step").is_none() {
                    problems.push(Problem { line: n, message: "recovery stands in for a phone: give two_step too".into() });
                }
                got
            });
            Some(User { name: u.to_string(), full_name, password, phone, spares })
        }
    };
    if problems.is_empty() {
        Ok(Answers { disk, keep, hostname, timezone, boot, ssh_key, user })
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_least_and_the_most() {
        let a = parse("disk = /dev/sda\nerase = yes\n").unwrap();
        assert_eq!(a, Answers { disk: "/dev/sda".into(), keep: false, hostname: "phai".into(), timezone: "Asia/Bangkok".into(), boot: Boot::Auto, ssh_key: None, user: None });
        let a = parse("# office server\ndisk=/dev/nvme0n1\nerase=yes\nhostname = office-1\ntimezone = UTC\nboot = uefi\nssh_key = ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIabc root@x\n").unwrap();
        assert_eq!((a.disk.as_str(), a.hostname.as_str(), a.timezone.as_str(), a.boot), ("/dev/nvme0n1", "office-1", "UTC", Boot::Uefi));
        assert!(a.ssh_key.unwrap().starts_with("ssh-ed25519 "));
    }

    #[test]
    fn what_is_kept_is_not_erased_nor_named_anew() {
        let a = parse("disk = /dev/sda\nkeep = yes\n").unwrap();
        assert!(a.keep && a.user.is_none());
        assert!(!parse("disk = /dev/sda\nerase = yes\n").unwrap().keep);
        for more in ["erase = yes", "user = somsri", "hostname = x"] {
            assert!(parse(&format!("disk = /dev/sda\nkeep = yes\n{more}\n")).is_err(), "{more}");
        }
        assert!(parse("disk = /dev/sda\nkeep = no\n").is_err());
        assert!(parse("disk = /dev/sda\nerase = yes\nkeep = no\n").is_err());
    }

    /// The second key set in the installer: read whole or refused, and never without the person it is for.
    #[test]
    fn the_phone_and_the_paper() {
        let base = "disk = /dev/sda\nerase = yes\nuser = rung\n";
        let secret = phai_crypto::otp::base32(&[7u8; 20]);
        let s = Spares { salt: [3; 16], tags: vec![vec![1; 32], vec![2; 32]] };
        let u = parse(&format!("{base}two_step = {secret} 59866666\nrecovery = {}\n", s.text())).unwrap().user.unwrap();
        assert_eq!((u.phone, u.spares), (Some((vec![7; 20], 59_866_666)), Some(s.clone())));
        for bad in ["two_step = GEZDGNBV 1", "two_step = K7QM", &format!("two_step = {secret}"), &format!("two_step = {secret} soon"), &format!("two_step = {secret} 5\nrecovery = K7QM-4XNP"), &format!("recovery = {}", s.text())] {
            assert!(parse(&format!("{base}{bad}\n")).is_err(), "{bad}");
        }
        assert!(parse(&format!("disk = /dev/sda\nerase = yes\ntwo_step = {secret} 5\n")).is_err(), "no person");
        assert!(parse(&format!("disk = /dev/sda\nkeep = yes\ntwo_step = {secret} 5\n")).is_err(), "kept: the disk's own");
    }

    #[test]
    fn nothing_is_erased_by_default() {
        let p = parse("disk = /dev/sda\n").unwrap_err();
        assert_eq!(p, [Problem { line: 0, message: "erase = yes is required: everything on the disk is erased".into() }]);
        assert_eq!(parse("disk = /dev/sda\nerase = no\n").unwrap_err()[0].line, 2);
    }

    #[test]
    fn disks() {
        for d in ["/dev/sda", "/dev/vdb", "/dev/nvme0n1", "/dev/mmcblk0", "/dev/xvda", "/dev/sdaa"] {
            assert!(whole_disk(d), "{d}");
        }
        for d in ["/dev/sda1", "/dev/nvme0n1p2", "/dev/mmcblk0p1", "sda", "/dev/", "/dev/sd", "/dev/loop0", "/dev/sda/../x"] {
            assert!(!whole_disk(d), "{d}");
        }
    }

    #[test]
    fn every_problem_with_its_line() {
        let p = parse("disk = /dev/sda1\nerase = yes\nhostname = -bad\ntimezone = ../etc/passwd\nboot = floppy\nssh_key = hello\ncolour = red\nnot a pair\nerase = yes\n").unwrap_err();
        let lines: Vec<usize> = p.iter().map(|x| x.line).collect();
        assert_eq!(lines, [7, 8, 9, 1, 3, 4, 5, 6], "{p:?}");
        assert_eq!(p[0].to_string(), "line 7: no key \"colour\" (keys: disk, erase, keep, hostname, timezone, boot, ssh_key, user, full_name, password, two_step, recovery)");
        assert_eq!(p[2].to_string(), "line 9: erase is given twice");
    }

    #[test]
    fn host_names_and_zones() {
        assert!(hostname_ok("a") && hostname_ok("phai-server-2") && hostname_ok(&"x".repeat(63)));
        assert!(!hostname_ok("") && !hostname_ok(&"x".repeat(64)) && !hostname_ok("a_b") && !hostname_ok("a.b") && !hostname_ok("ไผ่"));
        assert!(timezone_ok("Asia/Bangkok") && timezone_ok("America/Argentina/Buenos_Aires") && timezone_ok("Etc/GMT+7") && timezone_ok("UTC"));
        assert!(!timezone_ok("Bangkok") && !timezone_ok("Asia/../x") && !timezone_ok("Asia//Bangkok") && !timezone_ok("Asia/Bang kok"));
    }

    #[test]
    fn the_person_and_their_password_hash() {
        let h = "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1";
        let a = parse(&format!("disk = /dev/sda\nerase = yes\nuser = rung\nfull_name = รุ่ง กิตติคุณ\npassword = {h}\n")).unwrap();
        assert_eq!(a.user, Some(User { name: "rung".into(), full_name: "รุ่ง กิตติคุณ".into(), password: Some(h.into()), phone: None, spares: None }));
        let a = parse("disk = /dev/sda\nerase = yes\nuser = som-o_2\n").unwrap();
        assert_eq!(a.user, Some(User { name: "som-o_2".into(), full_name: "som-o_2".into(), password: None, phone: None, spares: None }));
        // a password itself is refused, so it is never written down by mistake
        let p = parse("disk = /dev/sda\nerase = yes\nuser = rung\npassword = secret123\n").unwrap_err();
        assert!(p[0].message.contains("$6$ hash"), "{p:?}");
        for bad in ["Rung", "1rung", "root", "wheel", "audio", "ru ng", "รุ่ง", ""] {
            assert!(!user_ok(bad), "{bad}");
        }
        assert!(!full_name_ok("a:b") && !full_name_ok("a,b") && !full_name_ok(&"ก".repeat(65)));
        assert!(password_hash_ok("$6$rounds=10000$saltstringsaltst$OW1/O6BYHV6BcXZu8QVeXbDWra3Oeqh0sbHbbMCVNSnCM/UrjmM0Dp8vOuZeHBy/YTBmSK6H9qs/y3RnOaw5v."));
        assert!(!password_hash_ok("$6$salt$short") && !password_hash_ok("$1$abc$def") && !password_hash_ok(&h.replace('n', ":")));
        let p = parse("disk = /dev/sda\nerase = yes\nfull_name = x\n").unwrap_err();
        assert!(p[0].message.contains("give user too"));
    }

    /// The one rule of names (docs/name-rules.md): made only as it is kept, never under the system's or the office's.
    #[test]
    fn a_new_name_is_made_as_it_is_kept() {
        for (given, is) in phai_sys::login::TRICKS {
            assert_eq!(user_ok(given), *is == Some(*given), "{given:?}");
        }
        for no in ["_noi", "admins", "office", "postgres", "www-data"] {
            assert!(!user_ok(no), "{no}");
        }
        assert!(user_ok("noi") && user_ok("som-o_2"));
    }
}
