use super::*;

#[test]
fn the_base_follows_alpines_input_chain_in_order() {
    let r = input_rules(&[]);
    assert_eq!(r[0].matches, vec![Match::IifName("lo".into())]);
    assert_eq!(r[1].matches, vec![Match::CtAny(CT_ESTABLISHED | CT_RELATED)]);
    assert_eq!((r[2].matches.clone(), r[2].verdict), (vec![Match::CtAny(CT_INVALID)], Verdict::Drop));
    assert_eq!(r[3].verdict, Verdict::RejectPortUnreachable);
    // 5 ICMP types, 6 + 4 + 4 ICMPv6, one DHCPv6: 4 + 5 + 14 + 1.
    assert_eq!(r.len(), 24);
    assert_eq!(r.last().unwrap().comment, "Accept DHCPv6 replies from IPv6 link-local addresses");
}

#[test]
fn phais_ports_come_after_the_base() {
    let ports = conf::default_ports();
    assert_eq!(
        ports.iter().map(|p| (p.proto, p.port)).collect::<Vec<_>>(),
        vec![(TCP, 22), (TCP, 80), (TCP, 443), (UDP, 5353), (TCP, 7419), (UDP, 123), (TCP, 445), (UDP, 3702), (TCP, 5357), (UDP, 67), (UDP, 53), (TCP, 53), (TCP, 3306), (TCP, 25), (TCP, 143), (TCP, 993), (TCP, 587), (TCP, 465), (TCP, 631), (TCP, 5601)]
    );
    let r = input_rules(&ports);
    assert_eq!(r.len(), 99, "24 of the base, 6 ports, 445, 3702 and 5357 six times each (the office's networks only), 67, 53 twice six times, 3306 six times, 25, then the people's mail ports and the printers' IPP six times each, then Phai Desk's relay once");
    assert!(r[30..48].iter().all(|r| matches!(r.matches[0], Match::Nfproto(_))), "445, 3702, 5357 never without their source");
    assert!(!matches!(r[48].matches[0], Match::Nfproto(_)), "DHCP from anywhere: its asks come from 0.0.0.0");
    assert!(r[49..67].iter().all(|r| matches!(r.matches[0], Match::Nfproto(_))), "DNS and the database never without their source");
    assert!(!matches!(r[67].matches[0], Match::Nfproto(_)), "mail from other mail servers: from anywhere");
    assert!(r[68..98].iter().all(|r| matches!(r.matches[0], Match::Nfproto(_))), "reading and sending mail from the office's networks only");
    assert!(!matches!(r[98].matches[0], Match::Nfproto(_)), "the relay from anywhere: agents away from the office come through the router");
    assert_eq!(r[24].matches[1], Match::Payload { base: Base::Transport, offset: 2, value: vec![0, 22], mask: None });
}

#[test]
fn the_conf_refuses_what_it_does_not_know() {
    assert!(conf::parse("tcp 0 x").is_err());
    assert!(conf::parse("sctp 9 x").is_err());
    assert!(conf::parse("tcp 70000").is_err());
    assert_eq!(conf::parse("udp 69").unwrap()[0].comment, "udp 69");
}

/// Walks netlink attributes: (type without the nested flag, payload).
fn attrs(b: &[u8]) -> Vec<(u16, &[u8])> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= b.len() {
        let len = u16::from_ne_bytes([b[i], b[i + 1]]) as usize;
        let kind = u16::from_ne_bytes([b[i + 2], b[i + 3]]) & 0x7fff;
        out.push((kind, &b[i + 4..i + len]));
        i += (len + 3) & !3;
    }
    out
}

#[test]
fn a_port_rule_is_meta_cmp_payload_cmp_immediate() {
    let p = Port { proto: TCP, port: 22, comment: "SSH".into(), lan_only: false, service: None };
    let (batch, seqs) = nft::apply(&Ruleset { table: "phai".into(), input: p.rules(), forward: vec![], nat: vec![] }, 100);
    // BEGIN, newtable, deltable, newtable, 3 chains, 1 rule, END.
    assert_eq!(seqs, (101..=107).collect::<Vec<_>>());
    // Walk the messages; the 8th is the rule.
    let mut msgs = Vec::new();
    let mut i = 0;
    while i < batch.len() {
        let len = u32::from_ne_bytes(batch[i..i + 4].try_into().unwrap()) as usize;
        msgs.push(&batch[i..i + len]);
        i += len;
    }
    assert_eq!(msgs.len(), 9);
    let kind = |m: &[u8]| u16::from_ne_bytes([m[4], m[5]]);
    assert_eq!(kind(msgs[0]), nft::NFNL_MSG_BATCH_BEGIN);
    assert_eq!(&msgs[0][18..20], &[0, 10]); // res_id NFNL_SUBSYS_NFTABLES, big-endian
    assert_eq!(kind(msgs[8]), nft::NFNL_MSG_BATCH_END);
    assert_eq!(kind(msgs[1]), (10 << 8) | nft::NFT_MSG_NEWTABLE);
    assert_eq!(kind(msgs[2]), (10 << 8) | nft::NFT_MSG_DELTABLE);
    assert_eq!(kind(msgs[7]), (10 << 8) | nft::NFT_MSG_NEWRULE);
    assert_eq!(msgs[7][16], 1); // NFPROTO_INET
    let top = attrs(&msgs[7][20..]);
    assert_eq!(top[0], (1, &b"phai\0"[..]));
    assert_eq!(top[1], (2, &b"input\0"[..]));
    let names: Vec<&[u8]> = attrs(top[2].1).iter().map(|(_, e)| attrs(e)[0].1).collect();
    assert_eq!(names, vec![&b"meta\0"[..], b"cmp\0", b"payload\0", b"cmp\0", b"immediate\0"]);
    // The payload reads 2 bytes at offset 2 of the transport header, big-endian numbers.
    let payload = attrs(top[2].1)[2].1;
    let data = attrs(attrs(payload)[1].1);
    assert_eq!(data[1], (2, &[0, 0, 0, 2][..])); // base: transport
    assert_eq!(data[2], (3, &[0, 0, 0, 2][..])); // offset 2
    assert_eq!(data[3], (4, &[0, 0, 0, 2][..])); // len 2
    // The verdict: immediate into the verdict register, NF_ACCEPT.
    let imm = attrs(attrs(attrs(top[2].1)[4].1)[1].1);
    assert_eq!(imm[0], (1, &[0, 0, 0, 0][..]));
    let code = attrs(attrs(imm[1].1)[0].1)[0];
    assert_eq!(code, (1, &[0, 0, 0, 1][..]));
    // The comment rides as nft's userdata TLV.
    assert_eq!(top[3], (7, &[0, 4, b'S', b'S', b'H', 0][..]));
}

#[test]
fn chains_hook_where_alpines_do() {
    let (batch, _) = nft::apply(&Ruleset::new(&[]), 0);
    let mut i = 0;
    let mut chains = Vec::new();
    while i < batch.len() {
        let len = u32::from_ne_bytes(batch[i..i + 4].try_into().unwrap()) as usize;
        let m = &batch[i..i + len];
        if u16::from_ne_bytes([m[4], m[5]]) == (10 << 8) | nft::NFT_MSG_NEWCHAIN {
            let a = attrs(&m[20..]);
            let hook = attrs(a[2].1);
            chains.push((String::from_utf8_lossy(a[1].1).trim_end_matches('\0').to_string(), hook[0].1.to_vec(), a[3].1.to_vec()));
        }
        i += len;
    }
    assert_eq!(
        chains,
        vec![
            ("input".into(), vec![0, 0, 0, 1], vec![0, 0, 0, 0]),   // LOCAL_IN, policy drop
            ("forward".into(), vec![0, 0, 0, 2], vec![0, 0, 0, 0]), // FORWARD, drop
            ("output".into(), vec![0, 0, 0, 3], vec![0, 0, 0, 1]),  // LOCAL_OUT, accept
        ]
    );
}

#[test]
fn ct_state_is_masked_in_the_hosts_order_and_compared_not_equal_zero() {
    let e = nft::match_exprs(&Match::CtAny(CT_ESTABLISHED | CT_RELATED));
    assert_eq!(e.len(), 3);
    let bitwise = attrs(attrs(&e[1].0)[1].1);
    let mask = attrs(bitwise[3].1)[0].1;
    assert_eq!(mask, &6u32.to_ne_bytes());
}

#[test]
fn every_message_is_four_byte_aligned() {
    let (batch, _) = nft::apply(&Ruleset::new(&conf::default_ports()), 0);
    let mut i = 0;
    while i < batch.len() {
        let len = u32::from_ne_bytes(batch[i..i + 4].try_into().unwrap()) as usize;
        assert_eq!(len % 4, 0);
        i += len;
    }
    assert_eq!(i, batch.len());
}

#[test]
fn the_cds_file_says_what_the_default_says() {
    let file = include_str!("../../../server/iso/overlay/etc/phai/firewall.conf");
    assert_eq!(conf::parse(file).unwrap(), conf::default_ports());
}

#[test]
fn the_shared_folders_open_only_to_the_offices_own_networks() {
    let ports = crate::conf::parse("lan tcp 445  shared folders
tcp 22 SSH
lanes tcp 1 x
");
    assert!(ports.is_err(), "lanes is no protocol");
    let ports = crate::conf::parse("lan tcp 445  shared folders
tcp 22 lan party
").unwrap();
    assert!(ports[0].lan_only && !ports[1].lan_only);
    assert_eq!(ports[1].comment, "lan party", "lan after the port is the comment's");
    let rules = ports[0].rules();
    assert_eq!(rules.len(), 6, "four IPv4 networks and two IPv6");
    let d = Ruleset { table: "phai".into(), input: rules, forward: vec![], nat: vec![] }.describe();
    for want in [
        "meta nfproto ipv4 @nh,96,32 & ff000000 == 0a000000 meta l4proto tcp @th,16,16 == 01bd accept",
        "meta nfproto ipv4 @nh,96,32 & fff00000 == ac100000",
        "meta nfproto ipv4 @nh,96,32 & ffff0000 == c0a80000",
        "meta nfproto ipv4 @nh,96,32 & ffff0000 == a9fe0000",
        "meta nfproto ipv6 @nh,64,128 & fe000000000000000000000000000000 == fc000000000000000000000000000000",
        "meta nfproto ipv6 @nh,64,128 & ffc00000000000000000000000000000 == fe800000000000000000000000000000",
    ] {
        assert!(d.contains(want), "{want}
{d}");
    }
    // a public address matches none: 8.8.8.8 against each IPv4 network
    for (p, l) in crate::LAN_V4 {
        let m = if l == 0 { 0 } else { u32::MAX << (32 - l) };
        assert_ne!(u32::from_be_bytes([8, 8, 8, 8]) & m, u32::from_be_bytes(p) & m);
    }
}

#[test]
fn forward_and_masquerade_for_the_vpn() {
    let text = "tcp 22 SSH\nforward phai-vpn0 the VPN's devices reach the office (phai-vpn)\nmasquerade phai-vpn0 they leave as this server (phai-vpn)\nforward phai-vpn0 twice is once\n";
    let links = conf::links(text).unwrap();
    assert_eq!(links.forward, vec!["phai-vpn0".to_string()]);
    assert_eq!(links.masquerade, vec!["phai-vpn0".to_string()]);
    assert_eq!(conf::parse(text).unwrap().len(), 1, "the ports' reader passes over them");
    assert!(conf::links("forward").is_err(), "an interface is needed");
    assert!(conf::links("forward a/b").is_err());
    assert!(conf::links("masquerade sixteen-letters-x").is_err(), "IFNAMSIZ");
    assert_eq!(conf::links("# forward x\n").unwrap(), conf::Links::default());

    let rs = Ruleset::with_links(&conf::parse(text).unwrap(), &links);
    assert_eq!(rs.forward.len(), 5, "clamp, replies, invalid, the interface, the last drop");
    assert_eq!(rs.forward[0].verdict, Verdict::ClampMss);
    assert_eq!(rs.nat.len(), 1);
    let shown = rs.describe();
    assert!(shown.contains("tcp option maxseg size set rt mtu"));
    assert!(shown.contains("iifname phai-vpn0 oifname != phai-vpn0 masquerade"));
    assert!(shown.contains("type nat hook postrouting"));

    // the batch: a fourth chain, nat at postrouting, priority 100; the clamp as rt, byteorder, exthdr
    let (batch, seqs) = nft::apply(&rs, 0);
    let mut i = 0;
    let (mut chains, mut exprs_seen) = (Vec::new(), Vec::new());
    while i < batch.len() {
        let len = u32::from_ne_bytes(batch[i..i + 4].try_into().unwrap()) as usize;
        let m = &batch[i..i + len];
        let kind = u16::from_ne_bytes([m[4], m[5]]);
        if kind == (10 << 8) | nft::NFT_MSG_NEWCHAIN {
            let a = attrs(&m[20..]);
            let hook = attrs(a[2].1);
            chains.push((String::from_utf8_lossy(a[1].1).trim_end_matches('\0').to_string(), hook[0].1.to_vec(), hook[1].1.to_vec(), String::from_utf8_lossy(a[4].1).trim_end_matches('\0').to_string()));
        }
        if kind == (10 << 8) | nft::NFT_MSG_NEWRULE {
            let a = attrs(&m[20..]);
            let names: Vec<String> = attrs(a[2].1).iter().map(|(_, e)| String::from_utf8_lossy(attrs(e)[0].1).trim_end_matches('\0').to_string()).collect();
            exprs_seen.push(names.join(" "));
        }
        i += len;
    }
    assert_eq!(chains[3], ("postrouting".into(), vec![0, 0, 0, 4], vec![0, 0, 0, 100], "nat".into()));
    assert!(exprs_seen.iter().any(|e| e == "meta cmp payload bitwise cmp rt byteorder exthdr"), "{exprs_seen:?}");
    assert!(exprs_seen.iter().any(|e| e == "meta cmp meta cmp masq"), "{exprs_seen:?}");
    assert_eq!(seqs.len(), 6 + rs.len() + 1, "every message acknowledged");

    // no forward line: the forward chain stays empty, no NAT chain at all (no nf_nat needed)
    let plain = Ruleset::new(&conf::default_ports());
    assert!(plain.forward.len() == 1 && plain.nat.is_empty(), "only the last drop");
}

#[test]
fn ssh_is_open_only_while_phai_ssh_is_turned_on() {
    let ports = conf::default_ports();
    assert_eq!(ports[0].service.as_deref(), Some("phai-ssh"), "22 is `on phai-ssh` by default");
    // SSH and Phai Desk's relay (ศูนย์รีโมทไผ่, last) wait on their services; nothing else does
    let last = ports.len() - 1;
    assert_eq!((ports[last].port, ports[last].service.as_deref()), (5601, Some("phai-desk-relay")));
    assert!(ports[1..last].iter().all(|p| p.service.is_none()), "only SSH and the relay wait on their services");
    // no key at install: phai-ssh is in no runlevel, 22 is closed; the relay is off until it is turned on
    let off = conf::open_now(&ports, |_| false);
    assert!(!off.iter().any(|p| p.port == 22 && p.proto == TCP), "closed by default");
    assert!(!off.iter().any(|p| p.port == 5601), "the relay's port is closed by default");
    assert_eq!(input_rules(&off).len(), 97, "the 99 of every port less SSH's one and the relay's one");
    // a key given at install, a TEST CD (PHAI_TEST_KEY: genapkovl links phai-ssh), or turned on later
    let on = conf::open_now(&ports, |s| s == "phai-ssh");
    assert_eq!(on, ports[..last].to_vec(), "turned on: everything but the relay, 22 first as before");
    assert_eq!(conf::open_now(&ports, |s| s == "phai-desk-relay").last().map(|p| p.port), Some(5601), "the relay turned on opens 5601");
    assert_eq!(input_rules(&on)[24].matches[1], Match::Payload { base: Base::Transport, offset: 2, value: vec![0, 22], mask: None });
    // another service turned on opens nothing of SSH's
    assert!(!conf::open_now(&ports, |s| s == "sshd").iter().any(|p| p.port == 22));
}

#[test]
fn on_service_lines_are_read_and_odd_ones_refused() {
    let p = conf::parse("on phai-ssh tcp 22 SSH\non my-app lan udp 9000 a game\n").unwrap();
    assert_eq!((p[0].service.as_deref(), p[0].lan_only, p[0].port, p[0].comment.as_str()), (Some("phai-ssh"), false, 22, "SSH"));
    assert_eq!((p[1].service.as_deref(), p[1].lan_only, p[1].proto), (Some("my-app"), true, UDP));
    for bad in ["on", "on phai-ssh", "on phai-ssh 22", "on ../x tcp 22", "on a/b tcp 22", "on lan tcp 22 x", "online tcp 1", "lan on x tcp 22"] {
        assert!(conf::parse(bad).is_err(), "{bad}");
    }
    assert!(conf::parse("on phai-ssh tcp 22").unwrap()[0].comment == "tcp 22");
    assert!(conf::parse(&format!("on {} tcp 1", "x".repeat(65))).is_err(), "a name of at most 64");
}

#[test]
fn a_machine_installed_before_keeps_no_ssh_port_open_by_mistake() {
    // the line every CD wrote before `on`: read as `on phai-ssh`
    let old = conf::parse("tcp 22   SSH\n").unwrap();
    assert_eq!(old[0].service.as_deref(), Some("phai-ssh"));
    // the owner's own words for 22: open always, as they wrote it
    assert_eq!(conf::parse("tcp 22 SSH for the branch office").unwrap()[0].service, None);
    assert_eq!(conf::parse("lan tcp 22 SSH").unwrap()[0].service, None);
    assert_eq!(conf::parse("tcp 2222 SSH").unwrap()[0].service, None);
}

#[test]
fn turned_on_means_linked_in_a_runlevel() {
    let root = std::env::temp_dir().join(format!("phai-fw-runlevels-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("default")).unwrap();
    std::fs::create_dir_all(root.join("boot")).unwrap();
    assert!(!conf::linked_under(&root, "phai-ssh"), "no link: off");
    // rc-update's link (a file here: Windows makes no symlink without rights; symlink_metadata reads both)
    std::fs::write(root.join("default").join("phai-ssh"), "").unwrap();
    std::fs::write(root.join("boot").join("phai-fw"), "").unwrap();
    assert!(conf::linked_under(&root, "phai-ssh") && conf::linked_under(&root, "phai-fw"), "any runlevel counts");
    assert!(!conf::linked_under(&root, "../default/phai-ssh") && !conf::linked_under(&root, ""), "only a service's name");
    // phai-ssh restarting or crashed: the link is still there, so a reload meanwhile keeps 22 open
    let on = |s: &str| conf::linked_under(&root, s);
    assert!(conf::open_now(&conf::default_ports(), on).iter().any(|p| p.port == 22));
    // rc-update del: closed at the next apply
    std::fs::remove_file(root.join("default").join("phai-ssh")).unwrap();
    assert!(!conf::open_now(&conf::default_ports(), |s| conf::linked_under(&root, s)).iter().any(|p| p.port == 22));
    assert!(!conf::linked_under(&root.join("none"), "phai-ssh"), "no runlevels at all: off");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn refresh_never_turns_on_a_firewall_turned_off() {
    let ports = conf::default_ports();
    assert!(!conf::refresh_wanted(&ports, Some("phai-ssh"), |s| s == "phai-ssh"), "phai-fw off: nothing");
    assert!(conf::refresh_wanted(&ports, Some("phai-ssh"), |s| s == "phai-fw"), "SSH turned off: closed now");
    assert!(conf::refresh_wanted(&ports, None, |s| s == "phai-fw"));
    assert!(!conf::refresh_wanted(&ports, Some("phai-smb"), |_| true), "no port `on phai-smb`: no change");
}

/// Our own batch read back as the kernel would dump it (the same messages, NEWTABLE and on).
fn as_dumped(rs: &Ruleset) -> Vec<(u16, Vec<u8>)> {
    let (batch, _) = nft::apply(rs, 1);
    let mut out = Vec::new();
    assert_eq!(net_dumped(&batch, &mut out), (true, true));
    // the batch's first and last messages and the deletion are not in a dump
    out.into_iter().filter(|(k, b)| [nft::NFT_MSG_NEWTABLE, nft::NFT_MSG_NEWCHAIN, nft::NFT_MSG_NEWRULE].contains(k) && !b.is_empty()).collect()
}

fn net_dumped(b: &[u8], out: &mut Vec<(u16, Vec<u8>)>) -> (bool, bool) {
    seen::dumped(b, out).unwrap()
}

#[test]
fn status_tells_the_kernels_rules_from_the_files() {
    use seen::{open, standing, table, Standing};
    let rs = Ruleset::new(&conf::default_ports());
    let msgs = as_dumped(&rs);
    let t = table("phai", &msgs);
    assert_eq!(t.chains.iter().map(|c| (c.name.as_str(), c.rules.len())).collect::<Vec<_>>(), [("input", rs.input.len()), ("forward", 1), ("output", 0)]);
    assert_eq!(standing(&t, &rs), Standing::AsConf(rs.len()));

    // nothing there; another's table only; asleep; a chain that lets in by default or is gone
    assert!(matches!(standing(&table("phai", &[]), &rs), Standing::NotThere(_)));
    assert!(matches!(standing(&table("filter", &msgs), &rs), Standing::NotThere(_)));
    let bad = |f: &dyn Fn(&mut seen::Table)| {
        let mut t = t.clone();
        f(&mut t);
        open(&t).is_some()
    };
    assert!(bad(&|t| t.dormant = true));
    assert!(bad(&|t| t.chains[0].policy = Some(nft::NF_ACCEPT)));
    assert!(bad(&|t| t.chains[0].hook = None));
    assert!(bad(&|t| t.chains.remove(1).rules.clear()));

    // a rule put in, taken out, or a port closed in the file since
    for f in [&(|t: &mut seen::Table| t.chains[0].rules.insert(0, String::new())) as &dyn Fn(&mut seen::Table), &|t| drop(t.chains[0].rules.pop())] {
        let mut t = t.clone();
        f(&mut t);
        assert!(matches!(standing(&t, &rs), Standing::Differs(_)));
    }
    assert!(matches!(standing(&t, &Ruleset::new(&[])), Standing::Differs(_)));
    // closed after a file that could not be read: there, and not the file's
    let shut = table("phai", &as_dumped(&Ruleset::new(&[])));
    assert_eq!(open(&shut), None);
    assert!(matches!(standing(&shut, &rs), Standing::Differs(_)));
    // a Thai comment longer than the kernel is given is still the same rule
    let long = Ruleset::new(&conf::parse(&format!("tcp 9 {}\n", "ก".repeat(100))).unwrap());
    assert_eq!(standing(&table("phai", &as_dumped(&long)), &long), Standing::AsConf(long.len()));
}

#[test]
fn a_dump_that_ends_fails_or_is_cut() {
    let msg = |kind: u16, flags: u16, body: &[u8]| {
        let mut b = ((16 + body.len()) as u32).to_ne_bytes().to_vec();
        b.extend_from_slice(&kind.to_ne_bytes());
        b.extend_from_slice(&flags.to_ne_bytes());
        b.extend_from_slice(&[0; 8]);
        b.extend_from_slice(body);
        b
    };
    let mut out = Vec::new();
    assert_eq!(net_dumped(&msg(3, 0, &[0; 4]), &mut out), (false, true));
    assert_eq!(net_dumped(&msg(3, 0x10, &[0; 4]), &mut out), (false, false), "changed while it was read");
    assert_eq!(seen::dumped(&msg(2, 0, &(-1i32).to_ne_bytes()), &mut out).unwrap_err().raw_os_error(), Some(1), "not root");
    let mut cut = msg(0x0a00, 0, &[0; 40]);
    cut.truncate(30);
    assert!(seen::dumped(&cut, &mut out).is_err());
    // attributes that lie about their length: read as far as they go, no panic
    for n in 0..64u8 {
        let _ = seen::table("phai", &[(0, vec![n; n as usize]), (3, vec![n, 0, 4, 0x80, 9, 0]), (6, vec![8, 0, 7, 0, 0, 200, 1, 1])]);
    }
}

/// A chain that drops only by its policy lets packets in for a moment whenever `apply` puts a new
/// table in the old one's place (Linux 6.18.68, 2026-12-22: 1,296 of 3,499,167 packets to a closed
/// port in 1,000 applies). Its last rule must drop, without a condition.
#[test]
fn every_dropping_chain_ends_in_a_drop() {
    let links = conf::links("forward wg0\nmasquerade wg0\n").unwrap();
    for rs in [Ruleset::new(&[]), Ruleset::new(&conf::default_ports()), Ruleset::with_links(&conf::default_ports(), &links)] {
        for chain in [&rs.input, &rs.forward] {
            let last = chain.last().unwrap();
            assert!(last.matches.is_empty() && last.verdict == Verdict::Drop);
            assert_eq!(chain.iter().filter(|r| r.matches.is_empty()).count(), 1, "nothing after it, nothing like it before");
        }
    }
}
