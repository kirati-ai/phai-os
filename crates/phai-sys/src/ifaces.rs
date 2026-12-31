//! A machine's network cards and how each is set in `/etc/network/interfaces` (ifupdown-ng's
//! format, the one `ifup -a` reads at boot): read, changed for one card, and checked.
//!
//! Shared by phaid (which writes the file and brings the card up: `net-set`), Phai Network (the
//! window that asks for it) and จัดการเซิร์ฟเวอร์'s เครือข่าย page (which shows it). The text work is
//! plain functions, tested anywhere; [`cards`] reads /sys/class/net on Linux.
//!
//! What it bears:
//! - A file written by hand: comments, `source` lines, `inet6` stanzas, other cards and options
//!   that are not about addresses (`mtu`) stay as they were; only the card's `inet` stanza is
//!   written again, and a second `inet` stanza of the same card goes (the card is then exactly as
//!   asked).
//! - A card with no stanza and no `auto` line (a second card the installer did not write): both
//!   are added, so `ifup -a` brings it up at the next boot.
//! - `auto eth0 eth1` on one line, `address A/P` or `address A` with `netmask M`.
//! - Addresses that cannot be a machine's (0.0.0.0, 127.x, 169.254.x, multicast, the network's own
//!   or its broadcast), a gateway outside the card's network, two cards in one network: refused,
//!   in Thai.
//! - Many cards (bridges, VLANs): [`cards`] reads at most 256.

use std::net::Ipv4Addr;

/// The most name servers a card is given: resolv.conf(5) reads three.
pub const MAX_DNS: usize = 3;

/// How a card gets its IPv4 address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// From the network's DHCP server (Phai's own client, phai-dhcp).
    Dhcp,
    /// Fixed: the address, its prefix length, the gateway when this card is the way out, and the name servers
    /// (`dns-nameservers`, at most [`MAX_DNS`]; phai-dhcp puts them in /etc/resolv.conf with the leases' own).
    Fixed { address: Ipv4Addr, prefix: u8, gateway: Option<Ipv4Addr>, dns: Vec<Ipv4Addr> },
}

/// A card's `inet` stanza as the file has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stanza {
    pub card: String,
    /// None: a method Phai does not set (`manual`, `loopback`, `ppp`...), shown as it is.
    pub way: Option<Way>,
    /// Its method word (`dhcp`, `static`...).
    pub method: String,
    /// An `auto` line names it: `ifup -a` brings it up at boot.
    pub auto: bool,
}

/// The words that begin a new part of the file (everything else indented belongs to a stanza).
const TOP: [&str; 9] = ["auto", "allow-auto", "allow-hotplug", "iface", "mapping", "source", "source-directory", "template", "rename"];
/// A stanza's options about its address: dropped when the card is written again.
const ADDRESS_OPTIONS: [&str; 10] = ["address", "netmask", "gateway", "broadcast", "pointopoint", "hostname", "dhcp-program", "use", "network", "dns-nameservers"];

/// A card's name as Linux allows it (IFNAMSIZ 16 with its NUL), and nothing a shell or the file
/// could read as two words.
pub fn card_name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= 15 && name != "." && name != ".." && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.@".contains(&b))
}

/// `A.B.C.D/P` (or `A.B.C.D` with `netmask` given apart).
pub fn parse_cidr(s: &str) -> Option<(Ipv4Addr, u8)> {
    let (a, p) = s.trim().split_once('/')?;
    let p: u8 = p.trim().parse().ok()?;
    (p <= 32).then_some(())?;
    Some((a.trim().parse().ok()?, p))
}

/// A netmask's prefix length (255.255.255.0 is 24); None when its ones are not all first.
pub fn mask_prefix(m: Ipv4Addr) -> Option<u8> {
    let n = u32::from(m);
    let p = n.leading_ones();
    (n.checked_shl(p).unwrap_or(0) == 0).then_some(p as u8)
}

/// `255.255.255.0` for 24.
pub fn prefix_mask(prefix: u8) -> Ipv4Addr {
    Ipv4Addr::from(mask(prefix))
}

fn mask(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - u32::from(prefix.min(32)))
    }
}

/// The network an address is in: its first address.
pub fn network_of(a: Ipv4Addr, prefix: u8) -> Ipv4Addr {
    Ipv4Addr::from(u32::from(a) & mask(prefix))
}

/// Whether two networks share any address.
pub fn overlap(a: Ipv4Addr, ap: u8, b: Ipv4Addr, bp: u8) -> bool {
    let p = ap.min(bp);
    network_of(a, p) == network_of(b, p)
}

/// The cards' `inet` stanzas, in the file's order (loopback left out).
pub fn read(text: &str) -> Vec<Stanza> {
    let mut auto: Vec<String> = Vec::new();
    let mut out: Vec<Stanza> = Vec::new();
    // the stanza being read: its index in `out`, and an address seen apart from its netmask
    let mut cur: Option<usize> = None;
    let mut plain: Option<Ipv4Addr> = None;
    let mut netmask: Option<u8> = None;
    let finish = |out: &mut Vec<Stanza>, cur: Option<usize>, plain: Option<Ipv4Addr>, netmask: Option<u8>| {
        if let (Some(i), Some(a)) = (cur, plain) {
            if let Some(Way::Fixed { address, prefix, .. }) = out[i].way.as_mut() {
                *address = a;
                *prefix = netmask.unwrap_or(*prefix);
            }
        }
    };
    for line in text.lines() {
        let body = line.split('#').next().unwrap_or("");
        let w: Vec<&str> = body.split_whitespace().collect();
        let Some(first) = w.first() else { continue };
        if TOP.contains(first) {
            finish(&mut out, cur, plain, netmask);
            cur = None;
            plain = None;
            netmask = None;
            if *first == "auto" || *first == "allow-auto" {
                auto.extend(w[1..].iter().map(|s| s.to_string()));
            }
            if *first == "iface" && w.len() >= 4 && w[2] == "inet" && w[3] != "loopback" && w[1] != "lo" {
                let way = match w[3] {
                    "dhcp" => Some(Way::Dhcp),
                    "static" => Some(Way::Fixed { address: Ipv4Addr::UNSPECIFIED, prefix: 24, gateway: None, dns: Vec::new() }),
                    _ => None,
                };
                out.push(Stanza { card: w[1].to_string(), way, method: w[3].to_string(), auto: false });
                cur = Some(out.len() - 1);
            }
            continue;
        }
        let (Some(i), Some(v)) = (cur, w.get(1)) else { continue };
        if let Some(Way::Fixed { address, prefix, gateway, dns }) = out[i].way.as_mut() {
            match *first {
                "address" => match parse_cidr(v) {
                    Some((a, p)) => {
                        *address = a;
                        *prefix = p;
                    }
                    None => plain = v.parse().ok(),
                },
                "netmask" => netmask = v.parse().ok().and_then(mask_prefix).or_else(|| v.parse().ok().filter(|p: &u8| *p <= 32)),
                "gateway" => *gateway = v.parse().ok(),
                "dns-nameservers" => *dns = w[1..].iter().filter_map(|d| d.parse().ok()).take(MAX_DNS).collect(),
                _ => {}
            }
        }
    }
    finish(&mut out, cur, plain, netmask);
    for s in &mut out {
        s.auto = auto.iter().any(|a| *a == s.card);
    }
    out
}

/// The stanza's lines for `way` (after its `iface` line).
fn way_lines(way: &Way) -> String {
    match way {
        // Phai's own DHCP client (the ifupdown-ng executor /usr/libexec/ifupdown-ng/phai-dhcp)
        Way::Dhcp => "\tdhcp-program phai\n\tuse phai-dhcp\n".into(),
        Way::Fixed { address, prefix, gateway, dns } => {
            let mut s = format!("\taddress {address}/{prefix}\n");
            if let Some(g) = gateway {
                s += &format!("\tgateway {g}\n");
            }
            if !dns.is_empty() {
                s += &format!("\tdns-nameservers {}\n", dns.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(" "));
            }
            s
        }
    }
}

/// The file with `card` set to `way`: its first `inet` stanza written again (options not about
/// addresses kept), any later `inet` stanza of the same card removed, a stanza added at the end
/// when it had none, and an `auto` line for it when none named it. Everything else as it was.
///
/// A Wi-Fi card (`wireless`) gets no `auto` line: `ifup -a` at boot would put its address and its way out on a
/// radio that has joined nothing yet, before a cable's. phai-wifi's watcher sets it when it is there.
pub fn set(text: &str, card: &str, way: &Way, wireless: bool) -> String {
    let method = match way {
        Way::Dhcp => "dhcp",
        Way::Fixed { .. } => "static",
    };
    let named_auto = wireless || read(text).iter().any(|s| s.card == card && s.auto) || auto_names(text).iter().any(|a| a == card);
    let mut out = String::new();
    let mut done = false;
    // inside a stanza of this card: Some(true) the one written again (its other options kept),
    // Some(false) a later one (all of it dropped)
    let mut inside: Option<bool> = None;
    for line in text.lines() {
        let body = line.split('#').next().unwrap_or("");
        let w: Vec<&str> = body.split_whitespace().collect();
        let first = w.first().copied();
        if first.is_some_and(|f| TOP.contains(&f)) {
            inside = None;
            if first == Some("iface") && w.len() >= 4 && w[1] == card && w[2] == "inet" {
                if done {
                    inside = Some(false);
                    continue;
                }
                done = true;
                inside = Some(true);
                if !named_auto {
                    out += &format!("auto {card}\n");
                }
                out += &format!("iface {card} inet {method}\n");
                out += &way_lines(way);
                continue;
            }
        } else if let Some(keep) = inside {
            // an option of the card's stanza (indented, or not: ifupdown reads both)
            // (`hostname`, the name a DHCP client gives, stays while the card stays on DHCP)
            let kept_for_dhcp = *way == Way::Dhcp && first == Some("hostname");
            if !keep || (first.is_some_and(|f| ADDRESS_OPTIONS.contains(&f)) && !kept_for_dhcp) {
                continue;
            }
        }
        out += line;
        out.push('\n');
    }
    if !done {
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
        if !named_auto {
            out += &format!("auto {card}\n");
        }
        out += &format!("iface {card} inet {method}\n");
        out += &way_lines(way);
    }
    out
}

/// Every name an `auto` (or `allow-auto`) line gives.
fn auto_names(text: &str) -> Vec<String> {
    text.lines()
        .flat_map(|l| {
            let w: Vec<&str> = l.split('#').next().unwrap_or("").split_whitespace().collect();
            if matches!(w.first(), Some(&"auto") | Some(&"allow-auto")) {
                w[1..].iter().map(|s| s.to_string()).collect()
            } else {
                Vec::new()
            }
        })
        .collect()
}

/// The name servers of a resolv.conf that a box can hold (IPv4), the first three.
pub fn name_servers(resolv: &str) -> Vec<Ipv4Addr> {
    resolv.lines().filter_map(|l| l.trim().strip_prefix("nameserver")?.trim().parse().ok()).take(3).collect()
}

/// A subnet as people write it: 255.255.255.0, /24 or 24.
pub fn mask_of(s: &str) -> Option<u8> {
    let s = s.trim();
    if let Ok(m) = s.parse::<Ipv4Addr>() {
        return mask_prefix(m);
    }
    s.strip_prefix('/').unwrap_or(s).parse().ok().filter(|p| *p <= 32)
}

/// A prefix as the subnet people know.
pub fn mask_words(prefix: u8) -> String {
    Ipv4Addr::from(u32::MAX.checked_shl(32 - u32::from(prefix.min(32))).unwrap_or(0)).to_string()
}

/// The box that is wrong in what a person typed ([`typed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrong {
    Address,
    Mask,
    Gateway,
    Dns,
}

/// A fixed setting as a person typed it, a box each. An address with its /P in one box is taken as well; no subnet is /24;
/// name servers have spaces or commas between them.
pub fn typed(address: &str, mask: &str, gateway: &str, dns: &str) -> Result<Way, Wrong> {
    let a = address.trim();
    let (address, own) = match parse_cidr(a) {
        Some((x, p)) if a.contains('/') => (x, Some(p)),
        _ => (a.parse::<Ipv4Addr>().map_err(|_| Wrong::Address)?, None),
    };
    let prefix = match (mask.trim(), own) {
        (_, Some(p)) => p,
        ("", None) => 24,
        (m, None) => mask_of(m).ok_or(Wrong::Mask)?,
    };
    let g = gateway.trim();
    let gateway = if g.is_empty() { None } else { Some(g.parse::<Ipv4Addr>().map_err(|_| Wrong::Gateway)?) };
    let mut names: Vec<Ipv4Addr> = Vec::new();
    for d in dns.split([' ', ',', ';']).filter(|d| !d.is_empty()) {
        let d = d.parse().map_err(|_| Wrong::Dns)?;
        if !names.contains(&d) {
            names.push(d);
        }
    }
    Ok(Way::Fixed { address, prefix, gateway, dns: names })
}

/// Whether `a` can be a machine's own address in its network (`prefix`). Err: why not, in Thai.
pub fn address_ok(a: Ipv4Addr, prefix: u8) -> Result<(), String> {
    if !(8..=30).contains(&prefix) {
        return Err(format!("ขนาดเครือข่าย /{prefix} ใช้ไม่ได้: ใช้ /8 ถึง /30 (ออฟฟิศส่วนใหญ่ใช้ /24)"));
    }
    let o = a.octets();
    if a.is_unspecified() || o[0] == 0 || a.is_loopback() || a.is_multicast() || a.is_link_local() || a.is_broadcast() || o[0] >= 240 {
        return Err(format!("{a} ใช้เป็นที่อยู่ของเครื่องไม่ได้"));
    }
    let net = network_of(a, prefix);
    let last = Ipv4Addr::from(u32::from(net) | !mask(prefix));
    if a == net {
        return Err(format!("{a} เป็นที่อยู่ของเครือข่าย /{prefix} เอง ใช้ที่อยู่อื่น เช่น {}", Ipv4Addr::from(u32::from(net) + 1)));
    }
    if a == last {
        return Err(format!("{a} เป็นที่อยู่ประกาศถึงทุกเครื่องของเครือข่าย /{prefix} ใช้ที่อยู่อื่น"));
    }
    Ok(())
}

/// A fixed setting checked against the card's network and the machine's other cards (`others`:
/// name, address, prefix, as they are now). Err: why not, in Thai.
pub fn check(card: &str, way: &Way, others: &[(String, Ipv4Addr, u8)]) -> Result<(), String> {
    if !card_name_ok(card) {
        return Err(format!("ชื่อการ์ด {card:?} ไม่ถูก"));
    }
    let Way::Fixed { address, prefix, gateway, dns } = way else { return Ok(()) };
    address_ok(*address, *prefix)?;
    if dns.len() > MAX_DNS {
        return Err(format!("DNS ใส่ได้ไม่เกิน {MAX_DNS} ตัว"));
    }
    // (this machine's own name server is one too: 127.0.0.1, or its own address)
    if let Some(d) = dns.iter().find(|d| d.is_unspecified() || d.is_multicast() || d.is_broadcast() || d.octets()[0] == 0) {
        return Err(format!("{d} ใช้เป็น DNS ไม่ได้"));
    }
    if let Some(g) = gateway {
        if g == address {
            return Err("ทางออก (gateway) ต้องเป็นอีกเครื่อง เช่น เราเตอร์ ไม่ใช่เครื่องนี้".into());
        }
        if network_of(*g, *prefix) != network_of(*address, *prefix) || address_ok(*g, *prefix).is_err() {
            return Err(format!("ทางออก {g} ไม่ได้อยู่ในเครือข่าย {}/{prefix} ของการ์ดนี้", network_of(*address, *prefix)));
        }
    }
    for (name, a, p) in others {
        if name != card && overlap(*address, *prefix, *a, *p) {
            return Err(format!("{address}/{prefix} อยู่เครือข่ายเดียวกับการ์ด {name} ({a}/{p}) การ์ดสองใบต้องอยู่คนละเครือข่าย"));
        }
    }
    Ok(())
}

/// Where `phai-dhcp start` notes that it put a card's fixed address on: which card (the kernel's number) and what.
pub fn fixed_note(card: &str) -> String {
    format!("/run/phai-dhcp.{card}.fixed")
}

pub fn note_of(index: u32, address: Ipv4Addr, prefix: u8) -> String {
    format!("{index} {address}/{prefix}\n")
}

/// Whether a card's fixed setting is on it: the note is of this card and this address, and its way out is in
/// /proc/net/route (`routes`), which a radio turned off and on again loses.
pub fn in_place(way: &Way, card: &str, index: u32, note: &str, routes: &str) -> bool {
    let Way::Fixed { address, prefix, gateway, .. } = way else { return false };
    let out = |l: &str| {
        let mut w = l.split_whitespace();
        w.next() == Some(card) && w.next() == Some("00000000")
    };
    note == note_of(index, *address, *prefix) && (gateway.is_none() || routes.lines().any(out))
}

/// One network card of the machine, as Linux shows it in /sys/class/net.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Card {
    pub name: String,
    /// Its hardware address (`52:54:00:50:00:01`), "" when it has none.
    pub mac: String,
    /// Brought up (IFF_UP).
    pub up: bool,
    /// A cable or a link: Some(true) when up and connected, Some(false) when up and not, None
    /// while it is down (Linux cannot tell then).
    pub link: Option<bool>,
    /// A Wi-Fi card.
    pub wireless: bool,
    /// A real card (it has a device), not a bridge, VLAN or tunnel.
    pub device: bool,
}

/// The cards in /sys/class/net (loopback left out), by name, at most 256.
#[cfg(unix)]
pub fn cards() -> Vec<Card> {
    let Ok(dir) = std::fs::read_dir("/sys/class/net") else { return Vec::new() };
    let mut v: Vec<Card> = Vec::new();
    for e in dir.flatten().take(1024) {
        let name = e.file_name().to_string_lossy().into_owned();
        if name == "lo" || !card_name_ok(&name) {
            continue;
        }
        let p = e.path();
        let read = |f: &str| std::fs::read_to_string(p.join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
        let flags = u32::from_str_radix(read("flags").trim_start_matches("0x"), 16).unwrap_or(0);
        let up = flags & 1 != 0;
        let link = if up { Some(read("carrier") == "1") } else { None };
        let mac = read("address");
        v.push(Card { name, mac: if mac == "00:00:00:00:00:00" { String::new() } else { mac }, up, link, wireless: p.join("wireless").exists() || p.join("phy80211").exists(), device: p.join("device").exists() });
        if v.len() >= 256 {
            break;
        }
    }
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

#[cfg(not(unix))]
pub fn cards() -> Vec<Card> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const INSTALLED: &str = "auto lo\niface lo inet loopback\n\nauto eth0\niface eth0 inet dhcp\n\tdhcp-program phai\n\tuse phai-dhcp\n\thostname office-srv\n";

    #[test]
    fn the_file_is_read() {
        let s = read(INSTALLED);
        assert_eq!(s, vec![Stanza { card: "eth0".into(), way: Some(Way::Dhcp), method: "dhcp".into(), auto: true }]);
        let t = "auto eth0 eth1\niface eth0 inet static\n  address 192.168.1.10\n  netmask 255.255.255.0\n  gateway 192.168.1.1\niface eth1 inet static\n\taddress 10.1.0.1/16 # the office\niface wlan0 inet manual\niface eth0 inet6 auto\n";
        let s = read(t);
        assert_eq!(s[0].way, Some(Way::Fixed { address: Ipv4Addr::new(192, 168, 1, 10), prefix: 24, gateway: Some(Ipv4Addr::new(192, 168, 1, 1)), dns: Vec::new() }));
        assert_eq!(s[1].way, Some(Way::Fixed { address: Ipv4Addr::new(10, 1, 0, 1), prefix: 16, gateway: None, dns: Vec::new() }));
        assert!(s[0].auto && s[1].auto && !s[2].auto);
        assert_eq!((s[2].way.clone(), s[2].method.as_str()), (None, "manual"));
        assert_eq!(s.len(), 3, "inet6 is not an inet stanza");
    }

    #[test]
    fn a_second_card_is_added_with_its_auto_line() {
        let way = Way::Fixed { address: Ipv4Addr::new(192, 168, 50, 1), prefix: 24, gateway: None, dns: Vec::new() };
        let t = set(INSTALLED, "eth1", &way, false);
        assert_eq!(t, format!("{INSTALLED}\nauto eth1\niface eth1 inet static\n\taddress 192.168.50.1/24\n"));
        assert_eq!(read(&t)[1], Stanza { card: "eth1".into(), way: Some(way.clone()), method: "static".into(), auto: true });
        // set again: the same text (nothing grows)
        assert_eq!(set(&t, "eth1", &way, false), t);
        // and back to DHCP: its stanza written again, eth0 untouched
        let d = set(&t, "eth1", &Way::Dhcp, false);
        // the installed card set to DHCP again: as it was, its hostname kept
        assert_eq!(set(INSTALLED, "eth0", &Way::Dhcp, false), INSTALLED.replace("	dhcp-program phai
	use phai-dhcp
	hostname office-srv
", "	dhcp-program phai
	use phai-dhcp
	hostname office-srv
"));
        assert_eq!(read(&d)[1].way, Some(Way::Dhcp));
        assert!(d.starts_with(INSTALLED) && d.matches("auto eth1").count() == 1);
    }

    #[test]
    fn only_the_card_s_address_lines_change() {
        let t = "# by hand\nsource /etc/network/interfaces.d/*\nauto eth0 eth1\niface eth0 inet dhcp\n\thostname x\n\tmtu 9000\niface eth0 inet6 auto\niface eth1 inet static\n\taddress 10.0.0.1/24\niface eth0 inet static\n\taddress 1.2.3.4/24\n";
        let g = Way::Fixed { address: Ipv4Addr::new(192, 168, 1, 10), prefix: 24, gateway: Some(Ipv4Addr::new(192, 168, 1, 1)), dns: Vec::new() };
        let n = set(t, "eth0", &g, false);
        assert_eq!(n, "# by hand\nsource /etc/network/interfaces.d/*\nauto eth0 eth1\niface eth0 inet static\n\taddress 192.168.1.10/24\n\tgateway 192.168.1.1\n\tmtu 9000\niface eth0 inet6 auto\niface eth1 inet static\n\taddress 10.0.0.1/24\n");
        assert_eq!(read(&n).iter().filter(|s| s.card == "eth0").count(), 1, "the second inet stanza of eth0 is gone");
    }

    #[test]
    fn addresses_are_checked() {
        let f = |a: [u8; 4], p: u8, g: Option<[u8; 4]>| Way::Fixed { address: Ipv4Addr::from(a), prefix: p, gateway: g.map(Ipv4Addr::from), dns: Vec::new() };
        let others = vec![("eth0".to_string(), Ipv4Addr::new(10, 0, 2, 15), 24)];
        assert!(check("eth1", &f([192, 168, 50, 1], 24, None), &others).is_ok());
        assert!(check("eth1", &f([192, 168, 50, 1], 24, Some([192, 168, 50, 254])), &others).is_ok());
        assert!(check("eth1", &Way::Dhcp, &others).is_ok());
        for (w, has) in [
            (f([10, 0, 2, 20], 24, None), "เครือข่ายเดียวกับการ์ด eth0"),
            (f([10, 0, 9, 1], 16, None), "เครือข่ายเดียวกับการ์ด eth0"),
            (f([192, 168, 50, 0], 24, None), "ที่อยู่ของเครือข่าย"),
            (f([192, 168, 50, 255], 24, None), "ประกาศ"),
            (f([127, 0, 0, 1], 8, None), "ไม่ได้"),
            (f([169, 254, 1, 1], 16, None), "ไม่ได้"),
            (f([224, 0, 0, 1], 24, None), "ไม่ได้"),
            (f([0, 1, 2, 3], 24, None), "ไม่ได้"),
            (f([192, 168, 50, 1], 31, None), "/8 ถึง /30"),
            (f([192, 168, 50, 1], 24, Some([192, 168, 51, 1])), "ไม่ได้อยู่ในเครือข่าย"),
            (f([192, 168, 50, 1], 24, Some([192, 168, 50, 1])), "ไม่ใช่เครื่องนี้"),
        ] {
            let e = check("eth1", &w, &others).unwrap_err();
            assert!(e.contains(has), "{w:?}: {e}");
        }
        // the card's own present address is not "another card"
        assert!(check("eth0", &f([10, 0, 2, 16], 24, None), &others).is_ok());
        assert!(check("eth1; rm", &Way::Dhcp, &[]).is_err());
        assert!(check("a-very-long-card-name", &Way::Dhcp, &[]).is_err());
    }

    /// A fixed card's name servers: written, read again, gone with the setting; a Wi-Fi card gets no `auto` line.
    #[test]
    fn name_servers_and_a_wi_fi_card() {
        let dns = vec![Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::new(9, 9, 9, 9)];
        let way = Way::Fixed { address: Ipv4Addr::new(192, 168, 1, 10), prefix: 24, gateway: Some(Ipv4Addr::new(192, 168, 1, 1)), dns: dns.clone() };
        let t = set(INSTALLED, "eth0", &way, false);
        assert!(t.ends_with("iface eth0 inet static\n\taddress 192.168.1.10/24\n\tgateway 192.168.1.1\n\tdns-nameservers 192.168.1.1 9.9.9.9\n"), "{t}");
        assert_eq!(read(&t)[0].way.as_ref(), Some(&way));
        assert_eq!(set(&t, "eth0", &way, false), t, "again: nothing grows");
        assert!(!set(&t, "eth0", &Way::Dhcp, false).contains("dns-"));
        let w = set(INSTALLED, "wlan0", &way, true);
        assert!(w.starts_with(INSTALLED) && !w.contains("auto wlan0"), "{w}");
        assert_eq!(read(&w)[1], Stanza { card: "wlan0".into(), way: Some(way), method: "static".into(), auto: false });
        // by hand: words that are no address passed over, three at most
        let many = read("iface eth0 inet static\n address 10.0.0.2/24\n dns-nameservers 1.1.1.1 x 2.2.2.2 3.3.3.3 4.4.4.4\n");
        assert!(matches!(&many[0].way, Some(Way::Fixed { dns, .. }) if dns.len() == 3 && dns[1] == Ipv4Addr::new(2, 2, 2, 2)));
        for bad in [[0, 0, 0, 0], [224, 0, 0, 1], [255, 255, 255, 255]] {
            let w = Way::Fixed { address: Ipv4Addr::new(192, 168, 1, 10), prefix: 24, gateway: None, dns: vec![Ipv4Addr::from(bad)] };
            assert!(check("eth0", &w, &[]).unwrap_err().contains("DNS"));
        }
        let w = Way::Fixed { address: Ipv4Addr::new(192, 168, 1, 10), prefix: 24, gateway: None, dns: vec![Ipv4Addr::new(1, 1, 1, 1); 4] };
        assert!(check("eth0", &w, &[]).is_err());
        assert_eq!((prefix_mask(24), prefix_mask(20), prefix_mask(0)), (Ipv4Addr::new(255, 255, 255, 0), Ipv4Addr::new(255, 255, 240, 0), Ipv4Addr::new(0, 0, 0, 0)));
    }

    #[test]
    fn masks_and_networks() {
        assert_eq!(mask_prefix(Ipv4Addr::new(255, 255, 255, 0)), Some(24));
        assert_eq!(mask_prefix(Ipv4Addr::new(255, 255, 0, 255)), None);
        assert_eq!(mask_prefix(Ipv4Addr::new(255, 255, 255, 255)), Some(32));
        assert_eq!(mask_prefix(Ipv4Addr::new(0, 0, 0, 0)), Some(0));
        assert_eq!(parse_cidr("192.168.1.10/24"), Some((Ipv4Addr::new(192, 168, 1, 10), 24)));
        assert_eq!(parse_cidr("192.168.1.10/33"), None);
        assert_eq!(parse_cidr("192.168.1.10"), None);
        assert!(overlap(Ipv4Addr::new(10, 0, 0, 1), 8, Ipv4Addr::new(10, 9, 9, 9), 24));
        assert!(!overlap(Ipv4Addr::new(192, 168, 1, 1), 24, Ipv4Addr::new(192, 168, 2, 1), 24));
    }

    #[test]
    fn a_subnet_and_name_servers_as_people_write_them() {
        for (m, p) in [("255.255.255.0", 24), ("/24", 24), ("24", 24), ("255.255.0.0", 16), ("255.255.255.252", 30), ("255.255.255.255", 32), ("0.0.0.0", 0)] {
            assert_eq!(mask_of(m), Some(p), "{m}");
            assert_eq!(mask_of(&mask_words(p)), Some(p));
        }
        for m in ["255.0.255.0", "0.0.0.255", "33", "/", "x", "255.255.255"] {
            assert_eq!(mask_of(m), None, "{m}");
        }
        assert_eq!(name_servers("# x\nnameserver 10.0.2.3\nnameserver fe80::1\n nameserver 1.1.1.1\n"), [Ipv4Addr::new(10, 0, 2, 3), Ipv4Addr::new(1, 1, 1, 1)]);
        assert_eq!(typed("192.168.50.1/24", "255.0.0.0", "", "").ok(), typed("192.168.50.1", "", "", "").ok(), "/P in the address's box; no subnet is /24");
        assert_eq!([typed("", "", "", ""), typed("1.2.3.4", "x", "", ""), typed("1.2.3.4", "", "x", ""), typed("1.2.3.4", "", "", "x")].map(|r| r.unwrap_err()), [Wrong::Address, Wrong::Mask, Wrong::Gateway, Wrong::Dns]);
    }
}
