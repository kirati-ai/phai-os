//! Asking DNS where a domain's mail goes (RFC 5321 5.1, RFC 1035; docs/mail.md ม3): the name
//! servers of /etc/resolv.conf asked over UDP (TCP when the answer was cut, RFC 7766), MX records
//! in preference order, a domain without MX taken as its own host (5.1's implicit MX), RFC 7505's
//! null MX ("this domain takes no mail") and a domain that does not exist both permanent.
//!
//! What it bears: a server that does not answer (3 s, two rounds over at most three servers), an
//! answer for another question or with another id (ignored: a forged answer must guess both),
//! hundreds of MX records (the first 10 by preference), a name that points at this machine's own
//! loopback (left out: no loop to ourselves).

use phai_discover::dns::{self, Data, Message, Name, Question};
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(3);
const MAX_EXCHANGES: usize = 10;

#[derive(Debug, Clone, PartialEq)]
pub enum Mx {
    /// Hosts to try, in order.
    Hosts(Vec<String>),
    /// The domain does not exist (NXDOMAIN).
    NoDomain,
    /// RFC 7505: the domain says it takes no mail.
    NoMail,
}

/// The name servers of a resolv.conf (at most three, resolv.conf(5)).
pub fn nameservers(text: &str) -> Vec<IpAddr> {
    text.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            (w.next() == Some("nameserver")).then(|| w.next()?.split('%').next()?.parse().ok())?
        })
        .take(3)
        .collect()
}

/// What an MX answer says (the response to a question for `domain` MX).
pub fn mx_from(m: &Message, domain: &str) -> Mx {
    if m.flags & 0x000f == 3 {
        return Mx::NoDomain;
    }
    let mut ex: Vec<(u16, String)> = m
        .answers
        .iter()
        .filter_map(|r| match &r.data {
            Data::Mx { preference, exchange } => Some((*preference, exchange.to_text().trim_end_matches('.').to_ascii_lowercase())),
            _ => None,
        })
        .collect();
    if ex.len() == 1 && ex[0].1.is_empty() {
        return Mx::NoMail;
    }
    ex.retain(|(_, h)| !h.is_empty());
    if ex.is_empty() {
        return Mx::Hosts(vec![domain.to_string()]);
    }
    ex.sort_by_key(|(p, _)| *p);
    let mut hosts: Vec<String> = Vec::new();
    for (_, h) in ex {
        if !hosts.contains(&h) {
            hosts.push(h);
        }
        if hosts.len() >= MAX_EXCHANGES {
            break;
        }
    }
    Mx::Hosts(hosts)
}

/// The addresses an answer gives (A and AAAA anywhere in it: a CNAME chain's end included),
/// loopback and unspecified ones left out.
pub fn addresses_from(m: &Message) -> Vec<IpAddr> {
    m.answers
        .iter()
        .filter_map(|r| match r.data {
            Data::A(a) => Some(IpAddr::V4(a)),
            Data::Aaaa(a) => Some(IpAddr::V6(a)),
            _ => None,
        })
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
        .collect()
}

fn random_id() -> u16 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    h.finish() as u16
}

fn matches(q: &Message, a: &Message) -> bool {
    a.id == q.id && a.is_response() && a.questions.len() == 1 && a.questions[0].name.to_text().eq_ignore_ascii_case(&q.questions[0].name.to_text()) && a.questions[0].qtype == q.questions[0].qtype
}

fn over_tcp(server: SocketAddr, q: &[u8], query: &Message) -> Result<Message, String> {
    let mut s = TcpStream::connect_timeout(&server, WAIT).map_err(|e| e.to_string())?;
    let _ = s.set_read_timeout(Some(WAIT));
    let mut b = (q.len() as u16).to_be_bytes().to_vec();
    b.extend_from_slice(q);
    s.write_all(&b).map_err(|e| e.to_string())?;
    let mut len = [0u8; 2];
    s.read_exact(&mut len).map_err(|e| e.to_string())?;
    let mut ans = vec![0u8; u16::from_be_bytes(len) as usize];
    s.read_exact(&mut ans).map_err(|e| e.to_string())?;
    let m = dns::parse(&ans).map_err(|e| e.0.to_string())?;
    if matches(query, &m) {
        Ok(m)
    } else {
        Err("an answer to another question".into())
    }
}

/// One question to the servers: the first answer that is for it.
pub fn ask(servers: &[IpAddr], name: &str, qtype: u16) -> Result<Message, String> {
    if servers.is_empty() {
        return Err("no name server in /etc/resolv.conf".into());
    }
    let query = Message { id: random_id(), flags: 0x0100, questions: vec![Question { name: Name::new(name), qtype, unicast: false }], ..Message::default() };
    let q = query.to_bytes();
    let mut last = String::from("no answer");
    for _round in 0..2 {
        for &ip in servers {
            let server = SocketAddr::new(ip, 53);
            let bind: SocketAddr = if ip.is_ipv4() { "0.0.0.0:0".parse().expect("addr") } else { "[::]:0".parse().expect("addr") };
            let Ok(sock) = UdpSocket::bind(bind) else { continue };
            let _ = sock.set_read_timeout(Some(WAIT));
            if sock.connect(server).and_then(|_| sock.send(&q)).is_err() {
                continue;
            }
            let mut buf = [0u8; 4096];
            // a few stray datagrams are skipped; the wait is the socket's
            for _ in 0..8 {
                let Ok(n) = sock.recv(&mut buf) else { break };
                let Ok(m) = dns::parse(&buf[..n]) else { continue };
                if !matches(&query, &m) {
                    continue;
                }
                if m.flags & 0x0200 != 0 {
                    // cut short (TC): the whole answer over TCP
                    match over_tcp(server, &q, &query) {
                        Ok(m) => return Ok(m),
                        Err(e) => last = e,
                    }
                    break;
                }
                let rcode = m.flags & 0x000f;
                if rcode == 0 || rcode == 3 {
                    return Ok(m);
                }
                last = format!("the name server answered with code {rcode}");
                break;
            }
        }
    }
    Err(last)
}

/// A name's TXT records, each one's strings joined (RFC 7208 3.3, RFC 6376 3.6.2.2); None when
/// the name does not exist. Err: the question could not be answered (try later: temperror).
pub fn txt_from(m: &Message) -> Option<Vec<String>> {
    if m.flags & 0x000f == 3 {
        return None;
    }
    Some(
        m.answers
            .iter()
            .filter_map(|r| match &r.data {
                Data::Txt(parts) => Some(parts.iter().map(|p| String::from_utf8_lossy(p).into_owned()).collect::<String>()),
                _ => None,
            })
            .take(32)
            .collect(),
    )
}

pub fn txt(servers: &[IpAddr], name: &str) -> Result<Option<Vec<String>>, String> {
    Ok(txt_from(&ask(servers, name, dns::TYPE_TXT)?))
}

/// Where `domain`'s mail goes. Err: try later.
pub fn mx(servers: &[IpAddr], domain: &str) -> Result<Mx, String> {
    let m = ask(servers, domain, dns::TYPE_MX)?;
    Ok(mx_from(&m, domain))
}

/// A host's addresses (IPv4 first), or a literal address as it is.
pub fn addresses(servers: &[IpAddr], host: &str) -> Vec<IpAddr> {
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        return vec![ip];
    }
    let mut out = Vec::new();
    for t in [dns::TYPE_A, dns::TYPE_AAAA] {
        if let Ok(m) = ask(servers, host, t) {
            for ip in addresses_from(&m) {
                if !out.contains(&ip) {
                    out.push(ip);
                }
            }
        }
    }
    out
}
