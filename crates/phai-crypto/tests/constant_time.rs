//! Part 2 of docs/cert/phai-crypto.md: what touches a secret takes the same time whatever the
//! secret is. The method is dudect's (Reparaz, Balasch, Verbauwhede, "Dude, is my code constant
//! time?", 2017): two classes of secret, one fixed and one random, run in random order; the times
//! of each class are cropped at their 90th percentile (the operating system's interruptions) and
//! compared with Welch's t-test. |t| above 10 is a leak beyond doubt. A control (P-384's ECDH,
//! which still branches on the scalar's bits) must show one, so a pass is not a blind test.
//!
//! Short by default (about 10 s in debug). More samples: PHAI_CT_ROUNDS=10 (ten times as many).
//! Run alone, nothing else on the machine: `cargo test -p phai-crypto --test constant_time --
//! --test-threads=1 --nocapture`.

use phai_crypto::{aes, bignum, chacha, ecdsa, ed25519, p256, x25519};
use std::hint::black_box;
use std::sync::Mutex;
use std::time::Instant;

/// One measurement at a time: tests run in parallel threads by default, and they would time each other.
static ALONE: Mutex<()> = Mutex::new(());

const LEAK: f64 = 10.0;

fn rounds(n: usize) -> usize {
    n * std::env::var("PHAI_CT_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(1).max(1)
}

/// xorshift64*: the order of the classes and the random class's inputs (not a secret's source).
struct Rng(u64);

impl Rng {
    fn new() -> Rng {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        Rng(t | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn fill(&mut self, b: &mut [u8]) {
        for c in b.chunks_mut(8) {
            let v = self.next().to_le_bytes();
            c.copy_from_slice(&v[..c.len()]);
        }
    }
    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let mut b = [0u8; N];
        self.fill(&mut b);
        b
    }
}

/// Welch's t of the two classes' times, each cropped at its 90th percentile.
fn welch(mut a: Vec<f64>, mut b: Vec<f64>) -> f64 {
    let crop = |v: &mut Vec<f64>| {
        v.sort_by(|x, y| x.total_cmp(y));
        v.truncate(v.len() * 9 / 10);
    };
    crop(&mut a);
    crop(&mut b);
    let stats = |v: &[f64]| {
        let n = v.len() as f64;
        let m = v.iter().sum::<f64>() / n;
        let var = v.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / (n - 1.0);
        (n, m, var)
    };
    let ((na, ma, va), (nb, mb, vb)) = (stats(&a), stats(&b));
    (ma - mb) / (va / na + vb / nb).sqrt().max(f64::MIN_POSITIVE)
}

/// Times `run(class, rng)` `n` times per class, the classes in random order; inputs are made by
/// `prepare` outside the timing. Prints the line the certificate quotes; returns t.
fn measure<I>(name: &str, n: usize, mut prepare: impl FnMut(bool, &mut Rng) -> I, mut run: impl FnMut(&I)) -> f64 {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng::new();
    // warm up: caches, lazily built tables, the CPU's clock
    for i in 0..n.min(50) {
        run(&prepare(i % 2 == 0, &mut rng));
    }
    let (mut fixed, mut random) = (Vec::with_capacity(n), Vec::with_capacity(n));
    while fixed.len() < n || random.len() < n {
        let class = if fixed.len() >= n {
            false
        } else if random.len() >= n {
            true
        } else {
            rng.next() & 1 == 1
        };
        let input = prepare(class, &mut rng);
        let start = Instant::now();
        run(&input);
        let ns = start.elapsed().as_nanos() as f64;
        if class { fixed.push(ns) } else { random.push(ns) }
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64 / 1000.0;
    let (mf, mr) = (mean(&fixed), mean(&random));
    let t = welch(fixed, random);
    eprintln!("{name}: {n} + {n} runs, mean {mf:.1} / {mr:.1} us (fixed / random), t = {t:.2}");
    t
}

fn constant(name: &str, t: f64) {
    assert!(t.abs() < LEAK, "{name}: |t| = {:.1} >= {LEAK}: its time follows the secret", t.abs());
}

// ---------------------------------------------------------------- the control

#[test]
fn the_control_p384_ecdh_still_leaks_so_the_test_can_see_one() {
    let c = ecdsa::Curve::p384();
    let peer = c.public(&[0x5a; 48]);
    // a scalar with only its last byte set skips almost every addition of the variable-time
    // ladder; a random one adds at three bits in four
    let t = measure(
        "control: P-384 ECDH (variable time)",
        // a random scalar's time varies with its weight: enough runs that the gap stands out of
        // that and of a busy machine (beside a release fuzz run: 60 gave t = -8.9, 150 gave -11 to -12)
        rounds(250),
        |fixed, rng| {
            let mut k = [0u8; 48];
            if fixed {
                k[47] = 3;
            } else {
                rng.fill(&mut k);
                k[0] &= 0x7f;
            }
            k
        },
        |k| {
            black_box(c.shared(k, &peer));
        },
    );
    assert!(t.abs() >= LEAK, "the control did not leak (t = {t:.2}): this machine is too noisy to judge the others");
}

// ---------------------------------------------------------------- key agreement and signing

#[test]
fn p256_ecdh_does_not_follow_the_scalar() {
    let peer = p256::public_key(&[0x5a; 32]).unwrap();
    let t = measure(
        "P-256 ECDH (p256::shared)",
        rounds(150),
        |fixed, rng| {
            let mut k = [0u8; 32];
            if fixed {
                k[31] = 3;
            } else {
                rng.fill(&mut k);
                k[0] &= 0x7f;
            }
            k
        },
        |k| {
            black_box(ecdsa::Curve::p256().shared(k, &peer));
        },
    );
    constant("P-256 ECDH", t);
}

#[test]
fn p256_signing_does_not_follow_the_key() {
    let h = [0x11u8; 32];
    let t = measure(
        "P-256 sign (p256::sign)",
        rounds(100),
        |fixed, rng| {
            let mut k = [0u8; 32];
            if fixed {
                k[31] = 3;
            } else {
                rng.fill(&mut k);
                k[0] &= 0x7f;
            }
            k
        },
        |k| {
            black_box(p256::sign(k, &h));
        },
    );
    constant("P-256 sign", t);
}

#[test]
fn x25519_does_not_follow_the_scalar() {
    let u = x25519::public(&[0x5a; 32]);
    let t = measure(
        "X25519",
        rounds(300),
        |fixed, rng| if fixed { [0u8; 32] } else { rng.bytes::<32>() },
        |k| {
            black_box(x25519::x25519(k, &u));
        },
    );
    constant("X25519", t);
}

#[test]
fn ed25519_signing_does_not_follow_the_key() {
    let t = measure(
        "Ed25519 sign",
        rounds(200),
        |fixed, rng| if fixed { [0u8; 32] } else { rng.bytes::<32>() },
        |seed| {
            black_box(ed25519::sign(seed, b"phai"));
        },
    );
    constant("Ed25519 sign", t);
}

#[test]
fn a_secret_exponent_takes_the_same_steps() {
    // RSA's d through bignum::Mont::pow_secret: an exponent of zeros against random bits, the
    // same length, on a 512-bit odd modulus (the steps are the same at 2048, only slower)
    let mut rng = Rng::new();
    let mut m = [0u8; 64];
    rng.fill(&mut m);
    m[0] |= 0x80;
    m[63] |= 1;
    let mont = bignum::Mont::new(bignum::from_be(&m, 16).unwrap());
    let mut b = [0u8; 64];
    rng.fill(&mut b);
    b[0] &= 0x7f;
    let base = mont.to(&bignum::from_be(&b, 16).unwrap());
    let t = measure(
        "RSA's secret exponent (Mont::pow_secret)",
        rounds(150),
        |fixed, rng| {
            let mut e = [0u8; 64];
            if fixed {
                e[63] = 1;
            } else {
                rng.fill(&mut e);
            }
            e
        },
        |e| {
            black_box(mont.pow_secret(&base, e));
        },
    );
    constant("pow_secret", t);
}

#[test]
fn aes_does_not_follow_the_key_or_the_block() {
    // the S-box is a circuit on bit planes, no table: a key and a block of zeros against random
    // ones (a table's lookups would also show through the cache, which this cannot see; the
    // code has none: aes.rs)
    let t = measure(
        "AES-256 key + encrypt (bitsliced)",
        rounds(2000),
        |fixed, rng| if fixed { ([0u8; 32], [0u8; 16]) } else { (rng.bytes::<32>(), rng.bytes::<16>()) },
        |(key, block)| {
            black_box(aes::Aes::new(key).encrypt(block));
        },
    );
    constant("AES", t);
}

// ---------------------------------------------------------------- tags

/// A wrong tag's first byte against its last: an early-exit comparison would answer sooner for
/// the first.
fn tag_check(name: &str, open: impl Fn(&[u8]) -> bool, sealed: Vec<u8>) {
    let t = measure(
        name,
        rounds(3000),
        |fixed, _| {
            let mut s = sealed.clone();
            let i = if fixed { s.len() - 16 } else { s.len() - 1 };
            s[i] ^= 1;
            s
        },
        |s| {
            black_box(open(s));
        },
    );
    constant(name, t);
}

#[test]
fn aes_gcm_checks_the_whole_tag() {
    let (key, nonce) = ([7u8; 16], [9u8; 12]);
    let sealed = aes::gcm_seal(&key, &nonce, b"", &[1u8; 64]);
    tag_check("AES-GCM tag (gcm_open)", |s| aes::gcm_open(&key, &nonce, b"", s).is_some(), sealed);
}

#[test]
fn chacha20_poly1305_checks_the_whole_tag() {
    let (key, nonce) = ([7u8; 32], [9u8; 12]);
    let sealed = chacha::seal(&key, &nonce, b"", &[1u8; 64]);
    tag_check("ChaCha20-Poly1305 tag (open)", |s| chacha::open(&key, &nonce, b"", s).is_some(), sealed);
}

#[test]
fn aes_ccm_checks_the_whole_tag() {
    let (key, nonce) = ([7u8; 16], [9u8; 11]);
    let sealed = aes::ccm_seal(&key, &nonce, b"", &[1u8; 64], 16);
    tag_check("AES-CCM tag (ccm_open)", |s| aes::ccm_open(&key, &nonce, b"", s, 16).is_some(), sealed);
}
