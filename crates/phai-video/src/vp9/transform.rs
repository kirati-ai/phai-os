//! The inverse transforms (spec 8.7.1): DCT 4/8/16/32, ADST 4/8/16 and the Walsh-Hadamard
//! transform of lossless frames, in the integer steps the spec gives, so that every decoder makes
//! the same pixels. Products are taken in 64 bits and rounded back (Round2(x, 14)), so a broken
//! stream can make wrong pixels but never an overflow.

/// cos(k * pi / 64) * 16384, rounded (the spec's cos64 for k = 0..32).
pub const COSPI: [i64; 33] = [
    16384, 16364, 16305, 16207, 16069, 15893, 15679, 15426, 15137, 14811, 14449, 14053, 13623, 13160, 12665, 12140, 11585, 11003, 10394, 9760, 9102, 8423, 7723, 7005, 6270, 5520, 4756, 3981, 3196, 2404, 1606, 804, 0,
];
/// sin(k * pi / 9) * 16384 * 2 * sqrt(2) / 3, rounded (SINPI_k_9 for k = 1..4).
pub const SINPI: [i64; 5] = [0, 5283, 9929, 13377, 15212];

#[inline(always)]
fn rs(x: i64) -> i32 {
    ((x + (1 << 13)) >> 14) as i32
}

#[inline(always)]
fn c(k: usize) -> i64 {
    COSPI[k]
}

/// A butterfly: (a*cos(x) - b*cos(y), a*cos(y) + b*cos(x)) rounded, the spec's B() written with
/// the two angles it uses.
#[inline(always)]
fn rot(a: i32, b: i32, ca: usize, cb: usize) -> (i32, i32) {
    let (a, b) = (a as i64, b as i64);
    (rs(a * c(ca) - b * c(cb)), rs(a * c(cb) + b * c(ca)))
}

pub fn idct4(t: &mut [i32]) {
    let (i0, i1, i2, i3) = (t[0] as i64, t[1] as i64, t[2] as i64, t[3] as i64);
    let s0 = rs((i0 + i2) * c(16));
    let s1 = rs((i0 - i2) * c(16));
    let s2 = rs(i1 * c(24) - i3 * c(8));
    let s3 = rs(i1 * c(8) + i3 * c(24));
    t[0] = s0.wrapping_add(s3);
    t[1] = s1.wrapping_add(s2);
    t[2] = s1.wrapping_sub(s2);
    t[3] = s0.wrapping_sub(s3);
}

#[inline(always)]
fn add(a: i32, b: i32) -> i32 {
    a.wrapping_add(b)
}
#[inline(always)]
fn sub(a: i32, b: i32) -> i32 {
    a.wrapping_sub(b)
}
#[inline(always)]
fn half(a: i32, b: i32) -> (i32, i32) {
    // (b - a, a + b) times cos(pi/4)
    let (a, b) = (a as i64, b as i64);
    (rs((b - a) * c(16)), rs((a + b) * c(16)))
}

pub fn idct8(t: &mut [i32]) {
    let mut e = [t[0], t[2], t[4], t[6]];
    idct4(&mut e);
    let (s4, s7) = rot(t[1], t[7], 28, 4);
    let (s5, s6) = rot(t[5], t[3], 12, 20);
    let u4 = add(s4, s5);
    let u5 = sub(s4, s5);
    let u6 = sub(s7, s6);
    let u7 = add(s6, s7);
    let (v5, v6) = half(u5, u6);
    let o = [u4, v5, v6, u7];
    for i in 0..4 {
        t[i] = add(e[i], o[3 - i]);
        t[7 - i] = sub(e[i], o[3 - i]);
    }
}

pub fn idct16(t: &mut [i32]) {
    let mut e = [t[0], t[2], t[4], t[6], t[8], t[10], t[12], t[14]];
    idct8(&mut e);
    // the odd half: inputs 1, 3, ..., 15
    let (t8, t15) = rot(t[1], t[15], 30, 2);
    let (t9, t14) = rot(t[9], t[7], 14, 18);
    let (t10, t13) = rot(t[5], t[11], 22, 10);
    let (t11, t12) = rot(t[13], t[3], 6, 26);
    let u8 = add(t8, t9);
    let u9 = sub(t8, t9);
    let u10 = sub(t11, t10);
    let u11 = add(t10, t11);
    let u12 = add(t12, t13);
    let u13 = sub(t12, t13);
    let u14 = sub(t15, t14);
    let u15 = add(t14, t15);
    let (v9, v14) = rot(u14, u9, 24, 8); // (-u9*c8 + u14*c24, u9*c24 + u14*c8)
    let (p, q) = (u10 as i64, u13 as i64);
    let v10 = rs(-p * c(24) - q * c(8));
    let v13 = rs(-p * c(8) + q * c(24));
    let w8 = add(u8, u11);
    let w9 = add(v9, v10);
    let w10 = sub(v9, v10);
    let w11 = sub(u8, u11);
    let w12 = sub(u15, u12);
    let w13 = sub(v14, v13);
    let w14 = add(v13, v14);
    let w15 = add(u12, u15);
    let (x10, x13) = half(w10, w13);
    let (x11, x12) = half(w11, w12);
    let o = [w8, w9, x10, x11, x12, x13, w14, w15];
    for i in 0..8 {
        t[i] = add(e[i], o[7 - i]);
        t[15 - i] = sub(e[i], o[7 - i]);
    }
}

pub fn idct32(t: &mut [i32]) {
    let mut e = [0i32; 16];
    for i in 0..16 {
        e[i] = t[2 * i];
    }
    idct16(&mut e);
    let mut s = [0i32; 32];
    // stage 1
    let pairs = [(1, 31, 31, 1), (17, 15, 15, 17), (9, 23, 23, 9), (25, 7, 7, 25), (5, 27, 27, 5), (21, 11, 11, 21), (13, 19, 19, 13), (29, 3, 3, 29)];
    for (k, &(a, b, ca, cb)) in pairs.iter().enumerate() {
        let (x, y) = rot(t[a], t[b], ca, cb);
        s[16 + k] = x;
        s[31 - k] = y;
    }
    // stage 2
    let mut u = [0i32; 32];
    for k in (16..32).step_by(4) {
        u[k] = add(s[k], s[k + 1]);
        u[k + 1] = sub(s[k], s[k + 1]);
        u[k + 2] = sub(s[k + 3], s[k + 2]);
        u[k + 3] = add(s[k + 2], s[k + 3]);
    }
    // stage 3
    let mut v = u;
    let (a, b) = rot(u[30], u[17], 28, 4); // (-u17*c4 + u30*c28, u17*c28 + u30*c4)
    v[17] = a;
    v[30] = b;
    let (x, y) = (u[18] as i64, u[29] as i64);
    v[18] = rs(-x * c(28) - y * c(4));
    v[29] = rs(-x * c(4) + y * c(28));
    let (a, b) = rot(u[26], u[21], 12, 20); // (-u21*c20 + u26*c12, u21*c12 + u26*c20)
    v[21] = a;
    v[26] = b;
    let (x, y) = (u[22] as i64, u[25] as i64);
    v[22] = rs(-x * c(12) - y * c(20));
    v[25] = rs(-x * c(20) + y * c(12));
    // stage 4
    let mut w = v;
    w[16] = add(v[16], v[19]);
    w[17] = add(v[17], v[18]);
    w[18] = sub(v[17], v[18]);
    w[19] = sub(v[16], v[19]);
    w[20] = sub(v[23], v[20]);
    w[21] = sub(v[22], v[21]);
    w[22] = add(v[21], v[22]);
    w[23] = add(v[20], v[23]);
    w[24] = add(v[24], v[27]);
    w[25] = add(v[25], v[26]);
    w[26] = sub(v[25], v[26]);
    w[27] = sub(v[24], v[27]);
    w[28] = sub(v[31], v[28]);
    w[29] = sub(v[30], v[29]);
    w[30] = add(v[29], v[30]);
    w[31] = add(v[28], v[31]);
    // stage 5
    let mut x = w;
    for (lo, hi) in [(18, 29), (19, 28)] {
        let (p, q) = (w[lo] as i64, w[hi] as i64);
        x[lo] = rs(-p * c(8) + q * c(24));
        x[hi] = rs(p * c(24) + q * c(8));
    }
    for (lo, hi) in [(20, 27), (21, 26)] {
        let (p, q) = (w[lo] as i64, w[hi] as i64);
        x[lo] = rs(-p * c(24) - q * c(8));
        x[hi] = rs(-p * c(8) + q * c(24));
    }
    // stage 6
    let mut y = x;
    for i in 0..4 {
        y[16 + i] = add(x[16 + i], x[23 - i]);
        y[23 - i] = sub(x[16 + i], x[23 - i]);
        y[24 + i] = sub(x[31 - i], x[24 + i]);
        y[31 - i] = add(x[24 + i], x[31 - i]);
    }
    // stage 7
    let mut z = y;
    for (lo, hi) in [(20, 27), (21, 26), (22, 25), (23, 24)] {
        let (a, b) = half(y[lo], y[hi]);
        z[lo] = a;
        z[hi] = b;
    }
    for i in 0..16 {
        t[i] = add(e[i], z[31 - i]);
        t[31 - i] = sub(e[i], z[31 - i]);
    }
}

pub fn iadst4(t: &mut [i32]) {
    let (x0, x1, x2, x3) = (t[0] as i64, t[1] as i64, t[2] as i64, t[3] as i64);
    let s0 = SINPI[1] * x0 + SINPI[4] * x2 + SINPI[2] * x3;
    let s1 = SINPI[2] * x0 - SINPI[1] * x2 - SINPI[4] * x3;
    let s2 = SINPI[3] * (x0 - x2 + x3);
    let s3 = SINPI[3] * x1;
    t[0] = rs(s0 + s3);
    t[1] = rs(s1 + s3);
    t[2] = rs(s2);
    t[3] = rs(s0 + s1 - s3);
}

pub fn iadst8(t: &mut [i32]) {
    let x: [i64; 8] = [t[7] as i64, t[0] as i64, t[5] as i64, t[2] as i64, t[3] as i64, t[4] as i64, t[1] as i64, t[6] as i64];
    // stage 1
    let s0 = c(2) * x[0] + c(30) * x[1];
    let s1 = c(30) * x[0] - c(2) * x[1];
    let s2 = c(10) * x[2] + c(22) * x[3];
    let s3 = c(22) * x[2] - c(10) * x[3];
    let s4 = c(18) * x[4] + c(14) * x[5];
    let s5 = c(14) * x[4] - c(18) * x[5];
    let s6 = c(26) * x[6] + c(6) * x[7];
    let s7 = c(6) * x[6] - c(26) * x[7];
    let x0 = rs(s0 + s4) as i64;
    let x1 = rs(s1 + s5) as i64;
    let x2 = rs(s2 + s6) as i64;
    let x3 = rs(s3 + s7) as i64;
    let x4 = rs(s0 - s4) as i64;
    let x5 = rs(s1 - s5) as i64;
    let x6 = rs(s2 - s6) as i64;
    let x7 = rs(s3 - s7) as i64;
    // stage 2
    let s4 = c(8) * x4 + c(24) * x5;
    let s5 = c(24) * x4 - c(8) * x5;
    let s6 = -c(24) * x6 + c(8) * x7;
    let s7 = c(8) * x6 + c(24) * x7;
    let y0 = x0 + x2;
    let y1 = x1 + x3;
    let y2 = x0 - x2;
    let y3 = x1 - x3;
    let y4 = rs(s4 + s6) as i64;
    let y5 = rs(s5 + s7) as i64;
    let y6 = rs(s4 - s6) as i64;
    let y7 = rs(s5 - s7) as i64;
    // stage 3
    let z2 = rs(c(16) * (y2 + y3));
    let z3 = rs(c(16) * (y2 - y3));
    let z6 = rs(c(16) * (y6 + y7));
    let z7 = rs(c(16) * (y6 - y7));
    t[0] = y0 as i32;
    t[1] = (-y4) as i32;
    t[2] = z6;
    t[3] = z2.wrapping_neg();
    t[4] = z3;
    t[5] = z7.wrapping_neg();
    t[6] = y5 as i32;
    t[7] = (-y1) as i32;
}

pub fn iadst16(t: &mut [i32]) {
    let order = [15, 0, 13, 2, 11, 4, 9, 6, 7, 8, 5, 10, 3, 12, 1, 14];
    let mut x = [0i64; 16];
    for i in 0..16 {
        x[i] = t[order[i]] as i64;
    }
    // stage 1
    let pairs = [(1, 31), (5, 27), (9, 23), (13, 19), (17, 15), (21, 11), (25, 7), (29, 3)];
    let mut s = [0i64; 16];
    for (k, &(a, b)) in pairs.iter().enumerate() {
        s[2 * k] = x[2 * k] * c(a) + x[2 * k + 1] * c(b);
        s[2 * k + 1] = x[2 * k] * c(b) - x[2 * k + 1] * c(a);
    }
    for k in 0..8 {
        x[k] = rs(s[k] + s[k + 8]) as i64;
        x[k + 8] = rs(s[k] - s[k + 8]) as i64;
    }
    // stage 2
    let s8 = x[8] * c(4) + x[9] * c(28);
    let s9 = x[8] * c(28) - x[9] * c(4);
    let s10 = x[10] * c(20) + x[11] * c(12);
    let s11 = x[10] * c(12) - x[11] * c(20);
    let s12 = -x[12] * c(28) + x[13] * c(4);
    let s13 = x[12] * c(4) + x[13] * c(28);
    let s14 = -x[14] * c(12) + x[15] * c(20);
    let s15 = x[14] * c(20) + x[15] * c(12);
    let y = [
        x[0] + x[4],
        x[1] + x[5],
        x[2] + x[6],
        x[3] + x[7],
        x[0] - x[4],
        x[1] - x[5],
        x[2] - x[6],
        x[3] - x[7],
        rs(s8 + s12) as i64,
        rs(s9 + s13) as i64,
        rs(s10 + s14) as i64,
        rs(s11 + s15) as i64,
        rs(s8 - s12) as i64,
        rs(s9 - s13) as i64,
        rs(s10 - s14) as i64,
        rs(s11 - s15) as i64,
    ];
    // stage 3
    let s4 = y[4] * c(8) + y[5] * c(24);
    let s5 = y[4] * c(24) - y[5] * c(8);
    let s6 = -y[6] * c(24) + y[7] * c(8);
    let s7 = y[6] * c(8) + y[7] * c(24);
    let s12 = y[12] * c(8) + y[13] * c(24);
    let s13 = y[12] * c(24) - y[13] * c(8);
    let s14 = -y[14] * c(24) + y[15] * c(8);
    let s15 = y[14] * c(8) + y[15] * c(24);
    let z = [
        y[0] + y[2],
        y[1] + y[3],
        y[0] - y[2],
        y[1] - y[3],
        rs(s4 + s6) as i64,
        rs(s5 + s7) as i64,
        rs(s4 - s6) as i64,
        rs(s5 - s7) as i64,
        y[8] + y[10],
        y[9] + y[11],
        y[8] - y[10],
        y[9] - y[11],
        rs(s12 + s14) as i64,
        rs(s13 + s15) as i64,
        rs(s12 - s14) as i64,
        rs(s13 - s15) as i64,
    ];
    // stage 4
    let z2 = rs(-c(16) * (z[2] + z[3]));
    let z3 = rs(c(16) * (z[2] - z[3]));
    let z6 = rs(c(16) * (z[6] + z[7]));
    let z7 = rs(c(16) * (z[7] - z[6]));
    let z10 = rs(c(16) * (z[10] + z[11]));
    let z11 = rs(c(16) * (z[11] - z[10]));
    let z14 = rs(-c(16) * (z[14] + z[15]));
    let z15 = rs(c(16) * (z[14] - z[15]));
    t[0] = z[0] as i32;
    t[1] = (-z[8]) as i32;
    t[2] = z[12] as i32;
    t[3] = (-z[4]) as i32;
    t[4] = z6;
    t[5] = z14;
    t[6] = z10;
    t[7] = z2;
    t[8] = z3;
    t[9] = z11;
    t[10] = z15;
    t[11] = z7;
    t[12] = z[5] as i32;
    t[13] = (-z[13]) as i32;
    t[14] = z[9] as i32;
    t[15] = (-z[1]) as i32;
}

/// The Walsh-Hadamard transform of lossless frames (spec 8.7.1.10), `shift` 2 for rows, 0 for
/// columns.
pub fn iwht4(t: &mut [i32], shift: u32) {
    let mut a = t[0] >> shift;
    let mut c = t[1] >> shift;
    let mut d = t[2] >> shift;
    let mut b = t[3] >> shift;
    a = a.wrapping_add(c);
    d = d.wrapping_sub(b);
    let e = (a.wrapping_sub(d)) >> 1;
    b = e.wrapping_sub(b);
    c = e.wrapping_sub(c);
    a = a.wrapping_sub(b);
    d = d.wrapping_add(c);
    t[0] = a;
    t[1] = b;
    t[2] = c;
    t[3] = d;
}

pub const DCT_DCT: u8 = 0;
pub const ADST_DCT: u8 = 1;
pub const DCT_ADST: u8 = 2;
pub const ADST_ADST: u8 = 3;

fn one_d(t: &mut [i32], log2n: u32, adst: bool) {
    match (log2n, adst) {
        (2, false) => idct4(t),
        (2, true) => iadst4(t),
        (3, false) => idct8(t),
        (3, true) => iadst8(t),
        (4, false) => idct16(t),
        (4, true) => iadst16(t),
        _ => idct32(t),
    }
}

/// The 2D inverse transform (spec 8.7.2): `block` holds the n x n dequantized coefficients by
/// rows (n = 4 << tx_size) and receives the residual. `rows` is how many rows from the top may
/// hold anything but zero (the rest are skipped: zero in, zero out).
pub fn inverse_2d(block: &mut [i32], tx_size: usize, tx_type: u8, lossless: bool, rows: usize) {
    let log2n = 2 + tx_size as u32;
    let n = 1usize << log2n;
    let block = &mut block[..n * n];
    if lossless {
        for r in 0..4 {
            iwht4(&mut block[r * 4..r * 4 + 4], 2);
        }
        let mut col = [0i32; 4];
        for j in 0..4 {
            for i in 0..4 {
                col[i] = block[i * 4 + j];
            }
            iwht4(&mut col, 0);
            for i in 0..4 {
                block[i * 4 + j] = col[i];
            }
        }
        return;
    }
    let row_adst = tx_type == DCT_ADST || tx_type == ADST_ADST;
    let col_adst = tx_type == ADST_DCT || tx_type == ADST_ADST;
    for r in 0..rows.min(n) {
        let row = &mut block[r * n..r * n + n];
        if row.iter().any(|&v| v != 0) {
            one_d(row, log2n, row_adst);
        }
    }
    let shift = (log2n + 2).min(6);
    let round = 1i32 << (shift - 1);
    let mut col = [0i32; 32];
    for j in 0..n {
        for i in 0..n {
            col[i] = block[i * n + j];
        }
        one_d(&mut col[..n], log2n, col_adst);
        for i in 0..n {
            block[i * n + j] = col[i].wrapping_add(round) >> shift;
        }
    }
}
