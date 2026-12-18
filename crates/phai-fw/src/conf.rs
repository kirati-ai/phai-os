//! `/etc/phai/firewall.conf`: the ports Phai Server opens, one per line.
//!
//! ```text
//! # proto port  what it is
//! tcp 22   SSH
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
# [lan] proto port  what it is (lan: open only to the office's own networks, never the internet)
tcp 22   SSH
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

pub fn parse(text: &str) -> Result<Vec<Port>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with("forward ") || line.starts_with("masquerade ") {
            continue;
        }
        let bad = || format!("line {}: {line}", n + 1);
        // `lan` first: the office's own networks only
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
        out.push(Port { proto, port, comment, lan_only });
    }
    Ok(out)
}
