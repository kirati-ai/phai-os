//! The loop filter process (7.14): every vertical edge of a plane, then every horizontal one,
//! each 4x4 edge with its own level (7.14.4-5), filter size (7.14.3) and masks (7.14.6).
//!
//! The vertical edges of different rows touch different samples, and so do the horizontal
//! edges of different columns: the vertical pass is shared among threads by bands of rows, the
//! horizontal one by strips of columns, and the result is the spec's order's on any number.

use super::consts::*;
use super::decode::{FrameCtx, FrameMi};
use super::tables::{SUBSAMPLED_SIZE, TX_HEIGHT, TX_WIDTH};
use super::Plane;

/// Columns (pass 1) of a plane's samples given to one thread at a time.
const BAND: usize = 64;

/// Rows (pass 0) of a plane's samples given to one thread at a time (a multiple of 4).
const ROWS: usize = 32;

/// The loop filter process (7.14.1). The planes touch only their own samples, so the vertical
/// edges of all planes are done together, then the horizontal ones (one set of threads each).
pub fn loop_filter(f: &FrameCtx, fmi: &FrameMi, planes: &mut [Plane; 3], threads: usize) {
    let h = f.hdr;
    if h.loop_filter_level[0] == 0 && h.loop_filter_level[1] == 0 {
        return;
    }
    let threads = threads.max(1);
    let levels = Levels::new(f);
    let grid = LfGrid::new(f, fmi, &levels, threads);
    let dims: [(usize, usize); 3] = std::array::from_fn(|p| (planes[p].w, planes[p].h));
    let active = |plane: usize, pl: &Plane| plane < f.num_planes && !(plane != 0 && h.loop_filter_level[1 + plane] == 0) && !pl.data.is_empty();
    // pass 0: the vertical edges, by bands of rows
    {
        let mut bands: Vec<(usize, usize, usize, &mut [u16])> = Vec::new();
        for (plane, pl) in planes.iter_mut().enumerate() {
            if !active(plane, pl) {
                continue;
            }
            let stride = pl.stride;
            for (i, d) in pl.data.chunks_mut(ROWS * stride).enumerate() {
                bands.push((plane, stride, i * ROWS, d));
            }
        }
        let run = |(plane, stride, y0, d): (usize, usize, usize, &mut [u16])| {
            let (sx, sy) = f.ss(plane);
            let (pw, ph) = dims[plane];
            let rows = d.len() / stride;
            let mut view = Rows { rows: d.chunks_mut(stride).collect(), x0: 0, y0 };
            for yp in (y0..y0 + rows).step_by(4) {
                let row = (yp << sy) >> 2;
                if row >= f.mi_rows {
                    break;
                }
                let mut xp = 0;
                while xp < pw {
                    let col = (xp << sx) >> 2;
                    if col >= f.mi_cols {
                        break;
                    }
                    xp += edge(f, &grid, &levels, &mut view, plane, 0, row, col, pw, ph);
                }
            }
        };
        for_each(bands, threads, run);
    }
    // pass 1: the horizontal edges, by strips of columns
    {
        let mut items: Vec<(usize, usize, Vec<&mut [u16]>)> = Vec::new();
        for (plane, pl) in planes.iter_mut().enumerate() {
            if !active(plane, pl) {
                continue;
            }
            let (pw, ph) = (pl.w, pl.h);
            let strips = pw.div_ceil(BAND);
            let mut cut: Vec<Vec<&mut [u16]>> = (0..strips).map(|_| Vec::with_capacity(ph)).collect();
            for row in pl.data.chunks_mut(pl.stride).take(ph) {
                let mut rest = row;
                for (s, v) in cut.iter_mut().enumerate() {
                    let n = if s + 1 == strips { rest.len() } else { BAND.min(rest.len()) };
                    let (a, b) = std::mem::take(&mut rest).split_at_mut(n);
                    v.push(a);
                    rest = b;
                }
            }
            items.extend(cut.into_iter().enumerate().map(|(s, v)| (plane, s * BAND, v)));
        }
        let run = |(plane, x0, rows): (usize, usize, Vec<&mut [u16]>)| {
            let (sx, sy) = f.ss(plane);
            let (pw, ph) = dims[plane];
            let mut view = Rows { rows, x0, y0: 0 };
            // row by row of 4x4s, left to right (the spec's order; the samples of a column
            // are only touched by the edges in that column, top down)
            let x1 = (x0 + BAND).min(pw);
            for yp in (0..ph).step_by(4) {
                let row = (yp << sy) >> 2;
                if row >= f.mi_rows {
                    break;
                }
                let mut xp = x0;
                while xp < x1 {
                    let col = (xp << sx) >> 2;
                    if col >= f.mi_cols {
                        break;
                    }
                    xp += edge(f, &grid, &levels, &mut view, plane, 1, row, col, pw, ph);
                }
            }
        };
        for_each(items, threads, run);
    }
}

/// Runs `run` on each item, on up to `threads` threads.
pub(super) fn for_each<T: Send>(items: Vec<T>, threads: usize, run: impl Fn(T) + Sync) {
    let threads = threads.min(items.len());
    if threads <= 1 {
        items.into_iter().for_each(run);
        return;
    }
    let next = std::sync::Mutex::new(items.into_iter());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let item = next.lock().map(|mut it| it.next()).unwrap_or(None);
                match item {
                    Some(t) => run(t),
                    None => break,
                }
            });
        }
    });
}

/// Some of a plane's samples: rows from y0, each from column x0.
struct Rows<'a> {
    rows: Vec<&'a mut [u16]>,
    x0: usize,
    y0: usize,
}

impl Rows<'_> {
    /// The 4 lines across the edge at (x, y) (rows y..y+4 for pass 0, columns x..x+4 for pass
    /// 1), samples 8 - reach..8 + reach of each. Gives which lines are inside the plane and in
    /// view.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn load(&self, pass: usize, x: usize, y: usize, reach: usize, pw: usize, ph: usize, v: &mut Lines) -> [bool; 4] {
        let mut on = [false; 4];
        let (vx, vy) = (x.wrapping_sub(self.x0), y.wrapping_sub(self.y0));
        if pass == 0 {
            for (l, o) in on.iter_mut().enumerate() {
                if y + l >= ph {
                    break;
                }
                let Some(src) = self.rows.get(vy + l).and_then(|r| r.get(vx.wrapping_sub(reach)..vx + reach)) else { continue };
                for (k, &s) in (8 - reach..8 + reach).zip(src) {
                    v[k][l] = s as i32;
                }
                *o = true;
            }
        } else {
            let n = 4.min(pw.saturating_sub(x));
            let Some(rows) = self.rows.get(vy.wrapping_sub(reach)..vy + reach) else { return on };
            if rows.iter().any(|r| r.len() < vx + n) {
                return on;
            }
            for (k, r) in (8 - reach..8 + reach).zip(rows) {
                for (l, &s) in r[vx..vx + n].iter().enumerate() {
                    v[k][l] = s as i32;
                }
            }
            for o in on.iter_mut().take(n) {
                *o = true;
            }
        }
        on
    }

    /// Samples lo..hi of the lines that are on, back where load found them.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn store(&mut self, pass: usize, x: usize, y: usize, lo: usize, hi: usize, on: [bool; 4], v: &Lines) {
        let (vx, vy) = (x.wrapping_sub(self.x0), y.wrapping_sub(self.y0));
        if pass == 0 {
            for (l, &o) in on.iter().enumerate() {
                if !o {
                    continue;
                }
                if let Some(dst) = self.rows.get_mut(vy + l).and_then(|r| r.get_mut((vx + lo).wrapping_sub(8)..(vx + hi).wrapping_sub(8))) {
                    for (d, k) in dst.iter_mut().zip(lo..hi) {
                        *d = v[k][l] as u16;
                    }
                }
            }
        } else {
            let n = on.iter().filter(|&&o| o).count();
            if let Some(rows) = self.rows.get_mut((vy + lo).wrapping_sub(8)..(vy + hi).wrapping_sub(8)) {
                for (r, k) in rows.iter_mut().zip(lo..hi) {
                    if let Some(d) = r.get_mut(vx..vx + n) {
                        for (dd, &s) in d.iter_mut().zip(&v[k]) {
                            *dd = s as u16;
                        }
                    }
                }
            }
        }
    }
}

/// The edge loop filter process (7.14.2) for the edge at mi (row, col). Gives how far on along
/// the row (in this plane's samples) the next edge to look at is: for vertical edges, the 4x4s
/// inside a transform block are never edges (is_tx_edge needs the position a multiple of the
/// transform's width); for horizontal ones, the 4x4s along the rest of a transform block's
/// width answer is_tx_edge, skip and the block edge as this one does.
#[allow(clippy::too_many_arguments)]
fn edge(f: &FrameCtx, grid: &LfGrid, levels: &Levels, view: &mut Rows, plane: usize, pass: usize, row: usize, col: usize, pw: usize, ph: usize) -> usize {
    super::prof::count(super::prof::Stage::LfEdges);
    let h = f.hdr;
    let (sx, sy) = f.ss(plane);
    let (dx, dy) = if pass == 0 { (1, 0) } else { (0, 1) };
    let x = col * 4;
    let y = row * 4;
    let row = row | sy;
    let col = col | sx;
    if x >= h.frame_width as usize || y >= h.frame_height as usize || (pass == 0 && x == 0) || (pass == 1 && y == 0) {
        return 4;
    }
    let xp = x >> sx;
    let yp = y >> sy;
    let prev_row = row - (dy << sy);
    let prev_col = col - (dx << sx);
    let m = grid.at(row, col);
    let lf_tx = |r: usize, c: usize| grid.at((r >> sy) << sy, (c >> sx) << sx).tx[plane] as usize;
    let tx_sz = lf_tx(row, col);
    let plane_size = SUBSAMPLED_SIZE[m.size as usize][sx][sy] as usize;
    // (block and transform sizes are powers of two: & in place of %)
    let is_block_edge = if pass == 0 { xp & (block_width(plane_size).max(1) - 1) == 0 } else { yp & (block_height(plane_size).max(1) - 1) == 0 };
    let is_tx_edge = if pass == 0 { xp & (TX_WIDTH[tx_sz] as usize - 1) == 0 } else { yp & (TX_HEIGHT[tx_sz] as usize - 1) == 0 };
    let tx_w = (TX_WIDTH[tx_sz] as usize).max(4);
    let step = tx_w - (xp & (tx_w - 1));
    let apply = is_tx_edge && (is_block_edge || !m.skip_inter);
    if !apply {
        return step;
    }
    // past here, the 4x4 beside may differ (its neighbour across the edge, for pass 1)
    let step = if pass == 0 { step } else { 4 };
    // the filter size process (7.14.3)
    let prev_tx_sz = lf_tx(prev_row, prev_col);
    let base = if pass == 0 { TX_WIDTH[prev_tx_sz].min(TX_WIDTH[tx_sz]) } else { TX_HEIGHT[prev_tx_sz].min(TX_HEIGHT[tx_sz]) } as usize;
    let filter_size = if plane == 0 { base.min(16) } else { base.min(8) };
    // the level of this block, or of the one across the edge when this one's is 0 (7.14.4)
    let i = if plane == 0 { pass } else { plane + 1 };
    let mut lvl = m.lvl[i];
    if lvl == 0 {
        lvl = grid.at(prev_row, prev_col).lvl[i];
    }
    if lvl == 0 {
        return step;
    }
    let (limit, blimit, thresh) = levels.limits[(lvl as usize).min(63)];
    let bd = f.bit_depth;
    // how far from the edge the filter reads (7.14.6.2): p1..q1, p2..q2, p3..q3, p6..q6
    let reach = match filter_size {
        4 => 2,
        16 => 7,
        _ if plane != 0 => 3,
        _ => 4,
    };
    super::prof::count(super::prof::Stage::LfFiltered);
    let _t = super::prof::time(super::prof::Stage::LfFilter);
    let mut lines: Lines = [[0; 4]; 16];
    let on = view.load(pass, xp, yp, reach, pw, ph, &mut lines);
    if let Some((lo, hi)) = filter4(&mut lines, on, plane, limit, blimit, thresh, filter_size, bd) {
        view.store(pass, xp, yp, lo, hi, on, &lines);
    }
    step
}

/// What the edge loop filter needs of each mi, gathered once a frame (by bands of rows on
/// threads): its four filter levels (luma vertical, luma horizontal, U, V), its LoopfilterTxSizes,
/// its size, and whether it is skipped and inter. A row and a column past the frame's last mi
/// are kept, as the filters read mi at row | 1 and col | 1.
struct LfGrid {
    v: Vec<LfMi>,
    cols: usize,
}

#[derive(Clone, Copy, Default)]
struct LfMi {
    lvl: [u8; 4],
    tx: [u8; 3],
    size: u8,
    skip_inter: bool,
}

impl LfGrid {
    fn new(f: &FrameCtx, fmi: &FrameMi, levels: &Levels, threads: usize) -> LfGrid {
        let rows = f.mi_rows + (f.mi_rows & 1);
        let cols = f.mi_cols + (f.mi_cols & 1);
        let mut v = vec![LfMi::default(); rows * cols];
        let items: Vec<(usize, &mut [LfMi])> = v.chunks_mut((16 * cols).max(1)).enumerate().map(|(i, c)| (i * 16, c)).collect();
        let run = |(r0, band): (usize, &mut [LfMi])| {
            for (ri, row) in band.chunks_mut(cols.max(1)).enumerate() {
                for (c, e) in row.iter_mut().enumerate() {
                    let m = fmi.at(r0 + ri, c);
                    let lvl = |plane: usize, pass: usize| levels.strength(f, m, plane, pass).0.clamp(0, 255) as u8;
                    *e = LfMi {
                        lvl: [lvl(0, 0), lvl(0, 1), lvl(1, 0), lvl(2, 0)],
                        tx: m.lf_tx,
                        size: m.mi_size,
                        skip_inter: m.skip && m.ref_frame[0] > INTRA_FRAME,
                    };
                }
            }
        };
        for_each(items, threads, run);
        LfGrid { v, cols }
    }

    #[inline(always)]
    fn at(&self, r: usize, c: usize) -> &LfMi {
        &self.v[r * self.cols + c]
    }
}

/// The filter levels of a frame: without delta_lf (every mi's DeltaLF 0), the level of
/// 7.14.4 depends only on the segment, the reference frame and the mode type, so it is worked
/// out once for each; limit, blimit and thresh (7.14.5) once for each level.
struct Levels {
    /// [loop_filter_level index][segment][RefFrame[0] + 1][mode type], when it applies.
    lvl: Option<Box<[[[[u8; 2]; 9]; MAX_SEGMENTS]; 4]>>,
    limits: [(i32, i32, i32); 64],
}

impl Levels {
    fn new(f: &FrameCtx) -> Levels {
        let h = f.hdr;
        let mut limits = [(0, 0, 0); 64];
        let sharp = h.loop_filter_sharpness;
        let shift = if sharp > 4 {
            2
        } else if sharp > 0 {
            1
        } else {
            0
        };
        for (lvl, l) in limits.iter_mut().enumerate() {
            let lvl = lvl as i32;
            let limit = if sharp > 0 { (lvl >> shift).clamp(1, 9 - sharp) } else { (lvl >> shift).max(1) };
            *l = (limit, 2 * (lvl + 2) + limit, lvl >> 4);
        }
        let lvl = (!h.delta_lf_present).then(|| {
            let mut t = Box::new([[[[0u8; 2]; 9]; MAX_SEGMENTS]; 4]);
            for (i, ti) in t.iter_mut().enumerate() {
                for (seg, ts) in ti.iter_mut().enumerate() {
                    for (r, tr) in ts.iter_mut().enumerate() {
                        for (mode_type, v) in tr.iter_mut().enumerate() {
                            *v = level(f, i, seg, r as i8 - 1, mode_type, 0) as u8;
                        }
                    }
                }
            }
            t
        });
        Levels { lvl, limits }
    }

    /// The adaptive filter strength process (7.14.4) with its selection (7.14.5) for the mi:
    /// lvl, limit, blimit and thresh.
    #[inline]
    fn strength(&self, f: &FrameCtx, m: &super::tile::Mi, plane: usize, pass: usize) -> (i32, i32, i32, i32) {
        let mode = m.y_mode;
        let mode_type = (mode >= NEARESTMV && mode != GLOBALMV && mode != GLOBAL_GLOBALMV) as usize;
        let i = if plane == 0 { pass } else { plane + 1 };
        let segment = (m.segment_id as usize).min(MAX_SEGMENTS - 1);
        let rf = m.ref_frame[0].clamp(-1, 7);
        let lvl = match &self.lvl {
            Some(t) => t[i][segment][(rf + 1) as usize][mode_type] as i32,
            None => {
                let delta_lf = if f.hdr.delta_lf_multi { m.delta_lf[i] } else { m.delta_lf[0] } as i32;
                level(f, i, segment, rf, mode_type, delta_lf)
            }
        };
        let (limit, blimit, thresh) = self.limits[(lvl as usize).min(63)];
        (lvl, limit, blimit, thresh)
    }
}

/// The level of 7.14.4 for loop_filter_level index i.
fn level(f: &FrameCtx, i: usize, segment: usize, rf: i8, mode_type: usize, delta_lf: i32) -> i32 {
    let h = f.hdr;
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
    lvl
}

/// The 4 lines of an edge side by side: `v[k][l]` is line l's sample k - 8 from the edge (q0 at
/// k = 8, p0 at 7).
type Lines = [[i32; 4]; 16];

/// The sample filtering process (7.14.6) on the 4 lines of an edge at once (`on`: the lines
/// inside the plane). Every choice of the spec is made for each line, as a selection between
/// values worked out for all four, so the arithmetic runs on the four lines together. Gives the
/// range of k it may have changed.
#[allow(clippy::too_many_arguments)]
fn filter4(v: &mut Lines, on: [bool; 4], plane: usize, limit: i32, blimit: i32, thresh: i32, filter_size: usize, bd: u32) -> Option<(usize, usize)> {
    // each choice is a mask per line (-1 or 0), and each result a selection by it, so the four
    // lines run together with no branches
    type L = [i32; 4];
    #[inline(always)]
    fn ad(a: L, b: L) -> L {
        std::array::from_fn(|l| (a[l] - b[l]).abs())
    }
    #[inline(always)]
    fn gt(a: L, k: i32) -> L {
        std::array::from_fn(|l| -((a[l] > k) as i32))
    }
    #[inline(always)]
    fn or(a: L, b: L) -> L {
        std::array::from_fn(|l| a[l] | b[l])
    }
    #[inline(always)]
    fn and(a: L, b: L) -> L {
        std::array::from_fn(|l| a[l] & b[l])
    }
    #[inline(always)]
    fn not(a: L) -> L {
        std::array::from_fn(|l| !a[l])
    }
    #[inline(always)]
    fn sel(m: L, a: L, b: L) -> L {
        std::array::from_fn(|l| (a[l] & m[l]) | (b[l] & !m[l]))
    }
    let sh = bd - 8;
    let one = 1i32 << sh;
    let thresh_bd = thresh << sh;
    let limit_bd = limit << sh;
    let blimit_bd = blimit << sh;
    let filter_len = if filter_size == 4 {
        4
    } else if plane != 0 {
        6
    } else if filter_size == 8 {
        8
    } else {
        16
    };
    let (p3, p2, p1, p0) = (v[4], v[5], v[6], v[7]);
    let (q0, q1, q2, q3) = (v[8], v[9], v[10], v[11]);
    // the filter mask process (7.14.6.2)
    let (ap1, aq1) = (ad(p1, p0), ad(q1, q0));
    let hev = or(gt(ap1, thresh_bd), gt(aq1, thresh_bd));
    let edge: L = std::array::from_fn(|l| ad(p0, q0)[l] * 2 + (ad(p1, q1)[l] >> 1));
    let mut bad = or(or(gt(ap1, limit_bd), gt(aq1, limit_bd)), gt(edge, blimit_bd));
    if filter_len >= 6 {
        bad = or(bad, or(gt(ad(p2, p1), limit_bd), gt(ad(q2, q1), limit_bd)));
    }
    if filter_len >= 8 {
        bad = or(bad, or(gt(ad(p3, p2), limit_bd), gt(ad(q3, q2), limit_bd)));
    }
    let apply = and(on.map(|o| -(o as i32)), not(bad));
    if apply == [0; 4] {
        return None;
    }
    let mut flat = [0; 4];
    if filter_size >= 8 {
        let mut m = or(or(gt(ap1, one), gt(aq1, one)), or(gt(ad(p2, p0), one), gt(ad(q2, q0), one)));
        if filter_len >= 8 {
            m = or(m, or(gt(ad(p3, p0), one), gt(ad(q3, q0), one)));
        }
        flat = not(m);
    }
    let mut flat2 = [0; 4];
    if filter_size >= 16 {
        // p4..p6 lie 5..7 samples before the edge, q4..q6 4..6 after it
        let mut m = [0; 4];
        for k in 4..=6usize {
            m = or(m, or(gt(ad(v[7 - k], p0), one), gt(ad(v[8 + k], q0), one)));
        }
        flat2 = not(m);
    }
    // the narrow filter process (7.14.6.3), for every line
    let lo = -(1i32 << (bd - 1));
    let hi = (1i32 << (bd - 1)) - 1;
    let off = 0x80 << sh;
    let c = |x: i32| x.max(lo).min(hi);
    let mut narrow = [[0i32; 4]; 4];
    for l in 0..4 {
        let (ps1, ps0, qs0, qs1) = (p1[l] - off, p0[l] - off, q0[l] - off, q1[l] - off);
        let f0 = c(ps1 - qs1) & hev[l];
        let f = c(f0 + 3 * (qs0 - ps0));
        let f1 = c(f + 4) >> 3;
        let f2 = c(f + 3) >> 3;
        let fh = (f1 + 1) >> 1;
        narrow[0][l] = (p1[l] & hev[l]) | ((c(ps1 + fh) + off) & !hev[l]);
        narrow[1][l] = c(ps0 + f2) + off;
        narrow[2][l] = c(qs0 - f1) + off;
        narrow[3][l] = (q1[l] & hev[l]) | ((c(qs1 - fh) + off) & !hev[l]);
    }
    // which lines take which filter
    let all = [-1; 4];
    let use_narrow = and(apply, if filter_size == 4 { all } else { not(flat) });
    let wide_lines = if filter_size > 4 { and(apply, flat) } else { [0; 4] };
    let use_w4 = if filter_size >= 16 { and(wide_lines, flat2) } else { [0; 4] };
    let use_w3 = and(wide_lines, not(use_w4));
    // the wide filters read the samples before any change, so they go first
    let mut reach = 2;
    if wide_lines != [0; 4] {
        // the wide filter process (7.14.6.4): log2 3 (8 luma, 6 chroma) and log2 4 (16)
        let w4 = if use_w4 != [0; 4] { Some(wide::<6, 1, 4>(v)) } else { None };
        let (n3, w3) = if plane == 0 { (3, wide::<3, 0, 3>(v)) } else { (2, wide::<2, 1, 3>(v)) };
        for i in -n3..n3 {
            let k = (i + 8) as usize;
            v[k] = sel(use_w3, w3[(i + 6) as usize], v[k]);
        }
        reach = n3.max(2) as usize;
        if let Some(w4) = w4 {
            for i in -6isize..6 {
                let k = (i + 8) as usize;
                v[k] = sel(use_w4, w4[(i + 6) as usize], v[k]);
            }
            reach = 6;
        }
    }
    for (k, nv) in (6..10).zip(narrow) {
        v[k] = sel(use_narrow, nv, v[k]);
    }
    Some((8 - reach, 8 + reach))
}

/// The wide filter process (7.14.6.4) on the 4 lines for n, n2 and log2Size, F[i] at out[i + 6]
/// for i in -n..n (fixed numbers, so the loops unroll).
#[inline(always)]
fn wide<const N: isize, const N2: isize, const LOG2: u32>(src: &Lines) -> [[i32; 4]; 12] {
    // t(i) = the sum of F[clamp(i + j)] for |j| <= n, plus that for |j| <= n2 (the taps of 2),
    // each kept as a running sum from one i to the next
    let at = |p: isize| src[(p.clamp(-(N + 1), N) + 8) as usize];
    let mut outer = [0i32; 4];
    let mut inner = [0i32; 4];
    for j in -N..=N {
        let s = at(-N + j);
        for l in 0..4 {
            outer[l] += s[l];
        }
    }
    for j in -N2..=N2 {
        let s = at(-N + j);
        for l in 0..4 {
            inner[l] += s[l];
        }
    }
    let mut out = [[0i32; 4]; 12];
    for i in -N..N {
        for l in 0..4 {
            out[(i + 6) as usize][l] = (outer[l] + inner[l] + (1 << (LOG2 - 1))) >> LOG2;
        }
        // on to i + 1
        let (o_out, o_in) = (at(i - N), at(i + N + 1));
        let (i_out, i_in) = (at(i - N2), at(i + N2 + 1));
        for l in 0..4 {
            outer[l] += o_in[l] - o_out[l];
            inner[l] += i_in[l] - i_out[l];
        }
    }
    out
}
