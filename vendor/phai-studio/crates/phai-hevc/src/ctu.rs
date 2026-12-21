//! The slice segment data (H.265 7.3.8): CTUs, SAO syntax, the coding quadtree, coding units
//! (intra and PCM), the transform tree and residual coding, with their CABAC contexts (9.3.4.2),
//! and the reconstruction of each transform block as it is read (8.4.4.1, 8.6).
//!
//! What if: a stream that lies (a QP delta, a coefficient or a count out of its range, a slice
//! that runs past the picture, data that end early) gets an error, never a panic or an endless
//! loop: every loop is bounded by the block it reads, and the engine's reads past the data are
//! counted and refused.

use crate::cabac::*;
use crate::intra;
use crate::params::{Pps, Sps};
use crate::pic::{Pic, Sao, SliceInfo, BYPASS, INTRA, NO_FILTER, PCM};
use crate::slice::{SliceHeader, I};
use crate::transform::{diag, Block, Factors};
use crate::Error;

fn bad(w: &'static str) -> Error {
    Error::Bad(w)
}

/// What carries from one slice segment of a picture to the next: the contexts stored for WPP
/// and for dependent slice segments (9.3.2.4), and the QpY of the last coding unit.
#[derive(Default)]
pub struct Carry {
    wpp: Option<([u8; COUNT], [u8; 4])>,
    ds: Option<([u8; COUNT], [u8; 4])>,
    last_qp_y: i32,
    /// SliceAddrRs of the current slice
    slice_addr: u32,
}

/// The scans of 6.5.3 to 6.5.5 for blocks of 1, 2, 4 and 8 (index log2), by scanIdx.
static SCANS: std::sync::OnceLock<Scans> = std::sync::OnceLock::new();

struct Scans {
    s: [[Vec<(u8, u8)>; 3]; 4],
}

impl Scans {
    fn new() -> Scans {
        let mut s: [[Vec<(u8, u8)>; 3]; 4] = Default::default();
        for (l, row) in s.iter_mut().enumerate() {
            let n = 1usize << l;
            row[0] = diag(n);
            row[1] = (0..n * n).map(|i| ((i % n) as u8, (i / n) as u8)).collect();
            row[2] = (0..n * n).map(|i| ((i / n) as u8, (i % n) as u8)).collect();
        }
        Scans { s }
    }
}

/// ctxIdxMap (9-50)
const CTX_IDX_MAP: [u8; 16] = [0, 1, 4, 5, 2, 3, 4, 5, 6, 6, 8, 8, 7, 7, 8, 8];
/// Table 8-3: modes of 4:2:2 chroma
const MODE_422: [u8; 35] = [0, 1, 2, 2, 2, 2, 3, 5, 7, 8, 10, 12, 13, 15, 17, 18, 19, 20, 21, 22, 23, 23, 24, 24, 25, 25, 26, 27, 27, 28, 28, 29, 29, 30, 31];
/// Table 8-10
const QPC_420: [i32; 14] = [29, 30, 31, 32, 33, 33, 34, 34, 35, 35, 36, 36, 37, 37];

/// QpC from qPi (Table 8-10, or Min( qPi, 51 ) for other than 4:2:0)
pub fn qp_c(qpi: i32, chroma_array_type: u32) -> i32 {
    if chroma_array_type != 1 {
        qpi.min(51)
    } else if qpi < 30 {
        qpi
    } else if qpi > 43 {
        qpi - 6
    } else {
        QPC_420[(qpi - 30) as usize]
    }
}

struct Dec<'p, 'd> {
    pic: &'p mut Pic,
    sps: Sps,
    pps: Pps,
    h: &'d SliceHeader,
    e: Engine<'d>,
    factors: Option<Factors>,
    stat: [u8; 4],
    slice_qp: i32,
    // quantization groups (8.6.1)
    log2_min_qg: u32,
    log2_min_cqg: u32,
    qg: (usize, usize),
    qg_reset: bool,
    qp_pred: i32,
    qp_y: i32,
    last_qp_y: i32,
    cu_qp_delta_coded: bool,
    cu_qp_delta: i32,
    cu_chroma_qp_offset_coded: bool,
    cu_qp_offset: [i32; 2],
    ctb_ts: usize,
    // the current coding unit
    cu_bypass: bool,
    coef: Vec<i32>,
    res_y: Vec<i32>,
    pred: Vec<i32>,
}

/// Decodes one slice segment of an I slice into `pic`; `rbsp` is the NAL unit's RBSP (after its
/// two header bytes) and the data start at `h.data_byte`.
pub fn decode_slice(pic: &mut Pic, carry: &mut Carry, h: &SliceHeader, rbsp: &[u8]) -> Result<(), Error> {
    if h.slice_type != I {
        return Err(Error::Unsupported("hevc: P and B slices (only intra pictures are decoded)"));
    }
    let sps = pic.sps.clone();
    let pps = pic.pps.clone();
    let w_ctb = sps.pic_w_ctb as usize;
    let n_ctb = sps.pic_size_ctb() as usize;
    if !h.dependent {
        carry.slice_addr = h.segment_address;
        pic.slices.push(SliceInfo::of(h, h.segment_address));
    } else if pic.slices.is_empty() {
        return Err(bad("hevc: a dependent slice segment with no slice before it"));
    }
    if pic.slices.len() > u16::MAX as usize - 1 {
        return Err(bad("hevc: too many slices"));
    }
    let slice_idx = (pic.slices.len() - 1) as u16;
    let factors = if sps.scaling_list_enabled { pps.scaling.as_ref().or(sps.scaling.as_ref()).map(Factors::new) } else { None };
    let init_type = 0;
    let slice_qp = h.qp_y(&pps);
    let start = h.data_byte.min(rbsp.len());
    let mut d = Dec {
        e: Engine::new(rbsp, start, init_contexts(init_type, slice_qp)),
        log2_min_qg: sps.log2_ctb - pps.diff_cu_qp_delta_depth,
        log2_min_cqg: sps.log2_ctb - pps.diff_cu_chroma_qp_offset_depth,
        pic,
        h,
        factors,
        stat: [0; 4],
        slice_qp,
        qg: (usize::MAX, usize::MAX),
        qg_reset: true,
        qp_pred: slice_qp,
        qp_y: slice_qp,
        last_qp_y: slice_qp,
        cu_qp_delta_coded: false,
        cu_qp_delta: 0,
        cu_chroma_qp_offset_coded: false,
        cu_qp_offset: [0, 0],
        ctb_ts: 0,
        cu_bypass: false,
        coef: vec![0; 32 * 32],
        res_y: vec![0; 32 * 32],
        pred: vec![0; 32 * 32],
        sps,
        pps,
    };
    let tiles_ts_to_rs = d.pic.tiles.ts_to_rs.clone();
    let mut ts = d.pic.tiles.rs_to_ts[h.segment_address as usize] as usize;
    let mut first = true;
    loop {
        let rs = tiles_ts_to_rs[ts] as usize;
        d.ctb_ts = ts;
        if d.pic.ctb_slice[rs] != u16::MAX {
            return Err(bad("hevc: a CTB decoded twice"));
        }
        let tile_id = &d.pic.tiles.tile_id;
        let first_in_tile = ts == 0 || tile_id[ts] != tile_id[ts - 1];
        let wpp_row = d.pps.entropy_coding_sync && (rs.is_multiple_of(w_ctb) || tile_id[ts] != tile_id[d.pic.tiles.rs_to_ts[rs - 1] as usize]);
        d.pic.ctb_slice[rs] = slice_idx;
        let (x0, y0) = ((rs % w_ctb) << d.sps.log2_ctb, (rs / w_ctb) << d.sps.log2_ctb);
        // 9.3.2.1
        if first_in_tile {
            if !first {
                d.e.st = init_contexts(init_type, slice_qp);
            }
            d.stat = [0; 4];
            d.qg_reset = true;
        } else if wpp_row {
            let ctb = 1isize << d.sps.log2_ctb;
            let synced = d.pic.available(x0, y0, x0 as isize + ctb, y0 as isize - ctb);
            match (synced, carry.wpp) {
                (true, Some((st, stat))) => {
                    d.e.st = st;
                    d.stat = stat;
                }
                _ => {
                    d.e.st = init_contexts(init_type, slice_qp);
                    d.stat = [0; 4];
                }
            }
            d.qg_reset = true;
        } else if first && h.dependent {
            {
                let (st, stat) = carry.ds.ok_or(bad("hevc: a dependent slice segment with no contexts stored"))?;
                d.e.st = st;
                d.stat = stat;
                d.qg_reset = false;
                d.last_qp_y = carry.last_qp_y;
            }
        }
        first = false;
        d.ctu(x0, y0, rs, w_ctb)?;
        let end = d.e.terminate() == 1;
        if d.pps.entropy_coding_sync {
            let tile_id = &d.pic.tiles.tile_id;
            if rs % w_ctb == 1 || (rs > 1 && w_ctb > 1 && tile_id[ts] != tile_id[d.pic.tiles.rs_to_ts[rs - 2] as usize]) {
                carry.wpp = Some((d.e.st, d.stat));
            }
        }
        d.pic.decoded += 1;
        if d.e.overrun() {
            return Err(bad("hevc: slice data cut short"));
        }
        if end {
            break;
        }
        ts += 1;
        if ts >= n_ctb {
            return Err(bad("hevc: a slice running past the picture"));
        }
        let rs2 = tiles_ts_to_rs[ts] as usize;
        let tile_id = &d.pic.tiles.tile_id;
        if (d.pps.tiles && tile_id[ts] != tile_id[ts - 1]) || (d.pps.entropy_coding_sync && (rs2.is_multiple_of(w_ctb) || tile_id[ts] != tile_id[d.pic.tiles.rs_to_ts[rs2 - 1] as usize])) {
            if d.e.terminate() != 1 {
                return Err(bad("hevc: end_of_subset_one_bit not 1"));
            }
            d.e.restart();
        }
    }
    if d.pps.dependent_slice_segments {
        carry.ds = Some((d.e.st, d.stat));
    }
    carry.last_qp_y = d.last_qp_y;
    Ok(())
}

impl Dec<'_, '_> {
    fn ctu(&mut self, x0: usize, y0: usize, rs: usize, w_ctb: usize) -> Result<(), Error> {
        if self.h.sao_luma || self.h.sao_chroma {
            self.sao(rs, w_ctb)?;
        }
        self.quadtree(x0, y0, self.sps.log2_ctb, 0)
    }

    /// sao( rx, ry ) (7.3.8.3)
    fn sao(&mut self, rs: usize, w_ctb: usize) -> Result<(), Error> {
        let (rx, ry) = (rs % w_ctb, rs / w_ctb);
        let t = &self.pic.tiles;
        let ts = t.rs_to_ts[rs];
        let addr = self.pic.slices[self.pic.ctb_slice[rs] as usize].addr_rs as usize;
        let mut merge_left = false;
        if rx > 0 && rs > addr && t.tile_id[ts as usize] == t.tile_id[t.rs_to_ts[rs - 1] as usize] {
            merge_left = self.e.decision(SAO_MERGE) == 1;
        }
        let mut merge_up = false;
        if ry > 0 && !merge_left && rs - w_ctb >= addr && t.tile_id[ts as usize] == t.tile_id[t.rs_to_ts[rs - w_ctb] as usize] {
            merge_up = self.e.decision(SAO_MERGE) == 1;
        }
        if merge_left {
            self.pic.sao[rs] = self.pic.sao[rs - 1];
            return Ok(());
        }
        if merge_up {
            self.pic.sao[rs] = self.pic.sao[rs - w_ctb];
            return Ok(());
        }
        let mut out = [Sao::default(); 3];
        let comps = if self.sps.chroma_array_type != 0 { 3 } else { 1 };
        for c in 0..comps {
            if !((self.h.sao_luma && c == 0) || (self.h.sao_chroma && c > 0)) {
                continue;
            }
            let kind = if c == 2 {
                out[1].kind
            } else if self.e.decision(SAO_TYPE) == 0 {
                0
            } else if self.e.bypass() == 0 {
                1
            } else {
                2
            };
            out[c].kind = kind;
            if kind == 0 {
                continue;
            }
            let bit_depth = if c == 0 { self.sps.bit_depth_y } else { self.sps.bit_depth_c };
            let cmax = (1u32 << (bit_depth.min(10) - 5)) - 1;
            let mut abs = [0i32; 4];
            for a in abs.iter_mut() {
                let mut v = 0;
                while v < cmax && self.e.bypass() == 1 {
                    v += 1;
                }
                *a = v as i32;
            }
            let scale = if c == 0 { self.pps.log2_sao_offset_scale_luma } else { self.pps.log2_sao_offset_scale_chroma };
            if kind == 1 {
                for a in abs.iter_mut() {
                    if *a != 0 && self.e.bypass() == 1 {
                        *a = -*a;
                    }
                }
                out[c].class = self.e.bypass_bits(5) as u8;
            } else {
                abs[2] = -abs[2];
                abs[3] = -abs[3];
                out[c].class = if c == 2 { out[1].class } else { self.e.bypass_bits(2) as u8 };
            }
            for i in 0..4 {
                out[c].offsets[i] = (abs[i] << scale) as i16;
            }
        }
        self.pic.sao[rs] = out;
        Ok(())
    }

    /// coding_quadtree( ) (7.3.8.4)
    fn quadtree(&mut self, x0: usize, y0: usize, log2: u32, depth: u32) -> Result<(), Error> {
        let n = 1usize << log2;
        let sps = &self.sps;
        let split = if x0 + n <= self.pic.w && y0 + n <= self.pic.h && log2 > sps.log2_min_cb {
            let w4 = self.pic.w4;
            let mut inc = 0;
            if self.pic.available(x0, y0, x0 as isize - 1, y0 as isize) && self.pic.depth[(y0 >> 2) * w4 + ((x0 - 1) >> 2)] as u32 > depth {
                inc += 1;
            }
            if self.pic.available(x0, y0, x0 as isize, y0 as isize - 1) && self.pic.depth[((y0 - 1) >> 2) * w4 + (x0 >> 2)] as u32 > depth {
                inc += 1;
            }
            self.e.decision(SPLIT_CU + inc) == 1
        } else {
            log2 > sps.log2_min_cb
        };
        if self.pps.cu_qp_delta && log2 >= self.log2_min_qg {
            self.cu_qp_delta_coded = false;
            self.cu_qp_delta = 0;
        }
        if self.h.cu_chroma_qp_offset_enabled && log2 >= self.log2_min_cqg {
            self.cu_chroma_qp_offset_coded = false;
        }
        if split {
            let h = n / 2;
            self.quadtree(x0, y0, log2 - 1, depth + 1)?;
            if x0 + h < self.pic.w {
                self.quadtree(x0 + h, y0, log2 - 1, depth + 1)?;
            }
            if y0 + h < self.pic.h {
                self.quadtree(x0, y0 + h, log2 - 1, depth + 1)?;
            }
            if x0 + h < self.pic.w && y0 + h < self.pic.h {
                self.quadtree(x0 + h, y0 + h, log2 - 1, depth + 1)?;
            }
            Ok(())
        } else {
            self.coding_unit(x0, y0, log2, depth)
        }
    }

    /// qPY_PRED at the start of a quantization group (8.6.1).
    fn start_qg(&mut self, x: usize, y: usize) {
        let m = (1usize << self.log2_min_qg) - 1;
        let (xq, yq) = (x & !m, y & !m);
        if (xq, yq) == self.qg {
            return;
        }
        self.qg = (xq, yq);
        let prev = if self.qg_reset { self.slice_qp } else { self.last_qp_y };
        self.qg_reset = false;
        let w4 = self.pic.w4;
        let ctb = self.pic.ctb_of(x, y);
        let same_ctb = |p: &Pic, xn: usize, yn: usize| p.ctb_of(xn, yn) == ctb;
        let a = if xq > 0 && self.pic.available(x, y, xq as isize - 1, yq as isize) && same_ctb(self.pic, xq - 1, yq) { self.pic.qp[(yq >> 2) * w4 + ((xq - 1) >> 2)] as i32 } else { prev };
        let b = if yq > 0 && self.pic.available(x, y, xq as isize, yq as isize - 1) && same_ctb(self.pic, xq, yq - 1) { self.pic.qp[((yq - 1) >> 2) * w4 + (xq >> 2)] as i32 } else { prev };
        self.qp_pred = (a + b + 1) >> 1;
    }

    fn set_qp_y(&mut self) {
        let off = self.sps.qp_bd_offset_y();
        self.qp_y = ((self.qp_pred + self.cu_qp_delta + 52 + 2 * off) % (52 + off)) - off;
    }

    /// coding_unit( ) (7.3.8.5) of an I slice.
    fn coding_unit(&mut self, x0: usize, y0: usize, log2: u32, depth: u32) -> Result<(), Error> {
        let n = 1usize << log2;
        let w4 = self.pic.w4;
        self.start_qg(x0, y0);
        self.set_qp_y();
        self.cu_bypass = self.pps.transquant_bypass && self.e.decision(TRANSQUANT_BYPASS) == 1;
        let nxn = log2 == self.sps.log2_min_cb && self.e.decision(PART_MODE) == 0;
        let mut flags = INTRA;
        if self.cu_bypass {
            flags |= BYPASS | NO_FILTER;
        }
        Pic::fill(&mut self.pic.flags, w4, x0, y0, n, n, flags);
        Pic::fill(&mut self.pic.depth, w4, x0, y0, n, n, depth as u8);
        let sps = &self.sps;
        let pcm = !nxn && sps.pcm && log2 >= sps.log2_min_pcm && log2 <= sps.log2_max_pcm && self.e.terminate() == 1;
        // the coding block's own left and top edges (8.7.2.2: its transform tree's root), also
        // for a PCM block, which has no transform tree
        for j in 0..n / 4 {
            self.pic.bs_v[((y0 >> 2) + j) * w4 + (x0 >> 2)] = 2;
            self.pic.bs_h[(y0 >> 2) * w4 + (x0 >> 2) + j] = 2;
        }
        if pcm {
            let mut f = flags | PCM;
            if self.sps.pcm_loop_filter_disabled {
                f |= NO_FILTER;
            }
            Pic::fill(&mut self.pic.flags, w4, x0, y0, n, n, f);
            Pic::fill(&mut self.pic.ipm, w4, x0, y0, n, n, 1);
            self.pcm_sample(x0, y0, n)?;
            self.e.pcm_end();
        } else {
            self.intra_modes(x0, y0, n, nxn);
            let max_depth = self.sps.max_th_depth_intra + nxn as u32;
            self.transform_tree(x0, y0, x0, y0, log2, 0, 0, max_depth, nxn, [false; 2], [false; 2])?;
        }
        let qp = self.qp_y as i8;
        Pic::fill(&mut self.pic.qp, w4, x0, y0, n, n, qp);
        self.last_qp_y = self.qp_y;
        Ok(())
    }

    /// pcm_sample( ) (7.3.8.7)
    fn pcm_sample(&mut self, x0: usize, y0: usize, n: usize) -> Result<(), Error> {
        self.e.pcm_align();
        let sps = &self.sps;
        let (dy, dc) = (sps.pcm_bit_depth_y, sps.pcm_bit_depth_c);
        let (sy, sc) = (sps.bit_depth_y - dy, sps.bit_depth_c - dc);
        let w = self.pic.w;
        for y in 0..n {
            for x in 0..n {
                let v = self.e.pcm(dy) << sy;
                self.pic.planes[0][(y0 + y) * w + x0 + x] = v as u16;
            }
        }
        if sps.chroma_array_type != 0 {
            let (sw, sh) = (sps.sub_w as usize, sps.sub_h as usize);
            let cw = self.pic.cw;
            for c in 1..3 {
                for y in 0..n / sh {
                    for x in 0..n / sw {
                        let v = self.e.pcm(dc) << sc;
                        self.pic.planes[c][(y0 / sh + y) * cw + x0 / sw + x] = v as u16;
                    }
                }
            }
        }
        if self.e.overrun() {
            return Err(bad("hevc: PCM samples cut short"));
        }
        Ok(())
    }

    /// The luma and chroma intra prediction modes of a coding unit (7.3.8.5, 8.4.2, 8.4.3).
    fn intra_modes(&mut self, x0: usize, y0: usize, n: usize, nxn: bool) {
        let w4 = self.pic.w4;
        let pb = if nxn { n / 2 } else { n };
        let parts = if nxn { 4 } else { 1 };
        let mut prev = [false; 4];
        for p in prev.iter_mut().take(parts) {
            *p = self.e.decision(PREV_INTRA) == 1;
        }
        let mut sel = [0u32; 4];
        for (i, s) in sel.iter_mut().enumerate().take(parts) {
            *s = if prev[i] {
                if self.e.bypass() == 0 {
                    0
                } else {
                    1 + self.e.bypass()
                }
            } else {
                self.e.bypass_bits(5)
            };
        }
        let mut luma = [0u8; 4];
        for i in 0..parts {
            let (xp, yp) = (x0 + (i & 1) * pb, y0 + (i >> 1) * pb);
            let cand = |pic: &Pic, xn: isize, yn: isize, above: bool| -> u32 {
                if !pic.available(xp, yp, xn, yn) {
                    return 1;
                }
                let k = (yn as usize >> 2) * w4 + (xn as usize >> 2);
                if pic.flags[k] & INTRA == 0 || pic.flags[k] & PCM != 0 {
                    return 1;
                }
                if above && (yn as usize) < ((yp >> pic.sps.log2_ctb) << pic.sps.log2_ctb) {
                    return 1;
                }
                pic.ipm[k] as u32
            };
            let a = cand(self.pic, xp as isize - 1, yp as isize, false);
            let b = cand(self.pic, xp as isize, yp as isize - 1, true);
            let mut list = if a == b {
                if a < 2 {
                    [0, 1, 26]
                } else {
                    [a, 2 + ((a + 29) % 32), 2 + ((a - 2 + 1) % 32)]
                }
            } else {
                let c = if a != 0 && b != 0 {
                    0
                } else if a != 1 && b != 1 {
                    1
                } else {
                    26
                };
                [a, b, c]
            };
            let mode = if prev[i] {
                list[sel[i] as usize]
            } else {
                list.sort_unstable();
                let mut m = sel[i];
                for &c in list.iter() {
                    if m >= c {
                        m += 1;
                    }
                }
                m
            };
            luma[i] = mode as u8;
            Pic::fill(&mut self.pic.ipm, w4, xp, yp, pb, pb, mode as u8);
        }
        let cat = self.sps.chroma_array_type;
        if cat == 0 {
            return;
        }
        let chroma_parts = if cat == 3 { parts } else { 1 };
        let mut cmode = [0u32; 4];
        for c in cmode.iter_mut().take(chroma_parts) {
            *c = if self.e.decision(CHROMA_PRED) == 0 { 4 } else { self.e.bypass_bits(2) };
        }
        for i in 0..chroma_parts {
            let x = luma[i] as u32;
            let mut m = match cmode[i] {
                4 => x,
                k => {
                    let v = [0, 26, 10, 1][k as usize];
                    if v == x {
                        34
                    } else {
                        v
                    }
                }
            };
            if cat == 2 {
                m = MODE_422[m as usize] as u32;
            }
            let (xp, yp, s) = if cat == 3 { (x0 + (i & 1) * pb, y0 + (i >> 1) * pb, pb) } else { (x0, y0, n) };
            Pic::fill(&mut self.pic.ipmc, w4, xp, yp, s, s, m as u8);
            Pic::fill(&mut self.pic.ipmc_dm, w4, xp, yp, s, s, cmode[i] == 4);
        }
    }

    /// transform_tree( ) (7.3.8.8); `parent_cb`, `parent_cr` are the parent's cbf_cb and cbf_cr
    /// (two each, for 4:2:2).
    #[allow(clippy::too_many_arguments)]
    fn transform_tree(&mut self, x0: usize, y0: usize, xb: usize, yb: usize, log2: u32, depth: u32, blk: u32, max_depth: u32, nxn: bool, parent_cb: [bool; 2], parent_cr: [bool; 2]) -> Result<(), Error> {
        let sps = &self.sps;
        let split = if log2 <= sps.log2_max_tb && log2 > sps.log2_min_tb && depth < max_depth && !(nxn && depth == 0) {
            self.e.decision(SPLIT_TRANSFORM + 5 - log2 as usize) == 1
        } else {
            log2 > sps.log2_max_tb || (nxn && depth == 0)
        };
        let cat = sps.chroma_array_type;
        let mut cb = [false; 2];
        let mut cr = [false; 2];
        if (log2 > 2 && cat != 0) || cat == 3 {
            for (flags, parent) in [(&mut cb, parent_cb), (&mut cr, parent_cr)] {
                if depth == 0 || parent[0] {
                    flags[0] = self.e.decision(CBF_CHROMA + depth as usize) == 1;
                    if cat == 2 && (!split || log2 == 3) {
                        flags[1] = self.e.decision(CBF_CHROMA + depth as usize) == 1;
                    }
                }
            }
        }
        if split {
            let h = 1usize << (log2 - 1);
            let (pcb, pcr) = (cb, cr);
            self.transform_tree(x0, y0, x0, y0, log2 - 1, depth + 1, 0, max_depth, nxn, pcb, pcr)?;
            self.transform_tree(x0 + h, y0, x0, y0, log2 - 1, depth + 1, 1, max_depth, nxn, pcb, pcr)?;
            self.transform_tree(x0, y0 + h, x0, y0, log2 - 1, depth + 1, 2, max_depth, nxn, pcb, pcr)?;
            self.transform_tree(x0 + h, y0 + h, x0, y0, log2 - 1, depth + 1, 3, max_depth, nxn, pcb, pcr)
        } else {
            let cbf_luma = self.e.decision(CBF_LUMA + (depth == 0) as usize) == 1;
            self.transform_unit(x0, y0, xb, yb, log2, blk, cbf_luma, cb, cr, parent_cb, parent_cr)
        }
    }

    /// transform_unit( ) (7.3.8.10) with the reconstruction of its blocks (8.4.4.1).
    #[allow(clippy::too_many_arguments)]
    fn transform_unit(&mut self, x0: usize, y0: usize, xb: usize, yb: usize, log2: u32, blk: u32, cbf_luma: bool, cb: [bool; 2], cr: [bool; 2], parent_cb: [bool; 2], parent_cr: [bool; 2]) -> Result<(), Error> {
        let cat = self.sps.chroma_array_type;
        let small = cat != 3 && log2 == 2;
        let (ccb, ccr) = if small { (parent_cb, parent_cr) } else { (cb, cr) };
        let cbf_chroma = cat != 0 && (ccb[0] || ccr[0] || (cat == 2 && (ccb[1] || ccr[1])));
        let n = 1usize << log2;
        // the edges of the transform block, for deblocking (8.7.2.3): every one is bS 2 in intra
        let w4 = self.pic.w4;
        for j in 0..n / 4 {
            self.pic.bs_v[((y0 >> 2) + j) * w4 + (x0 >> 2)] = 2;
            self.pic.bs_h[(y0 >> 2) * w4 + (x0 >> 2) + j] = 2;
        }
        if cbf_luma || cbf_chroma {
            self.delta_qp()?;
            if cbf_chroma && !self.cu_bypass {
                self.chroma_qp_offset();
            }
        }
        // luma
        let mode = self.pic.ipm[(y0 >> 2) * w4 + (x0 >> 2)] as u32;
        self.res_y[..n * n].fill(0);
        self.block(0, x0, y0, n, mode, cbf_luma, 0)?;
        if cat == 0 {
            return Ok(());
        }
        let log2c = if cat == 3 { log2 } else { log2 - 1 }.max(2);
        let nc = 1usize << log2c;
        let (sw, sh) = (self.sps.sub_w as usize, self.sps.sub_h as usize);
        if log2 > 2 || cat == 3 {
            let cmode = self.pic.ipmc[(y0 >> 2) * w4 + (x0 >> 2)] as u32;
            for (c, flags) in [(1usize, cb), (2, cr)] {
                let cross = self.pps.cross_component_prediction && cbf_luma && self.pic.ipmc_dm[(y0 >> 2) * w4 + (x0 >> 2)];
                let scale = if cross { self.cross_comp_pred(c - 1) } else { 0 };
                for t in 0..if cat == 2 { 2 } else { 1 } {
                    self.block(c, x0 / sw, y0 / sh + t * nc, nc, cmode, flags[t], scale)?;
                }
            }
        } else if blk == 3 {
            let cmode = self.pic.ipmc[(yb >> 2) * w4 + (xb >> 2)] as u32;
            for (c, flags) in [(1usize, parent_cb), (2, parent_cr)] {
                for t in 0..if cat == 2 { 2 } else { 1 } {
                    self.block(c, xb / sw, yb / sh + t * nc, nc, cmode, flags[t], 0)?;
                }
            }
        }
        Ok(())
    }

    /// cross_comp_pred( ) (7.3.8.12): ResScaleVal
    fn cross_comp_pred(&mut self, c: usize) -> i32 {
        let mut v = 0;
        while v < 4 && self.e.decision(LOG2_RES_SCALE + 4 * c + v) == 1 {
            v += 1;
        }
        if v == 0 {
            return 0;
        }
        let sign = self.e.decision(RES_SCALE_SIGN + c);
        (1 << (v - 1)) * (1 - 2 * sign as i32)
    }

    /// One transform block of component c at (xc, yc) in that component's samples: its
    /// prediction, its residual when coded (with the luma's share for cross-component
    /// prediction, 8.6.6), and the two added (8.4.4.1, 8.6.7).
    #[allow(clippy::too_many_arguments)]
    fn block(&mut self, c: usize, xc: usize, yc: usize, n: usize, mode: u32, cbf: bool, res_scale: i32) -> Result<(), Error> {
        let mut pred = std::mem::take(&mut self.pred);
        intra::predict(self.pic, c, xc, yc, n, mode, self.cu_bypass, &mut pred);
        let mut res_present = false;
        if cbf {
            self.residual(c, n, mode)?;
            res_present = true;
        }
        if c > 0 && res_scale != 0 {
            if !res_present {
                self.coef[..n * n].fill(0);
                res_present = true;
            }
            let (by, bc) = (self.sps.bit_depth_y, self.sps.bit_depth_c);
            // (8-324) in 64 bits: rY << BitDepthC is past 32 bits at 16-bit chroma
            for i in 0..n * n {
                let add = (res_scale as i64 * (((self.res_y[i] as i64) << bc) >> by)) >> 3;
                self.coef[i] = (self.coef[i] as i64 + add).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            }
        }
        if c == 0 && res_present {
            self.res_y[..n * n].copy_from_slice(&self.coef[..n * n]);
        }
        let bit_depth = if c == 0 { self.sps.bit_depth_y } else { self.sps.bit_depth_c };
        let max = (1i32 << bit_depth) - 1;
        let stride = if c == 0 { self.pic.w } else { self.pic.cw };
        let plane = &mut self.pic.planes[c];
        for y in 0..n {
            for x in 0..n {
                let r = if res_present { self.coef[y * n + x] } else { 0 };
                plane[(yc + y) * stride + xc + x] = (pred[y * n + x] + r).clamp(0, max) as u16;
            }
        }
        self.pred = pred;
        Ok(())
    }

    /// delta_qp( ) (7.3.8.14)
    fn delta_qp(&mut self) -> Result<(), Error> {
        if !self.pps.cu_qp_delta || self.cu_qp_delta_coded {
            return Ok(());
        }
        self.cu_qp_delta_coded = true;
        let mut v = 0i32;
        while v < 5 && self.e.decision(CU_QP_DELTA + (v > 0) as usize) == 1 {
            v += 1;
        }
        if v == 5 {
            let mut k = 0;
            while self.e.bypass() == 1 {
                v += 1 << k;
                k += 1;
                if k > 24 {
                    return Err(bad("hevc: cu_qp_delta_abs too long"));
                }
            }
            v += self.e.bypass_bits(k) as i32;
        }
        if v != 0 && self.e.bypass() == 1 {
            v = -v;
        }
        let half = self.sps.qp_bd_offset_y() / 2;
        if v < -(26 + half) || v > 25 + half {
            return Err(bad("hevc: CuQpDeltaVal out of range"));
        }
        self.cu_qp_delta = v;
        self.set_qp_y();
        Ok(())
    }

    /// chroma_qp_offset( ) (7.3.8.15)
    fn chroma_qp_offset(&mut self) {
        if !self.h.cu_chroma_qp_offset_enabled || self.cu_chroma_qp_offset_coded {
            return;
        }
        let flag = self.e.decision(CHROMA_QP_OFFSET_FLAG) == 1;
        let len = self.pps.cb_qp_offset_list.len();
        let mut idx = 0;
        if flag && len > 1 {
            while idx < len - 1 && self.e.decision(CHROMA_QP_OFFSET_IDX) == 1 {
                idx += 1;
            }
        }
        self.cu_qp_offset = if flag { [self.pps.cb_qp_offset_list[idx], self.pps.cr_qp_offset_list[idx]] } else { [0, 0] };
        self.cu_chroma_qp_offset_coded = true;
    }

    /// Qp'Y, Qp'Cb or Qp'Cr (8.6.1)
    fn qp_prime(&self, c: usize) -> i32 {
        if c == 0 {
            return self.qp_y + self.sps.qp_bd_offset_y();
        }
        let off_c = self.sps.qp_bd_offset_c();
        let o = if c == 1 { self.pps.cb_qp_offset + self.h.cb_qp_offset } else { self.pps.cr_qp_offset + self.h.cr_qp_offset } + self.cu_qp_offset[c - 1];
        let qpi = (self.qp_y + o).clamp(-off_c, 57);
        qp_c(qpi, self.sps.chroma_array_type) + off_c
    }

    /// residual_coding( ) (7.3.8.11) into `coef`, then scaled and transformed into the residual.
    fn residual(&mut self, c: usize, n: usize, mode: u32) -> Result<(), Error> {
        let log2 = n.trailing_zeros();
        let sps = &self.sps;
        let pps = &self.pps;
        let chroma = c > 0;
        let bypass = self.cu_bypass;
        let ts = pps.transform_skip && !bypass && log2 <= pps.log2_max_transform_skip_size && self.e.decision(TRANSFORM_SKIP + chroma as usize) == 1;
        let scan_idx = if log2 == 2 || (log2 == 3 && (c == 0 || sps.chroma_array_type == 3)) {
            if (6..=14).contains(&mode) {
                2
            } else if (22..=30).contains(&mode) {
                1
            } else {
                0
            }
        } else {
            0
        };
        // last_sig_coeff_x/y_prefix and suffix
        let (off, shift) = if chroma { (15, log2 - 2) } else { (3 * (log2 - 2) + ((log2 - 1) >> 2), (log2 + 1) >> 2) };
        let cmax = (log2 << 1) - 1;
        let mut prefix = [0u32; 2];
        for (k, base) in [LAST_X, LAST_Y].into_iter().enumerate() {
            let mut v = 0;
            while v < cmax && self.e.decision(base + (off + (v >> shift)) as usize) == 1 {
                v += 1;
            }
            prefix[k] = v;
        }
        let mut last = [0u32; 2];
        for k in 0..2 {
            let p = prefix[k];
            last[k] = if p > 3 {
                let nb = (p >> 1) - 1;
                (1 << nb) * (2 + (p & 1)) + self.e.bypass_bits(nb)
            } else {
                p
            };
        }
        let (mut lx, mut ly) = (last[0] as usize, last[1] as usize);
        if scan_idx == 2 {
            std::mem::swap(&mut lx, &mut ly);
        }
        if lx >= n || ly >= n {
            return Err(bad("hevc: the last significant coefficient outside its block"));
        }
        let coef = &mut self.coef;
        coef[..n * n].fill(0);
        let sb_l = (log2 - 2) as usize;
        let sbw = 1usize << sb_l;
        let scans = SCANS.get_or_init(Scans::new);
        let sb_scan = &scans.s[sb_l][scan_idx];
        let pos_scan = &scans.s[2][scan_idx];
        // find the sub-block and position of the last coefficient
        let mut last_sb = 0;
        let mut last_pos = 0;
        'find: for (i, &(xs, ys)) in sb_scan.iter().enumerate() {
            for (p, &(xp, yp)) in pos_scan.iter().enumerate() {
                if ((xs as usize) << 2) + xp as usize == lx && ((ys as usize) << 2) + yp as usize == ly {
                    last_sb = i;
                    last_pos = p;
                    break 'find;
                }
            }
        }
        let mut csbf = [0u8; 64];
        let mut g1_prev: i32 = 1;
        let mut first_sb = true;
        let sign_hiding_allowed = pps.sign_data_hiding && !bypass && !(sps.implicit_rdpcm && ts && (mode == 10 || mode == 26));
        let ts_ctx = sps.transform_skip_context && (ts || bypass);
        let align = sps.cabac_bypass_alignment;
        let persistent = sps.persistent_rice_adaptation;
        let sb_type = 2 * (c == 0) as usize + (ts || bypass) as usize;
        let ext = sps.extended_precision;
        let bit_depth = if c == 0 { sps.bit_depth_y } else { sps.bit_depth_c };
        let log2_range = if ext { 15.max(bit_depth + 6) } else { 15 };
        let (mut max_x, mut max_y) = (0usize, 0usize);
        for i in (0..=last_sb).rev() {
            let (xs, ys) = (sb_scan[i].0 as usize, sb_scan[i].1 as usize);
            let mut infer_dc = false;
            let coded = if i < last_sb && i > 0 {
                let mut inc = 0;
                if xs + 1 < sbw {
                    inc += csbf[ys * 8 + xs + 1] as usize;
                }
                if ys + 1 < sbw {
                    inc += csbf[(ys + 1) * 8 + xs] as usize;
                }
                let v = self.e.decision(CSBF + inc.min(1) + if chroma { 2 } else { 0 }) == 1;
                infer_dc = true;
                v
            } else {
                true
            };
            csbf[ys * 8 + xs] = coded as u8;
            if !coded {
                continue;
            }
            let prev_csbf = (if xs + 1 < sbw { csbf[ys * 8 + xs + 1] } else { 0 }) | (if ys + 1 < sbw { csbf[(ys + 1) * 8 + xs] << 1 } else { 0 });
            // significance
            let mut sig = [false; 16];
            let mut nsig = 0;
            let mut list = [0u8; 16];
            let start = if i == last_sb {
                sig[last_pos] = true;
                list[0] = last_pos as u8;
                nsig = 1;
                last_pos as isize - 1
            } else {
                15
            };
            let mut p = start;
            while p >= 0 {
                let pu = p as usize;
                let (xp, yp) = (pos_scan[pu].0 as usize, pos_scan[pu].1 as usize);
                let (xc, yc) = ((xs << 2) + xp, (ys << 2) + yp);
                let s = if pu > 0 || !infer_dc {
                    let sig_ctx = if ts_ctx {
                        if chroma {
                            16
                        } else {
                            42
                        }
                    } else if log2 == 2 {
                        CTX_IDX_MAP[(yc << 2) + xc] as usize
                    } else if xc + yc == 0 {
                        0
                    } else {
                        let mut s = match prev_csbf {
                            0 => {
                                if xp + yp == 0 {
                                    2
                                } else if xp + yp < 3 {
                                    1
                                } else {
                                    0
                                }
                            }
                            1 => {
                                if yp == 0 {
                                    2
                                } else if yp == 1 {
                                    1
                                } else {
                                    0
                                }
                            }
                            2 => {
                                if xp == 0 {
                                    2
                                } else if xp == 1 {
                                    1
                                } else {
                                    0
                                }
                            }
                            _ => 2,
                        };
                        if !chroma {
                            if xs + ys > 0 {
                                s += 3;
                            }
                            s += if log2 == 3 {
                                if scan_idx == 0 {
                                    9
                                } else {
                                    15
                                }
                            } else {
                                21
                            };
                        } else {
                            s += if log2 == 3 { 9 } else { 12 };
                        }
                        s
                    };
                    let v = self.e.decision(SIG + sig_ctx + if chroma { 27 } else { 0 }) == 1;
                    if v {
                        infer_dc = false;
                    }
                    v
                } else {
                    // the DC of a coded sub-block with nothing else significant
                    true
                };
                if s {
                    sig[pu] = true;
                    list[nsig] = pu as u8;
                    nsig += 1;
                }
                p -= 1;
            }
            if nsig == 0 {
                continue;
            }
            // greater1, greater2
            let mut ctx_set = if i == 0 || chroma { 0 } else { 2 };
            if !first_sb && g1_prev == 0 {
                ctx_set += 1;
            }
            first_sb = false;
            let mut g1 = 1i32;
            let mut abs = [1i32; 16];
            let mut g1_flags = [false; 16];
            let mut last_g1: isize = -1;
            let mut escape = false;
            for k in 0..nsig {
                if k < 8 {
                    let inc = ctx_set * 4 + g1.min(3) as usize + if chroma { 16 } else { 0 };
                    let f = self.e.decision(GT1 + inc) == 1;
                    g1_flags[k] = f;
                    if f {
                        abs[k] = 2;
                        g1 = 0;
                        if last_g1 == -1 {
                            last_g1 = k as isize;
                        } else {
                            escape = true;
                        }
                    } else if g1 > 0 {
                        g1 += 1;
                    }
                } else {
                    escape = true;
                }
            }
            g1_prev = g1;
            if last_g1 != -1 {
                let f = self.e.decision(GT2 + ctx_set + if chroma { 4 } else { 0 }) == 1;
                if f {
                    abs[last_g1 as usize] = 3;
                    escape = true;
                }
            }
            let first_pos = list[nsig - 1] as usize;
            let last_pos_sb = list[0] as usize;
            let sign_hidden = sign_hiding_allowed && last_pos_sb - first_pos > 3;
            if align && escape {
                self.e.align_bypass();
            }
            let mut signs = [false; 16];
            for (k, s) in signs.iter_mut().enumerate().take(nsig) {
                if !(sign_hidden && k == nsig - 1) {
                    *s = self.e.bypass() == 1;
                }
            }
            // coeff_abs_level_remaining
            let mut sum = 0i64;
            let mut c_last_abs = 0i64;
            let mut c_last_rice = if persistent { (self.stat[sb_type] / 4) as u32 } else { 0 };
            let mut first_rem = true;
            for k in 0..nsig {
                let base = abs[k];
                // numSigCoeff counts the coefficients before this one: k itself
                let threshold = if k < 8 {
                    if k as isize == last_g1 {
                        3
                    } else {
                        2
                    }
                } else {
                    1
                };
                let mut level = base as i64;
                if base == threshold {
                    let rice = if first_rem {
                        c_last_rice
                    } else {
                        let r = c_last_rice + (c_last_abs > 3 * (1i64 << c_last_rice)) as u32;
                        if persistent {
                            r
                        } else {
                            r.min(4)
                        }
                    };
                    let rem = remaining(&mut self.e, rice, ext, log2_range)?;
                    if first_rem && persistent {
                        let s = &mut self.stat[sb_type];
                        if rem >= (3i64 << (*s / 4)) {
                            *s = s.saturating_add(1);
                        } else if 2 * rem < (1i64 << (*s / 4)) && *s > 0 {
                            *s -= 1;
                        }
                    }
                    first_rem = false;
                    c_last_rice = rice;
                    level = base as i64 + rem;
                    c_last_abs = level;
                }
                let pos = list[k] as usize;
                let (xp, yp) = (pos_scan[pos].0 as usize, pos_scan[pos].1 as usize);
                let (xc, yc) = ((xs << 2) + xp, (ys << 2) + yp);
                let mut v = if signs[k] { -level } else { level };
                sum += level;
                if sign_hidden && k == nsig - 1 && sum % 2 == 1 {
                    v = -v;
                }
                let lim = if ext { 1i64 << log2_range } else { 32768 };
                if v < -lim || v >= lim {
                    return Err(bad("hevc: a coefficient level out of range"));
                }
                coef[yc * n + xc] = v as i32;
                max_x = max_x.max(xc);
                max_y = max_y.max(yc);
            }
        }
        if self.e.overrun() {
            return Err(bad("hevc: residual data cut short"));
        }
        // 8.6.2
        let rdpcm = if (ts || bypass) && sps.implicit_rdpcm && (mode == 10 || mode == 26) { Some(mode == 26) } else { None };
        let qp = self.qp_prime(c);
        let blk = Block { sps: &self.sps, factors: self.factors.as_ref(), c_idx: c, n, qp, intra: true, transform_skip: ts, bypass, rdpcm };
        blk.residual(&mut self.coef, max_x, max_y);
        Ok(())
    }

}

/// coeff_abs_level_remaining (9.3.3.11): prefix TR with cMax 4 << rice, then EGk (or the
/// limited EGk of extended precision, 9.3.3.4).
fn remaining(e: &mut Engine, rice: u32, ext: bool, log2_range: u32) -> Result<i64, Error> {
    if rice > 24 {
        return Err(bad("hevc: a Rice parameter out of range"));
    }
    let mut pre = 0;
    while pre < 4 && e.bypass() == 1 {
        pre += 1;
    }
    if pre < 4 {
        return Ok(((pre as i64) << rice) + read_bits(e, rice));
    }
    let k = rice + 1;
    let base = 4i64 << rice;
    if ext {
        let max_pre = 28 - log2_range;
        let mut pl = 0;
        while pl < max_pre && e.bypass() == 1 {
            pl += 1;
        }
        let esc = if pl == max_pre { log2_range } else { pl + k };
        let v = (((1i64 << pl) - 1) << k) + read_bits(e, esc);
        return Ok(base + v);
    }
    let mut kk = k;
    let mut v = 0i64;
    while e.bypass() == 1 {
        v += 1i64 << kk;
        kk += 1;
        if kk > 32 {
            return Err(bad("hevc: coeff_abs_level_remaining too long"));
        }
    }
    v += read_bits(e, kk);
    Ok(base + v)
}

fn read_bits(e: &mut Engine, n: u32) -> i64 {
    let mut v = 0i64;
    for _ in 0..n {
        v = (v << 1) | e.bypass() as i64;
    }
    v
}

