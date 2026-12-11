//! VP9's probabilities: the trees (spec 9.3), the default tables (spec 10.5), the frame context
//! that holds them, the counts kept while decoding, and the adaptation after each frame
//! (spec 8.4.2-8.4.4).
//!
//! The default tables were written from memory of the spec: lib.rs lists what to check.

// ---- trees: pairs; a positive entry is the index of the next pair, zero or below -leaf ----

pub const INTRA_MODE_TREE: [i8; 18] = [0, 2, -9, 4, -1, 6, 8, 12, -2, 10, -4, -5, -3, 14, -8, 16, -6, -7];
pub const SEGMENT_TREE: [i8; 14] = [2, 4, 6, 8, 10, 12, 0, -1, -2, -3, -4, -5, -6, -7];
pub const PARTITION_TREE: [i8; 6] = [0, 2, -1, 4, -2, -3];
/// Leaves are offsets from NEARESTMV: ZEROMV (2), NEARESTMV (0), NEARMV (1), NEWMV (3).
pub const INTER_MODE_TREE: [i8; 6] = [-2, 2, 0, 4, -1, -3];
/// Leaves: REGULAR (0), SMOOTH (1), SHARP (2).
pub const INTERP_FILTER_TREE: [i8; 4] = [0, 2, -1, -2];
pub const MV_JOINT_TREE: [i8; 6] = [0, 2, -1, 4, -2, -3];
pub const MV_CLASS_TREE: [i8; 20] = [0, 2, -1, 4, 6, 8, -2, -3, 10, 12, -4, -5, -6, 14, 16, 18, -7, -8, -9, -10];
pub const MV_FR_TREE: [i8; 6] = [0, 2, -1, 4, -2, -3];
/// The token tree past ONE_TOKEN (node 2 on): TWO (2) .. CAT6 (10); its probabilities are the
/// pareto row of the context's third probability.
pub const TOKEN_TREE_HIGH: [i8; 16] = [2, 6, -2, 4, -3, -4, 8, 10, -5, -6, 12, 14, -7, -8, -9, -10];

// ---- the frame context ----

pub type CoefProbs = [[[[[[u8; 3]; 6]; 6]; 2]; 2]; 4];

#[derive(Clone)]
pub struct FrameContext {
    pub tx8: [[u8; 1]; 2],
    pub tx16: [[u8; 2]; 2],
    pub tx32: [[u8; 3]; 2],
    /// [tx size][plane > 0][is inter][band][context][node]
    pub coef: CoefProbs,
    pub skip: [u8; 3],
    pub inter_mode: [[u8; 3]; 7],
    pub interp_filter: [[u8; 2]; 4],
    pub is_inter: [u8; 4],
    pub comp_mode: [u8; 5],
    pub single_ref: [[u8; 2]; 5],
    pub comp_ref: [u8; 5],
    pub y_mode: [[u8; 9]; 4],
    pub uv_mode: [[u8; 9]; 10],
    pub partition: [[u8; 3]; 16],
    pub mv_joint: [u8; 3],
    pub mv_sign: [u8; 2],
    pub mv_class: [[u8; 10]; 2],
    pub mv_class0_bit: [u8; 2],
    pub mv_bits: [[u8; 10]; 2],
    pub mv_class0_fr: [[[u8; 3]; 2]; 2],
    pub mv_fr: [[u8; 3]; 2],
    pub mv_class0_hp: [u8; 2],
    pub mv_hp: [u8; 2],
}

impl Default for FrameContext {
    /// setup_past_independence's probabilities (spec 8.4.1... the defaults of 10.5).
    fn default() -> Self {
        let mut coef = [[[[[[0u8; 3]; 6]; 6]; 2]; 2]; 4];
        let mut at = 0;
        for tx in coef.iter_mut() {
            for plane in tx.iter_mut() {
                for re in plane.iter_mut() {
                    for (band, b) in re.iter_mut().enumerate() {
                        let n = if band == 0 { 3 } else { 6 };
                        for ctx in b.iter_mut().take(n) {
                            ctx.copy_from_slice(&DEFAULT_COEF[at..at + 3]);
                            at += 3;
                        }
                    }
                }
            }
        }
        FrameContext {
            tx8: [[100], [66]],
            tx16: [[20, 152], [15, 101]],
            tx32: [[3, 136, 37], [5, 52, 13]],
            coef,
            skip: [192, 128, 64],
            inter_mode: [[2, 173, 34], [7, 145, 85], [7, 166, 63], [7, 94, 66], [8, 64, 46], [17, 81, 31], [25, 29, 30]],
            interp_filter: [[235, 162], [36, 255], [34, 3], [149, 144]],
            is_inter: [9, 102, 187, 225],
            comp_mode: [239, 183, 119, 96, 41],
            single_ref: [[33, 16], [77, 74], [142, 142], [172, 170], [238, 247]],
            comp_ref: [50, 126, 123, 221, 226],
            y_mode: [
                [65, 32, 18, 144, 162, 194, 41, 51, 98],
                [132, 68, 18, 165, 217, 196, 45, 40, 78],
                [173, 80, 19, 176, 240, 193, 64, 35, 46],
                [221, 135, 38, 194, 248, 121, 96, 85, 29],
            ],
            uv_mode: [
                [120, 7, 76, 176, 208, 126, 28, 54, 103],
                [48, 12, 154, 155, 139, 90, 34, 117, 119],
                [67, 6, 25, 204, 243, 158, 13, 21, 96],
                [97, 5, 44, 131, 176, 139, 48, 68, 97],
                [83, 5, 42, 156, 111, 152, 26, 49, 152],
                [80, 5, 58, 178, 74, 83, 33, 62, 145],
                [86, 5, 32, 154, 192, 168, 14, 22, 163],
                [85, 5, 32, 156, 216, 148, 19, 29, 73],
                [77, 7, 64, 116, 132, 122, 37, 126, 120],
                [101, 21, 107, 181, 192, 103, 19, 67, 125],
            ],
            partition: [
                [199, 122, 141], [147, 63, 159], [148, 133, 118], [121, 104, 114],
                [174, 73, 87], [92, 41, 83], [82, 99, 50], [53, 39, 39],
                [177, 58, 59], [68, 26, 63], [52, 79, 25], [17, 14, 12],
                [222, 34, 30], [72, 16, 44], [58, 32, 12], [10, 7, 6],
            ],
            mv_joint: [32, 64, 96],
            mv_sign: [128, 128],
            mv_class: [[224, 144, 192, 168, 192, 176, 192, 198, 198, 245], [216, 128, 176, 160, 176, 176, 192, 198, 198, 208]],
            mv_class0_bit: [216, 208],
            mv_bits: [[136, 140, 148, 160, 176, 192, 224, 234, 234, 240], [136, 140, 148, 160, 176, 192, 224, 234, 234, 240]],
            mv_class0_fr: [[[128, 128, 64], [96, 112, 64]], [[128, 128, 64], [96, 112, 64]]],
            mv_fr: [[64, 96, 64], [64, 96, 64]],
            mv_class0_hp: [160, 160],
            mv_hp: [128, 128],
        }
    }
}

/// The key frames' partition probabilities (spec 10.5 kf_partition_probs).
pub const KF_PARTITION: [[u8; 3]; 16] = [
    [158, 97, 94], [93, 24, 99], [85, 119, 44], [62, 59, 67],
    [149, 53, 53], [94, 20, 48], [83, 53, 24], [52, 18, 18],
    [150, 40, 39], [78, 12, 26], [67, 33, 11], [24, 7, 5],
    [174, 35, 49], [68, 11, 27], [57, 15, 9], [12, 3, 3],
];

/// The key frames' chroma modes by luma mode (spec 10.5 kf_uv_mode_probs).
pub const KF_UV_MODE: [[u8; 9]; 10] = [
    [144, 11, 54, 157, 195, 130, 46, 58, 108],
    [118, 15, 123, 148, 131, 101, 44, 93, 131],
    [113, 12, 23, 188, 226, 142, 26, 32, 125],
    [120, 11, 50, 123, 163, 135, 64, 77, 103],
    [113, 9, 36, 155, 111, 157, 32, 44, 161],
    [116, 9, 55, 176, 76, 96, 37, 61, 149],
    [115, 9, 28, 141, 161, 167, 21, 25, 193],
    [120, 12, 32, 145, 195, 142, 32, 38, 86],
    [116, 12, 64, 120, 140, 125, 49, 115, 121],
    [102, 19, 66, 162, 182, 122, 35, 59, 128],
];

/// The key frames' luma modes by the modes above and left (spec 10.5 kf_y_mode_probs).
pub const KF_Y_MODE: [[[u8; 9]; 10]; 10] = [
    [
        [137, 30, 42, 148, 151, 207, 70, 52, 91], [92, 45, 102, 136, 116, 180, 74, 90, 100], [73, 32, 19, 187, 222, 215, 46, 34, 100], [91, 30, 32, 116, 121, 186, 93, 86, 94], [72, 35, 36, 149, 68, 206, 68, 63, 105],
        [73, 31, 28, 138, 57, 124, 55, 122, 151], [67, 23, 21, 140, 126, 197, 40, 37, 171], [86, 27, 28, 128, 154, 212, 45, 43, 53], [74, 32, 27, 107, 86, 160, 63, 134, 102], [59, 67, 44, 140, 161, 202, 78, 67, 119],
    ],
    [
        [63, 36, 126, 146, 123, 158, 60, 90, 96], [43, 46, 168, 134, 107, 128, 69, 142, 92], [44, 29, 68, 159, 201, 177, 50, 57, 77], [58, 38, 76, 114, 97, 172, 78, 133, 92], [46, 41, 76, 140, 63, 184, 69, 112, 57],
        [38, 32, 85, 140, 46, 112, 54, 151, 133], [39, 27, 61, 131, 110, 175, 44, 75, 136], [52, 30, 74, 113, 130, 175, 51, 64, 58], [47, 35, 80, 100, 74, 143, 64, 163, 74], [36, 61, 116, 114, 128, 162, 80, 125, 82],
    ],
    [
        [82, 26, 26, 171, 208, 204, 44, 32, 105], [55, 44, 68, 166, 179, 192, 57, 57, 108], [42, 26, 11, 199, 241, 228, 23, 15, 85], [68, 42, 19, 131, 160, 199, 55, 52, 83], [58, 50, 25, 139, 115, 232, 39, 52, 118],
        [50, 35, 33, 153, 104, 162, 64, 59, 131], [44, 24, 16, 150, 177, 202, 33, 19, 156], [55, 27, 12, 153, 203, 218, 26, 27, 49], [53, 49, 21, 110, 116, 168, 59, 80, 76], [38, 72, 19, 168, 203, 212, 50, 50, 107],
    ],
    [
        [103, 26, 36, 129, 132, 201, 83, 80, 93], [59, 38, 83, 112, 103, 162, 98, 136, 90], [62, 30, 23, 158, 200, 207, 59, 57, 50], [67, 30, 29, 84, 86, 191, 102, 91, 59], [60, 32, 33, 112, 71, 220, 64, 89, 104],
        [53, 26, 34, 130, 56, 149, 84, 120, 103], [53, 21, 23, 133, 109, 210, 56, 77, 172], [77, 19, 29, 112, 142, 228, 55, 66, 36], [61, 29, 29, 93, 97, 165, 83, 175, 162], [47, 47, 43, 114, 137, 181, 100, 99, 95],
    ],
    [
        [69, 23, 29, 128, 83, 199, 46, 44, 101], [53, 40, 55, 139, 69, 183, 61, 80, 110], [40, 29, 19, 161, 180, 207, 43, 24, 91], [60, 34, 19, 105, 61, 198, 53, 64, 89], [52, 31, 22, 158, 40, 209, 58, 62, 89],
        [44, 31, 29, 147, 46, 158, 56, 102, 198], [35, 19, 12, 135, 87, 209, 41, 45, 167], [55, 25, 21, 118, 95, 215, 38, 39, 66], [51, 38, 25, 113, 58, 164, 70, 93, 97], [47, 54, 34, 146, 108, 203, 72, 103, 151],
    ],
    [
        [64, 19, 37, 156, 66, 138, 49, 95, 133], [46, 27, 80, 150, 55, 124, 55, 121, 135], [36, 23, 27, 165, 149, 166, 54, 64, 118], [53, 21, 36, 131, 63, 163, 60, 109, 81], [40, 26, 35, 154, 40, 185, 51, 97, 123],
        [35, 19, 34, 179, 19, 97, 48, 129, 124], [36, 20, 26, 136, 62, 164, 33, 77, 154], [45, 18, 32, 130, 90, 157, 40, 79, 91], [45, 26, 28, 129, 45, 129, 49, 147, 123], [38, 44, 51, 136, 74, 162, 57, 97, 121],
    ],
    [
        [75, 17, 22, 136, 138, 185, 32, 34, 166], [56, 39, 58, 133, 117, 173, 48, 53, 187], [35, 21, 12, 161, 212, 207, 20, 23, 145], [56, 29, 19, 117, 109, 181, 55, 68, 112], [47, 29, 17, 153, 64, 220, 59, 51, 114],
        [46, 16, 24, 136, 76, 147, 41, 64, 172], [34, 17, 11, 108, 152, 187, 13, 15, 209], [51, 24, 14, 115, 133, 209, 32, 26, 104], [55, 30, 18, 122, 79, 179, 44, 88, 116], [37, 49, 25, 129, 168, 164, 41, 54, 148],
    ],
    [
        [82, 22, 32, 127, 143, 213, 39, 41, 70], [62, 44, 61, 123, 105, 189, 48, 57, 64], [47, 25, 17, 175, 222, 220, 24, 30, 86], [68, 36, 17, 106, 102, 206, 59, 74, 74], [57, 39, 23, 151, 68, 216, 55, 63, 58],
        [49, 30, 35, 141, 70, 168, 82, 40, 115], [51, 25, 15, 136, 129, 202, 38, 35, 139], [68, 26, 16, 111, 141, 215, 29, 28, 28], [59, 39, 19, 114, 75, 180, 77, 104, 42], [40, 61, 26, 126, 152, 206, 61, 59, 93],
    ],
    [
        [78, 23, 39, 111, 117, 170, 74, 124, 94], [48, 34, 86, 101, 92, 146, 78, 179, 134], [47, 22, 24, 138, 187, 178, 68, 69, 59], [56, 25, 33, 105, 112, 187, 95, 177, 129], [48, 31, 27, 114, 63, 183, 82, 116, 56],
        [43, 28, 37, 121, 63, 123, 61, 192, 169], [42, 17, 24, 109, 97, 177, 56, 76, 122], [58, 18, 28, 105, 139, 182, 70, 92, 63], [46, 23, 32, 74, 86, 150, 67, 183, 88], [36, 38, 48, 92, 122, 165, 88, 137, 91],
    ],
    [
        [65, 70, 60, 155, 159, 199, 61, 60, 81], [44, 78, 115, 132, 119, 173, 71, 112, 93], [39, 38, 21, 184, 227, 206, 42, 32, 64], [58, 47, 36, 124, 137, 193, 80, 82, 78], [49, 50, 35, 144, 95, 205, 63, 78, 59],
        [41, 53, 52, 148, 71, 142, 65, 128, 51], [40, 36, 28, 143, 143, 202, 40, 55, 137], [52, 34, 29, 129, 183, 227, 42, 35, 43], [42, 44, 44, 104, 105, 164, 64, 130, 80], [43, 81, 53, 140, 169, 204, 68, 84, 72],
    ],
];

// ---- counts ----

pub type CoefCounts = [[[[[[u32; 4]; 6]; 6]; 2]; 2]; 4];
pub type MoreCoefCounts = [[[[[[u32; 2]; 6]; 6]; 2]; 2]; 4];

/// What was decoded in a frame, for the adaptation after it (spec 8.4.2: the counting process).
#[derive(Clone)]
pub struct Counts {
    /// [tx][plane > 0][is inter][band][ctx][ZERO, ONE, TWO or more, (unused)]
    pub coef: CoefCounts,
    /// [..][more_coefs 0 / 1]
    pub more_coefs: MoreCoefCounts,
    pub skip: [[u32; 2]; 3],
    pub tx8: [[u32; 2]; 2],
    pub tx16: [[u32; 3]; 2],
    pub tx32: [[u32; 4]; 2],
    pub inter_mode: [[u32; 4]; 7],
    pub interp_filter: [[u32; 3]; 4],
    pub is_inter: [[u32; 2]; 4],
    pub comp_mode: [[u32; 2]; 5],
    pub single_ref: [[[u32; 2]; 2]; 5],
    pub comp_ref: [[u32; 2]; 5],
    pub y_mode: [[u32; 10]; 4],
    pub uv_mode: [[u32; 10]; 10],
    pub partition: [[u32; 4]; 16],
    pub mv_joint: [u32; 4],
    pub mv_sign: [[u32; 2]; 2],
    pub mv_class: [[u32; 11]; 2],
    pub mv_class0_bit: [[u32; 2]; 2],
    pub mv_bits: [[[u32; 2]; 10]; 2],
    pub mv_class0_fr: [[[u32; 4]; 2]; 2],
    pub mv_fr: [[u32; 4]; 2],
    pub mv_class0_hp: [[u32; 2]; 2],
    pub mv_hp: [[u32; 2]; 2],
}

impl Default for Counts {
    fn default() -> Self {
        Counts {
            coef: [[[[[[0; 4]; 6]; 6]; 2]; 2]; 4],
            more_coefs: [[[[[[0; 2]; 6]; 6]; 2]; 2]; 4],
            skip: [[0; 2]; 3],
            tx8: [[0; 2]; 2],
            tx16: [[0; 3]; 2],
            tx32: [[0; 4]; 2],
            inter_mode: [[0; 4]; 7],
            interp_filter: [[0; 3]; 4],
            is_inter: [[0; 2]; 4],
            comp_mode: [[0; 2]; 5],
            single_ref: [[[0; 2]; 2]; 5],
            comp_ref: [[0; 2]; 5],
            y_mode: [[0; 10]; 4],
            uv_mode: [[0; 10]; 10],
            partition: [[0; 4]; 16],
            mv_joint: [0; 4],
            mv_sign: [[0; 2]; 2],
            mv_class: [[0; 11]; 2],
            mv_class0_bit: [[0; 2]; 2],
            mv_bits: [[[0; 2]; 10]; 2],
            mv_class0_fr: [[[0; 4]; 2]; 2],
            mv_fr: [[0; 4]; 2],
            mv_class0_hp: [[0; 2]; 2],
            mv_hp: [[0; 2]; 2],
        }
    }
}

impl Counts {
    /// Adds another tile's counts (tiles may be decoded apart; the sum is the frame's).
    pub fn add(&mut self, o: &Counts) {
        fn add_flat<const N: usize>(a: &mut [u32; N], b: &[u32; N]) {
            for (x, y) in a.iter_mut().zip(b) {
                *x = x.wrapping_add(*y);
            }
        }
        macro_rules! each {
            ($a:expr, $b:expr) => {
                for (x, y) in $a.iter_mut().zip($b.iter()) {
                    add_flat(x, y);
                }
            };
        }
        for (t, u) in self.coef.iter_mut().zip(&o.coef) {
            for (p, q) in t.iter_mut().zip(u) {
                for (r, s) in p.iter_mut().zip(q) {
                    for (b, c) in r.iter_mut().zip(s) {
                        each!(b, c);
                    }
                }
            }
        }
        for (t, u) in self.more_coefs.iter_mut().zip(&o.more_coefs) {
            for (p, q) in t.iter_mut().zip(u) {
                for (r, s) in p.iter_mut().zip(q) {
                    for (b, c) in r.iter_mut().zip(s) {
                        each!(b, c);
                    }
                }
            }
        }
        each!(self.skip, o.skip);
        each!(self.tx8, o.tx8);
        each!(self.tx16, o.tx16);
        each!(self.tx32, o.tx32);
        each!(self.inter_mode, o.inter_mode);
        each!(self.interp_filter, o.interp_filter);
        each!(self.is_inter, o.is_inter);
        each!(self.comp_mode, o.comp_mode);
        for (a, b) in self.single_ref.iter_mut().zip(&o.single_ref) {
            each!(a, b);
        }
        each!(self.comp_ref, o.comp_ref);
        each!(self.y_mode, o.y_mode);
        each!(self.uv_mode, o.uv_mode);
        each!(self.partition, o.partition);
        add_flat(&mut self.mv_joint, &o.mv_joint);
        each!(self.mv_sign, o.mv_sign);
        each!(self.mv_class, o.mv_class);
        each!(self.mv_class0_bit, o.mv_class0_bit);
        for (a, b) in self.mv_bits.iter_mut().zip(&o.mv_bits) {
            each!(a, b);
        }
        for (a, b) in self.mv_class0_fr.iter_mut().zip(&o.mv_class0_fr) {
            each!(a, b);
        }
        each!(self.mv_fr, o.mv_fr);
        each!(self.mv_class0_hp, o.mv_class0_hp);
        each!(self.mv_hp, o.mv_hp);
    }
}

// ---- adaptation (spec 8.4.2) ----

/// merge_prob: the probability moved toward what was counted, by at most `max_update`/256.
pub fn merge_prob(pre: u8, ct0: u32, ct1: u32, count_sat: u32, max_update: u32) -> u8 {
    let den = ct0 as u64 + ct1 as u64;
    let prob = if den == 0 { 128 } else { ((ct0 as u64 * 256 + (den >> 1)) / den).clamp(1, 255) as u32 };
    let count = den.min(count_sat as u64) as u32;
    let factor = max_update * count / count_sat;
    ((pre as u32 * (256 - factor) + prob * factor + 128) >> 8) as u8
}

/// merge_probs: the same over a tree; returns the count below node `i`.
pub fn merge_probs(tree: &[i8], i: usize, probs: &mut [u8], counts: &[u32], count_sat: u32, max_update: u32) -> u32 {
    let s = tree[i];
    let left = if s <= 0 { counts[(-s) as usize] } else { merge_probs(tree, s as usize, probs, counts, count_sat, max_update) };
    let r = tree[i + 1];
    let right = if r <= 0 { counts[(-r) as usize] } else { merge_probs(tree, r as usize, probs, counts, count_sat, max_update) };
    probs[i >> 1] = merge_prob(probs[i >> 1], left, right, count_sat, max_update);
    left.wrapping_add(right)
}

const MODE_SAT: u32 = 20;
const MODE_UPDATE: u32 = 128;

fn adapt_tree(tree: &[i8], probs: &mut [u8], counts: &[u32]) {
    merge_probs(tree, 0, probs, counts, MODE_SAT, MODE_UPDATE);
}

fn adapt_bin(p: &mut u8, c: &[u32; 2]) {
    *p = merge_prob(*p, c[0], c[1], MODE_SAT, MODE_UPDATE);
}

/// The coefficient probabilities' adaptation (spec 8.4.3). `pre` is the context the frame started
/// from (the saved one), `fc` receives the result.
pub fn adapt_coef(fc: &mut FrameContext, pre: &FrameContext, c: &Counts, frame_is_intra: bool, last_was_key: bool, max_tx: usize) {
    let update = if !frame_is_intra && last_was_key { 128 } else { 112 };
    let sat = 24;
    for t in 0..=max_tx.min(3) {
        for i in 0..2 {
            for j in 0..2 {
                for k in 0..6 {
                    let n = if k == 0 { 3 } else { 6 };
                    for l in 0..n {
                        let p = &pre.coef[t][i][j][k][l];
                        let tok = &c.coef[t][i][j][k][l];
                        let more = &c.more_coefs[t][i][j][k][l];
                        let out = &mut fc.coef[t][i][j][k][l];
                        out[0] = merge_prob(p[0], more[0], more[1], sat, update);
                        out[1] = merge_prob(p[1], tok[0], tok[1].wrapping_add(tok[2]), sat, update);
                        out[2] = merge_prob(p[2], tok[1], tok[2], sat, update);
                    }
                }
            }
        }
    }
}

/// The adaptation of everything else (spec 8.4.4), for frames that are not intra.
pub fn adapt_noncoef(fc: &mut FrameContext, pre: &FrameContext, c: &Counts, switchable: bool, tx_select: bool, allow_hp: bool) {
    for i in 0..4 {
        fc.is_inter[i] = pre.is_inter[i];
        adapt_bin(&mut fc.is_inter[i], &c.is_inter[i]);
    }
    for i in 0..5 {
        fc.comp_mode[i] = pre.comp_mode[i];
        adapt_bin(&mut fc.comp_mode[i], &c.comp_mode[i]);
        fc.comp_ref[i] = pre.comp_ref[i];
        adapt_bin(&mut fc.comp_ref[i], &c.comp_ref[i]);
        for j in 0..2 {
            fc.single_ref[i][j] = pre.single_ref[i][j];
            adapt_bin(&mut fc.single_ref[i][j], &c.single_ref[i][j]);
        }
    }
    for i in 0..7 {
        fc.inter_mode[i] = pre.inter_mode[i];
        // counts are kept by mode - NEARESTMV: NEAREST, NEAR, ZERO, NEW
        adapt_tree(&INTER_MODE_TREE, &mut fc.inter_mode[i], &c.inter_mode[i]);
    }
    for i in 0..4 {
        fc.y_mode[i] = pre.y_mode[i];
        adapt_tree(&INTRA_MODE_TREE, &mut fc.y_mode[i], &c.y_mode[i]);
    }
    for i in 0..10 {
        fc.uv_mode[i] = pre.uv_mode[i];
        adapt_tree(&INTRA_MODE_TREE, &mut fc.uv_mode[i], &c.uv_mode[i]);
    }
    for i in 0..16 {
        fc.partition[i] = pre.partition[i];
        adapt_tree(&PARTITION_TREE, &mut fc.partition[i], &c.partition[i]);
    }
    if switchable {
        for i in 0..4 {
            fc.interp_filter[i] = pre.interp_filter[i];
            adapt_tree(&INTERP_FILTER_TREE, &mut fc.interp_filter[i], &c.interp_filter[i]);
        }
    }
    if tx_select {
        for i in 0..2 {
            let t = &c.tx8[i];
            fc.tx8[i][0] = merge_prob(pre.tx8[i][0], t[0], t[1], MODE_SAT, MODE_UPDATE);
            let t = &c.tx16[i];
            fc.tx16[i][0] = merge_prob(pre.tx16[i][0], t[0], t[1] + t[2], MODE_SAT, MODE_UPDATE);
            fc.tx16[i][1] = merge_prob(pre.tx16[i][1], t[1], t[2], MODE_SAT, MODE_UPDATE);
            let t = &c.tx32[i];
            fc.tx32[i][0] = merge_prob(pre.tx32[i][0], t[0], t[1] + t[2] + t[3], MODE_SAT, MODE_UPDATE);
            fc.tx32[i][1] = merge_prob(pre.tx32[i][1], t[1], t[2] + t[3], MODE_SAT, MODE_UPDATE);
            fc.tx32[i][2] = merge_prob(pre.tx32[i][2], t[2], t[3], MODE_SAT, MODE_UPDATE);
        }
    }
    for i in 0..3 {
        fc.skip[i] = pre.skip[i];
        adapt_bin(&mut fc.skip[i], &c.skip[i]);
    }
    // motion vectors (spec 8.4.4, adapt_mv_probs)
    fc.mv_joint = pre.mv_joint;
    adapt_tree(&MV_JOINT_TREE, &mut fc.mv_joint, &c.mv_joint);
    for i in 0..2 {
        fc.mv_sign[i] = pre.mv_sign[i];
        adapt_bin(&mut fc.mv_sign[i], &c.mv_sign[i]);
        fc.mv_class[i] = pre.mv_class[i];
        adapt_tree(&MV_CLASS_TREE, &mut fc.mv_class[i], &c.mv_class[i]);
        fc.mv_class0_bit[i] = pre.mv_class0_bit[i];
        adapt_bin(&mut fc.mv_class0_bit[i], &c.mv_class0_bit[i]);
        for j in 0..10 {
            fc.mv_bits[i][j] = pre.mv_bits[i][j];
            adapt_bin(&mut fc.mv_bits[i][j], &c.mv_bits[i][j]);
        }
        for j in 0..2 {
            fc.mv_class0_fr[i][j] = pre.mv_class0_fr[i][j];
            adapt_tree(&MV_FR_TREE, &mut fc.mv_class0_fr[i][j], &c.mv_class0_fr[i][j]);
        }
        fc.mv_fr[i] = pre.mv_fr[i];
        adapt_tree(&MV_FR_TREE, &mut fc.mv_fr[i], &c.mv_fr[i]);
        if allow_hp {
            fc.mv_class0_hp[i] = pre.mv_class0_hp[i];
            adapt_bin(&mut fc.mv_class0_hp[i], &c.mv_class0_hp[i]);
            fc.mv_hp[i] = pre.mv_hp[i];
            adapt_bin(&mut fc.mv_hp[i], &c.mv_hp[i]);
        }
    }
}

// ---- forward updates (spec 6.3, 9.2: diff_update_prob) ----

/// inv_map_table (spec 6.3... inv_remap_prob): the twenty values 7 + 13k first, then every
/// other value of 1..=253 in order, then 253 again as a pad (decode_term_subexp gives up to 254).
pub static INV_MAP: [u8; 255] = {
    let mut t = [0u8; 255];
    let mut i = 0;
    while i < 20 {
        t[i] = (7 + 13 * i) as u8;
        i += 1;
    }
    let mut x = 1;
    let mut n = 20;
    while x <= 253 {
        if !(x >= 7 && (x - 7) % 13 == 0) {
            t[n] = x as u8;
            n += 1;
        }
        x += 1;
    }
    t[254] = 253;
    t
};

fn inv_recenter_nonneg(v: u32, m: u32) -> u32 {
    if v > 2 * m {
        v
    } else if v & 1 == 1 {
        m - ((v + 1) >> 1)
    } else {
        m + (v >> 1)
    }
}

/// inv_remap_prob(deltaProb, prob).
pub fn inv_remap_prob(delta: u32, prob: u8) -> u8 {
    let v = INV_MAP[(delta as usize).min(254)] as u32;
    let m = (prob as u32).saturating_sub(1);
    let r = if (m << 1) <= 255 { 1 + inv_recenter_nonneg(v, m) } else { 255 - inv_recenter_nonneg(v, 255 - 1 - m) };
    r.clamp(1, 255) as u8
}

include!("probs_tables.rs");
