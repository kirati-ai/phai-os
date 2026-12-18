//! The stub resolver's certificate, part 1 (RFC 1034 5.3.1, RFC 1035, RFC 5452, RFC 7766, RFC 6761):
//! against a name server on loopback whose answers each test writes, forged ones too.

use phai_discover::dns::{self, Data, Message, Name, Record};
use phai_dns::stub::{chain, name_ok, Problem, Stub};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

type Answerer = dyn Fn(&Message) -> Vec<Vec<u8>> + Send + Sync;

/// A name server on loopback: UDP and TCP on one port; each question gets the datagrams `answer`
/// gives (over TCP, the last of them). Counts the questions; keeps their ids.
struct Server {
    at: SocketAddr,
    asked: Arc<AtomicUsize>,
    ids: Arc<Mutex<Vec<u16>>>,
}

fn server(answer: impl Fn(&Message) -> Vec<Vec<u8>> + Send + Sync + 'static) -> Server {
    let answer: Arc<Answerer> = Arc::new(answer);
    let (udp, tcp) = loop {
        let u = UdpSocket::bind("127.0.0.1:0").unwrap();
        if let Ok(t) = TcpListener::bind(u.local_addr().unwrap()) {
            break (u, t);
        }
    };
    let at = udp.local_addr().unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let ids = Arc::new(Mutex::new(Vec::new()));
    let (a, n, i) = (answer.clone(), asked.clone(), ids.clone());
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok((len, from)) = udp.recv_from(&mut buf) {
            let Ok(q) = dns::parse(&buf[..len]) else { continue };
            n.fetch_add(1, Ordering::SeqCst);
            i.lock().unwrap().push(q.id);
            for d in a(&q) {
                let _ = udp.send_to(&d, from);
            }
        }
    });
    thread::spawn(move || {
        for c in tcp.incoming() {
            let Ok(mut c) = c else { continue };
            let mut len = [0u8; 2];
            if c.read_exact(&mut len).is_err() {
                continue;
            }
            let mut q = vec![0u8; u16::from_be_bytes(len) as usize];
            if c.read_exact(&mut q).is_err() {
                continue;
            }
            let Ok(q) = dns::parse(&q) else { continue };
            if let Some(d) = answer(&q).pop() {
                let mut out = (d.len() as u16).to_be_bytes().to_vec();
                out.extend_from_slice(&d);
                let _ = c.write_all(&out);
            }
        }
    });
    Server { at, asked, ids }
}

/// A stub asking the test's server. The wait is long enough for a busy machine (the server's
/// thread may not run for a while when several builds share the cores: 300 ms failed 6 of these
/// 10 tests so on 2026-12-18); an answering server costs nothing of it, and the test that wants a
/// silence waits on its own.
fn stub(s: &Server) -> Stub {
    let mut st = Stub::at(vec![s.at]);
    st.wait = Duration::from_secs(2);
    st
}

fn rec(name: &str, ttl: u32, data: Data) -> Record {
    Record { name: Name::new(name), flush: false, ttl, data }
}

/// The answer to `q`: its id and question, flags QR RD RA and `rcode`, these records.
fn reply(q: &Message, rcode: u16, answers: Vec<Record>) -> Vec<u8> {
    Message { id: q.id, flags: 0x8180 | rcode, questions: q.questions.clone(), answers, ..Message::default() }.to_bytes()
}

fn a(ip: [u8; 4]) -> Data {
    Data::A(Ipv4Addr::from(ip))
}

fn v4(ip: [u8; 4]) -> IpAddr {
    IpAddr::V4(Ipv4Addr::from(ip))
}

#[test]
fn rfc1035_an_address_asked_and_kept_for_its_ttl() {
    let s = server(|q| {
        let name = q.questions[0].name.to_text();
        match q.questions[0].qtype {
            dns::TYPE_A => vec![reply(q, 0, vec![rec(&name, 300, a([192, 0, 2, 7]))])],
            _ => vec![reply(q, 0, vec![rec(&name, 300, Data::Aaaa("2001:db8::7".parse().unwrap()))])],
        }
    });
    let mut st = stub(&s);
    assert_eq!(st.lookup("www.example.com", 1000).unwrap(), vec![v4([192, 0, 2, 7]), "2001:db8::7".parse().unwrap()]);
    assert_eq!(s.asked.load(Ordering::SeqCst), 2);
    // within the TTL: from the cache, case and a trailing dot not mattering
    assert_eq!(st.lookup("WWW.Example.com.", 1200).unwrap().len(), 2);
    assert_eq!(s.asked.load(Ordering::SeqCst), 2);
    // after it: asked again
    st.lookup("www.example.com", 1301).unwrap();
    assert_eq!(s.asked.load(Ordering::SeqCst), 4);
}

#[test]
fn rfc5452_forged_answers_are_skipped_and_ids_come_from_the_kernel() {
    let s = server(|q| {
        let mut wrong_id = q.clone();
        wrong_id.id = q.id.wrapping_add(1);
        let mut other_q = q.clone();
        other_q.questions[0].name = Name::new("evil.example");
        vec![
            reply(&wrong_id, 0, vec![rec("www.bank.example", 60, a([6, 6, 6, 6]))]),
            reply(&other_q, 0, vec![rec("evil.example", 60, a([6, 6, 6, 6]))]),
            // a query, not a response
            Message { id: q.id, flags: 0x0100, questions: q.questions.clone(), answers: vec![rec("www.bank.example", 60, a([6, 6, 6, 6]))], ..Message::default() }.to_bytes(),
            b"not dns".to_vec(),
            reply(q, 0, vec![rec("www.bank.example", 60, a([192, 0, 2, 1]))]),
        ]
    });
    let mut st = stub(&s);
    assert_eq!(st.addresses_of("www.bank.example", dns::TYPE_A, 0).unwrap(), vec![v4([192, 0, 2, 1])]);
    // ids: 40 questions, none repeated more than chance allows, not counting up
    for i in 0..40 {
        let _ = st.addresses_of(&format!("n{i}.example"), dns::TYPE_A, 0);
    }
    let ids = s.ids.lock().unwrap().clone();
    let mut sorted = ids.clone();
    sorted.sort();
    sorted.dedup();
    assert!(sorted.len() >= 38, "ids repeat: {ids:?}");
    assert!(ids.windows(2).filter(|w| w[1] == w[0].wrapping_add(1)).count() < 3, "ids count up: {ids:?}");
}

#[test]
fn rfc7766_a_cut_answer_is_asked_again_over_tcp() {
    let s = server(|q| {
        let many: Vec<Record> = (0..60).map(|i| rec("big.example", 60, a([10, 0, 0, i]))).collect();
        let mut cut = Message { id: q.id, flags: 0x8180, questions: q.questions.clone(), ..Message::default() }.to_bytes();
        cut[2] |= 0x02;
        vec![cut, reply(q, 0, many)]
    });
    let ips = stub(&s).addresses_of("big.example", dns::TYPE_A, 0).unwrap();
    assert_eq!(ips.len(), 60);
}

#[test]
fn rfc1034_3_6_2_cname_chains_followed_within_and_across_answers() {
    let s = server(|q| {
        let n = q.questions[0].name.to_text().to_ascii_lowercase();
        let r = match n.as_str() {
            // the chain and its end in one answer, plus an address for a name not in the chain
            "www.shop.example" => vec![rec("www.shop.example", 60, Data::Cname(Name::new("edge.cdn.example"))), rec("bank.example", 60, a([6, 6, 6, 6])), rec("edge.cdn.example", 60, a([192, 0, 2, 9]))],
            // a chain that leaves the answer: the target asked again
            "alias.example" => vec![rec("alias.example", 60, Data::Cname(Name::new("target.example")))],
            "target.example" => vec![rec("target.example", 60, a([192, 0, 2, 10]))],
            "loop1.example" => vec![rec("loop1.example", 60, Data::Cname(Name::new("loop2.example"))), rec("loop2.example", 60, Data::Cname(Name::new("loop1.example")))],
            "hop.example" => vec![rec("hop.example", 60, Data::Cname(Name::new("hop.example")))],
            "far.example" => vec![rec("far.example", 60, Data::Cname(Name::new("f1.example")))],
            f if f.starts_with('f') => {
                let k: u32 = f[1..f.find('.').unwrap()].parse().unwrap();
                vec![rec(f, 60, Data::Cname(Name::new(&format!("f{}.example", k + 1))))]
            }
            "decoy.example" => vec![rec("other.example", 60, a([6, 6, 6, 6]))],
            _ => vec![],
        };
        vec![reply(q, 0, r)]
    });
    let mut st = stub(&s);
    assert_eq!(st.addresses_of("www.shop.example", dns::TYPE_A, 0).unwrap(), vec![v4([192, 0, 2, 9])]);
    assert_eq!(st.addresses_of("alias.example", dns::TYPE_A, 0).unwrap(), vec![v4([192, 0, 2, 10])]);
    assert_eq!(st.addresses_of("loop1.example", dns::TYPE_A, 0), Err(Problem::Chain));
    assert_eq!(st.addresses_of("hop.example", dns::TYPE_A, 0), Err(Problem::Chain));
    assert_eq!(st.addresses_of("far.example", dns::TYPE_A, 0), Err(Problem::Chain), "a chain without end stops at 8 steps");
    assert_eq!(st.addresses_of("decoy.example", dns::TYPE_A, 0), Err(Problem::NoAddress), "an address of another name is not taken");
}

#[test]
fn rcodes_no_such_name_kept_a_failure_not() {
    let s = server(|q| match q.questions[0].name.to_text().as_str() {
        "gone.example" => vec![reply(q, 3, vec![])],
        _ => vec![reply(q, 2, vec![])],
    });
    let mut st = stub(&s);
    assert_eq!(st.lookup("gone.example", 0), Err(Problem::NoSuchName));
    let n = s.asked.load(Ordering::SeqCst);
    assert_eq!(st.lookup("gone.example", 30), Err(Problem::NoSuchName));
    assert_eq!(s.asked.load(Ordering::SeqCst), n, "NXDOMAIN kept (NEGATIVE_TTL)");
    assert!(matches!(st.lookup("broken.example", 0), Err(Problem::NoAnswer(_))));
    let n = s.asked.load(Ordering::SeqCst);
    let _ = st.lookup("broken.example", 1);
    assert!(s.asked.load(Ordering::SeqCst) > n, "SERVFAIL is not kept");
}

#[test]
fn a_server_that_says_nothing_is_a_failure_in_time() {
    let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut st = Stub::at(vec![silent.local_addr().unwrap()]);
    st.wait = Duration::from_millis(200);
    let t = std::time::Instant::now();
    assert!(matches!(st.lookup("www.example.com", 0), Err(Problem::NoAnswer(_))));
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    assert!(matches!(Stub::at(vec![]).lookup("x.example", 0), Err(Problem::NoAnswer(_))));
}

#[test]
fn rfc6761_names_never_asked() {
    let s = server(|q| vec![reply(q, 0, vec![])]);
    let mut st = stub(&s);
    assert_eq!(st.lookup("localhost", 0).unwrap()[0], v4([127, 0, 0, 1]));
    assert_eq!(st.lookup("app.LOCALHOST.", 0).unwrap()[0], v4([127, 0, 0, 1]));
    assert_eq!(st.lookup("192.0.2.5", 0).unwrap(), vec![v4([192, 0, 2, 5])]);
    assert_eq!(st.lookup("[2001:db8::1]", 0).unwrap(), vec!["2001:db8::1".parse::<IpAddr>().unwrap()]);
    let long_label = format!("{}.example", "a".repeat(64));
    let long_name = format!("{}a", "a.".repeat(127));
    for bad in ["", ".", "a..b", "a b.example", "a\r\nb", "ไทย.example", &long_label, &long_name, "a/b", "a@b"] {
        assert!(!name_ok(bad), "{bad:?}");
        assert_eq!(st.lookup(bad, 0), Err(Problem::BadName), "{bad:?}");
    }
    assert_eq!(s.asked.load(Ordering::SeqCst), 0, "nothing was asked");
    assert!(name_ok("xn--o3cw4h.example") && name_ok("_dmarc.example.com") && name_ok("a.example."));
}

#[test]
fn chain_takes_only_the_type_asked() {
    let q = Message { id: 1, flags: 0x8180, questions: vec![dns::Question { name: Name::new("x.example"), qtype: dns::TYPE_A, unicast: false }], answers: vec![rec("x.example", 60, Data::Aaaa("2001:db8::1".parse().unwrap()))], ..Message::default() };
    assert_eq!(chain(&q, &Name::new("x.example"), dns::TYPE_A), Ok((vec![], None)));
}

#[test]
fn rfc6891_edns0_asked_with_its_size_and_dropped_for_old_servers() {
    use phai_dns::stub::{edns_of, with_edns, EDNS_SIZE};
    // the OPT record as written: root, type 41, class 1232, TTL 0, no data
    let q = Message { id: 1, flags: 0x0100, questions: vec![dns::Question { name: Name::new("a.example"), qtype: 1, unicast: false }], ..Message::default() }.to_bytes();
    let e = with_edns(&q);
    assert_eq!(&e[10..12], &[0, 1]);
    assert_eq!(&e[q.len()..], &[0, 0, 41, (EDNS_SIZE >> 8) as u8, EDNS_SIZE as u8, 0, 0, 0, 0, 0, 0]);
    let m = dns::parse(&e).unwrap();
    assert_eq!(edns_of(&m), Ok(true));

    // a server that knows EDNS sees it on every question
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s2 = seen.clone();
    let s = server(move |q| {
        s2.lock().unwrap().push(q.additional.iter().any(|r| r.data.rtype() == 41));
        vec![reply(q, 0, vec![rec("a.example", 60, a([192, 0, 2, 3]))])]
    });
    assert_eq!(stub(&s).addresses_of("a.example", dns::TYPE_A, 0).unwrap(), vec![v4([192, 0, 2, 3])]);
    assert_eq!(*seen.lock().unwrap(), vec![true]);

    // an old server: FORMERR without OPT to a question with OPT; asked again without, and answers
    let s = server(|q| {
        if q.additional.iter().any(|r| r.data.rtype() == 41) {
            vec![reply(q, 1, vec![])]
        } else {
            vec![reply(q, 0, vec![rec("old.example", 60, a([192, 0, 2, 4]))])]
        }
    });
    assert_eq!(stub(&s).addresses_of("old.example", dns::TYPE_A, 0).unwrap(), vec![v4([192, 0, 2, 4])]);
    assert_eq!(s.asked.load(Ordering::SeqCst), 2);

    // BADVERS (extended RCODE 1 in the OPT's TTL) and two OPT records are failures, not answers
    let opt = |ttl| Record { name: Name(vec![]), flush: false, ttl, data: Data::Other(41, vec![]) };
    for extra in [vec![opt(1 << 24)], vec![opt(0), opt(0)]] {
        let s = server(move |q| vec![Message { id: q.id, flags: 0x8180, questions: q.questions.clone(), answers: vec![rec("x.example", 60, a([6, 6, 6, 6]))], additional: extra.clone(), ..Message::default() }.to_bytes()]);
        assert!(matches!(stub(&s).addresses_of("x.example", dns::TYPE_A, 0), Err(Problem::NoAnswer(_))));
    }
}

#[test]
fn ipv6_servers_and_their_zones() {
    use phai_dns::stub::nameserver_addrs;
    let index = |n: &str| (n == "eth0").then_some(2);
    let got = nameserver_addrs("nameserver 192.0.2.53\nnameserver fe80::1%eth0\nnameserver fe80::2%7\nnameserver fe80::3%nope\nnameserver 2001:db8::53\n", &index);
    let want: Vec<SocketAddr> = vec!["192.0.2.53:53".parse().unwrap(), "[fe80::1%2]:53".parse().unwrap(), "[fe80::2%7]:53".parse().unwrap()];
    assert_eq!(got, want, "a zone naming no interface leaves that server out; at most three");
    // a server on IPv6 loopback answers the stub (IPv6 sockets, the same checks)
    let Ok(udp) = UdpSocket::bind("[::1]:0") else { return }; // no IPv6 on this machine
    let at = udp.local_addr().unwrap();
    thread::spawn(move || {
        let mut buf = [0u8; 2048];
        while let Ok((n, from)) = udp.recv_from(&mut buf) {
            let Ok(q) = dns::parse(&buf[..n]) else { continue };
            let _ = udp.send_to(&reply(&q, 0, vec![rec("six.example", 60, Data::Aaaa("2001:db8::6".parse().unwrap()))]), from);
        }
    });
    let mut st = Stub::at(vec![at]);
    st.wait = Duration::from_secs(2);
    assert_eq!(st.addresses_of("six.example", dns::TYPE_AAAA, 0).unwrap(), vec!["2001:db8::6".parse::<IpAddr>().unwrap()]);
}
