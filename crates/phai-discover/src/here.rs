//! Where this machine is on the network: its IPv4 addresses with their networks (`/proc/net/fib_trie`
//! and `/proc/net/route`) and its IPv6 addresses (`/proc/net/if_inet6`), each with the interface it
//! is on, so a question that came in on one link is answered with the addresses of that link
//! (RFC 6762 6.2; WS-Discovery's XAddrs).
//!
//! What it bears:
//! - an address still being checked (DAD's tentative), one that failed it, a deprecated one and a
//!   temporary (privacy) one are never given out: the first is picked up on a later read, when it
//!   has settled; the others are not for a server to be found by;
//! - interfaces that come and go, and come back with another index: read again, never remembered;
//! - lines it cannot read are passed over; at most [`MAX_ADDRESSES`] IPv6 addresses are kept, so a
//!   machine with thousands (a router's file) costs no more than that.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The most IPv6 addresses kept from `/proc/net/if_inet6`.
pub const MAX_ADDRESSES: usize = 64;

/// The flags of `/proc/net/if_inet6` that keep an address from being given out (linux/if_addr.h):
/// IFA_F_TEMPORARY 0x01, IFA_F_DADFAILED 0x08, IFA_F_DEPRECATED 0x20, IFA_F_TENTATIVE 0x40.
const NOT_GIVEN: u32 = 0x01 | 0x08 | 0x20 | 0x40;
/// The scope of a loopback address in that file (IFA_HOST).
const SCOPE_HOST: u32 = 0x10;

/// One IPv6 address of this machine.
#[derive(Debug, Clone, PartialEq)]
pub struct Addr6 {
    pub ip: Ipv6Addr,
    /// The interface's index (the `scope_id` of a link-local socket address).
    pub index: u32,
    pub prefix: u8,
    /// The interface's name.
    pub link: String,
}

impl Addr6 {
    /// fe80::/10 (RFC 4291 2.5.6).
    pub fn link_local(&self) -> bool {
        is_link_local(&self.ip)
    }

    fn holds(&self, peer: &Ipv6Addr) -> bool {
        let bits = u32::from(self.prefix.min(128));
        let mask = if bits == 0 { 0 } else { u128::MAX << (128 - bits) };
        u128::from(*peer) & mask == u128::from(self.ip) & mask
    }
}

/// fe80::/10.
pub fn is_link_local(ip: &Ipv6Addr) -> bool {
    ip.segments()[0] & 0xffc0 == 0xfe80
}

/// The usable IPv6 addresses in `/proc/net/if_inet6`: each line the address in 32 hex digits, the
/// interface's index, the prefix length, the scope and the flags in hex, then the interface's name
/// (net/ipv6/addrconf.c's `if6_seq_show`). Loopback, and the flags of [`NOT_GIVEN`], are left out.
pub fn parse_addresses6(if_inet6: &str) -> Vec<Addr6> {
    let mut out: Vec<Addr6> = Vec::new();
    for line in if_inet6.lines() {
        if out.len() >= MAX_ADDRESSES {
            break;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        let [hex, index, prefix, scope, flags, link] = f[..] else { continue };
        let hexn = |s: &str| u32::from_str_radix(s, 16).ok();
        let (Some(index), Some(prefix), Some(scope), Some(flags)) = (hexn(index), hexn(prefix), hexn(scope), hexn(flags)) else { continue };
        if hex.len() != 32 || prefix > 128 || link.len() > 15 {
            continue;
        }
        let Ok(v) = u128::from_str_radix(hex, 16) else { continue };
        let ip = Ipv6Addr::from(v);
        if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || scope == SCOPE_HOST || link == "lo" || flags & NOT_GIVEN != 0 {
            continue;
        }
        let a = Addr6 { ip, index, prefix: prefix as u8, link: link.to_string() };
        if !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

/// This machine's addresses on each link, read at one moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Here {
    /// IPv4: the address, its network, the prefix length and the interface ("" when no route says).
    pub v4: Vec<(Ipv4Addr, Ipv4Addr, u8, String)>,
    pub v6: Vec<Addr6>,
}

impl Here {
    /// From the three files' text.
    pub fn parse(fib_trie: &str, route: &str, if_inet6: &str) -> Here {
        Here { v4: crate::with_links(crate::local_ips(fib_trie), route), v6: parse_addresses6(if_inet6) }
    }

    /// Every address, IPv4 first.
    pub fn ips(&self) -> Vec<IpAddr> {
        self.v4.iter().map(|a| IpAddr::V4(a.0)).chain(self.v6.iter().map(|a| IpAddr::V6(a.ip))).collect()
    }

    /// The IPv4 addresses with their networks, as [`crate::parse_addresses`] gives them.
    pub fn v4_nets(&self) -> Vec<(Ipv4Addr, Ipv4Addr, u8)> {
        self.v4.iter().map(|(ip, net, bits, _)| (*ip, *net, *bits)).collect()
    }

    /// The interfaces with an IPv6 link-local address (where the link's groups are joined), each
    /// once: its index and name.
    pub fn links6(&self) -> Vec<(u32, String)> {
        let mut out: Vec<(u32, String)> = Vec::new();
        for a in self.v6.iter().filter(|a| a.link_local()) {
            if !out.iter().any(|(i, _)| *i == a.index) {
                out.push((a.index, a.link.clone()));
            }
        }
        out
    }

    /// The addresses on interface `link`: IPv4, then IPv6 with the link-local ones last.
    pub fn on_link(&self, link: &str) -> Vec<IpAddr> {
        if link.is_empty() {
            return Vec::new();
        }
        let v4 = self.v4.iter().filter(|a| a.3 == link).map(|a| IpAddr::V4(a.0));
        let wide = self.v6.iter().filter(|a| a.link == link && !a.link_local()).map(|a| IpAddr::V6(a.ip));
        let near = self.v6.iter().filter(|a| a.link == link && a.link_local()).map(|a| IpAddr::V6(a.ip));
        v4.chain(wide).chain(near).collect()
    }

    /// The interface a question from `peer` came in on: for IPv6 its `scope_id` when it has one
    /// (a link-local sender), else the network that holds it.
    pub fn link_of(&self, peer: IpAddr, scope: u32) -> Option<String> {
        match peer {
            IpAddr::V4(p) => self.v4.iter().find(|(_, net, bits, link)| !link.is_empty() && in_net4(p, *net, *bits)).map(|a| a.3.clone()),
            IpAddr::V6(_) if scope != 0 => self.v6.iter().find(|a| a.index == scope).map(|a| a.link.clone()),
            IpAddr::V6(p) => self.v6.iter().find(|a| !a.link_local() && !is_link_local(&p) && a.holds(&p)).map(|a| a.link.clone()),
        }
    }

    /// The addresses to answer `peer` with: those on its link. For an IPv4 peer, the IPv4
    /// addresses of its network come first, as [`crate::addresses_for`] gives them (all of them
    /// on a machine that knows no networks), then the IPv6 ones of that interface. A peer of no
    /// link of ours gets none: an address it cannot reach would only mislead it.
    pub fn for_peer(&self, peer: IpAddr, scope: u32) -> Vec<IpAddr> {
        match peer {
            IpAddr::V4(p) => {
                let mut out: Vec<IpAddr> = crate::addresses_for(&self.v4_nets(), p).into_iter().map(IpAddr::V4).collect();
                if let Some(link) = self.link_of(peer, 0) {
                    out.extend(self.on_link(&link).into_iter().filter(|a| a.is_ipv6()));
                }
                out
            }
            IpAddr::V6(_) => self.link_of(peer, scope).map(|l| self.on_link(&l)).unwrap_or_default(),
        }
    }
}

/// Cables plugged in again: every interface's count of carrier changes (`/sys/class/net/NAME/
/// carrier_changes`, which counts every loss and return of the link, an interface turned off and on
/// among them) as last seen. An interface whose count moved and whose link is up now has come
/// back, maybe onto another network: discovery says Hello and announces again there (RFC 6762
/// 8.3's "link change"; WS-Discovery's Hello on joining a network). A move missed between two
/// looks still moves the count, so a short unplugging is never lost.
#[derive(Debug, Default)]
pub struct Carriers {
    seen: Vec<(String, u64)>,
}

impl Carriers {
    /// Given each interface's count and whether its link is up now, the ones that came back since
    /// the last call. The first sight of an interface is not a return; interfaces gone are forgotten.
    pub fn step(&mut self, now: &[(String, u64, bool)]) -> Vec<String> {
        let mut back = Vec::new();
        for (link, count, up) in now {
            match self.seen.iter_mut().find(|(l, _)| l == link) {
                Some((_, c)) => {
                    if *c != *count && *up {
                        back.push(link.clone());
                    }
                    *c = *count;
                }
                None => self.seen.push((link.clone(), *count)),
            }
        }
        self.seen.retain(|(l, _)| now.iter().any(|(n, _, _)| n == l));
        back
    }
}

fn in_net4(ip: Ipv4Addr, net: Ipv4Addr, bits: u8) -> bool {
    let mask = if bits == 0 { 0 } else { u32::MAX << (32 - u32::from(bits.min(32))) };
    u32::from(ip) & mask == u32::from(net)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine with two links: eth0 on 10.0.2.0/24 and a ULA prefix, eth1 on 192.168.56.0/24,
    /// shaped as an Alpine VM prints them.
    const IF_INET6: &str = "\
00000000000000000000000000000001 01 80 10 80       lo
fe800000000000005054fffe123456 02 40 20 80     eth0
fe80000000000000505400fffe123456 02 40 20 80     eth0
fd00000000000000000000000000000a 02 40 00 80     eth0
fd00000000000000a1b2c3d4e5f60718 02 40 00 01     eth0
fd0000000000000000000000000000bb 02 40 00 c0     eth0
fd0000000000000000000000000000cc 02 40 00 a0     eth0
fe800000000000000a0027fffe4e66a1 03 40 20 80     eth1
fe800000000000000a0027fffe4e66a1 03 40 20 80     eth1
not an address
fe800000000000000a0027fffe4e66a2 zz 40 20 80     eth1
";

    const FIB: &str = "Main:\n  +-- 0.0.0.0/0 3 0 5\n     +-- 10.0.2.0/24 2 0 2\n        |-- 10.0.2.15\n           /32 host LOCAL\n     |-- 127.0.0.1\n        /32 host LOCAL\n     +-- 192.168.56.0/24 2 0 2\n        |-- 192.168.56.101\n           /32 host LOCAL\n";
    const ROUTE: &str = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
eth0\t00000000\t0202000A\t0003\t0\t0\t202\t00000000\t0\t0\t0\n\
eth0\t0002000A\t00000000\t0001\t0\t0\t202\t00FFFFFF\t0\t0\t0\n\
eth1\t0038A8C0\t00000000\t0001\t0\t0\t203\t00FFFFFF\t0\t0\t0\n";

    fn v6(s: &str) -> Ipv6Addr {
        s.parse().unwrap()
    }

    fn here() -> Here {
        Here::parse(FIB, ROUTE, IF_INET6)
    }

    #[test]
    fn if_inet6_read() {
        let a = parse_addresses6(IF_INET6);
        let ips: Vec<String> = a.iter().map(|a| format!("{}%{}/{}", a.ip, a.link, a.prefix)).collect();
        // the first eth0 line has 30 digits: not an address; loopback, the temporary (01), the
        // tentative (c0 = permanent + tentative), the deprecated (a0) and the twice-written one
        // are left out, as is the line whose index is not hex
        assert_eq!(ips, vec!["fe80::5054:ff:fe12:3456%eth0/64", "fd00::a%eth0/64", "fe80::a00:27ff:fe4e:66a1%eth1/64"]);
        assert_eq!((a[0].index, a[2].index), (2, 3));
        assert!(a[0].link_local() && !a[1].link_local());
        assert!(parse_addresses6("").is_empty());
    }

    #[test]
    fn a_big_file_costs_no_more_than_the_bound() {
        let mut big = String::new();
        for i in 0..10_000u32 {
            big.push_str(&format!("fd00000000000000000000{:010x} 02 40 00 80     eth0\n", i));
        }
        assert_eq!(parse_addresses6(&big).len(), MAX_ADDRESSES);
    }

    #[test]
    fn each_link_and_its_addresses() {
        let h = here();
        assert_eq!(h.links6(), vec![(2, "eth0".to_string()), (3, "eth1".to_string())]);
        assert_eq!(h.on_link("eth0"), vec![IpAddr::V4(Ipv4Addr::new(10, 0, 2, 15)), IpAddr::V6(v6("fd00::a")), IpAddr::V6(v6("fe80::5054:ff:fe12:3456"))]);
        assert_eq!(h.on_link("eth1"), vec![IpAddr::V4(Ipv4Addr::new(192, 168, 56, 101)), IpAddr::V6(v6("fe80::a00:27ff:fe4e:66a1"))]);
        assert!(h.on_link("").is_empty() && h.on_link("wlan0").is_empty());
        assert_eq!(h.ips().len(), 5);
    }

    #[test]
    fn a_question_is_answered_with_its_own_link() {
        let h = here();
        // an IPv4 asker on eth1: its network's address, then eth1's IPv6
        let p = IpAddr::V4(Ipv4Addr::new(192, 168, 56, 1));
        assert_eq!(h.for_peer(p, 0), h.on_link("eth1"));
        // a link-local asker: the interface its scope_id names
        assert_eq!(h.for_peer(IpAddr::V6(v6("fe80::1")), 3), h.on_link("eth1"));
        assert_eq!(h.for_peer(IpAddr::V6(v6("fe80::1")), 2), h.on_link("eth0"));
        // a ULA asker with no scope: the prefix that holds it
        assert_eq!(h.for_peer(IpAddr::V6(v6("fd00::99")), 0), h.on_link("eth0"));
        // from no link of ours: nothing
        assert!(h.for_peer(IpAddr::V6(v6("2001:db8::1")), 0).is_empty());
        assert!(h.for_peer(IpAddr::V6(v6("fe80::1")), 9).is_empty(), "an interface gone since");
        assert!(h.for_peer(IpAddr::V6(v6("fe80::1")), 0).is_empty(), "link-local with no zone says no link");
        assert!(h.for_peer(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), 0).is_empty());
    }

    #[test]
    fn a_cable_plugged_in_again() {
        let mut c = Carriers::default();
        let at = |n: &[(&str, u64, bool)]| n.iter().map(|(l, c, u)| (l.to_string(), *c, *u)).collect::<Vec<_>>();
        assert!(c.step(&at(&[("eth0", 2, true), ("eth1", 4, true)])).is_empty(), "first sight is not a return");
        assert!(c.step(&at(&[("eth0", 2, true), ("eth1", 4, true)])).is_empty());
        // eth1 unplugged: the count moves, the link is down: not yet
        assert!(c.step(&at(&[("eth0", 2, true), ("eth1", 5, false)])).is_empty());
        // plugged in again
        assert_eq!(c.step(&at(&[("eth0", 2, true), ("eth1", 6, true)])), vec!["eth1".to_string()]);
        // out and in between two looks: the count moved by two, the link is up
        assert_eq!(c.step(&at(&[("eth0", 4, true), ("eth1", 6, true)])), vec!["eth0".to_string()]);
        // an interface gone is forgotten, and back later is a first sight again
        assert!(c.step(&at(&[("eth0", 4, true)])).is_empty());
        assert!(c.step(&at(&[("eth0", 4, true), ("eth1", 0, true)])).is_empty());
    }

    #[test]
    fn a_machine_without_ipv6_is_as_before() {
        let h = Here::parse(FIB, ROUTE, "");
        assert!(h.links6().is_empty());
        assert_eq!(h.for_peer(IpAddr::V4(Ipv4Addr::new(192, 168, 56, 1)), 0), vec![IpAddr::V4(Ipv4Addr::new(192, 168, 56, 101))]);
        // no routes known: every IPv4 address, as addresses_for gives
        let h = Here::parse(FIB, "", "");
        assert_eq!(h.for_peer(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), 0).len(), 2);
    }
}
