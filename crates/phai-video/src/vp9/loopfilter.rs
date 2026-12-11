//! The loop filter (spec 8.8): which edges are filtered and how wide (from each block's size,
//! transform size, skip and level), then the 4-, 8- and 16-wide filters themselves, superblock by
//! superblock, each plane's vertical edges before its horizontal ones.

/// What the loop filter needs of the block covering one 8x8 (mi) position.
#[derive(Clone, Copy, Default, Debug)]
pub struct LfBlock {
    pub level: u8,
    /// Luma transform size (0..3) and the chroma one.
    pub tx: u8,
    pub uv_tx: u8,
    /// A skipped inter block: only its outer edges are filtered.
    pub skip_inter: bool,
    /// The block's top-left mi.
    pub row0: u32,
    pub col0: u32,
}

/// The limits for a filter level (spec 8.8.1... lvl, sharpness).
#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub(super) limit: i32,
    pub(super) blimit: i32,
    pub(super) thresh: i32,
}

pub(super) fn limits(level: u8, sharpness: u8, bd: u8) -> Limits {
    let lvl = level as i32;
    let shift = if sharpness > 4 { 2 } else if sharpness > 0 { 1 } else { 0 };
    let mut limit = lvl >> shift;
    if sharpness > 0 {
        limit = limit.min(9 - sharpness as i32);
    }
    let limit = limit.max(1);
    let s = bd as u32 - 8;
    Limits { limit: limit << s, blimit: (2 * (lvl + 2) + limit) << s, thresh: (lvl >> 4) << s }
}

/// Filters one sample position across an edge: `s[at + k * step]` for k in -8..8 are p7..p0,
/// q0..q7 (p0 at k = -1). `size` is 4, 8 or 16.
#[cfg(test)]
pub(super) fn filter_at(s: &mut [u16], at: usize, step: isize, size: u8, l: Limits, bd: u8) {
    let idx = |k: isize| (at as isize + k * step) as usize;
    let reach: isize = if size == 16 { 8 } else { 4 };
    let mut v = [0i32; 16];
    for k in -reach..reach {
        v[(k + 8) as usize] = s[idx(k)] as i32;
    }
    let n = filter_vals(&mut v, size, l, bd) as isize;
    for k in -n..n {
        s[idx(k)] = v[(k + 8) as usize] as u16;
    }
}

/// The filter on the samples across one edge (spec 8.8.5): `v[0..8]` are p7..p0, `v[8..16]`
/// q0..q7 (only `v[4..12]` are read below size 16). Returns n: `v[8 - n..8 + n]` were changed
/// (0: none).
#[inline(always)]
fn filter_vals(v: &mut [i32; 16], size: u8, l: Limits, bd: u8) -> usize {
    let (p3, p2, p1, p0, q0, q1, q2, q3) = (v[4], v[5], v[6], v[7], v[8], v[9], v[10], v[11]);
    // filter_mask
    let lim = l.limit;
    if (p3 - p2).abs() > lim || (p2 - p1).abs() > lim || (p1 - p0).abs() > lim || (q1 - q0).abs() > lim || (q2 - q1).abs() > lim || (q3 - q2).abs() > lim || (p0 - q0).abs() * 2 + (p1 - q1).abs() / 2 > l.blimit {
        return 0;
    }
    let one = 1 << (bd - 8);
    let flat = size >= 8 && (p1 - p0).abs() <= one && (q1 - q0).abs() <= one && (p2 - p0).abs() <= one && (q2 - q0).abs() <= one && (p3 - p0).abs() <= one && (q3 - q0).abs() <= one;
    if flat && size == 16 {
        let flat2 = (1..=3).all(|k| (v[7 - 3 - k] - p0).abs() <= one && (v[8 + 3 + k] - q0).abs() <= one) && (v[0] - p0).abs() <= one && (v[15] - q0).abs() <= one;
        if flat2 {
            // the 15-tap filter: each output is the window of 15 around it (the ends repeated)
            // plus itself again, over 16 (spec 8.8.5.3, log2Size 4)
            let mut out = [0i32; 14];
            for (o, i) in (1..15usize).enumerate() {
                let mut sum = v[i];
                for j in i as isize - 7..=i as isize + 7 {
                    sum += v[j.clamp(0, 15) as usize];
                }
                out[o] = (sum + 8) >> 4;
            }
            v[1..15].copy_from_slice(&out);
            return 7;
        }
    }
    if flat {
        let o = [
            (p3 + p3 + p3 + 2 * p2 + p1 + p0 + q0 + 4) >> 3,
            (p3 + p3 + p2 + 2 * p1 + p0 + q0 + q1 + 4) >> 3,
            (p3 + p2 + p1 + 2 * p0 + q0 + q1 + q2 + 4) >> 3,
            (p2 + p1 + p0 + 2 * q0 + q1 + q2 + q3 + 4) >> 3,
            (p1 + p0 + q0 + 2 * q1 + q2 + q3 + q3 + 4) >> 3,
            (p0 + q0 + q1 + 2 * q2 + q3 + q3 + q3 + 4) >> 3,
        ];
        v[5..11].copy_from_slice(&o);
        return 3;
    }
    // filter4, in signed values around the middle of the range (spec 8.8.5.2)
    let half = 0x80 << (bd - 8);
    let c = |v: i32| v.clamp(-half, half - 1);
    let ps1 = p1 - half;
    let ps0 = p0 - half;
    let qs0 = q0 - half;
    let qs1 = q1 - half;
    let hev = (p1 - p0).abs() > l.thresh || (q1 - q0).abs() > l.thresh;
    let mut f = if hev { c(ps1 - qs1) } else { 0 };
    f = c(f + 3 * (qs0 - ps0));
    let f1 = c(f + 4) >> 3;
    let f2 = c(f + 3) >> 3;
    v[8] = c(qs0 - f1) + half;
    v[7] = c(ps0 + f2) + half;
    if !hev {
        let f = (f1 + 1) >> 1;
        v[9] = c(qs1 - f) + half;
        v[6] = c(ps1 + f) + half;
    }
    2
}

/// A plane to filter.
pub struct PlaneMut<'a> {
    pub data: &'a mut [u16],
    pub stride: usize,
    pub ss_x: u32,
    pub ss_y: u32,
}

/// Filters an 8-sample segment of an edge starting at (x, y): a vertical edge (left of x) runs
/// down 8 rows, a horizontal one (above y) along 8 columns.
fn segment(p: &mut PlaneMut, x: usize, y: usize, vertical: bool, size: u8, l: Limits, bd: u8) {
    let stride = p.stride;
    let reach = if size == 16 { 8 } else { 4 };
    let mut v = [0i32; 16];
    for i in 0..8 {
        if vertical {
            // the samples of one row, side by side
            let at = (y + i) * stride + x;
            let row = &mut p.data[at - reach..at + reach];
            for (d, &s) in v[8 - reach..8 + reach].iter_mut().zip(row.iter()) {
                *d = s as i32;
            }
            let n = filter_vals(&mut v, size, l, bd);
            for (d, &s) in row[reach - n..reach + n].iter_mut().zip(&v[8 - n..8 + n]) {
                *d = s as u16;
            }
        } else {
            let at = y * stride + x + i;
            for k in 0..2 * reach {
                v[8 - reach + k] = p.data[at + k * stride - reach * stride] as i32;
            }
            let n = filter_vals(&mut v, size, l, bd);
            for k in 8 - n..8 + n {
                p.data[at + k * stride - 8 * stride] = v[k] as u16;
            }
        }
    }
}

/// The filter size for a transform size: 4, 8, 16 (32x32 transforms use 16).
fn tx_filter(tx: u8) -> u8 {
    match tx {
        0 => 4,
        1 => 8,
        _ => 16,
    }
}

/// Filters the whole frame. `info(row, col)` gives the block at an mi position inside the frame.
/// The spec goes superblock by superblock and plane by plane within each (8.8); the planes share
/// no samples, so each plane is filtered on its own, in the spec's order within it, and the three
/// at once on frames large enough to be worth the threads (the same samples either way).
pub fn filter_frame<F: Fn(usize, usize) -> LfBlock + Sync>(planes: &mut [PlaneMut; 3], mi_rows: usize, mi_cols: usize, sharpness: u8, bd: u8, info: F) {
    let mut table = [Limits { limit: 0, blimit: 0, thresh: 0 }; 64];
    for (lvl, t) in table.iter_mut().enumerate() {
        *t = limits(lvl as u8, sharpness, bd);
    }
    let one_plane = |plane: &mut PlaneMut, chroma: bool| {
        for sb_row in (0..mi_rows).step_by(8) {
            for sb_col in (0..mi_cols).step_by(8) {
                for pass in 0..2 {
                    superblock(plane, chroma, pass == 0, sb_row, sb_col, mi_rows, mi_cols, &table, bd, &info);
                }
            }
        }
    };
    let [p0, p1, p2] = planes;
    if mi_rows * mi_cols < 4096 {
        one_plane(p0, false);
        one_plane(p1, true);
        one_plane(p2, true);
        return;
    }
    std::thread::scope(|s| {
        s.spawn(|| one_plane(p1, true));
        s.spawn(|| one_plane(p2, true));
        one_plane(p0, false);
    });
}

#[allow(clippy::too_many_arguments)]
fn superblock<F: Fn(usize, usize) -> LfBlock>(p: &mut PlaneMut, chroma: bool, vertical: bool, sb_row: usize, sb_col: usize, mi_rows: usize, mi_cols: usize, table: &[Limits; 64], bd: u8, info: &F) {
    let (ssx, ssy) = (p.ss_x as usize, p.ss_y as usize);
    // 8x8-sample units of this plane in the superblock
    let units_x = 8 >> ssx;
    let units_y = 8 >> ssy;
    let unit_x0 = sb_col >> ssx;
    let unit_y0 = sb_row >> ssy;
    for uy in 0..units_y {
        let pr = unit_y0 + uy;
        let mi_r = pr << ssy;
        if mi_r >= mi_rows {
            break;
        }
        for ux in 0..units_x {
            let pc = unit_x0 + ux;
            let mi_c = pc << ssx;
            if mi_c >= mi_cols {
                break;
            }
            let b = info(mi_r, mi_c);
            if b.level == 0 {
                continue;
            }
            let l = table[(b.level & 63) as usize];
            let tx = if chroma { b.uv_tx } else { b.tx };
            // the unit's place along the edge direction and across it
            let (pos, origin, other_half_inside) = if vertical {
                (pc, (b.col0 as usize) >> ssx, ssx == 0 || mi_c + 1 < mi_cols)
            } else {
                (pr, (b.row0 as usize) >> ssy, ssy == 0 || mi_r + 1 < mi_rows)
            };
            let block_edge = (if vertical { b.col0 as usize } else { b.row0 as usize }) == (if vertical { mi_c } else { mi_r });
            let txw = match tx {
                0 | 1 => 1,
                2 => 2,
                _ => 4,
            };
            let tx_edge = !b.skip_inter && (pos - origin.min(pos)) % txw == 0;
            let mut size = if block_edge || tx_edge { tx_filter(tx) } else { 0 };
            if pos == 0 {
                size = 0; // the frame's first column or row is not filtered
            }
            if size == 4 && pos % 4 == 0 {
                size = 8; // at least 8 wide on every 32-sample line
            }
            if size == 16 && chroma && !other_half_inside {
                size = 8; // no wide filter on a last chroma unit that is half outside
            }
            // the internal 4x4 edge in the middle of the unit
            let mut inner = tx == 0 && !b.skip_inter;
            if chroma && ssx == 1 && mi_c + 1 >= mi_cols {
                inner = false;
            }
            if chroma && !vertical && ssy == 1 && mi_r + 1 >= mi_rows {
                inner = false;
            }
            let x = pc * 8;
            let y = pr * 8;
            if size > 0 {
                segment(p, x, y, vertical, size, l, bd);
            }
            if inner {
                if vertical {
                    segment(p, x + 4, y, true, 4, l, bd);
                } else {
                    segment(p, x, y + 4, false, 4, l, bd);
                }
            }
        }
    }
}
