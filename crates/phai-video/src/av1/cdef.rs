//! The CDEF process (7.15): each 8x8 block of the frame that is coded and not skipped finds its
//! direction from the luma samples (7.15.2), then every plane is filtered along it (7.15.3),
//! reading the loop-filtered frame and writing a new one.

use super::decode::{FrameCtx, FrameMi};
use super::tables::{CDEF_DIRECTIONS, CDEF_PRI_TAPS, CDEF_SEC_TAPS, CDEF_UV_DIR, DIV_TABLE};
use super::Plane;

/// The rows of mi in a band of CDEF's work (32 luma rows: bands small enough to share well
/// among 8 threads on a 1080p frame).
const BAND_MI: usize = 8;

/// The CDEF process (7.15): CdefFrame from CurrFrame. Rows of 64x64 blocks are shared among
/// `threads` threads; each writes only its own rows and reads only `cur`, so the output is the
/// same on any number.
pub fn cdef(f: &FrameCtx, fmi: &FrameMi, cur: &[Plane; 3], threads: usize) -> [Plane; 3] {
    let h = f.hdr;
    let any = (0..(1usize << h.cdef_bits)).any(|i| h.cdef_y_pri_strength[i] | h.cdef_y_sec_strength[i] | h.cdef_uv_pri_strength[i] | h.cdef_uv_sec_strength[i] != 0);
    let mut out: [Plane; 3] = Default::default();
    for p in 0..f.num_planes {
        out[p] = if any { Plane { data: vec![0; cur[p].data.len()], stride: cur[p].stride, w: cur[p].w, h: cur[p].h } } else { cur[p].clone() };
    }
    if !any {
        return out;
    }
    // one band per 32 luma rows: the planes cut into bands, each band copied from cur (what
    // CDEF leaves as it was) and filtered on its own thread
    let band_rows = f.mi_rows.div_ceil(BAND_MI);
    let mut bands: Vec<(usize, [(usize, &mut [u16]); 3])> = Vec::with_capacity(band_rows);
    {
        let [o0, o1, o2] = &mut out;
        let mut rest: [&mut [u16]; 3] = [&mut o0.data[..], &mut o1.data[..], &mut o2.data[..]];
        let mut at = [0usize; 3];
        for b in 0..band_rows {
            let mut band: [(usize, &mut [u16]); 3] = [(0, &mut []), (0, &mut []), (0, &mut [])];
            for p in 0..3 {
                let (_, sy) = f.ss(p);
                let pl = &cur[p];
                if pl.data.is_empty() {
                    continue;
                }
                let y0 = (b * BAND_MI * 4) >> sy;
                let y1 = (((b + 1) * BAND_MI * 4) >> sy).min(pl.h);
                let n = (y1 - y0.min(y1)) * pl.stride;
                let r = std::mem::take(&mut rest[p]);
                let (a, z) = r.split_at_mut(n.min(r.len()));
                let len = a.len();
                band[p] = (at[p], a);
                at[p] += len;
                rest[p] = z;
            }
            bands.push((b, band));
        }
        // rows past the planes' height (none for the frames decode_frame makes), as they were
        for p in 0..3 {
            let n = rest[p].len();
            rest[p].copy_from_slice(&cur[p].data[at[p]..at[p] + n]);
        }
    }
    let run = |(b, band): (usize, [(usize, &mut [u16]); 3])| {
        let mut p = 0;
        let mut band: [&mut [u16]; 3] = band.map(|(start, d)| {
            let n = d.len();
            if n > 0 {
                d.copy_from_slice(&cur[p].data[start..start + n]);
            }
            p += 1;
            d
        });
        let r0 = b * BAND_MI;
        let r1 = (r0 + BAND_MI).min(f.mi_rows);
        let mut r = r0;
        while r < r1 {
            let mut c = 0;
            while c < f.mi_cols {
                let idx = fmi.cdef_idx(r & !15, c & !15);
                cdef_block(f, fmi, cur, &mut band, b * BAND_MI * 4, r, c, idx);
                c += 2;
            }
            r += 2;
        }
    };
    super::lf::for_each(bands, threads.max(1), run);
    out
}

/// The CDEF block process (7.15.1) for the 8x8 block at mi (r, c); `band` holds the output rows
/// from luma row `band_y` on.
#[allow(clippy::too_many_arguments)]
fn cdef_block(f: &FrameCtx, fmi: &FrameMi, cur: &[Plane; 3], band: &mut [&mut [u16]; 3], band_y: usize, r: usize, c: usize, idx: i8) {
    if idx < 0 {
        return;
    }
    let idx = idx as usize;
    let skip = fmi.at(r, c).skip && fmi.at(r + 1, c).skip && fmi.at(r, c + 1).skip && fmi.at(r + 1, c + 1).skip;
    if skip {
        return;
    }
    let h = f.hdr;
    let coeff_shift = f.bit_depth as i32 - 8;
    let need_dir = h.cdef_y_pri_strength[idx] != 0 || (f.num_planes > 1 && h.cdef_uv_pri_strength[idx] != 0);
    let (y_dir, var) = if need_dir { direction(f, &cur[0], r, c) } else { (0, 0) };
    let pri = h.cdef_y_pri_strength[idx] << coeff_shift;
    let sec = h.cdef_y_sec_strength[idx] << coeff_shift;
    let dir = if pri == 0 { 0 } else { y_dir };
    let var_str = if (var >> 6) != 0 { floor_log2(var >> 6).min(12) } else { 0 };
    let pri = if var != 0 { (pri * (4 + var_str) + 8) >> 4 } else { 0 };
    let damping = h.cdef_damping + coeff_shift;
    filter(f, cur, band, band_y, 0, r, c, pri, sec, damping, dir);
    if f.num_planes == 1 {
        return;
    }
    let pri = h.cdef_uv_pri_strength[idx] << coeff_shift;
    let sec = h.cdef_uv_sec_strength[idx] << coeff_shift;
    let dir = if pri == 0 { 0 } else { CDEF_UV_DIR[f.ssx as usize][f.ssy as usize][y_dir] as usize };
    let damping = h.cdef_damping + coeff_shift - 1;
    filter(f, cur, band, band_y, 1, r, c, pri, sec, damping, dir);
    filter(f, cur, band, band_y, 2, r, c, pri, sec, damping, dir);
}

#[inline]
fn floor_log2(x: i32) -> i32 {
    31 - (x as u32).leading_zeros() as i32
}

/// The CDEF direction process (7.15.2): the block's direction and its variance.
fn direction(f: &FrameCtx, luma: &Plane, r: usize, c: usize) -> (usize, i32) {
    let mut cost = [0i32; 8];
    let mut partial = [[0i32; 15]; 8];
    let x0 = c << 2;
    let y0 = r << 2;
    let sh = f.bit_depth - 8;
    for i in 0..8 {
        let row = &luma.data[(y0 + i) * luma.stride + x0..];
        for j in 0..8 {
            let x = (row[j] as i32 >> sh) - 128;
            partial[0][i + j] += x;
            partial[1][i + j / 2] += x;
            partial[2][i] += x;
            partial[3][3 + i - j / 2] += x;
            partial[4][7 + i - j] += x;
            partial[5][3 - i / 2 + j] += x;
            partial[6][j] += x;
            partial[7][i / 2 + j] += x;
        }
    }
    for i in 0..8 {
        cost[2] += partial[2][i] * partial[2][i];
        cost[6] += partial[6][i] * partial[6][i];
    }
    cost[2] *= DIV_TABLE[8];
    cost[6] *= DIV_TABLE[8];
    for i in 0..7 {
        cost[0] += (partial[0][i] * partial[0][i] + partial[0][14 - i] * partial[0][14 - i]) * DIV_TABLE[i + 1];
        cost[4] += (partial[4][i] * partial[4][i] + partial[4][14 - i] * partial[4][14 - i]) * DIV_TABLE[i + 1];
    }
    cost[0] += partial[0][7] * partial[0][7] * DIV_TABLE[8];
    cost[4] += partial[4][7] * partial[4][7] * DIV_TABLE[8];
    for i in (1..8).step_by(2) {
        for j in 0..5 {
            cost[i] += partial[i][3 + j] * partial[i][3 + j];
        }
        cost[i] *= DIV_TABLE[8];
        for j in 0..3 {
            cost[i] += (partial[i][j] * partial[i][j] + partial[i][10 - j] * partial[i][10 - j]) * DIV_TABLE[2 * j + 2];
        }
    }
    let mut best_cost = 0;
    let mut y_dir = 0;
    for (i, &v) in cost.iter().enumerate() {
        if v > best_cost {
            best_cost = v;
            y_dir = i;
        }
    }
    (y_dir, (best_cost - cost[(y_dir + 4) & 7]) >> 10)
}

/// A sample outside the frame in the block's window (CdefAvailable is 0 for it): constrain
/// gives 0 for it, as large as it is, and it is left out of the maximum.
const OUTSIDE: i32 = 1 << 29;

/// Window row length: the block and 2 samples each side (the farthest tap).
const WIN: usize = 12;

/// The CDEF filter process (7.15.3) for one plane of the 8x8 block at mi (r, c). The block and
/// the 2 samples around it are read once into a window; samples outside the frame are marked,
/// so each tap is one loop over a row.
#[allow(clippy::too_many_arguments)]
fn filter(f: &FrameCtx, cur: &[Plane; 3], band: &mut [&mut [u16]; 3], band_y: usize, plane: usize, r: usize, c: usize, pri: i32, sec: i32, damping: i32, dir: usize) {
    if pri == 0 && sec == 0 {
        return;
    }
    let (sx, sy) = f.ss(plane);
    let src = &cur[plane];
    let x0 = (c * 4) >> sx;
    let y0 = (r * 4) >> sy;
    let w = 8 >> sx;
    let hh = 8 >> sy;
    // is_inside_filter_region (5.11.52) for this plane's samples
    let pw = ((f.mi_cols * 4) >> sx) as isize;
    let ph = ((f.mi_rows * 4) >> sy) as isize;
    let mut win = [OUTSIDE; WIN * WIN];
    for i in 0..hh + 4 {
        let y = y0 as isize + i as isize - 2;
        if y < 0 || y >= ph {
            continue;
        }
        let row = &src.data[y as usize * src.stride..];
        let xa = x0 as isize - 2;
        let line = &mut win[i * WIN..i * WIN + w + 4];
        if xa >= 0 && xa + w as isize + 4 <= pw {
            for (d, &v) in line.iter_mut().zip(&row[xa as usize..xa as usize + w + 4]) {
                *d = v as i32;
            }
        } else {
            for (j, d) in line.iter_mut().enumerate() {
                let x = xa + j as isize;
                if x >= 0 && x < pw {
                    *d = row[x as usize] as i32;
                }
            }
        }
    }
    let coeff_shift = f.bit_depth as i32 - 8;
    let pt = ((pri >> coeff_shift) & 1) as usize;
    // the taps: offset in the window, weight, threshold and its shift (constrain's damping)
    let adj = |t: i32| if t == 0 { 0 } else { (damping - floor_log2(t)).max(0) as u32 };
    let mut taps = [(0isize, 0i32, 0i32, 0u32); 12];
    let mut n = 0;
    for k in 0..2 {
        for sign in [-1isize, 1] {
            let d = CDEF_DIRECTIONS[dir][k];
            taps[n] = (sign * (d[0] as isize * WIN as isize + d[1] as isize), CDEF_PRI_TAPS[pt][k], pri, adj(pri));
            n += 1;
            for off in [6usize, 2] {
                let d = CDEF_DIRECTIONS[(dir + off) & 7][k];
                taps[n] = (sign * (d[0] as isize * WIN as isize + d[1] as isize), CDEF_SEC_TAPS[pt][k], sec, adj(sec));
                n += 1;
            }
        }
    }
    let by = band_y >> sy;
    let out = &mut band[plane];
    for i in 0..hh {
        let center = (i + 2) * WIN + 2;
        let xs = &win[center..center + w];
        let mut sum = [0i32; 8];
        let mut max = [0i32; 8];
        let mut min = [0i32; 8];
        max[..w].copy_from_slice(xs);
        min[..w].copy_from_slice(xs);
        for &(off, weight, thr, sh) in &taps {
            let at = (center as isize + off) as usize;
            let ps = &win[at..at + w];
            for j in 0..w {
                let x = xs[j];
                let p = ps[j];
                // constrain (7.15.3); 0 when the threshold is 0
                let diff = p - x;
                let ad = diff.abs();
                let v = (thr - (ad >> sh)).max(0).min(ad);
                sum[j] += weight * if diff < 0 { -v } else { v };
                max[j] = max[j].max(if p == OUTSIDE { x } else { p });
                min[j] = min[j].min(p);
            }
        }
        let o = (y0 + i - by) * src.stride + x0;
        for (j, d) in out[o..o + w].iter_mut().enumerate() {
            let s = sum[j];
            *d = (xs[j] + ((8 + s - (s < 0) as i32) >> 4)).clamp(min[j], max[j]) as u16;
        }
    }
}
