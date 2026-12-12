//! A decoded picture as it is kept: its three planes of samples (one frame; a field is every
//! other row of it) and what later pictures need of its macroblocks for direct prediction
//! (8.4.1.2.1: the motion vectors, reference indices and pictures, intra or not, field or frame).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mv {
    pub x: i16,
    pub y: i16,
}

impl Mv {
    pub const ZERO: Mv = Mv { x: 0, y: 0 };
    pub fn new(x: i32, y: i32) -> Mv {
        Mv { x: x.clamp(-32768, 32767) as i16, y: y.clamp(-32768, 32767) as i16 }
    }
}

/// The motion of one macroblock, kept with its picture.
#[derive(Clone, Copy, Debug)]
pub struct MbMotion {
    /// [list][4x4 block in raster order within the macroblock]
    pub mv: [[Mv; 16]; 2],
    /// [list][8x8 block]; -1 when the list is not used.
    pub ref_idx: [[i8; 4]; 2],
    /// [list][8x8 block]: which picture was referred (`ref_id`), 0 for none.
    pub ref_pic: [[u32; 4]; 2],
    pub intra: bool,
    pub field: bool,
}

impl Default for MbMotion {
    fn default() -> Self {
        MbMotion { mv: [[Mv::ZERO; 16]; 2], ref_idx: [[-1; 4]; 2], ref_pic: [[0; 4]; 2], intra: true, field: false }
    }
}

/// The identity of a reference picture: its frame store and which of it (0 the frame, 1 the top
/// field, 2 the bottom field).
pub fn ref_id(store: u32, structure: u8) -> u32 {
    (store << 2) | structure as u32
}

/// How a picture was coded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Coding {
    #[default]
    Frame,
    Mbaff,
    /// Two fields (or one): `motion` holds the top field's macroblocks, then the bottom field's.
    Fields,
}

#[derive(Clone, Debug, Default)]
pub struct Picture {
    /// Luma size (whole macroblocks) and chroma size of the frame.
    pub w: usize,
    pub h: usize,
    pub cw: usize,
    pub ch: usize,
    pub width_mbs: usize,
    pub height_mbs: usize,
    pub planes: [Vec<u16>; 3],
    pub motion: Vec<MbMotion>,
    pub coding: Coding,
}

impl Picture {
    /// A picture of the given size filled with mid-grey.
    pub fn new(width_mbs: usize, height_mbs: usize, cw_mb: usize, ch_mb: usize, depth_y: u32, depth_c: u32) -> Picture {
        let w = width_mbs * 16;
        let h = height_mbs * 16;
        let cw = width_mbs * cw_mb;
        let ch = height_mbs * ch_mb;
        let gy = 1u16 << (depth_y - 1);
        let gc = 1u16 << (depth_c - 1);
        Picture {
            w,
            h,
            cw,
            ch,
            width_mbs,
            height_mbs,
            planes: [vec![gy; w * h], vec![gc; cw * ch], vec![gc; cw * ch]],
            motion: vec![MbMotion::default(); width_mbs * height_mbs],
            coding: Coding::Frame,
        }
    }

    /// A picture to decode into: the same as `new` but its samples start at 0, given by the
    /// allocator without being written (every macroblock decoded writes its own samples; one
    /// lost in a broken stream shows black rather than grey).
    pub fn blank(width_mbs: usize, height_mbs: usize, cw_mb: usize, ch_mb: usize) -> Picture {
        let (w, h, cw, ch) = (width_mbs * 16, height_mbs * 16, width_mbs * cw_mb, height_mbs * ch_mb);
        Picture {
            w,
            h,
            cw,
            ch,
            width_mbs,
            height_mbs,
            planes: [vec![0; w * h], vec![0; cw * ch], vec![0; cw * ch]],
            motion: vec![MbMotion::default(); width_mbs * height_mbs],
            coding: Coding::Frame,
        }
    }

    /// The motion of macroblock `addr` of the picture as coded in `structure` (0 frame, 1 top
    /// field, 2 bottom field; for field coding the field's own addresses).
    pub fn motion_of(&self, structure: u8, addr: usize) -> &MbMotion {
        let half = self.motion.len() / 2;
        let i = if structure == 2 && self.coding == Coding::Fields { half + addr } else { addr };
        &self.motion[i.min(self.motion.len() - 1)]
    }
}
