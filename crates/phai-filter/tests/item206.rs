//! Queue item 206, the review of item 200: a few real sources keeping the inbound share full with busy
//! connections give way to newcomers, fairly; and state + TCP flags + wide port ranges is indexed.

mod common;
use common::*;
use phai_filter::conntrack::{Key, TcpState};
use phai_filter::rules::{ct, tcp as f, Ports, TCP};
use phai_filter::*;

const ME: Ip = Ip::V4([192, 168, 1, 10]);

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

fn strict(max: usize) -> Filter {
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
    let mut fl = Filter::new(Config { conntrack: conntrack::Config::with_max(max), ..Default::default() });
    fl.load_set(Caps::ADMIN, set).unwrap();
    fl
}

fn handshake(fl: &mut Filter, now: u64, you: Ip, port: u16) -> bool {
    let steps = [
        (Dir::In, tcp(you, ME, port, 80, 1, 0, f::SYN, &[])),
        (Dir::Out, tcp(ME, you, 80, port, 9, 2, f::SYN | f::ACK, &[])),
        (Dir::In, tcp(you, ME, port, 80, 2, 10, f::ACK, &[])),
    ];
    steps.into_iter().all(|(d, b)| fl.check(now, d, b"eth0", &b) == Action::Accept)
}

fn state(fl: &Filter, you: Ip, port: u16) -> Option<TcpState> {
    fl.table().tcp_state(&Key { family: 4, proto: TCP, a: a16(you), b: a16(ME), ap: port, bp: 80 })
}

#[test]
fn fourteen_busy_sources_cannot_keep_everyone_else_out() {
    // the reviewer's numbers: max 4,096, so 3,584 from outside and 256 per source: 14 sources fill it
    let mut fl = strict(4_096);
    let honest_long = Ip::V4([172, 16, 0, 1]);
    assert!(handshake(&mut fl, 0, honest_long, 22_000), "one long session from before the attack");
    // 14 addresses in 14 different /24s (one /24 alone would hold at most its /24 quota, item 207)
    let bad = |s: u16| Ip::V4([203, 0, 100 + s as u8, 1]);
    let mut held = 0;
    for s in 0..14u16 {
        for port in 0..256u16 {
            held += handshake(&mut fl, 0, bad(s), 1_000 + port) as usize;
        }
    }
    assert_eq!(held, 3_583, "the share is full (the long session holds one place)");
    // an hour: every attacker connection sends one byte a minute, never quiet for two; 50 honest newcomers a
    // minute, each a different address (3,000 in all, less than the share: past that every source holds one,
    // and then only the quietest for two minutes gives way, docs/kernel-filter.md 6)
    let mut honest_in = 0;
    for minute in 1..=60u64 {
        let now = minute * 60_000;
        for s in 0..14u16 {
            for port in 0..256u16 {
                fl.check(now, Dir::In, b"eth0", &tcp(bad(s), ME, 1_000 + port, 80, 2, 10, f::ACK, b"x"));
            }
        }
        for i in 0..50u16 {
            let n = minute as u16 * 50 + i;
            let you = Ip::V4([198, 51, (n >> 8) as u8, n as u8]);
            // they come 40 s into the minute: the attackers' bytes came at its start
            honest_in += handshake(&mut fl, now + 40_000, you, 30_000 + n) as usize;
        }
    }
    assert_eq!(honest_in, 3_000, "every honest newcomer got in");
    assert_eq!(state(&fl, honest_long, 22_000), Some(TcpState::Established), "the quiet single session stays");
    assert!(fl.table().fair_evicted() > 0);
    // the attackers, now refilling, cannot push the honest ones out: they hold more than any of them
    let before = fl.table().len();
    for port in 0..50u16 {
        handshake(&mut fl, 3_700_000, bad(0), 5_000 + port);
    }
    assert_eq!(state(&fl, honest_long, 22_000), Some(TcpState::Established));
    assert!(fl.table().len() <= before);
    fl.table().check().unwrap();
}

#[test]
fn state_flags_and_wide_ranges_are_indexed_at_ten_thousand() {
    use phai_filter::rules::{ifname, Family, Packet, Plan};
    let mut set = RuleSet::closed();
    set.rules = (0..10_000u32)
        .map(|i| {
            let mut r = Rule::new(Dir::In, Action::Drop);
            r.proto = Some(TCP);
            r.ct = Some(ct::NEW);
            r.tcp_flags = Some((f::SYN | f::ACK, f::SYN));
            let lo = (i * 3 % 30_000) as u16;
            r.dport = Some(Ports { lo, hi: lo + 30_000 + (i % 5_000) as u16 });
            r
        })
        .collect();
    let mut r = Rng(31);
    let packets: Vec<(Packet, u8)> = (0..2_000)
        .map(|_| {
            let mut p = Packet::blank(Dir::In, Family::V4);
            p.iface = ifname(b"eth0").unwrap();
            p.proto = TCP;
            p.has_ports = true;
            p.sport = 50_000;
            p.dport = r.below(65_536) as u16;
            p.tcp_flags = r.pick(&[f::ACK, f::SYN | f::ACK, f::ACK | f::PSH, f::SYN]);
            (p, r.pick(&[ct::NEW, ct::ESTABLISHED, ct::INVALID]))
        })
        .collect();
    let plan = Plan::compile(&set);
    let mut worst = 0;
    for (p, st) in &packets {
        let (got, looked) = plan.first_match_counting(&set, p, *st);
        assert_eq!(got, set.walk(p, *st));
        worst = worst.max(looked);
    }
    assert!(worst <= 1, "{worst} rules looked at");
    let t = std::time::Instant::now();
    for _ in 0..10 {
        for (p, st) in &packets {
            std::hint::black_box(plan.first_match(&set, p, *st));
        }
    }
    let ns = t.elapsed().as_nanos() as f64 / 20_000.0;
    let w = std::time::Instant::now();
    for (p, st) in &packets {
        std::hint::black_box(set.walk(p, *st));
    }
    println!(
        "state + flags + wide ranges: {ns:.0} ns a packet (walking {:.0} ns), at most {worst} looked at",
        w.elapsed().as_nanos() as f64 / 2_000.0
    );
}
