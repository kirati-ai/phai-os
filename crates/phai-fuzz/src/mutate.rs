//! The inputs: a seed changed a few times, the way fuzzers change bytes (bits flipped, bytes set
//! to the values parsers trip on, lengths at their edges, parts cut, repeated, moved, two seeds
//! spliced). All from one number, so an iteration can be made again exactly.

/// SplitMix64: a small, well-known generator; the same seed gives the same inputs everywhere.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 0..n (n > 0).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// The values that find edges: zero, one, the signs' borders, all ones.
const BYTES: [u8; 8] = [0x00, 0x01, 0x7f, 0x80, 0xff, 0xfe, 0x20, 0x0a];
const WORDS: [u64; 8] = [0, 1, 0x7f, 0x80, 0xff, 0xffff, 0x7fff_ffff, 0xffff_ffff];
/// Pieces of text that text parsers treat specially.
const TOKENS: [&str; 16] = ["\"", "\\", "{", "}", "[", "]", "<", ">", "=", ":", ",", "\n", "\r\n", "&#", "\u{0e48}", "-1"];

/// The input for one iteration: a seed, changed 1 to 8 times.
pub fn input(seeds: &[Vec<u8>], rng: &mut Rng, text: bool, cap: usize) -> Vec<u8> {
    let mut v = seeds[rng.below(seeds.len())].clone();
    for _ in 0..1 + rng.below(8) {
        change(&mut v, seeds, rng, text);
    }
    v.truncate(cap);
    v
}

fn change(v: &mut Vec<u8>, seeds: &[Vec<u8>], rng: &mut Rng, text: bool) {
    let n = v.len();
    match rng.below(if text { 11 } else { 10 }) {
        0 if n > 0 => {
            let i = rng.below(n);
            v[i] ^= 1 << rng.below(8);
        }
        1 if n > 0 => {
            let i = rng.below(n);
            v[i] = BYTES[rng.below(BYTES.len())];
        }
        2 if n > 0 => {
            let i = rng.below(n);
            v[i] = rng.next() as u8;
        }
        // a number of 2, 4 or 8 bytes at an edge, either byte order
        3 if n >= 8 => {
            let w = WORDS[rng.below(WORDS.len())];
            let size = [2, 4, 8][rng.below(3)];
            let i = rng.below(n - size + 1);
            let b = if rng.below(2) == 0 { w.to_le_bytes() } else { w.to_be_bytes() };
            let from = if rng.below(2) == 0 { 0 } else { 8 - size };
            v[i..i + size].copy_from_slice(&b[from..from + size]);
        }
        // cut a part out
        4 if n > 1 => {
            let a = rng.below(n);
            let len = 1 + rng.below((n - a).min(64));
            v.drain(a..a + len);
        }
        // cut the end
        5 if n > 1 => v.truncate(rng.below(n)),
        // repeat a part
        6 if n > 0 => {
            let a = rng.below(n);
            let len = 1 + rng.below((n - a).min(64));
            let part = v[a..a + len].to_vec();
            let at = rng.below(n + 1);
            for _ in 0..1 + rng.below(4) {
                v.splice(at..at, part.iter().copied());
            }
        }
        // random bytes in
        7 => {
            let at = rng.below(n + 1);
            let add: Vec<u8> = (0..1 + rng.below(16)).map(|_| rng.next() as u8).collect();
            v.splice(at..at, add);
        }
        // another seed's piece in
        8 => {
            let o = &seeds[rng.below(seeds.len())];
            if !o.is_empty() {
                let a = rng.below(o.len());
                let len = 1 + rng.below((o.len() - a).min(256));
                let at = rng.below(n + 1);
                v.splice(at..at, o[a..a + len].iter().copied());
            }
        }
        // swap two bytes
        9 if n > 1 => {
            let (a, b) = (rng.below(n), rng.below(n));
            v.swap(a, b);
        }
        // text: a token in
        10 => {
            let t = TOKENS[rng.below(TOKENS.len())].as_bytes();
            let at = rng.below(n + 1);
            v.splice(at..at, t.iter().copied());
        }
        _ => {}
    }
}
