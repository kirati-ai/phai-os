//! Pure-byte `NETLINK_ROUTE` message builders (`linux/netlink.h`, `linux/rtnetlink.h`,
//! `linux/if_addr.h`) and `/proc/net/route` reader, so `phai-vpn` configures `phai-vpn0`'s MTU,
//! UP flag, IPv4 address and routes directly with the kernel without `iproute2` or `wireguard-tools`.

use crate::conf::Ipv4Net;

pub const NETLINK_ROUTE: i32 = 0;

const NLMSG_ERROR: u16 = 2;
const RTM_NEWLINK: u16 = 16;
const RTM_NEWADDR: u16 = 20;
const RTM_NEWROUTE: u16 = 24;

const NLM_F_REQUEST: u16 = 0x0001;
const NLM_F_ACK: u16 = 0x0004;
const NLM_F_REPLACE: u16 = 0x0100;
const NLM_F_CREATE: u16 = 0x0400;

const AF_INET: u8 = 2;
const IFF_UP: u32 = 0x0001;
const IFLA_MTU: u16 = 4;

const IFA_ADDRESS: u16 = 1;
const IFA_LOCAL: u16 = 2;

const RT_TABLE_MAIN: u8 = 254;
const RTPROT_STATIC: u8 = 4;
const RT_SCOPE_LINK: u8 = 253;
const RTN_UNICAST: u8 = 1;
const RTA_DST: u16 = 1;
const RTA_OIF: u16 = 4;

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

/// `RTM_NEWROUTE` directing `dst` (`network/prefix`) out through `ifindex`.
pub fn build_newroute_ipv4(seq: u32, ifindex: u32, dst: Ipv4Net) -> Vec<u8> {
    // struct rtmsg (12 bytes)
    let mut body = Vec::with_capacity(28);
    body.push(AF_INET);
    body.push(dst.prefix);
    body.push(0); // rtm_src_len
    body.push(0); // rtm_tos
    body.push(RT_TABLE_MAIN);
    body.push(RTPROT_STATIC);
    body.push(RT_SCOPE_LINK);
    body.push(RTN_UNICAST);
    body.extend_from_slice(&0u32.to_ne_bytes()); // rtm_flags
    if dst.prefix > 0 {
        push_attr(&mut body, RTA_DST, &dst.network_addr());
    }
    push_attr(&mut body, RTA_OIF, &ifindex.to_ne_bytes());
    finish_nlmsg(
        RTM_NEWROUTE,
        NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_REPLACE,
        seq,
        &body,
    )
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
        let addr = dst_le.to_le_bytes();
        let mask_be = u32::from_be_bytes(mask_le.to_le_bytes());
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
    }
}
