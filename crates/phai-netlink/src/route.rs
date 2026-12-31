//! The kernel's side of `NETLINK_ROUTE`, for what Phai's programs use (rtnetlink(7)): `RTM_NEWLINK` /
//! `RTM_GETLINK` (IFF_UP and the MTU only), `RTM_NEWADDR` / `RTM_DELADDR` / `RTM_GETADDR` (`IFA_LOCAL`,
//! `IFA_ADDRESS`, `IFA_BROADCAST`, `IFA_LABEL`, `IFA_CACHEINFO`, `IFA_FLAGS`), `RTM_NEWROUTE` / `RTM_DELROUTE` /
//! `RTM_GETROUTE` (`RTA_DST`, `RTA_GATEWAY`, `RTA_OIF`, `RTA_PRIORITY`, `RTA_PREFSRC`, `RTA_TABLE`).
//!
//! # The stack's side: [`Stack`]
//!
//! The IP stack (phai-ip, in the kernel) keeps the links, addresses and routes; this module only reads and
//! writes messages. It asks the stack through [`Stack`]: the i-th link, address or route in a stable order
//! (for dumps, which go on across many reads), changes, and a generation number that moves on every change
//! (a dump that saw it move is marked `NLM_F_DUMP_INTR`, as netlink(7) says, and the reader asks again).
//! Taking addresses off when their `IFA_CACHEINFO` lifetime ends is the stack's (on its timer wheel); the
//! lifetimes reach it in [`Address::preferred`] / [`Address::valid`], seconds from now, [`FOREVER`] for none.
//!
//! # What a socket does with what it is sent
//!
//! - Every message is read with its length distrusted ([`crate::Messages`]); a length smaller than a header
//!   or past the buffer is answered `EINVAL` and nothing after it is read. Attributes are checked whole
//!   ([`crate::check_attrs`]): one shorter than its header, past its area, or nested deeper than
//!   [`crate::MAX_NEST`] is `EINVAL`.
//! - Messages without `NLM_F_REQUEST` and netlink's own types (below 16) are ignored; a type not in the list
//!   above is `EOPNOTSUPP`; a change (NEW/DEL) from a sender without `CAP_NET_ADMIN` is `EPERM`.
//! - `RTM_GETROUTE` with no dump asks the way to one address ([`way`]): `ENETUNREACH` where there is none. By a source, a card it
//!   came in by, or another table than the main one: `EOPNOTSUPP`, since the stack goes by none of them.
//! - An error is an `NLMSG_ERROR` with the errno and the request's header (`NLM_F_CAPPED`); a request with
//!   `NLM_F_ACK` that worked gets an `NLMSG_ERROR` of 0.
//! - A dump is not made at once: the socket keeps where it is and writes the next messages when the program
//!   reads, as many whole ones as its buffer holds, then `NLMSG_DONE` (netlink(7): the reader reads again until
//!   it sees DONE). So a dump of a million routes costs no memory here, and the work of a whole dump is one
//!   pass. One dump at a time per socket: a second while one is running is `EBUSY`.
//! - At most [`MAX_QUEUED`] answers wait to be read; past that the answers are dropped and the next read is
//!   `ENOBUFS`, as a full netlink socket's is (netlink(7)), the requests themselves still being done.

use crate::client::*;
use crate::*;
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// No lifetime (INFINITY_LIFE_TIME): an address that stays until it is taken off.
pub const FOREVER: u32 = u32::MAX;
/// IFA_F_PERMANENT: an address with no lifetime.
pub const IFA_F_PERMANENT: u32 = 0x80;
/// The longest interface name with its NUL (IFNAMSIZ).
pub const IFNAMSIZ: usize = 16;
/// Answers that may wait to be read before the socket overflows.
pub const MAX_QUEUED: usize = 256;

/// An address of either family, as bytes in network order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Ip {
    V4([u8; 4]),
    V6([u8; 16]),
}

impl Ip {
    pub fn family(&self) -> u8 {
        match self {
            Ip::V4(_) => AF_INET,
            Ip::V6(_) => AF_INET6,
        }
    }
    pub fn bytes(&self) -> &[u8] {
        match self {
            Ip::V4(b) => b,
            Ip::V6(b) => b,
        }
    }
    /// The address `data` holds for `family`: its length must be the family's.
    pub fn from(family: u8, data: &[u8]) -> Option<Ip> {
        match family {
            AF_INET => Some(Ip::V4(data.try_into().ok()?)),
            AF_INET6 => Some(Ip::V6(data.try_into().ok()?)),
            _ => None,
        }
    }
    /// The family's zero address.
    pub fn zero(family: u8) -> Option<Ip> {
        match family {
            AF_INET => Some(Ip::V4([0; 4])),
            AF_INET6 => Some(Ip::V6([0; 16])),
            _ => None,
        }
    }
    pub fn is_zero(&self) -> bool {
        self.bytes().iter().all(|&b| b == 0)
    }
    /// Whether no bit after the first `len` is set (a route's destination must be its network).
    pub fn is_prefix(&self, len: u8) -> bool {
        let len = len as usize;
        self.bytes().iter().enumerate().all(|(i, &b)| {
            let keep = len.saturating_sub(i * 8).min(8);
            let mask = if keep == 0 { 0 } else { 0xffu8 << (8 - keep) };
            b & !mask == 0
        })
    }
}

fn max_prefix(family: u8) -> u8 {
    if family == AF_INET6 { 128 } else { 32 }
}

/// A network interface as a dump shows it (`struct ifinfomsg` and its attributes).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Link {
    /// ifindex, never 0.
    pub index: u32,
    /// The name without NUL, at most 15 bytes (a longer one is cut).
    pub name: Vec<u8>,
    /// ARPHRD_* (1 Ethernet, 772 loopback).
    pub kind: u16,
    /// IFF_* (IFF_UP, IFF_RUNNING, IFF_LOWER_UP...).
    pub flags: u32,
    pub mtu: u32,
    pub mac: Option<[u8; 6]>,
    pub broadcast: Option<[u8; 6]>,
    /// IF_OPER_* (6 up, 2 down, 0 unknown).
    pub operstate: u8,
}

/// What an `RTM_NEWLINK` asks to change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct LinkChange {
    pub up: Option<bool>,
    pub mtu: Option<u32>,
}

/// An address on an interface (`struct ifaddrmsg` and its attributes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub index: u32,
    pub prefix: u8,
    /// RT_SCOPE_*.
    pub scope: u8,
    /// IFA_F_* (IFA_FLAGS when given, ifa_flags otherwise).
    pub flags: u32,
    /// IFA_LOCAL: the interface's own address.
    pub local: Ip,
    /// IFA_ADDRESS: the peer on a point-to-point link, the same as `local` otherwise.
    pub peer: Ip,
    pub broadcast: Option<Ip>,
    /// IFA_LABEL without NUL.
    pub label: Option<Vec<u8>>,
    /// IFA_CACHEINFO's lifetimes, seconds from now; [`FOREVER`] for none.
    pub preferred: u32,
    pub valid: u32,
    /// IFA_CACHEINFO's stamps in hundredths of a second since boot (dumps only).
    pub created: u32,
    pub updated: u32,
}

impl Address {
    pub fn family(&self) -> u8 {
        self.local.family()
    }
}

/// A route (`struct rtmsg` and its attributes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub family: u8,
    /// The destination's network (all zero for a default route) and its prefix length.
    pub dst: Ip,
    pub dst_len: u8,
    /// RT_TABLE_* (RTA_TABLE when given); a NEW with none is put in the main table.
    pub table: u32,
    /// RTPROT_*.
    pub protocol: u8,
    /// RT_SCOPE_*.
    pub scope: u8,
    /// RTN_*.
    pub kind: u8,
    pub gateway: Option<Ip>,
    pub oif: Option<u32>,
    pub priority: u32,
    pub prefsrc: Option<Ip>,
}

/// How a NEW request may meet what is there already (NLM_F_CREATE, NLM_F_REPLACE, NLM_F_EXCL,
/// NLM_F_APPEND): the stack answers `EEXIST` or `ENOENT` by them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Create {
    pub create: bool,
    pub replace: bool,
    pub excl: bool,
    pub append: bool,
}

impl Create {
    pub fn from_flags(f: u16) -> Create {
        Create {
            create: f & NLM_F_CREATE != 0,
            replace: f & NLM_F_REPLACE != 0,
            excl: f & NLM_F_EXCL != 0,
            append: f & NLM_F_APPEND != 0,
        }
    }
}

/// What the IP stack gives this module. Errors are positive errno numbers (ENODEV for an ifindex it does not
/// know, EEXIST / ENOENT by [`Create`], EADDRNOTAVAIL for an address not there, ESRCH for a route not there).
/// The i-th getters are in an order that stays while nothing changes, and should cost O(1) or O(log n): a dump
/// calls them once per item.
pub trait Stack {
    /// A number that moves on every change of links, addresses or routes.
    fn generation(&self) -> u64;
    fn link(&self, i: usize) -> Option<Link>;
    fn link_by_index(&self, index: u32) -> Option<Link>;
    fn set_link(&mut self, index: u32, change: LinkChange) -> Result<(), i32>;
    fn address(&self, i: usize) -> Option<Address>;
    fn add_address(&mut self, a: &Address, how: Create) -> Result<(), i32>;
    /// Takes off the address with this interface, family, `local` and prefix.
    fn del_address(&mut self, a: &Address) -> Result<(), i32>;
    fn route(&self, i: usize) -> Option<Route>;
    fn add_route(&mut self, r: &Route, how: Create) -> Result<(), i32>;
    /// Takes off the route with this table, destination and prefix; gateway, oif and priority must match
    /// when they are given (`gateway`/`oif` Some, `priority` not 0).
    fn del_route(&mut self, r: &Route) -> Result<(), i32>;
}

/// One `AF_NETLINK` / `NETLINK_ROUTE` socket.
pub struct Socket {
    /// The socket's port id (nl_pid), written in the answers it is sent.
    pub pid: u32,
    queue: VecDeque<Vec<u8>>,
    overrun: bool,
    dump: Option<Dump>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Link,
    Address,
    Route,
}

#[derive(Clone, Copy, Debug)]
struct Dump {
    what: What,
    family: u8,
    seq: u32,
    next: usize,
    generation: u64,
    done: bool,
}

/// What a read gives: whole messages, or the start of one that did not fit (it is then dropped, as a
/// datagram is: MSG_TRUNC).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Received {
    pub bytes: Vec<u8>,
    pub truncated: bool,
}

impl Socket {
    pub fn new(pid: u32) -> Self {
        Socket { pid, queue: VecDeque::new(), overrun: false, dump: None }
    }

    /// Whether a read would give something now (for poll).
    pub fn readable(&self) -> bool {
        self.overrun || !self.queue.is_empty() || self.dump.is_some()
    }

    /// Reads the requests of one `sendmsg` and does them. `admin`: the sender has CAP_NET_ADMIN. The whole
    /// buffer is always taken (its errors are answers, not the call's). Where a message's length is none, the rest cannot
    /// be read, and nobody is known to answer: it is passed over in silence (Linux 6.18, seen).
    pub fn send(&mut self, stack: &mut dyn Stack, buf: &[u8], admin: bool) -> usize {
        for m in Messages::new(buf).map_while(Result::ok) {
            self.request(stack, m, admin);
        }
        buf.len()
    }

    fn request(&mut self, stack: &mut dyn Stack, m: Message<'_>, admin: bool) {
        let h = m.header;
        if h.flags & NLM_F_REQUEST == 0 {
            return;
        }
        let r = match h.kind {
            // Netlink's own ask for nothing: done, and said so to who asks for an ACK (Linux 6.18, seen).
            0..NLMSG_MIN_TYPE => Ok(()),
            RTM_GETLINK | RTM_GETADDR | RTM_GETROUTE if h.flags & NLM_F_DUMP == NLM_F_DUMP => self.start_dump(stack, m),
            RTM_GETLINK => self.get_link(stack, m),
            RTM_GETROUTE => self.get_route(stack, m),
            RTM_GETADDR => Err(EOPNOTSUPP),
            RTM_NEWLINK | RTM_SETLINK | RTM_NEWADDR | RTM_DELADDR | RTM_NEWROUTE | RTM_DELROUTE if !admin => Err(EPERM),
            RTM_NEWLINK | RTM_SETLINK => new_link(stack, m),
            RTM_NEWADDR | RTM_DELADDR => parse_address(m).and_then(|a| {
                if h.kind == RTM_NEWADDR {
                    stack.add_address(&a, Create::from_flags(h.flags))
                } else {
                    stack.del_address(&a)
                }
            }),
            RTM_NEWROUTE | RTM_DELROUTE => parse_route(m).and_then(|r| {
                if h.kind == RTM_NEWROUTE {
                    stack.add_route(&r, Create::from_flags(h.flags))
                } else {
                    stack.del_route(&r)
                }
            }),
            _ => Err(EOPNOTSUPP),
        };
        match r {
            Err(e) => self.error(h, e),
            Ok(()) if h.flags & NLM_F_ACK != 0 => self.error(h, 0),
            Ok(()) => {}
        }
    }

    fn start_dump(&mut self, stack: &dyn Stack, m: Message<'_>) -> Result<(), i32> {
        if self.dump.is_some() {
            return Err(EBUSY);
        }
        let family = m.payload.first().copied().unwrap_or(AF_UNSPEC);
        let what = match m.header.kind {
            RTM_GETLINK => What::Link,
            RTM_GETADDR => What::Address,
            _ => What::Route,
        };
        self.dump = Some(Dump { what, family, seq: m.header.seq, next: 0, generation: stack.generation(), done: false });
        Ok(()) // a dump ends with NLMSG_DONE, never an ACK
    }

    fn get_link(&mut self, stack: &dyn Stack, m: Message<'_>) -> Result<(), i32> {
        let index = find_link(stack, m, EINVAL)?;
        let link = stack.link_by_index(index).ok_or(ENODEV)?;
        let mut w = Writer::new();
        write_link(&mut w, &link, 0, m.header.seq, self.pid);
        self.queue_msg(w.into_bytes());
        Ok(())
    }

    fn get_route(&mut self, stack: &dyn Stack, m: Message<'_>) -> Result<(), i32> {
        let p = m.payload;
        if p.len() < 12 {
            return Err(EINVAL);
        }
        let (family, dst_len) = (p[0], p[1]);
        if family != AF_INET && family != AF_INET6 {
            return Err(EAFNOSUPPORT);
        }
        if p[2] != 0 || dst_len != 0 && dst_len != max_prefix(family) {
            return Err(EINVAL);
        }
        let asked = u32::from_ne_bytes([p[8], p[9], p[10], p[11]]);
        check_attrs(&p[12..])?;
        let (mut dst, mut oif) = (None, None);
        for a in Attrs::new(&p[12..]).flatten() {
            match a.kind {
                RTA_DST => dst = Some(Ip::from(family, a.data).ok_or(EINVAL)?),
                RTA_OIF => oif = Some(a.u32().ok_or(EINVAL)?).filter(|&o| o != 0),
                RTA_SRC | RTA_IIF => return Err(EOPNOTSUPP),
                RTA_TABLE if a.u32().ok_or(EINVAL)? != RT_TABLE_MAIN as u32 => return Err(EOPNOTSUPP),
                _ => {}
            }
        }
        if oif.is_some_and(|o| stack.link_by_index(o).is_none()) {
            return Err(ENODEV);
        }
        let entry = asked & RTM_F_FIB_MATCH != 0;
        let r = way(stack, dst.ok_or(EINVAL)?, oif, entry).ok_or(ENETUNREACH)?;
        let mut w = Writer::new();
        write_a_route(&mut w, &r, if entry { 0 } else { RTM_F_CLONED }, 0, m.header.seq, self.pid);
        self.queue_msg(w.into_bytes());
        Ok(())
    }

    fn error(&mut self, h: Header, errno: i32) {
        let mut w = Writer::new();
        w.begin(NLMSG_ERROR, NLM_F_CAPPED, h.seq, self.pid);
        w.push(&errno.wrapping_neg().to_ne_bytes());
        let mut hb = Vec::with_capacity(HDR_LEN);
        h.write(&mut hb);
        w.push(&hb);
        self.queue_msg(w.into_bytes());
    }

    fn queue_msg(&mut self, b: Vec<u8>) {
        // One there is no memory for is lost, and the reader told so, as one past the bound.
        if self.queue.len() >= MAX_QUEUED || self.queue.try_reserve(1).is_err() {
            self.overrun = true;
        } else {
            self.queue.push_back(b);
        }
    }

    /// What [`Socket::recv`] would give now, left where it is (MSG_PEEK): `ip` looks so for an error in the middle of a flush. An
    /// overrun is told once, by whichever comes first, as on Linux.
    pub fn peek(&mut self, stack: &dyn Stack, max: usize) -> Result<Received, i32> {
        if self.overrun {
            self.overrun = false;
            return Err(ENOBUFS);
        }
        // the answers waiting that fit (the first cut when not even it does); none waiting: the dump's next part, from a copy of where it is
        if self.queue.is_empty() {
            let at = self.dump;
            let r = self.recv(stack, max);
            self.dump = at;
            return r;
        }
        let mut out = Vec::new();
        for m in &self.queue {
            if out.len() + m.len() > max {
                break;
            }
            if out.try_reserve(m.len()).is_err() {
                if out.is_empty() {
                    return Err(ENOBUFS);
                }
                break;
            }
            out.extend_from_slice(m);
        }
        if out.is_empty() {
            let m = &self.queue[0];
            let n = m.len().min(max);
            if out.try_reserve(n).is_err() {
                return Err(ENOBUFS);
            }
            out.extend_from_slice(&m[..n]);
            return Ok(Received { bytes: out, truncated: true });
        }
        Ok(Received { bytes: out, truncated: false })
    }

    /// One `recvmsg` with a buffer of `max` bytes: the waiting answers that fit, or else the next part of the
    /// dump. Err(EAGAIN) when there is nothing, Err(ENOBUFS) once after answers were dropped.
    pub fn recv(&mut self, stack: &dyn Stack, max: usize) -> Result<Received, i32> {
        if self.overrun {
            self.overrun = false;
            return Err(ENOBUFS);
        }
        // Room for each message before it is taken: without memory for more, what there is goes now and the rest stays.
        let mut out = Vec::new();
        if !self.queue.is_empty() {
            while let Some(m) = self.queue.front() {
                if out.len() + m.len() > max {
                    break;
                }
                if out.try_reserve(m.len()).is_err() {
                    if out.is_empty() {
                        return Err(ENOBUFS);
                    }
                    break;
                }
                out.extend_from_slice(m);
                self.queue.pop_front();
            }
            if self.queue.is_empty() {
                // The room of the most it ever held goes too.
                self.queue = VecDeque::new();
            }
            if out.is_empty() {
                let mut m = self.queue.pop_front().unwrap_or_default();
                m.truncate(max);
                return Ok(Received { bytes: m, truncated: true });
            }
            return Ok(Received { bytes: out, truncated: false });
        }
        let Some(mut d) = self.dump else { return Err(EAGAIN) };
        let intr = stack.generation() != d.generation;
        let flags = NLM_F_MULTI | if intr { NLM_F_DUMP_INTR } else { 0 };
        let mut truncated = false;
        while !d.done {
            let mut w = Writer::new();
            let item = match d.what {
                What::Link => stack.link(d.next).map(|l| write_link(&mut w, &l, flags, d.seq, self.pid)),
                What::Address => stack.address(d.next).map(|a| {
                    if d.family == AF_UNSPEC || d.family == a.family() {
                        write_address(&mut w, &a, flags, d.seq, self.pid);
                    }
                }),
                What::Route => stack.route(d.next).map(|r| {
                    if d.family == AF_UNSPEC || d.family == r.family {
                        write_route(&mut w, &r, flags, d.seq, self.pid);
                    }
                }),
            };
            if item.is_none() {
                d.done = true;
                break;
            }
            let m = w.into_bytes();
            if out.len() + m.len() > max {
                if out.is_empty() {
                    // Not even one fits: its start is given and it is lost, as a datagram that did not fit.
                    out.extend_from_slice(&m[..max]);
                    truncated = true;
                    d.next += 1;
                }
                break;
            }
            if out.try_reserve(m.len()).is_err() {
                if out.is_empty() {
                    return Err(ENOBUFS);
                }
                break;
            }
            out.extend_from_slice(&m);
            d.next += 1;
        }
        if d.done && !truncated {
            let mut w = Writer::new();
            w.begin(NLMSG_DONE, flags, d.seq, self.pid);
            w.push(&0i32.to_ne_bytes());
            let done = w.into_bytes();
            if out.len() + done.len() <= max && out.try_reserve(done.len()).is_ok() {
                out.extend_from_slice(&done);
                self.dump = None;
                return Ok(Received { bytes: out, truncated });
            }
            if out.is_empty() {
                self.dump = None;
                out.extend_from_slice(&done[..max]);
                return Ok(Received { bytes: out, truncated: true });
            }
        }
        self.dump = Some(d);
        Ok(Received { bytes: out, truncated })
    }
}

/// Whether `a` and `b` agree in their first `len` bits.
fn same_net(a: &Ip, b: &Ip, len: u8) -> bool {
    a.family() == b.family()
        && a.bytes().iter().zip(b.bytes()).enumerate().all(|(i, (x, y))| {
            let keep = (len as usize).saturating_sub(i * 8).min(8) as u32;
            (x ^ y) & !0xffu8.checked_shr(keep).unwrap_or(0) == 0
        })
}

/// The way to `dst`, by `oif` alone where one is given: this machine's own addresses first, then the entry of the longest prefix and
/// of those the lowest metric (RFC 1812 5.2.4.3), with the address a program that names none would send from. `entry`: the table's
/// entry as it stands there. Goes over the table once.
pub fn way(stack: &dyn Stack, dst: Ip, oif: Option<u32>, entry: bool) -> Option<Route> {
    let family = dst.family();
    let addresses = || (0..).map_while(|i| stack.address(i)).filter(|a| a.family() == family);
    let to = |kind, scope, index, gateway, prefsrc| Route {
        family,
        dst,
        dst_len: max_prefix(family),
        table: if kind == RTN_UNICAST { RT_TABLE_MAIN } else { RT_TABLE_LOCAL } as u32,
        protocol: 0,
        scope,
        kind,
        gateway,
        oif: Some(index),
        priority: 0,
        prefsrc,
    };
    let loops = |index| stack.link_by_index(index).is_some_and(|l| l.flags & IFF_LOOPBACK != 0);
    // All of 127.0.0.0/8 is this machine, not its one address alone (RFC 1122 3.2.1.3).
    if let Some(a) = addresses().find(|a| a.local == dst || family == AF_INET && same_net(&a.local, &dst, a.prefix) && loops(a.index)) {
        let lo = (0..).map_while(|i| stack.link(i)).find(|l| l.flags & IFF_LOOPBACK != 0).map_or(a.index, |l| l.index);
        return Some(to(RTN_LOCAL, RT_SCOPE_HOST, lo, None, Some(if a.local == dst { dst } else { a.local })));
    }
    if let Some(a) = addresses().find(|a| a.broadcast == Some(dst) && oif.is_none_or(|o| o == a.index)) {
        return Some(to(RTN_BROADCAST, RT_SCOPE_LINK, a.index, None, Some(a.local)));
    }
    let best = (0..)
        .map_while(|i| stack.route(i))
        .filter(|r| r.family == family && r.table == RT_TABLE_MAIN as u32 && (oif.is_none() || r.oif == oif) && same_net(&r.dst, &dst, r.dst_len))
        // The first of equals: the one the table names first.
        .reduce(|a, b| if (b.dst_len, core::cmp::Reverse(b.priority)) > (a.dst_len, core::cmp::Reverse(a.priority)) { b } else { a })?;
    if entry {
        return Some(best);
    }
    let index = best.oif?;
    // On that card: in the next hop's own network, else of the destination's scope, else any.
    let hop = best.gateway.unwrap_or(dst);
    let near = matches!(dst, Ip::V6([0xfe, b, ..]) if b & 0xc0 == 0x80);
    let from = best.prefsrc.or_else(|| {
        let fit = |a: &Address| ((a.scope == RT_SCOPE_LINK) == near, same_net(&a.local, &hop, a.prefix));
        addresses().filter(|a| a.index == index).reduce(|a, b| if fit(&b) > fit(&a) { b } else { a }).map(|a| a.local)
    });
    Some(to(RTN_UNICAST, RT_SCOPE_UNIVERSE, index, best.gateway, from))
}

/// The ifindex a link request names: ifi_index, or IFLA_IFNAME when it is 0; with neither, the error `nameless`.
fn find_link(stack: &dyn Stack, m: Message<'_>, nameless: i32) -> Result<u32, i32> {
    let p = m.payload;
    if p.len() < 16 {
        return Err(EINVAL);
    }
    check_attrs(&p[16..])?;
    let index = i32::from_ne_bytes(p[4..8].try_into().map_err(|_| EINVAL)?);
    if index < 0 {
        return Err(EINVAL);
    }
    if index > 0 {
        return Ok(index as u32);
    }
    let name = Attrs::new(&p[16..]).flatten().find(|a| a.kind == IFLA_IFNAME).ok_or(nameless)?;
    let name = strip_nul(name.data);
    if name.is_empty() || name.len() >= IFNAMSIZ {
        return Err(EINVAL);
    }
    let mut i = 0;
    while let Some(l) = stack.link(i) {
        if l.name == name {
            return Ok(l.index);
        }
        i += 1;
    }
    Err(ENODEV)
}

fn strip_nul(b: &[u8]) -> &[u8] {
    match b.iter().position(|&c| c == 0) {
        Some(n) => &b[..n],
        None => b,
    }
}

fn new_link(stack: &mut dyn Stack, m: Message<'_>) -> Result<(), i32> {
    // With nothing named, RTM_SETLINK has nothing to set; RTM_NEWLINK looks for a link and finds none (as Linux).
    let index = find_link(stack, m, if m.header.kind == RTM_SETLINK { EINVAL } else { ENODEV })?;
    let p = m.payload;
    let flags = u32::from_ne_bytes(p[8..12].try_into().map_err(|_| EINVAL)?);
    let change = u32::from_ne_bytes(p[12..16].try_into().map_err(|_| EINVAL)?);
    let Some(link) = stack.link_by_index(index) else {
        // Making a link (a bridge, a VLAN) is not something Phai's programs ask.
        return Err(if m.header.flags & NLM_F_CREATE != 0 { EOPNOTSUPP } else { ENODEV });
    };
    // Only IFF_UP may change; other bits in the mask must already be as asked.
    if (flags ^ link.flags) & change & !IFF_UP != 0 {
        return Err(EOPNOTSUPP);
    }
    let mut c = LinkChange::default();
    if change & IFF_UP != 0 {
        c.up = Some(flags & IFF_UP != 0);
    }
    for a in Attrs::new(&p[16..]).flatten() {
        if a.kind == IFLA_MTU {
            let mtu = a.u32().ok_or(EINVAL)?;
            if mtu == 0 {
                return Err(EINVAL);
            }
            c.mtu = Some(mtu);
        }
    }
    if c == LinkChange::default() {
        return Ok(());
    }
    stack.set_link(index, c)
}

/// Reads an RTM_NEWADDR or RTM_DELADDR.
pub fn parse_address(m: Message<'_>) -> Result<Address, i32> {
    let p = m.payload;
    if p.len() < 8 {
        return Err(EINVAL);
    }
    let (family, prefix, flags8, scope) = (p[0], p[1], p[2], p[3]);
    let index = u32::from_ne_bytes(p[4..8].try_into().map_err(|_| EINVAL)?);
    if family != AF_INET && family != AF_INET6 {
        return Err(EAFNOSUPPORT);
    }
    if prefix > max_prefix(family) {
        return Err(EINVAL);
    }
    if index == 0 {
        return Err(ENODEV);
    }
    let area = &p[8..];
    check_attrs(area)?;
    let (mut local, mut peer, mut broadcast, mut label) = (None, None, None, None);
    let (mut preferred, mut valid, mut flags) = (FOREVER, FOREVER, flags8 as u32);
    for a in Attrs::new(area).flatten() {
        match a.kind {
            IFA_LOCAL => local = Some(Ip::from(family, a.data).ok_or(EINVAL)?),
            IFA_ADDRESS => peer = Some(Ip::from(family, a.data).ok_or(EINVAL)?),
            IFA_BROADCAST => {
                if family != AF_INET {
                    return Err(EINVAL);
                }
                broadcast = Some(Ip::from(family, a.data).ok_or(EINVAL)?);
            }
            IFA_LABEL => {
                let l = strip_nul(a.data);
                if l.len() >= IFNAMSIZ {
                    return Err(EINVAL);
                }
                label = Some(l.to_vec());
            }
            IFA_CACHEINFO => {
                if a.data.len() != 16 {
                    return Err(EINVAL);
                }
                preferred = u32::from_ne_bytes(a.data[0..4].try_into().map_err(|_| EINVAL)?);
                valid = u32::from_ne_bytes(a.data[4..8].try_into().map_err(|_| EINVAL)?);
            }
            IFA_FLAGS => flags = a.u32().ok_or(EINVAL)?,
            _ => {} // unknown attributes are passed over, as rtnetlink(7)'s older kernels do
        }
    }
    let (local, peer) = match (local, peer) {
        (Some(l), Some(p)) => (l, p),
        (Some(l), None) | (None, Some(l)) => (l, l),
        (None, None) => return Err(EINVAL),
    };
    if valid == 0 || preferred > valid {
        return Err(EINVAL);
    }
    if valid == FOREVER {
        flags |= IFA_F_PERMANENT;
    } else {
        flags &= !IFA_F_PERMANENT;
    }
    Ok(Address { index, prefix, scope, flags, local, peer, broadcast, label, preferred, valid, created: 0, updated: 0 })
}

/// Reads an RTM_NEWROUTE or RTM_DELROUTE.
pub fn parse_route(m: Message<'_>) -> Result<Route, i32> {
    let p = m.payload;
    if p.len() < 12 {
        return Err(EINVAL);
    }
    let (family, dst_len, src_len, tos, table8, protocol, scope, kind) = (p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7]);
    if family != AF_INET && family != AF_INET6 {
        return Err(EAFNOSUPPORT);
    }
    if dst_len > max_prefix(family) || src_len > max_prefix(family) {
        return Err(EINVAL);
    }
    if src_len != 0 || tos != 0 {
        return Err(EOPNOTSUPP); // routing by source or type of service: not used by Phai's programs
    }
    let new = m.header.kind == RTM_NEWROUTE;
    if new && kind != RTN_UNICAST && kind != RTN_UNSPEC {
        return Err(EOPNOTSUPP); // blackhole, unreachable, local, multicast...
    }
    let area = &p[12..];
    check_attrs(area)?;
    let mut r = Route {
        family,
        dst: Ip::zero(family).ok_or(EAFNOSUPPORT)?,
        dst_len,
        table: table8 as u32,
        protocol,
        scope,
        kind: if new { RTN_UNICAST } else { kind },
        gateway: None,
        oif: None,
        priority: 0,
        prefsrc: None,
    };
    let mut has_dst = false;
    for a in Attrs::new(area).flatten() {
        match a.kind {
            RTA_DST => {
                r.dst = Ip::from(family, a.data).ok_or(EINVAL)?;
                has_dst = true;
            }
            RTA_SRC => return Err(EOPNOTSUPP),
            RTA_GATEWAY => r.gateway = Some(Ip::from(family, a.data).ok_or(EINVAL)?),
            RTA_OIF => r.oif = Some(a.u32().ok_or(EINVAL)?),
            RTA_PRIORITY => r.priority = a.u32().ok_or(EINVAL)?,
            RTA_PREFSRC => r.prefsrc = Some(Ip::from(family, a.data).ok_or(EINVAL)?),
            RTA_TABLE => r.table = a.u32().ok_or(EINVAL)?,
            _ => {}
        }
    }
    if dst_len > 0 && !has_dst {
        return Err(EINVAL);
    }
    if !r.dst.is_prefix(dst_len) {
        return Err(EINVAL);
    }
    if r.oif == Some(0) {
        return Err(ENODEV);
    }
    if r.table == RT_TABLE_UNSPEC as u32 && new {
        r.table = RT_TABLE_MAIN as u32;
    }
    if new && r.gateway.is_none() && r.oif.is_none() {
        return Err(EINVAL); // no way out
    }
    Ok(r)
}

/// Writes an RTM_NEWLINK for `l`.
pub fn write_link(w: &mut Writer, l: &Link, flags: u16, seq: u32, pid: u32) {
    w.begin(RTM_NEWLINK, flags, seq, pid);
    let mut b = [0u8; 16];
    b[2..4].copy_from_slice(&l.kind.to_ne_bytes());
    b[4..8].copy_from_slice(&(l.index as i32).to_ne_bytes());
    b[8..12].copy_from_slice(&l.flags.to_ne_bytes());
    w.push(&b); // ifi_change 0
    let mut name = [0u8; IFNAMSIZ];
    let n = l.name.len().min(IFNAMSIZ - 1);
    name[..n].copy_from_slice(&l.name[..n]);
    w.attr(IFLA_IFNAME, &name[..n + 1]);
    w.attr(IFLA_MTU, &l.mtu.to_ne_bytes());
    w.attr(IFLA_OPERSTATE, &[l.operstate]);
    if let Some(m) = l.mac {
        w.attr(IFLA_ADDRESS, &m);
    }
    if let Some(m) = l.broadcast {
        w.attr(IFLA_BROADCAST, &m);
    }
    w.end();
}

/// Writes an RTM_NEWADDR for `a`.
pub fn write_address(w: &mut Writer, a: &Address, flags: u16, seq: u32, pid: u32) {
    w.begin(RTM_NEWADDR, flags, seq, pid);
    w.push(&[a.family(), a.prefix, a.flags as u8, a.scope]);
    w.push(&a.index.to_ne_bytes());
    w.attr(IFA_ADDRESS, a.peer.bytes());
    if a.family() == AF_INET {
        w.attr(IFA_LOCAL, a.local.bytes());
        if let Some(b) = a.broadcast {
            w.attr(IFA_BROADCAST, b.bytes());
        }
    }
    if let Some(l) = &a.label {
        let mut name = [0u8; IFNAMSIZ];
        let n = l.len().min(IFNAMSIZ - 1);
        name[..n].copy_from_slice(&l[..n]);
        w.attr(IFA_LABEL, &name[..n + 1]);
    }
    let mut ci = [0u8; 16];
    ci[0..4].copy_from_slice(&a.preferred.to_ne_bytes());
    ci[4..8].copy_from_slice(&a.valid.to_ne_bytes());
    ci[8..12].copy_from_slice(&a.created.to_ne_bytes());
    ci[12..16].copy_from_slice(&a.updated.to_ne_bytes());
    w.attr(IFA_CACHEINFO, &ci);
    w.attr(IFA_FLAGS, &a.flags.to_ne_bytes());
    w.end();
}

/// Writes an RTM_NEWROUTE for `r`.
pub fn write_route(w: &mut Writer, r: &Route, flags: u16, seq: u32, pid: u32) {
    write_a_route(w, r, 0, flags, seq, pid);
}

/// The same with its rtm_flags.
fn write_a_route(w: &mut Writer, r: &Route, about: u32, flags: u16, seq: u32, pid: u32) {
    w.begin(RTM_NEWROUTE, flags, seq, pid);
    let table8 = if r.table < 256 { r.table as u8 } else { RT_TABLE_COMPAT };
    w.push(&[r.family, r.dst_len, 0, 0, table8, r.protocol, r.scope, r.kind]);
    w.push(&about.to_ne_bytes());
    w.attr(RTA_TABLE, &r.table.to_ne_bytes());
    if r.dst_len > 0 {
        w.attr(RTA_DST, r.dst.bytes());
    }
    if r.priority != 0 {
        w.attr(RTA_PRIORITY, &r.priority.to_ne_bytes());
    }
    if let Some(s) = r.prefsrc {
        w.attr(RTA_PREFSRC, s.bytes());
    }
    if let Some(g) = r.gateway {
        w.attr(RTA_GATEWAY, g.bytes());
    }
    if let Some(o) = r.oif {
        w.attr(RTA_OIF, &o.to_ne_bytes());
    }
    w.end();
}

/// Reads an RTM_NEWLINK as a dump gives it (for tests and Phai's programs reading dumps).
pub fn parse_link(m: Message<'_>) -> Result<Link, i32> {
    let p = m.payload;
    if p.len() < 16 {
        return Err(EINVAL);
    }
    check_attrs(&p[16..])?;
    let mut l = Link {
        kind: u16::from_ne_bytes([p[2], p[3]]),
        index: u32::from_ne_bytes(p[4..8].try_into().map_err(|_| EINVAL)?),
        flags: u32::from_ne_bytes(p[8..12].try_into().map_err(|_| EINVAL)?),
        ..Link::default()
    };
    for a in Attrs::new(&p[16..]).flatten() {
        match a.kind {
            IFLA_IFNAME => l.name = strip_nul(a.data).to_vec(),
            IFLA_MTU => l.mtu = a.u32().ok_or(EINVAL)?,
            IFLA_OPERSTATE => l.operstate = a.u8().ok_or(EINVAL)?,
            IFLA_ADDRESS => l.mac = a.data.try_into().ok(),
            IFLA_BROADCAST => l.broadcast = a.data.try_into().ok(),
            _ => {}
        }
    }
    Ok(l)
}

/// Reads an RTM_NEWADDR as a dump gives it, with its stamps.
pub fn parse_dumped_address(m: Message<'_>) -> Result<Address, i32> {
    let mut a = parse_address(m)?;
    a.flags = Attrs::new(&m.payload[8..])
        .flatten()
        .find(|x| x.kind == IFA_FLAGS)
        .and_then(|x| x.u32())
        .unwrap_or(m.payload[2] as u32);
    if let Some(ci) = Attrs::new(&m.payload[8..]).flatten().find(|x| x.kind == IFA_CACHEINFO) {
        a.created = u32::from_ne_bytes(ci.data[8..12].try_into().map_err(|_| EINVAL)?);
        a.updated = u32::from_ne_bytes(ci.data[12..16].try_into().map_err(|_| EINVAL)?);
    }
    Ok(a)
}
