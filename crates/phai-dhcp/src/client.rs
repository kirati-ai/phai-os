//! The client of RFC 2131 4.4 (Figure 5) as a machine with no sockets: [`Client::timer`] when
//! [`Client::next`] has come, [`Client::receive`] for each message that came. Both answer with
//! [`Action`]s for the caller to carry out. Time is seconds on any clock that only goes forward.

use crate::{broadcast as bcast, class_prefix, classless_routes, opt, prefix_len, Message, Route};
use crate::{ACK, DISCOVER, FLAG_BROADCAST, NAK, OFFER, RELEASE, REQUEST};
use std::net::Ipv4Addr;

/// What a server gave.
#[derive(Debug, Clone, PartialEq)]
pub struct Lease {
    pub addr: Ipv4Addr,
    pub prefix: u8,
    /// Routes to add, the default (0.0.0.0/0) among them.
    pub routes: Vec<Route>,
    pub dns: Vec<Ipv4Addr>,
    pub domain: Option<String>,
    pub ntp: Vec<Ipv4Addr>,
    pub server: Ipv4Addr,
    /// Seconds: the lease, T1 (renew) and T2 (rebind).
    pub time: u32,
    pub t1: u32,
    pub t2: u32,
    /// When the REQUEST that won it was sent (4.4.1: the times count from there).
    pub start: f64,
}

/// The addresses of a list that a machine can have. Home routers fill an empty second DNS with
/// 0.0.0.0 (seen 2026-12-26), which to a resolver means this machine itself, where nothing answers.
fn machines(mut list: Vec<Ipv4Addr>) -> Vec<Ipv4Addr> {
    list.retain(|a| !a.is_unspecified() && !a.is_broadcast() && !a.is_multicast());
    list
}

/// The first words of a resolv.conf of ours.
pub const RESOLV_OURS: &str = "# Written by phai-dhcp from ";

/// /etc/resolv.conf for these cards' leases, the card used first being first: three name servers at most
/// (resolv.conf(5)), none twice, and one of each card's before a second of any but the first's.
/// None: they name no server.
pub fn resolv(leases: &[(&str, &Lease)]) -> Option<String> {
    let with: Vec<_> = leases.iter().filter(|(_, l)| !l.dns.is_empty()).collect();
    let (first, lease) = with.first()?;
    let own = 3 - (with.len() - 1).min(2);
    let each = with[1..].iter().filter_map(|(_, l)| l.dns.first());
    let mut servers: Vec<Ipv4Addr> = Vec::new();
    for d in lease.dns.iter().take(own).chain(each).chain(with.iter().flat_map(|(_, l)| &l.dns)) {
        if servers.len() < 3 && !servers.contains(d) {
            servers.push(*d);
        }
    }
    let search = lease.domain.as_ref().map(|d| format!("search {d}\n")).unwrap_or_default();
    let servers: String = servers.iter().map(|d| format!("nameserver {d}\n")).collect();
    Some(format!("{RESOLV_OURS}{first}'s lease\n{search}{servers}"))
}

impl Lease {
    /// A card's fixed setting (/etc/network/interfaces) in a lease's shape, with no end: put on the card and into
    /// resolv.conf by the same code.
    pub fn fixed(way: &phai_sys::ifaces::Way) -> Option<Lease> {
        let phai_sys::ifaces::Way::Fixed { address, prefix, gateway, dns } = way else { return None };
        let routes = gateway.iter().map(|g| (Ipv4Addr::UNSPECIFIED, 0, *g)).collect();
        Some(Lease { addr: *address, prefix: *prefix, routes, dns: machines(dns.clone()), domain: None, ntp: Vec::new(), server: Ipv4Addr::UNSPECIFIED, time: u32::MAX, t1: u32::MAX, t2: u32::MAX, start: 0.0 })
    }

    /// What a network on a USB cable may ask for: its own subnet, no wider than a /16, and to be the way to the rest. Routes of
    /// its own to particular places would go before every other card's however low it ranks, so a stick that says it
    /// is a network could draw this machine's traffic to itself with the lock screen on.
    pub fn from_usb(mut self) -> Option<Lease> {
        self.routes.retain(|(_, len, _)| *len == 0);
        (self.prefix >= 16).then_some(self)
    }

    pub fn broadcast(&self) -> Ipv4Addr {
        bcast(self.addr, self.prefix)
    }

    pub fn expires(&self) -> f64 {
        self.start + self.time as f64
    }

    /// From an ACK (RFC 2132: 1 mask, 3 routers, 6 DNS, 15 domain, 42 NTP, 51 lease, 58 T1,
    /// 59 T2; RFC 3442: 121 replaces 3 when both come).
    pub fn from_ack(m: &Message, start: f64) -> Option<Lease> {
        let addr = m.yiaddr;
        if addr.is_unspecified() {
            return None;
        }
        let prefix = m.addr(opt::SUBNET_MASK).and_then(prefix_len).unwrap_or_else(|| class_prefix(addr));
        let routes = match m.option(opt::CLASSLESS_ROUTES).and_then(classless_routes) {
            Some(r) => r,
            None => machines(m.addrs(opt::ROUTER)).first().map(|gw| vec![(Ipv4Addr::UNSPECIFIED, 0, *gw)]).unwrap_or_default(),
        };
        let time = m.secs_opt(opt::LEASE_TIME).unwrap_or(3600);
        let t1 = m.secs_opt(opt::T1).unwrap_or(time / 2);
        let t2 = m.secs_opt(opt::T2).unwrap_or((time as u64 * 7 / 8) as u32);
        Some(Lease {
            addr,
            prefix,
            routes,
            dns: machines(m.addrs(opt::DNS)),
            domain: m.text(opt::DOMAIN).filter(|d| !d.is_empty()),
            ntp: machines(m.addrs(opt::NTP)),
            server: m.addr(opt::SERVER_ID).unwrap_or(m.siaddr),
            time,
            t1: t1.min(t2),
            t2: t2.min(time),
            start,
        })
    }

    /// Kept between runs as `key value` lines, with times on the wall clock (Unix seconds).
    pub fn to_text(&self, now: f64, now_unix: f64) -> String {
        let mut s = format!(
            "address {}/{}\nserver {}\nlease {}\nt1 {}\nt2 {}\nstart_unix {:.0}\n",
            self.addr,
            self.prefix,
            self.server,
            self.time,
            self.t1,
            self.t2,
            now_unix - (now - self.start)
        );
        for (d, l, g) in &self.routes {
            s.push_str(&format!("route {d}/{l} {g}\n"));
        }
        for d in &self.dns {
            s.push_str(&format!("dns {d}\n"));
        }
        if let Some(d) = &self.domain {
            s.push_str(&format!("domain {d}\n"));
        }
        for n in &self.ntp {
            s.push_str(&format!("ntp {n}\n"));
        }
        s
    }

    pub fn from_text(t: &str, now: f64, now_unix: f64) -> Option<Lease> {
        let mut l = Lease {
            addr: Ipv4Addr::UNSPECIFIED,
            prefix: 0,
            routes: Vec::new(),
            dns: Vec::new(),
            domain: None,
            ntp: Vec::new(),
            server: Ipv4Addr::UNSPECIFIED,
            time: 0,
            t1: 0,
            t2: 0,
            start: 0.0,
        };
        for line in t.lines() {
            let mut w = line.split_whitespace();
            match (w.next()?, w.next()) {
                ("address", Some(v)) => {
                    let (a, p) = v.split_once('/')?;
                    l.addr = a.parse().ok()?;
                    l.prefix = p.parse().ok()?;
                }
                ("server", Some(v)) => l.server = v.parse().ok()?,
                ("lease", Some(v)) => l.time = v.parse().ok()?,
                ("t1", Some(v)) => l.t1 = v.parse().ok()?,
                ("t2", Some(v)) => l.t2 = v.parse().ok()?,
                ("start_unix", Some(v)) => l.start = now - (now_unix - v.parse::<f64>().ok()?),
                ("route", Some(v)) => {
                    let (d, p) = v.split_once('/')?;
                    l.routes.push((d.parse().ok()?, p.parse().ok()?, w.next()?.parse().ok()?));
                }
                ("dns", Some(v)) => l.dns.extend(machines(vec![v.parse().ok()?])),
                ("domain", Some(v)) => l.domain = Some(v.to_string()),
                ("ntp", Some(v)) => l.ntp.push(v.parse().ok()?),
                _ => {}
            }
        }
        (!l.addr.is_unspecified() && l.time > 0).then_some(l)
    }
}

/// The states of Figure 5.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Init,
    Selecting,
    Requesting,
    Bound,
    Renewing,
    Rebinding,
    InitReboot,
    Rebooting,
}

/// What the caller is to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Send to the server at this address, or broadcast (to 255.255.255.255:67) when None.
    Send(Message, Option<Ipv4Addr>),
    /// Put this lease on the interface (address, routes, DNS); it replaces any before it.
    Configure(Lease),
    /// Take this lease off.
    Deconfigure(Lease),
}

pub struct Client {
    pub state: State,
    pub chaddr: [u8; 6],
    pub hostname: Option<String>,
    pub lease: Option<Lease>,
    xid: u32,
    offer: Option<(Ipv4Addr, Ipv4Addr)>,
    /// When this exchange began (for `secs`, 2) and when its REQUEST went (for the lease's start).
    began: f64,
    sent: f64,
    tries: u32,
    next: f64,
    rng: u64,
}

impl Client {
    pub fn new(chaddr: [u8; 6], hostname: Option<String>, seed: u64) -> Client {
        let mut c = Client {
            state: State::Init,
            chaddr,
            hostname,
            lease: None,
            xid: 0,
            offer: None,
            began: 0.0,
            sent: 0.0,
            tries: 0,
            next: 0.0,
            rng: seed | 1,
        };
        c.xid = c.random() as u32;
        c
    }

    /// Starts from a lease kept from before (a reboot, the cable back): INIT-REBOOT (3.2).
    pub fn with_lease(mut self, lease: Lease) -> Client {
        self.lease = Some(lease);
        self.state = State::InitReboot;
        self
    }

    /// When [`Client::timer`] wants calling.
    pub fn next(&self) -> f64 {
        self.next
    }

    /// Whether an answer may come: in every state but BOUND, where nothing was asked and what comes is discarded (Figure 5).
    pub fn awaits(&self) -> bool {
        self.state != State::Bound
    }

    fn random(&mut self) -> u64 {
        // xorshift64*: enough for xids and the ±1 s of 4.1, seeded from the kernel.
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        self.rng.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    /// 4.1: 4 s, then 8, 16, 32, 64, each ±1 s at random.
    fn backoff(&mut self) -> f64 {
        let base = (4u64 << self.tries.min(4)) as f64;
        let jitter = (self.random() % 2001) as f64 / 1000.0 - 1.0;
        base + jitter
    }

    fn message(&self, kind: u8, now: f64) -> Message {
        let mut m = Message::new(1, self.xid, self.chaddr);
        m.secs = (now - self.began).clamp(0.0, 65535.0) as u16;
        m.set(opt::MESSAGE_TYPE, &[kind]);
        let mut id = vec![1u8]; // hardware type 1, then the MAC (RFC 2132 9.14)
        id.extend_from_slice(&self.chaddr);
        m.set(opt::CLIENT_ID, &id);
        if kind == DISCOVER || kind == REQUEST {
            m.set(opt::MAX_SIZE, &1500u16.to_be_bytes());
            m.set(
                opt::PARAMS,
                &[opt::SUBNET_MASK, opt::CLASSLESS_ROUTES, opt::ROUTER, opt::DNS, opt::DOMAIN, opt::BROADCAST, opt::NTP, opt::LEASE_TIME, opt::T1, opt::T2],
            );
            if let Some(h) = &self.hostname {
                m.set(opt::HOSTNAME, h.as_bytes());
            }
        }
        m
    }

    fn restart(&mut self, now: f64, wait: f64) {
        self.state = State::Init;
        self.offer = None;
        self.tries = 0;
        self.next = now + wait;
    }

    /// The time has come ([`Client::next`]): send, send again, or move on (4.4.5).
    pub fn timer(&mut self, now: f64) -> Vec<Action> {
        if now < self.next {
            return Vec::new();
        }
        match self.state {
            State::Init | State::Selecting => {
                if self.state == State::Init {
                    self.xid = self.random() as u32;
                    self.began = now;
                    self.tries = 0;
                    self.state = State::Selecting;
                }
                let mut m = self.message(DISCOVER, now);
                m.flags = FLAG_BROADCAST;
                self.next = now + self.backoff();
                self.tries += 1;
                vec![Action::Send(m, None)]
            }
            State::Requesting => {
                if self.tries >= 4 {
                    self.restart(now, 0.0);
                    return self.timer(now);
                }
                let (addr, server) = self.offer.expect("an offer in REQUESTING");
                let m = self.selecting_request(addr, server, now);
                self.sent = now;
                self.next = now + self.backoff();
                self.tries += 1;
                vec![Action::Send(m, None)]
            }
            State::InitReboot | State::Rebooting => {
                if self.state == State::InitReboot {
                    self.xid = self.random() as u32;
                    self.began = now;
                    self.tries = 0;
                    self.state = State::Rebooting;
                }
                if self.tries >= 2 {
                    // No server answered: start over rather than keep an address unconfirmed.
                    self.restart(now, 0.0);
                    return self.timer(now);
                }
                let addr = self.lease.as_ref().map(|l| l.addr).unwrap_or(Ipv4Addr::UNSPECIFIED);
                let mut m = self.message(REQUEST, now);
                m.flags = FLAG_BROADCAST;
                m.set(opt::REQUESTED_IP, &addr.octets());
                self.sent = now;
                self.next = now + self.backoff();
                self.tries += 1;
                vec![Action::Send(m, None)]
            }
            State::Bound | State::Renewing | State::Rebinding => {
                let Some(l) = self.lease.clone() else {
                    self.restart(now, 0.0);
                    return Vec::new();
                };
                let (t2, end) = (l.start + l.t2 as f64, l.expires());
                if now >= end {
                    // 4.4.5: the lease ran out with no answer.
                    self.lease = None;
                    self.restart(now, 0.0);
                    let mut out = vec![Action::Deconfigure(l)];
                    out.extend(self.timer(now)); // and straight back to DISCOVER
                    return out;
                }
                if self.state == State::Bound {
                    self.state = State::Renewing;
                    self.xid = self.random() as u32;
                    self.began = now;
                }
                if self.state == State::Renewing && now >= t2 {
                    self.state = State::Rebinding;
                }
                let mut m = self.message(REQUEST, now);
                m.ciaddr = l.addr;
                self.sent = now;
                // 4.4.5: send again at half the time left, but not under 60 s.
                let (to, limit) = if self.state == State::Renewing { (Some(l.server), t2) } else { (None, end) };
                self.next = (now + ((limit - now) / 2.0).max(60.0)).min(limit);
                vec![Action::Send(m, to)]
            }
        }
    }

    fn selecting_request(&self, addr: Ipv4Addr, server: Ipv4Addr, now: f64) -> Message {
        let mut m = self.message(REQUEST, now);
        m.flags = FLAG_BROADCAST;
        m.set(opt::REQUESTED_IP, &addr.octets());
        m.set(opt::SERVER_ID, &server.octets());
        m
    }

    /// A message came to port 68.
    pub fn receive(&mut self, m: &Message, now: f64) -> Vec<Action> {
        if m.op != 2 || m.xid != self.xid || m.chaddr != self.chaddr {
            return Vec::new();
        }
        let kind = m.kind();
        match (self.state, kind) {
            (State::Selecting, Some(OFFER)) => {
                let Some(server) = m.addr(opt::SERVER_ID) else { return Vec::new() };
                if m.yiaddr.is_unspecified() {
                    return Vec::new();
                }
                // The first offer is taken (4.4.1 lets the client choose; the first is what most do).
                self.offer = Some((m.yiaddr, server));
                self.state = State::Requesting;
                self.tries = 0;
                self.next = now;
                self.timer(now)
            }
            (State::Requesting, Some(ACK)) if self.offer.map(|o| Some(o.1)) == Some(m.addr(opt::SERVER_ID)) => self.bound(m),
            (State::Rebooting | State::Renewing | State::Rebinding, Some(ACK)) => self.bound(m),
            (State::Requesting, Some(NAK)) => {
                self.restart(now, 2.0);
                Vec::new()
            }
            (State::Rebooting | State::Renewing | State::Rebinding, Some(NAK)) => {
                // 3.2, 4.4.5: the address is no longer ours.
                let old = self.lease.take();
                self.restart(now, 0.0);
                old.map(Action::Deconfigure).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    fn bound(&mut self, m: &Message) -> Vec<Action> {
        let Some(mut l) = Lease::from_ack(m, self.sent) else { return Vec::new() };
        if l.server.is_unspecified() {
            if let Some(old) = &self.lease {
                l.server = old.server;
            }
        }
        self.state = State::Bound;
        self.tries = 0;
        self.next = l.start + l.t1 as f64;
        let mut out = Vec::new();
        if let Some(old) = &self.lease {
            if old.addr != l.addr || old.prefix != l.prefix {
                out.push(Action::Deconfigure(old.clone()));
            }
        }
        self.lease = Some(l.clone());
        out.push(Action::Configure(l));
        out
    }

    /// The cable came back (or Wi-Fi joined again): check the lease we had (3.2), or start over.
    pub fn link_up(&mut self, now: f64) -> Vec<Action> {
        self.state = if self.lease.is_some() { State::InitReboot } else { State::Init };
        self.tries = 0;
        self.next = now;
        self.timer(now)
    }

    /// Giving the address back (4.4.6) when told to stop.
    pub fn release(&mut self, now: f64) -> Vec<Action> {
        let Some(l) = self.lease.take() else { return Vec::new() };
        let mut m = self.message(RELEASE, now);
        m.ciaddr = l.addr;
        m.set(opt::SERVER_ID, &l.server.octets());
        self.restart(now, 0.0);
        vec![Action::Send(m, Some(l.server)), Action::Deconfigure(l)]
    }
}
