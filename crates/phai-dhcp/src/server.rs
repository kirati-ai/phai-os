//! The DHCP server's side (RFC 2131 4.3, options RFC 2132): Phai Server's แจกที่อยู่ IP role
//! (blueprint 7.1 decision 50). A pure machine, as [`crate::client`] is: it is given a message, the
//! time and a way to ask whether an address answers on the network, and says what to send where.
//! The daemon (`phai-dhcp serve`, Linux) owns the sockets, the leases file and the status.
//!
//! What it bears (thought through before it was written):
//! - Many clients: the pool is at most a /16 (65 534 addresses); choosing an address is one pass
//!   over the pool with the taken ones in a set, never a pass per address.
//! - A flood of DISCOVERs with made-up hardware addresses: an offer holds its address for
//!   [`OFFER_HOLD`] only and is never written down; only a REQUEST binds.
//! - A full pool: addresses whose lease ended are taken back, the longest-ended first.
//! - A device with a fixed address in the pool, or one that answers when asked: the address is
//!   set aside for [`CONFLICT_HOLD`] (the daemon pings before offering a new address, 4.4.1's
//!   SHOULD; DECLINE does the same, 4.3.3).
//! - Another server's client (a REQUEST naming another server), relays (giaddr), INFORM, RELEASE.
//! - A client that moves from another network (INIT-REBOOT with an address not of this subnet): NAK.
//! - Reservations: a hardware address always gets its own address; anyone else holding it is
//!   refused at renewal (NAK), and the reserved client asking for another address is sent back.
//! - The leases file growing without end: what ended more than [`FORGET_AFTER`] ago is dropped.

use crate::{opt, Message, ACK, DECLINE, DISCOVER, FLAG_BROADCAST, INFORM, NAK, OFFER, RELEASE, REQUEST};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::net::Ipv4Addr;

/// How long an OFFER keeps its address for the client that was offered it, seconds.
pub const OFFER_HOLD: u64 = 60;
/// How long an address that answered a ping, or was DECLINEd, is not given out, seconds.
pub const CONFLICT_HOLD: u64 = 600;
/// A lease that ended this long ago, seconds, is forgotten (30 days).
pub const FORGET_AFTER: u64 = 30 * 86400;
/// The biggest pool: a /16.
pub const MAX_POOL: u32 = 65_534;
/// Shortest and longest lease, seconds (2 minutes, 30 days).
pub const LEASE_MIN: u32 = 120;
pub const LEASE_MAX: u32 = 30 * 86400;

/// The settings (`/etc/phai/dhcp.conf`, written by the role's own program).
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// The interface served (`interface =`); empty: the one with the default route.
    pub interface: String,
    /// This server's address there: the server identifier (option 54).
    pub server: Ipv4Addr,
    pub prefix: u8,
    /// The pool, both ends included.
    pub start: Ipv4Addr,
    pub end: Ipv4Addr,
    /// The gateway clients are given (option 3); None: none.
    pub router: Option<Ipv4Addr>,
    /// Name servers (option 6).
    pub dns: Vec<Ipv4Addr>,
    /// The office's domain (option 15), e.g. `home.arpa`.
    pub domain: String,
    pub lease_secs: u32,
    pub reserved: Vec<Reservation>,
    /// Serve even when another DHCP server answers on the network (`others = allow`).
    pub allow_others: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reservation {
    pub mac: [u8; 6],
    pub ip: Ipv4Addr,
    /// A name for it (a DNS label), may be empty.
    pub name: String,
}

/// A problem in the settings, with its line (0 when it is about the whole file).
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.line == 0 {
            write!(f, "{}", self.message)
        } else {
            write!(f, "line {}: {}", self.line, self.message)
        }
    }
}

fn net_of(a: Ipv4Addr, prefix: u8) -> u32 {
    let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix as u32) };
    u32::from(a) & mask
}

fn mask_of(prefix: u8) -> Ipv4Addr {
    Ipv4Addr::from(if prefix == 0 { 0 } else { u32::MAX << (32 - prefix as u32) })
}

/// `aa:bb:cc:dd:ee:ff` (or with `-`), any case.
pub fn parse_mac(t: &str) -> Option<[u8; 6]> {
    let parts: Vec<&str> = t.split([':', '-']).collect();
    if parts.len() != 6 {
        return None;
    }
    let mut m = [0u8; 6];
    for (i, p) in parts.iter().enumerate() {
        if p.len() != 2 {
            return None;
        }
        m[i] = u8::from_str_radix(p, 16).ok()?;
    }
    Some(m)
}

pub fn mac_text(m: &[u8; 6]) -> String {
    m.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":")
}

/// A name a client gave (option 12) as a DNS label (RFC 1123 2.1): small English letters, digits
/// and `-`, not at either end, at most 63. Anything else (Thai, spaces, dots) is dropped; a name
/// with nothing left is empty.
pub fn label(name: &str) -> String {
    let first = name.split('.').next().unwrap_or("");
    let mut s: String = first.chars().map(|c| c.to_ascii_lowercase()).map(|c| if c == '_' || c == ' ' { '-' } else { c }).filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-').collect();
    s.truncate(63);
    s.trim_matches('-').to_string()
}

/// A length of time: seconds, or a number with `m`, `h` or `d`.
fn duration(t: &str) -> Option<u32> {
    let t = t.trim();
    let (n, unit) = match t.char_indices().last()? {
        (i, 'm') => (&t[..i], 60),
        (i, 'h') => (&t[..i], 3600),
        (i, 'd') => (&t[..i], 86400),
        _ => (t, 1),
    };
    n.trim().parse::<u32>().ok()?.checked_mul(unit)
}

impl Config {
    /// Working defaults for a server at `server/prefix` (decision 42: a role works when it is
    /// turned on): the pool .100-.199 of the subnet when it has room, else its upper half; the
    /// gateway this server uses; this server as the name server.
    pub fn defaults(interface: &str, server: Ipv4Addr, prefix: u8, router: Option<Ipv4Addr>) -> Config {
        let net = net_of(server, prefix);
        let hosts = if prefix >= 31 { 0 } else { (1u64 << (32 - prefix as u32)) - 2 } as u32;
        let last = net + hosts; // the last host (broadcast - 1)
        let (start, end) = if hosts >= 200 { (net + 100, net + 199) } else { (net + hosts / 2 + 1, last) };
        Config {
            interface: interface.to_string(),
            server,
            prefix,
            start: Ipv4Addr::from(start),
            end: Ipv4Addr::from(end.min(last)),
            router,
            dns: vec![server],
            domain: "home.arpa".into(),
            lease_secs: 8 * 3600,
            reserved: Vec::new(),
            allow_others: false,
        }
    }

    /// The settings file over `defaults` (only the keys written change): `interface`, `range A B`,
    /// `router A|none`, `dns A B...`, `domain NAME`, `lease 8h`, `reserve MAC IP [NAME]` (again
    /// for each), `others allow|refuse`; `key = value`, `#` comments. Every problem is reported.
    pub fn parse(text: &str, defaults: Config) -> Result<Config, Vec<Problem>> {
        let mut c = defaults;
        let mut problems = Vec::new();
        let mut bad = |line: usize, m: String| problems.push(Problem { line, message: m });
        let mut reserved = Vec::new();
        for (i, raw) in text.lines().enumerate() {
            let n = i + 1;
            let l = raw.split('#').next().unwrap_or("").trim();
            if l.is_empty() {
                continue;
            }
            let Some((k, v)) = l.split_once('=') else {
                bad(n, format!("{l:?} is not key = value"));
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            let words: Vec<&str> = v.split_whitespace().collect();
            let ip = |w: &str| w.parse::<Ipv4Addr>().ok();
            match k {
                "interface" => c.interface = v.to_string(),
                "range" => match (words.first().and_then(|w| ip(w)), words.get(1).and_then(|w| ip(w))) {
                    (Some(a), Some(b)) if words.len() == 2 => (c.start, c.end) = (a, b),
                    _ => bad(n, "range is two addresses: range = 192.168.1.100 192.168.1.199".into()),
                },
                "router" if v == "none" => c.router = None,
                "router" => match ip(v) {
                    Some(a) => c.router = Some(a),
                    None => bad(n, format!("router {v:?} is not an address (or none)")),
                },
                "dns" => {
                    let a: Vec<Option<Ipv4Addr>> = words.iter().map(|w| ip(w)).collect();
                    if a.is_empty() || a.iter().any(Option::is_none) || a.len() > 4 {
                        bad(n, "dns is one to four addresses".into());
                    } else {
                        c.dns = a.into_iter().flatten().collect();
                    }
                }
                "domain" => {
                    let ok = !v.is_empty() && v.len() <= 253 && v.split('.').all(|p| !p.is_empty() && label(p) == p);
                    if ok {
                        c.domain = v.to_string();
                    } else {
                        bad(n, format!("domain {v:?}: labels of a-z, 0-9 and - joined by dots"));
                    }
                }
                "lease" => match duration(v) {
                    Some(s) if (LEASE_MIN..=LEASE_MAX).contains(&s) => c.lease_secs = s,
                    _ => bad(n, "lease is between 2m and 30d (e.g. 8h)".into()),
                },
                "reserve" => match (words.first().and_then(|w| parse_mac(w)), words.get(1).and_then(|w| ip(w))) {
                    (Some(mac), Some(a)) if words.len() <= 3 => reserved.push((n, Reservation { mac, ip: a, name: words.get(2).map(|w| label(w)).unwrap_or_default() })),
                    _ => bad(n, "reserve = MAC ADDRESS [NAME]".into()),
                },
                "others" => match v {
                    "allow" => c.allow_others = true,
                    "refuse" => c.allow_others = false,
                    _ => bad(n, "others is allow or refuse".into()),
                },
                _ => bad(n, format!("no key {k:?}")),
            }
        }
        // the whole: the pool in this server's subnet, in order, not too big; reservations apart
        let net = net_of(c.server, c.prefix);
        let in_net = |a: Ipv4Addr| net_of(a, c.prefix) == net && u32::from(a) != net && Ipv4Addr::from(u32::from(a)) != crate::broadcast(c.server, c.prefix);
        if !in_net(c.start) || !in_net(c.end) {
            bad(0, format!("the range {}-{} is not inside this server's network {}/{}", c.start, c.end, Ipv4Addr::from(net), c.prefix));
        } else if u32::from(c.start) > u32::from(c.end) {
            bad(0, format!("the range starts after it ends ({} > {})", c.start, c.end));
        } else if u32::from(c.end) - u32::from(c.start) + 1 > MAX_POOL {
            bad(0, format!("the range has more than {MAX_POOL} addresses"));
        }
        if let Some(r) = c.router {
            if !in_net(r) {
                bad(0, format!("the router {r} is not in this server's network"));
            }
        }
        let mut macs = HashSet::new();
        let mut ips = HashSet::new();
        for (n, r) in &reserved {
            if !in_net(r.ip) || r.ip == c.server {
                bad(*n, format!("{} cannot be reserved (not in the network, or this server's own)", r.ip));
            } else if !macs.insert(r.mac) || !ips.insert(r.ip) {
                bad(*n, format!("{} or {} is reserved twice", mac_text(&r.mac), r.ip));
            }
        }
        c.reserved = reserved.into_iter().map(|(_, r)| r).collect();
        if problems.is_empty() {
            Ok(c)
        } else {
            Err(problems)
        }
    }

    /// The settings as the file says them (what the role's program writes).
    pub fn to_text(&self) -> String {
        let mut s = String::from("# Phai Server: แจกที่อยู่ IP (DHCP); written by its program, read by phai-dhcp serve\n");
        if !self.interface.is_empty() {
            s += &format!("interface = {}\n", self.interface);
        }
        s += &format!("range = {} {}\n", self.start, self.end);
        s += &format!("router = {}\n", self.router.map(|r| r.to_string()).unwrap_or_else(|| "none".into()));
        s += &format!("dns = {}\n", self.dns.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(" "));
        s += &format!("domain = {}\n", self.domain);
        s += &format!("lease = {}\n", if self.lease_secs.is_multiple_of(3600) { format!("{}h", self.lease_secs / 3600) } else { self.lease_secs.to_string() });
        for r in &self.reserved {
            s += &format!("reserve = {} {}{}\n", mac_text(&r.mac), r.ip, if r.name.is_empty() { String::new() } else { format!(" {}", r.name) });
        }
        s += &format!("others = {}\n", if self.allow_others { "allow" } else { "refuse" });
        s
    }

    pub fn pool_size(&self) -> u32 {
        u32::from(self.end).saturating_sub(u32::from(self.start)) + 1
    }

    fn in_subnet(&self, a: Ipv4Addr) -> bool {
        net_of(a, self.prefix) == net_of(self.server, self.prefix)
    }

    fn in_pool(&self, a: Ipv4Addr) -> bool {
        (u32::from(self.start)..=u32::from(self.end)).contains(&u32::from(a))
    }

    /// Never given to a client: the network's own addresses, this server, the router, the name servers.
    fn never(&self, a: Ipv4Addr) -> bool {
        let net = net_of(self.server, self.prefix);
        u32::from(a) == net || a == crate::broadcast(self.server, self.prefix) || a == self.server || Some(a) == self.router || self.dns.contains(&a)
    }

    fn reserved_for(&self, a: Ipv4Addr) -> Option<&Reservation> {
        self.reserved.iter().find(|r| r.ip == a)
    }

    fn reservation(&self, mac: &[u8; 6]) -> Option<&Reservation> {
        self.reserved.iter().find(|r| r.mac == *mac)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Offered, not yet asked for; never written down.
    Offered,
    Bound,
    /// Given back (RELEASE) or ended: the address is free, the client is remembered with it.
    Released,
    /// Not given until `until`: it answered a ping, or a client DECLINEd it.
    Conflict,
}

/// One address and who has it.
#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    /// The client's identifier (option 61), or 1 and its hardware address (RFC 2132 9.14's form).
    pub client: Vec<u8>,
    pub mac: [u8; 6],
    pub ip: Ipv4Addr,
    /// Its name as a DNS label (option 12), may be empty.
    pub name: String,
    /// When the lease (or offer, or conflict) ends, Unix seconds.
    pub until: u64,
    pub state: State,
}

impl Binding {
    fn holds(&self, now: u64) -> bool {
        matches!(self.state, State::Bound | State::Offered | State::Conflict) && self.until > now
    }
}

/// Where a reply goes (RFC 2131 4.1, the paragraph on giaddr, ciaddr and the BROADCAST bit).
#[derive(Debug, Clone, PartialEq)]
pub enum Dest {
    /// To a relay agent, port 67.
    Relay(Ipv4Addr),
    /// To a client that has its address, port 68.
    Unicast(Ipv4Addr),
    /// To 255.255.255.255, port 68.
    Broadcast,
    /// To a client without an address yet: an IP packet to `yiaddr` in a frame to its hardware address.
    Frame(Ipv4Addr, [u8; 6]),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub msg: Message,
    pub to: Dest,
}

/// What happened, for the log (English).
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Offered(Ipv4Addr, [u8; 6]),
    Bound(Ipv4Addr, [u8; 6], String),
    Refused(Ipv4Addr, [u8; 6], &'static str),
    Released(Ipv4Addr, [u8; 6]),
    Declined(Ipv4Addr, [u8; 6]),
    /// It answered a ping before it was offered.
    InUse(Ipv4Addr),
    PoolFull([u8; 6]),
    Ignored(&'static str),
}

/// The server: its settings and every address it knows, indexed so that each message costs the
/// same however many clients there are (one binding an address, one binding a client).
pub struct Server {
    pub cfg: Config,
    by_ip: HashMap<Ipv4Addr, Binding>,
    by_client: HashMap<Vec<u8>, Ipv4Addr>,
    /// Released leases by when they ended, oldest first: what a full pool takes back.
    ended: BTreeSet<(u64, u32)>,
    /// Every pool address below this one is known (bound, offered, set aside, given before, or
    /// never given): where the search for a never-used address starts.
    hint: u32,
    /// The leases changed since they were last written.
    pub changed: bool,
    pub events: Vec<Event>,
}

/// How many new addresses one DISCOVER may ping before giving up (each ping waits).
pub const PROBES: usize = 3;

impl Server {
    pub fn new(cfg: Config, bindings: Vec<Binding>) -> Server {
        let hint = u32::from(cfg.start);
        let mut s = Server { cfg, by_ip: HashMap::new(), by_client: HashMap::new(), ended: BTreeSet::new(), hint, changed: false, events: Vec::new() };
        for b in bindings {
            s.insert(b);
        }
        s.changed = false;
        s
    }

    /// Every binding, in no order.
    pub fn bindings(&self) -> impl Iterator<Item = &Binding> {
        self.by_ip.values()
    }

    /// The binding of an address, to change its name.
    pub fn binding(&self, a: Ipv4Addr) -> Option<&Binding> {
        self.by_ip.get(&a)
    }

    pub fn binding_mut(&mut self, a: Ipv4Addr) -> Option<&mut Binding> {
        self.by_ip.get_mut(&a)
    }

    /// An address forgotten (its lease, offer or conflict), as the role's program does when a
    /// lease is taken away by hand.
    pub fn remove(&mut self, a: Ipv4Addr) -> Option<Binding> {
        let b = self.by_ip.remove(&a)?;
        if !b.client.is_empty() && self.by_client.get(&b.client) == Some(&a) {
            self.by_client.remove(&b.client);
        }
        if b.state == State::Released {
            self.ended.remove(&(b.until, u32::from(a)));
        }
        self.hint = self.hint.min(u32::from(a));
        self.changed = true;
        Some(b)
    }

    /// One binding an address and one a client: what was there for either goes first.
    fn insert(&mut self, b: Binding) {
        self.remove(b.ip);
        if !b.client.is_empty() {
            if let Some(old) = self.by_client.get(&b.client).copied() {
                self.remove(old);
            }
            self.by_client.insert(b.client.clone(), b.ip);
        }
        if b.state == State::Released {
            self.ended.insert((b.until, u32::from(b.ip)));
        }
        self.by_ip.insert(b.ip, b);
        self.changed = true;
    }

    fn client_id(m: &Message) -> Vec<u8> {
        match m.option(opt::CLIENT_ID) {
            Some(id) if !id.is_empty() => id.to_vec(),
            _ => {
                let mut v = vec![1];
                v.extend_from_slice(&m.chaddr);
                v
            }
        }
    }

    fn mine(&self, client: &[u8]) -> Option<&Binding> {
        self.by_client.get(client).and_then(|a| self.by_ip.get(a))
    }

    /// Is `a` held by someone other than `client` (an unexpired lease, offer or conflict)?
    fn taken_by_other(&self, a: Ipv4Addr, client: &[u8], now: u64) -> bool {
        self.by_ip.get(&a).is_some_and(|b| b.holds(now) && (b.state == State::Conflict || b.client != client))
    }

    /// May `client` (hardware `mac`) have `a`?
    fn assignable(&self, client: &[u8], mac: &[u8; 6], a: Ipv4Addr, now: u64) -> bool {
        if !self.cfg.in_subnet(a) || self.cfg.never(a) || self.taken_by_other(a, client, now) {
            return false;
        }
        match (self.cfg.reservation(mac), self.cfg.reserved_for(a)) {
            // a reserved client gets its own address; a pool address only while someone else
            // still holds its own (then the next renewal sends it to its own)
            (Some(r), _) if r.ip == a => true,
            (Some(r), None) => self.taken_by_other(r.ip, client, now) && self.cfg.in_pool(a),
            (Some(_), Some(_)) => false,
            // someone else's reserved address
            (None, Some(_)) => false,
            (None, None) => self.cfg.in_pool(a),
        }
    }

    /// A pool address nobody has: not bound, offered or set aside, not the network's own, not reserved.
    fn open(&self, a: u32, now: u64) -> bool {
        let ip = Ipv4Addr::from(a);
        !self.by_ip.get(&ip).is_some_and(|b| b.holds(now)) && !self.cfg.never(ip) && self.cfg.reserved_for(ip).is_none()
    }

    /// The address for a DISCOVER (4.3.1): the reservation, the client's last address, the one
    /// it asks for, then the first never-used address of the pool, then the longest-ended one.
    /// `in_use` pings: an address that answers is set aside.
    fn choose(&mut self, client: &[u8], mac: &[u8; 6], asked: Option<Ipv4Addr>, now: u64, in_use: &mut dyn FnMut(Ipv4Addr) -> bool) -> Option<Ipv4Addr> {
        if let Some(r) = self.cfg.reservation(mac) {
            let ip = r.ip;
            if !self.taken_by_other(ip, client, now) {
                return Some(ip);
            }
            // someone else still holds it (they are refused at their renewal): a pool address
            // for now, below
        }
        let mine = self.mine(client).filter(|b| b.state != State::Conflict).map(|b| b.ip);
        for a in [mine, asked].into_iter().flatten() {
            if self.assignable(client, mac, a, now) {
                // an address this client had is not pinged: it may be the client itself answering
                if Some(a) == mine || !in_use(a) {
                    return Some(a);
                }
                self.set_aside(a, now);
            }
        }
        let end = u32::from(self.cfg.end);
        let mut probes = 0;
        let mut tidied = false;
        loop {
            // never-used addresses first, from the hint (which only the removal of a binding moves back)
            let mut a = self.hint.max(u32::from(self.cfg.start));
            while a <= end && (self.by_ip.contains_key(&Ipv4Addr::from(a)) || !self.open(a, now)) {
                a += 1;
            }
            self.hint = a;
            let candidate = if a <= end {
                Some(a)
            } else {
                // then what ended longest ago (only Released leases are in `ended`)
                self.ended.iter().map(|e| e.1).find(|x| self.cfg.in_pool(Ipv4Addr::from(*x)) && self.open(*x, now))
            };
            let Some(a) = candidate else {
                // leases that ended since the last tidy are not in `ended` yet: once, look again
                if !tidied {
                    tidied = true;
                    self.tidy(now);
                    continue;
                }
                return None;
            };
            if probes == PROBES {
                return None;
            }
            probes += 1;
            let ip = Ipv4Addr::from(a);
            if in_use(ip) {
                self.set_aside(ip, now);
                continue;
            }
            return Some(ip);
        }
    }

    fn set_aside(&mut self, a: Ipv4Addr, now: u64) {
        self.insert(Binding { client: Vec::new(), mac: [0; 6], ip: a, name: String::new(), until: now + CONFLICT_HOLD, state: State::Conflict });
        self.events.push(Event::InUse(a));
    }

    fn bind(&mut self, client: &[u8], m: &Message, a: Ipv4Addr, now: u64) {
        let name = m.text(opt::HOSTNAME).map(|n| label(&n)).filter(|n| !n.is_empty());
        let name = name.unwrap_or_else(|| self.mine(client).map(|b| b.name.clone()).unwrap_or_default());
        self.insert(Binding { client: client.to_vec(), mac: m.chaddr, ip: a, name: name.clone(), until: now + self.cfg.lease_secs as u64, state: State::Bound });
        self.events.push(Event::Bound(a, m.chaddr, name));
    }

    /// The options every OFFER and ACK carries (RFC 2132), lease times only with a lease.
    fn fill(&self, r: &mut Message, kind: u8, lease: bool) {
        r.set(opt::MESSAGE_TYPE, &[kind]);
        r.set(opt::SERVER_ID, &self.cfg.server.octets());
        if lease {
            let l = self.cfg.lease_secs;
            r.set(opt::LEASE_TIME, &l.to_be_bytes());
            r.set(opt::T1, &(l / 2).to_be_bytes());
            r.set(opt::T2, &(l / 8 * 7).to_be_bytes());
        }
        r.set(opt::SUBNET_MASK, &mask_of(self.cfg.prefix).octets());
        r.set(opt::BROADCAST, &crate::broadcast(self.cfg.server, self.cfg.prefix).octets());
        if let Some(gw) = self.cfg.router {
            r.set(opt::ROUTER, &gw.octets());
        }
        if !self.cfg.dns.is_empty() {
            let d: Vec<u8> = self.cfg.dns.iter().flat_map(|a| a.octets()).collect();
            r.set(opt::DNS, &d);
        }
        if !self.cfg.domain.is_empty() {
            r.set(opt::DOMAIN, self.cfg.domain.as_bytes());
        }
    }

    fn reply(m: &Message, kind: u8, yiaddr: Ipv4Addr) -> Message {
        let mut r = Message::new(2, m.xid, m.chaddr);
        r.flags = m.flags;
        r.giaddr = m.giaddr;
        r.yiaddr = yiaddr;
        // ciaddr: 0 in an OFFER and a NAK, the client's in an ACK (RFC 2131 Table 3)
        if kind == ACK {
            r.ciaddr = m.ciaddr;
        }
        r
    }

    fn dest(m: &Message, r: &mut Message, kind: u8) -> Dest {
        if m.giaddr != Ipv4Addr::UNSPECIFIED {
            if kind == NAK {
                r.flags |= FLAG_BROADCAST;
            }
            Dest::Relay(m.giaddr)
        } else if kind == NAK {
            Dest::Broadcast
        } else if m.ciaddr != Ipv4Addr::UNSPECIFIED {
            Dest::Unicast(m.ciaddr)
        } else if m.flags & FLAG_BROADCAST != 0 {
            Dest::Broadcast
        } else {
            Dest::Frame(r.yiaddr, m.chaddr)
        }
    }

    fn nak(&mut self, m: &Message, why: &'static str, a: Ipv4Addr) -> Option<Reply> {
        let mut r = Self::reply(m, NAK, Ipv4Addr::UNSPECIFIED);
        r.set(opt::MESSAGE_TYPE, &[NAK]);
        r.set(opt::SERVER_ID, &self.cfg.server.octets());
        r.set(opt::MESSAGE, why.as_bytes());
        self.events.push(Event::Refused(a, m.chaddr, why));
        let to = Self::dest(m, &mut r, NAK);
        Some(Reply { msg: r, to })
    }

    fn ack(&mut self, m: &Message, client: &[u8], a: Ipv4Addr, now: u64) -> Option<Reply> {
        self.bind(client, m, a, now);
        let mut r = Self::reply(m, ACK, a);
        self.fill(&mut r, ACK, true);
        let to = Self::dest(m, &mut r, ACK);
        Some(Reply { msg: r, to })
    }

    /// The answer to one message from a client, if any. `in_use(a)` pings `a` (true: it answered).
    pub fn answer(&mut self, m: &Message, now: u64, in_use: &mut dyn FnMut(Ipv4Addr) -> bool) -> Option<Reply> {
        if m.op != 1 {
            self.events.push(Event::Ignored("not a request"));
            return None;
        }
        // a relay from another network: this server has no pool there
        if m.giaddr != Ipv4Addr::UNSPECIFIED && !self.cfg.in_subnet(m.giaddr) {
            self.events.push(Event::Ignored("relayed from a network this server does not serve"));
            return None;
        }
        let client = Self::client_id(m);
        let sid = m.addr(opt::SERVER_ID);
        let asked = m.addr(opt::REQUESTED_IP);
        match m.kind() {
            Some(DISCOVER) => {
                let Some(a) = self.choose(&client, &m.chaddr, asked, now, in_use) else {
                    self.events.push(Event::PoolFull(m.chaddr));
                    return None;
                };
                if !self.mine(&client).is_some_and(|b| b.ip == a && b.state == State::Bound && b.until > now) {
                    let name = self.mine(&client).map(|b| b.name.clone()).unwrap_or_default();
                    self.insert(Binding { client: client.clone(), mac: m.chaddr, ip: a, name, until: now + OFFER_HOLD, state: State::Offered });
                }
                self.events.push(Event::Offered(a, m.chaddr));
                let mut r = Self::reply(m, OFFER, a);
                self.fill(&mut r, OFFER, true);
                let to = Self::dest(m, &mut r, OFFER);
                Some(Reply { msg: r, to })
            }
            Some(REQUEST) => {
                if let Some(s) = sid {
                    if s != self.cfg.server {
                        // it took another server's offer: ours is free again
                        if let Some(a) = self.mine(&client).filter(|b| b.state == State::Offered).map(|b| b.ip) {
                            self.remove(a);
                        }
                        self.events.push(Event::Ignored("the client chose another server"));
                        return None;
                    }
                    // SELECTING (4.3.2): the address it asks for must be the one offered, or still its own
                    let Some(a) = asked else {
                        return self.nak(m, "no requested address", Ipv4Addr::UNSPECIFIED);
                    };
                    return if self.assignable(&client, &m.chaddr, a, now) { self.ack(m, &client, a, now) } else { self.nak(m, "that address is not yours to take", a) };
                }
                if let Some(a) = asked {
                    // INIT-REBOOT: the address it had, maybe on another network
                    if !self.cfg.in_subnet(a) {
                        return self.nak(m, "wrong network", a);
                    }
                    return if self.assignable(&client, &m.chaddr, a, now) { self.ack(m, &client, a, now) } else { self.nak(m, "that address is not yours", a) };
                }
                if m.ciaddr != Ipv4Addr::UNSPECIFIED {
                    // RENEWING or REBINDING
                    let a = m.ciaddr;
                    return if self.assignable(&client, &m.chaddr, a, now) { self.ack(m, &client, a, now) } else { self.nak(m, "that lease cannot be renewed", a) };
                }
                self.events.push(Event::Ignored("a REQUEST with no address"));
                None
            }
            Some(DECLINE) => {
                if sid != Some(self.cfg.server) {
                    return None;
                }
                if let Some(a) = asked.filter(|a| self.cfg.in_subnet(*a)) {
                    if self.mine(&client).is_some_and(|b| b.ip == a) {
                        self.remove(a);
                    }
                    self.set_aside(a, now);
                    self.events.push(Event::Declined(a, m.chaddr));
                }
                None
            }
            Some(RELEASE) => {
                if sid != Some(self.cfg.server) {
                    return None;
                }
                let a = m.ciaddr;
                if let Some(mut b) = self.mine(&client).filter(|b| b.ip == a && b.state == State::Bound).cloned() {
                    b.state = State::Released;
                    b.until = now;
                    self.insert(b);
                    self.events.push(Event::Released(a, m.chaddr));
                }
                None
            }
            Some(INFORM) => {
                // 4.3.5: settings only, to the address it already has; no lease
                if m.ciaddr == Ipv4Addr::UNSPECIFIED || !self.cfg.in_subnet(m.ciaddr) {
                    return None;
                }
                let mut r = Self::reply(m, ACK, Ipv4Addr::UNSPECIFIED);
                r.ciaddr = m.ciaddr;
                self.fill(&mut r, ACK, false);
                let to = if m.giaddr != Ipv4Addr::UNSPECIFIED { Dest::Relay(m.giaddr) } else { Dest::Unicast(m.ciaddr) };
                Some(Reply { msg: r, to })
            }
            _ => {
                self.events.push(Event::Ignored("not a DHCP request"));
                None
            }
        }
    }

    /// Ended offers and conflicts dropped, ended leases Released, what ended long ago forgotten.
    /// One pass; the daemon calls it each minute and before writing the leases.
    pub fn tidy(&mut self, now: u64) {
        let mut gone = Vec::new();
        let mut ended = Vec::new();
        for b in self.by_ip.values() {
            match b.state {
                State::Offered | State::Conflict if b.until <= now => gone.push(b.ip),
                State::Bound | State::Released if b.until + FORGET_AFTER <= now => gone.push(b.ip),
                State::Bound if b.until <= now => ended.push(b.ip),
                _ => {}
            }
        }
        for a in gone {
            self.remove(a);
        }
        for a in ended {
            if let Some(mut b) = self.by_ip.get(&a).cloned() {
                b.state = State::Released;
                self.insert(b);
            }
        }
    }

    /// Leases in use now, by address.
    pub fn active(&self, now: u64) -> Vec<&Binding> {
        let mut v: Vec<&Binding> = self.by_ip.values().filter(|b| b.state == State::Bound && b.until > now).collect();
        v.sort_by_key(|b| u32::from(b.ip));
        v
    }
}

/// The leases file (`/var/lib/phai-dhcp/leases`): one a line,
/// `IP MAC CLIENT-ID-HEX UNTIL STATE NAME`; offers are not written.
pub fn leases_text<'a>(bindings: impl Iterator<Item = &'a Binding>) -> String {
    let mut s = String::from("# phai-dhcp serve: ip mac client-id until state name\n");
    let mut v: Vec<&Binding> = bindings.filter(|b| b.state != State::Offered).collect();
    v.sort_by_key(|b| u32::from(b.ip));
    for b in v {
        s += &lease_line(b).unwrap_or_default();
    }
    s
}

/// One line of the leases file (with its line break); None for an offer, which is not written.
/// The daemon also appends these to the journal as each lease changes: the leases file and then
/// the journal, read in that order, give the leases as they were last.
pub fn lease_line(b: &Binding) -> Option<String> {
    let state = match b.state {
        State::Bound => "bound",
        State::Released => "released",
        State::Conflict => "conflict",
        State::Offered => return None,
    };
    let id: String = b.client.iter().map(|x| format!("{x:02x}")).collect();
    Some(format!("{} {} {} {} {} {}\n", b.ip, mac_text(&b.mac), if id.is_empty() { "-" } else { &id }, b.until, state, if b.name.is_empty() { "-" } else { &b.name }))
}

/// The leases file read back; lines that do not read are skipped (the file is ours, but a disk
/// may have cut it short).
pub fn parse_leases(text: &str) -> Vec<Binding> {
    let mut out = Vec::new();
    for l in text.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        if w.len() != 6 || l.starts_with('#') {
            continue;
        }
        let (Ok(ip), Some(mac), Ok(until)) = (w[0].parse::<Ipv4Addr>(), parse_mac(w[1]), w[3].parse::<u64>()) else { continue };
        let client = if w[2] == "-" {
            Vec::new()
        } else {
            if !w[2].len().is_multiple_of(2) || w[2].len() > 510 {
                continue;
            }
            match (0..w[2].len()).step_by(2).map(|i| u8::from_str_radix(&w[2][i..i + 2], 16)).collect::<Result<Vec<u8>, _>>() {
                Ok(v) => v,
                Err(_) => continue,
            }
        };
        let state = match w[4] {
            "bound" => State::Bound,
            "released" => State::Released,
            "conflict" => State::Conflict,
            _ => continue,
        };
        let name = if w[5] == "-" { String::new() } else { label(w[5]) };
        out.push(Binding { client, mac, ip, name, until, state });
    }
    out
}

/// The names the office knows from DHCP, for the DNS role: each active lease with a name, and each
/// named reservation; a name given twice goes to the newest lease.
pub fn names<'a>(cfg: &Config, bindings: impl Iterator<Item = &'a Binding>, now: u64) -> Vec<(String, Ipv4Addr)> {
    let mut v: Vec<(String, Ipv4Addr)> = cfg.reserved.iter().filter(|r| !r.name.is_empty()).map(|r| (r.name.clone(), r.ip)).collect();
    let mut leases: Vec<&Binding> = bindings.filter(|b| b.state == State::Bound && b.until > now && !b.name.is_empty()).collect();
    leases.sort_by_key(|b| std::cmp::Reverse(b.until));
    let mut seen: HashSet<String> = v.iter().map(|(n, _)| n.clone()).collect();
    for b in leases {
        if seen.insert(b.name.clone()) {
            v.push((b.name.clone(), b.ip));
        }
    }
    v
}

/// The names file the DNS role reads (`/run/phai-dhcp-server.names`): `NAME ADDRESS` a line.
pub fn names_text(names: &[(String, Ipv4Addr)]) -> String {
    names.iter().map(|(n, a)| format!("{n} {a}\n")).collect()
}

/// The interface with the default route and its gateway, from `/proc/net/route` (hexadecimal,
/// in the kernel's byte order: little-end first on the machines Phai runs on).
pub fn default_route(route: &str) -> Option<(String, Ipv4Addr)> {
    let hex = |s: &str| u32::from_str_radix(s, 16).ok().map(|v| Ipv4Addr::from(v.swap_bytes()));
    route.lines().skip(1).find_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        let flags = u16::from_str_radix(f.get(3)?, 16).ok()?;
        // RTF_UP and RTF_GATEWAY, to 0.0.0.0/0
        if hex(f.get(1)?)?.is_unspecified() && hex(f.get(7)?)?.is_unspecified() && flags & 3 == 3 {
            Some((f[0].to_string(), hex(f[2])?))
        } else {
            None
        }
    })
}

/// The settings file's `interface =`, read before the rest: the defaults depend on it.
pub fn interface_of(text: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split('#').next()?.split_once('=')?;
        (k.trim() == "interface" && !v.trim().is_empty()).then(|| v.trim().to_string())
    })
}

/// An ARP request (RFC 826) for `target` from this server, as the 28 bytes after the Ethernet
/// header: how an address is checked before it is offered (RFC 2131 2.2 and 4.4.1; RFC 5227).
/// ARP, not ping: Windows answers ARP even when its firewall keeps it from answering a ping.
pub fn arp_request(mac: &[u8; 6], me: Ipv4Addr, target: Ipv4Addr) -> [u8; 28] {
    let mut b = [0u8; 28];
    b[0..8].copy_from_slice(&[0, 1, 8, 0, 6, 4, 0, 1]); // Ethernet, IPv4, 6, 4, request
    b[8..14].copy_from_slice(mac);
    b[14..18].copy_from_slice(&me.octets());
    b[24..28].copy_from_slice(&target.octets());
    b
}

/// The sender's address of an ARP packet (a reply, or a machine asking or announcing): that
/// address is in use.
pub fn arp_sender(b: &[u8]) -> Option<Ipv4Addr> {
    if b.len() < 28 || b[0..6] != [0, 1, 8, 0, 6, 4] {
        return None;
    }
    let a = Ipv4Addr::new(b[14], b[15], b[16], b[17]);
    (!a.is_unspecified()).then_some(a)
}

/// The DISCOVER this server sends at start (and every few minutes) to learn whether another DHCP
/// server answers on its network: two servers giving addresses from one network give the same
/// address twice.
pub fn probe(mac: [u8; 6], xid: u32) -> Message {
    let mut m = Message::new(1, xid, mac);
    m.flags = FLAG_BROADCAST;
    m.set(opt::MESSAGE_TYPE, &[DISCOVER]);
    m.set(opt::PARAMS, &[opt::SUBNET_MASK, opt::ROUTER]);
    m
}

/// Another server's OFFER to our probe: its identifier (or the address it came from).
pub fn other_server(m: &Message, xid: u32, me: Ipv4Addr, from: Ipv4Addr) -> Option<Ipv4Addr> {
    if m.op != 2 || m.xid != xid || m.kind() != Some(OFFER) {
        return None;
    }
    let id = m.addr(opt::SERVER_ID).unwrap_or(from);
    (id != me && from != me).then_some(id)
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
