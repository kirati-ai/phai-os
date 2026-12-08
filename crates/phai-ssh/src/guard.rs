//! Who may knock, and how often: what the server keeps per client address, so one address (or
//! one IPv6 /64, which one person holds) can neither take every connection nor guess passwords
//! without end (as OpenSSH's MaxStartups and PerSourcePenalties). Pure: the time is given.
//!
//! - At most [`PER_SOURCE`] connections from one source that have not logged in yet, and at
//!   most [`MAX_UNAUTH`] in all (main.rs also caps every connection at 100).
//! - [`FAILS`] failed logins from a source within [`WINDOW`] seconds shut it out for
//!   [`PENALTY`] seconds, doubled each time it comes back to it, up to [`MAX_PENALTY`].
//! - At most [`MAX_SOURCES`] sources are remembered: when the table is full the quiet ones are
//!   forgotten; when every slot holds a live, failing or penalised source, a new source waits
//!   (refused, not remembered).

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

pub const PER_SOURCE: u32 = 10;
pub const MAX_UNAUTH: u32 = 64;
pub const FAILS: u32 = 10;
pub const WINDOW: u64 = 600;
pub const PENALTY: u64 = 60;
pub const MAX_PENALTY: u64 = 3600;
pub const MAX_SOURCES: usize = 10_000;

/// A source: an IPv4 address, or an IPv6 address's first 64 bits (an IPv4-mapped one as IPv4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    V4(u32),
    V6(u64),
}

impl Source {
    pub fn of(ip: IpAddr) -> Source {
        match ip {
            IpAddr::V4(a) => Source::V4(u32::from(a)),
            IpAddr::V6(a) => match a.to_ipv4_mapped() {
                Some(v4) => Source::V4(u32::from(v4)),
                None => Source::V6((u128::from(a) >> 64) as u64),
            },
        }
    }
}

#[derive(Debug, Default, Clone)]
struct Entry {
    /// Connections from it not logged in yet.
    unauth: u32,
    /// Failures since `since`.
    fails: u32,
    since: u64,
    /// Shut out until then.
    until: u64,
    /// How many times it has been shut out (the penalty doubles).
    strikes: u32,
}

#[derive(Debug, PartialEq)]
pub enum Refused {
    /// Shut out for failed logins, this many seconds more.
    Penalised(u64),
    /// Too many connections from it that have not logged in.
    TooMany,
    /// The server is full of connections not logged in, or of sources it must remember.
    Busy,
}

#[derive(Default)]
pub struct Guard {
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    sources: HashMap<Source, Entry>,
    unauth: u32,
}

/// One admitted connection, until it logs in or goes ([`Guard::logged_in`], [`Guard::gone`]);
/// dropped, as when its thread panics, it is given back too.
pub struct Ticket {
    source: Source,
    counted: bool,
    state: Arc<Mutex<State>>,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        uncount(self);
    }
}

fn uncount(t: &mut Ticket) {
    if !t.counted {
        return;
    }
    t.counted = false;
    let mut s = t.state.lock().unwrap_or_else(|e| e.into_inner());
    s.unauth = s.unauth.saturating_sub(1);
    if let Some(e) = s.sources.get_mut(&t.source) {
        e.unauth = e.unauth.saturating_sub(1);
    }
}

impl Guard {
    pub fn new() -> Guard {
        Guard::default()
    }

    /// May a connection from `ip` begin now?
    pub fn admit(&self, ip: IpAddr, now: u64) -> Result<Ticket, Refused> {
        let source = Source::of(ip);
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.unauth >= MAX_UNAUTH {
            return Err(Refused::Busy);
        }
        if !s.sources.contains_key(&source) && s.sources.len() >= MAX_SOURCES {
            forget_quiet(&mut s.sources, now);
            if s.sources.len() >= MAX_SOURCES {
                return Err(Refused::Busy);
            }
        }
        let e = s.sources.entry(source).or_default();
        if e.until > now {
            return Err(Refused::Penalised(e.until - now));
        }
        if e.unauth >= PER_SOURCE {
            return Err(Refused::TooMany);
        }
        e.unauth += 1;
        s.unauth += 1;
        Ok(Ticket { source, counted: true, state: self.state.clone() })
    }

    /// The connection logged in: it no longer counts against its source's waiting ones.
    pub fn logged_in(&self, t: &mut Ticket) {
        uncount(t);
    }

    /// The connection is over (as dropping the ticket).
    pub fn gone(&self, t: Ticket) {
        drop(t);
    }

    /// A failed login from the ticket's source; true when the source is shut out now (the
    /// connection should end).
    pub fn failed(&self, t: &Ticket, now: u64) -> bool {
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(e) = s.sources.get_mut(&t.source) else { return false };
        if now.saturating_sub(e.since) > WINDOW {
            e.since = now;
            e.fails = 0;
        }
        e.fails += 1;
        if e.fails >= FAILS {
            let penalty = PENALTY.saturating_mul(1u64 << e.strikes.min(16)).min(MAX_PENALTY);
            e.until = now + penalty;
            e.strikes = e.strikes.saturating_add(1);
            e.fails = 0;
            e.since = now;
            return true;
        }
        false
    }

    /// How many sources are remembered (for tests and the log).
    pub fn remembered(&self) -> usize {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).sources.len()
    }
}

/// Forgets every source with nothing waiting, no penalty running or recent, and no failure
/// within the window: one pass, linear in the table, done only when the table is full.
fn forget_quiet(sources: &mut HashMap<Source, Entry>, now: u64) {
    sources.retain(|_, e| !(e.unauth == 0 && e.until <= now && (e.fails == 0 || now.saturating_sub(e.since) > WINDOW) && (e.strikes == 0 || now.saturating_sub(e.until) > MAX_PENALTY)));
}
