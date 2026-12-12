//! The CDEF process (7.15): each 8x8 block of the frame that is coded and not skipped finds its
//! direction from the luma samples (7.15.2), then every plane is filtered along it (7.15.3),
//! reading the loop-filtered frame and writing a new one.

use super::decode::{FrameCtx, FrameMi};
use super::tables::{CDEF_DIRECTIONS, CDEF_PRI_TAPS, CDEF_SEC_TAPS, CDEF_UV_DIR, DIV_TABLE};
use super::Plane;

/// The CDEF process (7.15): CdefFrame from CurrFrame. Rows of 64x64 blocks are shared among
/// `threads` threads; each writes only its own rows and reads only `cur`, so the output is the
/// same on any number.
pub fn cdef(f: &FrameCtx, fmi: &FrameMi, cur: &[Plane; 3], threads: usize) -> [Plane; 3] {
    let mut out: [Plane; 3] = Default::default();
    for p in 0..f.num_planes {
        out[p] = cur[p].clone();
    }
    let h = f.hdr;
    let any = (0..(1usize << h.cdef_bits)).any(|i| h.cdef_y_pri_strength[i] | h.cdef_y_sec_strength[i] | h.cdef_uv_pri_strength[i] | h.cdef_uv_sec_strength[i] != 0);
    if !any {
        return out;
    }
    // one band per 64 luma rows: the planes cut into bands, each band filtered on its own
    let band_rows = f.mi_rows.div_ceil(16);
    let mut bands: Vec<[&mut [u16]; 3]> = Vec::with_capacity(band_rows);
    {
        let [o0, o1, o2] = &mut out;
        let mut rest: [&mut [u16]; 3] = [&mut o0.data[..], &mut o1.data[..], &mut o2.data[..]];
        for b in 0..band_rows {
            let mut band: [&mut [u16]; 3] = [&mut [], &mut [], &mut []];
            for p in 0..3 {
                let (_, sy) = f.ss(p);
                let pl = &cur[p];
                if pl.data.is_empty() {
                    continue;
                }
                let y0 = (b * 64) >> sy;
                let y1 = (((b + 1) * 64) >> sy).min(pl.h);
                let n = (y1 - y0.min(y1)) * pl.stride;
                let r = std::mem::take(&mut rest[p]);
                let (a, z) = r.split_at_mut(n.min(r.len()));
                band[p] = a;
                rest[p] = z;
            }
            bands.push(band);
        }
    }
    let run = |b: usize, band: &mut [&mut [u16]; 3]| {
        let r0 = b * 16;
        let r1 = (r0 + 16).min(f.mi_rows);
        let mut r = r0;
        while r < r1 {
            let mut c = 0;
            while c < f.mi_cols {
                let idx = fmi.cdef_idx(r & !15, c & !15);
                cdef_block(f, fmi, cur, band, b * 64, r, c, idx);
                c += 2;
            }
            r += 2;
        }
    };
    let threads = threads.max(1).min(band_rows.max(1));
    if threads <= 1 {
        for (b, band) in bands.iter_mut().enumerate() {
            run(b, band);
        }
    } else {
        let next = std::sync::Mutex::new(bands.into_iter().enumerate());
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| loop {
                    let item = next.lock().map(|mut it| it.next()).unwrap_or(None);
                    match item {
                        Some((b, mut band)) => run(b, &mut band),
                        None => break,
                    }
                });
            }
        });
    }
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
    let (y_dir, var) = direction(f, &cur[0], r, c);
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

/// constrain (7.15.3).
#[inline]
fn constrain(diff: i32, threshold: i32, damping: i32) -> i32 {
    if threshold == 0 {
        return 0;
    }
    let adj = (damping - floor_log2(threshold)).max(0);
    let v = (threshold - (diff.abs() >> adj)).clamp(0, diff.abs());
    if diff < 0 {
        -v
    } else {
        v
    }
}

/// The CDEF filter process (7.15.3) for one plane of the 8x8 block at mi (r, c).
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
    let coeff_shift = f.bit_depth as i32 - 8;
    let pt = ((pri >> coeff_shift) & 1) as usize;
    let rows = f.mi_rows as isize;
    let cols = f.mi_cols as isize;
    // cdef_get_at: a sample, or None outside the frame (is_inside_filter_region, 5.11.52)
    let get = |y: isize, x: isize| -> Option<i32> {
        let cr = (y << sy) >> 2;
        let cc = (x << sx) >> 2;
        if y >= 0 && x >= 0 && cr < rows && cc < cols {
            Some(src.data[y as usize * src.stride + x as usize] as i32)
        } else {
            None
        }
    };
    let by = band_y >> sy;
    let out = &mut band[plane];
    for i in 0..hh {
        for j in 0..w {
            let yy = (y0 + i) as isize;
            let xx = (x0 + j) as isize;
            let x = src.data[(y0 + i) * src.stride + x0 + j] as i32;
            let mut sum = 0;
            let mut max = x;
            let mut min = x;
            for k in 0..2 {
                for sign in [-1isize, 1] {
                    let d = CDEF_DIRECTIONS[dir][k];
                    if let Some(p) = get(yy + sign * d[0] as isize, xx + sign * d[1] as isize) {
                        sum += CDEF_PRI_TAPS[pt][k] * constrain(p - x, pri, damping);
                        max = max.max(p);
                        min = min.min(p);
                    }
                    for off in [6usize, 2] {
                        let d = CDEF_DIRECTIONS[(dir + off) & 7][k];
                        if let Some(s) = get(yy + sign * d[0] as isize, xx + sign * d[1] as isize) {
                            sum += CDEF_SEC_TAPS[pt][k] * constrain(s - x, sec, damping);
                            max = max.max(s);
                            min = min.min(s);
                        }
                    }
                }
            }
            let v = (x + ((8 + sum - (sum < 0) as i32) >> 4)).clamp(min, max);
            out[(y0 + i - by) * src.stride + x0 + j] = v as u16;
        }
    }
}
