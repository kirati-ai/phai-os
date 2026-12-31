use super::*;
use crate::client::{Action, Client, Lease, State};

const MAC: [u8; 6] = [0x08, 0x00, 0x27, 0x12, 0x34, 0x56];
const SERVER: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 1);
const ME: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 50);

/// A server's reply, laid out byte by byte from RFC 2131's Figure 1 (not through `to_bytes`).
fn hand_made_offer(xid: u32) -> Vec<u8> {
    let mut b = vec![0u8; 236];
    b[0] = 2; // op BOOTREPLY
    b[1] = 1; // htype Ethernet
    b[2] = 6; // hlen
    b[4..8].copy_from_slice(&xid.to_be_bytes());
    b[16..20].copy_from_slice(&ME.octets()); // yiaddr
    b[28..34].copy_from_slice(&MAC);
    b.extend_from_slice(&COOKIE);
    b.extend_from_slice(&[53, 1, OFFER]);
    b.extend_from_slice(&[54, 4, 192, 168, 1, 1]);
    b.extend_from_slice(&[1, 4, 255, 255, 255, 0]);
    b.extend_from_slice(&[3, 4, 192, 168, 1, 1]);
    b.extend_from_slice(&[6, 8, 192, 168, 1, 1, 8, 8, 8, 8]);
    b.extend_from_slice(&[51, 4, 0, 0, 0x0e, 0x10]); // 3600 s
    b.extend_from_slice(&[0, 0]); // pads
    b.extend_from_slice(&[15, 4, b'h', b'o', b'm', b'e']);
    b.push(255);
    b
}

fn reply(kind: u8, xid: u32, lease: u32) -> Message {
    let mut m = Message::new(2, xid, MAC);
    m.yiaddr = ME;
    m.set(opt::MESSAGE_TYPE, &[kind]);
    m.set(opt::SERVER_ID, &SERVER.octets());
    m.set(opt::SUBNET_MASK, &[255, 255, 255, 0]);
    m.set(opt::ROUTER, &SERVER.octets());
    m.set(opt::DNS, &SERVER.octets());
    m.set(opt::LEASE_TIME, &lease.to_be_bytes());
    m
}

/// A home router's lease of 2026-12-26: its empty second DNS sent as 0.0.0.0.
#[test]
fn addresses_no_machine_can_have_are_left_out() {
    let mut m = reply(ACK, 1, 3600);
    let none = [0, 0, 0, 0];
    let good = SERVER.octets();
    m.set(opt::DNS, &[good, none, [255; 4], [224, 0, 0, 251], [8, 8, 8, 8]].concat());
    m.set(opt::NTP, &[none, good].concat());
    m.set(opt::ROUTER, &[none, good].concat());
    let l = Lease::from_ack(&m, 0.0).unwrap();
    assert_eq!(l.dns, vec![SERVER, Ipv4Addr::new(8, 8, 8, 8)]);
    assert_eq!(l.ntp, vec![SERVER]);
    assert_eq!(l.routes, vec![(Ipv4Addr::UNSPECIFIED, 0, SERVER)]);
    // a lease kept by an older version is cleaned as it is read
    let old = l.to_text(0.0, 1_800_000_000.0) + "dns 0.0.0.0\n";
    assert_eq!(Lease::from_text(&old, 0.0, 1_800_000_000.0).unwrap().dns, l.dns);
    // nothing usable: no router and no DNS, not 0.0.0.0
    m.set(opt::DNS, &none);
    m.set(opt::ROUTER, &none);
    let l = Lease::from_ack(&m, 0.0).unwrap();
    assert!(l.dns.is_empty() && l.routes.is_empty());
}

#[test]
fn a_hand_made_offer_is_read() {
    let m = Message::parse(&hand_made_offer(0xabcd1234)).unwrap();
    assert_eq!(m.op, 2);
    assert_eq!(m.xid, 0xabcd1234);
    assert_eq!(m.yiaddr, ME);
    assert_eq!(m.chaddr, MAC);
    assert_eq!(m.kind(), Some(OFFER));
    assert_eq!(m.addr(opt::SERVER_ID), Some(SERVER));
    assert_eq!(m.addrs(opt::DNS), vec![SERVER, Ipv4Addr::new(8, 8, 8, 8)]);
    assert_eq!(m.secs_opt(opt::LEASE_TIME), Some(3600));
    assert_eq!(m.text(opt::DOMAIN).as_deref(), Some("home"));
}

#[test]
fn messages_round_trip_and_are_at_least_300_bytes() {
    let mut m = Message::new(1, 7, MAC);
    m.flags = FLAG_BROADCAST;
    m.set(opt::MESSAGE_TYPE, &[DISCOVER]);
    let b = m.to_bytes();
    assert_eq!(b.len(), 300);
    assert_eq!(&b[236..240], &COOKIE);
    assert_eq!(&b[10..12], &[0x80, 0]);
    assert_eq!(Message::parse(&b).unwrap(), m);
    assert_eq!(Message::parse(&b[..239]), Err(Error::Short));
    let mut no = b.clone();
    no[236] = 0;
    assert_eq!(Message::parse(&no), Err(Error::NoCookie));
}

#[test]
fn split_options_are_joined_and_overload_is_read() {
    // RFC 3396: option 6 given twice is one list. RFC 2132 9.3: option 52 = 1 puts more in `file`.
    let mut b = hand_made_offer(1);
    b.truncate(b.len() - 1);
    b.extend_from_slice(&[6, 4, 1, 1, 1, 1, 52, 1, 1, 255]);
    b[108..115].copy_from_slice(&[42, 4, 10, 0, 0, 9, 255]); // NTP in `file`
    let m = Message::parse(&b).unwrap();
    assert_eq!(m.addrs(opt::DNS).len(), 3);
    assert_eq!(m.addr(opt::NTP), Some(Ipv4Addr::new(10, 0, 0, 9)));
    // An option that runs off the end is an error, not a guess.
    let mut bad = hand_made_offer(1);
    bad.truncate(bad.len() - 1);
    bad.extend_from_slice(&[6, 40, 1]);
    assert_eq!(Message::parse(&bad), Err(Error::Truncated));
}

#[test]
fn classless_routes_as_rfc_3442_encodes_them() {
    // The table of RFC 3442 section 3, each with router 10.0.0.1.
    let gw = [10, 0, 0, 1];
    let mut d = Vec::new();
    for desc in [&[0u8][..], &[8, 10], &[24, 10, 0, 0], &[16, 10, 17], &[24, 10, 27, 129], &[25, 10, 229, 0, 128], &[32, 10, 198, 122, 47]] {
        d.extend_from_slice(desc);
        d.extend_from_slice(&gw);
    }
    let r = classless_routes(&d).unwrap();
    let g = Ipv4Addr::new(10, 0, 0, 1);
    assert_eq!(
        r,
        vec![
            (Ipv4Addr::new(0, 0, 0, 0), 0, g),
            (Ipv4Addr::new(10, 0, 0, 0), 8, g),
            (Ipv4Addr::new(10, 0, 0, 0), 24, g),
            (Ipv4Addr::new(10, 17, 0, 0), 16, g),
            (Ipv4Addr::new(10, 27, 129, 0), 24, g),
            (Ipv4Addr::new(10, 229, 0, 128), 25, g),
            (Ipv4Addr::new(10, 198, 122, 47), 32, g),
        ]
    );
    assert_eq!(classless_routes(&[33, 1, 2, 3, 4, 5, 6, 7, 8]), None);
    assert_eq!(classless_routes(&[24, 10, 0]), None);
}

#[test]
fn masks_and_broadcasts() {
    assert_eq!(prefix_len(Ipv4Addr::new(255, 255, 255, 0)), Some(24));
    assert_eq!(prefix_len(Ipv4Addr::new(255, 255, 240, 0)), Some(20));
    assert_eq!(prefix_len(Ipv4Addr::new(255, 255, 255, 255)), Some(32));
    assert_eq!(prefix_len(Ipv4Addr::new(0, 0, 0, 0)), Some(0));
    assert_eq!(prefix_len(Ipv4Addr::new(255, 0, 255, 0)), None);
    assert_eq!(broadcast(ME, 24), Ipv4Addr::new(192, 168, 1, 255));
    assert_eq!(broadcast(Ipv4Addr::new(10, 1, 2, 3), 8), Ipv4Addr::new(10, 255, 255, 255));
    assert_eq!(class_prefix(Ipv4Addr::new(172, 16, 0, 1)), 16);
}

fn sent(a: &[Action]) -> (Message, Option<Ipv4Addr>) {
    a.iter()
        .find_map(|x| match x {
            Action::Send(m, to) => Some((m.clone(), *to)),
            _ => None,
        })
        .expect("a message sent")
}

/// INIT → SELECTING → REQUESTING → BOUND, as RFC 2131 3.1 walks it.
fn bound_client(lease: u32) -> Client {
    let mut c = Client::new(MAC, Some("phai-server".into()), 12345);
    let a = c.timer(0.0);
    let (d, to) = sent(&a);
    assert_eq!(c.state, State::Selecting);
    assert_eq!(to, None);
    assert_eq!(d.kind(), Some(DISCOVER));
    assert_eq!(d.flags, FLAG_BROADCAST);
    assert_eq!(d.text(opt::HOSTNAME).as_deref(), Some("phai-server"));
    assert_eq!(d.option(opt::CLIENT_ID), Some(&[1, 8, 0, 0x27, 0x12, 0x34, 0x56][..]));
    let a = c.receive(&reply(OFFER, d.xid, lease), 0.5);
    let (r, _) = sent(&a);
    assert_eq!(c.state, State::Requesting);
    assert_eq!(r.kind(), Some(REQUEST));
    assert_eq!(r.xid, d.xid);
    assert_eq!(r.addr(opt::REQUESTED_IP), Some(ME));
    assert_eq!(r.addr(opt::SERVER_ID), Some(SERVER));
    let a = c.receive(&reply(ACK, d.xid, lease), 0.6);
    assert_eq!(c.state, State::Bound);
    assert!(!c.awaits(), "with a lease and nothing asked, nothing is listened for");
    match &a[..] {
        [Action::Configure(l)] => {
            assert_eq!((l.addr, l.prefix), (ME, 24));
            assert_eq!(l.routes, vec![(Ipv4Addr::UNSPECIFIED, 0, SERVER)]);
            assert_eq!(l.dns, vec![SERVER]);
            assert_eq!((l.time, l.t1, l.t2), (lease, lease / 2, lease * 7 / 8));
            assert_eq!(l.start, 0.5); // the REQUEST's time (4.4.1)
        }
        other => panic!("{other:?}"),
    }
    c
}

#[test]
fn the_whole_life_of_a_lease() {
    let mut c = bound_client(3600);
    // Nothing until T1 (1800 s after the REQUEST at 0.5 s).
    assert_eq!(c.next(), 1800.5);
    assert!(c.timer(1000.0).is_empty());
    // T1: RENEWING, a REQUEST straight to the server with ciaddr set, no 50 or 54 (4.3.2).
    let a = c.timer(1800.5);
    let (m, to) = sent(&a);
    assert_eq!(c.state, State::Renewing);
    assert_eq!(to, Some(SERVER));
    assert_eq!(m.ciaddr, ME);
    assert_eq!(m.option(opt::REQUESTED_IP), None);
    assert_eq!(m.option(opt::SERVER_ID), None);
    // Again at half the time left to T2 (3150.5): 675 s later.
    assert!((c.next() - (1800.5 + 675.0)).abs() < 1e-9);
    // No answer by T2: REBINDING, broadcast.
    c.timer(c.next());
    let a = c.timer(3150.5);
    let (m, to) = sent(&a);
    assert_eq!(c.state, State::Rebinding);
    assert_eq!(to, None);
    assert_eq!(m.ciaddr, ME);
    // An ACK while rebinding: BOUND again, the times counted from that REQUEST.
    let a = c.receive(&reply(ACK, m.xid, 3600), 3151.0);
    assert_eq!(c.state, State::Bound);
    assert!(matches!(&a[..], [Action::Configure(l)] if l.start == 3150.5));
}

#[test]
fn the_lease_runs_out_with_no_answer() {
    let mut c = bound_client(600);
    let mut t = c.next();
    let mut steps = 0;
    while c.state != State::Selecting && steps < 50 {
        let a = c.timer(t);
        if let Some(Action::Deconfigure(l)) = a.iter().find(|x| matches!(x, Action::Deconfigure(_))) {
            assert_eq!(l.addr, ME);
            assert!(t >= 600.5);
            // And straight into DISCOVER.
            assert!(a.iter().any(|x| matches!(x, Action::Send(m, None) if m.kind() == Some(DISCOVER))));
        }
        // Never more often than once a minute while renewing or rebinding.
        if c.state != State::Selecting {
            assert!(c.next() - t >= 60.0 - 1e-9 || c.next() == 600.5 || c.next() == 525.5, "{t} {}", c.next());
        }
        t = c.next();
        steps += 1;
    }
    assert_eq!(c.state, State::Selecting);
    assert!(c.lease.is_none());
}

#[test]
fn a_nak_while_renewing_takes_the_address_off() {
    let mut c = bound_client(3600);
    let (m, _) = sent(&c.timer(1800.5));
    let a = c.receive(&reply(NAK, m.xid, 0), 1801.0);
    assert!(matches!(&a[..], [Action::Deconfigure(l)] if l.addr == ME));
    assert_eq!(c.state, State::Init);
}

#[test]
fn answers_for_someone_else_are_ignored() {
    let mut c = Client::new(MAC, None, 9);
    let (d, _) = sent(&c.timer(0.0));
    assert!(c.receive(&reply(OFFER, d.xid ^ 1, 60), 1.0).is_empty());
    let mut other = reply(OFFER, d.xid, 60);
    other.chaddr = [1, 2, 3, 4, 5, 6];
    assert!(c.receive(&other, 1.0).is_empty());
    let mut request = reply(OFFER, d.xid, 60);
    request.op = 1;
    assert!(c.receive(&request, 1.0).is_empty());
    assert_eq!(c.state, State::Selecting);
}

#[test]
fn discover_backs_off_4_8_16_32_64_each_within_a_second() {
    let mut c = Client::new(MAC, None, 77);
    let mut t = 0.0;
    for base in [4.0, 8.0, 16.0, 32.0, 64.0, 64.0] {
        c.timer(t);
        let gap = c.next() - t;
        assert!((gap - base).abs() <= 1.0, "{gap} vs {base}");
        t = c.next();
    }
}

#[test]
fn init_reboot_asks_for_the_old_address_then_gives_up_to_discover() {
    let l = Lease::from_ack(&reply(ACK, 1, 3600), 0.0).unwrap();
    let mut c = Client::new(MAC, None, 5).with_lease(l);
    let (m, to) = sent(&c.timer(100.0));
    assert_eq!(c.state, State::Rebooting);
    assert_eq!(to, None);
    assert_eq!(m.kind(), Some(REQUEST));
    assert_eq!(m.addr(opt::REQUESTED_IP), Some(ME));
    assert_eq!(m.option(opt::SERVER_ID), None); // 4.3.2: INIT-REBOOT carries no server id
    assert_eq!(m.ciaddr, Ipv4Addr::UNSPECIFIED);
    let t = c.next();
    c.timer(t);
    let t = c.next();
    let (m, _) = sent(&c.timer(t));
    assert_eq!(c.state, State::Selecting);
    assert_eq!(m.kind(), Some(DISCOVER));
}

#[test]
fn routes_from_option_121_win_over_option_3() {
    let mut m = reply(ACK, 1, 3600);
    m.set(opt::CLASSLESS_ROUTES, &[0, 192, 168, 1, 254, 16, 10, 8, 192, 168, 1, 2]);
    let l = Lease::from_ack(&m, 0.0).unwrap();
    assert_eq!(
        l.routes,
        vec![(Ipv4Addr::UNSPECIFIED, 0, Ipv4Addr::new(192, 168, 1, 254)), (Ipv4Addr::new(10, 8, 0, 0), 16, Ipv4Addr::new(192, 168, 1, 2))]
    );
}

#[test]
fn a_lease_is_kept_as_text_with_wall_clock_times() {
    let mut m = reply(ACK, 1, 86400);
    m.set(opt::DOMAIN, b"office.lan");
    m.set(opt::NTP, &[192, 168, 1, 1]);
    let l = Lease::from_ack(&m, 100.0).unwrap();
    // Kept at monotonic 200 = Unix 1_800_000_000, read back at monotonic 5 = Unix 1_800_000_050.
    let t = l.to_text(200.0, 1_800_000_000.0);
    assert!(t.contains("address 192.168.1.50/24\n"));
    let back = Lease::from_text(&t, 5.0, 1_800_000_050.0).unwrap();
    assert_eq!(back.start, 5.0 - 150.0);
    assert_eq!(Lease { start: l.start, ..back }, l);
    assert_eq!(Lease::from_text("nothing here", 0.0, 0.0), None);
}

#[test]
fn releasing_sends_release_and_takes_the_address_off() {
    let mut c = bound_client(3600);
    let a = c.release(10.0);
    assert!(matches!(&a[0], Action::Send(m, Some(s)) if m.kind() == Some(RELEASE) && m.ciaddr == ME && *s == SERVER));
    assert!(matches!(&a[1], Action::Deconfigure(_)));
    assert!(c.lease.is_none());
}

#[test]
fn netlink_add_address_is_laid_out_as_rtnetlink_h() {
    let b = netlink::add_addr(9, 2, ME, 24, Ipv4Addr::new(192, 168, 1, 255), 3600);
    // nlmsghdr 16 + ifaddrmsg 8 + three 8-byte addresses + cacheinfo 4+16.
    assert_eq!(b.len(), 16 + 8 + 24 + 20);
    assert_eq!(u32::from_ne_bytes(b[0..4].try_into().unwrap()) as usize, b.len());
    assert_eq!(u16::from_ne_bytes(b[4..6].try_into().unwrap()), netlink::RTM_NEWADDR);
    let flags = u16::from_ne_bytes(b[6..8].try_into().unwrap());
    assert_eq!(flags, netlink::NLM_F_REQUEST | netlink::NLM_F_ACK | netlink::NLM_F_CREATE | netlink::NLM_F_REPLACE);
    assert_eq!(u32::from_ne_bytes(b[8..12].try_into().unwrap()), 9);
    assert_eq!(&b[16..20], &[2, 24, 0, 0]); // AF_INET, /24, flags, scope universe
    assert_eq!(u32::from_ne_bytes(b[20..24].try_into().unwrap()), 2);
    // IFA_LOCAL: length 8, type 2, the address.
    assert_eq!(&b[24..28], &[8, 0, 2, 0][..]);
    assert_eq!(&b[28..32], &ME.octets());
    // Every attribute starts on 4 bytes, and the route message too.
    let r = netlink::route(3, true, 2, (Ipv4Addr::UNSPECIFIED, 0, SERVER), ME, 202);
    assert_eq!(r.len() % 4, 0);
    assert_eq!(&r[16..24], &[2, 0, 0, 0, 254, 16, 0, 1]); // AF_INET, /0, main table, proto dhcp, universe, unicast
}

#[test]
fn netlink_acks_and_errors_are_told_apart() {
    let msg = |seq: u32, err: i32| {
        let mut b = Vec::new();
        b.extend_from_slice(&36u32.to_ne_bytes());
        b.extend_from_slice(&netlink::NLMSG_ERROR.to_ne_bytes());
        b.extend_from_slice(&0u16.to_ne_bytes());
        b.extend_from_slice(&seq.to_ne_bytes());
        b.extend_from_slice(&0u32.to_ne_bytes());
        b.extend_from_slice(&err.to_ne_bytes());
        b.extend_from_slice(&[0u8; 16]);
        b
    };
    assert_eq!(netlink::ack(&msg(5, 0), 5), Some(Ok(())));
    assert_eq!(netlink::ack(&msg(5, -17), 5), Some(Err(17))); // EEXIST
    assert_eq!(netlink::ack(&msg(4, 0), 5), None);
}

#[test]
fn the_internet_checksum_of_rfc_1071() {
    // RFC 1071 3: the bytes 00 01 f2 03 f4 f5 f6 f7 sum to ddf2; the checksum is its complement.
    assert_eq!(ip::checksum(&[&[0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7]]), !0xddf2);
    // Split anywhere, even on an odd byte, the sum is the same.
    assert_eq!(ip::checksum(&[&[0x00, 0x01, 0xf2], &[0x03, 0xf4, 0xf5, 0xf6, 0xf7]]), !0xddf2);
}

#[test]
fn udp_in_ipv4_round_trips_and_bad_checksums_are_refused() {
    let m = Message::new(1, 3, MAC).to_bytes();
    let p = ip::udp_packet(Ipv4Addr::UNSPECIFIED, Ipv4Addr::BROADCAST, CLIENT_PORT, SERVER_PORT, &m);
    assert_eq!(p.len(), 20 + 8 + m.len());
    assert_eq!(ip::checksum(&[&p[..20]]), 0); // a header with its checksum sums to zero
    let (src, port, payload) = ip::parse_udp(&p).unwrap();
    assert_eq!((src, port), (Ipv4Addr::UNSPECIFIED, SERVER_PORT));
    assert_eq!(payload, &m[..]);
    let mut bad = p.clone();
    bad[100] ^= 1; // in the payload: the UDP checksum catches it
    assert_eq!(ip::parse_udp(&bad), None);
    let mut bad = p.clone();
    bad[8] ^= 1; // the TTL: the IP checksum catches it
    assert_eq!(ip::parse_udp(&bad), None);
    let mut frag = p.clone();
    frag[6] = 0x20; // more fragments
    assert_eq!(ip::parse_udp(&frag), None);
}

#[test]
fn log_times() {
    assert_eq!(crate::stamp(0), "1970-01-01T00:00:00Z");
    assert_eq!(crate::stamp(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(crate::stamp(1_800_000_000), "2027-01-15T08:00:00Z");
}

/// Only a machine that says it is a Desktop waits less.
#[test]
fn a_desktop_alone_does_not_stand_at_the_cable() {
    for (release, tenths) in [("NAME=x\nVARIANT_ID=desktop\n", 10), ("VARIANT_ID=\"desktop\"", 10), ("VARIANT_ID=server\n", 40), ("", 40), ("XVARIANT_ID=desktop", 40)] {
        assert_eq!(grace(release), tenths, "{release}");
    }
}

/// Several cards with leases: the names are asked where the traffic goes, and every card has a server in the file.
#[test]
fn resolv_conf_from_every_card_s_lease() {
    use crate::client::resolv;
    let l = |dns: &[[u8; 4]], domain: Option<&str>| Lease {
        dns: dns.iter().map(|d| (*d).into()).collect(),
        domain: domain.map(String::from),
        ..Lease::from_text("address 10.0.0.5/24\nserver 10.0.0.1\nlease 60\nt1 30\nt2 50\nstart_unix 0\n", 0.0, 0.0).unwrap()
    };
    let (cable, phone, none) = (l(&[[1, 1, 1, 1], [2, 2, 2, 2], [3, 3, 3, 3]], Some("office")), l(&[[9, 9, 9, 9], [8, 8, 8, 8]], Some("phone")), l(&[], None));
    let servers = |v: &[(&str, &Lease)]| resolv(v).map(|s| s.lines().filter_map(|l| l.strip_prefix("nameserver ").map(String::from)).collect::<Vec<_>>());
    assert_eq!(resolv(&[("eth0", &cable)]).unwrap(), "# Written by phai-dhcp from eth0's lease\nsearch office\nnameserver 1.1.1.1\nnameserver 2.2.2.2\nnameserver 3.3.3.3\n");
    assert_eq!(servers(&[("eth0", &cable), ("usb0", &phone)]).unwrap(), ["1.1.1.1", "2.2.2.2", "9.9.9.9"]);
    assert_eq!(servers(&[("usb0", &phone), ("usb1", &phone)]).unwrap(), ["9.9.9.9", "8.8.8.8"], "none twice");
    assert_eq!(servers(&[("eth0", &none), ("usb0", &phone)]).unwrap(), ["9.9.9.9", "8.8.8.8"]);
    assert_eq!(servers(&[("eth0", &cable), ("wlan0", &phone), ("usb0", &l(&[[7, 7, 7, 7]], None)), ("usb1", &l(&[[6, 6, 6, 6]], None))]).unwrap(), ["1.1.1.1", "9.9.9.9", "7.7.7.7"]);
    assert_eq!((resolv(&[]), resolv(&[("eth0", &none)])), (None, None));
}

/// A stick that says it is a network: no routes but the default, no subnet as wide as the internet.
#[test]
fn what_a_network_on_usb_may_ask_for() {
    let l = |prefix: u8| Lease::from_text(&format!("address 192.168.42.7/{prefix}\nserver 192.168.42.1\nlease 60\nt1 30\nt2 50\nstart_unix 0\nroute 0.0.0.0/0 192.168.42.1\nroute 0.0.0.0/1 192.168.42.1\nroute 128.0.0.0/1 192.168.42.1\nroute 8.8.8.8/32 192.168.42.1\n"), 0.0, 0.0).unwrap();
    let got = l(24).from_usb().unwrap();
    assert_eq!(got.routes, [("0.0.0.0".parse().unwrap(), 0, "192.168.42.1".parse().unwrap())]);
    assert!(l(16).from_usb().is_some() && l(15).from_usb().is_none() && l(1).from_usb().is_none());
}
