//! Datagrams sent on through this machine (nat.rs): closed until a rule says otherwise, this machine's address in what leaves and the
//! inside's put back in what answers, errors about them, time to live, lengths, bounds, and odd bytes.

mod common;
use common::*;
use phai_filter::nat::{Onward, Way};
use phai_filter::rules::{ifname, tcp as f, Family, Prefix};
use phai_filter::*;

const IN: Ip = Ip::V4([10, 99, 0, 2]);
const OUR4: [u8; 4] = [192, 168, 1, 10];
const OUR: Ip = Ip::V4(OUR4);
const FAR: Ip = Ip::V4([8, 8, 4, 4]);
const OTHER: Ip = Ip::V4([8, 8, 4, 5]);

fn way(from: &'static [u8], to: &'static [u8]) -> Way<'static> {
    Way { from, to, ours: OUR4, mtu_from: if from == b"tun0" { 1420 } else { 1500 }, mtu_to: if to == b"tun0" { 1420 } else { 1500 } }
}

fn out() -> Way<'static> {
    way(b"tun0", b"eth0")
}

fn home() -> Way<'static> {
    way(b"eth0", b"tun0")
}

fn rule(action: Action) -> Rule {
    Rule { iface: Some(ifname(b"tun0").unwrap()), ..Rule::new(Dir::Forward, action) }
}

fn filter(action: Action) -> Filter {
    let mut fl = Filter::new(Config::default());
    fl.load(Caps::ADMIN, &door::encode(&RuleSet { rules: vec![rule(action)], ..RuleSet::closed() })).unwrap();
    fl
}

fn port(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[20 + at], b[21 + at]])
}

/// Sent on, by a random that says `r`.
fn go(fl: &mut Filter, now: u64, w: Way, mut b: Vec<u8>, r: u64) -> Result<Vec<u8>, Onward> {
    match fl.forward(now, &w, &mut b, &mut || r) {
        Onward::Go => {
            assert!(checksums_hold(&b), "checksums: {b:02x?}");
            Ok(b)
        }
        o => Err(o),
    }
}

/// An answer that came for this machine, put back and sent on.
fn back(fl: &mut Filter, now: u64, mut b: Vec<u8>) -> Result<Vec<u8>, Onward> {
    let was = b.clone();
    if !fl.unmask(&mut b) {
        assert_eq!(b, was, "nothing changed");
        return Err(Onward::Stop);
    }
    assert!(checksums_hold(&b));
    go(fl, now, home(), b, 0)
}

#[test]
fn closed_until_a_rule_says_so() {
    let syn = || tcp(IN, FAR, 40000, 443, 1, 0, f::SYN, &[]);
    let mut fl = Filter::new(Config::default());
    assert!(!fl.forwards());
    assert_eq!(go(&mut fl, 0, out(), syn(), 0), Err(Onward::Stop));
    let mut fl = filter(Action::Accept);
    // From an interface no rule names.
    assert_eq!(go(&mut fl, 0, way(b"eth0", b"tun0"), tcp(FAR, IN, 1, 2, 1, 0, f::SYN, &[]), 0), Err(Onward::Stop));
    let b = go(&mut fl, 0, out(), syn(), 0).unwrap();
    assert_eq!((&b[12..16], b[8]), (&[10, 99, 0, 2][..], 63), "its own address, one hop less");
    // Its answer comes back by itself; a stranger's does not.
    assert!(go(&mut fl, 1, home(), tcp(FAR, IN, 443, 40000, 9, 2, f::SYN | f::ACK, &[]), 0).is_ok());
    assert_eq!(go(&mut fl, 1, home(), tcp(OTHER, IN, 443, 40000, 9, 2, f::SYN | f::ACK, &[]), 0), Err(Onward::Stop));
    // The rules gone, so is every way through.
    fl.load(Caps::ADMIN, &door::encode(&RuleSet::closed())).unwrap();
    assert_eq!(go(&mut fl, 2, home(), tcp(FAR, IN, 443, 40000, 10, 2, f::ACK, &[]), 0), Err(Onward::Stop));
}

#[test]
fn what_a_forward_rule_may_say() {
    let bad = |r: Rule| door::decode(&door::encode(&RuleSet { rules: vec![r], ..RuleSet::closed() })).is_err();
    assert!(!bad(rule(Action::Accept)) && !bad(rule(Action::Masquerade)));
    assert!(bad(rule(Action::Drop)) && bad(rule(Action::Reject)));
    assert!(bad(Rule::new(Dir::Forward, Action::Accept)), "no interface named");
    assert!(bad(Rule { proto: Some(6), ..rule(Action::Accept) }));
    assert!(bad(Rule { family: Some(Family::V4), src: Some(Prefix { addr: [0; 16], len: 0 }), ..rule(Action::Accept) }));
    assert!(bad(Rule { dir: Dir::In, ..rule(Action::Masquerade) }) && bad(Rule { dir: Dir::Out, ..rule(Action::Masquerade) }));
}

#[test]
fn tcp_and_udp_and_ping_go_out_as_ours_and_come_home() {
    let mut fl = filter(Action::Masquerade);
    let b = go(&mut fl, 0, out(), tcp(IN, FAR, 40000, 443, 1, 0, f::SYN, &[]), 7).unwrap();
    let p = port(&b, 0);
    assert_eq!((&b[12..16], port(&b, 2)), (&OUR4[..], 443));
    assert!((10_240..=32_767).contains(&p) || p >= 61_000, "{p}");
    assert!(fl.is_masked(&b));
    let h = back(&mut fl, 1, tcp(FAR, OUR, 443, p, 100, 2, f::SYN | f::ACK, &[])).unwrap();
    assert_eq!((&h[16..20], port(&h, 2), port(&h, 0)), (&[10, 99, 0, 2][..], 40000, 443));
    // The same place for all of it.
    assert_eq!(port(&go(&mut fl, 2, out(), tcp(IN, FAR, 40000, 443, 2, 101, f::ACK, b"hello"), 99).unwrap(), 0), p);
    // Not from another machine, nor another port of that one.
    assert_eq!(back(&mut fl, 3, tcp(OTHER, OUR, 443, p, 100, 2, f::ACK, &[])), Err(Onward::Stop));
    assert_eq!(back(&mut fl, 3, tcp(FAR, OUR, 444, p, 100, 2, f::ACK, &[])), Err(Onward::Stop));

    let u = go(&mut fl, 4, out(), udp(IN, FAR, 5000, 53, b"odd"), 7).unwrap();
    let h = back(&mut fl, 5, udp(FAR, OUR, 53, port(&u, 0), b"answer")).unwrap();
    assert_eq!((port(&h, 2), &h[28..]), (5000, &b"answer"[..]));
    // One without a checksum stays without.
    let mut none = udp(IN, FAR, 5001, 53, b"x");
    none[26..28].copy_from_slice(&[0, 0]);
    assert_eq!(fl.forward(5, &out(), &mut none, &mut || 1), Onward::Go);
    assert_eq!(none[26..28], [0, 0]);

    let e = go(&mut fl, 6, out(), icmp(IN, FAR, 64, 8, 0, [0, 9, 0, 1], b"ping"), 7).unwrap();
    let id = [e[24], e[25]];
    let h = back(&mut fl, 7, icmp(FAR, OUR, 64, 0, 0, [id[0], id[1], 0, 1], b"ping")).unwrap();
    assert_eq!(h[24..28], [0, 9, 0, 1]);
}

#[test]
fn two_inside_with_one_port_leave_by_two() {
    let mut fl = filter(Action::Masquerade);
    let a = go(&mut fl, 0, out(), udp(IN, FAR, 5000, 53, b"a"), 3).unwrap();
    let b = go(&mut fl, 0, out(), udp(Ip::V4([10, 99, 0, 3]), FAR, 5000, 53, b"b"), 3).unwrap();
    assert_ne!(port(&a, 0), port(&b, 0));
    assert_eq!(back(&mut fl, 1, udp(FAR, OUR, 53, port(&b, 0), b"b")).unwrap()[16..20], [10, 99, 0, 3]);
    assert_eq!(back(&mut fl, 1, udp(FAR, OUR, 53, port(&a, 0), b"a")).unwrap()[16..20], [10, 99, 0, 2]);
}

#[test]
fn a_port_this_machine_uses_itself_to_there_is_left_alone() {
    let mut fl = filter(Action::Masquerade);
    // Port 10240 (what a random of 0 begins with) is this machine's own to the same other side.
    assert_eq!(fl.check(0, Dir::Out, b"eth0", &udp(OUR, FAR, 10_240, 53, b"me")), Action::Accept);
    let b = go(&mut fl, 0, out(), udp(IN, FAR, 5000, 53, b"a"), 0).unwrap();
    assert_eq!(port(&b, 0), 10_241);
    assert!(!fl.unmask(&mut udp(FAR, OUR, 53, 10_240, b"mine")));
}

#[test]
fn errors_about_what_went_through_find_their_way() {
    let mut fl = filter(Action::Masquerade);
    let sent = go(&mut fl, 0, out(), tcp(IN, FAR, 40000, 443, 1, 0, f::SYN, &[]), 7).unwrap();
    // A router on the way: too big (RFC 1191), quoting what it saw: eight bytes of TCP, or all of it.
    for quote in [28, 40] {
        let h = back(&mut fl, 1, icmp(Ip::V4([1, 1, 1, 1]), OUR, 64, 3, 4, [0, 0, 5, 0], &sent[..quote])).unwrap();
        assert_eq!(h[16..20], [10, 99, 0, 2]);
        let q = &h[28..];
        assert_eq!((&q[12..16], u16::from_be_bytes([q[20], q[21]])), (&[10, 99, 0, 2][..], 40000), "the quoted one is the inside's own");
        assert_eq!(reject::checksum(&[&q[..20]]), 0, "and its header holds");
    }
    // About a port nobody has.
    let mut strange = sent.clone();
    strange[20..22].copy_from_slice(&9u16.to_be_bytes());
    assert_eq!(back(&mut fl, 1, icmp(Ip::V4([1, 1, 1, 1]), OUR, 64, 3, 4, [0, 0, 5, 0], &strange)), Err(Onward::Stop));
    // The inside's own error about an answer: nothing of the inside is shown.
    let u = go(&mut fl, 2, out(), udp(IN, FAR, 5000, 53, b"q"), 8).unwrap();
    let h = back(&mut fl, 3, udp(FAR, OUR, 53, port(&u, 0), b"a")).unwrap();
    let e = go(&mut fl, 4, out(), icmp(IN, FAR, 64, 3, 3, [0; 4], &h[..28]), 0).unwrap();
    assert_eq!(e[12..16], OUR4);
    assert_eq!((&e[28 + 16..28 + 20], &e[28 + 22..28 + 24]), (&OUR4[..], &u[20..22]));
    assert!(!e.windows(4).any(|w| w == [10, 99, 0, 2]));
}

#[test]
fn lengths_hops_and_the_largest_segment() {
    let mut fl = filter(Action::Masquerade);
    let mut old = udp(IN, FAR, 1, 2, b"x");
    old[8] = 1;
    old[10..12].copy_from_slice(&[0, 0]);
    let c = reject::checksum(&[&old[..20]]);
    old[10..12].copy_from_slice(&c.to_be_bytes());
    assert_eq!(go(&mut fl, 0, out(), old.clone(), 0), Err(Onward::Expired));
    let e = fl.onward_error(0, [10, 99, 0, 1], &old[..28], 11, 0, 0).unwrap();
    assert!(checksums_hold(&e) && e[12..20] == [10, 99, 0, 1, 10, 99, 0, 2] && e[20] == 11 && e[28..56] == old[..28]);
    assert_eq!(fl.onward_error(0, [10, 99, 0, 1], &e[..28], 11, 0, 0), None, "none about an error");
    let big = udp(IN, FAR, 1, 2, &[7; 1473]);
    assert_eq!(go(&mut fl, 0, out(), big, 0), Err(Onward::TooBig));
    assert!(go(&mut fl, 0, out(), udp(IN, FAR, 1, 2, &[7; 1472]), 0).is_ok());
    // The option on an even place and on an odd one; what is smaller stays.
    for (opts, at, want) in [(&[2, 4, 5, 180][..], 42, 1380), (&[1, 2, 4, 5, 180], 43, 1380), (&[2, 4, 2, 0], 42, 512)] {
        let b = go(&mut fl, 0, out(), tcp_opt(IN, FAR, 41000 + at as u16, 443, 1, 0, f::SYN, 65535, opts, &[]), 0).unwrap();
        assert_eq!(u16::from_be_bytes([b[at], b[at + 1]]), want, "{opts:?}");
    }
}

#[test]
fn a_flood_from_inside_stays_within_the_table_and_is_let_go() {
    let cfg = Config { conntrack: conntrack::Config::with_max(256), ..Default::default() };
    let mut fl = Filter::new(cfg);
    fl.load(Caps::ADMIN, &door::encode(&RuleSet { rules: vec![rule(Action::Masquerade)], ..RuleSet::closed() })).unwrap();
    let mut r = Rng(5);
    for i in 0..20_000u64 {
        let from = Ip::V4([10, 99, (i % 7) as u8, r.below(250) as u8]);
        let _ = go(&mut fl, i / 100, out(), udp(from, FAR, r.below(60_000) as u16 + 1, 53, b"f"), r.next());
        assert!(fl.masks().len() <= 256);
    }
    // All of them over: none is kept.
    for i in 1..50 {
        fl.poll(i * 600_000, 256);
    }
    assert_eq!((fl.counters().connections, fl.masks().len()), (0, 0));
}

#[test]
fn odd_bytes_never_break_it() {
    let mut r = Rng(0x9e37_79b9);
    let mut fl = filter(Action::Masquerade);
    let mut p = 0;
    for i in 0..rounds(60_000) as u64 {
        let a = match r.below(4) {
            0 => tcp_opt(IN, FAR, r.below(9) as u16 + 1, 443, r.next() as u32, 0, r.next() as u8, 9, &[2, 4, 5, 180, 8, 10, 0, 0], b"abc"),
            1 => udp(IN, FAR, r.below(9) as u16 + 1, 53, b"abc"),
            2 => icmp(FAR, OUR, 64, 3, 4, [0, 0, 5, 0], &udp(OUR, FAR, p, 53, b"abcd")),
            _ => icmp(IN, FAR, 64, 8, 0, [0, r.below(9) as u8, 0, 1], b"abc"),
        };
        let mut b = a;
        for _ in 0..r.below(4) {
            let at = r.below(b.len() as u64) as usize;
            b[at] = r.next() as u8;
        }
        if r.chance(4) {
            b.truncate(r.below(b.len() as u64 + 1) as usize);
        }
        let len = b.len();
        fl.unmask(&mut b);
        let w = if r.chance(2) { out() } else { home() };
        let x = r.next();
        if fl.forward(i, &w, &mut b, &mut || x) == Onward::Go && b[9] == 17 && w.from == b"tun0" {
            p = port(&b, 0);
        }
        fl.is_masked(&b);
        let _ = fl.onward_error(i, OUR4, &b[..b.len().min(28)], 11, 0, 0);
        assert_eq!(b.len(), len);
    }
}
