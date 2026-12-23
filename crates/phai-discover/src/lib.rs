//! Finding each other on a LAN without knowing addresses (docs/blueprint.md 2.2): a Phai Server
//! answers for `<hostname>.local` with Multicast DNS (RFC 6762) and offers its pages as DNS-SD
//! services (RFC 6763), `_http._tcp` for any browser and `_phai._tcp` for Phai machines. Messages
//! are RFC 1035's ([`dns`]).
//!
//! What it answers is worked out by [`Responder::answer`], on messages, so it is tested anywhere;
//! [`net`] (Linux) does the sockets.

pub mod dns;
pub mod here;
#[cfg(unix)]
pub mod net;

use dns::{Data, Message, Name, Question, Record};
pub use here::{Addr6, Carriers, Here};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The mDNS group and port (RFC 6762 3); the IPv6 group is link-local, FF02::FB.
pub const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
pub const GROUP6: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0xfb);
pub const PORT: u16 = 5353;

/// TTLs of RFC 6762 10: 120 s for records tied to a host name, 75 minutes for the others.
pub const TTL_HOST: u32 = 120;
pub const TTL_OTHER: u32 = 4500;

/// One service offered (RFC 6763 4.1): `<instance>.<service>.local` on `port`, with TXT strings.
#[derive(Debug, Clone, PartialEq)]
pub struct Service {
    /// `_http._tcp`
    pub kind: String,
    pub port: u16,
    pub txt: Vec<String>,
    /// Its own instance name (a printer's, "เครื่องพิมพ์ชั้น 2 @ phai"); empty: the machine's.
    pub instance: String,
    /// Subtypes it is also found by (RFC 6763 7.1): `_print` makes `_print._sub._ipp._tcp`.
    pub subtypes: Vec<String>,
}

/// What this machine answers for.
#[derive(Debug, Clone)]
pub struct Responder {
    /// The host name without `.local`.
    pub host: String,
    /// The instance name of every service: people read it (RFC 6763 4.1.1), UTF-8.
    pub instance: String,
    pub services: Vec<Service>,
}

fn local(name: &str) -> Name {
    Name::new(&format!("{name}.local"))
}

impl Responder {
    /// A Phai Server named `host`: its admin pages as `_http._tcp` and `_phai._tcp` on `port`.
    pub fn phai_server(host: &str, port: u16, version: &str) -> Responder {
        Responder {
            host: host.to_string(),
            instance: format!("Phai Server {host}"),
            services: vec![
                Service { kind: "_http._tcp".into(), port, txt: vec!["path=/phai/".into()], instance: String::new(), subtypes: vec![] },
                Service { kind: "_phai._tcp".into(), port, txt: vec!["path=/phai/".into(), format!("version={version}"), "edition=server".into()], instance: String::new(), subtypes: vec![] },
            ],
        }
    }

    pub fn host_name(&self) -> Name {
        local(&self.host)
    }

    fn instance_name(&self, s: &Service) -> Name {
        Name::with_instance(if s.instance.is_empty() { &self.instance } else { &s.instance }, &local(&s.kind))
    }

    /// The subtype PTRs of a service: `_print._sub._ipp._tcp.local` to its instance.
    fn sub_ptrs(&self, s: &Service) -> Vec<Record> {
        s.subtypes.iter().map(|sub| Record { name: local(&format!("{sub}._sub.{}", s.kind)), flush: false, ttl: TTL_OTHER, data: Data::Ptr(self.instance_name(s)) }).collect()
    }

    /// The host's address records: A for IPv4, AAAA for IPv6 (RFC 3596).
    fn a_records(&self, addrs: &[IpAddr]) -> Vec<Record> {
        addrs
            .iter()
            .map(|ip| Record {
                name: self.host_name(),
                flush: true,
                ttl: TTL_HOST,
                data: match ip {
                    IpAddr::V4(a) => Data::A(*a),
                    IpAddr::V6(a) => Data::Aaaa(*a),
                },
            })
            .collect()
    }

    fn records_of(&self, addrs: &[IpAddr], v6: bool) -> Vec<Record> {
        let some: Vec<IpAddr> = addrs.iter().copied().filter(|a| a.is_ipv6() == v6).collect();
        self.a_records(&some)
    }

    fn srv_txt(&self, s: &Service) -> [Record; 2] {
        let name = self.instance_name(s);
        [
            Record { name: name.clone(), flush: true, ttl: TTL_HOST, data: Data::Srv { priority: 0, weight: 0, port: s.port, target: self.host_name() } },
            Record { name, flush: true, ttl: TTL_OTHER, data: Data::Txt(s.txt.iter().map(|t| t.as_bytes().to_vec()).collect()) },
        ]
    }

    fn ptr(&self, s: &Service) -> Record {
        Record { name: local(&s.kind), flush: false, ttl: TTL_OTHER, data: Data::Ptr(self.instance_name(s)) }
    }

    /// The goodbye for services no longer offered (RFC 6762 10.1): their PTR, SRV and TXT with a
    /// TTL of 0 (the host's address stays).
    pub fn goodbye(&self, gone: &[Service]) -> Vec<Record> {
        let mut out = Vec::new();
        for s in gone {
            out.push(self.ptr(s));
            out.extend(self.sub_ptrs(s));
            out.extend(self.srv_txt(s));
        }
        for r in &mut out {
            r.ttl = 0;
        }
        out
    }

    /// Every record this machine has: for announcing (RFC 6762 8.3).
    pub fn all_records(&self, addrs: &[IpAddr]) -> Vec<Record> {
        let mut out = self.a_records(addrs);
        for s in &self.services {
            out.push(self.ptr(s));
            out.extend(self.sub_ptrs(s));
            out.extend(self.srv_txt(s));
            let meta = Record { name: Name::new("_services._dns-sd._udp.local"), flush: false, ttl: TTL_OTHER, data: Data::Ptr(local(&s.kind)) };
            if !out.contains(&meta) {
                out.push(meta);
            }
        }
        out
    }

    /// The records that answer `q`, and the additional ones a DNS-SD reader will want next
    /// (RFC 6763 12: SRV, TXT and the address with a PTR; the address with an SRV).
    fn answer_one(&self, q: &Question, addrs: &[IpAddr]) -> (Vec<Record>, Vec<Record>) {
        let any = q.qtype == dns::TYPE_ANY;
        let (mut ans, mut add) = (Vec::new(), Vec::new());
        if q.name == self.host_name() {
            // RFC 6762 6.2: an A asked brings the AAAA along as additional records, and the other way
            if any {
                ans.extend(self.a_records(addrs));
            } else if q.qtype == dns::TYPE_A || q.qtype == dns::TYPE_AAAA {
                let v6 = q.qtype == dns::TYPE_AAAA;
                ans.extend(self.records_of(addrs, v6));
                if !ans.is_empty() {
                    add.extend(self.records_of(addrs, !v6));
                }
            }
            return (ans, add);
        }
        if q.name == Name::new("_services._dns-sd._udp.local") && (q.qtype == dns::TYPE_PTR || any) {
            let mut kinds: Vec<&str> = Vec::new();
            for s in &self.services {
                if !kinds.contains(&s.kind.as_str()) {
                    kinds.push(&s.kind);
                    ans.push(Record { name: q.name.clone(), flush: false, ttl: TTL_OTHER, data: Data::Ptr(local(&s.kind)) });
                }
            }
            return (ans, add);
        }
        for s in &self.services {
            if q.name == local(&s.kind) && (q.qtype == dns::TYPE_PTR || any) {
                ans.push(self.ptr(s));
                add.extend(self.srv_txt(s));
                add.extend(self.a_records(addrs));
            } else if (q.qtype == dns::TYPE_PTR || any) && self.sub_ptrs(s).iter().any(|r| r.name == q.name) {
                ans.extend(self.sub_ptrs(s).into_iter().filter(|r| r.name == q.name));
                add.extend(self.srv_txt(s));
                add.extend(self.a_records(addrs));
            } else if q.name == self.instance_name(s) {
                let [srv, txt] = self.srv_txt(s);
                if q.qtype == dns::TYPE_SRV || any {
                    ans.push(srv);
                    add.extend(self.a_records(addrs));
                }
                if q.qtype == dns::TYPE_TXT || any {
                    ans.push(txt);
                }
            }
        }
        (ans, add)
    }

    /// The response to a query, or `None` when nothing in it is ours (then nothing is sent:
    /// RFC 6762 6 never answers with "no"). `legacy` is a query from a port other than 5353
    /// (RFC 6762 6.7): its id and questions come back, and TTLs are at most 10 s.
    pub fn answer(&self, query: &Message, addrs: &[IpAddr], legacy: bool) -> Option<Message> {
        if query.is_response() || query.flags & 0x7800 != 0 {
            return None; // responses, and opcodes other than a standard query (RFC 6762 18.3)
        }
        let mut answers: Vec<Record> = Vec::new();
        let mut additional: Vec<Record> = Vec::new();
        for q in &query.questions {
            let (a, b) = self.answer_one(q, addrs);
            answers.extend(a);
            additional.extend(b);
        }
        if answers.is_empty() {
            return None;
        }
        // Known-answer suppression (RFC 6762 7.1): a record the asker already holds with at least
        // half its TTL left is not sent again.
        answers.retain(|r| !query.answers.iter().any(|k| k.name == r.name && k.data == r.data && k.ttl >= r.ttl / 2));
        if answers.is_empty() {
            return None;
        }
        additional.retain(|r| !answers.contains(r));
        let mut seen = Vec::new();
        additional.retain(|r| {
            let new = !seen.contains(r);
            seen.push(r.clone());
            new
        });
        let mut m = Message { id: 0, flags: dns::FLAG_RESPONSE | dns::FLAG_AUTHORITATIVE, answers, additional, ..Message::default() };
        if legacy {
            m.id = query.id;
            m.questions = query.questions.clone();
            for r in m.answers.iter_mut().chain(m.additional.iter_mut()) {
                r.ttl = r.ttl.min(10);
                r.flush = false; // RFC 6762 6.7: no cache-flush bit to a legacy resolver
            }
        }
        Some(m)
    }

    /// The probe of RFC 6762 8.1: "is anyone using my host name?", with the record proposed.
    pub fn probe(&self, addrs: &[IpAddr]) -> Message {
        Message {
            questions: vec![Question { name: self.host_name(), qtype: dns::TYPE_ANY, unicast: true }],
            authority: self.a_records(addrs),
            ..Message::default()
        }
    }

    /// Whether `m` (a response from another machine) claims our host name with other data: a
    /// conflict (RFC 6762 9).
    pub fn conflicts(&self, m: &Message, addrs: &[IpAddr]) -> bool {
        m.is_response()
            && m.answers.iter().chain(&m.additional).any(|r| {
                r.name == self.host_name()
                    && match r.data {
                        Data::A(ip) => !addrs.contains(&IpAddr::V4(ip)),
                        Data::Aaaa(ip) => !addrs.contains(&IpAddr::V6(ip)),
                        _ => false,
                    }
            })
    }
}

/// A query for `name` (`_phai._tcp.local` to find Phai machines).
pub fn query(name: &str, qtype: u16) -> Message {
    Message { questions: vec![Question { name: Name::new(name), qtype, unicast: false }], ..Message::default() }
}

/// The addresses a response gives for `name` (`office.local`): its A and AAAA records, in the
/// answers or the additional records, any case of the name. A query (not a response) gives none.
pub fn addresses_named(m: &Message, name: &str) -> Vec<IpAddr> {
    if m.flags & dns::FLAG_RESPONSE == 0 {
        return Vec::new();
    }
    let want = Name::new(name);
    m.answers
        .iter()
        .chain(&m.additional)
        .filter(|r| r.name == want)
        .filter_map(|r| match r.data {
            Data::A(a) => Some(IpAddr::V4(a)),
            Data::Aaaa(a) => Some(IpAddr::V6(a)),
            _ => None,
        })
        .collect()
}

/// The most IPv6 addresses kept for one machine found.
pub const MAX_ADDRS6: usize = 8;

/// The address to use from `all`: a wider one (global, unique-local) when `wide_ok`, else, and when
/// there is none, the link-local one.
fn choose6(all: &[Ipv6Addr], wide_ok: bool) -> Option<Ipv6Addr> {
    let wide = all.iter().find(|ip| !here::is_link_local(ip));
    let near = all.iter().find(|ip| here::is_link_local(ip));
    if wide_ok { wide.or(near) } else { near.or(wide) }.copied()
}

/// The most machines [`gather`] keeps: a network flooding answers with new names costs no more.
pub const MAX_FOUND: usize = 256;

/// A Phai machine found by [`net::browse`]: its instance name, host, addresses and port.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub instance: String,
    pub host: String,
    pub addr: Option<Ipv4Addr>,
    /// Its IPv6 address to use: a global or unique-local one when it gave one and this machine can
    /// reach it ([`Found::heard_on`]), else its link-local one.
    pub addr6: Option<Ipv6Addr>,
    /// Every IPv6 address it gave (at most [`MAX_ADDRS6`]), `addr6` chosen from them.
    pub addrs6: Vec<Ipv6Addr>,
    /// The interface the answer came in on ("" when not known): a link-local `addr6` is reached
    /// only through it (its zone, RFC 4007 11).
    pub link: String,
    pub port: u16,
    pub txt: Vec<String>,
}

impl Found {
    /// Where to reach it, as people and URLs write it: `10.9.0.1:80`, `[fd00::1]:80` or
    /// `[fe80::1%eth1]:80` (IPv4 first; `?:80` when no address came).
    pub fn place(&self) -> String {
        match (self.addr, self.addr6) {
            (Some(ip), _) => format!("{ip}:{}", self.port),
            (None, Some(ip)) if here::is_link_local(&ip) && !self.link.is_empty() => format!("[{ip}%{}]:{}", self.link, self.port),
            (None, Some(ip)) => format!("[{ip}]:{}", self.port),
            (None, None) => format!("?:{}", self.port),
        }
    }

    /// Heard on interface `link` of a machine `here`: the link is kept (a link-local address's zone),
    /// and an IPv4 address is let go when `here` has no IPv4 address on that link: a responder answers
    /// with every address of its link (RFC 6762 6.2), and an IPv4 one is out of reach of a machine
    /// that is on that link only by IPv6. An unknown link ("") changes nothing.
    /// The same for IPv6: a global or unique-local address is taken only when `here` has one of its
    /// own on that link (else nothing routes to it, and the link-local address is taken).
    pub fn heard_on(&mut self, link: &str, here: &Here) {
        self.link = link.to_string();
        if link.is_empty() {
            return;
        }
        if !here.v4.iter().any(|a| a.3 == link) {
            self.addr = None;
        }
        let wide_ok = here.v6.iter().any(|a| a.link == link && !a.link_local());
        self.addr6 = choose6(&self.addrs6, wide_ok);
    }

    /// The IPv6 address as text, with its zone when it is link-local: `fe80::1%eth1`.
    pub fn addr6_text(&self) -> Option<String> {
        self.addr6.map(|ip| if here::is_link_local(&ip) && !self.link.is_empty() { format!("{ip}%{}", self.link) } else { ip.to_string() })
    }

    /// Takes what `other` (the same machine heard again, maybe over the other family or another
    /// link) knows and this does not; a link-local IPv6 address gives way to a wider one.
    pub fn merge(&mut self, other: Found) {
        if self.host.is_empty() {
            self.host = other.host;
        }
        if self.port == 0 {
            self.port = other.port;
        }
        if self.txt.is_empty() {
            self.txt = other.txt;
        }
        if self.addr.is_none() {
            self.addr = other.addr;
        }
        for ip in &other.addrs6 {
            if !self.addrs6.contains(ip) && self.addrs6.len() < MAX_ADDRS6 {
                self.addrs6.push(*ip);
            }
        }
        let wider = |a: &Option<Ipv6Addr>| a.is_some_and(|ip| !here::is_link_local(&ip));
        if other.addr6.is_some() && (self.addr6.is_none() || (!wider(&self.addr6) && wider(&other.addr6))) {
            self.addr6 = other.addr6;
            self.link = other.link;
        } else if self.link.is_empty() && self.addr6.is_none() {
            self.link = other.link;
        }
    }
}

/// Adds `f` to `out`: merged into the machine of the same instance name, or new while fewer than
/// [`MAX_FOUND`] are known.
pub fn gather(out: &mut Vec<Found>, f: Found) {
    if let Some(o) = out.iter_mut().find(|o| o.instance == f.instance) {
        o.merge(f);
    } else if out.len() < MAX_FOUND {
        out.push(f);
    }
}

/// [`found_in`] a response; none in a question, whose known answers (RFC 6762 7.1) are what its asker holds, without
/// a port or an address.
pub fn found_in_answer(m: &Message, kind: &str) -> Vec<Found> {
    if m.flags & dns::FLAG_RESPONSE == 0 {
        return Vec::new();
    }
    found_in(m, kind)
}

/// The services of kind `kind` (`_phai._tcp`) in a response.
pub fn found_in(m: &Message, kind: &str) -> Vec<Found> {
    let all: Vec<&Record> = m.answers.iter().chain(&m.additional).collect();
    let mut out = Vec::new();
    for r in &all {
        if let Data::Ptr(inst) = &r.data {
            if r.name != local(kind) {
                continue;
            }
            let mut f = Found { instance: inst.0.first().cloned().unwrap_or_default(), ..Found::default() };
            for x in &all {
                if x.name != *inst {
                    continue;
                }
                match &x.data {
                    Data::Srv { port, target, .. } => {
                        f.port = *port;
                        f.host = target.to_text();
                        f.addr = all.iter().find_map(|a| match a.data {
                            Data::A(ip) if a.name == *target => Some(ip),
                            _ => None,
                        });
                        f.addrs6 = Vec::new();
                        for a in &all {
                            if let Data::Aaaa(ip) = a.data {
                                if a.name == *target && !f.addrs6.contains(&ip) && f.addrs6.len() < MAX_ADDRS6 {
                                    f.addrs6.push(ip);
                                }
                            }
                        }
                        f.addr6 = choose6(&f.addrs6, true);
                    }
                    Data::Txt(t) => f.txt = t.iter().map(|s| String::from_utf8_lossy(s).into_owned()).collect(),
                    _ => {}
                }
            }
            out.push(f);
        }
    }
    out
}

/// This machine's IPv4 addresses with their networks, from `/proc/net/fib_trie` (the addresses,
/// as `/32 host LOCAL` entries) and `/proc/net/route` (the networks, in hexadecimal, little-end
/// first as the kernel prints them). Loopback is left out.
pub fn parse_addresses(fib_trie: &str, route: &str) -> Vec<(Ipv4Addr, Ipv4Addr, u8)> {
    let ips = local_ips(fib_trie);
    with_links(ips, route).into_iter().map(|(ip, net, bits, _)| (ip, net, bits)).collect()
}

/// The IPv4 addresses `/proc/net/fib_trie` holds as `/32 host LOCAL`, loopback left out.
fn local_ips(fib_trie: &str) -> Vec<Ipv4Addr> {
    let mut ips: Vec<Ipv4Addr> = Vec::new();
    let mut last: Option<Ipv4Addr> = None;
    for line in fib_trie.lines() {
        let t = line.trim_start_matches([' ', '|', '+', '-']).trim();
        if let Ok(ip) = t.parse::<Ipv4Addr>() {
            last = Some(ip);
        } else if t.contains("/32 host LOCAL") {
            if let Some(ip) = last {
                if !ip.is_loopback() && !ips.contains(&ip) {
                    ips.push(ip);
                }
            }
        }
    }
    ips
}

/// The addresses with their networks and the interface each network is on (`/proc/net/route`'s
/// first column; empty when no route says).
fn with_links(ips: Vec<Ipv4Addr>, route: &str) -> Vec<(Ipv4Addr, Ipv4Addr, u8, String)> {
    let hex = |s: &str| u32::from_str_radix(s, 16).ok().map(|v| Ipv4Addr::from(v.swap_bytes()));
    let nets: Vec<(Ipv4Addr, Ipv4Addr, String)> = route
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            Some((hex(f.get(1)?)?, hex(f.get(7)?)?, f.first()?.to_string()))
        })
        .filter(|(_, mask, _)| !mask.is_unspecified())
        .collect();
    ips.into_iter()
        .map(|ip| {
            let (net, mask, link) = nets.iter().find(|(net, mask, _)| u32::from(ip) & u32::from(*mask) == u32::from(*net)).cloned().unwrap_or((ip, Ipv4Addr::BROADCAST, String::new()));
            (ip, net, u32::from(mask).count_ones() as u8, link)
        })
        .collect()
}

/// The addresses of `mine` that share a network with `peer`. None when none does: an address of
/// another network would send the asker somewhere it cannot reach (it asks again a second later,
/// by when a new address has been seen); only a machine that knows no networks at all gives all.
pub fn addresses_for(mine: &[(Ipv4Addr, Ipv4Addr, u8)], peer: Ipv4Addr) -> Vec<Ipv4Addr> {
    let same: Vec<Ipv4Addr> = mine.iter().filter(|(_, net, bits)| {
        let mask = if *bits == 0 { 0 } else { u32::MAX << (32 - *bits as u32) };
        u32::from(peer) & mask == u32::from(*net)
    }).map(|(ip, _, _)| *ip).collect();
    if same.is_empty() && mine.iter().all(|(_, _, bits)| *bits == 32) {
        mine.iter().map(|(ip, _, _)| *ip).collect()
    } else {
        same
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IP: Ipv4Addr = Ipv4Addr::new(192, 168, 56, 101);

    #[test]
    fn a_service_going_says_goodbye() {
        let me = Responder::phai_server("phai", 80, "0.1.0");
        let smb = Service { kind: "_smb._tcp".into(), port: 445, txt: vec![], instance: String::new(), subtypes: vec![] };
        let g = me.goodbye(&[smb]);
        assert!(!g.is_empty() && g.iter().all(|r| r.ttl == 0));
        assert!(g.iter().any(|r| r.name == Name::new("_smb._tcp.local") && matches!(&r.data, Data::Ptr(n) if *n == Name::with_instance("Phai Server phai", &Name::new("_smb._tcp.local")))));
        assert!(g.iter().any(|r| matches!(r.data, Data::Srv { port: 445, .. })));
        assert!(!g.iter().any(|r| matches!(r.data, Data::A(_))), "the host stays");
    }

    fn me() -> Responder {
        Responder::phai_server("phai", 80, "0.1.0")
    }

    fn ask(name: &str, qtype: u16) -> Option<Message> {
        me().answer(&query(name, qtype), &[IP.into()], false)
    }

    #[test]
    fn host_name_answers() {
        let m = ask("PHAI.local", dns::TYPE_A).expect("case does not matter");
        assert_eq!(m.flags, 0x8400);
        assert_eq!(m.id, 0);
        assert!(m.questions.is_empty(), "RFC 6762 6: no questions in a multicast response");
        assert_eq!(m.answers, vec![Record { name: Name::new("phai.local"), flush: true, ttl: 120, data: Data::A(IP) }]);
        assert!(ask("other.local", dns::TYPE_A).is_none(), "not ours: silence");
        assert!(ask("phai.local", dns::TYPE_AAAA).is_none(), "no IPv6 address: nothing");
    }

    #[test]
    fn ipv6_addresses_answer_too() {
        let ll: std::net::Ipv6Addr = "fe80::a00:27ff:fe4e:66a1".parse().unwrap();
        let both = [IpAddr::V4(IP), IpAddr::V6(ll)];
        let a = |qtype| me().answer(&query("phai.local", qtype), &both, false).unwrap();
        // RFC 6762 6.2: the other family comes along as additional records
        let m = a(dns::TYPE_AAAA);
        assert_eq!(m.answers.iter().map(|r| r.data.clone()).collect::<Vec<_>>(), vec![Data::Aaaa(ll)]);
        assert_eq!(m.additional.iter().map(|r| r.data.clone()).collect::<Vec<_>>(), vec![Data::A(IP)]);
        let m = a(dns::TYPE_A);
        assert_eq!((m.answers.len(), m.additional.len()), (1, 1));
        assert!(matches!(m.additional[0].data, Data::Aaaa(_)));
        assert_eq!(a(dns::TYPE_ANY).answers.len(), 2);
        // a service's SRV brings both addresses
        let srv = me().answer(&query("Phai Server phai._http._tcp.local", dns::TYPE_SRV), &both, false).unwrap();
        assert_eq!(srv.additional.len(), 2);
        // an IPv6-only link: AAAA answered, nothing to add, and A not answered at all
        let only = [IpAddr::V6(ll)];
        let m = me().answer(&query("phai.local", dns::TYPE_AAAA), &only, false).unwrap();
        assert!(m.additional.is_empty());
        assert!(me().answer(&query("phai.local", dns::TYPE_A), &only, false).is_none());
        // the probe proposes both; another machine's AAAA for our name is a conflict
        assert_eq!(me().probe(&both).authority.len(), 2);
        let mut other = Message { flags: 0x8400, ..Message::default() };
        other.answers.push(Record { name: Name::new("phai.local"), flush: true, ttl: 120, data: Data::Aaaa("fe80::99".parse().unwrap()) });
        assert!(me().conflicts(&other, &both));
        other.answers[0].data = Data::Aaaa(ll);
        assert!(!me().conflicts(&other, &both));
    }

    #[test]
    fn dns_sd_browsing() {
        let m = ask("_phai._tcp.local", dns::TYPE_PTR).unwrap();
        let found = found_in(&dns::parse(&m.to_bytes()).unwrap(), "_phai._tcp");
        assert_eq!(found, vec![Found { instance: "Phai Server phai".into(), host: "phai.local".into(), addr: Some(IP), port: 80, txt: vec!["path=/phai/".into(), "version=0.1.0".into(), "edition=server".into()], ..Found::default() }]);
        // from 5353 others' questions are heard too: their known answers (RFC 6762 7.1) are no find
        assert_eq!(found_in_answer(&m, "_phai._tcp"), found);
        let asked = Message { flags: 0, ..m.clone() };
        assert!(found_in_answer(&asked, "_phai._tcp").is_empty());
        let types = ask("_services._dns-sd._udp.local", dns::TYPE_PTR).unwrap();
        assert_eq!(types.answers.len(), 2);
        let srv = ask("Phai Server phai._http._tcp.local", dns::TYPE_SRV).unwrap();
        assert!(matches!(srv.answers[0].data, Data::Srv { port: 80, .. }));
        assert_eq!(srv.additional.len(), 1, "the address comes along");
    }

    #[test]
    fn browsing_finds_ipv6_addresses_too() {
        let ll: Ipv6Addr = "fe80::5054:ff:fe0a:901".parse().unwrap();
        let ula: Ipv6Addr = "fd00:9::1".parse().unwrap();
        let found = |addrs: &[IpAddr]| {
            let m = me().answer(&query("_phai._tcp.local", dns::TYPE_PTR), addrs, false).unwrap();
            found_in(&dns::parse(&m.to_bytes()).unwrap(), "_phai._tcp").remove(0)
        };
        // both families on the link: IPv4 first in the place, the IPv6 address kept beside it
        let f = found(&[IP.into(), ll.into()]);
        assert_eq!((f.addr, f.addr6), (Some(IP), Some(ll)));
        assert_eq!(f.place(), "192.168.56.101:80");
        // a wider address is chosen over the link-local one, whatever their order
        assert_eq!(found(&[ll.into(), ula.into()]).addr6, Some(ula));
        assert_eq!(found(&[ula.into(), ll.into()]).addr6, Some(ula));
        // an IPv6-only link: the place in brackets, a link-local one with its zone
        let mut f = found(&[ll.into()]);
        assert_eq!(f.addr, None);
        assert_eq!(f.place(), "[fe80::5054:ff:fe0a:901]:80", "no link known: no zone");
        f.link = "eth1".into();
        assert_eq!(f.place(), "[fe80::5054:ff:fe0a:901%eth1]:80");
        assert_eq!(f.addr6_text().as_deref(), Some("fe80::5054:ff:fe0a:901%eth1"));
        assert_eq!(found(&[ula.into()]).place(), "[fd00:9::1]:80");
        assert_eq!(Found { port: 80, ..Found::default() }.place(), "?:80");
        // heard on a link where this machine has IPv6 only: the IPv4 address is out of reach
        let mut here = Here::default();
        here.v4.push((Ipv4Addr::new(10, 0, 2, 15), Ipv4Addr::new(10, 0, 2, 0), 24, "eth0".into()));
        let mut f = found(&[IP.into(), ll.into()]);
        f.heard_on("eth1", &here);
        assert_eq!((f.addr, f.place().as_str()), (None, "[fe80::5054:ff:fe0a:901%eth1]:80"));
        let mut f = found(&[IP.into(), ll.into()]);
        f.heard_on("eth0", &here);
        assert_eq!(f.addr, Some(IP), "IPv4 here on that link: kept");
        let mut f = found(&[IP.into(), ll.into()]);
        f.heard_on("", &here);
        assert_eq!(f.addr, Some(IP), "a link not known: nothing taken away");
        // IPv6: a wider address only when this machine has one of its own on that link
        let mut f = found(&[ll.into(), ula.into()]);
        assert_eq!(f.addrs6, vec![ll, ula]);
        f.heard_on("eth1", &here);
        assert_eq!(f.addr6, Some(ll), "only link-local here on eth1: the link-local one");
        here.v6.push(Addr6 { ip: "fe80::2".parse().unwrap(), index: 3, prefix: 64, link: "eth1".into() });
        f.heard_on("eth1", &here);
        assert_eq!(f.addr6, Some(ll));
        here.v6.push(Addr6 { ip: "fd00:9::2".parse().unwrap(), index: 3, prefix: 64, link: "eth1".into() });
        f.heard_on("eth1", &here);
        assert_eq!(f.addr6, Some(ula), "a wider address here too: the wider one");
        let mut f = found(&[ula.into()]);
        f.heard_on("eth2", &here);
        assert_eq!(f.addr6, Some(ula), "no link-local one given: the only one there is");
    }

    #[test]
    fn one_machine_heard_twice_is_one() {
        let ll: Ipv6Addr = "fe80::1".parse().unwrap();
        let ula: Ipv6Addr = "fd00::1".parse().unwrap();
        let v4 = Found { instance: "Phai Server a".into(), host: "a.local".into(), addr: Some(IP), link: "eth1".into(), port: 80, ..Found::default() };
        let v6 = |ip: Ipv6Addr, link: &str| Found { instance: "Phai Server a".into(), host: "a.local".into(), addr6: Some(ip), addrs6: vec![ip], link: link.into(), port: 80, ..Found::default() };
        let mut out = Vec::new();
        gather(&mut out, v4.clone());
        gather(&mut out, v6(ll, "eth2"));
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].addr, out[0].addr6, out[0].link.as_str()), (Some(IP), Some(ll), "eth2"), "the zone goes with the link-local address");
        // heard again on another link: the first link-local address stays; a wider one wins
        gather(&mut out, v6("fe80::2".parse().unwrap(), "eth3"));
        assert_eq!((out[0].addr6, out[0].link.as_str()), (Some(ll), "eth2"));
        gather(&mut out, v6(ula, "eth3"));
        assert_eq!(out[0].addr6, Some(ula));
        gather(&mut out, v6(ll, "eth2"));
        assert_eq!(out[0].addr6, Some(ula), "never back to a narrower one");
        assert_eq!(out[0].addrs6, vec![ll, "fe80::2".parse().unwrap(), ula], "every address kept once");
        // what was missing is filled; what was known stays
        let mut bare = Found { instance: "x".into(), ..Found::default() };
        bare.merge(v4.clone());
        assert_eq!((bare.addr, bare.port, bare.host.as_str()), (Some(IP), 80, "a.local"));
        // a flood of answers with new names: at most MAX_FOUND kept, each merged in one pass
        let mut many = Vec::new();
        for i in 0..10_000 {
            gather(&mut many, Found { instance: format!("m{i}"), ..Found::default() });
        }
        assert_eq!(many.len(), MAX_FOUND);
        gather(&mut many, Found { instance: "m0".into(), addr: Some(IP), ..Found::default() });
        assert_eq!(many[0].addr, Some(IP), "a known one is still merged when full");
    }

    #[test]
    fn legacy_unicast_queries() {
        let mut q = query("phai.local", dns::TYPE_A);
        q.id = 0x1234;
        let m = me().answer(&q, &[IP.into()], true).unwrap();
        assert_eq!(m.id, 0x1234);
        assert_eq!(m.questions, q.questions);
        assert_eq!((m.answers[0].ttl, m.answers[0].flush), (10, false));
    }

    #[test]
    fn known_answers_and_responses_are_not_answered() {
        let mut q = query("phai.local", dns::TYPE_A);
        q.answers.push(Record { name: Name::new("phai.local"), flush: false, ttl: 100, data: Data::A(IP) });
        assert!(me().answer(&q, &[IP.into()], false).is_none(), "the asker holds it with over half its TTL");
        q.answers[0].ttl = 30;
        assert!(me().answer(&q, &[IP.into()], false).is_some());
        let mut r = query("phai.local", dns::TYPE_A);
        r.flags = dns::FLAG_RESPONSE;
        assert!(me().answer(&r, &[IP.into()], false).is_none());
    }

    /// Who has a name: the A and AAAA records a response gives for it, nothing from a query or
    /// for another name.
    #[test]
    fn addresses_for_a_name() {
        let other = Responder::phai_server("office", 80, "0.1.0");
        let ips: Vec<IpAddr> = vec![IP.into(), "fd00::5".parse::<Ipv6Addr>().unwrap().into()];
        let m = Message { flags: dns::FLAG_RESPONSE | dns::FLAG_AUTHORITATIVE, answers: other.all_records(&ips), ..Default::default() };
        let back = dns::parse(&m.to_bytes()).unwrap();
        assert_eq!(addresses_named(&back, "Office.local"), ips);
        assert!(addresses_named(&back, "srv.local").is_empty());
        let q = query("office.local", dns::TYPE_A);
        assert!(addresses_named(&q, "office.local").is_empty());
    }

    #[test]
    fn probes_and_conflicts() {
        let p = me().probe(&[IP.into()]);
        assert!(p.questions[0].unicast && p.questions[0].qtype == dns::TYPE_ANY);
        assert_eq!(p.authority.len(), 1);
        let mut other = Message { flags: 0x8400, ..Message::default() };
        other.answers.push(Record { name: Name::new("phai.local"), flush: true, ttl: 120, data: Data::A(Ipv4Addr::new(192, 168, 56, 7)) });
        assert!(me().conflicts(&other, &[IP.into()]));
        other.answers[0].data = Data::A(IP);
        assert!(!me().conflicts(&other, &[IP.into()]), "our own announcement heard back");
    }

    #[test]
    fn addresses_from_proc() {
        // shapes of a real Alpine VM's files (NAT 10.0.2.15/24 and host-only 192.168.56.101/24)
        let fib = "Main:\n  +-- 0.0.0.0/0 3 0 5\n     |-- 0.0.0.0\n        /0 universe UNICAST\n     +-- 10.0.2.0/24 2 0 2\n        |-- 10.0.2.15\n           /32 host LOCAL\n     |-- 127.0.0.1\n        /32 host LOCAL\n     +-- 192.168.56.0/24 2 0 2\n        |-- 192.168.56.101\n           /32 host LOCAL\nLocal:\n        |-- 10.0.2.15\n           /32 host LOCAL\n";
        let route = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
eth0\t00000000\t0202000A\t0003\t0\t0\t202\t00000000\t0\t0\t0\n\
eth0\t0002000A\t00000000\t0001\t0\t0\t202\t00FFFFFF\t0\t0\t0\n\
eth1\t0038A8C0\t00000000\t0001\t0\t0\t203\t00FFFFFF\t0\t0\t0\n";
        let a = parse_addresses(fib, route);
        assert_eq!(a, vec![(Ipv4Addr::new(10, 0, 2, 15), Ipv4Addr::new(10, 0, 2, 0), 24), (IP, Ipv4Addr::new(192, 168, 56, 0), 24)]);
        assert_eq!(addresses_for(&a, Ipv4Addr::new(192, 168, 56, 1)), vec![IP]);
        assert!(addresses_for(&a, Ipv4Addr::new(8, 8, 8, 8)).is_empty(), "never an address of another network");
        let no_routes = parse_addresses(fib, "");
        assert_eq!(addresses_for(&no_routes, Ipv4Addr::new(8, 8, 8, 8)).len(), 2, "no networks known: all");
    }
}
