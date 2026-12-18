//! Who mail coming in from outside really is (docs/mail.md ม5): SPF (RFC 7208) for the address of
//! MAIL FROM, DKIM (RFC 6376, [`crate::dkim`]) for the signatures, DMARC (RFC 7489) to tie them to
//! the From people see; written down in an Authentication-Results field (RFC 8601) on top of the
//! message, and the domain's own wish followed: p=reject refused with 550, p=quarantine put in Junk.
//!
//! What if the office is off the internet, or DNS is slow? Every DNS question shares one deadline
//! ([`DEADLINE`]); what cannot be asked becomes temperror, and mail with a temperror is delivered
//! (RFC 7489 6.6.3: never refused for our own trouble). What it bears: at most 10 SPF lookups and
//! 2 void ones (RFC 7208 4.6.4), at most 10 MX hosts, include/redirect loops end at those limits,
//! macros give at most 253 bytes.
//!
//! Left out, and written so: SPF's `ptr` (RFC 7208 5.5 says not to publish it) never matches;
//! the organizational domain is found by a short built-in list of two-label suffixes (co.th,
//! ac.th, co.uk ...) instead of the whole Public Suffix List, which an office off the internet
//! cannot fetch.

use crate::dkim::{self, Checked, Keys, Verdict};
use crate::resolve;
use phai_discover::dns::{self, Data, Message};
use std::io::{self, BufRead, BufReader, Read};
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// All DNS questions of one message together.
pub const DEADLINE: Duration = Duration::from_secs(20);
const MAX_LOOKUPS: u32 = 10;
const MAX_VOID: u32 = 2;
const MAX_MX: usize = 10;

/// DNS as SPF, DKIM and DMARC ask it. Ok(None): the name does not exist (NXDOMAIN).
pub trait Lookup {
    fn txt(&self, name: &str) -> Result<Option<Vec<String>>, String>;
    fn addrs(&self, name: &str, v6: bool) -> Result<Option<Vec<IpAddr>>, String>;
    /// The exchanges named by MX records only (no implicit MX).
    fn mx(&self, name: &str) -> Result<Option<Vec<String>>, String>;
}

/// The name servers of /etc/resolv.conf, all questions before one deadline.
pub struct Dns {
    pub servers: Vec<IpAddr>,
    pub until: Instant,
}

impl Dns {
    fn ask(&self, name: &str, t: u16) -> Result<Message, String> {
        if Instant::now() > self.until {
            return Err("DNS took too long".into());
        }
        resolve::ask(&self.servers, name, t)
    }
}

fn nx(m: &Message) -> bool {
    m.flags & 0x000f == 3
}

impl Lookup for Dns {
    fn txt(&self, name: &str) -> Result<Option<Vec<String>>, String> {
        Ok(resolve::txt_from(&self.ask(name, dns::TYPE_TXT)?))
    }
    fn addrs(&self, name: &str, v6: bool) -> Result<Option<Vec<IpAddr>>, String> {
        let m = self.ask(name, if v6 { dns::TYPE_AAAA } else { dns::TYPE_A })?;
        if nx(&m) {
            return Ok(None);
        }
        Ok(Some(
            m.answers
                .iter()
                .filter_map(|r| match r.data {
                    Data::A(a) if !v6 => Some(IpAddr::V4(a)),
                    Data::Aaaa(a) if v6 => Some(IpAddr::V6(a)),
                    _ => None,
                })
                .collect(),
        ))
    }
    fn mx(&self, name: &str) -> Result<Option<Vec<String>>, String> {
        let m = self.ask(name, dns::TYPE_MX)?;
        if nx(&m) {
            return Ok(None);
        }
        let mut ex: Vec<(u16, String)> = m
            .answers
            .iter()
            .filter_map(|r| match &r.data {
                Data::Mx { preference, exchange } => Some((*preference, exchange.to_text().trim_end_matches('.').to_ascii_lowercase())),
                _ => None,
            })
            .collect();
        ex.sort_by_key(|x| x.0);
        Ok(Some(ex.into_iter().map(|x| x.1).filter(|h| !h.is_empty()).collect()))
    }
}

struct AsKeys<'a>(&'a dyn Lookup);
impl Keys for AsKeys<'_> {
    fn txt(&self, name: &str) -> Result<Option<Vec<String>>, String> {
        self.0.txt(name)
    }
}

// ------------------------------------------------------------------ SPF (RFC 7208)

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spf {
    None,
    Neutral,
    Pass,
    Fail,
    SoftFail,
    TempError,
    PermError,
}

impl Spf {
    pub fn word(self) -> &'static str {
        match self {
            Spf::None => "none",
            Spf::Neutral => "neutral",
            Spf::Pass => "pass",
            Spf::Fail => "fail",
            Spf::SoftFail => "softfail",
            Spf::TempError => "temperror",
            Spf::PermError => "permerror",
        }
    }
}

struct SpfRun<'a> {
    dns: &'a dyn Lookup,
    ip: IpAddr,
    sender: String,
    helo: String,
    lookups: u32,
    void: u32,
}

fn domain_like(d: &str) -> bool {
    !d.is_empty() && d.len() <= 253 && d.split('.').all(|l| !l.is_empty() && l.len() <= 63) && d.contains('.')
}

/// The SPF result for a client at `ip`, saying HELO `helo` and MAIL FROM `mail_from` (empty for
/// the null sender: then postmaster@HELO is checked, RFC 7208 2.4).
pub fn spf(dns: &dyn Lookup, ip: IpAddr, helo: &str, mail_from: &str) -> (Spf, String) {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    };
    let sender = if mail_from.contains('@') { mail_from.to_string() } else { format!("postmaster@{helo}") };
    let domain = sender.rsplit_once('@').map(|x| x.1).unwrap_or("").trim_end_matches('.').to_ascii_lowercase();
    let mut run = SpfRun { dns, ip, sender: sender.clone(), helo: helo.to_string(), lookups: 0, void: 0 };
    if !domain_like(&domain) {
        return (Spf::None, sender);
    }
    (run.check(&domain, 0), sender)
}

impl SpfRun<'_> {
    fn check(&mut self, domain: &str, depth: u32) -> Spf {
        if depth > MAX_LOOKUPS {
            return Spf::PermError;
        }
        let records = match self.dns.txt(domain) {
            Ok(Some(r)) => r,
            Ok(None) => return Spf::None,
            Err(_) => return Spf::TempError,
        };
        let spf: Vec<&String> = records.iter().filter(|r| r.len() >= 6 && r[..6].eq_ignore_ascii_case("v=spf1") && (r.len() == 6 || r.as_bytes()[6] == b' ')).collect();
        let rec = match spf.as_slice() {
            [] => return Spf::None,
            [one] => one[6..].to_string(),
            _ => return Spf::PermError,
        };
        let mut redirect: Option<String> = None;
        let mut directives: Vec<(char, String)> = Vec::new();
        for term in rec.split(' ').filter(|t| !t.is_empty()) {
            // a modifier: name=value, the name starting with a letter
            if let Some((name, value)) = term.split_once('=') {
                if name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.') && !name.contains(':') {
                    if name.eq_ignore_ascii_case("redirect") {
                        if redirect.is_some() {
                            return Spf::PermError;
                        }
                        redirect = Some(value.to_string());
                    }
                    continue;
                }
            }
            let (q, mech) = match term.chars().next() {
                Some(c @ ('+' | '-' | '~' | '?')) => (c, term[1..].to_string()),
                _ => ('+', term.to_string()),
            };
            directives.push((q, mech));
        }
        for (q, mech) in &directives {
            match self.matches(mech, domain, depth) {
                Ok(true) => {
                    return match q {
                        '-' => Spf::Fail,
                        '~' => Spf::SoftFail,
                        '?' => Spf::Neutral,
                        _ => Spf::Pass,
                    }
                }
                Ok(false) => {}
                Err(e) => return e,
            }
        }
        if let Some(r) = redirect {
            if !self.count() {
                return Spf::PermError;
            }
            let Some(target) = self.expand(&r, domain) else { return Spf::PermError };
            return match self.check(&target, depth + 1) {
                Spf::None => Spf::PermError,
                other => other,
            };
        }
        Spf::Neutral
    }

    fn count(&mut self) -> bool {
        self.lookups += 1;
        self.lookups <= MAX_LOOKUPS
    }

    fn void_answer(&mut self) -> Result<(), Spf> {
        self.void += 1;
        if self.void > MAX_VOID {
            Err(Spf::PermError)
        } else {
            Ok(())
        }
    }

    /// `name[:domain][/cidr4][//cidr6]`'s domain and prefixes.
    fn target(&self, rest: &str, domain: &str) -> Result<(String, u8, u8), Spf> {
        let (spec, cidr) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        let (c4, c6) = cidrs(cidr).ok_or(Spf::PermError)?;
        let d = match spec.strip_prefix(':') {
            Some(s) => self.expand(s, domain).ok_or(Spf::PermError)?,
            None if spec.is_empty() => domain.to_string(),
            None => return Err(Spf::PermError),
        };
        Ok((d, c4, c6))
    }

    fn matches(&mut self, mech: &str, domain: &str, depth: u32) -> Result<bool, Spf> {
        let lower = mech.to_ascii_lowercase();
        let (name, rest) = match lower.find([':', '/']) {
            Some(i) => (&lower[..i], &mech[i..]),
            None => (lower.as_str(), ""),
        };
        let v6 = self.ip.is_ipv6();
        match name {
            "all" if rest.is_empty() => Ok(true),
            "include" => {
                if !self.count() {
                    return Err(Spf::PermError);
                }
                let spec = rest.strip_prefix(':').ok_or(Spf::PermError)?;
                let d = self.expand(spec, domain).ok_or(Spf::PermError)?;
                match self.check(&d, depth + 1) {
                    Spf::Pass => Ok(true),
                    Spf::Fail | Spf::SoftFail | Spf::Neutral => Ok(false),
                    Spf::TempError => Err(Spf::TempError),
                    Spf::PermError | Spf::None => Err(Spf::PermError),
                }
            }
            "a" => {
                if !self.count() {
                    return Err(Spf::PermError);
                }
                let (d, c4, c6) = self.target(rest, domain)?;
                match self.dns.addrs(&d, v6) {
                    Ok(Some(ips)) if !ips.is_empty() => Ok(ips.iter().any(|ip| in_net(self.ip, *ip, c4, c6))),
                    Ok(_) => self.void_answer().map(|_| false),
                    Err(_) => Err(Spf::TempError),
                }
            }
            "mx" => {
                if !self.count() {
                    return Err(Spf::PermError);
                }
                let (d, c4, c6) = self.target(rest, domain)?;
                let hosts = match self.dns.mx(&d) {
                    Ok(Some(h)) if !h.is_empty() => h,
                    Ok(_) => return self.void_answer().map(|_| false),
                    Err(_) => return Err(Spf::TempError),
                };
                if hosts.len() > MAX_MX {
                    return Err(Spf::PermError);
                }
                for h in hosts {
                    match self.dns.addrs(&h, v6) {
                        Ok(Some(ips)) => {
                            if ips.iter().any(|ip| in_net(self.ip, *ip, c4, c6)) {
                                return Ok(true);
                            }
                        }
                        Ok(None) => {}
                        Err(_) => return Err(Spf::TempError),
                    }
                }
                Ok(false)
            }
            // RFC 7208 5.5: SHOULD NOT be published; here it counts and never matches
            "ptr" => {
                if !self.count() {
                    return Err(Spf::PermError);
                }
                Ok(false)
            }
            "ip4" | "ip6" => {
                let spec = rest.strip_prefix(':').ok_or(Spf::PermError)?;
                let (addr, len) = match spec.split_once('/') {
                    Some((a, l)) => (a, Some(l.parse::<u8>().map_err(|_| Spf::PermError)?)),
                    None => (spec, None),
                };
                let net: IpAddr = addr.parse().map_err(|_| Spf::PermError)?;
                if (name == "ip4") != net.is_ipv4() {
                    return Err(Spf::PermError);
                }
                let max = if net.is_ipv4() { 32 } else { 128 };
                let len = len.unwrap_or(max);
                if len > max {
                    return Err(Spf::PermError);
                }
                Ok(in_net(self.ip, net, len, len))
            }
            "exists" => {
                if !self.count() {
                    return Err(Spf::PermError);
                }
                let spec = rest.strip_prefix(':').ok_or(Spf::PermError)?;
                let d = self.expand(spec, domain).ok_or(Spf::PermError)?;
                match self.dns.addrs(&d, false) {
                    Ok(Some(ips)) if !ips.is_empty() => Ok(true),
                    Ok(_) => self.void_answer().map(|_| false),
                    Err(_) => Err(Spf::TempError),
                }
            }
            _ => Err(Spf::PermError),
        }
    }

    /// RFC 7208 7: a domain-spec's macros expanded. None: broken.
    fn expand(&self, spec: &str, domain: &str) -> Option<String> {
        let mut out = String::new();
        let mut chars = spec.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '%' {
                out.push(c);
                continue;
            }
            match chars.next()? {
                '%' => out.push('%'),
                '_' => out.push(' '),
                '-' => out.push_str("%20"),
                '{' => {
                    let mut inner = String::new();
                    for c in chars.by_ref() {
                        if c == '}' {
                            break;
                        }
                        inner.push(c);
                    }
                    out += &self.macro_value(&inner, domain)?;
                }
                _ => return None,
            }
            if out.len() > 4096 {
                return None;
            }
        }
        // RFC 7208 7.3: longer than 253 drops labels from the left
        let mut d = out.trim_end_matches('.').to_string();
        while d.len() > 253 {
            d = d.split_once('.')?.1.to_string();
        }
        domain_like(&d).then_some(d)
    }

    fn macro_value(&self, inner: &str, domain: &str) -> Option<String> {
        let mut it = inner.chars();
        let letter = it.next()?;
        let rest: String = it.collect();
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        let after = &rest[digits.len()..];
        let reverse = after.starts_with(['r', 'R']);
        let delims: Vec<char> = after.trim_start_matches(['r', 'R']).chars().collect();
        if delims.iter().any(|c| !".-+,/_=".contains(*c)) {
            return None;
        }
        let local = self.sender.rsplit_once('@').map(|x| x.0).unwrap_or("postmaster");
        let sdomain = self.sender.rsplit_once('@').map(|x| x.1).unwrap_or("");
        let value = match letter.to_ascii_lowercase() {
            's' => self.sender.clone(),
            'l' => local.to_string(),
            'o' => sdomain.to_string(),
            'd' => domain.to_string(),
            'i' => match self.ip {
                IpAddr::V4(a) => a.to_string(),
                IpAddr::V6(a) => a.octets().iter().flat_map(|b| [b >> 4, b & 15]).map(|n| format!("{n:x}")).collect::<Vec<_>>().join("."),
            },
            'p' => "unknown".into(),
            'v' => if self.ip.is_ipv4() { "in-addr" } else { "ip6" }.into(),
            'h' => self.helo.clone(),
            _ => return None,
        };
        let delims = if delims.is_empty() { vec!['.'] } else { delims };
        let mut parts: Vec<&str> = value.split(|c| delims.contains(&c)).collect();
        if reverse {
            parts.reverse();
        }
        if !digits.is_empty() {
            let n: usize = digits.parse().ok()?;
            if n == 0 {
                return None;
            }
            if parts.len() > n {
                parts = parts[parts.len() - n..].to_vec();
            }
        }
        let joined = parts.join(".");
        if letter.is_ascii_uppercase() {
            Some(joined.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect())
        } else {
            Some(joined)
        }
    }
}

fn cidrs(s: &str) -> Option<(u8, u8)> {
    if s.is_empty() {
        return Some((32, 128));
    }
    let (four, six) = match s.strip_prefix("//") {
        Some(six) => ("", six),
        None => {
            let s = s.strip_prefix('/')?;
            match s.split_once("//") {
                Some((a, b)) => (a, b),
                None => (s, ""),
            }
        }
    };
    let c4 = if four.is_empty() { 32 } else { four.parse::<u8>().ok().filter(|n| *n <= 32)? };
    let c6 = if six.is_empty() { 128 } else { six.parse::<u8>().ok().filter(|n| *n <= 128)? };
    Some((c4, c6))
}

fn in_net(ip: IpAddr, net: IpAddr, c4: u8, c6: u8) -> bool {
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(b)) => {
            let mask = if c4 == 0 { 0 } else { u32::MAX << (32 - c4 as u32) };
            u32::from(a) & mask == u32::from(b) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(b)) => {
            let mask = if c6 == 0 { 0 } else { u128::MAX << (128 - c6 as u32) };
            u128::from(a) & mask == u128::from(b) & mask
        }
        _ => false,
    }
}

// ------------------------------------------------------------------ DMARC (RFC 7489)

/// Two-label public suffixes, for the organizational domain (RFC 7489 3.2) without the whole list.
const TWO_LABEL: [&str; 40] = [
    "co.th", "ac.th", "go.th", "in.th", "or.th", "net.th", "mi.th", "co.uk", "org.uk", "ac.uk", "gov.uk", "ltd.uk", "plc.uk", "com.au", "net.au", "org.au", "edu.au", "gov.au", "co.jp", "ne.jp", "or.jp", "ac.jp", "co.kr", "com.sg", "com.my", "com.cn", "com.hk", "co.nz", "co.id", "com.vn", "com.br", "co.in", "com.tw", "com.ph", "com.mm", "com.kh", "com.la", "co.za", "com.mx", "com.tr",
];

pub fn org_domain(d: &str) -> String {
    let d = d.trim_end_matches('.').to_ascii_lowercase();
    let labels: Vec<&str> = d.split('.').collect();
    let n = labels.len();
    if n <= 2 {
        return d;
    }
    let two = format!("{}.{}", labels[n - 2], labels[n - 1]);
    let keep = if TWO_LABEL.contains(&two.as_str()) { 3 } else { 2 };
    labels[n.saturating_sub(keep)..].join(".")
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Policy {
    None,
    Quarantine,
    Reject,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dmarc {
    /// pass, fail, none, temperror, permerror
    pub result: &'static str,
    pub from_domain: String,
    /// What the domain asks for this message (after pct).
    pub policy: Policy,
}

fn dmarc_record(dns: &dyn Lookup, name: &str) -> Result<Option<Vec<(String, String)>>, String> {
    let Some(recs) = dns.txt(&format!("_dmarc.{name}"))? else { return Ok(None) };
    let found: Vec<Vec<(String, String)>> = recs.iter().filter(|r| r.trim_start().starts_with("v=DMARC1")).filter_map(|r| dkim::tags(r)).collect();
    // RFC 7489 6.6.3: more than one record is no record
    Ok(if found.len() == 1 { found.into_iter().next() } else { None })
}

/// DMARC for a message whose From domain is `from` (None: there was not exactly one), given the
/// SPF result for `spf_domain` and the DKIM results. `roll` is 0..100, for pct=.
pub fn dmarc(dns: &dyn Lookup, from: Option<&str>, spf: Spf, spf_domain: &str, dkim: &[Checked], roll: u8) -> Dmarc {
    let Some(from) = from else {
        return Dmarc { result: "permerror", from_domain: String::new(), policy: Policy::None };
    };
    let from = from.to_ascii_lowercase();
    let mut out = Dmarc { result: "none", from_domain: from.clone(), policy: Policy::None };
    let org = org_domain(&from);
    let (tags, at_org) = match dmarc_record(dns, &from) {
        Ok(Some(t)) => (t, false),
        Ok(None) if org != from => match dmarc_record(dns, &org) {
            Ok(Some(t)) => (t, true),
            Ok(None) => return out,
            Err(_) => {
                out.result = "temperror";
                return out;
            }
        },
        Ok(None) => return out,
        Err(_) => {
            out.result = "temperror";
            return out;
        }
    };
    let get = |k: &str| tags.iter().find(|(x, _)| x == k).map(|(_, v)| v.trim().to_ascii_lowercase());
    let parse_p = |v: Option<String>| match v.as_deref() {
        Some("none") => Some(Policy::None),
        Some("quarantine") => Some(Policy::Quarantine),
        Some("reject") => Some(Policy::Reject),
        _ => None,
    };
    let Some(p) = parse_p(get("p")) else {
        // a record without a valid p= (and no rua=) is no record (RFC 7489 6.6.3)
        return out;
    };
    let sp = parse_p(get("sp")).unwrap_or(p);
    let strict = |k: &str| get(k).as_deref() == Some("s");
    let aligned = |d: &str, strict: bool| {
        let d = d.to_ascii_lowercase();
        if strict {
            d == from
        } else {
            org_domain(&d) == org
        }
    };
    let pass = (spf == Spf::Pass && aligned(spf_domain, strict("aspf"))) || dkim.iter().any(|c| c.verdict == Verdict::Pass && aligned(&c.domain, strict("adkim")));
    if pass {
        out.result = "pass";
        return out;
    }
    out.result = "fail";
    let pct = get("pct").and_then(|v| v.parse::<u8>().ok()).unwrap_or(100).min(100);
    let mut policy = if at_org { sp } else { p };
    // RFC 7489 6.6.4: outside the sample, one step softer
    if roll >= pct {
        policy = match policy {
            Policy::Reject => Policy::Quarantine,
            _ => Policy::None,
        };
    }
    out.policy = policy;
    out
}

// ------------------------------------------------------------------ all together

/// What to do with the message.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Deliver,
    Junk,
    /// The reply to give (550 ...).
    Reject(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Judged {
    /// The Authentication-Results field, CRLF at its end.
    pub header: String,
    pub action: Action,
    /// One line for the log.
    pub summary: String,
}

/// The From's domain when there is exactly one From with exactly one address (RFC 7489 6.6.1).
fn from_domain(fields: &[dkim::Field]) -> Option<String> {
    let froms: Vec<&dkim::Field> = fields.iter().filter(|f| f.name == "from").collect();
    let [one] = froms.as_slice() else { return None };
    let value = one.raw.split_once(':').map(|x| x.1).unwrap_or("").replace("\r\n", "");
    let addrs = crate::mime::addresses(&value);
    let [a] = addrs.as_slice() else { return None };
    a.host.clone().map(|h| h.trim_end_matches('.').to_ascii_lowercase()).filter(|h| domain_like(h))
}

/// A value for Authentication-Results: a token as it is, else quoted.
fn value(v: &str) -> String {
    if !v.is_empty() && v.bytes().all(|b| b.is_ascii_alphanumeric() || b"@.-_+".contains(&b)) {
        v.to_string()
    } else {
        format!("\"{}\"", v.replace(['\\', '"'], "").replace(['\r', '\n'], ""))
    }
}

/// SPF, DKIM and DMARC for a message from `ip` (HELO `helo`, MAIL FROM `mail_from`), the message
/// opened by `open` from its start. `host` is this server's name (the authserv-id).
#[allow(clippy::too_many_arguments)]
pub fn judge(dns: &dyn Lookup, host: &str, ip: IpAddr, helo: &str, mail_from: &str, open: &mut dyn FnMut() -> io::Result<Box<dyn Read>>, now: u64, roll: u8) -> Judged {
    let (spf_r, sender) = spf(dns, ip, helo, mail_from);
    let spf_domain = sender.rsplit_once('@').map(|x| x.1).unwrap_or("").to_string();
    let dkim_r = dkim::verify(open, &AsKeys(dns), now).unwrap_or_default();
    let fields = open().ok().and_then(|r| dkim::read_header(&mut BufReader::new(r)).ok()).unwrap_or_default();
    let from = from_domain(&fields);
    let d = dmarc(dns, from.as_deref(), spf_r, &spf_domain, &dkim_r, roll);
    let mut h = format!("Authentication-Results: {host};\r\n\tspf={} smtp.mailfrom={}", spf_r.word(), value(&sender));
    if dkim_r.is_empty() {
        h += ";\r\n\tdkim=none";
    }
    for c in &dkim_r {
        h += &format!(";\r\n\tdkim={}", c.verdict.word());
        if !c.verdict.why().is_empty() {
            h += &format!(" ({})", c.verdict.why().replace(['(', ')', '\r', '\n'], ""));
        }
        h += &format!(" header.d={} header.s={}", value(&c.domain), value(&c.selector));
    }
    h += &format!(";\r\n\tdmarc={}", d.result);
    if !d.from_domain.is_empty() {
        h += &format!(" header.from={}", value(&d.from_domain));
    }
    h += "\r\n";
    let action = match d.policy {
        Policy::Reject => Action::Reject(format!("550 5.7.1 {} asks that mail failing DMARC be refused (RFC 7489)\r\n", d.from_domain)),
        Policy::Quarantine => Action::Junk,
        Policy::None => Action::Deliver,
    };
    let summary = format!("spf={} dkim={} dmarc={} from={}", spf_r.word(), if dkim_r.is_empty() { "none".into() } else { dkim_r.iter().map(|c| format!("{}:{}", c.verdict.word(), c.domain)).collect::<Vec<_>>().join(",") }, d.result, d.from_domain);
    Judged { header: h, action, summary }
}

/// Copies a message's lines from `r` into `w`: the leading Return-Path first, then `ar`, then the
/// rest, with every Authentication-Results field already there that claims to be `host`'s renamed
/// (RFC 8601 5: none from outside may pass as ours).
pub fn rewrite<R: Read>(r: R, ar: &str, host: &str, w: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
    let mut r = BufReader::new(r);
    let mut line = Vec::new();
    let mut in_head = true;
    let mut placed = false;
    loop {
        line.clear();
        if r.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if in_head {
            let cont = matches!(line.first(), Some(b' ' | b'\t'));
            let is_rp = line.len() >= 12 && line[..12].eq_ignore_ascii_case(b"return-path:");
            if !placed && !is_rp && !(cont && !placed) {
                w(ar.as_bytes())?;
                placed = true;
            }
            if line == b"\r\n" || line == b"\n" {
                in_head = false;
            } else if !cont && line.len() > 23 && line[..23].eq_ignore_ascii_case(b"authentication-results:") {
                let id = String::from_utf8_lossy(&line[23..]);
                let id = id.trim_start().split([';', ' ', '\t', '\r', '\n']).next().unwrap_or("");
                if id.eq_ignore_ascii_case(host) {
                    w(b"X-Original-")?;
                }
            }
        }
        w(&line)?;
    }
    if !placed {
        w(ar.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::Cursor;

    #[derive(Default)]
    struct Zone {
        txt: HashMap<String, Vec<String>>,
        a: HashMap<String, Vec<IpAddr>>,
        mx: HashMap<String, Vec<String>>,
        down: bool,
        asked: std::cell::Cell<u32>,
    }
    impl Lookup for Zone {
        fn txt(&self, n: &str) -> Result<Option<Vec<String>>, String> {
            self.asked.set(self.asked.get() + 1);
            if self.down {
                return Err("down".into());
            }
            Ok(self.txt.get(n).cloned())
        }
        fn addrs(&self, n: &str, v6: bool) -> Result<Option<Vec<IpAddr>>, String> {
            self.asked.set(self.asked.get() + 1);
            if self.down {
                return Err("down".into());
            }
            Ok(self.a.get(n).map(|v| v.iter().copied().filter(|ip| ip.is_ipv6() == v6).collect()))
        }
        fn mx(&self, n: &str) -> Result<Option<Vec<String>>, String> {
            self.asked.set(self.asked.get() + 1);
            if self.down {
                return Err("down".into());
            }
            Ok(self.mx.get(n).cloned())
        }
    }

    fn zone(txt: &[(&str, &str)]) -> Zone {
        let mut z = Zone::default();
        for (n, t) in txt {
            z.txt.entry(n.to_string()).or_default().push(t.to_string());
        }
        z.a.insert("mail.far.example".into(), vec!["192.0.2.10".parse().unwrap(), "2001:db8::10".parse().unwrap()]);
        z.mx.insert("far.example".into(), vec!["mail.far.example".into()]);
        z
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn spf_mechanisms() {
        let z = zone(&[
            ("far.example", "v=spf1 mx ip4:198.51.100.0/24 include:_spf.partner.example ~all"),
            ("_spf.partner.example", "v=spf1 ip6:2001:db8:5::/48 -all"),
            ("strict.example", "v=spf1 a:mail.far.example/24 -all"),
            ("redir.example", "v=spf1 redirect=far.example"),
            ("two.example", "v=spf1 -all"),
            ("macro.example", "v=spf1 exists:%{ir}.%{l1r-}.ok.macro.example -all"),
        ]);
        let mut z = z;
        z.txt.get_mut("two.example").unwrap().push("v=spf1 +all".into());
        z.a.insert("10.2.0.192.someone.ok.macro.example".into(), vec![ip("127.0.0.2")]);
        let r = |ipx: &str, from: &str| spf(&z, ip(ipx), "helo.far.example", from).0;
        assert_eq!(r("192.0.2.10", "a@far.example"), Spf::Pass, "mx");
        assert_eq!(r("::ffff:192.0.2.10", "a@far.example"), Spf::Pass, "an IPv4 client seen through IPv6");
        assert_eq!(r("198.51.100.77", "a@far.example"), Spf::Pass, "ip4 range");
        assert_eq!(r("2001:db8:5::1", "a@far.example"), Spf::Pass, "include");
        assert_eq!(r("203.0.113.5", "a@far.example"), Spf::SoftFail);
        assert_eq!(r("192.0.2.99", "a@strict.example"), Spf::Pass, "a with /24");
        assert_eq!(r("192.0.3.1", "a@strict.example"), Spf::Fail);
        assert_eq!(r("192.0.2.10", "a@redir.example"), Spf::Pass, "redirect");
        assert_eq!(r("192.0.2.10", "a@two.example"), Spf::PermError, "two records");
        assert_eq!(r("192.0.2.10", "a@nothing.example"), Spf::None);
        assert_eq!(r("192.0.2.10", ""), Spf::None, "null sender: postmaster@HELO, no record there");
        assert_eq!(r("192.0.2.10", "someone@macro.example"), Spf::Pass, "%{{ir}} and %{{l1r-}}");
        assert_eq!(r("192.0.2.11", "someone@macro.example"), Spf::Fail);
        let down = Zone { down: true, ..Zone::default() };
        assert_eq!(spf(&down, ip("192.0.2.10"), "h", "a@far.example").0, Spf::TempError, "offline: temperror");
    }

    #[test]
    fn spf_limits() {
        // an include loop, and a chain longer than ten lookups
        let mut txt: Vec<(String, String)> = vec![("loop.example".into(), "v=spf1 include:loop.example -all".into())];
        for i in 0..12 {
            txt.push((format!("c{i}.example"), format!("v=spf1 include:c{}.example -all", i + 1)));
        }
        let t: Vec<(&str, &str)> = txt.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let z = zone(&t);
        assert_eq!(spf(&z, ip("192.0.2.1"), "h", "a@loop.example").0, Spf::PermError);
        assert_eq!(spf(&z, ip("192.0.2.1"), "h", "a@c0.example").0, Spf::PermError);
        assert!(z.asked.get() < 40, "asked {}", z.asked.get());
        // void lookups past two
        let z = zone(&[("void.example", "v=spf1 a:n1.example a:n2.example a:n3.example -all")]);
        assert_eq!(spf(&z, ip("192.0.2.1"), "h", "a@void.example").0, Spf::PermError);
        // broken terms
        for rec in ["v=spf1 ip4:300.1.1.1 -all", "v=spf1 a/33 -all", "v=spf1 bogus -all", "v=spf1 redirect=a.example redirect=b.example"] {
            let z = zone(&[("bad.example", rec)]);
            assert_eq!(spf(&z, ip("192.0.2.1"), "h", "a@bad.example").0, Spf::PermError, "{rec}");
        }
    }

    #[test]
    fn organizational_domains() {
        assert_eq!(org_domain("mail.office.co.th"), "office.co.th");
        assert_eq!(org_domain("a.b.example.com"), "example.com");
        assert_eq!(org_domain("example.com"), "example.com");
        assert_eq!(org_domain("co.th"), "co.th");
    }

    fn msg(from: &str) -> Vec<u8> {
        format!("Return-Path: <x@far.example>\r\nReceived: from a\r\n\tby b\r\nAuthentication-Results: mx.office.example; dkim=pass\r\nAuthentication-Results: other.example; spf=pass\r\nFrom: {from}\r\nSubject: hi\r\n\r\nbody\r\n").into_bytes()
    }

    fn run(z: &Zone, client: &str, mail_from: &str, from: &str, roll: u8) -> Judged {
        let m = msg(from);
        judge(z, "mx.office.example", ip(client), "mail.far.example", mail_from, &mut || Ok(Box::new(Cursor::new(m.clone())) as Box<dyn Read>), 1_800_000_000, roll)
    }

    #[test]
    fn dmarc_policies() {
        let z = zone(&[
            ("far.example", "v=spf1 mx -all"),
            ("_dmarc.far.example", "v=DMARC1; p=reject; sp=quarantine; pct=50"),
            ("_dmarc.soft.example", "v=DMARC1; p=quarantine"),
            ("_dmarc.strict.example", "v=DMARC1; p=reject; aspf=s"),
        ]);
        // aligned SPF pass
        let j = run(&z, "192.0.2.10", "x@far.example", "<a@far.example>", 0);
        assert_eq!(j.action, Action::Deliver, "{j:?}");
        assert!(j.header.contains("spf=pass smtp.mailfrom=x@far.example") && j.header.contains("dkim=none") && j.header.contains("dmarc=pass header.from=far.example"));
        // relaxed: a subdomain's bounce address is aligned
        let mut z2 = zone(&[("bounce.far.example", "v=spf1 mx -all"), ("_dmarc.far.example", "v=DMARC1; p=reject")]);
        z2.mx.insert("bounce.far.example".into(), vec!["mail.far.example".into()]);
        assert_eq!(run(&z2, "192.0.2.10", "x@bounce.far.example", "a@far.example", 0).action, Action::Deliver);
        // someone else's server: reject, in the sample; quarantine outside it (pct=50)
        assert!(matches!(run(&z, "203.0.113.9", "x@far.example", "a@far.example", 10).action, Action::Reject(_)));
        assert_eq!(run(&z, "203.0.113.9", "x@far.example", "a@far.example", 70).action, Action::Junk);
        // a subdomain without a record: the organization's sp=
        assert_eq!(run(&z, "203.0.113.9", "x@far.example", "a@news.far.example", 10).action, Action::Junk);
        // SPF passes for another domain: not aligned
        assert!(matches!(run(&z, "192.0.2.10", "x@far.example", "a@strict.example", 0).action, Action::Reject(_)));
        assert_eq!(run(&z, "203.0.113.9", "x@else.example", "a@soft.example", 0).action, Action::Junk);
        // no record, two From addresses, DNS down: delivered
        assert_eq!(run(&z, "203.0.113.9", "x@else.example", "a@else.example", 0).action, Action::Deliver);
        let j = run(&z, "203.0.113.9", "x@far.example", "a@far.example, b@far.example", 0);
        assert_eq!(j.action, Action::Deliver);
        assert!(j.header.contains("dmarc=permerror"));
        let down = Zone { down: true, ..Zone::default() };
        let j = run(&down, "203.0.113.9", "x@far.example", "a@far.example", 0);
        assert_eq!(j.action, Action::Deliver);
        assert!(j.header.contains("spf=temperror") && j.header.contains("dmarc=temperror"), "{}", j.header);
    }

    #[test]
    fn our_results_on_top_theirs_renamed() {
        let mut out = Vec::new();
        rewrite(Cursor::new(msg("a@far.example")), "Authentication-Results: mx.office.example; spf=none\r\n", "mx.office.example", &mut |b| {
            out.extend_from_slice(b);
            Ok(())
        })
        .unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.starts_with("Return-Path: <x@far.example>\r\nAuthentication-Results: mx.office.example; spf=none\r\nReceived: from a\r\n\tby b\r\n"), "{s}");
        assert!(s.contains("X-Original-Authentication-Results: mx.office.example; dkim=pass"));
        assert!(s.contains("\r\nAuthentication-Results: other.example; spf=pass"));
        assert!(s.ends_with("\r\n\r\nbody\r\n"));
    }
}
