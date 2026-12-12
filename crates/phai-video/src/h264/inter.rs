//! Inter prediction (8.4): the motion vectors predicted from the neighbours (8.4.1.3), P_Skip
//! (8.4.1.1), direct prediction, spatial and temporal (8.4.1.2), the reference picture of a
//! partition (8.4.2.1), quarter-sample luma and eighth-sample chroma interpolation (8.4.2.2)
//! and weighted prediction (8.4.2.3, 8.4.3).

use super::mb;
use super::pic::{ref_id, Coding, MbMotion, Mv, SharedPic};
use super::slice;
use super::slicedec::{mb_part, sub_part_blocks, Ctx, MbParse, B8_RASTER};
use super::Error;

fn bad(w: &'static str) -> Error {
    Error::Bad(w)
}

/// A neighbouring partition's motion for one list (8.4.1.3.2).
#[derive(Clone, Copy)]
struct Nb {
    avail: bool,
    r: i32,
    mv: [i32; 2],
}

const NONE: Nb = Nb { avail: false, r: -1, mv: [0, 0] };

/// vertMvScale (Table 8-8).
const ONE_TO_ONE: u8 = 0;
const FRM_TO_FLD: u8 = 1;
const FLD_TO_FRM: u8 = 2;

/// PicCodingStruct (Table 8-7).
const FLD: u8 = 0;
const FRM: u8 = 1;
const AFRM: u8 = 2;

/// The co-located partition's motion (8.4.1.2.1).
struct Col {
    mv: [i32; 2],
    r: i32,
    /// the picture it referred to (`ref_id`)
    pic: u32,
    vert: u8,
}

/// Spatial direct prediction's reference indices and motion vectors for the macroblock, and
/// directZeroPredictionFlag (8.4.1.2.2).
#[derive(Clone, Copy)]
struct Spatial {
    refs: [i32; 2],
    mv: [[i32; 2]; 2],
    zero: bool,
}

fn median(a: i32, b: i32, c: i32) -> i32 {
    a.min(b).max(a.max(b).min(c))
}

/// One component's weights: logWD, w0, w1, o0, o1 (8.4.3).
#[derive(Clone, Copy)]
struct Wp {
    log_wd: i32,
    w: [i32; 2],
    o: [i32; 2],
}

/// The sample prediction of one component (8.4.2.3): `p` the two lists' samples, `used` which
/// lists predict, `wp` the weights when weighted prediction applies.
#[inline(always)]
fn weigh(p0: i32, p1: i32, used: u8, wp: Option<Wp>, max: i32) -> i32 {
    match wp {
        None => match used {
            1 => p0,
            2 => p1,
            _ => (p0 + p1 + 1) >> 1,
        },
        Some(wp) => {
            let one = |p: i32, l: usize| {
                if wp.log_wd >= 1 {
                    ((p * wp.w[l] + (1 << (wp.log_wd - 1))) >> wp.log_wd) + wp.o[l]
                } else {
                    p * wp.w[l] + wp.o[l]
                }
            };
            let v = match used {
                1 => one(p0, 0),
                2 => one(p1, 1),
                _ => ((p0 * wp.w[0] + p1 * wp.w[1] + (1 << wp.log_wd)) >> (wp.log_wd + 1)) + ((wp.o[0] + wp.o[1] + 1) >> 1),
            };
            v.clamp(0, max)
        }
    }
}

/// Writes a row of a prediction: from list 0, list 1 or both (`used`), with weights or the
/// default average (8.4.2.3), into the picture.
#[inline(always)]
fn put_row(d: &mut [u16], p0: &[i32], p1: &[i32], used: u8, wp: Option<Wp>, max: i32) {
    let n = d.len();
    let (p0, p1) = (&p0[..n], &p1[..n]);
    match (wp, used) {
        (None, 1) => {
            for i in 0..n {
                d[i] = p0[i] as u16;
            }
        }
        (None, 2) => {
            for i in 0..n {
                d[i] = p1[i] as u16;
            }
        }
        (None, _) => {
            for i in 0..n {
                d[i] = ((p0[i] + p1[i] + 1) >> 1) as u16;
            }
        }
        _ => {
            for i in 0..n {
                d[i] = weigh(p0[i], p1[i], used, wp, max) as u16;
            }
        }
    }
}

/// The plane of a reference picture as one prediction sees it: a frame, or one field of it
/// (every other row from `row0`).
struct RefPlane<'p> {
    p: &'p SharedPic,
    c: usize,
    w: i32,
    h: i32,
    row0: usize,
    rstep: usize,
    /// 8-bit samples (the filters of simd.rs).
    depth8: bool,
}

impl RefPlane<'_> {
    #[inline(always)]
    fn row(&self, y: i32) -> &[u16] {
        let y = y.clamp(0, self.h - 1) as usize;
        self.p.row(self.c, self.row0 + y * self.rstep)
    }
}

/// The 6-tap filter (8-241) over whole rows: d[i] from the six rows s at i.
#[inline(always)]
fn tap_rows(d: &mut [i32], s: [&[i32]; 6]) {
    let n = d.len();
    let (a, b, c, e, f, g) = (&s[0][..n], &s[1][..n], &s[2][..n], &s[3][..n], &s[4][..n], &s[5][..n]);
    for i in 0..n {
        d[i] = a[i] - 5 * b[i] + 20 * c[i] + 20 * e[i] - 5 * f[i] + g[i];
    }
}

/// d[i] = Clip1((s[i] + round) >> shift) over a row.
#[inline(always)]
fn clip_row(d: &mut [i32], s: &[i32], round: i32, shift: u32, max: i32) {
    let s = &s[..d.len()];
    for (d, &v) in d.iter_mut().zip(s) {
        *d = ((v + round) >> shift).clamp(0, max);
    }
}

/// d[i] = (a[i] + b[i] + 1) >> 1 over a row (8-250 to 8-261).
#[inline(always)]
fn avg_row(d: &mut [i32], a: &[i32], b: &[i32]) {
    let n = d.len();
    let (a, b) = (&a[..n], &b[..n]);
    for i in 0..n {
        d[i] = (a[i] + b[i] + 1) >> 1;
    }
}

/// 8.4.2.2.1 for a block of w x h samples at the full-sample position (xi, yi) with the
/// quarter-sample fraction (fx, fy), into `out` (w wide). Each step works on whole rows.
#[allow(clippy::too_many_arguments)]
fn luma_block(r: &RefPlane, xi: i32, yi: i32, fx: i32, fy: i32, w: usize, h: usize, max: i32, out: &mut [i32]) {
    if max == 255 && (w == 4 || w == 8 || w == 16) && h <= 16 {
        // 8-bit samples: the window copied as it is, the filters by simd.rs
        let mut win: crate::simd::H264Win = [0; crate::simd::H264_LWS * 21];
        let ww = w + 5;
        let x0 = xi - 2;
        let inside = x0 >= 0 && x0 + ww as i32 <= r.w;
        for j in 0..h + 5 {
            let row = r.row(yi - 2 + j as i32);
            let dst = &mut win[j * crate::simd::H264_LWS..j * crate::simd::H264_LWS + ww];
            if inside {
                dst.copy_from_slice(&row[x0 as usize..x0 as usize + ww]);
            } else {
                for (k, d) in dst.iter_mut().enumerate() {
                    *d = row[(x0 + k as i32).clamp(0, r.w - 1) as usize];
                }
            }
        }
        crate::simd::h264_luma8(&win, w, h, fx, fy, out);
        return;
    }
    // the samples around the block, positions clipped to the picture (8-239, 8-240): row j of
    // the window is the picture's row yi - 2 + j, column k its column xi - 2 + k
    let ww = w + 5;
    let mut win = [0i32; 21 * 21];
    let x0 = xi - 2;
    let inside = x0 >= 0 && x0 + ww as i32 <= r.w;
    for j in 0..h + 5 {
        let row = r.row(yi - 2 + j as i32);
        let dst = &mut win[j * ww..j * ww + ww];
        if inside {
            for (d, s) in dst.iter_mut().zip(&row[x0 as usize..x0 as usize + ww]) {
                *d = *s as i32;
            }
        } else {
            for (k, d) in dst.iter_mut().enumerate() {
                *d = row[(x0 + k as i32).clamp(0, r.w - 1) as usize] as i32;
            }
        }
    }
    // G at (x + dx, y + dy), row y
    let g = |dx: usize, dy: usize, y: usize| &win[(y + 2 + dy) * ww + 2 + dx..(y + 2 + dy) * ww + 2 + dx + w];
    if fx == 0 && fy == 0 {
        for y in 0..h {
            out[y * w..y * w + w].copy_from_slice(g(0, 0, y));
        }
        return;
    }
    let need_j = (fx == 2 && fy != 0) || (fy == 2 && fx != 0);
    let need_b = fx != 0 && fy != 2;
    let need_h = fy != 0 && fx != 2;
    // b1: the horizontal half samples before rounding, rows of the window (all of them for j,
    // the block's rows and one below for b)
    let mut b1 = [0i32; 16 * 21];
    if need_j || need_b {
        let rows = if need_j { 0..h + 5 } else { 2..h + 3 + (fy == 3) as usize };
        for j in rows {
            let s = &win[j * ww..j * ww + ww];
            tap_rows(&mut b1[j * w..j * w + w], [&s[0..], &s[1..], &s[2..], &s[3..], &s[4..], &s[5..]]);
        }
    }
    // bq: b (8-243) on the block's rows and one below
    let mut bq = [0i32; 16 * 17];
    if need_b {
        for y in 0..h + (fy == 3) as usize {
            clip_row(&mut bq[y * w..y * w + w], &b1[(y + 2) * w..], 16, 5, max);
        }
    }
    // hq: h (8-244) on the block's rows, one column more to the right (m)
    let hw = w + 1;
    let mut hq = [0i32; 16 * 17];
    if need_h {
        let mut t = [0i32; 17];
        for y in 0..h {
            let col = |k: usize| &win[(y + k) * ww + 2..(y + k) * ww + 2 + hw];
            tap_rows(&mut t[..hw], [col(0), col(1), col(2), col(3), col(4), col(5)]);
            clip_row(&mut hq[y * hw..y * hw + hw], &t[..hw], 16, 5, max);
        }
    }
    // jq: j (8-245, 8-247) from b1 down the columns
    let mut jq = [0i32; 16 * 16];
    if need_j {
        let mut t = [0i32; 16];
        for y in 0..h {
            let row = |k: usize| &b1[(y + k) * w..(y + k) * w + w];
            tap_rows(&mut t[..w], [row(0), row(1), row(2), row(3), row(4), row(5)]);
            clip_row(&mut jq[y * w..y * w + w], &t[..w], 512, 10, max);
        }
    }
    let b = |dy: usize, y: usize| &bq[(y + dy) * w..(y + dy) * w + w];
    let hh = |dx: usize, y: usize| &hq[y * hw + dx..y * hw + dx + w];
    let jj = |y: usize| &jq[y * w..y * w + w];
    // Table 8-12: each fraction's samples, a row at a time
    for y in 0..h {
        let d = &mut out[y * w..y * w + w];
        match (fx, fy) {
            (1, 0) => avg_row(d, g(0, 0, y), b(0, y)),
            (2, 0) => d.copy_from_slice(b(0, y)),
            (3, 0) => avg_row(d, g(1, 0, y), b(0, y)),
            (0, 1) => avg_row(d, g(0, 0, y), hh(0, y)),
            (0, 2) => d.copy_from_slice(hh(0, y)),
            (0, 3) => avg_row(d, g(0, 1, y), hh(0, y)),
            (1, 1) => avg_row(d, b(0, y), hh(0, y)),
            (3, 1) => avg_row(d, b(0, y), hh(1, y)),
            (1, 3) => avg_row(d, hh(0, y), b(1, y)),
            (3, 3) => avg_row(d, hh(1, y), b(1, y)),
            (2, 2) => d.copy_from_slice(jj(y)),
            (2, 1) => avg_row(d, b(0, y), jj(y)),
            (2, 3) => avg_row(d, jj(y), b(1, y)),
            (1, 2) => avg_row(d, hh(0, y), jj(y)),
            _ => avg_row(d, jj(y), hh(1, y)), // (3, 2)
        }
    }
}

/// 8.4.2.2.2 for a block of w x h chroma samples at (xi, yi) with the eighth-sample fraction
/// (fx, fy), into `out` (w wide).
#[allow(clippy::too_many_arguments)]
fn chroma_block(r: &RefPlane, xi: i32, yi: i32, fx: i32, fy: i32, w: usize, h: usize, out: &mut [i32]) {
    if r.depth8 && (w == 2 || w == 4 || w == 8) && h <= 16 {
        // 8-bit samples: the window copied as it is, the filter by simd.rs
        use crate::simd::H264_CWS;
        let mut win: crate::simd::H264CWin = [0; H264_CWS * 17];
        let ww = w + 1;
        let inside = xi >= 0 && xi + ww as i32 <= r.w;
        for j in 0..h + 1 {
            let row = r.row(yi + j as i32);
            let dst = &mut win[j * H264_CWS..j * H264_CWS + ww];
            if inside {
                dst.copy_from_slice(&row[xi as usize..xi as usize + ww]);
            } else {
                for (k, d) in dst.iter_mut().enumerate() {
                    *d = row[(xi + k as i32).clamp(0, r.w - 1) as usize];
                }
            }
        }
        crate::simd::h264_chroma8(&win, w, h, fx, fy, out);
        return;
    }
    let mut win = [0i32; 17 * 17];
    let ww = w + 1;
    let inside = xi >= 0 && xi + ww as i32 <= r.w;
    for j in 0..h + 1 {
        let row = r.row(yi + j as i32);
        let dst = &mut win[j * ww..j * ww + ww];
        if inside {
            for (d, s) in dst.iter_mut().zip(&row[xi as usize..xi as usize + ww]) {
                *d = *s as i32;
            }
        } else {
            for (k, d) in dst.iter_mut().enumerate() {
                *d = row[(xi + k as i32).clamp(0, r.w - 1) as usize] as i32;
            }
        }
    }
    // 8-266
    let (a, bb, c, d) = ((8 - fx) * (8 - fy), fx * (8 - fy), (8 - fx) * fy, fx * fy);
    for y in 0..h {
        let t = &win[y * ww..y * ww + ww];
        let u = &win[(y + 1) * ww..(y + 1) * ww + ww];
        let (t0, t1, u0, u1) = (&t[..w], &t[1..w + 1], &u[..w], &u[1..w + 1]);
        let o = &mut out[y * w..y * w + w];
        for x in 0..w {
            o[x] = (a * t0[x] + bb * t1[x] + c * u0[x] + d * u1[x] + 32) >> 6;
        }
    }
}

impl<'a, 'b> Ctx<'a, 'b> {
    /// The motion of the neighbour holding (xn, yn), relative to the current macroblock, for
    /// one list (8.4.1.3.2), its vertical vector and index brought to the current macroblock's
    /// frame or field units (8-217 to 8-220).
    fn nb(&self, list: usize, xn: i32, yn: i32) -> Nb {
        let Some((a, xw, yw)) = self.locate(xn, yn, 16, 16) else { return NONE };
        let b4 = (yw / 4 * 4 + xw / 4) as usize;
        let m = if a == self.addr {
            // a partition of the current macroblock not yet decoded is not available
            if self.mvdone & (1 << b4) == 0 {
                return NONE;
            }
            &self.cur
        } else {
            &self.mbs[a]
        };
        if m.intra {
            return Nb { avail: true, r: -1, mv: [0, 0] };
        }
        let mut r = m.ref_idx[list][(yw / 8 * 2 + xw / 8) as usize] as i32;
        if r < 0 {
            return Nb { avail: true, r: -1, mv: [0, 0] };
        }
        let mv = m.mv[list][b4];
        let mut my = mv.y as i32;
        if self.field && !m.field {
            my /= 2;
            r *= 2;
        } else if !self.field && m.field {
            my *= 2;
            r >>= 1;
        }
        Nb { avail: true, r, mv: [mv.x as i32, my] }
    }

    /// Neighbours A, B and C of the partition at (x, y) with predPartWidth `pw` (6.4.11.7), D
    /// taking C's place when C is not available (8-214).
    fn neighbours(&self, list: usize, x: i32, y: i32, pw: i32) -> [Nb; 3] {
        let a = self.nb(list, x - 1, y);
        let b = self.nb(list, x, y - 1);
        let mut c = self.nb(list, x + pw, y - 1);
        if !c.avail {
            c = self.nb(list, x - 1, y - 1);
        }
        [a, b, c]
    }

    /// The motion vector predictor (8.4.1.3, 8.4.1.3.1). `shape` 1/2 for the 16x8 partitions,
    /// 3/4 for the 8x16 ones, 0 otherwise.
    fn mvp(&self, nbs: [Nb; 3], r: i32, shape: u8) -> [i32; 2] {
        let [a, mut b, mut c] = nbs;
        match shape {
            1 if b.r == r => return b.mv,
            2 | 3 if a.r == r => return a.mv,
            4 if c.r == r => return c.mv,
            _ => {}
        }
        if !b.avail && !c.avail && a.avail {
            b = a;
            c = a;
        }
        let n = (a.r == r) as u8 + (b.r == r) as u8 + (c.r == r) as u8;
        if n == 1 {
            return if a.r == r {
                a.mv
            } else if b.r == r {
                b.mv
            } else {
                c.mv
            };
        }
        [median(a.mv[0], b.mv[0], c.mv[0]), median(a.mv[1], b.mv[1], c.mv[1])]
    }

    fn set_mv(&mut self, list: usize, blk: usize, bw: usize, bh: usize, mv: [i32; 2]) {
        let v = Mv::new(mv[0], mv[1]);
        for y in 0..bh {
            for x in 0..bw {
                self.cur.mv[list][blk + y * 4 + x] = v;
            }
        }
    }

    fn mark(&mut self, blk: usize, bw: usize, bh: usize) {
        for y in 0..bh {
            for x in 0..bw {
                self.mvdone |= 1 << (blk + y * 4 + x);
            }
        }
    }

    /// A skipped macroblock: P_Skip (8.4.1.1) or B_Skip (direct prediction).
    pub fn skip_mb(&mut self) -> Result<(), Error> {
        self.cur.intra = false;
        self.cur.skip = true;
        self.last_dqp = false;
        self.mvdone = 0;
        if self.slice_type == slice::B {
            self.cur.kind = mb::BSKIP;
            self.cur.direct = 15;
            let sp = self.spatial()?;
            for i in 0..4 {
                self.direct8(i, sp)?;
            }
        } else {
            self.cur.kind = mb::PSKIP;
            let nbs = self.neighbours(0, 0, 0, 16);
            let [a, b, _] = nbs;
            let mv = if !a.avail || !b.avail || (a.r == 0 && a.mv == [0, 0]) || (b.r == 0 && b.mv == [0, 0]) { [0, 0] } else { self.mvp(nbs, 0, 0) };
            self.cur.ref_idx[0] = [0; 4];
            self.set_mv(0, 0, 4, 4, mv);
            self.mark(0, 4, 4);
            self.predict(0, 0, 16, 16, [0, -1], [mv, [0, 0]])?;
        }
        self.finish_refs();
        Ok(())
    }

    /// The motion and prediction of a coded inter macroblock (8.4.1, 8.4.2).
    pub fn inter_mb(&mut self, p: &MbParse) -> Result<(), Error> {
        self.mvdone = 0;
        let ty = p.ty;
        match ty.kind {
            mb::BDIRECT => {
                let sp = self.spatial()?;
                for i in 0..4 {
                    self.direct8(i, sp)?;
                }
            }
            mb::P8X8 | mb::B8X8 => {
                let b_slice = self.slice_type == slice::B;
                let subs: [(u8, u8, u8, u8); 4] = {
                    let mut s = [(1, 8, 8, 1); 4];
                    for i in 0..4 {
                        s[i] = mb::sub_type(b_slice, p.sub[i] as u32).ok_or(bad("h264: sub_mb_type out of range"))?;
                    }
                    s
                };
                let sp = if subs.iter().any(|s| s.3 == 0) { self.spatial()? } else { None };
                for (i, &(n, w, h, pred)) in subs.iter().enumerate() {
                    if pred == 0 {
                        self.direct8(i, sp)?;
                        continue;
                    }
                    let refs = [p.ref_idx[0][i] as i32, p.ref_idx[1][i] as i32];
                    for j in 0..n as usize {
                        let (off, bw, bh) = sub_part_blocks(w, h, j);
                        let blk = B8_RASTER[i] + off;
                        let (x, y) = ((blk % 4) * 4, (blk / 4) * 4);
                        let mut mvs = [[0; 2]; 2];
                        for l in 0..2 {
                            if pred & (1 << l) == 0 {
                                continue;
                            }
                            let nbs = self.neighbours(l, x as i32, y as i32, w as i32);
                            let m = self.mvp(nbs, refs[l], 0);
                            mvs[l] = [m[0] + p.mvd[l][blk][0], m[1] + p.mvd[l][blk][1]];
                            self.set_mv(l, blk, bw, bh, mvs[l]);
                        }
                        self.mark(blk, bw, bh);
                        let r = [if pred & 1 != 0 { refs[0] } else { -1 }, if pred & 2 != 0 { refs[1] } else { -1 }];
                        self.predict(x, y, bw * 4, bh * 4, r, mvs)?;
                    }
                }
            }
            _ => {
                for i in 0..ty.num_parts() {
                    let (blk, bw, bh) = mb_part(ty.part, i);
                    let (x, y) = ((blk % 4) * 4, (blk / 4) * 4);
                    let shape = match ty.part {
                        mb::P16X8 => 1 + i as u8,
                        mb::P8X16 => 3 + i as u8,
                        _ => 0,
                    };
                    let pred = ty.pred[i];
                    let mut mvs = [[0; 2]; 2];
                    let mut r = [-1; 2];
                    for l in 0..2 {
                        if pred & (1 << l) == 0 {
                            continue;
                        }
                        r[l] = p.ref_idx[l][i] as i32;
                        let nbs = self.neighbours(l, x as i32, y as i32, bw as i32 * 4);
                        let m = self.mvp(nbs, r[l], shape);
                        mvs[l] = [m[0] + p.mvd[l][blk][0], m[1] + p.mvd[l][blk][1]];
                        self.set_mv(l, blk, bw, bh, mvs[l]);
                    }
                    self.mark(blk, bw, bh);
                    self.predict(x, y, bw * 4, bh * 4, r, mvs)?;
                }
            }
        }
        self.finish_refs();
        Ok(())
    }

    /// The pictures referred to, kept for deblocking and for later direct prediction.
    fn finish_refs(&mut self) {
        for l in 0..2 {
            for b in 0..4 {
                let r = self.cur.ref_idx[l][b];
                self.cur.ref_pic[l][b] = if r < 0 { 0 } else { self.ref_ident(l, r as i32) };
            }
        }
    }

    /// The identity of the picture reference index `r` of list `l` refers to (a field for a
    /// field macroblock of an MBAFF frame, 8.4.2.1).
    fn ref_ident(&self, l: usize, r: i32) -> u32 {
        if self.mbaff && self.field {
            match self.lists[l].get(r as usize / 2) {
                Some(e) => {
                    let par = if r % 2 == 0 { self.bottom } else { !self.bottom };
                    ref_id(e.store, 1 + par as u8)
                }
                None => 0,
            }
        } else {
            self.lists[l].get(r as usize).map_or(0, |e| e.id())
        }
    }

    /// PicOrderCnt of the current picture, or of the current macroblock's field in an MBAFF
    /// frame (currPicOrField).
    fn cur_poc_of(&self) -> i32 {
        if self.field_pic {
            self.cur_poc[(self.structure == 2) as usize]
        } else if self.mbaff && self.field {
            self.cur_poc[self.bottom as usize]
        } else {
            self.cur_poc[0].min(self.cur_poc[1])
        }
    }

    /// PicOrderCnt of the picture reference index `r` of list `l` refers to, and whether it is
    /// a long-term reference.
    fn ref_poc(&self, l: usize, r: i32) -> Result<(i32, bool), Error> {
        if self.mbaff && self.field && !self.field_pic {
            let e = self.lists[l].get(r as usize / 2).ok_or(bad("h264: reference index beyond the list"))?;
            let par = if r % 2 == 0 { self.bottom } else { !self.bottom };
            Ok((e.field_poc[par as usize], e.long))
        } else {
            let e = self.lists[l].get(r as usize).ok_or(bad("h264: reference index beyond the list"))?;
            Ok((e.poc, e.long))
        }
    }

    /// DistScaleFactor (8-197, 8-198) of the current picture between pic0 and pic1.
    fn dist_scale(cur: i32, poc0: i32, poc1: i32) -> i32 {
        let tb = (cur - poc0).clamp(-128, 127);
        let td = (poc1 - poc0).clamp(-128, 127);
        let tx = (16384 + (td / 2).abs()) / td;
        ((tb * tx + 32) >> 6).clamp(-1024, 1023)
    }

    /// The co-located partition of the 4x4 block at (xcol, ycol) (8.4.1.2.1).
    fn colocated(&self, xcol: usize, ycol: usize) -> Result<Col, Error> {
        let l1 = self.lists[1].first().ok_or(bad("h264: reference list 1 is empty"))?;
        let pic: &SharedPic = &l1.pic;
        let w = self.wmbs;
        let addr = self.addr;
        let cur_ps = if self.field_pic {
            FLD
        } else if self.mbaff {
            AFRM
        } else {
            FRM
        };
        // colPic (Table 8-6)
        let frame_poc = self.cur_poc[0].min(self.cur_poc[1]);
        let top_closer = (l1.field_poc[0] - frame_poc).abs() < (l1.field_poc[1] - frame_poc).abs();
        let (col_ps, par) = match pic.coding {
            Coding::Fields => {
                let par = if self.field_pic {
                    (l1.structure == 2) as usize
                } else if self.field {
                    addr & 1
                } else {
                    (!top_closer) as usize
                };
                (FLD, par)
            }
            Coding::Mbaff => (AFRM, 0),
            Coding::Frame => (FRM, 0),
        };
        let motion = |a: usize| -> Option<&MbMotion> {
            if col_ps == FLD {
                let half = pic.motion_len() / 2;
                pic.motion_at(if par == 1 { half + a } else { a })
            } else {
                pic.motion_at(a)
            }
        };
        let field_at = |a: usize| motion(a).is_some_and(|m| m.field);
        // mbAddrCol, yM and vertMvScale (Table 8-8)
        let (mb_col, ym, vert) = match (cur_ps, col_ps) {
            (FLD, FLD) | (FRM, FRM) => (addr, ycol, ONE_TO_ONE),
            (FLD, FRM) => (2 * w * (addr / w) + addr % w + w * (ycol / 8), (2 * ycol) % 16, FRM_TO_FLD),
            (FLD, AFRM) => {
                if !field_at(2 * addr) {
                    (2 * addr + ycol / 8, (2 * ycol) % 16, FRM_TO_FLD)
                } else {
                    (2 * addr + (self.structure == 2) as usize, ycol, ONE_TO_ONE)
                }
            }
            (FRM, FLD) => (w * (addr / (2 * w)) + addr % w, 8 * ((addr / w) % 2) + 4 * (ycol / 8), FLD_TO_FRM),
            (AFRM, FLD) => {
                if !self.field {
                    (addr / 2, 8 * (addr % 2) + 4 * (ycol / 8), FLD_TO_FRM)
                } else {
                    (addr / 2, ycol, ONE_TO_ONE)
                }
            }
            (AFRM, AFRM) => {
                let xf = field_at(addr);
                match (self.field, xf) {
                    (false, false) | (true, true) => (addr, ycol, ONE_TO_ONE),
                    (false, true) => (2 * (addr / 2) + (!top_closer) as usize, 8 * (addr % 2) + 4 * (ycol / 8), FLD_TO_FRM),
                    (true, false) => (2 * (addr / 2) + ycol / 8, (2 * ycol) % 16, FRM_TO_FLD),
                }
            }
            _ => return Err(bad("h264: the co-located picture is coded differently")),
        };
        let m = motion(mb_col).ok_or(bad("h264: the co-located macroblock is outside its picture"))?;
        if m.intra {
            return Ok(Col { mv: [0, 0], r: -1, pic: 0, vert });
        }
        let b8 = (ym / 8) * 2 + xcol / 8;
        let b4 = (ym / 4) * 4 + xcol / 4;
        let l = if m.ref_idx[0][b8] >= 0 { 0 } else { 1 };
        let mv = m.mv[l][b4];
        Ok(Col { mv: [mv.x as i32, mv.y as i32], r: m.ref_idx[l][b8] as i32, pic: m.ref_pic[l][b8], vert })
    }

    /// MapColToList0 (8.4.1.2.3): the lowest index of list 0 referring to the co-located
    /// partition's reference (or its frame, or its field of the current parity).
    fn map_col(&self, col: &Col) -> i32 {
        let store = col.pic >> 2;
        let s = col.pic & 3;
        let l0 = &self.lists[0];
        let found = match col.vert {
            ONE_TO_ONE => {
                if !self.field_pic && self.field {
                    l0.iter().position(|e| e.store == store).map(|i| (i as i32) * 2 + if s as usize == 1 + self.bottom as usize { 0 } else { 1 })
                } else {
                    l0.iter().position(|e| e.id() == col.pic).map(|i| i as i32)
                }
            }
            FRM_TO_FLD => {
                if !self.field_pic {
                    l0.iter().position(|e| e.id() == col.pic).map(|i| (i as i32) * 2)
                } else {
                    l0.iter().position(|e| e.store == store && e.structure == self.structure).map(|i| i as i32)
                }
            }
            _ => l0.iter().position(|e| e.store == store).map(|i| i as i32),
        };
        found.unwrap_or(0)
    }

    /// Spatial direct prediction's indices and vectors for the macroblock (8.4.1.2.2), or None
    /// when the slice uses temporal direct prediction.
    fn spatial(&self) -> Result<Option<Spatial>, Error> {
        if !self.h.direct_spatial {
            return Ok(None);
        }
        let mut refs = [-1; 2];
        let mut nbs = [[NONE; 3]; 2];
        for l in 0..2 {
            nbs[l] = self.neighbours(l, 0, 0, 16);
            let mp = |x: i32, y: i32| if x >= 0 && y >= 0 { x.min(y) } else { x.max(y) };
            refs[l] = mp(nbs[l][0].r, mp(nbs[l][1].r, nbs[l][2].r));
        }
        let zero = refs[0] < 0 && refs[1] < 0;
        if zero {
            refs = [0, 0];
        }
        let mut mv = [[0; 2]; 2];
        for l in 0..2 {
            if !zero && refs[l] >= 0 {
                mv[l] = self.mvp(nbs[l], refs[l], 0);
            }
        }
        Ok(Some(Spatial { refs, mv, zero }))
    }

    /// Direct prediction of the 8x8 block `i` (8.4.1.2): its motion, kept, and its samples.
    fn direct8(&mut self, i: usize, sp: Option<Spatial>) -> Result<(), Error> {
        let b8 = B8_RASTER[i];
        let inference = self.sps.direct_8x8_inference;
        let n = if inference { 1 } else { 4 };
        for k in 0..n {
            let (blk, bw) = if inference { (b8, 2) } else { (b8 + [0, 1, 4, 5][k], 1) };
            let (x, y) = ((blk % 4) * 4, (blk / 4) * 4);
            // the co-located block: the outer corner with direct_8x8_inference_flag
            let (xc, yc) = if inference { ([0, 12, 0, 12][i], [0, 0, 12, 12][i]) } else { (x, y) };
            let col = self.colocated(xc, yc)?;
            let (refs, mvs) = match sp {
                Some(sp) => {
                    let l1_short = self.lists[1].first().is_some_and(|e| !e.long);
                    let col_zero = l1_short && col.r == 0 && (-1..=1).contains(&col.mv[0]) && (-1..=1).contains(&col.mv[1]);
                    let mut mvs = [[0; 2]; 2];
                    for l in 0..2 {
                        if !(sp.zero || sp.refs[l] < 0 || (sp.refs[l] == 0 && col_zero)) {
                            mvs[l] = sp.mv[l];
                        }
                    }
                    (sp.refs, mvs)
                }
                None => self.temporal(&col)?,
            };
            for l in 0..2 {
                self.set_mv(l, blk, bw, bw, mvs[l]);
                self.cur.ref_idx[l][i] = refs[l] as i8;
            }
            self.predict(x, y, bw * 4, bw * 4, refs, mvs)?;
        }
        self.mark(b8, 2, 2);
        Ok(())
    }

    /// Temporal direct prediction from the co-located partition (8.4.1.2.3).
    fn temporal(&self, col: &Col) -> Result<([i32; 2], [[i32; 2]; 2]), Error> {
        let r0 = if col.r < 0 { 0 } else { self.map_col(col) };
        let mut mvc = col.mv;
        match col.vert {
            FRM_TO_FLD => mvc[1] /= 2,
            FLD_TO_FRM => mvc[1] *= 2,
            _ => {}
        }
        let cur = self.cur_poc_of();
        let (poc0, long0) = self.ref_poc(0, r0)?;
        let (poc1, _) = self.ref_poc(1, 0)?;
        let mvs = if long0 || poc1 - poc0 == 0 {
            [mvc, [0, 0]]
        } else {
            let dsf = Self::dist_scale(cur, poc0, poc1);
            let m0 = [(dsf * mvc[0] + 128) >> 8, (dsf * mvc[1] + 128) >> 8];
            [m0, [m0[0] - mvc[0], m0[1] - mvc[1]]]
        };
        Ok(([r0, 0], mvs))
    }

    /// The reference plane of index `r` of list `l` (8.4.2.1): the picture, and its first row
    /// and row step (2 for a field).
    fn ref_plane_of(&self, l: usize, r: i32) -> Result<(&'a SharedPic, usize, usize), Error> {
        let lists = self.lists;
        let (e, row0, rstep) = if self.field_pic {
            let e = lists[l].get(r as usize).ok_or(bad("h264: reference index beyond the list"))?;
            (e, (e.structure == 2) as usize, 2)
        } else if self.mbaff && self.field {
            let e = lists[l].get(r as usize / 2).ok_or(bad("h264: reference index beyond the list"))?;
            let par = if r % 2 == 0 { self.bottom } else { !self.bottom };
            (e, par as usize, 2)
        } else {
            let e = lists[l].get(r as usize).ok_or(bad("h264: reference index beyond the list"))?;
            (e, 0, 1)
        };
        let p: &'a SharedPic = &e.pic;
        if p.w != self.pic.w || p.h != self.pic.h || p.cw != self.pic.cw || p.ch != self.pic.ch {
            return Err(bad("h264: a reference picture of another size"));
        }
        Ok((p, row0, rstep))
    }

    /// The weights of a partition (8.4.3), None for the default prediction; [luma, Cb, Cr].
    fn weights(&self, refs: [i32; 2]) -> Result<Option<[Wp; 3]>, Error> {
        let b_slice = self.slice_type == slice::B;
        let both = refs[0] >= 0 && refs[1] >= 0;
        let idc = self.pps.weighted_bipred_idc;
        if b_slice && idc == 2 && both {
            let cur = self.cur_poc_of();
            let (p0, lt0) = self.ref_poc(0, refs[0])?;
            let (p1, lt1) = self.ref_poc(1, refs[1])?;
            let mut w = [32, 32];
            if p1 - p0 != 0 && !lt0 && !lt1 {
                let dsf = Self::dist_scale(cur, p0, p1) >> 2;
                if (-64..=128).contains(&dsf) {
                    w = [64 - dsf, dsf];
                }
            }
            let wp = Wp { log_wd: 5, w, o: [0, 0] };
            return Ok(Some([wp; 3]));
        }
        let explicit = if b_slice { idc == 1 } else { self.pps.weighted_pred };
        if !explicit {
            return Ok(None);
        }
        let Some(t) = self.h.weights.as_ref() else { return Ok(None) };
        let mut out = [Wp { log_wd: t.luma_log2_denom as i32, w: [0; 2], o: [0; 2] }; 3];
        out[1].log_wd = t.chroma_log2_denom as i32;
        out[2].log_wd = t.chroma_log2_denom as i32;
        let sy = 1 << (self.depth_y - 8);
        let sc = 1 << (self.depth_c - 8);
        for l in 0..2 {
            if refs[l] < 0 {
                continue;
            }
            let idx = if self.mbaff && self.field { refs[l] >> 1 } else { refs[l] } as usize;
            let wt = t.w[l].get(idx).ok_or(bad("h264: no weight for a reference index"))?;
            out[0].w[l] = wt.luma.0;
            out[0].o[l] = wt.luma.1 * sy;
            for c in 0..2 {
                out[1 + c].w[l] = wt.chroma[c].0;
                out[1 + c].o[l] = wt.chroma[c].1 * sc;
            }
        }
        Ok(Some(out))
    }

    /// The inter prediction samples of a w x h block at (bx, by) of the current macroblock
    /// (8.4.2), written into the picture.
    #[allow(clippy::needless_range_loop)]
    pub fn predict(&mut self, bx: usize, by: usize, w: usize, h: usize, refs: [i32; 2], mvs: [[i32; 2]; 2]) -> Result<(), Error> {
        super::prof::stage!(4);
        let mut pl = [[0i32; 256]; 2];
        let mut pc = [[[0i32; 128]; 2]; 2];
        let chroma = self.cat == 1 || self.cat == 2;
        let (sw, sh) = if self.cat == 2 { (2, 1) } else { (2, 2) };
        let (wc, hc) = (w / sw, h / sh);
        let field_mb = self.field_pic || (self.mbaff && self.field);
        // the block's place in the reference's rows (a field's rows for a field macroblock)
        let xal = (self.x0 + bx) as i32;
        let yal = (if field_mb { self.mby * 16 } else { self.y0 } + by) as i32;
        let cur_par = if self.field_pic { (self.structure == 2) as i32 } else { self.bottom as i32 };
        let max_y = (1 << self.depth_y) - 1;
        let max_c = (1 << self.depth_c) - 1;
        let mut used = 0u8;
        for l in 0..2 {
            if refs[l] < 0 {
                continue;
            }
            used |= 1 << l;
            let (p, row0, rstep) = self.ref_plane_of(l, refs[l])?;
            let mv = mvs[l];
            let rp = RefPlane { p, c: 0, w: p.w as i32, h: (p.h / rstep) as i32, row0, rstep, depth8: self.depth_y == 8 };
            luma_block(&rp, xal + (mv[0] >> 2), yal + (mv[1] >> 2), mv[0] & 3, mv[1] & 3, w, h, max_y, &mut pl[l]);
            if chroma {
                // the chroma vector (8.4.1.4, Table 8-10)
                let mut my = mv[1];
                if self.cat == 1 && field_mb {
                    let rpar = row0 as i32;
                    if rpar == 0 && cur_par == 1 {
                        my += 2;
                    } else if rpar == 1 && cur_par == 0 {
                        my -= 2;
                    }
                }
                let xi = xal / sw as i32 + (mv[0] >> 3);
                let fx = mv[0] & 7;
                let (yi, fy) = if self.cat == 1 { (yal / 2 + (my >> 3), my & 7) } else { (yal + (my >> 2), (my & 3) << 1) };
                for c in 0..2 {
                    let rp = RefPlane { p, c: 1 + c, w: p.cw as i32, h: (p.ch / rstep) as i32, row0, rstep, depth8: self.depth_c == 8 };
                    chroma_block(&rp, xi, yi, fx, fy, wc, hc, &mut pc[l][c]);
                }
            }
        }
        if used == 0 {
            return Err(bad("h264: a partition predicted from no list"));
        }
        let wp = self.weights(refs)?;
        for y in 0..h {
            let i = self.pos(0, bx as i32, (by + y) as i32);
            put_row(&mut self.pic.planes[0][i..i + w], &pl[0][y * w..], &pl[1][y * w..], used, wp.map(|t| t[0]), max_y);
        }
        if chroma {
            let (cbx, cby) = (bx / sw, by / sh);
            for c in 0..2 {
                for y in 0..hc {
                    let i = self.pos(1 + c, cbx as i32, (cby + y) as i32);
                    put_row(&mut self.pic.planes[1 + c][i..i + wc], &pc[0][c][y * wc..], &pc[1][c][y * wc..], used, wp.map(|t| t[1 + c]), max_c);
                }
            }
        }
        Ok(())
    }
}
