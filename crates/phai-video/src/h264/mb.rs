//! What is kept of each macroblock of the picture being decoded, for its neighbours (6.4.11),
//! for deblocking (8.7) and for the motion later pictures read (8.4.1.2); and the macroblock
//! and sub-macroblock types (Tables 7-11, 7-13, 7-14, 7-17, 7-18).

use super::pic::Mv;

/// Macroblock kinds as kept for neighbours.
pub const I4: u8 = 0; // I_NxN (Intra_4x4 or Intra_8x8)
pub const I16: u8 = 1;
pub const IPCM: u8 = 2;
pub const PSKIP: u8 = 3;
pub const BSKIP: u8 = 4;
pub const BDIRECT: u8 = 5; // B_Direct_16x16
pub const PINTER: u8 = 6; // P 16x16, 16x8, 8x16
pub const BINTER: u8 = 7; // B 16x16, 16x8, 8x16
pub const P8X8: u8 = 8;
pub const B8X8: u8 = 9;

/// Partition shapes.
pub const P16X16: u8 = 0;
pub const P16X8: u8 = 1;
pub const P8X16: u8 = 2;
pub const P8X8_: u8 = 3;

/// Prediction from list 0, list 1 or both, as bits.
pub const L0: u8 = 1;
pub const L1: u8 = 2;
pub const BI: u8 = 3;

#[derive(Clone, Copy, Debug)]
pub struct MbInfo {
    /// The slice it belongs to (1 and up); 0 while not decoded.
    pub slice: u32,
    pub kind: u8,
    pub field: bool,
    pub intra: bool,
    pub t8x8: bool,
    /// CodedBlockPatternLuma in bits 0-3, CodedBlockPatternChroma in bits 4-5.
    pub cbp: u8,
    pub qp: i8,
    /// QP'c of Cb and Cr without QpBdOffset (for deblocking), i.e. QPc.
    pub qpc: [i8; 2],
    /// Intra4x4PredMode per 4x4 block in raster order (Intra8x8PredMode repeated over its four).
    pub ipred: [u8; 16],
    pub chroma_pred: u8,
    /// TotalCoeff per 4x4 block, raster order: luma 0-15, Cb 16-31, Cr 32-47 (chroma: 2 wide).
    pub nz: [u8; 48],
    /// CABAC coded_block_flag: bits 0-15 luma 4x4 (raster), 16-23 Cb, 24-31 Cr AC (raster),
    /// 32 luma DC, 33 Cb DC, 34 Cr DC.
    pub cbf: u64,
    /// Luma 4x4 blocks (raster) with non-zero coefficients, for deblocking (8x8 blocks spread).
    pub nzmask: u16,
    pub mv: [[Mv; 16]; 2],
    pub ref_idx: [[i8; 4]; 2],
    pub ref_pic: [[u32; 4]; 2],
    /// |mvd| per 4x4 block (raster), each component at most 255, for CABAC's contexts.
    pub mvd: [[[u8; 2]; 16]; 2],
    /// Inter, and all its samples of one motion: no edge inside it is one between two motions.
    pub whole: bool,
    /// 8x8 blocks predicted by direct prediction (B_Skip, B_Direct_16x16, B_Direct_8x8).
    pub direct: u8,
    /// The macroblock had a non-zero mb_qp_delta (CABAC's context for the next).
    pub skip: bool,
}

impl Default for MbInfo {
    fn default() -> Self {
        MbInfo {
            slice: 0,
            kind: I4,
            field: false,
            intra: true,
            t8x8: false,
            cbp: 0,
            qp: 0,
            qpc: [0; 2],
            ipred: [2; 16],
            chroma_pred: 0,
            nz: [0; 48],
            cbf: 0,
            nzmask: 0,
            mv: [[Mv::ZERO; 16]; 2],
            ref_idx: [[-1; 4]; 2],
            ref_pic: [[0; 4]; 2],
            mvd: [[[0; 2]; 16]; 2],
            whole: false,
            direct: 0,
            skip: false,
        }
    }
}

/// A macroblock's type as decoded.
#[derive(Clone, Copy, Debug, Default)]
pub struct MbType {
    pub kind: u8,
    /// Intra16x16PredMode.
    pub i16_mode: u8,
    /// The coded_block_pattern an Intra_16x16 type implies.
    pub i16_cbp: u8,
    pub part: u8,
    /// Prediction of each of the (up to two) partitions.
    pub pred: [u8; 2],
    /// P_8x8ref0.
    pub ref0: bool,
}

impl MbType {
    pub fn is_intra(&self) -> bool {
        self.kind <= IPCM
    }
    pub fn num_parts(&self) -> usize {
        match self.part {
            P16X16 => 1,
            P16X8 | P8X16 => 2,
            _ => 4,
        }
    }
}

/// An I macroblock type, mb_type 0..25 of Table 7-11.
pub fn i_type(t: u32) -> Option<MbType> {
    match t {
        0 => Some(MbType { kind: I4, ..Default::default() }),
        1..=24 => {
            let k = t - 1;
            Some(MbType { kind: I16, i16_mode: (k % 4) as u8, i16_cbp: (((k / 4) % 3) << 4) as u8 | if t >= 13 { 15 } else { 0 }, ..Default::default() })
        }
        25 => Some(MbType { kind: IPCM, ..Default::default() }),
        _ => None,
    }
}

/// A P macroblock type (Table 7-13); 5.. are I types.
pub fn p_type(t: u32) -> Option<MbType> {
    match t {
        0 => Some(MbType { kind: PINTER, part: P16X16, pred: [L0, 0], ..Default::default() }),
        1 => Some(MbType { kind: PINTER, part: P16X8, pred: [L0, L0], ..Default::default() }),
        2 => Some(MbType { kind: PINTER, part: P8X16, pred: [L0, L0], ..Default::default() }),
        3 => Some(MbType { kind: P8X8, part: P8X8_, ..Default::default() }),
        4 => Some(MbType { kind: P8X8, part: P8X8_, ref0: true, ..Default::default() }),
        _ => i_type(t - 5),
    }
}

/// A B macroblock type (Table 7-14); 23.. are I types.
pub fn b_type(t: u32) -> Option<MbType> {
    const T: [(u8, u8, u8); 21] = [
        (P16X16, L0, 0),
        (P16X16, L1, 0),
        (P16X16, BI, 0),
        (P16X8, L0, L0),
        (P8X16, L0, L0),
        (P16X8, L1, L1),
        (P8X16, L1, L1),
        (P16X8, L0, L1),
        (P8X16, L0, L1),
        (P16X8, L1, L0),
        (P8X16, L1, L0),
        (P16X8, L0, BI),
        (P8X16, L0, BI),
        (P16X8, L1, BI),
        (P8X16, L1, BI),
        (P16X8, BI, L0),
        (P8X16, BI, L0),
        (P16X8, BI, L1),
        (P8X16, BI, L1),
        (P16X8, BI, BI),
        (P8X16, BI, BI),
    ];
    match t {
        0 => Some(MbType { kind: BDIRECT, part: P8X8_, ..Default::default() }),
        1..=21 => {
            let (part, a, b) = T[t as usize - 1];
            Some(MbType { kind: BINTER, part, pred: [a, b], ..Default::default() })
        }
        22 => Some(MbType { kind: B8X8, part: P8X8_, ..Default::default() }),
        _ => i_type(t - 23),
    }
}

/// A sub-macroblock type: (number of parts, width, height, prediction; 0 for direct).
pub fn sub_type(b_slice: bool, t: u32) -> Option<(u8, u8, u8, u8)> {
    if !b_slice {
        return match t {
            0 => Some((1, 8, 8, L0)),
            1 => Some((2, 8, 4, L0)),
            2 => Some((2, 4, 8, L0)),
            3 => Some((4, 4, 4, L0)),
            _ => None,
        };
    }
    match t {
        0 => Some((4, 4, 4, 0)),
        1 => Some((1, 8, 8, L0)),
        2 => Some((1, 8, 8, L1)),
        3 => Some((1, 8, 8, BI)),
        4 => Some((2, 8, 4, L0)),
        5 => Some((2, 4, 8, L0)),
        6 => Some((2, 8, 4, L1)),
        7 => Some((2, 4, 8, L1)),
        8 => Some((2, 8, 4, BI)),
        9 => Some((2, 4, 8, BI)),
        10 => Some((4, 4, 4, L0)),
        11 => Some((4, 4, 4, L1)),
        12 => Some((4, 4, 4, BI)),
        _ => None,
    }
}

/// luma4x4BlkIdx to the 4x4 block's raster index (6.4.3).
pub const BLK_RASTER: [usize; 16] = [0, 1, 4, 5, 2, 3, 6, 7, 8, 9, 12, 13, 10, 11, 14, 15];
/// The raster index of a 4x4 block to luma4x4BlkIdx.
pub const RASTER_BLK: [usize; 16] = [0, 1, 4, 5, 2, 3, 6, 7, 8, 9, 12, 13, 10, 11, 14, 15];
