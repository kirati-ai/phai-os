//! Decoding a frame's tiles (spec 6.4, 8.4-8.6): partitions, each block's mode info, its motion
//! vectors, its residual, and its prediction and reconstruction into the frame.

use super::bits::BoolDecoder;
use super::header::*;
use super::inter::{self, Pos, RefPlane, Scratch};
use super::intra::{self, Edge};
use super::probs::{self, Counts, FrameContext};
use super::quant;
use super::scan::*;
use super::transform;
use super::Error;

// ---- block sizes (spec 10.4 tables) ----

pub const BLOCK_4X4: usize = 0;
pub const BLOCK_8X8: usize = 3;
pub const BLOCK_64X64: usize = 12;
pub const NUM_4X4_W: [usize; 13] = [1, 1, 2, 2, 2, 4, 4, 4, 8, 8, 8, 16, 16];
pub const NUM_4X4_H: [usize; 13] = [1, 2, 1, 2, 4, 2, 4, 8, 4, 8, 16, 8, 16];
pub const NUM_8X8_W: [usize; 13] = [1, 1, 1, 1, 1, 2, 2, 2, 4, 4, 4, 8, 8];
pub const NUM_8X8_H: [usize; 13] = [1, 1, 1, 1, 2, 1, 2, 4, 2, 4, 8, 4, 8];
const MI_WIDTH_LOG2: [usize; 13] = [0, 0, 0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3];
const B_WIDTH_LOG2: [u32; 13] = [0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 4, 4];
const B_HEIGHT_LOG2: [u32; 13] = [0, 1, 0, 1, 2, 1, 2, 3, 2, 3, 4, 3, 4];
const SIZE_GROUP: [usize; 13] = [0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3];
pub const MAX_TX: [u8; 13] = [0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3];
const TX_MODE_TO_BIGGEST: [u8; 5] = [0, 1, 2, 3, 3];
const PARTITION_NONE: usize = 0;
const PARTITION_HORZ: usize = 1;
const PARTITION_VERT: usize = 2;
const PARTITION_SPLIT: usize = 3;
/// subsize_lookup by partition for the square sizes 8x8..64x64 (index (bsize - 3) / 3).
const SUBSIZE: [[usize; 4]; 4] = [[3, 2, 1, 0], [6, 5, 4, 3], [9, 8, 7, 6], [12, 11, 10, 9]];

// modes
pub const NEARESTMV: u8 = 10;
pub const NEARMV: u8 = 11;
pub const ZEROMV: u8 = 12;
pub const NEWMV: u8 = 13;
/// mode2txfm_map (spec 10.5): the transform type an intra mode's residual uses.
const MODE2TXFM: [u8; 14] = [0, 1, 2, 0, 3, 1, 2, 2, 1, 3, 0, 0, 0, 0];
/// The tokens' energy classes for the context of the next ones (spec 9.3... energy_class).
const ENERGY: [u8; 11] = [0, 1, 2, 3, 3, 4, 4, 5, 5, 5, 5];
const COEFBAND_4X4: [u8; 16] = [0, 1, 1, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 5, 5, 5];
const CAT_PROBS: [&[u8]; 5] = [&[159], &[165, 145], &[173, 148, 140], &[176, 155, 140, 135], &[180, 157, 141, 134, 130]];
const CAT_BASE: [i32; 6] = [5, 7, 11, 19, 35, 67];
const CAT6_PROBS: [u8; 18] = [255, 255, 255, 255, 254, 254, 254, 252, 249, 243, 230, 196, 177, 153, 140, 133, 130, 129];
/// mode_2_counter and counter_to_context (spec 6.4.x, find_mv_refs): the inter mode context from
/// the first two neighbours' modes.
const MODE_2_COUNTER: [u8; 14] = [9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 0, 0, 3, 1];
const COUNTER_TO_CONTEXT: [u8; 19] = [2, 3, 4, 1, 3, 9, 0, 9, 9, 5, 5, 9, 5, 9, 9, 9, 9, 9, 6];
/// mv_ref_blocks (spec 10.5): the neighbours searched for motion vectors, as (row, col).
const MV_REF_BLOCKS: [[(i32, i32); 8]; 13] = [
    [(-1, 0), (0, -1), (-1, -1), (-2, 0), (0, -2), (-2, -1), (-1, -2), (-2, -2)],
    [(-1, 0), (0, -1), (-1, -1), (-2, 0), (0, -2), (-2, -1), (-1, -2), (-2, -2)],
    [(-1, 0), (0, -1), (-1, -1), (-2, 0), (0, -2), (-2, -1), (-1, -2), (-2, -2)],
    [(-1, 0), (0, -1), (-1, -1), (-2, 0), (0, -2), (-2, -1), (-1, -2), (-2, -2)],
    [(0, -1), (-1, 0), (1, -1), (-1, -1), (0, -2), (-2, 0), (-2, -1), (-1, -2)],
    [(-1, 0), (0, -1), (-1, 1), (-1, -1), (-2, 0), (0, -2), (-1, -2), (-2, -1)],
    [(-1, 0), (0, -1), (-1, 1), (1, -1), (-1, -1), (-3, 0), (0, -3), (-3, -3)],
    [(0, -1), (-1, 0), (2, -1), (-1, -1), (-1, 1), (0, -3), (-3, 0), (-3, -3)],
    [(-1, 0), (0, -1), (-1, 2), (-1, -1), (1, -1), (-3, 0), (0, -3), (-3, -3)],
    [(-1, 1), (1, -1), (-1, 2), (2, -1), (-1, -1), (-3, 0), (0, -3), (-3, -3)],
    [(0, -1), (-1, 0), (4, -1), (-1, 2), (-1, -1), (0, -3), (-3, 0), (2, -1)],
    [(-1, 0), (0, -1), (-1, 4), (2, -1), (-1, -1), (-3, 0), (0, -3), (-1, 2)],
    [(-1, 3), (3, -1), (-1, 4), (4, -1), (-1, -1), (-1, 0), (0, -1), (-1, 6)],
];
/// idx_n_column_to_subblock: which sub-block of a sub-8x8 neighbour gives the motion vector.
const IDX_N_COLUMN_TO_SUBBLOCK: [[usize; 2]; 4] = [[1, 2], [1, 3], [3, 2], [3, 3]];
/// MV_BORDER: candidates may point at most 16 samples past the frame (1/8 units).
const MV_BORDER: i32 = 16 << 3;
const COMPANDED_MVREF_THRESH: i32 = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mv {
    pub row: i16,
    pub col: i16,
}

/// What is kept of each 8x8 position of a frame (spec: the arrays saved per mi position).
#[derive(Clone, Copy, Debug)]
pub struct MiInfo {
    pub sb_type: u8,
    pub row0: u16,
    pub col0: u16,
    pub y_mode: u8,
    pub sub_modes: [u8; 4],
    pub uv_mode: u8,
    pub ref_frame: [i8; 2],
    /// [sub-block][list]; blocks of 8x8 and more have all four alike.
    pub mv: [[Mv; 2]; 4],
    pub interp_filter: u8,
    pub skip: bool,
    pub tx_size: u8,
    pub segment_id: u8,
    pub seg_id_predicted: bool,
    pub is_inter: bool,
    pub level: u8,
}

impl Default for MiInfo {
    fn default() -> Self {
        MiInfo { sb_type: 0, row0: 0, col0: 0, y_mode: 0, sub_modes: [0; 4], uv_mode: 0, ref_frame: [INTRA_FRAME, NONE_FRAME], mv: [[Mv::default(); 2]; 4], interp_filter: 3, skip: false, tx_size: 0, segment_id: 0, seg_id_predicted: false, is_inter: false, level: 0 }
    }
}

/// The motion vectors kept of a frame for the next (spec PrevMvs / PrevRefFrames).
#[derive(Clone, Copy, Debug, Default)]
pub struct PrevMv {
    pub ref_frame: [i8; 2],
    pub mv: [Mv; 2],
}

/// A plane of samples. `stride` covers the frame rounded up to 64 luma samples, so whole blocks
/// can be written past the visible edge; `width` and `height` are the real size.
#[derive(Clone, Debug, Default)]
pub struct Plane {
    pub data: Vec<u16>,
    pub stride: usize,
    pub width: usize,
    pub height: usize,
}

#[derive(Clone, Debug, Default)]
pub struct FrameBuf {
    pub planes: [Plane; 3],
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub ss_x: bool,
    pub ss_y: bool,
}

impl FrameBuf {
    pub fn new(width: u32, height: u32, bit_depth: u8, ss_x: bool, ss_y: bool) -> FrameBuf {
        let aw = (width as usize).div_ceil(64) * 64;
        let ah = (height as usize).div_ceil(64) * 64;
        let mk = |sx: bool, sy: bool, w: u32, h: u32| {
            let pw = aw >> sx as u32;
            let ph = ah >> sy as u32;
            Plane { data: vec![0; pw * ph], stride: pw, width: ((w + sx as u32) >> sx as u32) as usize, height: ((h + sy as u32) >> sy as u32) as usize }
        };
        FrameBuf { planes: [mk(false, false, width, height), mk(ss_x, ss_y, width, height), mk(ss_x, ss_y, width, height)], width, height, bit_depth, ss_x, ss_y }
    }
}

/// Where a decoder writes: rows of the frame's mode info, segment map (empty: none) and
/// samples, each from the decoder's first column on.
pub struct Out<'a> {
    pub mi: Vec<&'a mut [MiInfo]>,
    pub cur_seg: Vec<&'a mut [u8]>,
    pub planes: [Vec<&'a mut [u16]>; 3],
}

/// A test's way to make a tile panic: the frame's mi columns << 32 | the tile's first mi column
/// (a frame width no other test uses keeps it to that test).
#[cfg(test)]
pub static PANIC_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

/// The error of a tile column stopped because another failed.
pub const STOPPED: Error = Error::Bad("another tile column of the frame failed");

/// A tile's extent in mi units.
#[derive(Clone, Copy, Debug)]
pub struct Tile {
    pub row_start: usize,
    pub row_end: usize,
    pub col_start: usize,
    pub col_end: usize,
}

/// The scale of a reference against the frame (spec 8.5.2.3).
#[derive(Clone, Copy, Debug)]
pub struct Scale {
    pub x_fp: i64,
    pub y_fp: i64,
    pub x_step: i64,
    pub y_step: i64,
    pub scaled: bool,
}

impl Scale {
    pub fn new(ref_w: u32, ref_h: u32, w: u32, h: u32) -> Scale {
        let x_fp = ((ref_w as i64) << 14) / w.max(1) as i64;
        let y_fp = ((ref_h as i64) << 14) / h.max(1) as i64;
        Scale { x_fp, y_fp, x_step: (16 * x_fp) >> 14, y_step: (16 * y_fp) >> 14, scaled: x_fp != 1 << 14 || y_fp != 1 << 14 }
    }
    fn sx(&self, v: i64) -> i64 {
        (v * self.x_fp) >> 14
    }
    fn sy(&self, v: i64) -> i64 {
        (v * self.y_fp) >> 14
    }
}

/// Everything one frame's decoding uses.
pub struct FrameDecoder<'a> {
    pub h: &'a Header,
    pub fc: &'a FrameContext,
    pub seg: &'a Segmentation,
    pub lf: &'a LoopFilter,
    pub counts: Counts,
    pub mi_rows: usize,
    pub mi_cols: usize,
    /// The mi columns this decoder writes, `mi_c0..mi_c0 + mi_w`: the whole frame on one thread,
    /// or a group of whole tile columns when the columns are decoded on threads of their own
    /// (spec 6.4: tiles of different columns share nothing but the above row of their own
    /// columns, so a group needs nobody else's samples, modes or contexts).
    pub mi_c0: usize,
    pub mi_w: usize,
    /// Mode info of the columns: `mi_rows` rows, each the frame's row from column `mi_c0` on.
    mi: Vec<&'a mut [MiInfo]>,
    pub prev_mvs: Option<&'a [PrevMv]>,
    pub prev_seg: &'a [u8],
    /// The segment map read this frame, rows as `mi` (none when the frame sends no map).
    cur_seg: Vec<&'a mut [u8]>,
    /// The samples of the columns: each plane's rows from luma sample `mi_c0 * 8` (>> ss_x) on,
    /// as wide as the columns rounded up to 64 luma samples. The rows of the frame being
    /// decoded: every thread writes its own columns of them.
    planes: [Vec<&'a mut [u16]>; 3],
    /// LAST, GOLDEN, ALTREF.
    pub refs: [Option<&'a FrameBuf>; 3],
    pub scales: [Scale; 3],
    /// Whether each reference may be scaled to this frame (spec 7.2's limits).
    pub ref_ok: [bool; 3],
    above_nonzero: [Vec<u8>; 3],
    left_nonzero: [[u8; 16]; 3],
    above_partition: Vec<u8>,
    left_partition: [u8; 8],
    tile: Tile,
    /// Dequantizers by segment: [y dc, y ac, uv dc, uv ac].
    dq: [[i32; 4]; 8],
    /// Loop filter levels by segment, reference and mode kind.
    lvl: [[[u8; 2]; 4]; 8],
    coef: Vec<i32>,
    token_cache: [u8; 1024],
    scratch: Scratch,
    /// The bit depth (the second prediction of a compound block is averaged into the first in
    /// place, so no block buffer is kept).
    bd_bits: u8,
}

/// The neighbour of a block, if inside (spec: AvailU / AvailL).
#[derive(Clone, Copy)]
struct Nb {
    above: Option<MiInfo>,
    left: Option<MiInfo>,
}

impl<'a> FrameDecoder<'a> {
    /// A decoder for the mi columns `cols` (their start a multiple of 8, their end one too or
    /// the frame's last column), writing into `out`'s rows of them: `out.mi` and `out.cur_seg`
    /// have a row for each mi row, `out.planes` one for each sample row, each from the columns'
    /// first on.
    #[allow(clippy::too_many_arguments)]
    pub fn new(h: &'a Header, fc: &'a FrameContext, seg: &'a Segmentation, lf: &'a LoopFilter, prev_mvs: Option<&'a [PrevMv]>, prev_seg: &'a [u8], refs: [Option<&'a FrameBuf>; 3], cols: std::ops::Range<usize>, out: Out<'a>) -> Self {
        let mi_rows = h.mi_rows();
        let mi_cols = h.mi_cols();
        let mi_c0 = cols.start.min(mi_cols);
        let mi_w = cols.end.min(mi_cols).saturating_sub(mi_c0);
        let aligned_cols = mi_cols.div_ceil(8) * 8;
        let mut scales = [Scale::new(1, 1, 1, 1); 3];
        let mut ref_ok = [false; 3];
        for i in 0..3 {
            if let Some(r) = refs[i] {
                scales[i] = Scale::new(r.width, r.height, h.width, h.height);
                ref_ok[i] = scalable(r.width, r.height, h.width, h.height);
            }
        }
        let bd = h.bit_depth;
        let mut dq = [[0i32; 4]; 8];
        for (s, d) in dq.iter_mut().enumerate() {
            let q = seg_qindex(seg, s, h.base_q_idx);
            *d = [quant::dc_q(bd, q, h.delta_q_y_dc), quant::ac_q(bd, q, 0), quant::dc_q(bd, q, h.delta_q_uv_dc), quant::ac_q(bd, q, h.delta_q_uv_ac)];
        }
        let mut lvl = [[[0u8; 2]; 4]; 8];
        let base = lf.level as i32;
        let scale = 1 << (base >> 5);
        for (s, l) in lvl.iter_mut().enumerate() {
            let mut lvl_seg = base;
            if seg.active(s, SEG_LVL_ALT_L) {
                let d = seg.data(s, SEG_LVL_ALT_L);
                lvl_seg = (if seg.abs_delta { d } else { base + d }).clamp(0, 63);
            }
            if !lf.delta_enabled {
                *l = [[lvl_seg as u8; 2]; 4];
            } else {
                let intra = (lvl_seg + lf.ref_deltas[0] as i32 * scale).clamp(0, 63) as u8;
                l[0] = [intra; 2];
                for rf in 1..4 {
                    for m in 0..2 {
                        l[rf][m] = (lvl_seg + lf.ref_deltas[rf] as i32 * scale + lf.mode_deltas[m] as i32 * scale).clamp(0, 63) as u8;
                    }
                }
            }
        }
        let cols4 = aligned_cols * 2 + 16;
        FrameDecoder {
            h,
            fc,
            seg,
            lf,
            counts: Counts::default(),
            mi_rows,
            mi_cols,
            mi_c0,
            mi_w,
            mi: out.mi,
            prev_mvs,
            prev_seg,
            cur_seg: out.cur_seg,
            planes: out.planes,
            refs,
            scales,
            ref_ok,
            above_nonzero: [vec![0; cols4], vec![0; cols4], vec![0; cols4]],
            left_nonzero: [[0; 16]; 3],
            above_partition: vec![0; aligned_cols + 8],
            left_partition: [0; 8],
            tile: Tile { row_start: 0, row_end: 0, col_start: 0, col_end: 0 },
            dq,
            lvl,
            coef: vec![0; 1024],
            token_cache: [0; 1024],
            scratch: Scratch::default(),
            bd_bits: bd,
        }
    }

    /// Decodes one tile from its bytes. `stop`, when set by another thread (whose tiles failed),
    /// ends the work at the next superblock row: the frame is lost anyway.
    pub fn decode_tile(&mut self, data: &[u8], tile: Tile, stop: Option<&std::sync::atomic::AtomicBool>) -> Result<(), Error> {
        if tile.col_start < self.mi_c0 || tile.col_end > self.mi_c0 + self.mi_w || tile.col_start > tile.col_end || self.mi.len() < tile.row_end.min(self.mi_rows) || self.mi.iter().any(|r| r.len() < self.mi_w) {
            return Err(Error::Bad("a tile outside the columns being decoded"));
        }
        if self.seg.enabled && self.seg.update_map && (self.cur_seg.len() < self.mi_rows || self.cur_seg.iter().any(|r| r.len() < self.mi_w)) {
            return Err(Error::Bad("no segment map to write the tile's into"));
        }
        #[cfg(test)]
        if PANIC_AT.load(std::sync::atomic::Ordering::Relaxed) == ((self.mi_cols as u64) << 32 | tile.col_start as u64) {
            panic!("a panic asked for by a test, in the tile column at {}", tile.col_start);
        }
        let mut bd = BoolDecoder::new(data).ok_or(Error::Bad("a tile's marker bit is set"))?;
        self.tile = tile;
        for r in (tile.row_start..tile.row_end).step_by(8) {
            if stop.is_some_and(|s| s.load(std::sync::atomic::Ordering::Relaxed)) {
                return Err(STOPPED);
            }
            self.left_nonzero = [[0; 16]; 3];
            self.left_partition = [0; 8];
            for c in (tile.col_start..tile.col_end).step_by(8) {
                self.partition(&mut bd, r, c, BLOCK_64X64)?;
            }
        }
        if bd.past_end() {
            return Err(Error::Bad("a tile ends before its blocks do"));
        }
        Ok(())
    }

    fn partition(&mut self, bd: &mut BoolDecoder, r: usize, c: usize, bsize: usize) -> Result<(), Error> {
        if r >= self.mi_rows || c >= self.mi_cols {
            return Ok(());
        }
        let n8 = NUM_8X8_W[bsize];
        let half = n8 >> 1;
        let has_rows = r + half < self.mi_rows;
        let has_cols = c + half < self.mi_cols;
        let bsl = MI_WIDTH_LOG2[bsize];
        let boff = 3 - bsl;
        let above = (self.above_partition[c] >> boff) & 1;
        let left = (self.left_partition[r & 7] >> boff) & 1;
        let ctx = bsl * 4 + (left as usize) * 2 + above as usize;
        let probs = if self.h.is_intra() { &probs::KF_PARTITION[ctx] } else { &self.fc.partition[ctx] };
        let p = if has_rows && has_cols {
            bd.tree(&probs::PARTITION_TREE, probs)
        } else if has_cols {
            if bd.read(probs[1]) { PARTITION_SPLIT } else { PARTITION_HORZ }
        } else if has_rows {
            if bd.read(probs[2]) { PARTITION_SPLIT } else { PARTITION_VERT }
        } else {
            PARTITION_SPLIT
        };
        self.counts.partition[ctx][p] += 1;
        let sub = SUBSIZE[(bsize - 3) / 3][p];
        if sub < BLOCK_8X8 || p == PARTITION_NONE {
            self.block(bd, r, c, sub)?;
        } else if p == PARTITION_HORZ {
            self.block(bd, r, c, sub)?;
            if has_rows {
                self.block(bd, r + half, c, sub)?;
            }
        } else if p == PARTITION_VERT {
            self.block(bd, r, c, sub)?;
            if has_cols {
                self.block(bd, r, c + half, sub)?;
            }
        } else {
            self.partition(bd, r, c, sub)?;
            self.partition(bd, r, c + half, sub)?;
            self.partition(bd, r + half, c, sub)?;
            self.partition(bd, r + half, c + half, sub)?;
        }
        if bsize == BLOCK_8X8 || p != PARTITION_SPLIT {
            let a = 15u8 >> B_WIDTH_LOG2[sub];
            let l = 15u8 >> B_HEIGHT_LOG2[sub];
            for i in 0..n8 {
                self.above_partition[c + i] = a;
                self.left_partition[(r + i) & 7] = l;
            }
        }
        Ok(())
    }

    /// The mode info at mi (r, c) (c inside this decoder's columns).
    #[inline(always)]
    fn mi_at(&self, r: usize, c: usize) -> &MiInfo {
        &self.mi[r][c - self.mi_c0]
    }

    fn nb(&self, r: usize, c: usize) -> Nb {
        Nb {
            above: if r > 0 { Some(*self.mi_at(r - 1, c)) } else { None },
            left: if c > self.tile.col_start { Some(*self.mi_at(r, c - 1)) } else { None },
        }
    }

    fn block(&mut self, bd: &mut BoolDecoder, r: usize, c: usize, bsize: usize) -> Result<(), Error> {
        // 4:2:2 and 4:4:0 have no chroma block four times as long as it is wide
        if bsize >= BLOCK_8X8 && self.h.ss_x != self.h.ss_y {
            let wl = B_WIDTH_LOG2[bsize] as i32 - self.h.ss_x as i32;
            let hl = B_HEIGHT_LOG2[bsize] as i32 - self.h.ss_y as i32;
            if (wl - hl).abs() > 1 {
                return Err(Error::Bad("a block size this chroma format cannot have"));
            }
        }
        let nb = self.nb(r, c);
        let mut mi = MiInfo { sb_type: bsize as u8, row0: r as u16, col0: c as u16, ..MiInfo::default() };
        if self.h.is_intra() {
            self.intra_frame_mode_info(bd, bsize, &nb, &mut mi);
        } else {
            self.inter_frame_mode_info(bd, r, c, bsize, &nb, &mut mi)?;
        }
        let x_mis = NUM_8X8_W[bsize].min(self.mi_cols - c);
        let y_mis = NUM_8X8_H[bsize].min(self.mi_rows - r);
        if self.seg.enabled && self.seg.update_map {
            // the map read this frame; without an update the previous map stays as it was (spec 8.1, 3)
            for y in 0..y_mis {
                let x = c - self.mi_c0;
                self.cur_seg[r + y][x..x + x_mis].fill(mi.segment_id);
            }
        }
        let eobtotal = self.reconstruct(bd, r, c, bsize, &mi, nb.left.is_some())?;
        if mi.is_inter && bsize >= BLOCK_8X8 && eobtotal == 0 {
            // an inter block with nothing coded is skipped for the loop filter and for the
            // contexts of the blocks after it
            mi.skip = true;
        }
        let mode_kind = if mi.is_inter { (mi.y_mode != ZEROMV) as usize } else { 0 };
        let rf = mi.ref_frame[0].max(0) as usize;
        mi.level = self.lvl[mi.segment_id as usize & 7][rf & 3][mode_kind];
        for y in 0..y_mis {
            let x = c - self.mi_c0;
            self.mi[r + y][x..x + x_mis].fill(mi);
        }
        if bd.past_end() {
            return Err(Error::Bad("a tile ends before its blocks do"));
        }
        Ok(())
    }

    // ---- mode info (spec 6.4.5-6.4.20) ----

    fn read_skip(&mut self, bd: &mut BoolDecoder, nb: &Nb, seg_id: usize) -> bool {
        if self.seg.active(seg_id, SEG_LVL_SKIP) {
            return true;
        }
        let ctx = nb.above.map_or(0, |m| m.skip as usize) + nb.left.map_or(0, |m| m.skip as usize);
        let s = bd.read(self.fc.skip[ctx]);
        self.counts.skip[ctx][s as usize] += 1;
        s
    }

    fn read_tx_size(&mut self, bd: &mut BoolDecoder, nb: &Nb, bsize: usize, allow_select: bool) -> u8 {
        let max_tx = MAX_TX[bsize];
        if allow_select && self.h.tx_mode == TX_MODE_SELECT && bsize >= BLOCK_8X8 {
            // get_tx_size_context: a skipped neighbour counts as the largest size
            let above = nb.above.map(|m| if m.skip { max_tx } else { m.tx_size });
            let left = nb.left.map(|m| if m.skip { max_tx } else { m.tx_size });
            let (a, l) = match (above, left) {
                (Some(a), Some(l)) => (a, l),
                (Some(a), None) => (a, a),
                (None, Some(l)) => (l, l),
                (None, None) => (max_tx, max_tx),
            };
            let ctx = ((a + l) > max_tx) as usize;
            let mut tx = bd.read(match max_tx {
                1 => self.fc.tx8[ctx][0],
                2 => self.fc.tx16[ctx][0],
                _ => self.fc.tx32[ctx][0],
            }) as u8;
            if tx != 0 && max_tx >= 2 {
                tx += bd.read(if max_tx == 2 { self.fc.tx16[ctx][1] } else { self.fc.tx32[ctx][1] }) as u8;
                if tx != 1 && max_tx >= 3 {
                    tx += bd.read(self.fc.tx32[ctx][2]) as u8;
                }
            }
            match max_tx {
                1 => self.counts.tx8[ctx][tx as usize] += 1,
                2 => self.counts.tx16[ctx][tx as usize] += 1,
                _ => self.counts.tx32[ctx][tx as usize] += 1,
            }
            tx
        } else {
            max_tx.min(TX_MODE_TO_BIGGEST[(self.h.tx_mode as usize).min(4)])
        }
    }

    fn intra_frame_mode_info(&mut self, bd: &mut BoolDecoder, bsize: usize, nb: &Nb, mi: &mut MiInfo) {
        // intra_segment_id
        mi.segment_id = if self.seg.enabled && self.seg.update_map { bd.tree(&probs::SEGMENT_TREE, &self.seg.tree_probs) as u8 } else { 0 };
        mi.skip = self.read_skip(bd, nb, mi.segment_id as usize);
        mi.tx_size = self.read_tx_size(bd, nb, bsize, true);
        mi.ref_frame = [INTRA_FRAME, NONE_FRAME];
        mi.is_inter = false;
        // a neighbour's mode at a 4x4 place; DC for none or an inter block
        let sub = |m: Option<MiInfo>, i: usize| m.filter(|m| !m.is_inter).map_or(intra::DC_PRED, |m| m.sub_modes[i].min(intra::TM_PRED));
        if bsize >= BLOCK_8X8 {
            let a = sub(nb.above, 2);
            let l = sub(nb.left, 1);
            let mode = bd.tree(&probs::INTRA_MODE_TREE, &probs::KF_Y_MODE[a as usize][l as usize]) as u8;
            mi.y_mode = mode;
            mi.sub_modes = [mode; 4];
        } else {
            let w4 = NUM_4X4_W[bsize];
            let h4 = NUM_4X4_H[bsize];
            let mut mode = 0;
            for idy in (0..2).step_by(h4) {
                for idx in (0..2).step_by(w4) {
                    let b = idy * 2 + idx;
                    let a = if b < 2 { sub(nb.above, b + 2) } else { mi.sub_modes[b - 2] };
                    let l = if b & 1 == 0 { sub(nb.left, b + 1) } else { mi.sub_modes[b - 1] };
                    mode = bd.tree(&probs::INTRA_MODE_TREE, &probs::KF_Y_MODE[a as usize][l as usize]) as u8;
                    for y in 0..h4 {
                        for x in 0..w4 {
                            mi.sub_modes[(idy + y) * 2 + idx + x] = mode;
                        }
                    }
                }
            }
            mi.y_mode = mode;
        }
        mi.uv_mode = bd.tree(&probs::INTRA_MODE_TREE, &probs::KF_UV_MODE[mi.y_mode as usize]) as u8;
    }

    fn inter_frame_mode_info(&mut self, bd: &mut BoolDecoder, r: usize, c: usize, bsize: usize, nb: &Nb, mi: &mut MiInfo) -> Result<(), Error> {
        // inter_segment_id
        if self.seg.enabled {
            let predicted = self.predicted_segment_id(r, c, bsize);
            if self.seg.update_map {
                if self.seg.temporal_update {
                    let ctx = nb.above.map_or(0, |m| m.seg_id_predicted as usize) + nb.left.map_or(0, |m| m.seg_id_predicted as usize);
                    mi.seg_id_predicted = bd.read(self.seg.pred_probs[ctx]);
                    mi.segment_id = if mi.seg_id_predicted { predicted } else { bd.tree(&probs::SEGMENT_TREE, &self.seg.tree_probs) as u8 };
                } else {
                    mi.segment_id = bd.tree(&probs::SEGMENT_TREE, &self.seg.tree_probs) as u8;
                }
            } else {
                mi.segment_id = predicted;
            }
        }
        let seg_id = mi.segment_id as usize;
        mi.skip = self.read_skip(bd, nb, seg_id);
        // read_is_inter
        mi.is_inter = if self.seg.active(seg_id, SEG_LVL_REF_FRAME) {
            self.seg.data(seg_id, SEG_LVL_REF_FRAME) != INTRA_FRAME as i32
        } else {
            let ctx = match (nb.above, nb.left) {
                (Some(a), Some(l)) => {
                    let (ai, li) = (!a.is_inter, !l.is_inter);
                    if ai && li {
                        3
                    } else {
                        (ai || li) as usize
                    }
                }
                (Some(e), None) | (None, Some(e)) => 2 * (!e.is_inter) as usize,
                (None, None) => 0,
            };
            let v = bd.read(self.fc.is_inter[ctx]);
            self.counts.is_inter[ctx][v as usize] += 1;
            v
        };
        mi.tx_size = self.read_tx_size(bd, nb, bsize, !mi.is_inter || !mi.skip);
        if mi.is_inter {
            self.inter_block_mode_info(bd, r, c, bsize, nb, mi)
        } else {
            self.intra_block_mode_info(bd, bsize, mi);
            Ok(())
        }
    }

    fn predicted_segment_id(&self, r: usize, c: usize, bsize: usize) -> u8 {
        if self.prev_seg.is_empty() {
            return 0;
        }
        let x_mis = NUM_8X8_W[bsize].min(self.mi_cols - c);
        let y_mis = NUM_8X8_H[bsize].min(self.mi_rows - r);
        let mut s = 7u8;
        for y in 0..y_mis {
            for x in 0..x_mis {
                s = s.min(self.prev_seg.get((r + y) * self.mi_cols + c + x).copied().unwrap_or(0));
            }
        }
        s
    }

    fn intra_block_mode_info(&mut self, bd: &mut BoolDecoder, bsize: usize, mi: &mut MiInfo) {
        mi.ref_frame = [INTRA_FRAME, NONE_FRAME];
        mi.interp_filter = 3;
        if bsize >= BLOCK_8X8 {
            let g = SIZE_GROUP[bsize];
            let m = bd.tree(&probs::INTRA_MODE_TREE, &self.fc.y_mode[g]);
            self.counts.y_mode[g][m] += 1;
            mi.y_mode = m as u8;
            mi.sub_modes = [m as u8; 4];
        } else {
            let w4 = NUM_4X4_W[bsize];
            let h4 = NUM_4X4_H[bsize];
            let mut mode = 0;
            for idy in (0..2).step_by(h4) {
                for idx in (0..2).step_by(w4) {
                    let m = bd.tree(&probs::INTRA_MODE_TREE, &self.fc.y_mode[0]);
                    self.counts.y_mode[0][m] += 1;
                    mode = m as u8;
                    for y in 0..h4 {
                        for x in 0..w4 {
                            mi.sub_modes[(idy + y) * 2 + idx + x] = mode;
                        }
                    }
                }
            }
            mi.y_mode = mode;
        }
        let m = bd.tree(&probs::INTRA_MODE_TREE, &self.fc.uv_mode[mi.y_mode as usize]);
        self.counts.uv_mode[mi.y_mode as usize][m] += 1;
        mi.uv_mode = m as u8;
    }
}

/// The quantizer index of a segment (spec 8.6.1 get_qindex).
pub fn seg_qindex(seg: &Segmentation, s: usize, base: i32) -> i32 {
    if seg.active(s, SEG_LVL_ALT_Q) {
        let d = seg.data(s, SEG_LVL_ALT_Q);
        (if seg.abs_delta { d } else { base + d }).clamp(0, 255)
    } else {
        base
    }
}

// ---- scans with their neighbours (spec: the context of each coefficient from two before it) ----

/// A scan and, for each place in it, the two places whose tokens give its context.
pub struct ScanSet {
    pub scan: &'static [u16],
    pub nb: Vec<u16>,
}

/// kind: 0 default (above and left), 1 col (above only), 2 row (left only).
fn make_neighbours(scan: &'static [u16], l: usize, kind: u8) -> ScanSet {
    let n2 = l * l;
    let mut nb = vec![0u16; 2 * (n2 + 1)];
    for n in 1..n2 {
        let rc = scan[n] as usize;
        let (i, j) = (rc / l, rc % l);
        let above = if i > 0 { (rc - l) as u16 } else { 0 };
        let left = if j > 0 { (rc - 1) as u16 } else { 0 };
        let (a, b) = if i > 0 && j > 0 {
            match kind {
                1 => (above, above),
                2 => (left, left),
                _ => (above, left),
            }
        } else if i > 0 {
            (above, above)
        } else {
            (left, left)
        };
        nb[2 * n] = a;
        nb[2 * n + 1] = b;
    }
    ScanSet { scan, nb }
}

/// The scans by transform size and kind (index tx * 3 + kind; 32x32 has only the default one).
pub fn scans() -> &'static [ScanSet] {
    static S: std::sync::OnceLock<Vec<ScanSet>> = std::sync::OnceLock::new();
    S.get_or_init(|| {
        vec![
            make_neighbours(&DEFAULT_SCAN_4X4, 4, 0),
            make_neighbours(&COL_SCAN_4X4, 4, 1),
            make_neighbours(&ROW_SCAN_4X4, 4, 2),
            make_neighbours(&DEFAULT_SCAN_8X8, 8, 0),
            make_neighbours(&COL_SCAN_8X8, 8, 1),
            make_neighbours(&ROW_SCAN_8X8, 8, 2),
            make_neighbours(&DEFAULT_SCAN_16X16, 16, 0),
            make_neighbours(&COL_SCAN_16X16, 16, 1),
            make_neighbours(&ROW_SCAN_16X16, 16, 2),
            make_neighbours(&DEFAULT_SCAN_32X32, 32, 0),
        ]
    })
}

/// Which scan a transform type reads its coefficients in: DCT_ADST the col scan, ADST_DCT the
/// row scan, the rest (and every 32x32) the default.
pub fn scan_for(tx: usize, tx_type: u8) -> &'static ScanSet {
    let s = scans();
    if tx >= 3 {
        return &s[9];
    }
    let kind = match tx_type {
        transform::DCT_ADST => 1,
        transform::ADST_DCT => 2,
        _ => 0,
    };
    &s[tx * 3 + kind]
}

/// coefband_8x8plus (spec 10.2) up to its last change: 5 from position 21 on.
const COEFBAND_8X8: [u8; 21] = [0, 1, 1, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4];

/// The token probabilities past ONE_TOKEN for a context whose third probability is p (spec 9.3:
/// an odd p has its row of the table, an even one the average of the rows on either side).
pub fn pareto_row(p: u8) -> [u8; 8] {
    let p = p.max(1) as usize;
    let x = (p - 1) / 2;
    if p & 1 == 1 {
        probs::PARETO[x]
    } else {
        let (a, b) = (&probs::PARETO[x], &probs::PARETO[(x + 1).min(127)]);
        let mut out = [0u8; 8];
        for i in 0..8 {
            out[i] = ((a[i] as u32 + b[i] as u32) >> 1) as u8;
        }
        out
    }
}

/// The chroma transform size of a block (uv_txsize_lookup): its own, no larger than the chroma
/// block; 4x4 under 8x8.
pub fn uv_tx_size(bsize: usize, tx: u8, ss_x: bool, ss_y: bool) -> u8 {
    if bsize < BLOCK_8X8 {
        return 0;
    }
    let wl = B_WIDTH_LOG2[bsize] as i32 - ss_x as i32;
    let hl = B_HEIGHT_LOG2[bsize] as i32 - ss_y as i32;
    (tx as i32).min(wl.min(hl)).max(0) as u8
}

fn use_mv_hp(mv: Mv) -> bool {
    ((mv.row as i32).abs() >> 3) < COMPANDED_MVREF_THRESH && ((mv.col as i32).abs() >> 3) < COMPANDED_MVREF_THRESH
}

/// lower_mv_precision: without high precision a vector's odd eighth goes toward zero.
fn lower_precision(mv: &mut Mv, allow_hp: bool) {
    if !(allow_hp && use_mv_hp(*mv)) {
        if mv.row & 1 != 0 {
            mv.row += if mv.row > 0 { -1 } else { 1 };
        }
        if mv.col & 1 != 0 {
            mv.col += if mv.col > 0 { -1 } else { 1 };
        }
    }
}

fn clamp_mv(mv: Mv, min_col: i32, max_col: i32, min_row: i32, max_row: i32) -> Mv {
    Mv { row: (mv.row as i32).max(min_row).min(max_row) as i16, col: (mv.col as i32).max(min_col).min(max_col) as i16 }
}

fn neg(mv: Mv) -> Mv {
    Mv { row: mv.row.wrapping_neg(), col: mv.col.wrapping_neg() }
}

fn round_q4(v: i32) -> i32 {
    (if v < 0 { v - 2 } else { v + 2 }) / 4
}

fn round_q2(v: i32) -> i32 {
    (if v < 0 { v - 1 } else { v + 1 }) / 2
}

/// The motion vector of a sub-8x8 block's chroma 4x4 (average_split_mvs): luma's own, or the
/// average of the two or four luma vectors it covers.
fn split_mv(mi: &MiInfo, list: usize, k: usize, ss_x: bool, ss_y: bool) -> Mv {
    let m = |i: usize| mi.mv[i.min(3)][list];
    let avg2 = |a: Mv, b: Mv| Mv { row: round_q2(a.row as i32 + b.row as i32) as i16, col: round_q2(a.col as i32 + b.col as i32) as i16 };
    match (ss_x, ss_y) {
        (false, false) => m(k),
        (false, true) => avg2(m(k), m(k + 2)),
        (true, false) => avg2(m(k), m(k + 1)),
        (true, true) => {
            let r: i32 = (0..4).map(|i| m(i).row as i32).sum();
            let c: i32 = (0..4).map(|i| m(i).col as i32).sum();
            Mv { row: round_q4(r) as i16, col: round_q4(c) as i16 }
        }
    }
}

impl<'a> FrameDecoder<'a> {
    // ---- inter mode info (spec 6.4.16-6.4.20) ----

    fn read_inter_mode(&mut self, bd: &mut BoolDecoder, ctx: usize) -> u8 {
        let m = bd.tree(&probs::INTER_MODE_TREE, &self.fc.inter_mode[ctx]);
        self.counts.inter_mode[ctx][m] += 1;
        NEARESTMV + m as u8
    }

    fn comp_mode_ctx(&self, nb: &Nb) -> usize {
        let fixed = self.h.comp_fixed_ref;
        let second = |m: &MiInfo| m.ref_frame[1] > INTRA_FRAME;
        match (nb.above, nb.left) {
            (Some(a), Some(l)) => {
                if !second(&a) && !second(&l) {
                    ((a.ref_frame[0] == fixed) ^ (l.ref_frame[0] == fixed)) as usize
                } else if !second(&a) {
                    2 + (a.ref_frame[0] == fixed || !a.is_inter) as usize
                } else if !second(&l) {
                    2 + (l.ref_frame[0] == fixed || !l.is_inter) as usize
                } else {
                    4
                }
            }
            (Some(e), None) | (None, Some(e)) => {
                if !second(&e) {
                    (e.ref_frame[0] == fixed) as usize
                } else {
                    3
                }
            }
            (None, None) => 1,
        }
    }

    fn comp_ref_ctx(&self, nb: &Nb) -> usize {
        let fix_idx = self.h.sign_bias[self.h.comp_fixed_ref as usize & 3] as usize;
        let var_idx = 1 - fix_idx;
        let var1 = self.h.comp_var_ref[1];
        let var0 = self.h.comp_var_ref[0];
        let fixed = self.h.comp_fixed_ref;
        let second = |m: &MiInfo| m.ref_frame[1] > INTRA_FRAME;
        match (nb.above, nb.left) {
            (Some(a), Some(l)) => {
                let (ai, li) = (!a.is_inter, !l.is_inter);
                if ai && li {
                    2
                } else if ai || li {
                    let e = if ai { l } else { a };
                    if !second(&e) {
                        1 + 2 * (e.ref_frame[0] != var1) as usize
                    } else {
                        1 + 2 * (e.ref_frame[var_idx] != var1) as usize
                    }
                } else {
                    let l_sg = !second(&l);
                    let a_sg = !second(&a);
                    let vrfa = if a_sg { a.ref_frame[0] } else { a.ref_frame[var_idx] };
                    let vrfl = if l_sg { l.ref_frame[0] } else { l.ref_frame[var_idx] };
                    if vrfa == vrfl && var1 == vrfa {
                        0
                    } else if l_sg && a_sg {
                        if (vrfa == fixed && vrfl == var0) || (vrfl == fixed && vrfa == var0) {
                            4
                        } else if vrfa == vrfl {
                            3
                        } else {
                            1
                        }
                    } else if l_sg || a_sg {
                        let vrfc = if l_sg { vrfa } else { vrfl };
                        let rfs = if a_sg { vrfa } else { vrfl };
                        if vrfc == var1 && rfs != var1 {
                            1
                        } else if rfs == var1 && vrfc != var1 {
                            2
                        } else {
                            4
                        }
                    } else if vrfa == vrfl {
                        4
                    } else {
                        2
                    }
                }
            }
            (Some(e), None) | (None, Some(e)) => {
                if !e.is_inter {
                    2
                } else if second(&e) {
                    4 * (e.ref_frame[var_idx] != var1) as usize
                } else {
                    3 * (e.ref_frame[0] != var1) as usize
                }
            }
            (None, None) => 2,
        }
    }

    fn single_ref_p1_ctx(&self, nb: &Nb) -> usize {
        let second = |m: &MiInfo| m.ref_frame[1] > INTRA_FRAME;
        let has_last = |m: &MiInfo| m.ref_frame[0] == LAST_FRAME || m.ref_frame[1] == LAST_FRAME;
        match (nb.above, nb.left) {
            (Some(a), Some(l)) => {
                let (ai, li) = (!a.is_inter, !l.is_inter);
                if ai && li {
                    2
                } else if ai || li {
                    let e = if ai { l } else { a };
                    if !second(&e) {
                        4 * (e.ref_frame[0] == LAST_FRAME) as usize
                    } else {
                        1 + has_last(&e) as usize
                    }
                } else {
                    let (a2, l2) = (second(&a), second(&l));
                    if a2 && l2 {
                        1 + (has_last(&a) || has_last(&l)) as usize
                    } else if a2 || l2 {
                        let rfs = if !a2 { a.ref_frame[0] } else { l.ref_frame[0] };
                        let crf = if a2 { a } else { l };
                        if rfs == LAST_FRAME {
                            3 + has_last(&crf) as usize
                        } else {
                            has_last(&crf) as usize
                        }
                    } else {
                        2 * (a.ref_frame[0] == LAST_FRAME) as usize + 2 * (l.ref_frame[0] == LAST_FRAME) as usize
                    }
                }
            }
            (Some(e), None) | (None, Some(e)) => {
                if !e.is_inter {
                    2
                } else if !second(&e) {
                    4 * (e.ref_frame[0] == LAST_FRAME) as usize
                } else {
                    1 + has_last(&e) as usize
                }
            }
            (None, None) => 2,
        }
    }

    fn single_ref_p2_ctx(&self, nb: &Nb) -> usize {
        let second = |m: &MiInfo| m.ref_frame[1] > INTRA_FRAME;
        let has_gold = |m: &MiInfo| m.ref_frame[0] == GOLDEN_FRAME || m.ref_frame[1] == GOLDEN_FRAME;
        match (nb.above, nb.left) {
            (Some(a), Some(l)) => {
                let (ai, li) = (!a.is_inter, !l.is_inter);
                if ai && li {
                    2
                } else if ai || li {
                    let e = if ai { l } else { a };
                    if !second(&e) {
                        if e.ref_frame[0] == LAST_FRAME {
                            3
                        } else {
                            4 * (e.ref_frame[0] == GOLDEN_FRAME) as usize
                        }
                    } else {
                        1 + 2 * has_gold(&e) as usize
                    }
                } else {
                    let (a2, l2) = (second(&a), second(&l));
                    let (a0, a1, l0, l1) = (a.ref_frame[0], a.ref_frame[1], l.ref_frame[0], l.ref_frame[1]);
                    if a2 && l2 {
                        if a0 == l0 && a1 == l1 {
                            3 * (has_gold(&a) || has_gold(&l)) as usize
                        } else {
                            2
                        }
                    } else if a2 || l2 {
                        let rfs = if !a2 { a0 } else { l0 };
                        let crf = if a2 { a } else { l };
                        if rfs == GOLDEN_FRAME {
                            3 + has_gold(&crf) as usize
                        } else if rfs == ALTREF_FRAME {
                            has_gold(&crf) as usize
                        } else {
                            1 + 2 * has_gold(&crf) as usize
                        }
                    } else if a0 == LAST_FRAME && l0 == LAST_FRAME {
                        3
                    } else if a0 == LAST_FRAME || l0 == LAST_FRAME {
                        let edge = if a0 == LAST_FRAME { l0 } else { a0 };
                        4 * (edge == GOLDEN_FRAME) as usize
                    } else {
                        2 * (a0 == GOLDEN_FRAME) as usize + 2 * (l0 == GOLDEN_FRAME) as usize
                    }
                }
            }
            (Some(e), None) | (None, Some(e)) => {
                if !e.is_inter || (e.ref_frame[0] == LAST_FRAME && !second(&e)) {
                    2
                } else if !second(&e) {
                    4 * (e.ref_frame[0] == GOLDEN_FRAME) as usize
                } else {
                    3 * has_gold(&e) as usize
                }
            }
            (None, None) => 2,
        }
    }

    fn interp_ctx(nb: &Nb) -> usize {
        let l = nb.left.filter(|m| m.is_inter).map_or(3, |m| m.interp_filter as usize);
        let a = nb.above.filter(|m| m.is_inter).map_or(3, |m| m.interp_filter as usize);
        if l == a {
            l
        } else if l == 3 {
            a
        } else if a == 3 {
            l
        } else {
            3
        }
    }

    fn inter_block_mode_info(&mut self, bd: &mut BoolDecoder, r: usize, c: usize, bsize: usize, nb: &Nb, mi: &mut MiInfo) -> Result<(), Error> {
        // read_ref_frames
        let seg_id = mi.segment_id as usize;
        if self.seg.active(seg_id, SEG_LVL_REF_FRAME) {
            mi.ref_frame = [self.seg.data(seg_id, SEG_LVL_REF_FRAME).clamp(1, 3) as i8, NONE_FRAME];
        } else {
            let mode = if self.h.reference_mode == REFERENCE_MODE_SELECT {
                let ctx = self.comp_mode_ctx(nb);
                let b = bd.read(self.fc.comp_mode[ctx]);
                self.counts.comp_mode[ctx][b as usize] += 1;
                if b {
                    COMPOUND_REFERENCE
                } else {
                    SINGLE_REFERENCE
                }
            } else {
                self.h.reference_mode
            };
            if mode == COMPOUND_REFERENCE {
                let idx = self.h.sign_bias[self.h.comp_fixed_ref as usize & 3] as usize;
                let ctx = self.comp_ref_ctx(nb);
                let b = bd.read(self.fc.comp_ref[ctx]);
                self.counts.comp_ref[ctx][b as usize] += 1;
                mi.ref_frame[idx] = self.h.comp_fixed_ref;
                mi.ref_frame[1 - idx] = self.h.comp_var_ref[b as usize];
            } else {
                let ctx = self.single_ref_p1_ctx(nb);
                let b = bd.read(self.fc.single_ref[ctx][0]);
                self.counts.single_ref[ctx][0][b as usize] += 1;
                mi.ref_frame[0] = if b {
                    let ctx2 = self.single_ref_p2_ctx(nb);
                    let b2 = bd.read(self.fc.single_ref[ctx2][1]);
                    self.counts.single_ref[ctx2][1][b2 as usize] += 1;
                    if b2 {
                        ALTREF_FRAME
                    } else {
                        GOLDEN_FRAME
                    }
                } else {
                    LAST_FRAME
                };
                mi.ref_frame[1] = NONE_FRAME;
            }
        }
        let compound = mi.ref_frame[1] > INTRA_FRAME;
        let n = 1 + compound as usize;
        for i in 0..n {
            let rf = mi.ref_frame[i];
            if !(1..=3).contains(&rf) {
                return Err(Error::Bad("a block's reference frame is not one of the three"));
            }
            if self.refs[rf as usize - 1].is_none() {
                return Err(Error::Bad("a reference frame is missing"));
            }
            if !self.ref_ok[rf as usize - 1] {
                return Err(Error::Bad("a reference frame of a size that cannot be scaled"));
            }
        }
        let mut ref_list = [[Mv::default(); 2]; 2];
        let mut mode_ctx = 0;
        for i in 0..n {
            let (list, ctx) = self.find_mv_refs(r, c, bsize, mi.ref_frame[i], -1);
            ref_list[i] = list;
            if i == 0 {
                mode_ctx = ctx;
            }
        }
        if self.seg.active(seg_id, SEG_LVL_SKIP) {
            mi.y_mode = ZEROMV;
            if bsize < BLOCK_8X8 {
                return Err(Error::Bad("the segment's skip on a block under 8x8"));
            }
        } else if bsize >= BLOCK_8X8 {
            mi.y_mode = self.read_inter_mode(bd, mode_ctx);
        }
        let mut nearest = [Mv::default(); 2];
        let mut near = [Mv::default(); 2];
        if bsize < BLOCK_8X8 || mi.y_mode != ZEROMV {
            for i in 0..n {
                for k in 0..2 {
                    lower_precision(&mut ref_list[i][k], self.h.allow_hp);
                    ref_list[i][k] = self.clamp_mv2(ref_list[i][k], r, c, bsize);
                }
                nearest[i] = ref_list[i][0];
                near[i] = ref_list[i][1];
            }
        }
        mi.interp_filter = if self.h.interp_filter == SWITCHABLE {
            let ctx = Self::interp_ctx(nb);
            let f = bd.tree(&probs::INTERP_FILTER_TREE, &self.fc.interp_filter[ctx]);
            self.counts.interp_filter[ctx][f] += 1;
            f as u8
        } else {
            self.h.interp_filter
        };
        if bsize < BLOCK_8X8 {
            let w4 = NUM_4X4_W[bsize];
            let h4 = NUM_4X4_H[bsize];
            let mut b_mode = ZEROMV;
            for idy in (0..2).step_by(h4) {
                for idx in (0..2).step_by(w4) {
                    let j = idy * 2 + idx;
                    b_mode = self.read_inter_mode(bd, mode_ctx);
                    let mut nearest_sub = [Mv::default(); 2];
                    let mut near_sub = [Mv::default(); 2];
                    if b_mode == NEARESTMV || b_mode == NEARMV {
                        for i in 0..n {
                            let (ns, nr) = self.append_sub8x8(r, c, bsize, i, j, mi);
                            nearest_sub[i] = ns;
                            near_sub[i] = nr;
                        }
                    }
                    let mvs = self.assign_mv(bd, b_mode, &nearest, &nearest_sub, &near_sub, n)?;
                    mi.mv[j] = mvs;
                    mi.sub_modes[j] = b_mode;
                    if h4 == 2 {
                        mi.mv[j + 2] = mvs;
                        mi.sub_modes[j + 2] = b_mode;
                    }
                    if w4 == 2 {
                        mi.mv[j + 1] = mvs;
                        mi.sub_modes[j + 1] = b_mode;
                    }
                }
            }
            mi.y_mode = b_mode;
        } else {
            let mvs = self.assign_mv(bd, mi.y_mode, &nearest, &nearest, &near, n)?;
            mi.mv = [mvs; 4];
            mi.sub_modes = [mi.y_mode; 4];
        }
        Ok(())
    }

    fn assign_mv(&mut self, bd: &mut BoolDecoder, mode: u8, best: &[Mv; 2], nearest: &[Mv; 2], near: &[Mv; 2], n: usize) -> Result<[Mv; 2], Error> {
        let mut out = [Mv::default(); 2];
        for i in 0..n {
            out[i] = match mode {
                NEWMV => self.read_mv(bd, best[i])?,
                NEARESTMV => nearest[i],
                NEARMV => near[i],
                _ => Mv::default(),
            };
        }
        Ok(out)
    }

    fn read_mv(&mut self, bd: &mut BoolDecoder, best: Mv) -> Result<Mv, Error> {
        let use_hp = self.h.allow_hp && use_mv_hp(best);
        let j = bd.tree(&probs::MV_JOINT_TREE, &self.fc.mv_joint);
        self.counts.mv_joint[j] += 1;
        let mut d = [0i32; 2];
        if j == 2 || j == 3 {
            d[0] = self.read_mv_component(bd, 0, use_hp);
        }
        if j == 1 || j == 3 {
            d[1] = self.read_mv_component(bd, 1, use_hp);
        }
        let row = best.row as i32 + d[0];
        let col = best.col as i32 + d[1];
        const LIM: i32 = 1 << 14;
        if row <= -LIM || row >= LIM || col <= -LIM || col >= LIM {
            return Err(Error::Bad("a motion vector out of range"));
        }
        Ok(Mv { row: row as i16, col: col as i16 })
    }

    fn read_mv_component(&mut self, bd: &mut BoolDecoder, i: usize, use_hp: bool) -> i32 {
        let fc = self.fc;
        let sign = bd.read(fc.mv_sign[i]);
        let class = bd.tree(&probs::MV_CLASS_TREE, &fc.mv_class[i]);
        self.counts.mv_sign[i][sign as usize] += 1;
        self.counts.mv_class[i][class] += 1;
        let mag = if class == 0 {
            let d = bd.read(fc.mv_class0_bit[i]) as usize;
            let fr = bd.tree(&probs::MV_FR_TREE, &fc.mv_class0_fr[i][d]);
            let hp = if use_hp { bd.read(fc.mv_class0_hp[i]) as usize } else { 1 };
            self.counts.mv_class0_bit[i][d] += 1;
            self.counts.mv_class0_fr[i][d][fr] += 1;
            self.counts.mv_class0_hp[i][hp] += 1;
            ((d << 3) | (fr << 1) | hp) as i32 + 1
        } else {
            let mut d = 0usize;
            for b in 0..class.min(10) {
                let bit = bd.read(fc.mv_bits[i][b]) as usize;
                self.counts.mv_bits[i][b][bit] += 1;
                d |= bit << b;
            }
            let fr = bd.tree(&probs::MV_FR_TREE, &fc.mv_fr[i]);
            let hp = if use_hp { bd.read(fc.mv_hp[i]) as usize } else { 1 };
            self.counts.mv_fr[i][fr] += 1;
            self.counts.mv_hp[i][hp] += 1;
            (2 << (class + 2)) + ((d << 3) | (fr << 1) | hp) as i32 + 1
        };
        if sign {
            -mag
        } else {
            mag
        }
    }

    /// The block's distance to the frame's edges in 1/8 samples (mb_to_*_edge).
    fn edges(&self, r: usize, c: usize, bsize: usize) -> (i32, i32, i32, i32) {
        let bw = NUM_8X8_W[bsize] as i32;
        let bh = NUM_8X8_H[bsize] as i32;
        let left = -(c as i32 * 64);
        let right = (self.mi_cols as i32 - bw - c as i32) * 64;
        let top = -(r as i32 * 64);
        let bottom = (self.mi_rows as i32 - bh - r as i32) * 64;
        (left, right, top, bottom)
    }

    fn clamp_mv_ref(&self, mv: Mv, r: usize, c: usize, bsize: usize) -> Mv {
        let (l, rt, t, b) = self.edges(r, c, bsize);
        clamp_mv(mv, l - MV_BORDER, rt + MV_BORDER, t - MV_BORDER, b + MV_BORDER)
    }

    fn clamp_mv2(&self, mv: Mv, r: usize, c: usize, bsize: usize) -> Mv {
        // (VP9_ENC_BORDER_IN_PIXELS - VP9_INTERP_EXTEND) << 3
        const MARGIN: i32 = (160 - 4) << 3;
        let (l, rt, t, b) = self.edges(r, c, bsize);
        clamp_mv(mv, l - MARGIN, rt + MARGIN, t - MARGIN, b + MARGIN)
    }

    /// find_mv_refs (spec 6.4.22 on): up to two candidate vectors for reference `rf`, from the
    /// neighbours, the previous frame, and the neighbours' other references; and the inter mode
    /// context. `block` is the sub-8x8 block (or -1).
    fn find_mv_refs(&self, r: usize, c: usize, bsize: usize, rf: i8, block: i32) -> ([Mv; 2], usize) {
        let mut list = [Mv::default(); 2];
        let mut count = 0;
        let mut done = false;
        let mut counter = 0usize;
        let mut different_ref_found = false;
        let sb = self.h.sign_bias;
        let cols = self.mi_cols;
        let tile = self.tile;
        let mi_rows = self.mi_rows;
        let get = |dr: i32, dc: i32| -> Option<&MiInfo> {
            let rr = r as i64 + dr as i64;
            let cc = c as i64 + dc as i64;
            if rr < 0 || rr >= mi_rows as i64 || cc < tile.col_start as i64 || cc >= tile.col_end as i64 {
                None
            } else {
                Some(self.mi_at(rr as usize, cc as usize))
            }
        };
        let mut add = |mv: Mv, list: &mut [Mv; 2]| {
            if done {
                return;
            }
            if count > 0 {
                if mv != list[0] {
                    list[1] = mv;
                    done = true;
                }
            } else {
                list[0] = mv;
                count = 1;
            }
        };
        let scale = |mv: Mv, from: i8| if sb[from as usize & 3] != sb[rf as usize & 3] { neg(mv) } else { mv };
        let pos = &MV_REF_BLOCKS[bsize];
        for &(dr, dc) in pos.iter().take(2) {
            if let Some(cand) = get(dr, dc) {
                counter += MODE_2_COUNTER[(cand.y_mode as usize).min(13)] as usize;
                different_ref_found = true;
                let sub = |which: usize| {
                    if block >= 0 && (cand.sb_type as usize) < BLOCK_8X8 {
                        cand.mv[IDX_N_COLUMN_TO_SUBBLOCK[block as usize & 3][(dc == 0) as usize]][which]
                    } else {
                        cand.mv[3][which]
                    }
                };
                if cand.ref_frame[0] == rf {
                    add(sub(0), &mut list);
                } else if cand.ref_frame[1] == rf {
                    add(sub(1), &mut list);
                }
            }
        }
        for &(dr, dc) in pos.iter().skip(2) {
            if let Some(cand) = get(dr, dc) {
                different_ref_found = true;
                if cand.ref_frame[0] == rf {
                    add(cand.mv[3][0], &mut list);
                } else if cand.ref_frame[1] == rf {
                    add(cand.mv[3][1], &mut list);
                }
            }
        }
        let prev = self.prev_mvs.and_then(|p| p.get(r * cols + c).copied());
        if let Some(p) = prev {
            if p.ref_frame[0] == rf {
                add(p.mv[0], &mut list);
            } else if p.ref_frame[1] == rf {
                add(p.mv[1], &mut list);
            }
        }
        if different_ref_found {
            for &(dr, dc) in pos.iter() {
                if let Some(cand) = get(dr, dc) {
                    if cand.ref_frame[0] > INTRA_FRAME {
                        if cand.ref_frame[0] != rf {
                            add(scale(cand.mv[3][0], cand.ref_frame[0]), &mut list);
                        }
                        if cand.ref_frame[1] > INTRA_FRAME && cand.ref_frame[1] != rf && cand.mv[3][1] != cand.mv[3][0] {
                            add(scale(cand.mv[3][1], cand.ref_frame[1]), &mut list);
                        }
                    }
                }
            }
        }
        if let Some(p) = prev {
            if p.ref_frame[0] != rf && p.ref_frame[0] > INTRA_FRAME {
                add(scale(p.mv[0], p.ref_frame[0]), &mut list);
            }
            if p.ref_frame[1] > INTRA_FRAME && p.ref_frame[1] != rf && p.mv[1] != p.mv[0] {
                add(scale(p.mv[1], p.ref_frame[1]), &mut list);
            }
        }
        for m in list.iter_mut() {
            *m = self.clamp_mv_ref(*m, r, c, bsize);
        }
        let ctx = COUNTER_TO_CONTEXT.get(counter).copied().unwrap_or(9).min(6) as usize;
        (list, ctx)
    }

    /// append_sub8x8_mvs_for_idx: the nearest and near vectors of sub-block `block`.
    fn append_sub8x8(&self, r: usize, c: usize, bsize: usize, list_i: usize, block: usize, mi: &MiInfo) -> (Mv, Mv) {
        let (mv_list, _) = self.find_mv_refs(r, c, bsize, mi.ref_frame[list_i], block as i32);
        let mut near = Mv::default();
        let nearest;
        match block {
            0 => {
                nearest = mv_list[0];
                near = mv_list[1];
            }
            1 | 2 => {
                nearest = mi.mv[0][list_i];
                if let Some(m) = mv_list.iter().find(|&&m| m != nearest) {
                    near = *m;
                }
            }
            _ => {
                nearest = mi.mv[2][list_i];
                let cands = [mi.mv[1][list_i], mi.mv[0][list_i], mv_list[0], mv_list[1]];
                if let Some(m) = cands.iter().find(|&&m| m != nearest) {
                    near = *m;
                }
            }
        }
        (nearest, near)
    }

    // ---- prediction and the residual (spec 8.5, 8.6) ----

    fn plane_ss(&self, plane: usize) -> (bool, bool) {
        if plane == 0 {
            (false, false)
        } else {
            (self.h.ss_x, self.h.ss_y)
        }
    }

    /// dec_reset_skip_context: a skipped block's nonzero contexts are all zero.
    fn reset_skip_context(&mut self, r: usize, c: usize, b8: usize) {
        for plane in 0..3 {
            let (sx, sy) = self.plane_ss(plane);
            let n4w = ((NUM_8X8_W[b8] * 2) >> sx as usize).max(1);
            let n4h = ((NUM_8X8_H[b8] * 2) >> sy as usize).max(1);
            let x4 = (c * 2) >> sx as usize;
            let y4 = (r * 2) >> sy as usize;
            let a = &mut self.above_nonzero[plane];
            let end = (x4 + n4w).min(a.len());
            a[x4.min(end)..end].fill(0);
            for i in 0..n4h {
                self.left_nonzero[plane][(y4 + i) & 15] = 0;
            }
        }
    }

    /// Predicts and reconstructs a block; returns how many coefficients its transform blocks had.
    fn reconstruct(&mut self, bd: &mut BoolDecoder, r: usize, c: usize, bsize: usize, mi: &MiInfo, left_avail: bool) -> Result<u32, Error> {
        let b8 = bsize.max(BLOCK_8X8);
        if mi.skip {
            self.reset_skip_context(r, c, b8);
        }
        if mi.is_inter {
            self.predict_inter(r, c, bsize, mi)?;
            if mi.skip {
                return Ok(0);
            }
        }
        let mut eobtotal = 0u32;
        let bdepth = self.bd_bits;
        for plane in 0..3 {
            let (sx, sy) = self.plane_ss(plane);
            let tx = if plane == 0 { mi.tx_size } else { uv_tx_size(bsize, mi.tx_size, sx, sy) } as usize;
            let n4w = ((NUM_8X8_W[b8] * 2) >> sx as usize).max(1);
            let n4h = ((NUM_8X8_H[b8] * 2) >> sy as usize).max(1);
            let x40 = (c * 2) >> sx as usize;
            let y40 = (r * 2) >> sy as usize;
            let max4w = (self.mi_cols * 2) >> sx as usize;
            let max4h = (self.mi_rows * 2) >> sy as usize;
            let step = 1usize << tx;
            // samples are kept from this decoder's first column on
            let x_off = (self.mi_c0 * 8) >> sx as usize;
            let max_x = ((self.mi_cols * 8) >> sx as usize).max(1) - 1 - x_off;
            let max_y = ((self.mi_rows * 8) >> sy as usize).max(1) - 1;
            let mut row = 0;
            while row < n4h && y40 + row < max4h {
                let mut col = 0;
                while col < n4w && x40 + col < max4w {
                    let x4 = x40 + col;
                    let y4 = y40 + row;
                    let mode = if plane > 0 {
                        mi.uv_mode
                    } else if bsize < BLOCK_8X8 {
                        mi.sub_modes[((row << 1) + col) & 3]
                    } else {
                        mi.y_mode
                    };
                    let tx_type = if mi.is_inter || plane > 0 || self.h.lossless || tx == 3 { transform::DCT_DCT } else { MODE2TXFM[(mode as usize).min(13)] };
                    if !mi.is_inter {
                        let e = Edge {
                            x: x4 * 4 - x_off,
                            y: y4 * 4,
                            log2: 2 + tx as u32,
                            have_left: col > 0 || left_avail,
                            have_above: row > 0 || r > 0,
                            have_right: col + step < n4w,
                            max_x,
                            max_y,
                            bit_depth: bdepth,
                        };
                        intra::predict_rows(&mut self.planes[plane], &e, mode.min(intra::TM_PRED));
                    }
                    if !mi.skip {
                        let (eob, rows) = self.tokens(bd, plane, x4, y4, tx, tx_type, mi.is_inter, mi.segment_id as usize, max4w, max4h);
                        if eob > 0 {
                            self.add_residual(plane, x4 * 4 - x_off, y4 * 4, tx, tx_type, rows);
                        }
                        eobtotal += eob as u32;
                    }
                    col += step;
                }
                row += step;
            }
        }
        Ok(eobtotal)
    }

    /// Reads one transform block's tokens (spec 6.4.24, 9.3) into `self.coef`, dequantized at
    /// their places; returns the end of block and how many rows may hold anything.
    #[allow(clippy::too_many_arguments)]
    fn tokens(&mut self, bd: &mut BoolDecoder, plane: usize, x4: usize, y4: usize, tx: usize, tx_type: u8, is_inter: bool, seg: usize, max4w: usize, max4h: usize) -> (usize, usize) {
        let txw = 1usize << tx;
        let ptype = (plane > 0) as usize;
        let rf = is_inter as usize;
        let a_any = self.above_nonzero[plane][x4..x4 + txw].iter().any(|&v| v != 0);
        let l_any = (0..txw).any(|i| self.left_nonzero[plane][(y4 + i) & 15] != 0);
        let mut ctx = a_any as usize + l_any as usize;
        let ss = scan_for(tx, tx_type);
        let scan = ss.scan;
        let nbs = &ss.nb;
        let probs = &self.fc.coef[tx][ptype][rf];
        let dq = self.dq[seg & 7];
        let (dc, ac) = if plane == 0 { (dq[0], dq[1]) } else { (dq[2], dq[3]) };
        let shift = (tx == 3) as u32;
        let max_eob = 16usize << (tx << 1);
        let bdepth = self.bd_bits as u32;
        let lim = 1i64 << (7 + bdepth);
        let (cat6_bits, cat6_skip) = match bdepth {
            12 => (18usize, 0usize),
            10 => (16, 2),
            _ => (14, 4),
        };
        let log2n = 2 + tx;
        let mut max_row = 0usize;
        let mut c = 0usize;
        let counts = &mut self.counts;
        let cache = &mut self.token_cache;
        let coef = &mut self.coef;
        let band_of = |c: usize| -> usize {
            if tx == 0 {
                COEFBAND_4X4[c] as usize
            } else if c < 21 {
                COEFBAND_8X8[c] as usize
            } else {
                5
            }
        };
        'outer: while c < max_eob {
            let mut band = band_of(c);
            let mut p = &probs[band][ctx];
            if !bd.read(p[0]) {
                counts.more_coefs[tx][ptype][rf][band][ctx][0] += 1;
                counts.coef[tx][ptype][rf][band][ctx][3] += 1;
                break;
            }
            counts.more_coefs[tx][ptype][rf][band][ctx][1] += 1;
            while !bd.read(p[1]) {
                counts.coef[tx][ptype][rf][band][ctx][0] += 1;
                cache[scan[c] as usize] = 0;
                c += 1;
                if c >= max_eob {
                    break 'outer;
                }
                ctx = (1 + cache[nbs[2 * c] as usize] as usize + cache[nbs[2 * c + 1] as usize] as usize) >> 1;
                band = band_of(c);
                p = &probs[band][ctx];
            }
            let (val, tok) = if !bd.read(p[2]) {
                counts.coef[tx][ptype][rf][band][ctx][1] += 1;
                (1i64, 1usize)
            } else {
                counts.coef[tx][ptype][rf][band][ctx][2] += 1;
                let tok = bd.tree(&probs::TOKEN_TREE_HIGH, &pareto_row(p[2]));
                let v = match tok {
                    2..=4 => tok as i64,
                    5..=9 => {
                        let mut x = 0i64;
                        for &q in CAT_PROBS[tok - 5] {
                            x = (x << 1) | bd.read(q) as i64;
                        }
                        CAT_BASE[tok - 5] as i64 + x
                    }
                    _ => {
                        let mut x = 0i64;
                        for &q in &CAT6_PROBS[cat6_skip..cat6_skip + cat6_bits] {
                            x = (x << 1) | bd.read(q) as i64;
                        }
                        CAT_BASE[5] as i64 + x
                    }
                };
                (v, tok)
            };
            let dqv = if c == 0 { dc } else { ac } as i64;
            let v = (val * dqv) >> shift;
            let pos = scan[c] as usize;
            // a stream keeps each value in 8 + bit depth bits (a conformance rule); one that
            // does not is held there rather than let to overflow
            coef[pos] = if bd.read(128) { -(v.min(lim)) } else { v.min(lim - 1) } as i32;
            cache[pos] = ENERGY[tok.min(10)];
            max_row = max_row.max((pos >> log2n) + 1);
            c += 1;
            if c < max_eob {
                ctx = (1 + cache[nbs[2 * c] as usize] as usize + cache[nbs[2 * c + 1] as usize] as usize) >> 1;
            }
        }
        let nz = (c > 0) as u8;
        let a = &mut self.above_nonzero[plane];
        for i in 0..txw {
            a[x4 + i] = nz & (x4 + i < max4w) as u8;
        }
        for i in 0..txw {
            self.left_nonzero[plane][(y4 + i) & 15] = nz & (y4 + i < max4h) as u8;
        }
        (c, max_row)
    }

    fn add_residual(&mut self, plane: usize, x: usize, y: usize, tx: usize, tx_type: u8, rows: usize) {
        let n = 4usize << tx;
        transform::inverse_2d(&mut self.coef, tx, tx_type, self.h.lossless, rows.max(1));
        let maxv = (1i32 << self.bd_bits) - 1;
        for i in 0..n {
            let dst = &mut self.planes[plane][y + i][x..x + n];
            let src = &self.coef[i * n..i * n + n];
            for (d, &s) in dst.iter_mut().zip(src) {
                let v = (*d as i32).wrapping_add(s);
                *d = v.clamp(0, maxv) as u16;
            }
        }
        self.coef[..n * n].fill(0);
    }

    /// Inter prediction of a whole block from one or two references (spec 8.5.2).
    fn predict_inter(&mut self, r: usize, c: usize, bsize: usize, mi: &MiInfo) -> Result<(), Error> {
        let b8 = bsize.max(BLOCK_8X8);
        let n = 1 + (mi.ref_frame[1] > INTRA_FRAME) as usize;
        let edges = self.edges(r, c, b8);
        let bdepth = self.bd_bits;
        let mut scratch = std::mem::take(&mut self.scratch);
        for i in 0..n {
            let k = (mi.ref_frame[i].clamp(1, 3) - 1) as usize;
            let Some(rbuf) = self.refs[k] else {
                self.scratch = scratch;
                return Err(Error::Bad("a reference frame is missing"));
            };
            let sc = self.scales[k];
            for plane in 0..3 {
                let (sx, sy) = self.plane_ss(plane);
                let n4w = ((NUM_8X8_W[b8] * 2) >> sx as usize).max(1);
                let n4h = ((NUM_8X8_H[b8] * 2) >> sy as usize).max(1);
                let rp = &rbuf.planes[plane];
                let refp = RefPlane { data: &rp.data, stride: rp.stride, width: rp.width, height: rp.height };
                let blk = Blk { px0: (c * 8) >> sx as usize, dst_x0: ((c - self.mi_c0) * 8) >> sx as usize, py0: (r * 8) >> sy as usize, bw: n4w * 4, bh: n4h * 4, sx, sy, mi_x: c * 8, mi_y: r * 8, edges };
                let dst = &mut self.planes[plane];
                if bsize < BLOCK_8X8 {
                    let mut k = 0;
                    for y in 0..n4h {
                        for x in 0..n4w {
                            let mv = split_mv(mi, i, k, sx, sy);
                            k += 1;
                            predict_part(dst, &refp, &blk, (x * 4, y * 4, 4, 4), mv, &sc, mi.interp_filter as usize, bdepth, i == 1, &mut scratch);
                        }
                    }
                } else {
                    predict_part(dst, &refp, &blk, (0, 0, n4w * 4, n4h * 4), mi.mv[3][i], &sc, mi.interp_filter as usize, bdepth, i == 1, &mut scratch);
                }
            }
        }
        self.scratch = scratch;
        Ok(())
    }
}

/// Where a block is, for prediction.
struct Blk {
    /// Its top-left sample in the plane, and its size there.
    px0: usize,
    /// Its first column in the decoder's own samples (px0 less where they start).
    dst_x0: usize,
    py0: usize,
    bw: usize,
    bh: usize,
    sx: bool,
    sy: bool,
    /// Its top-left luma sample.
    mi_x: usize,
    mi_y: usize,
    /// mb_to_left/right/top/bottom_edge, 1/8 luma samples.
    edges: (i32, i32, i32, i32),
}

/// Predicts the part (x, y, w, h) of a block from a reference plane (dec_build_inter_predictors).
#[allow(clippy::too_many_arguments)]
fn predict_part(dst: &mut [&mut [u16]], refp: &RefPlane, b: &Blk, part: (usize, usize, usize, usize), mv: Mv, sc: &Scale, filter: usize, bd: u8, avg: bool, scratch: &mut Scratch) {
    let (x, y, w, h) = part;
    let (sx, sy) = (b.sx as i64, b.sy as i64);
    let pos = if !sc.scaled {
        // a vector so far out that only edge samples are read gives the same block whether it
        // is clamped or not, so the unscaled case needs no clamp
        let x0 = (b.px0 + x) as i64;
        let y0 = (b.py0 + y) as i64;
        Pos { x: (x0 << 4) + ((mv.col as i64) << (1 - sx)), y: (y0 << 4) + ((mv.row as i64) << (1 - sy)), step_x: 16, step_y: 16 }
    } else {
        // clamp_mv_to_umv_border_sb, then the scaling (spec 8.5.2.3)
        let (le, re, te, be) = b.edges;
        let spel_left = (4 + b.bw as i64) << 4;
        let spel_right = spel_left - 16;
        let spel_top = (4 + b.bh as i64) << 4;
        let spel_bottom = spel_top - 16;
        let col = ((mv.col as i64) << (1 - sx)).max(((le as i64) << (1 - sx)) - spel_left).min(((re as i64) << (1 - sx)) + spel_right);
        let row = ((mv.row as i64) << (1 - sy)).max(((te as i64) << (1 - sy)) - spel_top).min(((be as i64) << (1 - sy)) + spel_bottom);
        let x0 = sc.sx((b.px0 + x) as i64);
        let y0 = sc.sy((b.py0 + y) as i64);
        let frac_x = sc.sx(((b.mi_x + x) as i64) << 4) & 15;
        let frac_y = sc.sy(((b.mi_y + y) as i64) << 4) & 15;
        Pos { x: (x0 << 4) + sc.sx(col) + frac_x, y: (y0 << 4) + sc.sy(row) + frac_y, step_x: sc.x_step, step_y: sc.y_step }
    };
    let y0 = b.py0 + y;
    inter::predict_rows(&mut dst[y0..y0 + h], b.dst_x0 + x, w, h, refp, pos, filter, bd, avg, scratch);
}
