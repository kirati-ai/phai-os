//! The requests a program sends to set an interface's address and routes, and the answer it reads: lifted
//! from phai-dhcp's `src/netlink.rs` (the client side; RFC 3549 2.3.3), `std::net` changed for `core::net` and
//! the constants taken from this crate. The bytes are phai-dhcp's to the byte (tests/phai-dhcp.rs), so
//! phai-dhcp can take this module in place of its own and there is one copy of the format.

use crate::*;
// What phai-dhcp's module names, so it can take this one in its place.
pub use crate::{NLM_F_ACK, NLM_F_CREATE, NLM_F_REPLACE, NLM_F_REQUEST, NLMSG_ERROR, RTM_DELADDR, RTM_DELROUTE, RTM_NEWADDR, RTM_NEWLINK, RTM_NEWROUTE};
use alloc::vec;
use alloc::vec::Vec;
use core::net::Ipv4Addr;

/// A route as phai-dhcp keeps it: destination, prefix length, gateway (0.0.0.0 for on the link).
pub type Route4 = (Ipv4Addr, u8, Ipv4Addr);

pub const IFA_ADDRESS: u16 = 1;
pub const IFA_LOCAL: u16 = 2;
pub const IFA_LABEL: u16 = 3;
pub const IFA_BROADCAST: u16 = 4;
pub const IFA_CACHEINFO: u16 = 6;
pub const IFA_FLAGS: u16 = 8;
pub const RTA_DST: u16 = 1;
pub const RTA_SRC: u16 = 2;
pub const RTA_IIF: u16 = 3;
pub const RTA_OIF: u16 = 4;
pub const RTA_GATEWAY: u16 = 5;
pub const RTA_PRIORITY: u16 = 6;
pub const RTA_PREFSRC: u16 = 7;
pub const RTA_TABLE: u16 = 15;
pub const IFLA_ADDRESS: u16 = 1;
pub const IFLA_BROADCAST: u16 = 2;
pub const IFLA_IFNAME: u16 = 3;
pub const IFLA_MTU: u16 = 4;
pub const IFLA_OPERSTATE: u16 = 16;
pub const RT_TABLE_UNSPEC: u8 = 0;
pub const RT_TABLE_COMPAT: u8 = 252;
pub const RT_TABLE_MAIN: u8 = 254;
pub const RT_TABLE_LOCAL: u8 = 255;
/// RTPROT_DHCP: routes phai-dhcp added, so `ip route` shows "proto dhcp".
pub const RTPROT_DHCP: u8 = 16;
pub const RTPROT_KERNEL: u8 = 2;
pub const RTPROT_BOOT: u8 = 3;
pub const RT_SCOPE_UNIVERSE: u8 = 0;
pub const RT_SCOPE_LINK: u8 = 253;
pub const RT_SCOPE_HOST: u8 = 254;
pub const RTN_UNSPEC: u8 = 0;
pub const RTN_UNICAST: u8 = 1;
pub const RTN_LOCAL: u8 = 2;
pub const RTN_BROADCAST: u8 = 3;
/// rtm_flags: one way that was asked for, no entry of the table; ask for the entry itself.
pub const RTM_F_CLONED: u32 = 0x200;
pub const RTM_F_FIB_MATCH: u32 = 0x2000;
pub const IFF_UP: u32 = 0x1;
pub const IFF_BROADCAST: u32 = 0x2;
pub const IFF_LOOPBACK: u32 = 0x8;
pub const IFF_POINTOPOINT: u32 = 0x10;
pub const IFF_RUNNING: u32 = 0x40;
pub const IFF_NOARP: u32 = 0x80;
pub const IFF_MULTICAST: u32 = 0x1000;
pub const IFF_LOWER_UP: u32 = 0x10000;

/// Lifted from phai-dhcp's `header`: a request (NLM_F_REQUEST and NLM_F_ACK always) to the kernel (pid 0).
pub fn request(kind: u16, flags: u16, seq: u32, body: Vec<u8>) -> Vec<u8> {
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
    request(RTM_NEWLINK, 0, seq, b)
}

/// Adds (or replaces) `addr/prefix` on the interface with the lease's lifetimes (struct ifaddrmsg,
/// IFA_CACHEINFO), so the kernel itself takes it off if the program is gone when the lease ends.
pub fn add_addr(seq: u32, index: u32, addr: Ipv4Addr, prefix: u8, brd: Ipv4Addr, valid: u32) -> Vec<u8> {
    let mut b = ifaddrmsg(index, prefix);
    push_attr(&mut b, IFA_LOCAL, &addr.octets());
    push_attr(&mut b, IFA_ADDRESS, &addr.octets());
    push_attr(&mut b, IFA_BROADCAST, &brd.octets());
    let mut ci = Vec::new();
    ci.extend_from_slice(&valid.to_ne_bytes()); // ifa_prefered
    ci.extend_from_slice(&valid.to_ne_bytes()); // ifa_valid
    ci.extend_from_slice(&0u32.to_ne_bytes());
    ci.extend_from_slice(&0u32.to_ne_bytes());
    push_attr(&mut b, IFA_CACHEINFO, &ci);
    request(RTM_NEWADDR, NLM_F_CREATE | NLM_F_REPLACE, seq, b)
}

pub fn del_addr(seq: u32, index: u32, addr: Ipv4Addr, prefix: u8) -> Vec<u8> {
    let mut b = ifaddrmsg(index, prefix);
    push_attr(&mut b, IFA_LOCAL, &addr.octets());
    push_attr(&mut b, IFA_ADDRESS, &addr.octets());
    request(RTM_DELADDR, 0, seq, b)
}

fn ifaddrmsg(index: u32, prefix: u8) -> Vec<u8> {
    let mut b = vec![AF_INET, prefix, 0, RT_SCOPE_UNIVERSE];
    b.extend_from_slice(&index.to_ne_bytes());
    b
}

/// A route (struct rtmsg) through `gw`, or on the link when `gw` is 0.0.0.0, from `src`.
pub fn route(seq: u32, add: bool, index: u32, r: Route4, src: Ipv4Addr, metric: u32) -> Vec<u8> {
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
        push_attr(&mut b, RTA_DST, &dst.octets());
    }
    if !on_link {
        push_attr(&mut b, RTA_GATEWAY, &gw.octets());
    }
    push_attr(&mut b, RTA_OIF, &index.to_ne_bytes());
    push_attr(&mut b, RTA_PRIORITY, &metric.to_ne_bytes());
    if add {
        push_attr(&mut b, RTA_PREFSRC, &src.octets());
    }
    let (kind, flags) = if add { (RTM_NEWROUTE, NLM_F_CREATE | NLM_F_REPLACE) } else { (RTM_DELROUTE, 0) };
    request(kind, flags, seq, b)
}

/// A dump request (`ip addr`, `ip route`, `ip link`): the GET type with NLM_F_DUMP and a `struct rtgenmsg`
/// naming the family (AF_UNSPEC for all).
pub fn dump(seq: u32, kind: u16, family: u8) -> Vec<u8> {
    let mut b = Vec::with_capacity(20);
    b.extend_from_slice(&20u32.to_ne_bytes());
    b.extend_from_slice(&kind.to_ne_bytes());
    b.extend_from_slice(&(NLM_F_REQUEST | NLM_F_DUMP).to_ne_bytes());
    b.extend_from_slice(&seq.to_ne_bytes());
    b.extend_from_slice(&0u32.to_ne_bytes());
    b.extend_from_slice(&[family, 0, 0, 0]);
    b
}

/// Lifted from phai-dhcp: the kernel's answer to a request: Ok for an ACK (an NLMSG_ERROR of 0), Err(errno)
/// otherwise. None when `b` holds no answer to `seq`.
pub fn ack(b: &[u8], seq: u32) -> Option<Result<(), i32>> {
    for m in Messages::new(b) {
        let m = m.ok()?;
        if m.header.kind == NLMSG_ERROR && m.header.seq == seq {
            let e = i32::from_ne_bytes(m.payload.get(..4)?.try_into().ok()?);
            return Some(if e == 0 { Ok(()) } else { Err(e.wrapping_neg()) });
        }
    }
    None
}
