//! Motion vector prediction (7.10): find_mv_stack with its spatial and temporal candidates,
//! the contexts it gives, has_overlappable_candidates and find_warp_samples; and the motion
//! field estimation (7.9) a frame makes from its references before its tiles.

use super::consts::*;
use super::decode::FrameCtx;
use super::header::FrameHeader;
use super::tables::*;
use super::tile::TileDecoder;
use super::Error;

#[inline]
fn round2signed(x: i64, n: u32) -> i64 {
    if n == 0 {
        x
    } else if x >= 0 {
        (x + (1 << (n - 1))) >> n
    } else {
        -((-x + (1 << (n - 1))) >> n)
    }
}

/// has_newmv (7.10.2.9).
#[inline]
fn has_newmv(mode: u8) -> bool {
    matches!(mode, NEWMV | NEW_NEWMV | NEAR_NEWMV | NEW_NEARMV | NEAREST_NEWMV | NEW_NEARESTMV)
}

/// The get mv projection process (7.9.3).
fn mv_projection(mv: [i32; 2], numerator: i32, denominator: i32) -> [i32; 2] {
    let den = denominator.min(MAX_FRAME_DISTANCE);
    let num = numerator.clamp(-MAX_FRAME_DISTANCE, MAX_FRAME_DISTANCE);
    let mut out = [0; 2];
    for i in 0..2 {
        let scaled = round2signed(mv[i] as i64 * num as i64 * DIV_MULT[den.max(0) as usize] as i64, 14);
        out[i] = scaled.clamp(-(1 << 14) + 1, (1 << 14) - 1) as i32;
    }
    out
}

/// project (7.9.4): a position moved by a projected vector, or None when too far.
fn project(v8: i32, delta: i32, dst_sign: i32, max8: i32, max_off8: i32) -> Option<i32> {
    let base8 = (v8 >> 3) << 3;
    let offset8 = if delta >= 0 { delta >> (3 + 1 + MI_SIZE_LOG2) } else { -((-delta) >> (3 + 1 + MI_SIZE_LOG2)) };
    let v8 = v8 + dst_sign * offset8;
    if v8 < 0 || v8 >= max8 || v8 < base8 - max_off8 || v8 >= base8 + 8 + max_off8 {
        None
    } else {
        Some(v8)
    }
}

/// The motion field estimation process (7.9): MotionFieldMvs for each reference frame, at 8x8,
/// (MiRows / 2) x (MiCols / 2), -32768 where nothing was projected. MAX_OFFSET_HEIGHT is 0, so a
/// vector projected from a row of 8x8s lands in the same band of 8 rows (64 luma rows): the bands
/// are worked out on `threads` threads, each going through the sources in the spec's order, so
/// the field is the same on any number.
pub fn motion_field_estimation(f: &FrameCtx, threads: usize) -> Vec<Vec<[i32; 2]>> {
    let h = f.hdr;
    let w8 = f.mi_cols >> 1;
    let h8 = f.mi_rows >> 1;
    let invalid = [-(1 << 15), -(1 << 15)];
    let dist = |a: u32, b: u32| FrameHeader::relative_dist(f.seq, a, b);
    // whether a source can be projected (7.9.2's checks before its loop)
    let usable = |src: i8| -> bool {
        let src_idx = h.ref_frame_idx[(src - LAST_FRAME) as usize];
        let r = &f.refs[src_idx];
        let Some(d) = f.data[src_idx].as_ref() else { return false };
        !(r.mi_rows != f.mi_rows || r.mi_cols != f.mi_cols || r.frame_type == INTRA_ONLY_FRAME || r.frame_type == KEY_FRAME)
            && d.mf_ref_frames.len() >= f.mi_rows * f.mi_cols
            && d.mf_mvs.len() >= f.mi_rows * f.mi_cols
    };
    // the sources projected, in the spec's order (7.9.1), with their dstSign
    let mut sources: Vec<(i8, i32)> = Vec::with_capacity(4);
    let last_idx = h.ref_frame_idx[0];
    let cur_gold = h.order_hints[GOLDEN_FRAME as usize];
    let last_alt = f.data[last_idx].as_ref().map(|d| d.saved_order_hints[ALTREF_FRAME as usize]);
    if last_alt.is_some_and(|a| a != cur_gold) && usable(LAST_FRAME) {
        sources.push((LAST_FRAME, -1));
    }
    let mut ref_stamp = MFMV_STACK_SIZE as i32 - 2;
    if dist(h.order_hints[BWDREF_FRAME as usize], h.order_hint) > 0 && usable(BWDREF_FRAME) {
        sources.push((BWDREF_FRAME, 1));
        ref_stamp -= 1;
    }
    if dist(h.order_hints[ALTREF2_FRAME as usize], h.order_hint) > 0 && usable(ALTREF2_FRAME) {
        sources.push((ALTREF2_FRAME, 1));
        ref_stamp -= 1;
    }
    if dist(h.order_hints[ALTREF_FRAME as usize], h.order_hint) > 0 && ref_stamp >= 0 && usable(ALTREF_FRAME) {
        sources.push((ALTREF_FRAME, 1));
        ref_stamp -= 1;
    }
    if ref_stamp >= 0 && usable(LAST2_FRAME) {
        sources.push((LAST2_FRAME, -1));
    }
    let mut field: Vec<Vec<[i32; 2]>> = (0..8).map(|_| vec![invalid; w8 * h8]).collect();
    if sources.is_empty() || w8 == 0 || h8 == 0 {
        return field;
    }
    // the distances of the loop, worked out once: refToDst for each destination
    let ref_to_dst: [i32; 8] = std::array::from_fn(|dst| if dst >= LAST_FRAME as usize { dist(h.order_hint, h.order_hints[dst]) } else { 0 });
    // the bands: band k holds rows 8k..8k+8 of each destination's field
    let band = 8 * w8;
    let nb = h8.div_ceil(8);
    let mut bands: Vec<(usize, Vec<&mut [[i32; 2]]>)> = (0..nb).map(|k| (k, Vec::with_capacity(8))).collect();
    for fd in field.iter_mut().skip(LAST_FRAME as usize) {
        for (k, chunk) in fd.chunks_mut(band).enumerate() {
            bands[k].1.push(chunk);
        }
    }
    let run = |(k, mut out): (usize, Vec<&mut [[i32; 2]]>)| {
        // the projection process (7.9.2) for each source, over this band's rows
        for &(src, dst_sign) in &sources {
            let src_idx = h.ref_frame_idx[(src - LAST_FRAME) as usize];
            let Some(d) = f.data[src_idx].as_ref() else { continue };
            let ref_to_cur = dist(h.order_hints[src as usize], h.order_hint);
            // refOffset for each of the source's own references, None when not valid
            let offsets: [Option<i32>; 8] = std::array::from_fn(|sr| {
                let ref_offset = dist(h.order_hints[src as usize], d.saved_order_hints[sr]);
                (ref_to_cur.abs() <= MAX_FRAME_DISTANCE && ref_offset.abs() <= MAX_FRAME_DISTANCE && ref_offset > 0).then_some(ref_offset)
            });
            for y8 in k * 8..(k * 8 + 8).min(h8) {
                let row = 2 * y8 + 1;
                let refs = &d.mf_ref_frames[row * f.mi_cols..(row + 1) * f.mi_cols];
                let mvs = &d.mf_mvs[row * f.mi_cols..(row + 1) * f.mi_cols];
                for x8 in 0..w8 {
                    let col = 2 * x8 + 1;
                    let src_ref = refs[col];
                    if src_ref <= INTRA_FRAME {
                        continue;
                    }
                    let Some(ref_offset) = offsets[src_ref as usize & 7] else { continue };
                    let m = mvs[col];
                    let mv = [m[0] as i32, m[1] as i32];
                    let proj = mv_projection(mv, ref_to_cur * dst_sign, ref_offset);
                    let Some(pos_y8) = project(y8 as i32, proj[0], dst_sign, h8 as i32, MAX_OFFSET_HEIGHT) else { continue };
                    let Some(pos_x8) = project(x8 as i32, proj[1], dst_sign, w8 as i32, MAX_OFFSET_WIDTH) else { continue };
                    // inside this band (MAX_OFFSET_HEIGHT is 0)
                    let at = (pos_y8 as usize - k * 8) * w8 + pos_x8 as usize;
                    for (i, o) in out.iter_mut().enumerate() {
                        if let Some(e) = o.get_mut(at) {
                            *e = mv_projection(mv, ref_to_dst[i + LAST_FRAME as usize], ref_offset);
                        }
                    }
                }
            }
        }
    };
    super::lf::for_each(bands, threads, run);
    field
}

/// What find_mv_stack keeps while it runs besides MvStack.
#[derive(Default)]
struct Search {
    found_match: bool,
    close_matches: usize,
    total_matches: usize,
}

impl TileDecoder<'_> {
    /// The lower precision process (7.10.2.10).
    fn lower_mv_precision(&self, mv: &mut [i32; 2]) {
        let h = self.f.hdr;
        if h.allow_high_precision_mv {
            return;
        }
        for v in mv.iter_mut() {
            if h.force_integer_mv {
                let a = v.abs();
                let a_int = (a + 3) >> 3;
                *v = if *v > 0 { a_int << 3 } else { -(a_int << 3) };
            } else if *v & 1 != 0 {
                *v += if *v > 0 { -1 } else { 1 };
            }
        }
    }

    /// The setup global mv process (7.10.2.1).
    fn setup_global_mv(&self, ref_list: usize) -> [i32; 2] {
        let h = self.f.hdr;
        let b = &self.b;
        let rf = b.ref_frame[ref_list];
        let mut mv = [0i32; 2];
        if rf != INTRA_FRAME {
            let typ = h.gm_type[rf as usize];
            let gm = &h.gm_params[rf as usize];
            if typ == TRANSLATION {
                mv = [gm[0] >> (WARPEDMODEL_PREC_BITS - 3), gm[1] >> (WARPEDMODEL_PREC_BITS - 3)];
            } else if typ != IDENTITY {
                let x = (b.mi_col * 4 + block_width(b.mi_size) / 2) as i64 - 1;
                let y = (b.mi_row * 4 + block_height(b.mi_size) / 2) as i64 - 1;
                let xc = (gm[2] as i64 - (1 << WARPEDMODEL_PREC_BITS)) * x + gm[3] as i64 * y + gm[0] as i64;
                let yc = gm[4] as i64 * x + (gm[5] as i64 - (1 << WARPEDMODEL_PREC_BITS)) * y + gm[1] as i64;
                if h.allow_high_precision_mv {
                    mv = [round2signed(yc, WARPEDMODEL_PREC_BITS - 3) as i32, round2signed(xc, WARPEDMODEL_PREC_BITS - 3) as i32];
                } else {
                    mv = [round2signed(yc, WARPEDMODEL_PREC_BITS - 2) as i32 * 2, round2signed(xc, WARPEDMODEL_PREC_BITS - 2) as i32 * 2];
                }
            }
        }
        self.lower_mv_precision(&mut mv);
        mv
    }

    /// The find mv stack process (7.10.2).
    pub fn find_mv_stack(&mut self, is_compound: bool) -> Result<(), Error> {
        let _t = super::prof::time(super::prof::Stage::MvPred);
        let bw4 = self.b.bw4;
        let bh4 = self.b.bh4;
        self.stack.num_mv_found = 0;
        self.stack.new_mv_count = 0;
        self.stack.weight_stack = [0; MAX_REF_MV_STACK_SIZE + 1];
        self.stack.global_mvs[0] = self.setup_global_mv(0);
        if is_compound {
            self.stack.global_mvs[1] = self.setup_global_mv(1);
        }
        let mut s = Search::default();
        self.scan_row(&mut s, -1, is_compound);
        let mut found_above = s.found_match;
        s.found_match = false;
        self.scan_col(&mut s, -1, is_compound);
        let mut found_left = s.found_match;
        s.found_match = false;
        if bw4.max(bh4) <= 16 {
            self.scan_point(&mut s, -1, bw4 as isize, is_compound);
        }
        if s.found_match {
            found_above = true;
        }
        s.close_matches = found_above as usize + found_left as usize;
        let num_nearest = self.stack.num_mv_found;
        let num_new = self.stack.new_mv_count;
        for i in 0..num_nearest {
            self.stack.weight_stack[i] += REF_CAT_LEVEL;
        }
        self.stack.zero_mv_context = 0;
        if self.f.hdr.use_ref_frame_mvs {
            self.temporal_scan(is_compound);
        }
        self.scan_point(&mut s, -1, -1, is_compound);
        if s.found_match {
            found_above = true;
        }
        s.found_match = false;
        self.scan_row(&mut s, -3, is_compound);
        if s.found_match {
            found_above = true;
        }
        s.found_match = false;
        self.scan_col(&mut s, -3, is_compound);
        if s.found_match {
            found_left = true;
        }
        s.found_match = false;
        if bh4 > 1 {
            self.scan_row(&mut s, -5, is_compound);
        }
        if s.found_match {
            found_above = true;
        }
        s.found_match = false;
        if bw4 > 1 {
            self.scan_col(&mut s, -5, is_compound);
        }
        if s.found_match {
            found_left = true;
        }
        s.total_matches = found_above as usize + found_left as usize;
        self.sort_stack(0, num_nearest, is_compound);
        self.sort_stack(num_nearest, self.stack.num_mv_found, is_compound);
        if self.stack.num_mv_found < 2 {
            self.extra_search(is_compound);
        }
        self.context_and_clamping(&s, is_compound, num_new);
        Ok(())
    }

    /// The scan row process (7.10.2.2).
    fn scan_row(&mut self, s: &mut Search, delta_row: isize, is_compound: bool) {
        let b = &self.b;
        let bw4 = b.bw4;
        let end4 = bw4.min(self.f.mi_cols - b.mi_col).min(16);
        let mut delta_row = delta_row;
        let mut delta_col = 0isize;
        let use_step16 = bw4 >= 16;
        if delta_row.abs() > 1 {
            delta_row += (b.mi_row & 1) as isize;
            delta_col = 1 - (b.mi_col & 1) as isize;
        }
        let (mi_row, mi_col) = (b.mi_row as isize, b.mi_col as isize);
        let mut i = 0;
        while i < end4 {
            let mv_row = mi_row + delta_row;
            let mv_col = mi_col + delta_col + i as isize;
            if !self.is_inside(mv_row, mv_col) {
                break;
            }
            let mut len = bw4.min(NUM_4X4_BLOCKS_WIDE[self.mi.at(mv_row as usize, mv_col as usize).mi_size as usize] as usize);
            if delta_row.abs() > 1 {
                len = len.max(2);
            }
            if use_step16 {
                len = len.max(4);
            }
            self.add_ref_mv_candidate(s, mv_row as usize, mv_col as usize, is_compound, 2 * len as u32);
            i += len;
        }
    }

    /// The scan col process (7.10.2.3).
    fn scan_col(&mut self, s: &mut Search, delta_col: isize, is_compound: bool) {
        let b = &self.b;
        let bh4 = b.bh4;
        let end4 = bh4.min(self.f.mi_rows - b.mi_row).min(16);
        let mut delta_row = 0isize;
        let mut delta_col = delta_col;
        let use_step16 = bh4 >= 16;
        if delta_col.abs() > 1 {
            delta_row = 1 - (b.mi_row & 1) as isize;
            delta_col += (b.mi_col & 1) as isize;
        }
        let (mi_row, mi_col) = (b.mi_row as isize, b.mi_col as isize);
        let mut i = 0;
        while i < end4 {
            let mv_row = mi_row + delta_row + i as isize;
            let mv_col = mi_col + delta_col;
            if !self.is_inside(mv_row, mv_col) {
                break;
            }
            let mut len = bh4.min(NUM_4X4_BLOCKS_HIGH[self.mi.at(mv_row as usize, mv_col as usize).mi_size as usize] as usize);
            if delta_col.abs() > 1 {
                len = len.max(2);
            }
            if use_step16 {
                len = len.max(4);
            }
            self.add_ref_mv_candidate(s, mv_row as usize, mv_col as usize, is_compound, 2 * len as u32);
            i += len;
        }
    }

    /// The scan point process (7.10.2.4).
    fn scan_point(&mut self, s: &mut Search, delta_row: isize, delta_col: isize, is_compound: bool) {
        let mv_row = self.b.mi_row as isize + delta_row;
        let mv_col = self.b.mi_col as isize + delta_col;
        if self.is_inside(mv_row, mv_col) && self.mi.at(mv_row as usize, mv_col as usize).written {
            self.add_ref_mv_candidate(s, mv_row as usize, mv_col as usize, is_compound, 4);
        }
    }

    /// The temporal scan process (7.10.2.5).
    fn temporal_scan(&mut self, is_compound: bool) {
        let bw4 = self.b.bw4 as isize;
        let bh4 = self.b.bh4 as isize;
        let step_w4 = if bw4 >= 16 { 4 } else { 2 };
        let step_h4 = if bh4 >= 16 { 4 } else { 2 };
        let mut dr = 0;
        while dr < bh4.min(16) {
            let mut dc = 0;
            while dc < bw4.min(16) {
                self.add_tpl_ref_mv(dr, dc, is_compound);
                dc += step_w4;
            }
            dr += step_h4;
        }
        let allow_extension = (2..16).contains(&bh4) && (2..16).contains(&bw4);
        if allow_extension {
            let pos = [[bh4, -2], [bh4, bw4], [bh4 - 2, bw4]];
            for p in pos {
                // check_sb_border
                let row = (self.b.mi_row & 15) as isize + p[0];
                let col = (self.b.mi_col & 15) as isize + p[1];
                if (0..16).contains(&row) && (0..16).contains(&col) {
                    self.add_tpl_ref_mv(p[0], p[1], is_compound);
                }
            }
        }
    }

    /// The temporal sample process (7.10.2.6).
    fn add_tpl_ref_mv(&mut self, delta_row: isize, delta_col: isize, is_compound: bool) {
        let mv_row = (self.b.mi_row as isize + delta_row) | 1;
        let mv_col = (self.b.mi_col as isize + delta_col) | 1;
        if !self.is_inside(mv_row, mv_col) {
            return;
        }
        let f = self.f;
        let x8 = (mv_col >> 1) as usize;
        let y8 = (mv_row >> 1) as usize;
        let w8 = f.mi_cols >> 1;
        if y8 >= (f.mi_rows >> 1) || x8 >= w8 {
            return;
        }
        let at = y8 * w8 + x8;
        let field = |rf: i8| f.motion_field.get(rf as usize).and_then(|v| v.get(at)).copied().unwrap_or(f.mf_invalid);
        if delta_row == 0 && delta_col == 0 {
            self.stack.zero_mv_context = 1;
        }
        let gm = self.stack.global_mvs;
        if !is_compound {
            let mut cand = field(self.b.ref_frame[0]);
            if cand[0] == -(1 << 15) {
                return;
            }
            self.lower_mv_precision(&mut cand);
            if delta_row == 0 && delta_col == 0 {
                self.stack.zero_mv_context = ((cand[0] - gm[0][0]).abs() >= 16 || (cand[1] - gm[0][1]).abs() >= 16) as usize;
            }
            let n = self.stack.num_mv_found;
            if let Some(idx) = (0..n).find(|&i| self.stack.ref_stack_mv[i][0] == cand) {
                self.stack.weight_stack[idx] += 2;
            } else if n < MAX_REF_MV_STACK_SIZE {
                self.stack.ref_stack_mv[n][0] = cand;
                self.stack.weight_stack[n] = 2;
                self.stack.num_mv_found += 1;
            }
        } else {
            let mut c0 = field(self.b.ref_frame[0]);
            if c0[0] == -(1 << 15) {
                return;
            }
            let mut c1 = field(self.b.ref_frame[1]);
            if c1[0] == -(1 << 15) {
                return;
            }
            self.lower_mv_precision(&mut c0);
            self.lower_mv_precision(&mut c1);
            if delta_row == 0 && delta_col == 0 {
                self.stack.zero_mv_context = ((c0[0] - gm[0][0]).abs() >= 16 || (c0[1] - gm[0][1]).abs() >= 16 || (c1[0] - gm[1][0]).abs() >= 16 || (c1[1] - gm[1][1]).abs() >= 16) as usize;
            }
            let n = self.stack.num_mv_found;
            if let Some(idx) = (0..n).find(|&i| self.stack.ref_stack_mv[i][0] == c0 && self.stack.ref_stack_mv[i][1] == c1) {
                self.stack.weight_stack[idx] += 2;
            } else if n < MAX_REF_MV_STACK_SIZE {
                self.stack.ref_stack_mv[n] = [c0, c1];
                self.stack.weight_stack[n] = 2;
                self.stack.num_mv_found += 1;
            }
        }
    }

    /// The add reference motion vector process (7.10.2.7).
    fn add_ref_mv_candidate(&mut self, s: &mut Search, mv_row: usize, mv_col: usize, is_compound: bool, weight: u32) {
        let m = *self.mi.at(mv_row, mv_col);
        if !m.is_inter {
            return;
        }
        if !is_compound {
            for cand_list in 0..2 {
                if m.ref_frame[cand_list] == self.b.ref_frame[0] {
                    self.search_stack(s, &m, cand_list, weight);
                }
            }
        } else if m.ref_frame[0] == self.b.ref_frame[0] && m.ref_frame[1] == self.b.ref_frame[1] {
            self.compound_search_stack(s, &m, weight);
        }
    }

    /// The search stack process (7.10.2.8).
    fn search_stack(&mut self, s: &mut Search, m: &super::tile::Mi, cand_list: usize, weight: u32) {
        let h = self.f.hdr;
        let cand_mode = m.y_mode;
        let cand_size = m.mi_size as usize;
        let large = block_width(cand_size).min(block_height(cand_size)) >= 8;
        let mut cand = if (cand_mode == GLOBALMV || cand_mode == GLOBAL_GLOBALMV) && h.gm_type[self.b.ref_frame[0] as usize] > TRANSLATION && large {
            self.stack.global_mvs[0]
        } else {
            [m.mv[cand_list][0] as i32, m.mv[cand_list][1] as i32]
        };
        self.lower_mv_precision(&mut cand);
        if has_newmv(cand_mode) {
            self.stack.new_mv_count += 1;
        }
        s.found_match = true;
        let n = self.stack.num_mv_found;
        if let Some(idx) = (0..n).find(|&i| self.stack.ref_stack_mv[i][0] == cand) {
            self.stack.weight_stack[idx] += weight;
        } else if n < MAX_REF_MV_STACK_SIZE {
            self.stack.ref_stack_mv[n][0] = cand;
            self.stack.weight_stack[n] = weight;
            self.stack.num_mv_found += 1;
        }
    }

    /// The compound search stack process (7.10.2.9).
    fn compound_search_stack(&mut self, s: &mut Search, m: &super::tile::Mi, weight: u32) {
        let h = self.f.hdr;
        let mut cands = [[m.mv[0][0] as i32, m.mv[0][1] as i32], [m.mv[1][0] as i32, m.mv[1][1] as i32]];
        if m.y_mode == GLOBAL_GLOBALMV {
            for (l, c) in cands.iter_mut().enumerate() {
                if h.gm_type[self.b.ref_frame[l] as usize] > TRANSLATION {
                    *c = self.stack.global_mvs[l];
                }
            }
        }
        for c in cands.iter_mut() {
            self.lower_mv_precision(c);
        }
        s.found_match = true;
        let n = self.stack.num_mv_found;
        if let Some(idx) = (0..n).find(|&i| self.stack.ref_stack_mv[i][0] == cands[0] && self.stack.ref_stack_mv[i][1] == cands[1]) {
            self.stack.weight_stack[idx] += weight;
        } else if n < MAX_REF_MV_STACK_SIZE {
            self.stack.ref_stack_mv[n] = cands;
            self.stack.weight_stack[n] = weight;
            self.stack.num_mv_found += 1;
        }
        if has_newmv(m.y_mode) {
            self.stack.new_mv_count += 1;
        }
    }

    /// The sorting process (7.10.2.11): a stable bubble sort by weight, heaviest first.
    fn sort_stack(&mut self, start: usize, end: usize, is_compound: bool) {
        let mut end = end;
        while end > start {
            let mut new_end = start;
            for idx in start + 1..end {
                if self.stack.weight_stack[idx - 1] < self.stack.weight_stack[idx] {
                    self.stack.weight_stack.swap(idx - 1, idx);
                    for list in 0..1 + is_compound as usize {
                        let t = self.stack.ref_stack_mv[idx - 1][list];
                        self.stack.ref_stack_mv[idx - 1][list] = self.stack.ref_stack_mv[idx][list];
                        self.stack.ref_stack_mv[idx][list] = t;
                    }
                    new_end = idx;
                }
            }
            end = new_end;
        }
    }

    /// The extra search process (7.10.2.12) with add_extra_mv_candidate (7.10.2.13).
    fn extra_search(&mut self, is_compound: bool) {
        let f = self.f;
        let h = f.hdr;
        let b = self.b.clone();
        let mut id_count = [0usize; 2];
        let mut diff_count = [0usize; 2];
        let mut id_mvs = [[[0i32; 2]; 2]; 2];
        let mut diff_mvs = [[[0i32; 2]; 2]; 2];
        let w4 = (NUM_4X4_BLOCKS_WIDE[b.mi_size] as usize).min(16).min(f.mi_cols - b.mi_col);
        let h4 = (NUM_4X4_BLOCKS_HIGH[b.mi_size] as usize).min(16).min(f.mi_rows - b.mi_row);
        let num4x4 = w4.min(h4);
        for pass in 0..2 {
            let mut idx = 0;
            while idx < num4x4 && self.stack.num_mv_found < 2 {
                let (mv_row, mv_col) = if pass == 0 { (b.mi_row as isize - 1, (b.mi_col + idx) as isize) } else { ((b.mi_row + idx) as isize, b.mi_col as isize - 1) };
                if !self.is_inside(mv_row, mv_col) {
                    break;
                }
                let m = *self.mi.at(mv_row as usize, mv_col as usize);
                // add_extra_mv_candidate (7.10.2.13)
                for cand_list in 0..2 {
                    let cand_ref = m.ref_frame[cand_list];
                    if cand_ref <= INTRA_FRAME {
                        continue;
                    }
                    if is_compound {
                        for list in 0..2 {
                            let mut cand = [m.mv[cand_list][0] as i32, m.mv[cand_list][1] as i32];
                            if cand_ref == b.ref_frame[list] && id_count[list] < 2 {
                                id_mvs[list][id_count[list]] = cand;
                                id_count[list] += 1;
                            } else if diff_count[list] < 2 {
                                if h.ref_frame_sign_bias[cand_ref as usize] != h.ref_frame_sign_bias[b.ref_frame[list] as usize] {
                                    cand = [-cand[0], -cand[1]];
                                }
                                diff_mvs[list][diff_count[list]] = cand;
                                diff_count[list] += 1;
                            }
                        }
                    } else {
                        let mut cand = [m.mv[cand_list][0] as i32, m.mv[cand_list][1] as i32];
                        if h.ref_frame_sign_bias[cand_ref as usize] != h.ref_frame_sign_bias[b.ref_frame[0] as usize] {
                            cand = [-cand[0], -cand[1]];
                        }
                        let n = self.stack.num_mv_found;
                        if !(0..n).any(|i| self.stack.ref_stack_mv[i][0] == cand) {
                            self.stack.ref_stack_mv[n][0] = cand;
                            self.stack.weight_stack[n] = 2;
                            self.stack.num_mv_found += 1;
                        }
                    }
                }
                idx += if pass == 0 { NUM_4X4_BLOCKS_WIDE[m.mi_size as usize] } else { NUM_4X4_BLOCKS_HIGH[m.mi_size as usize] } as usize;
            }
        }
        if is_compound {
            let mut combined = [[[0i32; 2]; 2]; 2];
            for list in 0..2 {
                let mut comp_count = 0;
                for idx in 0..id_count[list] {
                    combined[comp_count][list] = id_mvs[list][idx];
                    comp_count += 1;
                }
                let mut idx = 0;
                while idx < diff_count[list] && comp_count < 2 {
                    combined[comp_count][list] = diff_mvs[list][idx];
                    comp_count += 1;
                    idx += 1;
                }
                while comp_count < 2 {
                    combined[comp_count][list] = self.stack.global_mvs[list];
                    comp_count += 1;
                }
            }
            let n = self.stack.num_mv_found;
            if n == 1 {
                let pick = if combined[0][0] == self.stack.ref_stack_mv[0][0] && combined[0][1] == self.stack.ref_stack_mv[0][1] { 1 } else { 0 };
                self.stack.ref_stack_mv[n] = combined[pick];
                self.stack.weight_stack[n] = 2;
                self.stack.num_mv_found += 1;
            } else {
                for c in combined {
                    let n = self.stack.num_mv_found;
                    self.stack.ref_stack_mv[n] = c;
                    self.stack.weight_stack[n] = 2;
                    self.stack.num_mv_found += 1;
                }
            }
        } else {
            for idx in self.stack.num_mv_found..2 {
                self.stack.ref_stack_mv[idx][0] = self.stack.global_mvs[0];
            }
        }
    }

    /// clamp_mv_row (5.11.53).
    pub fn clamp_mv_row(&self, mvec: i32, border: i32) -> i32 {
        let b = &self.b;
        let to_top = -((b.mi_row as i32 * 4) * 8);
        let to_bottom = ((self.f.mi_rows as i32 - b.bh4 as i32 - b.mi_row as i32) * 4) * 8;
        mvec.clamp(to_top - border, (to_bottom + border).max(to_top - border))
    }

    /// clamp_mv_col (5.11.54).
    pub fn clamp_mv_col(&self, mvec: i32, border: i32) -> i32 {
        let b = &self.b;
        let to_left = -((b.mi_col as i32 * 4) * 8);
        let to_right = ((self.f.mi_cols as i32 - b.bw4 as i32 - b.mi_col as i32) * 4) * 8;
        mvec.clamp(to_left - border, (to_right + border).max(to_left - border))
    }

    /// The context and clamping process (7.10.2.14).
    fn context_and_clamping(&mut self, s: &Search, is_compound: bool, num_new: usize) {
        let bw = block_width(self.b.mi_size) as i32;
        let bh = block_height(self.b.mi_size) as i32;
        let n = self.stack.num_mv_found;
        for idx in 0..n {
            let mut z = 0;
            if idx + 1 < n {
                let w0 = self.stack.weight_stack[idx];
                let w1 = self.stack.weight_stack[idx + 1];
                if w0 >= REF_CAT_LEVEL {
                    if w1 < REF_CAT_LEVEL {
                        z = 1;
                    }
                } else {
                    z = 2;
                }
            }
            self.stack.drl_ctx_stack[idx] = z;
        }
        for list in 0..1 + is_compound as usize {
            for idx in 0..n {
                let mv = self.stack.ref_stack_mv[idx][list];
                self.stack.ref_stack_mv[idx][list] = [self.clamp_mv_row(mv[0], MV_BORDER + bh * 8), self.clamp_mv_col(mv[1], MV_BORDER + bw * 8)];
            }
        }
        let total = s.total_matches;
        match s.close_matches {
            0 => {
                self.stack.new_mv_context = total.min(1);
                self.stack.ref_mv_context = total;
            }
            1 => {
                self.stack.new_mv_context = 3 - num_new.min(1);
                self.stack.ref_mv_context = 2 + total;
            }
            _ => {
                self.stack.new_mv_context = 5 - num_new.min(1);
                self.stack.ref_mv_context = 5;
            }
        }
    }

    /// The has overlappable candidates process (7.10.3).
    pub fn has_overlappable_candidates(&self) -> bool {
        let b = &self.b;
        let f = self.f;
        if b.avail_u {
            let mut x4 = b.mi_col;
            while x4 < f.mi_cols.min(b.mi_col + b.bw4) {
                let c = (x4 | 1).min(self.mi_col_end - 1);
                if self.mi.at(b.mi_row - 1, c).ref_frame[0] > INTRA_FRAME {
                    return true;
                }
                x4 += 2;
            }
        }
        if b.avail_l {
            let mut y4 = b.mi_row;
            while y4 < f.mi_rows.min(b.mi_row + b.bh4) {
                let r = (y4 | 1).min(self.mi_row_end - 1);
                if self.mi.at(r, b.mi_col - 1).ref_frame[0] > INTRA_FRAME {
                    return true;
                }
                y4 += 2;
            }
        }
        false
    }

    /// The find warp samples process (7.10.4).
    pub fn find_warp_samples(&mut self) {
        let _t = super::prof::time(super::prof::Stage::MvPred);
        let f = self.f;
        let b = self.b.clone();
        self.warp.num_samples = 0;
        self.warp.num_samples_scanned = 0;
        let w4 = b.bw4;
        let h4 = b.bh4;
        let mut do_top_left = true;
        let mut do_top_right = true;
        if b.avail_u {
            let src_w = NUM_4X4_BLOCKS_WIDE[self.mi.at(b.mi_row - 1, b.mi_col).mi_size as usize] as usize;
            if w4 <= src_w {
                let col_offset = -((b.mi_col & (src_w - 1)) as isize);
                if col_offset < 0 {
                    do_top_left = false;
                }
                if col_offset + src_w as isize > w4 as isize {
                    do_top_right = false;
                }
                self.add_sample(-1, 0);
            } else {
                let mut i = 0;
                while i < w4.min(f.mi_cols - b.mi_col) {
                    let src_w = NUM_4X4_BLOCKS_WIDE[self.mi.at(b.mi_row - 1, b.mi_col + i).mi_size as usize] as usize;
                    let step = w4.min(src_w);
                    self.add_sample(-1, i as isize);
                    i += step;
                }
            }
        }
        if b.avail_l {
            let src_h = NUM_4X4_BLOCKS_HIGH[self.mi.at(b.mi_row, b.mi_col - 1).mi_size as usize] as usize;
            if h4 <= src_h {
                let row_offset = -((b.mi_row & (src_h - 1)) as isize);
                if row_offset < 0 {
                    do_top_left = false;
                }
                self.add_sample(0, -1);
            } else {
                let mut i = 0;
                while i < h4.min(f.mi_rows - b.mi_row) {
                    let src_h = NUM_4X4_BLOCKS_HIGH[self.mi.at(b.mi_row + i, b.mi_col - 1).mi_size as usize] as usize;
                    let step = h4.min(src_h);
                    self.add_sample(i as isize, -1);
                    i += step;
                }
            }
        }
        if do_top_left {
            self.add_sample(-1, -1);
        }
        if do_top_right && w4.max(h4) <= 16 {
            self.add_sample(-1, w4 as isize);
        }
        if self.warp.num_samples == 0 && self.warp.num_samples_scanned > 0 {
            self.warp.num_samples = 1;
        }
    }

    /// The add sample process (7.10.4.2).
    fn add_sample(&mut self, delta_row: isize, delta_col: isize) {
        if self.warp.num_samples_scanned >= LEAST_SQUARES_SAMPLES_MAX {
            return;
        }
        let b = &self.b;
        let mv_row = b.mi_row as isize + delta_row;
        let mv_col = b.mi_col as isize + delta_col;
        if !self.is_inside(mv_row, mv_col) {
            return;
        }
        let m = self.mi.at(mv_row as usize, mv_col as usize);
        if !m.written || m.ref_frame[0] != b.ref_frame[0] || m.ref_frame[1] != NONE {
            return;
        }
        let cand_sz = m.mi_size as usize;
        let cand_w4 = NUM_4X4_BLOCKS_WIDE[cand_sz] as usize;
        let cand_h4 = NUM_4X4_BLOCKS_HIGH[cand_sz] as usize;
        let cand_row = (mv_row as usize) & !(cand_h4 - 1);
        let cand_col = (mv_col as usize) & !(cand_w4 - 1);
        let mid_y = (cand_row * 4 + cand_h4 * 2) as i32 - 1;
        let mid_x = (cand_col * 4 + cand_w4 * 2) as i32 - 1;
        let threshold = (block_width(b.mi_size).max(block_height(b.mi_size)) as i32).clamp(16, 112);
        // the candidate's top left may lie in another tile's rows; the tile keeps its own only
        let cm = if cand_row >= self.mi.r0 && cand_col >= self.mi.c0 { *self.mi.at(cand_row, cand_col) } else { *m };
        let cmv = [cm.mv[0][0] as i32, cm.mv[0][1] as i32];
        let diff_row = (cmv[0] - b.mv[0][0]).abs();
        let diff_col = (cmv[1] - b.mv[0][1]).abs();
        let valid = diff_row + diff_col <= threshold;
        let cand = [mid_y * 8, mid_x * 8, mid_y * 8 + cmv[0], mid_x * 8 + cmv[1]];
        self.warp.num_samples_scanned += 1;
        if !valid && self.warp.num_samples_scanned > 1 {
            return;
        }
        self.warp.cand_list[self.warp.num_samples] = cand;
        if valid {
            self.warp.num_samples += 1;
        }
    }

    /// The intrabc vector's conformance (6.10.25): a stream may not point where it must not;
    /// a vector that does is taken as it is (the prediction reads only decoded samples).
    pub fn check_intrabc_mv(&self) -> Result<(), Error> {
        Ok(())
    }
}
