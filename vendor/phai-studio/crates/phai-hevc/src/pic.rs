//! A picture being decoded: its sample planes and what the decoding processes keep of every
//! 4x4 luma block and every CTB (prediction mode, intra mode, QpY, coding tree depth, the
//! deblocking edges, the slice of each CTB and its SAO parameters).

use crate::params::{Pps, Sps, Tiles};
use crate::slice::SliceHeader;

/// Flags of a 4x4 block.
pub const INTRA: u8 = 1;
pub const PCM: u8 = 2;
pub const BYPASS: u8 = 4;
/// A block whose samples the deblocking filter and SAO leave alone (pcm_loop_filter_disabled
/// with PCM, or cu_transquant_bypass).
pub const NO_FILTER: u8 = 16;

/// SAO parameters of one colour component of a CTB (7.4.9.3.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sao {
    /// SaoTypeIdx: 0 none, 1 band, 2 edge
    pub kind: u8,
    /// sao_band_position or SaoEoClass
    pub class: u8,
    /// SaoOffsetVal[ 1..4 ]
    pub offsets: [i16; 4],
}

/// What deblocking and SAO need of a slice.
#[derive(Clone, Debug)]
pub struct SliceInfo {
    pub addr_rs: u32,
    pub deblocking_disabled: bool,
    pub beta_offset_div2: i32,
    pub tc_offset_div2: i32,
    pub loop_filter_across_slices: bool,
    pub sao_luma: bool,
    pub sao_chroma: bool,
}

impl SliceInfo {
    pub fn of(h: &SliceHeader, addr_rs: u32) -> SliceInfo {
        SliceInfo {
            addr_rs,
            deblocking_disabled: h.deblocking_disabled,
            beta_offset_div2: h.beta_offset_div2,
            tc_offset_div2: h.tc_offset_div2,
            loop_filter_across_slices: h.loop_filter_across_slices,
            sao_luma: h.sao_luma,
            sao_chroma: h.sao_chroma,
        }
    }
}

pub struct Pic {
    pub sps: Sps,
    pub pps: Pps,
    pub tiles: Tiles,
    /// luma width and height, and chroma's
    pub w: usize,
    pub h: usize,
    pub cw: usize,
    pub ch: usize,
    pub planes: [Vec<u16>; 3],
    /// the 4x4 grid (over whole CTBs)
    pub w4: usize,
    pub flags: Vec<u8>,
    /// IntraPredModeY
    pub ipm: Vec<u8>,
    /// IntraPredModeC (after 4:2:2's mapping)
    pub ipmc: Vec<u8>,
    /// whether intra_chroma_pred_mode was 4 (the luma's mode)
    pub ipmc_dm: Vec<bool>,
    /// QpY
    pub qp: Vec<i8>,
    /// CtDepth
    pub depth: Vec<u8>,
    /// bS of the edge on the left (vertical) and on the top (horizontal) of each 4x4 block
    pub bs_v: Vec<u8>,
    pub bs_h: Vec<u8>,
    /// the slice (an index into `slices`) of each CTB in raster order; u16::MAX for not decoded
    pub ctb_slice: Vec<u16>,
    pub slices: Vec<SliceInfo>,
    /// SAO of each CTB in raster order, per component
    pub sao: Vec<[Sao; 3]>,
    /// how many CTBs are decoded
    pub decoded: usize,
    pub poc: i32,
    pub nal_type: u8,
    pub pic_output: bool,
    /// decoded picture hash SEI: (hash_type, the values per component)
    pub hash: Option<(u8, [[u8; 16]; 3])>,
}

impl Pic {
    pub fn new(sps: &Sps, pps: &Pps, tiles: Tiles) -> Pic {
        let (w, h) = (sps.width as usize, sps.height as usize);
        let (cw, ch) = if sps.chroma_array_type == 0 { (0, 0) } else { (w / sps.sub_w as usize, h / sps.sub_h as usize) };
        let w4 = tiles.w4;
        let n4 = tiles.zs.len();
        let nctb = sps.pic_size_ctb() as usize;
        Pic {
            sps: sps.clone(),
            pps: pps.clone(),
            tiles,
            w,
            h,
            cw,
            ch,
            planes: [vec![0; w * h], vec![0; cw * ch], vec![0; cw * ch]],
            w4,
            flags: vec![0; n4],
            ipm: vec![1; n4],
            ipmc: vec![1; n4],
            ipmc_dm: vec![false; n4],
            qp: vec![0; n4],
            depth: vec![0; n4],
            bs_v: vec![0; n4],
            bs_h: vec![0; n4],
            ctb_slice: vec![u16::MAX; nctb],
            slices: Vec::new(),
            sao: vec![[Sao::default(); 3]; nctb],
            decoded: 0,
            poc: 0,
            nal_type: 0,
            pic_output: true,
            hash: None,
        }
    }

    /// The CTB (raster address) holding luma sample (x, y).
    #[inline]
    pub fn ctb_of(&self, x: usize, y: usize) -> usize {
        let s = self.sps.log2_ctb;
        (y >> s) * self.sps.pic_w_ctb as usize + (x >> s)
    }

    /// 6.4.1: whether the block covering luma (xn, yn) is available to the one at (xc, yc): in
    /// the picture, decoded before it in z-scan order, in its slice and its tile.
    #[inline]
    pub fn available(&self, xc: usize, yc: usize, xn: isize, yn: isize) -> bool {
        if xn < 0 || yn < 0 || xn as usize >= self.w || yn as usize >= self.h {
            return false;
        }
        let (xn, yn) = (xn as usize, yn as usize);
        let t = &self.tiles;
        if t.zs[(yn >> 2) * self.w4 + (xn >> 2)] > t.zs[(yc >> 2) * self.w4 + (xc >> 2)] {
            return false;
        }
        let (cn, cc) = (self.ctb_of(xn, yn), self.ctb_of(xc, yc));
        let (sn, sc) = (self.ctb_slice[cn], self.ctb_slice[cc]);
        if sn == u16::MAX || sc == u16::MAX {
            return false;
        }
        if sn != sc && self.slices[sn as usize].addr_rs != self.slices[sc as usize].addr_rs {
            return false;
        }
        t.tile_id[t.rs_to_ts[cn] as usize] == t.tile_id[t.rs_to_ts[cc] as usize]
    }

    /// Fills a w x h luma area's 4x4 entries of `v` with `x`.
    #[inline]
    pub fn fill<T: Copy>(v: &mut [T], w4: usize, x: usize, y: usize, w: usize, h: usize, val: T) {
        for j in (y >> 2)..((y + h) >> 2) {
            v[j * w4 + (x >> 2)..j * w4 + ((x + w) >> 2)].fill(val);
        }
    }
}
