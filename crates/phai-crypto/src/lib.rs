//! `phai-crypto`: the hashes, signatures and ciphers Phai's crates use (docs/blueprint.md 2.2).
//!
//! Each one is written from its specification and tested against the specification's own
//! examples. Now: SHA-256 (FIPS 180-4, sections 4.1.2, 4.2.2, 5.1.1, 5.3.3 and 6.2), for
//! `phai-backup`; SHA-512 (FIPS 180-4, 6.4) and Ed25519 (RFC 8032), for signed updates (ก6).
//! For TLS 1.3 (`phai-tls`): HMAC-SHA-256 and HKDF (RFC 2104, 5869), X25519 (RFC 7748),
//! ChaCha20-Poly1305 (RFC 8439), AES-128/256 and GCM (FIPS 197, SP 800-38D). For `phai-vpn`:
//! BLAKE2s (RFC 7693) and XChaCha20-Poly1305 (draft-irtf-cfrg-xchacha). For disk encryption
//! (docs/disk-encryption.md): BLAKE2b (RFC 7693), Argon2 (RFC 9106), PBKDF2 (RFC 8018), XTS-AES
//! (IEEE 1619) and LUKS's AF splitter; the recovery key's digits, shared by the disk and the
//! backups (`recovery`). For OpenSSH's key files with a passphrase: Blowfish and bcrypt_pbkdf (`bcrypt`), AES-CTR
//! (SP 800-38A 6.5, [`aes::ctr128`]). For PHS's openssl functions, reading old PKCS #12 files only: AES-CBC
//! decryption, 3DES-CBC and RC2-CBC decryption (`des`, `rc2`; docs/security.md section 5).
//!
//! Secrets are wiped when they are no longer needed ([`zeroize`]): key schedules, hash states,
//! HMAC pads, the scalars and nonces of signing, and the stack below the signing paths.

// `unsafe` is denied in every file but one: aes_ni.rs, whose calls into the processor's AES
// and carry-less multiply are made only after the processor was seen to have them (its header
// says why that is sound; docs/security.md rule 4). The test below keeps it that way. aes_ni.rs is
// compiled only with `std` (Server and Desktop programs): the kernel's no_std build takes the
// portable constant-time AES alone, so no `unsafe` of this crate is in the kernel at all.
#![cfg_attr(not(any(feature = "std", test)), no_std)]
#![deny(unsafe_code)]

extern crate alloc;
use alloc::string::String;

pub(crate) enum RefOrOwned<'a, T> {
    #[cfg_attr(not(any(feature = "std", test)), allow(dead_code))]
    Ref(&'a T),
    #[cfg_attr(any(feature = "std", test), allow(dead_code))]
    Owned(T),
}

impl<T> core::ops::Deref for RefOrOwned<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        match self {
            RefOrOwned::Ref(r) => r,
            RefOrOwned::Owned(v) => v,
        }
    }
}

pub mod aes;
#[cfg(feature = "std")]
pub mod aes_ni;
pub mod af;
pub mod argon2;
pub mod bcrypt;
pub mod des;
pub mod bignum;
pub mod blake2b;
pub mod blake2s;
pub mod chacha;
pub mod cmac;
pub mod crc;
pub mod ecdsa;
pub mod ed25519;
pub mod elligator;
pub mod keywrap;
pub mod mac;
pub mod otp;
pub mod rc2;
pub mod md;
pub mod mont64;
pub mod p256;
pub mod p384;
pub mod pbkdf2;
pub mod recovery;
pub mod rsa;
pub mod sha512;
pub mod shacrypt;
pub mod x25519;
mod weierstrass;

/// Writes zeros over a secret that is no longer needed, writes the compiler must keep (see
/// [`wipe`]). Copies made earlier (a `Vec` that grew and moved, values moved on the
/// stack or held in registers) are not reached: wipe each buffer that held the secret.
///
/// Inside the crate, what holds a private key, a nonce or a value made from them is wiped before
/// the function returns, on every way out: the scalars and their copies, the ladders' and
/// accumulators' points, the inverses, the 512-bit numbers reduced mod L, the hashes' message
/// schedules (W) and buffered blocks. The many short-lived temporaries of each field step (the
/// limbs and partial products inside one multiplication, values the compiler spilled) are not
/// named one by one: after signing, making a key or an X25519 ladder, [`wipe_stack`] writes zeros
/// over the stack those steps used. Still not reached: values left in registers (overwritten by
/// the next code that runs) and what the caller keeps. The heap numbers of `bignum.rs` (RSA and
/// `ecdsa.rs`'s variable-time ECDH) are [`bignum::Limbs`], which wipe their whole buffer on drop.
pub fn zeroize(buf: &mut [u8]) {
    wipe(buf);
}

/// What [`wipe`] can clear: plain integers, for which zero is a valid value.
pub(crate) trait Word: Copy {
    const ZERO: Self;
}
impl Word for u8 {
    const ZERO: u8 = 0;
}
impl Word for u32 {
    const ZERO: u32 = 0;
}
impl Word for u64 {
    const ZERO: u64 = 0;
}
impl Word for u128 {
    const ZERO: u128 = 0;
}

/// Zeros over every element of `buf` (bytes, or the words of a key schedule, a hash state or a
/// field element), then the buffer handed to [`std::hint::black_box`] and a compiler fence: the
/// optimizer must assume the zeros are read, so it cannot drop them as dead stores, even just
/// before the buffer is freed or goes out of scope. Safe Rust (the crate denies `unsafe`, aes_ni.rs's calls into the processor aside): a
/// volatile write would be the language's own promise, `black_box` is the compiler's best
/// effort, which rustc keeps today (an opaque use the optimizer cannot see through).
pub(crate) fn wipe<T: Word>(buf: &mut [T]) {
    for x in buf.iter_mut() {
        *x = T::ZERO;
    }
    core::hint::black_box(&mut *buf);
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
    #[cfg(test)]
    tests::WIPES.with(|n| n.set(n.get() + 1));
}

/// `x` with its value hidden from the optimizer: every mask made from a secret goes through it before it is
/// used. Without it the optimizer sees that a mask is all ones or all zeros and turns
/// `(a & m) | (b & !m)` back into a branch: rustc 1.100 at opt-level 3 made P-256's masked scan of 16
/// points a chain of `cmp` and `je` on the secret nibble, reading only the entry it names (seen in the
/// assembly, 2026-12-22). As in [`wipe`], `black_box` is the compiler's best effort, not a promise:
/// docs/cert/phai-crypto.md 2 says how the assembly is read again after a new rustc.
#[inline(always)]
pub(crate) fn hidden<T>(x: T) -> T {
    core::hint::black_box(x)
}

/// How much stack [`wipe_stack`] clears: the deepest signing path (Ed25519's sign down to one
/// field multiplication, P-256's ladder, SHA-512's compress) went about 3 KiB below its caller,
/// in release and in dev builds (measured 2026-12-12, x86-64); 16 KiB leaves room for builds at
/// opt-level 0 and other targets, at about 2 us a call.
const STACK_WIPE: usize = 16 * 1024;

/// Zeros over the stack just below the caller, where the functions it called kept their
/// temporaries (a field element's limbs, a product's partial sums, spilled values). Called by a
/// function that worked on a secret, after that work and before it returns: its callees' frames
/// lay where this function's frame lies now. Never inlined, so it has a frame of its own.
#[inline(never)]
pub(crate) fn wipe_stack() {
    let mut below = [0u64; STACK_WIPE / 8];
    wipe(&mut below);
    #[cfg(test)]
    tests::STACK_WIPES.with(|n| n.set(n.get() + 1));
}

/// SHA-256's constants K (FIPS 180-4, 4.2.2): the first 32 bits of the fractional parts of the
/// cube roots of the first 64 primes. A test derives them again with whole-number arithmetic.
const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// The initial hash value H(0) (FIPS 180-4, 5.3.3): the first 32 bits of the fractional parts of
/// the square roots of the first 8 primes.
const H0: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];

/// SHA-256 over a stream of bytes: [`Sha256::update`] as they come, [`Sha256::finish`] at the end.
#[derive(Clone)]
pub struct Sha256 {
    h: [u32; 8],
    block: [u8; 64],
    used: usize,
    /// The message's length so far, in bytes.
    length: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Sha256::new()
    }
}

/// The state and the buffered block may hold a secret (an HMAC key's pad, a password): wiped.
impl Drop for Sha256 {
    fn drop(&mut self) {
        wipe(&mut self.h);
        wipe(&mut self.block);
    }
}

impl Sha256 {
    pub fn new() -> Sha256 {
        Sha256 { h: H0, block: [0; 64], used: 0, length: 0 }
    }

    /// The digest of `data` at once.
    pub fn digest(data: &[u8]) -> [u8; 32] {
        let mut s = Sha256::new();
        s.update(data);
        s.finish()
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);
        if self.used > 0 {
            let take = (64 - self.used).min(data.len());
            self.block[self.used..self.used + take].copy_from_slice(&data[..take]);
            self.used += take;
            data = &data[take..];
            if self.used < 64 {
                return;
            }
            let mut block = self.block;
            compress(&mut self.h, &block);
            wipe(&mut block);
            self.used = 0;
        }
        let mut chunks = data.chunks_exact(64);
        for c in &mut chunks {
            compress(&mut self.h, c.try_into().expect("64 bytes"));
        }
        let rest = chunks.remainder();
        self.block[..rest.len()].copy_from_slice(rest);
        self.used = rest.len();
    }

    /// The digest: padding (5.1.1) is a 1 bit, zeros, then the length in bits as 64 bits.
    pub fn finish(mut self) -> [u8; 32] {
        let bits = self.length.wrapping_mul(8);
        let mut pad = [0u8; 72];
        pad[0] = 0x80;
        let zeros = (55usize.wrapping_sub(self.used)) % 64;
        self.update(&pad[..1 + zeros]);
        self.update(&bits.to_be_bytes());
        debug_assert_eq!(self.used, 0);
        let mut out = [0u8; 32];
        for (o, h) in out.chunks_exact_mut(4).zip(self.h) {
            o.copy_from_slice(&h.to_be_bytes());
        }
        out
    }
}

/// One 512-bit block (FIPS 180-4, 6.2.2), with the functions of 4.1.2.
fn compress(h: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (t, word) in block.chunks_exact(4).enumerate() {
        w[t] = u32::from_be_bytes(word.try_into().expect("4 bytes"));
    }
    for t in 16..64 {
        let s0 = w[t - 15].rotate_right(7) ^ w[t - 15].rotate_right(18) ^ (w[t - 15] >> 3);
        let s1 = w[t - 2].rotate_right(17) ^ w[t - 2].rotate_right(19) ^ (w[t - 2] >> 10);
        w[t] = w[t - 16].wrapping_add(s0).wrapping_add(w[t - 7]).wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for t in 0..64 {
        let big_s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh.wrapping_add(big_s1).wrapping_add(ch).wrapping_add(K[t]).wrapping_add(w[t]);
        let big_s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = big_s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
        *x = x.wrapping_add(y);
    }
    // the message schedule is the block itself, and the block may be a key or a password
    wipe(&mut w);
}

/// Lowercase hexadecimal, as `sha256sum` prints a digest.
pub fn hex(bytes: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(D[(b >> 4) as usize] as char);
        s.push(D[(b & 15) as usize] as char);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// How many times [`wipe`] and [`wipe_stack`] ran on this thread (tests run in threads).
        pub(crate) static WIPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        pub(crate) static STACK_WIPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    const PRIMES: [u128; 64] = [
        2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97, 101, 103, 107, 109, 113, 127, 131, 137, 139, 149, 151, 157, 163,
        167, 173, 179, 181, 191, 193, 197, 199, 211, 223, 227, 229, 233, 239, 241, 251, 257, 263, 269, 271, 277, 281, 283, 293, 307, 311,
    ];

    /// The largest x with x^k <= n.
    fn root(n: u128, k: u32) -> u128 {
        let (mut lo, mut hi) = (0u128, 1u128 << 64);
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            match mid.checked_pow(k) {
                Some(p) if p <= n => lo = mid,
                _ => hi = mid - 1,
            }
        }
        lo
    }

    /// The wipe clears bytes and words, and `unsafe` is denied in the crate and allowed in one
    /// file only: aes_ni.rs, on its three functions that call into the processor after the
    /// processor was seen to have the instructions, one `unsafe` block each (the wipe is safe
    /// Rust, kept by `black_box`).
    #[test]
    fn the_wipe_clears_and_unsafe_is_only_in_aes_ni() {
        let mut b = [0xa5u8; 37];
        zeroize(&mut b);
        assert!(b.iter().all(|&x| x == 0));
        let mut w = [u64::MAX; 5];
        wipe(&mut w);
        assert_eq!(w, [0; 5]);
        let mut v = vec![7u32; 9];
        wipe(&mut v);
        assert!(v.iter().all(|&x| x == 0));
        wipe::<u8>(&mut []);
        let src = include_str!("lib.rs");
        assert!(src.contains(concat!("#![deny(", "unsafe_code)]")));
        // aes_ni.rs only with std: the kernel (no_std) holds none of this crate's unsafe
        assert!(src.contains(concat!("#[cfg(feature = \"std\")]\npub mod ", "aes_ni;")));
        assert_eq!(src.matches(concat!("mod ", "aes_ni")).count(), 1);
        // the sources are read where they are: a test program run on another machine (Alpine-Phai) has none
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let Ok(files) = std::fs::read_dir(dir) else { return };
        for e in files {
            let path = e.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let allows = text.matches(concat!("#[allow(", "unsafe_code)]")).count();
            let blocks = text.matches(concat!("unsafe", " {")).count();
            assert!(!text.contains(concat!("#![allow(", "unsafe_code)]")), "{path:?}");
            if path.file_name().is_some_and(|n| n == "aes_ni.rs") {
                assert_eq!((allows, blocks), (3, 3), "aes_ni.rs: three allowed functions, one block each");
                assert_eq!(text.matches("SAFETY:").count(), 3);
            } else {
                assert_eq!((allows, blocks), (0, 0), "{path:?} holds unsafe");
            }
        }
    }

    /// Wiping the buffers before they are returned must not touch what is returned: the keyed
    /// functions give the same answers twice in a row, as their known-answer tests check.
    #[test]
    fn wiping_leaves_the_answers_alone() {
        let k = [9u8; 32];
        assert_eq!(mac::hmac_sha256(&k, b"m"), mac::hmac_sha256(&k, b"m"));
        assert_eq!(mac::hmac(mac::Hash::Sha256, &k, b"m"), mac::hmac_sha256(&k, b"m").to_vec());
        assert_eq!(mac::hkdf_expand(&k, b"i", 45).len(), 45);
        assert_eq!(ed25519::sign(&k, b"m"), ed25519::sign(&k, b"m"));
        assert_eq!(x25519::public(&k), x25519::public(&k));
        assert_eq!(p256::sign(&k, &k), p256::sign(&k, &k));
        let s = chacha::seal(&k, &[1; 12], b"a", b"plain");
        assert_eq!(chacha::open(&k, &[1; 12], b"a", &s).as_deref(), Some(&b"plain"[..]));
    }

    /// Every way that works on a private key or a nonce runs its wipes and clears the stack
    /// after itself (counted on this thread), and the answers stay those of the known-answer tests.
    #[test]
    fn the_secret_paths_wipe() {
        let count = |f: &dyn Fn()| {
            let (w, s) = (WIPES.with(|n| n.get()), STACK_WIPES.with(|n| n.get()));
            f();
            (WIPES.with(|n| n.get()) - w, STACK_WIPES.with(|n| n.get()) - s)
        };
        let k = [9u8; 32];
        use std::hint::black_box as keep;
        let paths: [(&str, usize, &dyn Fn()); 6] = [
            ("ed25519 sign", 20, &|| { keep(ed25519::sign(&k, b"m")); }),
            ("ed25519 public key", 10, &|| { keep(ed25519::public_key(&k)); }),
            ("p256 sign", 15, &|| { keep(p256::sign(&k, &k)); }),
            ("p256 public key", 5, &|| { keep(p256::public_key(&k)); }),
            ("p256 nonce", 5, &|| { keep(p256::rfc6979_k(&k, &k)); }),
            ("x25519", 5, &|| { keep(x25519::public(&k)); }),
        ];
        for (name, at_least, f) in paths {
            let (wipes, stacks) = count(f);
            assert!(wipes >= at_least, "{name}: {wipes} wipes");
            assert!(stacks >= 1, "{name}: the stack was not cleared");
        }
        // a message schedule wiped per block: two blocks, at least two wipes
        let (wipes, _) = count(&|| { keep(Sha256::digest(&[1; 100])); });
        assert!(wipes >= 2);
        let (wipes, _) = count(&|| { keep(sha512::Sha512::digest(&[1; 200])); });
        assert!(wipes >= 2);
        // the same signatures as before the wipes (RFC 8032 7.1 test 1, RFC 6979 A.2.5)
        let seed: [u8; 32] = core::array::from_fn(|i| u8::from_str_radix(&"9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60"[i * 2..i * 2 + 2], 16).unwrap());
        assert_eq!(hex(&ed25519::sign(&seed, b"")), "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b");
        let x: [u8; 32] = core::array::from_fn(|i| u8::from_str_radix(&"C9AFA9D845BA75166B5C215767B1D6934E50C3DB36E89B127B8A622B120F6721"[i * 2..i * 2 + 2], 16).unwrap());
        let (_, s) = p256::sign(&x, &Sha256::digest(b"sample")).unwrap();
        assert_eq!(hex(&s), "f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8");
    }

    /// What the work costs (run on purpose: `cargo test --release -p phai-crypto -- --ignored
    /// --nocapture timings`): signing, the key ladder and hashing, per call.
    #[test]
    #[ignore]
    fn timings() {
        let time = |name: &str, n: u32, f: &mut dyn FnMut()| {
            f();
            let t = std::time::Instant::now();
            for _ in 0..n {
                f();
            }
            println!("{name}: {:.1} us", t.elapsed().as_secs_f64() * 1e6 / n as f64);
        };
        let k = [9u8; 32];
        let mut sink = 0u8;
        time("ed25519 sign", 300, &mut || sink ^= ed25519::sign(&k, b"message")[0]);
        time("p256 sign", 100, &mut || sink ^= p256::sign(&k, &k).unwrap().0[0]);
        time("x25519", 300, &mut || sink ^= x25519::public(&k)[0]);
        let mb = vec![7u8; 1 << 20];
        time("sha256 1 MiB", 50, &mut || sink ^= Sha256::digest(&mb)[0]);
        time("sha512 1 MiB", 50, &mut || sink ^= sha512::Sha512::digest(&mb)[0]);
        time("sha512-crypt 5000 rounds", 20, &mut || sink ^= shacrypt::sha512_crypt(b"pw", b"saltsalt", None).len() as u8);
        let c = ecdsa::Curve::p256();
        let peer = c.public(&[0x22; 32]);
        time("p256 ECDH shared (bignum)", 50, &mut || sink ^= c.shared(&k, &peer).unwrap()[0]);
        println!("({sink})");
    }

    #[test]
    fn constants_from_their_definition() {
        // cbrt(p) * 2^32 = cbrt(p * 2^96); its low 32 bits are the fractional part's first 32 bits.
        for (i, p) in PRIMES.iter().enumerate() {
            assert_eq!(root(p << 96, 3) as u32, K[i], "K[{i}]");
        }
        for (i, p) in PRIMES[..8].iter().enumerate() {
            assert_eq!(root(p << 64, 2) as u32, H0[i], "H0[{i}]");
        }
    }

    fn sha(data: &[u8]) -> String {
        hex(&Sha256::digest(data))
    }

    #[test]
    fn the_standards_examples() {
        // FIPS 180-4's examples (NIST's "SHA256.pdf"): one block, two blocks, a million 'a'.
        assert_eq!(sha(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(sha(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
        assert_eq!(sha(&vec![b'a'; 1_000_000]), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
        assert_eq!(sha(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    }

    #[test]
    fn in_pieces_is_the_same_as_at_once() {
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 7 + i / 3) as u8).collect();
        let whole = Sha256::digest(&data);
        // every length around a block's edge, and pieces of every size
        for n in [0, 1, 55, 56, 63, 64, 65, 119, 120, 128, 999, 1000] {
            assert_eq!(Sha256::digest(&data[..n]), { let mut s = Sha256::new(); for c in data[..n].chunks(1) { s.update(c); } s.finish() }, "length {n}");
        }
        for piece in 1..130 {
            let mut s = Sha256::new();
            for c in data.chunks(piece) {
                s.update(c);
            }
            assert_eq!(s.finish(), whole, "pieces of {piece}");
        }
    }
}

#[cfg(test)]
mod sigtests;
