//! AES-GCM's two paths agree: the processor's AES-NI and PCLMULQDQ (src/aes_ni.rs) against the
//! portable constant-time code (the reference), on every Wycheproof AES-GCM case with a 96-bit
//! nonce (any result, the tag sizes the API makes), then on random keys, nonces, lengths and
//! alignments, and on the field multiply alone. On a machine without the instructions both sides
//! are the portable code, and the test says so.
//!
//! Run: `cargo test -p phai-crypto --test aes_gcm_paths -- --nocapture` (std only: without it
//! there is no AES-NI path, as in the kernel).
#![cfg(feature = "std")]

mod common;

use common::{cases, wycheproof};
use phai_crypto::{aes, aes_ni};

/// A small generator for the test's inputs (SplitMix64): the same inputs every run.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[test]
fn which_path_this_machine_takes() {
    println!("AES-GCM on this machine: {}", if aes_ni::available() { "AES-NI + PCLMULQDQ" } else { "portable only" });
}

#[test]
fn every_wycheproof_case_the_same_on_both_paths() {
    let j = wycheproof("aes_gcm");
    let (mut n, mut skipped) = (0, 0);
    for (g, c) in cases(&j) {
        if g.get("ivSize").num() != 96 {
            skipped += 1;
            continue;
        }
        let (key, aad, msg) = (c.hex("key"), c.hex("aad"), c.hex("msg"));
        let nonce: [u8; 12] = c.hex("iv").try_into().unwrap();
        let mut sealed = c.hex("ct");
        sealed.extend(c.hex("tag"));
        let id = c.get("tcId").num();
        // opening whatever the case holds (valid, invalid, short tags read as 16 bytes)
        assert_eq!(aes::gcm_open(&key, &nonce, &aad, &sealed), aes::gcm_open_portable(&key, &nonce, &aad, &sealed), "tcId {id}: open");
        if matches!(key.len(), 16 | 24 | 32) {
            assert_eq!(aes::gcm_seal(&key, &nonce, &aad, &msg), aes::gcm_seal_portable(&key, &nonce, &aad, &msg), "tcId {id}: seal");
        }
        n += 1;
    }
    println!("aes_gcm both paths: {n} cases equal, {skipped} with another nonce size skipped");
    assert_eq!(n, 197, "the vectors file changed: check the count");
}

#[test]
fn random_lengths_and_alignments_the_same_on_both_paths() {
    let mut r = Rng(0x5048_4149_2d47_434d);
    let mut lens: Vec<usize> = (0..=300).collect();
    lens.extend([511, 512, 513, 1023, 1024, 1025, 4095, 4096, 4097, 16383, 16384, 16385, 65536 + 7]);
    for (i, &len) in lens.iter().enumerate() {
        let key = r.bytes([16, 24, 32][i % 3]);
        let nonce: [u8; 12] = r.bytes(12).try_into().unwrap();
        let aad_len = r.below(70);
        let aad = r.bytes(aad_len);
        // the plain text at every offset 0..16 inside a bigger buffer: unaligned loads
        let off = i % 16;
        let mut buf = r.bytes(len + off);
        let plain = &buf[off..];
        let a = aes::gcm_seal(&key, &nonce, &aad, plain);
        let b = aes::gcm_seal_portable(&key, &nonce, &aad, plain);
        assert_eq!(a, b, "seal, length {len}, key {} bytes, offset {off}", key.len());
        let mut sealed = vec![0u8; off];
        sealed.extend_from_slice(&a);
        assert_eq!(aes::gcm_open(&key, &nonce, &aad, &sealed[off..]).as_deref(), Some(plain), "open, length {len}");
        // one bit changed anywhere: both refuse
        let bit = r.below(a.len() * 8);
        sealed[off + bit / 8] ^= 1 << (bit % 8);
        assert_eq!(aes::gcm_open(&key, &nonce, &aad, &sealed[off..]), None, "a changed bit, length {len}");
        assert_eq!(aes::gcm_open_portable(&key, &nonce, &aad, &sealed[off..]), None);
        buf.clear();
    }
}

/// The counter's last 32 bits wrap (inc32 of SP 800-38D 6.2) the same on both paths: nonces are
/// 96 bits, so J0's counter is 1, and wrapping needs 2^32 blocks; the 8-block loop's carries are
/// what this checks, at every length around a multiple of 128 bytes.
#[test]
fn eight_block_batches_and_their_tails() {
    let mut r = Rng(7);
    for len in 0..1200 {
        let key = r.bytes(16);
        let nonce: [u8; 12] = r.bytes(12).try_into().unwrap();
        let plain = r.bytes(len);
        assert_eq!(aes::gcm_seal(&key, &nonce, b"", &plain), aes::gcm_seal_portable(&key, &nonce, b"", &plain), "length {len}");
    }
}

#[test]
fn the_field_multiply_agrees() {
    let mut r = Rng(42);
    let Some(_) = aes_ni::gf_mul_hw(1, 1) else {
        return println!("no PCLMULQDQ here: nothing to compare");
    };
    let special = [0u128, 1, 1 << 127, u128::MAX, 0xe1 << 120, 1 << 64, (1 << 64) - 1];
    for &a in &special {
        for &b in &special {
            assert_eq!(aes_ni::gf_mul_hw(a, b), Some(aes::gf_mul_portable(a, b)), "{a:x} * {b:x}");
        }
    }
    for _ in 0..100_000 {
        let a = ((r.next() as u128) << 64) | r.next() as u128;
        let b = ((r.next() as u128) << 64) | r.next() as u128;
        assert_eq!(aes_ni::gf_mul_hw(a, b), Some(aes::gf_mul_portable(a, b)), "{a:x} * {b:x}");
    }
}

/// A tag shorter than 128 bits is never taken, on either path: every sealed text shorter than the
/// tag (0-15 bytes, the empty one too), and a right seal with its tag cut short by 1-16 bytes, or a
/// tag of the right length with any byte changed. NIST's GCMVS short-tag cases are skipped in
/// nist_cavp.rs (TLS and SSH send the whole tag); this is the refusal that skip relies on.
#[test]
fn short_and_cut_tags_are_refused_on_both_paths() {
    let key = [7u8; 16];
    let nonce = [9u8; 12];
    for n in 0..16 {
        let short = vec![0u8; n];
        assert!(aes::gcm_open(&key, &nonce, b"", &short).is_none(), "{n} bytes");
        assert!(aes::gcm_open_portable(&key, &nonce, b"", &short).is_none(), "{n} bytes, portable");
    }
    for msg_len in [0usize, 1, 15, 16, 17, 100] {
        let msg = vec![0x5au8; msg_len];
        let sealed = aes::gcm_seal(&key, &nonce, b"aad", &msg);
        assert_eq!(aes::gcm_open(&key, &nonce, b"aad", &sealed).as_deref(), Some(&msg[..]));
        for cut in 1..=16 {
            let s = &sealed[..sealed.len() - cut];
            assert!(aes::gcm_open(&key, &nonce, b"aad", s).is_none(), "len {msg_len} cut {cut}");
            assert!(aes::gcm_open_portable(&key, &nonce, b"aad", s).is_none(), "len {msg_len} cut {cut}, portable");
        }
        for i in sealed.len() - 16..sealed.len() {
            let mut s = sealed.clone();
            s[i] ^= 1;
            assert!(aes::gcm_open(&key, &nonce, b"aad", &s).is_none(), "len {msg_len} tag byte {i}");
            assert!(aes::gcm_open_portable(&key, &nonce, b"aad", &s).is_none());
        }
    }
}
