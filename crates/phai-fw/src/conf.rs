//! `/etc/phai/firewall.conf`: the ports Phai Server opens, one per line.
//!
//! ```text
//! # proto port  what it is
//! tcp 22   SSH
//! tcp 80   admin pages (phaid)
//! udp 5353 mDNS (phaid)
//! udp 123  NTP for the office (phai-ntp)
//! lan tcp 445  shared folders (open only to the office's own networks)
//! ```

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
tcp 25   mail coming in (phai-mail): from other mail servers, when the router sends port 25 here
lan tcp 143  reading mail by IMAP with STARTTLS (phai-mail), from the office's own networks only
lan tcp 993  reading mail by IMAP in TLS (phai-mail), from the office's own networks only
lan tcp 587  people sending mail, STARTTLS and a login (phai-mail), from the office's own networks only
lan tcp 465  people sending mail in TLS with a login (phai-mail), from the office's own networks only
";

pub fn parse(text: &str) -> Result<Vec<Port>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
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
