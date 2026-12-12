//! The loop filter process (7.14): every vertical edge of a plane, then every horizontal one,
//! each 4x4 edge with its own level (7.14.4-5), filter size (7.14.3) and masks (7.14.6).

use super::consts::*;
use super::decode::{FrameCtx, FrameMi};
use super::tables::{SUBSAMPLED_SIZE, TX_HEIGHT, TX_WIDTH};
use super::Plane;

/// The loop filter process (7.14.1).
pub fn loop_filter(f: &FrameCtx, fmi: &FrameMi, planes: &mut [Plane; 3]) {
    let h = f.hdr;
    if h.loop_filter_level[0] == 0 && h.loop_filter_level[1] == 0 {
        return;
    }
    for plane in 0..f.num_planes {
        if plane != 0 && h.loop_filter_level[1 + plane] == 0 {
            continue;
        }
        let (sx, sy) = f.ss(plane);
        for pass in 0..2 {
            let row_step = 1 << sy;
            let col_step = 1 << sx;
            let mut row = 0;
            while row < f.mi_rows {
                let mut col = 0;
                while col < f.mi_cols {
                    edge(f, fmi, &mut planes[plane], plane, pass, row, col);
                    col += col_step;
                }
                row += row_step;
            }
        }
    }
}

/// The edge loop filter process (7.14.2).
fn edge(f: &FrameCtx, fmi: &FrameMi, pl: &mut Plane, plane: usize, pass: usize, row: usize, col: usize) {
    let h = f.hdr;
    let (sx, sy) = f.ss(plane);
    let (dx, dy) = if pass == 0 { (1, 0) } else { (0, 1) };
    let x = col * 4;
    let y = row * 4;
    let row = row | sy;
    let col = col | sx;
    if x >= h.frame_width as usize || y >= h.frame_height as usize || (pass == 0 && x == 0) || (pass == 1 && y == 0) {
        return;
    }
    let xp = x >> sx;
    let yp = y >> sy;
    let prev_row = row - (dy << sy);
    let prev_col = col - (dx << sx);
    let m = fmi.at(row, col);
    let lf_tx = |r: usize, c: usize| fmi.at((r >> sy) << sy, (c >> sx) << sx).lf_tx[plane] as usize;
    let tx_sz = lf_tx(row, col);
    let plane_size = SUBSAMPLED_SIZE[m.mi_size as usize][sx][sy] as usize;
    let prev_tx_sz = lf_tx(prev_row, prev_col);
    let is_block_edge = if pass == 0 { xp % block_width(plane_size).max(1) == 0 } else { yp % block_height(plane_size).max(1) == 0 };
    let is_tx_edge = if pass == 0 { xp % (TX_WIDTH[tx_sz] as usize) == 0 } else { yp % (TX_HEIGHT[tx_sz] as usize) == 0 };
    let is_intra = m.ref_frame[0] <= INTRA_FRAME;
    let apply = is_tx_edge && (is_block_edge || !m.skip || is_intra);
    if !apply {
        return;
    }
    // the filter size process (7.14.3)
    let base = if pass == 0 { TX_WIDTH[prev_tx_sz].min(TX_WIDTH[tx_sz]) } else { TX_HEIGHT[prev_tx_sz].min(TX_HEIGHT[tx_sz]) } as usize;
    let filter_size = if plane == 0 { base.min(16) } else { base.min(8) };
    let (mut lvl, mut limit, mut blimit, mut thresh) = strength(f, fmi, row, col, plane, pass);
    if lvl == 0 {
        (lvl, limit, blimit, thresh) = strength(f, fmi, prev_row, prev_col, plane, pass);
    }
    if lvl == 0 {
        return;
    }
    let bd = f.bit_depth;
    let stride = pl.stride;
    let step = if pass == 0 { 1 } else { stride as isize };
    for i in 0..4 {
        let (xx, yy) = (xp + dy * i, yp + dx * i);
        if xx >= pl.w || yy >= pl.h {
            continue;
        }
        sample_filter(&mut pl.data, yy * stride + xx, step, plane, limit, blimit, thresh, filter_size, bd);
    }
}

/// The adaptive filter strength process (7.14.4) with its selection (7.14.5): lvl, limit,
/// blimit and thresh.
fn strength(f: &FrameCtx, fmi: &FrameMi, row: usize, col: usize, plane: usize, pass: usize) -> (i32, i32, i32, i32) {
    let h = f.hdr;
    let m = fmi.at(row, col);
    let segment = m.segment_id as usize;
    let rf = m.ref_frame[0];
    let mode = m.y_mode;
    let mode_type = (mode >= NEARESTMV && mode != GLOBALMV && mode != GLOBAL_GLOBALMV) as usize;
    let i = if plane == 0 { pass } else { plane + 1 };
    let delta_lf = if h.delta_lf_multi { m.delta_lf[i] } else { m.delta_lf[0] } as i32;
    let base = (delta_lf + h.loop_filter_level[i]).clamp(0, MAX_LOOP_FILTER);
    let mut lvl = base;
    let feature = SEG_LVL_ALT_LF_Y_V + i;
    if h.segmentation_enabled && h.feature_enabled[segment][feature] {
        lvl = (lvl + h.feature_data[segment][feature]).clamp(0, MAX_LOOP_FILTER);
    }
    if h.loop_filter_delta_enabled {
        let n_shift = lvl >> 5;
        if rf <= INTRA_FRAME {
            lvl += h.loop_filter_ref_deltas[INTRA_FRAME as usize] << n_shift;
        } else {
            lvl += (h.loop_filter_ref_deltas[rf as usize] << n_shift) + (h.loop_filter_mode_deltas[mode_type] << n_shift);
        }
        lvl = lvl.clamp(0, MAX_LOOP_FILTER);
    }
    let sharp = h.loop_filter_sharpness;
    let shift = if sharp > 4 {
        2
    } else if sharp > 0 {
        1
    } else {
        0
    };
    let limit = if sharp > 0 { (lvl >> shift).clamp(1, 9 - sharp) } else { (lvl >> shift).max(1) };
    (lvl, limit, 2 * (lvl + 2) + limit, lvl >> 4)
}

/// The sample filtering process (7.14.6) at `at`, the samples across the edge `step` apart.
#[allow(clippy::too_many_arguments)]
#[inline]
fn sample_filter(d: &mut [u16], at: usize, step: isize, plane: usize, limit: i32, blimit: i32, thresh: i32, filter_size: usize, bd: u32) {
    let px = |d: &[u16], k: isize| d[(at as isize + k * step) as usize] as i32;
    let q0 = px(d, 0);
    let q1 = px(d, 1);
    let p0 = px(d, -1);
    let p1 = px(d, -2);
    let sh = bd - 8;
    // the filter mask process (7.14.6.2)
    let thresh_bd = thresh << sh;
    let hev = (p1 - p0).abs() > thresh_bd || (q1 - q0).abs() > thresh_bd;
    let filter_len = if filter_size == 4 {
        4
    } else if plane != 0 {
        6
    } else if filter_size == 8 {
        8
    } else {
        16
    };
    let limit_bd = limit << sh;
    let blimit_bd = blimit << sh;
    let mut mask = (p1 - p0).abs() > limit_bd || (q1 - q0).abs() > limit_bd || (p0 - q0).abs() * 2 + (p1 - q1).abs() / 2 > blimit_bd;
    let (mut q2, mut p2, mut q3, mut p3) = (0, 0, 0, 0);
    if filter_len >= 6 {
        q2 = px(d, 2);
        p2 = px(d, -3);
        mask |= (p2 - p1).abs() > limit_bd || (q2 - q1).abs() > limit_bd;
    }
    if filter_len >= 8 {
        q3 = px(d, 3);
        p3 = px(d, -4);
        mask |= (p3 - p2).abs() > limit_bd || (q3 - q2).abs() > limit_bd;
    }
    if mask {
        return;
    }
    let one = 1 << sh;
    let mut flat = false;
    if filter_size >= 8 {
        let mut m = (p1 - p0).abs() > one || (q1 - q0).abs() > one || (p2 - p0).abs() > one || (q2 - q0).abs() > one;
        if filter_len >= 8 {
            m |= (p3 - p0).abs() > one || (q3 - q0).abs() > one;
        }
        flat = !m;
    }
    let mut flat2 = false;
    if filter_size >= 16 {
        // p4..p6 lie 5..7 samples before the edge, q4..q6 4..6 after it
        let m = (4..=6).any(|k| (px(d, -(k + 1)) - p0).abs() > one || (px(d, k) - q0).abs() > one);
        flat2 = !m;
    }
    if filter_size == 4 || !flat {
        // the narrow filter process (7.14.6.3)
        let lo = -(1 << (bd - 1));
        let hi = (1 << (bd - 1)) - 1;
        let c = |v: i32| v.clamp(lo, hi);
        let off = 0x80 << sh;
        let (ps1, ps0, qs0, qs1) = (p1 - off, p0 - off, q0 - off, q1 - off);
        let mut filter = if hev { c(ps1 - qs1) } else { 0 };
        filter = c(filter + 3 * (qs0 - ps0));
        let filter1 = c(filter + 4) >> 3;
        let filter2 = c(filter + 3) >> 3;
        let set = |d: &mut [u16], k: isize, v: i32| d[(at as isize + k * step) as usize] = v as u16;
        set(d, 0, c(qs0 - filter1) + off);
        set(d, -1, c(ps0 + filter2) + off);
        if !hev {
            let filter = (filter1 + 1) >> 1;
            set(d, 1, c(qs1 - filter) + off);
            set(d, -2, c(ps1 + filter) + off);
        }
    } else if filter_size == 8 || !flat2 {
        wide(d, at, step, plane, 3);
    } else {
        wide(d, at, step, plane, 4);
    }
}

/// The wide filter process (7.14.6.4).
fn wide(d: &mut [u16], at: usize, step: isize, plane: usize, log2: u32) {
    let n: isize = if log2 == 4 {
        6
    } else if plane == 0 {
        3
    } else {
        2
    };
    let n2: isize = if log2 == 3 && plane == 0 { 0 } else { 1 };
    let mut src = [0i32; 14];
    for k in -(n + 1)..=n {
        src[(k + 7) as usize] = d[(at as isize + k * step) as usize] as i32;
    }
    let mut out = [0i32; 12];
    for i in -n..n {
        let mut t = 0;
        for j in -n..=n {
            let p = (i + j).clamp(-(n + 1), n);
            let tap = if j.abs() <= n2 { 2 } else { 1 };
            t += src[(p + 7) as usize] * tap;
        }
        out[(i + 6) as usize] = (t + (1 << (log2 - 1))) >> log2;
    }
    for i in -n..n {
        d[(at as isize + i * step) as usize] = out[(i + 6) as usize] as u16;
    }
}
