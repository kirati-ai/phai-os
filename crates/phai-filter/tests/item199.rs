//! Queue item 199, the review of 09d1e620: each test here fails on that commit. Segments checked against
//! the window before they move anything (a blind RST in two packets), the window scale applied, a
//! per-source quota and answered pings that give way, and every kind of rule indexed.

mod common;
use common::*;
use phai_filter::conntrack::{Key, TcpState};
use phai_filter::rules::{ct, tcp as f, Ports, TCP};
use phai_filter::*;

const ME: Ip = Ip::V4([192, 168, 1, 10]);
const YOU: Ip = Ip::V4([192, 168, 1, 77]);

fn strict() -> Filter {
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
    let mut fl = Filter::new(Config::default());
    fl.load_set(Caps::ADMIN, set).unwrap();
    fl
}

fn key() -> Key {
    let a = |ip: Ip| match ip {
        Ip::V4(x) => {
            let mut o = [0u8; 16];
            o[..4].copy_from_slice(&x);
            o
        }
        Ip::V6(x) => x,
    };
    Key { family: 4, proto: TCP, a: a(YOU), b: a(ME), ap: 40000, bp: 80 }
}

/// YOU:40000 → ME:80 with window scale 7 both ways; ME advertises 1000 << 7 = 128,000 bytes. YOU's next is 1001.
fn connected_scaled(fl: &mut Filter) {
    let ws = [3, 3, 7];
    let steps = [
        (Dir::In, tcp_opt(YOU, ME, 40000, 80, 1000, 0, f::SYN, 65535, &ws, &[])),
        (Dir::Out, tcp_opt(ME, YOU, 80, 40000, 5000, 1001, f::SYN | f::ACK, 65535, &ws, &[])),
        (Dir::In, tcp_opt(YOU, ME, 40000, 80, 1001, 5001, f::ACK, 1000, &[], &[])),
        (Dir::Out, tcp_opt(ME, YOU, 80, 40000, 5001, 1001, f::ACK, 1000, &[], &[])),
    ];
    for (dir, b) in steps {
        assert_eq!(fl.check(0, dir, b"eth0", &b), Action::Accept);
    }
}

#[test]
fn a_blind_rst_in_two_packets_moves_nothing() {
    let mut fl = strict();
    connected_scaled(&mut fl);
    // forged data far outside the window: invalid, and the end of YOU's data does not move
    let far = 0x7000_0000u32;
    assert_eq!(fl.check(1, Dir::In, b"eth0", &tcp_opt(YOU, ME, 40000, 80, far, 5001, f::ACK, 1000, &[], b"junk")), Action::Drop);
    // so a RST at that forged end is neither exact nor in the window
    assert_eq!(fl.check(2, Dir::In, b"eth0", &tcp_opt(YOU, ME, 40000, 80, far + 4, 0, f::RST, 0, &[], &[])), Action::Drop);
    assert_eq!(fl.table().tcp_state(&key()), Some(TcpState::Established));
    assert_eq!(fl.check(11_000, Dir::In, b"eth0", &tcp_opt(YOU, ME, 40000, 80, 1001, 5001, f::ACK, 1000, &[], b"real")), Action::Accept);
    // an ACK of data ME never sent: invalid
    assert_eq!(fl.check(11_001, Dir::In, b"eth0", &tcp_opt(YOU, ME, 40000, 80, 1005, 9_999_999, f::ACK, 1000, &[], b"x")), Action::Drop);
    // a duplicate (wholly before the window) passes and changes nothing
    assert_eq!(fl.check(11_002, Dir::In, b"eth0", &tcp_opt(YOU, ME, 40000, 80, 1001, 5001, f::ACK, 1000, &[], b"real")), Action::Accept);
}

#[test]
fn the_window_scale_widens_the_window() {
    let mut fl = strict();
    connected_scaled(&mut fl);
    // 100,000 bytes ahead: inside 1000 << 7, outside a window of 1000
    assert_eq!(fl.check(1, Dir::In, b"eth0", &tcp_opt(YOU, ME, 40000, 80, 1001 + 100_000, 5001, f::ACK, 1000, &[], b"far")), Action::Accept);
    // 200,000 bytes ahead: outside even the scaled window
    assert_eq!(fl.check(2, Dir::In, b"eth0", &tcp_opt(YOU, ME, 40000, 80, 1001 + 200_000, 5001, f::ACK, 1000, &[], b"too")), Action::Drop);
}

fn open_to_ssh_and_ping(max: usize) -> Filter {
    let mut set = RuleSet::closed();
    let mut ssh = Rule::new(Dir::In, Action::Accept);
    ssh.proto = Some(TCP);
    ssh.dport = Some(Ports::one(22));
    set.rules.push(ssh);
    let mut ping = Rule::new(Dir::In, Action::Accept);
    ping.proto = Some(rules::ICMP);
    ping.icmp_type = Some(8);
    set.rules.push(ping);
    let mut fl = Filter::new(Config { conntrack: conntrack::Config::with_max(max), ..Default::default() });
    fl.load_set(Caps::ADMIN, set).unwrap();
    fl
}

#[test]
fn answered_pings_give_way_to_a_real_connection() {
    let mut fl = open_to_ssh_and_ping(1_000);
    let mut r = Rng(11);
    // ~2,000 answered pings a second from spoofed sources, 10 seconds of them
    for i in 0..20_000u64 {
        let src = Ip::V4([10, r.next() as u8, r.next() as u8, r.next() as u8]);
        let id = [(i >> 8) as u8, i as u8];
        assert_eq!(fl.check(i / 2, Dir::In, b"eth0", &icmp(src, ME, 64, 8, 0, [id[0], id[1], 0, 1], b"p")), Action::Accept);
        assert_eq!(fl.check(i / 2, Dir::Out, b"eth0", &icmp(ME, src, 64, 0, 0, [id[0], id[1], 0, 1], b"p")), Action::Accept);
    }
    // an honest SSH connection gets in, and once its handshake is done it does not give way
    assert_eq!(fl.check(10_000, Dir::In, b"eth0", &tcp(YOU, ME, 40000, 22, 1, 0, f::SYN, &[])), Action::Accept);
    assert_eq!(fl.check(10_000, Dir::Out, b"eth0", &tcp(ME, YOU, 22, 40000, 9, 2, f::SYN | f::ACK, &[])), Action::Accept);
    assert_eq!(fl.check(10_000, Dir::In, b"eth0", &tcp(YOU, ME, 40000, 22, 2, 10, f::ACK, &[])), Action::Accept);
    for i in 0..5_000u64 {
        let src = Ip::V4([10, r.next() as u8, r.next() as u8, r.next() as u8]);
        fl.check(10_000, Dir::In, b"eth0", &icmp(src, ME, 64, 8, 0, [(i >> 8) as u8, i as u8, 0, 2], b"p"));
        fl.check(10_000, Dir::Out, b"eth0", &icmp(ME, src, 64, 0, 0, [(i >> 8) as u8, i as u8, 0, 2], b"p"));
    }
    assert_eq!(fl.check(10_001, Dir::In, b"eth0", &tcp(YOU, ME, 40000, 22, 2, 10, f::ACK, b"ssh")), Action::Accept);
    assert_eq!(fl.counters().table_full, 0);
    fl.table().check().unwrap();
}

#[test]
fn one_address_takes_only_its_share() {
    let mut fl = open_to_ssh_and_ping(1_000);
    let share = conntrack::Config::with_max(1_000).per_source;
    let mut taken = 0;
    for port in 0..1_000u16 {
        if fl.check(0, Dir::In, b"eth0", &tcp(YOU, ME, 10_000 + port, 22, 1, 0, f::SYN, &[])) == Action::Accept {
            taken += 1;
        }
    }
    assert_eq!(taken, share);
    assert_eq!(fl.counters().source_limited, (1_000 - share) as u64);
    // another address is not held back by it
    assert_eq!(fl.check(0, Dir::In, b"eth0", &tcp(Ip::V4([192, 168, 1, 78]), ME, 1, 22, 1, 0, f::SYN, &[])), Action::Accept);
    fl.table().check().unwrap();
}

fn tcp_packet(src: [u8; 4], sport: u16, dport: u16, iface: &[u8], hop: u8) -> Packet {
    let mut p = Packet::blank(Dir::In, Family::V4);
    p.iface = rules::ifname(iface).unwrap();
    p.proto = TCP;
    p.has_ports = true;
    p.sport = sport;
    p.dport = dport;
    p.hop = hop;
    p.src[..4].copy_from_slice(&src);
    p.dst[..4].copy_from_slice(&[192, 168, 1, 10]);
    p.tcp_flags = f::SYN;
    p
}

fn set_of(n: u32, make: impl Fn(u32) -> Rule) -> RuleSet {
    let mut s = RuleSet::closed();
    s.rules = (0..n).map(make).collect();
    s
}

#[test]
fn every_kind_of_rule_is_indexed_at_ten_thousand() {
    let n = 10_000u32;
    let drop_tcp = || {
        let mut r = Rule::new(Dir::In, Action::Drop);
        r.proto = Some(TCP);
        r
    };
    let same_8_ranges = set_of(n, |i| {
        let mut r = drop_tcp();
        r.family = Some(Family::V4);
        r.src = Some(rules::Prefix::v4([10, 0, 0, 0], 8));
        let lo = ((i * 6) % 64_000) as u16;
        r.dport = Some(Ports { lo, hi: lo + 20 });
        r
    });
    let sports = set_of(n, |i| {
        let mut r = drop_tcp();
        r.sport = Some(Ports::one(i as u16 + 1));
        r
    });
    let ifaces = set_of(n, |i| {
        let mut r = Rule::new(Dir::In, Action::Drop);
        r.iface = rules::ifname(format!("e{i}").as_bytes());
        r
    });
    let hops_states = set_of(n, |i| {
        let mut r = Rule::new(Dir::In, Action::Drop);
        r.hop = Some((i % 200) as u8 + 1);
        r.ct = Some(ct::INVALID);
        r
    });
    let protos = set_of(n, |i| {
        let mut r = Rule::new(Dir::In, Action::Drop);
        r.proto = Some(if i % 2 == 0 { 47 } else { 50 });
        r
    });
    let mut r = Rng(17);
    let packets: Vec<(Packet, u8)> = (0..2_000)
        .map(|_| {
            let src = if r.chance(2) { [10, r.next() as u8, r.next() as u8, 1] } else { [93, 184, 216, 34] };
            let sport = if r.chance(2) { r.below(12_000) as u16 } else { 50_000 };
            let iface = if r.chance(2) { format!("e{}", r.below(12_000)) } else { "eth0".into() };
            let hop = r.pick(&[1, 64, 128, 255, 7]);
            let state = r.pick(&[ct::NEW, ct::ESTABLISHED, ct::INVALID]);
            (tcp_packet(src, sport, r.below(65_536) as u16, iface.as_bytes(), hop), state)
        })
        .collect();
    let mut report = Vec::new();
    for (name, set, most) in [
        ("the same /8 with wide port ranges", &same_8_ranges, 8),
        ("source ports", &sports, 2),
        ("interfaces", &ifaces, 2),
        ("hop limits and states", &hops_states, 60),
        ("protocols alone", &protos, 1),
    ] {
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
        let ns = t.elapsed().as_nanos() as f64 / (10 * packets.len()) as f64;
        report.push(format!("{name}: {ns:.0} ns a packet, at most {worst} rules looked at"));
    }
    println!("{}", report.join("\n"));
}
