//! IEEE-754 bit manipulation helpers used by the FreeBSD `lib/msun` ports.

#[inline(always)]
pub(crate) const fn f64_words(hi: u32, lo: u32) -> f64 {
    f64::from_bits(((hi as u64) << 32) | (lo as u64))
}

#[inline(always)]
pub(crate) fn get_high(x: f64) -> i32 {
    (x.to_bits() >> 32) as i32
}

#[inline(always)]
pub(crate) fn get_low(x: f64) -> u32 {
    x.to_bits() as u32
}

#[inline(always)]
pub(crate) fn set_low(x: f64, lo: u32) -> f64 {
    let hi = x.to_bits() & 0xFFFF_FFFF_0000_0000;
    f64::from_bits(hi | (lo as u64))
}

#[inline(always)]
pub(crate) fn set_high(x: f64, hi: u32) -> f64 {
    let lo = x.to_bits() & 0x0000_0000_FFFF_FFFF;
    f64::from_bits(((hi as u64) << 32) | lo)
}

#[inline(always)]
pub(crate) fn insert_words(hi: u32, lo: u32) -> f64 {
    f64_words(hi, lo)
}

#[inline(always)]
pub(crate) fn extract_words(x: f64) -> (i32, u32) {
    let b = x.to_bits();
    ((b >> 32) as i32, b as u32)
}

#[inline(always)]
#[allow(dead_code)]
pub(crate) fn get_f32_word(x: f32) -> i32 {
    x.to_bits() as i32
}

#[inline(always)]
#[allow(dead_code)]
pub(crate) fn from_f32_word(w: u32) -> f32 {
    f32::from_bits(w)
}

/// Exact `scalbn(x, n)` (scales `x` by `2^n` via IEEE-754 exponent multiplication).
#[inline]
pub(crate) fn scalbn(mut x: f64, mut n: i32) -> f64 {
    const TWO54: f64 = f64_words(0x4350_0000, 0);
    const TWOM54: f64 = f64_words(0x3C90_0000, 0);
    const HUGE: f64 = 1.0e+300;
    const TINY: f64 = 1.0e-300;

    let mut hx = get_high(x);
    let lx = get_low(x);
    let mut k = (hx & 0x7FF0_0000) >> 20;
    if k == 0 {
        if (lx | (hx & 0x7FFF_FFFF) as u32) == 0 {
            return x;
        }
        x *= TWO54;
        hx = get_high(x);
        k = ((hx & 0x7FF0_0000) >> 20) - 54;
        if n < -50000 {
            return TINY * x;
        }
    }
    if k == 0x7FF {
        return x + x;
    }
    if n > 50000 {
        return HUGE * 1.0f64.copysign(x);
    }
    k = k.saturating_add(n);
    if k > 0x7FE {
        return HUGE * HUGE.copysign(x);
    }
    if k > 0 {
        return set_high(x, ((hx as u32) & 0x800F_FFFF) | ((k as u32) << 20));
    }
    if k <= -54 {
        return TINY * TINY.copysign(x);
    }
    k += 54;
    x = set_high(x, ((hx as u32) & 0x800F_FFFF) | ((k as u32) << 20));
    let _ = &mut n;
    x * TWOM54
}

/// Exact round-to-nearest-even integer as `f64` (SunPro `rnint`).
#[inline]
pub(crate) fn rnint(x: f64) -> f64 {
    const TWO52: f64 = f64_words(0x4330_0000, 0);
    let ax = x.abs();
    if ax >= TWO52 || ax == 0.0 || x.is_nan() || x.is_infinite() {
        return x;
    }
    if x > 0.0 { (ax + TWO52) - TWO52 } else { -((ax + TWO52) - TWO52) }
}

/// Exact `floor(x)` using IEEE-754 bit operations (0 ULP vs musl).
#[inline]
pub fn floor(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() || x == 0.0 {
        return x;
    }
    let t = trunc(x);
    if t > x { t - 1.0 } else { t }
}

#[inline]
pub fn ceil(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() || x == 0.0 {
        return x;
    }
    let t = trunc(x);
    if t < x { t + 1.0 } else { t }
}

#[inline]
pub fn trunc(x: f64) -> f64 {
    let bits = x.to_bits();
    let exp = ((bits >> 52) & 0x7FF) as i32 - 1023;
    if exp < 0 {
        return f64::from_bits(bits & (1u64 << 63));
    }
    if exp >= 52 {
        return x;
    }
    let mask = (1u64 << (52 - exp)) - 1;
    f64::from_bits(bits & !mask)
}

/// From FreeBSD `lib/msun/src/s_round.c`: halves go away from zero.
#[inline]
pub fn round(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() {
        return x + x;
    }
    // Never `floor(x + 0.5)`: the sum is rounded itself (0.49999999999999994 would become 1, and odd numbers above 2^52 the next).
    let a = x.abs();
    let mut t = floor(a);
    if t - a <= -0.5 {
        t += 1.0;
    }
    t.copysign(x)
}

#[inline]
pub fn rint(x: f64) -> f64 {
    if x.is_nan() || x.is_infinite() || x == 0.0 {
        return x;
    }
    let y = rnint(x);
    if y == 0.0 { f64::from_bits(x.to_bits() & (1u64 << 63)) } else { y }
}
