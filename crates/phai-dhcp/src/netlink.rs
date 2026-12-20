//! rtnetlink messages (RFC 3549 2.3.3; the layouts of linux/netlink.h, linux/rtnetlink.h and
//! linux/if_addr.h) that set an interface's address and routes, as bytes. `net` sends them.

use crate::Route;
use std::net::Ipv4Addr;

pub const RTM_NEWLINK: u16 = 16;
pub const RTM_NEWADDR: u16 = 20;
pub const RTM_DELADDR: u16 = 21;
pub const RTM_NEWROUTE: u16 = 24;
pub const RTM_DELROUTE: u16 = 25;
pub const NLMSG_ERROR: u16 = 2;

pub const NLM_F_REQUEST: u16 = 0x1;
pub const NLM_F_ACK: u16 = 0x4;
pub const NLM_F_REPLACE: u16 = 0x100;
pub const NLM_F_CREATE: u16 = 0x400;

const AF_INET: u8 = 2;
const IFA_ADDRESS: u16 = 1;
const IFA_LOCAL: u16 = 2;
const IFA_BROADCAST: u16 = 4;
const IFA_CACHEINFO: u16 = 6;
const RTA_DST: u16 = 1;
const RTA_OIF: u16 = 4;
const RTA_GATEWAY: u16 = 5;
const RTA_PRIORITY: u16 = 6;
const RTA_PREFSRC: u16 = 7;
const RT_TABLE_MAIN: u8 = 254;
/// RTPROT_DHCP: routes this program added, so `ip route` shows "proto dhcp".
const RTPROT_DHCP: u8 = 16;
const RT_SCOPE_UNIVERSE: u8 = 0;
const RT_SCOPE_LINK: u8 = 253;
const RTN_UNICAST: u8 = 1;
const IFF_UP: u32 = 0x1;

fn attr(b: &mut Vec<u8>, kind: u16, data: &[u8]) {
    let len = 4 + data.len();
    b.extend_from_slice(&(len as u16).to_ne_bytes());
    b.extend_from_slice(&kind.to_ne_bytes());
    b.extend_from_slice(data);
    while !b.len().is_multiple_of(4) {
        b.push(0); // RTA_ALIGN
    }
}

fn header(kind: u16, flags: u16, seq: u32, body: Vec<u8>) -> Vec<u8> {
    let mut b = Vec::with_capacity(16 + body.len());
    b.extend_from_slice(&((16 + body.len()) as u32).to_ne_bytes());
    b.extend_from_slice(&kind.to_ne_bytes());
    b.extend_from_slice(&(flags | NLM_F_REQUEST | NLM_F_ACK).to_ne_bytes());
    b.extend_from_slice(&seq.to_ne_bytes());
    b.extend_from_slice(&0u32.to_ne_bytes()); // to the kernel
    b.extend_from_slice(&body);
    b
}

/// Brings the interface up (RTM_NEWLINK with IFF_UP in both flags and change; struct ifinfomsg).
pub fn link_up(seq: u32, index: u32) -> Vec<u8> {
    let mut b = vec![0u8, 0]; // family AF_UNSPEC, pad
    b.extend_from_slice(&0u16.to_ne_bytes()); // type
    b.extend_from_slice(&(index as i32).to_ne_bytes());
    b.extend_from_slice(&IFF_UP.to_ne_bytes());
    b.extend_from_slice(&IFF_UP.to_ne_bytes());
    header(RTM_NEWLINK, 0, seq, b)
}

/// Adds (or replaces) `addr/prefix` on the interface with the lease's lifetimes (struct
/// ifaddrmsg, IFA_CACHEINFO), so the kernel itself takes it off if this program is gone when the
/// lease ends.
pub fn add_addr(seq: u32, index: u32, addr: Ipv4Addr, prefix: u8, brd: Ipv4Addr, valid: u32) -> Vec<u8> {
    let mut b = ifaddrmsg(index, prefix);
    attr(&mut b, IFA_LOCAL, &addr.octets());
    attr(&mut b, IFA_ADDRESS, &addr.octets());
    attr(&mut b, IFA_BROADCAST, &brd.octets());
    let mut ci = Vec::new();
    ci.extend_from_slice(&valid.to_ne_bytes()); // ifa_prefered
    ci.extend_from_slice(&valid.to_ne_bytes()); // ifa_valid
    ci.extend_from_slice(&0u32.to_ne_bytes());
    ci.extend_from_slice(&0u32.to_ne_bytes());
    attr(&mut b, IFA_CACHEINFO, &ci);
    header(RTM_NEWADDR, NLM_F_CREATE | NLM_F_REPLACE, seq, b)
}

pub fn del_addr(seq: u32, index: u32, addr: Ipv4Addr, prefix: u8) -> Vec<u8> {
    let mut b = ifaddrmsg(index, prefix);
    attr(&mut b, IFA_LOCAL, &addr.octets());
    attr(&mut b, IFA_ADDRESS, &addr.octets());
    header(RTM_DELADDR, 0, seq, b)
}

fn ifaddrmsg(index: u32, prefix: u8) -> Vec<u8> {
    let mut b = vec![AF_INET, prefix, 0, RT_SCOPE_UNIVERSE];
    b.extend_from_slice(&index.to_ne_bytes());
    b
}

/// A route (struct rtmsg) through `gw`, or on the link when `gw` is 0.0.0.0, from `src`.
pub fn route(seq: u32, add: bool, index: u32, r: Route, src: Ipv4Addr, metric: u32) -> Vec<u8> {
    let (dst, len, gw) = r;
    let on_link = gw.is_unspecified();
    let mut b = vec![
        AF_INET,
        len,
        0,
        0,
        RT_TABLE_MAIN,
        RTPROT_DHCP,
        if on_link { RT_SCOPE_LINK } else { RT_SCOPE_UNIVERSE },
        RTN_UNICAST,
    ];
    b.extend_from_slice(&0u32.to_ne_bytes());
    if len > 0 {
        attr(&mut b, RTA_DST, &dst.octets());
    }
    if !on_link {
        attr(&mut b, RTA_GATEWAY, &gw.octets());
    }
    attr(&mut b, RTA_OIF, &index.to_ne_bytes());
    attr(&mut b, RTA_PRIORITY, &metric.to_ne_bytes());
    if add {
        attr(&mut b, RTA_PREFSRC, &src.octets());
    }
    let (kind, flags) = if add { (RTM_NEWROUTE, NLM_F_CREATE | NLM_F_REPLACE) } else { (RTM_DELROUTE, 0) };
    header(kind, flags, seq, b)
}

/// The kernel's answer to a request: Ok for an ACK (an NLMSG_ERROR of 0), Err(errno) otherwise.
/// None when `b` holds no answer to `seq`.
pub fn ack(b: &[u8], seq: u32) -> Option<Result<(), i32>> {
    let mut i = 0;
    while i + 16 <= b.len() {
        let len = u32::from_ne_bytes(b[i..i + 4].try_into().ok()?) as usize;
        let kind = u16::from_ne_bytes(b[i + 4..i + 6].try_into().ok()?);
        let s = u32::from_ne_bytes(b[i + 8..i + 12].try_into().ok()?);
        if len < 16 {
            return None;
        }
        if kind == NLMSG_ERROR && s == seq && i + 20 <= b.len() {
            let e = i32::from_ne_bytes(b[i + 16..i + 20].try_into().ok()?);
            // wrapping_neg: an answer of i32::MIN (no errno is) must not overflow.
            return Some(if e == 0 { Ok(()) } else { Err(e.wrapping_neg()) });
        }
        i += (len + 3) & !3;
    }
    None
}

#[cfg(test)]
mod ack_tests {
    use super::*;

    fn error_message(seq: u32, e: i32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&36u32.to_ne_bytes());
        b.extend_from_slice(&NLMSG_ERROR.to_ne_bytes());
        b.extend_from_slice(&0u16.to_ne_bytes());
        b.extend_from_slice(&seq.to_ne_bytes());
        b.extend_from_slice(&0u32.to_ne_bytes());
        b.extend_from_slice(&e.to_ne_bytes());
        b.resize(36, 0);
        b
    }

    #[test]
    fn ack_answers_and_an_odd_error_does_not_overflow() {
        assert_eq!(ack(&error_message(7, 0), 7), Some(Ok(())));
        assert_eq!(ack(&error_message(7, -17), 7), Some(Err(17)));
        assert_eq!(ack(&error_message(7, i32::MIN), 7), Some(Err(i32::MIN)));
        assert_eq!(ack(&error_message(8, -1), 7), None);
    }
}
