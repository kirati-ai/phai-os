//! A DHCP server for tests only (RFC 2131 4.3: OFFER for a DISCOVER, ACK for a REQUEST), to give
//! phai-dhcp an address on a network QEMU does not make: a Wi-Fi test network between two
//! mac80211_hwsim radios (phai-wifi, 2026-12-06). It answers one client by its MAC address,
//! offering .50 of the server's /24 with the server as router and DNS, and sends to the /24's
//! broadcast address (phai-dhcp reads its replies from a packet socket, before it has an address).
//!
//!   test-server SERVER_ADDR CLIENT_MAC     e.g. test-server 10.9.0.1 02:00:00:00:00:00

use phai_dhcp::{Message, ACK, CLIENT_PORT, DISCOVER, OFFER, REQUEST, SERVER_PORT};
use std::net::{Ipv4Addr, UdpSocket};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(server), Some(mac)) = (args.first().and_then(|a| a.parse::<Ipv4Addr>().ok()), args.get(1)) else {
        eprintln!("usage: test-server SERVER_ADDR CLIENT_MAC");
        std::process::exit(2);
    };
    let mac: Vec<u8> = mac.split(':').filter_map(|h| u8::from_str_radix(h, 16).ok()).collect();
    let o = server.octets();
    let offer = Ipv4Addr::new(o[0], o[1], o[2], 50);
    let bcast = Ipv4Addr::new(o[0], o[1], o[2], 255);
    let sock = UdpSocket::bind(("0.0.0.0", SERVER_PORT)).expect("port 67");
    sock.set_broadcast(true).unwrap();
    let mut buf = [0u8; 1500];
    loop {
        let Ok((n, _)) = sock.recv_from(&mut buf) else { continue };
        let Ok(m) = Message::parse(&buf[..n]) else { continue };
        if m.op != 1 || m.chaddr[..] != mac[..] {
            continue;
        }
        let kind = match m.kind() {
            Some(DISCOVER) => OFFER,
            Some(REQUEST) => ACK,
            _ => continue,
        };
        let mut r = Message::new(2, m.xid, m.chaddr);
        r.flags = m.flags;
        r.yiaddr = offer;
        r.siaddr = server;
        r.set(53, &[kind]);
        r.set(54, &server.octets());
        r.set(51, &3600u32.to_be_bytes());
        r.set(1, &[255, 255, 255, 0]);
        r.set(3, &server.octets());
        r.set(6, &server.octets());
        let _ = sock.send_to(&r.to_bytes(), (bcast, CLIENT_PORT));
        println!("test-server: {} {offer} to {:02x?}", if kind == OFFER { "OFFER" } else { "ACK" }, m.chaddr);
    }
}
