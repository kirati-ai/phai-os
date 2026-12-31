//! IPv4 datagrams sent on from one network of this machine to another (RFC 1812), and this machine's address put in the place of
//! theirs (RFC 3022's NAPT, with RFC 4787's and RFC 5382's words on how long and to whom).
//!
//! - **Closed first**: nothing goes on without a [`Dir::Forward`] rule for the interface it came in by, or a connection such a rule let
//!   through; with no such rule left nothing goes on at all. The connection table is the same one, with its bounds and its share for
//!   each address.
//! - **A place of its own in the ports**: what is masqueraded leaves by a port no socket is given by itself (phai-sock gives
//!   32768-60999), picked at random (RFC 6056), and never one a connection of the table has to that same other side. Only the very
//!   machine and port the connection went to can send anything back in by it.
//! - A place lives as long as its connection. [`Masks::sweep`] takes away what the table has let go, a few at each poll.
//! - Checksums are mended by the difference (RFC 1624): what came broken goes on broken, and its end sees it.
//! - Left out: fragments (the filter takes whole datagrams only), IPv6, and protocols that write addresses in their data (FTP).

use crate::conntrack::{key_of, quoted, Key, Table};
use crate::reject;
use crate::rules::{ct, tcp, Dir, IfName, Packet, ICMP, TCP, UDP};
use crate::{Action, Filter};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

/// Ports to leave by: two runs, on both sides of phai-sock's own.
const LOW: (u16, u16) = (10_240, 32_767);
const HIGH: (u16, u16) = (61_000, 65_535);
const PORTS: u32 = (LOW.1 - LOW.0) as u32 + 1 + (HIGH.1 - HIGH.0) as u32 + 1;
/// Ports tried before one connection is refused.
const TRIES: u32 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    ours: [u8; 4],
    port: u16,
}

/// The connections that leave with this machine's address.
#[derive(Default)]
pub struct Masks {
    /// By the connection as its opener names it.
    by_key: BTreeMap<Key, Place>,
    /// By an answer as it comes in (from the other side to our address and port): the connection.
    by_answer: BTreeMap<Key, Key>,
    /// Where the last sweep stopped.
    after: Option<Key>,
}

fn v4(a: [u8; 4]) -> [u8; 16] {
    let mut o = [0; 16];
    o[..4].copy_from_slice(&a);
    o
}

fn answer(k: &Key, p: Place) -> Key {
    Key { a: k.b, ap: k.bp, b: v4(p.ours), bp: p.port, ..*k }
}

impl Masks {
    pub fn len(&self) -> usize {
        self.by_key.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }

    fn remove(&mut self, k: &Key) {
        if let Some(p) = self.by_key.remove(k) {
            self.by_answer.remove(&answer(k, p));
        }
    }

    /// Looks at `budget` of them, on from where the last call stopped: those whose connection the table let go are taken away.
    pub(crate) fn sweep(&mut self, table: &Table, budget: usize) {
        use core::ops::Bound::{Excluded, Unbounded};
        for _ in 0..budget.min(self.by_key.len()) {
            let from = self.after.map_or(Unbounded, Excluded);
            let Some(k) = self.by_key.range((from, Unbounded)).next().map(|e| *e.0) else {
                self.after = None;
                continue;
            };
            self.after = Some(k);
            if table.from_opener(&k) != Some(true) {
                self.remove(&k);
            }
        }
    }

    /// The place of connection `k`, a new one if it has none by `ours`. None: there is no room, or no port free.
    fn place(&mut self, table: &Table, k: Key, ours: [u8; 4], random: &mut dyn FnMut() -> u64) -> Option<Place> {
        match self.by_key.get(&k) {
            Some(p) if p.ours == ours => return Some(*p),
            // This machine's address changed: the other side knows nothing of the new one, and says so.
            Some(_) => self.remove(&k),
            None => {}
        }
        if self.by_key.len() >= table.config().max {
            self.sweep(table, 256);
            if self.by_key.len() >= table.config().max {
                return None;
            }
        }
        let start = (random() % PORTS as u64) as u32;
        for i in 0..TRIES {
            let n = ((start + i) % PORTS) as u16;
            let port = if n <= LOW.1 - LOW.0 { LOW.0 + n } else { HIGH.0 + (n - (LOW.1 - LOW.0) - 1) };
            let p = Place { ours, port };
            let back = answer(&k, p);
            if !self.by_answer.contains_key(&back) && table.from_opener(&back).is_none() {
                self.by_answer.insert(back, k);
                self.by_key.insert(k, p);
                return Some(p);
            }
        }
        None
    }
}

/// What becomes of a datagram on its way through ([`Filter::forward`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Onward {
    /// The bytes given are changed as they must be: send them on.
    Go,
    Stop,
    /// Its time to live is over.
    Expired,
    /// Longer than the way out takes, and not to be cut.
    TooBig,
}

/// RFC 1624's (3): the checksum at `at` after the bytes `old`, on an even place of what it covers, became `new`.
fn mend(b: &mut [u8], at: usize, old: &[u8], new: &[u8]) {
    let word = |w: &[u8]| u32::from(u16::from_be_bytes([w[0], w[1]]));
    let mut sum = u32::from(!u16::from_be_bytes([b[at], b[at + 1]]));
    for (o, n) in old.chunks_exact(2).zip(new.chunks_exact(2)) {
        sum += u32::from(!(word(o) as u16)) + word(n);
    }
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    b[at..at + 2].copy_from_slice(&(!(sum as u16)).to_be_bytes());
}

/// Where the transport's checksum is, after its header's start; None: it has none, or UDP says it was not made.
fn sum_at(proto: u8, l4: &[u8]) -> Option<usize> {
    match proto {
        TCP => Some(16),
        UDP if l4[6..8] != [0, 0] => Some(6),
        _ => None,
    }
}

/// Puts `addr` and `port` in the place of the sender's (`from`) or the receiver's in an IPv4 datagram whose header is `l4` long. A quoted
/// one may end eight bytes after its header: TCP's checksum is mended where it is there.
fn rename(b: &mut [u8], l4: usize, proto: u8, from: bool, addr: [u8; 4], port: u16) {
    let ip = if from { 12 } else { 16 };
    let old: [u8; 4] = [b[ip], b[ip + 1], b[ip + 2], b[ip + 3]];
    b[ip..ip + 4].copy_from_slice(&addr);
    mend(b, 10, &old, &addr);
    let port = port.to_be_bytes();
    let t = &mut b[l4..];
    if proto == ICMP {
        // An echo's identifier. ICMP's checksum knows nothing of the addresses.
        let old = [t[4], t[5]];
        t[4..6].copy_from_slice(&port);
        return mend(t, 2, &old, &port);
    }
    let sum = sum_at(proto, t).filter(|at| at + 2 <= t.len());
    let at = if from { 0 } else { 2 };
    let was = [t[at], t[at + 1]];
    t[at..at + 2].copy_from_slice(&port);
    if let Some(s) = sum {
        mend(t, s, &old, &addr);
        mend(t, s, &was, &port);
        if proto == UDP && t[s..s + 2] == [0, 0] {
            t[s..s + 2].copy_from_slice(&[0xff, 0xff]);
        }
    }
}

/// [`rename`] of the datagram an ICMP error quotes, the error's own checksum mended for it.
fn rename_quoted(b: &mut [u8], l4: usize, end: usize, from: bool, addr: [u8; 4], port: u16) {
    let q = l4 + 8;
    let ihl = (b[q] & 0x0f) as usize * 4;
    let proto = b[q + 9];
    // What may change: the quoted header, and its transport's up to TCP's checksum.
    let to = (q + ihl + 18).min(end) & !1;
    let mut old = [0u8; 80];
    let n = to - q;
    old[..n].copy_from_slice(&b[q..to]);
    rename(&mut b[q..end], ihl, proto, from, addr, port);
    let mut new = [0u8; 80];
    new[..n].copy_from_slice(&b[q..to]);
    mend(&mut b[l4..], 2, &old[..n], &new[..n]);
}

/// RFC 4821's and RFC 879's word at a link's edge: the largest segment a SYN offers made no more than `most`.
fn clamp(b: &mut [u8], l4: usize, end: usize, most: u16) {
    let header = (b[l4 + 12] >> 4) as usize * 4;
    let stop = (l4 + header).min(end);
    let mut at = l4 + 20;
    while at < stop {
        match b[at] {
            0 => return,
            1 => at += 1,
            kind => {
                let Some(&len) = b[..stop].get(at + 1) else { return };
                let len = len as usize;
                if len < 2 || at + len > stop {
                    return;
                }
                if kind == 2 && len == 4 {
                    if u16::from_be_bytes([b[at + 2], b[at + 3]]) > most {
                        // The option may stand on an odd place: the whole words around it.
                        let (lo, hi) = ((at + 2 - l4) & !1, (at + 5 - l4) & !1);
                        let mut old = [0u8; 4];
                        old[..hi - lo].copy_from_slice(&b[l4 + lo..l4 + hi]);
                        b[at + 2..at + 4].copy_from_slice(&most.to_be_bytes());
                        let mut new = [0u8; 4];
                        new[..hi - lo].copy_from_slice(&b[l4 + lo..l4 + hi]);
                        mend(&mut b[l4..], 16, &old[..hi - lo], &new[..hi - lo]);
                    }
                    return;
                }
                at += len;
            }
        }
    }
}

fn four(a: &[u8; 16]) -> [u8; 4] {
    [a[0], a[1], a[2], a[3]]
}

/// The two ends of the way a datagram goes.
#[derive(Clone, Copy, Debug)]
pub struct Way<'a> {
    pub from: &'a [u8],
    pub to: &'a [u8],
    /// This machine's address on the way out.
    pub ours: [u8; 4],
    /// The longest datagram each end takes.
    pub mtu_from: usize,
    pub mtu_to: usize,
}

fn name(iface: &[u8]) -> IfName {
    let mut n = [0; 16];
    let len = iface.len().min(15);
    n[..len].copy_from_slice(&iface[..len]);
    n
}

impl Filter {
    /// Whether any rule sends anything on.
    pub fn forwards(&self) -> bool {
        self.set.rules.iter().any(|r| r.dir == Dir::Forward)
    }

    /// Whether a rule sends on what comes in by `iface`.
    pub fn lets(&self, iface: &[u8]) -> bool {
        self.passes(&name(iface)).is_some()
    }

    pub fn masks(&self) -> &Masks {
        &self.masks
    }

    fn passes(&self, iface: &IfName) -> Option<(usize, Action)> {
        self.set.rules.iter().enumerate().find(|(_, r)| r.dir == Dir::Forward && r.iface == Some(*iface)).map(|(i, r)| (i, r.action))
    }

    /// Whether a datagram this machine sends is one of a masqueraded connection, judged already on its way in.
    pub fn is_masked(&self, bytes: &[u8]) -> bool {
        if self.masks.is_empty() {
            return false;
        }
        let Ok(p) = Packet::parse(Dir::Out, [0; 16], bytes) else { return false };
        key_of(&p).is_some_and(|k| self.masks.by_answer.contains_key(&k.reversed()))
    }

    /// An IPv4 datagram that came for this machine: when it is an answer to a masqueraded connection (or an ICMP error about one), who
    /// opened that is put in as its receiver again. False: it is for this machine itself, and nothing was changed.
    pub fn unmask(&mut self, bytes: &mut [u8]) -> bool {
        if self.masks.is_empty() || !self.forwards() {
            return false;
        }
        let Ok(p) = Packet::parse(Dir::In, [0; 16], bytes) else { return false };
        if p.family != crate::Family::V4 {
            return false;
        }
        if let Some(k) = key_of(&p) {
            let Some(to) = self.masks.by_answer.get(&k) else { return false };
            rename(bytes, p.l4, p.proto, false, four(&to.a), to.ap);
            return true;
        }
        if !p.has_icmp || p.proto != ICMP {
            return false;
        }
        // An error about what went out: the quoted one is ours to the other side.
        let Some((q, _)) = quoted(&p, bytes) else { return false };
        let Some(to) = self.masks.by_answer.get(&q.reversed()).copied() else { return false };
        if q.a != p.dst {
            return false;
        }
        rename_quoted(bytes, p.l4, p.end, true, four(&to.a), to.ap);
        let (old, new) = (four(&p.dst), four(&to.a));
        bytes[16..20].copy_from_slice(&new);
        mend(bytes, 10, &old, &new);
        true
    }

    /// Decides an IPv4 datagram that goes through this machine by `way`, and makes it ready to go: one hop less, a SYN's largest segment
    /// no more than either end takes, and this machine's address in it when the rule says so. `random`: the kernel's.
    pub fn forward(&mut self, now: u64, way: &Way, bytes: &mut [u8], random: &mut dyn FnMut() -> u64) -> Onward {
        let r = self.onward(now, way, bytes, random);
        match r {
            Onward::Go => self.c.accepted += 1,
            _ => self.c.dropped += 1,
        }
        r
    }

    fn onward(&mut self, now: u64, way: &Way, bytes: &mut [u8], random: &mut dyn FnMut() -> u64) -> Onward {
        let from = name(way.from);
        let p = match Packet::parse(Dir::Forward, from, bytes) {
            Ok(p) if p.family == crate::Family::V4 => p,
            Err(crate::rules::Bad::Fragment) => {
                self.c.fragments += 1;
                return Onward::Stop;
            }
            _ => {
                self.c.bad += 1;
                return Onward::Stop;
            }
        };
        if !self.forwards() {
            return Onward::Stop;
        }
        self.table.expire(now, self.cfg.expire_per_packet);
        let seen = self.table.classify(now, &p, bytes);
        let rule = self.passes(&from);
        let known = seen.state & (ct::ESTABLISHED | ct::RELATED) != 0;
        if seen.state & ct::INVALID != 0 || !known && rule.is_none() {
            return Onward::Stop;
        }
        if p.hop <= 1 {
            return Onward::Expired;
        }
        let mask = matches!(rule, Some((_, Action::Masquerade))) && way.from != way.to;
        // One that would be cut is refused too when it is masqueraded: its pieces after the first name no port.
        if p.end > way.mtu_to && (bytes[6] & 0x40 != 0 || mask) {
            return Onward::TooBig;
        }
        if !self.table.commit(now, seen) {
            self.c.table_full += 1;
            return Onward::Stop;
        }
        if let (Some((i, _)), false) = (rule, known) {
            self.hits[i] += 1;
        }
        if p.proto == TCP && p.tcp_flags & tcp::SYN != 0 {
            clamp(bytes, p.l4, p.end, (way.mtu_from.min(way.mtu_to).saturating_sub(40)).min(u16::MAX as usize) as u16);
        }
        if mask && !self.mask(&p, way.ours, bytes, random) {
            return Onward::Stop;
        }
        let ttl = [bytes[8], bytes[9]];
        bytes[8] -= 1;
        let less = [bytes[8], bytes[9]];
        mend(bytes, 10, &ttl, &less);
        Onward::Go
    }

    /// This machine's address in a datagram from behind it. False: it cannot be, and what names the inside goes nowhere.
    fn mask(&mut self, p: &Packet, ours: [u8; 4], bytes: &mut [u8], random: &mut dyn FnMut() -> u64) -> bool {
        if let Some(k) = key_of(p) {
            return match self.table.from_opener(&k) {
                Some(true) => match self.masks.place(&self.table, k, ours, random) {
                    Some(at) => {
                        rename(bytes, p.l4, p.proto, true, at.ours, at.port);
                        true
                    }
                    None => false,
                },
                // An answer to what was opened from the other side, to the inside's own address: that side knows it.
                Some(false) => true,
                None => false,
            };
        }
        // An error from the inside about what came to it.
        let Some((q, _)) = quoted(p, bytes) else { return false };
        match self.masks.by_key.get(&q.reversed()).copied() {
            Some(at) => {
                rename_quoted(bytes, p.l4, p.end, false, at.ours, at.port);
                let old = four(&p.src);
                bytes[12..16].copy_from_slice(&at.ours);
                mend(bytes, 10, &old, &at.ours);
                true
            }
            None => self.table.from_opener(&q) == Some(true),
        }
    }

    /// The ICMP error from `ours` about a datagram that began with `head` (its header and eight bytes more): 11 0 time exceeded, 3 4 too
    /// big with the length `mtu`, 3 0 no way there. None: none may be sent, or too many were.
    pub fn onward_error(&mut self, now: u64, ours: [u8; 4], head: &[u8], kind: u8, code: u8, mtu: u16) -> Option<Vec<u8>> {
        if !self.may_answer(now) {
            return None;
        }
        let m = mtu.to_be_bytes();
        let out = reject::error(ours, head, kind, code, [0, 0, m[0], m[1]])?;
        self.tokens -= 1;
        Some(out)
    }
}
