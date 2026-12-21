//! A tile's decoding (5.11): the superblocks, their partitions and blocks, each block's mode
//! info, transform sizes and coefficients, with the contexts of 8.3.2. Prediction and
//! reconstruction are in recon.rs, motion vector prediction in mvpred.rs, inter prediction in
//! inter.rs; this file reads the syntax.
//!
//! A tile keeps everything it writes to itself (spec 7.1: no tile reads what another tile
//! decoded): its samples, its blocks' info, its above and left contexts. So tiles decode on
//! threads at once, and the frame gathers them after.

use super::cdf::Cdfs;
use super::consts::*;
use super::decode::FrameCtx;
use super::symbol::SymbolDecoder;
use super::tables::*;
use super::{Error, Plane};

/// What the spec keeps per 4x4 block (mi) in its frame-sized arrays (YModes, RefFrames, Mvs,
/// MiSizes, Skips, TxSizes, InterTxSizes, TxTypes, SegmentIds, PaletteSizes, InterpFilters,
/// CompGroupIdxs, CompoundIdxs, IsInters, SkipModes, DeltaLFs, LoopfilterTxSizes).
#[derive(Clone, Copy, Default, Debug)]
pub struct Mi {
    pub ref_frame: [i8; 2],
    pub mv: [[i16; 2]; 2],
    pub mi_size: u8,
    pub y_mode: u8,
    pub uv_mode: u8,
    pub segment_id: u8,
    pub tx_size: u8,
    pub inter_tx_size: u8,
    pub tx_type: u8,
    /// LoopfilterTxSizes for each plane, at that plane's own 4x4 position.
    pub lf_tx: [u8; 3],
    pub palette_size: [u8; 2],
    pub interp_filter: [u8; 2],
    pub comp_group_idx: u8,
    pub compound_idx: u8,
    pub skip: bool,
    pub is_inter: bool,
    pub skip_mode: bool,
    pub delta_lf: [i8; 4],
    /// RefFrames has been written here for this frame (7.10.2.4, 7.10.4.2).
    pub written: bool,
}

/// A tile's mi arrays: rows `r0..r0+rows`, columns `c0..c0+cols` (to the superblock past the
/// tile's end, where blocks may reach past the frame).
pub struct TileMi {
    pub r0: usize,
    pub c0: usize,
    pub rows: usize,
    pub cols: usize,
    pub mi: Vec<Mi>,
    /// cdef_idx of each 64x64 (16 mi) in the tile, -1 when not read.
    pub cdef: Vec<i8>,
    pub cdef_cols: usize,
}

impl TileMi {
    #[inline]
    pub fn at(&self, r: usize, c: usize) -> &Mi {
        &self.mi[(r - self.r0) * self.cols + (c - self.c0)]
    }
    #[inline]
    pub fn at_mut(&mut self, r: usize, c: usize) -> &mut Mi {
        &mut self.mi[(r - self.r0) * self.cols + (c - self.c0)]
    }
    #[inline]
    pub fn cdef_at(&self, r: usize, c: usize) -> i8 {
        self.cdef[((r - self.r0) >> 4) * self.cdef_cols + ((c - self.c0) >> 4)]
    }
    fn cdef_set(&mut self, r: usize, c: usize, v: i8) {
        let i = ((r - self.r0) >> 4) * self.cdef_cols + ((c - self.c0) >> 4);
        if let Some(x) = self.cdef.get_mut(i) {
            *x = v;
        }
    }
}

/// One loop restoration unit's parameters (LrType, LrWiener, LrSgrSet, LrSgrXqd).
#[derive(Clone, Copy, Debug, Default)]
pub struct LrUnit {
    pub plane: u8,
    pub row: u16,
    pub col: u16,
    pub kind: u8,
    pub wiener: [[i32; 3]; 2],
    pub sgr_set: u8,
    pub sgr_xqd: [i32; 2],
}

/// The state of the block being decoded (the spec's block-level variables).
#[derive(Clone)]
pub struct Block {
    pub mi_row: usize,
    pub mi_col: usize,
    pub mi_size: usize,
    pub bw4: usize,
    pub bh4: usize,
    pub has_chroma: bool,
    pub avail_u: bool,
    pub avail_l: bool,
    pub avail_u_chroma: bool,
    pub avail_l_chroma: bool,
    pub skip: bool,
    pub skip_mode: bool,
    pub segment_id: usize,
    pub lossless: bool,
    pub is_inter: bool,
    pub use_intrabc: bool,
    pub y_mode: u8,
    pub uv_mode: u8,
    pub angle_delta_y: i32,
    pub angle_delta_uv: i32,
    pub use_filter_intra: bool,
    pub filter_intra_mode: usize,
    pub cfl_alpha_u: i32,
    pub cfl_alpha_v: i32,
    pub palette_size_y: usize,
    pub palette_size_uv: usize,
    pub palette_colors_y: [u16; 8],
    pub palette_colors_u: [u16; 8],
    pub palette_colors_v: [u16; 8],
    pub tx_size: usize,
    pub ref_frame: [i8; 2],
    pub mv: [[i32; 2]; 2],
    pub interp_filter: [u8; 2],
    pub motion_mode: u8,
    pub interintra: bool,
    pub interintra_mode: u8,
    pub wedge_interintra: bool,
    pub wedge_index: usize,
    pub wedge_sign: usize,
    pub mask_type: usize,
    pub compound_type: u8,
    pub comp_group_idx: u8,
    pub compound_idx: u8,
    pub ref_mv_idx: usize,
    pub max_luma_w: usize,
    pub max_luma_h: usize,
    // neighbours for the inter contexts
    pub left_ref_frame: [i8; 2],
    pub above_ref_frame: [i8; 2],
    pub left_intra: bool,
    pub above_intra: bool,
    pub left_single: bool,
    pub above_single: bool,
}

impl Default for Block {
    fn default() -> Self {
        Block {
            mi_row: 0,
            mi_col: 0,
            mi_size: 0,
            bw4: 1,
            bh4: 1,
            has_chroma: false,
            avail_u: false,
            avail_l: false,
            avail_u_chroma: false,
            avail_l_chroma: false,
            skip: false,
            skip_mode: false,
            segment_id: 0,
            lossless: false,
            is_inter: false,
            use_intrabc: false,
            y_mode: 0,
            uv_mode: 0,
            angle_delta_y: 0,
            angle_delta_uv: 0,
            use_filter_intra: false,
            filter_intra_mode: 0,
            cfl_alpha_u: 0,
            cfl_alpha_v: 0,
            palette_size_y: 0,
            palette_size_uv: 0,
            palette_colors_y: [0; 8],
            palette_colors_u: [0; 8],
            palette_colors_v: [0; 8],
            tx_size: 0,
            ref_frame: [INTRA_FRAME, NONE],
            mv: [[0; 2]; 2],
            interp_filter: [0; 2],
            motion_mode: SIMPLE,
            interintra: false,
            interintra_mode: 0,
            wedge_interintra: false,
            wedge_index: 0,
            wedge_sign: 0,
            mask_type: 0,
            compound_type: COMPOUND_AVERAGE,
            comp_group_idx: 0,
            compound_idx: 1,
            ref_mv_idx: 0,
            max_luma_w: 0,
            max_luma_h: 0,
            left_ref_frame: [INTRA_FRAME, NONE],
            above_ref_frame: [INTRA_FRAME, NONE],
            left_intra: true,
            above_intra: true,
            left_single: true,
            above_single: true,
        }
    }
}

/// What find_mv_stack (7.10.2) gives the block.
#[derive(Clone, Default)]
pub struct MvStack {
    pub num_mv_found: usize,
    pub new_mv_count: usize,
    pub ref_stack_mv: [[[i32; 2]; 2]; MAX_REF_MV_STACK_SIZE + 1],
    pub weight_stack: [u32; MAX_REF_MV_STACK_SIZE + 1],
    pub global_mvs: [[i32; 2]; 2],
    pub new_mv_context: usize,
    pub ref_mv_context: usize,
    pub zero_mv_context: usize,
    pub drl_ctx_stack: [usize; MAX_REF_MV_STACK_SIZE + 1],
}

/// The warp samples (find_warp_samples, 7.10.4).
#[derive(Clone, Default)]
pub struct WarpSamples {
    pub num_samples: usize,
    pub num_samples_scanned: usize,
    pub cand_list: [[i32; 4]; LEAST_SQUARES_SAMPLES_MAX],
}

pub struct TileDecoder<'a> {
    pub f: &'a FrameCtx<'a>,
    pub sd: SymbolDecoder<'a>,
    pub cdf: Box<Cdfs>,
    pub intra_frame_y_mode_cdf: [[[u16; 14]; 5]; 5],
    pub tile_num: usize,
    pub mi_row_start: usize,
    pub mi_row_end: usize,
    pub mi_col_start: usize,
    pub mi_col_end: usize,
    pub mi: TileMi,
    /// The tile's samples, plane by plane; `org` is the sample at their top left.
    pub planes: [Plane; 3],
    pub org: [(usize, usize); 3],
    above_level: [Vec<u8>; 3],
    above_dc: [Vec<u8>; 3],
    left_level: [Vec<u8>; 3],
    left_dc: [Vec<u8>; 3],
    above_seg_pred: Vec<u8>,
    left_seg_pred: Vec<u8>,
    /// PaletteColors of the block above each mi column and left of each mi row.
    above_pal: [Vec<[u16; 8]>; 2],
    left_pal: [Vec<[u16; 8]>; 2],
    /// BlockDecoded for each plane, (-1..=32) x (-1..=32) kept from 0 as (y+1)*34 + x+1.
    block_decoded: [[bool; 34 * 34]; 3],
    pub delta_lf: [i32; 4],
    pub current_q_index: i32,
    read_deltas: bool,
    ref_lr_wiener: [[[i32; 3]; 2]; 3],
    ref_sgr_xqd: [[i32; 2]; 3],
    pub lr_units: Vec<LrUnit>,
    pub b: Block,
    pub stack: MvStack,
    pub warp: WarpSamples,
    /// Quant (the coefficients of the transform block being read), raster in its coded size.
    pub quant: Vec<i32>,
    /// The levels read so far (at most 15 before the Golomb part) with 4 zeros after each row
    /// and 4 rows of zeros below: the contexts of 8.3.2 read their neighbours without tests.
    levels: Vec<u8>,
    pub color_map_y: Vec<u8>,
    pub color_map_uv: Vec<u8>,
    /// Work space for prediction (recon.rs, inter.rs).
    pub scratch: super::recon::Scratch,
}

const BD_STRIDE: usize = 34;

/// The longest row of `levels`: 32 (the coded width at most) and 4 of padding.
const LEVELS_STRIDE: usize = 36;

impl<'a> TileDecoder<'a> {
    pub fn new(f: &'a FrameCtx<'a>, tile_num: usize, data: &'a [u8]) -> TileDecoder<'a> {
        let h = f.hdr;
        let tile_row = tile_num / h.tile_cols;
        let tile_col = tile_num % h.tile_cols;
        let mi_row_start = h.mi_row_starts[tile_row];
        let mi_row_end = h.mi_row_starts[tile_row + 1];
        let mi_col_start = h.mi_col_starts[tile_col];
        let mi_col_end = h.mi_col_starts[tile_col + 1];
        let sb4 = f.sb_size4;
        let rows = (mi_row_end - mi_row_start).div_ceil(sb4) * sb4;
        let cols = (mi_col_end - mi_col_start).div_ceil(sb4) * sb4;
        let mi = TileMi {
            r0: mi_row_start,
            c0: mi_col_start,
            rows,
            cols,
            mi: vec![Mi::default(); rows * cols],
            cdef: vec![-1; rows.div_ceil(16) * cols.div_ceil(16)],
            cdef_cols: cols.div_ceil(16),
        };
        let mut planes: [Plane; 3] = Default::default();
        let mut org = [(0, 0); 3];
        for p in 0..f.num_planes {
            let (sx, sy) = f.ss(p);
            let x0 = (mi_col_start * 4) >> sx;
            let y0 = (mi_row_start * 4) >> sy;
            let w = (cols * 4) >> sx;
            let hh = (rows * 4) >> sy;
            planes[p] = Plane::new(w, hh, w, hh, 0);
            org[p] = (x0, y0);
        }
        // the above contexts cover the frame's width in 4x4 columns (per plane), the left ones
        // its height, both past the end by a superblock
        let cols4 = f.mi_cols + 64;
        let rows4 = f.mi_rows + 64;
        let mut cdf = Box::new(f.cdfs.clone());
        let _ = &mut cdf;
        TileDecoder {
            f,
            sd: SymbolDecoder::new(data, h.disable_cdf_update),
            cdf,
            intra_frame_y_mode_cdf: DEFAULT_INTRA_FRAME_Y_MODE_CDF,
            tile_num,
            mi_row_start,
            mi_row_end,
            mi_col_start,
            mi_col_end,
            mi,
            planes,
            org,
            above_level: [vec![0; cols4], vec![0; cols4], vec![0; cols4]],
            above_dc: [vec![0; cols4], vec![0; cols4], vec![0; cols4]],
            left_level: [vec![0; rows4], vec![0; rows4], vec![0; rows4]],
            left_dc: [vec![0; rows4], vec![0; rows4], vec![0; rows4]],
            above_seg_pred: vec![0; cols4],
            left_seg_pred: vec![0; rows4],
            above_pal: [vec![[0; 8]; cols4], vec![[0; 8]; cols4]],
            left_pal: [vec![[0; 8]; rows4], vec![[0; 8]; rows4]],
            block_decoded: [[false; 34 * 34]; 3],
            delta_lf: [0; 4],
            current_q_index: h.base_q_idx,
            read_deltas: false,
            ref_lr_wiener: [[[3, -7, 15]; 2]; 3],
            ref_sgr_xqd: [[-32, 31]; 3],
            lr_units: Vec::new(),
            b: Block::default(),
            stack: MvStack::default(),
            warp: WarpSamples::default(),
            quant: vec![0; 1024],
            levels: vec![0; LEVELS_STRIDE * LEVELS_STRIDE],
            color_map_y: vec![0; 64 * 64],
            color_map_uv: vec![0; 64 * 64],
            scratch: Default::default(),
        }
    }

    /// is_inside (5.11.51).
    #[inline]
    pub fn is_inside(&self, r: isize, c: isize) -> bool {
        c >= self.mi_col_start as isize && c < self.mi_col_end as isize && r >= self.mi_row_start as isize && r < self.mi_row_end as isize
    }

    #[inline]
    pub fn mi_at(&self, r: usize, c: usize) -> &Mi {
        self.mi.at(r, c)
    }

    /// The sample at (x, y) of plane p, in the frame's coordinates.
    #[inline]
    pub fn px(&self, p: usize, x: usize, y: usize) -> u16 {
        let (x0, y0) = self.org[p];
        let pl = &self.planes[p];
        pl.data[(y - y0) * pl.stride + (x - x0)]
    }

    #[inline]
    pub fn set_px(&mut self, p: usize, x: usize, y: usize, v: u16) {
        let (x0, y0) = self.org[p];
        let pl = &mut self.planes[p];
        pl.data[(y - y0) * pl.stride + (x - x0)] = v;
    }

    /// Where (x, y) of plane p is in its buffer, and the buffer's stride.
    #[inline]
    pub fn offset(&self, p: usize, x: usize, y: usize) -> (usize, usize) {
        let (x0, y0) = self.org[p];
        let pl = &self.planes[p];
        ((y - y0) * pl.stride + (x - x0), pl.stride)
    }

    pub fn block_decoded_ref(&self, p: usize) -> &[bool] {
        &self.block_decoded[p]
    }

    #[inline]
    fn bd(&self, p: usize, y: isize, x: isize) -> bool {
        self.block_decoded[p][((y + 1) as usize) * BD_STRIDE + (x + 1) as usize]
    }

    #[inline]
    fn set_bd(&mut self, p: usize, y: isize, x: isize, v: bool) {
        let i = ((y + 1) as usize) * BD_STRIDE + (x + 1) as usize;
        if let Some(b) = self.block_decoded[p].get_mut(i) {
            *b = v;
        }
    }

    /// decode_tile (5.11.2), then exit_symbol's check of the tile's trailing bits (8.2.4).
    pub fn decode(&mut self) -> Result<(), Error> {
        let f = self.f;
        let sb_size = f.sb_size;
        let sb4 = f.sb_size4;
        let mut r = self.mi_row_start;
        while r < self.mi_row_end {
            // clear_left_context
            for p in 0..3 {
                self.left_level[p].fill(0);
                self.left_dc[p].fill(0);
            }
            self.left_seg_pred.fill(0);
            let mut c = self.mi_col_start;
            while c < self.mi_col_end {
                self.read_deltas = f.hdr.delta_q_present;
                // clear_cdef
                self.mi.cdef_set(r, c, -1);
                if f.seq.use_128x128_superblock {
                    self.mi.cdef_set(r, c + 16, -1);
                    self.mi.cdef_set(r + 16, c, -1);
                    self.mi.cdef_set(r + 16, c + 16, -1);
                }
                self.clear_block_decoded_flags(r, c, sb4);
                self.read_lr(r, c, sb_size);
                self.decode_partition(r, c, sb_size)?;
                c += sb4;
            }
            r += sb4;
        }
        Ok(())
    }

    /// exit_symbol's conformance check (8.2.4): the bit after the last one read is 1 and the
    /// rest of the tile 0. True when it holds (a tile read with the right number of symbols).
    pub fn trailing_bits_ok(&self) -> bool {
        self.sd.trailing_bits_ok()
    }

    /// clear_block_decoded_flags (5.11.3).
    fn clear_block_decoded_flags(&mut self, r: usize, c: usize, sb4: usize) {
        for p in 0..self.f.num_planes {
            let (sx, sy) = self.f.ss(p);
            let sb_w4 = ((self.mi_col_end - c) >> sx) as isize;
            let sb_h4 = ((self.mi_row_end - r) >> sy) as isize;
            for y in -1..=((sb4 >> sy) as isize) {
                for x in -1..=((sb4 >> sx) as isize) {
                    let v = if y < 0 && x < sb_w4 {
                        true
                    } else {
                        x < 0 && y < sb_h4
                    };
                    self.set_bd(p, y, x, v);
                }
            }
            self.set_bd(p, (sb4 >> sy) as isize, -1, false);
        }
    }

    /// decode_partition (5.11.4).
    fn decode_partition(&mut self, r: usize, c: usize, b_size: usize) -> Result<(), Error> {
        let f = self.f;
        if r >= f.mi_rows || c >= f.mi_cols {
            return Ok(());
        }
        let avail_u = self.is_inside(r as isize - 1, c as isize);
        let avail_l = self.is_inside(r as isize, c as isize - 1);
        let num4x4 = NUM_4X4_BLOCKS_WIDE[b_size] as usize;
        let half = num4x4 >> 1;
        let quarter = half >> 1;
        let has_rows = (r + half) < f.mi_rows;
        let has_cols = (c + half) < f.mi_cols;
        let partition = if b_size < BLOCK_8X8 {
            PARTITION_NONE
        } else {
            let bsl = MI_WIDTH_LOG2[b_size] as usize;
            let above = avail_u && (MI_WIDTH_LOG2[self.mi.at(r - 1, c).mi_size as usize] as usize) < bsl;
            let left = avail_l && (MI_HEIGHT_LOG2[self.mi.at(r, c - 1).mi_size as usize] as usize) < bsl;
            let ctx = left as usize * 2 + above as usize;
            if has_rows && has_cols {
                match bsl {
                    1 => self.sd.read(&mut self.cdf.partition_w8[ctx]),
                    2 => self.sd.read(&mut self.cdf.partition_w16[ctx]),
                    3 => self.sd.read(&mut self.cdf.partition_w32[ctx]),
                    4 => self.sd.read(&mut self.cdf.partition_w64[ctx]),
                    _ => self.sd.read(&mut self.cdf.partition_w128[ctx]),
                }
            } else if has_cols || has_rows {
                let pc: Vec<u16> = match bsl {
                    2 => self.cdf.partition_w16[ctx].to_vec(),
                    3 => self.cdf.partition_w32[ctx].to_vec(),
                    4 => self.cdf.partition_w64[ctx].to_vec(),
                    _ => self.cdf.partition_w128[ctx].to_vec(),
                };
                let p = |i: usize| pc[i] as i32 - if i == 0 { 0 } else { pc[i - 1] as i32 };
                let mut psum;
                if has_cols {
                    // split_or_horz
                    psum = p(PARTITION_VERT) + p(PARTITION_SPLIT) + p(PARTITION_HORZ_A) + p(PARTITION_VERT_A) + p(PARTITION_VERT_B);
                    if b_size != BLOCK_128X128 {
                        psum += p(PARTITION_VERT_4);
                    }
                } else {
                    // split_or_vert
                    psum = p(PARTITION_HORZ) + p(PARTITION_SPLIT) + p(PARTITION_HORZ_A) + p(PARTITION_HORZ_B) + p(PARTITION_VERT_A);
                    if b_size != BLOCK_128X128 {
                        psum += p(PARTITION_HORZ_4);
                    }
                }
                // the spec's CDFs here hold 32768 times the probability that the symbol is
                // at most i; read_symbol takes 32768 minus that
                let mut tmp = [((1i32 << 15) - psum).clamp(0, 1 << 15) as u16, 1 << 15, 0];
                let keep = self.sd.disable_update;
                self.sd.disable_update = true;
                let s = self.sd.read(&mut tmp);
                self.sd.disable_update = keep;
                if s == 1 {
                    PARTITION_SPLIT
                } else if has_cols {
                    PARTITION_HORZ
                } else {
                    PARTITION_VERT
                }
            } else {
                PARTITION_SPLIT
            }
        };
        let sub_size = PARTITION_SUBSIZE[partition][b_size] as usize;
        let split_size = PARTITION_SUBSIZE[PARTITION_SPLIT][b_size] as usize;
        if sub_size >= BLOCK_INVALID {
            return Err(Error::Bad("an AV1 partition with no block size"));
        }
        // its chroma must have a size too (5.11.4: get_plane_residual_size(subSize, 1) is never
        // BLOCK_INVALID in a conforming stream; 4:2:2 has no 4x16 chroma, for one)
        if self.f.num_planes > 1 && SUBSAMPLED_SIZE[sub_size][self.f.ssx as usize][self.f.ssy as usize] as usize >= BLOCK_INVALID {
            return Err(Error::Bad("an AV1 partition with no chroma block size"));
        }
        match partition {
            PARTITION_NONE => self.decode_block(r, c, sub_size)?,
            PARTITION_HORZ => {
                self.decode_block(r, c, sub_size)?;
                if has_rows {
                    self.decode_block(r + half, c, sub_size)?;
                }
            }
            PARTITION_VERT => {
                self.decode_block(r, c, sub_size)?;
                if has_cols {
                    self.decode_block(r, c + half, sub_size)?;
                }
            }
            PARTITION_SPLIT => {
                self.decode_partition(r, c, sub_size)?;
                self.decode_partition(r, c + half, sub_size)?;
                self.decode_partition(r + half, c, sub_size)?;
                self.decode_partition(r + half, c + half, sub_size)?;
            }
            PARTITION_HORZ_A => {
                self.decode_block(r, c, split_size)?;
                self.decode_block(r, c + half, split_size)?;
                self.decode_block(r + half, c, sub_size)?;
            }
            PARTITION_HORZ_B => {
                self.decode_block(r, c, sub_size)?;
                self.decode_block(r + half, c, split_size)?;
                self.decode_block(r + half, c + half, split_size)?;
            }
            PARTITION_VERT_A => {
                self.decode_block(r, c, split_size)?;
                self.decode_block(r + half, c, split_size)?;
                self.decode_block(r, c + half, sub_size)?;
            }
            PARTITION_VERT_B => {
                self.decode_block(r, c, sub_size)?;
                self.decode_block(r, c + half, split_size)?;
                self.decode_block(r + half, c + half, split_size)?;
            }
            PARTITION_HORZ_4 => {
                for i in 0..4 {
                    if i < 3 || r + quarter * 3 < f.mi_rows {
                        self.decode_block(r + quarter * i, c, sub_size)?;
                    }
                }
            }
            _ => {
                for i in 0..4 {
                    if i < 3 || c + quarter * 3 < f.mi_cols {
                        self.decode_block(r, c + quarter * i, sub_size)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// decode_block (5.11.5).
    fn decode_block(&mut self, r: usize, c: usize, sub_size: usize) -> Result<(), Error> {
        let f = self.f;
        let bw4 = NUM_4X4_BLOCKS_WIDE[sub_size] as usize;
        let bh4 = NUM_4X4_BLOCKS_HIGH[sub_size] as usize;
        let mut b = Block { mi_row: r, mi_col: c, mi_size: sub_size, bw4, bh4, ..Default::default() };
        b.has_chroma = if bh4 == 1 && f.ssy && (r & 1) == 0 {
            false
        } else if bw4 == 1 && f.ssx && (c & 1) == 0 {
            false
        } else {
            f.num_planes > 1
        };
        b.avail_u = self.is_inside(r as isize - 1, c as isize);
        b.avail_l = self.is_inside(r as isize, c as isize - 1);
        b.avail_u_chroma = b.avail_u;
        b.avail_l_chroma = b.avail_l;
        if b.has_chroma {
            if f.ssy && bh4 == 1 {
                b.avail_u_chroma = self.is_inside(r as isize - 2, c as isize);
            }
            if f.ssx && bw4 == 1 {
                b.avail_l_chroma = self.is_inside(r as isize, c as isize - 2);
            }
        } else {
            b.avail_u_chroma = false;
            b.avail_l_chroma = false;
        }
        self.b = b;
        if f.hdr.frame_is_intra {
            self.intra_frame_mode_info()?;
        } else {
            self.inter_frame_mode_info()?;
        }
        self.palette_tokens();
        self.read_block_tx_size();
        if self.b.skip {
            self.reset_block_context();
        }
        let is_compound = self.b.ref_frame[1] > INTRA_FRAME;
        let b = &self.b;
        let mv = [[clamp16(b.mv[0][0]), clamp16(b.mv[0][1])], [clamp16(b.mv[1][0]), clamp16(b.mv[1][1])]];
        for y in 0..bh4 {
            for x in 0..bw4 {
                let m = self.mi.at_mut(r + y, c + x);
                m.written = true;
                m.y_mode = b.y_mode;
                if b.ref_frame[0] == INTRA_FRAME && b.has_chroma {
                    m.uv_mode = b.uv_mode;
                }
                m.ref_frame = b.ref_frame;
                if b.is_inter {
                    if !b.use_intrabc {
                        m.comp_group_idx = b.comp_group_idx;
                        m.compound_idx = b.compound_idx;
                    }
                    m.interp_filter = b.interp_filter;
                    m.mv[0] = mv[0];
                    if is_compound {
                        m.mv[1] = mv[1];
                    }
                }
            }
        }
        self.compute_prediction()?;
        self.residual()?;
        let b = &self.b;
        let delta_lf = [self.delta_lf[0] as i8, self.delta_lf[1] as i8, self.delta_lf[2] as i8, self.delta_lf[3] as i8];
        for y in 0..bh4 {
            for x in 0..bw4 {
                let m = self.mi.at_mut(r + y, c + x);
                m.is_inter = b.is_inter;
                m.skip_mode = b.skip_mode;
                m.skip = b.skip;
                m.tx_size = b.tx_size as u8;
                m.mi_size = sub_size as u8;
                m.segment_id = b.segment_id as u8;
                m.palette_size = [b.palette_size_y as u8, b.palette_size_uv as u8];
                m.delta_lf = delta_lf;
            }
        }
        for x in 0..bw4 {
            self.above_pal[0][c + x] = b.palette_colors_y;
            self.above_pal[1][c + x] = b.palette_colors_u;
        }
        for y in 0..bh4 {
            self.left_pal[0][r + y] = b.palette_colors_y;
            self.left_pal[1][r + y] = b.palette_colors_u;
        }
        Ok(())
    }

    /// reset_block_context (5.11.5).
    fn reset_block_context(&mut self) {
        let b = &self.b;
        let planes = if b.has_chroma { 3 } else { 1 };
        for p in 0..planes {
            let (sx, sy) = self.f.ss(p);
            for i in (b.mi_col >> sx)..((b.mi_col + b.bw4) >> sx) {
                self.above_level[p][i] = 0;
                self.above_dc[p][i] = 0;
            }
            for i in (b.mi_row >> sy)..((b.mi_row + b.bh4) >> sy) {
                self.left_level[p][i] = 0;
                self.left_dc[p][i] = 0;
            }
        }
    }

    /// intra_frame_mode_info (5.11.7).
    fn intra_frame_mode_info(&mut self) -> Result<(), Error> {
        let f = self.f;
        let h = f.hdr;
        self.b.skip = false;
        if h.seg_id_pre_skip {
            self.intra_segment_id();
        }
        self.b.skip_mode = false;
        self.read_skip();
        if !h.seg_id_pre_skip {
            self.intra_segment_id();
        }
        self.read_cdef();
        self.read_delta_qindex();
        self.read_delta_lf();
        self.read_deltas = false;
        self.b.ref_frame = [INTRA_FRAME, NONE];
        self.b.use_intrabc = if h.allow_intrabc { self.sd.read(&mut self.cdf.intrabc) == 1 } else { false };
        if self.b.use_intrabc {
            let b = &mut self.b;
            b.is_inter = true;
            b.y_mode = DC_PRED;
            b.uv_mode = DC_PRED;
            b.motion_mode = SIMPLE;
            b.compound_type = COMPOUND_AVERAGE;
            b.palette_size_y = 0;
            b.palette_size_uv = 0;
            b.interp_filter = [BILINEAR, BILINEAR];
            self.find_mv_stack(false)?;
            self.assign_mv(false)?;
        } else {
            self.b.is_inter = false;
            let above = INTRA_MODE_CONTEXT[if self.b.avail_u { self.mi.at(self.b.mi_row - 1, self.b.mi_col).y_mode as usize } else { 0 }] as usize;
            let left = INTRA_MODE_CONTEXT[if self.b.avail_l { self.mi.at(self.b.mi_row, self.b.mi_col - 1).y_mode as usize } else { 0 }] as usize;
            self.b.y_mode = self.sd.read(&mut self.intra_frame_y_mode_cdf[above][left]) as u8;
            self.intra_angle_info_y();
            if self.b.has_chroma {
                self.read_uv_mode();
            }
            self.b.palette_size_y = 0;
            self.b.palette_size_uv = 0;
            let bs = self.b.mi_size;
            if bs >= BLOCK_8X8 && block_width(bs) <= 64 && block_height(bs) <= 64 && h.allow_screen_content_tools {
                self.palette_mode_info();
            }
            self.filter_intra_mode_info();
        }
        Ok(())
    }

    /// uv_mode with its CfL alphas and angle (5.11.7 / 5.11.22).
    fn read_uv_mode(&mut self) {
        let bs = self.b.mi_size;
        let ym = self.b.y_mode as usize;
        let cfl_allowed = if self.b.lossless && SUBSAMPLED_SIZE[bs][self.f.ssx as usize][self.f.ssy as usize] as usize == BLOCK_4X4 {
            true
        } else {
            !self.b.lossless && block_width(bs).max(block_height(bs)) <= 32
        };
        self.b.uv_mode = if cfl_allowed { self.sd.read(&mut self.cdf.uv_mode_cfl_allowed[ym]) } else { self.sd.read(&mut self.cdf.uv_mode_cfl_not_allowed[ym]) } as u8;
        if self.b.uv_mode == UV_CFL_PRED {
            self.read_cfl_alphas();
        }
        self.intra_angle_info_uv();
    }

    /// intra_segment_id (5.11.8).
    fn intra_segment_id(&mut self) {
        if self.f.hdr.segmentation_enabled {
            self.read_segment_id();
        } else {
            self.b.segment_id = 0;
        }
        self.b.lossless = self.f.hdr.lossless_array[self.b.segment_id];
    }

    /// read_segment_id (5.11.9).
    fn read_segment_id(&mut self) {
        let b = &self.b;
        let (r, c) = (b.mi_row, b.mi_col);
        let prev_ul = if b.avail_u && b.avail_l { self.mi.at(r - 1, c - 1).segment_id as i32 } else { -1 };
        let prev_u = if b.avail_u { self.mi.at(r - 1, c).segment_id as i32 } else { -1 };
        let prev_l = if b.avail_l { self.mi.at(r, c - 1).segment_id as i32 } else { -1 };
        let pred = if prev_u == -1 {
            if prev_l == -1 {
                0
            } else {
                prev_l
            }
        } else if prev_l == -1 {
            prev_u
        } else if prev_ul == prev_u {
            prev_u
        } else {
            prev_l
        };
        if b.skip {
            self.b.segment_id = pred as usize;
        } else {
            let ctx = if prev_ul < 0 {
                0
            } else if prev_ul == prev_u && prev_ul == prev_l {
                2
            } else if prev_ul == prev_u || prev_ul == prev_l || prev_u == prev_l {
                1
            } else {
                0
            };
            let s = self.sd.read(&mut self.cdf.segment_id[ctx]) as i32;
            let max = self.f.hdr.last_active_seg_id as i32 + 1;
            self.b.segment_id = neg_deinterleave(s, pred, max).clamp(0, 7) as usize;
        }
    }

    /// read_skip_mode (5.11.10).
    fn read_skip_mode(&mut self) {
        let h = self.f.hdr;
        let bs = self.b.mi_size;
        if self.seg_feature_active(SEG_LVL_SKIP) || self.seg_feature_active(SEG_LVL_REF_FRAME) || self.seg_feature_active(SEG_LVL_GLOBALMV) || !h.skip_mode_present || block_width(bs) < 8 || block_height(bs) < 8 {
            self.b.skip_mode = false;
        } else {
            let mut ctx = 0;
            if self.b.avail_u {
                ctx += self.mi.at(self.b.mi_row - 1, self.b.mi_col).skip_mode as usize;
            }
            if self.b.avail_l {
                ctx += self.mi.at(self.b.mi_row, self.b.mi_col - 1).skip_mode as usize;
            }
            self.b.skip_mode = self.sd.read(&mut self.cdf.skip_mode[ctx]) == 1;
        }
    }

    /// read_skip (5.11.11).
    fn read_skip(&mut self) {
        if self.f.hdr.seg_id_pre_skip && self.seg_feature_active(SEG_LVL_SKIP) {
            self.b.skip = true;
        } else {
            let mut ctx = 0;
            if self.b.avail_u {
                ctx += self.mi.at(self.b.mi_row - 1, self.b.mi_col).skip as usize;
            }
            if self.b.avail_l {
                ctx += self.mi.at(self.b.mi_row, self.b.mi_col - 1).skip as usize;
            }
            self.b.skip = self.sd.read(&mut self.cdf.skip[ctx]) == 1;
        }
    }

    /// read_delta_qindex (5.11.12).
    fn read_delta_qindex(&mut self) {
        let h = self.f.hdr;
        if self.b.mi_size == self.f.sb_size && self.b.skip {
            return;
        }
        if self.read_deltas {
            let mut abs = self.sd.read(&mut self.cdf.delta_q) as i32;
            if abs == DELTA_Q_SMALL as i32 {
                let rem_bits = self.sd.literal(3) + 1;
                let abs_bits = self.sd.literal(rem_bits) as i32;
                abs = abs_bits + (1 << rem_bits) + 1;
            }
            if abs != 0 {
                let sign = self.sd.literal(1);
                let reduced = if sign == 1 { -abs } else { abs };
                self.current_q_index = (self.current_q_index + (reduced << h.delta_q_res)).clamp(1, 255);
            }
        }
    }

    /// read_delta_lf (5.11.13).
    fn read_delta_lf(&mut self) {
        let h = self.f.hdr;
        if self.b.mi_size == self.f.sb_size && self.b.skip {
            return;
        }
        if self.read_deltas && h.delta_lf_present {
            let mut count = 1;
            if h.delta_lf_multi {
                count = if self.f.num_planes > 1 { FRAME_LF_COUNT } else { FRAME_LF_COUNT - 2 };
            }
            for i in 0..count {
                let abs = if h.delta_lf_multi { self.sd.read(&mut self.cdf.delta_lf_multi[i]) } else { self.sd.read(&mut self.cdf.delta_lf) } as i32;
                let delta_abs = if abs == DELTA_LF_SMALL as i32 {
                    let n = self.sd.literal(3) + 1;
                    let bits = self.sd.literal(n) as i32;
                    bits + (1 << n) + 1
                } else {
                    abs
                };
                if delta_abs != 0 {
                    let sign = self.sd.literal(1);
                    let reduced = if sign == 1 { -delta_abs } else { delta_abs };
                    self.delta_lf[i] = (self.delta_lf[i] + (reduced << h.delta_lf_res)).clamp(-MAX_LOOP_FILTER, MAX_LOOP_FILTER);
                }
            }
        }
    }

    /// seg_feature_active (5.11.14).
    #[inline]
    pub fn seg_feature_active(&self, feature: usize) -> bool {
        let h = self.f.hdr;
        h.segmentation_enabled && h.feature_enabled[self.b.segment_id][feature]
    }

    /// read_tx_size (5.11.15).
    fn read_tx_size(&mut self, allow_select: bool) {
        if self.b.lossless {
            self.b.tx_size = TX_4X4;
            return;
        }
        let bs = self.b.mi_size;
        let max_rect = MAX_TX_SIZE_RECT[bs] as usize;
        let max_depth = MAX_TX_DEPTH[bs] as usize;
        self.b.tx_size = max_rect;
        if bs > BLOCK_4X4 && allow_select && self.f.hdr.tx_mode == TX_MODE_SELECT {
            // the tx_depth context
            let b = &self.b;
            let max_w = TX_WIDTH[max_rect] as usize;
            let max_h = TX_HEIGHT[max_rect] as usize;
            let above_w = if b.avail_u && self.mi.at(b.mi_row - 1, b.mi_col).is_inter {
                block_width(self.mi.at(b.mi_row - 1, b.mi_col).mi_size as usize)
            } else if b.avail_u {
                self.get_above_tx_width(b.mi_row, b.mi_col)
            } else {
                0
            };
            let left_h = if b.avail_l && self.mi.at(b.mi_row, b.mi_col - 1).is_inter {
                block_height(self.mi.at(b.mi_row, b.mi_col - 1).mi_size as usize)
            } else if b.avail_l {
                self.get_left_tx_height(b.mi_row, b.mi_col)
            } else {
                0
            };
            let ctx = (above_w >= max_w) as usize + (left_h >= max_h) as usize;
            let depth = match max_depth {
                4 => self.sd.read(&mut self.cdf.tx_64x64[ctx]),
                3 => self.sd.read(&mut self.cdf.tx_32x32[ctx]),
                2 => self.sd.read(&mut self.cdf.tx_16x16[ctx]),
                _ => self.sd.read(&mut self.cdf.tx_8x8[ctx]),
            };
            for _ in 0..depth {
                self.b.tx_size = SPLIT_TX_SIZE[self.b.tx_size] as usize;
            }
        }
    }

    /// get_above_tx_width (8.3.2, txfm_split).
    fn get_above_tx_width(&self, row: usize, col: usize) -> usize {
        let b = &self.b;
        if row == b.mi_row {
            if !b.avail_u {
                return 64;
            }
            let m = self.mi.at(row - 1, col);
            if m.skip && m.is_inter {
                return block_width(m.mi_size as usize);
            }
        }
        TX_WIDTH[self.mi.at(row - 1, col).inter_tx_size as usize] as usize
    }

    /// get_left_tx_height (8.3.2, txfm_split).
    fn get_left_tx_height(&self, row: usize, col: usize) -> usize {
        let b = &self.b;
        if col == b.mi_col {
            if !b.avail_l {
                return 64;
            }
            let m = self.mi.at(row, col - 1);
            if m.skip && m.is_inter {
                return block_height(m.mi_size as usize);
            }
        }
        TX_HEIGHT[self.mi.at(row, col - 1).inter_tx_size as usize] as usize
    }

    /// read_block_tx_size (5.11.16).
    fn read_block_tx_size(&mut self) {
        let b = &self.b;
        let (bw4, bh4) = (b.bw4, b.bh4);
        let (mi_row, mi_col) = (b.mi_row, b.mi_col);
        if self.f.hdr.tx_mode == TX_MODE_SELECT && b.mi_size > BLOCK_4X4 && b.is_inter && !b.skip && !b.lossless {
            let max_tx = MAX_TX_SIZE_RECT[b.mi_size] as usize;
            let tw4 = TX_WIDTH[max_tx] as usize / 4;
            let th4 = TX_HEIGHT[max_tx] as usize / 4;
            let mut row = mi_row;
            while row < mi_row + bh4 {
                let mut col = mi_col;
                while col < mi_col + bw4 {
                    self.read_var_tx_size(row, col, max_tx, 0);
                    col += tw4;
                }
                row += th4;
            }
        } else {
            self.read_tx_size(!b.skip || !b.is_inter);
            let t = self.b.tx_size as u8;
            for row in mi_row..mi_row + bh4 {
                for col in mi_col..mi_col + bw4 {
                    self.mi.at_mut(row, col).inter_tx_size = t;
                }
            }
        }
    }

    /// read_var_tx_size (5.11.17).
    fn read_var_tx_size(&mut self, row: usize, col: usize, tx_sz: usize, depth: usize) {
        if row >= self.f.mi_rows || col >= self.f.mi_cols {
            return;
        }
        let split = if tx_sz == TX_4X4 || depth == MAX_VARTX_DEPTH {
            false
        } else {
            let above = self.get_above_tx_width(row, col) < TX_WIDTH[tx_sz] as usize;
            let left = self.get_left_tx_height(row, col) < TX_HEIGHT[tx_sz] as usize;
            let bs = self.b.mi_size;
            let size = 64.min(block_width(bs).max(block_height(bs)));
            let max_tx_sz = find_tx_size(size, size);
            let sqr_up = TX_SIZE_SQR_UP[tx_sz] as usize;
            let ctx = (sqr_up != max_tx_sz) as usize * 3 + (TX_64X64 - max_tx_sz) * 6 + above as usize + left as usize;
            self.sd.read(&mut self.cdf.txfm_split[ctx.min(20)]) == 1
        };
        let w4 = TX_WIDTH[tx_sz] as usize / 4;
        let h4 = TX_HEIGHT[tx_sz] as usize / 4;
        if split {
            let sub = SPLIT_TX_SIZE[tx_sz] as usize;
            let sw = TX_WIDTH[sub] as usize / 4;
            let sh = TX_HEIGHT[sub] as usize / 4;
            let mut i = 0;
            while i < h4 {
                let mut j = 0;
                while j < w4 {
                    self.read_var_tx_size(row + i, col + j, sub, depth + 1);
                    j += sw;
                }
                i += sh;
            }
        } else {
            for i in 0..h4 {
                for j in 0..w4 {
                    self.mi.at_mut(row + i, col + j).inter_tx_size = tx_sz as u8;
                }
            }
            self.b.tx_size = tx_sz;
        }
    }

    /// inter_frame_mode_info (5.11.18).
    fn inter_frame_mode_info(&mut self) -> Result<(), Error> {
        let h = self.f.hdr;
        self.b.use_intrabc = false;
        {
            let b = &mut self.b;
            let (r, c) = (b.mi_row, b.mi_col);
            let l = if b.avail_l { Some(self.mi.at(r, c - 1).ref_frame) } else { None };
            let a = if b.avail_u { Some(self.mi.at(r - 1, c).ref_frame) } else { None };
            b.left_ref_frame = [l.map_or(INTRA_FRAME, |x| x[0]), l.map_or(NONE, |x| x[1])];
            b.above_ref_frame = [a.map_or(INTRA_FRAME, |x| x[0]), a.map_or(NONE, |x| x[1])];
            b.left_intra = b.left_ref_frame[0] <= INTRA_FRAME;
            b.above_intra = b.above_ref_frame[0] <= INTRA_FRAME;
            b.left_single = b.left_ref_frame[1] <= INTRA_FRAME;
            b.above_single = b.above_ref_frame[1] <= INTRA_FRAME;
        }
        self.b.skip = false;
        self.inter_segment_id(true);
        self.read_skip_mode();
        if self.b.skip_mode {
            self.b.skip = true;
        } else {
            self.read_skip();
        }
        if !h.seg_id_pre_skip {
            self.inter_segment_id(false);
        }
        self.b.lossless = h.lossless_array[self.b.segment_id];
        self.read_cdef();
        self.read_delta_qindex();
        self.read_delta_lf();
        self.read_deltas = false;
        self.read_is_inter();
        if self.b.is_inter {
            self.inter_block_mode_info()?;
        } else {
            self.intra_block_mode_info();
        }
        Ok(())
    }

    /// inter_segment_id (5.11.19).
    fn inter_segment_id(&mut self, pre_skip: bool) {
        let h = self.f.hdr;
        if !h.segmentation_enabled {
            self.b.segment_id = 0;
            return;
        }
        let predicted = self.get_segment_id();
        let (r, c, bw4, bh4) = (self.b.mi_row, self.b.mi_col, self.b.bw4, self.b.bh4);
        if h.segmentation_update_map {
            if pre_skip && !h.seg_id_pre_skip {
                self.b.segment_id = 0;
                return;
            }
            if !pre_skip {
                if self.b.skip {
                    for i in 0..bw4 {
                        self.above_seg_pred[c + i] = 0;
                    }
                    for i in 0..bh4 {
                        self.left_seg_pred[r + i] = 0;
                    }
                    self.read_segment_id();
                    return;
                }
            }
            if h.segmentation_temporal_update {
                let ctx = (self.left_seg_pred[r] + self.above_seg_pred[c]) as usize;
                let pred_flag = self.sd.read(&mut self.cdf.segment_id_predicted[ctx]) as u8;
                if pred_flag == 1 {
                    self.b.segment_id = predicted;
                } else {
                    self.read_segment_id();
                }
                for i in 0..bw4 {
                    self.above_seg_pred[c + i] = pred_flag;
                }
                for i in 0..bh4 {
                    self.left_seg_pred[r + i] = pred_flag;
                }
            } else {
                self.read_segment_id();
            }
        } else {
            self.b.segment_id = predicted;
        }
    }

    /// get_segment_id (5.11.21): the smallest of the previous segment map under the block.
    fn get_segment_id(&self) -> usize {
        let f = self.f;
        let b = &self.b;
        let x_mis = (f.mi_cols - b.mi_col).min(b.bw4);
        let y_mis = (f.mi_rows - b.mi_row).min(b.bh4);
        let mut seg = 7u8;
        if let Some(prev) = f.prev_segment_ids {
            for y in 0..y_mis {
                for x in 0..x_mis {
                    seg = seg.min(prev[(b.mi_row + y) * f.mi_cols + b.mi_col + x]);
                }
            }
        } else {
            seg = 0;
        }
        seg as usize
    }

    /// read_is_inter (5.11.20).
    fn read_is_inter(&mut self) {
        let h = self.f.hdr;
        self.b.is_inter = if self.b.skip_mode {
            true
        } else if self.seg_feature_active(SEG_LVL_REF_FRAME) {
            h.feature_data[self.b.segment_id][SEG_LVL_REF_FRAME] != INTRA_FRAME as i32
        } else if self.seg_feature_active(SEG_LVL_GLOBALMV) {
            true
        } else {
            let b = &self.b;
            let ctx = if b.avail_u && b.avail_l {
                if b.left_intra && b.above_intra {
                    3
                } else {
                    (b.left_intra || b.above_intra) as usize
                }
            } else if b.avail_u || b.avail_l {
                2 * (if b.avail_u { b.above_intra } else { b.left_intra }) as usize
            } else {
                0
            };
            self.sd.read(&mut self.cdf.is_inter[ctx]) == 1
        };
    }

    /// intra_block_mode_info (5.11.22).
    fn intra_block_mode_info(&mut self) {
        self.b.ref_frame = [INTRA_FRAME, NONE];
        let ctx = SIZE_GROUP[self.b.mi_size] as usize;
        self.b.y_mode = self.sd.read(&mut self.cdf.y_mode[ctx]) as u8;
        self.intra_angle_info_y();
        if self.b.has_chroma {
            self.read_uv_mode();
        }
        self.b.palette_size_y = 0;
        self.b.palette_size_uv = 0;
        let bs = self.b.mi_size;
        if bs >= BLOCK_8X8 && block_width(bs) <= 64 && block_height(bs) <= 64 && self.f.hdr.allow_screen_content_tools {
            self.palette_mode_info();
        }
        self.filter_intra_mode_info();
    }

    /// inter_block_mode_info (5.11.23).
    fn inter_block_mode_info(&mut self) -> Result<(), Error> {
        let f = self.f;
        self.b.palette_size_y = 0;
        self.b.palette_size_uv = 0;
        self.read_ref_frames();
        let is_compound = self.b.ref_frame[1] > INTRA_FRAME;
        self.find_mv_stack(is_compound)?;
        if self.b.skip_mode {
            self.b.y_mode = NEAREST_NEARESTMV;
        } else if self.seg_feature_active(SEG_LVL_SKIP) || self.seg_feature_active(SEG_LVL_GLOBALMV) {
            self.b.y_mode = GLOBALMV;
        } else if is_compound {
            let ctx = COMPOUND_MODE_CTX_MAP[self.stack.ref_mv_context >> 1][self.stack.new_mv_context.min(4)] as usize;
            self.b.y_mode = NEAREST_NEARESTMV + self.sd.read(&mut self.cdf.compound_mode[ctx]) as u8;
        } else {
            let new_mv = self.sd.read(&mut self.cdf.new_mv[self.stack.new_mv_context]);
            if new_mv == 0 {
                self.b.y_mode = NEWMV;
            } else {
                let zero_mv = self.sd.read(&mut self.cdf.zero_mv[self.stack.zero_mv_context]);
                if zero_mv == 0 {
                    self.b.y_mode = GLOBALMV;
                } else {
                    let ref_mv = self.sd.read(&mut self.cdf.ref_mv[self.stack.ref_mv_context]);
                    self.b.y_mode = if ref_mv == 0 { NEARESTMV } else { NEARMV };
                }
            }
        }
        self.b.ref_mv_idx = 0;
        let ym = self.b.y_mode;
        if ym == NEWMV || ym == NEW_NEWMV {
            for idx in 0..2 {
                if self.stack.num_mv_found > idx + 1 {
                    let ctx = self.stack.drl_ctx_stack[idx];
                    let drl = self.sd.read(&mut self.cdf.drl_mode[ctx]);
                    if drl == 0 {
                        self.b.ref_mv_idx = idx;
                        break;
                    }
                    self.b.ref_mv_idx = idx + 1;
                }
            }
        } else if ym == NEARMV || ym == NEAR_NEARMV || ym == NEAR_NEWMV || ym == NEW_NEARMV {
            self.b.ref_mv_idx = 1;
            for idx in 1..3 {
                if self.stack.num_mv_found > idx + 1 {
                    let ctx = self.stack.drl_ctx_stack[idx];
                    let drl = self.sd.read(&mut self.cdf.drl_mode[ctx]);
                    if drl == 0 {
                        self.b.ref_mv_idx = idx;
                        break;
                    }
                    self.b.ref_mv_idx = idx + 1;
                }
            }
        }
        self.assign_mv(is_compound)?;
        self.read_interintra_mode(is_compound);
        self.read_motion_mode(is_compound);
        self.read_compound_type(is_compound);
        if f.hdr.interpolation_filter == SWITCHABLE {
            let dirs = if f.seq.enable_dual_filter { 2 } else { 1 };
            for dir in 0..dirs {
                if self.needs_interp_filter() {
                    let ctx = self.interp_filter_ctx(dir);
                    self.b.interp_filter[dir] = self.sd.read(&mut self.cdf.interp_filter[ctx]) as u8;
                } else {
                    self.b.interp_filter[dir] = EIGHTTAP;
                }
            }
            if !f.seq.enable_dual_filter {
                self.b.interp_filter[1] = self.b.interp_filter[0];
            }
        } else {
            self.b.interp_filter = [f.hdr.interpolation_filter; 2];
        }
        Ok(())
    }

    /// needs_interp_filter (5.11.23).
    fn needs_interp_filter(&self) -> bool {
        let b = &self.b;
        let h = self.f.hdr;
        let large = block_width(b.mi_size).min(block_height(b.mi_size)) >= 8;
        if b.skip_mode || b.motion_mode == LOCALWARP {
            false
        } else if large && b.y_mode == GLOBALMV {
            h.gm_type[b.ref_frame[0] as usize] == TRANSLATION
        } else if large && b.y_mode == GLOBAL_GLOBALMV {
            h.gm_type[b.ref_frame[0] as usize] == TRANSLATION || h.gm_type[b.ref_frame[1] as usize] == TRANSLATION
        } else {
            true
        }
    }

    /// The interp_filter context (8.3.2).
    fn interp_filter_ctx(&self, dir: usize) -> usize {
        let b = &self.b;
        let mut ctx = ((dir & 1) * 2 + (b.ref_frame[1] > INTRA_FRAME) as usize) * 4;
        let mut left_type = 3;
        let mut above_type = 3;
        if b.avail_l {
            let m = self.mi.at(b.mi_row, b.mi_col - 1);
            if m.ref_frame[0] == b.ref_frame[0] || m.ref_frame[1] == b.ref_frame[0] {
                left_type = m.interp_filter[dir] as usize;
            }
        }
        if b.avail_u {
            let m = self.mi.at(b.mi_row - 1, b.mi_col);
            if m.ref_frame[0] == b.ref_frame[0] || m.ref_frame[1] == b.ref_frame[0] {
                above_type = m.interp_filter[dir] as usize;
            }
        }
        if left_type == above_type {
            ctx += left_type;
        } else if left_type == 3 {
            ctx += above_type;
        } else if above_type == 3 {
            ctx += left_type;
        } else {
            ctx += 3;
        }
        ctx
    }

    /// filter_intra_mode_info (5.11.24).
    fn filter_intra_mode_info(&mut self) {
        self.b.use_filter_intra = false;
        let bs = self.b.mi_size;
        if self.f.seq.enable_filter_intra && self.b.y_mode == DC_PRED && self.b.palette_size_y == 0 && block_width(bs).max(block_height(bs)) <= 32 {
            self.b.use_filter_intra = self.sd.read(&mut self.cdf.filter_intra[bs]) == 1;
            if self.b.use_filter_intra {
                self.b.filter_intra_mode = self.sd.read(&mut self.cdf.filter_intra_mode);
            }
        }
    }

    /// count_refs (8.3.2).
    fn count_refs(&self, frame_type: i8) -> u32 {
        let b = &self.b;
        let mut c = 0;
        if b.avail_u {
            c += (b.above_ref_frame[0] == frame_type) as u32 + (b.above_ref_frame[1] == frame_type) as u32;
        }
        if b.avail_l {
            c += (b.left_ref_frame[0] == frame_type) as u32 + (b.left_ref_frame[1] == frame_type) as u32;
        }
        c
    }

    fn ref_ctx(&self, a: &[i8], bb: &[i8]) -> usize {
        let c0: u32 = a.iter().map(|&x| self.count_refs(x)).sum();
        let c1: u32 = bb.iter().map(|&x| self.count_refs(x)).sum();
        ref_count_ctx(c0, c1)
    }

    // the reference contexts, as 8.3.2 names them
    fn c_comp_ref(&self) -> usize {
        self.ref_ctx(&[LAST_FRAME, LAST2_FRAME], &[LAST3_FRAME, GOLDEN_FRAME])
    }
    fn c_comp_ref_p1(&self) -> usize {
        self.ref_ctx(&[LAST_FRAME], &[LAST2_FRAME])
    }
    fn c_comp_ref_p2(&self) -> usize {
        self.ref_ctx(&[LAST3_FRAME], &[GOLDEN_FRAME])
    }
    fn c_comp_bwdref(&self) -> usize {
        self.ref_ctx(&[BWDREF_FRAME, ALTREF2_FRAME], &[ALTREF_FRAME])
    }
    fn c_comp_bwdref_p1(&self) -> usize {
        self.ref_ctx(&[BWDREF_FRAME], &[ALTREF2_FRAME])
    }
    fn c_single_p1(&self) -> usize {
        self.ref_ctx(&[LAST_FRAME, LAST2_FRAME, LAST3_FRAME, GOLDEN_FRAME], &[BWDREF_FRAME, ALTREF2_FRAME, ALTREF_FRAME])
    }
    fn c_uni_p1(&self) -> usize {
        self.ref_ctx(&[LAST2_FRAME], &[LAST3_FRAME, GOLDEN_FRAME])
    }

    /// read_ref_frames (5.11.25).
    fn read_ref_frames(&mut self) {
        let h = self.f.hdr;
        if self.b.skip_mode {
            self.b.ref_frame = h.skip_mode_frame;
            return;
        }
        if self.seg_feature_active(SEG_LVL_REF_FRAME) {
            self.b.ref_frame = [h.feature_data[self.b.segment_id][SEG_LVL_REF_FRAME] as i8, NONE];
            return;
        }
        if self.seg_feature_active(SEG_LVL_SKIP) || self.seg_feature_active(SEG_LVL_GLOBALMV) {
            self.b.ref_frame = [LAST_FRAME, NONE];
            return;
        }
        let (bw4, bh4) = (self.b.bw4, self.b.bh4);
        let compound = if h.reference_select && bw4.min(bh4) >= 2 {
            let ctx = self.comp_mode_ctx();
            self.sd.read(&mut self.cdf.comp_mode[ctx]) == 1
        } else {
            false
        };
        if compound {
            let ctx = self.comp_ref_type_ctx();
            let unidir = self.sd.read(&mut self.cdf.comp_ref_type[ctx]) == 0;
            if unidir {
                let ctx = self.c_single_p1();
                if self.sd.read(&mut self.cdf.uni_comp_ref[ctx][0]) == 1 {
                    self.b.ref_frame = [BWDREF_FRAME, ALTREF_FRAME];
                } else {
                    let ctx = self.c_uni_p1();
                    if self.sd.read(&mut self.cdf.uni_comp_ref[ctx][1]) == 1 {
                        let ctx = self.c_comp_ref_p2();
                        if self.sd.read(&mut self.cdf.uni_comp_ref[ctx][2]) == 1 {
                            self.b.ref_frame = [LAST_FRAME, GOLDEN_FRAME];
                        } else {
                            self.b.ref_frame = [LAST_FRAME, LAST3_FRAME];
                        }
                    } else {
                        self.b.ref_frame = [LAST_FRAME, LAST2_FRAME];
                    }
                }
            } else {
                let ctx = self.c_comp_ref();
                if self.sd.read(&mut self.cdf.comp_ref[ctx][0]) == 0 {
                    let ctx = self.c_comp_ref_p1();
                    let p1 = self.sd.read(&mut self.cdf.comp_ref[ctx][1]) == 1;
                    self.b.ref_frame[0] = if p1 { LAST2_FRAME } else { LAST_FRAME };
                } else {
                    let ctx = self.c_comp_ref_p2();
                    let p2 = self.sd.read(&mut self.cdf.comp_ref[ctx][2]) == 1;
                    self.b.ref_frame[0] = if p2 { GOLDEN_FRAME } else { LAST3_FRAME };
                }
                let ctx = self.c_comp_bwdref();
                if self.sd.read(&mut self.cdf.comp_bwd_ref[ctx][0]) == 0 {
                    let ctx = self.c_comp_bwdref_p1();
                    let p1 = self.sd.read(&mut self.cdf.comp_bwd_ref[ctx][1]) == 1;
                    self.b.ref_frame[1] = if p1 { ALTREF2_FRAME } else { BWDREF_FRAME };
                } else {
                    self.b.ref_frame[1] = ALTREF_FRAME;
                }
            }
        } else {
            let ctx = self.c_single_p1();
            if self.sd.read(&mut self.cdf.single_ref[ctx][0]) == 1 {
                let ctx = self.c_comp_bwdref();
                if self.sd.read(&mut self.cdf.single_ref[ctx][1]) == 0 {
                    let ctx = self.c_comp_bwdref_p1();
                    let p6 = self.sd.read(&mut self.cdf.single_ref[ctx][5]) == 1;
                    self.b.ref_frame[0] = if p6 { ALTREF2_FRAME } else { BWDREF_FRAME };
                } else {
                    self.b.ref_frame[0] = ALTREF_FRAME;
                }
            } else {
                let ctx = self.c_comp_ref();
                if self.sd.read(&mut self.cdf.single_ref[ctx][2]) == 1 {
                    let ctx = self.c_comp_ref_p2();
                    let p5 = self.sd.read(&mut self.cdf.single_ref[ctx][4]) == 1;
                    self.b.ref_frame[0] = if p5 { GOLDEN_FRAME } else { LAST3_FRAME };
                } else {
                    let ctx = self.c_comp_ref_p1();
                    let p4 = self.sd.read(&mut self.cdf.single_ref[ctx][3]) == 1;
                    self.b.ref_frame[0] = if p4 { LAST2_FRAME } else { LAST_FRAME };
                }
            }
            self.b.ref_frame[1] = NONE;
        }
    }

    /// The comp_mode context (8.3.2).
    fn comp_mode_ctx(&self) -> usize {
        let b = &self.b;
        let back = |r: i8| (BWDREF_FRAME..=ALTREF_FRAME).contains(&r);
        if b.avail_u && b.avail_l {
            if b.above_single && b.left_single {
                (back(b.above_ref_frame[0]) ^ back(b.left_ref_frame[0])) as usize
            } else if b.above_single {
                2 + (back(b.above_ref_frame[0]) || b.above_intra) as usize
            } else if b.left_single {
                2 + (back(b.left_ref_frame[0]) || b.left_intra) as usize
            } else {
                4
            }
        } else if b.avail_u {
            if b.above_single {
                back(b.above_ref_frame[0]) as usize
            } else {
                3
            }
        } else if b.avail_l {
            if b.left_single {
                back(b.left_ref_frame[0]) as usize
            } else {
                3
            }
        } else {
            1
        }
    }

    /// The comp_ref_type context (8.3.2).
    fn comp_ref_type_ctx(&self) -> usize {
        let b = &self.b;
        let (above0, above1) = (b.above_ref_frame[0], b.above_ref_frame[1]);
        let (left0, left1) = (b.left_ref_frame[0], b.left_ref_frame[1]);
        let same = |a: i8, c: i8| (a >= BWDREF_FRAME) == (c >= BWDREF_FRAME);
        let above_comp = b.avail_u && !b.above_intra && !b.above_single;
        let left_comp = b.avail_l && !b.left_intra && !b.left_single;
        let above_uni = above_comp && same(above0, above1);
        let left_uni = left_comp && same(left0, left1);
        if b.avail_u && !b.above_intra && b.avail_l && !b.left_intra {
            let samedir = same(above0, left0) as usize;
            if !above_comp && !left_comp {
                1 + 2 * samedir
            } else if !above_comp {
                if !left_uni {
                    1
                } else {
                    3 + samedir
                }
            } else if !left_comp {
                if !above_uni {
                    1
                } else {
                    3 + samedir
                }
            } else if !above_uni && !left_uni {
                0
            } else if !above_uni || !left_uni {
                2
            } else {
                3 + ((above0 == BWDREF_FRAME) == (left0 == BWDREF_FRAME)) as usize
            }
        } else if b.avail_u && b.avail_l {
            if above_comp {
                1 + 2 * above_uni as usize
            } else if left_comp {
                1 + 2 * left_uni as usize
            } else {
                2
            }
        } else if above_comp {
            4 * above_uni as usize
        } else if left_comp {
            4 * left_uni as usize
        } else {
            2
        }
    }

    /// assign_mv (5.11.26).
    fn assign_mv(&mut self, is_compound: bool) -> Result<(), Error> {
        let f = self.f;
        let mut pred_mv = [[0i32; 2]; 2];
        for i in 0..1 + is_compound as usize {
            let comp_mode = if self.b.use_intrabc { NEWMV } else { self.get_mode(i) };
            if self.b.use_intrabc {
                pred_mv[0] = self.stack.ref_stack_mv[0][0];
                if pred_mv[0] == [0, 0] {
                    pred_mv[0] = self.stack.ref_stack_mv[1][0];
                }
                if pred_mv[0] == [0, 0] {
                    let sb4 = f.sb_size4 as i32;
                    if (self.b.mi_row as i32) - sb4 < self.mi_row_start as i32 {
                        pred_mv[0] = [0, -(sb4 * 4 + INTRABC_DELAY_PIXELS) * 8];
                    } else {
                        pred_mv[0] = [-(sb4 * 4 * 8), 0];
                    }
                }
            } else if comp_mode == GLOBALMV {
                pred_mv[i] = self.stack.global_mvs[i];
            } else {
                let mut pos = if comp_mode == NEARESTMV { 0 } else { self.b.ref_mv_idx };
                if comp_mode == NEWMV && self.stack.num_mv_found <= 1 {
                    pos = 0;
                }
                pred_mv[i] = self.stack.ref_stack_mv[pos][i];
            }
            if comp_mode == NEWMV {
                let diff = self.read_mv();
                self.b.mv[i] = [pred_mv[i][0] + diff[0], pred_mv[i][1] + diff[1]];
            } else {
                self.b.mv[i] = pred_mv[i];
            }
        }
        if self.b.use_intrabc {
            self.check_intrabc_mv()?;
        }
        for i in 0..1 + is_compound as usize {
            for c in 0..2 {
                if !(-(1 << 14)..(1 << 14)).contains(&self.b.mv[i][c]) {
                    return Err(Error::Bad("an AV1 motion vector out of range"));
                }
            }
        }
        Ok(())
    }

    /// get_mode (5.11.30).
    fn get_mode(&self, ref_list: usize) -> u8 {
        let y = self.b.y_mode;
        if ref_list == 0 {
            if y < NEAREST_NEARESTMV {
                y
            } else if y == NEW_NEWMV || y == NEW_NEARESTMV || y == NEW_NEARMV {
                NEWMV
            } else if y == NEAREST_NEARESTMV || y == NEAREST_NEWMV {
                NEARESTMV
            } else if y == NEAR_NEARMV || y == NEAR_NEWMV {
                NEARMV
            } else {
                GLOBALMV
            }
        } else if y == NEW_NEWMV || y == NEAREST_NEWMV || y == NEAR_NEWMV {
            NEWMV
        } else if y == NEAREST_NEARESTMV || y == NEW_NEARESTMV {
            NEARESTMV
        } else if y == NEAR_NEARMV || y == NEW_NEARMV {
            NEARMV
        } else {
            GLOBALMV
        }
    }

    /// read_mv (5.11.31): the difference read.
    fn read_mv(&mut self) -> [i32; 2] {
        let mut diff = [0i32; 2];
        let ctx = if self.b.use_intrabc { MV_INTRABC_CONTEXT } else { 0 };
        let joint = self.sd.read(&mut self.cdf.mv_joint[ctx]);
        if joint == MV_JOINT_HZVNZ || joint == MV_JOINT_HNZVNZ {
            diff[0] = self.read_mv_component(ctx, 0);
        }
        if joint == MV_JOINT_HNZVZ || joint == MV_JOINT_HNZVNZ {
            diff[1] = self.read_mv_component(ctx, 1);
        }
        diff
    }

    /// read_mv_component (5.11.32).
    fn read_mv_component(&mut self, ctx: usize, comp: usize) -> i32 {
        let h = self.f.hdr;
        let sign = self.sd.read(&mut self.cdf.mv_sign[ctx][comp]);
        let class = self.sd.read(&mut self.cdf.mv_class[ctx][comp]);
        let mag;
        if class == 0 {
            let bit = self.sd.read(&mut self.cdf.mv_class0_bit[ctx][comp]) as i32;
            let fr = if h.force_integer_mv { 3 } else { self.sd.read(&mut self.cdf.mv_class0_fr[ctx][comp][bit as usize]) as i32 };
            let hp = if h.allow_high_precision_mv { self.sd.read(&mut self.cdf.mv_class0_hp[ctx][comp]) as i32 } else { 1 };
            mag = ((bit << 3) | (fr << 1) | hp) + 1;
        } else {
            let mut d = 0i32;
            for i in 0..class {
                let bit = self.sd.read(&mut self.cdf.mv_bit[ctx][comp][i]) as i32;
                d |= bit << i;
            }
            let base = CLASS0_SIZE << (class + 2);
            let fr = if h.force_integer_mv { 3 } else { self.sd.read(&mut self.cdf.mv_fr[ctx][comp]) as i32 };
            let hp = if h.allow_high_precision_mv { self.sd.read(&mut self.cdf.mv_hp[ctx][comp]) as i32 } else { 1 };
            mag = base + ((d << 3) | (fr << 1) | hp) + 1;
        }
        if sign == 1 {
            -mag
        } else {
            mag
        }
    }

    /// read_motion_mode (5.11.27).
    fn read_motion_mode(&mut self, is_compound: bool) {
        let f = self.f;
        let h = f.hdr;
        self.b.motion_mode = SIMPLE;
        let b = &self.b;
        if b.skip_mode || !h.is_motion_mode_switchable || block_width(b.mi_size).min(block_height(b.mi_size)) < 8 {
            return;
        }
        if !h.force_integer_mv && (b.y_mode == GLOBALMV || b.y_mode == GLOBAL_GLOBALMV) && h.gm_type[b.ref_frame[0] as usize] > TRANSLATION {
            return;
        }
        if is_compound || b.ref_frame[1] == INTRA_FRAME || !self.has_overlappable_candidates() {
            return;
        }
        self.find_warp_samples();
        let bs = self.b.mi_size;
        if h.force_integer_mv || self.warp.num_samples == 0 || !h.allow_warped_motion || f.is_scaled(self.b.ref_frame[0]) {
            let obmc = self.sd.read(&mut self.cdf.use_obmc[bs]) == 1;
            self.b.motion_mode = if obmc { OBMC } else { SIMPLE };
        } else {
            self.b.motion_mode = self.sd.read(&mut self.cdf.motion_mode[bs]) as u8;
        }
    }

    /// read_interintra_mode (5.11.28).
    fn read_interintra_mode(&mut self, is_compound: bool) {
        let f = self.f;
        let bs = self.b.mi_size;
        self.b.interintra = false;
        if !self.b.skip_mode && f.seq.enable_interintra_compound && !is_compound && (BLOCK_8X8..=BLOCK_32X32).contains(&bs) {
            let ctx = SIZE_GROUP[bs] as usize - 1;
            self.b.interintra = self.sd.read(&mut self.cdf.inter_intra[ctx]) == 1;
            if self.b.interintra {
                self.b.interintra_mode = self.sd.read(&mut self.cdf.inter_intra_mode[ctx]) as u8;
                self.b.ref_frame[1] = INTRA_FRAME;
                self.b.angle_delta_y = 0;
                self.b.angle_delta_uv = 0;
                self.b.use_filter_intra = false;
                self.b.wedge_interintra = self.sd.read(&mut self.cdf.wedge_inter_intra[bs]) == 1;
                if self.b.wedge_interintra {
                    self.b.wedge_index = self.sd.read(&mut self.cdf.wedge_index[bs]);
                    self.b.wedge_sign = 0;
                }
            }
        }
    }

    /// read_compound_type (5.11.29).
    fn read_compound_type(&mut self, is_compound: bool) {
        let f = self.f;
        let h = f.hdr;
        self.b.comp_group_idx = 0;
        self.b.compound_idx = 1;
        if self.b.skip_mode {
            self.b.compound_type = COMPOUND_AVERAGE;
            return;
        }
        if is_compound {
            let bs = self.b.mi_size;
            let n = WEDGE_BITS[bs];
            if f.seq.enable_masked_compound {
                let ctx = self.comp_group_idx_ctx();
                self.b.comp_group_idx = self.sd.read(&mut self.cdf.comp_group_idx[ctx]) as u8;
            }
            if self.b.comp_group_idx == 0 {
                if f.seq.enable_jnt_comp {
                    let ctx = self.compound_idx_ctx();
                    self.b.compound_idx = self.sd.read(&mut self.cdf.compound_idx[ctx]) as u8;
                    self.b.compound_type = if self.b.compound_idx == 1 { COMPOUND_AVERAGE } else { COMPOUND_DISTANCE };
                } else {
                    self.b.compound_type = COMPOUND_AVERAGE;
                }
            } else if n == 0 {
                self.b.compound_type = COMPOUND_DIFFWTD;
            } else {
                self.b.compound_type = self.sd.read(&mut self.cdf.compound_type[bs]) as u8;
            }
            if self.b.compound_type == COMPOUND_WEDGE {
                self.b.wedge_index = self.sd.read(&mut self.cdf.wedge_index[bs]);
                self.b.wedge_sign = self.sd.literal(1) as usize;
            } else if self.b.compound_type == COMPOUND_DIFFWTD {
                self.b.mask_type = self.sd.literal(1) as usize;
            }
        } else if self.b.interintra {
            self.b.compound_type = if self.b.wedge_interintra { COMPOUND_WEDGE } else { COMPOUND_INTRA };
        } else {
            self.b.compound_type = COMPOUND_AVERAGE;
        }
        let _ = h;
    }

    /// The comp_group_idx context (8.3.2).
    fn comp_group_idx_ctx(&self) -> usize {
        let b = &self.b;
        let mut ctx = 0;
        if b.avail_u {
            if !b.above_single {
                ctx += self.mi.at(b.mi_row - 1, b.mi_col).comp_group_idx as usize;
            } else if b.above_ref_frame[0] == ALTREF_FRAME {
                ctx += 3;
            }
        }
        if b.avail_l {
            if !b.left_single {
                ctx += self.mi.at(b.mi_row, b.mi_col - 1).comp_group_idx as usize;
            } else if b.left_ref_frame[0] == ALTREF_FRAME {
                ctx += 3;
            }
        }
        ctx.min(5)
    }

    /// The compound_idx context (8.3.2).
    fn compound_idx_ctx(&self) -> usize {
        let f = self.f;
        let h = f.hdr;
        let b = &self.b;
        let fwd = super::header::FrameHeader::relative_dist(f.seq, h.order_hints[b.ref_frame[0] as usize], h.order_hint).abs();
        let bck = super::header::FrameHeader::relative_dist(f.seq, h.order_hints[b.ref_frame[1] as usize], h.order_hint).abs();
        let mut ctx = if fwd == bck { 3 } else { 0 };
        if b.avail_u {
            if !b.above_single {
                ctx += self.mi.at(b.mi_row - 1, b.mi_col).compound_idx as usize;
            } else if b.above_ref_frame[0] == ALTREF_FRAME {
                ctx += 1;
            }
        }
        if b.avail_l {
            if !b.left_single {
                ctx += self.mi.at(b.mi_row, b.mi_col - 1).compound_idx as usize;
            } else if b.left_ref_frame[0] == ALTREF_FRAME {
                ctx += 1;
            }
        }
        ctx.min(5)
    }

    /// intra_angle_info_y (5.11.42).
    fn intra_angle_info_y(&mut self) {
        self.b.angle_delta_y = 0;
        if self.b.mi_size >= BLOCK_8X8 && is_directional_mode(self.b.y_mode) {
            let s = self.sd.read(&mut self.cdf.angle_delta[(self.b.y_mode - V_PRED) as usize]) as i32;
            self.b.angle_delta_y = s - MAX_ANGLE_DELTA;
        }
    }

    /// intra_angle_info_uv (5.11.43).
    fn intra_angle_info_uv(&mut self) {
        self.b.angle_delta_uv = 0;
        if self.b.mi_size >= BLOCK_8X8 && is_directional_mode(self.b.uv_mode) {
            let s = self.sd.read(&mut self.cdf.angle_delta[(self.b.uv_mode - V_PRED) as usize]) as i32;
            self.b.angle_delta_uv = s - MAX_ANGLE_DELTA;
        }
    }

    /// read_cfl_alphas (5.11.45).
    fn read_cfl_alphas(&mut self) {
        let signs = self.sd.read(&mut self.cdf.cfl_sign) as i32;
        let sign_u = (signs + 1) / 3;
        let sign_v = (signs + 1) % 3;
        self.b.cfl_alpha_u = if sign_u != 0 {
            let ctx = ((sign_u - 1) * 3 + sign_v) as usize;
            let a = 1 + self.sd.read(&mut self.cdf.cfl_alpha[ctx]) as i32;
            if sign_u == 1 {
                -a
            } else {
                a
            }
        } else {
            0
        };
        self.b.cfl_alpha_v = if sign_v != 0 {
            let ctx = ((sign_v - 1) * 3 + sign_u) as usize;
            let a = 1 + self.sd.read(&mut self.cdf.cfl_alpha[ctx]) as i32;
            if sign_v == 1 {
                -a
            } else {
                a
            }
        } else {
            0
        };
    }

    /// palette_mode_info (5.11.46).
    fn palette_mode_info(&mut self) {
        let f = self.f;
        let bd = f.bit_depth;
        let bs = self.b.mi_size;
        let bsize_ctx = (MI_WIDTH_LOG2[bs] + MI_HEIGHT_LOG2[bs] - 2) as usize;
        let (r, c) = (self.b.mi_row, self.b.mi_col);
        if self.b.y_mode == DC_PRED {
            let mut ctx = 0;
            if self.b.avail_u && self.mi.at(r - 1, c).palette_size[0] > 0 {
                ctx += 1;
            }
            if self.b.avail_l && self.mi.at(r, c - 1).palette_size[0] > 0 {
                ctx += 1;
            }
            let has = self.sd.read(&mut self.cdf.palette_y_mode[bsize_ctx][ctx]) == 1;
            if has {
                let n = self.sd.read(&mut self.cdf.palette_y_size[bsize_ctx]) + 2;
                self.b.palette_size_y = n;
                let cache = self.get_palette_cache(0);
                let mut colors = [0u16; 8];
                let mut idx = 0;
                for &cv in &cache {
                    if idx >= n {
                        break;
                    }
                    if self.sd.literal(1) == 1 {
                        colors[idx] = cv;
                        idx += 1;
                    }
                }
                if idx < n {
                    colors[idx] = self.sd.literal(bd) as u16;
                    idx += 1;
                }
                let mut palette_bits = 0;
                if idx < n {
                    let min_bits = bd - 3;
                    palette_bits = min_bits + self.sd.literal(2);
                }
                while idx < n {
                    let delta = self.sd.literal(palette_bits) as i32 + 1;
                    let v = (colors[idx - 1] as i32 + delta).min((1 << bd) - 1);
                    colors[idx] = v as u16;
                    let range = (1i32 << bd) - v - 1;
                    palette_bits = palette_bits.min(ceil_log2(range));
                    idx += 1;
                }
                colors[..n].sort_unstable();
                self.b.palette_colors_y = colors;
            }
        }
        if self.b.has_chroma && self.b.uv_mode == DC_PRED {
            let ctx = (self.b.palette_size_y > 0) as usize;
            let has = self.sd.read(&mut self.cdf.palette_uv_mode[ctx]) == 1;
            if has {
                let n = self.sd.read(&mut self.cdf.palette_uv_size[bsize_ctx]) + 2;
                self.b.palette_size_uv = n;
                let cache = self.get_palette_cache(1);
                let mut colors = [0u16; 8];
                let mut idx = 0;
                for &cv in &cache {
                    if idx >= n {
                        break;
                    }
                    if self.sd.literal(1) == 1 {
                        colors[idx] = cv;
                        idx += 1;
                    }
                }
                if idx < n {
                    colors[idx] = self.sd.literal(bd) as u16;
                    idx += 1;
                }
                let mut palette_bits = 0;
                if idx < n {
                    let min_bits = bd - 3;
                    palette_bits = min_bits + self.sd.literal(2);
                }
                while idx < n {
                    let delta = self.sd.literal(palette_bits) as i32;
                    let v = (colors[idx - 1] as i32 + delta).min((1 << bd) - 1);
                    colors[idx] = v as u16;
                    let range = (1i32 << bd) - v;
                    palette_bits = palette_bits.min(ceil_log2(range));
                    idx += 1;
                }
                colors[..n].sort_unstable();
                self.b.palette_colors_u = colors;
                // v
                let mut vcol = [0u16; 8];
                if self.sd.literal(1) == 1 {
                    let min_bits = bd - 4;
                    let max_val = 1i32 << bd;
                    let bits = min_bits + self.sd.literal(2);
                    vcol[0] = self.sd.literal(bd) as u16;
                    for idx in 1..n {
                        let mut delta = self.sd.literal(bits) as i32;
                        if delta != 0 && self.sd.literal(1) == 1 {
                            delta = -delta;
                        }
                        let mut val = vcol[idx - 1] as i32 + delta;
                        if val < 0 {
                            val += max_val;
                        }
                        if val >= max_val {
                            val -= max_val;
                        }
                        vcol[idx] = val.clamp(0, (1 << bd) - 1) as u16;
                    }
                } else {
                    for v in vcol.iter_mut().take(n) {
                        *v = self.sd.literal(bd) as u16;
                    }
                }
                self.b.palette_colors_v = vcol;
            }
        }
    }

    /// get_palette_cache (5.11.46): the above and left palettes merged, sorted, no repeats.
    fn get_palette_cache(&self, plane: usize) -> Vec<u16> {
        let b = &self.b;
        let (r, c) = (b.mi_row, b.mi_col);
        let above_n = if (r * 4) % 64 != 0 { self.mi.at(r - 1, c).palette_size[plane] as usize } else { 0 };
        let left_n = if b.avail_l { self.mi.at(r, c - 1).palette_size[plane] as usize } else { 0 };
        let above = &self.above_pal[plane][c][..above_n];
        let left = &self.left_pal[plane][r][..left_n];
        let (mut ai, mut li) = (0, 0);
        let mut out: Vec<u16> = Vec::with_capacity(16);
        while ai < above_n && li < left_n {
            let (ac, lc) = (above[ai], left[li]);
            if lc < ac {
                if out.last() != Some(&lc) {
                    out.push(lc);
                }
                li += 1;
            } else {
                if out.last() != Some(&ac) {
                    out.push(ac);
                }
                ai += 1;
                if lc == ac {
                    li += 1;
                }
            }
        }
        for &v in &above[ai..] {
            if out.last() != Some(&v) {
                out.push(v);
            }
        }
        for &v in &left[li..] {
            if out.last() != Some(&v) {
                out.push(v);
            }
        }
        out
    }

    /// palette_tokens (5.11.49).
    fn palette_tokens(&mut self) {
        let f = self.f;
        let b = &self.b;
        let mut block_h = block_height(b.mi_size);
        let mut block_w = block_width(b.mi_size);
        let mut on_h = block_h.min((f.mi_rows - b.mi_row) * 4);
        let mut on_w = block_w.min((f.mi_cols - b.mi_col) * 4);
        if b.palette_size_y > 0 {
            let n = b.palette_size_y;
            let mut map = std::mem::take(&mut self.color_map_y);
            self.read_color_map(&mut map, n, block_w, block_h, on_w, on_h, 0);
            self.color_map_y = map;
        }
        let b = &self.b;
        if b.palette_size_uv > 0 {
            let n = b.palette_size_uv;
            block_h >>= f.ssy as usize;
            block_w >>= f.ssx as usize;
            on_h >>= f.ssy as usize;
            on_w >>= f.ssx as usize;
            if block_w < 4 {
                block_w += 2;
                on_w += 2;
            }
            if block_h < 4 {
                block_h += 2;
                on_h += 2;
            }
            let mut map = std::mem::take(&mut self.color_map_uv);
            self.read_color_map(&mut map, n, block_w, block_h, on_w, on_h, 1);
            self.color_map_uv = map;
        }
    }

    /// A color map read in wavefront order (5.11.49), its stride 64.
    #[allow(clippy::too_many_arguments)]
    fn read_color_map(&mut self, map: &mut [u8], n: usize, block_w: usize, block_h: usize, on_w: usize, on_h: usize, plane: usize) {
        const S: usize = 64;
        map[0] = self.sd.ns(n as u32) as u8;
        for i in 1..(on_h + on_w - 1) {
            let jmax = i.min(on_w - 1);
            let jmin = i.saturating_sub(on_h - 1);
            let mut j = jmax as isize;
            while j >= jmin as isize {
                let ju = j as usize;
                let (order, hash) = palette_color_context(map, S, i - ju, ju, n);
                let ctx = PALETTE_COLOR_CONTEXT[hash] as usize;
                let s = match (plane, n) {
                    (0, 2) => self.sd.read(&mut self.cdf.palette_2_y[ctx]),
                    (0, 3) => self.sd.read(&mut self.cdf.palette_3_y[ctx]),
                    (0, 4) => self.sd.read(&mut self.cdf.palette_4_y[ctx]),
                    (0, 5) => self.sd.read(&mut self.cdf.palette_5_y[ctx]),
                    (0, 6) => self.sd.read(&mut self.cdf.palette_6_y[ctx]),
                    (0, 7) => self.sd.read(&mut self.cdf.palette_7_y[ctx]),
                    (0, _) => self.sd.read(&mut self.cdf.palette_8_y[ctx]),
                    (_, 2) => self.sd.read(&mut self.cdf.palette_2_uv[ctx]),
                    (_, 3) => self.sd.read(&mut self.cdf.palette_3_uv[ctx]),
                    (_, 4) => self.sd.read(&mut self.cdf.palette_4_uv[ctx]),
                    (_, 5) => self.sd.read(&mut self.cdf.palette_5_uv[ctx]),
                    (_, 6) => self.sd.read(&mut self.cdf.palette_6_uv[ctx]),
                    (_, 7) => self.sd.read(&mut self.cdf.palette_7_uv[ctx]),
                    (_, _) => self.sd.read(&mut self.cdf.palette_8_uv[ctx]),
                };
                map[(i - ju) * S + ju] = order[s];
                j -= 1;
            }
        }
        for i in 0..on_h {
            for j in on_w..block_w {
                map[i * S + j] = map[i * S + on_w - 1];
            }
        }
        for i in on_h..block_h {
            for j in 0..block_w {
                map[i * S + j] = map[(on_h - 1) * S + j];
            }
        }
    }

    /// read_cdef (5.11.56).
    fn read_cdef(&mut self) {
        let f = self.f;
        let h = f.hdr;
        if self.b.skip || h.coded_lossless || !f.seq.enable_cdef || h.allow_intrabc {
            return;
        }
        let r = self.b.mi_row & !15;
        let c = self.b.mi_col & !15;
        if self.mi.cdef_at(r, c) == -1 {
            let v = self.sd.literal(h.cdef_bits) as i8;
            let w4 = self.b.bw4;
            let h4 = self.b.bh4;
            let mut i = r;
            while i < r + h4 {
                let mut j = c;
                while j < c + w4 {
                    self.mi.cdef_set(i, j, v);
                    j += 16;
                }
                i += 16;
            }
            self.mi.cdef_set(r, c, v);
        }
    }

    /// read_lr (5.11.57).
    fn read_lr(&mut self, r: usize, c: usize, b_size: usize) {
        let f = self.f;
        let h = f.hdr;
        if h.allow_intrabc {
            return;
        }
        let w = NUM_4X4_BLOCKS_WIDE[b_size] as usize;
        let hh = NUM_4X4_BLOCKS_HIGH[b_size] as usize;
        for plane in 0..f.num_planes {
            if h.frame_restoration_type[plane] != RESTORE_NONE {
                let (sx, sy) = f.ss(plane);
                let unit_size = h.loop_restoration_size[plane];
                let (unit_rows, unit_cols) = f.lr_units(plane);
                let unit_row_start = (r * (4 >> sy)).div_ceil(unit_size);
                let unit_row_end = unit_rows.min(((r + hh) * (4 >> sy)).div_ceil(unit_size));
                let (num, den) = if h.use_superres { ((4 >> sx) * h.superres_denom as usize, unit_size * SUPERRES_NUM as usize) } else { (4 >> sx, unit_size) };
                let unit_col_start = (c * num).div_ceil(den);
                let unit_col_end = unit_cols.min(((c + w) * num).div_ceil(den));
                for ur in unit_row_start..unit_row_end {
                    for uc in unit_col_start..unit_col_end {
                        self.read_lr_unit(plane, ur, uc);
                    }
                }
            }
        }
    }

    /// read_lr_unit (5.11.58).
    fn read_lr_unit(&mut self, plane: usize, unit_row: usize, unit_col: usize) {
        let h = self.f.hdr;
        let kind = match h.frame_restoration_type[plane] {
            RESTORE_WIENER => {
                if self.sd.read(&mut self.cdf.use_wiener) == 1 {
                    RESTORE_WIENER
                } else {
                    RESTORE_NONE
                }
            }
            RESTORE_SGRPROJ => {
                if self.sd.read(&mut self.cdf.use_sgrproj) == 1 {
                    RESTORE_SGRPROJ
                } else {
                    RESTORE_NONE
                }
            }
            _ => match self.sd.read(&mut self.cdf.restoration_type) {
                0 => RESTORE_NONE,
                1 => RESTORE_WIENER,
                _ => RESTORE_SGRPROJ,
            },
        };
        let mut u = LrUnit { plane: plane as u8, row: unit_row as u16, col: unit_col as u16, kind, ..Default::default() };
        if kind == RESTORE_WIENER {
            for pass in 0..2 {
                let first = if plane > 0 { 1 } else { 0 };
                for j in first..3 {
                    let v = self.sd.signed_subexp_with_ref(WIENER_TAPS_MIN[j], WIENER_TAPS_MAX[j] + 1, WIENER_TAPS_K[j] as u32, self.ref_lr_wiener[plane][pass][j]);
                    u.wiener[pass][j] = v;
                    self.ref_lr_wiener[plane][pass][j] = v;
                }
            }
        } else if kind == RESTORE_SGRPROJ {
            let set = self.sd.literal(SGRPROJ_PARAMS_BITS) as usize;
            u.sgr_set = set as u8;
            for i in 0..2 {
                let radius = SGR_PARAMS[set][i * 2];
                let (min, max) = (SGRPROJ_XQD_MIN[i], SGRPROJ_XQD_MAX[i]);
                let v = if radius != 0 {
                    self.sd.signed_subexp_with_ref(min, max + 1, SGRPROJ_PRJ_SUBEXP_K, self.ref_sgr_xqd[plane][i])
                } else if i == 1 {
                    ((1 << SGRPROJ_PRJ_BITS) - self.ref_sgr_xqd[plane][0]).clamp(min, max)
                } else {
                    0
                };
                u.sgr_xqd[i] = v;
                self.ref_sgr_xqd[plane][i] = v;
            }
        }
        self.lr_units.push(u);
    }

    /// residual (5.11.34).
    fn residual(&mut self) -> Result<(), Error> {
        let f = self.f;
        let b = self.b.clone();
        let width_chunks = (block_width(b.mi_size) >> 6).max(1);
        let height_chunks = (block_height(b.mi_size) >> 6).max(1);
        let mi_size_chunk = if width_chunks > 1 || height_chunks > 1 { BLOCK_64X64 } else { b.mi_size };
        for chunk_y in 0..height_chunks {
            for chunk_x in 0..width_chunks {
                let mi_row_chunk = b.mi_row + (chunk_y << 4);
                let mi_col_chunk = b.mi_col + (chunk_x << 4);
                let planes = 1 + if b.has_chroma { 2 } else { 0 };
                for plane in 0..planes {
                    let tx_sz = if b.lossless { TX_4X4 } else { self.get_tx_size(plane, b.tx_size) };
                    let step_x = TX_WIDTH[tx_sz] as usize >> 2;
                    let step_y = TX_HEIGHT[tx_sz] as usize >> 2;
                    let (sx, sy) = f.ss(plane);
                    let plane_sz = SUBSAMPLED_SIZE[mi_size_chunk][sx][sy] as usize;
                    let num4x4_w = NUM_4X4_BLOCKS_WIDE[plane_sz] as usize;
                    let num4x4_h = NUM_4X4_BLOCKS_HIGH[plane_sz] as usize;
                    let base_x = (mi_col_chunk >> sx) * 4;
                    let base_y = (mi_row_chunk >> sy) * 4;
                    if b.is_inter && !b.lossless && plane == 0 {
                        self.transform_tree(base_x, base_y, num4x4_w * 4, num4x4_h * 4)?;
                    } else {
                        let base_x_block = (b.mi_col >> sx) * 4;
                        let base_y_block = (b.mi_row >> sy) * 4;
                        let mut y = 0;
                        while y < num4x4_h {
                            let mut x = 0;
                            while x < num4x4_w {
                                self.transform_block(plane, base_x_block, base_y_block, tx_sz, x + ((chunk_x << 4) >> sx), y + ((chunk_y << 4) >> sy))?;
                                x += step_x;
                            }
                            y += step_y;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// transform_block (5.11.35).
    fn transform_block(&mut self, plane: usize, base_x: usize, base_y: usize, tx_sz: usize, x: usize, y: usize) -> Result<(), Error> {
        let f = self.f;
        let start_x = base_x + 4 * x;
        let start_y = base_y + 4 * y;
        let (sx, sy) = f.ss(plane);
        let row = (start_y << sy) >> 2;
        let col = (start_x << sx) >> 2;
        let sb_mask = f.sb_size4 - 1;
        let sub_row = (row & sb_mask) as isize;
        let sub_col = (col & sb_mask) as isize;
        let step_x = TX_WIDTH[tx_sz] as usize >> 2;
        let step_y = TX_HEIGHT[tx_sz] as usize >> 2;
        let max_x = (f.mi_cols * 4) >> sx;
        let max_y = (f.mi_rows * 4) >> sy;
        if start_x >= max_x || start_y >= max_y {
            return Ok(());
        }
        let b = &self.b;
        if !b.is_inter {
            if (plane == 0 && b.palette_size_y > 0) || (plane != 0 && b.palette_size_uv > 0) {
                self.predict_palette(plane, start_x, start_y, x, y, tx_sz);
            } else {
                let is_cfl = plane > 0 && b.uv_mode == UV_CFL_PRED;
                let mode = if plane == 0 {
                    b.y_mode
                } else if is_cfl {
                    DC_PRED
                } else {
                    b.uv_mode
                };
                let log2w = TX_WIDTH_LOG2[tx_sz] as usize;
                let log2h = TX_HEIGHT_LOG2[tx_sz] as usize;
                let have_left = (if plane == 0 { b.avail_l } else { b.avail_l_chroma }) || x > 0;
                let have_above = (if plane == 0 { b.avail_u } else { b.avail_u_chroma }) || y > 0;
                let have_above_right = self.bd(plane, (sub_row >> sy) - 1, (sub_col >> sx) + step_x as isize);
                let have_below_left = self.bd(plane, (sub_row >> sy) + step_y as isize, (sub_col >> sx) - 1);
                self.predict_intra(plane, start_x, start_y, have_left, have_above, have_above_right, have_below_left, mode, log2w, log2h);
                if is_cfl {
                    self.predict_chroma_from_luma(plane, start_x, start_y, tx_sz);
                }
            }
            if plane == 0 {
                self.b.max_luma_w = start_x + step_x * 4;
                self.b.max_luma_h = start_y + step_y * 4;
            }
        }
        if !self.b.skip {
            let eob = self.coeffs(plane, start_x, start_y, tx_sz);
            if eob > 0 {
                self.reconstruct(plane, start_x, start_y, tx_sz);
            }
        }
        for i in 0..step_y {
            for j in 0..step_x {
                // LoopfilterTxSizes at this plane's 4x4 position
                // (a chroma 4x4 is kept at the luma mi of its top left)
                let rr = ((row >> sy) + i) << sy;
                let cc = ((col >> sx) + j) << sx;
                if rr >= self.mi.r0 && cc >= self.mi.c0 && rr < self.mi.r0 + self.mi.rows && cc < self.mi.c0 + self.mi.cols {
                    self.mi.at_mut(rr, cc).lf_tx[plane] = tx_sz as u8;
                }
                self.set_bd(plane, (sub_row >> sy) + i as isize, (sub_col >> sx) + j as isize, true);
            }
        }
        Ok(())
    }

    /// transform_tree (5.11.36).
    fn transform_tree(&mut self, start_x: usize, start_y: usize, w: usize, h: usize) -> Result<(), Error> {
        let f = self.f;
        if start_x >= f.mi_cols * 4 || start_y >= f.mi_rows * 4 {
            return Ok(());
        }
        let row = start_y >> 2;
        let col = start_x >> 2;
        let luma_tx = self.mi.at(row, col).inter_tx_size as usize;
        let lw = TX_WIDTH[luma_tx] as usize;
        let lh = TX_HEIGHT[luma_tx] as usize;
        if w <= lw && h <= lh {
            let tx_sz = find_tx_size(w, h);
            self.transform_block(0, start_x, start_y, tx_sz, 0, 0)
        } else if w > h {
            self.transform_tree(start_x, start_y, w / 2, h)?;
            self.transform_tree(start_x + w / 2, start_y, w / 2, h)
        } else if w < h {
            self.transform_tree(start_x, start_y, w, h / 2)?;
            self.transform_tree(start_x, start_y + h / 2, w, h / 2)
        } else {
            self.transform_tree(start_x, start_y, w / 2, h / 2)?;
            self.transform_tree(start_x + w / 2, start_y, w / 2, h / 2)?;
            self.transform_tree(start_x, start_y + h / 2, w / 2, h / 2)?;
            self.transform_tree(start_x + w / 2, start_y + h / 2, w / 2, h / 2)
        }
    }

    /// get_tx_size (5.11.37).
    pub fn get_tx_size(&self, plane: usize, tx_sz: usize) -> usize {
        if plane == 0 {
            return tx_sz;
        }
        let ps = SUBSAMPLED_SIZE[self.b.mi_size][self.f.ssx as usize][self.f.ssy as usize] as usize;
        let uv_tx = MAX_TX_SIZE_RECT[ps.min(BLOCK_INVALID - 1)] as usize;
        if TX_WIDTH[uv_tx] == 64 || TX_HEIGHT[uv_tx] == 64 {
            if TX_WIDTH[uv_tx] == 16 {
                return TX_16X32;
            }
            if TX_HEIGHT[uv_tx] == 16 {
                return TX_32X16;
            }
            return TX_32X32;
        }
        uv_tx
    }

    /// get_tx_set (5.11.48).
    fn get_tx_set(&self, tx_sz: usize) -> usize {
        let sqr = TX_SIZE_SQR[tx_sz] as usize;
        let sqr_up = TX_SIZE_SQR_UP[tx_sz] as usize;
        if sqr_up > TX_32X32 {
            return TX_SET_DCTONLY;
        }
        let reduced = self.f.hdr.reduced_tx_set;
        if self.b.is_inter {
            if reduced || sqr_up == TX_32X32 {
                TX_SET_INTER_3
            } else if sqr == TX_16X16 {
                TX_SET_INTER_2
            } else {
                TX_SET_INTER_1
            }
        } else if sqr_up == TX_32X32 {
            TX_SET_DCTONLY
        } else if reduced || sqr == TX_16X16 {
            TX_SET_INTRA_2
        } else {
            TX_SET_INTRA_1
        }
    }

    /// transform_type (5.11.47).
    fn transform_type(&mut self, x4: usize, y4: usize, tx_sz: usize) {
        let h = self.f.hdr;
        let set = self.get_tx_set(tx_sz);
        let q = if h.segmentation_enabled { h.qindex(true, self.b.segment_id, self.current_q_index) } else { h.base_q_idx };
        let tx_type = if set > 0 && q > 0 {
            let sqr = TX_SIZE_SQR[tx_sz] as usize;
            if self.b.is_inter {
                match set {
                    TX_SET_INTER_1 => TX_TYPE_INTER_INV_SET1[self.sd.read(&mut self.cdf.inter_tx_type_set1[sqr])],
                    TX_SET_INTER_2 => TX_TYPE_INTER_INV_SET2[self.sd.read(&mut self.cdf.inter_tx_type_set2)],
                    _ => TX_TYPE_INTER_INV_SET3[self.sd.read(&mut self.cdf.inter_tx_type_set3[sqr])],
                }
            } else {
                let intra_dir = if self.b.use_filter_intra { FILTER_INTRA_MODE_TO_INTRA_DIR[self.b.filter_intra_mode] as usize } else { self.b.y_mode as usize };
                if set == TX_SET_INTRA_1 {
                    TX_TYPE_INTRA_INV_SET1[self.sd.read(&mut self.cdf.intra_tx_type_set1[sqr][intra_dir])]
                } else {
                    TX_TYPE_INTRA_INV_SET2[self.sd.read(&mut self.cdf.intra_tx_type_set2[sqr][intra_dir])]
                }
            }
        } else {
            DCT_DCT as i32
        } as u8;
        for i in 0..(TX_WIDTH[tx_sz] as usize >> 2) {
            for j in 0..(TX_HEIGHT[tx_sz] as usize >> 2) {
                let (rr, cc) = (y4 + j, x4 + i);
                if rr < self.mi.r0 + self.mi.rows && cc < self.mi.c0 + self.mi.cols {
                    self.mi.at_mut(rr, cc).tx_type = tx_type;
                }
            }
        }
    }

    /// compute_tx_type (5.11.40).
    pub fn compute_tx_type(&self, plane: usize, tx_sz: usize, block_x: usize, block_y: usize) -> u8 {
        let sqr_up = TX_SIZE_SQR_UP[tx_sz] as usize;
        let b = &self.b;
        if b.lossless || sqr_up > TX_32X32 {
            return DCT_DCT;
        }
        let set = self.get_tx_set(tx_sz);
        if plane == 0 {
            return self.mi.at(block_y, block_x).tx_type;
        }
        let in_set = |t: u8| {
            if b.is_inter {
                TX_TYPE_IN_SET_INTER[set][t as usize] != 0
            } else {
                TX_TYPE_IN_SET_INTRA[set][t as usize] != 0
            }
        };
        let t = if b.is_inter {
            let x4 = b.mi_col.max(block_x << self.f.ssx as usize);
            let y4 = b.mi_row.max(block_y << self.f.ssy as usize);
            self.mi.at(y4, x4).tx_type
        } else {
            MODE_TO_TXFM[b.uv_mode as usize] as u8
        };
        if in_set(t) {
            t
        } else {
            DCT_DCT
        }
    }

    /// coeffs (5.11.39): the coefficients into `quant`; gives eob and keeps PlaneTxType.
    fn coeffs(&mut self, plane: usize, start_x: usize, start_y: usize, tx_sz: usize) -> usize {
        let _t = super::prof::time(super::prof::Stage::Coeffs);
        let f = self.f;
        let x4 = start_x >> 2;
        let y4 = start_y >> 2;
        let w4 = TX_WIDTH[tx_sz] as usize >> 2;
        let h4 = TX_HEIGHT[tx_sz] as usize >> 2;
        let tx_sz_ctx = ((TX_SIZE_SQR[tx_sz] + TX_SIZE_SQR_UP[tx_sz] + 1) >> 1) as usize;
        let ptype = (plane > 0) as usize;
        let seg_eob = if tx_sz == TX_16X64 || tx_sz == TX_64X16 { 512 } else { 1024.min((TX_WIDTH[tx_sz] * TX_HEIGHT[tx_sz]) as usize) };
        // `quant` is all zero here: reconstruct clears the places it was given
        self.scratch.eob = 0;
        let mut eob = 0usize;
        let mut cul_level = 0u32;
        let mut dc_category = 0u8;
        let (sx, sy) = f.ss(plane);
        let max_x4 = f.mi_cols >> sx;
        let max_y4 = f.mi_rows >> sy;
        // all_zero's context
        let all_zero_ctx = {
            let bsize = SUBSAMPLED_SIZE[self.b.mi_size][sx][sy] as usize;
            let bw = block_width(bsize);
            let bh = block_height(bsize);
            let w = TX_WIDTH[tx_sz] as usize;
            let h = TX_HEIGHT[tx_sz] as usize;
            if plane == 0 {
                let mut top = 0u8;
                let mut left = 0u8;
                for k in 0..w4 {
                    if x4 + k < max_x4 {
                        top = top.max(self.above_level[plane][x4 + k]);
                    }
                }
                for k in 0..h4 {
                    if y4 + k < max_y4 {
                        left = left.max(self.left_level[plane][y4 + k]);
                    }
                }
                let (top, left) = (top as usize, left as usize);
                if bw == w && bh == h {
                    0
                } else if top == 0 && left == 0 {
                    1
                } else if top == 0 || left == 0 {
                    2 + (top.max(left) > 3) as usize
                } else if top.max(left) <= 3 {
                    4
                } else if top.min(left) <= 3 {
                    5
                } else {
                    6
                }
            } else {
                let mut above = 0u8;
                let mut left = 0u8;
                for i in 0..w4 {
                    if x4 + i < max_x4 {
                        above |= self.above_level[plane][x4 + i] | self.above_dc[plane][x4 + i];
                    }
                }
                for i in 0..h4 {
                    if y4 + i < max_y4 {
                        left |= self.left_level[plane][y4 + i] | self.left_dc[plane][y4 + i];
                    }
                }
                let mut ctx = (above != 0) as usize + (left != 0) as usize + 7;
                if bw * bh > w * h {
                    ctx += 3;
                }
                ctx
            }
        };
        let all_zero = self.sd.read(&mut self.cdf.txb_skip[tx_sz_ctx][all_zero_ctx]) == 1;
        if all_zero {
            if plane == 0 {
                for i in 0..w4 {
                    for j in 0..h4 {
                        let (rr, cc) = (y4 + j, x4 + i);
                        if rr < self.mi.r0 + self.mi.rows && cc < self.mi.c0 + self.mi.cols {
                            self.mi.at_mut(rr, cc).tx_type = DCT_DCT;
                        }
                    }
                }
            }
        } else {
            if plane == 0 {
                self.transform_type(x4, y4, tx_sz);
            }
            let ptt = self.compute_tx_type(plane, tx_sz, x4, y4);
            self.scratch.plane_tx_type = ptt;
            let scan = get_scan(tx_sz, ptt);
            let tx_class = get_tx_class(ptt);
            let eob_multisize = (TX_WIDTH_LOG2[tx_sz].min(5) + TX_HEIGHT_LOG2[tx_sz].min(5) - 4) as usize;
            let ctx = (tx_class != TX_CLASS_2D) as usize;
            let eob_pt = 1 + match eob_multisize {
                0 => self.sd.read(&mut self.cdf.eob_pt_16[ptype][ctx]),
                1 => self.sd.read(&mut self.cdf.eob_pt_32[ptype][ctx]),
                2 => self.sd.read(&mut self.cdf.eob_pt_64[ptype][ctx]),
                3 => self.sd.read(&mut self.cdf.eob_pt_128[ptype][ctx]),
                4 => self.sd.read(&mut self.cdf.eob_pt_256[ptype][ctx]),
                5 => self.sd.read(&mut self.cdf.eob_pt_512[ptype]),
                _ => self.sd.read(&mut self.cdf.eob_pt_1024[ptype]),
            };
            eob = if eob_pt < 2 { eob_pt } else { (1 << (eob_pt - 2)) + 1 };
            let eob_shift = eob_pt as isize - 3;
            if eob_shift >= 0 {
                let extra = self.sd.read(&mut self.cdf.eob_extra[tx_sz_ctx][ptype][eob_pt - 3]);
                if extra == 1 {
                    eob += 1 << eob_shift;
                }
                for i in 1..(eob_pt.saturating_sub(2)) {
                    let shift = eob_pt - 2 - 1 - i;
                    if self.sd.literal(1) == 1 {
                        eob += 1 << shift;
                    }
                }
            }
            eob = eob.min(seg_eob);
            self.scratch.scan = scan;
            self.scratch.eob = eob;
            // the levels, from the last back
            let adj = ADJUSTED_TX_SIZE[tx_sz] as usize;
            let bwl = TX_WIDTH_LOG2[adj] as usize;
            let width = 1usize << bwl;
            let height = TX_HEIGHT[adj] as usize;
            let ls = width + 4;
            self.levels[..(height + 4) * ls].fill(0);
            for c in (0..eob).rev() {
                let pos = scan[c] as usize;
                let row = pos >> bwl;
                let col = pos & (width - 1);
                let li = row * ls + col;
                let mut level;
                if c == eob - 1 {
                    let ctx = if c == 0 {
                        0
                    } else if c <= (height << bwl) / 8 {
                        1
                    } else if c <= (height << bwl) / 4 {
                        2
                    } else {
                        3
                    };
                    level = self.sd.read(&mut self.cdf.coeff_base_eob[tx_sz_ctx][ptype][ctx]) as i32 + 1;
                } else {
                    let ctx = coeff_base_ctx(&self.levels[li..], ls, tx_sz, tx_class, row, col);
                    level = self.sd.read(&mut self.cdf.coeff_base[tx_sz_ctx][ptype][ctx]) as i32;
                }
                if level > NUM_BASE_LEVELS {
                    let ctx = coeff_br_ctx(&self.levels[li..], ls, tx_class, row, col);
                    for _ in 0..(COEFF_BASE_RANGE / (BR_CDF_SIZE - 1)) {
                        let br = self.sd.read(&mut self.cdf.coeff_br[tx_sz_ctx.min(TX_32X32)][ptype][ctx]) as i32;
                        level += br;
                        if br < BR_CDF_SIZE - 1 {
                            break;
                        }
                    }
                }
                self.levels[li] = level as u8;
                self.quant[pos] = level;
            }
            // the signs and the large levels, from the first
            for c in 0..eob {
                let pos = scan[c] as usize;
                let sign;
                if self.quant[pos] != 0 {
                    if c == 0 {
                        let mut dc_sign = 0i32;
                        for k in 0..w4 {
                            if x4 + k < max_x4 {
                                match self.above_dc[plane][x4 + k] {
                                    1 => dc_sign -= 1,
                                    2 => dc_sign += 1,
                                    _ => {}
                                }
                            }
                        }
                        for k in 0..h4 {
                            if y4 + k < max_y4 {
                                match self.left_dc[plane][y4 + k] {
                                    1 => dc_sign -= 1,
                                    2 => dc_sign += 1,
                                    _ => {}
                                }
                            }
                        }
                        let ctx = if dc_sign < 0 {
                            1
                        } else if dc_sign > 0 {
                            2
                        } else {
                            0
                        };
                        sign = self.sd.read(&mut self.cdf.dc_sign[ptype][ctx]) == 1;
                    } else {
                        sign = self.sd.literal(1) == 1;
                    }
                } else {
                    sign = false;
                }
                if self.quant[pos] > NUM_BASE_LEVELS + COEFF_BASE_RANGE {
                    let mut length = 0;
                    loop {
                        length += 1;
                        if self.sd.literal(1) == 1 {
                            break;
                        }
                        if length > 32 {
                            // a lying stream: no golomb code is this long
                            break;
                        }
                    }
                    let mut x = 1u32;
                    for _ in (0..length - 1).rev() {
                        x = (x << 1) | self.sd.literal(1);
                    }
                    self.quant[pos] = (x as i64 + (COEFF_BASE_RANGE + NUM_BASE_LEVELS) as i64).min(i32::MAX as i64) as i32;
                }
                if pos == 0 && self.quant[pos] > 0 {
                    dc_category = if sign { 1 } else { 2 };
                }
                self.quant[pos] &= 0xFFFFF;
                cul_level += self.quant[pos] as u32;
                if sign {
                    self.quant[pos] = -self.quant[pos];
                }
            }
            cul_level = cul_level.min(63);
        }
        for i in 0..w4 {
            self.above_level[plane][x4 + i] = cul_level as u8;
            self.above_dc[plane][x4 + i] = dc_category;
        }
        for i in 0..h4 {
            self.left_level[plane][y4 + i] = cul_level as u8;
            self.left_dc[plane][y4 + i] = dc_category;
        }
        eob
    }
}

fn clamp16(v: i32) -> i16 {
    v.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

/// neg_deinterleave (5.11.9).
fn neg_deinterleave(diff: i32, r: i32, max: i32) -> i32 {
    if r == 0 {
        return diff;
    }
    if r >= max - 1 {
        return max - diff - 1;
    }
    if 2 * r < max {
        if diff <= 2 * r {
            if diff & 1 != 0 {
                return r + ((diff + 1) >> 1);
            } else {
                return r - (diff >> 1);
            }
        }
        diff
    } else {
        if diff <= 2 * (max - r - 1) {
            if diff & 1 != 0 {
                return r + ((diff + 1) >> 1);
            } else {
                return r - (diff >> 1);
            }
        }
        max - (diff + 1)
    }
}

fn ref_count_ctx(c0: u32, c1: u32) -> usize {
    if c0 < c1 {
        0
    } else if c0 == c1 {
        1
    } else {
        2
    }
}

/// find_tx_size (5.11.36).
pub fn find_tx_size(w: usize, h: usize) -> usize {
    (0..TX_SIZES_ALL).find(|&t| TX_WIDTH[t] as usize == w && TX_HEIGHT[t] as usize == h).unwrap_or(TX_4X4)
}

/// is_directional_mode (5.11.44).
pub fn is_directional_mode(mode: u8) -> bool {
    (V_PRED..=D67_PRED).contains(&mode)
}

fn ceil_log2(x: i32) -> u32 {
    if x < 2 {
        return 0;
    }
    let mut i = 1;
    let mut p = 2;
    while p < x {
        i += 1;
        p <<= 1;
    }
    i
}

/// get_tx_class (8.3.2).
pub fn get_tx_class(t: u8) -> usize {
    match t {
        V_DCT | V_ADST | V_FLIPADST => TX_CLASS_VERT,
        H_DCT | H_ADST | H_FLIPADST => TX_CLASS_HORIZ,
        _ => TX_CLASS_2D,
    }
}

/// The coeff_base context (8.3.2): `lv` starts at the coefficient's place in the padded
/// levels (rows `ls` apart).
#[inline]
fn coeff_base_ctx(lv: &[u8], ls: usize, tx_sz: usize, tx_class: usize, row: usize, col: usize) -> usize {
    let at = |r: usize, c: usize| lv[r * ls + c].min(3) as u32;
    let mag = match tx_class {
        TX_CLASS_2D => at(0, 1) + at(1, 0) + at(1, 1) + at(0, 2) + at(2, 0),
        TX_CLASS_HORIZ => at(0, 1) + at(1, 0) + at(0, 2) + at(0, 3) + at(0, 4),
        _ => at(0, 1) + at(1, 0) + at(2, 0) + at(3, 0) + at(4, 0),
    };
    let ctx = ((mag + 1) >> 1).min(4) as usize;
    if tx_class == TX_CLASS_2D {
        if row == 0 && col == 0 {
            return 0;
        }
        return ctx + COEFF_BASE_CTX_OFFSET[tx_sz][row.min(4)][col.min(4)] as usize;
    }
    let idx = if tx_class == TX_CLASS_VERT { row } else { col };
    ctx + COEFF_BASE_POS_CTX_OFFSET[idx.min(2)] as usize
}

/// The coeff_br context (8.3.2), from the padded levels as coeff_base_ctx.
#[inline]
fn coeff_br_ctx(lv: &[u8], ls: usize, tx_class: usize, row: usize, col: usize) -> usize {
    let at = |r: usize, c: usize| lv[r * ls + c] as u32;
    let mag = match tx_class {
        TX_CLASS_2D => at(0, 1) + at(1, 0) + at(1, 1),
        TX_CLASS_HORIZ => at(0, 1) + at(1, 0) + at(0, 2),
        _ => at(0, 1) + at(1, 0) + at(2, 0),
    };
    let mag = ((mag + 1) >> 1).min(6) as usize;
    if row == 0 && col == 0 {
        mag
    } else if tx_class == TX_CLASS_2D {
        if row < 2 && col < 2 {
            mag + 7
        } else {
            mag + 14
        }
    } else if tx_class == TX_CLASS_HORIZ {
        if col == 0 {
            mag + 7
        } else {
            mag + 14
        }
    } else if row == 0 {
        mag + 7
    } else {
        mag + 14
    }
}

/// get_scan (5.11.41).
pub fn get_scan(tx_sz: usize, ptt: u8) -> &'static [u16] {
    if tx_sz == TX_16X64 {
        return &DEFAULT_SCAN_16X32;
    }
    if tx_sz == TX_64X16 {
        return &DEFAULT_SCAN_32X16;
    }
    if TX_SIZE_SQR_UP[tx_sz] as usize == TX_64X64 {
        return &DEFAULT_SCAN_32X32;
    }
    if ptt == IDTX {
        return default_scan(tx_sz);
    }
    let prefer_row = ptt == V_DCT || ptt == V_ADST || ptt == V_FLIPADST;
    let prefer_col = ptt == H_DCT || ptt == H_ADST || ptt == H_FLIPADST;
    if prefer_row {
        match tx_sz {
            TX_4X4 => &MROW_SCAN_4X4,
            TX_4X8 => &MROW_SCAN_4X8,
            TX_8X4 => &MROW_SCAN_8X4,
            TX_8X8 => &MROW_SCAN_8X8,
            TX_8X16 => &MROW_SCAN_8X16,
            TX_16X8 => &MROW_SCAN_16X8,
            TX_16X16 => &MROW_SCAN_16X16,
            TX_4X16 => &MROW_SCAN_4X16,
            _ => &MROW_SCAN_16X4,
        }
    } else if prefer_col {
        match tx_sz {
            TX_4X4 => &MCOL_SCAN_4X4,
            TX_4X8 => &MCOL_SCAN_4X8,
            TX_8X4 => &MCOL_SCAN_8X4,
            TX_8X8 => &MCOL_SCAN_8X8,
            TX_8X16 => &MCOL_SCAN_8X16,
            TX_16X8 => &MCOL_SCAN_16X8,
            TX_16X16 => &MCOL_SCAN_16X16,
            TX_4X16 => &MCOL_SCAN_4X16,
            _ => &MCOL_SCAN_16X4,
        }
    } else {
        default_scan(tx_sz)
    }
}

fn default_scan(tx_sz: usize) -> &'static [u16] {
    match tx_sz {
        TX_4X4 => &DEFAULT_SCAN_4X4,
        TX_4X8 => &DEFAULT_SCAN_4X8,
        TX_8X4 => &DEFAULT_SCAN_8X4,
        TX_8X8 => &DEFAULT_SCAN_8X8,
        TX_8X16 => &DEFAULT_SCAN_8X16,
        TX_16X8 => &DEFAULT_SCAN_16X8,
        TX_16X16 => &DEFAULT_SCAN_16X16,
        TX_16X32 => &DEFAULT_SCAN_16X32,
        TX_32X16 => &DEFAULT_SCAN_32X16,
        TX_4X16 => &DEFAULT_SCAN_4X16,
        TX_16X4 => &DEFAULT_SCAN_16X4,
        TX_8X32 => &DEFAULT_SCAN_8X32,
        TX_32X8 => &DEFAULT_SCAN_32X8,
        _ => &DEFAULT_SCAN_32X32,
    }
}

/// get_palette_color_context (5.11.50): ColorOrder and ColorContextHash.
fn palette_color_context(map: &[u8], stride: usize, r: usize, c: usize, n: usize) -> ([u8; 8], usize) {
    let mut scores = [0i32; 8];
    let mut order: [u8; 8] = [0, 1, 2, 3, 4, 5, 6, 7];
    if c > 0 {
        scores[map[r * stride + c - 1] as usize] += 2;
    }
    if r > 0 && c > 0 {
        scores[map[(r - 1) * stride + c - 1] as usize] += 1;
    }
    if r > 0 {
        scores[map[(r - 1) * stride + c] as usize] += 2;
    }
    for i in 0..PALETTE_NUM_NEIGHBORS {
        let mut max_score = scores[i];
        let mut max_idx = i;
        for j in i + 1..n {
            if scores[j] > max_score {
                max_score = scores[j];
                max_idx = j;
            }
        }
        if max_idx != i {
            let max_score = scores[max_idx];
            let max_order = order[max_idx];
            for k in (i + 1..=max_idx).rev() {
                scores[k] = scores[k - 1];
                order[k] = order[k - 1];
            }
            scores[i] = max_score;
            order[i] = max_order;
        }
    }
    let mut hash = 0;
    for i in 0..PALETTE_NUM_NEIGHBORS {
        hash += scores[i] * PALETTE_COLOR_HASH_MULTIPLIERS[i];
    }
    (order, hash as usize)
}
