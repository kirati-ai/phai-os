//! Asking DNS where a domain's mail goes (RFC 5321 5.1, RFC 1035; docs/mail.md ม3): the name
//! servers of /etc/resolv.conf asked over UDP (TCP when the answer was cut, RFC 7766), MX records
//! in preference order, a domain without MX taken as its own host (5.1's implicit MX), RFC 7505's
//! null MX ("this domain takes no mail") and a domain that does not exist both permanent.
//!
//! What it bears: a server that does not answer (3 s, two rounds over at most three servers), an
//! answer for another question or with another id (ignored: a forged answer must guess both),
//! hundreds of MX records (the first 10 by preference), a name that points at this machine's own
//! loopback (left out: no loop to ourselves).

use phai_discover::dns::{self, Data, Message};

use std::net::IpAddr;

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

/// The questions go through the one stub resolver of Phai's programs (phai-dns's `stub`): the
/// query id from the kernel's random bytes, a new random port each time, the answer matched to its
/// question, TCP when cut. It replaced this module's own, whose id came from the clock.
pub use phai_dns::stub::{ask, nameservers};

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

/// The addresses an answer gives for `host` (A and AAAA of `host` or of the names its CNAME chain
/// leads to in the answer; never an address put in for some other name), loopback and unspecified
/// ones left out.
pub fn addresses_from(m: &Message, host: &str) -> Vec<IpAddr> {
    let name = phai_discover::dns::Name::new(host);
    [dns::TYPE_A, dns::TYPE_AAAA]
        .into_iter()
        .flat_map(|t| phai_dns::stub::chain(m, &name, t).map(|(ips, _)| ips).unwrap_or_default())
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
        .collect()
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
    let mut stub = phai_dns::stub::Stub::new(servers.to_vec());
    let mut out = stub.lookup(host, phai_dns::stub::now()).unwrap_or_default();
    // a literal is taken as written; a name's loopback answers are left out (no loop to ourselves)
    if host.trim_matches(['[', ']']).parse::<IpAddr>().is_err() {
        out.retain(|ip| !ip.is_loopback() && !ip.is_unspecified());
    }
    out.dedup();
    out
}
