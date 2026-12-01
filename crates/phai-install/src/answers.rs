//! The installer's answers file: what to install where, so the console, the phone page (ก5) and
//! the Desktop's graphical installer (ด7) all hand the same core the same answers.
//!
//! One `key = value` a line, `#` comments, UTF-8. Keys a person may write:
//!
//! | key | value | if absent |
//! |---|---|---|
//! | `disk` | the whole disk to install on, `/dev/sda`, `/dev/vda`, `/dev/nvme0n1` | required |
//! | `erase` | `yes`: everything on `disk` is erased | required, so nothing is erased by default |
//! | `hostname` | the machine's name, RFC 1123: letters, digits and `-`, 1-63 characters | `phai` |
//! | `timezone` | a zone of the tz database | `Asia/Bangkok` |
//! | `boot` | `auto` (as the machine started), `bios` or `uefi` | `auto` |
//! | `ssh_key` | one OpenSSH public key for root | none |

/// Answers that passed every check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answers {
    pub disk: String,
    pub hostname: String,
    pub timezone: String,
    pub boot: Boot,
    pub ssh_key: Option<String>,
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

const KEYS: [&str; 6] = ["disk", "erase", "hostname", "timezone", "boot", "ssh_key"];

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
fn hostname_ok(h: &str) -> bool {
    (1..=63).contains(&h.len()) && h.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !h.starts_with('-') && !h.ends_with('-')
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
    match get("erase") {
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
    if problems.is_empty() {
        Ok(Answers { disk, hostname, timezone, boot, ssh_key })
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
        assert_eq!(a, Answers { disk: "/dev/sda".into(), hostname: "phai".into(), timezone: "Asia/Bangkok".into(), boot: Boot::Auto, ssh_key: None });
        let a = parse("# office server\ndisk=/dev/nvme0n1\nerase=yes\nhostname = office-1\ntimezone = UTC\nboot = uefi\nssh_key = ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIabc root@x\n").unwrap();
        assert_eq!((a.disk.as_str(), a.hostname.as_str(), a.timezone.as_str(), a.boot), ("/dev/nvme0n1", "office-1", "UTC", Boot::Uefi));
        assert!(a.ssh_key.unwrap().starts_with("ssh-ed25519 "));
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
        assert_eq!(p[0].to_string(), "line 7: no key \"colour\" (keys: disk, erase, hostname, timezone, boot, ssh_key)");
        assert_eq!(p[2].to_string(), "line 9: erase is given twice");
    }

    #[test]
    fn host_names_and_zones() {
        assert!(hostname_ok("a") && hostname_ok("phai-server-2") && hostname_ok(&"x".repeat(63)));
        assert!(!hostname_ok("") && !hostname_ok(&"x".repeat(64)) && !hostname_ok("a_b") && !hostname_ok("a.b") && !hostname_ok("ไผ่"));
        assert!(timezone_ok("Asia/Bangkok") && timezone_ok("America/Argentina/Buenos_Aires") && timezone_ok("Etc/GMT+7") && timezone_ok("UTC"));
        assert!(!timezone_ok("Bangkok") && !timezone_ok("Asia/../x") && !timezone_ok("Asia//Bangkok") && !timezone_ok("Asia/Bang kok"));
    }
}
