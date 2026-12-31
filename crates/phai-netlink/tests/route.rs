//! The kernel side on the model stack: the format's edges, errors, permissions, dumps split to the reader's
//! buffer, DONE, DUMP_INTR, EBUSY, overflow, requests shaped as busybox's `ip` sends them.

mod common;
use common::*;
use phai_netlink::client::*;
use phai_netlink::route::*;
use phai_netlink::*;

fn msg(kind: u16, flags: u16, seq: u32, body: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.begin(kind, flags | NLM_F_REQUEST, seq, 0);
    w.push(body);
    w.into_bytes()
}

fn ifaddrmsg(family: u8, prefix: u8, index: u32) -> Vec<u8> {
    let mut b = vec![family, prefix, 0, 0];
    b.extend_from_slice(&index.to_ne_bytes());
    b
}

fn errors(out: &[(Header, Vec<u8>)]) -> Vec<(u32, i32)> {
    out.iter().filter(|(h, _)| h.kind == NLMSG_ERROR).map(|(h, p)| (h.seq, errno_of(p))).collect()
}

#[test]
fn lengths_are_distrusted() {
    let mut m = Model::new();
    let mut s = Socket::new(5);
    // nlmsg_len smaller than a header.
    let mut b = client::link_up(1, 2);
    b[0..4].copy_from_slice(&8u32.to_ne_bytes());
    s.send(&mut m, &b, true);
    assert_eq!(drain(&mut s, &m), vec![], "in silence, as Linux");
    // nlmsg_len past the buffer.
    let mut b = client::link_up(2, 2);
    b[0..4].copy_from_slice(&1000u32.to_ne_bytes());
    s.send(&mut m, &b, true);
    assert_eq!(drain(&mut s, &m), vec![]);
    assert_eq!(m.links[1].flags & 1, 0, "nothing was done");
    // A good message, then a broken one: the first is done, the walk stops at the second.
    let mut b = client::link_up(3, 2);
    let mut bad = client::link_up(4, 3);
    bad[0..4].copy_from_slice(&u32::MAX.to_ne_bytes());
    b.extend_from_slice(&bad);
    b.extend_from_slice(&client::link_up(5, 3));
    s.send(&mut m, &b, true);
    assert_eq!(errors(&drain(&mut s, &m)), vec![(3, 0)]);
    assert_eq!((m.links[1].flags & 1, m.links[2].flags & 1), (1, 0));
    // Fewer than 16 bytes after a whole message are padding.
    let mut b = client::link_up(6, 3);
    b.extend_from_slice(&[0; 12]);
    s.send(&mut m, &b, true);
    assert_eq!(errors(&drain(&mut s, &m)), vec![(6, 0)]);
    // An attribute of length 0, or past its area, or nested 9 deep.
    let mut body = ifaddrmsg(AF_INET, 24, 2);
    body.extend_from_slice(&[0, 0, 2, 0]);
    s.send(&mut m, &msg(RTM_NEWADDR, NLM_F_ACK | NLM_F_CREATE, 7, &body), true);
    let mut body = ifaddrmsg(AF_INET, 24, 2);
    body.extend_from_slice(&[40, 0, 2, 0, 1, 2, 3, 4]);
    s.send(&mut m, &msg(RTM_NEWADDR, NLM_F_ACK | NLM_F_CREATE, 8, &body), true);
    let mut inner = vec![];
    push_attr(&mut inner, IFA_LOCAL, &[10, 0, 0, 1]);
    for _ in 0..9 {
        let mut outer = vec![];
        push_attr(&mut outer, 100 | NLA_F_NESTED, &inner);
        inner = outer;
    }
    let mut body = ifaddrmsg(AF_INET, 24, 2);
    body.extend_from_slice(&inner);
    s.send(&mut m, &msg(RTM_NEWADDR, NLM_F_ACK | NLM_F_CREATE, 9, &body), true);
    assert_eq!(errors(&drain(&mut s, &m)), vec![(7, EINVAL), (8, EINVAL), (9, EINVAL)]);
    assert!(m.addrs.is_empty());
    // Nested 8 deep is fine (the unknown attribute is passed over).
    let mut inner = vec![];
    for _ in 0..8 {
        let mut outer = vec![];
        push_attr(&mut outer, 100 | NLA_F_NESTED, &inner);
        inner = outer;
    }
    assert_eq!(check_attrs(&inner), Ok(()));
}

#[test]
fn what_is_not_asked_and_what_is_not_known() {
    let mut m = Model::new();
    let mut s = Socket::new(5);
    s.send(&mut m, &msg(NLMSG_NOOP, NLM_F_ACK, 1, &[]), true);
    let mut b = client::link_up(2, 2);
    b[6..8].copy_from_slice(&NLM_F_ACK.to_ne_bytes()); // no NLM_F_REQUEST
    s.send(&mut m, &b, true);
    s.send(&mut m, &msg(RTM_DELLINK, NLM_F_ACK, 3, &[0; 16]), true);
    s.send(&mut m, &msg(80, NLM_F_ACK, 4, &[]), true);
    s.send(&mut m, &msg(RTM_GETADDR, NLM_F_ACK, 5, &ifaddrmsg(AF_INET, 0, 2)), true);
    s.send(&mut m, &msg(RTM_NEWADDR, NLM_F_ACK, 6, &[2, 24]), true);
    s.send(&mut m, &msg(RTM_NEWADDR, NLM_F_ACK, 7, &ifaddrmsg(7, 24, 2)), true);
    s.send(&mut m, &msg(RTM_NEWADDR, NLM_F_ACK, 8, &ifaddrmsg(AF_INET, 33, 2)), true);
    s.send(&mut m, &msg(RTM_NEWADDR, NLM_F_ACK | NLM_F_CREATE, 9, &ifaddrmsg(AF_INET, 24, 2)), true);
    assert_eq!(
        errors(&drain(&mut s, &m)),
        vec![(1, 0), (3, EOPNOTSUPP), (4, EOPNOTSUPP), (5, EOPNOTSUPP), (6, EINVAL), (7, EAFNOSUPPORT), (8, EINVAL), (9, EINVAL)]
    );
}

/// What tools/netlo asks in its `routing`, one send each, and what Linux 6.18 answered (tools/netlo/expected.txt).
#[test]
fn what_is_no_message_as_on_linux() {
    let mut m = Model::new();
    let mut s = Socket::new(5);
    let (mut short, mut long) = (client::link_up(4, 7777), client::link_up(5, 7777));
    short[0] = 8;
    long[0] = 200;
    let asked = [
        (short, vec![]),
        (long, vec![]),
        (vec![1, 2, 3], vec![]),
        // No interface named: not one that is not there.
        (client::request(RTM_GETLINK, 0, 6, vec![0; 16]), vec![(6, EINVAL)]),
        (client::request(RTM_SETLINK, 5, 10, vec![0; 16]), vec![(10, EINVAL)]),
        (client::request(RTM_NEWLINK, 5, 11, vec![0; 16]), vec![(11, ENODEV)]),
        (client::request(999, 5, 7, vec![0; 16]), vec![(7, EOPNOTSUPP)]),
        (client::request(RTM_SETLINK, 5, 8, vec![0; 3]), vec![(8, EINVAL)]),
        (client::request(NLMSG_DONE, 5, 9, vec![]), vec![(9, 0)]),
    ];
    for (i, (ask, answers)) in asked.into_iter().enumerate() {
        assert_eq!(s.send(&mut m, &ask, true), ask.len());
        assert_eq!(errors(&drain(&mut s, &m)), answers, "message {i}");
    }
}

#[test]
fn an_error_carries_the_requests_header() {
    let mut m = Model::new();
    let mut s = Socket::new(77);
    let b = client::link_up(41, 99);
    s.send(&mut m, &b, true);
    let out = drain(&mut s, &m);
    let (h, p) = &out[0];
    assert_eq!((h.kind, h.flags, h.seq, h.pid), (NLMSG_ERROR, NLM_F_CAPPED, 41, 77));
    let (e, req) = parse_error(p).unwrap();
    assert_eq!(e, -ENODEV);
    assert_eq!(req, Header::parse(&b).unwrap());
}

#[test]
fn addresses_with_lifetimes_and_ipv6() {
    let mut m = Model::new();
    let mut s = Socket::new(5);
    // IFA_CACHEINFO: valid 0, and preferred past valid, are EINVAL; none means forever.
    let ci = |pref: u32, valid: u32, seq: u32| {
        let mut b = ifaddrmsg(AF_INET, 24, 2);
        push_attr(&mut b, IFA_LOCAL, &[10, 0, 0, seq as u8]);
        let mut c = vec![];
        for v in [pref, valid, 0, 0] {
            c.extend_from_slice(&v.to_ne_bytes());
        }
        push_attr(&mut b, IFA_CACHEINFO, &c);
        msg(RTM_NEWADDR, NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL, seq, &b)
    };
    s.send(&mut m, &ci(0, 0, 1), true);
    s.send(&mut m, &ci(100, 50, 2), true);
    s.send(&mut m, &ci(30, 60, 3), true);
    s.send(&mut m, &ci(30, 60, 3), true);
    assert_eq!(errors(&drain(&mut s, &m)), vec![(1, EINVAL), (2, EINVAL), (3, 0), (3, EEXIST)]);
    assert_eq!((m.addrs[0].preferred, m.addrs[0].valid, m.addrs[0].flags & IFA_F_PERMANENT), (30, 60, 0));
    // IPv6, a wrong length, IFA_BROADCAST on IPv6.
    let v6 = [0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    let mut b = ifaddrmsg(AF_INET6, 64, 2);
    push_attr(&mut b, IFA_ADDRESS, &v6);
    s.send(&mut m, &msg(RTM_NEWADDR, NLM_F_ACK | NLM_F_CREATE, 4, &b), true);
    let mut b = ifaddrmsg(AF_INET6, 64, 2);
    push_attr(&mut b, IFA_ADDRESS, &[1, 2, 3, 4]);
    s.send(&mut m, &msg(RTM_NEWADDR, NLM_F_ACK | NLM_F_CREATE, 5, &b), true);
    let mut b = ifaddrmsg(AF_INET6, 64, 2);
    push_attr(&mut b, IFA_ADDRESS, &v6);
    push_attr(&mut b, IFA_BROADCAST, &v6);
    s.send(&mut m, &msg(RTM_NEWADDR, NLM_F_ACK | NLM_F_CREATE, 6, &b), true);
    assert_eq!(errors(&drain(&mut s, &m)), vec![(4, 0), (5, EINVAL), (6, EINVAL)]);
    assert_eq!((m.addrs[1].local, m.addrs[1].flags & IFA_F_PERMANENT), (Ip::V6(v6), IFA_F_PERMANENT));
    // A dump of IPv4 only, then of all, read back with lifetimes and stamps.
    m.addrs[0].created = 12;
    m.addrs[0].updated = 34;
    s.send(&mut m, &client::dump(7, RTM_GETADDR, AF_INET), false);
    let out = drain(&mut s, &m);
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].0.flags, NLM_F_MULTI);
    let a = parse_dumped_address(Message { header: out[0].0, payload: &out[0].1 }).unwrap();
    assert_eq!(a, m.addrs[0]);
    assert_eq!(out[1].0.kind, NLMSG_DONE);
    s.send(&mut m, &client::dump(8, RTM_GETADDR, AF_UNSPEC), false);
    let out = drain(&mut s, &m);
    assert_eq!(out.iter().filter(|(h, _)| h.kind == RTM_NEWADDR).count(), 2);
}

#[test]
fn routes_and_their_errors() {
    let mut m = Model::new();
    let mut s = Socket::new(5);
    let rtmsg = |dst_len: u8, kind: u8| vec![AF_INET, dst_len, 0, 0, 0, RTPROT_BOOT, 0, kind, 0, 0, 0, 0];
    let mut b = rtmsg(24, RTN_UNICAST);
    push_attr(&mut b, RTA_DST, &[10, 1, 2, 3]); // host bits set
    push_attr(&mut b, RTA_OIF, &2u32.to_ne_bytes());
    s.send(&mut m, &msg(RTM_NEWROUTE, NLM_F_ACK | NLM_F_CREATE, 1, &b), true);
    let mut b = rtmsg(24, RTN_UNICAST);
    push_attr(&mut b, RTA_OIF, &2u32.to_ne_bytes()); // no RTA_DST
    s.send(&mut m, &msg(RTM_NEWROUTE, NLM_F_ACK | NLM_F_CREATE, 2, &b), true);
    s.send(&mut m, &msg(RTM_NEWROUTE, NLM_F_ACK | NLM_F_CREATE, 3, &rtmsg(0, RTN_UNICAST)), true); // no way out
    s.send(&mut m, &msg(RTM_NEWROUTE, NLM_F_ACK | NLM_F_CREATE, 4, &rtmsg(0, 6)), true); // blackhole
    let mut b = rtmsg(24, RTN_UNICAST);
    push_attr(&mut b, RTA_DST, &[10, 1, 2, 0]);
    push_attr(&mut b, RTA_GATEWAY, &[192, 168, 1, 1]);
    push_attr(&mut b, RTA_TABLE, &1000u32.to_ne_bytes());
    s.send(&mut m, &msg(RTM_NEWROUTE, NLM_F_ACK | NLM_F_CREATE, 5, &b), true);
    s.send(&mut m, &msg(RTM_NEWROUTE, NLM_F_ACK | NLM_F_CREATE | NLM_F_EXCL, 6, &b), true);
    assert_eq!(errors(&drain(&mut s, &m)), vec![(1, EINVAL), (2, EINVAL), (3, EINVAL), (4, EOPNOTSUPP), (5, 0), (6, EEXIST)]);
    assert_eq!(m.routes[0].table, 1000);
    s.send(&mut m, &client::dump(7, RTM_GETROUTE, AF_INET6), true);
    assert_eq!(drain(&mut s, &m).len(), 1, "only DONE");
    s.send(&mut m, &client::dump(8, RTM_GETROUTE, AF_UNSPEC), true);
    let out = drain(&mut s, &m);
    let r = parse_route(Message { header: out[0].0, payload: &out[0].1 }).unwrap();
    assert_eq!(r, m.routes[0]);
    assert_eq!(out[0].1[4], RT_TABLE_COMPAT, "a table past 255 says COMPAT in rtm_table and the number in RTA_TABLE");
}

#[test]
fn links_by_index_and_by_name() {
    let mut m = Model::new();
    let mut s = Socket::new(5);
    // busybox's `ip link set eth1 up mtu 9000`-like: index 0, IFLA_IFNAME, IFLA_MTU.
    let mut b = vec![0u8; 16];
    b[8..12].copy_from_slice(&IFF_UP.to_ne_bytes());
    b[12..16].copy_from_slice(&IFF_UP.to_ne_bytes());
    push_attr(&mut b, IFLA_IFNAME, b"eth1\0");
    push_attr(&mut b, IFLA_MTU, &9000u32.to_ne_bytes());
    s.send(&mut m, &msg(RTM_NEWLINK, NLM_F_ACK, 1, &b), true);
    // A flag other than IFF_UP: EOPNOTSUPP (promisc).
    let mut b = vec![0u8; 16];
    b[4..8].copy_from_slice(&2i32.to_ne_bytes());
    b[8..12].copy_from_slice(&0x100u32.to_ne_bytes());
    b[12..16].copy_from_slice(&0x100u32.to_ne_bytes());
    s.send(&mut m, &msg(RTM_NEWLINK, NLM_F_ACK, 2, &b), true);
    // change 0xFFFFFFFF with the other flags as they are: only IFF_UP changes.
    let mut b = vec![0u8; 16];
    b[4..8].copy_from_slice(&2i32.to_ne_bytes());
    b[8..12].copy_from_slice(&(m.links[1].flags | IFF_UP).to_ne_bytes());
    b[12..16].copy_from_slice(&u32::MAX.to_ne_bytes());
    s.send(&mut m, &msg(RTM_NEWLINK, NLM_F_ACK, 3, &b), true);
    // Unknown name; a new link (a bridge).
    let mut b = vec![0u8; 16];
    push_attr(&mut b, IFLA_IFNAME, b"br0\0");
    s.send(&mut m, &msg(RTM_NEWLINK, NLM_F_ACK, 4, &b), true);
    let mut b = vec![0u8; 16];
    b[4..8].copy_from_slice(&50i32.to_ne_bytes());
    s.send(&mut m, &msg(RTM_NEWLINK, NLM_F_ACK | NLM_F_CREATE, 5, &b), true);
    assert_eq!(errors(&drain(&mut s, &m)), vec![(1, 0), (2, EOPNOTSUPP), (3, 0), (4, ENODEV), (5, EOPNOTSUPP)]);
    assert_eq!((m.links[2].flags & 1, m.links[2].mtu, m.links[1].flags & 1), (1, 9000, 1));
    // GETLINK of one, with an ACK, by anyone.
    let mut b = vec![0u8; 16];
    b[4..8].copy_from_slice(&3i32.to_ne_bytes());
    s.send(&mut m, &msg(RTM_GETLINK, NLM_F_ACK, 6, &b), false);
    let out = drain(&mut s, &m);
    assert_eq!(out.len(), 2);
    let l = parse_link(Message { header: out[0].0, payload: &out[0].1 }).unwrap();
    assert_eq!(l, m.links[2]);
    assert_eq!(errors(&out), vec![(6, 0)]);
}

#[test]
fn a_dump_is_split_to_the_readers_buffer() {
    let mut m = Model::new();
    for i in 0..5000u32 {
        m.routes.push(Route {
            family: AF_INET,
            dst: Ip::V4([10, (i >> 8) as u8, i as u8, 0]),
            dst_len: 24,
            table: 254,
            protocol: RTPROT_BOOT,
            scope: 0,
            kind: RTN_UNICAST,
            gateway: Some(Ip::V4([192, 168, 1, 1])),
            oif: Some(2),
            priority: i,
            prefsrc: None,
        });
    }
    let mut s = Socket::new(5);
    s.send(&mut m, &client::dump(1, RTM_GETROUTE, AF_UNSPEC), false);
    let (mut got, mut reads, mut done) = (vec![], 0, false);
    while let Ok(r) = s.recv(&m, 4096) {
        reads += 1;
        assert!(!r.truncated && r.bytes.len() <= 4096 && !r.bytes.is_empty());
        for x in Messages::new(&r.bytes) {
            let x = x.unwrap();
            assert!(!done, "nothing after DONE");
            assert_eq!(x.header.flags & NLM_F_DUMP_INTR, 0);
            if x.header.kind == NLMSG_DONE {
                done = true;
            } else {
                got.push(parse_route(x).unwrap());
            }
        }
    }
    assert!(done && reads > 50);
    assert_eq!(got, m.routes);
    assert!(!s.readable());
}

#[test]
fn a_change_during_a_dump_is_marked_and_a_second_dump_is_busy() {
    let mut m = Model::new();
    let mut s = Socket::new(5);
    s.send(&mut m, &client::dump(1, RTM_GETLINK, AF_UNSPEC), false);
    let first = s.recv(&m, 100).unwrap();
    assert!(Messages::new(&first.bytes).all(|x| x.unwrap().header.flags & NLM_F_DUMP_INTR == 0));
    s.send(&mut m, &client::dump(2, RTM_GETADDR, AF_UNSPEC), false);
    s.send(&mut m, &client::link_up(3, 2), true);
    let out = drain(&mut s, &m);
    assert_eq!(errors(&out)[..2], [(2, EBUSY), (3, 0)]);
    let rest: Vec<_> = out.iter().filter(|(h, _)| h.seq == 1).collect();
    assert!(!rest.is_empty());
    assert!(rest.iter().all(|(h, _)| h.flags & NLM_F_DUMP_INTR != 0));
    assert_eq!(rest.last().unwrap().0.kind, NLMSG_DONE);
}

#[test]
fn a_buffer_too_small_truncates_and_a_full_socket_overflows() {
    let mut m = Model::new();
    let mut s = Socket::new(5);
    s.send(&mut m, &client::dump(1, RTM_GETLINK, AF_UNSPEC), false);
    let r = s.recv(&m, 10).unwrap();
    assert!(r.truncated && r.bytes.len() == 10);
    // Answers past MAX_QUEUED are dropped; the next read says ENOBUFS once; the requests were all done.
    let mut b = vec![];
    for i in 0..(MAX_QUEUED as u32 + 10) {
        b.extend_from_slice(&client::link_up(i, if i % 2 == 0 { 2 } else { 3 }));
    }
    let mut s = Socket::new(6);
    assert_eq!(s.send(&mut m, &b, true), b.len());
    assert_eq!(s.recv(&m, 1 << 20), Err(ENOBUFS));
    assert_eq!(drain(&mut s, &m).len(), MAX_QUEUED);
    assert_eq!(s.recv(&m, 1 << 20), Err(EAGAIN));
}

#[test]
fn writer_nests_and_pads() {
    let mut w = Writer::new();
    w.begin(RTM_NEWLINK, 0, 1, 2);
    w.push(&[0; 16]);
    let n = w.nest_begin(26);
    w.attr(1, &[1, 2, 3]);
    w.nest_end(n);
    let b = w.into_bytes();
    assert_eq!(b.len() % 4, 0);
    let x = Messages::new(&b).next().unwrap().unwrap();
    assert_eq!(x.header.len as usize, b.len());
    let a = Attrs::new(&x.payload[16..]).next().unwrap().unwrap();
    assert!(a.nested && a.kind == 26);
    let inner = a.attrs().next().unwrap().unwrap();
    assert_eq!(inner.data, &[1, 2, 3]);
    assert_eq!(check_attrs(&x.payload[16..]), Ok(()));
    assert!(!push_attr(&mut vec![], 1, &vec![0; 70000]));
}

fn ask(family: u8, len: u8, flags: u32, attrs: &[(u16, &[u8])]) -> Vec<u8> {
    let mut b = vec![family, len, 0, 0, 0, 0, 0, 0];
    b.extend_from_slice(&flags.to_ne_bytes());
    for (k, v) in attrs {
        push_attr(&mut b, *k, v);
    }
    b
}

/// `ip route get`: which way one address is reached.
#[test]
fn the_way_to_one_address() {
    let at = |index, prefix, scope, local: Ip, broadcast| Address { index, prefix, scope, flags: 0x80, local, peer: local, broadcast, label: None, preferred: FOREVER, valid: FOREVER, created: 0, updated: 0 };
    let road = |dst: Ip, dst_len, gateway, oif, priority, prefsrc| Route { family: dst.family(), dst, dst_len, table: 254, protocol: 3, scope: 0, kind: 1, gateway, oif: Some(oif), priority, prefsrc };
    let v4 = |a, b, c, d| Ip::V4([a, b, c, d]);
    let v6 = |a: u8, b: u8, last: u8| {
        let mut x = [0; 16];
        (x[0], x[1], x[15]) = (a, b, last);
        Ip::V6(x)
    };
    let mut m = Model::new();
    m.addrs = vec![
        at(1, 8, RT_SCOPE_HOST, v4(127, 0, 0, 1), None),
        at(2, 24, 0, v4(192, 168, 0, 7), Some(v4(192, 168, 0, 255))),
        at(3, 24, 0, v4(10, 9, 0, 2), None),
        at(2, 64, RT_SCOPE_LINK, v6(0xfe, 0x80, 7), None),
        at(2, 64, 0, v6(0x20, 1, 7), None),
    ];
    m.routes = vec![
        road(v4(0, 0, 0, 0), 0, Some(v4(10, 9, 0, 1)), 3, 600, None),
        road(v4(0, 0, 0, 0), 0, Some(v4(192, 168, 0, 1)), 2, 100, None),
        road(v4(192, 168, 0, 0), 24, None, 2, 0, Some(v4(192, 168, 0, 7))),
        road(v4(10, 9, 0, 0), 23, None, 3, 0, None),
        Route { table: 1000, ..road(v4(8, 8, 0, 0), 16, None, 3, 0, None) },
        road(v6(0xfe, 0x80, 0), 64, None, 2, 0, None),
        road(v6(0, 0, 0), 0, Some(v6(0xfe, 0x80, 1)), 2, 100, None),
    ];
    let mut s = Socket::new(5);
    let mut get = |m: &mut Model, body: Vec<u8>| -> Result<(Route, u32), i32> {
        // By anybody, not the administrator alone.
        s.send(m, &msg(RTM_GETROUTE, 0, 9, &body), false);
        let out = drain(&mut s, m);
        assert_eq!((out.len(), out[0].0.seq, out[0].0.pid), (1, 9, 5));
        if out[0].0.kind == NLMSG_ERROR {
            return Err(errno_of(&out[0].1));
        }
        let mut p = out[0].1.clone();
        // parse_route takes what may be added alone.
        let kind = core::mem::replace(&mut p[7], RTN_UNICAST);
        let r = Route { kind, ..parse_route(Message { header: out[0].0, payload: &p }).unwrap() };
        Ok((r, u32::from_ne_bytes(out[0].1[8..12].try_into().unwrap())))
    };
    // To, by the gateway, by the card, from, kind.
    for (to, gateway, oif, from, kind) in [
        (v4(8, 8, 8, 8), Some(v4(192, 168, 0, 1)), 2, v4(192, 168, 0, 7), RTN_UNICAST),
        (v4(192, 168, 0, 9), None, 2, v4(192, 168, 0, 7), RTN_UNICAST),
        (v4(10, 9, 1, 200), None, 3, v4(10, 9, 0, 2), RTN_UNICAST),
        (v4(192, 168, 0, 7), None, 1, v4(192, 168, 0, 7), RTN_LOCAL),
        (v4(127, 9, 9, 9), None, 1, v4(127, 0, 0, 1), RTN_LOCAL),
        (v4(192, 168, 0, 255), None, 2, v4(192, 168, 0, 7), RTN_BROADCAST),
        (v6(0x26, 0, 1), Some(v6(0xfe, 0x80, 1)), 2, v6(0x20, 1, 7), RTN_UNICAST),
        (v6(0xfe, 0x80, 9), None, 2, v6(0xfe, 0x80, 7), RTN_UNICAST),
        (v6(0xfe, 0x80, 7), None, 1, v6(0xfe, 0x80, 7), RTN_LOCAL),
    ] {
        let len = if to.family() == AF_INET { 32 } else { 128 };
        for l in [0, len] {
            let (r, flags) = get(&mut m, ask(to.family(), l, 0, &[(RTA_DST, to.bytes())])).unwrap();
            assert_eq!((r.dst, r.dst_len, r.gateway, r.oif, r.prefsrc, r.kind, flags), (to, len, gateway, Some(oif), Some(from), kind, RTM_F_CLONED));
        }
    }
    let far = v4(8, 8, 8, 8);
    // By a card that is named, and the table's own entry.
    let three = 3u32.to_ne_bytes();
    let r = get(&mut m, ask(AF_INET, 32, 0, &[(RTA_DST, far.bytes()), (RTA_OIF, &three)])).unwrap().0;
    assert_eq!((r.gateway, r.oif, r.prefsrc), (Some(v4(10, 9, 0, 1)), Some(3), Some(v4(10, 9, 0, 2))));
    let (r, flags) = get(&mut m, ask(AF_INET, 32, RTM_F_FIB_MATCH, &[(RTA_DST, far.bytes())])).unwrap();
    assert_eq!((&r, flags), (&m.routes[1], 0));
    let bad: [(Vec<u8>, i32); 11] = [
        (vec![AF_INET; 11], EINVAL),
        (ask(7, 0, 0, &[]), EAFNOSUPPORT),
        (ask(AF_INET, 32, 0, &[]), EINVAL),
        (ask(AF_INET, 24, 0, &[(RTA_DST, far.bytes())]), EINVAL),
        (ask(AF_INET, 128, 0, &[(RTA_DST, far.bytes())]), EINVAL),
        (ask(AF_INET, 32, 0, &[(RTA_DST, &[0; 16])]), EINVAL),
        (ask(AF_INET, 32, 0, &[(RTA_DST, far.bytes()), (RTA_OIF, &[1])]), EINVAL),
        (ask(AF_INET, 32, 0, &[(RTA_DST, far.bytes()), (RTA_OIF, &[9, 0, 0, 0])]), ENODEV),
        (ask(AF_INET, 32, 0, &[(RTA_DST, far.bytes()), (RTA_SRC, far.bytes())]), EOPNOTSUPP),
        (ask(AF_INET, 32, 0, &[(RTA_DST, far.bytes()), (RTA_TABLE, &1000u32.to_ne_bytes())]), EOPNOTSUPP),
        (ask(AF_INET, 32, 0, &[(RTA_DST, far.bytes()), (RTA_OIF, &1u32.to_ne_bytes())]), ENETUNREACH),
    ];
    for (i, (b, e)) in bad.into_iter().enumerate() {
        assert_eq!(get(&mut m, b), Err(e), "{i}");
    }
    m.routes.clear();
    assert_eq!(get(&mut m, ask(AF_INET, 32, 0, &[(RTA_DST, far.bytes())])), Err(ENETUNREACH));
}
