//! `phai-dns`: Phai Server's ชื่อเครื่องในออฟฟิศ role (blueprint 7.1 decision 50), from RFC 1035.
//!
//! The office's names are answered here: this server, the machines DHCP gave an address and a
//! name, and the names written in the settings (`/etc/phai/dns.conf`), in the office's domain and
//! as bare names, with their reverse (in-addr.arpa) names. Everything else is passed on to the
//! internet's name servers and the answers kept as long as their TTLs say.
//!
//! Answers from elsewhere are passed on as their bytes: only the id, the question's letters (a
//! client may mix case, as some do against spoofing) and the TTLs are changed, in place. A
//! record's data may point back into its message (CNAME, MX, SOA), so a message read and
//! written again would come out broken.
//!
//! What it bears (thought through before it was written):
//! - Being an open resolver for the internet (and so a tool for amplification attacks): only the
//!   networks this server is on, and itself, are answered; others get REFUSED.
//! - Leaking the office's private names: names of the office's domain, `.local` (mDNS's),
//!   `home.arpa` (RFC 8375) and the reverse names of private networks (RFC 6303) never go out.
//! - A cache that grows without end: at most [`CACHE_MAX`] answers, the soonest to end leaving
//!   first, each kept at most [`TTL_MAX`]; nothing with TTL 0, a truncated or a failed answer.
//! - An answer too big for the client over UDP: TC set, so it asks again over TCP (RFC 7766).
//! - Odd messages: responses sent to us, opcodes other than QUERY, several questions, classes
//!   other than IN: dropped, NOTIMP, FORMERR, REFUSED.

use phai_discover::dns::{question, ttl_places, Data, Message, Name, Question, Record, TYPE_A, TYPE_MX, TYPE_PTR, TYPE_TXT};
use std::collections::{BTreeSet, HashMap};
use std::net::Ipv4Addr;

pub mod stub;

pub const PORT: u16 = 53;

/// The role's own user: phai-dns becomes it once port 53 is bound (it makes it when it is not
/// there, phai_sys::account), keeping no capability (it never binds again: 0.0.0.0 follows the
/// LAN's address however it changes).
pub const USER: &str = "phai-dns";
/// Its folders, the user's: the status for its program and phaid, and the servers last asked.
pub const RUN_DIR: &str = "/run/phai-dns";
pub const STATUS: &str = "/run/phai-dns/status";
pub const STATE_DIR: &str = "/var/lib/phai-dns";
pub const SAVED: &str = "/var/lib/phai-dns/upstreams";
pub const RCODE_FORMERR: u16 = 1;
pub const RCODE_SERVFAIL: u16 = 2;
pub const RCODE_NXDOMAIN: u16 = 3;
pub const RCODE_NOTIMP: u16 = 4;
pub const RCODE_REFUSED: u16 = 5;
const TYPE_NS: u16 = 2;
const TYPE_SOA: u16 = 6;
const TYPE_OPT: u16 = 41;
const FLAG_QR: u16 = 0x8000;
const FLAG_AA: u16 = 0x0400;
const FLAG_TC: u16 = 0x0200;
const FLAG_RD: u16 = 0x0100;
const FLAG_RA: u16 = 0x0080;

/// The office's own names are given with this TTL: short, so a machine that moves is found soon.
pub const LOCAL_TTL: u32 = 60;
/// The most answers kept, and the longest any is kept, seconds.
pub const CACHE_MAX: usize = 10_000;
pub const TTL_MAX: u32 = 3600;
/// A "no such name" from elsewhere with no SOA to say how long: kept this long.
pub const NEGATIVE_TTL: u32 = 60;

/// A problem in the settings file, with its line.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub line: usize,
    pub message: String,
}

/// `/etc/phai/dns.conf`, written by the role's own program: `domain = home.arpa`,
/// `forward = 1.1.1.1 8.8.8.8` (empty: this server's own /etc/resolv.conf), `host = NAME ADDRESS`
/// (again for each name).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Settings {
    pub domain: String,
    pub forward: Vec<Ipv4Addr>,
    pub hosts: Vec<(String, Ipv4Addr)>,
}

/// A name is labels of a-z, 0-9 and `-` (RFC 1123 2.1), not starting or ending with `-`.
pub fn label_ok(l: &str) -> bool {
    (1..=63).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') && !l.starts_with('-') && !l.ends_with('-')
}

impl Settings {
    pub fn parse(text: &str, default_domain: &str) -> Result<Settings, Vec<Problem>> {
        let mut s = Settings { domain: default_domain.to_string(), ..Settings::default() };
        let mut problems = Vec::new();
        for (i, raw) in text.lines().enumerate() {
            let n = i + 1;
            let l = raw.split('#').next().unwrap_or("").trim();
            if l.is_empty() {
                continue;
            }
            let Some((k, v)) = l.split_once('=') else {
                problems.push(Problem { line: n, message: format!("{l:?} is not key = value") });
                continue;
            };
            let (k, v) = (k.trim(), v.trim().to_ascii_lowercase());
            let w: Vec<&str> = v.split_whitespace().collect();
            match k {
                "domain" if !v.is_empty() && v.len() <= 253 && v.split('.').all(label_ok) => s.domain = v.clone(),
                "domain" => problems.push(Problem { line: n, message: format!("domain {v:?}: labels of a-z, 0-9 and - joined by dots") }),
                "forward" => {
                    let a: Vec<Option<Ipv4Addr>> = w.iter().map(|x| x.parse().ok()).collect();
                    if a.len() > 4 || a.iter().any(Option::is_none) {
                        problems.push(Problem { line: n, message: "forward is up to four addresses".into() });
                    } else {
                        s.forward = a.into_iter().flatten().collect();
                    }
                }
                "host" => match (w.first(), w.get(1).and_then(|x| x.parse::<Ipv4Addr>().ok())) {
                    (Some(name), Some(a)) if w.len() == 2 && label_ok(name) => s.hosts.push((name.to_string(), a)),
                    _ => problems.push(Problem { line: n, message: "host = NAME ADDRESS (a name of a-z, 0-9 and -)".into() }),
                },
                _ => problems.push(Problem { line: n, message: format!("no key {k:?}") }),
            }
        }
        if problems.is_empty() {
            Ok(s)
        } else {
            Err(problems)
        }
    }

    pub fn to_text(&self) -> String {
        let mut t = String::from("# Phai Server: ชื่อเครื่องในออฟฟิศ (DNS); written by its program, read by phai-dns\n");
        t += &format!("domain = {}\n", self.domain);
        if !self.forward.is_empty() {
            t += &format!("forward = {}\n", self.forward.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(" "));
        }
        for (n, a) in &self.hosts {
            t += &format!("host = {n} {a}\n");
        }
        t
    }
}

/// The name servers in a resolv.conf (resolv.conf(5)), less this machine's own addresses and
/// loopback, so the role never asks itself.
pub fn upstreams(resolv: &str, own: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    resolv
        .lines()
        .filter_map(|l| l.trim().strip_prefix("nameserver"))
        .filter_map(|a| a.trim().parse::<Ipv4Addr>().ok())
        .filter(|a| !a.is_loopback() && !a.is_unspecified() && !own.contains(a))
        .take(4)
        .collect()
}

/// What this server answers for: its domain, its names and addresses, the networks it serves.
#[derive(Debug, Clone)]
pub struct Zone {
    /// Labels, small letters (`home.arpa` → ["home", "arpa"]).
    pub domain: Vec<String>,
    /// This server's own name (a label) and address, the zone's SOA and NS.
    pub server: (String, Ipv4Addr),
    names: HashMap<String, Vec<Ipv4Addr>>,
    reverse: HashMap<Ipv4Addr, String>,
    /// The networks this server is on: who is answered, and whose reverse names are ours.
    pub nets: Vec<(Ipv4Addr, u8)>,
    /// This server's own addresses with their prefixes: its name is answered with the one on the
    /// asker's network (a server on two networks is reached at a different address from each).
    pub own: Vec<(Ipv4Addr, u8)>,
    /// Names that are this server too (the web role's sites, docs/web.md): answered as its name is.
    aliases: Vec<String>,
    /// The mail role is on (docs/mail.md ม4): the domain's MX is this server, and `mail` is it too.
    pub mail: bool,
    /// The mail role's DKIM keys (ม5): `SELECTOR._domainkey` under the domain and its TXT text.
    dkim: Vec<(String, String)>,
}

fn in_net(a: Ipv4Addr, (n, p): (Ipv4Addr, u8)) -> bool {
    let mask = if p == 0 { 0 } else { u32::MAX << (32 - p as u32) };
    u32::from(a) & mask == u32::from(n) & mask
}

impl Zone {
    /// `hosts` in order of weight: the first given for a name wins its reverse name too. The
    /// server itself comes first.
    pub fn new(domain: &str, server: (&str, Ipv4Addr), hosts: &[(String, Ipv4Addr)], nets: &[(Ipv4Addr, u8)]) -> Zone {
        let mut z = Zone { domain: domain.split('.').map(str::to_ascii_lowercase).collect(), server: (server.0.to_ascii_lowercase(), server.1), names: HashMap::new(), reverse: HashMap::new(), nets: nets.to_vec(), own: Vec::new(), aliases: Vec::new(), mail: false, dkim: Vec::new() };
        let me = (z.server.0.clone(), server.1);
        for (n, a) in std::iter::once(&me).chain(hosts) {
            let n = n.to_ascii_lowercase();
            if !label_ok(&n) {
                continue;
            }
            let list = z.names.entry(n.clone()).or_default();
            if !list.contains(a) {
                list.push(*a);
            }
            z.reverse.entry(*a).or_insert(n);
        }
        z
    }

    /// This server's own addresses (each with its prefix), each a reverse name of its name too.
    pub fn with_own(mut self, own: &[(Ipv4Addr, u8)]) -> Zone {
        self.own = own.iter().filter(|(a, _)| !a.is_loopback()).cloned().collect();
        for (a, _) in &self.own {
            self.reverse.entry(*a).or_insert_with(|| self.server.0.clone());
        }
        self
    }

    /// Names answered with this server's own addresses (the web role's sites): a name that is a
    /// machine's already (added by hand, or from DHCP) stays that machine's.
    pub fn with_aliases(mut self, names: &[String]) -> Zone {
        for n in names {
            let n = n.trim().to_ascii_lowercase();
            if label_ok(&n) && !self.names.contains_key(&n) && !self.aliases.contains(&n) {
                self.aliases.push(n);
            }
        }
        self
    }

    /// The mail role is on: the domain's MX (RFC 1035 3.3.9) names this server, `mail` is this
    /// server unless a machine has that name already.
    pub fn with_mail(mut self, on: bool) -> Zone {
        self.mail = on;
        if on {
            self = self.with_aliases(&["mail".to_string()]);
        }
        self
    }

    /// The mail role's DKIM records, as phai-mail-server writes them (/run/phai-mail-server/dkim: `NAME TXT
    /// TEXT` a line): those under this domain are answered (docs/mail.md ม5). At most 20.
    pub fn with_dkim(mut self, file: &str) -> Zone {
        let suffix = format!("._domainkey.{}", self.domain.join("."));
        for l in file.lines().filter(|l| !l.starts_with('#')) {
            let Some((name, txt)) = l.split_once(" TXT ") else { continue };
            let name = name.trim().to_ascii_lowercase();
            let Some(sel) = name.strip_suffix(&suffix) else { continue };
            if label_ok(sel) && !txt.trim().is_empty() && self.dkim.len() < 20 {
                self.dkim.push((sel.to_string(), txt.trim().to_string()));
            }
        }
        self
    }

    /// A DKIM record: its text in pieces of at most 255 bytes (RFC 1035 3.3.14, RFC 6376 3.6.2.2).
    fn dkim_txt(&self, name: &Name, text: &str) -> Record {
        Record { name: name.clone(), flush: false, ttl: LOCAL_TTL, data: Data::Txt(text.as_bytes().chunks(255).map(|c| c.to_vec()).collect()) }
    }

    /// The domain's MX record: this server at preference 10.
    fn mx(&self, name: &Name) -> Record {
        Record { name: name.clone(), flush: false, ttl: LOCAL_TTL, data: Data::Mx { preference: 10, exchange: self.fqdn(&self.server.0) } }
    }

    /// The addresses `host` is answered with for a question from `from`.
    fn addresses(&self, host: &str, from: Ipv4Addr) -> Option<Vec<Ipv4Addr>> {
        if self.aliases.iter().any(|a| a == host) {
            return self.addresses(&self.server.0.clone(), from);
        }
        if host == self.server.0 && !self.own.is_empty() {
            let near: Vec<Ipv4Addr> = self.own.iter().filter(|o| in_net(from, **o)).map(|o| o.0).collect();
            return Some(if near.is_empty() { self.own.iter().map(|o| o.0).collect() } else { near });
        }
        self.names.get(host).cloned()
    }

    pub fn allowed(&self, from: Ipv4Addr) -> bool {
        from.is_loopback() || self.nets.iter().any(|n| in_net(from, *n))
    }

    pub fn names(&self) -> usize {
        self.names.len() + self.aliases.len()
    }

    fn fqdn(&self, label: &str) -> Name {
        let mut l = vec![label.to_string()];
        l.extend(self.domain.iter().cloned());
        Name(l)
    }

    /// The zone's SOA (RFC 1035 3.3.13), names written whole (no pointers), its minimum the
    /// negative TTL (RFC 2308 4).
    fn soa(&self) -> Record {
        let mut d = Vec::new();
        write_name(&self.fqdn(&self.server.0), &mut d);
        write_name(&self.fqdn("hostmaster"), &mut d);
        for v in [1u32, 3600, 600, 86400, LOCAL_TTL] {
            d.extend_from_slice(&v.to_be_bytes());
        }
        Record { name: Name(self.domain.clone()), flush: false, ttl: LOCAL_TTL, data: Data::Other(TYPE_SOA, d) }
    }
}

fn write_name(n: &Name, out: &mut Vec<u8>) {
    for l in &n.0 {
        let b = l.as_bytes();
        let k = b.len().min(63);
        out.push(k as u8);
        out.extend_from_slice(&b[..k]);
    }
    out.push(0);
}

/// An address from a reverse name (`4.3.2.1.in-addr.arpa`, RFC 1035 3.5); None if it is not one.
fn reverse_addr(labels: &[String]) -> Option<Ipv4Addr> {
    if labels.len() != 6 || labels[4] != "in-addr" || labels[5] != "arpa" {
        return None;
    }
    let o: Vec<u8> = labels[..4].iter().map(|l| l.parse::<u8>().ok()).collect::<Option<_>>()?;
    Some(Ipv4Addr::new(o[3], o[2], o[1], o[0]))
}

/// The private and link-local networks whose reverse names never leave the office (RFC 6303 4.1-4.3).
fn private(a: Ipv4Addr) -> bool {
    a.is_private() || a.is_link_local() || a.is_loopback()
}

/// What to do with one query.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Send this back to the client.
    Reply(Vec<u8>),
    /// Ask the internet's servers; the client's query and what to keep its answer under.
    Forward(Key),
    /// Say nothing (a response sent to us, or bytes that are not DNS).
    Drop,
}

/// What an answer from elsewhere is kept under: the question, and the EDNS bits that change the
/// answer (whether the client speaks EDNS, and DNSSEC's DO bit).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    pub name: String,
    pub qtype: u16,
    pub class: u16,
    pub edns: bool,
    pub dnssec: bool,
}

/// The EDNS OPT record of a query (RFC 6891 6.1): (UDP size it takes, DO bit); None without one.
/// Only a query's additional section is looked at, and only a root-named OPT.
pub fn edns(q: &[u8], qend: usize) -> Option<(u16, bool)> {
    let ar = u16::from_be_bytes([*q.get(10)?, *q.get(11)?]);
    let (an, ns) = (u16::from_be_bytes([q[6], q[7]]), u16::from_be_bytes([q[8], q[9]]));
    if an != 0 || ns != 0 {
        return None;
    }
    let mut at = qend;
    for _ in 0..ar {
        let r = q.get(at..at + 11)?;
        let rtype = u16::from_be_bytes([r[1], r[2]]);
        if r[0] == 0 && rtype == TYPE_OPT {
            return Some((u16::from_be_bytes([r[3], r[4]]), r[7] & 0x80 != 0));
        }
        // anything else in a query's additional section: not looked into
        if r[0] != 0 {
            return None;
        }
        let len = u16::from_be_bytes([r[9], r[10]]) as usize;
        at += 11 + len;
    }
    None
}

/// The biggest UDP answer this client takes (RFC 6891 6.2.5: at least 512, here at most 4096).
pub fn udp_limit(q: &[u8]) -> usize {
    match question(q) {
        Ok((_, _, _, end)) => edns(q, end).map(|(s, _)| (s as usize).clamp(512, 4096)).unwrap_or(512),
        Err(_) => 512,
    }
}

/// A header-only answer (no question) with this code: for queries that cannot be read.
fn bare(id: u16, flags: u16, rcode: u16) -> Vec<u8> {
    let f = FLAG_QR | (flags & (0x7800 | FLAG_RD)) | FLAG_RA | rcode;
    let mut b = Vec::with_capacity(12);
    for v in [id, f, 0, 0, 0, 0] {
        b.extend_from_slice(&v.to_be_bytes());
    }
    b
}

/// The answer to one query (`from`: who sent it). Local names are answered here; what is in
/// the cache is answered from it; the rest is to be forwarded.
pub fn handle(q: &[u8], from: Ipv4Addr, zone: &Zone, cache: &mut Cache, now: u64) -> Outcome {
    if q.len() < 12 {
        return Outcome::Drop;
    }
    let id = u16::from_be_bytes([q[0], q[1]]);
    let flags = u16::from_be_bytes([q[2], q[3]]);
    if flags & FLAG_QR != 0 {
        return Outcome::Drop;
    }
    if !zone.allowed(from) {
        return Outcome::Reply(bare(id, flags, RCODE_REFUSED));
    }
    if (flags >> 11) & 0xF != 0 {
        return Outcome::Reply(bare(id, flags, RCODE_NOTIMP));
    }
    let Ok((name, qtype, class, qend)) = question(q) else {
        return Outcome::Reply(bare(id, flags, RCODE_FORMERR));
    };
    if class != 1 {
        return Outcome::Reply(bare(id, flags, RCODE_REFUSED));
    }
    let labels: Vec<String> = name.0.iter().map(|l| l.to_ascii_lowercase()).collect();
    if let Some(reply) = local(&labels, &name, qtype, id, flags, zone, from) {
        return Outcome::Reply(reply);
    }
    let (edns, dnssec) = match edns(q, qend) {
        Some((_, d)) => (true, d),
        None => (false, false),
    };
    let key = Key { name: labels.join("."), qtype, class, edns, dnssec };
    match cache.get(&key, now) {
        Some(bytes) => Outcome::Reply(for_client(&bytes, q, udp_limit(q))),
        None => Outcome::Forward(key),
    }
}

/// The office's own answer, if the name is the office's (or must not leave it).
fn local(labels: &[String], name: &Name, qtype: u16, id: u16, flags: u16, zone: &Zone, from: Ipv4Addr) -> Option<Vec<u8>> {
    let d = zone.domain.len();
    let reply = |rcode: u16, answers: Vec<Record>, authority: Vec<Record>| -> Vec<u8> {
        let m = Message {
            id,
            flags: FLAG_QR | FLAG_AA | (flags & FLAG_RD) | FLAG_RA | rcode,
            questions: vec![Question { name: name.clone(), qtype, unicast: false }],
            answers,
            authority,
            additional: Vec::new(),
        };
        m.to_bytes()
    };
    let a_records = |host: &str| -> Option<Vec<Record>> { zone.addresses(host, from).map(|v| v.iter().map(|a| Record { name: name.clone(), flush: false, ttl: LOCAL_TTL, data: Data::A(*a) }).collect()) };
    let host_answer = |host: &str| -> Option<Vec<u8>> {
        let a = a_records(host)?;
        Some(if qtype == TYPE_A || qtype == 255 { reply(0, a, vec![]) } else { reply(0, vec![], vec![zone.soa()]) })
    };
    let in_zone = labels.len() >= d && labels[labels.len() - d..] == zone.domain[..];
    if in_zone {
        let rest = &labels[..labels.len() - d];
        return Some(match rest {
            [] => match qtype {
                TYPE_MX | 255 if zone.mail => reply(0, vec![zone.mx(name)], vec![]),
                TYPE_SOA => reply(0, vec![zone.soa()], vec![]),
                TYPE_NS => reply(0, vec![Record { name: name.clone(), flush: false, ttl: LOCAL_TTL, data: Data::Ptr(zone.fqdn(&zone.server.0)) }.retyped(TYPE_NS)], vec![]),
                _ => reply(0, vec![], vec![zone.soa()]),
            },
            [host] => host_answer(host).unwrap_or_else(|| reply(RCODE_NXDOMAIN, vec![], vec![zone.soa()])),
            [sel, dk] if dk == "_domainkey" && zone.mail => match zone.dkim.iter().find(|(s, _)| s == sel) {
                Some((_, text)) if qtype == TYPE_TXT || qtype == 255 => reply(0, vec![zone.dkim_txt(name, text)], vec![]),
                Some(_) => reply(0, vec![], vec![zone.soa()]),
                None => reply(RCODE_NXDOMAIN, vec![], vec![zone.soa()]),
            },
            _ => reply(RCODE_NXDOMAIN, vec![], vec![zone.soa()]),
        });
    }
    // a bare name of the office (`printer`): answered when it is ours, else passed on
    if let [host] = labels {
        if let Some(r) = host_answer(host) {
            return Some(r);
        }
    }
    if let Some(a) = reverse_addr(labels) {
        if let Some(h) = zone.reverse.get(&a) {
            // the name is there: its PTR, or no data of the type asked (RFC 2308 2.2)
            return Some(if qtype == TYPE_PTR || qtype == 255 {
                reply(0, vec![Record { name: name.clone(), flush: false, ttl: LOCAL_TTL, data: Data::Ptr(zone.fqdn(h)) }], vec![])
            } else {
                reply(0, vec![], vec![zone.soa()])
            });
        }
        if zone.nets.iter().any(|n| in_net(a, *n)) || private(a) {
            return Some(reply(RCODE_NXDOMAIN, vec![], vec![zone.soa()]));
        }
    }
    // names that are never asked of the internet: mDNS's, and home.arpa when it is not ours
    let ends = |s: &[&str]| labels.len() >= s.len() && labels[labels.len() - s.len()..].iter().zip(s).all(|(a, b)| a == b);
    if ends(&["local"]) || ends(&["home", "arpa"]) {
        return Some(reply(RCODE_NXDOMAIN, vec![], vec![]));
    }
    None
}

trait Retype {
    fn retyped(self, t: u16) -> Record;
}

impl Retype for Record {
    /// A record holding a name (as PTR does) under another type whose data is also a name (NS).
    fn retyped(self, t: u16) -> Record {
        let Data::Ptr(n) = &self.data else { return self };
        let mut d = Vec::new();
        write_name(n, &mut d);
        Record { data: Data::Other(t, d), ..self }
    }
}

/// The query to send upstream: the client's own bytes under a new id.
pub fn upstream_query(q: &[u8], new_id: u16) -> Vec<u8> {
    let mut b = q.to_vec();
    b[0..2].copy_from_slice(&new_id.to_be_bytes());
    b
}

/// Is this the answer to what was asked upstream: a response, the id, the same question
/// (letters compared without case)? Anything else is ignored (a spoofed or late answer).
pub fn accept(resp: &[u8], id: u16, sent: &[u8]) -> bool {
    if resp.len() < 12 || u16::from_be_bytes([resp[0], resp[1]]) != id || resp[2] & 0x80 == 0 {
        return false;
    }
    match (question(resp), question(sent)) {
        (Ok((a, at, ac, _)), Ok((b, bt, bc, _))) => a == b && at == bt && ac == bc,
        _ => false,
    }
}

/// An answer for the client: its id and its question's own letters, and cut to a bare TC answer
/// when it is bigger than the client takes over UDP (`limit`; usize::MAX over TCP).
pub fn for_client(resp: &[u8], q: &[u8], limit: usize) -> Vec<u8> {
    let mut b = resp.to_vec();
    b[0..2].copy_from_slice(&q[0..2]);
    if let (Ok((_, _, _, qe)), Ok((_, _, _, re))) = (question(q), question(&b)) {
        if qe == re {
            b[12..re].copy_from_slice(&q[12..qe]);
        }
        if b.len() > limit {
            // RFC 1035 4.2.1 / RFC 7766: the header and the question, TC set, nothing else
            let mut t = b[..re].to_vec();
            t[2] |= (FLAG_TC >> 8) as u8;
            t[6..12].fill(0);
            return t;
        }
    }
    b
}

/// The answers from elsewhere, kept by their TTLs.
#[derive(Default)]
pub struct Cache {
    map: HashMap<Key, (Vec<u8>, u64, u64)>,
    /// (when it ends, key): the soonest to end leave first when it is full.
    order: BTreeSet<(u64, Key)>,
    pub max: usize,
}

impl Cache {
    pub fn new(max: usize) -> Cache {
        Cache { max, ..Cache::default() }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The answer, its TTLs lowered by the time it has been kept; None when there is none or it ended.
    pub fn get(&mut self, key: &Key, now: u64) -> Option<Vec<u8>> {
        let (bytes, stored, until) = self.map.get(key)?;
        if *until <= now {
            let until = *until;
            self.map.remove(key);
            self.order.remove(&(until, key.clone()));
            return None;
        }
        let mut b = bytes.clone();
        let gone = (now - stored) as u32;
        for at in ttl_places(&b).unwrap_or_default() {
            let t = u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
            b[at..at + 4].copy_from_slice(&t.saturating_sub(gone).to_be_bytes());
        }
        Some(b)
    }

    /// Keeps an answer from elsewhere: only NOERROR and NXDOMAIN, not truncated, for the shortest
    /// TTL in it (at most TTL_MAX; NEGATIVE_TTL for a "no such name" with no records), never 0.
    pub fn put(&mut self, key: Key, resp: &[u8], now: u64) {
        if resp.len() < 12 || resp[2] & (FLAG_TC >> 8) as u8 != 0 {
            return;
        }
        let rcode = (resp[3] & 0x0F) as u16;
        if rcode != 0 && rcode != RCODE_NXDOMAIN {
            return;
        }
        let Ok(places) = ttl_places(resp) else { return };
        if !ttls_stand_apart(resp, &places) {
            return;
        }
        let ttl = places.iter().map(|&at| u32::from_be_bytes([resp[at], resp[at + 1], resp[at + 2], resp[at + 3]])).min();
        let ttl = match ttl {
            Some(t) => t.min(TTL_MAX),
            None if rcode == RCODE_NXDOMAIN => NEGATIVE_TTL,
            None => return,
        };
        if ttl == 0 || self.max == 0 {
            return;
        }
        if let Some((_, _, until)) = self.map.remove(&key) {
            self.order.remove(&(until, key.clone()));
        }
        while self.map.len() >= self.max {
            let Some(first) = self.order.pop_first() else { break };
            self.map.remove(&first.1);
        }
        let until = now + ttl as u64;
        self.order.insert((until, key.clone()));
        self.map.insert(key, (resp.to_vec(), now, until));
    }
}

/// Do the TTLs at `places` stand apart from the rest of the message: does it read the same with
/// them changed (the TTLs aside)? A name may point anywhere earlier in its message, a TTL's bytes
/// too (found by fuzzing, 2026-12-18); lowering that TTL in the cache would change the name, so
/// such an answer is not kept.
fn ttls_stand_apart(resp: &[u8], places: &[usize]) -> bool {
    let mut probe = resp.to_vec();
    for &at in places {
        for b in &mut probe[at..at + 4] {
            *b ^= 0xFF;
        }
    }
    let flat = |m: Message| -> Vec<Record> { m.answers.into_iter().chain(m.authority).chain(m.additional).map(|r| Record { ttl: 0, ..r }).collect() };
    match (phai_discover::dns::parse(resp), phai_discover::dns::parse(&probe)) {
        (Ok(a), Ok(b)) => a.questions == b.questions && flat(a) == flat(b),
        _ => false,
    }
}

/// A SERVFAIL for the client when no server elsewhere answered.
pub fn servfail(q: &[u8]) -> Vec<u8> {
    let (id, flags) = (u16::from_be_bytes([q[0], q[1]]), u16::from_be_bytes([q[2], q[3]]));
    match question(q) {
        Ok((_, _, _, end)) => {
            let mut b = bare(id, flags, RCODE_SERVFAIL);
            b[4..6].copy_from_slice(&1u16.to_be_bytes());
            b.extend_from_slice(&q[12..end]);
            b
        }
        Err(_) => bare(id, flags, RCODE_SERVFAIL),
    }
}

#[cfg(test)]
mod tests;
