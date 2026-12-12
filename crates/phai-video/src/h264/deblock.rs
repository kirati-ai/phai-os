//! The deblocking filter (8.7), run over a whole decoded picture (a frame, or one field of
//! one) in macroblock order.
//!
//! Positions are worked in the picture's own rows (a field's rows for a field picture) and in
//! MBAFF frames where they lie in the frame, as the decoder finds neighbours: a field
//! macroblock's rows are every other row of its pair.

use super::mb::{self, MbInfo};
use super::params::Sps;
use super::pic::Picture;
use super::slicedec::qpc_of;
use super::tables::{ALPHA, BETA, TC0};
use super::DbkSlice;

struct D<'a> {
    mbs: &'a [MbInfo],
    slices: &'a [DbkSlice],
    w: usize,
    mbaff: bool,
    field_pic: bool,
    parity: usize,
    depth_y: u32,
    depth_c: u32,
    off_c: i32,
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

/// Filters one set of samples across an edge (8.7.2.2 to 8.7.2.4): q0 at `q`, the others `s`
/// apart.
#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn filter(px: &mut [u16], q: usize, s: usize, bs: u8, alpha: i32, beta: i32, tc0: i32, chroma: bool, max: i32) {
    let p0i = q - s;
    let p0 = px[p0i] as i32;
    let q0 = px[q] as i32;
    let p1 = px[p0i - s] as i32;
    let q1 = px[q + s] as i32;
    if (p0 - q0).abs() >= alpha || (p1 - p0).abs() >= beta || (q1 - q0).abs() >= beta {
        return;
    }
    if chroma {
        if bs < 4 {
            let tc = tc0 + 1;
            let d = ((((q0 - p0) << 2) + (p1 - q1) + 4) >> 3).clamp(-tc, tc);
            px[p0i] = (p0 + d).clamp(0, max) as u16;
            px[q] = (q0 - d).clamp(0, max) as u16;
        } else {
            px[p0i] = ((2 * p1 + p0 + q1 + 2) >> 2) as u16;
            px[q] = ((2 * q1 + q0 + p1 + 2) >> 2) as u16;
        }
        return;
    }
    let p2 = px[p0i - 2 * s] as i32;
    let q2 = px[q + 2 * s] as i32;
    let ap = (p2 - p0).abs();
    let aq = (q2 - q0).abs();
    if bs < 4 {
        let tc = tc0 + (ap < beta) as i32 + (aq < beta) as i32;
        let d = ((((q0 - p0) << 2) + (p1 - q1) + 4) >> 3).clamp(-tc, tc);
        px[p0i] = (p0 + d).clamp(0, max) as u16;
        px[q] = (q0 - d).clamp(0, max) as u16;
        if ap < beta {
            px[p0i - s] = (p1 + ((p2 + ((p0 + q0 + 1) >> 1) - (p1 << 1)) >> 1).clamp(-tc0, tc0)) as u16;
        }
        if aq < beta {
            px[q + s] = (q1 + ((q2 + ((p0 + q0 + 1) >> 1) - (q1 << 1)) >> 1).clamp(-tc0, tc0)) as u16;
        }
    } else {
        let strong = (p0 - q0).abs() < (alpha >> 2) + 2;
        if ap < beta && strong {
            let p3 = px[p0i - 3 * s] as i32;
            px[p0i] = ((p2 + 2 * p1 + 2 * p0 + 2 * q0 + q1 + 4) >> 3) as u16;
            px[p0i - s] = ((p2 + p1 + p0 + q0 + 2) >> 2) as u16;
            px[p0i - 2 * s] = ((2 * p3 + 3 * p2 + p1 + p0 + q0 + 4) >> 3) as u16;
        } else {
            px[p0i] = ((2 * p1 + p0 + q1 + 2) >> 2) as u16;
        }
        if aq < beta && strong {
            let q3 = px[q + 3 * s] as i32;
            px[q] = ((p1 + 2 * p0 + 2 * q0 + 2 * q1 + q2 + 4) >> 3) as u16;
            px[q + s] = ((p0 + q0 + q1 + q2 + 2) >> 2) as u16;
            px[q + 2 * s] = ((2 * q3 + 3 * q2 + q1 + q0 + p0 + 4) >> 3) as u16;
        } else {
            px[q] = ((2 * q1 + q0 + p1 + 2) >> 2) as u16;
        }
    }
}

/// Deblocks a picture (8.7). `structure` 0 frame, 1 top field, 2 bottom field.
pub fn deblock_picture(pic: &mut Picture, mbs: &[MbInfo], slices: &[DbkSlice], sps: &Sps, structure: u8, mbaff: bool) {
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
        parity: (structure == 2) as usize,
        depth_y: sps.bit_depth_luma,
        depth_c: sps.bit_depth_chroma,
        off_c: 6 * (sps.bit_depth_chroma as i32 - 8),
        cat,
        cw,
        chh,
    };
    let rows_mul = if d.field_pic { 2 } else { 1 };
    for addr in 0..mbs.len() {
        let m = &mbs[addr];
        if m.slice == 0 {
            continue;
        }
        let sl = slices[m.slice as usize - 1];
        if sl.disable_idc == 1 {
            continue;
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
        let internal = true; // disable_deblocking_filter_idc 1 was left out above
        // the alpha, beta and tC0 of a set of samples
        let fa = sl.alpha_offset;
        let fb = sl.beta_offset;
        let qp_cur = [d.qp(addr, 0), if cat != 0 { d.qp(addr, 1) } else { 0 }, if cat != 0 { d.qp(addr, 2) } else { 0 }];

        // ---- luma ----
        let lw = pic.w;
        let max_y = (1i32 << d.depth_y) - 1;
        let sc_y = 1 << (d.depth_y - 8);
        let luma_edges_v: &[usize] = if m.t8x8 { &[0, 8] } else { &[0, 4, 8, 12] };
        // the bS of each set of samples, kept for chroma: [vertical][edge x / 4][row]
        let mut bs_v = [[0u8; 16]; 4];
        let mut bs_h = [[0u8; 16]; 4];
        let mut bs_top2 = [[0u8; 16]; 2];
        let pix_row = |y: usize| y * rows_mul + d.parity;
        for &xe in [0usize, 4, 8, 12].iter() {
            if (xe == 0 && !filter_left) || (xe != 0 && !internal) {
                continue;
            }
            let filtered = luma_edges_v.contains(&xe);
            for k in 0..16 {
                let y = y0 + dy * k;
                let q = Loc { addr, xw: xe, yw: k };
                let p = if xe == 0 { d.at(x0 - 1, y, 16, 16) } else { Loc { addr, xw: xe - 1, yw: k } };
                let bs = d.bs(p, q, xe == 0, true);
                bs_v[xe / 4][k] = bs;
                if bs == 0 || !filtered {
                    continue;
                }
                let qpav = (d.qp(p.addr, 0) + qp_cur[0] + 1) >> 1;
                let ia = (qpav + fa).clamp(0, 51) as usize;
                let ib = (qpav + fb).clamp(0, 51) as usize;
                let alpha = ALPHA[ia] as i32 * sc_y;
                let beta = BETA[ib] as i32 * sc_y;
                if alpha == 0 || beta == 0 {
                    continue;
                }
                let tc0 = if bs < 4 { TC0[ia][bs as usize - 1] as i32 * sc_y } else { 0 };
                let qi = pix_row(y) * lw + x0 + xe;
                filter(&mut pic.planes[0], qi, 1, bs, alpha, beta, tc0, false, max_y);
            }
        }
        // horizontal edges; the top one in field mode twice when a frame macroblock sits under
        // a field pair (8.7, step 3c)
        let top_field_pair = mbaff && !m.field && addr % 2 == 0 && filter_top && mbs[addr - 2 * d.w + 1].field;
        let luma_edges_h: &[usize] = if m.t8x8 { &[0, 8] } else { &[0, 4, 8, 12] };
        let mut hedges: Vec<(usize, usize, bool)> = Vec::with_capacity(5);
        if filter_top {
            if top_field_pair {
                hedges.push((0, 2, true));
                hedges.push((1, 2, true));
            } else {
                hedges.push((0, dy, false));
            }
        }
        if internal {
            for ye in [4usize, 8, 12] {
                hedges.push((ye, dy, false));
            }
        }
        for &(ye, edy, special) in &hedges {
            let filtered = ye < 2 || luma_edges_h.contains(&ye);
            // q0's row and p0's row (8-444, 8-445)
            let yq = y0 + edy * ye - (ye % 2);
            let yp = yq - edy;
            for k in 0..16 {
                let x = x0 + k;
                let q = Loc { addr, xw: k, yw: if special { 0 } else { ye } };
                let p = if ye < 2 { d.at(x, yp, 16, 16) } else { Loc { addr, xw: k, yw: ye - 1 } };
                let bs = d.bs(p, q, ye < 2, false);
                if special {
                    bs_top2[ye][k] = bs;
                } else {
                    bs_h[ye / 4][k] = bs;
                }
                if bs == 0 || !filtered {
                    continue;
                }
                let qpav = (d.qp(p.addr, 0) + qp_cur[0] + 1) >> 1;
                let ia = (qpav + fa).clamp(0, 51) as usize;
                let ib = (qpav + fb).clamp(0, 51) as usize;
                let alpha = ALPHA[ia] as i32 * sc_y;
                let beta = BETA[ib] as i32 * sc_y;
                if alpha == 0 || beta == 0 {
                    continue;
                }
                let tc0 = if bs < 4 { TC0[ia][bs as usize - 1] as i32 * sc_y } else { 0 };
                let qi = pix_row(yq) * lw + x;
                filter(&mut pic.planes[0], qi, edy * rows_mul * lw, bs, alpha, beta, tc0, false, max_y);
            }
        }

        // ---- chroma ----
        if cat == 0 {
            continue;
        }
        let cwid = pic.cw;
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
        for plane in 1..3 {
            let px = &mut pic.planes[plane];
            for xe in [0usize, 4] {
                if (xe == 0 && !filter_left) || (xe != 0 && !internal) {
                    continue;
                }
                for k in 0..chh {
                    let bs = bs_v[xe / 2][lrow(k)];
                    if bs == 0 {
                        continue;
                    }
                    let y = cy0 + dy * k;
                    let pa = if xe == 0 { d.at(cx0 - 1, y, cw, chh).addr } else { addr };
                    let qpav = (d.qp(pa, plane) + qp_cur[plane] + 1) >> 1;
                    let ia = (qpav + fa).clamp(0, 51) as usize;
                    let ib = (qpav + fb).clamp(0, 51) as usize;
                    let alpha = ALPHA[ia] as i32 * sc_c;
                    let beta = BETA[ib] as i32 * sc_c;
                    if alpha == 0 || beta == 0 {
                        continue;
                    }
                    let tc0 = if bs < 4 { TC0[ia][bs as usize - 1] as i32 * sc_c } else { 0 };
                    let qi = pix_row(y) * cwid + cx0 + xe;
                    filter(px, qi, 1, bs, alpha, beta, tc0, true, max_c);
                }
            }
            let mut cedges: Vec<(usize, usize, bool)> = Vec::with_capacity(5);
            if filter_top {
                if top_field_pair {
                    cedges.push((0, 2, true));
                    cedges.push((1, 2, true));
                } else {
                    cedges.push((0, dy, false));
                }
            }
            if internal {
                cedges.push((4, dy, false));
                if cat == 2 {
                    cedges.push((8, dy, false));
                    cedges.push((12, dy, false));
                }
            }
            for &(ye, edy, special) in &cedges {
                let yq = cy0 + edy * ye - (ye % 2);
                let yp = yq - edy;
                // the luma edge whose bS is taken
                let le = if special || cat == 2 { ye } else { ye * 2 };
                for k in 0..cw {
                    let bs = if special { bs_top2[ye][k * 2] } else { bs_h[le / 4][k * 2] };
                    if bs == 0 {
                        continue;
                    }
                    let pa = if ye < 2 { d.at(cx0 + k, yp, cw, chh).addr } else { addr };
                    let qpav = (d.qp(pa, plane) + qp_cur[plane] + 1) >> 1;
                    let ia = (qpav + fa).clamp(0, 51) as usize;
                    let ib = (qpav + fb).clamp(0, 51) as usize;
                    let alpha = ALPHA[ia] as i32 * sc_c;
                    let beta = BETA[ib] as i32 * sc_c;
                    if alpha == 0 || beta == 0 {
                        continue;
                    }
                    let tc0 = if bs < 4 { TC0[ia][bs as usize - 1] as i32 * sc_c } else { 0 };
                    let qi = pix_row(yq) * cwid + cx0 + k;
                    filter(px, qi, edy * rows_mul * cwid, bs, alpha, beta, tc0, true, max_c);
                }
            }
        }
    }
}
