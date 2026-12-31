//! Inverse trigonometric functions carried over verbatim from FreeBSD `lib/msun/src`:
//! - `e_asin.c`
//! - `e_acos.c`
//! - `s_atan.c`
//! - `e_atan2.c`
//!
//! Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
//! Permission to use, copy, modify, and distribute this software is freely granted,
//! provided that this notice is preserved. (See `NOTICE`.)

use crate::bits::*;
use crate::hw::sqrt;

const PS0: f64 = f64_words(0x3FC5_5555, 0x5555_5555);
const PS1: f64 = f64_words(0xBFD4_D612, 0x03EB_6F7D);
const PS2: f64 = f64_words(0x3FC9_C155, 0x0E88_4455);
const PS3: f64 = f64_words(0xBFA4_8228, 0xB568_8F3B);
const PS4: f64 = f64_words(0x3F49_EFE0, 0x7501_B288);
const PS5: f64 = f64_words(0x3F02_3DE1, 0x0DFD_F709);
const QS1: f64 = f64_words(0xC003_3A27, 0x1C8A_2D4B);
const QS2: f64 = f64_words(0x4000_2AE5, 0x9C59_8AC8);
const QS3: f64 = f64_words(0xBFE6_066C, 0x1B8D_0159);
const QS4: f64 = f64_words(0x3FB3_B8C5, 0xB12E_9282);

/// Arc sine from FreeBSD `lib/msun/src/e_asin.c`.
pub fn asin(x: f64) -> f64 {
    const ONE: f64 = f64_words(0x3FF0_0000, 0x0000_0000);
    const PIO2_HI: f64 = f64_words(0x3FF9_21FB, 0x5444_2D18);
    const PIO2_LO: f64 = f64_words(0x3C91_A626, 0x3314_5C07);
    const PIO4_HI: f64 = f64_words(0x3FE9_21FB, 0x5444_2D18);

    let hx = get_high(x);
    let ix = hx & 0x7FFF_FFFF;
    if ix >= 0x3FF0_0000 {
        let lx = get_low(x);
        if ((ix - 0x3FF0_0000) | (lx as i32)) == 0 {
            return x * PIO2_HI + x * PIO2_LO;
        }
        return (x - x) / (x - x);
    } else if ix < 0x3FE0_0000 {
        if ix < 0x3E50_0000 {
            return x;
        }
        let t = x * x;
        let p = t * (PS0 + t * (PS1 + t * (PS2 + t * (PS3 + t * (PS4 + t * PS5)))));
        let q = ONE + t * (QS1 + t * (QS2 + t * (QS3 + t * QS4)));
        let w = p / q;
        return x + x * w;
    }
    let w = ONE - x.abs();
    let t = w * 0.5;
    let p = t * (PS0 + t * (PS1 + t * (PS2 + t * (PS3 + t * (PS4 + t * PS5)))));
    let q = ONE + t * (QS1 + t * (QS2 + t * (QS3 + t * QS4)));
    let s = sqrt(t);
    let res = if ix >= 0x3FEF_3333 {
        let w = p / q;
        PIO2_HI - (2.0 * (s + s * w) - PIO2_LO)
    } else {
        let w = set_low(s, 0);
        let c = (t - w * w) / (s + w);
        let r = p / q;
        let p = 2.0 * s * r - (PIO2_LO - 2.0 * c);
        let q = PIO4_HI - 2.0 * w;
        PIO4_HI - (p - q)
    };
    if hx > 0 { res } else { -res }
}

/// Arc cosine from FreeBSD `lib/msun/src/e_acos.c`.
pub fn acos(x: f64) -> f64 {
    const ONE: f64 = f64_words(0x3FF0_0000, 0x0000_0000);
    const PI: f64 = f64_words(0x4009_21FB, 0x5444_2D18);
    const PIO2_HI: f64 = f64_words(0x3FF9_21FB, 0x5444_2D18);
    const PIO2_LO: f64 = f64_words(0x3C91_A626, 0x3314_5C07);

    let hx = get_high(x);
    let ix = hx & 0x7FFF_FFFF;
    if ix >= 0x3FF0_0000 {
        let lx = get_low(x);
        if ((ix - 0x3FF0_0000) | (lx as i32)) == 0 {
            return if hx > 0 { 0.0 } else { PI + 2.0 * PIO2_LO };
        }
        return (x - x) / (x - x);
    }
    if ix < 0x3FE0_0000 {
        if ix <= 0x3C60_0000 {
            return PIO2_HI + PIO2_LO;
        }
        let z = x * x;
        let p = z * (PS0 + z * (PS1 + z * (PS2 + z * (PS3 + z * (PS4 + z * PS5)))));
        let q = ONE + z * (QS1 + z * (QS2 + z * (QS3 + z * QS4)));
        let r = p / q;
        PIO2_HI - (x - (PIO2_LO - x * r))
    } else if hx < 0 {
        let z = (ONE + x) * 0.5;
        let p = z * (PS0 + z * (PS1 + z * (PS2 + z * (PS3 + z * (PS4 + z * PS5)))));
        let q = ONE + z * (QS1 + z * (QS2 + z * (QS3 + z * QS4)));
        let s = sqrt(z);
        let r = p / q;
        let w = r * s - PIO2_LO;
        PI - 2.0 * (s + w)
    } else {
        let z = (ONE - x) * 0.5;
        let s = sqrt(z);
        let df = set_low(s, 0);
        let c = (z - df * df) / (s + df);
        let p = z * (PS0 + z * (PS1 + z * (PS2 + z * (PS3 + z * (PS4 + z * PS5)))));
        let q = ONE + z * (QS1 + z * (QS2 + z * (QS3 + z * QS4)));
        let r = p / q;
        let w = r * s + c;
        2.0 * (df + w)
    }
}

/// Arc tangent from FreeBSD `lib/msun/src/s_atan.c`.
pub fn atan(mut x: f64) -> f64 {
    const ATANHI: [f64; 4] = [
        f64_words(0x3FDD_AC67, 0x0561_BB4F),
        f64_words(0x3FE9_21FB, 0x5444_2D18),
        f64_words(0x3FEF_730B, 0xD281_F69B),
        f64_words(0x3FF9_21FB, 0x5444_2D18),
    ];
    const ATANLO: [f64; 4] = [
        f64_words(0x3C7A_2B7F, 0x222F_65E2),
        f64_words(0x3C81_A626, 0x3314_5C07),
        f64_words(0x3C70_0788, 0x7AF0_CBBD),
        f64_words(0x3C91_A626, 0x3314_5C07),
    ];
    const AT: [f64; 11] = [
        f64_words(0x3FD5_5555, 0x5555_550D),
        f64_words(0xBFC9_9999, 0x9998_EBC4),
        f64_words(0x3FC2_4924, 0x9200_83FF),
        f64_words(0xBFBC_71C6, 0xFE23_1671),
        f64_words(0x3FB7_45CD, 0xC54C_206E),
        f64_words(0xBFB3_B0F2, 0xAF74_9A6D),
        f64_words(0x3FB1_0D66, 0xA0D0_3D51),
        f64_words(0xBFAD_DE2D, 0x52DE_FD9A),
        f64_words(0x3FA9_7B4B, 0x2476_0DEB),
        f64_words(0xBFA2_B444, 0x2C6A_6C2F),
        f64_words(0x3F90_AD3A, 0xE322_DA11),
    ];

    let hx = get_high(x);
    let ix = hx & 0x7FFF_FFFF;
    if ix >= 0x4410_0000 {
        let low = get_low(x);
        if ix > 0x7FF0_0000 || (ix == 0x7FF0_0000 && low != 0) {
            return x + x;
        }
        return if hx > 0 { ATANHI[3] + ATANLO[3] } else { -ATANHI[3] - ATANLO[3] };
    }
    let id: i32 = if ix < 0x3FDC_0000 {
        if ix < 0x3E40_0000 {
            return x;
        }
        -1
    } else {
        x = x.abs();
        if ix < 0x3FF3_0000 {
            if ix < 0x3FE6_0000 {
                x = (2.0 * x - 1.0) / (2.0 + x);
                0
            } else {
                x = (x - 1.0) / (x + 1.0);
                1
            }
        } else if ix < 0x4003_8000 {
            x = (x - 1.5) / (1.0 + 1.5 * x);
            2
        } else {
            x = -1.0 / x;
            3
        }
    };
    let z = x * x;
    let w = z * z;
    let s1 = z * (AT[0] + w * (AT[2] + w * (AT[4] + w * (AT[6] + w * (AT[8] + w * AT[10])))));
    let s2 = w * (AT[1] + w * (AT[3] + w * (AT[5] + w * (AT[7] + w * AT[9]))));
    if id < 0 {
        x - x * (s1 + s2)
    } else {
        let z = ATANHI[id as usize] - ((x * (s1 + s2) - ATANLO[id as usize]) - x);
        if hx < 0 { -z } else { z }
    }
}

/// Two-argument arc tangent from FreeBSD `lib/msun/src/e_atan2.c`.
pub fn atan2(y: f64, x: f64) -> f64 {
    const TINY: f64 = 1.0e-300;
    const PI_O_4: f64 = f64_words(0x3FE9_21FB, 0x5444_2D18);
    const PI_O_2: f64 = f64_words(0x3FF9_21FB, 0x5444_2D18);
    const PI: f64 = f64_words(0x4009_21FB, 0x5444_2D18);
    const PI_LO: f64 = f64_words(0x3CA1_A626, 0x3314_5C07);

    let (hx, lx) = extract_words(x);
    let ix = hx & 0x7FFF_FFFF;
    let (hy, ly) = extract_words(y);
    let iy = hy & 0x7FFF_FFFF;
    if ((ix as u32 | ((lx | lx.wrapping_neg()) >> 31)) > 0x7FF0_0000)
        || ((iy as u32 | ((ly | ly.wrapping_neg()) >> 31)) > 0x7FF0_0000)
    {
        return x + y;
    }
    if hx == 0x3FF0_0000 && lx == 0 {
        return atan(y);
    }
    let mut m = ((hy >> 31) & 1) | ((hx >> 30) & 2);
    if (iy as u32 | ly) == 0 {
        return match m {
            0 | 1 => y,
            2 => PI + TINY,
            _ => -PI - TINY,
        };
    }
    if (ix as u32 | lx) == 0 {
        return if hy < 0 { -PI_O_2 - TINY } else { PI_O_2 + TINY };
    }
    if ix == 0x7FF0_0000 {
        if iy == 0x7FF0_0000 {
            return match m {
                0 => PI_O_4 + TINY,
                1 => -PI_O_4 - TINY,
                2 => 3.0 * PI_O_4 + TINY,
                _ => -3.0 * PI_O_4 - TINY,
            };
        } else {
            return match m {
                0 => 0.0,
                1 => -0.0,
                2 => PI + TINY,
                _ => -PI - TINY,
            };
        }
    }
    if iy == 0x7FF0_0000 {
        return if hy < 0 { -PI_O_2 - TINY } else { PI_O_2 + TINY };
    }
    let k = (iy - ix) >> 20;
    let z = if k > 60 {
        m &= 1;
        PI_O_2 + 0.5 * PI_LO
    } else if hx < 0 && k < -60 {
        0.0
    } else {
        atan((y / x).abs())
    };
    match m {
        0 => z,
        1 => -z,
        2 => PI - (z - PI_LO),
        _ => (z - PI_LO) - PI,
    }
}

pub fn asinf(x: f32) -> f32 { asin(x as f64) as f32 }
pub fn acosf(x: f32) -> f32 { acos(x as f64) as f32 }
pub fn atanf(x: f32) -> f32 { atan(x as f64) as f32 }
pub fn atan2f(y: f32, x: f32) -> f32 { atan2(y as f64, x as f64) as f32 }
