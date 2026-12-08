use super::*;

fn st(secs: f64) -> Stamp {
    // A stamp `secs` after 2026-12-04 00:00:00 UTC.
    let base = 1_796_342_400u64; // Unix time of 2026-12-04
    let d = Duration::from_secs_f64(base as f64 + secs);
    Stamp::from_unix(d)
}

fn reply(sent: Stamp, t2: Stamp, t3: Stamp) -> Packet {
    Packet {
        leap: 0,
        version: 4,
        mode: MODE_SERVER,
        stratum: 2,
        poll: 6,
        precision: -23,
        root_delay: secs_to_short(0.010),
        root_disp: secs_to_short(0.005),
        refid: [192, 0, 2, 1],
        reference: t2,
        origin: sent,
        receive: t2,
        transmit: t3,
    }
}

#[test]
fn unix_epoch_is_ntp_2208988800() {
    // RFC 5905 6, Figure 4: 1970-01-01 is 2,208,988,800 s after era 0's start.
    assert_eq!(Stamp::from_unix(Duration::ZERO).0 >> 32, UNIX_OFFSET);
    // A half second is the fraction 0x80000000.
    assert_eq!(Stamp::from_unix(Duration::from_millis(500)).0 & 0xffff_ffff, 0x8000_0000);
}

#[test]
fn era_1_begins_in_2036() {
    // Figure 4: era 1 starts 2036-02-07 06:28:16 UTC = Unix 2085978496; there the seconds wrap to 0.
    let s = Stamp::from_unix(Duration::from_secs(2_085_978_496));
    assert_eq!(s.0 >> 32, 0);
    // A difference across the wrap is still right.
    let before = Stamp::from_unix(Duration::from_secs(2_085_978_495));
    assert!((s.minus(before) - 1.0).abs() < 1e-9);
    assert!((before.minus(s) + 1.0).abs() < 1e-9);
}

#[test]
fn packet_round_trips_and_has_the_right_header_byte() {
    let p = reply(Stamp(0x1122334455667788), st(1.0), st(1.5));
    let b = p.to_bytes();
    // LI 0, VN 4, mode 4: 00 100 100.
    assert_eq!(b[0], 0x24);
    assert_eq!(Packet::parse(&b).unwrap(), p);
    // A client request: LI 3 (unsynchronized), VN 4, mode 3: 11 100 011.
    assert_eq!(Packet::request(Stamp(1), 6).to_bytes()[0], 0xe3);
    assert_eq!(Packet::parse(&b[..47]), Err(Error::Short));
    let mut v0 = b;
    v0[0] = 0x04;
    assert_eq!(Packet::parse(&v0), Err(Error::Version(0)));
}

#[test]
fn offset_and_delay_by_rfc_5905_section_8() {
    // We are 0.25 s behind the server; the network takes 20 ms each way, the server 1 ms.
    // T1 = 100.000 (ours), T2 = 100.270 (server: 100.020 + 0.25), T3 = 100.271, T4 = 100.041 (ours).
    let sent = Stamp(0xdead_beef_0bad_f00d);
    let (t1, t2, t3, t4) = (st(100.0), st(100.270), st(100.271), st(100.041));
    let s = sample(&reply(sent, t2, t3), sent, t1, t4, -20).unwrap();
    assert!((s.offset - 0.25).abs() < 1e-6, "{}", s.offset);
    assert!((s.delay - 0.040).abs() < 1e-6, "{}", s.delay);
    assert!((s.root_delay - 0.010).abs() < 1e-4);
    assert_eq!(s.stratum, 2);
}

#[test]
fn a_reply_must_carry_our_transmit_back() {
    let sent = Stamp(42);
    let r = reply(Stamp(43), st(1.0), st(1.0));
    assert_eq!(sample(&r, sent, st(1.0), st(1.0), -20), Err(Reject::Bogus));
}

#[test]
fn kiss_of_death_and_unsynchronized_servers_are_refused() {
    let sent = Stamp(7);
    let mut r = reply(sent, st(1.0), st(1.0));
    r.stratum = 0;
    r.refid = *b"RATE";
    assert_eq!(sample(&r, sent, st(1.0), st(1.0), -20), Err(Reject::Kiss("RATE".into())));
    let mut r = reply(sent, st(1.0), st(1.0));
    r.leap = 3;
    assert_eq!(sample(&r, sent, st(1.0), st(1.0), -20), Err(Reject::Unsynchronized));
    let mut r = reply(sent, st(1.0), st(1.0));
    r.root_disp = secs_to_short(17.0);
    assert_eq!(sample(&r, sent, st(1.0), st(1.0), -20), Err(Reject::TooFar));
    let mut r = reply(sent, st(1.0), st(1.0));
    r.mode = MODE_CLIENT;
    assert_eq!(sample(&r, sent, st(1.0), st(1.0), -20), Err(Reject::Mode(3)));
}

fn s(offset: f64, delay: f64) -> Sample {
    Sample { offset, delay, disp: 0.001, root_delay: 0.01, root_disp: 0.005, stratum: 2, leap: 0, refid: [0; 4], at: st(0.0) }
}

#[test]
fn the_filter_keeps_the_least_delayed_of_eight() {
    let mut f = Filter::default();
    for (i, d) in [0.050, 0.030, 0.090, 0.012, 0.070, 0.040, 0.060, 0.080, 0.100].iter().enumerate() {
        f.add(s(i as f64 * 0.001, *d));
    }
    assert_eq!(f.len(), 8);
    let b = f.best(st(0.0)).unwrap();
    assert_eq!(b.delay, 0.012);
    assert!((b.offset - 0.003).abs() < 1e-12);
    assert!(f.jitter() > 0.0);
    // Its dispersion grows by 15 PPM of the time since (10).
    let later = f.best(st(1000.0)).unwrap();
    assert!((later.disp - b.disp - 0.015).abs() < 1e-6);
}

fn cand(name: &str, offset: f64) -> Candidate {
    Candidate { name: name.into(), sample: s(offset, 0.02), jitter: 0.001 }
}

#[test]
fn marzullo_outvotes_a_falseticker() {
    // Three servers agree within a few ms; a fourth is 3 s off.
    let c = vec![cand("a", 0.010), cand("b", 0.012), cand("liar", 3.0), cand("c", 0.008)];
    let ch = select(&c).unwrap();
    assert_eq!(ch.kept, vec![0, 1, 3]);
    assert!((ch.offset - 0.010).abs() < 0.002, "{}", ch.offset);
    assert_ne!(ch.peer, 2);
}

#[test]
fn no_majority_no_choice() {
    // Two servers that disagree by seconds: neither can be trusted over the other.
    assert_eq!(select(&[cand("a", 0.0), cand("b", 5.0)]), None);
    // One server alone is believed.
    let ch = select(&[cand("a", 0.3)]).unwrap();
    assert_eq!(ch.kept, vec![0]);
    assert!((ch.offset - 0.3).abs() < 1e-12);
    assert_eq!(select(&[]), None);
}

#[test]
fn the_server_answers_mode_3_only_and_echoes_the_origin() {
    let sys = System::local(st(0.0));
    let req = Packet::request(Stamp(0x1234), 6);
    let a = answer(&req, &sys, st(10.0), st(10.001)).unwrap();
    assert_eq!(a.mode, MODE_SERVER);
    assert_eq!(a.origin, Stamp(0x1234));
    assert_eq!(a.receive, st(10.0));
    assert_eq!(a.transmit, st(10.001));
    assert_eq!(a.stratum, 10);
    assert_eq!(&a.refid, b"LOCL");
    // A client measuring us gets an offset of about zero from our own answer.
    let x = sample(&a, Stamp(0x1234), st(9.999), st(10.002), -20).unwrap();
    assert!(x.offset.abs() < 1e-3);
    // Control (6) and private (7) modes get nothing: they are NTP's amplifiers.
    let mut ctl = req.clone();
    ctl.mode = 6;
    assert_eq!(answer(&ctl, &sys, st(1.0), st(1.0)), None);
    ctl.mode = 7;
    assert_eq!(answer(&ctl, &sys, st(1.0), st(1.0)), None);
}

#[test]
fn a_synchronized_server_passes_its_stratum_on() {
    let peer = cand("a", 0.001);
    let sys = System::from_peer(&peer, [192, 0, 2, 9], st(0.0));
    assert_eq!(sys.stratum, 3);
    assert_eq!(sys.refid, [192, 0, 2, 9]);
    assert!(sys.root_delay > 0.02);
}

#[test]
fn conf_reads_its_words_and_refuses_typos() {
    let c = conf::parse("# x\npool pool.ntp.org\nserver 10.0.0.1 # router\nfind on\nserve off\nlocal-stratum 12\n").unwrap();
    assert_eq!(c.servers, vec![("pool.ntp.org".into(), 4), ("10.0.0.1".into(), 1)]);
    assert!(c.find && !c.serve);
    assert_eq!(c.local_stratum, Some(12));
    assert!(conf::parse("sever x").unwrap_err().contains("line 1"));
    assert!(conf::parse("local-stratum 16").is_err());
    assert_eq!(conf::parse("local-stratum off").unwrap().local_stratum, None);
}

#[test]
fn an_ipv6_peer_s_reference_id() {
    // RFC 5905 7.3: an IPv4 peer as itself, an IPv6 one as MD5's first four octets (Python's hashlib as the reference)
    assert_eq!(refid_for("10.9.0.1".parse().unwrap()), [10, 9, 0, 1]);
    assert_eq!(refid_for("fe80::5054:ff:fe0a:901".parse().unwrap()), [0xcb, 0x81, 0xfe, 0x52]);
    assert_eq!(refid_for("2001:db8::1".parse().unwrap()), [0x39, 0xab, 0x9b, 0x37]);
}

#[test]
fn ipv4_first_then_ipv6() {
    let a = |s: &str| s.parse::<SocketAddr>().unwrap();
    let got = pick_addresses([a("[2001:db8::1]:123"), a("192.0.2.1:123"), a("[2001:db8::2]:123"), a("192.0.2.1:123"), a("192.0.2.2:123")].into_iter(), 3);
    assert_eq!(got, vec![a("192.0.2.1:123"), a("192.0.2.2:123"), a("[2001:db8::1]:123")]);
    assert_eq!(pick_addresses([a("[2001:db8::1]:123")].into_iter(), 4), vec![a("[2001:db8::1]:123")], "IPv6 only: still asked");
    assert!(pick_addresses(std::iter::repeat(a("192.0.2.9:123")), 4).len() == 1, "an endless list costs 64 at most");
}

#[test]
fn rate_limiting_is_bounded() {
    let t0 = std::time::Instant::now();
    let mut l = Limiter::default();
    let ip: IpAddr = "fd00::5".parse().unwrap();
    assert!(l.allow(ip, t0));
    assert!(!l.allow(ip, t0 + Duration::from_millis(500)), "again within 900 ms: not answered");
    assert!(l.allow(ip, t0 + Duration::from_millis(950)));
    // a flood of new IPv6 addresses inside one second: never more than LIMIT_CLIENTS remembered
    for i in 0..100_000u128 {
        let from = IpAddr::V6(std::net::Ipv6Addr::from(0xfd00_0000_0000_0000_0000_0000_0001_0000u128 + i));
        assert!(l.allow(from, t0 + Duration::from_millis(990)));
        assert!(l.len() <= LIMIT_CLIENTS);
    }
}

#[test]
fn a_link_local_server_is_shown_with_its_interface() {
    use std::net::SocketAddrV6;
    let ll = |scope| SocketAddr::V6(SocketAddrV6::new("fe80::5054:ff:fe0a:901".parse().unwrap(), 123, 0, scope));
    assert_eq!(address_text(ll(3), "eth1"), "fe80::5054:ff:fe0a:901%eth1");
    assert_eq!(address_text(ll(3), ""), "fe80::5054:ff:fe0a:901%3", "no name: its number");
    assert_eq!(address_text(ll(3), "two words"), "fe80::5054:ff:fe0a:901%3", "a name that would break the status line is not written");
    assert_eq!(address_text(ll(3), "a-name-too-long-for-linux"), "fe80::5054:ff:fe0a:901%3");
    assert_eq!(address_text(ll(3), "../x"), "fe80::5054:ff:fe0a:901%3");
    assert_eq!(address_text(ll(0), ""), "fe80::5054:ff:fe0a:901", "nothing known: the address alone");
    let wide: SocketAddr = "[fd00:9::1]:123".parse().unwrap();
    assert_eq!(address_text(wide, "eth1"), "fd00:9::1", "a wider address needs no zone");
    let v4: SocketAddr = "10.9.0.1:123".parse().unwrap();
    assert_eq!(address_text(v4, "eth1"), "10.9.0.1");
}
