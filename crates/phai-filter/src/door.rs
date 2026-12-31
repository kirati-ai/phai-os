//! Phai's own door to the filter (docs/kernel-filter.md 3): the bytes of a rule set that phai-fw writes
//! to `/dev/phai-filter`, and the bytes of the counters it reads back. This is the reader the kernel uses;
//! [`encode`] is the writer phai-fw's Phai-kernel path uses (and the tests).
//!
//! Every number is big-endian. Every byte has one meaning: a field not in use is zero, reserved bytes are
//! zero, and anything else is refused, so the format can grow without old sets meaning something new.

use crate::rules::{Action, Dir, Family, Ports, Prefix, Rule, RuleSet, MAX_RULES};
use alloc::vec::Vec;

pub const MAGIC: [u8; 4] = *b"PHFL";
pub const VERSION: u16 = 1;
pub const HEADER: usize = 16;
pub const RULE: usize = 72;
/// The longest set there is: the kernel refuses a longer write before reading it.
pub const MAX_BYTES: usize = HEADER + RULE * MAX_RULES;

pub const COUNTERS_MAGIC: [u8; 4] = *b"PHFC";

// `has` bits: which fields of a rule are in use.
pub const HAS_FAMILY: u16 = 1 << 0;
pub const HAS_PROTO: u16 = 1 << 1;
pub const HAS_CT: u16 = 1 << 2;
pub const HAS_HOP: u16 = 1 << 3;
pub const HAS_ICMP_TYPE: u16 = 1 << 4;
pub const HAS_ICMP_CODE: u16 = 1 << 5;
pub const HAS_TCP_FLAGS: u16 = 1 << 6;
pub const HAS_SRC: u16 = 1 << 7;
pub const HAS_DST: u16 = 1 << 8;
pub const HAS_SPORT: u16 = 1 << 9;
pub const HAS_DPORT: u16 = 1 << 10;
pub const HAS_IFACE: u16 = 1 << 11;
const HAS_ALL: u16 = (1 << 12) - 1;

/// Why a set was refused. The kernel's `write` gives EPERM for [`DoorError::NotPermitted`], EFBIG for
/// [`DoorError::TooBig`] and [`DoorError::TooMany`], ENOMEM for [`DoorError::NoMemory`], EINVAL for the rest; the set in use stays
/// (docs/kernel-filter.md 3.3, 3.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoorError {
    /// The writer does not hold CAP_NET_ADMIN at the time of the write.
    NotPermitted,
    TooBig,
    Short,
    Magic,
    Version,
    Header,
    TooMany(u32),
    Length,
    Policy,
    /// The machine has no memory for it (ENOMEM).
    NoMemory,
    Rule { index: u32, why: &'static str },
}

fn be16(b: &[u8], i: usize) -> u16 {
    u16::from_be_bytes([b[i], b[i + 1]])
}

fn action(b: u8) -> Option<Action> {
    match b {
        1 => Some(Action::Accept),
        2 => Some(Action::Drop),
        3 => Some(Action::Reject),
        4 => Some(Action::Masquerade),
        _ => None,
    }
}

fn action_byte(a: Action) -> u8 {
    match a {
        Action::Accept => 1,
        Action::Drop => 2,
        Action::Reject => 3,
        Action::Masquerade => 4,
    }
}

/// Reads a whole set. Nothing is allocated before the length is known to match the count, and the count
/// is known to be at most [`MAX_RULES`].
pub fn decode(b: &[u8]) -> Result<RuleSet, DoorError> {
    if b.len() > MAX_BYTES {
        return Err(DoorError::TooBig);
    }
    if b.len() < HEADER {
        return Err(DoorError::Short);
    }
    if b[0..4] != MAGIC {
        return Err(DoorError::Magic);
    }
    if be16(b, 4) != VERSION {
        return Err(DoorError::Version);
    }
    if be16(b, 6) != 0 || b[14] != 0 || b[15] != 0 {
        return Err(DoorError::Header);
    }
    let count = u32::from_be_bytes([b[8], b[9], b[10], b[11]]);
    if count as usize > MAX_RULES {
        return Err(DoorError::TooMany(count));
    }
    if b.len() != HEADER + RULE * count as usize {
        return Err(DoorError::Length);
    }
    let policy_in = action(b[12]).filter(|a| matches!(a, Action::Accept | Action::Drop)).ok_or(DoorError::Policy)?;
    let policy_out = action(b[13]).filter(|a| matches!(a, Action::Accept | Action::Drop)).ok_or(DoorError::Policy)?;
    let mut rules = crate::room(count as usize).ok_or(DoorError::NoMemory)?;
    for (i, r) in b[HEADER..].as_chunks::<RULE>().0.iter().enumerate() {
        let rule = decode_rule(r).map_err(|why| DoorError::Rule { index: i as u32, why })?;
        rule.check().map_err(|why| DoorError::Rule { index: i as u32, why })?;
        rules.push(rule);
    }
    Ok(RuleSet { rules, policy_in, policy_out })
}

fn decode_rule(r: &[u8]) -> Result<Rule, &'static str> {
    let dir = match r[0] {
        1 => Dir::In,
        2 => Dir::Out,
        3 => Dir::Forward,
        _ => return Err("direction is 1 (in), 2 (out) or 3 (forward)"),
    };
    let act = action(r[1]).ok_or("action is 1 (accept), 2 (drop), 3 (reject) or 4 (masquerade)")?;
    let has = be16(r, 2);
    if has & !HAS_ALL != 0 {
        return Err("a field this version does not know");
    }
    if r[14] != 0 || r[15] != 0 {
        return Err("reserved bytes are not zero");
    }
    let on = |bit: u16| has & bit != 0;
    // a field not in use must be all zero
    let zero = |range: core::ops::Range<usize>, bit: u16| on(bit) || r[range].iter().all(|x| *x == 0);
    let unused_zero = zero(4..5, HAS_FAMILY)
        && zero(5..6, HAS_PROTO)
        && zero(6..7, HAS_CT)
        && zero(7..8, HAS_HOP)
        && zero(8..9, HAS_ICMP_TYPE)
        && zero(9..10, HAS_ICMP_CODE)
        && zero(10..12, HAS_TCP_FLAGS)
        && zero(12..13, HAS_SRC)
        && zero(16..32, HAS_SRC)
        && zero(13..14, HAS_DST)
        && zero(32..48, HAS_DST)
        && zero(48..52, HAS_SPORT)
        && zero(52..56, HAS_DPORT)
        && zero(56..72, HAS_IFACE);
    if !unused_zero {
        return Err("a field not in use is not zero");
    }
    let mut rule = Rule::new(dir, act);
    if on(HAS_FAMILY) {
        rule.family = Some(match r[4] {
            4 => Family::V4,
            6 => Family::V6,
            _ => return Err("family is 4 or 6"),
        });
    }
    rule.proto = on(HAS_PROTO).then_some(r[5]);
    rule.ct = on(HAS_CT).then_some(r[6]);
    rule.hop = on(HAS_HOP).then_some(r[7]);
    rule.icmp_type = on(HAS_ICMP_TYPE).then_some(r[8]);
    rule.icmp_code = on(HAS_ICMP_CODE).then_some(r[9]);
    rule.tcp_flags = on(HAS_TCP_FLAGS).then_some((r[10], r[11]));
    let addr = |at: usize| {
        let mut a = [0u8; 16];
        a.copy_from_slice(&r[at..at + 16]);
        a
    };
    rule.src = on(HAS_SRC).then(|| Prefix { addr: addr(16), len: r[12] });
    rule.dst = on(HAS_DST).then(|| Prefix { addr: addr(32), len: r[13] });
    rule.sport = on(HAS_SPORT).then(|| Ports { lo: be16(r, 48), hi: be16(r, 50) });
    rule.dport = on(HAS_DPORT).then(|| Ports { lo: be16(r, 52), hi: be16(r, 54) });
    rule.iface = on(HAS_IFACE).then(|| addr(56));
    Ok(rule)
}

/// Writes a set in the door's format. A set that [`RuleSet::check`] refuses is written all the same (the
/// reader refuses it): tests need the bad ones too.
pub fn encode(set: &RuleSet) -> Vec<u8> {
    let mut b = Vec::with_capacity(HEADER + RULE * set.rules.len());
    b.extend_from_slice(&MAGIC);
    b.extend_from_slice(&VERSION.to_be_bytes());
    b.extend_from_slice(&0u16.to_be_bytes());
    b.extend_from_slice(&(set.rules.len() as u32).to_be_bytes());
    b.push(action_byte(set.policy_in));
    b.push(action_byte(set.policy_out));
    b.extend_from_slice(&[0, 0]);
    for r in &set.rules {
        b.extend_from_slice(&encode_rule(r));
    }
    b
}

pub fn encode_rule(r: &Rule) -> [u8; RULE] {
    let mut o = [0u8; RULE];
    let mut has = 0u16;
    o[0] = match r.dir {
        Dir::In => 1,
        Dir::Out => 2,
        Dir::Forward => 3,
    };
    o[1] = action_byte(r.action);
    if let Some(f) = r.family {
        has |= HAS_FAMILY;
        o[4] = if f == Family::V4 { 4 } else { 6 };
    }
    if let Some(p) = r.proto {
        has |= HAS_PROTO;
        o[5] = p;
    }
    if let Some(c) = r.ct {
        has |= HAS_CT;
        o[6] = c;
    }
    if let Some(h) = r.hop {
        has |= HAS_HOP;
        o[7] = h;
    }
    if let Some(t) = r.icmp_type {
        has |= HAS_ICMP_TYPE;
        o[8] = t;
    }
    if let Some(c) = r.icmp_code {
        has |= HAS_ICMP_CODE;
        o[9] = c;
    }
    if let Some((m, v)) = r.tcp_flags {
        has |= HAS_TCP_FLAGS;
        o[10] = m;
        o[11] = v;
    }
    if let Some(p) = r.src {
        has |= HAS_SRC;
        o[12] = p.len;
        o[16..32].copy_from_slice(&p.addr);
    }
    if let Some(p) = r.dst {
        has |= HAS_DST;
        o[13] = p.len;
        o[32..48].copy_from_slice(&p.addr);
    }
    if let Some(p) = r.sport {
        has |= HAS_SPORT;
        o[48..50].copy_from_slice(&p.lo.to_be_bytes());
        o[50..52].copy_from_slice(&p.hi.to_be_bytes());
    }
    if let Some(p) = r.dport {
        has |= HAS_DPORT;
        o[52..54].copy_from_slice(&p.lo.to_be_bytes());
        o[54..56].copy_from_slice(&p.hi.to_be_bytes());
    }
    if let Some(i) = r.iface {
        has |= HAS_IFACE;
        o[56..72].copy_from_slice(&i);
    }
    o[2..4].copy_from_slice(&has.to_be_bytes());
    o
}

/// A number for the set as its bytes at the door are (FNV-1a, 64 bits), so that phai-fw can tell whether the kernel holds
/// the set it would send. Against a mistake, not against an attacker: only CAP_NET_ADMIN writes a set at all.
pub fn fingerprint(set: &RuleSet) -> u64 {
    let fnv = |h: u64, b: &[u8]| b.iter().fold(h, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3));
    let policies = [action_byte(set.policy_in), action_byte(set.policy_out)];
    set.rules.iter().fold(fnv(0xcbf2_9ce4_8422_2325, &policies), |h, r| fnv(h, &encode_rule(r)))
}

/// What a read of `/dev/phai-filter` gives (docs/kernel-filter.md 3.5).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// Which set is in use: 0 is the closed one the kernel starts with, each set taken adds one.
    pub generation: u64,
    pub accepted: u64,
    pub dropped: u64,
    pub rejected: u64,
    /// Datagrams that could not be read ([`crate::rules::Bad`]); dropped.
    pub bad: u64,
    /// Pieces of fragmented datagrams given to the filter; dropped.
    pub fragments: u64,
    /// New connections dropped because the table was full.
    pub table_full: u64,
    /// Rejects that went unanswered because answers were coming too fast.
    pub answers_limited: u64,
    pub sets_taken: u64,
    pub sets_refused: u64,
    /// Entries in the connection table now, and its cap.
    pub connections: u64,
    pub connections_max: u64,
    /// Connections that gave way to new ones when the table was full (any but a TCP connection past its
    /// handshake; the field keeps its first name).
    pub unanswered_evicted: u64,
    /// New connections from outside dropped because their address had its share of the table.
    pub source_limited: u64,
    /// [`fingerprint`] of the set in use.
    pub fingerprint: u64,
    /// What becomes of a packet from outside that no rule of that set decides. None: a kernel from before this field.
    pub policy_in: Option<Action>,
    /// How many packets each rule of the set in use decided, in the set's order.
    pub hits: Vec<u64>,
}

const COUNTER_FIELDS: usize = 16;
/// What the first kernels gave: all but `policy_in`.
const FIRST_FIELDS: usize = 15;

impl Counters {
    fn fields(&self) -> [u64; COUNTER_FIELDS] {
        [
            self.generation,
            self.accepted,
            self.dropped,
            self.rejected,
            self.bad,
            self.fragments,
            self.table_full,
            self.answers_limited,
            self.sets_taken,
            self.sets_refused,
            self.connections,
            self.connections_max,
            self.unanswered_evicted,
            self.source_limited,
            self.fingerprint,
            self.policy_in.map_or(0, |a| action_byte(a) as u64),
        ]
    }

    /// The bytes a read of the door gives; None: no memory for them.
    pub fn try_encode(&self) -> Option<Vec<u8>> {
        let mut b = crate::room(12 + 8 * (COUNTER_FIELDS + self.hits.len()))?;
        b.extend_from_slice(&COUNTERS_MAGIC);
        b.extend_from_slice(&VERSION.to_be_bytes());
        b.extend_from_slice(&(COUNTER_FIELDS as u16).to_be_bytes());
        b.extend_from_slice(&(self.hits.len() as u32).to_be_bytes());
        for f in self.fields() {
            b.extend_from_slice(&f.to_be_bytes());
        }
        for h in &self.hits {
            b.extend_from_slice(&h.to_be_bytes());
        }
        Some(b)
    }

    /// [`Counters::try_encode`] for tests.
    pub fn encode(&self) -> Vec<u8> {
        self.try_encode().expect("memory")
    }

    /// phai-fw's reader of the counters. A newer kernel may give more fields than these: they are passed over.
    /// An older one gives [`FIRST_FIELDS`]. A policy it does not know is not passed over: None, never "kept out".
    pub fn decode(b: &[u8]) -> Option<Counters> {
        if b.len() < 12 || b[0..4] != COUNTERS_MAGIC || be16(b, 4) != VERSION {
            return None;
        }
        let fields = be16(b, 6) as usize;
        let hits = u32::from_be_bytes([b[8], b[9], b[10], b[11]]) as usize;
        if fields < FIRST_FIELDS || hits > MAX_RULES || b.len() != 12 + 8 * (fields + hits) {
            return None;
        }
        let at = |i: usize| u64::from_be_bytes(b[12 + 8 * i..20 + 8 * i].try_into().unwrap());
        let mut c = Counters {
            generation: at(0),
            accepted: at(1),
            dropped: at(2),
            rejected: at(3),
            bad: at(4),
            fragments: at(5),
            table_full: at(6),
            answers_limited: at(7),
            sets_taken: at(8),
            sets_refused: at(9),
            connections: at(10),
            connections_max: at(11),
            unanswered_evicted: at(12),
            source_limited: at(13),
            fingerprint: at(14),
            policy_in: if fields > FIRST_FIELDS { Some(u8::try_from(at(15)).ok().and_then(action)?) } else { None },
            hits: Vec::with_capacity(hits),
        };
        for i in 0..hits {
            c.hits.push(at(fields + i));
        }
        Some(c)
    }
}
