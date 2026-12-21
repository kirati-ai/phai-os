//! The Phai Desk centre role, ศูนย์รีโมทไผ่ (blueprint 7.1 decision 50: "phai-desk ด้วย"; docs/decisions.md
//! 2026-12-21): Phai Desk's relay (`phai-desk-relay`, from ../phai-desk/relay-rs) on this server, so the office's
//! technicians reach its computers by their support IDs when the two cannot reach each other directly (an agent at
//! home, a branch behind another router). What phaid does when จัดการเซิร์ฟเวอร์ or the role's own window turns it
//! on (services.rs, `service-on name=desk`):
//! - the user `phai-desk` (no login, no shell, no home), which the relay runs as from the start: its port 5601 needs
//!   no capability, so it never holds root;
//! - `/etc/phai/desk/` (`root:phai-desk 0750`) and in it `agent-secret` the first time (`root:phai-desk 0640`): 32
//!   bytes from the kernel as 64 hex digits, the shared secret every agent and the technicians' consoles sign their
//!   hello with (the relay refuses to start without one). Never written again while it exists, never logged, never
//!   in a URL or on the screen: the window says where it is, readable by the machine's administrators;
//! - the firewall's line for 5601, `on phai-desk-relay`: open only while the role is turned on, from anywhere (an
//!   agent away from the office comes in through the router), added to firewall.conf when a machine installed before
//!   this role lacks it.
//!
//! Turning it off stops the relay (phai-init) and closes 5601 (phai-fw's `on`); the secret stays, so the agents
//! already set up need nothing new when it is turned on again.

#![cfg_attr(not(unix), allow(dead_code))]

pub const USER: &str = "phai-desk";
pub const DIR: &str = "/etc/phai/desk";
pub const SECRET: &str = "/etc/phai/desk/agent-secret";
pub const PORT: u16 = 5601;
const FIREWALL: &str = "/etc/phai/firewall.conf";

/// The firewall's line (phai-fw's format): open only while the relay is linked in a runlevel.
pub const PORT_LINES: [(u16, &str); 1] = [(PORT, "on phai-desk-relay tcp 5601  Phai Desk's relay (phai-desk-relay): agents and technicians from anywhere, only while ศูนย์รีโมทไผ่ is turned on")];

/// The secret as the relay reads it (a file holding nothing else): 64 lowercase hex digits.
pub fn secret_text(bytes: &[u8; 32]) -> String {
    let mut s = String::with_capacity(65);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s.push('\n');
    s
}

/// Is a secret file's text one the relay may use (what phaid writes, or one the keeper wrote: at least 32
/// characters with no space or control inside)? A file that is not is made again, never used.
pub fn secret_ok(text: &str) -> bool {
    let t = text.trim();
    t.len() >= 32 && t.len() <= 512 && t.bytes().all(|b| b.is_ascii_graphic())
}

/// Before the role starts: its user, its folder and secret, its firewall line. What is said back.
#[cfg(unix)]
pub fn ready() -> Result<String, String> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let (_, gid) = phai_sys::account::system_user(USER, "/var/empty")?;
    let mut notes = Vec::new();
    // the folder: a link put in its place is refused, never followed
    match std::fs::symlink_metadata(DIR) {
        Ok(m) if !m.is_dir() => return Err(format!("{DIR} is not a folder: refusing to put the relay's secret there")),
        Ok(_) => {}
        Err(_) => std::fs::create_dir_all(DIR).map_err(|e| format!("{DIR}: {e}"))?,
    }
    std::os::unix::fs::chown(DIR, Some(0), Some(gid)).map_err(|e| format!("{DIR}: {e}"))?;
    std::fs::set_permissions(DIR, std::fs::Permissions::from_mode(0o750)).map_err(|e| format!("{DIR}: {e}"))?;
    let have = match std::fs::symlink_metadata(SECRET) {
        Ok(m) if m.is_file() => std::fs::read_to_string(SECRET).is_ok_and(|t| secret_ok(&t)),
        _ => false,
    };
    if !have {
        let bytes = crate::https::random::<32>().map_err(|e| format!("random from the kernel: {e}"))?;
        let tmp = format!("{SECRET}.new");
        let _ = std::fs::remove_file(&tmp);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o640).open(&tmp).map_err(|e| format!("{tmp}: {e}"))?;
        f.write_all(secret_text(&bytes).as_bytes()).and_then(|_| f.sync_all()).map_err(|e| format!("{tmp}: {e}"))?;
        std::os::unix::fs::chown(&tmp, Some(0), Some(gid)).map_err(|e| format!("{tmp}: {e}"))?;
        std::fs::rename(&tmp, SECRET).map_err(|e| format!("{SECRET}: {e}"))?;
        notes.push("the relay's secret made".to_string());
    } else {
        // the keeper's file, or ours from before: its owner and mode put right
        std::os::unix::fs::chown(SECRET, Some(0), Some(gid)).map_err(|e| format!("{SECRET}: {e}"))?;
        std::fs::set_permissions(SECRET, std::fs::Permissions::from_mode(0o640)).map_err(|e| format!("{SECRET}: {e}"))?;
    }
    let fw = std::fs::read_to_string(FIREWALL).unwrap_or_default();
    if let Some(t) = crate::mail::with_lines(&fw, &PORT_LINES) {
        let tmp = format!("{FIREWALL}.new");
        std::fs::write(&tmp, t).and_then(|_| std::fs::rename(&tmp, FIREWALL)).map_err(|e| format!("{FIREWALL}: {e}"))?;
        match std::process::Command::new("phai-fw").arg("apply").output() {
            Ok(o) if o.status.success() => {}
            Ok(o) => notes.push(format!("phai-fw apply: {}", String::from_utf8_lossy(&o.stderr).trim())),
            Err(e) => notes.push(format!("phai-fw apply: {e}")),
        }
    }
    Ok(notes.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_secret_is_hex_from_the_bytes() {
        let s = secret_text(&[0xab; 32]);
        assert_eq!(s.len(), 65);
        assert_eq!(&s[..4], "abab");
        assert!(s.ends_with('\n'));
        assert!(secret_ok(&s));
        // what the relay reads back from a file holding nothing else is the same (trimmed)
        assert_eq!(s.trim().len(), 64);
        assert!(!secret_ok(""), "an empty file is made again");
        assert!(!secret_ok("short"), "too short to stand against guessing");
        assert!(!secret_ok("a secret with spaces in it that is long enough"), "a space would be cut by the relay");
        assert!(!secret_ok(&"x".repeat(600)));
    }

    #[test]
    fn the_firewalls_line() {
        let cd = include_str!("../../../server/iso/overlay/etc/phai/firewall.conf");
        assert_eq!(crate::mail::with_lines(cd, &PORT_LINES), None, "the CD's firewall has it already");
        let old = "on phai-ssh tcp 22  SSH\nlan tcp 445  shared folders\n";
        let new = crate::mail::with_lines(old, &PORT_LINES).unwrap();
        let rules = phai_fw::conf::parse(&new).unwrap();
        let r: Vec<_> = rules.iter().filter(|r| r.port == PORT).collect();
        assert_eq!(r.len(), 1);
        assert!(!r[0].lan_only, "agents away from the office come in through the router");
        assert_eq!(r[0].service.as_deref(), Some("phai-desk-relay"), "open only while the role is on");
        assert_eq!(crate::mail::with_lines(&new, &PORT_LINES), None, "added once");
        // the keeper's own line for 5601 (lan only, say) is left as it is
        assert_eq!(crate::mail::with_lines("lan tcp 5601 mine\n", &PORT_LINES), None);
    }

    /// The CD's service file: the relay as its own user (never root), its secret from the file phaid makes (never
    /// on the command line, which `ps` shows everyone), on the port the firewall opens, with an office's limits.
    #[test]
    fn the_service_runs_the_relay_with_least_rights() {
        let text = include_str!("../../../server/iso/overlay/etc/phai/services/phai-desk-relay");
        let s = phai_init::Service::parse("phai-desk-relay", text).unwrap();
        assert_eq!(s.user.as_deref(), Some(USER));
        let w: Vec<&str> = s.run.split_whitespace().collect();
        let arg = |k: &str| w.iter().position(|a| *a == k).and_then(|i| w.get(i + 1)).copied();
        assert_eq!(w[0], "/usr/local/bin/phai-desk-relay");
        assert_eq!(arg("--secret-file"), Some(SECRET));
        assert!(arg("--secret").is_none() && arg("--grant-secret").is_none(), "no secret where ps shows it");
        assert_eq!(arg("--port"), Some("5601"));
        let n = |k: &str| arg(k).and_then(|v| v.parse::<u64>().ok()).unwrap();
        // what the descriptors need (one a connection, four more a session) stays under Linux's usual 4096
        assert!(n("--max-connections") + 4 * n("--max-sessions") + 64 <= 4096);
        assert!(n("--max-per-address") <= 256);
        assert!(s.before.iter().any(|b| b == "/usr/local/bin/phai-fw refresh phai-desk-relay"));
        // each Phai OS machine's own key (phai-desk a997fbd) and the relay's status, in folders of phai-desk's alone
        assert_eq!(arg("--machines-file"), Some("/var/lib/phai-desk-relay/machines"));
        assert_eq!(arg("--status-file"), Some("/run/phai-desk-relay/status"));
        let made = s.before.iter().find(|b| b.contains("/run/phai-desk-relay")).expect("the folders made before it starts");
        assert!(made.contains("mkdir -p /var/lib/phai-desk-relay /run/phai-desk-relay"));
        assert!(made.contains("chown phai-desk:phai-desk /var/lib/phai-desk-relay /run/phai-desk-relay"));
        assert!(made.contains("chmod 0700 /var/lib/phai-desk-relay /run/phai-desk-relay"));
        assert!(crate::services::ROLES.contains(&("desk", "phai-desk-relay")));
        // the program the service runs is the one whose absence keeps the role out of เพิ่มบริการ
        assert_eq!(crate::services::program_of("desk"), Some(w[0]));
        assert_eq!(crate::services::program_of("mail"), None);
    }
}
