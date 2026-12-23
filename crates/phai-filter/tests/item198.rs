//! Queue item 198, the review of 2ea4d022: each test here fails on that commit. Blind RSTs (RFC 5961 3.2),
//! room for the machine's own connections, ICMP errors related only when they quote what our side really
//! sent (RFC 5927 4.1), the cost per packet at 10,000 rules, the floor's ND and MLD in the shape their RFCs
//! give, the eight mutants the review left alive, and the writer's capability checked at the write.

mod common;
use common::*;
use phai_filter::conntrack::{Key, TcpState};
use phai_filter::door::{self, DoorError};
use phai_filter::rules::{ct, tcp as f, Ports, Prefix, ICMPV6, TCP, UDP};
use phai_filter::*;
use std::time::Instant;

const ME: Ip = Ip::V4([192, 168, 1, 10]);
const YOU: Ip = Ip::V4([192, 168, 1, 77]);
const FAR: Ip = Ip::V4([8, 8, 4, 4]);
const ROUTER: Ip = Ip::V4([10, 9, 9, 9]);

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

/// As phai-fw's: invalid dropped first (both ways), port 80 open, drop in, accept out.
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

/// YOU:40000 → ME:80, "hello" sent and acknowledged: YOU's next is 1006, ME's next is 5001.
fn connected(fl: &mut Filter) {
    let steps = [
        (Dir::In, tcp(YOU, ME, 40000, 80, 1000, 0, f::SYN, &[])),
        (Dir::Out, tcp(ME, YOU, 80, 40000, 5000, 1001, f::SYN | f::ACK, &[])),
        (Dir::In, tcp(YOU, ME, 40000, 80, 1001, 5001, f::ACK, &[])),
        (Dir::In, tcp(YOU, ME, 40000, 80, 1001, 5001, f::ACK | f::PSH, b"hello")),
        (Dir::Out, tcp(ME, YOU, 80, 40000, 5001, 1006, f::ACK, &[])),
    ];
    for (dir, b) in steps {
        assert_eq!(fl.check(0, dir, b"eth0", &b), Action::Accept);
    }
}

fn key() -> Key {
    Key { family: 4, proto: TCP, a: a16(YOU), b: a16(ME), ap: 40000, bp: 80 }
}

#[test]
fn a_blind_rst_changes_nothing_only_the_exact_one_closes() {
    let mut fl = strict();
    connected(&mut fl);
    // far outside the window: invalid, dropped, the connection untouched
    assert_eq!(fl.check(1, Dir::In, b"eth0", &tcp(YOU, ME, 40000, 80, 0xdead_beef, 0, f::RST, &[])), Action::Drop);
    assert_eq!(fl.table().tcp_state(&key()), Some(TcpState::Established));
    // in the window but not exact: passes (the end answers with a challenge ACK), the state stays
    assert_eq!(fl.check(2, Dir::In, b"eth0", &tcp(YOU, ME, 40000, 80, 1006 + 100, 0, f::RST, &[])), Action::Accept);
    assert_eq!(fl.table().tcp_state(&key()), Some(TcpState::Established));
    // 11 s later the connection still goes (2ea4d022 had closed it and let it expire after 10 s)
    assert_eq!(fl.check(11_000, Dir::In, b"eth0", &tcp(YOU, ME, 40000, 80, 1006, 5001, f::ACK | f::PSH, b"more")), Action::Accept);
    // the exact one (RCV.NXT: what ME acknowledged, item 200) closes it
    assert_eq!(fl.check(11_000, Dir::Out, b"eth0", &tcp(ME, YOU, 80, 40000, 5001, 1010, f::ACK, &[])), Action::Accept);
    assert_eq!(fl.check(11_001, Dir::In, b"eth0", &tcp(YOU, ME, 40000, 80, 1010, 0, f::RST, &[])), Action::Accept);
    assert_eq!(fl.table().tcp_state(&key()), Some(TcpState::Closed));
    // and after it nothing revives it: data is invalid, only a new SYN opens again
    assert_eq!(fl.check(11_002, Dir::In, b"eth0", &tcp(YOU, ME, 40000, 80, 1010, 5001, f::ACK, b"x")), Action::Drop);
    assert_eq!(fl.check(11_003, Dir::Out, b"eth0", &tcp(ME, YOU, 80, 40000, 5001, 1010, f::ACK, b"y")), Action::Drop);
    assert_eq!(fl.check(11_004, Dir::In, b"eth0", &tcp(YOU, ME, 40000, 80, 9000, 0, f::SYN, &[])), Action::Accept);
    assert_eq!(fl.table().tcp_state(&key()), Some(TcpState::SynSent));
}

#[test]
fn a_rst_from_the_far_side_must_acknowledge_our_syn() {
    let mut fl = strict();
    assert_eq!(fl.check(0, Dir::Out, b"eth0", &tcp(ME, FAR, 50000, 443, 100, 0, f::SYN, &[])), Action::Accept);
    // guessed: wrong acknowledgement, or no ACK at all
    assert_eq!(fl.check(1, Dir::In, b"eth0", &tcp(FAR, ME, 443, 50000, 0, 777, f::RST | f::ACK, &[])), Action::Drop);
    assert_eq!(fl.check(1, Dir::In, b"eth0", &tcp(FAR, ME, 443, 50000, 0, 0, f::RST, &[])), Action::Drop);
    let k = Key { family: 4, proto: TCP, a: a16(ME), b: a16(FAR), ap: 50000, bp: 443 };
    assert_eq!(fl.table().tcp_state(&k), Some(TcpState::SynSent));
    assert_eq!(fl.check(1, Dir::In, b"eth0", &tcp(FAR, ME, 443, 50000, 0, 101, f::RST | f::ACK, &[])), Action::Accept);
    assert_eq!(fl.table().tcp_state(&k), Some(TcpState::Closed));
}

#[test]
fn syn_sent_takes_only_an_answer_to_its_syn() {
    let mut fl = strict();
    assert_eq!(fl.check(0, Dir::Out, b"eth0", &tcp(ME, FAR, 50000, 443, 100, 0, f::SYN, &[])), Action::Accept);
    assert_eq!(fl.check(1, Dir::In, b"eth0", &tcp(FAR, ME, 443, 50000, 7, 101, f::ACK, b"data")), Action::Drop, "a bare ACK");
    assert_eq!(fl.check(1, Dir::In, b"eth0", &tcp(FAR, ME, 443, 50000, 7, 555, f::SYN | f::ACK, &[])), Action::Drop, "acknowledges another SYN");
    assert_eq!(fl.check(1, Dir::In, b"eth0", &tcp(FAR, ME, 443, 50000, 7, 0, f::FIN, &[])), Action::Drop);
    assert_eq!(fl.check(1, Dir::In, b"eth0", &tcp(FAR, ME, 443, 50000, 7, 101, f::SYN | f::ACK, &[])), Action::Accept);
}

#[test]
fn a_syn_inside_an_established_connection_is_invalid() {
    let mut fl = strict();
    connected(&mut fl);
    assert_eq!(fl.check(1, Dir::In, b"eth0", &tcp(YOU, ME, 40000, 80, 1006, 0, f::SYN, &[])), Action::Drop);
    assert_eq!(fl.check(1, Dir::In, b"eth0", &tcp(YOU, ME, 40000, 80, 77, 0, f::SYN, &[])), Action::Drop);
    assert_eq!(fl.table().tcp_state(&key()), Some(TcpState::Established));
}

/// An ICMP error from `from` to `to` quoting `quote` (the IP header and 8 bytes are enough).
fn error4(from: Ip, to: Ip, kind: u8, code: u8, quote: &[u8]) -> Vec<u8> {
    icmp(from, to, 60, kind, code, [0, 0, 5, 0xdc], quote)
}

#[test]
fn errors_are_related_only_about_what_our_side_sent() {
    let mut fl = strict();
    let out = tcp(ME, FAR, 50000, 443, 100, 0, f::SYN, &[]);
    assert_eq!(fl.check(0, Dir::Out, b"eth0", &out), Action::Accept);
    // fragmentation needed and time exceeded from a router on the way: related
    assert_eq!(fl.check(1, Dir::In, b"eth0", &error4(ROUTER, ME, 3, 4, &out[..28])), Action::Accept);
    assert_eq!(fl.check(1, Dir::In, b"eth0", &error4(ROUTER, ME, 11, 0, &out[..28])), Action::Accept, "time exceeded");
    // quoting the other direction (a packet to us, which we never sent): invalid
    let back = tcp(FAR, ME, 443, 50000, 100, 0, f::SYN, &[]);
    assert_eq!(fl.check(1, Dir::In, b"eth0", &error4(ROUTER, ME, 3, 3, &back[..28])), Action::Drop);
    // a sequence number our side never sent: invalid
    let guess = tcp(ME, FAR, 50000, 443, 999_999, 0, f::ACK, &[]);
    assert_eq!(fl.check(1, Dir::In, b"eth0", &error4(ROUTER, ME, 3, 4, &guess[..28])), Action::Drop);
    // addressed to someone else than the quoted packet's sender: invalid
    assert_eq!(fl.check(1, Dir::In, b"eth0", &error4(ROUTER, YOU, 3, 4, &out[..28])), Action::Drop);
}

#[test]
fn the_quoted_ipv4_header_is_read_by_its_own_length() {
    let mut fl = strict();
    let out = tcp(ME, FAR, 50000, 443, 100, 0, f::SYN, &[]);
    assert_eq!(fl.check(0, Dir::Out, b"eth0", &out), Action::Accept);
    // the same packet quoted with 4 bytes of IP options (IHL 6): the ports are after them
    let mut with_opts = out[..20].to_vec();
    with_opts[0] = 0x46;
    with_opts.extend_from_slice(&[1, 1, 1, 1]);
    with_opts.extend_from_slice(&out[20..28]);
    assert_eq!(fl.check(1, Dir::In, b"eth0", &error4(ROUTER, ME, 3, 4, &with_opts)), Action::Accept);
    // an IHL that runs past the quote: not read
    let mut long = out[..28].to_vec();
    long[0] = 0x4f;
    assert_eq!(fl.check(1, Dir::In, b"eth0", &error4(ROUTER, ME, 3, 4, &long)), Action::Drop);
}

#[test]
fn the_machines_own_connections_find_room_in_a_flood() {
    let mut fl = Filter::new(Config { conntrack: conntrack::Config::with_max(1_000), ..Default::default() });
    let mut s = RuleSet::closed();
    let mut web = Rule::new(Dir::In, Action::Accept);
    web.proto = Some(TCP);
    web.dport = Some(Ports::one(80));
    s.rules.push(web);
    fl.load_set(Caps::ADMIN, s).unwrap();
    let mut r = Rng(5);
    // 2ea4d022: 33 SYNs a second kept a table of 1,000 full; here 100,000 in 3 seconds
    for i in 0..100_000u64 {
        let src = Ip::V4([10, r.next() as u8, r.next() as u8, r.next() as u8]);
        fl.check(i / 33, Dir::In, b"eth0", &tcp(src, ME, r.next() as u16, 80, r.next() as u32, 0, f::SYN, &[]));
    }
    for port in 0..100u16 {
        assert_eq!(fl.check(3_000, Dir::Out, b"eth0", &tcp(ME, FAR, 50000 + port, 443, 1, 0, f::SYN, &[])), Action::Accept);
    }
    assert_eq!(fl.check(3_000, Dir::In, b"eth0", &tcp(YOU, ME, 1, 80, 1, 0, f::SYN, &[])), Action::Accept);
    assert_eq!(fl.counters().table_full, 0);
    fl.table().check().unwrap();
}

#[test]
fn the_floor_takes_nd_and_mld_only_in_their_rfcs_shape() {
    let mut fl = Filter::new(Config::default());
    let ll = Ip::V6(v6("fe80::77"));
    let global = Ip::V6(v6("2001:db8::77"));
    let all = Ip::V6(v6("ff02::1"));
    let mut go = |b: Vec<u8>| fl.check(0, Dir::In, b"eth0", &b);
    // router advertisement: hop limit 255 and a link-local source (RFC 4861 6.1.2)
    assert_eq!(go(icmp(ll, all, 255, 134, 0, [64, 0, 0, 0], &[0; 8])), Action::Accept);
    assert_eq!(go(icmp(global, all, 255, 134, 0, [64, 0, 0, 0], &[0; 8])), Action::Drop, "RA from a global address");
    assert_eq!(go(icmp(ll, all, 254, 134, 0, [64, 0, 0, 0], &[0; 8])), Action::Drop);
    // NS and NA at 255 from any source; not at 254
    assert_eq!(go(icmp(global, all, 255, 135, 0, [0; 4], &[0; 16])), Action::Accept);
    assert_eq!(go(icmp(global, all, 254, 136, 0, [0; 4], &[0; 16])), Action::Drop);
    // MLD: link-local and hop limit 1 (RFC 3810)
    assert_eq!(go(icmp(ll, all, 1, 143, 0, [0; 4], &[0; 16])), Action::Accept);
    assert_eq!(go(icmp(ll, all, 64, 143, 0, [0; 4], &[0; 16])), Action::Drop, "MLD routed from afar");
    assert_eq!(go(icmp(ll, all, 255, 130, 0, [0; 4], &[0; 16])), Action::Drop);
    // redirect is not in the floor
    assert_eq!(go(icmp(ll, all, 255, 137, 0, [0; 4], &[0; 32])), Action::Drop);
    let _ = ICMPV6;
}

#[test]
fn an_echo_reply_with_no_request_makes_no_entry() {
    let mut fl = strict();
    assert_eq!(fl.check(0, Dir::In, b"eth0", &icmp(YOU, ME, 64, 0, 0, [0, 7, 0, 1], b"pong")), Action::Drop);
    assert_eq!(fl.table().len(), 0);
    let mut open = Filter::new(Config::default());
    let mut s = RuleSet::closed();
    s.policy_in = Action::Accept;
    open.load_set(Caps::ADMIN, s).unwrap();
    assert_eq!(open.check(0, Dir::In, b"eth0", &icmp(YOU, ME, 64, 0, 0, [0, 7, 0, 1], b"pong")), Action::Accept);
    assert_eq!(open.table().len(), 0, "accepted by the policy, followed by nothing");
}

fn open_filter() -> Filter {
    let mut fl = Filter::new(Config::default());
    let mut s = RuleSet::closed();
    s.policy_in = Action::Accept;
    fl.load_set(Caps::ADMIN, s).unwrap();
    fl
}

/// A UDP datagram over IPv6 behind the extension headers given as (next header code, its 8 bytes).
fn udp6_behind(first: u8, exts: &[[u8; 8]]) -> Vec<u8> {
    let plain = udp(Ip::V6(v6("fd00::77")), Ip::V6(v6("fd00::10")), 1000, 53, b"q");
    let mut b = plain[..40].to_vec();
    let mut body: Vec<u8> = exts.iter().flatten().copied().collect();
    body.extend_from_slice(&plain[40..]);
    b[4..6].copy_from_slice(&(body.len() as u16).to_be_bytes());
    b[6] = first;
    b.extend_from_slice(&body);
    b
}

#[test]
fn hop_by_hop_only_first() {
    let mut fl = open_filter();
    // hop-by-hop first: fine
    assert_eq!(fl.check(0, Dir::In, b"eth0", &udp6_behind(0, &[[17, 0, 1, 4, 0, 0, 0, 0]])), Action::Accept);
    // after a destination-options header: refused (RFC 8200 4.1)
    assert_eq!(fl.check(0, Dir::In, b"eth0", &udp6_behind(60, &[[0, 0, 1, 4, 0, 0, 0, 0], [17, 0, 1, 4, 0, 0, 0, 0]])), Action::Drop);
    assert_eq!(fl.counters().bad, 1);
}

#[test]
fn an_ipv6_first_fragment_with_more_to_come_is_a_fragment() {
    let mut fl = open_filter();
    // offset 0, M set: the first piece
    assert_eq!(fl.check(0, Dir::In, b"eth0", &udp6_behind(44, &[[17, 0, 0, 1, 0, 0, 0, 9]])), Action::Drop);
    // offset 0, M clear: an atomic fragment (RFC 6946), whole
    assert_eq!(fl.check(0, Dir::In, b"eth0", &udp6_behind(44, &[[17, 0, 0, 0, 0, 0, 0, 9]])), Action::Accept);
    assert_eq!(fl.counters().fragments, 1);
}

#[test]
fn the_writer_must_hold_net_admin_at_the_write() {
    let mut fl = strict();
    let mut open = RuleSet::closed();
    open.policy_in = Action::Accept;
    let bytes = door::encode(&open);
    assert_eq!(fl.load(Caps { net_admin: false }, &bytes), Err(DoorError::NotPermitted));
    assert_eq!(fl.load_set(Caps { net_admin: false }, open.clone()), Err(DoorError::NotPermitted));
    assert_eq!(fl.check(0, Dir::In, b"eth0", &udp(YOU, ME, 1, 9, b"x")), Action::Drop, "the old set stays");
    assert_eq!(fl.counters().sets_refused, 2);
    assert_eq!(fl.load(Caps::ADMIN, &bytes), Ok(2));
}

fn ns_per(fl: &Filter, ps: &[Packet]) -> f64 {
    let t = Instant::now();
    let mut n = 0usize;
    for _ in 0..10 {
        for p in ps {
            n += (fl.decide(p, ct::NEW).0 == Action::Drop) as usize;
        }
    }
    std::hint::black_box(n);
    t.elapsed().as_nanos() as f64 / (10 * ps.len()) as f64
}

fn tcp_packet(src: [u8; 4], dport: u16) -> Packet {
    let mut p = Packet::blank(Dir::In, Family::V4);
    p.proto = TCP;
    p.has_ports = true;
    p.sport = 40000;
    p.dport = dport;
    p.src[..4].copy_from_slice(&src);
    p.dst[..4].copy_from_slice(&[192, 168, 1, 10]);
    p.tcp_flags = f::SYN;
    p
}

#[test]
fn ten_thousand_rules_cost_a_few_looks_per_packet() {
    // 9,999 bans by source, then port 80: 10,000 rules
    let mut bans = RuleSet::closed();
    for i in 0..9_999u32 {
        let mut r = Rule::new(Dir::In, Action::Drop);
        r.family = Some(Family::V4);
        r.src = Some(Prefix::v4([10, (i >> 8) as u8, i as u8, 1], 32));
        bans.rules.push(r);
    }
    let mut web = Rule::new(Dir::In, Action::Accept);
    web.proto = Some(TCP);
    web.dport = Some(Ports::one(80));
    bans.rules.push(web);
    // 10,000 wide port ranges (21 ports each), each for invalid packets only
    let mut ranges = RuleSet::closed();
    for i in 0..10_000u32 {
        let mut r = Rule::new(Dir::In, Action::Accept);
        r.proto = Some(if i % 2 == 0 { TCP } else { UDP });
        let lo = ((i * 6) % 64_000) as u16;
        r.dport = Some(Ports { lo, hi: lo + 20 });
        r.ct = Some(ct::INVALID);
        ranges.rules.push(r);
    }
    // 10,000 bans by destination
    let mut dsts = RuleSet::closed();
    for i in 0..10_000u32 {
        let mut r = Rule::new(Dir::In, Action::Drop);
        r.family = Some(Family::V4);
        r.dst = Some(Prefix::v4([172, 16, (i >> 8) as u8, i as u8], 32));
        dsts.rules.push(r);
    }
    let mut r = Rng(3);
    let packets: Vec<Packet> = (0..2_000)
        .map(|_| {
            let src = if r.chance(2) { [10, r.below(40) as u8, r.next() as u8, 1] } else { [93, 184, r.next() as u8, 34] };
            let any = r.next() as u16;
            tcp_packet(src, r.pick(&[80, 443, 30_000, 22, any]))
        })
        .collect();
    let mut report = Vec::new();
    for (name, set, most) in [("source bans", &bans, 2), ("port ranges", &ranges, 8), ("destination bans", &dsts, 1)] {
        let mut fl = Filter::new(Config::default());
        fl.load_set(Caps::ADMIN, set.clone()).unwrap();
        let plan = Plan::compile(set);
        for p in &packets {
            let (got, looked) = plan.first_match_counting(set, p, ct::NEW);
            assert_eq!(got, set.walk(p, ct::NEW));
            assert!(looked <= most, "{name}: {looked} rules looked at for {p:?}");
        }
        let fast = ns_per(&fl, &packets);
        let t = Instant::now();
        for p in &packets {
            std::hint::black_box(set.walk(p, ct::NEW));
        }
        let walk = t.elapsed().as_nanos() as f64 / packets.len() as f64;
        report.push(format!("{name}: {fast:.0} ns a packet by the plan, {walk:.0} ns walking all 10,000"));
    }
    println!("{}", report.join("\n"));
}
