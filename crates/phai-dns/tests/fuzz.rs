//! The stub resolver's certificate, fuzzing: answers mutated from real-looking ones (CNAME chains,
//! pointers, many records) through everything the stub does with an answer: the reader, the check
//! that it answers the question, the CNAME chain, the cache (put, then get with TTLs lowered).
//! None may panic or spin. More rounds:
//! PHAI_FUZZ_ROUNDS=1000000 cargo test -p phai-dns --release --test fuzz

use phai_discover::dns::{self, Data, Message, Name, Question, Record};
use phai_dns::stub::{answers, chain, edns_of, with_edns};
use phai_dns::{Cache, Key};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn seeds() -> Vec<Vec<u8>> {
    let q = |n: &str, t| vec![Question { name: Name::new(n), qtype: t, unicast: false }];
    let r = |n: &str, d| Record { name: Name::new(n), flush: false, ttl: 300, data: d };
    let a = |x| Data::A(Ipv4Addr::new(192, 0, 2, x));
    let mut out = vec![
        Message { id: 7, flags: 0x8180, questions: q("www.shop.example", 1), answers: vec![r("www.shop.example", Data::Cname(Name::new("edge.cdn.example"))), r("edge.cdn.example", a(9))], ..Message::default() }.to_bytes(),
        Message { id: 7, flags: 0x8180, questions: q("big.example", 28), answers: (0..30).map(|i| r("big.example", Data::Aaaa(format!("2001:db8::{i}").parse().unwrap()))).collect(), ..Message::default() }.to_bytes(),
        Message { id: 7, flags: 0x8183, questions: q("gone.example", 1), ..Message::default() }.to_bytes(),
        Message { id: 7, flags: 0x8180, questions: q("l1.example", 1), answers: vec![r("l1.example", Data::Cname(Name::new("l2.example"))), r("l2.example", Data::Cname(Name::new("l1.example")))], ..Message::default() }.to_bytes(),
    ];
    // compressed by hand: www.example.com CNAME (pointer to example.com), example.com A
    let mut b = vec![0, 7, 0x81, 0x80, 0, 1, 0, 2, 0, 0, 0, 0];
    b.extend_from_slice(b"\x03www\x07example\x03com\x00\x00\x01\x00\x01");
    b.extend_from_slice(&[0xC0, 12, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2, 0xC0, 16]);
    b.extend_from_slice(&[0xC0, 16, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 192, 0, 2, 1]);
    out.push(b);
    out
}

const SPECIAL: &[u8] = b"\x00\x01\x05\x1c\xc0\xff\x3f\x40\x80\x0c\x10";

fn mutate(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    let mut b = seed.to_vec();
    let changes = if rng.below(2) == 0 { 1 } else { 1 + rng.below(6) };
    for _ in 0..changes {
        let at = if b.is_empty() { 0 } else { rng.below(b.len() + 1) };
        let byte = if rng.below(2) == 0 { SPECIAL[rng.below(SPECIAL.len())] } else { rng.next() as u8 };
        // changed in place most often: lengths stay right, so the reader goes deep
        match rng.below(9) {
            0..=4 if at < b.len() => b[at] = byte,
            5 => b.insert(at, byte),
            6 if at < b.len() => {
                b.remove(at);
            }
            7 => {
                let n = if rng.below(4) == 0 { rng.below(600) } else { 1 + rng.below(4) };
                b.splice(at..at, std::iter::repeat_n(byte, n));
            }
            _ => b.truncate(at),
        }
    }
    b
}

#[test]
fn no_answer_panics_or_spins() {
    let rounds: usize = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(20_000);
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let seeds = seeds();
    let mut cache = Cache::new(64);
    let mut slowest = Duration::ZERO;
    let mut read = 0;
    for i in 0..rounds {
        let input = if rng.below(10) == 0 { (0..rng.below(1500)).map(|_| rng.next() as u8).collect() } else {
            let k = rng.below(seeds.len());
            mutate(&mut rng, &seeds[k])
        };
        let started = Instant::now();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let Ok(m) = dns::parse(&input) else { return false };
            let Some(q0) = m.questions.first() else { return true };
            let query = Message { id: m.id, flags: 0x0100, questions: vec![q0.clone()], ..Message::default() };
            let _ = answers(&query, &m);
            let _ = edns_of(&m);
            let _ = dns::parse(&with_edns(&input));
            for t in [dns::TYPE_A, dns::TYPE_AAAA] {
                let _ = chain(&m, &q0.name, t);
            }
            let key = Key { name: q0.name.to_text().to_ascii_lowercase(), qtype: q0.qtype, class: 1, edns: false, dnssec: false };
            cache.put(key.clone(), &input, i as u64);
            if let Some(b) = cache.get(&key, i as u64 + 1) {
                // what the cache gives back reads as a message again
                assert!(dns::parse(&b).is_ok(), "the cache gave back {b:?} ({:?}) for {key:?}", dns::parse(&b).err());
            }
            true
        }));
        assert!(outcome.is_ok(), "round {i} panicked on {input:?}");
        read += outcome.unwrap_or(false) as usize;
        slowest = slowest.max(started.elapsed());
        assert!(cache.len() <= 64);
    }
    assert!(slowest < Duration::from_secs(1), "the slowest answer took {slowest:?}");
    println!("{rounds} rounds, {read} read as messages, slowest {slowest:?}");
}
