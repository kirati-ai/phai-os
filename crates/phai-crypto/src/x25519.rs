//! X25519 key agreement, from RFC 7748 (sections 5 and 6.1): the Montgomery ladder on Curve25519,
//! sharing GF(2^255 - 19) with Ed25519. TLS 1.3's key share (RFC 8446 4.2.8.2).

use crate::ed25519::Fe;

/// Swaps a and b when `swap` is 1, with the same work either way.
fn cswap(swap: u64, a: &mut Fe, b: &mut Fe) {
    let mask = 0u64.wrapping_sub(swap);
    for i in 0..5 {
        let t = mask & (a.0[i] ^ b.0[i]);
        a.0[i] ^= t;
        b.0[i] ^= t;
    }
}

/// X25519(k, u): the scalar `k` (clamped as 5 says) times the point with u-coordinate `u`.
pub fn x25519(k: &[u8; 32], u: &[u8; 32]) -> [u8; 32] {
    let mut k = *k;
    k[0] &= 248;
    k[31] &= 127;
    k[31] |= 64;
    let x1 = Fe::from_bytes(u);
    let (mut x2, mut z2, mut x3, mut z3) = (Fe::ONE, Fe::ZERO, x1, Fe::ONE);
    let a24 = Fe::from_u64(121_665);
    let mut swap = 0u64;
    for t in (0..255).rev() {
        let kt = ((k[t / 8] >> (t % 8)) & 1) as u64;
        swap ^= kt;
        cswap(swap, &mut x2, &mut x3);
        cswap(swap, &mut z2, &mut z3);
        swap = kt;
        let a = x2.add(z2);
        let aa = a.square();
        let b = x2.sub(z2);
        let bb = b.square();
        let e = aa.sub(bb);
        let c = x3.add(z3);
        let d = x3.sub(z3);
        let da = d.mul(a);
        let cb = c.mul(b);
        x3 = da.add(cb).square();
        z3 = x1.mul(da.sub(cb).square());
        x2 = aa.mul(bb);
        z2 = e.mul(aa.add(a24.mul(e)));
    }
    cswap(swap, &mut x2, &mut x3);
    cswap(swap, &mut z2, &mut z3);
    let mut zi = z2.invert();
    let out = x2.mul(zi).to_bytes();
    // the copy of the private key, and the ladder that follows its bits; then the stack where
    // each step's temporaries (a, b, da, cb... and the limbs inside them) were kept
    crate::zeroize(&mut k);
    for f in [&mut x2, &mut z2, &mut x3, &mut z3, &mut zi] {
        crate::wipe(&mut f.0);
    }
    crate::wipe_stack();
    out
}

/// The shared secret of X25519 key agreement (RFC 7748 6.1), or None when it is all zeros: the
/// peer sent a point of small order, so the secret does not depend on our key. TLS 1.3 must
/// refuse it (RFC 8446 7.4.2). The check reads every byte whatever they hold.
pub fn shared(private: &[u8; 32], peer: &[u8; 32]) -> Option<[u8; 32]> {
    let out = x25519(private, peer);
    let any = out.iter().fold(0u8, |a, &b| a | b);
    (any != 0).then_some(out)
}

/// The public key of a private one: X25519(k, 9).
pub fn public(private: &[u8; 32]) -> [u8; 32] {
    let mut nine = [0u8; 32];
    nine[0] = 9;
    x25519(private, &nine)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex;

    fn b32(s: &str) -> [u8; 32] {
        core::array::from_fn(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
    }

    #[test]
    fn rfc7748_vectors() {
        // 5.2, the first test vector
        let k = b32("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4");
        let u = b32("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c");
        assert_eq!(hex(&x25519(&k, &u)), "c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552");
    }

    #[test]
    fn rfc7748_diffie_hellman() {
        // 6.1
        let a = b32("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
        let b = b32("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
        assert_eq!(hex(&public(&a)), "8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a");
        assert_eq!(hex(&public(&b)), "de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f");
        let s1 = x25519(&a, &public(&b));
        let s2 = x25519(&b, &public(&a));
        assert_eq!(s1, s2);
        assert_eq!(hex(&s1), "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
    }

    #[test]
    fn small_order_points_are_refused() {
        let k = b32("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4");
        // u = 0, u = 1, a point of order 8, and p - 1 (order 2)
        let mut one = [0u8; 32];
        one[0] = 1;
        let order8 = b32("e0eb7a7c3b41b8ae1656e3faf19fc46ada098deb9c32b1fd866205165f49b800");
        let p_1 = b32("ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f");
        for u in [[0u8; 32], one, order8, p_1] {
            assert_eq!(x25519(&k, &u), [0; 32]);
            assert_eq!(shared(&k, &u), None);
        }
        let b = b32("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
        assert_eq!(shared(&k, &public(&b)), Some(x25519(&k, &public(&b))));
    }
}
