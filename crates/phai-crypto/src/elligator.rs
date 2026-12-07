//! Elligator 2 onto Curve25519 (RFC 9380 section 6.7.1, with Curve25519's J = 486662, K = 1 and
//! Z = 2 from section 8.5): any 255-bit string becomes a point's u-coordinate, with no one
//! knowing its discrete logarithm. CPace (phai-link) makes its generator from the PIN this way.

use crate::ed25519::Fe;

/// (p - 1) / 2 = 2^254 - 10, little-endian: a^this is 1 for squares, p - 1 for the rest.
fn half() -> [u8; 32] {
    let mut e = [0xffu8; 32];
    e[0] = 0xf6;
    e[31] = 0x3f;
    e
}

/// Whether `a` is a square in GF(2^255 - 19) (zero counts, as RFC 9380 4 says).
fn is_square(a: Fe) -> bool {
    let r = a.pow(&half());
    r.is_zero() || r.eq(Fe::ONE)
}

fn rhs(x: Fe, j: Fe) -> Fe {
    // x^3 + J x^2 + x
    let x2 = x.square();
    x2.mul(x).add(j.mul(x2)).add(x)
}

/// The u-coordinate Elligator 2 maps `u` to (its top bit ignored, as RFC 7748 reads u).
pub fn map_to_curve25519(u: &[u8; 32]) -> [u8; 32] {
    let mut b = *u;
    b[31] &= 0x7f;
    let u = Fe::from_bytes(&b);
    let j = Fe::from_u64(486_662);
    // x1 = -J / (1 + Z u^2), with 1/0 taken as 0 (inv0); x1 = -J when that is 0
    let tv = Fe::ONE.add(Fe::from_u64(2).mul(u.square()));
    let x1 = j.neg().mul(tv.invert());
    let x1 = Fe::select(x1, j.neg(), x1.is_zero());
    let x2 = x1.neg().sub(j);
    let x = Fe::select(x2, x1, is_square(rhs(x1, j)));
    x.to_bytes()
}

/// Whether `u` is the u-coordinate of a point on Curve25519 (not its twist).
pub fn on_curve25519(u: &[u8; 32]) -> bool {
    is_square(rhs(Fe::from_bytes(u), Fe::from_u64(486_662)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_input_lands_on_the_curve() {
        // the base point 9 is on the curve; 2 is on the twist (its rhs, 2^3 + 4J + 2, is no square)
        let mut nine = [0u8; 32];
        nine[0] = 9;
        assert!(on_curve25519(&nine));
        let mut two = [0u8; 32];
        two[0] = 2;
        assert!(!on_curve25519(&two));
        // a thousand inputs, the edge ones too: each maps onto the curve, never the twist
        let mut seen = std::collections::HashSet::new();
        for i in 0u32..1000 {
            let mut u = [0u8; 32];
            u[..4].copy_from_slice(&i.wrapping_mul(2_654_435_761).to_le_bytes());
            u[31] = (i % 256) as u8;
            let x = map_to_curve25519(&u);
            assert!(on_curve25519(&x), "input {i}");
            seen.insert(x);
        }
        assert!(seen.len() > 990, "the map spreads its outputs");
        // u = 0: 1 + Z u^2 = 1, x1 = -J, and -J's rhs is J^2... it still lands on the curve
        assert!(on_curve25519(&map_to_curve25519(&[0; 32])));
        // the top bit is ignored
        let mut hi = [5u8; 32];
        hi[31] |= 0x80;
        let mut lo = hi;
        lo[31] &= 0x7f;
        assert_eq!(map_to_curve25519(&hi), map_to_curve25519(&lo));
    }
}
