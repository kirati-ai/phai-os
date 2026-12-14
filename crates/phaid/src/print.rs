//! The print role (blueprint 10.2, พม1): what phaid makes ready before `phai-print serve` starts.
//! Its user `phai-print` and the spool it owns, `/etc/phai/print-server.conf` the first time (with
//! `find = yes`: the printers on the LAN are shared at once), and the firewall's port 631 for the
//! office's own networks. `phai-print serve` starts as root for port 631 and becomes `phai-print`.

pub const USER: &str = "phai-print";
#[cfg_attr(not(unix), allow(dead_code))]
pub const SPOOL: &str = "/var/spool/phai-print";
#[cfg_attr(not(unix), allow(dead_code))]
const CONF: &str = "/etc/phai/print-server.conf";
#[cfg_attr(not(unix), allow(dead_code))]
const FIREWALL: &str = "/etc/phai/firewall.conf";

pub const PORT_LINES: [(u16, &str); 1] = [(631, "lan tcp 631  the office's printers by IPP (phai-print), from the office's own networks only")];

/// print-server.conf as it is first written: every printer found on the network shared.
pub const FIRST_CONF: &str = "# Phai Server's print role (phai-print serve; docs/blueprint.md 10.2). Written by phaid when the role was turned on.
# find = yes: the IPP printers found on the network are shared as they are found at each start.
# A printer of your own: a [queue] with name (a-z, 0-9, -), title and uri (the printer's ipp:// address).
listen = 0.0.0.0:631
spool = /var/spool/phai-print
find = yes
";

#[cfg(unix)]
pub fn ready() -> Result<String, String> {
    phai_sys::account::system_user(USER, SPOOL)?;
    let mut notes = Vec::new();
    if !std::path::Path::new(CONF).exists() {
        let tmp = format!("{CONF}.new");
        std::fs::write(&tmp, FIRST_CONF).and_then(|_| std::fs::rename(&tmp, CONF)).map_err(|e| format!("{CONF}: {e}"))?;
        notes.push("print-server.conf written".to_string());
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
    fn the_role_s_files() {
        let cd = include_str!("../../../server/iso/overlay/etc/phai/firewall.conf");
        assert_eq!(crate::mail::with_lines(cd, &PORT_LINES), None, "the CD's firewall has 631 already");
        let old = "tcp 22   SSH\n";
        let new = crate::mail::with_lines(old, &PORT_LINES).unwrap();
        let rules = phai_fw::conf::parse(&new).unwrap();
        assert_eq!(rules.iter().filter(|r| r.port == 631).map(|r| r.lan_only).collect::<Vec<_>>(), [true]);
        let c = phai_print::server::Config::parse(FIRST_CONF).unwrap();
        assert!(c.find && c.queues.is_empty() && c.listen == "0.0.0.0:631");
        let svc = include_str!("../../../server/iso/overlay/etc/phai/services/phai-print");
        assert!(svc.contains("run = /usr/local/bin/phai-print serve"));
        let _ = USER;
    }
}
