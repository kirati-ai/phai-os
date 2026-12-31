//! The packet filter of Phai's own kernel (milestone ค6.3, docs/kernel-c6-plan.md; the design and the door's
//! format: docs/kernel-filter.md). Plain logic that touches no machine, so all of it is tested on Windows.
//! Written from the specifications only: RFC 9293 (the TCP states a filter in the middle follows), RFC 792
//! and RFC 4443 (the errors, and what they quote), RFC 4890 and RFC 4861 (the ICMPv6 that must pass),
//! RFC 1071 (checksums). No other filter's code was read.
//!
//! # How the kernel uses it
//!
//! - [`Filter::new`]: closed from the start. Nothing comes in but replies of our own connections and
//!   IPv6's neighbour and listener discovery ([`rules::floor`]); everything may go out.
//! - [`Filter::load`]: the bytes phai-fw wrote to `/dev/phai-filter` ([`door`]). The whole set is read,
//!   checked and compiled before it replaces the one in use, in one assignment: there is no moment with
//!   half a set or none. A set that is refused leaves the old one in use.
//! - [`Filter::check`]: every IP datagram coming in by, or going out of, an interface other than `lo`,
//!   whole (after phai-ip's reassembly). The answer is [`Action::Accept`], [`Action::Drop`] or
//!   [`Action::Reject`]; for a reject, [`Filter::reject_reply`] gives the datagram to send back.
//! - [`Filter::poll`]: from the kernel's timer, now and then, to clear connections whose time is up.
//! - [`Filter::counters`]: what a read of `/dev/phai-filter` gives ([`door::Counters`]).
//!
//! Time is always the caller's, in milliseconds from any start, never going back.
//!
//! # Bounds
//!
//! A set holds at most [`rules::MAX_RULES`] rules; its plan at most [`rules::EXPAND_RANGE`] entries per
//! rule and family. The connection table holds at most [`conntrack::Config::max`] entries; when it is full
//! a new connection is dropped, never let through untracked. Reject answers are limited per second
//! (RFC 4443 2.4 f). A packet is checked against only the rules that could hold for it (the plan); the
//! work per packet never grows with the square of anything.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod conntrack;
pub mod door;
pub mod nat;
pub mod reject;
pub mod rules;

pub use door::{Counters, DoorError};
pub use rules::{Action, Bad, Dir, Family, Packet, Plan, Rule, RuleSet};

use alloc::vec::Vec;
use conntrack::{Seen, Table};
use rules::IfName;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub conntrack: conntrack::Config,
    /// Reject answers at most this many a second (a burst of as many), then the rest are only dropped.
    pub answers_per_second: u32,
    /// Expired connections taken away per packet at most; [`Filter::poll`] takes the rest.
    pub expire_per_packet: usize,
}

impl Default for Config {
    fn default() -> Config {
        Config { conntrack: conntrack::Config::default(), answers_per_second: 100, expire_per_packet: 4 }
    }
}

/// What the writer of a set holds at the time of the write: the kernel fills it in from the writing
/// thread's credentials in `write` itself, not from when the file was opened (a descriptor passed to a
/// program without the capability, or kept after dropping it, must not change the rules).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps {
    pub net_admin: bool,
}

impl Caps {
    /// A writer that holds CAP_NET_ADMIN (phai-fw run by root).
    pub const ADMIN: Caps = Caps { net_admin: true };
}

/// An empty list with room for `n`; None: there is no memory for it.
pub(crate) fn room<T>(n: usize) -> Option<Vec<T>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).ok()?;
    Some(v)
}

/// A set read, checked and compiled, ready to be put in place at once ([`Filter::put`]). Made without the filter, so a
/// kernel does the long part (10,000 rules) before it takes the filter's lock.
pub struct Prepared {
    set: RuleSet,
    plan: Plan,
    hits: Vec<u64>,
    print: u64,
}

impl Prepared {
    /// From the door's format.
    pub fn read(bytes: &[u8]) -> Result<Prepared, DoorError> {
        Prepared::read_within(bytes, &mut |_| true)
    }

    /// As `read`, asking `may` before each rule whether the machine can spare that many bytes more: a set's plan is made
    /// of small pieces, and of very many of them.
    pub fn read_within(bytes: &[u8], may: &mut dyn FnMut(usize) -> bool) -> Result<Prepared, DoorError> {
        if !may(bytes.len() * 2) {
            return Err(DoorError::NoMemory);
        }
        Prepared::within(door::decode(bytes)?, may)
    }

    pub fn of(set: RuleSet) -> Result<Prepared, DoorError> {
        Prepared::within(set, &mut |_| true)
    }

    fn within(set: RuleSet, may: &mut dyn FnMut(usize) -> bool) -> Result<Prepared, DoorError> {
        if let Err((index, why)) = set.check() {
            return Err(if set.rules.len() > rules::MAX_RULES {
                DoorError::TooMany(set.rules.len() as u32)
            } else {
                DoorError::Rule { index: index as u32, why }
            });
        }
        let plan = Plan::compile_within(&set, may).ok_or(DoorError::NoMemory)?;
        let mut hits = room(set.rules.len()).ok_or(DoorError::NoMemory)?;
        hits.resize(set.rules.len(), 0);
        let print = door::fingerprint(&set);
        Ok(Prepared { set, plan, hits, print })
    }
}

/// The filter of one machine: the set in use, its plan, the connection table and the counters.
pub struct Filter {
    cfg: Config,
    set: RuleSet,
    plan: Plan,
    hits: Vec<u64>,
    table: Table,
    c: Counters,
    tokens: u32,
    tokens_at: u64,
    masks: nat::Masks,
}

impl Filter {
    /// Closed: [`RuleSet::closed`].
    pub fn new(cfg: Config) -> Filter {
        let set = RuleSet::closed();
        let plan = Plan::compile(&set);
        let c = Counters { connections_max: cfg.conntrack.max as u64, fingerprint: door::fingerprint(&set), policy_in: Some(set.policy_in), ..Default::default() };
        Filter {
            cfg,
            set,
            plan,
            hits: Vec::new(),
            table: Table::new(cfg.conntrack),
            c,
            tokens: cfg.answers_per_second,
            tokens_at: 0,
            masks: nat::Masks::default(),
        }
    }

    /// Takes a set written in the door's format. Ok: the new generation. Err: nothing changed.
    pub fn load(&mut self, who: Caps, bytes: &[u8]) -> Result<u64, DoorError> {
        if !who.net_admin {
            self.c.sets_refused += 1;
            return Err(DoorError::NotPermitted);
        }
        self.put(who, Prepared::read(bytes)).map(|(generation, _)| generation)
    }

    /// Takes a set already read. The set and its plan are made whole first, then put in place together.
    pub fn load_set(&mut self, who: Caps, set: RuleSet) -> Result<u64, DoorError> {
        if !who.net_admin {
            self.c.sets_refused += 1;
            return Err(DoorError::NotPermitted);
        }
        self.put(who, Prepared::of(set)).map(|(generation, _)| generation)
    }

    /// Puts a prepared set in place (or counts why it could not be made): its generation, and the set that was in use,
    /// for the caller to let go where that may take time.
    pub fn put(&mut self, who: Caps, set: Result<Prepared, DoorError>) -> Result<(u64, Prepared), DoorError> {
        let new = if who.net_admin { set } else { Err(DoorError::NotPermitted) };
        let new = new.inspect_err(|_| self.c.sets_refused += 1)?;
        // the swap: nothing between the old set and the new one
        let old = Prepared {
            set: core::mem::replace(&mut self.set, new.set),
            plan: core::mem::replace(&mut self.plan, new.plan),
            hits: core::mem::replace(&mut self.hits, new.hits),
            print: core::mem::replace(&mut self.c.fingerprint, new.print),
        };
        self.c.policy_in = Some(self.set.policy_in);
        self.c.generation += 1;
        self.c.sets_taken += 1;
        Ok((self.c.generation, old))
    }

    pub fn set(&self) -> &RuleSet {
        &self.set
    }

    pub fn table(&self) -> &Table {
        &self.table
    }

    /// The decision for a packet in a given connection state, without the table: the floor, then the
    /// first rule that holds (by the plan), then the direction's policy. Also which rule decided.
    pub fn decide(&self, p: &Packet, state: u8) -> (Action, Option<usize>) {
        if rules::floor(p, state) {
            return (Action::Accept, None);
        }
        match self.plan.first_match(&self.set, p, state) {
            Some(i) => (self.set.rules[i].action, Some(i)),
            None => (self.set.policy(p.dir), None),
        }
    }

    /// The same decision by walking every rule: the reference the plan is tested against.
    pub fn decide_by_walking(&self, p: &Packet, state: u8) -> (Action, Option<usize>) {
        if rules::floor(p, state) {
            return (Action::Accept, None);
        }
        match self.set.walk(p, state) {
            Some(i) => (self.set.rules[i].action, Some(i)),
            None => (self.set.policy(p.dir), None),
        }
    }

    /// Checks one IP datagram going `dir` by the interface named `iface` (as the kernel names it).
    pub fn check(&mut self, now: u64, dir: Dir, iface: &[u8], bytes: &[u8]) -> Action {
        let mut name: IfName = [0; 16];
        let n = iface.len().min(15);
        name[..n].copy_from_slice(&iface[..n]);
        let p = match Packet::parse(dir, name, bytes) {
            Ok(p) => p,
            Err(e) => {
                if e == Bad::Fragment {
                    self.c.fragments += 1;
                } else {
                    self.c.bad += 1;
                }
                self.c.dropped += 1;
                return Action::Drop;
            }
        };
        self.check_packet(now, &p, bytes)
    }

    /// [`Filter::check`] for a datagram already read; `bytes` is the datagram (ICMP errors' quotes are read from it).
    pub fn check_packet(&mut self, now: u64, p: &Packet, bytes: &[u8]) -> Action {
        self.table.expire(now, self.cfg.expire_per_packet);
        let seen: Seen = self.table.classify(now, p, bytes);
        let (mut action, rule) = self.decide(p, seen.state);
        if let Some(i) = rule {
            self.hits[i] += 1;
        }
        if action == Action::Accept && !self.table.commit(now, seen) {
            self.c.table_full += 1;
            action = Action::Drop;
        }
        match action {
            Action::Accept => self.c.accepted += 1,
            Action::Drop => self.c.dropped += 1,
            Action::Reject => self.c.rejected += 1,
            // No rule of this way says so (`Rule::check`).
            Action::Masquerade => {}
        }
        action
    }

    /// The answer to a datagram [`Filter::check`] rejected, or None: when none may be sent (an answer to
    /// an answer, a multicast or broadcast; `link_broadcast` is the kernel's word that the frame came to a
    /// link-layer broadcast or multicast address, or to the subnet's broadcast) or answers are coming too fast.
    pub fn reject_reply(&mut self, now: u64, bytes: &[u8], link_broadcast: bool) -> Option<Vec<u8>> {
        if link_broadcast {
            return None;
        }
        let p = Packet::parse(Dir::In, [0; 16], bytes).ok()?;
        if !self.may_answer(now) {
            return None;
        }
        let out = reject::answer(&p, bytes)?;
        self.tokens -= 1;
        Some(out)
    }

    /// Whether one answer more may be sent now.
    pub(crate) fn may_answer(&mut self, now: u64) -> bool {
        let rate = self.cfg.answers_per_second;
        let gained = (now.saturating_sub(self.tokens_at)).saturating_mul(rate as u64) / 1000;
        if gained > 0 {
            self.tokens = (self.tokens as u64 + gained).min(rate as u64) as u32;
            self.tokens_at = now;
        }
        if self.tokens == 0 {
            self.c.answers_limited += 1;
        }
        self.tokens != 0
    }

    /// Clears connections whose time is up, at most `budget` of them. Returns how many went.
    pub fn poll(&mut self, now: u64, budget: usize) -> usize {
        self.masks.sweep(&self.table, budget);
        self.table.expire(now, budget)
    }

    /// The counters; None: no memory for one of every rule.
    pub fn try_counters(&self) -> Option<Counters> {
        let mut hits = room(self.hits.len())?;
        hits.extend_from_slice(&self.hits);
        // Its own `hits` are empty.
        let mut c = self.c.clone();
        c.connections = self.table.len() as u64;
        c.unanswered_evicted = self.table.evicted();
        c.source_limited = self.table.source_limited();
        c.hits = hits;
        Some(c)
    }

    /// [`Filter::try_counters`] for tests.
    pub fn counters(&self) -> Counters {
        self.try_counters().expect("memory")
    }
}
