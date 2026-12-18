use super::*;

const SRV: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 10);
const PC: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 100);
const LAN: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 55);
const T: u64 = 1_800_000_000;

fn zone() -> Zone {
    let hosts = vec![("noi-pc".to_string(), PC), ("printer".to_string(), Ipv4Addr::new(192, 168, 1, 20))];
    Zone::new("home.arpa", ("phai-server", SRV), &hosts, &[(Ipv4Addr::new(192, 168, 1, 0), 24)])
}

/// A query laid out by hand (RFC 1035 4.1.1, 4.1.2): id, RD, one question; with an EDNS OPT
/// record (RFC 6891 6.1.2) when `edns` is given (size, DO).
fn query(name: &str, qtype: u16, id: u16, edns: Option<(u16, bool)>) -> Vec<u8> {
    let mut b = id.to_be_bytes().to_vec();
    b.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, if edns.is_some() { 1 } else { 0 }]);
    for l in name.split('.') {
        b.push(l.len() as u8);
        b.extend_from_slice(l.as_bytes());
    }
    b.push(0);
    b.extend_from_slice(&qtype.to_be_bytes());
    b.extend_from_slice(&[0, 1]);
    if let Some((size, d)) = edns {
        b.extend_from_slice(&[0, 0, 41]);
        b.extend_from_slice(&size.to_be_bytes());
        b.extend_from_slice(&[0, 0, if d { 0x80 } else { 0 }, 0, 0, 0]);
    }
    b
}

fn rcode(b: &[u8]) -> u16 {
    (b[3] & 0x0F) as u16
}

fn counts(b: &[u8]) -> [u16; 4] {
    [u16::from_be_bytes([b[4], b[5]]), u16::from_be_bytes([b[6], b[7]]), u16::from_be_bytes([b[8], b[9]]), u16::from_be_bytes([b[10], b[11]])]
}

fn reply(o: Outcome) -> Vec<u8> {
    match o {
        Outcome::Reply(b) => b,
        other => panic!("{other:?}"),
    }
}

fn ask(name: &str, qtype: u16) -> Vec<u8> {
    reply(handle(&query(name, qtype, 0x4242, None), LAN, &zone(), &mut Cache::new(10), T))
}

#[test]
fn the_settings_file() {
    let s = Settings::parse("domain = Office.Lan\nforward = 1.1.1.1 8.8.8.8\nhost = nas 192.168.1.30\nhost = cam-1 192.168.1.31\n", "home.arpa").unwrap();
    assert_eq!(s.domain, "office.lan");
    assert_eq!(s.forward, vec![Ipv4Addr::new(1, 1, 1, 1), Ipv4Addr::new(8, 8, 8, 8)]);
    assert_eq!(s.hosts.len(), 2);
    assert_eq!(Settings::parse(&s.to_text(), "x").unwrap(), s);
    let p = Settings::parse("domain = ไผ่.lan\nforward = a.b\nhost = -x 1.2.3.4\ncolour = red\n", "home.arpa").unwrap_err();
    assert_eq!(p.iter().map(|p| p.line).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
    assert_eq!(Settings::parse("", "home.arpa").unwrap().domain, "home.arpa");
    // never itself, never loopback
    let r = "# x\nnameserver 127.0.0.1\nnameserver 192.168.1.10\nnameserver 192.168.1.1\nnameserver 1.1.1.1\nsearch home.arpa\n";
    assert_eq!(upstreams(r, &[SRV]), vec![Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::new(1, 1, 1, 1)]);
}

#[test]
fn the_office_s_names_are_answered_here() {
    // a full name, its letters as the client wrote them, AA and RA set, RD copied
    let b = ask("Noi-PC.home.arpa", TYPE_A);
    assert_eq!((rcode(&b), counts(&b)), (0, [1, 1, 0, 0]));
    assert_eq!(&b[0..2], &[0x42, 0x42]);
    assert_eq!(b[2] & 0x85, 0x85, "QR, AA, RD");
    assert_eq!(b[3] & 0x80, 0x80, "RA");
    let m = phai_discover::dns::parse(&b).unwrap();
    assert_eq!(m.questions[0].name.to_text(), "Noi-PC.home.arpa");
    assert_eq!((m.answers[0].ttl, m.answers[0].data.clone()), (LOCAL_TTL, Data::A(PC)));
    // a bare name, as Windows asks first
    let m = phai_discover::dns::parse(&ask("printer", TYPE_A)).unwrap();
    assert_eq!(m.answers[0].data, Data::A(Ipv4Addr::new(192, 168, 1, 20)));
    // the server itself
    assert_eq!(phai_discover::dns::parse(&ask("phai-server.home.arpa", TYPE_A)).unwrap().answers[0].data, Data::A(SRV));
    // a name of the office nobody has: NXDOMAIN with the SOA (RFC 2308 3)
    let b = ask("nobody.home.arpa", TYPE_A);
    assert_eq!((rcode(&b), counts(&b)), (RCODE_NXDOMAIN, [1, 0, 1, 0]));
    // a name that is there, of a type that is not: NOERROR, no answer, the SOA (NODATA, RFC 2308 2.2)
    let b = ask("noi-pc.home.arpa", 28);
    assert_eq!((rcode(&b), counts(&b)), (0, [1, 0, 1, 0]));
    // the zone's own SOA and NS
    let b = ask("home.arpa", 6);
    assert_eq!((rcode(&b), counts(&b)), (0, [1, 1, 0, 0]));
    let m = phai_discover::dns::parse(&b).unwrap();
    let Data::Other(6, soa) = &m.answers[0].data else { panic!() };
    assert!(soa.starts_with(b"\x0bphai-server\x04home\x04arpa\x00\x0ahostmaster\x04home\x04arpa\x00"));
    let m = phai_discover::dns::parse(&ask("home.arpa", 2)).unwrap();
    assert_eq!(m.answers[0].data, Data::Other(2, b"\x0bphai-server\x04home\x04arpa\x00".to_vec()));
}

#[test]
fn reverse_names_and_names_that_never_leave() {
    let m = phai_discover::dns::parse(&ask("100.1.168.192.in-addr.arpa", TYPE_PTR)).unwrap();
    assert_eq!(m.answers[0].data, Data::Ptr(Name::new("noi-pc.home.arpa")));
    // our network, nobody there; another private network: answered here, NXDOMAIN (RFC 6303)
    assert_eq!(rcode(&ask("99.1.168.192.in-addr.arpa", TYPE_PTR)), RCODE_NXDOMAIN);
    assert_eq!(rcode(&ask("5.0.0.10.in-addr.arpa", TYPE_PTR)), RCODE_NXDOMAIN);
    // mDNS's names and home.arpa (when the office uses another domain)
    assert_eq!(rcode(&ask("phai.local", TYPE_A)), RCODE_NXDOMAIN);
    let z = Zone::new("office.lan", ("phai-server", SRV), &[], &[(Ipv4Addr::new(192, 168, 1, 0), 24)]);
    let b = reply(handle(&query("x.home.arpa", TYPE_A, 1, None), LAN, &z, &mut Cache::new(10), T));
    assert_eq!(rcode(&b), RCODE_NXDOMAIN);
    // a public reverse name and an internet name: to be asked elsewhere
    let mut c = Cache::new(10);
    assert!(matches!(handle(&query("8.8.8.8.in-addr.arpa", TYPE_PTR, 1, None), LAN, &zone(), &mut c, T), Outcome::Forward(_)));
    assert!(matches!(handle(&query("example.com", TYPE_A, 1, None), LAN, &zone(), &mut c, T), Outcome::Forward(_)));
    // a bare name that is not ours goes out too (it may be a top-level name)
    assert!(matches!(handle(&query("com", 2, 1, None), LAN, &zone(), &mut c, T), Outcome::Forward(_)));
}

#[test]
fn odd_and_unwelcome_queries() {
    let z = zone();
    let mut c = Cache::new(10);
    // from the internet: refused, so this is never an open resolver
    let b = reply(handle(&query("example.com", TYPE_A, 7, None), Ipv4Addr::new(203, 0, 113, 9), &z, &mut c, T));
    assert_eq!((rcode(&b), counts(&b)), (RCODE_REFUSED, [0, 0, 0, 0]));
    // this server itself is answered
    assert!(matches!(handle(&query("example.com", TYPE_A, 7, None), Ipv4Addr::LOCALHOST, &z, &mut c, T), Outcome::Forward(_)));
    // a response sent to us, and bytes too short: nothing
    let mut r = query("example.com", TYPE_A, 7, None);
    r[2] |= 0x80;
    assert_eq!(handle(&r, LAN, &z, &mut c, T), Outcome::Drop);
    assert_eq!(handle(&[1, 2, 3], LAN, &z, &mut c, T), Outcome::Drop);
    // opcode 2 (STATUS): NOTIMP; class CH: REFUSED; two questions: FORMERR
    let mut s = query("example.com", TYPE_A, 7, None);
    s[2] |= 0x10;
    assert_eq!(rcode(&reply(handle(&s, LAN, &z, &mut c, T))), RCODE_NOTIMP);
    let mut ch = query("version.bind", 16, 7, None);
    let n = ch.len();
    ch[n - 1] = 3;
    assert_eq!(rcode(&reply(handle(&ch, LAN, &z, &mut c, T))), RCODE_REFUSED);
    let mut two = query("example.com", TYPE_A, 7, None);
    two[5] = 2;
    assert_eq!(rcode(&reply(handle(&two, LAN, &z, &mut c, T))), RCODE_FORMERR);
}

/// An answer from elsewhere, laid out by hand: www.example.com CNAME example.com (its data a
/// pointer back to the question), example.com A 93.184.215.14, then an OPT record.
fn upstream_answer(id: u16, ttl_cname: u32, ttl_a: u32) -> Vec<u8> {
    let mut b = id.to_be_bytes().to_vec();
    b.extend_from_slice(&[0x81, 0x80, 0, 1, 0, 2, 0, 0, 0, 1]);
    b.extend_from_slice(b"\x03www\x07example\x03com\x00\x00\x01\x00\x01"); // 12..33
    b.extend_from_slice(&[0xC0, 12, 0, 5, 0, 1]);
    b.extend_from_slice(&ttl_cname.to_be_bytes());
    b.extend_from_slice(&[0, 2, 0xC0, 16]); // CNAME data: a pointer to "example.com" at 16
    b.extend_from_slice(&[0xC0, 16, 0, 1, 0, 1]);
    b.extend_from_slice(&ttl_a.to_be_bytes());
    b.extend_from_slice(&[0, 4, 93, 184, 215, 14]);
    b.extend_from_slice(&[0, 0, 41, 0x04, 0xD0, 0, 0, 0, 0, 0, 0]);
    b
}

#[test]
fn answers_from_elsewhere_pass_as_their_bytes_and_are_kept() {
    let z = zone();
    let mut c = Cache::new(100);
    let q = query("WWW.example.COM", TYPE_A, 0x1111, Some((1232, true)));
    let Outcome::Forward(key) = handle(&q, LAN, &z, &mut c, T) else { panic!() };
    assert_eq!(key, Key { name: "www.example.com".into(), qtype: 1, class: 1, edns: true, dnssec: true });
    // the query goes out under a new id; the answer must match it
    let up = upstream_query(&q, 0xBEEF);
    assert_eq!((&up[0..2], &up[2..]), (&[0xBE, 0xEF][..], &q[2..]));
    let ans = upstream_answer(0xBEEF, 300, 120);
    assert!(accept(&ans, 0xBEEF, &up), "the letters may differ");
    assert!(!accept(&ans, 0xBEEE, &up), "another id");
    assert!(!accept(&upstream_query(&q, 0xBEEF), 0xBEEF, &up), "not a response");
    assert!(!accept(&upstream_answer(0xBEEF, 1, 1), 0xBEEF, &upstream_query(&query("other.com", TYPE_A, 1, None), 0xBEEF)), "another question");
    // to the client: its id and its letters, every other byte as it came (the CNAME's pointer kept)
    let out = for_client(&ans, &q, udp_limit(&q));
    assert_eq!(&out[0..2], &[0x11, 0x11]);
    assert_eq!(&out[12..33], &q[12..33]);
    assert_eq!(&out[33..], &ans[33..]);
    // kept for the shortest TTL; ten seconds on, the TTLs are ten less and nothing else changed
    c.put(key.clone(), &ans, T);
    let Outcome::Reply(again) = handle(&query("www.example.com", TYPE_A, 0x2222, Some((1232, true))), LAN, &z, &mut c, T + 10) else { panic!() };
    assert_eq!(&again[0..2], &[0x22, 0x22]);
    let places = ttl_places(&again).unwrap();
    let ttls: Vec<u32> = places.iter().map(|&a| u32::from_be_bytes(again[a..a + 4].try_into().unwrap())).collect();
    assert_eq!(ttls, vec![290, 110]);
    let n = again.len();
    assert_eq!(&again[n - 11..], &ans[n - 11..], "the OPT record's flags are not a TTL");
    // without EDNS (or without DO) the same name is another key: asked again
    assert!(matches!(handle(&query("www.example.com", TYPE_A, 3, None), LAN, &z, &mut c, T + 10), Outcome::Forward(_)));
    // after 120 s it has ended
    assert!(matches!(handle(&q, LAN, &z, &mut c, T + 121), Outcome::Forward(_)));
    assert!(c.is_empty());
}

#[test]
fn what_is_kept_and_for_how_long() {
    let key = |n: &str| Key { name: n.into(), qtype: 1, class: 1, edns: false, dnssec: false };
    let mut c = Cache::new(3);
    // truncated, SERVFAIL, TTL 0: not kept
    let mut tc = upstream_answer(1, 300, 300);
    tc[2] |= 0x02;
    c.put(key("tc"), &tc, T);
    let mut sf = upstream_answer(1, 300, 300);
    sf[3] = 0x82;
    c.put(key("sf"), &sf, T);
    c.put(key("zero"), &upstream_answer(1, 0, 300), T);
    assert!(c.is_empty());
    // a TTL over an hour is kept an hour
    c.put(key("long"), &upstream_answer(1, 86400, 86400), T);
    assert!(c.get(&key("long"), T + 3599).is_some());
    assert!(c.get(&key("long"), T + 3600).is_none());
    // NXDOMAIN with no records: a minute
    let mut nx = vec![0, 1, 0x81, 0x83, 0, 1, 0, 0, 0, 0, 0, 0];
    nx.extend_from_slice(b"\x02no\x03com\x00\x00\x01\x00\x01");
    c.put(key("nx"), &nx, T);
    assert!(c.get(&key("nx"), T + 59).is_some() && c.get(&key("nx"), T + 60).is_none());
    // full: the soonest to end leaves first
    c.put(key("a"), &upstream_answer(1, 100, 100), T);
    c.put(key("b"), &upstream_answer(1, 50, 50), T);
    c.put(key("c"), &upstream_answer(1, 200, 200), T);
    c.put(key("d"), &upstream_answer(1, 300, 300), T);
    assert_eq!(c.len(), 3);
    assert!(c.get(&key("b"), T).is_none(), "b ended soonest");
    assert!(c.get(&key("a"), T).is_some() && c.get(&key("d"), T).is_some());
    // thousands of names never pass the bound
    let mut big = Cache::new(CACHE_MAX);
    for i in 0..(CACHE_MAX + 2000) {
        big.put(key(&format!("n{i}")), &upstream_answer(1, 60 + i as u32, 60 + i as u32), T);
    }
    assert_eq!(big.len(), CACHE_MAX);
}

#[test]
fn too_big_for_udp_asks_again_over_tcp() {
    let q = query("big.example.com", 16, 9, None);
    let mut resp = q.clone();
    resp[2] |= 0x80;
    resp.resize(700, 0);
    // over 512 with no EDNS: header and question, TC, no records
    let t = for_client(&resp, &q, udp_limit(&q));
    assert_eq!(t.len(), q.len());
    assert_eq!((t[2] & 0x02, counts(&t)), (0x02, [1, 0, 0, 0]));
    // with EDNS 1232: whole; over TCP: whole
    let q2 = query("big.example.com", 16, 9, Some((1232, false)));
    assert_eq!(udp_limit(&q2), 1232);
    assert_eq!(udp_limit(&query("x.com", 1, 1, Some((100, false)))), 512, "never below 512");
    assert_eq!(udp_limit(&query("x.com", 1, 1, Some((65000, false)))), 4096, "never above 4096");
    assert_eq!(for_client(&resp, &q, usize::MAX).len(), 700);
    // SERVFAIL keeps the question
    let s = servfail(&q);
    assert_eq!((rcode(&s), counts(&s), &s[12..]), (RCODE_SERVFAIL, [1, 0, 0, 0], &q[12..]));
}

#[test]
fn many_names_stay_quick() {
    let hosts: Vec<(String, Ipv4Addr)> = (0..60_000u32).map(|i| (format!("pc{i}"), Ipv4Addr::from(0x0A00_0000 + i))).collect();
    let z = Zone::new("home.arpa", ("phai-server", SRV), &hosts, &[(Ipv4Addr::new(10, 0, 0, 0), 8)]);
    assert_eq!(z.names(), 60_001);
    let start = std::time::Instant::now();
    let mut c = Cache::new(10);
    for i in (0..60_000u32).step_by(7) {
        let b = reply(handle(&query(&format!("pc{i}.home.arpa"), TYPE_A, 1, None), Ipv4Addr::new(10, 1, 2, 3), &z, &mut c, T));
        assert_eq!(counts(&b)[1], 1);
    }
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

#[test]
fn a_server_on_two_networks_is_found_on_each() {
    let lan = (Ipv4Addr::new(192, 168, 50, 1), 24);
    let up = (Ipv4Addr::new(10, 0, 2, 15), 24);
    let nets = [(Ipv4Addr::new(192, 168, 50, 0), 24), (Ipv4Addr::new(10, 0, 2, 0), 24)];
    let z = Zone::new("home.arpa", ("office-srv", up.0), &[], &nets).with_own(&[up, lan, (Ipv4Addr::LOCALHOST, 8)]);
    let a = |from: Ipv4Addr| -> Vec<Data> {
        let b = reply(handle(&query("office-srv.home.arpa", TYPE_A, 1, None), from, &z, &mut Cache::new(1), T));
        phai_discover::dns::parse(&b).unwrap().answers.into_iter().map(|r| r.data).collect()
    };
    assert_eq!(a(Ipv4Addr::new(192, 168, 50, 100)), vec![Data::A(lan.0)], "the LAN's machines get the LAN's address");
    assert_eq!(a(Ipv4Addr::new(10, 0, 2, 9)), vec![Data::A(up.0)]);
    assert_eq!(a(Ipv4Addr::LOCALHOST), vec![Data::A(up.0), Data::A(lan.0)], "itself: all of them, loopback left out");
    // each address's reverse name is the server's; asked for another type: NODATA, not NXDOMAIN
    let m = phai_discover::dns::parse(&reply(handle(&query("1.50.168.192.in-addr.arpa", TYPE_PTR, 1, None), lan.0, &z, &mut Cache::new(1), T))).unwrap();
    assert_eq!(m.answers[0].data, Data::Ptr(Name::new("office-srv.home.arpa")));
    let b = reply(handle(&query("1.50.168.192.in-addr.arpa", TYPE_A, 1, None), lan.0, &z, &mut Cache::new(1), T));
    assert_eq!((rcode(&b), counts(&b)), (0, [1, 0, 1, 0]));
}

#[test]
fn the_web_roles_sites_are_this_server() {
    let lan = (Ipv4Addr::new(192, 168, 50, 1), 24);
    let up = (Ipv4Addr::new(10, 0, 2, 15), 24);
    let nets = [(Ipv4Addr::new(192, 168, 50, 0), 24), (Ipv4Addr::new(10, 0, 2, 0), 24)];
    let hosts = [("nas".to_string(), Ipv4Addr::new(192, 168, 50, 30))];
    // `nas` is a machine already: it stays that machine's; a bad label is left out
    let web = ["intranet".to_string(), "ERP".to_string(), "nas".to_string(), "not_a_label".to_string(), "intranet".to_string()];
    let z = Zone::new("home.arpa", ("office-srv", up.0), &hosts, &nets).with_own(&[up, lan]).with_aliases(&web);
    assert_eq!(z.names(), 4, "office-srv, nas, intranet, erp");
    let a = |name: &str, from: Ipv4Addr| -> Vec<Data> {
        let b = reply(handle(&query(name, TYPE_A, 1, None), from, &z, &mut Cache::new(1), T));
        phai_discover::dns::parse(&b).unwrap().answers.into_iter().map(|r| r.data).collect()
    };
    let pc = Ipv4Addr::new(192, 168, 50, 100);
    assert_eq!(a("intranet.home.arpa", pc), vec![Data::A(lan.0)], "the server's address on the asker's network");
    assert_eq!(a("erp.home.arpa", Ipv4Addr::new(10, 0, 2, 9)), vec![Data::A(up.0)]);
    assert_eq!(a("nas.home.arpa", pc), vec![Data::A(hosts[0].1)]);
    assert_eq!(a("wiki.home.arpa", pc), vec![]);
}

/// The mail role on: the domain's MX is this server and `mail` is it; off: no MX, and no `mail`.
#[test]
fn the_mail_roles_mx() {
    let srv = (Ipv4Addr::new(192, 168, 50, 1), 24);
    let nets = [(Ipv4Addr::new(192, 168, 50, 0), 24)];
    let pc = Ipv4Addr::new(192, 168, 50, 100);
    let ask_in = |z: &Zone, name: &str, qtype: u16| phai_discover::dns::parse(&reply(handle(&query(name, qtype, 1, None), pc, z, &mut Cache::new(1), T))).unwrap();
    let off = Zone::new("home.arpa", ("office-srv", srv.0), &[], &nets).with_own(&[srv]).with_mail(false);
    let m = ask_in(&off, "home.arpa", phai_discover::dns::TYPE_MX);
    assert!(m.answers.is_empty() && m.authority.len() == 1, "no MX: NODATA with the SOA");
    assert!(ask_in(&off, "mail.home.arpa", TYPE_A).answers.is_empty());
    let on = Zone::new("home.arpa", ("office-srv", srv.0), &[], &nets).with_own(&[srv]).with_mail(true);
    let m = ask_in(&on, "HOME.arpa", phai_discover::dns::TYPE_MX);
    assert_eq!(m.answers.len(), 1);
    assert_eq!(m.answers[0].data, Data::Mx { preference: 10, exchange: Name::new("office-srv.home.arpa") });
    assert_eq!(ask_in(&on, "home.arpa", 255).answers.len(), 1, "ANY gives the MX");
    assert_eq!(ask_in(&on, "home.arpa", 6).answers.len(), 1, "the SOA still");
    assert_eq!(ask_in(&on, "mail.home.arpa", TYPE_A).answers[0].data, Data::A(srv.0));
    // a machine named mail stays that machine
    let hosts = [("mail".to_string(), Ipv4Addr::new(192, 168, 50, 25))];
    let z = Zone::new("home.arpa", ("office-srv", srv.0), &hosts, &nets).with_own(&[srv]).with_mail(true);
    assert_eq!(ask_in(&z, "mail.home.arpa", TYPE_A).answers[0].data, Data::A(hosts[0].1));
}

/// The mail role's DKIM keys answered as TXT (ม5): the text in pieces of 255, only under the
/// office's domain, only while the role is on.
#[test]
fn the_mail_roles_dkim_records() {
    let srv = (Ipv4Addr::new(192, 168, 50, 1), 24);
    let nets = [(Ipv4Addr::new(192, 168, 50, 0), 24)];
    let pc = Ipv4Addr::new(192, 168, 50, 100);
    let ask_in = |z: &Zone, name: &str, qtype: u16| phai_discover::dns::parse(&reply(handle(&query(name, qtype, 1, None), pc, z, &mut Cache::new(1), T))).unwrap();
    let key = format!("v=DKIM1; k=rsa; p={}", "A".repeat(392));
    let file = format!("# made by phai-mail-server\nphai._domainkey.home.arpa TXT {key}\nphai._domainkey.elsewhere.example TXT v=DKIM1; p=B\nbroken\n");
    let on = Zone::new("home.arpa", ("office-srv", srv.0), &[], &nets).with_own(&[srv]).with_mail(true).with_dkim(&file);
    let m = ask_in(&on, "phai._domainkey.home.arpa", phai_discover::dns::TYPE_TXT);
    let Data::Txt(parts) = &m.answers[0].data else { panic!("{m:?}") };
    assert_eq!(parts.iter().map(|p| p.len()).collect::<Vec<_>>(), [255, key.len() - 255]);
    assert_eq!(parts.concat(), key.as_bytes());
    assert_eq!(ask_in(&on, "phai._domainkey.home.arpa", TYPE_A).answers.len(), 0, "the name is there: NODATA");
    assert_eq!(ask_in(&on, "other._domainkey.home.arpa", phai_discover::dns::TYPE_TXT).flags & 0xf, 3, "another selector: NXDOMAIN");
    let off = Zone::new("home.arpa", ("office-srv", srv.0), &[], &nets).with_own(&[srv]).with_mail(false).with_dkim(&file);
    assert_eq!(ask_in(&off, "phai._domainkey.home.arpa", phai_discover::dns::TYPE_TXT).flags & 0xf, 3, "the role off: none");
}

#[test]
fn an_answer_whose_name_points_into_a_ttl_is_not_kept() {
    // two A records for x.example; the second's name is a pointer to the first record's TTL bytes
    // (offset 12 + 15 question + 2 name + 4 type and class = 33), which read as a label "\x00\x01\x2c"...
    let mut b = vec![0, 7, 0x81, 0x80, 0, 1, 0, 2, 0, 0, 0, 0];
    b.extend_from_slice(b"\x01x\x07example\x00\x00\x01\x00\x01");
    // first: name pointer to the question's name, A, IN, TTL 0 0 1 44 ... read as labels: len 0 ends it
    b.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1, 1, b'a', 0, 44, 0, 4, 192, 0, 2, 1]);
    // second: its name is a pointer to the TTL (offset 33): label "a" then root
    b.extend_from_slice(&[0xC0, 33, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 192, 0, 2, 2]);
    let m = phai_discover::dns::parse(&b).expect("it reads as it came");
    assert_eq!(m.answers[1].name.to_text(), "a");
    let key = Key { name: "x.example".into(), qtype: 1, class: 1, edns: false, dnssec: false };
    let mut c = Cache::new(10);
    c.put(key.clone(), &b, 100);
    assert!(c.get(&key, 101).is_none(), "not kept: lowering the TTL would change a name");
    // the same answer without the pointer into a TTL is kept
    let mut ok = b.clone();
    ok[12 + 15 + 16 + 1] = 12;
    c.put(key.clone(), &ok, 100);
    assert!(c.get(&key, 101).is_some());
}
