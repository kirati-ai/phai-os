//! AES-GCM on the processor's own AES and carry-less multiply instructions (Intel's AES-NI and
//! PCLMULQDQ, on x86-64 since 2010), chosen at run time when the processor has them; every other
//! machine takes the portable code in `aes.rs`, which stays the reference: the differential test
//! (tests/aes_gcm_paths.rs) gives every Wycheproof AES-GCM vector and random lengths and
//! alignments to both, and they must agree byte for byte.
//!
//! Constant time: AESENC, AESENCLAST and PCLMULQDQ take the same time whatever their operands, so
//! nothing here branches or indexes on a key, a counter or GHASH's H; the only branch is on what
//! the processor can do. The round keys are made by the same `expand_key` as the portable path.
//!
//! `unsafe`: this file alone in phai-crypto may hold it (`lib.rs` denies it, and its test checks
//! that no other file allows it), and only in [`seal`] and [`open`]: the call into the functions
//! compiled for AES, PCLMULQDQ, SSSE3 and SSE4.1, made only after `is_x86_feature_detected!` has
//! said the processor has all four. Calling such a function on a processor without them would be
//! undefined behaviour; the check is the whole of the proof. The instructions themselves are safe
//! Rust inside those functions (no pointers: blocks go in and out through 64-bit halves).
//! docs/security.md rule 4 names this place.
//!
//! Compiled only with the `std` feature (lib.rs): the kernel's no_std build has no way to ask the
//! processor safely and takes the portable code alone, so none of this file is in the kernel.

#[cfg(not(feature = "std"))]
compile_error!("aes_ni.rs holds unsafe and is for std builds only: lib.rs compiles it under feature \"std\"");

use alloc::vec::Vec;

#[cfg(target_arch = "x86_64")]
mod x86 {
    use alloc::vec::Vec;
    use core::arch::x86_64::*;

    /// The processor has every instruction the functions below are compiled for. Asked once.
    pub(super) fn available() -> bool {
        static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *HAS.get_or_init(|| {
            std::is_x86_feature_detected!("aes")
                && std::is_x86_feature_detected!("pclmulqdq")
                && std::is_x86_feature_detected!("ssse3")
                && std::is_x86_feature_detected!("sse4.1")
        })
    }

    /// 16 bytes as AES-NI holds them: byte 0 the lowest.
    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn load(b: &[u8; 16]) -> __m128i {
        let x = u128::from_le_bytes(*b);
        _mm_set_epi64x((x >> 64) as u64 as i64, x as u64 as i64)
    }

    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn store(v: __m128i) -> [u8; 16] {
        let lo = _mm_extract_epi64::<0>(v) as u64 as u128;
        let hi = _mm_extract_epi64::<1>(v) as u64 as u128;
        ((hi << 64) | lo).to_le_bytes()
    }

    /// A GHASH value as the portable code holds it (`u128::from_be_bytes` of the block) put in a
    /// register as a 128-bit number.
    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn from_u128(x: u128) -> __m128i {
        _mm_set_epi64x((x >> 64) as u64 as i64, x as u64 as i64)
    }

    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn to_u128(v: __m128i) -> u128 {
        ((_mm_extract_epi64::<1>(v) as u64 as u128) << 64) | (_mm_extract_epi64::<0>(v) as u64 as u128)
    }

    /// A block's bytes as that number (the block read big-endian): its bytes turned around.
    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn reflect(v: __m128i) -> __m128i {
        _mm_shuffle_epi8(v, _mm_set_epi8(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15))
    }

    /// Multiplication in GCM's field (SP 800-38D 6.3) of two numbers held as above: the 256-bit
    /// carry-less product from four 64-bit multiplies, shifted left one bit (the field's
    /// bits are reflected), then reduced by x^128 + x^7 + x^2 + x + 1 (Intel's white paper
    /// "Carry-Less Multiplication and Its Usage for Computing the GCM Mode", algorithm 5).
    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn gf_mul(a: __m128i, b: __m128i) -> __m128i {
        let (lo, hi) = clmul(a, b);
        reduce(lo, hi)
    }

    /// The 256-bit carry-less product, unreduced: products of several blocks are added (XOR)
    /// and reduced once, as the shift and the reduction are linear.
    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn clmul(a: __m128i, b: __m128i) -> (__m128i, __m128i) {
        let lo = _mm_clmulepi64_si128::<0x00>(a, b);
        let mid = _mm_xor_si128(_mm_clmulepi64_si128::<0x10>(a, b), _mm_clmulepi64_si128::<0x01>(a, b));
        let hi = _mm_clmulepi64_si128::<0x11>(a, b);
        (_mm_xor_si128(lo, _mm_slli_si128::<8>(mid)), _mm_xor_si128(hi, _mm_srli_si128::<8>(mid)))
    }

    /// hi:lo, a 256-bit product, shifted left one bit and reduced to a field element.
    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn reduce(mut lo: __m128i, mut hi: __m128i) -> __m128i {
        // the 256 bits hi:lo shifted left by one
        let c_lo = _mm_srli_epi32::<31>(lo);
        let c_hi = _mm_srli_epi32::<31>(hi);
        lo = _mm_slli_epi32::<1>(lo);
        hi = _mm_slli_epi32::<1>(hi);
        let top = _mm_srli_si128::<12>(c_lo);
        lo = _mm_or_si128(lo, _mm_slli_si128::<4>(c_lo));
        hi = _mm_or_si128(_mm_or_si128(hi, _mm_slli_si128::<4>(c_hi)), top);
        // reduced
        let t = _mm_xor_si128(_mm_xor_si128(_mm_slli_epi32::<31>(lo), _mm_slli_epi32::<30>(lo)), _mm_slli_epi32::<25>(lo));
        let carry = _mm_srli_si128::<4>(t);
        lo = _mm_xor_si128(lo, _mm_slli_si128::<12>(t));
        let mut r = _mm_xor_si128(_mm_xor_si128(_mm_srli_epi32::<1>(lo), _mm_srli_epi32::<2>(lo)), _mm_srli_epi32::<7>(lo));
        r = _mm_xor_si128(r, carry);
        _mm_xor_si128(hi, _mm_xor_si128(lo, r))
    }

    /// The round keys, made by the same expansion as the portable path. Wiped by [`wipe`] before
    /// every return of the functions that make them (a Drop could not use the instructions).
    struct Keys {
        rk: [__m128i; 15],
        rounds: usize,
    }

    /// Zeros over every round key, kept from being optimised away.
    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn wipe(k: &mut Keys) {
        for r in k.rk.iter_mut() {
            *r = _mm_setzero_si128();
        }
        core::hint::black_box(&mut k.rk);
        core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
    }

    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn keys(key: &[u8]) -> Option<Keys> {
        let mut w = crate::aes::expand_key(key)?;
        let mut rk = [_mm_setzero_si128(); 15];
        let rounds = w.len() / 4 - 1;
        for (i, c) in w.chunks(4).enumerate() {
            let bytes: [u8; 16] = core::array::from_fn(|j| c[j / 4][j % 4]);
            rk[i] = load(&bytes);
        }
        crate::zeroize(w.as_flattened_mut());
        Some(Keys { rk, rounds })
    }

    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn encrypt1(k: &Keys, b: __m128i) -> __m128i {
        let mut s = _mm_xor_si128(b, k.rk[0]);
        for r in 1..k.rounds {
            s = _mm_aesenc_si128(s, k.rk[r]);
        }
        _mm_aesenclast_si128(s, k.rk[k.rounds])
    }

    /// Eight blocks through the rounds side by side (the instruction's latency hidden).
    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn encrypt8(k: &Keys, b: &mut [__m128i; 8]) {
        for x in b.iter_mut() {
            *x = _mm_xor_si128(*x, k.rk[0]);
        }
        for r in 1..k.rounds {
            for x in b.iter_mut() {
                *x = _mm_aesenc_si128(*x, k.rk[r]);
            }
        }
        for x in b.iter_mut() {
            *x = _mm_aesenclast_si128(*x, k.rk[k.rounds]);
        }
    }

    /// CTR from J0 + 1 (SP 800-38D 7.1 step 3), the counter the last 32 bits, wrapping as inc32.
    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn ctr(k: &Keys, j0: &[u8; 16], data: &mut [u8]) {
        let mut ctrv = u32::from_be_bytes([j0[12], j0[13], j0[14], j0[15]]);
        let block = |c: u32| {
            let mut b = *j0;
            b[12..].copy_from_slice(&c.to_be_bytes());
            load(&b)
        };
        let mut chunks = data.chunks_exact_mut(128);
        for chunk in &mut chunks {
            let mut ks: [__m128i; 8] = core::array::from_fn(|_| {
                ctrv = ctrv.wrapping_add(1);
                block(ctrv)
            });
            encrypt8(k, &mut ks);
            for (piece, s) in chunk.chunks_exact_mut(16).zip(ks) {
                let p: &mut [u8; 16] = piece.try_into().unwrap();
                *p = store(_mm_xor_si128(load(p), s));
            }
        }
        for piece in chunks.into_remainder().chunks_mut(16) {
            ctrv = ctrv.wrapping_add(1);
            let s = store(encrypt1(k, block(ctrv)));
            for (b, x) in piece.iter_mut().zip(s) {
                *b ^= x;
            }
        }
    }

    /// GHASH (SP 800-38D 6.4): four blocks at a time as Y = (Y + X1)H^4 + X2 H^3 + X3 H^2 + X4 H
    /// with one reduction, then the rest one by one; the same value as block by block.
    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn ghash(h: __m128i, aad: &[u8], ct: &[u8]) -> __m128i {
        let h2 = gf_mul(h, h);
        let h3 = gf_mul(h2, h);
        let h4 = gf_mul(h3, h);
        let block = |b: &[u8]| reflect(load(b.try_into().unwrap()));
        let mut y = _mm_setzero_si128();
        for part in [aad, ct] {
            let mut fours = part.chunks_exact(64);
            for f in &mut fours {
                let (a, b) = clmul(_mm_xor_si128(y, block(&f[..16])), h4);
                let (c, d) = clmul(block(&f[16..32]), h3);
                let (e, g) = clmul(block(&f[32..48]), h2);
                let (i, j) = clmul(block(&f[48..]), h);
                y = reduce(
                    _mm_xor_si128(_mm_xor_si128(a, c), _mm_xor_si128(e, i)),
                    _mm_xor_si128(_mm_xor_si128(b, d), _mm_xor_si128(g, j)),
                );
            }
            for chunk in fours.remainder().chunks(16) {
                let mut b = [0u8; 16];
                b[..chunk.len()].copy_from_slice(chunk);
                y = gf_mul(_mm_xor_si128(y, reflect(load(&b))), h);
            }
        }
        let lens = ((aad.len() as u128 * 8) << 64) | (ct.len() as u128 * 8);
        gf_mul(_mm_xor_si128(y, from_u128(lens)), h)
    }

    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    fn tag(k: &Keys, j0: &[u8; 16], aad: &[u8], ct: &[u8]) -> [u8; 16] {
        let h = reflect(encrypt1(k, _mm_setzero_si128()));
        let s = ghash(h, aad, ct);
        let e = u128::from_be_bytes(store(encrypt1(k, load(j0))));
        (e ^ to_u128(s)).to_be_bytes()
    }

    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    pub(super) fn seal_ni(key: &[u8], j0: &[u8; 16], aad: &[u8], plain: &[u8]) -> Option<Vec<u8>> {
        let mut k = keys(key)?;
        let mut out = Vec::with_capacity(plain.len() + 16);
        out.extend_from_slice(plain);
        ctr(&k, j0, &mut out);
        let t = tag(&k, j0, aad, &out);
        wipe(&mut k);
        out.extend_from_slice(&t);
        Some(out)
    }

    /// The tag checked first, in time that does not depend on where it differs; the plaintext
    /// made only when it is right.
    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    pub(super) fn open_ni(key: &[u8], j0: &[u8; 16], aad: &[u8], ct: &[u8], t: &[u8]) -> Option<Option<Vec<u8>>> {
        let mut k = keys(key)?;
        let want = tag(&k, j0, aad, ct);
        if want.iter().zip(t).fold(0u8, |a, (x, y)| a | (x ^ y)) != 0 {
            wipe(&mut k);
            return Some(None);
        }
        let mut out = ct.to_vec();
        ctr(&k, j0, &mut out);
        wipe(&mut k);
        Some(Some(out))
    }

    /// GCM's multiply alone, for the test against the portable one.
    #[target_feature(enable = "aes,pclmulqdq,ssse3,sse4.1")]
    pub(super) fn gf_mul_ni(a: u128, b: u128) -> u128 {
        to_u128(gf_mul(from_u128(a), from_u128(b)))
    }
}

/// Whether this machine takes the AES-NI path.
pub fn available() -> bool {
    #[cfg(target_arch = "x86_64")]
    return x86::available();
    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// Sealing on the processor's instructions: None when it has not got them, or the key is not 16,
/// 24 or 32 bytes (the caller then takes the portable path, which says so).
#[allow(unsafe_code)]
pub(crate) fn seal(key: &[u8], j0: &[u8; 16], aad: &[u8], plain: &[u8]) -> Option<Vec<u8>> {
    #[cfg(target_arch = "x86_64")]
    if x86::available() {
        // SAFETY: available() saw AES, PCLMULQDQ, SSSE3 and SSE4.1 on this processor, the four
        // features seal_ni is compiled for; it takes slices and touches no pointer itself
        return unsafe { x86::seal_ni(key, j0, aad, plain) };
    }
    let _ = (key, j0, aad, plain);
    None
}

/// Opening on the processor's instructions: None when it cannot (take the portable path), else
/// the answer: Some(None) for a wrong tag.
#[allow(unsafe_code)]
pub(crate) fn open(key: &[u8], j0: &[u8; 16], aad: &[u8], ct: &[u8], tag: &[u8]) -> Option<Option<Vec<u8>>> {
    // Only a whole 128-bit tag is ever checked: the comparison below zips the two, so a shorter
    // `tag` would be checked on its first bytes alone (an empty one on none). `gcm_open` always
    // hands 16 bytes, but the rule lives here too, so no other caller can make it weaker.
    if tag.len() != 16 {
        return Some(None);
    }
    #[cfg(target_arch = "x86_64")]
    if x86::available() {
        // SAFETY: as in seal: the four features were seen on this processor
        return unsafe { x86::open_ni(key, j0, aad, ct, tag) };
    }
    let _ = (key, j0, aad, ct, tag);
    None
}

/// GCM's field multiply on PCLMULQDQ, for the differential test; None without it.
#[doc(hidden)]
#[allow(unsafe_code)]
pub fn gf_mul_hw(a: u128, b: u128) -> Option<u128> {
    #[cfg(target_arch = "x86_64")]
    if x86::available() {
        // SAFETY: as in seal
        return Some(unsafe { x86::gf_mul_ni(a, b) });
    }
    let _ = (a, b);
    None
}
