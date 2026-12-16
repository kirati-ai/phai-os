//! Part 4 of docs/cert/phai-crypto.md: fuzzing. Every reader of bytes that can come from outside
//! (signatures, keys, points, sealed messages, password hashes) gets random and mutated input;
//! none may panic, and each must finish quickly (no input makes it spin). Valid seeds are made
//! here or taken from Wycheproof; the generator is a fixed xorshift, so a failure is found again
//! by its round number. More rounds:
//! PHAI_FUZZ_ROUNDS=1000000 cargo test -p phai-crypto --release --test fuzz -- --nocapture

mod common;

use phai_crypto::{aes, chacha, ecdsa, ed25519, p256, rsa, shacrypt, x25519, Sha256};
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
        (self.next() % n.max(1) as u64) as usize
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

/// Bytes that matter to DER and to the numbers: tags, length forms, 0, the sign bit, all ones.
const SPECIAL: &[u8] = &[0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x30, 0x7f, 0x80, 0x81, 0x82, 0x84, 0x88, 0xff, b'$', b'='];

fn mutate(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    let mut b = seed.to_vec();
    for _ in 0..1 + rng.below(6) {
        let at = rng.below(b.len() + 1);
        let byte = if rng.below(2) == 0 { SPECIAL[rng.below(SPECIAL.len())] } else { rng.next() as u8 };
        match rng.below(6) {
            0 if at < b.len() => b[at] = byte,
            1 => b.insert(at, byte),
            2 if at < b.len() => {
                b.remove(at);
            }
            3 if at < b.len() => b[at] ^= 1 << rng.below(8),
            4 => b.truncate(at),
            _ => {
                let n = rng.below(300);
                b.splice(at..at, std::iter::repeat_n(byte, n));
            }
        }
    }
    b
}

fn input(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    match rng.below(10) {
        0 => {
            let n = rng.below(600);
            rng.bytes(n)
        }
        1 => {
            let n = seed.len();
            rng.bytes(n)
        }
        _ => mutate(rng, seed),
    }
}

/// The seeds: one valid thing of each kind.
struct Seeds {
    p256_public: Vec<u8>,
    p256_der: Vec<u8>,
    p384_public: Vec<u8>,
    ed_public: [u8; 32],
    ed_sig: [u8; 64],
    rsa_spki: Vec<u8>,
    rsa_sig: Vec<u8>,
    rsa_private: Vec<u8>,
    gcm: Vec<u8>,
    ccm: Vec<u8>,
    chacha: Vec<u8>,
    shadow: String,
}

fn seeds() -> Seeds {
    let d = [0x42u8; 32];
    let h = Sha256::digest(b"phai");
    let (r, s) = p256::sign(&d, &h).unwrap();
    let ed_seed = [7u8; 32];
    let j = common::wycheproof("rsa_signature_2048_sha256");
    let g = &j.get("testGroups").arr()[0];
    let valid = g.get("tests").arr().iter().find(|t| t.get("result").str() == "valid").unwrap();
    let mut x = 1u64;
    let mut rand = |b: &mut [u8]| {
        for v in b.iter_mut() {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            *v = (x >> 33) as u8;
        }
    };
    let key = rsa::PrivateKey::generate(1024, &mut rand);
    Seeds {
        p256_public: p256::public_key(&d).unwrap().to_vec(),
        p256_der: p256::der_signature(&r, &s),
        p384_public: ecdsa::Curve::p384().public(&[5u8; 48]),
        ed_public: ed25519::public_key(&ed_seed),
        ed_sig: ed25519::sign(&ed_seed, b"phai"),
        rsa_spki: g.hex("publicKeyDer"),
        rsa_sig: valid.hex("sig"),
        rsa_private: key.to_der(),
        gcm: aes::gcm_seal(&[1; 16], &[2; 12], b"a", &[3; 40]),
        ccm: aes::ccm_seal(&[1; 16], &[2; 11], b"a", &[3; 40], 16),
        chacha: chacha::seal(&[1; 32], &[2; 12], b"a", &[3; 40]),
        shadow: shacrypt::sha512_crypt(b"pai", b"saltstring", None),
    }
}

/// One round: one reader, one input. Returns the reader's name (for the slowest's report).
fn round(rng: &mut Rng, s: &Seeds) -> &'static str {
    let h = Sha256::digest(b"phai");
    match rng.below(12) {
        0 => {
            let der = input(rng, &s.p256_der);
            if let Some((r, s2)) = ecdsa::der_signature(&der) {
                ecdsa::Curve::p256().verify(&s.p256_public, &h, &r, &s2);
            }
            "der_signature + P-256 verify"
        }
        1 => {
            let q = input(rng, &s.p256_public);
            let (r, s2) = ecdsa::der_signature(&s.p256_der).unwrap();
            ecdsa::Curve::p256().verify(&q, &h, &r, &s2);
            "P-256 verify (public key)"
        }
        2 => {
            let q = input(rng, &s.p256_public);
            p256::shared(&[9u8; 32], &q);
            "P-256 ECDH (peer point)"
        }
        3 => {
            let q = input(rng, &s.p384_public);
            let r = input(rng, &[0x11; 48]);
            ecdsa::Curve::p384().verify(&q, &h, &r, &[0x22; 48]);
            ecdsa::Curve::p384().shared(&[9u8; 48], &q);
            "P-384 verify and ECDH"
        }
        4 => {
            let pk = input(rng, &s.ed_public);
            let sig = input(rng, &s.ed_sig);
            if let (Ok(pk), Ok(sig)) = (<[u8; 32]>::try_from(pk), <[u8; 64]>::try_from(sig)) {
                ed25519::verify(&pk, b"phai", &sig);
            }
            "Ed25519 verify"
        }
        5 => {
            let spki = input(rng, &s.rsa_spki);
            if let Some(k) = rsa::PublicKey::from_spki(&spki) {
                k.verify_pkcs1(rsa::Hash::Sha256, b"phai", &s.rsa_sig);
                k.verify_pss(rsa::Hash::Sha256, b"phai", &s.rsa_sig);
            }
            "RSA from_spki + verify"
        }
        6 => {
            let k = rsa::PublicKey::from_spki(&s.rsa_spki).unwrap();
            let sig = input(rng, &s.rsa_sig);
            k.verify_pkcs1(rsa::Hash::Sha256, b"phai", &sig);
            k.verify_pss(rsa::Hash::Sha384, b"phai", &sig);
            "RSA verify (signature)"
        }
        7 => {
            let der = input(rng, &s.rsa_private);
            rsa::PrivateKey::from_der(&der);
            "RSA PrivateKey::from_der"
        }
        8 => {
            aes::gcm_open(&[1; 16], &[2; 12], b"a", &input(rng, &s.gcm));
            aes::ccm_open(&[1; 16], &[2; 11], b"a", &input(rng, &s.ccm), 16);
            "AES-GCM, AES-CCM open"
        }
        9 => {
            chacha::open(&[1; 32], &[2; 12], b"a", &input(rng, &s.chacha));
            chacha::xopen(&[1; 32], &[2; 24], b"a", &input(rng, &s.chacha));
            "ChaCha20-Poly1305, XChaCha open"
        }
        10 => {
            let u: [u8; 32] = rng.bytes(32).try_into().unwrap();
            x25519::x25519(&[9; 32], &u);
            "X25519 (any u)"
        }
        _ => {
            let hash = String::from_utf8_lossy(&input(rng, s.shadow.as_bytes())).into_owned();
            // a rounds count is the shadow file's (root's), up to 999,999,999 by the spec: the
            // fuzzer does not ask for hours of work (docs/cert/phai-crypto.md 3)
            let many = hash.split("rounds=").nth(1).and_then(|r| r.split('$').next()).and_then(|n| n.parse::<u64>().ok()).is_some_and(|n| n > 20_000);
            if !many {
                shacrypt::verify(b"pai", &hash);
            }
            "SHA-crypt verify (hash)"
        }
    }
}

#[test]
fn no_input_makes_a_reader_panic_or_spin() {
    let rounds: usize = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(5_000);
    let s = seeds();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let (mut slowest, mut slowest_what) = (Duration::ZERO, "");
    let start = Instant::now();
    for i in 0..rounds {
        let state = rng.0;
        let t = Instant::now();
        let what = round(&mut rng, &s);
        let took = t.elapsed();
        if took > slowest {
            (slowest, slowest_what) = (took, what);
        }
        assert!(took < Duration::from_secs(2), "round {i} ({what}) took {took:?}; again from Rng({state:#x})");
    }
    eprintln!("fuzz: {rounds} rounds in {:.1} s, none panicked; the slowest {slowest:?} ({slowest_what})", start.elapsed().as_secs_f64());
}
