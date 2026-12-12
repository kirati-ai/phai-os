//! The slice header (7.3.3 and its semantics 7.4.3): reference list modifications, the prediction
//! weight table and the reference marking operations, every value checked against its range.

use super::bits::BitReader;
use super::params::{Pps, Sps};
use super::Error;

fn bad(w: &'static str) -> Error {
    Error::Bad(w)
}

pub const P: u32 = 0;
pub const B: u32 = 1;
pub const I: u32 = 2;
pub const SP: u32 = 3;
pub const SI: u32 = 4;

/// One list's explicit weights (7.4.3.2): luma weight and offset, Cb and Cr weight and offset,
/// already set to their defaults where the flags were 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Weight {
    pub luma: (i32, i32),
    pub chroma: [(i32, i32); 2],
    pub luma_flag: bool,
    pub chroma_flag: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeightTable {
    pub luma_log2_denom: u32,
    pub chroma_log2_denom: u32,
    pub w: [Vec<Weight>; 2],
}

/// memory_management_control_operation and its values (7.3.3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mmco {
    pub op: u32,
    pub difference_of_pic_nums_minus1: u32,
    pub long_term_pic_num: u32,
    pub long_term_frame_idx: u32,
    pub max_long_term_frame_idx_plus1: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SliceHeader {
    pub nal_unit_type: u8,
    pub nal_ref_idc: u8,
    pub idr: bool,
    pub first_mb: u32,
    /// 0 P, 1 B, 2 I, 3 SP, 4 SI.
    pub slice_type: u32,
    pub pps_id: u32,
    pub frame_num: u32,
    pub field_pic: bool,
    pub bottom_field: bool,
    pub idr_pic_id: u32,
    pub poc_lsb: u32,
    pub delta_poc_bottom: i32,
    pub delta_poc: [i32; 2],
    pub redundant_pic_cnt: u32,
    pub direct_spatial: bool,
    pub num_ref_idx_active: [u32; 2],
    /// ref_pic_list_modification: (modification_of_pic_nums_idc, its value) for each list.
    pub modification: [Vec<(u32, u32)>; 2],
    pub weights: Option<WeightTable>,
    pub no_output_of_prior_pics: bool,
    pub long_term_reference: bool,
    pub mmco: Option<Vec<Mmco>>,
    pub cabac_init_idc: u32,
    pub slice_qp: i32,
    pub disable_deblocking_filter_idc: u32,
    pub alpha_offset: i32,
    pub beta_offset: i32,
    pub slice_group_change_cycle: u32,
    /// Where the slice data starts, in bits from the start of the RBSP.
    pub data_bit: usize,
}

impl SliceHeader {
    pub fn mbaff(&self, sps: &Sps) -> bool {
        sps.mbaff && !self.field_pic
    }
    /// 0 frame, 1 top field, 2 bottom field.
    pub fn structure(&self) -> u8 {
        if !self.field_pic {
            0
        } else if self.bottom_field {
            2
        } else {
            1
        }
    }
}

/// Reads a slice header. `pps_of` gives the PPS and its SPS by id.
pub fn parse<'a>(r: &mut BitReader, nal_unit_type: u8, nal_ref_idc: u8, pps_of: impl Fn(u32) -> Option<(&'a Pps, &'a Sps)>) -> Result<SliceHeader, Error> {
    let first_mb = r.ue()?;
    let st = r.ue()?;
    if st > 9 {
        return Err(bad("h264: slice_type above 9"));
    }
    let slice_type = st % 5;
    let pps_id = r.ue()?;
    let (pps, sps) = pps_of(pps_id).ok_or(bad("h264: a slice names a PPS not seen"))?;
    let idr = nal_unit_type == 5;
    if sps.separate_colour_plane {
        r.u(2);
    }
    let frame_num = r.u(sps.log2_max_frame_num);
    let mut h = SliceHeader {
        nal_unit_type,
        nal_ref_idc,
        idr,
        first_mb,
        slice_type,
        pps_id,
        frame_num,
        field_pic: false,
        bottom_field: false,
        idr_pic_id: 0,
        poc_lsb: 0,
        delta_poc_bottom: 0,
        delta_poc: [0; 2],
        redundant_pic_cnt: 0,
        direct_spatial: false,
        num_ref_idx_active: pps.num_ref_idx_default,
        modification: [Vec::new(), Vec::new()],
        weights: None,
        no_output_of_prior_pics: false,
        long_term_reference: false,
        mmco: None,
        cabac_init_idc: 0,
        slice_qp: 0,
        disable_deblocking_filter_idc: 0,
        alpha_offset: 0,
        beta_offset: 0,
        slice_group_change_cycle: 0,
        data_bit: 0,
    };
    if idr && slice_type != I && slice_type != SI {
        return Err(bad("h264: an IDR picture with a P or B slice"));
    }
    if !sps.frame_mbs_only {
        h.field_pic = r.flag();
        if h.field_pic {
            h.bottom_field = r.flag();
        }
    }
    let pic_size_mbs = sps.width_mbs * sps.frame_height_mbs() / (1 + h.field_pic as u32);
    let mbaff = sps.mbaff && !h.field_pic;
    if first_mb * (1 + mbaff as u32) >= pic_size_mbs {
        return Err(bad("h264: first_mb_in_slice past the picture"));
    }
    if idr {
        h.idr_pic_id = r.ue()?;
    }
    if sps.poc_type == 0 {
        h.poc_lsb = r.u(sps.log2_max_poc_lsb);
        if pps.bottom_field_pic_order_in_frame_present && !h.field_pic {
            h.delta_poc_bottom = r.se()?;
        }
    }
    if sps.poc_type == 1 && !sps.delta_pic_order_always_zero {
        h.delta_poc[0] = r.se()?;
        if pps.bottom_field_pic_order_in_frame_present && !h.field_pic {
            h.delta_poc[1] = r.se()?;
        }
    }
    if pps.redundant_pic_cnt_present {
        h.redundant_pic_cnt = r.ue()?;
        if h.redundant_pic_cnt > 127 {
            return Err(bad("h264: redundant_pic_cnt above 127"));
        }
    }
    if slice_type == B {
        h.direct_spatial = r.flag();
    }
    let max_refs = if h.field_pic { 32 } else { 16 };
    if slice_type == P || slice_type == SP || slice_type == B {
        if r.flag() {
            h.num_ref_idx_active[0] = r.ue()?.saturating_add(1);
            if slice_type == B {
                h.num_ref_idx_active[1] = r.ue()?.saturating_add(1);
            }
        }
        // the PPS's defaults may be up to 32 for fields
        if h.num_ref_idx_active[0] > max_refs || (slice_type == B && h.num_ref_idx_active[1] > max_refs) {
            return Err(bad("h264: num_ref_idx_active above what the picture allows"));
        }
    }
    if slice_type != B {
        h.num_ref_idx_active[1] = 0;
    }
    if slice_type == I || slice_type == SI {
        h.num_ref_idx_active[0] = 0;
    }
    // ref_pic_list_modification() (7.3.3.1)
    for list in 0..2 {
        let has = if list == 0 { slice_type != I && slice_type != SI } else { slice_type == B };
        if has && r.flag() {
            loop {
                let idc = r.ue()?;
                match idc {
                    0..=2 => {
                        let v = r.ue()?;
                        h.modification[list].push((idc, v));
                    }
                    3 => break,
                    _ => return Err(bad("h264: modification_of_pic_nums_idc above 3")),
                }
                // each index may be modified once, a few more would be useless; bound the loop
                if h.modification[list].len() > 66 || r.overrun() {
                    return Err(bad("h264: too many reference list modifications"));
                }
            }
        }
    }
    let cat = sps.chroma_array_type();
    if (pps.weighted_pred && (slice_type == P || slice_type == SP)) || (pps.weighted_bipred_idc == 1 && slice_type == B) {
        let mut wt = WeightTable { luma_log2_denom: r.ue()?, ..Default::default() };
        if wt.luma_log2_denom > 7 {
            return Err(bad("h264: luma_log2_weight_denom above 7"));
        }
        if cat != 0 {
            wt.chroma_log2_denom = r.ue()?;
            if wt.chroma_log2_denom > 7 {
                return Err(bad("h264: chroma_log2_weight_denom above 7"));
            }
        }
        for list in 0..1 + (slice_type == B) as usize {
            for _ in 0..h.num_ref_idx_active[list] {
                let mut w = Weight { luma: (1 << wt.luma_log2_denom, 0), chroma: [(1 << wt.chroma_log2_denom, 0); 2], ..Default::default() };
                if r.flag() {
                    w.luma_flag = true;
                    w.luma = (r.se()?, r.se()?);
                }
                if cat != 0 && r.flag() {
                    w.chroma_flag = true;
                    for j in 0..2 {
                        w.chroma[j] = (r.se()?, r.se()?);
                    }
                }
                let ok = |v: i32| (-128..=127).contains(&v);
                if !ok(w.luma.0) || !ok(w.luma.1) || !w.chroma.iter().all(|c| ok(c.0) && ok(c.1)) {
                    return Err(bad("h264: a prediction weight out of range"));
                }
                wt.w[list].push(w);
            }
        }
        h.weights = Some(wt);
    }
    if nal_ref_idc != 0 {
        // dec_ref_pic_marking() (7.3.3.3)
        if idr {
            h.no_output_of_prior_pics = r.flag();
            h.long_term_reference = r.flag();
        } else if r.flag() {
            let mut ops = Vec::new();
            loop {
                let op = r.ue()?;
                if op == 0 {
                    break;
                }
                if op > 6 {
                    return Err(bad("h264: memory_management_control_operation above 6"));
                }
                let mut m = Mmco { op, difference_of_pic_nums_minus1: 0, long_term_pic_num: 0, long_term_frame_idx: 0, max_long_term_frame_idx_plus1: 0 };
                if op == 1 || op == 3 {
                    m.difference_of_pic_nums_minus1 = r.ue()?;
                }
                if op == 2 {
                    m.long_term_pic_num = r.ue()?;
                }
                if op == 3 || op == 6 {
                    m.long_term_frame_idx = r.ue()?;
                }
                if op == 4 {
                    m.max_long_term_frame_idx_plus1 = r.ue()?;
                }
                ops.push(m);
                if ops.len() > 100 || r.overrun() {
                    return Err(bad("h264: too many memory management operations"));
                }
            }
            h.mmco = Some(ops);
        }
    }
    if pps.cabac && slice_type != I && slice_type != SI {
        h.cabac_init_idc = r.ue()?;
        if h.cabac_init_idc > 2 {
            return Err(bad("h264: cabac_init_idc above 2"));
        }
    }
    let qp_bd_offset = 6 * (sps.bit_depth_luma as i32 - 8);
    h.slice_qp = pps.pic_init_qp + r.se()?;
    if h.slice_qp < -qp_bd_offset || h.slice_qp > 51 {
        return Err(bad("h264: slice QP out of range"));
    }
    if slice_type == SP || slice_type == SI {
        if slice_type == SP {
            r.u(1);
        }
        r.se()?;
    }
    if pps.deblocking_filter_control_present {
        h.disable_deblocking_filter_idc = r.ue()?;
        if h.disable_deblocking_filter_idc > 2 {
            return Err(bad("h264: disable_deblocking_filter_idc above 2"));
        }
        if h.disable_deblocking_filter_idc != 1 {
            h.alpha_offset = r.se()? * 2;
            h.beta_offset = r.se()? * 2;
            if !(-12..=12).contains(&h.alpha_offset) || !(-12..=12).contains(&h.beta_offset) {
                return Err(bad("h264: deblocking offsets out of range"));
            }
        }
    }
    if let Some(g) = &pps.slice_groups {
        if (3..=5).contains(&g.map_type) {
            // Ceil(Log2(PicSizeInMapUnits / SliceGroupChangeRate + 1)) bits (7-35)
            let units = sps.width_mbs * sps.height_map_units;
            let n = units.div_ceil(g.change_rate) + 1;
            let bits = 32 - (n - 1).leading_zeros();
            h.slice_group_change_cycle = r.u(bits);
        }
    }
    if r.overrun() {
        return Err(bad("h264: slice header cut short"));
    }
    h.data_bit = r.pos();
    Ok(h)
}
