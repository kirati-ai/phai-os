//! Every request phai-dhcp makes: since 11d108d phai-dhcp re-exports these builders (one copy), so the first test
//! only checks that the re-export is the same functions; each reads back here with
//! the values it was made from; done on the model stack, phai-dhcp's own `ack` reads the answers.

mod common;
use common::*;
use phai_dhcp::netlink as dhcp;
use phai_netlink::route::*;
use phai_netlink::*;
use std::net::Ipv4Addr;

const ME: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 50);
const BRD: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 255);
const GW: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 1);

fn one(b: &[u8]) -> Message<'_> {
    let mut it = Messages::new(b);
    let m = it.next().unwrap().unwrap();
    assert!(it.next().is_none());
    m
}

#[test]
fn the_same_bytes_as_phai_dhcp() {
    for seq in [0, 1, 77, u32::MAX] {
        for index in [1, 2, 9, u32::MAX] {
            assert_eq!(client::link_up(seq, index), dhcp::link_up(seq, index));
            for prefix in [0, 8, 24, 32] {
                for valid in [1, 3600, u32::MAX] {
                    assert_eq!(client::add_addr(seq, index, ME, prefix, BRD, valid), dhcp::add_addr(seq, index, ME, prefix, BRD, valid));
                }
                assert_eq!(client::del_addr(seq, index, ME, prefix), dhcp::del_addr(seq, index, ME, prefix));
            }
            for r in [(Ipv4Addr::UNSPECIFIED, 0, GW), (Ipv4Addr::new(10, 0, 0, 0), 8, GW), (GW, 32, Ipv4Addr::UNSPECIFIED)] {
                for add in [true, false] {
                    assert_eq!(client::route(seq, add, index, r, ME, 1002), dhcp::route(seq, add, index, r, ME, 1002));
                }
            }
        }
    }
    assert_eq!(client::RTM_NEWADDR, dhcp::RTM_NEWADDR);
    assert_eq!(NLM_F_CREATE | NLM_F_REPLACE, dhcp::NLM_F_CREATE | dhcp::NLM_F_REPLACE);
}

#[test]
fn read_back_with_the_values_they_were_made_from() {
    let b = dhcp::add_addr(9, 2, ME, 24, BRD, 3600);
    let m = one(&b);
    assert_eq!((m.header.kind, m.header.seq, m.header.pid), (RTM_NEWADDR, 9, 0));
    assert_eq!(m.header.flags, NLM_F_REQUEST | NLM_F_ACK | NLM_F_CREATE | NLM_F_REPLACE);
    let a = parse_address(m).unwrap();
    assert_eq!((a.index, a.prefix, a.local, a.peer), (2, 24, Ip::V4(ME.octets()), Ip::V4(ME.octets())));
    assert_eq!(a.broadcast, Some(Ip::V4(BRD.octets())));
    assert_eq!((a.preferred, a.valid), (3600, 3600));
    assert_eq!(a.flags & IFA_F_PERMANENT, 0);

    let a = parse_address(one(&dhcp::del_addr(3, 2, ME, 24))).unwrap();
    assert_eq!((a.index, a.prefix, a.local, a.valid), (2, 24, Ip::V4(ME.octets()), FOREVER));

    let r = parse_route(one(&dhcp::route(4, true, 2, (Ipv4Addr::UNSPECIFIED, 0, GW), ME, 1002))).unwrap();
    assert_eq!((r.family, r.dst_len, r.dst, r.table), (AF_INET, 0, Ip::V4([0; 4]), 254));
    assert_eq!((r.gateway, r.oif, r.priority, r.prefsrc), (Some(Ip::V4(GW.octets())), Some(2), 1002, Some(Ip::V4(ME.octets()))));
    assert_eq!((r.protocol, r.scope, r.kind), (client::RTPROT_DHCP, client::RT_SCOPE_UNIVERSE, client::RTN_UNICAST));

    let r = parse_route(one(&dhcp::route(5, true, 2, (GW, 32, Ipv4Addr::UNSPECIFIED), ME, 7))).unwrap();
    assert_eq!((r.dst, r.dst_len, r.gateway, r.scope), (Ip::V4(GW.octets()), 32, None, client::RT_SCOPE_LINK));

    let r = parse_route(one(&dhcp::route(6, false, 2, (Ipv4Addr::new(10, 0, 0, 0), 8, GW), ME, 7))).unwrap();
    assert_eq!((r.dst_len, r.prefsrc, r.priority), (8, None, 7));
    assert_eq!(one(&dhcp::route(6, false, 2, (Ipv4Addr::new(10, 0, 0, 0), 8, GW), ME, 7)).header.kind, RTM_DELROUTE);
}

#[test]
fn a_lease_from_start_to_end_and_phai_dhcps_ack_reads_the_answers() {
    let mut m = Model::new();
    let mut s = Socket::new(4321);
    let ask = |m: &mut Model, s: &mut Socket, b: Vec<u8>, seq: u32| {
        s.send(m, &b, true);
        let r = s.recv(m, 8192).unwrap();
        assert!(!r.truncated);
        let ours = client::ack(&r.bytes, seq);
        assert_eq!(ours, dhcp::ack(&r.bytes, seq));
        ours.unwrap()
    };
    assert_eq!(ask(&mut m, &mut s, dhcp::link_up(1, 2), 1), Ok(()));
    assert_eq!(m.links[1].flags & 1, 1);
    assert_eq!(ask(&mut m, &mut s, dhcp::add_addr(2, 2, ME, 24, BRD, 86400), 2), Ok(()));
    assert_eq!(ask(&mut m, &mut s, dhcp::add_addr(3, 2, ME, 24, BRD, 600), 3), Ok(()), "a renewal replaces");
    assert_eq!((m.addrs.len(), m.addrs[0].valid), (1, 600));
    assert_eq!(ask(&mut m, &mut s, dhcp::route(4, true, 2, (GW, 32, Ipv4Addr::UNSPECIFIED), ME, 1002), 4), Ok(()));
    assert_eq!(ask(&mut m, &mut s, dhcp::route(5, true, 2, (Ipv4Addr::UNSPECIFIED, 0, GW), ME, 1002), 5), Ok(()));
    assert_eq!(m.routes.len(), 2);
    assert_eq!(ask(&mut m, &mut s, dhcp::route(6, false, 2, (Ipv4Addr::UNSPECIFIED, 0, GW), ME, 1002), 6), Ok(()));
    assert_eq!(ask(&mut m, &mut s, dhcp::route(7, false, 2, (Ipv4Addr::UNSPECIFIED, 0, GW), ME, 1002), 7), Err(3));
    assert_eq!(ask(&mut m, &mut s, dhcp::del_addr(8, 2, ME, 24), 8), Ok(()));
    assert_eq!(ask(&mut m, &mut s, dhcp::del_addr(9, 2, ME, 24), 9), Err(EADDRNOTAVAIL));
    assert_eq!(ask(&mut m, &mut s, dhcp::link_up(10, 99), 10), Err(ENODEV));
    // Without CAP_NET_ADMIN.
    s.send(&mut m, &dhcp::add_addr(11, 2, ME, 24, BRD, 60), false);
    assert_eq!(dhcp::ack(&s.recv(&m, 8192).unwrap().bytes, 11), Some(Err(EPERM)));
    assert!(m.addrs.is_empty());
}
