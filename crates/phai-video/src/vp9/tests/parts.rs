//! Each part against a plain second version: the boolean decoder against the test encoder, the
//! transforms against the cosine and sine sums they stand for, the intra predictors against
//! blocks worked by hand, the 8-tap filters against a direct convolution, the loop filter against
//! edges worked by hand.

use super::super::bits::BoolDecoder;
use super::super::*;
use super::enc::BoolEncoder;

/// A small fixed random sequence (xorshift), so the tests are the same every run.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    pub fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + self.below((hi - lo + 1) as u64) as i64
    }
}

// ---- the boolean decoder ----

#[test]
fn the_bool_decoder_reads_what_the_encoder_wrote() {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    for round in 0..50 {
        let n = 1 + rng.below(3000) as usize;
        let items: Vec<(bool, u8)> = (0..n)
            .map(|_| {
                let p = 1 + rng.below(255) as u8;
                // bits that follow their probability, and some that go against it
                let bit = if rng.below(10) == 0 { rng.below(2) == 1 } else { (rng.below(256) as u8) >= p };
                (bit, p)
            })
            .collect();
        let mut e = BoolEncoder::new();
        for &(b, p) in &items {
            e.put(b, p);
        }
        let data = e.finish();
        let mut d = BoolDecoder::new(&data).expect("marker bit");
        for (i, &(b, p)) in items.iter().enumerate() {
            assert_eq!(d.read(p), b, "round {round}, bit {i} of {n}");
        }
        assert!(!d.past_end(), "round {round}: the padding was read past");
    }
}

#[test]
fn the_bool_decoder_reads_literals_and_trees() {
    let tree: [i8; 6] = [0, 2, -1, 4, -2, -3]; // 0 | (1 | (2 | 3))
    let probs = [200u8, 90, 30];
    let mut e = BoolEncoder::new();
    for v in 0..64u32 {
        e.literal(v * 37 % 1024, 10);
        e.tree(&tree, &probs, (v % 4) as usize);
    }
    let data = e.finish();
    let mut d = BoolDecoder::new(&data).unwrap();
    for v in 0..64u32 {
        assert_eq!(d.literal(10), v * 37 % 1024);
        assert_eq!(d.tree(&tree, &probs), (v % 4) as usize);
    }
}

#[test]
fn a_set_marker_bit_is_refused() {
    // the marker is the first bit at probability 128: a first byte of 0x80 or more sets it
    assert!(BoolDecoder::new(&[0xff, 0xff]).is_none());
    assert!(BoolDecoder::new(&[0x80]).is_none());
    assert!(BoolDecoder::new(&[0x7f]).is_some());
    assert!(BoolDecoder::new(&[]).is_none());
}

// ---- the transforms ----

/// The n-point inverse DCT the integer one stands for: x[i] = X0/sqrt2 + sum X[k] cos((2i+1)k pi/2n).
fn float_idct(input: &[f64]) -> Vec<f64> {
    let n = input.len();
    (0..n)
        .map(|i| {
            (0..n)
                .map(|k| {
                    let c = if k == 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 1.0 };
                    c * input[k] * (std::f64::consts::PI * ((2 * i + 1) * k) as f64 / (2 * n) as f64).cos()
                })
                .sum()
        })
        .collect()
}

/// The ADST the 8- and 16-point integer ones stand for: x[i] = sum X[k] sin((2i+1)(2k+1) pi/4n).
fn float_iadst(input: &[f64]) -> Vec<f64> {
    let n = input.len();
    (0..n)
        .map(|i| (0..n).map(|k| input[k] * (std::f64::consts::PI * ((2 * i + 1) * (2 * k + 1)) as f64 / (4 * n) as f64).sin()).sum())
        .collect()
}

/// The 4-point ADST (sinpi_k_9): x[i] = sum X[k] sin((i+1)(2k+1) pi / 9) * 2 sqrt2 / 3... with
/// the rows of the matrix as the spec's sinpi products give them.
fn float_iadst4(input: &[f64]) -> Vec<f64> {
    let s = |k: usize| (k as f64 * std::f64::consts::PI / 9.0).sin() * 2.0 * std::f64::consts::SQRT_2 / 3.0;
    let x = input;
    // the same sums the integer one takes, in exact arithmetic
    let s0 = s(1) * x[0] + s(4) * x[2] + s(2) * x[3];
    let s1 = s(2) * x[0] - s(1) * x[2] - s(4) * x[3];
    let s2 = s(3) * (x[0] - x[2] + x[3]);
    let s3 = s(3) * x[1];
    vec![s0 + s3, s1 + s3, s2, s0 + s1 - s3]
}

fn int_1d(input: &[i32], adst: bool) -> Vec<i32> {
    let mut t = input.to_vec();
    match (t.len(), adst) {
        (4, false) => transform::idct4(&mut t),
        (8, false) => transform::idct8(&mut t),
        (16, false) => transform::idct16(&mut t),
        (32, false) => transform::idct32(&mut t),
        (4, true) => transform::iadst4(&mut t),
        (8, true) => transform::iadst8(&mut t),
        (16, true) => transform::iadst16(&mut t),
        _ => unreachable!(),
    }
    t
}

#[test]
fn the_one_dimensional_transforms_follow_their_cosines_and_sines() {
    let mut rng = Rng(77);
    for &(n, adst) in &[(4, false), (8, false), (16, false), (32, false), (4, true), (8, true), (16, true)] {
        // rounding at each of log2(n) stages: allow one per stage and a little more
        let tol = 1.0 + (n as f64).log2();
        for case in 0..300 {
            let input: Vec<i32> = (0..n)
                .map(|k| match case % 3 {
                    0 => rng.range(-2000, 2000) as i32,
                    1 if k < 3 => rng.range(-30000, 30000) as i32,
                    1 => 0,
                    _ => rng.range(-100, 100) as i32,
                })
                .collect();
            let f: Vec<f64> = input.iter().map(|&v| v as f64).collect();
            let want = match (n, adst) {
                (4, true) => float_iadst4(&f),
                (_, true) => float_iadst(&f),
                _ => float_idct(&f),
            };
            let got = int_1d(&input, adst);
            for i in 0..n {
                assert!((got[i] as f64 - want[i]).abs() <= tol, "n {n} adst {adst} case {case} at {i}: {} vs {:.2} ({input:?})", got[i], want[i]);
            }
        }
    }
}

#[test]
fn a_lone_dc_gives_a_flat_block() {
    for tx in 0..4usize {
        let n = 4usize << tx;
        for dc in [-4000i32, -64, -1, 1, 7, 64, 1000, 4000] {
            let mut b = vec![0i32; n * n];
            b[0] = dc;
            transform::inverse_2d(&mut b, tx, transform::DCT_DCT, false, 1);
            // the 2D DC gain: cos(pi/4)^2 = 1/2 per pass pair, then the final shift
            let shift = (tx as u32 + 4).min(6);
            let row = ((dc as i64 * 11585 + 8192) >> 14) as i64;
            let col = (row * 11585 + 8192) >> 14;
            let want = ((col + (1 << (shift - 1))) >> shift) as i32;
            assert!(b.iter().all(|&v| v == want), "tx {tx} dc {dc}: {:?} vs {want}", &b[..n]);
        }
    }
}

#[test]
fn the_lossless_walsh_hadamard_round_trips() {
    // the steps of the inverse undone one by one (each is a lifting step, so exactly), columns
    // first, then rows, whose inputs the inverse shifts right by 2
    fn undo(o: [i32; 4]) -> [i32; 4] {
        let (a_out, b_out, c_out, d_out) = (o[0], o[1], o[2], o[3]);
        let a1 = a_out + b_out;
        let d1 = d_out - c_out;
        let e = (a1 - d1) >> 1;
        let b0 = e - b_out;
        let c0 = e - c_out;
        let a0 = a1 - c0;
        let d0 = d1 + b0;
        [a0, c0, d0, b0]
    }
    fn fwht(input: &[i32; 16]) -> [i32; 16] {
        let mut mid = [0i32; 16];
        for j in 0..4 {
            let col = undo([input[j], input[4 + j], input[8 + j], input[12 + j]]);
            for i in 0..4 {
                mid[i * 4 + j] = col[i];
            }
        }
        let mut out = [0i32; 16];
        for i in 0..4 {
            let row = undo([mid[i * 4], mid[i * 4 + 1], mid[i * 4 + 2], mid[i * 4 + 3]]);
            for j in 0..4 {
                out[i * 4 + j] = row[j] * 4;
            }
        }
        out
    }
    let mut rng = Rng(5);
    for _ in 0..500 {
        let block: [i32; 16] = std::array::from_fn(|_| rng.range(-255, 255) as i32);
        let coefs = fwht(&block);
        let mut b = coefs.to_vec();
        transform::inverse_2d(&mut b, 0, transform::DCT_DCT, true, 4);
        assert_eq!(&b[..], &block[..], "coefficients {coefs:?}");
    }
}

#[test]
fn the_2d_transform_skips_zero_rows_without_changing_anything() {
    let mut rng = Rng(9);
    for tx in 0..4usize {
        let n = 4usize << tx;
        for t in 0..4u8 {
            if tx == 3 && t != 0 {
                continue;
            }
            let rows = 1 + rng.below(n as u64) as usize;
            let mut b = vec![0i32; n * n];
            for r in 0..rows {
                for c in 0..n {
                    b[r * n + c] = rng.range(-300, 300) as i32;
                }
            }
            let mut all = b.clone();
            transform::inverse_2d(&mut b, tx, t, false, rows);
            transform::inverse_2d(&mut all, tx, t, false, n);
            assert_eq!(b, all, "tx {tx} type {t} rows {rows}");
        }
    }
}

// ---- intra prediction ----

/// A 16x16 plane with a known edge around a 4x4 block at (4, 4): the row above is 10, 20, ... and
/// the column to the left 200, 190, ...; the corner 100.
fn edge_plane() -> Vec<u16> {
    let mut p = vec![0u16; 16 * 16];
    for i in 0..8 {
        p[3 * 16 + 4 + i] = 10 * (i as u16 + 1); // above: 10..80 (above right included)
    }
    for i in 0..4 {
        p[(4 + i) * 16 + 3] = 200 - 10 * i as u16; // left: 200, 190, 180, 170
    }
    p[3 * 16 + 3] = 100;
    p
}

fn predict4(mode: u8, have_left: bool, have_above: bool, have_right: bool) -> [[u16; 4]; 4] {
    let mut p = edge_plane();
    let e = intra::Edge { x: 4, y: 4, log2: 2, have_left, have_above, have_right, max_x: 15, max_y: 15, bit_depth: 8 };
    intra::predict(&mut p, 16, &e, mode);
    std::array::from_fn(|r| std::array::from_fn(|c| p[(4 + r) * 16 + 4 + c]))
}

#[test]
fn intra_predictors_match_blocks_worked_by_hand() {
    // above A..H = 10..80, left I..L = 200, 190, 180, 170, corner X = 100
    assert_eq!(predict4(intra::V_PRED, true, true, true), [[10, 20, 30, 40]; 4]);
    assert_eq!(predict4(intra::H_PRED, true, true, true), [[200; 4], [190; 4], [180; 4], [170; 4]]);
    // DC: (10+20+30+40 + 200+190+180+170 + 4) >> 3 = 844 >> 3 = 105
    assert_eq!(predict4(intra::DC_PRED, true, true, true), [[105; 4]; 4]);
    // DC from above only: (100 + 2) >> 2 = 25; from the left only: (740 + 2) >> 2 = 185
    assert_eq!(predict4(intra::DC_PRED, false, true, true), [[25; 4]; 4]);
    assert_eq!(predict4(intra::DC_PRED, true, false, true), [[185; 4]; 4]);
    assert_eq!(predict4(intra::DC_PRED, false, false, true), [[128; 4]; 4]);
    // TM: left + above - corner, clipped
    assert_eq!(
        predict4(intra::TM_PRED, true, true, true),
        [[110, 120, 130, 140], [100, 110, 120, 130], [90, 100, 110, 120], [80, 90, 100, 110]]
    );
    // D45 with the above right: avg3 along the diagonals, the last H
    assert_eq!(
        predict4(intra::D45_PRED, true, true, true),
        [[20, 30, 40, 50], [30, 40, 50, 60], [40, 50, 60, 70], [50, 60, 70, 80]]
    );
    // without the above right, E..H repeat D (40): avg3(30,40,40) = 38, then 40
    assert_eq!(
        predict4(intra::D45_PRED, true, true, false),
        [[20, 30, 38, 40], [30, 38, 40, 40], [38, 40, 40, 40], [40, 40, 40, 40]]
    );
    // D63: even rows avg2, odd rows avg3, each pair of rows one step right
    assert_eq!(
        predict4(intra::D63_PRED, true, true, true),
        [[15, 25, 35, 45], [20, 30, 40, 50], [25, 35, 45, 55], [30, 40, 50, 60]]
    );
    // D207 from the left only: I..L = 200, 190, 180, 170
    // row 0: avg2(I,J)=195, avg3(I,J,K)=190, avg2(J,K)=185, avg3(J,K,L)=180
    // row 1: 185, 180, avg2(K,L)=175, avg3(K,L,L)=173
    // row 2: 175, 173, L, L; row 3: L
    assert_eq!(
        predict4(intra::D207_PRED, true, true, true),
        [[195, 190, 185, 180], [185, 180, 175, 173], [175, 173, 170, 170], [170, 170, 170, 170]]
    );
    // D135: down-right diagonals from the corner
    // [0][0] = avg3(I, X, A) = (200 + 200 + 10 + 2) >> 2 = 103
    // [0][1] = avg3(X, A, B) = (100 + 20 + 20 + 2) >> 2 = 35, [0][2] = avg3(A,B,C) = 20, [0][3] = 30
    // [1][0] = avg3(X, I, J) = (100 + 400 + 190 + 2) >> 2 = 173, [2][0] = avg3(I,J,K) = 190, [3][0] = 180
    assert_eq!(
        predict4(intra::D135_PRED, true, true, true),
        [[103, 35, 20, 30], [173, 103, 35, 20], [190, 173, 103, 35], [180, 190, 173, 103]]
    );
    // D117: row 0 avg2(X..), row 1 avg3, then down two and right one
    // [0] = avg2(X,A)=55, avg2(A,B)=15, 25, 35; [1][0] = avg3(I,X,A) = 103, [1][1..] = avg3(X,A,B)=35, 20, 30
    // [2][0] = avg3(X,I,J) = 173, [3][0] = avg3(I,J,K) = 190
    assert_eq!(
        predict4(intra::D117_PRED, true, true, true),
        [[55, 15, 25, 35], [103, 35, 20, 30], [173, 55, 15, 25], [190, 103, 35, 20]]
    );
    // D153: [0][0] = avg2(I, X) = 150, [r][0] = avg2(left r-1, r): 195, 185, 175
    // [0][1] = avg3(I, X, A) = 103, [1][1] = avg3(X, I, J) = 173, [2][1] = avg3(I,J,K)=190, [3][1] = 180
    // [0][2] = avg3(X, A, B) = 35, [0][3] = avg3(A, B, C) = 20
    assert_eq!(
        predict4(intra::D153_PRED, true, true, true),
        [[150, 103, 35, 20], [195, 173, 150, 103], [185, 190, 195, 173], [175, 180, 185, 190]]
    );
}

#[test]
fn intra_edges_without_neighbours_take_the_fixed_values() {
    // no above: the row is 127 (V), no left: the column 129 (H)
    assert_eq!(predict4(intra::V_PRED, true, false, true), [[127; 4]; 4]);
    assert_eq!(predict4(intra::H_PRED, false, true, true), [[129; 4]; 4]);
    // TM with neither: 129 + 127 - 127
    assert_eq!(predict4(intra::TM_PRED, false, false, true), [[129; 4]; 4]);
    // with the above row but not the left, the corner is 129 too: TM = 129 + above - 129
    assert_eq!(predict4(intra::TM_PRED, false, true, true), [[10, 20, 30, 40]; 4]);
}

#[test]
fn intra_edges_stop_at_the_last_decoded_column_and_row() {
    // a block whose above right lies past max_x reads the last column again
    let mut p = edge_plane();
    let e = intra::Edge { x: 4, y: 4, log2: 2, have_left: true, have_above: true, have_right: true, max_x: 9, max_y: 15, bit_depth: 8 };
    intra::predict(&mut p, 16, &e, intra::D45_PRED);
    // above = 10, 20, 30, 40, 50, 60, 60, 60 (x 10 and 11 are past max_x 9)
    assert_eq!(&p[4 * 16 + 4..4 * 16 + 8], &[20, 30, 40, 50]);
    assert_eq!(&p[7 * 16 + 4..7 * 16 + 8], &[50, 58, 60, 60]);
    // the left column past max_y repeats the last row's sample
    let mut p = edge_plane();
    let e = intra::Edge { x: 4, y: 4, log2: 2, have_left: true, have_above: true, have_right: true, max_x: 15, max_y: 5, bit_depth: 8 };
    intra::predict(&mut p, 16, &e, intra::H_PRED);
    let col: Vec<u16> = (0..4).map(|r| p[(4 + r) * 16 + 4]).collect();
    assert_eq!(col, [200, 190, 190, 190]);
}

#[test]
fn intra_prediction_works_at_ten_and_twelve_bits() {
    for bd in [10u8, 12] {
        let mut p = vec![0u16; 16 * 16];
        let e = intra::Edge { x: 4, y: 4, log2: 2, have_left: false, have_above: false, have_right: false, max_x: 15, max_y: 15, bit_depth: bd };
        intra::predict(&mut p, 16, &e, intra::DC_PRED);
        assert_eq!(p[4 * 16 + 4], 1 << (bd - 1));
        intra::predict(&mut p, 16, &e, intra::V_PRED);
        assert_eq!(p[4 * 16 + 4], (1 << (bd - 1)) - 1);
        // TM clips at the top of the range
        let mut p = vec![(1u16 << bd) - 1; 16 * 16];
        p[3 * 16 + 3] = 0;
        let e = intra::Edge { have_left: true, have_above: true, ..e };
        intra::predict(&mut p, 16, &e, intra::TM_PRED);
        assert_eq!(p[4 * 16 + 4], (1 << bd) - 1);
    }
}

// ---- inter prediction ----

/// The prediction the spec describes, sample by sample: the reference read with its edges
/// repeated, the horizontal filter rounded and clipped, then the vertical one.
pub fn direct_predict(r: &inter::RefPlane, w: usize, h: usize, p: inter::Pos, filter: usize, bd: u8) -> Vec<u16> {
    let max = (1i64 << bd) - 1;
    let at = |x: i64, y: i64| r.data[y.clamp(0, r.height as i64 - 1) as usize * r.stride + x.clamp(0, r.width as i64 - 1) as usize] as i64;
    let k = &inter::FILTERS[filter];
    let mut out = vec![0u16; w * h];
    for yy in 0..h {
        let py = p.y + yy as i64 * p.step_y;
        let ky = &k[(py & 15) as usize];
        for xx in 0..w {
            let px = p.x + xx as i64 * p.step_x;
            let kx = &k[(px & 15) as usize];
            let mut sum = 0i64;
            for (i, &cy) in ky.iter().enumerate() {
                let y = (py >> 4) - 3 + i as i64;
                let mut hs = 0i64;
                for (j, &cx) in kx.iter().enumerate() {
                    hs += cx as i64 * at((px >> 4) - 3 + j as i64, y);
                }
                let hv = ((hs + 64) >> 7).clamp(0, max);
                sum += cy as i64 * hv;
            }
            out[yy * w + xx] = ((sum + 64) >> 7).clamp(0, max) as u16;
        }
    }
    out
}

#[test]
fn the_filters_sum_to_128_and_whole_positions_copy() {
    for (f, set) in inter::FILTERS.iter().enumerate() {
        for (i, k) in set.iter().enumerate() {
            assert_eq!(k.iter().sum::<i32>(), 128, "filter {f} position {i}");
        }
        assert_eq!(set[0], [0, 0, 0, 128, 0, 0, 0, 0], "filter {f}");
    }
}

#[test]
fn the_8_tap_prediction_matches_a_direct_convolution() {
    let mut rng = Rng(31337);
    for bd in [8u8, 10, 12] {
        let (w0, h0) = (37usize, 29usize);
        let data: Vec<u16> = (0..w0 * h0).map(|_| rng.below(1 << bd) as u16).collect();
        let r = inter::RefPlane { data: &data, stride: w0, width: w0, height: h0 };
        let mut scratch = inter::Scratch::default();
        for case in 0..400 {
            let w = [4usize, 8, 16, 32, 64][rng.below(5) as usize];
            let h = [4usize, 8, 16, 32, 64][rng.below(5) as usize];
            // inside, across the edges and far outside
            let x = rng.range(-80 * 16, 100 * 16);
            let y = rng.range(-80 * 16, 100 * 16);
            let scaled = case % 4 == 3;
            let step_x = if scaled { rng.range(8, 32) } else { 16 };
            let step_y = if scaled { rng.range(8, 32) } else { 16 };
            let p = inter::Pos { x, y, step_x, step_y };
            let filter = rng.below(4) as usize;
            let want = direct_predict(&r, w, h, p, filter, bd);
            let mut got = vec![0u16; w * h];
            inter::predict(&mut got, w, w, h, &r, p, filter, bd, false, &mut scratch);
            assert_eq!(got, want, "bd {bd} case {case}: {w}x{h} at {p:?} filter {filter}");
            // compound: the second prediction averaged with the first
            let mut both = want.clone();
            inter::predict(&mut both, w, w, h, &r, p, (filter + 1) % 4, bd, true, &mut scratch);
            let other = direct_predict(&r, w, h, p, (filter + 1) % 4, bd);
            let avg: Vec<u16> = want.iter().zip(&other).map(|(&a, &b)| ((a as u32 + b as u32 + 1) >> 1) as u16).collect();
            assert_eq!(both, avg, "bd {bd} case {case}: compound");
        }
    }
}

// ---- the loop filter ----

/// One line across an edge, p7..p0 then q0..q7, filtered at the given size and level.
fn filter_line(line: [u16; 16], size: u8, level: u8, sharpness: u8, bd: u8) -> [u16; 16] {
    let mut s = line.to_vec();
    loopfilter::filter_at(&mut s, 8, 1, size, loopfilter::limits(level, sharpness, bd), bd);
    s.try_into().unwrap()
}

#[test]
fn the_loop_filter_leaves_a_real_edge_alone() {
    // a step of 100 is a picture's edge, not a block's: the mask (2|p0-q0| + |p1-q1|/2 > blimit) keeps it
    let line = [50, 50, 50, 50, 50, 50, 50, 50, 150, 150, 150, 150, 150, 150, 150, 150];
    for size in [4, 8, 16] {
        assert_eq!(filter_line(line, size, 32, 0, 8), line);
    }
}

#[test]
fn the_loop_filter_smooths_a_small_step_by_hand() {
    // a flat step of 1 on each side of the edge: flat and flat2 hold, so the 16-wide filter runs
    let line = [10, 10, 10, 10, 10, 10, 10, 10, 11, 11, 11, 11, 11, 11, 11, 11];
    let out = filter_line(line, 16, 10, 0, 8);
    // op6 = (p7*7 + p6*2 + p5 + p4 + p3 + p2 + p1 + p0 + q0 + 8) >> 4 = (70+20+50+11+8)>>4 = 159>>4 = 9?
    // all p are 10, so op6 = (10*15 + 11 + 8) >> 4 = 169 >> 4 = 10; op0 = (p7 + p6..p0 + p0 + q0..q6 + 8) >> 4
    //   = (10*8 + 10 + 11*7 + 8) >> 4 = 175 >> 4 = 10; oq0 = (p6..p0 + q0 + q0..q7 + 8) >> 4 = (70 + 11*9 + 8) >> 4 = 177 >> 4 = 11
    assert_eq!(out, line);
    // a step of 4 is not flat (|q1 - q0| etc. are 0 but |p0 - q0| does not count): flat needs the
    // sides alone, so a 4 step on flat sides is smoothed by the 15-tap filter
    let line = [20, 20, 20, 20, 20, 20, 20, 20, 24, 24, 24, 24, 24, 24, 24, 24];
    let out = filter_line(line, 16, 10, 0, 8);
    // op k (k = 0..6 from the edge) takes 7 - k samples of q into the 16: 20 + 4 * (8 - k... worked:
    // op6: (20*15 + 24 + 8) >> 4 = 332 >> 4 = 20; op5: (20*14 + 24*2 + 8) >> 4 = 336 >> 4 = 21
    // op4: (20*13 + 24*3 + 8)>>4 = 340>>4 = 21; op3: 344>>4 = 21; op2: 348>>4 = 21; op1: 352>>4 = 22; op0: 356>>4 = 22
    // oq0: (20*7 + 24*9 + 8)>>4 = 364>>4 = 22; oq1: 368>>4 = 23; oq2: 372>>4 = 23; oq3: 376>>4 = 23;
    // oq4: 380>>4 = 23; oq5: 384>>4 = 24; oq6: 388>>4 = 24
    assert_eq!(out, [20, 20, 21, 21, 21, 21, 22, 22, 22, 23, 23, 23, 23, 24, 24, 24]);
    // the same step at size 8: the 7-tap filter on p2..q2
    // op2 = (p3*3 + 2*p2 + p1 + p0 + q0 + 4) >> 3 = (60+40+20+20+24+4)>>3 = 168>>3 = 21
    // op1 = (p3*2 + p2 + 2*p1 + p0 + q0 + q1 + 4)>>3 = (40+20+40+20+24+24+4)>>3 = 172>>3 = 21
    // op0 = (p3 + p2 + p1 + 2*p0 + q0 + q1 + q2 + 4)>>3 = (60 + 40 + 72 + 4)>>3 = 176>>3 = 22
    // oq0 = (p2+p1+p0 + 2*q0 + q1+q2+q3 + 4)>>3 = (60 + 48 + 72 + 4)>>3 = 184>>3 = 23
    // oq1 = (p1+p0+q0 + 2*q1 + q2 + 2*q3 + 4)>>3 = (40 + 24 + 48 + 24 + 48 + 4)>>3 = 188>>3 = 23
    // oq2 = (p0 + q0 + q1 + 2*q2 + 3*q3 + 4)>>3 = (20 + 48 + 48 + 72 + 4)>>3 = 192>>3 = 24
    let out = filter_line(line, 8, 10, 0, 8);
    assert_eq!(out, [20, 20, 20, 20, 20, 21, 21, 22, 23, 23, 24, 24, 24, 24, 24, 24]);
}

#[test]
fn the_4_tap_filter_by_hand() {
    // not flat (p1 - p0 = 3 > 1): the 4-tap filter. level 10: limit 10, blimit 2*12+10 = 34, thresh 0
    let line = [30, 30, 30, 30, 30, 33, 36, 39, 49, 52, 55, 58, 58, 58, 58, 58];
    let out = filter_line(line, 4, 10, 0, 8);
    // ps1 = 36-128 = -92, ps0 = -89, qs0 = -79, qs1 = -76; hev: |p1-p0| = 3 > 0, so hev
    // f = clamp(ps1 - qs1) = -16; f = clamp(-16 + 3*(qs0 - ps0)) = -16 + 30 = 14
    // f1 = (14 + 4) >> 3 = 2, f2 = (14 + 3) >> 3 = 2; q0 = -79 - 2 = -81 -> 47; p0 = -89 + 2 = -87 -> 41
    // with hev, p1 and q1 stay
    let mut want = line;
    want[7] = 41;
    want[8] = 47;
    assert_eq!(out, want);
    // level 20 raises thresh to 1: still hev (3 > 1). Level 63 at sharpness 0: thresh 3, not hev,
    // and p1/q1 move by (f1 + 1) >> 1 = 1
    let out = filter_line(line, 4, 63, 0, 8);
    let mut want = line;
    want[7] = 41;
    want[8] = 47;
    want[6] = 37;
    want[9] = 51;
    // without hev f has no outer taps: f = 3*(qs0 - ps0) = 30, f1 = 34>>3 = 4, f2 = 33>>3 = 4
    let f = 30;
    let f1 = (f + 4) >> 3;
    let f2 = (f + 3) >> 3;
    want[8] = (49 - f1) as u16;
    want[7] = (39 + f2) as u16;
    let g = (f1 + 1) >> 1;
    want[9] = (52 - g) as u16;
    want[6] = (36 + g) as u16;
    assert_eq!(out, want);
}

#[test]
fn the_loop_filter_limits_follow_level_and_sharpness() {
    let l = loopfilter::limits(32, 0, 8);
    assert_eq!((l.limit, l.blimit, l.thresh), (32, 2 * 34 + 32, 2));
    let l = loopfilter::limits(32, 3, 8); // limit = 32 >> 1 = 16, at most 9 - 3 = 6
    assert_eq!((l.limit, l.blimit, l.thresh), (6, 2 * 34 + 6, 2));
    let l = loopfilter::limits(32, 6, 8); // 32 >> 2 = 8, at most 3
    assert_eq!((l.limit, l.blimit, l.thresh), (3, 2 * 34 + 3, 2));
    let l = loopfilter::limits(1, 7, 8); // at least 1
    assert_eq!(l.limit, 1);
    let l = loopfilter::limits(32, 0, 10); // ten bits: everything times 4
    assert_eq!((l.limit, l.blimit, l.thresh), (128, 400, 8));
}

#[test]
fn quantizers_at_their_ends() {
    // the tables' first and last entries, and the clamp of qindex + delta
    assert_eq!(quant::dc_q(8, 0, 0), 4);
    assert_eq!(quant::ac_q(8, 0, 0), 4);
    assert_eq!(quant::dc_q(8, 255, 0), 1336);
    assert_eq!(quant::ac_q(8, 255, 0), 1828);
    assert_eq!(quant::dc_q(8, 250, 15), 1336);
    assert_eq!(quant::ac_q(8, 3, -15), 4);
    assert_eq!(quant::dc_q(10, 0, 0), 4);
    assert_eq!(quant::ac_q(10, 255, 0), 7312);
    assert_eq!(quant::dc_q(12, 255, 0), 21387);
    assert_eq!(quant::ac_q(12, 255, 0), 29247);
    for bd in [8u8, 10, 12] {
        for q in 1..256 {
            assert!(quant::dc_q(bd, q, 0) >= quant::dc_q(bd, q - 1, 0));
            assert!(quant::ac_q(bd, q, 0) >= quant::ac_q(bd, q - 1, 0));
        }
    }
}

/// The speed of the 8-tap prediction alone: `cargo test --release -p phai-video -- --ignored
/// inter_speed --nocapture`.
#[test]
#[ignore]
fn inter_speed() {
    let (w0, h0) = (1920usize, 1088usize);
    let mut rng = Rng(7);
    let data: Vec<u16> = (0..w0 * h0).map(|_| rng.below(256) as u16).collect();
    let r = inter::RefPlane { data: &data, stride: w0, width: w0, height: h0 };
    let mut scratch = inter::Scratch::default();
    let mut dst = vec![0u16; w0 * h0];
    for (fx, fy) in [(0, 0), (0, 0), (5, 0), (0, 5), (5, 5), (5, 0)] {
        let t = std::time::Instant::now();
        for _ in 0..20 {
        for by in 0..16usize {
            for bx in 0..28usize {
                let p = inter::Pos { x: ((bx as i64 * 64 + 100) << 4) + fx, y: ((by as i64 * 64 + 20) << 4) + fy, step_x: 16, step_y: 16 };
                inter::predict(&mut dst[by * 64 * w0 + bx * 64..], w0, 64, 64, &r, p, 0, 8, false, &mut scratch);
            }
        }
        }
        let s = t.elapsed().as_secs_f64();
        eprintln!("fraction ({fx},{fy}): {:.2} ns a sample", s * 1e9 / (20.0 * 16.0 * 28.0 * 4096.0));
    }
}
