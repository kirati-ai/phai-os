//! `/etc/phai/firewall.conf`: the ports Phai Server opens, one per line.
//!
//! ```text
//! # [on SERVICE] [lan] proto port  what it is
//! on phai-ssh tcp 22  SSH, open only while phai-ssh is turned on
//! tcp 80   admin pages (phaid)
//! udp 5353 mDNS (phaid)
//! udp 123  NTP for the office (phai-ntp)
//! lan tcp 445  shared folders (open only to the office's own networks)
//! forward phai-vpn0     what comes in by this interface may go on to other networks
//! masquerade phai-vpn0  ...and leaves with this server's address (NAT)
//! ```
//!
//! `forward` and `masquerade` are for the VPN role (docs/vpn.md, `reach = office-lan`): phaid
//! writes them when the role is turned on. With any `forward` line, TCP's MSS is clamped to the
//! route's MTU on everything forwarded (a 1420-byte tunnel and a 1500-byte LAN).
//!
//! `on SERVICE` first: the port is open only while that service is turned on, that is linked in
//! a runlevel (`rc-update add SERVICE default`, as phai-install and phaid link one); turned off,
//! the port is closed (docs/security.md: closed by default). The link decides, not whether the
//! program runs this moment, so a restart, a crash or a firewall reloaded halfway through a
//! restart opens and closes nothing. `phai-fw refresh SERVICE` puts the rules in place again;
//! phai-rc's `rc-update add|del` and the service's own start run it.

use crate::{Port, TCP, UDP};

pub const PATH: &str = "/etc/phai/firewall.conf";

/// What Phai Server opens with no file: the same as server/iso/overlay/etc/nftables.d/phai.nft.
pub fn default_ports() -> Vec<Port> {
    parse(DEFAULT).expect("the default parses")
}

pub const DEFAULT: &str = "\
# Phai Server's firewall (phai-fw; docs/blueprint.md 2.8, ร4): the ports people may reach from
# the network. Everything else coming in is dropped, except replies, loopback, ping and IPv6's
# housekeeping. After a change: rc-service phai-fw reload
#
# [on SERVICE] [lan] proto port  what it is (on: open only while SERVICE is turned on, linked in a
# runlevel; lan: open only to the office's own networks, never the internet)
on phai-ssh tcp 22  SSH (phai-ssh), only while it is turned on: rc-update add phai-ssh default
tcp 80   admin pages (phaid), the web role (phai-web) when it is on
tcp 443  admin pages over HTTPS (phaid)
udp 5353 mDNS (phaid)
tcp 7419 phai-link: Desktops join and meet the office (phaid)
udp 123  NTP for the office (phai-ntp)
lan tcp 445  shared folders for Windows and Linux (phai-smb), from the office's own networks only
lan udp 3702 WS-Discovery: Windows' Network finds the shared folders (phai-smb)
lan tcp 5357 WS-Discovery's description of this machine, read by Windows (phai-smb)
udp 67   DHCP: machines ask for an address (phai-dhcp serve); they ask from 0.0.0.0, so no source can be required
lan udp 53   names for the office (phai-dns), from the office's own networks only
lan tcp 53   names for the office over TCP (phai-dns), from the office's own networks only
lan tcp 3306 the database (phai-sql) when Phai SQL lets the office in, from the office's own networks only
tcp 25   mail coming in (phai-mail-server): from other mail servers, when the router sends port 25 here
lan tcp 143  reading mail by IMAP with STARTTLS (phai-mail-server), from the office's own networks only
lan tcp 993  reading mail by IMAP in TLS (phai-mail-server), from the office's own networks only
lan tcp 587  people sending mail, STARTTLS and a login (phai-mail-server), from the office's own networks only
lan tcp 465  people sending mail in TLS with a login (phai-mail-server), from the office's own networks only
lan tcp 631  the office's printers by IPP (phai-print), from the office's own networks only
on phai-desk-relay tcp 5601  Phai Desk's relay (phai-desk-relay): agents and technicians from anywhere, only while ศูนย์รีโมทไผ่ is turned on
";

/// The `forward` and `masquerade` lines: the interfaces named, each once.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Links {
    pub forward: Vec<String>,
    pub masquerade: Vec<String>,
}

/// A Linux interface name: 1 to 15 bytes, no `/`, space or NUL (dev_valid_name).
pub fn iface_ok(n: &str) -> bool {
    !n.is_empty() && n.len() <= 15 && n != "." && n != ".." && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.@".contains(&b))
}

/// The `forward IFACE` and `masquerade IFACE` lines of the file.
pub fn links(text: &str) -> Result<Links, String> {
    let mut out = Links::default();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        let mut w = line.split_whitespace();
        let list = match w.next() {
            Some("forward") => &mut out.forward,
            Some("masquerade") => &mut out.masquerade,
            _ => continue,
        };
        let iface = w.next().filter(|i| iface_ok(i)).ok_or_else(|| format!("line {}: {line}", n + 1))?;
        if !list.iter().any(|i| i == iface) {
            list.push(iface.to_string());
        }
    }
    Ok(out)
}

/// A service's name as `on` takes it: rc-update's (letters, digits, `-`, `_`, `.`), at most 64.
pub fn service_ok(n: &str) -> bool {
    !n.is_empty() && n.len() <= 64 && n != "." && n != ".." && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// The SSH line every CD wrote before `on` (`tcp 22   SSH`): read as `on phai-ssh`, so a machine
/// installed before it stops opening 22 with nothing listening. Any other words keep 22 open always.
fn old_ssh_line(p: &Port) -> bool {
    p.service.is_none() && !p.lan_only && p.proto == TCP && p.port == 22 && p.comment == "SSH"
}

/// The ports open now: those without `on`, and those whose service `is_on` says is turned on.
pub fn open_now(ports: &[Port], is_on: impl Fn(&str) -> bool) -> Vec<Port> {
    ports.iter().filter(|p| p.service.as_deref().is_none_or(&is_on)).cloned().collect()
}

/// Is `service` linked in any runlevel under `root` (/etc/runlevels)? The link itself is looked
/// at: it points at /etc/init.d or a Phai service file, which need not exist where it is read.
pub fn linked_under(root: &std::path::Path, service: &str) -> bool {
    if !service_ok(service) {
        return false;
    }
    std::fs::read_dir(root).map(|d| d.flatten().any(|level| std::fs::symlink_metadata(level.path().join(service)).is_ok())).unwrap_or(false)
}

/// Should `phai-fw refresh [SERVICE]` put the rules in place? Only when phai-fw itself is turned
/// on (a firewall its admin turned off stays off), and with SERVICE only when a port is `on` it.
pub fn refresh_wanted(ports: &[Port], service: Option<&str>, is_on: impl Fn(&str) -> bool) -> bool {
    is_on("phai-fw") && service.is_none_or(|s| ports.iter().any(|p| p.service.as_deref() == Some(s)))
}

/// Where the runlevels are.
pub const RUNLEVELS: &str = "/etc/runlevels";

pub fn parse(text: &str) -> Result<Vec<Port>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with("forward ") || line.starts_with("masquerade ") {
            continue;
        }
        let bad = || format!("line {}: {line}", n + 1);
        // `on SERVICE` first: open only while the service is turned on
        let (service, line) = match line.strip_prefix("on") {
            Some(rest) if rest.starts_with(char::is_whitespace) => {
                let rest = rest.trim_start();
                let (name, after) = rest.split_once(char::is_whitespace).ok_or_else(bad)?;
                // `on lan tcp 22` is a mistake, not a service called lan
                if !service_ok(name) || ["lan", "tcp", "udp", "on"].contains(&name) {
                    return Err(bad());
                }
                (Some(name.to_string()), after.trim_start())
            }
            _ => (None, line),
        };
        // then `lan`: the office's own networks only
        let (lan_only, line) = match line.strip_prefix("lan") {
            Some(rest) if rest.starts_with(char::is_whitespace) => (true, rest.trim_start()),
            _ => (false, line),
        };
        let mut w = line.splitn(3, char::is_whitespace);
        let proto = match w.next() {
            Some("tcp") => TCP,
            Some("udp") => UDP,
            _ => return Err(bad()),
        };
        let port: u16 = w.next().and_then(|p| p.parse().ok()).filter(|p| *p > 0).ok_or_else(bad)?;
        let comment = w.next().unwrap_or("").trim().to_string();
        let comment = if comment.is_empty() { format!("{} {port}", if proto == TCP { "tcp" } else { "udp" }) } else { comment };
        let mut p = Port { proto, port, comment, lan_only, service };
        if old_ssh_line(&p) {
            p.service = Some("phai-ssh".into());
        }
        out.push(p);
    }
    Ok(out)
}
