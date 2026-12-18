//! phai-crypto's speed in real time, the numbers docs/cert/phai-crypto.md quotes. Run on an idle
//! machine (after a restart, nothing else compiling or testing), in release, and keep the output
//! raw beside the certificate:
//!
//!   cargo run --release --offline -p phai-crypto --example speed > docs/cert/phai-crypto-speed-DATE.txt
//!
//! Each line is the wall-clock time of one operation (std::time::Instant): the median of 15 rounds,
//! and the fastest round beside it (a wide gap between them means the machine was not idle). The
//! answers are checked before anything is timed, so a fast wrong answer is never counted. Plain
//! safe Rust and no OS call of its own, so it runs the same on Windows and Linux.

use phai_crypto::{aes, chacha, ed25519, p256, p384, rsa, x25519};
use std::hint::black_box;
use std::time::Instant;

const ROUNDS: usize = 15;

/// Times `f` `per` times a round for ROUNDS rounds and prints the line.
fn time(name: &str, per: u32, mut f: impl FnMut()) {
    // warm up: caches, tables made once, the CPU's clock
    for _ in 0..per.min(50) {
        f();
    }
    let mut ns: Vec<f64> = (0..ROUNDS)
        .map(|_| {
            let t = Instant::now();
            for _ in 0..per {
                f();
            }
            t.elapsed().as_nanos() as f64 / per as f64
        })
        .collect();
    ns.sort_by(|a, b| a.total_cmp(b));
    let us = |v: f64| v / 1e3;
    println!("{name:<36} {:>10.1} us   (fastest {:>10.1} us; {ROUNDS} rounds of {per})", us(ns[ROUNDS / 2]), us(ns[0]));
}

fn main() {
    println!("# phai-crypto speed, release build, wall clock per operation");
    // xorshift: keys for the timing only, not secrets
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut rand = |b: &mut [u8]| {
        for x in b {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            *x = seed as u8;
        }
    };

    for bits in [2048usize, 3072, 4096] {
        let key = rsa::PrivateKey::generate(bits, &mut rand);
        let sig = key.sign_pkcs1(rsa::Hash::Sha256, b"phai", &mut rand).unwrap();
        let p = key.public();
        assert!(p.verify_pkcs1(rsa::Hash::Sha256, b"phai", &sig));
        let mut bad = sig.clone();
        bad[9] ^= 1;
        assert!(!p.verify_pkcs1(rsa::Hash::Sha256, b"phai", &bad));
        time(&format!("rsa-{bits} verify_pkcs1 (SHA-256)"), 200, || {
            black_box(p.verify_pkcs1(rsa::Hash::Sha256, b"phai", black_box(&sig)));
        });
        time(&format!("rsa-{bits} sign_pkcs1 (SHA-256)"), if bits == 2048 { 10 } else { 3 }, || {
            black_box(key.sign_pkcs1(rsa::Hash::Sha256, black_box(b"phai"), &mut |b: &mut [u8]| b.fill(7)));
        });
    }

    // X25519 by RFC 7748 6.1's test (Alice and Bob agree)
    let (a, b) = ([0x42u8; 32], [0x24u8; 32]);
    let (pa, pb) = (x25519::public(&a), x25519::public(&b));
    assert_eq!(x25519::x25519(&a, &pb), x25519::x25519(&b, &pa));
    time("x25519", 1000, || {
        black_box(x25519::x25519(black_box(&a), &pb));
    });

    let sd = [9u8; 32];
    let sig = ed25519::sign(&sd, b"phai");
    let pk = ed25519::public_key(&sd);
    assert!(ed25519::verify(&pk, b"phai", &sig));
    let mut bad = sig;
    bad[5] ^= 1;
    assert!(!ed25519::verify(&pk, b"phai", &bad));
    time("ed25519 sign", 1000, || {
        black_box(ed25519::sign(black_box(&sd), b"phai"));
    });
    time("ed25519 verify", 1000, || {
        black_box(ed25519::verify(&pk, b"phai", black_box(&sig)));
    });

    let pr = [0x11u8; 32];
    let h = [0x5au8; 32];
    let pubk = p256::public_key(&pr).unwrap();
    let (r, s) = p256::sign(&pr, &h).unwrap();
    assert!(p256::verify(&pubk, &h, &r, &s));
    assert!(!p256::verify(&pubk, &[0x5b; 32], &r, &s));
    time("p256 sign", 1000, || {
        black_box(p256::sign(&pr, black_box(&h)));
    });
    time("p256 verify", 1000, || {
        black_box(p256::verify(&pubk, black_box(&h), &r, &s));
    });
    let peer = p256::public_key(&[0x22u8; 32]).unwrap();
    assert!(p256::shared(&pr, &peer).is_some());
    time("p256 ecdh", 1000, || {
        black_box(p256::shared(black_box(&pr), &peer));
    });
    let pr384 = [0x33u8; 48];
    let peer384 = p384::public_key(&[0x44u8; 48]).unwrap();
    assert!(p384::shared(&pr384, &peer384).is_some());
    time("p384 ecdh", 300, || {
        black_box(p384::shared(black_box(&pr384), &peer384));
    });

    let mib = vec![0xa5u8; 1 << 20];
    for (name, klen) in [("aes-128-gcm", 16usize), ("aes-256-gcm", 32)] {
        let key = vec![3u8; klen];
        let nonce = [4u8; 12];
        let sealed = aes::gcm_seal(&key, &nonce, b"", &mib);
        assert_eq!(aes::gcm_open(&key, &nonce, b"", &sealed).as_deref(), Some(&mib[..]));
        time(&format!("{name} seal 1 MiB"), 20, || {
            black_box(aes::gcm_seal(&key, &nonce, b"", black_box(&mib)));
        });
        time(&format!("{name} open 1 MiB"), 20, || {
            black_box(aes::gcm_open(&key, &nonce, b"", black_box(&sealed)));
        });
    }
    let key = [5u8; 32];
    let nonce = [6u8; 12];
    let sealed = chacha::seal(&key, &nonce, b"", &mib);
    assert_eq!(chacha::open(&key, &nonce, b"", &sealed).as_deref(), Some(&mib[..]));
    time("chacha20-poly1305 open 1 MiB", 10, || {
        black_box(chacha::open(&key, &nonce, b"", black_box(&sealed)));
    });
}
