//! Every rule set phai-fw builds from conf.rs today, turned into Phai's format, must decide as the nftables
//! ruleset phai-fw sends on Linux does. The table below was written by hand from that ruleset (`Ruleset::
//! describe`: Alpine's input chain, then the ports; policy drop in, accept out), one row per case, with the
//! connection state the row's packet is in (the state is conntrack's; tests/filter.rs tests the table).
//!
//! The converter is phai-fw's own (crates/phai-fw/src/phai_kernel.rs).

mod common;
use common::*;
use phai_filter::door;
use phai_filter::rules::{ct, ifname, ICMP, ICMPV6, TCP, UDP};
use phai_filter::*;
use phai_fw::{conf, phai_kernel, Ruleset};

/// The filter with the set, through the door's bytes as the kernel will take them.
fn filter_of(rs: &Ruleset) -> Filter {
    let set = phai_kernel::set(rs).unwrap();
    let mut f = Filter::new(Config::default());
    f.load(Caps::ADMIN, &door::encode(&set)).unwrap();
    assert_eq!(f.set(), &set);
    f
}

struct Row {
    what: &'static str,
    iface: &'static [u8],
    family: Family,
    proto: u8,
    src: [u8; 16],
    sport: u16,
    dport: u16,
    icmp: Option<(u8, u8)>,
    hop: u8,
    state: u8,
    want: Action,
}

fn a4(a: [u8; 4]) -> [u8; 16] {
    let mut o = [0u8; 16];
    o[..4].copy_from_slice(&a);
    o
}

const NET: [u8; 4] = [8, 8, 8, 8];
const LAN: [u8; 4] = [192, 168, 1, 50];

fn row(what: &'static str, family: Family, proto: u8, dport: u16, state: u8, want: Action) -> Row {
    let src = if family == Family::V4 { a4(NET) } else { v6("2001:db8::99") };
    Row { what, iface: b"eth0", family, proto, src, sport: 40000, dport, icmp: None, hop: 64, state, want }
}

fn packet(r: &Row) -> Packet {
    let mut p = Packet::blank(Dir::In, r.family);
    p.iface = ifname(r.iface).unwrap();
    p.proto = r.proto;
    p.src = r.src;
    p.dst = if r.family == Family::V4 { a4([192, 168, 1, 10]) } else { v6("fd00::10") };
    p.hop = r.hop;
    if r.proto == TCP || r.proto == UDP {
        p.has_ports = true;
        p.sport = r.sport;
        p.dport = r.dport;
        p.tcp_flags = if r.proto == TCP { rules::tcp::SYN } else { 0 };
    }
    if let Some((t, c)) = r.icmp {
        p.has_icmp = true;
        p.icmp_type = t;
        p.icmp_code = c;
    }
    p
}

use Action::{Accept as A, Drop as D, Reject as R};
use Family::{V4, V6};

/// Written from `nft list` of phai-fw's default ruleset (conf::DEFAULT), rule by rule.
fn table() -> Vec<Row> {
    let new = ct::NEW;
    let est = ct::ESTABLISHED;
    let rel = ct::RELATED;
    let inv = ct::INVALID;
    let icmp4 = |what, t: u8, state, want| Row { icmp: Some((t, 0)), ..row(what, V4, ICMP, 0, state, want) };
    let icmp6 = |what, t: u8, hop, src: &str, want| Row { icmp: Some((t, 0)), hop, src: v6(src), ..row(what, V6, ICMPV6, 0, new, want) };
    let from = |r: Row, src: [u8; 16]| Row { src, ..r };
    vec![
        // iifname lo accept
        Row { iface: b"lo", ..row("lo, any port", V4, TCP, 9999, new, A) },
        Row { iface: b"lo", ..row("lo, invalid too", V6, UDP, 9, inv, A) },
        // ct state {established,related} accept
        row("established to a closed port", V4, TCP, 9999, est, A),
        row("related to a closed port", V6, UDP, 9999, rel, A),
        // ct state invalid drop: before every port
        row("invalid to 22", V4, TCP, 22, inv, D),
        row("invalid to 80", V6, TCP, 80, inv, D),
        // tcp dport 113 reject
        row("auth", V4, TCP, 113, new, R),
        row("auth over IPv6", V6, TCP, 113, new, R),
        row("udp 113 is not auth", V4, UDP, 113, new, D),
        // icmp type {echo-reply, destination-unreachable, echo-request, time-exceeded, parameter-problem}
        icmp4("ping", 8, new, A),
        icmp4("echo reply", 0, new, A),
        icmp4("unreachable", 3, new, A),
        icmp4("time exceeded", 11, new, A),
        icmp4("parameter problem", 12, new, A),
        icmp4("redirect", 5, new, D),
        icmp4("timestamp", 13, new, D),
        icmp4("unreachable but invalid", 3, inv, D),
        // icmpv6 basic: 1, 2, 3, 4, 128, 129
        icmp6("v6 unreachable", 1, 64, "2001:db8::1", A),
        icmp6("packet too big", 2, 64, "2001:db8::1", A),
        icmp6("v6 time exceeded", 3, 64, "2001:db8::1", A),
        icmp6("v6 parameter problem", 4, 64, "2001:db8::1", A),
        icmp6("v6 ping", 128, 64, "2001:db8::1", A),
        icmp6("v6 echo reply", 129, 64, "2001:db8::1", A),
        icmp6("v6 redirect", 137, 255, "fe80::1", D),
        icmp6("node information", 139, 64, "2001:db8::1", D),
        // SLAAC: 133-136 with hop limit 255
        icmp6("router solicitation", 133, 255, "fe80::1", A),
        icmp6("router advertisement", 134, 255, "fe80::1", A),
        icmp6("neighbour solicitation", 135, 255, "2001:db8::1", A),
        icmp6("neighbour advertisement", 136, 255, "fe80::1", A),
        icmp6("neighbour solicitation from afar", 135, 64, "fe80::1", D),
        icmp6("router advertisement from afar", 134, 254, "fe80::1", D),
        // MLD from link-local: 130, 131, 132, 143
        icmp6("MLD query", 130, 1, "fe80::1", A),
        icmp6("MLD report", 131, 1, "fe80::1", A),
        icmp6("MLD done", 132, 1, "fe80::1", A),
        icmp6("MLDv2 report", 143, 1, "fe80::1", A),
        icmp6("MLD from a global address", 143, 1, "2001:db8::1", D),
        icmp6("MLD from a unique local address", 130, 1, "fd00::1", D),
        // DHCPv6 replies from link-local: udp sport 547 dport 546
        Row { sport: 547, src: v6("fe80::1"), ..row("DHCPv6 reply", V6, UDP, 546, new, A) },
        Row { sport: 547, src: v6("2001:db8::1"), ..row("DHCPv6 reply from afar", V6, UDP, 546, new, D) },
        Row { sport: 548, src: v6("fe80::1"), ..row("546 from another port", V6, UDP, 546, new, D) },
        Row { sport: 547, ..row("DHCPv6 over IPv4 is nothing", V4, UDP, 546, new, D) },
        // the ports open to all
        row("SSH", V4, TCP, 22, new, A),
        row("SSH over IPv6", V6, TCP, 22, new, A),
        row("admin pages", V4, TCP, 80, new, A),
        row("HTTPS", V6, TCP, 443, new, A),
        row("mDNS", V4, UDP, 5353, new, A),
        row("phai-link", V4, TCP, 7419, new, A),
        row("NTP", V6, UDP, 123, new, A),
        from(row("DHCP from 0.0.0.0", V4, UDP, 67, new, A), a4([0, 0, 0, 0])),
        row("mail in", V4, TCP, 25, new, A),
        // the office's own networks only
        row("SMB from the internet", V4, TCP, 445, new, D),
        from(row("SMB from the LAN", V4, TCP, 445, new, A), a4(LAN)),
        from(row("SMB from 10/8", V4, TCP, 445, new, A), a4([10, 200, 0, 1])),
        from(row("SMB from 172.16/12", V4, TCP, 445, new, A), a4([172, 31, 255, 254])),
        from(row("SMB from 172.32 (outside /12)", V4, TCP, 445, new, D), a4([172, 32, 0, 1])),
        from(row("SMB from link-local", V4, TCP, 445, new, A), a4([169, 254, 3, 4])),
        from(row("SMB from fd00::/8", V6, TCP, 445, new, A), v6("fd12::1")),
        from(row("SMB from fe80::/10", V6, TCP, 445, new, A), v6("febf::1")),
        from(row("SMB from fec0 (outside /10)", V6, TCP, 445, new, D), v6("fec0::1")),
        row("SMB from a global IPv6", V6, TCP, 445, new, D),
        from(row("DNS from the LAN", V4, UDP, 53, new, A), a4(LAN)),
        row("DNS from the internet", V4, UDP, 53, new, D),
        from(row("DNS over TCP from the LAN", V6, TCP, 53, new, A), v6("fd00::5")),
        row("database from the internet", V4, TCP, 3306, new, D),
        from(row("database from the LAN", V4, TCP, 3306, new, A), a4(LAN)),
        from(row("IMAP from the LAN", V4, TCP, 993, new, A), a4(LAN)),
        row("submission from the internet", V4, TCP, 587, new, D),
        from(row("IPP from the LAN", V4, TCP, 631, new, A), a4(LAN)),
        from(row("WS-Discovery from the LAN", V4, UDP, 3702, new, A), a4(LAN)),
        row("WS-Discovery over TCP is not open", V4, TCP, 3702, new, D),
        // nothing else
        row("telnet", V4, TCP, 23, new, D),
        row("udp 22", V4, UDP, 22, new, D),
        from(row("an unknown port from the LAN", V4, TCP, 8080, new, D), a4(LAN)),
        Row { iface: b"eth1", ..row("SSH by another card", V4, TCP, 22, new, A) },
        row("GRE", V4, 47, 0, new, D),
        Row { icmp: Some((128, 0)), ..row("ICMPv6 in IPv4 is nothing", V4, ICMPV6, 0, new, D) },
    ]
}

#[test]
fn the_default_ruleset_decides_as_nftables_does() {
    let rs = Ruleset::new(&conf::default_ports());
    let fl = filter_of(&rs);
    assert_eq!(fl.set().rules.len(), rs.input.len(), "one rule of Phai's for each of nftables'");
    let mut wrong = Vec::new();
    for r in table() {
        let p = packet(&r);
        let got = fl.decide(&p, r.state).0;
        if got != r.want {
            wrong.push(format!("{}: want {:?}, got {:?}", r.what, r.want, got));
        }
        assert_eq!(fl.decide_by_walking(&p, r.state).0, got, "{}", r.what);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn every_port_of_the_conf_opens_as_nftables_opens_it() {
    // the rows for every line of conf.rs's DEFAULT, from the line's meaning in nftables: `lan` = saddr in
    // LAN_V4 / LAN_V6, otherwise any source; the other protocol and the next port stay closed
    let ports = conf::default_ports();
    let fl = filter_of(&Ruleset::new(&ports));
    let opened: Vec<(u8, u16)> = ports.iter().map(|p| (p.proto, p.port)).collect();
    for port in &ports {
        for (family, src, lan) in [
            (V4, a4([93, 184, 216, 34]), false),
            (V4, a4([192, 168, 0, 1]), true),
            (V6, v6("2001:db8::1"), false),
            (V6, v6("fe80::9"), true),
        ] {
            let want = if lan || !port.lan_only { A } else { D };
            let r = Row { src, ..row("conf", family, port.proto, port.port, ct::NEW, want) };
            assert_eq!(fl.decide(&packet(&r), ct::NEW).0, want, "{} from {src:?}", port.comment);
            let other = if port.proto == TCP { UDP } else { TCP };
            if !opened.contains(&(other, port.port)) && port.port != 113 {
                let r = Row { src, ..row("conf", family, other, port.port, ct::NEW, D) };
                assert_eq!(fl.decide(&packet(&r), ct::NEW).0, D, "{} by the other protocol", port.comment);
            }
        }
    }
}

#[test]
fn other_confs_people_write() {
    // no ports at all: only Alpine's base
    let fl = filter_of(&Ruleset::new(&conf::parse("").unwrap()));
    assert_eq!(fl.decide(&packet(&row("SSH closed", V4, TCP, 22, ct::NEW, D)), ct::NEW).0, D);
    assert_eq!(fl.decide(&packet(&row("auth", V4, TCP, 113, ct::NEW, R)), ct::NEW).0, R);
    // one port of one's own, and a lan one
    let ports = conf::parse("tcp 8080 my app\nlan udp 9000 game\n").unwrap();
    let fl = filter_of(&Ruleset::new(&ports));
    assert_eq!(fl.decide(&packet(&row("8080", V6, TCP, 8080, ct::NEW, A)), ct::NEW).0, A);
    assert_eq!(fl.decide(&packet(&row("9000 from afar", V4, UDP, 9000, ct::NEW, D)), ct::NEW).0, D);
    let lan = Row { src: a4([10, 1, 2, 3]), ..row("9000 from the LAN", V4, UDP, 9000, ct::NEW, A) };
    assert_eq!(fl.decide(&packet(&lan), ct::NEW).0, A);
    assert_eq!(fl.decide(&packet(&row("22 closed", V4, TCP, 22, ct::NEW, D)), ct::NEW).0, D);
}

#[test]
fn forwarding_and_nat_are_one_rule_an_interface() {
    let text = "tcp 22 ssh\nforward phai-vpn0\nmasquerade phai-vpn0\n";
    let rs = Ruleset::with_links(&conf::parse(text).unwrap(), &conf::links(text).unwrap());
    let through = |rs: &Ruleset| -> Vec<_> {
        phai_kernel::set(rs).unwrap().rules.iter().filter(|r| r.dir == phai_filter::Dir::Forward).map(|r| (r.iface, r.action)).collect()
    };
    let vpn = phai_filter::rules::ifname(b"phai-vpn0");
    assert_eq!(through(&rs), [(vpn, phai_filter::Action::Masquerade)]);
    let set = phai_kernel::set(&rs).unwrap();
    assert_eq!(door::decode(&door::encode(&set)).unwrap(), set, "and the door takes it");
    // A chain that says more than the two lines can: refused whole.
    let mut odd = rs.clone();
    odd.forward[3].matches.push(phai_fw::Match::L4proto(TCP));
    assert!(phai_kernel::set(&odd).is_err());
    let mut odd = rs.clone();
    odd.nat[0].matches.pop();
    assert!(phai_kernel::set(&odd).is_err());
    let mut odd = rs.clone();
    odd.forward.remove(0);
    assert!(phai_kernel::set(&odd).is_err(), "the MSS not clamped");
    let only_nat = Ruleset::with_links(&[], &conf::links("masquerade phai-vpn0\n").unwrap());
    assert_eq!(through(&only_nat), []);
    let only_forward = "forward phai-vpn0\n";
    let rs = Ruleset::with_links(&[], &conf::links(only_forward).unwrap());
    assert_eq!(through(&rs), [(vpn, phai_filter::Action::Accept)]);
}

#[test]
fn the_door_carries_the_default_set_byte_for_byte() {
    let set = phai_kernel::set(&Ruleset::new(&conf::default_ports())).unwrap();
    let bytes = door::encode(&set);
    assert_eq!(bytes.len(), door::HEADER + door::RULE * set.rules.len());
    assert_eq!(door::decode(&bytes).unwrap(), set);
    assert_eq!(door::encode(&door::decode(&bytes).unwrap()), bytes);
}

/// phai-fw's status on Phai's kernel: from the counters the door gives, beside what it would send.
#[test]
fn status_tells_the_set_in_use() {
    use phai_fw::seen::Standing;
    let at_the_door = |f: &Filter| Counters::decode(&f.counters().encode()).unwrap();
    let (office, none) = (Ruleset::new(&conf::default_ports()), Ruleset::new(&[]));
    let mut f = Filter::new(Config::default());
    // the kernel's own start: closed, and not firewall.conf's
    assert!(matches!(phai_kernel::standing(&at_the_door(&f), &office), Standing::Differs(_)));
    assert!(!phai_kernel::keeps_out(&at_the_door(&f)), "apply or close still has its base to put in");
    f.load_set(Caps::ADMIN, phai_kernel::set(&office).unwrap()).unwrap();
    assert_eq!(phai_kernel::standing(&at_the_door(&f), &office), Standing::AsConf(office.len()));
    assert!(phai_kernel::keeps_out(&at_the_door(&f)));
    assert!(matches!(phai_kernel::standing(&at_the_door(&f), &none), Standing::Differs(_)));
    // one port for another: as many rules, another set
    let mut ports = conf::default_ports();
    ports[0].port ^= 1;
    let other = Ruleset::new(&ports);
    assert_eq!(other.len(), office.len());
    assert!(matches!(phai_kernel::standing(&at_the_door(&f), &other), Standing::Differs(_)));
    // a set refused changes nothing
    assert!(f.load(Caps::ADMIN, b"PHFL").is_err());
    assert_eq!(phai_kernel::standing(&at_the_door(&f), &office), Standing::AsConf(office.len()));
    // off
    f.load_set(Caps::ADMIN, phai_kernel::open()).unwrap();
    assert!(matches!(phai_kernel::standing(&at_the_door(&f), &office), Standing::NotThere(_)));
    assert!(!phai_kernel::keeps_out(&at_the_door(&f)));
    // open to all with a rule of its own, by another program than phai-fw: nobody is kept out either
    let mut open = phai_kernel::set(&office).unwrap();
    open.policy_in = phai_filter::Action::Accept;
    f.load_set(Caps::ADMIN, open).unwrap();
    assert!(matches!(phai_kernel::standing(&at_the_door(&f), &office), Standing::NotThere(_)));
    assert!(!phai_kernel::keeps_out(&at_the_door(&f)), "close closes it");
}

/// The counters of a kernel from before `policy_in`: read, and judged by the fingerprint alone as then.
#[test]
fn the_first_kernels_counters_are_still_read() {
    let mut f = Filter::new(Config::default());
    f.load_set(Caps::ADMIN, phai_kernel::set(&Ruleset::new(&conf::default_ports())).unwrap()).unwrap();
    let now = f.counters();
    let mut b = now.encode();
    let mut odd = b.clone();
    odd[12 + 8 * 15 + 7] = 9;
    assert_eq!(Counters::decode(&odd), None, "a policy that is not known");
    b.drain(12 + 8 * 15..12 + 8 * 16);
    b[6..8].copy_from_slice(&15u16.to_be_bytes());
    let old = Counters::decode(&b).unwrap();
    assert_eq!(old, Counters { policy_in: None, ..now });
    assert!(phai_kernel::keeps_out(&old));
    b[6..8].copy_from_slice(&14u16.to_be_bytes());
    assert_eq!(Counters::decode(&b), None);
}
