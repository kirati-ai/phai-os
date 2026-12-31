//! The VPN role, ทางเข้าออฟฟิศ (docs/vpn.md วพ4; blueprint 7.1 decision 50, role 8): what phaid does
//! when จัดการเซิร์ฟเวอร์ turns it on (services.rs, `service-on name=vpn`) and off.
//!
//! On:
//! - the user `phai-vpn` (no login, no shell), which phai-vpn becomes after making its tunnel;
//! - `/etc/phai/vpn.conf` the first time (`root:phai-vpn 0640`): port 51820, a range of addresses
//!   that no network of this machine uses, the office's LAN reachable, sign-in by password, the
//!   groups `vpn` and `admins`, and this server's LAN address as the endpoint the devices' files carry
//!   (the keeper puts the office's outside name there for people away);
//! - the firewall's lines (phai-fw), applied at once: the UDP port from the internet, the sign-in
//!   page inside the tunnel, and for `reach = office-lan` forwarding from `phai-vpn0` with NAT and
//!   TCP's MSS clamped; for `server-only` the forwarding lines phaid wrote are taken away again.
//!
//! Off: phai-vpn stops (phai-init), the firewall's lines phaid wrote for it are taken away (the ports closed, no
//! forwarding, no NAT), and IPv4 forwarding, which phai-vpn turned on, is turned off.
//! The devices, keys and settings stay.

#![cfg_attr(not(unix), allow(dead_code))]

use phai_vpn::conf::{format_ipv4, Ipv4Net, VpnConfig};
#[cfg(any(unix, test))]
use phai_vpn::conf::Reach;

pub const USER: &str = "phai-vpn";
pub const CONF: &str = "/etc/phai/vpn.conf";
const IFACE: &str = "phai-vpn0";
/// What marks the firewall's lines phaid wrote for this role (only those are ever taken away).
const MARK: &str = "(phai-vpn)";

/// The ranges tried for the tunnel, in order (docs/vpn.md: the next free one when the office uses one).
const RANGES: [Ipv4Net; 4] = [
    Ipv4Net { addr: [10, 99, 0, 1], prefix: 24 },
    Ipv4Net { addr: [10, 99, 1, 1], prefix: 24 },
    Ipv4Net { addr: [172, 30, 99, 1], prefix: 24 },
    Ipv4Net { addr: [192, 168, 199, 1], prefix: 24 },
];

/// The first vpn.conf: the defaults, a range none of `lans` (this machine's networks) overlaps,
/// and `endpoint` when this server's address is known. None when every range is taken.
pub fn first_conf(lans: &[Ipv4Net], lan_addr: Option<[u8; 4]>) -> Option<String> {
    let subnet = RANGES.into_iter().find(|r| !lans.iter().any(|l| l.overlaps(*r)))?;
    let mut cfg = VpnConfig { subnet, ..VpnConfig::default() };
    if let Some(a) = lan_addr {
        cfg.endpoint = format!("{}:{}", format_ipv4(a), cfg.port);
    }
    let head = "# Phai VPN (docs/vpn.md), written by phaid when the role was first turned on.\n\
                # endpoint: the address devices dial; put the office's outside name here for people away.\n";
    Some(format!("{head}{}", cfg.to_text()))
}

/// The firewall's text with what the role needs: None when nothing changes. A line the keeper wrote
/// (no mark) is never touched; a port that has a line already gets none.
pub fn with_vpn(firewall: &str, port: u16, office_lan: bool) -> Option<String> {
    let words = |l: &str| -> Vec<String> { l.split('#').next().unwrap_or("").split_whitespace().map(str::to_string).collect() };
    let has_port = |proto: &str, p: u16| {
        firewall.lines().any(|l| {
            let w = words(l);
            // `on SERVICE` first (phai-fw's conf.rs), then `lan`
            let w: &[String] = if w.first().map(String::as_str) == Some("on") { w.get(2..).unwrap_or(&[]) } else { &w };
            let w: &[String] = if w.first().map(String::as_str) == Some("lan") { &w[1..] } else { w };
            w.first().map(String::as_str) == Some(proto) && w.get(1).and_then(|x| x.parse::<u16>().ok()) == Some(p)
        })
    };
    let has_link = |kind: &str| firewall.lines().any(|l| words(l).iter().map(String::as_str).take(2).eq([kind, IFACE]));
    // the forwarding lines phaid wrote, kept only for office-lan
    let ours = |l: &str| {
        let w = words(l);
        matches!(w.first().map(String::as_str), Some("forward" | "masquerade")) && w.get(1).map(String::as_str) == Some(IFACE) && l.contains(MARK)
    };
    let mut lines: Vec<String> = firewall.lines().filter(|l| office_lan || !ours(l)).map(str::to_string).collect();
    let mut add = |l: String| lines.push(l);
    if !has_port("udp", port) {
        add(format!("udp {port} the VPN's devices come in, from anywhere: the router sends this port here {MARK}"));
    }
    if !has_port("tcp", phai_vpn::GATE_PORT) {
        add(format!("lan tcp {} the VPN's sign-in page, inside the tunnel only {MARK}", phai_vpn::GATE_PORT));
    }
    if office_lan {
        if !has_link("forward") {
            add(format!("forward {IFACE} the VPN's devices reach the office's machines {MARK}"));
        }
        if !has_link("masquerade") {
            add(format!("masquerade {IFACE} and reach them as this server, no router to change {MARK}"));
        }
    }
    let mut text = lines.join("\n");
    text.push('\n');
    let before = if firewall.ends_with('\n') || firewall.is_empty() { firewall.to_string() } else { format!("{firewall}\n") };
    (text != before).then_some(text)
}

/// This machine's networks, from /proc/net/route (phai-vpn's own reader).
#[cfg(unix)]
fn lans() -> Vec<Ipv4Net> {
    let text = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    phai_vpn::rtnetlink::connected_routes(&text).into_iter().map(|(_, n)| n).collect()
}

/// This server's address toward its default gateway (a UDP socket connected, nothing sent).
#[cfg(unix)]
fn lan_addr() -> Option<[u8; 4]> {
    let text = std::fs::read_to_string("/proc/net/route").ok()?;
    let (_, gw) = phai_vpn::rtnetlink::default_gateway(&text)?;
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect((std::net::Ipv4Addr::from(gw), 9)).ok()?;
    match s.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(a) => Some(a.octets()),
        _ => None,
    }
}

/// Before the role starts: its user, vpn.conf the first time, the firewall. What is said back.
#[cfg(unix)]
pub fn ready() -> Result<String, String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let (_, gid) = phai_sys::account::system_user(USER, "/var/empty")?;
    let mut notes = Vec::new();
    if !std::path::Path::new(CONF).exists() {
        let text = first_conf(&lans(), lan_addr()).ok_or("every range the VPN may use (10.99.0.0/24, 10.99.1.0/24, 172.30.99.0/24, 192.168.199.0/24) is a network of this machine already: write subnet in /etc/phai/vpn.conf")?;
        let tmp = format!("{CONF}.new");
        let _ = std::fs::remove_file(&tmp);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o640).open(&tmp).map_err(|e| format!("{tmp}: {e}"))?;
        f.write_all(text.as_bytes()).and_then(|_| f.sync_all()).map_err(|e| format!("{tmp}: {e}"))?;
        std::os::unix::fs::chown(&tmp, Some(0), Some(gid)).map_err(|e| format!("{tmp}: {e}"))?;
        std::fs::rename(&tmp, CONF).map_err(|e| format!("{CONF}: {e}"))?;
        notes.push("vpn.conf written".to_string());
    }
    let cfg = VpnConfig::parse(&std::fs::read_to_string(CONF).map_err(|e| format!("{CONF}: {e}"))?).map_err(|e| format!("{CONF} line {}: {}", e.line, e.reason))?;
    // without it the gate signs one of its own, with an authority of its own that each device is given
    if let Err(e) = crate::https::vpn_cert(gid, cfg.subnet.addr) {
        notes.push(format!("the VPN's certificate: {e}"));
    }
    // a missing file is left to the keeper: made of the role's lines alone it would keep the rest closed
    phai_fw::file::File::default().change(|t| with_vpn(t, cfg.port, cfg.reach == Reach::OfficeLan))?;
    // applied every time: a firewall put in place at boot alone has none of it yet
    if let Err(e) = crate::firewall::apply() {
        notes.push(e);
    }
    Ok(notes.join("; "))
}

/// The firewall's text without what phaid wrote for this role: None when there is nothing of it. The keeper's own lines
/// stay, a comment that only names the mark too.
pub fn without_vpn(firewall: &str) -> Option<String> {
    let ours = |l: &&str| !l.trim_start().starts_with('#') && l.contains(MARK);
    firewall.lines().any(|l| ours(&l)).then(|| firewall.lines().filter(|l| !ours(l)).map(|l| format!("{l}\n")).collect())
}

/// While the role is on: its certificate made again before it ends, or when the machine is renamed or its addresses change (web.rs, once an
/// hour); the gate takes the new one at its next start, and starts again by itself in the last days of the one it holds.
#[cfg(unix)]
pub fn certificate() -> Result<(), String> {
    let (_, gid) = phai_sys::account::system_user(USER, "/var/empty")?;
    let cfg = VpnConfig::parse(&std::fs::read_to_string(CONF).map_err(|e| format!("{CONF}: {e}"))?).map_err(|e| format!("{CONF} line {}: {}", e.line, e.reason))?;
    crate::https::vpn_cert(gid, cfg.subnet.addr).map(|_| ()).map_err(|e| e.to_string())
}

/// After the role is off: its lines out of the firewall, and the rules put in again.
#[cfg(unix)]
pub fn close() -> Result<(), String> {
    if phai_fw::file::File::default().change(without_vpn)? {
        crate::firewall::refresh(None)?;
    }
    Ok(())
}

/// After the role is off: IPv4 forwarding, which phai-vpn turned on for office-lan, off again.
#[cfg(unix)]
pub fn stopped() {
    let _ = std::fs::write("/proc/sys/net/ipv4/ip_forward", "0\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_vpn_conf() {
        let office = Ipv4Net { addr: [192, 168, 50, 0], prefix: 24 };
        let text = first_conf(&[office], Some([192, 168, 50, 1])).unwrap();
        let cfg = VpnConfig::parse(&text).unwrap();
        assert_eq!(cfg.subnet, RANGES[0]);
        assert_eq!(cfg.endpoint, "192.168.50.1:51820");
        assert_eq!(cfg.reach, Reach::OfficeLan);
        assert!(cfg.devices.is_empty());
        // an office already on 10.0.0.0/8: the next free range
        let big = Ipv4Net { addr: [10, 0, 0, 0], prefix: 8 };
        assert_eq!(VpnConfig::parse(&first_conf(&[big], None).unwrap()).unwrap().subnet, RANGES[2]);
        assert!(!first_conf(&[big], None).unwrap().contains("endpoint ="), "no address known: no endpoint");
        let all = [big, Ipv4Net { addr: [172, 16, 0, 0], prefix: 12 }, Ipv4Net { addr: [192, 168, 0, 0], prefix: 16 }];
        assert_eq!(first_conf(&all, None), None, "every range taken: said, not guessed");
    }

    #[test]
    fn the_firewalls_lines() {
        let cd = include_str!("../../../server/iso/overlay/etc/phai/firewall.conf");
        let on = with_vpn(cd, 51820, true).unwrap();
        let ports = phai_fw::conf::parse(&on).unwrap();
        let p = |proto: u8, n: u16| ports.iter().find(|r| r.proto == proto && r.port == n).map(|r| r.lan_only);
        assert_eq!(p(phai_fw::UDP, 51820), Some(false), "the devices come in from the internet");
        assert_eq!(p(phai_fw::TCP, 8443), Some(true), "the sign-in page only from private ranges (the tunnel's)");
        let links = phai_fw::conf::links(&on).unwrap();
        assert_eq!(links.forward, ["phai-vpn0"]);
        assert_eq!(links.masquerade, ["phai-vpn0"]);
        assert!(on.starts_with(cd), "the keeper's lines stay as they are, in order");
        assert_eq!(with_vpn(&on, 51820, true), None, "twice is once");
        // the role off: the file as it was, byte for byte; the keeper's own lines stay
        assert_eq!(without_vpn(&on).unwrap(), cd);
        assert_eq!(without_vpn(cd), None);
        let mine = "# written by hand (phai-vpn)\nlan udp 51820 my own\n";
        assert_eq!(without_vpn(&with_vpn(mine, 51820, true).unwrap()).unwrap(), mine);

        // server-only: phaid's forwarding lines go, the ports stay
        let only = with_vpn(&on, 51820, false).unwrap();
        assert_eq!(phai_fw::conf::links(&only).unwrap(), phai_fw::conf::Links::default());
        assert_eq!(phai_fw::conf::parse(&only).unwrap().len(), ports.len());
        assert_eq!(with_vpn(&only, 51820, false), None);

        // the keeper's own lines are never taken away, and a port of theirs gets no second line
        let theirs = "lan udp 51820 my own\nforward phai-vpn0 mine\n";
        let t = with_vpn(theirs, 51820, false).unwrap();
        assert!(t.starts_with(theirs), "{t}");
        assert_eq!(t.matches("51820").count(), 1);
        // another port: its own line
        assert!(with_vpn(cd, 443, true).unwrap().lines().any(|l| l.starts_with("udp 443 ")));
    }
}
