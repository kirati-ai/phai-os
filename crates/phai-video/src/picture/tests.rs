//! picture.rs against published colour bars, its own rules (range, depth, subsampling, siting,
//! threads, strides), random sizes, HDR, and Windows' own films looked at as PNG
//! (`PHAI_PICTURE_DUMP=DIR` writes them there).

use super::*;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

/// Owned planes for tests.
#[derive(Clone)]
struct Pic {
    w: usize,
    h: usize,
    depth: u8,
    sub_x: bool,
    sub_y: bool,
    matrix: Matrix,
    full: bool,
    transfer: Transfer,
    siting: Siting,
    peak: u32,
    p: [Vec<u16>; 3],
}

impl Pic {
    fn cw(&self) -> usize {
        if self.sub_x { self.w.div_ceil(2) } else { self.w }
    }
    fn ch(&self) -> usize {
        if self.sub_y { self.h.div_ceil(2) } else { self.h }
    }
    fn flat(w: usize, h: usize, sub_x: bool, sub_y: bool, depth: u8, yuv: [u16; 3]) -> Pic {
        let mut p = Pic { w, h, depth, sub_x, sub_y, matrix: Matrix::Bt709, full: false, transfer: Transfer::Sdr, siting: Siting::COSITED, peak: 0, p: Default::default() };
        let (cw, ch) = (p.cw(), p.ch());
        p.p = [vec![yuv[0]; w * h], vec![yuv[1]; cw * ch], vec![yuv[2]; cw * ch]];
        p
    }
    fn random(w: usize, h: usize, sub_x: bool, sub_y: bool, depth: u8, rng: &mut Rng) -> Pic {
        let mut p = Pic::flat(w, h, sub_x, sub_y, depth, [0; 3]);
        for plane in p.p.iter_mut() {
            for v in plane.iter_mut() {
                *v = rng.below(1 << depth) as u16;
            }
        }
        p
    }
    fn planes(&self) -> Planes<'_> {
        Planes {
            w: self.w,
            h: self.h,
            display_w: self.w,
            display_h: self.h,
            depth: self.depth,
            sub_x: self.sub_x,
            sub_y: self.sub_y,
            matrix: self.matrix,
            full_range: self.full,
            transfer: self.transfer,
            siting: self.siting,
            peak_nits: self.peak,
            y: &self.p[0],
            u: &self.p[1],
            v: &self.p[2],
            y_stride: self.w,
            c_stride: self.cw(),
        }
    }
    fn draw(&self, ow: usize, oh: usize, threads: usize) -> Vec<u32> {
        let mut out = vec![0u32; ow * oh];
        draw(&self.planes(), &mut out, ow, oh, ow, threads);
        out
    }
}

fn rgb(p: u32) -> [i32; 3] {
    [(p >> 16 & 255) as i32, (p >> 8 & 255) as i32, (p & 255) as i32]
}

fn near(p: u32, want: [i32; 3], tol: i32, what: &str) {
    let got = rgb(p);
    assert_eq!(p >> 24, 0xFF, "{what}: not opaque");
    for c in 0..3 {
        assert!((got[c] - want[c]).abs() <= tol, "{what}: got {got:?}, want {want:?}");
    }
}

/// The average colour of a picture (for dithered flat areas).
fn mean(px: &[u32]) -> [f64; 3] {
    let mut s = [0.0; 3];
    for &p in px {
        let c = rgb(p);
        for k in 0..3 {
            s[k] += c[k] as f64;
        }
    }
    s.map(|v| v / px.len() as f64)
}

/// 75% colour bars, 8-bit limited range, as the standards' tables give them (BT.709: SMPTE RP
/// 219's; BT.601: worked from Kr/Kb and rounded, as every 601 bar table has them). 75% is
/// 191.25 of 255.
#[test]
fn colour_bars_bt709_and_bt601() {
    let bars709 = [
        ("white", [180, 128, 128], [191, 191, 191]),
        ("yellow", [168, 44, 136], [191, 191, 0]),
        ("cyan", [145, 147, 44], [0, 191, 191]),
        ("green", [133, 63, 52], [0, 191, 0]),
        ("magenta", [63, 193, 204], [191, 0, 191]),
        ("red", [51, 109, 212], [191, 0, 0]),
        ("blue", [28, 212, 120], [0, 0, 191]),
        ("black", [16, 128, 128], [0, 0, 0]),
    ];
    let bars601 = [
        ("white", [180, 128, 128], [191, 191, 191]),
        ("yellow", [162, 44, 142], [191, 191, 0]),
        ("cyan", [131, 156, 44], [0, 191, 191]),
        ("green", [112, 72, 58], [0, 191, 0]),
        ("magenta", [84, 184, 198], [191, 0, 191]),
        ("red", [65, 100, 212], [191, 0, 0]),
        ("blue", [35, 212, 114], [0, 0, 191]),
        ("black", [16, 128, 128], [0, 0, 0]),
    ];
    for (matrix, bars) in [(Matrix::Bt709, bars709), (Matrix::Bt601, bars601)] {
        for (name, yuv, want) in bars {
            let mut p = Pic::flat(8, 8, true, true, 8, yuv);
            p.matrix = matrix;
            let out = p.draw(8, 8, 1);
            let m = mean(&out);
            for c in 0..3 {
                assert!((m[c] - want[c] as f64).abs() <= 1.6, "{matrix:?} {name}: mean {m:?}, want {want:?}");
            }
            for &px in &out {
                near(px, want, 2, &format!("{matrix:?} {name}"));
            }
        }
    }
}

/// Encodes R'G'B' (0-1) to Y'CbCr samples by the standard's equations (the reverse of what is tested).
fn encode(rgb: [f64; 3], kr: f64, kb: f64, depth: u32, full: bool) -> [u16; 3] {
    let kg = 1.0 - kr - kb;
    let y = kr * rgb[0] + kg * rgb[1] + kb * rgb[2];
    let cb = (rgb[2] - y) / (2.0 * (1.0 - kb));
    let cr = (rgb[0] - y) / (2.0 * (1.0 - kr));
    let n = (1u32 << depth) as f64;
    let q = (1u32 << (depth - 8)) as f64;
    let (ys, cs) = if full { ([y * (n - 1.0)], [cb * (n - 1.0) + n / 2.0, cr * (n - 1.0) + n / 2.0]) } else { ([16.0 * q + 219.0 * q * y], [128.0 * q + 224.0 * q * cb, 128.0 * q + 224.0 * q * cr]) };
    [ys[0].round() as u16, cs[0].round().clamp(0.0, n - 1.0) as u16, cs[1].round().clamp(0.0, n - 1.0) as u16]
}

#[test]
fn every_matrix_range_and_depth_comes_back() {
    let mut rng = Rng(77);
    for (matrix, (kr, kb)) in [(Matrix::Bt601, (0.299, 0.114)), (Matrix::Bt709, (0.2126, 0.0722)), (Matrix::Smpte240, (0.212, 0.087))] {
        for depth in [8u8, 10, 12] {
            for full in [false, true] {
                for _ in 0..40 {
                    let c = [0, 1, 2].map(|_| rng.below(256) as f64 / 255.0);
                    let mut p = Pic::flat(4, 4, false, false, depth, encode(c, kr, kb, depth as u32, full));
                    p.matrix = matrix;
                    p.full = full;
                    let m = mean(&p.draw(4, 4, 1));
                    for k in 0..3 {
                        assert!((m[k] - c[k] * 255.0).abs() <= 1.5, "{matrix:?} {depth} bits full {full}: {c:?} -> {m:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn limited_and_full_range_ends() {
    for depth in [8u8, 10, 12] {
        let q = 1u16 << (depth - 8);
        let top = (1u16 << depth) - 1;
        for (full, black, white) in [(false, 16 * q, 235 * q), (true, 0, top)] {
            let mut p = Pic::flat(2, 2, false, false, depth, [black, 128 * q, 128 * q]);
            p.full = full;
            if full {
                p.p[1].fill(1 << (depth - 1));
                p.p[2].fill(1 << (depth - 1));
            }
            for &px in &p.draw(2, 2, 1) {
                near(px, [0, 0, 0], 0, "black");
            }
            p.p[0].fill(white);
            for &px in &p.draw(2, 2, 1) {
                near(px, [255, 255, 255], 0, "white");
            }
            // beyond the range is clipped, not wrapped
            p.p[0].fill(top);
            for &px in &p.draw(2, 2, 1) {
                near(px, [255, 255, 255], 0, "above white");
            }
            p.p[0].fill(0);
            for &px in &p.draw(2, 2, 1) {
                near(px, [0, 0, 0], 0, "below black");
            }
            // Cr at its top with Y at black: red as far as it goes, green below nothing
            p.p[2].fill(top);
            for &px in &p.draw(2, 2, 1) {
                let c = rgb(px);
                assert!(c[0] > 100 && c[1] == 0, "{depth} bits full {full}: {c:?}");
            }
        }
    }
    // limited range 8-bit mid grey: (126 - 16) / 219 * 255 = 128.08
    let p = Pic::flat(4, 4, false, false, 8, [126, 128, 128]);
    let m = mean(&p.draw(4, 4, 1));
    assert!((m[0] - 128.08).abs() < 0.2, "{m:?}");
}

#[test]
fn ten_bits_of_eight_bit_values_give_the_same_picture() {
    let mut rng = Rng(5);
    for (sx, sy) in [(true, true), (false, false), (true, false)] {
        let p8 = Pic::random(37, 23, sx, sy, 8, &mut rng);
        for depth in [10u8, 12] {
            let mut p = p8.clone();
            p.depth = depth;
            for plane in p.p.iter_mut() {
                for v in plane.iter_mut() {
                    *v <<= depth - 8;
                }
            }
            for (ow, oh) in [(37, 23), (50, 31), (20, 10), (5, 3), (300, 7)] {
                assert_eq!(p8.draw(ow, oh, 1), p.draw(ow, oh, 3), "{depth} bits {ow}x{oh} {sx} {sy}");
            }
        }
    }
}

/// A gradient of 10-bit values in a flat area keeps its fraction on average (dither, no bands).
#[test]
fn ten_bit_steps_between_eight_bit_ones_are_kept_on_average() {
    for y10 in 256..272u16 {
        let p = Pic::flat(16, 16, true, true, 10, [y10, 512, 512]);
        let p = Pic { full: true, ..p };
        let m = mean(&p.draw(16, 16, 1));
        let want = y10 as f64 / 1023.0 * 255.0;
        assert!((m[1] - want).abs() < 0.07, "{y10}: {m:?} want {want}");
    }
}

#[test]
fn every_subsampling_and_odd_size_gives_a_flat_colour_flat() {
    let yuv = [133, 63, 52]; // 75% green, BT.709
    for (sx, sy) in [(false, false), (true, false), (true, true), (false, true)] {
        for (w, h) in [(1, 1), (3, 5), (4097, 3), (2, 1), (1, 9), (17, 16)] {
            let p = Pic::flat(w, h, sx, sy, 8, yuv);
            for (ow, oh) in [(w, h), (1, 1), (7, 3), (w * 3, h * 2), (4100, 2), ((w / 5).max(1), (h / 3).max(1))] {
                for &px in &p.draw(ow, oh, 2) {
                    near(px, [0, 191, 0], 2, &format!("{w}x{h} {sx}{sy} -> {ow}x{oh}"));
                }
            }
        }
    }
}

/// VP9's chroma sits on the even luma samples (co-sited): drawn 1:1, a luma sample at (2i, 2j)
/// takes exactly chroma (i, j); MPEG-2's sits half way down, so a row between takes its two rows'
/// average. Chroma here is a stripe pattern only 4:4:4 could show exactly.
#[test]
fn chroma_sits_where_it_was_sampled() {
    let (w, h) = (8, 8);
    let mut p = Pic::flat(w, h, true, true, 8, [126, 128, 128]);
    p.full = true;
    // Cr alternating column by column of chroma: 128 and 178
    for y in 0..4 {
        for x in 0..4 {
            p.p[2][y * 4 + x] = if x % 2 == 0 { 128 } else { 178 };
        }
    }
    let out = p.draw(w, h, 1);
    let red = |x: usize, y: usize| rgb(out[y * w + x])[0];
    // co-sited: luma column 0 has Cr 128 (grey), column 2 has Cr 228, column 1 half way
    let grey = red(0, 0);
    let hot = red(2, 0);
    let mid = red(1, 0);
    assert!(hot > grey + 60 && hot < 250, "{grey} {hot}");
    assert!((mid - (grey + hot) / 2).abs() <= 2, "{grey} {mid} {hot}");
    // rows all alike (chroma the same down)
    for y in 0..h {
        assert!((red(2, y) - hot).abs() <= 1 && (red(0, y) - grey).abs() <= 1);
    }
    // centred chroma: column 0 and 1 are both a quarter of the way between columns
    p.siting = Siting::CENTRE;
    let out = p.draw(w, h, 1);
    let r = |x: usize| rgb(out[x])[0];
    assert!((r(0) - grey).abs() <= 1, "the edge repeats");
    assert!((r(1) - (grey * 3 + hot) / 4).abs() <= 2 && (r(2) - (grey + hot * 3) / 4).abs() <= 2, "{} {} {}", r(0), r(1), r(2));
}

#[test]
fn srgb_planes_are_g_b_r() {
    let mut p = Pic::flat(3, 3, false, false, 8, [10, 20, 30]);
    p.matrix = Matrix::Rgb;
    p.full = true;
    for &px in &p.draw(3, 3, 1) {
        near(px, [30, 10, 20], 0, "GBR");
    }
    let mut p = Pic::flat(3, 3, false, false, 10, [1023, 0, 512]);
    p.matrix = Matrix::Rgb;
    p.full = true;
    let m = mean(&p.draw(3, 3, 1));
    assert!((m[0] - 127.6).abs() < 0.8 && m[1] == 255.0 && m[2] == 0.0, "{m:?}");
}

#[test]
fn unknown_matrix_is_by_height() {
    // 75% green in BT.709 read as BT.601 has red in it; unknown follows the height
    let yuv709 = [133, 63, 52];
    for (h, want_709) in [(720, true), (480, false)] {
        let mut p = Pic::flat(4, h, false, false, 8, yuv709);
        p.matrix = Matrix::Unknown;
        let px = p.draw(4, 4, 1)[0];
        let ok = rgb(px)[0] <= 2;
        assert_eq!(ok, want_709, "{h}: {:?}", rgb(px));
    }
}

#[test]
fn same_pixels_on_one_thread_and_many() {
    let mut rng = Rng(99);
    let mut p = Pic::random(301, 177, true, true, 10, &mut rng);
    for transfer in [Transfer::Sdr, Transfer::Pq] {
        p.transfer = transfer;
        p.matrix = if transfer == Transfer::Pq { Matrix::Bt2020 } else { Matrix::Bt709 };
        for (ow, oh) in [(1280, 720), (301, 177), (90, 50), (1000, 400)] {
            let one = p.draw(ow, oh, 1);
            for t in [2, 3, 7, 16, 64, 1000] {
                assert_eq!(one, p.draw(ow, oh, t), "{transfer:?} {ow}x{oh} on {t}");
            }
        }
    }
}

#[test]
fn a_stride_wider_than_the_row_and_a_short_buffer() {
    let mut rng = Rng(3);
    let p = Pic::random(40, 30, true, true, 8, &mut rng);
    let (ow, oh, stride) = (33, 21, 50);
    let want = p.draw(ow, oh, 1);
    let mut out = vec![0x1234_5678u32; (oh - 1) * stride + ow];
    draw(&p.planes(), &mut out, ow, oh, stride, 4);
    for y in 0..oh {
        assert_eq!(&out[y * stride..y * stride + ow], &want[y * ow..(y + 1) * ow]);
        if y + 1 < oh {
            assert!(out[y * stride + ow..(y + 1) * stride].iter().all(|&v| v == 0x1234_5678), "padding touched");
        }
    }
    // a buffer of 5 rows and a bit: 5 rows drawn, nothing beyond
    let mut short = vec![7u32; 5 * stride + 3];
    draw(&p.planes(), &mut short, ow, oh, stride, 4);
    assert_eq!(&short[4 * stride..4 * stride + ow], &want[4 * ow..5 * ow]);
    assert!(short[5 * stride..].iter().all(|&v| v == 7));
    // nothing to draw into, a stride narrower than the row: nothing at all
    draw(&p.planes(), &mut [], ow, oh, stride, 4);
    let mut narrow = vec![7u32; 100];
    draw(&p.planes(), &mut narrow, 20, 2, 10, 1);
    assert!(narrow.iter().all(|&v| v == 7));
}

#[test]
fn planes_that_do_not_fit_are_black() {
    let mut p = Pic::flat(16, 16, true, true, 8, [200, 128, 128]);
    p.p[1].truncate(10);
    let out = p.draw(8, 8, 2);
    assert!(out.iter().all(|&v| v == 0xFF00_0000));
    let mut p = Pic::flat(16, 16, true, true, 8, [200, 128, 128]);
    p.depth = 0;
    assert!(p.draw(4, 4, 1).iter().all(|&v| v == 0xFF00_0000));
    p.depth = 17;
    assert!(p.draw(4, 4, 1).iter().all(|&v| v == 0xFF00_0000));
    // samples above the depth (a broken decoder) are clipped, not a panic
    let mut p = Pic::flat(9, 7, true, true, 8, [65535, 65535, 0]);
    for (ow, oh) in [(9, 7), (3, 2), (30, 20)] {
        assert_eq!(p.draw(ow, oh, 1).len(), ow * oh);
    }
    p.depth = 16;
    p.full = true;
    p.draw(31, 3, 2);
}

/// Shrinking more than twice averages: a one-pixel checkerboard becomes an even grey everywhere
/// (no shimmer), at any ratio; bilinear upscaling of a ramp stays a ramp.
#[test]
fn shrinking_averages_and_growing_is_smooth() {
    let (w, h) = (96, 64);
    let mut p = Pic::flat(w, h, false, false, 8, [0, 128, 128]);
    p.full = true;
    for y in 0..h {
        for x in 0..w {
            p.p[0][y * w + x] = if (x + y) % 2 == 0 { 0 } else { 255 };
        }
    }
    for (ow, oh) in [(32, 21), (12, 8), (7, 5), (1, 1), (40, 25)] {
        // a box of rx x ry samples over a checkerboard is half white give or take half a sample
        let (rx, ry) = (w as f64 / ow as f64, h as f64 / oh as f64);
        let tol = (255.0 / (2.0 * rx * ry)).ceil() as i32 + 3;
        let out = p.draw(ow, oh, 1);
        for &px in &out {
            let g = rgb(px)[1];
            assert!((g - 128).abs() <= tol, "{ow}x{oh}: {g} (within {tol})");
        }
    }
    // 1x1 from a wide picture is its mean
    let mut p = Pic::flat(7680, 2, false, false, 8, [0, 128, 128]);
    p.full = true;
    for (i, v) in p.p[0].iter_mut().enumerate() {
        *v = (i % 7680 * 255 / 7679) as u16;
    }
    let g = rgb(p.draw(1, 1, 4)[0])[1];
    assert!((g - 127).abs() <= 1, "{g}");
    // a ramp grown 37 times stays monotonic
    let mut p = Pic::flat(9, 1, false, false, 8, [0, 128, 128]);
    p.full = true;
    for (i, v) in p.p[0].iter_mut().enumerate() {
        *v = (i * 30) as u16;
    }
    let out = p.draw(333, 1, 1);
    let g: Vec<i32> = out.iter().map(|&v| rgb(v)[1]).collect();
    // the dither may step back by one level, never more
    assert!(g.windows(2).all(|w| w[1] >= w[0] - 1), "{g:?}");
    assert!(g[0] <= 1 && g[332] >= 239, "{} {}", g[0], g[332]);
    // a huge enlargement and a huge shrink
    let p = Pic::flat(1, 1, false, false, 8, [235, 128, 128]);
    for &px in &p.draw(3000, 2, 3) {
        near(px, [255, 255, 255], 0, "1x1 enlarged");
    }
}

#[test]
fn random_sizes_never_panic_and_fill_every_pixel() {
    let mut rng = Rng(2026);
    for i in 0..400 {
        let (w, h) = (1 + rng.below(70) as usize, 1 + rng.below(50) as usize);
        let (sx, sy) = (rng.below(2) == 1, rng.below(2) == 1);
        let depth = [8, 10, 12, 1, 16][rng.below(5) as usize];
        let mut p = Pic::random(w, h, sx, sy, depth, &mut rng);
        p.matrix = [Matrix::Unknown, Matrix::Bt601, Matrix::Bt709, Matrix::Bt2020, Matrix::Smpte240, Matrix::Rgb][rng.below(6) as usize];
        p.full = rng.below(2) == 1;
        p.transfer = [Transfer::Sdr, Transfer::Pq, Transfer::Hlg][rng.below(3) as usize];
        p.siting = [Siting::COSITED, Siting::MPEG2, Siting::CENTRE][rng.below(3) as usize];
        p.peak = [0, 100, 800, 4000, 100000][rng.below(5) as usize];
        let (ow, oh) = (1 + rng.below(160) as usize, 1 + rng.below(90) as usize);
        let stride = ow + rng.below(5) as usize;
        let mut out = vec![0u32; (oh - 1) * stride + ow];
        draw(&p.planes(), &mut out, ow, oh, stride, 1 + rng.below(9) as usize);
        for y in 0..oh {
            assert!(out[y * stride..y * stride + ow].iter().all(|&v| v >> 24 == 0xFF), "case {i}: {w}x{h} -> {ow}x{oh}");
        }
    }
}

#[test]
fn fit_keeps_the_shape_and_centres() {
    assert_eq!(fit(1920, 1080, 1920, 1080), (0, 0, 1920, 1080));
    assert_eq!(fit(1920, 1080, 1280, 1024), (0, 152, 1280, 720));
    assert_eq!(fit(1920, 800, 1000, 1000), (0, 291, 1000, 417));
    assert_eq!(fit(640, 480, 1920, 1080), (240, 0, 1440, 1080));
    assert_eq!(fit(320, 240, 3840, 2160), (480, 0, 2880, 2160));
    assert_eq!(fit(1, 10000, 100, 100), (49, 0, 1, 100));
    assert_eq!(fit(10000, 1, 100, 100), (0, 49, 100, 1));
    assert_eq!(fit(0, 5, 100, 50), (0, 0, 100, 50));
    assert_eq!(fit(5, 5, 0, 50), (0, 0, 0, 0));
    for (sw, sh, bw, bh) in [(usize::MAX, usize::MAX - 1, usize::MAX, 3), (usize::MAX, 1, usize::MAX, usize::MAX), (1, usize::MAX, 7, usize::MAX)] {
        let (x, y, w, h) = fit(sw, sh, bw, bh);
        assert!(w >= 1 && h >= 1 && w <= bw - x && h <= bh - y, "{sw} {sh} {bw} {bh}: {x} {y} {w} {h}");
    }
}

#[test]
fn pq_is_tone_mapped_and_not_washed_out() {
    // ST 2084 against its known points
    assert!((pq_to_nits(1.0) - 10000.0).abs() < 1e-6);
    assert!((pq_to_nits(nits_to_pq(100.0)) - 100.0).abs() < 1e-6);
    assert!((nits_to_pq(100.0) - 0.5081).abs() < 0.001, "{}", nits_to_pq(100.0));
    assert!((nits_to_pq(1000.0) - 0.7518).abs() < 0.001);
    // the EETF leaves the dark alone and brings the peak to the target
    assert!((eetf(0.3, 1000.0, 203.0) - 0.3).abs() < 1e-12);
    assert!((pq_to_nits(eetf(nits_to_pq(1000.0), 1000.0, 203.0)) - 203.0).abs() < 0.5);
    let mut last = 0.0;
    for i in 0..=1000 {
        let e = eetf(i as f64 / 1000.0, 1000.0, 203.0);
        assert!(e >= last - 1e-12);
        last = e;
    }
    // a grey of n nits, BT.2020 10-bit limited range
    let grey = |nits: f64, peak: u32| {
        let code = (64.0 + 876.0 * nits_to_pq(nits)).round() as u16;
        let mut p = Pic::flat(8, 8, true, true, 10, [code, 512, 512]);
        p.matrix = Matrix::Bt2020;
        p.transfer = Transfer::Pq;
        p.peak = peak;
        mean(&p.draw(8, 8, 1))[1]
    };
    assert!(grey(0.0, 800) < 0.5);
    assert!(grey(800.0, 800) > 254.0);
    assert!(grey(4000.0, 800) > 254.0);
    // 203 nits is near white, 50 nits below the knee is exactly sRGB of 50/203
    let g50 = grey(50.0, 800);
    let want = linear_to_srgb(50.0 / 203.0) * 255.0;
    assert!((g50 - want).abs() < 2.0, "{g50} {want}");
    assert!(grey(203.0, 800) > 225.0, "{}", grey(203.0, 800));
    // read as SDR it would be the washed-out grey PQ's code is
    let mut steps = vec![];
    for nits in [0.1, 1.0, 5.0, 20.0, 100.0, 300.0, 600.0, 1000.0] {
        steps.push(grey(nits, 1000));
    }
    assert!(steps.windows(2).all(|w| w[1] > w[0]), "{steps:?}");
}

#[test]
fn bt2020_primaries_to_bt709() {
    let m = bt2020_to_bt709();
    // BT.2087's matrix
    let want = [[1.6605, -0.5876, -0.0728], [-0.1246, 1.1329, -0.0083], [-0.0182, -0.1006, 1.1187]];
    for i in 0..3 {
        for j in 0..3 {
            assert!((m[i][j] - want[i][j]).abs() < 0.0006, "{m:?}");
        }
        // white stays white
        assert!((m[i].iter().sum::<f64>() - 1.0).abs() < 1e-9);
    }
    // a BT.2020 SDR grey is the same as a BT.709 one
    for yv in [16u16, 60, 126, 200, 235] {
        let mut p = Pic::flat(4, 4, false, false, 8, [yv, 128, 128]);
        let a = mean(&p.draw(4, 4, 1));
        p.matrix = Matrix::Bt2020;
        let b = mean(&p.draw(4, 4, 1));
        assert!((a[1] - b[1]).abs() < 0.8, "{yv}: {a:?} {b:?}");
    }
}

// ---- Windows' own films, looked at ----

const DIR: &str = r"C:\Windows\SystemResources\Windows.UI.SettingsAppThreshold\SystemSettings\Assets";

fn first_frame(name: &str) -> Option<crate::vp9::Frame> {
    let bytes = std::fs::read(std::path::Path::new(DIR).join(name)).ok()?;
    let c = crate::open(&bytes).ok()?;
    let video = c.tracks.iter().find(|t| t.kind == crate::Kind::Video)?;
    let mut d = crate::vp9::Decoder::new();
    for p in c.frames(video.id).take(4) {
        if let Ok(mut f) = d.decode(&bytes[p.offset..p.offset + p.size]) {
            if !f.is_empty() {
                return Some(f.remove(0));
            }
        }
    }
    None
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// An RGB PNG of 0xFFRRGGBB pixels (stored deflate blocks).
fn png(w: usize, h: usize, px: &[u32]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(h * (w * 3 + 1));
    for y in 0..h {
        raw.push(0);
        for &p in &px[y * w..(y + 1) * w] {
            raw.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(c) = chunks.next() {
        z.push(chunks.peek().is_none() as u8);
        z.extend_from_slice(&(c.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        z.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut c = kind.to_vec();
        c.extend_from_slice(data);
        out.extend_from_slice(&c);
        out.extend_from_slice(&crc32(&c).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

/// The first frame of SDRSample.mkv (1080p 8-bit BT.709) and of HDRSample.mkv (1080p 10-bit
/// BT.2020 PQ, mastered to 800 nits as its Matroska Colour says), drawn at 960x540 and in a
/// 4:3 box; with PHAI_PICTURE_DUMP=DIR they are written there to be looked at, with the HDR frame
/// also read wrongly as SDR to see the difference.
#[test]
fn windows_own_films_drawn() {
    let dump = std::env::var_os("PHAI_PICTURE_DUMP").map(std::path::PathBuf::from);
    for (name, hdr) in [("SDRSample.mkv", false), ("HDRSample.mkv", true)] {
        let Some(f) = first_frame(name) else { continue };
        let mut p = Planes::from(&f);
        if hdr {
            // what HDRSample.mkv's Colour element says (TransferCharacteristics 16, LuminanceMax 800)
            assert_eq!((p.matrix, p.depth), (Matrix::Bt2020, 10), "{name}");
            p.transfer = Transfer::from_h273(16);
            p.peak_nits = 800;
        }
        let (ow, oh) = (960, 540);
        let mut out = vec![0u32; ow * oh];
        draw(&p, &mut out, ow, oh, ow, 8);
        let m = mean(&out);
        eprintln!("{name}: {}x{} {} bits {:?} full {} -> mean RGB {m:.1?}", f.width, f.height, f.bit_depth, p.matrix, p.full_range);
        assert!(m.iter().all(|&v| v > 5.0 && v < 250.0), "{name}: {m:?}");
        // in a 4:3 box, letterboxed
        let (x, y, w, h) = fit(p.display_w, p.display_h, 640, 480);
        let mut boxed = vec![0xFF00_0000u32; 640 * 480];
        draw(&p, &mut boxed[y * 640 + x..], w, h, 640, 4);
        if let Some(dir) = &dump {
            let stem = name.trim_end_matches(".mkv");
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(format!("{stem}-960.png")), png(ow, oh, &out)).unwrap();
            std::fs::write(dir.join(format!("{stem}-box.png")), png(640, 480, &boxed)).unwrap();
            let mut full = vec![0u32; f.width as usize * f.height as usize];
            draw(&p, &mut full, f.width as usize, f.height as usize, f.width as usize, 8);
            std::fs::write(dir.join(format!("{stem}-full.png")), png(f.width as usize, f.height as usize, &full)).unwrap();
            if hdr {
                p.transfer = Transfer::Sdr;
                p.matrix = Matrix::Bt709;
                draw(&p, &mut out, ow, oh, ow, 8);
                std::fs::write(dir.join(format!("{stem}-read-as-sdr.png")), png(ow, oh, &out)).unwrap();
            }
        }
    }
}

/// The vector instructions and the plain loops draw the same picture, and `draw_rgba` the same pixels as bytes: every
/// subsampling and depth, sizes odd and even, grown and shrunk, SDR and HDR, and rows apart.
#[test]
fn vector_and_plain_drawing_agree() {
    let mut rng = Rng(77);
    let sizes = [(1, 1), (2, 3), (7, 5), (16, 9), (33, 17), (97, 41), (130, 66)];
    for (k, &(w, h)) in sizes.iter().cycle().take(sizes.len() * 6).enumerate() {
        let depth = [8, 10, 8, 12, 14, 16][k % 6];
        let mut p = Pic::random(w, h, k % 4 != 3, k % 4 < 2, depth, &mut rng);
        if k % 5 == 4 {
            p.matrix = Matrix::Bt2020;
            p.transfer = if k % 2 == 0 { Transfer::Pq } else { Transfer::default() };
        }
        for (ow, oh) in [(w, h), (w * 7 / 5 + 1, h * 7 / 5 + 1), ((w * 5 / 7).max(1), (h * 5 / 7).max(1)), ((w / 3).max(1), (h / 3).max(1)), (w * 3, h), (w, h * 2 + 1), (61, 35)] {
            let stride = ow + k % 3;
            let len = (oh - 1) * stride + ow;
            let pl = p.planes();
            let (mut fast, mut slow, mut bytes) = (vec![1u32; len], vec![1u32; len], vec![1u8; len * 4]);
            draw(&pl, &mut fast, ow, oh, stride, 1);
            crate::simd::PLAIN.set(true);
            draw(&pl, &mut slow, ow, oh, stride, 1);
            crate::simd::PLAIN.set(false);
            assert_eq!(fast, slow, "{w}x{h} of {depth} bits to {ow}x{oh}");
            draw_rgba(&pl, &mut bytes, ow, oh, stride, 1);
            for (i, (v, b)) in fast.iter().zip(bytes.as_chunks::<4>().0).enumerate() {
                let want = if i % stride < ow { [(v >> 16) as u8, (v >> 8) as u8, *v as u8, 255] } else { [1; 4] };
                assert_eq!(*b, want, "{w}x{h} to {ow}x{oh}, pixel {i}");
            }
        }
    }
}

/// Speed, release: `cargo test --release -p phai-video picture -- --ignored --nocapture`.
#[test]
#[ignore]
fn speed() {
    let mut rng = Rng(1);
    let time = |p: &Pic, ow: usize, oh: usize, threads: usize| {
        let planes = p.planes();
        let mut out = vec![0u32; ow * oh];
        let mut times = vec![];
        for _ in 0..100 {
            let t = std::time::Instant::now();
            draw(&planes, &mut out, ow, oh, ow, threads);
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (times[times.len() / 2], times[0])
    };
    // pictures as films are, smooth with some grain (the HDR path reads tables, which noise
    // alone would make look slower than films are)
    let smooth = |w: usize, h: usize, depth: u8, rng: &mut Rng| {
        let mut p = Pic::flat(w, h, true, true, depth, [0; 3]);
        let top = (1u32 << depth) - 1;
        let (cw, ch) = (p.cw(), p.ch());
        for (k, plane) in p.p.iter_mut().enumerate() {
            let pw = if k == 0 { w } else { cw };
            for (i, v) in plane.iter_mut().enumerate() {
                let (x, y) = (i % pw, i / pw);
                let base = if k == 0 { (x * 7 + y * 3) as u32 % (top + 1) } else { ((x + y * 2) as u32 * (k as u32 + 1)) % (top / 2) + top / 4 };
                *v = (base + rng.below(8) as u32).min(top) as u16;
            }
        }
        let _ = ch;
        p
    };
    let p1080 = smooth(1920, 1080, 8, &mut rng);
    let mut p4k = smooth(3840, 2160, 10, &mut rng);
    let mut hdr = smooth(1920, 1080, 10, &mut rng);
    hdr.matrix = Matrix::Bt2020;
    hdr.transfer = Transfer::Pq;
    // and Windows' own HDR film's first frame, where it is
    if let Some(f) = first_frame("HDRSample.mkv") {
        let mut p = Planes::from(&f);
        p.transfer = Transfer::Pq;
        p.peak_nits = 800;
        let mut out = vec![0u32; 1920 * 1080];
        for threads in [1, 8] {
            let mut best = f64::MAX;
            for _ in 0..50 {
                let t = std::time::Instant::now();
                draw(&p, &mut out, 1920, 1080, 1920, threads);
                best = best.min(t.elapsed().as_secs_f64() * 1000.0);
            }
            eprintln!("HDRSample.mkv's frame (1080p 10-bit PQ) -> 1920x1080 on {threads} threads: best {best:.2} ms");
        }
    }
    for threads in [1, 8] {
        for (what, p, ow, oh) in [
            ("1080p 8-bit -> 1920x1080", &p1080, 1920, 1080),
            ("1080p 8-bit -> 1280x720", &p1080, 1280, 720),
            ("1080p 8-bit -> 2560x1440", &p1080, 2560, 1440),
            ("4K 10-bit -> 1920x1080", &p4k, 1920, 1080),
            ("4K 10-bit -> 1280x720", &p4k, 1280, 720),
            ("1080p 10-bit PQ -> 1920x1080", &hdr, 1920, 1080),
        ] {
            let (median, best) = time(p, ow, oh, threads);
            eprintln!("{what} on {threads} threads: median {median:.2} ms, best {best:.2} ms");
        }
    }
    p4k.matrix = Matrix::Bt2020;
    p4k.transfer = Transfer::Pq;
    let (median, best) = time(&p4k, 1920, 1080, 8);
    eprintln!("4K 10-bit PQ -> 1920x1080 on 8 threads: median {median:.2} ms, best {best:.2} ms");
}

/// Where the time goes on one thread, a wide film (1920x804, 8 bits, 4:2:0) in a 1366 wide window:
/// `cargo test --release -p phai-video film_parts_speed -- --ignored --nocapture`.
#[test]
#[ignore]
fn film_parts_speed() {
    let mut rng = Rng(1);
    let p = Pic::random(1920, 804, true, true, 8, &mut rng);
    let planes = p.planes();
    let (ow, oh) = (1366, 572);
    let mut best = [f64::MAX; 6];
    let mut out = vec![0u32; ow * oh];
    for _ in 0..40 {
        let mut now = [0.0; 6];
        let t0 = std::time::Instant::now();
        let job = Job::new(&planes, ow, oh);
        now[0] = t0.elapsed().as_secs_f64();
        let mut work = job.planes.each_ref().map(|p| Work { acc: vec![0; p.w], mid: vec![0; p.w + 1], rows: [(usize::MAX, vec![0; ow]), (usize::MAX, vec![0; ow])] });
        let mut res = [vec![0u16; ow], vec![0u16; ow], vec![0u16; ow]];
        for oy in 0..oh {
            for (k, ((pl, r), wk)) in job.planes.iter().zip(res.iter_mut()).zip(work.iter_mut()).enumerate() {
                let t = std::time::Instant::now();
                job.plane_row(pl, oy, wk, r);
                now[1 + k] += t.elapsed().as_secs_f64();
            }
            let t = std::time::Instant::now();
            job.combine(oy, &res, &mut out[oy * ow..][..ow]);
            now[4] += t.elapsed().as_secs_f64();
        }
        let t = std::time::Instant::now();
        draw(&planes, &mut out, ow, oh, ow, 1);
        now[5] = t.elapsed().as_secs_f64();
        for (b, n) in best.iter_mut().zip(now) {
            *b = b.min(n * 1000.0);
        }
    }
    let [setup, y, u, v, m, all] = best;
    eprintln!("best of 40, ms: setting up {setup:.3}, luma {y:.2}, U {u:.2}, V {v:.2}, the matrix {m:.2}; draw() whole {all:.2}");
}

/// Where the time goes on one thread, 1080p 8-bit 4:2:0 to 1080p:
/// `cargo test --release -p phai-video parts_speed -- --ignored --nocapture`.
#[test]
#[ignore]
fn parts_speed() {
    let mut rng = Rng(1);
    let p = Pic::random(1920, 1080, true, true, 8, &mut rng);
    let planes = p.planes();
    let job = Job::new(&planes, 1920, 1080);
    let mut work = job.planes.each_ref().map(|p| Work {
        acc: vec![0; p.w],
        mid: vec![0; p.w + 1],
        rows: [(usize::MAX, vec![0; 1920]), (usize::MAX, vec![0; 1920])],
    });
    let mut res = [vec![0u16; 1920], vec![0u16; 1920], vec![0u16; 1920]];
    let mut row = vec![0u32; 1920];
    let (mut best_planes, mut best_matrix) = (f64::MAX, f64::MAX);
    for _ in 0..20 {
        let (mut tp, mut tc) = (0.0, 0.0);
        for oy in 0..1080 {
            let t = std::time::Instant::now();
            for ((pl, r), wk) in job.planes.iter().zip(res.iter_mut()).zip(work.iter_mut()) {
                job.plane_row(pl, oy, wk, r);
            }
            tp += t.elapsed().as_secs_f64();
            let t = std::time::Instant::now();
            job.combine(oy, &res, &mut row);
            std::hint::black_box(&mut row);
            tc += t.elapsed().as_secs_f64();
        }
        best_planes = best_planes.min(tp * 1000.0);
        best_matrix = best_matrix.min(tc * 1000.0);
    }
    eprintln!("a frame, best of 20: scaling the planes {best_planes:.2} ms, the matrix and dither {best_matrix:.2} ms");
    // the HDR path's tables (built once, then kept) and its rows
    let t = std::time::Instant::now();
    let l = lin_tables((Transfer::Pq, true, 777));
    let first = t.elapsed().as_secs_f64() * 1000.0;
    let t = std::time::Instant::now();
    let _ = lin_tables((Transfer::Pq, true, 777));
    let again = t.elapsed().as_secs_f64() * 1000.0;
    let mut hdr = p.clone();
    hdr.depth = 10;
    hdr.matrix = Matrix::Bt2020;
    hdr.transfer = Transfer::Pq;
    let hp = hdr.planes();
    let job = Job::new(&hp, 1920, 1080);
    let mut best = f64::MAX;
    for _ in 0..10 {
        let t = std::time::Instant::now();
        for oy in 0..1080 {
            job.combine_linear(&l, oy, &res, &mut row);
            std::hint::black_box(&mut row);
        }
        best = best.min(t.elapsed().as_secs_f64() * 1000.0);
    }
    eprintln!("HDR tables: {first:.2} ms to build, {again:.3} ms when kept; HDR matrix, tone and curve for a frame: {best:.2} ms");
}

/// As the screen's circuits take it: of the plain kind only, every sample where NV12 has it whatever the strides, and drawn from there
/// the same picture as from the planes.
#[test]
fn a_plain_film_as_nv12() {
    let mut rng = Rng(0x5EED);
    for (w, h) in [(16, 16), (64, 36), (1280, 536), (1366, 768)] {
        let mut p = Pic::random(w, h, true, true, 8, &mut rng);
        (p.matrix, p.siting) = (Matrix::Unknown, Siting::default());
        let src = p.planes();
        assert!(src.is_plain());
        let mut raw = vec![0; w * h * 3 / 2];
        assert!(src.nv12(&mut raw) && !src.nv12(&mut raw[1..]));
        for (x, y) in [(0, 0), (w - 1, 0), (1, h - 1), (w - 1, h - 1)] {
            assert_eq!(u16::from(raw[y * w + x]), src.y[y * src.y_stride + x]);
            let c = [src.u, src.v][x % 2][y / 2 * src.c_stride + x / 2];
            assert_eq!(u16::from(raw[w * h + y / 2 * w + x]), c);
        }
        let (mut a, mut b) = (vec![0; 200 * 100], vec![0; 200 * 100]);
        draw(&src, &mut a, 200, 100, 200, 1);
        assert!(draw_nv12(&raw, (w, h), &mut b, 200, 100, 2) && a == b, "{w} x {h}");
        assert!(!draw_nv12(&raw[1..], (w, h), &mut b, 200, 100, 1) && !draw_nv12(&raw, (0, h), &mut b, 200, 100, 1));
    }
    let of = |f: &dyn Fn(&mut Pic)| {
        let mut p = Pic::flat(1280, 536, true, true, 8, [90, 128, 128]);
        f(&mut p);
        p.planes().is_plain()
    };
    assert!(of(&|_| {}), "BT.709 is what its size says");
    assert!(!of(&|p| p.matrix = Matrix::Bt601) && !of(&|p| p.full = true) && !of(&|p| p.depth = 10) && !of(&|p| p.transfer = Transfer::Pq));
    assert!(!of(&|p| p.sub_y = false) && !of(&|p| p.w = 1279));
}
