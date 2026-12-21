//! Bearing a flood (docs/blueprint.md 6.1, p5): what one address may take of a site, and how
//! long a name waits after wrong passwords.
//!
//! - [`Door`]: connections open at once from one address, and requests per second from it (a
//!   token bucket: `burst` at once, `rate` a second after). Over either: 503 or 429 at once, off
//!   the accept loop. The proxies the site trusts are not counted (behind nginx every visitor has
//!   its address; nginx limits them there).
//! - [`Backoff`]: after 3 wrong passwords for a name (or from an address), each next try waits
//!   longer: 1 s, 2 s, 4 s ... at most 15 minutes. Never a lock-out: an attacker cannot shut the
//!   owner of a name out for good, only slow every guesser down.
//!
//! What if a flood comes from many addresses: each table keeps at most 100,000 entries;
//! past that the ones unused longest are dropped first (if every one still had a connection open,
//! a newcomer would get 503, never a free pass). An IPv6 address counts by its /64 ([`bucket`]).
//! Nothing here grows without end.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MOST: usize = 100_000;

struct Entry {
    open: usize,
    /// Requests from it whose body is still coming, each on a thread ([`Door::work`]).
    working: usize,
    tokens: f64,
    last: Instant,
}

pub struct Door {
    map: Mutex<HashMap<IpAddr, Entry>>,
    pub max_open: usize,
    pub rate: f64,
    pub burst: f64,
    pub exempt: Vec<IpAddr>,
}

/// Why a connection was turned away at the door.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnedAway {
    /// Too many connections open from this address: 503.
    TooMany,
    /// Too many requests a second from this address: 429.
    TooFast,
}

/// An open connection counted for its address; given back when dropped.
pub struct Ticket {
    door: Option<(Arc<Door>, IpAddr)>,
}

impl Ticket {
    /// Not counted (FastCGI: the web server in front is the one connected).
    pub fn none() -> Ticket {
        Ticket { door: None }
    }
}

impl Ticket {
    /// One more request on the connection this ticket holds (keep-alive): it takes a token from
    /// its address's requests per second, as a new connection would, so keeping a connection
    /// never goes around the limit. Not counted (exempt, FastCGI): always yes.
    pub fn again(&self) -> Result<(), TurnedAway> {
        let Some((door, ip)) = &self.door else { return Ok(()) };
        let now = Instant::now();
        let mut map = door.map.lock().unwrap_or_else(|e| e.into_inner());
        let Some(e) = map.get_mut(ip) else { return Ok(()) };
        if door.rate <= 0.0 {
            return Ok(());
        }
        e.tokens = (e.tokens + now.duration_since(e.last).as_secs_f64() * door.rate).min(door.burst);
        e.last = now;
        if e.tokens < 1.0 {
            return Err(TurnedAway::TooFast);
        }
        e.tokens -= 1.0;
        Ok(())
    }
}

/// A request at work counted for its address ([`Door::work`]); given back when dropped.
pub struct Work {
    door: Option<(Arc<Door>, IpAddr)>,
}

impl Drop for Work {
    fn drop(&mut self) {
        if let Some((door, ip)) = self.door.take() {
            if let Some(e) = door.map.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&ip) {
                e.working = e.working.saturating_sub(1);
            }
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        if let Some((door, ip)) = self.door.take() {
            if let Some(e) = door.map.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&ip) {
                e.open = e.open.saturating_sub(1);
            }
        }
    }
}

impl Door {
    pub fn new(max_open: usize, rate: f64, burst: f64, exempt: Vec<IpAddr>) -> Arc<Door> {
        Arc::new(Door { map: Mutex::new(HashMap::new()), max_open, rate, burst: burst.max(1.0), exempt })
    }

    /// A connection from `ip`: let in with its ticket, or why not. An IPv6 address is counted with
    /// its /64 (one visitor's whole network: a new address from it is no new visitor). `max_open` 0:
    /// no limit on connections; `rate` 0: none on requests a second; each holds on its own.
    pub fn admit(self: &Arc<Self>, ip: IpAddr) -> Result<Ticket, TurnedAway> {
        let ip = ip.to_canonical();
        if self.exempt.contains(&ip) || (self.max_open == 0 && self.rate <= 0.0) {
            return Ok(Ticket { door: None });
        }
        let ip = bucket(ip);
        let now = Instant::now();
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if !map.contains_key(&ip) && map.len() >= MOST {
            prune(&mut map, now);
            if map.len() >= MOST {
                // every entry has a connection open (more than threads and queue can hold, so
                // never in practice): a newcomer waits rather than going in uncounted
                return Err(TurnedAway::TooMany);
            }
        }
        let e = map.entry(ip).or_insert(Entry { open: 0, working: 0, tokens: self.burst, last: now });
        e.tokens = (e.tokens + now.duration_since(e.last).as_secs_f64() * self.rate.max(0.0)).min(self.burst);
        e.last = now;
        if self.max_open > 0 && e.open >= self.max_open {
            return Err(TurnedAway::TooMany);
        }
        if self.rate > 0.0 {
            if e.tokens < 1.0 {
                return Err(TurnedAway::TooFast);
            }
            e.tokens -= 1.0;
        }
        e.open += 1;
        Ok(Ticket { door: Some((self.clone(), ip)) })
    }

    /// One more request from `ip` whose body is still to come, which holds a thread while it
    /// comes (at the slowest rate allowed, a 64 MiB upload is an hour): at most `most` at once from
    /// one address (its /64), so one address cannot take every thread with slow bodies (Fable's
    /// review F-02, 2026-12-13). `None`: it has its share. Requests with no body are not counted:
    /// a browser asks for a page's pictures six at a time, and many people behind one office
    /// address all ask. Exempt addresses and `most` 0: no limit.
    pub fn work(self: &Arc<Self>, ip: IpAddr, most: usize) -> Option<Work> {
        let ip = ip.to_canonical();
        if most == 0 || self.exempt.contains(&ip) {
            return Some(Work { door: None });
        }
        let ip = bucket(ip);
        let now = Instant::now();
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if !map.contains_key(&ip) && map.len() >= MOST {
            prune(&mut map, now);
            if map.len() >= MOST {
                return None;
            }
        }
        let e = map.entry(ip).or_insert(Entry { open: 0, working: 0, tokens: self.burst, last: now });
        if e.working >= most {
            return None;
        }
        e.working += 1;
        e.last = now;
        Some(Work { door: Some((self.clone(), ip)) })
    }

    pub fn len(&self) -> usize {
        self.map.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

/// What an address is counted as: IPv4 as it is (an IPv4 address seen through IPv6 too); IPv6 by
/// its /64, the least one visitor is given (RFC 6177), so an attacker cannot take a fresh address
/// from its own network for each request. Loopback stays itself.
pub fn bucket(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) if !v6.is_loopback() => {
            let s = v6.segments();
            IpAddr::V6(std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
        other => other,
    }
}

/// The entries with nothing open, unused longest first, until a tenth is free.
fn prune(map: &mut HashMap<IpAddr, Entry>, now: Instant) {
    let mut idle: Vec<(Duration, IpAddr)> = map.iter().filter(|(_, e)| e.open == 0 && e.working == 0).map(|(ip, e)| (now.duration_since(e.last), *ip)).collect();
    idle.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, ip) in idle.into_iter().take(MOST / 10) {
        map.remove(&ip);
    }
}

struct Fails {
    count: u32,
    until: Instant,
    last: Instant,
}

/// Wrong passwords, by a key (a name, an address).
pub struct Backoff {
    map: Mutex<HashMap<String, Fails>>,
}

impl Default for Backoff {
    fn default() -> Self {
        Backoff { map: Mutex::new(HashMap::new()) }
    }
}

/// Free tries before the waiting starts.
const FREE: u32 = 3;
const LONGEST: Duration = Duration::from_secs(15 * 60);

impl Backoff {
    /// How long `key` must still wait before its next try, if at all.
    pub fn wait(&self, key: &str) -> Option<Duration> {
        let map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        let f = map.get(key)?;
        let left = f.until.saturating_duration_since(Instant::now());
        (!left.is_zero()).then_some(left)
    }

    /// A wrong password for `key`: from the fourth, 1 s, 2 s, 4 s ... at most 15 minutes.
    pub fn failed(&self, key: &str) {
        self.failed_up_to(key, LONGEST)
    }

    /// The same, the wait never longer than `longest`.
    pub fn failed_up_to(&self, key: &str, longest: Duration) {
        let now = Instant::now();
        let mut map = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if !map.contains_key(key) && map.len() >= MOST {
            // the ones whose wait is over and unused longest go first
            let mut old: Vec<(Instant, String)> = map.iter().filter(|(_, f)| f.until <= now).map(|(k, f)| (f.last, k.clone())).collect();
            old.sort();
            for (_, k) in old.into_iter().take(MOST / 10) {
                map.remove(&k);
            }
            if map.len() >= MOST {
                return;
            }
        }
        let f = map.entry(key.to_string()).or_insert(Fails { count: 0, until: now, last: now });
        // a day without a wrong try starts the count again
        if now.duration_since(f.last) > Duration::from_secs(24 * 3600) {
            f.count = 0;
        }
        f.count = f.count.saturating_add(1);
        f.last = now;
        if f.count > FREE {
            let secs = 1u64.checked_shl(f.count - FREE - 1).unwrap_or(u64::MAX);
            f.until = now + Duration::from_secs(secs).min(longest);
        }
    }

    /// The right password: `key` starts again.
    pub fn ok(&self, key: &str) {
        self.map.lock().unwrap_or_else(|e| e.into_inner()).remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bodies_at_work_are_counted_by_address() {
        // Fable's review F-02: at most `most` bodies coming at once from one address (its /64)
        let d = Door::new(32, 0.0, 100.0, vec!["127.0.0.1".parse().unwrap()]);
        let a: IpAddr = "2001:db8::1".parse().unwrap();
        let a2: IpAddr = "2001:db8::2".parse().unwrap();
        let w1 = d.work(a, 2).unwrap();
        let _w2 = d.work(a2, 2).unwrap();
        assert!(d.work(a, 2).is_none(), "the same /64 has its two");
        assert!(d.work("10.0.0.9".parse().unwrap(), 2).is_some(), "another address is its own");
        drop(w1);
        assert!(d.work(a, 2).is_some(), "given back when done");
        let lo: IpAddr = "127.0.0.1".parse().unwrap();
        let many: Vec<_> = (0..10).map(|_| d.work(lo, 2).unwrap()).collect();
        assert_eq!(many.len(), 10, "a trusted proxy is not counted");
        assert!(d.work(a, 0).is_some() && d.work(a, 0).is_some(), "0: no limit");
    }

    #[test]
    fn a_door_counts_each_address() {
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let b: IpAddr = "10.0.0.2".parse().unwrap();
        let d = Door::new(2, 0.0, 100.0, vec!["127.0.0.1".parse().unwrap()]);
        let t1 = d.admit(a).unwrap();
        let _t2 = d.admit(a).unwrap();
        assert_eq!(d.admit(a).err(), Some(TurnedAway::TooMany));
        assert!(d.admit(b).is_ok(), "another address is its own");
        drop(t1);
        assert!(d.admit(a).is_ok(), "a closed connection gives its place back");
        for _ in 0..10 {
            assert!(d.admit("127.0.0.1".parse().unwrap()).is_ok(), "a trusted proxy is not counted");
        }
        // an IPv4 address seen through IPv6 is the same address
        let mapped: IpAddr = "::ffff:10.0.0.2".parse().unwrap();
        let _b1 = d.admit(b).unwrap();
        let _k = d.admit(mapped).unwrap();
        assert_eq!(d.admit(b).err(), Some(TurnedAway::TooMany), "two open, one of them through IPv6");
    }

    #[test]
    fn a_door_counts_requests_a_second() {
        let a: IpAddr = "10.0.0.9".parse().unwrap();
        let d = Door::new(1000, 10.0, 5.0, Vec::new());
        let let_in = (0..20).filter(|_| d.admit(a).is_ok()).count();
        assert_eq!(let_in, 5, "the burst, then none");
        std::thread::sleep(Duration::from_millis(250));
        assert!(d.admit(a).is_ok(), "the bucket fills again (10 a second)");
    }

    #[test]
    fn no_connection_limit_keeps_the_rate() {
        // the audit of 2026-12-12 (v3 MED-01): --max-per-ip 0 used to turn off the rate as well
        let a: IpAddr = "10.0.0.7".parse().unwrap();
        let d = Door::new(0, 10.0, 3.0, Vec::new());
        let held: Vec<_> = (0..20).filter_map(|_| d.admit(a).ok()).collect();
        assert_eq!(held.len(), 3, "the burst, then 429");
        assert_eq!(d.admit(a).err(), Some(TurnedAway::TooFast));
        // and the other way: no rate, the connections still counted
        let d = Door::new(2, 0.0, 1.0, Vec::new());
        let _t: Vec<_> = (0..2).map(|_| d.admit(a).unwrap()).collect();
        assert_eq!(d.admit(a).err(), Some(TurnedAway::TooMany));
        // neither: nothing counted, nothing kept
        let d = Door::new(0, 0.0, 1.0, Vec::new());
        assert!((0..100).all(|_| d.admit(a).is_ok()) && d.len() == 0);
    }

    #[test]
    fn an_ipv6_network_is_one_visitor() {
        // the audit of 2026-12-12 (v3 MED-01): each address of one /64 had a bucket of its own
        let d = Door::new(1000, 10.0, 5.0, Vec::new());
        let let_in = (0..50u16)
            .filter(|i| d.admit(IpAddr::V6(std::net::Ipv6Addr::new(0x2001, 0xdb8, 1, 2, *i, 0, 0, 1))).is_ok())
            .count();
        assert_eq!(let_in, 5, "one /64 shares the burst");
        assert!(d.admit("2001:db8:1:3::1".parse().unwrap()).is_ok(), "the next /64 is another visitor");
        assert_eq!(bucket("::ffff:10.1.2.3".parse().unwrap()), "10.1.2.3".parse::<IpAddr>().unwrap());
        assert_eq!(bucket("::1".parse().unwrap()), "::1".parse::<IpAddr>().unwrap());
    }

    #[test]
    fn a_full_table_turns_newcomers_away() {
        // every entry with a connection open (cannot happen with the queue's end, but if): a new
        // address is not let in uncounted
        let d = Door::new(4, 0.0, 1.0, Vec::new());
        let held: Vec<_> = (0..MOST as u32).map(|i| d.admit(IpAddr::from(std::net::Ipv4Addr::from(0x0b00_0000 + i))).unwrap()).collect();
        assert_eq!(d.admit("12.0.0.1".parse().unwrap()).err(), Some(TurnedAway::TooMany));
        drop(held);
        assert!(d.admit("12.0.0.1".parse().unwrap()).is_ok(), "closed ones make room");
    }

    #[test]
    fn a_flood_of_addresses_stays_bounded() {
        let d = Door::new(4, 100.0, 100.0, Vec::new());
        for i in 0..(MOST as u32 + 5000) {
            let ip = IpAddr::from(std::net::Ipv4Addr::from(0x0a00_0000 + i));
            let _ = d.admit(ip);
        }
        assert!(d.len() <= MOST, "{}", d.len());
    }

    #[test]
    fn wrong_passwords_wait_longer_each_time() {
        let b = Backoff::default();
        for _ in 0..3 {
            b.failed("rung");
            assert_eq!(b.wait("rung"), None, "three free tries");
        }
        b.failed("rung");
        let w = b.wait("rung").unwrap();
        assert!(w <= Duration::from_secs(1) && w > Duration::from_millis(900), "{w:?}");
        b.failed("rung");
        assert!(b.wait("rung").unwrap() > Duration::from_millis(1900));
        for _ in 0..40 {
            b.failed("rung");
        }
        assert!(b.wait("rung").unwrap() <= LONGEST, "never more than 15 minutes");
        assert_eq!(b.wait("other"), None);
        b.ok("rung");
        assert_eq!(b.wait("rung"), None);
    }
}
