//! `phai-libm`: `no_std` IEEE-754 math library (ISO C17 Annex F), carried over
//! from FreeBSD `lib/msun/src` (see `NOTICE`), for phai-libr (docs/libc-plan.md, step ม6).
//!
//! Exports all 29 double-precision (`f64`) and 29 single-precision (`f32`) functions:
//! `sin cos tan asin acos atan atan2 sinh cosh tanh exp exp2 expm1 log log2 log10 log1p`
//! `pow fmod hypot cbrt floor ceil trunc round rint sqrt fma` and their `*f` counterparts.
//!
//! The only `unsafe` in this crate is inline assembly for processor `sqrt` (`sqrtsd`/`sqrtss`/`fsqrt`)
//! and `fma` (`fmadd` on AArch64; software `s_fma.c` on x86-64).

//! The `f` functions are the double's answer rounded once more: nearer to the true value than one unit of an f32.
//! Rounding is to nearest always and no exception flags are raised on purpose: Rust promises neither.

#![no_std]
#![no_builtins]

mod bits;
mod exp2_tbl;
mod explog;
mod hw;
mod hyp;
mod invtrig;
#[cfg(phai_exports)]
mod names;
mod trig;

pub use bits::{ceil, floor, rint, round, trunc};
pub use explog::{
    exp, exp2, exp2f, expf, expm1, expm1f, log, log10, log10f, log1p, log1pf, log2, log2f, logf,
    pow, powf,
};
pub use hw::{fma, fmaf, sqrt, sqrtf};
pub use hyp::{acosh, acoshf, asinh, asinhf, atanh, atanhf, cbrt, cbrtf, cosh, coshf, fmod, fmodf, hypot, hypotf, sinh, sinhf, tanh, tanhf};
pub use invtrig::{acos, acosf, asin, asinf, atan, atan2, atan2f, atanf};
pub use trig::{cos, cosf, sin, sinf, tan, tanf};

pub fn floorf(x: f32) -> f32 { floor(x as f64) as f32 }
pub fn ceilf(x: f32) -> f32 { ceil(x as f64) as f32 }
pub fn truncf(x: f32) -> f32 { trunc(x as f64) as f32 }
pub fn roundf(x: f32) -> f32 { round(x as f64) as f32 }
pub fn rintf(x: f32) -> f32 { rint(x as f64) as f32 }

#[cfg(test)]
mod tests {
    use super::*;
    use core::f64::consts::{FRAC_PI_2, PI};

    #[test]
    fn c17_annex_f_special_cases() {
        assert_eq!(sin(-0.0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(cos(-0.0), 1.0);
        assert_eq!(tan(-0.0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(asin(-0.0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(atan(-0.0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(sinh(-0.0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(tanh(-0.0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(sqrt(-0.0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(cbrt(-0.0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(floor(-0.0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(ceil(-0.0).to_bits(), (-0.0f64).to_bits());
        assert_eq!(trunc(-0.0).to_bits(), (-0.0f64).to_bits());
        assert!(sin(f64::INFINITY).is_nan());
        assert!(cos(f64::NEG_INFINITY).is_nan());
        assert!(sqrt(-1.0).is_nan());
        assert_eq!(exp(f64::NEG_INFINITY), 0.0);
        assert_eq!(exp(f64::INFINITY), f64::INFINITY);
        assert_eq!(expm1(f64::NEG_INFINITY), -1.0);
        assert_eq!(log(0.0), f64::NEG_INFINITY);
        assert!(log(-1.0).is_nan());
        assert_eq!(log1p(-1.0), f64::NEG_INFINITY);
        assert_eq!(atan(f64::INFINITY), FRAC_PI_2);
        assert_eq!(atan2(0.0, -0.0).to_bits(), PI.to_bits());
        assert_eq!(atan2(-0.0, -0.0).to_bits(), (-PI).to_bits());
        assert_eq!(pow(1.0, f64::NAN), 1.0);
        assert_eq!(pow(f64::NAN, 0.0), 1.0);
        assert_eq!(pow(-1.0, f64::INFINITY), 1.0);
        assert_eq!(hypot(f64::INFINITY, f64::NAN), f64::INFINITY);
        assert!(fmod(1.0, 0.0).is_nan());
        assert_eq!(fmod(1.5, f64::INFINITY), 1.5);
        assert!(fma(f64::INFINITY, 1.0, f64::NEG_INFINITY).is_nan());

        // Rounded twice, each of these is wrong (found beside musl and the processor, 2026-12-30).
        assert_eq!(round(0.49999999999999994), 0.0);
        assert_eq!(round(-0.49999999999999994).to_bits(), (-0.0f64).to_bits());
        assert_eq!(round(4503599627370497.0), 4503599627370497.0);
        assert_eq!((round(2.5), round(-2.5), rint(2.5), rint(3.5)), (3.0, -3.0, 2.0, 4.0));
        assert_eq!(pow(f64::from_bits(0x3fef_ffff_af44_5e0d), f64::from_bits(0x41e5_4357_5beb_0bb8)), f64::from_bits(0x193c_fb1f_aaa8_b0fd));
        // 1 + 2^-24 + 2^-60 is above the middle of two f32: up, where the f64 between would lose the last bit and go down.
        assert_eq!(fmaf(1.0 + f32::EPSILON, 1.0 / 16_777_216.0, 1.0), 1.0 + f32::EPSILON);
        assert_eq!(fmaf(f32::from_bits(0x2180_0000), f32::from_bits(0x3f80_0000), f32::from_bits(0x3f80_0000)), 1.0);

        let sub = f64::from_bits(1);
        assert!(sqrt(sub) > 0.0);
        assert!(log(sub).is_finite());

        // Regression checks from order-libc-2:
        // sin(1e100) must match true reduced value (not garbage).
        assert_eq!(sin(1e100).to_bits(), (-0.380_637_731_005_028_7f64).to_bits());
        assert!((sin(1.0) - 1.0f64.sin()).abs() < 1e-15);
        assert!((cos(1.0) - 1.0f64.cos()).abs() < 1e-15);
        assert!((acos(0.5) - 0.5f64.acos()).abs() < 1e-15);
        assert!((exp(1.5) - 1.5f64.exp()).abs() < 1e-15);
        assert!((log(2.5) - 2.5f64.ln()).abs() < 1e-15);
        assert!((pow(2.0, 10.0) - 1024.0).abs() < 1e-12);
        assert!((cbrt(27.0) - 3.0).abs() < 1e-15);
        assert!((hypot(3.0, 4.0) - 5.0).abs() < 1e-15);
        assert_eq!(cosh(1.90118877517448492).to_bits(), 0x400b_5f79_cffc_4c37u64, "cosh mismatch: {:016x}", cosh(1.90118877517448492).to_bits());
        assert_eq!(tanh(-0.233959227896022803).to_bits(), 0xbfcd_697e_879f_be9cu64, "tanh mismatch: {:016x}", tanh(-0.233959227896022803).to_bits());
    }
}
