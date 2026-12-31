//! The connection table (docs/kernel-filter.md 6): which packets belong to a connection we let through,
//! with a cap on its entries and a timeout per state. Time is the caller's, in milliseconds.
//!
//! Lookups are by an ordered map ([`BTreeMap`]), so no input chosen by a sender makes them slower than
//! O(log n) (a hash table would need a secret key against chosen collisions). Expiry is a second ordered
//! set by deadline: what is due is taken from its front, one entry at a time, never by walking the table.
//!
//! TCP's states follow RFC 9293's diagram as a box in the middle sees it (3.3.2): a SYN from the side that
//! opens, the SYN-ACK back (acknowledging the SYN), FIN each way, RST. Each side's sequence space is followed
//! (where it started, the end of what it sent, the last it acknowledged, its window), so a RST changes the
//! state only when its sequence number is exactly the next expected (RFC 5961 3.2); one merely in the window
//! passes unchanged (the end answers it with a challenge ACK), any other is invalid. "New" is a packet of a
//! connection whose other side has not answered yet; "established" is one whose other side has; "related" is
//! an ICMP error about a connection in the table, quoting a packet that our side of it sent with a sequence
//! number it really sent (RFC 792, RFC 4443 2.4, RFC 5927 4.1).
//!
//! When the table is full, the oldest connection that never got an answer gives way; connections opened from
//! outside may fill only `max - reserve_local` of it, so a flood from the network leaves room for the
//! machine's own connections out.

use crate::rules::{ct, tcp, Dir, Family, Packet, ICMP, ICMPV6, TCP, UDP};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

/// The cap and the timeouts (milliseconds). The kernel sets `max` by the machine's memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub max: usize,
    /// Entries only the machine's own connections (opened going out) may take.
    pub reserve_local: usize,
    /// Entries one address outside may open at most: an IPv4 address, or an IPv6 /64 (one machine's
    /// network, RFC 4291 2.5.1; anyone who has one can pick any of its 2^64 addresses).
    pub per_source: usize,
    /// Entries one IPv4 /24 or IPv6 /48 may open at most: larger than an address's, as a /24 may hold several
    /// offices each behind its own NAT address, and a /48 is one site of 65,536 /64s.
    pub per_net: usize,
    /// Entries one IPv6 /32 may open at most (one provider's or a large organisation's allocation).
    pub per_wide: usize,
    /// An answered UDP or ICMP exchange that went on past its first answer gives way only after this long
    /// with no packet: voice, games and QUIC send many a second, DNS is over in one exchange.
    pub datagram_idle: u64,
    /// A TCP connection past its handshake gives way to the fair share (its source holding more than the
    /// newcomer) only after this long with no packet: a connection in use speaks more often (keep-alives that
    /// hold a NAT mapping open speak every 15-25 s), so it never does, while one byte a minute is not enough
    /// to hold a place another source is waiting for.
    pub fair_idle: u64,
    /// When the table is full and nothing else may give way, a connection past its handshake that has been
    /// quiet this long gives way, the quietest first.
    pub idle_evict: u64,
    /// A SYN not yet answered, and a SYN-ACK not yet acknowledged: short, so a flood of them clears fast.
    pub tcp_syn: u64,
    pub tcp_established: u64,
    /// A FIN seen one way.
    pub tcp_fin: u64,
    /// Both FINs seen: 2 minutes, as Linux keeps it.
    pub tcp_time_wait: u64,
    /// After a RST with the exact sequence number: kept briefly for the packets still on the way.
    pub tcp_closed: u64,
    pub udp: u64,
    pub udp_replied: u64,
    pub icmp: u64,
}

impl Config {
    /// The cap with its share for the machine's own connections (an eighth).
    pub fn with_max(max: usize) -> Config {
        let per_source = (max / 16).max(64).min(max);
        let per_net = (max / 8).max(per_source).min(max);
        let per_wide = (max / 4).max(per_net).min(max);
        Config { max, reserve_local: max / 8, per_source, per_net, per_wide, ..Config::default() }
    }
}

impl Default for Config {
    fn default() -> Config {
        Config {
            max: 65_536,
            reserve_local: 65_536 / 8,
            per_source: 65_536 / 16,
            per_net: 65_536 / 8,
            per_wide: 65_536 / 4,
            datagram_idle: 5_000,
            fair_idle: 30_000,
            idle_evict: 120_000,
            tcp_syn: 30_000,
            tcp_established: 5 * 24 * 3_600_000,
            tcp_fin: 120_000,
            tcp_time_wait: 120_000,
            tcp_closed: 10_000,
            udp: 30_000,
            udp_replied: 180_000,
            icmp: 30_000,
        }
    }
}

/// A connection as its first packet named it: family, protocol, the opener's address and port, then the
/// other side's. ICMP echo uses its identifier as the opener's "port" and 0 as the other's, so a reply
/// (addresses and "ports" swapped) finds the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub family: u8,
    pub proto: u8,
    pub a: [u8; 16],
    pub b: [u8; 16],
    pub ap: u16,
    pub bp: u16,
}

impl Key {
    pub fn reversed(&self) -> Key {
        Key { family: self.family, proto: self.proto, a: self.b, b: self.a, ap: self.bp, bp: self.ap }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TcpState {
    SynSent,
    SynReceived,
    Established,
    FinWait,
    TimeWait,
    Closed,
}

/// One side of a TCP connection as seen passing: its sequence space and its window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Side {
    pub seen: bool,
    /// Its initial sequence number (the SYN's).
    pub start: u32,
    /// One past the last sequence number it sent (SND.NXT as far as seen).
    pub end: u32,
    pub acked: bool,
    /// The last acknowledgement it sent: the other side's RCV.NXT as this side knows it.
    pub ack: u32,
    /// The window it last advertised, scaled when both SYNs carried a window scale (RFC 7323 2.2).
    pub win: u32,
    pub scale: Option<u8>,
    /// The furthest right edge of the window it has offered (ack + win, valid once `acked`): a window
    /// may shrink, but what was offered stays acceptable (RFC 9293 3.8.6).
    pub right: u32,
}

impl Side {
    /// One past the last sequence number `r`, the receiver, takes from this side.
    fn window_end(&self, r: &Side) -> u32 {
        if r.acked {
            let now = r.ack.wrapping_add(r.win.max(1));
            if before(r.right, now) { now } else { r.right }
        } else {
            self.end.wrapping_add(r.win.max(1))
        }
    }
}

/// `a` comes before `b` in sequence space (RFC 9293 3.4, modulo 2^32).
pub fn before(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) < 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    key: Key,
    deadline: u64,
    replied: bool,
    tcp: TcpState,
    fin_a: bool,
    fin_b: bool,
    /// Opened by a packet coming in (counts against `max - reserve_local`).
    inbound: bool,
    /// When it became evictable, as a count: the oldest gives way first.
    order: u64,
    /// When its last packet passed.
    last: u64,
    /// Packets seen, up to 255.
    packets: u8,
    sides: [Side; 2],
}

/// A quota's level and prefix: 0 an IPv4 address, 1 its /24; 2 an IPv6 /64, 3 its /48, 4 its /32.
type Src = (u8, [u8; 16]);

fn prefix(a: &[u8; 16], bytes: usize) -> [u8; 16] {
    let mut o = *a;
    o[bytes..].fill(0);
    o
}

/// The finest source of an inbound entry: the IPv4 address, the IPv6 /64.
fn source_of(k: &Key) -> Src {
    if k.family == 6 { (2, prefix(&k.a, 8)) } else { (0, k.a) }
}

/// Every level an inbound entry counts under.
fn sources_of(k: &Key) -> [Option<Src>; 3] {
    if k.family == 6 {
        [Some((2, prefix(&k.a, 8))), Some((3, prefix(&k.a, 6))), Some((4, prefix(&k.a, 4)))]
    } else {
        [Some((0, k.a)), Some((1, prefix(&k.a, 3))), None]
    }
}

/// Which list an entry is in, so which way it may give way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Cheap to forge, oldest first at any time: never answered; an answered ping or UDP exchange that went no
    /// further than its first answer (a spoofer gets that answer sent for nothing); TCP not yet or no longer
    /// in its handshake's established states.
    Cheap,
    /// An answered UDP or ICMP exchange that went on: quietest first, after `datagram_idle`.
    Datagram,
    /// TCP past its handshake (it needed the real address): quietest first, after `fair_idle` from the
    /// fullest source, or after `idle_evict` from any not smaller than the newcomer.
    Session,
}

impl Entry {
    fn kind(&self) -> Kind {
        if self.key.proto == TCP {
            if matches!(self.tcp, TcpState::Established | TcpState::FinWait) { Kind::Session } else { Kind::Cheap }
        } else if !self.replied || self.packets < 3 {
            Kind::Cheap
        } else {
            Kind::Datagram
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pending {
    Nothing,
    Create { entry: Entry, timeout: u64 },
    Update { slot: u32, entry: Entry, timeout: u64 },
}

/// What the table makes of a packet: its state bit, and what to write if the packet is let through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub state: u8,
    pending: Pending,
}

impl Seen {
    /// Would letting this packet through add an entry?
    pub fn creates(&self) -> bool {
        matches!(self.pending, Pending::Create { .. })
    }
    /// Would letting it through change the table at all?
    pub fn changes(&self) -> bool {
        self.pending != Pending::Nothing
    }
}

/// The ICMP and ICMPv6 types that are errors about another packet (RFC 792; RFC 4443 2.1).
fn is_error(family: Family, t: u8) -> bool {
    match family {
        Family::V4 => matches!(t, 3 | 11 | 12),
        Family::V6 => matches!(t, 1..=4),
    }
}

/// Echo request and reply types for a family.
fn echo(family: Family) -> (u8, u8) {
    if family == Family::V4 { (8, 0) } else { (128, 129) }
}

fn fam(f: Family) -> u8 {
    if f == Family::V4 { 4 } else { 6 }
}

/// The key of a packet that starts or belongs to a connection the table follows, if it is one.
pub fn key_of(p: &Packet) -> Option<Key> {
    let k = |ap, bp| Some(Key { family: fam(p.family), proto: p.proto, a: p.src, b: p.dst, ap, bp });
    match p.proto {
        TCP | UDP => k(p.sport, p.dport),
        ICMP | ICMPV6 if p.has_icmp => {
            let (req, rep) = echo(p.family);
            if p.icmp_type == req {
                k(p.icmp_id, 0)
            } else if p.icmp_type == rep {
                k(0, p.icmp_id)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// The key of the packet an ICMP error quotes (the start of the datagram it is about) and, for TCP, its
/// sequence number; read with every length checked, IPv4's header by its own length. Only a quoted TCP, UDP
/// or echo directly after its IP header is followed.
pub fn quoted(p: &Packet, bytes: &[u8]) -> Option<(Key, Option<u32>)> {
    let q = bytes.get(p.l4 + 8..p.end)?;
    let (family, proto, src, dst, l4) = match p.family {
        Family::V4 => {
            if q.len() < 20 || q[0] >> 4 != 4 {
                return None;
            }
            let ihl = (q[0] & 0x0f) as usize * 4;
            if ihl < 20 || q.len() < ihl + 8 {
                return None;
            }
            let mut s = [0u8; 16];
            let mut d = [0u8; 16];
            s[..4].copy_from_slice(&q[12..16]);
            d[..4].copy_from_slice(&q[16..20]);
            (Family::V4, q[9], s, d, &q[ihl..])
        }
        Family::V6 => {
            if q.len() < 48 || q[0] >> 4 != 6 {
                return None;
            }
            let mut s = [0u8; 16];
            let mut d = [0u8; 16];
            s.copy_from_slice(&q[8..24]);
            d.copy_from_slice(&q[24..40]);
            (Family::V6, q[6], s, d, &q[40..])
        }
    };
    let k = |ap, bp| Key { family: fam(family), proto, a: src, b: dst, ap, bp };
    let port = |i: usize| u16::from_be_bytes([l4[i], l4[i + 1]]);
    match proto {
        TCP => Some((k(port(0), port(2)), Some(u32::from_be_bytes([l4[4], l4[5], l4[6], l4[7]])))),
        UDP => Some((k(port(0), port(2)), None)),
        ICMP | ICMPV6 if (proto == ICMP) == (family == Family::V4) => {
            let (req, rep) = echo(family);
            if l4[0] == req {
                Some((k(port(4), 0), None))
            } else if l4[0] == rep {
                Some((k(0, port(4)), None))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// The entries by number, in pieces: however many there are, the kernel's heap (4 MiB in one piece at most) is asked for
/// 40 KB at a time, and no memory is an answer, not a panic.
#[derive(Default)]
struct Slots {
    pieces: Vec<Vec<Option<Entry>>>,
    len: usize,
}

/// Entries in a piece.
const PIECE: usize = 256;

impl Slots {
    fn len(&self) -> usize {
        self.len
    }
    fn get(&self, i: usize) -> Option<&Option<Entry>> {
        self.pieces.get(i / PIECE)?.get(i % PIECE)
    }
    fn iter(&self) -> impl Iterator<Item = &Option<Entry>> {
        self.pieces.iter().flatten()
    }
    fn push(&mut self, e: Option<Entry>) -> bool {
        if self.len == self.pieces.len() * PIECE {
            let mut p = Vec::new();
            if p.try_reserve_exact(PIECE).is_err() || self.pieces.try_reserve(1).is_err() {
                return false;
            }
            self.pieces.push(p);
        }
        let Some(p) = self.pieces.last_mut() else { return false };
        p.push(e);
        self.len += 1;
        true
    }
}

impl core::ops::Index<usize> for Slots {
    type Output = Option<Entry>;
    fn index(&self, i: usize) -> &Option<Entry> {
        &self.pieces[i / PIECE][i % PIECE]
    }
}

impl core::ops::IndexMut<usize> for Slots {
    fn index_mut(&mut self, i: usize) -> &mut Option<Entry> {
        &mut self.pieces[i / PIECE][i % PIECE]
    }
}

/// The table. Every part of it is bounded by `max`: the slots, the map (one key per entry), the timers and
/// the two lists of unanswered entries.
pub struct Table {
    cfg: Config,
    slots: Slots,
    free: Vec<u32>,
    map: BTreeMap<Key, u32>,
    timers: BTreeSet<(u64, u32)>,
    unanswered_in: BTreeSet<(u64, u32)>,
    unanswered_out: BTreeSet<(u64, u32)>,
    /// Datagram entries, by when their last packet passed.
    dgram_in: BTreeSet<(u64, u32)>,
    dgram_out: BTreeSet<(u64, u32)>,
    /// Sessions (TCP past its handshake), by when their last packet passed.
    idle_in: BTreeSet<(u64, u32)>,
    idle_out: BTreeSet<(u64, u32)>,
    inbound: usize,
    /// Entries opened from outside, per address outside.
    sources: BTreeMap<Src, u32>,
    /// The finest level's counts (address, /64), fullest last.
    by_count: BTreeSet<(u32, Src)>,
    /// Inbound sessions, by finest source and then by quiet.
    idle_by_src: BTreeSet<(Src, u64, u32)>,
    fair_evicted: u64,
    source_limited: u64,
    next_order: u64,
    evicted: u64,
}

impl Table {
    pub fn new(cfg: Config) -> Table {
        Table {
            cfg,
            slots: Slots::default(),
            free: Vec::new(),
            map: BTreeMap::new(),
            timers: BTreeSet::new(),
            unanswered_in: BTreeSet::new(),
            unanswered_out: BTreeSet::new(),
            dgram_in: BTreeSet::new(),
            dgram_out: BTreeSet::new(),
            idle_in: BTreeSet::new(),
            idle_out: BTreeSet::new(),
            inbound: 0,
            sources: BTreeMap::new(),
            by_count: BTreeSet::new(),
            idle_by_src: BTreeSet::new(),
            fair_evicted: 0,
            source_limited: 0,
            next_order: 0,
            evicted: 0,
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Entries opened from outside.
    pub fn inbound(&self) -> usize {
        self.inbound
    }

    /// Entries that gave way to new ones.
    pub fn evicted(&self) -> u64 {
        self.evicted
    }

    /// New connections from outside dropped because their address had its share.
    pub fn source_limited(&self) -> u64 {
        self.source_limited
    }

    /// One more (or one fewer) inbound entry for every level of `key`'s source.
    fn source_count(&mut self, key: &Key, up: bool) {
        for (i, src) in sources_of(key).into_iter().flatten().enumerate() {
            let n = self.sources.get(&src).copied().unwrap_or(0);
            let m = if up { n + 1 } else { n.saturating_sub(1) };
            if i == 0 && n > 0 {
                self.by_count.remove(&(n, src));
            }
            if m > 0 {
                self.sources.insert(src, m);
                if i == 0 {
                    self.by_count.insert((m, src));
                }
            } else {
                self.sources.remove(&src);
            }
        }
    }

    /// The cap of a quota level.
    fn cap(&self, level: u8) -> usize {
        match level {
            0 | 2 => self.cfg.per_source,
            1 | 3 => self.cfg.per_net,
            _ => self.cfg.per_wide,
        }
    }

    /// Connections that gave way because their source held more than the one waiting.
    pub fn fair_evicted(&self) -> u64 {
        self.fair_evicted
    }

    /// The list an entry is in and its place there.
    fn list_of(&mut self, e: &Entry) -> (&mut BTreeSet<(u64, u32)>, u64) {
        match (e.kind(), e.inbound) {
            (Kind::Cheap, true) => (&mut self.unanswered_in, e.order),
            (Kind::Cheap, false) => (&mut self.unanswered_out, e.order),
            (Kind::Datagram, true) => (&mut self.dgram_in, e.last),
            (Kind::Datagram, false) => (&mut self.dgram_out, e.last),
            (Kind::Session, true) => (&mut self.idle_in, e.last),
            (Kind::Session, false) => (&mut self.idle_out, e.last),
        }
    }

    fn list_insert(&mut self, e: &Entry, slot: u32) {
        let (set, k) = self.list_of(e);
        set.insert((k, slot));
        if e.kind() == Kind::Session && e.inbound {
            self.idle_by_src.insert((source_of(&e.key), e.last, slot));
        }
    }

    fn list_remove(&mut self, e: &Entry, slot: u32) {
        let (set, k) = self.list_of(e);
        set.remove(&(k, slot));
        if e.kind() == Kind::Session && e.inbound {
            self.idle_by_src.remove(&(source_of(&e.key), e.last, slot));
        }
    }

    fn remove(&mut self, slot: u32) {
        if let Some(e) = self.slots[slot as usize].take() {
            self.map.remove(&e.key);
            self.timers.remove(&(e.deadline, slot));
            self.list_remove(&e, slot);
            if e.inbound {
                self.inbound -= 1;
                self.source_count(&e.key, false);
            }
            self.free.push(slot);
        }
    }

    /// Takes away at most `budget` entries whose time has come; returns how many went.
    pub fn expire(&mut self, now: u64, budget: usize) -> usize {
        let mut n = 0;
        while n < budget {
            match self.timers.first() {
                Some(&(d, slot)) if d <= now => {
                    self.remove(slot);
                    n += 1;
                }
                _ => break,
            }
        }
        n
    }

    /// The live entry under `key` or its reverse: (slot, the packet goes from the opener's side).
    fn find(&mut self, now: u64, key: &Key) -> Option<(u32, bool)> {
        let (slot, from_a) = match self.map.get(key) {
            Some(&s) => (s, true),
            None => (*self.map.get(&key.reversed())?, false),
        };
        let e = self.slots[slot as usize].as_ref()?;
        if e.deadline <= now {
            self.remove(slot);
            return None;
        }
        Some((slot, from_a))
    }

    /// What the packet is to the table. Nothing is written but the removal of an entry found expired.
    pub fn classify(&mut self, now: u64, p: &Packet, bytes: &[u8]) -> Seen {
        let nothing = |state| Seen { state, pending: Pending::Nothing };
        if (p.proto == ICMP || p.proto == ICMPV6) && p.has_icmp && is_error(p.family, p.icmp_type) {
            return nothing(if self.related(now, p, bytes) { ct::RELATED } else { ct::INVALID });
        }
        let Some(key) = key_of(p) else {
            // a protocol or message the table does not follow (neighbour discovery, MLD, ...): new each time
            return nothing(ct::NEW);
        };
        let Some((slot, from_a)) = self.find(now, &key) else {
            let fresh = |tcp| Entry {
                key,
                deadline: 0,
                replied: false,
                tcp,
                fin_a: false,
                fin_b: false,
                inbound: p.dir != Dir::Out,
                order: 0,
                last: 0,
                packets: 0,
                sides: [Side::default(); 2],
            };
            if p.proto == TCP {
                if p.tcp_flags & (tcp::SYN | tcp::ACK | tcp::RST | tcp::FIN) == tcp::SYN {
                    let mut e = fresh(TcpState::SynSent);
                    track(&mut e, 0, p);
                    return Seen { state: ct::NEW, pending: Pending::Create { entry: e, timeout: self.cfg.tcp_syn } };
                }
                return nothing(ct::INVALID);
            }
            // UDP, or an echo request; an echo reply with no request is not a connection
            if p.proto != UDP && key.ap == 0 {
                return nothing(ct::INVALID);
            }
            let timeout = if p.proto == UDP { self.cfg.udp } else { self.cfg.icmp };
            return Seen { state: ct::NEW, pending: Pending::Create { entry: fresh(TcpState::Closed), timeout } };
        };
        let e = self.slots[slot as usize].expect("found");
        if p.proto != TCP {
            let mut n = e;
            n.replied = e.replied || !from_a;
            n.packets = e.packets.saturating_add(1);
            let timeout = match (p.proto, n.replied) {
                (UDP, true) => self.cfg.udp_replied,
                (UDP, false) => self.cfg.udp,
                _ => self.cfg.icmp,
            };
            let state = if n.replied { ct::ESTABLISHED } else { ct::NEW };
            return Seen { state, pending: Pending::Update { slot, entry: n, timeout } };
        }
        self.tcp(slot, &e, from_a, p)
    }

    /// Is this ICMP error about a connection in the table, quoting a packet our side of it really sent?
    fn related(&mut self, now: u64, p: &Packet, bytes: &[u8]) -> bool {
        let Some((qkey, qseq)) = quoted(p, bytes) else { return false };
        // an error goes back to the sender of the packet it quotes
        if qkey.a != p.dst {
            return false;
        }
        let Some((slot, from_a)) = self.find(now, &qkey) else { return false };
        let Some(seq) = qseq else { return true };
        let e = self.slots[slot as usize].expect("found");
        let (s, o) = if from_a { (e.sides[0], e.sides[1]) } else { (e.sides[1], e.sides[0]) };
        if !s.seen {
            return false;
        }
        // RFC 5927 4.1: SND.UNA <= SEG.SEQ <= SND.NXT of the side that sent it
        let una = if o.acked { o.ack } else { s.start };
        !before(seq, una) && !before(s.end, seq)
    }

    fn tcp(&self, slot: u32, e: &Entry, from_a: bool, p: &Packet) -> Seen {
        use TcpState::*;
        let f = p.tcp_flags;
        let syn = f & (tcp::SYN | tcp::ACK | tcp::RST) == tcp::SYN;
        let synack = f & (tcp::SYN | tcp::ACK | tcp::RST) == tcp::SYN | tcp::ACK;
        let rst = f & tcp::RST != 0;
        let fin = f & tcp::FIN != 0;
        let c = &self.cfg;
        let me = if from_a { 0 } else { 1 };
        let timeout = |s: TcpState| match s {
            SynSent | SynReceived => c.tcp_syn,
            Established => c.tcp_established,
            FinWait => c.tcp_fin,
            TimeWait => c.tcp_time_wait,
            Closed => c.tcp_closed,
        };
        // the entry with this packet's sequence numbers taken in, in a new state
        let upd = |state_to: TcpState, replied: bool, fins: (bool, bool), track_it: bool, st: u8| {
            let mut n = *e;
            n.tcp = state_to;
            n.replied = replied;
            (n.fin_a, n.fin_b) = fins;
            if track_it {
                track(&mut n, me, p);
            }
            Seen { state: st, pending: Pending::Update { slot, entry: n, timeout: timeout(state_to) } }
        };
        let invalid = Seen { state: ct::INVALID, pending: Pending::Nothing };
        let est = ct::ESTABLISHED;
        let unchanged = Seen { state: est, pending: Pending::Nothing };
        let fins = |fa: bool, fb: bool| {
            let (fa, fb) = if fin { (fa || from_a, fb || !from_a) } else { (fa, fb) };
            (if fa && fb { TimeWait } else if fa || fb { FinWait } else { Established }, (fa, fb))
        };
        let a = e.sides[0];
        // a RST in a synchronized state (RFC 5961 3.2): exact → closed; in the window → passes unchanged
        let rst_check = |st_close: u8| {
            let (s, r) = (e.sides[me], e.sides[1 - me]);
            let seq = p.tcp_seq;
            // exact only at what the receiver has acknowledged (its RCV.NXT as seen from its own segments):
            // never at an `end` the sender's own (perhaps forged) data moved
            if r.acked && seq == r.ack {
                return upd(Closed, e.replied, (e.fin_a, e.fin_b), false, st_close);
            }
            let lo = if r.acked { r.ack } else { s.end };
            if s.seen && !before(seq, lo) && before(seq, s.window_end(&r)) { unchanged } else { invalid }
        };
        // a segment of a synchronized connection against the other side's window (RFC 9293 3.10.7.4): only
        // one that falls in it may move anything; one wholly before it (a duplicate) passes and changes
        // nothing; one after it, or acknowledging what was never sent, is invalid
        let in_window = || -> Option<bool> {
            let (s, r) = (e.sides[me], e.sides[1 - me]);
            if f & tcp::ACK != 0 && r.seen && before(r.end, p.tcp_ack) {
                return None;
            }
            if !s.seen || !r.seen {
                return Some(true);
            }
            let lo = if r.acked { r.ack } else { s.end };
            let hi = s.window_end(&r);
            let seq = p.tcp_seq;
            if !before(seq, hi) {
                return None;
            }
            let old = if p.tcp_seg_len == 0 { before(seq, lo) } else { !before(lo, seq.wrapping_add(p.tcp_seg_len)) };
            Some(!old)
        };
        // the same SYN again: the opener tries the four numbers anew (RFC 9293 3.10.7.4 from TIME-WAIT)
        let reopen = || {
            let mut n = *e;
            n.tcp = SynSent;
            n.replied = false;
            n.fin_a = false;
            n.fin_b = false;
            n.sides = [Side::default(); 2];
            track(&mut n, 0, p);
            Seen { state: ct::NEW, pending: Pending::Update { slot, entry: n, timeout: c.tcp_syn } }
        };
        match (e.tcp, from_a) {
            (SynSent, true) => {
                if syn {
                    if p.tcp_seq == a.start { upd(SynSent, false, (false, false), true, ct::NEW) } else { reopen() }
                } else if rst && p.tcp_seq == a.end {
                    upd(Closed, false, (false, false), false, ct::NEW)
                } else {
                    invalid
                }
            }
            (SynSent, false) => {
                // the answer must acknowledge the SYN (RFC 9293 3.10.7.3)
                // or be a SYN of its own (simultaneous open, RFC 9293 3.5 figure 7)
                if synack && p.tcp_ack == a.end || syn {
                    upd(SynReceived, true, (false, false), true, est)
                } else if rst && f & tcp::ACK != 0 && p.tcp_ack == a.end {
                    // "connection refused": the opener must see it
                    upd(Closed, true, (false, false), false, est)
                } else {
                    invalid
                }
            }
            (SynReceived, _) => {
                if rst {
                    rst_check(est)
                } else if syn {
                    if !from_a || p.tcp_seq == a.start { upd(SynReceived, true, (false, false), true, est) } else { invalid }
                } else if synack {
                    if !from_a && p.tcp_ack == a.end { upd(SynReceived, true, (false, false), true, est) } else { invalid }
                } else {
                    match in_window() {
                        None => invalid,
                        Some(false) => unchanged,
                        Some(true) => {
                            let (s, fs) = fins(false, false);
                            upd(s, true, fs, true, est)
                        }
                    }
                }
            }
            (Established | FinWait, _) => {
                if rst {
                    rst_check(est)
                } else if syn || synack {
                    invalid
                } else {
                    match in_window() {
                        None => invalid,
                        Some(false) => unchanged,
                        Some(true) => {
                            let (s, fs) = fins(e.fin_a, e.fin_b);
                            upd(s, true, fs, true, est)
                        }
                    }
                }
            }
            (TimeWait | Closed, true) if syn => reopen(),
            (TimeWait, _) => {
                if syn || synack {
                    invalid
                } else if rst {
                    rst_check(est)
                } else {
                    match in_window() {
                        None => invalid,
                        Some(false) => unchanged,
                        Some(true) => upd(TimeWait, true, (e.fin_a, e.fin_b), true, est),
                    }
                }
            }
            // after a RST that was exactly right the connection is over: only a new SYN opens it again
            (Closed, _) => invalid,
        }
    }

    /// Room for one more entry, of the inbound kind or not: what is due goes first, then the oldest entry
    /// that never got an answer (one opened from outside first). False: none could go.
    /// `newcomer`: the key of an inbound entry that wants a place.
    fn make_room(&mut self, now: u64, inbound: bool, newcomer: Option<Key>) -> bool {
        let share = self.cfg.max.saturating_sub(self.cfg.reserve_local);
        let full = |t: &Table| t.map.len() >= t.cfg.max || (inbound && t.inbound >= share);
        for _ in 0..4 {
            if !full(self) {
                return true;
            }
            if self.expire(now, 1) == 0 {
                break;
            }
        }
        if !full(self) {
            return true;
        }
        // never one with recent traffic: if nothing below may go, the newcomer is refused
        let quiet_for = |set: &BTreeSet<(u64, u32)>, idle: u64| set.first().filter(|(last, _)| now.saturating_sub(*last) >= idle).map(|(_, slot)| *slot);
        // 1. the oldest cheap one (never answered, a ping or UDP answered once, TCP not established)
        let mut victim = self
            .unanswered_in
            .first()
            .copied()
            .or_else(|| if inbound { None } else { self.unanswered_out.first().copied() })
            .map(|(_, slot)| slot);
        // 2. the quietest datagram exchange, quiet for `datagram_idle`
        if victim.is_none() {
            let idle = self.cfg.datagram_idle;
            victim = quiet_for(&self.dgram_in, idle).or_else(|| if inbound { None } else { quiet_for(&self.dgram_out, idle) });
        }
        // 3. for one from outside: the source holding the most gives up its quietest session, quiet for
        //    `fair_idle`, as long as it holds more than the newcomer would; so a few sources cannot keep everyone
        //    else out, and a source with one connection never loses it to one with none
        let mine = newcomer.map(|k| self.sources.get(&source_of(&k)).copied().unwrap_or(0) + 1);
        if victim.is_none()
            && let Some(n) = mine
            && let Some(&(top, big)) = self.by_count.last()
            && top > n
        {
            victim = self
                .idle_by_src
                .range((big, 0, 0)..)
                .next()
                .filter(|(s, last, _)| *s == big && now.saturating_sub(*last) >= self.cfg.fair_idle)
                .map(|(_, _, slot)| *slot);
            self.fair_evicted += victim.is_some() as u64;
        }
        // 4. the quietest session, quiet for `idle_evict`; for a newcomer from outside, only one whose source
        //    holds at least as many as the newcomer will (of the 8 quietest), so a source that already holds
        //    many cannot push out others' single quiet sessions
        let may_go = |slot: u32| match (mine, self.slots[slot as usize]) {
            (Some(n), Some(e)) => self.sources.get(&source_of(&e.key)).copied().unwrap_or(0) >= n,
            _ => true,
        };
        let quiet = |set: &BTreeSet<(u64, u32)>| {
            set.iter()
                .take(8)
                .take_while(|(last, _)| now.saturating_sub(*last) >= self.cfg.idle_evict)
                .map(|(_, slot)| *slot)
                .find(|slot| may_go(*slot))
        };
        if victim.is_none() {
            victim = quiet(&self.idle_in).or_else(|| if inbound { None } else { quiet(&self.idle_out) });
        }
        if let Some(slot) = victim {
            self.remove(slot);
            self.evicted += 1;
        }
        !full(self)
    }

    /// Writes what [`Table::classify`] found, for a packet that was let through. False: the table is full
    /// and nothing could give way, so the packet must be dropped (docs/kernel-filter.md 6: never let through
    /// untracked).
    pub fn commit(&mut self, now: u64, seen: Seen) -> bool {
        match seen.pending {
            Pending::Nothing => true,
            Pending::Create { mut entry, timeout } => {
                if entry.inbound
                    && sources_of(&entry.key).into_iter().flatten().any(|src| self.sources.get(&src).copied().unwrap_or(0) as usize >= self.cap(src.0))
                {
                    self.source_limited += 1;
                    return false;
                }
                if !self.make_room(now, entry.inbound, entry.inbound.then_some(entry.key)) {
                    return false;
                }
                if self.map.contains_key(&entry.key) || self.map.contains_key(&entry.key.reversed()) {
                    // classify saw no entry, so none can be here; never two for one connection
                    return true;
                }
                entry.deadline = now.saturating_add(timeout);
                entry.last = now;
                entry.packets = 1;
                entry.order = self.next_order;
                self.next_order += 1;
                let slot = match self.free.pop() {
                    Some(s) => {
                        self.slots[s as usize] = Some(entry);
                        s
                    }
                    None => {
                        // Room for its number to come back to, had now: `remove` cannot be refused.
                        if self.free.try_reserve(self.slots.len() + 1).is_err() || !self.slots.push(Some(entry)) {
                            return false;
                        }
                        (self.slots.len() - 1) as u32
                    }
                };
                self.map.insert(entry.key, slot);
                self.timers.insert((entry.deadline, slot));
                self.list_insert(&entry, slot);
                if entry.inbound {
                    self.inbound += 1;
                    self.source_count(&entry.key, true);
                }
                true
            }
            Pending::Update { slot, mut entry, timeout } => {
                let Some(old) = self.slots.get(slot as usize).copied().flatten() else { return true };
                if old.key != entry.key {
                    return true;
                }
                self.timers.remove(&(old.deadline, slot));
                self.list_remove(&old, slot);
                entry.deadline = now.saturating_add(timeout);
                entry.last = now;
                // evictable again (opened anew, or closed): it joins the list as the newest
                if entry.kind() == Kind::Cheap && (old.kind() != Kind::Cheap || !entry.replied && old.replied) {
                    entry.order = self.next_order;
                    self.next_order += 1;
                }
                self.list_insert(&entry, slot);
                self.timers.insert((entry.deadline, slot));
                self.slots[slot as usize] = Some(entry);
                true
            }
        }
    }

    /// Whether there is a connection between the two of `key`, and if so whether `key` is from the side that opened it.
    pub fn from_opener(&self, key: &Key) -> Option<bool> {
        if self.map.contains_key(key) { Some(true) } else { self.map.contains_key(&key.reversed()).then_some(false) }
    }

    /// The TCP state of the connection under `key` (either way round), for tests and the counters.
    pub fn tcp_state(&self, key: &Key) -> Option<TcpState> {
        let s = self.map.get(key).or_else(|| self.map.get(&key.reversed()))?;
        self.slots[*s as usize].map(|e| e.tcp)
    }

    /// The table agrees with itself: one key and one timer per live entry, the unanswered lists and the
    /// count of inbound entries right, nothing over the cap.
    pub fn check(&self) -> Result<(), &'static str> {
        let live: Vec<(u32, &Entry)> = self.slots.iter().enumerate().filter_map(|(i, s)| s.as_ref().map(|e| (i as u32, e))).collect();
        if live.len() != self.map.len() || live.len() != self.timers.len() {
            return Err("entries, keys and timers disagree");
        }
        if live.len() > self.cfg.max || self.slots.len() > self.cfg.max {
            return Err("over the cap");
        }
        if self.inbound > self.cfg.max.saturating_sub(self.cfg.reserve_local) {
            return Err("inbound entries in the local reserve");
        }
        let mut inbound = 0;
        let mut unanswered = 0;
        let mut counted: BTreeMap<Src, u32> = BTreeMap::new();
        for (slot, e) in &live {
            if self.map.get(&e.key) != Some(slot) || !self.timers.contains(&(e.deadline, *slot)) {
                return Err("a key points at the wrong entry");
            }
            inbound += e.inbound as usize;
            let (set, k) = match (e.kind(), e.inbound) {
                (Kind::Cheap, true) => (&self.unanswered_in, e.order),
                (Kind::Cheap, false) => (&self.unanswered_out, e.order),
                (Kind::Datagram, true) => (&self.dgram_in, e.last),
                (Kind::Datagram, false) => (&self.dgram_out, e.last),
                (Kind::Session, true) => (&self.idle_in, e.last),
                (Kind::Session, false) => (&self.idle_out, e.last),
            };
            if !set.contains(&(k, *slot)) {
                return Err("an entry not in its list");
            }
            if e.inbound {
                for src in sources_of(&e.key).into_iter().flatten() {
                    *counted.entry(src).or_insert(0u32) += 1;
                }
            }
            unanswered += 1;
        }
        if counted != self.sources
            || self.sources.iter().any(|(s, n)| *n as usize > self.cap(s.0))
            || self.by_count.len() != self.sources.keys().filter(|s| s.0 == 0 || s.0 == 2).count()
            || self.by_count.iter().any(|(n, s)| self.sources.get(s) != Some(n))
            || self.idle_by_src.len() != self.idle_in.len()
        {
            return Err("per-source counts disagree");
        }
        if inbound != self.inbound || unanswered
                != self.unanswered_in.len() + self.unanswered_out.len() + self.dgram_in.len() + self.dgram_out.len() + self.idle_in.len() + self.idle_out.len()
        {
            return Err("counts disagree");
        }
        if self.free.len() + live.len() != self.slots.len() {
            return Err("free slots lost");
        }
        Ok(())
    }
}

/// Takes a TCP segment's numbers into its side of the connection (not for a RST: its numbers prove nothing).
fn track(e: &mut Entry, me: usize, p: &Packet) {
    let syn = p.tcp_flags & tcp::SYN != 0;
    if syn {
        e.sides[me].scale = p.tcp_wscale;
    }
    let both = e.sides[0].scale.is_some() && e.sides[1].scale.is_some();
    let r = e.sides[1 - me];
    let s = &mut e.sides[me];
    let mut seg_end = p.tcp_seq.wrapping_add(p.tcp_seg_len);
    if !syn && s.seen && r.seen {
        // never past the receiver's window, whatever the segment says
        let hi = s.window_end(&r);
        if before(hi, seg_end) {
            seg_end = hi;
        }
    }
    if !s.seen {
        s.seen = true;
        s.start = p.tcp_seq;
        s.end = seg_end;
    } else if before(s.end, seg_end) {
        s.end = seg_end;
    }
    let had_right = s.acked;
    if p.tcp_flags & tcp::ACK != 0 && (!s.acked || before(s.ack, p.tcp_ack)) {
        s.ack = p.tcp_ack;
        s.acked = true;
    }
    let shift = if syn || !both { 0 } else { s.scale.unwrap_or(0) };
    s.win = (p.tcp_window as u32) << shift;
    if s.acked {
        let edge = s.ack.wrapping_add(s.win);
        if !had_right || before(s.right, edge) {
            s.right = edge;
        }
    }
}
