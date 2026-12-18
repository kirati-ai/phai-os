//! The asking side of DNS for Phai's programs (a stub resolver, RFC 1034 5.3.1): the browser's
//! names, mail's MX and TXT. Lifted from phai-mail-server's resolver and phai-dns's own forwarding: the
//! machine's name servers asked over UDP from a port the kernel picks at random, TCP when the
//! answer was cut (RFC 7766), the query id from the kernel's random bytes (RFC 5452 9.2), and the
//! answers kept in phai-dns's [`Cache`] as long as their TTLs say.
//!
//! What it bears (thought through before it was written):
//! - A forged answer (RFC 5452): it must match the id (16 random bits), come to the random port
//!   from the server asked (a connected socket takes nothing else), and ask the same question
//!   (name without case, type, class IN); anything else is skipped, at most 8 strays per wait.
//! - A server that does not answer: 3 s each, two rounds over at most three servers.
//! - CNAME chains (RFC 1034 3.6.2): followed within an answer and asked again for the target, 8
//!   steps at most; a loop or a longer chain is an error. Only addresses of the chain's own names
//!   are taken, never an address record for some other name put in the answer.
//! - Names that are not names: empty labels, over 63 or 253 bytes, spaces and control characters,
//!   non-ASCII (the caller turns IDN into its A-label first): refused before anything is sent.
//! - `localhost` and `*.localhost` (RFC 6761 6.3): loopback, never asked.
//! - A cache that grows: phai-dns's [`Cache`], at most [`STUB_CACHE_MAX`] answers, TTL at most
//!   [`crate::TTL_MAX`], "no such name" kept [`crate::NEGATIVE_TTL`].
//! - Answers over TCP: at most 65,535 bytes by the length prefix, read within the wait.

use crate::{Cache, Key};
use phai_discover::dns::{self, Data, Message, Name, Question};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, UdpSocket};
use std::time::Duration;

/// How long one server is waited for.
pub const WAIT: Duration = Duration::from_secs(3);
/// Answers a stub keeps.
pub const STUB_CACHE_MAX: usize = 2_000;
/// CNAME steps followed for one name.
pub const CHAIN_MAX: usize = 8;

/// Why a name has no address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Not a name that can be asked.
    BadName,
    /// The name does not exist (NXDOMAIN).
    NoSuchName,
    /// It exists but has no address of the kinds asked.
    NoAddress,
    /// No name server answered, or each answered with a failure (SERVFAIL, REFUSED...): try later.
    NoAnswer(String),
    /// A CNAME chain that loops or is longer than [`CHAIN_MAX`].
    Chain,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Problem::BadName => f.write_str("ชื่อนี้ไม่ใช่ชื่อเครื่องที่ถามได้ (not a host name)"),
            Problem::NoSuchName => f.write_str("ไม่มีชื่อนี้ (no such name)"),
            Problem::NoAddress => f.write_str("ชื่อนี้ไม่มีที่อยู่ (the name has no address)"),
            Problem::NoAnswer(why) => write!(f, "ถามชื่อไม่ได้ ลองใหม่ภายหลัง (no name server answered: {why})"),
            Problem::Chain => f.write_str("ชื่อแฝงวนหรือยาวเกิน (a CNAME chain that loops or is too long)"),
        }
    }
}

/// The name servers of a resolv.conf (at most three, resolv.conf(5)); a zone (`%eth0`) is dropped.
pub fn nameservers(text: &str) -> Vec<IpAddr> {
    text.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            (w.next() == Some("nameserver")).then(|| w.next()?.split('%').next()?.parse().ok())?
        })
        .take(3)
        .collect()
}

/// The name servers of a resolv.conf with port 53, a link-local IPv6 address's zone (`%eth0` or
/// `%3`) made its scope id by `index_of` (an interface's index by its name); a zone that names no
/// interface leaves that server out (it could not be reached anyway).
pub fn nameserver_addrs(text: &str, index_of: &dyn Fn(&str) -> Option<u32>) -> Vec<SocketAddr> {
    text.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            if w.next() != Some("nameserver") {
                return None;
            }
            let a = w.next()?;
            let (ip, zone) = a.split_once('%').map_or((a, None), |(i, z)| (i, Some(z)));
            match (ip.parse::<IpAddr>().ok()?, zone) {
                (IpAddr::V6(v6), Some(z)) => {
                    let scope = z.parse::<u32>().ok().or_else(|| index_of(z))?;
                    Some(SocketAddr::V6(std::net::SocketAddrV6::new(v6, 53, 0, scope)))
                }
                (ip, _) => Some(SocketAddr::new(ip, 53)),
            }
        })
        .take(3)
        .collect()
}

/// This machine's name servers with their ports (and an IPv6 link-local one's scope): /etc/resolv.conf
/// on Linux, the network settings of the adapters that are up on Windows (IPv4 and IPv6,
/// GetAdaptersAddresses). The only part that is bound to an OS.
pub fn system_server_addrs() -> Vec<SocketAddr> {
    #[cfg(windows)]
    {
        windows::dns_servers()
    }
    #[cfg(not(windows))]
    {
        let index_of = |name: &str| -> Option<u32> {
            // a Linux interface name only: no path in it
            if name.is_empty() || name.len() > 15 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) || name.starts_with('.') {
                return None;
            }
            std::fs::read_to_string(format!("/sys/class/net/{name}/ifindex")).ok()?.trim().parse().ok()
        };
        nameserver_addrs(&std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default(), &index_of)
    }
}

/// [`system_server_addrs`] without ports and scopes.
pub fn system_servers() -> Vec<IpAddr> {
    system_server_addrs().into_iter().map(|a| a.ip()).collect()
}

/// Is `name` one that may be asked: ASCII letters, digits, `-` and `_`, labels of 1 to 63 bytes,
/// at most 253 in all (a trailing dot allowed).
pub fn name_ok(name: &str) -> bool {
    let n = name.strip_suffix('.').unwrap_or(name);
    !n.is_empty() && n.len() <= 253 && n.split('.').all(|l| !l.is_empty() && l.len() <= 63 && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
}

fn random_id() -> u16 {
    // the kernel's random bytes (getrandom(2) / RtlGenRandom), never the clock (RFC 5452 9.2)
    u16::from_be_bytes(phai_sys::random::bytes::<2>())
}

/// Is `a` the answer to `q`: a response, the id, one question with the same name (without
/// case), type and class IN.
pub fn answers(q: &Message, a: &Message) -> bool {
    a.id == q.id && a.is_response() && a.questions.len() == 1 && a.questions[0].name == q.questions[0].name && a.questions[0].qtype == q.questions[0].qtype && !a.questions[0].unicast
}

fn over_tcp(server: SocketAddr, wait: Duration, q: &[u8], query: &Message) -> Result<(Message, Vec<u8>), String> {
    let mut s = TcpStream::connect_timeout(&server, wait).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(wait)).map_err(|e| e.to_string())?;
    s.set_write_timeout(Some(wait)).map_err(|e| e.to_string())?;
    let mut b = (q.len() as u16).to_be_bytes().to_vec();
    b.extend_from_slice(q);
    s.write_all(&b).map_err(|e| e.to_string())?;
    let mut len = [0u8; 2];
    s.read_exact(&mut len).map_err(|e| e.to_string())?;
    let mut ans = vec![0u8; u16::from_be_bytes(len) as usize];
    s.read_exact(&mut ans).map_err(|e| e.to_string())?;
    let m = dns::parse(&ans).map_err(|e| e.0.to_string())?;
    if answers(query, &m) {
        Ok((m, ans))
    } else {
        Err("an answer to another question".into())
    }
}

/// One question to the servers: the first answer that is for it (NOERROR or NXDOMAIN), with its
/// bytes (for the cache).
pub fn ask_bytes(servers: &[IpAddr], name: &str, qtype: u16) -> Result<(Message, Vec<u8>), String> {
    let at: Vec<SocketAddr> = servers.iter().map(|&ip| SocketAddr::new(ip, 53)).collect();
    ask_at(&at, WAIT, name, qtype)
}

/// The UDP size this stub says it takes (RFC 6891 6.2.5; DNS Flag Day 2020: 1232 bytes, so no
/// answer is fragmented on the way). An answer bigger than that comes cut, then over TCP.
pub const EDNS_SIZE: u16 = 1232;

/// The query with an EDNS(0) OPT record (RFC 6891 6.1.2): root name, type 41, class = the UDP
/// size taken, extended RCODE 0, version 0, no DO bit, no options.
pub fn with_edns(q: &[u8]) -> Vec<u8> {
    let mut b = q.to_vec();
    let ar = u16::from_be_bytes([b[10], b[11]]).saturating_add(1);
    b[10..12].copy_from_slice(&ar.to_be_bytes());
    b.push(0);
    b.extend_from_slice(&41u16.to_be_bytes());
    b.extend_from_slice(&EDNS_SIZE.to_be_bytes());
    b.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    b
}

/// The EDNS(0) state of an answer (RFC 6891 6.1.1, 6.1.3): `Ok(true)` with one OPT record of
/// version 0 and extended RCODE 0, `Ok(false)` without; more than one OPT, an OPT not at the root,
/// or a non-zero extended RCODE (BADVERS...) is an error.
pub fn edns_of(m: &Message) -> Result<bool, String> {
    let opts: Vec<_> = m.additional.iter().filter(|r| r.data.rtype() == 41).collect();
    match opts.as_slice() {
        [] => Ok(false),
        [o] if !o.name.0.is_empty() => Err("an OPT record not at the root".into()),
        [o] if o.ttl >> 24 != 0 => Err(format!("EDNS extended RCODE {}", o.ttl >> 24)),
        [_] => Ok(true),
        _ => Err("more than one OPT record".into()),
    }
}

/// [`ask_bytes`] to servers at any port, each waited for `wait`. Asked with EDNS(0) first; a
/// server that answers FORMERR or NOTIMP without an OPT record (one from before RFC 6891) is
/// asked again without it (6891 7).
pub fn ask_at(servers: &[SocketAddr], wait: Duration, name: &str, qtype: u16) -> Result<(Message, Vec<u8>), String> {
    if servers.is_empty() {
        return Err("no name server is set".into());
    }
    let query = Message { id: random_id(), flags: 0x0100, questions: vec![Question { name: Name::new(name), qtype, unicast: false }], ..Message::default() };
    let plain = query.to_bytes();
    let edns = with_edns(&plain);
    let mut last = String::from("no answer");
    for _round in 0..2 {
        for &server in servers.iter().take(3) {
            for q in [&edns, &plain] {
                match once(server, wait, q, &query) {
                    Once::Answer(m, b) => return Ok((m, b)),
                    Once::Old(why) if q == &edns => last = why,
                    Once::Old(why) | Once::Failed(why) => {
                        last = why;
                        break;
                    }
                }
            }
        }
    }
    Err(last)
}

enum Once {
    Answer(Message, Vec<u8>),
    /// FORMERR or NOTIMP without an OPT record: a server that may not know EDNS.
    Old(String),
    Failed(String),
}

/// One query to one server over UDP (TCP when the answer is cut).
fn once(server: SocketAddr, wait: Duration, q: &[u8], query: &Message) -> Once {
    let ip = server.ip();
    let bind: SocketAddr = if ip.is_ipv4() { (Ipv4Addr::UNSPECIFIED, 0).into() } else { (Ipv6Addr::UNSPECIFIED, 0).into() };
    // a new socket each time: a new port the kernel picks (RFC 5452 9.2)
    let Ok(sock) = UdpSocket::bind(bind) else { return Once::Failed("no UDP socket".into()) };
    let _ = sock.set_read_timeout(Some(wait));
    if let Err(e) = sock.connect(server).and_then(|_| sock.send(q)) {
        return Once::Failed(e.to_string());
    }
    let mut buf = [0u8; 4096];
    for _ in 0..8 {
        let Ok(n) = sock.recv(&mut buf) else { break };
        let Ok(m) = dns::parse(&buf[..n]) else { continue };
        if !answers(query, &m) {
            continue;
        }
        let (m, bytes) = if m.flags & 0x0200 != 0 {
            // cut short (TC): the whole answer over TCP (RFC 7766 5)
            match over_tcp(server, wait, q, query) {
                Ok(r) => r,
                Err(e) => return Once::Failed(e),
            }
        } else {
            (m, buf[..n].to_vec())
        };
        let opt = match edns_of(&m) {
            Ok(o) => o,
            Err(e) => return Once::Failed(e),
        };
        let rcode = m.flags & 0x000f;
        return match rcode {
            0 | 3 => Once::Answer(m, bytes),
            1 | 4 if !opt => Once::Old(format!("the name server answered with code {rcode}")),
            _ => Once::Failed(format!("the name server answered with code {rcode}")),
        };
    }
    Once::Failed("no answer".into())
}

/// [`ask_bytes`] without the bytes.
pub fn ask(servers: &[IpAddr], name: &str, qtype: u16) -> Result<Message, String> {
    ask_bytes(servers, name, qtype).map(|(m, _)| m)
}

/// The addresses of type `qtype` an answer gives for `name`, following its CNAMEs within the
/// answer; and the name the chain ends at, when it ends at a name the answer has no address for.
/// Only records of the chain's own names count.
pub fn chain(m: &Message, name: &Name, qtype: u16) -> Result<(Vec<IpAddr>, Option<Name>), Problem> {
    let mut at = name.clone();
    let mut seen = vec![at.clone()];
    loop {
        let ips: Vec<IpAddr> = m
            .answers
            .iter()
            .filter(|r| r.name == at)
            .filter_map(|r| match r.data {
                Data::A(a) if qtype == dns::TYPE_A => Some(IpAddr::V4(a)),
                Data::Aaaa(a) if qtype == dns::TYPE_AAAA => Some(IpAddr::V6(a)),
                _ => None,
            })
            .collect();
        if !ips.is_empty() {
            return Ok((ips, None));
        }
        let next = m.answers.iter().find_map(|r| match &r.data {
            Data::Cname(t) if r.name == at => Some(t.clone()),
            _ => None,
        });
        match next {
            None => return Ok((Vec::new(), (seen.len() > 1).then_some(at))),
            Some(t) => {
                if seen.contains(&t) || seen.len() > CHAIN_MAX {
                    return Err(Problem::Chain);
                }
                seen.push(t.clone());
                at = t;
            }
        }
    }
}

/// A resolver: the servers it asks and the answers it keeps.
pub struct Stub {
    /// The servers asked, in order (at most three are).
    pub servers: Vec<SocketAddr>,
    /// How long each is waited for.
    pub wait: Duration,
    cache: Cache,
}

impl Stub {
    pub fn new(servers: Vec<IpAddr>) -> Stub {
        Stub::at(servers.into_iter().map(|ip| SocketAddr::new(ip, 53)).collect())
    }

    /// A stub asking servers at any port (a test's, or a local resolver's).
    pub fn at(servers: Vec<SocketAddr>) -> Stub {
        Stub { servers, wait: WAIT, cache: Cache::new(STUB_CACHE_MAX) }
    }

    /// A stub asking this machine's name servers ([`system_servers`]).
    pub fn system() -> Stub {
        Stub::at(system_server_addrs())
    }

    /// Answers kept now.
    pub fn kept(&self) -> usize {
        self.cache.len()
    }

    /// One question, from the cache while its TTL lasts, else asked and kept.
    pub fn question(&mut self, name: &str, qtype: u16, now: u64) -> Result<Message, String> {
        let key = Key { name: name.trim_end_matches('.').to_ascii_lowercase(), qtype, class: 1, edns: false, dnssec: false };
        if let Some(b) = self.cache.get(&key, now) {
            if let Ok(m) = dns::parse(&b) {
                return Ok(m);
            }
        }
        let (m, bytes) = ask_at(&self.servers, self.wait, name, qtype)?;
        self.cache.put(key, &bytes, now);
        Ok(m)
    }

    /// The addresses of `host` of one type (A or AAAA), CNAMEs followed (asked again when the chain
    /// leaves the answer), `now` in seconds for the cache.
    pub fn addresses_of(&mut self, host: &str, qtype: u16, now: u64) -> Result<Vec<IpAddr>, Problem> {
        if !name_ok(host) {
            return Err(Problem::BadName);
        }
        let mut name = Name::new(host);
        let mut steps = 0;
        loop {
            let m = self.question(&name.to_text(), qtype, now).map_err(Problem::NoAnswer)?;
            if m.flags & 0x000f == 3 {
                return Err(Problem::NoSuchName);
            }
            match chain(&m, &name, qtype)? {
                (ips, _) if !ips.is_empty() => return Ok(ips),
                (_, Some(target)) => {
                    steps += 1;
                    if steps > CHAIN_MAX || !name_ok(&target.to_text()) {
                        return Err(Problem::Chain);
                    }
                    name = target;
                }
                (_, None) => return Err(Problem::NoAddress),
            }
        }
    }

    /// Where `host` is: a literal address as it is (`[v6]` too), `localhost` as loopback, else its
    /// IPv4 then IPv6 addresses. A name that exists with one kind only is not an error.
    pub fn lookup(&mut self, host: &str, now: u64) -> Result<Vec<IpAddr>, Problem> {
        if let Ok(ip) = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
            return Ok(vec![ip]);
        }
        let lower = host.trim_end_matches('.').to_ascii_lowercase();
        if lower == "localhost" || lower.ends_with(".localhost") {
            return Ok(vec![IpAddr::V4(Ipv4Addr::LOCALHOST), IpAddr::V6(Ipv6Addr::LOCALHOST)]);
        }
        let v4 = self.addresses_of(host, dns::TYPE_A, now);
        if matches!(v4, Err(Problem::NoSuchName | Problem::BadName | Problem::Chain)) {
            return v4;
        }
        let v6 = self.addresses_of(host, dns::TYPE_AAAA, now);
        let mut out = v4.clone().unwrap_or_default();
        out.extend(v6.clone().unwrap_or_default());
        if out.is_empty() {
            // both failed: a server failure says more than "no address"
            return Err(match (v4, v6) {
                (Err(Problem::NoAnswer(w)), _) | (_, Err(Problem::NoAnswer(w))) => Problem::NoAnswer(w),
                (Err(e), _) => e,
                _ => Problem::NoAddress,
            });
        }
        Ok(out)
    }
}

/// Seconds since 1970, for the cache.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}


#[cfg(windows)]
mod windows {
    //! GetAdaptersAddresses (iphlpapi): the DNS servers, IPv4 and IPv6, of the adapters that are up.
    //! Only the head of IP_ADAPTER_ADDRESSES is read (its layout has been the same since Windows XP;
    //! the rest of the structure is never touched).
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

    #[repr(C)]
    struct SocketAddress {
        sockaddr: *const u8,
        len: i32,
    }

    #[repr(C)]
    struct DnsServer {
        length: u32,
        reserved: u32,
        next: *const DnsServer,
        address: SocketAddress,
    }

    #[repr(C)]
    struct Adapter {
        length: u32,
        if_index: u32,
        next: *const Adapter,
        adapter_name: *const u8,
        first_unicast: *const u8,
        first_anycast: *const u8,
        first_multicast: *const u8,
        first_dns_server: *const DnsServer,
        dns_suffix: *const u16,
        description: *const u16,
        friendly_name: *const u16,
        physical_address: [u8; 8],
        physical_address_length: u32,
        flags: u32,
        mtu: u32,
        if_type: u32,
        oper_status: u32,
    }

    #[link(name = "iphlpapi", kind = "raw-dylib")]
    extern "system" {
        fn GetAdaptersAddresses(family: u32, flags: u32, reserved: *mut u8, addresses: *mut Adapter, len: *mut u32) -> u32;
    }

    const AF_UNSPEC: u32 = 0;
    const AF_INET: u16 = 2;
    const AF_INET6: u16 = 23;
    // skip unicast, anycast, multicast and friendly names: only the DNS servers are wanted
    const FLAGS: u32 = 0x1 | 0x2 | 0x4 | 0x20;
    const ERROR_BUFFER_OVERFLOW: u32 = 111;
    const IF_OPER_STATUS_UP: u32 = 1;

    /// A SOCKADDR (ws2def.h) of `len` bytes at `p`, read by bytes: IPv4 or IPv6, port 53.
    ///
    /// SAFETY: `p` points at `len` readable bytes.
    unsafe fn read_sockaddr(p: *const u8, len: usize) -> Option<SocketAddr> {
        if p.is_null() || len < 2 {
            return None;
        }
        let b = std::slice::from_raw_parts(p, len);
        match u16::from_le_bytes([b[0], b[1]]) {
            AF_INET if len >= 8 => Some(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(b[4], b[5], b[6], b[7]), 53))),
            AF_INET6 if len >= 28 => {
                let ip: [u8; 16] = b[8..24].try_into().ok()?;
                let scope = u32::from_le_bytes(b[24..28].try_into().ok()?);
                Some(SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::from(ip), 53, 0, scope)))
            }
            _ => None,
        }
    }

    pub fn dns_servers() -> Vec<SocketAddr> {
        let mut len: u32 = 16 * 1024;
        for _ in 0..3 {
            // u64s, so the buffer is aligned for the pointers in it
            let mut buf = vec![0u64; (len as usize).div_ceil(8)];
            let mut have = (buf.len() * 8) as u32;
            let first = buf.as_mut_ptr() as *mut Adapter;
            // SAFETY: the buffer is `have` bytes, aligned to 8; the function writes within it.
            let r = unsafe { GetAdaptersAddresses(AF_UNSPEC, FLAGS, std::ptr::null_mut(), first, &mut have) };
            if r == ERROR_BUFFER_OVERFLOW && have > len && have <= 4 << 20 {
                len = have;
                continue;
            }
            if r != 0 {
                return Vec::new();
            }
            let mut out = Vec::new();
            // SAFETY: on success the adapters and their DNS server lists are inside `buf`, which
            // outlives the walk, each list ending with a null `next`; at most 64 adapters and 16
            // servers each are walked.
            unsafe {
                let mut a: *const Adapter = first;
                let mut adapters = 0;
                while !a.is_null() && adapters < 64 {
                    adapters += 1;
                    if (*a).oper_status == IF_OPER_STATUS_UP {
                        let mut d = (*a).first_dns_server;
                        let mut n = 0;
                        while !d.is_null() && n < 16 {
                            n += 1;
                            if let Some(sa) = read_sockaddr((*d).address.sockaddr, (*d).address.len.max(0) as usize) {
                                if usable(&sa) && !out.contains(&sa) {
                                    out.push(sa);
                                }
                            }
                            d = (*d).next;
                        }
                    }
                    a = (*a).next;
                }
            }
            out.truncate(3);
            return out;
        }
        Vec::new()
    }

    /// Leaves out what is no name server: unspecified, and the site-local fec0:0:0:ffff::1-3
    /// Windows lists by default on IPv6 adapters with no server set (deprecated, RFC 3879).
    fn usable(sa: &SocketAddr) -> bool {
        match sa.ip() {
            std::net::IpAddr::V4(v4) => !v4.is_unspecified(),
            std::net::IpAddr::V6(v6) => !v6.is_unspecified() && (v6.segments()[0] & 0xffc0) != 0xfec0,
        }
    }
}
