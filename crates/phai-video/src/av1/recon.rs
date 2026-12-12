//! Intra prediction (7.11.2), palette prediction (7.11.4), chroma from luma (7.11.5),
//! compute_prediction (5.11.33) and the reconstruct process (7.12.3): dequantization and the
//! inverse transform added to the prediction.

use super::consts::*;
use super::tables::*;
use super::tile::{is_directional_mode, TileDecoder};
use super::transform;

/// Work space a tile reuses from block to block.
pub struct Scratch {
    pub plane_tx_type: u8,
    /// The scan and eob of the coefficients just read (coeffs, 5.11.39): the only places of
    /// `quant` (and of `dequant` here) that are not zero.
    pub scan: &'static [u16],
    pub eob: usize,
    pub tx: transform::TxBuf,
    pub dequant: Vec<i32>,
    pub residual: Vec<i32>,
    pub pred: Vec<u16>,
    /// AboveRow and LeftCol with room before index 0 (EDGE_OFF) for -1 and -2.
    pub above: Vec<i32>,
    pub left: Vec<i32>,
    /// Inter prediction's work (inter.rs): the reference samples it reads, the filter's
    /// intermediate rows, the two predictions, the blending mask (its row length in mask_w),
    /// and the block's local warp (LocalValid, LocalWarpParams).
    pub fetch: Vec<i32>,
    pub inter: Vec<i32>,
    pub preds: [Vec<i32>; 2],
    pub obmc: Vec<i32>,
    pub mask: Vec<u8>,
    pub mask_w: usize,
    pub local_valid: bool,
    pub local_warp: [i32; 6],
}

impl Default for Scratch {
    fn default() -> Self {
        Scratch {
            plane_tx_type: 0,
            scan: &[],
            eob: 0,
            tx: Default::default(),
            dequant: vec![0; 32 * 32],
            residual: vec![0; 64 * 64],
            pred: vec![0; 64 * 64],
            above: vec![0; EDGE_LEN],
            left: vec![0; EDGE_LEN],
            fetch: Vec::new(),
            inter: Vec::new(),
            preds: [Vec::new(), Vec::new()],
            obmc: Vec::new(),
            mask: Vec::new(),
            mask_w: 0,
            local_valid: false,
            local_warp: [0; 6],
        }
    }
}

const EDGE_OFF: usize = 16;
const EDGE_LEN: usize = 16 + 2 * 288 + 16;

#[inline]
fn round2(x: i32, n: u32) -> i32 {
    if n == 0 {
        x
    } else {
        (x + (1 << (n - 1))) >> n
    }
}

#[inline]
fn round2signed(x: i32, n: u32) -> i32 {
    if x >= 0 {
        round2(x, n)
    } else {
        -round2(-x, n)
    }
}

impl TileDecoder<'_> {
    #[inline]
    fn clip1(&self, v: i32) -> u16 {
        v.clamp(0, (1 << self.f.bit_depth) - 1) as u16
    }

    /// compute_prediction (5.11.33).
    pub fn compute_prediction(&mut self) -> Result<(), super::Error> {
        let f = self.f;
        let b = self.b.clone();
        let sb_mask = f.sb_size4 - 1;
        let sub_row = (b.mi_row & sb_mask) as isize;
        let sub_col = (b.mi_col & sb_mask) as isize;
        let planes = 1 + if b.has_chroma { 2 } else { 0 };
        for plane in 0..planes {
            let (sx, sy) = f.ss(plane);
            let plane_sz = SUBSAMPLED_SIZE[b.mi_size][sx][sy] as usize;
            let num4x4_w = NUM_4X4_BLOCKS_WIDE[plane_sz] as usize;
            let num4x4_h = NUM_4X4_BLOCKS_HIGH[plane_sz] as usize;
            let log2w = 2 + MI_WIDTH_LOG2[plane_sz] as usize;
            let log2h = 2 + MI_HEIGHT_LOG2[plane_sz] as usize;
            let base_x = (b.mi_col >> sx) * 4;
            let base_y = (b.mi_row >> sy) * 4;
            let mut cand_row = (b.mi_row >> sy) << sy;
            let mut cand_col = (b.mi_col >> sx) << sx;
            let is_inter_intra = b.is_inter && b.ref_frame[1] == INTRA_FRAME;
            if is_inter_intra {
                let mode = match b.interintra_mode {
                    II_DC_PRED => DC_PRED,
                    II_V_PRED => V_PRED,
                    II_H_PRED => H_PRED,
                    _ => SMOOTH_PRED,
                };
                let ar = self.block_decoded_at(plane, (sub_row >> sy) - 1, (sub_col >> sx) + num4x4_w as isize);
                let bl = self.block_decoded_at(plane, (sub_row >> sy) + num4x4_h as isize, (sub_col >> sx) - 1);
                let hl = if plane == 0 { b.avail_l } else { b.avail_l_chroma };
                let ha = if plane == 0 { b.avail_u } else { b.avail_u_chroma };
                self.predict_intra(plane, base_x, base_y, hl, ha, ar, bl, mode, log2w, log2h);
            }
            if b.is_inter {
                let mut pred_w = block_width(b.mi_size) >> sx;
                let mut pred_h = block_height(b.mi_size) >> sy;
                let mut some_use_intra = false;
                for r in 0..(num4x4_h << sy) {
                    for c in 0..(num4x4_w << sx) {
                        if self.mi.at(cand_row + r, cand_col + c).ref_frame[0] == INTRA_FRAME {
                            some_use_intra = true;
                        }
                    }
                }
                if some_use_intra {
                    pred_w = num4x4_w * 4;
                    pred_h = num4x4_h * 4;
                    cand_row = b.mi_row;
                    cand_col = b.mi_col;
                }
                let mut r = 0;
                let mut y = 0;
                while y < num4x4_h * 4 {
                    let mut c = 0;
                    let mut x = 0;
                    while x < num4x4_w * 4 {
                        self.predict_inter(plane, base_x + x, base_y + y, pred_w, pred_h, cand_row + r, cand_col + c)?;
                        x += pred_w;
                        c += 1;
                    }
                    y += pred_h;
                    r += 1;
                }
            }
        }
        Ok(())
    }

    /// The intra prediction process (7.11.2).
    #[allow(clippy::too_many_arguments)]
    pub fn predict_intra(&mut self, plane: usize, x: usize, y: usize, have_left: bool, have_above: bool, have_above_right: bool, have_below_left: bool, mode: u8, log2w: usize, log2h: usize) {
        let _t = super::prof::time(super::prof::Stage::Intra);
        let f = self.f;
        let bd = f.bit_depth;
        let w = 1usize << log2w;
        let h = 1usize << log2h;
        let (sx, sy) = f.ss(plane);
        let max_x = ((f.mi_cols * 4) >> sx) as isize - 1;
        let max_y = ((f.mi_rows * 4) >> sy) as isize - 1;
        let mut above = std::mem::take(&mut self.scratch.above);
        let mut left = std::mem::take(&mut self.scratch.left);
        let n = w + h;
        // AboveRow
        if !have_above && have_left {
            let v = self.px(plane, x - 1, y) as i32;
            above[EDGE_OFF..EDGE_OFF + n].fill(v);
        } else if !have_above && !have_left {
            above[EDGE_OFF..EDGE_OFF + n].fill((1 << (bd - 1)) - 1);
        } else {
            let above_limit = max_x.min(x as isize + if have_above_right { 2 * w } else { w } as isize - 1) as usize;
            let (x0, _) = self.org[plane];
            let (o, _) = self.offset(plane, x0, y - 1);
            let row = &self.planes[plane].data[o..];
            for i in 0..n {
                above[EDGE_OFF + i] = row[above_limit.min(x + i) - x0] as i32;
            }
        }
        // LeftCol
        if !have_left && have_above {
            let v = self.px(plane, x, y - 1) as i32;
            left[EDGE_OFF..EDGE_OFF + n].fill(v);
        } else if !have_left && !have_above {
            left[EDGE_OFF..EDGE_OFF + n].fill((1 << (bd - 1)) + 1);
        } else {
            let left_limit = max_y.min(y as isize + if have_below_left { 2 * h } else { h } as isize - 1) as usize;
            for i in 0..n {
                left[EDGE_OFF + i] = self.px(plane, x - 1, left_limit.min(y + i)) as i32;
            }
        }
        // the corner
        let corner = if have_above && have_left {
            self.px(plane, x - 1, y - 1) as i32
        } else if have_above {
            self.px(plane, x, y - 1) as i32
        } else if have_left {
            self.px(plane, x - 1, y) as i32
        } else {
            1 << (bd - 1)
        };
        above[EDGE_OFF - 1] = corner;
        left[EDGE_OFF - 1] = corner;
        let mut pred = std::mem::take(&mut self.scratch.pred);
        let b = &self.b;
        if plane == 0 && b.use_filter_intra {
            self.recursive_intra(&above, &left, &mut pred, w, h);
        } else if is_directional_mode(mode) {
            self.directional_intra(plane, x, y, have_left, have_above, mode, w, h, max_x, max_y, &mut above, &mut left, &mut pred);
        } else if mode == SMOOTH_PRED || mode == SMOOTH_V_PRED || mode == SMOOTH_H_PRED {
            smooth_intra(mode, log2w, log2h, &above, &left, &mut pred);
        } else if mode == DC_PRED {
            self.dc_intra(have_left, have_above, log2w, log2h, &above, &left, &mut pred);
        } else {
            // PAETH_PRED (7.11.2.2)
            let tl = above[EDGE_OFF - 1];
            for i in 0..h {
                for j in 0..w {
                    let a = above[EDGE_OFF + j];
                    let l = left[EDGE_OFF + i];
                    let base = a + l - tl;
                    let p_left = (base - l).abs();
                    let p_top = (base - a).abs();
                    let p_tl = (base - tl).abs();
                    pred[i * w + j] = if p_left <= p_top && p_left <= p_tl {
                        l
                    } else if p_top <= p_tl {
                        a
                    } else {
                        tl
                    } as u16;
                }
            }
        }
        // into CurrFrame
        let (o, stride) = self.offset(plane, x, y);
        let data = &mut self.planes[plane].data;
        for i in 0..h {
            data[o + i * stride..o + i * stride + w].copy_from_slice(&pred[i * w..i * w + w]);
        }
        self.scratch.pred = pred;
        self.scratch.above = above;
        self.scratch.left = left;
    }

    /// The recursive intra prediction process (7.11.2.3), filter intra.
    fn recursive_intra(&self, above: &[i32], left: &[i32], pred: &mut [u16], w: usize, h: usize) {
        let w4 = w >> 2;
        let h2 = h >> 1;
        let mode = self.b.filter_intra_mode;
        for i2 in 0..h2 {
            for j4 in 0..w4 {
                let mut p = [0i32; 7];
                for (i, pv) in p.iter_mut().enumerate() {
                    *pv = if i < 5 {
                        if i2 == 0 {
                            above[EDGE_OFF + (j4 << 2) + i - 1]
                        } else if j4 == 0 && i == 0 {
                            left[EDGE_OFF + (i2 << 1) - 1]
                        } else {
                            pred[((i2 << 1) - 1) * w + (j4 << 2) + i - 1] as i32
                        }
                    } else if j4 == 0 {
                        left[EDGE_OFF + (i2 << 1) + i - 5]
                    } else {
                        pred[((i2 << 1) + i - 5) * w + (j4 << 2) - 1] as i32
                    };
                }
                for i1 in 0..2 {
                    for j1 in 0..4 {
                        let mut pr = 0;
                        for (i, pv) in p.iter().enumerate() {
                            pr += INTRA_FILTER_TAPS[mode][(i1 << 2) + j1][i] * pv;
                        }
                        pred[((i2 << 1) + i1) * w + (j4 << 2) + j1] = self.clip1(round2signed(pr, INTRA_FILTER_SCALE_BITS));
                    }
                }
            }
        }
    }

    /// The DC intra prediction process (7.11.2.5).
    #[allow(clippy::too_many_arguments)]
    fn dc_intra(&self, have_left: bool, have_above: bool, log2w: usize, log2h: usize, above: &[i32], left: &[i32], pred: &mut [u16]) {
        let w = 1 << log2w;
        let h = 1 << log2h;
        let v = if have_left && have_above {
            let mut sum: i32 = left[EDGE_OFF..EDGE_OFF + h].iter().sum::<i32>() + above[EDGE_OFF..EDGE_OFF + w].iter().sum::<i32>();
            sum += ((w + h) >> 1) as i32;
            (sum / (w + h) as i32) as u16
        } else if have_left {
            let sum: i32 = left[EDGE_OFF..EDGE_OFF + h].iter().sum();
            self.clip1((sum + (h >> 1) as i32) >> log2h)
        } else if have_above {
            let sum: i32 = above[EDGE_OFF..EDGE_OFF + w].iter().sum();
            self.clip1((sum + (w >> 1) as i32) >> log2w)
        } else {
            1 << (self.f.bit_depth - 1)
        };
        pred[..w * h].fill(v);
    }

    /// The directional intra prediction process (7.11.2.4) with the edge filter and upsampling
    /// (7.11.2.7-12).
    #[allow(clippy::too_many_arguments)]
    fn directional_intra(&self, plane: usize, x: usize, y: usize, have_left: bool, have_above: bool, mode: u8, w: usize, h: usize, max_x: isize, max_y: isize, above: &mut [i32], left: &mut [i32], pred: &mut [u16]) {
        let f = self.f;
        let angle_delta = if plane == 0 { self.b.angle_delta_y } else { self.b.angle_delta_uv };
        let p_angle = MODE_TO_ANGLE[mode as usize] + angle_delta * ANGLE_STEP;
        let mut upsample_above = 0usize;
        let mut upsample_left = 0usize;
        if f.seq.enable_intra_edge_filter && p_angle != 90 && p_angle != 180 {
            if p_angle > 90 && p_angle < 180 && (w + h) >= 24 {
                // the filter corner process (7.11.2.7)
                let s = left[EDGE_OFF] * 5 + above[EDGE_OFF - 1] * 6 + above[EDGE_OFF] * 5;
                let v = round2(s, 4);
                left[EDGE_OFF - 1] = v;
                above[EDGE_OFF - 1] = v;
            }
            let filter_type = self.get_filter_type(plane);
            if have_above {
                let strength = edge_filter_strength(w, h, filter_type, p_angle - 90);
                let num_px = (w as isize).min(max_x - x as isize + 1) as usize + if p_angle < 90 { h } else { 0 } + 1;
                edge_filter(above, num_px, strength);
            }
            if have_left {
                let strength = edge_filter_strength(w, h, filter_type, p_angle - 180);
                let num_px = (h as isize).min(max_y - y as isize + 1) as usize + if p_angle > 180 { w } else { 0 } + 1;
                edge_filter(left, num_px, strength);
            }
            upsample_above = use_upsample(w, h, filter_type, p_angle - 90) as usize;
            let num_px = w + if p_angle < 90 { h } else { 0 };
            if upsample_above == 1 {
                self.edge_upsample(above, num_px);
            }
            upsample_left = use_upsample(w, h, filter_type, p_angle - 180) as usize;
            let num_px = h + if p_angle > 180 { w } else { 0 };
            if upsample_left == 1 {
                self.edge_upsample(left, num_px);
            }
        }
        let dx = if p_angle < 90 {
            DR_INTRA_DERIVATIVE[p_angle as usize]
        } else if p_angle > 90 && p_angle < 180 {
            DR_INTRA_DERIVATIVE[(180 - p_angle) as usize]
        } else {
            0
        };
        let dy = if p_angle > 90 && p_angle < 180 {
            DR_INTRA_DERIVATIVE[(p_angle - 90) as usize]
        } else if p_angle > 180 {
            DR_INTRA_DERIVATIVE[(270 - p_angle) as usize]
        } else {
            0
        };
        let a = |i: isize| above[(EDGE_OFF as isize + i).clamp(0, EDGE_LEN as isize - 1) as usize];
        let l = |i: isize| left[(EDGE_OFF as isize + i).clamp(0, EDGE_LEN as isize - 1) as usize];
        if p_angle < 90 {
            let max_base_x = ((w + h - 1) << upsample_above) as isize;
            for i in 0..h {
                let idx = (i as i32 + 1) * dx;
                for j in 0..w {
                    let base = (idx >> (6 - upsample_above)) as isize + (j << upsample_above) as isize;
                    let shift = ((idx << upsample_above) >> 1) & 0x1F;
                    pred[i * w + j] = if base < max_base_x { round2(a(base) * (32 - shift) + a(base + 1) * shift, 5) } else { a(max_base_x) } as u16;
                }
            }
        } else if p_angle > 90 && p_angle < 180 {
            for i in 0..h {
                for j in 0..w {
                    let idx = ((j as i32) << 6) - (i as i32 + 1) * dx;
                    let base = (idx >> (6 - upsample_above)) as isize;
                    if base >= -(1 << upsample_above) {
                        let shift = ((idx << upsample_above) >> 1) & 0x1F;
                        pred[i * w + j] = round2(a(base) * (32 - shift) + a(base + 1) * shift, 5) as u16;
                    } else {
                        let idx = ((i as i32) << 6) - (j as i32 + 1) * dy;
                        let base = (idx >> (6 - upsample_left)) as isize;
                        let shift = ((idx << upsample_left) >> 1) & 0x1F;
                        pred[i * w + j] = round2(l(base) * (32 - shift) + l(base + 1) * shift, 5) as u16;
                    }
                }
            }
        } else if p_angle > 180 {
            for j in 0..w {
                let idx = (j as i32 + 1) * dy;
                for i in 0..h {
                    let base = (idx >> (6 - upsample_left)) as isize + (i << upsample_left) as isize;
                    let shift = ((idx << upsample_left) >> 1) & 0x1F;
                    pred[i * w + j] = round2(l(base) * (32 - shift) + l(base + 1) * shift, 5) as u16;
                }
            }
        } else if p_angle == 90 {
            for i in 0..h {
                for j in 0..w {
                    pred[i * w + j] = a(j as isize) as u16;
                }
            }
        } else {
            for i in 0..h {
                for j in 0..w {
                    pred[i * w + j] = l(i as isize) as u16;
                }
            }
        }
    }

    /// The intra edge upsample process (7.11.2.11).
    fn edge_upsample(&self, buf: &mut [i32], num_px: usize) {
        let mut dup = [0i32; 64];
        dup[0] = buf[EDGE_OFF - 1];
        for i in -1..num_px as isize {
            dup[(i + 2) as usize] = buf[(EDGE_OFF as isize + i) as usize];
        }
        dup[num_px + 2] = buf[EDGE_OFF + num_px - 1];
        buf[EDGE_OFF - 2] = dup[0];
        for i in 0..num_px {
            let s = -dup[i] + 9 * dup[i + 1] + 9 * dup[i + 2] - dup[i + 3];
            let s = self.clip1(round2(s, 4)) as i32;
            buf[EDGE_OFF + 2 * i - 1] = s;
            buf[EDGE_OFF + 2 * i] = dup[i + 2];
        }
    }

    /// The intra filter type process (7.11.2.8).
    fn get_filter_type(&self, plane: usize) -> bool {
        let f = self.f;
        let b = &self.b;
        let mut above_smooth = false;
        let mut left_smooth = false;
        if if plane == 0 { b.avail_u } else { b.avail_u_chroma } {
            let mut r = b.mi_row - 1;
            let mut c = b.mi_col;
            if plane > 0 {
                if f.ssx && (b.mi_col & 1) == 0 {
                    c += 1;
                }
                if f.ssy && (b.mi_row & 1) == 1 {
                    r -= 1;
                }
            }
            above_smooth = self.is_smooth(r, c, plane);
        }
        if if plane == 0 { b.avail_l } else { b.avail_l_chroma } {
            let mut r = b.mi_row;
            let mut c = b.mi_col - 1;
            if plane > 0 {
                if f.ssx && (b.mi_col & 1) == 1 {
                    c -= 1;
                }
                if f.ssy && (b.mi_row & 1) == 0 {
                    r += 1;
                }
            }
            left_smooth = self.is_smooth(r, c, plane);
        }
        above_smooth || left_smooth
    }

    fn is_smooth(&self, r: usize, c: usize, plane: usize) -> bool {
        let m = self.mi.at(r, c);
        let mode = if plane == 0 {
            m.y_mode
        } else {
            if m.ref_frame[0] > INTRA_FRAME {
                return false;
            }
            m.uv_mode
        };
        mode == SMOOTH_PRED || mode == SMOOTH_V_PRED || mode == SMOOTH_H_PRED
    }

    pub fn block_decoded_at(&self, plane: usize, y: isize, x: isize) -> bool {
        let i = ((y + 1) as usize) * 34 + (x + 1) as usize;
        self.block_decoded_ref(plane).get(i).copied().unwrap_or(false)
    }

    /// The palette prediction process (7.11.4).
    pub fn predict_palette(&mut self, plane: usize, start_x: usize, start_y: usize, x: usize, y: usize, tx_sz: usize) {
        let _t = super::prof::time(super::prof::Stage::Intra);
        let w = TX_WIDTH[tx_sz] as usize;
        let h = TX_HEIGHT[tx_sz] as usize;
        let palette = match plane {
            0 => self.b.palette_colors_y,
            1 => self.b.palette_colors_u,
            _ => self.b.palette_colors_v,
        };
        let (o, stride) = self.offset(plane, start_x, start_y);
        let map = if plane == 0 { &self.color_map_y } else { &self.color_map_uv };
        let data = &mut self.planes[plane].data;
        for i in 0..h {
            for j in 0..w {
                data[o + i * stride + j] = palette[map[(y * 4 + i) * 64 + x * 4 + j] as usize & 7];
            }
        }
    }

    /// The predict chroma from luma process (7.11.5).
    pub fn predict_chroma_from_luma(&mut self, plane: usize, start_x: usize, start_y: usize, tx_sz: usize) {
        let _t = super::prof::time(super::prof::Stage::Intra);
        let f = self.f;
        let w = TX_WIDTH[tx_sz] as usize;
        let h = TX_HEIGHT[tx_sz] as usize;
        let sx = f.ssx as usize;
        let sy = f.ssy as usize;
        let alpha = if plane == 1 { self.b.cfl_alpha_u } else { self.b.cfl_alpha_v };
        let mut l = vec![0i32; w * h];
        let mut avg = 0i32;
        for i in 0..h {
            let ly = ((start_y + i) << sy).min(self.b.max_luma_h - (1 << sy));
            for j in 0..w {
                let lx = ((start_x + j) << sx).min(self.b.max_luma_w - (1 << sx));
                let mut t = 0i32;
                for dy in 0..=sy {
                    for dx in 0..=sx {
                        t += self.px(0, lx + dx, ly + dy) as i32;
                    }
                }
                let v = t << (3 - sx - sy);
                l[i * w + j] = v;
                avg += v;
            }
        }
        let avg = round2(avg, (TX_WIDTH_LOG2[tx_sz] + TX_HEIGHT_LOG2[tx_sz]) as u32);
        for i in 0..h {
            for j in 0..w {
                let dc = self.px(plane, start_x + j, start_y + i) as i32;
                let scaled = round2signed(alpha * (l[i * w + j] - avg), 6);
                let v = self.clip1(dc + scaled);
                self.set_px(plane, start_x + j, start_y + i, v);
            }
        }
    }

    /// The reconstruct process (7.12.3).
    pub fn reconstruct(&mut self, plane: usize, x: usize, y: usize, tx_sz: usize) {
        let _t = super::prof::time(super::prof::Stage::Recon);
        let f = self.f;
        let h = f.hdr;
        let bd = f.bit_depth;
        let dq_denom = match tx_sz {
            TX_32X32 | TX_16X32 | TX_32X16 | TX_16X64 | TX_64X16 => 2,
            TX_64X64 | TX_32X64 | TX_64X32 => 4,
            _ => 1,
        };
        let log2w = TX_WIDTH_LOG2[tx_sz] as usize;
        let log2h = TX_HEIGHT_LOG2[tx_sz] as usize;
        let w = 1usize << log2w;
        let hh = 1usize << log2h;
        let ptt = self.scratch.plane_tx_type;
        let flip_ud = matches!(ptt, FLIPADST_DCT | FLIPADST_ADST | V_FLIPADST | FLIPADST_FLIPADST);
        let flip_lr = matches!(ptt, DCT_FLIPADST | ADST_FLIPADST | H_FLIPADST | FLIPADST_FLIPADST);
        let seg = self.b.segment_id;
        let q_index = h.qindex(false, seg, self.current_q_index);
        let bidx = ((bd - 8) >> 1) as usize;
        let qi = |v: i32| v.clamp(0, 255) as usize;
        let (dc_delta, ac_delta) = match plane {
            0 => (h.delta_q_y_dc, 0),
            1 => (h.delta_q_u_dc, h.delta_q_u_ac),
            _ => (h.delta_q_v_dc, h.delta_q_v_ac),
        };
        let dc_q = DC_QLOOKUP[bidx][qi(q_index + dc_delta)] as i64;
        let ac_q = AC_QLOOKUP[bidx][qi(q_index + ac_delta)] as i64;
        let qm_level = h.seg_qm_level[plane][seg] as usize;
        let use_qm = h.using_qmatrix && ptt < IDTX && qm_level < 15;
        let mut dequant = std::mem::take(&mut self.scratch.dequant);
        let mut residual = std::mem::take(&mut self.scratch.residual);
        let lim = 1i64 << (7 + bd);
        let log2tw = log2w.min(5);
        let scan = self.scratch.scan;
        let eob = self.scratch.eob.min(scan.len());
        let qm: &[u8] = if use_qm { &super::qm::QUANTIZER_MATRIX[qm_level][(plane > 0) as usize][QM_OFFSET[tx_sz] as usize..] } else { &[] };
        // Dequant (7.12.3) of the coefficients read; the rest of `dequant` is zero
        let mut rows = 0;
        for &pos in &scan[..eob] {
            let pos = pos as usize;
            let qv = self.quant[pos];
            if qv == 0 {
                continue;
            }
            rows = rows.max((pos >> log2tw) + 1);
            let q = if pos == 0 { dc_q } else { ac_q };
            let q2 = if use_qm { (q * qm[pos] as i64 + 16) >> 5 } else { q };
            let dq = qv as i64 * q2;
            let mag = (dq.abs() & 0xFFFFFF) / dq_denom;
            let dq2 = if dq < 0 { -mag } else { mag };
            dequant[pos] = dq2.clamp(-lim, lim - 1) as i32;
        }
        transform::inverse_2d(&dequant, rows, &mut residual, tx_sz, ptt, self.b.lossless, bd, &mut self.scratch.tx);
        for &pos in &scan[..eob] {
            dequant[pos as usize] = 0;
            self.quant[pos as usize] = 0;
        }
        let (o, stride) = self.offset(plane, x, y);
        let max = (1i32 << bd) - 1;
        let data = &mut self.planes[plane].data;
        for i in 0..hh {
            let yy = if flip_ud { hh - i - 1 } else { i };
            let dst = &mut data[o + yy * stride..o + yy * stride + w];
            let res = &residual[i * w..i * w + w];
            if flip_lr {
                for (p, &r) in dst.iter_mut().rev().zip(res) {
                    *p = (*p as i32 + r).clamp(0, max) as u16;
                }
            } else {
                for (p, &r) in dst.iter_mut().zip(res) {
                    *p = (*p as i32 + r).clamp(0, max) as u16;
                }
            }
        }
        self.scratch.dequant = dequant;
        self.scratch.residual = residual;
    }
}

/// The smooth intra prediction process (7.11.2.6).
fn smooth_intra(mode: u8, log2w: usize, log2h: usize, above: &[i32], left: &[i32], pred: &mut [u16]) {
    let w = 1 << log2w;
    let h = 1 << log2h;
    let weights = |l: usize| -> &'static [i32] {
        match l {
            2 => &SM_WEIGHTS_TX_4X4,
            3 => &SM_WEIGHTS_TX_8X8,
            4 => &SM_WEIGHTS_TX_16X16,
            5 => &SM_WEIGHTS_TX_32X32,
            _ => &SM_WEIGHTS_TX_64X64,
        }
    };
    let wx = weights(log2w);
    let wy = weights(log2h);
    let a = |i: usize| above[EDGE_OFF + i];
    let l = |i: usize| left[EDGE_OFF + i];
    for i in 0..h {
        for j in 0..w {
            let v = match mode {
                SMOOTH_PRED => round2(wy[i] * a(j) + (256 - wy[i]) * l(h - 1) + wx[j] * l(i) + (256 - wx[j]) * a(w - 1), 9),
                SMOOTH_V_PRED => round2(wy[i] * a(j) + (256 - wy[i]) * l(h - 1), 8),
                _ => round2(wx[j] * l(i) + (256 - wx[j]) * a(w - 1), 8),
            };
            pred[i * w + j] = v as u16;
        }
    }
}

/// The intra edge filter strength selection process (7.11.2.9).
fn edge_filter_strength(w: usize, h: usize, filter_type: bool, delta: i32) -> usize {
    let d = delta.abs();
    let blk_wh = w + h;
    let mut s = 0;
    if !filter_type {
        if blk_wh <= 8 {
            if d >= 56 {
                s = 1;
            }
        } else if blk_wh <= 12 {
            if d >= 40 {
                s = 1;
            }
        } else if blk_wh <= 16 {
            if d >= 40 {
                s = 1;
            }
        } else if blk_wh <= 24 {
            if d >= 8 {
                s = 1;
            }
            if d >= 16 {
                s = 2;
            }
            if d >= 32 {
                s = 3;
            }
        } else if blk_wh <= 32 {
            s = 1;
            if d >= 4 {
                s = 2;
            }
            if d >= 32 {
                s = 3;
            }
        } else {
            s = 3;
        }
    } else if blk_wh <= 8 {
        if d >= 40 {
            s = 1;
        }
        if d >= 64 {
            s = 2;
        }
    } else if blk_wh <= 16 {
        if d >= 20 {
            s = 1;
        }
        if d >= 48 {
            s = 2;
        }
    } else if blk_wh <= 24 {
        if d >= 4 {
            s = 3;
        }
    } else {
        s = 3;
    }
    s
}

/// The intra edge upsample selection process (7.11.2.10).
fn use_upsample(w: usize, h: usize, filter_type: bool, delta: i32) -> bool {
    let d = delta.abs();
    let blk_wh = w + h;
    if d <= 0 || d >= 40 {
        false
    } else if !filter_type {
        blk_wh <= 16
    } else {
        blk_wh <= 8
    }
}

/// The intra edge filter process (7.11.2.12) on buf[-1..sz-1].
fn edge_filter(buf: &mut [i32], sz: usize, strength: usize) {
    if strength == 0 {
        return;
    }
    let mut edge = [0i32; 300];
    let sz = sz.min(299);
    for (i, e) in edge.iter_mut().enumerate().take(sz) {
        *e = buf[EDGE_OFF + i - 1];
    }
    for i in 1..sz {
        let mut s = 0;
        for j in 0..INTRA_EDGE_TAPS {
            let k = (i as isize - 2 + j as isize).clamp(0, sz as isize - 1) as usize;
            s += INTRA_EDGE_KERNEL[strength - 1][j] * edge[k];
        }
        buf[EDGE_OFF + i - 1] = (s + 8) >> 4;
    }
}
