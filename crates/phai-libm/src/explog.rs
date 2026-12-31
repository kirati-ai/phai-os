//! Exponential, logarithm, and power functions carried over verbatim from
//! FreeBSD `lib/msun/src`:
//! - `exp`: `e_exp.c` (Sun Microsystems, 2004)
//! - `exp2`: `s_exp2.c` (David Schultz, 2005, BSD-2-Clause)
//! - `expm1`: `s_expm1.c` (Sun Microsystems, 1993)
//! - `log`: `e_log.c` (Sun Microsystems, 1993)
//! - `log2`: `e_log2.c` (Sun Microsystems, 1993)
//! - `log10`: `e_log10.c` (Sun Microsystems, 1993)
//! - `k_log1p`: `k_log.h` (Sun Microsystems, 1993)
//! - `log1p`: `s_log1p.c` (Sun Microsystems, 1993)
//! - `pow`: `e_pow.c` (Sun Microsystems, 2004)

use crate::bits::{extract_words, f64_words, get_high, get_low, insert_words, scalbn, set_high, set_low};
use crate::exp2_tbl::EXP2_TBL;
use crate::hw::sqrt;

/// Kernel `k_log1p(f) = log(1+f) - f` for `1+f` in `~[sqrt(2)/2, sqrt(2)]`.
/// Carried over from FreeBSD `lib/msun/src/k_log.h`.
#[inline(always)]
fn k_log1p(f: f64) -> f64 {
    const LG1: f64 = f64_words(0x3FE5_5555, 0x5555_5593);
    const LG2: f64 = f64_words(0x3FD9_9999, 0x9997_FA04);
    const LG3: f64 = f64_words(0x3FD2_4924, 0x9422_9359);
    const LG4: f64 = f64_words(0x3FCC_71C5, 0x1D8E_78AF);
    const LG5: f64 = f64_words(0x3FC7_4664, 0x96CB_03DE);
    const LG6: f64 = f64_words(0x3FC3_9A09, 0xD078_C69F);
    const LG7: f64 = f64_words(0x3FC2_F112, 0xDF3E_5244);

    let s = f / (2.0 + f);
    let z = s * s;
    let w = z * z;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    let r = t2 + t1;
    let hfsq = 0.5 * f * f;
    s * (hfsq + r)
}

/// Returns `exp(x)`. Carried over from FreeBSD `lib/msun/src/e_exp.c`.
pub fn exp(mut x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const HALF: [f64; 2] = [0.5, -0.5];
    const O_THRESHOLD: f64 = f64_words(0x4086_2E42, 0xFEFA_39EF);
    const U_THRESHOLD: f64 = f64_words(0xC087_4910, 0xD52D_3051);
    const LN2_HI: [f64; 2] = [
        f64_words(0x3FE6_2E42, 0xFEE0_0000),
        f64_words(0xBFE6_2E42, 0xFEE0_0000),
    ];
    const LN2_LO: [f64; 2] = [
        f64_words(0x3DEA_39EF, 0x3579_3C76),
        f64_words(0xBDEA_39EF, 0x3579_3C76),
    ];
    const INVLN2: f64 = f64_words(0x3FF7_1547, 0x652B_82FE);
    const P1: f64 = f64_words(0x3FC5_5555, 0x5555_553E);
    const P2: f64 = f64_words(0xBF66_C16C, 0x16BE_BD93);
    const P3: f64 = f64_words(0x3F11_566A, 0xAF25_DE2C);
    const P4: f64 = f64_words(0xBEBB_BD41, 0xC5D2_6BF1);
    const P5: f64 = f64_words(0x3E66_3769, 0x72BE_A4D0);
    const HUGE: f64 = 1.0e+300;
    const TWOM1000: f64 = f64_words(0x0170_0000, 0);

    let mut hi = 0.0;
    let mut lo = 0.0;
    let k: i32;
    let mut hx = get_high(x) as u32;
    let xsb = (hx >> 31) & 1;
    hx &= 0x7FFF_FFFF;

    if hx >= 0x4086_2E42 {
        if hx >= 0x7FF0_0000 {
            let lx = get_low(x);
            if ((hx & 0x000F_FFFF) | lx) != 0 {
                return x + x;
            }
            return if xsb == 0 { x } else { 0.0 };
        }
        if x > O_THRESHOLD {
            return HUGE * HUGE;
        }
        if x < U_THRESHOLD {
            return TWOM1000 * TWOM1000;
        }
    }

    if hx > 0x3FD6_2E42 {
        if hx < 0x3FF0_A2B2 {
            hi = x - LN2_HI[xsb as usize];
            lo = LN2_LO[xsb as usize];
            k = 1 - xsb as i32 - xsb as i32;
        } else {
            k = (INVLN2 * x + HALF[xsb as usize]) as i32;
            let t = k as f64;
            hi = x - t * LN2_HI[0];
            lo = t * LN2_LO[0];
        }
        x = hi - lo;
    } else if hx < 0x3E30_0000 {
        if HUGE + x > ONE {
            return ONE + x;
        }
        k = 0;
    } else {
        k = 0;
    }

    let t = x * x;
    let twopk = if k >= -1021 {
        insert_words(((0x3FF + k) as u32) << 20, 0)
    } else {
        insert_words(((0x3FF + (k + 1000)) as u32) << 20, 0)
    };
    let c = x - t * (P1 + t * (P2 + t * (P3 + t * (P4 + t * P5))));
    if k == 0 {
        return ONE - ((x * c) / (c - 2.0) - x);
    }
    let y = ONE - ((lo - (x * c) / (2.0 - c)) - hi);
    if k >= -1021 {
        if k == 1024 {
            return y * 2.0 * f64_words(0x7FE0_0000, 0);
        }
        y * twopk
    } else {
        y * twopk * TWOM1000
    }
}

/// Returns `2^x`. Carried over from FreeBSD `lib/msun/src/s_exp2.c`.
pub fn exp2(x: f64) -> f64 {
    const TBLBITS: u32 = 8;
    const TBLSIZE: u32 = 1 << TBLBITS;
    const REDUX: f64 = f64_words(0x42B8_0000, 0); // 0x1.8p52 / 256 = 0x1.8p44
    const P1: f64 = f64_words(0x3FE6_2E42, 0xFEFA_39EF);
    const P2: f64 = f64_words(0x3FCE_BFBD, 0xFF82_C575);
    const P3: f64 = f64_words(0x3FAC_6B08, 0xD704_A0A6);
    const P4: f64 = f64_words(0x3F83_B2AB, 0x88F7_0400);
    const P5: f64 = f64_words(0x3F55_D880, 0x0387_5C74);
    const HUGE: f64 = f64_words(0x7E70_0000, 0);     // 0x1p1000
    const TWOM1000: f64 = f64_words(0x0170_0000, 0); // 0x1p-1000

    let hx = get_high(x) as u32;
    let ix = hx & 0x7FFF_FFFF;
    if ix >= 0x4090_0000 {
        if ix >= 0x7FF0_0000 {
            let lx = get_low(x);
            if ((ix & 0x000F_FFFF) | lx) != 0 || (hx & 0x8000_0000) == 0 {
                return x + x;
            }
            return 0.0;
        }
        if x >= 1024.0 {
            return HUGE * HUGE;
        }
        if x <= -1075.0 {
            return TWOM1000 * TWOM1000;
        }
    } else if ix < 0x3C90_0000 {
        return 1.0 + x;
    }

    let mut t = x + REDUX;
    let mut i0 = get_low(t);
    i0 = i0.wrapping_add(TBLSIZE / 2);
    let k = ((i0 as i32) >> TBLBITS) << 20;
    i0 = (i0 & (TBLSIZE - 1)) << 1;
    t -= REDUX;
    let mut z = x - t;

    t = EXP2_TBL[i0 as usize];
    z -= EXP2_TBL[(i0 + 1) as usize];
    let r = t + t * z * (P1 + z * (P2 + z * (P3 + z * (P4 + z * P5))));

    if k >= -(1021 << 20) {
        if k == 1024 << 20 {
            return r * 2.0 * f64_words(0x7FE0_0000, 0);
        }
        let twopk = insert_words((0x3FF0_0000i32 + k) as u32, 0);
        r * twopk
    } else {
        let twopkp1000 = insert_words((0x3FF0_0000i32 + k + (1000 << 20)) as u32, 0);
        r * twopkp1000 * TWOM1000
    }
}

/// Returns `exp(x) - 1`. Carried over from FreeBSD `lib/msun/src/s_expm1.c`.
pub fn expm1(mut x: f64) -> f64 {
    const ONE: f64 = 1.0;
    const TINY: f64 = 1.0e-300;
    const HUGE: f64 = 1.0e+300;
    const O_THRESHOLD: f64 = f64_words(0x4086_2E42, 0xFEFA_39EF);
    const LN2_HI: f64 = f64_words(0x3FE6_2E42, 0xFEE0_0000);
    const LN2_LO: f64 = f64_words(0x3DEA_39EF, 0x3579_3C76);
    const INVLN2: f64 = f64_words(0x3FF7_1547, 0x652B_82FE);
    const Q1: f64 = f64_words(0xBFA1_1111, 0x1111_10F4);
    const Q2: f64 = f64_words(0x3F5A_01A0, 0x19FE_5585);
    const Q3: f64 = f64_words(0xBF14_CE19, 0x9EAA_DBB7);
    const Q4: f64 = f64_words(0x3ED0_CFCA, 0x86E6_5239);
    const Q5: f64 = f64_words(0xBE8A_FDB7, 0x6E09_C32D);

    let mut hx = get_high(x) as u32;
    let xsb = hx & 0x8000_0000;
    hx &= 0x7FFF_FFFF;

    if hx >= 0x4043_687A {
        if hx >= 0x4086_2E42 {
            if hx >= 0x7FF0_0000 {
                let low = get_low(x);
                if ((hx & 0x000F_FFFF) | low) != 0 {
                    return x + x;
                }
                return if xsb == 0 { x } else { -1.0 };
            }
            if x > O_THRESHOLD {
                return HUGE * HUGE;
            }
        }
        if xsb != 0 {
            if x + TINY < 0.0 {
                return TINY - ONE;
            }
        }
    }

    let k: i32;
    let c: f64;
    if hx > 0x3FD6_2E42 {
        let (hi, lo) = if hx < 0x3FF0_A2B2 {
            if xsb == 0 {
                k = 1;
                (x - LN2_HI, LN2_LO)
            } else {
                k = -1;
                (x + LN2_HI, -LN2_LO)
            }
        } else {
            k = (INVLN2 * x + if xsb == 0 { 0.5 } else { -0.5 }) as i32;
            let t = k as f64;
            (x - t * LN2_HI, t * LN2_LO)
        };
        x = hi - lo;
        c = (hi - x) - lo;
    } else if hx < 0x3C90_0000 {
        let t = HUGE + x;
        return x - (t - (HUGE + x));
    } else {
        k = 0;
        c = 0.0;
    }

    let hfx = 0.5 * x;
    let hxs = x * hfx;
    let r1 = ONE + hxs * (Q1 + hxs * (Q2 + hxs * (Q3 + hxs * (Q4 + hxs * Q5))));
    let mut t = 3.0 - r1 * hfx;
    let mut e = hxs * ((r1 - t) / (6.0 - x * t));
    if k == 0 {
        return x - (x * e - hxs);
    }
    let twopk = insert_words(((0x3FF + k) as u32) << 20, 0);
    e = x * (e - c) - c;
    e -= hxs;
    if k == -1 {
        return 0.5 * (x - e) - 0.5;
    }
    if k == 1 {
        return if x < -0.25 { -2.0 * (e - (x + 0.5)) } else { ONE + 2.0 * (x - e) };
    }
    if k <= -2 || k > 56 {
        let mut y = ONE - (e - x);
        if k == 1024 {
            y = y * 2.0 * f64_words(0x7FE0_0000, 0);
        } else {
            y *= twopk;
        }
        return y - ONE;
    }
    t = ONE;
    if k < 20 {
        t = set_high(t, 0x3FF0_0000 - (0x20_0000 >> k));
        let y = t - (e - x);
        y * twopk
    } else {
        t = set_high(t, ((0x3FF - k) as u32) << 20);
        let mut y = x - (e + t);
        y += ONE;
        y * twopk
    }
}

/// High/low pair `(hi, lo)` approximating `expm1(x)` for `|x| <= 2.0`.
/// Reuses the exact `s_expm1.c` argument reduction and polynomial.
#[inline]
pub(crate) fn expm1_dd(mut x: f64) -> (f64, f64) {
    const ONE: f64 = 1.0;
    const LN2_HI: f64 = f64_words(0x3FE6_2E42, 0xFEE0_0000);
    const LN2_LO: f64 = f64_words(0x3DEA_39EF, 0x3579_3C76);
    const INVLN2: f64 = f64_words(0x3FF7_1547, 0x652B_82FE);
    const Q1: f64 = f64_words(0xBFA1_1111, 0x1111_10F4);
    const Q2: f64 = f64_words(0x3F5A_01A0, 0x19FE_5585);
    const Q3: f64 = f64_words(0xBF14_CE19, 0x9EAA_DBB7);
    const Q4: f64 = f64_words(0x3ED0_CFCA, 0x86E6_5239);
    const Q5: f64 = f64_words(0xBE8A_FDB7, 0x6E09_C32D);

    let mut hx = get_high(x) as u32;
    let xsb = hx & 0x8000_0000;
    hx &= 0x7FFF_FFFF;

    let (k, c) = if hx > 0x3FD6_2E42 {
        let (k, hi, lo) = if hx < 0x3FF0_A2B2 {
            if xsb == 0 {
                (1, x - LN2_HI, LN2_LO)
            } else {
                (-1, x + LN2_HI, -LN2_LO)
            }
        } else {
            let k = (INVLN2 * x + if xsb == 0 { 0.5 } else { -0.5 }) as i32;
            let t = k as f64;
            (k, x - t * LN2_HI, t * LN2_LO)
        };
        x = hi - lo;
        (k, (hi - x) - lo)
    } else {
        (0, 0.0)
    };

    let hfx = 0.5 * x;
    let hxs = x * hfx;
    let r1 = ONE + hxs * (Q1 + hxs * (Q2 + hxs * (Q3 + hxs * (Q4 + hxs * Q5))));
    let t = 3.0 - r1 * hfx;
    let mut e = hxs * ((r1 - t) / (6.0 - x * t));

    if k == 0 {
        let corr = hxs - x * e;
        let hi = x + corr;
        let s = hi - x;
        let lo = (x - (hi - s)) + (corr - s);
        return (hi, lo);
    }

    e = (x * (e - c) - c) - hxs;
    // Compute 2^k * (1 + (x - e)) - 1 as an exact (hi, lo) pair.
    let twopk = insert_words(((0x3FF + k) as u32) << 20, 0);
    let base = twopk - ONE;
    let a = twopk * x;
    let b = -twopk * e;
    let s1 = base + a;
    let v1 = s1 - base;
    let e1 = (base - (s1 - v1)) + (a - v1);
    let hi = s1 + (e1 + b);
    let lo = (s1 - hi) + (e1 + b);
    (hi, lo)
}

/// Returns `ln(x)`. Carried over from FreeBSD `lib/msun/src/e_log.c`.
pub fn log(mut x: f64) -> f64 {
    const LN2_HI: f64 = f64_words(0x3FE6_2E42, 0xFEE0_0000);
    const LN2_LO: f64 = f64_words(0x3DEA_39EF, 0x3579_3C76);
    const TWO54: f64 = f64_words(0x4350_0000, 0);
    const LG1: f64 = f64_words(0x3FE5_5555, 0x5555_5593);
    const LG2: f64 = f64_words(0x3FD9_9999, 0x9997_FA04);
    const LG3: f64 = f64_words(0x3FD2_4924, 0x9422_9359);
    const LG4: f64 = f64_words(0x3FCC_71C5, 0x1D8E_78AF);
    const LG5: f64 = f64_words(0x3FC7_4664, 0x96CB_03DE);
    const LG6: f64 = f64_words(0x3FC3_9A09, 0xD078_C69F);
    const LG7: f64 = f64_words(0x3FC2_F112, 0xDF3E_5244);

    let (mut hx, lx) = extract_words(x);
    let mut k = 0i32;
    if hx < 0x0010_0000 {
        if (((hx & 0x7FFF_FFFF) as u32) | lx) == 0 {
            return -TWO54 / 0.0;
        }
        if hx < 0 {
            return (x - x) / 0.0;
        }
        k -= 54;
        x *= TWO54;
        hx = get_high(x);
    }
    if hx >= 0x7FF0_0000 {
        return x + x;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000F_FFFF;
    let mut i = (hx + 0x95F64) & 0x10_0000;
    x = set_high(x, (hx | (i ^ 0x3FF0_0000)) as u32);
    k += i >> 20;
    let f = x - 1.0;
    if (0x000F_FFFF & (2 + hx)) < 3 {
        if f == 0.0 {
            return if k == 0 {
                0.0
            } else {
                let dk = k as f64;
                dk * LN2_HI + dk * LN2_LO
            };
        }
        let r = f * f * (0.5 - 0.333_333_333_333_333_3 * f);
        return if k == 0 {
            f - r
        } else {
            let dk = k as f64;
            dk * LN2_HI - ((r - dk * LN2_LO) - f)
        };
    }
    let s = f / (2.0 + f);
    let dk = k as f64;
    let z = s * s;
    i = hx - 0x6147A;
    let w = z * z;
    let j = 0x6B851 - hx;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    i |= j;
    let r = t2 + t1;
    if i > 0 {
        let hfsq = 0.5 * f * f;
        if k == 0 { f - (hfsq - s * (hfsq + r)) } else { dk * LN2_HI - ((hfsq - (s * (hfsq + r) + dk * LN2_LO)) - f) }
    } else if k == 0 {
        f - s * (f - r)
    } else {
        dk * LN2_HI - ((s * (f - r) - dk * LN2_LO) - f)
    }
}

/// Returns `log2(x)`. Carried over from FreeBSD `lib/msun/src/e_log2.c`.
pub fn log2(mut x: f64) -> f64 {
    const TWO54: f64 = f64_words(0x4350_0000, 0);
    const IVLN2HI: f64 = f64_words(0x3FF7_1547, 0x6520_0000);
    const IVLN2LO: f64 = f64_words(0x3DE7_05FC, 0x2EEF_A200);

    let (mut hx, lx) = extract_words(x);
    let mut k = 0i32;
    if hx < 0x0010_0000 {
        if (((hx & 0x7FFF_FFFF) as u32) | lx) == 0 {
            return -TWO54 / 0.0;
        }
        if hx < 0 {
            return (x - x) / 0.0;
        }
        k -= 54;
        x *= TWO54;
        hx = get_high(x);
    }
    if hx >= 0x7FF0_0000 {
        return x + x;
    }
    if hx == 0x3FF0_0000 && lx == 0 {
        return 0.0;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000F_FFFF;
    let i = (hx + 0x95F64) & 0x10_0000;
    x = set_high(x, (hx | (i ^ 0x3FF0_0000)) as u32);
    k += i >> 20;
    let y = k as f64;
    let f = x - 1.0;
    let hfsq = 0.5 * f * f;
    let r = k_log1p(f);

    let hi = set_low(f - hfsq, 0);
    let lo = (f - hi) - hfsq + r;
    let mut val_hi = hi * IVLN2HI;
    let mut val_lo = (lo + hi) * IVLN2LO + lo * IVLN2HI;
    let w = y + val_hi;
    val_lo += (y - w) + val_hi;
    val_hi = w;
    val_lo + val_hi
}

/// Returns `log10(x)`. Carried over from FreeBSD `lib/msun/src/e_log10.c`.
pub fn log10(mut x: f64) -> f64 {
    const TWO54: f64 = f64_words(0x4350_0000, 0);
    const IVLN10HI: f64 = f64_words(0x3FDB_CB7B, 0x1520_0000);
    const IVLN10LO: f64 = f64_words(0x3DBB_9438, 0xCA9A_ADD5);
    const LOG10_2HI: f64 = f64_words(0x3FD3_4413, 0x509F_6000);
    const LOG10_2LO: f64 = f64_words(0x3D59_FEF3, 0x11F1_2B36);

    let (mut hx, lx) = extract_words(x);
    let mut k = 0i32;
    if hx < 0x0010_0000 {
        if (((hx & 0x7FFF_FFFF) as u32) | lx) == 0 {
            return -TWO54 / 0.0;
        }
        if hx < 0 {
            return (x - x) / 0.0;
        }
        k -= 54;
        x *= TWO54;
        hx = get_high(x);
    }
    if hx >= 0x7FF0_0000 {
        return x + x;
    }
    if hx == 0x3FF0_0000 && lx == 0 {
        return 0.0;
    }
    k += (hx >> 20) - 1023;
    hx &= 0x000F_FFFF;
    let i = (hx + 0x95F64) & 0x10_0000;
    x = set_high(x, (hx | (i ^ 0x3FF0_0000)) as u32);
    k += i >> 20;
    let y = k as f64;
    let f = x - 1.0;
    let hfsq = 0.5 * f * f;
    let r = k_log1p(f);

    let hi = set_low(f - hfsq, 0);
    let lo = (f - hi) - hfsq + r;
    let mut val_hi = hi * IVLN10HI;
    let y2 = y * LOG10_2HI;
    let mut val_lo = y * LOG10_2LO + (lo + hi) * IVLN10LO + lo * IVLN10HI;
    let w = y2 + val_hi;
    val_lo += (y2 - w) + val_hi;
    val_hi = w;
    val_lo + val_hi
}

/// Returns `log(1 + x)`. Carried over from FreeBSD `lib/msun/src/s_log1p.c`.
pub fn log1p(x: f64) -> f64 {
    const LN2_HI: f64 = f64_words(0x3FE6_2E42, 0xFEE0_0000);
    const LN2_LO: f64 = f64_words(0x3DEA_39EF, 0x3579_3C76);
    const TWO54: f64 = f64_words(0x4350_0000, 0);
    const LP1: f64 = f64_words(0x3FE5_5555, 0x5555_5593);
    const LP2: f64 = f64_words(0x3FD9_9999, 0x9997_FA04);
    const LP3: f64 = f64_words(0x3FD2_4924, 0x9422_9359);
    const LP4: f64 = f64_words(0x3FCC_71C5, 0x1D8E_78AF);
    const LP5: f64 = f64_words(0x3FC7_4664, 0x96CB_03DE);
    const LP6: f64 = f64_words(0x3FC3_9A09, 0xD078_C69F);
    const LP7: f64 = f64_words(0x3FC2_F112, 0xDF3E_5244);

    let hx = get_high(x);
    let ax = hx & 0x7FFF_FFFF;

    let mut k = 1i32;
    let mut f = 0.0;
    let mut hu = 0i32;
    let mut c = 0.0;
    if hx < 0x3FDA_827A {
        if ax >= 0x3FF0_0000 {
            if x == -1.0 {
                return -TWO54 / 0.0;
            }
            return (x - x) / (x - x);
        }
        if ax < 0x3E20_0000 {
            if TWO54 + x > 0.0 && ax < 0x3C90_0000 {
                return x;
            }
            return x - x * x * 0.5;
        }
        if hx > 0 || hx <= (0xBFD2_BEC4u32 as i32) {
            k = 0;
            f = x;
            hu = 1;
        }
    }
    if hx >= 0x7FF0_0000 {
        return x + x;
    }
    if k != 0 {
        let mut u: f64;
        if hx < 0x4340_0000 {
            u = 1.0 + x;
            hu = get_high(u);
            k = (hu >> 20) - 1023;
            c = if k > 0 { 1.0 - (u - x) } else { x - (u - 1.0) };
            c /= u;
        } else {
            u = x;
            hu = get_high(u);
            k = (hu >> 20) - 1023;
            c = 0.0;
        }
        hu &= 0x000F_FFFF;
        if hu < 0x6A09E {
            u = set_high(u, (hu | 0x3FF0_0000) as u32);
        } else {
            k += 1;
            u = set_high(u, (hu | 0x3FE0_0000) as u32);
            hu = (0x0010_0000 - hu) >> 2;
        }
        f = u - 1.0;
    }
    let hfsq = 0.5 * f * f;
    if hu == 0 {
        if f == 0.0 {
            if k == 0 {
                return 0.0;
            }
            c += k as f64 * LN2_LO;
            return k as f64 * LN2_HI + c;
        }
        let r = hfsq * (1.0 - 0.666_666_666_666_666_6 * f);
        return if k == 0 { f - r } else { k as f64 * LN2_HI - ((r - (k as f64 * LN2_LO + c)) - f) };
    }
    let s = f / (2.0 + f);
    let z = s * s;
    let r = z * (LP1 + z * (LP2 + z * (LP3 + z * (LP4 + z * (LP5 + z * (LP6 + z * LP7))))));
    if k == 0 {
        f - (hfsq - s * (hfsq + r))
    } else {
        k as f64 * LN2_HI - ((hfsq - (s * (hfsq + r) + (k as f64 * LN2_LO + c))) - f)
    }
}

/// Returns `x^y`. Carried over from FreeBSD `lib/msun/src/e_pow.c`.
pub fn pow(x: f64, y: f64) -> f64 {
    const BP: [f64; 2] = [1.0, 1.5];
    const DP_H: [f64; 2] = [0.0, f64_words(0x3FE2_B803, 0x4000_0000)];
    const DP_L: [f64; 2] = [0.0, f64_words(0x3E4C_FDEB, 0x43CF_D006)];
    const ZERO: f64 = 0.0;
    const HALF: f64 = 0.5;
    const QRTR: f64 = 0.25;
    const THRD: f64 = f64_words(0x3FD5_5555, 0x5555_5555);
    const ONE: f64 = 1.0;
    const TWO: f64 = 2.0;
    const TWO53: f64 = f64_words(0x4340_0000, 0);
    const HUGE: f64 = 1.0e300;
    const TINY: f64 = 1.0e-300;
    const L1: f64 = f64_words(0x3FE3_3333, 0x3333_3303);
    const L2: f64 = f64_words(0x3FDB_6DB6, 0xDB6F_ABFF);
    const L3: f64 = f64_words(0x3FD5_5555, 0x518F_264D);
    const L4: f64 = f64_words(0x3FD1_7460, 0xA91D_4101);
    const L5: f64 = f64_words(0x3FCD_864A, 0x93C9_DB65);
    const L6: f64 = f64_words(0x3FCA_7E28, 0x4A45_4EEF);
    const P1: f64 = f64_words(0x3FC5_5555, 0x5555_553E);
    const P2: f64 = f64_words(0xBF66_C16C, 0x16BE_BD93);
    const P3: f64 = f64_words(0x3F11_566A, 0xAF25_DE2C);
    const P4: f64 = f64_words(0xBEBB_BD41, 0xC5D2_6BF1);
    const P5: f64 = f64_words(0x3E66_3769, 0x72BE_A4D0);
    const LG2: f64 = f64_words(0x3FE6_2E42, 0xFEFA_39EF);
    const LG2_H: f64 = f64_words(0x3FE6_2E43, 0x0000_0000);
    const LG2_L: f64 = f64_words(0xBE20_5C61, 0x0CA8_6C39);
    const OVT: f64 = 8.008_566_259_537_294e-17;
    const CP: f64 = f64_words(0x3FEE_C709, 0xDC3A_03FD);
    const CP_H: f64 = f64_words(0x3FEE_C709, 0xE000_0000);
    const CP_L: f64 = f64_words(0xBE3E_2FE0, 0x145B_01F5);
    const IVLN2: f64 = f64_words(0x3FF7_1547, 0x652B_82FE);
    const IVLN2_H: f64 = f64_words(0x3FF7_1547, 0x6000_0000);
    const IVLN2_L: f64 = f64_words(0x3E54_AE0B, 0xF85D_DF44);

    let (hx, lx) = extract_words(x);
    let (hy, ly) = extract_words(y);
    let mut ix = hx & 0x7FFF_FFFF;
    let iy = hy & 0x7FFF_FFFF;

    if ((iy as u32) | ly) == 0 {
        return ONE;
    }
    if hx == 0x3FF0_0000 && lx == 0 {
        return ONE;
    }
    if ix > 0x7FF0_0000 || (ix == 0x7FF0_0000 && lx != 0)
        || iy > 0x7FF0_0000 || (iy == 0x7FF0_0000 && ly != 0)
    {
        return x + y;
    }

    let mut yisint = 0i32;
    if hx < 0 {
        if iy >= 0x4340_0000 {
            yisint = 2;
        } else if iy >= 0x3FF0_0000 {
            let k = (iy >> 20) - 0x3FF;
            if k > 20 {
                let j = ly >> (52 - k);
                if (j << (52 - k)) == ly {
                    yisint = 2 - (j & 1) as i32;
                }
            } else if ly == 0 {
                let j = iy >> (20 - k);
                if (j << (20 - k)) == iy {
                    yisint = 2 - (j & 1);
                }
            }
        }
    }

    if ly == 0 {
        if iy == 0x7FF0_0000 {
            if (((ix - 0x3FF0_0000) as u32) | lx) == 0 {
                return ONE;
            } else if ix >= 0x3FF0_0000 {
                return if hy >= 0 { y } else { ZERO };
            } else {
                return if hy < 0 { -y } else { ZERO };
            }
        }
        if iy == 0x3FF0_0000 {
            return if hy < 0 { ONE / x } else { x };
        }
        if hy == 0x4000_0000 {
            return x * x;
        }
        if hy == 0x3FE0_0000 && hx >= 0 {
            return sqrt(x);
        }
    }

    let mut ax = x.abs();
    if lx == 0 && (ix == 0x7FF0_0000 || ix == 0 || ix == 0x3FF0_0000) {
        let mut z = ax;
        if hy < 0 {
            z = ONE / z;
        }
        if hx < 0 {
            if ((ix - 0x3FF0_0000) | yisint) == 0 {
                z = (z - z) / (z - z);
            } else if yisint == 1 {
                z = -z;
            }
        }
        return z;
    }

    let mut n = (((hx as u32) >> 31) as i32) - 1;
    if (n | yisint) == 0 {
        return (x - x) / (x - x);
    }
    let s = if (n | (yisint - 1)) == 0 { -ONE } else { ONE };

    let (t1, t2): (f64, f64);
    if iy > 0x41E0_0000 {
        if iy > 0x43F0_0000 {
            if ix <= 0x3FEF_FFFF {
                return if hy < 0 { HUGE * HUGE } else { TINY * TINY };
            }
            if ix >= 0x3FF0_0000 {
                return if hy > 0 { HUGE * HUGE } else { TINY * TINY };
            }
        }
        if ix < 0x3FEF_FFFF {
            return if hy < 0 { s * HUGE * HUGE } else { s * TINY * TINY };
        }
        if ix > 0x3FF0_0000 {
            return if hy > 0 { s * HUGE * HUGE } else { s * TINY * TINY };
        }
        let t = ax - ONE;
        let w = (t * t) * (HALF - t * (THRD - t * QRTR));
        // The file has `u = IVLN2_H * t` and calls it exact; `t` has up to 33 bits and the constant 24, so it is not, and 2^31 and more
        // times that error was seen: 214 units. The upper 21 bits of `t` alone make it exact, the rest goes to `v`.
        let t_h = set_low(t, 0);
        let u = IVLN2_H * t_h;
        let v = IVLN2_H * (t - t_h) + t * IVLN2_L - w * IVLN2;
        let th = set_low(u + v, 0);
        t1 = th;
        t2 = v - (t1 - u);
    } else {
        n = 0;
        if ix < 0x0010_0000 {
            ax *= TWO53;
            n -= 53;
            ix = get_high(ax);
        }
        n += (ix >> 20) - 0x3FF;
        let j = ix & 0x000F_FFFF;
        ix = j | 0x3FF0_0000;
        let k = if j <= 0x3988E {
            0
        } else if j < 0xBB67A {
            1
        } else {
            n += 1;
            ix -= 0x0010_0000;
            0
        };
        ax = set_high(ax, ix as u32);

        let u = ax - BP[k];
        let v = ONE / (ax + BP[k]);
        let ss = u * v;
        let s_h = set_low(ss, 0);
        let t_h = set_high(ZERO, (((ix >> 1) | 0x2000_0000) + 0x0008_0000 + ((k as i32) << 18)) as u32);
        let t_l = ax - (t_h - BP[k]);
        let s_l = v * ((u - s_h * t_h) - s_h * t_l);

        let s2 = ss * ss;
        let mut r = s2 * s2 * (L1 + s2 * (L2 + s2 * (L3 + s2 * (L4 + s2 * (L5 + s2 * L6)))));
        r += s_l * (s_h + ss);
        let s2h = s_h * s_h;
        let th = set_low(3.0 + s2h + r, 0);
        let tl = r - ((th - 3.0) - s2h);
        let u2 = s_h * th;
        let v2 = s_l * th + tl * ss;
        let p_h = set_low(u2 + v2, 0);
        let p_l = v2 - (p_h - u2);
        let z_h = CP_H * p_h;
        let z_l = CP_L * p_h + p_l * CP + DP_L[k];
        let t = n as f64;
        t1 = set_low(((z_h + z_l) + DP_H[k]) + t, 0);
        t2 = z_l - (((t1 - t) - DP_H[k]) - z_h);
    }

    let y1 = set_low(y, 0);
    let p_l = (y - y1) * t1 + y * t2;
    let mut p_h = y1 * t1;
    let mut z = p_l + p_h;
    let (mut j, i) = extract_words(z);
    if j >= 0x4090_0000 {
        if (((j - 0x4090_0000) as u32) | i) != 0 {
            return s * HUGE * HUGE;
        } else if p_l + OVT > z - p_h {
            return s * HUGE * HUGE;
        }
    } else if (j & 0x7FFF_FFFF) >= 0x4090_CC00 {
        if (((j - (0xC090_CC00u32 as i32)) as u32) | i) != 0 {
            return s * TINY * TINY;
        } else if p_l <= z - p_h {
            return s * TINY * TINY;
        }
    }

    let ix_z = j & 0x7FFF_FFFF;
    let mut k = (ix_z >> 20) - 0x3FF;
    n = 0;
    if ix_z > 0x3FE0_0000 {
        n = j.wrapping_add(0x0010_0000 >> (k + 1));
        k = ((n & 0x7FFF_FFFF) >> 20) - 0x3FF;
        let t = set_high(ZERO, (n & !(0x000F_FFFF >> k)) as u32);
        n = ((n & 0x000F_FFFF) | 0x0010_0000) >> (20 - k);
        if j < 0 {
            n = -n;
        }
        p_h -= t;
    }
    let t = set_low(p_l + p_h, 0);
    let u = t * LG2_H;
    let v = (p_l - (t - p_h)) * LG2 + t * LG2_L;
    z = u + v;
    let w = v - (z - u);
    let t2z = z * z;
    let t1z = z - t2z * (P1 + t2z * (P2 + t2z * (P3 + t2z * (P4 + t2z * P5))));
    let r = (z * t1z) / (t1z - TWO) - (w + z * w);
    z = ONE - (r - z);
    j = get_high(z);
    j = j.wrapping_add(n.wrapping_shl(20));
    if (j >> 20) <= 0 {
        z = scalbn(z, n);
    } else {
        z = set_high(z, j as u32);
    }
    s * z
}

pub fn expf(x: f32) -> f32 { exp(x as f64) as f32 }
pub fn exp2f(x: f32) -> f32 { exp2(x as f64) as f32 }
pub fn expm1f(x: f32) -> f32 { expm1(x as f64) as f32 }
pub fn logf(x: f32) -> f32 { log(x as f64) as f32 }
pub fn log2f(x: f32) -> f32 { log2(x as f64) as f32 }
pub fn log10f(x: f32) -> f32 { log10(x as f64) as f32 }
pub fn log1pf(x: f32) -> f32 { log1p(x as f64) as f32 }
pub fn powf(x: f32, y: f32) -> f32 { pow(x as f64, y as f64) as f32 }
