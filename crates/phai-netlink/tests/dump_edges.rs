mod common;
use common::*;
use phai_netlink::route::*;
use phai_netlink::*;

fn dump_req(kind: u16, seq: u32, body: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.begin(kind, NLM_F_REQUEST | NLM_F_DUMP, seq, 0);
    w.push(body);
    w.into_bytes()
}

fn populated_model() -> Model {
    use core::net::Ipv4Addr;
    let mut m = Model::new();
    // Add one IPv4 address and one route so GETADDR/GETROUTE dumps return real items before DONE.
    let addr_req = client::add_addr(10, 2, Ipv4Addr::new(192, 168, 1, 10), 24, Ipv4Addr::new(192, 168, 1, 255), 7200);
    let mut s = Socket::new(1);
    s.send(&mut m, &addr_req, true);
    let _ = drain(&mut s, &m);

    let r = (Ipv4Addr::UNSPECIFIED, 0, Ipv4Addr::new(192, 168, 1, 1));
    let route_req = client::route(11, true, 2, r, Ipv4Addr::UNSPECIFIED, 100);
    s.send(&mut m, &route_req, true);
    let _ = drain(&mut s, &m);
    m
}

#[test]
fn dump_getlink_getaddr_getroute_return_entries_and_end_with_done() {
    let mut m = populated_model();
    let mut s = Socket::new(7);

    // RTM_GETLINK dump
    s.send(&mut m, &dump_req(RTM_GETLINK, 1, &[0u8; 16]), true);
    let links = drain(&mut s, &m);
    assert!(links.iter().filter(|(h, _)| h.kind == RTM_NEWLINK).count() >= 1);
    assert_eq!(links.last().unwrap().0.kind, NLMSG_DONE);
    assert_eq!(links.last().unwrap().0.seq, 1);

    // RTM_GETADDR dump (non-empty)
    s.send(&mut m, &dump_req(RTM_GETADDR, 2, &[AF_UNSPEC, 0, 0, 0, 0, 0, 0, 0]), true);
    let addrs = drain(&mut s, &m);
    assert!(addrs.iter().filter(|(h, _)| h.kind == RTM_NEWADDR).count() >= 1);
    assert_eq!(addrs.last().unwrap().0.kind, NLMSG_DONE);
    assert_eq!(addrs.last().unwrap().0.seq, 2);

    // RTM_GETROUTE dump (non-empty)
    s.send(&mut m, &dump_req(RTM_GETROUTE, 3, &[AF_UNSPEC; 12]), true);
    let routes = drain(&mut s, &m);
    assert!(routes.iter().filter(|(h, _)| h.kind == RTM_NEWROUTE).count() >= 1);
    assert_eq!(routes.last().unwrap().0.kind, NLMSG_DONE);
    assert_eq!(routes.last().unwrap().0.seq, 3);
}

#[test]
fn small_reader_buffer_delivers_every_link_before_done() {
    let mut m = populated_model();
    let mut s = Socket::new(9);

    s.send(&mut m, &dump_req(RTM_GETLINK, 41, &[0u8; 16]), true);
    let full_count = drain(&mut s, &m).iter().filter(|(h, _)| h.kind == RTM_NEWLINK).count();
    assert!(full_count >= 1);

    s.send(&mut m, &dump_req(RTM_GETLINK, 42, &[0u8; 16]), true);
    let mut small_count = 0usize;
    let mut got_done = false;
    for _ in 0..32 {
        let Ok(rec) = s.recv(&m, 128) else { break };
        if rec.bytes.is_empty() {
            break;
        }
        for res in Messages::new(&rec.bytes) {
            let msg = res.unwrap();
            if msg.header.kind == RTM_NEWLINK {
                small_count += 1;
            } else if msg.header.kind == NLMSG_DONE {
                got_done = true;
            }
        }
        if got_done {
            break;
        }
    }
    assert!(got_done, "dump must finish with NLMSG_DONE across small buffers");
    assert_eq!(small_count, full_count, "every link must arrive across small buffers");
}

#[test]
fn a_request_of_no_length_is_passed_over_in_silence() {
    let mut m = Model::new();
    let mut s = Socket::new(11);
    let mut req = client::link_up(77, 2);
    // Corrupt nlmsg_len to be smaller than HDR_LEN (16).
    req[0..4].copy_from_slice(&8u32.to_le_bytes());
    s.send(&mut m, &req, true);
    assert!(!s.readable());
    assert_eq!(drain(&mut s, &m), vec![]);
}

/// MSG_PEEK: at every step, with buffers of every size, what is looked at is what is then read, and looking takes nothing.
#[test]
fn what_is_looked_at_is_what_is_then_read() {
    let mut m = populated_model();
    for max in [1, 16, 40, 100, 1000, 1 << 16] {
        let mut s = Socket::new(9);
        s.send(&mut m, &client::link_up(1, 2), true);
        s.send(&mut m, &client::link_up(2, 99), true);
        s.send(&mut m, &dump_req(RTM_GETADDR, 3, &[0u8; 8]), true);
        let mut reads = 0;
        loop {
            let (a, b) = (s.peek(&m, max), s.peek(&m, max));
            assert_eq!(a.is_ok(), s.readable());
            let r = s.recv(&m, max);
            assert_eq!((&a, &b), (&r, &r), "{max}");
            if r.is_err() {
                assert_eq!(r, Err(EAGAIN));
                break;
            }
            reads += 1;
            assert!(reads < 1000);
        }
        assert!(reads >= 1);
    }
    // too many answers: said once, by a look too
    let mut s = Socket::new(9);
    for i in 0..MAX_QUEUED as u32 + 2 {
        s.send(&mut m, &client::link_up(i, 2), true);
    }
    assert_eq!(s.peek(&m, 100), Err(ENOBUFS));
    assert!(s.peek(&m, 100).is_ok() && s.recv(&m, 100).is_ok());
}
