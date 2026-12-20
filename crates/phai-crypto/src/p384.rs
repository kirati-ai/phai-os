//! ECDH and public keys on P-384 in constant time (SP 800-56A 5.7.1.2, the curve of SP 800-186
//! 3.2.1.4), on weierstrass.rs's field, complete formulas and ladder: TLS 1.3's secp384r1 key
//! share. Verifying stays in ecdsa.rs (public values).

use alloc::vec::Vec;
use crate::weierstrass::{self as w};

type L = w::L<6>;

const P: L = [0x0000_0000_ffff_ffff, 0xffff_ffff_0000_0000, 0xffff_ffff_ffff_fffe, 0xffff_ffff_ffff_ffff, 0xffff_ffff_ffff_ffff, 0xffff_ffff_ffff_ffff];
const N: L = [0xecec_196a_ccc5_2973, 0x581a_0db2_48b0_a77a, 0xc763_4d81_f437_2ddf, 0xffff_ffff_ffff_ffff, 0xffff_ffff_ffff_ffff, 0xffff_ffff_ffff_ffff];
const B: L = [0x2a85_c8ed_d3ec_2aef, 0xc656_398d_8a2e_d19d, 0x0314_088f_5013_875a, 0x181d_9c6e_fe81_4112, 0x988e_056b_e3f8_2d19, 0xb331_2fa7_e23e_e7e4];
const GX: L = [0x3a54_5e38_7276_0ab7, 0x5502_f25d_bf55_296c, 0x59f7_41e0_8254_2a38, 0x6e1d_3b62_8ba7_9b98, 0x8eb1_c71e_f320_ad74, 0xaa87_ca22_be8b_0537];
const GY: L = [0x7a43_1d7c_90ea_0e5f, 0x0a60_b1ce_1d7e_819d, 0xe9da_3113_b5f0_b8c0, 0xf8f4_1dbd_289a_147c, 0x5d9e_98bf_9292_dc29, 0x3617_de4a_9626_2c6f];

/// The curve, with G's table, made once.
#[cfg(any(feature = "std", test))]
static CURVE: std::sync::LazyLock<w::Curve<6>> = std::sync::LazyLock::new(|| w::Curve::new(P, &B, &GX, &GY));

fn curve() -> crate::RefOrOwned<'static, w::Curve<6>> {
    #[cfg(any(feature = "std", test))]
    {
        crate::RefOrOwned::Ref(&CURVE)
    }
    #[cfg(not(any(feature = "std", test)))]
    {
        crate::RefOrOwned::Owned(w::Curve::new(P, &B, &GX, &GY))
    }
}

#[cfg(test)]
pub(crate) fn test_curve() -> &'static w::Curve<6> {
    &CURVE
}

#[cfg(test)]
pub(crate) fn test_n() -> L {
    N
}

/// ECDSA verification (FIPS 186-5 6.4.2) of (r, s) over `hash` with the public point
/// (04 || x || y): G's table and the window, on 64-bit limbs. Public values: variable time.
pub fn verify(public: &[u8], hash: &[u8], r: &[u8], s: &[u8]) -> bool {
    curve().verify(&N, public, hash, r, s)
}

/// ECDH in constant time: the x coordinate (48 bytes) of `private` x Q, Q the peer's point
/// (04 || x || y, 97 bytes). None for a point that is not one (checked: coordinates below p, on
/// the curve), a scalar outside 1..n-1, or a result at infinity.
pub fn shared(private: &[u8; 48], peer: &[u8]) -> Option<[u8; 48]> {
    curve().shared(&N, private, peer)?.try_into().ok()
}

/// The public key (04 || x || y, 97 bytes) of a private scalar, or None outside 1..n-1.
pub fn public_key(private: &[u8; 48]) -> Option<Vec<u8>> {
    curve().public_key(&N, private)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ecdsa;

    fn limbs(hex: &str) -> L {
        let b: Vec<u8> = (0..96).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        w::from_be(&b).unwrap()
    }

    #[test]
    fn the_constants_are_sp_800_186s() {
        // the same hex ecdsa.rs builds its variable-time P-384 from
        assert_eq!(P, limbs("fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000ffffffff"));
        assert_eq!(N, limbs("ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973"));
        assert_eq!(B, limbs("b3312fa7e23ee7e4988e056be3f82d19181d9c6efe8141120314088f5013875ac656398d8a2ed19d2a85c8edd3ec2aef"));
        assert_eq!(GX, limbs("aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a385502f25dbf55296c3a545e3872760ab7"));
        assert_eq!(GY, limbs("3617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c00a60b1ce1d7e819d7a431d7c90ea0e5f"));
    }

    #[test]
    fn the_ladder_agrees_with_the_variable_time_code() {
        let c = curve();
        assert!(c.affine(&c.mul(&N, &c.g())).is_none(), "n G is infinity");
        let mut seed = [0x31u8; 48];
        for i in 0..6u8 {
            seed[47] = i;
            seed[0] = i.wrapping_mul(37);
            let mut other = seed;
            other[5] ^= 0x5a;
            let (a, b) = (public_key(&seed).unwrap(), public_key(&other).unwrap());
            let (ab, ba) = (shared(&seed, &b).unwrap(), shared(&other, &a).unwrap());
            assert_eq!(ab, ba);
            assert_eq!(a, ecdsa::Curve::p384().public_variable_time(&seed));
        }
    }

    #[test]
    fn keys_and_points_out_of_range_are_refused() {
        let k = [3u8; 48];
        let q = public_key(&k).unwrap();
        assert!(public_key(&[0; 48]).is_none());
        assert!(public_key(&w::to_be(&N).try_into().unwrap()).is_none());
        let mut bad = q.clone();
        bad[96] ^= 1;
        assert!(shared(&k, &bad).is_none(), "off the curve");
        assert!(shared(&k, &q[..96]).is_none(), "short");
        assert!(shared(&[0xff; 48], &q).is_none(), "scalar above n");
    }
}
