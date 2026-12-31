//! The deblocking filter (8.7), run over a whole decoded picture (a frame, or one field of
//! one) in macroblock order.
//!
//! Positions are worked in the picture's own rows (a field's rows for a field picture) and in
//! MBAFF frames where they lie in the frame, as the decoder finds neighbours: a field
//! macroblock's rows are every other row of its pair.
//!
//! On several threads the rows of macroblocks (of pairs in MBAFF) are shared out in turn, each
//! keeping two macroblocks behind the row above (a wavefront). A macroblock filters only its own
//! samples, the three columns of its left neighbour next to it and the three rows of its upper
//! neighbour next to it, so every macroblock whose samples meet another's is still filtered
//! after it, as in macroblock order, and the picture comes out the same. Each macroblock's
//! samples are a tile of their own behind a lock, so the threads share nothing else; on one
//! thread each plane is one tile.

use super::mb::{self, MbInfo};
use super::params::Sps;
use super::pic::Picture;
use super::slicedec::qpc_of;
use super::tables::{ALPHA, BETA, TC0};
use super::DbkSlice;
use crate::simd::{self, H264Edge};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

struct D<'a> {
    mbs: &'a [MbInfo],
    slices: &'a [DbkSlice],
    w: usize,
    mbaff: bool,
    field_pic: bool,
    depth_y: u32,
    depth_c: u32,
    off_c: i32,
    /// ChromaArrayType and a macroblock's chroma width and height.
    cat: u32,
    cw: usize,
    chh: usize,
}

/// A sample's macroblock and its place inside it.
#[derive(Clone, Copy)]
struct Loc {
    addr: usize,
    xw: usize,
    yw: usize,
}

impl D<'_> {
    /// The macroblock holding picture position (x, y) of a plane with macroblocks mw x mh.
    fn at(&self, x: usize, y: usize, mw: usize, mh: usize) -> Loc {
        if !self.mbaff {
            return Loc { addr: (y / mh) * self.w + x / mw, xw: x % mw, yw: y % mh };
        }
        let pair = (y / (2 * mh)) * self.w + x / mw;
        let yy = y % (2 * mh);
        if self.mbs[2 * pair].field {
            Loc { addr: 2 * pair + (yy & 1), xw: x % mw, yw: yy >> 1 }
        } else {
            Loc { addr: 2 * pair + (yy >= mh) as usize, xw: x % mw, yw: yy % mh }
        }
    }

    /// bS of a luma edge between the samples p0 and q0 (8.7.2.1).
    fn bs(&self, p: Loc, q: Loc, mb_edge: bool, vertical: bool) -> u8 {
        let mp = &self.mbs[p.addr];
        let mq = &self.mbs[q.addr];
        let mixed = self.mbaff && p.addr / 2 != q.addr / 2 && mp.field != mq.field;
        let intra = mp.intra || mq.intra;
        if intra {
            let both_frame = !self.field_pic && !mp.field && !mq.field;
            if mb_edge && (both_frame || ((self.mbaff || self.field_pic) && vertical)) {
                return 4;
            }
            return 3;
        }
        let bp = (p.yw / 4) * 4 + p.xw / 4;
        let bq = (q.yw / 4) * 4 + q.xw / 4;
        if mp.nzmask & (1 << bp) != 0 || mq.nzmask & (1 << bq) != 0 {
            return 2;
        }
        if mixed {
            return 1;
        }
        let lim_y = if mp.field { 2 } else { 4 };
        let b8p = (p.yw / 8) * 2 + p.xw / 8;
        let b8q = (q.yw / 8) * 2 + q.xw / 8;
        let used = |m: &MbInfo, b8: usize, l: usize| m.ref_idx[l][b8] >= 0;
        let np = used(mp, b8p, 0) as u8 + used(mp, b8p, 1) as u8;
        let nq = used(mq, b8q, 0) as u8 + used(mq, b8q, 1) as u8;
        if np != nq {
            return 1;
        }
        let far = |a: super::pic::Mv, b: super::pic::Mv| (a.x as i32 - b.x as i32).abs() >= 4 || (a.y as i32 - b.y as i32).abs() >= lim_y;
        if np == 1 {
            let lp = if used(mp, b8p, 0) { 0 } else { 1 };
            let lq = if used(mq, b8q, 0) { 0 } else { 1 };
            if mp.ref_pic[lp][b8p] != mq.ref_pic[lq][b8q] {
                return 1;
            }
            return far(mp.mv[lp][bp], mq.mv[lq][bq]) as u8;
        }
        if np == 0 {
            return 0;
        }
        let (p0, p1) = (mp.ref_pic[0][b8p], mp.ref_pic[1][b8p]);
        let (q0, q1) = (mq.ref_pic[0][b8q], mq.ref_pic[1][b8q]);
        if !((p0 == q0 && p1 == q1) || (p0 == q1 && p1 == q0)) {
            return 1;
        }
        let (pm0, pm1) = (mp.mv[0][bp], mp.mv[1][bp]);
        let (qm0, qm1) = (mq.mv[0][bq], mq.mv[1][bq]);
        if p0 != p1 {
            if p0 == q0 {
                (far(pm0, qm0) || far(pm1, qm1)) as u8
            } else {
                (far(pm0, qm1) || far(pm1, qm0)) as u8
            }
        } else {
            ((far(pm0, qm0) || far(pm1, qm1)) && (far(pm0, qm1) || far(pm1, qm0))) as u8
        }
    }

    /// qPz of a macroblock for luma (plane 0) or a chroma plane (8.7.2).
    fn qp(&self, a: usize, plane: usize) -> i32 {
        let m = &self.mbs[a];
        let qy = if m.kind == mb::IPCM { 0 } else { m.qp as i32 };
        if plane == 0 {
            return qy;
        }
        let off = self.slices[(m.slice as usize).max(1) - 1].chroma_qp_offset[plane - 1];
        qpc_of((qy + off).clamp(-self.off_c, 51))
    }
}

/// The samples of one plane that a macroblock (a pair in MBAFF) may filter: its own tile, and
/// the tiles to the left and above when they are others. Positions are the plane's own (picture
/// rows), as the filter works them.
struct Win<'g, 'a> {
    own: &'g mut [&'a mut [u16]],
    left: Option<&'g mut [&'a mut [u16]]>,
    top: Option<&'g mut [&'a mut [u16]]>,
    /// The own tile's first sample and its size.
    x0: usize,
    y0: usize,
    tw: usize,
    th: usize,
}

impl Win<'_, '_> {
    /// n samples from (x, y) along a row, all in one tile.
    #[inline(always)]
    fn run(&mut self, x: usize, y: usize, n: usize) -> &mut [u16] {
        let (th, tw, y0, x0) = (self.th, self.tw, self.y0, self.x0);
        let (lines, ly, lx) = if y < y0 {
            (self.top.as_deref_mut().expect("deblocking reaches only the tile above"), y + th - y0, x - x0)
        } else if x < x0 {
            (self.left.as_deref_mut().expect("deblocking reaches only the tile to the left"), y - y0, x + tw - x0)
        } else {
            (&mut *self.own, y - y0, x - x0)
        };
        &mut lines[ly][lx..lx + n]
    }
}

/// The sets of samples along one edge (up to 16), each with its bS (0: left alone), alpha, beta
/// and tC0.
#[derive(Clone, Copy, Default)]
pub(crate) struct Lanes {
    bs: [u8; 16],
    alpha: [i32; 16],
    beta: [i32; 16],
    tc0: [i32; 16],
}

impl Lanes {
    #[inline(always)]
    pub(crate) fn set(&mut self, i: usize, bs: u8, alpha: i32, beta: i32, tc0: i32) {
        self.bs[i] = bs;
        self.alpha[i] = alpha;
        self.beta[i] = beta;
        self.tc0[i] = tc0;
    }

    fn any(&self) -> bool {
        self.bs.iter().any(|&b| b != 0)
    }
}

/// Filters the sets of samples of an edge (8.7.2.3, 8.7.2.4): v[0..8] are p3, p2, p1, p0, q0,
/// q1, q2, q3 of each lane; the samples filtered are changed in place.
pub(crate) fn filter_lanes(v: &mut [[i32; 16]; 8], n: usize, l: &Lanes, chroma: bool, max: i32) {
    for i in 0..n {
        let bs = l.bs[i];
        if bs == 0 {
            continue;
        }
        let (alpha, beta, tc0) = (l.alpha[i], l.beta[i], l.tc0[i]);
        let (p1, p0, q0, q1) = (v[2][i], v[3][i], v[4][i], v[5][i]);
        // 8-460: whether the samples across the edge are filtered at all
        if (p0 - q0).abs() >= alpha || (p1 - p0).abs() >= beta || (q1 - q0).abs() >= beta {
            continue;
        }
        if chroma {
            if bs < 4 {
                let tc = tc0 + 1;
                let d = ((((q0 - p0) << 2) + (p1 - q1) + 4) >> 3).clamp(-tc, tc);
                v[3][i] = (p0 + d).clamp(0, max);
                v[4][i] = (q0 - d).clamp(0, max);
            } else {
                v[3][i] = (2 * p1 + p0 + q1 + 2) >> 2;
                v[4][i] = (2 * q1 + q0 + p1 + 2) >> 2;
            }
            continue;
        }
        let (p3, p2, q2, q3) = (v[0][i], v[1][i], v[6][i], v[7][i]);
        let ap = (p2 - p0).abs();
        let aq = (q2 - q0).abs();
        if bs < 4 {
            // 8.7.2.3
            let tc = tc0 + (ap < beta) as i32 + (aq < beta) as i32;
            let d = ((((q0 - p0) << 2) + (p1 - q1) + 4) >> 3).clamp(-tc, tc);
            v[3][i] = (p0 + d).clamp(0, max);
            v[4][i] = (q0 - d).clamp(0, max);
            if ap < beta {
                v[2][i] = p1 + ((p2 + ((p0 + q0 + 1) >> 1) - (p1 << 1)) >> 1).clamp(-tc0, tc0);
            }
            if aq < beta {
                v[5][i] = q1 + ((q2 + ((p0 + q0 + 1) >> 1) - (q1 << 1)) >> 1).clamp(-tc0, tc0);
            }
        } else {
            // 8.7.2.4
            let strong = (p0 - q0).abs() < (alpha >> 2) + 2;
            if ap < beta && strong {
                v[3][i] = (p2 + 2 * p1 + 2 * p0 + 2 * q0 + q1 + 4) >> 3;
                v[2][i] = (p2 + p1 + p0 + q0 + 2) >> 2;
                v[1][i] = (2 * p3 + 3 * p2 + p1 + p0 + q0 + 4) >> 3;
            } else {
                v[3][i] = (2 * p1 + p0 + q1 + 2) >> 2;
            }
            if aq < beta && strong {
                v[4][i] = (p1 + 2 * p0 + 2 * q0 + 2 * q1 + q2 + 4) >> 3;
                v[5][i] = (p0 + q0 + q1 + q2 + 2) >> 2;
                v[6][i] = (2 * q3 + 3 * q2 + q1 + q0 + p0 + 4) >> 3;
            } else {
                v[4][i] = (2 * q1 + q0 + p1 + 2) >> 2;
            }
        }
    }
}

/// Filters a vertical edge: in lane i, q0 at (x, rows[i]) and p0 to its left. Only the samples
/// the filter reads are gathered (p3..q3 for luma, p1..q1 for chroma) and only those it can
/// change written back (p2..q2, p0 and q0).
fn edge_v(w: &mut Win, x: usize, rows: &[usize; 16], n: usize, l: &Lanes, chroma: bool, max: i32) {
    let t = if chroma { 2 } else { 4 };
    let mut v = [[0i32; 16]; 8];
    for i in 0..n {
        if l.bs[i] == 0 {
            continue;
        }
        let p = w.run(x - t, rows[i], t);
        for k in 0..t {
            v[4 - t + k][i] = p[k] as i32;
        }
        let q = w.run(x, rows[i], t);
        for k in 0..t {
            v[4 + k][i] = q[k] as i32;
        }
    }
    filter_lanes(&mut v, n, l, chroma, max);
    let c = t - 1; // the samples changed on each side
    for i in 0..n {
        if l.bs[i] == 0 {
            continue;
        }
        let p = w.run(x - c, rows[i], c);
        for k in 0..c {
            p[k] = v[4 - c + k][i] as u16;
        }
        let q = w.run(x, rows[i], c);
        for k in 0..c {
            q[k] = v[4 + k][i] as u16;
        }
    }
}

/// Filters a horizontal edge: q0 on row yq from column x over n columns, the rows of p and q
/// `dy` apart.
fn edge_h(w: &mut Win, x: usize, yq: usize, dy: usize, n: usize, l: &Lanes, chroma: bool, max: i32) {
    let t = if chroma { 2 } else { 4 };
    let mut v = [[0i32; 16]; 8];
    for k in 0..t {
        for (d, &s) in v[3 - k][..n].iter_mut().zip(w.run(x, yq - (k + 1) * dy, n).iter()) {
            *d = s as i32;
        }
        for (d, &s) in v[4 + k][..n].iter_mut().zip(w.run(x, yq + k * dy, n).iter()) {
            *d = s as i32;
        }
    }
    filter_lanes(&mut v, n, l, chroma, max);
    for k in 0..t - 1 {
        for (d, &s) in w.run(x, yq - (k + 1) * dy, n).iter_mut().zip(v[3 - k][..n].iter()) {
            *d = s as u16;
        }
        for (d, &s) in w.run(x, yq + k * dy, n).iter_mut().zip(v[4 + k][..n].iter()) {
            *d = s as u16;
        }
    }
}

/// A plane cut into tiles: the picture's rows (only a field's rows, for a field picture) in
/// tiles of tw x th samples, wt across and ht down, each the pieces of its rows.
type Tiles<'a> = Vec<Mutex<Vec<&'a mut [u16]>>>;

#[allow(clippy::too_many_arguments)]
fn tiles(plane: &mut [Box<[u16]>], stride: usize, rows_mul: usize, parity: usize, tw: usize, th: usize, wt: usize, ht: usize) -> Tiles<'_> {
    let mut t: Vec<Vec<&mut [u16]>> = (0..wt * ht).map(|_| Vec::with_capacity(th)).collect();
    for (i, line) in plane.iter_mut().flat_map(|b| b.chunks_mut(stride)).enumerate() {
        if i % rows_mul != parity {
            continue;
        }
        let tr = (i / rows_mul) / th;
        if tr >= ht {
            break;
        }
        for (tc, seg) in line.chunks_mut(tw).enumerate().take(wt) {
            t[tr * wt + tc].push(seg);
        }
    }
    t.into_iter().map(Mutex::new).collect()
}

/// A tile's lock, taken even after a thread unwound while holding it.
fn lock<'m, 'a>(m: &'m Mutex<Vec<&'a mut [u16]>>) -> std::sync::MutexGuard<'m, Vec<&'a mut [u16]>> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Sets a flag when the thread it lives on unwinds, so that the others stop waiting for it.
struct Abort<'x>(&'x AtomicBool);

impl Drop for Abort<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.store(true, Ordering::Relaxed);
        }
    }
}

/// Deblocks a picture (8.7). `structure` 0 frame, 1 top field, 2 bottom field; at most
/// `threads` threads (the samples come out the same on any number).
#[allow(clippy::too_many_arguments)]
pub fn deblock_picture(pic: &mut Picture, mbs: &[MbInfo], slices: &[DbkSlice], sps: &Sps, structure: u8, mbaff: bool, threads: usize) {
    if slices.iter().all(|s| s.disable_idc == 1) {
        return;
    }
    let cat = sps.chroma_array_type();
    let (cw, chh) = match cat {
        1 => (8, 8),
        2 => (8, 16),
        _ => (0, 0),
    };
    let d = D {
        mbs,
        slices,
        w: sps.width_mbs as usize,
        mbaff,
        field_pic: structure != 0,
        depth_y: sps.bit_depth_luma,
        depth_c: sps.bit_depth_chroma,
        off_c: 6 * (sps.bit_depth_chroma as i32 - 8),
        cat,
        cw,
        chh,
    };
    let rows_mul = if d.field_pic { 2 } else { 1 };
    let parity = (structure == 2) as usize;
    let wt = d.w;
    // units: macroblocks, or pairs in MBAFF, ht rows of them, each uh luma rows high
    let per_unit = if mbaff { 2 } else { 1 };
    let uh = if mbaff { 32 } else { 16 };
    let uch = if mbaff { 2 * chh } else { chh };
    let ht = (mbs.len() / per_unit).checked_div(wt).unwrap_or(0);
    if ht == 0 || pic.w != wt * 16 || ht * uh * rows_mul > pic.h {
        return;
    }
    let chroma = cat == 1 || cat == 2;
    if chroma && (pic.cw != wt * cw || ht * uch * rows_mul > pic.ch) {
        return;
    }
    let threads = threads.clamp(1, ht);
    let (pw, pcw) = (pic.w, pic.cw);
    // a plane's stride and its tiles' size
    let size = |k: usize| if k == 0 { (pw, 16, uh) } else { (pcw, cw, uch) };
    let [l, cb, cr] = &mut pic.planes;
    let mut src: Vec<&mut Vec<Box<[u16]>>> = vec![l, cb, cr];
    src.truncate(if chroma { 3 } else { 1 });
    if threads == 1 {
        // each plane one tile, in macroblock order
        let grids: Vec<Tiles> = src
            .into_iter()
            .enumerate()
            .map(|(k, pl)| {
                let (stride, _, th) = size(k);
                tiles(pl, stride, rows_mul, parity, stride, th * ht, 1, 1)
            })
            .collect();
        let mut guards: Vec<_> = grids.iter().map(|g| lock(&g[0])).collect();
        let mut wins: Vec<Win> = guards
            .iter_mut()
            .enumerate()
            .map(|(k, g)| {
                let (stride, _, th) = size(k);
                Win { own: &mut g[..], left: None, top: None, x0: 0, y0: 0, tw: stride, th: th * ht }
            })
            .collect();
        for addr in 0..ht * wt * per_unit {
            d.macroblock(&mut wins, addr);
        }
        return;
    }
    let grids: Vec<Tiles> = src
        .into_iter()
        .enumerate()
        .map(|(k, pl)| {
            let (stride, tw, th) = size(k);
            tiles(pl, stride, rows_mul, parity, tw, th, wt, ht)
        })
        .collect();
    let progress: Vec<AtomicUsize> = (0..ht).map(|_| AtomicUsize::new(0)).collect();
    let abort = AtomicBool::new(false);
    let work = |t: usize| {
        let _flag = Abort(&abort);
        for r in (t..ht).step_by(threads) {
            for x in 0..wt {
                if r > 0 {
                    // the row above two units ahead of this one (or finished)
                    let need = (x + 2).min(wt);
                    let mut spins = 0u32;
                    while progress[r - 1].load(Ordering::Acquire) < need {
                        if abort.load(Ordering::Relaxed) {
                            return;
                        }
                        spins += 1;
                        if spins < 64 {
                            std::hint::spin_loop();
                        } else {
                            std::thread::yield_now();
                        }
                    }
                }
                let mut own: Vec<_> = grids.iter().map(|g| lock(&g[r * wt + x])).collect();
                let mut left: Vec<_> = grids.iter().map(|g| (x > 0).then(|| lock(&g[r * wt + x - 1]))).collect();
                let mut top: Vec<_> = grids.iter().map(|g| (r > 0).then(|| lock(&g[(r - 1) * wt + x]))).collect();
                let mut wins: Vec<Win> = Vec::with_capacity(own.len());
                for (k, ((o, lt), tp)) in own.iter_mut().zip(left.iter_mut()).zip(top.iter_mut()).enumerate() {
                    let (_, tw, th) = size(k);
                    wins.push(Win { own: &mut o[..], left: lt.as_mut().map(|g| &mut g[..]), top: tp.as_mut().map(|g| &mut g[..]), x0: x * tw, y0: r * th, tw, th });
                }
                let u = r * wt + x;
                for addr in u * per_unit..(u + 1) * per_unit {
                    d.macroblock(&mut wins, addr);
                }
                drop(wins);
                progress[r].store(x + 1, Ordering::Release);
            }
        }
    };
    std::thread::scope(|s| {
        for t in 1..threads {
            let work = &work;
            s.spawn(move || work(t));
        }
        work(0);
    });
}

/// Deblocks the rows of units `u0..u1` of a frame (units: macroblock rows, or rows of pairs in
/// MBAFF), on the calling thread, in macroblock order: a picture deblocked row by row while it is
/// decoded, each row once the row below it is decoded (its intra prediction read the samples
/// before deblocking) and after the rows above it. Filtering a row changes the row above it too,
/// so the row above is final afterwards.
#[allow(clippy::too_many_arguments)]
pub fn deblock_units(pic: &mut Picture, mbs: &[MbInfo], slices: &[DbkSlice], sps: &Sps, mbaff: bool, u0: usize, u1: usize) {
    let cat = sps.chroma_array_type();
    let (cw, chh) = match cat {
        1 => (8, 8),
        2 => (8, 16),
        _ => (0, 0),
    };
    let d = D {
        mbs,
        slices,
        w: sps.width_mbs as usize,
        mbaff,
        field_pic: false,
        depth_y: sps.bit_depth_luma,
        depth_c: sps.bit_depth_chroma,
        off_c: 6 * (sps.bit_depth_chroma as i32 - 8),
        cat,
        cw,
        chh,
    };
    let wt = d.w;
    let per_unit = if mbaff { 2 } else { 1 };
    let uh = if mbaff { 32 } else { 16 };
    let uch = if mbaff { 2 * chh } else { chh };
    let ht = (mbs.len() / per_unit).checked_div(wt).unwrap_or(0);
    let u1 = u1.min(ht);
    if u0 >= u1 || pic.w != wt * 16 || ht * uh > pic.h {
        return;
    }
    let chroma = cat == 1 || cat == 2;
    if chroma && (pic.cw != wt * cw || ht * uch > pic.ch) {
        return;
    }
    if d.quick() && pic.shift == [4, 3, 3] {
        for my in u0..u1 {
            d.quick_row(pic, my);
        }
        return;
    }
    // the rows of the units and of the unit above (its last rows are filtered with the top edge)
    let first = u0.saturating_sub(1);
    let (pw, pcw) = (pic.w, pic.cw);
    let shift = pic.shift;
    let mut lines: Vec<Vec<&mut [u16]>> = Vec::with_capacity(3);
    for (k, pl) in pic.planes.iter_mut().enumerate().take(if chroma { 3 } else { 1 }) {
        let (stride, th) = if k == 0 { (pw, uh) } else { (pcw, uch) };
        let Some(bands) = pl.get_mut((first * th) >> shift[k]..(u1 * th).div_ceil(1 << shift[k])) else { return };
        lines.push(bands.iter_mut().flat_map(|b| b.chunks_mut(stride)).collect());
    }
    let mut wins: Vec<Win> = lines
        .iter_mut()
        .enumerate()
        .map(|(k, g)| {
            let (stride, th) = if k == 0 { (pw, uh) } else { (pcw, uch) };
            let n = g.len();
            Win { own: &mut g[..], left: None, top: None, x0: 0, y0: first * th, tw: stride, th: n }
        })
        .collect();
    for addr in u0 * wt * per_unit..u1 * wt * per_unit {
        d.macroblock(&mut wins, addr);
    }
}

/// The bS of the four sets of samples along an edge (8.7.2.1).
type Bs = [u8; 4];

/// The edge filtered with qPav `qp` (8.7.2.2), if it is filtered at all.
fn edge_of(bs: Bs, qp: i32, sl: &DbkSlice, chroma: bool) -> Option<H264Edge> {
    if bs == [0; 4] {
        return None;
    }
    let ia = (qp + sl.alpha_offset).clamp(0, 51) as usize;
    let (alpha, beta) = (ALPHA[ia] as i16, BETA[(qp + sl.beta_offset).clamp(0, 51) as usize] as i16);
    if alpha == 0 || beta == 0 {
        return None;
    }
    let strong = bs[0] == 4;
    let mut tc0 = [-1i16; 16];
    if !strong {
        let n = if chroma { 2 } else { 4 };
        for (t, &b) in tc0.chunks_exact_mut(n).zip(&bs) {
            if b > 0 {
                t.fill(TC0[ia][b as usize - 1] as i16);
            }
        }
    }
    Some(H264Edge { alpha, beta, tc0, strong })
}

/// Whether two 4x4 blocks (raster) of inter macroblocks of a frame are of different motion (8.7.2.1's bS of 1: other
/// pictures referred to, another number of vectors, or vectors a whole sample apart).
fn other_motion(mp: &MbInfo, bp: usize, mq: &MbInfo, bq: usize) -> bool {
    let b8 = |b: usize| (b >> 3) * 2 + ((b >> 1) & 1);
    let (p8, q8) = (b8(bp), b8(bq));
    let id = |m: &MbInfo, l: usize, b8: usize| if m.ref_idx[l][b8] >= 0 { Some(m.ref_pic[l][b8]) } else { None };
    let (p0, p1) = (id(mp, 0, p8), id(mp, 1, p8));
    let (q0, q1) = (id(mq, 0, q8), id(mq, 1, q8));
    let far = |lp: usize, lq: usize| {
        let (a, b) = (mp.mv[lp][bp], mq.mv[lq][bq]);
        (a.x as i32 - b.x as i32).abs() >= 4 || (a.y as i32 - b.y as i32).abs() >= 4
    };
    // a list not used is neither read nor different; vectors are compared where both blocks use theirs
    let straight = p0 == q0 && p1 == q1;
    let crossed = p0 == q1 && p1 == q0;
    let same = |x: usize| {
        // list 0 of p against list x of q, list 1 against the other
        !((p0.is_some() && far(0, x)) || (p1.is_some() && far(1, 1 - x)))
    };
    !((straight && same(0)) || (crossed && same(1)))
}

impl D<'_> {
    /// Whether the picture is of the kind nearly every film is: a frame of frame macroblocks, 4:2:0, 8 bits.
    fn quick(&self) -> bool {
        !self.mbaff && !self.field_pic && self.cat == 1 && self.depth_y == 8 && self.depth_c == 8
    }

    /// The bS of the edges inside a macroblock: the upright ones, then the level ones, by edge (the first of each is
    /// not set).
    fn bs_inside(m: &MbInfo) -> [[Bs; 4]; 2] {
        if m.intra {
            return [[[3; 4]; 4]; 2];
        }
        let mut bs = [[[0u8; 4]; 4]; 2];
        let nz = m.nzmask;
        if m.whole && nz == 0 {
            return bs;
        }
        for (way, step) in [(0, 1), (1, 4)] {
            let coded = nz | (nz << step);
            for e in 1..4 {
                // an 8x8 transform's block has no edge inside; its chroma has only the middle one
                if m.t8x8 && e != 2 {
                    continue;
                }
                for k in 0..4 {
                    let q = if way == 0 { k * 4 + e } else { e * 4 + k };
                    bs[way][e][k] = if coded & (1 << q) != 0 {
                        2
                    } else {
                        (!m.whole && other_motion(m, q - step, m, q)) as u8
                    };
                }
            }
        }
        bs
    }

    /// The bS of the edge between macroblock `m` and `n`, to its left (`way` 0) or above it.
    fn bs_between(n: &MbInfo, m: &MbInfo, way: usize) -> Bs {
        if n.intra || m.intra {
            return [4; 4];
        }
        let one = n.whole && m.whole;
        let mut motion = [None; 4];
        std::array::from_fn(|k| {
            let (p, q) = if way == 0 { (k * 4 + 3, k * 4) } else { (12 + k, k) };
            if n.nzmask & (1 << p) != 0 || m.nzmask & (1 << q) != 0 {
                return 2;
            }
            let i = if one { 0 } else { k };
            *motion[i].get_or_insert_with(|| other_motion(n, p, m, q)) as u8
        })
    }

    /// Deblocks macroblock row `my` of a picture `quick` is true of: as `macroblock` does, an edge at a time.
    fn quick_row(&self, pic: &mut Picture, my: usize) {
        let (stride, cstride) = (pic.w, pic.cw);
        let [l, cb, cr] = &mut pic.planes;
        // the band of the row and the one above
        fn two(p: &mut [Box<[u16]>], my: usize) -> (&mut [u16], &mut [u16]) {
            let (a, b) = p.split_at_mut(my);
            (a.last_mut().map_or(&mut [], |a| &mut a[..]), &mut b[0])
        }
        let (above, own) = two(l, my);
        let mut chroma = [two(cb, my), two(cr, my)];
        let qps = |a: usize| -> [i32; 3] { std::array::from_fn(|c| self.qp(a, c)) };
        for mbx in 0..self.w {
            let addr = my * self.w + mbx;
            let m = &self.mbs[addr];
            if m.slice == 0 {
                continue;
            }
            let sl = &self.slices[m.slice as usize - 1];
            if sl.disable_idc == 1 {
                continue;
            }
            // 8.7: the edges with the macroblocks to the left and above, unless they are lost or, with
            // disable_deblocking_filter_idc 2, another slice's
            let near = |a: usize| Some(&self.mbs[a]).filter(|n| n.slice != 0 && (sl.disable_idc != 2 || n.slice == m.slice));
            let left = if mbx > 0 { near(addr - 1) } else { None };
            let top = if my > 0 { near(addr - self.w) } else { None };
            let qp = qps(addr);
            let mean = |a: usize| -> [i32; 3] {
                let n = qps(a);
                std::array::from_fn(|c| (n[c] + qp[c] + 1) >> 1)
            };
            let [mut up, mut level] = Self::bs_inside(m);
            let (mut qp_up, mut qp_level) = (qp, qp);
            up[0] = left.map_or([0; 4], |n| {
                qp_up = mean(addr - 1);
                Self::bs_between(n, m, 0)
            });
            level[0] = top.map_or([0; 4], |n| {
                qp_level = mean(addr - self.w);
                Self::bs_between(n, m, 1)
            });
            if up == [[0; 4]; 4] && level == [[0; 4]; 4] {
                continue;
            }
            let (x0, cx0) = (mbx * 16, mbx * 8);
            for (e, &bs) in up.iter().enumerate() {
                if m.t8x8 && e % 2 == 1 {
                    continue;
                }
                if let Some(g) = edge_of(bs, if e == 0 { qp_up[0] } else { qp[0] }, sl, false) {
                    simd::h264_edge_v(&mut own[x0 + e * 4 - 4..], stride, &g);
                }
            }
            for (e, &bs) in level.iter().enumerate() {
                if m.t8x8 && e % 2 == 1 {
                    continue;
                }
                let Some(g) = edge_of(bs, if e == 0 { qp_level[0] } else { qp[0] }, sl, false) else { continue };
                if e == 0 {
                    simd::h264_edge_h(&mut above[12 * stride + x0..], &mut own[x0..], stride, &g);
                } else {
                    let (p, q) = own.split_at_mut(e * 4 * stride);
                    simd::h264_edge_h(&mut p[(e * 4 - 4) * stride + x0..], &mut q[x0..], stride, &g);
                }
            }
            // chroma: its edges 0 and 4 with the bS of luma's 0 and 8
            for (c, (above, own)) in chroma.iter_mut().enumerate() {
                for e in 0..2 {
                    if let Some(g) = edge_of(up[e * 2], if e == 0 { qp_up[1 + c] } else { qp[1 + c] }, sl, true) {
                        simd::h264_chroma_edge_v(&mut own[cx0 + e * 4 - 2..], cstride, &g);
                    }
                }
                if let Some(g) = edge_of(level[0], qp_level[1 + c], sl, true) {
                    simd::h264_chroma_edge_h(&mut above[6 * cstride + cx0..], &mut own[cx0..], cstride, &g);
                }
                if let Some(g) = edge_of(level[2], qp[1 + c], sl, true) {
                    let (p, q) = own.split_at_mut(4 * cstride);
                    simd::h264_chroma_edge_h(&mut p[2 * cstride + cx0..], &mut q[cx0..], cstride, &g);
                }
            }
        }
    }

    /// Filters the edges of one macroblock (8.7): the left one and the inner vertical ones,
    /// then the upper one and the inner horizontal ones; luma, then chroma.
    fn macroblock(&self, wins: &mut [Win], addr: usize) {
        let d = self;
        let (mbs, mbaff, cat, cw, chh) = (self.mbs, self.mbaff, self.cat, self.cw, self.chh);
        let m = &mbs[addr];
        if m.slice == 0 {
            return;
        }
        let sl = self.slices[m.slice as usize - 1];
        if sl.disable_idc == 1 {
            return;
        }
        // where the macroblock is (6.4.1), in picture rows
        let (mbx, x0, y0, dy, first_row) = if mbaff {
            let pair = addr / 2;
            let (px, py) = (pair % d.w, pair / d.w);
            let bottom = addr % 2;
            if m.field {
                (px, px * 16, py * 32 + bottom, 2, py == 0)
            } else {
                (px, px * 16, py * 32 + bottom * 16, 1, py == 0 && bottom == 0)
            }
        } else {
            let (mx, my) = (addr % d.w, addr / d.w);
            (mx, mx * 16, my * 16, 1, my == 0)
        };
        // the macroblocks to the left and above, for disable_deblocking_filter_idc 2 and for
        // macroblocks of lost slices
        let filter_left = mbx > 0 && {
            let la = if mbaff { 2 * (addr / 2) - 2 } else { addr - 1 };
            let lm = &mbs[la];
            lm.slice != 0 && (sl.disable_idc != 2 || lm.slice == m.slice)
        };
        let filter_top = !first_row && {
            let ta = if mbaff {
                if !m.field && addr % 2 == 1 {
                    addr - 1
                } else {
                    2 * (addr / 2 - d.w)
                }
            } else {
                addr - d.w
            };
            let tm = &mbs[ta];
            tm.slice != 0 && (sl.disable_idc != 2 || tm.slice == m.slice)
        };
        let (fa, fb) = (sl.alpha_offset, sl.beta_offset);
        let qp_cur = [d.qp(addr, 0), if cat != 0 { d.qp(addr, 1) } else { 0 }, if cat != 0 { d.qp(addr, 2) } else { 0 }];
        // alpha, beta and indexA of an edge between macroblock pa and this one (8.7.2.2)
        let params = |pa: usize, plane: usize, sc: i32| -> (i32, i32, usize) {
            let qpav = (d.qp(pa, plane) + qp_cur[plane] + 1) >> 1;
            let ia = (qpav + fa).clamp(0, 51) as usize;
            let ib = (qpav + fb).clamp(0, 51) as usize;
            (ALPHA[ia] as i32 * sc, BETA[ib] as i32 * sc, ia)
        };
        // whether a plane can be filtered at all: qPav of each edge is at most the largest qP of
        // the macroblock and its neighbours across its edges, and alpha and beta grow with their
        // index (Table 8-16), so when they are 0 there, no edge is filtered and its bS is not
        // needed (a picture of fine quantization skips the work)
        let mut near = [addr; 6];
        let mut nn = 1;
        if mbaff {
            near[0] = addr & !1;
            near[1] = addr | 1;
            nn = 2;
            if filter_left {
                near[nn] = 2 * (addr / 2) - 2;
                near[nn + 1] = 2 * (addr / 2) - 1;
                nn += 2;
            }
            if filter_top && addr / 2 >= d.w {
                near[nn] = 2 * (addr / 2 - d.w);
                near[nn + 1] = 2 * (addr / 2 - d.w) + 1;
                nn += 2;
            }
        } else {
            if filter_left {
                near[nn] = addr - 1;
                nn += 1;
            }
            if filter_top {
                near[nn] = addr - d.w;
                nn += 1;
            }
        }
        let planes = if cat == 1 || cat == 2 { 3 } else { 1 };
        let mut can = [false; 3];
        for (plane, c) in can.iter_mut().enumerate().take(planes) {
            let qmax = near[..nn].iter().map(|&a| d.qp(a, plane)).max().unwrap_or(0).max(qp_cur[plane]);
            *c = ALPHA[(qmax + fa).clamp(0, 51) as usize] != 0 && BETA[(qmax + fb).clamp(0, 51) as usize] != 0;
        }
        if !can.iter().any(|&c| c) {
            return;
        }

        // ---- luma ----
        let max_y = (1i32 << d.depth_y) - 1;
        let sc_y = 1 << (d.depth_y - 8);
        let luma_edges: &[usize] = if m.t8x8 { &[0, 8] } else { &[0, 4, 8, 12] };
        // the bS of each set of samples, kept for chroma: [edge / 4][row or column]
        let mut bs_v = [[0u8; 16]; 4];
        let mut bs_h = [[0u8; 16]; 4];
        let mut bs_top2 = [[0u8; 16]; 2];
        for xe in [0usize, 4, 8, 12] {
            if xe == 0 && !filter_left {
                continue;
            }
            let filtered = can[0] && luma_edges.contains(&xe);
            // bS is the same over 4 rows (one 4x4 block on each side), except at the left edge
            // in an MBAFF frame, where the rows to the left can lie in either macroblock of a pair
            let n = if xe == 0 && mbaff { 1 } else { 4 };
            let mut lanes = Lanes::default();
            for k in (0..16).step_by(n) {
                let y = y0 + dy * k;
                let q = Loc { addr, xw: xe, yw: k };
                let p = if xe == 0 { d.at(x0 - 1, y, 16, 16) } else { Loc { addr, xw: xe - 1, yw: k } };
                let bs = d.bs(p, q, xe == 0, true);
                bs_v[xe / 4][k..k + n].fill(bs);
                if bs == 0 || !filtered {
                    continue;
                }
                let (alpha, beta, ia) = params(p.addr, 0, sc_y);
                if alpha == 0 || beta == 0 {
                    continue;
                }
                let tc0 = if bs < 4 { TC0[ia][bs as usize - 1] as i32 * sc_y } else { 0 };
                for j in k..k + n {
                    lanes.set(j, bs, alpha, beta, tc0);
                }
            }
            if lanes.any() {
                let rows: [usize; 16] = std::array::from_fn(|j| y0 + dy * j);
                edge_v(&mut wins[0], x0 + xe, &rows, 16, &lanes, false, max_y);
            }
        }
        // horizontal edges; the upper one in field mode twice when a frame macroblock sits under
        // a field pair (8.7, step 3c)
        let top_field_pair = mbaff && !m.field && addr.is_multiple_of(2) && filter_top && mbs[addr - 2 * d.w + 1].field;
        let mut hedges = [(0usize, 0usize, false); 5];
        let mut nh = 0;
        let mut push = |e: (usize, usize, bool)| {
            hedges[nh] = e;
            nh += 1;
        };
        if filter_top {
            if top_field_pair {
                push((0, 2, true));
                push((1, 2, true));
            } else {
                push((0, dy, false));
            }
        }
        for ye in [4usize, 8, 12] {
            push((ye, dy, false));
        }
        for &(ye, edy, special) in &hedges[..nh] {
            let filtered = can[0] && (ye < 2 || luma_edges.contains(&ye));
            // q0's row and p0's row (8-444, 8-445)
            let yq = y0 + edy * ye - (ye % 2);
            let yp = yq - edy;
            // bS is the same over 4 columns
            let mut lanes = Lanes::default();
            for k in (0..16).step_by(4) {
                let x = x0 + k;
                let q = Loc { addr, xw: k, yw: if special { 0 } else { ye } };
                let p = if ye < 2 { d.at(x, yp, 16, 16) } else { Loc { addr, xw: k, yw: ye - 1 } };
                let bs = d.bs(p, q, ye < 2, false);
                if special {
                    bs_top2[ye][k..k + 4].fill(bs);
                } else {
                    bs_h[ye / 4][k..k + 4].fill(bs);
                }
                if bs == 0 || !filtered {
                    continue;
                }
                let (alpha, beta, ia) = params(p.addr, 0, sc_y);
                if alpha == 0 || beta == 0 {
                    continue;
                }
                let tc0 = if bs < 4 { TC0[ia][bs as usize - 1] as i32 * sc_y } else { 0 };
                for j in k..k + 4 {
                    lanes.set(j, bs, alpha, beta, tc0);
                }
            }
            if lanes.any() {
                edge_h(&mut wins[0], x0, yq, edy, 16, &lanes, false, max_y);
            }
        }

        // ---- chroma ----
        if cat != 1 && cat != 2 {
            return;
        }
        let max_c = (1i32 << d.depth_c) - 1;
        let sc_c = 1 << (d.depth_c - 8);
        let (cx0, cy0) = if mbaff {
            let pair = addr / 2;
            let (px, py) = (pair % d.w, pair / d.w);
            let bottom = addr % 2;
            (px * cw, py * 2 * chh + if m.field { bottom } else { bottom * chh })
        } else {
            (mbx * cw, (addr / d.w) * chh)
        };
        // the luma row whose bS a chroma row takes: the same field's (8.7.2)
        let lrow = |k: usize| -> usize {
            if cat == 2 {
                k
            } else if mbaff && !m.field {
                4 * (k / 2) + k % 2
            } else {
                2 * k
            }
        };
        let mut cedges = [(0usize, 0usize, false); 5];
        let mut nc = 0;
        if filter_top {
            if top_field_pair {
                cedges[0] = (0, 2, true);
                cedges[1] = (1, 2, true);
                nc = 2;
            } else {
                cedges[0] = (0, dy, false);
                nc = 1;
            }
        }
        cedges[nc] = (4, dy, false);
        nc += 1;
        if cat == 2 {
            cedges[nc] = (8, dy, false);
            cedges[nc + 1] = (12, dy, false);
            nc += 2;
        }
        for plane in 1..3 {
            if !can[plane] {
                continue;
            }
            let win = &mut wins[plane];
            for xe in [0usize, 4] {
                if xe == 0 && !filter_left {
                    continue;
                }
                let mut last = (usize::MAX, (0, 0, 0));
                let mut lanes = Lanes::default();
                let mut rows = [0usize; 16];
                for k in 0..chh {
                    let bs = bs_v[xe / 2][lrow(k)];
                    if bs == 0 {
                        continue;
                    }
                    let y = cy0 + dy * k;
                    let pa = if xe == 0 { d.at(cx0 - 1, y, cw, chh).addr } else { addr };
                    if last.0 != pa {
                        last = (pa, params(pa, plane, sc_c));
                    }
                    let (alpha, beta, ia) = last.1;
                    if alpha == 0 || beta == 0 {
                        continue;
                    }
                    let tc0 = if bs < 4 { TC0[ia][bs as usize - 1] as i32 * sc_c } else { 0 };
                    lanes.set(k, bs, alpha, beta, tc0);
                    rows[k] = y;
                }
                if lanes.any() {
                    edge_v(win, cx0 + xe, &rows, chh, &lanes, true, max_c);
                }
            }
            for &(ye, edy, special) in &cedges[..nc] {
                let yq = cy0 + edy * ye - (ye % 2);
                let yp = yq - edy;
                // the luma edge whose bS is taken
                let le = if special || cat == 2 { ye } else { ye * 2 };
                let pa = if ye < 2 { d.at(cx0, yp, cw, chh).addr } else { addr };
                let (alpha, beta, ia) = params(pa, plane, sc_c);
                if alpha == 0 || beta == 0 {
                    continue;
                }
                let mut lanes = Lanes::default();
                for k in 0..cw {
                    let bs = if special { bs_top2[ye][k * 2] } else { bs_h[le / 4][k * 2] };
                    if bs == 0 {
                        continue;
                    }
                    let tc0 = if bs < 4 { TC0[ia][bs as usize - 1] as i32 * sc_c } else { 0 };
                    lanes.set(k, bs, alpha, beta, tc0);
                }
                if lanes.any() {
                    edge_h(win, cx0, yq, edy, cw, &lanes, true, max_c);
                }
            }
        }
    }
}
