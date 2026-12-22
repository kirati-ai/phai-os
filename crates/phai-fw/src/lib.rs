//! `phai-fw`: Phai's firewall (docs/blueprint.md 2.8, ร4, in place of the `nft` command).
//!
//! The filtering itself stays in the kernel (nf_tables); what changes is who tells it the rules.
//! [`Rule`]s are built here, turned into nf_tables expressions ([`nft`]) and sent in one batch
//! over netlink (NETLINK_NETFILTER, linux/netfilter/nfnetlink.h and nf_tables.h, the kernel's
//! own interface), so the whole set changes at once or not at all.
//!
//! On Phai's own kernel the same rules go to its `/dev/phai-filter` instead ([`phai_kernel`]).
//!
//! [`base`] is the ruleset Alpine ships in /etc/nftables.nft, rule for rule; [`conf`] adds the
//! ports Phai opens (/etc/phai/firewall.conf).

pub mod conf;
pub mod file;
pub mod nft;
pub mod phai_kernel;
pub mod seen;
#[cfg(target_os = "linux")]
pub mod net;

/// ct state bits (linux/netfilter/nf_conntrack_common.h: NF_CT_STATE_BIT and IP_CT_*).
pub const CT_INVALID: u32 = 1;
pub const CT_ESTABLISHED: u32 = 1 << 1;
pub const CT_RELATED: u32 = 1 << 2;
pub const CT_NEW: u32 = 1 << 3;

/// nfproto values (linux/netfilter.h).
pub const NFPROTO_IPV4: u8 = 2;
pub const NFPROTO_IPV6: u8 = 10;

/// IP protocol numbers.
pub const ICMP: u8 = 1;
pub const TCP: u8 = 6;
pub const UDP: u8 = 17;
pub const ICMPV6: u8 = 58;

/// Where a payload match reads from (enum nft_payload_bases).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base {
    Network = 1,
    Transport = 2,
}

/// One condition of a rule.
#[derive(Debug, Clone, PartialEq)]
pub enum Match {
    /// The packet came in on this interface (meta iifname).
    IifName(String),
    /// The interface a packet leaves by is not this one (forwarded and NAT chains only).
    OifNameNot(String),
    /// Any of these ct state bits is set (ct state & mask != 0).
    CtAny(u32),
    /// IPv4 or IPv6 (meta nfproto), in an inet table.
    Nfproto(u8),
    /// The transport protocol (meta l4proto).
    L4proto(u8),
    /// Bytes of a header equal these, under a mask when given.
    Payload { base: Base, offset: u32, value: Vec<u8>, mask: Option<Vec<u8>> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Accept,
    Drop,
    /// reject with icmpx type port-unreachable.
    RejectPortUnreachable,
    /// `tcp option maxseg size set rt mtu`: the MSS of a SYN lowered to what the route carries;
    /// the packet goes on to the next rule.
    ClampMss,
    /// `masquerade`: the source becomes this machine's address on the way out (a NAT chain only).
    Masquerade,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub matches: Vec<Match>,
    pub verdict: Verdict,
    pub comment: String,
}

fn rule(matches: Vec<Match>, verdict: Verdict, comment: &str) -> Rule {
    Rule { matches, verdict, comment: comment.to_string() }
}

/// A port open to the network.
#[derive(Debug, Clone, PartialEq)]
pub struct Port {
    pub proto: u8,
    pub port: u16,
    pub comment: String,
    /// Open only to the office's own networks ([`LAN_V4`], [`LAN_V6`]), never to the internet a
    /// server's other card may face (the shared folders, docs/smb.md ส6).
    pub lan_only: bool,
    /// `on SERVICE`: open only while that service is turned on (linked in a runlevel), as SSH
    /// is (docs/security.md, closed by default); [`conf::open_now`] leaves it out otherwise.
    pub service: Option<String>,
}

/// The office's own IPv4 networks: RFC 1918's private ranges and RFC 3927's link-local.
pub const LAN_V4: [([u8; 4], u8); 4] = [([10, 0, 0, 0], 8), ([172, 16, 0, 0], 12), ([192, 168, 0, 0], 16), ([169, 254, 0, 0], 16)];
/// The office's own IPv6 networks: unique local fc00::/7 (RFC 4193) and link-local fe80::/10 (RFC 4291).
pub const LAN_V6: [([u8; 2], u8); 2] = [([0xfc, 0x00], 7), ([0xfe, 0x80], 10)];

/// A source address in `prefix/len` (the network header's saddr: IPv4 at byte 12, IPv6 at 8).
fn source_in(prefix: &[u8], len: u8, offset: u32, size: usize) -> Match {
    let mut value = vec![0u8; size];
    let mut mask = vec![0u8; size];
    for (i, m) in mask.iter_mut().enumerate() {
        let bits = (len as usize).saturating_sub(i * 8).min(8);
        *m = if bits == 0 { 0 } else { 0xffu8 << (8 - bits) };
        value[i] = prefix.get(i).copied().unwrap_or(0) & *m;
    }
    Match::Payload { base: Base::Network, offset, value, mask: Some(mask) }
}

impl Port {
    /// The rules that open it: one, or one for each of the office's networks when `lan_only`.
    pub fn rules(&self) -> Vec<Rule> {
        let port = vec![Match::L4proto(self.proto), Match::Payload { base: Base::Transport, offset: 2, value: self.port.to_be_bytes().to_vec(), mask: None }];
        if !self.lan_only {
            return vec![rule(port, Verdict::Accept, &self.comment)];
        }
        let v4 = LAN_V4.iter().map(|(p, l)| (NFPROTO_IPV4, source_in(p, *l, 12, 4)));
        let v6 = LAN_V6.iter().map(|(p, l)| (NFPROTO_IPV6, source_in(p, *l, 8, 16)));
        v4.chain(v6)
            .map(|(nf, from)| {
                let mut m = vec![Match::Nfproto(nf), from];
                m.extend(port.iter().cloned());
                rule(m, Verdict::Accept, &self.comment)
            })
            .collect()
    }
}

fn icmp_types(nfproto: u8, l4: u8, types: &[u8], extra: &[Match], comment: &str) -> Vec<Rule> {
    // nft makes one rule with an anonymous set; one rule per type is the same filter.
    types
        .iter()
        .map(|t| {
            let mut m = vec![Match::Nfproto(nfproto), Match::L4proto(l4), Match::Payload { base: Base::Transport, offset: 0, value: vec![*t], mask: None }];
            m.extend_from_slice(extra);
            rule(m, Verdict::Accept, comment)
        })
        .collect()
}

/// fe80::/10, the IPv6 link-local addresses (RFC 4291 2.5.6), as an ip6 saddr match.
fn link_local_source() -> Match {
    let mut value = vec![0u8; 16];
    value[0] = 0xfe;
    value[1] = 0x80;
    let mut mask = vec![0u8; 16];
    mask[0] = 0xff;
    mask[1] = 0xc0;
    Match::Payload { base: Base::Network, offset: 8, value, mask: Some(mask) }
}

/// The input chain of Alpine's /etc/nftables.nft (the nftables package, as on Phai's CD), in
/// its order, then the ports given.
pub fn input_rules(ports: &[Port]) -> Vec<Rule> {
    let mut r = vec![
        rule(vec![Match::IifName("lo".into())], Verdict::Accept, "Accept any localhost traffic"),
        rule(vec![Match::CtAny(CT_ESTABLISHED | CT_RELATED)], Verdict::Accept, "Accept traffic originated from us"),
        rule(vec![Match::CtAny(CT_INVALID)], Verdict::Drop, "Drop invalid connections"),
        rule(
            vec![Match::L4proto(TCP), Match::Payload { base: Base::Transport, offset: 2, value: 113u16.to_be_bytes().to_vec(), mask: None }],
            Verdict::RejectPortUnreachable,
            "Reject AUTH to make it fail fast",
        ),
    ];
    // ip protocol icmp icmp type { echo-reply, destination-unreachable, echo-request, time-exceeded, parameter-problem }
    r.extend(icmp_types(NFPROTO_IPV4, ICMP, &[0, 3, 8, 11, 12], &[], "Accept ICMP"));
    r.extend(icmp_types(NFPROTO_IPV6, ICMPV6, &[1, 2, 3, 4, 128, 129], &[], "Accept basic IPv6 functionality"));
    // Router and neighbour discovery only from the link itself: hop limit 255 (RFC 4861 6.1, 7.1).
    let hop255 = Match::Payload { base: Base::Network, offset: 7, value: vec![255], mask: None };
    r.extend(icmp_types(NFPROTO_IPV6, ICMPV6, &[133, 134, 135, 136], &[hop255], "Allow IPv6 SLAAC"));
    r.extend(icmp_types(NFPROTO_IPV6, ICMPV6, &[130, 131, 132, 143], &[link_local_source()], "Allow IPv6 multicast listener discovery on link-local"));
    r.push(rule(
        vec![
            Match::Nfproto(NFPROTO_IPV6),
            link_local_source(),
            Match::L4proto(UDP),
            Match::Payload { base: Base::Transport, offset: 0, value: 547u16.to_be_bytes().to_vec(), mask: None },
            Match::Payload { base: Base::Transport, offset: 2, value: 546u16.to_be_bytes().to_vec(), mask: None },
        ],
        Verdict::Accept,
        "Accept DHCPv6 replies from IPv6 link-local addresses",
    ));
    r.extend(ports.iter().flat_map(Port::rules));
    r
}

/// The whole ruleset: table `inet phai` with input (policy drop), forward (drop) and output
/// (accept), as Alpine's table `inet filter` has them.
#[derive(Debug, Clone, PartialEq)]
pub struct Ruleset {
    pub table: String,
    pub input: Vec<Rule>,
    pub forward: Vec<Rule>,
    /// A `postrouting` NAT chain is made only when there is a rule for it.
    pub nat: Vec<Rule>,
}

/// The forward chain's rules for `forward` lines: TCP's MSS clamped, replies let back, what comes
/// in by each interface let through. Nothing at all without a `forward` line (policy drop).
pub fn forward_rules(links: &conf::Links) -> Vec<Rule> {
    if links.forward.is_empty() {
        return Vec::new();
    }
    let syn = Match::Payload { base: Base::Transport, offset: 13, value: vec![0x02], mask: Some(vec![0x02]) };
    let mut r = vec![
        rule(vec![Match::L4proto(TCP), syn], Verdict::ClampMss, "Clamp TCP MSS to the route's MTU"),
        rule(vec![Match::CtAny(CT_ESTABLISHED | CT_RELATED)], Verdict::Accept, "Accept replies"),
        rule(vec![Match::CtAny(CT_INVALID)], Verdict::Drop, "Drop invalid connections"),
    ];
    for i in &links.forward {
        r.push(rule(vec![Match::IifName(i.clone())], Verdict::Accept, &format!("Forward what comes in by {i}")));
    }
    r
}

/// The NAT chain's rules for `masquerade` lines: what came in by the interface leaves by another
/// with this machine's address.
pub fn nat_rules(links: &conf::Links) -> Vec<Rule> {
    links
        .masquerade
        .iter()
        .map(|i| rule(vec![Match::IifName(i.clone()), Match::OifNameNot(i.clone())], Verdict::Masquerade, &format!("Masquerade what came in by {i}")))
        .collect()
}

impl Ruleset {
    pub fn new(ports: &[Port]) -> Ruleset {
        Ruleset::with_links(ports, &conf::Links::default())
    }

    pub fn with_links(ports: &[Port], links: &conf::Links) -> Ruleset {
        let mut r = Ruleset { table: "phai".into(), input: input_rules(ports), forward: forward_rules(links), nat: nat_rules(links) };
        // the policy alone is not enough: when a table takes another's place, the kernel (6.18,
        // seen) unhooks the old chain before the new one's drop policy counts, and for that moment
        // the new chain lets everything in that no rule stops. A last rule stops it.
        for chain in [&mut r.input, &mut r.forward] {
            chain.push(rule(vec![], Verdict::Drop, "Drop everything else"));
        }
        r
    }

    /// How many rules in all.
    pub fn len(&self) -> usize {
        self.input.len() + self.forward.len() + self.nat.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The rules as `nft list` would show them, for people.
    pub fn describe(&self) -> String {
        let rules = |s: &mut String, list: &[Rule]| {
            for r in list {
                s.push_str("\t\t");
                for m in &r.matches {
                    s.push_str(&describe_match(m));
                    s.push(' ');
                }
                s.push_str(match r.verdict {
                    Verdict::Accept => "accept",
                    Verdict::Drop => "drop",
                    Verdict::RejectPortUnreachable => "reject with icmpx port-unreachable",
                    Verdict::ClampMss => "tcp option maxseg size set rt mtu",
                    Verdict::Masquerade => "masquerade",
                });
                s.push_str(&format!("  # {}\n", r.comment));
            }
        };
        let mut s = format!("table inet {} {{\n\tchain input {{ policy drop\n", self.table);
        rules(&mut s, &self.input);
        s.push_str("\t}\n\tchain forward { policy drop\n");
        rules(&mut s, &self.forward);
        s.push_str("\t}\n\tchain output { policy accept }\n");
        if !self.nat.is_empty() {
            s.push_str("\tchain postrouting { type nat hook postrouting priority srcnat\n");
            rules(&mut s, &self.nat);
            s.push_str("\t}\n");
        }
        s.push_str("}\n");
        s
    }
}

fn describe_match(m: &Match) -> String {
    match m {
        Match::IifName(n) => format!("iifname {n}"),
        Match::OifNameNot(n) => format!("oifname != {n}"),
        Match::CtAny(bits) => {
            let mut names = Vec::new();
            for (b, n) in [(CT_INVALID, "invalid"), (CT_ESTABLISHED, "established"), (CT_RELATED, "related"), (CT_NEW, "new")] {
                if bits & b != 0 {
                    names.push(n);
                }
            }
            format!("ct state {{{}}}", names.join(","))
        }
        Match::Nfproto(p) => format!("meta nfproto {}", if *p == NFPROTO_IPV4 { "ipv4" } else { "ipv6" }),
        Match::L4proto(p) => format!(
            "meta l4proto {}",
            match *p {
                TCP => "tcp".to_string(),
                UDP => "udp".to_string(),
                ICMP => "icmp".to_string(),
                ICMPV6 => "ipv6-icmp".to_string(),
                o => o.to_string(),
            }
        ),
        Match::Payload { base, offset, value, mask } => {
            let v: Vec<String> = value.iter().map(|b| format!("{b:02x}")).collect();
            let m = mask.as_ref().map(|m| format!(" & {}", m.iter().map(|b| format!("{b:02x}")).collect::<String>())).unwrap_or_default();
            format!("@{}h,{},{}{m} == {}", if *base == Base::Network { "n" } else { "t" }, offset * 8, value.len() * 8, v.join(""))
        }
    }
}

#[cfg(test)]
mod tests;
