//! Hyperbolic, hypot, cbrt, fmod carried over from FreeBSD `lib/msun/src`; `cosh` and `tanh` below 2 and 1 are our own steps in
//! two words (`expm1_dd`), nearer to the true value than the file's:
//! - `sinh`: `e_sinh.c` (Sun Microsystems, 1993)
//! - `cosh`: `e_cosh.c` (Sun Microsystems, 1993)
//! - `tanh`: `s_tanh.c` (Sun Microsystems, 1993)
//! - `acosh`, `asinh`, `atanh`: `e_acosh.c`, `s_asinh.c`, `e_atanh.c` (Sun Microsystems, 1993)
//! - `hypot`: `e_hypot.c` (Sun Microsystems, 1993)
//! - `cbrt`: `s_cbrt.c` (Sun Microsystems, 1993; optimized by Bruce D. Evans)
//! - `fmod`: `e_fmod.c` (Sun Microsystems, 1993)
//! - `ldexp_exp`: `k_exp.c` (David Schultz, 2011, BSD-2-Clause)

use crate::bits::{extract_words, f64_words, get_high, get_low, insert_words, set_high};
use crate::explog::{exp, expm1, expm1_dd, log, log1p};
use crate::hw::sqrt;

/// `__frexp_exp(x, &expt)` from FreeBSD `lib/msun/src/k_exp.c`.
#[inline]
fn frexp_exp(x: f64) -> (f64, i32) {
    const K: i32 = 1799;
    const KLN2: f64 = 1246.971_777_827_341_6;

    let mut exp_x = exp(x - KLN2);
    let hx = get_high(exp_x) as u32;
    let expt = ((hx >> 20) as i32) - (0x3FF + 1023) + K;
    exp_x = set_high(exp_x, (hx & 0x000F_FFFF) | ((0x3FF + 1023) << 20));
    (exp_x, expt)
}

/// `__ldexp_exp(x, expt)` from FreeBSD `lib/msun/src/k_exp.c`.
#[inline]
pub(crate) fn ldexp_exp(x: f64, expt: i32) -> f64 {
    let (exp_x, ex_expt) = frexp_exp(x);
    let scale = insert_words(((0x3FF + expt + ex_expt) as u32) << 20, 0);
    exp_x * scale
}

/// Returns `sinh(x)`. Carried over from FreeBSD `lib/msun/src/e_sinh.c`.
pub fn sinh(x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const SHUGE: f64 = 1.0e307;

    let jx = get_high(x);
    let ix = jx & 0x7FFF_FFFF;

    if ix >= 0x7FF0_0000 {
        return x + x;
    }

    let h = if jx < 0 { -0.5 } else { 0.5 };
    if ix < 0x4036_0000 {
        if ix < 0x3E30_0000 && SHUGE + x > ONE {
            return x;
        }
        let t = expm1(x.abs());
        if ix < 0x3FF0_0000 {
            return h * (2.0 * t - t * t / (t + ONE));
        }
        return h * (t + t / (t + ONE));
    }
    if ix < 0x4086_2E42 {
        return h * exp(x.abs());
    }
    if ix <= 0x4086_33CE {
        return h * 2.0 * ldexp_exp(x.abs(), -1);
    }
    x * SHUGE
}

/// Returns `cosh(x)`. Carried over from FreeBSD `lib/msun/src/e_cosh.c`.
pub fn cosh(x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const TWO: f64 = 2.0;
    const HALF: f64 = 0.5;
    const HUGE: f64 = 1.0e300;

    let ix = get_high(x) & 0x7FFF_FFFF;
    if ix >= 0x7FF0_0000 {
        return x * x;
    }
    if ix < 0x4000_0000 {
        let (th, tl) = expm1_dd(x.abs());
        if ix < 0x3C80_0000 {
            return ONE + th;
        }
        // Double-double 1 + t^2 / (2 * (1 + t)) keeps cosh within 1 ULP of exact & musl.
        let wh = ONE + th;
        let v = wh - ONE;
        let wl = ((ONE - (wh - v)) + (th - v)) + tl;
        const SPLIT: f64 = 134_217_729.0; // 2^27 + 1
        let p = th * SPLIT;
        let ha = (th - p) + p;
        let la = th - ha;
        let t2h = th * th;
        let t2l = (((ha * ha - t2h) + TWO * ha * la) + la * la) + TWO * th * tl;
        let dh = wh + wh;
        let dl = wl + wl;
        let q = t2h / dh;
        let pq = q * SPLIT;
        let qha = (q - pq) + pq;
        let qla = q - qha;
        let pd = dh * SPLIT;
        let dha = (dh - pd) + pd;
        let dla = dh - dha;
        let qdh = q * dh;
        let qdl = ((qha * dha - qdh) + qha * dla + qla * dha) + qla * dla;
        let rem = (t2h - qdh) + (t2l - qdl - q * dl);
        return ONE + (q + rem / dh);
    }
    if ix < 0x4036_0000 {
        let t = exp(x.abs());
        return HALF * t + HALF / t;
    }
    if ix < 0x4086_2E42 {
        return HALF * exp(x.abs());
    }
    if ix <= 0x4086_33CE {
        return ldexp_exp(x.abs(), -1);
    }
    HUGE * HUGE
}

/// Returns `tanh(x)`. Carried over from FreeBSD `lib/msun/src/s_tanh.c`.
pub fn tanh(x: f64) -> f64 {
    const TINY: f64 = 1.0e-300;
    const ONE: f64 = 1.0;
    const TWO: f64 = 2.0;
    const HUGE: f64 = 1.0e300;

    let jx = get_high(x);
    let ix = jx & 0x7FFF_FFFF;

    if ix >= 0x7FF0_0000 {
        return if jx >= 0 { ONE / x + ONE } else { ONE / x - ONE };
    }

    let z = if ix < 0x4036_0000 {
        if ix < 0x3E30_0000 && HUGE + x > ONE {
            return x;
        }
        if ix >= 0x3FF0_0000 {
            let t = expm1(TWO * x.abs());
            ONE - TWO / (t + TWO)
        } else {
            // Double-double `expm1(-2|x|)` and division keep `tanh` within 1 ULP
            // of exact IEEE-754 rounding and musl on `[2^-28, 1)`.
            let (th, tl) = expm1_dd(-TWO * x.abs());
            let (nh, nl) = (-th, -tl);
            let dh = TWO + th;
            let v = dh - TWO;
            let dl = ((TWO - (dh - v)) + (th - v)) + tl;
            let q = nh / dh;
            const SPLIT: f64 = 134_217_729.0; // 2^27 + 1
            let p1 = q * SPLIT;
            let ha = (q - p1) + p1;
            let la = q - ha;
            let p2 = dh * SPLIT;
            let hb = (dh - p2) + p2;
            let lb = dh - hb;
            let qh = q * dh;
            let ql = ((ha * hb - qh) + ha * lb + la * hb) + la * lb;
            let rem = (nh - qh) + (nl - ql - q * dl);
            q + rem / dh
        }
    } else {
        ONE - TINY
    };
    if jx >= 0 { z } else { -z }
}

/// Returns `hypot(x, y)`. Carried over from FreeBSD `lib/msun/src/e_hypot.c`.
pub fn hypot(x: f64, y: f64) -> f64 {
    let mut ha = get_high(x) & 0x7FFF_FFFF;
    let mut hb = get_high(y) & 0x7FFF_FFFF;
    let (mut a, mut b) = if hb > ha {
        core::mem::swap(&mut ha, &mut hb);
        (y, x)
    } else {
        (x, y)
    };
    a = a.abs();
    b = b.abs();
    if (ha - hb) > 0x03C0_0000 {
        return a + b;
    }
    let mut k = 0i32;
    if ha > 0x5F30_0000 {
        if ha >= 0x7FF0_0000 {
            let mut w = (x + 0.0).abs() - (y + 0.0).abs();
            let low_a = get_low(a);
            if (((ha & 0x000F_FFFF) as u32) | low_a) == 0 {
                w = a;
            }
            let low_b = get_low(b);
            if (((hb ^ 0x7FF0_0000) as u32) | low_b) == 0 {
                w = b;
            }
            return w;
        }
        ha -= 0x2580_0000;
        hb -= 0x2580_0000;
        k += 600;
        a = set_high(a, ha as u32);
        b = set_high(b, hb as u32);
    }
    if hb < 0x20B0_0000 {
        if hb <= 0x000F_FFFF {
            let low = get_low(b);
            if ((hb as u32) | low) == 0 {
                return a;
            }
            let t1 = set_high(0.0, 0x7FD0_0000);
            b *= t1;
            a *= t1;
            k -= 1022;
        } else {
            ha += 0x2580_0000;
            hb += 0x2580_0000;
            k -= 600;
            a = set_high(a, ha as u32);
            b = set_high(b, hb as u32);
        }
    }
    let w = a - b;
    let res = if w > b {
        let t1 = set_high(0.0, ha as u32);
        let t2 = a - t1;
        sqrt(t1 * t1 - (b * (-b) - t2 * (a + t1)))
    } else {
        a += a;
        let y1 = set_high(0.0, hb as u32);
        let y2 = b - y1;
        let t1 = set_high(0.0, (ha + 0x0010_0000) as u32);
        let t2 = a - t1;
        sqrt(t1 * y1 - (w * (-w) - (t1 * y2 + t2 * b)))
    };
    if k != 0 {
        let t1 = set_high(0.0, ((1023 + k) as u32) << 20);
        t1 * res
    } else {
        res
    }
}

/// Returns `cbrt(x)`. Carried over from FreeBSD `lib/msun/src/s_cbrt.c`.
pub fn cbrt(x: f64) -> f64 {
    const B1: u32 = 715_094_163;
    const B2: u32 = 696_219_795;
    const P0: f64 = f64_words(0x3FFE_03E6, 0x0F61_E692);
    const P1: f64 = f64_words(0xBFFE_28E0, 0x92F0_2420);
    const P2: f64 = f64_words(0x3FF9_F160, 0x4A49_D6C2);
    const P3: f64 = f64_words(0xBFE8_44CB, 0xBEE7_51D9);
    const P4: f64 = f64_words(0x3FC2_B000, 0xD4E4_EDD7);

    let (mut hx, low) = extract_words(x);
    let sign = (hx as u32) & 0x8000_0000;
    hx ^= sign as i32;
    if hx >= 0x7FF0_0000 {
        return x + x;
    }

    let mut t = if hx < 0x0010_0000 {
        if ((hx as u32) | low) == 0 {
            return x;
        }
        let scale = set_high(0.0, 0x4350_0000); // 2^54
        let scaled = scale * x;
        let high = get_high(scaled) as u32;
        insert_words(sign | ((high & 0x7FFF_FFFF) / 3 + B2), 0)
    } else {
        insert_words(sign | ((hx as u32) / 3 + B1), 0)
    };

    let mut r = (t * t) * (t / x);
    t = t * ((P0 + r * (P1 + r * P2)) + ((r * r) * r) * (P3 + r * P4));

    let bits = (t.to_bits().wrapping_add(0x8000_0000)) & 0xFFFF_FFFF_C000_0000;
    t = f64::from_bits(bits);

    let s = t * t;
    r = x / s;
    let w = t + t;
    r = (r - t) / (w + r);
    t + t * r
}

#[inline]
fn subnormal_ilogb(mut hx: i32, mut lx: u32) -> i32 {
    if hx == 0 {
        let mut i = -1043i32;
        while lx > 0 {
            if (lx & 0x8000_0000) != 0 {
                break;
            }
            lx <<= 1;
            i -= 1;
        }
        i
    } else {
        let mut i = -1022i32;
        hx <<= 11;
        while hx > 0 {
            hx <<= 1;
            i -= 1;
        }
        i
    }
}

/// Returns `fmod(x, y)`. Carried over from FreeBSD `lib/msun/src/e_fmod.c`.
pub fn fmod(x: f64, y: f64) -> f64 {
    const ONE: f64 = 1.0;
    const ZERO: [f64; 2] = [0.0, -0.0];

    let (mut hx, mut lx) = extract_words(x);
    let (mut hy, mut ly) = extract_words(y);
    let sx = (hx as u32) & 0x8000_0000;
    hx ^= sx as i32;
    hy &= 0x7FFF_FFFF;

    if ((hy as u32) | ly) == 0
        || hx >= 0x7FF0_0000
        || ((hy as u32) | (ly.wrapping_neg() | ly) >> 31) > 0x7FF0_0000
    {
        return (x * y) / (x * y);
    }
    if hx <= hy {
        if hx < hy || lx < ly {
            return x;
        }
        if lx == ly {
            return ZERO[(sx >> 31) as usize];
        }
    }

    let ix = if hx < 0x0010_0000 { subnormal_ilogb(hx, lx) } else { (hx >> 20) - 1023 };
    let mut iy = if hy < 0x0010_0000 { subnormal_ilogb(hy, ly) } else { (hy >> 20) - 1023 };

    if ix >= -1022 {
        hx = 0x0010_0000 | (0x000F_FFFF & hx);
    } else {
        let n = -1022 - ix;
        if n <= 31 {
            hx = (hx << n) | ((lx >> (32 - n)) as i32);
            lx <<= n;
        } else {
            hx = (lx << (n - 32)) as i32;
            lx = 0;
        }
    }
    if iy >= -1022 {
        hy = 0x0010_0000 | (0x000F_FFFF & hy);
    } else {
        let n = -1022 - iy;
        if n <= 31 {
            hy = (hy << n) | ((ly >> (32 - n)) as i32);
            ly <<= n;
        } else {
            hy = (ly << (n - 32)) as i32;
            ly = 0;
        }
    }

    let mut n = ix - iy;
    while n > 0 {
        n -= 1;
        let mut hz = hx - hy;
        let lz = lx.wrapping_sub(ly);
        if lx < ly {
            hz -= 1;
        }
        if hz < 0 {
            hx = hx + hx + ((lx >> 31) as i32);
            lx = lx.wrapping_add(lx);
        } else {
            if ((hz as u32) | lz) == 0 {
                return ZERO[(sx >> 31) as usize];
            }
            hx = hz + hz + ((lz >> 31) as i32);
            lx = lz.wrapping_add(lz);
        }
    }
    let mut hz = hx - hy;
    let lz = lx.wrapping_sub(ly);
    if lx < ly {
        hz -= 1;
    }
    if hz >= 0 {
        hx = hz;
        lx = lz;
    }

    if ((hx as u32) | lx) == 0 {
        return ZERO[(sx >> 31) as usize];
    }
    while hx < 0x0010_0000 {
        hx = hx + hx + ((lx >> 31) as i32);
        lx = lx.wrapping_add(lx);
        iy -= 1;
    }
    if iy >= -1022 {
        hx = (hx - 0x0010_0000) | ((iy + 1023) << 20);
        insert_words((hx as u32) | sx, lx)
    } else {
        let n = -1022 - iy;
        if n <= 20 {
            lx = (lx >> n) | ((hx as u32) << (32 - n));
            hx >>= n;
        } else if n <= 31 {
            lx = ((hx as u32) << (32 - n)) | (lx >> n);
            hx = sx as i32;
        } else {
            lx = (hx as u32) >> (n - 32);
            hx = sx as i32;
        }
        insert_words((hx as u32) | sx, lx) * ONE
    }
}

const LN2: f64 = 6.931_471_805_599_453e-1;
/// `e_acosh.c`.
pub fn acosh(x: f64) -> f64 {
    let hx = get_high(x);
    if hx < 0x3ff0_0000 {
        (x - x) / (x - x) // below 1
    } else if hx >= 0x7ff0_0000 {
        x + x
    } else if hx >= 0x41b0_0000 {
        log(x) + LN2 // above 2^28: log(2x)
    } else if x == 1.0 {
        0.0
    } else if hx > 0x4000_0000 {
        log(2.0 * x - 1.0 / (x + sqrt(x * x - 1.0)))
    } else {
        let t = x - 1.0;
        log1p(t + sqrt(2.0 * t + t * t))
    }
}
/// `s_asinh.c`.
pub fn asinh(x: f64) -> f64 {
    let ix = get_high(x) & 0x7fff_ffff;
    if ix >= 0x7ff0_0000 {
        return x + x;
    }
    if ix < 0x3e30_0000 {
        return x; // below 2^-28
    }
    let a = x.abs();
    let w = if ix > 0x41b0_0000 {
        log(a) + LN2
    } else if ix > 0x4000_0000 {
        log(2.0 * a + 1.0 / (sqrt(x * x + 1.0) + a))
    } else {
        let t = x * x;
        log1p(a + t / (1.0 + sqrt(1.0 + t)))
    };
    w.copysign(x)
}
/// `e_atanh.c`.
pub fn atanh(x: f64) -> f64 {
    let a = x.abs();
    if a > 1.0 || x.is_nan() {
        return (x - x) / (x - x);
    }
    if a == 1.0 {
        return x / 0.0;
    }
    if a < 3.725_290_298_461_914e-9 {
        return x; // below 2^-28
    }
    let t = if a < 0.5 {
        let t = a + a;
        0.5 * log1p(t + t * a / (1.0 - a))
    } else {
        0.5 * log1p((a + a) / (1.0 - a))
    };
    t.copysign(x)
}
pub fn acoshf(x: f32) -> f32 { acosh(x as f64) as f32 }
pub fn asinhf(x: f32) -> f32 { asinh(x as f64) as f32 }
pub fn atanhf(x: f32) -> f32 { atanh(x as f64) as f32 }
pub fn sinhf(x: f32) -> f32 { sinh(x as f64) as f32 }
pub fn coshf(x: f32) -> f32 { cosh(x as f64) as f32 }
pub fn tanhf(x: f32) -> f32 { tanh(x as f64) as f32 }
pub fn hypotf(x: f32, y: f32) -> f32 { hypot(x as f64, y as f64) as f32 }
pub fn cbrtf(x: f32) -> f32 { cbrt(x as f64) as f32 }
pub fn fmodf(x: f32, y: f32) -> f32 { fmod(x as f64, y as f64) as f32 }
