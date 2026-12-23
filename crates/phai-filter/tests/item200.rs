//! Queue item 200, the review of item 199: a RST is exact only at what the receiver acknowledged, a
//! window once offered stays offered (RFC 9293 3.8.6), the quota counts an IPv6 /64, quiet connections
//! give way under pressure, and tests that each catch one changed line (the mutants named in the review).

mod common;
use common::*;
use phai_filter::conntrack::{Key, TcpState};
use phai_filter::rules::{ct, tcp as f, Ports, TCP};
use phai_filter::*;

const ME: Ip = Ip::V4([192, 168, 1, 10]);
const YOU: Ip = Ip::V4([192, 168, 1, 77]);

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

fn strict_with(cfg: conntrack::Config) -> Filter {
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
    let mut fl = Filter::new(Config { conntrack: cfg, ..Default::default() });
    fl.load_set(Caps::ADMIN, set).unwrap();
    fl
}

fn strict() -> Filter {
    strict_with(conntrack::Config::default())
}

fn key(you: Ip, port: u16) -> Key {
    Key { family: if matches!(you, Ip::V4(_)) { 4 } else { 6 }, proto: TCP, a: a16(you), b: a16(ME), ap: port, bp: 80 }
}

/// YOU:port → ME:80 with window scale `ws` both ways; ME's last word: ack 1001, window 1000 << ws.
fn connected(fl: &mut Filter, port: u16, ws: u8) {
    let o = [3, 3, ws];
    let steps = [
        (Dir::In, tcp_opt(YOU, ME, port, 80, 1000, 0, f::SYN, 65535, &o, &[])),
        (Dir::Out, tcp_opt(ME, YOU, 80, port, 5000, 1001, f::SYN | f::ACK, 65535, &o, &[])),
        (Dir::In, tcp_opt(YOU, ME, port, 80, 1001, 5001, f::ACK, 1000, &[], &[])),
        (Dir::Out, tcp_opt(ME, YOU, 80, port, 5001, 1001, f::ACK, 1000, &[], &[])),
    ];
    for (dir, b) in steps {
        assert_eq!(fl.check(0, dir, b"eth0", &b), Action::Accept);
    }
}

fn data_in(fl: &mut Filter, now: u64, port: u16, seq: u32, flags: u8, data: &[u8]) -> Action {
    fl.check(now, Dir::In, b"eth0", &tcp_opt(YOU, ME, port, 80, seq, 5001, flags, 1000, &[], data))
}

#[test]
fn a_rst_is_exact_only_at_what_the_receiver_acknowledged() {
    // window scale 14: 1000 << 14 = 16 MB of window, so forged data lands in it in a few hundred tries
    let mut fl = strict();
    connected(&mut fl, 40000, 14);
    let at = 1001 + 10_000_000u32;
    assert_eq!(data_in(&mut fl, 1, 40000, at, f::ACK, b"forged"), Action::Accept, "in the window: passes");
    // a RST at the end the forged data moved: in the window, not exact, nothing changes
    assert_eq!(data_in(&mut fl, 2, 40000, at + 6, f::RST, &[]), Action::Accept);
    assert_eq!(fl.table().tcp_state(&key(YOU, 40000)), Some(TcpState::Established));
    assert_eq!(data_in(&mut fl, 11_000, 40000, 1001, f::ACK | f::PSH, b"real"), Action::Accept);
    // the exact one: ME's acknowledgement, 1001 then 1005
    assert_eq!(fl.check(11_001, Dir::Out, b"eth0", &tcp_opt(ME, YOU, 80, 40000, 5001, 1005, f::ACK, 1000, &[], &[])), Action::Accept);
    assert_eq!(data_in(&mut fl, 11_002, 40000, 1005, f::RST, &[]), Action::Accept);
    assert_eq!(fl.table().tcp_state(&key(YOU, 40000)), Some(TcpState::Closed));
}

#[test]
fn the_window_ends_exactly_where_it_was_offered() {
    // ME offered 1000 << 7 from 1001: the last byte it takes is 129,000
    let hi = 1001 + (1000 << 7);
    let mut fl = strict();
    connected(&mut fl, 1, 7);
    assert_eq!(data_in(&mut fl, 1, 1, hi - 1, f::ACK, b"x"), Action::Accept, "the last byte");
    let mut fl = strict();
    connected(&mut fl, 2, 7);
    assert_eq!(data_in(&mut fl, 1, 2, hi, f::ACK, b"x"), Action::Drop, "one past it");
}

#[test]
fn data_past_the_window_moves_the_end_only_to_the_window() {
    let hi = 1001 + (1000 << 7);
    let mut fl = strict();
    connected(&mut fl, 3, 7);
    // starts inside, runs 9 bytes past: YOU's end stops at the window's end
    assert_eq!(data_in(&mut fl, 1, 3, hi - 1, f::ACK, b"0123456789"), Action::Accept);
    let ack = |fl: &mut Filter, n: u32| fl.check(2, Dir::Out, b"eth0", &tcp_opt(ME, YOU, 80, 3, 5001, n, f::ACK, 1000, &[], &[]));
    assert_eq!(ack(&mut fl, hi + 9), Action::Drop, "acknowledges what was never let in");
    assert_eq!(ack(&mut fl, hi), Action::Accept);
}

#[test]
fn an_old_duplicate_changes_nothing() {
    let mut fl = strict();
    connected(&mut fl, 4, 7);
    assert_eq!(data_in(&mut fl, 1, 4, 1001, f::ACK, b"abc"), Action::Accept);
    assert_eq!(fl.check(1, Dir::Out, b"eth0", &tcp_opt(ME, YOU, 80, 4, 5001, 1004, f::ACK, 1000, &[], &[])), Action::Accept);
    // wholly before the window (1001..1004 with its FIN): passes, but its FIN is not taken
    assert_eq!(data_in(&mut fl, 2, 4, 1001, f::ACK | f::FIN, b"ab"), Action::Accept);
    assert_eq!(fl.table().tcp_state(&key(YOU, 4)), Some(TcpState::Established));
}

#[test]
fn a_retransmit_inside_a_shrunk_window_passes() {
    let mut fl = strict();
    connected(&mut fl, 5, 7);
    // ME shrinks its window to 10 << 7 (RFC 9293 3.8.6: allowed, but what was offered stays acceptable)
    assert_eq!(fl.check(1, Dir::Out, b"eth0", &tcp_opt(ME, YOU, 80, 5, 5001, 1001, f::ACK, 10, &[], &[])), Action::Accept);
    assert_eq!(data_in(&mut fl, 2, 5, 1001 + 100_000, f::ACK, b"sent before"), Action::Accept);
    assert_eq!(data_in(&mut fl, 3, 5, 1001 + (1000 << 7), f::ACK, b"past"), Action::Drop);
}

#[test]
fn the_quota_counts_an_ipv6_64() {
    let mut fl = strict_with(conntrack::Config::with_max(1_000));
    let me6 = Ip::V6([0x20, 0x01, 0x0d, 0xb8, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10]);
    let share = conntrack::Config::with_max(1_000).per_source;
    let syn = |net: u8, host: u16| {
        let you = Ip::V6([0x20, 0x01, 0x0d, 0xb8, 0, 2, 0, net, 0xaa, 0xbb, 0, 0, 0, 0, (host >> 8) as u8, host as u8]);
        tcp(you, me6, 1000 + host, 80, 1, 0, f::SYN, &[])
    };
    let taken = (0..1_000u16).filter(|h| fl.check(0, Dir::In, b"eth0", &syn(1, *h)) == Action::Accept).count();
    assert_eq!(taken, share, "a thousand addresses of one /64 are one source");
    assert_eq!(fl.check(0, Dir::In, b"eth0", &syn(2, 0)), Action::Accept, "the next /64 is another");
    fl.table().check().unwrap();
}

#[test]
fn quiet_connections_give_way_only_under_pressure_quietest_first() {
    // 64 entries, 56 for those from outside, quiet for two minutes before they may give way
    let cfg = conntrack::Config::with_max(64);
    let idle = cfg.idle_evict;
    let mut fl = strict_with(cfg);
    let you = |i: u16| Ip::V4([10, 0, (i >> 8) as u8, i as u8]);
    let handshake = |fl: &mut Filter, now: u64, i: u16| {
        let steps = [
            (Dir::In, tcp(you(i), ME, 9, 80, 1, 0, f::SYN, &[])),
            (Dir::Out, tcp(ME, you(i), 80, 9, 9, 2, f::SYN | f::ACK, &[])),
            (Dir::In, tcp(you(i), ME, 9, 80, 2, 10, f::ACK, &[])),
        ];
        steps.into_iter().map(|(d, b)| fl.check(now, d, b"eth0", &b)).collect::<Vec<_>>()
    };
    for i in 0..56 {
        assert_eq!(handshake(&mut fl, 0, i), [Action::Accept; 3]);
    }
    // full, and nobody quiet long enough: the 57th waits
    assert_eq!(handshake(&mut fl, idle - 1, 56)[0], Action::Drop);
    // the first speaks again; then the second is the quietest
    assert_eq!(fl.check(idle - 1, Dir::In, b"eth0", &tcp(you(0), ME, 9, 80, 2, 10, f::ACK, b"hi")), Action::Accept);
    assert_eq!(handshake(&mut fl, idle, 56), [Action::Accept; 3]);
    let k = |i: u16| Key { family: 4, proto: TCP, a: a16(you(i)), b: a16(ME), ap: 9, bp: 80 };
    assert_eq!(fl.table().tcp_state(&k(0)), Some(TcpState::Established));
    assert_eq!(fl.table().tcp_state(&k(1)), None);
    assert_eq!(fl.table().tcp_state(&k(56)), Some(TcpState::Established));
    fl.table().check().unwrap();
}

#[test]
fn interface_with_state_and_tcp_flags_are_indexed_at_ten_thousand() {
    use phai_filter::rules::{ifname, Family, Packet, Plan};
    let n = 10_000u32;
    let set_of = |make: &dyn Fn(u32) -> Rule| {
        let mut s = RuleSet::closed();
        s.rules = (0..n).map(make).collect();
        s
    };
    let iface_state = set_of(&|i| {
        let mut r = Rule::new(Dir::In, Action::Drop);
        r.iface = ifname(format!("e{}", i % 2_500).as_bytes());
        r.ct = Some(1 << (i / 2_500));
        r
    });
    let flags = set_of(&|i| {
        let mut r = Rule::new(Dir::In, Action::Drop);
        r.proto = Some(TCP);
        r.tcp_flags = Some((0xff, (i % 256) as u8));
        r.icmp_code = None;
        r
    });
    let flags_masks = set_of(&|i| {
        let mut r = Rule::new(Dir::In, Action::Drop);
        r.tcp_flags = Some(([0x3f, 0x17, 0x12, 0x02][i as usize % 4], (i / 4 % 64) as u8));
        r
    });
    let mut r = Rng(23);
    let packets: Vec<(Packet, u8)> = (0..2_000)
        .map(|_| {
            let mut p = Packet::blank(Dir::In, Family::V4);
            p.iface = ifname(format!("e{}", r.below(3_000)).as_bytes()).unwrap();
            p.proto = if r.chance(4) { rules::UDP } else { TCP };
            p.has_ports = true;
            p.sport = 1;
            p.dport = 2;
            p.tcp_flags = r.below(256) as u8;
            (p, r.pick(&[ct::NEW, ct::ESTABLISHED, ct::RELATED, ct::INVALID]))
        })
        .collect();
    let mut report = Vec::new();
    for (name, set, most) in [("interface with state", &iface_state, 1), ("TCP flags alone", &flags, 1), ("TCP flags under 4 masks", &flags_masks, 1)] {
        let plan = Plan::compile(set);
        let mut worst = 0;
        for (p, st) in &packets {
            let (got, looked) = plan.first_match_counting(set, p, *st);
            assert_eq!(got, set.walk(p, *st), "{name}");
            worst = worst.max(looked);
        }
        assert!(worst <= most, "{name}: {worst} rules looked at");
        let t = std::time::Instant::now();
        for _ in 0..10 {
            for (p, st) in &packets {
                std::hint::black_box(plan.first_match(set, p, *st));
            }
        }
        // the plan's time taken before the walk starts (item 200 took it after, and so counted a tenth of the walk)
        let ns = t.elapsed().as_nanos() as f64 / (10 * packets.len()) as f64;
        let walk = std::time::Instant::now();
        for (p, st) in &packets {
            std::hint::black_box(set.walk(p, *st));
        }
        let wns = walk.elapsed().as_nanos() as f64 / packets.len() as f64;
        report.push(format!("{name}: {ns:.0} ns a packet (walking {wns:.0} ns), at most {worst} rules looked at"));
    }
    println!("{}", report.join("\n"));
}

#[test]
fn many_shapes_still_find_the_first_rule() {
    // more shapes than a bucket looks up: the rarer ones are filed elsewhere, the answer stays the walk's
    use phai_filter::rules::{ifname, Family, Packet, Plan};
    let mut set = RuleSet::closed();
    let mut r = Rng(5);
    for i in 0..2_000u32 {
        let mut x = Rule::new(Dir::In, Action::Drop);
        if r.chance(2) {
            x.proto = Some(TCP);
        }
        if r.chance(2) {
            x.iface = ifname(format!("e{}", i % 7).as_bytes());
        }
        if r.chance(2) {
            x.hop = Some(r.below(4) as u8 + 62);
        }
        if r.chance(2) {
            x.ct = Some(r.below(15) as u8 + 1);
        }
        if r.chance(2) {
            x.tcp_flags = Some((r.below(256) as u8, r.below(256) as u8 & 0x12));
        }
        set.rules.push(x);
    }
    let plan = Plan::compile(&set);
    for _ in 0..20_000 {
        let mut p = Packet::blank(Dir::In, Family::V4);
        p.iface = ifname(format!("e{}", r.below(8)).as_bytes()).unwrap();
        p.proto = if r.chance(3) { rules::UDP } else { TCP };
        p.hop = r.below(4) as u8 + 62;
        p.tcp_flags = r.below(256) as u8 & 0x12;
        let st = r.pick(&[ct::NEW, ct::ESTABLISHED, ct::RELATED, ct::INVALID]);
        assert_eq!(plan.first_match(&set, &p, st), set.walk(&p, st));
    }
}
