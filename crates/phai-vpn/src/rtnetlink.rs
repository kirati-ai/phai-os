//! Pure-byte `NETLINK_ROUTE` message builders (`linux/netlink.h`, `linux/rtnetlink.h`,
//! `linux/if_addr.h`) and `/proc/net/route` reader, so `phai-vpn` configures `phai-vpn0`'s MTU,
//! UP flag, IPv4 address and routes directly with the kernel without `iproute2` or `wireguard-tools`.

use crate::conf::Ipv4Net;

pub const NETLINK_ROUTE: i32 = 0;

const NLMSG_ERROR: u16 = 2;
const RTM_NEWLINK: u16 = 16;
const RTM_NEWADDR: u16 = 20;
const RTM_NEWROUTE: u16 = 24;
const RTM_DELROUTE: u16 = 25;

const NLM_F_REQUEST: u16 = 0x0001;
const NLM_F_ACK: u16 = 0x0004;
const NLM_F_REPLACE: u16 = 0x0100;
const NLM_F_EXCL: u16 = 0x0200;
const NLM_F_CREATE: u16 = 0x0400;

const AF_INET: u8 = 2;
const IFF_UP: u32 = 0x0001;
const IFLA_MTU: u16 = 4;

const IFA_ADDRESS: u16 = 1;
const IFA_LOCAL: u16 = 2;

const RT_TABLE_MAIN: u8 = 254;
const RTPROT_STATIC: u8 = 4;
const RT_SCOPE_LINK: u8 = 253;
const RT_SCOPE_UNIVERSE: u8 = 0;
const RTN_UNICAST: u8 = 1;
const RTA_DST: u16 = 1;
const RTA_OIF: u16 = 4;
const RTA_GATEWAY: u16 = 5;

fn push_attr(buf: &mut Vec<u8>, kind: u16, payload: &[u8]) {
    let len = (4 + payload.len()) as u16;
    buf.extend_from_slice(&len.to_ne_bytes());
    buf.extend_from_slice(&kind.to_ne_bytes());
    buf.extend_from_slice(payload);
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

fn finish_nlmsg(kind: u16, flags: u16, seq: u32, body: &[u8]) -> Vec<u8> {
    let total_len = ((16 + body.len() + 3) & !3) as u32;
    let mut msg = Vec::with_capacity(total_len as usize);
    msg.extend_from_slice(&total_len.to_ne_bytes());
    msg.extend_from_slice(&kind.to_ne_bytes());
    msg.extend_from_slice(&flags.to_ne_bytes());
    msg.extend_from_slice(&seq.to_ne_bytes());
    msg.extend_from_slice(&0u32.to_ne_bytes()); // pid = 0 (kernel)
    msg.extend_from_slice(body);
    while msg.len() < total_len as usize {
        msg.push(0);
    }
    msg
}

/// `RTM_NEWLINK` bringing `ifindex` UP and setting its `IFLA_MTU` in one message.
pub fn build_newlink_up_mtu(seq: u32, ifindex: u32, mtu: u32) -> Vec<u8> {
    // struct ifinfomsg (16 bytes)
    let mut body = Vec::with_capacity(24);
    body.push(0); // ifi_family = AF_UNSPEC
    body.push(0); // pad
    body.extend_from_slice(&0u16.to_ne_bytes()); // ifi_type
    body.extend_from_slice(&(ifindex as i32).to_ne_bytes());
    body.extend_from_slice(&IFF_UP.to_ne_bytes()); // ifi_flags
    body.extend_from_slice(&IFF_UP.to_ne_bytes()); // ifi_change
    push_attr(&mut body, IFLA_MTU, &mtu.to_ne_bytes());
    finish_nlmsg(RTM_NEWLINK, NLM_F_REQUEST | NLM_F_ACK, seq, &body)
}

/// `RTM_NEWADDR` assigning `net.addr/net.prefix` to `ifindex`.
pub fn build_newaddr_ipv4(seq: u32, ifindex: u32, net: Ipv4Net) -> Vec<u8> {
    // struct ifaddrmsg (8 bytes)
    let mut body = Vec::with_capacity(24);
    body.push(AF_INET);
    body.push(net.prefix);
    body.push(0); // ifa_flags
    body.push(0); // ifa_scope = RT_SCOPE_UNIVERSE
    body.extend_from_slice(&ifindex.to_ne_bytes());
    push_attr(&mut body, IFA_LOCAL, &net.addr);
    push_attr(&mut body, IFA_ADDRESS, &net.addr);
    finish_nlmsg(
        RTM_NEWADDR,
        NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_REPLACE,
        seq,
        &body,
    )
}

/// `RTM_NEWROUTE` directing `dst` (`network/prefix`) out through `ifindex`. Only ever added
/// (`NLM_F_EXCL`, never `NLM_F_REPLACE`): a route the machine has already (its own LAN, its
/// default) is left as it is, the kernel answering EEXIST, so a VPN can never take it over.
pub fn build_newroute_ipv4(seq: u32, ifindex: u32, dst: Ipv4Net) -> Vec<u8> {
    build_route_ipv4(seq, true, ifindex, dst, None)
}

/// A route added (`add`) or taken away, out through `ifindex`, through `gateway` when given (the
/// route to the VPN's own server through the machine's old gateway, so its packets never go into
/// the tunnel they carry).
pub fn build_route_ipv4(seq: u32, add: bool, ifindex: u32, dst: Ipv4Net, gateway: Option<[u8; 4]>) -> Vec<u8> {
    // struct rtmsg (12 bytes)
    let mut body = Vec::with_capacity(36);
    body.push(AF_INET);
    body.push(dst.prefix);
    body.push(0); // rtm_src_len
    body.push(0); // rtm_tos
    body.push(RT_TABLE_MAIN);
    body.push(RTPROT_STATIC);
    body.push(if gateway.is_some() { RT_SCOPE_UNIVERSE } else { RT_SCOPE_LINK });
    body.push(RTN_UNICAST);
    body.extend_from_slice(&0u32.to_ne_bytes()); // rtm_flags
    if dst.prefix > 0 {
        push_attr(&mut body, RTA_DST, &dst.network_addr());
    }
    if let Some(gw) = gateway {
        push_attr(&mut body, RTA_GATEWAY, &gw);
    }
    push_attr(&mut body, RTA_OIF, &ifindex.to_ne_bytes());
    if add {
        finish_nlmsg(RTM_NEWROUTE, NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL, seq, &body)
    } else {
        finish_nlmsg(RTM_DELROUTE, NLM_F_REQUEST | NLM_F_ACK, seq, &body)
    }
}

/// The routes a client puts through its tunnel for its AllowedIPs: everything (`0.0.0.0/0`) as
/// its two halves `0.0.0.0/1` and `128.0.0.0/1`, which are more exact than the machine's default
/// route and so win over it while leaving it in place (gone again with the tunnel).
pub fn tunnel_routes(allowed: &[Ipv4Net]) -> Vec<Ipv4Net> {
    let mut out = Vec::new();
    for &n in allowed {
        let parts = if n.prefix == 0 { vec![Ipv4Net { addr: [0, 0, 0, 0], prefix: 1 }, Ipv4Net { addr: [128, 0, 0, 0], prefix: 1 }] } else { vec![n] };
        for p in parts {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

/// How the VPN's own server is to be reached once the tunnel's `routes` are in: None when nothing
/// need be added (no tunnel route covers it, or a LAN the machine is on covers it as exactly or more);
/// otherwise the interface and the gateway for a route to it alone (`/32`): on-link through the LAN
/// it is on (no gateway), else through the default gateway. `connected` are the machine's LANs with
/// their interfaces, `default` its default route.
pub fn server_route(
    server: [u8; 4],
    routes: &[Ipv4Net],
    connected: &[(String, Ipv4Net)],
    default: Option<(String, [u8; 4])>,
) -> Result<Option<(String, Option<[u8; 4]>)>, &'static str> {
    let Some(tunnel) = routes.iter().filter(|r| r.contains(server)).map(|r| r.prefix).max() else {
        return Ok(None);
    };
    match connected.iter().filter(|(_, n)| n.contains(server)).max_by_key(|(_, n)| n.prefix) {
        Some((_, n)) if n.prefix >= tunnel => Ok(None),
        Some((dev, _)) => Ok(Some((dev.clone(), None))),
        None => default
            .map(|(dev, gw)| Some((dev, Some(gw))))
            .ok_or("the tunnel would carry its own server's address, and this machine has no other way to it"),
    }
}

/// The machine's LANs (routes with no gateway) from `/proc/net/route`, with their interfaces.
pub fn connected_routes(text: &str) -> Vec<(String, Ipv4Net)> {
    let mut out: Vec<(String, Ipv4Net)> = Vec::new();
    for line in text.lines().skip(1) {
        let c: Vec<&str> = line.split_whitespace().collect();
        if c.len() < 8 || c[0] == "lo" || c[0].starts_with("phai-vpn") {
            continue;
        }
        let (Ok(dst), Ok(gw), Ok(mask)) = (u32::from_str_radix(c[1], 16), u32::from_str_radix(c[2], 16), u32::from_str_radix(c[7], 16)) else { continue };
        if mask == 0 || gw != 0 {
            continue;
        }
        let prefix = u32::from_be_bytes(mask.to_ne_bytes()).leading_ones() as u8;
        let net = Ipv4Net { addr: dst.to_ne_bytes(), prefix };
        if !out.iter().any(|(_, n)| *n == net) {
            out.push((c[0].to_string(), net));
        }
    }
    out
}

/// The machine's default route from `/proc/net/route`: its interface's name and its gateway.
pub fn default_gateway(text: &str) -> Option<(String, [u8; 4])> {
    text.lines().skip(1).find_map(|line| {
        let c: Vec<&str> = line.split_whitespace().collect();
        if c.len() < 8 || c[0].starts_with("phai-vpn") {
            return None;
        }
        let dst = u32::from_str_radix(c[1], 16).ok()?;
        let gw = u32::from_str_radix(c[2], 16).ok()?;
        let mask = u32::from_str_radix(c[7], 16).ok()?;
        (dst == 0 && mask == 0 && gw != 0).then(|| (c[0].to_string(), gw.to_ne_bytes()))
    })
}

/// Parses `(seq, positive_errno)` from `NLMSG_ERROR` replies (`0` means ACK).
pub fn parse_nl_errors(buf: &[u8]) -> Vec<(u32, i32)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 20 <= buf.len() {
        let len = u32::from_ne_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]) as usize;
        if len < 20 || i + len > buf.len() {
            break;
        }
        let kind = u16::from_ne_bytes([buf[i + 4], buf[i + 5]]);
        let seq = u32::from_ne_bytes([buf[i + 8], buf[i + 9], buf[i + 10], buf[i + 11]]);
        if kind == NLMSG_ERROR {
            let raw_err = i32::from_ne_bytes([buf[i + 16], buf[i + 17], buf[i + 18], buf[i + 19]]);
            out.push((seq, -raw_err));
        }
        i += (len + 3) & !3;
    }
    out
}

/// Parses Linux `/proc/net/route` text into connected LAN `Ipv4Net` prefixes (skipping the default
/// route `0.0.0.0/0`, loopback, and `phai-vpn*` itself). Note: `/proc/net/route` prints IPv4 words
/// in host-endian hex (`0032A8C0` on little-endian is `192.168.50.0`).
pub fn parse_proc_net_route(text: &str) -> Vec<Ipv4Net> {
    let mut out = Vec::new();
    for line in text.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 8 {
            continue;
        }
        let iface = cols[0];
        if iface == "lo" || iface.starts_with("phai-vpn") {
            continue;
        }
        let Ok(dst_le) = u32::from_str_radix(cols[1], 16) else { continue };
        let Ok(gw_le) = u32::from_str_radix(cols[2], 16) else { continue };
        let Ok(mask_le) = u32::from_str_radix(cols[7], 16) else { continue };
        if mask_le == 0 || gw_le != 0 {
            continue;
        }
        let addr = dst_le.to_ne_bytes();
        let mask_be = u32::from_be_bytes(mask_le.to_ne_bytes());
        let prefix = mask_be.leading_ones() as u8;
        if prefix == 0 || prefix > 30 {
            continue;
        }
        let net = Ipv4Net { addr, prefix };
        if !out.contains(&net) {
            out.push(net);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netlink_messages_are_aligned_and_parse_proc_route() {
        let m1 = build_newlink_up_mtu(1, 7, 1420);
        let m2 = build_newaddr_ipv4(2, 7, Ipv4Net { addr: [10, 99, 0, 1], prefix: 24 });
        let m3 = build_newroute_ipv4(3, 7, Ipv4Net { addr: [192, 168, 60, 0], prefix: 24 });
        assert_eq!(m1.len() % 4, 0);
        assert_eq!(m2.len() % 4, 0);
        assert_eq!(m3.len() % 4, 0);
        assert_eq!(u32::from_ne_bytes(m1[0..4].try_into().unwrap()) as usize, m1.len());
        assert_eq!(u32::from_ne_bytes(m2[0..4].try_into().unwrap()) as usize, m2.len());
        assert_eq!(u32::from_ne_bytes(m3[0..4].try_into().unwrap()) as usize, m3.len());

        // Simulated NLMSG_ERROR ACK (errno = 0)
        let mut ack = vec![20u32.to_ne_bytes().to_vec(), NLMSG_ERROR.to_ne_bytes().to_vec()]
            .concat();
        ack.extend_from_slice(&0u16.to_ne_bytes());
        ack.extend_from_slice(&2u32.to_ne_bytes()); // seq = 2
        ack.extend_from_slice(&0u32.to_ne_bytes());
        ack.extend_from_slice(&0i32.to_ne_bytes()); // err = 0
        assert_eq!(parse_nl_errors(&ack), vec![(2, 0)]);

        let proc_sample = "\
Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT
eth0\t00000000\t0132A8C0\t0003\t0\t0\t0\t00000000\t0\t0\t0
eth0\t0032A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0
phai-vpn0\t0000630A\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0
";
        let lans = parse_proc_net_route(proc_sample);
        assert_eq!(lans, vec![Ipv4Net { addr: [192, 168, 50, 0], prefix: 24 }]);
        assert_eq!(default_gateway(proc_sample), Some(("eth0".into(), [192, 168, 50, 1])));
        assert_eq!(default_gateway("Iface\tDestination\n"), None, "no default route");
        let lans = connected_routes(proc_sample);
        assert_eq!(lans, vec![("eth0".to_string(), Ipv4Net { addr: [192, 168, 50, 0], prefix: 24 })]);
        let gw = default_gateway(proc_sample);
        let all = tunnel_routes(&[Ipv4Net { addr: [0, 0, 0, 0], prefix: 0 }]);
        let office = Ipv4Net { addr: [192, 168, 50, 0], prefix: 24 };
        // the server on the LAN the machine is on: that LAN's route already wins, nothing added
        assert_eq!(server_route([192, 168, 50, 1], &all, &lans, gw.clone()), Ok(None));
        assert_eq!(server_route([192, 168, 50, 1], &[office], &lans, gw.clone()), Ok(None), "as exact: the LAN's stays");
        // a tunnel route more exact than the LAN: the server on-link, through the LAN's interface
        let narrow = Ipv4Net { addr: [192, 168, 50, 0], prefix: 25 };
        assert_eq!(server_route([192, 168, 50, 1], &[narrow], &lans, gw.clone()), Ok(Some(("eth0".into(), None))));
        // the server elsewhere, everything through the tunnel: through the default gateway
        assert_eq!(server_route([203, 0, 113, 9], &all, &lans, gw.clone()), Ok(Some(("eth0".into(), Some([192, 168, 50, 1])))));
        assert_eq!(server_route([203, 0, 113, 9], &[office], &lans, gw.clone()), Ok(None), "not covered: nothing");
        assert!(server_route([203, 0, 113, 9], &all, &lans, None).is_err());
    }

    /// Every field where linux/rtnetlink.h puts it: a route is added, never replaced (EXCL); one
    /// through a gateway is of the universe's scope with RTA_GATEWAY; a removal is RTM_DELROUTE.
    #[test]
    fn routes_are_added_never_replaced() {
        let lan = Ipv4Net { addr: [192, 168, 60, 0], prefix: 24 };
        let m = build_newroute_ipv4(3, 7, lan);
        assert_eq!(u16::from_ne_bytes([m[4], m[5]]), RTM_NEWROUTE);
        let flags = u16::from_ne_bytes([m[6], m[7]]);
        assert_eq!(flags & NLM_F_REPLACE, 0, "never REPLACE");
        assert_ne!(flags & NLM_F_EXCL, 0);
        assert_eq!(u32::from_ne_bytes(m[8..12].try_into().unwrap()), 3, "seq");
        // rtmsg at 16: family, dst_len, src_len, tos, table, protocol, scope, type
        assert_eq!(&m[16..24], &[AF_INET, 24, 0, 0, RT_TABLE_MAIN, RTPROT_STATIC, RT_SCOPE_LINK, RTN_UNICAST]);
        // RTA_DST at 28 (8-byte attribute), then RTA_OIF
        assert_eq!(&m[28..36], &[8, 0, RTA_DST as u8, 0, 192, 168, 60, 0]);
        assert_eq!(&m[36..44], &[8, 0, RTA_OIF as u8, 0, 7, 0, 0, 0]);
        let ep = Ipv4Net { addr: [203, 0, 113, 9], prefix: 32 };
        let g = build_route_ipv4(4, true, 2, ep, Some([192, 168, 1, 1]));
        assert_eq!(g[22], RT_SCOPE_UNIVERSE);
        assert_eq!(&g[36..44], &[8, 0, RTA_GATEWAY as u8, 0, 192, 168, 1, 1]);
        let d = build_route_ipv4(5, false, 2, ep, Some([192, 168, 1, 1]));
        assert_eq!(u16::from_ne_bytes([d[4], d[5]]), RTM_DELROUTE);
        assert_eq!(u16::from_ne_bytes([d[6], d[7]]) & (NLM_F_CREATE | NLM_F_REPLACE), 0);
        // the default route itself is never sent: everything is its two halves
        let all = tunnel_routes(&[Ipv4Net { addr: [0, 0, 0, 0], prefix: 0 }, lan, lan]);
        assert_eq!(all, vec![Ipv4Net { addr: [0, 0, 0, 0], prefix: 1 }, Ipv4Net { addr: [128, 0, 0, 0], prefix: 1 }, lan]);
    }
}
