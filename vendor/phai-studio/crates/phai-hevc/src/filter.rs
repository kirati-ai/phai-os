//! The in-loop filters (H.265 8.7): the deblocking filter (8.7.2) over the whole picture, its
//! vertical edges first, then SAO (8.7.3) CTB by CTB on the deblocked samples.

use crate::ctu::qp_c;
use crate::pic::{Pic, Sao, NO_FILTER};

/// β′ and tC′ (Table 8-12)
const BETA: [i32; 52] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 20, 22, 24, 26, 28, 30, 32, 34, 36, 38, 40, 42, 44, 46, 48, 50, 52, 54, 56, 58, 60, 62, 64,
];
const TC: [i32; 54] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 5, 5, 6, 6, 7, 8, 9, 10, 11, 13, 14, 16, 18, 20, 22, 24,
];

/// Whether the edge at the left of (vertical) or above the 4x4 block at luma (x, y) is filtered
/// (8.7.2.1 to 8.7.2.4; every edge an intra picture has is of bS 2).
fn edge(pic: &Pic, x: usize, y: usize, vertical: bool) -> bool {
    let k = (y >> 2) * pic.w4 + (x >> 2);
    if (if vertical { pic.bs_v[k] } else { pic.bs_h[k] }) == 0 {
        return false;
    }
    if (vertical && x == 0) || (!vertical && y == 0) {
        return false;
    }
    let (xp, yp) = if vertical { (x - 1, y) } else { (x, y - 1) };
    let (cq, cp) = (pic.ctb_of(x, y), pic.ctb_of(xp, yp));
    let sq = &pic.slices[pic.ctb_slice[cq] as usize];
    if sq.deblocking_disabled {
        return false;
    }
    if cq != cp {
        let t = &pic.tiles;
        if !pic.pps.loop_filter_across_tiles && t.tile_id[t.rs_to_ts[cq] as usize] != t.tile_id[t.rs_to_ts[cp] as usize] {
            return false;
        }
        let sp = &pic.slices[pic.ctb_slice[cp] as usize];
        if sp.addr_rs != sq.addr_rs && !sq.loop_filter_across_slices {
            return false;
        }
    }
    true
}

/// The deblocking filter of a whole decoded picture (8.7.2).
pub fn deblock(pic: &mut Pic) {
    if pic.slices.iter().all(|s| s.deblocking_disabled) {
        return;
    }
    for vertical in [true, false] {
        luma_edges(pic, vertical);
        if pic.sps.chroma_array_type != 0 {
            chroma_edges(pic, vertical);
        }
    }
}

fn luma_edges(pic: &mut Pic, vertical: bool) {
    let (w, h) = (pic.w, pic.h);
    let bd = pic.sps.bit_depth_y;
    let max = (1i32 << bd) - 1;
    let w4 = pic.w4;
    // edges on the 8x8 grid, in 4-sample segments
    let (outer, inner) = if vertical { (w, h) } else { (h, w) };
    for e in (8..outer).step_by(8) {
        for s in (0..inner).step_by(4) {
            let (x, y) = if vertical { (e, s) } else { (s, e) };
            if !edge(pic, x, y, vertical) {
                continue;
            }
            let (xp, yp) = if vertical { (x - 1, y) } else { (x, y - 1) };
            let kq = (y >> 2) * w4 + (x >> 2);
            let kp = (yp >> 2) * w4 + (xp >> 2);
            let qpl = (pic.qp[kq] as i32 + pic.qp[kp] as i32 + 1) >> 1;
            let sl = &pic.slices[pic.ctb_slice[pic.ctb_of(x, y)] as usize];
            let beta = BETA[(qpl + (sl.beta_offset_div2 << 1)).clamp(0, 51) as usize] * (1 << (bd - 8));
            let tc = TC[(qpl + 2 + (sl.tc_offset_div2 << 1)).clamp(0, 53) as usize] * (1 << (bd - 8));
            let no_p = pic.flags[kp] & NO_FILTER != 0;
            let no_q = pic.flags[kq] & NO_FILTER != 0;
            let plane = &mut pic.planes[0];
            // sample i (−4..3 across the edge) of line k
            let at = |k: usize, i: isize| -> usize {
                if vertical {
                    (y + k) * w + (x as isize + i) as usize
                } else {
                    ((y as isize + i) as usize) * w + x + k
                }
            };
            let p = |pl: &[u16], k: usize, i: isize| pl[at(k, -i - 1)] as i32;
            let q = |pl: &[u16], k: usize, i: isize| pl[at(k, i)] as i32;
            let dp0 = (p(plane, 0, 2) - 2 * p(plane, 0, 1) + p(plane, 0, 0)).abs();
            let dp3 = (p(plane, 3, 2) - 2 * p(plane, 3, 1) + p(plane, 3, 0)).abs();
            let dq0 = (q(plane, 0, 2) - 2 * q(plane, 0, 1) + q(plane, 0, 0)).abs();
            let dq3 = (q(plane, 3, 2) - 2 * q(plane, 3, 1) + q(plane, 3, 0)).abs();
            let (dpq0, dpq3) = (dp0 + dq0, dp3 + dq3);
            let (dp, dq) = (dp0 + dp3, dq0 + dq3);
            if dpq0 + dpq3 >= beta {
                continue;
            }
            let sam = |pl: &[u16], k: usize, dpq: i32| -> bool {
                dpq < (beta >> 2) && (p(pl, k, 3) - p(pl, k, 0)).abs() + (q(pl, k, 0) - q(pl, k, 3)).abs() < (beta >> 3) && (p(pl, k, 0) - q(pl, k, 0)).abs() < ((5 * tc + 1) >> 1)
            };
            let strong = sam(plane, 0, 2 * dpq0) && sam(plane, 3, 2 * dpq3);
            let dep = dp < ((beta + (beta >> 1)) >> 3);
            let deq = dq < ((beta + (beta >> 1)) >> 3);
            for k in 0..4 {
                let (p0, p1, p2, p3) = (p(plane, k, 0), p(plane, k, 1), p(plane, k, 2), p(plane, k, 3));
                let (q0, q1, q2, q3) = (q(plane, k, 0), q(plane, k, 1), q(plane, k, 2), q(plane, k, 3));
                if strong {
                    let t2 = 2 * tc;
                    if !no_p {
                        plane[at(k, -1)] = ((p2 + 2 * p1 + 2 * p0 + 2 * q0 + q1 + 4) >> 3).clamp(p0 - t2, p0 + t2) as u16;
                        plane[at(k, -2)] = ((p2 + p1 + p0 + q0 + 2) >> 2).clamp(p1 - t2, p1 + t2) as u16;
                        plane[at(k, -3)] = ((2 * p3 + 3 * p2 + p1 + p0 + q0 + 4) >> 3).clamp(p2 - t2, p2 + t2) as u16;
                    }
                    if !no_q {
                        plane[at(k, 0)] = ((p1 + 2 * p0 + 2 * q0 + 2 * q1 + q2 + 4) >> 3).clamp(q0 - t2, q0 + t2) as u16;
                        plane[at(k, 1)] = ((p0 + q0 + q1 + q2 + 2) >> 2).clamp(q1 - t2, q1 + t2) as u16;
                        plane[at(k, 2)] = ((p0 + q0 + q1 + 3 * q2 + 2 * q3 + 4) >> 3).clamp(q2 - t2, q2 + t2) as u16;
                    }
                } else {
                    let mut d = (9 * (q0 - p0) - 3 * (q1 - p1) + 8) >> 4;
                    if d.abs() >= tc * 10 {
                        continue;
                    }
                    d = d.clamp(-tc, tc);
                    if !no_p {
                        plane[at(k, -1)] = (p0 + d).clamp(0, max) as u16;
                        if dep {
                            let dp = ((((p2 + p0 + 1) >> 1) - p1 + d) >> 1).clamp(-(tc >> 1), tc >> 1);
                            plane[at(k, -2)] = (p1 + dp).clamp(0, max) as u16;
                        }
                    }
                    if !no_q {
                        plane[at(k, 0)] = (q0 - d).clamp(0, max) as u16;
                        if deq {
                            let dq = ((((q2 + q0 + 1) >> 1) - q1 - d) >> 1).clamp(-(tc >> 1), tc >> 1);
                            plane[at(k, 1)] = (q1 + dq).clamp(0, max) as u16;
                        }
                    }
                }
            }
        }
    }
}

fn chroma_edges(pic: &mut Pic, vertical: bool) {
    let (sw, sh) = (pic.sps.sub_w as usize, pic.sps.sub_h as usize);
    let (cw, ch) = (pic.cw, pic.ch);
    let bd = pic.sps.bit_depth_c;
    let max = (1i32 << bd) - 1;
    let w4 = pic.w4;
    let (outer, inner) = if vertical { (cw, ch) } else { (ch, cw) };
    for e in (8..outer).step_by(8) {
        for s in (0..inner).step_by(4) {
            let (xc, yc) = if vertical { (e, s) } else { (s, e) };
            let (x, y) = (xc * sw, yc * sh);
            if !edge(pic, x, y, vertical) {
                continue;
            }
            let (xp, yp) = if vertical { (x - 1, y) } else { (x, y - 1) };
            let kq = (y >> 2) * w4 + (x >> 2);
            let kp = (yp >> 2) * w4 + (xp >> 2);
            let no_p = pic.flags[kp] & NO_FILTER != 0;
            let no_q = pic.flags[kq] & NO_FILTER != 0;
            let sl = &pic.slices[pic.ctb_slice[pic.ctb_of(x, y)] as usize];
            let tc_off = sl.tc_offset_div2;
            for c in 1..3 {
                let off = if c == 1 { pic.pps.cb_qp_offset } else { pic.pps.cr_qp_offset };
                let qpi = ((pic.qp[kq] as i32 + pic.qp[kp] as i32 + 1) >> 1) + off;
                let qpc = qp_c(qpi, pic.sps.chroma_array_type);
                let tc = TC[(qpc + 2 + (tc_off << 1)).clamp(0, 53) as usize] * (1 << (bd - 8));
                let plane = &mut pic.planes[c];
                for k in 0..4 {
                    let (a, b) = if vertical { (yc + k, 0) } else { (0, xc + k) };
                    if (vertical && a >= ch) || (!vertical && b >= cw) {
                        break;
                    }
                    let at = |i: isize| -> usize {
                        if vertical {
                            a * cw + (xc as isize + i) as usize
                        } else {
                            ((yc as isize + i) as usize) * cw + b
                        }
                    };
                    let (p0, p1, q0, q1) = (plane[at(-1)] as i32, plane[at(-2)] as i32, plane[at(0)] as i32, plane[at(1)] as i32);
                    let d = ((((q0 - p0) << 2) + p1 - q1 + 4) >> 3).clamp(-tc, tc);
                    if !no_p {
                        plane[at(-1)] = (p0 + d).clamp(0, max) as u16;
                    }
                    if !no_q {
                        plane[at(0)] = (q0 - d).clamp(0, max) as u16;
                    }
                }
            }
        }
    }
}

/// hPos, vPos of the two neighbours by SaoEoClass (Table 8-13)
const EO: [[(isize, isize); 2]; 4] = [[(-1, 0), (1, 0)], [(0, -1), (0, 1)], [(-1, -1), (1, 1)], [(1, -1), (-1, 1)]];

/// SAO of a whole deblocked picture (8.7.3).
pub fn sao(pic: &mut Pic) {
    if !pic.slices.iter().any(|s| s.sao_luma || s.sao_chroma) {
        return;
    }
    let comps = if pic.sps.chroma_array_type != 0 { 3 } else { 1 };
    for c in 0..comps {
        if !pic.sao.iter().any(|s| s[c].kind != 0) {
            continue;
        }
        let src = pic.planes[c].clone();
        let n_ctb = pic.sps.pic_size_ctb() as usize;
        for rs in 0..n_ctb {
            let s = pic.sao[rs][c];
            if s.kind != 0 {
                sao_ctb(pic, &src, c, rs, s);
            }
        }
    }
}

fn sao_ctb(pic: &mut Pic, src: &[u16], c: usize, rs: usize, s: Sao) {
    let (sw, sh) = if c == 0 { (1, 1) } else { (pic.sps.sub_w as usize, pic.sps.sub_h as usize) };
    let (w, h) = if c == 0 { (pic.w, pic.h) } else { (pic.cw, pic.ch) };
    let ctb = 1usize << pic.sps.log2_ctb;
    let (nw, nh) = (ctb / sw, ctb / sh);
    let w_ctb = pic.sps.pic_w_ctb as usize;
    let (x0, y0) = ((rs % w_ctb) * nw, (rs / w_ctb) * nh);
    let bd = if c == 0 { pic.sps.bit_depth_y } else { pic.sps.bit_depth_c };
    let max = (1i32 << bd) - 1;
    let w4 = pic.w4;
    let any_no_filter = {
        let (xl, yl) = (x0 * sw, y0 * sh);
        (yl >> 2..((yl + ctb).min(pic.h) + 3) >> 2).any(|j| (xl >> 2..((xl + ctb).min(pic.w) + 3) >> 2).any(|i| pic.flags[j * w4 + i] & NO_FILTER != 0))
    };
    let cur_slice = &pic.slices[pic.ctb_slice[rs] as usize];
    let t = &pic.tiles;
    let cur_tile = t.tile_id[t.rs_to_ts[rs] as usize];
    let mut band = [0usize; 32];
    if s.kind == 1 {
        for k in 0..4 {
            band[(k + s.class as usize) & 31] = k + 1;
        }
    }
    let shift = bd - 5;
    let mut out = Vec::with_capacity(nw);
    for y in y0..(y0 + nh).min(h) {
        out.clear();
        for x in x0..(x0 + nw).min(w) {
            let v = src[y * w + x] as i32;
            let (xl, yl) = (x * sw, y * sh);
            if any_no_filter && pic.flags[(yl >> 2) * w4 + (xl >> 2)] & NO_FILTER != 0 {
                out.push(v as u16);
                continue;
            }
            let idx = if s.kind == 1 {
                band[(v >> shift) as usize & 31]
            } else {
                let mut e = 2i32;
                let mut skip = false;
                for &(hp, vp) in &EO[s.class as usize & 3] {
                    let (xn, yn) = (x as isize + hp, y as isize + vp);
                    if xn < 0 || yn < 0 || xn as usize >= w || yn as usize >= h {
                        skip = true;
                        break;
                    }
                    let (xn, yn) = (xn as usize, yn as usize);
                    let (xnl, ynl) = (xn * sw, yn * sh);
                    let cn = pic.ctb_of(xnl, ynl);
                    if cn != rs {
                        let ns = &pic.slices[pic.ctb_slice[cn] as usize];
                        if ns.addr_rs != cur_slice.addr_rs {
                            let zn = t.zs[(ynl >> 2) * w4 + (xnl >> 2)];
                            let zc = t.zs[(yl >> 2) * w4 + (xl >> 2)];
                            if (zn < zc && !cur_slice.loop_filter_across_slices) || (zc < zn && !ns.loop_filter_across_slices) {
                                skip = true;
                                break;
                            }
                        }
                        if !pic.pps.loop_filter_across_tiles && t.tile_id[t.rs_to_ts[cn] as usize] != cur_tile {
                            skip = true;
                            break;
                        }
                    }
                    e += (v - src[yn * w + xn] as i32).signum();
                }
                if skip {
                    0
                } else {
                    match e {
                        0 => 1,
                        1 => 2,
                        2 => 0,
                        k => k as usize,
                    }
                }
            };
            let nv = if idx == 0 { v } else { (v + s.offsets[idx - 1] as i32).clamp(0, max) };
            out.push(nv as u16);
        }
        let row = y * w;
        pic.planes[c][row + x0..row + x0 + out.len()].copy_from_slice(&out);
    }
}
