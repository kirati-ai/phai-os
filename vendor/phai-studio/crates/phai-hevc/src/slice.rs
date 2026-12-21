//! The slice segment header (H.265 7.3.6.1, 7.4.7.1): read whole for every slice type, so the
//! data of an I slice in a picture that also has P and B slices is found, and phai-video's
//! inter prediction can take the rest.

use crate::bits::BitReader;
use crate::params::{st_ref_pic_set, Pps, Sps, StRps};
use crate::Error;

fn bad(w: &'static str) -> Error {
    Error::Bad(w)
}

pub const B: u32 = 0;
pub const P: u32 = 1;
pub const I: u32 = 2;

/// NAL unit types (Table 7-1) the decoder tells apart.
pub const BLA_W_LP: u8 = 16;
pub const IDR_W_RADL: u8 = 19;
pub const IDR_N_LP: u8 = 20;
pub const RSV_IRAP_23: u8 = 23;

fn ceil_log2(n: u32) -> u32 {
    if n <= 1 {
        0
    } else {
        32 - (n - 1).leading_zeros()
    }
}

#[derive(Clone, Debug, Default)]
pub struct SliceHeader {
    pub first_slice_segment_in_pic: bool,
    pub no_output_of_prior_pics: bool,
    pub pps_id: u32,
    pub dependent: bool,
    pub segment_address: u32,
    pub slice_type: u32,
    pub pic_output: bool,
    pub colour_plane_id: u32,
    pub poc_lsb: u32,
    pub st_rps: StRps,
    pub st_rps_bits: usize,
    /// (poc lsb or full, used by the current picture, delta_poc_msb_present)
    pub lt: Vec<(u32, bool, Option<u32>)>,
    pub temporal_mvp: bool,
    pub sao_luma: bool,
    pub sao_chroma: bool,
    pub num_ref_idx: [u32; 2],
    pub list_entry: [Vec<u32>; 2],
    pub mvd_l1_zero: bool,
    pub cabac_init: bool,
    pub collocated_from_l0: bool,
    pub collocated_ref_idx: u32,
    pub max_num_merge_cand: u32,
    pub qp_delta: i32,
    pub cb_qp_offset: i32,
    pub cr_qp_offset: i32,
    pub cu_chroma_qp_offset_enabled: bool,
    pub deblocking_disabled: bool,
    pub beta_offset_div2: i32,
    pub tc_offset_div2: i32,
    pub loop_filter_across_slices: bool,
    pub entry_points: Vec<u32>,
    /// where the slice data start in the RBSP
    pub data_byte: usize,
    /// pred_weight_table( ), as read: (luma log2 denom, chroma log2 denom, [list][ref] =
    /// (luma weight, luma offset, [cb, cr] (weight, offset)))
    pub weights: Option<PredWeights>,
}

#[derive(Clone, Debug, Default)]
pub struct PredWeights {
    pub luma_log2_denom: u32,
    pub chroma_log2_denom: u32,
    pub w: [Vec<[(i32, i32); 3]>; 2],
}

impl SliceHeader {
    /// SliceQpY (7-54)
    pub fn qp_y(&self, pps: &Pps) -> i32 {
        pps.init_qp + self.qp_delta
    }
}

/// slice_segment_header( ) (7.3.6.1); `prev` is the slice header of the picture's independent
/// slice segment before, whose values a dependent one takes.
pub fn parse(rbsp: &[u8], nal_type: u8, pps_of: &dyn Fn(u32) -> Option<(Pps, Sps)>, prev: Option<&SliceHeader>) -> Result<(SliceHeader, Pps, Sps), Error> {
    let mut r = BitReader::new(rbsp);
    let first = r.flag();
    let mut no_output_of_prior_pics = false;
    if (BLA_W_LP..=RSV_IRAP_23).contains(&nal_type) {
        no_output_of_prior_pics = r.flag();
    }
    let pps_id = r.ue()?;
    let (pps, sps) = pps_of(pps_id).ok_or(bad("hevc: a slice of a parameter set not received"))?;
    let mut dependent = false;
    let mut segment_address = 0;
    if !first {
        if pps.dependent_slice_segments {
            dependent = r.flag();
        }
        segment_address = r.u(ceil_log2(sps.pic_size_ctb()));
        if segment_address >= sps.pic_size_ctb() {
            return Err(bad("hevc: slice_segment_address past the picture"));
        }
    }
    let mut h = if dependent {
        let p = prev.ok_or(bad("hevc: a dependent slice segment with no slice before it"))?;
        let mut h = p.clone();
        h.entry_points.clear();
        h
    } else {
        SliceHeader::default()
    };
    h.first_slice_segment_in_pic = first;
    h.no_output_of_prior_pics = no_output_of_prior_pics;
    h.pps_id = pps_id;
    h.dependent = dependent;
    h.segment_address = segment_address;
    if !dependent {
        r.skip(pps.num_extra_slice_header_bits as usize);
        h.slice_type = r.ue()?;
        if h.slice_type > 2 {
            return Err(bad("hevc: slice_type above 2"));
        }
        h.pic_output = if pps.output_flag_present { r.flag() } else { true };
        if sps.separate_colour_plane {
            h.colour_plane_id = r.u(2);
        }
        if nal_type != IDR_W_RADL && nal_type != IDR_N_LP {
            h.poc_lsb = r.u(sps.log2_max_poc_lsb);
            let start = r.pos();
            if !r.flag() {
                h.st_rps = st_ref_pic_set(&mut r, sps.st_rps.len(), sps.st_rps.len(), &sps.st_rps)?;
            } else {
                let idx = if sps.st_rps.len() > 1 { r.u(ceil_log2(sps.st_rps.len() as u32)) as usize } else { 0 };
                h.st_rps = sps.st_rps.get(idx).cloned().ok_or(bad("hevc: short_term_ref_pic_set_idx past the list"))?;
            }
            h.st_rps_bits = r.pos() - start;
            if sps.long_term_refs {
                let num_sps = if !sps.lt_sps.is_empty() { r.ue()? } else { 0 };
                let num_pics = r.ue()?;
                if num_sps as usize > sps.lt_sps.len() || num_sps + num_pics > 32 {
                    return Err(bad("hevc: too many long-term pictures"));
                }
                for i in 0..num_sps + num_pics {
                    let (lsb, used) = if i < num_sps {
                        let idx = if sps.lt_sps.len() > 1 { r.u(ceil_log2(sps.lt_sps.len() as u32)) as usize } else { 0 };
                        *sps.lt_sps.get(idx).ok_or(bad("hevc: lt_idx_sps past the list"))?
                    } else {
                        let lsb = r.u(sps.log2_max_poc_lsb);
                        (lsb, r.flag())
                    };
                    let msb = if r.flag() { Some(r.ue()?) } else { None };
                    h.lt.push((lsb, used, msb));
                }
            }
            if sps.temporal_mvp {
                h.temporal_mvp = r.flag();
            }
        } else {
            h.poc_lsb = 0;
            h.st_rps = StRps::default();
            h.lt.clear();
        }
        if sps.sao {
            h.sao_luma = r.flag();
            if sps.chroma_array_type != 0 {
                h.sao_chroma = r.flag();
            }
        }
        if h.slice_type != I {
            h.num_ref_idx = [pps.num_ref_idx_l0_default, if h.slice_type == B { pps.num_ref_idx_l1_default } else { 0 }];
            if r.flag() {
                h.num_ref_idx[0] = r.ue()? + 1;
                if h.slice_type == B {
                    h.num_ref_idx[1] = r.ue()? + 1;
                }
            }
            if h.num_ref_idx[0] > 15 || h.num_ref_idx[1] > 15 {
                return Err(bad("hevc: num_ref_idx_active out of range"));
            }
            let total = h.st_rps.neg.iter().chain(h.st_rps.pos.iter()).filter(|d| d.1).count() + h.lt.iter().filter(|l| l.1).count();
            if total == 0 {
                return Err(bad("hevc: a P or B slice with no reference picture"));
            }
            if pps.lists_modification_present && total > 1 {
                let bits = ceil_log2(total as u32);
                for l in 0..if h.slice_type == B { 2 } else { 1 } {
                    if r.flag() {
                        for _ in 0..h.num_ref_idx[l] {
                            h.list_entry[l].push(r.u(bits));
                        }
                    }
                }
            }
            if h.slice_type == B {
                h.mvd_l1_zero = r.flag();
            }
            if pps.cabac_init_present {
                h.cabac_init = r.flag();
            }
            if h.temporal_mvp {
                h.collocated_from_l0 = if h.slice_type == B { r.flag() } else { true };
                if (h.collocated_from_l0 && h.num_ref_idx[0] > 1) || (!h.collocated_from_l0 && h.num_ref_idx[1] > 1) {
                    h.collocated_ref_idx = r.ue()?;
                    if h.collocated_ref_idx >= h.num_ref_idx[if h.collocated_from_l0 { 0 } else { 1 }] {
                        return Err(bad("hevc: collocated_ref_idx past the list"));
                    }
                }
            }
            if (pps.weighted_pred && h.slice_type == P) || (pps.weighted_bipred && h.slice_type == B) {
                h.weights = Some(pred_weight_table(&mut r, &h, &sps)?);
            }
            let five_minus = r.ue()?;
            if five_minus > 4 {
                return Err(bad("hevc: five_minus_max_num_merge_cand out of range"));
            }
            h.max_num_merge_cand = 5 - five_minus;
        }
        h.qp_delta = r.se()?;
        let qp = h.qp_y(&pps);
        if qp < -sps.qp_bd_offset_y() || qp > 51 {
            return Err(bad("hevc: SliceQpY out of range"));
        }
        if pps.slice_chroma_qp_offsets_present {
            h.cb_qp_offset = r.se()?;
            h.cr_qp_offset = r.se()?;
            if !(-12..=12).contains(&h.cb_qp_offset) || !(-12..=12).contains(&h.cr_qp_offset) {
                return Err(bad("hevc: slice chroma qp offsets out of range"));
            }
        }
        if pps.chroma_qp_offset_list_enabled {
            h.cu_chroma_qp_offset_enabled = r.flag();
        }
        let override_flag = pps.deblocking_override_enabled && r.flag();
        h.deblocking_disabled = pps.deblocking_disabled;
        h.beta_offset_div2 = pps.beta_offset_div2;
        h.tc_offset_div2 = pps.tc_offset_div2;
        if override_flag {
            h.deblocking_disabled = r.flag();
            if !h.deblocking_disabled {
                h.beta_offset_div2 = r.se()?;
                h.tc_offset_div2 = r.se()?;
                if !(-6..=6).contains(&h.beta_offset_div2) || !(-6..=6).contains(&h.tc_offset_div2) {
                    return Err(bad("hevc: slice deblocking offsets out of range"));
                }
            }
        }
        h.loop_filter_across_slices = pps.loop_filter_across_slices;
        if pps.loop_filter_across_slices && (h.sao_luma || h.sao_chroma || !h.deblocking_disabled) {
            h.loop_filter_across_slices = r.flag();
        }
    }
    if pps.tiles || pps.entropy_coding_sync {
        let n = r.ue()?;
        if n as u64 > sps.pic_size_ctb() as u64 {
            return Err(bad("hevc: more entry points than CTBs"));
        }
        if n > 0 {
            let len = r.ue()? + 1;
            if len > 32 {
                return Err(bad("hevc: offset_len_minus1 above 31"));
            }
            for _ in 0..n {
                h.entry_points.push(r.u(len).wrapping_add(1));
            }
        }
    }
    if pps.slice_header_extension_present {
        let n = r.ue()?;
        if n > 256 {
            return Err(bad("hevc: slice_segment_header_extension_length above 256"));
        }
        r.skip(8 * n as usize);
    }
    // byte_alignment( ): a 1, then zeros
    if r.u(1) != 1 {
        return Err(bad("hevc: a slice header not ended by its alignment bit"));
    }
    r.align();
    if r.overrun() {
        return Err(bad("hevc: a slice header cut short"));
    }
    h.data_byte = r.byte_pos();
    Ok((h, pps, sps))
}

/// pred_weight_table( ) (7.3.6.3, 7.4.7.3); every reference counts as another picture than the
/// current one (pps_curr_pic_ref of the screen content extension is refused).
fn pred_weight_table(r: &mut BitReader, h: &SliceHeader, sps: &Sps) -> Result<PredWeights, Error> {
    let mut pw = PredWeights { luma_log2_denom: r.ue()?, ..Default::default() };
    if pw.luma_log2_denom > 7 {
        return Err(bad("hevc: luma_log2_weight_denom above 7"));
    }
    let chroma = sps.chroma_array_type != 0;
    if chroma {
        let d = pw.luma_log2_denom as i32 + r.se()?;
        if !(0..=7).contains(&d) {
            return Err(bad("hevc: chroma log2 weight denominator out of range"));
        }
        pw.chroma_log2_denom = d as u32;
    }
    let wp_offset_half_c = if sps.high_precision_offsets { 1 << (sps.bit_depth_c - 1) } else { 128 };
    let high = sps.high_precision_offsets;
    for l in 0..if h.slice_type == B { 2 } else { 1 } {
        let n = h.num_ref_idx[l] as usize;
        let mut lf = vec![false; n];
        let mut cf = vec![false; n];
        for f in lf.iter_mut() {
            *f = r.flag();
        }
        if chroma {
            for f in cf.iter_mut() {
                *f = r.flag();
            }
        }
        for i in 0..n {
            let mut e = [(1 << pw.luma_log2_denom, 0), (1 << pw.chroma_log2_denom, 0), (1 << pw.chroma_log2_denom, 0)];
            if lf[i] {
                let dw = r.se()?;
                let off = r.se()?;
                if !(-128..=127).contains(&dw) {
                    return Err(bad("hevc: delta_luma_weight out of range"));
                }
                let off = if high { off } else { off << (sps.bit_depth_y - 8) };
                e[0] = ((1 << pw.luma_log2_denom) + dw, off);
            }
            if cf[i] {
                for j in 0..2 {
                    let dw = r.se()?;
                    let doff = r.se()?;
                    if !(-128..=127).contains(&dw) || !(-4 * wp_offset_half_c..=4 * wp_offset_half_c - 1).contains(&doff) {
                        return Err(bad("hevc: chroma weights out of range"));
                    }
                    let w = (1 << pw.chroma_log2_denom) + dw;
                    let o = (wp_offset_half_c - ((wp_offset_half_c * w) >> pw.chroma_log2_denom) + doff).clamp(-wp_offset_half_c, wp_offset_half_c - 1);
                    let o = if high { o } else { o << (sps.bit_depth_c - 8) };
                    e[1 + j] = (w, o);
                }
            }
            pw.w[l].push(e);
        }
        if r.overrun() {
            return Err(bad("hevc: pred_weight_table cut short"));
        }
    }
    Ok(pw)
}
