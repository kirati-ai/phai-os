//! Hardware `sqrt`/`sqrtf` and `fma`/`fmaf` (with software `s_fma.c` on x86-64).
//!
//! Only these processor instructions use `unsafe` inline assembly.
//! `fma` software fallback is carried over from FreeBSD `lib/msun/src/s_fma.c`
//! (Copyright (c) 2005-2011 David Schultz, BSD-2-Clause).

#[cfg(not(target_arch = "aarch64"))]
use crate::bits::scalbn;

#[inline(always)]
pub fn sqrt(x: f64) -> f64 {
    #[cfg(target_arch = "x86_64")]
    {
        let out: f64;
        // SAFETY: `sqrtsd` is guaranteed by SSE2 on all x86-64 targets.
        unsafe {
            core::arch::asm!(
                "sqrtsd {out}, {x}",
                x = in(xmm_reg) x,
                out = out(xmm_reg) out,
                options(nomem, nostack, pure)
            );
        }
        out
    }
    #[cfg(target_arch = "aarch64")]
    {
        let out: f64;
        // SAFETY: `fsqrt` is guaranteed on all AArch64 targets with FP.
        unsafe {
            core::arch::asm!(
                "fsqrt {out:d}, {x:d}",
                x = in(vreg) x,
                out = out(vreg) out,
                options(nomem, nostack, pure)
            );
        }
        out
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        // Pure-Rust IEEE-754 restoring integer sqrt fallback for other targets.
        if x.is_nan() || x < 0.0 {
            return if x < 0.0 { f64::NAN } else { x };
        }
        if x == 0.0 || x.is_infinite() {
            return x;
        }
        let b = x.to_bits();
        let mut exp = ((b >> 52) & 0x7FF) as i32;
        let mut m: u64;
        if exp == 0 {
            let frac = b & 0x000F_FFFF_FFFF_FFFF;
            let shift = frac.leading_zeros() - 11;
            m = frac << shift;
            exp = 1 - 1023 - shift as i32;
        } else {
            m = (b & 0x000F_FFFF_FFFF_FFFF) | (1u64 << 52);
            exp -= 1023;
        }
        if (exp & 1) != 0 {
            m <<= 1;
            exp -= 1;
        }
        let n: u128 = (m as u128) << 54;
        let mut q: u128 = 0;
        let mut r: u128 = n;
        let mut bit: u128 = 1u128 << 106;
        while bit > r { bit >>= 2; }
        while bit != 0 {
            if r >= q + bit {
                r -= q + bit;
                q = (q >> 1) + bit;
            } else {
                q >>= 1;
            }
            bit >>= 2;
        }
        if (q & 1) != 0 && (r > 0 || (q & 2) != 0) {
            q += 1;
        }
        let mut sig = (q >> 1) as u64;
        let mut out_exp = exp / 2;
        if sig >= (1u64 << 53) {
            sig >>= 1;
            out_exp += 1;
        }
        f64::from_bits((((out_exp + 1023) as u64) << 52) | (sig & 0x000F_FFFF_FFFF_FFFF))
    }
}

#[inline(always)]
pub fn sqrtf(x: f32) -> f32 {
    #[cfg(target_arch = "x86_64")]
    {
        let out: f32;
        // SAFETY: `sqrtss` is guaranteed by SSE on all x86-64 targets.
        unsafe {
            core::arch::asm!(
                "sqrtss {out}, {x}",
                x = in(xmm_reg) x,
                out = out(xmm_reg) out,
                options(nomem, nostack, pure)
            );
        }
        out
    }
    #[cfg(target_arch = "aarch64")]
    {
        let out: f32;
        // SAFETY: `fsqrt` is guaranteed on all AArch64 targets with FP.
        unsafe {
            core::arch::asm!(
                "fsqrt {out:s}, {x:s}",
                x = in(vreg) x,
                out = out(vreg) out,
                options(nomem, nostack, pure)
            );
        }
        out
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        sqrt(x as f64) as f32
    }
}

/// Exact `frexp(x)` returning `(m, exp)` with `|m| in [0.5, 1.0)` and `x = m * 2^exp`.
#[cfg(not(target_arch = "aarch64"))]
#[inline]
fn frexp(x: f64) -> (f64, i32) {
    let bits = x.to_bits();
    let e = ((bits >> 52) & 0x7FF) as i32;
    if e == 0 {
        if x == 0.0 {
            return (x, 0);
        }
        let s = x * f64::from_bits(0x43F0_0000_0000_0000); // 2^64
        let (m, e2) = frexp(s);
        return (m, e2 - 64);
    }
    if e == 0x7FF {
        return (x, 0);
    }
    let m = f64::from_bits((bits & 0x800F_FFFF_FFFF_FFFF) | 0x3FE0_0000_0000_0000);
    (m, e - 0x3FE)
}

#[cfg(not(target_arch = "aarch64"))]
#[inline]
fn ilogb_nonzero(x: f64) -> i32 {
    let (_, e) = frexp(x);
    e - 1
}

#[cfg(not(target_arch = "aarch64"))]
#[inline(always)]
fn dd_add(a: f64, b: f64) -> (f64, f64) {
    let hi = a + b;
    let s = hi - a;
    let lo = (a - (hi - s)) + (b - s);
    (hi, lo)
}

#[cfg(not(target_arch = "aarch64"))]
#[inline(always)]
fn dd_mul(a: f64, b: f64) -> (f64, f64) {
    const SPLIT: f64 = 134_217_729.0; // 0x1p27 + 1.0
    let p = a * SPLIT;
    let mut ha = a - p;
    ha += p;
    let la = a - ha;

    let p = b * SPLIT;
    let mut hb = b - p;
    hb += p;
    let lb = b - hb;

    let p = ha * hb;
    let q = ha * lb + la * hb;
    let hi = p + q;
    let lo = p - hi + q + la * lb;
    (hi, lo)
}

#[cfg(not(target_arch = "aarch64"))]
#[inline(always)]
fn add_adjusted(a: f64, b: f64) -> f64 {
    let (mut hi, lo) = dd_add(a, b);
    if lo != 0.0 {
        let mut hibits = hi.to_bits();
        if (hibits & 1) == 0 {
            let lobits = lo.to_bits();
            hibits = hibits.wrapping_add(1).wrapping_sub((hibits ^ lobits) >> 62);
            hi = f64::from_bits(hibits);
        }
    }
    hi
}

#[cfg(not(target_arch = "aarch64"))]
#[inline(always)]
fn add_and_denormalize(a: f64, b: f64, scale: i32) -> f64 {
    let (mut hi, lo) = dd_add(a, b);
    if lo != 0.0 {
        let mut hibits = hi.to_bits();
        let bits_lost = -(((hibits >> 52) & 0x7FF) as i32) - scale + 1;
        if (bits_lost != 1) ^ ((hibits & 1) != 0) {
            let lobits = lo.to_bits();
            hibits = hibits.wrapping_add(1).wrapping_sub(((hibits ^ lobits) >> 62) & 2);
            hi = f64::from_bits(hibits);
        }
    }
    scalbn(hi, scale)
}

/// Returns fused multiply-add `x * y + z` with a single rounding error.
/// Uses `fmadd` on AArch64; software `s_fma.c` (David Schultz, FreeBSD) on x86-64.
pub fn fma(x: f64, y: f64, z: f64) -> f64 {
    #[cfg(target_arch = "aarch64")]
    {
        let out: f64;
        // SAFETY: `fmadd` is guaranteed on all AArch64 targets with FP.
        unsafe {
            core::arch::asm!(
                "fmadd {out:d}, {x:d}, {y:d}, {z:d}",
                x = in(vreg) x,
                y = in(vreg) y,
                z = in(vreg) z,
                out = out(vreg) out,
                options(nomem, nostack, pure)
            );
        }
        out
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        if x == 0.0 || y == 0.0 {
            return x * y + z;
        }
        if z == 0.0 {
            return x * y;
        }
        if !x.is_finite() || !y.is_finite() {
            return x * y + z;
        }
        if !z.is_finite() {
            return z;
        }

        let (xs, ex) = frexp(x);
        let (ys, ey) = frexp(y);
        let (mut zs, ez) = frexp(z);
        let spread = ex + ey - ez;

        if spread < -53 - 1 {
            return z;
        }
        if spread <= 53 * 2 {
            zs = scalbn(zs, -spread);
        } else {
            zs = f64::MIN_POSITIVE.copysign(zs);
        }

        let (xy_hi, xy_lo) = dd_mul(xs, ys);
        let (r_hi, r_lo) = dd_add(xy_hi, zs);
        let spread = ex + ey;

        if r_hi == 0.0 && xy_lo == 0.0 {
            return xy_hi + zs;
        }

        let adj = add_adjusted(r_lo, xy_lo);
        let s = r_hi + adj;
        if s != 0.0 && spread + ilogb_nonzero(s) > -1023 {
            scalbn(s, spread)
        } else {
            add_and_denormalize(r_hi, adj, spread)
        }
    }
}

pub fn fmaf(x: f32, y: f32, z: f32) -> f32 {
    #[cfg(target_arch = "aarch64")]
    {
        let out: f32;
        // SAFETY: `fmadd` is guaranteed on all AArch64 targets with FP.
        unsafe {
            core::arch::asm!(
                "fmadd {out:s}, {x:s}, {y:s}, {z:s}",
                x = in(vreg) x,
                y = in(vreg) y,
                z = in(vreg) z,
                out = out(vreg) out,
                options(nomem, nostack, pure)
            );
        }
        out
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        // The product is exact in an f64. The sum is rounded to odd there, so that the step down to f32 is the only rounding.
        let (p, z) = (x as f64 * y as f64, z as f64);
        let (hi, lo) = dd_add(p, z);
        if !hi.is_finite() || lo == 0.0 || hi.to_bits() & 1 == 1 {
            return hi as f32;
        }
        let b = hi.to_bits();
        f64::from_bits(if (hi < 0.0) == (lo < 0.0) { b + 1 } else { b - 1 }) as f32
    }
}
