//! phai-http's certificate, part 4: fuzzing. Random and mutated requests and responses go through
//! every reader; none may panic, and each must finish quickly (no input makes it spin). The
//! generator is a fixed xorshift, so a failure is found again by its iteration number. More rounds:
//! PHAI_FUZZ_ROUNDS=1000000 cargo test -p phai-http --release --test fuzz

use phai_http::{read_request, read_response, Limits};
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

const SEEDS: &[&[u8]] = &[
    b"GET /a?b=1 HTTP/1.1\r\nHost: x\r\nCookie: a=1\r\n\r\n",
    b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\nabc",
    b"POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n3;e=1\r\nabc\r\n0\r\nT: 1\r\n\r\n",
    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n",
];

/// Bytes that matter to the grammar, picked more often than chance would.
const SPECIAL: &[u8] = b"\r\n :;,\t0123456789abcdefABCDEF\0\x7f\xff-+/?#%";

fn mutate(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    let mut b = seed.to_vec();
    for _ in 0..1 + rng.below(8) {
        let at = if b.is_empty() { 0 } else { rng.below(b.len() + 1) };
        let byte = if rng.below(2) == 0 { SPECIAL[rng.below(SPECIAL.len())] } else { rng.next() as u8 };
        match rng.below(5) {
            0 if at < b.len() => b[at] = byte,
            1 => b.insert(at, byte),
            2 if at < b.len() => {
                b.remove(at);
            }
            3 => {
                // a run of one byte: long lines, long chunk sizes, many CRLFs
                let n = rng.below(20_000);
                b.splice(at..at, std::iter::repeat_n(byte, n));
            }
            _ => b.truncate(at),
        }
    }
    b
}

#[test]
fn no_input_panics_or_spins() {
    let rounds: usize = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(20_000);
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let limits = Limits::default();
    let mut slowest = Duration::ZERO;
    for i in 0..rounds {
        let input = if rng.below(10) == 0 {
            (0..rng.below(4096)).map(|_| rng.next() as u8).collect()
        } else {
            let seed = SEEDS[rng.below(SEEDS.len())];
            mutate(&mut rng, seed)
        };
        let started = Instant::now();
        let outcome = std::panic::catch_unwind(|| {
            let mut r: &[u8] = &input;
            while let Ok(Some(_)) = read_request(&mut r, &limits) {}
            let mut r: &[u8] = &input;
            let _ = read_response(&mut r, false);
            let mut r: &[u8] = &input;
            let _ = read_response(&mut r, true);
        });
        assert!(outcome.is_ok(), "round {i} panicked on {:?}", String::from_utf8_lossy(&input));
        slowest = slowest.max(started.elapsed());
    }
    assert!(slowest < Duration::from_secs(1), "the slowest input took {slowest:?}");
    println!("{rounds} rounds, slowest {slowest:?}");
}
