//! The AV1 specification's constants (section 3) and the values of its named enumerations
//! (section 6), under the spec's own names.

#![allow(dead_code)]

pub const REFS_PER_FRAME: usize = 7;
pub const TOTAL_REFS_PER_FRAME: usize = 8;
pub const NUM_REF_FRAMES: usize = 8;
pub const MAX_SEGMENTS: usize = 8;
pub const SEG_LVL_ALT_Q: usize = 0;
pub const SEG_LVL_ALT_LF_Y_V: usize = 1;
pub const SEG_LVL_REF_FRAME: usize = 5;
pub const SEG_LVL_SKIP: usize = 6;
pub const SEG_LVL_GLOBALMV: usize = 7;
pub const SEG_LVL_MAX: usize = 8;
pub const MAX_LOOP_FILTER: i32 = 63;
pub const PRIMARY_REF_NONE: usize = 7;
pub const MAX_TILE_WIDTH: u32 = 4096;
pub const MAX_TILE_AREA: u32 = 4096 * 2304;
pub const MAX_TILE_ROWS: u32 = 64;
pub const MAX_TILE_COLS: u32 = 64;
pub const MI_SIZE: usize = 4;
pub const FRAME_LF_COUNT: usize = 4;
pub const WARPEDMODEL_PREC_BITS: u32 = 16;
pub const GM_ABS_TRANS_BITS: u32 = 12;
pub const GM_ABS_TRANS_ONLY_BITS: u32 = 9;
pub const GM_ABS_ALPHA_BITS: u32 = 12;
pub const GM_ALPHA_PREC_BITS: u32 = 15;
pub const GM_TRANS_PREC_BITS: u32 = 6;
pub const GM_TRANS_ONLY_PREC_BITS: u32 = 3;
pub const SUPERRES_NUM: u32 = 8;
pub const SUPERRES_DENOM_MIN: u32 = 9;
pub const SUPERRES_DENOM_BITS: u32 = 3;
pub const SUPERRES_FILTER_BITS: u32 = 6;
pub const SUPERRES_FILTER_TAPS: usize = 8;
pub const SUPERRES_FILTER_OFFSET: i32 = 3;
pub const SUPERRES_SCALE_BITS: u32 = 14;
pub const SUPERRES_SCALE_MASK: i32 = (1 << 14) - 1;
pub const SUPERRES_EXTRA_BITS: u32 = 8;
pub const RESTORATION_TILESIZE_MAX: usize = 256;
pub const DELTA_Q_SMALL: usize = 3;
pub const DELTA_LF_SMALL: usize = 3;
pub const INTRABC_DELAY_PIXELS: i32 = 256;
pub const INTRABC_DELAY_SB64: i32 = 4;
pub const MAX_VARTX_DEPTH: usize = 2;
pub const PALETTE_COLORS: usize = 8;
pub const PALETTE_NUM_NEIGHBORS: usize = 3;
pub const MAX_ANGLE_DELTA: i32 = 3;
pub const ANGLE_STEP: i32 = 3;
pub const NUM_BASE_LEVELS: i32 = 2;
pub const COEFF_BASE_RANGE: i32 = 12;
pub const BR_CDF_SIZE: i32 = 4;
pub const SIG_COEF_CONTEXTS: usize = 42;
pub const SIG_COEF_CONTEXTS_2D: usize = 26;
pub const SIG_COEF_CONTEXTS_EOB: usize = 4;
pub const SIG_REF_DIFF_OFFSET_NUM: usize = 5;
pub const MV_INTRABC_CONTEXT: usize = 1;
pub const CLASS0_SIZE: i32 = 2;
pub const MV_BORDER: i32 = 128;
pub const REF_CAT_LEVEL: u32 = 640;
pub const MAX_REF_MV_STACK_SIZE: usize = 8;
pub const MFMV_STACK_SIZE: usize = 3;
pub const MAX_FRAME_DISTANCE: i32 = 31;
pub const MAX_OFFSET_WIDTH: i32 = 8;
pub const MAX_OFFSET_HEIGHT: i32 = 0;
pub const REFMVS_LIMIT: i32 = (1 << 12) - 1;
pub const LEAST_SQUARES_SAMPLES_MAX: usize = 8;
pub const LS_MV_MAX: i32 = 256;
pub const WARPEDMODEL_TRANS_CLAMP: i32 = 1 << 23;
pub const WARPEDMODEL_NONDIAGAFFINE_CLAMP: i32 = 1 << 13;
pub const WARPEDPIXEL_PREC_SHIFTS: i32 = 1 << 6;
pub const WARPEDDIFF_PREC_BITS: u32 = 10;
pub const WARP_PARAM_REDUCE_BITS: u32 = 6;
pub const DIV_LUT_BITS: u32 = 8;
pub const DIV_LUT_PREC_BITS: u32 = 14;
pub const DIV_LUT_NUM: usize = 257;
pub const MASK_MASTER_SIZE: usize = 64;
pub const FILTER_BITS: u32 = 7;
pub const INTRA_FILTER_SCALE_BITS: u32 = 4;
pub const INTRA_EDGE_TAPS: usize = 5;
pub const SGRPROJ_PARAMS_BITS: u32 = 4;
pub const SGRPROJ_PRJ_SUBEXP_K: u32 = 4;
pub const SGRPROJ_PRJ_BITS: u32 = 7;
pub const SGRPROJ_RST_BITS: u32 = 4;
pub const SGRPROJ_MTABLE_BITS: u32 = 20;
pub const SGRPROJ_RECIP_BITS: u32 = 12;
pub const SGRPROJ_SGR_BITS: u32 = 8;
pub const REF_SCALE_SHIFT: u32 = 14;
pub const SUBPEL_BITS: u32 = 4;
pub const SUBPEL_MASK: i32 = 15;
pub const SCALE_SUBPEL_BITS: u32 = 10;

// frame_type (6.8.2)
pub const KEY_FRAME: u8 = 0;
pub const INTER_FRAME: u8 = 1;
pub const INTRA_ONLY_FRAME: u8 = 2;
pub const SWITCH_FRAME: u8 = 3;

// reference frames (6.10.24)
pub const NONE: i8 = -1;
pub const INTRA_FRAME: i8 = 0;
pub const LAST_FRAME: i8 = 1;
pub const LAST2_FRAME: i8 = 2;
pub const LAST3_FRAME: i8 = 3;
pub const GOLDEN_FRAME: i8 = 4;
pub const BWDREF_FRAME: i8 = 5;
pub const ALTREF2_FRAME: i8 = 6;
pub const ALTREF_FRAME: i8 = 7;

// block sizes
pub const BLOCK_4X4: usize = 0;
pub const BLOCK_4X8: usize = 1;
pub const BLOCK_8X4: usize = 2;
pub const BLOCK_8X8: usize = 3;
pub const BLOCK_8X16: usize = 4;
pub const BLOCK_16X8: usize = 5;
pub const BLOCK_16X16: usize = 6;
pub const BLOCK_16X32: usize = 7;
pub const BLOCK_32X16: usize = 8;
pub const BLOCK_32X32: usize = 9;
pub const BLOCK_32X64: usize = 10;
pub const BLOCK_64X32: usize = 11;
pub const BLOCK_64X64: usize = 12;
pub const BLOCK_64X128: usize = 13;
pub const BLOCK_128X64: usize = 14;
pub const BLOCK_128X128: usize = 15;
pub const BLOCK_4X16: usize = 16;
pub const BLOCK_16X4: usize = 17;
pub const BLOCK_8X32: usize = 18;
pub const BLOCK_32X8: usize = 19;
pub const BLOCK_16X64: usize = 20;
pub const BLOCK_64X16: usize = 21;
pub const BLOCK_INVALID: usize = 22;

// partitions
pub const PARTITION_NONE: usize = 0;
pub const PARTITION_HORZ: usize = 1;
pub const PARTITION_VERT: usize = 2;
pub const PARTITION_SPLIT: usize = 3;
pub const PARTITION_HORZ_A: usize = 4;
pub const PARTITION_HORZ_B: usize = 5;
pub const PARTITION_VERT_A: usize = 6;
pub const PARTITION_VERT_B: usize = 7;
pub const PARTITION_HORZ_4: usize = 8;
pub const PARTITION_VERT_4: usize = 9;

// transform sizes
pub const TX_4X4: usize = 0;
pub const TX_8X8: usize = 1;
pub const TX_16X16: usize = 2;
pub const TX_32X32: usize = 3;
pub const TX_64X64: usize = 4;
pub const TX_4X8: usize = 5;
pub const TX_8X4: usize = 6;
pub const TX_8X16: usize = 7;
pub const TX_16X8: usize = 8;
pub const TX_16X32: usize = 9;
pub const TX_32X16: usize = 10;
pub const TX_32X64: usize = 11;
pub const TX_64X32: usize = 12;
pub const TX_4X16: usize = 13;
pub const TX_16X4: usize = 14;
pub const TX_8X32: usize = 15;
pub const TX_32X8: usize = 16;
pub const TX_16X64: usize = 17;
pub const TX_64X16: usize = 18;
pub const TX_SIZES_ALL: usize = 19;

// TxMode
pub const ONLY_4X4: u8 = 0;
pub const TX_MODE_LARGEST: u8 = 1;
pub const TX_MODE_SELECT: u8 = 2;

// transform types
pub const DCT_DCT: u8 = 0;
pub const ADST_DCT: u8 = 1;
pub const DCT_ADST: u8 = 2;
pub const ADST_ADST: u8 = 3;
pub const FLIPADST_DCT: u8 = 4;
pub const DCT_FLIPADST: u8 = 5;
pub const FLIPADST_FLIPADST: u8 = 6;
pub const ADST_FLIPADST: u8 = 7;
pub const FLIPADST_ADST: u8 = 8;
pub const IDTX: u8 = 9;
pub const V_DCT: u8 = 10;
pub const H_DCT: u8 = 11;
pub const V_ADST: u8 = 12;
pub const H_ADST: u8 = 13;
pub const V_FLIPADST: u8 = 14;
pub const H_FLIPADST: u8 = 15;

// transform sets
pub const TX_SET_DCTONLY: usize = 0;
pub const TX_SET_INTRA_1: usize = 1;
pub const TX_SET_INTRA_2: usize = 2;
pub const TX_SET_INTER_1: usize = 1;
pub const TX_SET_INTER_2: usize = 2;
pub const TX_SET_INTER_3: usize = 3;

// transform classes
pub const TX_CLASS_2D: usize = 0;
pub const TX_CLASS_HORIZ: usize = 1;
pub const TX_CLASS_VERT: usize = 2;

// intra modes (YMode 0..12, UVMode 0..13)
pub const DC_PRED: u8 = 0;
pub const V_PRED: u8 = 1;
pub const H_PRED: u8 = 2;
pub const D45_PRED: u8 = 3;
pub const D135_PRED: u8 = 4;
pub const D113_PRED: u8 = 5;
pub const D157_PRED: u8 = 6;
pub const D203_PRED: u8 = 7;
pub const D67_PRED: u8 = 8;
pub const SMOOTH_PRED: u8 = 9;
pub const SMOOTH_V_PRED: u8 = 10;
pub const SMOOTH_H_PRED: u8 = 11;
pub const PAETH_PRED: u8 = 12;
pub const UV_CFL_PRED: u8 = 13;
// inter modes (6.10.22: they follow the intra ones)
pub const NEARESTMV: u8 = 14;
pub const NEARMV: u8 = 15;
pub const GLOBALMV: u8 = 16;
pub const NEWMV: u8 = 17;
pub const NEAREST_NEARESTMV: u8 = 18;
pub const NEAR_NEARMV: u8 = 19;
pub const NEAREST_NEWMV: u8 = 20;
pub const NEW_NEARESTMV: u8 = 21;
pub const NEAR_NEWMV: u8 = 22;
pub const NEW_NEARMV: u8 = 23;
pub const GLOBAL_GLOBALMV: u8 = 24;
pub const NEW_NEWMV: u8 = 25;

// interintra modes
pub const II_DC_PRED: u8 = 0;
pub const II_V_PRED: u8 = 1;
pub const II_H_PRED: u8 = 2;
pub const II_SMOOTH_PRED: u8 = 3;

// filter intra modes
pub const FILTER_DC_PRED: u8 = 0;
pub const FILTER_PAETH_PRED: u8 = 4;

// interpolation filters
pub const EIGHTTAP: u8 = 0;
pub const EIGHTTAP_SMOOTH: u8 = 1;
pub const EIGHTTAP_SHARP: u8 = 2;
pub const BILINEAR: u8 = 3;
pub const SWITCHABLE: u8 = 4;

// motion modes
pub const SIMPLE: u8 = 0;
pub const OBMC: u8 = 1;
pub const LOCALWARP: u8 = 2;

// compound types
pub const COMPOUND_WEDGE: u8 = 0;
pub const COMPOUND_DIFFWTD: u8 = 1;
pub const COMPOUND_AVERAGE: u8 = 2;
pub const COMPOUND_INTRA: u8 = 3;
pub const COMPOUND_DISTANCE: u8 = 4;

// global motion types
pub const IDENTITY: u8 = 0;
pub const TRANSLATION: u8 = 1;
pub const ROTZOOM: u8 = 2;
pub const AFFINE: u8 = 3;

// mv joints
pub const MV_JOINT_ZERO: usize = 0;
pub const MV_JOINT_HNZVZ: usize = 1;
pub const MV_JOINT_HZVNZ: usize = 2;
pub const MV_JOINT_HNZVNZ: usize = 3;

// restoration types
pub const RESTORE_NONE: u8 = 0;
pub const RESTORE_WIENER: u8 = 1;
pub const RESTORE_SGRPROJ: u8 = 2;
pub const RESTORE_SWITCHABLE: u8 = 3;
pub const REMAP_LR_TYPE: [u8; 4] = [RESTORE_NONE, RESTORE_SWITCHABLE, RESTORE_WIENER, RESTORE_SGRPROJ];

// color
pub const CP_BT_709: u32 = 1;
pub const CP_UNSPECIFIED: u32 = 2;
pub const TC_UNSPECIFIED: u32 = 2;
pub const TC_SRGB: u32 = 13;
pub const MC_IDENTITY: u32 = 0;
pub const MC_UNSPECIFIED: u32 = 2;
pub const CSP_UNKNOWN: u32 = 0;

pub const SELECT_SCREEN_CONTENT_TOOLS: u32 = 2;
pub const SELECT_INTEGER_MV: u32 = 2;

/// Block_Width / Block_Height in samples.
pub fn block_width(b: usize) -> usize {
    4 * crate::av1::tables::NUM_4X4_BLOCKS_WIDE[b] as usize
}
pub fn block_height(b: usize) -> usize {
    4 * crate::av1::tables::NUM_4X4_BLOCKS_HIGH[b] as usize
}

/// BLOCK_SIZES, MAX_SB_SIZE and MI_SIZE_LOG2 (3).
pub const BLOCK_SIZES: usize = 22;
pub const MAX_SB_SIZE: usize = 128;
pub const MI_SIZE_LOG2: i32 = 2;
