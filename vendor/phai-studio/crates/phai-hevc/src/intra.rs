//! Intra sample prediction (H.265 8.4.4.2): the neighbouring samples with their availability
//! (8.4.4.2.1), their substitution (8.4.4.2.2) and filtering (8.4.4.2.3), then planar, DC and
//! the 33 angles (8.4.4.2.4 to 8.4.4.2.6).

use crate::pic::{Pic, INTRA};

/// intraPredAngle (Table 8-5), by mode 2..34.
const ANGLE: [i32; 35] = [0, 0, 32, 26, 21, 17, 13, 9, 5, 2, 0, -2, -5, -9, -13, -17, -21, -26, -32, -26, -21, -17, -13, -9, -5, -2, 0, 2, 5, 9, 13, 17, 21, 26, 32];
/// invAngle (Table 8-6), by mode 11..25.
const INV_ANGLE: [i32; 15] = [-4096, -1638, -910, -630, -482, -390, -315, -256, -315, -390, -482, -630, -910, -1638, -4096];

/// The prediction of an n x n block of component `c` at (x0, y0) in that component's samples,
/// into `pred` (row by row).
pub fn predict(pic: &Pic, c: usize, x0: usize, y0: usize, n: usize, mode: u32, cu_bypass: bool, pred: &mut [i32]) {
    let sps = &pic.sps;
    let (sw, sh) = if c == 0 { (1, 1) } else { (sps.sub_w as usize, sps.sub_h as usize) };
    let bit_depth = if c == 0 { sps.bit_depth_y } else { sps.bit_depth_c };
    let (pw, ph) = if c == 0 { (pic.w, pic.h) } else { (pic.cw, pic.ch) };
    let plane = &pic.planes[c];
    let (xc, yc) = (x0 * sw, y0 * sh);
    let constrained = pic.pps.constrained_intra_pred;
    // the 4n + 1 neighbours in the order of 8.4.4.2.2's search: p[-1][2n-1] up to p[-1][-1],
    // then p[0][-1] to p[2n-1][-1]
    let total = 4 * n + 1;
    let mut p = [0i32; 129];
    let mut avail = [false; 129];
    let mut any = false;
    let mut last_block = usize::MAX;
    let mut last_ok = false;
    for k in 0..total {
        let (x, y): (isize, isize) = if k < 2 * n {
            (-1, (2 * n - 1 - k) as isize)
        } else if k == 2 * n {
            (-1, -1)
        } else {
            ((k - 2 * n - 1) as isize, -1)
        };
        let (xs, ys) = (x0 as isize + x, y0 as isize + y);
        let ok = if xs < 0 || ys < 0 || xs as usize >= pw || ys as usize >= ph {
            false
        } else {
            let (xl, yl) = (xs as usize * sw, ys as usize * sh);
            let blk = (yl >> 2) * pic.w4 + (xl >> 2);
            if blk != last_block {
                last_block = blk;
                last_ok = pic.available(xc, yc, xl as isize, yl as isize) && !(constrained && pic.flags[blk] & INTRA == 0);
            }
            last_ok
        };
        if ok {
            p[k] = plane[ys as usize * pw + xs as usize] as i32;
            avail[k] = true;
            any = true;
        }
    }
    if !any {
        p[..total].fill(1 << (bit_depth - 1));
    } else {
        if !avail[0] {
            let first = (1..total).find(|&k| avail[k]).unwrap_or(0);
            p[0] = p[first];
        }
        for k in 1..total {
            if !avail[k] {
                p[k] = p[k - 1];
            }
        }
    }
    // left[i] = p[-1][i-1], top[i] = p[i-1][-1], i = 0..2n (index 0: the corner)
    let mut left = [0i32; 65];
    let mut top = [0i32; 65];
    for i in 0..=2 * n {
        left[i] = p[2 * n - i];
        top[i] = p[2 * n + i];
    }
    // 8.4.4.2.3
    if !sps.intra_smoothing_disabled && (c == 0 || sps.chroma_array_type == 3) && mode != 1 && n != 4 {
        let min_dist = (mode as i32 - 26).abs().min((mode as i32 - 10).abs());
        let thres = match n {
            8 => 7,
            16 => 1,
            _ => 0,
        };
        if min_dist > thres {
            let strong = sps.strong_intra_smoothing
                && c == 0
                && n == 32
                && (left[0] + top[2 * n] - 2 * top[n]).abs() < 1 << (bit_depth - 5)
                && (left[0] + left[2 * n] - 2 * left[n]).abs() < 1 << (bit_depth - 5);
            let (mut fl, mut ft) = (left, top);
            if strong {
                for i in 1..64 {
                    fl[i] = ((64 - i as i32) * left[0] + i as i32 * left[64] + 32) >> 6;
                    ft[i] = ((64 - i as i32) * top[0] + i as i32 * top[64] + 32) >> 6;
                }
            } else {
                fl[0] = (left[1] + 2 * left[0] + top[1] + 2) >> 2;
                ft[0] = fl[0];
                for i in 1..2 * n {
                    fl[i] = (left[i + 1] + 2 * left[i] + left[i - 1] + 2) >> 2;
                    ft[i] = (top[i + 1] + 2 * top[i] + top[i - 1] + 2) >> 2;
                }
            }
            left = fl;
            top = ft;
        }
    }
    let max = (1i32 << bit_depth) - 1;
    match mode {
        0 => {
            // 8.4.4.2.4
            let sh = n.trailing_zeros() + 1;
            for y in 0..n {
                for x in 0..n {
                    pred[y * n + x] = ((n - 1 - x) as i32 * left[y + 1] + (x + 1) as i32 * top[n + 1] + (n - 1 - y) as i32 * top[x + 1] + (y + 1) as i32 * left[n + 1] + n as i32) >> sh;
                }
            }
        }
        1 => {
            // 8.4.4.2.5
            let k = n.trailing_zeros();
            let mut sum = n as i32;
            for i in 1..=n {
                sum += top[i] + left[i];
            }
            let dc = sum >> (k + 1);
            pred[..n * n].fill(dc);
            if c == 0 && n < 32 {
                pred[0] = (left[1] + 2 * dc + top[1] + 2) >> 2;
                for x in 1..n {
                    pred[x] = (top[x + 1] + 3 * dc + 2) >> 2;
                }
                for y in 1..n {
                    pred[y * n] = (left[y + 1] + 3 * dc + 2) >> 2;
                }
            }
        }
        _ => {
            // 8.4.4.2.6
            let angle = ANGLE[mode as usize];
            let disable_filter = sps.implicit_rdpcm && cu_bypass;
            let mut refb = [0i32; 3 * 32 + 2];
            let off = n; // ref[x] is refb[x + off]
            let (main, side) = if mode >= 18 { (&top, &left) } else { (&left, &top) };
            refb[off..=off + n].copy_from_slice(&main[..=n]);
            let last = (n as i32 * angle) >> 5;
            if angle < 0 {
                if last < -1 {
                    let inv = INV_ANGLE[mode as usize - 11];
                    let mut x = -1;
                    while x >= last {
                        refb[(x + off as i32) as usize] = side[((x * inv + 128) >> 8) as usize];
                        x -= 1;
                    }
                }
            } else {
                refb[off + n + 1..=off + 2 * n].copy_from_slice(&main[n + 1..=2 * n]);
            }
            for j in 0..n {
                let pos = (j as i32 + 1) * angle;
                let (idx, fact) = (pos >> 5, pos & 31);
                for i in 0..n {
                    let base = (i as i32 + idx + 1 + off as i32) as usize;
                    let v = if fact != 0 { ((32 - fact) * refb[base] + fact * refb[base + 1] + 16) >> 5 } else { refb[base] };
                    // vertical modes run j down the rows; horizontal ones across
                    if mode >= 18 {
                        pred[j * n + i] = v;
                    } else {
                        pred[i * n + j] = v;
                    }
                }
            }
            if c == 0 && n < 32 && !disable_filter {
                if mode == 26 {
                    for y in 0..n {
                        pred[y * n] = (top[1] + ((left[y + 1] - left[0]) >> 1)).clamp(0, max);
                    }
                } else if mode == 10 {
                    for x in 0..n {
                        pred[x] = (left[1] + ((top[x + 1] - top[0]) >> 1)).clamp(0, max);
                    }
                }
            }
        }
    }
}
