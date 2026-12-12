//! What is kept of each macroblock of the picture being decoded, for its neighbours (6.4.11),
//! for deblocking (8.7) and for the motion later pictures read (8.4.1.2).

use super::pic::Mv;

#[derive(Clone, Copy, Debug)]
pub struct MbInfo {
    /// The slice it belongs to (1 and up); 0 while not decoded.
    pub slice: u32,
    pub field: bool,
    pub intra: bool,
    pub mv: [[Mv; 16]; 2],
    pub ref_idx: [[i8; 4]; 2],
    pub ref_pic: [[u32; 4]; 2],
}

impl Default for MbInfo {
    fn default() -> Self {
        MbInfo { slice: 0, field: false, intra: true, mv: [[Mv::ZERO; 16]; 2], ref_idx: [[-1; 4]; 2], ref_pic: [[0; 4]; 2] }
    }
}
