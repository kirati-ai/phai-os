//! What docs/kernel-c6-plan.md ค6.3 asks of the filter, each by its own test: closed with no rules, a bad or
//! oversize set refused whole with the old one kept, the swap in one step, the connection table's cap under
//! a SYN flood and when full, RFC 4890's ICMPv6, related errors, the reject answers.

mod common;
use common::*;
use phai_filter::conntrack::{self, TcpState};
use phai_filter::door::{self, DoorError};
use phai_filter::rules::{ct, ifname, tcp as f, Ports, Prefix, ICMPV6, TCP, UDP};
use phai_filter::*;

const ME: Ip = Ip::V4([192, 168, 1, 10]);
const YOU: Ip = Ip::V4([192, 168, 1, 77]);
const FAR: Ip = Ip::V4([8, 8, 4, 4]);

fn me6() -> Ip {
    Ip::V6(v6("fd00::10"))
}
fn you6() -> Ip {
    Ip::V6(v6("fd00::77"))
}

fn web() -> RuleSet {
    let mut r = Rule::new(Dir::In, Action::Accept);
    r.proto = Some(TCP);
    r.dport = Some(Ports::one(80));
    RuleSet { rules: vec![r], policy_in: Action::Drop, policy_out: Action::Accept }
}

fn small(max: usize) -> Config {
    Config { conntrack: conntrack::Config::with_max(max), ..Default::default() }
}

#[test]
fn closed_with_no_rules() {
    let mut fl = Filter::new(Config::default());
    for port in [22, 80, 443, 445, 3306] {
        let syn = tcp(YOU, ME, 40000, port, 1, 0, f::SYN, &[]);
        assert_eq!(fl.check(0, Dir::In, b"eth0", &syn), Action::Drop, "port {port}");
    }
    assert_eq!(fl.check(0, Dir::In, b"eth0", &udp(YOU, ME, 5353, 5353, b"x")), Action::Drop);
    assert_eq!(fl.check(0, Dir::In, b"eth0", &icmp(YOU, ME, 64, 8, 0, [0, 1, 0, 1], b"ping")), Action::Drop);
    // the kernel may still go out, and the answers come back as established
    let out = tcp(ME, FAR, 50000, 443, 100, 0, f::SYN, &[]);
    assert_eq!(fl.check(0, Dir::Out, b"eth0", &out), Action::Accept);
    let back = tcp(FAR, ME, 443, 50000, 900, 101, f::SYN | f::ACK, &[]);
    assert_eq!(fl.check(5, Dir::In, b"eth0", &back), Action::Accept);
    let c = fl.counters();
    assert_eq!(c.generation, 0, "the closed set is generation 0");
    assert_eq!((c.accepted, c.dropped), (2, 7));
}

#[test]
fn a_bad_set_is_refused_whole_and_the_old_one_stays() {
    let mut fl = Filter::new(Config::default());
    assert_eq!(fl.load(Caps::ADMIN, &door::encode(&web())), Ok(1));
    let syn80 = tcp(YOU, ME, 40000, 80, 1, 0, f::SYN, &[]);
    let syn22 = tcp(YOU, ME, 40001, 22, 1, 0, f::SYN, &[]);

    // one good rule and one broken one: nothing of it is taken
    let mut bad = web();
    let mut open22 = Rule::new(Dir::In, Action::Accept);
    open22.proto = Some(TCP);
    open22.dport = Some(Ports::one(22));
    bad.rules.insert(0, open22);
    let mut broken = Rule::new(Dir::Out, Action::Reject);
    broken.proto = Some(UDP);
    bad.rules.push(broken);
    assert!(matches!(fl.load(Caps::ADMIN, &door::encode(&bad)), Err(DoorError::Rule { index: 2, .. })));
    // cut short, a byte too many, a wrong version, a field not in use with a value
    let good = door::encode(&web());
    assert_eq!(fl.load(Caps::ADMIN, &good[..good.len() - 1]), Err(DoorError::Length));
    let mut long = good.clone();
    long.push(0);
    assert_eq!(fl.load(Caps::ADMIN, &long), Err(DoorError::Length));
    let mut ver = good.clone();
    ver[5] = 2;
    assert_eq!(fl.load(Caps::ADMIN, &ver), Err(DoorError::Version));
    let mut stray = good.clone();
    stray[door::HEADER + 60] = b'x'; // the interface name, not marked in use
    assert!(matches!(fl.load(Caps::ADMIN, &stray), Err(DoorError::Rule { index: 0, .. })));
    let mut addr = door::encode(&web());
    let mut r = Rule::new(Dir::In, Action::Accept);
    r.family = Some(Family::V4);
    r.src = Some(Prefix::v4([192, 168, 1, 1], 24)); // a bit set after the prefix
    addr.extend_from_slice(&door::encode_rule(&r));
    addr[11] = 2;
    assert!(matches!(fl.load(Caps::ADMIN, &addr), Err(DoorError::Rule { index: 1, .. })));

    assert_eq!(fl.counters().generation, 1, "still the first set");
    assert_eq!(fl.counters().sets_refused, 6);
    assert_eq!(fl.check(0, Dir::In, b"eth0", &syn80), Action::Accept);
    assert_eq!(fl.check(0, Dir::In, b"eth0", &syn22), Action::Drop);
}

#[test]
fn more_than_ten_thousand_rules_is_refused() {
    let mut fl = Filter::new(Config::default());
    fl.load(Caps::ADMIN, &door::encode(&web())).unwrap();
    let mut big = web();
    big.rules = vec![big.rules[0].clone(); rules::MAX_RULES + 1];
    let bytes = door::encode(&big);
    // over the longest a set can be: refused before it is read
    assert_eq!(fl.load(Caps::ADMIN, &bytes), Err(DoorError::TooBig));
    // a header that says 10,001 on bytes of any length
    let mut head = door::encode(&web());
    head[8..12].copy_from_slice(&10_001u32.to_be_bytes());
    assert_eq!(fl.load(Caps::ADMIN, &head), Err(DoorError::TooMany(10_001)));
    assert!(matches!(fl.load_set(Caps::ADMIN, big), Err(DoorError::TooMany(10_001))));
    // exactly 10,000 is taken
    let mut full = web();
    full.rules = vec![full.rules[0].clone(); rules::MAX_RULES];
    assert_eq!(fl.load(Caps::ADMIN, &door::encode(&full)), Ok(2));
    assert_eq!(fl.set().rules.len(), 10_000);
}

#[test]
fn the_swap_is_one_step_and_connections_carry_over() {
    let mut fl = Filter::new(Config::default());
    fl.load(Caps::ADMIN, &door::encode(&web())).unwrap();
    // a connection to port 80 under the first set
    assert_eq!(fl.check(0, Dir::In, b"eth0", &tcp(YOU, ME, 40000, 80, 1, 0, f::SYN, &[])), Action::Accept);
    assert_eq!(fl.check(1, Dir::Out, b"eth0", &tcp(ME, YOU, 80, 40000, 7, 2, f::SYN | f::ACK, &[])), Action::Accept);
    // a set that opens 22 and closes 80
    let mut ssh = web();
    ssh.rules[0].dport = Some(Ports::one(22));
    assert_eq!(fl.load(Caps::ADMIN, &door::encode(&ssh)), Ok(2));
    assert_eq!(fl.counters().hits, vec![0], "the hits start again with the set");
    assert_eq!(fl.check(2, Dir::In, b"eth0", &tcp(YOU, ME, 40000, 80, 2, 8, f::ACK, b"GET /")), Action::Accept, "established goes on");
    assert_eq!(fl.check(3, Dir::In, b"eth0", &tcp(YOU, ME, 40002, 80, 1, 0, f::SYN, &[])), Action::Drop, "new to 80: closed now");
    assert_eq!(fl.check(3, Dir::In, b"eth0", &tcp(YOU, ME, 40003, 22, 1, 0, f::SYN, &[])), Action::Accept);
    assert_eq!(fl.counters().hits, vec![1]);
}

#[test]
fn a_syn_flood_stays_under_the_cap_and_real_connections_still_get_in() {
    let max = 1_000;
    let mut fl = Filter::new(small(max));
    fl.load(Caps::ADMIN, &door::encode(&web())).unwrap();
    // one real connection before the flood
    assert_eq!(fl.check(0, Dir::In, b"eth0", &tcp(YOU, ME, 1234, 80, 1, 0, f::SYN, &[])), Action::Accept);
    assert_eq!(fl.check(0, Dir::Out, b"eth0", &tcp(ME, YOU, 80, 1234, 9, 2, f::SYN | f::ACK, &[])), Action::Accept);
    assert_eq!(fl.check(0, Dir::In, b"eth0", &tcp(YOU, ME, 1234, 80, 2, 10, f::ACK, &[])), Action::Accept);
    // 200,000 by default (about a second in debug), 1,000,000 and more with PHAI_FUZZ_ROUNDS
    let n = rounds(200_000);
    let mut r = Rng(99);
    let mut now = 1;
    let share = max - max / 8;
    for i in 0..n {
        let src = Ip::V4([10, (r.next() >> 8) as u8, (r.next() >> 16) as u8, r.next() as u8]);
        let syn = tcp(src, ME, r.next() as u16, 80, r.next() as u32, 0, f::SYN, &[]);
        fl.check(now, Dir::In, b"eth0", &syn);
        if i % 1000 == 0 {
            now += 1;
            assert!(fl.table().len() <= max && fl.table().inbound() <= share);
        }
    }
    let c = fl.counters();
    assert!(c.connections as usize <= max && c.unanswered_evicted > 0, "{c:?}");
    fl.table().check().unwrap();
    // the connection made before the flood still goes
    assert_eq!(fl.check(now, Dir::In, b"eth0", &tcp(YOU, ME, 1234, 80, 2, 10, f::ACK, b"more")), Action::Accept);
    // a new one from outside gets in now (the oldest unanswered gives way), and once answered it stays
    assert_eq!(fl.check(now, Dir::In, b"eth0", &tcp(YOU, ME, 1235, 80, 1, 0, f::SYN, &[])), Action::Accept);
    assert_eq!(fl.check(now, Dir::Out, b"eth0", &tcp(ME, YOU, 80, 1235, 50, 2, f::SYN | f::ACK, &[])), Action::Accept);
    // the machine's own connection out finds its reserve
    assert_eq!(fl.check(now, Dir::Out, b"eth0", &tcp(ME, FAR, 50000, 443, 1, 0, f::SYN, &[])), Action::Accept);
    for _ in 0..10_000 {
        let src = Ip::V4([10, (r.next() >> 8) as u8, (r.next() >> 16) as u8, r.next() as u8]);
        fl.check(now, Dir::In, b"eth0", &tcp(src, ME, r.next() as u16, 80, r.next() as u32, 0, f::SYN, &[]));
    }
    assert_eq!(fl.check(now, Dir::In, b"eth0", &tcp(YOU, ME, 1235, 80, 2, 51, f::ACK, b"GET")), Action::Accept);
    assert_eq!(fl.check(now, Dir::In, b"eth0", &tcp(FAR, ME, 443, 50000, 7, 2, f::SYN | f::ACK, &[])), Action::Accept);
    assert_eq!(fl.counters().table_full, 0);
    fl.table().check().unwrap();
}

#[test]
fn a_full_table_of_finished_handshakes_drops_new_ones_of_every_kind() {
    // 8 entries, 1 kept for the machine's own: 7 from outside, here 7 TCP connections past their handshake
    let mut fl = Filter::new(small(8));
    let mut open = RuleSet::closed();
    open.policy_in = Action::Accept;
    fl.load_set(Caps::ADMIN, open).unwrap();
    for port in 1..=7u16 {
        assert_eq!(fl.check(0, Dir::In, b"eth0", &tcp(YOU, ME, 999, port, 1, 0, f::SYN, &[])), Action::Accept);
        assert_eq!(fl.check(0, Dir::Out, b"eth0", &tcp(ME, YOU, port, 999, 9, 2, f::SYN | f::ACK, &[])), Action::Accept);
        assert_eq!(fl.check(0, Dir::In, b"eth0", &tcp(YOU, ME, 999, port, 2, 10, f::ACK, &[])), Action::Accept);
    }
    assert_eq!(fl.check(0, Dir::In, b"eth0", &udp(YOU, ME, 999, 8, b"a")), Action::Drop, "nothing may give way");
    assert_eq!(fl.check(0, Dir::In, b"eth0", &tcp(YOU, ME, 5, 6, 0, 0, f::SYN, &[])), Action::Drop);
    assert_eq!(fl.check(0, Dir::In, b"eth0", &icmp(YOU, ME, 64, 8, 0, [0, 9, 0, 1], b"")), Action::Drop);
    // the machine's own: the reserve, then the oldest of its own that may give way
    assert_eq!(fl.check(0, Dir::Out, b"eth0", &udp(ME, YOU, 100, 53, b"q")), Action::Accept);
    assert_eq!(fl.check(0, Dir::Out, b"eth0", &udp(ME, YOU, 101, 53, b"q")), Action::Accept);
    assert_eq!(fl.check(0, Dir::In, b"eth0", &udp(YOU, ME, 53, 100, b"r")), Action::Drop, "100 gave way to 101");
    assert_eq!(fl.check(0, Dir::In, b"eth0", &udp(YOU, ME, 53, 101, b"r")), Action::Accept);
    // what is not followed (no entry needed) still passes by the rules
    assert_eq!(fl.check(0, Dir::In, b"eth0", &icmp(YOU, ME, 64, 13, 0, [0; 4], &[0; 12])), Action::Accept);
    // the connections past their handshake all still go
    for port in 1..=7u16 {
        assert_eq!(fl.check(1, Dir::In, b"eth0", &tcp(YOU, ME, 999, port, 2, 10, f::ACK, b"x")), Action::Accept);
    }
    assert_eq!(fl.counters().table_full, 4, "8, the SYN, the echo, the answer to 100");
    fl.table().check().unwrap();
}

#[test]
fn icmpv6_that_rfc_4890_says_must_pass_passes_with_no_rules() {
    let mut fl = Filter::new(Config::default());
    let ll = Ip::V6(v6("fe80::77"));
    let me_ll = Ip::V6(v6("fe80::10"));
    let mcast = Ip::V6(v6("ff02::1:ff00:10"));
    let target = v6("fe80::10");
    // neighbour solicitation and advertisement, router solicitation and advertisement: hop limit 255
    for kind in [133u8, 134, 135, 136] {
        let p = icmp(ll, mcast, 255, kind, 0, [0; 4], &target);
        assert_eq!(fl.check(0, Dir::In, b"eth0", &p), Action::Accept, "type {kind}");
        let out = icmp(me_ll, mcast, 255, kind, 0, [0; 4], &target);
        assert_eq!(fl.check(0, Dir::Out, b"eth0", &out), Action::Accept, "type {kind} out");
        // from further away than the link (RFC 4861 7.1.1): not neighbour discovery
        let routed = icmp(ll, mcast, 254, kind, 0, [0; 4], &target);
        assert_eq!(fl.check(0, Dir::In, b"eth0", &routed), Action::Drop, "type {kind} hop 254");
    }
    // multicast listener discovery from a link-local address
    for kind in [130u8, 131, 132, 143] {
        assert_eq!(fl.check(0, Dir::In, b"eth0", &icmp(ll, mcast, 1, kind, 0, [0; 4], &[0; 16])), Action::Accept, "MLD {kind}");
        let global = icmp(Ip::V6(v6("2001:db8::1")), mcast, 1, kind, 0, [0; 4], &[0; 16]);
        assert_eq!(fl.check(0, Dir::In, b"eth0", &global), Action::Drop, "MLD {kind} from a global address");
    }
    // a set that drops every ICMPv6 cannot close them
    let mut no6 = RuleSet::closed();
    let mut r = Rule::new(Dir::In, Action::Drop);
    r.proto = Some(ICMPV6);
    no6.rules.push(r);
    fl.load_set(Caps::ADMIN, no6).unwrap();
    assert_eq!(fl.check(0, Dir::In, b"eth0", &icmp(ll, mcast, 255, 135, 0, [0; 4], &target)), Action::Accept);

    // packet too big about a connection of ours: related, passes (path MTU, RFC 8201)
    let out = tcp(me6(), you6(), 50000, 443, 1, 0, f::SYN, &[]);
    assert_eq!(fl.check(1, Dir::Out, b"eth0", &out), Action::Accept);
    let ptb = icmp(Ip::V6(v6("2001:db8::fe")), me6(), 60, 2, 0, 1280u32.to_be_bytes(), &out);
    assert_eq!(fl.check(2, Dir::In, b"eth0", &ptb), Action::Accept);
    // the same about a connection we never made: invalid, dropped
    let stray = tcp(me6(), you6(), 50001, 443, 1, 0, f::SYN, &[]);
    let ptb2 = icmp(Ip::V6(v6("2001:db8::fe")), me6(), 60, 2, 0, 1280u32.to_be_bytes(), &stray);
    assert_eq!(fl.check(2, Dir::In, b"eth0", &ptb2), Action::Drop);
}

#[test]
fn fragmentation_needed_about_our_connection_is_related() {
    let mut fl = Filter::new(Config::default());
    let out = tcp(ME, FAR, 50000, 443, 1, 0, f::SYN, &[]);
    assert_eq!(fl.check(0, Dir::Out, b"eth0", &out), Action::Accept);
    let need = icmp(Ip::V4([10, 9, 9, 9]), ME, 60, 3, 4, [0, 0, 5, 0xdc], &out[..28]);
    assert_eq!(fl.check(1, Dir::In, b"eth0", &need), Action::Accept);
    let mut fl2 = Filter::new(Config::default());
    assert_eq!(fl2.check(1, Dir::In, b"eth0", &need), Action::Drop, "about nothing of ours");
}

#[test]
fn tcp_states_through_a_whole_connection() {
    let mut fl = Filter::new(Config::default());
    fl.load_set(Caps::ADMIN, web()).unwrap();
    let key = conntrack::Key { family: 4, proto: TCP, a: v4(YOU), b: v4(ME), ap: 40000, bp: 80 };
    let mut t = 0;
    let mut go = |fl: &mut Filter, dir, b: Vec<u8>| {
        t += 1;
        fl.check(t, dir, b"eth0", &b)
    };
    assert_eq!(go(&mut fl, Dir::In, tcp(YOU, ME, 40000, 80, 1, 0, f::SYN, &[])), Action::Accept);
    assert_eq!(fl.table().tcp_state(&key), Some(TcpState::SynSent));
    // the answer goes out (the output policy accepts) and the table sees the SYN-ACK
    assert_eq!(go(&mut fl, Dir::Out, tcp(ME, YOU, 80, 40000, 9, 2, f::SYN | f::ACK, &[])), Action::Accept);
    assert_eq!(fl.table().tcp_state(&key), Some(TcpState::SynReceived));
    assert_eq!(go(&mut fl, Dir::In, tcp(YOU, ME, 40000, 80, 2, 10, f::ACK, &[])), Action::Accept);
    assert_eq!(fl.table().tcp_state(&key), Some(TcpState::Established));
    assert_eq!(go(&mut fl, Dir::In, tcp(YOU, ME, 40000, 80, 2, 10, f::FIN | f::ACK, &[])), Action::Accept);
    assert_eq!(fl.table().tcp_state(&key), Some(TcpState::FinWait));
    assert_eq!(go(&mut fl, Dir::Out, tcp(ME, YOU, 80, 40000, 10, 3, f::FIN | f::ACK, &[])), Action::Accept);
    assert_eq!(fl.table().tcp_state(&key), Some(TcpState::TimeWait));
    // a stray ACK from far away for a port with no connection: invalid; the web rule names no state, so a
    // set that wants invalid dropped says so (phai-fw's does)
    let mut s = web();
    let mut inv = Rule::new(Dir::In, Action::Drop);
    inv.ct = Some(ct::INVALID);
    s.rules.insert(0, inv);
    fl.load_set(Caps::ADMIN, s).unwrap();
    assert_eq!(go(&mut fl, Dir::In, tcp(FAR, ME, 1, 80, 5, 5, f::ACK, &[])), Action::Drop);
    // the same four numbers opened again from TIME-WAIT
    assert_eq!(go(&mut fl, Dir::In, tcp(YOU, ME, 40000, 80, 77, 0, f::SYN, &[])), Action::Accept);
    assert_eq!(fl.table().tcp_state(&key), Some(TcpState::SynSent));
    fl.table().check().unwrap();
}

fn v4(ip: Ip) -> [u8; 16] {
    match ip {
        Ip::V4(a) => {
            let mut o = [0u8; 16];
            o[..4].copy_from_slice(&a);
            o
        }
        Ip::V6(a) => a,
    }
}

#[test]
fn a_refused_connection_comes_back_to_the_opener() {
    // we connect out to a closed port: its RST must come in (connect gives ECONNREFUSED)
    let mut fl = Filter::new(Config::default());
    assert_eq!(fl.check(0, Dir::Out, b"eth0", &tcp(ME, YOU, 50000, 9, 100, 0, f::SYN, &[])), Action::Accept);
    assert_eq!(fl.check(1, Dir::In, b"eth0", &tcp(YOU, ME, 9, 50000, 0, 101, f::RST | f::ACK, &[])), Action::Accept);
}

#[test]
fn rejects_answer_by_the_rfcs_and_never_answer_an_answer() {
    let mut set = RuleSet::closed();
    let mut r = Rule::new(Dir::In, Action::Reject);
    r.iface = ifname(b"eth0");
    set.rules.push(r);
    let mut fl = Filter::new(Config::default());
    fl.load_set(Caps::ADMIN, set).unwrap();

    // a SYN: <SEQ=0><ACK=SEG.SEQ+1><CTL=RST,ACK>
    let syn = tcp(YOU, ME, 40000, 23, 1000, 0, f::SYN, &[]);
    assert_eq!(fl.check(0, Dir::In, b"eth0", &syn), Action::Reject);
    let a = fl.reject_reply(0, &syn, false).unwrap();
    assert!(checksums_hold(&a));
    let p = Packet::parse(Dir::Out, [0; 16], &a).unwrap();
    assert_eq!((p.src, p.dst, p.sport, p.dport), (v4(ME), v4(YOU), 23, 40000));
    assert_eq!((p.tcp_flags, p.tcp_seq, p.tcp_ack), (f::RST | f::ACK, 0, 1001));
    // with an ACK: <SEQ=SEG.ACK><CTL=RST>
    let ack = tcp(YOU, ME, 40000, 23, 1000, 5555, f::ACK | f::PSH, b"data");
    let a = fl.reject_reply(0, &ack, false).unwrap();
    let p = Packet::parse(Dir::Out, [0; 16], &a).unwrap();
    assert_eq!((p.tcp_flags, p.tcp_seq), (f::RST, 5555));
    // never a RST for a RST
    assert_eq!(fl.reject_reply(0, &tcp(YOU, ME, 1, 2, 3, 4, f::RST, &[]), false), None);

    // UDP over IPv4: port unreachable quoting the header and 8 bytes (RFC 792)
    let u = udp(YOU, ME, 5000, 161, b"public-community");
    let a = fl.reject_reply(0, &u, false).unwrap();
    assert!(checksums_hold(&a));
    assert_eq!((a[9], a[20], a[21]), (1, 3, 3));
    assert_eq!(&a[28..], &u[..28]);
    // UDP over IPv6: type 1 code 4, the whole packet when it fits in 1280 (RFC 4443 2.4 c)
    let u6 = udp(you6(), me6(), 5000, 161, &[7u8; 2000]);
    let a = fl.reject_reply(0, &u6, false).unwrap();
    assert!(checksums_hold(&a));
    assert_eq!((a[6], a[40], a[41]), (ICMPV6, 1, 4));
    assert_eq!(a.len(), 1280);
    let small6 = udp(you6(), me6(), 5000, 161, b"x");
    assert_eq!(&fl.reject_reply(0, &small6, false).unwrap()[48..], &small6[..]);

    // no answer to an error, to multicast, to a link broadcast, from an unspecified source
    assert_eq!(fl.reject_reply(0, &icmp(YOU, ME, 64, 3, 3, [0; 4], &u[..28]), false), None);
    assert_eq!(fl.reject_reply(0, &icmp(you6(), me6(), 64, 1, 4, [0; 4], &[0; 48]), false), None);
    assert_eq!(fl.reject_reply(0, &udp(YOU, Ip::V4([224, 0, 0, 251]), 5353, 5353, b"q"), false), None);
    assert_eq!(fl.reject_reply(0, &udp(YOU, Ip::V4([255, 255, 255, 255]), 68, 67, b"q"), false), None);
    assert_eq!(fl.reject_reply(0, &udp(Ip::V4([0, 0, 0, 0]), ME, 68, 67, b"q"), false), None);
    assert_eq!(fl.reject_reply(0, &udp(you6(), Ip::V6(v6("ff02::1")), 1, 2, b"q"), false), None);
    assert_eq!(fl.reject_reply(0, &u, true), None);
    // an echo request is answered (it is not an error)
    assert!(fl.reject_reply(0, &icmp(YOU, ME, 64, 8, 0, [0, 1, 0, 1], b"ping"), false).is_some());
}

#[test]
fn answers_are_limited_per_second() {
    let mut fl = Filter::new(Config { answers_per_second: 10, ..Default::default() });
    let u = udp(YOU, ME, 5000, 161, b"x");
    let first: usize = (0..50).filter(|_| fl.reject_reply(1000, &u, false).is_some()).count();
    assert_eq!(first, 10, "a burst of the rate");
    assert_eq!(fl.counters().answers_limited, 40);
    let next: usize = (0..50).filter(|_| fl.reject_reply(1500, &u, false).is_some()).count();
    assert_eq!(next, 5, "half a second later, half the rate");
}

#[test]
fn fragments_and_broken_datagrams_are_dropped_and_counted() {
    let mut fl = Filter::new(Config::default());
    let mut open = RuleSet::closed();
    open.policy_in = Action::Accept;
    fl.load_set(Caps::ADMIN, open).unwrap();
    let mut frag = udp(YOU, ME, 1, 2, b"abcdefgh");
    frag[6] = 0x20; // more fragments
    assert_eq!(fl.check(0, Dir::In, b"eth0", &frag), Action::Drop);
    let mut tail = udp(YOU, ME, 1, 2, b"abcdefgh");
    tail[7] = 3; // offset 24
    assert_eq!(fl.check(0, Dir::In, b"eth0", &tail), Action::Drop);
    let short = udp(YOU, ME, 1, 2, b"abc");
    assert_eq!(fl.check(0, Dir::In, b"eth0", &short[..short.len() - 4]), Action::Drop);
    assert_eq!(fl.check(0, Dir::In, b"eth0", &[0x45]), Action::Drop);
    assert_eq!(fl.check(0, Dir::In, b"eth0", &[]), Action::Drop);
    let c = fl.counters();
    assert_eq!((c.fragments, c.bad), (2, 3));
}

#[test]
fn ipv6_extension_headers_are_walked_and_bounded() {
    let mut fl = Filter::new(Config::default());
    let mut s = RuleSet::closed();
    let mut r = Rule::new(Dir::In, Action::Accept);
    r.proto = Some(UDP);
    r.dport = Some(Ports::one(53));
    s.rules.push(r);
    fl.load_set(Caps::ADMIN, s).unwrap();
    // a destination-options header (8 bytes of padding) before UDP
    let plain = udp(you6(), me6(), 1000, 53, b"q");
    let with = |n: usize| {
        let mut b = plain[..40].to_vec();
        let mut body = Vec::new();
        for i in 0..n {
            body.extend_from_slice(&[if i + 1 == n { 17 } else { 60 }, 0, 1, 4, 0, 0, 0, 0]);
        }
        body.extend_from_slice(&plain[40..]);
        b[4..6].copy_from_slice(&(body.len() as u16).to_be_bytes());
        b[6] = 60;
        b.extend_from_slice(&body);
        b
    };
    assert_eq!(fl.check(0, Dir::In, b"eth0", &with(1)), Action::Accept);
    assert_eq!(fl.check(0, Dir::In, b"eth0", &with(8)), Action::Accept);
    assert_eq!(fl.check(0, Dir::In, b"eth0", &with(9)), Action::Drop, "more than 8 deep");
    assert_eq!(fl.counters().bad, 1);
}

/// A set cut short anywhere, as when the machine had room for less of it than the program wrote: never taken in part, and
/// the set in use stays.
#[test]
fn a_set_cut_short_is_never_taken() {
    let mut fl = Filter::new(Config::default());
    let set = |n: u16| {
        let rule = |i| Rule { proto: Some(TCP), dport: Some(Ports::one(1000 + i)), ..Rule::new(Dir::In, Action::Accept) };
        RuleSet { rules: (0..n).map(rule).collect(), policy_in: Action::Drop, policy_out: Action::Accept }
    };
    fl.load(Caps::ADMIN, &door::encode(&web())).unwrap();
    let (was, generation) = (fl.set().clone(), fl.counters().generation);
    let long = door::encode(&set(1200));
    assert!(long.len() > 64 << 10, "{}", long.len());
    for n in (0..long.len()).filter(|n| n % 97 == 0 || n % 4096 == 0 || *n < 200 || long.len() - n < 200) {
        assert!(fl.load(Caps::ADMIN, &long[..n]).is_err(), "{n} bytes taken");
    }
    assert!(*fl.set() == was && fl.counters().generation == generation);
    fl.load(Caps::ADMIN, &long).unwrap();
    assert_eq!(fl.set().rules.len(), 1200);
}
