//! The rules on Phai's own kernel: the same [`Ruleset`] turned into Phai's set and written whole to
//! `/dev/phai-filter`, the door that stands there in place of nf_tables. That kernel starts closed; what it cannot
//! do is refused whole, so the rules from before stay.

use crate::seen::Standing;
use crate::{Base, Match, Ruleset, Verdict};
use phai_filter::door::{self, Counters};
use phai_filter::rules::{ct, ifname, Ports, Prefix, TCP};
use phai_filter::{Action, Dir, Family, Rule, RuleSet};

pub const DOOR: &str = "/dev/phai-filter";
/// Its device number: devices.txt's range for local use.
pub const MAJOR_MINOR: (u64, u64) = (240, 0);

fn prefix_len(mask: &[u8]) -> Option<u8> {
    let ones: u32 = mask.iter().map(|b| b.count_ones()).sum();
    // the mask must be leading ones only
    let mut want = ones;
    for b in mask {
        let bits = want.min(8);
        let m = if bits == 0 { 0 } else { 0xffu8 << (8 - bits) };
        if *b != m {
            return None;
        }
        want -= bits;
    }
    Some(ones as u8)
}

/// Puts a rule's word for one field: said twice, both would have to hold, and Phai's rule has room for one.
fn once<T>(field: &mut Option<T>, what: &str, v: T) -> Result<(), String> {
    match field.replace(v) {
        None => Ok(()),
        Some(_) => Err(format!("{what} twice in one rule")),
    }
}

/// The forward and NAT chains as Phai's kernel says them: one rule an interface. The rest of those chains (replies let back, what is invalid
/// dropped, the largest segment made to fit, all else dropped) that kernel does by itself, so chains that are anything but just what
/// `forward` and `masquerade` lines make are refused.
fn through(rs: &Ruleset) -> Result<Vec<Rule>, String> {
    let of = |rules: &[crate::Rule], v: Verdict| -> Vec<String> {
        rules.iter().filter(|r| r.verdict == v).filter_map(|r| if let Some(Match::IifName(n)) = r.matches.first() { Some(n.clone()) } else { None }).collect()
    };
    let links = crate::conf::Links { forward: of(&rs.forward, Verdict::Accept), masquerade: of(&rs.nat, Verdict::Masquerade) };
    let same = |a: &[crate::Rule], b: &[crate::Rule]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.matches == b.matches && a.verdict == b.verdict);
    let closed = |r: &crate::Rule| r.matches.is_empty() && r.verdict == Verdict::Drop;
    let forward = match rs.forward.split_last() {
        Some((last, rest)) if closed(last) => rest,
        // The chain's own policy is a drop too.
        _ => &rs.forward,
    };
    if !same(forward, &crate::forward_rules(&links)) || !same(&rs.nat, &crate::nat_rules(&links)) {
        return Err("forward and NAT rules that Phai's kernel does not know".into());
    }
    links
        .forward
        .iter()
        .map(|n| {
            // One that is masqueraded and not forwarded sends nothing on, so it needs no word.
            let action = if links.masquerade.contains(n) { Action::Masquerade } else { Action::Accept };
            let r = Rule { iface: Some(ifname(n.as_bytes()).ok_or("interface name")?), ..Rule::new(Dir::Forward, action) };
            r.check().map(|()| r).map_err(|e| format!("forward {n}: {e}"))
        })
        .collect()
}

/// Phai's set for these rules, or why its kernel cannot do them: whole, never half of them.
pub fn set(rs: &Ruleset) -> Result<RuleSet, String> {
    let through = through(rs)?;
    let mut rules = Vec::new();
    for r in &rs.input {
        let action = match r.verdict {
            Verdict::Accept => Action::Accept,
            Verdict::Drop => Action::Drop,
            Verdict::RejectPortUnreachable => Action::Reject,
            v => return Err(format!("{v:?} in the input chain")),
        };
        let mut p = Rule::new(Dir::In, action);
        for m in &r.matches {
            match m {
                Match::IifName(n) => once(&mut p.iface, "iifname", ifname(n.as_bytes()).ok_or("interface name")?)?,
                Match::OifNameNot(_) => return Err("oifname != in the input chain".into()),
                Match::CtAny(bits) => {
                    let (mut c, mut rest) = (0, *bits);
                    for (fw, ours) in [(crate::CT_NEW, ct::NEW), (crate::CT_ESTABLISHED, ct::ESTABLISHED), (crate::CT_RELATED, ct::RELATED), (crate::CT_INVALID, ct::INVALID)] {
                        if bits & fw != 0 {
                            c |= ours;
                            rest &= !fw;
                        }
                    }
                    if rest != 0 {
                        return Err(format!("ct state {rest:#x}"));
                    }
                    once(&mut p.ct, "ct state", c)?;
                }
                Match::Nfproto(n) => {
                    let v = match *n {
                        crate::NFPROTO_IPV4 => Family::V4,
                        crate::NFPROTO_IPV6 => Family::V6,
                        _ => return Err("nfproto".into()),
                    };
                    once(&mut p.family, "nfproto", v)?;
                }
                Match::L4proto(x) => once(&mut p.proto, "l4proto", *x)?,
                Match::Payload { base: Base::Transport, offset, value, mask } => match (offset, value.len(), mask) {
                    (2, 2, None) => once(&mut p.dport, "dport", Ports::one(u16::from_be_bytes([value[0], value[1]])))?,
                    (0, 2, None) => once(&mut p.sport, "sport", Ports::one(u16::from_be_bytes([value[0], value[1]])))?,
                    (0, 1, None) => once(&mut p.icmp_type, "icmp type", value[0])?,
                    (13, 1, Some(m)) if p.proto == Some(TCP) => once(&mut p.tcp_flags, "tcp flags", (m[0], value[0]))?,
                    _ => return Err(format!("transport payload at {offset}")),
                },
                Match::Payload { base: Base::Network, offset, value, mask } => match (p.family, offset, value.len()) {
                    (Some(Family::V6), 7, 1) if mask.is_none() => once(&mut p.hop, "ttl", value[0])?,
                    (Some(Family::V4), 8, 1) if mask.is_none() => once(&mut p.hop, "ttl", value[0])?,
                    (Some(Family::V4), 12, 4) | (Some(Family::V6), 8, 16) => {
                        let len = match mask {
                            Some(m) => prefix_len(m).ok_or("a mask that is no prefix")?,
                            None => value.len() as u8 * 8,
                        };
                        let mut addr = [0u8; 16];
                        addr[..value.len()].copy_from_slice(value);
                        once(&mut p.src, "saddr", Prefix { addr, len })?;
                    }
                    (Some(Family::V4), 16, 4) | (Some(Family::V6), 24, 16) => {
                        let len = match mask {
                            Some(m) => prefix_len(m).ok_or("a mask that is no prefix")?,
                            None => value.len() as u8 * 8,
                        };
                        let mut addr = [0u8; 16];
                        addr[..value.len()].copy_from_slice(value);
                        once(&mut p.dst, "daddr", Prefix { addr, len })?;
                    }
                    _ => return Err(format!("network payload at {offset} without a family")),
                },
            }
        }
        p.check().map_err(|e| format!("{}: {e}", r.comment))?;
        rules.push(p);
    }
    rules.extend(through);
    Ok(RuleSet { rules, policy_in: Action::Drop, policy_out: Action::Accept })
}

/// `phai-fw off`: nothing filtered.
pub fn open() -> RuleSet {
    RuleSet { rules: Vec::new(), policy_in: Action::Accept, policy_out: Action::Accept }
}

/// A set phai-fw put there keeps people out. Not the set the kernel starts with: it is as closed, but lets no ICMP in.
pub fn keeps_out(c: &Counters) -> bool {
    c.generation > 0 && !lets_all_in(c)
}

/// Known by the policy; a kernel from before it is told says only whether the set is phai-fw's own open one.
fn lets_all_in(c: &Counters) -> bool {
    c.policy_in == Some(Action::Accept) || c.fingerprint == door::fingerprint(&open())
}

pub fn standing(c: &Counters, want: &Ruleset) -> Standing {
    if lets_all_in(c) {
        return Standing::NotThere(if c.hits.is_empty() { "phai-fw off opened Phai's kernel".into() } else { "the kernel's set lets in what no rule of it decides".into() });
    }
    if c.generation == 0 {
        return Standing::Differs("no rules were given yet; Phai's kernel starts with every port closed".into());
    }
    match set(want) {
        Err(e) => Standing::Differs(e),
        Ok(s) if c.fingerprint == door::fingerprint(&s) => Standing::AsConf(want.len()),
        Ok(s) => Standing::Differs(format!("the kernel has another set, of {} rules; firewall.conf says {}", c.hits.len(), s.rules.len())),
    }
}

/// Whether this is Phai's kernel. A file of that name that is not the device is nothing; one that cannot be looked at is
/// an error, not Linux.
#[cfg(target_os = "linux")]
pub fn here() -> std::io::Result<bool> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    match std::fs::symlink_metadata(DOOR) {
        Ok(m) => Ok(m.file_type().is_char_device() && m.rdev() == MAJOR_MINOR.0 << 8 | MAJOR_MINOR.1),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// One write is one whole set.
#[cfg(target_os = "linux")]
pub fn send(s: &RuleSet) -> std::io::Result<()> {
    use std::io::Write;
    let b = door::encode(s);
    let n = std::fs::OpenOptions::new().write(true).open(DOOR)?.write(&b)?;
    if n == b.len() { Ok(()) } else { Err(std::io::Error::other("the rules were taken in part")) }
}

/// One read is the counters of one moment.
#[cfg(target_os = "linux")]
pub fn counters() -> std::io::Result<Counters> {
    use std::io::Read;
    let mut b = vec![0; 12 + 8 * (phai_filter::rules::MAX_RULES + 256)];
    let n = std::fs::File::open(DOOR)?.read(&mut b)?;
    Counters::decode(&b[..n]).ok_or_else(|| std::io::Error::other("counters that phai-fw does not know"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(matches: Vec<Match>) -> Result<RuleSet, String> {
        let r = crate::Rule { matches, verdict: Verdict::Accept, comment: "a test".into() };
        set(&Ruleset { input: vec![r], ..Ruleset::new(&[]) })
    }

    /// A second word for the same field would silently take the place of the first: the rule would let in more than it says.
    #[test]
    fn a_field_said_twice_is_refused() {
        let port = |p: u16| Match::Payload { base: Base::Transport, offset: 2, value: p.to_be_bytes().to_vec(), mask: None };
        assert!(one(vec![Match::L4proto(TCP), port(22)]).is_ok());
        assert!(one(vec![Match::L4proto(TCP), port(22), port(80)]).unwrap_err().contains("dport twice"));
        assert!(one(vec![Match::L4proto(TCP), Match::L4proto(17)]).unwrap_err().contains("l4proto twice"));
        assert!(one(vec![Match::CtAny(crate::CT_NEW), Match::CtAny(crate::CT_RELATED)]).unwrap_err().contains("ct state twice"));
        let v4 = || Match::Nfproto(crate::NFPROTO_IPV4);
        assert!(one(vec![v4(), v4()]).unwrap_err().contains("nfproto twice"));
        let from = |a: u8| Match::Payload { base: Base::Network, offset: 12, value: vec![a, 0, 0, 1], mask: None };
        assert!(one(vec![v4(), from(10)]).is_ok());
        assert!(one(vec![v4(), from(10), from(11)]).unwrap_err().contains("saddr twice"));
    }

    #[test]
    fn a_ct_state_it_does_not_know_is_refused() {
        assert!(one(vec![Match::CtAny(crate::CT_ESTABLISHED | crate::CT_RELATED)]).is_ok());
        assert!(one(vec![Match::CtAny(crate::CT_ESTABLISHED | 1 << 6)]).unwrap_err().contains("ct state 0x40"));
    }
}
