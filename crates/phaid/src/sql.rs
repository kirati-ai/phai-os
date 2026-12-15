//! The database role's office switch (docs/sql.md, ฐ2): whether the office's machines may reach
//! phai-sql-server, and everything that follows from it, kept in step by phaid.
//!
//! /etc/phai/sql.conf says `office = yes` or `no` (none: no). From it phaid writes:
//! - the service file /etc/phai/services/phai-sql: 127.0.0.1:3306 only, or 0.0.0.0:3306 with TLS
//!   required (`--require-tls`; the socket stays open to this machine's programs without TLS, as
//!   MySQL's require_secure_transport has it);
//! - the certificate for it in /etc/phai/sql-tls (the chain and the key in PEM, owned by the user
//!   phai-sql): the same certificate the admin pages use, signed by this machine's own authority
//!   (crate::https), whose certificate the office's machines trust once (/phai/phai-ca.crt);
//! - the firewall's line for port 3306, open to the office's own networks only (`lan`), added to
//!   /etc/phai/firewall.conf when a machine installed before ฐ2 lacks it.
//!
//! `ssh = yes` (2026-12-15, the owner: "ทำตามข้อเสนอ"): the database reached through SSH, with no
//! port opened. phaid puts ฐานข้อมูลไผ่'s block at the end of /etc/ssh/sshd_config ([`sshd_with`]):
//! the machine's owners (group wheel) and the people of the group phai-sql-ssh may go through to
//! 127.0.0.1:3306 and nowhere else (phai-ssh's `Policy::may_open`; OpenSSH's sshd reads the block
//! the same way), while the role is on; `ssh = no` or the role off takes the block away. phai-ssh reads the file at each connection.
//!
//! [`settle`] does this whenever phaid starts, once an hour (บร2) and whenever Phai SQL changes the
//! switch, so a service file put back by an update, a certificate made again (its 90 days, a new address) or
//! a lost key are all made right again; the server is started again only when something it reads
//! has changed: by `phai-init reload` when its service file changed (phai-init keeps each file as
//! it read it, so `restart` alone would run the old line), by `restart` when only the certificate
//! did.

#![cfg_attr(not(unix), allow(dead_code))]

/// What [`settle`] changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Changed {
    pub service: bool,
    pub certificate: bool,
}

/// phai-init's word for a change: `reload` for a new service file, `restart` for a certificate
/// alone, nothing for nothing.
pub fn how_to_start_again(c: Changed) -> Option<&'static str> {
    if c.service {
        Some("reload")
    } else if c.certificate {
        Some("restart")
    } else {
        None
    }
}

/// The switch.
pub const CONF: &str = "/etc/phai/sql.conf";
pub const SERVICE: &str = "/etc/phai/services/phai-sql";
/// The server's certificate chain and key, for the user phai-sql only.
pub const TLS_DIR: &str = "/etc/phai/sql-tls";
const FIREWALL: &str = "/etc/phai/firewall.conf";
const ON: &str = "/etc/runlevels/default/phai-sql";
/// The database's port, the MySQL protocol's own.
pub const PORT: u16 = 3306;
const PORT_LINE: &str = "lan tcp 3306 the database (phai-sql) when Phai SQL lets the office in, from the office's own networks only";

/// `office = yes` in sql.conf's text (`#` starts a comment; yes, true, 1 or on).
pub fn office_in(conf: &str) -> bool {
    said_yes(conf, "office")
}

/// `ssh = yes` in sql.conf's text: the database through SSH.
pub fn ssh_in(conf: &str) -> bool {
    said_yes(conf, "ssh")
}

fn said_yes(conf: &str, key: &str) -> bool {
    conf.lines().filter_map(|l| l.split('#').next()?.split_once('=')).any(|(k, v)| k.trim() == key && matches!(v.trim(), "yes" | "true" | "1" | "on"))
}

pub fn conf_text(office: bool, ssh: bool) -> String {
    let yn = |b: bool| if b { "yes" } else { "no" };
    format!(
        "# The database role (docs/sql.md): may the office's machines reach it, and through SSH? Written by Phai SQL\n\
         # through phaid; phaid writes the service file, the certificate, the firewall's line and sshd_config's block from it.\n\
         office = {}\nssh = {}\n",
        yn(office),
        yn(ssh)
    )
}

/// The group whose people may reach the database through SSH (besides the owners, wheel).
pub const SSH_GROUP: &str = "phai-sql-ssh";
pub const SSHD_CONFIG: &str = "/etc/ssh/sshd_config";
const SSH_BEGIN: &str = "# ฐานข้อมูลไผ่ through SSH (phaid, docs/sql.md): owners and the group phai-sql-ssh reach the database only";
const SSH_END: &str = "# end of ฐานข้อมูลไผ่ through SSH";

/// sshd_config's text with ฐานข้อมูลไผ่'s block taken away, and put at the end when `on` (a Match
/// block lasts to the next Match or the file's end, so it must be last). The rest stays as it was.
pub fn sshd_with(text: &str, on: bool) -> String {
    let mut out = String::new();
    let mut inside = false;
    for l in text.lines() {
        if l.trim() == SSH_BEGIN {
            inside = true;
            continue;
        }
        if inside {
            if l.trim() == SSH_END {
                inside = false;
            }
            continue;
        }
        out.push_str(l);
        out.push('\n');
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    if on {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("{SSH_BEGIN}\nMatch Group wheel,{SSH_GROUP}\n\tAllowTcpForwarding local\n\tPermitOpen 127.0.0.1:{PORT} localhost:{PORT}\n{SSH_END}\n"));
    }
    out
}

/// The service file for the switch. `office = no` is, byte for byte, the file on the CD.
pub fn service_text(office: bool) -> String {
    let head = "# Phai Server's เซิร์ฟเวอร์ฐานข้อมูล role (phai-sql-server from ../phai-sql, the MySQL protocol; blueprint\n\
                # decision 50, role 4; docs/sql.md): not in a runlevel until Phai SQL turns it on (phaid's service-on sql,\n\
                # which makes the user phai-sql first). phaid writes this file from /etc/phai/sql.conf (crates/phaid/src/sql.rs):\n";
    let (said, listen) = if office {
        (
            "# the office's machines may come in, over TLS only (the socket stays open to this machine's programs).\n",
            format!("--listen 0.0.0.0:{PORT} --socket /run/phai-sql/phai-sql.sock --time-zone +07:00 --tls-cert {TLS_DIR}/chain.pem --tls-key {TLS_DIR}/key.pem --require-tls"),
        )
    } else {
        ("# this machine only, 127.0.0.1:3306 and the socket (PHP's and the mysql client's \"localhost\").\n", format!("--listen 127.0.0.1:{PORT} --socket /run/phai-sql/phai-sql.sock --time-zone +07:00"))
    };
    format!(
        "{head}{said}\
         before = mkdir -p /var/lib/phai-sql /run/phai-sql && chown -R phai-sql:phai-sql /var/lib/phai-sql && chown phai-sql:phai-sql /run/phai-sql && chmod 0700 /var/lib/phai-sql && chmod 0755 /run/phai-sql\n\
         user = phai-sql\n\
         run = /usr/local/bin/phai-sql-server /var/lib/phai-sql {listen}\n\
         after = phai-ntp\n"
    )
}

/// The firewall's text with port 3306 open to the office's networks: None when a line already
/// opens it (any line, `lan` or not, that is not a comment).
pub fn with_port(firewall: &str) -> Option<String> {
    let has = firewall.lines().map(|l| l.split('#').next().unwrap_or("").split_whitespace().collect::<Vec<_>>()).any(|w| {
        let w: Vec<&str> = if w.first() == Some(&"lan") { w[1..].to_vec() } else { w };
        w.first() == Some(&"tcp") && w.get(1).and_then(|p| p.parse::<u16>().ok()) == Some(PORT)
    });
    if has {
        return None;
    }
    let mut t = firewall.to_string();
    if !t.is_empty() && !t.ends_with('\n') {
        t.push('\n');
    }
    t.push_str(PORT_LINE);
    t.push('\n');
    Some(t)
}

/// The chain (the server's certificate, then the authority's) and the key, in PEM.
pub fn pem_files(chain: &[Vec<u8>], key: &[u8; 32]) -> Option<(String, String)> {
    Some((chain.iter().map(|der| phai_tls::x509::pem(der)).collect(), phai_tls::x509::pem_key(key)?))
}

/// The service file's `run` line.
pub fn run_line(service: &str) -> Option<&str> {
    service.lines().find_map(|l| l.trim().strip_prefix("run").map(str::trim_start)?.strip_prefix('=').map(str::trim))
}

/// The command line of the running server, among `(pid, /proc/PID/cmdline)`: the one serving
/// `/var/lib/phai-sql` (not a `--version` or `--set-password` run), its words joined by spaces.
pub fn running(cmdlines: &[(u32, Vec<u8>)]) -> Option<String> {
    cmdlines.iter().find_map(|(_, c)| {
        let w: Vec<String> = c.split(|b| *b == 0).filter(|w| !w.is_empty()).map(|w| String::from_utf8_lossy(w).into_owned()).collect();
        (w.first()?.ends_with("phai-sql-server") && w.get(1).map(String::as_str) == Some(crate::services::SQL_DIR) && w.iter().any(|a| a == "--listen")).then(|| w.join(" "))
    })
}

/// The user phai-sql's uid and gid, from /etc/passwd's text.
pub fn ids(passwd: &str) -> Option<(u32, u32)> {
    let f: Vec<&str> = passwd.lines().find(|l| l.split(':').next() == Some(crate::services::SQL_USER))?.split(':').collect();
    Some((f.get(2)?.parse().ok()?, f.get(3)?.parse().ok()?))
}

#[cfg(unix)]
mod on_linux {
    use super::*;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::path::Path;

    /// `text` at `path` unless it is there already, by a new file renamed over the old (never
    /// half a file); true: written.
    fn put(path: &str, text: &str, mode: u32, owner: Option<(u32, u32)>) -> Result<bool, String> {
        let same = std::fs::read(path).is_ok_and(|b| b == text.as_bytes());
        let meta = std::fs::metadata(path).ok();
        let right_owner = owner.is_none_or(|(u, g)| meta.as_ref().is_some_and(|m| std::os::unix::fs::MetadataExt::uid(m) == u && std::os::unix::fs::MetadataExt::gid(m) == g));
        let right_mode = meta.as_ref().is_some_and(|m| m.permissions().mode() & 0o777 == mode);
        if same && right_owner && right_mode {
            return Ok(false);
        }
        let tmp = format!("{path}.phaid");
        let _ = std::fs::remove_file(&tmp);
        let w = || -> std::io::Result<()> {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(mode).open(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            if let Some((u, g)) = owner {
                std::os::unix::fs::chown(&tmp, Some(u), Some(g))?;
            }
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode))?;
            std::fs::rename(&tmp, path)
        };
        w().map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("{path}: {e}")
        })?;
        Ok(!same)
    }

    pub fn office() -> bool {
        office_in(&std::fs::read_to_string(CONF).unwrap_or_default())
    }

    pub fn ssh() -> bool {
        ssh_in(&std::fs::read_to_string(CONF).unwrap_or_default())
    }

    /// sshd_config's block as sql.conf says, and the group when it is on (no restart: phai-ssh
    /// reads the file at each connection).
    pub fn settle_ssh() -> Result<(), String> {
        let on = ssh() && std::fs::symlink_metadata(ON).is_ok();
        if on && !std::fs::read_to_string("/etc/group").unwrap_or_default().lines().any(|l| l.split(':').next() == Some(SSH_GROUP)) {
            let o = std::process::Command::new("addgroup").args(["-S", SSH_GROUP]).output().map_err(|e| format!("addgroup: {e}"))?;
            if !o.status.success() {
                return Err(format!("addgroup {SSH_GROUP}: {}", String::from_utf8_lossy(&o.stderr).trim()));
            }
        }
        let Ok(text) = std::fs::read_to_string(SSHD_CONFIG) else {
            return if on { Err(format!("{SSHD_CONFIG}: not there")) } else { Ok(()) };
        };
        let want = sshd_with(&text, on);
        if want != text {
            put(SSHD_CONFIG, &want, 0o644, None)?;
        }
        Ok(())
    }

    /// Everything made to follow sql.conf; what changed of what the server reads (it must start
    /// again to see it).
    pub fn settle() -> Result<Changed, String> {
        settle_ssh()?;
        let office = office();
        let mut changed = Changed::default();
        if office {
            let Some(owner) = ids(&std::fs::read_to_string("/etc/passwd").unwrap_or_default()) else {
                return Err("no user phai-sql yet (turn the role on first)".into());
            };
            let cfg = crate::https::config().map_err(|e| format!("the certificate: {e}"))?;
            let (chain, key) = pem_files(&cfg.chain, &cfg.key).ok_or("the certificate's key is not a P-256 key")?;
            std::fs::create_dir_all(TLS_DIR).map_err(|e| format!("{TLS_DIR}: {e}"))?;
            std::os::unix::fs::chown(TLS_DIR, Some(owner.0), Some(owner.1)).map_err(|e| format!("{TLS_DIR}: {e}"))?;
            std::fs::set_permissions(TLS_DIR, std::fs::Permissions::from_mode(0o700)).map_err(|e| format!("{TLS_DIR}: {e}"))?;
            changed.certificate |= put(&format!("{TLS_DIR}/chain.pem"), &chain, 0o644, Some(owner))?;
            changed.certificate |= put(&format!("{TLS_DIR}/key.pem"), &key, 0o600, Some(owner))?;
            let fw = std::fs::read_to_string(FIREWALL).unwrap_or_default();
            if let Some(t) = with_port(&fw) {
                put(FIREWALL, &t, 0o644, None)?;
                let o = std::process::Command::new("phai-fw").arg("apply").output().map_err(|e| format!("phai-fw apply: {e}"))?;
                if !o.status.success() {
                    return Err(format!("phai-fw apply: {}", String::from_utf8_lossy(&o.stderr).trim()));
                }
            }
        }
        // the file on a machine whose role was never on stays as the CD has it
        let text = service_text(office);
        if Path::new(SERVICE).exists() || office {
            changed.service |= put(SERVICE, &text, 0o644, None)?;
        }
        // a server still running another line (phaid stopped between writing and starting it
        // again): phai-init read the old file, so a reload starts it with this one
        if let (Some(now), Some(want)) = (running(&cmdlines()), run_line(&text)) {
            if now != want {
                changed.service = true;
            }
        }
        Ok(changed)
    }

    /// Every process's command line (/proc/PID/cmdline).
    fn cmdlines() -> Vec<(u32, Vec<u8>)> {
        std::fs::read_dir("/proc")
            .map(|rd| rd.flatten().filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok()).filter_map(|p| Some((p, std::fs::read(format!("/proc/{p}/cmdline")).ok()?))).collect())
            .unwrap_or_default()
    }

    /// The server started again to see what changed, when the role is on.
    pub fn restart(c: Changed) -> String {
        let Some(verb) = how_to_start_again(c) else { return String::new() };
        if std::fs::symlink_metadata(ON).is_err() {
            return String::new();
        }
        let args: &[&str] = if verb == "reload" { &["reload"] } else { &["restart", "phai-sql"] };
        match std::process::Command::new("phai-init").args(args).output() {
            Ok(o) if o.status.success() => format!("phai-sql started again (phai-init {verb})"),
            Ok(o) => format!("phai-init {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim()),
            Err(e) => format!("phai-init {}: {e}", args.join(" ")),
        }
    }

    /// The switch set (sql.conf written), then everything made to follow it; the server started
    /// again if it is on and something changed. Says what it did.
    /// The switches given set (sql.conf written, the other kept), then everything made to follow.
    pub fn set(office_now: Option<bool>, ssh_now: Option<bool>) -> Result<String, String> {
        put(CONF, &conf_text(office_now.unwrap_or_else(office), ssh_now.unwrap_or_else(ssh)), 0o644, None)?;
        Ok(restart(settle()?))
    }

    /// At phaid's start: made right again, quietly unless something was.
    pub fn start() {
        match settle() {
            Ok(c) if c != Changed::default() => eprintln!("phaid: the database role's files made right again ({c:?}); {}", restart(c)),
            Ok(_) => {}
            Err(e) if office() => eprintln!("phaid: the database role: {e}"),
            Err(_) => {}
        }
    }
}

#[cfg(unix)]
pub use on_linux::{office, set, settle_ssh, ssh, start};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch() {
        assert!(!office_in(""));
        assert!(office_in(&conf_text(true, false)) && !office_in(&conf_text(false, true)));
        assert!(ssh_in(&conf_text(false, true)) && !ssh_in(&conf_text(true, false)) && !ssh_in("office = yes"));
        assert!(office_in("office=on") && !office_in("# office = yes") && !office_in("office = maybe"));
    }

    /// ฐานข้อมูลไผ่'s block: put last, taken away, never twice; the rest of the file as it was; and
    /// phai-ssh reads it as opening the database to the owners and the group only.
    #[test]
    fn the_ssh_block() {
        let alpine = "Include /etc/ssh/sshd_config.d/*.conf\nPermitRootLogin prohibit-password\nAllowTcpForwarding no\n";
        let on = sshd_with(alpine, true);
        assert!(on.starts_with(alpine) && on.ends_with(&format!("{SSH_END}\n")));
        assert_eq!(sshd_with(&on, true), on, "never twice");
        assert_eq!(sshd_with(&on, false), alpine, "taken away: the file as it was");
        assert_eq!(sshd_with(alpine, false), alpine);
        // a block the admin wrote after ours: ours moves to the end again
        let later = format!("{on}Match User backup\n\tPasswordAuthentication no\n");
        let again = sshd_with(&later, true);
        assert!(again.ends_with(&format!("{SSH_END}\n")) && again.contains("Match User backup") && again.matches(SSH_BEGIN).count() == 1);
        let p = phai_ssh::auth::policy(&on);
        let g = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(p.may_open("root", &g(&["root", "wheel"]), "127.0.0.1", 3306));
        assert!(p.may_open("somchai", &g(&[SSH_GROUP]), "localhost", 3306));
        assert!(!p.may_open("noi", &g(&["users"]), "127.0.0.1", 3306));
        assert!(!p.may_open("root", &g(&["wheel"]), "127.0.0.1", 22));
        assert!(!phai_ssh::auth::policy(alpine).may_open("root", &g(&["wheel"]), "127.0.0.1", 3306));
    }

    /// Off is the CD's file, byte for byte; on listens for the office with TLS required.
    #[test]
    fn the_service_file() {
        assert_eq!(service_text(false), include_str!("../../../server/iso/overlay/etc/phai/services/phai-sql"));
        let on = phai_init::Service::parse("phai-sql", &service_text(true)).unwrap();
        assert_eq!(on.user.as_deref(), Some("phai-sql"));
        assert!(on.run.contains("--listen 0.0.0.0:3306") && on.run.contains("--require-tls") && on.run.contains("--tls-key /etc/phai/sql-tls/key.pem"));
        assert_eq!(on.run.matches("--listen").count(), 1);
        let off = phai_init::Service::parse("phai-sql", &service_text(false)).unwrap();
        assert!(off.run.contains("--listen 127.0.0.1:3306") && !off.run.contains("tls"));
    }

    #[test]
    fn the_firewalls_line() {
        let fw = include_str!("../../../server/iso/overlay/etc/phai/firewall.conf");
        assert_eq!(with_port(fw), None, "the CD's firewall opens it already");
        let old = "tcp 22   SSH\nlan tcp 445  shared folders\n# tcp 3306 a comment is not a line";
        let new = with_port(old).unwrap();
        assert!(new.ends_with(&format!("\n{PORT_LINE}\n")));
        assert_eq!(phai_fw::conf::parse(&new).unwrap().iter().filter(|p| p.port == 3306).map(|p| p.lan_only).collect::<Vec<_>>(), vec![true]);
        assert_eq!(with_port(&new), None, "added once");
        assert_eq!(with_port("tcp 3306 open to all by hand"), None, "a line the owner wrote is left alone");
    }

    /// The chain and key as rustls's PEM reader takes them: two certificates, then the key.
    #[test]
    fn the_pem_files() {
        let now = 1_796_342_400;
        let ca = phai_tls::x509::make_ca("Phai Server CA office", phai_tls::x509::key_from([1; 32]), [9; 16], now).unwrap();
        let srv = phai_tls::x509::make_server("Phai Server CA office", &ca.key, phai_tls::x509::key_from([2; 32]), &["office".into()], &[], [8; 16], now).unwrap();
        let (chain, key) = pem_files(&[srv.der.clone(), ca.der.clone()], &srv.key).unwrap();
        assert_eq!(phai_tls::cert::pem_certificates(&chain), vec![srv.der, ca.der]);
        assert!(key.starts_with("-----BEGIN EC PRIVATE KEY-----\n") && key.ends_with("-----END EC PRIVATE KEY-----\n"));
    }

    /// The running server found by its command line and compared with the service file's.
    #[test]
    fn the_running_line() {
        let on = service_text(true);
        let want = run_line(&on).unwrap();
        assert!(want.starts_with("/usr/local/bin/phai-sql-server /var/lib/phai-sql --listen 0.0.0.0:3306"));
        let argv = |line: &str| line.split(' ').flat_map(|w| w.bytes().chain([0])).collect::<Vec<u8>>();
        let off = service_text(false);
        let procs = vec![(1, b"/sbin/init ".to_vec()), (7, argv("/usr/local/bin/phai-sql-server --version")), (9, argv(run_line(&off).unwrap()))];
        assert_eq!(running(&procs).as_deref(), run_line(&off));
        assert_ne!(running(&procs).as_deref(), Some(want), "the old line runs: start it again");
        assert_eq!(running(&procs[..2]), None);
    }

    /// A new service file needs phai-init to read it (reload); a new certificate alone, a restart.
    #[test]
    fn starting_again() {
        assert_eq!(how_to_start_again(Changed::default()), None);
        assert_eq!(how_to_start_again(Changed { service: true, certificate: true }), Some("reload"));
        assert_eq!(how_to_start_again(Changed { service: true, certificate: false }), Some("reload"));
        assert_eq!(how_to_start_again(Changed { service: false, certificate: true }), Some("restart"));
    }

    #[test]
    fn the_users_ids() {
        assert_eq!(ids("root:x:0:0::/root:/bin/sh\nphai-sql:x:103:104:Linux User,,,:/var/lib/phai-sql:/sbin/nologin\n"), Some((103, 104)));
        assert_eq!(ids("root:x:0:0::/root:/bin/sh\n"), None);
    }
}
