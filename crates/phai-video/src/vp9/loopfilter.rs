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

/// One superblock row of a plane while it is filtered: its own rows, and the 8 rows above it
/// in the superblock's columns (a copy, taken when the row above was done with them: the
/// superblock's top edge reaches 8 samples up).
struct Band<'a> {
    /// Rows `y0..` of the plane, `stride` apart.
    data: &'a mut [u16],
    stride: usize,
    y0: usize,
    /// Rows `y0 - 8..y0`, columns `ax..ax + aw`, `aw` apart (empty on the first row).
    above: &'a mut [u16],
    ax: usize,
    aw: usize,
}

/// Filters an 8-sample segment of an edge starting at (x, y): a vertical edge (left of x) runs
/// down 8 rows, a horizontal one (above y) along 8 columns.
fn segment(p: &mut Band, x: usize, y: usize, vertical: bool, size: u8, l: Limits, bd: u8) {
    let stride = p.stride;
    let reach = if size == 16 { 8 } else { 4 };
    let mut v = [0i32; 16];
    let y = y - p.y0;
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
        } else if y >= reach {
            let at = y * stride + x + i;
            for k in 0..2 * reach {
                v[8 - reach + k] = p.data[at + k * stride - reach * stride] as i32;
            }
            let n = filter_vals(&mut v, size, l, bd);
            for k in 8 - n..8 + n {
                p.data[at + k * stride - 8 * stride] = v[k] as u16;
            }
        } else {
            // the superblock's top edge: the rows above are in `above`
            let (aw, ax) = (p.aw, p.ax);
            let at = |k: usize| -> (bool, usize) {
                // row y + k - 8 of the band, k in 8 - reach..8 + reach
                if y + k < 8 {
                    (true, (y + k) * aw + x + i - ax)
                } else {
                    (false, (y + k - 8) * stride + x + i)
                }
            };
            for (k, d) in v.iter_mut().enumerate().take(8 + reach).skip(8 - reach) {
                let (up, j) = at(k);
                *d = if up { p.above[j] } else { p.data[j] } as i32;
            }
            let n = filter_vals(&mut v, size, l, bd);
            for (k, &s) in v.iter().enumerate().take(8 + n).skip(8 - n) {
                let (up, j) = at(k);
                if up {
                    p.above[j] = s as u16;
                } else {
                    p.data[j] = s as u16;
                }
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
/// no samples, so each plane is filtered on its own, in the spec's order within it. Within a
/// plane, superblock rows run on up to `threads` threads at once, each row a wavefront behind
/// the one above: a superblock waits until the row above has finished the superblock to its
/// right, after which nothing above touches the 8 rows its top edge reaches (spec order kept;
/// the same samples whatever the threads). Gives false when a thread died (a fault here).
#[allow(clippy::too_many_arguments)]
pub fn filter_frame<F: Fn(usize, usize) -> LfBlock + Sync>(planes: &mut [PlaneMut; 3], mi_rows: usize, mi_cols: usize, sharpness: u8, bd: u8, threads: usize, info: F) -> bool {
    let mut table = [Limits { limit: 0, blimit: 0, thresh: 0 }; 64];
    for (lvl, t) in table.iter_mut().enumerate() {
        *t = limits(lvl as u8, sharpness, bd);
    }
    let sb_rows = mi_rows.div_ceil(8);
    let sb_cols = mi_cols.div_ceil(8);
    // threads for each plane, by its share of the samples; one for small frames
    let total: usize = planes.iter().map(|p| p.data.len()).sum::<usize>().max(1);
    let threads = if mi_rows * mi_cols < 4096 { 1 } else { threads.max(1) };
    let mut ok = true;
    let back = std::thread::scope(|s| {
        let mut handles = Vec::new();
        let mut back: Vec<(usize, Done)> = Vec::new();
        for (i, plane) in planes.iter_mut().enumerate() {
            let workers = if threads == 1 { 1 } else { (threads * plane.data.len()).div_ceil(total).clamp(1, sb_rows.max(1)) };
            let (ss_x, ss_y) = (plane.ss_x as usize, plane.ss_y as usize);
            let bh = 64 >> ss_y;
            let bw = 64 >> ss_x;
            let stride = plane.stride;
            if stride == 0 || bh < 8 || plane.data.len() < sb_rows * bh * stride || sb_cols * bw > stride {
                ok = false;
                continue;
            }
            // the rows above each superblock row's top edge (rows bh - 8.. of the band above),
            // sent down as they are finished with
            let mut txs = Vec::with_capacity(sb_rows);
            let mut rxs = Vec::with_capacity(sb_rows);
            rxs.push(None);
            for _ in 1..sb_rows {
                let (tx, rx) = std::sync::mpsc::channel::<Vec<u16>>();
                txs.push(Some(tx));
                rxs.push(Some(rx));
            }
            txs.push(None);
            let mut jobs: Vec<Vec<_>> = (0..workers).map(|_| Vec::new()).collect();
            for (r, ((band, rx), tx)) in plane.data.chunks_mut(bh * stride).take(sb_rows).zip(rxs).zip(txs).enumerate() {
                jobs[r % workers].push((r, band, rx, tx));
            }
            let (table, info) = (&table, &info);
            for job in jobs {
                let one = move || {
                    // what each row did to the rows above it: (row, superblock column, samples)
                    let mut done: Done = Vec::new();
                    for (r, band, rx, tx) in job {
                        for c in 0..sb_cols {
                            let mut above = match &rx {
                                Some(rx) => match rx.recv() {
                                    Ok(a) => a,
                                    Err(_) => return None,
                                },
                                None => Vec::new(),
                            };
                            {
                                let mut b = Band { data: &mut *band, stride, y0: r * bh, above: &mut above, ax: c * bw, aw: bw };
                                for pass in 0..2 {
                                    superblock(&mut b, i > 0, ss_x, ss_y, pass == 0, r * 8, c * 8, mi_rows, mi_cols, table, bd, info);
                                }
                            }
                            if !above.is_empty() {
                                done.push((r, c, above));
                            }
                            // the superblock to the left is finished with now (this one's left
                            // edge was its last change there)
                            if let (Some(tx), true) = (&tx, c > 0) {
                                let _ = tx.send(tail(band, stride, bh, (c - 1) * bw, bw));
                            }
                        }
                        if let Some(tx) = &tx {
                            let _ = tx.send(tail(band, stride, bh, (sb_cols - 1) * bw, bw));
                        }
                    }
                    Some(done)
                };
                if threads == 1 {
                    // small frames: on this thread, plane after plane
                    match one() {
                        Some(d) => back.push((i, d)),
                        None => ok = false,
                    }
                } else {
                    handles.push((i, s.spawn(one)));
                }
            }
        }
        for (i, h) in handles {
            match h.join() {
                Ok(Some(d)) => back.push((i, d)),
                _ => ok = false,
            }
        }
        back
    });
    // the rows above each top edge, as the rows below left them, back into the planes
    for (i, done) in back {
        let p = &mut planes[i];
        let (bh, bw) = (64 >> p.ss_y, 64 >> p.ss_x);
        for (r, c, above) in done {
            for (k, src) in above.chunks_exact(bw).enumerate() {
                let at = (r * bh - 8 + k) * p.stride + c * bw;
                if let Some(dst) = p.data.get_mut(at..at + bw) {
                    dst.copy_from_slice(src);
                }
            }
        }
    }
    ok
}

/// What a thread did to the rows above its superblock rows' top edges: (superblock row,
/// superblock column, the 8 rows of that column as the filter left them).
type Done = Vec<(usize, usize, Vec<u16>)>;

/// The last 8 rows of a band, columns `x..x + w`.
fn tail(band: &[u16], stride: usize, bh: usize, x: usize, w: usize) -> Vec<u16> {
    let mut out = Vec::with_capacity(8 * w);
    for k in bh - 8..bh {
        out.extend_from_slice(&band[k * stride + x..k * stride + x + w]);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn superblock<F: Fn(usize, usize) -> LfBlock>(p: &mut Band, chroma: bool, ssx: usize, ssy: usize, vertical: bool, sb_row: usize, sb_col: usize, mi_rows: usize, mi_cols: usize, table: &[Limits; 64], bd: u8, info: &F) {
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
