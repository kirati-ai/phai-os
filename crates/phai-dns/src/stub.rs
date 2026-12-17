//! The asking side of DNS for Phai's programs (a stub resolver, RFC 1034 5.3.1): the browser's
//! names, mail's MX and TXT. Lifted from phai-mail's resolver and phai-dns's own forwarding: the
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

/// This machine's name servers: /etc/resolv.conf on Linux, the network settings on Windows
/// (IPv4 servers, GetNetworkParams). The only part that is bound to an OS.
pub fn system_servers() -> Vec<IpAddr> {
    #[cfg(windows)]
    {
        windows::dns_servers()
    }
    #[cfg(not(windows))]
    {
        nameservers(&std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default())
    }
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

/// [`ask_bytes`] to servers at any port, each waited for `wait`.
pub fn ask_at(servers: &[SocketAddr], wait: Duration, name: &str, qtype: u16) -> Result<(Message, Vec<u8>), String> {
    if servers.is_empty() {
        return Err("no name server is set".into());
    }
    let query = Message { id: random_id(), flags: 0x0100, questions: vec![Question { name: Name::new(name), qtype, unicast: false }], ..Message::default() };
    let q = query.to_bytes();
    let mut last = String::from("no answer");
    for _round in 0..2 {
        for &server in servers.iter().take(3) {
            let ip = server.ip();
            let bind: SocketAddr = if ip.is_ipv4() { (Ipv4Addr::UNSPECIFIED, 0).into() } else { (Ipv6Addr::UNSPECIFIED, 0).into() };
            // a new socket each time: a new port the kernel picks (RFC 5452 9.2)
            let Ok(sock) = UdpSocket::bind(bind) else { continue };
            let _ = sock.set_read_timeout(Some(wait));
            if sock.connect(server).and_then(|_| sock.send(&q)).is_err() {
                continue;
            }
            let mut buf = [0u8; 4096];
            for _ in 0..8 {
                let Ok(n) = sock.recv(&mut buf) else { break };
                let Ok(m) = dns::parse(&buf[..n]) else { continue };
                if !answers(&query, &m) {
                    continue;
                }
                if m.flags & 0x0200 != 0 {
                    // cut short (TC): the whole answer over TCP (RFC 7766 5)
                    match over_tcp(server, wait, &q, &query) {
                        Ok(r) => return Ok(r),
                        Err(e) => last = e,
                    }
                    break;
                }
                let rcode = m.flags & 0x000f;
                if rcode == 0 || rcode == 3 {
                    return Ok((m, buf[..n].to_vec()));
                }
                last = format!("the name server answered with code {rcode}");
                break;
            }
        }
    }
    Err(last)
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
        Stub::new(system_servers())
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
    //! GetNetworkParams (iphlpapi): the IPv4 DNS servers Windows uses.
    use std::net::IpAddr;

    #[repr(C)]
    struct IpAddrString {
        next: *const IpAddrString,
        address: [u8; 16],
        mask: [u8; 16],
        context: u32,
    }

    #[repr(C)]
    struct FixedInfo {
        host_name: [u8; 132],
        domain_name: [u8; 132],
        current_dns_server: *const IpAddrString,
        dns_server_list: IpAddrString,
        node_type: u32,
        scope_id: [u8; 260],
        enable_routing: u32,
        enable_proxy: u32,
        enable_dns: u32,
    }

    #[link(name = "iphlpapi", kind = "raw-dylib")]
    extern "system" {
        fn GetNetworkParams(info: *mut FixedInfo, len: *mut u32) -> u32;
    }

    fn text(b: &[u8; 16]) -> Option<IpAddr> {
        let end = b.iter().position(|&c| c == 0).unwrap_or(16);
        std::str::from_utf8(&b[..end]).ok()?.parse().ok()
    }

    pub fn dns_servers() -> Vec<IpAddr> {
        let mut len: u32 = 0;
        // SAFETY: a null buffer with length 0 only asks for the size it needs (ERROR_BUFFER_OVERFLOW).
        unsafe { GetNetworkParams(std::ptr::null_mut(), &mut len) };
        if len == 0 || len > 1 << 20 {
            return Vec::new();
        }
        // u64s, so the buffer is aligned for the pointers in it
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(std::mem::size_of::<FixedInfo>().div_ceil(8))];
        let mut len = (buf.len() * 8) as u32;
        let info = buf.as_mut_ptr() as *mut FixedInfo;
        // SAFETY: the buffer is `len` bytes, aligned to 8, as large as the function asked for.
        if unsafe { GetNetworkParams(info, &mut len) } != 0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        // SAFETY: on success the list's nodes are inside `buf` (which outlives this loop) and the
        // last one's `next` is null; at most 16 nodes are walked.
        unsafe {
            let mut node: *const IpAddrString = &(*info).dns_server_list;
            while !node.is_null() && out.len() < 16 {
                if let Some(ip) = text(&(*node).address) {
                    if !ip.is_unspecified() && !out.contains(&ip) {
                        out.push(ip);
                    }
                }
                node = (*node).next;
            }
        }
        out.truncate(3);
        out
    }
}
