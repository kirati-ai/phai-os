//! Queue item 207, the review of item 206: quotas at every level (IPv4 address and /24; IPv6 /64, /48 and
//! /32), and only the idle give way: a connection with recent traffic is never pushed out; when nothing may
//! go, the newcomer is refused.

mod common;
use common::*;
use phai_filter::conntrack::{Key, TcpState};
use phai_filter::rules::{ct, tcp as f, Ports, TCP, UDP};
use phai_filter::*;

const ME: Ip = Ip::V4([192, 168, 1, 10]);
const ME6: Ip = Ip::V6([0x20, 0x01, 0x0d, 0xb8, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10]);

fn a16(ip: Ip) -> [u8; 16] {
    match ip {
        Ip::V4(a) => {
            let mut o = [0u8; 16];
            o[..4].copy_from_slice(&a);
            o
        }
        Ip::V6(a) => a,
    }
}

fn filter(max: usize) -> Filter {
    let mut fl = Filter::new(Config { conntrack: conntrack::Config::with_max(max), ..Default::default() });
    fl.load_set(Caps::ADMIN, rules_with(true)).unwrap();
    fl
}

/// Port 80 and pings open; port 5060 too when `voice`.
fn rules_with(voice_open: bool) -> RuleSet {
    let mut set = RuleSet::closed();
    for dir in [Dir::In, Dir::Out] {
        let mut inv = Rule::new(dir, Action::Drop);
        inv.ct = Some(ct::INVALID);
        set.rules.push(inv);
    }
    let mut web = Rule::new(Dir::In, Action::Accept);
    web.proto = Some(TCP);
    web.dport = Some(Ports::one(80));
    set.rules.push(web);
    let mut voice = Rule::new(Dir::In, Action::Accept);
    voice.proto = Some(UDP);
    voice.dport = Some(Ports::one(5060));
    if voice_open {
        set.rules.push(voice);
    }
    let mut ping = Rule::new(Dir::In, Action::Accept);
    ping.proto = Some(rules::ICMP);
    set.rules.push(ping);
    set
}

fn handshake(fl: &mut Filter, now: u64, you: Ip, me: Ip, port: u16) -> bool {
    let steps = [
        (Dir::In, tcp(you, me, port, 80, 1, 0, f::SYN, &[])),
        (Dir::Out, tcp(me, you, 80, port, 9, 2, f::SYN | f::ACK, &[])),
        (Dir::In, tcp(you, me, port, 80, 2, 10, f::ACK, &[])),
    ];
    steps.into_iter().all(|(d, b)| fl.check(now, d, b"eth0", &b) == Action::Accept)
}

fn alive(fl: &Filter, you: Ip, me: Ip, port: u16) -> bool {
    let family = if matches!(you, Ip::V4(_)) { 4 } else { 6 };
    fl.table().tcp_state(&Key { family, proto: TCP, a: a16(you), b: a16(me), ap: port, bp: 80 }) == Some(TcpState::Established)
}

#[test]
fn quotas_hold_at_every_level() {
    let cfg = conntrack::Config::with_max(4_096);
    assert_eq!((cfg.per_source, cfg.per_net, cfg.per_wide), (256, 512, 1_024));
    let mut fl = filter(4_096);
    // IPv6: 1,000 /64s of one /48 are held to the /48's 512; a second /48 of the same /32 gets its 512; a
    // third /48 of that /32 gets nothing, the /32's 1,024 is used up; another /32 is not held back
    let v6 = |wide: u8, site: u8, net: u16| Ip::V6([0x20, 0x01, 0x0d, wide, 0, site, (net >> 8) as u8, net as u8, 0, 0, 0, 0, 0, 0, 0, 1]);
    let open = |fl: &mut Filter, wide: u8, site: u8| (0..1_000u16).filter(|n| handshake(fl, 0, v6(wide, site, *n), ME6, 1_000 + n)).count();
    assert_eq!(open(&mut fl, 0xb9, 1), 512);
    assert_eq!(open(&mut fl, 0xb9, 2), 512);
    assert_eq!(open(&mut fl, 0xb9, 3), 0);
    assert_eq!(open(&mut fl, 0xba, 1), 512);
    // IPv4: 300 addresses of one /24 are held to the /24's 512 (several offices behind NAT addresses: more
    // than one address's 256); the next /24 is not held back
    let v4 = |net: u8, host: u16| Ip::V4([10, 9, net, host as u8]);
    let opened: usize = (0..250u16).map(|h| (0..3u16).filter(|k| handshake(&mut fl, 0, v4(1, h), ME, 2_000 + k)).count()).sum();
    assert_eq!(opened, 512);
    assert!(handshake(&mut fl, 0, v4(2, 1), ME, 2_000));
    fl.table().check().unwrap();
}

#[test]
fn active_sessions_are_never_pushed_out() {
    // the reviewer's case: a NAT address with 256 sessions, traffic every 5 s; 13 more like it fill the share
    let mut fl = filter(4_096);
    let nat = |s: u16| Ip::V4([100, 64, s as u8, 1]);
    for s in 0..14u16 {
        for port in 0..256u16 {
            assert!(handshake(&mut fl, 0, nat(s), ME, 1_000 + port));
        }
    }
    let mut refused = 0;
    for tick in 1..=24u64 {
        let now = tick * 5_000;
        for s in 0..14u16 {
            for port in 0..256u16 {
                assert_eq!(fl.check(now, Dir::In, b"eth0", &tcp(nat(s), ME, 1_000 + port, 80, 2, 10, f::ACK, b"x")), Action::Accept);
            }
        }
        for i in 0..10u16 {
            refused += !handshake(&mut fl, now + 2_500, Ip::V4([198, 51, tick as u8, i as u8]), ME, 9_000) as usize;
        }
    }
    assert_eq!(refused, 240, "with nothing idle, every newcomer is refused");
    for s in 0..14u16 {
        assert!((0..256u16).all(|port| alive(&fl, nat(s), ME, 1_000 + port)), "source {s} lost a session");
    }
    // and the machine's own connections still go out (the reserve)
    assert_eq!(fl.check(120_001, Dir::Out, b"eth0", &tcp(ME, Ip::V4([93, 184, 216, 34]), 50_000, 443, 1, 0, f::SYN, &[])), Action::Accept);
    assert_eq!(fl.table().fair_evicted(), 0);
    fl.table().check().unwrap();
}

#[test]
fn a_ping_flood_does_not_push_out_a_voice_call() {
    let mut fl = filter(1_000);
    let caller = Ip::V4([172, 16, 5, 5]);
    let mut r = Rng(3);
    for ms in 0..20_000u64 {
        if ms % 20 == 0 {
            assert_eq!(fl.check(ms, Dir::In, b"eth0", &udp(caller, ME, 40_000, 5060, b"rtp")), Action::Accept, "at {ms} ms");
            assert_eq!(fl.check(ms, Dir::Out, b"eth0", &udp(ME, caller, 5060, 40_000, b"rtp")), Action::Accept);
            if ms == 40 {
                // the call is set up: 5060 closes, so from now on only the call's own entry lets it in
                fl.load_set(Caps::ADMIN, rules_with(false)).unwrap();
            }
        }
        // 2,000 answered pings a second from spoofed sources
        for k in 0..2u64 {
            let src = Ip::V4([10, r.next() as u8, r.next() as u8, r.next() as u8]);
            let id = ((ms * 2 + k) as u16).to_be_bytes();
            fl.check(ms, Dir::In, b"eth0", &icmp(src, ME, 64, 8, 0, [id[0], id[1], 0, 1], b"p"));
            fl.check(ms, Dir::Out, b"eth0", &icmp(ME, src, 64, 0, 0, [id[0], id[1], 0, 1], b"p"));
        }
    }
    fl.table().check().unwrap();
}

#[test]
fn a_quiet_single_session_first_in_line_does_not_stop_the_next() {
    // 64 entries, 56 from outside; everyone quiet past `idle_evict` at the end
    let cfg = conntrack::Config::with_max(64);
    let idle = cfg.idle_evict;
    let mut fl = filter(64);
    let host = |n: u8| Ip::V4([10, 0, n, 1]);
    // the quietest: one session alone; then a source with 3; the newcomer's own source with 2
    assert!(handshake(&mut fl, 0, host(0), ME, 1));
    for p in 0..3 {
        assert!(handshake(&mut fl, 1, host(1), ME, 10 + p));
    }
    for p in 0..2 {
        assert!(handshake(&mut fl, 2, host(2), ME, 20 + p));
    }
    // 25 sources with 2 each, later: no source above 3, so the fair share takes nobody
    for s in 0..25u8 {
        for p in 0..2 {
            assert!(handshake(&mut fl, 1_000, host(100 + s), ME, 30 + p));
        }
    }
    assert_eq!(fl.table().inbound(), 56);
    // a third from the newcomer's source: the single session (quietest) may not go, the next quietest, of
    // the source with 3, may
    assert!(handshake(&mut fl, 1_000 + idle, host(2), ME, 22));
    assert!(alive(&fl, host(0), ME, 1));
    assert!(!alive(&fl, host(1), ME, 10));
    fl.table().check().unwrap();
}

#[test]
fn a_datagram_exchange_with_recent_traffic_never_gives_way() {
    // item 208: 56 calls fill the share from outside, each past its first answer (so a datagram exchange)
    let mut fl = filter(64);
    let caller = |i: u8| Ip::V4([172, 16, i, 5]);
    for i in 0..56u8 {
        assert_eq!(fl.check(0, Dir::In, b"eth0", &udp(caller(i), ME, 40_000, 5060, b"a")), Action::Accept);
        assert_eq!(fl.check(0, Dir::Out, b"eth0", &udp(ME, caller(i), 5060, 40_000, b"b")), Action::Accept);
        assert_eq!(fl.check(0, Dir::In, b"eth0", &udp(caller(i), ME, 40_000, 5060, b"c")), Action::Accept);
    }
    fl.load_set(Caps::ADMIN, rules_with(false)).unwrap();
    // quiet 1 s, less than `datagram_idle`: a newcomer (a ping) is refused, no call gives way
    assert_eq!(fl.check(1_000, Dir::In, b"eth0", &icmp(Ip::V4([10, 1, 1, 1]), ME, 64, 8, 0, [0, 1, 0, 1], b"p")), Action::Drop);
    for i in 0..56u8 {
        assert_eq!(fl.check(1_001, Dir::In, b"eth0", &udp(caller(i), ME, 40_000, 5060, b"d")), Action::Accept, "call {i}");
    }
    // quiet past it (the first call the quietest): now the ping gets that place
    for i in 1..56u8 {
        fl.check(6_000, Dir::In, b"eth0", &udp(caller(i), ME, 40_000, 5060, b"e"));
    }
    assert_eq!(fl.check(6_002, Dir::In, b"eth0", &icmp(Ip::V4([10, 1, 1, 1]), ME, 64, 8, 0, [0, 1, 0, 1], b"p")), Action::Accept);
    assert_eq!(fl.check(6_003, Dir::In, b"eth0", &udp(caller(0), ME, 40_000, 5060, b"f")), Action::Drop);
    fl.table().check().unwrap();
}
