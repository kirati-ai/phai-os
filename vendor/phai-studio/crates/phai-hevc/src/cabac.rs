//! CABAC (H.265 9.3): the arithmetic decoding engine (9.3.2.6, 9.3.4.3), lifted from phai-video's
//! H.264 engine (the two specs share it, Tables 9-52 and 9-53 the same numbers), and HEVC's
//! context variables: where each syntax element's contexts sit, their initValue for the three
//! initType (Tables 9-5 to 9-37) and their initialization (9.3.2.2).

/// The first context of each syntax element, in one array of contexts.
pub const SAO_MERGE: usize = 0;
pub const SAO_TYPE: usize = 1;
pub const SPLIT_CU: usize = 2; // 3
pub const TRANSQUANT_BYPASS: usize = 5;
pub const CU_SKIP: usize = 6; // 3
pub const PRED_MODE: usize = 9;
pub const PART_MODE: usize = 10; // 4
pub const PREV_INTRA: usize = 14;
pub const CHROMA_PRED: usize = 15;
pub const RQT_ROOT_CBF: usize = 16;
pub const MERGE_FLAG: usize = 17;
pub const MERGE_IDX: usize = 18;
pub const INTER_PRED_IDC: usize = 19; // 5
pub const REF_IDX: usize = 24; // 2
pub const MVP_FLAG: usize = 26;
pub const SPLIT_TRANSFORM: usize = 27; // 3
pub const CBF_LUMA: usize = 30; // 2
pub const CBF_CHROMA: usize = 32; // 5
pub const MVD_G0: usize = 37;
pub const MVD_G1: usize = 38;
pub const CU_QP_DELTA: usize = 39; // 2
pub const TRANSFORM_SKIP: usize = 41; // 2: luma, chroma
pub const LAST_X: usize = 43; // 18
pub const LAST_Y: usize = 61; // 18
pub const CSBF: usize = 79; // 4
pub const SIG: usize = 83; // 44: 42, then the transform skip luma and chroma
pub const GT1: usize = 127; // 24
pub const GT2: usize = 151; // 6
pub const RDPCM: usize = 157; // 2
pub const RDPCM_DIR: usize = 159; // 2
pub const CHROMA_QP_OFFSET_FLAG: usize = 161;
pub const CHROMA_QP_OFFSET_IDX: usize = 162;
pub const LOG2_RES_SCALE: usize = 163; // 8
pub const RES_SCALE_SIGN: usize = 171; // 2
pub const COUNT: usize = 173;

/// (first context, initValues for initType 0, 1, 2); 154 where an initType has none (the
/// element never occurs in such a slice).
#[rustfmt::skip]
static INIT: &[(usize, [&[u8]; 3])] = &[
    (SAO_MERGE, [&[153], &[153], &[153]]),
    (SAO_TYPE, [&[200], &[185], &[160]]),
    (SPLIT_CU, [&[139, 141, 157], &[107, 139, 126], &[107, 139, 126]]),
    (TRANSQUANT_BYPASS, [&[154], &[154], &[154]]),
    (CU_SKIP, [&[154, 154, 154], &[197, 185, 201], &[197, 185, 201]]),
    (PRED_MODE, [&[154], &[149], &[134]]),
    (PART_MODE, [&[184, 154, 154, 154], &[154, 139, 154, 154], &[154, 139, 154, 154]]),
    (PREV_INTRA, [&[184], &[154], &[183]]),
    (CHROMA_PRED, [&[63], &[152], &[152]]),
    (RQT_ROOT_CBF, [&[154], &[79], &[79]]),
    (MERGE_FLAG, [&[154], &[110], &[154]]),
    (MERGE_IDX, [&[154], &[122], &[137]]),
    (INTER_PRED_IDC, [&[154, 154, 154, 154, 154], &[95, 79, 63, 31, 31], &[95, 79, 63, 31, 31]]),
    (REF_IDX, [&[154, 154], &[153, 153], &[153, 153]]),
    (MVP_FLAG, [&[154], &[168], &[168]]),
    (SPLIT_TRANSFORM, [&[153, 138, 138], &[124, 138, 94], &[224, 167, 122]]),
    (CBF_LUMA, [&[111, 141], &[153, 111], &[153, 111]]),
    (CBF_CHROMA, [&[94, 138, 182, 154, 154], &[149, 107, 167, 154, 154], &[149, 92, 167, 154, 154]]),
    (MVD_G0, [&[154], &[140], &[169]]),
    (MVD_G1, [&[154], &[198], &[198]]),
    (CU_QP_DELTA, [&[154, 154], &[154, 154], &[154, 154]]),
    (TRANSFORM_SKIP, [&[139, 139], &[139, 139], &[139, 139]]),
    (LAST_X, [
        &[110, 110, 124, 125, 140, 153, 125, 127, 140, 109, 111, 143, 127, 111, 79, 108, 123, 63],
        &[125, 110, 94, 110, 95, 79, 125, 111, 110, 78, 110, 111, 111, 95, 94, 108, 123, 108],
        &[125, 110, 124, 110, 95, 94, 125, 111, 111, 79, 125, 126, 111, 111, 79, 108, 123, 93]]),
    (LAST_Y, [
        &[110, 110, 124, 125, 140, 153, 125, 127, 140, 109, 111, 143, 127, 111, 79, 108, 123, 63],
        &[125, 110, 94, 110, 95, 79, 125, 111, 110, 78, 110, 111, 111, 95, 94, 108, 123, 108],
        &[125, 110, 124, 110, 95, 94, 125, 111, 111, 79, 125, 126, 111, 111, 79, 108, 123, 93]]),
    (CSBF, [&[91, 171, 134, 141], &[121, 140, 61, 154], &[121, 140, 61, 154]]),
    (SIG, [
        &[111, 111, 125, 110, 110, 94, 124, 108, 124, 107, 125, 141, 179, 153, 125, 107, 125, 141, 179, 153, 125, 107, 125, 141, 179, 153, 125, 140, 139, 182, 182, 152, 136, 152, 136, 153, 136, 139, 111, 136, 139, 111,
          141, 111],
        &[155, 154, 139, 153, 139, 123, 123, 63, 153, 166, 183, 140, 136, 153, 154, 166, 183, 140, 136, 153, 154, 166, 183, 140, 136, 153, 154, 170, 153, 123, 123, 107, 121, 107, 121, 167, 151, 183, 140, 151, 183, 140,
          140, 140],
        &[170, 154, 139, 153, 139, 123, 123, 63, 124, 166, 183, 140, 136, 153, 154, 166, 183, 140, 136, 153, 154, 166, 183, 140, 136, 153, 154, 170, 153, 138, 138, 122, 121, 122, 121, 167, 151, 183, 140, 151, 183, 140,
          140, 140]]),
    (GT1, [
        &[140, 92, 137, 138, 140, 152, 138, 139, 153, 74, 149, 92, 139, 107, 122, 152, 140, 179, 166, 182, 140, 227, 122, 197],
        &[154, 196, 196, 167, 154, 152, 167, 182, 182, 134, 149, 136, 153, 121, 136, 137, 169, 194, 166, 167, 154, 167, 137, 182],
        &[154, 196, 167, 167, 154, 152, 167, 182, 182, 134, 149, 136, 153, 121, 136, 122, 169, 208, 166, 167, 154, 152, 167, 182]]),
    (GT2, [&[138, 153, 136, 167, 152, 152], &[107, 167, 91, 122, 107, 167], &[107, 167, 91, 107, 107, 167]]),
    (RDPCM, [&[139, 139], &[139, 139], &[139, 139]]),
    (RDPCM_DIR, [&[139, 139], &[139, 139], &[139, 139]]),
    (CHROMA_QP_OFFSET_FLAG, [&[154], &[154], &[154]]),
    (CHROMA_QP_OFFSET_IDX, [&[154], &[154], &[154]]),
    (LOG2_RES_SCALE, [&[154; 8], &[154; 8], &[154; 8]]),
    (RES_SCALE_SIGN, [&[154, 154], &[154, 154], &[154, 154]]),
];

/// The context variables of a slice (pStateIdx << 1 | valMps each), initialized for SliceQpY
/// and initType (9.3.2.2).
pub fn init_contexts(init_type: usize, qp: i32) -> [u8; COUNT] {
    let mut st = [0u8; COUNT];
    let qp = qp.clamp(0, 51);
    for (first, vals) in INIT {
        for (k, &v) in vals[init_type].iter().enumerate() {
            let m = (v >> 4) as i32 * 5 - 45;
            let n = (((v & 15) as i32) << 3) - 16;
            let pre = (((m * qp) >> 4) + n).clamp(1, 126);
            st[first + k] = if pre <= 63 { ((63 - pre) << 1) as u8 } else { (((pre - 64) << 1) | 1) as u8 };
        }
    }
    st
}

pub(crate) static RANGE_LPS: [[u8; 4]; 64] = [
    [128, 176, 208, 240],
    [128, 167, 197, 227],
    [128, 158, 187, 216],
    [123, 150, 178, 205],
    [116, 142, 169, 195],
    [111, 135, 160, 185],
    [105, 128, 152, 175],
    [100, 122, 144, 166],
    [95, 116, 137, 158],
    [90, 110, 130, 150],
    [85, 104, 123, 142],
    [81, 99, 117, 135],
    [77, 94, 111, 128],
    [73, 89, 105, 122],
    [69, 85, 100, 116],
    [66, 80, 95, 110],
    [62, 76, 90, 104],
    [59, 72, 86, 99],
    [56, 69, 81, 94],
    [53, 65, 77, 89],
    [51, 62, 73, 85],
    [48, 59, 69, 80],
    [46, 56, 66, 76],
    [43, 53, 63, 72],
    [41, 50, 59, 69],
    [39, 48, 56, 65],
    [37, 45, 54, 62],
    [35, 43, 51, 59],
    [33, 41, 48, 56],
    [32, 39, 46, 53],
    [30, 37, 43, 50],
    [29, 35, 41, 48],
    [27, 33, 39, 45],
    [26, 31, 37, 43],
    [24, 30, 35, 41],
    [23, 28, 33, 39],
    [22, 27, 32, 37],
    [21, 26, 30, 35],
    [20, 24, 29, 33],
    [19, 23, 27, 31],
    [18, 22, 26, 30],
    [17, 21, 25, 28],
    [16, 20, 23, 27],
    [15, 19, 22, 25],
    [14, 18, 21, 24],
    [14, 17, 20, 23],
    [13, 16, 19, 22],
    [12, 15, 18, 21],
    [12, 14, 17, 20],
    [11, 14, 16, 19],
    [11, 13, 15, 18],
    [10, 12, 15, 17],
    [10, 12, 14, 16],
    [9, 11, 13, 15],
    [9, 11, 12, 14],
    [8, 10, 12, 14],
    [8, 9, 11, 13],
    [7, 9, 11, 12],
    [7, 9, 10, 12],
    [7, 8, 10, 11],
    [6, 8, 9, 11],
    [6, 7, 9, 10],
    [6, 7, 8, 9],
    [2, 2, 2, 2],
];

/// transIdxLps and transIdxMps (Table 9-53).
pub(crate) static TRANS_LPS: [u8; 64] = [0, 0, 1, 2, 2, 4, 4, 5, 6, 7, 8, 9, 9, 11, 11, 12, 13, 13, 15, 15, 16, 16, 18, 18, 19, 19, 21, 21, 22, 22, 23, 24, 24, 25, 26, 26, 27, 27, 28, 29, 29, 30, 30, 30, 31, 32, 32, 33, 33, 33, 34, 34, 35, 35, 35, 36, 36, 36, 37, 37, 37, 38, 38, 63];
pub(crate) static TRANS_MPS: [u8; 64] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 62, 63];

/// The arithmetic decoding engine over a slice segment's data, and the context variables.
pub struct Engine<'a> {
    data: &'a [u8],
    /// the bit position in `data`: the next bit read_bits( ) would take
    pos: usize,
    range: u32,
    offset: u32,
    pub st: [u8; COUNT],
}

impl<'a> Engine<'a> {
    /// The engine started at byte `at` of `data` (9.3.2.6).
    pub fn new(data: &'a [u8], at: usize, st: [u8; COUNT]) -> Engine<'a> {
        let mut e = Engine { data, pos: at * 8, range: 510, offset: 0, st };
        e.offset = e.bits(9);
        e
    }

    /// Starts the engine again at the next byte boundary (after end_of_subset_one_bit, or after
    /// PCM samples): 9.3.2.6.
    pub fn restart(&mut self) {
        self.pos = (self.pos + 7) & !7;
        self.range = 510;
        self.offset = self.bits(9);
    }

    /// The next n bits (n at most 16), zeros past the end of the data.
    #[inline(always)]
    fn bits(&mut self, n: u32) -> u32 {
        let i = self.pos >> 3;
        let byte = |k: usize| self.data.get(i + k).copied().unwrap_or(0) as u32;
        let window = (byte(0) << 16) | (byte(1) << 8) | byte(2);
        let v = (window >> (24 - (self.pos & 7) as u32 - n)) & ((1 << n) - 1);
        self.pos += n as usize;
        v
    }

    /// Whether the engine read well past the data (a cut or lying stream).
    pub fn overrun(&self) -> bool {
        self.pos > self.data.len() * 8 + 16
    }

    /// DecodeDecision (9.3.4.3.2) with its state transition (9.3.4.3.2.2) and renormalization
    /// (9.3.4.3.3).
    #[inline]
    pub fn decision(&mut self, ctx: usize) -> u32 {
        let s = self.st[ctx];
        let state = (s >> 1) as usize;
        let mut mps = (s & 1) as u32;
        let lps = RANGE_LPS[state][((self.range >> 6) & 3) as usize] as u32;
        self.range -= lps;
        let bin;
        if self.offset >= self.range {
            bin = 1 - mps;
            self.offset -= self.range;
            self.range = lps;
            if state == 0 {
                mps = 1 - mps;
            }
            self.st[ctx] = (TRANS_LPS[state] << 1) | mps as u8;
        } else {
            bin = mps;
            self.st[ctx] = (TRANS_MPS[state] << 1) | mps as u8;
        }
        if self.range < 256 {
            let n = self.range.leading_zeros() - 23;
            self.range <<= n;
            self.offset = (self.offset << n) | self.bits(n);
        }
        bin
    }

    /// DecodeBypass (9.3.4.3.4).
    #[inline]
    pub fn bypass(&mut self) -> u32 {
        self.offset = (self.offset << 1) | self.bits(1);
        if self.offset >= self.range {
            self.offset -= self.range;
            1
        } else {
            0
        }
    }

    /// n bypass bins, most significant first (FL binarizations).
    #[inline]
    pub fn bypass_bits(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for _ in 0..n {
            v = (v << 1) | self.bypass();
        }
        v
    }

    /// DecodeTerminate (9.3.4.3.5).
    pub fn terminate(&mut self) -> u32 {
        self.range -= 2;
        if self.offset >= self.range {
            1
        } else {
            if self.range < 256 {
                let n = self.range.leading_zeros() - 23;
                self.range <<= n;
                self.offset = (self.offset << n) | self.bits(n);
            }
            0
        }
    }

    /// The alignment before aligned bypass decoding (9.3.4.3.6).
    pub fn align_bypass(&mut self) {
        self.range = 256;
    }

    /// PCM samples after pcm_flag (7.3.8.7): from the next byte boundary, `n` bits each; then
    /// the engine starts again (9.3.1).
    pub fn pcm(&mut self, n: u32) -> u32 {
        if n <= 16 {
            self.bits(n)
        } else {
            (self.bits(16) << (n - 16)) | self.bits(n - 16)
        }
    }

    /// Aligns to the next byte before PCM samples (pcm_alignment_zero_bit).
    pub fn pcm_align(&mut self) {
        self.pos = (self.pos + 7) & !7;
    }

    /// Starts the engine again where PCM samples end.
    pub fn pcm_end(&mut self) {
        self.range = 510;
        self.offset = self.bits(9);
    }
}
