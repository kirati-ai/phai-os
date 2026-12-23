//! Random rules, sets and packets for the model and the fuzz tests. Fields come from small pools so that
//! rules and packets meet often.

use super::*;
use phai_filter::rules::{ct, ifname, Ports, Prefix, ICMP, ICMPV6, TCP, UDP};
use phai_filter::*;

const PORTS: [u16; 8] = [22, 53, 80, 443, 445, 1000, 1005, 65535];
const IFACES: [&[u8]; 3] = [b"eth0", b"eth1", b"phai-vpn0"];

fn v4_pool(r: &mut Rng) -> [u8; 4] {
    r.pick(&[[10, 0, 0, 1], [10, 0, 7, 9], [192, 168, 1, 20], [8, 8, 8, 8], [172, 16, 5, 5], [0, 0, 0, 0]])
}

fn v6_pool(r: &mut Rng) -> [u8; 16] {
    let mut a = r.pick(&[v6("fe80::1"), v6("fd00::5"), v6("2001:db8::7"), v6("2001:db8:1::9"), v6("::")]);
    if r.chance(4) {
        a[15] = r.next() as u8;
    }
    a
}

fn prefix(r: &mut Rng, f: Family) -> Prefix {
    let (mut addr, max) = match f {
        Family::V4 => {
            let mut a = [0u8; 16];
            a[..4].copy_from_slice(&v4_pool(r));
            (a, 32u8)
        }
        Family::V6 => (v6_pool(r), 128),
    };
    let len = r.below(max as u64 + 1) as u8;
    for (i, b) in addr.iter_mut().enumerate() {
        let bits = (len as usize).saturating_sub(i * 8).min(8);
        *b &= if bits == 0 { 0 } else { 0xffu8 << (8 - bits) };
    }
    Prefix { addr, len }
}

fn port_range(r: &mut Rng) -> Ports {
    match r.below(4) {
        0 | 1 => Ports::one(r.pick(&PORTS)),
        2 => {
            let lo = r.pick(&PORTS);
            Ports { lo, hi: lo.saturating_add(r.below(16) as u16) }
        }
        _ => {
            let lo = r.below(2000) as u16;
            Ports { lo, hi: lo.saturating_add(r.below(70_000) as u16) }
        }
    }
}

pub fn random_rule(r: &mut Rng) -> Rule {
    let dir = if r.chance(3) { Dir::Out } else { Dir::In };
    let action = match r.below(3) {
        0 => Action::Accept,
        1 => Action::Drop,
        _ if dir == Dir::In => Action::Reject,
        _ => Action::Drop,
    };
    let mut rule = Rule::new(dir, action);
    if r.chance(2) {
        rule.family = Some(if r.chance(2) { Family::V4 } else { Family::V6 });
    }
    if r.chance(4) {
        rule.ct = Some(1 + r.below(15) as u8);
    }
    if r.chance(6) {
        rule.iface = ifname(r.pick(&IFACES));
    }
    if r.chance(8) {
        rule.hop = Some(r.pick(&[1, 64, 255]));
    }
    if let Some(f) = rule.family {
        if r.chance(3) {
            rule.src = Some(prefix(r, f));
        }
        if r.chance(5) {
            rule.dst = Some(prefix(r, f));
        }
    }
    if r.chance(5) {
        return rule; // any protocol
    }
    let icmp = match rule.family {
        Some(Family::V4) => ICMP,
        Some(Family::V6) => ICMPV6,
        None => r.pick(&[ICMP, ICMPV6]),
    };
    let proto = r.pick(&[TCP, TCP, UDP, icmp, 47]);
    rule.proto = Some(proto);
    match proto {
        TCP | UDP => {
            if r.chance(5) {
                rule.sport = Some(port_range(r));
            }
            if !r.chance(5) {
                rule.dport = Some(port_range(r));
            }
            if proto == TCP && r.chance(6) {
                let mask = 1 + r.below(63) as u8;
                rule.tcp_flags = Some((mask, (r.next() as u8) & mask));
            }
        }
        ICMP | ICMPV6 => {
            if !r.chance(4) {
                rule.icmp_type = Some(r.pick(&[0, 3, 8, 11, 128, 129, 133, 135, 136, 143]));
            }
            if r.chance(5) {
                rule.icmp_code = Some(r.below(5) as u8);
            }
        }
        _ => {}
    }
    rule
}

pub fn random_set(r: &mut Rng, n: usize) -> RuleSet {
    let rules = (0..n).map(|_| random_rule(r)).collect();
    let pol = |r: &mut Rng| if r.chance(2) { Action::Drop } else { Action::Accept };
    RuleSet { rules, policy_in: pol(r), policy_out: pol(r) }
}

pub fn random_packet(r: &mut Rng) -> (Packet, u8) {
    let dir = if r.chance(3) { Dir::Out } else { Dir::In };
    let family = if r.chance(2) { Family::V4 } else { Family::V6 };
    let mut p = Packet::blank(dir, family);
    p.iface = ifname(r.pick(&IFACES)).unwrap();
    match family {
        Family::V4 => {
            p.src[..4].copy_from_slice(&v4_pool(r));
            p.dst[..4].copy_from_slice(&v4_pool(r));
        }
        Family::V6 => {
            p.src = v6_pool(r);
            p.dst = v6_pool(r);
        }
    }
    p.hop = r.pick(&[1, 64, 255, 128]);
    let icmp = if family == Family::V4 { ICMP } else { ICMPV6 };
    p.proto = r.pick(&[TCP, TCP, UDP, UDP, icmp, 47, if family == Family::V4 { ICMPV6 } else { ICMP }]);
    match p.proto {
        TCP | UDP => {
            p.has_ports = true;
            let port = |r: &mut Rng| if r.chance(4) { r.next() as u16 } else { r.pick(&PORTS).wrapping_add(r.below(3) as u16) };
            p.sport = port(r);
            p.dport = port(r);
            if p.proto == TCP {
                p.tcp_flags = r.next() as u8 & 0x3f;
            }
        }
        x if x == icmp => {
            p.has_icmp = true;
            p.icmp_type = r.pick(&[0, 3, 8, 11, 128, 129, 130, 133, 135, 136, 143, 200]);
            p.icmp_code = r.below(5) as u8;
        }
        _ => {}
    }
    let state = r.pick(&[ct::NEW, ct::NEW, ct::ESTABLISHED, ct::RELATED, ct::INVALID]);
    (p, state)
}

