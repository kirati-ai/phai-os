//! The mail role (docs/mail.md ม4; blueprint 7.1 decision 55, role 1): what phaid does when
//! จัดการเซิร์ฟเวอร์ or Phai Mail turns it on (services.rs, `service-on name=mail`):
//! - the user `phai-mail` (no login, no shell), which phai-mail-server becomes after taking its ports and
//!   which owns the mail boxes in /var/lib/phai-mail;
//! - its certificate from the office's authority (crate::https::mail_cert), the key readable by
//!   the group phai-mail only;
//! - the firewall's lines for its ports, added to /etc/phai/firewall.conf when a machine installed
//!   before ม4 lacks them: 25 open (mail from the internet comes only when the router sends it), the
//!   people's own ports (143, 993, 587, 465) open to the office's networks only (people away come in
//!   by the office's VPN, role 8).
//!
//! Turning it off stops phai-mail-server and keeps everything: the mail, the settings, the certificate.

#![cfg_attr(not(unix), allow(dead_code))]

pub const USER: &str = "phai-mail";
pub const BOXES: &str = "/var/lib/phai-mail";
const FIREWALL: &str = "/etc/phai/firewall.conf";

/// The firewall's lines (phai-fw's format), a port each.
pub const PORT_LINES: [(u16, &str); 5] = [
    (25, "tcp 25   mail coming in (phai-mail-server): from other mail servers, when the router sends port 25 here"),
    (143, "lan tcp 143  reading mail by IMAP with STARTTLS (phai-mail-server), from the office's own networks only"),
    (993, "lan tcp 993  reading mail by IMAP in TLS (phai-mail-server), from the office's own networks only"),
    (587, "lan tcp 587  people sending mail, STARTTLS and a login (phai-mail-server), from the office's own networks only"),
    (465, "lan tcp 465  people sending mail in TLS with a login (phai-mail-server), from the office's own networks only"),
];

/// The firewall's text with the mail role's ports: None when every port has a line already (any
/// line, `lan` or not, that is not a comment: a line the owner wrote is left as it is).
pub fn with_ports(firewall: &str) -> Option<String> {
    with_lines(firewall, &PORT_LINES)
}

/// The firewall's text with each of `lines` whose TCP port has no line yet (the mail role's, the
/// print role's and the Phai Desk centre's): None when none is missing. A line `on SERVICE ...` counts.
pub fn with_lines(firewall: &str, lines: &[(u16, &str)]) -> Option<String> {
    let open: Vec<u16> = firewall
        .lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split('#').next().unwrap_or("").split_whitespace().collect();
            // `on SERVICE` first (phai-fw's conf.rs), then `lan`: an `on` line has its port too
            let w: &[&str] = if w.first() == Some(&"on") { w.get(2..).unwrap_or(&[]) } else { &w };
            let w: &[&str] = if w.first() == Some(&"lan") { &w[1..] } else { w };
            (w.first() == Some(&"tcp")).then(|| w.get(1)?.parse::<u16>().ok())?
        })
        .collect();
    let missing: Vec<&str> = lines.iter().filter(|(p, _)| !open.contains(p)).map(|(_, l)| *l).collect();
    if missing.is_empty() {
        return None;
    }
    let mut t = firewall.to_string();
    if !t.is_empty() && !t.ends_with('\n') {
        t.push('\n');
    }
    for l in missing {
        t.push_str(l);
        t.push('\n');
    }
    Some(t)
}

/// The names a mail client may use for this server, for its certificate: `mail`, and for the
/// office's domain and each of mail.conf's domains `mail.DOMAIN` and `HOST.DOMAIN` (the MX
/// record's target), then the server name mail.conf gives. Each checked as a host name, once.
pub fn names(conf: &str, domain: &str, host: &str) -> Vec<String> {
    let label = |l: &str| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !l.starts_with('-') && !l.ends_with('-');
    let name_ok = |n: &str| !n.is_empty() && n.len() <= 253 && n.split('.').all(label);
    let mut domains = vec![domain.to_ascii_lowercase()];
    let mut named: Vec<String> = Vec::new();
    for line in conf.lines() {
        let line = line.split('#').next().unwrap_or("");
        let Some((k, v)) = line.split_once('=') else { continue };
        let words = v.split_whitespace().map(|n| n.trim_end_matches('.').to_ascii_lowercase());
        match k.trim() {
            "domain" => domains.extend(words.take(16)),
            "hostname" => named.extend(words.take(1)),
            _ => {}
        }
    }
    let host = host.to_ascii_lowercase();
    let mut out: Vec<String> = Vec::new();
    let mut add = |n: String| {
        if name_ok(&n) && !out.contains(&n) {
            out.push(n);
        }
    };
    add("mail".into());
    for d in &domains {
        add(format!("mail.{d}"));
        add(format!("{host}.{d}"));
    }
    for n in named {
        add(n);
    }
    out
}

/// Before the role starts: its user, its certificate, its firewall lines. What could not be made
/// is said; the certificate missing leaves the role on port 25 alone (phai-mail-server says so).
#[cfg(unix)]
pub fn ready() -> Result<String, String> {
    let (_, gid) = phai_sys::account::system_user(USER, BOXES)?;
    let mut notes = Vec::new();
    if let Err(e) = crate::https::mail_cert(gid) {
        notes.push(format!("the mail certificate: {e}"));
    }
    let fw = std::fs::read_to_string(FIREWALL).unwrap_or_default();
    if let Some(t) = with_ports(&fw) {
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
    fn the_firewalls_lines() {
        let cd = include_str!("../../../server/iso/overlay/etc/phai/firewall.conf");
        assert_eq!(with_ports(cd), None, "the CD's firewall has them already");
        let old = "tcp 22   SSH\nlan tcp 445  shared folders\n# tcp 25 a comment is not a line\ntcp 587 opened to all by hand";
        let new = with_ports(old).unwrap();
        let rules = phai_fw::conf::parse(&new).unwrap();
        let lan = |p: u16| rules.iter().filter(|r| r.port == p).map(|r| r.lan_only).collect::<Vec<_>>();
        assert_eq!(lan(25), vec![false], "the internet's mail servers may reach 25");
        assert_eq!(lan(993), vec![true]);
        assert_eq!(lan(587), vec![false], "the owner's own line is left alone, not added again");
        assert_eq!(with_ports(&new), None, "added once");
        // a line that opens a port only while a service is on is a line for that port too
        assert_eq!(with_lines("on phai-ssh tcp 22 SSH\n", &[(22, "tcp 22 SSH again")]), None);
        assert_eq!(with_lines("on phai-ssh lan tcp 22 SSH\n", &[(22, "tcp 22 SSH again")]), None);
        assert!(with_lines("on\n", &[(22, "tcp 22 SSH")]).is_some(), "a broken line is no port");
    }

    #[test]
    fn the_certificates_names() {
        assert_eq!(names("", "home.arpa", "office-srv"), ["mail", "mail.home.arpa", "office-srv.home.arpa"]);
        let conf = "domain = Example.co.th office.example.co.th\nhostname = mx1.example.co.th # the one in MX\nmax-size = 25\n";
        assert_eq!(
            names(conf, "home.arpa", "office-srv"),
            ["mail", "mail.home.arpa", "office-srv.home.arpa", "mail.example.co.th", "office-srv.example.co.th", "mail.office.example.co.th", "office-srv.office.example.co.th", "mx1.example.co.th"]
        );
        // Thai, a wildcard or junk is never put in a certificate
        assert_eq!(names("domain = ไทย.com *.x.com bad_name\n", "home.arpa", "srv").len(), 3);
        // the office's domain named again in mail.conf: once
        assert_eq!(names("domain = home.arpa", "home.arpa", "srv").len(), 3);
    }
}
