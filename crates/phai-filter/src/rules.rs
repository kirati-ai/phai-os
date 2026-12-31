//! Rules, the packet as the filter sees it, the reference matcher that walks every rule, and the
//! compiled plan that does not (docs/kernel-filter.md sections 2 and 4).

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

/// A set holds at most this many rules (docs/kernel-filter.md 3); more is refused whole.
pub const MAX_RULES: usize = 10_000;
/// A destination port range this small or smaller is put in the plan port by port; a wider one is
/// looked at for every packet of its protocol (docs/kernel-filter.md 4).
pub const EXPAND_RANGE: u32 = 16;

pub const ICMP: u8 = 1;
pub const TCP: u8 = 6;
pub const UDP: u8 = 17;
pub const ICMPV6: u8 = 58;

/// Connection states as bits, for a rule's `ct` mask.
pub mod ct {
    pub const NEW: u8 = 1;
    pub const ESTABLISHED: u8 = 2;
    pub const RELATED: u8 = 4;
    pub const INVALID: u8 = 8;
    pub const ALL: u8 = 15;
}

/// TCP header flags (RFC 9293 3.1).
pub mod tcp {
    pub const FIN: u8 = 0x01;
    pub const SYN: u8 = 0x02;
    pub const RST: u8 = 0x04;
    pub const PSH: u8 = 0x08;
    pub const ACK: u8 = 0x10;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Dir {
    In,
    Out,
    /// Through this machine, from one of its networks to another ([`crate::Filter::forward`]). Such a rule names the interface it
    /// comes in by and nothing else; what no rule names is dropped.
    Forward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Family {
    V4,
    V6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    Accept,
    Drop,
    /// Dropped, and answered: a TCP RST, or ICMP / ICMPv6 port unreachable ([`crate::Filter::reject_reply`]).
    Reject,
    /// Forwarded, and sent on with this machine's own address (RFC 3022's NAPT) when it leaves by another interface.
    Masquerade,
}

/// An address and how many of its leading bits count. IPv4 addresses are the first 4 bytes, the rest zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Prefix {
    pub addr: [u8; 16],
    pub len: u8,
}

impl Prefix {
    pub fn v4(a: [u8; 4], len: u8) -> Prefix {
        let mut addr = [0u8; 16];
        addr[..4].copy_from_slice(&a);
        Prefix { addr, len }
    }
    pub fn v6(addr: [u8; 16], len: u8) -> Prefix {
        Prefix { addr, len }
    }
    pub fn contains(&self, a: &[u8; 16]) -> bool {
        let full = (self.len / 8) as usize;
        let rem = self.len % 8;
        if a[..full] != self.addr[..full] {
            return false;
        }
        rem == 0 || (a[full] ^ self.addr[full]) & (0xffu8 << (8 - rem)) == 0
    }
    /// No bit after `len` is set, and an IPv4 prefix has nothing after its 4 bytes.
    fn clean(&self, family: Family) -> bool {
        let max = if family == Family::V4 { 32 } else { 128 };
        if self.len > max {
            return false;
        }
        let width = if family == Family::V4 { 4 } else { 16 };
        if self.addr[width..].iter().any(|b| *b != 0) {
            return false;
        }
        (0..width).all(|i| {
            let bits = (self.len as usize).saturating_sub(i * 8).min(8);
            let mask = if bits == 0 { 0 } else { 0xffu8 << (8 - bits) };
            self.addr[i] & !mask == 0
        })
    }
}

/// A range of ports, both ends in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ports {
    pub lo: u16,
    pub hi: u16,
}

impl Ports {
    pub fn one(p: u16) -> Ports {
        Ports { lo: p, hi: p }
    }
    fn has(&self, p: u16) -> bool {
        self.lo <= p && p <= self.hi
    }
}

/// An interface name as the kernel keeps it: 1 to 15 bytes, padded with NUL to 16.
pub type IfName = [u8; 16];

/// The name, if it is one Linux would take (dev_valid_name's rules, as phai-fw's `iface_ok`).
pub fn ifname(name: &[u8]) -> Option<IfName> {
    if name.is_empty() || name.len() > 15 || name == b"." || name == b".." {
        return None;
    }
    if !name.iter().all(|b| b.is_ascii_alphanumeric() || b"-_.@".contains(b)) {
        return None;
    }
    let mut n = [0u8; 16];
    n[..name.len()].copy_from_slice(name);
    Some(n)
}

/// One rule: every condition given must hold; the first rule that holds decides.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Rule {
    pub dir: Dir,
    pub action: Action,
    pub family: Option<Family>,
    pub proto: Option<u8>,
    /// Any of these [`ct`] bits.
    pub ct: Option<u8>,
    /// IPv4's TTL or IPv6's hop limit, exactly.
    pub hop: Option<u8>,
    pub icmp_type: Option<u8>,
    pub icmp_code: Option<u8>,
    /// `(mask, value)`: the TCP flags under `mask` equal `value`.
    pub tcp_flags: Option<(u8, u8)>,
    pub src: Option<Prefix>,
    pub dst: Option<Prefix>,
    pub sport: Option<Ports>,
    pub dport: Option<Ports>,
    pub iface: Option<IfName>,
}

impl Rule {
    pub fn new(dir: Dir, action: Action) -> Rule {
        Rule {
            dir,
            action,
            family: None,
            proto: None,
            ct: None,
            hop: None,
            icmp_type: None,
            icmp_code: None,
            tcp_flags: None,
            src: None,
            dst: None,
            sport: None,
            dport: None,
            iface: None,
        }
    }

    /// Why the rule cannot be taken, if it cannot (docs/kernel-filter.md 3: what a rule may not say).
    pub fn check(&self) -> Result<(), &'static str> {
        if self.dir == Dir::Forward {
            if self.iface.is_none() || !matches!(self.action, Action::Accept | Action::Masquerade) {
                return Err("a forward rule names an interface, and accepts or masquerades");
            }
            if *self != (Rule { iface: self.iface, ..Rule::new(self.dir, self.action) }) {
                return Err("a forward rule names an interface and nothing else");
            }
        } else if self.action == Action::Masquerade {
            return Err("masquerade is for packets sent on");
        }
        if self.action == Action::Reject && self.dir != Dir::In {
            return Err("reject is for packets coming in");
        }
        for p in [self.src, self.dst].into_iter().flatten() {
            let Some(f) = self.family else { return Err("an address needs a family") };
            if !p.clean(f) {
                return Err("an address has bits after its prefix, or a prefix too long");
            }
        }
        if self.sport.is_some() || self.dport.is_some() {
            if !matches!(self.proto, Some(TCP) | Some(UDP)) {
                return Err("ports need protocol tcp or udp");
            }
            for r in [self.sport, self.dport].into_iter().flatten() {
                if r.lo > r.hi {
                    return Err("a port range ends before it starts");
                }
            }
        }
        if self.icmp_type.is_some() || self.icmp_code.is_some() {
            match (self.proto, self.family) {
                (Some(ICMP), None | Some(Family::V4)) | (Some(ICMPV6), None | Some(Family::V6)) => {}
                _ => return Err("an ICMP type or code needs protocol icmp (IPv4) or ipv6-icmp (IPv6)"),
            }
        }
        if let Some((mask, value)) = self.tcp_flags {
            if self.proto != Some(TCP) {
                return Err("TCP flags need protocol tcp");
            }
            if mask == 0 || value & !mask != 0 {
                return Err("TCP flags: an empty mask, or a value outside its mask");
            }
        }
        if let Some(c) = self.ct
            && (c == 0 || c & !ct::ALL != 0) {
                return Err("a connection state mask that is empty or has unknown bits");
            }
        if let Some(i) = self.iface {
            let len = i.iter().position(|b| *b == 0).unwrap_or(16);
            if i[len..].iter().any(|b| *b != 0) || ifname(&i[..len]) != Some(i) {
                return Err("an interface name Linux would not take");
            }
        }
        Ok(())
    }

    /// Does the rule hold for this packet in this connection state? The reference: every condition, in turn.
    pub fn matches(&self, p: &Packet, state: u8) -> bool {
        if self.dir != p.dir {
            return false;
        }
        if self.family.is_some_and(|f| f != p.family) || self.proto.is_some_and(|x| x != p.proto) {
            return false;
        }
        if self.ct.is_some_and(|m| m & state == 0) || self.hop.is_some_and(|h| h != p.hop) {
            return false;
        }
        if self.iface.is_some_and(|i| i != p.iface) {
            return false;
        }
        if self.src.is_some_and(|s| !s.contains(&p.src)) || self.dst.is_some_and(|d| !d.contains(&p.dst)) {
            return false;
        }
        if (self.sport.is_some() || self.dport.is_some())
            && (!p.has_ports || self.sport.is_some_and(|r| !r.has(p.sport)) || self.dport.is_some_and(|r| !r.has(p.dport))) {
                return false;
            }
        if (self.icmp_type.is_some() || self.icmp_code.is_some())
            && (!p.has_icmp || self.icmp_type.is_some_and(|t| t != p.icmp_type) || self.icmp_code.is_some_and(|c| c != p.icmp_code)) {
                return false;
            }
        if let Some((mask, value)) = self.tcp_flags
            && (p.proto != TCP || p.tcp_flags & mask != value) {
                return false;
            }
        true
    }
}

/// A whole set: what phai-fw gives the kernel in one write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleSet {
    pub rules: Vec<Rule>,
    /// What happens to a packet coming in that no rule took: Accept or Drop (never Reject).
    pub policy_in: Action,
    pub policy_out: Action,
}

impl RuleSet {
    /// What the kernel has before any set comes, and keeps when none does: nothing comes in but
    /// [`floor`]'s; everything goes out.
    pub fn closed() -> RuleSet {
        RuleSet { rules: Vec::new(), policy_in: Action::Drop, policy_out: Action::Accept }
    }

    pub fn check(&self) -> Result<(), (usize, &'static str)> {
        if self.rules.len() > MAX_RULES {
            return Err((self.rules.len(), "more rules than a set may hold"));
        }
        if [self.policy_in, self.policy_out].iter().any(|p| !matches!(p, Action::Accept | Action::Drop)) {
            return Err((self.rules.len(), "a policy is accept or drop"));
        }
        for (i, r) in self.rules.iter().enumerate() {
            r.check().map_err(|e| (i, e))?;
        }
        Ok(())
    }

    /// The reference matcher: the index of the first rule that holds, walking them all.
    pub fn walk(&self, p: &Packet, state: u8) -> Option<usize> {
        self.rules.iter().position(|r| r.matches(p, state))
    }

    pub fn policy(&self, dir: Dir) -> Action {
        match dir {
            Dir::In => self.policy_in,
            Dir::Out => self.policy_out,
            Dir::Forward => Action::Drop,
        }
    }
}

/// What the filter knows of one packet: read from its IP datagram by [`Packet::parse`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packet {
    pub dir: Dir,
    pub iface: IfName,
    pub family: Family,
    /// The transport protocol: IPv4's protocol, or IPv6's last next-header after the extension headers.
    pub proto: u8,
    pub src: [u8; 16],
    pub dst: [u8; 16],
    pub hop: u8,
    pub has_ports: bool,
    pub sport: u16,
    pub dport: u16,
    pub has_icmp: bool,
    pub icmp_type: u8,
    pub icmp_code: u8,
    /// ICMP echo's identifier (bytes 4-5 of the message), when it is an echo.
    pub icmp_id: u16,
    pub tcp_flags: u8,
    pub tcp_seq: u32,
    pub tcp_ack: u32,
    /// TCP's SEG.LEN (RFC 9293 3.4): the data, and one each for SYN and FIN.
    pub tcp_seg_len: u32,
    /// TCP's window field as sent (scaled by the connection's window scale, RFC 7323 2.2, except in a SYN).
    pub tcp_window: u16,
    /// The window scale option of a SYN (RFC 7323 2.2: at most 14), if it carried one.
    pub tcp_wscale: Option<u8>,
    /// Where the transport header starts in the datagram, and where the datagram ends.
    pub l4: usize,
    pub end: usize,
}

/// Why a datagram was not read (it is dropped and counted).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// Shorter than its headers say, or a header's own length is wrong.
    Short,
    /// Not version 4 or 6.
    Version,
    /// A piece of a fragmented datagram: the filter is given whole datagrams (after phai-ip's reassembly).
    Fragment,
    /// IPv6 extension headers more than 8 deep, or hop-by-hop not first (RFC 8200 4.1).
    Chain,
}

pub const MAX_EXT_HEADERS: usize = 8;

fn be16(b: &[u8], i: usize) -> u16 {
    u16::from_be_bytes([b[i], b[i + 1]])
}
fn be32(b: &[u8], i: usize) -> u32 {
    u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

impl Packet {
    /// A packet with nothing in it but its direction and family: tests and models fill in the rest.
    pub fn blank(dir: Dir, family: Family) -> Packet {
        Packet {
            dir,
            iface: [0; 16],
            family,
            proto: 0,
            src: [0; 16],
            dst: [0; 16],
            hop: 64,
            has_ports: false,
            sport: 0,
            dport: 0,
            has_icmp: false,
            icmp_type: 0,
            icmp_code: 0,
            icmp_id: 0,
            tcp_flags: 0,
            tcp_seq: 0,
            tcp_ack: 0,
            tcp_seg_len: 0,
            tcp_window: 0,
            tcp_wscale: None,
            l4: 0,
            end: 0,
        }
    }

    /// Reads an IP datagram (no link header). Every length is checked against the bytes given before it is used.
    pub fn parse(dir: Dir, iface: IfName, b: &[u8]) -> Result<Packet, Bad> {
        let v = b.first().ok_or(Bad::Short)? >> 4;
        let mut p;
        match v {
            4 => {
                if b.len() < 20 {
                    return Err(Bad::Short);
                }
                let ihl = (b[0] & 0x0f) as usize * 4;
                let total = be16(b, 2) as usize;
                if ihl < 20 || total < ihl || total > b.len() {
                    return Err(Bad::Short);
                }
                let frag = be16(b, 6);
                if frag & 0x2000 != 0 || frag & 0x1fff != 0 {
                    return Err(Bad::Fragment);
                }
                p = Packet::blank(dir, Family::V4);
                p.proto = b[9];
                p.hop = b[8];
                p.src[..4].copy_from_slice(&b[12..16]);
                p.dst[..4].copy_from_slice(&b[16..20]);
                p.l4 = ihl;
                p.end = total;
            }
            6 => {
                if b.len() < 40 {
                    return Err(Bad::Short);
                }
                let end = 40 + be16(b, 4) as usize;
                if end > b.len() {
                    return Err(Bad::Short);
                }
                p = Packet::blank(dir, Family::V6);
                p.hop = b[7];
                p.src.copy_from_slice(&b[8..24]);
                p.dst.copy_from_slice(&b[24..40]);
                let mut next = b[6];
                let mut at = 40;
                let mut depth = 0;
                loop {
                    let len = match next {
                        0 | 43 | 60 => {
                            if next == 0 && depth != 0 {
                                return Err(Bad::Chain);
                            }
                            if at + 2 > end {
                                return Err(Bad::Short);
                            }
                            (b[at + 1] as usize + 1) * 8
                        }
                        44 => {
                            if at + 8 > end {
                                return Err(Bad::Short);
                            }
                            let off = be16(b, at + 2);
                            if off & 0xfff9 != 0 {
                                // an offset or "more fragments": a piece, not a whole datagram
                                return Err(Bad::Fragment);
                            }
                            8
                        }
                        51 => {
                            if at + 2 > end {
                                return Err(Bad::Short);
                            }
                            (b[at + 1] as usize + 2) * 4
                        }
                        _ => break,
                    };
                    depth += 1;
                    if depth > MAX_EXT_HEADERS {
                        return Err(Bad::Chain);
                    }
                    if at + len > end {
                        return Err(Bad::Short);
                    }
                    next = b[at];
                    at += len;
                }
                p.proto = next;
                p.l4 = at;
                p.end = end;
            }
            _ => return Err(Bad::Version),
        }
        p.iface = iface;
        let l4 = &b[p.l4..p.end];
        match p.proto {
            TCP => {
                if l4.len() < 20 {
                    return Err(Bad::Short);
                }
                let doff = (l4[12] >> 4) as usize * 4;
                if doff < 20 || doff > l4.len() {
                    return Err(Bad::Short);
                }
                p.has_ports = true;
                p.sport = be16(l4, 0);
                p.dport = be16(l4, 2);
                p.tcp_seq = be32(l4, 4);
                p.tcp_ack = be32(l4, 8);
                p.tcp_flags = l4[13];
                let data = (l4.len() - doff) as u32;
                p.tcp_seg_len = data + (p.tcp_flags & tcp::SYN != 0) as u32 + (p.tcp_flags & tcp::FIN != 0) as u32;
                p.tcp_window = be16(l4, 14);
                if p.tcp_flags & tcp::SYN != 0 {
                    p.tcp_wscale = window_scale(&l4[20..doff]);
                }
            }
            UDP => {
                if l4.len() < 8 {
                    return Err(Bad::Short);
                }
                p.has_ports = true;
                p.sport = be16(l4, 0);
                p.dport = be16(l4, 2);
            }
            ICMP | ICMPV6 => {
                // ICMP in an IPv6 datagram or ICMPv6 in an IPv4 one is just another protocol number.
                let ours = (p.proto == ICMP) == (p.family == Family::V4);
                if ours {
                    if l4.len() < 8 {
                        return Err(Bad::Short);
                    }
                    p.has_icmp = true;
                    p.icmp_type = l4[0];
                    p.icmp_code = l4[1];
                    p.icmp_id = be16(l4, 4);
                }
            }
            _ => {}
        }
        Ok(p)
    }
}

fn family_index(f: Family) -> usize {
    if f == Family::V4 { 0 } else { 1 }
}

fn dir_index(d: Dir) -> usize {
    if d == Dir::In { 0 } else { 2 }
}

/// The ports' segment tree: node 1 is 0..=65535, node n's children are 2n and 2n+1, a leaf 16 levels down.
/// The nodes that cover `lo..=hi` exactly (at most 2 per level, 32 in all), each once.
fn cover(node: u32, nlo: u32, nhi: u32, lo: u32, hi: u32, out: &mut Vec<u32>) {
    if hi < nlo || nhi < lo {
        return;
    }
    if lo <= nlo && nhi <= hi {
        out.push(node);
        return;
    }
    let mid = (nlo + nhi) / 2;
    cover(node * 2, nlo, mid, lo, hi, out);
    cover(node * 2 + 1, mid + 1, nhi, lo, hi, out);
}

/// The 17 nodes from the root to the leaf of `port`.
fn path(port: u16, mut f: impl FnMut(u32)) {
    let (mut node, mut lo, mut hi) = (1u32, 0u32, 65535u32);
    let port = port as u32;
    loop {
        f(node);
        if lo == hi {
            return;
        }
        let mid = (lo + hi) / 2;
        if port <= mid {
            node *= 2;
            hi = mid;
        } else {
            node = node * 2 + 1;
            lo = mid + 1;
        }
    }
}

/// `a` with only its first `len` bits.
fn masked(a: &[u8; 16], len: u8) -> [u8; 16] {
    let mut m = [0u8; 16];
    for (i, b) in m.iter_mut().enumerate() {
        let bits = (len as usize).saturating_sub(i * 8).min(8);
        *b = if bits == 0 { 0 } else { a[i] & (0xffu8 << (8 - bits)) };
    }
    m
}

/// Where a rule can be found: one key of one kind of condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum K {
    /// Protocol and one destination port (a range of up to [`EXPAND_RANGE`], port by port), or ICMP type.
    Port(u8, u16),
    Src(u8, [u8; 16]),
    Dst(u8, [u8; 16]),
    /// Protocol and a node of the destination ports' tree.
    DRange(u8, u32),
    /// Protocol and a node of the source ports' tree.
    SRange(u8, u32),
    /// The exact conditions together, as one key: those of the [`Shape`], each with the packet's value
    /// (the state one bit of the rule's; the TCP flags under the shape's mask).
    Exact(X),
    /// A node of the destination ports' tree together with the exact conditions (rules alike in those and
    /// overlapping in ports are told apart by state, flags, interface...).
    DRangeX(u8, u32, X),
    SRangeX(u8, u32, X),
    Rest,
}

/// The exact conditions of a [`Shape`] with their values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct X {
    shape: Shape,
    proto: u8,
    iface: IfName,
    hop: u8,
    code: u8,
    state: u8,
    flags: u8,
}

/// One ports' tree: a node to the rules filed there.
type Tree = BTreeMap<u32, Vec<u32>>;

/// Shapes a bucket combines with port ranges, at most: each costs 17 lookups a tree per packet.
const MAX_RANGE_SHAPES: usize = 4;

/// Which exact conditions a rule has: protocol, interface, hop limit, ICMP code, one state bit, TCP flags
/// (with their mask).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Shape {
    has: u8,
    flags_mask: u8,
}

const S_PROTO: u8 = 1;
const S_IFACE: u8 = 2;
const S_HOP: u8 = 4;
const S_CODE: u8 = 8;
const S_STATE: u8 = 16;
const S_FLAGS: u8 = 32;

/// Shapes a bucket looks up for a packet, at most: one lookup each, so a set with more shapes files the
/// rules of the rarer ones under their other conditions.
const MAX_SHAPES: usize = 16;

impl Shape {
    fn of(r: &Rule) -> Shape {
        let mut has = 0;
        let mut flags_mask = 0;
        if r.proto.is_some() {
            has |= S_PROTO;
        }
        if r.iface.is_some() {
            has |= S_IFACE;
        }
        if r.hop.is_some() {
            has |= S_HOP;
        }
        if r.icmp_code.is_some() {
            has |= S_CODE;
        }
        if r.ct.is_some_and(|m| m != ct::ALL) {
            has |= S_STATE;
        }
        if let Some((m, _)) = r.tcp_flags {
            has |= S_FLAGS;
            flags_mask = m;
        }
        Shape { has, flags_mask }
    }

    /// The rule's keys of this shape: one per state bit it takes.
    fn rule_keys(self, r: &Rule) -> Vec<X> {
        let bits: Vec<u8> = match r.ct.filter(|_| self.has & S_STATE != 0) {
            Some(m) => (0..4).map(|b| 1u8 << b).filter(|b| m & b != 0).collect(),
            None => alloc::vec![0],
        };
        bits.into_iter()
            .map(|st| X {
                shape: self,
                proto: r.proto.unwrap_or(0),
                iface: r.iface.unwrap_or([0; 16]),
                hop: r.hop.unwrap_or(0),
                code: r.icmp_code.unwrap_or(0),
                state: st,
                flags: r.tcp_flags.map_or(0, |(_, v)| v),
            })
            .collect()
    }

    /// The packet's key of this shape, if a rule of it could hold for the packet at all.
    fn packet_key(self, p: &Packet, state: u8) -> Option<X> {
        if self.has & S_CODE != 0 && !p.has_icmp || self.has & S_FLAGS != 0 && p.proto != TCP {
            return None;
        }
        let on = |bit: u8, v: u8| if self.has & bit != 0 { v } else { 0 };
        Some(X {
            shape: self,
            proto: on(S_PROTO, p.proto),
            iface: if self.has & S_IFACE != 0 { p.iface } else { [0; 16] },
            hop: on(S_HOP, p.hop),
            code: on(S_CODE, p.icmp_code),
            state: on(S_STATE, state),
            flags: on(S_FLAGS, p.tcp_flags & self.flags_mask),
        })
    }
}

/// One more in `v`; None: no memory for it.
fn add<T>(v: &mut Vec<T>, x: T) -> Option<()> {
    v.try_reserve(1).ok()?;
    v.push(x);
    Some(())
}

/// The list of what `it` gives; None: no memory for it.
fn list<T>(it: impl Iterator<Item = T>) -> Option<Vec<T>> {
    let mut v = Vec::new();
    for x in it {
        add(&mut v, x)?;
    }
    Some(v)
}

/// The kinds a rule could be filed under, each with its keys; None: no memory for them.
fn kinds(r: &Rule) -> Option<Vec<Vec<K>>> {
    let mut out = Vec::new();
    let mut nodes = Vec::new();
    let shape = Shape::of(r);
    let xs = if shape.has != 0 { shape.rule_keys(r) } else { Vec::new() };
    match r.proto {
        Some(p @ (TCP | UDP)) => {
            if let Some(d) = r.dport {
                if (d.hi.saturating_sub(d.lo) as u32) < EXPAND_RANGE {
                    out.push(list((d.lo..=d.hi).map(|k| K::Port(p, k)))?);
                }
                nodes.clear();
                cover(1, 0, 65535, d.lo as u32, d.hi as u32, &mut nodes);
                // with the exact conditions first: on a tie the combined key is the one that tells rules apart
                if !xs.is_empty() {
                    out.push(list(nodes.iter().flat_map(|n| xs.iter().map(move |x| K::DRangeX(p, *n, *x))))?);
                }
                out.push(list(nodes.iter().map(|n| K::DRange(p, *n)))?);
            }
            if let Some(sp) = r.sport {
                nodes.clear();
                cover(1, 0, 65535, sp.lo as u32, sp.hi as u32, &mut nodes);
                if !xs.is_empty() {
                    out.push(list(nodes.iter().flat_map(|n| xs.iter().map(move |x| K::SRangeX(p, *n, *x))))?);
                }
                out.push(list(nodes.iter().map(|n| K::SRange(p, *n)))?);
            }
        }
        Some(p @ (ICMP | ICMPV6)) => {
            if let Some(t) = r.icmp_type {
                out.push(alloc::vec![K::Port(p, t as u16)]);
            }
        }
        _ => {}
    }
    if let Some(s) = r.src.filter(|s| s.len > 0) {
        out.push(alloc::vec![K::Src(s.len, masked(&s.addr, s.len))]);
    }
    if let Some(s) = r.dst.filter(|s| s.len > 0) {
        out.push(alloc::vec![K::Dst(s.len, masked(&s.addr, s.len))]);
    }
    if !xs.is_empty() || shape.has != 0 {
        out.push(xs.iter().map(|x| K::Exact(*x)).collect());
    }
    out.push(alloc::vec![K::Rest]);
    Some(out)
}

/// What one key costs in the maps, no less: a node of a map is at worst half empty.
const KEY_COST: usize = 4 * (size_of::<K>() + size_of::<Vec<u32>>());

/// One direction and family of a set: every rule filed under exactly one kind of its conditions, the kind
/// where it meets the fewest other rules (two passes: count, then choose), so rules alike in one condition
/// (the same /8, the same interface) are found by another where they differ. A packet looks up each kind
/// once (each prefix length present, the 17 nodes of each ports' tree) and merges what it finds by index.
#[derive(Clone, Debug, Default)]
struct Bucket {
    map: BTreeMap<K, Vec<u32>>,
    src_lens: Vec<u8>,
    dst_lens: Vec<u8>,
    drange_protos: Vec<u8>,
    srange_protos: Vec<u8>,
    shapes: Vec<Shape>,
    drangex: Vec<(u8, Shape)>,
    srangex: Vec<(u8, Shape)>,
    /// The ports' trees, one per (0 destination / 1 source, protocol, exact conditions): small keys, so the
    /// 17 lookups of a path stay in few cache lines.
    trees: BTreeMap<(u8, u8, Option<X>), Tree>,
}

/// Lists of candidates merged at a time.
const INLINE_LISTS: usize = 48;

/// The search for the first rule that holds, over sorted lists of candidates: merged as many at a time as there is room for
/// on the stack, each round looking no further than the best of the rounds before. No packet takes memory here.
struct Scan<'a, 'b> {
    set: &'b RuleSet,
    p: &'b Packet,
    state: u8,
    lists: [&'a [u32]; INLINE_LISTS],
    n: usize,
    best: Option<usize>,
    looked: usize,
}

impl<'a> Scan<'a, '_> {
    fn add(&mut self, l: &'a [u32]) {
        if l.is_empty() {
            return;
        }
        if self.n == INLINE_LISTS {
            self.look();
        }
        self.lists[self.n] = l;
        self.n += 1;
    }

    fn look(&mut self) {
        let lists = &mut self.lists[..core::mem::take(&mut self.n)];
        loop {
            // the smallest index at the head of the lists; each list is used up from its front
            let mut next: Option<(usize, u32)> = None;
            for (l, list) in lists.iter().enumerate() {
                if let Some(&x) = list.first()
                    && next.is_none_or(|(_, y)| x < y)
                {
                    next = Some((l, x));
                }
            }
            let Some((l, i)) = next.filter(|(_, i)| self.best.is_none_or(|b| (*i as usize) < b)) else { return };
            lists[l] = &lists[l][1..];
            self.looked += 1;
            if self.set.rules[i as usize].matches(self.p, self.state) {
                self.best = Some(i as usize);
                return;
            }
        }
    }
}

/// A set compiled into four buckets (direction × family). A packet looks only at the rules that could hold
/// for it, in their order.
#[derive(Clone, Debug)]
pub struct Plan {
    /// Always four, in a piece of their own: a plan is handed on by many calls, and would fill a kernel's stack.
    buckets: Vec<Bucket>,
}

fn add_once(v: &mut Vec<u8>, x: u8) {
    if let Err(at) = v.binary_search(&x) {
        v.insert(at, x);
    }
}

impl Plan {
    /// Every list is built in rule order, so each stays sorted. Space: at most 32 entries per rule per
    /// family (a range's cover in a tree), never the square of anything.
    pub fn compile(set: &RuleSet) -> Plan {
        Plan::compile_within(set, &mut |_| true).expect("memory")
    }

    /// As `compile`, asking `may` before each rule whether that many bytes more can be had; None: they cannot.
    pub fn compile_within(set: &RuleSet, may: &mut dyn FnMut(usize) -> bool) -> Option<Plan> {
        let mut plan = Plan { buckets: Vec::new() };
        plan.buckets.try_reserve_exact(4).ok()?;
        plan.buckets.resize_with(4, Bucket::default);
        let fams = |r: &Rule| -> &'static [Family] {
            match r.family {
                Some(Family::V4) => &[Family::V4],
                Some(Family::V6) => &[Family::V6],
                None => &[Family::V4, Family::V6],
            }
        };
        // pass 1: how many rules each key would hold if every rule were filed under every kind it has
        let mut count: [BTreeMap<K, u32>; 4] = Default::default();
        let mut shape_count: [BTreeMap<Shape, u32>; 4] = Default::default();
        let mut range_shape_count: [BTreeMap<Shape, u32>; 4] = Default::default();
        for r in set.rules.iter().filter(|r| r.dir != Dir::Forward) {
            // Made here and again in pass 2: all of them kept would be more than the plan itself.
            let ks = kinds(r)?;
            if !may(ks.iter().map(Vec::len).sum::<usize>() * fams(r).len() * KEY_COST) {
                return None;
            }
            for f in fams(r) {
                let at = dir_index(r.dir) + family_index(*f);
                for k in ks.iter().flatten() {
                    *count[at].entry(*k).or_insert(0) += 1;
                }
                *shape_count[at].entry(Shape::of(r)).or_insert(0) += 1;
                if r.dport.is_some() || r.sport.is_some() {
                    *range_shape_count[at].entry(Shape::of(r)).or_insert(0) += 1;
                }
            }
        }
        // the commonest shapes only, so a packet makes at most MAX_SHAPES lookups of them
        let commonest = |m: &BTreeMap<Shape, u32>, most: usize| {
            let mut v: Vec<(u32, Shape)> = list(m.iter().map(|(s, n)| (*n, *s)))?;
            // No two are the same; the sort that keeps their order would ask for memory.
            v.sort_unstable_by(|a, b| b.cmp(a));
            let mut keep: Vec<Shape> = v.iter().take(most).map(|(_, s)| *s).collect();
            keep.sort_unstable();
            Some(keep)
        };
        let allowed: Vec<Vec<Shape>> = shape_count.iter().map(|m| commonest(m, MAX_SHAPES)).collect::<Option<_>>()?;
        let allowed_range: Vec<Vec<Shape>> = range_shape_count.iter().map(|m| commonest(m, MAX_RANGE_SHAPES)).collect::<Option<_>>()?;
        // pass 2: each rule under the kind whose fullest key is emptiest (ties: the order of `kinds`)
        for (i, r) in set.rules.iter().enumerate().filter(|(_, r)| r.dir != Dir::Forward) {
            let ks = kinds(r)?;
            for f in fams(r) {
                let at = dir_index(r.dir) + family_index(*f);
                let c = &count[at];
                let best = ks
                    .iter()
                    .filter(|keys| match keys.first() {
                        Some(K::Exact(x)) => allowed[at].binary_search(&x.shape).is_ok(),
                        Some(K::DRangeX(_, _, x) | K::SRangeX(_, _, x)) => allowed_range[at].binary_search(&x.shape).is_ok(),
                        _ => true,
                    })
                    .min_by_key(|keys| keys.iter().map(|k| c[k]).max().unwrap_or(0)).expect("Rest is always there");
                if !may(best.len() * KEY_COST) {
                    return None;
                }
                let b = &mut plan.buckets[at];
                for k in best {
                    let tree = match *k {
                        K::DRange(p, n) => Some((0, p, None, n)),
                        K::SRange(p, n) => Some((1, p, None, n)),
                        K::DRangeX(p, n, x) => Some((0, p, Some(x), n)),
                        K::SRangeX(p, n, x) => Some((1, p, Some(x), n)),
                        _ => None,
                    };
                    let there = match tree {
                        Some((w, p, x, n)) => b.trees.entry((w, p, x)).or_default().entry(n).or_default(),
                        None => b.map.entry(*k).or_default(),
                    };
                    add(there, i as u32)?;
                    match *k {
                        K::Src(len, _) => add_once(&mut b.src_lens, len),
                        K::Dst(len, _) => add_once(&mut b.dst_lens, len),
                        K::DRange(p, _) => add_once(&mut b.drange_protos, p),
                        K::SRange(p, _) => add_once(&mut b.srange_protos, p),
                        K::Exact(x) => {
                            if let Err(at) = b.shapes.binary_search(&x.shape) {
                                b.shapes.insert(at, x.shape);
                            }
                        }
                        K::DRangeX(p, _, x) => {
                            if let Err(at) = b.drangex.binary_search(&(p, x.shape)) {
                                b.drangex.insert(at, (p, x.shape));
                            }
                        }
                        K::SRangeX(p, _, x) => {
                            if let Err(at) = b.srangex.binary_search(&(p, x.shape)) {
                                b.srangex.insert(at, (p, x.shape));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        Some(plan)
    }

    /// The first rule of `set` (the set this plan was compiled from) that holds: the same answer as
    /// [`RuleSet::walk`], looking only at the candidates.
    pub fn first_match(&self, set: &RuleSet, p: &Packet, state: u8) -> Option<usize> {
        self.first_match_counting(set, p, state).0
    }

    /// [`Plan::first_match`], and how many rules it looked at.
    pub fn first_match_counting<'a>(&'a self, set: &RuleSet, p: &Packet, state: u8) -> (Option<usize>, usize) {
        let b = &self.buckets[dir_index(p.dir) + family_index(p.family)];
        let mut scan = Scan { set, p, state, lists: [&[]; INLINE_LISTS], n: 0, best: None, looked: 0 };
        let mut push = |l: Option<&'a Vec<u32>>| {
            if let Some(l) = l {
                scan.add(l);
            }
        };
        let get = |k: K| b.map.get(&k);
        let tree = |w: u8, proto: u8, x: Option<X>| b.trees.get(&(w, proto, x));
        if p.has_ports {
            push(get(K::Port(p.proto, p.dport)));
        } else if p.has_icmp {
            push(get(K::Port(p.proto, p.icmp_type as u16)));
        }
        for len in &b.src_lens {
            push(get(K::Src(*len, masked(&p.src, *len))));
        }
        for len in &b.dst_lens {
            push(get(K::Dst(*len, masked(&p.dst, *len))));
        }
        for sh in &b.shapes {
            if let Some(x) = sh.packet_key(p, state) {
                push(get(K::Exact(x)));
            }
        }
        if p.has_ports {
            let mut walk = |port: u16, t: Option<&'a Tree>| {
                if let Some(t) = t {
                    path(port, |node| push(t.get(&node)));
                }
            };
            if b.drange_protos.contains(&p.proto) {
                walk(p.dport, tree(0, p.proto, None));
            }
            if b.srange_protos.contains(&p.proto) {
                walk(p.sport, tree(1, p.proto, None));
            }
            for (proto, sh) in b.drangex.iter().filter(|(proto, _)| *proto == p.proto) {
                if let Some(x) = sh.packet_key(p, state) {
                    walk(p.dport, tree(0, *proto, Some(x)));
                }
            }
            for (proto, sh) in b.srangex.iter().filter(|(proto, _)| *proto == p.proto) {
                if let Some(x) = sh.packet_key(p, state) {
                    walk(p.sport, tree(1, *proto, Some(x)));
                }
            }
        }
        push(get(K::Rest));
        scan.look();
        (scan.best, scan.looked)
    }

    /// How many rule indices the plan holds in all (for the counters and the bound test).
    pub fn size(&self) -> usize {
        self.buckets
            .iter()
            .map(|b| b.map.values().map(Vec::len).sum::<usize>() + b.trees.values().flat_map(|t| t.values()).map(Vec::len).sum::<usize>())
            .sum()
    }
}

/// fe80::/10 (RFC 4291 2.5.6).
pub fn link_local(a: &[u8; 16]) -> bool {
    a[0] == 0xfe && a[1] & 0xc0 == 0x80
}

/// What no set can close (docs/kernel-filter.md 5): replies of our own connections and the errors about
/// them (so path MTU discovery works, RFC 4890 4.4.1 and RFC 1191's "fragmentation needed" when related),
/// and IPv6's neighbour discovery from the link itself and multicast listener discovery, each only in the
/// shape its RFC lets it come: router solicitation, neighbour solicitation and advertisement at hop limit 255
/// with code 0 (RFC 4861 6.1.1, 7.1.1, 7.1.2); router advertisement the same and from a link-local address
/// (RFC 4861 6.1.2); MLD from a link-local address at hop limit 1 (RFC 3810 5 and 6.2, RFC 2710 3). Redirect
/// (137) is not in the floor: phai-ip takes none (RFC 1122 lets a host refuse them). Loopback is never given
/// to the filter.
pub fn floor(p: &Packet, state: u8) -> bool {
    if state & (ct::ESTABLISHED | ct::RELATED) != 0 {
        return true;
    }
    if p.family == Family::V6 && p.proto == ICMPV6 && p.has_icmp {
        return match p.icmp_type {
            133 | 135 | 136 => p.hop == 255 && p.icmp_code == 0,
            134 => p.hop == 255 && p.icmp_code == 0 && link_local(&p.src),
            130 | 131 | 132 | 143 => p.hop == 1 && link_local(&p.src),
            _ => false,
        };
    }
    false
}

/// The window scale of a SYN's options (RFC 9293 3.1, RFC 7323 2.2): kind 3, length 3; more than 14 is 14.
fn window_scale(opts: &[u8]) -> Option<u8> {
    let mut i = 0;
    while i < opts.len() {
        match opts[i] {
            0 => return None,
            1 => i += 1,
            kind => {
                let len = *opts.get(i + 1)? as usize;
                if len < 2 || i + len > opts.len() {
                    return None;
                }
                if kind == 3 && len == 3 {
                    return Some(opts[i + 2].min(14));
                }
                i += len;
            }
        }
    }
    None
}
