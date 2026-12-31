//! `ask.rs` against its papers: RFC 6724 (each rule alone, the table, the scopes), RFC 1035, 3596, 5452, resolv.conf(5), hosts(5), POSIX's
//! numbers; every way of lying; and 200,000 broken inputs (PHAI_FUZZ_ROUNDS), with the checks of a debug build on.
#![allow(dead_code)]
#[path = "../src/ask.rs"]
mod ask;
use ask::*;
use std::net::IpAddr;

fn ip(s: &str) -> Addr {
    match s.parse().unwrap() {
        IpAddr::V4(a) => Addr::v4(a.octets()),
        IpAddr::V6(a) => Addr::v6(a.octets()),
    }
}
fn none(_: &[u8]) -> u32 {
    0
}
fn name(s: &str) -> Name {
    Name::of(s.as_bytes(), b"").unwrap()
}
/// The first tried of two, each with the address it is come from.
fn first(a: (&str, Option<&str>), b: (&str, Option<&str>)) -> &'static str {
    let (a, b) = ((ip(a.0), a.1.map(ip)), (ip(b.0), b.1.map(ip)));
    match (before(&a, &b), before(&b, &a)) {
        (true, false) => "a",
        (false, true) => "b",
        (false, false) => "as they came",
        _ => "both!",
    }
}

#[test]
fn rfc6724_2_1_the_table() {
    for (a, p) in [
        ("::1", (50, 0)), ("2606:2800:220:1::1", (40, 1)), ("fe80::1", (40, 1)), ("93.184.216.34", (35, 4)), ("::ffff:192.0.2.1", (35, 4)),
        ("2002:c000:201::1", (30, 2)), ("2001::4136:e378", (5, 5)), ("2001:db8::1", (40, 1)), ("fc00::1", (3, 13)), ("fd12::1", (3, 13)),
        ("::192.0.2.1", (1, 3)), ("::", (1, 3)), ("fec0::1", (1, 11)), ("3ffe::1", (1, 12)),
    ] {
        assert_eq!(policy(&ip(a).b), p, "{a}");
    }
}
#[test]
fn rfc6724_3_scopes() {
    for (a, s) in [
        ("::1", 2), ("fe80::1", 2), ("127.0.0.1", 2), ("169.254.1.2", 2), ("ff01::1", 1), ("ff02::1", 2), ("ff05::1", 5), ("ff0e::1", 14),
        ("fec0::1", 5), ("fc00::1", 14), ("2001:db8::1", 14), ("93.184.216.34", 14), ("192.168.1.1", 14), ("10.0.0.1", 14),
    ] {
        assert_eq!(scope(&ip(a)), s, "{a}");
    }
}
#[test]
fn rfc6724_6_each_rule() {
    // 1: no way there
    assert_eq!(first(("2001:db8::1", None), ("2001:db8::2", Some("2001:db8::10"))), "b");
    // 2: source of the same scope
    assert_eq!(first(("2001:db8::1", Some("fe80::1")), ("2001:db8::2", Some("2001:db8::10"))), "b");
    // 5: the same label
    assert_eq!(first(("2001:db8::1", Some("2002:c000:201::1")), ("2002:c000:202::1", Some("2002:c000:201::1"))), "b");
    // 6: precedence
    assert_eq!(first(("192.0.2.1", Some("192.0.2.10")), ("2001:db8::1", Some("2001:db8::10"))), "b");
    // 8: the smaller scope
    assert_eq!(first(("2001:db8::1", Some("2001:db8::10")), ("fe80::1", Some("fe80::10"))), "b");
    // 9: the longer common prefix, IPv6 alone
    assert_eq!(first(("2001:db8:aaaa::1", Some("2001:db8:1111::1")), ("2001:db8:1111:2222::1", Some("2001:db8:1111::1"))), "b");
    assert_eq!(first(("10.0.0.1", Some("192.0.2.10")), ("192.0.2.1", Some("192.0.2.10"))), "as they came");
    // 10, and the interface's half of the address counts for nothing
    assert_eq!(first(("2001:db8::3", Some("2001:db8::1")), ("2001:db8::2", Some("2001:db8::1"))), "as they came");
}
#[test]
fn rfc6724_10_the_examples() {
    // 10.2, with the destination that is to be first as the second
    assert_eq!(first(("198.51.100.121", Some("169.254.13.78")), ("2001:db8:1::1", Some("2001:db8:1::2"))), "b");
    assert_eq!(first(("2001:db8:1::1", Some("fe80::1")), ("198.51.100.121", Some("198.51.100.117"))), "b");
    assert_eq!(first(("10.1.2.3", Some("10.1.2.4")), ("2001:db8:1::1", Some("2001:db8:1::2"))), "b");
    assert_eq!(first(("2001:db8:1::1", Some("2001:db8:1::2")), ("fe80::1", Some("fe80::2"))), "b");
}

#[test]
fn numbers() {
    let is = |s: &str, t: &str| assert_eq!(number(s.as_bytes(), &none), Some(ip(t)), "{s}");
    is("1.2.3.4", "1.2.3.4");
    is("127.1", "127.0.0.1");
    is("10.1.258", "10.1.1.2");
    is("0x7f.1", "127.0.0.1");
    is("017700000001", "127.0.0.1");
    is("4294967295", "255.255.255.255");
    is("0", "0.0.0.0");
    for s in ["::", "::1", "1::", "fe80::1", "2001:db8::1:2", "1:2:3:4:5:6:7:8", "1::8", "::ffff:1.2.3.4", "64:ff9b::192.0.2.33", "1:2:3:4:5:6:1.2.3.4", "ABCD::ef", "1:2:3:4:5:6:7::"] {
        is(s, s);
    }
    for s in ["", ".", "1.", ".1", "1.2.3.256", "1.2.3.4.5", "256.1", "1.2.65536", "4294967296", "08", "0x", "1.2.3.4 ", "a.b", "1..2", ":", ":1", "1:", "1:2", ":::", "1:::2", "1::2::3", "1:2:3:4:5:6:7:8:9", "1:2:3:4:5:6:7:8::", "::12345", "::g", "::1.2.3", "::1.2.3.4:5", "::1.2.3.04", "1:2:3:4:5:6:7:1.2.3.4", "::1%", "1.2.3.4%eth0"] {
        assert_eq!(number(s.as_bytes(), &none), None, "{s}");
    }
    let card = |n: &[u8]| if n == b"eth0" { 3 } else { 0 };
    assert_eq!(number(b"fe80::1%eth0", &card).unwrap().scope, 3);
    assert_eq!(number(b"fe80::1%7", &card).unwrap().scope, 7);
    assert_eq!(number(b"fe80::1%eth9", &card), None);
}
#[test]
fn numbers_beside_std() {
    // what std reads, this reads the same (the other way POSIX's short forms of IPv4 are more)
    let mut r = Dice(3);
    for _ in 0..300_000 {
        let n = r.to(18);
        let s: String = (0..n).map(|_| b"0123456789af:::.."[r.to(17)] as char).collect();
        let (ours, std) = (number(s.as_bytes(), &none), s.parse::<IpAddr>().ok());
        match std {
            Some(_) => assert_eq!(ours, Some(ip(&s)), "{s}"),
            None => assert!(!ours.is_some_and(|a| a.six), "{s}"),
        }
    }
}

#[test]
fn hosts_5() {
    let l = b"127.0.0.1\talpha.local  BETA.local # gamma.local";
    for (n, a) in [("alpha.local", true), ("beta.LOCAL", true), ("beta.local.", true), ("gamma.local", false), ("alpha", false), ("127.0.0.1", false), ("", false)] {
        assert_eq!(hosts(l, n.as_bytes(), &none).is_some(), a, "{n}");
    }
    assert_eq!(hosts(b"  ::1 six\r", b"six", &none), Some(ip("::1")));
    for l in ["# 127.0.0.1 x", "", "x", "nonsense x", "127.0.0.1"] {
        assert_eq!(hosts(l.as_bytes(), b"x", &none), None, "{l}");
    }
}
#[test]
fn rfc6761_localhost() {
    assert!(["localhost", "LocalHost.", "a.localhost", "a.b.localhost."].iter().all(|n| localhost(n.as_bytes())));
    assert!(["", "alocalhost", "localhost.com", "ocalhost", "localhos"].iter().all(|n| !localhost(n.as_bytes())));
}
fn conf(t: &str) -> Conf {
    let mut c = Conf::NEW;
    t.split('\n').for_each(|l| c.line(l.as_bytes(), &none));
    c
}
#[test]
fn resolv_conf_5() {
    let c = conf("# a\n; b\nnameserver 1.1.1.1\nnameserver nonsense\n nameserver 8.8.8.8 \nnameserver\t::1\nnameserver 9.9.9.9\ndomain old\nsearch a.test b.test c.test d.test e.test f.test g.test\noptions timeout:7 rotate attempts:4 ndots:99");
    assert_eq!((c.servers, c.n), ([ip("1.1.1.1"), ip("8.8.8.8"), ip("::1")], 3));
    assert_eq!(c.search().collect::<Vec<_>>(), [&b"a.test"[..], b"b.test", b"c.test", b"d.test", b"e.test", b"f.test"]);
    assert_eq!((c.timeout, c.attempts, c.ndots), (7, 4, 15));
    let c = conf("options ndots:0 timeout:0 attempts:0 ndots:x ndots: timeout:99999999999999\nsearch x");
    assert_eq!((c.ndots, c.timeout, c.attempts, c.n), (0, 30, 1, 0));
    let c = conf("");
    assert_eq!((c.ndots, c.timeout, c.attempts, c.search().count()), (1, 5, 2, 0));
    let long = "y".repeat(2000);
    assert_eq!(conf(&format!("search ok.test {long} after.test")).search().collect::<Vec<_>>(), [b"ok.test"]);
}

// ---- DNS

const ID: u16 = 0x1234;
/// An answer to a question for `n`: flags, then records (owner, type, data).
fn reply(n: &str, kind: u16, flags: u16, records: &[(&str, u16, Vec<u8>)]) -> Vec<u8> {
    let mut q = [0; 272];
    let len = question(ID, &name(n), kind, &mut q);
    let mut m = q[..len].to_vec();
    m[2..4].copy_from_slice(&flags.to_be_bytes());
    m[6..8].copy_from_slice(&(records.len() as u16).to_be_bytes());
    for (owner, k, d) in records {
        m.extend(name(owner).wire());
        m.extend([(k >> 8) as u8, *k as u8, 0, 1, 0, 0, 0, 60]);
        m.extend((d.len() as u16).to_be_bytes());
        m.extend(d);
    }
    m
}
fn read(m: &[u8], n: &str, kind: u16) -> (Said, Vec<Addr>) {
    let mut l = List::NEW;
    let s = answer(m, ID, &name(n), kind, &mut l);
    (s, l.all().to_vec())
}
const FINE: u16 = 0x8180;

#[test]
fn rfc1035_4_1_the_question() {
    let mut q = [0; 272];
    let n = question(0xabcd, &name("Www.Example.com."), AAAA, &mut q);
    assert_eq!(&q[..n], b"\xab\xcd\x01\0\0\x01\0\0\0\0\0\0\x03www\x07example\x03com\0\0\x1c\0\x01");
}
#[test]
fn rfc1035_2_3_4_sizes() {
    assert!(Name::of("a".repeat(63).as_bytes(), b"").is_some());
    assert!(Name::of("a".repeat(64).as_bytes(), b"").is_none());
    let most = format!("{0}.{0}.{0}.{1}", "a".repeat(63), "b".repeat(61));
    assert_eq!(name(&most).wire().len(), 255);
    assert!(Name::of(format!("{most}b").as_bytes(), b"").is_none());
    let mut q = [0; 272];
    assert_eq!(question(1, &name(&most), A, &mut q), 271);
    for bad in ["", ".", "..", "a..b", ".a"] {
        assert!(Name::of(bad.as_bytes(), b"").is_none(), "{bad}");
    }
    assert_eq!(Name::of(b"a", b"b.c.").unwrap().wire(), b"\x01a\x01b\x01c\0");
}
#[test]
fn addresses_and_compression() {
    let mut m = reply("example.com", A, FINE, &[]);
    m[7] = 2;
    for last in [34, 35] {
        m.extend([0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 93, 184, 216, last]);
    }
    assert_eq!(read(&m, "EXAMPLE.com", A), (Said::Yes, vec![ip("93.184.216.34"), ip("93.184.216.35")]));
    let six = ip("2001:db8::42");
    assert_eq!(read(&reply("v6.example", AAAA, FINE, &[("V6.example", AAAA, six.b.to_vec())]), "v6.example", AAAA), (Said::Yes, vec![six]));
    // one and the same address twice is one
    let r = ("a.b", A, vec![1, 2, 3, 4]);
    assert_eq!(read(&reply("a.b", A, FINE, &[r.clone(), r]), "a.b", A).1.len(), 1);
}
#[test]
fn aliases() {
    let to = |n: &str| name(n).wire().to_vec();
    let chain = |n: usize| {
        let mut v: Vec<(String, u16, Vec<u8>)> = (0..n).map(|i| (format!("c{i}.x"), 5, to(&format!("c{}.x", i + 1)))).collect();
        v.push((format!("c{n}.x"), A, vec![1, 2, 3, 4]));
        v
    };
    for (n, there) in [(1, true), (16, true), (17, false)] {
        for turned in [false, true] {
            let mut v = chain(n);
            if turned {
                v.reverse();
            }
            let v: Vec<_> = v.iter().map(|(a, b, c)| (a.as_str(), *b, c.clone())).collect();
            assert_eq!(read(&reply("c0.x", A, FINE, &v), "c0.x", A).0, if there { Said::Yes } else { Said::Failed }, "{n}");
        }
    }
    // round and round
    assert_eq!(read(&reply("a.x", A, FINE, &[("a.x", 5, to("b.x")), ("b.x", 5, to("a.x"))]), "a.x", A).0, Said::Failed);
    // an alias alone: the name is there, with no address of this kind
    assert_eq!(read(&reply("a.x", A, FINE, &[("a.x", 5, to("b.x"))]), "a.x", A), (Said::Yes, vec![]));
}
#[test]
fn rfc5452_what_is_not_ours() {
    let good = reply("example.com", A, FINE, &[("example.com", A, vec![1, 2, 3, 4])]);
    assert_eq!(read(&good, "example.com", A).0, Said::Yes);
    let changed = |at: usize, v: u8| {
        let mut m = good.clone();
        m[at] = v;
        read(&m, "example.com", A).0
    };
    assert_eq!(changed(1, 0x35), Said::NotOurs); // id
    assert_eq!(changed(2, 0x01), Said::NotOurs); // a question, not an answer
    assert_eq!(changed(5, 2), Said::NotOurs); // two questions
    assert_eq!(changed(13, b'f'), Said::NotOurs); // another name
    assert_eq!(changed(26, 28), Said::NotOurs); // another kind
    assert_eq!(changed(28, 3), Said::NotOurs); // another class
    assert_eq!(read(&good[..5], "example.com", A).0, Said::NotOurs);
    // records nobody asked for are not taken, nor of another kind
    assert_eq!(read(&reply("example.com", A, FINE, &[("evil.example", A, vec![6, 6, 6, 6]), ("example.com", AAAA, vec![6; 16])]), "example.com", A), (Said::Yes, vec![]));
    // a dot inside a label is not the end of one
    let mut m = reply("a.b", A, FINE, &[]);
    m.splice(12..17, *b"\x03a.b\0");
    assert_eq!(read(&m, "a.b", A).0, Said::NotOurs);
}
#[test]
fn what_the_server_says() {
    for (flags, said) in [(0x8183, Said::NoName), (0x8182, Said::Failed), (0x8185, Said::Failed), (0x8380, Said::Cut), (0x8980, Said::Failed), (0x8180, Said::Yes), (0x8580, Said::Yes)] {
        assert_eq!(read(&reply("a.b", A, flags, &[]), "a.b", A).0, said, "{flags:x}");
    }
}
#[test]
fn broken_answers() {
    let good = reply("a.b", A, FINE, &[("a.b", A, vec![1, 2, 3, 4])]);
    // cut anywhere after the question: never an address
    for n in 0..good.len() {
        let (s, l) = read(&good[..n], "a.b", A);
        assert!(l.is_empty() && s != Said::Yes, "{n}: {s:?}");
    }
    assert_eq!(read(&reply("a.b", A, FINE, &[("a.b", A, vec![1, 2, 3])]), "a.b", A).0, Said::Failed);
    assert_eq!(read(&reply("a.b", AAAA, FINE, &[("a.b", AAAA, vec![1; 15])]), "a.b", AAAA).0, Said::Failed);
    // pointers to themselves, forward, and past the end; the two kinds of label that do not exist
    for p in [[0xc0, 21], [0xc0, 40], [0xff, 0xff], [0x80, 0], [0x40, 0]] {
        let mut m = reply("a.b", A, FINE, &[]);
        m[7] = 1;
        m.extend(p);
        m.extend([0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 1, 2, 3, 4]);
        assert_eq!(read(&m, "a.b", A).0, Said::Failed, "{p:?}");
    }
}
#[test]
fn more_than_fits() {
    let v: Vec<_> = (0..200u8).map(|i| ("a.b", A, vec![10, 0, 0, i])).collect();
    assert_eq!(read(&reply("a.b", A, FINE, &v), "a.b", A).1.len(), 48);
}

struct Dice(u64);
impl Dice {
    fn to(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }
}
#[test]
fn fuzz() {
    let rounds = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(200_000);
    let mut r = Dice(0x1234_5678_9abc);
    let to = name("b.x").wire().to_vec();
    let good = [
        reply("a.x", A, FINE, &[("a.x", 5, to.clone()), ("b.x", A, vec![1, 2, 3, 4]), ("b.x", A, vec![1, 2, 3, 5])]),
        reply("a.x", AAAA, FINE, &[("a.x", AAAA, vec![7; 16]), ("a.x", 5, to)]),
    ];
    let text = [&b"nameserver fe80::1%eth0"[..], b"search a.test b.test", b"options ndots:3 timeout:9 attempts:2", b"127.0.0.1 a.x b.x # c", b"::ffff:1.2.3.4 a.x"];
    let mut c = Conf::NEW;
    let mut yes = 0;
    for i in 0..rounds {
        let mut m = if i % 2 == 0 { good[r.to(2)].clone() } else { text[r.to(text.len())].to_vec() };
        for _ in 0..1 + r.to(4) {
            let at = r.to(m.len().max(1));
            match r.to(5) {
                0 if at < m.len() => m[at] = r.to(256) as u8,
                1 if at < m.len() => m[at] ^= 1 << r.to(8),
                2 => m.truncate(at),
                3 if at < m.len() => m.insert(at, r.to(256) as u8),
                _ if at < m.len() => m[at] = [0xc0, 0, 0xff, 12, 63, b'%', b':', b'.', b' '][r.to(9)],
                _ => {}
            }
        }
        for kind in [A, AAAA] {
            let mut l = List::NEW;
            yes += (answer(&m, ID, &name("a.x"), kind, &mut l) == Said::Yes) as usize;
        }
        c.line(&m, &|n| n.len() as u32);
        hosts(&m, b"a.x", &|n| n.len() as u32);
        number(&m, &|n| n.len() as u32);
        let _ = (localhost(&m), Name::of(&m, b"x"), c.search().count());
    }
    assert!(yes > rounds / 50, "the changed answers no longer reach the reader: {yes}");
}
