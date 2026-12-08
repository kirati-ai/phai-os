//! `/etc/phai/firewall.conf`: the ports Phai Server opens, one per line.
//!
//! ```text
//! # proto port  what it is
//! tcp 22   SSH
//! tcp 80   admin pages (phaid)
//! udp 5353 mDNS (phaid)
//! udp 123  NTP for the office (phai-ntp)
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
# proto port  what it is
tcp 22   SSH
tcp 80   admin pages (phaid)
tcp 443  admin pages over HTTPS (phaid)
udp 5353 mDNS (phaid)
tcp 7419 phai-link: Desktops join and meet the office (phaid)
udp 123  NTP for the office (phai-ntp)
tcp 445  shared folders for Windows and Linux (phai-smb)
";

pub fn parse(text: &str) -> Result<Vec<Port>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut w = line.splitn(3, char::is_whitespace);
        let bad = || format!("line {}: {line}", n + 1);
        let proto = match w.next() {
            Some("tcp") => TCP,
            Some("udp") => UDP,
            _ => return Err(bad()),
        };
        let port: u16 = w.next().and_then(|p| p.parse().ok()).filter(|p| *p > 0).ok_or_else(bad)?;
        let comment = w.next().unwrap_or("").trim().to_string();
        let comment = if comment.is_empty() { format!("{} {port}", if proto == TCP { "tcp" } else { "udp" }) } else { comment };
        out.push(Port { proto, port, comment });
    }
    Ok(out)
}
