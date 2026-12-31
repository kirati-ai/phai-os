//! Trigonometric functions carried over verbatim from FreeBSD `lib/msun/src`:
//! - `k_rem_pio2.c` (Payne-Hanek exact reduction up to `f64::MAX`)
//! - `e_rem_pio2.c` (fast/medium/large reduction)
//! - `k_sin.c`, `k_cos.c`, `k_tan.c`
//! - `s_sin.c`, `s_cos.c`, `s_tan.c`
//!
//! Copyright (C) 1993, 2004 by Sun Microsystems, Inc. All rights reserved.
//! Permission to use, copy, modify, and distribute this software is freely granted,
//! provided that this notice is preserved. (See `NOTICE`.)

use crate::bits::*;

// ------------------------------------------------------------ k_sin.c
pub(crate) fn k_sin(x: f64, y: f64, iy: i32) -> f64 {
    const HALF: f64 = f64_words(0x3FE0_0000, 0x0000_0000);
    const S1: f64 = f64_words(0xBFC5_5555, 0x5555_5549);
    const S2: f64 = f64_words(0x3F81_1111, 0x1110_F8A6);
    const S3: f64 = f64_words(0xBF2A_01A0, 0x19C1_61D5);
    const S4: f64 = f64_words(0x3EC7_1DE3, 0x57B1_FE7D);
    const S5: f64 = f64_words(0xBE5A_E5E6, 0x8A2B_9CEB);
    const S6: f64 = f64_words(0x3DE5_D93A, 0x5ACF_D57C);

    let z = x * x;
    let w = z * z;
    let r = S2 + z * (S3 + z * S4) + z * w * (S5 + z * S6);
    let v = z * x;
    if iy == 0 {
        x + v * (S1 + z * r)
    } else {
        x - ((z * (HALF * y - v * r) - y) - v * S1)
    }
}

// ------------------------------------------------------------ k_cos.c
pub(crate) fn k_cos(x: f64, y: f64) -> f64 {
    const ONE: f64 = f64_words(0x3FF0_0000, 0x0000_0000);
    const C1: f64 = f64_words(0x3FA5_5555, 0x5555_554C);
    const C2: f64 = f64_words(0xBF56_C16C, 0x16C1_5177);
    const C3: f64 = f64_words(0x3EFA_01A0, 0x19CB_1590);
    const C4: f64 = f64_words(0xBE92_7E4F, 0x809C_52AD);
    const C5: f64 = f64_words(0x3E21_EE9E, 0xBDB4_B1C4);
    const C6: f64 = f64_words(0xBDA8_FAE9, 0xBE88_38D4);

    let z = x * x;
    let w = z * z;
    let r = z * (C1 + z * (C2 + z * C3)) + w * w * (C4 + z * (C5 + z * C6));
    let hz = 0.5 * z;
    let w = ONE - hz;
    w + (((ONE - w) - hz) + (z * r - x * y))
}

// ------------------------------------------------------------ k_tan.c
pub(crate) fn k_tan(mut x: f64, mut y: f64, iy: i32) -> f64 {
    const T: [f64; 13] = [
        f64_words(0x3FD5_5555, 0x5555_5563),
        f64_words(0x3FC1_1111, 0x1110_FE7A),
        f64_words(0x3FAB_A1BA, 0x1BB3_41FE),
        f64_words(0x3F96_64F4, 0x8406_D637),
        f64_words(0x3F82_26E3, 0xE96E_8493),
        f64_words(0x3F6D_6D22, 0xC956_0328),
        f64_words(0x3F57_DBC8, 0xFEE0_8315),
        f64_words(0x3F43_44D8, 0xF2F2_6501),
        f64_words(0x3F30_26F7, 0x1A8D_1068),
        f64_words(0x3F14_7E88, 0xA037_92A6),
        f64_words(0x3F12_B80F, 0x32F0_A7E9),
        f64_words(0xBEF3_75CB, 0xDB60_5373),
        f64_words(0x3EFB_2A70, 0x74BF_7AD4),
    ];
    const PIO4: f64 = f64_words(0x3FE9_21FB, 0x5444_2D18);
    const PIO4LO: f64 = f64_words(0x3C81_A626, 0x3314_5C07);

    let hx = get_high(x);
    let ix = hx & 0x7FFF_FFFF;
    if ix >= 0x3FE5_9428 {
        if hx < 0 {
            x = -x;
            y = -y;
        }
        let z = PIO4 - x;
        let w = PIO4LO - y;
        x = z + w;
        y = 0.0;
    }
    let z = x * x;
    let w = z * z;
    let r = T[1] + w * (T[3] + w * (T[5] + w * (T[7] + w * (T[9] + w * T[11]))));
    let v = z * (T[2] + w * (T[4] + w * (T[6] + w * (T[8] + w * (T[10] + w * T[12])))));
    let s = z * x;
    let mut r = y + z * (s * (r + v) + y);
    r += T[0] * s;
    let w = x + r;
    if ix >= 0x3FE5_9428 {
        let v = iy as f64;
        return (1 - ((hx >> 30) & 2)) as f64 * (v - 2.0 * (x - (w * w / (w + v) - r)));
    }
    if iy == 1 {
        w
    } else {
        let z = set_low(w, 0);
        let v = r - (z - x);
        let a = -1.0 / w;
        let t = set_low(a, 0);
        let s = 1.0 + t * z;
        t + a * (s + t * v)
    }
}

// ------------------------------------------------------------ k_rem_pio2.c
static IPIO2: [i32; 66] = [
    0xA2F983, 0x6E4E44, 0x1529FC, 0x2757D1, 0xF534DD, 0xC0DB62,
    0x95993C, 0x439041, 0xFE5163, 0xABDEBB, 0xC561B7, 0x246E3A,
    0x424DD2, 0xE00649, 0x2EEA09, 0xD1921C, 0xFE1DEB, 0x1CB129,
    0xA73EE8, 0x8235F5, 0x2EBB44, 0x84E99C, 0x7026B4, 0x5F7E41,
    0x3991D6, 0x398353, 0x39F49C, 0x845F8B, 0xBDF928, 0x3B1FF8,
    0x97FFDE, 0x05980F, 0xEF2F11, 0x8B5A0A, 0x6D1F6D, 0x367ECF,
    0x27CB09, 0xB74F46, 0x3F669E, 0x5FEA2D, 0x7527BA, 0xC7EBE5,
    0xF17B3D, 0x0739F7, 0x8A5292, 0xEA6BFB, 0x5FB11F, 0x8D5D08,
    0x560330, 0x46FC7B, 0x6BABF0, 0xCFBC20, 0x9AF436, 0x1DA9E3,
    0x91615E, 0xE61B08, 0x659985, 0x5F14A0, 0x68408D, 0xFFD880,
    0x4D7327, 0x310606, 0x1556CA, 0x73A8C9, 0x60E27B, 0xC08C6B,
];

static PIO2: [f64; 8] = [
    f64_words(0x3FF9_21FB, 0x4000_0000),
    f64_words(0x3E74_442D, 0x0000_0000),
    f64_words(0x3CF8_4698, 0x8000_0000),
    f64_words(0x3B78_CC51, 0x6000_0000),
    f64_words(0x39F0_1B83, 0x8000_0000),
    f64_words(0x387A_2520, 0x4000_0000),
    f64_words(0x36E3_8222, 0x8000_0000),
    f64_words(0x3569_F31D, 0x0000_0000),
];

/// At most 20 terms are ever used (jz < 15 before it grows by at most 4): the masks change no index, they leave nothing that could panic.
fn k_rem_pio2(x: &[f64; 4], y: &mut [f64; 2], e0: i32, nx: usize) -> i32 {
    const TWO24: f64 = f64_words(0x4170_0000, 0x0000_0000);
    const TWON24: f64 = f64_words(0x3E70_0000, 0x0000_0000);

    let jk: i32 = 4; // prec = 1 (53-bit double)
    let jp: i32 = jk;
    let jx: i32 = nx as i32 - 1;
    let mut jv = (e0 - 3) / 24;
    if jv < 0 {
        jv = 0;
    }
    let mut q0 = e0 - 24 * (jv + 1);

    let mut f = [0.0f64; 32];
    let mut q = [0.0f64; 32];
    let mut fq = [0.0f64; 32];
    let mut iq = [0i32; 32];

    let mut j = jv - jx;
    let m = jx + jk;
    for i in 0..=m {
        f[i as usize & 31] = if j < 0 || j as usize >= IPIO2.len() { 0.0 } else { IPIO2[j as usize] as f64 };
        j += 1;
    }
    for i in 0..=jk {
        let mut fw = 0.0;
        for jj in 0..=jx {
            fw += x[jj as usize & 3] * f[(jx + i - jj) as usize & 31];
        }
        q[i as usize & 31] = fw;
    }

    let mut jz = jk;
    let mut ih: i32;
    let mut n: i32;
    let mut z: f64;
    loop {
        z = q[jz as usize & 31];
        let mut i = 0i32;
        let mut jj = jz;
        while jj > 0 {
            let fw = ((TWON24 * z) as i32) as f64;
            iq[i as usize & 31] = (z - TWO24 * fw) as i32;
            z = q[(jj - 1) as usize & 31] + fw;
            i += 1;
            jj -= 1;
        }
        z = scalbn(z, q0);
        z -= 8.0 * floor(z * 0.125);
        n = z as i32;
        z -= n as f64;
        ih = 0;
        if q0 > 0 {
            let ii = iq[(jz - 1) as usize & 31] >> (24 - q0);
            n += ii;
            iq[(jz - 1) as usize & 31] -= ii << (24 - q0);
            ih = iq[(jz - 1) as usize & 31] >> (23 - q0);
        } else if q0 == 0 {
            ih = iq[(jz - 1) as usize & 31] >> 23;
        } else if z >= 0.5 {
            ih = 2;
        }

        if ih > 0 {
            n += 1;
            let mut carry = 0;
            for ii in 0..jz {
                let val = iq[ii as usize & 31];
                if carry == 0 {
                    if val != 0 {
                        carry = 1;
                        iq[ii as usize & 31] = 0x100_0000 - val;
                    }
                } else {
                    iq[ii as usize & 31] = 0xFF_FFFF - val;
                }
            }
            if q0 > 0 {
                match q0 {
                    1 => iq[(jz - 1) as usize & 31] &= 0x7F_FFFF,
                    2 => iq[(jz - 1) as usize & 31] &= 0x3F_FFFF,
                    _ => {}
                }
            }
            if ih == 2 {
                z = 1.0 - z;
                if carry != 0 {
                    z -= scalbn(1.0, q0);
                }
            }
        }

        if z == 0.0 {
            let mut acc = 0i32;
            let mut ii = jz - 1;
            while ii >= jk {
                acc |= iq[ii as usize & 31];
                ii -= 1;
            }
            if acc == 0 && (jz as usize) < 15 {
                let mut k = 1i32;
                while jk - k >= 0 && iq[(jk - k) as usize & 31] == 0 {
                    k += 1;
                }
                for ii in (jz + 1)..=(jz + k) {
                    let idx = jv + ii;
                    f[(jx + ii) as usize & 31] = if idx >= 0 && (idx as usize) < IPIO2.len() { IPIO2[idx as usize] as f64 } else { 0.0 };
                    let mut fw = 0.0;
                    for jj in 0..=jx {
                        fw += x[jj as usize & 3] * f[(jx + ii - jj) as usize & 31];
                    }
                    q[ii as usize & 31] = fw;
                }
                jz += k;
                continue;
            }
        }
        break;
    }

    if z == 0.0 {
        jz -= 1;
        q0 -= 24;
        while jz >= 0 && iq[jz as usize & 31] == 0 {
            jz -= 1;
            q0 -= 24;
        }
    } else {
        z = scalbn(z, -q0);
        if z >= TWO24 {
            let fw = ((TWON24 * z) as i32) as f64;
            iq[jz as usize & 31] = (z - TWO24 * fw) as i32;
            jz += 1;
            q0 += 24;
            iq[jz as usize & 31] = fw as i32;
        } else {
            iq[jz as usize & 31] = z as i32;
        }
    }

    let mut fw = scalbn(1.0, q0);
    let mut i = jz;
    while i >= 0 {
        q[i as usize & 31] = fw * (iq[i as usize & 31] as f64);
        fw *= TWON24;
        i -= 1;
    }

    i = jz;
    while i >= 0 {
        let mut s = 0.0;
        let mut k = 0i32;
        while k <= jp && k <= jz - i {
            s += PIO2[k as usize & 7] * q[(i + k) as usize & 31];
            k += 1;
        }
        fq[(jz - i) as usize & 31] = s;
        i -= 1;
    }

    let mut fw = 0.0;
    i = jz;
    while i >= 0 {
        fw += fq[i as usize & 31];
        i -= 1;
    }
    y[0] = if ih == 0 { fw } else { -fw };
    fw = fq[0] - fw;
    for ii in 1..=jz {
        fw += fq[ii as usize & 31];
    }
    y[1] = if ih == 0 { fw } else { -fw };
    n & 7
}

// ------------------------------------------------------------ e_rem_pio2.c
pub(crate) fn rem_pio2(x: f64, y: &mut [f64; 2]) -> i32 {
    const TWO24: f64 = f64_words(0x4170_0000, 0x0000_0000);
    const INVPIO2: f64 = f64_words(0x3FE4_5F30, 0x6DC9_C883);
    const PIO2_1: f64 = f64_words(0x3FF9_21FB, 0x5440_0000);
    const PIO2_1T: f64 = f64_words(0x3DD0_B461, 0x1A62_6331);
    const PIO2_2: f64 = f64_words(0x3DD0_B461, 0x1A60_0000);
    const PIO2_2T: f64 = f64_words(0x3BA3_198A, 0x2E03_7073);
    const PIO2_3: f64 = f64_words(0x3BA3_198A, 0x2E00_0000);
    const PIO2_3T: f64 = f64_words(0x397B_839A, 0x2520_49C1);

    let hx = get_high(x);
    let ix = hx & 0x7FFF_FFFF;

    let use_fast = if ix <= 0x400F_6A7A {
        if (ix & 0xFFFFF) == 0x921FB {
            false
        } else if ix <= 0x4002_D97C {
            let (z, n) = if hx > 0 { (x - PIO2_1, 1) } else { (x + PIO2_1, -1) };
            let t = if hx > 0 { PIO2_1T } else { -PIO2_1T };
            y[0] = z - t;
            y[1] = (z - y[0]) - t;
            return n;
        } else {
            let (z, n) = if hx > 0 { (x - 2.0 * PIO2_1, 2) } else { (x + 2.0 * PIO2_1, -2) };
            let t = if hx > 0 { 2.0 * PIO2_1T } else { -2.0 * PIO2_1T };
            y[0] = z - t;
            y[1] = (z - y[0]) - t;
            return n;
        }
    } else if ix <= 0x401C_463B {
        if ix <= 0x4015_FDBC {
            if ix == 0x4012_D97C {
                false
            } else {
                let (z, n) = if hx > 0 { (x - 3.0 * PIO2_1, 3) } else { (x + 3.0 * PIO2_1, -3) };
                let t = if hx > 0 { 3.0 * PIO2_1T } else { -3.0 * PIO2_1T };
                y[0] = z - t;
                y[1] = (z - y[0]) - t;
                return n;
            }
        } else if ix == 0x4019_21FB {
            false
        } else {
            let (z, n) = if hx > 0 { (x - 4.0 * PIO2_1, 4) } else { (x + 4.0 * PIO2_1, -4) };
            let t = if hx > 0 { 4.0 * PIO2_1T } else { -4.0 * PIO2_1T };
            y[0] = z - t;
            y[1] = (z - y[0]) - t;
            return n;
        }
    } else {
        false
    };
    let _ = use_fast;
    if ix < 0x4139_21FB {
        let fn_val = rnint(x * INVPIO2);
        let n = fn_val as i32;
        let mut r = x - fn_val * PIO2_1;
        let mut w = fn_val * PIO2_1T;
        let j = ix >> 20;
        y[0] = r - w;
        let mut high = get_high(y[0]) as u32;
        let mut i = j - ((high >> 20) & 0x7FF) as i32;
        if i > 16 {
            let t = r;
            w = fn_val * PIO2_2;
            r = t - w;
            w = fn_val * PIO2_2T - ((t - r) - w);
            y[0] = r - w;
            high = get_high(y[0]) as u32;
            i = j - ((high >> 20) & 0x7FF) as i32;
            if i > 49 {
                let t = r;
                w = fn_val * PIO2_3;
                r = t - w;
                w = fn_val * PIO2_3T - ((t - r) - w);
                y[0] = r - w;
            }
        }
        y[1] = (r - y[0]) - w;
        return n;
    }
    if ix >= 0x7FF0_0000 {
        y[0] = x - x;
        y[1] = y[0];
        return 0;
    }
    let low = get_low(x);
    let e0 = (ix >> 20) - 1046;
    let mut z = insert_words((ix - (e0 << 20)) as u32, low);
    let mut tx = [0.0f64; 4];
    for item in tx.iter_mut().take(2) {
        *item = (z as i32) as f64;
        z = (z - *item) * TWO24;
    }
    tx[2] = z;
    let mut nx = 3usize;
    while nx > 1 && tx[(nx - 1) & 3] == 0.0 {
        nx -= 1;
    }
    let mut ty = [0.0f64; 2];
    let n = k_rem_pio2(&tx, &mut ty, e0, nx);
    if hx < 0 {
        y[0] = -ty[0];
        y[1] = -ty[1];
        -n
    } else {
        y[0] = ty[0];
        y[1] = ty[1];
        n
    }
}

// ------------------------------------------------------------ s_sin.c, s_cos.c, s_tan.c
/// Sine function from FreeBSD `lib/msun/src/s_sin.c`.
pub fn sin(x: f64) -> f64 {
    let ix = get_high(x) & 0x7FFF_FFFF;
    if ix <= 0x3FE9_21FB {
        if ix < 0x3E50_0000 {
            return x;
        }
        return k_sin(x, 0.0, 0);
    }
    if ix >= 0x7FF0_0000 {
        return x - x;
    }
    let mut y = [0.0f64; 2];
    let n = rem_pio2(x, &mut y);
    match n & 3 {
        0 => k_sin(y[0], y[1], 1),
        1 => k_cos(y[0], y[1]),
        2 => -k_sin(y[0], y[1], 1),
        _ => -k_cos(y[0], y[1]),
    }
}

/// Cosine function from FreeBSD `lib/msun/src/s_cos.c`.
pub fn cos(x: f64) -> f64 {
    let ix = get_high(x) & 0x7FFF_FFFF;
    if ix <= 0x3FE9_21FB {
        if ix < 0x3E46_A09E {
            return 1.0;
        }
        return k_cos(x, 0.0);
    }
    if ix >= 0x7FF0_0000 {
        return x - x;
    }
    let mut y = [0.0f64; 2];
    let n = rem_pio2(x, &mut y);
    match n & 3 {
        0 => k_cos(y[0], y[1]),
        1 => -k_sin(y[0], y[1], 1),
        2 => -k_cos(y[0], y[1]),
        _ => k_sin(y[0], y[1], 1),
    }
}

/// Tangent function from FreeBSD `lib/msun/src/s_tan.c`.
pub fn tan(x: f64) -> f64 {
    let ix = get_high(x) & 0x7FFF_FFFF;
    if ix <= 0x3FE9_21FB {
        if ix < 0x3E40_0000 {
            return x;
        }
        return k_tan(x, 0.0, 1);
    }
    if ix >= 0x7FF0_0000 {
        return x - x;
    }
    let mut y = [0.0f64; 2];
    let n = rem_pio2(x, &mut y);
    k_tan(y[0], y[1], 1 - ((n & 1) << 1))
}

pub fn sinf(x: f32) -> f32 { sin(x as f64) as f32 }
pub fn cosf(x: f32) -> f32 { cos(x as f64) as f32 }
pub fn tanf(x: f32) -> f32 { tan(x as f64) as f32 }
