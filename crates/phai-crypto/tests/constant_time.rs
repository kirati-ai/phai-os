//! Part 2 of docs/cert/phai-crypto.md: what touches a secret takes the same time whatever the
//! secret is. The method is dudect's (Reparaz, Balasch, Verbauwhede, "Dude, is my code constant
//! time?", 2017): two classes of secret, one fixed and one random, run in random order; the times
//! of each class are cropped at their 90th percentile (the operating system's interruptions) and
//! compared with Welch's t-test. The same samples are compared again at closer crops (the fastest
//! 75, 50, 25 and 10 of a hundred, while 40 or more are left) by Yuen's test, Welch's for trimmed means (its variance is the
//! winsorized one, so a closer crop does not look surer than it is), and the largest |t| of all
//! is taken: on a busy machine the slower half of both classes is other programs' time, and a
//! real difference shows in the fastest runs (dudect crops at many percentiles for this). It can
//! only see more than the 90th percentile alone did. |t| above 10 is a leak beyond doubt. A control (Mont::pow, which
//! multiplies only at an exponent's 1 bits, for public exponents) must show one, so a pass is not
//! a blind test.
//!
//! Short by default (about 10 s in debug). More samples: PHAI_CT_ROUNDS=10 (ten times as many).
//! Run alone, nothing else on the machine: `cargo test -p phai-crypto --test constant_time --
//! --test-threads=1 --nocapture`.

use phai_crypto::{aes, bignum, chacha, ecdsa, ed25519, p256, p384, x25519};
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

/// Yuen's t (1974) of the two classes, only the fastest `keep` of a hundred of each kept.
fn yuen(a: &[f64], b: &[f64], keep: usize) -> f64 {
    let stats = |v: &[f64]| {
        let mut v = v.to_vec();
        v.sort_by(|x, y| x.total_cmp(y));
        let (n, h) = (v.len(), (v.len() * keep / 100).max(2));
        let mean = v[..h].iter().sum::<f64>() / h as f64;
        // winsorized: what was cropped counts as the slowest that was kept
        let top = v[h - 1];
        v[h..].fill(top);
        let wm = v.iter().sum::<f64>() / n as f64;
        let ss = v.iter().map(|x| (x - wm) * (x - wm)).sum::<f64>();
        (mean, ss / (h as f64 * (h as f64 - 1.0)))
    };
    let ((ma, da), (mb, db)) = (stats(a), stats(b));
    (ma - mb) / (da + db).sqrt().max(f64::MIN_POSITIVE)
}

/// The surest answer of all the crops: what a leak shows in.
fn surest(a: &[f64], b: &[f64]) -> f64 {
    let first = welch(a.to_vec(), b.to_vec());
    // a t of a few samples has long tails (10 kept of 100 gave 10.7 where nothing leaks): 40 at least
    let enough = |k: &&usize| a.len().min(b.len()) * **k / 100 >= 40;
    [75, 50, 25, 10].iter().filter(enough).map(|&k| yuen(a, b, k)).fold(first, |m, t| if t.abs() > m.abs() { t } else { m })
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
    for _ in 0..n {
        // One of each class, in random order: what the machine does meanwhile (its clock's speed, another
        // program for a few ms) falls on both alike. A coin for each run left the last few dozen of one class
        // in a row, and that difference of moments was taken for one of secrets.
        // Both inputs are made before either is timed: making only the fixed one (no random numbers) left the
        // processor's caches and predictors warmer for it, a difference of the test's own.
        let made = [prepare(false, &mut rng), prepare(true, &mut rng)];
        let first = (rng.next() >> 32) as usize & 1;
        for class in [first, 1 - first] {
            let start = Instant::now();
            run(&made[class]);
            let ns = start.elapsed().as_nanos() as f64;
            if class == 1 { fixed.push(ns) } else { random.push(ns) }
        }
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64 / 1000.0;
    let (mf, mr) = (mean(&fixed), mean(&random));
    let t = surest(&fixed, &random);
    eprintln!("{name}: {n} + {n} runs, mean {mf:.1} / {mr:.1} us (fixed / random), t = {t:.2}");
    t
}

fn constant(name: &str, t: f64) {
    assert!(t.abs() < LEAK, "{name}: |t| = {:.1} >= {LEAK}: its time follows the secret", t.abs());
}

// ---------------------------------------------------------------- the control

/// A 512-bit odd modulus and a base for the exponent tests: the control and RSA's.
fn modulus() -> (bignum::Mont, bignum::Limbs) {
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
    (mont, base)
}

/// An exponent of zeros but its last bit, or a random one, the same length.
fn exponent(fixed: bool, rng: &mut Rng) -> [u8; 64] {
    let mut e = [0u8; 64];
    if fixed {
        e[63] = 1;
    } else {
        rng.fill(&mut e);
    }
    e
}

/// Both classes the same (random seeds): the way of measuring has no difference of its own.
#[test]
fn two_classes_of_one_kind_show_no_difference() {
    let t = measure(
        "Ed25519 sign, both classes random",
        rounds(200),
        |_, rng| rng.bytes::<32>(),
        |seed| {
            black_box(ed25519::sign(seed, b"phai"));
        },
    );
    constant("the measuring itself", t);
}

/// The judge judged: samples made here, no clock. Two classes of one distribution (a run's time, four in ten
/// of them slowed by other programs) stay far below LEAK in 2,000 rounds; a difference of two in a hundred
/// under the same noise is seen, which the 90th percentile alone misses.
#[test]
fn the_statistic_sees_a_leak_under_noise_and_none_where_there_is_none() {
    let mut rng = Rng(0x5eed_0000_0000_0001);
    let mut sample = |base: f64| -> Vec<f64> {
        (0..200)
            .map(|_| {
                let u = |r: &mut Rng| (r.next() >> 11) as f64 / (1u64 << 53) as f64;
                let own = base * (1.0 + 0.004 * (u(&mut rng) + u(&mut rng) - 1.0));
                if u(&mut rng) < 0.4 { own * (1.0 + 4.0 * u(&mut rng)) } else { own }
            })
            .collect()
    };
    let mut worst: f64 = 0.0;
    let (mut seen, mut seen_before) = (0, 0);
    for _ in 0..2000 {
        worst = worst.max(surest(&sample(1000.0), &sample(1000.0)).abs());
        let (a, b) = (sample(1000.0), sample(1020.0));
        seen += (surest(&a, &b).abs() >= LEAK) as u32;
        seen_before += (welch(a, b).abs() >= LEAK) as u32;
    }
    eprintln!("no leak: the largest |t| of 2,000 is {worst:.2}; a leak of 2 %: seen {seen} of 2,000 (90th percentile alone {seen_before})");
    assert!(worst < LEAK, "a leak where there is none: {worst:.2}");
    assert!(seen >= 1990 && seen_before < 200, "seen {seen}, before {seen_before}");
}

#[test]
fn the_control_a_variable_time_exponent_leaks_so_the_test_can_see_one() {
    // bignum::Mont::pow multiplies only at the 1 bits (right for a public exponent, as RSA's
    // verification has). A 1024-bit modulus, an exponent of zeros but its last bit against one of
    // all ones: 128 squarings against 128 squarings and 128 products. The exponent is short and
    // the runs many: a run longer than the scheduler's slice is always interrupted on a busy
    // machine, and then no crop finds a clean one (with 1024 bits, 100 runs of 10 ms and only
    // the 90th percentile, 40 busy programs on 22 processors gave t = -2.2 to -6.8). The control was P-384's ECDH until p384.rs made
    // it constant time.
    let mut rng = Rng::new();
    let mut m = [0u8; 128];
    rng.fill(&mut m);
    m[0] |= 0x80;
    m[127] |= 1;
    let mont = bignum::Mont::new(bignum::from_be(&m, 32).unwrap());
    let mut b = [0u8; 128];
    rng.fill(&mut b);
    b[0] &= 0x7f;
    let base = mont.to(&bignum::from_be(&b, 32).unwrap());
    let t = measure(
        "control: Mont::pow (variable time on purpose)",
        rounds(800),
        |fixed, _| {
            let mut e = [if fixed { 0u8 } else { 0xff }; 16];
            e[15] |= 1;
            e
        },
        |e| {
            black_box(mont.pow(&base, e));
        },
    );
    assert!(t.abs() >= LEAK, "the control did not leak (t = {t:.2}): this machine is too noisy to judge the others");
}

#[test]
fn p384_ecdh_does_not_follow_the_scalar() {
    let peer = p384::public_key(&[0x5a; 48]).unwrap();
    let t = measure(
        "P-384 ECDH (p384::shared)",
        rounds(100),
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
            black_box(ecdsa::Curve::p384().shared(k, &peer));
        },
    );
    constant("P-384 ECDH", t);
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
    // RSA's d through bignum::Mont::pow_secret: the control's inputs (the steps are the same at
    // 2048 bits, only slower)
    let (mont, base) = modulus();
    let t = measure(
        "RSA's secret exponent (Mont::pow_secret)",
        rounds(150),
        exponent,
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

/// AES-NI is in std builds only (the kernel's no_std build has the portable path alone).
fn aes_ni_available() -> bool {
    #[cfg(feature = "std")]
    return phai_crypto::aes_ni::available();
    #[cfg(not(feature = "std"))]
    false
}

#[test]
fn aes_gcm_does_not_follow_the_key_or_the_data() {
    // gcm_seal as TLS calls it: on AES-NI and PCLMULQDQ where the processor has them
    // (aes_ni.rs), else the portable code; zeros against random key, nonce and 64 bytes
    let t = measure(
        if aes_ni_available() { "AES-128-GCM seal (AES-NI)" } else { "AES-128-GCM seal (portable)" },
        rounds(2000),
        |fixed, rng| if fixed { ([0u8; 16], [0u8; 12], [0u8; 64]) } else { (rng.bytes::<16>(), rng.bytes::<12>(), rng.bytes::<64>()) },
        |(key, nonce, data)| {
            black_box(aes::gcm_seal(key, nonce, b"", data));
        },
    );
    constant("AES-GCM", t);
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
