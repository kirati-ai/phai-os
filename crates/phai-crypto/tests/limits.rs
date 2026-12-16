//! Part 3 of docs/cert/phai-crypto.md: what comes from outside has a ceiling, and going over it
//! gets the right answer at once (no work or memory that grows with what the outsider says).
//!
//! Run: `cargo test -p phai-crypto --test limits`

use phai_crypto::{aes, chacha, ecdsa, mac, p256, rsa, shacrypt};
use std::time::{Duration, Instant};

/// Well within: each refusal below is a few comparisons; a debug build on a slow machine still
/// answers in microseconds.
const AT_ONCE: Duration = Duration::from_millis(50);

fn quickly<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let v = f();
    let took = start.elapsed();
    assert!(took < AT_ONCE, "{what}: took {took:?}");
    v
}

/// A 2048-bit modulus (any odd number of that size will do for refusals).
fn modulus() -> Vec<u8> {
    let mut n = vec![0xc5u8; 256];
    n[255] |= 1;
    n
}

#[test]
fn an_rsa_exponent_longer_than_32_bits_is_refused_at_once() {
    // a DKIM record or a certificate is the outsider's: a 1 MB e would be 8 million squarings
    let sig = vec![0x11u8; 256];
    for e in [vec![1u8, 0, 0, 0, 1], vec![0xffu8; 1 << 20]] {
        let key = rsa::PublicKey { n: modulus(), e: e.clone() };
        assert!(!quickly(&format!("e of {} bytes", e.len()), || key.verify_pkcs1(rsa::Hash::Sha256, b"m", &sig)));
        assert!(!quickly(&format!("e of {} bytes (PSS)", e.len()), || key.verify_pss(rsa::Hash::Sha256, b"m", &sig)));
    }
    // even, 1, empty: not RSA exponents (RFC 8017 3.1)
    for e in [vec![2u8], vec![1u8], vec![], vec![0, 0], vec![1, 0, 0, 0]] {
        let key = rsa::PublicKey { n: modulus(), e };
        assert!(!key.verify_pkcs1(rsa::Hash::Sha256, b"m", &sig));
    }
    // leading zeros of e do not count toward its length
    let key = rsa::PublicKey { n: modulus(), e: vec![0, 0, 0, 0, 0, 1, 0, 1] };
    assert!(!key.verify_pkcs1(rsa::Hash::Sha256, b"m", &sig)); // a wrong signature, but looked at
}

#[test]
fn an_rsa_modulus_outside_1024_to_8192_bits_and_a_signature_of_another_length_are_refused() {
    let sig = |k: usize| vec![0x11u8; k];
    for k in [64, 127, 1025, 1 << 20] {
        let mut n = vec![0xc5u8; k];
        n[k - 1] |= 1;
        let key = rsa::PublicKey { n, e: vec![1, 0, 1] };
        assert!(!quickly(&format!("modulus of {k} bytes"), || key.verify_pkcs1(rsa::Hash::Sha256, b"m", &sig(k))));
    }
    let key = rsa::PublicKey { n: modulus(), e: vec![1, 0, 1] };
    for len in [0, 255, 257, 100_000] {
        assert!(!key.verify_pkcs1(rsa::Hash::Sha256, b"m", &sig(len)));
    }
}

#[test]
fn a_der_signature_is_bounded_by_its_own_bytes() {
    // a SEQUENCE that claims 2^64 - 1 bytes, or a long-form length of eight bytes
    let mut big = vec![0x30, 0x88, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01];
    assert_eq!(quickly("a 2^64 length", || ecdsa::der_signature(&big)), None);
    big[1] = 0x84;
    assert_eq!(ecdsa::der_signature(&big), None);
    // a megabyte of garbage after a good signature
    let mut good = vec![0x30, 0x06, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01];
    assert!(ecdsa::der_signature(&good).is_some());
    good.extend(vec![0u8; 1 << 20]);
    assert_eq!(quickly("a megabyte after", || ecdsa::der_signature(&good)), None);
}

#[test]
fn a_peer_point_of_any_other_length_is_refused() {
    let k = [3u8; 32];
    for len in [0, 1, 33, 64, 66, 97, 1 << 20] {
        let mut peer = vec![4u8; len];
        if !peer.is_empty() {
            peer[0] = 4;
        }
        assert_eq!(quickly(&format!("a point of {len} bytes"), || p256::shared(&k, &peer)), None);
        assert_eq!(ecdsa::Curve::p384().shared(&[3u8; 48], &peer), None);
    }
}

#[test]
fn chacha20_never_uses_its_key_stream_twice() {
    let (key, nonce) = ([1u8; 32], [2u8; 12]);
    // the last block the counter has: one block fits, two do not
    let mut one = [0u8; 64];
    chacha::xor(&key, u32::MAX, &nonce, &mut one);
    let two = std::panic::catch_unwind(|| {
        let mut b = [0u8; 65];
        chacha::xor(&key, u32::MAX, &nonce, &mut b);
    });
    assert!(two.is_err(), "the counter wrapped");
    assert_eq!(chacha::MAX_LEN, ((1u64 << 32) - 1) * 64);
    // AES-GCM: J0 + 1 .. J0 + 2^32 - 2, the counter's 32 bits never wrap (SP 800-38D 5.2.1.1)
    assert_eq!(aes::GCM_MAX_LEN, ((1u64 << 32) - 2) * 16);
    assert!(aes::gcm_open(&[1; 16], &[2; 12], b"", &[0u8; 15]).is_none());
}

#[test]
fn hkdf_expand_gives_all_it_is_asked_or_refuses() {
    let prk = [9u8; 32];
    assert_eq!(mac::hkdf_expand(&prk, b"", 255 * 32).len(), 255 * 32);
    assert_eq!(mac::hkdf_expand_with(mac::Hash::Sha384, &prk, b"", 255 * 48).len(), 255 * 48);
    assert!(std::panic::catch_unwind(|| mac::hkdf_expand(&prk, b"", 255 * 32 + 1)).is_err());
    assert!(std::panic::catch_unwind(|| mac::hkdf_expand_with(mac::Hash::Sha384, &prk, b"", 255 * 48 + 1)).is_err());
}

#[test]
fn a_password_longer_than_the_ceiling_is_refused_at_once() {
    // steps 13-16 of SHA-crypt grow as the square of the password's length
    let hash = "$6$saltstring$svn8UoSVapNtMuq1ukKS4tPQd8iKwSMHWjl/O817G3uBnIFNjnQJuesI68u4OTLiBFdcbYEdFCoEOfaS35inz1";
    assert!(!quickly("a 1 MB password", || shacrypt::verify(&vec![b'a'; 1 << 20], hash)));
    assert!(!shacrypt::verify(&vec![b'a'; shacrypt::MAX_PASSWORD + 1], hash));
    // a rounds count past u32 is not a hash
    assert!(!shacrypt::verify(b"x", "$6$rounds=99999999999$salt$abc"));
}
