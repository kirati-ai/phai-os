//! Hostile bytes at both doors: rule sets written by someone who wants the kernel to fall (the `filterdoor`
//! target), and datagrams from the network (the `filter` target). Nothing may panic or hang; a set the door
//! takes must give back the same bytes when written again; a refused set changes nothing; after every few
//! packets the connection table must agree with itself. A deterministic xorshift generator; PHAI_FUZZ_ROUNDS
//! gives the number of rounds of each (defaults keep each test under a few seconds in debug).

mod common;
use common::random::*;
use common::*;
use phai_filter::door;
use phai_filter::rules::tcp as f;
use phai_filter::*;

fn mutate(r: &mut Rng, b: &mut Vec<u8>) {
    for _ in 0..1 + r.below(4) {
        if b.is_empty() {
            b.push(r.next() as u8);
            continue;
        }
        let i = r.below(b.len() as u64) as usize;
        match r.below(6) {
            0 => b[i] = r.next() as u8,
            1 => b[i] ^= 1 << r.below(8),
            2 => b.truncate(i),
            3 => b.insert(i, r.next() as u8),
            4 => b[i] = r.pick(&[0, 1, 2, 3, 4, 6, 0x7f, 0x80, 0xff]),
            _ => {
                let n = r.below(80) as usize;
                b.extend((0..n).map(|_| r.next() as u8));
            }
        }
    }
}


#[test]
fn fuzz_filterdoor() {
    let rounds = rounds(30_000);
    let mut r = Rng(0xdead_beef_1234_5678);
    let mut fl = Filter::new(Config::default());
    let mut taken = 0;
    for i in 0..rounds {
        let n = r.below(20) as usize;
        let set = random_set(&mut r, n);
        let mut b = door::encode(&set);
        if i % 4 != 0 {
            mutate(&mut r, &mut b);
        }
        if r.chance(50) {
            b = (0..r.below(200)).map(|_| r.next() as u8).collect();
            if b.len() >= 4 {
                b[..4].copy_from_slice(&door::MAGIC);
            }
        }
        let before = fl.counters().generation;
        let rules_before = fl.set().clone();
        match fl.load(Caps::ADMIN, &b) {
            Ok(g) => {
                taken += 1;
                assert_eq!(g, before + 1);
                assert_eq!(door::encode(fl.set()), b, "a set taken is written back byte for byte");
            }
            Err(_) => {
                assert_eq!(fl.counters().generation, before);
                assert_eq!(fl.set(), &rules_before, "a refused set changes nothing");
            }
        }
        // the counters' own reader takes what the kernel writes
        if i % 64 == 0 {
            let c = fl.counters();
            assert_eq!(door::Counters::decode(&c.encode()), Some(c));
        }
    }
    assert!(taken > rounds / 5, "only {taken} sets taken");
    println!("{rounds} sets, {taken} taken");
}

fn seed_packet(r: &mut Rng) -> Vec<u8> {
    let me = Ip::V4([192, 168, 1, 10]);
    let you = Ip::V4([192, 168, 1, 77]);
    let me6 = Ip::V6(v6("fd00::10"));
    let you6 = Ip::V6(v6("fe80::77"));
    let (a, b) = if r.chance(2) { (you, me) } else { (you6, me6) };
    let (a, b) = if r.chance(3) { (b, a) } else { (a, b) };
    let port = r.pick(&[22u16, 80, 443, 53, 9]);
    match r.below(5) {
        0 => tcp(a, b, 40000 + r.below(4) as u16, port, r.next() as u32, r.next() as u32, r.next() as u8 & 0x3f, &[1, 2, 3]),
        1 => udp(a, b, 5000, port, b"hello"),
        2 => icmp(a, b, r.pick(&[1, 64, 255]), r.pick(&[0, 3, 8, 1, 2, 128, 129, 135, 143]), r.below(5) as u8, [0, 1, 0, 1], &[0x45; 40]),
        3 => {
            // an error quoting a packet of ours
            let inner = tcp(b, a, port, 40000, 1, 0, f::SYN, &[]);
            let kind = if matches!(a, Ip::V4(_)) { 3 } else { 1 };
            icmp(a, b, 64, kind, r.below(5) as u8, [0; 4], &inner)
        }
        _ => {
            let mut p = udp(a, b, 1, port, b"x");
            if r.chance(2) {
                p[0] = 0x46; // an option word for IPv4, a wrong version for nothing
            }
            p
        }
    }
}

#[test]
fn fuzz_filter_packets() {
    let rounds = rounds(200_000);
    let mut r = Rng(0x0123_4567_89ab_cdef);
    let cfg = Config { conntrack: conntrack_small(), ..Default::default() };
    let mut fl = Filter::new(cfg);
    fl.load_set(Caps::ADMIN, random_set(&mut r, 50)).unwrap();
    let mut now = 0u64;
    let mut bad = 0;
    for i in 0..rounds {
        let mut b = seed_packet(&mut r);
        if !r.chance(4) {
            mutate(&mut r, &mut b);
        }
        if r.chance(100) {
            b = (0..r.below(120)).map(|_| r.next() as u8).collect();
        }
        now += r.below(50);
        let dir = if r.chance(2) { Dir::In } else { Dir::Out };
        let action = fl.check(now, dir, b"eth0", &b);
        if action == Action::Reject
            && let Some(a) = fl.reject_reply(now, &b, false) {
                assert!(checksums_hold(&a), "an answer with a wrong checksum for {b:02x?}");
                Packet::parse(Dir::Out, [0; 16], &a).expect("an answer we can read");
            }
        if let Err(e) = Packet::parse(dir, [0; 16], &b) {
            assert_ne!(action, Action::Accept, "{e:?} accepted");
            bad += 1;
        }
        if i % 500 == 0 {
            fl.table().check().unwrap();
            assert!(fl.table().len() <= 512);
        }
        if i % 20_000 == 0 {
            fl.load_set(Caps::ADMIN, random_set(&mut r, 50)).unwrap();
        }
    }
    fl.table().check().unwrap();
    println!("{rounds} packets, {bad} unreadable, counters {:?}", fl.counters());
}

fn conntrack_small() -> conntrack::Config {
    conntrack::Config { max: 512, ..Default::default() }
}
