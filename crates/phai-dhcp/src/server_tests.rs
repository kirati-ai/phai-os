use super::*;
use crate::client::{Action, Client, State as CState};
use crate::{opt, Message, ACK, DECLINE, DISCOVER, FLAG_BROADCAST, INFORM, NAK, OFFER, RELEASE, REQUEST};

const SRV: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 10);
const GW: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 1);
const T0: u64 = 1_800_000_000;

fn mac(n: u8) -> [u8; 6] {
    [0x52, 0x54, 0, 0x12, 0x34, n]
}

fn server() -> Server {
    Server::new(Config::defaults("eth0", SRV, 24, Some(GW)), Vec::new())
}

fn ask(kind: u8, m: [u8; 6], xid: u32) -> Message {
    let mut q = Message::new(1, xid, m);
    q.set(opt::MESSAGE_TYPE, &[kind]);
    q
}

fn never(_: Ipv4Addr) -> bool {
    false
}

/// DISCOVER, then REQUEST what was offered: the address bound.
fn lease(s: &mut Server, m: [u8; 6], now: u64) -> Ipv4Addr {
    let o = s.answer(&ask(DISCOVER, m, 1), now, &mut never).expect("an offer");
    let mut r = ask(REQUEST, m, 1);
    r.set(opt::SERVER_ID, &s.cfg.server.octets());
    r.set(opt::REQUESTED_IP, &o.msg.yiaddr.octets());
    let a = s.answer(&r, now, &mut never).expect("an answer");
    assert_eq!(a.msg.kind(), Some(ACK));
    a.msg.yiaddr
}

#[test]
fn defaults_fit_the_network() {
    let c = Config::defaults("eth0", SRV, 24, Some(GW));
    assert_eq!((c.start, c.end), (Ipv4Addr::new(192, 168, 1, 100), Ipv4Addr::new(192, 168, 1, 199)));
    assert_eq!((c.dns.clone(), c.lease_secs, c.domain.as_str()), (vec![SRV], 8 * 3600, "home.arpa"));
    // a small network: its upper half, up to the last host
    let c = Config::defaults("eth0", Ipv4Addr::new(10, 0, 0, 2), 28, None);
    assert_eq!((c.start, c.end), (Ipv4Addr::new(10, 0, 0, 8), Ipv4Addr::new(10, 0, 0, 14)));
    // a big one: still .100 to .199 of its first block
    let c = Config::defaults("eth0", Ipv4Addr::new(10, 1, 2, 3), 16, None);
    assert_eq!((c.start, c.end), (Ipv4Addr::new(10, 1, 0, 100), Ipv4Addr::new(10, 1, 0, 199)));
}

#[test]
fn the_settings_file_both_ways_and_its_problems() {
    let d = || Config::defaults("eth0", SRV, 24, Some(GW));
    let text = "# office\ninterface = eth1\nrange = 192.168.1.50 192.168.1.60\nrouter = none\ndns = 192.168.1.10 1.1.1.1\ndomain = office.home.arpa\nlease = 2d\nreserve = 52:54:00:12:34:99 192.168.1.20 printer\nreserve = 52-54-00-12-34-98 192.168.1.21\nothers = allow\n";
    let c = Config::parse(text, d()).unwrap();
    assert_eq!(c.interface, "eth1");
    assert_eq!((c.start, c.end, c.router), (Ipv4Addr::new(192, 168, 1, 50), Ipv4Addr::new(192, 168, 1, 60), None));
    assert_eq!(c.dns, vec![SRV, Ipv4Addr::new(1, 1, 1, 1)]);
    assert_eq!((c.lease_secs, c.allow_others, c.reserved.len()), (2 * 86400, true, 2));
    assert_eq!(c.reserved[0], Reservation { mac: mac(0x99), ip: Ipv4Addr::new(192, 168, 1, 20), name: "printer".into() });
    // what it writes reads back the same
    assert_eq!(Config::parse(&c.to_text(), d()).unwrap(), c);
    // every problem, with its line
    let bad = "range = 10.0.0.1 10.0.0.9\nlease = 30s\ncolour = green\nreserve = 52:54:00:12:34:99 192.168.1.20\nreserve = 52:54:00:12:34:99 192.168.1.21\ndomain = ไผ่.lan\nnot a line\n";
    let p = Config::parse(bad, d()).unwrap_err();
    let lines: Vec<usize> = p.iter().map(|p| p.line).collect();
    assert_eq!(lines, vec![2, 3, 6, 7, 0, 5], "{p:?}");
    assert!(p[4].message.contains("not inside this server's network"), "{p:?}");
    assert!(Config::parse("range = 192.168.1.90 192.168.1.80\n", d()).unwrap_err()[0].message.contains("starts after"));
    assert!(Config::parse("reserve = 52:54:00:12:34:99 192.168.1.10\n", d()).unwrap_err()[0].message.contains("cannot be reserved"));
}

#[test]
fn a_whole_exchange_as_rfc_2131_lays_it_out() {
    let mut s = server();
    let mut d = ask(DISCOVER, mac(1), 0x1234);
    d.set(opt::HOSTNAME, b"Somchai_PC");
    let o = s.answer(&d, T0, &mut never).unwrap();
    assert_eq!((o.msg.op, o.msg.xid, o.msg.kind()), (2, 0x1234, Some(OFFER)));
    assert_eq!(o.msg.yiaddr, Ipv4Addr::new(192, 168, 1, 100));
    assert_eq!(o.msg.ciaddr, Ipv4Addr::UNSPECIFIED);
    assert_eq!(o.msg.addr(opt::SERVER_ID), Some(SRV));
    assert_eq!(o.msg.option(opt::SUBNET_MASK), Some(&[255, 255, 255, 0][..]));
    assert_eq!(o.msg.addr(opt::ROUTER), Some(GW));
    assert_eq!(o.msg.addrs(opt::DNS), vec![SRV]);
    assert_eq!(o.msg.text(opt::DOMAIN).as_deref(), Some("home.arpa"));
    assert_eq!(o.msg.addr(opt::BROADCAST), Some(Ipv4Addr::new(192, 168, 1, 255)));
    assert_eq!((o.msg.secs_opt(opt::LEASE_TIME), o.msg.secs_opt(opt::T1), o.msg.secs_opt(opt::T2)), (Some(28800), Some(14400), Some(25200)));
    // no BROADCAST bit, no address yet: a frame to its hardware address
    assert_eq!(o.to, Dest::Frame(Ipv4Addr::new(192, 168, 1, 100), mac(1)));
    // and the bytes on the wire read back the same
    assert_eq!(Message::parse(&o.msg.to_bytes()).unwrap(), o.msg);
    let mut r = ask(REQUEST, mac(1), 0x1234);
    r.flags = FLAG_BROADCAST;
    r.set(opt::SERVER_ID, &SRV.octets());
    r.set(opt::REQUESTED_IP, &o.msg.yiaddr.octets());
    r.set(opt::HOSTNAME, b"Somchai_PC");
    let a = s.answer(&r, T0 + 1, &mut never).unwrap();
    assert_eq!((a.msg.kind(), a.msg.yiaddr, a.to.clone()), (Some(ACK), Ipv4Addr::new(192, 168, 1, 100), Dest::Broadcast));
    assert!(s.changed);
    let act = s.active(T0 + 1);
    assert_eq!((act.len(), act[0].name.as_str(), act[0].until), (1, "somchai-pc", T0 + 1 + 28800));
}

#[test]
fn phai_s_own_client_gets_an_address_renews_and_gives_it_back() {
    // the client machine phai-dhcp already runs on every Phai (tested against real servers)
    let mut s = server();
    let mut c = Client::new(mac(7), Some("noi".into()), 99);
    let now = |t: f64| T0 + t as u64;
    let mut out = c.timer(0.0);
    let mut t = 0.0;
    for _ in 0..4 {
        let Some((m, _)) = out.iter().find_map(|x| if let Action::Send(m, to) = x { Some((m.clone(), *to)) } else { None }) else { break };
        t += 0.1;
        let Some(r) = s.answer(&m, now(t), &mut never) else { break };
        out = c.receive(&r.msg, t);
    }
    assert_eq!(c.state, CState::Bound);
    let l = match out.iter().find(|x| matches!(x, Action::Configure(_))) {
        Some(Action::Configure(l)) => l.clone(),
        _ => panic!("{out:?}"),
    };
    assert_eq!((l.addr, l.prefix, l.dns.clone(), l.time), (Ipv4Addr::new(192, 168, 1, 100), 24, vec![SRV], 28800));
    assert_eq!(l.routes, vec![(Ipv4Addr::UNSPECIFIED, 0, GW)]);
    // T1: it renews straight to this server, and is answered there
    let t1 = c.next();
    let out = c.timer(t1);
    let Some(Action::Send(m, Some(to))) = out.iter().find(|x| matches!(x, Action::Send(..))) else { panic!("{out:?}") };
    assert_eq!(*to, SRV);
    let r = s.answer(m, now(t1), &mut never).unwrap();
    assert_eq!(r.to, Dest::Unicast(l.addr));
    let out = c.receive(&r.msg, t1);
    assert_eq!(c.state, CState::Bound, "{out:?}");
    assert_eq!(s.active(now(t1))[0].until, now(t1) + 28800);
    // it gives the address back: free, and remembered for it
    let out = c.release(t1 + 1.0);
    let Some(Action::Send(m, _)) = out.first() else { panic!() };
    assert_eq!(m.kind(), Some(RELEASE));
    assert!(s.answer(m, now(t1 + 1.0), &mut never).is_none());
    assert!(s.active(now(t1 + 1.0)).is_empty());
    assert_eq!(lease(&mut s, mac(7), now(t1 + 5.0)), l.addr, "the same address when it comes back");
}

#[test]
fn clients_get_their_own_and_an_offer_is_held_a_minute() {
    let mut s = server();
    let a = lease(&mut s, mac(1), T0);
    let b = lease(&mut s, mac(2), T0);
    assert_ne!(a, b);
    // an offer not taken up holds its address for a minute, then it is free
    let o = s.answer(&ask(DISCOVER, mac(3), 5), T0, &mut never).unwrap().msg.yiaddr;
    let o4 = s.answer(&ask(DISCOVER, mac(4), 6), T0 + 30, &mut never).unwrap().msg.yiaddr;
    assert_ne!(o, o4);
    s.tidy(T0 + OFFER_HOLD + 31);
    let o5 = s.answer(&ask(DISCOVER, mac(5), 7), T0 + OFFER_HOLD + 31, &mut never).unwrap().msg.yiaddr;
    assert_eq!(o5, o, "the first offer's address, free again");
    // a client asking for an address it may have gets it (4.3.1)
    let mut d = ask(DISCOVER, mac(6), 8);
    d.set(opt::REQUESTED_IP, &[192, 168, 1, 150]);
    assert_eq!(s.answer(&d, T0, &mut never).unwrap().msg.yiaddr, Ipv4Addr::new(192, 168, 1, 150));
    // but not this server's, the router's, or one outside the pool
    for bad in [SRV, GW, Ipv4Addr::new(192, 168, 1, 30)] {
        let mut d = ask(DISCOVER, mac(9), 9);
        d.set(opt::REQUESTED_IP, &bad.octets());
        assert_ne!(s.answer(&d, T0, &mut never).unwrap().msg.yiaddr, bad);
    }
}

#[test]
fn requests_in_every_state() {
    let mut s = server();
    let a = lease(&mut s, mac(1), T0);
    // SELECTING another server: our offer goes, nothing sent
    s.answer(&ask(DISCOVER, mac(2), 2), T0, &mut never).unwrap();
    let mut r = ask(REQUEST, mac(2), 2);
    r.set(opt::SERVER_ID, &[192, 168, 1, 1]);
    r.set(opt::REQUESTED_IP, &[192, 168, 1, 101]);
    assert!(s.answer(&r, T0, &mut never).is_none());
    assert!(!s.bindings().any(|b| b.mac == mac(2)));
    // INIT-REBOOT: its own address, ACK; another's, NAK; another network, NAK (broadcast)
    let mut r = ask(REQUEST, mac(1), 3);
    r.set(opt::REQUESTED_IP, &a.octets());
    assert_eq!(s.answer(&r, T0 + 10, &mut never).unwrap().msg.kind(), Some(ACK));
    let mut r = ask(REQUEST, mac(3), 4);
    r.set(opt::REQUESTED_IP, &a.octets());
    let n = s.answer(&r, T0 + 10, &mut never).unwrap();
    assert_eq!((n.msg.kind(), n.msg.yiaddr, n.to), (Some(NAK), Ipv4Addr::UNSPECIFIED, Dest::Broadcast));
    let mut r = ask(REQUEST, mac(3), 5);
    r.set(opt::REQUESTED_IP, &[10, 0, 0, 5]);
    let n = s.answer(&r, T0 + 10, &mut never).unwrap();
    assert_eq!(n.msg.kind(), Some(NAK));
    assert_eq!(n.msg.text(opt::MESSAGE).as_deref(), Some("wrong network"));
    // an address in the network but outside the pool (an old static one): NAK, so it asks anew
    let mut r = ask(REQUEST, mac(3), 6);
    r.set(opt::REQUESTED_IP, &[192, 168, 1, 30]);
    assert_eq!(s.answer(&r, T0 + 10, &mut never).unwrap().msg.kind(), Some(NAK));
    // RENEWING: ciaddr, unicast back, ciaddr in the ACK
    let mut r = ask(REQUEST, mac(1), 7);
    r.ciaddr = a;
    let k = s.answer(&r, T0 + 100, &mut never).unwrap();
    assert_eq!((k.msg.kind(), k.msg.ciaddr, k.to), (Some(ACK), a, Dest::Unicast(a)));
    // someone renewing an address that is not theirs: NAK
    let mut r = ask(REQUEST, mac(4), 8);
    r.ciaddr = a;
    assert_eq!(s.answer(&r, T0 + 100, &mut never).unwrap().msg.kind(), Some(NAK));
    // a REQUEST naming no address at all: nothing
    assert!(s.answer(&ask(REQUEST, mac(5), 9), T0, &mut never).is_none());
}

#[test]
fn an_address_in_use_is_set_aside() {
    let mut s = server();
    // .100 answers a ping (a printer set by hand): skipped, set aside, logged
    let mut pinged = Vec::new();
    let o = s.answer(&ask(DISCOVER, mac(1), 1), T0, &mut |a| {
        pinged.push(a);
        a == Ipv4Addr::new(192, 168, 1, 100)
    });
    assert_eq!(o.unwrap().msg.yiaddr, Ipv4Addr::new(192, 168, 1, 101));
    assert_eq!(pinged, vec![Ipv4Addr::new(192, 168, 1, 100), Ipv4Addr::new(192, 168, 1, 101)]);
    assert!(s.events.contains(&Event::InUse(Ipv4Addr::new(192, 168, 1, 100))));
    // a client DECLINEs what it got (it saw another machine answer for it, 4.4.1)
    let a = lease(&mut s, mac(2), T0);
    let mut d = ask(DECLINE, mac(2), 3);
    d.set(opt::SERVER_ID, &SRV.octets());
    d.set(opt::REQUESTED_IP, &a.octets());
    assert!(s.answer(&d, T0, &mut never).is_none());
    let next = s.answer(&ask(DISCOVER, mac(2), 4), T0 + 1, &mut never).unwrap().msg.yiaddr;
    assert!(next != a && next != Ipv4Addr::new(192, 168, 1, 100));
    // after the hold both may be given again
    s.tidy(T0 + CONFLICT_HOLD + 1);
    assert!(!s.bindings().any(|b| b.state == State::Conflict));
    // a whole pool answering: only PROBES pings, then no offer (never a ping per address)
    let mut s = server();
    let mut n = 0;
    assert!(s.answer(&ask(DISCOVER, mac(5), 5), T0, &mut |_| {
        n += 1;
        true
    })
    .is_none());
    assert_eq!(n, PROBES);
}

#[test]
fn a_full_pool_takes_back_the_longest_ended() {
    let mut cfg = Config::defaults("eth0", SRV, 24, Some(GW));
    (cfg.start, cfg.end) = (Ipv4Addr::new(192, 168, 1, 100), Ipv4Addr::new(192, 168, 1, 102));
    cfg.lease_secs = 3600;
    let mut s = Server::new(cfg, Vec::new());
    let a = lease(&mut s, mac(1), T0);
    let b = lease(&mut s, mac(2), T0 + 100);
    let _c = lease(&mut s, mac(3), T0 + 200);
    assert!(s.answer(&ask(DISCOVER, mac(4), 4), T0 + 300, &mut never).is_none());
    assert!(s.events.contains(&Event::PoolFull(mac(4))));
    // when the leases end, the first to end is given first (no tidy needed first: a full pool tidies)
    let later = T0 + 4000;
    assert_eq!(lease(&mut s, mac(4), later), a);
    assert_eq!(lease(&mut s, mac(5), later), b);
    // and the one who had it, back, gets another one (its old one is taken)
    assert_ne!(lease(&mut s, mac(1), later), a);
}

#[test]
fn a_reservation_is_kept_for_its_machine() {
    let mut cfg = Config::defaults("eth0", SRV, 24, Some(GW));
    let printer = Ipv4Addr::new(192, 168, 1, 120);
    cfg.reserved.push(Reservation { mac: mac(0x99), ip: printer, name: "printer".into() });
    let mut s = Server::new(cfg.clone(), Vec::new());
    assert_eq!(lease(&mut s, mac(0x99), T0), printer);
    // no one else is given it, even asking
    for n in 1..=30 {
        assert_ne!(lease(&mut s, mac(n), T0), printer);
    }
    // the reserved machine asking for another address is sent back to its own
    let mut r = ask(REQUEST, mac(0x99), 9);
    r.set(opt::REQUESTED_IP, &[192, 168, 1, 150]);
    assert_eq!(s.answer(&r, T0, &mut never).unwrap().msg.kind(), Some(NAK));

    // reserved after someone already has that address: they keep it until they renew, the
    // printer waits in the pool, and the next renewals put each where it belongs
    let mut s = Server::new(Config::defaults("eth0", SRV, 24, Some(GW)), Vec::new());
    let mut d = ask(DISCOVER, mac(5), 1);
    d.set(opt::REQUESTED_IP, &printer.octets());
    let o = s.answer(&d, T0, &mut never).unwrap();
    assert_eq!(o.msg.yiaddr, printer);
    let mut r = ask(REQUEST, mac(5), 1);
    r.set(opt::SERVER_ID, &SRV.octets());
    r.set(opt::REQUESTED_IP, &printer.octets());
    s.answer(&r, T0, &mut never).unwrap();
    s.cfg = cfg;
    let tmp = lease(&mut s, mac(0x99), T0 + 10);
    assert_ne!(tmp, printer);
    let mut renew = ask(REQUEST, mac(5), 2);
    renew.ciaddr = printer;
    assert_eq!(s.answer(&renew, T0 + 20, &mut never).unwrap().msg.kind(), Some(NAK), "the other machine leaves the printer's address");
    s.remove(printer);
    let mut renew = ask(REQUEST, mac(0x99), 3);
    renew.ciaddr = tmp;
    assert_eq!(s.answer(&renew, T0 + 30, &mut never).unwrap().msg.kind(), Some(NAK), "the printer leaves the pool");
    assert_eq!(lease(&mut s, mac(0x99), T0 + 31), printer);
}

#[test]
fn relays_and_inform() {
    let mut s = server();
    // a relay on this network: the answer goes to it, port 67
    let mut d = ask(DISCOVER, mac(1), 1);
    d.giaddr = Ipv4Addr::new(192, 168, 1, 2);
    assert_eq!(s.answer(&d, T0, &mut never).unwrap().to, Dest::Relay(Ipv4Addr::new(192, 168, 1, 2)));
    // a NAK through a relay carries the BROADCAST bit (4.3.2)
    let mut r = ask(REQUEST, mac(1), 2);
    r.giaddr = Ipv4Addr::new(192, 168, 1, 2);
    r.set(opt::REQUESTED_IP, &[10, 9, 9, 9]);
    let n = s.answer(&r, T0, &mut never).unwrap();
    assert_eq!((n.msg.kind(), n.msg.flags & FLAG_BROADCAST), (Some(NAK), FLAG_BROADCAST));
    // a relay from a network this server has no pool for: nothing
    let mut d = ask(DISCOVER, mac(2), 3);
    d.giaddr = Ipv4Addr::new(10, 0, 0, 1);
    assert!(s.answer(&d, T0, &mut never).is_none());
    // INFORM: the settings, no lease, straight back to its address
    let mut i = ask(INFORM, mac(3), 4);
    i.ciaddr = Ipv4Addr::new(192, 168, 1, 40);
    let a = s.answer(&i, T0, &mut never).unwrap();
    assert_eq!((a.msg.kind(), a.msg.yiaddr, a.to), (Some(ACK), Ipv4Addr::UNSPECIFIED, Dest::Unicast(Ipv4Addr::new(192, 168, 1, 40))));
    assert_eq!((a.msg.option(opt::LEASE_TIME), a.msg.addrs(opt::DNS)), (None, vec![SRV]));
    assert!(!s.bindings().any(|b| b.mac == mac(3)), "INFORM binds nothing");
    // replies and other things that are not requests: nothing
    let mut odd = ask(OFFER, mac(4), 5);
    odd.op = 2;
    assert!(s.answer(&odd, T0, &mut never).is_none());
}

#[test]
fn the_leases_file_and_the_names() {
    let mut s = server();
    let mut d = ask(DISCOVER, mac(1), 1);
    d.set(opt::HOSTNAME, "เครื่องของน้อย".as_bytes());
    s.answer(&d, T0, &mut never).unwrap();
    let a = lease(&mut s, mac(2), T0);
    s.binding_mut(a).unwrap().name = "noi".into();
    let b = lease(&mut s, mac(3), T0 + 50);
    s.binding_mut(b).unwrap().name = "noi".into();
    let text = leases_text(s.bindings());
    assert!(!text.contains(&mac_text(&mac(1))), "an offer is not written");
    let back = parse_leases(&format!("{text}garbage line\n1.2.3.4 zz:zz 01 5 bound x\n"));
    let mut written: Vec<Binding> = s.bindings().filter(|b| b.state != State::Offered).cloned().collect();
    written.sort_by_key(|b| u32::from(b.ip));
    assert_eq!(back, written);
    // names: the newest lease of a name wins; reservations with names come first
    let mut cfg = s.cfg.clone();
    cfg.reserved.push(Reservation { mac: mac(0x99), ip: Ipv4Addr::new(192, 168, 1, 120), name: "printer".into() });
    assert_eq!(names(&cfg, back.iter(), T0 + 60), vec![("printer".into(), Ipv4Addr::new(192, 168, 1, 120)), ("noi".into(), b)]);
    // names a client gives, as DNS labels
    assert_eq!(label("Somchai_PC.local"), "somchai-pc");
    assert_eq!(label("เครื่องของน้อย"), "");
    assert_eq!(label("--x--"), "x");
    assert_eq!(label(&"a".repeat(80)).len(), 63);
}

#[test]
fn tidy_ends_and_forgets() {
    let mut s = server();
    let a = lease(&mut s, mac(1), T0);
    s.answer(&ask(DISCOVER, mac(2), 2), T0, &mut never).unwrap();
    s.tidy(T0 + 8 * 3600 + 1);
    let left: Vec<&Binding> = s.bindings().collect();
    assert_eq!(left.len(), 1, "the offer went");
    assert_eq!((left[0].ip, left[0].state), (a, State::Released));
    s.tidy(T0 + 8 * 3600 + FORGET_AFTER + 2);
    assert_eq!(s.bindings().count(), 0, "forgotten after 30 days");
}

#[test]
fn a_big_pool_stays_quick() {
    // a /16 with 20 000 leases: each new client is one pass over the pool, not one per address
    let mut cfg = Config::defaults("eth0", Ipv4Addr::new(10, 0, 0, 1), 16, None);
    (cfg.start, cfg.end) = (Ipv4Addr::new(10, 0, 0, 2), Ipv4Addr::new(10, 0, 255, 254));
    let mut s = Server::new(cfg, Vec::new());
    let start = std::time::Instant::now();
    for n in 0..20_000u32 {
        let m = [0x52, 0x54, 0, (n >> 16) as u8, (n >> 8) as u8, n as u8];
        lease(&mut s, m, T0);
    }
    let took = start.elapsed();
    assert_eq!(s.active(T0).len(), 20_000);
    let ips: HashSet<Ipv4Addr> = s.active(T0).iter().map(|b| b.ip).collect();
    assert_eq!(ips.len(), 20_000, "no address twice");
    // one pass a message: well under a second even unoptimised
    assert!(took.as_secs() < 5, "{took:?}");
}

#[test]
fn what_the_daemon_reads_and_sends() {
    // /proc/net/route as the kernel prints it: eth0's default route via 192.168.1.1 (flags 0003)
    let route = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
                 eth0\t0001A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0\n\
                 eth0\t00000000\t0101A8C0\t0003\t0\t0\t0\t00000000\t0\t0\t0\n";
    assert_eq!(default_route(route), Some(("eth0".to_string(), GW)));
    assert_eq!(default_route("Iface\n"), None);
    assert_eq!(interface_of("# x\nrange = a b\n interface = eth1 # the office\n").as_deref(), Some("eth1"));
    assert_eq!(interface_of("interface =\n"), None);
    // ARP (RFC 826): who has .100, tell .10
    let req = arp_request(&mac(9), SRV, Ipv4Addr::new(192, 168, 1, 100));
    assert_eq!(&req[..8], &[0, 1, 8, 0, 6, 4, 0, 1]);
    assert_eq!((&req[8..14], &req[14..18], &req[18..24], &req[24..28]), (&mac(9)[..], &[192, 168, 1, 10][..], &[0u8; 6][..], &[192, 168, 1, 100][..]));
    let mut reply = req;
    reply[7] = 2;
    reply[14..18].copy_from_slice(&[192, 168, 1, 100]);
    assert_eq!(arp_sender(&reply), Some(Ipv4Addr::new(192, 168, 1, 100)));
    // a probe from 0.0.0.0 (RFC 5227) says nothing is in use; a short packet is nothing
    let mut probe_pkt = req;
    probe_pkt[14..18].fill(0);
    assert_eq!(arp_sender(&probe_pkt), None);
    assert_eq!(arp_sender(&req[..20]), None);
    // another server's offer to our probe; our own is not another
    let p = probe(mac(9), 77);
    assert_eq!((p.kind(), p.flags & FLAG_BROADCAST != 0), (Some(DISCOVER), true));
    let mut offer = Message::new(2, 77, mac(9));
    offer.set(opt::MESSAGE_TYPE, &[OFFER]);
    offer.set(opt::SERVER_ID, &GW.octets());
    assert_eq!(other_server(&offer, 77, SRV, GW), Some(GW));
    assert_eq!(other_server(&offer, 78, SRV, GW), None, "another probe's");
    offer.set(opt::SERVER_ID, &SRV.octets());
    assert_eq!(other_server(&offer, 77, SRV, SRV), None);
    // the names file
    assert_eq!(names_text(&[("noi".into(), Ipv4Addr::new(192, 168, 1, 100))]), "noi 192.168.1.100\n");
}

#[test]
fn the_journal_on_top_of_the_leases_file() {
    // the leases file, then lines appended as leases changed: the last line for an address wins,
    // and a client that moved is at its new address only
    let base = "# phai-dhcp serve\n192.168.1.100 52:54:00:00:00:01 01525400000001 1800003600 bound noi\n";
    let journal = "192.168.1.100 52:54:00:00:00:01 01525400000001 1800000500 released noi\n\
                   192.168.1.101 52:54:00:00:00:01 01525400000001 1800007200 bound noi\n\
                   192.168.1.1";
    let s = Server::new(server().cfg, parse_leases(&format!("{base}{journal}")));
    let v: Vec<&Binding> = s.bindings().collect();
    assert_eq!(v.len(), 1, "a line cut short by a crash is skipped");
    assert_eq!((v[0].ip, v[0].state, v[0].until), (Ipv4Addr::new(192, 168, 1, 101), State::Bound, 1_800_007_200));
    assert_eq!(lease_line(v[0]).unwrap(), "192.168.1.101 52:54:00:00:00:01 01525400000001 1800007200 bound noi\n");
}
