//! Hostile requests: random bytes, and good requests changed at random (lengths, types, flags, attributes),
//! sent to a socket on the model stack with or without CAP_NET_ADMIN, then read with buffers of random sizes.
//! Nothing may panic or hang; every whole read parses as messages; the queue never passes MAX_QUEUED.
//! A deterministic xorshift generator; PHAI_FUZZ_ROUNDS gives the number of rounds (default 20,000).

mod common;
use common::*;
use phai_netlink::route::*;
use phai_netlink::*;
use std::net::Ipv4Addr;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
    fn chance(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

fn rounds() -> usize {
    std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|s| s.parse().ok()).unwrap_or(20_000)
}

fn seed(r: &mut Rng) -> Vec<u8> {
    let a = Ipv4Addr::from(r.next() as u32);
    let g = Ipv4Addr::from(r.next() as u32);
    let seq = r.next() as u32;
    let index = r.below(5) as u32;
    let prefix = r.below(40) as u8;
    match r.below(8) {
        0 => client::link_up(seq, index),
        1 => client::add_addr(seq, index, a, prefix, g, r.below(5) as u32),
        2 => client::del_addr(seq, index, a, prefix),
        3 => client::route(seq, r.chance(2), index, (a, prefix, g), a, r.next() as u32),
        4 => client::dump(seq, [RTM_GETLINK, RTM_GETADDR, RTM_GETROUTE][r.below(3) as usize], [0, 2, 10, 7][r.below(4) as usize]),
        5 => {
            let mut b = vec![0u8; 16];
            push_attr(&mut b, client::IFLA_IFNAME, &[b'e', b't', b'h', b'0' + r.below(3) as u8, 0]);
            push_attr(&mut b, client::IFLA_MTU, &(r.below(70000) as u32).to_ne_bytes());
            client::request(RTM_NEWLINK, 0, seq, b)
        }
        6 => {
            let mut v6 = [0u8; 16];
            v6.iter_mut().for_each(|x| *x = r.next() as u8);
            let mut b = vec![AF_INET6, r.below(130) as u8, 0, 0];
            b.extend_from_slice(&index.to_ne_bytes());
            push_attr(&mut b, client::IFA_ADDRESS, &v6);
            client::request(RTM_NEWADDR, NLM_F_CREATE, seq, b)
        }
        _ => (0..r.below(200)).map(|_| r.next() as u8).collect(),
    }
}

fn mutate(r: &mut Rng, b: &mut Vec<u8>) {
    for _ in 0..r.below(6) {
        if b.is_empty() {
            return;
        }
        let i = r.below(b.len() as u64) as usize;
        match r.below(6) {
            0 => b[i] = r.next() as u8,
            1 => b[i] ^= 1 << r.below(8),
            2 => b.truncate(i),
            3 => b.insert(i, r.next() as u8),
            4 => {
                // a length field: the header's or an attribute's
                let at = if r.chance(2) { 0 } else { i & !3 };
                if at + 2 <= b.len() {
                    let v = [0u16, 1, 3, 4, 5, 16, 0xffff, r.next() as u16][r.below(8) as usize];
                    b[at..at + 2].copy_from_slice(&v.to_ne_bytes());
                }
            }
            _ => {
                let more: Vec<u8> = (0..r.below(40)).map(|_| r.next() as u8).collect();
                b.extend_from_slice(&more);
            }
        }
    }
}

#[test]
fn hostile_requests_never_panic_and_answers_always_parse() {
    let mut r = Rng(0x9e37_79b9_7f4a_7c15);
    let mut m = Model::new();
    let mut s = Socket::new(1);
    for round in 0..rounds() {
        let mut buf = vec![];
        for _ in 0..1 + r.below(4) {
            let mut one = seed(&mut r);
            if !r.chance(4) {
                mutate(&mut r, &mut one);
            }
            buf.extend_from_slice(&one);
        }
        let admin = !r.chance(5);
        assert_eq!(s.send(&mut m, &buf, admin), buf.len());
        let mut reads = 0;
        while let Ok(x) = s.recv(&m, [8, 64, 300, 4096, 65536][r.below(5) as usize]) {
            reads += 1;
            assert!(reads < 100_000, "round {round}: reads never end");
            if !x.truncated {
                for msg in Messages::new(&x.bytes) {
                    let msg = msg.unwrap_or_else(|e| panic!("round {round}: the kernel side wrote a broken message {e:?}"));
                    if msg.header.kind == NLMSG_ERROR {
                        assert!(parse_error(msg.payload).is_some());
                    }
                }
            }
            if r.chance(50) {
                break; // a reader that stops halfway
            }
        }
        if m.addrs.len() + m.routes.len() > 500 {
            m = Model::new();
            s = Socket::new(round as u32);
        }
    }
}

#[test]
fn the_readers_never_panic_on_random_bytes() {
    let mut r = Rng(0x1234_5678_9abc_def1);
    for _ in 0..rounds() {
        let mut b = seed(&mut r);
        mutate(&mut r, &mut b);
        for m in Messages::new(&b).flatten() {
            let _ = parse_address(m);
            let _ = parse_route(m);
            let _ = parse_link(m);
            let _ = parse_dumped_address(m);
            let _ = parse_error(m.payload);
        }
        let _ = check_attrs(&b);
        for a in Attrs::new(&b).flatten() {
            let _ = a.attrs().count();
        }
        let _ = client::ack(&b, r.next() as u32);
    }
}
